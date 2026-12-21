import { copperNames } from './stackup';
import { useEffect, useMemo, useState } from 'react';
import { request } from './bridge';
import { t } from './i18n';
import { MM, type Doc, type Obj } from './model';
import { copperLayer } from './routing';
import { rulesOf, type Draft, type Layer } from './boardRules';
import { parseMm, widthText, type Review, type Trial, type WidthPath } from './widthPolicy';
import { Diagnostics, Icon } from './shared';

type Shift = { key: string; dx: string; dy: string };
type Vertex = { x: number; y: number; layer: string };
type Props = {
  doc: Doc;
  draft: Draft;
  dirty: boolean;
  busy: boolean;
  setBusy: (b: boolean) => void;
  selected: string[];
  pick?: (ids: string[]) => void;
  optimize?: (net: string) => void;
  update: (d: Draft) => void;
  committed: (revision: number) => Promise<void>;
  fail: (s: string) => void;
};
type Tab = 'distribution' | 'path' | 'trial' | 'compare';
const colors = ['#62d6e4', '#ffc267', '#c3a6fa', '#ff9b91', '#8fb3ee', '#5fe1b3'];
const coordinates = ([x, y]: number[]) => widthText(x) + ', ' + widthText(y);
function scopeOf(report: Review, tracks: Obj[], layer: Layer | '') {
  if (!layer) return report;
  const ids = new Set(tracks.map((o) => o.id));
  return {
    ...report,
    paths: report.paths.filter((p) => p.layer === layer),
    widths: report.widths.filter((w) => w.object_ids.some((id) => ids.has(id))),
  };
}
const totalChanges = (report: Review) => report.paths.reduce((sum, p) => sum + p.changes, 0);
const totalBends = (report: Review) => report.paths.reduce((sum, p) => sum + p.bends, 0);
function walkVertices(tracks: Obj[]) {
  const vertices = new Map<string, Vertex>();
  const counts = new Map<string, number>();
  for (const o of tracks) {
    const layer = copperLayer(o.layer ?? 'F.Cu');
    if (o.x2 == null || o.y2 == null) continue;
    for (const [x, y] of [
      [o.x, o.y],
      [o.x2, o.y2],
    ]) {
      const key = [layer, x, y].join('/');
      counts.set(key, (counts.get(key) ?? 0) + 1);
      if (o.locked || o.mid_x != null || o.pts) continue;
      vertices.set(key, { x, y, layer });
    }
  }
  return new Map([...vertices].filter(([k]) => counts.get(k) === 2));
}
function movesFor(shifts: Shift[], vertices: Map<string, Vertex>) {
  return shifts.map((s) => {
    const point = vertices.get(s.key);
    const dx = parseMm(s.dx, true),
      dy = parseMm(s.dy, true);
    if (!point || dx == null || dy == null || (!dx && !dy))
      throw Error(t('选择折点并输入非零的补偿位移', 'Choose a vertex and enter a non-zero displacement'));
    return { ...point, new_x: point.x + dx, new_y: point.y + dy };
  });
}
type Adjustment = Vertex & { new_x: number; new_y: number };
function WidthDrawing({
  tracks,
  review,
  highlight,
  onClick,
  moves = [],
  comparison,
}: {
  comparison?: { maxWidth: number; points: Adjustment[]; colors: number[] };
  tracks: Obj[];
  review: Review;
  highlight: string[];
  onClick?: (id: string) => void;
  moves?: Adjustment[];
}) {
  // Use the real centerlines, including the trial topology and per-segment widths.
  const byId = new Map(
    review.widths.flatMap((w, i) =>
      w.object_ids.map(
        (id) =>
          [
            id,
            { ...w, color: colors[(comparison ? comparison.colors.indexOf(w.width_nm) : i) % colors.length] },
          ] as const,
      ),
    ),
  );
  const shifted = new Map(moves.map((m) => [[m.layer, m.x, m.y].join('/'), m]));
  const active = new Set(highlight);
  const scene = tracks.flatMap((o) => {
    const w = byId.get(o.id);
    if (!w || o.x2 == null || o.y2 == null) return [];
    const points = (
      o.pts?.length
        ? o.pts
        : [
            [o.x, o.y],
            [o.x2, o.y2],
          ]
    ).map(([x, y]) => {
      const moved = shifted.get([copperLayer(o.layer || 'F.Cu'), x, y].join('/'));
      return [moved?.new_x ?? x, -(moved?.new_y ?? y)];
    });
    return [{ id: o.id, w, points }];
  });
  if (!scene.length) return null;
  let left = Infinity,
    right = -Infinity,
    top = Infinity,
    bottom = -Infinity;
  const include = (x: number, y: number, r: number) => {
    left = Math.min(x - r, left);
    right = Math.max(x + r, right);
    top = Math.min(y - r, top);
    bottom = Math.max(y + r, bottom);
  };
  for (const { points, w } of scene)
    for (const [x, y] of points) include(x, y, (comparison?.maxWidth ?? w.width_nm) / 2);
  // Share the extent and the color key across both drawings. The viewport
  // includes both positions of every moved vertex in either panel.
  if (comparison)
    for (const point of comparison.points) {
      include(point.x, -point.y, comparison.maxWidth / 2);
      include(point.new_x, -point.new_y, comparison.maxWidth / 2);
    }
  const pad = Math.max(0.08 * (right - left), 0.08 * (bottom - top), 1);
  scene.sort((a, b) => Number(active.has(a.id)) - Number(active.has(b.id)));
  return (
    <svg
      className="width-drawing"
      viewBox={[left - pad, top - pad, right - left + pad * 2, bottom - top + pad * 2].join(' ')}
      role="img"
      aria-label={t('按线宽着色的实际走线', 'Actual traces by width')}
    >
      {scene.map(({ id, w, points }) => (
        <polyline
          key={id}
          points={points.map((p) => p.join(',')).join(' ')}
          stroke={w.color}
          strokeWidth={w.width_nm}
          strokeLinejoin="round"
          strokeLinecap="round"
          fill="none"
          opacity={active.size && !active.has(id) ? 0.16 : 1}
          style={{ cursor: onClick ? 'pointer' : 'default' }}
          onClick={() => onClick?.(id)}
        >
          <title>
            {id} · {widthText(w.width_nm)} mm
          </title>
        </polyline>
      ))}
    </svg>
  );
}
function PathBar({
  path,
  report,
  run,
  change,
}: {
  path: WidthPath;
  report: Review;
  run: number;
  change: (i: number) => void;
}) {
  return (
    <div className="width-path-bar">
      {path.runs.map((r, i) => {
        const color = colors[report.widths.findIndex((s) => s.width_nm === r.width_nm) % colors.length];
        const title = widthText(r.width_nm) + ' × ' + widthText(r.length_nm) + ' mm';
        return (
          <button
            key={i}
            title={title}
            aria-label={title}
            aria-pressed={i === run}
            onClick={() => change(i)}
            style={{
              flexGrow: r.length_nm,
              background: color,
              height: Math.max(10, (42 * r.width_nm) / (report.widths.at(-1)?.width_nm || 1)),
            }}
          >
            {r.length_nm / path.length_nm > 0.14 ? widthText(r.width_nm) : ''}
          </button>
        );
      })}
    </div>
  );
}

