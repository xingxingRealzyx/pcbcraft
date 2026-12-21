import { t } from './i18n';
import { useState, type ReactNode } from 'react';
import { MM } from './model';

type Settings = Record<string, unknown>;
type Load = { pad: string; current_a: number };
type Props = { value: Settings; onChange: (value: Settings) => void; pads: string[] };
type Field = [string, string, number, number];

export const boardDefaults = {
  rail_min_width_nm: 0,
  rail_rise_c: 10,
  rail_loads: [] as Load[],
  ground_limit_mv: 10,
  coupling_gap_mm: 0.5,
  coupling_length_mm: 1,
  duration_s: 1800,
  frames: 24,
  branch_load_pf: 0,
  pdn: {
    step_a: 0.1,
    ripple_mv: 30,
    rise_ns: 10,
    window_us: 2,
    max_bypass_mm: 3,
    source_nh: 3,
    source_mohm: 35,
    esr_mohm: 20,
    esl_nh: 0.8,
  },
};

const full = { gridColumn: '1 / -1' };
function Group({
  title,
  children,
  expanded = false,
}: {
  title: string;
  children: ReactNode;
  expanded?: boolean;
}) {
  const [open, setOpen] = useState(expanded);
  return (
    <details
      style={full}
      open={open}
      onToggle={(e) => setOpen(e.currentTarget.open)}
      onInvalidCapture={(e) => {
        e.currentTarget.open = true;
      }}
    >
      <summary
        style={{
          cursor: 'pointer',
          fontWeight: 600,
          padding: '4px 0 7px',
          borderBottom: '1px solid var(--line)',
        }}
      >
        {title}
      </summary>
      <fieldset style={{ marginTop: 10 }}>{children}</fieldset>
    </details>
  );
}

