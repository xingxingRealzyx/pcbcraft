import { displayCopper, copperKey, layerColor, layerTitle, type CopperRow } from './stackup';
import type { BoardRules } from './boardRules';
export type Kind = 'sch' | 'schlib' | 'pcb' | 'pcblib' | 'libpkg' | 'intlib' | 'dblib';
export const types: Record<
  Kind,
  { title: string; ext: string; icon: string; description: string }
> = {
  sch: { title: '原理图', ext: 'SchDoc', icon: 'sch-doc', description: '图纸、器件实例与电气连接' },
  schlib: {
    title: '原理图库',
    ext: 'SchLib',
    icon: 'sym-doc',
    description: '符号几何、引脚和器件模型',
  },
  pcb: { title: 'PCB', ext: 'PcbDoc', icon: 'pcb-doc', description: '板框、元件布局与交互布线' },
  pcblib: { title: 'PCB 库', ext: 'PcbLib', icon: 'fp-doc', description: '封装、焊盘与装配轮廓' },
  libpkg: {
    title: '集成库工程',
    ext: 'LibPkg',
    icon: 'pkg-doc',
    description: '源库、引脚映射与编译输出',
  },
  dblib: {
    title: '数据库库',
    ext: 'DbLib',
    icon: 'database',
    description: '数据库连接、字段映射与器件查询',
  },
  intlib: {
    title: '已编译集成库',
    ext: 'IntLib',
    icon: 'output',
    description: '已打包的只读器件与模型资源',
  },
};
export const newKinds: Kind[] = ['sch', 'schlib', 'pcb', 'pcblib', 'libpkg'];
export const MM = 1_000_000;
export type Point = { x: number; y: number };
export type Obj = Point & {
  id: string;
  type: string;
  x2?: number;
  y2?: number;
  mid_x?: number;
  mid_y?: number;
  w?: number;
  h?: number;
  name?: string;
  number?: string;
  layer?: string;
  net?: string;
  width?: number;
  diameter?: number;
  drill?: number;
  rotation?: number;
  pts?: number[][];
  contours?: number[][][];
  polygon_nm?: [number, number][];
  layers?: string[];
  bounds_nm?: [number, number, number, number];
  text?: string;
  electrical_type?: string;
  [key: string]: unknown;
};
export type Drawing = {
  drill_layers?: string[];
  type: string;
  net?: string;
  role?: string;
  owner?: string;
  pts?: number[][];
  x?: number;
  y?: number;
  r?: number;
  color: string;
  width?: number;
  layer: string;
  fill?: boolean;
  opacity?: number;
  closed?: boolean;
};
export type Doc = {
  id: string;
  name: string;
  path: string | null;
  kind: Kind;
  dirty: boolean;
  read_only: boolean;
  revision: number;
  can_undo: boolean;
  can_redo: boolean;
  data: {
    objects: Obj[];
    grid_nm?: number;
    layers?: (string | CopperRow)[];
    board_thickness_nm?: number;
    rules?: BoardRules;
    drawing?: Drawing[];
    nets?: string[];
    read_only_reason?: string;
    board_bounds_nm?: [number, number, number, number] | null;
    component?: unknown;
    [key: string]: unknown;
  };
};
export type Workspace = { active: string | null; documents: Doc[]; sequence?: number };
export type Diagnostic = {
  code: string;
  message: string;
  severity?: string;
  path?: string;
  object_id?: string;
  object_ids?: string[];
  related_id?: string;
  locations_nm?: [number, number][];
  layers?: string[];
};
export type Validation = { valid?: boolean; diagnostics: Diagnostic[] };
export type Tool =
  | 'select'
  | 'move_footprint'
  | 'edit_track'
  | 'pan'
  | 'measure'
  | 'component'
  | 'wire'
  | 'net_label'
  | 'power'
  | 'junction'
  | 'no_connect'
  | 'port'
  | 'text'
  | 'body'
  | 'pin'
  | 'outline'
  | 'footprint'
  | 'track'
  | 'via'
  | 'pad'
  | 'silk'
  | 'model3d'
  | 'keepout';
