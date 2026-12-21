import { copperNames } from './stackup';
import { useState, useEffect, useRef } from 'react';
import { readPreferences } from './preferences';
import { t } from './i18n';
import { MM, type Doc } from './model';
import type { Draft } from './boardRules';
import { parseMm, parsePresets, widthText, type PolicyDraft, type WidthRegion } from './widthPolicy';
import { Icon } from './shared';

type Region = WidthRegion<string>;
export type WidthPage = 'widths' | 'presets' | 'regions' | 'neck' | 'taper';

type Figure = { entry: number; narrow: number; taper: number; length: number; preview: number };
function NeckPreview({ data, index }: { data?: Figure; index: number }) {
  const previous = useRef<{ index: number; data: Figure } | null>(null);
  useEffect(() => {
    if (data) previous.current = { index, data };
  }, [index, data]);
  const shown = data ?? (previous.current?.index === index ? previous.current.data : undefined);
  return (
    <>
      {!data && (
        <small>{t('输入无效，暂保留上次有效预览。', 'Invalid input. Keeping the last valid preview.')}</small>
      )}
      {shown && <NeckFigure {...shown} />}
    </>
  );
}
function NeckFigure({
  entry,
  narrow,
  taper,
  length,
  preview,
}: {
  entry: number;
  narrow: number;
  taper: number;
  length: number;
  preview: number;
}) {
  const margin = 35,
    left = 143,
    right = 497;
  const height = 37 * Math.min(1, narrow / entry);
  const slope = (right - left) * Math.min(0.5, taper / preview);
  return (
    <div className="neck-figure">
      <svg viewBox="0 0 640 228" role="img" aria-label={t('缩颈尺寸示意', 'Neck-down dimensions')}>
        <rect
          x={left}
          y={16}
          width={right - left}
          height={176}
          fill="#61e3cd0a"
          stroke="#448e8c"
          strokeDasharray="5 5"
          rx="6"
        />
        <path fill="#ff816a" d={'M0 69H' + left + 'V143H0Z M640 69H' + right + 'V143H640Z'} />
        <polygon
          points={[
            [left, 69],
            [left + slope, 106 - height],
            [right - slope, 106 - height],
            [right, 69],
            [right, 143],
            [right - slope, 106 + height],
            [left + slope, 106 + height],
            [left, 143],
          ]
            .map((pt) => pt.join(','))
            .join(' ')}
          fill="#5ce0c8"
        />
        <path d="M0 106H640" stroke="#fff9" strokeDasharray="5 5" />
        <g textAnchor="middle" fontSize="14" fill="#ecf2ff">
          <text x="320" y={margin + 3}>
            {widthText(preview)} mm　/　{widthText(length)} mm
          </text>
          <text x="70" y="100" fill="#112034">
            {widthText(entry)} mm
          </text>
          <text x="570" y="100" fill="#112034">
            {widthText(entry)} mm
          </text>
          <text x="320" y="62" fill="#74e8d7">
            {widthText(narrow)} mm
          </text>
          <path
            d={'M' + (left + slope / 2) + ' 128l-48 38h-43 M' + (right - slope / 2) + ' 128l48 38h43'}
            stroke="#ffcf82"
            fill="none"
          />
          <text x={left + slope / 2 - 55} y="185" fill="#ffcf82">
            {widthText(taper)} mm
          </text>
          <text x={right - slope / 2 + 55} y="185" fill="#ffcf82">
            {widthText(taper)} mm
          </text>
          <text x="320" y="213">
            {t('沿中心线计长，含两端渐变', 'Centerline length includes both tapers')}
          </text>
        </g>
      </svg>
    </div>
  );
}

