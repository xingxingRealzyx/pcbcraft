import type { Report } from './SimulationPanel';

export type Evidence = {
  id: number;
  name: string;
  result: Report;
  sources: Record<string, string>;
  timestamp: number;
  inputs?: string;
  historical?: boolean;
};
export type ArchiveStatus = 'loading' | 'local' | 'temporary' | 'oversize' | 'unavailable';
const storeName = 'cases';
const limit = 24 * 1024 * 1024;
type Entry = { payload: string; digest: string };
function database(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open('pcbcraft-simulation-v1', 1);
    req.onupgradeneeded = () => req.result.createObjectStore(storeName);
    req.onerror = () => reject(req.error);
    req.onblocked = () => reject(Error('blocked'));
    req.onsuccess = () => resolve(req.result);
  });
}
async function transact<T>(
  mode: IDBTransactionMode,
  operation: (store: IDBObjectStore) => IDBRequest<T>,
): Promise<T> {
  const db = await database();
  try {
    return await new Promise<T>((resolve, reject) => {
      const tx = db.transaction(storeName, mode);
      const req = operation(tx.objectStore(storeName));
      tx.oncomplete = () => resolve(req.result);
      tx.onabort = () => reject(tx.error);
    });
  } finally {
    db.close();
  }
}
async function digest(text: string) {
  const bytes = new TextEncoder().encode(text);
  return Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', bytes)), (v) =>
    v.toString(16).padStart(2, '0'),
  ).join('');
}
// Normalize object order and exclude session arguments. Board checksum and
// revision are tracked separately, so two different boards can share a case.
export function inputHash(result: Report) {
  const parameters = { ...result.parameters };
  for (const key of ['document_id', 'expected_revision']) delete parameters[key];
  const text = JSON.stringify([result.mode, parameters], (_, v) => {
    if (!v || typeof v !== 'object' || Array.isArray(v)) return v;
    return Object.fromEntries(
      Object.keys(v)
        .sort()
        .map((key) => [key, v[key]]),
    );
  });
  return digest(text);
}

// Reopened records are immutable comparison evidence. Never restore a report
// as the active result or use stored parameters as command arguments.
export async function readCases(path: string): Promise<Evidence[]> {
  const entry = await transact<Entry | undefined>('readonly', (store) => store.get(path));
  if (!entry) return [];
  if (
    typeof entry.payload !== 'string' ||
    entry.payload.length > limit ||
    (await digest(entry.payload)) !== entry.digest
  )
    throw Error('invalid archive');
  const rows: Evidence[] = JSON.parse(entry.payload);
  if (!Array.isArray(rows) || rows.length > 4) throw Error('invalid archive');
  for (const row of rows) {
    if (
      row.result?.format !== 'pcbcraft.simulation/1' ||
      !row.result.parameters ||
      !Number.isSafeInteger(row.result.revision) ||
      !Number.isSafeInteger(row.id) ||
      typeof row.name !== 'string' ||
      row.inputs !== (await inputHash(row.result))
    )
      throw Error('invalid record');
    row.historical = true;
  }
  return rows;
}
export async function saveCases(path: string, rows: Evidence[]): Promise<ArchiveStatus> {
  if (!rows.length) {
    await transact('readwrite', (store) => store.delete(path));
    return 'local';
  }
  const payload = JSON.stringify(rows.slice(0, 4));
  if (payload.length > limit || new Blob([payload]).size > limit) return 'oversize';
  const entry: Entry = { payload, digest: await digest(payload) };
  await transact('readwrite', (store) => store.put(entry, path));
  return 'local';
}
