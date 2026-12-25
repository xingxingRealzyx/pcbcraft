import { t } from './i18n';
import { useEffect, useRef, useState } from 'react';
import * as T from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { MM, type Doc, type Obj } from './model';
import { boardProfile, rings, type Profile } from './studio/profile';
import { copperNames, copperSpan, touchesCopper } from './stackup';
import { boardPadPolygon } from './padPolygon';
import './BoardCoverage.css';

const labelsEn: Record<string, string> = {
  立体: '3D',
  顶层: 'Top',
  底层: 'Bottom',
  分层: 'Exploded',
  通过: 'Passed',
  待复核: 'Review',
  异常: 'Failed',
  未覆盖: 'Untested',
};
const labelFor = (key: string) => t(key, labelsEn[key]);
type Coverage = { net: string; status: string };
type Props = { doc: Doc; nets: Coverage[]; selected: string; onSelect: (net: string) => void };
const views = { iso: '立体', top: '顶层', bottom: '底层', split: '分层' };
type View = keyof typeof views;
const legend = {
  passed: ['#45e0a4', '通过'],
  review: ['#ffcd65', '待复核'],
  failed: ['#ff6459', '异常'],
  untested: ['#99aac0', '未覆盖'],
};
function state(status?: string) {
  return legend[status as keyof typeof legend] ?? legend.untested;
}

type Feature = { net: string; path: Path2D; width: number; zone: boolean };
function polygon(path: Path2D, points: number[][], close: boolean) {
  if (!points.length) return;
  path.moveTo(points[0][0], points[0][1]);
  for (const pt of points.slice(1)) path.lineTo(pt[0], pt[1]);
  if (close) path.closePath();
}

// The same board-space paths drive both the texture and hit testing. Drill
// holes are subtracted by the studio profile, including slots and cutouts.
function face(doc: Doc, profile: Profile, index: number, isolated = false) {
  const plane = profile.names[index];
  const inner = index > 0 && index < profile.names.length - 1;
  const features: Feature[] = [];
  const holes = new Path2D();
  const panels = inner ? profile.plane(index) : profile.faces[Number(index > 0)];
  for (const panel of panels) for (const ring of panel) polygon(holes, ring, true);
  for (const o of doc.data.objects) {
    if (!['zone', 'pad', 'via', 'track'].includes(o.type)) continue;
    const through = o.type === 'via' || (o.type === 'pad' && Number(o.drill ?? o.drill_x) > 0);
    if (!touchesCopper(o, plane)) continue;
    const path = new Path2D();
    const zone = o.type === 'zone';
    let width = 0;
    if (zone) {
      for (const poly of rings(o.filled_polygons)) polygon(path, poly, true);
    } else if (o.type === 'track') {
      width = o.width || 250000;
      polygon(
        path,
        o.pts ?? [
          [o.x, o.y],
          [o.x2 ?? o.x, o.y2 ?? o.y],
        ],
        false,
      );
    } else if (o.mount === 'np_thru_hole' || (through && o.plated === false)) continue;
    else if (o.contours?.length) {
      for (const poly of rings(o.contours)) polygon(path, poly, true);
    } else if (o.shape === 'polygon') {
      polygon(path, boardPadPolygon(o), true);
    } else {
      const w = o.w ?? o.diameter ?? (o.type === 'via' ? 600000 : 1800000),
        h = o.h ?? o.diameter ?? (o.type === 'via' ? 600000 : 650000);
      const round =
        o.type === 'via' || ['round', 'circle', 'oval', 'oblong'].includes(String(o.shape));
      const ratio = round
        ? 0.5
        : o.shape === 'roundrect'
          ? Number(o.roundrect_rratio ?? 250000) / MM
          : 0;
      const p = new Path2D();
      p.roundRect(-w / 2, -h / 2, w, h, Math.max(0, ratio * Math.min(w, h)));
      path.addPath(p, new DOMMatrix().translate(o.x, o.y).rotate(o.rotation ?? 0));
    }
    features.push({ net: o.net ?? '', path, width, zone });
  }
  features.sort((a, b) => Number(b.zone) - Number(a.zone));
  const { width, height, left, top } = profile;
  // Reserve at most 8M pixels across all inner sheets. The isolated
  // plane inspector uses full resolution for the selected layer.
  const pixels = inner && !isolated ? Math.sqrt(8_000_000 / profile.names.length) : 2048;
  const scale = Math.min(pixels / Math.max(width, height), 70);
  const el = document.createElement('canvas');
  el.width = Math.max(2, Math.round(width * scale));
  el.height = Math.max(2, Math.round(height * scale));
  const c = el.getContext('2d')!;
  c.scale(el.width / (width * MM), -el.height / (height * MM));
  c.translate(-left, -top);
  c.lineJoin = c.lineCap = 'round';
  c.clip(holes, 'evenodd');
  const paint = (states: Map<string, string>, selected: string) => {
    c.clearRect(left, top - height * MM, width * MM, height * MM);
    c.globalAlpha = inner && !isolated ? 0.07 : 1;
    c.fillStyle = '#102838';
    c.fillRect(left, top - height * MM, width * MM, height * MM);
    for (const { net, path, width, zone } of features) {
      const active = selected === net && !!selected;
      c.globalAlpha = selected && !active ? 0.115 : zone ? (active ? 0.68 : 0.18) : 1;
      c.strokeStyle = c.fillStyle = state(states.get(net))[0];
      if (width) {
        c.lineWidth = width * (active ? 1.3 : 1);
        c.stroke(path);
      } else c.fill(path);
    }
  };
  const pick = (u: number, v: number) => {
    const x = u * el.width,
      y = (1 - v) * el.height;
    if (!c.isPointInPath(holes, x, y, 'evenodd')) return '';
    for (let i = features.length - 1; i >= 0; i--) {
      const { net, path, width } = features[i];
      if (!net) continue;
      if (width) c.lineWidth = width + 80000;
      if (width ? c.isPointInStroke(path, x, y) : c.isPointInPath(path, x, y)) return net;
    }
    return '';
  };
  return { el, paint, pick, panels, index, inner };
}
type Face = ReturnType<typeof face>;

