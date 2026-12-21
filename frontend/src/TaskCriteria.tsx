import { useEffect, useId, useMemo, useRef, useState } from 'react';
import './TaskEvidence.css';
import { t } from './i18n';
import type { Doc } from './model';
import { type Config, fields, simulationInputs } from './simulationInputs';
import { copperNames } from './stackup';

const MAX_SIMULATION_CASES = 64;
const modes = {
  si: () => t('信号完整性', 'Signal integrity'),
  pi: () => t('直流电源', 'DC power'),
  emc: () => t('磁近场', 'Near field'),
  thermal: () => t('稳态温度', 'Temperature'),
};
const titles = {
  si: () => t('信号 SI', 'Signal SI'),
  pi: () => t('电源 PI', 'Power PI'),
  emc: () => t('磁近场', 'Field'),
  thermal: () => t('热', 'Thermal'),
};
type Mode = keyof typeof modes;
type Case = {
  name: string;
  params: { mode: Mode } & Record<string, unknown>;
  targets?: Record<string, number | undefined>;
};
export type TaskCriteria = {
  goal: 'sufficient' | 'optimize';
  aesthetic_target: number;
  auto_si: boolean;
  simulations: Case[];
};
export type Draft = Omit<TaskCriteria, 'simulations'> & { json: string };
export const defaults: Draft = {
  goal: 'sufficient',
  aesthetic_target: 80,
  auto_si: true,
  json: '[]',
};
const gauges = {
  overshoot_pct: () => t('过冲 %', 'Overshoot %'),
  skew_ps: () => t('偏斜 ps', 'Skew ps'),
  drop_mv: () => t('压降 mV', 'Drop mV'),
  field_ut: () => t('磁场 μT', 'Field μT'),
  temp_c: () => t('板温 °C', 'Temperature °C'),
};
type Metric = keyof typeof gauges;
const units: Record<Metric, string> = {
  overshoot_pct: '%',
  skew_ps: 'ps',
  drop_mv: 'mV',
  field_ut: 'μT',
  temp_c: '°C',
};
function metrics(p: Case['params']): Metric[] {
  switch (p.mode) {
    case 'si':
      return p.negative_net ? ['overshoot_pct', 'skew_ps'] : ['overshoot_pct'];
    case 'pi':
      return ['drop_mv'];
    case 'emc':
      return ['field_ut'];
    case 'thermal':
      return ['temp_c'];
  }
}

