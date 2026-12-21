import { groundGrids, type GroundData } from './groundGrids';
import { simulationText } from './simulationText';
import {
  SignalDetails,
  type SignalEvidence,
  siLabel,
  siNumber,
  worstSignal,
} from './SignalIntegrity';
import { lazy, Suspense, useState, type ReactNode } from 'react';
import { t as tr } from './i18n';
import { request } from './bridge';
import type { Doc, Diagnostic } from './model';
import type { Sample } from './SimulationPanel';
const BoardCoverage = lazy(() => import('./BoardCoverage'));

const labelsEn: Record<string, string> = {
  通过: 'Passed',
  待复核: 'Review',
  异常: 'Failed',
  未覆盖: 'Untested',
  供电: 'Power',
  覆盖: 'Coverage',
  信号: 'Signals',
  回流: 'Return',
  磁场: 'Magnetic field',
  温升: 'Temperature',
};
const labelFor = (key: string) => tr(key, labelsEn[key]);
type Result = { passed: boolean; message?: string; assumptions?: string };
type Located = Pick<Diagnostic, 'object_id' | 'object_ids' | 'locations_nm'>;
type Trace = Located & {
  net: string;
  current_a: number;
  width_nm: number;
  required_width_nm: number;
  layer: string;
};
type Metric = {
  net: string;
  source: string;
  max_drop_mv: number;
  limit_mv: number;
  passed: boolean;
};
type Counts = { changes: number; bends: number; segments: number; vias: number };
type HeatCheck = {
  ground_required?: boolean;
  ground_passed?: boolean;
  ground_complete?: boolean;
  max_temp_c?: number;
  limit_c?: number;
  complete: boolean;
  electrothermal_passed: boolean;
  message?: string;
};
type Plan = {
  trial_fingerprint?: string;
  width_before?: Counts;
  width_after?: Counts;
  thermal_before?: HeatCheck;
  thermal_after?: HeatCheck;
  ready_to_apply?: boolean;
  drc_valid?: boolean;
  unconnected_count?: number;
  reference_changes: { net: string; before_nm: number; after_nm: number }[];
  ground_before: { max_drop_mv?: number; source?: string; message?: string };
  ground_after: { max_drop_mv?: number; source?: string; message?: string };
  changes: (Located & { net: string; old_nm: number; new_nm: number })[];
  reroute?: {
    net: string;
    accepted: boolean;
    reason?: string;
    added: unknown[];
    removed: string[];
  };
  remaining: Trace[];
  blocked: Record<string, string>;
  before: Metric[];
  after: Metric[];
  committed: boolean;
  revision: number;
  budget_exhausted: boolean;
};
const labels = { passed: '通过', review: '待复核', failed: '异常', untested: '未覆盖' };
type Net = {
  net: string;
  status: keyof typeof labels;
  models: string[];
  reasons: string[];
  pad_count: number;
  track_count: number;
  via_count: number;
};
type Signal = {
  net: string;
  source_assumed: boolean;
  from_pad: string;
  risks: string[];
  paths: (SignalEvidence & {
    to_pad: string;
    delay_ps: number;
    overshoot_pct: number;
    skew_ps: number;
    peak_ut: number;
    si_error?: string;
    emc_error?: string;
    si_passed: boolean;
    field_passed: boolean;
  })[];
};
export type BoardReport = {
  mode: 'board';
  document_id: string;
  revision: number;
  passed: boolean;
  complete: boolean;
  parameters: Record<string, unknown>;
  drc: { valid: boolean; unconnected_count: number; diagnostics: Diagnostic[] };
  coverage: {
    total: number;
    tested: number;
    counts: Record<keyof typeof labels, number>;
    nets: Net[];
    scope: string;
  };
  rails: Result & {
    scenarios: (Metric &
      Result & {
        total_current_a: number;
        origin: string;
        loads: { pad: string; current_a: number; drop_mv: number }[];
      })[];
    paths: { source: string; pad: string; copper_drop_sum_mv: number }[];
    tracks: Trace[];
    suggestions: Trace[];
    warnings: string[];
    unknown_pads: string[];
  };
  sweep: Result & {
    crosstalk_pairs: number;
    signal_nets: number;
    tested_paths: number;
    total_paths: number;
    nets: Signal[];
    notice: string[];
    combined?: Sample & { assumptions: string; loop_count: number; limit_ut: number };
    couplings: (Located & {
      a: string;
      b: string;
      gap_mm: number;
      length_mm: number;
      layer: string;
      crosstalk?: { model?: string; next_mv?: number; fext_mv?: number; error?: string };
    })[];
  };
  reference_gaps: (Located & {
    net: string;
    length_nm: number;
    reference_layer: string | null;
    plane_missing: boolean;
  })[];
  ground: Result & GroundData & {
    source: string;
    net: string;
    rows: number;
    cols: number;
    max_drop_mv: number;
    limit_mv: number;
    assumed: boolean;
    via_count: number;
    loads: { load: string; return_pad: string; current_a: number; drop_mv: number }[];
  };
  pdn: Result & {
    net: string;
    target_mohm: number;
    peak_hz: number;
    peak_mohm: number;
    ripple_mv: number;
    capacitors: unknown[];
    skipped: unknown[];
    bypass: (Located & {
      pad: string;
      capacitor_pad: string;
      route_mm: number;
      distance_mm: number;
      review: boolean;
    })[];
    dedicated_bypass?: BoardReport['pdn']['bypass'];
    frequency_hz: number[];
    z_mohm: number[];
    step: { time_us: number[]; droop_mv: number[]; peak_mv: number };
  };
  feedback: {
    iterations: { copper_temp_c: number; max_temp_c: number }[];
    enabled: boolean;
    converged: boolean;
    assumptions: string;
  };
  thermal: Result &
    Sample & {
      coverage: {
        modeled: number;
        footprints: number;
        unmodeled: string[];
        samples?: { reference: string; modeled: boolean; board_at_center_c: number }[];
      };
      transient?: { times_s: number[]; max_temp_c: number[]; temperatures_c: number[][] };
    };
};
export type ReviewProps = {
  doc: Doc;
  report: BoardReport;
  refresh: () => Promise<unknown>;
  locate: (d: Diagnostic, r: { revision: number; document_id: string }) => void;
  stale: boolean;
  initialPower?: boolean;
  powerNet?: string;
  rerun: (revision: number) => Promise<void>;
  setPlanning: (b: boolean) => void;
  map: (s: Sample, kind: 'thermal' | 'ground' | 'emc') => ReactNode;
};
function f(v?: number, d = 3) {
  return typeof v === 'number' && Number.isFinite(v) ? v.toFixed(d) : '—';
}
function Table({ head, children }: { head: string; children: ReactNode }) {
  return (
    <div className="br-table">
      <table>
        <thead>
          <tr>
            {head.split('|').map((k) => (
              <th key={k}>{k}</th>
            ))}
          </tr>
        </thead>
        <tbody>{children}</tbody>
      </table>
    </div>
  );
}
function Chart({
  x,
  y,
  limit,
  unit,
  log,
}: {
  x: number[];
  y: number[];
  limit: number;
  unit: string;
  log?: boolean;
}) {
  if (!x.length || x.length !== y.length) return null;
  const transform = (n: number) => (log ? Math.log10(n) : n);
  const start = transform(x[0]),
    span = transform(x[x.length - 1]) - start || 1;
  const low = y.reduce((m, v) => Math.min(m, v), 0),
    high = y.reduce((m, v) => Math.max(m, v), limit);
  const ordinate = (n: number) => 96 - (84 * (n - low)) / (high - low || 1);
  const points = y
    .map((v, i) => [20 + (transform(x[i]) - start) * 460, ordinate(v)].join(','))
    .join(' ');
  return (
    <svg viewBox="0 0 500 124" aria-label={unit} role="img">
      <rect x={20} y={8} width={460} height={90} fill="var(--panel)" />
      <path d={'M20 ' + ordinate(limit) + ' H480'} stroke="var(--warn)" strokeDasharray="4 3" />
      <polyline fill="none" stroke="var(--blue)" strokeWidth="2" points={points} />
      <text x={20} y={117}>
        {f(x[0], 2)}
      </text>
      <text x={250} y={117} textAnchor="middle">
        {unit}
      </text>
      <text x={480} y={117} textAnchor="end">
        {f(x[x.length - 1], 2)}
      </text>
    </svg>
  );
}
function PowerPlan({ ctx }: { ctx: ReviewProps }) {
  const { report: r, stale, refresh, rerun, setPlanning } = ctx;
  const [busy, setBusy] = useState(''),
    [error, setError] = useState(''),
    [plan, setPlan] = useState<Plan>(),
    [reroute, setReroute] = useState(false),
    [tighten, setTighten] = useState(!!ctx.initialPower),
    [width, setWidth] = useState(0.45);
  async function solve(preview: boolean) {
    if (preview) setPlan(undefined);
    setPlanning(true);
    setBusy(
      preview
        ? tr('正在复算候选路径…', 'Evaluating candidate paths…')
        : tr('正在校验并应用…', 'Validating and applying…'),
    );
    setError('');
    try {
      const res = await request<Plan>('board.optimize_power', {
        ...r.parameters,
        document_id: r.document_id,
        expected_revision: r.revision,
        preview,
        reroute,
        tighten_continuity: tighten,
        expected_fingerprint: preview ? undefined : plan?.trial_fingerprint,
        reroute_width_nm: Math.round(width * 1e6),
        copper_temp_c: tighten
          ? r.parameters.copper_temp_c
          : (r.feedback.iterations.at(-1)?.copper_temp_c ?? r.parameters.copper_temp_c),
      });
      if (preview) setPlan(res);
      else if (res.committed) {
        await refresh();
        await rerun(res.revision);
      } else setError(tr('未产生变更。', 'No changes.'));
    } catch (e) {
      setError(String(e));
    } finally {
      setPlanning(false);
      setBusy('');
    }
  }
  return (
    <div className="br-plan">
      <b>{tr('按工况优化供电', 'Optimize power for this case')}</b>
      <p>
        {tr(
          '先在副本中检查间距、连通和压降。应用会写入当前板图，可一次撤销。剩余建议需人工处理。',
          'Check clearance, connectivity and voltage drop on a copy. Applying changes updates the board in one undo step. Review any remaining suggestions.',
        )}
      </p>
      {ctx.powerNet && (
        <p>
          {tr('关注网络', 'Focused net')} <b>{ctx.powerNet}</b> ·{' '}
          {tr('优化范围包含本工况内所有供电网络。', 'Optimization covers every modeled rail.')}
        </p>
      )}
      <div className="br-actions">
        <label>
          <input
            type="checkbox"
            checked={tighten}
            disabled={!!busy}
            onChange={(e) => {
              setTighten(e.target.checked);
              setPlan(undefined);
              setError('');
            }}
          />
          {tr('减少宽度变化并复算温升', 'Reduce width changes and recompute temperature')}
        </label>
        <label>
          <input
            type="checkbox"
            checked={reroute}
            disabled={!!busy}
            onChange={(e) => {
              setReroute(e.target.checked);
              setPlan(undefined);
            }}
          />
          {tr('尝试重布压降超限最严重的电源', 'Reroute the rail with the largest excess drop')}
        </label>
        {reroute && (
          <label>
            {tr('起始宽度 mm', 'Initial width mm')}
            <input
              type="number"
              min=".025"
              max="10"
              step=".025"
              disabled={!!busy}
              value={Number.isFinite(width) ? width : ''}
              onChange={(e) => {
                setWidth(e.target.valueAsNumber);
                setPlan(undefined);
              }}
            />
          </label>
        )}
        <button
          disabled={stale || !!busy || (reroute && !(width >= 0.025 && width <= 10))}
          onClick={() => void solve(true)}
        >
          {tr('预览优化', 'Preview optimization')}
        </button>
      </div>
      {busy && <p>{busy}</p>}
      {error && <p className="fail">{simulationText(error)}</p>}
      {plan && (
        <>
          <p>
            {tr('加宽', 'Widened')} {plan.changes.length} {tr('段 · 受限', 'segments · Blocked')}{' '}
            {Object.keys(plan.blocked).length} {tr('段 · 余', 'segments · Remaining')}{' '}
            {plan.remaining.length} {tr('条建议', 'suggestions')}{' '}
            {plan.budget_exhausted && tr(' · 已达到本轮计算上限', '· Computation limit reached')}
          </p>
          {plan.reroute && (
            <p>
              {plan.reroute.net}{' '}
              {plan.reroute.accepted
                ? tr('替换 ', 'Replaced') +
                  plan.reroute.removed.length +
                  tr(' 个对象，生成 ', 'objects with') +
                  plan.reroute.added.length +
                  tr(' 个走线或过孔', 'traces or vias')
                : plan.reroute.reason}
            </p>
          )}
          <p
            className={
              (plan.ground_after.max_drop_mv ?? 0) > (plan.ground_before.max_drop_mv ?? 0)
                ? 'fail'
                : ''
            }
          >
            {tr('地回流', 'Ground return')} {plan.ground_before.source}　
            {simulationText(plan.ground_before.message) ||
              simulationText(plan.ground_after.message) ||
              f(plan.ground_before.max_drop_mv) + ' → ' + f(plan.ground_after.max_drop_mv) + ' mV'}
          </p>
          {plan.reference_changes.length > 0 && (
            <details open>
              <summary>
                {tr('参考铜层投影缺口变化', 'Change in reference plane gaps')}
              </summary>
              {plan.reference_changes.map((v) => (
                <p key={v.net} className={v.after_nm > v.before_nm ? 'fail' : 'ok'}>
                  {v.net}　{f(v.before_nm / 1e6)} → {f(v.after_nm / 1e6)} mm
                </p>
              ))}
            </details>
          )}
          {tighten && (
            <>
              <Table head={tr('供电网络|优化前|候选', 'Power networks|Original|Candidate')}>
                {(['changes', 'segments', 'bends', 'vias'] as const).map((key, index) => (
                  <tr key={key}>
                    <td>
                      {tr(
                        ['宽度变化', '线段', '拐角', '过孔'][index],
                        ['Width changes', 'Segments', 'Bends', 'Vias'][index],
                      )}
                    </td>
                    <td>{plan.width_before?.[key] ?? '—'}</td>
                    <td>{plan.width_after?.[key] ?? '—'}</td>
                  </tr>
                ))}
                <tr>
                  <td>{tr('板温峰值', 'Peak temperature')} °C</td>
                  <td>{f(plan.thermal_before?.max_temp_c)}</td>
                  <td>{f(plan.thermal_after?.max_temp_c)}</td>
                </tr>
              </Table>
              {plan.thermal_after?.ground_required &&
                (!plan.thermal_after.ground_passed || !plan.thermal_after.ground_complete) && (
                  <p className="fail">
                    {tr(
                      '地回流输入不完整或压降超限，请检查参考焊盘和回流负载。',
                      'Incomplete ground return or excessive drop. Check reference pads and return loads.',
                    )}
                  </p>
                )}
              {plan.thermal_after?.message && (
                <p className="fail">{simulationText(plan.thermal_after.message)}</p>
              )}
              {plan.ready_to_apply !== true && (
                <p className="fail">
                  {!plan.thermal_after?.complete
                    ? tr(
                        '未获得有效的温升结果，请检查热源、供电路径和仿真参数。',
                        'No valid thermal result. Check heat sources, power paths and simulation inputs.',
                      )
                    : tr(
                        '方案未通过供电、温升或连续性检查，不能应用。',
                        'Power, thermal or continuity checks prevent application.',
                      )}
                </p>
              )}
            </>
          )}
          <Table
            head={tr(
              '网络 / 源|原压降 mV|预计 mV|限值 mV',
              'Net / Source|Original mV|Candidate mV|Limit mV',
            )}
          >
            {plan.after.map((a, i) => (
              <tr key={i}>
                <td>
                  {a.net} · {a.source}
                </td>
                <td>{f(plan.before[i]?.max_drop_mv)}</td>
                <td className={a.passed ? 'ok' : 'fail'}>{f(a.max_drop_mv)}</td>
                <td>{f(a.limit_mv, 2)}</td>
              </tr>
            ))}
          </Table>
          <details>
            <summary>{tr('线宽与受限原因', 'Widths and blocking factors')}</summary>
            {plan.changes.map((v) => (
              <p key={v.object_id}>
                {v.net}　{f(v.old_nm / 1e6)} → {f(v.new_nm / 1e6)} mm
              </p>
            ))}
            {[...new Set(Object.values(plan.blocked))].map((reason) => (
              <p key={reason}>{simulationText(reason)}</p>
            ))}
          </details>
          <button
            className="primary"
            disabled={
              stale ||
              !!busy ||
              (tighten && plan.ready_to_apply !== true) ||
              (!plan.changes.length && !plan.reroute?.accepted)
            }
            onClick={() => void solve(false)}
          >
            {tr('应用并复算', 'Apply and recalculate')}
          </button>
        </>
      )}
    </div>
  );
}

