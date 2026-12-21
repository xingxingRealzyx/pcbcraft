import type { Doc, Obj } from './model';

export type CopperRow = {
  name: string;
  color?: string;
  visible?: boolean;
  role?: 'signal' | 'ground' | 'power' | 'mixed';
  z_nm?: number;
  copper_nm?: number;
  er?: number;
};
type Data = Pick<Doc['data'], 'layers' | 'board_thickness_nm'>;
export const maxCopper = 64;
export const defaultThickness = (n: number) => Math.max(1_600_000, n * 75_000);
export const layerTitle = (l: string | CopperRow) => (typeof l === 'string' ? l : l.name);
export function copperKey(s: string) {
  if (['Top', 'Top Layer', 'top_copper'].includes(s)) return 'F.Cu';
  if (['Bottom', 'Bottom Layer', 'bottom_copper'].includes(s)) return 'B.Cu';
  return s;
}
export function stackNames(count: number) {
  return Array.from({ length: count }, (_, i) =>
    !i ? 'F.Cu' : i === count - 1 ? 'B.Cu' : 'In' + i + '.Cu',
  );
}
const order = stackNames(maxCopper);
const rank = new Map(order.map((name, i) => [name, i]));
const copperCache = new WeakMap<Data, string[]>();
export const isCopper = (s: string) => order.includes(copperKey(s));
export function displayCopper(data: Data) {
  const names = data.layers?.map(layerTitle).filter(isCopper) ?? [];
  return names.length
    ? names.sort((a, b) => order.indexOf(copperKey(a)) - order.indexOf(copperKey(b)))
    : ['Top Layer', 'Bottom Layer'];
}
// Workspace snapshots are immutable. Avoid re-sorting 64 layers for every
// barrel on every pointer move.
export function copperNames(data: Data) {
  let names = copperCache.get(data);
  if (!names) {
    names = displayCopper(data).map(copperKey);
    copperCache.set(data, names);
  }
  return names;
}
export function positionsNm(data: Data, names: string[]) {
  const thickness = data.board_thickness_nm ?? defaultThickness(names.length);
  return names.map((n, i) => {
    const row = data.layers?.find((l) => copperKey(layerTitle(l)) === copperKey(n));
    return (
      (typeof row === 'object' ? row.z_nm : undefined) ??
      Math.round((thickness * i) / Math.max(1, names.length - 1))
    );
  });
}
export function copperSpan(o: Obj, names: string[]): [number, number] | undefined {
  const idx = (s: string) =>
    names === order
      ? (rank.get(copperKey(s)) ?? -1)
      : names.findIndex((n) => copperKey(n) === copperKey(s));
  const all: [number, number] = [0, names.length - 1];
  if (typeof o.end_layer === 'string') {
    const a = idx(o.layer || 'F.Cu'),
      b = idx(o.end_layer);
    return a < 0 || b < 0 ? undefined : [Math.min(a, b), Math.max(a, b)];
  }
  if (o.layers?.length) {
    if (o.layers.some((l) => l === '*.Cu' || l === 'F&B.Cu')) return all;
    const ids = o.layers.map(idx).filter((i) => i >= 0);
    return ids.length ? [Math.min(...ids), Math.max(...ids)] : undefined;
  }
  if (o.type === 'via' || (o.type === 'pad' && (o.plated ?? (o.drill ?? 0) > 0))) return all;
  const i = idx(o.layer || 'F.Cu');
  return i < 0 ? undefined : [i, i];
}
export function touchesCopper(o: Obj, layer: string) {
  const target = copperKey(layer);
  if (o.type === 'keepout' && !o.layer && !o.layers?.length) return isCopper(target);
  if (o.type !== 'via' && !o.end_layer && o.layers?.length)
    return o.layers.some(
      (l) =>
        l === '*.Cu' ||
        (l === 'F&B.Cu' && ['F.Cu', 'B.Cu'].includes(target)) ||
        copperKey(l) === target,
    );
  if (o.type === 'via' || o.end_layer || (o.type === 'pad' && (o.plated ?? (o.drill ?? 0) > 0))) {
    const span = copperSpan(o, order),
      n = order.indexOf(target);
    return !!span && n >= span[0] && n <= span[1];
  }
  return copperKey(o.layer || 'F.Cu') === target;
}

// Use a stable, high-contrast sequence even when the stack is resized.
export function layerColor(name: string) {
  const n = order.indexOf(copperKey(name));
  if (n === 0) return '#c27a60';
  if (n === maxCopper - 1) return '#739cd3';
  if (n < 0) return '#819695';
  const hue = (n * 137.508) % 360;
  return (
    '#' +
    [0, 4, 2]
      .map((k) => {
        const x = (k + hue / 60) % 6;
        return Math.round(255 * (0.63 - 0.25 * Math.max(-1, Math.min(x - 1, 4 - x, 1))))
          .toString(16)
          .padStart(2, '0');
      })
      .join('')
  );
}
