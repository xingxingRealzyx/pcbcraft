import { copperNames, copperSpan, defaultThickness, positionsNm } from '../stackup';
import { t } from '../i18n';
// The drawing uses nanometres with Y up. All studio coordinates, including
// STEP meshes, use millimetres relative to the centre of the machined board.
import polygonClipping, { type Pair, type Ring } from 'polygon-clipping';
import { MM, type Doc, type Obj } from '../model';

export const radians = (degrees = 0) => (degrees * Math.PI) / 180;
export const bottom = (layer = '') => /^(?:Bottom(?: |$)|B\.|bottom_copper$)/.test(layer);
export const isCopper = (layer = '') =>
  /^(?:[FB]\.Cu|(?:Top|Bottom)(?: Layer)?|(?:top|bottom)_copper)$/.test(layer);

export function rings(raw: unknown): Ring[] {
  if (!Array.isArray(raw)) return [];
  return raw.filter(
    (ring) =>
      Array.isArray(ring) &&
      ring.length >= 2 &&
      ring.every(
        (point) => Array.isArray(point) && point.length === 2 && point.every(Number.isFinite),
      ),
  );
}

function slot(x: number, y: number, width: number, height: number, rotation = 0): Ring {
  const angle = radians(rotation + (height > width ? 90 : 0));
  const r = Math.min(width, height) / 2;
  const offset = Math.abs(width - height) / 2;
  const steps = Math.max(12, Math.min(48, Math.ceil(8 * Math.sqrt(r / MM))));
  const points: Ring = [];
  for (const dir of [1, -1]) {
    for (let i = 0; i <= steps; i++) {
      const a = Math.PI * (i / steps - 0.5);
      const u = dir * (offset + r * Math.cos(a));
      const v = dir * r * Math.sin(a);
      points.push([
        x + Math.round(u * Math.cos(angle) - v * Math.sin(angle)),
        y + Math.round(u * Math.sin(angle) + v * Math.cos(angle)),
      ]);
    }
  }
  return points;
}

function drills(doc: Doc, names: string[]) {
  const last = names.length - 1;
  const holes: { ring: Ring; start: number; end: number }[] = [];
  function add(ring: Ring, span?: [number, number]) {
    const [start, end] = span ?? [0, last];
    if (start < 0 || end < start || (start === end && last !== 0))
      throw Error(t('钻孔层对无效', 'Invalid drill span'));
    holes.push({ ring, start, end });
  }
  if (doc.data.imported_kicad) {
    // Imported pad copper may be offset from its drill. The projection carries
    // the actual rotated slot contour, and also includes non-plated holes.
    for (const d of doc.data.drawing ?? []) {
      if (d.layer !== 'Drills') continue;
      const scopes = d.drill_layers?.map((l) => names.indexOf(l));
      const span: [number, number] | undefined = scopes?.length
        ? [Math.min(...scopes), Math.max(...scopes)]
        : undefined;
      if (d.type === 'circle' && d.r && d.x !== undefined && d.y !== undefined)
        add(slot(d.x, d.y, d.r * 2, d.r * 2), span);
      else if (d.pts && d.pts.length >= 3) add(d.pts as Ring, span);
    }
  } else {
    for (const o of doc.data.objects) {
      if (o.type !== 'pad' && o.type !== 'via') continue;
      const dx = Number(o.drill_x ?? o.drill ?? (o.type === 'via' ? 300000 : 0));
      const dy = Number(o.drill_y ?? o.drill ?? (o.type === 'via' ? 300000 : 0));
      if (dx > 0 && dy > 0) {
        const span = o.type === 'via' ? copperSpan(o, names) : undefined;
        if (o.type === 'via' && !span) throw Error(t('过孔层对无效', 'Invalid via span'));
        add(slot(o.x, o.y, dx, dy, o.rotation), span);
      }
    }
  }
  return holes;
}

export function outlinePoints(o: Obj): Ring {
  const contour = rings([o.points])[0];
  if (contour) return [...contour, contour[0]];
  if (o.x2 !== undefined && o.y2 !== undefined)
    return [
      [o.x, o.y],
      [o.x2, o.y2],
    ];
  if (!o.w || !o.h) throw Error(t('板框缺少宽度或高度', 'Missing outline width or height'));
  const rot = radians(o.rotation);
  return [
    [-1, -1],
    [1, -1],
    [1, 1],
    [-1, 1],
    [-1, -1],
  ].map(([dx, dy]) => {
    const x = (dx * o.w!) / 2,
      y = (dy * o.h!) / 2;
    return [
      o.x + Math.round(x * Math.cos(rot) - y * Math.sin(rot)),
      o.y + Math.round(x * Math.sin(rot) + y * Math.cos(rot)),
    ];
  });
}

