import { useState } from 'react';
import { t } from './i18n';
import type { Probes } from './CircuitProbes';
import './CircuitStudy.css';

type Kind = 'sweep' | 'corners' | 'monte_carlo';
type Measure = 'last' | 'min' | 'max';
export type Candidate = { reference: string; value: string; element: string };
export type Study = {
  kind: Kind;
  parts: { reference: string; tolerance_pct: number }[];
  probe: keyof Probes;
  measure: Measure;
  points?: number;
  samples?: number;
  seed?: number;
  lower?: number;
  upper?: number;
};
export type StudyResult = {
  nominal: number;
  unit: 'V' | 'A';
  summary: {
    min: number;
    max: number;
    mean: number;
    stddev: number;
    p05: number;
    p50: number;
    p95: number;
    passed: number | null;
  };
  rows: { values_si: number[]; value: number; pass: boolean | null }[];
};
export type StudyReport = {
  study?: Study;
  study_runs?: number;
  study_samples?: number;
  study_result?: StudyResult;
};
export type StudyDraft = {
  kind: Kind;
  parts: { reference: string; tolerance: string }[];
  probe: keyof Probes;
  measure: Measure;
  points: string;
  samples: string;
  seed: string;
  lower: string;
  upper: string;
};

const methods: Record<Kind, [string, string]> = {
  sweep: ['线性扫描', 'Linear sweep'],
  corners: ['容差角点', 'Tolerance corners'],
  monte_carlo: ['蒙特卡洛', 'Monte Carlo'],
};
const measures: Record<Measure, [string, string]> = {
  last: ['末点', 'Last'],
  min: ['最小值', 'Minimum'],
  max: ['最大值', 'Maximum'],
};
const notes: Record<Kind, [string, string]> = {
  sweep: [
    '单个器件，等距扫描并包含两个端点。',
    'One part, equally spaced including both endpoints.',
  ],
  corners: [
    '最多 8 个器件。角点只覆盖容差端点，不能保证全域最坏值。',
    'Up to 8 parts. Endpoints alone cannot guarantee worst-case bounds.',
  ],
  monte_carlo: [
    '最多 32 个器件，按各自容差独立均匀采样。',
    'Up to 32 parts with independent uniform tolerances.',
  ],
};
const limits = { sweep: 1, corners: 8, monte_carlo: 32 };
const siUnit: Record<string, string> = { R: 'Ω', L: 'H', C: 'F' };
const reading = (value: number) => String(+value.toPrecision(7));
const probeName = (probe: keyof Probes, probes: Probes) =>
  (probe === 'voltage' ? 'V' : 'I') + '(' + probes[probe] + ')';
const runs = (s: Study) =>
  s.kind === 'sweep' ? s.points : s.kind === 'corners' ? 2 ** s.parts.length : s.samples;

export function studyRequest(
  d: StudyDraft,
  candidates: Candidate[],
  probes: Probes,
): Study | string {
  if (
    !d.parts.length ||
    d.parts.length > limits[d.kind] ||
    new Set(d.parts.map((p) => p.reference)).size !== d.parts.length ||
    d.parts.some((p) => !candidates.some((c) => c.reference === p.reference))
  ) {
    return t(
      '请在当前范围选择不同的标称 RLC 器件。',
      'Choose distinct nominal RLC parts in scope.',
    );
  }
  if (!probes[d.probe])
    return t('请先在工况与探针中启用所需探针。', 'Enable the requested probe in Setup & probes.');
  const integer = (v: string, min: number, max: number) =>
    !!v.trim() && Number.isInteger(+v) && +v >= min && +v <= max;
  if (d.parts.some((p) => !(+p.tolerance > 0 && +p.tolerance < 100)))
    return t('容差须大于 0 且小于 100%。', 'Tolerance must be above 0 and below 100%.');
  if (d.kind === 'sweep' && !integer(d.points, 2, 1001))
    return t('扫描点数须为 2 至 1001 的整数。', 'Enter 2 to 1001 integer sweep points.');
  if (d.kind === 'monte_carlo') {
    if (!integer(d.samples, 2, 4096))
      return t('样本数须为 2 至 4096 的整数。', 'Enter 2 to 4096 samples.');
    if (!integer(d.seed, 0, 4294967295))
      return t(
        '随机种子须为 0 至 4294967295 的整数。',
        'Enter an integer seed from 0 to 4294967295.',
      );
  }
  if (
    !Number.isFinite(+d.lower) ||
    !Number.isFinite(+d.upper) ||
    (d.lower && d.upper && +d.lower > +d.upper)
  )
    return t('下限不能高于上限。', 'Lower limit must not exceed upper limit.');
  return {
    kind: d.kind,
    parts: d.parts.map((p) => ({ reference: p.reference, tolerance_pct: +p.tolerance })),
    ...(d.kind === 'sweep' && { points: +d.points }),
    ...(d.kind === 'monte_carlo' && { samples: +d.samples, seed: +d.seed }),
    probe: d.probe,
    measure: d.measure,
    ...(d.lower !== '' && { lower: +d.lower }),
    ...(d.upper !== '' && { upper: +d.upper }),
  };
}

