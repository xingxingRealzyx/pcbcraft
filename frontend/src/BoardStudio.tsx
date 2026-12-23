import { useEffect, useRef, useState } from 'react';
import type { Doc } from './model';
import { defaults, scene, type Scene, type Settings, type Report, type View } from './studio/scene';
import { recordingFormat, save } from './studio/media';
import { blackSilk, finishes } from './studio/substrate';
import { readFinish, writeFinish, finishName } from './studio/finish';
import { t } from './i18n';
import './BoardStudio.css';

const cameras: [View, () => string][] = [
  ['iso', () => t('等轴', 'Isometric')],
  ['top', () => t('顶面', 'Top')],
  ['bottom', () => t('底面', 'Bottom')],
  ['reverse', () => t('背面斜视', 'Rear')],
  ['side', () => t('侧面', 'Side')],
];
const visibility = [
  ['components', () => t('元件', 'Parts')],
  ['estimates', () => t('估算外形', 'Estimated bodies')],
  ['silk', () => t('丝印', 'Silkscreen')],
  ['mask', () => t('阻焊', 'Solder mask')],
] as const;
const modelTypes = {
  step: () => 'STEP',
  parametric: () => t('参数化', 'Parametric'),
  bounds: () => t('包围盒', 'Bounding box'),
};
const mm = (v: number) => Number(v.toFixed(3)) + ' mm';
type Output = 'png' | 'glb' | 'video' | 'json';

