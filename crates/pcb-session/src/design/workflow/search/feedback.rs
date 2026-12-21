//! A broad rip-up may fix one corridor while damaging another. Extract
//! complete, independent net edits only. The merged proposal still has to
//! pass the same whole-board checks as every other branch.
use super::super::Candidate;
use super::{Proposal, Task, engineering};
use crate::design::geometry;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};

fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

#[derive(Default)]
struct Cost {
    pieces: usize,
    vias: usize,
}
fn counts<'a>(items: impl Iterator<Item = &'a Value>) -> BTreeMap<&'a str, Cost> {
    let mut costs = BTreeMap::<_, Cost>::new();
    for o in items {
        let Some(net) = o["net"].as_str() else {
            continue;
        };
        let c = costs.entry(net).or_default();
        c.vias += usize::from(o["type"] == "via");
        c.pieces += usize::from(o["type"] == "track");
    }
    costs
}

// Restoring rejected traces may obstruct a previously legal new path.
// Remove every dependent edit until all remaining nets can coexist.
fn prune(
    data: &Value,
    best: Option<&Candidate>,
    latest: &Candidate,
    removed: &[&Value],
    keep: &mut BTreeSet<&str>,
) -> Option<()> {
    let mut scene = engineering::routing_scene(data);
    if let Some(elite) = best {
        let old: HashSet<_> = elite.patch.remove_ids.iter().map(String::as_str).collect();
        let objects = scene["objects"].as_array_mut()?;
        objects.retain(|o| !o["id"].as_str().is_some_and(|id| old.contains(id)));
        objects.extend(elite.patch.add.iter().cloned());
        geometry::edit(
            "pcb",
            &mut scene,
            "object.update_many",
            &json!({"updates":elite.patch.updates}),
        )
        .ok()?;
    }
    let gap = scene["rules"]["clearance"].as_i64().unwrap_or(0);
    for _ in 0..16 {
        let before = keep.len();
        let omit = removed
            .iter()
            .filter(|o| o["net"].as_str().is_some_and(|net| keep.contains(net)))
            .filter_map(|o| o["id"].as_str().map(str::to_owned))
            .collect();
        let check = geometry::route_check(&scene, &omit, gap);
        for o in &latest.patch.add {
            let net = o["net"].as_str()?;
            if keep.contains(net) && !check(std::slice::from_ref(o)) {
                keep.remove(net);
            }
        }
        if keep.len() == before {
            return Some(());
        }
    }
    None
}

fn merge(
    data: &Value,
    pairs: &BTreeSet<String>,
    latest: &Candidate,
    best: Option<&Candidate>,
) -> Option<Proposal> {
    let original = rows(&data["objects"])
        .filter_map(|o| Some((o["id"].as_str()?, o)))
        .collect::<BTreeMap<_, _>>();
    let removed: Vec<_> = latest
        .patch
        .remove_ids
        .iter()
        .filter_map(|id| original.get(id.as_str()).copied())
        .collect();
    let mut exclude: BTreeSet<_> = pairs.iter().map(String::as_str).collect();
    if let Some(elite) = best {
        exclude.extend(rows(&elite.summary["changes"]["nets"]).filter_map(Value::as_str));
    }
    let failures =
        rows(&latest.summary["evaluation"]["diagnostics"]).filter(|d| d["severity"] == "error");
    for issue in failures {
        exclude.extend(issue["net"].as_str());
        for id in rows(&issue["object_ids"]).chain([&issue["object_id"], &issue["related_id"]]) {
            if let Some(net) = latest
                .patch
                .add
                .iter()
                .find(|o| o["id"] == *id)
                .and_then(|o| o["net"].as_str())
            {
                exclude.insert(net);
            }
        }
    }
    let prior = json!({"objects":removed});
    let next = json!({"objects":latest.patch.add});
    let original_length = engineering::track_lengths(&prior);
    let revised_length = engineering::track_lengths(&next);
    let before = counts(removed.iter().copied());
    let after = counts(latest.patch.add.iter());
    let mut keep: BTreeSet<_> = before
        .iter()
        .filter_map(|(&net, old)| {
            let new = after.get(net)?;
            let delta = revised_length.get(net)? - original_length.get(net)?;
            (!exclude.contains(net)
                && new.vias <= old.vias
                && new.pieces <= old.pieces
                && delta <= 0.5
                && (delta < -2_000. || new.vias < old.vias || new.pieces < old.pieces))
                .then_some(net)
        })
        .collect();
    if keep.is_empty() {
        return None;
    }
    prune(data, best, latest, &removed, &mut keep)?;
    if keep.is_empty() || (best.is_none() && keep.len() == before.len()) {
        return None;
    }
    let retained = |o: &Value| o["net"].as_str().is_some_and(|n| keep.contains(n));
    let mut add: Vec<_> = latest
        .patch
        .add
        .iter()
        .filter(|o| retained(o))
        .cloned()
        .collect();
    let mut remove: Vec<_> = removed
        .iter()
        .filter(|o| retained(o))
        .map(|o| o["id"].clone())
        .collect();
    let mut updates = vec![];
    let mut name = format!("{} 局部保留", latest.summary["id"].as_str()?);
    if let Some(elite) = best {
        add.extend(elite.patch.add.iter().cloned());
        updates.clone_from(&elite.patch.updates);
        remove.extend(elite.patch.remove_ids.iter().map(|id| json!(id)));
        name = format!("{} + {name}", elite.summary["id"].as_str()?);
    }
    Some(Proposal::Geometry(
        json!({"name":name,"updates":updates,"remove_ids":remove,"add":add}),
    ))
}

