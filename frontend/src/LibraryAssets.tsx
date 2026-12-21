import { t as uiText } from './i18n';
import { useEffect, useState } from 'react';
import { request } from './bridge';
import { Dialog, Icon } from './shared';
import type { Doc } from './model';

type LibraryAsset = { id: string; name: string; current: boolean; port_count: number };
type AssetList = { active_id: string | null; assets: LibraryAsset[] };
type Action = 'add' | 'rename' | 'remove';

export function LibraryAssets({
  doc,
  refresh,
  notify,
}: {
  doc: Doc;
  refresh: () => Promise<void>;
  notify: (message: string) => void;
}) {
  const [items, setItems] = useState<AssetList | null>(null);
  const [action, setAction] = useState<Action | null>(null);
  const [name, setName] = useState('');
  const [failure, setFailure] = useState('');
  const [busy, setBusy] = useState(false);
  const isLibrary = doc.kind === 'schlib' || doc.kind === 'pcblib';
  const noun = doc.kind === 'schlib' ? uiText('符号') : uiText('封装');
  const active = items?.assets.find((a) => a.current);
  const title =
    (action === 'add' ? uiText('新建') : action === 'rename' ? uiText('重命名') : uiText('移除')) +
    noun;

  useEffect(() => {
    if (!isLibrary) return;
    let mounted = true;
    request<AssetList>('library.assets', { document_id: doc.id })
      .then((data) => {
        if (mounted) {
          setItems(data);
          setFailure('');
        }
      })
      .catch((error) => {
        if (mounted) setFailure(String(error));
      });
    return () => {
      mounted = false;
    };
  }, [doc.id, doc.revision, isLibrary]);

  if (!isLibrary) return null;
  function open(next: Action) {
    setName(next === 'rename' ? active?.name || '' : '');
    setFailure('');
    setAction(next);
  }
  async function change(method: string, params: Record<string, unknown>) {
    if (busy) return;
    setBusy(true);
    try {
      const next = await request<AssetList>('library.asset_' + method, {
        ...params,
        document_id: doc.id,
        expected_revision: doc.revision,
      });
      setItems(next);
      setAction(null);
      setFailure('');
      await refresh();
    } catch (error) {
      setFailure(String(error));
      notify(String(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-label={noun + '列表'}>
      <div className="side-section">
        {noun}
        {uiText('列表')} {items && <span>{items.assets.length}</span>}
      </div>
      {items?.assets.map((item) => (
        <button
          key={item.id}
          type="button"
          className={'tree-row indent' + (item.current ? ' chosen' : '')}
          aria-pressed={item.current}
          title={
            item.name +
            ' · ' +
            item.port_count +
            (doc.kind === 'schlib' ? uiText(' 个引脚') : uiText(' 个焊盘'))
          }
          disabled={busy}
          onClick={() => {
            if (!item.current) void change('select', { asset_id: item.id });
          }}
        >
          <Icon name={'eda/' + (doc.kind === 'schlib' ? 'sym-doc' : 'fp-doc')} />
          <span>{item.name}</span>
        </button>
      ))}
      {!doc.read_only && (
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 4, padding: '4px 8px' }}>
          <button type="button" disabled={busy} onClick={() => open('add')}>
            {uiText('新建')}
          </button>
          <button type="button" disabled={busy || !active} onClick={() => open('rename')}>
            {uiText('重命名')}
          </button>
          <button type="button" disabled={busy || !active} onClick={() => open('remove')}>
            {uiText('移除')}
          </button>
        </div>
      )}
      {failure && !action && <small role="alert">{failure}</small>}
      {action && (
        <Dialog title={title} close={() => setAction(null)}>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              if (action === 'add') void change('add', { name: name.trim() });
              if (action === 'rename')
                void change('rename', { asset_id: active?.id, new_name: name.trim() });
              if (action === 'remove') void change('remove', { asset_id: active?.id });
            }}
          >
            <div className="dialog-body">
              {action === 'remove' ? (
                <p>
                  {uiText('从当前库移除“')}
                  {active?.name}”？
                </p>
              ) : (
                <label>
                  {noun}
                  {uiText('名称')}
                  <input
                    autoFocus
                    required
                    value={name}
                    onChange={(event) => setName(event.target.value)}
                  />
                </label>
              )}
              {failure && <p role="alert">{failure}</p>}
            </div>
            <footer>
              <button type="button" onClick={() => setAction(null)}>
                {uiText('取消')}
              </button>
              <button
                type="submit"
                className="primary"
                disabled={busy || (action !== 'remove' && !name.trim())}
              >
                {title}
              </button>
            </footer>
          </form>
        </Dialog>
      )}
    </section>
  );
}