function closed(paths: Ring[]) {
  const edges = new Map<string, Ring[]>();
  const ends = (p: Ring): Pair[] => [p[0], p[p.length - 1]];
  for (const path of paths) {
    for (const vertex of ends(path)) {
      const k = vertex.join(',');
      const list = edges.get(k) ?? [];
      list.push(path);
      edges.set(k, list);
    }
  }
  if (!edges.size)
    throw Error(
      t('请先绘制闭合板框，再打开三维视图。', 'Draw a closed outline to enable the 3D view.'),
    );
  for (const list of edges.values())
    if (list.length !== 2)
      throw Error(
        t(
          '板框有断点或分叉，请检查板框和内部开槽。',
          'Broken or branched outline. Check the outline and internal slots.',
        ),
      );
  const pending = new Set(paths);
  const result: Ring[] = [];
  for (const path of pending) {
    pending.delete(path);
    const loop = [...path];
    const key = loop[0].join(',');
    let last = loop[loop.length - 1].join(',');
    while (last !== key) {
      const p = edges.get(last)?.find((candidate) => pending.has(candidate));
      if (!p) throw Error(t('板框无法闭合', 'Cannot close the outline'));
      pending.delete(p);
      const next = p[0].join(',') === last ? p : [...p].reverse();
      for (let i = 1; i < next.length; i++) loop.push(next[i]);
      last = loop[loop.length - 1].join(',');
    }
    if (loop.length < 4) throw Error(t('板框面积为零', 'Outline has zero area'));
    result.push(loop);
  }
  return result;
}

export function boardProfile(doc: Doc) {
  const items = doc.data.objects;
  const edges = doc.data.imported_kicad
    ? rings(doc.data.edge_paths_nm)
    : items.filter((o) => o.type === 'outline').map(outlinePoints);
  const loops = closed(edges);
  // Even-odd nesting models both internal cutouts and separate panel outlines.
  // Boolean difference also handles castellated holes crossing the edge.
  const outer = polygonClipping.xor([loops[0]], ...loops.slice(1).map((loop) => [loop]));
  const names = copperNames(doc.data);
  const holes = drills(doc, names);
  const last = names.length - 1;
  const partial = holes.filter((h) => h.start !== 0 || h.end !== last);
  const cut = (base: typeof outer, cuts: typeof holes) =>
    cuts.length
      ? polygonClipping.difference(
          base,
          cuts.map((h) => [h.ring]),
        )
      : base;
  // The body has only through cuts. Each outer face and each selectable
  // inner plane gets its own apertures, including the end lands.
  const panels = cut(
    outer,
    holes.filter((h) => h.start === 0 && h.end === last),
  );
  const plane = (i: number) =>
    cut(
      panels,
      partial.filter((h) => h.start <= i && h.end >= i),
    );
  const faces = [plane(0), plane(last)];
  if (!panels.length)
    throw Error(t('扣除开孔后没有可用板面', 'No board surface remains after drilling'));
  let left = Infinity,
    right = -Infinity,
    top = -Infinity,
    low = Infinity;
  for (const [ring] of panels) {
    for (const [x, y] of ring) {
      left = Math.min(left, x);
      right = Math.max(right, x);
      top = Math.max(top, y);
      low = Math.min(low, y);
    }
  }
  const width = (right - left) / MM,
    height = (top - low) / MM;
  const raw = Number(doc.data.board_thickness_nm ?? doc.data.thickness_nm);
  const known = Number.isFinite(raw) && raw > 0;
  const thicknessNm = known ? raw : defaultThickness(names.length);
  const thickness = thicknessNm / MM;
  const depths = positionsNm({ ...doc.data, board_thickness_nm: thicknessNm }, names).map(
    (z) => z / MM,
  );
  const cx = (left + right) / 2,
    cy = (top + low) / 2;
  const local = (x: number, y: number): Pair => [(x - cx) / MM, (y - cy) / MM];
  const warnings: string[] = [];
  if (!known)
    warnings.push(
      t(
        `未提供板厚，预览按 ${thickness.toFixed(2)} mm 计算`,
        `Thickness missing. Preview assumes ${thickness.toFixed(2)} mm.`,
      ),
    );
  if (
    Number(doc.data.unfilled_zone_count) ||
    items.some(
      (o) =>
        o.type === 'zone' && (!Array.isArray(o.filled_polygons) || o.filled_polygons.length === 0),
    )
  )
    warnings.push(t('未填充的覆铜区域未显示', 'Unfilled copper zones are hidden'));
  return {
    panels,
    names,
    depths,
    partial,
    faces,
    plane,
    holes: holes.length,
    local,
    width,
    height,
    left,
    top,
    thickness,
    warnings,
  };
}
export type Profile = ReturnType<typeof boardProfile>;