export type ToolSpec = { mode: Tool; label: string; icon: string };
const tool = (mode: Tool, label: string, icon: string): ToolSpec => ({ mode, label, icon });
export const toolsByKind: Record<Kind, ToolSpec[]> = {
  sch: [
    tool('component', '放置器件', 'eda/place-component'),
    tool('wire', '导线', 'eda/wire'),
    tool('net_label', '网络标签', 'eda/net-label'),
    tool('power', '电源端子', 'eda/power-port'),
    tool('no_connect', '未连接标记', 'ui/x'),
    tool('junction', '连接点', 'ui/circle-dot'),
    tool('port', '端口', 'ui/plug'),
    tool('text', '文字', 'ui/file'),
  ],
  schlib: [
    tool('body', '符号本体', 'eda/symbol-body'),
    tool('pin', '引脚', 'eda/pin'),
    tool('text', '文字', 'ui/file'),
  ],
  pcb: [
    tool('outline', '定义板框', 'eda/board-outline'),
    tool('track', '交互布线', 'eda/route'),
    tool('via', '过孔', 'eda/via'),
    tool('pad', '焊盘', 'eda/pad'),
    tool('keepout', '禁布区', 'ui/square'),
    tool('silk', '丝印线', 'eda/footprint-outline'),
    tool('text', '文字', 'ui/file'),
  ],
  pcblib: [
    tool('pad', '焊盘', 'eda/pad'),
    tool('silk', '丝印轮廓', 'eda/footprint-outline'),
    tool('outline', '封装外形', 'eda/board-outline'),
    tool('model3d', '模型定位', 'eda/body-3d'),
    tool('text', '文字', 'ui/file'),
  ],
  libpkg: [],
  intlib: [],
  dblib: [],
};
export const importedBoardTools: ToolSpec[] = [
  tool('move_footprint', '移动封装', 'eda/place-footprint'),
  tool('edit_track', '编辑走线', 'ui/waypoints'),
  tool('track', '交互布线', 'eda/route'),
];
export function canMoveBoardObject(o: Obj) {
  return !o.locked && (o.type === 'footprint' || o.type === 'track');
}
export function canEditBoardField(o: Obj, field: string) {
  if (!canMoveBoardObject(o)) return false;
  return o.type === 'footprint'
    ? ['x', 'y', 'rotation'].includes(field)
    : ['x', 'y', 'mid_x', 'mid_y', 'x2', 'y2', 'width', 'layer', 'net'].includes(field);
}

export const labels: Record<string, string> = Object.fromEntries(
  Object.values(toolsByKind)
    .flat()
    .map((t) => [t.mode, t.label]),
);
Object.assign(labels, {
  component: '器件',
  footprint: '封装',
  outline: '板框 / 轮廓',
  body: '符号本体',
  track: '走线',
  select: '选择',
  move_footprint: '移动封装',
  edit_track: '编辑走线',
  pan: '平移',
  measure: '测量',
});
export const facets = [
  ['symbol', '符号', 'eda/symbol-body'],
  ['land', '2D 封装', 'eda/fp-doc'],
  ['body', '3D 封装', 'eda/body-3d'],
  ['time', '器件时域特性', 'ui/waypoints'],
  ['freq', '器件频域特性', 'ui/sliders-horizontal'],
] as const;
export type Facet = (typeof facets)[number][0];
export function objectName(o: Obj) {
  return String(
    o.name || (o.number ? (labels[o.type] || o.type) + ' ' + o.number : labels[o.type] || o.type),
  );
}
export function defaultGrid(kind: Kind) {
  return kind === 'sch' || kind === 'schlib' ? 1_270_000 : 250_000;
}
export function mm(n: number | undefined) {
  return Number(((n || 0) / MM).toFixed(5)).toString();
}
export function basename(path: string) {
  return path.split(/[\\/]/).pop() || path;
}
export const lines = new Set(['wire', 'track', 'silk', 'pin']);
export const rectangles = new Set(['body', 'outline', 'keepout']);
export function makeObject(type: Tool, doc: Doc, a: Point, b: Point, layer: string): Partial<Obj> {
  const seq = doc.data.objects.filter((o) => o.type === type).length + 1;
  const o: Partial<Obj> = { type, x: a.x, y: a.y };
  if (lines.has(type))
    Object.assign(o, {
      x2: b.x,
      y2: b.y,
      width: type === 'track' ? 250_000 : type === 'silk' ? 150_000 : 200_000,
    });
  if (rectangles.has(type))
    Object.assign(o, {
      x: Math.round((a.x + b.x) / 2),
      y: Math.round((a.y + b.y) / 2),
      w: Math.abs(b.x - a.x),
      h: Math.abs(b.y - a.y),
    });
  switch (type) {
    case 'body':
      o.name = basename(doc.name).split('.')[0];
      break;
    case 'component':
      Object.assign(o, { name: 'U' + seq, w: 6 * MM, h: 4 * MM });
      break;
    case 'footprint':
      Object.assign(o, { name: 'U' + seq, w: 4 * MM, h: 5 * MM });
      break;
    case 'pad':
      Object.assign(o, { number: String(seq), w: 1_800_000, h: 650_000 });
      break;
    case 'via':
      Object.assign(o, { diameter: 800_000, drill: 400_000 });
      break;
    case 'pin':
      Object.assign(o, { number: String(seq), name: 'PIN' + seq, electrical_type: 'passive' });
      break;
    case 'net_label':
    case 'port':
      o.name = 'NET' + seq;
      break;
    case 'power':
      o.name = 'VCC';
      break;
    case 'text':
      o.text = 'Text ' + seq;
      break;
    case 'model3d':
      Object.assign(o, { name: '3D Body', w: 4 * MM, h: 5 * MM });
      break;
  }
  if (doc.kind === 'pcb' || doc.kind === 'pcblib')
    o.layer =
      type === 'outline'
        ? 'Board Outline'
        : type === 'silk'
          ? 'Top Overlay'
          : type === 'model3d'
            ? '3D Body'
            : layer;
  return o;
}
export function moveObject(o: Obj, dx: number, dy: number) {
  const changes: Partial<Obj> = { x: o.x + dx, y: o.y + dy };
  if (Array.isArray(o.points)) changes.points = o.points.map(([x,y]) => [x + dx, y + dy]);
  if (o.x2 !== undefined) changes.x2 = o.x2 + dx;
  if (o.y2 !== undefined) changes.y2 = o.y2 + dy;
  if (o.mid_x !== undefined) changes.mid_x = o.mid_x + dx;
  if (o.mid_y !== undefined) changes.mid_y = o.mid_y + dy;
  return changes;
}

