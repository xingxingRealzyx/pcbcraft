import { useState } from 'react';
import { t } from './i18n';
import type { Doc } from './model';
import { Icon } from './shared';
import { fields } from './simulationInputs';
import { copperKey, copperNames } from './stackup';
import type { TaskCriteria } from './TaskCriteria';
import './TaskPower.css';

const limits = [
  ['min_neck_mm', () => t('最小铜颈', 'Min. neck'), 'mm'],
  ['max_current_density_a_mm2', () => t('电流密度上限', 'Peak density limit'), 'A/mm²'],
  ['min_vias', () => t('最少过孔', 'Min. vias'), ''],
] as const;
type Limit = (typeof limits)[number][0];
export type PowerPolicy = Partial<Record<Limit, number>> & {
  mode: 'compare' | 'auto';
  nets?: string[];
  layers?: string[];
  allow_plane: boolean;
};

function supplyCases(cases: TaskCriteria['simulations']) {
  const available = new Map<string, string[]>();
  for (const { name, params } of cases) {
    const { mode, net, max_drop_mv } = params;
    if (mode !== 'pi' || typeof net !== 'string' || !net) continue;
    const limit = typeof max_drop_mv === 'number' ? max_drop_mv : fields.max_drop_mv[1];
    const list = available.get(net) ?? [];
    list.push(name + ' / ' + limit + ' mV');
    available.set(net, list);
  }
  return available;
}

export function usePowerSetup(doc: Doc, cases: TaskCriteria['simulations'] = []) {
  const [enabled, setEnabled] = useState(false);
  const [mode, setMode] = useState<PowerPolicy['mode']>('compare');
  const [allowPlane, setAllowPlane] = useState(false);
  const [autoLayers, setAutoLayers] = useState(true);
  const [manualLayers, setManualLayers] = useState<string[]>();
  const [selection, setSelection] = useState<string[]>();
  const [values, setValues] = useState<Partial<Record<Limit, number>>>({});
  const rails = supplyCases(cases);
  // Keep explicit choices when cases are added, removed or renamed.
  const nets = selection?.filter((n) => rails.has(n)) ?? [...rails.keys()];
  const layers = copperNames(doc.data).map((name) => {
    const row = doc.data.layers?.find((l) => typeof l === 'object' && copperKey(l.name) === name);
    return { name, role: typeof row === 'object' ? row.role : undefined };
  });
  const usable = layers.filter((l) => l.role !== 'ground');
  const dedicated = usable.filter((l) => l.role === 'power').map((l) => l.name);
  const selected = manualLayers?.filter((n) => usable.some((l) => l.name === n)) ?? dedicated;
  const canPlane = dedicated.some((n) => autoLayers || selected.includes(n));
  const policy: PowerPolicy = {
    mode,
    allow_plane: canPlane && allowPlane,
    ...(selection ? { nets } : {}),
    ...(autoLayers ? {} : { layers: selected }),
    ...values,
  };
  let error = '';
  if (enabled) {
    if (!rails.size) error = t('请先添加直流电源工况', 'Add a DC power case first');
    else if (!nets.length) error = t('请至少选择一个电源网络。', 'Select at least one supply net.');
    else if (!usable.length || (!autoLayers && !selected.length))
      error = t('请至少选择一个非地铜层。', 'Select at least one non-ground layer.');
    else if (
      values.min_neck_mm !== undefined &&
      !(values.min_neck_mm > 0 && values.min_neck_mm <= 100)
    )
      error = t(
        '最小铜颈须大于 0 且不超过 100 mm。',
        'Minimum neck must be above 0 and at most 100 mm.',
      );
    else if (
      values.max_current_density_a_mm2 !== undefined &&
      !(Number.isFinite(values.max_current_density_a_mm2) && values.max_current_density_a_mm2 > 0)
    )
      error = t('电流密度上限须大于 0。', 'Peak density limit must be positive.');
    else if (
      values.min_vias !== undefined &&
      !(Number.isInteger(values.min_vias) && values.min_vias >= 0 && values.min_vias <= 0xffffffff)
    )
      error = t('最少过孔须为非负整数。', 'Minimum vias must be a non-negative integer.');
  }
  return {
    enabled,
    setEnabled,
    mode,
    setMode,
    rails,
    nets,
    setSelection,
    layers,
    selected,
    setManualLayers,
    autoLayers,
    setAutoLayers,
    canPlane,
    allowPlane,
    setAllowPlane,
    values,
    setValues,
    error,
    policy: enabled && !error ? policy : undefined,
  };
}

function toggle(list: string[], value: string) {
  return list.includes(value) ? list.filter((s) => s !== value) : [...list, value];
}

function layerRole(role?: string) {
  if (role === 'ground') return t('地 · 保护', 'Ground · Fixed');
  if (role === 'power') return t('电源', 'Power');
  if (role === 'mixed') return t('混合', 'Mixed');
  return t('信号', 'Signal');
}

