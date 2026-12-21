import { useEffect, useRef, useState } from 'react';
import { t } from './i18n';
import { type Doc, MM } from './model';
import { PairDetails } from './PairDetails';
import { pairColumns, pairTotal, pairValue, type PairView } from './pairMetrics';
import { Icon } from './shared';
import { simulationText } from './simulationText';
import { appearance, AssessmentCells, TaskAcceptance } from './TaskAcceptance';
import { TaskHistory, nextAction, rotated } from './TaskHistory';
import {
  candidateName,
  type Candidate,
  type Evaluation,
  type Progress,
  type Task,
} from './taskModel';
import { pairWarnings, TaskPairs } from './TaskPairs';
import { TaskPreview } from './TaskPreview';
import { PowerReview, PowerOutline } from './TaskPowerReview';
import { TaskPourEvidence } from './TaskPourEvidence';
import { BriefEvidence } from './TaskBrief';

function mm(n?: number) {
  return n == null ? '—' : (n / MM).toFixed(n > 0 && n < 500 ? 6 : 3);
}

type View = 'power' | 'acceptance' | 'pours' | 'routes' | 'pairs' | 'looks' | 'comparison' | 'log';

function verdict(e: Evaluation) {
  const status = e.acceptance?.status;
  if (status === 'warning') return t('警告', 'Warning');
  if (!e.valid || !e.fully_connected || !e.pair_checks_complete || e.acceptance?.physical === false)
    return t('未通过', 'Failed');
  if (status === 'failed')
    return (e.simulation?.decision ?? e.simulation?.status) === 'failed' &&
      !e.simulation?.cases.some((c) => c.verdict?.receiver?.status === 'ERROR')
      ? t('超限', 'Over limit')
      : t('未通过', 'Failed');
  if (status === 'margin') return t('余量不足', 'Low margin');
  if (status === 'improve') return t('外观待优化', 'Refine appearance');
  if (status === 'unknown') return t('无法判定', 'Unknown');
  if (status === 'unverified') return t('未验证', 'Unverified');
  return status === 'satisfied' ? t('达标', 'Met') : t('待评估', 'Pending');
}

function CandidateList({
  task,
  candidate,
  setSelected,
  exploring,
  stale,
}: {
  task: Task;
  candidate?: Candidate;
  setSelected: (id: string) => void;
  exploring: boolean;
  stale: boolean;
}) {
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const selected = list.current?.querySelector('[aria-pressed="true"]');
    if (selected) selected.scrollIntoView({ block: 'nearest' });
  }, [candidate?.id, task.candidates.length]);
  const stopped = task.search?.stop_reason;
  const done = task.stage === 'satisfied' || stopped === 'satisfied';
  const repair = !stale && task.next_actions.includes('repair_pours');
  const status = exploring
    ? t('正在探索', 'Exploring')
    : repair
      ? t('探索未开始', 'Search not started')
      : stopped === 'paused'
        ? t('已暂停探索', 'Paused')
        : done
          ? t('达标后提前停止', 'Targets met')
          : t('有效方案', 'Valid candidates') + ' ' + task.valid_candidates;
  function item(c?: Candidate) {
    const e = c?.evaluation ?? task.baseline;
    const recommended =
      c && !stale && c.id === task.recommended_id && e.acceptance?.status !== 'warning';
    const title = c ? candidateName(task, c) : t('原板', 'Baseline');
    return (
      <button
        key={c?.id ?? 'base'}
        aria-label={title}
        title={title}
        aria-pressed={candidate === c}
        onClick={() => setSelected(c?.id ?? 'baseline')}
      >
        <b>{c?.id ?? title}</b>
        <span data-result={recommended ? 'recommended' : e.acceptance?.status}>
          {recommended ? t('推荐', 'Recommended') : verdict(e)}
        </span>
      </button>
    );
  }
  return (
    <aside className="dt-rail dt-candidates">
      <strong>
        {t('方案', 'Designs')}
        <span>
          {task.candidates.length} / {task.policy.max_iterations}
        </span>
      </strong>
      <div className="dt-bar">
        <div
          style={{ width: 100 * (1 - task.remaining_budget / task.policy.max_iterations) + '%' }}
        />
      </div>
      <div className="dt-list" ref={list}>
        {item()}
        {task.candidates.map(item)}
      </div>
      <section className="dt-footnote">
        <b data-result={repair ? 'failed' : done ? 'satisfied' : undefined}>
          <Icon name={repair ? 'ui/circle-x' : done ? 'ui/circle-check' : 'ui/clock-3'} size={15} />
          {status}
        </b>
        {task.stage === 'warning'
          ? task.next_actions.map(nextAction).join(' · ')
          : t('剩余', 'Remaining') + ' ' + task.remaining_budget + ' ' + t('次试算', 'trials')}
      </section>
    </aside>
  );
}