export default function BoardStudio({
  doc,
  onClose,
  openManufacturing,
}: {
  doc: Doc;
  onClose: () => void;
  openManufacturing?: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const app = useRef<Scene | null>(null);
  const [report, setReport] = useState<Report | null>(null);
  const [settings, setSettings] = useState<Settings>(() => ({
    ...defaults,
    finish: readFinish(doc),
  }));
  const [view, setView] = useState<View>('iso');
  const [busy, setBusy] = useState<Output | null>(null);
  const [status, setStatus] = useState('');
  const [error, setError] = useState('');
  const [progress, setProgress] = useState(0);
  const [filter, setFilter] = useState('');
  const [source] = useState(doc);
  const stale = source.id !== doc.id || source.revision !== doc.revision;
  const unavailable = !!busy || !report || stale;
  const video = recordingFormat();

  useEffect(() => {
    const el = dialog.current!;
    el.showModal();
    let alive = true;
    function fail(e: unknown) {
      if (alive) setError(e instanceof Error ? e.message : String(e));
    }
    const id = requestAnimationFrame(() => {
      try {
        app.current = scene(source, canvas.current!, { ...defaults, finish: readFinish(source) });
        app.current.ready.then((data) => {
          if (alive) setReport(data);
        }, fail);
      } catch (e) {
        fail(e);
      }
    });
    return () => {
      alive = false;
      cancelAnimationFrame(id);
      app.current?.dispose();
      app.current = null;
      el.close();
    };
  }, [source]);
  useEffect(() => {
    app.current?.update(settings);
  }, [settings]);

  async function output(kind: Output) {
    const studio = app.current;
    if (unavailable || !studio || !report) return;
    setBusy(kind);
    setStatus('');
    setProgress(0);
    try {
      const blob =
        kind === 'json'
          ? new Blob(
              [
                JSON.stringify(
                  {
                    format: 'pcbcraft.assembly/1',
                    ...report,
                    contact_method: 'rotated_bounding_boxes',
                  },
                  null,
                  2,
                ),
              ],
              { type: 'application/json' },
            )
          : await studio.output(kind, setProgress);
      if (app.current !== studio) return;
      const ext = kind !== 'video' ? kind : blob.type.startsWith('video/mp4') ? 'mp4' : 'webm';
      const name = kind === 'json' ? source.name + '_assembly.json' : source.name;
      setStatus(await save(blob, name, ext));
    } catch (e) {
      setStatus(t('导出失败 · ', 'Export failed ·') + String(e));
    } finally {
      setBusy(null);
    }
  }
  const steps = report?.parts.filter((v) => v.kind === 'step').length ?? 0;
  const estimates = report?.parts.filter((v) => v.kind === 'parametric').length ?? 0;
  const total = report?.parts.length ?? 0;
  const parts = report?.parts.filter((part) =>
    part.ref.toUpperCase().includes(filter.trim().toUpperCase()),
  );
  return (
    <dialog
      className="board-studio"
      ref={dialog}
      aria-label={t('整板三维预览', '3D board preview')}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      <div className="studio-shell">
        <header>
          <span className="studio-cube" aria-hidden="true">
            <svg
              width="20"
              height="20"
              viewBox="0 0 22 22"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.5"
              strokeLinejoin="round"
            >
              <path d="M2 6 11 1 20 6V16L11 21 2 16Z M2 6 11 11 20 6 M11 11V21" />
            </svg>
          </span>
          <strong>{t('整板三维预览', '3D board preview')}</strong>
          <span className="studio-name">
            {source.name} · R{source.revision}
            {source.dirty && ' *'}
          </span>
          {openManufacturing && (
            <button type="button" disabled={!!busy} onClick={openManufacturing}>
              {t('制造与交付', 'Manufacturing')}
            </button>
          )}
          <button
            type="button"
            onClick={onClose}
            aria-label={t('关闭三维预览', 'Close 3D preview')}
          >
            {t('关闭', 'Close')} <kbd>Esc</kbd>
          </button>
        </header>
        <section className="studio-view">
          <canvas
            ref={canvas}
            aria-label={t('PCB 三维装配体', '3D PCB assembly')}
            data-ready={!!report}
          />
          <div className="studio-cameras">
            {cameras.map(([v, label]) => (
              <button
                type="button"
                disabled={unavailable}
                key={v}
                aria-pressed={view === v}
                onClick={() => {
                  setView(v);
                  app.current?.view(v);
                }}
              >
                {label()}
              </button>
            ))}
          </div>
          {(error || stale || !report) && (
            <div className="studio-overlay" role="status">
              {error ||
                (stale
                  ? t(
                      '文档版本已变化，请关闭后重新打开。',
                      'The document has changed. Close and reopen this view.',
                    )
                  : t('正在生成板体与装配模型…', 'Building the board and assembly…'))}
            </div>
          )}
          {report && (
            <div className="studio-readout">
              <span>
                {mm(report.width)} × {mm(report.height)} {t('· 板厚', '· thickness')}{' '}
                {mm(report.thickness)} · {report.drills} {t('孔', 'holes')}
              </span>
              <span>
                {t(
                  '拖动旋转　右键平移　滚轮缩放',
                  'Drag to rotate · Right-drag to pan · Scroll to zoom',
                )}
              </span>
            </div>
          )}
        </section>
        <aside>
          <h3>
            {t('表面与装配', 'Finish and assembly')}
            <span aria-live="polite">
              {settings.mask ? finishName(settings.finish) : t('阻焊隐藏', 'Mask hidden')} ·{' '}
              {!settings.silk
                ? t('丝印隐藏', 'Legend hidden')
                : blackSilk(settings)
                  ? t('黑色丝印', 'Black ink')
                  : t('白色丝印', 'White ink')}
            </span>
          </h3>
          <div className="studio-swatches" role="group" aria-label={t('阻焊颜色', 'Solder mask')}>
            {finishes.map((finish, i) => (
              <button
                type="button"
                key={finish.name}
                disabled={unavailable || !settings.mask}
                aria-pressed={i === settings.finish}
                onClick={() => {
                  writeFinish(doc, i);
                  setSettings({ ...settings, finish: i });
                }}
              >
                <i style={{ backgroundColor: finish.mask }} />
                {finishName(i)}
              </button>
            ))}
          </div>
          <div className="studio-options">
            {visibility.map(([key, label]) => (
              <label key={key}>
                <input
                  type="checkbox"
                  checked={settings[key]}
                  disabled={unavailable || (key === 'estimates' && !settings.components)}
                  onChange={(e) => setSettings({ ...settings, [key]: e.target.checked })}
                />
                {label()}
              </label>
            ))}
          </div>
          <h3>
            {t('模型检查', 'Model review')}{' '}
            <span>
              {total} {t('件', 'parts')}
            </span>
          </h3>
          {report && (
            <>
              <p>
                {steps} {t('个 STEP ·', 'STEP ·')} {estimates} {t('个参数化 ·', 'parametric ·')}{' '}
                {total - steps - estimates} {t('个包围盒', 'boxes')}
              </p>
              {report.warnings.map((w) => (
                <p key={w} className="studio-note">
                  {w}
                </p>
              ))}
              {steps < total && (
                <p className="studio-note">
                  {t('缺少', 'Missing')} {total - steps}{' '}
                  {t(
                    '个可用 STEP，估算外形仅供预览。',
                    'STEP models. Estimated shapes are for preview only.',
                  )}
                </p>
              )}
              <details className="studio-issues">
                <summary>
                  {t('疑似干涉', 'Possible collisions')}{' '}
                  <span>
                    {report.contacts.length} {t('组', 'pairs')}
                  </span>
                </summary>
                <p>
                  {t(
                    '先筛查旋转包围盒，再检查 STEP 网格接触与包含。需复核装配公差。',
                    'STEP mesh contact and containment follow the box screen. Check assembly tolerances.',
                  )}
                </p>
                {report.mesh_checks.map(({ refs: [a, b], ids, finding }, i) => (
                  <button
                    key={i}
                    disabled={unavailable || !settings.components}
                    onClick={() => app.current?.inspect(a, ids)}
                  >
                    {a} ↔ {b}
                    <small className={'studio-' + finding}>
                      {{
                        surface_contact: t('网格相交或接触', 'Mesh contact'),
                        contained: t('疑似包含', 'Possible enclosure'),
                        estimated: t('缺少 STEP', 'Missing STEP'),
                        no_intersection_found: t('未见网格相交', 'No mesh hit'),
                        unresolved: t('需复核', 'Unresolved'),
                      }[finding]}
                    </small>
                  </button>
                ))}
              </details>
              <input
                type="search"
                aria-label={t('按位号定位', 'Find by reference')}
                placeholder={t('按位号定位', 'Find by reference')}
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
              />
              <div className="studio-list">
                {parts?.map((part) => (
                  <button
                    type="button"
                    key={part.id}
                    disabled={
                      unavailable ||
                      !settings.components ||
                      (!settings.estimates && part.kind !== 'step')
                    }
                    title={part.problem || t('已载入 STEP', 'STEP loaded')}
                    onClick={() => app.current?.inspect(part.ref)}
                  >
                    <strong>{part.ref}</strong>
                    <span>{modelTypes[part.kind]()}</span>
                  </button>
                ))}
              </div>
            </>
          )}
        </aside>
        <footer>
          <span role="status" title={status}>
            {busy === 'video'
              ? t('旋转录制 · ', 'Recording rotation ·') + progress + '%'
              : busy
                ? t('正在生成输出…', 'Generating output…')
                : status || t('使用当前显示的图层与模型', 'Uses the visible layers and models')}
          </span>
          <button
            disabled={unavailable}
            onClick={() => output('json')}
            title={t(
              '全板元件坐标、模型来源、包围盒和 STEP 网格检查',
              'Component positions, model sources, bounding boxes and STEP mesh checks',
            )}
          >
            {t('检查报告 JSON', 'Report JSON')}
          </button>
          <button disabled={unavailable} onClick={() => output('png')}>
            {t('高清 PNG', 'HD PNG')}
          </button>
          <button disabled={unavailable} onClick={() => output('glb')}>
            {t('导出 GLB', 'Export GLB')}
          </button>
          <button
            className="record"
            disabled={unavailable || !video}
            title={
              !video
                ? t('当前 WebView 不支持录制', 'Video recording unavailable in this WebView')
                : '1920 × 1080 · ' + video.split(';')[0]
            }
            onClick={() => output('video')}
          >
            {t('录制旋转视频 · 10 秒', 'Record rotation · 10 s')}
          </button>
        </footer>
      </div>
    </dialog>
  );
}
