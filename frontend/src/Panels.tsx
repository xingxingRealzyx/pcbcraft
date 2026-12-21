import { LayerCount } from './LayerCount';
import { copperKey, copperNames, copperSpan, defaultThickness, displayCopper } from './stackup';
import { t as uiText } from './i18n';
import { t } from './i18n';
import { lengthText, unitName, parseLength } from './preferences';
import { RuleTrace } from './WorkspaceTools';
import type { Placement } from './PartsPicker';
import { useEffect, useLayoutEffect, useState } from 'react';
import {
  MM,
  docIcon,
  boardLayers,
  canEditBoardField,
  facets,
  labels,
  mm,
  newKinds,
  objectName,
  types,
  trackOptions,
  type Doc,
  type Facet,
  type Kind,
  type Obj,
  type Workspace,
} from './model';
import { LibraryAssets } from './LibraryAssets';
import { DataRow, Dialog, Icon } from './shared';
export const isLibrary = (d?: Doc) => d?.kind === 'libpkg' || d?.kind === 'intlib';
export const isModelDoc = (d?: Doc) => d?.kind === 'schlib' || d?.kind === 'pcblib' || isLibrary(d);
export function Home({
  documents,
  create,
  open,
  example,
  activate,
  stickhub,
  jump,
}: {
  jump: (target: string) => void;
  documents: Doc[];
  create: (k: Kind) => void;
  open: () => void;
  example: (s: string) => void;
  activate: (d: Doc) => void;
  stickhub: boolean;
}) {
  return (
    <main className="home-page">
      <div className="home-heading wb-between">
        <h1>{t('工程工作台', 'Workspace')}</h1>
        <button onClick={() => jump('guide')}>
          <Icon name="ui/workflow" />
          {t('工作台指南', 'Workbench guide')}
        </button>
        <button onClick={() => jump('recovery')}>
          <Icon name="ui/clock-3" />
          {t('恢复中心', 'Recovery')}
        </button>
        <button onClick={open}>
          <Icon name="ui/folder-open" />
          {t('打开文件', 'Open file')}
        </button>
        <button className="primary" onClick={() => jump('template')}>
          <Icon name="ui/plus" />
          {t('新建工程', 'New project')}
        </button>
      </div>
      <div className="wb-hero">
        <div>
          <small>
            PCBCraft　 /　{' '}
            {documents.length
              ? t('最近打开', 'Open documents')
              : t('本地工作区', 'Local workspace')}
          </small>
          <h1>{documents.at(-1)?.name || t('从原理图到 PCB', 'Schematic to PCB')}</h1>
          <p>
            {documents.length
              ? documents.length +
                ' ' +
                t('个打开的文档', 'open documents') +
                '　/　' +
                documents.filter((d) => d.dirty).length +
                ' ' +
                t('未保存', 'unsaved')
              : t(
                  '选择文档类型，也可以从多层板工程模板开始。',
                  'Choose a document or start with a multilayer project template.',
                )}
          </p>
          <button
            onClick={() =>
              documents.length ? activate(documents[documents.length - 1]) : jump('template')
            }
          >
            {documents.length
              ? t('继续设计', 'Continue editing')
              : t('选择模板', 'Choose template')}
            <Icon name="ui/arrow-right" />
          </button>
        </div>
        <svg viewBox="0 0 420 188" aria-hidden="true">
          <g transform="translate(205 96) rotate(-14) skewX(16)">
            <rect
              x="-158"
              y="-83"
              width="316"
              height="171"
              rx="16"
              fill="#102337"
              stroke="#377278"
              strokeWidth="3"
            />
            <rect
              x="-158"
              y="-89"
              width="316"
              height="171"
              rx="16"
              fill="#115356"
              stroke="#65b9a6"
            />
            {[-1, 1].map((i) => (
              <g key={i} transform={'scale(' + i + ' ' + i + ')'}>
                {Array.from({ length: 9 }, (_, j) => (
                  <g key={j}>
                    <path
                      d={
                        'M20 ' +
                        (-26 + j * 6) +
                        'H' +
                        (46 + 4 * j) +
                        'L' +
                        (74 + 4 * j) +
                        ' ' +
                        (-54 + j * 6) +
                        'H132'
                      }
                      stroke={j % 3 ? '#50a890' : '#96c49a'}
                      fill="none"
                      strokeWidth="1.8"
                    />
                    <rect x="124" y={-57 + j * 6} width="18" height="4" rx="1" fill="#e1bd82" />
                    <rect x="32" y={-27 + j * 6} width="16" height="3.6" fill="#c7cfd9" />
                    <rect x={-25 + 6 * j} y={-52} width="4" height="16" fill="#c7cfd9" />
                  </g>
                ))}
                {[-1, 1].map((y) => (
                  <circle
                    key={y}
                    cx="141"
                    cy={y === 1 ? 63 : -72}
                    r="7"
                    fill="#0c2435"
                    stroke="#e7c485"
                    strokeWidth="4"
                  />
                ))}
                <path d="M-23 -44V-63H53L77 -39" stroke="#82d3b9" fill="none" strokeWidth="2" />
                <rect x="83" y="38" width="34" height="15" rx="2" fill="#15243a" stroke="#abb3ad" />
              </g>
            ))}
            <rect x="-38" y="-40" width="76" height="80" rx="5" fill="#112031" stroke="#718393" />
            <circle cx="-29" cy="-31" r="3" fill="#819297" />
          </g>
        </svg>
      </div>
      <div className="section-line">
        <h3>{t('新建文档', 'New document')}</h3>
        <button onClick={() => jump('project')}>{t('图纸与模块', 'Project files')}</button>
      </div>
      <div className="doc-table-head">
        <span>{uiText('文档类型')}</span>
        <span>{uiText('文件扩展名')}</span>
        <span>{uiText('编辑内容')}</span>
        <span />
      </div>
      <div className="doc-types">
        {newKinds.map((k) => (
          <button key={k} onClick={() => create(k)}>
            <Icon name={docIcon(k)} size={22} />
            <b>{uiText(types[k].title)}</b>
            <code>.{types[k].ext}</code>
            <span>{uiText(types[k].description)}</span>
            <Icon name="ui/chevron-right" size={14} />
          </button>
        ))}
      </div>
      {documents.length > 0 && (
        <>
          <div className="section-line">
            <h3>{uiText('当前工作区')}</h3>
            <button onClick={open}>
              <Icon name="ui/folder-open" />
              {uiText('打开文件')}
            </button>
          </div>
          <div className="doc-types recent">
            {documents.map((d) => (
              <button key={d.id} onClick={() => activate(d)}>
                <Icon name={docIcon(d.kind)} />
                <strong>{d.name}</strong>
                <small>{d.path || uiText('尚未保存')}</small>
              </button>
            ))}
          </div>
        </>
      )}
      <div className="section-line">
        <h3>{uiText('示例工程')}</h3>
      </div>
      <div className="examples">
        <button onClick={() => example('ne555')}>
          <Icon name="eda/pkg-doc" size={27} />
          <div>
            <strong>TimingParts</strong>
            <span>{uiText('NE555 · 五项器件模型与集成库')}</span>
          </div>
          <Icon name="ui/arrow-up-right" size={16} />
        </button>
        {stickhub && (
          <button onClick={() => example('stickhub')}>
            <Icon name="eda/pcb-doc" size={27} />
            <div>
              <strong>StickHub</strong>
              <span>{uiText('KiCad PCB · 布局与层叠')}</span>
            </div>
            <Icon name="ui/arrow-up-right" size={16} />
          </button>
        )}
      </div>
    </main>
  );
}
export function NewDialog({
  initial,
  templates,
  close,
  submit,
}: {
  initial: Kind;
  templates: () => void;
  close: () => void;
  submit: (kind: Kind, name: string, count: number) => Promise<void>;
}) {
  const [count, resize] = useState(2);
  const [kind, setKind] = useState(initial),
    [name, setName] = useState(''),
    [busy, setBusy] = useState(false),
    [failure, setFailure] = useState('');
  return (
    <Dialog title={uiText('新建文档')} close={close}>
      <form
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          try {
            setFailure('');
            await submit(kind, name.trim(), count);
          } catch (e) {
            setFailure(String(e));
          } finally {
            setBusy(false);
          }
        }}
      >
        <div className="dialog-body">
          <div className="kind-list">
            {newKinds.map((k) => (
              <button
                type="button"
                className={k === kind ? 'chosen' : ''}
                key={k}
                onClick={() => setKind(k)}
              >
                <Icon name={docIcon(k)} />
                <strong>{uiText(types[k].title)}</strong>
                <code>.{types[k].ext}</code>
              </button>
            ))}
          </div>
          <button type="button" className="wb-template-link" onClick={templates}>
            <Icon name="ui/files" />
            {t('从工程模板新建', 'Use a project template')}
          </button>
          <div className="other-kind">
            <small>{uiText('其他库类型')}</small>
            <button
              type="button"
              className={kind === 'dblib' ? 'chosen' : ''}
              onClick={() => setKind('dblib')}
            >
              <Icon name="ui/database" />
              {uiText('数据库库')} <code>.DbLib</code>
            </button>
          </div>
          {kind === 'pcb' && <LayerCount count={count} resize={resize}/>}
          <label>
            {uiText('文件名称')}
            <input
              autoFocus
              value={name}
              placeholder={'Untitled.' + types[kind].ext}
              onChange={(e) => setName(e.target.value)}
            />
          </label>
          {failure && (
            <p className="alert" role="alert">
              {failure}
            </p>
          )}
        </div>
        <footer>
          <button type="button" onClick={close}>
            {uiText('取消')}
          </button>
          <button disabled={busy} className="primary">
            {uiText('创建')}
            {uiText(types[kind].title)}
          </button>
        </footer>
      </form>
    </Dialog>
  );
}
export function Sidebar({
  workspace,
  doc,
  home,
  activate,
  selection,
  select,
  layer,
  setLayer,
  hidden,
  toggleLayer,
  viewModel,
  stackup,
  showCopper,
  openNew,
  refresh,
  notify,
  commands,
  jump,
  focusObjects,
}: {
  jump: (target: string) => void;
  focusObjects: (ids: string[]) => void;
  commands: () => void;
  refresh: () => Promise<void>;
  notify: (s: string) => void;
  workspace: Workspace;
  doc?: Doc;
  home: () => void;
  activate: (d: Doc) => void;
  selection: string[];
  select: (ids: string[]) => void;
  layer: string;
  setLayer: (l: string) => void;
  hidden: Set<string>;
  toggleLayer: (l: string) => void;
  viewModel: (f: Facet) => void;
  stackup: () => void;
  showCopper: (only?:string) => void;
  openNew: (k: Kind) => void;
}) {
  const [filter, setFilter] = useState(''),
    [tab, setTab] = useState('工程'),
    [cap, setCap] = useState(100);
  useLayoutEffect(() => {
    setFilter('');
    setCap(100);
  }, [doc?.id]);
  const ls = boardLayers(doc),
    objects = doc?.data.objects || [];
  const nets = new Map<string, Obj[]>();
  if (tab === '网络' && doc?.kind === 'pcb')
    for (const o of objects) {
      if (!o.net || !o.net.toLowerCase().includes(filter.toLowerCase())) continue;
      if (!nets.has(o.net)) nets.set(o.net, []);
      nets.get(o.net)!.push(o);
    }
  const filtered = objects.filter(
    (o) =>
      !filter ||
      [o.type, o.name, o.number, o.net, o.id]
        .join(' ')
        .toLowerCase()
        .includes(filter.toLowerCase()),
  );
  return (
    <aside className="sidebar">
      <div className="panel-heading">
        <Icon name="ui/folder-tree" />
        <b>{uiText('工作区')}</b>
        <button className="icon-button" title={uiText('新建文档')} onClick={() => openNew('sch')}>
          <Icon name="ui/file-plus-2" size={15} />
        </button>
      </div>
      <div className="panel-tabs">
        {(doc?.kind === 'pcb' ? ['工程', '图层', '网络', '对象'] : ['工程', '对象']).map((t) => (
          <button
            key={t}
            className={t === tab ? 'chosen' : ''}
            onClick={() => {
              setTab(t);
              setFilter('');
              setCap(100);
            }}
          >
            {uiText(t)}
          </button>
        ))}
      </div>
      <div className="side-scroll">
        {(tab === '工程' || (!ls.length && tab !== '对象')) && (
          <>
            <div className="tree-title">
              <Icon name="ui/chevron-down" size={12} />
              {uiText('本地工作区')}
            </div>
            <button className={'tree-row indent ' + (!doc ? 'chosen' : '')} onClick={home}>
              <Icon name="ui/panels-top-left" />
              {uiText('文档工作台')}
            </button>
            {workspace.documents.map((d) => (
              <button
                key={d.id}
                title={d.path || d.name}
                className={'tree-row indent ' + (d.id === doc?.id ? 'chosen' : '')}
                onClick={() => activate(d)}
              >
                <Icon name={docIcon(d.kind)} />
                <span>{d.name}</span>
                {d.dirty && <i className="dirty" />}
              </button>
            ))}
            {!doc && (
              <>
                <button className="tree-row indent" onClick={commands}>
                  <Icon name="ui/list-tree" />
                  {uiText('工作页与命令目录')}
                </button>
                <div className="side-section">{uiText('其他库类型')}</div>
                <button className="tree-row" onClick={() => openNew('dblib')}>
                  <Icon name="ui/database" />
                  {uiText('数据库库')} <small>.DbLib</small>
                </button>
              </>
            )}
            {doc && (doc.kind === 'schlib' || doc.kind === 'pcblib') && (
              <LibraryAssets key={doc.id} doc={doc} notify={notify} refresh={refresh} />
            )}
            {isModelDoc(doc) && (
              <>
                <div className="side-section">{uiText('器件模型')}</div>
                {facets.map(([k, t, i]) => (
                  <button className="tree-row" key={k} onClick={() => viewModel(k)}>
                    <Icon name={i} />
                    {uiText(t)}
                  </button>
                ))}
              </>
            )}
            {!!doc && ['sch', 'pcb'].includes(doc.kind) && (
              <button className="tree-row" onClick={() => jump('project')}>
                <Icon name="ui/link-2" />
                {t('引脚联动与库依赖', 'Cross-probe & libraries')}
              </button>
            )}
          </>
        )}
        {['工程', '图层'].includes(tab) && ls.length > 0 && (
          <>
            <div className="side-section">{uiText('图层')}</div>
            {doc?.kind === 'pcb' && <button className="tree-row" onClick={stackup}>
              <Icon name="ui/list-tree" />{t('叠层管理', 'Layer stack')} · {copperNames(doc.data).length}L
            </button>}
            {doc?.kind === 'pcb' && copperNames(doc.data).length > 2 && <div className="stack-visibility">
              <button disabled={!copperNames(doc.data).includes(copperKey(layer))}
                onClick={()=>showCopper(layer)}>{t('仅当前铜层','Isolate copper')}</button>
              <button onClick={()=>showCopper()}>{t('全部铜层','All copper')}</button>
            </div>}
            {ls.map((l, i) => {
              const n = typeof l === 'string' ? l : l.name;
              return (
                <div className={'layer-row ' + (n === layer ? 'chosen' : '')} key={n}>
                  <button
                    title={hidden.has(n) ? uiText('显示图层') : uiText('隐藏图层')}
                    onClick={() => toggleLayer(n)}
                  >
                    <Icon name={'ui/' + (hidden.has(n) ? 'eye-off' : 'eye')} size={14} />
                  </button>
                  <button onClick={() => setLayer(n)}>
                    <i
                      style={{
                        background:
                          typeof l === 'string'
                            ? ['#c27a60', '#6f93b8', '#e0ba78', '#8a946f'][i % 4]
                            : l.color,
                      }}
                    />
                    {n}
                  </button>
                </div>
              );
            })}
          </>
        )}
        {tab === '网络' && doc?.kind === 'pcb' && (
          <>
            <label className="search-field">
              <Icon name="ui/search" />
              <input
                placeholder={t('按名称搜索网络', 'Find nets')}
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
              />
            </label>
            <div className="wb-between net-links">
              <b>
                {nets.size} {t('个网络', 'nets')}
              </b>
              <button onClick={() => jump('connections')}>{t('连通性', 'Connectivity')}</button>
            </div>
            {[...nets]
              .sort(([a], [b]) => a.localeCompare(b))
              .slice(0, cap)
              .map(([net, items]) => (
                <button
                  className={'tree-row ' + (selection.includes(items[0].id) ? 'chosen' : '')}
                  key={net}
                  onClick={() => focusObjects(items.map((o) => o.id))}
                >
                  <Icon name="ui/git-branch" size={14} />
                  <span>{net}</span>
                  <small>
                    {items.filter((o) => o.type === 'pad').length} {t('焊盘', 'pads')}
                  </small>
                </button>
              ))}
            {nets.size > cap && (
              <button onClick={() => setCap(cap + 100)}>{t('显示更多', 'Show more')}</button>
            )}
          </>
        )}
        {tab === '对象' && (
          <>
            <label className="search-field">
              <Icon name="ui/search" size={14} />
              <input
                aria-label={uiText('筛选对象')}
                placeholder={uiText('筛选对象、编号或网络')}
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
              />
            </label>
            <div className="side-section">
              {filtered.length} {uiText('个对象')}
            </div>
            {filtered.slice(0, cap).map((o) => (
              <button
                className={'tree-row ' + (selection.includes(o.id) ? 'chosen' : '')}
                title={o.id}
                key={o.id}
                onClick={() => select([o.id])}
              >
                <Icon
                  name={
                    'ui/' +
                    (o.type === 'pad'
                      ? 'circle-dot'
                      : o.type === 'track' || o.type === 'wire'
                        ? 'route'
                        : 'component')
                  }
                  size={14}
                />
                {objectName(o)}
              </button>
            ))}
            {filtered.length > cap && (
              <button className="subtle" onClick={() => setCap(cap + 100)}>
                {uiText('显示更多')}
              </button>
            )}
          </>
        )}
      </div>
      <div className="side-footer">
        <Icon name="ui/folder" size={14} />
        {workspace.documents.length} {uiText('个打开的文档')}
      </div>
    </aside>
  );
}
const names: Record<string, string> = {
  name: '名称 / 位号',
  number: '编号',
  text: '文本',
  x: 'X 坐标',
  y: 'Y 坐标',
  mid_x: '弧中点 X',
  mid_y: '弧中点 Y',
  x2: '终点 X',
  y2: '终点 Y',
  w: '宽度',
  h: '高度',
  width: '线宽',
  diameter: '外径',
  drill: '孔径',
  rotation: '旋转',
  electrical_type: '电气类型',
  layer: '图层',
  net: '网络',
  component_id: '器件标识',
};
const lengths = new Set([
  'x',
  'y',
  'mid_x',
  'mid_y',
  'x2',
  'y2',
  'w',
  'h',
  'width',
  'diameter',
  'drill',
]);
function Property({
  field,
  value,
  editable,
  options,
  save,
}: {
  field: string;
  value: unknown;
  editable: boolean;
  options?: string[];
  save: (changes: Record<string, unknown>) => void;
}) {
  const isLength = lengths.has(field),
    numeric = isLength || field === 'rotation',
    display = isLength ? lengthText(Number(value)) : String(value ?? '');
  const [draft, setDraft] = useState(display);
  useEffect(() => {
    setDraft(display);
  }, [display]);
  function commit(input: string) {
    if (input === display) return;
    let next: string | number = input;
    if (numeric) {
      const n = isLength ? parseLength(input) : Number(input);
      if (input.trim() === '' || n === null || !Number.isFinite(n)) {
        setDraft(display);
        return;
      }
      next = n;
    }
    save({ [field]: next });
  }
  return (
    <div className="prop-row">
      <label htmlFor={'prop-' + field}>{uiText(names[field] || field)}</label>
      {editable && options ? (
        <div className="prop-input">
          <select
            id={'prop-' + field}
            value={String(value ?? '')}
            onChange={(e) => save({ [field]: e.target.value })}
          >
            {options.map((n) => (
              <option key={n} value={n}>
                {n || uiText('无网络')}
              </option>
            ))}
          </select>
        </div>
      ) : editable ? (
        <div className="prop-input">
          <input
            id={'prop-' + field}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={(e) => commit(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') e.currentTarget.blur();
              if (e.key === 'Escape') {
                e.currentTarget.value = display;
                setDraft(display);
                e.currentTarget.blur();
              }
            }}
          />
          {isLength && <small>{unitName()}</small>}
          {field === 'rotation' && <small>deg</small>}
        </div>
      ) : (
        <span>
          {display}
          {isLength ? ' ' + unitName() : ''}
        </span>
      )}
    </div>
  );
}
export function Inspector({
  doc,
  selection,
  save,
  model,
  openNew,
  proposals,
  showProposals,
  validate,
  table,
  jump,
  placement,
}: {
  jump: (s: string) => void;
  placement?: Placement;
  doc?: Doc;
  selection: string[];
  save: (changes: Record<string, unknown>) => void;
  model: () => void;
  openNew: (k: Kind) => void;
  proposals: number;
  showProposals: () => void;
  validate: () => void;
  table: () => void;
}) {
  const o = doc?.data.objects?.find((x) => x.id === selection[0]),
    [tab, setTab] = useState('属性');
  return (
    <aside className="inspector">
      <div id="pcb-width-inspector" />
      {placement && (
        <div className="wb-effective">
          <b>
            {t('连续放置', 'Repeat placement')} · {placement.reference}
          </b>
          <p>
            {placement.part_id} · {placement.value}
          </p>
          <small>{t('单击落位，Esc 退出', 'Click to place. Esc to finish.')}</small>
        </div>
      )}
      <div className="panel-heading">
        <Icon name="ui/sliders-horizontal" />
        <b>{uiText('检查器')}</b>
      </div>
      <div className="panel-tabs">
        {['属性', 'Agent'].map((t) => (
          <button key={t} className={t === tab ? 'chosen' : ''} onClick={() => setTab(t)}>
            {uiText(t)}
            {t === 'Agent' && proposals > 0 ? ' (' + proposals + ')' : ''}
          </button>
        ))}
      </div>
      <div className="inspect-scroll">
        {tab === 'Agent' ? (
          <>
            <div className="inspect-header">
              <Icon name="ui/workflow" size={24} />
              <h3>{uiText('Agent 操作')}</h3>
            </div>
            {doc?.kind === 'pcb' && !doc.data.imported_kicad && !doc.read_only && (
              <section className="agent-design">
                <h3>{t('AI 设计任务', 'AI design task')}</h3>
                <p>
                  {t(
                    '探索布局与布线，核对仿真和验收结果后再采纳。',
                    'Explore layouts and routes. Check simulation and acceptance before applying.',
                  )}
                </p>
                <button className="primary" onClick={() => jump('design-task')}>
                  <Icon name="ui/workflow" />
                  {t('AI 设计任务', 'AI design task')}
                </button>
              </section>
            )}
            <section className="agent-proposals">
              <h3>{t('编辑提案', 'Edit proposals')}</h3>
              <div>
                {uiText('待审批')}
                <strong data-pending={proposals > 0}>{proposals}</strong>
              </div>
              <button onClick={showProposals}>
                <Icon name="ui/list-checks" />
                {uiText('查看编辑提案')}
              </button>
            </section>
          </>
        ) : !doc ? (
          <>
            <div className="inspect-header">
              <Icon name="ui/panels-top-left" size={25} />
              <div>
                <b>{uiText('文档工作台')}</b>
                <small>Workspace</small>
              </div>
            </div>
            <div className="side-section">{uiText('工作区属性')}</div>
            <DataRow name="环境" value={t('本地桌面')} />
            <DataRow name="设计单位" value="mm" />
            <DataRow name="存储精度" value="1 nm" />
            <div className="side-section">{uiText('库类型')}</div>
            {(['schlib', 'pcblib', 'libpkg'] as Kind[]).map((k) => (
              <button className="tree-row" key={k} onClick={() => openNew(k)}>
                <Icon name={docIcon(k)} />
                {uiText(types[k].title)}
              </button>
            ))}
          </>
        ) : (
          <>
            <div className="inspect-header">
              <Icon name={docIcon(doc.kind)} size={25} />
              <div>
                <b>
                  {selection.length > 1
                    ? uiText('选中 ') + selection.length + uiText(' 个对象')
                    : o
                      ? objectName(o)
                      : uiText(types[doc.kind].title)}
                </b>
                <small>
                  {o
                    ? o.type
                    : doc.data.imported_kicad && doc.path?.toLowerCase().endsWith('.kicad_pcb')
                      ? '.kicad_pcb'
                      : '.' + types[doc.kind].ext}
                </small>
              </div>
            </div>
            {doc.kind === 'pcb' && !doc.data.imported_kicad && o?.type === 'track' && (
              <RuleTrace doc={doc} track={o} show={jump} />
            )}
            {o &&
              ['component', 'footprint', 'pad'].includes(o.type) &&
              ['pcb', 'sch'].includes(doc.kind) && (
                <>
                  <button className="tree-row" onClick={() => jump('project')}>
                    <Icon name="ui/link-2" />
                    {t('引脚联动', 'Cross-probe')}
                  </button>
                  {!doc.data.imported_kicad && selection.length === 1 && o.type !== 'pad' && (
                    <button className="tree-row" onClick={() => jump('part-origins')}>
                      <Icon name="ui/list-checks" />
                      {t('器件来源', 'Part sources')}
                    </button>
                  )}
                  {doc.kind === 'sch' && o.type === 'component' && (
                    <button
                      className="tree-row"
                      disabled={doc.read_only || !!o.locked}
                      onClick={() => jump('bind')}
                    >
                      <Icon name="ui/component" />
                      {o.model_key
                        ? t('替代料复核', 'Review substitute')
                        : t('补绑定模型', 'Bind component')}
                    </button>
                  )}
                </>
              )}
            {doc.kind === 'pcb' && selection.length > 1 && (
              <>
                <button className="tree-row" onClick={() => jump('net')}>
                  {t('批量修改网络', 'Edit nets')}
                </button>
                {!doc.data.imported_kicad && (
                  <button className="tree-row" onClick={() => jump('widthReview')}>
                    {t('复核所选走线', 'Review selected widths')}
                  </button>
                )}
              </>
            )}
            {selection.length <= 1 && o && (
              <>
                <div className="side-section">{uiText('对象属性')}</div>
                {Object.keys(names)
                  .filter(
                    (k) =>
                      k in o ||
                      (k === 'net' && ['wire', 'track', 'pad', 'via'].includes(o.type)) ||
                      (k === 'component_id' && ['component', 'footprint'].includes(o.type)),
                  )
                  .filter(k => !(k === 'layer' && o.type === 'via' && doc.kind === 'pcb'))
                  .map((k) => (
                    <Property
                      key={o.id + k}
                      field={k}
                      options={doc.kind === 'pcb' && !doc.data.imported_kicad && k === 'layer' &&
                        ['pad','track','zone','footprint'].includes(o.type) ? displayCopper(doc.data).filter(l =>
                          o.type !== 'footprint' || ['F.Cu','B.Cu'].includes(copperKey(l))) : trackOptions(doc, k)}
                      value={k === 'layer' && doc.kind === 'pcb' && typeof o.layer === 'string'
                        ? displayCopper(doc.data).find(l => copperKey(l) === copperKey(o.layer!)) ?? o.layer : o[k]}
                      editable={
                        !doc.read_only &&
                        !o.locked &&
                        k !== 'component_id' &&
                        (!doc.data.imported_kicad || canEditBoardField(o, k))
                      }
                      save={save}
                    />
                  ))}
                {o.type === 'via' && doc.kind === 'pcb' && <ViaSpan key={o.id + doc.revision}
                  o={o} doc={doc} save={save}/>}
                <DataRow name="对象 ID" value={<code>{o.id}</code>} />
              </>
            )}
            <div className="side-section">{uiText('文档属性')}</div>
            <DataRow name="文件" value={doc.name} />
            <DataRow
              name="状态"
              value={
                doc.read_only
                  ? uiText('只读')
                  : doc.dirty
                    ? uiText('有未保存的更改')
                    : uiText('已同步')
              }
            />
            {doc.kind === 'pcb' && <DataRow name={t('叠层','Layer stack')}
              value={copperNames(doc.data).length+'L · '+mm(doc.data.board_thickness_nm ?? defaultThickness(copperNames(doc.data).length))+' mm'}/>}
            {doc.data.board_bounds_nm && (
              <DataRow
                name="板框尺寸"
                value={
                  mm(doc.data.board_bounds_nm[2] - doc.data.board_bounds_nm[0]) +
                  ' × ' +
                  mm(doc.data.board_bounds_nm[3] - doc.data.board_bounds_nm[1]) +
                  ' mm'
                }
              />
            )}
            <DataRow name="修订" value={'r' + doc.revision} />
            {!isLibrary(doc) && doc.kind !== 'dblib' && (
              <DataRow name="对象数" value={doc.data.objects?.length || 0} />
            )}
            <DataRow name="路径" value={doc.path || uiText('尚未保存')} />
            {doc.kind !== 'dblib' && (
              <>
                <div className="side-section">{uiText('文档工具')}</div>
                <button className="tree-row" onClick={validate}>
                  <Icon name="eda/validate" />
                  {uiText('检查文档')}
                </button>
                {!isLibrary(doc) && (
                  <button className="tree-row" onClick={table}>
                    <Icon name="ui/table-2" />
                    {uiText('对象表格')}
                  </button>
                )}
                {isModelDoc(doc) ||
                ((o?.component_id || o?.model_key) &&
                  ['component', 'footprint'].includes(o.type)) ? (
                  <button className="tree-row" onClick={model}>
                    <Icon name="ui/component" />
                    {uiText('查看器件模型')}
                  </button>
                ) : null}
              </>
            )}
          </>
        )}
      </div>
    </aside>
  );
}
export function GridSettings({
  grid,
  save,
  close,
}: {
  grid: number;
  save: (nm: number) => Promise<void>;
  close: () => void;
}) {
  const [value, setValue] = useState(String(grid / MM));
  return (
    <Dialog title={uiText('栅格设置')} close={close}>
      <form
        onSubmit={async (e) => {
          e.preventDefault();
          await save(Math.round(Number(value) * MM));
        }}
      >
        <div className="dialog-body">
          <label>
            {uiText('栅格间距 (mm)')}
            <input
              required
              type="number"
              min=".000001"
              step="any"
              value={value}
              onChange={(e) => setValue(e.target.value)}
            />
          </label>
        </div>
        <footer>
          <button type="button" onClick={close}>
            {uiText('取消')}
          </button>
          <button className="primary">{uiText('应用')}</button>
        </footer>
      </form>
    </Dialog>
  );
}

