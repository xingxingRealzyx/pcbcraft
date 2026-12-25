//! Autonomous, board-independent search. Strategies supply only geometry.
//! Existing trial, review and adoption paths own all measurements and edits.
mod coupled;
mod delay;
mod feedback;
mod multipoint;
mod paired;
mod paired_region;
mod placement;
mod plane;
mod return_path;
mod rewire;
mod stages;
mod trunks;
pub(super) use placement::inside_board;

use super::{
    Document, Goal, Policy, Result, Task, aesthetics, digest, engineering, evaluate, trial,
};
use rewire::{Index, Plan};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};

#[derive(Default, Debug)]
pub(super) struct Progress {
    tried: BTreeSet<String>,
    pub(super) inferred: Vec<Value>,
    generated: Option<(Vec<Value>, Choices)>,
    pub last: Value,
}

// Use the same monitored pairs in a manual trial and an automatic one.
// An explicit two-ended SI case can identify a pair even when net names
// convey no polarity. Never invent an extra gap or a reference plane for it.
pub(super) fn monitors(data: &Value, policy: &mut Policy, auto: bool) -> Vec<Value> {
    let mut inferred = vec![];
    let mut proposals = if auto
        || (policy.goal == Goal::Sufficient && (policy.auto_si || !policy.simulations.is_empty()))
    {
        paired::infer_pairs(data)
    } else {
        vec![]
    };
    for case in &policy.simulations {
        let p = &case["params"];
        if p["mode"] == "si" && p["negative_net"].is_string() {
            proposals.push(
                json!({"name":format!("si:{}",p["signal_net"].as_str().unwrap_or_default()),
            "positive":p["signal_net"],"negative":p["negative_net"]}),
            );
        }
    }
    for pair in proposals {
        let declared = data["rules"]["differential_pairs"]
            .as_array()
            .into_iter()
            .flatten();
        if !declared.chain(&policy.differential_pairs).any(|other| {
            other["name"] == pair["name"]
                || ["positive", "negative"]
                    .iter()
                    .any(|k| pair[k] == other["positive"] || pair[k] == other["negative"])
        }) {
            policy.differential_pairs.push(pair.clone());
            inferred.push(pair);
        }
    }
    inferred
}

fn create(doc: &Document, p: &Value) -> Result<Task> {
    let data = &doc.file.data;
    let raw = p.get("policy").cloned().unwrap_or_else(|| json!({}));
    let compare =
        raw["power_distribution"].is_object() && raw["power_distribution"]["mode"] != "auto";
    let auto = !compare && raw.get("movable").is_none();
    let discover_taps = auto && raw["follow_power_taps"] != false;
    let infer_ground = auto && raw.get("follow_ground_pours").is_none();
    let mut policy: Policy =
        serde_json::from_value(raw).map_err(|e| format!("任务策略无效：{e}"))?;
    if auto {
        policy.follow_ground_pours |= infer_ground;
        policy.movable =
            placement::auto_movable(data, policy.nets.as_ref(), policy.follow_ground_pours);
    }
    let mut params = p.clone();
    params["policy"] = json!(policy);
    if p.get("objective").is_none() {
        params["objective"] = json!("整板布局与布线优化");
    }
    let mut task = Task::start(doc, &params, true)?;
    if discover_taps {
        let mut taps = trial::discover_taps(data, &task.policy, &task.baseline);
        placement::retain_ordinary(data, &mut taps);
        if !taps.is_empty() {
            task.policy.follow_power_taps = true;
            task.policy.movable.extend(taps);
            trial::validate_scope(data, &task.policy)?;
        }
    }
    Ok(task)
}

