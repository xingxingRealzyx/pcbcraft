// Dimensioned previews for native land patterns without a STEP attachment.
// They are deliberately classified separately from mechanical source models.
import * as T from 'three';
import { RoundedBoxGeometry } from 'three/addons/geometries/RoundedBoxGeometry.js';
import { MM, type Obj } from '../model';
import { bottom, radians } from './profile';

function material(color: string, metalness = 0, roughness = 0.56) {
  return new T.MeshStandardMaterial({ color, roughness, metalness });
}

function mark(text: string, x: number, y: number, z: number, width: number) {
  const el = document.createElement('canvas');
  el.width = 512;
  el.height = 96;
  const ctx = el.getContext('2d')!;
  ctx.font = '500 56px monospace';
  ctx.fillStyle = '#d7d5cb';
  ctx.textAlign = 'center';
  ctx.fillText(text, 256, 68, 500);
  const map = new T.CanvasTexture(el);
  map.colorSpace = T.SRGBColorSpace;
  const mesh = new T.Mesh(
    new T.PlaneGeometry(width, (width * 96) / 512),
    new T.MeshStandardMaterial({
      map,
      transparent: true,
      alphaTest: 0.1,
      depthWrite: false,
    }),
  );
  mesh.position.set(x, y, z);
  return mesh;
}

// The USB-C barrel is a hollow racetrack extruded toward the board edge.
// The local front is -Y, matching the native USB4105 and JST land patterns.
function barrel(width: number, depth: number, metal: T.Material) {
  const outline = (w: number, h: number) => {
    const r = h / 2,
      x = w / 2 - r;
    const path = new T.Shape();
    path.moveTo(-x, -r);
    path.lineTo(x, -r);
    path.absarc(x, 0, r, -Math.PI / 2, Math.PI / 2, false);
    path.lineTo(-x, r);
    path.absarc(-x, 0, r, Math.PI / 2, 1.5 * Math.PI, false);
    path.closePath();
    return path;
  };
  const shell = outline(width, 3.15);
  shell.holes.push(outline(width - 0.42, 2.73));
  const shape = new T.ExtrudeGeometry(shell, {
    depth: depth - 0.08,
    bevelSize: 0.025,
    bevelThickness: 0.04,
    bevelSegments: 2,
    curveSegments: 10,
  });
  shape.rotateX(Math.PI / 2);
  shape.translate(0, depth / 2 - 0.04, 1.61);
  return new T.Mesh(shape, metal);
}

