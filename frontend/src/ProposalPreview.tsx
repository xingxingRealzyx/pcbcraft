import { t as uiText } from './i18n';
import type { Doc, Obj } from './model';
type Change = { id: string; before: Obj | null; after: Obj | null };
function coords(o: Obj) {
  const width = Number(o.diameter || o.w || 500000) / 2;
  const height = Number(o.diameter || o.h || 500000) / 2;
  const angle = o.diameter ? 0 : ((o.rotation || 0) * Math.PI) / 180;
  const sin = Math.abs(Math.sin(angle));
  const cos = Math.abs(Math.cos(angle));
  const r = width * cos + height * sin;
  const h = height * cos + width * sin;
  return [
    Math.min(o.x - r, o.x2 ?? o.x),
    Math.min(o.y - h, o.y2 ?? o.y),
    Math.max(o.x + r, o.x2 ?? o.x),
    Math.max(o.y + h, o.y2 ?? o.y),
  ];
}
function shape(o: Obj, placementOnly: boolean) {
  const stroke = {
    stroke: 'currentColor',
    strokeWidth: 1.6,
    vectorEffect: 'non-scaling-stroke',
    fill: 'none',
  } as const;
  if (o.x2 !== undefined && o.y2 !== undefined)
    return <line key={o.id} x1={o.x} y1={-o.y} x2={o.x2} y2={-o.y2} {...stroke} />;
  if (o.diameter || o.type === 'junction')
    return <circle key={o.id} cx={o.x} cy={-o.y} r={Number(o.diameter || 500000) / 2} {...stroke} />;
  const w = Number(o.w || 500000),
    h = Number(o.h || 500000);
  if (placementOnly && o.type === 'footprint') {
    const angle = o.rotation ?? 0;
    const size = Math.min(h * 0.3, w * 0.15);
    const name = o.name || o.id;
    // The viewBox is in nm. Scale ordinary text to avoid browser font-size caps.
    const scale = Math.min(h * 0.6, (w - 2 * size) / name.length) / 16;
    const flip = Math.cos((angle * Math.PI) / 180) < -0.001;
    return (
      <g key={o.id} transform={`translate(${o.x} ${-o.y}) rotate(${-angle})`} fill="currentColor">
        <title>
          {name} · {angle}°
        </title>
        <rect x={-w / 2} y={-h / 2} width={w} height={h} {...stroke} />
        <path d={`M ${w / 2} 0 l ${-size} ${size} v ${-2 * size} Z`} />
        <text
          textAnchor="middle"
          dominantBaseline="central"
          fontSize={16}
          transform={`scale(${flip ? -scale : scale})`}
        >
          {name}
        </text>
      </g>
    );
  }
  return (
    <rect
      key={o.id}
      x={o.x - w / 2}
      y={-o.y - h / 2}
      width={w}
      height={h}
      transform={'rotate(' + -(o.rotation || 0) + ' ' + o.x + ' ' + -o.y + ')'}
      {...stroke}
    >
      {o.type === 'footprint' && (
        <title>
          {o.name} · {o.rotation ?? 0}°
        </title>
      )}
    </rect>
  );
}
export function ProposalPreview({
  doc,
  preview,
  placementOnly = false,
}: {
  doc?: Doc;
  preview: { changes: Change[] };
  placementOnly?: boolean;
}) {
  if (!doc || !preview.changes.length) return null;
  const bounds = preview.changes.flatMap((c) =>
    [c.before, c.after].filter((o): o is Obj => !!o).map(coords),
  );
  const box = bounds.reduce(
    (b, r) => [Math.min(b[0], r[0]), Math.min(b[1], r[1]), Math.max(b[2], r[2]), Math.max(b[3], r[3])],
    [Infinity, Infinity, -Infinity, -Infinity],
  );
  const margin = Math.max(750000, (box[2] - box[0] + box[3] - box[1]) * 0.08);
  const viewBox = [
    box[0] - margin,
    -box[3] - margin,
    box[2] - box[0] + margin * 2,
    box[3] - box[1] + margin * 2,
  ].join(' ');
  return (
    <div
      className="proposal-plots"
      data-layout={(placementOnly && preview.changes.length > 1) || undefined}
    >
      {(['before', 'after'] as const).map((key) => (
        <figure key={key}>
          <figcaption>
            {key === 'before' ? uiText('变更前') : uiText('变更后')} · {doc.name}
          </figcaption>
          <svg
            viewBox={viewBox}
            role="img"
            aria-label={key === 'before' ? uiText('原始图元') : uiText('提案图元')}
          >
            {preview.changes.map((c) => c[key] && shape(c[key]!, placementOnly))}
          </svg>
        </figure>
      ))}
    </div>
  );
}
