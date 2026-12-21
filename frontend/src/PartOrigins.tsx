import { useEffect, useRef, useState, type ReactNode } from 'react';
import { request } from './bridge';
import { t } from './i18n';
import { facets, type Doc, type Facet } from './model';
import { Dialog, Icon } from './shared';
import type { LibraryIdentity } from './PartLibrary';
import { save } from './studio/media';
import './PartOrigins.css';

type SourceFile = {
  source_file?: string;
  source_sha256?: string;
  member_path?: string;
  member_sha256?: string;
  device_id?: string;
  builtin_id?: string;
};
type PreviousOrigin = {
  kind?: 'builtin' | 'generated' | 'imported';
  format?: string;
  library_id?: string;
  revision?: string;
  inputs?: Partial<Record<'symbol' | 'land', SourceFile>>;
};
type Resource = SourceFile & {
  status: 'ready' | 'missing' | 'invalid';
  provenance?: string;
  sha256?: string;
};
export type PartOrigin = {
  kind: 'builtin' | 'imported' | 'generated' | 'native' | 'integrated' | 'unknown' | 'unbound';
  status: 'unreviewed' | 'unknown' | 'changed' | 'unbound';
  baseline: boolean;
  reason?: string;
  source_format?: string;
  previous?: PreviousOrigin;
  original_kind?: PartOrigin['kind'];
  original_library_id?: string;
  original_revision?: string;
  expected_model_key?: string;
  actual_sha256?: string;
  library_sha256?: string;
  bundle_revision?: string;
  library_id?: string;
  revision?: string;
  manufacturer?: string;
  mpn?: string;
  lcsc?: string;
  evidence?: string;
  notes?: string;
  definition?: string;
  part_id?: string;
  footprint?: string;
  facets: Partial<Record<Facet, Resource>>;
};
type Row = {
  id: string;
  reference: string;
  value: string;
  model_key?: string;
  origin: PartOrigin;
};
type Filter = PartOrigin['status'] | 'baseline';
type Report = {
  library: LibraryIdentity | null;
  library_error?: string;
  total: number;
  counts: Record<Filter, number>;
  items: Row[];
};

function kindLabel(kind: PartOrigin['kind']) {
  const labels = {
    builtin: t('旧版内置器件', 'Legacy built-in part'),
    native: t('原生器件', 'Native part'),
    imported: t('外部导入', 'Imported'),
    generated: t('生成器件', 'Generated'),
    integrated: t('集成库', 'Integrated library'),
    unknown: t('来源不明', 'Unknown source'),
    unbound: t('未绑定', 'Unbound'),
  };
  return typeof kind === 'string' && Object.hasOwn(labels, kind) ? labels[kind] : labels.unknown;
}
function statusLabel(status: Filter) {
  const labels = {
    changed: t('内容已变更', 'Changed'),
    unreviewed: t('待复核', 'Needs review'),
    unknown: t('来源不明', 'Unknown source'),
    unbound: t('未绑定', 'Unbound'),
    baseline: t('匹配自有库', 'In my library'),
  };
  return typeof status === 'string' && Object.hasOwn(labels, status)
    ? labels[status]
    : labels.unknown;
}
function reasonLabel(reason: string) {
  const reasons: Record<string, string> = {
    library_not_configured: t('尚未配置自有库。', 'No library configured.'),
    outside_library: t('器件不在自有库中。', 'The part is outside your library.'),
    model_key_mismatch: t(
      '模型内容与文档保存的标识不一致。',
      'The model content differs from the key stored in the document.',
    ),
    invalid_resource: t(
      '模型资源校验失败，请检查下方各项资源。',
      'Model validation failed. Check the resources below.',
    ),
    baseline_mismatch: t(
      '模型内容与当前自有库版本不一致。',
      'The model differs from the active library.',
    ),
    instance_mismatch: t(
      '实例的标识、引脚或焊盘与绑定模型不一致。',
      'The instance ID, pins or pads differ from the linked model.',
    ),
  };
  return typeof reason === 'string' && Object.hasOwn(reasons, reason)
    ? reasons[reason]
    : t('请核查器件来源。', 'Check the source of this part.');
}
export function matchesLibrary(origin: PartOrigin) {
  return origin.baseline === true && origin.kind === 'integrated' && origin.status === 'unreviewed';
}
function displayStatus(origin: PartOrigin): Filter {
  if (matchesLibrary(origin)) return 'baseline';
  return ['unreviewed', 'unbound', 'changed'].includes(origin.status) ? origin.status : 'unknown';
}