function flat(canvas: HTMLCanvasElement, faces: Face[]) {
  const ctx = canvas.getContext('2d')!;
  let back = false;
  const draw = () => {
    const src = faces[back ? faces.length - 1 : 0].el;
    canvas.width = src.width;
    canvas.height = src.height;
    if (back) {
      ctx.translate(canvas.width, 0);
      ctx.scale(-1, 1);
    }
    ctx.drawImage(src, 0, 0);
  };
  return {
    paint: (_states: Map<string, string>, _selected: string) => draw(),
    view: (mode: View) => {
      back = mode === 'bottom';
      draw();
    },
    pick: (x: number, y: number) => {
      const k = Math.min(canvas.clientWidth / canvas.width, canvas.clientHeight / canvas.height);
      const u = (x - canvas.clientWidth / 2) / (k * canvas.width);
      return faces[back ? faces.length - 1 : 0].pick(
        0.5 + (back ? -u : u),
        0.5 - (y - canvas.clientHeight / 2) / (k * canvas.height),
      );
    },
    dispose: () => {},
  };
}

function scene(canvas: HTMLCanvasElement, faces: Face[], profile: Profile, objects: Obj[]) {
  const context = canvas.getContext('webgl2', { alpha: true, antialias: true });
  if (!context) return null;
  const renderer = new T.WebGLRenderer({ canvas, context, alpha: true, antialias: true });
  renderer.setPixelRatio(Math.min(2, window.devicePixelRatio || 1));
  const world = new T.Scene();
  const { width, height, thickness } = profile;
  const span = Math.max(width, height, thickness);
  const camera = new T.OrthographicCamera(-1, 1, 1, -1, 0.001 * span, 20 * span);
  camera.position.z = span * 4;
  const controls = new OrbitControls(camera, canvas);
  controls.minZoom = 0.35;
  controls.maxZoom = 20;
  controls.rotateSpeed = 0.64;
  controls.zoomToCursor = true;
  const shapes = (panels: Profile['panels']) =>
    panels.map(([outer, ...holes]) => {
      const path = (ring: number[][]) =>
        ring.map(([x, y]) => new T.Vector2(...profile.local(x, y)));
      const s = new T.Shape(path(outer));
      s.holes = holes.map((r) => new T.Path(path(r)));
      return s;
    });
  const edge = new T.ExtrudeGeometry(shapes(profile.panels), {
    depth: thickness,
    bevelEnabled: false,
  });
  const walls: number[] = [];
  for (const range of edge.groups)
    if (range.materialIndex === 1)
      for (let i = range.start; i < range.start + range.count; i++) walls.push(i);
  edge.clearGroups();
  edge.setIndex(walls);
  const board = new T.Mesh(edge, new T.MeshStandardMaterial({ color: '#745739' }));
  board.position.z = -thickness / 2;
  const light = new T.DirectionalLight(0xf6faff, 2);
  light.position.set(0.6, -1, 0.5);
  world.add(board, light, new T.AmbientLight(0xffffff, 1.25));
  const surfaces = new Map<Profile['panels'], T.ShapeGeometry>();
  const sheets = faces.map(({ el, panels, inner }) => {
    let surface = surfaces.get(panels);
    if (!surface) {
      surface = new T.ShapeGeometry(shapes(panels));
      const { position, uv } = surface.attributes;
      for (let i = 0; i < position.count; i++)
        uv.setXY(i, position.getX(i) / width + 0.5, position.getY(i) / height + 0.5);
      surfaces.set(panels, surface);
    }
    const tex = new T.CanvasTexture(el);
    tex.colorSpace = T.SRGBColorSpace;
    tex.anisotropy = Math.min(8, renderer.capabilities.getMaxAnisotropy());
    const mesh = new T.Mesh(
      surface,
      new T.MeshBasicMaterial({
        map: tex,
        side: T.DoubleSide,
        transparent: inner,
        depthWrite: !inner,
      }),
    );
    world.add(mesh);
    return mesh;
  });
  const gap = Math.max(thickness * 2, height * 0.53);
  const vias = objects.filter(
    (o) =>
      o.type === 'via' ||
      (o.type === 'pad' && Number(o.drill) > 0 && o.plated !== false && o.mount !== 'np_thru_hole'),
  );
  const barrels = new T.InstancedMesh(
    new T.CylinderGeometry(1, 1, gap, 12, 1, true).rotateX(Math.PI / 2),
    new T.MeshBasicMaterial({ side: T.DoubleSide }),
    vias.length,
  );
  vias.forEach((o, i) => {
    const [x, y] = profile.local(o.x, o.y);
    const radius = (o.diameter ?? o.drill ?? 500000) / (2 * MM);
    const [a, b] = copperSpan(o, profile.names) ?? [0, profile.names.length - 1];
    const start = profile.depths[a] / thickness,
      end = profile.depths[b] / thickness;
    barrels.setMatrixAt(
      i,
      new T.Matrix4()
        .makeScale(radius, radius, end - start)
        .setPosition(x, y, (gap * (1 - start - end)) / 2),
    );
  });
  world.add(barrels);
  let mode: View = 'iso';
  const draw = () => renderer.render(world, camera);
  function resize() {
    const w = Math.max(1, canvas.clientWidth),
      h = Math.max(1, canvas.clientHeight);
    renderer.setSize(w, h, false);
    const direction = camera.position.clone().sub(controls.target).normalize();
    const right = camera.up.clone().cross(direction).normalize(),
      up = direction.clone().cross(right);
    const depth = mode === 'split' ? gap : thickness;
    const extent = (a: T.Vector3) =>
      Math.abs(a.x) * width + Math.abs(a.y) * height + Math.abs(a.z) * depth;
    const half = 0.535 * Math.max(extent(up), (extent(right) * h) / w);
    camera.top = half;
    camera.bottom = -half;
    camera.right = (half * w) / h;
    camera.left = -camera.right;
    camera.updateProjectionMatrix();
    draw();
  }
  function view(key: View) {
    mode = key;
    const split = key === 'split';
    barrels.visible = split;
    board.visible = !split;
    sheets.forEach((sheet, i) => {
      sheet.visible = !faces[i].inner || split;
      sheet.position.z =
        (1 - (2 * profile.depths[i]) / thickness) * ((split ? gap : thickness) / 2 + span * 0.0003);
    });
    const direction = {
      iso: [0.32, -0.88, 0.89],
      top: [0, 0, 1],
      bottom: [0, 0, -1],
      split: [0, -1, 0.4],
    }[key];
    controls.target.set(0, 0, 0);
    camera.position.set(...(direction as [number, number, number])).setLength(span * 4);
    camera.zoom = 1;
    controls.update();
    resize();
  }
  const ray = new T.Raycaster();
  function pick(x: number, y: number) {
    ray.setFromCamera(
      new T.Vector2((2 * x) / canvas.clientWidth - 1, 1 - (2 * y) / canvas.clientHeight),
      camera,
    );
    const hits = ray.intersectObjects(
      sheets.filter((s) => s.visible),
      false,
    );
    const hit = hits[0];
    if (barrels.visible) {
      const barrel = ray.intersectObject(barrels, false)[0];
      if (barrel?.instanceId !== undefined && (!hit || barrel.distance < hit.distance)) {
        return vias[barrel.instanceId].net ?? '';
      }
    }
    for (const h of hits) {
      if (!h.uv) continue;
      const f = faces[sheets.indexOf(h.object as (typeof sheets)[number])];
      const net = f.pick(h.uv.x, h.uv.y);
      if (net || !f.inner) return net;
    }
    return '';
  }
  const observer = new ResizeObserver(resize);
  observer.observe(canvas);
  controls.addEventListener('change', draw);
  return {
    view,
    pick,
    paint: (states: Map<string, string>, selected: string) => {
      vias.forEach((o, i) => {
        const color = new T.Color(state(states.get(o.net ?? ''))[0]);
        barrels.setColorAt(i, color.multiplyScalar(selected && o.net !== selected ? 0.035 : 0.64));
      });
      if (barrels.instanceColor) barrels.instanceColor.needsUpdate = true;
      for (const s of sheets) s.material.map!.needsUpdate = true;
      draw();
    },
    dispose: () => {
      observer.disconnect();
      controls.removeEventListener('change', draw);
      controls.dispose();
      board.geometry.dispose();
      board.material.dispose();
      for (const s of surfaces.values()) s.dispose();
      for (const s of sheets) {
        s.material.map?.dispose();
        s.material.dispose();
      }
      barrels.geometry.dispose();
      barrels.material.dispose();
      barrels.dispose();
      renderer.dispose();
    },
  };
}

