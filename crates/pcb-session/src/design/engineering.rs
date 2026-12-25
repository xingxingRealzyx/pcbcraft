//! Operations on the native, revisioned design. Plans only publish after a
//! successful check. A preview can never edit the source or its undo history.
pub(super) mod bundles;
pub(super) mod bypass;
mod constraints;
mod copper;
pub(super) mod detours;
pub(super) mod driver;
mod fanout;
mod grid;
pub(super) mod impedance;
mod layer_detour;
mod metal;
mod optimize;
mod pdn;
mod power;
mod quality;
mod rails;
pub(super) mod receiver;
mod reroute;
mod return_dc;
mod review;
mod right_angle;
mod routing_quality;
pub(super) mod si;
pub(super) mod si_assessment;
mod signal;
mod simulation;
mod style;
mod sweep;
pub(super) use constraints::{
    allowed_layer, broad_gap, class_rule, layer_rule, pair_clearance, via_limit,
};
pub(super) use quality::centerlines;
pub(super) use signal::{channel, plane_cost, reference_gaps};
pub(super) fn inspect_pairs(data: &Value) -> Vec<Value> {
    signal::inspect(data, &Value::Null, &mut Vec::new())
}
pub(super) fn board_outline(data: &Value) -> Result<clipper2_rust::Path64> {
    copper::board(data)
}
pub(super) fn routing_scene(data: &Value) -> Value {
    traces::copper(data)
}
pub(super) fn route_grid(data: &mut Value, params: &Value) -> Result<Value> {
    grid::route(data, params)
}
pub(super) fn automatic_layer(data: &Value, net: &str, layer: &str) -> bool {
    constraints::automatic_layer(data, net, layer)
}
pub(super) fn replaceable_copper(o: &Value) -> bool {
    quality::editable(o)
}
pub(super) use simulation::run as simulate;
pub(super) fn is_ground(data: &Value, net: &str) -> bool {
    // Ground names take precedence even in a class shared by both rails.
    matches!(
        net.to_ascii_uppercase().as_str(),
        "GND" | "VSS" | "AGND" | "DGND" | "PGND" | "0V"
    ) || data["rules"]["net_classes"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|class| {
            class["nets"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|v| v == net)
                && matches!(
                    class["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_ascii_uppercase()
                        .as_str(),
                    "GND" | "GROUND" | "地"
                )
        })
}
pub(super) fn is_power_or_ground(data: &Value, net: &str) -> bool {
    // Standalone boards can have supply names such as 3V3, 1V8 or 5V
    // before net classes have been assigned.
    optimize::route_priority(data, net) <= 1
        || matches!(
            net.to_ascii_uppercase().as_str(),
            "SW" | "LX" | "AVDD" | "DVDD" | "VOUT" | "VDDA" | "VSSA" | "VIN+" | "VIN-"
        )
        || net.split_once(['V', 'v']).is_some_and(|(volts, fraction)| {
            !volts.is_empty()
                && volts
                    .bytes()
                    .chain(fraction.bytes())
                    .all(|b| b.is_ascii_digit())
        })
}
pub(super) fn track_lengths(data: &Value) -> std::collections::BTreeMap<&str, f64> {
    quality::unique_lengths(data)
}
mod traces;
pub(super) mod width;
use super::{Document, connectivity, geometry, routing, text};
pub(super) use copper::{is_plane, is_teardrop, pour_with_id, refill};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
pub(super) use traces::move_via;
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;
fn rows(data: &Value) -> impl Iterator<Item = &Value> {
    data["objects"].as_array().into_iter().flatten()
}
fn items(data: &mut Value) -> Result<&mut Vec<Value>> {
    data["objects"]
        .as_array_mut()
        .ok_or_else(|| "缺少图元".into())
}
fn n(p: &Value, k: &str, default: i64) -> i64 {
    p[k].as_i64().unwrap_or(default)
}
fn dim(p: &Value, k: &str, default: i64) -> Result<i64> {
    let v = p
        .get(k)
        .map_or(Some(default), Value::as_i64)
        .filter(|x| (-2_000_000_000..=2_000_000_000).contains(x));
    v.ok_or_else(|| format!("{k} 须为 ±2 m 范围内的整数纳米值"))
}
fn positive(p: &Value, k: &str, default: i64) -> Result<i64> {
    let v = dim(p, k, default)?;
    if v <= 0 {
        Err(format!("{k} 必须为正值"))
    } else {
        Ok(v)
    }
}
fn id() -> String {
    Uuid::now_v7().to_string()
}
fn layer(o: &Value) -> &str {
    geometry::layer_name(o["layer"].as_str().unwrap_or("Top Layer"))
}
fn xy(o: &Value) -> [i64; 2] {
    [n(o, "x", 0), n(o, "y", 0)]
}
fn end(o: &Value) -> [i64; 2] {
    [n(o, "x2", 0), n(o, "y2", 0)]
}

pub(super) fn validate_rules(rules: &Value, layers: &[String]) -> Result<()> {
    if !rules.is_object() {
        return Err("设计规则必须是对象".into());
    }
    for key in [
        "min_track_width",
        "min_via_diameter",
        "min_drill",
        "min_annular_ring",
        "clearance",
    ] {
        if dim(rules, key, 0)? < 0 {
            return Err(format!("{key} 不能为负数"));
        }
    }
    if let Some(stack) = rules.get("stackup") {
        if !stack.is_object() {
            return Err("叠层需要参数对象".into());
        }
        analysis(&Value::Null, stack)?;
    }
    if let Some(classes) = rules.get("net_classes") {
        let mut names = HashSet::new();
        let mut nets = HashSet::new();
        for c in classes.as_array().ok_or("网络类必须为数组")? {
            if !names.insert(text(c, "name")?) {
                return Err("网络类名称不能重复".into());
            }
            for net in c["nets"]
                .as_array()
                .filter(|ns| !ns.is_empty())
                .ok_or("网络类缺少网络")?
            {
                if !nets.insert(
                    net.as_str()
                        .filter(|s| !s.trim().is_empty())
                        .ok_or("网络名称不能为空")?,
                ) {
                    return Err("同一个网络只能属于一个网络类".into());
                }
            }
            for k in ["min_track_width", "clearance"] {
                if dim(c, k, 0)? < 0 {
                    return Err(format!("{k} 不能为负数"));
                }
            }
        }
    }
    for k in ["board_edge_clearance", "hole_clearance"] {
        if dim(rules, k, 0)? < 0 {
            return Err(format!("{k} 不能为负数"));
        }
    }
    super::stackup::validate_rules(rules, layers)?;
    constraints::validate(rules, layers)?;
    bundles::validate(rules, layers)?;
    bypass::validate(rules)?;
    routing_quality::policy(rules)?;
    style::validate(rules)?;
    width::Policy::read(rules).map(drop)
}

pub(super) fn analysis(data: &Value, p: &Value) -> Result<Value> {
    use super::stackup;
    let stack = &data["rules"]["stackup"];
    let mut physical = json!({});
    if p.get("layer").is_some() || p.get("reference_layer").is_some() {
        let refs = signal::References::new(data, "GND");
        let i = stackup::index(text(p, "layer")?, &refs.layers).ok_or("信号层不在叠层内")?;
        let j = if p.get("reference_layer").is_some() {
            stackup::index(text(p, "reference_layer")?, &refs.layers).ok_or("参考层不在叠层内")?
        } else {
            refs.plane[i].ok_or("叠层内没有参考层")?
        };
        if i == j {
            return Err("信号层与参考层不能相同".into());
        }
        let er = stackup::dielectric_er(data, &refs.layers, stack["er"].as_f64().unwrap_or(4.3));
        physical = json!({"layer":refs.layers[i],"reference_layer":refs.layers[j],
            "internal":i>0 && i+1<refs.layers.len(),"reference_assumed":!refs.filled[j],
            "height":refs.depths[i].abs_diff(refs.depths[j]),
            "er":stackup::effective_er(&refs.depths,&er,i,j)});
        if let Some(t) = stackup::copper_nm(data, &refs.layers[i]) {
            physical["thickness"] = json!(t);
        }
    }
    let number = |key: &str, default: f64| -> Result<f64> {
        p.get(key)
            .or_else(|| physical.get(key))
            .or_else(|| stack.get(key))
            .map_or(Some(default), Value::as_f64)
            .filter(|x| x.is_finite() && *x > 0. && *x <= 100_000_000.)
            .ok_or_else(|| format!("{key} 参数无效"))
    };
    let (height, thickness, width, gap, er) = (
        number("height", 1_500_000.)?,
        number("thickness", 35_000.)?,
        number("width", 200_000.)?,
        number("gap", 180_000.)?,
        number("er", 4.3)?,
    );
    if !(1.0..=20.).contains(&er) || thickness >= height || width / height > 6. {
        return Err("叠层超出微带近似公式范围".into());
    }
    // Uncoated outer-layer microstrip over an uninterrupted reference plane.
    // NI Ultiboard User Guide, appendix on differential microstrip impedance.
    let z0 = 87. / (er + 1.41).sqrt() * (5.98 * height / (0.8 * width + thickness)).ln();
    let zd = 2. * z0 * (1. - 0.48 * (-0.96 * gap / height).exp());
    if !z0.is_finite() || z0 <= 0. {
        return Err("无法估算此几何的阻抗".into());
    }
    let eff = er.midpoint(1.) + (er - 1.) / 2. / (1. + 12. * height / width).sqrt();
    let totals = quality::unique_lengths(data);
    let nets:Vec<_>=totals.into_iter().map(|(net,len)|json!({"net":net,"length_nm":len.round(),"delay_ps":len*eff.sqrt()/299_792.458})).collect();
    Ok(
        json!({"nets":nets,"layer":physical["layer"],"reference_layer":physical["reference_layer"],"reference_assumed":physical["reference_assumed"],"internal":physical["internal"],"width":width,"height":height,"thickness":thickness,"gap":gap,"er":er,"single_ohm":z0,"pair_ohm":zd,"approximate":true,
        "assumptions":"按连续单参考面微带近似，内层作等效估算。按网络累计同层去重后的直线铜长，忽略过孔与分支时序，非场求解结果。"}),
    )
}
pub(super) fn drc(doc: &Document) -> Result<Value> {
    drc_with_pours(doc, None)
}

pub(super) fn drc_with_pours(
    doc: &Document,
    pours: Option<&mut connectivity::PourContacts>,
) -> Result<Value> {
    let data = &doc.file.data;
    let mut report = geometry::validate(&doc.id, &doc.file);
    let conn = connectivity::inspect_with_pours(data, pours);
    let issues = report["diagnostics"].as_array_mut().ok_or("无检查结果")?;
    for wire in conn["airwires"].as_array().into_iter().flatten() {
        issues.push(json!({"severity":"error","code":"UNROUTED","net":wire["net"],"message":format!("网络 {} 存在未连接端点",wire["net"].as_str().unwrap_or_default()),
         "object_id":wire["from"]["object_id"],"related_id":wire["to"]["object_id"],"locations_nm":wire["locations_nm"]}));
    }
    for msg in conn["limitations"].as_array().into_iter().flatten() {
        issues.push(json!({"severity":"warning","code":"CONNECTIVITY_LIMIT","message":msg}));
    }
    if doc.kicad_source.is_none() {
        copper::audit(data, issues, None);
        constraints::audit(data, issues);
        width::audit(data, issues);
        style::audit(data, issues);
        quality::audit(data, issues);
        right_angle::audit(data, issues);
        channel::audit(data, issues);
        super::application::diagnostics(data, issues);
        let groups = bundles::audit(data, issues);
        let bypass = bypass::audit(data, issues);
        if !groups.is_empty() {
            report["routing_groups"] = json!(groups);
        }
        if !bypass.is_empty() {
            report["decoupling"] = json!(bypass);
        }
        let issues = report["diagnostics"].as_array_mut().unwrap();
        let pairs = signal::inspect(data, &conn, issues);
        if !pairs.is_empty() {
            report["pair_analysis"] = json!(pairs);
        }
    } else {
        issues.push(json!({"severity":"warning","code":"COMPATIBILITY_DRC","message":"仅检查当前投影，未解析外部自定义规则"}));
    }
    let issues = report["diagnostics"].as_array_mut().ok_or("无检查结果")?;
    geometry::locate_diagnostics(data, issues);
    let quality = routing_quality::assess(&data["rules"], issues, &conn)?;
    let valid = !issues.iter().any(|i| i["severity"] == "error");
    report["valid"] = json!(valid);
    report["routing_quality"] = quality;
    report["engine"] = json!("pcbcraft");
    report["unconnected_count"] = conn["unconnected_count"].clone();
    Ok(report)
}

/// Check only changed copper against the scene. The old zone cache is stale
/// until refill and must never be used as a routing obstacle here.
pub(super) fn route_violation(before: &Value, after: &Value) -> Option<Value> {
    if before["imported_kicad"] == true {
        return None;
    }
    let mut old: std::collections::HashMap<_, _> = rows(before)
        .filter(|o| matches!(o["type"].as_str(), Some("pad" | "via" | "track")))
        .filter_map(|o| Some((o["id"].as_str()?, o)))
        .collect();
    let mut changed = HashSet::new();
    let mut affected = HashSet::new();
    for o in rows(after).filter(|o| matches!(o["type"].as_str(), Some("pad" | "via" | "track"))) {
        let Some(id) = o["id"].as_str() else {
            continue;
        };
        let prev = old.remove(id);
        if prev != Some(o) {
            changed.insert(id);
            affected.insert(o["net"].as_str().unwrap_or(""));
            if let Some(prior) = prev {
                affected.insert(prior["net"].as_str().unwrap_or(""));
            }
        }
    }
    affected.extend(old.values().map(|o| o["net"].as_str().unwrap_or("")));
    // Moving a via/branch can merge two necks without changing any of the
    // remaining traces. Recheck the affected nets, including removed objects.
    let include = |net: &str| affected.contains(net);
    let mut new_necks = Vec::new();
    width::audit_nets(after, &mut new_necks, include);
    if !new_necks.is_empty() {
        let mut old_necks = Vec::new();
        width::audit_nets(before, &mut old_necks, include);
        if let Some(problem) = new_necks.into_iter().find(|d| {
            d["object_ids"].as_array().is_some_and(|ids| {
                ids.iter()
                    .any(|id| id.as_str().is_some_and(|s| changed.contains(s)))
            }) || !old_necks.contains(d)
        }) {
            return Some(problem);
        }
    }
    if let Some(problem) = bundles::violation(after, &changed) {
        return Some(problem);
    }
    if let Some(problem) = style::new_violation(before, after, include) {
        return Some(problem);
    }
    if changed.is_empty() {
        return None;
    }
    // A newly drawn pair leg can enclose an untouched third net. Its
    // diagnostic points to that net, so the changed-ID filter below is
    // insufficient for differential channels.
    if let Some(problem) = channel::new_crossing(before, after) {
        return Some(problem);
    }
    let mut issues = Vec::new();
    let objects = after["objects"].as_array()?;
    for o in objects
        .iter()
        .filter(|o| changed.contains(o["id"].as_str().unwrap_or_default()))
    {
        geometry::check_rules(o, &after["rules"], &mut issues);
    }
    geometry::check_board(after, Some(&changed), &mut issues);
    copper::audit(after, &mut issues, Some(&changed));
    constraints::audit(after, &mut issues);
    let mut old_counts = Vec::new();
    if issues.iter().any(|d| d["code"] == "VIA_COUNT") {
        constraints::audit(before, &mut old_counts);
    }
    issues.into_iter().find(|d| {
        if d["severity"] != "error" {
            return false;
        }
        if d["code"] == "VIA_COUNT" {
            return !old_counts.iter().any(|q| {
                q["code"] == d["code"]
                    && q["net"] == d["net"]
                    && q["layer"] == d["layer"]
                    && q["actual"].as_i64() >= d["actual"].as_i64()
            });
        }
        ["object_id", "related_id"]
            .iter()
            .any(|&key| d[key].as_str().is_some_and(|k| changed.contains(k)))
    })
}
pub(super) fn guard_route(before: &Value, after: &Value) -> Result<()> {
    if let Some(problem) = route_violation(before, after) {
        return Err(format!(
            "{}: {}",
            problem["code"].as_str().unwrap_or("DRC"),
            problem["message"].as_str().unwrap_or("违反设计规则")
        ));
    }
    Ok(())
}
pub(super) fn check_changes(before: &Value, after: &Value) -> Result<()> {
    guard_route(before, after)?;
    connectivity::preserves_connections(before, after)
}

pub(super) fn handles(method: &str) -> bool {
    matches!(
        method,
        "board.pour"
            | "board.teardrops"
            | "board.stitch"
            | "board.outline"
            | "board.move_via"
            | "board.route_pair"
            | "board.tune"
            | "board.autoroute"
            | "board.routing_plan"
            | "board.route_bus"
            | "board.impedance"
            | "board.analysis"
            | "board.cleanup"
            | "board.rules_report"
            | "board.routing_report"
            | "board.routing_audit"
            | "board.beautify"
            | "board.optimize_topology"
            | "board.width_review"
            | "board.width_trial"
            | "board.reroute_track"
            | "board.optimize_power"
    )
}

fn report_rules(d: &Document, p: &Value) -> Result<Value> {
    let rules = p.get("rules").unwrap_or(&d.file.data["rules"]);
    if p.get("rules").is_some() {
        validate_rules(rules, &super::stackup::names(&d.file.data))?;
    }
    let mut report = constraints::report(rules, p, &d.file.data)?;
    report["routing_quality"] = json!({"warnings":routing_quality::policy(rules)?});
    report["routing_style"] = style::settings(rules, text(p, "net")?);
    report["width_policy"] = rules
        .get("width_policy")
        .cloned()
        .unwrap_or_else(|| json!({}));
    report["document_id"] = json!(d.id);
    report["revision"] = json!(d.file.revision);
    Ok(report)
}

pub(super) fn request(d: &mut Document, method: &str, p: &Value) -> Result<Value> {
    let portable = matches!(
        method,
        "board.route_bus" | "board.beautify" | "board.optimize_topology"
    );
    if !portable
        && !matches!(
            method,
            "board.width_trial" | "board.optimize_power" | "board.reroute_track"
        )
    {
        return execute(d, method, p);
    }
    if (portable
        || method == "board.reroute_track"
        || method == "board.optimize_power" && p["tighten_continuity"] == true)
        && p["preview"] == false
        && p.get("expected_fingerprint").is_none()
    {
        return Err("应用候选路径需要预览时的 expected_fingerprint".into());
    }
    // Bind a plan to the source document, revision, method and actual user
    // settings. Preview/apply envelopes may differ without changing the input.
    let mut inputs = p.clone();
    let fields = inputs.as_object_mut().ok_or("缺少试算参数")?;
    for key in [
        "preview",
        "expected_fingerprint",
        "document_id",
        "expected_revision",
    ] {
        fields.remove(key);
    }
    // CLI opens allocate fresh session IDs. Bind portable trials to the
    // complete native design, including locked copper and zone settings.
    let mut digest = Sha256::new();
    if portable {
        serde_json::to_writer(
            &mut digest,
            &(&d.file.data, d.file.revision, method, inputs),
        )
    } else {
        serde_json::to_writer(&mut digest, &(&d.id, d.file.revision, method, inputs))
    }
    .map_err(|e| e.to_string())?;
    let hash = format!("{:x}", digest.finalize());
    if p.get("expected_fingerprint")
        .is_some_and(|v| v != hash.as_str())
    {
        return Err("试算工况或文档已更改，请重新预览".into());
    }
    let mut result = execute(d, method, p)?;
    result["trial_fingerprint"] = json!(hash);
    Ok(result)
}

fn execute(d: &mut Document, method: &str, p: &Value) -> Result<Value> {
    if d.file.kind != "pcb" {
        return Err("此操作需要 PCB 文档".into());
    }
    if matches!(method, "board.routing_report" | "board.routing_audit") {
        return style::report(d, p, method == "board.routing_audit");
    }
    if matches!(method, "board.beautify" | "board.optimize_topology") {
        return style::optimize(d, p, method);
    }
    if method == "board.width_review" {
        return width::review(d, text(p, "net")?);
    }
    if method == "board.reroute_track" {
        return reroute::run(d, p);
    }
    if method == "board.width_trial" {
        return width::trial(d, p);
    }
    if method == "board.rules_report" {
        return report_rules(d, p);
    }
    if matches!(method, "board.routing_plan" | "board.impedance") {
        let mut copy = d.preview_copy();
        if let Some(rules) = p.get("rules") {
            validate_rules(rules, &super::stackup::names(&copy.file.data))?;
            copy.file.data["rules"] = rules.clone();
            refill(&mut copy.file.data)?;
        }
        if method == "board.routing_plan" && p.get("template").is_some() {
            let presets: Value =
                serde_json::from_str(include_str!("../../../../rules/routing-profiles.json"))
                    .map_err(|e| e.to_string())?;
            let name = text(p, "template")?;
            let preset = presets
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["id"] == name)
                .ok_or("没有对应布线模板")?;
            let style = &mut copy.file.data["rules"]["routing_style"];
            if style.is_null() {
                *style = json!({"severity":"warning"});
            }
            style
                .as_object_mut()
                .ok_or("无效布线风格")?
                .extend(preset["style"].as_object().unwrap().clone());
            validate_rules(
                &copy.file.data["rules"],
                &super::stackup::names(&copy.file.data),
            )?;
        }
        let mut result = if method == "board.impedance" {
            impedance::solve(&copy.file.data, p)?
        } else {
            bundles::plan(&copy)?
        };
        result["document_id"] = json!(d.id);
        result["revision"] = json!(d.file.revision);
        return Ok(result);
    }
    if method == "board.analysis" {
        return analysis(&d.file.data, p);
    }
    apply_operation(d, method, p)
}
fn apply_operation(d: &mut Document, method: &str, p: &Value) -> Result<Value> {
    d.writable()?;
    if d.kicad_source.is_some() {
        return Err("此操作仅用于原生 PcbDoc，请先建立原生工程".into());
    }
    let preview = p
        .get("preview")
        .map_or(Some(false), Value::as_bool)
        .ok_or("preview 必须是布尔值")?;
    if method == "board.optimize_power" && p.get("preview").is_none() {
        return Err("请显式选择 preview 预览或应用".into());
    }
    if method == "board.optimize_power" && !preview && p.get("expected_revision").is_none() {
        return Err("应用电源优化需要预览时的 expected_revision".into());
    }
    if matches!(
        method,
        "board.route_pair"
            | "board.route_bus"
            | "board.stitch"
            | "board.autoroute"
            | "board.move_via"
            | "board.cleanup"
    ) {
        super::stackup::validate(&d.file.data)?;
    }
    if method == "board.outline" && p.get("board_thickness_nm").is_some() {
        positive(p, "board_thickness_nm", 1_600_000)?;
    }
    if method == "board.autoroute" {
        validate_autoroute(p)?;
    }
    if method == "board.route_bus"
        && (p.get("preview").is_none()
            || !preview
                && (p.get("expected_revision").is_none()
                    || p.get("expected_fingerprint").is_none()))
    {
        return Err("总线布线需要预览，应用需提供版本和指纹".into());
    }
    let mut working = d.file.data.clone();
    let mut result = match method {
        "board.outline" => {
            if let Some(value) = p.get("board_thickness_nm") {
                working["board_thickness_nm"] = value.clone();
            }
            copper::outline(&mut working, p)?
        }
        "board.pour" => copper::pour(&mut working, p)?,
        "board.teardrops" => copper::teardrops(&mut working, p)?,
        "board.stitch" => traces::stitch(&mut working, p)?,
        "board.move_via" => traces::move_via(&mut working, p)?,
        "board.optimize_power" => optimize::run(d, &mut working, p)?,
        "board.cleanup" => quality::cleanup(&mut working, p)?,
        "board.tune" => traces::tune(&mut working, p)?,
        "board.route_bus" => bundles::route(&mut working, p)?,
        "board.route_pair" if p.get("target_ohm").is_some() => impedance::pair(&mut working, p)?,
        "board.route_pair" => layer_detour::paired(&mut working, p)?,
        "board.autoroute" if p["staged"] == true => bundles::staged(d, &mut working, p)?,
        "board.autoroute" if p["algorithm"] == "grid" => grid::route(&mut working, p)?,
        "board.autoroute" => traces::automatic(d, &mut working, p)?,
        _ => return Err("未知 PCB 命令".into()),
    };
    geometry::check_storage("pcb", &working)?;
    let previous = d.file.revision;
    if !matches!(
        method,
        "board.pour" | "board.teardrops" | "board.optimize_power"
    ) {
        refill(&mut working)?;
    }
    if d.file.data != working {
        if method == "board.pour" {
            connectivity::preserves_connections(&d.file.data, &working)?;
        } else if method != "board.outline" {
            check_changes(&d.file.data, &working)?;
        }
        if !preview {
            d.publish_change(working, None)?;
        }
    }
    result["committed"] = json!(d.file.revision != previous);
    result["revision"] = json!(d.file.revision);
    result["document_id"] = json!(d.id);
    Ok(result)
}

fn validate_autoroute(p: &Value) -> Result<()> {
    if p.get("staged").is_some_and(|v| !v.is_boolean()) {
        return Err("staged 必须是布尔值".into());
    }
    if p.get("nets").is_some_and(|v| {
        v.as_array()
            .is_none_or(|nets| nets.iter().any(|s| s.as_str().is_none_or(str::is_empty)))
    }) {
        return Err("nets 应为网络名称数组".into());
    }
    if p.get("algorithm")
        .is_some_and(|v| v != "grid" && v != "walkaround")
    {
        return Err("不支持的布线算法".into());
    }
    Ok(())
}
