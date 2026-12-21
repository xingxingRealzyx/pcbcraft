//! Project templates, verified sheet linkage and isolated recovery tabs.
use super::{DesignSession, geometry, text};
use serde_json::{Value, json};
use uuid::Uuid;

pub(super) fn request(s: &mut DesignSession, method: &str, p: &Value) -> Result<Value, String> {
    if method == "project.link_board" {
        return link(s, p);
    }
    // Prepare all documents in a private workspace. A malformed template or snapshot
    // must never leave half a project, a dirty original, or a changed active tab.
    let mut batch = DesignSession::default();
    let name = text(p, "name")?.trim();
    if name.is_empty() {
        return Err("请输入名称".into());
    }
    if method == "project.create" {
        let kind = text(p, "template")?;
        let brief = p
            .get("brief")
            .map(super::requirements::normalize)
            .transpose()?;
        if !matches!(kind, "sheet" | "two_layer" | "multi_sheet" | "multi_layer") {
            return Err("不支持的工程模板".into());
        }
        if kind == "sheet"
            && ["layer_count", "layers", "board_thickness_nm"]
                .iter()
                .any(|k| p.get(*k).is_some())
        {
            return Err("原理图模板不包含铜层".into());
        }
        let id = Uuid::now_v7().to_string();
        let unit = match p["unit"].as_str() {
            Some("mil") => "mil",
            Some("mm") | None => "mm",
            _ => return Err("单位必须为 mm 或 mil".into()),
        };
        for suffix in if kind == "multi_sheet" {
            &["", "-Power", "-IO"][..]
        } else {
            &[""][..]
        } {
            batch.new_document(&json!({"name": format!("{name}{suffix}"),"kind":"sch"}))?;
        }
        let sheet = batch.docs[0].id.clone();
        if kind != "sheet" {
            batch.new_document(&json!({"name":name,"kind":"pcb"}))?;
            let board = &mut batch.docs.last_mut().ok_or("未创建板图")?.file.data;
            board["board_thickness_nm"] = json!(1_600_000);
            if kind == "multi_layer" && p.get("layer_count").is_none() && p.get("layers").is_none()
            {
                super::stackup::configure(board, &json!({"layer_count":4}))?;
            }
            super::requirements::configure_board(board, p, brief.as_ref())?;
            board["source_sheet"] = json!(sheet);
            board["grid_nm"] = json!(250_000);
            board["objects"] = json!([super::requirements::outline(brief.as_ref())]);
        }
        for doc in &mut batch.docs {
            if let Some(b) = &brief {
                doc.file.data["design_brief"] = b.clone();
            }
            doc.file.data["unit"] = json!(unit);
            doc.file.data["project"] = json!({"id":id,"name":name,"root_sheet":sheet});
            doc.file.check()?;
        }
        batch.active = Some(sheet);
    } else {
        let kind = text(p, "kind")?;
        let mut data = p["data"].clone();
        if !matches!(kind, "sch" | "pcb")
            || !data.is_object()
            || data.get("imported_kicad").is_some()
        {
            return Err("仅支持原生原理图或 PCB 快照".into());
        }
        geometry::check_storage(kind, &data)?;
        batch.new_document(&json!({"name":name,"kind":kind}))?;
        let doc = &mut batch.docs[0];
        data["design_id"] = json!(doc.id);
        // Retain instance IDs for explicit relinking, but never infer an ECO
        // target for a recovered tab from those shared IDs alone.
        data["detached"] = json!(true);
        if let Some(map) = data.as_object_mut() {
            map.remove("project");
            map.remove("source_sheet");
        }
        doc.file.data = data;
        doc.file.check()?;
    }
    s.docs.extend(batch.docs);
    s.active = batch.active;
    Ok(s.workspace())
}

