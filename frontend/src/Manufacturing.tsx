import { useState } from 'react';
import { t } from './i18n';
import { MM, type Doc } from './model';
import { copperNames, defaultThickness } from './stackup';
import { finishName } from './studio/finish';

const masks = [
  'green',
  'purple',
  'red',
  'yellow',
  'blue',
  'white',
  'black',
  'pink',
  'matte_green',
  'matte_black',
];
type Impedance = {
  net: string;
  negative_net?: string;
  layer: string;
  reference_layer: string;
  reference_net: string;
  target_ohm: number;
  tolerance_pct: number;
  gap?: number;
};
export type Correction = {
  center_mm?: [number, number];
  rotation_offset_deg?: number;
  polarity_pad?: string;
};
type Assembly = { require_lcsc: boolean; exclude: string[]; overrides: Record<string, Correction> };
export type Options = {
  profile: 'jlcpcb';
  process: {
    finish: string;
    mask: string;
    via_fill: string;
    via_mask_gap_nm?: number;
    impedance: Impedance[];
  };
  assembly?: Assembly;
};
export const defaultAssembly = (): Assembly => ({
  require_lcsc: false,
  exclude: [],
  overrides: {},
});
export const defaultOptions = (): Options => ({
  profile: 'jlcpcb',
  process: { finish: 'enig', mask: 'green', via_fill: 'none', impedance: [] },
});
export type FileRow = {
  name: string;
  archive_name?: string;
  kind: string;
  bytes: number;
  sha256: string;
  file_function?: string;
};
type Placement = {
  reference: string;
  object_id: string;
  lcsc: string;
  mpn: string;
  value: string;
  package: string;
  side: string;
  x_mm: number;
  y_mm: number;
  rotation: number;
  center_source: string;
  polarity_pad: string;
};
export type Manufacturing = {
  geometry?: {
    gerbers: number;
    holes: number;
    slots: number;
    profile_edges: number;
    valid: boolean;
  };
  plots?: FileRow[];
  process: {
    rule_version: string;
    via_in_pad: unknown[];
    via_mask?: {
      required_nm: number;
      surface_vias: number;
      smd_openings: number;
      below_limit: number;
    };
    limits: { min_trace_nm?: (number | null)[] };
    impedance: {
      request: Impedance;
      error?: string;
      max_error_pct?: number;
      reference_gaps?: number;
      measurements?: {
        width_nm: number;
        gap_nm?: number;
        estimated_ohm: number;
        error_pct: number;
      }[];
    }[];
  };
  assembly?: {
    placements: Placement[];
    excluded: { reference: string; reason: string; object_id: string }[];
  };
};
type Delta = { name: string; status: 'modified' | 'added' | 'removed' | 'unchanged' };
export type Comparison = {
  previous_revision: number;
  settings_changed: boolean;
  board_changed: boolean;
  previous_sha256: string;
  items: Delta[];
  plots: Delta[];
};

export function Change({ row }: { row?: Delta }) {
  if (!row) return <>—</>;
  const names = {
    modified: t('修改', 'Modified'),
    added: t('新增', 'Added'),
    removed: t('移除', 'Removed'),
    unchanged: t('一致', 'Unchanged'),
  };
  return <span className={'fab-delta ' + row.status}>{names[row.status]}</span>;
}

export function CorrectionFields({
  value,
  change,
}: {
  value: Correction;
  change: (v: Correction) => void;
}) {
  function patch<K extends keyof Correction>(key: K, next: Correction[K]) {
    const updated = { ...value };
    if (next === undefined) delete updated[key];
    else updated[key] = next;
    change(updated);
  }
  return (
    <>
      <label>
        <input
          type="checkbox"
          checked={!!value.center_mm}
          onChange={(e) => patch('center_mm', e.target.checked ? [0, 0] : undefined)}
        />
        {t('指定局部中心', 'Local center')}
      </label>
      {value.center_mm?.map((v, i) => (
        <label key={i}>
          {i ? 'Y / mm' : 'X / mm'}
          <input
            type="number"
            step="any"
            value={v}
            onChange={(e) =>
              patch(
                'center_mm',
                i ? [value.center_mm![0], +e.target.value] : [+e.target.value, value.center_mm![1]],
              )
            }
          />
        </label>
      ))}
      <label>
        {t('顶视补偿角 °', 'Angle offset °')}
        <input
          type="number"
          step="0.001"
          min="-360"
          max="360"
          value={value.rotation_offset_deg ?? ''}
          onChange={(e) =>
            patch('rotation_offset_deg', e.target.value === '' ? undefined : +e.target.value)
          }
        />
      </label>
      <label>
        {t('极性焊盘 ID', 'Polarity pad ID')}
        <input
          value={value.polarity_pad ?? ''}
          onChange={(e) => patch('polarity_pad', e.target.value || undefined)}
        />
      </label>
    </>
  );
}

