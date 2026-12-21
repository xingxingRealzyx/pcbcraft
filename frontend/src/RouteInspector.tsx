import { copperNames } from './stackup';
import { useEffect, useLayoutEffect, useMemo, useState, useRef, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { request } from './bridge';
import { lengthText, unitName, parseLength } from './preferences';
import { type Doc, type Obj, type Point } from './model';
import { copperLayer, onCopperLayer, type RouteResult } from './routing';
import { widthText, type WidthSource } from './widthPolicy';
import type { RuleReport } from './boardRules';
import { Icon } from './shared';
import { t } from './i18n';
import './RouteInspector.css';

export function routeText(n?: number) {
  return n == null || unitName() === 'mm' ? widthText(n) : lengthText(n);
}
export function routeLength(s: string) {
  if (!/^\+?(?:\d+(?:[.,]\d{0,6})?|[.,]\d{1,6})\s*(?:mm|mil)?$/i.test(s.trim())) return;
  const v = parseLength(s);
  return v != null && v > 0 && v <= 2000_000_000 ? v : undefined;
}
export function failureText(preview: RouteResult) {
  const issue = preview.diagnostics[0];
  if (!issue) return t('没有合法的布线路径', 'No legal route');
  const reason = issue.message;
  const unit = unitName();
  if (issue.code === 'NECK_TOO_LONG' && issue.actual_nm != null && issue.required_nm != null) {
    return (
      reason +
      ' · ' +
      routeText(issue.actual_nm) +
      ' / ' +
      routeText(issue.required_nm) +
      ' ' +
      unit +
      ' · ' +
      t('超出', 'Over by') +
      ' ' +
      routeText(issue.actual_nm - issue.required_nm) +
      ' ' +
      unit
    );
  }
  const copper = preview.diagnostics.find((d) => d.code === 'COPPER_CLEARANCE');
  const actual = issue.full_width_gap_nm ?? copper?.actual_nm;
  const required = issue.required_gap_nm ?? copper?.required_nm;
  if (actual == null || required == null || actual >= required) return reason;
  return (
    reason +
    ' · ' +
    t('实际间距', 'Gap') +
    ' ' +
    routeText(actual) +
    ' / ' +
    routeText(required) +
    ' ' +
    unit +
    ' · ' +
    t('不足', 'Short by') +
    ' ' +
    routeText(required - actual) +
    ' ' +
    unit
  );
}
export const sources: WidthSource[] = ['rule', 'inherit', 'manual', 'smart'];
export function sourceName(source: WidthSource) {
  return {
    rule: t('使用规则首选', 'Rule preference'),
    inherit: t('继承相连线宽', 'Inherit width'),
    manual: t('手动指定', 'Manual width'),
    smart: t('智能缩颈', 'Smart neck-down'),
  }[source];
}
export function connectedTracks(doc: Doc, anchor: Point | undefined, layer: string, net?: string) {
  if (!anchor) return [];
  return doc.data.objects.filter(
    (o) =>
      o.type === 'track' &&
      o.width &&
      (!net || o.net === net) &&
      onCopperLayer(o, layer) &&
      ((o.x === anchor.x && o.y === anchor.y) || (o.x2 === anchor.x && o.y2 === anchor.y)),
  );
}

export function useResolvedWidth(doc: Doc, net: string | undefined, layer: string) {
  const [response, setResponse] = useState<RuleReport & { revision: number; document_id: string }>();
  const [error, setError] = useState('');
  const face = copperLayer(layer);
  useEffect(() => {
    setError('');
    if (!net || doc.data.imported_kicad || !copperNames(doc.data).includes(face)) return;
    let live = true;
    const timer = setTimeout(() => {
      request<RuleReport & { revision: number; document_id: string }>('board.rules_report', {
        document_id: doc.id,
        expected_revision: doc.revision,
        net,
        layer: face,
      })
        .then((report) => {
          if (live) setResponse(report);
        })
        .catch((e) => {
          if (live) setError(String(e));
        });
    }, 80);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [doc.id, doc.revision, doc.data.imported_kicad, net, face]);
  const report =
    response?.document_id === doc.id &&
    response.revision === doc.revision &&
    response.net === net &&
    response.layer === face
      ? response
      : undefined;
  const effective = report?.effective ?? doc.data.rules;
  const min = effective?.min_track_width || 0,
    max = effective?.max_track_width || 0;
  const preferred = Math.max(min, Math.min(max || Infinity, effective?.preferred_track_width || 250_000));
  return { report, min, max, preferred, error };
}

// The desktop inspector lives beside the canvas. Narrow and embedded workspaces
// can collapse the host, so keep an overlay available without resizing the view.
function InspectorHost({ children, fallback }: { children: ReactNode; fallback: boolean }) {
  const [host, setHost] = useState<HTMLElement | null>(null);
  useLayoutEffect(() => {
    let target: HTMLElement | null = null;
    const visible = () => setHost(target && target.getBoundingClientRect().width > 100 ? target : null);
    const observer = new ResizeObserver(visible);
    function bind() {
      const next = document.getElementById('pcb-width-inspector');
      if (target === next) return;
      observer.disconnect();
      target = next;
      if (target) observer.observe(target);
      visible();
    }
    const mounts = new MutationObserver(bind);
    mounts.observe(document.querySelector('.workarea') ?? document.body, { childList: true, subtree: true });
    bind();
    return () => {
      mounts.disconnect();
      observer.disconnect();
    };
  }, []);
  return host ? (
    createPortal(children, host)
  ) : fallback ? (
    <aside className="floating-inspector">{children}</aside>
  ) : null;
}

type InspectorProps = {
  doc: Doc;
  net?: string;
  layer: string;
  preview: RouteResult | null;
  widthKey: string;
  source: WidthSource;
  choose: (v: WidthSource) => void;
  manual: string;
  setManual: (text: string) => void;
  lockedTarget?: number;
  lock: () => void;
  expanded: boolean;
  toggle: () => void;
  inheritId?: string;
  tracks: Obj[];
  selectTrack: (id: string) => void;
  original?: number;
  liveWidth?: number;
  openRules?: () => void;
  review?: () => void;
  children: ReactNode;
  resolved: ReturnType<typeof useResolvedWidth>;
};
export function RouteInspector({
  doc,
  net,
  widthKey,
  layer,
  preview,
  source,
  choose,
  manual,
  setManual,
  lockedTarget,
  lock,
  expanded,
  toggle,
  inheritId,
  tracks,
  selectTrack,
  original,
  liveWidth,
  openRules,
  review,
  resolved,
  children,
}: InspectorProps) {
  const { preferred, min, max, report, error } = resolved;
  const manualNm = routeLength(manual);
  const beforeEdit = useRef(manual);
  const unit = unitName();
  const imported = !!doc.data.imported_kicad;
  const locked=lockedTarget!=null;
  const manualMode = source === 'manual';
  const target = lockedTarget ?? (manualMode ? manualNm : source === 'inherit' ? original : preferred);
  const actual = liveWidth ?? target;
  const issue =
    manualMode && !manualNm
      ? t('请输入正数，最多六位小数', 'Enter a positive width, up to six decimals')
      : source === 'inherit' && !target
        ? tracks.length
          ? t('请选择一段相连的走线', 'Pick a connected trace')
          : t('需要从相连走线的端点开始', 'Start from a connected trace endpoint')
        : target && target < min
          ? t('低于线宽下限', 'Below minimum width')
          : target && max && target > max
            ? t('超过线宽上限', 'Above maximum width')
            : '';
  const scale = 24 / Math.max(actual || 0, original || preferred, 1);
  const policy = doc.data.rules?.width_policy;
  const regions = useMemo(
    () =>
      policy?.regions
        ?.filter(
          (r) =>
            r.enabled !== false && (!r.layer || r.layer === copperLayer(layer)) && (!r.net || r.net === net),
        )
        .sort((a, b) => (b.priority ?? 0) - (a.priority ?? 0)) ?? [],
    [policy, layer, net],
  );
  const presets = policy?.presets_nm ?? [];
  const options = [
    (report?.net_class || t('基础值', 'Base')) + ' · ' + routeText(preferred) + ' ' + unit,
    original ? routeText(original) + ' ' + unit : t('从起点取宽', 'Read at anchor'),
    manualNm ? routeText(manualNm) + ' ' + unit : t('输入数值', 'Enter width'),
    regions.length + ' ' + t('个匹配区域', 'matching regions'),
  ];
  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape' && expanded) {
      e.preventDefault();
      e.stopPropagation();
      toggle();
    }
  };
  return (
    <InspectorHost fallback={expanded}>
      <div className="route-inspector" onKeyDown={onKey}>
        <header>
          <b>{expanded ? t('线宽来源', 'Width source') : t('交互布线', 'Interactive routing')}</b>
          <button type="button" onClick={toggle}>
            {expanded ? t('返回布线', 'Routing') : t('选择线宽', 'Width')} <kbd>{widthKey}</kbd>
          </button>
        </header>
        <dl>
          <dt>{t('当前网络', 'Active net')}</dt>
          <dd>{net || '—'}</dd>
          <dt>{t('当前铜层', 'Layer')}</dt>
          <dd>{copperLayer(layer)}</dd>
        </dl>
        {!expanded && <div className="route-settings">{children}</div>}
        <div className="ri-line">
          <b>{t('线宽来源', 'Width source')}</b>
          {!imported && openRules && <button onClick={openRules}>{t('线宽规则', 'Width rules')} ↗</button>}
        </div>
        {expanded ? (
          <div className="ri-sources">
            {sources.map((value, i) => (
              <button
                type="button"
                key={value}
                aria-pressed={source === value}
                disabled={locked || (imported && value !== 'manual')}
                onClick={() => choose(value)}
              >
                <Icon
                  size={17}
                  name={'ui/' + ['list-checks', 'route', 'sliders-horizontal', 'waypoints'][i]}
                />
                <span>
                  {sourceName(value)}
                  <small>{options[i]}</small>
                </span>
                <kbd>{i + 1}</kbd>
              </button>
            ))}
          </div>
        ) : (
          <select
            aria-label={t('线宽来源', 'Width source')}
            value={source}
            disabled={imported || locked}
            onChange={(e) => choose(e.target.value as WidthSource)}
          >
            {sources.map((v, i) => (
              <option key={v} value={v}>
                {i + 1} · {sourceName(v)}
              </option>
            ))}
          </select>
        )}
        {source === 'inherit' && tracks.length > 1 && (
          <label>
            {t('相连走线', 'Connected trace')}
            <select value={inheritId ?? ''} disabled={locked} onChange={(e) => selectTrack(e.target.value)}>
              <option value="">{t('自动识别', 'Automatic')}</option>
              {tracks.map((o) => (
                <option key={o.id} value={o.id}>
                  {routeText(o.width)} {unit} · {o.id}
                </option>
              ))}
            </select>
          </label>
        )}
        <div className="ri-line">
          <label htmlFor="ri-width">
            {t('目标线宽', 'Target width')} · {unit}
          </label>
          <button
            className="ri-lock"
            title={t('只锁定本次布线目标', 'Lock this route target only')}
            aria-pressed={locked}
            disabled={!locked && (!target || !!issue)}
            onClick={lock}
          >
            {locked ? t('解锁', 'Unlock') : t('锁定', 'Lock')} <kbd>L</kbd>
          </button>
        </div>
        <input
          id="ri-width"
          value={manualMode ? manual : target ? routeText(target) : ''}
          placeholder="—"
          aria-label={t('线宽', 'Width') + ' (' + unit + ')'}
          aria-invalid={!!issue}
          inputMode="decimal"
          readOnly={!manualMode || locked}
          onChange={(e) => setManual(e.target.value)}
          onFocus={() => {
            beforeEdit.current = manual;
          }}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && manualMode && !locked) {
              e.preventDefault();
              e.stopPropagation();
              setManual(beforeEdit.current);
              e.currentTarget.blur();
            }
            if (e.key === 'Enter' && !issue) {
              if (manualMode && !locked) setManual(routeText(manualNm));
              e.currentTarget.blur();
            }
          }}
        />
        {manualMode && !locked && !!presets.length && (
          <div className="ri-presets">
            {presets.map((n) => (
              <button
                key={n}
                disabled={n < min || (!!max && n > max)}
                aria-pressed={manualNm === n}
                onClick={() => setManual(routeText(n))}
              >
                {routeText(n)}
              </button>
            ))}
          </div>
        )}
        {issue && <p role="alert">{issue}</p>}
        {error && <p role="alert">{error}</p>}
        {!imported && (
          <dl>
            <dt>{t('下限 / 上限', 'Min / max')}</dt>
            <dd>
              {routeText(min || undefined)} / {routeText(max || undefined)}
            </dd>
            <dt>{t('首选 / 默认', 'Preferred / default')}</dt>
            <dd>
              {routeText(preferred)} {unit}
            </dd>
            {report?.matched_scopes.length ? (
              <>
                <dt>{t('作用域', 'Scopes')}</dt>
                <dd>{report.matched_scopes.join(' › ')}</dd>
              </>
            ) : null}
          </dl>
        )}
        <div className="ri-preview">
          <div>
            <span>{original ? t('相连走线', 'Connected') : t('参考值', 'Reference')}</span>
            <span>
              {t('预览', 'Preview')} · {unit}
            </span>
          </div>
          <div className="ri-copper">
            <i style={{ height: Math.max(1, (original || preferred) * scale) }} />
            <i style={{ height: actual ? Math.max(1, actual * scale) : 0 }} />
          </div>
          <div>
            <b>{routeText(original || preferred)}</b>
            <b>{routeText(actual)}</b>
          </div>
        </div>
        {!!original && !!actual && actual < original && (
          <p className="ri-warning">
            {t('将缩窄', 'Narrows by')} {routeText(original - actual)} {unit} ·{' '}
            {t('请复核供电与温升', 'Check power and temperature')}
          </p>
        )}
        {source === 'smart' && (
          <div className="ri-regions">
            <b>{t('局部缩颈', 'Neck-down')}</b>
            {preview?.necks?.map((n, i) => (
              <div className="ri-neck" key={i}>
                {n.region} · {routeText(n.width_nm)} {unit}
                <progress max={n.max_length_nm} value={n.length_nm} />
                {routeText(n.length_nm)} / {routeText(n.max_length_nm)} {unit}
              </div>
            ))}
            {!regions.length && (
              <p>{t('当前网络和层未匹配区域', 'No matching region on this net and layer')}</p>
            )}
            {regions.map((r) => (
              <div key={r.name}>
                <b>{r.priority ?? 0}</b>　{r.name}
                <small>
                  {t('下限', 'Min')} {routeText(r.min_width_nm)} · {t('最长', 'Max length')}{' '}
                  {routeText(r.max_length_nm)} {unit}
                </small>
              </div>
            ))}
          </div>
        )}
        {!imported && review && (
          <button className="ri-review" onClick={review}>
            <Icon name="ui/git-compare" />
            {t('线宽复核', 'Width review')}
          </button>
        )}
      </div>
    </InspectorHost>
  );
}
