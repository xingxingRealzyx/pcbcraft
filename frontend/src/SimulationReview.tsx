import { simulationText } from './simulationText';
import { siLabel, siModel, worstSignal } from './SignalIntegrity';
import { useState, type ReactNode } from 'react';
import type { Report, Sample } from './SimulationPanel';
import type { BoardReport } from './BoardReview';
import { t } from './i18n';

import type { Evidence } from './simulationArchive';
const fmt = (x?: number) => (typeof x === 'number' && Number.isFinite(x) ? x.toFixed(3) : '—');
function asBoard(r: Report) {
  return r.coverage ? (r as BoardReport) : undefined;
}
function highest(values: number[] | undefined) {
  const valid = values?.filter(Number.isFinite);
  return valid?.length ? valid.reduce((largest, value) => Math.max(largest, value)) : undefined;
}
function summary(r: Report) {
  const b = asBoard(r);
  return [
    r.thermal?.max_temp_c,
    r.pi?.max_drop_mv ?? highest(b?.rails.scenarios?.map((s) => s.max_drop_mv)),
    b?.ground.max_drop_mv,
    r.emc?.peak_ut ?? b?.sweep.combined?.peak_ut,
    r.si?.overshoot_pct ??
      highest(b?.sweep.nets?.flatMap((n) => n.paths.map((p) => p.overshoot_pct))),
    r.coverage?.tested,
  ];
}
function rangeFor(samples: Sample[]) {
  let low = Infinity,
    high = -Infinity;
  for (const s of samples) {
    s.temperatures_c?.forEach((v, i) => {
      if (s.active_mask?.[i] === false || !Number.isFinite(v)) return;
      low = Math.min(low, v);
      high = Math.max(high, v);
    });
  }
  return [low, high] as [number, number];
}

