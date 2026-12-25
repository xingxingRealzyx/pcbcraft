//! Whole-board evidence for routing tasks. Weights cannot cancel regressions
//! on an individual differential net. All lengths are copper geometry in nm,
//! including the reference-plane projection, not measured delays or impedance.
use super::Policy;
use crate::design::{Document, connectivity, engineering, geometry, stackup};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const PAIR_TOLERANCE_NM: i64 = 2_000;
const SIGNIFICANT_NM: i64 = 20_000;
const METRICS: [&str; 7] = [
    "unreferenced_nm",
    "uncoupled_nm",
    "length_delta_nm",
    "via_count",
    "track_length_nm",
    "bend_count",
    "detour_nm",
];

fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

// The task may add pair checks but may never remove or relax a board rule.
pub(super) fn review_rules(data: &Value, extra: &Value) -> Result<Value, String> {
    let layers = stackup::names(data);
    engineering::validate_rules(&json!({"differential_pairs":extra}), &layers)?;
    let mut rules = data["rules"].clone();
    let mut pairs: Vec<_> = rows(&rules["differential_pairs"]).cloned().collect();
    for requested in rows(extra) {
        let Some(pair) = pairs.iter_mut().find(|p| p["name"] == requested["name"]) else {
            pairs.push(requested.clone());
            continue;
        };
        for key in ["positive", "negative", "reference_net"] {
            if let Some(v) = requested.get(key) {
                if pair.get(key).is_some_and(|old| old != v) {
                    return Err(format!(
                        "工作流与原板的差分对 {} 的 {key} 冲突",
                        pair["name"]
                    ));
                }
                pair[key] = v.clone();
            }
        }
        // An existing max_gap without max_uncoupled already means zero
        // permitted breakout. Supplemental checks cannot relax that default.
        let monitors_gap = pair["max_gap"].is_i64();
        for key in ["min_gap", "max_gap", "max_uncoupled", "max_skew"] {
            if let Some(limit) = requested[key].as_i64() {
                let current =
                    pair[key]
                        .as_i64()
                        .unwrap_or(if key == "max_uncoupled" && monitors_gap {
                            0
                        } else {
                            limit
                        });
                pair[key] = json!(if key == "min_gap" {
                    current.max(limit)
                } else {
                    current.min(limit)
                });
            }
        }
    }
    rules["differential_pairs"] = json!(pairs);
    engineering::validate_rules(&rules, &layers)?;
    Ok(rules)
}

type Point = [i64; 2];
type Junctions<'a> = BTreeMap<(&'a str, &'a str, Point), Vec<Point>>;

fn junctions<'a>(o: &'a Value, net: &'a str, links: &mut Junctions<'a>) {
    let face = geometry::layer_name(o["layer"].as_str().unwrap_or("Top Layer"));
    let mut edge = |a: Point, b: Point| {
        if a != b {
            links.entry((net, face, a)).or_default().push(b);
            links.entry((net, face, b)).or_default().push(a);
        }
    };
    if let Some(points) = o["pts"].as_array().filter(|p| p.len() > 1) {
        for ab in points.windows(2) {
            let p = |v: &Value| {
                [
                    v[0].as_i64().unwrap_or_default(),
                    v[1].as_i64().unwrap_or_default(),
                ]
            };
            edge(p(&ab[0]), p(&ab[1]));
        }
    } else {
        let p = |x: &str, y: &str| {
            [
                o[x].as_i64().unwrap_or_default(),
                o[y].as_i64().unwrap_or_default(),
            ]
        };
        edge(p("x", "y"), p("x2", "y2"));
    }
}

