import {
  pairRegions,
  type PairMeasurement,
  type PairRegion,
  type PairSpan,
  type ReturnTransition,
} from './boardRules';
import { t } from './i18n';
import { MM } from './model';

export type PairNet = PairMeasurement['nets'][number];
export type PairView = 'regions' | 'returns';

export function regionLabel(region: PairRegion) {
  return {
    trunk: t('主干', 'Trunk'),
    breakout: t('扇出', 'Breakout'),
    pad: t('焊盘内', 'Inside pads'),
    branch: t('支路', 'Branch'),
  }[region];
}

export function gapLabel(kind: NonNullable<PairSpan['gap_kind']>) {
  return {
    via_clearance: t('过孔避空', 'Via clearance'),
    plane_gap: t('平面缺口', 'Plane gap'),
    mixed: t('混合缺口', 'Mixed gap'),
    unknown: t('未判定缺口', 'Unknown gap'),
  }[kind];
}

export function bridgeStatus(status: ReturnTransition['status']) {
  return {
    bridged: t('已跨接', 'Bridged'),
    shared_plane: t('共用参考平面', 'Shared plane'),
    unbridged: t('未跨接', 'Unbridged'),
    unknown: t('未判定', 'Unknown'),
  }[status];
}

export function bridgeLabel(v: ReturnTransition) {
  if (!v.bridge_id) return;
  const kind =
    v.bridge_type === 'pad'
      ? t('金属化通孔', 'Plated hole')
      : v.bridge_type === 'via'
        ? t('参考过孔', 'Reference via')
        : t('参考孔', 'Reference hole');
  return kind + ' · ' + (v.bridge_name || v.bridge_id);
}

export type PairColumn = {
  title: string;
  value: (net: PairNet) => number | undefined;
  count?: boolean;
  maximum?: boolean;
};

export function pairColumns(view: PairView): PairColumn[] {
  return view === 'regions'
    ? [
        {
          title: t('焊盘外小计', 'Outside pads'),
          value: (n) =>
            n.uncoupled_nm != null && n.uncoupled_by_region_nm
              ? n.uncoupled_nm - n.uncoupled_by_region_nm.pad
              : undefined,
        },
        ...pairRegions.map((region) => ({
          title: regionLabel(region),
          value: (n: PairNet) => n.uncoupled_by_region_nm?.[region],
        })),
      ]
    : [
        { title: gapLabel('via_clearance'), value: (n) => n.return_topology?.via_clearance_nm },
        { title: gapLabel('plane_gap'), value: (n) => n.return_topology?.plane_gap_nm },
        { title: gapLabel('unknown'), value: (n) => n.return_topology?.unknown_gap_nm },
        {
          title: t('最大中心距', 'Max center distance'),
          maximum: true,
          value: (n) =>
            n.return_topology?.transitions.some((v) => v.status === 'bridged')
              ? n.return_topology.max_bridge_distance_nm
              : undefined,
        },
        {
          title: t('换层点', 'Transitions'),
          value: (n) => n.return_topology?.transition_count,
          count: true,
        },
        {
          title: t('未跨接', 'Unbridged'),
          value: (n) => n.return_topology?.unbridged_count,
          count: true,
        },
        {
          title: t('未判定换层', 'Unknown transitions'),
          value: (n) => n.return_topology?.unknown_count,
          count: true,
        },
      ];
}

export function pairTotal(pairs: PairMeasurement[], column: PairColumn) {
  // A rule may omit either coupling or a reference net. Do not display zero
  // if this field was never inspected, or a total for an incomplete pair.
  if (pairs.some((pair) => !pair.complete)) return;
  const values = pairs.flatMap((p) => p.nets.map(column.value)).filter((v) => v != null);
  if (!values.length) return;
  return values.reduce((total, n) => (column.maximum ? Math.max(total, n) : total + n), 0);
}

export function pairValue(n?: number | null, count = false, other?: number) {
  if (n == null) return '—';
  if (count) return String(n);
  const precise =
    (n !== 0 && Math.abs(n) < 500) || (other != null && n !== other && Math.abs(n - other) < 1000);
  return (n / MM).toFixed(precise ? 6 : 3);
}