export function Comparison({
  records,
  revision,
  draw,
}: {
  records: Evidence[];
  revision: number;
  draw: (
    sample: Sample,
    scale: [number, number],
    cursor: number | undefined,
    mark: (i?: number) => void,
  ) => ReactNode;
}) {
  const [left, pickLeft] = useState(records[1]?.id ?? records[0]?.id);
  const [right, pickRight] = useState(records[0]?.id);
  const [cursor, mark] = useState<number>();
  const a = records.find((row) => row.id === left);
  const b = records.find((row) => row.id === right);
  if (!a || !b || records.length < 2)
    return (
      <p>
        {t(
          '至少需要两次仿真。调整参数后重新计算，可比较不同工况。',
          'At least two simulations are required. Change inputs between runs to compare cases.',
        )}
      </p>
    );
  const r = a.result,
    s = b.result;
  const signals = [r, s].map((value) => value.si ?? worstSignal(asBoard(value)?.sweep.nets));
  const labels = [
    t('板温峰值', 'Peak board temperature') + ' °C',
    t('单网最大压降', 'Peak rail drop') + ' mV',
    t('最大地压降', 'Peak ground drop') + ' mV',
    t('磁场峰值', 'Peak near field') + ' µT',
    t('峰值过冲', 'Peak overshoot') + ' %',
    t('已计算网络', 'Nets evaluated'),
  ];
  const first = summary(r),
    second = summary(s);
  const sameBoard = !!r.board_data_sha256 && r.board_data_sha256 === s.board_data_sha256;
  const sameMode = r.mode === s.mode;
  const thermal = [r.thermal, s.thermal].filter((v): v is Sample => !!v?.temperatures_c?.length);
  const comparable =
    thermal.length === 2 &&
    thermal[0].rows === thermal[1].rows &&
    thermal[0].cols === thermal[1].cols &&
    !!thermal[0].bounds_mm &&
    JSON.stringify(thermal[0].bounds_mm) === JSON.stringify(thermal[1].bounds_mm);
  const inputs = new Set([...Object.keys(r.parameters), ...Object.keys(s.parameters)]);
  const diff = [...inputs].filter(
    (k) =>
      !['document_id', 'expected_revision'].includes(k) &&
      JSON.stringify(r.parameters[k]) !== JSON.stringify(s.parameters[k]),
  );
  const scales = rangeFor(thermal);
  return (
    <div className="sim-compare">
      <div className="sim-twins">
        {[a, b].map((row, i) => (
          <label key={i}>
            <span title={row.result.board_data_sha256}>
              {i ? 'B' : 'A'} · {row.result.mode} · {t('板图', 'Board')}{' '}
              {row.result.board_data_sha256?.slice(0, 12)}
            </span>
            <small title={row.inputs}>
              {t('输入', 'Inputs')} {row.inputs?.slice(0, 12) ?? '—'} ·{' '}
              {new Date(row.timestamp).toLocaleString()}
            </small>
            <select
              value={row.id}
              onChange={(e) => {
                (i ? pickRight : pickLeft)(Number(e.target.value));
                mark(undefined);
              }}
            >
              {records.map((v) => (
                <option key={v.id} value={v.id}>
                  #{v.id}　{v.name} · R{v.result.revision}
                  {v.historical || revision !== v.result.revision
                    ? t(' · 历史', ' · Historical')
                    : ''}
                </option>
              ))}
            </select>
          </label>
        ))}
      </div>
      {left === right ? (
        <p className="fail">{t('请选择两条不同的记录。', 'Choose two different runs.')}</p>
      ) : (
        <>
          {!sameBoard && (
            <p className="fail">
              {t(
                '板图摘要不同，需同时考虑几何与模型变化。',
                'Board hashes differ. Consider geometry and model changes.',
              )}
            </p>
          )}
          {!sameMode && (
            <p className="fail">
              {t('求解范围不同，隐藏数值差。', 'Different analysis scopes. Deltas are hidden.')}
            </p>
          )}
          {diff.length > 1 && (
            <p>
              {t(
                '多项输入不同，差值不能归因于单一参数。',
                'Multiple inputs differ. A single cause cannot be inferred.',
              )}
            </p>
          )}
          {comparable && Number.isFinite(scales[0]) ? (
            <div className="sim-twins">
              {thermal.map((sample, i) => (
                <div key={i}>{draw(sample, scales, cursor, mark)}</div>
              ))}
            </div>
          ) : (
            <p>
              {t(
                '需要相同坐标范围和网格的两份板温结果才能联动取样。',
                'Linked probes require identical thermal bounds and grids.',
              )}
            </p>
          )}
          <div className="br-table">
            <table>
              <thead>
                <tr>
                  <th>{t('指标', 'Metric')}</th>
                  <th>A</th>
                  <th>B</th>
                  <th>B − A</th>
                </tr>
              </thead>
              <tbody>
                {signals.some((si) => si?.verdict) && (
                  <tr>
                    <td>{t('SI 判定', 'SI verdict')}</td>
                    {signals.map((si, i) => (
                      <td key={i} data-si={si?.verdict?.level} title={si && siModel(si)}>
                        {si ? siLabel(si) : '—'}
                      </td>
                    ))}
                    <td>—</td>
                  </tr>
                )}
                {labels.map((key, i) => {
                  const x = first[i],
                    y = second[i];
                  if (x == null && y == null) return null;
                  return (
                    <tr key={key}>
                      <td>{key}</td>
                      <td>{fmt(x)}</td>
                      <td>{fmt(y)}</td>
                      <td>{sameMode && x != null && y != null ? fmt(y - x) : '—'}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <details open>
            <summary>
              {t('输入变化', 'Changed inputs')} · {diff.length}
            </summary>
            {diff.map((key) => (
              <p key={key}>
                <b>{key}</b>
                <br />
                {JSON.stringify(r.parameters[key]) ?? '—'} →{' '}
                {JSON.stringify(s.parameters[key]) ?? '—'}
              </p>
            ))}
            {[a, b].map((entry, i) => (
              <p key={i}>
                {i ? 'B' : 'A'} · {t('功耗来源', 'Power data sources')}　
                {Object.entries(entry.sources)
                  .map(([ref, src]) => ref + ' ' + src)
                  .join(' / ') || '—'}
              </p>
            ))}
          </details>
        </>
      )}
    </div>
  );
}

export function GapReview({
  report,
  addHeat,
  addLoad,
  locateNet,
  canEdit,
}: {
  report: BoardReport;
  addHeat: (ref: string) => void;
  addLoad: (pad: string) => void;
  locateNet: (net: string) => void;
  canEdit: boolean;
}) {
  const gaps = report.coverage.nets.filter((net) => net.status === 'untested');
  const loads = report.rails.unknown_pads ?? [];
  const missing = report.thermal.coverage?.unmodeled ?? [];
  return (
    <div className="sim-gaps">
      <h4>
        {t('未覆盖网络', 'Untested nets')} · {gaps.length}
      </h4>
      <p>{simulationText(report.coverage.scope)}</p>
      {gaps.map((row) => (
        <div className="sim-gap" key={row.net}>
          <button disabled={!canEdit} onClick={() => locateNet(row.net)}>
            {row.net}
          </button>
          <span>
            {row.reasons.map(simulationText).join(' / ') ||
              t('未分配电气模型', 'No electrical model assigned')}
          </span>
        </div>
      ))}
      <h4>
        {t('未知负载', 'Unspecified loads')} · {loads.length}
      </h4>
      {report.rails.message && <p className="fail">{simulationText(report.rails.message)}</p>}
      <div className="sim-gap-list">
        {loads.map((pad) => (
          <button key={pad} disabled={!canEdit} onClick={() => addLoad(pad)}>
            ＋ {pad}
          </button>
        ))}
      </div>
      <h4>
        {t('未录入功耗', 'Missing power dissipation')} · {missing.length}
      </h4>
      {report.thermal.message && <p className="fail">{simulationText(report.thermal.message)}</p>}
      <p>
        {t(
          '未录入的器件不计入热源，板温估算可能偏低。可按实测、数据手册或假设补录功耗和来源。',
          'Omitted parts contribute no heat, so temperatures may be underestimated. Add measured, specified or assumed losses as needed.',
        )}
      </p>
      <div className="sim-gap-list">
        {missing.map((ref, i) => (
          <button key={i} disabled={!canEdit} onClick={() => addHeat(ref)}>
            ＋ {ref}
          </button>
        ))}
      </div>
    </div>
  );
}
