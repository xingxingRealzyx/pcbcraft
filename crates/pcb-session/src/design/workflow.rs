//! An optimization task owns trial operations and computed evidence, never a
//! second writable handle to the source. Replaying a trial starts at the same
//! document revision. Only a reviewed winner can be published, once.
mod acceptance;
mod aesthetics;
mod copper;
mod distribution;
mod evaluate;
mod search;
pub(in crate::design) mod simulation;
mod trial;

use super::{Document, connectivity, engineering, json, obligations::AntennaProtection, text};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;
const VERSION: &str = "pcbcraft.routing-task/1";

fn digest(value: &impl Serialize) -> Result<String> {
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, value).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", hash.finalize()))
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Goal {
    Sufficient,
    Optimize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
// Each switch is an independent opt-in on the versioned policy.
#[allow(clippy::struct_excessive_bools)]
struct Policy {
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_brief"
    )]
    brief: Option<Value>,
    goal: Goal,
    aesthetic_target: u8,
    aesthetic_tolerance: u8,
    auto_si: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    simulations: Vec<Value>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    thermal_advisory: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    si_envelope: Option<simulation::Envelope>,
    movable: BTreeSet<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    follow_ground_pours: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    copper_pour: Option<copper::Requirements>,
    #[serde(skip_serializing_if = "Option::is_none")]
    power_distribution: Option<distribution::Settings>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    follow_power_taps: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    nets: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    differential_pairs: Vec<Value>,
    min_candidates: usize,
    max_iterations: usize,
}

fn read_brief<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Value>, D::Error> {
    let raw = Value::deserialize(d)?;
    super::requirements::normalize(&raw)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            brief: None,
            goal: Goal::Sufficient,
            aesthetic_target: 80,
            aesthetic_tolerance: 1,
            auto_si: true,
            simulations: Vec::new(),
            thermal_advisory: false,
            si_envelope: None,
            movable: BTreeSet::new(),
            follow_ground_pours: false,
            copper_pour: None,
            power_distribution: None,
            follow_power_taps: false,
            nets: None,
            differential_pairs: Vec::new(),
            min_candidates: 2,
            max_iterations: 12,
        }
    }
}

#[derive(Debug)]
struct Candidate {
    patch: trial::Patch,
    summary: Value,
    geometry: String,
}

#[derive(Debug)]
struct Review {
    winner: Option<usize>,
    fingerprint: String,
}

#[derive(Debug)]
pub(super) struct Task {
    id: String,
    revision: u64,
    source: String,
    objective: String,
    obligations: Value,
    antenna: Option<AntennaProtection>,
    policy: Policy,
    scenarios: Vec<Value>,
    baseline: Value,
    geometry: BTreeMap<String, String>,
    candidates: Vec<Candidate>,
    review: Option<Review>,
    search: search::Progress,
}

fn read_policy(raw: Value, data: Option<&Value>) -> Result<Policy> {
    let policy: Policy = serde_json::from_value(raw).map_err(|e| format!("任务策略无效：{e}"))?;
    // A task can inherit the board brief or supply its own. Protect the
    // stored hard limit even if an exploratory task omits that item.
    if policy.thermal_advisory
        && policy
            .brief
            .iter()
            .chain(data.and_then(|d| d.get("design_brief")))
            .any(|brief| {
                let env = &brief["items"]["environment"];
                env["state"] == "required" && env.get("max_temp_c").is_some()
            })
    {
        return Err("environment.max_temp_c 为硬约束，不能启用 thermal_advisory".into());
    }
    if !(2..=12).contains(&policy.min_candidates)
        || !(policy.min_candidates..=32).contains(&policy.max_iterations)
    {
        return Err("候选下限为 2～12，探索次数应不少于候选下限且不超过 32".into());
    }
    if policy.aesthetic_target > 100 || policy.aesthetic_tolerance > 100 {
        return Err("外观目标与容差须为 0～100 的整数".into());
    }
    if let Some(pours) = policy.copper_pour.as_ref() {
        pours.validate(data)?;
    }
    simulation::validate(&policy.simulations)?;
    if let Some(bounds) = &policy.si_envelope {
        bounds.validate(&policy.simulations)?;
    }
    distribution::validate(&policy, data)?;
    Ok(policy)
}

