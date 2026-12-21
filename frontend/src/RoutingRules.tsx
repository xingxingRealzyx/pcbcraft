import { useState } from 'react';
import { request } from './bridge';
import { Icon } from './shared';
import { t } from './i18n';
import { simulationText } from './simulationText';
import { MM, type Doc, type Obj } from './model';
import { type Draft, type Layer, networkList, rulesOf } from './boardRules';
import { GeometryPreview, StackPreview } from './EngineeringPreview';
import profiles from '../../rules/routing-profiles.json';
import './RoutingRules.css';

type Waiver = { net: string; object_id: string; code: string; reason: string };
type Style = {
  octilinear?: boolean;
  uniform_width?: boolean;
  via_straight?: boolean;
  pad_exit_orthogonal?: boolean;
  avoid_pad_rows?: boolean;
  body_edge_nm?: number;
  severity?: 'warning' | 'error';
  min_bend_deg?: number;
  min_segment_nm?: number;
  max_vias?: number;
  max_detour_ratio?: number;
  neck_max_nm?: number;
  min_layer_run_nm?: number;
  parallel_gap_widths?: number;
  parallel_min_overlap_nm?: number;
  grid_nm?: number;
  pad_grid_nm?: number;
};
export type RoutingFields = {
  routing_style?: Style & { overrides?: (Style & { nets: string[] })[]; waivers?: Waiver[] };
  clock_nets?: string[];
  routing_groups?: {
    name: string;
    nets: string[];
    layer?: string;
    max_skew_nm?: number;
    max_delay_ps?: number;
    min_gap?: number;
    synchronized?: boolean;
    via_axis?: string;
    corridor_nm?: number[];
    endpoints?: Record<string, [string, string]>;
  }[];
  decoupling?: {
    pad: string;
    capacitor: string;
    return_pad: string;
    max_loop_nm?: number;
    max_feed_nm?: number;
    min_farads?: number;
    ground_net?: string;
  }[];
};
type Props = {
  doc: Doc;
  draft: Draft;
  update: (d: Draft) => void;
  dirty: boolean;
  layers: Layer[];
  nets: string[];
  setBusy: (v: boolean) => void;
  fail: (s: string) => void;
  pick?: (ids: string[]) => void;
  committed: (revision: number, method: string) => Promise<void>;
};
type Item = NonNullable<Draft['routing_groups']>[number];
type Section = 'style' | 'groups' | 'bypass' | 'impedance' | 'routing';
type Issue = Waiver & { message?: string };
type Trace = {
  object_id: string;
  layer: string;
  start_nm: number[];
  end_nm: number[];
  width_nm: number;
};
type Net = {
  net: string;
  length_nm: number;
  bend_count: number;
  via_count: number;
  widths_nm: number[];
  segments: Trace[];
  vias: { object_id: string; at_nm: number[]; layers: string[] }[];
  diagnostics: Issue[];
  waived: Issue[];
  detour_ratio?: number;
  reference_gaps?: unknown[];
};
type Plan = {
  next: string;
  stages: { id: string; open: number; nets: string[]; status: string }[];
  groups: {
    name: string;
    status: string;
    errors: string[];
    skew_nm?: number;
    delay_spread_ps?: number;
  }[];
  decoupling: {
    pad: string;
    capacitor: string;
    feed_nm?: number;
    return_nm?: number;
    status: string;
    reason?: string;
  }[];
};
type Impedance = {
  width: number;
  gap: number;
  height: number;
  thickness: number;
  er: number;
  estimated_ohm: number;
  error_pct: number;
  reference_assumed: boolean;
  scope?: {
    name: string;
    layer: Layer;
    nets: string[];
    preferred_track_width: number;
    priority: number;
  };
};
type TrialMethod = 'board.beautify' | 'board.optimize_topology' | 'board.route_bus';
type Preview = {
  method: TrialMethod;
  params: Record<string, unknown>;
  trial_fingerprint: string;
  segments?: Obj[];
  measurement?: { skew_nm: number; delay_spread_ps: number };
  changed_ids?: string[];
  removed_ids?: string[];
  accepted?: boolean;
  valid?: boolean;
  rejected?: { net?: string; reason: string }[];
  before?: { nets: Net[] };
  after?: { nets: Net[] };
};
const mm = (v?: number) => (v == null ? '—' : (v / MM).toFixed(3));
const state = (s: string) =>
  ({
    pass: t('通过', 'Pass'),
    hold: t('待处理', 'Hold'),
    fail: t('未通过', 'Failed'),
    unmeasured: t('未测得', 'Unmeasured'),
    not_applicable: '—',
  })[s] ?? s;