function Status({ origin }: { origin: PartOrigin }) {
  const status = displayStatus(origin);
  return (
    <span className="part-origin-status" data-status={status}>
      {statusLabel(status)}
    </span>
  );
}
function coverage(origin: PartOrigin) {
  return facets.filter(([key]) => origin.facets?.[key]?.status === 'ready').length;
}

type Entry = [label: string, value?: string, monospace?: boolean];
function Facts({ entries }: { entries: Entry[] }) {
  return (
    <dl>
      {entries.map(([label, value, monospace]) =>
        typeof value === 'string' && value ? (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{monospace ? <code>{value}</code> : value}</dd>
          </div>
        ) : null,
      )}
    </dl>
  );
}

// Treat file and archive metadata as data, never as an approval or an action.
function formatLabel(format: unknown) {
  switch (format) {
    case 'easyeda-pro':
      return t('立创 EDA 专业版', 'EasyEDA Pro');
    case 'easyeda':
      return t('立创 EDA 标准版', 'EasyEDA Standard');
    case 'kicad':
      return 'KiCad';
    case 'pcbcraft':
      return 'PCBCraft';
    default:
      return format == null ? undefined : t('未知格式', 'Unknown format');
  }
}

function identifier(value: unknown) {
  if (value == null) return undefined;
  if (typeof value !== 'string' || !value.trim() || /[\p{Cc}\p{Bidi_Control}]/u.test(value))
    return t('记录无效', 'Invalid record');
  return value;
}

function fingerprint(value: unknown) {
  if (value == null) return undefined;
  return typeof value === 'string' && /^[0-9a-f]{64}$/i.test(value)
    ? value
    : t('摘要无效', 'Invalid digest');
}

function fileFacts(input?: SourceFile): Entry[] {
  return [
    [t('旧版封装标识', 'Legacy footprint ID'), identifier(input?.builtin_id)],
    [t('源文件', 'Source file'), identifier(input?.source_file)],
    [t('源文件 SHA-256', 'File SHA-256'), fingerprint(input?.source_sha256), true],
    [t('归档内路径', 'Archive member path'), identifier(input?.member_path), true],
    [t('归档成员 SHA-256', 'Archive member SHA-256'), fingerprint(input?.member_sha256), true],
    [t('源器件 ID', 'Source device ID'), identifier(input?.device_id), true],
  ];
}

function PreviousSource({ previous }: { previous: PreviousOrigin }) {
  const kind = previous.kind;
  const known = kind === 'imported' || kind === 'builtin' || kind === 'generated';
  return (
    <details className="part-origin-key">
      <summary>{t('转封前的原始来源', 'Source before repackaging')}</summary>
      <p className="parts-note">
        {t(
          '以下信息来自器件记录。请用原始文件和归档成员核对摘要。',
          'These details come from the part record. Check the digests against the original files and archive members.',
        )}
      </p>
      <Facts
        entries={[
          [t('来源类型', 'Source type'), kindLabel(known ? kind : 'unknown')],
          [t('源格式', 'Source format'), formatLabel(previous.format)],
          [t('原库标识', 'Original library ID'), identifier(previous.library_id)],
          [t('原库版本', 'Original revision'), identifier(previous.revision)],
        ]}
      />
      {facets.map(([key, label]) => {
        if (key !== 'symbol' && key !== 'land') return null;
        const input = previous.inputs?.[key];
        if (input == null) return null;
        const entries = fileFacts(input);
        return (
          <div key={key}>
            <div className="part-origin-heading">
              <b>{t(label)}</b>
            </div>
            {entries.some(([, value]) => value) ? (
              <Facts entries={entries} />
            ) : (
              <p className="part-origin-reason">
                {t('缺少有效的文件记录。', 'No valid file record.')}
              </p>
            )}
          </div>
        );
      })}
    </details>
  );
}