function ViaSpan({o, doc, save}: {o:Obj; doc:Doc; save:(v:Record<string,unknown>)=>void}) {
  const names = copperNames(doc.data);
  const [start,end] = copperSpan(o,names) ?? [0,names.length-1];
  const [first,setFirst]=useState(start), [last,setLast]=useState(end);
  const [micro,setMicro]=useState(o.via_type === 'micro');
  const locked = !!doc.data.imported_kicad || doc.read_only || !!o.locked;
  const kind = micro && last === first+1 ? 'micro' :
    first === 0 && last === names.length-1 ? 'through' :
    first === 0 || last === names.length-1 ? 'blind' : 'buried';
  const titles = {through:t('通孔','Through'),blind:t('盲孔','Blind'),buried:t('埋孔','Buried'),micro:t('微孔','Microvia')};
  return <>
    <DataRow name={t('过孔类型','Via type')} value={titles[kind]}/>
    {[first,last].map((v,i)=><div key={i} className="prop-row">
      <label htmlFor={'via-side-'+i}>{i ? t('终止层','End layer') : t('起始层','Start layer')}</label>
      <div className="prop-input">
        <select id={'via-side-'+i} disabled={locked} value={v} onChange={e=>(i ? setLast : setFirst)(Number(e.target.value))}>
          {names.map((n,j)=><option key={n} value={j} disabled={i ? j<=first : j>=last}>{n}</option>)}
        </select>
      </div>
    </div>)}
    {!locked && names.length > 2 && <>
      {last === first+1 && <label><input type="checkbox" checked={micro} onChange={e=>setMicro(e.target.checked)}/>{t('微孔','Microvia')}</label>}
      <button className="tree-row" disabled={first===start && last===end && (o.via_type==='micro')===(kind==='micro')}
        onClick={()=>save({layer:names[first], end_layer:names[last], layers:names.slice(first,last+1), via_type:kind})}>
        {t('应用层对','Apply via span')}
      </button>
    </>}
  </>;
}
