use super::super::{Document, Result, connectivity, drc, geometry, quality, signal, traces};
use super::{
    Checks, Findings, Net, Value, inspect, inventory, json, layer, list, neighbors, rows, selected,
    settings, width, xy,
};
use std::collections::{BTreeMap, BTreeSet};

fn valid(issues: &[Value]) -> bool {
    !issues.iter().any(|d| d["severity"] == "error")
}

fn describe(
    name: &str,
    net: &Net<'_>,
    cfg: &Value,
    checks: &mut Checks<'_>,
    layers: &[String],
    length: f64,
) -> Value {
    let walks = net.walks();
    let stats = checks.inspect(net, &walks, true);
    let mut segments = vec![];
    let mut widths = BTreeMap::<i64, f64>::new();
    let mut curves = 0;
    for (idx, path) in walks.iter().enumerate() {
        for step in &path.steps {
            let o = step.object;
            let w = width::width(o);
            let len = width::length(o);
            *widths.entry(w).or_default() += len;
            let mut segment = json!({"object_id":o["id"],"layer":layer(o),"start_nm":step.from,"end_nm":step.to,
                "width_nm":w,"length_nm":len.round() as i64,"walk_index":idx,"locked":o["locked"]==true});
            if inspect::curved(o) {
                curves += 1;
                let mut pts = o["pts"].clone();
                if step.from != xy(o)
                    && let Some(points) = pts.as_array_mut()
                {
                    points.reverse();
                }
                segment["points_nm"] = pts;
                segment["curve"] = json!(true);
            }
            segments.push(segment);
        }
    }
    let vias:Vec<_>=net.vias.iter().map(|v|json!({"object_id":v["id"],"at_nm":xy(v),
        "layers":connectivity::active_layers(v,layers,true),"diameter_nm":v["diameter"],"drill_nm":v["drill"]})).collect();
    let widths_nm: Vec<_> = widths.keys().copied().collect();
    let histogram: Vec<_> = widths
        .into_iter()
        .map(|(w, len)| json!({"width_nm":w,"length_nm":len.round() as i64}))
        .collect();
    json!({"net":name,"style":cfg,"segment_count":segments.len(),"segments":segments,"pad_count":net.pads.len(),
        "vias":vias,"via_count":vias.len(),"transitions":stats.transitions,"length_nm":length.round() as i64,
        "paths":stats.spans,"bend_count":stats.bends,"width_change_count":stats.changes,
        "min_width_nm":widths_nm.first(),"max_width_nm":widths_nm.last(),"widths_nm":widths_nm,
        "width_histogram":histogram,"layers":net.tracks.keys().collect::<Vec<_>>(),"curve_count":curves,
        "detour_ratio":stats.worst_ratio,"diagnostics":[],"waived":[]})
}

fn add_issues(table: &mut BTreeMap<&str, Value>, data: &Value, key: &str, items: &[Value]) {
    let nets: BTreeMap<_, _> = rows(data)
        .filter_map(|o| Some((o["id"].as_str()?, o["net"].as_str()?)))
        .collect();
    for issue in items {
        let mut affected: BTreeSet<_> = list(issue, "nets").filter_map(Value::as_str).collect();
        affected.extend(issue["net"].as_str());
        for id in list(issue, "object_ids").filter_map(Value::as_str) {
            if let Some(&net) = nets.get(id) {
                affected.insert(net);
            }
        }
        if issue["pair"].is_string() {
            for pair in
                list(&data["rules"], "differential_pairs").filter(|p| p["name"] == issue["pair"])
            {
                affected.extend(pair["positive"].as_str());
                affected.extend(pair["negative"].as_str());
            }
        }
        for net in affected {
            if let Some(report) = table.get_mut(net) {
                report[key].as_array_mut().unwrap().push(issue.clone());
            }
        }
    }
}

