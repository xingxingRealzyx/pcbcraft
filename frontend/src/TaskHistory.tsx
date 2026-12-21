import { t } from './i18n';
import { Icon } from './shared';
import { simulationText } from './simulationText';
import { metricTitle, reading } from './TaskAcceptance';
import type { Candidate, Evaluation, PlacementRegion, Progress, Search, Task } from './taskModel';

export function rotated(p: Candidate['changes']['placements'][number]) {
  return p.from_deg != null && p.to_deg != null && p.from_deg !== p.to_deg;
}

export function nextAction(action: string) {
  return (
    (
      {
        try_routing: t('尝试不同的布线路径', 'Try alternate routing'),
        try_layout: t('尝试移动器件并重布', 'Try another placement and reroute'),
        try_alternative: t('尝试其他方案', 'Try a distinct approach'),
        review: t('评审候选方案', 'Review candidates'),
        adopt: t('核对推荐方案', 'Check the recommendation'),
        keep_baseline: t('保留原板', 'Keep the original board'),
        restart: t('按当前板图重新创建任务', 'Start over from the current board'),
        sync_requirements: t(
          '核对工程硬约束，同步后重建任务',
          'Reconcile project requirements and restart the task',
        ),
        confirm_requirements: t(
          '结束试算，确认需求后重建任务',
          'End the trial, confirm requirements and start a new task',
        ),
        review_simulation: t('复核仿真工况', 'Review simulation case'),
        review_reference_plane: t('检查参考平面', 'Check reference plane'),
        explore_placement_and_routing: t('调整布局与布线', 'Try new placement and routing'),
        restore_connectivity: t('修复连接', 'Restore connectivity'),
        repair_pours: t(
          '结束任务，修复覆铜后重新创建任务',
          'End the task, correct the pours and start a new task',
        ),
        repair_drc: t('修复 DRC 错误', 'Resolve DRC errors'),
        reroute: t('重布', 'Reroute'),
        review_pair_geometry: t('检查差分对几何形状', 'Check pair geometry'),
        repair_candidate: t('修复上个方案的错误', 'Fix the previous candidate'),
      } as Record<string, string>
    )[action] ?? action
  );
}

