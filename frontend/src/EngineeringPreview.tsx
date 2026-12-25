import { copperKey, layerColor, isCopper } from './stackup';
import { useEffect, useRef, useState } from 'react';
import { t } from './i18n';
import { MM, type Obj, type Doc } from './model';
import { outlinePoints, rings } from './studio/profile';
import { boardPadPolygon, tracePadPolygon } from './padPolygon';

function previewColor(layer = 'F.Cu') {
  const l = copperKey(layer);
  return l === 'F.Cu' ? '#ff8976' : l === 'B.Cu' ? '#67c2ff' : layerColor(l);
}
type Stack = { width?: number; gap?: number; height?: number; thickness?: number; er?: number };
export function StackPreview({ stack, single = false }: { stack: Stack; single?: boolean }) {
  const { width, gap, height, thickness, er } = stack;
  if (!width || !gap || !height || !thickness || !er) return null;
  const s = Math.min(400 / (single ? width : 2 * width + gap), 110 / (height + thickness * 2));
  const x = 250 - (gap * s) / 2,
    w = width * s,
    h = height * s,
    d = Math.max(1, thickness * s);
  return (
    <figure className="eng-plot">
      <svg
        viewBox="0 0 500 186"
        role="img"
        aria-label={t('微带横截面', 'Microstrip cross section')}
      >
        <rect x={30} y={36 + d} width={440} height={h} fill="#235d61" />
        <g fill="#ffb45a">
          <rect x={30} y={36 + d + h} width={440} height={d} />
          <rect x={single ? 250 - w / 2 : x - w} y={36} width={w} height={d} />
          {!single && <rect x={500 - x} y={36} width={w} height={d} />}
        </g>
        <text x={250} y={22}>
          {t('线宽', 'Width')} {width / MM} mm
          {!single && (
            <>
              　{t('线边间距', 'Gap')} {gap / MM} mm
            </>
          )}
        </text>
        <text x={250} y={170}>
          εr {er}　{t('介质', 'Dielectric')} {height / MM} mm　Cu {thickness / 1000} µm
        </text>
      </svg>
      <figcaption>
        {t(
          '外层微带与连续参考面 · 公式估算',
          'Outer microstrip over a continuous plane · Analytical estimate',
        )}
      </figcaption>
    </figure>
  );
}

function path(o: Obj) {
  if (o.type === 'outline') {
    try {
      return outlinePoints(o);
    } catch {
      return [];
    }
  }
  return (
    o.pts ?? [
      [o.x, o.y],
      [o.x2 ?? o.x, o.y2 ?? o.y],
    ]
  );
}

