//! Screen a single rising step at the declared receiving pad. The solver has
//! no bit sequence or receiver internals. Never infer thresholds from the net.
use super::driver;
use serde_json::{Value, json};

struct Receiver {
    low: f64,
    high: f64,
    window: Option<[f64; 2]>,
}

fn read(params: &Value) -> Result<Option<Receiver>, String> {
    let Some(model) = params.get("receiver_model") else {
        return Ok(None);
    };
    if ["negative_net", "negative_from_pad", "negative_to_pad"]
        .iter()
        .any(|k| params.get(k).is_some())
    {
        return Err("receiver_model 仅支持单端 SI 工况".into());
    }
    let fields = model.as_object().ok_or("receiver_model 必须为对象")?;
    if model["to_pad"] != params["to_pad"]
        || ["to_pad", "device", "source_ref", "conditions"]
            .iter()
            .any(|k| !model[k].as_str().is_some_and(driver::declared))
    {
        return Err("接收模型需匹配 to_pad，并提供器件、门限及采样条件的依据".into());
    }
    let number = |k: &str| {
        model[k]
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.)
            .ok_or_else(|| format!("receiver_model.{k} 须为非负有限数"))
    };
    let low = number("vil_v")?;
    let high = number("vih_v")?;
    if low >= high || high > 1000. {
        return Err("接收门限需要 0 ≤ vil_v < vih_v ≤ 1000 V".into());
    }
    let window = match model["role"].as_str() {
        Some("clock") => None,
        Some("data") => {
            let sample = number("sample_ns")?;
            let end = sample + number("hold_ns")?;
            if !end.is_finite() {
                return Err("采样保持时窗溢出".into());
            }
            Some([sample - number("setup_ns")?, end])
        }
        _ => return Err("receiver_model.role 需要 clock 或 data".into()),
    };
    for k in fields.keys() {
        match k.as_str() {
            "role" | "to_pad" | "device" | "source_ref" | "conditions" | "vil_v" | "vih_v" => {}
            "sample_ns" | "setup_ns" | "hold_ns" if window.is_some() => {}
            _ => return Err(format!("接收模型不支持字段 {k}")),
        }
    }
    Ok(Some(Receiver { low, high, window }))
}

pub(in crate::design) fn validate(params: &Value) -> Result<(), String> {
    read(params).map(|_| ())
}

struct Sample {
    time: f64,
    input: f64,
    output: f64,
}

// Align to the stimulus itself. Solver padding changes with edge and delay.
fn waveform(result: &Value) -> Option<(Vec<Sample>, f64)> {
    let times = result["time_ns"].as_array()?;
    let input = result["input_v"].as_array()?;
    let output = result["voltage_v"].as_array()?;
    if times.len() < 2 || input.len() != times.len() || output.len() != times.len() {
        return None;
    }
    let mid = result["driver"]["step_v"].as_f64()? / 2.;
    if mid <= 0. || input.first()?.as_f64()? >= mid || input.last()?.as_f64()? < mid {
        return None;
    }
    let mut wave: Vec<Sample> = Vec::with_capacity(times.len());
    let mut launch = None;
    for ((t, v), out) in times.iter().zip(input).zip(output) {
        let (time, input, output) = (t.as_f64()?, v.as_f64()?, out.as_f64()?);
        if let Some(prev) = wave.last() {
            if time <= prev.time {
                return None;
            }
            if prev.input < mid && input >= mid {
                if launch.is_some() {
                    return None;
                }
                let fraction = (mid - prev.input) / (input - prev.input);
                launch = Some(prev.time + fraction * (time - prev.time));
            }
        }
        wave.push(Sample {
            time,
            input,
            output,
        });
    }
    Some((wave, launch?))
}

// A piecewise-linear trace attains its minimum at a window boundary or
// any enclosed sample. Include both boundaries even for a zero-width window.
fn window_min(wave: &[Sample], start: f64, end: f64) -> Option<f64> {
    if start < wave.first()?.time || end > wave.last()?.time {
        return None;
    }
    wave.windows(2)
        .filter_map(|pair| {
            let (a, b) = (&pair[0], &pair[1]);
            let (left, right) = (start.max(a.time), end.min(b.time));
            if left > right {
                return None;
            }
            let at = |t: f64| {
                let f = (t - a.time) / (b.time - a.time);
                (1. - f) * a.output + f * b.output
            };
            Some(at(left).min(at(right)))
        })
        .reduce(f64::min)
}