function RegionReport({
  regions,
  candidate,
}: {
  regions: PlacementRegion[];
  candidate?: Candidate;
}) {
  const moved = new Set(candidate?.changes.placements.map((p) => p.reference));
  const matches = regions.map((region) => region.members.filter((name) => moved.has(name)));
  return (
    <details className="dt-regions">
      <summary>
        {t('全局布局', 'Global placement')} · {t('识别功能区', 'Regions found')} {regions.length}
        {candidate && (
          <>
            {' '}
            · {candidate.id} {t('涉及区域', 'regions changed')}{' '}
            {matches.filter((m) => m.length).length}
            {' · '}
            {t('调整器件', 'Parts changed')} {moved.size}
            {' · '}
            {t('旋转器件', 'Parts rotated')} {candidate.changes.placements.filter(rotated).length}
          </>
        )}
      </summary>
      <div className="table-scroll">
        <table>
          <thead>
            <tr>
              <th>{t('功能区', 'Region')}</th>
              <th>{t('可移动器件', 'Movable parts')}</th>
              <th>{t('本区固定器件', 'Fixed for region')}</th>
              <th>{t('关联信号', 'Signals')}</th>
              <th>{t('差分联动器件', 'Paired parts')}</th>
              <th>{t('备选布局', 'Alternatives')}</th>
              {candidate && (
                <th>
                  {candidate.id} {t('调整器件', 'changed parts')}
                </th>
              )}
            </tr>
          </thead>
          <tbody>
            {regions.map((region, i) => (
              <tr key={i}>
                <th scope="row">{i + 1}</th>
                <td>{region.members.join(', ')}</td>
                <td>{region.anchors.join(', ') || '—'}</td>
                <td>{region.nets.join(', ') || '—'}</td>
                <td>{region.paired.join(', ') || '—'}</td>
                <td>{region.alternatives}</td>
                {candidate && (
                  <td className={matches[i].length ? 'dt-moved' : ''}>
                    {matches[i].join(', ') || '—'}
                  </td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <small>
        {t(
          '备选布局仅用于规划。实际重布和验收结果见方案对比。',
          'Alternatives are placement plans. See the comparison for actual routes and checks.',
        )}
      </small>
    </details>
  );
}

function SearchReport({ search }: { search: Search }) {
  const reasons: Record<string, string> = {
    satisfied: t('达到验收目标，提前停止', 'Stopped after meeting the targets'),
    warning: t('探索已停止，警告待复核', 'Search stopped · Review warnings'),
    step_limit: t('本批试算完成', 'Batch complete'),
    budget_exhausted: t('试算预算已用完', 'Trial budget reached'),
    no_more_candidates: t('当前范围内暂无更多候选', 'No further candidates in scope'),
    repair_pours: nextAction('repair_pours'),
    paused: t('已暂停探索', 'Search paused'),
  };
  return (
    <details className="dt-report" open={!search.recorded}>
      <summary>
        {reasons[search.stop_reason] ?? search.stop_reason} · {t('尝试', 'Attempts')}{' '}
        {search.attempted} · {t('新增方案', 'New candidates')} {search.recorded}
      </summary>
      {!!search.strategies.length && (
        <p>
          {t('尝试策略', 'Strategies')}　{search.strategies.map(simulationText).join(', ')}
        </p>
      )}
      {!!search.ranked_nets?.length && (
        <p>
          {t('网络探索顺序', 'Net priority')}　{search.ranked_nets.join(', ')}
        </p>
      )}
      {!!search.frozen_nets?.length && (
        <p>
          {t('常规重布跳过的网络', 'Nets skipped by the general router')}　
          {search.frozen_nets.join(', ')}
        </p>
      )}
      {!!search.inferred_pairs?.length && (
        <p>
          {t('本任务自动识别的差分对', 'Pairs inferred for this task')}　
          {search.inferred_pairs.map((p) => p.positive + ' / ' + p.negative).join(', ')}
        </p>
      )}
      {!!search.skipped.length && (
        <ul>
          {search.skipped.map((reason, i) => (
            <li key={i}>{simulationText(reason)}</li>
          ))}
        </ul>
      )}
    </details>
  );
}

function Findings({
  evaluation,
  title,
  open,
}: {
  evaluation: Evaluation;
  title: string;
  open: boolean;
}) {
  if (!evaluation.hotspots.length) return null;
  return (
    <details open={open}>
      <summary>
        {title} ({evaluation.hotspots.length})
        {evaluation.acceptance?.satisfied &&
          t(' · 不阻止本次验收', ' · Advisory for this evaluation')}
      </summary>
      <ul>
        {evaluation.hotspots.map((item, i) => (
          <li key={i}>
            {(item.affected_nets?.length ? item.affected_nets : item.nets)?.join(' / ')}　
            {!evaluation.acceptance?.satisfied && nextAction(item.action)} <code>{item.code}</code>{' '}
            {simulationText(item.message)}
          </li>
        ))}
      </ul>
    </details>
  );
}

function ReviewBasis({ task, candidate }: { task: Task; candidate?: Candidate }) {
  const e = candidate?.evaluation ?? task.baseline;
  const previous = candidate ? task.candidates[task.candidates.indexOf(candidate) - 1] : undefined;
  const before = previous?.evaluation ?? task.baseline;
  const reasons = [...(e.acceptance?.blockers ?? []), ...(e.acceptance?.reasons ?? [])];
  const changes =
    candidate && !e.simulation?.inferred
      ? e.simulation?.cases.flatMap((c) => {
          const original = before.simulation?.cases.find((a) => a.name === c.name);
          return c.metrics.flatMap((metric) => {
            const from = original?.metrics.find((a) => a.key === metric.key);
            if (
              !from ||
              from.status === metric.status ||
              !Number.isFinite(from.value) ||
              !Number.isFinite(metric.value)
            )
              return [];
            return [
              <p key={JSON.stringify([c.name, metric.key])}>
                {c.name} · {metricTitle(metric.key)}　{previous?.id ?? t('原板', 'Baseline')}{' '}
                <b data-result={from.status}>
                  {reading(from)} {from.unit}
                </b>
                {' → '}
                {candidate.id}{' '}
                <b data-result={metric.status}>
                  {reading(metric)} {metric.unit}
                </b>
                {'　/　'}
                {t('目标', 'Target')} {metric.target} {metric.unit} · {t('上限', 'Limit')}{' '}
                {metric.limit} {metric.unit}
              </p>,
            ];
          });
        })
      : undefined;
  if (!reasons.length && !changes?.length) return null;
  return (
    <section className="dt-basis">
      <h3>
        <Icon name="ui/crosshair" />
        {t('验收依据', 'Assessment basis')}
      </h3>
      {changes}
      {reasons.map((line, i) => (
        <p key={i} data-result={e.copper_pour?.blockers.includes(line) ? 'failed' : undefined}>
          {simulationText(line)}
        </p>
      ))}
    </section>
  );
}

export function TaskHistory({
  task,
  candidate,
  progress,
  onPours,
}: {
  task: Task;
  candidate?: Candidate;
  progress?: Progress;
  onPours?: () => void;
}) {
  const { guidance } = task;
  const regions = task.search?.regions;
  return (
    <div className="dt-log">
      <h3>
        <Icon name="ui/clock-3" />
        {t('探索记录', 'Search log')}
      </h3>
      <table>
        <thead>
          <tr>
            <th>{t('范围', 'Scope')}</th>
            <th>{t('试算摘要', 'Trial summary')}</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <th>{t('任务目标', 'Objective')}</th>
            <td>
              {simulationText(task.objective)} · r{task.revision}
            </td>
          </tr>
          <tr>
            <th>{t('试算进度', 'Progress')}</th>
            <td>
              {t('有效方案', 'Valid candidates')} {task.valid_candidates} ({t('至少', 'Minimum')}{' '}
              {task.policy.min_candidates}) · {t('剩余试算', 'Remaining trials')}{' '}
              {task.remaining_budget}/{task.policy.max_iterations}
            </td>
          </tr>
          <tr>
            <th>{t('可移动器件', 'Movable parts')}</th>
            <td>{task.policy.movable.join('　/　') || t('无', 'None')}</td>
          </tr>
          <tr>
            <th>{t('可重布网络', 'Routable nets')}</th>
            <td>
              {task.policy.nets?.join('　/　') || t('全部可布信号网', 'All eligible signal nets')}
            </td>
          </tr>
          <tr>
            <th>{t('保护范围', 'Protected')}</th>
            <td>
              {task.policy.power_distribution
                ? t(
                    '仅授权按电源规划调整供电。地层和锁定对象受保护。',
                    'Supply edits follow power planning permissions. Ground layers and locked objects remain protected.',
                  )
                : t(
                    '已有电源线、地线和锁定对象保持原位。',
                    'Existing power and ground traces and locked objects stay fixed.',
                  )}
              {task.policy.follow_power_taps &&
                !!task.policy.movable.length &&
                t(
                  '允许支接器件沿供电干线移动或用同宽支线接回原干线。',
                  ' Supply taps may slide along the original trace or reconnect with a branch of the same width.',
                )}
              {task.policy.follow_ground_pours &&
                !!task.policy.movable.length &&
                t(
                  '仅靠同层铺铜接地的表贴焊盘可随器件移动。',
                  ' Surface pads grounded only by a same-layer pour can move with their parts.',
                )}
            </td>
          </tr>
        </tbody>
      </table>
      <ReviewBasis task={task} candidate={candidate} />
      {!!regions?.length && <RegionReport regions={regions} candidate={candidate} />}
      {onPours && (
        <button
          className="dt-e-note dt-repair-link"
          aria-label={t('查看覆铜验收', 'Review pours')}
          onClick={onPours}
        >
          <Icon name="ui/circle-x" size={16} />
          {nextAction('repair_pours')}
          <strong>{t('查看覆铜验收', 'Review pours')}</strong>
        </button>
      )}
      {!progress && task.search && <SearchReport search={task.search} />}
      {guidance && (!!guidance.nets.length || !!guidance.errors.length) && (
        <details open={task.stage === 'explore'}>
          <summary>
            {t('探索建议', 'Exploration guidance')}
            {guidance.based_on && ' · ' + guidance.based_on} · {nextAction(guidance.action)}
          </summary>
          <p>
            {[
              guidance.movable.join(', '),
              guidance.nets.join(', '),
              guidance.reasons.map(simulationText).join(', '),
            ]
              .filter(Boolean)
              .join(' · ')}
          </p>
          {!!guidance.errors.length && (
            <ul>
              {guidance.errors.map((error, i) => (
                <li key={i}>{simulationText(error.message)}</li>
              ))}
            </ul>
          )}
        </details>
      )}
      <Findings
        title={
          task.baseline.acceptance?.satisfied
            ? t('原板几何提示', 'Baseline geometry notes')
            : t('原板待优化项', 'Baseline findings')
        }
        evaluation={task.baseline}
        open={!candidate}
      />
      {candidate && (
        <Findings
          title={t('候选待复核项', 'Candidate findings')}
          evaluation={candidate.evaluation}
          open={!candidate.comparison.eligible}
        />
      )}
      {task.stage === 'explore' && !task.next_actions.includes('repair_pours') && (
        <p>
          {t(
            '可继续自主探索，或由附着到此工作区的 Agent 提交候选方案。关闭窗口后可从设计菜单继续查看。',
            'Continue exploring or have an attached agent submit trials. Reopen from Design to check progress.',
          )}
        </p>
      )}
    </div>
  );
}
