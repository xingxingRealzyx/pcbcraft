import type { Doc } from './model';
import { t } from './i18n';

type Case = {
  signal_net: string;
  from_pad: string;
  to_pad: string;
  negative_net: string;
  negative_from_pad: string;
  negative_to_pad: string;
  net: string;
  source: string;
  loads: { pad: string; current_a: number }[];
  heat_sources: { reference: string; watts: number; heat_capacity_j_k?: number }[];
  backend: string;
};
export const fields = {
  er: [() => t('相对介电常数', 'Relative permittivity'), 4.3],
  copper_um: [() => t('铜厚 μm', 'Copper μm'), 35],
  dielectric_mm: [() => t('介质厚度 mm', 'Dielectric mm'), 1.5],
  rise_ns: [() => t('上升时间 ns', 'Rise time ns'), 0.8],
  step_v: [() => t('阶跃电压 V', 'Step voltage V'), 3.3],
  source_ohm: [() => t('单线源阻抗 Ω', 'Source per line Ω'), 45],
  load_ohm: [() => t('单线负载 Ω', 'Load per line Ω'), 45],
  load_pf: [() => t('负载电容 pF', 'Load capacitance pF'), 3],
  max_overshoot_pct: [() => t('过冲上限 %', 'Max overshoot %'), 10],
  max_skew_ps: [() => t('偏斜上限 ps', 'Max skew ps'), 20],
  via_plating_um: [() => t('孔铜厚度 μm', 'Via plating μm'), 20],
  max_drop_mv: [() => t('压降上限 mV', 'Max drop mV'), 20],
  ambient_c: [() => t('环境温度 °C', 'Ambient °C'), 25],
  convection_w_m2k: [() => t('对流系数 W/(m²·K)', 'Convection W/(m²·K)'), 10],
  max_temp_c: [() => t('板温上限 °C', 'Board limit °C'), 70],
  signal_current_ma: [() => t('信号电流 mA', 'Signal current mA'), 10],
  probe_mm: [() => t('探头高度 mm', 'Probe height mm'), 2],
  probe_samples: [() => t('采样边长', 'Grid side'), 129],
  max_field_ut: [() => t('磁场上限 μT', 'Field limit μT'), 1],
} as const;
export type Key = keyof typeof fields;
export type Config = Case & Record<Key, number>;

// The simulation panel and task templates use the same board endpoints and
// supported preset inputs. Historical simulation evidence is never replayed.
export function simulationInputs(doc: Doc) {
  const pads = new Map<string, string[]>(),
    refs: string[] = [];
  for (const o of doc.data.objects) {
    if (o.type === 'footprint' && o.name) refs.push(o.name);
    if (o.type === 'pad' && o.net && o.name) pads.set(o.net, [...(pads.get(o.net) ?? []), o.name]);
  }
  const nets = [...pads.keys()].filter((n) => (pads.get(n)?.length ?? 0) > 1).sort();

  function preset() {
    const diff = doc.data.rules?.differential_pairs?.[0];
    const sig =
        diff?.positive ??
        nets.find((n) => !/^([+]|VCC|VDD|GND|VBUS|VIN|VSS)/i.test(n)) ??
        nets[0] ??
        '',
      neg = diff?.negative ?? '';
    const supply = nets.find((k) => k.startsWith('+')) ?? nets[0] ?? '';
    const defaults = Object.fromEntries(Object.entries(fields).map(([k, v]) => [k, v[1]]));
    const cases = (doc.data.parameters as { simulation?: Config } | undefined)?.simulation;
    const initial = {
      ...defaults,
      signal_net: sig,
      from_pad: pads.get(sig)?.[0] ?? '',
      to_pad: pads.get(sig)?.[1] ?? '',
      negative_net: neg,
      negative_from_pad: pads.get(neg)?.[0] ?? '',
      negative_to_pad: pads.get(neg)?.[1] ?? '',
      net: supply,
      source: pads.get(supply)?.[0] ?? '',
      loads: [{ pad: pads.get(supply)?.[1] ?? '', current_a: 0.1 }],
      heat_sources: refs.length && !cases ? [{ reference: refs[0], watts: 0.25 }] : [],
      backend: 'auto',
    } as Config;
    if (!cases || typeof cases !== 'object') return initial;
    // Only restore inputs supported by this panel. A document must not be
    // able to supply session arguments or hidden solver options.
    for (const key of Object.keys(fields) as Key[])
      if (Number.isFinite(cases[key])) initial[key] = cases[key];
    for (const key of [
      'signal_net',
      'from_pad',
      'to_pad',
      'negative_net',
      'negative_from_pad',
      'negative_to_pad',
      'net',
      'source',
    ] as const)
      if (typeof cases[key] === 'string') initial[key] = cases[key];
    if (['auto', 'cpu', 'metal'].includes(cases.backend)) initial.backend = cases.backend;
    if (
      Array.isArray(cases.loads) &&
      cases.loads.every((v) => typeof v?.pad === 'string' && Number.isFinite(v.current_a))
    )
      initial.loads = cases.loads.map(({ pad, current_a }) => ({ pad, current_a }));
    if (
      Array.isArray(cases.heat_sources) &&
      cases.heat_sources.every((v) => typeof v?.reference === 'string' && Number.isFinite(v.watts))
    )
      initial.heat_sources = cases.heat_sources.map(({ reference, watts, heat_capacity_j_k }) => ({
        ...(Number.isFinite(heat_capacity_j_k) ? { heat_capacity_j_k } : {}),
        reference,
        watts,
      }));
    return initial;
  }
  return { pads, refs, nets, defaults: preset() };
}