pub(super) fn reference_gaps(data: &Value, names: &BTreeSet<&str>) -> Vec<Value> {
    let mut by_reference = BTreeMap::<_, BTreeSet<_>>::new();
    for &net in names {
        let reference = list(&data["rules"], "differential_pairs")
            .find(|p| p["positive"] == net || p["negative"] == net)
            .and_then(|p| p["reference_net"].as_str())
            .unwrap_or("GND");
        if net != reference {
            by_reference.entry(reference).or_default().insert(net);
        }
    }
    by_reference
        .into_iter()
        .flat_map(|(r, nets)| signal::reference_gaps(data, r, &nets))
        .collect()
}

pub(in crate::design::engineering) fn report(
    d: &Document,
    p: &Value,
    audit: bool,
) -> Result<Value> {
    let data = &d.file.data;
    traces::safe_coords(data)?;
    let filter = selected(p)?;
    let nets = inventory(data, |_| true);
    if let Some(missing) = filter
        .as_ref()
        .and_then(|names| names.iter().find(|n| !nets.contains_key(**n)))
    {
        return Err(format!("未找到网络 {missing}"));
    }
    let rules = &data["rules"];
    let layers = connectivity::copper_layers(data);
    let lengths = quality::unique_lengths(data);
    let mut results = Findings::default();
    let mut table = BTreeMap::new();
    for (name, net) in nets {
        let cfg = settings(rules, name);
        let mut checks = Checks {
            style: &cfg,
            rules,
            results: &mut results,
        };
        let row = describe(
            name,
            &net,
            &cfg,
            &mut checks,
            &layers,
            lengths.get(name).copied().unwrap_or(0.),
        );
        if filter.as_ref().is_none_or(|f| f.contains(name)) {
            table.insert(name, row);
        }
    }
    neighbors(data, |_| true, &mut results);
    geometry::locate_diagnostics(data, &mut results.waived);
    let mut check = if audit { drc(d)? } else { json!({}) };
    if audit && d.kicad_source.is_none() {
        results.issues = std::mem::take(check["diagnostics"].as_array_mut().unwrap());
    } else {
        geometry::locate_diagnostics(data, &mut results.issues);
        if audit {
            results
                .issues
                .append(check["diagnostics"].as_array_mut().unwrap());
        }
    }
    add_issues(&mut table, data, "diagnostics", &results.issues);
    add_issues(&mut table, data, "waived", &results.waived);
    if audit {
        let names = table.keys().copied().collect();
        for row in table.values_mut() {
            row["reference_gaps"] = json!([]);
        }
        for gap in reference_gaps(data, &names) {
            if let Some(row) = gap["net"].as_str().and_then(|k| table.get_mut(k)) {
                row["reference_gaps"].as_array_mut().unwrap().push(gap);
            }
        }
    }
    for row in table.values_mut() {
        let issues = row["diagnostics"].as_array().unwrap();
        let status = if !valid(issues) {
            "failed"
        } else if !issues.is_empty() {
            "review"
        } else if list(row, "waived").next().is_some() {
            "waived"
        } else if !audit
            && row["style"]
                .as_object()
                .is_none_or(serde_json::Map::is_empty)
        {
            "not_configured"
        } else if row["curve_count"] != 0 {
            "partial"
        } else {
            "passed"
        };
        row["status"] = json!(status);
    }
    let mut result = json!({"document_id":d.id,"revision":d.file.revision,"valid":valid(&results.issues),
        "scope":if audit{"board_drc"}else{"style"},"nets":table.into_values().collect::<Vec<_>>(),
        "diagnostics":results.issues,"waived":results.waived});
    if audit {
        // A net filter narrows the detailed table only, never the sign-off.
        result["routing_quality"] = check["routing_quality"].take();
        result["valid"] = json!(result["routing_quality"]["passed"] == true);
        for k in [
            "unconnected_count",
            "routing_groups",
            "decoupling",
            "pair_analysis",
        ] {
            if let Some(v) = check.get(k) {
                result[k] = v.clone();
            }
        }
    }
    Ok(result)
}
