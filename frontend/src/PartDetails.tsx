import { useState } from 'react';
import { t } from './i18n';
import { MM } from './model';
import { svgPadPoints } from './padPolygon';
import type { LandComparison } from './LandReview';
import { OriginPreview, matchesLibrary, type PartOrigin } from './PartOrigins';
import './PartsPicker.css';

export type Summary = {
  part_id: string;
  category?: string;
  manufacturer?: string;
  mpn?: string;
  lcsc?: string;
  name: string;
  value: string;
  footprint: string;
  symbol_kind: string;
  pin_count: number;
  pad_count: number;
  builtin: boolean;
};
type Pad = {
  id: string;
  number?: string;
  size_mm: [number, number];
  xy_mm: [number, number];
  rotation?: number;
  shape: string;
  polygon_nm?: [number, number][];
  drill_mm?: number;
  drill_x_mm?: number;
  drill_y_mm?: number;
  mount: string;
  roundrect_rratio?: number;
};
export type Part = Summary & {
  land_review?: LandComparison;
  origin: PartOrigin;
  model_key: string;
  reference: string;
  x: number;
  y: number;
  pins: { id: string; name: string; electrical_type: string }[];
  pads: Pad[];
  paste_apertures?: { layer: string; points_nm: [number, number][] }[];
  outline_size_mm: [number, number];
  pin_pad_map?: { symbol_pin: string; land_pad: string }[];
  notes: string[];
  mapping_error?: string;
};
const label = (p: Pad) => p.number ?? p.id;

function Land({ part, hover }: { part: Part; hover: string }) {
  const [w, h] = part.outline_size_mm;
  const pads = part.pads;
  const firstPad = pads.find((pad) => label(pad) === '1') ?? pads[0];
  const apertures = part.paste_apertures ?? [];
  // Polygons are already in the footprint frame, in nm. Only the SVG Y axis is inverted.
  const stencil = [0, 0];
  for (const opening of apertures) {
    for (const [x, y] of opening.points_nm) {
      stencil[0] = Math.max(stencil[0], (2 * Math.abs(x)) / MM);
      stencil[1] = Math.max(stencil[1], (2 * Math.abs(y)) / MM);
    }
  }
  const extent = (i: 0 | 1) =>
    Math.max(
      i ? h : w,
      stencil[i],
      ...pads.map((p) => 2 * Math.abs(p.xy_mm[i]) + Math.hypot(...p.size_mm)),
    ) * 1.08;
  const width = extent(0),
    height = extent(1);
  return (
    <svg
      role="img"
      aria-label={t('封装预览')}
      className="parts-land"
      viewBox={[-width / 2, -height / 2, width, height].join(' ')}
    >
      <rect
        x={-w / 2}
        y={-h / 2}
        width={w}
        height={h}
        stroke="#8da29c"
        strokeWidth={Math.max(width, height) / 250}
        fill="none"
      />
      {pads.map((p) => {
        const [pw, ph] = p.size_mm;
        const dx = p.drill_x_mm ?? p.drill_mm,
          dy = p.drill_y_mm ?? p.drill_mm;
        const radius =
          Math.min(pw, ph) *
          (['oval', 'circle'].includes(p.shape) ? 0.5 : (p.roundrect_rratio ?? 0) / MM);
        const active =
          hover &&
          part.pin_pad_map?.some((pair) => pair.land_pad === p.id && pair.symbol_pin === hover);
        const fill = active ? '#72fcdd' : p === firstPad ? '#ff9b72' : '#e2c185';
        return (
          <g
            key={p.id}
            transform={`translate(${p.xy_mm[0]} ${-p.xy_mm[1]}) rotate(${-(p.rotation ?? 0)})`}
          >
            <title>
              {label(p) || t('定位孔')} · {pw} × {ph} mm
            </title>
            {p.shape === 'polygon' ? (
              <polygon points={svgPadPoints(p.polygon_nm, MM)} fill={fill} />
            ) : (
              <rect x={-pw / 2} y={-ph / 2} width={pw} height={ph} rx={radius} fill={fill} />
            )}
            {dx && dy && (
              <rect
                x={-dx / 2}
                y={-dy / 2}
                width={dx}
                height={dy}
                rx={Math.min(dx, dy) / 2}
                fill="#0e191e"
              />
            )}
          </g>
        );
      })}
      {pads.map((pad) => {
        const number = label(pad);
        const [pw, ph] = pad.size_mm;
        const fontSize = Math.min(ph * 0.38, pw / Math.max(2, number.length), height / 8);
        if (
          !number ||
          pad.drill_mm ||
          pad.drill_x_mm ||
          fontSize < height / 13 ||
          fontSize < width / 28
        )
          return null;
        return (
          <text
            key={pad.id}
            x={pad.xy_mm[0]}
            y={-pad.xy_mm[1]}
            fontSize={fontSize}
            fontWeight={600}
            textAnchor="middle"
            dominantBaseline="central"
            fill="#0c1929"
            pointerEvents="none"
          >
            {number}
          </text>
        );
      })}
      {apertures.map(({ layer, points_nm }, index) => (
        <polygon
          key={index}
          data-layer={layer}
          points={points_nm.map(([x, y]) => [x / MM, -y / MM].join(',')).join(' ')}
          vectorEffect="non-scaling-stroke"
        >
          <title>
            {layer} · {t('独立钢网开窗', 'Stencil aperture')} {index + 1}
          </title>
        </polygon>
      ))}
    </svg>
  );
}

