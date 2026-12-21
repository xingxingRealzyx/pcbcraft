//! Independent full-wave tasks. The plan freezes physical inputs, never a path to
//! an executable, a result or a caller's assertion that a task has passed.
use super::{Request, hash, rows};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

pub(super) mod bundle;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Component {
    reference: String,
    r_ohm: f64,
    l_nh: f64,
    c_pf: f64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Case {
    name: String,
    net: String,
    signal_pad: String,
    reference_pad: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_layer: Option<String>,
    start_mhz: f64,
    stop_mhz: f64,
    target_mhz: f64,
    points: usize,
    reference_ohm: f64,
    max_s11_db: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_efficiency_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_peak_gain_dbi: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    band_start_mhz: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    band_stop_mhz: Option<f64>,
    mesh: String,
    port_width_mm: f64,
    loss_tangent: f64,
    #[serde(default)]
    components: Vec<Component>,
}

fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && s.chars().count() <= 128 && !s.chars().any(char::is_control)
}

impl Case {
    fn validate(&self, req: &Request) -> Result<(), String> {
        if ![&self.name, &self.net, &self.signal_pad, &self.reference_pad]
            .iter()
            .all(|s| valid_name(s))
            || self.reference_pad == self.signal_pad
            || !req.required_nets.contains(&self.net)
            || req
                .required_pins
                .get(&self.signal_pad)
                .is_some_and(|n| n != &self.net)
            || req.required_pins.get(&self.reference_pad) == Some(&self.net)
            || self.reference_layer.as_ref().is_some_and(|l| {
                !pcb_session::design::stackup::canonical(req.layer_count).contains(l)
            })
        {
            return Err(
                "射频工况需要有效名称、已声明网络、同网信号焊盘及独立参考焊盘和有效参考层".into(),
            );
        }
        self.window()?;
        self.parts()
    }

    fn window(&self) -> Result<(), String> {
        let lo = self.band_start_mhz.unwrap_or(self.start_mhz);
        let hi = self.band_stop_mhz.unwrap_or(self.stop_mhz);
        if !(100.0..=20_000.0).contains(&self.start_mhz)
            || !(self.start_mhz + 0.01..=20_000.0).contains(&self.stop_mhz)
            || self.stop_mhz > 3.0 * self.start_mhz
            || !(3..=1001).contains(&self.points)
            || lo < self.start_mhz
            || hi > self.stop_mhz
            || hi <= lo
            || !(lo..=hi).contains(&self.target_mhz)
            || self.band_start_mhz.is_some() != self.band_stop_mhz.is_some()
        {
            return Err("请核对射频频段、采样数、扫频范围及目标频率".into());
        }
        // Never quietly discard the band edges when checking a worst-case limit.
        let step = (self.stop_mhz - self.start_mhz) / (self.points - 1) as f64;
        if [lo, hi].iter().any(|f| {
            let k = (f - self.start_mhz) / step;
            (k - k.round()).abs() > 1e-7
        }) || (hi - lo) / step < 2.0 - 1e-7
        {
            return Err("带内至少需要三个扫频点，且必须包含两个频带边界".into());
        }
        if !matches!(
            self.mesh.as_str(),
            "preview" | "standard" | "fine" | "ultra"
        ) || !(1.0..=1000.0).contains(&self.reference_ohm)
            || !(0.0..=0.25).contains(&self.loss_tangent)
            || (self.port_width_mm != 0.0 && !(0.1..=10.0).contains(&self.port_width_mm))
            || self.max_s11_db >= 0.0
            || self
                .min_efficiency_pct
                .is_some_and(|e| !(0.0..=100.0).contains(&e))
        {
            return Err("请检查网格、端口、介质及射频限值，max_s11_db 必须小于零".into());
        }
        Ok(())
    }

    fn parts(&self) -> Result<(), String> {
        let mut refs = BTreeSet::new();
        if self.components.len() > 128
            || self.components.iter().any(|c| {
                !valid_name(&c.reference)
                    || !refs.insert(&c.reference)
                    || !(0.0..=1e9).contains(&c.r_ohm)
                    || !(0.0..=1e6).contains(&c.l_nh)
                    || !(0.0..=1e9).contains(&c.c_pf)
            })
        {
            return Err("请检查射频器件位号、数量及串联 RLC 参数".into());
        }
        Ok(())
    }
}

// Shared numerical settings. An early design uses a geometric port rather
// than the pads which only exist in an assembled project.
pub(super) fn design_window(d: &Value) -> Result<(), String> {
    let mut params = json!({"signal_pad":"","reference_pad":""});
    for field in [
        "name",
        "net",
        "start_mhz",
        "stop_mhz",
        "target_mhz",
        "points",
        "reference_ohm",
        "max_s11_db",
        "min_efficiency_pct",
        "min_peak_gain_dbi",
        "band_start_mhz",
        "band_stop_mhz",
        "mesh",
        "port_width_mm",
        "loss_tangent",
    ] {
        if let Some(value) = d.get(field) {
            params[field] = value.clone();
        }
    }
    serde_json::from_value::<Case>(params)
        .map_err(|e| format!("天线扫频参数无效，{e}"))?
        .window()
}

