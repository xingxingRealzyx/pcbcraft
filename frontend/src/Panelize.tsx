import { useEffect, useRef, useState } from 'react';
import { chooseDirectory, request } from './bridge';
import { t } from './i18n';
import { Dialog, Diagnostics } from './shared';
import { type Diagnostic, type Doc, MM } from './model';
import { defaultOptions, Process } from './Manufacturing';
import { manufacturingText } from './manufacturingText';
import './BoardOutputs.css';
import './Panelize.css';

type Pair = [number, number];
type Layout = {
  rows: number;
  columns: number;
  gap: number;
  rail: number;
  bridge: number;
  drill: number;
  board_width: number;
  board_height: number;
  width: number;
  height: number;
  utilization_pct: number;
  board: Pair[];
  origins: Pair[];
  tabs: Pair[];
  tooling: Pair[];
};
type Report = {
  ready: boolean;
  fingerprint: string | null;
  revision: number;
  document_id: string;
  manifest: {
    layout: Layout;
    diagnostics: Diagnostic[];
    geometry?: { gerbers: number; holes: number; slots: number };
  };
};
const initial = { rows: '2', columns: '3', gap: '2.0', rail: '5.0', bridge: '3.0', drill: '2.0' };
type Field = keyof typeof initial;
const keys = Object.keys(initial) as Field[];
const mm = (n: number) => Number((n / MM).toFixed(6));
const dimension = (n: number) => mm(n).toFixed(2);

function Drawing({ layout: l }: { layout: Layout }) {
  const scale = Math.min(440 / l.width, 248 / l.height);
  const width = l.width * scale,
    height = l.height * scale;
  const x = (580 - width) / 2 - 6,
    y = (356 - height) / 2;
  const rail = l.rail * scale;
  const vertices = l.board.map(([a, b]) => [a * scale, -b * scale].join(',')).join(' ');
  const label = Math.min(14, (l.board_width * scale) / 4, (l.board_height * scale) / 2);
  return (
    <>
      <svg
        viewBox="0 0 580 356"
        role="img"
        aria-label={t('拼板制造图预览', 'Panel drawing preview')}
      >
        <g transform={'translate(' + x + ' ' + y + ')'}>
          <text x={width / 2} y="-19" textAnchor="middle" fontSize="14">
            {dimension(l.width)} mm
          </text>
          <text x={width + 6} y={height / 2} fontSize="11">
            {dimension(l.height)} mm
          </text>
          <rect width={width} height={height} rx="1" fill="#6997ac" />
          <rect
            x={rail}
            y={rail}
            width={width - 2 * rail}
            height={height - 2 * rail}
            fill="#101c2c"
          />
          {l.origins.map(([a, b], i) => (
            <g key={i} transform={'translate(' + a * scale + ' ' + (height - b * scale) + ')'}>
              <polygon points={vertices} fill="#216f68" stroke="#063a3b" />
              {label >= 7 && (
                <text
                  textAnchor="middle"
                  dominantBaseline="middle"
                  x={(l.board_width * scale) / 2}
                  y={(-l.board_height * scale) / 2}
                  fontSize={label}
                >
                  {'A' + String(i + 1).padStart(2, '0')}
                </text>
              )}
            </g>
          ))}
          {l.tabs.map(([a, b], i) => (
            <rect
              key={i}
              x={a * scale}
              y={height - (b + l.bridge) * scale}
              width={l.gap * scale}
              height={l.bridge * scale}
              fill="#ffc86b"
            />
          ))}
          {l.tooling.map(([a, b], i) => (
            <circle
              key={i}
              cx={a * scale}
              cy={height - b * scale}
              r={(l.drill * scale) / 2}
              fill="#101c2c"
            />
          ))}
        </g>
      </svg>
      <dl>
        <div>
          <dt>{t('总尺寸', 'Panel size')}</dt>
          <dd>
            {mm(l.width)} × {mm(l.height)} mm
          </dd>
        </div>
        <div>
          <dt>{t('单板数量', 'Copies')}</dt>
          <dd>{l.origins.length}</dd>
        </div>
        <div>
          <dt>{t('利用率', 'Utilization')}</dt>
          <dd>{l.utilization_pct.toFixed(1)}%</dd>
        </div>
      </dl>
    </>
  );
}

