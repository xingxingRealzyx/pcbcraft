import { t } from './i18n';
import type { Obj } from './model';
import { useEffect, useMemo, useState } from 'react';
import { request, saveFile } from './bridge';
import {
  SetupLibrary,
  Repository,
  safeFilename,
  type LibraryState,
  type LibrarySetup,
} from './PartLibrary';
import { MM } from './model';
import { Dialog, Icon } from './shared';
import { Details, type Part, type Summary } from './PartDetails';
import { LandReview } from './LandReview';
import { categoryOf, foldersFor, PartFolders } from './PartFolders';
import './PartsPicker.css';

export type Placement = {
  part_id: string;
  expected_model_key: string;
  reference: string;
  value: string;
};

type Props = {
  continuous: (part: Placement) => void;
  bind?: Obj;
  setup: LibrarySetup;
  documentId: string;
  revision: number;
  onClose: () => void;
  onPlaced: () => void;
};
type Catalog = LibraryState & { items: Summary[] };
export default function PartsPicker({
  documentId,
  revision,
  onClose,
  onPlaced,
  bind,
  continuous,
  setup,
}: Props) {
  const [catalog, setCatalog] = useState<Catalog>();
  const [syncing, setSyncing] = useState(false);
  const [exportResult, setExportResult] = useState('');
  const [syncStatus, setSyncStatus] = useState('');
  const [syncError, setSyncError] = useState('');
  const items = useMemo(
    () => (catalog?.library ? catalog.items.filter((p) => p.builtin === false) : []),
    [catalog],
  );
  const folders = useMemo(() => foldersFor(items), [items]);
  const [folder, setFolder] = useState<string | null>(null);
  const scope = folder !== null && folders.paths.has(folder) ? folder : null;
  useEffect(() => {
    if (folder !== null && !folders.paths.has(folder)) setFolder(null);
  }, [folder, folders]);
  const scopeName =
    scope === null
      ? t('全部器件', 'All parts')
      : scope
        ? scope
            .split('/')
            .map((segment) => t(segment))
            .join(' / ')
        : t('未分类', 'Uncategorized');
  const [binding, setBinding] = useState<{
    modelKey: string;
    revision: number;
    value: string;
    nets: string[];
  }>();
  const [selected, setSelected] = useState('');
  const [part, setPart] = useState<Part>();
  const [reference, setReference] = useState(''),
    [value, setValue] = useState('');
  const [x, setX] = useState('0'),
    [y, setY] = useState('0');
  const [query, setQuery] = useState(''),
    [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const target = { document_id: documentId, expected_revision: revision };
  const terms = query.toLowerCase().match(/\S+/g) ?? [];
  const results = items.filter((p) => {
    const path = categoryOf(p);
    if (scope !== null && path !== scope && !path.startsWith(scope + '/')) return false;
    if (!terms.length) return true;
    const fields = [
      p.part_id,
      p.name,
      p.footprint,
      p.value,
      p.symbol_kind,
      p.category,
      path
        .split('/')
        .map((v) => t(v))
        .join('/'),
      p.manufacturer,
      p.mpn,
      p.lcsc,
    ]
      .join(' ')
      .toLowerCase();
    return terms.every((term) => fields.includes(term));
  });
  const active = results.find((p) => p.part_id === selected) ?? results[0];
  const id = active?.part_id;
  useEffect(() => {
    let current = true;
    queueMicrotask(() => {
      if (!current) return;
      request<Catalog>('parts.list', target)
        .then((r) => {
          if (current) setCatalog(r);
        })
        .catch((e) => {
          if (current) setError(String(e));
        });
    });
    return () => {
      current = false;
    };
  }, [documentId, revision]);
  async function sync() {
    if (busy || syncing || catalog?.managed_by === 'local') return;
    setSyncing(true);
    setExportResult('');
    setSyncError('');
    setSyncStatus('');
    try {
      const result = await request<Catalog>('parts.sync');
      if (result.library?.sha256 !== catalog?.library?.sha256) {
        setPart(undefined);
        setBinding(undefined);
      }
      if (!catalog || result.library?.sha256 !== catalog.library?.sha256) setError('');
      setCatalog(result);
      setSyncStatus(
        result.library
          ? t('同步完成', 'Library synced')
          : t('仓库尚未发布器件库', 'No library has been published yet'),
      );
    } catch (e) {
      setSyncError(String(e));
    } finally {
      setSyncing(false);
    }
  }
  useEffect(() => {
    let current = true;
    setPart(undefined);
    if (!id) return;
    setError('');
    setBinding(undefined);
    request<Part>('parts.inspect', { ...target, part_id: id })
      .then((r) => {
        if (!current) return;
        if (
          !r.model_key ||
          r.origin?.kind !== 'integrated' ||
          !r.origin.baseline ||
          (r.origin.library_sha256 && r.origin.library_sha256 !== catalog?.library?.sha256)
        ) {
          throw Error(
            t(
              '器件与当前自有库不匹配，请重新打开选件器。',
              'Part does not match the active library. Reopen the parts picker.',
            ),
          );
        }
        setPart(r);
        setReference(bind?.name || r.reference);
        setValue(String(bind?.value || r.value));
        setX(String((bind?.x ?? r.x) / MM));
        setY(String((bind?.y ?? r.y) / MM));
      })
      .catch((e) => {
        if (current) setError(String(e));
      });
    return () => {
      current = false;
    };
  }, [documentId, revision, id, catalog?.library?.sha256]);
  async function exportPart() {
    if (!part || busy || syncing || part.part_id !== id) return;
    setBusy(true);
    setError('');
    setExportResult('');
    try {
      const path = await saveFile(safeFilename(id) + '.PcbPart');
      if (!path) return;
      const result = await request<{ path: string }>('parts.export', {
        part_id: id,
        path,
        expected_model_key: part.model_key,
      });
      setExportResult(t('已导出原生器件', 'Native part exported') + ' · ' + result.path);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  const reviewed =
    binding &&
    binding.modelKey === part?.model_key &&
    binding.revision === revision &&
    binding.value === value;
  async function place() {
    if (syncing || busy || !part || id !== part.part_id) return;
    setBusy(true);
    try {
      if (bind) {
        const r = await request('parts.bind', {
          ...target,
          id: bind.id,
          part_id: id,
          expected_model_key: part.model_key,
          value: value.trim(),
          preview: !reviewed,
        });
        if (!reviewed) {
          const nets = (
            r.nets as { name: string; pins: { object_id: string; pin: string }[] }[]
          ).flatMap((n) =>
            n.pins.filter((p) => p.object_id === bind.id).map((p) => p.pin + ' → ' + n.name),
          );
          setBinding({ modelKey: part.model_key, revision, value, nets });
          setError('');
          return;
        }
      } else
        await request('parts.place', {
          ...target,
          part_id: id,
          expected_model_key: part.model_key,
          reference: reference.trim(),
          value: value.trim(),
          x: Math.round(Number(x) * MM),
          y: Math.round(Number(y) * MM),
        });
      onPlaced();
      onClose();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  const unavailable = busy || syncing || !part || part.part_id !== id;
  const heading = t('原生器件库');
  if (!catalog?.library || !items.length)
    return (
      <Dialog title={heading} close={onClose} wide variant="parts">
        {syncing ? (
          <div role="status" className="parts-loading">
            <Icon name="ui/git-branch" size={36} />
            <h3>{t('正在同步器件库…', 'Syncing library…')}</h3>
            <p>
              {t(
                '校验发布版本及 SHA-256，成功后更新所有项目共用的本地副本。',
                'Verifying the release and SHA-256 before updating the shared local copy.',
              )}
            </p>
            <progress />
          </div>
        ) : !catalog && !error ? (
          <div role="status" className="dialog-body">
            {t('读取自有库…', 'Loading library…')}
          </div>
        ) : (
          <>
            {(syncError || error) && (
              <p role="alert" className="parts-error">
                {syncError || error}
              </p>
            )}
            {syncStatus && (
              <div role="status" className="part-library-label">
                {syncStatus}
              </div>
            )}
            <SetupLibrary setup={setup} source={catalog} busy={syncing} sync={sync} />
            <footer>
              <button onClick={onClose}>{t('关闭')}</button>
            </footer>
          </>
        )}
      </Dialog>
    );
  return (
    <Dialog
      title={heading}
      close={onClose}
      wide
      variant="parts"
      badge={
        <span title={catalog.library.sha256}>
          {t('仅使用自有库', 'Only your own library')} / {catalog.library.library_id} ·{' '}
          {catalog.library.revision}
        </span>
      }
    >
      <Repository
        source={catalog}
        sync={sync}
        busy={syncing}
        disabled={busy}
        build={setup.build}
        status={syncStatus}
      />
      {exportResult && (
        <div className="parts-notice" role="status">
          {exportResult}
        </div>
      )}
      {syncError && (
        <div role="alert" className="parts-error parts-cached">
          <span>
            {t('同步失败，继续使用本地版本', 'Sync failed. Using cached revision')}{' '}
            {catalog.library.revision} · {syncError}
          </span>
          <button disabled={busy || syncing} onClick={sync}>
            {t('重试', 'Retry')}
          </button>
        </div>
      )}
      <div className="dialog-body parts-body">
        <PartFolders root={folders.root} selected={scope} select={setFolder} />
        <section className="parts-catalog">
          <label className="parts-query">
            <Icon name="ui/search" size={16} />
            <input
              type="search"
              aria-label={t('搜索器件')}
              autoFocus
              value={query}
              placeholder={t(
                '搜索料号、型号、厂商、封装或器件值',
                'Search ID, MPN, manufacturer, footprint or value',
              )}
              onChange={(e) => setQuery(e.target.value)}
            />
          </label>
          <div className="parts-count" aria-live="polite">
            <span title={scopeName}>{scopeName}</span>
            <b>
              {results.length} {t('款', 'parts')}
            </b>
          </div>
          <div className="parts-list" key={scope}>
            {results.map((item) => (
              <button
                key={item.part_id}
                aria-pressed={item.part_id === id}
                title={[
                  item.part_id,
                  item.name,
                  item.mpn !== item.name && item.mpn,
                  item.lcsc,
                  item.manufacturer,
                  item.footprint,
                  item.value,
                ]
                  .filter(Boolean)
                  .join(' · ')}
                onClick={() => setSelected(item.part_id)}
              >
                <strong>{item.name}</strong>
                <b>{item.value}</b>
                <span>
                  {[item.part_id, item.lcsc, item.manufacturer, item.footprint]
                    .filter(Boolean)
                    .join(' · ')}
                </span>
              </button>
            ))}
            {!results.length && (
              <div className="parts-empty">
                <Icon name="ui/search" size={28} />
                <h3>{t('没有匹配的器件')}</h3>
                <button onClick={() => setQuery('')}>{t('清除搜索', 'Clear search')}</button>
              </div>
            )}
          </div>
        </section>
        <section className="parts-detail" key={id}>
          {!id && (
            <p className="parts-empty">
              {t('选择器件后查看封装和引脚', 'Select a part to inspect its footprint and pins')}
            </p>
          )}
          {id && !error && part?.part_id !== id && (
            <p role="status">{t('正在读取器件…', 'Loading part…')}</p>
          )}
          {part && part.part_id === id && (
            <>
              {bind && (
                <div className="wb-effective">
                  {String(bind.component_id || t('未绑定', 'Unbound'))} → {id}
                  <p>
                    {t(
                      '保留位号、位置和旋转。请核对引脚、封装与电气参数。',
                      'Preserves reference, rotation and position. Verify pins, land pattern and electrical limits.',
                    )}
                  </p>
                  {reviewed && <p>{binding.nets.join(' · ')}</p>}
                </div>
              )}
              {part.land_review && part.land_review.status !== 'unverified' && (
                <LandReview key={part.land_review.reference_sha256} review={part.land_review} />
              )}
              <Details part={part} />
              <div className="parts-coords">
                <label>
                  {t('位号')}
                  <input
                    readOnly={!!bind}
                    value={reference}
                    onChange={(e) => setReference(e.target.value)}
                  />
                </label>
                <label>
                  {t('器件值')}
                  <input value={value} onChange={(e) => setValue(e.target.value)} />
                </label>
                <label>
                  X (mm)
                  <input
                    type="number"
                    step="any"
                    readOnly={!!bind}
                    value={x}
                    onChange={(e) => setX(e.target.value)}
                  />
                </label>
                <label>
                  Y (mm)
                  <input
                    type="number"
                    step="any"
                    readOnly={!!bind}
                    value={y}
                    onChange={(e) => setY(e.target.value)}
                  />
                </label>
              </div>
            </>
          )}
        </section>
      </div>
      {error && (
        <div role="alert" className="parts-error">
          {error}
        </div>
      )}
      <footer>
        <button className="parts-export" disabled={unavailable} onClick={exportPart}>
          <Icon name="ui/file" />
          {t('导出单件', 'Export part')} · .PcbPart
        </button>
        {!bind && (
          <button
            disabled={unavailable || !reference.trim() || !value.trim()}
            onClick={() =>
              part &&
              continuous({
                part_id: part.part_id,
                expected_model_key: part.model_key,
                reference: reference.trim(),
                value: value.trim(),
              })
            }
          >
            {t('连续放置', 'Repeat placement')}
          </button>
        )}
        <button disabled={busy} onClick={onClose}>
          {t('取消')}
        </button>
        <button
          className="primary"
          disabled={
            unavailable ||
            !reference.trim() ||
            !value.trim() ||
            ![x, y].every((n) => n.trim() && Number.isSafeInteger(Math.round(Number(n) * MM)))
          }
          onClick={() => void place()}
        >
          {bind
            ? reviewed
              ? t('确认绑定', 'Confirm binding')
              : t('预览绑定', 'Preview binding')
            : t('放置器件', 'Place component')}
        </button>
      </footer>
    </Dialog>
  );
}