fn check(receiver: &Receiver, result: &Value, report: &mut Value) -> (&'static str, &'static str) {
    let Some((wave, launch)) = waveform(result) else {
        return ("UNKNOWN", "接收筛查缺少完整波形或唯一的输入半幅上升沿");
    };
    report["launch_ns"] = json!(launch);
    report["coverage_ns"] = json!([wave[0].time - launch, wave[wave.len() - 1].time - launch]);
    // Count only complete transitions between guaranteed logic levels. An
    // excursion into the undefined band alone cannot prove an extra edge.
    let (mut rising, mut falling) = (0, 0);
    let mut high = wave[0].output >= receiver.high;
    let mut uncertain = false;
    let mut previous = wave[0].output;
    for point in &wave[1..] {
        let v = point.output;
        if !high && v >= receiver.high {
            rising += 1;
            high = true;
        } else if high && v <= receiver.low {
            falling += 1;
            high = false;
        } else if (high && v < receiver.high) || (!high && previous > receiver.low && v < previous)
        {
            uncertain = true;
        }
        previous = v;
    }
    report["rising_edges"] = json!(rising);
    report["falling_edges"] = json!(falling);
    if let Some([start, end]) = receiver.window {
        report["window_ns"] = json!([start, end]);
        let Some(minimum) = window_min(&wave, launch + start, launch + end) else {
            return ("UNKNOWN", "建立或保持时间超出接收波形覆盖范围");
        };
        report["window_min_v"] = json!(minimum);
        if minimum <= receiver.low {
            return ("ERROR", "预期高电平的建立保持时窗内出现确定低电平");
        }
        if minimum < receiver.high {
            return ("WARNING", "建立保持时窗内电压进入接收端未定义区间");
        }
    } else if wave[0].output > receiver.low {
        return ("UNKNOWN", "未捕获确定的时钟初始低电平");
    } else if falling > 0 {
        return (
            "ERROR",
            "单次上升激励后时钟再次进入确定低电平，存在额外边沿",
        );
    } else if rising == 0 {
        if wave.iter().all(|p| p.output <= receiver.low) {
            return ("ERROR", "时钟在仿真时窗内始终为确定低电平");
        }
        return ("WARNING", "时钟在仿真时窗内未达到确定高电平");
    } else if uncertain {
        return ("WARNING", "时钟在未定义电平区间内回摆，需复核实际翻转门限");
    }
    ("PASS", "")
}