export default function BoardInputs({ value, onChange, pads }: Props) {
  const update = (patch: Settings) => onChange({ ...value, ...patch });
  const pdn: Settings = { ...boardDefaults.pdn, ...(value.pdn as Settings) };
  const config: Settings = { ...boardDefaults, ...value };
  const fields = (items: Field[], sub = false) =>
    items.map(([k, label, min, max]) => {
      const nm = k === 'rail_min_width_nm';
      const x = Number((sub ? pdn : config)[k]);
      return (
        <label key={k}>
          {label}
          <input
            type="number"
            required
            step={k === 'frames' ? 1 : nm ? 1 / MM : 'any'}
            min={min}
            max={max}
            data-sim-focus={k === 'step_a' ? 'model' : undefined}
            value={Number.isFinite(x) ? x / (nm ? MM : 1) : ''}
            onChange={(e) => {
              const v = e.target.valueAsNumber;
              update(sub ? { pdn: { ...pdn, [k]: v } } : { [k]: nm ? Math.round(v * MM) : v });
            }}
          />
        </label>
      );
    });
  const ports = [...new Set(pads)]
    .filter(Boolean)
    .sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
  const loads = (field: 'rail_loads' | 'ground_loads') => {
    const entries = (value[field] ?? []) as Load[];
    const ground = field === 'ground_loads';
    const label = ground ? t('回流端', 'Return') : t('附加负载', 'Extra load');
    function replace(next: Load[]) {
      if (!next.length && ground) {
        const out = { ...value };
        delete out.ground_loads;
        onChange(out);
      } else update({ [field]: next });
    }
    const edit = (i: number, patch: Partial<Load>) =>
      replace(entries.map((a, j) => (j === i ? { ...a, ...patch } : a)));
    return (
      <>
        {entries.map((row, i) => (
          <div className="sim-row" key={i}>
            <label>
              {label}
              {t('焊盘', ' pad')}
              <select required value={row.pad} onChange={(e) => edit(i, { pad: e.target.value })}>
                <option value="">{t('选择焊盘', 'Select a pad')}</option>
                {row.pad && !ports.includes(row.pad) && (
                  <option disabled value={row.pad}>
                    {row.pad} {t('· 未找到', '· Missing')}
                  </option>
                )}
                {ports.map((p) => (
                  <option
                    key={p}
                    value={p}
                    disabled={entries.some((e, j) => j !== i && e.pad === p)}
                  >
                    {p}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {t('电流 A', 'Current A')}
              <input
                type="number"
                required
                min={0}
                max={10000}
                step="any"
                data-sim-focus={field + '-' + i}
                value={Number.isFinite(row.current_a) ? row.current_a : ''}
                onChange={(e) => edit(i, { current_a: e.target.valueAsNumber })}
              />
            </label>
            <button
              type="button"
              aria-label={t('移除', 'Remove ') + label + ' ' + (row.pad || i + 1)}
              onClick={() => replace(entries.filter((_, j) => j !== i))}
            >
              ×
            </button>
          </div>
        ))}
        <button
          type="button"
          style={full}
          disabled={entries.length >= Math.min(ports.length, ground ? 256 : 1024)}
          onClick={() => replace([...entries, { pad: '', current_a: NaN }])}
        >
          ＋ {label}
        </button>
      </>
    );
  };
  return (
    <>
      <Group title={t('电源树与负载预算', 'Power tree and load budget')} expanded>
        {fields([
          ['rail_min_width_nm', t('电源线宽下限 mm', 'Min rail width mm'), 0, 2000],
          ['rail_rise_c', t('允许温升 °C', 'Max rise °C'), 1, 100],
        ])}
        <small style={full}>
          {t(
            '线宽填 0 时按规则和工况计算。为外设或额外电源脚录入电流，未填支路保留为未知。',
            'Zero uses rules and operating conditions. Specify currents for peripherals or additional pins. Unspecified branches remain unknown.',
          )}
        </small>
        {loads('rail_loads')}
      </Group>
      <Group title={t('地回路', 'Ground return')}>
        <label>
          {t('回流网络', 'Return net')}
          <input
            required
            value={String(value.ground_net ?? 'GND')}
            onChange={(e) => update({ ground_net: e.target.value })}
          />
        </label>
        {fields([['ground_limit_mv', t('地压降上限 mV', 'Max ground drop mV'), 0, 1e6]])}
        <label style={full}>
          {t('回流参考焊盘', 'Reference pad')}
          <select
            value={String(value.ground_source ?? '')}
            onChange={(e) => {
              const next = { ...value };
              if (e.target.value) next.ground_source = e.target.value;
              else delete next.ground_source;
              onChange(next);
            }}
          >
            <option value="">{t('电源器件最近地脚', 'Nearest source ground pin')}</option>
            {typeof value.ground_source === 'string' &&
              value.ground_source &&
              !ports.includes(value.ground_source) && (
                <option disabled value={value.ground_source}>
                  {value.ground_source} {t('· 未找到', '· Missing')}
                </option>
              )}
            {ports.map((k) => (
              <option key={k} value={k}>
                {k}
              </option>
            ))}
          </select>
        </label>
        <small style={full}>
          {t(
            '默认按负载最近地脚估算。手动添加后，只求解下列回流端。',
            'By default the nearest ground pads are used. Manual entries replace this list.',
          )}
        </small>
        {loads('ground_loads')}
      </Group>
      <Group title={t('供电阻抗与去耦 · PDN', 'PDN and decoupling')}>
        {fields(
          [
            ['step_a', t('阶跃电流 A', 'Step current A'), 1e-6, 1e4],
            ['ripple_mv', t('纹波上限 mV', 'Ripple limit mV'), 1e-5, 1e6],
            ['rise_ns', t('阶跃时间 ns', 'Step time ns'), 0.1, 1e6],
            ['window_us', t('观察时长 µs', 'Time window µs'), 0.001, 1e5],
            ['source_mohm', t('源电阻 mΩ', 'Source R mΩ'), 0.001, 1e5],
            ['source_nh', t('源电感 nH', 'Source L nH'), 0.001, 1e6],
            ['esr_mohm', t('电容 ESR mΩ', 'Cap ESR mΩ'), 0.001, 1e5],
            ['esl_nh', t('电容 ESL nH', 'Cap ESL nH'), 0.0001, 1e5],
            ['max_bypass_mm', t('去耦距离上限 mm', 'Max bypass distance mm'), 0.01, 1e4],
          ],
          true,
        )}
        <small style={full}>
          {t(
            '默认源阻抗和电容寄生参数供初筛，按实际供电与器件规格调整。',
            'The default impedance and capacitor parasitics are for screening. Check the supply and part specifications.',
          )}
        </small>
      </Group>
      <Group title={t('信号分支与并行段', 'Branches and parallel runs')}>
        {fields([
          ['coupling_gap_mm', t('邻线间距上限 mm', 'Max coupling gap mm'), 0, 100],
          ['coupling_length_mm', t('平行长度下限 mm', 'Min parallel length mm'), 0, 10000],
          ['branch_load_pf', t('支路负载 pF', 'Branch load pF'), 0, 1e4],
        ])}
      </Group>
      <Group title={t('上电温升与电热反馈', 'Startup and electrothermal feedback')}>
        {fields([
          ['duration_s', t('上电时长 s', 'On time s'), 0, 86400],
          ['frames', t('采样帧数', 'Samples'), 2, 96],
        ])}
        <small style={full}>
          {t(
            '时长填 0 只计算稳态。瞬态采样在上电初期更密集。',
            'Zero duration runs the steady-state model only. Transient sampling is denser during startup.',
          )}
        </small>
        <label style={full}>
          {t('铜温修正', 'Copper temperature')}
          <select
            value={
              value.copper_temp_c != null
                ? 'manual'
                : value.electrothermal === false
                  ? 'off'
                  : 'auto'
            }
            onChange={(e) => {
              const next: Settings = { ...value, electrothermal: e.target.value === 'auto' };
              if (e.target.value === 'manual') next.copper_temp_c = 20;
              else delete next.copper_temp_c;
              onChange(next);
            }}
          >
            <option value="auto">
              {t('按最高板温迭代修正', 'Iterate at peak board temperature')}
            </option>
            <option value="manual">{t('指定统一铜温', 'Specify a uniform temperature')}</option>
            <option value="off">{t('关闭反馈，采用 20 °C', 'Disable feedback, use 20 °C')}</option>
          </select>
        </label>
        {value.copper_temp_c != null &&
          fields([['copper_temp_c', t('铜温 °C', 'Copper temp °C'), -100, 500]])}
      </Group>
    </>
  );
}
