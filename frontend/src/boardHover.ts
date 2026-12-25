import { copperKey, copperNames, touchesCopper } from './stackup';
import { MM, type Doc, type Drawing, type Obj, type Point } from './model';
import { boardPadPolygon } from './padPolygon';

const brightCopper = new Map<string, string>();

// Scale all sRGB channels together to raise HSV value while retaining each
// copper layer's hue and saturation. The renderer applies opacity separately.
export function brightenCopper(color: string): string {
  const cached = brightCopper.get(color);
  if (cached) return cached;
  const rgb = Number.parseInt(color.slice(1), 16);
  const channels = [rgb >>> 16, (rgb >>> 8) & 255, rgb & 255];
  const value = Math.max(...channels);
  const target = value + (255 - value) * 0.78;
  const hex = channels.map((c) =>
    Math.round(value ? (c * target) / value : target).toString(16).padStart(2, '0'),
  );
  const bright = '#' + hex.join('');
  brightCopper.set(color, bright);
  return bright;
}

type Region = {
  layer: string;
  span?:string[];
  net: string;
  zone: boolean;
  path: Path2D;
  stroke: number;
  bounds: number[];
};

function nativeCopper(o: Obj): Partial<Drawing> | undefined {
  const layer = o.layer || 'Top Layer';
  const copper = { layer, net: o.net || '' };
  if (o.type === 'track' && o.x2 !== undefined && o.y2 !== undefined) {
    return {
      ...copper,
      type: 'path',
      width: o.width || 250000,
      pts: o.pts || [
        [o.x, o.y],
        [o.x2, o.y2],
      ],
    };
  }
  if (o.type === 'via')
    return { ...copper, type: 'circle', x: o.x, y: o.y, r: (o.diameter || 600000) / 2 };
  if (o.type === 'zone' && Array.isArray(o.points)) {
    return { ...copper, type: 'polygon', role: 'zone', pts: o.points as number[][] };
  }
  if (o.type !== 'pad' || !o.w || !o.h) return;
  if (o.shape === 'polygon') return { ...copper, type: 'polygon', pts: boardPadPolygon(o) };
  const w = o.w / 2,
    h = o.h / 2;
  const a = ((o.rotation || 0) * Math.PI) / 180;
  return {
    ...copper,
    type: 'polygon',
    pts: [
      [-w, -h],
      [w, -h],
      [w, h],
      [-w, h],
    ].map(([x, y]) => [
      o.x + x * Math.cos(a) - y * Math.sin(a),
      o.y + x * Math.sin(a) + y * Math.cos(a),
    ]),
  };
}

// Hit the same filled paths and real stroke widths that are painted. Keep the
// index in board coordinates so zoom, pan and flipping do not rebuild it.
export function boardNetPicker(doc: Doc) {
  const regions: Region[] = [];
  const ctx = document.createElement('canvas').getContext('2d');
  if (ctx && doc.kind === 'pcb') {
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    const shapes = doc.data.drawing ?? doc.data.objects.map(nativeCopper);
    const layers = copperNames(doc.data);
    for (const [index,p] of shapes.entries()) {
      if (!p?.layer || (doc.data.drawing && !p.layer.endsWith('.Cu'))) continue;
      const path = new Path2D();
      let bounds = [Infinity, Infinity, -Infinity, -Infinity];
      if (p.type === 'circle' && p.x !== undefined && p.y !== undefined && p.r) {
        const x = p.x / MM,
          y = p.y / MM,
          r = p.r / MM;
        path.arc(x, y, r, 0, Math.PI * 2);
        bounds = [x - r, y - r, x + r, y + r];
      } else if (p.pts?.length) {
        p.pts.forEach(([xNm, yNm], i) => {
          const x = xNm / MM,
            y = yNm / MM;
          if (i) path.lineTo(x, y);
          else path.moveTo(x, y);
          bounds[0] = Math.min(bounds[0], x);
          bounds[2] = Math.max(bounds[2], x);
          bounds[1] = Math.min(bounds[1], y);
          bounds[3] = Math.max(bounds[3], y);
        });
        if (p.type === 'polygon' || p.closed) path.closePath();
      } else continue;
      const o = !doc.data.drawing ? doc.data.objects[index] : undefined;
      regions.push({
        layer: copperKey(p.layer),
        span: o && ['via','pad'].includes(o.type) ? layers.filter(l => touchesCopper(o,l)) : undefined,
        net: p.net || '',
        zone: p.role === 'zone',
        path,
        bounds,
        stroke: p.type === 'path' && !p.fill ? (p.width || 1) / MM : 0,
      });
    }
  }
  return (point: Point, hidden: Set<string>, active: string) => {
    if (!ctx) return '';
    const x = point.x / MM,
      y = point.y / MM;
    let best = -1,
      name = '';
    for (let i = regions.length - 1; i >= 0; i--) {
      const r = regions[i];
      const onActive = r.span ? r.span.includes(copperKey(active)) : r.layer === copperKey(active);
      const rank = (onActive ? 2 : 0) + (r.zone ? 0 : 1);
      if (rank <= best || (r.span ? r.span.every(l=>hidden.has(l)) : hidden.has(r.layer))) continue;
      const [l, b, h, t] = r.bounds,
        pad = r.stroke / 2;
      if (x < l - pad || x > h + pad || y < b - pad || y > t + pad) continue;
      if (r.stroke) ctx.lineWidth = r.stroke;
      if (
        r.stroke ? ctx.isPointInStroke(r.path, x, y) : ctx.isPointInPath(r.path, x, y, 'evenodd')
      ) {
        best = rank;
        name = r.net;
        if (rank === 3) break;
      }
    }
    return name;
  };
}