// Detour is an estimate for two-terminal nets only. A multi-drop tree has no
// meaningful single pad-to-pad baseline. Do not count collinear subdivisions
// or three-way junctions as bends.
fn geometry_metrics(data: &Value, hotspots: &mut Vec<Value>) -> Value {
    let lengths = engineering::track_lengths(data);
    let mut links = Junctions::new();
    let mut pads = BTreeMap::<&str, Vec<&Value>>::new();
    let mut vias = 0;
    for o in rows(&data["objects"]) {
        let net = o["net"].as_str().unwrap_or_default();
        match o["type"].as_str() {
            Some("via") => vias += 1,
            Some("pad") if !net.is_empty() => pads.entry(net).or_default().push(o),
            Some("track") if !net.is_empty() => junctions(o, net, &mut links),
            _ => (),
        }
    }
    let bends = links
        .iter()
        .filter(|((_, _, p), other)| {
            let [a, b] = other.as_slice() else {
                return false;
            };
            let diff = |a: Point, i: usize| i128::from(a[i]) - i128::from(p[i]);
            diff(*a, 0).checked_mul(diff(*b, 1)) != diff(*a, 1).checked_mul(diff(*b, 0))
        })
        .count();
    let mut detour = 0.;
    for (net, terminals) in pads {
        let [a, b] = terminals.as_slice() else {
            continue;
        };
        let distance = |key: &str| a[key].as_f64().unwrap_or(0.) - b[key].as_f64().unwrap_or(0.);
        let direct = distance("x").hypot(distance("y"));
        let routed = lengths.get(net).copied().unwrap_or(0.);
        let excess = (routed - direct).max(0.);
        detour += excess;
        if excess > 1_000_000. && routed > 1.5 * direct {
            hotspots.push(json!({"code":"ROUTE_DETOUR","action":"reroute",
              "nets":[net],"object_ids":[a["id"],b["id"]],"detour_nm":excess.round() as i64}));
        }
    }
    json!({"via_count":vias,"bend_count":bends,"detour_nm":detour.round() as i64,
        "track_length_nm":lengths.values().sum::<f64>().round() as i64})
}

fn crossing(issue: &Value) -> bool {
    matches!(
        issue["code"].as_str(),
        Some("PAIR_CHANNEL_CROSSING" | "PAIR_COMPONENT_CROSSING")
    )
}

pub(super) fn intruders(report: &Value) -> BTreeSet<&str> {
    rows(&report["diagnostics"])
        .filter(|d| crossing(d))
        .filter_map(|d| d["net"].as_str())
        .collect()
}

// Splitting a trace into shorter objects must not change the score. Distinguish
// different components and layers even if the same pair and net are involved.
fn crossings(report: &Value) -> BTreeSet<(&str, &str, &str, &str, Vec<&str>)> {
    rows(&report["diagnostics"])
        .filter(|d| crossing(d))
        .filter_map(|d| {
            Some((
                d["code"].as_str()?,
                d["pair"].as_str()?,
                d["net"].as_str()?,
                d["layer"].as_str().unwrap_or_default(),
                rows(&d["protected_refs"])
                    .filter_map(Value::as_str)
                    .collect(),
            ))
        })
        .collect()
}

pub(super) fn new_crossings(base: &Value, next: &Value) -> Vec<String> {
    crossings(next)
        .difference(&crossings(base))
        .map(|(code, pair, net, layer, refs)| {
            format!("{pair}:{net}:{code}:{layer}:{}", refs.join(","))
        })
        .collect()
}

fn diagnostic_hotspots(data: &Value, report: &Value) -> Vec<Value> {
    let rules = &data["rules"]["differential_pairs"];
    let by_id: BTreeMap<_, _> = rows(&data["objects"])
        .filter_map(|o| Some((o["id"].as_str()?, o["net"].as_str()?)))
        .collect();
    let mut hotspots = Vec::new();
    for issue in rows(&report["diagnostics"]) {
        let code = issue["code"].as_str().unwrap_or_default();
        if crossing(issue) {
            hotspots.push(
                json!({"code":code, "action":"explore_placement_and_routing",
                "nets":[issue["net"]], "affected_nets":[issue["net"]], "pair":issue["pair"],
                "protected_refs":issue["protected_refs"], "object_ids":issue["object_ids"],
                "message":issue["message"],"locations_nm":issue["span_nm"]}),
            );
            continue;
        }
        let action = match code {
            "RETURN_PATH" => "review_reference_plane",
            "PAIR_SKEW" | "PAIR_UNCOUPLED" => "explore_placement_and_routing",
            "PAIR_TOPOLOGY" if issue["si_status"] == "required" => continue,
            "PAIR_TOPOLOGY" => "review_pair_geometry",
            "CONNECTIVITY_LIMIT" => "review_connectivity",
            "PAIR_INCOMPLETE" | "UNROUTED" => "restore_connectivity",
            _ if issue["severity"] == "error" || issue["severity"] == "warning" => "repair_drc",
            _ => continue,
        };
        // Many DRC issues, including UNROUTED, identify objects only.
        let affected: BTreeSet<_> = rows(&issue["object_ids"])
            .filter_map(|id| by_id.get(id.as_str()?).copied())
            .chain(issue["net"].as_str())
            .filter(|net| !net.is_empty())
            .collect();
        let nets = if let Some(pair) = rows(rules).find(|p| p["name"] == issue["pair"]) {
            json!([pair["positive"], pair["negative"]])
        } else {
            json!(affected)
        };
        hotspots.push(json!({"code":code,"action":action,"nets":nets,"affected_nets":affected,
            "message":issue["message"],"object_ids":issue["object_ids"],"locations_nm":issue.get("span_nm").unwrap_or(&issue["locations_nm"])}));
    }
    hotspots
}

