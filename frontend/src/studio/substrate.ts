// Exportable PBR surfaces. Both faces share the actual milled outline and
// drills, but each face has its own copper, mask openings and silkscreen.
import * as T from 'three';
import { silkscreen } from './text';
import { tracePadPolygon } from '../padPolygon';
import { MM, type Doc, type Drawing, type Obj } from '../model';
import { bottom, isCopper, radians, rings, outlinePoints, type Profile } from './profile';

import { copperKey, touchesCopper, isCopper as copperLayer } from '../stackup';
import { finishes } from './finish';
export { finishes } from './finish';
// The linear map shares R (relative relief), G (roughness) and B (metalness).
// Solder mask insulates even where the colour follows the copper below.
const gold = ['#efc370', '#8e52ea'];
const bare = ['#1f242b', '#00bc00'];
const copper = ['#bb693c', '#8060e4'];

// Composite each copper pour once. Antialiasing individual triangles against
// the mask leaves hairlines, and stroking them also dilates the clearances.
// Orient every face consistently so overlapping copper remains solid.
function pour(ctx: CanvasRenderingContext2D, polygons: unknown) {
  ctx.beginPath();
  for (const ring of rings(polygons)) {
    const n = ring.length;
    if (n < 3) continue;
    let area = 0;
    for (let i = 0, j = n - 1; i < n; j = i++) {
      area += ring[j][0] * ring[i][1] - ring[i][0] * ring[j][1];
    }
    ctx.moveTo(ring[0][0], ring[0][1]);
    for (let i = 1; i < n; i++) {
      const p = ring[area < 0 ? n - i : i];
      ctx.lineTo(p[0], p[1]);
    }
    ctx.closePath();
  }
  ctx.fill('nonzero');
}

function path(
  ctx: CanvasRenderingContext2D,
  pts: number[][],
  fill: boolean,
  width = 0,
  close = false,
) {
  if (pts.length < 2) return;
  ctx.beginPath();
  ctx.moveTo(pts[0][0], pts[0][1]);
  for (let i = 1; i < pts.length; i++) ctx.lineTo(pts[i][0], pts[i][1]);
  if (close) ctx.closePath();
  if (fill) ctx.fill('evenodd');
  else if (width) {
    ctx.lineWidth = width;
    ctx.stroke();
  }
}

function drawing(ctx: CanvasRenderingContext2D, shape: Drawing) {
  if (shape.pts) path(ctx, shape.pts, !!shape.fill, shape.width, shape.closed);
}

function pad(ctx: CanvasRenderingContext2D, o: Obj, margin = 0, covered?: string) {
  if (o.contours?.length) {
    for (const ring of o.contours) path(ctx, ring, true);
    return;
  }
  const w = (o.w ?? o.diameter ?? (o.type === 'via' ? 600000 : 1800000)) + 2 * margin;
  const h = (o.h ?? o.diameter ?? (o.type === 'via' ? 600000 : 650000)) + 2 * margin;
  if (w <= 0 || h <= 0 || o.mount === 'np_thru_hole' || (o.plated === false && Number(o.drill) > 0))
    return;
  ctx.save();
  ctx.translate(o.x, o.y);
  ctx.rotate(radians(o.rotation));
  if (o.shape === 'polygon') {
    ctx.beginPath();
    tracePadPolygon(ctx, o.polygon_nm);
    ctx.fill();
    // A round stroke dilates the opening by the requested edge distance.
    // For an inset, restore masked copper only inside this pad's perimeter.
    if (margin !== 0) {
      if (margin < 0 && covered) {
        ctx.clip();
        ctx.strokeStyle = covered;
      }
      ctx.lineWidth = 2 * Math.abs(margin);
      ctx.stroke();
    }
    ctx.restore();
    return;
  }
  const ratio =
    o.shape === 'roundrect'
      ? Number(o.roundrect_rratio ?? 250000) / MM
      : o.type === 'via' || ['round', 'circle', 'oval', 'oblong'].includes(String(o.shape))
        ? 0.5
        : 0;
  ctx.beginPath();
  const radius = ratio ? (Math.min(w, h) - 2 * margin) * ratio + margin : 0;
  ctx.roundRect(-w / 2, -h / 2, w, h, Math.max(0, radius));
  ctx.fill();
  ctx.restore();
}

