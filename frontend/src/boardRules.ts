import { t } from './i18n';
// Keep distances in nanometres in the document and use decimal millimetres
// only inside the edit buffer. Empty fields never turn into zero constraints.
import { draftPolicy, parsePolicy, type WidthPolicy, type PolicyDraft } from './widthPolicy';
import { MM } from './model';

const names = {
  get min_track_width() {return t('最小线宽','Minimum width')},
  get preferred_track_width() {return t('推荐线宽','Preferred width')},
  get max_track_width() {return t('最大线宽','Maximum width')},
  get clearance() {return t('最小铜间距','Copper clearance')},
  get min_drill() {return t('最小钻孔','Minimum drill')},
  get min_via_diameter() {return t('最小过孔外径','Minimum via diameter')},
  get min_annular_ring() {return t('最小环宽','Minimum annular ring')},
  get board_edge_clearance() {return t('板边退让','Edge clearance')},
  get hole_clearance() {return t('最小孔间距','Hole clearance')},
  get same_net_clearance() {return t('同网窄缝阈值','Same-net gap threshold')},
  get min_segment_length() {return t('最短线段','Minimum segment length')},
  get min_gap() {return t('最小线边间距','Minimum edge gap')},
  get max_gap() {return t('最大耦合间距','Maximum coupled gap')},
  get max_skew() {return t('最大铜长差','Maximum skew')},
  get max_uncoupled() {return t('最大未耦合长度','Maximum uncoupled length')},
  get max_vias() {return t('每网过孔上限','Via limit per net')},
  get priority() {return t('优先级','Priority')},
};
export type Field = keyof typeof names;
export const isCount = (key: Field) => key === 'priority' || key === 'max_vias';
export const label = (key: Field) => names[key] + (isCount(key) ? '' : ' (mm)');
export const copper = { get track() {return t('走线','Track')}, get via() {return t('过孔','Via')}, get pad() {return t('焊盘','Pad')}, get zone() {return t('覆铜','Zone')} };
export type Copper = keyof typeof copper;
export type Layer = 'F.Cu' | 'B.Cu' | `In${number}.Cu`;
export const layerName: Record<Layer, string> = {
  ...Object.fromEntries(Array.from({length:62}, (_,i) => ['In'+(i+1)+'.Cu', 'In'+(i+1)+'.Cu'])), get 'F.Cu'() {return t('顶层','Top')}, get 'B.Cu'() {return t('底层','Bottom')} };
export type Bounds<T> = Partial<Record<Field, T>> & { allowed_layers?: Layer[] };
type Group<T, N> = Bounds<T> & { name: string; nets: N };
type Scope<T, N> = Bounds<T> & {
  name: string;
  enabled?: boolean;
  nets?: N;
  net_class?: string;
  layer?: Layer;
};
type Pair<T> = Partial<Record<Field, T>> & {
  name: string;
  positive: string;
  negative: string;
  reference_net?: string;
};
type Matrix<T> = { a: Copper; b: Copper; clearance: T };
type Rules<T, N> = Bounds<T> & import('./RoutingRules').RoutingFields & {
  net_classes?: Group<T, N>[];
  scopes?: Scope<T, N>[];
  differential_pairs?: Pair<T>[];
  clearance_matrix?: Matrix<T>[];
  forbid_via_in_pad?: boolean;
  routing_quality?: { warnings: 'hold' | 'error' };
  avoid_acute_angles?: boolean;
  avoid_right_angles?: boolean;
  pair_channel_protection?: boolean;
  pair_channel_clearance?: number;
  stackup?: Record<string, number>;
  solder_mask_margin?: number;
  width_policy?: T extends string ? PolicyDraft : WidthPolicy;
};
export type BoardRules = Rules<number, string[]>;
export type Draft = Rules<string, string>;

export type RuleReport = {
  net: string;
  layer: Layer;
  net_class: string | null;
  effective: Bounds<number> & {automatic_layers?: Layer[]};
  matched_scopes: string[];
  selected_scopes: Partial<Record<Field | 'allowed_layers', string>>;
};
export const pairRegions = ['trunk', 'breakout', 'pad', 'branch'] as const;
export type PairRegion = (typeof pairRegions)[number];
export type ReturnTransition = {
  object_id: string;
  location_nm: [number, number];
  layers: string[];
  reference_layers: (string | null)[];
  status: 'bridged' | 'shared_plane' | 'unbridged' | 'unknown';
  bridge_id: string | null;
  bridge_name?: string | null;
  bridge_type?: 'via' | 'pad' | null;
  bridge_location_nm: [number, number] | null;
  bridge_distance_nm: number | null;
};
export type ReturnTopology = {
  reference_net: string;
  complete: boolean;
  via_clearance_nm: number;
  plane_gap_nm: number;
  unknown_gap_nm: number;
  transition_count: number;
  unbridged_count: number;
  unknown_count: number;
  max_bridge_distance_nm: number;
  transitions: ReturnTransition[];
};
export type PairSpan = {
  object_id: string;
  layer: string;
  length_nm: number;
  locations_nm: [[number, number], [number, number]];
  reference_layer?: string;
  region?: PairRegion;
  gap_kind?: 'via_clearance' | 'plane_gap' | 'mixed' | 'unknown';
};
export type PairMeasurement = {
  name: string;
  complete: boolean;
  complex_topology: boolean;
  length_delta_nm?: number;
  nets: {
    net: string;
    length_nm: number;
    uncoupled_nm?: number;
    unreferenced_nm?: number;
    uncoupled_by_region_nm?: Record<PairRegion, number>;
    return_topology?: ReturnTopology;
    uncoupled_spans?: PairSpan[];
    uncoupled_span_count?: number;
    unreferenced_spans?: PairSpan[];
    unreferenced_span_count?: number;
  }[];
};