function OriginDetails({
  origin,
  modelKey,
  preview,
  children,
}: {
  origin: PartOrigin;
  modelKey?: string;
  preview?: boolean;
  children?: ReactNode;
}) {
  const facts: Entry[] = [
    [t('库标识', 'Library ID'), origin.library_id],
    [t('库版本', 'Revision'), origin.revision],
    [t('模型版本', 'Model revision'), origin.bundle_revision],
    [
      origin.previous ? t('转封来源', 'Repackaging source') : t('原始来源', 'Original source'),
      origin.original_kind && kindLabel(origin.original_kind),
    ],
    [t('源格式', 'Source format'), formatLabel(origin.source_format)],
    [t('原库标识', 'Original library ID'), identifier(origin.original_library_id)],
    [t('原库版本', 'Original revision'), identifier(origin.original_revision)],
    [t('器件标识', 'Part ID'), origin.part_id],
    [t('封装', 'Footprint'), origin.footprint],
    [t('制造商', 'Manufacturer'), origin.manufacturer],
    [t('制造商料号', 'Manufacturer part number'), origin.mpn],
    [t('立创料号', 'LCSC part number'), origin.lcsc],
    [t('定义文件', 'Definition'), origin.definition],
    [t('来源依据', 'Source evidence'), origin.evidence],
    [t('备注', 'Notes'), origin.notes],
    [t('集成库 SHA-256', 'Library SHA-256'), fingerprint(origin.library_sha256), true],
  ];
  return (
    <div className="part-origin-details">
      {matchesLibrary(origin) && (
        <p className="part-origin-info">
          <Icon name="ui/circle-check" size={15} />
          <b>{statusLabel('unreviewed')}</b>
          {t(
            '内容与自有库一致。使用前仍需对照厂商资料复核。',
            'Matches your library. Check the manufacturer’s documentation before use.',
          )}
        </p>
      )}
      {origin.reason && <p className="part-origin-reason">{reasonLabel(origin.reason)}</p>}
      {origin.status === 'unbound' && !origin.reason && (
        <p>{t('该实例未绑定器件模型。', 'This instance has no linked model.')}</p>
      )}
      {children}
      <div className="part-origin-heading">
        <Icon name="ui/boxes" size={16} />
        <b>{t('模型资源', 'Model resources')}</b>
        <span>
          {coverage(origin)} / {facets.length} {t('可用', 'available')}
        </span>
      </div>
      <div className="part-origin-resources">
        {facets.map(([key, label, icon]) => {
          const facet = origin.facets?.[key];
          const status =
            facet?.status === 'ready'
              ? 'ready'
              : !facet || facet.status === 'missing'
                ? 'missing'
                : 'invalid';
          const state = {
            ready: t('可用', 'Available'),
            missing: t('缺失', 'Missing'),
            invalid: t('无效', 'Invalid'),
          }[status];
          const info: Entry[] = [
            [t('来源说明', 'Provenance'), facet?.provenance],
            ...fileFacts(facet),
            [t('资源 SHA-256', 'Resource SHA-256'), fingerprint(facet?.sha256), true],
          ];
          const title = (
            <>
              <Icon
                name={preview ? icon : status === 'ready' ? 'ui/circle-check' : 'ui/circle-alert'}
                size={14}
              />
              <span>{t(label)}</span>
              <span data-state={status}>{state}</span>
            </>
          );
          return info.some(([, value]) => value) ? (
            <details key={key} className="part-origin-resource">
              <summary>{title}</summary>
              <Facts entries={info} />
            </details>
          ) : (
            <div className="part-origin-resource" key={key}>
              {title}
            </div>
          );
        })}
      </div>
      {!preview && (
        <div className="part-origin-heading">
          <Icon name="ui/database" size={16} />
          <b>{kindLabel(origin.kind)}</b>
        </div>
      )}
      <Facts entries={facts} />
      {!!origin.previous && <PreviousSource previous={origin.previous} />}
      {modelKey && (
        <details className="part-origin-key">
          <summary>
            {preview ? t('模型标识', 'Model key') : t('文档模型标识', 'Document model key')}
          </summary>
          <Facts
            entries={[
              [preview ? t('模型标识', 'Model key') : t('文档记录', 'Stored key'), modelKey, true],
              [t('实际 SHA-256', 'Actual SHA-256'), fingerprint(origin.actual_sha256), true],
              [
                t('自有库模型标识', 'Library model key'),
                fingerprint(origin.expected_model_key),
                true,
              ],
            ]}
          />
        </details>
      )}
    </div>
  );
}