/// Check a project plan before a board exists. Live task creation also checks
/// the actual stack, net names, original differential rules and edit scope.
pub fn validate_task_policy(policy: &Value) -> Result<()> {
    let parsed = read_policy(policy.clone(), None)?;
    engineering::validate_rules(
        &json!({"differential_pairs":parsed.differential_pairs}),
        &super::stackup::canonical(2),
    )
}

fn derive_tasks(
    objective: &str,
    policy: &Policy,
    data: &Value,
) -> Result<(Value, Option<AntennaProtection>)> {
    let plan = json!({"objective":objective,"policy":policy,"routing_rules":data["rules"]});
    let mut scope = super::verification_obligations(&plan, None, Some(data));
    let protection = AntennaProtection::from_board(&mut scope, data, policy.nets.is_none())?;
    let mut todo = Vec::new();
    if scope["antenna_required"] == true {
        todo.extend(["project.antenna", "check_antenna_design_conditions"]);
    }
    if scope["missing_coverage"]
        .as_array()
        .is_some_and(|v| !v.is_empty())
    {
        todo.push("complete_scenarios");
    }
    scope["verification_pending"] = json!(!todo.is_empty());
    todo.push("project.verify");
    scope["next_actions"] = json!(todo);
    Ok((scope, protection))
}

impl Task {
    fn start(doc: &Document, params: &Value, auto: bool) -> Result<Self> {
        let objective = text(params, "objective")?.to_owned();
        let mut policy = read_policy(
            params.get("policy").cloned().unwrap_or_else(|| json!({})),
            Some(&doc.file.data),
        )?;
        if policy.brief.is_none()
            && let Some(brief) = doc.file.data.get("design_brief")
        {
            policy.brief = Some(super::requirements::normalize(brief)?);
        }
        trial::validate_scope(&doc.file.data, &policy)?;
        // Scope belongs to the source revision. Neither an auto-routing score
        // nor a checkpoint can supply or waive project-level evidence.
        let (obligations, antenna) = derive_tasks(&objective, &policy, &doc.file.data)?;
        if let Some(guard) = &antenna {
            let supplies = if policy.power_distribution.is_some() {
                distribution::selected(&policy)
                    .into_iter()
                    .map(String::from)
                    .collect()
            } else {
                BTreeSet::new()
            };
            guard.restrict(
                &doc.file.data,
                &mut policy.movable,
                &mut policy.nets,
                &supplies,
            )?;
        }
        let inferred = search::monitors(&doc.file.data, &mut policy, auto);
        distribution::validate(&policy, Some(&doc.file.data))?;
        let mut copy = doc.preview_copy();
        engineering::refill(&mut copy.file.data)?;
        let mut baseline = evaluate::evaluate(&copy, &policy, Some(&doc.file.data))?;
        if policy.follow_power_taps {
            // Recompute permission from the original board even when resuming a checkpoint.
            trial::authorize_taps(&doc.file.data, &policy, &baseline)?;
        }
        // Freeze the endpoint selection on the original, refilled board. A
        // layout edit must never make a failing case disappear or change ends.
        let scenarios =
            if policy.simulations.is_empty() && policy.auto_si && policy.goal == Goal::Sufficient {
                let rules =
                    evaluate::review_rules(&copy.file.data, &json!(policy.differential_pairs))?;
                simulation::infer(
                    &copy.file.data,
                    rules["differential_pairs"].as_array().unwrap(),
                )
            } else {
                distribution::scenarios(&policy)
            };
        acceptance::assess(
            &copy,
            &policy,
            &scenarios,
            &obligations,
            &mut baseline,
            &Value::Null,
        );

        let mut search = search::Progress::default();
        search.inferred = inferred;
        Ok(Self {
            id: Uuid::now_v7().to_string(),
            revision: doc.file.revision,
            source: digest(&doc.file.data)?,
            objective,
            obligations,
            antenna,
            policy,
            scenarios,
            baseline,
            geometry: trial::signature(&doc.file.data)?,
            candidates: vec![],
            review: None,
            search,
        })
    }

