import { useState } from 'react';
import { t } from './i18n';
import { MM, type Doc } from './model';

import { approvalSteps, isRoute, type Mode, type Equation } from './applicationModel';

type Placement = { ref: string; x: number; y: number; rotation: number };
type Check = {
  level: 'required' | 'advisory' | 'review';
  kind: string;
  ok: boolean | null;
  message: string;
  actual?: number;
  limit?: number;
  op?: string;
  source?: number;
  unit?: string;
  method?: string;
  reason?: string;
};
type Rule = Pick<Check, 'level' | 'kind' | 'message' | 'source'> & {
  pins?: string[];
  nets?: string[];
  min_mm?: number;
  max_mm?: number;
};
export type Report = {
  approved: boolean;
  status: 'READY' | 'HOLD';
  preview_key?: string;
  can_apply?: boolean;
  added?: { tracks: number; vias: number };
  calculated: Record<string, number>;
  bom: {
    ref: string;
    mpn: string;
    part_id: string;
    value: string;
    role: string;
    available: boolean;
    target?: number;
  }[];
  connections: { net: string; pins: string[] }[];
  placements: Placement[];
  terminals?: Record<string, string | null>;
  checks: Check[];
  evidence: unknown[];
  rules: Rule[];
};
const tabs = ['bom', 'nets', 'layout', 'checks', 'evidence'] as const;
const level = (l: Check['level']) =>
  l === 'required'
    ? t('要求', 'Required')
    : l === 'advisory'
      ? t('建议', 'Advisory')
      : t('复核', 'Review');
const source = (i?: number) =>
  Number.isSafeInteger(i) ? t('依据 ', 'Source') + (Number(i) + 1) : '';
const value = (n: number) => Number(n.toPrecision(9)).toString();
const unit = (u?: string) => (u === 'ohm' ? 'Ω' : u);