export default function BoardReview(ctx: ReviewProps) {
  const { report: r, stale, locate, doc, map } = ctx;
  const [tab, select] = useState(ctx.initialPower ? '供电' : '覆盖'),
    [net, pick] = useState(''),
    [layer, setLayer] = useState(''),
    [frame, seek] = useState(-1);
  const { sweep: s, rails: p, pdn: z, ground: g, coverage: c, thermal: t } = r;
  const grids = groundGrids(g);
  const selected = grids.find((v) => v.layer === layer) ?? grids[0];
  const field = s.combined,
    trans = t.transient;
  const link = (row: Located, title: string) => (
    <button
      type="button"
      className="br-link"
      disabled={stale}
      onClick={() => locate({ code: 'BOARD_REVIEW', message: title, ...row }, r)}
    >
      {title}
    </button>
  );
  const failure = ({ message }: Result) =>
    message && <p className="fail">{simulationText(message)}</p>;
  const signal = worstSignal(s.nets);
  const badge = (result: Result) =>
    (result === s || result === r) && signal && signal.verdict?.level !== 'PASS' ? (
      <b data-si={signal.verdict?.level}>
        {!result.passed && tr('需复核 · ', 'Review needed · ')}
        {siLabel(signal)}
      </b>
    ) : (
      <b className={result.passed ? 'ok' : 'fail'}>
        {result.passed ? tr('筛查通过', 'Screen passed') : tr('需复核', 'Review needed')}
      </b>
    );
  return (
    <div className="sim-results board-review">
      <div className="sim-tabs">
        {['覆盖', '供电', '信号', '回流', 'PDN', '磁场', '温升'].map((k) => (
          <button key={k} aria-pressed={tab === k} onClick={() => select(k)}>
            {labelFor(k)}
          </button>
        ))}
      </div>
      {tab === '覆盖' && (
        <>
          <div className="sim-status">
            {badge(r)}
            <b>
              {tr('已计算', 'Analyzed')} {c.tested} / {c.total} {tr('网', 'nets')}
            </b>
            <span>
              {tr('异常', 'Failed')} {c.counts.failed} {tr('· 待复核', '· Review')}{' '}
              {c.counts.review} {tr('· 未覆盖', '· Untested')} {c.counts.untested}
            </span>
          </div>
          {field && !field.passed && (
            <p className="fail">
              {tr('同相合成场', 'In-phase field')} {f(field.peak_ut)} {tr('μT 超过', 'μT exceeds')}{' '}
              {f(field.limit_ut, 2)} μT
            </p>
          )}
          {[p, s, z, g, t].map(
            (v, i) =>
              !v.passed && (
                <p key={i} className="fail">
                  {
                    [
                      labelFor('供电'),
                      tr('信号及近场', 'Signals and near field'),
                      'PDN',
                      tr('地回流', 'Ground return'),
                      tr('温度', 'Temperature'),
                    ][i]
                  }
                  　
                  {simulationText(v.message) ||
                    (v === s && s.notice?.length
                      ? s.notice.map(simulationText).join(' · ')
                      : tr(
                          '部分项目未通过，详见分项结果',
                          'Review failed checks in the detailed results',
                        ))}
                </p>
              ),
          )}
          <p>
            DRC {r.drc.valid ? tr('无硬错误', 'no errors') : tr('有错误', 'errors')}{' '}
            {tr('· 飞线', '· Airwires')} {r.drc.unconnected_count}{' '}
            {tr('· 信号端点', '· Signal endpoints')} {s.tested_paths ?? 0} / {s.total_paths ?? 0}{' '}
            {tr('· 已录入功耗', '· Heat sources')} {t.coverage?.modeled ?? 0} /{' '}
            {t.coverage?.footprints ?? '—'} {tr('件', 'parts')}
          </p>
          {r.drc.diagnostics.map((d, i) => (
            <div key={i}>{link(d, simulationText(d.message) ?? d.message)}</div>
          ))}
          {!stale && (
            <Suspense fallback={<p>{tr('准备板图…', 'Preparing board…')}</p>}>
              <BoardCoverage doc={doc} nets={c.nets} selected={net} onSelect={pick} />
            </Suspense>
          )}
          <p>{simulationText(c.scope)}</p>
          <Table head={tr('网络|模型|状态|检查详情', 'Net|Models|Status|Details')}>
            {c.nets
              .filter((n) => !net || n.net === net)
              .map((n) => (
                <tr key={n.net}>
                  <td>
                    <button className="br-link" onClick={() => pick(net ? '' : n.net)}>
                      {n.net}
                    </button>
                  </td>
                  <td>{n.models.map(simulationText).join(' / ') || '—'}</td>
                  <td
                    className={n.status === 'failed' ? 'fail' : n.status === 'passed' ? 'ok' : ''}
                  >
                    {labelFor(labels[n.status])}
                  </td>
                  <td>
                    {n.reasons.map(simulationText).join(' · ') ||
                      n.pad_count +
                        tr(' 焊盘 / ', 'pads /') +
                        n.track_count +
                        tr(' 段 / ', 'segments /') +
                        n.via_count +
                        tr(' 孔', 'holes')}
                  </td>
                </tr>
              ))}
          </Table>
        </>
      )}
      {tab === '供电' &&
        (failure(p) || (
          <>
            <p>
              {badge(p)}　{p.scenarios.length} {tr('组供电工况 ·', 'rail cases ·')}{' '}
              {p.suggestions.length} {tr('条线宽建议', 'width suggestions')}
            </p>
            {p.unknown_pads.length > 0 && (
              <p className="fail">
                {tr('负载待确认', 'Unknown loads')}　{p.unknown_pads.join('、')}
              </p>
            )}
            <PowerPlan ctx={ctx} />
            <h4>{tr('各路独立供电', 'Individual power rails')}</h4>
            {p.scenarios.map((v, i) => (
              <details key={i} open={!!ctx.powerNet && v.net === ctx.powerNet}>
                <summary>
                  <span className={v.passed ? 'ok' : 'fail'}>
                    {f(v.max_drop_mv)} / {f(v.limit_mv, 1)} mV
                  </span>
                  　{v.net} · {v.source}{' '}
                  {v.origin === 'inferred' ? tr('（推断）', '(inferred)') : ''}　
                  {f(v.total_current_a * 1000, 1)} mA
                </summary>
                {failure(v) || (
                  <Table head={tr('负载|电流 mA|压降 mV', 'Load|Current mA|Drop mV')}>
                    {v.loads?.map((a) => (
                      <tr key={a.pad}>
                        <td>{a.pad}</td>
                        <td>{f(a.current_a * 1000, 1)}</td>
                        <td>{f(a.drop_mv)}</td>
                      </tr>
                    ))}
                  </Table>
                )}
              </details>
            ))}
            {p.paths.length > 0 && (
              <details>
                <summary>
                  {tr(
                    '跨电源链的铜压降之和（未计器件压降）',
                    'Cumulative copper drop across rails, excluding component drops',
                  )}
                </summary>
                <Table head={tr('输入|负载|铜压降 mV', 'Input|Load|Copper drop mV')}>
                  {p.paths.map((a, i) => (
                    <tr key={i}>
                      <td>{a.source}</td>
                      <td>{a.pad}</td>
                      <td>{f(a.copper_drop_sum_mv)}</td>
                    </tr>
                  ))}
                </Table>
              </details>
            )}
            {p.warnings.map((w, i) => (
              <p key={i}>{simulationText(w)}</p>
            ))}
            <h4>{tr('载流段与线宽', 'Current-carrying traces and widths')}</h4>
            <Table
              head={tr(
                '网络|层|峰值 mA|当前 mm|建议下限 mm',
                'Net|Layer|Peak mA|Current mm|Suggested min mm',
              )}
            >
              {[...p.tracks]
                .sort((a, b) => b.current_a - a.current_a)
                .map((a) => (
                  <tr key={a.object_id}>
                    <td>{link(a, a.net)}</td>
                    <td>{a.layer}</td>
                    <td>{f(a.current_a * 1000, 1)}</td>
                    <td>{f(a.width_nm / 1e6)}</td>
                    <td className={a.required_width_nm > a.width_nm ? 'fail' : ''}>
                      {f(a.required_width_nm / 1e6)}
                    </td>
                  </tr>
                ))}
            </Table>
          </>
        ))}
      {tab === '信号' &&
        (failure(s) || (
          <>
            <p>
              {badge(s)}　{s.signal_nets} {tr('个候选网络 · 已计算', 'candidate nets · Analyzed')}{' '}
              {s.tested_paths} / {s.total_paths} {tr('条路径', 'paths')}
            </p>
            <p>
              {s.assumptions &&
                tr(
                  s.assumptions,
                  'Signal paths use an inferred driver unless specified. Only selected endpoint pairs are differential. Extra branches are open or capacitively terminated. Adjacent traces use one equivalent parallel section with minimum gap and cumulative overlap. Crosstalk uses even/odd modes or a 2D matrix, global terminations and worst drive direction. Copper thickness, vias, other traces and simultaneous switching are omitted. Verify the assumed mirrored return and reference vias.',
                )}
            </p>
            {s.notice.map((n, i) => (
              <p key={i}>{n}</p>
            ))}
            <h4>
              {tr('邻线风险 · 已估算串扰', 'Crosstalk estimates')} {s.crosstalk_pairs} /{' '}
              {s.couplings.length} {tr('组', 'pairs')}
            </h4>
            <p>
              {tr(
                'NEXT 为近端串扰，FEXT 为远端串扰。非等宽线对显示两种激励方向中的较大值。空值表示缺少有效模型。',
                'NEXT and FEXT are near-end and far-end crosstalk. For unequal widths the table shows the larger result from both drive directions. Blank values indicate missing models.',
              )}
            </p>
            <Table
              head={tr(
                '网络|层|模型|间隙 mm|平行 mm|NEXT mV|FEXT mV',
                'Net|Layer|Model|Gap mm|Parallel mm|NEXT mV|FEXT mV',
              )}
            >
              {s.couplings.map((a, i) => (
                <tr key={i} title={a.crosstalk?.error}>
                  <td>{link(a, a.a + ' / ' + a.b)}</td>
                  <td>{a.layer}</td>
                  <td>
                    {a.crosstalk?.model === 'asymmetric_microstrip_mom'
                      ? tr('截面矩阵', 'Cross-section matrix')
                      : a.crosstalk?.model === 'symmetric_microstrip_modes'
                        ? tr('偶奇模', 'Even / odd modes')
                        : tr('待复核', 'Review')}
                  </td>
                  <td>{f(a.gap_mm)}</td>
                  <td>{f(a.length_mm)}</td>
                  <td>{f(a.crosstalk?.next_mv, 1)}</td>
                  <td>{f(a.crosstalk?.fext_mv, 1)}</td>
                </tr>
              ))}
            </Table>
            <h4>{tr('逐端点响应', 'Endpoint responses')}</h4>
            {s.nets.map((v) => (
              <details key={v.net}>
                <summary>
                  {v.net}　{v.from_pad} {v.source_assumed ? tr('（推断）', '(inferred)') : ''} ·{' '}
                  {v.paths.length} {tr('路', 'paths')}
                </summary>
                <p>{v.risks.map(simulationText).join(' · ')}</p>
                <Table
                  head={tr(
                    '终点|延迟 ps|过冲 %|偏斜 ps|近场 μT',
                    'Target|Delay ps|Overshoot %|Skew ps|Field μT',
                  )}
                >
                  {v.paths.map((a) => (
                    <tr key={a.to_pad}>
                      <td>{a.to_pad}</td>
                      <td>{a.si_error || f(a.delay_ps, 2)}</td>
                      <td
                        className={!a.verdict && !a.si_passed ? 'fail' : ''}
                        data-si={a.verdict?.overshoot_exceeded ? a.verdict.level : undefined}
                        title={a.verdict && siLabel(a)}
                      >
                        {siNumber(a.overshoot_pct)}
                      </td>
                      <td className={a.verdict?.skew_exceeded ? 'fail' : ''}>
                        {siNumber(a.skew_ps)}
                      </td>
                      <td className={a.field_passed ? '' : 'fail'}>
                        {a.emc_error || f(a.peak_ut)}
                      </td>
                    </tr>
                  ))}
                </Table>
                {v.paths.map((a) => (
                  <SignalDetails data={a} key={a.to_pad} label={a.to_pad} />
                ))}
              </details>
            ))}
          </>
        ))}
      {tab === '回流' && (
        <>
          {failure(g) || (
            <>
              <p>
                {badge(g)}　{g.net} · {g.source} · {g.via_count}{' '}
                {tr('个过孔 · 最大地压降', 'vias · Peak ground drop')} {f(g.max_drop_mv)} /{' '}
                {f(g.limit_mv)} mV
              </p>
              {selected ? (
                <>
                  <div className="br-actions">
                    <label>
                      {tr('回流铜层', 'Return layer')}
                      <select value={selected.layer} onChange={(e) => setLayer(e.target.value)}>
                        {grids.map((v) => (
                          <option key={v.layer} value={v.layer}>
                            {v.layer}
                            {v.z_nm !== undefined && ' · ' + f(v.z_nm / 1e6, 4) + ' mm'}
                          </option>
                        ))}
                      </select>
                    </label>
                    <small>
                      {tr('已连通', 'Reached')} {grids.length}
                      {g.copper_layers && ' / ' + g.copper_layers.length}
                      {tr(' 层', ' layers')}
                    </small>
                  </div>
                  {map(
                    { ...g, backend: 'cpu', active_mask: selected.mask, field_ut: selected.mv },
                    'ground',
                  )}
                </>
              ) : (
                <p className="fail">{tr('没有可显示的回流网格', 'No return grid available')}</p>
              )}
              {!!g.unreached_layers?.length && (
                <details>
                  <summary>
                    {tr('与回流源不连通的层', 'Layers disconnected from the return source')}
                    {' · '}{g.unreached_layers.length}
                  </summary>
                  <p>{g.unreached_layers.join(', ')}</p>
                </details>
              )}
              <p>
                {g.assumptions &&
                  tr(
                    g.assumptions,
                    'Each copper layer uses its own sheet resistance. Plated barrels connect only the layers they span. One load case and a uniform copper temperature are assumed. Returns default to nearby pins on each part. Sub-cell gaps or necks may be missed. Dynamic ground bounce is excluded.',
                  )}
              </p>
              <Table
                head={tr(
                  '负载|地脚|电流 mA|地压降 mV',
                  'Load|Ground pad|Current mA|Ground drop mV',
                )}
              >
                {g.loads.map((a, i) => (
                  <tr key={i}>
                    <td>{a.load}</td>
                    <td>{a.return_pad}</td>
                    <td>{f(a.current_a * 1000, 1)}</td>
                    <td>{f(a.drop_mv)}</td>
                  </tr>
                ))}
              </Table>
            </>
          )}
          <h4>
            {tr('参考铜层投影缺口 ·', 'Reference plane gaps ·')} {r.reference_gaps.length}{' '}
            {tr('段', 'segments')}
          </h4>
          <p>
            {tr(
              '将信号中心线投影到最近的已铺参考铜层检查。需另行复核同层地线、缝合孔和实际高频回路。',
              'Signal centerlines are projected onto the nearest filled reference layer. Check same-layer returns, stitching vias and actual high-frequency loops separately.',
            )}
          </p>
          <Table head={tr('网络|参考层|缺口 mm', 'Net|Reference layer|Gap mm')}>
            {[...r.reference_gaps]
              .sort((a, b) => b.length_nm - a.length_nm)
              .map((a, i) => (
                <tr key={i}>
                  <td>{link(a, a.net)}</td>
                  <td>{a.reference_layer ?? '—'}</td>
                  <td>
                    {f(a.length_nm / 1e6)}
                    {a.plane_missing && tr(' · 缺平面', '· Missing plane')}
                  </td>
                </tr>
              ))}
          </Table>
        </>
      )}

      {tab === 'PDN' &&
        (failure(z) || (
          <>
            <p>
              {badge(z)}　{z.net} {tr('· 已建模', '· Modeled')} {z.capacitors.length}{' '}
              {tr('个电容 · 跳过', 'capacitors · Skipped')} {z.skipped.length} {tr('个', 'parts')}
            </p>
            <p>
              {tr('阻抗峰值', 'Peak impedance')} {f(z.peak_mohm, 2)} mΩ @ {f(z.peak_hz / 1e6, 4)}{' '}
              {tr('MHz · 目标', 'MHz · Target')} {f(z.target_mohm, 2)} mΩ
            </p>
            <Chart
              log
              x={z.frequency_hz}
              y={z.z_mohm}
              limit={z.target_mohm}
              unit={tr('频率 Hz · 对数轴 / 阻抗 mΩ', 'Frequency Hz (log) / Impedance mΩ')}
            />
            <p>
              {tr('阶跃峰值', 'Peak step response')} {f(z.step.peak_mv)}{' '}
              {tr('mV · 允许纹波', 'mV · Ripple limit')} {f(z.ripple_mv, 1)}{' '}
              {tr('mV · 虚线为目标上限', 'mV · Dashed line shows the limit')}
            </p>
            <Chart
              x={z.step.time_us}
              y={z.step.droop_mv}
              limit={z.ripple_mv}
              unit={tr('时间 μs / 压降 mV', 'Time μs / Drop mV')}
            />
            <p>
              {z.assumptions &&
                tr(
                  z.assumptions,
                  'Lumped supply RL and parallel capacitor branches use nominal values and specified parasitics. Trace parasitics, DC bias, regulator dynamics and packaging are excluded. Supply-side copper paths to nearby capacitors are checked separately.',
                )}
            </p>
            <h4>{tr('去耦电容供电侧', 'Supply-side decoupling')}</h4>
            {!!z.dedicated_bypass?.length && (
              <p>
                {tr('含', 'Includes')} {z.dedicated_bypass.length}{' '}
                {tr(
                  '路 VCAP 独立电容。只查布局，未计入主电源阻抗。',
                  'dedicated VCAP capacitors. These receive placement checks only and are excluded from rail impedance.',
                )}
              </p>
            )}
            <Table
              head={tr(
                '电源脚|电容|直线 mm|铜路径 mm',
                'Supply pin|Capacitor|Direct mm|Copper path mm',
              )}
            >
              {[...z.bypass, ...(z.dedicated_bypass ?? [])].map((a) => (
                <tr key={a.pad}>
                  <td>{link(a, a.pad)}</td>
                  <td>{a.capacitor_pad ?? '—'}</td>
                  <td>{f(a.distance_mm)}</td>
                  <td className={a.review ? 'fail' : ''}>{f(a.route_mm)}</td>
                </tr>
              ))}
            </Table>
          </>
        ))}
      {tab === '磁场' &&
        (failure(s) ||
          (!field ? (
            <p>{tr('没有可合成的闭合信号回路。', 'No closed signal loops to combine.')}</p>
          ) : (
            <>
              <p>
                {badge(field)}　{field.loop_count} {tr('回路 ·', 'loops ·')} {field.backend}{' '}
                {tr('· 峰值', '· Peak')} {f(field.peak_ut)} / {f(field.limit_ut)} μT
              </p>
              {map(field, 'emc')}
              <p>
                {tr('峰值坐标', 'Peak location')}　
                {field.peak_xyz_mm?.map((x) => f(x, 2)).join('，')} mm
              </p>
              <p>
                {field.assumptions &&
                  tr(
                    field.assumptions,
                    'The main endpoints of each net are driven in phase at the specified current. Where unspecified, the farthest pad is used. Differential loops are counted once, with opposite currents. Field vectors are summed before taking the magnitude. This case cannot predict other phases or complete EMC performance.',
                  )}
              </p>
              <p>{field.fallback}</p>
            </>
          )))}
      {tab === '温升' &&
        (failure(t) || (
          <>
            <p>
              {badge(t)}　{tr('稳态峰值', 'Steady-state peak')} {f(t.max_temp_c, 2)} °C ·{' '}
              {t.backend} {tr('· 已录入', '· Modeled')} {t.coverage.modeled}/{t.coverage.footprints}{' '}
              {tr('件功耗', 'part losses')}
            </p>
            {map(
              trans && frame >= 0 ? { ...t, temperatures_c: trans.temperatures_c[frame] } : t,
              'thermal',
            )}
            {t.layer_coverage && (
              <details>
                <summary>
                  {tr('按层统计覆铜面积', 'Copper area by layer')} · {t.layer_coverage.length}
                </summary>
                <p>
                  {tr(
                    '二维网格按各层铜厚和覆盖率合计导热，假定同一位置各层等温。',
                    'The 2D model combines copper thickness and coverage per layer. It assumes equal temperatures through the stack at each location.',
                  )}
                </p>
                <Table head={tr('层|深度 mm|铜厚 μm|面积 mm²', 'Layer|Depth mm|Copper μm|Area mm²')}>
                  {t.layer_coverage.map((v) => (
                    <tr key={v.layer}>
                      <td>{v.layer}</td>
                      <td>{f(v.z_nm / 1e6, 4)}</td>
                      <td>{f(v.copper_um, 2)}</td>
                      <td>{f(v.copper_area_mm2)}</td>
                    </tr>
                  ))}
                </Table>
              </details>
            )}
            {trans && (
              <div className="br-actions">
                <label>
                  {tr('上电后', 'After startup')}{' '}
                  {frame < 0
                    ? tr('稳态', 'Steady state')
                    : f(trans.times_s[frame], 2) +
                      tr(' s · 峰值 ', 's · Peak') +
                      f(trans.max_temp_c[frame], 2) +
                      ' °C'}
                  <input
                    type="range"
                    min={0}
                    step={1}
                    max={trans.times_s.length - 1}
                    value={frame < 0 ? trans.times_s.length - 1 : frame}
                    onChange={(e) => seek(e.target.valueAsNumber)}
                  />
                </label>
                <button onClick={() => seek(-1)}>{tr('稳态', 'Steady state')}</button>
              </div>
            )}
            <p>
              {r.feedback.enabled
                ? tr('电热迭代 ', 'Electrothermal feedback') +
                  r.feedback.iterations.length +
                  tr(' 轮，', 'iterations ·') +
                  (r.feedback.converged
                    ? tr('已收敛', 'Converged')
                    : tr('尚未收敛', 'Not converged'))
                : tr('固定铜温', 'Fixed copper temperature')}
              　{t.fallback}
            </p>
            <p>
              {r.feedback.assumptions &&
                tr(
                  r.feedback.assumptions,
                  'Uniform resistivity correction uses peak board temperature for up to four iterations. Heating includes worst solved supply copper loss and the selected ground return. Unknown loads, component input drops and other returns are excluded.',
                )}
            </p>
            <p>
              {tr(
                '热图表示二维板温，封装结温需单独验证。',
                'The map shows 2D board temperatures. Check junction temperatures separately.',
              )}
            </p>
            {t.coverage.unmodeled.length > 0 && (
              <p>
                {tr('未录入发热功率', 'Missing power dissipation')}　
                {t.coverage.unmodeled.join('、')}
              </p>
            )}
            {t.coverage.samples && (
              <Table head={tr('器件|功耗已录入|中心板温 °C', 'Part|Dissipation entered|Center °C')}>
                {[...t.coverage.samples]
                  .sort((a, b) => b.board_at_center_c - a.board_at_center_c)
                  .map((a, i) => (
                    <tr key={i}>
                      <td>{a.reference}</td>
                      <td>{a.modeled ? tr('是', 'Yes') : '—'}</td>
                      <td>{f(a.board_at_center_c, 2)}</td>
                    </tr>
                  ))}
              </Table>
            )}
          </>
        ))}
    </div>
  );
}