function translated(d: Diagnostic) {
  const messages: Record<string, string> = {
    PANEL_RAIL: 'Use rails at least 3 mm wide.',
    PANEL_GAP: 'Use a routing gap of at least 1 mm.',
    PANEL_HOLE:
      'Use 1–6 mm holes with 1 mm of material on both sides. Widen the rail or set the diameter to zero.',
    PANEL_TOOL_RULE: 'Check tooling hole size, hole clearance and board-edge rules.',
    PANEL_HOLE_GAP: 'Increase the routing gap to guarantee minimum hole spacing between boards.',
    PANEL_BRIDGE:
      'Each side needs a straight section for the bridge plus one routing gap above and below. Use a bridge at least 1 mm wide.',
    PANEL_SIZE: 'The panel exceeds the stackup size limit. Reduce rows or columns.',
    PANEL_CAM:
      'Panel output failed. Check part envelopes, board-edge clearances, layer geometry and drills.',
    PARTS_OUTSIDE_LIBRARY: 'Resolve library provenance and footprint assignments before exporting.',
    UNROUTED: 'Finish routing the source board before export.',
  };
  const message = messages[d.code] ? t(d.message, messages[d.code]) : manufacturingText(d);
  return { ...d, original: d.message, message };
}

function explain(error: string) {
  if (error.includes('闭合') || error.includes('凸板框'))
    return t(error, 'Use one closed convex board outline with straight sides for the bridges.');
  if (error.includes('已存在'))
    return t(error, 'Output already exists. Select a different parent folder.');
  if (error.includes('修订') || error.includes('变化'))
    return t(error, 'Source changed. Run panel preflight again.');
  return t(error, 'Check panel dimensions and source geometry, then run preflight again.');
}