pub(super) fn suggest(task: &Task, data: &Value, pairs: &BTreeSet<String>) -> Option<Proposal> {
    let last = task.candidates.last()?;
    let best = task.best().map(|slot| &task.candidates[slot]);
    let routing = |c: &Candidate| c.patch.updates.is_empty() && c.summary["kind"] == "routing";
    if routing(last) {
        return merge(
            data,
            pairs,
            last,
            best.filter(|c| c.geometry != last.geometry),
        );
    }
    // A better placement can also unlock a rejected corridor from an earlier
    // broad attempt. Recheck the combination against this new arrangement.
    if best.is_some_and(|c| c.geometry == last.geometry) {
        return task
            .candidates
            .iter()
            .rev()
            .filter(|c| routing(c))
            .take(3)
            .find_map(|c| merge(data, pairs, c, best));
    }
    None
}

// Preserve complete accepted modules, including both differential legs and
// every incident net. New collisions, split planes and cross-region effects
// are checked by Task::record on the combined board.
pub(super) fn combine_layouts(task: &Task) -> Option<Proposal> {
    let (last, others) = task.candidates.split_last()?;
    let improved = |c: &Candidate| {
        c.summary["comparison"]["improved"] == true && rows(&c.summary["moved"]).count() >= 2
    };
    if !improved(last) {
        return None;
    }
    let mut occupied = HashSet::new();
    let ids = |c: &Candidate| {
        c.patch
            .remove_ids
            .iter()
            .cloned()
            .chain(
                c.patch
                    .updates
                    .iter()
                    .chain(&c.patch.add)
                    .filter_map(|o| o["id"].as_str().map(str::to_owned)),
            )
            .collect::<Vec<_>>()
    };
    occupied.extend(ids(last));
    let nets = |c: &Candidate| {
        rows(&c.summary["changes"]["nets"])
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
    };
    let used = nets(last);
    let partner = others
        .iter()
        .filter(|c| {
            improved(c)
                && used.is_disjoint(&nets(c))
                && ids(c).iter().all(|s| !occupied.contains(s))
        })
        .min_by_key(|c| {
            rows(&c.summary["comparison"]["rank"])
                .filter_map(Value::as_i64)
                .collect::<Vec<_>>()
        })?;
    let (a, b) = (&partner.patch, &last.patch);
    let name = format!(
        "{} + {} 功能区组合",
        partner.summary["id"].as_str()?,
        last.summary["id"].as_str()?
    );
    Some(Proposal::Geometry(json!({
        "name":name,
        "updates":a.updates.iter().chain(&b.updates).collect::<Vec<_>>(),
        "remove_ids":a.remove_ids.iter().chain(&b.remove_ids).collect::<Vec<_>>(),
        "add":a.add.iter().chain(&b.add).collect::<Vec<_>>()
    })))
}

// Two repairs can touch the same differential net at different ends. Combine
// only entire, disjoint patches. A fresh refill, DRC and per-leg comparison
// must still validate the new geometry before it can become a recommendation.
pub(super) fn combine_pairs(task: &Task, pairs: &BTreeSet<String>) -> Option<Proposal> {
    fn edits(c: &Candidate) -> BTreeSet<&str> {
        c.patch
            .remove_ids
            .iter()
            .map(String::as_str)
            .chain(
                c.patch
                    .updates
                    .iter()
                    .chain(&c.patch.add)
                    .filter_map(|o| o["id"].as_str()),
            )
            .collect()
    }
    let (last, others) = task.candidates.split_last()?;
    let usable = |c: &Candidate| {
        c.summary["comparison"]["improved"] == true
            && !c.patch.remove_ids.is_empty()
            && rows(&c.summary["changes"]["nets"])
                .all(|n| n.as_str().is_some_and(|s| pairs.contains(s)))
    };
    if !usable(last) {
        return None;
    }
    let ids = edits(last);
    let partner = others
        .iter()
        .filter(|c| usable(c) && edits(c).is_disjoint(&ids))
        .min_by_key(|c| {
            rows(&c.summary["comparison"]["rank"])
                .filter_map(Value::as_i64)
                .collect::<Vec<_>>()
        })?;
    let (a, b) = (&partner.patch, &last.patch);
    let name = format!(
        "{} + {} 差分与回流组合",
        partner.summary["id"].as_str()?,
        last.summary["id"].as_str()?
    );
    Some(Proposal::Geometry(json!({
        "name":name,
        "updates":a.updates.iter().chain(&b.updates).collect::<Vec<_>>(),
        "remove_ids":a.remove_ids.iter().chain(&b.remove_ids).collect::<Vec<_>>(),
        "add":a.add.iter().chain(&b.add).collect::<Vec<_>>()
    })))
}
