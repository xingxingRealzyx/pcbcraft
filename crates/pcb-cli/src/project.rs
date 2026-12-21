//! Portable native project directories. The manifest records stable design IDs,
//! not transient tab IDs. Saving never rebinds or marks a source tab clean.
use crate::operations::text;
use pcb_session::design::{DesignFile, DesignSession, publish_directory};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

const FORMAT: &str = "pcbcraft.project/1";
const MANIFEST: &str = "project.json";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    active: String,
    documents: Vec<Member>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Member {
    file: String,
    kind: String,
    design_id: String,
}

pub fn request(session: &mut DesignSession, method: &str, params: &Value) -> Result<Value, String> {
    let path = Path::new(text(params, "path")?);
    match method {
        "project.save" => save(session, params, path),
        "project.open" => {
            if !session.workspace()["documents"]
                .as_array()
                .unwrap()
                .is_empty()
            {
                return Err("打开工程目录需要空会话，请先保存并关闭当前文档".into());
            }
            // A bad last page must never partially populate the live session.
            let loaded = load(path)?;
            *session = loaded;
            Ok(session.workspace())
        }
        _ => Err(format!("未知工程命令 {method}")),
    }
}

fn extension(kind: &str) -> Result<&'static str, String> {
    match kind {
        "pcb" => Ok("PcbDoc"),
        "sch" => Ok("SchDoc"),
        _ => Err("工程只能包含原生原理图和 PCB".into()),
    }
}

fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty()
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
        || matches!(name, "." | "..")
    {
        return Err("工程成员只能使用不含路径的文件名".into());
    }
    Ok(())
}

fn available_name(file: &DesignFile, used: &mut HashSet<String>) -> Result<String, String> {
    check_name(&file.name)?;
    let ext = extension(&file.kind)?;
    let original = Path::new(&file.name);
    let stem = if original
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case(ext) || s.eq_ignore_ascii_case("json"))
    {
        original
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("文件名无效")?
    } else {
        &file.name
    };
    let mut name = format!("{stem}.{ext}");
    let mut suffix = 2;
    while !used.insert(name.to_lowercase()) {
        name = format!("{stem}-{suffix}.{ext}");
        suffix += 1;
    }
    Ok(name)
}

fn native(doc: &Value) -> bool {
    matches!(doc["kind"].as_str(), Some("sch" | "pcb"))
        && doc["data"].get("imported_kicad").is_none()
}

fn project_id(doc: &Value) -> Option<&str> {
    doc["data"]["project"]["id"].as_str()
}

// sheet.to_pcb can produce a linked board without its own project metadata.
// Resolve through its source sheet, including older links based on file paths.
fn group<'a>(doc: &'a Value, docs: &'a [Value]) -> Option<&'a str> {
    project_id(doc).or_else(|| {
        let key = doc["data"]["source_sheet"].as_str()?;
        docs.iter()
            .find(|d| {
                d["kind"] == "sch"
                    && (d["data"]["design_id"] == key || d["path"] == key || d["id"] == key)
            })
            .and_then(project_id)
    })
}

fn selection<'a>(ws: &'a Value, params: &Value) -> Result<(Vec<&'a Value>, &'a Value), String> {
    let docs = ws["documents"].as_array().unwrap();
    let all = params
        .get("all")
        .map_or(Some(false), Value::as_bool)
        .ok_or("all 必须为布尔值")?;
    let target = params.get("document_id").unwrap_or(&ws["active"]);
    let anchor = docs
        .iter()
        .find(|doc| doc["id"] == *target && native(doc))
        .or_else(|| {
            if all
                && params.get("document_id").is_none()
                && params.get("expected_revision").is_none()
            {
                docs.iter().find(|doc| native(doc))
            } else {
                None
            }
        })
        .ok_or("请指定已打开的原生原理图或 PCB")?;
    if params
        .get("expected_revision")
        .is_some_and(|v| v.as_u64() != anchor["revision"].as_u64())
    {
        return Err("指定文档修订已经改变，请重新确认后再导出".into());
    }
    let id = group(anchor, docs);
    let selected: Vec<_> = docs
        .iter()
        .filter(|doc| native(doc) && (all || id.is_none() || group(doc, docs) == id))
        .collect();
    let active = selected
        .iter()
        .copied()
        .find(|doc| doc["id"] == ws["active"])
        .unwrap_or(anchor);
    Ok((selected, active))
}

fn stable_id(doc: &Value) -> Result<&str, String> {
    let data = &doc["data"];
    if data.get("design_id").is_some() {
        text(data, "design_id")
    } else {
        text(doc, "id")
    }
}