/// The caller has already refilled the source. Additional review criteria
/// affect only the temporary DRC copy. DRC also runs `connectivity::inspect`.
pub(super) fn evaluate(
    doc: &Document,
    policy: &Policy,
    original: Option<&Value>,
) -> Result<Value, String> {
    let mut copy;
    let checked = if policy.differential_pairs.is_empty() {
        doc
    } else {
        let rules = review_rules(&doc.file.data, &json!(policy.differential_pairs))?;
        copy = doc.preview_copy();
        copy.file.data["rules"] = rules;
        &copy
    };
    let data = &checked.file.data;
    let rules = &data["rules"]["differential_pairs"];
    let mut contacts = connectivity::PourContacts::default();
    let pours = policy.copper_pour.as_ref().filter(|p| p.required);
    let mut report = engineering::drc_with_pours(checked, pours.map(|_| &mut contacts))?;
    let mut hotspots = diagnostic_hotspots(data, &report);
    let complete = !rows(&report["diagnostics"]).any(|i| i["code"] == "CONNECTIVITY_LIMIT");
    let mut metrics = geometry_metrics(data, &mut hotspots);
    metrics["channel_crossings"] = json!(crossings(&report).len());
    let pairs = report
        .get_mut("pair_analysis")
        .map_or_else(|| json!([]), Value::take);
    metrics["length_delta_nm"] = json!(
        rows(&pairs)
            .filter_map(|p| p["length_delta_nm"].as_i64())
            .sum::<i64>()
    );
    for field in ["uncoupled_nm", "unreferenced_nm"] {
        metrics[field] = json!(
            rows(&pairs)
                .flat_map(|p| rows(&p["nets"]))
                .filter_map(|n| n[field].as_i64())
                .sum::<i64>()
        );
    }
    // signal::inspect has no projected coverage for arcs or polylines. Do
    // not let replacing a pair by such objects look like a quality gain.
    let monitored: BTreeSet<_> = rows(rules)
        .flat_map(|p| [p["positive"].as_str(), p["negative"].as_str()])
        .flatten()
        .collect();
    let unsupported = rows(&data["objects"]).any(|o| {
        o["type"] == "track"
            && o["net"].as_str().is_some_and(|n| monitored.contains(n))
            && ["pts", "mid_x", "mid_y"]
                .iter()
                .any(|key| o.get(*key).is_some())
    });
    let pairs_complete = !unsupported && rows(&pairs).all(|pair| pair["complete"] == true);
    if unsupported {
        hotspots.push(json!({"code":"PAIR_GEOMETRY_UNSUPPORTED","action":"review_pair_geometry","nets":monitored}));
    }
    report["metrics"] = metrics;
    report["pair_analysis"] = pairs;
    report["pair_checks_complete"] = json!(pairs_complete);
    report["hotspots"] = json!(hotspots);
    report["fully_connected"] = json!(complete && report["unconnected_count"] == 0);
    if let Some(pours) = pours {
        report["copper_pour"] = pours.inspect(data, original, &contacts, &report, policy);
    }
    Ok(report)
}

