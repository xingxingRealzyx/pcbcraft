//! A session-owned snapshot of a selection, including its physical children and
//! referenced component bundles. A clipboard token detects another client's copy.
use super::{DesignSession, Document, text};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Debug)]
pub(super) struct Clipboard {
    token: String,
    kind: String,
    objects: Vec<Value>,
    models: Map<String, Value>,
    roots: Vec<String>,
}

fn records(data: &Value) -> Result<&[Value], String> {
    data["objects"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "文档缺少图元集合".into())
}

impl Clipboard {
    fn copy(doc: &Document, p: &Value) -> Result<Self, String> {
        if !matches!(doc.file.kind.as_str(), "sch" | "schlib" | "pcb" | "pcblib") {
            return Err("当前文档不支持图元复制".into());
        }
        let requested = p["ids"]
            .as_array()
            .ok_or("ids 应为选择的图元 ID 数组")?
            .iter()
            .map(|v| {
                v.as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("图元 ID 需要字符串")
            })
            .collect::<Result<HashSet<_>, _>>()?;
        if requested.is_empty() {
            return Err("请先选择要复制的图元".into());
        }
        let source = records(&doc.file.data)?;
        let selected: Vec<_> = source
            .iter()
            .filter(|o| o["id"].as_str().is_some_and(|id| requested.contains(id)))
            .collect();
        if selected.len() != requested.len() {
            return Err("部分选择的图元已不存在".into());
        }
        let footprints: HashSet<_> = selected
            .iter()
            .filter(|o| o["type"] == "footprint")
            .filter_map(|o| o["id"].as_str())
            .collect();
        let belongs = |o: &Value| {
            o["parent"]
                .as_str()
                .is_some_and(|id| footprints.contains(id))
        };
        let roots = selected
            .iter()
            .filter(|o| !belongs(o))
            .map(|o| text(o, "id").map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?;
        let objects: Vec<_> = source
            .iter()
            .filter(|o| o["id"].as_str().is_some_and(|id| requested.contains(id)) || belongs(o))
            .cloned()
            .collect();
        let mut models = Map::new();
        for o in &objects {
            if let Some(key) = o.get("model_key") {
                let key = key.as_str().ok_or("图元的模型键无效")?;
                let bundle = doc.file.data["models"]
                    .get(key)
                    .filter(|m| m.is_object())
                    .ok_or_else(|| format!("缺少图元 {} 引用的器件模型 {key}", o["id"]))?;
                if !models.contains_key(key) {
                    models.insert(key.to_owned(), bundle.clone());
                }
            }
        }
        Ok(Self {
            token: Uuid::now_v7().to_string(),
            kind: doc.file.kind.clone(),
            objects,
            models,
            roots,
        })
    }

    fn paste(&self, doc: &mut Document, p: &Value) -> Result<Value, String> {
        doc.writable()?;
        if self.kind != doc.file.kind {
            return Err(format!(
                "不能把 {} 图元粘贴到 {} 文档",
                self.kind, doc.file.kind
            ));
        }
        if p.get("clipboard_id").is_some() && text(p, "clipboard_id")? != self.token {
            return Err("剪贴板内容已更改，请重新复制".into());
        }
        let default_grid = if matches!(self.kind.as_str(), "sch" | "schlib") {
            1_270_000
        } else {
            250_000
        };
        let grid = doc.file.data["grid_nm"].as_i64().unwrap_or(default_grid);
        let delta = |key: &str| {
            p.get(key).map_or(Ok(grid), |v| {
                v.as_i64().ok_or_else(|| format!("{key} 需要纳米整数"))
            })
        };
        let offset = (delta("dx")?, delta("dy")?);

        let mut data = doc.file.data.clone();
        let model_keys = merge_models(&mut data, &self.models)?;
        let mut names: HashSet<String> = records(&data)?
            .iter()
            .filter(|o| is_instance(o))
            .filter_map(|o| o["name"].as_str().map(str::to_owned))
            .collect();
        let id_map: HashMap<_, _> = self
            .objects
            .iter()
            .map(|o| Ok::<_, String>((text(o, "id")?, Uuid::now_v7().to_string())))
            .collect::<Result<_, _>>()?;
        let mut designators = HashMap::new();
        for o in self.objects.iter().filter(|o| is_instance(o)) {
            let new = allocate(o["name"].as_str().unwrap_or("U1"), &mut names);
            designators.insert(text(o, "id")?, (o["name"].as_str().unwrap_or(""), new));
        }
        let items = data["objects"].as_array_mut().ok_or("文档没有图元集合")?;
        let mut inserted = Vec::with_capacity(self.objects.len());
        for original in &self.objects {
            let id = text(original, "id")?;
            let mut object = original.clone();
            let fields = object.as_object_mut().ok_or("无效图元")?;
            fields.insert("id".into(), json!(id_map[id]));
            fields.remove("source_instance");
            fields.remove("channel_path");
            if let Some((_, name)) = designators.get(id) {
                fields.insert("name".into(), json!(name));
            }
            if let Some(parent) = original["parent"].as_str() {
                if let Some(parent_id) = id_map.get(parent) {
                    fields.insert("parent".into(), json!(parent_id));
                    if let Some((old, new)) = designators.get(parent) {
                        if let Some(label) = pad_name(original, old, new) {
                            fields.insert("name".into(), json!(label));
                        }
                    }
                } else {
                    fields.remove("parent");
                }
            }
            if let Some(key) = original["model_key"].as_str() {
                fields.insert("model_key".into(), json!(model_keys[key]));
            }
            translate(&mut object, offset)?;
            inserted.push(id_map[id].clone());
            items.push(object);
        }
        doc.replace(data)?;
        let roots: Vec<_> = self
            .roots
            .iter()
            .map(|id| id_map[id.as_str()].as_str())
            .collect();
        Ok(
            json!({"document_id":doc.id,"revision":doc.file.revision,"count":inserted.len(),"ids":inserted,"root_ids":roots}),
        )
    }
}

// Only rewrite generated reference-number labels. User-defined pad names are
// independent of the footprint designator and must survive copy/paste verbatim.
fn pad_name(pad: &Value, before: &str, after: &str) -> Option<String> {
    if pad["type"] != "pad" {
        return None;
    }
    let number = pad["number"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| pad["number"].as_u64().map(|n| n.to_string()))?;
    (pad["name"] == format!("{before}-{number}")).then(|| format!("{after}-{number}"))
}

fn is_instance(o: &Value) -> bool {
    matches!(o["type"].as_str(), Some("component" | "footprint"))
}

pub(super) fn translate(object: &mut Value, (dx, dy): (i64, i64)) -> Result<(), String> {
    fn add(value: &mut Value, delta: i64) -> Result<(), String> {
        let moved = value
            .as_i64()
            .ok_or("图元坐标不是整数")?
            .checked_add(delta)
            .ok_or("粘贴坐标超出范围")?;
        *value = json!(moved);
        Ok(())
    }
    for (key, delta) in [("x", dx), ("y", dy), ("x2", dx), ("y2", dy)] {
        if let Some(value) = object.get_mut(key) {
            add(value, delta)?;
        }
    }
    if let Some(points) = object.get_mut("points") {
        for v in points.as_array_mut().ok_or("图元顶点无效")? {
            let pair = v
                .as_array_mut()
                .filter(|p| p.len() == 2)
                .ok_or("顶点需要坐标对")?;
            add(&mut pair[0], dx)?;
            add(&mut pair[1], dy)?;
        }
    }
    Ok(())
}

pub(super) fn allocate(original: &str, used: &mut HashSet<String>) -> String {
    let name = if original.trim().is_empty() {
        "U1"
    } else {
        original
    };
    if used.insert(name.to_owned()) {
        return name.to_owned();
    }
    let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &name[prefix.len()..];
    let width = if digits.starts_with('0') {
        digits.len()
    } else {
        0
    };
    let prefix = if prefix.is_empty() { "U" } else { prefix };
    for n in 1..=used.len() + 1 {
        let candidate = format!("{prefix}{n:0width$}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!("a finite set cannot occupy more names than it contains")
}

pub(super) fn merge_models(
    data: &mut Value,
    sources: &Map<String, Value>,
) -> Result<HashMap<String, String>, String> {
    let mut mapped = HashMap::new();
    if sources.is_empty() {
        return Ok(mapped);
    }
    if data["models"].is_null() {
        data["models"] = json!({});
    }
    let dest = data["models"]
        .as_object_mut()
        .ok_or("目标文档的器件模型集合无效")?;
    for (key, bundle) in sources {
        let final_key = if dest.get(key).is_some_and(|prior| prior != bundle) {
            if let Some((other, _)) = dest.iter().find(|(_, v)| *v == bundle) {
                other.clone()
            } else {
                let hash = format!(
                    "{:x}",
                    Sha256::digest(serde_json::to_vec(bundle).map_err(|e| e.to_string())?)
                );
                if dest.contains_key(&hash) {
                    (1..=dest.len() + 1)
                        .map(|i| format!("{hash}-{i}"))
                        .find(|candidate| !dest.contains_key(candidate))
                        .ok_or("无法为器件模型分配新键")?
                } else {
                    hash
                }
            }
        } else {
            key.clone()
        };
        dest.entry(final_key.clone())
            .or_insert_with(|| bundle.clone());
        mapped.insert(key.clone(), final_key);
    }
    Ok(mapped)
}

pub(super) fn request(
    session: &mut DesignSession,
    method: &str,
    p: &Value,
) -> Result<Value, String> {
    let idx = session.index(p, false)?;
    let doc = &session.docs[idx];
    doc.revision_check(p)?;
    if method == "document.clipboard_copy" {
        let copy = Clipboard::copy(doc, p)?;
        let receipt = json!({"clipboard_id":copy.token,"source_document_id":doc.id,"kind":copy.kind,"count":copy.objects.len()});
        session.clipboard = Some(copy);
        Ok(receipt)
    } else {
        let copy = session.clipboard.as_ref().ok_or("剪贴板为空")?;
        super::parts::require(
            session,
            &copy.kind,
            &json!({"objects":copy.objects,"models":copy.models}),
        )?;
        copy.paste(&mut session.docs[idx], p)
    }
}
