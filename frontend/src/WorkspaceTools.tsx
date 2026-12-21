import { LayerCount } from './LayerCount';
import { useBrief } from './briefModel';
import { BriefInputs } from './TaskBrief';
import { copperKey, defaultThickness } from './stackup';
import { useEffect, useMemo, useRef, useState } from 'react';
import { t } from './i18n';
import { Dialog, Icon } from './shared';
import { docIcon, objectName, type Doc, type Diagnostic, type Obj, type Workspace } from './model';
import { request } from './bridge';
import { diagnosticTarget } from './diagnosticFocus';

export type Command = {
  label: string;
  icon: string;
  action: () => void;
  key?: string;
  disabled?: boolean;
  hint?: string;
};
export type Menu = { title: string; groups: Command[][] };
export function Search({
  menus,
  doc,
  close,
  pick,
}: {
  menus: Menu[];
  doc?: Doc;
  close: () => void;
  pick: (o: Obj) => void;
}) {
  const [query, set] = useState(''),
    [index, choose] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const results = useMemo(() => {
    const words = query.toLowerCase().trim().split(/\s+/);
    const rows = menus.flatMap((m) =>
      m.groups
        .flat()
        .filter((c) => c.label !== '命令目录…')
        .map((c) => ({ ...c, category: m.title })),
    );
    if (doc && query.trim())
      for (const o of doc.data.objects) {
        const label = [o.name || o.number || objectName(o), o.net].filter(Boolean).join(' · ');
        const hint = [o.type, o.id, o.layer, o.value, o.text, o.component_id]
          .filter(Boolean)
          .join(' ');
        if (!words.every((w) => (label + ' ' + hint).toLowerCase().includes(w))) continue;
        rows.push({ label, icon: 'ui/crosshair', action: () => pick(o), category: doc.name, hint });
        if (rows.length > 600) break;
      }
    function score(c: (typeof rows)[number]) {
      const name = c.label.toLowerCase().replace(/…$/, '');
      const info = [name, t(c.label), t(c.category), c.hint, c.key].join(' ').toLowerCase();
      if (!words.every((w) => info.includes(w))) return -1;
      if (c.disabled) return 0;
      if (
        name === query.toLowerCase() ||
        t(c.label).toLowerCase().replace(/…$/, '') === query.toLowerCase()
      )
        return 5;
      if (name.startsWith(words[0])) return 4;
      return 1;
    }
    return rows
      .map((c) => ({ c, score: score(c) }))
      .filter((m) => m.score >= 0)
      .sort((a, b) => b.score - a.score)
      .slice(0, 100)
      .map((m) => m.c);
  }, [menus, doc, query]);
  useEffect(() => {
    input.current?.focus();
  }, []);
  useEffect(() => {
    document.getElementById('command-item-' + index)?.scrollIntoView({ block: 'nearest' });
  }, [index]);
  function run(c?: Command) {
    if (!c || c.disabled) return;
    close();
    c.action();
  }
  return (
    <Dialog title={t('命令目录')} close={close}>
      <div className="wb-search dialog-body">
        <input
          ref={input}
          autoFocus
          role="combobox"
          aria-expanded
          aria-controls="command-options"
          aria-autocomplete="list"
          aria-activedescendant={results[index] ? 'command-item-' + index : undefined}
          value={query}
          placeholder={t('搜索命令、设置、位号或网络', 'Find commands, settings, parts or nets')}
          onChange={(e) => {
            set(e.target.value);
            choose(0);
          }}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing) return;
            if (e.key === 'Enter') {
              e.preventDefault();
              run(results[index]);
            }
            if (results.length && ['ArrowDown', 'ArrowUp'].includes(e.key)) {
              e.preventDefault();
              choose((index + results.length + (e.key === 'ArrowDown' ? 1 : -1)) % results.length);
            }
          }}
        />
        <div className="command-results" role="listbox" id="command-options">
          {results.map((c, i) => (
            <button
              className={'menu-item ' + (index === i ? 'chosen' : '')}
              key={i}
              id={'command-item-' + i}
              role="option"
              aria-selected={i === index}
              disabled={c.disabled}
              onMouseMove={() => choose(i)}
              onClick={() => run(c)}
            >
              <Icon name={c.icon} />
              <span>{t(c.label)}</span>
              <small>{t(c.category)}</small>
              <kbd>{c.key}</kbd>
            </button>
          ))}
          {!results.length && <p>{t('没有匹配项', 'No matches')}</p>}
        </div>
      </div>
    </Dialog>
  );
}
export function TemplateDialog({
  close,
  open,
}: {
  close: () => void;
  open: (op: () => Promise<Workspace>) => Promise<void>;
}) {
  const [name, set] = useState(''),
    [unit, change] = useState('mm'),
    [template, select] = useState('two_layer'), [count, resize] = useState(2);
  const [error, fail] = useState(''),
    [busy, wait] = useState(false);
  const brief = useBrief();
  const [editingBrief, editBrief] = useState(false);
  const fab = brief.policy?.items.manufacturing;
  const size = brief.policy?.items.mechanical;
  const dimensions = [
    size?.width_mm ?? 60,
    size?.height_mm ?? 40,
    size?.thickness_mm ?? defaultThickness(count) / 1e6,
  ];
  function returnToTemplate() {
    if (brief.busy) return;
    if (typeof fab?.layer_count === 'number') resize(fab.layer_count);
    fail('');
    editBrief(false);
  }
  if (editingBrief) {
    return (
      <Dialog title={t('工程模板')} wide close={returnToTemplate}>
        <div className="dialog-body project-brief">
          <BriefInputs model={brief} />
        </div>
        <footer>
          <button disabled={brief.busy} onClick={returnToTemplate}>
            {t('返回工程模板', 'Back to templates')}
          </button>
        </footer>
      </Dialog>
    );
  }
  return (
    <Dialog
      title={t('工程模板')}
      wide
      close={() => {
        if (!busy) close();
      }}
    >
      <form
        onSubmit={async (e) => {
          e.preventDefault();
          if (!brief.valid || busy || !name.trim()) return;
          wait(true);
          try {
            await open(() => request('project.create', {
              template: template === 'two_layer' && count !== 2 ? 'multi_layer' : template,
              name: name.trim(),
              unit,
              ...(template !== 'sheet' && (count !== 2 || brief.policy) && { layer_count: count }),
              ...(brief.policy && { brief: brief.policy }),
            }));
            close();
          } catch (e) {
            fail(String(e));
          } finally {
            wait(false);
          }
        }}
      >
        <div className="dialog-body">
          <button
            className="template-brief"
            type="button"
            disabled={busy}
            onClick={() => editBrief(true)}
          >
            <Icon name="ui/workflow" size={15} />
            {t('设计需求', 'Design requirements')} · {brief.summary}
            {!brief.enabled && !brief.missing.length && t('（未启用）', ' (off)')}
            <Icon name="ui/chevron-right" />
          </button>
          {!brief.valid && (
            <p role="alert">{t('创建工程前请先检查需求。', 'Check the brief before creating the project.')}</p>
          )}
          <div className="theme-cards">
            {[
              ['sheet', t('空白原理图', 'Blank schematic'), 'eda/sch-doc'],
              ['two_layer', count === 2 ? t('双层 PCB', 'Two-layer PCB') : count + t(' 层 PCB','-layer PCB'), 'eda/pcb-doc'],
              ['multi_sheet', t('多页工程', 'Multi-sheet project'), 'ui/files'],
            ].map(([id, label, icon]) => (
              <button
                type="button"
                key={id}
                aria-pressed={template === id}
                onClick={() => select(id)}
              >
                <Icon name={icon} size={26} />
                {label}
              </button>
            ))}
          </div>
          {template !== 'sheet' && (
            <LayerCount
              count={count}
              resize={resize}
              disabled={fab?.state === 'required' && fab.layer_count != null}
            />
          )}
          <label>
            {t('工程名称', 'Project name')}
            <input
              required
              autoFocus
              value={name}
              onChange={(e) => set(e.target.value)}
              placeholder="Main"
            />
          </label>
          <label>
            {t('文档单位', 'Document units')}
            <select value={unit} onChange={(e) => change(e.target.value)}>
              <option>mm</option>
              <option>mil</option>
            </select>
          </label>
          <p>
            {name || 'Main'}.SchDoc{' '}
            {template !== 'sheet' && ' · ' + (name || 'Main') + '.PcbDoc · ' + dimensions.join(' × ') + ' mm'}
          </p>
          {template === 'multi_sheet' && (
            <p>
              {t(
                '另建 Power 和 IO 两张图纸。板图关联主图，各页独立提取网络。',
                'Power and IO are separate sheets with independent netlists. The PCB links to the main sheet.',
              )}
            </p>
          )}
          {error && <p role="alert">{error}</p>}
        </div>
        <footer>
          <button type="button" disabled={busy} onClick={close}>
            {t('取消', 'Cancel')}
          </button>
          <button className="primary" disabled={busy || !name.trim() || !brief.valid}>
            {t('创建工程', 'Create project')}
          </button>
        </footer>
      </form>
    </Dialog>
  );
}

