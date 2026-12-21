//! Local, lumped small-signal supply impedance and current-step screening.
//! Source impedance and capacitor ESR/ESL are assumptions, not part identification.
//! See Analog Devices AN-136, PCB layout & capacitor mounting inductance.
use super::{Result, Value, json, rows, si, simulation::number, text, xy};
use std::{collections::BTreeMap, f64::consts::TAU};
pub(super) fn farads(value: &str) -> Option<f64> {
    let normalized = value.trim().to_lowercase().replace(['µ', 'μ'], "u");
    let mut words = normalized.split_whitespace();
    let first = words.next()?;
    let unit = words
        .next()
        .filter(|v| matches!(*v, "pf" | "nf" | "uf" | "mf" | "f"))
        .unwrap_or_default();
    let raw = format!("{first}{unit}");
    let token = raw.strip_suffix('f').unwrap_or(&raw);
    let pick = |x: f64| (1e-15..=1.).contains(&x).then_some(x);
    for (suffix, factor) in [('p', 1e-12), ('n', 1e-9), ('u', 1e-6), ('m', 1e-3)] {
        if let Some((whole, rest)) = token.split_once(suffix) {
            if !rest.bytes().all(|b| b.is_ascii_digit()) || whole.is_empty() {
                return None;
            }
            let value = if rest.is_empty() {
                whole.parse::<f64>().ok()?
            } else {
                format!("{whole}.{rest}").parse::<f64>().ok()?
            };
            return pick(value * factor);
        }
    }
    pick(raw.strip_suffix('f')?.parse::<f64>().ok()?)
}
#[derive(Clone, Copy)]
struct Branch {
    r: f64,
    l: f64,
    c: f64,
}
fn impedance(branches: &[Branch], f: f64) -> f64 {
    let mut conductance = 0.;
    let mut susceptance = 0.;
    for part in branches {
        let w = TAU * f;
        let x = w * part.l - if part.c > 0. { 1. / (w * part.c) } else { 0. };
        let scale = 1. / (part.r * part.r + x * x);
        conductance += part.r * scale;
        susceptance -= x * scale;
    }
    1. / conductance.hypot(susceptance)
}
// Backward Euler companion circuits for parallel series RLC branches.
// Solve the common node voltage by KCL before updating branch states.
fn response(branches: &[Branch], amp: f64, rise: f64, window: f64) -> Value {
    // Land exactly at the end of the ramp so the inductive peak is
    // sampled before di/dt falls to zero. At most 4096 steps per interval.
    let ramp = (rise / window * 4096.).ceil().clamp(1., 4096.) as usize;
    let tail = if rise < window {
        4096usize.saturating_sub(ramp).max(1)
    } else {
        0
    };
    let dt = rise / ramp as f64;
    let mut i = vec![0.; branches.len()];
    let mut v = i.clone();
    let mut peak: f64 = 0.;
    let mut times = vec![0.];
    let mut droop = vec![0.];
    for (begin, dt, count, ramping) in [
        (0., dt, ramp, true),
        (rise, (window - rise) / tail.max(1) as f64, tail, false),
    ] {
        if count == 0 {
            continue;
        }
        let admittance: Vec<f64> = branches
            .iter()
            .map(|p| 1. / (p.r + p.l / dt + if p.c > 0. { dt / p.c } else { 0. }))
            .collect();
        let total: f64 = admittance.iter().sum();
        for n in 1..=count {
            let t = begin + n as f64 * dt;
            let mut target = if ramping {
                amp * n as f64 / count as f64
            } else {
                amp
            };
            for (k, p) in branches.iter().enumerate() {
                target -= admittance[k] * (i[k] * p.l / dt - v[k]);
            }
            let u = target / total;
            peak = peak.max(u);
            for (k, p) in branches.iter().enumerate() {
                i[k] = admittance[k] * (u + i[k] * p.l / dt - v[k]);
                if p.c > 0. {
                    v[k] += dt * i[k] / p.c;
                }
            }
            if n <= 96 || n % 16 == 0 || n == count {
                times.push(t * 1e6);
                droop.push(u * 1e3);
            }
        }
    }
    json!({"tail_step_ns":(window-rise)*1e9/tail.max(1) as f64,"time_us":times,"droop_mv":droop,"peak_mv":peak*1e3,"step_a":amp,"rise_ns":rise*1e9,"step_ns":dt*1e9})
}