export function WidthReview({
  doc,
  draft,
  dirty,
  selected,
  busy,
  setBusy,
  pick,
  update,
  committed,
  optimize,
  fail,
}: Props) {
  const copper = useMemo(() => doc.data.objects.filter((o) => o.type === 'track' && o.net), [doc.data]);
  const nets = useMemo(() => [...new Set(copper.map((o) => o.net!))].sort(), [copper]);
  const [net, setNet] = useState(() => copper.find((o) => selected.includes(o.id))?.net || nets[0] || '');
  const [tab, setTab] = useState<Tab>('distribution');
  const [review, setReview] = useState<Review>();
  const [message, setMessage] = useState('');
  const [width, setWidth] = useState<number>();
  const [pathIndex, setPath] = useState(0);
  const [run, setRun] = useState(-1);
  const [layer, setLayer] = useState<Layer | ''>('');
  const [pickedOnly, setPickedOnly] = useState(() => copper.some((o) => selected.includes(o.id)));
  const [widenOnly, setWidenOnly] = useState(true);
  const [target, setTarget] = useState('');
  const [shifts, setShifts] = useState<Shift[]>([]);
  const [trial, setTrial] = useState<{ input: string; result: Trial }>();
  const [confirm, ask] = useState(false);
  const tracks = useMemo(() => copper.filter((o) => o.net === net), [copper, net]);
  const filtered = useMemo(
    () => tracks.filter((o) => !layer || copperLayer(o.layer || 'F.Cu') === layer),
    [tracks, layer],
  );
  const vertices = useMemo(() => walkVertices(filtered), [filtered]);
  const ids = useMemo(
    () => filtered.filter((o) => selected.includes(o.id)).map((o) => o.id),
    [filtered, selected],
  );
  const query = JSON.stringify([
    doc.id,
    doc.revision,
    draft,
    net,
    layer,
    pickedOnly ? ids : null,
    widenOnly,
    target,
    shifts,
  ]);
  const result = trial?.input === query ? trial.result : undefined;
  const path = review?.paths[pathIndex];
  const widthRow = review?.widths.find((w) => w.width_nm === width);
  const drawIds = tab === 'path' ? (path?.runs[run]?.object_ids ?? path?.object_ids) : widthRow?.object_ids;
  const floor = parseMm(target);
  const defaultScope = t('线宽下限', 'Width floor') + ' · ' + net + ' / ' + (layer || '*');
  const addFloor = () => {
    if (!floor) return;
    const scopes = draft.scopes ?? [];
    const name = defaultScope;
    const row = {
      name,
      nets: net,
      priority: String(Math.max(0, ...scopes.map((o) => Number(o.priority) || 0)) + 10),
      enabled: true,
      layer: layer || undefined,
      min_track_width: String(floor / MM),
      preferred_track_width: String(floor / MM),
    };
    if (scopes.some((s) => s.name === name)) {
      fail(t('已有同名作用域，请在作用域页编辑', 'A scope with that name exists. Edit it in Scopes.'));
      return;
    }
    update({ scopes: [...scopes, row] });
  };
  useEffect(() => {
    setReview(undefined);
    setMessage('');
    setPath(0);
    setRun(-1);
    setWidth(undefined);
    setTrial(undefined);
    ask(false);
    setShifts([]);
    if (!net) return;
    let active = true;
    request<Review>('board.width_review', { document_id: doc.id, expected_revision: doc.revision, net })
      .then((v) => {
        if (active && v.net === net && v.document_id === doc.id && v.revision === doc.revision) setReview(v);
      })
      .catch((e) => {
        if (active) setMessage(String(e));
      });
    return () => {
      active = false;
    };
  }, [doc.id, doc.revision, net]);
  useEffect(() => {
    ask(false);
  }, [query]);
  const before = result && scopeOf(result.before, filtered, layer);
  const after = result && scopeOf(result.after, filtered, layer);
  const values = Array.from(
    new Set([...(before?.widths ?? []), ...(after?.widths ?? [])].map((w) => w.width_nm)),
  ).sort((a, b) => a - b);
  if (!nets.length)
    return <p>{t('当前板图没有已分配网络的走线。', 'This board has no tracks with assigned nets.')}</p>;
  let moves: ReturnType<typeof movesFor> = [];
  try {
    moves = movesFor(shifts, vertices);
  } catch {
    /* The action validates incomplete moves before dispatch. */
  }
  const comparison = { colors: values, maxWidth: values.at(-1) ?? 0, points: moves };
  function jumpToPath(id: string) {
    const i = review?.paths.findIndex((p) => p.object_ids.includes(id)) ?? -1;
    if (i >= 0) {
      setPath(i);
      setRun(-1);
      setTab('path');
    }
  }
  async function preview(apply: boolean, onlyRules = false) {
    if (busy || (apply && (!result?.valid || !result.trial_fingerprint || !confirm || doc.read_only))) return;
    fail('');
    setBusy(true);
    if (!apply) {
      setTrial(undefined);
      ask(false);
    }
    try {
      if (!onlyRules && !floor && !shifts.length)
        throw Error(t('请输入目标宽度或添加折点补偿', 'Set a target width or add a vertex adjustment'));
      if (!onlyRules && target.trim() && !floor)
        throw Error(t('线宽必须是正数', 'A positive width is required'));
      if (!onlyRules && pickedOnly && !ids.length)
        throw Error(t('当前层和网络没有选中的走线', 'No selected tracks on this layer and net'));
      const params = {
        document_id: doc.id,
        expected_revision: doc.revision,
        net,
        ...(dirty && { rules: rulesOf(draft) }),
        ...(layer && { layer }),
        preview: !apply,
        ...(apply && { expected_fingerprint: result?.trial_fingerprint }),
        ...(!onlyRules && {
          ...(pickedOnly && { object_ids: ids }),
          ...(floor && { width_nm: floor }),
          widen_only: widenOnly,
          moves: movesFor(shifts, vertices),
        }),
      };
      const r = await request<Trial>('board.width_trial', params);
      if (apply && r.committed) {
        await committed(r.revision);
        return;
      }
      if (r.revision !== doc.revision || r.document_id !== doc.id)
        throw Error(t('文档修订变化，请重新预览', 'Document changed. Preview again.'));
      if (apply) fail(t('未提交改动，请重新预检', 'No changes committed. Run preflight again.'));
      // A rules-only preflight is informational and never authorizes geometry edits.
      setTrial({ input: query, result: r });
      if (!onlyRules) setTab('compare');
    } catch (e) {
      fail(String(e));
    } finally {
      setBusy(false);
    }
  }
  const tabs = [
    ['distribution', t('全网分布', 'Distribution')],
    ['path', t('连续路径', 'Paths')],
    ['trial', t('批量试算', 'Preflight')],
    ['compare', t('方案复查', 'Compare')],
  ] as const;
  return (
    <>
      <div className="rules-toolbar">
        <label>
          {t('复核网络', 'Review net')}
          <select
            value={net}
            onChange={(e) => {
              setNet(e.target.value);
              setTab('distribution');
              setPickedOnly(false);
            }}
          >
            {nets.map((n) => (
              <option key={n}>{n}</option>
            ))}
          </select>
        </label>
        <div className="width-tabs">
          {tabs.map(([id, title]) => (
            <button
              key={id}
              aria-pressed={tab === id}
              disabled={id === 'compare' && !result}
              onClick={() => setTab(id)}
            >
              {title}
            </button>
          ))}
        </div>
      </div>
      {result && ['trial', 'compare'].includes(tab) && (
        <>
          <strong className={result.valid ? '' : 'width-mismatch'} role="status">
            {result.valid
              ? t('几何预检通过', 'Geometry checks passed')
              : t('几何预检未通过', 'Geometry checks failed')}
            　·　
            {result.changed_ids.length} {t('处变更', 'changed')}　/　{result.skipped_ids.length}{' '}
            {t('处保留', 'retained')}
            {result.unconnected_count != null
              ? '　/　' + result.unconnected_count + ' ' + t('未连接', 'unrouted')
              : ''}
          </strong>
          {!result.valid && (
            <small className="width-mismatch">
              {result.diagnostics.filter((issue) => issue.severity === 'error').length}{' '}
              {t('项错误', 'errors')} ·{' '}
              {result.diagnostics.filter((issue) => issue.severity === 'warning').length}{' '}
              {t('项警告', 'warnings')}　
              {t('调整后再次预检。详见下方检查列表。', 'Adjust and run preflight again. See findings below.')}
            </small>
          )}
          {!result.trial_fingerprint && (
            <small role="alert">
              {t(
                '缺少预检指纹，请更新会话并再次试算。',
                'Missing preflight fingerprint. Update the session and run preflight again.',
              )}
            </small>
          )}
        </>
      )}
      {message && <span role="alert">{message}</span>}
      {!message && !review && <p role="status">{t('正在提取相连路径…', 'Reading connected paths…')}</p>}
      {review && tab === 'distribution' && (
        <>
          <div className="width-readout">
            {review.segment_count} {t('段走线', 'tracks')} / {review.widths.length} {t('种线宽', 'widths')} /{' '}
            {review.paths.length} {t('条路径', 'paths')}
          </div>
          <div className="width-columns">
            <WidthDrawing tracks={tracks} review={review} highlight={drawIds ?? []} onClick={jumpToPath} />
            <div className="width-bins">
              {review.widths.map((row, i) => (
                <button
                  key={row.width_nm}
                  aria-pressed={width === row.width_nm}
                  onClick={() => setWidth(width === row.width_nm ? undefined : row.width_nm)}
                >
                  <b>{widthText(row.width_nm)} mm</b>
                  <span>
                    <i
                      style={{
                        background: colors[i % colors.length],
                        width: (100 * row.count) / review.segment_count + '%',
                      }}
                    />
                  </span>
                  <b>{row.count}</b>
                  <small>{widthText(row.length_nm)} mm</small>
                </button>
              ))}
            </div>
          </div>
          <div className="rules-toolbar">
            <small>
              {t(
                '点击色条筛选，点击走线查阅连续路径。',
                'Filter by width or click a trace to inspect its path.',
              )}
            </small>
            {pick && (
              <button onClick={() => pick(drawIds ?? tracks.map((o) => o.id))}>
                {t('在板上选中', 'Select on board')}
              </button>
            )}
          </div>
          {review.diagnostics.length > 0 && <Diagnostics items={review.diagnostics} />}
        </>
      )}
      {review && tab === 'path' && path && (
        <>
          <select
            aria-label={t('连续路径', 'Continuous path')}
            value={pathIndex}
            onChange={(e) => {
              setPath(Number(e.target.value));
              setRun(-1);
            }}
          >
            {review.paths.map((p, i) => (
              <option key={i} value={i}>
                {i + 1} · {p.layer} · {coordinates(p.start)} → {coordinates(p.end)} mm · {p.changes}{' '}
                {t('处变化', 'changes')}
              </option>
            ))}
          </select>
          <div className="width-readout">
            {widthText(path.length_nm)} mm　/　{path.object_ids.length} {t('段', 'tracks')}　/　{path.bends}{' '}
            {t('个拐角', 'bends')}　/　{path.changes} {t('处线宽变化', 'width changes')}
          </div>
          <div className="width-columns">
            <WidthDrawing
              tracks={tracks.filter((o) => path.object_ids.includes(o.id))}
              review={review}
              highlight={drawIds ?? []}
              onClick={(id) => setRun(path.runs.findIndex((r) => r.object_ids.includes(id)))}
            />
            <div className="width-bins">
              {path.runs.map((r, i) => (
                <button key={i} aria-pressed={run === i} onClick={() => setRun(run === i ? -1 : i)}>
                  <b>
                    {i + 1} · {widthText(r.width_nm)} mm
                  </b>
                  <span>
                    {r.object_ids.length} {t('段', 'tracks')}
                  </span>
                  <small>{widthText(r.length_nm)} mm</small>
                </button>
              ))}
            </div>
          </div>
          <PathBar path={path} report={review} run={run} change={(i) => setRun(i === run ? -1 : i)} />
          <div className="rules-toolbar">
            <small>
              {t('横向按中心线长度，厚度表示线宽。', 'Length along centerline. Thickness represents width.')}
            </small>
            {pick && (
              <button onClick={() => pick(drawIds ?? path.object_ids)}>
                {t('选择高亮段', 'Select highlighted')}
              </button>
            )}
          </div>
        </>
      )}
      {tab === 'trial' && review && (
        <>
          <div className="rules-fields">
            <label>
              {t('目标铜层', 'Target layer')}
              <select
                value={layer}
                onChange={(e) => {
                  setLayer(e.target.value as Layer | '');
                  setShifts([]);
                }}
              >
                <option value="">{t('所有铜层', 'All copper layers')}</option>
                {copperNames(doc.data).map(l => <option key={l}>{l}</option>)}
              </select>
            </label>
            <label>
              {t('目标线宽 (mm)', 'Target width (mm)')}
              <input inputMode="decimal" value={target} onChange={(e) => setTarget(e.target.value)} />
            </label>
            <label className="rules-check">
              <input type="checkbox" checked={widenOnly} onChange={(e) => setWidenOnly(e.target.checked)} />
              {t('仅加宽较细走线', 'Widen thinner tracks only')}
            </label>
            <label className="rules-check">
              <input type="checkbox" checked={pickedOnly} onChange={(e) => setPickedOnly(e.target.checked)} />
              {t('仅选中走线', 'Selection only')} · {ids.length}/{filtered.length}
            </label>
          </div>
          <div className="width-entry-row">
            <button disabled={!floor || net.includes(',')} onClick={addFloor}>
              {t('将下限和首选值加入作用域草稿', 'Draft minimum and preferred scope')}
            </button>
            <button disabled={!dirty} onClick={() => preview(false, true)}>
              {t('仅试算规则', 'Preflight rules only')}
            </button>
          </div>
          <p>
            {dirty
              ? t('预检将包含所有未应用的规则草稿。', 'Preflight includes all pending rule edits.')
              : t('使用当前文档规则。', 'Using applied board rules.')}{' '}
            {t(
              '锁定与曲线不改宽，折点补偿会联动同网相邻线段。',
              'Locked and curved traces keep their widths. Bend edits affect adjoining traces on this net.',
            )}
          </p>
          <div className="rules-toolbar">
            <h3>{t('折点补偿', 'Adjust vertices')}</h3>
            <button
              disabled={!vertices.size || shifts.length >= vertices.size || shifts.length >= 128}
              onClick={() => {
                const key = [...vertices.keys()].find((k) => !shifts.some((s) => s.key === k));
                if (key) setShifts([...shifts, { key, dx: '0', dy: '0' }]);
              }}
            >
              <Icon name="ui/plus" />
              {t('添加折点', 'Add vertex')}
            </button>
          </div>
          {shifts.map((s, i) => {
            const patch = (p: Partial<Shift>) =>
              setShifts(shifts.map((item, j) => (i === j ? { ...item, ...p } : item)));
            return (
              <div className="bend-row" key={i}>
                <label>
                  {t('折点', 'Vertex')} {i + 1}
                  <select value={s.key} onChange={(e) => patch({ key: e.target.value })}>
                    {[...vertices].map(([key, p]) => (
                      <option key={key} value={key} disabled={shifts.some((v) => v !== s && v.key === key)}>
                        {p.layer} · {coordinates([p.x, p.y])}
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  ΔX (mm)
                  <input value={s.dx} onChange={(e) => patch({ dx: e.target.value })} />
                </label>
                <label>
                  ΔY (mm)
                  <input value={s.dy} onChange={(e) => patch({ dy: e.target.value })} />
                </label>
                <button onClick={() => setShifts(shifts.filter((_, j) => i !== j))}>
                  {t('移除', 'Remove')}
                </button>
              </div>
            );
          })}
          <div className="rules-toolbar">
            <small>
              {t('试算不写入板图或撤销历史。', 'Preflight leaves the board and undo history intact.')}
            </small>
            <button
              className="primary"
              disabled={!filtered.length || (!target.trim() && !shifts.length)}
              onClick={() => preview(false)}
            >
              {t('预检改线', 'Preflight edits')}
            </button>
          </div>
        </>
      )}
      {result && before && after && tab === 'compare' && (
        <>
          <div className="width-columns width-before-after">
            <div>
              <h3>{t('当前板图', 'Current board')}</h3>
              <WidthDrawing
                tracks={filtered}
                comparison={comparison}
                review={before}
                highlight={result.changed_ids}
              />
            </div>
            <div>
              <h3>{t('候选板图', 'Candidate')}</h3>
              <WidthDrawing
                tracks={filtered}
                comparison={comparison}
                review={after}
                highlight={result.changed_ids}
                moves={moves}
              />
            </div>
          </div>
          <table>
            <thead>
              <tr>
                <th>
                  {t('复核项', 'Metric')} · {layer || t('全网', 'Entire net')}
                </th>
                <th>{t('当前值', 'Before')}</th>
                <th>{t('试算值', 'Candidate')}</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>{t('最小线宽', 'Minimum')} · mm</td>
                {[before, after].map((r, i) => (
                  <td key={i}>{widthText(r.widths[0]?.width_nm)}</td>
                ))}
              </tr>
              <tr>
                <td>{t('宽度变化', 'Transitions')}</td>
                <td>{totalChanges(before)}</td>
                <td>{totalChanges(after)}</td>
              </tr>
              <tr>
                <td>{t('拐角', 'Bends')}</td>
                <td>{totalBends(before)}</td>
                <td>{totalBends(after)}</td>
              </tr>
            </tbody>
          </table>
          <div className="rules-toolbar">
            <button onClick={() => setTab('trial')}>{t('返回调整', 'Adjust edits')}</button>
            <button
              disabled={
                !result.valid ||
                !result.trial_fingerprint ||
                doc.read_only ||
                !result.changed_ids.length ||
                busy
              }
              onClick={() => {
                if (!confirm) {
                  ask(true);
                  return;
                }
                void preview(true);
              }}
            >
              {confirm
                ? t('确认提交几何修改', 'Confirm geometry edits')
                : t('应用几何修改', 'Apply geometry edits')}
            </button>
          </div>
          {confirm && (
            <strong>
              {t(
                '本次提交将一并应用规则草稿与改线，可整组撤销。供电和温升仍需重新求解。',
                'Commit pending rules and edits together in one undo step. Recalculate power and temperature separately.',
              )}
            </strong>
          )}
          <p>
            {t(
              '本页只校验几何与连通性。供电优化需在仿真页验证相同工况的压降与温升。',
              'Checks geometry and connectivity only. Use the simulator to verify drop and temperature under comparable loads.',
            )}
          </p>
          {optimize && (
            <button onClick={() => optimize(net)}>
              {t('前往当前板供电优化', 'Optimize current board power')}
            </button>
          )}
        </>
      )}
      {result && ['trial', 'compare'].includes(tab) && (
        <>
          {!!result.skipped_ids.length && (
            <details>
              <summary>{t('查看保留原因', 'Why traces were retained')}</summary>
              <ul>
                {tracks
                  .filter((o) => result.skipped_ids.includes(o.id))
                  .map((o) => (
                    <li key={o.id}>
                      {o.id} · {widthText(o.width)} mm ·{' '}
                      {o.locked
                        ? t('已锁定', 'Locked')
                        : o.mid_x != null || o.pts
                          ? t('曲线或折线', 'Arc or polyline')
                          : t('已满足目标', 'Already meets target')}
                    </li>
                  ))}
              </ul>
            </details>
          )}
          <Diagnostics
            items={result.diagnostics.map((d) => {
              if (d.actual_nm == null || d.required_nm == null) return d;
              const delta = d.actual_nm - d.required_nm;
              return {
                ...d,
                message:
                  d.message +
                  ' · ' +
                  t('实测 / 规则', 'Actual / limit') +
                  ' ' +
                  widthText(d.actual_nm) +
                  ' / ' +
                  widthText(d.required_nm) +
                  ' mm · Δ ' +
                  widthText(delta) +
                  ' mm',
              };
            })}
          />
        </>
      )}
    </>
  );
}
