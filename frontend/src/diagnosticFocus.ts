import { MM, type Diagnostic, type Doc } from './model';

export type DiagnosticReport = {
  document_id: string;
  revision: number;
  diagnostics: Diagnostic[];
};
export type DiagnosticTarget = {
  ids: string[];
  layers: string[];
  bounds: [number, number, number, number];
  locations: [number, number][];
};
export type DiagnosticFocus = DiagnosticTarget & {
  document_id: string;
  revision: number;
  seq: number;
  restore?: { cx: number; cy: number; scale: number };
};

export function diagnosticTarget(doc: Doc, diagnostic: Diagnostic): DiagnosticTarget | null {
  const requested = new Set([
    ...(diagnostic.object_ids || []),
    diagnostic.object_id,
    diagnostic.related_id,
  ]);
  const objects = doc.data.objects.filter((o) => requested.has(o.id));
  const layers = new Set(diagnostic.layers || []);
  const points: [number, number][] = [];
  const add = (x: unknown, y: unknown) => {
    if (
      typeof x === 'number' &&
      typeof y === 'number' &&
      Number.isFinite(x) &&
      Number.isFinite(y) &&
      Math.abs(x) <= Number.MAX_SAFE_INTEGER &&
      Math.abs(y) <= Number.MAX_SAFE_INTEGER
    )
      points.push([x, y]);
  };
  for (const [x, y] of diagnostic.locations_nm || []) add(x, y);
  const locations = [...points];
  for (const o of objects) {
    if (o.layer) layers.add(o.layer);
    for (const layer of o.layers || []) layers.add(layer);
    if (o.bounds_nm) {
      add(o.bounds_nm[0], o.bounds_nm[1]);
      add(o.bounds_nm[2], o.bounds_nm[3]);
    } else if (o.pts?.length || o.contours?.length) {
      for (const [x, y] of o.pts || []) add(x, y);
      for (const contour of o.contours || []) for (const [x, y] of contour) add(x, y);
    } else {
      const angle = ((o.rotation || 0) * Math.PI) / 180;
      const w = o.w || o.diameter || o.width || 0.8 * MM;
      const h = o.h || o.diameter || o.width || 0.8 * MM;
      const dx = (Math.abs(w * Math.cos(angle)) + Math.abs(h * Math.sin(angle))) / 2;
      const dy = (Math.abs(w * Math.sin(angle)) + Math.abs(h * Math.cos(angle))) / 2;
      add(o.x - dx, o.y - dy);
      add(o.x + dx, o.y + dy);
      if (o.x2 !== undefined && o.y2 !== undefined) {
        add(o.x2 - dx, o.y2 - dy);
        add(o.x2 + dx, o.y2 + dy);
      }
      add(o.mid_x, o.mid_y);
    }
  }
  if (!points.length) return null;
  const bounds: DiagnosticTarget['bounds'] = [Infinity, Infinity, -Infinity, -Infinity];
  for (const [x, y] of points) {
    bounds[0] = Math.min(bounds[0], x);
    bounds[1] = Math.min(bounds[1], y);
    bounds[2] = Math.max(bounds[2], x);
    bounds[3] = Math.max(bounds[3], y);
  }
  return { ids: objects.map((o) => o.id), layers: [...layers], bounds, locations };
}
