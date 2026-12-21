import { useId, useState } from 'react';
import type { PairEvaluation } from './TaskPairs';
import './TaskEvidence.css';
import { t } from './i18n';
import { simulationText } from './simulationText';
import {
  SignalDetails,
  type Receiver,
  type SignalEvidence,
  receiverLabel,
  receiverMinimum,
  siAction,
  siLabel,
  siModel,
  worstSignal,
} from './SignalIntegrity';
import type { CopperPolicy } from './TaskCopper';
import type { PourEvidence } from './TaskPourEvidence';
import { Icon } from './shared';
import type { TaskCriteria } from './TaskCriteria';

type CaseStatus = 'satisfied' | 'failed' | 'margin' | 'unknown';
type Decision = CaseStatus | 'warning';
type Metric = {
  key: string;
  value: number;
  target: number;
  limit: number;
  unit: string;
  status: CaseStatus;
};
type Scenario = SignalEvidence & {
  name: string;
  mode: string;
  status: CaseStatus;
  decision?: Decision;
  metrics: Metric[];
  error?: string;
  coverage_complete?: boolean;
  unmodeled?: unknown[];
};
type Component = {
  weight?: number;
  key: string;
  label: string;
  score: number;
  samples: number;
  basis?: string;
};
export type TaskAssessment = Partial<PairEvaluation> & {
  copper_pour?: PourEvidence;
  routing_groups?: {
    name: string;
    status: string;
    skew_nm?: number;
    delay_spread_ps?: number;
    errors: string[];
  }[];
  decoupling?: {
    pad: string;
    capacitor: string;
    status: string;
    loop_nm?: number;
    reason?: string;
  }[];
  valid?: boolean;
  fully_connected?: boolean;
  simulation?: {
    status: CaseStatus | 'not_configured';
    decision?: Decision | 'not_configured';
    inferred: boolean;
    cases: Scenario[];
    inputs?: unknown[];
    error?: string;
  };
  aesthetics?: { score: number; assessed?: boolean; components: Component[] };
  acceptance?: {
    status: Decision | 'improve' | 'unverified';
    satisfied: boolean;
    physical?: boolean;
    geometric_pairs?: string[];
    reasons: string[];
    blockers: string[];
  };
};

function status(value?: string) {
  switch (value) {
    case 'satisfied':
      return t('达标', 'Met');
    case 'warning':
      return t('警告', 'Warning');
    case 'failed':
      return t('未通过', 'Failed');
    case 'margin':
      return t('余量不足', 'Margin shortfall');
    case 'unknown':
      return t('无法判定', 'Unknown');
    case 'improve':
      return t('外观待优化', 'Refine appearance');
    case 'unverified':
      return t('未验证', 'Unverified');
    case 'not_configured':
      return t('未配置', 'Not configured');
    default:
      return '—';
  }
}
function score(value?: number) {
  return value == null ? '—' : (value / 100).toFixed(2);
}
export function appearance(e: TaskAssessment) {
  return e.aesthetics?.assessed === false ? t('无样本', 'No samples') : score(e.aesthetics?.score);
}

export function AssessmentCells({ evaluation: e }: { evaluation: TaskAssessment }) {
  return (
    <>
      <td data-result={e.acceptance?.status}>{status(e.acceptance?.status)}</td>
      <td>{appearance(e)}</td>
    </>
  );
}

export function metricTitle(key: string) {
  switch (key) {
    case 'overshoot_pct':
      return t('过冲', 'Overshoot');
    case 'skew_ps':
      return t('偏斜', 'Skew');
    case 'drop_mv':
      return t('压降', 'Drop');
    case 'field_ut':
      return t('磁场', 'Field');
    case 'temp_c':
      return t('板温', 'Temperature');
    default:
      return key;
  }
}

