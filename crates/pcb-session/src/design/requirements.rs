//! A design brief can exist before a drawing. The same normalized record is
//! carried by the plan, task checkpoint and every replay of a candidate.
mod measure;
pub(super) use measure::measure;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

type Result<T> = std::result::Result<T, String>;
const FORMAT: &str = "pcbcraft.requirements/1";
const DOMAINS: [(&str, &str, &[&str]); 8] = [
    ("function", "需要哪些功能、器件和接口？", &["nets"]),
    (
        "mechanical",
        "板框、厚度、孔位和接口位置有什么限制？",
        &["width_mm", "height_mm", "thickness_mm"],
    ),
    (
        "electrical",
        "有哪些电源、负载、信号和回流要求？",
        &["max_drop_mv"],
    ),
    (
        "manufacturing",
        "指定了板厂、层数或制程能力吗？",
        &["layer_count", "min_via_mm"],
    ),
    (
        "cost",
        "几片裸板、用什么币种结算、整批预算多少？",
        &["quantity", "currency", "total"],
    ),
    ("environment", "工作环境和温度范围是什么？", &["max_temp_c"]),
    (
        "appearance",
        "外观、丝印或对称性有什么偏好？",
        &["min_score"],
    ),
    ("acceptance", "验收指标和必做测试有哪些？", &["max_vias"]),
];

fn fields(v: &Value, allowed: &[&str], where_: &str) -> Result<()> {
    for k in v
        .as_object()
        .ok_or_else(|| format!("{where_} 必须为对象"))?
        .keys()
    {
        if !allowed.contains(&k.as_str()) {
            return Err(format!("{where_} 不支持字段 {k}"));
        }
    }
    Ok(())
}

fn validate_value(key: &str, v: &Value) -> bool {
    match key {
        "nets" => v.as_array().is_some_and(|a| {
            let mut names = BTreeSet::new();
            !a.is_empty()
                && a.iter().all(|n| {
                    n.as_str()
                        .is_some_and(|s| !s.is_empty() && s == s.trim() && names.insert(s))
                })
        }),
        "layer_count" => v
            .as_u64()
            .is_some_and(|n| (2..=64).contains(&n) && n % 2 == 0),
        "quantity" => v.as_u64().is_some_and(|n| (1..=1_000_000_000).contains(&n)),
        "currency" => v
            .as_str()
            .is_some_and(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_uppercase())),
        "total" => money(v).is_some(),
        "max_vias" => v.as_u64().is_some(),
        "min_score" => v.as_f64().is_some_and(|s| (0.0..=100.).contains(&s)),
        "max_temp_c" => v.as_f64().is_some_and(|x| x >= -273.15 && x.is_finite()),
        "max_drop_mv" => v.as_f64().is_some_and(|x| x >= 0. && x.is_finite()),
        _ => v.as_f64().is_some_and(|n| {
            (0.000_001..=1_000_000.).contains(&n) && (n * 1e6 - (n * 1e6).round()).abs() < 1e-5
        }),
    }
}

/// Quotes and limits are compared in exact hundredths, never rounded down.
pub fn money(v: &Value) -> Option<u64> {
    let total = v.as_f64()?;
    if !(0.0..=1e12).contains(&total) {
        return None;
    }
    let n = total * 100.;
    ((n.round() / 100.).to_bits() == total.to_bits()).then(|| n.round() as u64)
}

fn validate_item(domain: &str, item: &Value, keys: &[&str]) -> Result<()> {
    let allowed = [&["state", "note"][..], keys].concat();
    fields(item, &allowed, domain)?;
    let state = item["state"]
        .as_str()
        .ok_or_else(|| format!("{domain} 缺少 state"))?;
    if matches!(state, "missing" | "unrestricted") {
        if item.as_object().unwrap().len() != 1 {
            return Err(format!("{domain} 未提供或无限制时不能保留数值或说明"));
        }
        return Ok(());
    }
    if !matches!(state, "preference" | "required") || item.as_object().unwrap().len() == 1 {
        return Err(format!(
            "{domain} 需要有效状态，偏好和硬约束须给出说明或指标"
        ));
    }
    if item.get("note").is_some_and(|n| {
        n.as_str()
            .is_none_or(|s| s.trim().is_empty() || s.len() > 16_384)
    }) {
        return Err(format!("{domain}.note 必须为非空说明"));
    }
    for &k in keys {
        if let Some(v) = item.get(k)
            && !validate_value(k, v)
        {
            return Err(format!("{domain}.{k} 格式或范围无效"));
        }
    }
    if domain == "cost"
        && !matches!(
            keys.iter().filter(|&&k| item.get(k).is_some()).count(),
            0 | 3
        )
    {
        return Err("裸板整批预算须同时提供 quantity、currency、total".into());
    }
    Ok(())
}

