import { displayCopper, touchesCopper, copperKey } from './stackup';
import { simulationText } from './simulationText';
import { t } from './i18n';
import { useEffect, useRef, useState } from 'react';
import { request } from './bridge';
import { Dialog, Diagnostics, Icon } from './shared';
import { MM, type Doc, type Diagnostic, type Obj } from './model';
import { GeometryPreview, StackPreview } from './EngineeringPreview';
import './EngineeringPanel.css';

type Props = {
  doc: Doc;
  initialMode?: Mode;
  selected: string[];
  close: () => void;
  refresh: () => Promise<unknown> | void;
  notify: (msg: string) => void;
  openClasses: () => void;
};
type Report = {
  area_mm2?: number;
  objects?: Obj[];
  thermal_targets?: number;
  thermal_spokes?: number;
  thermal_deficits?: unknown[];
  count?: number;
  stage?: string;
  next?: string;
  impedance?: { width_nm: number; estimated_ohm: number; reference_assumed?: boolean };
  placed?: number;
  skipped?: number | { reason?: string }[];
  attempted?: number;
  connected?: number;
  segments?: Obj[];
  object?: Obj;
  vias?: Obj[];
  removed_islands?: number;
  triangles?: number;
  gap?: number;
  width?: number;
  height?: number;
  thickness?: number;
  er?: number;
  strategy?: string;
  turns?: number;
  error_nm?: number;
  via_count?: number;
  transitions?: number;
  transition_limit?: number;
  layers?: string[];
  detour_impedance?: { layer: string; estimated_ohm: number; reference_assumed: boolean };
  length_nm?: number;
  skew_nm?: number;
  diagnostics?: Diagnostic[];
  pin_count?: number;
  single_ohm?: number;
  pair_ohm?: number;
  assumptions?: string;
  nets?: { net: string; length_nm: number; delay_ps: number }[];
  failed?: { net: string; reason?: Diagnostic }[];
  budget_exhausted?: boolean;
};
const getActions = () => ({
  outline: [
    t('板框', 'Board outline'),
    'x y w h radius board_thickness_nm',
    t(
      '以中心坐标建立或替换板框。自定义轮廓支持无自交的闭合多边形。',
      'Create or replace the outline by its center. A custom polygon must be closed and free of self-intersections.',
    ),
  ],
  hole: [
    t('机械孔槽', 'Holes and slots'),
    'x y drill_x drill_y rotation',
    t(
      '孔槽不电镀。两个孔径相同为圆孔，旋转角度单位为度。',
      'Non-plated holes and slots. Equal dimensions create a round hole. Rotation is in degrees.',
    ),
  ],
  pour: [
    t('覆铜', 'Copper pour'),
    'clearance min_thickness',
    t(
      '铺满板框或指定局部多边形。编辑铜箔时自动重铺。',
      'Fill the outline or a local polygon. Editing copper triggers a refill.',
    ),
  ],
  teardrops: [
    t('泪滴补强', 'Teardrops'),
    '',
    t(
      '在走线与焊盘或过孔的连接处生成补强铜，随源走线更新。',
      'Reinforce track entries at pads and vias. Fills follow source geometry.',
    ),
  ],
  stitch: [
    t('缝合过孔', 'Stitching vias'),
    'x y w h diameter drill pitch',
    t(
      '按中心和范围排列过孔，自动跳过碰撞位置。请检查所跨铜层是否实际连通。',
      'Place an array around its center, skipping collisions. Verify connectivity across the selected layers.',
    ),
  ],
  autoroute: [
    t('自动布线', 'Autoroute'),
    'width limit',
    t(
      '按当前飞线依次尝试绕障。部分成功时仅提交已布通的路径。',
      'Route existing airwires in order. Only completed routes are applied.',
    ),
  ],
  route_pair: [
    t('差分对', 'Differential pair'),
    'width gap',
    t(
      '在同层选择两排端点，优先尝试直连、扇出和成对绕障。可允许绕行另一层后返回。',
      'Select two rows of pads on one layer. Direct and same-layer routes take priority over a layer detour.',
    ),
  ],
  tune: [
    t('等长调节', 'Length tuning'),
    'length pitch amplitude side',
    t(
      '选择一条水平或垂直直线，目标为所选线段的总长度。',
      'Select one horizontal or vertical trace. Set its total length after tuning.',
    ),
  ],
  classes: [t('网络类', 'Net classes'), '', ''],
  analysis: [
    t('叠层与阻抗', 'Stackup and impedance'),
    'height thickness er width gap',
    t(
      '外层采用连续参考平面的微带近似，内层按单参考面等效估算。网络长度包含所有铜层。',
      'Microstrip estimate with one continuous reference plane. Inner layers use the same approximation. Length sums all copper layers.',
    ),
  ],
});
export type Mode = keyof ReturnType<typeof getActions>;
const toolIcons: Record<Mode, string> = {
  outline: 'eda/board-outline',
  hole: 'ui/crosshair',
  pour: 'ui/layers',
  teardrops: 'ui/spline',
  stitch: 'eda/via',
  autoroute: 'ui/route',
  route_pair: 'ui/git-compare',
  tune: 'ui/waypoints',
  classes: 'ui/git-branch',
  analysis: 'ui/layers-3',
};
const getNames = (): Record<string, string> => ({
  x: t('中心 X', 'Center X'),
  y: t('中心 Y', 'Center Y'),
  w: t('宽度', 'Width'),
  h: t('高度', 'Height'),
  radius: t('圆角半径', 'Corner radius'),
  board_thickness_nm: t('成品板厚', 'Board thickness'),
  grid_nm: t('寻路网格', 'Routing grid'),
  via_diameter: t('过孔外径', 'Via diameter'),
  via_drill: t('过孔孔径', 'Via drill'),
  drill_x: t('孔径 X', 'Drill X'),
  drill_y: t('孔径 Y', 'Drill Y'),
  rotation: t('旋转角度 (°)', 'Rotation (°)'),
  clearance: t('铜间距', 'Clearance'),
  min_thickness: t('最小铜宽', 'Minimum copper width'),
  diameter: t('过孔外径', 'Via diameter'),
  drill: t('钻孔直径', 'Drill diameter'),
  pitch: t('节距', 'Pitch'),
  width: t('线宽', 'Trace width'),
  limit: t('最多尝试条数', 'Max attempts'),
  gap: t('线边间距', 'Edge gap'),
  length: t('目标总长', 'Target length'),
  amplitude: t('最大幅度', 'Max amplitude'),
  side: t('伸展方向', 'Direction'),
  height: t('介质厚度', 'Dielectric height'),
  thickness: t('铜厚', 'Copper thickness'),
  er: t('介电常数', 'Relative permittivity'),
});
const split = (s: string) =>
  s
    .trim()
    .split(/[,，\s]+/)
    .filter(Boolean);