type EvidenceProps = {
  baseline: TaskAssessment;
  candidate?: { id: string; evaluation: TaskAssessment };
  policy: Partial<TaskCriteria> & { aesthetic_tolerance?: number; copper_pour?: CopperPolicy };
  view: 'acceptance' | 'looks';
  onNavigate: (to: 'looks' | 'pairs' | 'pours') => void;
};

export function reading(m: Metric) {
  if (!Number.isFinite(m.value)) return '—';
  const digits = m.key === 'overshoot_pct' ? (Math.abs(m.value) < 0.001 ? 6 : 5) : 3;
  const rounded = m.value.toFixed(digits);
  // Tiny nonzero measurements and differences just over a threshold must stay visible.
  if (
    (m.value !== 0 && Number(rounded) === 0) ||
    [m.target, m.limit].some((limit) => m.value > limit !== Number(rounded) > limit)
  )
    return String(m.value);
  return rounded;
}

function Reading({
  m,
  c,
  index,
  count,
}: {
  m?: Metric;
  c?: Scenario;
  index: number;
  count: number;
}) {
  if (!c?.metrics.length && index) return null;
  return (
    <td
      rowSpan={c?.metrics.length ? 1 : count}
      data-result={
        m?.status === 'failed' && c?.decision === 'warning' ? 'warning' : (m?.status ?? c?.status)
      }
      title={c?.verdict && [siLabel(c), siModel(c)].join(' · ')}
    >
      {m ? <span title={String(m.value)}>{reading(m)}</span> : '—'}
      {c?.error && <div>{simulationText(c.error)}</div>}
      {c?.coverage_complete === false && (
        <div>{t('有未建模的热源', 'Incomplete thermal coverage')}</div>
      )}
    </td>
  );
}

function ReceiverRow({
  original,
  next,
  comparing,
}: {
  original?: Receiver | null;
  next?: Receiver | null;
  comparing: boolean;
}) {
  const model = original ?? next;
  if (!model) return null;
  const current = comparing ? next : original;
  const clock = model.role === 'clock';
  const cell = (input?: Receiver | null) => (
    <td data-si={input?.status}>{clock ? (input?.rising_edges ?? '—') : receiverMinimum(input)}</td>
  );
  return (
    <tr className={current?.status === 'ERROR' ? 'dt-highlight' : ''}>
      <th scope="row">{model.to_pad}</th>
      <td>
        {clock ? t('接收上升沿', 'Rising edges') : t('窗口最低电压 (V)', 'Window minimum (V)')}
      </td>
      {cell(original)}
      {comparing && cell(next)}
      <td>{clock ? '1' : '≥ ' + model.vih_v}</td>
      <td>—</td>
      <td data-si={current?.status} title={simulationText(current?.reasons?.[0])}>
        {current ? receiverLabel(current.status) : '—'}
        {(current?.status === 'ERROR' || current?.status === 'UNKNOWN') &&
          t(' · 阻断验收', ' · Block')}
      </td>
    </tr>
  );
}

function MetricResult({
  scenario,
  actual,
  inferred,
}: {
  scenario?: Scenario;
  actual?: CaseStatus;
  inferred?: boolean;
}) {
  const receiver = scenario?.verdict?.receiver;
  // A valid overshoot reading must stay distinct from a failed sampling window.
  if (
    actual === 'satisfied' &&
    (receiver?.status === 'ERROR' ||
      receiver?.status === 'UNKNOWN' ||
      scenario?.metrics.some((m) => m.status !== 'satisfied'))
  )
    return <td>{t('限值内', 'Within limits')}</td>;
  const action = !inferred && scenario && siAction(scenario);
  const warning = scenario?.decision === 'warning';
  const prefix = action || (warning && status('warning'));
  const result = action && scenario?.action === 'block' ? 'failed' : warning ? 'warning' : actual;
  const value =
    actual === 'failed'
      ? t('超限', 'Over limit')
      : actual === 'margin'
        ? t('余量不足', 'Margin low')
        : '';
  return (
    <td data-result={result}>{[prefix, value].filter(Boolean).join(' · ') || status(actual)}</td>
  );
}