/// Check a user-supplied brief. This read operation never confirms one.
pub fn inspect(raw: &Value) -> Result<Value> {
    fields(raw, &["format", "items", "confirmed_sha256"], "brief")?;
    if raw["format"] != FORMAT {
        return Err(format!("brief.format 应为 {FORMAT}"));
    }
    let mut items = raw["items"].clone();
    fields(&items, &DOMAINS.map(|(k, _, _)| k), "items")?;
    let mut questions = vec![];
    for (domain, question, keys) in DOMAINS {
        if items.get(domain).is_none() {
            items[domain] = json!({"state":"missing"});
        }
        // JSON.stringify on the desktop serializes 60.0 as 60. Keep the same
        // confirmation when an integral measurement crosses that boundary.
        for &key in keys {
            let v = &items[domain][key];
            if v.is_f64()
                && let Some(n) = v.as_f64()
                && n.fract() == 0.0
                && n.abs() <= 9_007_199_254_740_991.
            {
                items[domain][key] = json!(n as i64);
            }
        }
        validate_item(domain, &items[domain], keys)?;
        if items[domain]["state"] == "missing" {
            questions.push(json!({"domain":domain,"question":question}));
        }
    }
    let mut brief = json!({"format":FORMAT,"items":items});
    brief.sort_all_objects();
    let sha = format!("{:x}", Sha256::digest(brief.to_string().as_bytes()));
    let confirmed = questions.is_empty() && raw["confirmed_sha256"] == sha;
    if confirmed {
        brief["confirmed_sha256"] = json!(&sha);
    }
    let status = if !questions.is_empty() {
        "INCOMPLETE"
    } else if confirmed {
        "CONFIRMED"
    } else {
        "DRAFT"
    };
    Ok(
        json!({"brief":brief,"questions":questions,"status":status,"ready":confirmed,
        "confirmed":confirmed,"sha256":sha,"stale":raw.get("confirmed_sha256").is_some() && !confirmed}),
    )
}

pub(super) fn request(p: &Value) -> Result<Value> {
    fields(p, &["brief"], "project.requirements")?;
    inspect(
        p.get("brief")
            .unwrap_or(&json!({"format":FORMAT,"items":{}})),
    )
}

pub(super) fn normalize(raw: &Value) -> Result<Value> {
    let info = inspect(raw)?;
    if info["stale"] == true {
        return Err("需求确认已过期，请移除旧 confirmed_sha256，复核变更后重新确认".into());
    }
    Ok(info["brief"].clone())
}

/// An independent trial may depart from project requirements. It cannot replace
/// the board while a stored hard constraint is changed or omitted.
pub(super) fn conflict(data: &Value, task: &Value) -> bool {
    let Some(stored) = data.get("design_brief") else {
        return false;
    };
    let Ok(original) = normalize(stored) else {
        return true;
    };
    DOMAINS.iter().any(|&(k, _, _)| {
        original["items"][k]["state"] == "required" && original["items"][k] != task["items"][k]
    })
}

pub(super) fn outline(brief: Option<&Value>) -> Value {
    let dimension = |k: &str, fallback: i64| {
        brief
            .and_then(|b| b["items"]["mechanical"][k].as_f64())
            .map_or(fallback, |mm| (mm * 1e6).round() as i64)
    };
    json!({"type":"outline","id":uuid::Uuid::now_v7(),"x":0,"y":0,
        "w":dimension("width_mm",60_000_000),"h":dimension("height_mm",40_000_000),
        "layer":"Board Outline"})
}