export function OriginPreview({ origin, modelKey }: { origin: PartOrigin; modelKey?: string }) {
  return (
    <details className="part-origin-preview">
      <summary>
        {t('器件来源', 'Part source')} · {kindLabel(origin.kind)}
        {typeof origin.revision === 'string' && ' · ' + origin.revision}
        {!matchesLibrary(origin) && <Status origin={origin} />}
      </summary>
      <OriginDetails origin={origin} modelKey={modelKey} preview />
    </details>
  );
}

type Placements = {
  format: string;
  part_id: string;
  revision: number;
  library_revision: number | null;
  thickness_nm: number;
  placements: { origin_nm: [number, number]; rotation_deg: number }[];
  dnp: string[];
};

function ArrayExport({ doc, row, selected }: { doc: Doc; row: Row; selected: boolean }) {
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState('');
  const [error, setError] = useState('');
  const live = useRef(false);
  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);
  const id = row.origin.part_id;
  const hint = !selected
    ? t('请先在左侧点选位号，确认要导出的料号。', 'Select a reference to confirm the part ID.')
    : !id || !row.model_key || !matchesLibrary(row.origin)
      ? t('请先绑定并核对自有库器件。', 'Link and verify this part in your library first.')
      : '';
  async function exportArray() {
    if (!id || busy || hint) return;
    setBusy(true);
    setError('');
    setMessage('');
    try {
      const data = await request<Placements>('board.array_placements', {
        document_id: doc.id,
        expected_revision: doc.revision,
        part_id: id,
      });
      // A different row, document or revision unmounts the action. Do not open
      // a save dialog for a selection the user has already left.
      if (!live.current) return;
      if (
        data.format !== 'pcbcraft.array-placements/1' ||
        data.part_id !== id ||
        data.revision !== doc.revision ||
        !data.placements.length
      )
        throw Error(t('贴装数据与选中器件或板图版本不符。', 'Part ID or board revision mismatch.'));
      if (
        ![data.revision, data.thickness_nm, data.library_revision ?? 0].every(
          Number.isSafeInteger,
        ) ||
        data.placements.some((p) => ![...p.origin_nm, p.rotation_deg].every(Number.isSafeInteger))
      )
        throw Error(
          t('贴装数据超出可精确保存的整数范围。', 'Placement data exceeds the safe integer range.'),
        );
      const file = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
      const name = doc.name.replace(/\.[^.]+$/, '') + '-' + id + '.json';
      const result = await save(file, name, 'json');
      if (!live.current) return;
      setMessage(
        result === t('已取消保存', 'Save canceled')
          ? result
          : [
              result,
              data.placements.length + t(' 个已装', 'placed'),
              data.dnp.length + t(' 个未装', 'DNP'),
              data.thickness_nm / 1e6 + ' mm',
            ].join(' · '),
      );
    } catch (e) {
      if (live.current) setError(t('导出失败 · ', 'Export failed ·') + String(e));
    } finally {
      if (live.current) setBusy(false);
    }
  }
  return (
    <div className="part-array-export">
      <div>
        <b>
          {id || row.reference}　·　{t('全板同料号封装', 'All matching footprints on this PCB')}
        </b>
        <span>
          {hint ||
            t(
              '在 ArrayCraft 核对型号与 WAV 声道顺序。',
              'Verify the model and WAV channel order in ArrayCraft.',
            )}
        </span>
      </div>
      <button disabled={busy || !!hint} onClick={exportArray}>
        <Icon name="ui/save" size={16} />
        {busy ? t('正在导出…', 'Exporting…') : t('导出阵列贴装', 'Export array placements')}
      </button>
      {message && <span role="status">{message}</span>}
      {error && <span role="alert">{error}</span>}
    </div>
  );
}

