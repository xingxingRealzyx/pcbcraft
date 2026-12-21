import { simulationText } from './simulationText';
import { manufacturingText } from './manufacturingText';
import { useEffect, useState, useRef } from 'react';
import { request, saveFile, chooseDirectory, openFile } from './bridge';
import { Dialog, Diagnostics, Icon } from './shared';
import { diagnosticTarget, type DiagnosticReport } from './diagnosticFocus';
import { MM, type Doc, type Diagnostic } from './model';
import { t } from './i18n';
import { copperNames } from './stackup';
import { bottom } from './studio/profile';
import { readFinish, writeFinish, finishes, finishName } from './studio/finish';
import FabricationPreview from './FabricationPreview';
import {
  Change,
  Process,
  SmtRows,
  defaultAssembly,
  defaultOptions,
  type Options,
  type Manufacturing,
  type Comparison,
  type FileRow,
} from './Manufacturing';
import './engineering.css';
import './BoardOutputs.css';

const formats = [
  ['kicad', 'KiCad PCB', '.kicad_pcb', 'KiCad PCB'],
  ['gerber', 'Gerber 制板文件', '-Gerber', 'Gerber plots'],
  ['drill', 'Excellon 钻孔', '-Drill', 'Excellon drill files'],
  ['position', '贴片坐标 CSV', '.csv', 'Placement CSV'],
  ['svg', '板层矢量图', '.svg', 'Layer SVG'],
  ['step', 'STEP 机械装配', '.step', 'STEP assembly'],
];

const pages = {
  preflight: ['list-checks', '制造预检', 'Preflight'],
  gerber: ['layers', 'Gerber 图层', 'Gerber layers'],
  drill: ['circle-dot', '钻孔与槽孔', 'Drills and slots'],
  paste: ['grid-2x2', '钢网开口', 'Paste apertures'],
  position: ['scan', '贴装坐标', 'Placements'],
  bom: ['list', '物料清单', 'Bill of materials'],
  mask: ['circle-dot', '阻焊与丝印', 'Mask and legend'],
  release: ['package', '交付清单', 'Release package'],
  individual: ['file', '单项输出', 'Individual exports'],
} as const;
export type OutputPage = keyof typeof pages;
type Check = DiagnosticReport & { engine: string; valid: boolean; unconnected_count?: number };
type Release = {
  ready: boolean;
  preview_sha256: string | null;
  document_id: string;
  manifest: {
    revision: number;
    block_warnings: boolean;
    board_sha256: string;
    items: FileRow[];
    manufacturing?: Manufacturing;
    comparison?: Comparison;
    stackup?: { layers: { name: string; copper_nm: number; z_nm: number; er: number }[] };
    inspection: Omit<Check, 'document_id'>;
  };
  plots: Record<string, string>;
  files: string[];
};
const emptyPlots: Record<string, string> = {};
const restricted: OutputPage[] = ['release', 'gerber', 'drill', 'paste'];
const plotPages: OutputPage[] = ['gerber', 'drill', 'paste'];
function nameFor(key: OutputPage) {
  return t(pages[key][1], pages[key][2]);
}
const inspectIdentity = (doc: Doc) => ({ document_id: doc.id, expected_revision: doc.revision });
const stem = (doc: Doc) =>
  doc.name.replace(/\.[^.]+$/, '').replace(/[:\\/\u0000-\u001f]/g, '_') || 'Board';