function Bill({ r, eq }: { r: Report; eq: Equation[] }) {
  return (
    <>
      <h3>
        {t('器件清单', 'Components')} · {r.bom.length}
      </h3>
      <table>
        <thead>
          <tr>
            <th>{t('位号', 'Ref')}</th>
            <th>{t('用途', 'Role')}</th>
            <th>{t('型号与料号', 'Part / ID')}</th>
            <th>{t('标称值', 'Value')}</th>
            <th>{t('状态', 'Status')}</th>
          </tr>
        </thead>
        <tbody>
          {r.bom.map((p) => (
            <tr key={p.ref}>
              <td>{p.ref}</td>
              <td>{p.role}</td>
              <td>
                {p.mpn || '—'}
                <small>{p.part_id}</small>
              </td>
              <td>
                {p.value || '—'}
                {p.target != null && (
                  <small>
                    {t('目标 ', 'Target')}
                    {value(p.target)}
                  </small>
                )}
              </td>
              <td className={p.available ? 'app-good' : 'app-warning'}>
                {p.available ? t('可用', 'Ready') : t('缺件', 'Missing')}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {Object.keys(r.calculated).length > 0 && (
        <>
          <h3>{t('计算结果', 'Calculated values')}</h3>
          <div className="app-calculated">
            {Object.entries(r.calculated).map(([key, n]) => {
              const e = eq.find((v) => v.key === key);
              return (
                <div key={key}>
                  <small>{key}</small>
                  <strong>
                    {value(n)} {unit(e?.unit)}
                  </strong>
                  {e && (
                    <small>
                      {e.expr} · {source(e.source)}
                    </small>
                  )}
                </div>
              );
            })}
          </div>
        </>
      )}
    </>
  );
}
function Nets({ r }: { r: Report }) {
  const nc = Object.keys(r.terminals ?? {}).filter((k) => r.terminals?.[k] === null);
  return (
    <>
      <h3>
        {t('网络', 'Nets')} · {r.connections.length}
      </h3>
      <table>
        <thead>
          <tr>
            <th>{t('网络', 'Net')}</th>
            <th>{t('端点', 'Terminals')}</th>
          </tr>
        </thead>
        <tbody>
          {r.connections.map((n) => (
            <tr key={n.net}>
              <td>{n.net}</td>
              <td>{n.pins.join(' · ')}</td>
            </tr>
          ))}
          {nc.length > 0 && (
            <tr>
              <td>{t('明确悬空', 'Explicit NC')}</td>
              <td>{nc.join(' · ')}</td>
            </tr>
          )}
        </tbody>
      </table>
    </>
  );
}
// Relative positions only. Do not infer copper, clearances or part size.
function Layout({ points, actual }: { points: Placement[]; actual: boolean }) {
  const range = (key: 'x' | 'y') => {
    const vals = points.map((p) => p[key]),
      lo = Math.min(...vals),
      hi = Math.max(...vals);
    return { span: hi - lo, mid: (lo + hi) / 2 };
  };
  const x = range('x'),
    y = range('y');
  const scale = Math.min(440 / (x.span || 1), 100 / (y.span || 1));
  const labels: { x: number; y: number }[] = [];
  return (
    <>
      <h3>
        {actual ? t('现图布局', 'Board placement') : t('参考布局', 'Reference placement')} ·{' '}
        {points.length}
      </h3>
      {points.length > 0 && (
        <figure className="app-map">
          <svg viewBox="0 0 600 136" role="img" aria-label={t('元件锚点', 'Component anchors')}>
            {points.map((p) => {
              const px = 300 + (p.x - x.mid) * scale,
                py = 68 - (p.y - y.mid) * scale;
              const show = !labels.some((q) => Math.abs(q.y - py) < 17 && Math.abs(q.x - px) < 86);
              if (show) labels.push({ x: px, y: py });
              return (
                <g key={p.ref}>
                  <title>{p.ref}</title>
                  <circle cx={px} cy={py} r="4" fill="var(--blue)" />
                  {show && (
                    <text x={px + 8} y={py + 4} fill="var(--ink)" fontSize="13">
                      {p.ref.length > 8 ? p.ref.slice(0, 7) + '…' : p.ref}
                    </text>
                  )}
                </g>
              );
            })}
          </svg>
          <figcaption>
            {t('锚点示意，不含封装边界', 'Anchors only. Footprint outlines omitted.')}
          </figcaption>
        </figure>
      )}
      <table>
        <thead>
          <tr>
            <th>{t('位号', 'Ref')}</th>
            <th>X (mm)</th>
            <th>Y (mm)</th>
            <th>{t('旋转', 'Rotation')}</th>
          </tr>
        </thead>
        <tbody>
          {points.map((p) => (
            <tr key={p.ref}>
              <td>{p.ref}</td>
              <td>{p.x / MM}</td>
              <td>{p.y / MM}</td>
              <td>{p.rotation}°</td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}
function Checks({ r, mode }: { r: Report; mode: Mode }) {
  return (
    <>
      <h3>
        {isRoute(mode)
          ? t('布线检查', 'Routing checks')
          : mode === 'audit'
            ? t('现图检查', 'Document audit')
            : t('方案检查', 'Design checks')}{' '}
        · {r.checks.length}
      </h3>
      {r.checks.map((c, i) => {
        const failed = c.level === 'required' && c.ok !== true;
        const suffix = typeof c.unit === 'string' ? ' ' + c.unit : '';
        const name =
          c.ok === true
            ? t('已通过', 'Passed')
            : failed
              ? t('未通过', 'Failed')
              : t('待复核', 'Review');
        return (
          <div className="app-check" key={i}>
            <span className={c.ok === true ? 'app-pass' : failed ? 'app-fail' : 'app-review'}>
              {name}
            </span>
            <div>
              {c.message}
              <small>
                {[
                  level(c.level),
                  c.kind,
                  typeof c.actual === 'number'
                    ? t('实测/计算 ', 'Actual') + value(c.actual) + suffix
                    : '',
                  typeof c.limit === 'number'
                    ? t('限值 ', 'Limit') +
                      (typeof c.op === 'string' ? c.op + ' ' : '') +
                      value(c.limit) +
                      suffix
                    : '',
                  typeof c.method === 'string' ? c.method : '',
                  source(c.source),
                ]
                  .filter(Boolean)
                  .join(' · ')}
              </small>
              {typeof c.reason === 'string' && <small>{c.reason}</small>}
            </div>
          </div>
        );
      })}
      <h3>
        {t('布局规则', 'Layout rules')} · {r.rules.length}
      </h3>
      {r.rules.map((q, i) => (
        <p key={i}>
          {level(q.level)} · {q.message}
          <small>
            {[
              q.kind,
              Array.isArray(q.pins) ? q.pins.join(' ↔ ') : '',
              Array.isArray(q.nets) ? q.nets.join(' ↔ ') : '',
              typeof q.min_mm === 'number' ? '≥ ' + q.min_mm + ' mm' : '',
              typeof q.max_mm === 'number' ? '≤ ' + q.max_mm + ' mm' : '',
              source(q.source),
            ]
              .filter(Boolean)
              .join(' · ')}
          </small>
        </p>
      ))}
    </>
  );
}
function Evidence({ items }: { items: unknown[] }) {
  return (
    <>
      <h3>
        {t('方案依据', 'Evidence')} · {items.length}
      </h3>
      {items.map((v, i) => {
        const row = (v && typeof v === 'object' ? v : {}) as Record<string, unknown>;
        const label = typeof row.label === 'string' ? row.label : '—';
        const page =
          typeof row.page === 'number' ? t('第 ' + row.page + ' 页', 'p. ' + row.page) : '—';
        return (
          <div className="app-evidence" key={i}>
            <strong>
              {i + 1}　{label} · {page}
            </strong>
            <div>{typeof row.url === 'string' ? row.url : '—'}</div>
            {typeof row.sha256 === 'string' && <small>SHA-256　{row.sha256}</small>}
          </div>
        );
      })}
    </>
  );
}
// A persisted instance holds a reference orientation. Footprints may have
// been moved or rotated individually since then, so audit the live board.
function boardPositions(doc: Doc, r: Report): Placement[] {
  const parts = new Map(
    doc.data.objects.filter((o) => o.type === 'footprint').map((o) => [o.name, o]),
  );
  return r.bom.flatMap(({ ref }) => {
    const fp = parts.get(ref);
    return fp ? [{ ref, x: fp.x, y: fp.y, rotation: fp.rotation ?? 0 }] : [];
  });
}
export function ApplicationReport({
  report: r,
  equations,
  mode,
  doc,
}: {
  report: Report;
  equations: Equation[];
  mode: Mode;
  doc: Doc;
}) {
  const board = doc.kind === 'pcb';
  const actual = board && mode !== 'preview';
  const [tab, setTab] = useState<(typeof tabs)[number]>(
    mode !== 'preview' || r.status !== 'READY' ? 'checks' : board ? 'layout' : 'bom',
  );
  const labels = [
    t('物料', 'BOM'),
    t('网络', 'Nets'),
    t('布局', 'Layout'),
    t('检查', 'Checks'),
    t('依据', 'Evidence'),
  ];
  const pending = r.checks.some((c) => c.ok !== true);
  const ok = r.status === 'READY';
  return (
    <>
      <nav aria-label={t('方案详情', 'Design details')}>
        {tabs.map((id, i) => (
          <button key={id} aria-pressed={id === tab} onClick={() => setTab(id)}>
            {labels[i]}
          </button>
        ))}
        <span className={ok && !pending ? 'app-pass' : 'app-review'}>
          {isRoute(mode)
            ? t('试布', 'Route')
            : mode === 'audit'
              ? t('现图', 'Audit')
              : t('预览', 'Preview')}{' '}
          · {!ok ? t('待处理', 'HOLD') : pending ? t('待复核', 'Review') : t('就绪', 'Ready')}
        </span>
      </nav>
      {!r.approved && (
        <p className="app-warning">
          {t('仅供测算。', 'Preview only.')} {approvalSteps()}
        </p>
      )}
      {isRoute(mode) && r.added && (
        <div className="app-route">
          {mode === 'auto' ? t('自动试布', 'Auto route') : t('参考试布', 'Reference route')} ·{' '}
          {t(
            '新增 ' + r.added.tracks + ' 段走线，' + r.added.vias + ' 个过孔',
            r.added.tracks +
              (r.added.tracks === 1 ? ' track, ' : ' tracks, ') +
              r.added.vias +
              (r.added.vias === 1 ? ' via to add' : ' vias to add'),
          )}
        </div>
      )}
      {tab === 'bom' && <Bill r={r} eq={equations} />}
      {tab === 'nets' && <Nets r={r} />}
      {tab === 'layout' && (
        <Layout actual={actual} points={actual ? boardPositions(doc, r) : r.placements} />
      )}
      {tab === 'checks' && <Checks r={r} mode={mode} />}
      {tab === 'evidence' && <Evidence items={r.evidence} />}
    </>
  );
}
