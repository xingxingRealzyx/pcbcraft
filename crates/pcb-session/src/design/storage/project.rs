//! On-disk project members. In memory and on standalone export a document
//! remains a complete v1 `DesignFile`. Only fully reproducible fills may be omitted.
use super::{DesignFile, mesh_cache, persist_bytes};
use crate::design::rebuild_pours;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const PROJECT_FORMAT: &str = "pcbcraft.project/1";

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Scope {
    Project,
    Collection,
}

impl Scope {
    fn root(self, path: &Path) -> Result<&Path> {
        let parent = path.parent().ok_or("图纸缺少工程目录")?;
        match self {
            Self::Project => Ok(parent),
            Self::Collection => parent.parent().ok_or_else(|| "工程组缺少根目录".into()),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Storage {
    scope: Scope,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    models: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pours: Option<Proof>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    source: String,
    mesh: String,
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn checked_hash(s: &str) -> Result<()> {
    if s.len() != 64
        || !s
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
    {
        return Err("工程存储摘要格式无效".into());
    }
    Ok(())
}

fn model_dir(root: &Path, create: bool) -> Result<PathBuf> {
    let dir = root.join("models");
    if create
        && let Err(e) = fs::create_dir(&dir)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(format!("创建模型目录失败：{e}"));
    }
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("模型目录缺失或为符号链接".into());
    }
    Ok(dir)
}

fn model_bytes(path: &Path, digest: &str) -> Result<Vec<u8>> {
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(format!("模型快照缺失或不是普通文件：{digest}"));
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if hash(&bytes) != digest {
        return Err(format!("模型快照校验失败：{digest}"));
    }
    Ok(bytes)
}

fn store_models(file: &mut DesignFile, root: &Path) -> Result<BTreeMap<String, String>> {
    let mut refs = BTreeMap::new();
    let Some(models) = file.data["models"].as_object().filter(|m| !m.is_empty()) else {
        return Ok(refs);
    };
    let dir = model_dir(root, true)?;
    for (key, model) in models {
        let bytes = serde_json::to_vec(model).map_err(|e| e.to_string())?;
        let digest = hash(&bytes);
        let dest = dir.join(format!("{digest}.json"));
        // Several boards can be saved concurrently. An existing immutable
        // snapshot is reusable only after checking its complete contents.
        if dest.symlink_metadata().is_err()
            && let Err(err) = persist_bytes(&dest, &bytes, None)
            && dest.symlink_metadata().is_err()
        {
            return Err(err);
        }
        model_bytes(&dest, &digest)?;
        refs.insert(key.clone(), digest);
    }
    file.data.as_object_mut().unwrap().remove("models");
    Ok(refs)
}

fn load_models(file: &mut DesignFile, root: &Path, refs: &BTreeMap<String, String>) -> Result<()> {
    if refs.is_empty() {
        return Ok(());
    }
    if file.data.get("models").is_some() {
        return Err("图纸不能同时保存模型与模型引用".into());
    }
    let dir = model_dir(root, false)?;
    let mut models = serde_json::Map::new();
    for (key, digest) in refs {
        checked_hash(digest)?;
        let bytes = model_bytes(&dir.join(format!("{digest}.json")), digest)?;
        let model: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        models.insert(key.clone(), model);
    }
    file.data["models"] = Value::Object(models);
    Ok(())
}

fn filled(o: &Value) -> bool {
    o["type"] == "zone" && o["filled"] == true
}

// The digest covers the full input, including board rules, thermal settings,
// object order and model references. Indexes are unambiguous even after sorting.
fn source_hash(data: &Value, models: &BTreeMap<String, String>) -> Result<String> {
    serde_json::to_vec(&(data, models))
        .map(|b| hash(&b))
        .map_err(|e| e.to_string())
}

fn mesh_bytes(source: &str, polygons: &[&Value]) -> Result<Vec<u8>> {
    serde_json::to_vec(&(source, polygons)).map_err(|e| e.to_string())
}

fn omit_verified(data: &mut Value, models: &BTreeMap<String, String>) -> Result<Option<Proof>> {
    if data.get("imported_kicad").is_some() || data.get("teardrops").is_some() {
        return Ok(None);
    }
    let rows = data["objects"].as_array_mut().ok_or("缺少图元")?;
    if rows
        .iter()
        .any(|z| filled(z) && !z["filled_polygons"].is_array())
    {
        return Ok(None);
    }
    let saved: Vec<_> = rows
        .iter_mut()
        .enumerate()
        .filter(|(_, z)| filled(z))
        .map(|(i, z)| {
            (
                i,
                z.as_object_mut()
                    .unwrap()
                    .remove("filled_polygons")
                    .unwrap(),
            )
        })
        .collect();
    if saved.is_empty() {
        return Ok(None);
    }
    let source = source_hash(data, models)?;
    let bytes = mesh_bytes(&source, &saved.iter().map(|(_, v)| v).collect::<Vec<_>>())?;
    let mesh = hash(&bytes);
    if mesh_cache::get(&mesh).is_none() {
        let mut replay = data.clone();
        if rebuild_pours(&mut replay).is_err()
            || saved
                .iter()
                .any(|(i, original)| &replay["objects"][*i]["filled_polygons"] != original)
        {
            // Includes hand-edited or out-of-date meshes: preserve all of them.
            for (i, original) in saved {
                data["objects"][i]["filled_polygons"] = original;
            }
            return Ok(None);
        }
        mesh_cache::put(&mesh, &bytes);
    }
    Ok(Some(Proof { source, mesh }))
}

fn restore_pours(data: &mut Value, models: &BTreeMap<String, String>, proof: &Proof) -> Result<()> {
    checked_hash(&proof.mesh)?;
    let source = source_hash(data, models)?;
    if proof.source != source {
        return Err("工程覆铜输入已变化，无法复用旧铜面".into());
    }
    let rows = data["objects"].as_array().ok_or("缺少图元")?;
    let indexes: Vec<_> = rows
        .iter()
        .enumerate()
        .filter(|(_, z)| filled(z))
        .map(|(i, _)| i)
        .collect();
    if indexes.is_empty()
        || indexes
            .iter()
            .any(|&i| rows[i].get("filled_polygons").is_some())
    {
        return Err("覆铜重建记录与图纸不符".into());
    }
    let cached = mesh_cache::get(&proof.mesh).and_then(|bytes| {
        let (key, items): (String, Vec<Value>) = serde_json::from_slice(&bytes).ok()?;
        (key == source && items.len() == indexes.len() && items.iter().all(Value::is_array))
            .then_some(items)
    });
    let meshes = if let Some(polys) = cached {
        polys
    } else {
        let mut rebuilt = data.clone();
        rebuild_pours(&mut rebuilt)?;
        let bytes = mesh_bytes(
            &source,
            &indexes
                .iter()
                .map(|&i| &rebuilt["objects"][i]["filled_polygons"])
                .collect::<Vec<_>>(),
        )?;
        if hash(&bytes) != proof.mesh {
            return Err("重建铜面与保存记录不一致，已中止打开".into());
        }
        mesh_cache::put(&proof.mesh, &bytes);
        indexes
            .iter()
            .map(|&i| rebuilt["objects"][i]["filled_polygons"].take())
            .collect()
    };
    for (i, poly) in indexes.into_iter().zip(meshes) {
        data["objects"][i]["filled_polygons"] = poly;
    }
    Ok(())
}

pub(super) fn hydrate(path: &Path, file: &mut DesignFile) -> Result<()> {
    if file.version != 2 {
        return Ok(());
    }
    if file.format != "pcbcraft.design"
        || !matches!(file.kind.as_str(), "sch" | "pcb")
        || !file.data.is_object()
    {
        return Err("无效的工程图纸".into());
    }
    let meta: Storage =
        serde_json::from_value(file.extra.remove("storage").ok_or("缺少工程存储记录")?)
            .map_err(|e| e.to_string())?;
    if meta.models.is_empty() && meta.pours.is_none() {
        return Err("空工程存储记录".into());
    }
    if meta.pours.is_none() && incomplete(&file.data) {
        return Err("已填充的铜区缺少实铜数据或恢复记录".into());
    }
    if let Some(proof) = &meta.pours {
        if file.kind != "pcb" {
            return Err("只有 PCB 可重建铜面".into());
        }
        restore_pours(&mut file.data, &meta.models, proof)?;
    }
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    load_models(file, meta.scope.root(&path)?, &meta.models)?;
    file.version = 1;
    Ok(())
}

fn incomplete(data: &Value) -> bool {
    data["objects"].as_array().is_some_and(|rows| {
        rows.iter()
            .any(|row| filled(row) && !row["filled_polygons"].is_array())
    })
}

fn encode(path: &Path, doc: &DesignFile, scope: Scope) -> Result<Vec<u8>> {
    doc.check()?;
    if !matches!(doc.kind.as_str(), "sch" | "pcb")
        || doc.extra.contains_key("storage")
        || incomplete(&doc.data)
    {
        return super::standalone(doc);
    }
    let mut file = doc.clone();
    let models = store_models(&mut file, scope.root(path)?)?;
    let pours = if file.kind == "pcb" {
        omit_verified(&mut file.data, &models)?
    } else {
        None
    };
    if models.is_empty() && pours.is_none() {
        return super::standalone(doc);
    }
    file.version = 2;
    file.extra.insert(
        "storage".to_owned(),
        json!(Storage {
            scope,
            models,
            pours
        }),
    );
    let mut output = serde_json::to_vec(&file).map_err(|e| e.to_string())?;
    output.push(b'\n');
    Ok(output)
}

/// Save an ordinary project member. The snapshot directory can belong to this
/// project or the enclosing collection of sibling projects.
pub fn write_project_document(path: &Path, doc: &DesignFile, model_root: &Path) -> Result<()> {
    let path = super::resolved(path)?;
    let root = model_root.canonicalize().map_err(|e| e.to_string())?;
    let scope = if Scope::Project.root(&path)? == root {
        Scope::Project
    } else if Scope::Collection.root(&path)? == root {
        Scope::Collection
    } else {
        return Err("模型目录必须位于当前工程或直接上级工程组".into());
    };
    let bytes = encode(&path, doc, scope)?;
    persist_bytes(&path, &bytes, None)
}

pub(super) fn resave(path: &Path, doc: &DesignFile, previous: &[u8]) -> Result<Vec<u8>> {
    #[derive(Deserialize)]
    struct Header {
        version: u32,
        storage: Option<Value>,
    }
    if matches!(doc.kind.as_str(), "sch" | "pcb") {
        let path = super::resolved(path)?;
        let header: Header = serde_json::from_slice(previous).map_err(|e| e.to_string())?;
        if header.version == 2 {
            let meta: Storage = serde_json::from_value(header.storage.ok_or("缺少工程存储记录")?)
                .map_err(|e| e.to_string())?;
            return encode(&path, doc, meta.scope);
        }
        if let Some(parent) = path.parent()
            && let Ok(bytes) = fs::read(parent.join("project.json"))
            && let Ok(manifest) = serde_json::from_slice::<Value>(&bytes)
            && manifest["format"] == PROJECT_FORMAT
            && manifest["documents"].as_array().is_some_and(|entries| {
                entries.iter().any(|e| {
                    e["file"] == doc.name
                        && e["design_id"] == doc.data["design_id"]
                        && e["kind"] == doc.kind
                })
            })
        {
            return encode(&path, doc, Scope::Project);
        }
    }
    super::standalone(doc)
}

/// Validate a complete set of linked sheets and boards without retaining a second
/// copy of the geometry and model snapshots of each document.
#[derive(Default, Debug)]
pub struct ProjectLinks {
    members: BTreeMap<String, Link>,
}

#[derive(Debug)]
struct Link {
    board: bool,
    project: Option<Value>,
    source: Option<String>,
    detached: bool,
}

impl ProjectLinks {
    pub fn add(&mut self, file: &DesignFile) -> Result<()> {
        let data = &file.data;
        let id = crate::design::text(data, "design_id")?;
        if self.members.contains_key(id) {
            return Err(format!("重复的设计标识 {id}"));
        }
        let board = match file.kind.as_str() {
            "sch" => false,
            "pcb" => true,
            _ => return Err("工程只能包含原生原理图和 PCB".into()),
        };
        let source = data
            .get("source_sheet")
            .map(|_| crate::design::text(data, "source_sheet").map(String::from))
            .transpose()?;
        self.members.insert(
            id.to_owned(),
            Link {
                board,
                project: data.get("project").cloned(),
                source,
                detached: data["detached"] == true,
            },
        );
        Ok(())
    }

    pub fn check(&self) -> Result<()> {
        let mut roots = BTreeMap::new();
        for doc in self.members.values() {
            if let Some(project) = doc.project.as_ref() {
                let id = crate::design::text(project, "id")?;
                let key = crate::design::text(project, "root_sheet")?;
                let root = self.members.get(key).ok_or("工程缺少主图纸")?;
                if root.board
                    || root.project.as_ref() != Some(project)
                    || roots.insert(id, key).is_some_and(|old| old != key)
                    || doc.detached
                    || (doc.board && doc.source.is_none())
                {
                    return Err("工程主图纸关联不一致".into());
                }
            }
            if let Some(key) = &doc.source {
                let source = self.members.get(key).ok_or("工程缺少关联的原理图")?;
                if !doc.board
                    || doc.detached
                    || source.board
                    || doc.project.is_some() && doc.project != source.project
                {
                    return Err("PCB 与原理图的关联无效".into());
                }
            }
        }
        Ok(())
    }
}