export function displayWorkspace(w: Workspace): Workspace {
  return {
    ...w,
    documents: w.documents.map((d) =>
      d.path && d.name !== basename(d.path) ? { ...d, name: basename(d.path) } : d,
    ),
  };
}
export function boardLayers(doc?: Doc) {
  if (doc?.kind !== 'pcb' && doc?.kind !== 'pcblib') return [];
  const raw = doc.data.layers ?? [];
  const layers: CopperRow[] = [], seen = new Set<string>();
  function add(name: string, color?: string, row?: CopperRow) {
    if (seen.has(copperKey(name))) return;
    seen.add(copperKey(name));
    layers.push({name, color: color || layerColor(name), ...row});
  }
  const include = (name: string) => {
    const l = raw.find(l => layerTitle(l) === name);
    add(name, undefined, typeof l === 'object' ? l : undefined);
  };
  for (const name of displayCopper(doc.data)) include(name);
  for (const l of raw) include(layerTitle(l));
  if (!doc.data.imported_kicad) {
    add('Top Overlay', '#d7ca93');
    add('Bottom Overlay', '#ac9eb7');
    add('Board Outline', '#bca96b');
    for (const o of doc.data.objects || []) if (o.layer) add(o.layer);
  }
  return layers as (string | CopperRow)[];
}

export function trackOptions(doc: Doc, field: string) {
  if (!doc.data.imported_kicad) return undefined;
  if (field === 'net') return Array.from(new Set(['', ...(doc.data.nets || [])]));
  if (field === 'layer')
    return boardLayers(doc)
      .map((l) => (typeof l === 'string' ? l : l.name))
      .filter((n) => n.endsWith('.Cu'));
  return undefined;
}

export const docIcon = (kind: Kind) =>
  kind === 'dblib' ? 'ui/database' : 'eda/' + types[kind].icon;

export type BoardFace = 'front' | 'back';

// KiCad stores both faces in the same board coordinate system.
export function hiddenLayers(doc: Doc | undefined, face: BoardFace) {
  const hidden = new Set<string>();
  for (const l of boardLayers(doc)) {
    const name = typeof l === 'string' ? l : l.name;
    if (doc?.data.imported_kicad) {
      const faceLayers = face === 'front' ? ['F.Cu', 'F.SilkS'] : ['B.Cu', 'B.SilkS'];
      if (!['Edge.Cuts', 'Drills', ...faceLayers].includes(name)) hidden.add(name);
    } else if (typeof l === 'object' && 'visible' in l && l.visible === false) {
      hidden.add(name);
    }
  }
  return hidden;
}