type Target = { doc: Doc; id: string };
type LinkPreview = {
  matched: number;
  previous: string | null;
  source: string;
  board_revision: number;
};
type Pin = { reference: string; pin: string; object_id: string; name: string };
type Net = { name: string; pins: Pin[] };
function related(sheet: Doc, board: Doc) {
  const id = board.data.source_sheet;
  return !!id && [sheet.data.design_id, sheet.id, sheet.path].includes(id);
}
export function ProjectPanel({
  doc,
  docs,
  close,
  openFile,
  refresh,
  focus,
  selection,
  show,
}: {
  doc?: Doc;
  docs: Doc[];
  close: () => void;
  openFile: () => Promise<void>;
  refresh: () => Promise<void>;
  focus: (target: Target) => void;
  selection: string[];
  show: (s: string) => void;
}) {
  const sheets = docs.filter((d) => d.kind === 'sch');
  const boards = docs.filter((d) => d.kind === 'pcb' && !d.data.imported_kicad);
  const [sheetId, switchSheet] = useState(
    doc?.kind === 'sch' ? doc.id : doc && sheets.find((s) => related(s, doc))?.id,
  );
  const sheet = sheets.find((s) => s.id === sheetId) ?? sheets[0];
  const [boardId, switchBoard] = useState(
    doc?.kind === 'pcb' ? doc.id : sheet && boards.find((d) => related(sheet, d))?.id,
  );
  const board = boards.find((d) => d.id === boardId) ?? boards[0];
  const linked = sheet && board && related(sheet, board);
  const [report, update] = useState<Net[]>([]),
    [query, search] = useState('');
  const [message, notify] = useState(''),
    [preview, review] = useState<LinkPreview>(),
    [error, fail] = useState('');
  const [focused, setFocused] = useState('');
  const [busy, wait] = useState(false);
  const target = {
    document_id: sheet?.id,
    expected_revision: sheet?.revision,
    board_id: board?.id,
    board_revision: board?.revision,
  };
  useEffect(() => {
    let live = true;
    review(undefined);
    notify('');
    fail('');
    update([]);
    setFocused('');
    if (sheet)
      request<{ nets: Net[] }>('sheet.netlist', {
        document_id: sheet.id,
        expected_revision: sheet.revision,
      })
        .then((r) => {
          if (live) update(r.nets);
        })
        .catch((e) => {
          if (live) fail(String(e));
        });
    return () => {
      live = false;
    };
  }, [sheet?.id, sheet?.revision, board?.id, board?.revision]);
  const footprints = new Map(
    board?.data.objects.filter((o) => o.type === 'footprint').map((o) => [o.source_instance, o]),
  );
  const components = new Map(
    sheet?.data.objects.filter((o) => o.type === 'component').map((o) => [o.id, o]),
  );
  const pads = new Map(
    board?.data.objects
      .filter((o) => o.type === 'pad')
      .map((o) => [String(o.parent) + '/' + (o.land_id || o.number), o]),
  );
  const allRows = report.flatMap((n) =>
    n.pins.flatMap((pin) => {
      const fp = linked ? footprints.get(pin.object_id) : undefined;
      const c = components.get(pin.object_id);
      const models = sheet.data.models as
        | Record<
            string,
            {
              manifest?: {
                facets?: { land?: { pin_pad_map?: { symbol_pin: string; land_pad: string }[] } };
              };
            }
          >
        | undefined;
      const lands =
        models?.[String(c?.model_key)]?.manifest?.facets?.land?.pin_pad_map?.filter(
          (m) => m.symbol_pin === pin.pin,
        ) ?? [];
      return (lands.length ? lands : [{ land_pad: '' }]).map(({ land_pad }) => {
        const pad = fp && land_pad ? pads.get(fp.id + '/' + land_pad) : undefined;
        return {
          key: JSON.stringify([pin.object_id, pin.pin, land_pad]),
          net: n.name,
          pin,
          pad,
          fp,
          c,
        };
      });
    }),
  );
  const rows = allRows.filter((r) =>
    [r.pin.reference + '-' + r.pin.pin, r.pin.name, r.net, r.c?.component_id, r.pad?.name]
      .join(' ')
      .toLowerCase()
      .includes(query.trim().toLowerCase()),
  );
  const row =
    rows.find((r) => r.key === focused) ??
    rows.find((r) => r.pad && selection.includes(r.pad.id)) ??
    rows.find((r) => [r.c?.id, r.fp?.id].some((id) => id && selection.includes(id))) ??
    rows[0];
  const siblings = allRows.filter((r) => r.net === row?.net);
  async function link() {
    wait(true);
    try {
      if (!preview) {
        review(await request<LinkPreview>('project.link_board', { ...target, preview: true }));
        return;
      }
      await request('project.link_board', { ...target, preview: false });
      await refresh();
      notify(t('已更新关联', 'Linked'));
    } catch (e) {
      fail(String(e));
    } finally {
      wait(false);
    }
  }
  return (
    <Dialog title={t('图纸与模块')} wide close={close}>
      <div className="wb-project">
        <aside>
          <h3>{t('工程文件', 'Project files')}</h3>
          {docs.map((d) => (
            <button
              key={d.id}
              onClick={() => focus({ doc: d, id: '' })}
              className={doc?.id === d.id ? 'chosen' : ''}
            >
              <Icon name={docIcon(d.kind)} />
              {d.name}
            </button>
          ))}
          <button onClick={openFile}>
            <Icon name="ui/folder-open" />
            {t('从磁盘打开', 'Open from disk')}
          </button>
          <h3>{t('库依赖', 'Library dependencies')}</h3>
          {[...components.values()].map((o) => (
            <button key={o.id} onClick={() => focus({ doc: sheet, id: o.id })}>
              <b>{o.name}</b>
              <small>{String(o.component_id || t('未绑定', 'Unbound'))}</small>
            </button>
          ))}
        </aside>
        <section>
          <header>
            <label>
              {t('原理图', 'Schematic')}
              <select
                disabled={busy}
                value={sheet?.id ?? ''}
                onChange={(e) => switchSheet(e.target.value)}
              >
                {sheets.map((d) => (
                  <option key={d.id} value={d.id}>
                    {d.name}
                  </option>
                ))}
              </select>
            </label>
            <Icon name="ui/link-2" />
            <label>
              PCB
              <select
                disabled={busy}
                value={board?.id ?? ''}
                onChange={(e) => switchBoard(e.target.value)}
              >
                {boards.map((d) => (
                  <option key={d.id} value={d.id}>
                    {d.name}
                  </option>
                ))}
              </select>
            </label>
            {sheet &&
              board &&
              (linked ? (
                <b>{t('已关联', 'Linked')}</b>
              ) : (
                <button disabled={busy || board.read_only} onClick={link}>
                  {preview ? t('确认关联', 'Confirm link') : t('核对关联', 'Verify link')}
                </button>
              ))}
          </header>
          {preview && (
            <p>
              {t('已核对封装', 'Verified footprints')} {preview.matched} · {preview.previous || '—'}{' '}
              → {preview.source}
            </p>
          )}
          {error && <p role="alert">{error}</p>}
          {message && <p>{message}</p>}
          {!sheet ? (
            <p>{t('先打开原理图或创建工程。', 'Open a schematic or create a project.')}</p>
          ) : (
            <>
              <div className="wb-between">
                <h2>
                  {t('引脚联动', 'Cross-probe')} · {report.length} {t('个网络', 'nets')}
                </h2>
                <input
                  type="search"
                  placeholder={t('网络、引脚或位号', 'Net, pin or reference')}
                  value={query}
                  onChange={(e) => search(e.target.value)}
                />
                {sheet.id === doc?.id && (
                  <button onClick={() => show('pcb')}>
                    {t('预览 PCB 变更', 'Preview PCB changes')}
                  </button>
                )}
              </div>
              <div className="wb-pair">
                <section>
                  <h3>
                    {row?.net || '—'} · {t('连接引脚', 'Pins')}
                  </h3>
                  {siblings.map(({ pin, key }) => (
                    <button
                      key={key}
                      aria-pressed={row?.key === key}
                      onClick={() => {
                        search('');
                        setFocused(key);
                      }}
                    >
                      {pin.reference}-{pin.pin}　{pin.name}
                    </button>
                  ))}
                  {row?.c && (
                    <button
                      className="primary"
                      onClick={() => focus({ doc: sheet, id: row.c!.id })}
                    >
                      {t('定位原理图', 'Locate in schematic')}
                    </button>
                  )}
                </section>
                <section>
                  <h3>
                    {row?.fp?.name} ·{' '}
                    {String(row?.fp?.library || t('未匹配封装', 'No matching footprint'))}
                  </h3>
                  {row?.fp && (
                    <LandPreview objects={board.data.objects} fp={row.fp} pad={row.pad} />
                  )}
                  {row?.pad && (
                    <button
                      className="primary"
                      onClick={() => focus({ doc: board, id: row.pad!.id })}
                    >
                      {t('定位焊盘', 'Locate pad')} {row.pad.name}
                    </button>
                  )}
                </section>
              </div>
              <div className="table-scroll">
                <table>
                  <thead>
                    <tr>
                      <th>{t('网络', 'Net')}</th>
                      <th>{t('引脚', 'Pin')}</th>
                      <th>{t('焊盘', 'Pad')}</th>
                      <th>{t('板图网络', 'PCB net')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map((r) => (
                      <tr
                        key={r.key}
                        className={r.key === row?.key ? 'chosen' : ''}
                        onClick={() => setFocused(r.key)}
                      >
                        <td>{r.net}</td>
                        <td>
                          <button onClick={() => setFocused(r.key)}>
                            {r.pin.reference}-{r.pin.pin} · {r.pin.name}
                          </button>
                        </td>
                        <td>{r.pad?.name || '—'}</td>
                        <td>
                          {r.pad?.net || '—'}
                          {r.pad && r.pad.net !== r.net ? ' ⚠' : ''}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </>
          )}
        </section>
      </div>
    </Dialog>
  );
}
function LandPreview({ objects, fp, pad }: { objects: Obj[]; fp: Obj; pad?: Obj }) {
  const pads = objects.filter((o) => o.type === 'pad' && o.parent === fp.id);
  const edge = Math.max(
    1,
    ...pads.map(
      (o) => Math.max(Math.abs(o.x - fp.x), Math.abs(o.y - fp.y)) + Math.max(o.w || 0, o.h || 0),
    ),
  );
  return (
    <svg viewBox="-100 -100 200 200" aria-label={t('焊盘映射', 'Pad mapping')}>
      {pads.map((o) => {
        const k = 95 / edge,
          w = (o.w || 0) * k,
          h = (o.h || 0) * k;
        return (
          <rect
            key={o.id}
            width={w}
            height={h}
            x={-w / 2}
            y={-h / 2}
            rx="1"
            fill={o.id === pad?.id ? '#61e3cd' : '#e8b76c'}
            transform={
              'translate(' +
              [(o.x - fp.x) * k, (fp.y - o.y) * k].join(' ') +
              ') rotate(' +
              -(o.rotation || 0) +
              ')'
            }
          >
            <title>{o.name}</title>
          </rect>
        );
      })}
    </svg>
  );
}

export type Check = { document_id: string; revision: number; diagnostics: Diagnostic[] };
export function ReviewRecord({
  report,
  old,
  index: at,
  doc,
  close,
  locate,
  validate,
  filter,
  update,
}: {
  report: Check;
  old?: Check;
  index: number;
  filter: string;
  update: (change: { at?: number; filter?: string }) => void;
  doc: Doc;
  close: () => void;
  locate: (d: Diagnostic, r: Check) => void;
  validate: () => void;
}) {
  const [notes, setNotes] = useState<Record<string, string>>({});
  const [error, fail] = useState(''),
    current = report.diagnostics[at];
  const prefix = [
    'pcbcraft.review',
    doc.data.design_id || doc.path || doc.id,
    report.revision,
  ].join('.');
  useEffect(() => {
    try {
      const obj = JSON.parse(localStorage.getItem(prefix) || '{}');
      if (!obj || typeof obj !== 'object' || Object.values(obj).some((v) => typeof v !== 'string'))
        throw Error();
      setNotes(obj);
    } catch {
      fail(t('复核记录读取失败', 'Could not load notes'));
    }
  }, [prefix]);
  const key =
    current &&
    JSON.stringify([current.code, current.object_id, current.locations_nm, current.message]);
  const [memo, change] = useState('');
  useEffect(() => {
    change(notes[key] ?? '');
  }, [notes, key]);
  const stale = report.document_id !== doc.id || report.revision !== doc.revision;
  const rows = report.diagnostics
    .map((item, i) => ({ item, i }))
    .filter(({ item }) =>
      (item.code + ' ' + item.message).toLowerCase().includes(filter.toLowerCase()),
    );
  return (
    <Dialog title={t('检查队列与复核')} close={close} wide>
      <div className="dialog-body wb-review">
        <div className="wb-between">
          <h2>
            {doc.name} · R{report.revision}
          </h2>
          <button onClick={validate}>{t('重新检查', 'Recheck')}</button>
        </div>
        {old && old.document_id === report.document_id && (
          <details open>
            <summary>
              {t('对照上次检查', 'Previous check')} · R{old.revision} → R{report.revision}
            </summary>
            <table>
              <tbody>
                {Array.from(
                  new Set([...old.diagnostics, ...report.diagnostics].map((d) => d.code)),
                ).map((code) => (
                  <tr key={code}>
                    <td>{code}</td>
                    <td>
                      {old.diagnostics.filter((d) => d.code === code).length} →{' '}
                      {report.diagnostics.filter((d) => d.code === code).length}
                    </td>
                    <td>{old.diagnostics.find((d) => d.code === code)?.message}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </details>
        )}
        {stale && (
          <p role="alert">
            {t('结果已过期，请重新检查', 'Results are stale. Run the check again.')}
          </p>
        )}
        <div className="wb-columns">
          <nav>
            <input
              type="search"
              value={filter}
              onChange={(e) => {
                const filter = e.target.value;
                const found = report.diagnostics.findIndex((d) =>
                  (d.code + ' ' + d.message).toLowerCase().includes(filter.toLowerCase()),
                );
                update(found >= 0 ? { filter, at: found } : { filter });
              }}
              placeholder={t('筛选检查结果', 'Filter results')}
            />
            {rows.map(({ item, i }) => (
              <button key={i} onClick={() => update({ at: i })} aria-pressed={at === i}>
                <b>{item.code}</b>
                <small>{item.message}</small>
              </button>
            ))}
          </nav>
          {!rows.length && (
            <p>
              {report.diagnostics.length
                ? t('没有匹配项', 'No matching results')
                : t('检查通过', 'Checks passed')}
            </p>
          )}
          {current && rows.length > 0 && (
            <section>
              <h2>{current.code}</h2>
              <p>{current.message}</p>
              <button
                disabled={stale || !diagnosticTarget(doc, current)}
                onClick={() => locate(current, report)}
              >
                <Icon name="ui/crosshair" />
                {t('定位到画布', 'Locate on canvas')}
              </button>
              <label>
                {t('复核理由', 'Review notes')}
                <textarea value={memo} onChange={(e) => change(e.target.value)} />
              </label>
              <p>
                {t(
                  '仅关联本次检查和修订。记录不会忽略问题或允许交付。',
                  'Notes apply to this revision and do not suppress issues or allow release.',
                )}
              </p>
              {error && <p role="alert">{error}</p>}
              <button
                disabled={stale || !memo.trim() || notes[key] === memo}
                onClick={() => {
                  try {
                    const next = { ...notes, [key]: memo };
                    localStorage.setItem(prefix, JSON.stringify(next));
                    setNotes(next);
                    fail('');
                  } catch {
                    fail(t('无法保存复核记录', 'Could not store notes'));
                  }
                }}
              >
                {notes[key] === memo ? t('已记录', 'Recorded') : t('记录复核', 'Save note')}
              </button>
            </section>
          )}
        </div>
      </div>
    </Dialog>
  );
}
export function RuleTrace({
  doc,
  track,
  show,
}: {
  doc: Doc;
  track: Obj;
  show: (s: string) => void;
}) {
  const [rule, set] = useState<{
    net_class?: string;
    effective?: Record<string, number>;
    matched_scopes?: string[];
  }>();
  useEffect(() => {
    let live = true;
    set(undefined);
    request('board.rules_report', {
      document_id: doc.id,
      expected_revision: doc.revision,
      net: track.net,
      layer: copperKey(track.layer || 'F.Cu'),
    })
      .then((r) => {
        if (live) set(r);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [doc.id, doc.revision, track.net, track.layer]);
  const value = (n?: number) => (n !== undefined ? (n / 1e6).toFixed(3) + ' mm' : '—');
  return (
    <div className="wb-effective">
      <header>
        <b>{t('线宽来源', 'Width source')}</b>
        <button onClick={() => show('widthReview')}>{t('线宽复核', 'Width review')}</button>
      </header>
      <div>
        {t('实际线宽', 'Actual')}
        <b>{value(track.width)}</b>
      </div>
      <div>
        {t('生效规则', 'Effective rules')}
        <b>{rule?.matched_scopes?.join(' · ') || rule?.net_class || '—'}</b>
      </div>
      <div>
        {t('最小线宽', 'Minimum')}
        <b>{value(rule?.effective?.min_track_width)}</b>
      </div>
      <div>
        {t('首选线宽', 'Preferred')}
        <b>{value(rule?.effective?.preferred_track_width)}</b>
      </div>
      <button onClick={() => show('widths')}>
        {t('连续性与缩颈', 'Continuity and neck-down')}
      </button>
    </div>
  );
}
