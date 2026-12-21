import type { Obj, Point } from './model';

// Use the same polyline representation as the routing engine. Snap to an
// integer-nanometre point on its centreline, not to its bounding box.
export function closestTrackPoint(track: Obj, point: Point): { point: Point; distance: number } | null {
  if (track.type !== 'track') return null;
  const pts = track.pts && track.pts.length >= 2
    ? track.pts.map(([x, y]) => ({ x, y }))
    : track.x2 !== undefined && track.y2 !== undefined
      ? [{ x: track.x, y: track.y }, { x: track.x2, y: track.y2 }]
      : [];
  let best: { point: Point; distance: number } | null = null;
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1], b = pts[i];
    const dx = b.x - a.x, dy = b.y - a.y;
    const length = dx * dx + dy * dy;
    if (!length) continue;
    const t = Math.max(0, Math.min(1, ((point.x - a.x) * dx + (point.y - a.y) * dy) / length));
    const x = a.x + t * dx, y = a.y + t * dy;
    const distance = Math.hypot(point.x - x, point.y - y);
    if (!best || distance < best.distance) best = { point: { x: Math.round(x), y: Math.round(y) }, distance };
  }
  return best;
}

export function atTrackPoint(track: Obj, point: Point): boolean {
  const closest = closestTrackPoint(track, point);
  return closest !== null && closest.distance <= 1;
}
