import { type Config, type Key, fields, simulationInputs } from './simulationInputs';
import { copperNames } from './stackup';
import { simulationText } from './simulationText';
import { SignalDetails, type SignalEvidence, siLabel, siModel, siNumber } from './SignalIntegrity';
import { useEffect, useMemo, useRef, useState } from 'react';
import { request } from './bridge';
import { Dialog } from './shared';
import BoardInputs, { boardDefaults } from './BoardInputs';
import BoardReview, { type BoardReport, type ReviewProps } from './BoardReview';
import type { Doc } from './model';
import { save } from './studio/media';
import { t } from './i18n';
import { Comparison, GapReview } from './SimulationReview';
import {
  inputHash,
  readCases,
  saveCases,
  type Evidence,
  type ArchiveStatus,
} from './simulationArchive';
import './simulation.css';

const titles = {
  all: () => t('当前工况 · 四项仿真', 'Current case · All four analyses'),
  board: () => t('整板扫描与供电优化', 'Board scan and power optimization'),
  si: () => t('信号完整性', 'Signal integrity'),
  pi: () => t('直流电源', 'DC power'),
  emc: () => t('磁近场', 'Magnetic near field'),
  thermal: () => t('稳态温度', 'Steady-state temperature'),
};
type Mode = keyof typeof titles;
type Field = 'emc' | 'thermal' | 'ground';
type Channel = { backend: string; passed: boolean; message?: string };
export type Sample = Channel & {
  bounds_mm?: number[];
  rows: number;
  cols: number;
  temperatures_c?: number[];
  field_ut?: number[];
  active_mask?: boolean[];
  layer_coverage?: { layer: string; z_nm: number; copper_um: number; copper_area_mm2: number }[];
  max_temp_c?: number;
  peak_ut?: number;
  peak_xyz_mm?: number[];
  device?: string;
  fallback?: string;
};
export type SimulationFocus = 'heat' | 'loads' | 'signal' | 'model' | 'compare' | 'gaps' | 'power';
export type Report = {
  format?: string;
  board_data_sha256?: string;
  mode: Mode;
  parameters: Record<string, unknown>;
  coverage?: BoardReport['coverage'];
  document_id: string;
  revision: number;
  passed: boolean;
  si?: Channel &
    SignalEvidence & {
      stackup?: {
        sections_by_layer?: {
          layer: string;
          reference_layer: string | null;
          reference_assumed: boolean;
          internal: boolean;
          copper_um: number;
          dielectric_mm: number;
          er: number;
        }[];
      };
      time_ns: number[];
      voltage_v: number[];
      input_v: number[];
      skew_ps: number;
      delay_ps: number;
      overshoot_pct: number;
      max_overshoot_pct?: number;
      max_skew_ps?: number;
      steady_v: number;
    };
  pi?: Channel & {
    max_drop_mv: number;
    loads: { pad: string; current_a: number; drop_mv: number }[];
    copper_loss_w: number;
  };
  thermal?: Sample;
  emc?: Sample;
};
function f(n?: number, d = 3) {
  return typeof n === 'number' && Number.isFinite(n) ? n.toFixed(d) : '—';
}
function MapView({
  data,
  kind,
  scale,
  selected,
  onProbe,
}: {
  data: Sample;
  kind: Field;
  scale?: [number, number];
  selected?: number;
  onProbe?: (value?: number) => void;
}) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [local, setLocal] = useState<number>();
  const cursor = onProbe ? selected : local;
  const set = onProbe ?? setLocal;
  const values = data.temperatures_c ?? data.field_ut ?? [];
  const unit = kind === 'thermal' ? '°C' : kind === 'ground' ? 'mV' : 'μT';
  const autoScale = useMemo(
    () =>
      values.reduce(
        ([a, b], v, i) =>
          data.active_mask?.[i] === false || !Number.isFinite(v)
            ? [a, b]
            : [Math.min(v, a), Math.max(v, b)],
        [Infinity, -Infinity],
      ),
    [data],
  );
  const [lo, hi] = scale ?? autoScale;
  function coordinate(i: number) {
    const bounds = data.bounds_mm;
    if (!bounds || bounds.length !== 4) return '';
    const [left, bottom, right, top] = bounds;
    const fov = (p: number, n: number) =>
      kind !== 'emc' ? (p + 0.5) / n : p / Math.max(1, n - 1);
    return (
      ' · X ' +
      f(left + (right - left) * fov(i % data.cols, data.cols)) +
      ' Y ' +
      f(top - (top - bottom) * fov(Math.floor(i / data.cols), data.rows)) +
      ' mm'
    );
  }
  useEffect(() => {
    const c = ref.current,
      ctx = c?.getContext('2d');
    if (!c || !ctx || !values.length) return;
    c.width = data.cols;
    c.height = data.rows;
    const ramp = [
      [13, 33, 62],
      [29, 88, 139],
      [34, 172, 167],
      [239, 208, 96],
      [242, 110, 48],
      [163, 30, 57],
    ];
    const buf = ctx.createImageData(data.cols, data.rows);
    for (let i = 0; i < values.length; i++) {
      if (data.active_mask?.[i] === false || !Number.isFinite(values[i])) continue;
      const t = Math.max(0, Math.min(4.9999, (5 * (values[i] - lo)) / (hi - lo || 1)));
      const k = Math.floor(t);
      for (let ch = 0; ch < 3; ch++)
        buf.data[4 * i + ch] = ramp[k][ch] + (ramp[k + 1][ch] - ramp[k][ch]) * (t - k);
      buf.data[4 * i + 3] = 255;
    }
    ctx.putImageData(buf, 0, 0);
  }, [data, lo, hi]);
  return (
    <div className="sim-map">
      <div className="sim-map-image">
        <canvas
          ref={ref}
          aria-label={
            (kind === 'ground' ? t('地压降', 'Ground drop') : titles[kind]()) + t('分布图', ' map')
          }
          onPointerLeave={() => set(undefined)}
          onPointerMove={(ev) => {
            const b = ev.currentTarget.getBoundingClientRect();
            const x = Math.floor(((ev.clientX - b.x) / b.width) * data.cols),
              y = Math.floor(((ev.clientY - b.y) / b.height) * data.rows);
            if (x >= 0 && x < data.cols && y >= 0 && y < data.rows) set(y * data.cols + x);
          }}
        />
        {cursor !== undefined && (
          <i
            style={{
              left: (((cursor % data.cols) + 0.5) / data.cols) * 100 + '%',
              top: ((Math.floor(cursor / data.cols) + 0.5) / data.rows) * 100 + '%',
            }}
          />
        )}
      </div>
      <div className="sim-scale">
        <span>
          {f(lo)} {unit}
        </span>
        <i />
        <span>
          {f(hi)} {unit}
        </span>
      </div>
      <small>
        {cursor !== undefined && data.active_mask?.[cursor] !== false
          ? t('取样', 'Probe') + ' ' + f(values[cursor]) + ' ' + unit + coordinate(cursor)
          : data.cols + ' × ' + data.rows + t(' · 顶视图', '· Top view')}{' '}
        {data.device}
      </small>
    </div>
  );
}
function Wave({ si }: { si: NonNullable<Report['si']> }) {
  const values = [...si.voltage_v, ...(si.input_v ?? [])];
  const lo = values.reduce((a, b) => Math.min(a, b), 0),
    hi = values.reduce((a, b) => Math.max(a, b), 0.01);
  const duration = si.time_ns.at(-1) ?? 1;
  const points = (v: number[]) =>
    v
      .map((volts, i) =>
        [55 + (si.time_ns[i] / duration) * 401, 174 - ((volts - lo) / (hi - lo)) * 146].join(','),
      )
      .join(' ');
  return (
    <svg
      viewBox="0 0 480 210"
      role="img"
      aria-label={t('接收端阶跃响应', 'Receiver step response')}
    >
      {[0, 1, 2, 3, 4].map((i) => (
        <g key={i}>
          <line x1="55" x2="456" y1={28 + 36.5 * i} y2={28 + 36.5 * i} stroke="#d4dfe6" />
          <text x="45" y={32 + 36.5 * i} textAnchor="end">
            {f(hi - ((hi - lo) * i) / 4, 2)}
          </text>
          <text x={55 + 100 * i} y="198" textAnchor="middle">
            {f((duration * i) / 4, 2)}
          </text>
        </g>
      ))}
      <text x="35" y="15">
        V
      </text>
      <text x="459" y="181">
        ns
      </text>
      {si.input_v && (
        <polyline
          points={points(si.input_v)}
          fill="none"
          stroke="#8799ab"
          strokeWidth="1.7"
          strokeDasharray="5 3"
        />
      )}
      <polyline points={points(si.voltage_v)} fill="none" stroke="#007b8b" strokeWidth="2.4" />
    </svg>
  );
}
function Results({ report: r }: { report: Report }) {
  const [page, select] = useState<Exclude<Mode, 'all' | 'board'>>(
    r.si ? 'si' : r.pi ? 'pi' : r.emc ? 'emc' : 'thermal',
  );
  const ch = r[page];
  const signal = page === 'si' && r.si?.verdict ? r.si : undefined;
  const model = signal && siModel(signal);
  return (
    <div className="sim-results">
      <div className="sim-tabs">
        {(['si', 'pi', 'emc', 'thermal'] as const).map(
          (k) =>
            r[k] && (
              <button key={k} aria-pressed={page === k} onClick={() => select(k)}>
                {k === 'si' && r.si?.verdict ? (
                  <span data-si={r.si.verdict.level} aria-label={siLabel(r.si)}>
                    {r.si.verdict.level === 'PASS' ? '✓' : '⚠'}
                  </span>
                ) : (
                  <span className={r[k].passed ? 'ok' : 'fail'}>{r[k].passed ? '✓' : '!'}</span>
                )}{' '}
                {titles[k]()}
              </button>
            ),
        )}
      </div>
      <div className="sim-status">
        <b>{titles[page]()}</b>
        {signal ? (
          <span data-si={signal.verdict?.level}>
            {siLabel(signal)} ·{' '}
            {(signal.verdict?.nominal_passed ?? signal.passed)
              ? t('标称值在限值内', 'Nominal within limits')
              : t('标称超限', 'Nominal over limit')}
            {model && ' · ' + model}
          </span>
        ) : (
          <span className={ch?.passed ? 'ok' : 'fail'}>
            {ch?.passed
              ? t('满足本次阈值', 'Within threshold')
              : ch?.message
                ? t('未完成', 'Incomplete')
                : t('超出本次阈值', 'Above threshold')}
          </span>
        )}
        <small>{ch?.backend?.toUpperCase()}</small>
      </div>
      {ch?.message && <p className="fail">{simulationText(ch.message)}</p>}
      {page === 'si' && r.si && (
        <>
          <Wave si={r.si} />
          {r.si.stackup?.sections_by_layer && (
            <details>
              <summary>{t('分层传输线参数', 'Transmission lines by layer')}</summary>
              <table>
                <thead>
                  <tr>
                    <th>{t('铜层', 'Layer')}</th>
                    <th>{t('参考层', 'Reference')}</th>
                    <th>{t('间距 mm', 'Gap mm')}</th>
                    <th>{t('铜厚 μm', 'Copper μm')}</th>
                    <th>εr</th>
                  </tr>
                </thead>
                <tbody>
                  {r.si.stackup.sections_by_layer.map((v) => (
                    <tr key={v.layer}>
                      <td>{v.layer}</td>
                      <td>
                        {v.reference_layer ?? t('板外', 'External')}
                        {v.reference_assumed && t('（假定）', ' (assumed)')}
                      </td>
                      <td>{f(v.dielectric_mm, 4)}</td>
                      <td>{f(v.copper_um, 2)}</td>
                      <td>{f(v.er, 2)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
              {r.si.stackup.sections_by_layer.some((v) => v.internal) && (
                <p>
                  {t(
                    '内层按单参考面等效微带筛查，未计算双参考面带状线及跨层耦合。',
                    'Inner traces use an equivalent microstrip with one reference plane. Stripline effects and interlayer coupling are excluded.',
                  )}
                </p>
              )}
            </details>
          )}
          <p>
            {t(
              '虚线为激励，实线为接收端电压。按路径分段近似，不含完整器件及连接器模型。',
              'Dashed line shows the stimulus, solid line the receiver. The segmented path model omits detailed part and connector models.',
            )}
          </p>
          <p>
            {t('延时', 'Delay')} {f(r.si.delay_ps, 1)} {t('ps　过冲', 'ps · Overshoot')}{' '}
            {siNumber(r.si.overshoot_pct, r.si.max_overshoot_pct)} {t('%　偏斜', '% · Skew')}{' '}
            {siNumber(r.si.skew_ps, r.si.max_skew_ps)} ps
          </p>
          <SignalDetails data={r.si} open={r.si.verdict?.level !== 'PASS'} />
        </>
      )}
      {page === 'pi' && r.pi && (
        <>
          <p>
            {t('最大压降', 'Max drop')} {f(r.pi.max_drop_mv)} {t('mV　铜损', 'mV · Copper loss')}{' '}
            {f(r.pi.copper_loss_w * 1000)} mW
          </p>
          <table>
            <thead>
              <tr>
                <th>{t('负载', 'Load')}</th>
                <th>{t('电流 mA', 'Current mA')}</th>
                <th>{t('压降 mV', 'Drop mV')}</th>
              </tr>
            </thead>
            <tbody>
              {r.pi.loads?.map((load, i) => (
                <tr key={i}>
                  <td>{load.pad}</td>
                  <td>{f(load.current_a * 1000, 2)}</td>
                  <td>{f(load.drop_mv)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p>
            {t(
              '按走线和过孔电阻求直流压降。未包含稳压器动态响应、平面及返回地压降。',
              'DC drop from trace and via resistance. Regulator dynamics, planes and ground drop are excluded.',
            )}
          </p>
        </>
      )}
      {page === 'emc' && r.emc && (
        <>
          <MapView data={r.emc} kind="emc" />
          <p>
            {t('峰值', 'Peak')} {f(r.emc.peak_ut)} {t('μT　坐标', 'μT · Position')}{' '}
            {r.emc.peak_xyz_mm?.map((n) => f(n, 2)).join('，')} mm
          </p>
          <p>
            {t(
              '准静态磁场模型。差分线等幅反向，单端线采用镜像回流。单层板假定板外参考面，跨层回流按参考铜和跨接孔估计。未评估远场和抗扰度。',
              'Quasistatic model with opposite currents for pairs and ideal mirrored returns for single-ended signals. Single-layer boards assume an external plane. Layer transitions use the reference copper and its connecting vias. Far field and immunity are outside its scope.',
            )}
          </p>
        </>
      )}
      {page === 'thermal' && r.thermal?.temperatures_c && (
        <>
          <MapView data={r.thermal} kind="thermal" />
          <p>
            {t('板面最高', 'Peak board temperature')} {f(r.thermal.max_temp_c, 2)}{' '}
            {t(
              '°C。二维稳态导热按各层铜厚及覆盖率计算，假定厚度方向等温。芯片结温需结合封装热阻复核。',
              '°C. The steady-state 2D model combines copper thickness and coverage per layer and assumes equal temperatures through the stack. Check junction temperatures using package thermal resistance.',
            )}
          </p>
        </>
      )}
      {(page === 'thermal' || page === 'emc') && r[page]?.fallback && (
        <small>{r[page]?.fallback}</small>
      )}
    </div>
  );
}
type Session = {
  mode: Mode;
  cfg: Config;
  extra: Record<string, unknown>;
  sources: Record<string, string>;
  report?: Report;
  records: Evidence[];
  name: string;
  archive: ArchiveStatus;
  path: string | null;
};
// Preserve inputs when switching pages within an open document. Bound retained
// full-resolution meshes by limiting the history and inactive sessions.
const sessions = new Map<string, Session>();
export default function SimulationPanel({
  doc,
  close,
  refresh,
  locate,
  focus,
  powerNet,
}: Pick<ReviewProps, 'refresh' | 'locate'> & {
  doc: Doc;
  close: () => void;
  focus?: SimulationFocus;
  powerNet?: string;
}) {
  const [saved] = useState(() => sessions.get(doc.id));
  const [archive, status] = useState<ArchiveStatus>(
    !doc.path ? 'temporary' : saved?.path === doc.path ? saved.archive : 'loading',
  );
  const loading = archive === 'loading';
  const [clearing, confirmClear] = useState(false);
  const [mode, choose] = useState<Mode>(
    focus && focus !== 'compare' ? 'board' : (saved?.mode ?? 'all'),
  );
  const [screen, view] = useState<'results' | 'compare' | 'gaps'>(
    focus === 'compare' || focus === 'gaps' ? focus : 'results',
  );
  const [records, record] = useState<Evidence[]>(saved?.records ?? []);
  const [name, rename] = useState(saved?.name ?? '');
  const [sources, cite] = useState<Record<string, string>>(
    () =>
      saved?.sources ??
      Object.fromEntries(
        ((doc.data.parameters as { simulation?: Config })?.simulation?.heat_sources instanceof Array
          ? (doc.data.parameters as { simulation: Config }).simulation.heat_sources
          : []
        )
          .filter((source) => typeof source?.reference === 'string')
          .map((v) => [v.reference, t('文档工况', 'Document preset')]),
      ),
  );
  const [busy, wait] = useState(false),
    [message, notify] = useState('');
  const [report, show] = useState<Report | undefined>(
    saved?.report?.mode === mode ? saved.report : undefined,
  );
  const inputs = useMemo(() => simulationInputs(doc), [doc.data]);
  const { pads, refs, nets } = inputs;
  const [cfg, set] = useState<Config>(() => saved?.cfg ?? inputs.defaults);
  const [extra, setExtra] = useState<Record<string, unknown>>(() => {
    if (saved) return saved.extra;
    const preset = (doc.data.parameters as { simulation?: Record<string, unknown> })?.simulation;
    const state: Record<string, unknown> = {
      ...boardDefaults,
      ground_loads: null,
      ground_source: null,
      ground_net: 'GND',
      copper_temp_c: null,
      electrothermal: true,
    };
    for (const k of Object.keys(state)) {
      const v = preset?.[k];
      if (typeof v === 'number' && Number.isFinite(v) && typeof state[k] === 'number') state[k] = v;
      if ((k === 'ground_net' || k === 'ground_source') && typeof v === 'string') state[k] = v;
      if (
        (k === 'electrothermal' && typeof v === 'boolean') ||
        (k === 'copper_temp_c' && typeof v === 'number')
      )
        state[k] = v;
      if (
        (k === 'rail_loads' || k === 'ground_loads') &&
        Array.isArray(v) &&
        v.every((a) => typeof a?.pad === 'string' && Number.isFinite(a.current_a))
      )
        state[k] = v;
      if (k === 'pdn' && v && typeof v === 'object') {
        state[k] = {
          ...boardDefaults.pdn,
          ...('capacitors' in v && typeof v.capacitors === 'object' && v.capacitors
            ? {
                capacitors: Object.fromEntries(
                  Object.entries(v.capacitors).map(([ref, obj]) => [
                    ref,
                    Object.fromEntries(
                      Object.entries(obj ?? {}).filter(
                        ([key, x]) =>
                          ['farads', 'esr_mohm', 'esl_nh'].includes(key) && Number.isFinite(x),
                      ),
                    ),
                  ]),
                ),
              }
            : {}),
          ...Object.fromEntries(
            Object.entries(v).filter(
              ([key, x]) => Object.hasOwn(boardDefaults.pdn, key) && Number.isFinite(x),
            ),
          ),
        };
      }
    }
    return state;
  });
  const [planning, setPlanning] = useState(false);
  useEffect(() => {
    if (
      !saved &&
      !(doc.data.parameters as { simulation?: Config })?.simulation &&
      cfg.heat_sources.length
    )
      cite(
        Object.fromEntries(
          cfg.heat_sources.map((h) => [h.reference, t('示例假设', 'Example assumption')]),
        ),
      );
  }, []);
  useEffect(() => {
    if (!doc.path || !loading) return;
    let active = true;
    readCases(doc.path)
      .then((rows) => {
        if (active) {
          record(rows);
          status('local');
        }
      })
      .catch(() => {
        if (active) status('unavailable');
      });
    return () => {
      active = false;
    };
  }, [doc.path, loading]);
  useEffect(() => {
    sessions.delete(doc.id);
    sessions.set(doc.id, {
      mode,
      cfg,
      extra,
      sources,
      report,
      records,
      name,
      archive,
      path: doc.path,
    });
    if (sessions.size > 4) sessions.delete(sessions.keys().next().value!);
  }, [doc.id, doc.path, mode, cfg, extra, sources, report, records, name, archive]);
  async function clearHistory() {
    if (!clearing) {
      confirmClear(true);
      return;
    }
    confirmClear(false);
    wait(true);
    try {
      if (doc.path) status(await saveCases(doc.path, []));
      record([]);
    } catch {
      notify(t('无法清除本机仿真历史。', 'Could not clear simulation history on this device.'));
    } finally {
      wait(false);
    }
  }
  function jump(target: string) {
    requestAnimationFrame(() => {
      const el = document.querySelector<HTMLElement>(
        '#sim-params [data-sim-focus="' + target + '"]',
      );
      if (!el) return;
      const details = el.closest('details');
      if (details) details.open = true;
      el.scrollIntoView({ block: 'start' });
      const control = el.matches('input,select')
        ? el
        : el.nextElementSibling?.querySelector<HTMLElement>('input,select');
      control?.focus({ preventScroll: true });
    });
  }
  useEffect(() => {
    if (focus === 'heat' || focus === 'signal' || focus === 'loads' || focus === 'model')
      jump(focus);
  }, [focus]);
  const missingSource = cfg.heat_sources.some(
    (v) => !Object.hasOwn(sources, v.reference) || !sources[v.reference].trim(),
  );
  const invalidHeat = cfg.heat_sources.some((v) => !Number.isFinite(v.watts) || v.watts < 0);
  function addHeat(reference: string) {
    if (!refs.includes(reference) || cfg.heat_sources.some((v) => v.reference === reference))
      return;
    update({ heat_sources: [...cfg.heat_sources, { reference, watts: NaN }] });
    cite({ ...sources, [reference]: '' });
    view('results');
    jump('heat-' + cfg.heat_sources.length);
  }
  function addLoad(pad: string) {
    const entries = (extra.rail_loads ?? []) as { pad: string; current_a: number }[];
    if (entries.some((load) => load.pad === pad)) return;
    setExtra({ ...extra, rail_loads: [...entries, { pad, current_a: NaN }] });
    view('results');
    show(undefined);
    notify('');
    jump('rail_loads-' + entries.length);
  }
  function update(v: Partial<Config>) {
    set({ ...cfg, ...v });
    show(undefined);
    notify('');
  }
  const select = (
    label: string,
    value: string,
    opts: string[],
    change: (v: string) => void,
    blank = false,
  ) => (
    <label>
      {label}
      <select value={value} onChange={(e) => change(e.target.value)}>
        {blank && <option value="">{t('单端', 'Single-ended')}</option>}
        {!opts.includes(value) && (!blank || value) && (
          <option value={value} disabled>
            {value ? value + t(' · 未找到', '· Missing') : t('请选择', 'Select')}
          </option>
        )}
        {opts.map((k) => (
          <option key={k} value={k}>
            {k}
          </option>
        ))}
      </select>
    </label>
  );
  const numbers = (...keys: Key[]) =>
    keys.map((k) => (
      <label key={k}>
        {fields[k][0]()}
        <input
          type="number"
          step="any"
          required
          value={Number.isNaN(cfg[k]) ? '' : cfg[k]}
          onChange={(e) => update({ [k]: e.target.valueAsNumber })}
        />
      </label>
    ));
  const has = (...m: Mode[]) => mode === 'all' || mode === 'board' || m.includes(mode);
  const stale = report && (report.revision !== doc.revision || report.document_id !== doc.id);
  async function run(revision = doc.revision) {
    if (loading || busy || planning) return;
    confirmClear(false);
    if (has('thermal') && (invalidHeat || missingSource)) {
      notify(t('请为已添加的热源填写功耗和数据来源。', 'Enter watts and a data source for each selected heat source.'));
      jump('heat');
      return;
    }
    wait(true);
    notify('');
    show(undefined);
    try {
      const params: Record<string, unknown> = {
        ...cfg,
        ...(mode === 'board'
          ? { ground_loads: null, ground_source: null, copper_temp_c: null, ...extra }
          : {}),
        document_id: doc.id,
        expected_revision: revision,
        mode,
      };
      if (copperNames(doc.data).length > 2) delete params.dielectric_mm;
      if (!cfg.negative_net)
        for (const k of ['negative_net', 'negative_from_pad', 'negative_to_pad']) {
          if (mode === 'board') params[k] = null;
          else delete params[k];
        }
      const result = await request<Report>('board.simulate', params);
      if (result.document_id !== doc.id || result.revision !== revision)
        throw Error(t('结果文档或修订不符。', 'Unexpected result document or revision.'));
      show(result);
      const id = (records[0]?.id ?? 0) + 1;
      const inputs = await inputHash(result).catch(() => undefined);
      const next = [
        {
          id,
          name: name.trim() || titles[mode](),
          timestamp: Date.now(),
          inputs,
          result,
          sources: Object.fromEntries(
            cfg.heat_sources.map((v) => [v.reference, sources[v.reference]]),
          ),
        },
        ...records,
      ].slice(0, 4);
      record(next);
      if (doc.path) {
        try {
          status(inputs ? await saveCases(doc.path, next) : 'unavailable');
        } catch {
          status('unavailable');
        }
      }
      if (screen !== 'gaps' || mode !== 'board') view('results');
    } catch (e) {
      notify(String(e));
    } finally {
      wait(false);
    }
  }
  return (
    <Dialog title={t('板级仿真', 'Board simulation')} close={close} wide>
      <div className="sim-panel">
        <div className="sim-tools">
          <select
            aria-label={t('仿真类型', 'Analysis')}
            value={mode}
            disabled={busy || planning}
            onChange={(e) => {
              choose(e.target.value as Mode);
              view('results');
              show(undefined);
              notify('');
            }}
          >
            {Object.entries(titles).map(([k, v]) => (
              <option key={k} value={k}>
                {v()}
              </option>
            ))}
          </select>
          <select
            aria-label={t('计算后端', 'Compute backend')}
            value={cfg.backend}
            disabled={busy || planning}
            onChange={(e) => update({ backend: e.target.value })}
          >
            <option value="auto">{t('自动选择计算后端', 'Auto')}</option>
            <option value="metal">{t('Metal 加速场计算', 'Metal fields')}</option>
            <option value="cpu">{t('仅 CPU', 'CPU only')}</option>
          </select>
          <button
            type="button"
            aria-pressed={mode === 'board'}
            disabled={busy || planning}
            onClick={() => {
              choose('board');
              view('results');
              show(undefined);
              notify('');
            }}
          >
            {t('整板扫描', 'Scan board')}
          </button>
          <button
            disabled={busy || planning}
            aria-pressed={screen === 'results'}
            onClick={() => view('results')}
          >
            {t('仿真结果', 'Results')}
          </button>
          <button
            disabled={busy || planning}
            aria-pressed={screen === 'gaps'}
            onClick={() => {
              if (mode !== 'board') {
                choose('board');
                show(undefined);
              }
              view('gaps');
            }}
          >
            {t('覆盖缺项', 'Coverage gaps')}
          </button>
          <button
            disabled={busy || planning}
            aria-pressed={screen === 'compare'}
            onClick={() => view('compare')}
          >
            {t('工况对比', 'Compare cases')}
          </button>
          <span>
            {doc.name} · R{doc.revision}
          </span>
        </div>
        <div className="sim-workspace">
          <form
            id="sim-params"
            onSubmit={(e) => {
              e.preventDefault();
              void run();
            }}
          >
            <fieldset disabled={busy || planning}>
              <label className="sim-case-label">
                {t('工况名称', 'Case name')}
                <input
                  value={name}
                  maxLength={80}
                  placeholder={t('例如满载、待机', 'e.g. Full load or standby')}
                  onChange={(e) => rename(e.target.value)}
                />
              </label>
              <small
                className={
                  'sim-case-label sim-archive ' +
                  (['oversize', 'unavailable'].includes(archive) ? 'fail' : '')
                }
                role="status"
              >
                {archive === 'loading'
                  ? t('正在读取本机记录…', 'Loading local results…')
                  : archive === 'temporary'
                    ? t(
                        '未保存板图，工况仅保留在本次会话。',
                        'Unsaved board. Cases stay in this session.',
                      )
                    : archive === 'local'
                      ? t('本机保留此板最近四次结果。', 'Last four results kept on this device.')
                      : archive === 'oversize'
                        ? t(
                            '记录超过 24 MiB。本次结果仅在当前会话可用。',
                            'History exceeds 24 MiB. Current results are session-only.',
                          )
                        : t(
                            '本机存储不可用，本次结果仅在当前会话可用。',
                            'Local history unavailable. Current results are session-only.',
                          )}
                {records.length > 0 && (
                  <button type="button" disabled={loading} onClick={() => void clearHistory()}>
                    {clearing
                      ? t('确认清除历史', 'Confirm deletion')
                      : t('清除历史', 'Clear history')}
                  </button>
                )}
                {clearing && (
                  <button type="button" onClick={() => confirmClear(false)}>
                    {t('取消', 'Cancel')}
                  </button>
                )}
              </small>
              <div className="sim-jump">
                {has('si', 'emc') && (
                  <button type="button" onClick={() => jump('signal')}>
                    {t('激励', 'Stimulus')}
                  </button>
                )}
                {has('pi', 'thermal') && (
                  <button type="button" onClick={() => jump('loads')}>
                    {t('负载', 'Loads')}
                  </button>
                )}
                {has('thermal') && (
                  <button type="button" onClick={() => jump('heat')}>
                    {t('热源', 'Sources')}
                  </button>
                )}
                {mode === 'board' && (
                  <button type="button" onClick={() => jump('model')}>
                    {t('模型', 'Models')}
                  </button>
                )}
              </div>
              {!(doc.data.parameters as { simulation?: unknown })?.simulation && (
                <small style={{ gridColumn: '1 / -1' }}>
                  {t(
                    '当前文档未预设工况。初始负载 0.1 A 和热源 0.25 W 为示例，需按实际用量填写。',
                    'No preset. Replace the example 0.1 A load and 0.25 W heat source with realistic values.',
                  )}
                </small>
              )}
              {mode === 'board' && (
                <BoardInputs
                  value={extra}
                  onChange={(v) => {
                    setExtra(v);
                    show(undefined);
                    notify('');
                  }}
                  pads={[...pads.values()].flat().sort()}
                />
              )}
              {has('si', 'emc') && (
                <>
                  <h4 data-sim-focus="signal">{t('信号路径', 'Signal path')}</h4>
                  {select(t('信号网络', 'Signal net'), cfg.signal_net, nets, (k) =>
                    update({
                      signal_net: k,
                      ...(k === cfg.negative_net ? { negative_net: '' } : {}),
                      from_pad: pads.get(k)?.[0] ?? '',
                      to_pad: pads.get(k)?.[1] ?? '',
                    }),
                  )}
                  {select(
                    t('返回网络', 'Return net'),
                    cfg.negative_net,
                    nets.filter((n) => n !== cfg.signal_net),
                    (k) =>
                      update({
                        negative_net: k,
                        negative_from_pad: pads.get(k)?.[0] ?? '',
                        negative_to_pad: pads.get(k)?.[1] ?? '',
                      }),
                    true,
                  )}
                  {select(
                    t('信号起点', 'Signal source'),
                    cfg.from_pad,
                    pads.get(cfg.signal_net) ?? [],
                    (v) => update({ from_pad: v }),
                  )}
                  {select(
                    t('信号终点', 'Signal target'),
                    cfg.to_pad,
                    pads.get(cfg.signal_net) ?? [],
                    (v) => update({ to_pad: v }),
                  )}
                  {cfg.negative_net && (
                    <>
                      {select(
                        t('负线起点', 'Negative source'),
                        cfg.negative_from_pad,
                        pads.get(cfg.negative_net) ?? [],
                        (v) => update({ negative_from_pad: v }),
                      )}
                      {select(
                        t('负线终点', 'Negative target'),
                        cfg.negative_to_pad,
                        pads.get(cfg.negative_net) ?? [],
                        (v) => update({ negative_to_pad: v }),
                      )}
                    </>
                  )}
                  {copperNames(doc.data).length <= 2 ? (
                    numbers('dielectric_mm')
                  ) : (
                    <p>
                      {t(
                        '从叠层读取参考层距离。各层指定的铜厚与介电常数优先于下方默认值。',
                        'Reference spacing comes from the stack. Layer-specific copper thickness and permittivity override the defaults below.',
                      )}
                    </p>
                  )}
                </>
              )}
              {has('si', 'pi', 'thermal') && numbers('copper_um')}
              {has('si') && (
                <>
                  <h4>{t('阶跃响应', 'Step response')}</h4>
                  {numbers(
                    'er',
                    'rise_ns',
                    'step_v',
                    'source_ohm',
                    'load_ohm',
                    'load_pf',
                    'max_overshoot_pct',
                    'max_skew_ps',
                  )}
                </>
              )}
              {has('emc') && (
                <>
                  <h4>{t('磁近场', 'Magnetic near field')}</h4>
                  {numbers('signal_current_ma', 'probe_mm', 'probe_samples', 'max_field_ut')}
                </>
              )}
              {has('pi', 'thermal') && (
                <>
                  <h4 data-sim-focus="loads">{t('电源与负载', 'Supply and loads')}</h4>
                  {select(t('电源网络', 'Supply net'), cfg.net, nets, (k) =>
                    update({
                      net: k,
                      source: pads.get(k)?.[0] ?? '',
                      loads: [{ pad: pads.get(k)?.[1] ?? '', current_a: 0.1 }],
                    }),
                  )}
                  {select(t('源焊盘', 'Source pad'), cfg.source, pads.get(cfg.net) ?? [], (v) =>
                    update({ source: v }),
                  )}
                  {numbers('via_plating_um', 'max_drop_mv')}
                  {cfg.loads.map((a, i) => (
                    <div className="sim-row" key={i}>
                      {select(t('负载焊盘', 'Load pad'), a.pad, pads.get(cfg.net) ?? [], (pad) =>
                        update({ loads: cfg.loads.map((b, j) => (i === j ? { ...a, pad } : b)) }),
                      )}
                      <label>
                        {t('电流 A', 'Current A')}
                        <input
                          type="number"
                          required
                          min="0"
                          step="any"
                          value={Number.isNaN(a.current_a) ? '' : a.current_a}
                          onChange={(e) =>
                            update({
                              loads: cfg.loads.map((b, j) =>
                                i === j ? { ...a, current_a: e.target.valueAsNumber } : b,
                              ),
                            })
                          }
                        />
                      </label>
                      <button
                        type="button"
                        aria-label={t('删除负载', 'Remove load')}
                        onClick={() => update({ loads: cfg.loads.filter((_, j) => i !== j) })}
                      >
                        −
                      </button>
                    </div>
                  ))}
                  <button
                    type="button"
                    onClick={() =>
                      update({
                        loads: [
                          ...cfg.loads,
                          {
                            pad:
                              pads
                                .get(cfg.net)
                                ?.find(
                                  (k) => k !== cfg.source && !cfg.loads.some((l) => l.pad === k),
                                ) ?? '',
                            current_a: 0.05,
                          },
                        ],
                      })
                    }
                  >
                    {t('＋ 负载', '＋ Load')}
                  </button>
                </>
              )}
              {has('thermal') && (
                <>
                  <h4 data-sim-focus="heat">
                    {t('散热与器件功耗', 'Cooling and component losses')}
                  </h4>
                  {numbers('ambient_c', 'convection_w_m2k', 'max_temp_c')}
                  {cfg.heat_sources.map((a, i) => (
                    <div className="sim-row sim-heat" key={i}>
                      {select(
                        t('位号', 'Ref'),
                        a.reference,
                        refs.filter(
                          (ref) => !cfg.heat_sources.some((v, j) => i !== j && v.reference === ref),
                        ),
                        (reference) => {
                          cite({ ...sources, [reference]: '' });
                          update({
                            heat_sources: cfg.heat_sources.map((v, j) =>
                              i === j ? { reference, watts: NaN } : v,
                            ),
                          });
                        },
                      )}
                      <label>
                        {t('功耗 W', 'Power W')}
                        <input
                          data-sim-focus={'heat-' + i}
                          type="number"
                          required
                          min="0"
                          step="any"
                          value={Number.isFinite(a.watts) ? a.watts : ''}
                          onChange={(e) =>
                            update({
                              heat_sources: cfg.heat_sources.map((v, j) =>
                                i === j ? { ...a, watts: e.target.valueAsNumber } : v,
                              ),
                            })
                          }
                        />
                      </label>
                      <button
                        type="button"
                        aria-label={t('删除热源', 'Remove heat source')}
                        onClick={() =>
                          update({ heat_sources: cfg.heat_sources.filter((_, j) => i !== j) })
                        }
                      >
                        −
                      </button>
                      <label className="sim-case-label">
                        {t('功耗来源', 'Data source')}
                        <input
                          required
                          maxLength={200}
                          value={Object.hasOwn(sources, a.reference) ? sources[a.reference] : ''}
                          placeholder={t(
                            '实测、手册或假设',
                            'Measurement, datasheet or assumption',
                          )}
                          onChange={(e) => {
                            cite({ ...sources, [a.reference]: e.target.value });
                            show(undefined);
                          }}
                        />
                      </label>
                    </div>
                  ))}
                  <button
                    type="button"
                    disabled={
                      !refs.some((ref) => !cfg.heat_sources.some((a) => a.reference === ref))
                    }
                    onClick={() =>
                      addHeat(
                        refs.find((ref) => !cfg.heat_sources.some((a) => a.reference === ref))!,
                      )
                    }
                  >
                    {t('＋ 热源', '＋ Heat source')}
                  </button>
                  {(missingSource || invalidHeat) && (
                    <small className="sim-case-label fail">
                      {t('请补全已添加热源的功耗和来源。', 'Enter watts and a data source for the selected heat sources.')}
                    </small>
                  )}
                </>
              )}
            </fieldset>
          </form>
          <section aria-live="polite">
            {busy ? (
              <p>
                {t('正在对 R', 'Solving R')}
                {doc.revision} {t('求解…', '…')}
              </p>
            ) : loading ? (
              <p>{t('正在读取历史…', 'Loading history…')}</p>
            ) : screen === 'compare' ? (
              <Comparison
                records={records}
                revision={doc.revision}
                draw={(data, scale, selected, onProbe) => (
                  <MapView
                    data={data}
                    kind="thermal"
                    scale={scale}
                    selected={selected}
                    onProbe={onProbe}
                  />
                )}
              />
            ) : screen === 'gaps' && report?.coverage ? (
              <GapReview
                report={report as BoardReport}
                canEdit={!stale && !planning}
                addHeat={addHeat}
                addLoad={addLoad}
                locateNet={(net) =>
                  locate(
                    {
                      code: 'COVERAGE_GAP',
                      message: net,
                      object_ids: doc.data.objects.filter((o) => o.net === net).map((o) => o.id),
                    },
                    report,
                  )
                }
              />
            ) : report ? (
              <>
                {report.coverage ? (
                  <BoardReview
                    doc={doc}
                    report={report as BoardReport}
                    refresh={refresh}
                    locate={locate}
                    stale={!!stale}
                    setPlanning={setPlanning}
                    initialPower={focus === 'power'}
                    powerNet={powerNet}
                    rerun={run}
                    map={(data, kind) => <MapView data={data} kind={kind} />}
                  />
                ) : (
                  <Results report={report} />
                )}
                {stale && (
                  <p className="fail">
                    {t('板图已变动，请重新仿真。', 'Board changed. Recalculate.')}
                  </p>
                )}
              </>
            ) : (
              <>
                {!!records.length && (
                  <p className="sim-stale">
                    {t(
                      '暂无匹配当前输入的结果。请重新计算，或在工况对比中查看历史记录。',
                      'No current result. Recalculate or compare previous runs.',
                    )}
                  </p>
                )}
                {focus === 'power' && (
                  <p>
                    {t(
                      '运行整板扫描，再预览供电优化。',
                      'Run a board scan to preview power optimization.',
                    )}
                    　{powerNet}
                  </p>
                )}
                <h3>
                  {mode === 'board'
                    ? t('整板扫描与供电优化', 'Board scan and power optimization')
                    : t('在当前板图上计算', 'Analyze the current board')}
                </h3>
                {mode === 'board' && (
                  <p>
                    {t(
                      '扫描供电链、信号端点、回流缺口与温升，按网络标记覆盖范围。未指定的驱动端将自动推断。请核实负载及功耗，扫描本身不会改动板图。完成后可在供电页预览修改。',
                      'Scan power distribution, signal endpoints, return gaps and temperature. Unspecified drivers are inferred. Verify loads and heat sources. The scan preserves the board. Preview proposed changes in Power.',
                    )}
                  </p>
                )}
                <p>
                  {t(
                    '选取信号的起止焊盘和电源负载，按实际叠层、终端和散热条件调整参数。示例阈值仅供设计筛查。',
                    'Select signal endpoints and supply loads. Set the stackup, termination and cooling parameters. Example limits are for screening.',
                  )}
                </p>
                <p>
                  {t(
                    'Metal 加速磁场和热场，信号及直流网络由 CPU 求解。结果仅对应当前工况，不能据此判定法规符合性。',
                    'Metal accelerates the thermal and magnetic fields. Signal and DC analysis use the CPU. Results apply to this case only and do not establish regulatory compliance.',
                  )}
                </p>
              </>
            )}
            {report && stale && screen !== 'results' && (
              <p className="fail">{t('板图已变动，请重新仿真。', 'Board changed. Recalculate.')}</p>
            )}
            {message && <p className="sim-msg">{simulationText(message)}</p>}
          </section>
        </div>
        <div className="dialog-actions">
          <button
            disabled={!report || !!stale || busy || planning || screen === 'compare'}
            onClick={() =>
              void save(
                new Blob([JSON.stringify(report, null, 2)], { type: 'application/json' }),
                doc.name.replace(/\.[^.]+$/, '') + '-simulation',
                'json',
              )
                .then(notify)
                .catch((e) => notify(String(e)))
            }
          >
            {t('导出报告', 'Export report')}
          </button>
          <button
            className="primary"
            type="submit"
            form="sim-params"
            disabled={
              busy || planning || loading || (has('thermal') && (invalidHeat || missingSource))
            }
          >
            {busy ? t('正在计算…', 'Calculating…') : t('运行仿真', 'Run simulation')}
          </button>
        </div>
      </div>
    </Dialog>
  );
}
