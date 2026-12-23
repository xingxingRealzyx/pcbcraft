//! Population choices use instance IDs. Renumbering a component must never
//! transfer its DNP setting to another device that inherited the reference.
use super::{Result, Value, identifier, json, objects, text};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

type Ids = BTreeSet<String>;

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Variants {
    baseline: Ids,
    sets: BTreeMap<String, Ids>,
    active: String,
}

impl Variants {
    fn load(data: &Value) -> Result<Self> {
        let mut existing = Ids::new();
        let mut current = Ids::new();
        let mut refs = BTreeSet::new();
        for c in objects(data)?.iter().filter(|o| o["type"] == "component") {
            if !refs.insert(text(c, "name")?) {
                return Err(format!("原理图位号重复 {}", c["name"]));
            }
            let id = text(c, "id")?.to_owned();
            existing.insert(id.clone());
            if c.get("dnp")
                .map_or(Some(false), Value::as_bool)
                .ok_or("原理图不装配标记须为布尔值")?
            {
                current.insert(id);
            }
        }
        let Some(v) = data.get("assembly_variants") else {
            return Ok(Self {
                baseline: current,
                ..Self::default()
            });
        };
        let mut set: Self = serde_json::from_value(v.clone()).map_err(|_| "装配变体记录损坏")?;
        if (!set.active.is_empty() && !set.sets.contains_key(&set.active))
            || set.sets.contains_key("")
        {
            return Err("当前装配变体无效".into());
        }
        for ids in set.sets.values_mut().chain([&mut set.baseline]) {
            ids.retain(|id| existing.contains(id));
        }
        Ok(set)
    }
    fn selected(&self) -> &Ids {
        self.sets.get(&self.active).unwrap_or(&self.baseline)
    }
    fn project(&self, data: &mut Value, explicit: bool) -> Result<()> {
        let omitted = self.selected();
        for c in data["objects"]
            .as_array_mut()
            .ok_or("原理图图元无效")?
            .iter_mut()
            .filter(|o| o["type"] == "component")
        {
            let new = omitted.contains(text(c, "id")?);
            if c["locked"] == true && (c["dnp"] == true) != new {
                return Err(format!("{} 已锁定", c["name"]));
            }
            // Avoid taking ownership of a PCB-only DNP flag when refreshing
            // a channel before any variant was explicitly applied.
            if explicit || !self.active.is_empty() || new || c.get("dnp").is_some() {
                c["dnp"] = json!(new);
            }
        }
        data["assembly_variants"] = json!(self);
        Ok(())
    }
}

pub(super) fn list(data: &Value) -> Result<Value> {
    let state = Variants::load(data)?;
    let references = |ids: &Ids| -> Result<Vec<String>> {
        let mut names = Vec::new();
        for c in objects(data)? {
            if c["type"] == "component" && ids.contains(text(c, "id")?) {
                names.push(text(c, "name")?.to_owned());
            }
        }
        names.sort();
        Ok(names)
    };
    let mut sets = BTreeMap::new();
    for (name, ids) in &state.sets {
        sets.insert(name, references(ids)?);
    }
    Ok(json!({"active":state.active,"baseline":references(&state.baseline)?,"sets":sets}))
}

pub(super) fn reconcile(data: &mut Value, new: &Ids) -> Result<()> {
    if data.get("assembly_variants").is_none() {
        return Ok(());
    }
    let mut state = Variants::load(data)?;
    for comp in objects(data)?
        .iter()
        .filter(|c| c["type"] == "component" && c["dnp"] == true)
    {
        let id = text(comp, "id")?;
        if new.contains(id) {
            for ids in state.sets.values_mut().chain([&mut state.baseline]) {
                ids.insert(id.to_owned());
            }
        }
    }
    state.project(data, false)
}

fn selection(data: &Value, p: &Value) -> Result<Ids> {
    let refs = objects(data)?
        .iter()
        .filter(|c| c["type"] == "component")
        .map(|c| Ok((text(c, "name")?, text(c, "id")?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let mut selection = Ids::new();
    for row in p["dnp"].as_array().ok_or("dnp 应为不装配位号数组")? {
        let r = row.as_str().ok_or("不装配位号须为字符串")?;
        let id = refs.get(r).ok_or_else(|| format!("位号不存在 {r}"))?;
        if !selection.insert((*id).to_owned()) {
            return Err(format!("不装配位号重复 {r}"));
        }
    }
    Ok(selection)
}

pub(super) fn plan(data: &mut Value, p: &Value) -> Result<Value> {
    let mut state = Variants::load(data)?;
    let action = text(p, "action")?;
    let name = if action == "apply" && p["name"] == "" {
        ""
    } else {
        identifier(p, "name")?
    };
    let total = objects(data)?
        .iter()
        .filter(|o| o["type"] == "component")
        .count();
    let before = objects(data)?
        .iter()
        .filter(|o| o["type"] == "component" && o["dnp"] == true)
        .count();
    if !matches!(action, "save" | "apply") && p.get("dnp").is_some() {
        return Err("删除操作不接受不装配位号".into());
    }
    if action == "save" || (action == "apply" && p.get("dnp").is_some()) {
        if name.is_empty() {
            return Err("基础装配不可覆盖，请另存为新变体".into());
        }
        if !state.sets.contains_key(name) && state.sets.len() >= 64 {
            return Err("最多保存 64 个装配变体".into());
        }
        state.sets.insert(name.to_owned(), selection(data, p)?);
    }
    match action {
        "apply" if name.is_empty() || state.sets.contains_key(name) => {
            name.clone_into(&mut state.active);
        }
        "save" => {}
        "delete" if state.sets.remove(name).is_some() => {
            if state.active == name {
                state.active.clear();
            }
        }
        _ => return Err("装配变体或操作无效".into()),
    }
    if action == "save" && state.active != name
        || action == "delete" && data["assembly_variants"]["active"] != name
    {
        data["assembly_variants"] = json!(state);
    } else {
        state.project(data, true)?;
    }
    let omitted = if action == "save" {
        state.sets[name].len()
    } else {
        state.selected().len()
    };
    let mut result = list(data)?;
    result["action"] = json!(action);
    result["name"] = json!(name);
    result["total"] = json!(total);
    result["fitted"] = json!(total - omitted);
    result["previous_fitted"] = json!(total - before);
    Ok(result)
}
