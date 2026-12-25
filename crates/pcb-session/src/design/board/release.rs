//! Prepare production plots in a private directory from one refilled snapshot.
//! A release is regenerated, matched against the reviewed manifest, then
//! published by an atomic no-replace rename. An imported projection is never
//! accepted as a complete manufacturing document.
mod assembly;
mod history;
mod jlc;
mod process;
mod reports;
pub(in crate::design) use jlc::pack as panel_pack;
pub(in crate::design) use process::inspect as panel_process;

use super::{Document, LcscSources, fabrication, produced_files, publish_directory, storage, text};
use crate::design::stackup;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

const GENERIC_FORMAT: &str = "pcbcraft.release/1";
const JLC_FORMAT: &str = "pcbcraft.release/2";
const MAX_PLOT_BYTES: u64 = 16 * 1024 * 1024;

fn drill_files(file: &crate::design::DesignFile, path: &Path) -> Result<Value, String> {
    let objects = file.data["objects"].as_array().ok_or("缺少板图对象")?;
    if objects
        .iter()
        .any(|o| o["type"] == "via" || (o["type"] == "pad" && o["drill"].as_i64().unwrap_or(0) > 0))
    {
        Ok(fabrication::export(file, "drill", path)?["drill_groups"].take())
    } else {
        Ok(json!([]))
    }
}

fn prepare(file: &crate::design::DesignFile, path: &Path) -> Result<Value, String> {
    let objects = file.data["objects"].as_array().ok_or("缺少板图对象")?;
    fabrication::export(file, "gerber", path)?;
    let drill_groups = drill_files(file, path)?;
    if objects.iter().any(|o| {
        o["type"] == "footprint" && o["dnp"] != true && o["exclude_from_pos_files"] != true
    }) {
        fabrication::export(file, "position", &path.join("Board-Position.csv"))?;
    }
    if objects
        .iter()
        .any(|o| o["type"] == "footprint" && o["exclude_from_bom"] != true)
    {
        fabrication::export(file, "bom", &path.join("Board-BOM.csv"))?;
    }
    Ok(drill_groups)
}

// Read staged files back before hashing. Return a bounded set of plot bytes
// for the native viewer. Never interpret document-controlled names as paths.
fn inspect(
    path: &Path,
    preview: bool,
    layers: &[String],
    drills: &Value,
) -> Result<(Vec<Value>, Value), String> {
    let mut files = vec![];
    let mut plots = json!({});
    let mut budget = MAX_PLOT_BYTES;
    let mut expected = std::collections::BTreeMap::new();
    for (i, name) in layers.iter().enumerate() {
        let side = if i == 0 {
            "Top"
        } else if i + 1 == layers.len() {
            "Bot"
        } else {
            "Inr"
        };
        expected.insert(
            format!("Board-{}.gbr", name.replace('.', "_")),
            format!("Copper,L{},{side}", i + 1),
        );
    }
    for d in drills.as_array().into_iter().flatten() {
        expected.insert(
            d["file"].as_str().ok_or("缺少钻孔文件名")?.to_owned(),
            d["file_function"]
                .as_str()
                .ok_or("缺少钻孔文件属性")?
                .to_owned(),
        );
    }
    for name in produced_files(path)? {
        let item = path.join(&name);
        let bytes = fs::metadata(&item).map_err(|e| e.to_string())?.len();
        let mut hash = Sha256::new();
        let (kind, start, end) = match name.extension().and_then(|e| e.to_str()) {
            Some("gbr") => ("gerber", "%TF.GenerationSoftware", "M02*\n"),
            Some("drl") => ("drill", "M48\n", "M30\n"),
            Some("csv") if name == Path::new("Board-BOM.csv") => {
                ("bom", "Ref,Val,Package,Fit", "\r\n")
            }
            Some("csv") => ("position", "Ref,Val,Package,PosX,PosY,Rot,Side", "\r\n"),
            _ => return Err("交付包包含未知的文件类型".into()),
        };
        let raw = fs::read_to_string(&item).map_err(|e| e.to_string())?;
        if !raw.starts_with(start) || !raw.ends_with(end) {
            return Err(format!("输出文件不完整：{}", name.display()));
        }
        let function = match kind {
            "gerber" | "drill" => {
                let header = raw.lines().nth(1).ok_or("缺少制造层属性")?;
                let role = header
                    .strip_prefix("%TF.FileFunction,")
                    .and_then(|s| s.strip_suffix("*%"))
                    .or_else(|| header.strip_prefix("; #@! TF.FileFunction,"))
                    .ok_or("制造层属性无效")?;
                match expected.remove(name.to_string_lossy().as_ref()) {
                    Some(v) if v == role => {}
                    None if kind == "gerber" && !role.starts_with("Copper,") => {}
                    _ => return Err(format!("制造层属性与叠层不符：{}", name.display())),
                }
                Some(role.to_owned())
            }
            _ => None,
        };
        hash.update(raw.as_bytes());
        if preview && bytes <= budget && matches!(kind, "gerber" | "drill") {
            budget -= bytes;
            plots[name.to_string_lossy().as_ref()] = Value::String(raw);
        }
        files.push(
            json!({"name":name,"kind":kind,"file_function":function,"bytes":bytes,"sha256":format!("{:x}",hash.finalize())}),
        );
    }
    if let Some((missing, _)) = expected.first_key_value() {
        return Err(format!("制造输出缺少 {missing}"));
    }
    Ok((files, plots))
}

