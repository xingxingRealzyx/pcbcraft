use super::{Desktop, Editor};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::{
    fs,
    io::{Read, Write},
    sync::Arc,
};
use tauri::{Emitter, Manager};
use tiny_http::{Method, Request, Response, Server};

use pcb_session::design::desktop::live_read;

fn contains_path(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().any(|(key, v)| {
            matches!(
                key.as_str(),
                "path" | "manifest_path" | "symbol_path" | "footprint_path" | "land_reference_path"
            ) || contains_path(v)
        }),
        Value::Array(values) => values.iter().any(contains_path),
        _ => false,
    }
}

fn validate_request(method: &str, p: &Value) -> Result<(), String> {
    // Trial operations only affect a candidate owned by an existing task.
    // Creation, acceptance and cancellation belong to the desktop reviewer.
    let allowed =
        live_read(method) || matches!(method, "edit.propose" | "task.trial" | "task.auto");
    if !allowed || !matches!(p, Value::Object(_) | Value::Null) || contains_path(p) {
        return Err("此附着会话仅接受已打开文档的查询、候选试算和编辑提案".into());
    }
    if method == "task.auto"
        && (p["task_id"].as_str().is_none_or(|id| id.trim().is_empty())
            || p.as_object().is_none_or(|m| {
                m.keys().any(|key| {
                    !matches!(
                        key.as_str(),
                        "document_id" | "task_id" | "expected_revision" | "steps" | "review"
                    )
                })
            }))
    {
        return Err("附着会话只能按原授权范围继续现有设计任务".into());
    }
    Ok(())
}

// Check both at proposal time and on approval. An older proposal may still
// be pending when the owner starts a task on the same document revision.
pub(super) fn ensure_proposal_allowed(editor: &Editor, id: &Value) -> Result<(), String> {
    if editor.session.task_in_progress(&json!({"document_id": id})) {
        return Err("此板正在进行设计任务，请将变更作为候选方案试算".into());
    }
    Ok(())
}

fn external(editor: &mut Editor, method: &str, p: &Value) -> Result<Value, String> {
    validate_request(method, p)?;
    if method == "task.auto" {
        // The session API can also start tasks. Guard the target under the
        // editor lock. The session verifies its task ID and baseline revision.
        if !editor.session.task_in_progress(p) {
            return Err("请先在桌面创建匹配的设计任务".into());
        }
        let mut args = p.clone();
        args["review"] = json!(false);
        return editor.session.request(method, args);
    }
    if method != "edit.propose" {
        return editor.session.request(method, p.clone());
    }
    let m = p["method"].as_str().ok_or("提案缺少操作名")?;
    if !matches!(
        m,
        "object.add"
            | "object.add_many"
            | "object.update"
            | "object.update_many"
            | "object.remove"
            | "object.remove_many"
            | "document.configure"
            | "document.rules"
    ) {
        return Err("不支持此提案操作".into());
    }
    if editor.pending.len() >= 64 {
        return Err("待审批提案已满".into());
    }
    let d = editor.session.request("document.get", p.clone())?;
    ensure_proposal_allowed(editor, &d["id"])?;
    if d["read_only"] == true {
        return Err("文档为只读".into());
    }
    if d["revision"] != p["expected_revision"] {
        return Err("修订号冲突，请重新读取文档".into());
    }
    let mut args = p["params"].clone();
    if !args.is_object() {
        return Err("提案参数必须是对象".into());
    }
    if args.get("document_id").is_some_and(|id| id != &d["id"])
        || args
            .get("expected_revision")
            .is_some_and(|v| v != &d["revision"])
    {
        return Err("提案的目标文档和修订号必须一致".into());
    }
    args["document_id"] = d["id"].clone();
    args["expected_revision"] = d["revision"].clone();
    let preview = editor.session.request(
        "edit.preview",
        json!({"document_id":d["id"],"expected_revision":d["revision"],"method":m,"params":args}),
    )?;
    if preview["changed"] != true {
        return Err("提案没有修改文档".into());
    }
    editor.next_id += 1;
    let item = json!({"id":editor.next_id.to_string(),"method":m,"params":args,"document_id":d["id"],"revision":d["revision"],"preview":preview});
    editor.pending.push(item.clone());
    Ok(item)
}