/// Carry the brief into the initial physical design. Explicit stack choices
/// override preferences, but conflicting hard requirements are a planning error.
pub(super) fn configure_board(
    data: &mut Value,
    params: &Value,
    brief: Option<&Value>,
) -> Result<()> {
    let Some(brief) = brief else {
        return super::stackup::configure(data, params);
    };
    let mut stack = params.clone();
    let mechanical = &brief["items"]["mechanical"];
    let fab = &brief["items"]["manufacturing"];
    let layers = fab["layer_count"].as_u64();
    let thickness = mechanical["thickness_mm"]
        .as_f64()
        .map(|mm| (mm * 1e6).round() as i64);
    if stack.get("layers").is_none()
        && stack.get("layer_count").is_none()
        && let Some(n) = layers
    {
        stack["layer_count"] = json!(n);
    }
    if stack.get("board_thickness_nm").is_none()
        && let Some(n) = thickness
    {
        stack["board_thickness_nm"] = json!(n);
    }
    super::stackup::configure(data, &stack)?;
    if fab["state"] == "required"
        && layers.is_some_and(|n| super::stackup::names(data).len() as u64 != n)
        || mechanical["state"] == "required"
            && thickness.is_some_and(|n| data["board_thickness_nm"] != n)
    {
        return Err("拟建叠层与硬性层数或板厚不一致".into());
    }
    data["design_brief"] = brief.clone();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::DesignSession;

    #[test]
    fn integral_measurements_round_trip_between_desktop_and_cli() {
        let mut raw = json!({"format":FORMAT,"items":{"cost":{
            "state":"required","quantity":5,"currency":"CNY","total":60.0}}});
        let digest = inspect(&raw).unwrap()["sha256"].clone();
        raw["items"]["cost"]["total"] = json!(60);
        assert_eq!(digest, inspect(&raw).unwrap()["sha256"]);
        raw["items"]["cost"]["total"] = json!(60.01);
        assert_ne!(digest, inspect(&raw).unwrap()["sha256"]);
    }

    #[test]
    fn changed_project_limits_allow_trials_but_not_adoption() {
        let mut s = DesignSession::default();
        let saved =
            json!({"format":FORMAT,"items":{"acceptance":{"state":"required","max_vias":0}}});
        let ws = s
            .request(
                "project.create",
                json!({"name":"limits","template":"two_layer","brief":saved}),
            )
            .unwrap();
        let board = &ws["documents"][1];
        let mut changed = json!({"format":FORMAT,"items":{}});
        for (domain, _, _) in DOMAINS {
            changed["items"][domain] = json!({"state":"unrestricted"});
        }
        changed["confirmed_sha256"] = inspect(&changed).unwrap()["sha256"].clone();
        let mut p = json!({"document_id":board["id"],"expected_revision":board["revision"],
            "objective":"trial","policy":{"brief":changed}});
        let start = s.request("task.create", p.clone()).unwrap();
        assert_eq!(start["next_actions"][0], "sync_requirements");
        p["task_id"] = start["task_id"].clone();
        assert!(s.request("task.adopt", p).unwrap_err().contains("硬约束"));
    }

    #[test]
    fn conversion_inherits_outline_but_respects_explicit_layer_choice_over_preference() {
        let (_home, mut s) = crate::design::parts::fixture();
        let brief = json!({"format":FORMAT,"items":{
            "mechanical":{"state":"required","width_mm":70.5,"height_mm":55},
            "manufacturing":{"state":"preference","layer_count":4}}});
        s.request(
            "project.create",
            json!({"name":"dimensions","template":"sheet","brief":brief}),
        )
        .unwrap();
        s.request(
            "parts.place",
            json!({"part_id":"C_0603","reference":"C1","x":0,"y":0}),
        )
        .unwrap();
        let ws = s.request("sheet.to_pcb", json!({"layer_count":2})).unwrap();
        let data = &ws["documents"][1]["data"];
        assert_eq!(super::super::stackup::names(data).len(), 2);
        let outline = data["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["type"] == "outline")
            .unwrap();
        assert_eq!(outline["w"], 70_500_000);
        assert_eq!(outline["h"], 55_000_000);
    }

    #[test]
    fn task_inherits_missing_answers_and_requires_confirmation_on_replay() {
        let mut s = DesignSession::default();
        let brief = json!({"format":FORMAT,"items":{"manufacturing":{"state":"required","layer_count":2},
            "acceptance":{"state":"required","max_vias":0},"cost":{"state":"required","total":11.99,"currency":"EUR","quantity":7}}});
        let ws = s
            .request(
                "project.create",
                json!({"name":"draft","template":"two_layer","brief":brief}),
            )
            .unwrap();
        let board = &ws["documents"][1];
        let mut p = json!({"document_id":board["id"],"expected_revision":board["revision"],"objective":"inspect"});
        let start = s.request("task.create", p.clone()).unwrap();
        let review = &start["baseline"]["requirements"];
        assert_eq!(review["questions"].as_array().unwrap().len(), 5);
        assert_eq!(review["ready"], false);
        assert_eq!(start["next_actions"][0], "confirm_requirements");
        p["task_id"] = start["task_id"].clone();
        let record = s.request("task.checkpoint", p.clone()).unwrap();
        assert_eq!(record["policy"]["brief"], board["data"]["design_brief"]);
        assert!(
            s.request("task.adopt", p.clone())
                .unwrap_err()
                .contains("确认")
        );
        s.request("task.cancel", p.clone()).unwrap();
        p["checkpoint"] = record;
        let restored = s.request("task.resume", p).unwrap();
        assert_eq!(*review, restored["baseline"]["requirements"]);
    }

    #[test]
    fn measure_does_not_invent_cost_or_skip_failed_scenarios() {
        let b = normalize(&json!({"format":FORMAT,"items":{
            "manufacturing":{"state":"required","min_via_mm":0.3},
            "electrical":{"state":"required","max_drop_mv":30},
            "environment":{"state":"required","max_temp_c":50},
            "acceptance":{"state":"preference","max_vias":0},
            "cost":{"state":"required","quantity":7,"currency":"EUR","total":10.01}
        }}))
        .unwrap();
        let data = json!({"objects":[{"type":"via","drill":290_000}]});
        let sim = json!({"cases":[{"mode":"pi","metrics":[{"key":"drop_mv","value":20}]},
            {"mode":"pi","status":"unknown"},
            {"mode":"thermal","metrics":[{"key":"temp_c","value":51}]}]});
        let review = measure(&b, &data, &Value::Null, &sim);
        assert_eq!(review["blockers"].as_array().unwrap().len(), 3);
        assert_eq!(review["warnings"].as_array().unwrap().len(), 1);
        let quote = review["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["domain"] == "cost")
            .unwrap();
        assert_eq!(quote["status"], "PENDING");
        assert_eq!(quote["actual"], Value::Null);
    }
}
