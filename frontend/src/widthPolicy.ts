import { MM, type Diagnostic } from './model';
import type { Layer } from './boardRules';
import { t } from './i18n';

export type WidthSource = 'rule' | 'inherit' | 'manual' | 'smart';
export type WidthRegion<T> = {
  name: string;
  net?: string;
  layer?: Layer;
  enabled?: boolean;
  priority?: T;
  x1: T;
  y1: T;
  x2: T;
  y2: T;
  min_width_nm: T;
  max_length_nm: T;
  taper_nm: T;
};
export type WidthPolicy = { presets_nm?: number[]; regions?: WidthRegion<number>[] };
export type PolicyDraft = { presets_nm?: string; regions?: WidthRegion<string>[] };
export type Neck = {
  region: string;
  layer: string;
  width_nm: number;
  length_nm: number;
  max_length_nm: number;
  taper_nm: number;
  object_ids: string[];
};
export type WidthRun = { width_nm: number; length_nm: number; object_ids: string[] };
export type WidthPath = {
  layer: string;
  start: [number, number];
  end: [number, number];
  object_ids: string[];
  runs: WidthRun[];
  changes: number;
  bends: number;
  length_nm: number;
};
export type Review = {
  document_id: string;
  revision: number;
  net: string;
  segment_count: number;
  widths: (WidthRun & { count: number })[];
  paths: WidthPath[];
  diagnostics: Diagnostic[];
};
export type Trial = {
  document_id: string;
  revision: number;
  net: string;
  committed: boolean;
  valid: boolean;
  diagnostics: (Diagnostic & { actual_nm?: number; required_nm?: number })[];
  changed_ids: string[];
  skipped_ids: string[];
  before: Review;
  after: Review;
  unconnected_count: number;
  trial_fingerprint?: string;
};
export function widthText(n?: number) {
  if (n == null) return '—';
  const text = (n / MM).toFixed(6);
  return text.slice(0, -3) + text.slice(-3).replace(/0+$/, '');
}
export function parseMm(raw: string, signed = false) {
  const v = raw.trim().replace(',', '.');
  if (!/^-?(?:\d+(?:\.\d{0,6})?|\.\d{1,6})$/.test(v)) return undefined;
  const n = Math.round(Number(v) * MM);
  return Number.isSafeInteger(n) && (signed || n >= 0) ? n : undefined;
}
const coords = ['x1', 'y1', 'x2', 'y2'] as const;
const values = ['min_width_nm', 'max_length_nm', 'taper_nm'] as const;
const mmString = (value: number) => String(value / MM);
export function draftPolicy(v: WidthPolicy): PolicyDraft {
  return {
    ...v,
    presets_nm: v.presets_nm?.map(mmString).join(', '),
    regions: v.regions?.map((row) => ({
      ...row,
      priority: String(row.priority ?? 0),
      x1: mmString(row.x1),
      x2: mmString(row.x2),
      y1: mmString(row.y1),
      y2: mmString(row.y2),
      min_width_nm: mmString(row.min_width_nm),
      max_length_nm: mmString(row.max_length_nm),
      taper_nm: mmString(row.taper_nm),
    })),
  };
}
export function parsePresets(text: string) {
  if (!text.trim()) return [];
  const presets = text
    .trim()
    .split(/[,\s，、;；]+/)
    .map((x) => {
      const n = parseMm(x);
      if (!n || n > 2000 * MM)
        throw Error(
          t(
            '规格需大于零且不超过 2000 mm，最多六位小数',
            'Enter positive sizes up to 2000 mm with at most six decimals',
          ),
        );
      return n;
    });
  if (presets.length > 64 || new Set(presets).size !== presets.length)
    throw Error(t('最多 64 个线宽规格，请移除重复值', 'Use up to 64 unique widths'));
  return presets.sort((a, b) => a - b);
}
export function parsePolicy(v: PolicyDraft): WidthPolicy {
  const names = new Set<string>();
  const regions: WidthRegion<number>[] = [];
  if ((v.regions?.length || 0) > 128) throw Error(t('最多 128 个约束区域', 'Up to 128 regions'));
  for (const [i, row] of (v.regions ?? []).entries()) {
    const name = row.name.trim();
    if (!name || names.has(name))
      throw Error(
        '#' + (i + 1) + ' · ' + t('区域名称不能为空或重复', 'Region name required and must be unique'),
      );
    names.add(name);
    const priority = Number(row.priority || 0);
    if (!Number.isInteger(priority) || priority < 0 || priority > 1_000_000)
      throw Error(
        name + ' · ' + t('优先级为 0 至 1000000 的整数', 'Priority must be an integer from 0 to 1000000'),
      );
    const read = (k: (typeof coords)[number] | (typeof values)[number], signed = false) => {
      const value = parseMm(row[k], signed);
      if (value == null || Math.abs(value) > 2_000 * MM || (!signed && !value && k !== 'taper_nm'))
        throw Error(name + ' · ' + k + ' · ' + t('请检查数值范围与精度', 'Check value and precision'));
      return value;
    };
    const r: WidthRegion<number> = {
      ...row,
      name,
      net: row.net?.trim() || undefined,
      priority,
      x1: read('x1', true),
      x2: read('x2', true),
      y1: read('y1', true),
      y2: read('y2', true),
      min_width_nm: read('min_width_nm'),
      max_length_nm: read('max_length_nm'),
      taper_nm: read('taper_nm'),
    };
    if (r.x1 >= r.x2 || r.y1 >= r.y2)
      throw Error(name + ' · ' + t('需满足 X1 < X2 且 Y1 < Y2', 'Require X1 < X2 and Y1 < Y2'));
    if (r.taper_nm * 2 >= r.max_length_nm)
      throw Error(name + ' · ' + t('两端渐变总长需小于限长', 'Both tapers must fit within the length limit'));
    if (r.enabled !== false)
      for (const prior of regions) {
        if (
          prior.enabled === false ||
          r.priority !== prior.priority ||
          (r.net && prior.net && prior.net !== r.net) ||
          (r.layer && prior.layer && prior.layer !== r.layer)
        )
          continue;
        if (
          Math.min(prior.x2, r.x2) >= Math.max(prior.x1, r.x1) &&
          Math.min(prior.y2, r.y2) >= Math.max(prior.y1, r.y1)
        )
          throw Error(
            name +
              ' / ' +
              prior.name +
              ' · ' +
              t('重叠区域需设不同优先级', 'Overlapping regions need distinct priorities'),
          );
      }
    regions.push(r);
  }
  return {
    ...v,
    presets_nm: v.presets_nm === undefined ? undefined : parsePresets(v.presets_nm),
    regions: v.regions === undefined ? undefined : regions,
  };
}
