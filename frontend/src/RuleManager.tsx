import {RoutingRules} from './RoutingRules';
import { copperNames } from './stackup';
import { EndpointPaths } from './EndpointPaths';
import { PairDetails } from './PairDetails';
import { WidthRules } from './WidthRules';
import { WidthReview } from './WidthReview';
import { t } from './i18n';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { request, desktopState } from './bridge';
import { type Diagnostic, type Doc, MM } from './model';
import { diagnosticTarget, type DiagnosticReport } from './diagnosticFocus';
import { Diagnostics, Dialog, Icon } from './shared';
import { markHistoryEdit } from './HistoryRecorderData';
import {
  copper,
  displayValue,
  draftOf,
  isCount,
  label,
  layerName,
  networkList,
  rulesOf,
  type BoardRules,
  type Bounds,
  type Copper,
  type Draft,
  type Field,
  type Layer,
  type PairMeasurement,
  type RuleReport,
} from './boardRules';
import './RuleManager.css';
import './RuleImport.css';

export const getSections = () => ({
  global: [t('全局规则', 'Global rules'), 'eda/drc'],
  classes: [t('网络类', 'Net classes'), 'ui/git-branch'],
  matrix: [t('间距矩阵', 'Clearance matrix'), 'ui/grid-2x2'],
  scopes: [t('作用域与优先级', 'Scopes and priority'), 'ui/list-tree'],
  pairs: [t('差分与回流', 'Pairs and returns'), 'ui/git-compare'],
  quality: [t('布线质量', 'Routing quality'), 'ui/waypoints'],
  style: [t('走线风格','Routing style'),'ui/route'],
  groups: [t('总线与匹配','Bus & matching'),'ui/git-branch'],
  bypass: [t('去耦回路','Bypass loops'),'ui/waypoints'],
  impedance: [t('目标阻抗','Target impedance'),'ui/sliders-horizontal'],
  routing: [t('逐网复核','Routing review'),'ui/list'],
  widths: [t('线宽连续性', 'Width continuity'), 'ui/route'],
  presets: [t('标准线宽系列', 'Width presets'), 'ui/list'],
  regions: [t('约束区域', 'Rule regions'), 'ui/scan'],
  neck: [t('局部缩颈', 'Neck-down'), 'ui/sliders-horizontal'],
  taper: [t('线宽渐变', 'Tapers'), 'ui/spline'],
  review: [t('线宽复核', 'Width review'), 'ui/git-compare'],
  resolve: [t('生效规则', 'Effective rules'), 'ui/search'],
  report: [t('整板检查', 'Board checks'), 'eda/validate'],
});
export type Page = keyof ReturnType<typeof getSections>;
type Controls = {
  doc: Doc;
  close: () => void;
  locate: (diagnostic: Diagnostic, report: DiagnosticReport) => void;
  notify: (message: string) => void;
};
const widths: Field[] = ['min_track_width', 'preferred_track_width', 'max_track_width'];
const objects = Object.keys(copper) as Copper[];

const factoryExample: Draft = {
  min_track_width: '0.15',
  clearance: '0.15',
  min_drill: '0.2',
  min_via_diameter: '0.6',
  min_annular_ring: '0.15',
  board_edge_clearance: '0.25',
  hole_clearance: '0.25',
};

function Fields({
  value,
  change,
  fields,
}: {
  value: Bounds<string>;
  change: (delta: Bounds<string>) => void;
  fields: Field[];
}) {
  return (
    <>
      {fields.map((k) => (
        <label key={k}>
          {label(k)}
          <input
            type="text"
            inputMode={isCount(k) ? 'numeric' : 'decimal'}
            placeholder={t('未设置', 'Unset')}
            value={value[k] ?? ''}
            onChange={(e) => change({ [k]: e.target.value })}
          />
        </label>
      ))}
    </>
  );
}

function Limits({
  layers,
  value,
  change,
}: {
  layers: Layer[];
  value: Bounds<string>;
  change: (delta: Bounds<string>) => void;
}) {
  const enabled = value.allowed_layers;
  return (
    <div className="rules-fields">
      <Fields value={value} change={change} fields={[...widths, 'clearance', 'max_vias']} />
      <label>
        {t('允许布线层', 'Routing layers')}
        <select
          value={enabled?.length === layers.length ? 'both' : enabled && enabled.length > 1 ? 'custom' : (enabled?.[0] ?? '')}
          onChange={(e) => {
            const v = e.target.value;
            change({ allowed_layers: v === 'both' ? layers : v ? [v as Layer] : undefined });
          }}
        >
          <option value="">{t('继承', 'Inherit')}</option>
          <option value="both">{layers.length === 2 ? t('顶层和底层','Top and bottom') : t('全部铜层','All copper layers')}</option>
          {enabled && enabled.length > 1 && enabled.length < layers.length && <option value="custom" disabled>{t('指定层组','Selected layers')}</option>}
          {layers.map(l => <option key={l} value={l}>{l === 'F.Cu' ? t('仅顶层','Top only') : l === 'B.Cu' ? t('仅底层','Bottom only') : l}</option>)}
        </select>
      </label>
      {layers.length > 2 && <details style={{gridColumn:'1 / -1'}}>
        <summary>{t('选择多个布线层','Select multiple routing layers')} · {enabled?.length ?? '—'}</summary>
        <div style={{display:'flex',flexWrap:'wrap',gap:8, maxHeight:160, overflow:'auto'}}>
          {layers.map(l => <label key={l}><input type="checkbox" checked={!!enabled?.includes(l)}
            onChange={e => {
              const next = layers.filter(n => n === l ? e.target.checked : enabled?.includes(n));
              change({allowed_layers: next.length ? next : undefined});
            }}/>{l}</label>)}
        </div>
      </details>}
    </div>
  );
}

function NetworkField({
  title,
  value,
  change,
  nets,
}: {
  title: string;
  value: string;
  change: (v: string) => void;
  nets: string[];
}) {
  const chosen = networkList(value);
  return (
    <div className="rule-networks">
      <label>
        {title}
        <input
          placeholder={t('用逗号分隔网络', 'Comma-separated nets')}
          value={value}
          onChange={(e) => change(e.target.value)}
        />
      </label>
      {nets.length > 0 && (
        <select
          aria-label={t('从板图添加网络', 'Add a board net')}
          value=""
          onChange={(e) => change([...chosen, e.target.value].join(', '))}
        >
          <option value="" disabled>
            {t('添加网络', 'Add net')}
          </option>
          {nets.map((net) => (
            <option key={net} disabled={chosen.includes(net)}>
              {net}
            </option>
          ))}
        </select>
      )}
    </div>
  );
}