pub(super) fn run(tasks: &mut HashMap<String, Task>, doc: &Document, p: &Value) -> Result<Value> {
    doc.writable()?;
    let steps = p
        .get("steps")
        .map_or(Some(4), Value::as_u64)
        .filter(|n| (1..=12).contains(n))
        .ok_or("steps 应在 1～12 之间")? as usize;
    let review = p
        .get("review")
        .map_or(Some(true), Value::as_bool)
        .ok_or("review 应为布尔值")?;
    if let Some(task) = tasks.get_mut(&doc.id) {
        if p["task_id"] != task.id {
            return Err("继续探索需要当前任务 ID".into());
        }
        if doc.file.revision != task.revision {
            return Err("基线已改变，请重新建立任务".into());
        }
        if p.get("policy").is_some() || p.get("objective").is_some() {
            return Err("不能在探索中更改策略或目标".into());
        }
        return execute(task, doc, steps, review);
    }
    if p.get("task_id").is_some() {
        return Err("任务已结束或任务 ID 不匹配".into());
    }
    let mut task = create(doc, p)?;
    let result = execute(&mut task, doc, steps, review)?;
    tasks.insert(doc.id.clone(), task);
    Ok(result)
}

#[derive(Clone, Debug)]
enum Proposal {
    Geometry(Value),
    Rebuild(Plan),
}

impl Proposal {
    fn key(&self) -> Result<String> {
        match self {
            Self::Geometry(p) => digest(p),
            Self::Rebuild(plan) => digest(plan),
        }
    }

    fn patch(&self, index: &Index, data: &Value) -> Result<trial::Patch> {
        match self {
            Self::Geometry(p) => trial::Patch::parse(p),
            Self::Rebuild(plan) => trial::Patch::parse(&index.route(data, plan)?),
        }
    }

    fn addresses(&self, nets: &BTreeSet<String>) -> bool {
        let touched = |patch: &Value| {
            patch["add"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|o| o["net"].as_str().is_some_and(|n| nets.contains(n)))
        };
        match self {
            Self::Geometry(patch) => touched(patch),
            Self::Rebuild(plan) => {
                plan.nets.iter().any(|n| nets.contains(n))
                    || plan.paired.as_ref().is_some_and(touched)
            }
        }
    }

    fn layout(&self, data: &Value) -> bool {
        match self {
            Self::Geometry(p) => p["updates"].as_array().into_iter().flatten().any(|u| {
                data["objects"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|o| o["id"] == u["id"] && o["type"] == "footprint")
            }),
            Self::Rebuild(plan) => !plan.updates.is_empty(),
        }
    }
}

