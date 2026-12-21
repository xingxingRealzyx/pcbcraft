import { useEffect, useRef, useState } from 'react';
import { boardProfile, type Profile } from './studio/profile';
import { MM, type Doc } from './model';
import { layerColor } from './stackup';
import { t } from './i18n';

type Ctx = CanvasRenderingContext2D;
type Flash = (ctx: Ctx) => void;

function box(w: number, h: number, rounded = false): Flash {
  return (ctx) => {
    ctx.beginPath();
    ctx.roundRect(-w / 2, -h / 2, w, h, rounded ? Math.min(w, h) / 2 : 0);
    ctx.fill();
  };
}

// This is a reader for PCBCraft's own RS-274X and X2 subsets. The layer viewer reads
// the actual staged 4.6 mm operations, including refill polygons and macros.
export function paintGerber(ctx: Ctx, raw: string) {
  const apertures = new Map<string, Flash>();
  const macros = new Map<string, Flash[]>();
  let primitives: Flash[] | undefined;
  let tool = '';
  let region = false;
  let strokes = 0,
    flashes = 0,
    areas = 0;
  let lastX = 0,
    lastY = 0;
  const strokeWidths = new Map<string, number>();
  for (const line of raw.trim().split('\n')) {
    if (line.startsWith('%AM')) {
      primitives = [];
      macros.set(line.slice(3, -1), primitives);
    } else if (line === '%') {
      primitives = undefined;
    } else if (primitives) {
      const parts = line.slice(0, -1).split(',').map(Number);
      const [kind, on, w] = parts;
      if (!on || ![1, 21].includes(kind)) throw Error(line);
      const [h, x, y, r] = kind === 1 ? [w, ...parts.slice(3)] : parts.slice(3);
      const flash = box(w, h, kind === 1);
      primitives.push((c) => {
        c.save();
        c.rotate((r * Math.PI) / 180);
        c.translate(x, y);
        flash(c);
        c.restore();
      });
    } else if (line.startsWith('%ADD')) {
      const match = /^%ADD(\d+)(.*)\*%$/.exec(line);
      if (!match) throw Error(line);
      const [, code, body] = match;
      const macro = macros.get(body);
      if (macro) {
        apertures.set(code, (c) => macro.forEach((f) => f(c)));
      } else {
        const [shape, size] = body.split(',');
        if (!['C', 'O', 'R'].includes(shape)) throw Error(line);
        const [w, h = w] = size.split('X').map(Number);
        if (shape === 'C') strokeWidths.set(code, w);
        apertures.set(code, box(w, h, shape !== 'R'));
      }
    } else if (line.startsWith('D')) {
      tool = line.slice(1, -1);
    } else if (line === 'G36*') {
      region = true;
      ctx.beginPath();
    } else if (line === 'G37*') {
      region = false;
      ctx.fill();
      areas++;
    } else if (line.startsWith('X')) {
      const hit = /^X(-?\d+)Y(-?\d+)D0([123])\*$/.exec(line);
      if (!hit || !apertures.has(tool)) throw Error(line);
      const x = Number(hit[1]) / MM,
        y = Number(hit[2]) / MM;
      if (hit[3] === '3') {
        ctx.save();
        ctx.translate(x, y);
        apertures.get(tool)!(ctx);
        ctx.restore();
        flashes++;
      } else if (hit[3] === '2') {
        if (region) ctx.moveTo(x, y);
      } else if (region) ctx.lineTo(x, y);
      else {
        const width = strokeWidths.get(tool);
        if (!width) throw Error(line);
        ctx.lineWidth = width;
        ctx.beginPath();
        ctx.moveTo(lastX, lastY);
        ctx.lineTo(x, y);
        ctx.stroke();
        strokes++;
      }
      lastX = x;
      lastY = y;
    } else if (
      !line.startsWith('%TF.') &&
      !['G01*', 'M02*', '%MOMM*%', '%LPD*%', '%FSLAX46Y46*%'].includes(line)
    ) {
      throw Error(line);
    }
  }
  return { strokes, flashes, areas };
}

export function paintDrill(ctx: Ctx, raw: string) {
  const tools = new Map<string, number>();
  let tool = '';
  let holes = 0,
    slots = 0;
  for (const line of raw.trim().split('\n')) {
    if (line.startsWith('T')) {
      const [key, d] = line.split('C');
      if (d) tools.set(key, Number(d));
      else tool = key;
    } else if (line.startsWith('X')) {
      const hit = /^X(-?[\d.]+)Y(-?[\d.]+)(?:G85X(-?[\d.]+)Y(-?[\d.]+))?$/.exec(line);
      if (!hit || !tools.has(tool)) throw Error(line);
      const [x, y, u, v] = hit.slice(1).map(Number);
      const d = tools.get(tool)!;
      ctx.beginPath();
      if (Number.isFinite(u)) {
        ctx.moveTo(x, y);
        ctx.lineTo(u, v);
        ctx.lineWidth = d;
        ctx.stroke();
        slots++;
      } else {
        ctx.arc(x, y, d / 2, 0, Math.PI * 2);
        ctx.fill();
        holes++;
      }
    }
  }
  return { holes, slots, tools: [...tools.values()] };
}