pub(super) fn cases(req: &Request) -> Result<Value, String> {
    let mut names = BTreeSet::new();
    for case in &req.rf_cases {
        if !names.insert(&case.name) {
            return Err("rf_cases 工况名不能重复".into());
        }
        case.validate(req)?;
    }
    serde_json::to_value(&req.rf_cases).map_err(|e| e.to_string())
}

pub(super) fn uncovered(scope: &Value, plan: &Value) -> Vec<Value> {
    let cases = rows(&plan["antenna_designs"]);
    let mut missing = rows(&scope["antenna_nets"])
        .iter()
        .filter(|n| !cases.iter().any(|c| c["net"] == **n))
        .cloned()
        .collect::<Vec<_>>();
    if scope["antenna_mapping_unknown"] == true {
        missing.push(json!(
            "须从设计意图、器件或实际铜线确认天线馈点，不能仅凭工况声明"
        ));
    }
    if missing.is_empty() && scope["antenna_required"] == true && cases.is_empty() {
        missing.push(json!("请指定板载天线的实际馈电网络和工况"));
    }
    missing
}

pub(super) fn review(
    req: &Request,
    plan: &Value,
    plan_sha256: &str,
    sch: &Value,
    pcb: &Value,
    scope: &Value,
    simulate: bool,
) -> Result<Value, String> {
    let cases = rows(&plan["rf_cases"]);
    if cases.is_empty() {
        if simulate || req.evidence_dir.is_some() {
            return Err("整板场解需显式 rf_cases。布局前请用 project.antenna".into());
        }
        return Ok(json!({"required":false,"status":"NOT_APPLICABLE"}));
    }
    let Some(dir) = req.evidence_dir.as_deref().map(Path::new) else {
        return Ok(
            json!({"required":true,"status":"MISSING_EVIDENCE","next":"运行 project.simulate 并提交证据目录和指纹","recorded":false,"validated":false}),
        );
    };
    let input = json!({"format":"pcbcraft.rf-input/1","plan_sha256":plan_sha256,
        "board_sha256":hash(&pcb["data"])?, "sheet_sha256":hash(&sch["data"])?,
        "antenna_nets":scope["antenna_nets"]});

    let bundle = if simulate {
        bundle::collect(dir, &input, bundle::Source::Board(pcb), cases)?
    } else {
        match bundle::check(
            dir,
            &input,
            bundle::Source::Board(pcb),
            cases,
            req.expected_evidence_sha256.as_deref(),
        ) {
            Ok(value) => value,
            Err((status, reason)) => {
                return Ok(json!({"required":true,"status":status,"reason":reason,
                "recorded":false,"validated":false,"next":"检查工况与本机 EMCraft 后使用新目录重新采集"}));
            }
        }
    };
    let mut report = bundle;
    let results = rows(&report["cases"]);
    let recorded = cases.len() == results.len() && results.iter().all(|r| r["recorded"] == true);
    // Only the provider's independently recomputed evaluation is considered.
    let validated = recorded
        && results
            .iter()
            .all(|r| r["assessment"]["design_passed"] == true);
    let needs_model_review = results
        .iter()
        .any(|r| r["assessment"]["guidance"]["usable_for_tuning"] != true);
    report["usable_for_tuning"] = json!(recorded && !needs_model_review);
    report["required"] = json!(true);
    report["physical_validation"] = json!("UNMEASURED");
    report["recorded"] = json!(recorded);
    report["validated"] = json!(validated);
    report["status"] = json!(if !recorded {
        "INCOMPLETE"
    } else if validated {
        "PASS"
    } else {
        "SCREENING_ONLY"
    });
    report["next"] = json!(if !recorded {
        "补齐缺失工况或修正模型及运行环境后重算"
    } else if validated {
        "整板筛查达标，打样后核对匹配与辐射"
    } else if needs_model_review {
        "先按各工况 guidance 修正模型并检查收敛性，禁止用当前结果驱动调谐"
    } else {
        "按各工况 guidance 复核性能和模型简化，需工程评审及实测"
    });
    Ok(report)
}

pub(super) fn update_task(scope: &mut Value, rf: &Value) {
    if let Some(tasks) = scope["tasks"].as_array_mut() {
        for task in tasks.iter_mut().filter(|t| t["id"] == "full_board_rf") {
            task["status"] = rf["status"].clone();
        }
    }
}