function Matrix({ draft, update }: { draft: Draft; update: (d: Draft) => void }) {
  const cells = draft.clearance_matrix ?? [];
  return (
    <>
      <p>
        {t(
          '异网铜边间距取矩阵与两侧网络要求中的较大值。编辑上三角，另一侧自动同步。',
          'Between different nets, the largest clearance in the matrix or either net applies. Edit the upper triangle to update both sides.',
        )}
      </p>
      <table className="rule-matrix">
        <thead>
          <tr>
            <th>mm</th>
            {objects.map((o) => (
              <th scope="col" key={o}>
                {copper[o]}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {objects.map((a, i) => (
            <tr key={a}>
              <th scope="row">{copper[a]}</th>
              {objects.map((b, j) => {
                const k = cells.findIndex(
                  (row) => (row.a === a && row.b === b) || (row.a === b && row.b === a),
                );
                const value = cells[k]?.clearance ?? '';
                return (
                  <td key={b}>
                    {i > j ? (
                      <span>{value || '—'}</span>
                    ) : (
                      <input
                        type="text"
                        inputMode="decimal"
                        aria-label={
                          copper[a] +
                          t('与', ' to ') +
                          copper[b] +
                          t('间距 (mm)', ' clearance (mm)')
                        }
                        value={value}
                        placeholder={t('继承', 'Inherit')}
                        onChange={(e) => {
                          const clearance = e.target.value;
                          const next = cells.slice();
                          if (k < 0) next.push({ a, b, clearance });
                          else next[k] = { ...next[k], clearance };
                          update({ clearance_matrix: next });
                        }}
                      />
                    )}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}

function ListEditor<T extends { name: string }>({
  title,
  rows,
  create,
  update,
  render,
}: {
  title: string;
  rows: T[];
  create: () => T;
  update: (rows: T[]) => void;
  render: (value: T, change: (d: Partial<T>) => void) => ReactNode;
}) {
  const [index, setIndex] = useState(0);
  const selected = Math.min(index, rows.length - 1);
  return (
    <>
      <div className="rules-toolbar">
        <select
          aria-label={t('选择', 'Select ') + title}
          disabled={!rows.length}
          value={selected}
          onChange={(e) => setIndex(Number(e.target.value))}
        >
          {!rows.length && (
            <option value={-1}>
              {t('暂无', 'No ')}
              {title}
            </option>
          )}
          {rows.map((v, i) => (
            <option key={i} value={i}>
              {v.name || t('未命名', 'Untitled')}
              {'enabled' in v && v.enabled === false ? t(' · 已停用', '· Disabled') : ''}
            </option>
          ))}
        </select>
        <button
          onClick={() => {
            setIndex(rows.length);
            update([...rows, create()]);
          }}
        >
          <Icon name="ui/plus" size={14} />
          {t('添加', 'Add ')}
          {title}
        </button>
        <button
          disabled={selected < 0}
          onClick={() => update(rows.filter((_, i) => i !== selected))}
        >
          {t('移除', 'Remove')}
        </button>
      </div>
      {selected >= 0 &&
        render(rows[selected], (delta) =>
          update(rows.map((v, i) => (i === selected ? { ...v, ...delta } : v))),
        )}
    </>
  );
}

function EffectiveRules({ report: r }: { report: RuleReport }) {
  const rows: (Field | 'allowed_layers')[] = [...widths, 'clearance', 'max_vias', 'allowed_layers'];
  return (
    <>
      <p role="status">
        {t('网络', 'Net')} <b>{r.net}</b> · {layerName[r.layer]} ·{' '}
        {r.net_class ? t('网络类 ', 'Class ') + r.net_class : t('无网络类', 'No class')}
      </p>
      <p>
        {t('匹配作用域', 'Matched scopes')}　{r.matched_scopes.join(' → ') || t('无', 'None')}
      </p>
      <table>
        <thead>
          <tr>
            <th>{t('约束', 'Constraint')}</th>
            <th>{t('生效值', 'Effective value')}</th>
            <th>{t('选用的作用域', 'Winning scope')}</th>
          </tr>
        </thead>
        <tbody>
          {r.effective.automatic_layers && <tr>
            <td>{t('自动布线层','Autorouting layers')}</td>
            <td style={{whiteSpace:'normal'}}>{r.effective.automatic_layers.map(l=>layerName[l]).join('、') || '—'}</td>
            <td>{t('层用途与规则','Roles and rules')}</td>
          </tr>}
          {rows.map((k) => {
            const v = r.effective[k];
            const text =
              k === 'allowed_layers'
                ? (r.effective.allowed_layers ?? []).map((l) => layerName[l]).join('、')
                : typeof v === 'number' && (v > 0 || k === 'max_vias')
                  ? displayValue(v, k)
                  : '—';
            return (
              <tr key={k}>
                <td>{k === 'allowed_layers' ? t('允许布线层', 'Routing layers') : label(k)}</td>
                <td style={{whiteSpace:'normal'}}>{text}</td>
                <td>{r.selected_scopes[k] ?? '—'}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </>
  );
}

function PairResults({ doc, pairs, expanded = false }: { doc: Doc; pairs: PairMeasurement[]; expanded?: boolean }) {
  const first = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (expanded) first.current?.scrollIntoView({ block: 'start' });
  }, [expanded, pairs]);
  const mm = (v?: number) => (v == null ? '—' : String(v / MM));
  return (
    <>
      {pairs.map((pair, index) => (
        <div className="rules-measurement" key={pair.name} ref={!index ? first : undefined}>
          <h3>
            {pair.name} ·{' '}
            {!pair.complete
              ? t('缺少有效走线', 'Missing valid traces')
              : t('铜长差 ', 'Length mismatch ') + mm(pair.length_delta_nm) + ' mm'}
            <small>{t('差分与回流   /   测量明细', 'Pairs and returns   /   Measurements')}</small>
          </h3>
          {pair.complex_topology && (
            <p>
              {t(
                '含分支或断点，请按端点复核。累计铜长仅供参考。',
                'Branches or gaps found. Verify lengths between endpoints. Total copper length is approximate.',
              )}
            </p>
          )}
          {pair.complete && (
            <div className="table-scroll">
              <table>
                <thead>
                  <tr>
                    <th>{t('网络', 'Net')}</th>
                    <th>{t('铜长 / mm', 'Length / mm')}</th>
                    <th>{t('未耦合 / mm', 'Uncoupled / mm')}</th>
                    <th>{t('无参考铜 / mm', 'Unreferenced / mm')}</th>
                  </tr>
                </thead>
                <tbody>
                  {pair.nets.map((n) => (
                    <tr key={n.net}>
                      <td>{n.net}</td>
                      <td>{mm(n.length_nm)}</td>
                      <td>{mm(n.uncoupled_nm)}</td>
                      <td>{mm(n.unreferenced_nm)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {!doc.data.imported_kicad && pair.nets.length === 2 && (
            <EndpointPaths doc={doc} pair={pair} key={JSON.stringify([doc.id, doc.revision, pair.nets.map(n => n.net)])} />
          )}
          <PairDetails pairs={[pair]} expanded={expanded} />
        </div>
      ))}
    </>
  );
}

function RoutingQuality({ draft, update }: { draft: Draft; update: (d: Draft) => void }) {
  const checks = [
    ['avoid_acute_angles', t('检查走线锐角', 'Check acute angles'), true],
    ['avoid_right_angles', t('禁止走线直角（DRC 错误）', 'Forbid right-angle traces (DRC error)'), false],
    ['forbid_via_in_pad', t('禁止 SMD 焊盘内放置过孔', 'Forbid vias in SMD pads'), false],
  ] as const;
  return (
    <div className="rule-quality">
      <h3>{t('转角与过孔', 'Corners and vias')}</h3>
      <div className="rule-corners">
        <div className="rule-checks">
          {checks.map(([key, caption, warning]) => (
            <div key={key}>
              <label className="rules-check">
                <input type="checkbox" checked={!!draft[key]}
                  onChange={(e) => update({ [key]: e.target.checked })} />
                {caption}
              </label>
              <strong className={warning ? 'warning' : 'error'}>
                {warning ? t('警告', 'Warning') : t('错误', 'Error')}
              </strong>
            </div>
          ))}
        </div>
        <div className="rule-corner-art">
          {[false, true].map((bevel) => (
            <div key={String(bevel)}>
              <svg viewBox="0 0 173 120" aria-hidden="true">
                {bevel
                  ? <path d="M90 42H130V82" fill="none" stroke="#3e516c" strokeDasharray="5 4" />
                  : <path d="M116 42V56H130" fill="none" stroke="currentColor" strokeWidth="1.5" />}
                <path d={bevel ? 'M31 42H85L130 87V103' : 'M31 42H130V103'}
                  fill="none" stroke="currentColor" strokeWidth="5" strokeLinejoin="round" />
                <rect x="23" y="34" width="16" height="16" rx="3" fill="#ffd185" />
                <rect x="122" y="95" width="16" height="16" rx="3" fill="#ffd185" />
              </svg>
              <strong>{bevel ? t('45° 折线', '45° bevel') : t('90° 直角', '90° corner')}</strong>
            </div>
          ))}
        </div>
      </div>
      <p>{t('直角检查针对同层同网走线，排除焊盘、过孔和分叉点。',
          'The right-angle check covers same-net traces on one layer, excluding pads, vias and branches.')}</p>
      <div className="rule-quality-limits">
        <Fields fields={['same_net_clearance', 'min_segment_length']} value={draft} change={update} />
        <p>{t('重叠线和局部冗余回路默认报告警告。',
            'Overlapping traces and redundant loops are reported as warnings by default.')}</p>
      </div>
    </div>
  );
}

function RuleCounts({ report, title }: { report: DiagnosticReport; title: string }) {
  const errors = report.diagnostics.filter((d) => d.severity === 'error').length;
  const warnings = report.diagnostics.length - errors;
  return (
    <div>
      <h4>{title}</h4>
      <div className="rule-counts">
        <strong className={errors ? 'error' : 'pass'}>
          {errors} {t('项错误', errors === 1 ? 'error' : 'errors')}
        </strong>
        <strong className={warnings ? 'warning' : 'pass'}>
          {warnings} {t('项警告', warnings === 1 ? 'warning' : 'warnings')}
        </strong>
      </div>
    </div>
  );
}

// Keep the report and its items together so that locating a diagnostic can
// resume the review at the correct index. Preserve unknown native messages.
function previewReport(report: DiagnosticReport): DiagnosticReport {
  if (document.documentElement.lang !== 'en') return report;
  const diagnostics = report.diagnostics.map((d: Diagnostic & { net?: string; actual_nm?: number }) => {
    if (d.code === 'RIGHT_ANGLE' && d.net) {
      return { ...d, message: `${d.net} has a 90° corner` };
    }
    if (d.code === 'TRACK_OVERLAP' && d.net && typeof d.actual_nm === 'number') {
      return { ...d, message: `${d.net} trace centerlines overlap by ${(d.actual_nm / MM).toFixed(4)} mm on the same layer.` };
    }
    return d;
  });
  return { ...report, diagnostics };
}

function ImportProof({
  before, after, doc, locate,
}: Pick<Controls, 'doc' | 'locate'> & { before: DiagnosticReport; after: DiagnosticReport }) {
  const angle = after.diagnostics.some((d) => d.code === 'RIGHT_ANGLE');
  return (
    <div className="rule-proof">
      <div className="rules-toolbar">
        <h3>{t('导入规则预览', 'Imported rules preview')}</h3>
        <p>{t('预览不会修改板文件', 'Preview leaves the board unchanged')}</p>
      </div>
      <div className="rule-compare">
        <RuleCounts title={t('当前规则', 'Current rules')} report={before} />
        <Icon name="ui/arrow-right" size={18} />
        <RuleCounts title={t('导入草稿', 'Imported draft')} report={after} />
        <div>
          <h4>{t('检查范围', 'Checks included')}</h4>
          <div>{t('整板 DRC 与原有连通关系保护', 'Board DRC and preservation of existing connections')}</div>
        </div>
      </div>
      <IssueList doc={doc} locate={locate} report={previewReport(after)} preview />
      <div className={after.diagnostics.length ? 'rule-hint warning' : 'rule-hint'}>
        {angle
          ? t('应用会保存规则。已有走线保持原状，直角错误仍需修复。',
              'Applying saves the rules. Existing traces stay in place and the right-angle error still needs repair.')
          : t('应用仅保存规则，已有走线保持原状。', 'Applying saves the rules and leaves existing traces in place.')}
      </div>
    </div>
  );
}

function IssueList({
  doc,
  locate,
  report,
  preview = false,
}: Pick<Controls, 'doc' | 'locate'> & { report: DiagnosticReport; preview?: boolean }) {
  const [code, setCode] = useState('');
  const counts = new Map<string, number>();
  for (const item of report.diagnostics) counts.set(item.code, (counts.get(item.code) ?? 0) + 1);
  const filter = counts.has(code) ? code : '';
  const items = filter ? report.diagnostics.filter((d) => d.code === filter) : report.diagnostics;
  const stale = report.document_id !== doc.id || report.revision !== doc.revision;
  const errors = report.diagnostics.filter((d) => d.severity === 'error').length;
  return (
    <>
      <div className="rules-toolbar">
        {preview ? <h3>{t('草稿检查结果', 'Draft diagnostics')}</h3> : (
          <strong role="status">
            {errors} {t('项错误 ·', 'errors ·')} {report.diagnostics.length - errors}{' '}
            {t('项警告', 'warnings')}
          </strong>
        )}
        {counts.size > 1 && (
          <select
            aria-label={t('按检查项筛选', 'Filter checks')}
            value={filter}
            onChange={(e) => setCode(e.target.value)}
          >
            <option value="">{t('所有检查项', 'All checks')}</option>
            {Array.from(counts, ([name, n]) => (
              <option key={name} value={name}>
                {name} ({n})
              </option>
            ))}
          </select>
        )}
      </div>
      <Diagnostics
        items={preview
          ? [...items].sort((a, b) => Number(b.severity === 'error') - Number(a.severity === 'error'))
          : items}
        canLocate={(d) => !!diagnosticTarget(doc, d)}
        locateDisabled={stale}
        onLocate={(d) => locate(d, report)}
      />
    </>
  );
}

type ManagerProps = Controls & {
  initial: Page;
  selected?: string[];
  refresh?: () => Promise<unknown>;
  onSelect?: (ids: string[]) => void;
  onOptimizePower?: (net: string) => void;
  save: (rules: BoardRules, revision: number) => Promise<void>;
};

type RuleDraft = { revision: number; draft: Draft; page: Page; importName?: string };
const pending = new Map<string, RuleDraft>();
function draftKey(doc: Doc) {
  return 'pcbcraft.rules.draft.v1:' + JSON.stringify([doc.id, doc.data.design_id ?? doc.name]);
}
export function loadDraft(doc: Doc) {
  const key = draftKey(doc);
  if (pending.has(key)) return pending.get(key);
  try {
    const saved = JSON.parse(sessionStorage.getItem(key) ?? 'null') as RuleDraft | null;
    if (
      saved &&
      Number.isSafeInteger(saved.revision) &&
      saved.draft &&
      typeof saved.draft === 'object' &&
      Object.hasOwn(getSections(), saved.page)
    ) {
      // Unsaved documents can reuse a numeric session ID after a restart.
      if (!doc.path && !doc.data.design_id) return;
      draftOf(rulesOf(saved.draft));
      return saved;
    }
  } catch {
    /* Invalid persisted data cannot replace live document rules. */
  }
}
export function storeDraft(doc: Doc, data?: RuleDraft) {
  const key = draftKey(doc);
  desktopState(key, !!data);
  if (data) pending.set(key, data);
  else pending.delete(key);
  try {
    if (data) sessionStorage.setItem(key, JSON.stringify(data));
    else sessionStorage.removeItem(key);
  } catch {
    /* In-memory recovery remains available. */
  }
}

// Save As can rename a board and advance its revision without changing its rules.
// Move the session draft with the document, but never revive an outdated draft.
export function migrateSavedDraft(before: Doc, saved: Doc) {
  if (before.id !== saved.id || before.kind !== 'pcb' || saved.kind !== 'pcb') return;
  const pendingDraft = loadDraft(before);
  if (!pendingDraft) return;
  const current =
    pendingDraft.revision === before.revision &&
    JSON.stringify(before.data.rules) === JSON.stringify(saved.data.rules);
  storeDraft(saved, current ? { ...pendingDraft, revision: saved.revision } : pendingDraft);
  if (draftKey(before) !== draftKey(saved)) storeDraft(before);
}

export function RuleManager({
  doc,
  close,
  save,
  initial,
  locate,
  notify,
  selected = [],
  onSelect,
  onOptimizePower,
  refresh,
}: ManagerProps) {
  const sections = getSections();
  const [restored] = useState(() => loadDraft(doc));
  const [draft, setDraft] = useState(() => restored?.draft ?? draftOf(doc.data.rules ?? {}));
  const [revision, setRevision] = useState(() => restored?.revision ?? doc.revision);
  const [page, setPage] = useState<Page>(
    initial === 'global' ? (restored?.page ?? initial) : initial,
  );
  const [dirty, setDirty] = useState(!!restored);
  const [region, setRegion] = useState(0);
  const [leave, setLeave] = useState<(() => void) | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const importFile = useRef<HTMLInputElement>(null);
  const categories = useRef<HTMLElement>(null);
  const [importName, setImportName] = useState(() => typeof restored?.importName === 'string' ? restored.importName : '');
  const [importPreview, setImportPreview] = useState<{ before: DiagnosticReport; after: DiagnosticReport }>();
  const [resolved, setResolved] = useState<RuleReport>();
  const [report, setReport] = useState<DiagnosticReport & { pair_analysis?: PairMeasurement[] }>();
  const nets = netNames(doc);
  const [net, setNet] = useState(
    () => doc.data.objects.find((o) => o.net && selected.includes(o.id))?.net ?? nets[0] ?? '',
  );
  const layers = copperNames(doc.data) as Layer[];
  const [layer, setLayer] = useState<Layer>('F.Cu');
  const classes = draft.net_classes ?? [];
  const scopes = draft.scopes ?? [];
  const pairs = draft.differential_pairs ?? [];
  const stale = revision !== doc.revision;
  const base = { document_id: doc.id, expected_revision: revision };

  useEffect(() => {
    // On narrow windows the categories form a scrollable horizontal strip.
    const nav = categories.current;
    if (!nav) return;
    const observer = new ResizeObserver(() => {
      nav.querySelector('[aria-pressed="true"]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    });
    observer.observe(nav);
    return () => observer.disconnect();
  }, [page]);
  useEffect(() => {
    if (dirty) storeDraft(doc, { revision, draft, page, importName });
  }, [dirty, revision, draft, page, importName, doc.id, doc.path]);
  function requestExit(action = close) {
    if (busy) return;
    if (!dirty) {
      action();
      return;
    }
    setLeave(() => action);
  }
  function exitWithDraft(keep: boolean) {
    storeDraft(doc, keep ? { revision, draft, page, importName } : undefined);
    if (keep) notify(t('规则草稿已保留在本次会话中', 'Rule draft kept for this session'));
    (leave ?? close)();
  }
  function reset() {
    storeDraft(doc);
    setDraft(draftOf(doc.data.rules ?? {}));
    setRevision(doc.revision);
    setDirty(false);
    setResolved(undefined);
    setReport(undefined);
    setError('');
    setImportName('');
    setImportPreview(undefined);
  }
  function update(patch: Draft) {
    setDirty(true);
    setResolved(undefined);
    setReport(undefined);
    setImportPreview(undefined);
    setError('');
    setDraft({ ...draft, ...patch });
  }
  async function importRules(file: File) {
    setError('');
    setBusy(true);
    try {
      if (file.size > 1024 * 1024) throw Error(t('规则文件超过 1 MB', 'Rule file exceeds 1 MB'));
      let value: unknown;
      try {
        value = JSON.parse(await file.text());
      } catch {
        throw Error(t('规则文件不是有效的 JSON', 'Rule file is not valid JSON'));
      }
      if (!value || typeof value !== 'object' || Array.isArray(value))
        throw Error(t('无效的规则文件格式', 'Invalid rule file format'));
      const envelope = value as Record<string, unknown>;
      if (envelope.format !== 'pcbcraft-rules' || envelope.version !== 1 ||
          !envelope.rules || typeof envelope.rules !== 'object' || Array.isArray(envelope.rules))
        throw Error(t('规则文件格式或版本不受支持', 'Unsupported rule file format or version'));
      const rules = envelope.rules as BoardRules;
      // The native resolver validates the complete rule set against this board's
      // stackup without modifying the document. It also works for an empty board.
      await request('board.rules_report', {
        ...base, rules, net: nets[0] || '__rule_import__', layer: layers[0] || 'F.Cu',
      });
      const imported = draftOf(rules);
      const normalized = rulesOf(imported);
      const preview = await previewImportedRules(normalized);
      setDraft(imported);
      setDirty(true);
      setResolved(undefined);
      setReport(undefined);
      setImportPreview(preview);
      setPage('report');
      setImportName(typeof envelope.name === 'string' && envelope.name.trim() ? envelope.name.trim() : file.name);
      notify(t('规则文件已导入草稿，应用后生效', 'Rules imported as a draft. Apply to make them active.'));
    } catch (e) {
      setError(t('导入规则失败：', 'Could not import rules: ') + String(e));
    } finally {
      setBusy(false);
    }
  }
  async function previewImportedRules(rules: BoardRules) {
    const before = await request<DiagnosticReport>('board.drc', base);
    const after = await request<DiagnosticReport>('board.width_trial', {
      ...base, preview: true, net: nets[0] || '__rule_import__', rules,
    });
    return { before, after };
  }
  async function run(action: 'save' | 'resolve' | 'check' | 'preview-import') {
    if (stale || busy) return;
    setError('');
    setBusy(true);
    try {
      if (action === 'preview-import') {
        setImportPreview(await previewImportedRules(rulesOf(draft)));
        setPage('report');
      } else if (action === 'check') {
        setReport(undefined);
        setReport(await request('board.drc', base));
      } else if (action === 'resolve') {
        setResolved(undefined);
        setResolved(
          await request('board.rules_report', {
            ...base,
            rules: rulesOf(draft),
            net: net.trim(),
            layer,
          }),
        );
      } else {
        await save(rulesOf(draft), revision);
        storeDraft(doc);
        notify(t('设计规则已应用', 'Design rules applied'));
        close();
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  const needsPreview = !!importName && !importPreview;
  const importPage = page === 'quality' || (page === 'report' && !!importName);
  const importButton = (
    <button className="rule-import-button" disabled={busy || stale || doc.read_only}
      onClick={() => importFile.current?.click()}>
      <Icon name="ui/file-plus-2" size={16} />
      {t('导入规则文件（替换草稿）', 'Import rules file (replace draft)')}
    </button>
  );

  function content() {
    switch (page) {
      case 'global':
        return (
          <>
            <p>
              {t(
                '留空时不额外限制。推荐线宽用于自动选宽，过孔上限为 0 时禁止换层过孔。',
                'Leave fields blank for no extra limit. Automatic routing uses the preferred width. Set the via limit to zero to prevent layer changes.',
              )}
            </p>
            <h3>{t('走线和网络', 'Tracks and nets')}</h3>
            <Limits layers={layers} value={draft} change={update} />
            <h3>{t('孔与板边', 'Holes and edges')}</h3>
            <div className="rules-fields">
              <Fields
                value={draft}
                change={update}
                fields={[
                  'min_drill',
                  'min_via_diameter',
                  'min_annular_ring',
                  'board_edge_clearance',
                  'hole_clearance',
                ]}
              />
            </div>
            <div className="rule-example">
              <p>
                {t(
                  '工艺示例仅补充未设置的最小值。投板前按板厂能力核对。',
                  'The example fills empty minimum values. Check your fabricator’s limits before ordering.',
                )}
              </p>
              <button
                onClick={() =>
                  update(
                    Object.fromEntries(
                      Object.entries(factoryExample).filter(([key]) => !draft[key as Field]),
                    ),
                  )
                }
              >
                {layers.length === 2 ? t('补入双层示例', 'Fill two-layer example') : t('补入示例最小值','Fill example limits')}
              </button>
            </div>
          </>
        );
      case 'classes':
        return (
          <>
            <p>
              {t(
                '每个网络只能属于一个网络类。线宽范围、铜间距和允许布线层受全局约束。',
                'Assign each net to a single class. Width, clearance and routing layers must respect global rules.',
              )}
            </p>
            <ListEditor<(typeof classes)[number]>
              key="classes"
              title={t('网络类', 'Net class')}
              rows={classes}
              create={() => ({ name: '', nets: '' })}
              update={(rows) => update({ net_classes: rows })}
              render={(value, change) => (
                <>
                  <label>
                    {t('名称', 'Name')}
                    <input value={value.name} onChange={(e) => change({ name: e.target.value })} />
                  </label>
                  <NetworkField
                    title={t('网络（逗号分隔）', 'Nets (comma separated)')}
                    value={value.nets}
                    change={(nets) => change({ nets })}
                    nets={nets}
                  />
                  <Limits layers={layers} value={value} change={change} />
                </>
              )}
            />
          </>
        );
      case 'matrix':
        return <Matrix draft={draft} update={update} />;
      case 'scopes':
        return (
          <>
            <p>
              {t(
                '筛选条件取交集，全部留空匹配所有网络。每个字段优先选取数值较大的优先级，再受全局与网络类限制。',
                'All filters must match. Leave them empty for all nets. Higher priorities win for each field, subject to global and class limits.',
              )}
            </p>
            <ListEditor<(typeof scopes)[number]>
              key="scopes"
              title={t('作用域', 'Scope')}
              rows={scopes}
              create={() => ({
                name: '',
                priority: String(
                  scopes.reduce((max, s) => Math.max(max, Number(s.priority) || 0), 0) + 10,
                ),
                enabled: true,
              })}
              update={(rows) => update({ scopes: rows })}
              render={(v, change) => (
                <>
                  <div className="rules-fields">
                    <label>
                      {t('规则名称', 'Rule name')}
                      <input value={v.name} onChange={(e) => change({ name: e.target.value })} />
                    </label>
                    <Fields fields={['priority']} value={v} change={change} />
                    <label className="rules-check">
                      <input
                        type="checkbox"
                        checked={v.enabled !== false}
                        onChange={(e) => change({ enabled: e.target.checked })}
                      />
                      {t('启用此规则', 'Enable this rule')}
                    </label>
                    <label>
                      {t('匹配网络类', 'Net class filter')}
                      <select
                        value={v.net_class ?? ''}
                        onChange={(e) => change({ net_class: e.target.value || undefined })}
                      >
                        <option value="">{t('全部', 'All')}</option>
                        {v.net_class && !classes.some((c) => c.name === v.net_class) && (
                          <option value={v.net_class}>
                            {t('已移除 ·', 'Removed ·')} {v.net_class}
                          </option>
                        )}
                        {classes.map((c, i) => c.name && <option key={i}>{c.name}</option>)}
                      </select>
                    </label>
                    <label>
                      {t('匹配铜层', 'Layer filter')}
                      <select
                        value={v.layer ?? ''}
                        onChange={(e) =>
                          change({ layer: (e.target.value || undefined) as Layer | undefined })
                        }
                      >
                        <option value="">{t('全部', 'All')}</option>
                        {layers.map((l) => (
                          <option key={l} value={l}>
                            {layerName[l]}
                          </option>
                        ))}
                      </select>
                    </label>
                  </div>
                  <NetworkField
                    title={t('匹配网络', 'Net filter')}
                    value={v.nets ?? ''}
                    change={(nets) => change({ nets })}
                    nets={nets}
                  />
                  <h3>{t('约束值', 'Limits')}</h3>
                  <Limits layers={layers} value={v} change={change} />
                </>
              )}
            />
          </>
        );
      case 'pairs':
        return (
          <>
            <p>
              {t(
                '线边间距按同层平行部分检查。填入参考网络后，检查走线中心线在参考层已填充铜区的投影覆盖。',
                'Check edge gaps along parallel traces on the same layer. Enter a reference net to check coverage by filled copper on the reference layer.',
              )}
            </p>
            <div className="rules-toolbar pair-lookup">
              <button disabled={stale || dirty || !pairs.length} onClick={() => run('check')}>
                <Icon name="ui/ruler" size={16} />
                {t('测量明细', 'Measurements')}
              </button>
              {dirty && <p>{t('有未应用的草稿，请先应用规则。', 'Apply pending rule edits first.')}</p>}
            </div>
            <ListEditor<(typeof pairs)[number]>
              key="pairs"
              title={t('差分对', 'Pair')}
              rows={pairs}
              create={() => ({ name: '', positive: '', negative: '' })}
              update={(rows) => update({ differential_pairs: rows })}
              render={(v, change) => (
                <>
                  <div className="rules-fields">
                    <label>
                      {t('差分对名称', 'Pair name')}
                      <input value={v.name} onChange={(e) => change({ name: e.target.value })} />
                    </label>
                    {(['positive', 'negative'] as const).map((k, i) => (
                      <label key={k}>
                        {i ? t('负端网络', 'Negative net') : t('正端网络', 'Positive net')}
                        <input
                          list="rule-nets"
                          value={v[k]}
                          onChange={(e) => change({ [k]: e.target.value })}
                        />
                      </label>
                    ))}
                    <Fields
                      fields={['min_gap', 'max_gap', 'max_skew', 'max_uncoupled']}
                      value={v}
                      change={change}
                    />
                    <label>
                      {t('参考网络', 'Reference net')}
                      <input
                        list="rule-nets"
                        placeholder={t('未检查', 'Unchecked')}
                        value={v.reference_net ?? ''}
                        onChange={(e) => change({ reference_net: e.target.value })}
                      />
                    </label>
                  </div>
                  <p>
                    {t(
                      '设置最大耦合间距时，未填的最大未耦合长度按 0 mm 检查。多端网络还需按实际端点核对长度差。',
                      'When a maximum coupled gap is set, blank uncoupled length means 0 mm. Check endpoint lengths for multi-terminal nets.',
                    )}
                  </p>
                </>
              )}
            />
            {!stale && report && (
              report.pair_analysis?.length
                ? <PairResults doc={doc} pairs={report.pair_analysis} expanded />
                : <p role="status">{t('未得到差分测量结果。', 'No pair measurements available.')}</p>
            )}
          </>
        );
      case 'quality':
        return (
          <>
            <RoutingQuality draft={draft} update={update} />
            {!needsPreview && <p>{t(
              '要合并重复线或清除冗余图元，应用规则后打开「设计 → 布线清理」。',
              'To merge duplicates or remove redundant objects, apply your rules and open Design → Routing cleanup.',
            )}</p>}
          </>
        );
      case 'style':
      case 'groups':
      case 'bypass':
      case 'impedance':
      case 'routing':
        return <RoutingRules key={page+doc.id+doc.revision} {...{page,doc,draft,update,dirty,layers,nets,setBusy}} fail={setError}
          pick={onSelect ? ids=>requestExit(()=>onSelect(ids)) : undefined}
          committed={async(rev,method)=>{
            markHistoryEdit(doc.id,rev,method);
            storeDraft(doc);
            await refresh?.();
            notify(t('已更新走线，请重新验收','Routes updated. Re-run acceptance.'));
            close();
          }}/>;
      case 'widths':
      case 'presets':
      case 'regions':
      case 'neck':
      case 'taper':
        return (
          <WidthRules
            page={page}
            doc={doc}
            draft={draft}
            update={update}
            net={net}
            initialRegion={region}
            onRegion={setRegion}
            selectPage={setPage}
            baseFields={<Fields value={draft} fields={widths} change={update} />}
          />
        );
      case 'review':
        return (
          <WidthReview
            doc={doc}
            draft={draft}
            dirty={dirty}
            update={update}
            selected={selected}
            pick={onSelect ? (ids) => requestExit(() => onSelect(ids)) : undefined}
            optimize={
              onOptimizePower ? (name) => requestExit(() => onOptimizePower(name)) : undefined
            }
            busy={busy}
            setBusy={setBusy}
            fail={setError}
            committed={async (rev) => {
              markHistoryEdit(doc.id, rev, 'board.width_trial');
              storeDraft(doc);
              setDirty(false);
              await refresh?.();
              notify(
                t(
                  '已应用几何修改，供电和温升需重新计算',
                  'Geometry updated. Recheck power and temperature.',
                ),
              );
              close();
            }}
          />
        );
      case 'resolve':
        return (
          <>
            <p>
              {t(
                '使用当前草稿按网络和铜层查询，无需先应用。对象间距还要叠加矩阵与差分对的最小间距。',
                'Preview draft constraints for a net and layer before applying. Matrix and differential pair limits also affect object clearance.',
              )}
            </p>
            <div className="rules-fields">
              <label>
                {t('查询网络', 'Net')}
                <input
                  list="rule-nets"
                  value={net}
                  onChange={(e) => {
                    setNet(e.target.value);
                    setResolved(undefined);
                  }}
                />
              </label>
              <label>
                {t('查询铜层', 'Layer')}
                <select
                  value={layer}
                  onChange={(e) => {
                    setLayer(e.target.value as Layer);
                    setResolved(undefined);
                  }}
                >
                  {layers.map((l) => (
                    <option key={l} value={l}>
                      {layerName[l]}
                    </option>
                  ))}
                </select>
              </label>
              <button disabled={!net.trim() || stale} onClick={() => run('resolve')}>
                {t('查询生效规则', 'Resolve rules')}
              </button>
            </div>
            {resolved && <EffectiveRules report={resolved} />}
          </>
        );
      case 'report':
        if (importName) {
          return importPreview ? <ImportProof {...importPreview} doc={doc} locate={locate} /> : null;
        }
        return (
          <>
            <div className="rules-toolbar">
              <p>
                {dirty
                  ? t('有未应用的草稿，请先应用规则。', 'Apply pending rule edits first.')
                  : t(
                      '按当前文档检查几何、布线质量和连通性。',
                      'Check geometry, routing quality and connectivity in the current document.',
                    )}
              </p>
              <button disabled={stale || dirty} onClick={() => run('check')}>
                {t('运行 DRC', 'Run DRC')}
              </button>
            </div>
            {report?.pair_analysis && <PairResults doc={doc} pairs={report.pair_analysis} />}
            {report && <IssueList doc={doc} locate={locate} report={report} />}
          </>
        );
    }
  }

  return (
    <Dialog
      title={t('设计规则', 'Design rules')}
      wide
      close={() => {
        if (leave) setLeave(null);
        else requestExit();
      }}
    >
      <div className="rules-workspace rule-manager">
        <span className="rule-board">{doc.name} · r{revision}</span>
        <div className="rules-body" inert={!!leave}>
          <nav ref={categories} aria-label={t('规则分类', 'Rule categories')}>
            {(Object.keys(sections) as Page[]).map((id) => {
              const n =
                id === 'classes'
                  ? classes.length
                  : id === 'pairs'
                    ? pairs.length
                    : id === 'scopes'
                      ? scopes.length
                      : undefined;
              return (
                <button
                  key={id}
                  disabled={busy}
                  aria-pressed={id === page}
                  onClick={() => {
                    setPage(id);
                    setError('');
                  }}
                >
                  <Icon name={sections[id][1]} size={16} />
                  {sections[id][0]}
                  {!!n && <span aria-hidden="true">{n}</span>}
                </button>
              );
            })}
          </nav>
          <section key={page} className={importPage ? 'rule-import-page' : undefined}>
            <div className="rules-toolbar">
              <h2>{sections[page][0]}</h2>
              {page === 'report' && importName ? (
                <button disabled={busy || stale} onClick={() => setPage('quality')}>
                  <Icon name="ui/arrow-left" size={16} />
                  {t('返回编辑', 'Edit draft')}
                </button>
              ) : <span className="quiet">{t('尺寸单位 mm', 'Dimensions in mm')}</span>}
            </div>
            <fieldset disabled={busy || stale}>
              {importName && (
                <div className="rule-package" role="note">
                  <span aria-hidden="true" />
                  <div>
                    <b title={importName}>
                      {importName === 'PCBCraft 通用 PCB 默认规则（1 oz）'
                        ? t(importName, 'PCBCraft general PCB defaults (1 oz)')
                        : importName}
                    </b>
                    <p>{t('规则包元数据保留在原文件中，应用时仅写入 rules。',
                          'Package metadata stays in the file. Only rules are applied.')}</p>
                  </div>
                  <div>
                    {importButton}
                    <small>pcbcraft-rules v1 · JSON ≤ 1 MiB</small>
                  </div>
                </div>
              )}
              <datalist id="rule-nets">
                {nets.map((n) => (
                  <option value={n} key={n} />
                ))}
              </datalist>
              {content()}
              {needsPreview && importPage && (
                <div className="rule-hint">
                  {t('导入草稿需要重新预览，确认整板检查结果后再应用。',
                     'Preview the imported draft again before applying.')}
                </div>
              )}
            </fieldset>
          </section>
        </div>
        {stale && (
          <div role="alert">
            {t('文档已更改，旧草稿无法应用。', 'Board changed. Cannot apply an older draft.')}　
            <button onClick={reset}>
              {t('放弃旧草稿并重新加载', 'Discard old draft and reload')}
            </button>
          </div>
        )}
        {error && <div role="alert">{error}</div>}
        {leave ? (
          <footer
            className="draft-guard"
            role="alertdialog"
            aria-label={t('离开规则草稿', 'Leave rule draft')}
          >
            <span>{t('规则尚未应用，是否保留草稿？', 'Keep pending rule edits?')}</span>
            <button autoFocus onClick={() => setLeave(null)}>
              {t('继续编辑', 'Keep editing')}
            </button>
            <button onClick={() => exitWithDraft(false)}>{t('放弃草稿', 'Discard draft')}</button>
            <button className="primary" onClick={() => exitWithDraft(true)}>
              {t('保留草稿', 'Keep draft')}
            </button>
          </footer>
        ) : (
          <footer>
            <span role="status" className={dirty ? 'rule-dirty' : undefined}>
              {busy
                ? t('正在处理…', 'Working…')
                : dirty
                  ? t('草稿未应用', 'Unapplied draft')
                  : t('尺寸单位 mm', 'Dimensions in mm')}
            </span>
            <input
              ref={importFile}
              type="file"
              accept="application/json,.json"
              aria-label={t('规则 JSON 文件', 'Rules JSON file')}
              hidden
              onChange={(e) => {
                const file = e.target.files?.[0];
                if (file) void importRules(file);
                e.target.value = '';
              }}
            />
            {!importName && importButton}
            {page !== 'review' && (
              <button
                className="rule-review"
                disabled={busy || stale}
                onClick={() => {
                  setError('');
                  setPage('review');
                }}
              >
                <Icon name="ui/eye" size={16} />
                {t('试算与复核', 'Preflight and review')}
              </button>
            )}
            {needsPreview && (
              <button className="primary rule-recheck" disabled={busy || stale} onClick={() => run('preview-import')}>
                {t('预览导入规则', 'Preview imported rules')}
              </button>
            )}
            <button disabled={busy} onClick={() => requestExit()}>
              {dirty ? t('取消', 'Cancel') : t('关闭窗口', 'Close window')}
            </button>
            <button
              className="primary rule-apply"
              disabled={busy || stale || !dirty || doc.read_only || page === 'review' || needsPreview}
              onClick={() => run('save')}
            >
              {dirty && !needsPreview && <Icon name="ui/check" size={16} />}
              {t('应用', 'Apply')}
            </button>
          </footer>
        )}
      </div>
    </Dialog>
  );
}

function netNames(doc: Doc) {
  return Array.from(new Set(doc.data.objects.flatMap((o) => (o.net ? [o.net] : [])))).sort();
}

type CleanupResult = DiagnosticReport & {
  committed: boolean;
  merged_tracks: number;
  removed_tracks: number;
  removed_vias: number;
  before_diagnostics: Diagnostic[];
  removed_ids: string[];
  changed_ids: string[];
};

export function CleanupDialog({
  doc,
  close,
  notify,
  locate,
  refresh,
  selected,
}: Controls & {
  refresh: () => Promise<unknown>;
  selected: string[];
}) {
  const [text, setText] = useState(() =>
    Array.from(
      new Set(doc.data.objects.flatMap((o) => (selected.includes(o.id) && o.net ? [o.net] : []))),
    ).join(', '),
  );
  const [preview, setPreview] = useState<CleanupResult>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const stale = !!preview && (preview.document_id !== doc.id || preview.revision !== doc.revision);
  const nets = netNames(doc);
  const changed =
    !!preview && !!(preview.removed_tracks || preview.removed_vias || preview.changed_ids.length);
  async function run(apply: boolean) {
    if (busy || (apply && (!preview || !changed || stale))) return;
    const names = networkList(text);
    if (text.trim() && (!names.length || names.some((n) => !nets.includes(n)))) {
      setError(t('请从当前板图中选择有效网络', 'Select an existing board net'));
      return;
    }
    if (!apply) setPreview(undefined);
    setBusy(true);
    setError('');
    try {
      const result = await request<CleanupResult>('board.cleanup', {
        document_id: doc.id,
        expected_revision: apply ? preview!.revision : doc.revision,
        preview: !apply,
        ...(names.length && { nets: names }),
      });
      if (!apply) setPreview(result);
      else {
        if (result.committed) markHistoryEdit(doc.id, result.revision, 'board.cleanup');
        setPreview(undefined);
        await refresh();
        notify(
          t('已清理 ', 'Removed') +
            result.removed_tracks +
            t(' 段走线、', ' tracks and ') +
            result.removed_vias +
            t(' 个过孔', 'vias'),
        );
        close();
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog
      title={t('布线清理', 'Routing cleanup')}
      wide
      close={() => {
        if (!busy) close();
      }}
    >
      <div className="rules-workspace">
        <section className="rule-cleanup">
          <fieldset disabled={busy}>
            <p>
              {t(
                '预览将合并的重复走线和可移除的冗余图元。锁定对象保持不变，应用后可以撤销。',
                'Preview merged traces and redundant objects to remove. Locked objects remain unchanged. You can undo all changes together.',
              )}
            </p>
            <NetworkField
              title={t('清理网络，留空为全部', 'Nets to clean, blank for all')}
              value={text}
              change={(v) => {
                setText(v);
                setPreview(undefined);
                setError('');
              }}
              nets={nets}
            />
            {preview && (
              <>
                <table>
                  <thead>
                    <tr>
                      <th>{t('移除走线', 'Removed traces')}</th>
                      <th>{t('其中合并', 'Merged')}</th>
                      <th>{t('移除过孔', 'Removed vias')}</th>
                      <th>{t('质量提示', 'Findings')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td>
                        {preview.removed_tracks} {t('段', 'segments')}
                      </td>
                      <td>
                        {preview.merged_tracks} {t('段', 'segments')}
                      </td>
                      <td>
                        {preview.removed_vias} {t('个', 'vias')}
                      </td>
                      <td>
                        {preview.before_diagnostics.length} → {preview.diagnostics.length}{' '}
                        {t('项', 'items')}
                      </td>
                    </tr>
                  </tbody>
                </table>
                {!changed && (
                  <p role="status">
                    {t(
                      '所选范围内没有可自动清理的图元。',
                      'No automatic cleanup available in this selection.',
                    )}
                  </p>
                )}
                {changed && (
                  <details>
                    <summary>{t('变更清单', 'Changes')}</summary>
                    <table>
                      <thead>
                        <tr>
                          <th>{t('操作', 'Action')}</th>
                          <th>{t('网络', 'Net')}</th>
                          <th>{t('类型', 'Type')}</th>
                          <th>{t('位置 (mm)', 'Position (mm)')}</th>
                          <th>{t('图层', 'Layer')}</th>
                        </tr>
                      </thead>
                      <tbody>
                        {doc.data.objects
                          .filter(
                            (o) =>
                              preview.removed_ids.includes(o.id) ||
                              preview.changed_ids.includes(o.id),
                          )
                          .map((o) => (
                            <tr key={o.id}>
                              <td>
                                {preview.removed_ids.includes(o.id)
                                  ? t('移除', 'Remove')
                                  : t('调整', 'Adjust')}
                              </td>
                              <td>{o.net}</td>
                              <td>{o.type === 'via' ? t('过孔', 'Via') : t('走线', 'Track')}</td>
                              <td>
                                {o.x / MM}, {o.y / MM}
                              </td>
                              <td>{o.layer}</td>
                            </tr>
                          ))}
                      </tbody>
                    </table>
                  </details>
                )}
                <h3>{t('清理前的质量提示', 'Findings before cleanup')}</h3>
                <IssueList
                  doc={doc}
                  locate={locate}
                  report={{ ...preview, diagnostics: preview.before_diagnostics }}
                />
                {preview.diagnostics.length > 0 && (
                  <details>
                    <summary>{t('清理后仍需复核的项目', 'Remaining findings')}</summary>
                    <Diagnostics items={preview.diagnostics} />
                  </details>
                )}
              </>
            )}
          </fieldset>
        </section>
        {stale && (
          <div role="alert">
            {t('文档已修改，请重新预览。', 'Document changed. Preview again.')}
          </div>
        )}
        {error && <div role="alert">{error}</div>}
        <footer>
          <span role="status">
            {busy
              ? t('正在计算…', 'Calculating…')
              : preview
                ? t('预览 · 尚未修改板图', 'Preview · no edits applied')
                : ''}
          </span>
          <button disabled={busy} onClick={close}>
            {t('取消', 'Cancel')}
          </button>
          <button disabled={busy} onClick={() => run(false)}>
            {t('预览清理', 'Preview cleanup')}
          </button>
          <button
            disabled={busy || stale || !changed}
            className="primary"
            onClick={() => run(true)}
          >
            {t('应用清理', 'Apply cleanup')}
          </button>
        </footer>
      </div>
    </Dialog>
  );
}
