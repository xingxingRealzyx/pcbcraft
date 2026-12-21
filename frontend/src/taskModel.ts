import type { TaskAssessment } from './TaskAcceptance';
import type { CopperPolicy } from './TaskCopper';
import type { TaskCriteria } from './TaskCriteria';
import type { PowerPolicy } from './TaskPower';
import type { PowerChange, PowerReport } from './TaskPowerReview';
import type { PairEvaluation } from './TaskPairs';
import type { Brief, BriefCheck } from './briefModel';
import { t } from './i18n';

type Policy = Partial<TaskCriteria> & {
  brief?: Brief;
  movable: string[];
  copper_pour?: CopperPolicy;
  power_distribution?: PowerPolicy;
  follow_ground_pours?: boolean;
  follow_power_taps?: boolean;
  nets?: string[];
  differential_pairs?: { name: string }[];
  min_candidates: number;
  max_iterations: number;
};
export type Evaluation = PairEvaluation &
  TaskAssessment & {
    requirements?: BriefCheck;
    power_distribution?: PowerReport;
    valid: boolean;
    fully_connected: boolean;
    metrics: {
      via_count: number;
      channel_crossings?: number;
      track_length_nm: number;
      detour_nm: number;
      bend_count: number;
      uncoupled_nm?: number;
      unreferenced_nm?: number;
      length_delta_nm?: number;
    };
    hotspots: {
      code: string;
      action: string;
      nets?: string[];
      affected_nets?: string[];
      message?: string;
    }[];
  };
export type Candidate = {
  id: string;
  name: string;
  kind: 'layout' | 'routing';
  moved: string[];
  evaluation: Evaluation;
  changes: {
    power?: PowerChange[];
    added: number;
    removed: number;
    updated: number;
    nets: string[];
    placements: {
      reference: string;
      from_nm: number[];
      to_nm: number[];
      from_deg?: number;
      to_deg?: number;
    }[];
  };
  comparison: {
    eligible: boolean;
    regressions: string[];
    improvements: string[];
    tradeoffs: string[];
  };
};
export type PlacementRegion = {
  members: string[];
  anchors: string[];
  nets: string[];
  paired: string[];
  alternatives: number;
};
export type Search = {
  attempted: number;
  recorded: number;
  strategies: string[];
  skipped: string[];
  stop_reason: string;
  inferred_pairs?: { name: string; positive: string; negative: string }[];
  ranked_nets?: string[];
  frozen_nets?: string[];
  regions?: PlacementRegion[];
};
export type Progress = { current: number; total: number; stopping: boolean };
export type Task = {
  active: true;
  task_id: string;
  revision: number;
  objective: string;
  policy: Policy;
  baseline: Evaluation;
  stage:
    | 'satisfied'
    | 'warning'
    | 'explore'
    | 'review'
    | 'ready'
    | 'exhausted'
    | 'stale'
    | 'no_improvement';
  valid_candidates: number;
  remaining_budget: number;
  search?: Search;
  candidates: Candidate[];
  next_actions: string[];
  guidance?: {
    action: string;
    based_on?: string;
    nets: string[];
    movable: string[];
    reasons: string[];
    errors: { message: string }[];
  };
  recommended_id?: string;
  review_fingerprint?: string;
};
export type TaskState = Task | { active: false };

export function candidateName(task: Task, candidate: Candidate) {
  return task.baseline.pair_analysis.length ||
    task.search?.regions?.length ||
    task.candidates.some((c) => c.id !== candidate.id && c.name === candidate.name)
    ? candidate.id + ' · ' + candidate.name
    : candidate.name;
}
