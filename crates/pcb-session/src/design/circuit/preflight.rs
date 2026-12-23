//! Only inspect supplied UTF-8 bytes. Do not resolve files or run a solver.
use super::{Digest, Document, Result, Sha256, Value, exchange, json, rows, spice};
use std::collections::{BTreeMap, BTreeSet};

fn bind(ports: &[String], obj: &Value, nl: &Value) -> (Vec<Value>, usize, usize) {
    let mut pins = BTreeMap::new();
    let mut ambiguous = BTreeSet::new();
    for net in rows(nl, "nets") {
        for pin in rows(net, "pins").filter(|pin| pin["object_id"] == obj["id"]) {
            if let Some(num) = pin["pin"].as_str().filter(|v| !v.is_empty())
                && pins.insert(num, (pin, &net["name"])).is_some()
            {
                ambiguous.insert(num);
            }
        }
    }
    let mut assignments = BTreeMap::new();
    let proposed: Vec<_> = ports
        .iter()
        .map(|port| {
            let mut candidates = pins.iter().filter(|(num, (pin, _))| {
                let name = pin["name"].as_str().unwrap_or("");
                port.eq_ignore_ascii_case(num)
                    || port.eq_ignore_ascii_case(name)
                    || (obj["component_id"] == "C40256"
                        && port.eq_ignore_ascii_case("ETPAD")
                        && name.eq_ignore_ascii_case("EP")
                        && **num == "9")
            });
            let (&id, _) = candidates.next()?;
            if candidates.next().is_some() || ambiguous.contains(id) {
                return None;
            }
            *assignments.entry(id).or_insert(0) += 1;
            Some(id)
        })
        .collect();
    let mut matched = 0;
    let results = ports
        .iter()
        .zip(proposed)
        .map(|(name, id)| {
            let Some(num) = id.filter(|id| assignments[id] == 1) else {
                return json!({"name":name,"symbol_pin":null,"symbol_name":null,"net":null});
            };
            matched += 1;
            let (pin, net) = pins[num];
            json!({"name":name,"symbol_pin":num,"symbol_name":pin["name"],"net":net})
        })
        .collect();
    (results, matched, pins.len())
}

pub(in crate::design) fn preflight(doc: &Document, p: &Value) -> Result<Value> {
    if doc.file.kind != "sch" {
        return Err("请先打开原理图".into());
    }
    let source = p["source"].as_str().ok_or("source 需要 UTF-8 文本")?;
    if source.len() > 2 * 1024 * 1024 {
        return Err("模型文件超过 2 MiB".into());
    }
    let reference = crate::design::text(p, "reference")?;
    let entry = match p.get("entry_point") {
        Some(v) => v.as_str().ok_or("entry_point 需要字符串")?.trim(),
        None => "",
    };
    let data = &doc.file.data;
    let mut components =
        rows(data, "objects").filter(|o| o["type"] == "component" && o["name"] == reference);
    let obj = components.next().ok_or("找不到指定器件")?;
    if components.next().is_some() {
        return Err("器件位号不唯一".into());
    }
    let check = spice::structure::inspect(source, entry);
    let nl = exchange::netlist(data)?;
    let (ports, matched, total) = bind(&check.ports, obj, &nl);
    let supported = check.problem.is_none();
    Ok(json!({
        "format":"pcbcraft.model-preflight/1","document_id":doc.id,"revision":doc.file.revision,
        "reference":reference,"part_id":obj["component_id"],"sha256":format!("{:x}",Sha256::digest(source.as_bytes())),
        "entry_point":check.entry,"subcircuit_count":check.count,"ports":ports,"symbol_pin_count":total,
        "matched":matched,"pins_matched":matched>0 && matched==ports.len() && matched==total,
        "structural_support":supported,"issue":check.problem,"simulated":false,"reviewed":false
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn assignment_is_bijective_and_reference_scoped() {
        let mut obj = json!({"id":"u3","component_id":"C40256"});
        let nl = json!({"nets":[{"name":"VIN","pins":[{"object_id":"u3","pin":"2","name":"VIN"},{"object_id":"u1","pin":"2","name":"VIN"}]},
            {"name":"GND","pins":[{"object_id":"u3","pin":"9","name":"EP"}]}]});
        let (ports, n, total) = bind(&["VIN".into(), "ETPAD".into()], &obj, &nl);
        assert_eq!((n, total), (2, 2));
        assert_eq!(ports[1]["net"], "GND");
        assert_eq!(bind(&["2".into(), "vin".into()], &obj, &nl).1, 0);
        obj["component_id"] = json!("different");
        assert_eq!(bind(&["ETPAD".into()], &obj, &nl).1, 0);
    }
}