export function PowerInputs({
  settings: s,
  editCases,
}: {
  settings: ReturnType<typeof usePowerSetup>;
  editCases: () => void;
}) {
  const modes = [
    [
      'compare',
      t('比较供电方案', 'Compare supplies'),
      t(
        '仅试算供电方案，原板达标仍会比较。',
        'Try supply options even if the original meets targets.',
      ),
    ],
    [
      'auto',
      t('综合探索', 'Joint search'),
      t(
        '与布局布线一起探索，沿用任务验收策略。',
        'Explore with routing and apply the task policy.',
      ),
    ],
  ] as const;
  return (
    <section className="dt-pdn dt-pours">
      <div className="dt-criteria-head">
        <h2>{t('电源规划', 'Power planning')}</h2>
        <label className="dt-discover">
          <input
            type="checkbox"
            checked={s.enabled}
            onChange={(e) => s.setEnabled(e.target.checked)}
          />
          {t('自动规划电源铜区', 'Plan supply zones')}
        </label>
      </div>
      <p className="dt-case-help">
        {t(
          '按相同的直流负载比较供电走线和铜区。所有试算都在副本中进行。',
          'Compare traces and zones under the same DC loads. All trials run on copies.',
        )}
      </p>
      {!s.enabled || !s.rails.size ? (
        <div className="dt-case-empty">
          <Icon name={s.enabled ? 'ui/triangle-alert' : 'ui/zap'} size={32} />
          <strong role={s.enabled ? 'alert' : undefined}>
            {s.enabled ? s.error : t('尚未启用电源规划', 'Power planning is off')}
          </strong>
          <small>
            {t(
              '指定电源网络、供电焊盘、负载和压降限值后，再选择参与规划的网络。',
              'Set a supply net, source, loads and drop limit before selecting rails for planning.',
            )}
          </small>
          <button onClick={editCases}>
            <Icon name="ui/arrow-right" />
            {t('设置仿真工况', 'Set up cases')}
          </button>
        </div>
      ) : (
        <>
          <fieldset className="dt-options">
            <legend>{t('搜索模式', 'Search mode')}</legend>
            {modes.map(([id, label, hint]) => (
              <label key={id}>
                <input
                  type="radio"
                  name="power-mode"
                  aria-label={label}
                  checked={s.mode === id}
                  onChange={() => s.setMode(id)}
                />
                <b>{label}</b>
                <small>{hint}</small>
              </label>
            ))}
          </fieldset>
          <div className="dt-criteria-head">
            <b>{t('参与规划的网络', 'Supply nets')}</b>
            <button onClick={editCases}>
              {t('编辑直流工况', 'Edit DC cases')}
              <Icon name="ui/chevron-right" />
            </button>
          </div>
          <div className="dt-pdn-nets">
            {[...s.rails].map(([net, cases]) => (
              <label key={net} className="dt-discover">
                <input
                  type="checkbox"
                  aria-label={net}
                  checked={s.nets.includes(net)}
                  onChange={() => s.setSelection(toggle(s.nets, net))}
                />
                <b>{net}</b>
                <small>{cases.join(' · ')}</small>
              </label>
            ))}
          </div>
          <div className="dt-criteria-head">
            <b>{t('可用铜层', 'Allowed layers')}</b>
            <label className="dt-discover">
              <input
                type="checkbox"
                checked={s.autoLayers}
                onChange={(e) => s.setAutoLayers(e.target.checked)}
              />
              {t('自动选择铜层', 'Auto-select layers')}
            </label>
          </div>
          <div className="dt-pdn-layers">
            {s.layers.map(({ name, role }) => (
              <label key={name} className="dt-discover">
                <input
                  type="checkbox"
                  aria-label={name}
                  disabled={role === 'ground' || s.autoLayers}
                  checked={!s.autoLayers && s.selected.includes(name)}
                  onChange={() => s.setManualLayers(toggle(s.selected, name))}
                />
                <b>{name}</b>
                <small>{layerRole(role)}</small>
              </label>
            ))}
          </div>
          <label className="dt-discover">
            <input
              type="checkbox"
              disabled={!s.canPlane}
              checked={s.canPlane && s.allowPlane}
              onChange={(e) => s.setAllowPlane(e.target.checked)}
            />
            {t(
              '允许整层供电，仅限叠层中标记为电源的层',
              'Allow full planes on layers designated for power',
            )}
          </label>
          <div className="dt-budget">
            {limits.map(([key, title, unit]) => (
              <label key={key}>
                {title()}
                <span>
                  <input
                    type="number"
                    aria-label={title()}
                    placeholder={t('可选', 'Optional')}
                    min={0}
                    max={key === 'min_neck_mm' ? 100 : undefined}
                    step={key === 'min_vias' ? 1 : 'any'}
                    value={s.values[key] ?? ''}
                    onChange={(e) =>
                      s.setValues({
                        ...s.values,
                        [key]: e.target.value === '' ? undefined : e.target.valueAsNumber,
                      })
                    }
                  />
                  <small>{unit}</small>
                </span>
              </label>
            ))}
          </div>
          {s.error && <p role="alert">{s.error}</p>}
          <div className="dt-note">
            <Icon name="ui/layers" />
            {t(
              '地层和锁定对象受保护。比较时沿用原有覆铜约束和压降限值。',
              'Ground layers and locked objects stay protected. Existing pour and drop limits apply.',
            )}
          </div>
        </>
      )}
    </section>
  );
}
