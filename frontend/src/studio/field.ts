import * as T from 'three';
import { MM } from '../model';
import { groundGrids, type GroundData, type GroundGrid } from '../groundGrids';
import { copperKey, maxCopper } from '../stackup';
import type { Profile } from './profile';

export type Field = 'thermal' | 'emc' | 'ground';
type Grid = GroundData & {
  rows: number;
  cols: number;
  bounds_mm?: number[];
  pitch_mm?: number[];
  probe_mm?: number;
  temperatures_c?: number[];
  active_mask?: boolean[];
  field_ut?: number[];
  message?: string;
  transient?: { times_s: number[]; temperatures_c: number[][] };
};
export type Screening = Partial<Record<Field, Grid>> & { sweep?: { combined?: Grid } };

// Same low-to-high scale as SimulationPanel. Values outside the active domain
// are transparent, so holes and disconnected return copper remain distinguishable.
const ramp = ['#0d213e', '#1d588b', '#22aca7', '#efd060', '#f26e30', '#a31e39'];
const colors = ramp.map((v) => new T.Color(v).convertLinearToSRGB());

// A selected slice is projected onto the two visible exterior faces. Keep its
// layer name and actual depth in the legend and export to avoid presenting
// inner voltages as readings on the outer copper.
function returnSlices(grid: Grid, requested: string | undefined, profile: Profile) {
  const available = groundGrids(grid);
  if (!Array.isArray(available) || !available.length || available.length > maxCopper)
    throw Error('报告中没有有效的回流铜层');
  const seen = new Set<string>();
  for (const g of available) {
    if (
      !g ||
      !profile.names.includes(g.layer) ||
      seen.has(g.layer) ||
      !Array.isArray(g.mask) ||
      !g.mask.some(Boolean) ||
      (g.z_nm !== undefined &&
        g.z_nm !== Math.round(profile.depths[profile.names.indexOf(g.layer)] * MM))
    )
      throw Error('回流网格的层名、深度或掩码无效');
    seen.add(g.layer);
  }
  if (requested) {
    const chosen = available.find((g) => g.layer === copperKey(requested));
    if (!chosen) throw Error(requested + ' 缺少与回流源连通的电位网格');
    return [chosen];
  }
  const front = available.find((g) => g.layer === 'F.Cu');
  const back = available.find((g) => g.layer === 'B.Cu');
  if (front && back) return [front, back];
  // An internal return plane can be the only sheet with broad coverage.
  const active = (g: GroundGrid) => g.mask.reduce((n, on) => n + Number(on), 0);
  return [available.reduce((a, b) => (active(a) >= active(b) ? a : b))];
}