pub(super) fn assess(params: &Value, result: &Value, qualified: bool) -> Result<Value, String> {
    let Some(receiver) = read(params)? else {
        return Ok(Value::Null);
    };
    let mut report = params["receiver_model"].clone();
    report["scope"] = json!(
        "仅筛查单次上升阶跃，时间相对输入半幅上升沿，采样点之间按线性插值。未计算完整位流、接收器内部滤波和抖动。"
    );
    let (nominal, reason) = check(&receiver, result, &mut report);
    let mut reasons = Vec::new();
    if !reason.is_empty() {
        reasons.push(reason);
    }
    let status = if !qualified && nominal != "UNKNOWN" {
        reasons.push("驱动或路径证据不足，接收端筛查仅供参考");
        "WARNING"
    } else {
        nominal
    };
    report["nominal_status"] = json!(nominal);
    report["qualified"] = json!(qualified && nominal != "UNKNOWN");
    report["status"] = json!(status);
    report["reasons"] = json!(reasons);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock() -> Value {
        json!({"to_pad":"receive","receiver_model":{
            "role":"clock","device":"test input","source_ref":"fixture 1","conditions":"3 V",
            "to_pad":"receive","vil_v":0.8,"vih_v":2.0
        }})
    }

    fn data(sample: f64, setup: f64, hold: f64) -> Value {
        let mut p = clock();
        let input = &mut p["receiver_model"];
        input["role"] = json!("data");
        input["sample_ns"] = json!(sample);
        input["setup_ns"] = json!(setup);
        input["hold_ns"] = json!(hold);
        p
    }

    fn wave(output: [f64; 6]) -> Value {
        // Launch at 1.5 ns, halfway between actual time samples.
        json!({"time_ns":[0,1,2,3,4,5],"input_v":[0,0,3,3,3,3],"voltage_v":output,
            "driver":{"step_v":3.0}})
    }

    #[test]
    fn clock_distinguishes_a_full_recrossing_from_threshold_noise() {
        let p = clock();
        let clean = wave([0., 0.7, 1.2, 2., 4., 3.]);
        let result = assess(&p, &clean, true).unwrap();
        assert_eq!(result["status"], "PASS");
        assert_eq!(result["rising_edges"], 1);
        let noisy = wave([0., 1.2, 2.2, 1.9, 2.2, 3.]);
        let result = assess(&p, &noisy, true).unwrap();
        assert_eq!(result["status"], "WARNING");
        assert_eq!(result["rising_edges"], 1);
        assert_eq!(result["falling_edges"], 0);
        let extra = wave([0., 1., 2., 0.8, 2., 3.]);
        let result = assess(&p, &extra, true).unwrap();
        assert_eq!(result["rising_edges"], 2);
        assert_eq!(result["falling_edges"], 1);
        assert_eq!(result["status"], "ERROR");
        let estimated = assess(&p, &extra, false).unwrap();
        assert_eq!(estimated["nominal_status"], "ERROR");
        assert_eq!(estimated["status"], "WARNING");
        assert_eq!(assess(&p, &wave([0.; 6]), true).unwrap()["status"], "ERROR");
        assert_eq!(
            assess(&p, &wave([0., 0., 1., 1.5, 1.7, 1.9]), true).unwrap()["status"],
            "WARNING"
        );
    }

    #[test]
    fn sample_window_includes_interpolated_edges_and_interior_dips() {
        let v = wave([0., 0., 0., 3., 3., 0.]);
        let ok = assess(&data(2., 0.75, 0.75), &v, true).unwrap();
        assert_eq!(ok["launch_ns"], 1.5);
        assert_eq!(ok["window_min_v"], 2.25);
        assert_eq!(ok["status"], "PASS");
        for p in [data(2., 1., 0.), data(2., 0., 1.)] {
            let r = assess(&p, &v, true).unwrap();
            assert_eq!(r["status"], "WARNING");
            assert_eq!(r["window_min_v"], 1.5);
        }
        assert_eq!(
            assess(&data(0.5, 0., 0.), &v, true).unwrap()["status"],
            "ERROR"
        );
        let dip = wave([0., 0., 3., 0.7, 3., 3.]);
        let p = data(2., 1.5, 0.5);
        let r = assess(&p, &dip, true).unwrap();
        assert_eq!(r["status"], "ERROR");
        assert_eq!(r["window_min_v"], 0.7);
        assert_eq!(assess(&p, &dip, false).unwrap()["status"], "WARNING");
        // A dip outside the declared window does not fail the data check.
        assert_eq!(
            assess(&data(3., 0.5, 0.5), &dip, true).unwrap()["status"],
            "PASS"
        );
    }

    #[test]
    fn never_extrapolate_missing_coverage_or_fabricate_a_launch() {
        let v = wave([0., 0., 1., 2., 3., 3.]);
        for p in [data(0., 1.6, 0.), data(3.5, 0., 0.1)] {
            assert_eq!(assess(&p, &v, false).unwrap()["status"], "UNKNOWN");
        }
        for (k, values) in [
            ("voltage_v", json!([0.])),
            ("time_ns", json!([0, 1, 2, 2, 4, 5])),
            ("input_v", json!([0, 0, 0, 0, 0, 0])),
            ("input_v", json!([0, 0, 3, 0, 3, 3])),
        ] {
            let mut truncated = v.clone();
            truncated[k] = values;
            assert_eq!(
                assess(&clock(), &truncated, true).unwrap()["status"],
                "UNKNOWN"
            );
        }
    }

    #[test]
    fn require_explicit_pad_bound_thresholds_and_complete_timing_inputs() {
        assert_eq!(
            assess(&json!({}), &Value::Null, false).unwrap(),
            Value::Null
        );
        for (key, value) in [
            ("role", json!("signal")),
            ("role", json!("data")),
            ("setup_ns", Value::Null),
            ("to_pad", json!("other")),
            ("vil_v", json!(2.)),
            ("source_ref", json!("待定")),
            ("trusted", json!(true)),
        ] {
            let mut p = clock();
            p["receiver_model"][key] = value;
            assert!(validate(&p).is_err());
        }
        assert!(validate(&data(1., -0.1, 0.)).is_err());
        let mut p = clock();
        p["negative_net"] = json!("return");
        assert!(validate(&p).is_err());
    }
}