fn check_distances(
    data: &Value,
    net: &str,
    lands: &[&Value],
    distance_limit: f64,
    dedicated: bool,
) -> Result<Vec<Value>> {
    let mut bypass = vec![];
    for pin in data["nets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["name"] == net)
        .flat_map(|o| o["pins"].as_array().into_iter().flatten())
        .filter(|o| {
            o["name"].as_str().is_some_and(|k| {
                if dedicated {
                    k.starts_with("VCAP")
                } else {
                    k.starts_with("VDD") || matches!(k, "VIN" | "VBAT" | "VCC" | "AVCC")
                }
            })
        })
    {
        let key = format!(
            "{}-{}",
            pin["reference"].as_str().unwrap_or_default(),
            pin["pin"].as_str().unwrap_or_default()
        );
        let Some(pad) =
            rows(data).find(|o| o["type"] == "pad" && o["name"] == key && o["net"] == net)
        else {
            continue;
        };
        let [x, y] = xy(pad);
        let dist = |o: &Value| {
            let [a, b] = xy(o);
            (a.abs_diff(x) as f64).hypot(b.abs_diff(y) as f64) / 1e6
        };
        let nearest = lands.iter().min_by(|a, b| dist(a).total_cmp(&dist(b)));
        let length = nearest
            .and_then(|o| si::path(data, net, &key, o["name"].as_str()?).ok())
            .map(|path| {
                path.iter()
                    .map(|s| (s[0] - s[3]).hypot(s[1] - s[4]).hypot(s[2] - s[5]))
                    .sum::<f64>()
            });
        bypass.push(json!({"net":net,"pad":key,"object_id":pad["id"],"location_nm":xy(pad),"pin":pin["name"],"capacitor_pad":nearest.map(|o|&o["name"]),"distance_mm":nearest.map(|o|dist(o)),"route_mm":length,"review":length.is_none_or(|d|d>distance_limit)}));
        if bypass.len() >= 256 {
            return Err("去耦路径超过 256 路，请拆分工况".into());
        }
    }
    Ok(bypass)
}

// An explicitly assigned capacitor takes precedence over the nearest part.
// Keep the feed-only screen for all other pins. The lumped RLC model stays
// separate from these geometric loop measurements.
fn assigned_paths(data: &Value, net: &str, limit: f64, paths: &mut Vec<Value>) {
    let mut declared = super::bypass::audit(data, &mut vec![]);
    declared.retain(|entry| entry["net"] == net);
    paths.retain(|row| !declared.iter().any(|entry| entry["pad"] == row["pad"]));
    for mut entry in declared {
        let route = entry["feed_nm"].as_f64().map(|length| length / 1e6);
        entry["route_mm"] = json!(route);
        entry["review"] = json!(entry["status"] != "pass" || route.is_none_or(|v| v > limit));
        entry["assigned"] = json!(true);
        if let Some(pad) = rows(data).find(|o| o["id"] == entry["object_id"]) {
            entry["location_nm"] = json!(xy(pad));
        }
        paths.push(entry);
    }
}

fn dedicated_paths(
    data: &Value,
    ground: &str,
    by_parent: &BTreeMap<&str, Vec<&Value>>,
    distance_limit: f64,
) -> Result<Vec<Value>> {
    // Separate on-chip regulator capacitor nets have no known regulator
    // transfer characteristics. Only audit mounting paths on these nets.
    let mut dedicated = vec![];
    for nc in data["nets"].as_array().into_iter().flatten().filter(|n| {
        n["pins"].as_array().is_some_and(|pins| {
            pins.iter()
                .any(|pin| pin["name"].as_str().is_some_and(|s| s.starts_with("VCAP")))
        })
    }) {
        if dedicated.len() >= 256 {
            return Err("专用稳压电容过多，请拆分工况".into());
        }
        let Some(name) = nc["name"].as_str() else {
            continue;
        };
        let mut candidates = vec![];
        for part in rows(data).filter(|o| {
            o["type"] == "footprint" && o["name"].as_str().is_some_and(|s| s.starts_with('C'))
        }) {
            let Some(pads) = by_parent.get(part["id"].as_str().unwrap_or_default()) else {
                continue;
            };
            if pads.len() == 2
                && pads.iter().any(|o| o["net"] == ground)
                && let Some(&active) = pads.iter().find(|o| o["net"] == name)
            {
                candidates.push(active);
            }
        }
        dedicated.extend(check_distances(
            data,
            name,
            &candidates,
            distance_limit,
            true,
        )?);
    }
    Ok(dedicated)
}

pub(super) fn solve(data: &Value, p: &Value) -> Result<Value> {
    let net = text(p, "net")?;
    if net.is_empty() || !rows(data).any(|o| o["type"] == "pad" && o["net"] == net) {
        return Err("找不到目标供电网络的焊盘".into());
    }
    let ground = p["ground_net"].as_str().unwrap_or("GND");
    if net == ground {
        return Err("目标供电网络和地网络必须不同".into());
    }
    let config = &p["pdn"];
    if !config.is_null() && !config.is_object() {
        return Err("pdn 应为参数对象".into());
    }
    let param = |k, d, lo, hi| number(config, k, d, lo, hi);
    let r = param("source_mohm", 35., 0.001, 1e5)? * 1e-3;
    let l = param("source_nh", 3., 0.001, 1e6)? * 1e-9;
    let amp = param("step_a", 0.1, 0.000_001, 1e4)?;
    let rise = param("rise_ns", 10., 0.1, 1e6)? * 1e-9;
    let window = param("window_us", 2., 0.001, 1e5)? * 1e-6;
    if rise < window / 4096. || rise > window {
        return Err("PDN 阶跃时间须位于步长与总时长之间".into());
    }
    let target = param("ripple_mv", 30., 0.00001, 1e6)?;
    let distance_limit = param("max_bypass_mm", 3., 0.01, 1e4)?;
    let esr = param("esr_mohm", 20., 0.001, 1e5)?;
    let esl = param("esl_nh", 0.8, 0.0001, 1e5)?;
    let mut branches = vec![Branch { r, l, c: 0. }];
    let mut caps = vec![];
    let mut skipped = vec![];
    let mut lands = vec![];
    let mut by_parent = BTreeMap::new();
    for pad in rows(data).filter(|o| o["type"] == "pad") {
        if let Some(id) = pad["parent"].as_str() {
            by_parent.entry(id).or_insert_with(Vec::new).push(pad);
        }
    }
    for part in rows(data).filter(|o| o["type"] == "footprint") {
        let name = part["name"].as_str().unwrap_or_default();
        let Some(pads) = by_parent.get(part["id"].as_str().unwrap_or_default()) else {
            continue;
        };
        let Some(&active) = pads.iter().find(|o| o["net"] == net) else {
            continue;
        };
        if pads.len() != 2 || !pads.iter().any(|o| o["net"] == ground) {
            continue;
        }
        let custom = &config["capacitors"][name];
        if !name.starts_with('C') && custom.is_null() {
            continue;
        }
        let c = if custom.get("farads").is_some() {
            number(custom, "farads", 0., 1e-15, 1.)?
        } else if let Some(c) = part["value"].as_str().and_then(farads) {
            c
        } else {
            skipped.push(name);
            continue;
        };
        if caps.len() >= 1024 {
            return Err("集中模型最多支持 1024 个电容".into());
        }
        let er = number(custom, "esr_mohm", esr, 0.001, 1e5)?;
        let el = number(custom, "esl_nh", esl, 0.0001, 1e5)?;
        branches.push(Branch {
            r: er * 1e-3,
            l: el * 1e-9,
            c,
        });
        caps.push(
            json!({"reference":name,"farads":c,"esr_mohm":er,"esl_nh":el,"pad":active["name"]}),
        );
        lands.push(active);
    }
    let mut bypass = check_distances(data, net, &lands, distance_limit, false)?;
    assigned_paths(data, net, distance_limit, &mut bypass);
    let dedicated = dedicated_paths(data, ground, &by_parent, distance_limit)?;
    let hz: Vec<_> = (0..=200)
        .map(|i| 10f64.powf(3. + f64::from(i) / 40.))
        .collect();
    let z: Vec<_> = hz.iter().map(|f| impedance(&branches, *f) * 1e3).collect();
    let peak = z
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap()
        .0;
    let step = response(&branches, amp, rise, window);
    let pass = z[peak] * amp <= target && step["peak_mv"].as_f64().is_some_and(|x| x <= target);
    Ok(
        json!({"net":net,"backend":"cpu","model":"lumped_parallel_rlc","source_mohm":r*1e3,"source_nh":l*1e9,
       "capacitors":caps,"skipped":skipped,"bypass":bypass,"dedicated_bypass":dedicated,"max_bypass_mm":distance_limit,"frequency_hz":hz,"z_mohm":z,
       "peak_mohm":z[peak],"peak_hz":hz[peak],"target_mohm":target/amp,"ripple_mv":target,"step":step,
       "complete":!caps.is_empty()&&skipped.is_empty()&&bypass.iter().all(|b|b["review"]==false),"passed":pass,"assumptions":"同一电源节点上并联供电 RL 与各串联 RLC 支路，按标称电容和指定寄生参数估算。未提取布线寄生、直流偏压、稳压器控制环或封装。已指定去耦时检查供电与回流铜路，其他电源脚按最近电容的供电侧路径检查。"}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn analytic_series_and_capacitor() {
        let src = Branch {
            r: 0.1,
            l: 1e-9,
            c: 0.,
        };
        assert!((impedance(&[src], 1e6) - 0.1f64.hypot(TAU * 1e-3)).abs() < 1e-10);
        let cap = Branch {
            r: 0.01,
            l: 1e-9,
            c: 1e-6,
        };
        assert!((impedance(&[cap], 1. / (TAU * (cap.c * cap.l).sqrt())) - 0.01).abs() < 1e-10);
        assert_eq!(farads("100nF"), Some(100. * 1e-9));
        assert_eq!(farads("5.1k"), None);
        let out = response(&[src], 0.25, 1e-7, 1e-6);
        assert!((out["peak_mv"].as_f64().unwrap() - 27.5).abs() < 1e-8);
    }
}

#[test]
fn capacitance_supports_schematic_units() {
    for (value, expected) in [
        ("100n", 1e-7),
        ("4u7 10V", 4.7e-6),
        ("22u", 22e-6),
        ("470p C0G", 470e-12),
        ("0.1 µF", 1e-7),
    ] {
        assert!((farads(value).unwrap() - expected).abs() < 1e-15);
    }
    for value in ["4R7", "0uF", "-1u", "10", "100nonsense"] {
        assert!(farads(value).is_none());
    }
}