export function GeometryPreview({
  doc,
  parts,
  ids,
  gap,
  pair = false,
  removal,
}: {
  doc: Doc;
  parts: Obj[];
  ids: string[];
  gap?: number;
  pair?: boolean;
  removal?: Obj[];
}) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [whole, setWhole] = useState(false);
  const lengths = new Map<string, number>();
  const widths = new Set<number>();
  // The paired router emits the complete positive leg before the negative leg.
  const positive = pair ? parts[0]?.net : undefined;
  const negative = pair ? parts[parts.length - 1]?.net : undefined;
  for (const o of parts) {
    if (o.type !== 'track' || !o.net) continue;
    lengths.set(
      o.net,
      (lengths.get(o.net) ?? 0) + Math.hypot((o.x2 ?? o.x) - o.x, (o.y2 ?? o.y) - o.y) / MM,
    );
    if (o.width) widths.add(o.width / MM);
  }
  useEffect(() => {
    const c = ref.current!;
    const mainLayer = pair && parts[0]?.layer ? copperKey(parts[0].layer) : undefined;
    const selected = new Set(ids);
    const replaced = new Set(parts.map((o) => o.id));
    const scene = doc.data.objects;
    function draw() {
      const ctx = c.getContext('2d')!;
      c.width = Math.max(1, c.clientWidth * 2);
      c.height = Math.max(1, c.clientHeight * 2);
      let left = Infinity,
        right = -Infinity,
        top = -Infinity,
        base = Infinity;
      for (const o of whole ? [...scene, ...parts] : (removal ?? parts)) {
        if (!['track', 'via', 'pad', 'outline', 'zone'].includes(o.type)) continue;
        const margin = Math.max(o.width ?? 0, o.w ?? 0, o.h ?? 0, o.diameter ?? 0) / 2;
        const edge = ['zone', 'outline'].includes(o.type);
        const polygon = o.type === 'pad' && o.shape === 'polygon';
        const points = polygon ? boardPadPolygon(o) : (edge && rings([o.points])[0]) || path(o);
        const radius = edge || polygon ? 0 : margin;
        for (const [x, y] of points) {
          left = Math.min(left, x - radius);
          right = Math.max(right, x + radius);
          top = Math.max(top, y + radius);
          base = Math.min(base, y - radius);
        }
      }
      if (!Number.isFinite(left)) return;
      const s =
        0.86 * Math.min(c.width / Math.max(MM, right - left), c.height / Math.max(MM, top - base));
      ctx.setTransform(
        s,
        0,
        0,
        -s,
        c.width / 2 - (s * (right + left)) / 2,
        c.height / 2 + (s * (base + top)) / 2,
      );
      ctx.lineCap = ctx.lineJoin = 'round';
      function trace(points: number[][]) {
        for (const [i, point] of points.entries()) {
          if (!i) ctx.moveTo(point[0], point[1]);
          else ctx.lineTo(point[0], point[1]);
        }
      }
      function paint(o: Obj, candidate: boolean) {
        const color = candidate
          ? o.type === 'via'
            ? '#ffd87f'
            : mainLayer && o.layer && copperKey(o.layer) !== mainLayer
              ? '#a79aff'
              : positive && o.net === positive
                ? '#ff9983'
                : negative && o.net === negative
                  ? '#75d8f4'
                  : previewColor(o.layer)
          : selected.has(o.id)
            ? '#ffd87f'
            : '#768fae';
        ctx.strokeStyle = ctx.fillStyle = color;
        ctx.globalAlpha = candidate || selected.has(o.id) || o.type === 'outline' ? 1 : 0.38;
        ctx.beginPath();
        if (o.type === 'zone' && candidate) {
          ctx.globalAlpha = 0.78;
          for (const triangle of rings(o.filled_polygons)) {
            trace(triangle);
            ctx.closePath();
          }
          ctx.fill();
        } else if (o.type === 'track' || o.type === 'outline') {
          const prior = !candidate && replaced.has(o.id);
          ctx.lineWidth = prior ? 3 / s : Math.max(o.width ?? 0, 2 / s);
          if (prior) ctx.setLineDash([8 / s, 6 / s]);
          trace(path(o));
          ctx.stroke();
          if (prior) ctx.setLineDash([]);
        } else if (o.type === 'via' || o.type === 'pad') {
          const w = o.w ?? o.diameter ?? 600000,
            h = o.h ?? o.diameter ?? w;
          const round =
            o.type === 'via' || ['circle', 'round', 'oval', 'oblong'].includes(String(o.shape));
          ctx.save();
          ctx.translate(o.x, o.y);
          ctx.rotate(((o.rotation ?? 0) * Math.PI) / 180);
          if (o.shape === 'polygon') tracePadPolygon(ctx, o.polygon_nm);
          else ctx.roundRect(-w / 2, -h / 2, w, h, round ? Math.min(w, h) / 2 : 0);
          ctx.fill();
          if (o.drill) {
            ctx.fillStyle = '#11213b';
            ctx.beginPath();
            ctx.arc(0, 0, o.drill / 2, 0, Math.PI * 2);
            ctx.fill();
          }
          ctx.restore();
        }
      }
      for (const obj of scene) paint(obj, false);
      for (const obj of parts) if (obj.type !== 'via') paint(obj, true);
      for (const obj of parts) if (obj.type === 'via') paint(obj, true);
    }
    const observer = new ResizeObserver(draw);
    observer.observe(c);
    return () => observer.disconnect();
  }, [doc, parts, ids, whole, removal, positive, negative]);
  return (
    <figure className="eng-plot">
      <canvas ref={ref} aria-label={t('候选几何预览', 'Candidate geometry')} />
      <figcaption>
        <button type="button" aria-pressed={whole} onClick={() => setWhole(!whole)}>
          {whole ? t('局部', 'Detail') : t('整板', 'Full board')}
        </button>
        {Array.from(
          new Set(parts.flatMap((o) => (o.layer && isCopper(o.layer) ? [copperKey(o.layer)] : []))),
        ).map((l) => (
          <span key={l} style={{ color: pair ? undefined : previewColor(l) }}>
            {pair ? l : '● ' + l}
          </span>
        ))}
        {pair && parts.some((o) => o.type === 'via') && (
          <span style={{ color: '#a79aff' }}>● {t('绕行层', 'Detour layer')}</span>
        )}
        {removal ? (
          <span>
            {t(
              '移除后示意 · 保留源走线、焊盘和过孔',
              'After removal · Source tracks, pads and vias stay in place',
            )}
          </span>
        ) : (
          <span style={{ color: '#ffd87f' }}>● {t('已选 / 过孔', 'Selection / vias')}</span>
        )}
        <span>
          {t('预览', 'Preview')} · R{doc.revision}
        </span>
      </figcaption>
      {(lengths.size > 0 || gap !== undefined) && (
        <figcaption>
          {[...lengths].slice(0, 6).map(([net, n]) => (
            <span
              key={net}
              style={{ color: net === positive ? '#ff9983' : net === negative ? '#75d8f4' : undefined }}
            >
              {net === positive ? '+ ' : net === negative ? '− ' : ''}
              {net}　{n.toFixed(3)} mm
            </span>
          ))}
          {!!widths.size && (
            <span>
              {t('线宽', 'Width')} {[...widths].slice(0, 8).join(' / ')} mm
            </span>
          )}
          {gap !== undefined && (
            <span>
              {pair ? t('目标间距', 'Target gap') : t('间距', 'Gap')} {gap / MM} mm
            </span>
          )}
        </figcaption>
      )}
    </figure>
  );
}
