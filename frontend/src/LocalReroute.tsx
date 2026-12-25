import { isCopper } from './stackup';
import { svgPadPoints } from './padPolygon';
import { useRef, useState } from 'react';
import { request } from './bridge';
import { markHistoryEdit } from './HistoryRecorderData';
import { t } from './i18n';
import { MM, type Doc, type Diagnostic, type Obj } from './model';
import { copperLayer, onCopperLayer, type RouteStyle } from './routing';
import { lengthText, parseLength, unitName } from './preferences';
import { Diagnostics, Dialog, Icon } from './shared';
import './LocalReroute.css';

export type Replacement = { track: Obj; dx: number; dy: number; revision: number; document_id: string };
type Candidate = {
  routed: boolean;
  committed: boolean;
  document_id: string;
  revision: number;
  segments: Obj[];
  diagnostics: Diagnostic[];
  trial_fingerprint: string;
};
type Props = {
  doc: Doc;
  target: Replacement;
  style: RouteStyle;
  close: () => void;
  refresh: () => Promise<unknown>;
  notify: (s: string) => void;
  select: (ids: string[]) => void;
};

export function replaceable(o?: Obj): o is Obj {
  return !!(
    o &&
    o.type === 'track' &&
    o.net &&
    o.x2 != null &&
    o.y2 != null &&
    !o.locked &&
    !o.pts &&
    o.mid_x == null &&
    isCopper(o.layer ?? '')
  );
}

function LocalDrawing({
  doc,
  track,
  dx,
  dy,
  segments,
}: {
  doc: Doc;
  track: Obj;
  dx: number;
  dy: number;
  segments: Obj[];
}) {
  const layer = track.layer!;
  const x = Math.round((track.x + track.x2!) / 2) + dx;
  const y = Math.round((track.y + track.y2!) / 2) + dy;
  const points = [track, ...segments];
  const xs = points.flatMap((o) => [o.x, o.x2 ?? o.x]).concat(x);
  const ys = points.flatMap((o) => [o.y, o.y2 ?? o.y]).concat(y);
  const left = Math.min(...xs),
    right = Math.max(...xs),
    top = Math.max(...ys),
    bottom = Math.min(...ys);
  const margin = Math.max(MM, (right - left) * 0.12, (top - bottom) * 0.12, track.width ?? 0);
  const view = [left - margin, -top - margin, right - left + margin * 2, top - bottom + margin * 2];
  const line = (o: Obj, color: string) => (
    <line
      key={o.id}
      x1={o.x}
      x2={o.x2}
      y1={-o.y}
      y2={-(o.y2 ?? o.y)}
      strokeWidth={o.width ?? 250000}
      stroke={color}
      strokeLinecap="round"
    />
  );
  return (
    <svg
      className="reroute-map"
      viewBox={view.join(' ')}
      role="img"
      aria-label={t('当前走线与候选路径', 'Existing and candidate traces')}
    >
      {doc.data.objects.map((o) => {
        if (o === track || !onCopperLayer(o, layer) || !['track', 'via', 'pad'].includes(o.type)) return;
        const color = o.net === track.net ? '#617cab' : '#99584b';
        if (o.type === 'track' && o.x2 != null) return line(o, color);
        if (o.shape === 'polygon')
          return (
            <polygon
              key={o.id}
              points={svgPadPoints(o.polygon_nm)}
              transform={`translate(${o.x} ${-o.y}) rotate(${-(o.rotation ?? 0)})`}
              fill={color}
            />
          );
        const w = o.w ?? o.diameter ?? 0,
          h = o.h ?? w;
        return (
          <rect
            key={o.id}
            x={o.x - w / 2}
            y={-o.y - h / 2}
            width={w}
            height={h}
            transform={'rotate(' + -(o.rotation || 0) + ' ' + o.x + ' ' + -o.y + ')'}
            fill={color}
            rx={o.type === 'via' || o.shape === 'circle' || o.shape === 'oval' ? Math.min(w, h) / 2 : 0}
          />
        );
      })}
      {line(track, '#ffca79')}
      {segments.map((o) => line(o, '#64e3ce'))}
      <circle
        cx={x}
        cy={-y}
        r={margin * 0.12}
        fill="none"
        stroke="white"
        vectorEffect="non-scaling-stroke"
        strokeWidth={1.5}
      />
    </svg>
  );
}