export function WidthRules({
  page,
  doc,
  draft,
  update,
  net,
  selectPage,
  initialRegion,
  onRegion,
  baseFields,
}: {
  page: WidthPage;
  doc: Doc;
  draft: Draft;
  update: (patch: Draft) => void;
  net: string;
  selectPage: (p: WidthPage) => void;
  initialRegion: number;
  onRegion: (i: number) => void;
  baseFields: React.ReactNode;
}) {
  const policy = draft.width_policy ?? {};
  const [shortcut] = useState(() => readPreferences().keys.width.toUpperCase());
  const regions = policy.regions ?? [];
  const index = Math.min(initialRegion, regions.length - 1);
  const region = regions[index];
  const patch = (changes: Partial<PolicyDraft>) => update({ width_policy: { ...policy, ...changes } });
  const change = (changes: Partial<Region>) =>
    patch({ regions: regions.map((r, i) => (i === index ? { ...r, ...changes } : r)) });
  const min = parseMm(draft.min_track_width ?? '') || 0;
  const max = parseMm(draft.max_track_width ?? '') || Infinity;
  const preference = parseMm(draft.preferred_track_width ?? '') || Math.min(max, Math.max(min, 250000));
  const [lengthDraft, setLengthDraft] = useState('');
  const [candidate, setCandidate] = useState('');
  const [warning, setWarning] = useState('');
  const add = () => {
    const n = regions.length + 1;
    const name = t('出线区', 'Breakout') + ' ' + n;
    const points = doc.data.objects.filter((o) => o.net === net && o.type === 'pad');
    const cx = points[0]?.x ?? 0,
      cy = points[0]?.y ?? 0;
    // A new region has no effect until the user checks its bounds and enables it.
    const row: Region = {
      name,
      net: net || undefined,
      layer: 'F.Cu',
      enabled: false,
      priority: String(Math.max(0, ...regions.map((r) => Number(r.priority) || 0)) + 10),
      x1: String((cx - MM) / MM),
      y1: String((cy - MM) / MM),
      x2: String((cx + MM) / MM),
      y2: String((cy + MM) / MM),
      min_width_nm: String((min || Math.min(150000, preference)) / MM),
      max_length_nm: '1.5',
      taper_nm: '0.1',
    };
    patch({ regions: [...regions, row] });
    onRegion(n - 1);
  };
  let sizes: number[] = [];
  let issue = '';
  try {
    sizes = parsePresets(policy.presets_nm ?? '');
  } catch (e) {
    issue = String(e);
  }
  const links = (
    <div className="width-tabs">
      {(
        [
          ['widths', t('连续性', 'Continuity')],
          ['presets', t('规格', 'Presets')],
          ['regions', t('区域', 'Regions')],
          ['neck', t('缩颈', 'Neck-down')],
          ['taper', t('渐变', 'Tapers')],
        ] as const
      ).map(([id, name]) => (
        <button key={id} type="button" aria-pressed={id === page} onClick={() => selectPage(id)}>
          {name}
        </button>
      ))}
    </div>
  );
  if (page === 'widths')
    return (
      <>
        <div className="width-bounds">{baseFields}</div>
        <div className="width-baseline">
          {[min, preference, max].map((value, i) => (
            <div key={i}>
              <span>
                {[t('下限', 'Minimum'), t('首选 / 默认', 'Preferred / default'), t('上限', 'Maximum')][i]}
              </span>
              <div>
                <i
                  style={{
                    height:
                      Number.isFinite(value) && value > 0
                        ? Math.max(1, Math.min(26, (value * 13) / preference))
                        : 0,
                  }}
                />
              </div>
              <b>{Number.isFinite(value) && value > 0 ? widthText(value) + ' mm' : '—'}</b>
            </div>
          ))}
        </div>
        <p>
          {t(
            '先遵守线宽范围和间距。走线遇到折点保持目标宽度，切换铜层后重新检查该层的约束。按 ' +
              shortcut +
              ' 选择规则、继承、手动或智能缩颈。',
            'Width and gap limits apply first. Bends keep the target width. Layer changes recheck the limits. Press ' +
              shortcut +
              ' to choose a routing width source.',
          )}
        </p>
        <div className="width-entry-row">
          <button onClick={() => selectPage('presets')}>
            <Icon name="ui/list" />
            {t('编辑标准线宽', 'Edit width presets')} · {sizes.length}
          </button>
          <button onClick={() => selectPage('regions')}>
            <Icon name="ui/scan" />
            {t('管理缩颈区域', 'Manage regions')} · {regions.length}
          </button>
        </div>
        <h3>{t('生效顺序', 'Effective regions')}</h3>
        {regions.length === 0 ? (
          <p>
            {t(
              '未启用缩颈区域。使用规则首选值，手动值仍受上下限约束。',
              'No regions. Routes use the preferred width and manual values respect hard limits.',
            )}
          </p>
        ) : (
          <table>
            <thead>
              <tr>
                <th>{t('优先级', 'Priority')}</th>
                <th>{t('区域', 'Region')}</th>
                <th>{t('网络 / 层', 'Net / layer')}</th>
                <th>{t('下限', 'Min')} mm</th>
                <th>{t('限长', 'Max length')} mm</th>
              </tr>
            </thead>
            <tbody>
              {regions
                .map((r, i) => ({ r, i }))
                .sort((a, b) => Number(b.r.priority) - Number(a.r.priority))
                .map(({ r, i }) => (
                  <tr key={i}>
                    <td>{r.priority}</td>
                    <td>
                      <button
                        onClick={() => {
                          onRegion(i);
                          selectPage('regions');
                        }}
                      >
                        {r.name || '—'}
                        {r.enabled === false && ' · ' + t('停用', 'Off')}
                      </button>
                    </td>
                    <td>
                      {r.net || '*'} / {r.layer || '*'}
                    </td>
                    <td>{r.min_width_nm}</td>
                    <td>{r.max_length_nm}</td>
                  </tr>
                ))}
            </tbody>
          </table>
        )}
      </>
    );
  if (page === 'presets')
    return (
      <>
        {links}
        <label>
          {t('标准线宽列表 (mm)', 'Width presets (mm)')}
          <input
            value={policy.presets_nm ?? ''}
            placeholder="0.15, 0.2, 0.25, 0.3, 0.35"
            onChange={(e) => {
              patch({ presets_nm: e.target.value });
              setWarning('');
            }}
          />
        </label>
        <div className="rules-toolbar">
          <input
            aria-label={t('新增线宽', 'New width')}
            inputMode="decimal"
            value={candidate}
            placeholder="mm"
            onChange={(e) => setCandidate(e.target.value)}
          />
          <button
            disabled={!!issue || !candidate.trim()}
            onClick={() => {
              const n = parseMm(candidate);
              if (!n || sizes.includes(n)) {
                setWarning(t('请输入不同的正数', 'Use a unique positive width'));
                return;
              }
              patch({
                presets_nm: [...sizes, n]
                  .sort((a, b) => a - b)
                  .map((v) => String(v / MM))
                  .join(', '),
              });
              setCandidate('');
              setWarning('');
            }}
          >
            {t('添加规格', 'Add size')}
          </button>
        </div>
        {(issue || warning) && <span role="alert">{issue || warning}</span>}
        <p>
          {t(
            '智能缩颈优先从系列中选宽。下表按全局范围预筛，实际走线还会检查网络类、层和区域。',
            'Smart neck-down prefers these sizes. This table shows global limits. Routing also checks the net class, layer and region.',
          )}
        </p>
        {sizes.length > 0 && (
          <table>
            <thead>
              <tr>
                <th>mm</th>
                <th>{t('相对宽度', 'Relative width')}</th>
                <th>{t('全局范围', 'Global range')}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {sizes.map((n) => (
                <tr key={n}>
                  <td>{widthText(n)}</td>
                  <td>
                    <span
                      className="width-rule-size"
                      style={{ height: Math.max(1, (n * 20) / sizes.at(-1)!) }}
                    />
                  </td>
                  <td>
                    {n < min
                      ? t('低于下限', 'Below minimum')
                      : n > max
                        ? t('高于上限', 'Above maximum')
                        : n === preference
                          ? t('首选', 'Preferred')
                          : t('可选', 'Available')}
                  </td>
                  <td>
                    <button
                      onClick={() =>
                        patch({
                          presets_nm: sizes
                            .filter((v) => v !== n)
                            .map((v) => String(v / MM))
                            .join(', '),
                        })
                      }
                    >
                      {t('移除', 'Remove')}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </>
    );
  const narrow = parseMm(region?.min_width_nm ?? '');
  const taper = parseMm(region?.taper_nm ?? '');
  const length = parseMm(region?.max_length_nm ?? '');
  const preview = parseMm(lengthDraft || (region?.max_length_nm ?? ''));
  const valid =
    narrow != null &&
    narrow > 0 &&
    taper != null &&
    length != null &&
    length > 2 * taper &&
    preview != null &&
    preview > 2 * taper;
  const boundError = !!narrow && (narrow < min || narrow > max);
  return (
    <>
      {links}
      <div className="rules-toolbar">
        <select
          aria-label={t('当前区域', 'Active region')}
          value={index}
          disabled={!region}
          onChange={(e) => {
            onRegion(Number(e.target.value));
            setLengthDraft('');
          }}
        >
          {!regions.length && <option value="-1">{t('暂无区域', 'No regions')}</option>}
          {regions.map((r, i) => (
            <option key={i} value={i}>
              {r.name || '—'} · {r.enabled === false ? t('停用', 'Off') : r.priority}
            </option>
          ))}
        </select>
        <button disabled={regions.length >= 128} onClick={add}>
          {t('添加区域', 'Add region')}
        </button>
        <button disabled={!region} onClick={() => patch({ regions: regions.filter((_, i) => i !== index) })}>
          {t('移除区域', 'Remove region')}
        </button>
      </div>
      <p>
        {t(
          '启用后，匹配网络和层的低于首选宽度的连续走线必须在允许区内。按中心线累计长度，拆分与拐角不清零。重叠区域优先采用较大的优先级。',
          'With a matching rule enabled, any continuous run below preferred width must stay in permitted regions. Splitting or turning does not reset its length. Higher priority wins overlaps.',
        )}
      </p>
      {region && (
        <>
          <div className="rules-fields">
            <label>
              {t('区域名称', 'Region name')}
              <input value={region.name} onChange={(e) => change({ name: e.target.value })} />
            </label>
            <label>
              {t('区域优先级', 'Region priority')}
              <input value={region.priority ?? ''} onChange={(e) => change({ priority: e.target.value })} />
            </label>
            <label className="rules-check">
              <input
                type="checkbox"
                checked={region.enabled !== false}
                onChange={(e) => change({ enabled: e.target.checked })}
              />
              {t('启用区域', 'Enable region')}
            </label>
            <label>
              {t('限定网络', 'Net filter')}
              <input
                list="rule-nets"
                placeholder={t('全部网络', 'All nets')}
                value={region.net ?? ''}
                onChange={(e) => change({ net: e.target.value })}
              />
            </label>
            <label>
              {t('限定铜层', 'Layer filter')}
              <select
                value={region.layer ?? ''}
                onChange={(e) => change({ layer: (e.target.value || undefined) as Region['layer'] })}
              >
                <option value="">{t('两层', 'Both')}</option>
                {copperNames(doc.data).map(l => <option key={l}>{l}</option>)}
              </select>
            </label>
          </div>
          {page === 'regions' && (
            <div className="rules-fields region-corners">
              {(['x1', 'y1', 'x2', 'y2'] as const).map((k) => (
                <label key={k}>
                  {k.toUpperCase()} (mm)
                  <input value={region[k]} onChange={(e) => change({ [k]: e.target.value })} />
                </label>
              ))}
            </div>
          )}
          <div className="rules-fields">
            {(
              [
                ['min_width_nm', t('缩颈下限', 'Neck minimum')],
                ['max_length_nm', t('最大连续长度', 'Max. length')],
                ['taper_nm', t('每端渐变长度', 'Taper per end')],
              ] as const
            ).map(([k, name]) => (
              <label key={k}>
                {name} (mm)
                <input
                  inputMode="decimal"
                  value={region[k]}
                  aria-invalid={k === 'min_width_nm' && boundError}
                  onChange={(e) => change({ [k]: e.target.value })}
                />
              </label>
            ))}
          </div>
          {boundError && (
            <strong role="alert">
              {t('缩颈下限超出全局范围，请检查基础线宽。', 'Neck minimum is outside global limits.')}
            </strong>
          )}
          <div className="width-entry-row">
            <label>
              {t('示意长度 (mm)', 'Illustration length (mm)')}
              <input
                value={lengthDraft}
                placeholder={region.max_length_nm}
                onChange={(e) => setLengthDraft(e.target.value)}
              />
            </label>
            {valid && (
              <b className={preview > length ? 'width-mismatch' : ''}>
                {preview > length ? t('缩颈超长', 'Over length') : t('剩余长度', 'Remaining length')}　
                {widthText(Math.abs(length - preview))} mm
              </b>
            )}
          </div>
          <NeckPreview
            index={index}
            data={valid && !boundError ? { entry: preference, narrow, taper, length, preview } : undefined}
          />
          {!valid && (
            <p role="alert">
              {t(
                '请检查正数与渐变长度，两个渐变需短于整个缩颈。',
                'Check dimensions. Both tapers must fit in the neck.',
              )}
            </p>
          )}
          <small>
            {t(
              '按全局首选值绘制示意。实际渐变由短线段组成，以试算和走线预览为准。',
              'Illustration uses the global target. Real tapers use short segments. Verify via preflight and routing preview.',
            )}
          </small>
        </>
      )}
    </>
  );
}
