//! Translate SI stimulus evidence into the native linear source model.
//! Qualification covers declared data and interpolation. It cannot authenticate
//! an external document, identify a physical device or verify its operating mode.
use serde::Deserialize;
use serde_json::{Value, json};

use super::simulation::number;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    current_ma: f64,
    voltage_v: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Model {
    kind: String,
    from_pad: String,
    #[serde(default)]
    negative_from_pad: String,
    device: String,
    source_kind: String,
    source_ref: String,
    conditions: String,
    rise_ns: f64,
    points: [Point; 2],
}

pub(super) fn declared(value: &str) -> bool {
    !value.trim().is_empty()
        && !value.chars().any(char::is_control)
        && value.chars().any(char::is_alphanumeric)
        && !matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "n/a"
                | "unknown"
                | "tbd"
                | "todo"
                | "none"
                | "null"
                | "true"
                | "false"
                | "trusted"
                | "未知"
                | "待定"
                | "待补"
                | "未提供"
        )
}

impl Model {
    fn read(params: &Value, raw: &Value) -> Result<Self, String> {
        // Serde structs can also accept positional sequences. Require keyed
        // readings so voltage and current units are always explicit.
        if !raw.is_object()
            || !raw["points"]
                .as_array()
                .is_some_and(|points| points.len() == 2 && points.iter().all(Value::is_object))
        {
            return Err("driver_model 需要两组标明 current_ma 和 voltage_v 的取样点".into());
        }
        let model = Self::deserialize(raw).map_err(|e| format!("driver_model 结构无效，{e}"))?;
        if model.kind != "thevenin" {
            return Err("driver_model.kind 仅支持 thevenin".into());
        }
        if !matches!(model.source_kind.as_str(), "datasheet" | "measurement")
            || !declared(&model.device)
            || !declared(&model.source_ref)
            || !declared(&model.conditions)
        {
            return Err(
                "驱动模型需声明器件、datasheet 或 measurement 来源、可追溯出处和测试条件".into(),
            );
        }
        if !declared(&model.from_pad) || params["from_pad"] != model.from_pad {
            return Err("驱动模型的 from_pad 必须与信号发送端一致".into());
        }
        if let Some(negative) = params.get("negative_net") {
            if negative.as_str().is_none_or(|net| net.trim().is_empty())
                || negative == &params["signal_net"]
                || !declared(&model.negative_from_pad)
                || model.negative_from_pad == model.from_pad
                || params["negative_from_pad"] != model.negative_from_pad
            {
                return Err("差分驱动需两条独立网络及匹配的发送焊盘，同名焊盘请使用独立 ID".into());
            }
        } else if raw.get("negative_from_pad").is_some()
            || params.get("negative_from_pad").is_some()
        {
            return Err("单端驱动模型不接受负端发送焊盘".into());
        }
        for field in ["source_ohm", "step_v", "rise_ns"] {
            if params.get(field).is_some() {
                return Err(format!("driver_model 不能混用外层 {field}"));
            }
        }
        for field in ["load_ohm", "load_pf"] {
            if params.get(field).is_none() {
                return Err(format!("驱动模型需要明确接收端负载 {field}"));
            }
        }
        Ok(model)
    }

    fn apply(mut self, effective: &mut Value) -> Result<[f64; 2], String> {
        // Both points use positive current delivered to a load, referred to
        // the low state. An open circuit or a short can be one endpoint.
        self.points
            .sort_by(|a, b| a.current_ma.total_cmp(&b.current_ma));
        for point in &self.points {
            if !point.current_ma.is_finite()
                || point.current_ma < 0.
                || !point.voltage_v.is_finite()
                || point.voltage_v < 0.
            {
                return Err("两点电压及向负载输出的电流应为非负有限数".into());
            }
        }
        let [light, heavy] = self.points;
        let delta_ma = heavy.current_ma - light.current_ma;
        let drop_v = light.voltage_v - heavy.voltage_v;
        // A nearly singular fit loses significance before the division.
        if delta_ma <= heavy.current_ma * f64::EPSILON.sqrt()
            || drop_v <= light.voltage_v * f64::EPSILON.sqrt()
        {
            return Err("驱动模型需两个可区分的负载点，输出电流增大时电压应降低".into());
        }
        let source = 1000. * drop_v / delta_ma;
        let step = light.voltage_v + source * light.current_ma / 1000.;
        effective["source_ohm"] = json!(source);
        effective["step_v"] = json!(step);
        effective["rise_ns"] = json!(self.rise_ns);
        Ok([light.current_ma, heavy.current_ma])
    }
}

