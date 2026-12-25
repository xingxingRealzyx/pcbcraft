import { useEffect, useRef, useState } from 'react';
import { request } from './bridge';
import { t } from './i18n';
import type { Doc } from './model';
import { Dialog } from './shared';
import { ApplicationReport, type Report } from './ApplicationReport';
import {
  initial,
  approvalSteps,
  isRoute,
  payload,
  sameDraft,
  validate,
  type Choice,
  type Draft,
  type Mode,
  type Source,
  type Template,
} from './applicationModel';
import './ApplicationDesign.css';

type Review = { revision: number; payload: Record<string, unknown>; result: Report; mode: Mode };
const maxBytes = 4_000_000;

function sourceName(g: Choice['group']) {
  return g === 'instance'
    ? t('本工程', 'Project')
    : g === 'library'
      ? t('器件库', 'Library')
      : t('本地文件', 'Local file');
}
function Candidate({ template, back }: { template: Template; back: () => void }) {
  const output = useRef<HTMLTextAreaElement>(null);
  const [copied, setCopied] = useState<boolean>();
  const text = JSON.stringify(template, null, 2);
  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
    } catch {
      output.current?.focus();
      output.current?.select();
      setCopied(false);
    }
  }
  return (
    <div className="app-paste">
      <h3>
        {t('候选 JSON', 'Candidate JSON')} · {template.title} · r{template.revision}
      </h3>
      <p className="app-warning">
        {t(
          '仅生成本地草稿。分享前应复核提取的几何和元数据。',
          'Local draft only. Review the captured geometry and metadata before sharing.',
        )}
        <br />
        {approvalSteps()}
      </p>
      <textarea
        ref={output}
        aria-label={t('候选 JSON', 'Candidate JSON')}
        readOnly
        value={text}
        spellCheck={false}
      />
      <button className="primary" onClick={copy}>
        {t('复制 JSON', 'Copy JSON')}
      </button>
      <button onClick={back}>{t('返回', 'Back')}</button>
      {copied != null && (
        <span className={copied ? 'app-good' : 'app-warning'} role="status">
          {copied
            ? t('已复制候选 JSON。', 'Candidate JSON copied.')
            : t(
                '无法访问剪贴板。已选中文本，请手动复制。',
                'Clipboard unavailable. Text selected for manual copying.',
              )}
        </span>
      )}
    </div>
  );
}
function Controls({
  draft,
  approved,
  change,
  board,
  expanded,
  expand,
}: {
  draft: Draft;
  approved?: boolean;
  change: (d: Draft) => void;
  board: boolean;
  expanded: boolean;
  expand: () => void;
}) {
  const { template: a } = draft.source;
  const state = approved ? (
    <span className="app-pass">{t('已签核', 'Approved')}</span>
  ) : (
    <span className="app-review">
      {a.state !== 'reviewed'
        ? t('候选', 'Candidate')
        : approved === false
          ? t('未签核', 'Unapproved')
          : t('待核对', 'Check first')}
    </span>
  );
  function field(label: string, value: string, onChange: (s: string) => void, range = '') {
    return (
      <label key={label}>
        {label}
        <input aria-label={label} value={value} onChange={(e) => onChange(e.target.value)} />
        {range && <small>{range}</small>}
      </label>
    );
  }
  return (
    <aside className="app-inputs">
      <button
        className="app-disclose"
        aria-controls="app-fields"
        aria-expanded={expanded}
        onClick={expand}
      >
        {expanded ? '▾' : '▸'}　{t('实例、设计参数与端口', 'Instance, inputs and ports')}
        {state}
      </button>
      <div id="app-fields" className={expanded ? 'expanded' : ''}>
        <h3>
          {t('实例', 'Instance')}
          {state}
        </h3>
        <div className="app-fields">
          {field(t('前缀', 'Prefix'), draft.prefix, (prefix) => change({ ...draft, prefix }))}
          {board ? (
            <label>
              {t('旋转', 'Rotation')}
              <select
                aria-label={t('旋转', 'Rotation')}
                value={draft.rotation}
                onChange={(e) => change({ ...draft, rotation: Number(e.target.value) })}
              >
                {[0, 90, 180, 270].map((r) => (
                  <option key={r} value={r}>
                    {r}°
                  </option>
                ))}
              </select>
            </label>
          ) : (
            <div />
          )}
          {field(t('原点 X (mm)', 'Origin X (mm)'), draft.x, (x) => change({ ...draft, x }))}
          {field(t('原点 Y (mm)', 'Origin Y (mm)'), draft.y, (y) => change({ ...draft, y }))}
        </div>
        {Object.keys(draft.inputs).length > 0 && (
          <>
            <h3>{t('设计参数', 'Design inputs')}</h3>
            <div className="app-fields">
              {Object.entries(a.inputs ?? {}).map(([key, v]) =>
                field(
                  key + (v.unit ? ' (' + v.unit + ')' : ''),
                  draft.inputs[key],
                  (value) => change({ ...draft, inputs: { ...draft.inputs, [key]: value } }),
                  v.min != null || v.max != null ? (v.min ?? '−∞') + ' … ' + (v.max ?? '∞') : '',
                ),
              )}
            </div>
          </>
        )}
        {Object.keys(draft.nets).length > 0 && (
          <>
            <h3>{t('端口网络', 'Port nets')}</h3>
            <div className="app-fields">
              {Object.entries(draft.nets).map(([port, net]) =>
                field(port, net, (value) =>
                  change({ ...draft, nets: { ...draft.nets, [port]: value } }),
                ),
              )}
            </div>
          </>
        )}
      </div>
    </aside>
  );
}

