//! Expand a reviewed, declarative recipe against one immutable library snapshot.
use super::super::circuit;
use super::{
    DesignSession, Result, Value, Vars, expr, fail, json, level, nm, optional, parts, rows, status,
    text,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    default: f64,
    min: f64,
    max: f64,
    unit: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Equation {
    key: String,
    expr: String,
    unit: String,
    source: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Test {
    left: String,
    op: String,
    right: String,
}
impl Test {
    // Equality is a literal template predicate. Tolerances belong to selection.
    #[allow(clippy::float_cmp)]
    fn run(&self, v: &Vars) -> Result<bool> {
        let a = expr::eval(&self.left, v)?;
        let b = expr::eval(&self.right, v)?;
        Ok(match self.op.as_str() {
            "<" => a < b,
            ">" => a > b,
            "<=" => a <= b,
            ">=" => a >= b,
            "==" => a == b,
            "!=" => a != b,
            _ => return Err("未知比较符".into()),
        })
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Condition {
    left: String,
    op: String,
    right: String,
    level: String,
    message: String,
    source: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    part_id: String,
    mpn: String,
    nominal: f64,
    #[serde(default)]
    when: Vec<Test>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selector {
    target: String,
    tolerance: f64,
    choices: Vec<Choice>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    #[serde(rename = "ref")]
    reference: String,
    role: String,
    part_id: Option<String>,
    mpn: Option<String>,
    select: Option<Selector>,
    pins: BTreeMap<String, Option<String>>,
    sch_mm: [f64; 2],
    pcb_mm: [f64; 3],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Template {
    format: String,
    id: String,
    title: String,
    revision: u64,
    state: String,
    inputs: BTreeMap<String, Input>,
    #[serde(default)]
    equations: Vec<Equation>,
    #[serde(default)]
    conditions: Vec<Condition>,
    ports: Vec<String>,
    parts: Vec<Item>,
    #[serde(default)]
    rules: Vec<Value>,
    evidence: Vec<Value>,
    #[serde(default)]
    metadata: Value,
}
fn variable(key: &str) -> bool {
    key.len() <= 64
        && key.starts_with(|c: char| c.is_ascii_alphabetic())
        && key.bytes().all(|x| x.is_ascii_alphanumeric() || x == b'_')
}
fn scoped(prefix: &str, name: &str) -> Result<String> {
    let id = format!("{prefix}{name}");
    if name.is_empty()
        || id.len() > 120
        || id
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '.')
    {
        return Err(format!("不支持的位号或网络名 {id}"));
    }
    Ok(id)
}
fn source(i: usize, t: &Template) -> Result<()> {
    if i >= t.evidence.len() {
        return Err(format!("缺少原始资料索引 {i}"));
    }
    Ok(())
}
fn selected<'a>(
    item: &'a Item,
    v: &Vars,
    available: &BTreeSet<&str>,
) -> Result<Option<(&'a str, &'a str, Option<f64>)>> {
    match (&item.select, &item.part_id, &item.mpn) {
        (None, Some(id), Some(mpn)) if !mpn.is_empty() => Ok(Some((id, mpn, None))),
        (Some(s), None, None) => {
            let target = expr::eval(&s.target, v)?;
            if !(0.0..=1.0).contains(&s.tolerance) || s.choices.len() > 128 || target < 0.0 {
                return Err("选型目标、相对误差或备选数量无效".into());
            }
            let mut picks = vec![];
            for x in &s.choices {
                let mut ok = x.nominal >= 0. && available.contains(x.part_id.as_str());
                for test in &x.when {
                    ok &= test.run(v)?;
                }
                let error = (x.nominal - target).abs();
                if ok && error <= target * s.tolerance + target * 1e-12 {
                    picks.push((error, x));
                }
            }
            Ok(picks
                .into_iter()
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, x)| (x.part_id.as_str(), x.mpn.as_str(), Some(x.nominal))))
        }
        _ => Err(format!(
            "{} 需指定唯一的料号及型号，或一组选型条件",
            item.reference
        )),
    }
}
pub(super) fn coords(pair: &[f64], rot: i64, origin: [i64; 2]) -> Result<[i64; 2]> {
    let [x, y] = [nm(pair[0])?, nm(pair[1])?];
    let (x, y) = match rot {
        0 => (x, y),
        90 => (-y, x),
        180 => (-x, -y),
        270 => (y, -x),
        _ => return Err("旋转角只能是 0/90/180/270".into()),
    };
    Ok([x + origin[0], y + origin[1]])
}
// Browser JSON serialization drops the decimal point for integral numbers.
// Permit this exact conversion only inside the safe integer range. Always
// compile and persist the catalog copy, never an approximate incoming value.
fn same_json(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|q| same_json(v, q)))
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(m, n)| same_json(m, n))
        }
        (Value::Number(x), Value::Number(y)) if x.is_f64() != y.is_f64() => {
            let (integer, float) = if x.is_f64() { (y, x) } else { (x, y) };
            integer.as_i64().is_some_and(|n| {
                n.unsigned_abs() <= 9_007_199_254_740_991 && Some(n as f64) == float.as_f64()
            })
        }
        _ => a == b,
    }
}