function SourceList({
  doc,
  report,
  initial,
  locate,
  view,
  close,
}: {
  doc: Doc;
  report: Report;
  close: () => void;
  initial?: string;
  locate: (id: string) => void;
  view: (id: string) => void;
}) {
  const [selected, select] = useState(initial);
  const [filter, setFilter] = useState<Filter | 'outside' | 'all'>('all');
  const [query, setQuery] = useState('');
  const current = useRef<HTMLButtonElement>(null);
  const term = query.trim().toLowerCase();
  const terms = term.split(/\s+/).filter(Boolean);
  const matches = report.items.filter(({ id, reference, value, origin }) => {
    if (filter === 'outside' && matchesLibrary(origin)) return false;
    if (filter !== 'all' && filter !== 'outside' && displayStatus(origin) !== filter) return false;
    if (!terms.length) return true;
    const fields = [
      id,
      reference,
      value,
      origin.part_id,
      origin.footprint,
      origin.manufacturer,
      origin.mpn,
      origin.lcsc,
      origin.library_id,
      origin.revision,
      origin.original_library_id,
      origin.previous?.library_id,
      origin.definition,
      ...[
        ...facets.map(([key]) => origin.facets?.[key]),
        origin.previous?.inputs?.symbol,
        origin.previous?.inputs?.land,
      ].flatMap((input) => [input?.source_file, input?.member_path, input?.device_id]),
    ]
      .filter((v): v is string => typeof v === 'string')
      .map((v) => v.toLowerCase());
    return terms.every((term) => fields.some((v) => v.includes(term)));
  });
  // A matching library fingerprint is still unreviewed in the audit record.
  // Count it only once in the visible status filters.
  const counts = {
    ...report.counts,
    all: report.total,
    outside: report.library ? report.total - report.counts.baseline : '—',
    unreviewed: Math.max(0, report.counts.unreviewed - report.counts.baseline),
  };
  const row = matches.find((item) => item.id === selected) ?? matches[0];
  useEffect(() => {
    current.current?.scrollIntoView({ block: 'nearest' });
  }, [row?.id, term, filter]);
  return (
    <>
      {(report.library_error || !report.library) && (
        <div className="part-origin-library" role={report.library_error ? 'alert' : 'status'}>
          {report.library_error ||
            t(
              '尚未配置自有库。请在原理图选件器中检查并同步器件库。',
              'No library configured. Check the library in the schematic parts picker.',
            )}
        </div>
      )}
      <div className="part-origin-filters">
        {(
          ['all', 'baseline', 'outside', 'changed', 'unknown', 'unbound', 'unreviewed'] as const
        ).map((key) => (
          <button
            key={key}
            disabled={!report.library && (key === 'outside' || key === 'baseline')}
            aria-pressed={filter === key}
            title={
              key === 'unreviewed'
                ? t(
                    '仅显示尚未匹配自有库的待复核器件。',
                    'Show unreviewed parts without a library match.',
                  )
                : undefined
            }
            onClick={() => setFilter(key)}
          >
            {key === 'all'
              ? t('全部', 'All')
              : key === 'outside'
                ? t('库外', 'Outside library')
                : statusLabel(key)}
            <b>{counts[key]}</b>
          </button>
        ))}
      </div>
      <div className="part-origin-browser">
        <div className="part-origin-index">
          <div className="part-origin-search">
            <Icon name="ui/search" size={16} />
            <input
              type="search"
              value={query}
              placeholder={t(
                '位号、料号、封装、库或源文件',
                'Reference, MPN, footprint, library or file',
              )}
              aria-label={t('搜索器件来源', 'Search part sources')}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          <div className="part-origin-list">
            {matches.map((item) => (
              <button
                key={item.id}
                aria-pressed={row?.id === item.id}
                ref={row?.id === item.id ? current : null}
                onClick={() => select(item.id)}
              >
                <strong>{item.reference || item.id}</strong>
                <span title={item.value}>{item.origin.part_id || item.value || '—'}</span>
                <Status origin={item.origin} />
              </button>
            ))}
          </div>
        </div>
        {row ? (
          <section key={row.id} className="part-origin-item">
            <div className="part-origin-title">
              <h3>
                {[row.reference || row.id, row.origin.mpn || row.value || row.origin.part_id]
                  .filter(Boolean)
                  .join('　/　')}
              </h3>
              <Status origin={row.origin} />
            </div>
            {!!report.library && !matchesLibrary(row.origin) && (
              <p className="part-origin-reason">
                {t(
                  '库外器件。请在原理图中核对并绑定自有库器件，再同步至 PCB。',
                  'Outside your library. Review and link this part in the schematic, then update the PCB.',
                )}
              </p>
            )}
            <OriginDetails origin={row.origin} modelKey={row.model_key}>
              {doc.kind === 'pcb' && !doc.data.imported_kicad && (
                <ArrayExport doc={doc} row={row} selected={row.id === selected} />
              )}
            </OriginDetails>
          </section>
        ) : (
          <div className="empty" role="status">
            {report.total
              ? t('没有匹配的器件', 'No matching parts')
              : t('当前文档没有器件', 'No parts in this document')}
          </div>
        )}
      </div>
      <footer>
        <span>
          {matches.length} / {report.total} {t('个器件', 'parts')}
        </span>
        <button
          disabled={!row?.model_key || row.origin.status === 'unbound'}
          onClick={() => view(row.id)}
        >
          <Icon name="ui/component" />
          {t('查看器件模型')}
        </button>
        <button disabled={!row} className="primary" onClick={() => locate(row.id)}>
          <Icon name="ui/crosshair" />
          {t('定位')}
        </button>
        <button onClick={close}>{t('关闭')}</button>
      </footer>
    </>
  );
}

