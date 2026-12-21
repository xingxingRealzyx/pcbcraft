import { t as uiText } from './i18n';
import { useEffect, useRef, useState } from 'react';
import { request, openFile, saveFile, chooseDirectory } from './bridge';
import { basename, types, type Doc, type Workspace, type Diagnostic } from './model';
import { Diagnostics, Icon } from './shared';
import { Publication } from './PartLibrary';
export type LibraryAction =
  'symbols' | 'footprints' | 'map' | 'check' | 'compile' | 'extract' | 'sources' | 'components';
export type LibEvent = { seq: number; action: LibraryAction; documentId?: string };
type Pin = { number: string; name: string };
type Source = { name: string; kind: 'schlib' | 'pcblib'; path: string };
type Pair = { symbol_pin: string; land_pad: string };
export function LibraryView({
  doc,
  event,
  workspace,
  refresh,
  openDocument,
  notify,
  viewModel,
}: {
  doc: Doc;
  event: LibEvent;
  workspace: Workspace;
  refresh: () => Promise<void>;
  openDocument: (path: string) => Promise<void>;
  notify: (m: string) => void;
  viewModel: (id?: string) => void;
}) {
  const [data, setData] = useState<any>(null),
    [err, setErr] = useState(''),
    [tab, setTab] = useState<'sources' | 'map' | 'check' | 'components'>(
      doc.read_only ? 'components' : 'sources',
    ),
    [symbol, setSymbol] = useState(''),
    [fp, setFp] = useState(''),
    [map, setMap] = useState<Record<string, string>>({}),
    [compiled, setCompiled] = useState(''),
    [compileIssues, setCompileIssues] = useState<Diagnostic[] | null>(null),
    [busy, setBusy] = useState(false);
  const readonly = doc.read_only,
    target = { document_id: doc.id };
  async function load() {
    const result = await request('library.inspect', target);
    setData(result);
    setErr('');
    return result;
  }
  useEffect(() => {
    let live = true;
    request('library.inspect', target)
      .then((r) => {
        if (live) {
          setData(r);
          setErr('');
        }
      })
      .catch((e) => {
        if (live) setErr(String(e));
      });
    return () => {
      live = false;
    };
  }, [doc.id, doc.revision]);
  const storedSources = Array.isArray(doc.data.sources)
    ? doc.data.sources.filter(
        (s) =>
          (s?.kind === 'schlib' || s?.kind === 'pcblib') &&
          typeof s.path === 'string' &&
          (s.name === undefined || typeof s.name === 'string'),
      )
    : [];
  const symbols = data?.symbols || [],
    footprints = data?.footprints || [],
    sources: Source[] = data?.sources ?? storedSources;
  const currentSymbol = symbols.find((s: any) => s.name === symbol) || symbols[0],
    currentFoot = footprints.find((s: any) => s.name === fp) || footprints[0];
  useEffect(() => {
    const saved = data?.mappings?.find(
      (m: any) => m.symbol === currentSymbol?.name && m.footprint === currentFoot?.name,
    );
    const m: Record<string, string> = {};
    for (const pin of currentSymbol?.pins || [])
      m[pin.number] =
        saved?.mapping?.find((p: Pair) => p.symbol_pin === pin.number)?.land_pad ||
        currentFoot?.pads?.find((p: Pin) => p.number === pin.number)?.number ||
        '';
    setMap(m);
  }, [data, currentSymbol?.name, currentFoot?.name]);
  const commandQueue = useRef(Promise.resolve());
  function run(fn: () => Promise<void>) {
    const command = commandQueue.current.then(async () => {
      setBusy(true);
      try {
        await fn();
      } catch (e) {
        notify(String(e));
      } finally {
        setBusy(false);
      }
    });
    commandQueue.current = command;
    return command;
  }
  async function addSource(kind: 'schlib' | 'pcblib', chosen?: string) {
    await run(async () => {
      let path = chosen || (await openFile('添加' + types[kind].title + '源文件'));
      if (!path) return;
      const ext = path.split('.').pop()?.toLowerCase();
      if (ext !== kind) throw Error('请选择 .' + types[kind].ext + ' 源文件');
      setTab('sources');
      await request('library.add_source', { ...target, path });
      await refresh();
      await load();
      setCompileIssues(null);
    });
  }
  function compile() {
    return run(async () => {
      const path = await saveFile(doc.name.replace(/\.libpkg$/i, '') + '.IntLib');
      if (!path) return;
      const r = await request('library.compile', { ...target, path });
      setCompileIssues(r.diagnostics || []);
      setCompiled(r.path || '');
      setTab('check');
      await refresh();
      await load();
      notify(r.path ? uiText('集成库编译完成') : uiText('编译已停止，请检查诊断'));
    });
  }
  function extract() {
    return run(async () => {
      const parent = await chooseDirectory('选择解包目标的上级目录');
      if (!parent) return;
      const path = parent + '/' + doc.name.replace(/\.intlib$/i, '') + '-sources';
      const r = await request('library.extract', { ...target, path });
      await openDocument(r.project_path);
      notify('源库已提取到 ' + path);
    });
  }
  async function saveMap() {
    await run(async () => {
      if (!currentSymbol || !currentFoot) throw Error('请先添加符号库和封装库');
      const pairs = Object.entries(map)
        .filter(([, v]) => v)
        .map(([symbol_pin, land_pad]) => ({ symbol_pin, land_pad }));
      await request('library.map', {
        ...target,
        symbol: currentSymbol.name,
        footprint: currentFoot.name,
        mapping: pairs,
      });
      await refresh();
      await load();
      setCompileIssues(null);
      notify('已保存引脚映射');
    });
  }
  useEffect(() => {
    if (!event.seq || event.documentId !== doc.id) return;
    switch (event.action) {
      case 'symbols':
        addSource('schlib');
        break;
      case 'footprints':
        addSource('pcblib');
        break;
      case 'compile':
        compile();
        break;
      case 'extract':
        extract();
        break;
      default:
        setTab(event.action);
        if (event.action === 'check') load().catch((e) => notify(String(e)));
    }
  }, [event.seq]);
  return (
    <section className="pane-sheet">
      <div className="sheet-header">
        <div>
          <div className="eyebrow">{readonly ? uiText('集成库输出') : uiText('集成库工程')}</div>
          <h1>{doc.name}</h1>
          <code>{doc.path || uiText('尚未保存')}</code>
        </div>
        <button disabled={busy} className="primary" onClick={readonly ? extract : compile}>
          <Icon name={'eda/' + (readonly ? 'extract-sources' : 'compile')} />
          {readonly ? uiText('提取源文件') : uiText('编译集成库')}
        </button>
      </div>
      {(doc.kind === 'intlib' || (compiled && tab === 'check')) && (
        <Publication key={doc.path} doc={doc} notify={notify} />
      )}
      <div className="content-tabs">
        {(
          [
            ['sources', '源库文件'],
            ['map', '模型映射'],
            ['components', '器件'],
            ['check', '编译消息'],
          ] as const
        ).map(([k, n]) => (
          <button key={k} className={tab === k ? 'chosen' : ''} onClick={() => setTab(k)}>
            {uiText(n)}
          </button>
        ))}
      </div>
      {err && <div className="alert">{err}</div>}
      {tab === 'sources' && (
        <>
          <div className="section-line">
            <h3>{uiText('源库文件')}</h3>
            <span className="quiet">
              {sources.length} {uiText('个文件')}
            </span>
          </div>
          {!readonly && (
            <div className="action-row">
              <button onClick={() => addSource('schlib')}>
                <Icon name="eda/add-symbol" />
                {uiText('添加符号库')}
              </button>
              <button onClick={() => addSource('pcblib')}>
                <Icon name="eda/add-footprint" />
                {uiText('添加封装库')}
              </button>
            </div>
          )}
          <table>
            <thead>
              <tr>
                <th>{uiText('源文件')}</th>
                <th>{uiText('类型')}</th>
                <th>{uiText('操作')}</th>
              </tr>
            </thead>
            <tbody>
              {sources.map((s, i) => (
                <tr key={i}>
                  <td>
                    <div className="with-icon">
                      <Icon name={'eda/' + (s.kind === 'schlib' ? 'sym-doc' : 'fp-doc')} />
                      <strong>{s.name || basename(s.path)}</strong>
                    </div>
                    <small>{s.path}</small>
                  </td>
                  <td>{uiText(types[s.kind]?.title || s.kind)}</td>
                  <td>
                    {!readonly && (
                      <button
                        onClick={() =>
                          run(async () => {
                            await request('library.remove_source', { ...target, path: s.path });
                            await refresh();
                            await load();
                          })
                        }
                      >
                        {uiText('移除')}
                      </button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {data && !sources.length && (
            <div className="empty compact">{uiText('添加符号库和封装库以建立源文件清单。')}</div>
          )}
          {!readonly &&
            workspace.documents.some(
              (d) => (d.kind === 'schlib' || d.kind === 'pcblib') && d.path,
            ) && (
              <details>
                <summary>{uiText('从工作区添加已保存的源库')}</summary>
                {workspace.documents
                  .filter((d) => (d.kind === 'schlib' || d.kind === 'pcblib') && d.path)
                  .map((d) => (
                    <button
                      key={d.id}
                      onClick={() => addSource(d.kind as 'schlib' | 'pcblib', d.path!)}
                    >
                      {d.name}
                    </button>
                  ))}
              </details>
            )}
        </>
      )}
      {tab === 'map' && (
        <>
          <div className="section-line">
            <h3>{uiText('符号引脚与封装焊盘')}</h3>
            {!readonly && (
              <button disabled={!currentSymbol || !currentFoot || busy} onClick={saveMap}>
                {uiText('应用映射')}
              </button>
            )}
          </div>
          <div className="two-fields">
            <label>
              {uiText('符号')}
              <select value={currentSymbol?.name || ''} onChange={(e) => setSymbol(e.target.value)}>
                {symbols.map((x: any) => (
                  <option key={x.name}>{x.name}</option>
                ))}
              </select>
            </label>
            <label>
              {uiText('封装')}
              <select value={currentFoot?.name || ''} onChange={(e) => setFp(e.target.value)}>
                {footprints.map((x: any) => (
                  <option key={x.name}>{x.name}</option>
                ))}
              </select>
            </label>
          </div>
          <table>
            <thead>
              <tr>
                <th>{uiText('引脚编号')}</th>
                <th>{uiText('引脚名称')}</th>
                <th>{uiText('焊盘编号')}</th>
              </tr>
            </thead>
            <tbody>
              {currentSymbol?.pins?.map((p: Pin) => (
                <tr key={p.number}>
                  <td>{p.number}</td>
                  <td>{p.name}</td>
                  <td>
                    <select
                      disabled={readonly}
                      value={map[p.number] || ''}
                      onChange={(e) => setMap({ ...map, [p.number]: e.target.value })}
                    >
                      <option value="">{uiText('未映射')}</option>
                      {currentFoot?.pads?.map((q: Pin) => (
                        <option key={q.number} value={q.number}>
                          {q.number}
                        </option>
                      ))}
                    </select>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {data && !symbols.length && (
            <div className="empty compact">{uiText('当前没有可映射的符号。')}</div>
          )}
        </>
      )}
      {tab === 'components' && (
        <>
          <div className="section-line">
            <h3>{uiText('器件记录')}</h3>
            {data && (
              <span className="quiet">
                {data.components?.length || 0} {uiText('个器件')}
              </span>
            )}
          </div>
          <table>
            <thead>
              <tr>
                <th>{uiText('名称')}</th>
                <th>{uiText('器件标识')}</th>
                <th>{uiText('模型')}</th>
              </tr>
            </thead>
            <tbody>
              {(data?.components || []).map((c: any) => (
                <tr key={c.id}>
                  <td>{c.name}</td>
                  <td>
                    <code>{c.id}</code>
                  </td>
                  <td>
                    <button onClick={() => viewModel(c.id)}>{uiText('查看五项属性')}</button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {data && !data.components?.length && (
            <div className="empty compact">{uiText('添加已绑定器件模型的源库后可查看器件。')}</div>
          )}
        </>
      )}
      {tab === 'check' && (
        <>
          <div className="section-line">
            <h3>{uiText('工程诊断')}</h3>
            <button
              onClick={() =>
                run(async () => {
                  setCompileIssues(null);
                  await load();
                })
              }
            >
              {uiText('重新检查')}
            </button>
          </div>
          {data && <Diagnostics items={compileIssues || data.diagnostics || []} />}
          {compiled && (
            <div className="compile-output">
              <Icon name="eda/output" />
              <div>
                <strong>{uiText('编译输出')}</strong>
                <br />
                <code>{compiled}</code>
              </div>
              <button onClick={() => run(() => openDocument(compiled))}>
                {uiText('打开集成库')}
              </button>
            </div>
          )}
        </>
      )}
    </section>
  );
}