function nativeInk(ctx: CanvasRenderingContext2D, o: Obj, back: boolean) {
  if (o.type === 'text') {
    silkscreen(ctx, o, back);
  } else if (o.x2 !== undefined && o.y2 !== undefined) {
    path(
      ctx,
      [
        [o.x, o.y],
        [o.x2, o.y2],
      ],
      false,
      o.width || 150_000,
    );
  } else {
    if (o.points || (o.w && o.h)) path(ctx, outlinePoints(o), false, o.width || 150_000, true);
  }
}

export type Surface = { finish: number; mask: boolean; silk: boolean };
export function blackSilk(opts: Surface) {
  return opts.mask && !!finishes[opts.finish].blackInk;
}

export function artwork(doc: Doc, profile: Profile, back: boolean, opts: Surface, channel: number) {
  const el = document.createElement('canvas');
  const { width, height, left, top } = profile;
  const density = Math.min(64, 3072 / Math.max(width, height));
  el.width = Math.max(2, Math.round(width * density));
  el.height = Math.max(2, Math.round(height * density));
  const ctx = el.getContext('2d')!;
  const colors = finishes[opts.finish];
  const ink = [blackSilk(opts) ? '#15191F' : '#fff9e6', '#e0c400'];
  function paint(color: string[]) {
    ctx.fillStyle = ctx.strokeStyle = color[channel];
  }
  paint(opts.mask ? [colors.mask, colors.matte ? '#3ac500' : '#3a6100'] : bare);
  ctx.fillRect(0, 0, el.width, el.height);
  ctx.scale(el.width / (width * MM), -el.height / (height * MM));
  ctx.translate(-left, -top);
  ctx.lineCap = ctx.lineJoin = 'round';
  const traces = opts.mask ? [colors.traces, colors.matte ? '#a0b900' : '#a05200'] : copper;
  paint(traces);
  const surface = back ? 'B.Cu' : 'F.Cu';
  const present = profile.names.includes(surface);
  if (doc.data.imported_kicad) {
    const items = (doc.data.drawing ?? []).filter((s) => bottom(s.layer) === back);
    for (const shape of items)
      if (present && copperKey(shape.layer) === surface) drawing(ctx, shape);
    paint(gold);
    for (const shape of items) if (/^[FB]\.Mask$/.test(shape.layer)) drawing(ctx, shape);
    if (opts.silk) {
      paint(ink);
      for (const shape of items) if (/^[FB]\.SilkS$/.test(shape.layer)) drawing(ctx, shape);
    }
  } else {
    const items = doc.data.objects.filter((o) => {
      if (
        o.type === 'pad' ||
        o.type === 'via' ||
        o.type === 'zone' ||
        o.type === 'track' ||
        (o.layer && copperLayer(o.layer))
      )
        return present && touchesCopper(o, surface);
      return bottom(o.layer) === back;
    });
    for (const o of items) {
      if (o.type === 'via' || o.type === 'pad') {
        pad(ctx, o);
        continue;
      }
      if (o.layer && !isCopper(o.layer)) continue;
      if (o.type === 'zone') {
        pour(ctx, o.filled_polygons);
      } else if (o.type === 'track') {
        path(
          ctx,
          o.pts || [
            [o.x, o.y],
            [o.x2 ?? o.x, o.y2 ?? o.y],
          ],
          false,
          o.width || 250_000,
        );
      } else if (o.layer && (o.type === 'text' || o.type === 'silk')) nativeInk(ctx, o, back);
    }
    paint(gold);
    for (const o of items) {
      if (
        (o.type === 'pad' || o.type === 'via') &&
        (o.mask ?? (o.type === 'pad' || o.tented === false))
      )
        pad(ctx, o, Number(o.solder_mask_margin ?? doc.data.rules?.solder_mask_margin ?? 0), traces[channel]);
      else if (o.layer?.endsWith('.Mask')) nativeInk(ctx, o, back);
    }
    if (opts.silk) {
      paint(ink);
      for (const o of items)
        if (
          (o.type === 'text' || o.type === 'silk') &&
          (!o.layer || /Overlay|Silkscreen|SilkS/.test(o.layer))
        )
          nativeInk(ctx, o, back);
    }
  }
  const tex = new T.CanvasTexture(el);
  tex.anisotropy = 8;
  if (!channel) tex.colorSpace = T.SRGBColorSpace;
  return tex;
}