const stageName = (s: string) =>
  ({
    placement: t('布局', 'Placement'),
    power: t('供电', 'Power'),
    ground: t('接地', 'Ground'),
    clocks: t('时钟', 'Clocks'),
    differential: t('差分', 'Pairs'),
    bus: t('总线', 'Bus'),
    signals: t('普通信号', 'Signals'),
    pour: t('覆铜', 'Pour'),
    repair: t('修复违规', 'Repair'),
    verify: t('工程验收', 'Verify'),
    decoupling: t('去耦回路', 'Bypass loops'),
  })[s] ?? s;
function NumberField({
  title,
  value,
  set,
  scale = 1,
  unit,
}: {
  unit?: string;
  title: string;
  value?: number;
  set: (n?: number) => void;
  scale?: number;
}) {
  return (
    <label data-suffix={unit}>
      {title}
      <input
        type="number"
        step="any"
        placeholder={t('未设置', 'Unset')}
        value={value == null ? '' : Number((value / scale).toPrecision(12))}
        onChange={(e) =>
          set(
            e.target.value === ''
              ? undefined
              : scale === MM
                ? Math.round(Number(e.target.value) * scale)
                : Number(e.target.value) * scale,
          )
        }
      />
    </label>
  );
}
function StyleForm({ value, update }: { value: Style; update: (s: Style) => void }) {
  return (
    <>
      <div className="rules-fields">
        {(
          [
            ['octilinear', t('水平、垂直和 45°', 'Horizontal, vertical and 45°')],
            ['uniform_width', t('连续等宽，含换层', 'Keep width across vias')],
            ['via_straight', t('换层后延续方向', 'Continue straight at vias')],
            ['avoid_pad_rows', t('避开焊盘行间穿线', 'Avoid routing through pad rows')],
            ['pad_exit_orthogonal', t('焊盘正交出线', 'Orthogonal pad exit')],
          ] as const
        ).map(([key, title]) => (
          <label className="rules-check" key={key}>
            <input
              type="checkbox"
              checked={!!value[key]}
              onChange={(e) => update({ [key]: e.target.checked })}
            />
            {title}
          </label>
        ))}
      </div>
      <div className="rules-fields">
        {(
          [
            ['min_bend_deg', t('最小内角 (°)', 'Min interior angle (°)')],
            ['min_segment_nm', t('最短段长', 'Minimum segment')],
            ['max_detour_ratio', t('最大绕行比', 'Max detour ratio')],
            ['max_vias', t('每网过孔上限', 'Via limit per net')],
            ['neck_max_nm', t('焊盘端缩颈上限', 'Max pad neck length')],
            ['min_layer_run_nm', t('换层后最短行程', 'Min layer run')],
            ['parallel_gap_widths', t('平行线间距 (×W)', 'Parallel gap (×W)')],
            ['body_edge_nm', t('沿器件外缘最小间距', 'Parallel body clearance')],
            ['parallel_min_overlap_nm', t('最小平行长度', 'Min parallel length')],
            ['grid_nm', t('走线与过孔网格', 'Trace and via grid')],
            ['pad_grid_nm', t('焊盘网格', 'Pad grid')],
          ] as const
        ).map(([key, title]) => (
          <NumberField
            key={key}
            title={title}
            value={value[key]}
            scale={key.endsWith('_nm') ? MM : 1}
            set={(x) => update({ [key]: x })}
          />
        ))}
      </div>
    </>
  );
}
function BusSketch({ group }: { group: Item }) {
  const sync = group.synchronized;
  const lanes = group.nets.slice(0, 4);
  if (!lanes.length) return null;
  const caption = sync
    ? t('同步折弯与换层示意', 'Synchronized bends and layers illustration')
    : t('变间距扇出示意', 'Variable-pitch fanout illustration');
  return (
    <svg className="rr-bus-sketch" viewBox="0 0 440 159" role="img" aria-label={caption}>
      <title>{caption}</title>
      {lanes.map((net, index) => {
        const shift = index - (lanes.length - 1) / 2;
        const y = 61.5 + shift * 23;
        const end = y + 36 + (sync ? 0 : shift * 10);
        const transition = sync && !group.layer;
        const across = transition && group.via_axis === 'x';
        const x = across ? 295 - shift * 28 : 288;
        const viaY = across ? 126 : end;
        const trace = across
          ? `M57,${y} H${x - 18} l18,18 V${viaY}`
          : `M57,${y} H144 L${144 + end - y},${end} H${transition ? x : 408}`;
        return (
          <g key={index}>
            <title>{net}</title>
            <text x="42" y={y + 4} textAnchor="end" fill="#bccce2" fontSize="12">
              {net.length > 5 ? net.slice(0, 4) + '…' : net}
            </text>
            <path
              d={trace}
              fill="none"
              stroke={group.layer === 'B.Cu' ? '#468dff' : '#ff715e'}
              strokeWidth="5"
              strokeLinejoin="round"
            />
            {transition && (
              <>
                <path
                  d={`M${x},${viaY} ${across ? 'V147' : 'H408'}`}
                  stroke="#468dff"
                  strokeWidth="5"
                />
                <circle cx={x} cy={viaY} r="6" fill="#101c2c" stroke="#ffd186" strokeWidth="4" />
              </>
            )}
            <circle cx="57" cy={y} r="6" fill="#ffd186" />
            <circle cx={across ? x : 408} cy={across ? 147 : end} r="6" fill="#ffd186" />
          </g>
        );
      })}
    </svg>
  );
}