pub(super) fn compile(
    session: &DesignSession,
    params: &Value,
    idx: Option<usize>,
) -> Result<Value> {
    let catalog = parts::applications(session)?;
    let registered = registered_template(&catalog, &params["template"])?;
    let template = registered.unwrap_or(&params["template"]);
    let spec: Template =
        serde_json::from_value(template.clone()).map_err(|e| format!("应用设计格式错误：{e}"))?;
    let approved = validate(&spec, registered.is_some())?;
    let mut checks = vec![];
    if !approved {
        checks.push(fail(
            "review",
            "模板与当前库审核目录不符、资料缺失或仍有待解决的导入项",
        ));
    }
    let (inputs, calculated, vars) = evaluate(&spec, params, &mut checks)?;
    let prefix: String = optional(params, "prefix")?;
    let external: BTreeMap<String, String> = optional(params, "nets")?;
    if external.keys().any(|n| !spec.ports.contains(n)) {
        return Err("网络映射只允许外部端口".into());
    }
    let net = |n: &str| {
        if spec.ports.iter().any(|x| x == n) {
            scoped("", external.get(n).map_or(n, String::as_str))
        } else {
            scoped(&prefix, n)
        }
    };
    let mut nets = BTreeMap::<String, Vec<String>>::new();
    let mut net_names = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut bom = vec![];
    let mut placements = vec![];
    let mut terminals = BTreeMap::new();
    let [x, y, rotation] = pose(session, params, idx)?;
    let lib = parts::library(session, false)?;
    let listing = parts::list(&lib, &json!({}))?;
    let available: BTreeSet<_> = rows(&listing, "items")
        .filter_map(|e| e["part_id"].as_str())
        .collect();
    let mut selection = Resolver {
        lib: &lib,
        available,
        vars: &vars,
        cache: BTreeMap::new(),
    };
    for item in &spec.parts {
        let name = scoped(&prefix, &item.reference)?;
        if !seen.insert(name.clone())
            || item.pins.is_empty()
            || item.pins.len() > 2048
            || item.role.trim().is_empty()
        {
            return Err(format!("重复或无效的器件 {name}"));
        }
        for (pin, n) in &item.pins {
            if pin.contains('.') || pin.is_empty() {
                return Err("端子编号无效".into());
            }
            let terminal = format!("{name}.{pin}");
            let resolved = n.as_deref().map(net).transpose()?;
            if let Some(n) = n {
                net_names.insert(n.clone(), net(n)?);
            }
            if let Some(r) = &resolved {
                nets.entry(r.clone()).or_default().push(terminal.clone());
            }
            terminals.insert(terminal, resolved);
        }
        if terminals.len() > 8192 {
            return Err("应用端子数量超限".into());
        }
        let [px, py] = coords(&item.pcb_mm, rotation, [x, y])?;
        let [sx, sy] = coords(&item.sch_mm, 0, [x, y])?;
        if ![0., 90., 180., 270.].contains(&item.pcb_mm[2]) {
            return Err("封装旋转须为直角倍数".into());
        }
        placements.push(
            json!({"ref":name,"x":px,"y":py,"rotation":(rotation+item.pcb_mm[2] as i64)%360}),
        );
        let row = selection.resolve(item, &name, [sx, sy], &mut checks)?;
        bom.push(row);
    }
    let rules = resolve_rules(&spec, &net_names, &terminals, &prefix)?;
    let internal: Vec<_> = net_names
        .iter()
        .filter(|(k, _)| !spec.ports.contains(k))
        .map(|(_, v)| v)
        .collect();
    let connections: Vec<_> = nets
        .into_iter()
        .map(|(n, pins)| json!({"net":n,"pins":pins}))
        .collect();
    let mut report = json!({"approved":approved,"id":spec.id,"title":spec.title,"revision":spec.revision,"template_sha256":parts::digest(template),"inputs":inputs,"calculated":calculated,
 "bom":bom,"connections":connections,"placements":placements,"terminals":terminals,"rules":rules,"checks":checks,"evidence":spec.evidence,"prefix":prefix,"nets":external,"net_names":net_names,"internal_nets":internal,"x":x,"y":y,"rotation":rotation});
    if registered.is_some() && *template != params["template"] {
        report["canonical_template"] = template.clone();
    }
    status(&mut report);
    super::output_groups::resolve(&mut report, &spec.metadata, &selection.cache)?;
    Ok(report)
}