fn receive(req: &mut Request, token: &str, app: &tauri::AppHandle) -> Result<Value, String> {
    if req.method() != &Method::Post || req.url() != "/session" {
        return Err("invalid endpoint".into());
    }
    let headers = req.headers();
    if headers.iter().any(|h| h.field.equiv("Origin"))
        || !headers
            .iter()
            .any(|h| h.field.equiv("Authorization") && h.value.as_str() == token)
    {
        return Err("unauthorized".into());
    }
    let mut bytes = Vec::new();
    req.as_reader()
        .take(1_048_577)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 1_048_576 {
        return Err("request too large".into());
    }
    let req: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let method = req["method"].as_str().ok_or("method required")?;
    if matches!(method, "view.capture" | "view.describe") {
        validate_request(method, &req["params"])?;
        return super::capture::read(app, method == "view.capture");
    }
    let state = app.state::<Desktop>();
    let mut editor = state.0.lock().map_err(|_| "editor unavailable")?;
    if matches!(method, "parts.list" | "parts.audit" | "parts.inspect") {
        validate_request(method, &req["params"])?;
        let mut snapshot = editor.session.parts_snapshot(&req["params"])?;
        drop(editor);
        return snapshot.request(method, req["params"].clone());
    }
    if super::inspect_snapshot(method, &editor, &req["params"]) {
        validate_request(method, &req["params"])?;
        let task = editor
            .session
            .prepare_inspection(method, req["params"].clone())?;
        drop(editor);
        return task.run();
    }
    let result = external(&mut editor, method, &req["params"])?;
    if method == "edit.propose" {
        let _ = app.emit("workspace-changed", ());
    } else if matches!(method, "task.trial" | "task.auto") {
        let _ = app.emit("design-task-changed", &result["document_id"]);
    }
    Ok(result)
}
pub(super) fn start(app: &tauri::AppHandle) -> Result<(), String> {
    let server = Arc::new(Server::http("127.0.0.1:0").map_err(|e| e.to_string())?);
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    let mut secret = String::with_capacity(64);
    for b in bytes {
        write!(secret, "{b:02x}").map_err(|e| e.to_string())?;
    }
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
    write!(
        file,
        "{}",
        json!({"address":server.server_addr().to_string(),"token":secret})
    )
    .map_err(|e| e.to_string())?;
    file.persist(dir.join("agent.json"))
        .map_err(|e| e.to_string())?;
    let app = app.clone();
    let token = format!("Bearer {secret}");
    std::thread::spawn(move || {
        for mut req in server.incoming_requests() {
            let result = match receive(&mut req, &token, &app) {
                Ok(v) => json!({"result":v}),
                Err(e) => json!({"error":e}),
            };
            let _ = req.respond(Response::from_string(result.to_string()));
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_requires_the_current_revision_and_does_not_edit_the_document() {
        let mut editor = Editor::default();
        let ws = editor
            .session
            .request("document.new", json!({"kind":"sch"}))
            .unwrap();
        let doc = &ws["documents"][0];
        let params = json!({"document_id":doc["id"],"expected_revision":doc["revision"],"method":"object.add",
            "params":{"object":{"type":"junction","id":"joint","x":0,"y":0}}});
        let proposal = external(&mut editor, "edit.propose", &params).unwrap();
        assert_eq!(proposal["preview"]["changes"][0]["after"]["id"], "joint");
        assert_eq!(
            editor.session.workspace()["documents"][0]["data"]["objects"],
            json!([])
        );
        let mut stale = params.clone();
        stale["expected_revision"] = json!(42);
        assert!(external(&mut editor, "edit.propose", &stale).is_err());
        assert!(external(&mut editor, "document.save", &json!({"path":"unused"})).is_err());
        assert_eq!(editor.pending.len(), 1);
    }

    #[test]
    fn active_task_blocks_attached_writes_and_prior_approvals() {
        let mut editor = Editor::default();
        editor
            .session
            .request("document.new", json!({"kind":"pcb"}))
            .unwrap();
        editor
            .session
            .request("board.outline", json!({"w":20_000_000,"h":20_000_000}))
            .unwrap();
        let track = json!({"id":"t","type":"track","net":"IO","width":200_000,
            "x":0,"y":0,"x2":1_000_000,"y2":0,"layer":"Top Layer"});
        editor
            .session
            .request("object.add", json!({"object":track}))
            .unwrap();
        let ws = editor.session.workspace();
        let doc = &ws["documents"][0];
        let proposal = json!({"document_id":doc["id"],"expected_revision":doc["revision"],
            "method":"object.update","params":{"id":"t","changes":{"x2":500_000}}});
        let pending = external(&mut editor, "edit.propose", &proposal).unwrap();
        let task = editor.session.request("task.create", json!({
            "document_id":doc["id"],"expected_revision":doc["revision"],"objective":"优化布线"
        })).unwrap();
        let target = json!({"document_id":doc["id"],"task_id":task["task_id"]});
        assert_eq!(external(&mut editor, "task.next", &target).unwrap(), task);
        let trial = json!({"document_id":doc["id"],"task_id":task["task_id"],"name":"short",
            "updates":[proposal["params"]]});
        let report = external(&mut editor, "task.trial", &trial).unwrap();
        assert_eq!(report["candidates"][0]["name"], "short");
        assert!(external(&mut editor, "edit.propose", &proposal).is_err());
        assert!(ensure_proposal_allowed(&editor, &pending["document_id"]).is_err());
        assert!(external(&mut editor, "task.cancel", &target).is_err());
        assert_eq!(editor.session.workspace()["documents"], ws["documents"]);

        // Owners can still edit the board locally. This invalidates the
        // previous evidence, and cancel must leave that manual edit intact.
        editor
            .session
            .request("object.update", proposal["params"].clone())
            .unwrap();
        let edited = editor.session.workspace();
        let stale = external(&mut editor, "task.next", &target).unwrap();
        assert_eq!(stale["stage"], "stale");
        assert!(external(&mut editor, "task.trial", &trial).is_err());
        editor.session.request("task.cancel", target).unwrap();
        assert_eq!(editor.session.workspace()["documents"], edited["documents"]);
        ensure_proposal_allowed(&editor, &pending["document_id"]).unwrap();
    }

    #[test]
    fn attached_search_requires_an_existing_task_and_cannot_authorize_itself() {
        let mut editor = Editor::default();
        editor
            .session
            .request("document.new", json!({"kind":"pcb"}))
            .unwrap();
        editor
            .session
            .request("board.outline", json!({"w":20_000_000,"h":15_000_000}))
            .unwrap();
        let track = |id: &str, x, y, x2, y2| {
            json!({"type":"track","id":id,"net":"IO","layer":"Top Layer","width":200_000,
                "x":x,"y":y,"x2":x2,"y2":y2})
        };
        let objects = json!([
            {"type":"footprint","id":"tap","name":"TP1","x":3_000_000,"y":0,
                "w":900_000,"h":900_000,"layer":"Top Layer"},
            {"type":"pad","id":"a","name":"a","net":"IO","x":-3_000_000,"y":0,
                "w":600_000,"h":600_000,"shape":"rect","layer":"Top Layer"},
            {"type":"pad","parent":"tap","id":"b","name":"b","net":"IO","x":3_000_000,"y":0,
                "w":600_000,"h":600_000,"shape":"rect","layer":"Top Layer"},
            track("a1",-3_000_000,0,-1_500_000,1_500_000),
            track("a2",-1_500_000,1_500_000,1_500_000,1_500_000),
            track("a3",1_500_000,1_500_000,3_000_000,0),
        ]);
        // Exercise task authorization on a legacy board. New designs may
        // introduce a footprint only through a published part.
        let mut data = editor.session.workspace()["documents"][0]["data"].take();
        data["objects"]
            .as_array_mut()
            .unwrap()
            .extend(objects.as_array().unwrap().iter().cloned());
        editor.session = pcb_session::design::DesignSession::default();
        editor
            .session
            .request(
                "document.recover_copy",
                json!({"name":"Legacy","kind":"pcb","data":data}),
            )
            .unwrap();
        let snapshot = editor.session.workspace();
        let doc = &snapshot["documents"][0];
        let mut args = json!({"document_id":doc["id"],"expected_revision":doc["revision"],
            "review":true,"steps":4});
        assert!(external(&mut editor, "task.auto", &args).is_err());
        args["task_id"] = json!("forged");
        assert!(external(&mut editor, "task.auto", &args).is_err());
        assert!(!editor.session.task_in_progress(&args));

        let task = editor
            .session
            .request(
                "task.create",
                json!({
                    "document_id":doc["id"],"expected_revision":doc["revision"],
                    "policy":{"movable":["TP1"],"nets":["IO"]},"objective":"优化 IO"
                }),
            )
            .unwrap();
        assert!(external(&mut editor, "task.auto", &args).is_err());
        args["task_id"] = task["task_id"].clone();
        args.as_object_mut().unwrap().remove("expected_revision");
        let mut changed = args.clone();
        changed["policy"] = json!({"movable":["U1"]});
        assert!(external(&mut editor, "task.auto", &changed).is_err());
        let result = external(&mut editor, "task.auto", &args).unwrap();
        assert_eq!(result["task_id"], task["task_id"]);
        assert_eq!(result["stage"], "review", "{}", result["search"]);
        assert!(result["review_fingerprint"].is_null());
        assert!(result["recommended_id"].is_null());
        assert!(external(&mut editor, "task.review", &args).is_err());
        assert!(external(&mut editor, "task.adopt", &args).is_err());
        assert_eq!(
            editor.session.workspace()["documents"],
            snapshot["documents"]
        );
    }

    #[test]
    fn session_reads_only_open_documents_and_has_no_direct_edit_methods() {
        let mut editor = Editor::default();
        let ws = editor
            .session
            .request("document.new", json!({"kind":"sch"}))
            .unwrap();
        let doc = &ws["documents"][0];
        let target = json!({"document_id":doc["id"]});
        assert_eq!(
            external(&mut editor, "document.get", &target).unwrap(),
            *doc
        );
        assert_eq!(
            external(&mut editor, "workspace.get", &json!({})).unwrap()["documents"],
            ws["documents"]
        );
        assert!(
            external(
                &mut editor,
                "document.get",
                &json!({"document_id":"closed"})
            )
            .is_err()
        );
        for method in [
            "view.capture",
            "view.describe",
            "board.width_review",
            "task.next",
            "task.trial",
            "board.simulate",
            "sheet.eco",
            "database.query",
        ] {
            assert!(validate_request(method, &json!({})).is_ok(), "{method}");
        }
        for method in [
            "document.open",
            "document.new",
            "document.save",
            "document.close",
            "document.activate",
            "document.rules",
            "document.undo",
            "project.link_board",
            "document.recover_copy",
            "sheet.apply_eco",
            "sheet.export",
            "parts.bind",
            "database.connect",
            "object.add",
            "object.update",
            "object.remove",
            "board.route",
            "board.width_trial",
            "board.optimize_power",
            "board.reroute_track",
            "board.export",
            "view.publish",
            "agent.approve",
            "agent.reject",
            "task.auto",
            "task.create",
            "task.review",
            "task.cancel",
            "task.adopt",
            "task.checkpoint",
            "task.resume",
            "agent.proposals",
            "edit.preview",
            "unknown.method",
        ] {
            assert!(validate_request(method, &target).is_err(), "{method}");
        }
        let direct =
            json!({"document_id":doc["id"],"object":{"type":"junction","id":"joint","x":1,"y":2}});
        assert!(external(&mut editor, "object.add", &direct).is_err());
        assert_eq!(editor.session.workspace()["documents"], ws["documents"]);
        assert!(editor.pending.is_empty());
    }

    #[test]
    fn session_does_not_accept_paths_in_queries_or_nested_proposals() {
        for method in [
            "sheet.bom",
            "sheet.netlist",
            "component.get",
            "component.sample",
            "component.validate",
            "view.capture",
            "document.validate",
            "board.simulate",
            "library.inspect",
            "database.inspect",
            "edit.propose",
            "task.trial",
            "task.auto",
        ] {
            for params in [
                json!({"path":"output.json"}),
                json!({"manifest_path":"model.json"}),
                json!({"params":{"updates":[{"changes":{"path":"file"}}]}}),
                json!({"params":{"object":{"manifest_path":"another.json"}}}),
                json!({"path":null}),
            ] {
                assert!(validate_request(method, &params).is_err(), "{method}");
            }
        }
    }

    #[test]
    fn proposals_cannot_change_their_target_or_approve_themselves() {
        let mut editor = Editor::default();
        let first = editor
            .session
            .request("document.new", json!({"kind":"sch"}))
            .unwrap()["active"]
            .clone();
        let ws = editor
            .session
            .request("document.new", json!({"kind":"sch"}))
            .unwrap();
        let mut proposal = json!({"document_id":first,"expected_revision":0,
            "method":"object.add","params":{"object":{"type":"junction","id":"joint","x":1,"y":2}}});
        for name in [
            "document.save",
            "edit.propose",
            "agent.approve",
            "board.route",
            "project.create",
        ] {
            let mut invalid = proposal.clone();
            invalid["method"] = json!(name);
            assert!(external(&mut editor, "edit.propose", &invalid).is_err());
        }
        for (key, value) in [
            ("document_id", ws["active"].clone()),
            ("expected_revision", json!(1)),
        ] {
            let mut invalid = proposal.clone();
            invalid["params"][key] = value;
            assert!(external(&mut editor, "edit.propose", &invalid).is_err());
        }
        assert!(editor.pending.is_empty());
        let pending = external(&mut editor, "edit.propose", &proposal).unwrap();
        assert_eq!(pending["params"]["document_id"], first);
        assert_eq!(pending["params"]["expected_revision"], 0);
        proposal["id"] = pending["id"].clone();
        assert!(external(&mut editor, "agent.approve", &proposal).is_err());
        assert_eq!(editor.pending.len(), 1);
        assert_eq!(editor.session.workspace()["documents"], ws["documents"]);
    }
}
