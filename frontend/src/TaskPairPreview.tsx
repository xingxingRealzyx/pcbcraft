import { type ReactNode, useState } from 'react';
import {
  pairRegions,
  type PairMeasurement,
  type PairRegion,
  type PairSpan,
  type ReturnTransition,
} from './boardRules';
import { bridgeLabel, bridgeStatus, gapLabel, pairValue, regionLabel } from './pairMetrics';
import { t } from './i18n';
import { type Doc, type Obj, MM } from './model';
import type { TrialChange } from './TaskPreview';
import { svgPadPoints } from './padPolygon';
import './TaskRoutes.css';

type Gap = NonNullable<PairSpan['gap_kind']>;
type Overlay = 'copper' | 'all' | PairRegion | Gap | 'bridges';
type Point = [number, number];
type Skew = { value: number; met: boolean; inferred: boolean };

function frame(points: Point[]) {
  const [left, top, right, bottom] = points.reduce(
    ([l, t, r, b], [x, y]) => [Math.min(l, x), Math.min(t, -y), Math.max(r, x), Math.max(b, -y)],
    [Infinity, Infinity, -Infinity, -Infinity],
  );
  const pad = Math.max(MM * 0.5, (right - left + bottom - top) * 0.06);
  return [left - pad, top - pad, right - left + 2 * pad, bottom - top + 2 * pad].join(' ');
}

function marks(pair: PairMeasurement, kind: 'uncoupled' | 'unreferenced') {
  const data = `${kind}_spans` as const;
  const total = `${kind}_span_count` as const;
  const spans = pair.nets.flatMap((n) => (n[data] ?? []).map((span) => ({ ...span, net: n.net })));
  const count = pair.nets.every((n) => n[data])
    ? pair.nets.reduce((sum, n) => sum + (n[total] ?? n[data]!.length), 0)
    : null;
  return { spans, count, limited: count != null && spans.length < count };
}

function highlight(spans: (PairSpan & { net: string })[], kind: string) {
  return spans.map(
    (
      {
        locations_nm: [[x, y], [x2, y2]],
        layer,
        net,
        length_nm,
        reference_layer,
        region,
        gap_kind,
      },
      i,
    ) => (
      <line
        className={kind}
        key={i}
        data-region={region}
        data-gap={gap_kind}
        x1={x}
        y1={-y}
        x2={x2}
        y2={-y2}
      >
        <title>
          {net} · {layer}
          {reference_layer && ' → ' + reference_layer} · {length_nm / MM} mm
          {region && ' · ' + regionLabel(region)}
          {gap_kind && ' · ' + gapLabel(gap_kind)}
        </title>
      </line>
    ),
  );
}

function Bridge({
  transition: v,
}: {
  transition: ReturnTransition & { net: string; reference: string };
}) {
  const [x, y] = v.location_nm;
  const bridge = v.bridge_location_nm;
  return (
    <g data-bridge={v.status}>
      <title>
        {v.net} · {v.layers.join(' → ')} · {v.reference} · {bridgeStatus(v.status)}
        {bridge && ' · ' + bridgeLabel(v) + ' · ' + pairValue(v.bridge_distance_nm) + ' mm'}
      </title>
      <circle cx={x} cy={-y} r={MM * 0.11} />
      {bridge && (
        <>
          <line x1={x} y1={-y} x2={bridge[0]} y2={-bridge[1]} />
          <circle cx={bridge[0]} cy={-bridge[1]} r={MM * 0.19} />
        </>
      )}
    </g>
  );
}

// The editor moves child lands when their footprint moves. The checkpoint
// contains only the footprint update, so apply its rigid transform here too.
function movedPad(pad: Obj, change?: TrialChange) {
  const from = change?.before,
    to = change?.after;
  if (!from || !to) return pad;
  const degrees = (to.rotation ?? 0) - (from.rotation ?? 0);
  const radians = (degrees * Math.PI) / 180;
  const dx = pad.x - from.x,
    dy = pad.y - from.y;
  return {
    ...pad,
    x: to.x + Math.round(dx * Math.cos(radians) - dy * Math.sin(radians)),
    y: to.y + Math.round(dx * Math.sin(radians) + dy * Math.cos(radians)),
    rotation: (pad.rotation ?? 0) + degrees,
  };
}