export function Panelize({
  doc,
  close,
  notify,
}: {
  doc: Doc;
  close: () => void;
  notify: (message: string) => void;
}) {
  const [values, setValues] = useState(initial);
  const [options, setOptions] = useState(defaultOptions);
  const [report, setReport] = useState<Report>();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const [modified, setModified] = useState(false);
  const [written, setWritten] = useState('');
  const started = useRef(false);
  const title = t('拼板与制造图', 'Panel and drawing');
  const current =
    report?.revision === doc.revision && report.document_id === doc.id ? report : undefined;
  const stale = modified || (!!report && !current);
  const ready = !!current?.ready && !!current.fingerprint;
  const labels: Record<Field, string> = {
    rows: t('行数', 'Rows'),
    columns: t('列数', 'Columns'),
    gap: t('铣槽宽度 (mm)', 'Routing gap (mm)'),
    rail: t('四周工艺边 (mm)', 'Edge rails (mm)'),
    bridge: t('连接桥宽度 (mm)', 'Bridge (mm)'),
    drill: t('定位孔径 (mm)', 'Tooling hole (mm)'),
  };
  function reset() {
    setReport(undefined);
    setModified(true);
    setProblem('');
    setWritten('');
  }
  async function run(publish = false) {
    if (busy || (publish && !ready)) return;
    setProblem('');
    setWritten('');
    setBusy(true);
    try {
      const args: Record<string, unknown> = {
        document_id: doc.id,
        expected_revision: doc.revision,
        preview: !publish,
        process: options.process,
      };
      for (const key of keys) {
        const integer = key === 'rows' || key === 'columns';
        const n = Number(values[key]);
        const value = integer ? n : Math.round(n * MM);
        const max = integer ? 32 : key === 'gap' ? 20 : key === 'drill' ? 10 : 50;
        if (
          !values[key].trim() ||
          !Number.isSafeInteger(value) ||
          value < (key === 'drill' ? 0 : 1) ||
          n > max ||
          n < 0 ||
          (!integer && Math.abs(value - n * MM) > 1e-6)
        ) {
          setProblem(
            labels[key] +
              ' · ' +
              t('请检查正数范围和精度', 'Check the range and precision') +
              ' (≤ ' +
              max +
              ')',
          );
          return;
        }
        args[key] = value;
      }
      if (Number(values.rows) * Number(values.columns) > 128) {
        setProblem(t('单个拼板最多 128 片', 'Use up to 128 boards per panel.'));
        return;
      }
      if (publish && current?.fingerprint) {
        const root = await chooseDirectory(
          t('选择拼板包的上级目录', 'Choose a parent folder for the panel package'),
        );
        if (!root) return;
        const name = doc.name
          .replace(/\.[^.]+$/, '')
          .replace(/[^\p{L}\p{N}_-]/gu, '_')
          .slice(0, 60);
        args.path =
          root + '/' + name + '-Panel-R' + doc.revision + '-' + current.fingerprint.slice(0, 8);
        args.expected_fingerprint = current.fingerprint;
      }
      const result = await request<Report>('board.panel', args);
      setModified(false);
      setReport(result);
      if (publish && result.ready) {
        const output = t('拼板包已导出', 'Panel package exported') + ' · ' + args.path;
        setWritten(output);
        notify(output);
      }
    } catch (err) {
      const message = String(err);
      setProblem(explain(message));
      if (!message.includes('已存在')) setReport(undefined);
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    if (!started.current) {
      started.current = true;
      void run();
    }
  }, []);
  const notes = current?.manifest.diagnostics.map(translated) ?? [];
  const summary = current?.manifest.geometry;
  const state = busy
    ? t('正在核对…', 'Checking…')
    : written && current
      ? written
      : problem
        ? problem
        : stale
          ? t('设置或板图已变化，请重新预检', 'Settings or source changed. Run preflight again.')
          : ready
            ? t(
                '已复核 · Gerber、钻孔、制造图与清单',
                'Verified · Gerber, drills, drawing and manifest',
              )
            : t('已阻止导出', 'Export blocked');
  return (
    <Dialog
      title={title}
      close={() => {
        if (!busy) close();
      }}
      wide
    >
      <div className="panelize">
        <div className="panelize-path">
          {t('设计', 'Design')}　/　{title}　 ·　{doc.name}
        </div>
        <div className="panelize-body">
          <section>
            <fieldset className="panelize-fields" disabled={busy}>
              {keys.map((key) => (
                <label key={key}>
                  {labels[key]}
                  <input
                    type="number"
                    step={key === 'rows' || key === 'columns' ? 1 : 'any'}
                    min={key === 'drill' ? 0 : key === 'rows' || key === 'columns' ? 1 : 0.000001}
                    value={values[key]}
                    title={
                      key === 'drill'
                        ? t('设为 0 关闭定位孔', 'Set to zero to disable tooling holes')
                        : undefined
                    }
                    onChange={(e) => {
                      reset();
                      setValues({ ...values, [key]: e.target.value });
                    }}
                  />
                </label>
              ))}
            </fieldset>
            <details>
              <summary>{t('板厂工艺', 'Fabrication process')}</summary>
              <fieldset className="fab-process" disabled={busy}>
                <Process
                  doc={doc}
                  value={options}
                  change={(next) => {
                    reset();
                    setOptions(next);
                  }}
                />
              </fieldset>
            </details>
            <h3>{t('DFM 预检', 'DFM preflight')}</h3>
            {ready && (
              <>
                <p className="positive">✓　{t('板间距和工艺边', 'Routing gap and edge rails')}</p>
                <p className="positive">✓　{t('定位孔与连接桥', 'Tooling holes and bridges')}</p>
                <p className="review">
                  {'!　'}
                  {t(
                    '需与板厂核对铣刀半径、分板与公差',
                    'Confirm routing radius, tab removal and tolerances with the fabricator.',
                  )}
                </p>
              </>
            )}
            {notes.length > 0 && <Diagnostics items={notes} />}
            {!current && <p className="review">{state}</p>}
          </section>
          <div className="panelize-plot">
            {current ? (
              <Drawing layout={current.manifest.layout} />
            ) : (
              <div className="panelize-empty">
                {busy
                  ? t('正在生成拼板…', 'Generating panel…')
                  : t('完成预检后显示制造图', 'Run preflight to review the drawing.')}
              </div>
            )}
            {summary && (
              <div className="panelize-meta">
                {summary.gerbers} Gerber　·　{summary.holes}{' '}
                {t('孔（含槽）', 'drill hits incl. slots')}　·　{summary.slots} {t('槽', 'slots')}
              </div>
            )}
          </div>
        </div>
      </div>
      <footer className="panelize-actions">
        <span role="status" className={ready && !problem ? 'positive' : 'review'} title={state}>
          {state}
        </span>
        <button disabled={busy} onClick={close}>
          {t('关闭', 'Close')}
        </button>
        <button disabled={busy} onClick={() => void run()}>
          {t('预检拼板', 'Preflight')}
        </button>
        <button disabled={busy || !ready} className="primary" onClick={() => void run(true)}>
          {t('导出拼板包', 'Export panel')}
        </button>
      </footer>
    </Dialog>
  );
}