type Choices = Vec<(&'static str, Proposal)>;
const CHANNEL_MOVE: &str = "差分通道让行";

fn add_plan(
    choices: &mut Choices,
    strategy: &'static str,
    nets: Vec<String>,
    updates: Vec<Value>,
    variant: usize,
    grid: bool,
) {
    if nets.is_empty() {
        return;
    }
    let name = format!("{} · {} 网 · {}", strategy, nets.len(), variant + 1);
    choices.push((
        strategy,
        Proposal::Rebuild(Plan {
            name,
            nets,
            updates,
            variant,
            grid,
            fresh_vias: grid || variant == 0,
            paired: None,
        }),
    ));
}

fn alignments(choices: &mut Choices, data: &Value, index: &Index, policy: &Policy) {
    let plans = aesthetics::aligned(data, &policy.movable)
        .into_iter()
        .filter_map(|u| Some((index.incident(data, &u)?, u)));
    for (nets, updates) in plans.take(4) {
        add_plan(choices, "器件对齐", nets, updates, 0, false);
    }
}

fn routing_groups(index: &Index) -> (Vec<String>, Vec<String>) {
    let mut single = index.mandatory.clone();
    if let Some(primary) = index.ranked.first() {
        single.insert(primary.clone());
    }
    let local: Vec<_> = index
        .ranked
        .iter()
        .filter(|n| single.contains(*n))
        .cloned()
        .collect();
    let global: Vec<_> = index
        .ranked
        .iter()
        .filter(|n| !index.pairs.contains(*n) || index.mandatory.contains(*n))
        .take(128)
        .cloned()
        .collect();
    (local, global)
}

fn generate(task: &Task, data: &Value, index: &Index, pairs: &[Value]) -> (Vec<Value>, Choices) {
    let policy = &task.policy;
    let mut choices = vec![];
    if engineering::board_outline(data).is_err() {
        return (vec![], choices);
    }
    let intruders: Vec<_> = evaluate::intruders(&task.baseline)
        .into_iter()
        .filter(|n| !index.pairs.contains(*n) && index.ranked.iter().any(|name| name == n))
        .map(str::to_owned)
        .collect();
    if !intruders.is_empty() {
        add_plan(&mut choices, "差分通道绕行", intruders, vec![], 0, true);
        choices.extend(
            placement::channel_moves(data, task, index)
                .into_iter()
                .map(|plan| (CHANNEL_MOVE, Proposal::Rebuild(plan))),
        );
    }
    choices.extend(
        engineering::bundles::proposals(data, policy.nets.as_ref())
            .into_iter()
            .map(|plan| ("总线协同布线", Proposal::Geometry(plan))),
    );
    let (repairs, differential) = stages::plans(task, data, pairs);
    let (regions, regional) = placement::regions(data, &policy.movable, index, &differential);
    let mut regional = regional.into_iter();
    let mut pair_trials = differential.into_iter().map(|p| {
        let name = p["name"].as_str().unwrap_or_default();
        let kind = if name.starts_with("差分焊盘") {
            "差分焊盘对齐"
        } else if name.starts_with("多端功能区") {
            "多端功能区重构"
        } else if name.starts_with("差分区域") {
            "差分区域联动"
        } else {
            "差分通道"
        };
        (kind, Proposal::Geometry(p))
    });
    let mut repairs = repairs.into_iter();
    choices.extend(repairs.by_ref().take(2));
    choices.extend(pair_trials.by_ref().take(2));
    if policy.goal == Goal::Sufficient {
        alignments(&mut choices, data, index, policy);
    }
    choices.extend(regional.by_ref().take(1));
    let (local, global) = routing_groups(index);
    let moves = placement::moves(data, &policy.movable, &index.focus, 24);
    let mut layouts = vec![];
    for updates in moves {
        let Some(nets) = index.incident(data, &updates) else {
            continue;
        };
        add_plan(
            &mut layouts,
            if updates.len() > 1 {
                "联合布局"
            } else {
                "器件迁移"
            },
            nets,
            updates,
            0,
            false,
        );
    }
    let mut layouts = layouts.into_iter();
    if global.len() > local.len() {
        add_plan(&mut choices, "整板重布", global.clone(), vec![], 0, false);
    }
    choices.extend(regional.by_ref().take(1));
    choices.extend(repairs.by_ref().take(4));
    add_plan(&mut choices, "热点重布", local.clone(), vec![], 0, false);
    choices.extend(pair_trials.by_ref().take(2));
    choices.extend(regional.by_ref().take(2));
    choices.extend(layouts.by_ref().take(1));
    let mut reverse = global.clone();
    reverse.reverse();
    if reverse.len() > 1 {
        add_plan(&mut choices, "逆序重布", reverse, vec![], 0, false);
    }
    add_plan(&mut choices, "另一侧通道", local.clone(), vec![], 1, false);
    choices.extend(layouts.by_ref().take(2));
    choices.extend(repairs);
    choices.extend(regional);
    for net in index.ranked.iter().skip(1).take(6) {
        let mut nets = local.clone();
        if !nets.contains(net) {
            nets.push(net.clone());
        }
        add_plan(&mut choices, "联合拆线", nets, vec![], 0, false);
        choices.extend(pair_trials.by_ref().take(1));
        choices.extend(layouts.by_ref().take(1));
    }
    add_plan(&mut choices, "网格避障", local.clone(), vec![], 0, true);
    add_plan(&mut choices, "多层通道", global, vec![], 1, true);
    add_plan(&mut choices, "分段绕障", local, vec![], 2, false);
    choices.extend(pair_trials);
    choices.extend(layouts);
    (regions, choices)
}

fn tried_pairs<'a>(task: &'a Task, index: &Index) -> BTreeSet<&'a str> {
    task.candidates
        .iter()
        .flat_map(|c| {
            c.summary["changes"]["nets"]
                .as_array()
                .into_iter()
                .flatten()
        })
        .filter_map(Value::as_str)
        .filter(|&n| index.pairs.contains(n))
        .collect()
}