function Comparison({ baseline, candidate }: Pick<EvidenceProps, 'baseline' | 'candidate'>) {
  const left = baseline.simulation?.cases ?? [];
  const right = candidate?.evaluation.simulation?.cases ?? [];
  const names = new Set([...left, ...right].map((c) => c.name));
  // Inferred names include both nets and both endpoints. Show the endpoint
  // pair on separate lines and keep the full name on the header and tooltip.
  const inferred = baseline.simulation?.inferred;

  return (
    <div className="dt-e-table">
      <table className="dt-readings" aria-label={t('仿真工况对比', 'Simulation comparison')}>
        <colgroup>
          <col style={{ width: candidate ? '13%' : '16%' }} />
          <col style={{ width: candidate ? '19%' : '23%' }} />
          <col style={{ width: candidate ? '16%' : '17%' }} />
          {candidate && <col style={{ width: '15%' }} />}
          <col style={{ width: candidate ? '12%' : '14%' }} />
          <col style={{ width: candidate ? '12%' : '14%' }} />
          <col />
        </colgroup>
        <thead>
          <tr>
            <th>{t('工况', 'Case')}</th>
            <th>{t('指标', 'Metric')}</th>
            <th>{t('原板', 'Original')}</th>
            {candidate && <th>{candidate.id}</th>}
            <th>{t('目标', 'Target')}</th>
            <th>{t('上限', 'Limit')}</th>
            <th>{t('状态', 'Status')}</th>
          </tr>
        </thead>
        {[...names].map((name) => {
          const base = left.find((c) => c.name === name),
            next = right.find((c) => c.name === name);
          const ends = inferred ? name.split(' · ').at(-1)?.split(' → ') : undefined;
          const keys = new Set(
            [...(base?.metrics ?? []), ...(next?.metrics ?? [])].map((m) => m.key),
          );
          if (!keys.size) keys.add('');
          return (
            <tbody key={name} aria-label={name}>
              {[...keys]
                .sort((a, b) => Number(b === 'skew_ps') - Number(a === 'skew_ps'))
                .map((key, index) => {
                  const a = base?.metrics.find((m) => m.key === key),
                    b = next?.metrics.find((m) => m.key === key);
                  const m = a ?? b;
                  const scenario = candidate ? next : base;
                  const actual = (candidate ? b : a)?.status ?? scenario?.status;
                  const highlighted = a?.status === 'failed' || b?.status === 'failed';
                  return (
                    <tr key={key} className={highlighted ? 'dt-highlight' : ''}>
                      <th
                        scope="row"
                        aria-label={name}
                        title={name + ' · ' + (base ?? next)?.mode.toUpperCase()}
                      >
                        {ends?.length === 2 && keys.size === 2
                          ? (index ? '→ ' : '') + ends[index]
                          : index
                            ? ''
                            : name}
                      </th>
                      <td>{m ? metricTitle(key) + ' (' + m.unit + ')' : '—'}</td>
                      <Reading m={a} c={base} index={index} count={keys.size} />
                      {candidate && <Reading m={b} c={next} index={index} count={keys.size} />}
                      <td>{m?.target ?? '—'}</td>
                      <td>{m?.limit ?? '—'}</td>
                      <MetricResult scenario={scenario} actual={actual} inferred={inferred} />
                    </tr>
                  );
                })}
              <ReceiverRow
                original={base?.verdict?.receiver}
                next={next?.verdict?.receiver}
                comparing={!!candidate}
              />
            </tbody>
          );
        })}
      </table>
    </div>
  );
}