function Land({ pad }: { pad: Obj }) {
  const w = pad.w ?? pad.diameter;
  const h = pad.h ?? pad.diameter;
  if (!w || !h || pad.contours) return null;
  const transform = `translate(${pad.x} ${-pad.y}) rotate(${-(pad.rotation ?? 0)})`;
  const title = <title>{pad.name} · {pad.net}</title>;
  if (pad.shape === 'polygon')
    return (
      <polygon className="dt-land" transform={transform} points={svgPadPoints(pad.polygon_nm)}>
        {title}
      </polygon>
    );
  const round = pad.shape === 'circle' || pad.shape === 'oval';
  return (
    <rect
      className="dt-land"
      transform={transform}
      x={-w / 2}
      y={-h / 2}
      width={w}
      height={h}
      rx={round ? Math.min(w, h) / 2 : 0}
    >
      {title}
    </rect>
  );
}

function endpoints(o: Obj): Point[] {
  return [
    [o.x, o.y],
    [o.x2 ?? o.x, o.y2 ?? o.y],
  ];
}

export function TaskPairPreview({
  doc,
  changes,
  before,
  after,
  chooser,
  candidateId,
  skews,
}: {
  doc: Doc;
  changes: TrialChange[];
  before: PairMeasurement;
  after: PairMeasurement;
  chooser: ReactNode;
  candidateId: string;
  skews: (Skew | undefined)[];
}) {
  const [overlay, setOverlay] = useState<Overlay>('copper');
  const [zoom, setZoom] = useState(true);
  const names = before.nets.map((n) => n.net);
  const edited = new Map(changes.map((c) => [c.id, c]));
  const member = (o: Obj) =>
    ((o.type === 'track' && o.x2 != null && o.y2 != null) || o.type === 'via') &&
    !!o.net &&
    names.includes(o.net);
  // Keep unaffected copper of both legs in both panels. Only the shared
  // viewport changes when a branch or a reference gap is selected.
  const unchanged = doc.data.objects.filter((o) => member(o) && !edited.has(o.id));
  const pads = doc.data.objects.filter((o) => o.type === 'pad' && o.net && names.includes(o.net));
  const sides = (['before', 'after'] as const).map((side, index) => {
    const pair = side === 'before' ? before : after;
    const modified = changes.flatMap((c) => {
      const part = c[side];
      return part && member(part) ? [part] : [];
    });
    const uncoupled = marks(pair, 'uncoupled');
    const gaps = marks(pair, 'unreferenced');
    const transitions = pair.nets.flatMap(
      ({ net, return_topology: topology }) =>
        topology?.transitions.map((v) => ({ ...v, net, reference: topology.reference_net })) ?? [],
    );
    return {
      side,
      modified,
      // Draw the via rings last so they are never obscured by an outgoing trace.
      objects: unchanged
        .concat(modified)
        .sort((a, b) => Number(a.type === 'via') - Number(b.type === 'via')),
      uncoupled,
      gaps,
      transitions,
      lands:
        side === 'before'
          ? pads
          : pads.map((p) => (typeof p.parent === 'string' ? movedPad(p, edited.get(p.parent)) : p)),
      skew: skews[index],
      visibleBreaks: uncoupled.spans.filter((s) => overlay === 'all' || overlay === s.region),
      visibleGaps: gaps.spans.filter((s) => overlay === 'all' || overlay === s.gap_kind),
    };
  });
  const regions = pairRegions.filter((region) =>
    sides.some((s) => s.uncoupled.spans.some((span) => span.region === region)),
  );
  const kinds = new Set(
    sides.flatMap((s) => s.gaps.spans.flatMap(({ gap_kind }) => (gap_kind ? [gap_kind] : []))),
  );
  const bridges = sides.flatMap((s) => s.transitions);
  const bridgePoints =
    overlay === 'bridges'
      ? bridges.flatMap((v) =>
          v.bridge_location_nm ? [v.location_nm, v.bridge_location_nm] : [v.location_nm],
        )
      : [];
  const branch = sides.flatMap((s) =>
    s.uncoupled.spans
      .filter((span) => span.region === 'branch' && edited.has(span.object_id))
      .flatMap((span) => span.locations_nm),
  );
  const focus =
    overlay === 'bridges'
      ? bridgePoints
      : overlay === 'copper'
        ? branch.length
          ? branch
          : sides.flatMap((s) => s.modified.flatMap(endpoints))
        : sides.flatMap((s) =>
            [...s.visibleGaps, ...(overlay === 'all' ? [] : s.visibleBreaks)].flatMap(
              (span) => span.locations_nm,
            ),
          );
  const limited = sides.some((s) => s.gaps.limited || s.uncoupled.limited);
  const full = [...bridgePoints, ...sides.flatMap((s) => s.objects.flatMap(endpoints))];
  if (!full.length) return null;
  const viewBox = frame(zoom && focus.length ? focus : full);
  const area = branch.length ? t('变动支路', 'Changed branches') : t('改动区域', 'Changed area');
  const copper = overlay === 'copper';
  const hasOverlay =
    regions.length ||
    kinds.size ||
    bridges.length ||
    sides.some((s) => s.uncoupled.spans.length || s.gaps.spans.length);
  const details = [
    t(
      '两图以同一比例叠加各铜层的走线中心线和过孔。',
      'Both panels show trace centerlines and vias across copper layers at the same scale.',
    ),
    zoom &&
      focus.length &&
      t(
        '仅显示选定区域，切换至完整差分对可查看全部铜线。',
        'Only the selected area is in view. Switch to the full pair for all traces.',
      ),
  ]
    .filter(Boolean)
    .join(' ');
  const moved = changes.filter((c) => c.before?.type === 'footprint').length;
  const added = changes.filter((c) => !c.before).length;
  const removed = changes.filter((c) => !c.after).length;
  return (
    <div className="dt-pair-preview">
      <div className="dt-route-head">
        {chooser}
        <div className="dt-pair-controls">
          <span title={details}>{t('同一视口', 'Same viewport')}</span>
          {!!focus.length && frame(focus) !== frame(full) && (
            <button
              type="button"
              aria-pressed={zoom}
              title={copper ? (zoom ? t('完整差分对', 'Full pair') : area) : undefined}
              onClick={() => setZoom(!zoom)}
            >
              {copper
                ? zoom
                  ? area
                  : t('完整差分对', 'Full pair')
                : zoom
                  ? t('完整差分对', 'Full pair')
                  : overlay === 'all'
                    ? t('放大参考缺口', 'Zoom to reference gaps')
                    : t('放大高亮区域', 'Zoom to highlights')}
              <span aria-hidden="true">↔</span>
            </button>
          )}
          {hasOverlay ? (
            <select
              aria-label={t('高亮', 'Highlight')}
              value={overlay}
              onChange={(event) => {
                setOverlay(event.target.value as Overlay);
                setZoom(event.target.value === 'copper');
              }}
            >
              <option value="copper">{t('各铜层叠加', 'All copper')}</option>
              <option value="all">{t('全部区段', 'All spans')}</option>
              {regions.map((r) => (
                <option value={r} key={r}>
                  {t('未耦合', 'Uncoupled')} · {regionLabel(r)}
                </option>
              ))}
              {[...kinds].map((k) => (
                <option key={k} value={k}>
                  {gapLabel(k)}
                </option>
              ))}
              {!!bridges.length && (
                <option value="bridges">
                  {t('换层与参考孔', 'Transitions and reference holes')}
                </option>
              )}
            </select>
          ) : (
            <span>{t('各铜层叠加', 'All copper')}</span>
          )}
        </div>
      </div>
      <div className="proposal-plots">
        {sides.map(
          ({
            side,
            skew,
            objects,
            lands,
            uncoupled,
            gaps,
            visibleBreaks,
            visibleGaps,
            transitions,
          }) => {
            const title =
              side === 'before'
                ? t('原板差分对', 'Baseline pair')
                : t('候选差分对', 'Candidate pair');
            return (
              <figure key={side}>
                <figcaption>
                  <strong>{side === 'before' ? t('原板', 'Original') : candidateId}</strong>
                  {copper && skew && (
                    <span
                      className={skew.met ? 'dt-skew-met' : undefined}
                      title={t(
                        '当前差分对各工况的最大仿真偏斜',
                        'Maximum simulated skew across cases for this pair',
                      )}
                    >
                      {skew.inferred && t('预检 · ', 'Screening · ')}
                      {skew.value > 0 && skew.value < 0.0005
                        ? skew.value.toPrecision(3)
                        : skew.value.toFixed(3)}{' '}
                      ps
                    </span>
                  )}
                  {overlay === 'all' ? (
                    <span>
                      {t('未耦合区段', 'Uncoupled spans')} {uncoupled.count ?? '—'} ·{' '}
                      {t('参考缺口区段', 'Reference gaps')} {gaps.count ?? '—'}
                    </span>
                  ) : overlay === 'bridges' ? (
                    <span>
                      {t('换层点', 'Transitions')} {transitions.length}
                    </span>
                  ) : (
                    !copper && (
                      <span>
                        {t('高亮区段', 'Highlighted spans')}{' '}
                        {visibleBreaks.length + visibleGaps.length}
                      </span>
                    )
                  )}
                </figcaption>
                <svg viewBox={viewBox} role="img" aria-label={title}>
                  <desc>{details}</desc>
                  {lands.map((o) => (
                    <Land key={o.id} pad={o} />
                  ))}
                  {objects.map((o) => (
                    <g data-leg={names.indexOf(o.net!)} key={o.id}>
                      <title>
                        {o.net} · {o.layer}
                        {o.width && ' · ' + pairValue(o.width) + ' mm'}
                      </title>
                      {o.type === 'via' ? (
                        <>
                          <circle cx={o.x} cy={-o.y} r={(o.diameter ?? 500000) / 2} />
                          <circle
                            className="dt-via-center"
                            cx={o.x}
                            cy={-o.y}
                            r={(o.diameter ?? 500000) * 0.09}
                          />
                        </>
                      ) : (
                        <line x1={o.x} y1={-o.y} x2={o.x2} y2={-o.y2!} />
                      )}
                    </g>
                  ))}
                  {highlight(visibleGaps, 'dt-gap')}
                  {highlight(visibleBreaks, 'dt-uncoupled')}
                  {overlay === 'bridges' &&
                    transitions.map((v, i) => <Bridge key={i} transition={v} />)}
                </svg>
              </figure>
            );
          },
        )}
      </div>
      <div className="dt-pair-key">
        {names.map((name, i) => (
          <b key={name} data-leg={i}>
            {name}
          </b>
        ))}
        {copper ? (
          <small>
            {t(`新增 ${added}`, `${added} added`)}　/　{t(`移除 ${removed}`, `${removed} removed`)}
            {'　/　'}
            {moved
              ? t(`移动 ${moved} 个器件`, `${moved} parts moved`)
              : t('器件位置不变', 'No parts moved')}
          </small>
        ) : overlay === 'bridges' ? (
          [...new Set(bridges.map((v) => v.status))].map((status) => (
            <span key={status} data-bridge={status}>
              {bridgeStatus(status)}
            </span>
          ))
        ) : (
          <>
            {sides.some((s) => s.visibleBreaks.length) && (
              <span className="dt-uncoupled">{t('未耦合', 'Uncoupled')}</span>
            )}
            {sides.some((s) => s.visibleGaps.length) && (
              <span className="dt-gap">{t('参考铜缺口', 'Reference gap')}</span>
            )}
          </>
        )}
      </div>
      {(!copper || (branch.length > 0 && limited)) && (
        <p className="dt-route-note">
          {!copper &&
            t(
              '各铜层叠加，区段数与警告条数分别统计。',
              'All layers are shown together. Span counts and warning counts differ.',
            )}
          {overlay === 'bridges' &&
            t(
              '虚线为信号孔与参考孔的中心距，实际回流路径需另行验证。',
              'Dashes indicate center distances to reference holes. Verify the electrical return path separately.',
            )}
          {overlay === 'mixed' &&
            t(
              '混合缺口同时含过孔避空和平面缺口。',
              'Mixed spans contain both via clearance and a plane gap.',
            )}
          {limited &&
            t('仅标出每网每类的前 64 段。', 'Only the first 64 spans per type and net are shown.')}
        </p>
      )}
    </div>
  );
}
