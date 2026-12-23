import { useEffect, useRef, useState } from 'react';
import { request } from './bridge';
import { Dialog } from './shared';
import { t } from './i18n';
import type { Doc, Workspace } from './model';
import { save } from './studio/media';
import './CompareRevisions.css';

type Change = {
  key: string;
  kind: 'modified' | 'removed' | 'added';
  label: string;
  document?: string;
  type: string;
  id?: string;
  fields: { field: string; before: unknown; after: unknown }[];
};
type Review = {
  format: 'pcbcraft.review/1';
  base_sha256: string;
  current_sha256: string;
  same_design: boolean;
  changes: Change[];
  notes: Record<string, string>;
};
const kinds = ['all', 'added', 'modified', 'removed'] as const;
function describe(kind: (typeof kinds)[number]) {
  return {
    all: t('全部', 'All'),
    added: t('新增', 'Added'),
    modified: t('修改', 'Modified'),
    removed: t('移除', 'Removed'),
  }[kind];
}
function display(v: unknown, metric: boolean) {
  if (v && typeof v === 'object') {
    if ('absent' in v) return '—';
    if ('sha256' in v) return 'SHA-256 ' + String(v.sha256).slice(0, 14) + '…';
  }
  return metric && typeof v === 'number' ? v / 1e6 + ' mm' : JSON.stringify(v);
}
export function CompareRevisions({
  doc,
  workspace,
  close,
}: {
  doc: Doc;
  workspace: Workspace;
  close: () => void;
}) {
  const options = workspace.documents.filter(
    (d) => d.id !== doc.id && d.kind === doc.kind && !d.data.imported_kicad,
  );
  const [base, choose] = useState(doc.path ? '' : (options[0]?.id ?? ''));
  const [query, search] = useState('');
  const [key, select] = useState('');
  const [kind, filter] = useState<(typeof kinds)[number]>('all');
  const [result, set] = useState<Review>();
  const [error, fail] = useState('');
  const [status, say] = useState('');
  const [busy, wait] = useState(false);
  const file = useRef<HTMLInputElement>(null);
  const projectId = (d: Doc) => (d.data.project as { id?: string } | undefined)?.id;
  const project = base === '@project';
  const group = projectId(doc);
  const members = group
    ? workspace.documents.filter(
        (d) => (d.kind === 'sch' || d.kind === 'pcb') && projectId(d) === group,
      )
    : [];
  const other = options.find((d) => d.id === base);
  const available = project ? !!group : base ? !!other : !!doc.path;
  const generation = useRef(0);
  const [edits, dirty] = useState(false);
  const confirmLoss = () =>
    !edits ||
    window.confirm(t('尚有未导出的评审备注，确定放弃？', 'Discard unexported review notes?'));
  const ready = useRef('');
  const signature = JSON.stringify([
    doc.id,
    doc.revision,
    doc.path,
    doc.dirty,
    base,
    other?.revision,
    project && workspace.documents.map((d) => [d.id, d.revision, d.dirty, d.path]),
  ]);
  const current = !!result && ready.current === signature && available;
  function check(review?: unknown) {
    return request<Review>('document.compare', {
      document_id: doc.id,
      expected_revision: doc.revision,
      ...(project
        ? { scope: 'project' }
        : base
          ? { baseline_id: base, baseline_revision: other?.revision }
          : {}),
      ...(review !== undefined ? { review } : {}),
    });
  }
  async function run(mode: 'compare' | 'import' | 'export', input?: File) {
    const token = ++generation.current;
    wait(true);
    fail('');
    say('');
    try {
      if (input && input.size > 32 * 1024 * 1024)
        throw Error(t('评审文件过大', 'Review exceeds 32 MiB'));
      const data = input ? JSON.parse(await input.text()) : mode === 'export' ? result : undefined;
      if (token !== generation.current) return;
      const report = await check(data);
      if (token !== generation.current) return;
      if (mode === 'export') {
        const blob = new Blob([JSON.stringify(report, null, 2)], { type: 'application/json' });
        if (blob.size > 32 * 1024 * 1024) throw Error(t('评审文件过大', 'Review exceeds 32 MiB'));
        const msg = await save(blob, doc.name.replace(/\.[^.]+$/, '') + '-review.json', 'json');
        if (token !== generation.current) return;
        say(msg);
        if (!/^(Save canceled|已取消保存)$/.test(msg)) dirty(false);
        return;
      }
      ready.current = signature;
      set(report);
      dirty(false);
      filter('all');
      search('');
      select('');
      if (input) say(t('已核对评审文件', 'Review verified'));
    } catch (e) {
      if (token === generation.current) fail(e instanceof Error ? e.message : String(e));
    } finally {
      if (token === generation.current) wait(false);
    }
  }
  useEffect(() => {
    if (available && !edits) void run('compare');
    else wait(false);
    return () => {
      generation.current++;
    };
  }, [signature]);
  const [editing, pin] = useState('');
  const rows = (result?.changes ?? []).filter(
    (c) =>
      c.key === editing ||
      ((kind === 'all' || c.kind === kind) &&
        [
          c.document,
          c.label,
          c.type,
          c.id,
          result?.notes[c.key],
          ...c.fields.flatMap((f) => [f.field, f.before, f.after]),
        ]
          .join(' ')
          .toLowerCase()
          .includes(query.trim().toLowerCase())),
  );
  const selected = rows.find((c) => c.key === key) ?? rows[0];
  const dismiss = () => {
    if (confirmLoss()) close();
  };
  const changed = !current && !!result;
  return (
    <Dialog wide title={t('版本对比', 'Compare revisions')} close={dismiss}>
      <section className="revision-review">
        <div className="rr-base">
          <label>
            {t('比较基准', 'Baseline')}
            <select
              value={base}
              disabled={busy}
              onChange={(e) => {
                if (confirmLoss()) {
                  dirty(false);
                  choose(e.target.value);
                  set(undefined);
                  fail('');
                  say('');
                }
              }}
            >
              <option value="" disabled={!doc.path}>
                {t('已保存版本', 'Last saved')}
              </option>
              {group && (
                <option value="@project">
                  {t('本工程已打开图纸 · 各自上次保存版本', 'Open project documents · Last saved')}
                </option>
              )}
              {options.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name} · R{d.revision}
                </option>
              ))}
            </select>
          </label>
          <label>
            {t('当前版本', 'Current')}
            <strong>
              {project
                ? members.length +
                  t(' 张图纸 · 未包含未打开的文件', ' documents · Closed files excluded')
                : doc.name + ' · R' + doc.revision}
            </strong>
          </label>
        </div>
        {!available && (
          <p>
            {t(
              '请先保存当前文档，或打开另一个同类原生文档。',
              'Save this document or open another native document of the same type.',
            )}
          </p>
        )}
        {changed && (
          <p role="alert">{t('文档已变更，请重新比较。', 'Document changed. Compare again.')}</p>
        )}
        {result && (
          <>
            {!result.same_design && (
              <p className="rr-warning">
                {t(
                  '设计标识不同。按对象 ID 比较，位号相同的对象也可能显示为新增或移除。',
                  'Different designs. Objects are matched by ID, not reference.',
                )}
              </p>
            )}
            <div className="rr-filters">
              {kinds.map((k) => (
                <button key={k} aria-pressed={k === kind} onClick={() => filter(k)}>
                  {describe(k)} {result.changes.filter((c) => k === 'all' || c.kind === k).length}
                </button>
              ))}
              <input
                type="search"
                aria-label={t('筛选变更', 'Filter changes')}
                placeholder={t('位号、网络、图名或属性', 'Ref, net, file or field')}
                value={query}
                onChange={(e) => search(e.target.value)}
              />
            </div>
            {selected ? (
              <div className="rr-main">
                <div className="rr-list">
                  {rows.map((c) => (
                    <button key={c.key} aria-pressed={c === selected} onClick={() => select(c.key)}>
                      <span>
                        {c.document && c.document + ' · '}
                        {c.label} · {c.type}
                      </span>
                      <small>
                        {result.notes[c.key] ? '● ' : ''}
                        {describe(c.kind)}
                      </small>
                    </button>
                  ))}
                </div>
                <div className="rr-detail">
                  <strong>
                    {selected.document && selected.document + ' / '}
                    {selected.label}　·　{t('变更详情', 'Details')}
                  </strong>
                  <div className="rr-fields" key={selected.key}>
                    <table>
                      <thead>
                        <tr>
                          <th>{t('属性', 'Field')}</th>
                          <th>{t('基准', 'Before')}</th>
                          <th>{t('当前', 'After')}</th>
                        </tr>
                      </thead>
                      <tbody>
                        {selected.fields.map((f) => {
                          const metric =
                            /^(x|y|x1|y1|x2|y2|w|h|width|diameter|drill|radius|clearance|.+_nm)$/.test(
                              f.field,
                            );
                          return (
                            <tr key={f.field}>
                              <td>{f.field}</td>
                              {[f.before, f.after].map((v, i) => (
                                <td key={i} title={JSON.stringify(v)}>
                                  {display(v, metric)}
                                </td>
                              ))}
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  </div>
                  <label>
                    {t('评审备注', 'Review note')}
                    <textarea
                      disabled={!current || busy}
                      rows={2}
                      onFocus={() => {
                        pin(selected.key);
                        select(selected.key);
                      }}
                      onBlur={() => pin('')}
                      maxLength={1000}
                      value={result.notes[selected.key] ?? ''}
                      onChange={(e) => {
                        const notes = { ...result.notes };
                        if (e.target.value) notes[selected.key] = e.target.value;
                        else delete notes[selected.key];
                        set({ ...result, notes });
                        dirty(true);
                        say('');
                      }}
                    />
                  </label>
                </div>
              </div>
            ) : (
              <p>
                {result.changes.length
                  ? t('无匹配项', 'No matches')
                  : t('两个版本内容相同', 'No differences')}
              </p>
            )}
          </>
        )}
        {error && <p role="alert">{error}</p>}
        <footer>
          <span role="status">
            {busy
              ? t('处理中…', 'Working…')
              : status || (edits ? t('有未导出备注', 'Unsaved notes') : '')}
          </span>
          <input
            hidden
            ref={file}
            type="file"
            accept=".json,application/json"
            onChange={(e) => {
              const input = e.target.files?.[0];
              e.target.value = '';
              if (input && confirmLoss()) void run('import', input);
            }}
          />
          {!current && available && (
            <button
              disabled={busy}
              onClick={() => {
                if (confirmLoss()) void run('compare');
              }}
            >
              {t('重新比较', 'Compare again')}
            </button>
          )}
          <button onClick={dismiss}>{t('关闭', 'Close')}</button>
          <button disabled={!current || busy} onClick={() => file.current?.click()}>
            {t('导入评审', 'Import review')}
          </button>
          <button
            className="primary"
            disabled={!current || busy}
            onClick={() => void run('export')}
          >
            {t('导出报告', 'Export JSON')}
          </button>
        </footer>
      </section>
    </Dialog>
  );
}