function maskFace(ctx: Ctx, profile: Profile, doc: Doc, finish: number, back: boolean) {
  return import('./studio/substrate').then(({ artwork }) => {
    const image = artwork(doc, profile, back, { finish, mask: true, silk: true }, 0);
    ctx.save();
    ctx.beginPath();
    for (const group of profile.faces[Number(back)])
      for (const ring of group) {
        ring.forEach(([x, y], i) => (i ? ctx.lineTo(x / MM, y / MM) : ctx.moveTo(x / MM, y / MM)));
        ctx.closePath();
      }
    ctx.clip('evenodd');
    ctx.scale(1, -1);
    ctx.drawImage(
      image.image as HTMLCanvasElement,
      profile.left / MM,
      -profile.top / MM,
      profile.width,
      profile.height,
    );
    ctx.restore();
    image.dispose();
  });
}

type Props = {
  doc: Doc;
  plots: Record<string, string>;
  file: string;
  finish?: number;
  back?: boolean;
};
export default function FabricationPreview({ doc, plots, file, finish, back = false }: Props) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [message, setMessage] = useState('');
  const [zoom, setZoom] = useState(1);
  const [offset, move] = useState<[number, number]>([0, 0]);
  const [pointer, mark] = useState('');
  const mapping = useRef({ cx: 0, cy: 0, s: 1 });
  useEffect(() => {
    let active = true;
    const viewport = ref.current!;
    const draw = async () => {
      const canvas = document.createElement('canvas');
      const ctx = canvas.getContext('2d')!;
      const profile = boardProfile(doc);
      const { left, top, width, height } = profile;
      const scale = Math.min(2, window.devicePixelRatio || 1);
      const w = (canvas.width = Math.max(1, Math.round(viewport.clientWidth * scale)));
      const h = (canvas.height = Math.max(1, Math.round(viewport.clientHeight * scale)));
      const s = Math.min(w / width, h / height) * 0.84 * zoom;
      const cx = (w / 2 + offset[0] * scale) / s - left / MM - width / 2;
      const cy = (h / 2 + offset[1] * scale) / s + top / MM - height / 2;
      ctx.setTransform(s, 0, 0, -s, cx * s, cy * s);
      ctx.lineJoin = ctx.lineCap = 'round';
      let text = '';
      if (finish !== undefined) {
        await maskFace(ctx, profile, doc, finish, back);
        text = t('阻焊与丝印预览', 'Finish preview');
      } else {
        const edge = plots['Board-Edge_Cuts.gbr'];
        if (edge && file !== 'Board-Edge_Cuts.gbr') {
          ctx.fillStyle = ctx.strokeStyle = '#91a9ca';
          paintGerber(ctx, edge);
        }
        const content = plots[file];
        if (!content)
          throw Error(t('当前预检没有可显示的图层', 'No layer available in this preflight'));
        const drill = file.endsWith('.drl');
        const inner = /^Board-(In\d+)_Cu\.gbr$/.exec(file);
        ctx.fillStyle = ctx.strokeStyle = drill
          ? '#ffd28a'
          : file.includes('Paste')
            ? '#64e6c8'
            : inner
              ? layerColor(inner[1] + '.Cu')
              : file.includes('Mask')
                ? '#a891ff'
                : file.includes('Cu')
                  ? file.includes('B_')
                    ? '#6aa4ff'
                    : '#ff8271'
                  : '#e3ecfa';
        if (drill) {
          const r = paintDrill(ctx, content);
          text =
            t('圆孔', 'Holes') +
            ' ' +
            r.holes +
            '  ·  ' +
            t('槽孔', 'Slots') +
            ' ' +
            r.slots +
            '  ·  Ø ' +
            r.tools.join(' / ') +
            ' mm';
        } else {
          const r = paintGerber(ctx, content);
          text =
            t('笔画', 'Strokes') +
            ' ' +
            r.strokes +
            '  ·  ' +
            t('闪绘', 'Flashes') +
            ' ' +
            r.flashes +
            '  ·  ' +
            t('区域', 'Regions') +
            ' ' +
            r.areas;
        }
      }
      if (!active) return;
      viewport.width = w;
      viewport.height = h;
      viewport.getContext('2d')!.drawImage(canvas, 0, 0);
      mapping.current = { cx, cy, s: s / scale };
      setMessage(text);
    };
    let frame = 0;
    const observer = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(
        () =>
          void draw().catch((e) => {
            if (active) {
              viewport.width = 1;
              setMessage(String(e));
            }
          }),
      );
    });
    observer.observe(viewport);
    return () => {
      active = false;
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, [doc, plots, file, finish, back, zoom, offset]);
  return (
    <div className="fab-preview">
      <canvas
        ref={ref}
        aria-label={t('制造图层预览', 'Manufacturing layer preview')}
        onPointerDown={(e) => e.currentTarget.setPointerCapture(e.pointerId)}
        onPointerLeave={() => mark('')}
        onPointerMove={(e) => {
          const { cx, cy, s } = mapping.current;
          mark(
            'X ' +
              (e.nativeEvent.offsetX / s - cx).toFixed(3) +
              '    Y ' +
              (cy - e.nativeEvent.offsetY / s).toFixed(3) +
              ' mm',
          );
          if (e.buttons === 1) move(([x, y]) => [x + e.movementX, y + e.movementY]);
        }}
      />
      <div className="fab-tools">
        <button onClick={() => setZoom((z) => Math.max(0.5, z / 1.25))}>−</button>
        <button
          onClick={() => {
            setZoom(1);
            move([0, 0]);
          }}
        >
          {Math.round(zoom * 100)}%
        </button>
        <button onClick={() => setZoom((z) => Math.min(20, z * 1.25))}>+</button>
      </div>
      <div className="fab-legend">{pointer || message}</div>
    </div>
  );
}