export function LocalReroute({ doc, target, style, close, refresh, select, notify }: Props) {
  const { track, document_id, revision } = target;
  const unit = unitName();
  const [dx, setX] = useState(lengthText(target.dx));
  const [dy, setY] = useState(lengthText(target.dy));
  const [reply, setReply] = useState<Candidate>();
  const [error, setError] = useState('');
  const [busy, setBusy] = useState<'preview' | 'apply'>();
  const [confirmed, confirm] = useState(false);
  const [published, publish] = useState(false);
  const running = useRef(false);
  const x = parseLength(dx),
    y = parseLength(dy);
  const valid = x != null && y != null && (x !== 0 || y !== 0);
  const stale = doc.id !== document_id || doc.revision !== revision || published;
  const canApply = !!(reply?.routed && reply.trial_fingerprint && reply.segments?.length);
  function reset() {
    setReply(undefined);
    setError('');
    confirm(false);
  }
  async function run(apply = false) {
    if (stale || !valid || running.current || (apply && (!canApply || !confirmed))) return;
    running.current = true;
    setBusy(apply ? 'apply' : 'preview');
    setError('');
    if (!apply) reset();
    try {
      const res = await request<Candidate>('board.reroute_track', {
        document_id,
        expected_revision: revision,
        id: track.id,
        dx: x,
        dy: y,
        style,
        preview: !apply,
        ...(apply && { expected_fingerprint: reply?.trial_fingerprint }),
      });
      if (res.document_id !== document_id || (!res.committed && res.revision !== revision))
        throw Error(t('原板已改变，请重新选择走线。', 'Board changed. Select the trace again.'));
      if (res.committed) {
        publish(true);
        markHistoryEdit(document_id, res.revision, 'board.reroute_track');
        await refresh();
        select(res.segments.map((o) => o.id));
        notify(t('已替换走线，可整组撤销', 'Trace replaced in a single undo step'));
        close();
      } else {
        setReply(res);
        confirm(false);
        if (apply) setError(t('没有提交改动，请检查预览。', 'No changes committed. Check the preview.'));
      }
    } catch (e) {
      setError(String(e));
      confirm(false);
      setReply(undefined);
    } finally {
      running.current = false;
      setBusy(undefined);
    }
  }
  return (
    <Dialog
      wide
      title={t('局部重布', 'Local reroute')}
      close={() => {
        if (busy !== 'apply') close();
      }}
    >
      <div className="dialog-body reroute-dialog">
        <div className="reroute-view">
          <LocalDrawing
            doc={doc}
            track={track}
            dx={x ?? 0}
            dy={y ?? 0}
            segments={reply?.routed ? reply.segments : []}
          />
          <small>
            {t(
              '黄色为原线，绿色为候选线，白圈为必经点。图中仅显示同层走线、焊盘与过孔。',
              'Gold is the original. Green shows replacement traces. The white ring marks the waypoint. Only same-layer traces, pads and vias are shown.',
            )}
          </small>
        </div>
        <fieldset disabled={!!busy || stale} onChange={reset}>
          <b>
            {track.net} · {track.id} · {copperLayer(track.layer!)} · {lengthText(track.width ?? 250000)}{' '}
            {unit}
          </b>
          <p>
            {t(
              '保留这段直线的两个端点。偏移量以原中点为基准。通过必经点重新寻路后，请核对路径并确认替换。',
              'Both endpoints stay fixed. Offset the waypoint from the original midpoint, then inspect the new path before replacing the segment.',
            )}
          </p>
          <label>
            ΔX ({unit})<input value={dx} inputMode="decimal" onChange={(e) => setX(e.target.value)} />
          </label>
          <label>
            ΔY ({unit})<input value={dy} inputMode="decimal" onChange={(e) => setY(e.target.value)} />
          </label>
          {!valid && <small>{t('请设置非零位移', 'Enter a non-zero displacement')}</small>}
          {reply && (
            <b role="status">
              {reply.routed
                ? t('新线段', 'New segments') + ' · ' + reply.segments.length
                : t('当前方案不可布通', 'No route for this waypoint')}
            </b>
          )}
          {!!reply?.diagnostics.length && <Diagnostics items={reply.diagnostics} />}
          {confirmed && (
            <strong>
              {t(
                '将原线替换为上图的候选走线，可整组撤销。',
                'Replace the original with this candidate in a single undo step.',
              )}
            </strong>
          )}
        </fieldset>
        {(error || stale) && (
          <p role="alert">
            {error || t('板图已更改，请重新选择走线。', 'Board changed. Select the trace again.')}
          </p>
        )}
      </div>
      <footer>
        <button disabled={busy === 'apply'} onClick={close}>
          {t('取消', 'Cancel')}
        </button>
        <button disabled={!!busy || !valid || stale} onClick={() => run()}>
          <Icon name="ui/route" />
          {busy === 'preview' ? t('正在预检…', 'Checking…') : t('预检路径', 'Preview route')}
        </button>
        <button
          className="primary"
          disabled={!!busy || !canApply || stale}
          onClick={() => (confirmed ? run(true) : confirm(true))}
        >
          {confirmed ? t('确认替换', 'Confirm replacement') : t('替换原线', 'Replace trace')}
        </button>
      </footer>
    </Dialog>
  );
}