fn link(s: &mut DesignSession, p: &Value) -> Result<Value, String> {
    let idx = s.index(p, false)?;
    let sheet = &s.docs[idx];
    if sheet.file.kind != "sch" || p["expected_revision"].as_u64() != Some(sheet.file.revision) {
        return Err("请重新选择当前原理图".into());
    }
    let key = sheet.file.data["design_id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("图纸缺少持久设计标识")?;
    let other = s.index(&json!({"document_id":text(p,"board_id")?}), false)?;
    let board = &s.docs[other];
    if board.file.kind != "pcb"
        || board.kicad_source.is_some()
        || board.read_only
        || p["board_revision"].as_u64() != Some(board.file.revision)
    {
        return Err("请选择最新的可编辑原生板图".into());
    }
    let checked = super::exchange::verify_links(&sheet.file.data, &board.file.data)?;
    if p.get("preview")
        .map_or(Some(true), Value::as_bool)
        .ok_or("preview 必须为布尔值")?
    {
        return Ok(
            json!({"matched":checked,"previous":board.file.data["source_sheet"],"source":key,
            "sheet_revision":sheet.file.revision,"board_revision":board.file.revision}),
        );
    }
    let mut data = board.file.data.clone();
    let fields = data.as_object_mut().ok_or("板图数据无效")?;
    fields.remove("detached");
    fields.remove("project");
    fields.insert("source_sheet".into(), json!(key));
    if let Some(project) = sheet.file.data.get("project") {
        fields.insert("project".into(), project.clone());
    }
    s.docs[other].replace(data)?;
    Ok(s.workspace())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atomic_template_and_recovery() {
        let mut s = DesignSession::default();
        let w = s
            .request(
                "project.create",
                json!({"name":"Lab","template":"multi_sheet","unit":"mil"}),
            )
            .unwrap();
        let d = &w["documents"];
        for bad in [
            json!({"template":"four","name":"bad"}),
            json!({"template":"sheet","name":" "}),
            json!({"template":"two_layer","name":"bad","unit":"ft"}),
        ] {
            assert!(s.request("project.create", bad).is_err());
            assert_eq!(s.workspace()["documents"], *d);
        }
        assert_eq!(d.as_array().unwrap().len(), 4);
        assert_eq!(d[3]["data"]["source_sheet"], d[0]["id"]);
        assert_eq!(d[1]["data"]["project"], d[3]["data"]["project"]);
        assert!(
            s.request(
                "document.recover_copy",
                json!({"kind":"pcb","name":"bad","data":{"objects":false}})
            )
            .is_err()
        );
        assert_eq!(s.workspace()["documents"], *d);
        let r = s
            .request(
                "document.recover_copy",
                json!({"kind":"pcb","name":"copy","data":d[3]["data"]}),
            )
            .unwrap();
        assert!(r["documents"][4]["path"].is_null());
        assert_ne!(r["documents"][4]["data"]["design_id"], d[3]["id"]);
        assert_eq!(r["documents"][3], d[3]);
        let mut args = json!({"board_id":r["active"],"document_id":d[0]["id"],"board_revision":0,"expected_revision":0});
        assert_eq!(
            s.request("project.link_board", args.clone()).unwrap()["matched"],
            0
        );
        args["preview"] = json!(false);
        let w = s.request("project.link_board", args.clone()).unwrap();
        assert_eq!(w["documents"][4]["data"]["source_sheet"], d[0]["id"]);
        assert!(s.request("project.link_board", args).is_err());
    }
    #[test]
    fn binding_preserves_reference_and_location() {
        let (_home, mut s) = crate::design::parts::fixture();
        s.request("document.new", json!({"kind":"sch"})).unwrap();
        crate::design::legacy_objects(
            &mut s,
            &json!([{"type":"component","x":10,"y":20,"w":120,"h":120,"id":"C","name":"C19"}]),
        );
        let before = s.workspace();
        let mut args =
            json!({"part_id":"C_0603","value":"2uF","id":"C","expected_revision":1,"preview":true});
        let preview = s.request("parts.bind", args.clone()).unwrap();
        assert_eq!(preview["component"]["name"], "C19");
        assert_eq!(preview["component"]["x"], 10);
        assert_eq!(before["documents"], s.workspace()["documents"]);
        args["preview"] = json!(false);
        let w = s.request("parts.bind", args.clone()).unwrap();
        assert_eq!(
            w["documents"][0]["data"]["objects"][0],
            preview["component"]
        );
        assert!(s.request("parts.bind", args).is_err());
        let mismatch = json!({"id":"C","part_id":"STM32F405RGT6","value":"MCU","expected_revision":2,"preview":false});
        assert!(
            s.request("parts.bind", mismatch)
                .unwrap_err()
                .contains("引脚")
        );
        assert_eq!(w["documents"], s.workspace()["documents"]);
        assert_eq!(
            s.request("document.undo", json!({})).unwrap()["documents"][0]["data"],
            before["documents"][0]["data"]
        );
    }
    fn sample() -> (tempfile::TempDir, DesignSession, Value) {
        let (home, mut s) = crate::design::parts::fixture();
        s.request("document.new", json!({"kind":"sch"})).unwrap();
        s.request(
            "parts.place",
            json!({"part_id":"C_0603","reference":"C1","x":0,"y":0}),
        )
        .unwrap();
        s.request("sheet.to_pcb", json!({})).unwrap();
        let args = json!({"document_id":s.docs[0].id,"board_id":s.docs[1].id,
           "expected_revision":s.docs[0].file.revision,"board_revision":s.docs[1].file.revision});
        (home, s, args)
    }

    #[test]
    fn duplicate_instance_cannot_discard_a_locked_footprint() {
        let (_home, mut s, mut args) = sample();
        let mut duplicate = s.docs[1].file.data["objects"][0].clone();
        duplicate["id"] = json!("duplicate");
        duplicate["locked"] = json!(true);
        crate::design::legacy_objects(&mut s, &json!([duplicate]));
        args["board_revision"] = json!(s.docs[1].file.revision);
        let before = s.workspace()["documents"].clone();
        for method in ["project.link_board", "sheet.eco", "sheet.apply_eco"] {
            assert!(
                s.request(method, args.clone())
                    .unwrap_err()
                    .contains("重复封装")
            );
        }
        args["preview"] = json!(false);
        assert!(s.request("project.link_board", args).is_err());
        assert_eq!(s.workspace()["documents"], before);
    }

    #[test]
    fn recovery_needs_explicit_relink_and_undo_restores_detachment() {
        let (_home, mut s, mut args) = sample();
        let original = s.docs[1].snapshot();
        let copy = s
            .request(
                "document.recover_copy",
                json!({"kind":"pcb","name":"copy","data":original["data"]}),
            )
            .unwrap();
        args["board_id"] = copy["active"].clone();
        args["board_revision"] = json!(0);
        assert_eq!(copy["documents"][2]["data"]["detached"], true);
        for method in ["sheet.eco", "sheet.apply_eco"] {
            assert!(s.request(method, args.clone()).is_err());
        }
        assert_eq!(
            s.request("project.link_board", args.clone()).unwrap()["matched"],
            1
        );
        assert_eq!(s.workspace()["documents"], copy["documents"]);
        args["preview"] = json!(false);
        let linked = s.request("project.link_board", args.clone()).unwrap();
        assert!(linked["documents"][2]["data"].get("detached").is_none());
        assert_eq!(s.docs[1].snapshot(), original);
        assert!(s.request("sheet.eco", args.clone()).is_err());
        args["board_revision"] = linked["documents"][2]["revision"].clone();
        let verified = s.request("sheet.eco", args.clone()).unwrap();
        assert_eq!(verified["changes"], json!([]));
        assert_eq!(verified["sheet_revision"], args["expected_revision"]);
        s.request("document.undo", json!({"document_id":args["board_id"]}))
            .unwrap();
        assert_eq!(s.docs[2].file.data, copy["documents"][2]["data"]);
        args["board_revision"] = json!(s.docs[2].file.revision);
        assert!(s.request("sheet.eco", args).is_err());
    }

    #[test]
    fn legacy_inference_requires_an_unambiguous_match() {
        let (_home, mut s, args) = sample();
        s.docs[1]
            .file
            .data
            .as_object_mut()
            .unwrap()
            .remove("source_sheet");
        assert!(s.request("sheet.eco", args.clone()).is_ok());
        let recovered = s
            .request(
                "document.recover_copy",
                json!({"kind":"sch","name":"copy",
            "data":s.docs[0].file.data}),
            )
            .unwrap();
        let mut recovered_args = args.clone();
        recovered_args["document_id"] = recovered["active"].clone();
        recovered_args["expected_revision"] = json!(0);
        assert!(s.request("sheet.eco", recovered_args).is_err());
        for key in ["name", "model_key", "source_instance"] {
            let original = s.docs[1].file.data["objects"][0][key].clone();
            s.docs[1].file.data["objects"][0][key] = json!("other");
            assert!(s.request("sheet.eco", args.clone()).is_err());
            assert!(s.request("project.link_board", args.clone()).is_err());
            s.docs[1].file.data["objects"][0][key] = original;
        }
        s.docs[1].file.data["objects"][0]["model_key"] = Value::Null;
        s.docs[0].file.data["objects"][0]["model_key"] = Value::Null;
        assert!(s.request("project.link_board", args).is_err());
    }

    #[test]
    fn revision_guards_cover_both_link_and_eco_targets() {
        let (_home, mut s, mut args) = sample();
        let preview = s.request("sheet.eco", args.clone()).unwrap();
        assert_eq!(preview["sheet_revision"], args["expected_revision"]);
        assert_eq!(preview["board_revision"], args["board_revision"]);
        args["preview"] = json!(false);
        for key in ["board_revision", "expected_revision"] {
            let mut missing = args.clone();
            missing.as_object_mut().unwrap().remove(key);
            for method in ["project.link_board", "sheet.apply_eco"] {
                assert!(s.request(method, missing.clone()).is_err());
            }
        }
        s.request(
            "object.add",
            json!({"document_id":args["document_id"],
           "object":{"type":"net_label","name":"NC","x":0,"y":0}}),
        )
        .unwrap();
        let before = s.workspace()["documents"].clone();
        for method in ["project.link_board", "sheet.eco", "sheet.apply_eco"] {
            assert!(s.request(method, args.clone()).is_err());
        }
        assert_eq!(s.workspace()["documents"], before);
        args["expected_revision"] = json!(s.docs[0].file.revision);
        assert!(s.request("sheet.eco", args.clone()).is_ok());
        s.request("object.add",json!({"document_id":args["board_id"],
            "object":{"id":"test","type":"via","x":0,"y":0,"net":"IO","diameter":500_000,"drill":200_000}})).unwrap();
        let after = s.workspace()["documents"].clone();
        for method in ["project.link_board", "sheet.eco", "sheet.apply_eco"] {
            assert!(s.request(method, args.clone()).is_err());
        }
        assert_eq!(s.workspace()["documents"], after);
    }

    #[test]
    fn binding_an_unsealed_wired_symbol_preserves_every_pin_anchor() {
        let (_home, mut s) = crate::design::parts::fixture();
        s.request("document.new", json!({"kind":"sch"})).unwrap();
        crate::design::legacy_objects(
            &mut s,
            &json!([
                {"type":"component","id":"legacy","name":"C1","x":0,"y":0,
                    "pins":[{"number":"1","x":-9_500_000,"y":0}]},
                {"type":"wire","x":-9_500_000,"y":0,"x2":-13_500_000,"y2":0},
                {"type":"net_label","name":"TEST","x":-13_500_000,"y":0}
            ]),
        );
        let before = s.request("sheet.netlist", json!({})).unwrap();
        assert_eq!(before["nets"][0]["name"], "TEST");
        assert_eq!(before["nets"][0]["pins"][0]["object_id"], "legacy");
        let mut args = json!({"id":"legacy","part_id":"C_0603","expected_revision":1});
        for preview in [true, false] {
            args["preview"] = json!(preview);
            assert!(
                s.request("parts.bind", args.clone())
                    .unwrap_err()
                    .contains("引脚")
            );
        }
        assert_eq!(s.request("sheet.netlist", json!({})).unwrap(), before);
        let (_dir, sample, _) = sample();
        let mut pins = sample.docs[0].file.data["objects"][0]["pins"]
            .as_array()
            .unwrap()
            .clone();
        pins.reverse();
        let component = &mut s.docs[0].file.data["objects"][0];
        component["pins"] = json!(pins);
        args["preview"] = json!(true);
        assert!(s.request("parts.bind", args.clone()).is_ok());
        pins.push(pins[0].clone());
        s.docs[0].file.data["objects"][0]["pins"] = json!(pins);
        assert!(s.request("parts.bind", args).is_err());
    }
}