export function verifyStudy(request: Study, report: StudyReport, preview: boolean) {
  const plan = report.study;
  if (
    !plan ||
    plan.parts.length !== request.parts.length ||
    plan.parts.some(
      (v, i) =>
        v.reference !== request.parts[i].reference ||
        v.tolerance_pct !== request.parts[i].tolerance_pct,
    ) ||
    (['kind', 'probe', 'measure', 'points', 'samples', 'seed', 'lower', 'upper'] as const).some(
      (k) => (plan[k] ?? undefined) !== request[k],
    ) ||
    report.study_runs !== runs(request) ||
    !report.study_samples
  )
    return false;
  if (preview) return !report.study_result;
  const result = report.study_result;
  if (
    !result ||
    result.rows.length !== report.study_runs ||
    result.unit !== (plan.probe === 'voltage' ? 'V' : 'A') ||
    !Number.isFinite(result.nominal)
  )
    return false;
  const limited = plan.lower != null || plan.upper != null;
  const { passed, ...stats } = result.summary;
  return (
    Object.values(stats).every(Number.isFinite) &&
    passed === (limited ? result.rows.filter((r) => r.pass).length : null) &&
    result.rows.every(
      (r) =>
        r.values_si.length === plan.parts.length &&
        r.values_si.every(Number.isFinite) &&
        Number.isFinite(r.value) &&
        r.pass ===
          (limited
            ? r.value >= (plan.lower ?? -Infinity) && r.value <= (plan.upper ?? Infinity)
            : null),
    )
  );
}

