import { t as uiText } from './i18n';
import { useEffect, useRef, useState } from 'react';
import { openFile, request } from './bridge';
import { Diagnostics, Icon } from './shared';
import type { Diagnostic, Doc } from './model';

type Column = { name: string; type: string; primary_key: number };
type Mapping = { table?: string; mpn?: string; symbol?: string; footprint?: string };
type Schema = {
  connected: boolean;
  path: string | null;
  tables: string[];
  table: string | null;
  columns: Column[];
  mapping: Mapping;
  diagnostics: Diagnostic[];
};
type Page = {
  columns: string[];
  rows: Record<string, unknown>[];
  total: number;
  offset: number;
  limit: number;
};
type Action = { seq: number; action: 'connect' | 'mapping' | 'browse' };
const roles = { mpn: '制造商料号', symbol: '原理图符号', footprint: 'PCB 封装' } as const;
const keys = ['mpn', 'symbol', 'footprint'] as const;

function preview(value: unknown) {
  if (value === null) return 'NULL';
  if (typeof value === 'object' && value !== null && 'bytes' in value)
    return String(value.bytes) + ' 字节';
  return typeof value === 'object' ? JSON.stringify(value) : String(value);
}

export function DbLibrary({
  doc,
  refresh,
  notify,
  action,
}: {
  doc: Doc;
  refresh: () => Promise<void>;
  notify: (message: string) => void;
  action?: Action;
}) {
  const [tab, setTab] = useState<'mapping' | 'browse'>('mapping');
  const [schema, setSchema] = useState<Schema | null>(null);
  const [table, setTable] = useState('');
  const [mapping, setMapping] = useState<Mapping>({});
  const [field, setField] = useState('');
  const [entered, setEntered] = useState('');
  const [term, setTerm] = useState('');
  const [offset, setOffset] = useState(0);
  const [limit, setLimit] = useState(25);
  const [reload, setReload] = useState(0);
  const [page, setPage] = useState<Page | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const lastAction = useRef(action?.seq);
  const connection = doc.data.connection;
  const savedPath =
    connection &&
    typeof connection === 'object' &&
    'path' in connection &&
    typeof connection.path === 'string'
      ? connection.path
      : null;
  const dbPath = schema ? schema.path : savedPath;

  useEffect(() => {
    let active = true;
    request<Schema>('database.inspect', { document_id: doc.id, ...(table && { table }) })
      .then((s) => {
        if (!active) return;
        setSchema(s);
        const saved = s.mapping?.table === s.table ? s.mapping : {};
        setMapping(saved);
        setField(saved.mpn || s.columns[0]?.name || '');
        setOffset(0);
        setError('');
      })
      .catch((e) => {
        if (active) setError(String(e));
      });
    return () => {
      active = false;
    };
  }, [doc.id, doc.revision, table, reload]);

  useEffect(() => {
    if (
      tab !== 'browse' ||
      !schema?.connected ||
      !schema.table ||
      !field ||
      !schema.columns.some((c) => c.name === field)
    )
      return;
    let active = true;
    setPage(null);
    request<Page>('database.query', {
      document_id: doc.id,
      table: schema.table,
      field,
      text: term,
      offset,
      limit,
    })
      .then((p) => {
        if (active) {
          setPage(p);
          setError('');
        }
      })
      .catch((e) => {
        if (active) setError(String(e));
      });
    return () => {
      active = false;
    };
  }, [doc.id, tab, schema, field, term, offset, limit]);

  async function connect() {
    if (busy) return;
    setBusy(true);
    try {
      const path = await openFile('连接 SQLite 数据库');
      if (!path) return;
      await request('database.connect', {
        document_id: doc.id,
        expected_revision: doc.revision,
        path,
      });
      setTable('');
      setEntered('');
      setTerm('');
      setPage(null);
      setTab('mapping');
      setReload((n) => n + 1);
      await refresh();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  useEffect(() => {
    if (!action || action.seq === lastAction.current) return;
    lastAction.current = action.seq;
    if (action.action === 'connect') void connect();
    else setTab(action.action);
  }, [action]);

  async function bind() {
    if (!schema?.table || busy) return;
    setBusy(true);
    try {
      await request('database.bind', {
        ...mapping,
        table: schema.table,
        document_id: doc.id,
        expected_revision: doc.revision,
      });
      await refresh();
      setReload((n) => n + 1);
      notify('字段映射已应用');
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  function changeTable(value: string) {
    setSchema(null);
    setPage(null);
    setOffset(0);
    setTerm('');
    setEntered('');
    setTable(value);
  }

  return (
    <section className="pane-sheet">
      <div className="sheet-header">
        <div>
          <div className="eyebrow">{uiText('数据库库')}</div>
          <h1>{doc.name}</h1>
          <code>{dbPath || '尚未连接数据库'}</code>
        </div>
        <button className="primary" disabled={busy || doc.read_only} onClick={connect}>
          <Icon name="ui/database" />
          {(schema ? schema.connected : !!dbPath) ? uiText('更换数据库') : uiText('连接 SQLite')}
        </button>
      </div>
      {error && (
        <div className="alert" role="alert">
          {error}
        </div>
      )}
      {!!schema?.diagnostics.length && <Diagnostics items={schema.diagnostics} />}
      {schema?.connected && (
        <>
          <div className="two-fields">
            <label>
              {uiText('数据表')}
              <select value={schema.table || ''} onChange={(e) => changeTable(e.target.value)}>
                {schema.tables.map((name) => (
                  <option key={name}>{name}</option>
                ))}
              </select>
            </label>
            <div className="section-line">
              <span className="quiet">{uiText('SQLite · 只读连接')}</span>
              <button onClick={() => setReload((v) => v + 1)}>{uiText('刷新')}</button>
            </div>
          </div>
          <div className="content-tabs">
            {(['mapping', 'browse'] as const).map((t) => (
              <button key={t} className={tab === t ? 'chosen' : ''} onClick={() => setTab(t)}>
                {t === 'mapping' ? uiText('字段映射') : uiText('器件预览')}
              </button>
            ))}
          </div>
          {!schema.tables.length ? (
            <div className="empty">{uiText('数据库内没有可浏览的数据表')}</div>
          ) : tab === 'mapping' ? (
            <>
              <div className="section-line">
                <h3>{uiText('器件字段')}</h3>
                <button
                  onClick={bind}
                  disabled={doc.read_only || busy || !keys.every((k) => !!mapping[k])}
                >
                  {uiText('应用映射')}
                </button>
              </div>
              <table>
                <thead>
                  <tr>
                    <th>{uiText('器件属性')}</th>
                    <th>{uiText('数据库字段')}</th>
                    <th>{uiText('字段类型')}</th>
                  </tr>
                </thead>
                <tbody>
                  {keys.map((key) => (
                    <tr key={key}>
                      <td>{roles[key]}</td>
                      <td>
                        <select
                          aria-label={roles[key]}
                          value={mapping[key] || ''}
                          onChange={(e) => setMapping({ ...mapping, [key]: e.target.value })}
                        >
                          <option value="">{uiText('请选择字段')}</option>
                          {schema.columns.map((c) => (
                            <option key={c.name}>{c.name}</option>
                          ))}
                        </select>
                      </td>
                      <td>{schema.columns.find((c) => c.name === mapping[key])?.type || ''}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          ) : (
            <>
              <form
                className="sample-bar"
                onSubmit={(e) => {
                  e.preventDefault();
                  setOffset(0);
                  setTerm(entered);
                }}
              >
                <label>
                  {uiText('查找字段')}{' '}
                  <select
                    value={field}
                    onChange={(e) => {
                      setOffset(0);
                      setField(e.target.value);
                    }}
                  >
                    {schema.columns.map((c) => (
                      <option key={c.name}>{c.name}</option>
                    ))}
                  </select>
                </label>
                <label>
                  {uiText('包含')}{' '}
                  <input
                    type="search"
                    value={entered}
                    onChange={(e) => setEntered(e.target.value)}
                  />
                </label>
                <button type="submit">{uiText('查找')}</button>
              </form>
              {page && (
                <>
                  <div className="table-scroll">
                    <table>
                      <thead>
                        <tr>
                          {page.columns.map((name) => (
                            <th key={name}>
                              {name}
                              {schema.mapping.table === schema.table &&
                                keys
                                  .filter((k) => schema.mapping[k] === name)
                                  .map((k) => <small key={k}> {roles[k]}</small>)}
                            </th>
                          ))}
                        </tr>
                      </thead>
                      <tbody>
                        {page.rows.map((record, i) => (
                          <tr key={page.offset + i}>
                            {page.columns.map((name) => (
                              <td key={name}>{preview(record[name])}</td>
                            ))}
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                  <div className="section-line">
                    <span className="quiet">
                      {page.rows.length
                        ? page.offset +
                          1 +
                          '–' +
                          (page.offset + page.rows.length) +
                          ' / ' +
                          page.total
                        : uiText('匹配 0 条')}
                    </span>
                    <div>
                      <label>
                        {uiText('每页')}{' '}
                        <select
                          value={limit}
                          onChange={(e) => {
                            setOffset(0);
                            setLimit(Number(e.target.value));
                          }}
                        >
                          {[10, 25, 50, 100].map((n) => (
                            <option key={n}>{n}</option>
                          ))}
                        </select>
                      </label>
                      <button
                        disabled={offset === 0}
                        onClick={() => setOffset(Math.max(0, offset - limit))}
                      >
                        {uiText('上一页')}
                      </button>
                      <button
                        disabled={offset + limit >= page.total}
                        onClick={() => setOffset(offset + limit)}
                      >
                        {uiText('下一页')}
                      </button>
                    </div>
                  </div>
                </>
              )}
            </>
          )}
        </>
      )}
    </section>
  );
}
