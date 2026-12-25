import type { Obj } from './model';

type Vertices = Obj['polygon_nm'];

// Copper vertices are relative to the routing anchor. A bottom-side pad
// already carries its reflected contour. Its w/h only describe an envelope.
export function boardPadPolygon(pad: Obj): [number, number][] {
  const angle = ((pad.rotation ?? 0) * Math.PI) / 180;
  const c = Math.cos(angle), s = Math.sin(angle);
  return (pad.polygon_nm ?? []).map(([x, y]) => [
    pad.x + c * x - s * y,
    pad.y + s * x + c * y,
  ]);
}

// The caller translates and rotates the local frame. Only SVG and the
// editor's pixel-space canvas need a Y inversion.
export function svgPadPoints(points: Vertices, units = 1) {
  return (points ?? []).map(([x, y]) => [x / units, -y / units].join(',')).join(' ');
}

export function tracePadPolygon(
  path: CanvasPath,
  points: Vertices,
  sx = 1,
  sy = sx,
) {
  if (!points || points.length < 3) return;
  path.moveTo(points[0][0] * sx, points[0][1] * sy);
  for (let i = 1; i < points.length; i++) path.lineTo(points[i][0] * sx, points[i][1] * sy);
  path.closePath();
}