pub(super) fn pair_metrics(report: &Value) -> BTreeMap<(&str, &str, &'static str), i64> {
    let mut result = BTreeMap::new();
    for pair in rows(&report["pair_analysis"]) {
        let name = pair["name"].as_str().unwrap_or_default();
        if let Some(delta) = pair["length_delta_nm"].as_i64() {
            result.insert((name, "", "length_delta_nm"), delta);
        }
        for net in rows(&pair["nets"]) {
            let leg = net["net"].as_str().unwrap_or_default();
            let mut read = |field, value: Option<i64>| {
                if let Some(n) = value {
                    result.insert((name, leg, field), n);
                }
            };
            for key in ["uncoupled_nm", "unreferenced_nm"] {
                read(key, net[key].as_i64());
            }
            let parts = &net["uncoupled_by_region_nm"];
            read("trunk_nm", parts["trunk"].as_i64());
            read(
                "exposed_uncoupled_nm",
                net["uncoupled_nm"]
                    .as_i64()
                    .zip(parts["pad"].as_i64())
                    .map(|(a, b)| a - b),
            );
            let ret = &net["return_topology"];
            for key in [
                "plane_gap_nm",
                "unknown_gap_nm",
                "unbridged_count",
                "unknown_count",
                "max_bridge_distance_nm",
            ] {
                read(key, ret[key].as_i64());
            }
            read(
                "incomplete_count",
                ret["complete"].as_bool().map(|v| i64::from(!v)),
            );
        }
    }
    result
}

fn pair_warnings(report: &Value) -> BTreeSet<(&str, &str, &str)> {
    rows(&report["diagnostics"])
        .filter(|warning| warning["severity"] == "warning" && !crossing(warning))
        .filter_map(|warning| {
            Some((
                warning["pair"].as_str()?,
                warning["net"].as_str().unwrap_or_default(),
                warning["code"].as_str()?,
            ))
        })
        .collect()
}

// Padding a trace inside a land changes reported centerline length and
// even skew. Such a trim alone is insufficient evidence for adoption.
pub(super) fn pad_trim_only(base: &Value, candidate: &Value) -> bool {
    let pads = |r: &Value| {
        rows(&r["pair_analysis"])
            .flat_map(|p| rows(&p["nets"]))
            .filter_map(|n| n["uncoupled_by_region_nm"]["pad"].as_i64())
            .sum::<i64>()
    };
    let saved = pads(base) - pads(candidate);
    let matches = |key: &str| {
        base["metrics"][key]
            .as_i64()
            .zip(candidate["metrics"][key].as_i64())
            .is_some_and(|(a, b)| (a - b - saved).abs() <= PAIR_TOLERANCE_NM)
    };
    saved > 0 && matches("track_length_nm") && matches("uncoupled_nm")
}

const TOPOLOGY: [&str; 7] = [
    "incomplete_count",
    "unknown_count",
    "unbridged_count",
    "unknown_gap_nm",
    "plane_gap_nm",
    "trunk_nm",
    "exposed_uncoupled_nm",
];

fn comparison_checks(base: &Value, candidate: &Value) -> (Vec<String>, Vec<String>) {
    let mut regressions = Vec::new();
    let mut improvements = Vec::new();
    for (key, reason) in [
        ("valid", "DRC"),
        ("fully_connected", "CONNECTIVITY"),
        ("pair_checks_complete", "PAIR_COVERAGE"),
    ] {
        if candidate[key] != true {
            regressions.push(reason.to_owned());
        } else if base[key] != true {
            improvements.push(reason.to_owned());
        }
    }
    // Measurement tolerance cannot authorize crossing a rule threshold,
    // even when a larger problem was fixed on the other leg.
    let old_warnings = pair_warnings(base);
    for (pair, net, code) in pair_warnings(candidate).difference(&old_warnings) {
        regressions.push(format!("{pair}:{net}:{code}"));
    }
    regressions.extend(new_crossings(base, candidate));
    (regressions, improvements)
}