    fn run(
        &self,
        doc: &Document,
        patch: &trial::Patch,
        replay: bool,
    ) -> Result<(Value, Value, String)> {
        let mut copy = doc.preview_copy();
        let changes = patch.apply(&mut copy.file.data, &self.policy)?;
        let geometry = trial::signature(&copy.file.data)?;
        if geometry == self.geometry && patch.pdn.is_empty() {
            return Err("未改变走线路径，不能作为独立方案".into());
        }
        trial::verify_reroute(&copy.file.data, &changes, &self.geometry, &geometry)?;
        let signature = if patch.pdn.is_empty() {
            digest(&geometry)?
        } else {
            digest(&(&geometry, distribution::signature(&copy.file.data)?))?
        };
        if !replay && self.candidates.iter().any(|c| c.geometry == signature) {
            return Err("候选走线与已有方案重复".into());
        }
        let (data, _) = doc.prepare_change(copy.file.data)?;
        copy.file.data = data;
        if let Some(guard) = &self.antenna {
            guard.verify(&doc.file.data, &copy.file.data)?;
        }
        if !patch.pdn.is_empty() {
            distribution::preserve(&doc.file.data, &copy.file.data, &changes)?;
        }
        if self.policy.follow_ground_pours {
            trial::verify_pours(&copy.file.data, &changes)?;
        }
        let mut evaluation = evaluate::evaluate(&copy, &self.policy, None)?;
        if let Err(reason) = connectivity::preserves_connections(&doc.file.data, &copy.file.data) {
            evaluation["fully_connected"] = json!(false);
            evaluation["connection_error"] = json!(reason);
        }
        acceptance::assess(
            &copy,
            &self.policy,
            &self.scenarios,
            &self.obligations,
            &mut evaluation,
            &changes,
        );
        if self.policy.power_distribution.is_some() {
            let issues = distribution::regressions(
                &self.baseline["power_distribution"],
                &evaluation["power_distribution"],
            );
            if !issues.is_empty() {
                for k in ["physical", "satisfied", "eligible"] {
                    evaluation["acceptance"][k] = json!(false);
                }
                evaluation["acceptance"]["status"] = json!("failed");
                for issue in issues {
                    evaluation["acceptance"]["blockers"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!(issue));
                    evaluation["power_distribution"]["issues"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!(issue));
                }
            }
        }
        let comparison = acceptance::compare(&self.baseline, &evaluation, &self.policy, &changes);
        let moved: Vec<_> = changes["placements"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| &v["reference"])
            .collect();
        let kind = if moved.is_empty() {
            "routing"
        } else {
            "layout"
        };
        let summary = json!({"name":patch.name,"kind":kind,"moved":moved,"changes":changes,
            "evaluation":evaluation,"comparison":comparison,
            "fingerprint":digest(&copy.file.data)?});
        Ok((copy.file.data, summary, signature))
    }

    fn record(&mut self, doc: &Document, patch: trial::Patch) -> Result<()> {
        if self.candidates.len() >= self.policy.max_iterations {
            return Err("已达到任务探索上限，请评审或保留原板".into());
        }
        let (_, mut summary, geometry) = self.run(doc, &patch, false)?;
        summary["id"] = json!(format!("C{}", self.candidates.len() + 1));
        self.candidates.push(Candidate {
            patch,
            summary,
            geometry,
        });
        self.review = None;
        self.search.last = Value::Null;
        Ok(())
    }