export function Process({
  doc,
  value,
  change,
  result,
}: {
  doc: Doc;
  value: Options;
  change: (next: Options) => void;
  result?: Manufacturing;
}) {
  const layers = copperNames(doc.data);
  const p = value.process;
  const patch = (v: Partial<Options['process']>) => change({ ...value, process: { ...p, ...v } });
  const nets = Array.from(new Set(doc.data.objects.flatMap((o) => (o.net ? [o.net] : [])))).sort();
  const g = result?.geometry;
  const checks = result?.process;
  return (
    <>
      <div className="fab-card">
        <div className="fab-row">
          <b>{t('板厂工艺', 'Fabrication process')}</b>
          <small>
            FR-4 · {(doc.data.board_thickness_nm ?? defaultThickness(layers.length)) / MM} mm ·{' '}
            {t('铜厚取自当前叠层', 'Copper from board stackup')}
          </small>
        </div>
        <div className="fab-grid">
          <label>
            {t('表面处理', 'Surface finish')}
            <select value={p.finish} onChange={(e) => patch({ finish: e.target.value })}>
              <option value="enig">{t('沉金', 'ENIG')}</option>
              <option value="osp">OSP</option>
              <option value="hasl">{t('有铅喷锡', 'HASL')}</option>
              <option value="lead_free_hasl">{t('无铅喷锡', 'Lead-free HASL')}</option>
            </select>
          </label>
          <label>
            {t('生产阻焊', 'Production mask')}
            <select value={p.mask} onChange={(e) => patch({ mask: e.target.value })}>
              {masks.map((mask, i) => (
                <option key={mask} value={mask}>
                  {finishName(i)}
                </option>
              ))}
            </select>
          </label>
          <label>
            {t('过孔处理', 'Via fill')}
            <select value={p.via_fill} onChange={(e) => patch({ via_fill: e.target.value })}>
              <option value="none">{t('不指定填孔', 'No fill specified')}</option>
              <option value="ink">{t('油墨塞孔', 'Ink fill')}</option>
              <option value="resin_cap">{t('树脂塞孔 + 盖镀', 'Resin fill + cap')}</option>
              <option value="copper_cap">{t('铜浆塞孔 + 盖镀', 'Copper fill + cap')}</option>
            </select>
          </label>
          <label>
            {t('钻孔至贴片开窗 / µm', 'Drill to SMD mask / µm')}
            <select
              value={p.via_mask_gap_nm ?? ''}
              onChange={(e) => {
                const next = { ...p };
                if (e.target.value) next.via_mask_gap_nm = Number(e.target.value);
                else delete next.via_mask_gap_nm;
                change({ ...value, process: next });
              }}
            >
              <option value="">{t('不检查', 'Off')}</option>
              {[50, 75, 100, 150, 200, 250, 350].map((um) => (
                <option key={um} value={um * 1000}>
                  {um}
                </option>
              ))}
            </select>
          </label>
        </div>
        <small>
          {t(
            '按过孔钻孔边缘至贴片焊盘自动开窗的净距预警。该值由项目指定。',
            'Project warning limit from the via drill edge to automatic SMD mask openings. ',
          )}
          {t(
            '生产选项写入制造规格，与三维外观分开。下单时需在板厂选择相同工艺。',
            'Order these options at the factory. They are recorded in the specification, independent of 3D appearance.',
          )}
        </small>
        <details>
          <summary>
            {t('阻抗控制', 'Controlled impedance')} · {p.impedance.length}
          </summary>
          <datalist id="fab-nets">
            {nets.map((n) => (
              <option key={n} value={n} />
            ))}
          </datalist>
          {p.impedance.map((z, i) => {
            const update = (u: Partial<Impedance>) =>
              patch({ impedance: p.impedance.map((x, j) => (i === j ? { ...x, ...u } : x)) });
            return (
              <div className="fab-grid fab-edit" key={i}>
                {(['net', 'negative_net', 'reference_net'] as const).map((key, j) => (
                  <label key={key}>
                    {
                      [
                        t('信号网络', 'Signal net'),
                        t('负端（可选）', 'Negative (optional)'),
                        t('参考网络', 'Reference net'),
                      ][j]
                    }
                    <input
                      list="fab-nets"
                      value={z[key] ?? ''}
                      onChange={(e) =>
                        update({
                          ...(key === 'negative_net' && !e.target.value ? { gap: undefined } : {}),
                          [key]:
                            key === 'negative_net' && !e.target.value ? undefined : e.target.value,
                        })
                      }
                    />
                  </label>
                ))}
                {(['layer', 'reference_layer'] as const).map((key) => (
                  <label key={key}>
                    {key === 'layer' ? t('信号层', 'Signal layer') : t('参考层', 'Reference layer')}
                    <select value={z[key]} onChange={(e) => update({ [key]: e.target.value })}>
                      {layers.map((l) => (
                        <option key={l}>{l}</option>
                      ))}
                    </select>
                  </label>
                ))}
                <label>
                  {t('目标 Ω', 'Target Ω')}
                  <input
                    type="number"
                    value={z.target_ohm}
                    onChange={(e) => update({ target_ohm: +e.target.value })}
                  />
                </label>
                <label>
                  {t('容差 %', 'Tolerance %')}
                  <input
                    type="number"
                    value={z.tolerance_pct}
                    onChange={(e) => update({ tolerance_pct: +e.target.value })}
                  />
                </label>
                {z.negative_net && (
                  <label>
                    {t('线边距 mm', 'Gap mm')}
                    <input
                      type="number"
                      step="any"
                      value={z.gap === undefined ? '' : z.gap / MM}
                      onChange={(e) =>
                        update({
                          gap: e.target.value ? Math.round(+e.target.value * MM) : undefined,
                        })
                      }
                    />
                  </label>
                )}
                <button onClick={() => patch({ impedance: p.impedance.filter((_, j) => j !== i) })}>
                  {t('移除目标', 'Remove target')}
                </button>
              </div>
            );
          })}
          <button
            onClick={() =>
              patch({
                impedance: [
                  ...p.impedance,
                  {
                    net: '',
                    layer: layers[0],
                    reference_layer: layers[1] ?? layers[0],
                    reference_net: 'GND',
                    target_ohm: 50,
                    tolerance_pct: 10,
                  },
                ],
              })
            }
          >
            {t('添加阻抗目标', 'Add impedance target')}
          </button>
          <p>
            {t(
              '使用当前实铜和叠层估算，最终叠构由板厂确认。',
              'Estimated from copper and stackup. Confirm the final construction with the fabricator.',
            )}
          </p>
          {checks?.impedance?.map((z, i) => (
            <div key={i} className="fab-card">
              <b>
                {[z.request.net, z.request.negative_net].filter(Boolean).join(' / ')} ·{' '}
                {z.request.target_ohm} Ω · {z.request.layer} → {z.request.reference_layer}
              </b>
              {z.error ? (
                <p className="fab-warning">{z.error}</p>
              ) : (
                <>
                  <small>
                    {t('最大偏差', 'Max. error')} {z.max_error_pct?.toFixed(2)}% ·{' '}
                    {t('参考面缺口', 'Reference gaps')} {z.reference_gaps}
                  </small>
                  <div className="fab-table">
                    <table>
                      <thead>
                        <tr>
                          <th>{t('线宽 mm', 'Width mm')}</th>
                          <th>{t('实测间距 mm', 'Measured gap mm')}</th>
                          <th>{t('估算 Ω', 'Estimate Ω')}</th>
                          <th>{t('偏差', 'Error')}</th>
                        </tr>
                      </thead>
                      <tbody>
                        {z.measurements?.map((m, j) => (
                          <tr key={j}>
                            <td>{m.width_nm / MM}</td>
                            <td>{m.gap_nm ? m.gap_nm / MM : '—'}</td>
                            <td>{m.estimated_ohm.toFixed(2)}</td>
                            <td>{m.error_pct.toFixed(2)}%</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                </>
              )}
            </div>
          ))}
        </details>
      </div>
      {value.assembly && (
        <AssemblySettings
          doc={doc}
          settings={value.assembly}
          change={(assembly) => change({ ...value, assembly })}
        />
      )}
      {checks && (
        <div className="fab-card">
          <div className="fab-row">
            <b>{t('制造检查', 'Fabrication checks')}</b>
            <small>{checks.rule_version}</small>
          </div>
          <div className="fab-row">
            {g?.valid && (
              <strong className="fab-ok">
                {t('反解析一致', 'Geometry matched')} · {g.gerbers} {t('层图形', 'plots')} ·{' '}
                {g.holes} {t('孔', g.holes === 1 ? 'hole' : 'holes')} · {g.slots}{' '}
                {t('槽', g.slots === 1 ? 'slot' : 'slots')} · {g.profile_edges}{' '}
                {t('段板框', 'outline segments')}
              </strong>
            )}
            <span>
              {t('盘中孔', 'Via in pad')} · {checks.via_in_pad?.length ?? 0}
            </span>
          </div>
          {checks.via_mask && (
            <strong className={checks.via_mask.below_limit ? 'fab-delta modified' : undefined}>
              {t('钻孔至贴片开窗', 'Drill to SMD mask')} · {checks.via_mask.required_nm / 1000} µm ·{' '}
              {checks.via_mask.below_limit} {t('处不足', 'below limit')}
              <small>
                {' · '}
                {t('表面过孔', 'Surface vias')} {checks.via_mask.surface_vias} /{' '}
                {t('开窗', 'Openings')} {checks.via_mask.smd_openings}
              </small>
            </strong>
          )}
          {Array.isArray(checks.limits?.min_trace_nm) && (
            <small>
              {t('各层线宽下限', 'Layer width limits')} ·{' '}
              {checks.limits.min_trace_nm.map((v) => (v == null ? '—' : v / MM)).join(' / ')} mm
            </small>
          )}
        </div>
      )}
    </>
  );
}

function AssemblySettings({
  doc,
  settings,
  change,
}: {
  doc: Doc;
  settings: Assembly;
  change: (next: Assembly) => void;
}) {
  const refs = doc.data.objects
    .flatMap((o) => (o.type === 'footprint' && o.name ? [o.name] : []))
    .sort();
  const [selected, set] = useState('');
  const ref = refs.includes(selected) ? selected : refs[0];
  const excluded = settings.exclude.includes(ref);
  function correct(c: Correction) {
    const pairs = Object.entries(settings.overrides).filter(([name]) => name !== ref);
    if (Object.keys(c).length) pairs.push([ref, c]);
    change({ ...settings, overrides: Object.fromEntries(pairs) });
  }
  return (
    <details className="fab-card">
      <summary>
        {t('贴装策略与位号修正', 'Assembly and placement overrides')} · {settings.exclude.length}{' '}
        {t('手动排除', 'manual exclusions')} · {Object.keys(settings.overrides).length}{' '}
        {t('修正', 'overrides')}
      </summary>
      <label>
        <input
          type="checkbox"
          checked={settings.require_lcsc}
          onChange={(e) => change({ ...settings, require_lcsc: e.target.checked })}
        />
        {t('缺少立创料号时阻止交付', 'Require LCSC part numbers')}
      </label>
      {!!ref && (
        <>
          <div className="fab-row">
            <label>
              {t('位号', 'Reference')}
              <select
                aria-label={t('位号', 'Reference')}
                value={ref}
                onChange={(e) => set(e.target.value)}
              >
                {refs.map((name) => (
                  <option key={name} value={name}>
                    {name}
                    {settings.exclude.includes(name)
                      ? ' ×'
                      : Object.hasOwn(settings.overrides, name)
                        ? ' *'
                        : ''}
                  </option>
                ))}
              </select>
            </label>
            <label>
              <input
                type="checkbox"
                checked={excluded}
                disabled={Object.hasOwn(settings.overrides, ref)}
                onChange={(e) =>
                  change({
                    ...settings,
                    exclude: e.target.checked
                      ? [...settings.exclude, ref]
                      : settings.exclude.filter((n) => n !== ref),
                  })
                }
              />
              {t('从两张表中排除', 'Omit from both sheets')}
            </label>
            <button disabled={!Object.hasOwn(settings.overrides, ref)} onClick={() => correct({})}>
              {t('清除修正', 'Clear override')}
            </button>
          </div>
          {!excluded && (
            <div className="fab-grid">
              <CorrectionFields
                value={Object.hasOwn(settings.overrides, ref) ? settings.overrides[ref] : {}}
                change={correct}
              />
            </div>
          )}
          <small>
            {t(
              '使用封装局部坐标，角度补偿按顶视逆时针。留空沿用器件库。',
              'Footprint-local centers and top-view CCW offsets. Leave blank for library defaults.',
            )}
          </small>
        </>
      )}
    </details>
  );
}

export function SmtRows({
  result,
  bom,
  locate,
}: {
  result: NonNullable<Manufacturing['assembly']>;
  bom: boolean;
  locate: (id: string, ref: string) => void;
}) {
  const [q, setQuery] = useState('');
  const sources: Record<string, string> = {
    library: t('器件库', 'Library'),
    body: t('本体', 'Body'),
    step: t('STEP 估算', 'STEP estimate'),
    origin: t('封装原点', 'Footprint origin'),
    pads: t('焊盘估算', 'Pad estimate'),
    override: t('手动修正', 'Override'),
  };
  const reasons: Record<string, string> = {
    testpoint: t('测试点', 'Test point'),
    no_smd: t('无同面贴片焊盘', 'No same-side SMD pads'),
    no_paste: t('无钢网开窗', 'No paste'),
    library: t('库中排除', 'Library exclusion'),
    manual: t('手动排除', 'Manual'),
    document: t('工程排除', 'Document'),
    dnp: 'DNP',
  };
  return (
    <>
      <div className="fab-row">
        <input
          type="search"
          value={q}
          placeholder={t('位号、值、料号或封装', 'Ref, value, part or package')}
          onChange={(e) => setQuery(e.target.value)}
        />
        <b>
          {result.placements.length} {t('个贴装', 'placements')} · {result.excluded.length}{' '}
          {t('个已排除', 'excluded')}
        </b>
      </div>
      <small>
        {t(
          '双面均按顶视逆时针角度。下单时在贴装预览中核对估算中心、极性和旋转方向。',
          'Both sides use top-view CCW angles. Check estimated centers, polarity and rotation in the placement preview before ordering.',
        )}
      </small>
      <div className="fab-table">
        <table>
          <thead>
            <tr>
              {[
                'Designator',
                'Comment',
                'Footprint',
                ...(bom
                  ? ['MPN', t('立创料号', 'LCSC')]
                  : [
                      'Layer',
                      'Mid X / mm',
                      'Mid Y / mm',
                      'Rotation',
                      t('中心依据', 'Center source'),
                      t('极性焊盘', 'Polarity pad'),
                    ]),
              ].map((k) => (
                <th key={k}>{k}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {result.placements
              .filter((p) =>
                [p.reference, p.value, p.package, p.lcsc, p.mpn]
                  .join(' ')
                  .toLowerCase()
                  .includes(q.toLowerCase()),
              )
              .map((p) => (
                <tr key={p.object_id}>
                  <td>
                    <button onClick={() => locate(p.object_id, p.reference)}>{p.reference}</button>
                  </td>
                  <td>{p.value}</td>
                  <td>{p.package}</td>
                  {bom ? (
                    <>
                      <td>{p.mpn || '—'}</td>
                      <td>{p.lcsc || '—'}</td>
                    </>
                  ) : (
                    <>
                      <td>{p.side === 'top' ? 'T' : 'B'}</td>
                      <td>{p.x_mm}</td>
                      <td>{p.y_mm}</td>
                      <td>{p.rotation}°</td>
                      <td>{sources[p.center_source]}</td>
                      <td>{p.polarity_pad || '—'}</td>
                    </>
                  )}
                </tr>
              ))}
          </tbody>
        </table>
      </div>
      {!!result.excluded.length && (
        <div className="fab-card">
          <b>{t('排除项', 'Exclusions')}</b>
          {result.excluded.map((e) => (
            <div key={e.object_id} className="fab-row">
              <button onClick={() => locate(e.object_id, e.reference)}>{e.reference}</button>
              <span>{reasons[e.reason] ?? e.reason}</span>
            </div>
          ))}
        </div>
      )}
    </>
  );
}