function mm(s: string, scale = MM) {
  if (!s.trim() || !Number.isFinite(Number(s)))
    throw Error(t('请填写完整的数值', 'Enter a complete number'));
  return Math.round(Number(s) * scale);
}
function summary(r: Report) {
  if (r.count != null)
    return (
      t('生成泪滴', 'Teardrops') +
      ' ' +
      r.count +
      ' · ' +
      t('跳过', 'Skipped') +
      ' ' +
      (Array.isArray(r.skipped) ? r.skipped.length : 0)
    );
  if (r.diagnostics)
    return (
      t('已检查 ', 'Checked') +
      r.pin_count +
      t(' 个端点，发现 ', 'pins ·') +
      r.diagnostics.filter((d) => d.severity === 'error').length +
      t(' 项错误，', 'errors · ') +
      r.diagnostics.filter((d) => d.severity === 'warning').length +
      t(' 项警告', 'warnings')
    );
  if (r.area_mm2 != null) return t('面积 ', 'Area') + r.area_mm2.toFixed(2) + ' mm²';
  if (r.placed != null)
    return (
      t('可放置 ', 'Available') +
      r.placed +
      t(' 个过孔，跳过 ', 'vias · skipped') +
      r.skipped +
      t(' 个位置', 'locations')
    );
  if (r.connected != null)
    return (
      t('试布 ', 'Attempted') +
      r.attempted +
      t(' 条，完成 ', 'routes · completed') +
      r.connected +
      t(' 条', 'routes')
    );
  if (r.turns != null && r.error_nm != null) {
    const error = (r.error_nm > 0 ? '+' : '') + r.error_nm;
    return t(
      `蛇形折返 ${r.turns} 次 · 实际长度 ${Number(r.length_nm) / MM} mm · 误差 ${error} nm`,
      `${r.turns} bends · Actual length ${Number(r.length_nm) / MM} mm · Error ${error} nm`,
    );
  }
  if (r.turns != null)
    return (
      t('蛇形折返 ', 'Bends') +
      r.turns +
      t(' 次，总长 ', '· total length') +
      Number(r.length_nm) / MM +
      ' mm'
    );
  if (r.skew_nm != null) {
    if (r.strategy === 'coupled_layer_detour')
      return [
        t('跨层绕障', 'Layer detour'),
        r.layers?.join(' → '),
        t(`${r.via_count} 过孔`, `${r.via_count} vias`),
        t('线长差', 'Skew') + ' ' + r.skew_nm / MM + ' mm',
      ].join(' · ');
    const strategy =
      r.strategy === 'coupled_detour'
        ? t('成对绕障', 'Coupled detour')
        : r.strategy === 'coupled_fanout'
          ? t('耦合扇出', 'Coupled fanout')
          : t('直连', 'Direct');
    return `${strategy} · ${r.segments?.length} ${t('段', 'segments')} · ${t('线长差', 'skew')} ${r.skew_nm / MM} mm`;
  }
  if (r.single_ohm != null)
    return (
      t('单端 ', 'Single-ended') +
      r.single_ohm.toFixed(1) +
      t(' Ω　差分 ', 'Ω · Differential') +
      r.pair_ohm?.toFixed(1) +
      ' Ω'
    );
  return t('可应用', 'Ready to apply');
}
export default function Engineering({
  doc,
  selected,
  close,
  refresh,
  notify,
  openClasses,
  initialMode,
}: Props) {
  const actions = getActions();
  const erc = doc.kind === 'sch';
  const [mode, setMode] = useState<Mode>(initialMode ?? 'outline');
  const tools = useRef<HTMLElement>(null);
  useEffect(() => {
    const nav = tools.current;
    if (!nav) return;
    const observer = new ResizeObserver(() => {
      nav
        .querySelector('[aria-pressed=true]')
        ?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    });
    observer.observe(nav);
    return () => observer.disconnect();
  }, [mode]);
  return (
    <Dialog
      title={
        erc ? t('电气规则检查', 'Electrical rule check') : t('PCB 工程工具', 'PCB engineering')
      }
      header={
        erc ? undefined : (
          <h2 className="eng-title">
            <Icon name="eda/pcb-doc" size={21} />
            {t('PCB 工程工具', 'PCB engineering')}
            <span>
              {doc.name} · r{doc.revision}
            </span>
          </h2>
        )
      }
      close={close}
      wide
    >
      <div className="eng-panel">
        {!erc && (
          <nav ref={tools}>
            {(Object.keys(actions) as Mode[]).map((m) => (
              <button
                key={m}
                aria-pressed={mode === m}
                onClick={() => (m === 'classes' ? openClasses() : setMode(m))}
              >
                <Icon name={toolIcons[m]} size={16} />
                {actions[m][0]}
              </button>
            ))}
          </nav>
        )}
        <Form
          key={mode + doc.revision}
          {...{ mode, doc, selected, close, refresh, notify, openClasses }}
        />
      </div>
    </Dialog>
  );
}
function Form({ doc, selected, mode, close, refresh, notify }: Props & { mode: Mode }) {
  const names = getNames();
  const objects = doc.data.objects;
  const actions = getActions();
  const erc = doc.kind === 'sch';
  const outline = objects.find((o) => o.type === 'outline');
  const pads = objects.filter((o) => o.type === 'pad' && o.net);
  const nets = Array.from(new Set(objects.flatMap((o) => (o.net ? [o.net] : [])))).sort();
  const rules = doc.data.rules ?? {};
  const viaDrill = Math.max(300_000, rules.min_drill ?? 0);
  const defaults: Record<string, number> = {
    x: (outline?.x ?? 0) / MM,
    y: (outline?.y ?? 0) / MM,
    w: (outline?.w ?? 44 * MM) / MM,
    h: (outline?.h ?? 44 * MM) / MM,
    radius: 3,
    board_thickness_nm: Number(doc.data.board_thickness_nm ?? 1_600_000) / MM,
    grid_nm: 0.1,
    via_diameter:
      Math.max(
        rules.min_via_diameter ?? 0,
        viaDrill + 2 * Math.max(150_000, rules.min_annular_ring ?? 0),
      ) / MM,
    via_drill: viaDrill / MM,
    drill_x: 3.2,
    drill_y: 3.2,
    rotation: 0,
    clearance: Math.max(0.2, (rules.clearance ?? 0) / MM),
    min_thickness: 0.15,
    diameter: 0.6,
    drill: 0.3,
    pitch: mode === 'stitch' ? 3 : 0.75,
    width: Math.max(0.2, (rules.min_track_width ?? 0) / MM),
    limit: 16,
    gap: 0.2,
    length: 10,
    amplitude: 2,
    side: 1,
    height: 1.5,
    thickness: 0.035,
    er: 4.3,
  };
  if (mode === 'analysis')
    for (const [k, v] of Object.entries(rules.stackup ?? {}))
      defaults[k] = v / (k === 'er' ? 1 : MM);
  const [values, setValues] = useState<Record<string, string>>(() =>
    Object.fromEntries(Object.entries(defaults).map(([k, v]) => [k, String(v)])),
  );
  const tracks = objects.filter(
    (o) =>
      o.type === 'track' &&
      !o.locked &&
      o.mid_x == null &&
      !o.pts &&
      o.x2 != null &&
      o.y2 != null &&
      (o.x === o.x2 || o.y === o.y2),
  );
  const [ids, setIds] = useState(() =>
    [0, 1, 2, 3].map((i) =>
      (mode === 'tune' ? tracks : pads).some((o) => o.id === selected[i]) ? selected[i] : '',
    ),
  );
  const layers = displayCopper(doc.data);
  const [layer, setLayer] = useState(layers[0]);
  const [endLayer, setEndLayer] = useState(layers[layers.length - 1]);
  const [maxTransitions, setMaxTransitions] = useState(2);
  const [detour, setDetour] = useState(false);
  const [live, setLive] = useState(false);
  const [position, setPosition] = useState(50);
  const [previewing, setPreviewing] = useState(false);
  const [viaType, setViaType] = useState('');
  const viaNames: Record<string, string> = {
    through: t('通孔', 'Through'),
    blind: t('盲孔', 'Blind'),
    buried: t('埋孔', 'Buried'),
    micro: t('微孔', 'Microvia'),
  };
  const outside = [layer, endLayer].filter((l) => ['F.Cu', 'B.Cu'].includes(copperKey(l))).length;
  const resolvedVia = viaType || ['buried', 'blind', 'through'][outside];
  const [physical, usePhysical] = useState(mode === 'analysis' && layers.length > 2);
  const [reference, setReference] = useState(layers[1]);
  const [net, setNet] = useState(
    mode === 'autoroute' ? '' : nets.includes('GND') ? 'GND' : (nets[0] ?? 'GND'),
  );
  const [points, setPoints] = useState('');
  const [custom, setCustom] = useState(false);
  const [removeIslands, setRemove] = useState(true);
  const zones = objects.filter((o) => o.type === 'zone' && o.generated !== 'teardrop');
  const [zone, setZone] = useState('');
  const [priority, setPriority] = useState('0');
  const [padsMode, setPadsMode] = useState('solid');
  const [viasMode, setViasMode] = useState('solid');
  const [spokes, setSpokes] = useState(4);
  const [angle, setAngle] = useState(0);
  const [reliefGap, setReliefGap] = useState('0.25');
  const [bridge, setBridge] = useState('0.25');
  const [solidIds, setSolidIds] = useState<string[]>([]);
  const drops = doc.data.teardrops as
    | { targets?: string; length?: number; width_ratio?: number; nets?: string[] }
    | undefined;
  const [targets, setTargets] = useState(drops?.targets ?? 'both');
  const [extension, setExtension] = useState(String((drops?.length ?? 500000) / MM));
  const [ratio, setRatio] = useState(String((drops?.width_ratio ?? 0.8) * 100));
  const [dropNets, setDropNets] = useState(drops?.nets?.join(', ') ?? '');
  const [staged, setStaged] = useState(false);
  const [ohms, setOhms] = useState('');
  const [grid, setGrid] = useState(true);
  const [autoWidth, setAutoWidth] = useState(mode === 'autoroute' || mode === 'route_pair');
  const [report, setReport] = useState<Report | null>(null);
  const previewAnchor = useRef<HTMLElement>(null);
  useEffect(() => {
    if (!live && report && (report.segments || report.object || report.vias || report.objects))
      previewAnchor.current?.querySelector('figure')?.scrollIntoView({ block: 'nearest' });
  }, [report, live]);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const base = { document_id: doc.id, expected_revision: doc.revision };
  const fields =
    custom && mode === 'outline'
      ? ['board_thickness_nm']
      : actions[mode][1].split(' ').filter((k) => k && (!autoWidth || k !== 'width'));
  if (mode === 'autoroute' && grid) fields.push('grid_nm', 'via_diameter', 'via_drill');
  const original = tracks.find((o) => o.id === ids[0]);
  const length = original
    ? Math.hypot(original.x - original.x2!, original.y - original.y2!) / MM
    : 0;
  const ends = ids.map((id) => pads.find((o) => o.id === id));
  const seenNets = new Set<string>();
  const pairNets = new Set<string>();
  if (mode === 'route_pair')
    for (const pad of pads) {
      if (!pad.net) continue;
      if (seenNets.has(pad.net)) pairNets.add(pad.net);
      seenNets.add(pad.net);
    }
  const missing = () => {
    if (erc) return '';
    if (mode === 'tune') {
      if (!tracks.length)
        return t(
          '没有可调长的未锁定水平或垂直线段。',
          'No unlocked horizontal or vertical traces to tune.',
        );
      if (!original) return t('请先选择需要调长的线段。', 'Select a trace to tune.');
      if (Number(values.length) <= length)
        return t('目标长度必须大于原长。', 'Target length must exceed the original.');
    }
    if (mode === 'route_pair') {
      if (detour && layer === endLayer)
        return t('请选择另一铜层绕障。', 'Choose another copper layer for the detour.');
      if (
        detour &&
        (!(Number(values.via_drill) > 0) ||
          !(Number(values.via_diameter) > Number(values.via_drill)))
      )
        return t(
          '钻孔直径必须大于零且小于过孔外径。',
          'Via diameter must exceed the positive drill size.',
        );
      if (pads.length < 4 || pairNets.size < 2)
        return t(
          '差分对需要两条网络，各至少两个焊盘。',
          'A differential pair requires two nets with at least two pads each.',
        );
      if (ends.some((o) => !o) || new Set(ids).size !== 4)
        return t('请选择四个不同的焊盘。', 'Choose four different pads.');
      const [a, b, c, d] = ends as Obj[];
      if (a.net !== b.net || c.net !== d.net || a.net === c.net)
        return t(
          '每对端点应属同一网络，正负线网络要不同。',
          'Match each endpoint pair by net. Positive and negative nets must differ.',
        );
      if (ends.some((o) => o && !touchesCopper(o, layer)))
        return t('请在同一铜层选择差分端点。', 'Select differential endpoints on a single layer.');
    }
    if (mode === 'stitch' && layer === endLayer)
      return t('过孔需要两个不同的铜层。', 'Select two distinct layers for the via.');
    if (!zone && (mode === 'pour' || mode === 'stitch') && !net.trim())
      return t('请指定网络。', 'Specify a net.');
    if ((mode === 'pour' || mode === 'stitch' || (mode === 'autoroute' && grid)) && !outline)
      return t('请先创建封闭板框。', 'Create a closed outline first.');
    return '';
  };
  const reason = missing();
  const geometry =
    report?.objects ?? report?.segments ?? report?.vias ?? (report?.object ? [report.object] : []);
  const copperTool = mode === 'teardrops' || mode === 'stitch';
  const removing = mode === 'teardrops' && targets === 'off';
  const removed = removing
    ? objects.filter((o) => o.type === 'zone' && o.generated === 'teardrop')
    : [];
  const previewRequired = ['tune', 'route_pair', 'autoroute'].includes(mode);
  // Live calculations are previews only. A newer input or manual action
  // cancels the timer and invalidates any in-flight answer immediately.
  const serial = useRef(0);
  useEffect(() => {
    if (!live || mode !== 'tune' || reason) return;
    const token = ++serial.current;
    setPreviewing(true);
    const timer = window.setTimeout(async () => {
      if (token !== serial.current) return;
      try {
        const r = await request<Report>('board.tune', {
          ...base,
          id: ids[0],
          length: mm(values.length),
          amplitude: mm(values.amplitude),
          pitch: mm(values.pitch),
          side: mm(values.side, 1),
          position_pct: position,
          preview: true,
        });
        if (token === serial.current) setReport(r);
      } catch (e) {
        if (token === serial.current) setError(e instanceof Error ? e.message : String(e));
      } finally {
        if (token === serial.current) setPreviewing(false);
      }
    }, 175);
    return () => {
      window.clearTimeout(timer);
      serial.current++;
    };
  }, [live, mode, ids, values, position, reason, doc.id, doc.revision]);
  async function run(apply = false) {
    serial.current++;
    setPreviewing(false);
    setBusy(true);
    setError('');
    setReport(null);
    try {
      if (erc) {
        setReport(await request<Report>('sheet.erc', base));
        return;
      }
      const numeric = Object.fromEntries(
        fields.map((k) => [
          k,
          k === 'er'
            ? Number(values[k])
            : mm(values[k], ['side', 'rotation', 'limit'].includes(k) ? 1 : MM),
        ]),
      );
      const args: Record<string, unknown> = { ...base, ...numeric, preview: !apply };
      if (custom)
        args.points = points
          .trim()
          .split(/\n/)
          .map((line) => {
            const a = split(line);
            if (a.length !== 2)
              throw Error(t('每行需要一对 X、Y 坐标', 'Enter one X Y coordinate pair per line'));
            return a.map((s) => mm(s));
          });
      if (!zone && (mode === 'stitch' || mode === 'pour'))
        Object.assign(args, { net: net.trim(), layer });
      if (mode === 'pour') {
        if (zone) args.zone_id = zone;
        args.priority = mm(priority, 1);
        if (zone || padsMode !== 'solid' || viasMode !== 'solid')
          args.thermal = {
            pads: padsMode,
            vias: viasMode,
            angle,
            spokes,
            gap: mm(reliefGap),
            width: mm(bridge),
            solid_ids: solidIds,
          };
      }
      if (mode === 'teardrops') {
        Object.assign(args, { enabled: targets !== 'off', include_geometry: !apply });
        if (targets !== 'off')
          Object.assign(args, {
            targets,
            width_ratio: Number(ratio) / 100,
            length: mm(extension),
            nets: dropNets.trim() ? split(dropNets) : null,
          });
      }
      if (mode === 'route_pair' && autoWidth && ohms) args.target_ohm = Number(ohms);
      if (mode === 'autoroute' && staged) args.staged = true;
      if (mode === 'pour')
        Object.assign(args, { remove_islands: removeIslands, include_geometry: !apply });
      if (mode === 'autoroute' && grid) args.algorithm = 'grid';
      if (mode === 'autoroute' && !staged && net.trim()) args.nets = split(net);
      if (mode === 'route_pair') {
        Object.assign(args, { ids, layer });
        if (detour)
          Object.assign(args, {
            detour_layer: endLayer,
            max_transitions: maxTransitions,
            via_diameter: mm(values.via_diameter),
            via_drill: mm(values.via_drill),
          });
      }
      if (mode === 'stitch') Object.assign(args, { end_layer: endLayer, via_type: resolvedVia });
      if (mode === 'tune') Object.assign(args, { id: ids[0], position_pct: position });
      if (mode === 'analysis' && physical) {
        args.layer = layer;
        args.reference_layer = reference;
        for (const k of ['height', 'thickness', 'er']) delete args[k];
      }
      if (apply && mode === 'analysis') {
        await request('board.analysis', args);
        await request('document.rules', { ...base, rules: { ...rules, stackup: numeric } });
      } else if (mode === 'hole') {
        const { drill_x: w, drill_y: h, x, y, rotation } = numeric;
        await request('object.add', {
          ...base,
          object: {
            type: 'pad',
            x,
            y,
            w,
            h,
            rotation,
            shape: w === h ? 'circle' : 'oval',
            drill: Math.min(w, h),
            drill_x: w,
            drill_y: h,
            mount: 'np_thru_hole',
            plated: false,
            layer: layers[0],
            layers,
            mask: false,
            paste: false,
          },
        });
      } else {
        const r = await request<Report>('board.' + mode, args);
        if (!apply) {
          setReport(r);
          return;
        }
        notify(
          actions[mode][0] +
            ' · ' +
            (removing
              ? t(`已移除 ${removed.length} 个泪滴`, `Removed ${removed.length} teardrops`)
              : summary(r)),
        );
      }
      await refresh();
      close();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    if (erc || mode === 'analysis') void run();
  }, []);
  return (
    <section
      ref={previewAnchor}
      className={
        copperTool
          ? `eng-copper eng-${mode}`
          : mode === 'route_pair' || mode === 'tune'
            ? `eng-path eng-${mode}`
            : undefined
      }
    >
      {!erc && (
        <>
          <h3>
            {actions[mode][0]} <small>{t('尺寸单位 mm', 'Dimensions in mm')}</small>
          </h3>
          <p>{actions[mode][2]}</p>
        </>
      )}
      {mode === 'tune' && original && (
        <div className="eng-info">
          <span>
            {original.net} · {original.layer}
          </span>
          <span>
            {t('当前长度', 'Current length')} {length.toFixed(3)} mm
          </span>
          <span>
            {t('增加', 'Increase')} {(Number(values.length) - length).toFixed(3)} mm
          </span>
        </div>
      )}
      <fieldset
        disabled={busy}
        onChange={() => {
          serial.current++;
          setPreviewing(false);
          setReport(null);
          setError('');
        }}
      >
        {!erc && (
          <>
            {mode === 'pour' && (
              <>
                {zones.length > 0 && (
                  <label>
                    {t('覆铜区域', 'Pour region')}
                    <select
                      value={zone}
                      onChange={(e) => {
                        const o = zones.find((v) => v.id === e.target.value);
                        const settings = o?.thermal as
                          | {
                              pads?: string;
                              vias?: string;
                              gap?: number;
                              width?: number;
                              spokes?: number;
                              angle?: number;
                              solid_ids?: string[];
                            }
                          | undefined;
                        setZone(e.target.value);
                        setCustom(false);
                        setValues((v) => ({
                          ...v,
                          clearance: String(
                            o?.clearance == null ? defaults.clearance : Number(o.clearance) / MM,
                          ),
                          min_thickness: String(
                            o?.min_thickness == null
                              ? defaults.min_thickness
                              : Number(o.min_thickness) / MM,
                          ),
                        }));
                        setPriority(String(o?.priority ?? 0));
                        setPadsMode(settings?.pads ?? 'solid');
                        setViasMode(settings?.vias ?? 'solid');
                        setRemove(o ? !!o.remove_islands : true);
                        setSpokes(settings?.spokes ?? 4);
                        setAngle(settings?.angle ?? 0);
                        setBridge(String((settings?.width ?? 250000) / MM));
                        setReliefGap(String((settings?.gap ?? 250000) / MM));
                        setSolidIds(settings?.solid_ids ?? []);
                      }}
                    >
                      <option value="">{t('新增区域', 'New region')}</option>
                      {zones.map((z, i) => (
                        <option value={z.id} key={z.id}>
                          {i + 1} · {z.net} · {z.layer}
                        </option>
                      ))}
                    </select>
                  </label>
                )}
                <div className="eng-fields">
                  <label>
                    {t('优先级，数值大者优先', 'Priority, higher first')}
                    <input
                      type="number"
                      value={priority}
                      min="0"
                      max="65535"
                      onChange={(e) => setPriority(e.target.value)}
                    />
                  </label>
                  <label>
                    {t('焊盘连接', 'Pad connection')}
                    <select value={padsMode} onChange={(e) => setPadsMode(e.target.value)}>
                      <option value="solid">{t('实连', 'Solid')}</option>
                      <option value="through">
                        {t('仅通孔热焊盘', 'Thermal on through pads')}
                      </option>
                      <option value="thermal">{t('热焊盘', 'Thermal relief')}</option>
                    </select>
                  </label>
                  <label>
                    {t('过孔连接', 'Via connection')}
                    <select value={viasMode} onChange={(e) => setViasMode(e.target.value)}>
                      <option value="solid">{t('实连', 'Solid')}</option>
                      <option value="thermal">{t('热焊盘', 'Thermal relief')}</option>
                    </select>
                  </label>
                  {(padsMode !== 'solid' || viasMode !== 'solid') && (
                    <>
                      <label>
                        {t('辐条数量', 'Spokes')}
                        <select value={spokes} onChange={(e) => setSpokes(+e.target.value)}>
                          <option>2</option>
                          <option>4</option>
                        </select>
                      </label>
                      <label>
                        {t('起始角 (°)', 'Spoke angle (°)')}
                        <select value={angle} onChange={(e) => setAngle(+e.target.value)}>
                          {[0, 45, 90, 135, 180, 225, 270, 315].map((x) => (
                            <option key={x}>{x}</option>
                          ))}
                        </select>
                      </label>
                      <label>
                        {t('热隔离间隙', 'Thermal gap')}
                        <input
                          type="number"
                          step="any"
                          value={reliefGap}
                          onChange={(e) => setReliefGap(e.target.value)}
                        />
                      </label>
                      <label>
                        {t('辐条宽度', 'Spoke width')}
                        <input
                          type="number"
                          step="any"
                          value={bridge}
                          onChange={(e) => setBridge(e.target.value)}
                        />
                      </label>
                      <label>
                        {t('指定实连', 'Solid exceptions')}
                        <select
                          multiple
                          value={solidIds}
                          onChange={(e) =>
                            setSolidIds(Array.from(e.target.selectedOptions, (o) => o.value))
                          }
                        >
                          {objects
                            .filter(
                              (o) =>
                                ['pad', 'via'].includes(o.type) &&
                                o.net === (zone ? zones.find((z) => z.id === zone)?.net : net),
                            )
                            .map((o) => (
                              <option key={o.id} value={o.id}>
                                {o.name || o.id}
                              </option>
                            ))}
                        </select>
                      </label>
                    </>
                  )}
                </div>
              </>
            )}
            {mode === 'teardrops' && (
              <>
                <h4>{t('补强位置', 'Apply to')}</h4>
                <div className="eng-targets" role="group" aria-label={t('补强位置', 'Apply to')}>
                  {[
                    ['both', t('焊盘和过孔', 'Pads and vias')],
                    ['pads', t('焊盘', 'Pads')],
                    ['vias', t('过孔', 'Vias')],
                    ['off', t('移除全部泪滴', 'Remove all')],
                  ].map(([id, name]) => (
                    <button
                      type="button"
                      key={id}
                      aria-pressed={targets === id}
                      onClick={() => {
                        if (targets === id) return;
                        setTargets(id);
                        setReport(null);
                        setError('');
                      }}
                    >
                      {name}
                    </button>
                  ))}
                </div>
                {removing ? (
                  <div className="eng-remove">
                    <strong>
                      <Icon name="ui/triangle-alert" size={16} />
                      {t('将移除整板的泪滴', 'All teardrops will be removed')}
                    </strong>
                    <p>
                      {t(
                        '此操作会关闭自动补强，影响所有网络。原有走线、焊盘和过孔将保留。',
                        'This turns off reinforcement on all nets. Source tracks, pads and vias will remain.',
                      )}
                    </p>
                  </div>
                ) : (
                  <>
                    <div className="eng-fields">
                      <label>
                        {t('长度', 'Length')}
                        <span className="eng-unit" data-unit="mm">
                          <input
                            type="number"
                            step="any"
                            value={extension}
                            onChange={(e) => setExtension(e.target.value)}
                          />
                        </span>
                      </label>
                      <label>
                        {t('宽度占比', 'Width ratio')}
                        <span className="eng-unit" data-unit="%">
                          <input
                            type="number"
                            step="any"
                            value={ratio}
                            onChange={(e) => setRatio(e.target.value)}
                          />
                        </span>
                      </label>
                    </div>
                    <label>
                      {t('网络，留空选全部', 'Nets, blank for all')}
                      <input value={dropNets} onChange={(e) => setDropNets(e.target.value)} />
                    </label>
                    <p className="eng-hint">
                      {t(
                        '多个网络可用逗号或空格分隔。',
                        'Separate net names with commas or spaces.',
                      )}
                    </p>
                  </>
                )}
                {report && (
                  <div className="eng-drop-summary" role="status">
                    <strong>
                      <Icon name="ui/circle-check" size={16} />
                      {t('已试算', 'Preview ready')}
                    </strong>
                    <h4>
                      {removing
                        ? t(
                            `待移除 ${removed.length} 个泪滴`,
                            `${removed.length} teardrops to remove`,
                          )
                        : summary(report)}
                    </h4>
                    <p>
                      {removing
                        ? t('关闭窗口可取消移除。', 'Close the window to cancel removal.')
                        : t('应用后请复查铜间距。', 'Check copper clearances after applying.')}
                    </p>
                  </div>
                )}
              </>
            )}
            {mode === 'route_pair' && (
              <div className="eng-path-options">
                <label className="eng-check">
                  <input
                    type="checkbox"
                    checked={autoWidth}
                    onChange={(e) => setAutoWidth(e.target.checked)}
                  />
                  {t('线宽跟随规则', 'Use rule-based widths')}
                </label>
                <label className="eng-check">
                  <input
                    type="checkbox"
                    checked={detour}
                    onChange={(e) => setDetour(e.target.checked)}
                  />
                  {t('换层绕障', 'Layer detour')}
                </label>
                {autoWidth && (
                  <label>
                    {t('差分目标 (Ω)，留空使用规则', 'Differential target (Ω), blank for rules')}
                    <input
                      type="number"
                      step="any"
                      value={ohms}
                      onChange={(e) => setOhms(e.target.value)}
                    />
                  </label>
                )}
              </div>
            )}
            {mode === 'autoroute' && (
              <label className="eng-check">
                <input
                  type="checkbox"
                  checked={staged}
                  onChange={(e) => setStaged(e.target.checked)}
                />
                {t(
                  '仅试布当前工序，失败回退整批',
                  'Route current stage only, roll back on failure',
                )}
              </label>
            )}
            {!zone && ['outline', 'pour'].includes(mode) && (
              <label className="eng-check">
                <input
                  type="checkbox"
                  checked={custom}
                  onChange={(e) => setCustom(e.target.checked)}
                />
                {t('自定义多边形', 'Custom polygon')}
              </label>
            )}
            {custom && (
              <label>
                {t('顶点坐标，每行一组 X Y', 'Vertices, one X Y pair per line')}
                <textarea
                  rows={5}
                  value={points}
                  onChange={(e) => setPoints(e.target.value)}
                  placeholder={'-22 -22\n22 -22\n22 22\n-22 22'}
                />
              </label>
            )}
            {mode === 'pour' && (
              <label className="eng-check">
                <input
                  type="checkbox"
                  checked={removeIslands}
                  onChange={(e) => setRemove(e.target.checked)}
                />
                {t('移除未接入同网铜箔的孤岛', 'Remove islands with no connection to the same net')}
              </label>
            )}
            {mode === 'autoroute' && (
              <label className="eng-check">
                <input
                  type="checkbox"
                  checked={autoWidth}
                  onChange={(e) => setAutoWidth(e.target.checked)}
                />
                {t('线宽跟随规则', 'Use rule-based widths')}
              </label>
            )}
            {mode === 'autoroute' && (
              <label className="eng-check">
                <input type="checkbox" checked={grid} onChange={(e) => setGrid(e.target.checked)} />
                {t(
                  '多层寻路与自动换层（需封闭板框）',
                  'Route across enabled layers (requires a closed outline)',
                )}
              </label>
            )}
            <datalist id="eng-nets">
              {nets.map((n) => (
                <option key={n} value={n} />
              ))}
            </datalist>
            {mode === 'stitch' && <h4>{t('层对与孔型', 'Layers and via type')}</h4>}
            <div className="eng-fields">
              {!zone && !staged && ['pour', 'stitch', 'autoroute'].includes(mode) && (
                <label>
                  {mode === 'autoroute'
                    ? t('网络列表，留空为全部', 'Nets, leave empty for all')
                    : t('网络', 'Net')}
                  <input list="eng-nets" value={net} onChange={(e) => setNet(e.target.value)} />
                </label>
              )}
              {mode === 'stitch' && (
                <label>
                  {t('过孔类型', 'Via type')}
                  <select value={viaType} onChange={(e) => setViaType(e.target.value)}>
                    <option value="">{t('按层对推断', 'Infer from span')}</option>
                    {Object.entries(viaNames).map(([value, name]) => (
                      <option key={value} value={value}>
                        {name}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              {mode === 'analysis' && layers.length > 1 && (
                <label className="eng-check">
                  <input
                    type="checkbox"
                    checked={physical}
                    onChange={(e) => usePhysical(e.target.checked)}
                  />
                  {t('读取实际叠层', 'Use board stack')}
                </label>
              )}
              {mode === 'analysis' && physical && (
                <label>
                  {t('参考铜层', 'Reference layer')}
                  <select value={reference} onChange={(e) => setReference(e.target.value)}>
                    {layers.map((l) => (
                      <option key={l} disabled={l === layer}>
                        {l}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              {!zone &&
                (['pour', 'stitch', 'route_pair'].includes(mode) ||
                  (mode === 'analysis' && physical)) && (
                  <label>
                    {mode === 'stitch' ? t('起始层', 'Start layer') : t('铜层', 'Copper layer')}
                    <select
                      value={layer}
                      onChange={(e) => {
                        const next = e.target.value;
                        if (reference === next) setReference(layer);
                        if (endLayer === next) setEndLayer(layer);
                        setLayer(next);
                      }}
                    >
                      {layers.map((l) => (
                        <option key={l}>{l}</option>
                      ))}
                    </select>
                  </label>
                )}
              {mode === 'stitch' && (
                <label>
                  {t('终止层', 'End layer')}
                  <select value={endLayer} onChange={(e) => setEndLayer(e.target.value)}>
                    {layers.map((l) => (
                      <option key={l} disabled={l === layer}>
                        {l}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              {mode === 'route_pair' &&
                [
                  t('正端起点', 'Positive source'),
                  t('正端终点', 'Positive target'),
                  t('负端起点', 'Negative source'),
                  t('负端终点', 'Negative target'),
                ].map((label, i) => (
                  <label key={label} className="eng-endpoint">
                    {label}
                    <select
                      aria-label={label}
                      value={ids[i]}
                      onChange={(e) => setIds(ids.map((v, j) => (i === j ? e.target.value : v)))}
                    >
                      <option value="">{t('选择焊盘', 'Select a pad')}</option>
                      {pads.map((o) => (
                        <option
                          key={o.id}
                          value={o.id}
                          disabled={
                            !pairNets.has(o.net!) ||
                            ids.some((id, index) => index !== i && o.id === id)
                          }
                        >
                          {o.net} · {String(o.name ?? o.reference ?? o.number ?? '')} ({o.x / MM},{' '}
                          {o.y / MM})
                        </option>
                      ))}
                    </select>
                  </label>
                ))}
              {mode === 'tune' && (
                <label>
                  {t('目标线段', 'Trace to tune')}
                  <select
                    aria-label={t('目标线段', 'Trace to tune')}
                    value={ids[0]}
                    onChange={(e) => setIds([e.target.value])}
                  >
                    <option value="">{t('选择直线', 'Select a straight trace')}</option>
                    {tracks.map((o) => (
                      <option key={o.id} value={o.id}>
                        {o.net} · ({o.x / MM}, {o.y / MM}) → {o.x2! / MM}, {o.y2! / MM}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              {mode === 'stitch' && <h4>{t('阵列范围', 'Array region')}</h4>}
              {fields
                .filter((k) => !physical || !['height', 'thickness', 'er'].includes(k))
                .map((k) => (
                  <label
                    key={k}
                    className={
                      mode === 'stitch' && ['diameter', 'drill', 'pitch'].includes(k)
                        ? 'eng-size'
                        : undefined
                    }
                  >
                    {names[k]}
                    {k === 'side' ? (
                      <select
                        value={values[k]}
                        onChange={(e) => setValues({ ...values, [k]: e.target.value })}
                      >
                        <option value="1">{t('正向', 'Positive')}</option>
                        <option value="-1">{t('反向', 'Negative')}</option>
                      </select>
                    ) : (
                      <span className={mode === 'stitch' ? 'eng-unit' : undefined} data-unit="mm">
                        <input
                          type="number"
                          step="any"
                          value={values[k]}
                          onChange={(e) => setValues({ ...values, [k]: e.target.value })}
                        />
                      </span>
                    )}
                  </label>
                ))}
            </div>
            {mode === 'route_pair' && detour && (
              <div className="eng-path-vias">
                <label>
                  {t('绕行层', 'Detour layer')}
                  <select value={endLayer} onChange={(e) => setEndLayer(e.target.value)}>
                    {layers.map((l) => (
                      <option key={l} value={l} disabled={l === layer}>
                        {copperKey(l)}
                      </option>
                    ))}
                  </select>
                </label>
                {['via_diameter', 'via_drill'].map((k) => (
                  <label key={k}>
                    {names[k]}
                    <input
                      type="number"
                      min="0"
                      step="any"
                      value={values[k]}
                      onChange={(e) => setValues({ ...values, [k]: e.target.value })}
                    />
                  </label>
                ))}
                <label>
                  {t('每网最多换层', 'Max transitions per net')}
                  <select
                    aria-label={t('每网最多换层', 'Max transitions per net')}
                    value={maxTransitions}
                    onChange={(e) => setMaxTransitions(Number(e.target.value))}
                  >
                    {[2, 4, 6, 8].map((n) => (
                      <option key={n} value={n}>
                        {n}
                      </option>
                    ))}
                  </select>
                </label>
                <small>
                  {t(
                    '优先同层，其次减少过孔。仍受网络过孔规则限制。',
                    'Prefer the same layer, then fewer vias. Net via limits still apply.',
                  )}
                </small>
              </div>
            )}
            {mode === 'tune' && (
              <div className="eng-meander">
                <label htmlFor="eng-position">
                  {t('蛇形位置', 'Meander position')}　{position}%
                </label>
                <label className="eng-check">
                  <input
                    type="checkbox"
                    checked={live}
                    onChange={(e) => setLive(e.target.checked)}
                  />
                  {t('实时试算', 'Live preview')}
                </label>
                <input
                  type="range"
                  id="eng-position"
                  min="0"
                  max="100"
                  step="1"
                  aria-label={t('蛇形位置', 'Meander position')}
                  aria-valuetext={position + '%'}
                  value={position}
                  onChange={(e) => setPosition(Number(e.target.value))}
                />
                <small>0%</small>
                <small>100%</small>
              </div>
            )}
          </>
        )}
      </fieldset>
      {copperTool && (
        <aside className="eng-candidate">
          <div>
            <h4>
              {removing
                ? t('移除后示意', 'After removal')
                : t('候选几何预览', 'Candidate geometry')}
            </h4>
            {mode === 'stitch' ? (
              <span>
                {layer} → {endLayer} · {viaNames[resolvedVia]}
              </span>
            ) : (
              report && <span>{t('尚未应用', 'Not applied')}</span>
            )}
          </div>
          {report && (geometry.length > 0 || removed.length > 0) && (
            <GeometryPreview
              doc={doc}
              parts={geometry}
              ids={ids}
              removal={removing ? removed : undefined}
            />
          )}
          {report && mode === 'teardrops' && !removed.length && !geometry.length && (
            <p>
              {removing
                ? t('当前板图没有可移除的泪滴。', 'No teardrops to remove from this board.')
                : t(
                    '没有生成泪滴。请检查所选网络、补强位置和铜间距。',
                    'No teardrops generated. Check nets, targets and copper clearances.',
                  )}
            </p>
          )}
          {report && mode === 'stitch' && (
            <strong role="status">
              <Icon name="ui/circle-check" size={16} />
              {summary(report)}
            </strong>
          )}
          {reason && <p className="eng-info">{reason}</p>}
          {busy && <p role="status">{t('正在计算…', 'Calculating…')}</p>}
          {error && <p role="alert">{simulationText(error)}</p>}
          {!reason && !busy && !error && (
            <p className="eng-info">
              <Icon name="ui/circle-alert" size={15} />
              {!report
                ? t(
                    '点击试算，检查铜箔与过孔的变化。',
                    'Preview to inspect changes to copper and vias.',
                  )
                : mode === 'stitch'
                  ? t('放置前请检查所跨铜层的连接。', 'Check copper connections before placement.')
                  : t('试算不会修改板图。', 'Preview leaves the board unchanged.')}
            </p>
          )}
        </aside>
      )}
      {!copperTool && reason && <p className="eng-info">{reason}</p>}
      {previewing && <p role="status">{t('正在试算…', 'Previewing…')}</p>}
      {!reason && !report && !busy && !previewing && !error && previewRequired && (
        <p className="eng-info">
          {t(
            '请先试算，检查实际生成的铜线和过孔。关闭窗口可取消。',
            'Preview to inspect generated traces and vias. Close to cancel.',
          )}
        </p>
      )}
      {!copperTool && busy && <p role="status">{t('正在计算…', 'Calculating…')}</p>}
      {!copperTool && error && <p role="alert">{simulationText(error)}</p>}
      {!copperTool && report && (
        <>
          <strong role="status">{summary(report)}</strong>
          {!!report.thermal_targets && (
            <p>
              {t('有效辐条', 'Conducting spokes')} {report.thermal_spokes} ·{' '}
              {t('连接不足', 'Incomplete contacts')} {report.thermal_deficits?.length ?? 0}
            </p>
          )}
          {report.impedance && (
            <p>
              {t('差分估算', 'Pair estimate')} {report.impedance.estimated_ohm.toFixed(2)} Ω ·{' '}
              {report.impedance.width_nm / MM} mm{' '}
              {report.impedance.reference_assumed && t('参考面为假设', 'Assumed reference')}
            </p>
          )}
          {report.transitions != null && (
            <small>
              {t('每网换层', 'Transitions per net')} {report.transitions} /{' '}
              {report.transition_limit}
            </small>
          )}
          {report.detour_impedance && (
            <p>
              {report.detour_impedance.layer} · {t('差分估算', 'Pair estimate')}{' '}
              {report.detour_impedance.estimated_ohm.toFixed(2)} Ω{' '}
              {report.detour_impedance.reference_assumed && t('参考面为假设', 'Assumed reference')}
            </p>
          )}
          {report.stage && (
            <p>
              {report.stage} → {report.next}
            </p>
          )}
          {report.single_ohm !== undefined && <StackPreview stack={report} />}
          {!!geometry.length && (
            <GeometryPreview
              doc={doc}
              parts={geometry}
              ids={ids}
              gap={report.gap}
              pair={report.skew_nm != null}
            />
          )}
          {report.triangles !== undefined && (
            <p>
              {t('有效填充三角形', 'Fill triangles')} {report.triangles} ·{' '}
              {t('移除孤岛', 'Removed islands')} {report.removed_islands ?? 0}
            </p>
          )}
          {mode === 'autoroute' && !geometry.length && (
            <p>
              {t(
                '未生成新走线，请核对网络和飞线。',
                'No new traces. Check the selected nets and airwires.',
              )}
            </p>
          )}
          {report.budget_exhausted && (
            <p>
              {t(
                '已达本次寻路预算，请按网络分批处理剩余飞线。',
                'Routing budget reached. Process the remaining nets in batches.',
              )}
            </p>
          )}
          {report.diagnostics && <Diagnostics items={report.diagnostics} />}
          {report.failed?.map((f, i) => (
            <p key={i}>
              {f.net}　{f.reason?.message}
            </p>
          ))}
          {report.assumptions && (
            <p>
              {t(
                report.assumptions,
                'Single-reference microstrip approximation. Net lengths include unique straight traces across layers and exclude via and branch timing.',
              )}
            </p>
          )}
          {!!report.nets?.length && (
            <table>
              <thead>
                <tr>
                  <th>{t('网络', 'Net')}</th>
                  <th>{t('累计铜长 / mm', 'Copper length / mm')}</th>
                  <th>{t('估计延迟 / ps', 'Estimated delay / ps')}</th>
                </tr>
              </thead>
              <tbody>
                {report.nets.map((n) => (
                  <tr key={n.net}>
                    <td>{n.net}</td>
                    <td>{(n.length_nm / MM).toFixed(3)}</td>
                    <td>{n.delay_ps.toFixed(1)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </>
      )}
      <footer>
        {report && (mode === 'route_pair' || mode === 'tune') && (
          <span className="eng-path-ready">
            {t('预览有效', 'Preview ready')} · R{doc.revision}
          </span>
        )}
        {copperTool && (
          <span>
            {mode === 'stitch'
              ? t('试算不会修改板图。', 'Preview leaves the board unchanged.')
              : t('修改参数后需重新试算', 'Preview again after changing settings')}
          </span>
        )}
        <button disabled={busy} onClick={close}>
          {t('关闭', 'Close')}
        </button>
        {mode !== 'hole' && (
          <button disabled={busy || !!reason} onClick={() => void run()}>
            {copperTool && <Icon name="ui/play" size={16} />}
            {erc
              ? t('重新检查', 'Recheck')
              : mode === 'analysis'
                ? t('计算', 'Calculate')
                : t('试算', 'Preview')}
          </button>
        )}
        {!erc && !physical && (
          <button
            className="primary"
            disabled={
              busy ||
              !!reason ||
              (previewRequired && !geometry.length) ||
              ((mode === 'teardrops' ||
                (mode === 'pour' && (!!zone || padsMode !== 'solid' || viasMode !== 'solid'))) &&
                !report)
            }
            onClick={() => void run(true)}
          >
            {copperTool && <Icon name="ui/check" size={16} />}
            {mode === 'analysis' ? t('保存叠层', 'Save stackup') : t('应用', 'Apply')}
          </button>
        )}
      </footer>
    </section>
  );
}