    // A measured miss is a useful comparison. Missing measurements and
    // physically invalid candidates cannot satisfy exploration coverage.
    fn coverage(&self) -> (usize, Vec<&'static str>) {
        let mut count = 0;
        let mut layout = false;
        let mut routing = false;
        for c in &self.candidates {
            let e = &c.summary["evaluation"];
            if e["valid"] == true
                && e["fully_connected"] == true
                && e["pair_checks_complete"] == true
                && e["requirements"]["blockers"]
                    .as_array()
                    .is_none_or(Vec::is_empty)
                && copper::passes(&self.policy, e)
                && (self.policy.power_distribution.is_none() || e["acceptance"]["physical"] == true)
                && (self.policy.simulations.is_empty()
                    || e["simulation"]["decision_counts"]["unknown"] == 0)
            {
                count += 1;
                layout |= c.summary["kind"] == "layout";
                routing |= c.summary["kind"] == "routing";
            }
        }
        let mut actions = vec![];
        if !routing {
            actions.push("try_routing");
        }
        if !distribution::compare_only(&self.policy) && !layout && !self.policy.movable.is_empty() {
            actions.push("try_layout");
        }
        if actions.is_empty() && count < self.policy.min_candidates {
            actions.push("try_alternative");
        }
        (count, actions)
    }