function coat(
  mat: T.MeshStandardMaterial,
  doc: Doc,
  profile: Profile,
  back: boolean,
  opts: Surface,
) {
  const base = artwork(doc, profile, back, opts, 0);
  const metalRough = artwork(doc, profile, back, opts, 1);
  mat.map?.dispose();
  mat.metalnessMap?.dispose();
  mat.map = base;
  mat.bumpMap = mat.roughnessMap = mat.metalnessMap = metalRough;
  // Mild normal variation only. Linear mipmaps soften fine features at a
  // distance, while the mechanical outline and exported faces stay exact.
  mat.bumpScale = 0.18;
  mat.needsUpdate = true;
}

// Subtle cut-fibre texture, aligned to the board faces on every milled wall.
// This is a material finish, independent of the number of electrical layers.
function laminateFinish(geometry: T.BufferGeometry, thickness: number) {
  const { position, normal, uv } = geometry.attributes;
  for (let i = 0; i < position.count; i++) {
    const along =
      Math.abs(normal.getX(i)) > Math.abs(normal.getY(i)) ? position.getY(i) : position.getX(i);
    uv.setXY(i, along / 8, position.getZ(i) / thickness + 0.5);
  }
  const tile = document.createElement('canvas');
  tile.width = 256;
  tile.height = 128;
  const ctx = tile.getContext('2d')!;
  const pixels = ctx.createImageData(tile.width, tile.height);
  let seed = 1234;
  function grain() {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 4294967296 - 0.5;
  }
  for (let y = 0; y < tile.height; y++) {
    const depth = (y + 0.5) / tile.height;
    const band = 5 * Math.sin(depth * 16 * Math.PI) + 7 * grain();
    const edge = Math.min(depth, 1 - depth) < 0.04 ? 16 : 0;
    for (let x = 0; x < tile.width; x++) {
      const value = band + 18 * grain() - edge;
      const j = (y * tile.width + x) * 4;
      pixels.data[j] = 153 + value;
      pixels.data[j + 1] = 124 + value;
      pixels.data[j + 2] = 77 + value;
      pixels.data[j + 3] = 255;
    }
  }
  ctx.putImageData(pixels, 0, 0);
  const map = new T.CanvasTexture(tile);
  map.colorSpace = T.SRGBColorSpace;
  map.wrapS = T.RepeatWrapping;
  map.anisotropy = 4;
  return new T.MeshStandardMaterial({ map, roughness: 0.79 });
}

