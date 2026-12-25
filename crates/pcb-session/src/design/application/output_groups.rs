//! Multiple physical terminals may expose one driver. Only an exact reviewed
//! application can declare this. Never infer it from pin names or a shared net.
use super::{
    DesignSession, Result, Value, compile, instance, optional, parts, rows, schematic_check_nets,
    text,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn resolve(
    report: &mut Value,
    metadata: &Value,
    models: &BTreeMap<String, Value>,
) -> Result<()> {
    if report["status"] != "READY" {
        return Ok(());
    }
    let mut groups: Vec<Vec<String>> = optional(metadata, "output_groups")?;
    let prefix = report["prefix"].as_str().unwrap_or_default();
    let mut seen = BTreeSet::new();
    for group in &mut groups {
        if group.len() < 2 {
            return Err("并联输出组至少需要两个端点".into());
        }
        let mut driver = None;
        for pin in group {
            *pin = format!("{prefix}{pin}");
            let (name, number) = pin.split_once('.').ok_or("并联输出端点格式无效")?;
            let net = report["terminals"][pin.as_str()]
                .as_str()
                .ok_or("并联输出端点缺失或未连接")?;
            if driver
                .replace((name, net))
                .is_some_and(|prev| prev != (name, net))
                || !seen.insert(pin.as_str())
            {
                return Err("并联输出必须属于同一器件和网络，端点不能重复".into());
            }
            let model = rows(report, "bom")
                .find(|b| b["ref"] == name)
                .and_then(|b| models.get(b["part_id"].as_str()?))
                .ok_or("缺少并联输出对应的器件模型")?;
            if !rows(model, "pins").any(|p| {
                p["id"] == number
                    && matches!(
                        p["electrical_type"].as_str(),
                        Some("output" | "power_output" | "power_out")
                    )
            }) {
                return Err(format!("{pin} 并非正式器件模型的输出引脚"));
            }
        }
    }
    if !groups.is_empty() {
        report["output_groups"] = serde_json::json!(groups);
    }
    Ok(())
}

// A document and its hashes are editable together. Re-resolve against the
// installed catalog and check actual connectivity before counting aliases.
// Absent/stale libraries or damaged records retain ordinary ERC behavior.
fn verified(
    session: &DesignSession,
    data: &Value,
    nets: &Value,
    entry: &Value,
) -> Result<Vec<Vec<String>>> {
    let report = compile::compile(session, entry, None)?;
    if report["status"] != "READY" || &instance(entry, &report) != entry {
        return Err("并联输出应用绑定已失效".into());
    }
    schematic_check_nets(data, &report, nets)?;
    for item in rows(&report, "bom") {
        let key = text(item, "model_key")?;
        let model = &data["models"][key];
        let component = rows(data, "objects")
            .find(|o| o["type"] == "component" && o["name"] == item["ref"])
            .ok_or("并联输出应用的器件缺失")?;
        if parts::digest(model) != key || !parts::instance_matches(component, model, &[])? {
            return Err("并联输出应用的器件或引脚已变化".into());
        }
    }
    optional(&report, "output_groups")
}

pub(in crate::design) fn redundant_outputs(
    session: &DesignSession,
    data: &Value,
    nets: &Value,
) -> BTreeSet<String> {
    let mut redundant = BTreeSet::new();
    let mut used = BTreeSet::new();
    for entry in rows(data, "applications") {
        if entry["resolved"].get("output_groups").is_none() {
            continue;
        }
        if let Ok(groups) = verified(session, data, nets, entry) {
            for group in groups {
                // Don't transitively merge overlapping claims from two records.
                if group.iter().all(|pin| !used.contains(pin)) {
                    used.extend(group.iter().cloned());
                    redundant.extend(group.into_iter().skip(1));
                }
            }
        }
    }
    for component in rows(data, "objects")
        .filter(|o| o["type"] == "component" && o.get("output_group_source").is_some())
    {
        if let Ok(group) = terminal_group(session, data, nets, component)
            && group.iter().all(|pin| !used.contains(pin))
        {
            used.extend(group.iter().cloned());
            redundant.extend(group.into_iter().skip(1));
        }
    }
    redundant
}

// Independently wired parts may opt into a physical terminal alias only,
// without claiming to use the surrounding example circuit.
fn terminal_group(
    session: &DesignSession,
    data: &Value,
    nets: &Value,
    component: &Value,
) -> Result<Vec<String>> {
    let source = &component["output_group_source"];
    let id = text(source, "id")?;
    let part_ref = text(source, "ref")?;
    let reference = text(component, "name")?;
    let key = text(component, "model_key")?;
    let model = &data["models"][key];
    if parts::digest(model) != key || !parts::instance_matches(component, model, &[])? {
        return Err("并联引脚对应的元件已变化".into());
    }
    let catalog = parts::applications(session)?;
    let template = rows(&catalog, "items")
        .find(|entry| {
            entry["id"] == id
                && entry["template"]["revision"].is_u64()
                && entry["template"]["revision"] == source["revision"]
        })
        .ok_or("并联引脚的审核来源缺失或变更")?;
    let report = compile::compile(
        session,
        &serde_json::json!({"template":template["template"]}),
        None,
    )?;
    if report["status"] != "READY"
        || !rows(&report, "bom").any(|b| {
            b["ref"] == part_ref
                && b["model_key"] == key
                && b["part_id"] == component["component_id"]
        })
    {
        return Err("并联引脚未匹配已审核器件".into());
    }
    let pins: Vec<String> = optional(source, "pins")?;
    let expected: Vec<_> = pins.iter().map(|p| format!("{part_ref}.{p}")).collect();
    if pins.len() < 2 || !rows(&report, "output_groups").any(|g| g == &serde_json::json!(expected))
    {
        return Err("缺少完整的并联引脚组".into());
    }
    let names: BTreeSet<_> = rows(component, "pins")
        .filter(|p| pins.iter().any(|n| p["number"] == n.as_str()))
        .map(|p| p["name"].as_str().unwrap_or("").trim())
        .collect();
    if names.len() != 1
        || names.contains("")
        || !rows(nets, "nets").any(|net| {
            pins.iter().all(|n| {
                rows(net, "pins").any(|p| p["reference"] == reference && p["pin"] == n.as_str())
            })
        })
    {
        return Err("并联输出须为同名同网的物理端子".into());
    }
    Ok(pins.iter().map(|n| format!("{reference}.{n}")).collect())
}