fn prepare(task: &mut Task, data: &Value) -> Result<(Index, Vec<Value>, Choices)> {
    let mut rules = evaluate::review_rules(data, &json!(task.policy.differential_pairs))?;
    let pairs = rules["differential_pairs"].as_array_mut().unwrap();
    let index = Index::new(data, &task.policy, &task.baseline, pairs);
    // Evaluate the failing operating points first, without expanding scope.
    if task.search.generated.is_none() {
        pairs.sort_by_key(|p| {
            !["positive", "negative"].iter().any(|k| {
                p[k].as_str()
                    .is_some_and(|n| index.simulation_focus.contains(n))
            })
        });
        let (regions, mut proposals) = if super::distribution::compare_only(&task.policy) {
            (vec![], vec![])
        } else {
            generate(task, data, &index, pairs)
        };
        proposals.sort_by_key(|(_, choice)| !choice.addresses(&index.simulation_focus));
        let supply = super::distribution::proposals(data, &task.policy, &task.baseline);
        proposals.splice(
            ..0,
            supply
                .into_iter()
                .map(|p| ("电源分配", Proposal::Geometry(p))),
        );
        task.search.generated = Some((regions, proposals));
    }
    let (regions, choices) = task.search.generated.as_ref().unwrap().clone();
    Ok((index, regions, choices))
}

type Pending = Vec<(&'static str, Proposal, String)>;

fn feedback_proposals(
    task: &Task,
    data: &Value,
    index: &Index,
    pending: &mut Pending,
) -> Result<()> {
    for (label, proposal) in [
        ("保留局部改进", feedback::suggest(task, data, &index.pairs)),
        ("功能区组合", feedback::combine_layouts(task)),
        (
            "差分与回流组合",
            feedback::combine_pairs(task, &index.pairs),
        ),
        ("仿真偏斜补偿", delay::suggest(task, data)),
    ] {
        if let Some(proposal) = proposal {
            let key = proposal.key()?;
            if !task.search.tried.contains(&key) {
                pending.insert(0, (label, proposal, key));
            }
        }
    }
    Ok(())
}

fn untried(task: &Task, choices: Choices) -> Result<Pending> {
    let mut pending = vec![];
    for (strategy, choice) in choices {
        let key = choice.key()?;
        if !task.search.tried.contains(&key) {
            pending.push((strategy, choice, key));
        }
    }
    Ok(pending)
}

fn queue_feedback(task: &Task, data: &Value, index: &Index, pending: &mut Pending) -> Result<()> {
    if !super::distribution::compare_only(&task.policy) {
        feedback_proposals(task, data, index, pending)?;
    }
    if task.policy.power_distribution.is_some() {
        let extra = super::distribution::follow_up(task)
            .into_iter()
            .map(|v| ("供电反馈", Proposal::Geometry(v)))
            .collect();
        for item in untried(task, extra)?.into_iter().rev() {
            if !pending.iter().any(|(_, _, key)| key == &item.2) {
                pending.insert(0, item);
            }
        }
    }
    Ok(())
}

fn unavailable(task: &Task, data: &Value, empty: bool) -> Vec<String> {
    let mut skipped = vec![];
    if let Err(e) = engineering::board_outline(data) {
        skipped.push(e);
    } else if empty {
        skipped.push(
            if super::distribution::compare_only(&task.policy) {
                "没有可用的供电候选，请检查允许层、可编辑主干、已有铜区和可达端点"
            } else {
                "没有剩余的可重布信号路径或可行布局"
            }
            .into(),
        );
    }
    skipped
}

fn completion_reason(task: &Task) -> Option<&'static str> {
    if super::distribution::compare_only(&task.policy)
        || task.policy.goal != Goal::Sufficient
        || !task.coverage().1.is_empty()
    {
        return None;
    }
    let candidate = &task.candidates[task.best()?].summary["evaluation"];
    super::acceptance::stop_exploring(candidate).then_some(
        if candidate["acceptance"]["status"] == "warning" {
            "warning"
        } else {
            "satisfied"
        },
    )
}

