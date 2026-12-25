use crate::{
    commands::{self, Design},
    desktop::Connection,
    history::Timeline,
    operations,
};
use pcb_session::design::{DesignSession, desktop::live_read, read_design};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, BufRead, Write},
    path::Path,
    process::ExitCode,
};

pub fn status(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Default)]
struct Session {
    native: DesignSession,
    desktop: Option<Connection>,
    examples: Vec<tempfile::TempDir>,
    history: Timeline,
}
impl Session {
    fn example(&mut self, params: &Value) -> Result<Value, String> {
        let path = match operations::text(params, "example")? {
            "ne555" => {
                let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
                let generated = self
                    .native
                    .request("library.example", json!({"path":dir.path().join("NE555")}))?;
                self.examples.push(dir);
                generated["project_path"].clone()
            }
            "stickhub" => {
                json!(operations::stickhub().ok_or("找不到 StickHub，请设置 PCBCRAFT_STICKHUB")?)
            }
            _ => return Err("example 可选 ne555 或 stickhub".into()),
        };
        self.native.request("document.open", json!({"path":path}))
    }
    fn check_task_access(&self, method: &str, params: &Value) -> Result<(), String> {
        if self.native.task_in_progress(params)
            && !method.starts_with("task.")
            && !live_read(method)
            && !matches!(
                method,
                "board.drc"
                    | "edit.preview"
                    | "query.measure"
                    | "system.info"
                    | "document.activate"
                    | "document.open"
                    | "document.new"
                    | "document.close"
            )
        {
            return Err(
                "当前板正在优化，请用 task.trial 提交候选，采纳或取消任务后再编辑、保存".into(),
            );
        }
        Ok(())
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        if !params.is_object() && !params.is_null() {
            return Err("请求参数必须为 JSON 对象".into());
        }
        if method == "query.probe" {
            let workspace = match &self.desktop {
                Some(conn) => conn.request("workspace.get", &json!({}))?,
                None => self.native.workspace(),
            };
            return crate::probe::request(&workspace, &params);
        }
        if operations::snapshot_method(method) {
            let args = operations::target(&params);
            let doc = match &self.desktop {
                Some(conn) => conn.request("document.get", &args)?,
                None => self.native.request("document.get", args)?,
            };
            return operations::snapshot(method, &doc, params);
        }
        if let Some(conn) = &self.desktop {
            if !live_read(method) && !matches!(method, "edit.propose" | "task.trial" | "task.auto")
            {
                return Err(format!("{method} 不允许在 --attach 会话中执行"));
            }
            return conn.request(method, &params);
        }
        self.check_task_access(method, &params)?;
        match method {
            "object.move" | "object.rotate" | "object.align" | "object.distribute"
            | "object.pad_array" => {
                let result = crate::layout::request(&mut self.native, method, &params)?;
                if self.history.active() && params["preview"] != true {
                    self.history.update(method, &result);
                }
                Ok(result)
            }
            "project.antenna" | "project.plan" | "project.compare" | "project.simulate"
            | "project.verify" | "project.iterate" | "project.publish" => {
                crate::gate::run(method, params)
            }
            "project.save" | "project.open" => {
                crate::project::request(&mut self.native, method, &params)
            }
            "project.create" if params.get("path").is_some() => {
                if !self.native.workspace()["documents"]
                    .as_array()
                    .unwrap()
                    .is_empty()
                {
                    return Err(
                        "新建并写出工程目录需要空会话，已有工作区请使用 project.save".into(),
                    );
                }
                let mut staging = DesignSession::default();
                staging.request(method, params.clone())?;
                let directory = operations::text(&params, "path")?;
                crate::project::request(&mut staging, "project.save", &json!({"path":directory}))?;
                crate::project::request(
                    &mut self.native,
                    "project.open",
                    &json!({"path":directory}),
                )
            }
            "query.measure" => operations::measure(&params),
            "system.info" => Ok(operations::system_info()),
            "simulation.compare" => operations::compare(params),
            "example.open" => self.example(&params),
            "snapshot.restore" => {
                let file = read_design(Path::new(operations::text(&params, "path")?))?;
                self.native.request(
                    "document.recover_copy",
                    json!({
                        "name":params["name"].as_str().unwrap_or(&file.name),
                        "kind":file.kind,"data":file.data
                    }),
                )
            }
            name if name.starts_with("history.") => {
                let doc = if name == "history.video" && params.get("archive").is_some() {
                    None
                } else {
                    Some(
                        self.native
                            .request("document.get", operations::target(&params))?,
                    )
                };
                self.history.request(name, &params, doc.as_ref())
            }
            "view.describe" | "view.capture" | "edit.propose" => {
                Err(format!("{method} 需要 --attach 指定正在运行的桌面会话"))
            }
            _ => {
                let result = self.native.request(method, params)?;
                if self.history.active() {
                    self.history.update(method, &self.native.workspace());
                }
                Ok(result)
            }
        }
    }
}