export function previewPackage(o: Obj, pads: Obj[]) {
  const group = new T.Group();
  const part =
    String(o.library ?? '')
      .split(':')
      .pop() ?? '';
  const known = !!(o.w && o.h);
  const rot = radians(o.rotation);
  const sign = bottom(o.layer) ? -1 : 1;
  const contacts = pads.map((pad) => {
    const dx = (pad.x - o.x) / MM,
      dy = (pad.y - o.y) / MM;
    // Undo board yaw first. World-space pads already include the back-side flip.
    const x = sign * (dx * Math.cos(rot) + dy * Math.sin(rot));
    const y = dy * Math.cos(rot) - dx * Math.sin(rot);
    const a = radians((pad.rotation ?? 0) - (o.rotation ?? 0));
    const width = (pad.w ?? 0) / MM,
      height = (pad.h ?? 0) / MM;
    const w = width * Math.abs(Math.cos(a)) + height * Math.abs(Math.sin(a));
    const h = height * Math.abs(Math.cos(a)) + width * Math.abs(Math.sin(a));
    return { x, y, w, h, number: pad.number };
  });
  const bounds = new T.Box2();
  for (const c of contacts) {
    bounds.expandByPoint(new T.Vector2(c.x - c.w / 2, c.y - c.h / 2));
    bounds.expandByPoint(new T.Vector2(c.x + c.w / 2, c.y + c.h / 2));
  }
  const extent = bounds.getSize(new T.Vector2());
  const w = known ? o.w! / MM : (extent.x || 2) * 0.8;
  const h = known ? o.h! / MM : (extent.y || 2) * 0.8;
  const plastic = material('#171a1f', 0, 0.59);
  const white = material('#ccc8b6');
  const metal = material('#b8bfc6', 0.86, 0.34);
  const gold = material('#e6bc70', 0.89, 0.31);
  const box = (
    x: number,
    y: number,
    z: number,
    dx: number,
    dy: number,
    dz: number,
    mat: T.Material,
    r = 0,
  ) => {
    if (Math.min(dx, dy, dz) <= 0) return;
    const mesh = new T.Mesh(
      r
        ? new RoundedBoxGeometry(dx, dy, dz, 2, Math.min(r, dx / 2, dy / 2, dz / 2))
        : new T.BoxGeometry(dx, dy, dz),
      mat,
    );
    mesh.position.set(x, y, z + dz / 2);
    group.add(mesh);
  };
  // A reviewed local body envelope takes precedence over package-name guesses.
  // The parent assembly applies the back-side transform to this centre once.
  if (
    Array.isArray(o.body_size_nm) &&
    o.body_size_nm.length === 2 &&
    o.body_size_nm.every((d) => Number.isFinite(d) && d > 0)
  ) {
    const [x, y] = Array.isArray(o.body_offset_nm) ? o.body_offset_nm : [0, 0];
    const [width, depth] = o.body_size_nm.map((d) => d / MM);
    const height = Number(o.height_nm) / MM || Math.max(0.3, Math.min(2, depth * 0.6));
    box(x / MM, y / MM, 0.012, width, depth, height, material('#566978', 0.08), 0.07);
    group.userData.kind = 'bounds';
    return group;
  }
  if (known && /^(?:R|C|L|LED)_(?:0402|0603|0805|1206)/.test(part)) {
    const len = w * 0.2,
      height = h * 0.65;
    const finish = part.startsWith('C')
      ? material('#c29762')
      : part.startsWith('LED')
        ? material('#fff1a6')
        : plastic;
    box(0, 0, 0.045, w - len * 1.8, h * 0.98, height, finish, 0.035);
    if (part.startsWith('LED')) {
      const lens = /green|绿/i.test(String(o.value)) ? '#55a56a' : '#d79434';
      box(0, 0, height + 0.046, w * 0.46, h * 0.78, 0.08, material(lens), 0.04);
      box(-w * 0.225, 0, height + 0.128, 0.055, h * 0.72, 0.01, plastic);
    }
    for (const side of [-1, 1])
      box((side * (w - len)) / 2, 0, 0.01, len, h, height + 0.055, metal, 0.03);
  } else if (known && /^(?:LQFP|SOT-|LGA-)/.test(part)) {
    const height = part.startsWith('LGA') ? 0.78 : part.startsWith('LQFP') ? 1.4 : 1.08;
    box(0, 0, 0.12, w, h, height, plastic, 0.14);
    if (!part.startsWith('LGA')) {
      for (const c of contacts) {
        const horizontal = Math.abs(c.x) > w / 2;
        const [u, v, du] = horizontal ? [c.x, c.y, w] : [c.y, c.x, h];
        const s = Math.sign(u),
          elbow = s * (du / 2 + 0.19);
        const lead = Math.min(c.w, c.h) * 0.75;
        const step = (x: number, z: number, dx: number, dz: number) => {
          if (horizontal) box(x, v, z, dx, lead, dz, metal);
          else box(v, x, z, lead, dx, dz, metal);
        };
        step(s * (du / 2 + 0.08), 0.48, 0.32, 0.14);
        step(elbow, 0.1, 0.14, 0.5);
        step((u + elbow) / 2 + s * 0.14, 0.018, Math.abs(u - elbow) + 0.4, 0.13);
      }
    }
    const dot = new T.Mesh(new T.CircleGeometry(Math.min(w, h) * 0.045, 20), material('#525763'));
    dot.position.set(-w * 0.36, h * 0.36, height + 0.125);
    group.add(dot);
    if (w >= 3) {
      const label = String(o.value || o.name || part);
      const lines = /STM32F405/i.test(label) ? ['STM32F405', 'RGT6'] : [label];
      lines.forEach((text, i) =>
        group.add(
          mark(
            text,
            0,
            (lines.length - 1 - i * 2) * w * 0.075,
            height + 0.127,
            w * (i ? 0.49 : 0.68),
          ),
        ),
      );
    }
  } else if (known && /^SM\d\dB-SRSS/.test(part)) {
    box(0, 0, 0.05, w, h, 0.28, white);
    box(0, h * 0.28, 0.25, w, h * 0.42, 2.16, white, 0.05);
    box(0, -0.1, 2.25, w, h - 0.2, 0.36, white, 0.05);
    const relief = material('#938e7e');
    for (const s of [-1, 1]) {
      box(s * (w / 2 - 0.73), -0.68, 2.61, 0.34, 1.58, 0.015, relief, 0.025);
      box(s * (w / 2 - 0.38), -0.53, 2.61, 0.57, 2.45, 0.15, white, 0.05);
      box(s * (w / 2 - 0.68), -1.5, 0.06, 0.19, 1.13, 1.4, metal, 0.05);
    }
    box(0, -0.84, 2.61, w * 0.37, 0.62, 0.09, white, 0.045);
    for (const side of [-1, 1]) {
      box(side * (w / 2 - 0.34), 0, 0.25, 0.68, h, 2.14, white);
      box(side * (w / 2 - 0.22), -1.57, 0.02, 0.64, 1.32, 0.3, metal);
    }
    for (const p of contacts.filter((p) => p.number !== 'MP')) {
      box(p.x, -0.65, 1.06, 0.24, 2.1, 0.25, gold);
      box(p.x, 1.36, 2.612, 0.32, 0.64, 0.014, relief);
      box(p.x, 2, 0.015, 0.34, 0.98, 0.19, metal);
    }
  } else if (known && part.startsWith('USB4105')) {
    group.add(barrel(w, h, metal));
    const steel = material('#717d8b', 0.78, 0.38);
    box(0, 2.46, 0.23, w - 0.94, 1.94, 2.72, plastic, 0.67);
    box(0, 0.4, 1.32, w - 2.6, h - 1.2, 0.55, plastic, 0.16);
    for (const c of contacts) {
      if (c.number === 'SH') {
        box(c.x, c.y, 0.03, 0.26, Math.min(c.h, 0.97), 1.58, metal, 0.045);
      } else if (c.number) {
        box(c.x, c.y - 0.34, 0.015, c.w * 0.72, 0.86, 0.16, gold);
      }
    }
    for (const s of [-1, 1]) {
      box(s * 1.87, -1.34, 3.188, 0.66, 2.25, 0.016, steel, 0.04);
      box(s * 1.87, -1.17, 3.205, 0.54, 1.74, 0.028, metal, 0.045);
      box(s * 1.87, 1.88, 3.188, 0.78, 0.44, 0.016, steel, 0.045);
      for (let i = 0; i < 12; i++) {
        if (i === 2 || i === 3 || i === 8 || i === 9) continue;
        box((i - 5.5) * 0.5, -0.92, 1.57 + s * 0.283, 0.22, 2.4, 0.05, gold);
      }
    }
  } else if (known && /^(?:XTAL|KMR2|SOD-)/.test(part)) {
    if (part.startsWith('SOD')) {
      box(0, 0, 0.02, w, h, 1.1, plastic, 0.15);
      box(-w * 0.32, 0, 1.12, 0.29, h - 0.3, 0.012, white);
      for (const s of [-1, 1]) box((s * w) / 2, 0, 0.01, 0.8, h * 0.5, 0.22, metal);
    } else {
      box(0, 0, 0.02, w, h, 0.64, plastic, 0.13);
      box(0, 0, 0.66, w * 0.93, h * 0.93, 0.3, metal, 0.15);
      if (part === 'KMR2') box(0, 0, 0.95, 1.6, 1.4, 0.62, plastic, 0.22);
    }
  } else {
    const d = Number(o.height_nm) / MM || Math.max(0.3, Math.min(2, h * 0.6));
    const centre = known ? new T.Vector2() : bounds.getCenter(new T.Vector2());
    box(centre.x, centre.y, 0.012, w, h, d, material('#566978', 0.08), 0.07);
    group.userData.kind = 'bounds';
    return group;
  }
  group.userData.kind = 'parametric';
  return group;
}