export function PartOrigins({
  doc,
  initial,
  locate,
  view,
  close,
}: {
  doc: Doc;
  initial?: string;
  locate: (id: string) => void;
  view: (id: string) => void;
  close: () => void;
}) {
  const [report, setReport] = useState<Report>();
  const [error, setError] = useState('');
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let live = true;
    setError('');
    setReport(undefined);
    request<Report>('parts.audit', { document_id: doc.id, expected_revision: doc.revision })
      .then((data) => {
        if (live) setReport(data);
      })
      .catch((e) => {
        if (live) setError(String(e));
      });
    return () => {
      live = false;
    };
  }, [doc.id, doc.revision, attempt]);
  return (
    <Dialog
      title={t('器件来源', 'Part sources')}
      wide
      variant="parts"
      icon="ui/list-checks"
      badge={
        report?.library && (
          <span title={report.library.sha256}>
            {t('仅使用自有库', 'Only your own library')}　/　{report.library.library_id}　·　
            {report.library.revision}
          </span>
        )
      }
      close={close}
    >
      <div className="part-origins">
        {report ? (
          <SourceList
            doc={doc}
            report={report}
            initial={initial}
            locate={locate}
            view={view}
            close={close}
          />
        ) : error ? (
          <div className="dialog-body" role="alert">
            <p>{error}</p>
            <button onClick={() => retry(attempt + 1)}>{t('重试', 'Retry')}</button>
          </div>
        ) : (
          <div className="dialog-body" role="status">
            {t('读取器件来源…', 'Loading part sources…')}
          </div>
        )}
      </div>
    </Dialog>
  );
}