export default function BoardCoverage({ doc, nets, selected, onSelect }: Props) {
  const mount = useRef<HTMLDivElement>(null);
  const layers = copperNames(doc.data);
  const [inspect, setInspect] = useState('');
  const active = layers.includes(inspect) ? inspect : '';
  const [mode, setMode] = useState<View>('iso');
  const [error, setError] = useState('');
  const [isFlat, setFlat] = useState(false);
  const [warnings, warn] = useState<string[]>([]);
  const [hover, setHover] = useState('');
  const app = useRef<{ faces: Face[]; viewer: ReturnType<typeof flat> } | undefined>(undefined);
  const notify = useRef(onSelect);
  useEffect(() => {
    notify.current = onSelect;
  }, [onSelect]);
  useEffect(() => {
    const host = mount.current!;
    setError('');
    warn([]);
    setHover('');
    let dispose = () => {};
    try {
      const profile = boardProfile(doc);
      warn(profile.warnings);
      const faces = active
        ? [face(doc, profile, layers.indexOf(active), true)]
        : profile.names.map((_, i) => face(doc, profile, i));
      let canvas = document.createElement('canvas');
      host.replaceChildren(canvas);
      let gl: ReturnType<typeof scene> = null;
      try {
        if (!active) gl = scene(canvas, faces, profile, doc.data.objects);
      } catch {
        // The failed renderer may have claimed this canvas's context.
        canvas = document.createElement('canvas');
        host.replaceChildren(canvas);
      }
      const viewer = gl ?? flat(canvas, faces);
      dispose = viewer.dispose;
      setFlat(!gl);
      const key = gl ? 'iso' : 'top';
      setMode(key);
      viewer.view(key);
      app.current = { faces, viewer };
      let down: [number, number] | undefined;
      const identify = (event: PointerEvent) => {
        const rect = canvas.getBoundingClientRect();
        return viewer.pick(event.clientX - rect.left, event.clientY - rect.top);
      };
      canvas.onpointerdown = (e) => {
        if (e.button === 0) down = [e.clientX, e.clientY];
      };
      canvas.onpointermove = (e) => {
        if (e.buttons === 0) setHover(identify(e));
      };
      canvas.onpointerup = (e) => {
        if (down && Math.hypot(e.clientX - down[0], e.clientY - down[1]) < 4)
          notify.current(identify(e));
        down = undefined;
      };
      canvas.onpointercancel = () => {
        down = undefined;
      };
      canvas.onpointerleave = () => setHover('');
    } catch (e) {
      setError(e instanceof Error ? e.message : t('无法显示覆盖图', 'Cannot display coverage'));
    }
    return () => {
      app.current = undefined;
      dispose();
      host.replaceChildren();
    };
  }, [doc, active]);
  useEffect(() => {
    const instance = app.current;
    if (!instance) return;
    const states = new Map(nets.map((n) => [n.net, n.status]));
    instance.faces.forEach((f) => f.paint(states, selected));
    instance.viewer.paint(states, selected);
  }, [doc, nets, selected, active]);
  const focus = hover || selected;
  const [color, label] = state(nets.find((n) => n.net === focus)?.status);
  return (
    <div className="board-coverage">
      <div className="coverage-stage">
        <div className={'coverage-mount' + (isFlat ? ' flat' : '')} ref={mount} />
        {error ? (
          <span className="coverage-note">{error}</span>
        ) : (
          <>
            <div className="coverage-tools">
              {layers.length > 2 && (
                <select
                  aria-label={t('仿真覆盖铜层', 'Coverage layer')}
                  value={active}
                  onChange={(e) => setInspect(e.target.value)}
                >
                  <option value="">{t('全部铜层', 'All copper')}</option>
                  {layers.map((layer, i) => (
                    <option key={layer} value={layer}>
                      {'L' + (i + 1) + ' · ' + layer}
                    </option>
                  ))}
                </select>
              )}
              {!active &&
                (Object.keys(views) as View[])
                  .filter((k) => !isFlat || k === 'top' || k === 'bottom')
                  .map((k) => (
                    <button
                      key={k}
                      type="button"
                      aria-pressed={mode === k}
                      onClick={() => {
                        setMode(k);
                        app.current?.viewer.view(k);
                      }}
                    >
                      {labelFor(views[k])}
                    </button>
                  ))}
            </div>
            {focus ? (
              <span className="coverage-net" style={{ color }}>
                {focus} · {labelFor(label)}
              </span>
            ) : null}
            <span className="coverage-guide">
              {isFlat
                ? t('2D · 点击选网', '2D · Click a net')
                : t(
                    '拖动旋转 · 滚轮缩放 · 点击选网',
                    'Drag to rotate · Scroll to zoom · Click a net',
                  )}
            </span>
          </>
        )}
      </div>
      <div className="coverage-legend">
        {Object.values(legend).map(([c, text]) => (
          <span key={text}>
            <i style={{ background: c }} />
            {labelFor(text)}
          </span>
        ))}
        {selected && (
          <button type="button" onClick={() => onSelect('')}>
            {t('清除选择', 'Clear selection')}
          </button>
        )}
      </div>
      {warnings.length > 0 && <small>{warnings.join(' · ')}</small>}
    </div>
  );
}
