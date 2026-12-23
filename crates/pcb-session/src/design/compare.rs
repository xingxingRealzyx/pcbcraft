//! Compare in-memory native revisions. Reports never carry binary models, source
//! paths or document snapshots. An imported review contributes only annotations.
use super::{DesignSession, Document, text};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const FORMAT: &str = "pcbcraft.review/1";

fn hash(v: &Value) -> String {
    format!("{:x}", Sha256::digest(v.to_string().as_bytes()))
}
fn sensitive(s: &str) -> bool {
    s.len() > 160 || s.contains(['/', '\\']) || s.chars().any(char::is_control)
}
fn name_for_report(s: &str) -> String {
    if sensitive(s) {
        format!("#{}", &hash(&json!(s))[..16])
    } else {
        s.to_owned()
    }
}
fn brief(v: Option<&Value>, field: &str) -> Value {
    match v {
        None => json!({"absent":true}),
        Some(v)
            if v.is_array()
                || v.is_object()
                || v.as_str().is_some_and(sensitive)
                || [
                    "path", "file", "url", "secret", "token", "password", "binary", "payload",
                    "source", "base64",
                ]
                .iter()
                .any(|k| field.to_ascii_lowercase().contains(k)) =>
        {
            json!({"sha256":hash(v)})
        }
        Some(v) => v.clone(),
    }
}
fn index(v: &Value) -> Result<BTreeMap<&str, &Value>, String> {
    let mut by_id = BTreeMap::new();
    for o in v["objects"].as_array().ok_or("缺少对象列表")? {
        if by_id.insert(text(o, "id")?, o).is_some() {
            return Err("对象 ID 重复，不能可靠比较".into());
        }
    }
    Ok(by_id)
}
fn fields(a: &Value, b: &Value, skip: &[&str]) -> Vec<Value> {
    let keys = [a, b]
        .into_iter()
        .filter_map(Value::as_object)
        .flat_map(serde_json::Map::keys)
        .collect::<BTreeSet<_>>();
    keys.into_iter()
        .filter(|k| !skip.contains(&k.as_str()) && a.get(*k) != b.get(*k))
        .map(|k| json!({"field":name_for_report(k),"before":brief(a.get(k),k),"after":brief(b.get(k),k)}))
        .collect()
}
fn changes(a: &Value, b: &Value) -> Result<Vec<Value>, String> {
    let mut out = vec![];
    let old = index(a)?;
    let new = index(b)?;
    let mut settings = fields(a, b, &["objects"]);
    if !a["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|o| &o["id"])
        .filter(|id| new.contains_key(id.as_str().unwrap_or_default()))
        .eq(b["objects"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|o| &o["id"])
            .filter(|id| old.contains_key(id.as_str().unwrap_or_default())))
    {
        settings.push(json!({"field":"object_order","before":brief(Some(&a["objects"]),"objects"),"after":brief(Some(&b["objects"]),"objects")}));
    }
    if !settings.is_empty() {
        out.push(json!({"key":"document","kind":"modified","type":"document","label":"Document","fields":settings}));
    }
    for id in old
        .keys()
        .chain(new.keys())
        .copied()
        .collect::<BTreeSet<_>>()
    {
        let (left, right, kind) = match (old.get(id), new.get(id)) {
            (Some(x), Some(y)) if x != y => (*x, *y, "modified"),
            (Some(x), None) => (*x, &Value::Null, "removed"),
            (None, Some(y)) => (&Value::Null, *y, "added"),
            _ => continue,
        };
        let obj = if right.is_null() { left } else { right };
        let label = ["name", "net", "value", "library"]
            .into_iter()
            .filter_map(|f| obj[f].as_str())
            .find(|s| !s.is_empty())
            .unwrap_or(id);
        let id = name_for_report(id);
        out.push(json!({"key":format!("object/{id}"),"id":id,"label":name_for_report(label),"type":name_for_report(obj["type"].as_str().unwrap_or("object")),"kind":kind,"fields":fields(left,right,&["id"])}));
    }
    Ok(out)
}
fn verify_notes(
    review: &Value,
    changes: &[Value],
    kind: &str,
    a: &str,
    b: &str,
) -> Result<Value, String> {
    if review["format"] != FORMAT
        || review["kind"] != kind
        || review["base_sha256"] != a
        || review["current_sha256"] != b
    {
        return Err("评审文件与比较的两个版本不符，请重新核对".into());
    }
    let notes = review["notes"].as_object().ok_or("需要评审备注对象")?;
    let keys = changes
        .iter()
        .filter_map(|x| x["key"].as_str())
        .collect::<BTreeSet<_>>();
    if notes.iter().any(|(k, n)| {
        !keys.contains(k.as_str()) || n.as_str().is_none_or(|s| s.chars().count() > 1000)
    }) {
        return Err("请核对评审对象及备注长度".into());
    }
    Ok(review["notes"].clone())
}
pub(super) fn request(s: &DesignSession, d: &Document, p: &Value) -> Result<Value, String> {
    let native = |o: &Document| {
        matches!(o.file.kind.as_str(), "pcb" | "sch")
            && o.kicad_source.is_none()
            && o.file.data.get("imported_kicad").is_none()
    };
    if !native(d) {
        return Err("只能比较原生原理图或 PCB".into());
    }
    match p.get("scope").map(Value::as_str) {
        Some(Some("project")) => return project(s, d, p),
        None | Some(Some("document")) => {}
        _ => return Err("scope 仅支持 document 或 project".into()),
    }
    let (base, name, revision) = if p.get("baseline_id").is_some() {
        let id = text(p, "baseline_id")?;
        let other = s.docs.iter().find(|x| x.id == id).ok_or("找不到基准文档")?;
        if !native(other) || other.file.kind != d.file.kind || d.id == id {
            return Err("请选择另一个同类原生文档".into());
        }
        if let Some(r) = p.get("baseline_revision") {
            other.revision_check(&json!({"expected_revision":r}))?;
        }
        (
            &other.file.data,
            &other.file.name,
            Some(other.file.revision),
        )
    } else {
        if p.get("baseline_revision").is_some() {
            return Err("需要提供 baseline_id".into());
        }
        (
            d.saved_data
                .as_ref()
                .ok_or("请先保存或打开另一个同类文档")?,
            &d.file.name,
            d.saved_revision,
        )
    };
    let current = &d.file.data;
    let changes = changes(base, current)?;
    let base_hash = hash(base);
    let current_hash = hash(current);
    let notes = if let Some(review) = p.get("review") {
        verify_notes(review, &changes, &d.file.kind, &base_hash, &current_hash)?
    } else {
        json!({})
    };
    Ok(
        json!({"format":FORMAT,"kind":d.file.kind,"baseline":name_for_report(name),"baseline_revision":revision,
        "current":name_for_report(&d.file.name),"revision":d.file.revision,"base_sha256":base_hash,"current_sha256":current_hash,
        "same_design":base["design_id"].is_string()&&base["design_id"]==current["design_id"],
        "changes":changes,"notes":notes}),
    )
}

// The workspace does not have an on-disk manifest of closed members. Limit
// this mode to the two complete sets of open native revisions and report them.
fn project(session: &DesignSession, active: &Document, params: &Value) -> Result<Value, String> {
    if params.get("baseline_id").is_some() || params.get("baseline_revision").is_some() {
        return Err("工程对比仅使用各图纸上次保存的版本".into());
    }
    let project = text(&active.file.data["project"], "id")?;
    let mut docs = BTreeMap::new();
    for doc in &session.docs {
        let current = &doc.file.data;
        if !matches!(doc.file.kind.as_str(), "sch" | "pcb")
            || (current["project"]["id"] != project
                && !doc
                    .saved_data
                    .as_ref()
                    .is_some_and(|saved| saved["project"]["id"] == project))
        {
            continue;
        }
        let base = doc.saved_data.as_ref().ok_or("请先保存工程内的全部图纸")?;
        let id = text(current, "design_id")?;
        if base["design_id"] != id
            || current.get("imported_kicad").is_some()
            || docs.insert(id, (doc, base)).is_some()
        {
            return Err("图纸标识不唯一或已更改，请关闭同一图纸的其他版本".into());
        }
    }
    let mut rows = Vec::new();
    let mut members = Vec::new();
    let mut old = Vec::new();
    let mut new = Vec::new();
    for (id, (doc, base)) in docs {
        let file = &doc.file;
        let name = name_for_report(&file.name);
        let key = hash(&json!([file.kind, id]));
        let before = hash(base);
        let after = hash(&file.data);
        old.push(json!([key, before]));
        new.push(json!([key, after]));
        members.push(json!({"document":name,"kind":file.kind,"key":key,
            "baseline_revision":doc.saved_revision,"revision":file.revision,
            "base_sha256":before,"current_sha256":after}));
        for mut row in changes(base, &file.data)? {
            let original = text(&row, "key")?;
            row["key"] = json!(format!("{key}/{original}"));
            row["document"] = json!(name);
            rows.push(row);
        }
    }
    let base_hash = hash(&Value::Array(old));
    let current_hash = hash(&Value::Array(new));
    let notes = match params.get("review") {
        Some(report) => verify_notes(report, &rows, "project", &base_hash, &current_hash)?,
        None => json!({}),
    };
    Ok(
        json!({"format":FORMAT,"kind":"project","scope":"open_project_documents",
        "members":members,"base_sha256":base_hash,"current_sha256":current_hash,"same_design":true,
        "changes":rows,"notes":notes}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keyed_diff_and_model_privacy() {
        let a = json!({"objects":[{"type":"pad","id":"1","x":2},{"type":"track","id":"t"}],"models":{"m":"PRIVATE-BODY"}});
        let b =
            json!({"objects":[{"type":"pad","id":"1","x":3},{"type":"via","id":"2"}],"models":{}});
        let rows = changes(&a, &b).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[1]["fields"][0]["before"], 2);
        assert_eq!(rows[2]["kind"], "added");
        assert_eq!(rows[3]["kind"], "removed");
        assert!(!json!(&rows).to_string().contains("PRIVATE-BODY"));
        assert!(changes(&a, &a).unwrap().is_empty());
        let c = json!({"objects":[{"type":"component","id":"4","library":"/mock/secret-model.step","source_path":"secret.step","name":"~/secret"}]});
        assert!(
            !json!(changes(&a, &c).unwrap())
                .to_string()
                .contains("secret")
        );
        let mut r = json!({"format":FORMAT,"kind":"pcb","base_sha256":"a","current_sha256":"b","notes":{"object/1":"ok"}});
        assert!(verify_notes(&r, &rows, "pcb", "a", "b").is_ok());
        assert!(verify_notes(&r, &rows, "pcb", "b", "a").is_err());
        r["notes"]["object/unknown"] = json!("?");
        assert!(verify_notes(&r, &rows, "pcb", "a", "b").is_err());
    }
}