pub fn design(args: &Design) -> Result<(), String> {
    if args.list {
        let mut methods = commands::methods();
        if args.attach.is_some() {
            methods.retain(|v| v["attached"] == true);
        }
        println!("{}", Value::Array(methods));
        return Ok(());
    }
    let mut session = Session {
        desktop: args.attach.as_deref().map(Connection::load).transpose()?,
        ..Session::default()
    };
    for path in &args.open {
        session.request("document.open", json!({"path":path}))?;
    }
    if args.batch {
        return run(&mut session, args.fail_fast);
    }
    single(&mut session, args)
}

fn single(session: &mut Session, args: &Design) -> Result<(), String> {
    let method = args.method.as_deref().unwrap_or("workspace.get");
    let p = commands::input(&args.params)?;
    if method.starts_with("task.") {
        if session.desktop.is_none() && method != "task.auto" {
            return Err(format!("{method} 需要在同一 pcb design --batch 会话内运行"));
        }
        if commands::batch_only(method) {
            return Err(format!("{method} 不允许在 --attach 会话中执行"));
        }
    }
    if commands::batch_only(method) || (method == "history.video" && p.get("archive").is_none()) {
        return Err(format!(
            "{method} 需要在同一 pcb design --batch 会话内录制，已有记录可用 pcb history video --archive 读取"
        ));
    }
    if let Some(path) = &args.result {
        if args.save_as.as_ref() == Some(path)
            || p.get("path")
                .and_then(Value::as_str)
                .is_some_and(|s| Path::new(s) == path)
        {
            return Err("结果文件需要与设计或导出文件使用不同的路径".into());
        }
    }
    if args
        .result
        .as_ref()
        .is_some_and(|path| path.symlink_metadata().is_ok())
    {
        return Err("结果文件已存在".into());
    }
    if let Some(path) = &args.save_as {
        let edit = commands::methods()
            .iter()
            .any(|e| e["method"] == method && e["effect"] == "edit");
        let creates = matches!(
            method,
            "document.new"
                | "document.open"
                | "document.recover_copy"
                | "snapshot.restore"
                | "sheet.to_pcb"
        );
        if !(edit || creates || method == "example.open" && p["example"] == "stickhub")
            || path.symlink_metadata().is_ok()
            || p["preview"] == true
            || method == "project.link_board" && p["preview"] != false
            || p.get("document_id").is_some()
        {
            return Err("--save-as 只允许将活动文档的实际操作另存为新文件".into());
        }
    }
    let mut r = session.request(method, p)?;
    if method == "task.auto" && session.desktop.is_none() {
        r["checkpoint"] = session.request(
            "task.checkpoint",
            json!({"document_id":r["document_id"],"task_id":r["task_id"]}),
        )?;
    }
    if let Some(path) = &args.save_as {
        if r["committed"] == false || r["routed"] == false {
            return Err(format!("编辑未提交，未另存文件。操作结果 {r}"));
        }
        let saved = session.request("document.save_as", json!({"path":path,"overwrite":false}))?;
        let doc = saved["documents"]
            .as_array()
            .and_then(|v| v.iter().find(|d| d["id"] == saved["active"]))
            .ok_or("已保存，但未能读取活动文档信息")?;
        r = json!({"result":r,"saved":{"path":doc["path"],"revision":doc["revision"],"id":doc["id"]}});
    }
    if let Some(path) = &args.result {
        operations::store(path, &r)?;
        println!("{}", json!({"method":method,"path":path}));
    } else {
        println!("{r}");
    }
    if method == "project.antenna" && r["status"] != "MESH_ONLY" && r["ready_for_layout"] != true {
        return Err("HOLD · 尚无完整且达标的天线方案，请查看 options".into());
    }
    if method == "project.simulate" && r["recorded"] != true {
        return Err("HOLD · 未采集完整射频证据，请检查各工况及缺项".into());
    }
    if method == "project.compare" && r["recommended"].is_null() {
        return Err("HOLD · 无候选通过工程验收，详见 candidates".into());
    }
    if matches!(method, "project.verify" | "project.iterate") && r["passed"] != true {
        return Err("HOLD · 工程验收未通过，请检查报告中的 blockers".into());
    }
    // Write diagnostics before returning a failing exit status to CI. Rule
    // previews and routing plans remain queries on work in progress.
    if (method == "board.routing_audit"
        || method == "board.drc" && r.get("routing_quality").is_some())
        && r["routing_quality"]["passed"] != true
    {
        return Err("HOLD · 布线质量未通过，请检查 routing_quality 和 diagnostics".into());
    }
    Ok(())
}

