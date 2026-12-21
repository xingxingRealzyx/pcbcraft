//! Bounded local edits, proposed without stale zone meshes. Each candidate
//! must clear the live copper. Refill, connectivity, DRC, reference coverage
//! and requested workflow cases gate publication of the entire transaction.
use super::super::{Document, Result, Value, check_changes, guard_route, items, quality, traces};
use super::{
    Point, Walk, end, inspect, inventory, json, layer, list, n, report, rows, selected, settings,
    width, xy,
};
use crate::design::workflow::simulation;
use std::collections::{BTreeMap, BTreeSet, HashSet};

const MAX_TRIALS: usize = 96;

fn protected(data: &Value, net: &str) -> bool {
    super::super::optimize::route_priority(data, net) < 5
        || super::super::is_power_or_ground(data, net)
        || list(&data["rules"]["routing_style"], "waivers").any(|w| w["net"] == net)
        || rows(data).any(|o| o["net"] == net && (super::super::is_plane(o) || o["tuned"] == true))
}

fn alternatives(a: Point, b: Point) -> Vec<Vec<Point>> {
    if a == b {
        return vec![];
    }
    if inspect::octilinear(a, b) {
        return vec![vec![a, b]];
    }
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = dx.abs().min(dy.abs());
    let u = [len * dx.signum(), len * dy.signum()];
    vec![
        vec![a, [a[0] + u[0], a[1] + u[1]], b],
        vec![a, [b[0] - u[0], b[1] - u[1]], b],
    ]
}

#[derive(Default)]
struct Edit {
    update: BTreeMap<String, Value>,
    remove: BTreeSet<String>,
}
impl Edit {
    fn replace(&mut self, o: &Value, mut line: Value, from: Point, to: Point) {
        line["x"] = json!(from[0]);
        line["y"] = json!(from[1]);
        line["x2"] = json!(to[0]);
        line["y2"] = json!(to[1]);
        self.update
            .insert(o["id"].as_str().unwrap().to_owned(), line);
    }
    fn remove(&mut self, o: &Value) {
        self.remove.insert(o["id"].as_str().unwrap().to_owned());
    }
    fn apply(self, data: &mut Value) -> Result<()> {
        items(data)?.retain_mut(|o| {
            let id = o["id"].as_str().unwrap_or_default();
            if self.remove.contains(id) {
                return false;
            }
            if let Some(new) = self.update.get(id) {
                *o = new.clone();
            }
            true
        });
        Ok(())
    }
}

// Never shorten a chain through a mid-span tap or across a landing.
// The final contact graph additionally catches offset, tangential and
// polygon contacts that are invisible in the centerline walk.
fn shorten(walk: &Walk<'_>, misaligned: &HashSet<&str>, span: usize, edits: &mut Vec<Edit>) {
    if walk.closed || walk.steps.len() < span {
        return;
    }
    for steps in walk.steps.windows(span) {
        if edits.len() >= MAX_TRIALS {
            break;
        }
        let first = steps[0];
        let a = first.from;
        let b = steps.last().unwrap().to;
        if a == b
            || steps.iter().any(|s| {
                !quality::editable(s.object) || width::width(s.object) != width::width(first.object)
            })
        {
            continue;
        }
        let len = steps.iter().map(|s| width::length(s.object)).sum::<f64>();
        for path in alternatives(a, b) {
            let new_len = path
                .windows(2)
                .map(|w| inspect::distance(w[0], w[1]))
                .sum::<f64>();
            if new_len > len + 1e-6 {
                continue;
            }
            if new_len >= len - 1e-6 && path.len() > span {
                // Equal-cost route with an axial, rather than diagonal, pad exit.
                if !steps
                    .iter()
                    .any(|s| misaligned.contains(s.object["id"].as_str().unwrap_or("")))
                    || steps.iter().zip(&path).all(|(s, p)| s.from == *p)
                {
                    continue;
                }
            }
            let mut edit = Edit::default();
            for (i, s) in steps.iter().enumerate() {
                if i + 1 < path.len() {
                    edit.replace(s.object, s.object.clone(), path[i], path[i + 1]);
                } else {
                    edit.remove(s.object);
                }
            }
            edits.push(edit);
        }
    }
}