function GroupFields({
  g,
  layers,
  change,
}: {
  g: Item;
  layers: Layer[];
  change: (d: Partial<Item>) => void;
}) {
  return (
    <>
      <div className="rules-fields">
        <label>
          {t('组名称', 'Group name')}
          <input value={g.name} onChange={(e) => change({ name: e.target.value })} />
        </label>
        <label>
          {t('网络顺序', 'Net order')}
          <input
            placeholder="D0, D1, D2"
            defaultValue={g.nets.join(', ')}
            onChange={(e) => change({ nets: networkList(e.target.value) })}
          />
        </label>
        <label>
          {t('指定铜层', 'Restrict to layer')}
          <select
            value={g.layer ?? ''}
            onChange={(e) => change({ layer: e.target.value || undefined })}
          >
            <option value="">{t('自动', 'Auto')}</option>
            {layers.map((l) => (
              <option key={l}>{l}</option>
            ))}
          </select>
        </label>
        <label>
          {t('过孔排列轴', 'Via alignment axis')}
          <select
            value={g.via_axis ?? ''}
            onChange={(e) => change({ via_axis: e.target.value || undefined })}
          >
            <option value="">{t('不限制', 'Any')}</option>
            <option value="x">X</option>
            <option value="y">Y</option>
          </select>
        </label>
        <NumberField
          title={t('最小铜间距', 'Minimum gap')}
          value={g.min_gap}
          unit="mm"
          set={(min_gap) => change({ min_gap })}
          scale={MM}
        />
        <NumberField
          title={t('最大长度差', 'Length spread')}
          value={g.max_skew_nm}
          unit="mm"
          set={(max_skew_nm) => change({ max_skew_nm })}
          scale={MM}
        />
        <NumberField
          title={t('最大时延差', 'Delay spread')}
          unit="ps"
          value={g.max_delay_ps}
          set={(max_delay_ps) => change({ max_delay_ps })}
        />
        <label className="rules-check">
          <input
            type="checkbox"
            checked={!!g.corridor_nm}
            onChange={(e) =>
              change({
                corridor_nm: e.target.checked ? [-10 * MM, -5 * MM, 10 * MM, 5 * MM] : undefined,
              })
            }
          />
          {t('约束在矩形走廊内', 'Constrain to a corridor')}
        </label>
      </div>
      {g.corridor_nm && (
        <div className="rules-fields rr-corridor">
          {['X₁', 'Y₁', 'X₂', 'Y₂'].map((title, i) => (
            <NumberField
              key={title}
              title={title}
              value={g.corridor_nm?.[i]}
              scale={MM}
              set={(n) =>
                change({ corridor_nm: g.corridor_nm?.map((v, j) => (i === j ? (n ?? 0) : v)) })
              }
            />
          ))}
        </div>
      )}
      <aside className="rr-lanes">
        <label className="rules-check">
          <input
            type="checkbox"
            checked={!!g.synchronized}
            onChange={(e) => change({ synchronized: e.target.checked })}
          />
          {t('同步折弯与换层', 'Synchronized bends and layers')}
        </label>
        <BusSketch group={g} />
        <p>
          {t(
            '各线位移需相同。针序一致但间距不同时，可关闭同步以变间距扇出。',
            'Use equal offsets. For ordered pads at different pitches, disable sync to allow fanout.',
          )}
        </p>
        <details open>
          <summary>{t('多端网络的测量端点', 'Multi-drop endpoints')}</summary>
          <p>
            {g.nets.length
              ? t('为每条多端网络填写两个焊盘编号。', 'Enter two pad IDs for each multi-drop net.')
              : t('先在网络顺序中填写网络。', 'Enter the nets in Net order first.')}
          </p>
          {g.nets.map((net) => (
            <label key={net}>
              {net}
              <input
                placeholder="U1-1, U2-3"
                defaultValue={g.endpoints?.[net]?.join(', ')}
                onChange={(e) => {
                  const endpoints = { ...g.endpoints };
                  const ends = networkList(e.target.value);
                  if (ends.length) endpoints[net] = ends as [string, string];
                  else delete endpoints[net];
                  change({ endpoints });
                }}
              />
            </label>
          ))}
        </details>
      </aside>
    </>
  );
}
export function RoutingRules({
  page,
  doc,
  draft,
  update,
  dirty,
  layers,
  nets,
  setBusy,
  fail,
  pick,
  committed,
}: { page: Section } & Props) {
  const style = draft.routing_style ?? {};
  const [preset, setPreset] = useState('');
  const [plan, setPlan] = useState<Plan>();
  const [rows, setRows] = useState<Net[]>();
  const [preview, setPreview] = useState<Preview>();
  const [z, setZ] = useState<Impedance>();
  const [net, setNet] = useState(nets[0] ?? '');
  const [negative, setNegative] = useState('');
  const [layer, setLayer] = useState(layers[0]);
  const [target, setTarget] = useState('50');
  const [gap, setGap] = useState('0.2');
  const [tolerance, setTolerance] = useState('10');
  const [why, setWhy] = useState('');
  const [index, setIndex] = useState(0);
  const base = { document_id: doc.id, expected_revision: doc.revision };
  const groups = draft.routing_groups ?? [];
  const bypass = draft.decoupling ?? [];
  const edit = (d: Draft) => {
    update(d);
    setPreview(undefined);
    setPlan(undefined);
    setZ(undefined);
  };
  const updateStyle = (s: RoutingFields['routing_style']) =>
    edit({ routing_style: { ...style, ...s } });
  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    fail('');
    try {
      await fn();
    } catch (e) {
      fail(String(e));
    } finally {
      setBusy(false);
    }
  };
  const check = () =>
    run(async () => {
      setPlan(await request('board.routing_plan', { ...base, rules: rulesOf(draft) }));
    });
  const trial = (method: TrialMethod, params: Record<string, unknown>) =>
    run(async () => {
      setPreview(undefined);
      const result = await request(method, { ...base, ...params, preview: true });
      setPreview({ ...result, method, params });
    });
  const apply = () =>
    run(async () => {
      if (
        !preview ||
        preview.accepted === false ||
        preview.valid === false ||
        dirty ||
        doc.read_only
      )
        return;
      const r = await request(preview.method, {
        ...base,
        ...preview.params,
        preview: false,
        expected_fingerprint: preview.trial_fingerprint,
      });
      if (r.committed) await committed(r.revision, preview.method);
      else fail(t('没有可应用的变更', 'No changes to apply'));
    });
  const row = rows?.find((r) => r.net === net);
  const params = net ? { net } : {};
  const scope = style.overrides?.[index - 1];
  const current = scope ?? style;
  const patch = (s: Style) => {
    setPreset('');
    if (scope)
      updateStyle({ overrides: style.overrides?.map((o) => (o === scope ? { ...o, ...s } : o)) });
    else updateStyle(s);
  };
  const group = groups[index],
    cap = bypass[index];
  const patchCap = (s: Partial<typeof cap>) =>
    edit({ decoupling: bypass.map((c) => (c === cap ? { ...c, ...s } : c)) });
  const selected = page === 'groups' ? groups : bypass;
  const before = preview?.before?.nets?.find((n) => n.net === net);
  const after = preview?.after?.nets?.find((n) => n.net === net);
  return (
    <div className="rr">
      {page === 'style' && (
        <>
          <div className="rr-bar">
            <select
              aria-label={t('风格范围', 'Style scope')}
              value={index}
              onChange={(e) => {
                setIndex(+e.target.value);
                setPreset('');
              }}
            >
              <option value={0}>{t('全部网络', 'All nets')}</option>
              {style.overrides?.map((o, i) => (
                <option key={i} value={i + 1}>
                  {o.nets.join(', ') || '—'}
                </option>
              ))}
            </select>
            <button
              onClick={() => {
                setIndex((style.overrides?.length ?? 0) + 1);
                updateStyle({ overrides: [...(style.overrides ?? []), { nets: [] }] });
                setPreset('');
              }}
            >
              {t('新增网络覆盖', 'Add net override')}
            </button>
            {scope && (
              <button
                onClick={() => {
                  updateStyle({ overrides: style.overrides?.filter((o) => o !== scope) });
                  setIndex(0);
                }}
              >
                {t('移除覆盖', 'Remove override')}
              </button>
            )}
          </div>
          {scope && (
            <label>
              {t('覆盖网络', 'Override nets')}
              <input
                key={index}
                defaultValue={scope.nets.join(', ')}
                onChange={(e) =>
                  updateStyle({
                    overrides: style.overrides?.map((o) =>
                      o === scope ? { ...o, nets: networkList(e.target.value) } : o,
                    ),
                  })
                }
              />
            </label>
          )}
          <div className="rules-fields">
            <label>
              {t('规则模板', 'Preset')}
              <select
                value={preset}
                onChange={(e) => {
                  const p = profiles.find((v) => v.id === e.target.value);
                  if (p)
                    patch({
                      severity: current.severity ?? style.severity ?? 'warning',
                      ...p.style,
                    });
                  setPreset(e.target.value);
                }}
              >
                <option value="">{t('自定义', 'Custom')}</option>
                {profiles.map((p) => (
                  <option key={p.id} value={p.id}>
                    {t(p.zh, p.en)}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {t('严重程度', 'Severity')}
              <select
                value={current.severity ?? style.severity ?? 'error'}
                onChange={(e) => patch({ severity: e.target.value as Style['severity'] })}
              >
                <option value="warning">{t('警告', 'Warning')}</option>
                <option value="error">
                  {t('错误，阻止违规走线', 'Error, block new violations')}
                </option>
              </select>
            </label>
          </div>
          <p>
            {t(
              '模板更新对应的风格项，保留制造下限。空白表示不限制或继承全局。',
              'Presets update the corresponding style options and keep fabrication limits. Blank values inherit or remain unrestricted.',
            )}
          </p>
          <StyleForm value={scope ? { ...style, ...scope } : style} update={patch} />
          {style.waivers?.map((w, i) => (
            <div key={i} className="rr-row">
              {w.net} · {w.code} · {w.reason}
              <button
                onClick={() => updateStyle({ waivers: style.waivers?.filter((x) => x !== w) })}
              >
                {t('撤销例外', 'Revoke')}
              </button>
            </div>
          ))}
        </>
      )}
      {(page === 'groups' || page === 'bypass') && (
        <div className={page === 'groups' ? 'rr-group' : 'rr'}>
          {page === 'groups' && (
            <label className="rr-clocks">
              {t('时钟网络', 'Clock nets')}
              <input
                placeholder="SPI_CLK, CLK"
                defaultValue={draft.clock_nets?.join(', ')}
                onChange={(e) => edit({ clock_nets: networkList(e.target.value) })}
              />
            </label>
          )}
          <div className="rr-bar">
            <select
              aria-label={t('对象', 'Item')}
              disabled={!selected.length}
              value={index}
              onChange={(e) => {
                setIndex(+e.target.value);
                setPreview(undefined);
              }}
            >
              {selected.map((v, i) => (
                <option key={i} value={i}>
                  {('name' in v ? v.name : v.pad + ' → ' + v.capacitor) || '—'}
                </option>
              ))}
            </select>
            <button
              onClick={() => {
                setIndex(selected.length);
                edit(
                  page === 'groups'
                    ? {
                        routing_groups: [
                          ...groups,
                          { name: 'BUS' + (groups.length + 1), nets: [], synchronized: true },
                        ],
                      }
                    : { decoupling: [...bypass, { pad: '', capacitor: '', return_pad: '' }] },
                );
              }}
            >
              {page === 'groups' && <Icon name="ui/plus" size={16} />}
              {page === 'groups' ? t('新增布线组', 'Add group') : t('新增回路', 'Add loop')}
            </button>
            <button
              disabled={!selected.length}
              onClick={() => {
                edit(
                  page === 'groups'
                    ? { routing_groups: groups.filter((g) => g !== group) }
                    : { decoupling: bypass.filter((c) => c !== cap) },
                );
                setIndex(0);
              }}
            >
              {t('删除', 'Delete')}
            </button>
          </div>
          {page === 'groups' && group && (
            <>
              <GroupFields
                key={index}
                g={group}
                layers={layers}
                change={(s) =>
                  edit({
                    routing_groups: groups.map((v) => (v === group ? { ...v, ...s } : v)),
                  })
                }
              />
              <button
                className="rr-trial"
                disabled={dirty}
                onClick={() => trial('board.route_bus', { group: group.name })}
              >
                <Icon name="ui/play" size={16} />
                {t('整组试布', 'Preview bus')}
              </button>
            </>
          )}
          {page === 'bypass' && (
            <>
              <p>
                {t(
                  '指定供电焊盘、独立电容与同器件的回流焊盘。未能提取的回路阻止验收。',
                  'Assign a supply pad, a discrete capacitor and the return pad on the same device. Unmeasured loops block acceptance.',
                )}
              </p>
              {cap && (
                <div className="rules-fields">
                  {(['pad', 'capacitor', 'return_pad', 'ground_net'] as const).map((key, i) => (
                    <label key={key}>
                      {
                        [
                          t('供电焊盘', 'Supply pad'),
                          t('电容位号', 'Capacitor'),
                          t('回流焊盘', 'Return pad'),
                          t('回流网络', 'Return net'),
                        ][i]
                      }
                      <input
                        list={i === 3 ? 'rule-nets' : i === 1 ? 'rr-cap' : 'rr-pad'}
                        placeholder={['U1-2', 'C4', 'U1-81', 'GND'][i]}
                        value={cap[key] ?? ''}
                        onChange={(e) => patchCap({ [key]: e.target.value || undefined })}
                      />
                    </label>
                  ))}
                  {['pad', 'footprint'].map((k) => (
                    <datalist key={k} id={k === 'pad' ? 'rr-pad' : 'rr-cap'}>
                      {doc.data.objects
                        .filter((o) => o.type === k && o.name)
                        .map((o) => (
                          <option key={o.id} value={o.name} />
                        ))}
                    </datalist>
                  ))}
                  <NumberField
                    title={t('回路总长上限', 'Maximum loop length')}
                    value={cap.max_loop_nm}
                    scale={MM}
                    set={(max_loop_nm) => patchCap({ max_loop_nm })}
                  />
                  <NumberField
                    title={t('供电路径上限', 'Maximum feed length')}
                    value={cap.max_feed_nm}
                    scale={MM}
                    set={(max_feed_nm) => patchCap({ max_feed_nm })}
                  />
                  <NumberField
                    title={t('最小电容 (nF)', 'Minimum capacitance (nF)')}
                    value={cap.min_farads}
                    scale={1e-9}
                    set={(min_farads) => patchCap({ min_farads })}
                  />
                </div>
              )}
            </>
          )}
        </div>
      )}
      {page === 'impedance' && (
        <>
          <p>
            {t(
              '按实际叠层估算，内层使用单参考面近似。留空负端可按单端求解。',
              'Uses the current stackup and a single-reference approximation. Leave the negative net blank for a single trace.',
            )}
          </p>
          <div className="rules-fields" onChange={() => setZ(undefined)}>
            <label>
              {t('信号网络', 'Signal net')}
              <input list="rule-nets" value={net} onChange={(e) => setNet(e.target.value)} />
            </label>
            <label>
              {t('负端网络', 'Negative net')}
              <input
                list="rule-nets"
                value={negative}
                onChange={(e) => setNegative(e.target.value)}
              />
            </label>
            <label>
              {t('信号层', 'Signal layer')}
              <select value={layer} onChange={(e) => setLayer(e.target.value as Layer)}>
                {layers.map((l) => (
                  <option key={l}>{l}</option>
                ))}
              </select>
            </label>
            <label>
              {t('目标 (Ω)', 'Target (Ω)')}
              <input type="number" value={target} onChange={(e) => setTarget(e.target.value)} />
            </label>
            <label>
              {t('容差 (%)', 'Tolerance (%)')}
              <input
                type="number"
                value={tolerance}
                onChange={(e) => setTolerance(e.target.value)}
              />
            </label>
            {negative && (
              <label>
                {t('线边间距', 'Edge gap')}
                <input
                  type="number"
                  step="any"
                  value={gap}
                  onChange={(e) => setGap(e.target.value)}
                />
              </label>
            )}
          </div>
          <button
            disabled={!net.trim() || !target || !tolerance}
            onClick={() =>
              run(async () =>
                setZ(
                  await request('board.impedance', {
                    ...base,
                    rules: rulesOf(draft),
                    layer,
                    net,
                    target_ohm: +target,
                    tolerance_pct: +tolerance,
                    ...(negative ? { negative_net: negative, gap: Math.round(+gap * MM) } : {}),
                  }),
                ),
              )
            }
          >
            {t('反算线宽', 'Solve width')}
          </button>
          {z && (
            <>
              <strong>
                {z.estimated_ohm.toFixed(2)} Ω · {t('偏差', 'Error')} {z.error_pct.toFixed(2)}% ·{' '}
                {z.width / MM} mm
              </strong>
              {z.reference_assumed && (
                <p>
                  {t(
                    '参考面为假设，尚未确认实际覆铜。',
                    'Assumed reference plane. Verify the actual copper.',
                  )}
                </p>
              )}
              <StackPreview stack={z} single={!negative} />
              {z.scope ? (
                <button
                  onClick={() => {
                    const s = z.scope!;
                    edit({
                      scopes: [
                        ...(draft.scopes ?? []).filter((x) => x.name !== s.name),
                        {
                          ...s,
                          nets: s.nets.join(', '),
                          priority: String(s.priority),
                          preferred_track_width: String(s.preferred_track_width / MM),
                        },
                      ],
                    });
                  }}
                >
                  {t('写入作用域草稿', 'Add to scope draft')}
                </button>
              ) : (
                <p>{t('制造范围内无法满足目标。', 'Target outside the fabrication range.')}</p>
              )}
            </>
          )}
        </>
      )}
      {page === 'routing' && (
        <>
          <div className="rr-bar">
            <select
              aria-label={t('复核网络', 'Review net')}
              value={net}
              onChange={(e) => {
                setNet(e.target.value);
                setPreview(undefined);
                setWhy('');
              }}
            >
              {nets.map((n) => (
                <option key={n}>{n}</option>
              ))}
            </select>
            <button
              disabled={dirty}
              onClick={() =>
                run(async () => {
                  const result = await request<{ nets: Net[] }>('board.routing_audit', base);
                  setRows(result.nets);
                  setPreview(undefined);
                })
              }
            >
              {t('逐网检查', 'Audit routes')}
            </button>
            <button disabled={dirty || !row} onClick={() => trial('board.beautify', params)}>
              {t('整理预览', 'Preview cleanup')}
            </button>
            <button
              disabled={dirty || !row}
              onClick={() => trial('board.optimize_topology', params)}
            >
              {t('优化路径', 'Optimize path')}
            </button>
          </div>
          {row && (
            <>
              <div className="rr-metrics">
                {[
                  [t('总长', 'Length'), mm(row.length_nm) + ' mm'],
                  [t('拐弯', 'Bends'), row.bend_count],
                  [t('过孔', 'Vias'), row.via_count],
                  [t('绕行比', 'Detour'), row.detour_ratio?.toFixed(2) ?? '—'],
                ].map(([k, v]) => (
                  <div key={k}>
                    <small>{k}</small>
                    <b>{v}</b>
                  </div>
                ))}
              </div>
              <div>
                {t('线宽', 'Widths')}　{row.widths_nm.map(mm).join(' / ') || '—'} mm　·　
                {t('参考面缺口', 'Reference gaps')} {row.reference_gaps?.length ?? '—'}
              </div>
              {!!row.diagnostics.length && (
                <div>
                  {row.diagnostics.map((d, i) => (
                    <div className="rr-row" key={i}>
                      <button
                        disabled={!d.object_id || !pick}
                        onClick={() => pick?.([d.object_id])}
                      >
                        {d.code}
                      </button>
                      {d.message}
                      {d.code.startsWith('STYLE_') && d.object_id && d.net === net && (
                        <button
                          disabled={
                            !why.trim() ||
                            style.waivers?.some(
                              (w) =>
                                w.net === net && w.code === d.code && w.object_id === d.object_id,
                            )
                          }
                          onClick={() => {
                            updateStyle({
                              waivers: [
                                ...(style.waivers ?? []),
                                { net, code: d.code, object_id: d.object_id, reason: why.trim() },
                              ],
                            });
                            setWhy('');
                          }}
                        >
                          {t('申请例外', 'Draft exception')}
                        </button>
                      )}
                    </div>
                  ))}
                  {row.diagnostics.some((d) => d.code.startsWith('STYLE_')) && (
                    <label>
                      {t('仅风格规则可填写例外理由', 'Reason for style exception')}
                      <input value={why} onChange={(e) => setWhy(e.target.value)} />
                    </label>
                  )}
                </div>
              )}
              {row.waived.map((w, i) => (
                <div className="rr-row" key={i}>
                  {t('已豁免', 'Waived')} · {w.code} · {w.reason}
                </div>
              ))}
              <details>
                <summary>
                  {t('线段与换层位置', 'Segments and vias')} · {row.segments.length + row.via_count}
                </summary>
                {row.segments.map((o) => (
                  <button
                    className="rr-geo"
                    key={o.object_id}
                    onClick={() => pick?.([o.object_id])}
                  >
                    {o.layer}　{mm(o.width_nm)} mm　({o.start_nm.map(mm).join(', ')}) → (
                    {o.end_nm.map(mm).join(', ')})
                  </button>
                ))}
                {row.vias.map((o) => (
                  <button
                    className="rr-geo"
                    key={o.object_id}
                    onClick={() => pick?.([o.object_id])}
                  >
                    {o.layers.join(' → ')}　({o.at_nm.map(mm).join(', ')})
                  </button>
                ))}
              </details>
            </>
          )}
        </>
      )}
      {dirty && ['groups', 'routing'].includes(page) && (
        <p>{t('请先应用规则，再执行几何修改。', 'Apply the rule draft before editing copper.')}</p>
      )}
      {preview && (
        <div className="rr-preview">
          {preview.segments && <GeometryPreview doc={doc} parts={preview.segments} ids={[]} />}
          {preview.measurement && (
            <b>
              ΔL {mm(preview.measurement.skew_nm)} mm　Δt{' '}
              {preview.measurement.delay_spread_ps.toFixed(2)} ps
            </b>
          )}
          {before && after && (
            <div>
              {t('长度', 'Length')} {mm(before.length_nm)} → {mm(after.length_nm)} mm　
              {t('拐弯', 'Bends')} {before.bend_count} → {after.bend_count}
            </div>
          )}
          {preview.rejected?.length ? (
            <details open={!preview.valid}>
              <summary>
                {t('未采用的建议', 'Rejected proposals')} · {preview.rejected.length}
              </summary>
              {Array.from(
                new Set(preview.rejected.map((r) => [r.net, r.reason].filter(Boolean).join(' · '))),
              ).map((reason) => (
                <p key={reason}>{reason}</p>
              ))}
            </details>
          ) : null}
          <p>
            {t(
              '应用后需重新运行工程验收与仿真。',
              'Re-run acceptance and simulations after applying.',
            )}
          </p>
          <button
            className="primary"
            disabled={
              dirty ||
              preview.accepted === false ||
              preview.valid === false ||
              doc.read_only ||
              !preview.trial_fingerprint ||
              !(
                preview.segments?.length ||
                preview.changed_ids?.length ||
                preview.removed_ids?.length
              )
            }
            onClick={apply}
          >
            {t('应用预览', 'Apply preview')}
          </button>
        </div>
      )}
      {page !== 'impedance' && (
        <>
          <div className="rr-bar">
            <strong>{t('工序与验收', 'Process and acceptance')}</strong>
            <button onClick={check}>
              {dirty ? t('试算规则草稿', 'Check draft') : t('检查工序', 'Check stages')}
            </button>
          </div>
          {plan && (
            <>
              <strong>
                {t('下一步', 'Next')} · {stageName(plan.next)}
              </strong>
              <div className="rr-stages">
                {plan.stages.map((s) => (
                  <span key={s.id} title={s.nets.join(', ')} data-state={s.status}>
                    {stageName(s.id)}　{s.open || state(s.status)}
                  </span>
                ))}
              </div>
              {plan.groups.map((g) => (
                <div key={g.name} className="rr-row">
                  {g.name} · {state(g.status)}　ΔL {mm(g.skew_nm)} mm　Δt{' '}
                  {g.delay_spread_ps?.toFixed(2) ?? '—'} ps　
                  {g.errors.map(simulationText).join(' · ')}
                </div>
              ))}
              {plan.decoupling.map((c) => (
                <div key={c.pad + c.capacitor} className="rr-row">
                  {c.pad} → {c.capacitor} · {state(c.status)}　{mm(c.feed_nm)} + {mm(c.return_nm)}{' '}
                  mm　{c.reason && simulationText(c.reason)}
                </div>
              ))}
            </>
          )}
        </>
      )}
    </div>
  );
}