export default function ApplicationDesign({
  doc,
  editable,
  close,
  refresh,
  notify,
}: {
  doc: Doc;
  editable: boolean;
  close: () => void;
  refresh: () => void;
  notify: (value: string) => void;
}) {
  const board = doc.kind === 'pcb';
  const [choices, setChoices] = useState<Choice[]>([]);
  const [draft, setDraft] = useState<Draft>();
  const [task, setTask] = useState<'read' | 'apply' | null>('read');
  const busy = task !== null;
  const [expanded, setExpanded] = useState(true);
  const [error, setError] = useState('');
  const [paste, setPaste] = useState(false);
  const [raw, setRaw] = useState('');
  const [review, setReview] = useState<Review>();
  const [candidate, setCandidate] = useState<Template>();
  const file = useRef<HTMLInputElement>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const current = review?.revision === doc.revision ? review : undefined;
  const stale = review && !current;
  const canRun = !!draft && !busy && !paste && !candidate;
  const instance = board && draft?.source.group === 'instance' ? draft.source : undefined;
  const changed = instance && draft && !sameDraft(draft, initial(instance));
  const routeDisabled = changed || !editable || doc.read_only;
  const routing = current && isRoute(current.mode);
  const canApply =
    canRun &&
    editable &&
    !doc.read_only &&
    current &&
    current.mode !== 'audit' &&
    current.result.approved === true &&
    current.result.status === 'READY' &&
    current.result.can_apply === true &&
    !!current.result.preview_key;

  useEffect(() => {
    let active = true;
    void Promise.allSettled([
      request<{ items: Source[] }>('application.instances', { document_id: doc.id }),
      request<{ items: Source[] }>('application.list'),
    ]).then((results) => {
      if (!active) return;
      const errors: string[] = [],
        items: Choice[] = [];
      results.forEach((r, i) => {
        try {
          if (r.status === 'rejected') throw r.reason;
          const group = i === 0 ? 'instance' : 'library';
          r.value.items.forEach((row, j) => {
            try {
              items.push({ ...validate(row), group, key: group + j });
            } catch (e) {
              errors.push(String(e));
            }
          });
        } catch (e) {
          errors.push(String(e));
        }
      });
      setChoices(items);
      setDraft(items[0]?.group === 'instance' ? initial(items[0]) : undefined);
      setError([...new Set(errors)].join(' · '));
      setTask(null);
    });
    return () => {
      active = false;
    };
  }, [doc.id]);

  function reset() {
    setReview(undefined);
    setCandidate(undefined);
    setError('');
  }
  function change(d?: Draft) {
    reset();
    setDraft(d);
  }
  function select(source?: Choice) {
    setExpanded(true);
    setPaste(false);
    setRaw('');
    change(source && initial(source));
  }
  async function load(input: File | string) {
    reset();
    setTask('read');
    try {
      if ((typeof input === 'string' ? new Blob([input]) : input).size > maxBytes)
        throw Error(t('方案文件不能超过 4 MB。', 'Template must be at most 4 MB.'));
      const text = typeof input === 'string' ? input : await input.text();
      const template = JSON.parse(text.replace(/^\uFEFF/, ''));
      const next: Choice = { ...validate({ template }), key: 'local', group: 'local' };
      setChoices((old) => [...old.filter((o) => o.key !== 'local'), next]);
      select(next);
    } catch (e) {
      setError(
        e instanceof SyntaxError
          ? t('JSON 格式错误，请检查文件内容。', 'Invalid JSON. Check the source.')
          : String(e),
      );
    } finally {
      setTask(null);
    }
  }
  function boundInstance() {
    if (!instance || changed)
      throw Error(t('请先还原参数或应用布局。', 'Reset the inputs or apply the layout first.'));
    return {
      document_id: doc.id,
      id: instance.template.id,
      prefix: instance.prefix ?? '',
      expected_revision: doc.revision,
    };
  }
  async function capture() {
    if (!canRun) return;
    reset();
    setTask('read');
    try {
      const template = await request<Template>('application.capture', boundInstance());
      validate({ template });
      if (template.state !== 'candidate')
        throw Error(t('未能获取候选方案。', 'Expected a candidate design.'));
      setCandidate(template);
    } catch (e) {
      setError(String(e));
    } finally {
      setTask(null);
    }
  }
  async function inspect(mode: Mode) {
    if (!draft || !canRun) return;
    reset();
    setTask('read');
    try {
      const route = isRoute(mode);
      const p = route
        ? { ...boundInstance(), mode, preview: true }
        : { ...payload(doc, draft), expected_revision: doc.revision };
      const result = await request<Report>(route ? 'application.route' : 'application.' + mode, p);
      setReview({ revision: doc.revision, payload: p, result, mode });
      setExpanded(false);
      scroll.current?.scrollTo(0, 0);
    } catch (e) {
      setError(String(e));
    } finally {
      setTask(null);
    }
  }
  async function apply() {
    if (!canApply || !current) return;
    setTask('apply');
    try {
      const params = {
        ...current.payload,
        expected_revision: current.revision,
        preview_key: current.result.preview_key,
      };
      const result = routing
        ? await request<{ applied: boolean }>('application.route', { ...params, preview: false })
        : await request<{ applied: boolean }>(
            board ? 'application.layout' : 'application.instantiate',
            params,
          );
      if (result.applied !== true)
        throw Error(t('未应用修改，请重新预览。', 'No changes applied. Preview again.'));
      setReview(undefined);
      await refresh();
      notify(
        routing
          ? t('已应用布线，请检查现图并执行 DRC。', 'Routing applied. Audit the board and run DRC.')
          : board
            ? t('已应用布局，请布线后检查现图。', 'Layout applied. Audit again after routing.')
            : t(
                '已加入原理图，请核对网络并更新至 PCB。',
                'Circuit added. Review the nets and update the PCB.',
              ),
      );
      close();
    } catch (e) {
      setReview(undefined);
      setError(String(e));
    } finally {
      setTask(null);
    }
  }
  const status = busy
    ? t('处理中…', 'Working…')
    : stale
      ? t('文档已更新，请重新预览。', 'Document changed. Preview again.')
      : !editable || doc.read_only
        ? t('只读文档', 'Read-only document')
        : current?.result.status === 'HOLD'
          ? t('待处理，请检查物料和约束。', 'On hold. Review parts and checks.')
          : current?.mode === 'audit'
            ? t('现图检查，修改前请重新预览。', 'Audit only. Preview before applying.')
            : routing
              ? t(
                  '试布仅检查当前实例，仍须进行工程验收。',
                  'Routing preview for this instance only. Verify the project separately.',
                )
              : current
                ? t(
                    '预览仅检查应用方案，仍须进行工程验收。',
                    'Preview only. Project verification is still required.',
                  )
                : draft && !paste && !candidate
                  ? t('修改后请重新预览。', 'Preview required after edits.')
                  : t('尚未修改文档', 'Document unchanged');
  return (
    <Dialog
      title={t('应用设计', 'Application design')}
      wide
      close={() => {
        if (task !== 'apply') close();
      }}
    >
      <div className="app-scroll" ref={scroll}>
        <fieldset disabled={busy} className="application-design" aria-busy={busy}>
          <div className="app-picker">
            <div>
              {t('设计　/　应用设计', 'Design   /   Application design')}　·　{doc.name}
            </div>
            <div className="app-actions">
              <select
                aria-label={t('选择应用方案', 'Select a design')}
                value={draft?.source.key ?? ''}
                onChange={(e) => select(choices.find((o) => o.key === e.target.value))}
              >
                <option value="">{t('选择应用方案…', 'Select a design…')}</option>
                {choices.map((o) => (
                  <option value={o.key} key={o.key}>
                    {sourceName(o.group)}　/　{o.prefix ? o.prefix + ' · ' : ''}
                    {o.template.title} · r{o.template.revision}
                    {o.part_id ? ' · ' + o.part_id : ''}
                  </option>
                ))}
              </select>
              <input
                hidden
                type="file"
                ref={file}
                accept=".json,application/json"
                onChange={(e) => {
                  const f = e.target.files?.[0];
                  e.target.value = '';
                  if (f) void load(f);
                }}
              />
              <button onClick={() => file.current?.click()}>{t('打开 JSON…', 'Open JSON…')}</button>
              <button
                aria-pressed={paste}
                onClick={() => {
                  reset();
                  setPaste(!paste);
                }}
              >
                {t('粘贴 JSON', 'Paste JSON')}
              </button>
            </div>
          </div>
          {instance && !paste && !candidate && (
            <div className="app-instance">
              <span className={changed ? 'app-warning' : ''}>
                {changed ? t('参数已更改', 'Inputs changed') : t('基于现图', 'On this board')}
              </span>
              <button disabled={routeDisabled} onClick={() => inspect('auto')}>
                {t('自动试布', 'Auto route')}
              </button>
              <button disabled={routeDisabled} onClick={() => inspect('reference')}>
                {t('参考试布', 'Reference route')}
              </button>
              <button disabled={changed} onClick={capture}>
                {t('提取候选…', 'Capture…')}
              </button>
              {changed && <button onClick={() => select(instance)}>{t('还原', 'Reset')}</button>}
            </div>
          )}
          {error && (
            <div className="app-error" role="alert">
              {error}
            </div>
          )}
          {candidate ? (
            <Candidate template={candidate} back={reset} />
          ) : paste ? (
            <div className="app-paste">
              <label>
                {t('应用方案 JSON', 'Application JSON')}
                <textarea
                  aria-label={t('应用方案 JSON', 'Application JSON')}
                  value={raw}
                  autoFocus
                  spellCheck={false}
                  onChange={(e) => {
                    setRaw(e.target.value);
                    reset();
                  }}
                />
              </label>
              <button className="primary" disabled={!raw.trim()} onClick={() => load(raw)}>
                {t('载入方案', 'Load design')}
              </button>
              <button
                onClick={() => {
                  reset();
                  setRaw('');
                  setPaste(false);
                }}
              >
                {t('取消', 'Cancel')}
              </button>
            </div>
          ) : draft ? (
            <div className="app-workspace">
              <Controls
                draft={draft}
                approved={current?.result.approved}
                board={board}
                change={change}
                expanded={expanded}
                expand={() => setExpanded(!expanded)}
              />
              <div className="app-main">
                {current ? (
                  <ApplicationReport
                    key={current.mode}
                    report={current.result}
                    mode={current.mode}
                    doc={doc}
                    equations={draft.source.template.equations ?? []}
                  />
                ) : (
                  <>
                    <h3>{draft.source.template.title}</h3>
                    <p>
                      {t(
                        '核对参数和端口后预览，或检查当前文档的器件和连接。',
                        'Review inputs and ports, then preview or audit the current document.',
                      )}
                    </p>
                    {draft.source.template.state !== 'reviewed' ? (
                      <p className="app-warning">
                        {t('候选方案仅允许预览。', 'Candidate designs are preview only.')}{' '}
                        {approvalSteps()}
                      </p>
                    ) : (
                      <small>
                        {t(
                          '预览时会与当前器件库的正式方案核对。',
                          'Preview checks the design against the current library release.',
                        )}
                      </small>
                    )}
                  </>
                )}
              </div>
            </div>
          ) : (
            !busy && (
              <div className="app-empty">
                <h3>
                  {choices.length
                    ? t(
                        '选择工程实例或器件库方案。',
                        'Select a project instance or library design.',
                      )
                    : t('未载入工程实例或器件库方案。', 'No instance or library design loaded.')}
                </h3>
                <p>
                  {t(
                    '打开本地应用设计文件，或粘贴应用 JSON。',
                    'Open a local design file or paste application JSON.',
                  )}
                </p>
              </div>
            )
          )}
        </fieldset>
      </div>
      <footer className="app-footer">
        <span
          role="status"
          className={stale || current?.result.status === 'HOLD' ? 'app-warning' : ''}
        >
          {status}
        </span>
        <button disabled={!canRun} onClick={() => inspect('audit')}>
          {t('检查现图', 'Audit')}
        </button>
        <button disabled={!canRun} onClick={() => inspect('preview')}>
          {board ? t('预览布局', 'Preview layout') : t('预览', 'Preview')}
        </button>
        <button className="primary" disabled={!canApply} onClick={apply}>
          {routing
            ? t('应用布线', 'Apply routing')
            : board
              ? t('应用布局', 'Apply layout')
              : t('加入原理图', 'Place circuit')}
        </button>
      </footer>
    </Dialog>
  );
}