function Appearance({
  baseline,
  candidate,
  policy,
}: Pick<EvidenceProps, 'baseline' | 'candidate' | 'policy'>) {
  const before = baseline.aesthetics?.components ?? [],
    after = candidate?.evaluation.aesthetics?.components ?? [];
  const all = new Set([...before, ...after].map((c) => c.key));
  const target = policy.aesthetic_target,
    tolerance = policy.aesthetic_tolerance;
  const a = baseline.aesthetics,
    b = candidate?.evaluation.aesthetics;
  const close =
    a &&
    b &&
    a.assessed !== false &&
    b.assessed !== false &&
    tolerance != null &&
    Math.abs(a.score - b.score) <= 100 * tolerance;
  const current = candidate ? b : a;
  const reached =
    current && current.assessed !== false && target != null && current.score >= target * 100;
  return (
    <section className="dt-assessment dt-looks">
      <div className="dt-e-heading">
        <h3>
          <i className="dt-e-grid" aria-hidden="true" />
          {t('外观评分 · 原板', 'Appearance · Original')}
          {candidate && t(' 与 ', ' and ') + candidate.id}
        </h3>
        <strong data-result={reached ? 'satisfied' : undefined}>
          {appearance(baseline)}
          {candidate && ' → ' + appearance(candidate.evaluation)}　 /　 {t('目标', 'Goal')}{' '}
          {target ?? '—'}
        </strong>
      </div>
      {!!all.size ? (
        <div className="dt-e-table">
          <table aria-label={t('外观分项对比', 'Appearance comparison')}>
            <colgroup>
              <col style={{ width: '32.5%' }} />
              <col style={{ width: '17%' }} />
              <col style={{ width: '17%' }} />
              <col />
              {candidate && <col />}
            </colgroup>
            <thead>
              <tr>
                <th>{t('评价项', 'Criterion')}</th>
                <th>{t('样本', 'Samples')}</th>
                <th>{t('权重', 'Weight')}</th>
                <th>{t('原板', 'Original')}</th>
                {candidate && <th>{candidate.id}</th>}
              </tr>
            </thead>
            <tbody>
              {[...all].map((key) => {
                const old = before.find((c) => c.key === key),
                  next = after.find((c) => c.key === key);
                const entry = (next ?? old)!;
                return (
                  <tr key={key}>
                    <th scope="row" title={simulationText(entry.basis)}>
                      {simulationText(entry.label)}
                    </th>
                    <td
                      title={
                        candidate
                          ? t('原板样本', 'Original samples') + ' ' + (old?.samples ?? '—')
                          : undefined
                      }
                    >
                      {(candidate ? next : old)?.samples ?? '—'}
                    </td>
                    <td>{entry.weight ?? '—'}</td>
                    <td>{score(old?.score)}</td>
                    {candidate && (
                      <td
                        data-result={
                          !old || !next || old.score === next.score
                            ? undefined
                            : next.score > old.score
                              ? 'satisfied'
                              : 'margin'
                        }
                      >
                        {score(next?.score)}
                      </td>
                    )}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      ) : (
        <p>{t('缺少可评价的布局样本', 'No layout samples to score')}</p>
      )}
      <p className="dt-looks-help">
        {baseline.acceptance?.status === 'improve' &&
          t('原板外观待优化。', 'The original appearance is below target. ')}
        {close &&
          t(
            '评分差异不超过 ' + tolerance + ' 分，按持平处理。',
            'Scores within ' +
              tolerance +
              (tolerance === 1 ? ' point' : ' points') +
              ' are treated as tied. ',
          )}
        {!!all.size &&
          !all.has('spacing') &&
          t('同类器件等距缺少样本，不计分。', 'Spacing was excluded due to insufficient samples.')}
      </p>
    </section>
  );
}

function caseNote(warnings: NonNullable<TaskAssessment['diagnostics']>) {
  const unmatched = warnings.filter((w) => w.code === 'PAIR_UNCOUPLED').length;
  const gaps = warnings.filter((w) => w.code === 'RETURN_PATH').length;
  const other = warnings.length - unmatched - gaps;
  return (
    [
      unmatched && t(unmatched + ' 条未耦合提示', unmatched + ' coupling'),
      gaps && t(gaps + ' 条参考铜提示', gaps + ' return-path'),
      other && t(other + ' 条其他提示', other + ' other'),
    ]
      .filter(Boolean)
      .join(t('与', ' and ')) +
    t('仍需复核。', warnings.length === 1 ? ' advisory remains.' : ' advisories remain.')
  );
}

function EngineeringStatus({ status }: { status: string }) {
  if (status === 'pass') return <td data-result="satisfied">{t('通过', 'Passed')}</td>;
  if (status === 'fail') return <td data-result="failed">{t('未通过', 'Failed')}</td>;
  return <td data-result="unknown">{t('未测量', 'Unmeasured')}</td>;
}

function EngineeringEvidence({ current }: { current: TaskAssessment }) {
  const groups = current.routing_groups;
  const bypass = current.decoupling;
  if (!groups?.length && !bypass?.length) return null;
  return (
    <details className="dt-case-json dt-engineering">
      <summary>{t('布线组与去耦回路', 'Routing groups and bypass loops')}</summary>
      {!!groups?.length && (
        <div className="dt-e-table">
          <table aria-label={t('布线组', 'Routing groups')}>
            <thead>
              <tr>
                <th>{t('布线组', 'Routing group')}</th>
                <th>{t('长度差', 'Skew')} (mm)</th>
                <th>{t('时延差', 'Delay spread')} (ps)</th>
                <th>{t('状态', 'Status')}</th>
                <th>{t('检查说明', 'Findings')}</th>
              </tr>
            </thead>
            <tbody>
              {groups.map((g) => (
                <tr key={g.name}>
                  <th scope="row">{g.name}</th>
                  <td>{g.skew_nm == null ? '—' : g.skew_nm / 1e6}</td>
                  <td>{g.delay_spread_ps?.toFixed(2) ?? '—'}</td>
                  <EngineeringStatus status={g.status} />
                  <td>
                    {g.errors.length
                      ? g.errors.map((error, i) => <div key={i}>{simulationText(error)}</div>)
                      : '—'}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {!!bypass?.length && (
        <div className="dt-e-table">
          <table aria-label={t('去耦回路', 'Bypass loops')}>
            <thead>
              <tr>
                <th>{t('供电焊盘', 'Supply pad')}</th>
                <th>{t('去耦电容', 'Capacitor')}</th>
                <th>{t('回路', 'Loop')} (mm)</th>
                <th>{t('状态', 'Status')}</th>
                <th>{t('检查说明', 'Findings')}</th>
              </tr>
            </thead>
            <tbody>
              {bypass.map((c) => (
                <tr key={JSON.stringify([c.pad, c.capacitor])}>
                  <th scope="row">{c.pad}</th>
                  <td>{c.capacitor}</td>
                  <td>{c.loop_nm == null ? '—' : c.loop_nm / 1e6}</td>
                  <EngineeringStatus status={c.status} />
                  <td>{c.reason ? simulationText(c.reason) : '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </details>
  );
}

export function TaskAcceptance({ baseline, candidate, policy, view, onNavigate }: EvidenceProps) {
  const id = useId();
  const [show, setShow] = useState(false);
  if (view === 'looks')
    return <Appearance baseline={baseline} candidate={candidate} policy={policy} />;
  const current = candidate?.evaluation ?? baseline;
  const sim = current.simulation;
  const inferred = sim?.inferred;
  const inputs = inferred ? sim?.inputs : policy.simulations;
  const cases = sim?.cases ?? [];
  const decision = sim?.decision ?? sim?.status;
  const met = cases.filter((c) => (c.decision ?? c.status) === 'satisfied').length;
  const reviews = cases.filter((c) => c.decision === 'warning' || c.action === 'block');
  const first = worstSignal([{ paths: reviews }]);
  const override = first?.action === 'block' && first.verdict?.action !== 'block';
  const over = first?.metrics.find((m) => (override ? m.value > m.target : m.status === 'failed'));
  const model = first && siModel(first);
  const warnings =
    current.diagnostics?.filter((d) => d.severity === 'warning' && d.pair != null) ?? [];
  const acceptance = current.acceptance;
  const pours = policy.copper_pour?.required ? policy.copper_pour : undefined;
  const blockers =
    acceptance?.blockers.filter(
      (line) => !pours || !current.copper_pour?.blockers.includes(line),
    ) ?? [];
  const physical =
    acceptance?.physical ??
    (current.valid && current.fully_connected && current.pair_checks_complete);
  const kept = !candidate && acceptance?.satisfied && policy.goal === 'sufficient';
  const hasCases = !!(cases.length || baseline.simulation?.cases.length);
  const showGaps = !!policy.simulations?.length && !!acceptance?.geometric_pairs?.length;
  const geometry = !!current.pair_analysis?.length;
  const note = t(
    '结果仅覆盖所列工况，模型筛查不能代替工程签核。',
    'Results cover only these cases. Screening does not replace engineering sign-off.',
  );
  return (
    <section className="dt-assessment dt-accept" data-auto={inferred || undefined}>
      {inferred && (
        <div className="dt-e-note dt-decision" data-tone="warn">
          <span>
            {t('自动差分预检 · 仅供参考。', 'Automatic differential check · advisory. ')}
            {t(
              '已识别 ' + cases.length + ' 组端点，负载和限值未验证。',
              cases.length +
                (cases.length === 1 ? ' endpoint group' : ' endpoint groups') +
                ' detected. Loads and limits are unverified.',
            )}
          </span>
        </div>
      )}
      {!inferred && first && (
        <div
          className="dt-e-note dt-decision"
          data-tone={first.action === 'block' ? 'block' : 'warn'}
        >
          <span>
            {first.name} · {siLabel(first)}
            {over && (
              <>
                {' · '}
                {metricTitle(over.key)} {reading(over)} {over.unit} &gt;{' '}
                {override ? over.target : over.limit} {over.unit}
              </>
            )}
            {model && ' · ' + model}
            {first.verdict?.receiver?.reasons?.[0] &&
              ' · ' + simulationText(first.verdict.receiver.reasons[0])}
            {reviews.length > 1 &&
              t(` · 共 ${reviews.length} 项待复核`, ` · Review ${reviews.length} cases`)}
          </span>
        </div>
      )}
      <div className="dt-e-stats">
        <div>
          <span>{t('板图检查', 'Board checks')}</span>
          <strong data-result={physical == null ? 'unknown' : physical ? 'satisfied' : 'failed'}>
            {physical == null ? '—' : physical ? t('通过', 'Passed') : t('未通过', 'Failed')}
          </strong>
        </div>
        <div>
          <span>{inferred ? t('自动预检', 'Screening') : t('仿真工况', 'Simulation')}</span>
          <strong data-result={decision}>{cases.length ? met + ' / ' + cases.length : '—'}</strong>
          {candidate && <small>{status(decision)}</small>}
        </div>
        <button onClick={() => onNavigate('looks')}>
          <span>{t('外观评分', 'Appearance')}</span>
          <strong>{appearance(current)}</strong>
          {candidate && (
            <small>
              {t('目标', 'Goal')} {policy.aesthetic_target ?? '—'}
            </small>
          )}
        </button>
        <button disabled={!geometry} onClick={() => onNavigate('pairs')}>
          <span>{t('几何提示', 'Advisories')}</span>
          <strong data-result={warnings.length ? 'margin' : undefined}>
            {geometry ? warnings.length : '—'}
          </strong>
          {candidate && !!warnings.length && <small>{t('待复核', 'Review')}</small>}
        </button>
      </div>
      {(pours || !!current.routing_groups?.length || !!current.decoupling?.length) && (
        <div className="dt-e-reports">
          <EngineeringEvidence current={current} />
          {pours && (
            <button
              className="dt-pour-link"
              data-result={current.copper_pour?.passed ? 'satisfied' : 'failed'}
              onClick={() => onNavigate('pours')}
            >
              <Icon name={current.copper_pour?.passed ? 'ui/circle-check' : 'ui/circle-x'} />
              {current.copper_pour?.passed
                ? t('覆铜通过', 'Pours passed')
                : current.copper_pour
                  ? t('覆铜未通过', 'Pours failed')
                  : t('覆铜未验证', 'Pours unverified')}
              {' · '}
              {current.copper_pour?.layers.filter((layer) => layer.passed).length ?? '—'} /{' '}
              {Object.keys(pours.layers).length} {t('层', 'layers')}
              <Icon name="ui/chevron-right" size={14} />
            </button>
          )}
        </div>
      )}
      <div className="dt-e-heading">
        <h3>
          <i className="dt-e-pulse" aria-hidden="true" />
          {inferred
            ? t('自动差分预检', 'Automatic differential checks')
            : t('仿真工况', 'Simulation cases')}
        </h3>
        {!!inputs?.length && (
          <button aria-expanded={show} aria-controls={id} onClick={() => setShow(!show)}>
            {t('端点与模型参数', 'Endpoints and model parameters')}
          </button>
        )}
      </div>
      {!!inputs?.length && (
        <div hidden={!show} id={id} className="dt-e-params">
          {show && cases.map((c) => <SignalDetails key={c.name} label={c.name} data={c} />)}
          <label>
            {t(
              '工况数组 · 可复制到新任务的高级参数，使用前请复核',
              'Case array · Copy to a new task’s advanced parameters and verify before use',
            )}
            <textarea
              readOnly
              rows={9}
              onFocus={(e) => e.target.select()}
              value={JSON.stringify(inputs, null, 2)}
            />
          </label>
        </div>
      )}
      {hasCases && <Comparison baseline={baseline} candidate={candidate} />}
      {!show && !inferred && first && (
        <div className="dt-si-evidence">
          <SignalDetails key={first.name} data={first} label={first.name} open />
        </div>
      )}
      {hasCases && (
        <p className="dt-screening">
          {first &&
            !inferred &&
            t(
              '仅提示时保留走线，建议优化时比较候选。警告保留原始读数，不计入达标工况。',
              'Keep routing for review-only cases. Compare alternatives for optimization. Warnings retain the readings and do not count as met.',
            )}{' '}
          {note}
        </p>
      )}
      {sim?.error && <p role="alert">{simulationText(sim.error)}</p>}
      {!!blockers.length && (
        <p role={!physical ? 'alert' : undefined} data-result={acceptance?.status}>
          {blockers.map(simulationText).join(' · ')}
        </p>
      )}
      {showGaps && (
        <p>
          {t(
            '以下差分对无指定端点仿真，沿用几何评审',
            'Differential pairs evaluated geometrically without explicit SI endpoints',
          )}{' '}
          · {acceptance?.geometric_pairs?.join(', ')}
        </p>
      )}
      {!hasCases && (
        <div className="dt-e-note dt-decision">
          <i className="dt-e-pulse" aria-hidden="true" />
          {t(
            '尚未配置仿真工况，仅能比较几何方案。',
            'No explicit cases. Only geometry can be compared.',
          )}
        </div>
      )}
      {kept ? (
        <div className="dt-e-note" data-tone="good">
          {t(
            '已满足目标，原板保持不变。',
            'Original board meets all configured targets. No changes proposed.',
          )}
        </div>
      ) : (
        geometry &&
        !!warnings.length &&
        !inferred && (
          <button className="dt-e-note" data-tone="warn" onClick={() => onNavigate('pairs')}>
            <span>{caseNote(warnings)}</span>
            <strong>{t('查看差分与回流', 'Review pairs')}</strong>
          </button>
        )
      )}
      {!acceptance?.satisfied &&
        acceptance?.reasons.map((reason, i) =>
          (inferred && reason.startsWith('自动差分预检')) ||
          (!hasCases && reason.startsWith('尚未配置仿真工况')) ? null : (
            <p key={i}>{simulationText(reason)}</p>
          ),
        )}
    </section>
  );
}