// Only translate an unbranched via with two coplanar projections that can
// be straightened. Preserve its plated span, the two outer endpoints and
// the stored orientation of each leg.
fn align_via(net: &super::Net<'_>, via: &Value, cfg: &Value) -> Option<Edit> {
    let from = xy(via);
    let [left, right] = incident(net, via)?;
    let other = |t: &Value| if xy(t) == from { end(t) } else { xy(t) };
    let (a, b) = (other(left), other(right));
    if !inspect::octilinear(a, b)
        || a == b
        || inspect::distance(a, b) >= inspect::distance(a, from) + inspect::distance(from, b) - 1e-6
    {
        return None;
    }
    let grid = n(cfg, "grid_nm", 1).max(1);
    let delta = [b[0] - a[0], b[1] - a[1]];
    let steps = delta[0].abs().max(delta[1].abs());
    let offset = (steps / 2) / grid * grid;
    if offset == 0 {
        return None;
    }
    let center = [
        a[0] + offset * delta[0].signum(),
        a[1] + offset * delta[1].signum(),
    ];
    let mut edit = Edit::default();
    let mut moved = via.clone();
    moved["x"] = json!(center[0]);
    moved["y"] = json!(center[1]);
    edit.update.insert(via["id"].as_str()?.to_owned(), moved);
    for t in [left, right] {
        if xy(t) == from {
            edit.replace(t, t.clone(), center, end(t));
        } else {
            edit.replace(t, t.clone(), xy(t), center);
        }
    }
    Some(edit)
}
fn incident<'a>(net: &super::Net<'a>, via: &Value) -> Option<[&'a Value; 2]> {
    let p = xy(via);
    if !quality::editable(via)
        || net.pads.iter().any(|o| super::geometry::covers(o, p))
        || net
            .vias
            .iter()
            .any(|o| o["id"] != via["id"] && super::geometry::covers(o, p))
    {
        return None;
    }
    let mut touching = net.tracks.values().flatten().copied().filter(|o| {
        super::routing::on_layer(via, layer(o))
            && (xy(o) == p || end(o) == p || super::geometry::covers(o, p))
    });
    let pair = [touching.next()?, touching.next()?];
    if touching.next().is_some()
        || layer(pair[0]) == layer(pair[1])
        || pair
            .iter()
            .any(|o| !quality::editable(o) || xy(o) != p && end(o) != p)
    {
        return None;
    }
    Some(pair)
}

