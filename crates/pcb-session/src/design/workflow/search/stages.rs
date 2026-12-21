//! Join disjoint sections of the same pair **before** trial. A local change
//! may need compensation elsewhere. The ordinary region planner receives
//! the complete layout draft so it can also replace nearby signal paths.
use super::{
    Choices, Proposal, Task, coupled, multipoint, paired, paired_region, plane, return_path, trunks,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn ids(p: &Value) -> BTreeSet<&str> {
    rows(&p["remove_ids"])
        .filter_map(Value::as_str)
        .chain(
            rows(&p["updates"])
                .chain(rows(&p["add"]))
                .filter_map(|v| v["id"].as_str()),
        )
        .collect()
}

fn join(branch: &Value, other: &Value) -> Option<Value> {
    let nets: BTreeSet<_> = rows(&branch["add"])
        .filter_map(|v| v["net"].as_str())
        .collect();
    let affected: BTreeSet<_> = rows(&other["add"])
        .filter_map(|v| v["net"].as_str())
        .collect();
    if nets.len() < 2 || !nets.is_subset(&affected) {
        return None;
    }
    if !ids(branch).is_disjoint(&ids(other)) {
        return None;
    }
    let mut patch = json!({"name":if rows(&other["updates"]).next().is_some(){"多端功能区重构"}else{"多端分支与主干重构"}});
    for field in ["updates", "remove_ids", "add"] {
        patch[field] = Value::Array(
            rows(&branch[field])
                .chain(rows(&other[field]))
                .cloned()
                .collect(),
        );
    }
    Some(patch)
}

pub(super) fn plans(task: &Task, data: &Value, pairs: &[Value]) -> (Choices, Vec<Value>) {
    if pairs.is_empty() {
        return (vec![], vec![]);
    }
    let allowed = task.policy.nets.as_ref();
    let movable = &task.policy.movable;
    let branches = multipoint::proposals(data, pairs, allowed, 4);
    let trunk = trunks::proposals(data, pairs, task.policy.goal, allowed, 4);
    let moves = paired_region::proposals(data, pairs, movable, allowed, 4, task.policy.goal);
    let mut layouts = vec![];
    let mut both = vec![];
    for branch in &branches {
        if let Some(patch) = moves.iter().find_map(|other| join(branch, other)) {
            layouts.push(patch);
        }
        if let Some(patch) = trunk.iter().find_map(|other| join(branch, other)) {
            both.push(patch);
        }
    }
    // Keep independent controls even when a combined proposal is available.
    let mut draft = moves;
    if !layouts.is_empty() {
        draft.insert(0, layouts.remove(0));
    }
    draft.extend(paired::proposals(data, pairs, movable, allowed, 16));
    draft.extend(layouts);
    let mut choices = vec![];
    let mut strategies = [
        ("多端差分重构", branches.into_iter()),
        ("多端差分主干", trunk.into_iter()),
        ("分支与主干重构", both.into_iter()),
        (
            "回流换层优化",
            return_path::proposals(data, pairs, allowed, 4).into_iter(),
        ),
        (
            "参考铜绕障",
            plane::proposals(data, &task.baseline, pairs, allowed, 4).into_iter(),
        ),
        (
            "双线协同重布",
            coupled::proposals(data, pairs, allowed, 4).into_iter(),
        ),
    ];
    for _ in 0..4 {
        for (label, items) in &mut strategies {
            if let Some(patch) = items.next() {
                choices.push((*label, Proposal::Geometry(patch)));
            }
        }
    }
    (choices, draft)
}