fn destination(
    doc: &Document,
    p: &Value,
    preview: bool,
) -> Result<Option<std::path::PathBuf>, String> {
    if preview {
        return Ok(None);
    }
    if p["expected_revision"].as_u64() != Some(doc.file.revision) {
        return Err("交付需要匹配板图修订".into());
    }
    let path = storage::resolved(Path::new(text(p, "path")?))?;
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("目标目录已存在".into());
    }
    Ok(Some(path))
}

pub(super) fn run(doc: &Document, p: &Value, sources: &LcscSources) -> Result<Value, String> {
    if doc.kicad_source.is_some() || p.get("engine").is_some_and(|e| e != "pcbcraft") {
        return Err("交付包仅支持原生 PCB 文档".into());
    }
    let preview = p["preview"].as_bool().ok_or("请指定 preview")?;
    // Bind the original request to the preview hash, but never let a client
    // weaken the effective policy, including checks added by a vendor profile.
    let requested_block_warnings = p["block_warnings"]
        .as_bool()
        .ok_or("请指定 block_warnings")?;
    let dest = destination(doc, p, preview)?;
    let tmp = match dest.as_ref().and_then(|p| p.parent()) {
        Some(root) => tempfile::tempdir_in(root),
        None => tempfile::tempdir(),
    }
    .map_err(|e| e.to_string())?;
    let path = tmp.path().join("package");
    fs::create_dir(&path).map_err(|e| e.to_string())?;
    let mut prepared = doc.preview_copy();
    crate::design::engineering::refill(&mut prepared.file.data)?;
    let mut report = crate::design::engineering::drc(&prepared)?;
    let config = p
        .get("manufacturing")
        .map(jlc::Settings::parse)
        .transpose()?;
    let layers = stackup::names(&prepared.file.data);
    let mut manifest = json!({
        "format":GENERIC_FORMAT,"document_id":doc.id,"revision":doc.file.revision,
        "block_warnings":true,"requested_block_warnings":requested_block_warnings,
        "stackup":stackup::profile(&prepared.file.data),
        "board_sha256":format!("{:x}",Sha256::digest(serde_json::to_vec(&doc.file.data).map_err(|e|e.to_string())?))
    });
    let result = if let Some(config) = config {
        jlc::prepare(
            &prepared.file,
            &path,
            preview,
            &config,
            sources,
            &mut manifest,
            &mut report,
        )
    } else {
        prepare(&prepared.file, &path).and_then(|drills| {
            let (items, plots) = inspect(&path, preview, &layers, &drills)?;
            Ok((items, plots, drills))
        })
    };
    let (items, plots, drills) = match result {
        Ok(bundle) => bundle,
        Err(err) if preview => {
            report["valid"] = json!(false);
            report["diagnostics"]
                .as_array_mut()
                .ok_or("缺少检查结果")?
                .push(json!({"severity":"error","code":"FAB_OUTPUT","message":err}));
            (vec![], json!({}), json!([]))
        }
        Err(err) => return Err(err),
    };
    let ready = super::manufacturing_ready(&report) && !items.is_empty();
    // v2 persists only the reviewed data. Transient tab IDs change on every
    // --open and belong in the response, outside the hashed manifest.
    if manifest["format"] == JLC_FORMAT {
        manifest.as_object_mut().unwrap().remove("document_id");
        report.as_object_mut().unwrap().remove("document_id");
    }
    manifest["inspection"] = report;
    manifest["items"] = Value::Array(items);
    manifest["drill_groups"] = drills;
    if let Some(previous) = p.get("previous_manifest") {
        manifest["comparison"] = history::compare(&manifest, previous)?;
    }
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    let hash = format!("{:x}", Sha256::digest(&manifest_bytes));
    let mut files = vec![];
    if let Some(dest) = dest {
        if !ready {
            return Err("预检未通过，交付已阻止".into());
        }
        if text(p, "preview_sha256")? != hash {
            return Err("交付内容或策略已变化，请重新预检".into());
        }
        fs::write(path.join("manifest.json"), &manifest_bytes).map_err(|e| e.to_string())?;
        for item in manifest["items"].as_array().ok_or("缺少交付清单")? {
            files.push(dest.join(text(item, "name")?));
        }
        files.push(dest.join("manifest.json"));
        publish_directory(&path, &dest)?;
    }
    Ok(
        json!({"engine":"pcbcraft","document_id":doc.id,"revision":doc.file.revision,
        "format":"release","preview":preview,"ready":ready,"manifest":manifest,
        "preview_sha256":hash,"plots":plots,"files":files}),
    )
}

