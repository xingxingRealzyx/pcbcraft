import { useEffect, useMemo, useRef, useState } from 'react';
import { stepWorker, type StepMesh } from './stepMesh';
import occtLicense from 'occt-import-js/dist/license.occt.txt?url&no-inline';
import wrapperLicense from 'occt-import-js/dist/license.occt-import-js.txt?url&no-inline';
type Vec = [number, number, number];
type Triangle = { p: Vec[]; color: string };
// The 2D canvas expects sRGB. Shade in linear RGB before encoding for display.
function channel(v: number) {
  const c = Math.min(1, Math.max(0, v));
  return Math.round(255 * (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055));
}
function cross(a: Vec, b: Vec): Vec {
  return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
}
function unit(v: Vec): Vec {
  const l = Math.hypot(...v) || 1;
  return [v[0] / l, v[1] / l, v[2] / l];
}
const bounds = (v: Vec, lo: Vec, hi: Vec) => {
  for (let k = 0; k < 3; k++) {
    lo[k] = Math.min(lo[k], v[k]);
    hi[k] = Math.max(hi[k], v[k]);
  }
};
function solidData(meshes: StepMesh[]) {
  const triangles: Triangle[] = [],
    lo: Vec = [Infinity, Infinity, Infinity],
    hi: Vec = [-Infinity, -Infinity, -Infinity];
  for (const m of meshes) {
    const count = m.indices.length;
    for (let i = 0; i < count; i += 3) {
      const p: Vec[] = [];
      for (let j = 0; j < 3; j++) {
        const n = m.indices[i + j] * 3;
        const v: Vec = [m.positions[n], m.positions[n + 1], m.positions[n + 2]];
        p.push(v);
        bounds(v, lo, hi);
      }
      const a = p[0],
        b = p[1],
        c = p[2],
        normal = unit(
          cross([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]),
        );
      const light = Math.max(0, normal[0] * -0.45 + normal[1] * -0.35 + normal[2] * 0.81);
      const level = 0.47 + light * 0.52;
      const rgb = m.vertexColors ?? m.color;
      const offset = m.vertexColors ? m.indices[i] * 3 : 0;
      const red = channel(rgb[offset] * level);
      const green = channel(rgb[offset + 1] * level);
      const blue = channel(rgb[offset + 2] * level);
      triangles.push({ p, color: `rgb(${red},${green},${blue})` });
    }
  }
  return {
    triangles,
    center: lo.map((p, i) => (p + hi[i]) / 2) as Vec,
    diagonal: Math.hypot(...lo.map((p, i) => hi[i] - p)) || 1,
  };
}
export default function StepSolid({ step, fallback }: { step: string; fallback: React.ReactNode }) {
  const [meshes, setMeshes] = useState<StepMesh[]>([]),
    [error, setError] = useState(''),
    [wire, setWire] = useState(false),
    [angle, setAngle] = useState([-0.59, 0.88]),
    [zoom, setZoom] = useState(1),
    canvas = useRef<HTMLCanvasElement>(null);
  const geometry = useMemo(() => solidData(meshes), [meshes]),
    [size, setSize] = useState({ w: 520, h: 220 });
  useEffect(() => {
    if (!step) return;
    setMeshes([]);
    setError('');
    setWire(false);
    const worker = stepWorker(step);
    worker.onmessage = (e) => {
      if (e.data.error) setError(e.data.error);
      else setMeshes(e.data.meshes);
      worker.terminate();
    };
    worker.onerror = (e) => {
      setError(e.message || 'STEP 解析失败');
      worker.terminate();
    };
    return () => worker.terminate();
  }, [step]);
  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, [wire, meshes.length]);
  useEffect(() => {
    const el = canvas.current,
      ctx = el?.getContext('2d');
    if (!el || !ctx || !geometry.triangles.length) return;
    const ratio = window.devicePixelRatio || 1;
    el.width = Math.max(1, Math.round(size.w * ratio));
    el.height = Math.max(1, Math.round(size.h * ratio));
    ctx.scale(ratio, ratio);
    const { center, diagonal } = geometry,
      [a, b] = angle,
      cosA = Math.cos(a),
      sinA = Math.sin(a),
      cosB = Math.cos(b),
      sinB = Math.sin(b),
      s = (Math.min(size.w * 0.82, size.h * 1.02) * zoom) / diagonal;
    const project = (v: Vec): Vec => {
      const x = v[0] - center[0],
        y = v[1] - center[1],
        z = v[2] - center[2],
        u = x * cosA - y * sinA,
        t = x * sinA + y * cosA;
      return [size.w / 2 + u * s, size.h / 2 - (t * cosB + z * sinB) * s, z * cosB - t * sinB];
    };
    const faces = geometry.triangles
      .map((t) => {
        const p = t.p.map(project);
        return { p, color: t.color, z: p[0][2] + p[1][2] + p[2][2] };
      })
      .sort((x, y) => x.z - y.z);
    for (const f of faces) {
      const [p, q, r] = f.p;
      ctx.fillStyle = ctx.strokeStyle = f.color;
      ctx.lineWidth = 0.4;
      ctx.beginPath();
      ctx.moveTo(p[0], p[1]);
      ctx.lineTo(q[0], q[1]);
      ctx.lineTo(r[0], r[1]);
      ctx.closePath();
      ctx.fill();
      ctx.stroke();
    }
  }, [geometry, angle, zoom, size, wire]);
  if (!step) return <div className="empty">尚未绑定 STEP 文件</div>;
  return (
    <div className="step-preview">
      {wire || error ? (
        fallback
      ) : (
        <div className="geo-preview body-view">
          <canvas
            aria-label="STEP 三维实体"
            data-triangles={geometry.triangles.length}
            ref={canvas}
            onPointerDown={(e) => e.currentTarget.setPointerCapture(e.pointerId)}
            onPointerMove={(e) => {
              if (e.currentTarget.hasPointerCapture(e.pointerId))
                setAngle((a) => [a[0] + e.movementX * 0.012, a[1] + e.movementY * 0.012]);
            }}
          />
          <small>{meshes.length ? meshes.length + ' 个实体 · 拖动旋转' : '解析 STEP 实体…'}</small>
        </div>
      )}
      <div className="preview-tools">
        <button onClick={() => setWire(!wire)} disabled={!!error}>
          {wire ? '实体视图' : '边线视图'}
        </button>
        {!wire && !error && (
          <>
            <button title="放大实体" onClick={() => setZoom((z) => Math.min(4, z * 1.25))}>
              放大
            </button>
            <button title="缩小实体" onClick={() => setZoom((z) => Math.max(0.3, z / 1.25))}>
              缩小
            </button>
            <button
              onClick={() => {
                setZoom(1);
                setAngle([-0.59, 0.88]);
              }}
            >
              复位
            </button>
          </>
        )}
        <span>{error || 'Open CASCADE'}</span>
        <a href={occtLicense} download>
          OCCT 许可
        </a>
        <a href={wrapperLicense} download>
          导入器许可
        </a>
      </div>
    </div>
  );
}