export function projectField(
  group: T.Group,
  profile: Profile,
  report: Screening,
  field: Field,
  opacity: number,
  transient = false,
  layer?: string,
) {
  const grid = field === 'emc' ? (report.emc ?? report.sweep?.combined) : report[field];
  if (!grid || !Number.isSafeInteger(grid.cols) || !Number.isSafeInteger(grid.rows))
    throw Error(grid?.message || '报告中缺少 ' + field + ' 网格');
  const { rows, cols } = grid;
  const vertices = field === 'emc';
  const count = rows * cols;
  if (cols < (vertices ? 2 : 1) || rows < (vertices ? 2 : 1) || count > 1_048_576)
    throw Error('无效场网格尺寸');
  const { width, height } = profile;
  const left = profile.left / MM;
  const top = profile.top / MM;
  const bounds = [left, top - height, left + width, top];
  if (field === 'ground') {
    const pitch = grid.pitch_mm;
    if (
      !pitch ||
      pitch.length !== 2 ||
      !pitch.every(Number.isFinite) ||
      Math.abs(pitch[0] * cols - width) > 0.001 ||
      Math.abs(pitch[1] * rows - height) > 0.001
    )
      throw Error('地回路采样步长与当前板框不匹配');
  }
  if (field !== 'ground' || grid.bounds_mm) {
    const b = grid.bounds_mm;
    if (
      !b ||
      b.length !== 4 ||
      !b.every((n, i) => Number.isFinite(n) && Math.abs(n - bounds[i]) < 0.001)
    )
      throw Error('仿真区域与当前板框不匹配');
  }
  if (vertices && !Number.isFinite(grid.probe_mm)) throw Error('近场采样高度缺失');

  const slices = field === 'ground' ? returnSlices(grid, layer, profile) : undefined;
  const faces = slices
    ? slices.map((s) => [s.mv, s.mask] as const)
    : [
        vertices
          ? ([grid.field_ut, undefined] as const)
          : ([grid.temperatures_c, grid.active_mask] as const),
      ];
  const series = transient ? grid.transient : undefined;
  if (
    transient &&
    (!series ||
      !Array.isArray(series.times_s) ||
      series.times_s.length < 2 ||
      !Array.isArray(series.temperatures_c) ||
      series.times_s.length !== series.temperatures_c.length ||
      !series.times_s.every(
        (t, i, times) => Number.isFinite(t) && t >= 0 && (!i || t > times[i - 1]),
      ) ||
      !series.temperatures_c.every(
        (frame) => Array.isArray(frame) && frame.length === count && frame.every(Number.isFinite),
      ))
  ) {
    throw Error('报告缺少有效的热瞬态采样，请设置 duration_s 和 frames 重新求解');
  }
  let min = Infinity,
    max = -Infinity;
  const samples = faces.map(([values, mask]) => {
    if (
      !Array.isArray(values) ||
      values.length !== count ||
      !values.every(Number.isFinite) ||
      (!vertices &&
        (!Array.isArray(mask) || mask.length !== count || mask.some((x) => typeof x !== 'boolean')))
    )
      throw Error('场数据或有效区域掩码不完整');
    const active = mask ? mask.filter(Boolean).length : count;
    for (const frame of series?.temperatures_c ?? [values]) {
      frame.forEach((value, index) => {
        if (mask?.[index] === false) return;
        min = Math.min(min, value);
        max = Math.max(max, value);
      });
    }
    return { values, mask, active };
  });
  if (!Number.isFinite(min) || !Number.isFinite(max)) throw Error('没有有效场数据');

  const maps = samples.map(({ values, mask }) => {
    const rgba = new Uint8ClampedArray(4 * count);
    const color = new T.Color();
    function update(a: number[], b: number[] = a, ratio = 0) {
      let peak = -Infinity;
      a.forEach((v, index) => {
        if (mask?.[index] === false) return;
        const value = v + ratio * (b[index] - v);
        peak = Math.max(peak, value);
        const t = (max === min ? 0.5 : (value - min) / (max - min)) * (ramp.length - 1);
        const i = Math.min(ramp.length - 2, Math.floor(t));
        color
          .copy(colors[i])
          .lerp(colors[i + 1], t - i)
          .multiplyScalar(255);
        rgba.set([color.r, color.g, color.b, 255], index * 4);
      });
      map.needsUpdate = true;
      return peak;
    }
    const map = new T.DataTexture(new Uint8Array(rgba.buffer), cols, rows);
    map.colorSpace = T.SRGBColorSpace;
    map.flipY = true;
    // Thermal and ground results are cell averages. The near-field solver
    // samples vertices, including both boundary points (half-texel offset).
    if (vertices) {
      map.offset.set(0.5 / cols, 0.5 / rows);
      map.repeat.set((cols - 1) / cols, (rows - 1) / rows);
      map.minFilter = map.magFilter = T.LinearFilter;
    }
    update(series?.temperatures_c[0] ?? values);
    return { map, update };
  });
  const surfaces = ['F.Cu', profile.names.length === 1 ? 'Back finish' : 'B.Cu'];
  for (const [index, name] of surfaces.entries()) {
    const face = group.getObjectByName(name);
    if (!(face instanceof T.Mesh)) throw Error('PCB 表面缺失');
    const material = new T.MeshBasicMaterial({
      map: (maps[index] ?? maps[0]).map,
      transparent: true,
      opacity,
      toneMapped: false,
      depthWrite: false,
      polygonOffset: true,
      polygonOffsetFactor: -1,
      polygonOffsetUnits: -1,
    });
    const overlay = new T.Mesh(face.geometry, material);
    overlay.name = field + ' projection';
    face.add(overlay);
  }
  // Solver snapshots need not be uniformly spaced. Interpolate physical
  // temperatures first, then map to a single fixed colour scale for the clip.
  function advance(fraction: number) {
    if (!series) return;
    const { times_s: times, temperatures_c: frames } = series;
    const end = times[times.length - 1];
    const time = times[0] + (end - times[0]) * fraction;
    let i = 1;
    while (i < times.length - 1 && times[i] < time) i++;
    const ratio = (time - times[i - 1]) / (times[i] - times[i - 1]);
    const peak = maps[0].update(frames[i - 1], frames[i], ratio);
    return { time, peak };
  }
  const projection = {
    transient: series ? { times_s: series.times_s, interpolation: 'linear' } : undefined,
    field,
    layer: slices?.length === 1 ? slices[0].layer : undefined,
    z_nm: slices?.length === 1 ? slices[0].z_nm : undefined,
    projected_layers: slices?.map((s) => s.layer),
    unit: { thermal: '°C', emc: 'µT', ground: 'mV' }[field],
    rows,
    cols,
    min,
    max,
    opacity,
    probe_mm: grid.probe_mm,
    bounds_mm: bounds,
    active_samples: samples.map((s) => s.active),
    screening_only: true,
  };
  return { projection, advance };
}