export function SearchSummary({ task, progress }: { task?: Task; progress: Progress }) {
  return (
    <div className="dt-search" role="status">
      <h3>
        <Icon name="ui/zap" />
        {t('正在探索', 'Exploring')} · {progress.current} / {progress.total}
        <small>
          {t('已记录', 'Recorded')} {task?.candidates.length ?? 0}
        </small>
      </h3>
      <div className="dt-bar">
        <div style={{ width: (100 * (progress.current - 1)) / progress.total + '%' }} />
      </div>
      <p>
        {progress.stopping
          ? t('本次试算结束后暂停', 'Pausing after this trial')
          : t(
              '正在副本上重布并检查候选。暂停会在本次试算结束后生效。',
              'Routing and checking a copy. A pause takes effect after this trial.',
            )}
      </p>
      {!!task?.candidates.length && (
        <table>
          <thead>
            <tr>
              <th>{t('方案', 'Design')}</th>
              <th>{t('策略', 'Strategy')}</th>
              <th>{t('硬性检查', 'Checks')}</th>
              <th>{t('验收', 'Criteria')}</th>
              <th>{t('外观', 'Appearance')}</th>
            </tr>
          </thead>
          <tbody>
            {task.candidates.map((c) => (
              <tr key={c.id}>
                <th>{c.id}</th>
                <td>{simulationText(c.name)}</td>
                <td>
                  {(c.evaluation.acceptance?.physical ?? c.evaluation.valid)
                    ? t('通过', 'Passed')
                    : t('未通过', 'Failed')}
                </td>
                <AssessmentCells evaluation={c.evaluation} />
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

function RouteSummary({ baseline, candidate }: { baseline: Evaluation; candidate: Candidate }) {
  const after = candidate.evaluation;
  const distance = pairColumns('returns').find((c) => c.maximum);
  const maxDistance = (e: Evaluation) =>
    distance && e.pair_checks_complete ? pairTotal(e.pair_analysis, distance) : undefined;
  const beforeMax = maxDistance(baseline),
    afterMax = maxDistance(after);
  function delta(metric: 'track_length_nm' | 'via_count' | 'bend_count') {
    const change = after.metrics[metric] - baseline.metrics[metric];
    return (
      (change > 0 ? '+' : change < 0 ? '−' : '') +
      (metric === 'track_length_nm' ? mm(Math.abs(change)) + ' mm' : Math.abs(change))
    );
  }
  return (
    <>
      <p>
        <b>
          {t('走线总长', 'Trace length')} {delta('track_length_nm')}　·　{t('折点', 'Bends')}{' '}
          {delta('bend_count')}　·　{t('过孔', 'Vias')} {delta('via_count')}
        </b>
      </p>
      {(beforeMax != null || afterMax != null) && (
        <p>
          {t('最远参考孔中心距', 'Maximum reference hole distance')}　
          {pairValue(beforeMax, false, afterMax)} → {pairValue(afterMax, false, beforeMax)} mm
        </p>
      )}
    </>
  );
}

export function TaskResults({
  doc,
  task,
  candidate,
  progress,
  stale,
  setSelected,
}: {
  doc: Doc;
  task: Task;
  candidate?: Candidate;
  progress?: Progress;
  stale: boolean;
  setSelected: (id: string) => void;
}) {
  const pours = task.policy.copper_pour?.required ? task.policy.copper_pour : undefined;
  const power = task.policy.power_distribution;
  const repairPours = pours && !stale && task.next_actions.includes('repair_pours');
  // Keep an explicit reviewer selection. Otherwise show blockers before supply evidence.
  const [selectedTab, setTab] = useState<View>();
  let defaultTab: View = 'acceptance';
  if (!progress && pours) defaultTab = 'pours';
  if (!progress && power && !repairPours) defaultTab = 'power';
  const tab = selectedTab ?? defaultTab;
  const [view, setView] = useState<PairView | 'all' | 'full'>('all');
  const matrix = useRef<HTMLDivElement>(null);
  const active = candidate?.evaluation ?? task.baseline;
  const tabs: [View, string][] = [
    ['acceptance', t('验收结果', 'Acceptance')],
    ['routes', t('走线与布局', 'Routing & layout')],
    ['pairs', t('差分与回流', 'Pairs & return')],
    ['looks', t('外观', 'Appearance')],
    ['comparison', t('方案对比', 'Compare')],
    ['log', t('探索记录', 'Search log')],
  ];
  if (pours) tabs.splice(1, 0, ['pours', t('覆铜验收', 'Pours')]);
  if (power) tabs.splice(1, 0, ['power', t('供电方案', 'Power')]);
  useEffect(() => {
    // Keep the recommendation in the comparison viewport without scrolling
    // the dialog away from a region report the reviewer has opened.
    const list = matrix.current;
    const selected = list?.querySelector('tr.dt-selected');
    if (!list || !selected) return;
    const head = list.querySelector('thead')?.getBoundingClientRect().height ?? 0;
    const row = selected.getBoundingClientRect();
    const top = row.top - list.getBoundingClientRect().top;
    if (top < head) list.scrollTop += top - head;
    else if (top + row.height > list.clientHeight)
      list.scrollTop += top + row.height - list.clientHeight;
  }, [candidate?.id, task.candidates.length, view, tab]);
  const cols: [keyof Evaluation['metrics'], string][] = [
    ['track_length_nm', t('走线总长', 'Trace length')],
    ['detour_nm', t('绕行', 'Detour')],
    ['via_count', t('过孔', 'Vias')],
    ['bend_count', t('转角', 'Bends')],
  ];
  const pairs = task.baseline.pair_analysis;
  const allNets = [task.baseline, ...task.candidates.map((c) => c.evaluation)].flatMap((e) =>
    e.pair_analysis.flatMap((pair) => pair.nets),
  );
  const showRegions = allNets.some((net) => net.uncoupled_by_region_nm);
  const showReturns = allNets.some((net) => net.return_topology);
  const metrics = view === 'regions' || view === 'returns' ? pairColumns(view) : undefined;

  if (pairs.some((pair) => pair.nets?.some((n) => n.uncoupled_nm != null)))
    cols.push(['uncoupled_nm', t('未耦合', 'Uncoupled')]);
  if (pairs.some((pair) => pair.nets?.some((n) => n.unreferenced_nm != null)))
    cols.push(['unreferenced_nm', t('参考缺口', 'Reference gap')]);
  if (pairs.length) cols.push(['length_delta_nm', t('铜长差', 'Copper mismatch')]);
  const overview = view === 'all';
  const visibleCols = overview
    ? cols.filter(([key]) =>
        ['track_length_nm', 'via_count', 'bend_count', 'uncoupled_nm'].includes(key),
      )
    : cols;
  const labels: Record<string, string> = {
    ...Object.fromEntries(cols),
    CONNECTIVITY: t('连通性', 'Connectivity'),
    PAIR_COVERAGE: t('差分对检查', 'Pair checks'),
    MISSING: t('缺失', 'Missing'),
    trunk_nm: t('主干未耦合', 'Uncoupled trunk'),
    exposed_uncoupled_nm: t('焊盘外未耦合', 'Uncoupled outside pads'),
    plane_gap_nm: t('平面缺口', 'Plane gap'),
    unknown_gap_nm: t('未判定缺口', 'Unknown gap'),
    unbridged_count: t('未跨接换层点', 'Unbridged transitions'),
    unknown_count: t('未判定换层点', 'Unknown transitions'),
    max_bridge_distance_nm: t('最大参考孔中心距', 'Max reference hole distance'),
    incomplete_count: t('回流拓扑不完整', 'Incomplete return topology'),
  };
  const describe = (items: string[]) =>
    items
      .map((item) => {
        // Pair and net identifiers can themselves contain colons.
        const missing = item.startsWith('MISSING:');
        const key = missing ? item.slice('MISSING:'.length) : item;
        const metric = key.slice(key.lastIndexOf(':') + 1);
        const pair = pairs.find((p) => key.startsWith(p.name + ':'));
        const net = pair && key.slice(pair.name.length + 1, key.lastIndexOf(':'));
        return [
          missing && labels.MISSING,
          pair?.name,
          net,
          Object.hasOwn(labels, metric) ? labels[metric] : simulationText(metric),
        ]
          .filter(Boolean)
          .join(' · ');
      })
      .join(', ');
  const regions = task.search?.regions;
  function cells(e: Evaluation, changed = 0) {
    const passed =
      e.acceptance?.physical ?? (e.valid && e.fully_connected && e.pair_checks_complete);
    return (
      <>
        <td className={passed ? 'dt-passed' : 'dt-failed'}>
          {passed ? t('通过', 'Pass') : t('未通过', 'Failed')}
        </td>
        {task.policy.copper_pour?.required && (
          <td data-result={e.copper_pour?.passed ? 'satisfied' : 'failed'}>
            {e.copper_pour?.passed ? t('通过', 'Pass') : t('未通过', 'Failed')}
          </td>
        )}
        {!!pairs.length && <td>{pairWarnings(e).length}</td>}
        {!overview && !!regions?.length && <td>{changed}</td>}
        {task.baseline.acceptance &&
          (overview ? (
            <>
              <td data-result={e.acceptance?.status}>{verdict(e)}</td>
              <td>{appearance(e)}</td>
            </>
          ) : (
            <AssessmentCells evaluation={e} />
          ))}
        {metrics
          ? metrics.map((column) => (
              <td key={column.title}>
                {e.pair_checks_complete
                  ? pairValue(pairTotal(e.pair_analysis, column), column.count)
                  : '—'}
              </td>
            ))
          : visibleCols.map(([k]) => (
              <td key={k}>
                {!e.pair_checks_complete &&
                ['uncoupled_nm', 'unreferenced_nm', 'length_delta_nm'].includes(k)
                  ? '—'
                  : k.endsWith('_nm')
                    ? mm(e.metrics[k])
                    : e.metrics[k]}
              </td>
            ))}
      </>
    );
  }
  const staleWarning = stale && (
    <div className="dt-note dt-expired" role="alert">
      <Icon name="ui/triangle-alert" />
      {task.revision === doc.revision
        ? t('原板已变更', 'Baseline changed')
        : t('原板已从', 'Baseline changed from') +
          ' r' +
          task.revision +
          ' ' +
          t('变更至', 'to') +
          ' r' +
          doc.revision}
      {t(
        '。当前结果仅供查看，请结束任务后重新评估。',
        '. Results are read-only. End this task before reassessing.',
      )}
    </div>
  );
  const tabsView = (
    <div role="tablist" aria-label={t('审阅内容', 'Review sections')} className="dt-tabs">
      {tabs.map(([key, label], i) => (
        <button
          key={key}
          role="tab"
          id={'dt-' + key}
          aria-selected={tab === key}
          tabIndex={tab === key ? 0 : -1}
          aria-controls="dt-view"
          onClick={() => setTab(key)}
          onKeyDown={(event) => {
            const next =
              event.key === 'ArrowRight'
                ? i + 1
                : event.key === 'ArrowLeft'
                  ? i - 1
                  : event.key === 'Home'
                    ? 0
                    : event.key === 'End'
                      ? tabs.length - 1
                      : null;
            if (next == null) return;
            event.preventDefault();
            const to = tabs[(next + tabs.length) % tabs.length][0];
            setTab(to);
            document.getElementById('dt-' + to)?.focus();
          }}
        >
          {label}
        </button>
      ))}
    </div>
  );
  return (
    <>
      <CandidateList
        task={task}
        candidate={candidate}
        setSelected={setSelected}
        exploring={!!progress}
        stale={stale}
      />
      <section className="dt-review">
        <header>
          <div>
            <h3 title={candidate?.name ?? task.objective}>
              {candidate ? (
                <>
                  {candidate.id}　{simulationText(candidate.name)}
                </>
              ) : (
                t('原板', 'Baseline') + '　' + simulationText(task.objective)
              )}
            </h3>
            <p>
              {candidate
                ? [
                    candidate.changes.power?.length
                      ? t('电源规划', 'Power planning')
                      : candidate.kind === 'layout'
                        ? t('布局与布线', 'Placement and routing')
                        : t('仅重布', 'Routing only'),
                    candidate.changes.nets.join(', '),
                    candidate.moved.length + ' ' + t('个器件移动', 'parts moved'),
                  ]
                    .filter(Boolean)
                    .join('　/　')
                : task.stage === 'satisfied'
                  ? t('原板已达标，无需修改', 'Baseline meets the targets. No changes needed.')
                  : t('原板', 'Baseline') + ' r' + task.revision}
            </p>
          </div>
          <b data-result={stale ? 'failed' : active.acceptance?.status}>
            <Icon
              name={
                stale || active.acceptance?.status === 'failed'
                  ? 'ui/circle-x'
                  : active.acceptance?.satisfied
                    ? 'ui/circle-check'
                    : 'ui/circle-alert'
              }
              size={15}
            />
            {stale ? t('已过期', 'Outdated') : verdict(active)}
          </b>
        </header>
        {tabsView}
        <div
          className="dt-pane"
          id="dt-view"
          key={tab}
          role="tabpanel"
          aria-labelledby={'dt-' + tab}
        >
          {staleWarning}
          {tab === 'acceptance' && progress && <SearchSummary task={task} progress={progress} />}
          {((tab === 'acceptance' && !progress) || tab === 'looks') && (
            <>
              {tab === 'acceptance' &&
                task.stage === 'explore' &&
                !stale &&
                !!task.next_actions.length && (
                  <div className="dt-note">
                    <Icon name="ui/arrow-right" />
                    {task.next_actions.map(nextAction).join(' · ')}
                  </div>
                )}
              {tab === 'acceptance' && task.policy.brief && (
                <BriefEvidence brief={task.policy.brief} review={active.requirements} />
              )}
              <TaskAcceptance
                baseline={task.baseline}
                candidate={candidate}
                policy={task.policy}
                view={tab}
                onNavigate={setTab}
              />
            </>
          )}
          {tab === 'power' && <PowerReview task={task} candidate={candidate} />}
          {tab === 'pours' && pours && (
            <TaskPourEvidence
              policy={pours}
              original={task.baseline.copper_pour}
              candidate={candidate}
              onHistory={repairPours ? () => setTab('log') : undefined}
            />
          )}
          {tab === 'log' && (
            <TaskHistory
              task={task}
              candidate={candidate}
              progress={progress}
              onPours={repairPours ? () => setTab('pours') : undefined}
            />
          )}
          {tab === 'comparison' && (
            <>
              <div className="dt-comparison">
                <h3>
                  <Icon name="ui/table-2" />
                  {t('方案对比', 'Compare')} <small>{t('长度单位 mm', 'Lengths in mm')}</small>
                </h3>
                <label>
                  {t('对比指标', 'Compare metrics')}
                  <select value={view} onChange={(e) => setView(e.target.value as typeof view)}>
                    <option value="all">{t('整体', 'Overview')}</option>
                    <option value="full">{t('全部指标', 'All metrics')}</option>
                    {showRegions && (
                      <option value="regions">{t('未耦合分区', 'Uncoupled by region')}</option>
                    )}
                    {showReturns && (
                      <option value="returns">{t('回流拓扑', 'Return topology')}</option>
                    )}
                  </select>
                </label>
              </div>
              <div data-overview={overview} className="dt-matrix" ref={matrix}>
                <table>
                  <thead>
                    <tr>
                      <th>{t('方案', 'Design')}</th>
                      <th
                        title={t(
                          'DRC、连通性与任务要求的差分约束',
                          'DRC, connectivity and required differential constraints',
                        )}
                      >
                        {t('硬性检查', 'Checks')}
                      </th>
                      {task.policy.copper_pour?.required && (
                        <th scope="col">{t('覆铜', 'Pours')}</th>
                      )}
                      {!!pairs.length && (
                        <th title={t('差分与回流警告', 'Pair and return warnings')}>
                          {t('提示', 'Notes')}
                        </th>
                      )}
                      {!overview && !!regions?.length && (
                        <th>{t('调整器件数', 'Parts changed')}</th>
                      )}
                      {task.baseline.acceptance && (
                        <>
                          <th>{t('验收', 'Result')}</th>
                          <th>{t('外观', 'Appearance')}</th>
                        </>
                      )}
                      {metrics
                        ? metrics.map(({ title }) => <th key={title}>{title}</th>)
                        : visibleCols.map(([k, title]) => <th key={k}>{title}</th>)}
                    </tr>
                  </thead>
                  <tbody>
                    <tr
                      className={candidate ? '' : 'dt-selected'}
                      onClick={() => setSelected('baseline')}
                    >
                      <th>
                        <button aria-pressed={!candidate}>{t('原板', 'Baseline')}</button>
                      </th>
                      {cells(task.baseline)}
                    </tr>
                    {task.candidates.map((c) => (
                      <tr
                        key={c.id}
                        className={candidate?.id === c.id ? 'dt-selected' : ''}
                        onClick={() => setSelected(c.id)}
                      >
                        <th>
                          <button
                            aria-label={candidateName(task, c)}
                            title={candidateName(task, c)}
                            aria-pressed={candidate?.id === c.id}
                          >
                            {c.id}
                          </button>
                          {!overview && !stale && c.id === task.recommended_id && (
                            <b>{t('推荐', 'Recommended')}</b>
                          )}
                          {!overview &&
                            !c.comparison.eligible &&
                            c.evaluation.valid &&
                            c.evaluation.fully_connected &&
                            c.evaluation.pair_checks_complete && (
                              <b className="dt-failed" title={describe(c.comparison.regressions)}>
                                {t('退化', 'Regression')}
                              </b>
                            )}
                        </th>
                        {cells(c.evaluation, c.changes.placements.length)}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              {!overview && pairs.length > 1 && (
                <small className="dt-matrix-note">
                  {view === 'returns'
                    ? t(
                        '最大中心距取各对中的最大值，其余指标合计',
                        'Maximum across pairs for center distance. Other metrics are totals.',
                      )
                    : t('差分指标为各对合计', 'Pair metrics are totals across all pairs')}
                </small>
              )}
            </>
          )}
          {tab === 'pairs' && (
            <>
              {!pairs.length && !candidate?.evaluation.pair_analysis.length && (
                <p className="empty">{t('未配置差分对。', 'No differential pairs configured.')}</p>
              )}
              <TaskPairs
                baseline={task.baseline}
                candidate={candidate}
                board={doc.data.rules?.differential_pairs?.map((p) => p.name) ?? []}
                additional={task.policy.differential_pairs?.map((p) => p.name) ?? []}
              />
              <PairDetails
                pairs={pairs}
                candidate={
                  candidate && { id: candidate.id, pairs: candidate.evaluation.pair_analysis }
                }
              />
            </>
          )}
          {tab === 'routes' && !candidate && (
            <p className="empty">
              {t(
                '选择候选方案以对比原板与变更。',
                'Select a candidate to compare it with the baseline.',
              )}
            </p>
          )}
          {tab === 'routes' && candidate && (
            <section className="dt-changes">
              {candidate.changes.power?.length ? (
                <PowerOutline changes={candidate.changes.power} />
              ) : (
                doc.revision === task.revision &&
                task.stage !== 'stale' && (
                  <TaskPreview
                    key={candidate.id}
                    candidateId={candidate.id}
                    cases={task.policy.simulations}
                    doc={doc}
                    taskId={task.task_id}
                    index={task.candidates.indexOf(candidate)}
                    name={candidate.name}
                    baseline={task.baseline}
                    evaluation={candidate.evaluation}
                  />
                )
              )}
              <div className="dt-summary">
                <RouteSummary baseline={task.baseline} candidate={candidate} />
                <details open={!!candidate.changes.placements.length}>
                  <summary>{t('变更与取舍', 'Changes and tradeoffs')}</summary>
                  <p>
                    {t('新增', 'Added')} {candidate.changes.added} · {t('修改', 'Changed')}{' '}
                    {candidate.changes.updated} · {t('移除', 'Removed')} {candidate.changes.removed}
                  </p>
                  <p>
                    {t('涉及网络', 'Affected nets')}　{candidate.changes.nets.join(', ')}
                  </p>
                  {candidate.changes.placements.map((p) => (
                    <div className="dt-placement" key={p.reference}>
                      {p.reference}　({p.from_nm.map(mm).join(', ')}) → (
                      {p.to_nm.map(mm).join(', ')}) mm
                      {' · '}
                      {t('位移', 'Moved')}{' '}
                      {mm(Math.hypot(p.to_nm[0] - p.from_nm[0], p.to_nm[1] - p.from_nm[1]))} mm
                      {rotated(p) && (
                        <strong>
                          {' '}
                          · {t('朝向', 'Orientation')} {p.from_deg}° → {p.to_deg}°
                        </strong>
                      )}
                    </div>
                  ))}
                  {!!candidate.comparison.regressions.length && (
                    <p>
                      {t('退化项', 'Regressions')}　{describe(candidate.comparison.regressions)}
                    </p>
                  )}
                  {!!candidate.comparison.tradeoffs.length && (
                    <p>
                      {t('取舍', 'Tradeoffs')}　{describe(candidate.comparison.tradeoffs)}
                    </p>
                  )}
                  {!!candidate.comparison.improvements.length && (
                    <p>
                      {t('改善项', 'Improvements')}　{describe(candidate.comparison.improvements)}
                    </p>
                  )}
                </details>
              </div>
            </section>
          )}
        </div>
      </section>
    </>
  );
}