fn execute(task: &mut Task, doc: &Document, steps: usize, review: bool) -> Result<Value> {
    let data = &doc.file.data;
    if task.keep_baseline() || task.needs_pours() {
        let reason = if task.needs_pours() {
            "repair_pours"
        } else if task.baseline["acceptance"]["status"] == "warning" {
            "warning"
        } else {
            "satisfied"
        };
        task.search.last = json!({"attempted":0,"recorded":0,"strategies":[],"skipped":[],
            "stop_reason":reason,"inferred_pairs":task.search.inferred,
            "regions":[],"ranked_nets":[],"simulation_focus":[],"frozen_nets":[],"ordinary_router_skipped":[],"pair_trial_nets":[]});
        return Ok(task.status(doc));
    }
    let (index, regions, choices) = prepare(task, data)?;
    let mut pending = untried(task, choices)?;
    let mut skipped = unavailable(task, data, pending.is_empty());
    let mut attempted = 0;
    let mut feedback_at = None;
    let mut strategies = vec![];
    let start = task.candidates.len();
    let stop = loop {
        // Compare a bounded set of alternative placements for an intrusion
        // before stopping at the first acceptable route using extra vias.
        let complete = completion_reason(task);
        let next_move = pending
            .iter()
            .position(|(label, _, _)| *label == CHANNEL_MOVE);
        if let Some(reason) = complete {
            if let Some(i) = next_move
                && task.candidates.len() < task.policy.max_iterations
                && task.candidates.len() - start < steps
                && attempted < steps * 4 + 2
            {
                pending.swap(0, i);
            } else {
                break reason;
            }
        }
        if task.candidates.len() >= task.policy.max_iterations {
            break "budget_exhausted";
        }
        if complete.is_none() && feedback_at != Some(task.candidates.len()) {
            feedback_at = Some(task.candidates.len());
            queue_feedback(task, data, &index, &mut pending)?;
        }
        if pending.is_empty() {
            break "no_more_candidates";
        }
        if task.candidates.len() - start >= steps || attempted >= steps * 4 + 2 {
            break "step_limit";
        }
        let (_, missing) = task.coverage();
        let preferred = missing.first().and_then(|name| match *name {
            "try_routing" => Some(false),
            "try_layout" => Some(true),
            _ => None,
        });
        let slot = preferred
            .and_then(|layout| {
                pending
                    .iter()
                    .position(|(_, p, _)| p.layout(data) == layout)
            })
            .unwrap_or(0);
        let (strategy, choice, key) = pending.remove(slot);
        if !task.search.tried.insert(key) {
            continue;
        }
        attempted += 1;
        match choice
            .patch(&index, data)
            .and_then(|patch| task.record(doc, patch))
        {
            Ok(()) => strategies.push(strategy),
            Err(reason) => skipped.push(format!("{strategy} · {reason}")),
        }
    };
    if review && task.coverage().1.is_empty() {
        task.review()?;
    }
    let staged = tried_pairs(task, &index);
    let frozen: Vec<_> = index
        .frozen
        .iter()
        .filter(|n| !staged.contains(n.as_str()))
        .collect();
    task.search.last = json!({"attempted":attempted,"recorded":task.candidates.len()-start,
        "strategies":strategies,"skipped":skipped,"stop_reason":stop,"inferred_pairs":task.search.inferred,
        "channel_nets":evaluate::intruders(&task.baseline),
        "regions":regions,"ranked_nets":index.ranked,"simulation_focus":index.simulation_focus,"frozen_nets":frozen,"ordinary_router_skipped":index.frozen,"pair_trial_nets":staged});
    Ok(task.status(doc))
}
