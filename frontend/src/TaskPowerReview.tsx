import { useState, type ReactNode } from 'react';
import { t } from './i18n';
import { MM } from './model';
import { Icon } from './shared';
import { simulationText } from './simulationText';
import type { Candidate, Task } from './taskModel';

type Method = 'trace' | 'wide_trace' | 'local_pour' | 'hybrid' | 'plane';
type Supply = {
  net: string;
  method: Method;
  layers: string[];
  area_mm2: number;
  min_width_mm: number | null;
  via_count: number;
  neck_mm: number | null;
  peak_a_mm2: number | null;
  drop_mv: number | null;
  limit_mv: number;
  case?: string;
  model?: string;
  pitch_mm?: number[];
  status?: string;
};
type Ground = { net: string; layer: string; coverage: number; islands: number; dedicated: boolean };
export type PowerReport = {
  rails: Supply[];
  ground: Ground[];
  issues: string[];
};
export type PowerChange = {
  plan: { net: string; layer: string; method: Method };
  outline?: [number, number][];
  width_nm?: number;
  updated?: number;
};

function methodTitle(method: Method) {
  return (
    {
      trace: t('走线', 'Trace'),
      wide_trace: t('宽走线', 'Wide trace'),
      local_pour: t('局部覆铜', 'Local pour'),
      hybrid: t('混合供电', 'Hybrid'),
      plane: t('电源平面', 'Plane'),
    }[method] ?? method
  );
}

const missing = '—';
function fmt(value: number | null | undefined, digits: number, unit: string) {
  return value == null || !Number.isFinite(value) ? missing : value.toFixed(digits) + unit;
}
function voltage(s: Supply) {
  return (
    <span
      data-result={s.drop_mv == null ? 'unknown' : s.status}
      title={[
        s.case,
        s.model,
        s.pitch_mm?.length ? s.pitch_mm.map((v) => v.toFixed(3)).join(' × ') + ' mm' : null,
      ]
        .filter(Boolean)
        .join(' · ')}
    >
      {fmt(s.drop_mv, 2, '')} / {s.limit_mv ?? missing} mV
    </span>
  );
}
function SupplyTable({
  rail,
  before,
  after,
  id,
}: {
  rail: string;
  before?: Supply;
  after?: Supply;
  id?: string;
}) {
  const columns: [string, (s: Supply) => ReactNode][][] = [
    [
      [t('供电方式', 'Method'), (s) => methodTitle(s.method)],
      [t('供电层', 'Supply layers'), (s) => s.layers.join(', ') || missing],
      [t('压降 / 限值', 'Drop / limit'), voltage],
      [t('铜区面积', 'Zone area'), (s) => fmt(s.area_mm2, 2, ' mm²')],
    ],
    [
      [t('最小线宽', 'Min. width'), (s) => fmt(s.min_width_mm, 3, ' mm')],
      [t('估算铜颈', 'Est. neck'), (s) => fmt(s.neck_mm, 3, ' mm')],
      [t('过孔数', 'Vias'), (s) => s.via_count],
      [t('峰值电流密度', 'Peak density'), (s) => fmt(s.peak_a_mm2, 2, ' A/mm²')],
    ],
  ];
  return (
    <div className="dt-pdn-compare">
      {columns.map((rows, index) => (
        <table
          key={index}
          aria-label={
            rail +
            ' · ' +
            (index
              ? t('几何与载流', 'Geometry and current')
              : t('供电与压降', 'Delivery and voltage drop'))
          }
        >
          <thead>
            <tr>
              <th>{t('指标', 'Metric')}</th>
              <th>{t('原板', 'Original')}</th>
              {id && <th>{id}</th>}
            </tr>
          </thead>
          <tbody>
            {rows.map(([name, value]) => (
              <tr key={name}>
                <th scope="row">{name}</th>
                <td>{before ? value(before) : missing}</td>
                {id && <td>{after ? value(after) : missing}</td>}
              </tr>
            ))}
          </tbody>
        </table>
      ))}
    </div>
  );
}