export function Details({
  part,
  edit,
}: {
  part: Part;
  edit?: { mapping: Record<string, string>; change: (pin: string, value: string) => void };
}) {
  const [hover, setHover] = useState('');
  const notes = (part.notes ?? []).map((note, index) => (
    <p className="parts-note" key={index}>
      {t(note)}
    </p>
  ));
  const pads = new Map(part.pads.map((p) => [p.id, label(p)]));
  return (
    <>
      <div className="parts-facts">
        <div className="parts-identity">
          <strong>{part.name}</strong>
          {edit ? (
            <span>{t('候选', 'Candidate')}</span>
          ) : (
            part.origin &&
            matchesLibrary(part.origin) && (
              <span data-active>{t('匹配自有库', 'In my library')}</span>
            )
          )}
        </div>
        <div>
          {[
            part.part_id,
            part.manufacturer,
            part.lcsc,
            part.mpn !== part.name && part.mpn,
            part.value,
            part.footprint,
          ]
            .filter(Boolean)
            .join(' · ')}
        </div>
        <Land part={part} hover={hover} />
        <div className="parts-legend">
          <span>
            {part.pin_count} {t('引脚 ·')} {part.pad_count} {t('个焊盘及孔位')}
          </span>
          {!!part.paste_apertures?.length && (
            <span>
              {t('独立钢网开窗', 'Stencil apertures')} {part.paste_apertures.length}
              {' · '}
              {[...new Set(part.paste_apertures.map((a) => a.layer))].join(' / ')}
            </span>
          )}
        </div>
      </div>
      {part.origin && (
        <OriginPreview key={part.part_id} origin={part.origin} modelKey={part.model_key} />
      )}
      {edit && (
        <p className="parts-note">
          {t('可用焊盘')} · {[...new Set(pads.values())].filter(Boolean).join(', ')}
          {t('。多焊盘用逗号分隔。')}
        </p>
      )}
      <div className="parts-pins">
        <table>
          <thead>
            <tr>
              <th>{t('引脚')}</th>
              <th>{t('名称')}</th>
              <th>{t('电气类型')}</th>
              <th>{t('焊盘')}</th>
            </tr>
          </thead>
          <tbody>
            {part.pins.map((pin) => {
              const ids =
                part.pin_pad_map
                  ?.filter((m) => m.symbol_pin === pin.id)
                  .map((m) => pads.get(m.land_pad)) ?? [];
              return (
                <tr
                  key={pin.id}
                  tabIndex={edit ? undefined : 0}
                  onFocus={() => setHover(pin.id)}
                  onBlur={() => setHover('')}
                  onMouseEnter={() => setHover(pin.id)}
                  onMouseLeave={() => setHover('')}
                >
                  <td>{pin.id}</td>
                  <td>{pin.name}</td>
                  <td>{pin.electrical_type}</td>
                  <td>
                    {edit ? (
                      <input
                        aria-label={t('引脚', 'Pin') + ' ' + pin.id + ' · ' + t('对应焊盘')}
                        value={Object.hasOwn(edit.mapping, pin.id) ? edit.mapping[pin.id] : pin.id}
                        onChange={(e) => edit.change(pin.id, e.target.value)}
                      />
                    ) : (
                      [...new Set(ids)].join(', ')
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      {notes.length > 0 &&
        (edit ? (
          notes
        ) : (
          <>
            <div className="parts-notes">{notes}</div>
            <details className="parts-notes-compact">
              <summary>
                {t('导入提示', 'Import notes')} · {notes.length}
              </summary>
              {notes}
            </details>
          </>
        ))}
    </>
  );
}