export function substrate(doc: Doc, profile: Profile, options: Surface) {
  const { width, height, thickness } = profile;
  const group = new T.Group();
  group.name = 'PCB';
  const points = (ring: number[][]) => ring.map(([x, y]) => new T.Vector2(...profile.local(x, y)));
  function shapes(panels: Profile['panels']) {
    return panels.map(([outer, ...holes]) => {
      const shape = new T.Shape(points(outer));
      shape.holes = holes.map((ring) => new T.Path(points(ring)));
      return shape;
    });
  }
  const laminate = new T.ExtrudeGeometry(shapes(profile.panels), {
    depth: thickness,
    bevelEnabled: false,
  });
  // Remove the planar end caps. Only our mapped faces should occupy that
  // plane. A small area of exposed FR4 would otherwise flicker on zoom.
  const walls: number[] = [];
  for (const group of laminate.groups) {
    if (group.materialIndex !== 1) continue;
    for (let i = group.start; i < group.start + group.count; i++) walls.push(i);
  }
  laminate.clearGroups();
  laminate.setIndex(walls);
  laminate.translate(0, 0, -thickness / 2);
  const edge = new T.Mesh(laminate, laminateFinish(laminate, thickness));
  edge.name = 'FR4';
  group.add(edge);
  // Drill barrel walls run only between the specified copper planes.
  // Adjacent stacked microvias share an endpoint, so only the exposed
  // ends get caps. Use one buffer, independent of the number of drills.
  if (profile.partial.length) {
    const vertices: number[] = [];
    const endpoints = new Map<string, number>();
    const key = (p: number[], layer: number) => [p[0], p[1], layer].join(',');
    for (const h of profile.partial) {
      for (const layer of [h.start, h.end]) {
        const k = key(h.ring[0], layer);
        endpoints.set(k, (endpoints.get(k) ?? 0) + 1);
      }
    }
    for (const h of profile.partial) {
      const path = points(h.ring);
      const high = thickness / 2 - profile.depths[h.start];
      const low = thickness / 2 - profile.depths[h.end];
      const centre = path.reduce((v, p) => v.add(p), new T.Vector2()).divideScalar(path.length);
      const cap = (layer: number) => {
        if (layer === 0 || layer === profile.names.length - 1) return false;
        const k = key(h.ring[0], layer);
        return endpoints.get(k) === 1;
      };
      const top = cap(h.start),
        base = cap(h.end);
      path.forEach((a, i) => {
        const b = path[(i + 1) % path.length];
        vertices.push(
          a.x,
          a.y,
          low,
          b.x,
          b.y,
          low,
          b.x,
          b.y,
          high,
          a.x,
          a.y,
          low,
          b.x,
          b.y,
          high,
          a.x,
          a.y,
          high,
        );
        if (top) vertices.push(centre.x, centre.y, high, a.x, a.y, high, b.x, b.y, high);
        if (base) vertices.push(centre.x, centre.y, low, b.x, b.y, low, a.x, a.y, low);
      });
    }
    const geometry = new T.BufferGeometry();
    geometry.setAttribute('position', new T.Float32BufferAttribute(vertices, 3));
    geometry.computeVertexNormals();
    const barrels = new T.Mesh(
      geometry,
      new T.MeshStandardMaterial({
        color: '#ae7046',
        side: T.DoubleSide,
        roughness: 0.4,
        metalness: 0.75,
      }),
    );
    barrels.name = 'Blind and buried drill walls';
    group.add(barrels);
  }
  const faces = [false, true].map((back) => {
    const mat = new T.MeshStandardMaterial({ roughness: 1, metalness: 1 });
    mat.name = back ? 'Bottom finish' : 'Top finish';
    const geom = new T.ShapeGeometry(shapes(profile.faces[Number(back)]));
    const { position, uv } = geom.attributes;
    for (let i = 0; i < position.count; i++) {
      uv.setXY(i, position.getX(i) / width + 0.5, position.getY(i) / height + 0.5);
    }
    if (back) {
      // Reverse the winding without flipping the board-space UVs.
      const idx = geom.index!;
      for (let i = 0; i < idx.count; i += 3) {
        const a = idx.getX(i);
        idx.setX(i, idx.getX(i + 2));
        idx.setX(i + 2, a);
      }
      geom.computeVertexNormals();
    }
    const mesh = new T.Mesh(geom, mat);
    mesh.name = back ? (profile.names.length === 1 ? 'Back finish' : 'B.Cu') : 'F.Cu';
    mesh.position.z = (back ? -1 : 1) * (thickness / 2);
    group.add(mesh);
    return mat;
  });
  function update(opts: Surface) {
    faces.forEach((mat, side) => coat(mat, doc, profile, !!side, opts));
  }
  update(options);
  return { group, update };
}