export function networkList(text: string) {
  return text.split(/[,，\n]/).map(n => n.trim()).filter(Boolean);
}

export function displayValue(value: number, key: Field) {
  return String(value / (isCount(key) ? 1 : MM));
}

function readValue(text: string, key: Field) {
  const raw = text.trim();
  if (!raw) return undefined;
  if (!(isCount(key) ? /^-?\d+$/.test(raw) : /^(?:\d+\.?\d{0,6}|\.\d{1,6})$/.test(raw))) {
    throw Error(names[key] + (isCount(key) ? t('应为整数',' must be an integer') : t('应为非负数，最多保留六位小数',' must be non-negative with at most six decimal places')));
  }
  const n = Math.round(Number(raw) * (isCount(key) ? 1 : MM));
  if (!Number.isSafeInteger(n) || (key === 'max_vias' && n < 0)) throw Error(names[key] + t('超出范围',' is out of range'));
  return n;
}

// Unknown keys (for example stackup or future library metadata) must survive
// a round trip through every tab. Only transform fields owned by this editor.
function convert<From,To>(row: Partial<Record<Field,From>>, fn: (v: From, k: Field) => To | undefined) {
  const out: Record<string, unknown> = { ...row };
  for (const key of Object.keys(names) as Field[]) {
    const raw = row[key];
    if (raw == null) continue;
    const value = fn(raw,key);
    if (value === undefined) delete out[key];
    else out[key] = value;
  }
  return out as Partial<Record<Field,To>>;
}

export function draftOf(input: BoardRules): Draft {
  const draft: Draft = convert(input,displayValue);
  if (input.net_classes) draft.net_classes = input.net_classes.map(c => ({
    ...convert(c,displayValue), name:c.name, nets:c.nets.join(', '),
  }));
  if (input.scopes) draft.scopes = input.scopes.map(s => ({
    ...convert(s,displayValue), name:s.name, nets:s.nets?.join(', '),
  }));
  if (input.differential_pairs) draft.differential_pairs = input.differential_pairs.map(p => ({
    ...convert(p,displayValue), name:p.name, positive:p.positive, negative:p.negative,
  }));
  if (input.clearance_matrix) draft.clearance_matrix = input.clearance_matrix.map(c => ({
    ...c, clearance:displayValue(c.clearance,'clearance'),
  }));
  if(input.width_policy) draft.width_policy = draftPolicy(input.width_policy);
  return draft;
}

function requireName(name:string,kind:string) {
  if (!name.trim()) throw Error(t('请填写','Enter a ')+kind);
  return name.trim();
}
export function rulesOf(input: Draft): BoardRules {
  const rules: BoardRules = convert(input,readValue);
  if (input.net_classes) rules.net_classes = input.net_classes.map(c => {
    const name = requireName(c.name,t('网络类名称','net class name'));
    const nets = networkList(c.nets);
    if (!nets.length) throw Error(t('请为网络类「'+name+'」选择网络','Select nets for class '+name));
    return {...convert(c,readValue),name,nets};
  });
  if (input.scopes) rules.scopes = input.scopes.map(s => {
    const nets = networkList(s.nets ?? '');
    if (s.nets?.trim() && !nets.length) throw Error(t('请为作用域填写有效的网络列表','Enter a valid net list for this scope'));
    return {...convert(s,readValue), name:requireName(s.name,t('作用域名称','scope name')),net_class:s.net_class?.trim() || undefined, nets:nets.length ? nets : undefined};
  });
  if (input.differential_pairs) rules.differential_pairs = input.differential_pairs.map(p => ({
    ...convert(p,readValue), name:requireName(p.name,t('差分对名称','Pair name')),
    positive:requireName(p.positive,t('正端网络','Positive net')),negative:requireName(p.negative,t('负端网络','Negative net')),
    reference_net:p.reference_net?.trim() || undefined,
  }));
  if (input.clearance_matrix) rules.clearance_matrix = input.clearance_matrix.flatMap(c => {
    const value = readValue(c.clearance,'clearance');
    return value === undefined ? [] : [{...c,clearance:value}];
  });
  if(input.width_policy) rules.width_policy = parsePolicy(input.width_policy);
  return rules;
}