/// Validate manufacturing intent before it is frozen into a project plan.
pub fn validate_manufacturing(value: &Value) -> Result<(), String> {
    jlc::Settings::parse(value).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::DesignSession;

    fn fixture() -> (tempfile::TempDir, DesignSession) {
        let (dir, mut s) = crate::design::parts::fixture();
        s.request("document.new", json!({"kind":"sch","name":"Factory"}))
            .unwrap();
        s.request("parts.place", json!({"part_id":"R_0603","value":"1k"}))
            .unwrap();
        s.request("sheet.to_pcb", json!({})).unwrap();
        let id = s.docs[1].file.data["objects"][0]["id"].clone();
        s.request("object.update", json!({"id":id,"changes":{"x":800_000}}))
            .unwrap();
        s.request("object.add_many",json!({"objects":[
            {"id":"edge","type":"outline","x":0,"y":0,"w":20_000_000,"h":20_000_000},
            {"id":"v","type":"via","x":4_000_000,"y":4_000_000,"net":"B","diameter":700_000,"drill":300_000,"layer":"Top Layer"}
        ]})).unwrap();
        (dir, s)
    }

    fn held_preview(s: &mut DesignSession, mut p: Value, code: &str) -> Value {
        let temp = tempfile::tempdir().unwrap();
        let dest = temp.path().join("held");
        p["format"] = json!("release");
        p["path"] = json!(dest);
        p["preview"] = json!(true);
        p["block_warnings"] = json!(false);
        let preview = s.request("board.export", p.clone()).unwrap();
        let manifest = &preview["manifest"];
        let report = &manifest["inspection"];
        assert_eq!(manifest["block_warnings"], true);
        assert_eq!(manifest["requested_block_warnings"], false);
        assert_eq!(report["valid"], true, "{report}");
        assert!(
            report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["severity"] == "warning" && d["code"] == code),
            "{report}"
        );
        assert_eq!(preview["ready"], false);
        assert_eq!(preview["files"], json!([]));
        assert!(preview["plots"]["Board-F_Cu.gbr"].is_string());
        p["preview"] = json!(false);
        p["expected_revision"] = preview["revision"].clone();
        p["preview_sha256"] = preview["preview_sha256"].clone();
        assert!(
            s.request("board.export", p)
                .unwrap_err()
                .contains("交付已阻止")
        );
        assert!(fs::read_dir(temp.path()).unwrap().next().is_none());
        report["routing_quality"].clone()
    }

    #[test]
    fn warning_holds_native_release_and_production_exports_until_repaired() {
        let (_home, mut s) = fixture();
        s.request(
            "document.rules",
            json!({"rules":{"min_segment_length":600_000}}),
        )
        .unwrap();
        s.request(
            "object.add_many",
            json!({"objects":[
                {"id":"short","type":"track","layer":"F.Cu","net":"B","width":200_000,
                 "x":4_000_000,"y":4_000_000,"x2":4_500_000,"y2":4_000_000}
            ]}),
        )
        .unwrap();
        let snap = s.request("document.get", json!({})).unwrap();
        let quality = held_preview(&mut s, json!({}), "SHORT_SEGMENT");
        assert_eq!(quality["passed"], false);
        let temp = tempfile::tempdir().unwrap();
        let production = ["gerber", "drill", "position"];
        for format in production {
            let path = temp.path().join(format);
            for engine in ["pcbcraft", "kicad-cli"] {
                let error = s
                    .request(
                        "board.export",
                        json!({
                            "format":format,"engine":engine,"path":path,"strict":false
                        }),
                    )
                    .unwrap_err();
                assert!(
                    error.contains("布线验收未通过"),
                    "{format} {engine} {error}"
                );
                assert!(!path.exists());
            }
        }
        for format in ["svg", "step"] {
            let path = temp.path().join(format);
            s.request("board.export", json!({"format":format,"path":path}))
                .unwrap();
            assert!(path.is_file());
        }
        assert_eq!(s.request("document.get", json!({})).unwrap(), snap);
        s.request(
            "object.update",
            json!({"id":"short","changes":{"x2":5_000_000}}),
        )
        .unwrap();
        let release = s
            .request(
                "board.export",
                json!({"format":"release","preview":true,"block_warnings":false}),
            )
            .unwrap();
        assert_eq!(
            release["ready"], true,
            "{}",
            release["manifest"]["inspection"]
        );
        for format in production {
            let path = temp.path().join(format);
            s.request("board.export", json!({"format":format,"path":path}))
                .unwrap();
            assert!(path.exists());
        }
    }

    #[test]
    fn vendor_warning_blocks_an_otherwise_clean_board() {
        let (_home, mut s) = fixture();
        s.request(
            "object.add_many",
            json!({"objects":[
                {"id":"near","type":"pad","layer":"F.Cu","net":"C","x":5_250_000,
                 "y":4_000_000,"w":800_000,"h":800_000,"shape":"rect","mount":"smd"}
            ]}),
        )
        .unwrap();
        let quality = held_preview(
            &mut s,
            json!({"manufacturing":{
                "profile":"jlcpcb","process":{"via_mask_gap_nm":1_000_000}
            }}),
            "VIA_MASK_CLEARANCE",
        );
        assert_eq!(quality["passed"], true);
    }

    #[test]
    fn release_requires_current_preview_and_publishes_all_files_together() {
        let (_home, mut s) = fixture();
        let temp = tempfile::tempdir().unwrap();
        let dest = temp.path().join("release");
        let snap = s.request("document.get", json!({})).unwrap();
        let mut p = json!({"format":"release","preview":true,"block_warnings":false,"path":dest,"expected_revision":snap["revision"]});
        let trial = s.request("board.export", p.clone()).unwrap();
        assert_eq!(trial["ready"], true, "{}", trial["manifest"]["inspection"]);
        assert!(trial["files"].as_array().unwrap().is_empty());
        assert!(trial["plots"]["Board-F_Paste.gbr"].is_string());
        assert!(trial["plots"]["Board-PTH.drl"].is_string());
        assert!(!dest.exists());
        p["preview"] = json!(false);
        p["preview_sha256"] = json!("wrong");
        assert!(s.request("board.export", p.clone()).is_err());
        assert!(!dest.exists());
        p["preview_sha256"] = trial["preview_sha256"].clone();
        p["block_warnings"] = json!(true);
        assert!(s.request("board.export", p.clone()).is_err());
        assert!(!dest.exists());
        p["block_warnings"] = json!(false);
        let release = s.request("board.export", p.clone()).unwrap();
        assert_eq!(release["manifest"], trial["manifest"]);
        assert!(dest.join("manifest.json").is_file());
        for row in release["manifest"]["items"].as_array().unwrap() {
            let data = fs::read(dest.join(row["name"].as_str().unwrap())).unwrap();
            assert_eq!(row["sha256"], format!("{:x}", Sha256::digest(data)));
        }
        assert!(s.request("board.export", p).is_err());
        assert_eq!(s.request("document.get", json!({})).unwrap(), snap);
    }

    #[test]
    fn jlc_release_reads_back_zip_and_reports_and_rejects_stale_options() {
        use std::io::Read;
        let (_home, mut s) = fixture();
        let temp = tempfile::tempdir().unwrap();
        let dest = temp.path().join("jlc");
        let snap = s.request("document.get", json!({})).unwrap();
        let mut p = json!({"format":"release","manufacturing":{"profile":"jlcpcb","assembly":{}},
            "block_warnings":false,"preview":true,"path":dest,"expected_revision":snap["revision"]});
        let preview = s.request("board.export", p.clone()).unwrap();
        let manifest = &preview["manifest"];
        assert_eq!(preview["ready"], true, "{}", manifest["inspection"]);
        assert_eq!(manifest["manufacturing"]["geometry"]["holes"], 1);
        assert_eq!(
            manifest["manufacturing"]["assembly"]["placements"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(preview["files"], json!([]));
        assert!(!dest.exists());
        p["preview"] = json!(false);
        p["preview_sha256"] = preview["preview_sha256"].clone();
        let mut changed = p.clone();
        changed["manufacturing"]["process"] = json!({"mask":"blue"});
        assert!(s.request("board.export", changed).is_err());
        assert!(!dest.exists());
        let delivery = s.request("board.export", p.clone()).unwrap();
        assert_eq!(&delivery["manifest"], manifest);
        assert_eq!(delivery["files"].as_array().unwrap().len(), 10);
        let mut archive =
            zip::ZipArchive::new(fs::File::open(dest.join("PCB/Board-JLCPCB-Gerber.zip")).unwrap())
                .unwrap();
        assert_eq!(archive.len(), preview["plots"].as_object().unwrap().len());
        for member in manifest["manufacturing"]["plots"].as_array().unwrap() {
            let mut raw = String::new();
            let name = member["archive_name"].as_str().unwrap();
            archive
                .by_name(name)
                .unwrap()
                .read_to_string(&mut raw)
                .unwrap();
            assert!(matches!(
                Path::new(name).extension().and_then(|s| s.to_str()),
                Some("drl" | "gbr")
            ));
            assert!(!raw.contains("%TF."));
            assert_eq!(preview["plots"][member["name"].as_str().unwrap()], raw);
        }
        for item in manifest["items"].as_array().unwrap() {
            let name = item["name"].as_str().unwrap();
            let bytes = fs::read(dest.join(name)).unwrap();
            assert_eq!(item["sha256"], format!("{:x}", Sha256::digest(&bytes)));
            if Path::new(name).extension().is_some_and(|e| e == "pdf") {
                assert!(bytes.starts_with(b"%PDF-"));
                assert!(bytes.windows(5).any(|s| s == b"%%EOF"));
            }
        }
        p["preview"] = json!(true);
        p["previous_manifest"] = json!(dest.join("manifest.json"));
        p["manufacturing"] = json!({"profile":"jlcpcb"});
        let bare = s.request("board.export", p.clone()).unwrap();
        let cmp = &bare["manifest"]["comparison"];
        assert_eq!(cmp["board_changed"], false);
        assert_eq!(cmp["settings_changed"], true);
        assert_eq!(bare["manifest"]["items"].as_array().unwrap().len(), 5);
        assert_eq!(
            cmp["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r["status"] == "removed")
                .count(),
            4
        );
        assert!(
            cmp["plots"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["status"] == "unchanged")
        );
        p["manufacturing"]["assembly"] = json!({"require_lcsc":true});
        let hold = s.request("board.export", p).unwrap();
        assert_eq!(hold["ready"], false);
        assert_eq!(s.request("document.get", json!({})).unwrap(), snap);
    }

    #[test]
    fn via_mask_threshold_is_pinned_without_changing_cam() {
        let (_home, mut session) = fixture();
        let mut req = json!({"format":"release","preview":true,"block_warnings":true,
            "manufacturing":{"profile":"jlcpcb","process":{"mask":"green"}}});
        let off = session.request("board.export", req.clone()).unwrap();
        req["manufacturing"]["process"]["via_mask_gap_nm"] = json!(100_000);
        let on = session.request("board.export", req).unwrap();
        assert_eq!(on["ready"], true, "{}", on["manifest"]["inspection"]);
        assert_eq!(on["plots"], off["plots"]);
        assert_ne!(on["preview_sha256"], off["preview_sha256"]);
    }

    #[test]
    fn an_order_only_mask_reminder_does_not_block_strict_preflight() {
        let (_home, mut session) = fixture();
        let mut req = json!({"format":"release","preview":true,"block_warnings":true,
            "manufacturing":{"profile":"jlcpcb","process":{"mask":"pink"}}});
        let pink = session.request("board.export", req.clone()).unwrap();
        let diag = &pink["manifest"]["inspection"]["diagnostics"];
        assert_eq!(pink["ready"], true, "{diag}");
        assert!(
            diag.as_array()
                .unwrap()
                .iter()
                .any(|d| d["code"] == "JLC_MASK_REVIEW" && d["severity"] == "info")
        );
        req["manufacturing"]["process"]["mask"] = json!("green");
        let green = session.request("board.export", req).unwrap();
        assert_eq!(green["plots"], pink["plots"]);
        assert_ne!(green["preview_sha256"], pink["preview_sha256"]);
    }

    #[test]
    fn jlc_defaults_have_one_fingerprint_across_desktop_and_cli() {
        let (_home, mut session) = fixture();
        let mut p = json!({"format":"release","preview":true,"block_warnings":true,
            "manufacturing":{"profile":"jlcpcb","assembly":{}}});
        let cli = session.request("board.export", p.clone()).unwrap();
        p["manufacturing"] =
            serde_json::from_str(include_str!("../../../../../docs/examples/jlcpcb.json")).unwrap();
        let desktop = session.request("board.export", p).unwrap();
        assert!(cli["preview_sha256"].is_string());
        assert_eq!(cli["preview_sha256"], desktop["preview_sha256"]);
    }

    #[test]
    fn errors_cannot_be_overridden_for_package() {
        let (_home, mut s) = fixture();
        s.request("object.add_many", json!({"objects":[{"id":"fail","type":"via","net":"B","x":0,"y":0,"diameter":700_000,"drill":300_000,"layer":"Top Layer"}]})).unwrap();
        let p = json!({"format":"release","preview":true,"block_warnings":false});
        let trial = s.request("board.export", p).unwrap();
        assert_eq!(trial["ready"], false);
        assert!(
            trial["manifest"]["inspection"]["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["code"] == "COPPER_SHORT")
        );
    }
}