function Parts({
  doc,
  bom,
  locate,
}: {
  doc: Doc;
  bom: boolean;
  locate: (d: Diagnostic, r: DiagnosticReport) => void;
}) {
  const [query, setQuery] = useState('');
  const [side, setSide] = useState('both');
  const all = doc.data.objects.filter((o) => o.type === 'footprint');
  const planned = all.filter((o) =>
    bom ? !o.exclude_from_bom : !o.dnp && !o.exclude_from_pos_files,
  );
  const rows = planned.filter(
    (o) =>
      (side === 'both' || (side === 'bottom') === bottom(o.layer)) &&
      [o.name, o.value, o.library].some((v) =>
        String(v ?? '')
          .toLowerCase()
          .includes(query.toLowerCase()),
      ),
  );
  return (
    <>
      <div className="fab-row">
        <input
          type="search"
          placeholder={t('位号、值或封装', 'Reference, value or footprint')}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <select
          aria-label={t('装配面', 'Assembly side')}
          value={side}
          onChange={(e) => setSide(e.target.value)}
        >
          <option value="both">{t('双面', 'Both sides')}</option>
          <option value="top">{t('顶面', 'Top')}</option>
          <option value="bottom">{t('底面', 'Bottom')}</option>
        </select>
        <small>
          {rows.length}/{planned.length} · {t('排除', 'Excluded')} {all.length - planned.length}
        </small>
      </div>
      <p>
        {bom
          ? t('按位号列出，DNP 表示不装配。', 'Listed by reference. DNP means do not populate.')
          : t(
              '封装原点，顶视坐标，底面坐标不镜像，逆时针角度。',
              'Footprint origins in top view. Bottom coordinates are not mirrored. Angles are counterclockwise.',
            )}
      </p>
      <div className="fab-table">
        <table>
          <thead>
            <tr>
              <th>{t('位号', 'Ref')}</th>
              <th>{t('值', 'Value')}</th>
              <th>{t('封装', 'Package')}</th>
              <th>{t('面', 'Side')}</th>
              {bom ? (
                <th>{t('装配', 'Fit')}</th>
              ) : (
                <>
                  <th>X / mm</th>
                  <th>Y / mm</th>
                  <th>°</th>
                </>
              )}
            </tr>
          </thead>
          <tbody>
            {rows.map((o) => (
              <tr key={o.id}>
                <td>
                  <button
                    onClick={() =>
                      locate(
                        { code: 'PLACEMENT', message: o.name || o.id, object_id: o.id },
                        { document_id: doc.id, revision: doc.revision, diagnostics: [] },
                      )
                    }
                  >
                    {o.name || o.id}
                  </button>
                </td>
                <td>{String(o.value ?? '—')}</td>
                <td>{String(o.library ?? '—')}</td>
                <td>{bottom(o.layer) ? 'B' : 'F'}</td>
                {bom ? (
                  <td>{o.dnp ? 'DNP' : t('装配', 'Fit')}</td>
                ) : (
                  <>
                    <td>{o.x / MM}</td>
                    <td>{o.y / MM}</td>
                    <td>{(((o.rotation ?? 0) % 360) + 360) % 360}</td>
                  </>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {!rows.length && <p>{t('没有匹配的器件。', 'No matching parts.')}</p>}
    </>
  );
}

function FinishPage({ doc, openStudio }: { doc: Doc; openStudio?: () => void }) {
  const [finish, setFinish] = useState(() => readFinish(doc));
  const [back, setBack] = useState(false);
  const [oz, setOz] = useState('1');
  const limit =
    oz === '2'
      ? '0.20 mm'
      : finish < 5
        ? '0.10 mm'
        : finish < 7
          ? '0.13 mm'
          : t('未单列', 'Not specified');
  return (
    <>
      <div className="fab-row">
        <button aria-pressed={!back} onClick={() => setBack(false)}>
          {t('顶面', 'Top')}
        </button>
        <button aria-pressed={back} onClick={() => setBack(true)}>
          {t('底面', 'Bottom')}
        </button>
        <small>
          {t('顶视坐标', 'Top view')} · {finishName(finish)} ·{' '}
          {finishes[finish].blackInk ? t('黑色丝印', 'Black ink') : t('白色丝印', 'White ink')}
        </small>
        {openStudio && <button onClick={openStudio}>{t('查看三维效果', 'Preview in 3D')}</button>}
      </div>
      <FabricationPreview doc={doc} plots={emptyPlots} file="" finish={finish} back={back} />
      <div role="group" className="fab-swatches" aria-label={t('阻焊颜色', 'Solder mask')}>
        {finishes.map((item, i) => (
          <button
            key={item.name}
            aria-pressed={finish === i}
            onClick={() => {
              writeFinish(doc, i);
              setFinish(i);
            }}
          >
            <i style={{ background: item.mask }} />
            {finishName(i)}
          </button>
        ))}
      </div>
      <div className="fab-row">
        <label>
          {t('成品铜厚', 'Finished copper')}{' '}
          <select value={oz} onChange={(e) => setOz(e.target.value)}>
            <option value="1">1 oz</option>
            <option value="2">2 oz</option>
          </select>
        </label>
        <span>
          {t('保留阻焊桥的焊盘间距参考', 'Pad gap for mask dams')} <b>{limit}</b>
        </span>
      </div>
      <p>
        {t(
          '嘉立创 FR-4 工艺参考。外观偏好仅影响预览，不改变设计规则、生产文件或仿真。',
          'JLCPCB FR-4 reference. Appearance affects previews only. Rules, plots and simulation stay unchanged.',
        )}
      </p>
    </>
  );
}

function Plots({
  doc,
  page,
  bundle,
  selected,
  pick,
}: {
  doc: Doc;
  page: OutputPage;
  bundle: Release;
  selected: string;
  pick: (file: string) => void;
}) {
  const layers = copperNames(doc.data);
  const order = (file: string) => {
    const i = layers.indexOf(
      file
        .replace(/^Board-/, '')
        .replace(/\.gbr$/, '')
        .replace('_', '.'),
    );
    return i < 0 ? layers.length : i;
  };
  const items = (bundle.manifest.manufacturing?.plots ?? bundle.manifest.items)
    .filter((item) =>
      page === 'drill'
        ? item.kind === 'drill'
        : item.kind === 'gerber' && (page !== 'paste' || item.name.includes('Paste')),
    )
    .sort(
      (a, b) =>
        order(a.name) - order(b.name) || a.name.localeCompare(b.name, 'en', { numeric: true }),
    );
  const item =
    items.find((x) => x.name === selected) ??
    items.find((x) => x.name === 'Board-F_Cu.gbr') ??
    items[0];
  if (!item)
    return (
      <p>
        {t(
          '本次预检未生成该层。请检查图元和预检报告。',
          'No matching layer. Review the board and preflight report.',
        )}
      </p>
    );
  const index = items.indexOf(item);
  const caption = (name: string) => {
    const plane = order(name);
    return plane < layers.length
      ? 'L' + (plane + 1) + ' · ' + layers[plane]
      : name
          .replace(/^Board-/, '')
          .replace(/\.\w+$/, '')
          .replace('_', '.');
  };
  return (
    <>
      <div className="fab-row">
        {items.length > 12 ? (
          <>
            <button disabled={!index} onClick={() => pick(items[index - 1].name)}>
              {t('上一层', 'Previous')}
            </button>
            <select
              aria-label={t('制造图层', 'Manufacturing layer')}
              value={item.name}
              onChange={(e) => pick(e.target.value)}
            >
              {items.map(({ name }) => (
                <option value={name} key={name}>
                  {caption(name)}
                </option>
              ))}
            </select>
            <button
              disabled={index + 1 === items.length}
              onClick={() => pick(items[index + 1].name)}
            >
              {t('下一层', 'Next')}
            </button>
            <small>
              {index + 1} / {items.length}
            </small>
          </>
        ) : (
          items.map(({ name }) => (
            <button key={name} aria-pressed={item.name === name} onClick={() => pick(name)}>
              {name
                .replace(/^Board-/, '')
                .replace(/\.\w+$/, '')
                .replace('_', '.')}
            </button>
          ))
        )}
      </div>
      {bundle.plots[item.name] ? (
        <FabricationPreview doc={doc} file={item.name} plots={bundle.plots} />
      ) : (
        <p>
          {t(
            '超出图层预览大小限制，保留文件校验结果。',
            'Plot exceeds viewer limit. Digest is available below.',
          )}
        </p>
      )}
      <div className="fab-row">
        <b>{item.archive_name ?? item.name}</b>
        <small>
          {item.file_function && item.file_function + ' · '}
          {item.bytes} B · {t('顶视坐标，底面不镜像', 'Top view, unmirrored bottom')}
        </small>
      </div>
      <p>
        SHA-256　<code>{item.sha256}</code>
      </p>
      <small>
        {item.name.includes('Mask')
          ? t('负片，亮色表示阻焊开窗。', 'Negative image. Bright shapes are mask openings.')
          : t('拖动画面平移，点击缩放比例复位。', 'Drag to pan. Click the zoom level to fit.')}
      </small>
    </>
  );
}

export function BoardOutputs({
  doc,
  close,
  locate,
  openStudio,
  initialPage,
}: {
  doc: Doc;
  close: () => void;
  locate: (diagnostic: Diagnostic, report: DiagnosticReport) => void;
  openStudio?: () => void;
  initialPage?: OutputPage;
}) {
  const imported = !!doc.data.imported_kicad;
  const layerCount = copperNames(doc.data).length;
  const [page, select] = useState<OutputPage>(
    initialPage && !(imported && restricted.includes(initialPage)) ? initialPage : 'preflight',
  );
  const [profile, setProfile] = useState<'generic' | 'jlcpcb'>('generic');
  const [options, setOptions] = useState<Options>(defaultOptions);
  const savedAssembly = useRef(defaultAssembly());
  const [previous, setPrevious] = useState('');
  const jlc = profile === 'jlcpcb';
  const [format, setFormat] = useState('gerber');
  const oddKicad = !imported && format === 'kicad' && layerCount % 2 !== 0;
  const [file, pickFile] = useState('');
  const [localCheck, setLocalCheck] = useState(false);
  const [strict, setStrict] = useState(true);
  const [block, setBlock] = useState(true);
  const [busy, setBusy] = useState(false);
  const [msg, message] = useState('');
  const [report, setReport] = useState<Check | null>(null);
  const [bundle, setBundle] = useState<Release>();
  const [released, publish] = useState<Release>();
  const trial =
    bundle?.manifest.revision === doc.revision && bundle.document_id === doc.id
      ? bundle
      : undefined;
  const current = trial?.manifest.block_warnings === block ? trial : undefined;
  const manufacturing = current?.manifest.manufacturing;
  const comparison = current?.manifest.comparison;
  const releaseInputs = {
    ...(jlc ? { manufacturing: options } : {}),
    ...(previous ? { previous_manifest: previous } : {}),
  };
  function invalidate() {
    setReport(null);
    setBundle(undefined);
    publish(undefined);
    message('');
  }
  const stale = !!report && (report.document_id !== doc.id || report.revision !== doc.revision);
  const errors = report?.diagnostics.filter((d) => d.severity === 'error').length;
  const warnings = report?.diagnostics.filter((d) => d.severity === 'warning').length;
  const eligible = current?.ready && !stale && report?.valid;
  const published =
    released && released.preview_sha256 === current?.preview_sha256 ? released : undefined;

  async function run(action: 'check' | 'export' | 'preview' | 'release') {
    if (busy) return;
    setBusy(true);
    message('');
    try {
      const params = inspectIdentity(doc);
      if (action === 'check') {
        setReport(null);
        setBundle(undefined);
        const result = await request<Check>(
          'board.drc',
          localCheck ? { ...params, engine: 'pcbcraft' } : params,
        );
        setReport(result);
        message(result.engine);
      } else if (action === 'preview') {
        setReport(null);
        setBundle(undefined);
        const result = await request<Release>('board.export', {
          ...params,
          format: 'release',
          preview: true,
          block_warnings: block,
          ...releaseInputs,
        });
        setBundle(result);
        setReport({ ...result.manifest.inspection, document_id: result.document_id });
      } else if (action === 'release' && eligible && current?.preview_sha256) {
        const root = await chooseDirectory(
          t('选择交付目录，将创建一个新子目录', 'Choose a parent folder for a new package'),
        );
        if (!root) return;
        const result = await request<Release>('board.export', {
          ...params,
          format: 'release',
          preview: false,
          block_warnings: block,
          ...releaseInputs,
          preview_sha256: current.preview_sha256,
          path:
            root +
            '/' +
            stem(doc) +
            '-R' +
            doc.revision +
            (jlc ? '-JLCPCB-' + current.preview_sha256.slice(0, 8) : ''),
        });
        publish(result);
        message(
          t('已生成交付包', 'Package created') +
            ' · ' +
            result.files.length +
            ' ' +
            t('个文件', 'files'),
        );
      } else if (action === 'export') {
        const suffix = formats.find((f) => f[0] === format)![2];
        let path: string | null;
        if (['gerber', 'drill'].includes(format)) {
          const directory = await chooseDirectory(
            t(
              '选择输出目录，文件将放在新的子目录中',
              'Choose a directory for a new output subfolder',
            ),
          );
          path = directory ? directory + '/' + stem(doc) + suffix : null;
        } else path = await saveFile(stem(doc) + suffix);
        if (path) {
          const result = await request<{ files: string[]; diagnostics?: Diagnostic[] }>(
            'board.export',
            { ...params, format, path, strict: !imported && strict },
          );
          message(result.files.join('\n'));
          if (result.diagnostics?.length) {
            setBundle(undefined);
            setReport({
              document_id: doc.id,
              revision: doc.revision,
              diagnostics: result.diagnostics,
              engine: format,
              valid: false,
            });
          }
        }
      }
    } catch (error) {
      message(simulationText(String(error)) || String(error));
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    if (initialPage && (plotPages.includes(page) || page === 'release') && !imported)
      void run('preview');
  }, []);
  function navigate(key: OutputPage) {
    select(key);
    message('');
    if (
      !current &&
      !imported &&
      (plotPages.includes(key) ||
        key === 'release' ||
        (jlc && (key === 'bom' || key === 'position')))
    )
      void run('preview');
  }
  const findings =
    report?.diagnostics.map((d) => ({
      ...d,
      message: manufacturingText(d),
      original: d.message,
    })) ?? [];
  const info = findings.filter((d) => d.severity === 'info');
  const problems = findings
    .filter((d) => d.severity !== 'info')
    .sort((a, b) => Number(a.severity === 'warning') - Number(b.severity === 'warning'));
  const list = (items: typeof findings) =>
    report && (
      <Diagnostics
        items={items}
        canLocate={(d) => !!diagnosticTarget(doc, d)}
        locateDisabled={stale || busy}
        onLocate={(d) => locate(d, report)}
      />
    );
  const issues = report && (
    <>
      {list(problems)}
      {info.length > 0 && (
        <details className="fab-card">
          <summary>
            {t('参考信息', 'Notes')} · {info.length}
          </summary>
          {list(info)}
        </details>
      )}
    </>
  );
  return (
    <Dialog title={t('制造输出与规则检查', 'Manufacturing and rule checks')} close={close} wide>
      <div className="fab-workspace">
        <nav aria-label={t('制造与交付', 'Manufacturing and release')}>
          <h3>{t('制造与交付', 'Manufacturing')}</h3>
          <small title={doc.name}>
            {doc.name} · R{doc.revision}
          </small>
          {(Object.keys(pages) as OutputPage[]).map((key) => (
            <button
              key={key}
              aria-pressed={page === key}
              title={
                imported && restricted.includes(key)
                  ? t(
                      '仅限原生板。导入板请使用单项输出。',
                      'Native boards only. Use individual exports for imported boards.',
                    )
                  : undefined
              }
              onClick={() => navigate(key)}
              disabled={busy || (imported && restricted.includes(key))}
            >
              <Icon name={'ui/' + pages[key][0]} />
              {nameFor(key)}
            </button>
          ))}
          {openStudio && (
            <button disabled={busy} onClick={openStudio}>
              <Icon name="ui/box" />
              {t('三维装配', '3D assembly')}
            </button>
          )}
        </nav>
        <div className="fab-content">
          <div className="fab-row">
            <h3>{nameFor(page)}</h3>
            <small>
              {layerCount} {t('层铜', 'copper layers')} ·{' '}
              {imported
                ? t('兼容文档', 'Compatibility document')
                : t('PCBCraft 原生输出 · 无需安装 KiCad', 'Native output · KiCad not required')}
            </small>
          </div>
          {!imported && page !== 'individual' && page !== 'mask' && (
            <fieldset className="fab-config fab-row" disabled={busy}>
              <label>
                {t('制造配置', 'Manufacturing profile')}
                <select
                  value={profile}
                  onChange={(e) => {
                    setProfile(e.target.value === 'jlcpcb' ? 'jlcpcb' : 'generic');
                    invalidate();
                  }}
                >
                  <option value="generic">{t('通用 · Gerber X2', 'Generic · Gerber X2')}</option>
                  <option value="jlcpcb">{t('嘉立创 · RS-274X', 'JLCPCB · RS-274X')}</option>
                </select>
              </label>
              {jlc && (
                <label>
                  {t('交付范围', 'Scope')}
                  <select
                    value={options.assembly ? 'smt' : 'pcb'}
                    onChange={(e) => {
                      if (options.assembly) savedAssembly.current = options.assembly;
                      setOptions({
                        ...options,
                        assembly: e.target.value === 'smt' ? savedAssembly.current : undefined,
                      });
                      invalidate();
                    }}
                  >
                    <option value="pcb">{t('仅裸板', 'PCB only')}</option>
                    <option value="smt">PCB + SMT</option>
                  </select>
                </label>
              )}
              {jlc && page !== 'preflight' && (
                <button onClick={() => navigate('preflight')}>
                  {t('查看工艺', 'Review process')}
                </button>
              )}
              {(page === 'preflight' || page === 'release') && (
                <label className="fab-block">
                  <input
                    type="checkbox"
                    checked={block}
                    onChange={(e) => {
                      setBlock(e.target.checked);
                      invalidate();
                    }}
                  />
                  {t('警告阻止交付', 'Block release on warnings')}
                </label>
              )}
            </fieldset>
          )}
          {stale && (
            <p className="fab-warning" role="status">
              {t('文档已修改或切换，请重新检查。', 'Document changed. Please check again.')}
            </p>
          )}
          {page === 'preflight' && (
            <>
              {jlc && (
                <fieldset className="fab-process" disabled={busy}>
                  <Process
                    doc={doc}
                    value={options}
                    change={(next) => {
                      setOptions(next);
                      invalidate();
                    }}
                    result={manufacturing}
                  />
                  {current?.manifest.stackup && (
                    <details className="fab-card">
                      <summary>{t('叠层与成品铜厚', 'Stackup and finished copper')}</summary>
                      <div className="fab-table">
                        <table>
                          <thead>
                            <tr>
                              <th>{t('层', 'Layer')}</th>
                              <th>Z / mm</th>
                              <th>Cu / µm</th>
                              <th>Er</th>
                            </tr>
                          </thead>
                          <tbody>
                            {current.manifest.stackup.layers.map((l) => (
                              <tr key={l.name}>
                                <td>{l.name}</td>
                                <td>{l.z_nm / MM}</td>
                                <td>{l.copper_nm / 1000}</td>
                                <td>{l.er}</td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      </div>
                    </details>
                  )}
                </fieldset>
              )}
              <div className="fab-metrics">
                {[
                  [t('错误', 'Errors'), errors],
                  [t('警告', 'Warnings'), warnings],
                  [t('未连接', 'Unrouted'), report?.unconnected_count],
                  [t('计划文件', 'Planned files'), current?.manifest.items.length],
                ].map(([key, v]) => (
                  <div key={key}>
                    <small>{key}</small>
                    <strong>{stale ? '—' : (v ?? '—')}</strong>
                  </div>
                ))}
              </div>
              <p>
                {imported
                  ? t(
                      '兼容文档的外部检查和完整导出使用 KiCad CLI。',
                      'External checks and full export use KiCad CLI for imported documents.',
                    )
                  : t(
                      '预检在副本中重新铺铜，检查连通性、板框及输出格式。预览不会写入交付目录。',
                      'Preflight refills a copy, checks connectivity and validates the outline and output formats. No package is published.',
                    )}
              </p>
              {imported && (
                <label>
                  <input
                    type="checkbox"
                    checked={localCheck}
                    disabled={busy}
                    onChange={(e) => {
                      setLocalCheck(e.target.checked);
                      setReport(null);
                    }}
                  />
                  {t(
                    '使用原生 DRC 检查当前投影（不含外部自定义规则）',
                    'Native DRC on projected geometry only',
                  )}
                </label>
              )}
            </>
          )}
          {page === 'individual' && (
            <>
              <label>
                {t('输出格式', 'Output format')}{' '}
                <select value={format} onChange={(e) => setFormat(e.target.value)} disabled={busy}>
                  {formats.map(([key, title, , en]) => (
                    <option value={key} key={key}>
                      {t(title, en)}
                    </option>
                  ))}
                </select>
              </label>
              {oddKicad && (
                <p className="fab-warning" role="status">
                  {t(
                    'KiCad 10 仅接受 2 至 64 的偶数铜层。此旧版文档可用原生格式制造。',
                    'KiCad 10 requires an even copper layer count from 2 to 64. Use native fabrication for this legacy board.',
                  )}
                </p>
              )}
              {!imported && ['gerber', 'drill', 'position', 'step'].includes(format) && (
                <label>
                  <input
                    type="checkbox"
                    checked={strict}
                    disabled={busy}
                    onChange={(e) => setStrict(e.target.checked)}
                  />
                  {t('DRC 存在错误时停止导出', 'Block individual export on DRC errors')}
                </label>
              )}
              <p>
                {t(
                  '单项文件用于工程交换。正式交付请使用预检和交付清单。',
                  'Individual exports are for exchange. Use the release package for manufacturing.',
                )}
              </p>
            </>
          )}
          {page === 'mask' && <FinishPage doc={doc} openStudio={openStudio} />}
          {(page === 'position' || page === 'bom') &&
            (jlc ? (
              manufacturing?.assembly ? (
                <SmtRows
                  result={manufacturing.assembly}
                  bom={page === 'bom'}
                  locate={(object_id, ref) =>
                    locate(
                      { code: 'PLACEMENT', message: ref, object_id },
                      { document_id: doc.id, revision: doc.revision, diagnostics: [] },
                    )
                  }
                />
              ) : (
                <p>
                  {options.assembly
                    ? t('请运行预检查看贴装清单。', 'Run preflight to see placements.')
                    : t(
                        '仅裸板不生成贴装资料。可在交付范围选择 PCB + SMT。',
                        'Choose PCB + SMT to include placement data.',
                      )}
                </p>
              )
            ) : (
              <Parts key={page} doc={doc} bom={page === 'bom'} locate={locate} />
            ))}
          {plotPages.includes(page) && current && (
            <Plots doc={doc} page={page} bundle={current} selected={file} pick={pickFile} />
          )}
          {(page === 'preflight' || page === 'release') && !imported && (
            <>
              <p className={eligible ? 'fab-pass' : 'fab-warning'}>
                {eligible
                  ? t(
                      '预检通过，生成时将重新核对内容。',
                      'Preflight passed. Contents will be rechecked on release.',
                    )
                  : current
                    ? t('交付已阻止，请处理检查项。', 'Release blocked. Resolve the checks below.')
                    : t(
                        '交付需要本修订的完整预检。',
                        'Run a complete preflight for this revision.',
                      )}
              </p>
            </>
          )}
          {page === 'release' && !imported && (
            <div className="fab-row">
              <button
                disabled={busy}
                onClick={async () => {
                  try {
                    const path = await openFile(
                      t('选择上版 manifest.json', 'Select previous manifest.json'),
                    );
                    if (path) {
                      setPrevious(path);
                      invalidate();
                    }
                  } catch (e) {
                    message(String(e));
                  }
                }}
              >
                {t('选择上版清单', 'Select previous manifest')}
              </button>
              {previous && (
                <>
                  <small className="fab-path" title={previous}>
                    {previous}
                  </small>
                  <button
                    disabled={busy}
                    onClick={() => {
                      setPrevious('');
                      invalidate();
                    }}
                  >
                    {t('取消对比', 'Clear comparison')}
                  </button>
                </>
              )}
              {previous && !comparison && (
                <small>{t('运行预检以比较版本', 'Run preflight to compare')}</small>
              )}
            </div>
          )}
          {comparison && page === 'release' && (
            <div className="fab-card">
              <b>
                R{comparison.previous_revision} → R{doc.revision} ·{' '}
                {comparison.board_changed
                  ? t('板图变更', 'Board changed')
                  : t('板图一致', 'Board unchanged')}{' '}
                ·{' '}
                {comparison.settings_changed
                  ? t('工艺或贴装变更', 'Settings changed')
                  : t('配置一致', 'Settings unchanged')}
              </b>
              <small>SHA-256 · {comparison.previous_sha256}</small>
              {comparison.items
                .concat(comparison.plots)
                .filter((r) => r.status === 'removed')
                .map((r) => (
                  <div key={r.name}>
                    <Change row={r} /> · {r.name}
                  </div>
                ))}
            </div>
          )}
          {page === 'release' && current && (
            <>
              <div className="fab-row">
                <b>
                  {t('计划', 'Planned')} {current.manifest.items.length} + manifest.json
                </b>
                <span>
                  {t('已生成', 'Published')} {published?.files.length ?? 0}
                </span>
              </div>
              <div className="fab-table">
                <table>
                  <thead>
                    <tr>
                      <th>{t('文件', 'File')}</th>
                      {comparison && <th>{t('版本差异', 'Changes')}</th>}
                      <th>B</th>
                      <th>SHA-256</th>
                    </tr>
                  </thead>
                  <tbody>
                    {current.manifest.items.map((item) => (
                      <tr key={item.name}>
                        <td>
                          {item.kind === 'report' || item.kind === 'assembly' ? (
                            item.name
                          ) : (
                            <button
                              onClick={() => {
                                if (item.kind === 'archive') {
                                  navigate('gerber');
                                  return;
                                }
                                pickFile(item.name);
                                navigate(item.kind as OutputPage);
                              }}
                            >
                              {item.name}
                            </button>
                          )}
                        </td>
                        {comparison && (
                          <td>
                            <Change row={comparison.items.find((r) => r.name === item.name)} />
                          </td>
                        )}
                        <td>{item.bytes}</td>
                        <td title={item.sha256}>
                          <code>{item.sha256.slice(0, 16)}…</code>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
              {manufacturing?.plots && (
                <>
                  <small>
                    {t(
                      '制板只上传 PCB 目录下的 ZIP。下表为压缩包内的实际文件，可逐层查看。',
                      'Upload only the ZIP under PCB for fabrication. Select an archive member to review its plot.',
                    )}
                  </small>
                  <div className="fab-table">
                    <table>
                      <thead>
                        <tr>
                          <th>{t('压缩包图层', 'Archive layers')}</th>
                          <th>{t('功能', 'Function')}</th>
                          {comparison && <th>{t('版本差异', 'Changes')}</th>}
                          <th>SHA-256</th>
                        </tr>
                      </thead>
                      <tbody>
                        {manufacturing.plots.map((item) => (
                          <tr key={item.name}>
                            <td>
                              <button
                                onClick={() => {
                                  pickFile(item.name);
                                  navigate(item.kind === 'drill' ? 'drill' : 'gerber');
                                }}
                              >
                                {item.archive_name}
                              </button>
                            </td>
                            <td>{item.file_function}</td>
                            {comparison && (
                              <td>
                                <Change
                                  row={comparison.plots.find((r) => r.name === item.archive_name)}
                                />
                              </td>
                            )}
                            <td title={item.sha256}>{item.sha256.slice(0, 16)}…</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </>
              )}
              <p>
                {current.preview_sha256 ? (
                  <>
                    manifest.json · SHA-256　<code>{current.preview_sha256}</code>
                  </>
                ) : (
                  t(
                    '器件未通过自有库校验，暂无交付指纹。',
                    'No release hash. Parts did not pass the library check.',
                  )
                )}
              </p>
              <p>
                {t(
                  '已回读暂存文件的格式标记和校验值。工厂 DFM、工艺选择和签发仍需复核。',
                  'Staged file headers, endings and hashes checked. Review factory DFM, process and approval separately.',
                )}
              </p>
              {published && <pre>{published.files.join('\n')}</pre>}
            </>
          )}
          {(page === 'preflight' || page === 'release' || page === 'individual') && issues}
          {msg && <pre role="status">{msg}</pre>}
          {busy && <p role="status">{t('正在处理…', 'Working…')}</p>}
        </div>
        <footer>
          {jlc && current && !stale && page !== 'individual' && (
            <strong role="status" className={'fab-result ' + (eligible ? 'fab-ok' : 'fab-hold')}>
              {eligible ? t('通过', 'Passed') : t('暂缓交付', 'On hold')} · {errors}{' '}
              {t('错误', 'errors')} · {warnings} {t('警告', 'warnings')}
            </strong>
          )}
          {page === 'individual' ? (
            <button className="primary" disabled={busy || oddKicad} onClick={() => run('export')}>
              {t('导出文件', 'Export files')}
            </button>
          ) : (
            <>
              {page === 'preflight' && (
                <button disabled={busy} onClick={() => run('check')}>
                  {t('运行 DRC', 'Run DRC')}
                </button>
              )}
              {!imported && (
                <button disabled={busy} onClick={() => run('preview')}>
                  {t('运行预检', 'Run preflight')}
                </button>
              )}
              {!imported &&
                (page === 'release' ? (
                  <button
                    className="primary"
                    disabled={busy || !eligible}
                    onClick={() => run('release')}
                  >
                    {t('生成交付包', 'Generate package')}
                  </button>
                ) : (
                  <button className="primary" disabled={busy} onClick={() => navigate('release')}>
                    {t('查看交付清单', 'Review package')}
                  </button>
                ))}
              {imported && (
                <button className="primary" disabled={busy} onClick={() => navigate('individual')}>
                  {t('单项导出', 'Export a file')}
                </button>
              )}
            </>
          )}
        </footer>
      </div>
    </Dialog>
  );
}