function GroundTable({ base, current, id }: { base: Ground[]; current: Ground[]; id?: string }) {
  const key = (g: Ground) => JSON.stringify([g.layer, g.net]);
  const entries = (rows: Ground[]) => new Map(rows.map((g) => [key(g), g]));
  const original = entries(base),
    updated = entries(current);
  const rows = new Map([...original, ...updated]);
  const coverage = (g?: Ground) => (g ? fmt(g.coverage * 100, 2, '%') : missing);
  const title = t(
    '地铜连续性 · 各层覆盖率与独立连通片数',
    'Ground continuity · Coverage and connected regions by layer',
  );
  return (
    <>
      <h4>{title}</h4>
      {rows.size ? (
        <div className="dt-pdn-scroll">
          <table aria-label={title}>
            <thead>
              <tr>
                <th>{t('地铜层', 'Ground layer')}</th>
                <th>{t('原板覆盖率', 'Orig. coverage')}</th>
                {id && (
                  <th>
                    {id} {t('覆盖率', 'coverage')}
                  </th>
                )}
                <th>{t('原板连通片', 'Original regions')}</th>
                {id && (
                  <th>
                    {id} {t('连通片', 'regions')}
                  </th>
                )}
              </tr>
            </thead>
            <tbody>
              {[...rows].map(([k, g]) => {
                const a = original.get(k),
                  b = updated.get(k);
                const split = a && (!b || b.islands > a.islands || (!b.islands && a.islands > 0));
                return (
                  <tr key={k}>
                    <th scope="row">
                      {g.layer} · {g.net}
                    </th>
                    <td>{coverage(a)}</td>
                    {id && (
                      <td
                        data-result={
                          a?.dedicated && (!b || b.coverage + 1e-9 < a.coverage)
                            ? 'failed'
                            : undefined
                        }
                      >
                        {coverage(b)}
                      </td>
                    )}
                    <td>{a?.islands ?? missing}</td>
                    {id && (
                      <td data-result={split ? 'failed' : undefined}>{b?.islands ?? missing}</td>
                    )}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      ) : (
        <p data-result="unknown">{t('没有可核对的地铜。', 'No ground pours to inspect.')}</p>
      )}
    </>
  );
}

export function PowerReview({ task, candidate }: { task: Task; candidate?: Candidate }) {
  const base = task.baseline.power_distribution;
  const active = (candidate?.evaluation ?? task.baseline).power_distribution;
  const nets = [...new Set([...(base?.rails ?? []), ...(active?.rails ?? [])].map((r) => r.net))];
  const [selection, select] = useState('');
  const changed = candidate?.changes.power?.[0]?.plan.net;
  const net = nets.includes(selection)
    ? selection
    : changed && nets.includes(changed)
      ? changed
      : nets[0];
  const before = base?.rails.find((r) => r.net === net);
  const after = active?.rails.find((r) => r.net === net);
  const comp = candidate?.comparison;
  const notes: [string, string[] | undefined][] = [
    [t('改善', 'Improved'), comp?.improvements],
    [t('未通过', 'Failed'), comp?.regressions],
    [t('取舍', 'Tradeoff'), comp?.tradeoffs],
    [t('跳过', 'Skipped'), task.search?.skipped],
  ];
  const changedCase = candidate && before?.case && after?.case && before.case !== after.case;
  return (
    <section className="dt-pdn-review">
      <div className="dt-comparison">
        <h3>
          <Icon name="ui/zap" />
          {t('供电方案', 'Power delivery')}
        </h3>
        {!!net && (
          <label>
            {t('电源网络', 'Supply net')}
            <select value={net} onChange={(e) => select(e.target.value)}>
              {nets.map((n) => (
                <option key={n}>{n}</option>
              ))}
            </select>
          </label>
        )}
      </div>
      {!active || !net ? (
        <p role="alert">{t('缺少供电规划报告。', 'Missing power planning report.')}</p>
      ) : (
        <>
          <SupplyTable rail={net} before={before} after={after} id={candidate?.id} />
          {changedCase && (
            <p data-result="unknown">
              {t('两侧最不利工况不同，请逐项复核。', 'Worst cases differ. Review each case.')}{' '}
              {before.case} → {after.case}
            </p>
          )}
          <GroundTable base={base?.ground ?? []} current={active.ground} id={candidate?.id} />
          {active.issues.map((reason, i) => (
            <div key={i} className="dt-note dt-expired" role="alert">
              <Icon name="ui/circle-x" />
              {simulationText(reason)}
            </div>
          ))}
          <p className="dt-case-help">
            {t(
              '铜颈为几何估计。分片数仅反映层内连通，回流路径请另行核对。',
              'Neck widths are estimates. Region counts reflect in-layer connectivity. Review return paths separately.',
            )}
          </p>
        </>
      )}
      {notes.some(([, list]) => list?.length) && (
        <details className="dt-case-json">
          <summary>{t('比较与试算记录', 'Comparison and trial notes')}</summary>
          {notes.map(([title, list]) =>
            list?.map((reason, i) => (
              <p key={title + i}>
                {title} · {simulationText(reason)}
              </p>
            )),
          )}
        </details>
      )}
    </section>
  );
}

function Outline({ points }: { points: [number, number][] }) {
  const [x1, y1, x2, y2] = points.reduce(
    ([a, b, c, d], [x, y]) => [Math.min(a, x), Math.min(b, y), Math.max(c, x), Math.max(d, y)],
    [Infinity, Infinity, -Infinity, -Infinity],
  );
  const width = x2 - x1,
    height = y2 - y1;
  const scale = Math.max(width / 850, height / 245, 1);
  const pad = scale * 20;
  const coordinate = (v: number) => Number((v / MM).toFixed(5));
  return (
    <>
      <svg
        role="img"
        aria-label={t('规划边界', 'Planned outline')}
        viewBox={[x1 - pad, -y2 - pad, width + pad * 2, height + pad * 2].join(' ')}
      >
        <polygon
          points={points.map(([x, y]) => x + ',' + -y).join(' ')}
          stroke="currentColor"
          strokeWidth={2}
          vectorEffect="non-scaling-stroke"
          fill="none"
        />
        {points.length < 160 &&
          points.map(([x, y], i) => (
            <circle key={i} cx={x} cy={-y} r={3 * scale} fill="currentColor" />
          ))}
      </svg>
      <small>
        X　{coordinate(x1)} … {coordinate(x2)} mm　/　Y　{coordinate(y1)} … {coordinate(y2)} mm
      </small>
    </>
  );
}

export function PowerOutline({ changes }: { changes: PowerChange[] }) {
  return (
    <>
      {changes.map(({ plan, outline, width_nm, updated }, i) => (
        <section className="dt-pdn-outline" key={i}>
          <div className="dt-comparison">
            <h3>
              <Icon name="ui/layers-3" />
              {outline?.length
                ? t('电源铜区范围', 'Supply zone outline')
                : t('电源主干', 'Supply trunk')}
            </h3>
            <b>
              {plan.net}　/　{plan.layer}　/　{methodTitle(plan.method)}
            </b>
          </div>
          {outline?.length ? (
            <>
              <Outline points={outline} />
              <div className="dt-note">
                <Icon name="ui/circle-alert" />
                {t(
                  '轮廓为规划范围。实际填充会避让异网铜、板边与禁布区，请到供电方案核对实铜面积。',
                  'Planned boundary only. Check actual filled area under Power after clearances and keepouts.',
                )}
              </div>
            </>
          ) : (
            <p>
              {t('修改线段', 'Changed tracks')} {updated ?? missing}　·　
              {t('主干线宽', 'Trunk width')} {width_nm == null ? missing : width_nm / MM + ' mm'}
            </p>
          )}
        </section>
      ))}
    </>
  );
}