export function StudyConfig({
  draft,
  parts,
  probes,
  ac,
  change,
}: {
  draft?: StudyDraft;
  parts: Candidate[];
  probes: Probes;
  ac: boolean;
  change: (next?: StudyDraft) => void;
}) {
  const d = draft;
  function method(kind: Kind | '') {
    if (!kind) return change();
    const start: StudyDraft = d ?? {
      kind,
      parts: [{ reference: parts[0].reference, tolerance: '5' }],
      probe: probes.voltage ? 'voltage' : 'current',
      measure: 'last',
      points: '9',
      samples: '64',
      seed: '42',
      lower: '',
      upper: '',
    };
    change({ ...start, kind, parts: start.parts.slice(0, limits[kind]) });
  }
  const next = parts.find((p) => !d?.parts.some((r) => r.reference === p.reference));
  const field = (key: 'points' | 'seed' | 'samples' | 'lower' | 'upper', label: string) =>
    d && (
      <label>
        {label}
        <input
          type="number"
          step={key === 'lower' || key === 'upper' ? 'any' : '1'}
          value={d[key]}
          placeholder={key === 'lower' || key === 'upper' ? t('不限', 'No limit') : undefined}
          onChange={(e) => change({ ...d, [key]: e.target.value })}
        />
      </label>
    );
  const unit = d?.probe === 'voltage' ? 'V' : 'A';
  return (
    <>
      <h3>{t('研究方式', 'Study type')}</h3>
      <label>
        {t('类型', 'Method')}
        <select
          disabled={!parts.length}
          value={d?.kind ?? ''}
          onChange={(e) => method(e.target.value as Kind | '')}
        >
          <option value="">{t('关闭 · 仅标称解', 'Off · nominal only')}</option>
          {(Object.keys(methods) as Kind[]).map((k) => (
            <option key={k} value={k}>
              {t(...methods[k])}
            </option>
          ))}
        </select>
      </label>
      {!parts.length ? (
        <small>
          {t(
            '先检查电路。仅可调整已核对的标称 RLC，跳线和子电路除外。',
            'Check the circuit first. Only verified nominal RLC parts are eligible. Jumpers and subcircuits are excluded.',
          )}
        </small>
      ) : !d ? (
        <small>
          {t(
            '选择研究方式，比较器件容差对已选探针的影响。',
            'Choose a method to evaluate how tolerances affect a probe.',
          )}
        </small>
      ) : (
        <>
          <small>{t(...notes[d.kind])}</small>
          <div className="cs-heading">
            <h3>{t('器件与容差', 'Parts and tolerances')}</h3>
            {d.kind !== 'sweep' && (
              <button
                className="cs-link"
                disabled={!next || d.parts.length >= limits[d.kind]}
                onClick={() =>
                  next &&
                  change({
                    ...d,
                    parts: [...d.parts, { reference: next.reference, tolerance: '5' }],
                  })
                }
              >
                {t('＋ 添加', '＋ Add')}
              </button>
            )}
          </div>
          {d.parts.map((p, i) => {
            const replace = (item: typeof p) =>
              change({ ...d, parts: d.parts.map((v, j) => (j === i ? item : v)) });
            return (
              <div key={i} className="cs-study-part">
                <label>
                  {t('位号', 'Part')} {i + 1}
                  <select
                    value={p.reference}
                    onChange={(e) => replace({ ...p, reference: e.target.value })}
                  >
                    {parts
                      .filter(
                        (c) =>
                          c.reference === p.reference ||
                          !d.parts.some((q) => c.reference === q.reference),
                      )
                      .map((c) => (
                        <option key={c.reference} value={c.reference}>
                          {c.reference} · {c.value}
                        </option>
                      ))}
                  </select>
                </label>
                <label>
                  ± %
                  <input
                    aria-label={p.reference + ' ' + t('容差 (%)', 'tolerance (%)')}
                    type="number"
                    step="any"
                    value={p.tolerance}
                    onChange={(e) => replace({ ...p, tolerance: e.target.value })}
                  />
                </label>
                {d.parts.length > 1 && (
                  <button
                    className="cs-link"
                    aria-label={t('移除 ', 'Remove ') + p.reference}
                    onClick={() => change({ ...d, parts: d.parts.filter((_, j) => j !== i) })}
                  >
                    ×
                  </button>
                )}
              </div>
            );
          })}
          {d.kind === 'corners' ? (
            <small>
              {2 ** d.parts.length} {t('组角点', 'corner runs')}
            </small>
          ) : (
            <div className="cs-grid">
              {d.kind === 'sweep' ? (
                field('points', t('扫描点数', 'Points'))
              ) : (
                <>
                  {field('samples', t('样本数', 'Samples'))}
                  {field('seed', t('随机种子', 'Seed'))}
                </>
              )}
            </div>
          )}
          <h3>{t('测量与合格区间', 'Measurement and limits')}</h3>
          <div className="cs-grid">
            <label>
              {t('研究探针', 'Study probe')}
              <select
                value={d.probe}
                onChange={(e) =>
                  change({ ...d, probe: e.target.value as keyof Probes, lower: '', upper: '' })
                }
              >
                {(['voltage', 'current'] as const).map((k) => (
                  <option key={k} value={k} disabled={!probes[k]}>
                    {probes[k] ? probeName(k, probes) : t('未启用', 'Disabled')}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {t('测量值', 'Measure')}
              <select
                aria-label={t('测量值', 'Measure')}
                value={d.measure}
                onChange={(e) => change({ ...d, measure: e.target.value as Measure })}
              >
                {(Object.keys(measures) as Measure[]).map((k) => (
                  <option key={k} value={k}>
                    {t(...measures[k])}
                  </option>
                ))}
              </select>
            </label>
            {field('lower', t('下限', 'Lower') + ' (' + unit + ')')}
            {field('upper', t('上限', 'Upper') + ' (' + unit + ')')}
          </div>
          {ac && <small>{t('交流测量取复数幅值。', 'AC measurements use magnitude.')}</small>}
        </>
      )}
    </>
  );
}

export function StudyPreview({
  plan,
  runs,
  samples,
  probes,
}: {
  plan: Study;
  runs: number;
  samples: number;
  probes: Probes;
}) {
  return (
    <div className="cs-study-preview">
      <b>
        {t(...methods[plan.kind])} · {runs}{' '}
        {t('组样本，另算标称解', 'runs plus a nominal solution')}
      </b>
      <div>
        {samples} {t('点 / 组', 'samples per run')} · {probeName(plan.probe, probes)}{' '}
        {t(...measures[plan.measure])}
        {' · '}
        {plan.lower ?? '−∞'} … {plan.upper ?? '∞'} {plan.probe === 'voltage' ? 'V' : 'A'}
      </div>
      <small>
        {plan.parts.map((p) => p.reference + ' ±' + p.tolerance_pct + '%').join('　')}
        {plan.seed != null && '　' + t('随机种子', 'Seed') + ' ' + plan.seed}
      </small>
    </div>
  );
}

function columns(plan: Study, parts: Candidate[]) {
  return plan.parts.map(
    (p) =>
      p.reference + ' (' + siUnit[parts.find((c) => c.reference === p.reference)!.element] + ')',
  );
}

export function studyCSV(plan: Study, result: StudyResult, parts: Candidate[], probes: Probes) {
  const quote = (s: string) => '"' + s.replaceAll('"', '""').replace(/[\r\n]/g, ' ') + '"';
  const header = [
    'run',
    ...columns(plan, parts).map((name) => quote('part ' + name)),
    quote(probeName(plan.probe, probes) + '_' + plan.measure + '_' + result.unit),
    'pass',
  ];
  const rows = result.rows.map((row, i) =>
    [i + 1, ...row.values_si, row.value, row.pass == null ? '' : row.pass ? '1' : '0'].join(','),
  );
  return new Blob([[header.join(','), ...rows, ''].join('\r\n')], {
    type: 'text/csv;charset=utf-8',
  });
}

export function StudyResults({
  plan,
  result,
  parts,
  probes,
}: {
  plan: Study;
  result: StudyResult;
  parts: Candidate[];
  probes: Probes;
}) {
  const { summary, rows, unit } = result;
  const { passed } = summary;
  const [page, select] = useState(0);
  const size = 12;
  const stats: [string, number][] = [
    [t('标称', 'Nominal'), result.nominal],
    [t('均值', 'Mean'), summary.mean],
    [t('总体标准差', 'Std. dev.'), summary.stddev],
    [t('最小值', 'Minimum'), summary.min],
    ['P05', summary.p05],
    ['P50', summary.p50],
    ['P95', summary.p95],
    [t('最大值', 'Maximum'), summary.max],
  ];
  return (
    <>
      <div className="cs-heading">
        <b>
          {t(...methods[plan.kind])} · {probeName(plan.probe, probes)}{' '}
          {t(...measures[plan.measure])}
        </b>
        {passed != null ? (
          <b className={passed === rows.length ? 'cs-current' : 'cs-warn'}>
            {passed} / {rows.length} {t('合格', 'pass')} ·{' '}
            {+((100 * passed) / rows.length).toFixed(2)}%
          </b>
        ) : (
          <span>{t('未设限', 'No limits')}</span>
        )}
      </div>
      <div className="cs-card cs-stats">
        {stats.map(([label, value]) => (
          <div key={label}>
            {label}
            <b>
              {reading(value)} {unit}
            </b>
          </div>
        ))}
      </div>
      <small className="cs-note">
        {passed != null && (
          <>
            {t('合格区间', 'Limits')}　{plan.lower ?? '−∞'} … {plan.upper ?? '∞'} {unit}　·　
          </>
        )}
        {plan.parts.map((p) => p.reference + ' ±' + p.tolerance_pct + '%').join('　')}
        {plan.seed != null && '　·　' + t('随机种子', 'Seed') + ' ' + plan.seed}
      </small>
      <div className="cs-study-table" tabIndex={0}>
        <table>
          <thead>
            <tr>
              <th>#</th>
              {columns(plan, parts).map((c) => (
                <th key={c}>{c}</th>
              ))}
              <th>
                {probeName(plan.probe, probes)} ({unit})
              </th>
              <th>{t('判定', 'Status')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.slice(page * size, page * size + size).map((r, i) => (
              <tr key={i}>
                <td>{page * size + i + 1}</td>
                {r.values_si.map((v, j) => (
                  <td key={j}>{reading(v)}</td>
                ))}
                <td>{reading(r.value)}</td>
                <td className={r.pass === false ? 'cs-warn' : 'cs-current'}>
                  {r.pass === null ? '—' : r.pass ? t('合格', 'Pass') : t('超限', 'Fail')}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {rows.length > size && (
        <div className="cs-heading">
          <button disabled={!page} onClick={() => select(page - 1)}>
            {t('上一页', 'Previous')}
          </button>
          <span>
            {page + 1} / {Math.ceil(rows.length / size)}
          </span>
          <button disabled={(page + 1) * size >= rows.length} onClick={() => select(page + 1)}>
            {t('下一页', 'Next')}
          </button>
        </div>
      )}
    </>
  );
}