pub(in crate::design) fn resolve(p: &Value) -> Result<(Value, Value), String> {
    let mut effective = p.clone();
    let model = effective
        .as_object_mut()
        .ok_or("仿真驱动参数必须是对象")?
        .remove("driver_model");
    let mut reasons = vec![];
    let mut assumptions = vec!["采用 10% 至 90% 上升时间和线性源阻抗，不含封装寄生和驱动非线性。"];
    let (mut report, range) = if let Some(raw) = model {
        let range = Model::read(p, &raw)?.apply(&mut effective)?;
        assumptions.push("来源和测试条件由工况声明，未独立核验原始资料。");
        (raw, Some(range))
    } else {
        reasons.push(
            "缺少与发送焊盘绑定的器件、出处、测试条件和两组负载电压电流数据，驱动按估算处理"
                .to_owned(),
        );
        (json!({"kind":"estimated","from_pad":p["from_pad"]}), None)
    };
    if p.get("negative_net").is_some() {
        report["negative_from_pad"] = p["negative_from_pad"].clone();
        assumptions.push("差分两侧共用同一驱动与负载模型，未建模两侧驱动失配。");
    }
    let mut defaults = vec![];
    // Same units, defaults and physical ranges as si::Stimulus::read.
    let mut read = |key: &'static str, default, low, high| -> Result<f64, String> {
        let value = number(&effective, key, default, low, high)?;
        if effective.get(key).is_none() {
            defaults.push(key);
            effective[key] = json!(value);
        }
        report[key] = json!(value);
        Ok(value)
    };
    let source = read("source_ohm", 45., 0.01, 1e6)?;
    let step = read("step_v", 3.3, 0.0001, 1000.)?;
    read("rise_ns", 0.8, 0.001, 1e4)?;
    let load = read("load_ohm", 45., 0.01, 1e12)?;
    read("load_pf", 3., 0., 1e4)?;
    if !defaults.is_empty() {
        reasons.push(format!("未声明 {}，使用求解器默认值", defaults.join("、")));
    }
    if let Some([low, high]) = range {
        let current = 1000. * step / (source + load);
        report["sample_current_ma"] = json!([low, high]);
        let tolerance = 64. * f64::EPSILON * current.max(high);
        let extrapolated = current < low - tolerance || current > high + tolerance;
        if extrapolated {
            reasons.push(format!(
                "设计负载的稳态电流 {current:.6} mA 超出取样区间 {low} 至 {high} mA，结果依赖外推"
            ));
        }
        report["load_current_ma"] = json!(current);
        report["extrapolated"] = json!(extrapolated);
    }
    report["defaults"] = json!(defaults);
    report["qualified"] = json!(reasons.is_empty());
    report["reasons"] = json!(reasons);
    report["assumptions"] = json!(assumptions);
    Ok((effective, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured() -> Value {
        json!({
            "mode":"si","signal_net":"line","from_pad":"out","to_pad":"in",
            "load_ohm":620.0,"load_pf":6.0,
            "driver_model":{
                "kind":"thevenin","from_pad":"out","device":"bench buffer",
                "source_kind":"measurement","source_ref":"run-42.csv rows 20–21",
                "conditions":"3.3 V, 25 °C, push pull","rise_ns":0.8,
                "points":[{"voltage_v":2.9,"current_ma":10.0},{"voltage_v":3.22,"current_ma":2.0}]
            }
        })
    }

    fn close(actual: &Value, expected: f64) {
        assert!(
            (actual.as_f64().unwrap() - expected).abs() < 1e-9,
            "{actual} vs {expected}"
        );
    }

    #[test]
    fn fits_two_loads_in_either_order_and_preserves_the_raw_case() {
        let mut p = measured();
        for source in ["measurement", "datasheet"] {
            p["driver_model"]["source_kind"] = json!(source);
            p["driver_model"]["points"]
                .as_array_mut()
                .unwrap()
                .reverse();
            let before = p.clone();
            let (effective, report) = resolve(&p).unwrap();
            assert_eq!(p, before);
            assert!(effective.get("driver_model").is_none());
            assert_eq!(effective["signal_net"], "line");
            assert_eq!(report["qualified"], true);
            assert_eq!(report["source_ref"], p["driver_model"]["source_ref"]);
            assert_eq!(report["reasons"], json!([]));
            assert_eq!(report["sample_current_ma"], json!([2., 10.]));
            close(&effective["source_ohm"], 40.);
            close(&effective["step_v"], 3.3);
            close(&effective["rise_ns"], 0.8);
            close(&report["load_current_ma"], 5.);
        }
    }

    #[test]
    fn outside_measured_current_range_is_extrapolation_not_qualification() {
        for (load, interpolated) in [(1610., true), (290., true), (100_000., false), (45., false)] {
            let mut p = measured();
            p["load_ohm"] = json!(load);
            let (effective, r) = resolve(&p).unwrap();
            assert_eq!(r["qualified"], interpolated, "{r}");
            assert_eq!(r["extrapolated"], !interpolated);
            assert_eq!(r["reasons"].as_array().unwrap().is_empty(), interpolated);
            assert_eq!(effective["load_ohm"], load);
        }
        let mut p = measured();
        p["driver_model"]["points"][1] = json!({"current_ma":0,"voltage_v":3.3});
        assert_eq!(resolve(&p).unwrap().1["qualified"], true);
    }

    #[test]
    fn legacy_values_are_estimates_even_when_all_five_are_explicit() {
        let (effective, r) = resolve(&json!({})).unwrap();
        assert_eq!(
            effective,
            json!({"source_ohm":45.,"rise_ns":0.8,"step_v":3.3,"load_ohm":45.,"load_pf":3.})
        );
        assert_eq!(r["defaults"].as_array().unwrap().len(), 5);
        assert_eq!(r["qualified"], false);
        let (same, explicit) = resolve(&effective).unwrap();
        assert_eq!(effective, same);
        assert_eq!(explicit["defaults"], json!([]));
        assert_eq!(explicit["qualified"], false);
        assert!(!explicit["reasons"].as_array().unwrap().is_empty());
        assert!(resolve(&json!({"load_ohm":0.0})).is_err());
    }

    #[test]
    fn rejecting_spoofed_sources_mixed_overrides_and_undeclared_loads() {
        for (key, value) in [
            ("trusted", json!(true)),
            ("qualified", json!(true)),
            ("source_kind", json!("assumed")),
            ("source_ref", json!(" ")),
            ("device", json!("unknown")),
            ("conditions", json!("?")),
            ("rise_ns", json!(0.)),
            ("kind", json!("ibis")),
            ("from_pad", json!("different")),
            ("negative_from_pad", json!("spurious")),
        ] {
            let mut p = measured();
            p["driver_model"][key] = value;
            assert!(resolve(&p).is_err(), "{key}");
        }
        for key in ["load_ohm", "load_pf", "from_pad"] {
            let mut p = measured();
            p.as_object_mut().unwrap().remove(key);
            assert!(resolve(&p).is_err(), "{key}");
        }
        for key in ["source_ohm", "step_v", "rise_ns"] {
            let mut p = measured();
            p[key] = json!(1.);
            assert!(resolve(&p).is_err(), "{key}");
        }
    }

    #[test]
    fn refuses_ill_conditioned_or_physically_inconsistent_fits() {
        for (ma, v) in [
            (-1., 3.3),
            (1., -0.1),
            (10., 3.3),
            (9.999_999_999, 3.3),
            (1., 2.9),
            (1., 2.8),
            (1., 2000.),
            (1., 2.900_001),
        ] {
            let mut p = measured();
            p["driver_model"]["points"][1] = json!({"current_ma":ma,"voltage_v":v});
            assert!(resolve(&p).is_err(), "{p}");
        }
        let mut p = measured();
        p["driver_model"]["points"][0]["trusted"] = json!(true);
        assert!(resolve(&p).is_err());
        p["driver_model"]["points"] = json!([{"current_ma":1.,"voltage_v":3.}]);
        assert!(resolve(&p).is_err());
    }

    #[test]
    fn differential_model_binds_both_drivers_and_discloses_symmetry() {
        let mut p = measured();
        p["negative_net"] = json!("line_b");
        p["negative_from_pad"] = json!("out_b");
        p["negative_to_pad"] = json!("in_b");
        assert!(resolve(&p).is_err());
        p["driver_model"]["negative_from_pad"] = json!("other");
        assert!(resolve(&p).is_err());
        p["driver_model"]["negative_from_pad"] = json!("out_b");
        let (_, r) = resolve(&p).unwrap();
        assert_eq!(r["qualified"], true);
        assert_eq!(r["negative_from_pad"], "out_b");
        assert!(r["assumptions"].to_string().contains("差分"));
    }

    #[test]
    fn no_positional_points_or_self_attestation() {
        let mut p = measured();
        p["driver_model"]["points"] = json!([[0., 3.3], [10., 2.9]]);
        assert!(resolve(&p).is_err());
        for raw in [Value::Null, json!([]), json!({"trusted":true})] {
            p["driver_model"] = raw;
            assert!(resolve(&p).is_err());
        }
        let mut p = measured();
        p["negative_net"] = json!("same_pin");
        p["driver_model"]["negative_from_pad"] = p["from_pad"].clone();
        p["negative_from_pad"] = p["from_pad"].clone();
        assert!(resolve(&p).is_err());
        assert!(
            !resolve(&json!({"trusted":true})).unwrap().1["qualified"]
                .as_bool()
                .unwrap()
        );
    }
}