/// Rank eligible designs lexicographically, comparing individual nets before
/// considering the whole-board totals. A limited geometric trade is allowed
/// for a significant improvement of at least one protected pair metric.
pub(super) fn compare(base: &Value, candidate: &Value, _policy: &Value) -> Value {
    let (mut regressions, mut improvements) = comparison_checks(base, candidate);
    let before_crossings = base["metrics"]["channel_crossings"].as_i64().unwrap_or(0);
    let after_crossings = candidate["metrics"]["channel_crossings"]
        .as_i64()
        .unwrap_or(0);
    let mut significant = after_crossings < before_crossings;
    if significant {
        improvements.push("channel_crossings".into());
    }
    let after = pair_metrics(candidate);
    let trim_only = pad_trim_only(base, candidate);
    let old = pair_metrics(base);
    for (&key, &before) in &old {
        let label = format!("{}:{}:{}", key.0, key.1, key.2);
        let Some(measured) = after.get(&key) else {
            regressions.push(format!("MISSING:{label}"));
            continue;
        };
        // Zero is also the sentinel when NO bridge could be identified.
        // Finding the first real bridge must not look worse than that zero.
        if key.2 == "max_bridge_distance_nm"
            && before == 0
            && ["unbridged_count", "unknown_count"].iter().any(|&field| {
                let k = (key.0, key.1, field);
                old.get(&k).zip(after.get(&k)).is_some_and(|(a, b)| a > b)
            })
        {
            continue;
        }
        let change = measured - before;
        // A lost return bridge or incomplete evidence has no length tolerance.
        let count = key.2.ends_with("_count");
        let tolerance = if count { 0 } else { PAIR_TOLERANCE_NM };
        if change > tolerance {
            regressions.push(label);
        } else if change < -tolerance
            && !(trim_only && matches!(key.2, "uncoupled_nm" | "length_delta_nm"))
        {
            improvements.push(label);
            significant |= count || change <= -SIGNIFICANT_NM;
        }
    }
    let mut delta = json!({"channel_crossings":after_crossings-before_crossings});
    let mut rank: Vec<i64> = TOPOLOGY
        .iter()
        .map(|&metric| {
            after
                .iter()
                .filter(|(key, _)| key.2 == metric)
                .map(|(_, v)| *v)
                .sum()
        })
        .collect();
    rank.push(after_crossings);
    let mut tradeoffs = Vec::new();
    for key in METRICS {
        let (Some(old), Some(new)) = (
            base["metrics"][key].as_i64(),
            candidate["metrics"][key].as_i64(),
        ) else {
            regressions.push(format!("MISSING:{key}"));
            continue;
        };
        rank.push(new);
        let diff = new - old;
        delta[key] = json!(diff);
        if matches!(key, "unreferenced_nm" | "uncoupled_nm" | "length_delta_nm") {
            continue; // already guarded per pair and per net
        }
        // Finishing a previously open board necessarily adds copper and can
        // require layer changes. Still compare all pair metrics above, keep
        // via and length rules in DRC, and rank the completed boards together.
        let budget = match key {
            _ if base["fully_connected"] == false
                && base["unconnected_count"].as_u64().is_some_and(|n| n > 0) =>
            {
                i64::MAX
            }
            "track_length_nm" if significant => old / 100,
            "bend_count" if significant => 4,
            // Pad-to-pad detour may increase when components move closer.
            // In this mode it remains visible but the actual length is capped.
            "detour_nm" if significant => i64::MAX,
            _ => 0,
        };
        if diff > budget {
            regressions.push(key.to_owned());
        } else if diff > 0 {
            tradeoffs.push(key);
        } else if diff < 0 && !(trim_only && key != "via_count") {
            improvements.push(key.to_owned());
        }
    }
    let eligible = regressions.is_empty();
    json!({"eligible":eligible,"improved":eligible && !improvements.is_empty(),
        "regressions":regressions,"improvements":improvements,"tradeoffs":tradeoffs,
        "rank":rank,"delta":delta})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_board_review_finds_reference_gap_without_changing_document() {
        let mut session = crate::design::DesignSession::default();
        session
            .request("document.new", json!({"kind":"pcb"}))
            .unwrap();
        session
            .request("board.outline", json!({"w":20_000_000,"h":20_000_000}))
            .unwrap();
        let line = |id: &str, net: &str, a: Point, b: Point| {
            json!({
                "type":"track","id":id,"net":net,"layer":"F.Cu","width":200_000,
                "x":a[0],"y":a[1],"x2":b[0],"y2":b[1]
            })
        };
        session
            .request(
                "object.add_many",
                json!({"objects":[
                    line("p1","P",[0,0],[1_000_000,0]),
                    line("p2","P",[2_000_000,0],[1_000_000,0]),
                    line("p3","P",[2_000_000,0],[3_000_000,1_000_000]),
                    line("n","N",[0,-400_000],[2_000_000,-400_000])
                ]}),
            )
            .unwrap();
        let doc = &session.docs[0];
        let before = doc.snapshot();
        let checked = evaluate(
            doc,
            &Policy {
                differential_pairs: vec![json!({
                    "name":"bus","positive":"P","negative":"N",
                    "min_gap":150_000,"max_gap":250_000,"reference_net":"GND"
                })],
                ..Policy::default()
            },
            None,
        )
        .unwrap();
        assert_eq!(before, doc.snapshot());
        assert_eq!(checked["valid"], true, "{checked}");
        assert_eq!(checked["fully_connected"], true);
        assert_eq!(checked["metrics"]["bend_count"], 1);
        assert_eq!(checked["metrics"]["track_length_nm"], 5_414_214);
        assert_eq!(checked["metrics"]["uncoupled_nm"], 1_414_214);
        assert_eq!(checked["metrics"]["unreferenced_nm"], 5_414_214);
        let hotspot = rows(&checked["hotspots"])
            .find(|h| h["code"] == "PAIR_UNCOUPLED")
            .unwrap();
        assert_eq!(hotspot["nets"], json!(["P", "N"]));
        assert_eq!(hotspot["affected_nets"], json!(["P"]));
        assert_eq!(hotspot["object_ids"], json!(["p3"]));
        assert!(rows(&checked["hotspots"]).any(|h| h["code"] == "RETURN_PATH"));
    }

    #[test]
    fn unrouted_hotspot_resolves_net_from_object_ids() {
        let data = json!({"objects":[{"id":"p","net":"USB_D+"},{"id":"a","net":"USB_D+"}]});
        let report = json!({"diagnostics":[{"code":"UNROUTED","object_ids":["p","a"]}]});
        assert_eq!(
            diagnostic_hotspots(&data, &report)[0]["nets"],
            json!(["USB_D+"])
        );
    }

    fn review() -> Value {
        json!({"valid":true,"fully_connected":true,"pair_checks_complete":true,
            "metrics":{"via_count":1,"track_length_nm":10_000_000,"bend_count":3,
                "detour_nm":500_000,"uncoupled_nm":600_000,"unreferenced_nm":500_000,
                "length_delta_nm":10_000},
            "pair_analysis":[{"name":"bus","length_delta_nm":10_000,"complete":true,
                "nets":[{"net":"P","uncoupled_nm":300_000,"unreferenced_nm":500_000},
                    {"net":"N","uncoupled_nm":300_000,"unreferenced_nm":0}]}]})
    }

    #[test]
    fn guard_return_and_real_fanout_even_when_totals_improve() {
        let mut base = review();
        let leg = &mut base["pair_analysis"][0]["nets"][0];
        leg["uncoupled_by_region_nm"] =
            json!({"pad":100_000,"breakout":200_000,"branch":0,"trunk":0});
        leg["return_topology"] = json!({"unbridged_count":0,"plane_gap_nm":0,"complete":true,
            "max_bridge_distance_nm":1_000_000});
        let mut trimmed = base.clone();
        trimmed["metrics"]["track_length_nm"] = json!(9_950_000);
        trimmed["metrics"]["uncoupled_nm"] = json!(550_000);
        trimmed["pair_analysis"][0]["nets"][0]["uncoupled_nm"] = json!(250_000);
        trimmed["pair_analysis"][0]["nets"][0]["uncoupled_by_region_nm"]["pad"] = json!(50_000);
        assert_eq!(compare(&base, &trimmed, &Value::Null)["improved"], false);
        for (group, key, v) in [
            ("uncoupled_by_region_nm", "trunk", json!(20_000)),
            ("uncoupled_by_region_nm", "pad", json!(0)),
            ("return_topology", "plane_gap_nm", json!(20_000)),
            ("return_topology", "unbridged_count", json!(1)),
            (
                "return_topology",
                "max_bridge_distance_nm",
                json!(1_005_000),
            ),
            ("return_topology", "complete", json!(false)),
        ] {
            let mut worse = trimmed.clone();
            worse["pair_analysis"][0]["nets"][0][group][key] = v;
            assert_eq!(
                compare(&base, &worse, &Value::Null)["eligible"],
                false,
                "{group}/{key}"
            );
        }
    }

    #[test]
    fn first_verified_bridge_is_better_than_a_missing_distance() {
        let mut base = review();
        base["pair_analysis"][0]["nets"][0]["return_topology"] =
            json!({"unbridged_count":1,"max_bridge_distance_nm":0});
        let mut next = base.clone();
        next["pair_analysis"][0]["nets"][0]["return_topology"] =
            json!({"unbridged_count":0,"max_bridge_distance_nm":1_500_000});
        assert_eq!(compare(&base, &next, &Value::Null)["improved"], true);
        assert_eq!(compare(&next, &base, &Value::Null)["eligible"], false);
    }

    #[test]
    fn cleaner_total_cannot_hide_worse_reference_or_coupling_on_one_net() {
        let base = review();
        let mut next = base.clone();
        next["metrics"]["uncoupled_nm"] = json!(420_000);
        next["pair_analysis"][0]["nets"][0]["uncoupled_nm"] = json!(100_000);
        next["pair_analysis"][0]["nets"][1]["uncoupled_nm"] = json!(320_000);
        let diff = compare(&base, &next, &Value::Null);
        assert_eq!(diff["eligible"], false);
        assert_eq!(diff["regressions"], json!(["bus:N:uncoupled_nm"]));
        next["pair_analysis"][0]["nets"][1]["uncoupled_nm"] = json!(300_000);
        next["pair_analysis"][0]["nets"][1]["unreferenced_nm"] = json!(2_001);
        assert_eq!(compare(&base, &next, &Value::Null)["eligible"], false);
    }

    #[test]
    fn small_delta_must_not_cross_a_pair_limit() {
        let base = review();
        let mut next = base.clone();
        next["metrics"]["track_length_nm"] = json!(9_000_000);
        next["pair_analysis"][0]["nets"][1]["unreferenced_nm"] = json!(1);
        next["diagnostics"] =
            json!([{"severity":"warning","pair":"bus","net":"N","code":"RETURN_PATH"}]);
        assert_eq!(
            compare(&base, &next, &Value::Null)["regressions"],
            json!(["bus:N:RETURN_PATH"])
        );
    }

    #[test]
    fn geometric_trade_requires_pair_gain_and_respects_limits() {
        let base = review();
        let mut next = base.clone();
        assert_eq!(compare(&base, &next, &Value::Null)["improved"], false);
        next["metrics"]["track_length_nm"] = json!(10_100_000);
        next["metrics"]["bend_count"] = json!(7);
        assert_eq!(compare(&base, &next, &Value::Null)["eligible"], false);
        next["pair_analysis"][0]["nets"][0]["unreferenced_nm"] = json!(390_000);
        next["metrics"]["unreferenced_nm"] = json!(390_000);
        assert_eq!(compare(&base, &next, &Value::Null)["improved"], true);
        for (key, value) in [
            ("via_count", 2),
            ("bend_count", 8),
            ("track_length_nm", 10_100_001),
        ] {
            let mut excessive = next.clone();
            excessive["metrics"][key] = json!(value);
            assert_eq!(compare(&base, &excessive, &Value::Null)["eligible"], false);
        }
        for k in ["fully_connected", "valid", "pair_checks_complete"] {
            let mut failing = next.clone();
            failing[k] = json!(false);
            assert_eq!(compare(&base, &failing, &Value::Null)["eligible"], false);
        }
    }

    #[test]
    fn supplemental_pair_rules_cannot_downgrade_board_settings() {
        let pair = json!({"name":"link","positive":"P","negative":"N","min_gap":150_000,"max_gap":250_000});
        let data = json!({"rules":{"clearance":120_000,"differential_pairs":[pair]}});
        assert_eq!(review_rules(&data, &json!([pair])).unwrap(), data["rules"]);
        let mut policy = pair;
        policy["min_gap"] = json!(1);
        policy["max_gap"] = json!(200_000);
        policy["max_uncoupled"] = json!(3_000_000);
        policy["reference_net"] = json!("GND");
        let merged = review_rules(&data, &json!([policy])).unwrap();
        assert_eq!(merged["clearance"], 120_000);
        assert_eq!(merged["differential_pairs"][0]["max_uncoupled"], 0);
        assert_eq!(merged["differential_pairs"][0]["min_gap"], 150_000);
        assert_eq!(merged["differential_pairs"][0]["max_gap"], 200_000);
        assert_eq!(merged["differential_pairs"][0]["reference_net"], "GND");
        policy["negative"] = json!("OTHER");
        assert!(review_rules(&data, &json!([policy])).is_err());
    }
}
