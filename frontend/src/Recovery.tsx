import { useEffect, useState } from 'react';
import type { Doc, Workspace } from './model';
import { request } from './bridge';
import { Dialog, Icon } from './shared';
import { t } from './i18n';
import type { Preferences } from './preferences';

type Snapshot = Pick<Doc, 'kind' | 'name' | 'data' | 'revision' | 'path'> & {
  key: string;
  time: number;
};
const limit = 12;
const storage = 'pcbcraft-recovery-v1';
function database(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const open = indexedDB.open(storage, 1);
    open.onupgradeneeded = () => open.result.createObjectStore('drafts', { keyPath: 'key' });
    open.onerror = () => reject(open.error);
    open.onsuccess = () => resolve(open.result);
  });
}
async function transact<T>(op: (store: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await database();
  try {
    return await new Promise<T>((resolve, reject) => {
      const tx = db.transaction('drafts', 'readwrite');
      const result = op(tx.objectStore('drafts'));
      tx.oncomplete = () => resolve(result.result);
      tx.onabort = () => reject(tx.error);
    });
  } finally {
    db.close();
  }
}
function available(doc: Doc) {
  return !doc.read_only && !doc.data.imported_kicad && ['sch', 'pcb'].includes(doc.kind);
}
export async function storeSnapshot(doc: Doc) {
  if (!available(doc))
    throw Error(t('仅支持原生原理图和板图', 'Only native schematics and PCBs are supported'));
  const { id, kind, name, data, revision, path } = doc;
  // Keep the previous snapshot on quota or serialization failure. Never write a design file.
  const time = Date.now();
  const key = time.toString() + '-' + id + '-' + revision;
  await transact((store) => store.put({ key, time, kind, name, data, revision, path }));
  const keys = await transact((store) => store.getAllKeys());
  for (const old of keys.slice(0, -limit)) await transact((store) => store.delete(old));
}
export function useSnapshots(docs: Doc[], prefs: Preferences, notify: (s: string) => void) {
  const [written] = useState(() => new Map<string, number>());
  const [seen] = useState(() => ({ docs }));
  useEffect(() => {
    seen.docs = docs;
  }, [docs, seen]);
  useEffect(() => {
    if (!prefs.snapshots) return;
    let running = false;
    const handle = setInterval(async () => {
      if (running) return;
      running = true;
      try {
        for (const doc of seen.docs) {
          if (!doc.dirty || !available(doc) || written.get(doc.id) === doc.revision) continue;
          await storeSnapshot(doc);
          written.set(doc.id, doc.revision);
        }
      } catch (e) {
        notify(t('无法保存恢复快照', 'Recovery snapshot failed') + ' · ' + e);
      } finally {
        running = false;
      }
    }, prefs.interval * 1000);
    return () => clearInterval(handle);
  }, [prefs.interval, prefs.snapshots, notify, seen, written]);
}
function differences(s: Snapshot, live?: Doc) {
  const original = new Map(live?.data.objects.map((o) => [o.id, o]));
  const incoming = new Map(s.data.objects.map((o) => [o.id, o]));
  return {
    added: [...incoming.keys()].filter((id) => !original.has(id)).length,
    removed: [...original.keys()].filter((id) => !incoming.has(id)).length,
    changed: [...incoming].filter(
      ([id, o]) => original.has(id) && JSON.stringify(o) !== JSON.stringify(original.get(id)),
    ).length,
    settings: JSON.stringify(s.data.rules) !== JSON.stringify(live?.data.rules),
  };
}
export function Recovery({
  docs,
  doc,
  close,
  open,
}: {
  docs: Doc[];
  doc?: Doc;
  close: () => void;
  open: (op: () => Promise<Workspace>) => Promise<void>;
}) {
  const [list, setList] = useState<Snapshot[]>([]),
    [key, pick] = useState(''),
    [busy, setBusy] = useState(false);
  const [error, fail] = useState(''),
    [confirm, ask] = useState('');
  const current = list.find((s) => s.key === key) ?? list[0];
  const live = docs.find(
    (d) =>
      current &&
      d.kind === current.kind &&
      (current.path
        ? d.path === current.path
        : !!d.data.design_id && d.data.design_id === current.data.design_id),
  );
  const diff = current && differences(current, live);
  async function refresh() {
    const rows = await transact<Snapshot[]>((s) => s.getAll());
    setList(rows.reverse());
  }
  async function run(task: () => Promise<void>) {
    setBusy(true);
    fail('');
    try {
      await task();
    } catch (e) {
      fail(String(e));
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    void run(refresh);
  }, []);
  return (
    <Dialog
      title={t('恢复中心')}
      wide
      close={() => {
        if (!busy) close();
      }}
    >
      <div className="dialog-body wb-recovery">
        <header>
          <p>
            {t(
              '仅保存最近 12 份原生图纸快照。恢复会打开未保存的新副本。',
              'Keep the last 12 native snapshots locally. Restore opens a new, unsaved copy.',
            )}
          </p>
          <button
            disabled={busy || !doc || !available(doc)}
            onClick={() =>
              doc &&
              run(async () => {
                await storeSnapshot(doc);
                pick('');
                await refresh();
              })
            }
          >
            <Icon name="ui/plus" />
            {t('立即建立快照', 'Create snapshot')}
          </button>
        </header>
        <div className="wb-columns">
          <nav>
            {list.map((s) => (
              <button
                key={s.key}
                className={current === s ? 'chosen' : ''}
                onClick={() => {
                  pick(s.key);
                  ask('');
                }}
              >
                <b>
                  {s.name} · R{s.revision}
                </b>
                <small>{new Date(s.time).toLocaleString()}</small>
              </button>
            ))}
          </nav>
          {current ? (
            <section>
              <h2>{current.name}</h2>
              <p>{current.path || t('尚未保存', 'Unsaved')}</p>
              <h3>
                {t('快照内容', 'Snapshot')} · {current.data.objects.length} {t('个对象', 'objects')}
              </h3>
              {live ? (
                <>
                  <p>
                    {t('对照当前修订', 'Against current revision')} R{live.revision}
                  </p>
                  <p>
                    {t('新增', 'Added')} {diff.added}　{t('移除', 'Removed')} {diff.removed}　
                    {t('变更', 'Changed')} {diff.changed}
                  </p>
                  <p>
                    {diff.settings
                      ? t('规则有变化', 'Rules differ')
                      : t('规则相同', 'Identical rules')}
                  </p>
                </>
              ) : (
                <p>{t('原文档未打开，无法比较。', 'Open the original document to compare.')}</p>
              )}
              <button
                disabled={busy}
                onClick={() => {
                  if (confirm !== current.key) {
                    ask(current.key);
                    return;
                  }
                  void run(async () => {
                    await transact((s) => s.delete(current.key));
                    ask('');
                    await refresh();
                  });
                }}
              >
                {confirm === current.key
                  ? t('确认删除此快照', 'Confirm deletion')
                  : t('删除快照', 'Delete snapshot')}
              </button>
            </section>
          ) : (
            <p>{t('暂无本机快照', 'No local snapshots')}</p>
          )}
        </div>
        {error && <p role="alert">{error}</p>}
      </div>
      <footer>
        <button disabled={busy} onClick={close}>
          {t('取消', 'Cancel')}
        </button>
        <button
          className="primary"
          disabled={busy || !current}
          onClick={() =>
            run(async () => {
              const name = current.name.replace(/\.[^.]+$/, '') + '-recovered-' + current.time;
              await open(() =>
                request('document.recover_copy', { kind: current.kind, name, data: current.data }),
              );
              close();
            })
          }
        >
          {t('恢复为新副本', 'Restore as copy')}
        </button>
      </footer>
    </Dialog>
  );
}