// A batch may explicitly retain a result and bind typed JSON values from it.
// Never interpret arbitrary strings inside a document or substitute a method name.
type Results = HashMap<String, Value>;

fn resolve(row: &mut Value, results: &Results) -> Result<Value, String> {
    if let Some(alias) = row.get("as") {
        let name = alias
            .as_str()
            .filter(|s| !s.is_empty() && !s.contains('#'))
            .ok_or("as 需要不包含 # 的非空名称")?;
        if results.contains_key(name) {
            return Err(format!("结果名称重复 {name}"));
        }
        if results.len() >= 64 {
            return Err("批处理最多命名 64 个结果".into());
        }
    }
    if let Some(expect) = row.get("expect") {
        let checks = expect
            .as_object()
            .ok_or("expect 必须为 JSON 指针到期望值的对象")?;
        if checks
            .keys()
            .any(|key| !key.is_empty() && !key.starts_with('/'))
        {
            return Err("expect 指针需要以 / 开头或为空".into());
        }
    }
    let mut params = row.get_mut("params").map_or_else(|| json!({}), Value::take);
    if let Some(bind) = row.get("bind") {
        let target = params.as_object_mut().ok_or("bind 需要对象参数")?;
        for (key, value) in bind.as_object().ok_or("bind 必须是对象")? {
            if target.contains_key(key) {
                return Err(format!("重复参数 {key}"));
            }
            let (name, pointer) = value
                .as_str()
                .and_then(|s| s.split_once('#'))
                .ok_or("bind 需要 名称#/JSON指针")?;
            let data = results
                .get(name)
                .and_then(|r| r.pointer(pointer))
                .ok_or_else(|| format!("找不到批处理结果 {name}#{pointer}"))?;
            target.insert(key.clone(), data.clone());
        }
    }
    Ok(params)
}

fn run(session: &mut Session, fail_fast: bool) -> Result<(), String> {
    let mut out = io::stdout().lock();
    let mut results = Results::new();
    for (i, line) in io::stdin().lock().lines().enumerate() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let mut alias = None;
        let reply = serde_json::from_str::<Value>(&line)
            .map_err(|e| e.to_string())
            .and_then(|mut r| {
                let params = resolve(&mut r, &results)?;
                alias = r["as"].as_str().map(str::to_owned);
                let method = r["method"].as_str().ok_or("missing method")?;
                let value = session.request(method, params)?;
                if let Some(checks) = r["expect"].as_object() {
                    for (pointer, expected) in checks {
                        if value.pointer(pointer) != Some(expected) {
                            return Err(format!(
                                "{method} 已执行，结果不满足 expect {pointer} = {expected}"
                            ));
                        }
                    }
                }
                Ok(value)
            });
        let failed = reply.is_err();
        match reply {
            Ok(value) => {
                let sent = writeln!(out, "{{\"result\":{value}}}");
                if let Some(name) = alias {
                    results.insert(name, value);
                }
                sent
            }
            Err(err) => writeln!(out, "{}", json!({"error":err})),
        }
        .and_then(|()| out.flush())
        .map_err(|e| e.to_string())?;
        if failed && fail_fast {
            return Err(format!("批处理在第 {} 行停止", i + 1));
        }
    }
    Ok(())
}

pub fn board_drc(path: &Path, json: bool) -> ExitCode {
    let mut session = DesignSession::default();
    match session
        .request("document.open", json!({"path":path}))
        .and_then(|_| session.request("board.drc", json!({})))
    {
        Ok(r) => {
            let passed =
                r["valid"] == true && r.get("routing_quality").is_none_or(|q| q["passed"] == true);
            if json {
                println!("{r}");
            } else {
                if let Some(rows) = r["diagnostics"].as_array() {
                    for item in rows {
                        println!(
                            "{}  {}  {}",
                            item["severity"], item["code"], item["message"]
                        );
                    }
                }
                println!(
                    "{} · {}",
                    r["engine"],
                    if passed {
                        "DRC 通过"
                    } else {
                        "HOLD · 存在未解决的规则问题"
                    }
                );
            }
            if passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(e) => status(Err(e)),
    }
}