    fn brief_action(&self, doc: &Document) -> Option<&'static str> {
        let brief = self.policy.brief.as_ref()?;
        if self.baseline["requirements"]["ready"] != true {
            Some("confirm_requirements")
        } else if super::requirements::conflict(&doc.file.data, brief) {
            Some("sync_requirements")
        } else {
            None
        }
    }

    fn keep_baseline(&self) -> bool {
        !distribution::compare_only(&self.policy)
            && self.policy.goal == Goal::Sufficient
            && acceptance::stop_exploring(&self.baseline)
    }

    // Signal-only trials cannot add a missing zone, change its island policy,
    // supply a missing reference rule, or add a ground via.
    fn needs_pours(&self) -> bool {
        self.baseline["copper_pour"]["needs_setup"] == true
    }

    fn best(&self) -> Option<usize> {
        if self.keep_baseline() {
            return None;
        }
        self.candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.summary["comparison"]["eligible"] == true
                    && c.summary["comparison"]["improved"] == true
            })
            .min_by_key(|(_, c)| {
                c.summary["comparison"]["rank"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_i64)
                    .collect::<Vec<_>>()
            })
            .map(|(i, _)| i)
    }
    fn review(&mut self) -> Result<()> {
        if self.needs_pours() {
            return Err("请先修复覆铜设置并重新建立任务".into());
        }
        let (_, missing) = self.coverage();
        if !self.keep_baseline() && !missing.is_empty() {
            return Err(format!("探索覆盖不足：{}", missing.join(", ")));
        }
        let winner = self.best();
        let reports: Vec<_> = self.candidates.iter().map(|c| &c.summary).collect();
        let fingerprint = digest(&(
            VERSION,
            &self.id,
            self.revision,
            &self.source,
            &self.policy,
            &self.baseline,
            reports,
            winner,
        ))?;
        self.review = Some(Review {
            winner,
            fingerprint,
        });
        Ok(())
    }

    // Report the latest failure before asking the agent to try a different
    // placement. This can also guide a retry after minimum coverage is met.
    fn guidance(&self, doc: &Document, actions: &[&str]) -> Value {
        let last = self.candidates.last().map(|c| &c.summary);
        let report = last.map_or(&self.baseline, |c| &c["evaluation"]);
        let errors: Vec<_> = report["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|d| d["severity"] == "error")
            .collect();
        let mut focus = BTreeSet::new();
        let mut causes = BTreeSet::new();
        for issue in report["hotspots"].as_array().into_iter().flatten() {
            if matches!(
                issue["action"].as_str(),
                Some(
                    "explore_placement_and_routing"
                        | "reroute"
                        | "repair_drc"
                        | "review_simulation"
                        | "restore_connectivity"
                )
            ) {
                for net in issue["nets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    if self
                        .policy
                        .nets
                        .as_ref()
                        .is_none_or(|nets| nets.contains(net))
                        && !engineering::is_power_or_ground(&doc.file.data, net)
                    {
                        focus.insert(net);
                        causes.insert(issue["code"].as_str().unwrap_or_default());
                    }
                }
            }
        }
        let objects = doc.file.data["objects"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        let terminals: BTreeSet<_> = objects
            .iter()
            .filter(|o| o["type"] == "pad" && o["net"].as_str().is_some_and(|n| focus.contains(n)))
            .filter_map(|o| o["parent"].as_str())
            .collect();
        let movable: Vec<_> = objects
            .iter()
            .filter(|o| {
                o["type"] == "footprint"
                    && o["id"].as_str().is_some_and(|id| terminals.contains(id))
            })
            .filter_map(|o| o["name"].as_str())
            .filter(|name| self.policy.movable.contains(*name))
            .collect();
        let action = if self.needs_pours() {
            "repair_pours"
        } else if !errors.is_empty()
            && last.is_some()
            && self.candidates.len() < self.policy.max_iterations
        {
            "repair_candidate"
        } else {
            actions.first().copied().unwrap_or("review")
        };
        json!({"action":action,"based_on":last.map(|c|&c["id"]),"nets":focus,
            "movable":movable,"reasons":causes,"errors":errors,"acceptance":report["acceptance"]})
    }

    fn status(&self, doc: &Document) -> Value {
        let (count, mut actions) = self.coverage();
        let outdated = doc.file.revision != self.revision;
        let reviewed = self.review.as_ref().filter(|_| !outdated);
        let remaining = self.policy.max_iterations - self.candidates.len();
        let stage = if outdated {
            actions = vec!["restart"];
            "stale"
        } else if self.needs_pours() {
            actions = vec!["repair_pours"];
            "explore"
        } else if self.keep_baseline() {
            actions = vec!["keep_baseline"];
            if self.baseline["acceptance"]["status"] == "warning" {
                actions = vec!["review_simulation"];
                "warning"
            } else {
                "satisfied"
            }
        } else if let Some(r) = reviewed {
            if r.winner.is_some() {
                actions.push("adopt");
                "ready"
            } else {
                actions.push("keep_baseline");
                "no_improvement"
            }
        } else if actions.is_empty() {
            actions.push("review");
            "review"
        } else if remaining == 0 {
            actions = vec!["keep_baseline"];
            "exhausted"
        } else {
            "explore"
        };
        let pending = self.brief_action(doc);
        if !outdated && let Some(action) = pending {
            actions.retain(|action| *action != "adopt");
            actions.insert(0, action);
        }
        let stage = if pending.is_some() && matches!(stage, "ready" | "satisfied" | "warning") {
            "review"
        } else {
            stage
        };
        json!({"active":true,"document_id":doc.id,"task_id":self.id,"revision":self.revision,
            "objective":self.objective,"policy":self.policy,"source_sha256":self.source,
            "obligations":self.obligations,"baseline":self.baseline,"stage":stage,"next_actions":actions,"valid_candidates":count,
            "guidance":matches!(stage,"explore"|"review").then(||self.guidance(doc,&actions)),
            "search":self.search.last,
            "remaining_budget":remaining,"candidates":self.candidates.iter().map(|c|&c.summary).collect::<Vec<_>>(),
            "recommended_id":reviewed.filter(|_| pending.is_none()).and_then(|r| r.winner).map(|i|&self.candidates[i].summary["id"]),
            "review_fingerprint":reviewed.map(|r|&r.fingerprint)})
    }

    fn adopt(&self, doc: &mut Document, p: &Value) -> Result<Value> {
        if let Some(action) = self.brief_action(doc) {
            return Err(if action == "sync_requirements" {
                "任务与工程的硬约束不一致，请同步需求后重新创建任务".into()
            } else {
                "需求草案只能试算，请确认后重建任务再采纳".into()
            });
        }
        let review = self.review.as_ref().ok_or("请先完成候选评审")?;
        let slot = review.winner.ok_or("没有达到验收标准的改进方案")?;
        let winner = &self.candidates[slot];
        if p["expected_revision"] != self.revision
            || p["candidate_id"] != winner.summary["id"]
            || p["expected_fingerprint"] != review.fingerprint
            || digest(&doc.file.data)? != self.source
        {
            return Err("主板、推荐方案或评审指纹不匹配".into());
        }
        let (data, mut verified, _) = self.run(doc, &winner.patch, true)?;
        verified["id"] = winner.summary["id"].clone();
        if verified != winner.summary
            || verified["comparison"]["improved"] != true
            || verified["comparison"]["eligible"] != true
        {
            return Err("最终复核与评审结果不一致，未修改主板".into());
        }
        doc.writable()?;
        let (obligations, _) = derive_tasks(&self.objective, &self.policy, &data)?;
        doc.publish_change(data, None)?;
        Ok(
            json!({"committed":true,"revision":doc.file.revision,"document_id":doc.id,
            "obligations":obligations,
            "task_id":self.id,"candidate":verified,"review_fingerprint":review.fingerprint}),
        )
    }

    fn checkpoint(&self) -> Value {
        // The reduced routing scope can be empty. Rebuild it from the board
        // on resume; only persist a caller's explicit net restriction.
        let mut policy = json!(self.policy);
        if self.antenna.as_ref().is_some_and(|a| a.implicit_scope) {
            policy.as_object_mut().unwrap().remove("nets");
        }
        json!({"format":VERSION,"objective":self.objective,"policy":policy,
            "source_sha256":self.source,"trials":self.candidates.iter().map(|c|&c.patch).collect::<Vec<_>>()})
    }
}

pub(super) fn request(
    tasks: &mut HashMap<String, Task>,
    doc: &mut Document,
    method: &str,
    p: &Value,
) -> Result<Value> {
    if method == "task.next" {
        return Ok(tasks
            .get(&doc.id)
            .map_or_else(|| json!({"active":false}), |t| t.status(doc)));
    }
    if doc.file.kind != "pcb"
        || doc.kicad_source.is_some()
        || doc.file.data["imported_kicad"] == true
    {
        return Err("设计任务仅支持原生 PCB".into());
    }
    if method == "task.auto" {
        return search::run(tasks, doc, p);
    }
    if matches!(method, "task.create" | "task.resume") {
        doc.writable()?;
        if tasks.contains_key(&doc.id) {
            return Err("该板已有任务，请先完成或放弃".into());
        }
        if p["expected_revision"] != doc.file.revision {
            return Err("创建任务需要当前 expected_revision".into());
        }
        let mut task = if method == "task.resume" {
            let checkpoint = &p["checkpoint"];
            if checkpoint["format"] != VERSION
                || checkpoint["source_sha256"] != digest(&doc.file.data)?
            {
                return Err("检查点格式或主板内容不匹配".into());
            }
            // Checkpoints written before threshold-based review used the
            // strict geometric comparator, including its exploration policy.
            let mut saved = checkpoint.clone();
            if let Some(policy) = saved["policy"].as_object_mut() {
                policy.entry("goal").or_insert(json!("optimize"));
            }
            Task::start(doc, &saved, false)?
        } else {
            Task::start(doc, p, false)?
        };
        if method == "task.resume" {
            let trials = p["checkpoint"]["trials"].as_array().ok_or("缺少试验记录")?;
            if trials.len() > task.policy.max_iterations {
                return Err("试验记录超出任务预算".into());
            }
            for patch in trials {
                task.record(doc, trial::Patch::parse(patch)?)?;
            }
        }
        let state = task.status(doc);
        tasks.insert(doc.id.clone(), task);
        return Ok(state);
    }
    let task = tasks.get_mut(&doc.id).ok_or("请先创建设计任务")?;
    if p["task_id"] != task.id {
        return Err("任务 ID 不匹配".into());
    }
    if method == "task.cancel" {
        tasks.remove(&doc.id);
        return Ok(json!({"active":false,"committed":false}));
    }
    if doc.file.revision != task.revision {
        return Err("基线已改变，请重新建立任务".into());
    }
    match method {
        "task.checkpoint" => return Ok(task.checkpoint()),
        "task.trial" => task.record(doc, trial::Patch::parse(p)?)?,
        "task.review" => task.review()?,
        "task.adopt" => {
            let result = task.adopt(doc, p)?;
            tasks.remove(&doc.id);
            return Ok(result);
        }
        _ => return Err("不支持的任务操作".into()),
    }
    Ok(task.status(doc))
}