fn save(session: &DesignSession, params: &Value, path: &Path) -> Result<Value, String> {
    if path.symlink_metadata().is_ok() {
        return Err("工程目录已存在，请指定新目录".into());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let stage = temp.path().join("project");
    fs::create_dir(&stage).map_err(|e| e.to_string())?;
    let ws = session.workspace();
    let (docs, active) = selection(&ws, params)?;
    let mut manifest = Manifest {
        format: FORMAT.into(),
        active: stable_id(active)?.into(),
        documents: vec![],
    };
    let mut used = HashSet::new();
    for doc in &docs {
        let mut file = session.native_file(text(doc, "id")?)?.clone();
        file.name = available_name(&file, &mut used)?;
        let id = stable_id(doc)?;
        file.data["design_id"] = json!(id);
        if let Some(old) = file.data["source_sheet"].as_str()
            && let Some(sheet) = docs.iter().find(|d| {
                d["kind"] == "sch" && d["path"] == old && d["data"].get("design_id").is_none()
            })
        {
            file.data["source_sheet"] = json!(stable_id(sheet)?);
        }
        let dest = stage.join(&file.name);
        write_json(&dest, &file)?;
        manifest.documents.push(Member {
            file: file.name,
            kind: file.kind,
            design_id: id.into(),
        });
    }
    write_json(&stage.join(MANIFEST), &manifest)?;
    // Check the exact serialized bytes with the same reader used by project.open.
    load(&stage)?;
    publish_directory(&stage, path)?;
    Ok(
        json!({"path":path,"manifest":path.join(MANIFEST),"active":manifest.active,"documents":manifest.documents}),
    )
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let mut file = fs::File::create_new(path).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| e.to_string())
}

fn local_file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    check_name(name)?;
    let path = dir.join(name);
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(format!("工程成员 {name} 缺失或不是普通文件"));
    }
    Ok(path)
}

fn load(path: &Path) -> Result<DesignSession, String> {
    let root = path.canonicalize().map_err(|e| e.to_string())?;
    let raw = fs::read(local_file(&root, MANIFEST)?).map_err(|e| e.to_string())?;
    let manifest: Manifest =
        serde_json::from_slice(&raw).map_err(|e| format!("工程清单无效，{e}"))?;
    if manifest.format != FORMAT || manifest.documents.is_empty() {
        return Err("无效或不受支持的工程清单".into());
    }
    let mut session = DesignSession::default();
    let mut names = HashSet::new();
    let mut active = None;
    for member in manifest.documents {
        let name = &member.file;
        let ext = extension(&member.kind)?;
        if !name
            .to_ascii_lowercase()
            .ends_with(&format!(".{}", ext.to_ascii_lowercase()))
            || !names.insert(name.to_lowercase())
        {
            return Err(format!("工程成员文件名重复或扩展名不符，{name}"));
        }
        let file_path = local_file(&root, name)?;
        let opened = session.request("document.open", json!({"path":file_path}))?;
        let tab = text(&opened, "active")?;
        let doc = session.native_file(tab)?;
        if doc.name != *name
            || doc.kind != member.kind
            || text(&doc.data, "design_id")? != member.design_id
        {
            return Err(format!("文档与工程清单中的标识不符，{name}"));
        }
        if member.design_id == manifest.active {
            active = Some(tab.to_owned());
        }
    }
    check_links(&session.workspace())?;
    let active = active.ok_or("工程清单缺少有效的活动页")?;
    session.request(
        "document.activate",
        json!({"id":active,"include_documents":false}),
    )?;
    Ok(session)
}

fn check_links(workspace: &Value) -> Result<(), String> {
    let docs = workspace["documents"].as_array().unwrap();
    let mut designs = HashMap::new();
    for doc in docs {
        let key = stable_id(doc)?;
        if designs.insert(key, doc).is_some() {
            return Err(format!("重复的设计标识 {key}"));
        }
    }
    let mut roots = HashMap::new();
    for doc in docs {
        let data = &doc["data"];
        if let Some(project) = data.get("project") {
            let id = text(project, "id")?;
            let key = text(project, "root_sheet")?;
            let root = designs.get(key).ok_or("工程缺少主图纸")?;
            if root["kind"] != "sch"
                || root["data"]["project"] != *project
                || roots.insert(id, key).is_some_and(|old| old != key)
                || data["detached"] == true
                || (doc["kind"] == "pcb" && data.get("source_sheet").is_none())
            {
                return Err("工程主图纸关联不一致".into());
            }
        }
        if data.get("source_sheet").is_some() {
            let key = text(data, "source_sheet")?;
            let source = designs.get(key).ok_or("工程缺少关联的原理图")?;
            if doc["kind"] != "pcb"
                || data["detached"] == true
                || source["kind"] != "sch"
                || (data.get("project").is_some() && project_id(doc) != project_id(source))
            {
                return Err("PCB 与原理图的关联无效".into());
            }
        }
    }
    Ok(())
}