export function legend(
  ctx: CanvasRenderingContext2D,
  y: number,
  data: ReturnType<typeof projectField>['projection'],
  sample?: { time: number; peak: number },
) {
  const { width, height } = ctx.canvas;
  const h = height - y;
  const { field, min, max, unit, rows, cols } = data;
  const label = {
    thermal: 'Board temperature',
    ground: data.layer ? 'Ground drop · ' + data.layer : 'Ground drop',
    emc: 'Magnetic field at ' + data.probe_mm + ' mm',
  }[field];
  ctx.fillStyle = '#0d1923';
  ctx.fillRect(0, y, width, h);
  ctx.textBaseline = 'middle';
  ctx.textAlign = 'left';
  ctx.fillStyle = '#f9fafb';
  ctx.font = '600 ' + Math.floor(h * 0.29) + 'px sans-serif';
  ctx.fillText(label, width * 0.035, y + 0.34 * h, width * 0.39);
  ctx.font = Math.floor(h * 0.24) + 'px sans-serif';
  ctx.fillStyle = '#b6c7d7';
  const info = sample
    ? Number(sample.time.toFixed(2)) + ' s  /  Peak ' + sample.peak.toFixed(2) + ' °C'
    : cols + ' × ' + rows + (data.z_nm !== undefined
      ? '  /  Depth ' + Number((data.z_nm / MM).toFixed(4)) + ' mm'
      : '  /  Screening');
  ctx.fillText(info, width * 0.035, y + 0.72 * h, width * 0.39);
  const start = width * 0.46,
    end = width * 0.965;
  const scale = ctx.createLinearGradient(start, 0, end, 0);
  ramp.forEach((v, i) => scale.addColorStop(i / (ramp.length - 1), v));
  ctx.fillStyle = scale;
  ctx.fillRect(start, y + h * 0.23, end - start, h * 0.22);
  ctx.fillStyle = '#f9fafb';
  const fmt = (n: number) => Number(n.toPrecision(5)) + ' ' + unit;
  ctx.fillText(fmt(min), start, y + h * 0.72, width * 0.24);
  ctx.textAlign = 'right';
  ctx.fillText(fmt(max), end, y + h * 0.72, width * 0.24);
}