// For S bends with parallel 45° legs, sliding the central straight along
// both diagonals preserves total length exactly. Use the measured deficit,
// aligned to the configured grid, to push it away from the adjacent net.
fn shift_parallel(steps: &[super::Step<'_>], issues: &[Value], cfg: &Value) -> Option<Edit> {
    let [first, center, last] = steps else {
        return None;
    };
    let axis = usize::from(center.from[0] == center.to[0]);
    let k = 1 - axis;
    if center.from[k] != center.to[k] || steps.iter().any(|s| !quality::editable(s.object)) {
        return None;
    }
    let sign = (center.to[axis] - center.from[axis]).signum();
    let run = |s: &super::Step<'_>| (s.to[axis] - s.from[axis]) * sign;
    let rise = |s: &super::Step<'_>| s.to[k] - s.from[k];
    if sign == 0
        || run(first) != rise(first).abs()
        || run(last) != rise(last).abs()
        || rise(first).signum() != rise(last).signum()
        || rise(first) == 0
    {
        return None;
    }
    let id = &center.object["id"];
    let issue = issues
        .iter()
        .find(|d| d["object_id"] == *id || d["related_id"] == *id)?;
    let deficit = n(issue, "required_nm", 0) - n(issue, "actual_nm", 0);
    let grain = n(cfg, "grid_nm", 1).max(1);
    let away = if issue["object_id"] == *id {
        n(issue, "away", 0)
    } else {
        -n(issue, "away", 0)
    };
    let shift = (deficit.max(1) + grain - 1) / grain * grain * away;
    if shift == 0
        || rise(first).signum() != (rise(first) + shift).signum()
        || rise(last).signum() != (rise(last) - shift).signum()
    {
        return None;
    }
    let moved = |mut p: Point| {
        p[k] += shift;
        p[axis] += shift * rise(first).signum() * sign;
        p
    };
    let points = [first.from, moved(center.from), moved(center.to), last.to];
    let mut edit = Edit::default();
    for (s, pair) in steps.iter().zip(points.windows(2)) {
        edit.replace(s.object, s.object.clone(), pair[0], pair[1]);
    }
    Some(edit)
}

// A constrained two-via bridge can be folded onto the original layer
// only when each via has precisely one incoming and one outgoing track.
fn bridge(net: &super::Net<'_>, walk: &Walk<'_>) -> Option<Edit> {
    if walk.closed || !walk.steps.iter().all(|s| quality::editable(s.object)) {
        return None;
    }
    let first = walk.steps.first()?;
    let last = walk.steps.last()?;
    let src = layer(first.object);
    let mut edit = Edit::default();
    let mut dest = None;
    for p in [first.from, last.to] {
        let via = net.contact(p, src, true)?;
        if xy(via) != p {
            return None;
        }
        let connected = incident(net, via)?;
        let other = connected.iter().find(|o| layer(o) != src)?;
        if (xy(other) != p && end(other) != p) || dest.is_some_and(|d| d != layer(other)) {
            return None;
        }
        dest = Some(layer(other));
        edit.remove(via);
    }
    if edit.remove.len() != 2 {
        return None;
    }
    for s in &walk.steps {
        let mut o = s.object.clone();
        o["layer"] = json!(dest?);
        edit.update.insert(o["id"].as_str()?.to_string(), o);
    }
    Some(edit)
}

fn candidates(data: &Value, names: &BTreeSet<&str>, topology: bool) -> Vec<Edit> {
    let mut batch = vec![];
    let rules = &data["rules"];
    let findings = super::review(data, |name| names.contains(name));
    let exits: HashSet<_> = findings
        .issues
        .iter()
        .filter(|d| d["code"] == "STYLE_PAD_EXIT")
        .filter_map(|d| d["object_id"].as_str())
        .collect();
    let spacing: Vec<_> = findings
        .issues
        .iter()
        .filter(|d| d["code"] == "STYLE_PARALLEL")
        .cloned()
        .collect();
    for (name, net) in inventory(data, |net| names.contains(net)) {
        let walks = net.walks();
        let cfg = settings(rules, name);
        if topology {
            for walk in &walks {
                if batch.len() >= MAX_TRIALS {
                    break;
                }
                if let Some(edit) = bridge(&net, walk) {
                    batch.push(edit);
                }
            }
        }
        if cfg["via_straight"] == true {
            for via in &net.vias {
                if batch.len() >= MAX_TRIALS {
                    break;
                }
                if let Some(edit) = align_via(&net, via, &cfg) {
                    batch.push(edit);
                }
            }
        }
        if !spacing.is_empty() {
            for walk in &walks {
                for triple in walk.steps.windows(3) {
                    if batch.len() >= MAX_TRIALS {
                        break;
                    }
                    if let Some(edit) = shift_parallel(triple, &spacing, &cfg) {
                        batch.push(edit);
                    }
                }
            }
        }
        if cfg["uniform_width"] == true {
            let mut edit = Edit::default();
            let nominal = net
                .tracks
                .values()
                .flatten()
                .map(|o| width::width(o))
                .max()
                .unwrap_or(0);
            for &t in net
                .tracks
                .values()
                .flatten()
                .filter(|o| quality::editable(o) && width::width(o) < nominal)
            {
                let mut next = t.clone();
                next["width"] = json!(nominal);
                edit.update
                    .insert(t["id"].as_str().unwrap().to_owned(), next);
            }
            if !edit.update.is_empty() {
                batch.push(edit);
            }
        }
        for span in (2..=4).rev() {
            for walk in &walks {
                shorten(walk, &exits, span, &mut batch);
            }
        }
        if batch.len() >= MAX_TRIALS {
            break;
        }
    }
    batch
}

fn plan(
    base: &Value,
    names: &BTreeSet<&str>,
    topology: bool,
    rejected: &mut Vec<Value>,
) -> Result<(Value, usize)> {
    let mut work = base.clone();
    items(&mut work)?.retain(|o| o["type"] != "zone");
    let mut steps = 0;
    if names.is_empty() {
        return Ok((work, steps));
    }
    let params = json!({"nets":names});
    quality::cleanup(&mut work, &params)?;
    let mut tried = HashSet::new();
    while steps < MAX_TRIALS {
        let mut changed = false;
        let mut reserved = BTreeSet::new();
        for edit in candidates(&work, names, topology) {
            if steps >= MAX_TRIALS {
                break;
            }
            let ids: BTreeSet<_> = edit
                .update
                .keys()
                .chain(edit.remove.iter())
                .cloned()
                .collect();
            if !reserved.is_disjoint(&ids) {
                continue;
            }
            let key =
                serde_json::to_string(&(&edit.update, &edit.remove)).map_err(|e| e.to_string())?;
            if !tried.insert(key) {
                continue;
            }
            let net = edit.update.values().next().map(|o| o["net"].clone());
            steps += 1;
            if rows(&work).any(|o| {
                o["type"] == "track"
                    && o["id"].as_str().is_some_and(|id| ids.contains(id))
                    && !super::routing::replaceable(&work, o)
            }) {
                rejected.push(json!({"net":net,"reason":"已有分支或固定接点"}));
                continue;
            }
            let mut trial = work.clone();
            edit.apply(&mut trial)?;
            if let Err(reason) = guard_route(&work, &trial) {
                rejected.push(json!({"net":net,"reason":reason}));
                continue;
            }
            reserved.extend(ids);
            work = trial;
            changed = true;
        }
        if !changed {
            break;
        }
    }
    if topology {
        let mut widening = 0;
        width::smooth(&work.clone(), &mut work, names, &mut widening);
        steps += widening;
    }
    quality::cleanup(&mut work, &params)?;
    Ok((work, steps))
}

fn transfer(data: &mut Value, work: &Value) -> Result<(Vec<String>, Vec<String>)> {
    let current: BTreeMap<_, _> = rows(work)
        .filter_map(|o| Some((o["id"].as_str()?, o)))
        .collect();
    let mut removed = vec![];
    let mut changed = vec![];
    items(data)?.retain_mut(|o| {
        if !matches!(o["type"].as_str(), Some("track" | "via")) {
            return true;
        }
        let id = o["id"].as_str().unwrap();
        let Some(&next) = current.get(id) else {
            removed.push(id.to_string());
            return false;
        };
        if o != next {
            changed.push(id.to_string());
            *o = next.clone();
        }
        true
    });
    Ok((changed, removed))
}

fn reference_total(report: &Value) -> BTreeMap<&str, i64> {
    list(report, "nets")
        .filter_map(|q| {
            Some((
                q["net"].as_str()?,
                list(q, "reference_gaps")
                    .map(|g| n(g, "length_nm", 0))
                    .sum(),
            ))
        })
        .collect()
}

fn verify(before: &Value, after: &Value, prior: &Value, current: &Value) -> Result<()> {
    if after["valid"] != true {
        return Err("候选仍有 DRC 错误或未完成连接".into());
    }
    if list(after, "diagnostics").any(|q| !list(before, "diagnostics").any(|old| old == q)) {
        return Err("候选引入了新的 DRC 警告".into());
    }
    let old = reference_total(before);
    if reference_total(after)
        .iter()
        .any(|(name, v)| *v > old.get(name).copied().unwrap_or(0) + 1)
    {
        return Err("候选增加了参考铜投影缺口".into());
    }
    if simulation::lost_qualification(prior, current) {
        return Err("候选降低了已有 SI 工况的可信度".into());
    }
    if prior["decision"] == "unknown"
        || matches!(
            current["decision"].as_str(),
            Some("unknown" | "failed" | "margin")
        )
    {
        return Err("工况未能测量或候选超出仿真限值".into());
    }
    for (a, b) in list(prior, "cases").zip(list(current, "cases")) {
        for (m, n) in list(a, "metrics").zip(list(b, "metrics")) {
            if n["value"].as_f64().unwrap_or(f64::INFINITY)
                > m["value"].as_f64().unwrap_or(f64::NEG_INFINITY) + 1e-9
            {
                return Err(format!("工况 {} 的 {} 指标变差", a["name"], m["key"]));
            }
        }
    }
    Ok(())
}

pub(in crate::design::engineering) fn optimize(
    d: &mut Document,
    p: &Value,
    method: &str,
) -> Result<Value> {
    let preview = p["preview"].as_bool().ok_or("需显式指定 preview")?;
    if !preview {
        d.writable()?;
        if p.get("expected_revision").is_none() {
            return Err("应用需要预览时的 expected_revision".into());
        }
    }
    if d.kicad_source.is_some() {
        return Err("走线整理仅支持原生 PCB".into());
    }
    let cases = p.get("simulations").map_or(Ok(&[][..]), |v| {
        v.as_array()
            .map(Vec::as_slice)
            .ok_or("simulations 需要工况数组")
    })?;
    let filter = selected(p)?;
    let before = report(d, &json!({}), true)?;
    let prior = simulation::inspect(d, cases);
    let data = &d.file.data;
    traces::safe_coords(data)?;
    let all: BTreeSet<_> = inventory(data, |_| true).into_keys().collect();
    if filter.as_ref().is_some_and(|names| !names.is_subset(&all)) {
        return Err("未找到要整理的网络".into());
    }
    let (protected_nets, names): (BTreeSet<_>, BTreeSet<_>) = all
        .into_iter()
        .filter(|k| filter.as_ref().is_none_or(|names| names.contains(k)))
        .partition(|k| protected(data, k));
    let mut rejected = vec![];
    let (work, steps) = plan(
        data,
        &names,
        method == "board.optimize_topology",
        &mut rejected,
    )?;
    let mut candidate = d.preview_copy();
    let (changed, removed) = transfer(&mut candidate.file.data, &work)?;
    let modified = !changed.is_empty() || !removed.is_empty();
    let (prepared, source) = d.prepare_change(candidate.file.data)?;
    candidate.file.data = prepared;
    let after = report(&candidate, &json!({}), true)?;
    let current = simulation::inspect(&candidate, cases);
    let validity = check_changes(data, &candidate.file.data)
        .and_then(|()| verify(&before, &after, &prior, &current));
    if let Err(reason) = &validity {
        rejected.push(json!({"reason":reason}));
    }
    let accepted = modified && validity.is_ok();
    let committed = accepted && !preview;
    let mut result = json!({"document_id":d.id,"committed":committed,"valid":validity.is_ok(),"accepted":accepted,
       "before":before,"after":after,"protected_nets":protected_nets,"steps":steps,"rejected":rejected,
       "budget_exhausted":steps>=MAX_TRIALS,"changed_ids":changed,"removed_ids":removed,
       "diagnostics":after["diagnostics"],"baseline_simulations":prior,"simulations":current});
    if committed {
        d.publish_change(candidate.file.data, source)?;
    }
    result["revision"] = json!(d.file.revision);
    Ok(result)
}