function record(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

export function readCriteria({ json, ...settings }: Draft) {
  let cases: Case[] | undefined;
  let error = '';
  try {
    const rows = JSON.parse(json);
    if (
      !Array.isArray(rows) ||
      !rows.every(
        (row) =>
          record(row) &&
          typeof row.name === 'string' &&
          record(row.params) &&
          typeof row.params.mode === 'string' &&
          Object.hasOwn(modes, row.params.mode) &&
          (row.targets === undefined || record(row.targets)),
      )
    ) {
      throw Error(
        t(
          '请填写工况数组，每项包含 name、params.mode 和可选的 targets。',
          'Enter an array of cases with name, params.mode and optional targets.',
        ),
      );
    }
    cases = rows;
    if (cases.length > MAX_SIMULATION_CASES)
      throw Error(
        t(
          `最多支持 ${MAX_SIMULATION_CASES} 个工况。`,
          `Use at most ${MAX_SIMULATION_CASES} cases.`,
        ),
      );
    const names = new Set<string>();
    for (const { name, params, targets } of rows as Case[]) {
      if (!name.trim() || names.has(name.trim()))
        throw Error(t('工况名称不能为空或重复。', 'Use a distinct name for each case.'));
      names.add(name.trim());
      if (params.mode === 'si' && 'require_overshoot' in params) {
        if (typeof params.require_overshoot !== 'boolean')
          throw Error(
            name +
              ' · ' +
              t('require_overshoot 须为布尔值。', 'require_overshoot must be a boolean.'),
          );
        if (params.require_overshoot && !Number.isFinite(params.max_overshoot_pct))
          throw Error(
            name +
              ' · ' +
              t(
                '启用 require_overshoot 前请填写 max_overshoot_pct。',
                'Set max_overshoot_pct before enabling require_overshoot.',
              ),
          );
      }
      for (const [key, target] of Object.entries(targets ?? {})) {
        if (
          typeof target !== 'number' ||
          !metrics(params).includes(key as Metric) ||
          !Number.isFinite(target)
        )
          throw Error(
            name + ' · ' + t('不支持此目标或数值无效', 'Unsupported or invalid target') + ' ' + key,
          );
        const limit = params['max_' + key] ?? fields[`max_${key as Metric}`][1];
        if (typeof limit !== 'number' || target > limit)
          throw Error(name + ' · ' + t('目标不能高于上限', 'Target exceeds limit') + ' ' + key);
      }
    }
  } catch (e) {
    error =
      e instanceof SyntaxError
        ? t('工况 JSON 格式有误。', 'Invalid case JSON.')
        : String((e as Error).message);
  }
  const policy =
    cases && !error
      ? {
          ...settings,
          auto_si: !cases.length && settings.goal === 'sufficient' && settings.auto_si,
          simulations: cases,
        }
      : undefined;
  return { cases, policy, error };
}

function template(mode: Mode, cfg: Config, multilayer: boolean): Case['params'] {
  const keys: (keyof Config)[] = [];
  if (mode === 'si' || mode === 'emc') {
    keys.push('signal_net', 'from_pad', 'to_pad');
    if (cfg.negative_net) keys.push('negative_net', 'negative_from_pad', 'negative_to_pad');
    if (!multilayer) keys.push('dielectric_mm');
  }
  if (mode === 'si') {
    keys.push('rise_ns', 'step_v', 'source_ohm', 'load_ohm', 'load_pf', 'max_overshoot_pct');
    if (!multilayer) keys.push('er', 'copper_um');
    if (cfg.negative_net) keys.push('max_skew_ps');
  }
  if (mode === 'emc') keys.push('probe_mm', 'probe_samples', 'signal_current_ma', 'max_field_ut');
  if (mode === 'pi')
    keys.push('net', 'source', 'loads', 'copper_um', 'via_plating_um', 'max_drop_mv');
  if (mode === 'thermal') keys.push('heat_sources', 'ambient_c', 'convection_w_m2k', 'max_temp_c');
  return { mode, ...Object.fromEntries(keys.map((k) => [k, cfg[k]])) };
}

type Inputs = ReturnType<typeof simulationInputs>;
function EditCase({
  row,
  inputs,
  update,
  remove,
}: {
  row: Case;
  inputs: Inputs;
  update: (row: Case) => void;
  remove: () => void;
}) {
  const { params: p, targets } = row;
  const { pads, refs, nets } = inputs;
  const patch = (changes: Record<string, unknown>) =>
    update({ ...row, params: { ...p, ...changes } });
  function choice(
    label: string,
    key: string,
    options: string[],
    select = (v: string) => patch({ [key]: v }),
    value = p[key],
    caption = label,
  ) {
    const current = typeof value === 'string' ? value : '';
    return (
      <label>
        {caption}
        <span className="dt-case-select">
          <select aria-label={label} value={current} onChange={(e) => select(e.target.value)}>
            {!options.includes(current) && <option value={current}>{current || '—'}</option>}
            {options.map((v, i) => (
              <option key={i} value={v}>
                {v || t('单端', 'Single-ended')}
              </option>
            ))}
          </select>
        </span>
      </label>
    );
  }
  function number(
    label: string,
    value: unknown,
    change: (v?: number) => void,
    placeholder = '',
    caption = label,
    unit?: string,
  ) {
    return (
      <label>
        {caption}
        <span className="dt-case-value">
          <input
            aria-label={label}
            type="number"
            step="any"
            placeholder={placeholder}
            value={typeof value === 'number' ? value : ''}
            onChange={(e) => change(e.target.value === '' ? undefined : e.target.valueAsNumber)}
          />
          {unit && <small aria-hidden="true">{unit}</small>}
        </span>
      </label>
    );
  }
  function endpoints(negative: boolean) {
    const key = negative ? 'negative_net' : 'signal_net';
    const prefix = negative ? 'negative_' : '';
    const pins = pads.get(String(p[key])) ?? [];
    const changeNet = (net: string) => {
      const [from, to] = pads.get(net) ?? [];
      const params = {
        ...p,
        [key]: net || undefined,
        [prefix + 'from_pad']: from,
        [prefix + 'to_pad']: to,
      };
      if (negative && !net) {
        delete params.max_skew_ps;
        update({ ...row, params, targets: { ...targets, skew_ps: undefined } });
      } else update({ ...row, params });
    };
    return (
      <div className="dt-case-fields">
        {choice(
          negative ? t('负线网络', 'Negative net') : t('信号网络', 'Signal net'),
          key,
          negative
            ? ['', ...nets.filter((n) => n !== p.signal_net)]
            : nets.filter((n) => n !== p.negative_net),
          changeNet,
          p[key],
          negative
            ? t('负端网络', 'Negative net')
            : p.negative_net
              ? t('正端网络', 'Signal net')
              : t('信号网络', 'Signal net'),
        )}
        {(!negative || !!p.negative_net) && (
          <>
            {choice(
              negative ? t('负线发送端', 'Negative driver') : t('发送端', 'Driver'),
              prefix + 'from_pad',
              pins,
              undefined,
              p[prefix + 'from_pad'],
              negative ? t('负端起点', 'Negative source') : t('起点焊盘', 'Source pad'),
            )}
            {choice(
              negative ? t('负线接收端', 'Negative receiver') : t('接收端', 'Receiver'),
              prefix + 'to_pad',
              pins,
              undefined,
              p[prefix + 'to_pad'],
              negative ? t('负端终点', 'Negative destination') : t('终点焊盘', 'Destination pad'),
            )}
          </>
        )}
      </div>
    );
  }
  const pi = p.mode === 'pi';
  const sources = pi ? p.loads : p.heat_sources;
  return (
    <fieldset className="dt-case" aria-label={modes[p.mode]()}>
      <div className="dt-case-name">
        <label>
          {t('工况名称', 'Case name')}
          <input value={row.name} onChange={(e) => update({ ...row, name: e.target.value })} />
        </label>
        <button onClick={remove}>{t('移除工况', 'Remove case')}</button>
      </div>
      {(p.mode === 'si' || p.mode === 'emc') && (
        <>
          {endpoints(false)}
          {endpoints(true)}
        </>
      )}
      {pi && (
        <div className="dt-case-fields">
          {choice(t('电源网络', 'Supply net'), 'net', nets, (net) => {
            const [source, ...loads] = pads.get(net) ?? [];
            patch({ net, source, loads: [{ pad: loads[0], current_a: 0.1 }] });
          })}
          {choice(t('电源端', 'Source'), 'source', pads.get(String(p.net)) ?? [])}
        </div>
      )}
      {(pi || p.mode === 'thermal') &&
        Array.isArray(sources) &&
        sources.map((source, i) => {
          if (!record(source)) return null;
          const edit = (changes: Record<string, unknown>) =>
            patch({
              [pi ? 'loads' : 'heat_sources']: sources.map((v, j) =>
                j === i ? { ...source, ...changes } : v,
              ),
            });
          return (
            <div className="dt-case-fields" key={i}>
              {pi
                ? choice(
                    t('负载端', 'Load'),
                    'pad',
                    pads.get(String(p.net)) ?? [],
                    (pad) => edit({ pad }),
                    source.pad,
                  )
                : choice(
                    t('发热器件', 'Heat source'),
                    'reference',
                    refs,
                    (reference) => edit({ reference }),
                    source.reference,
                  )}
              {pi
                ? number(t('负载电流 A', 'Load current A'), source.current_a, (current_a) =>
                    edit({ current_a }),
                  )
                : number(t('功耗 W', 'Dissipation W'), source.watts, (watts) => edit({ watts }))}
            </div>
          );
        })}
      <div className="dt-case-goals">
        {metrics(p).flatMap((key) => {
          const hard = `max_${key}` as const;
          const limit = p[hard] ?? fields[hard][1];
          const limitLabel =
            key === 'overshoot_pct' && !p.require_overshoot
              ? t('上限', 'Limit')
              : t('硬限值', 'Hard limit');
          return [false, true].map((isHard) => (
            <div key={isHard ? hard : key}>
              {number(
                gauges[key]() + ' · ' + (isHard ? limitLabel : t('目标', 'Target')),
                isHard ? p[hard] : targets?.[key],
                (v) =>
                  isHard
                    ? patch({ [hard]: v })
                    : update({ ...row, targets: { ...targets, [key]: v } }),
                String(isHard ? fields[hard][1] : limit),
                gauges[key]().split(' ')[0] +
                  t('', ' ') +
                  (isHard ? limitLabel : t('目标', 'Target')),
                units[key],
              )}
            </div>
          ));
        })}
      </div>
    </fieldset>
  );
}

export function CriteriaInputs({
  doc,
  draft,
  setDraft,
  parsed,
}: {
  doc: Doc;
  draft: Draft;
  setDraft: (v: Draft) => void;
  parsed: ReturnType<typeof readCriteria>;
}) {
  const inputs = useMemo(() => simulationInputs(doc), [doc.data]);
  const { cases, error } = parsed;
  const id = useId();
  const [selection, select] = useState(0);
  const tabs = useRef<HTMLDivElement>(null);
  const count = cases?.length ?? 0;
  const index = Math.min(selection, Math.max(count - 1, 0));
  const current = cases?.[index];
  useEffect(() => {
    const strip = tabs.current;
    const active = strip?.children[index];
    if (!strip || !active) return;
    const bounds = strip.getBoundingClientRect(),
      item = active.getBoundingClientRect();
    if (item.right > bounds.right) strip.scrollLeft += item.right - bounds.right;
    else if (item.left < bounds.left) strip.scrollLeft += item.left - bounds.left;
  }, [index, count]);
  const update = (rows: Case[]) => setDraft({ ...draft, json: JSON.stringify(rows, null, 2) });
  const add = (mode: Mode) => {
    if (!cases) return;
    const params = template(mode, inputs.defaults, copperNames(doc.data).length > 2);
    if (mode === 'thermal' && !inputs.defaults.heat_sources.length && inputs.refs.length)
      params.heat_sources = [{ reference: inputs.refs[0], watts: 0.25 }];
    let i = 1;
    while (cases.some((c) => c.name === mode.toUpperCase() + ' ' + i)) i++;
    select(cases.length);
    update([...cases, { name: mode.toUpperCase() + ' ' + i, params, targets: {} }]);
  };
  return (
    <section className="dt-criteria" aria-labelledby={id + '-title'}>
      <div className="dt-criteria-head">
        <h2 id={id + '-title'}>{t('仿真工况', 'Simulation cases')}</h2>
        <div className="dt-templates">
          {(Object.keys(modes) as Mode[]).map((m) => (
            <button
              key={m}
              aria-label={'＋ ' + modes[m]()}
              title={modes[m]()}
              disabled={!cases || count >= MAX_SIMULATION_CASES}
              onClick={() => add(m)}
            >
              <i aria-hidden="true" />
              {titles[m]()}
            </button>
          ))}
        </div>
      </div>
      <p className="dt-case-help">
        {t(
          '使用相同的端点和负载复核每个方案，目标值不能高于上限。',
          'Every trial uses the same endpoints and loads. Targets must not exceed limits.',
        )}
      </p>
      {cases && current ? (
        <div className="dt-case-editor">
          <div
            className="dt-case-tabs"
            ref={tabs}
            role="tablist"
            aria-label={t('选择工况', 'Select case')}
          >
            {cases.map(({ name, params }, i) => (
              <button
                key={i}
                id={id + '-tab-' + i}
                role="tab"
                aria-controls={id + '-editor'}
                aria-selected={index === i}
                tabIndex={index === i ? 0 : -1}
                title={name}
                onClick={() => select(i)}
                onKeyDown={(e) => {
                  const next = (
                    {
                      ArrowRight: (i + 1) % count,
                      ArrowLeft: (i + count - 1) % count,
                      Home: 0,
                      End: count - 1,
                    } as Record<string, number>
                  )[e.key];
                  if (typeof next !== 'number') return;
                  e.preventDefault();
                  select(next);
                  tabs.current?.querySelectorAll('button')[next]?.focus();
                }}
              >
                <span>{name || t('未命名', 'Untitled')}</span> / {params.mode.toUpperCase()}
              </button>
            ))}
          </div>
          <div id={id + '-editor'} role="tabpanel" aria-labelledby={id + '-tab-' + index}>
            <EditCase
              key={index}
              row={current}
              inputs={inputs}
              update={(v) => update(cases.map((c, j) => (index === j ? v : c)))}
              remove={() => {
                select(Math.max(0, Math.min(index, count - 2)));
                update(cases.filter((_, j) => index !== j));
              }}
            />
          </div>
        </div>
      ) : (
        cases && (
          <div className="dt-case-empty">
            <strong>{t('尚未配置仿真工况', 'No simulation cases configured')}</strong>
            <p>
              {t(
                '选择上方的仿真类型，或在高级参数中粘贴工况数组。',
                'Choose a simulation type above or paste a case array under Advanced parameters.',
              )}
            </p>
            {draft.goal === 'sufficient' && (
              <label>
                <input
                  type="checkbox"
                  checked={draft.auto_si}
                  onChange={(e) => setDraft({ ...draft, auto_si: e.target.checked })}
                />
                {t(
                  '未指定工况时自动预检差分信号',
                  'Precheck differential signals without explicit cases',
                )}
              </label>
            )}
          </div>
        )
      )}
      {error && <p role="alert">{error}</p>}
      <details
        className="dt-case-json"
        onToggle={(e) => {
          if (e.currentTarget.open)
            e.currentTarget.querySelector('textarea')?.scrollIntoView({ block: 'nearest' });
        }}
      >
        <summary>
          <span>{t('高级参数 · JSON', 'Advanced parameters · JSON')}</span>
          <small>
            {count} / {MAX_SIMULATION_CASES}　{t('工况', 'cases')}
          </small>
        </summary>
        <label>
          {t('工况数组', 'Simulation case array')}
          <textarea
            aria-label={t('工况数组', 'Simulation case array')}
            spellCheck={false}
            rows={10}
            value={draft.json}
            onChange={(e) => setDraft({ ...draft, json: e.target.value })}
          />
        </label>
        {current?.params.mode === 'si' && (
          <div className="dt-si-help">
            <strong>{t('接收端检查', 'Receiver checks')}</strong>
            <p>
              {t(
                '使用 driver_model 替代 source_ohm、step_v 和 rise_ns。估算值仅用于筛查。',
                'Use driver_model in place of source_ohm, step_v and rise_ns. Estimates are for screening only.',
              )}
            </p>
            <p>
              {t(
                '单端 receiver_model 指定 role、to_pad、device、source_ref、conditions、vil_v 和 vih_v。',
                'For a single-ended receiver_model, set role, to_pad, device, source_ref, conditions, vil_v and vih_v.',
              )}
            </p>
            <p>
              {t(
                'clock 检查额外边沿。data 还需 sample_ns、setup_ns、hold_ns，采样时刻从发送上升沿 50% 处起算。',
                'clock checks for extra edges. data also requires sample_ns, setup_ns and hold_ns. Measure the sampling time from 50% of the rising input edge.',
              )}
            </p>
            <p>
              {t(
                'require_overshoot 设为 true 时须指定 max_overshoot_pct。缺少可信依据或超限将阻断验收。',
                'When require_overshoot is true, set max_overshoot_pct. Missing evidence or exceeding this limit blocks acceptance.',
              )}
            </p>
          </div>
        )}
      </details>
      <div className="dt-e-note">
        <i className="dt-e-pulse" aria-hidden="true" />
        {current?.params.mode === 'si'
          ? t(
              '核实驱动请用 driver_model。单端接收检查用 receiver_model。要求过冲硬限值时填写 require_overshoot。',
              'Use driver_model for a verified driver, receiver_model for single-ended input checks and require_overshoot for a hard overshoot limit.',
            )
          : count
            ? t(
                '模板使用板内预设或示例值。请核对端点、负载和限值，目标留空时沿用硬限值。',
                'Templates use board presets or examples. Check endpoints, loads and limits. Blank targets use the limits.',
              )
            : draft.goal === 'sufficient' && draft.auto_si
              ? t(
                  '自动差分预检仅供参考，需明确指定工况才能按仿真目标提前停止。',
                  'Automatic checks are advisory. Early stopping requires explicit simulation cases.',
                )
              : t(
                  '未配置仿真工况时，仅比较几何方案。',
                  'Without simulation cases, only geometry is compared.',
                )}
      </div>
    </section>
  );
}