fn validate(spec: &Template, registered: bool) -> Result<bool> {
    if spec.format != crate::design::application::FORMAT
        || spec.revision == 0
        || spec.id.is_empty()
        || spec.title.is_empty()
        || spec.parts.is_empty()
        || spec.parts.len() > 128
        || spec.inputs.len() > 128
        || spec.equations.len() > 256
        || spec.rules.len() > 256
        || spec.conditions.len() > 256
        || spec.evidence.len() > 256
    {
        return Err("应用设计名称、版本或规模无效".into());
    }
    let capture_ok = spec.metadata.get("capture").is_none_or(|c| {
        let stamp = &spec.metadata["validation"];
        c["status"] == "READY"
            && matches!(stamp["status"].as_str(), Some("reviewed" | "validated"))
            && stamp["scope"] == "private"
            && stamp["board_sha256"] == c["board_sha256"]
            && stamp["binding"] == c["binding"]
            && [
                "candidate_sha256",
                "project_sha256",
                "project_fingerprint",
                "signoff_sha256",
                "board_sha256",
                "binding",
            ]
            .iter()
            .all(|k| {
                stamp[*k].as_str().is_some_and(|session| {
                    session.len() == 64 && session.bytes().all(|b| b.is_ascii_hexdigit())
                })
            })
    });
    let approved = registered
        && capture_ok
        && spec.state == "reviewed"
        && !spec.evidence.is_empty()
        && spec.evidence.iter().all(|r| {
            r["url"]
                .as_str()
                .is_some_and(|x| x.starts_with("https://") || x.starts_with("urn:"))
                && r["page"].as_u64().is_some_and(|n| n > 0)
                && r["label"].as_str().is_some_and(|x| !x.is_empty())
                && r["sha256"]
                    .as_str()
                    .is_some_and(|h| h.len() == 64 && h.bytes().all(|c| c.is_ascii_hexdigit()))
        })
        && spec.metadata["import"]
            .get("unresolved")
            .is_none_or(|r| r.as_array().is_some_and(Vec::is_empty));
    Ok(approved)
}
fn evaluate(
    spec: &Template,
    params: &Value,
    checks: &mut Vec<Value>,
) -> Result<(Vars, Vars, Vars)> {
    let mut vars = Vars::new();
    let mut inputs = Vars::new();
    let mut calculated = Vars::new();
    let supplied: BTreeMap<String, f64> = optional(params, "inputs")?;
    if supplied.keys().any(|k| !spec.inputs.contains_key(k)) {
        return Err("存在模板未声明的工况".into());
    }
    for (name, f) in &spec.inputs {
        if !variable(name) || !(f.min..=f.max).contains(&f.default) {
            return Err(format!("参数 {name} 定义无效"));
        }
        let x = supplied.get(name).copied().unwrap_or(f.default);
        if !(f.min..=f.max).contains(&x) {
            checks.push(fail(
                "input",
                &format!("{name} 超出 {}–{} {}", f.min, f.max, f.unit),
            ));
        }
        vars.insert(name.clone(), x);
        inputs.insert(name.clone(), x);
    }
    for e in &spec.equations {
        source(e.source, spec)?;
        if !variable(&e.key) || vars.contains_key(&e.key) || e.unit.len() > 40 {
            return Err(format!("计算项 {} 重复或无效", e.key));
        }
        let x = expr::eval(&e.expr, &vars).map_err(|err| format!("{}：{err}", e.key))?;
        vars.insert(e.key.clone(), x);
        calculated.insert(e.key.clone(), x);
    }
    for c in &spec.conditions {
        source(c.source, spec)?;
        level(&c.level)?;
        let test = Test {
            left: c.left.clone(),
            op: c.op.clone(),
            right: c.right.clone(),
        };
        checks.push(json!({"kind":"condition","level":c.level,"ok":test.run(&vars)?,"message":c.message,"actual":expr::eval(&c.left,&vars)?,"limit":expr::eval(&c.right,&vars)?,"op":c.op,"source":c.source}));
    }
    Ok((inputs, calculated, vars))
}
fn resolve_rules(
    spec: &Template,
    net_names: &BTreeMap<String, String>,
    terminals: &BTreeMap<String, Option<String>>,
    prefix: &str,
) -> Result<Vec<Value>> {
    let distinct: BTreeSet<_> = net_names.values().collect();
    if distinct.len() != net_names.len() || spec.ports.iter().any(|n| !net_names.contains_key(n)) {
        return Err("外部端口未连接，或映射导致网络短接".into());
    }
    let mut rules = spec.rules.clone();
    for r in &mut rules {
        let k = text(r, "kind")?;
        level(text(r, "level")?)?;
        text(r, "message")?;
        let nr = match k {
            "decoupling" => 4,
            "path_length" | "proximity" | "separation" => 2,
            "trace_width" => 1,
            "review" => 0,
            _ => return Err(format!("不支持的应用规则 {k}")),
        };
        let key = if matches!(k, "separation" | "trace_width") {
            "nets"
        } else {
            "pins"
        };
        let min = matches!(k, "separation" | "trace_width");
        if nr > 0 {
            if rows(r, key).count() != nr {
                return Err(format!("规则 {k} 端点数不符"));
            }
            let lim = if min { "min_mm" } else { "max_mm" };
            if let Some(v) = r.get(lim) {
                if !v.as_f64().is_some_and(|v| v > 0. && v <= 10000.) {
                    return Err("应用规则限值无效".into());
                }
            } else if r["level"] == "required" {
                return Err("强制几何规则必须有明确限值".into());
            }
            for v in r[key].as_array_mut().unwrap() {
                let id = v.as_str().ok_or("缺少端点名")?;
                *v = if key == "nets" {
                    json!(net_names.get(id).ok_or("规则引用未知网络")?)
                } else {
                    let pin = format!("{prefix}{id}");
                    if !matches!(terminals.get(&pin), Some(Some(_))) {
                        return Err(format!("规则端点 {id} 不存在或未连接"));
                    }
                    json!(pin)
                };
            }
        }
        source(r["source"].as_u64().ok_or("规则缺少依据")? as usize, spec)?;
    }
    Ok(rules)
}
struct Resolver<'a> {
    lib: &'a Value,
    available: BTreeSet<&'a str>,
    vars: &'a Vars,
    cache: BTreeMap<String, Value>,
}
impl Resolver<'_> {
    fn resolve(
        &mut self,
        item: &Item,
        name: &str,
        [sx, sy]: [i64; 2],
        checks: &mut Vec<Value>,
    ) -> Result<Value> {
        let mut row = json!({"ref":name,"role":item.role,"available":false,"part_id":"","mpn":"","value":"","model_key":"","sch_nm":[sx,sy]});
        if let Some((id, mpn, nominal)) = selected(item, self.vars, &self.available)? {
            row["part_id"] = json!(id);
            row["mpn"] = json!(mpn);
            if self.available.contains(id) {
                if !self.cache.contains_key(id) {
                    self.cache
                        .insert(id.to_owned(), parts::application_part(self.lib, id)?);
                }
                let part = &self.cache[id];
                let keys: BTreeSet<_> = rows(part, "pins")
                    .filter_map(|pin| pin["id"].as_str())
                    .collect();
                let matched = part["mpn"] == mpn
                    && keys == item.pins.keys().map(String::as_str).collect()
                    && part["land_review"]["blocking"] != true
                    && nominal.is_none_or(|n| {
                        circuit::nominal(
                            part["symbol_kind"].as_str().unwrap_or(""),
                            part["value"].as_str().unwrap_or(""),
                        )
                        .is_some_and(|(_, val)| (val - n).abs() <= n.abs() * 1e-9)
                    });
                if !matched {
                    checks.push(fail(
                        "binding",
                        &format!("{name} 型号、引脚、标称值或封装核验不符"),
                    ));
                }
                row["model_key"] = part["model_key"].clone();
                row["value"] = part["value"].clone();
                row["available"] = json!(matched);
            } else {
                checks.push(fail("part", &format!("{name} 正式库缺少 {id} {mpn}")));
            }
        } else {
            checks.push(fail(
                "selection",
                &format!("{name} 没有满足参数和工况的正式料号"),
            ));
        }
        if let Some(sel) = &item.select {
            row["target"] = json!(expr::eval(&sel.target, self.vars)?);
        }
        Ok(row)
    }
}

fn pose(session: &DesignSession, params: &Value, idx: Option<usize>) -> Result<[i64; 3]> {
    let x: i64 = optional(params, "x")?;
    let y: i64 = optional(params, "y")?;
    let rotation: i64 = optional(params, "rotation")?;
    if x.unsigned_abs() > 10_000_000_000 || y.unsigned_abs() > 10_000_000_000 {
        return Err("应用原点超出范围".into());
    }
    let is_sch = idx.is_some_and(|i| session.docs[i].file.kind == "sch");
    if is_sch && rotation != 0 {
        return Err("原理图不支持整体旋转".into());
    }
    Ok([x, y, rotation])
}

fn registered_template<'a>(catalog: &'a Value, template: &Value) -> Result<Option<&'a Value>> {
    if template.to_string().len() > 4_000_000 {
        return Err("应用设计文件过大".into());
    }
    Ok(rows(catalog, "items")
        .find(|entry| entry["id"] == template["id"] && same_json(&entry["template"], template))
        .map(|entry| &entry["template"]))
}
