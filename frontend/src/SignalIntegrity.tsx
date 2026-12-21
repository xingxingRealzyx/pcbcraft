import { t } from './i18n';
import { simulationText } from './simulationText';

type Level = 'PASS' | 'WARNING' | 'ERROR' | 'UNKNOWN';
type Action = 'none' | 'review' | 'optimize' | 'block';
export type Receiver = {
  role: 'clock' | 'data';
  status: Level;
  nominal_status: Level;
  to_pad: string;
  device: string;
  source_ref: string;
  conditions: string;
  reasons?: string[];
  vil_v: number;
  vih_v: number;
  sample_ns?: number;
  setup_ns?: number;
  hold_ns?: number;
  rising_edges?: number;
  falling_edges?: number;
  window_min_v?: number;
  scope?: string;
};

// Stored reports from older engines have numerical results only.
export type SignalEvidence = {
  // A task can impose an additional margin beyond the standalone SI case.
  action?: Action;
  verdict?: {
    level: Level;
    action?: Action;
    receiver?: Receiver | null;
    nominal_passed?: boolean;
    require_overshoot?: boolean;
    reasons: string[];
    qualified: boolean;
    overshoot_exceeded?: boolean;
    skew_exceeded?: boolean;
  };
  reference_analysis?: {
    status: 'stable' | 'sensitive' | 'uncertain';
    reasons: string[];
    alternative?: { overshoot_pct: number; skew_ps: number; passed: boolean } | null;
    regions: {
      signal_net: string;
      layer: string;
      reference_layer: string;
      net: string;
      coverage_pct: number;
    }[];
  };
  driver?: {
    kind: string;
    source_ohm: number;
    step_v: number;
    rise_ns: number;
    qualified: boolean;
    reasons: string[];
  };
};

export function siAction({ action, verdict }: SignalEvidence) {
  switch (action ?? verdict?.action) {
    case 'review':
      return t('仅提示', 'Review only');
    case 'optimize':
      return t('建议优化', 'Optimize');
    case 'block':
      return t('阻断验收', 'Block');
    default:
      return '';
  }
}

export function siLabel(data: SignalEvidence) {
  const { verdict } = data;
  if (!verdict) return '—';
  if (data.action === 'block' && verdict.action && verdict.action !== 'block')
    return t('SI 未达到目标 · 阻断验收', 'SI target missed · Block');
  const label = {
    WARNING: t('SI 警告', 'SI warning'),
    ERROR: t('SI 错误', 'SI error'),
    UNKNOWN: t('SI 无法判定', 'SI unknown'),
    PASS: t('SI 通过', 'SI pass'),
  }[verdict.level];
  return [label, siAction(data)].filter(Boolean).join(' · ');
}

export function receiverLabel(level: Level) {
  return {
    WARNING: t('待复核', 'Review'),
    ERROR: t('未通过', 'Failed'),
    UNKNOWN: t('无法判定', 'Unknown'),
    PASS: t('通过', 'Pass'),
  }[level];
}

function priority({ action, verdict }: SignalEvidence) {
  if (verdict?.level === 'ERROR') return 5;
  if ((action ?? verdict?.action) === 'block' || verdict?.level === 'UNKNOWN') return 4;
  if ((action ?? verdict?.action) === 'optimize') return 3;
  if (verdict?.level === 'WARNING') return verdict.overshoot_exceeded ? 2 : 1;
  return 0;
}

export function siModel({ driver, reference_analysis: ref }: SignalEvidence) {
  const parts = [];
  if (driver) {
    if (driver.kind === 'estimated') parts.push(t('驱动参数为估算', 'Estimated driver'));
    else if (driver.kind === 'thevenin') parts.push(t('戴维南驱动', 'Thévenin driver'));
    if (driver.kind !== 'estimated' && !driver.qualified)
      parts.push(t('驱动待复核', 'Check driver'));
  }
  if (ref?.status === 'stable') parts.push(t('参考面稳定', 'Stable reference'));
  if (ref?.status === 'sensitive') parts.push(t('参考面敏感', 'Reference-sensitive'));
  if (ref?.status === 'uncertain') parts.push(t('参考面不确定', 'Uncertain reference'));
  return parts.join(' · ');
}

export function siNumber(value: number, limit?: number) {
  if (!Number.isFinite(value)) return '—';
  const rounded = Number(value.toPrecision(6));
  return String(limit != null && value > limit !== rounded > limit ? value : rounded);
}

export function receiverMinimum(input?: Receiver | null) {
  const value = input?.window_min_v;
  if (!input || value == null || !Number.isFinite(value)) return '—';
  const rounded = Number(value.toPrecision(6));
  const band = (v: number) => (v <= input.vil_v ? -1 : v >= input.vih_v ? 1 : 0);
  return String(band(value) === band(rounded) ? rounded : value);
}

export function worstSignal<T extends SignalEvidence>(nets?: { paths: T[] }[]) {
  let worst: T | undefined;
  for (const net of nets ?? []) {
    for (const path of net.paths) {
      if (!path.verdict) continue;
      if (!worst || priority(path) > priority(worst)) worst = path;
    }
  }
  return worst;
}

function ReceiverDetails({ input }: { input: Receiver }) {
  const clock = input.role === 'clock';
  return (
    <>
      <p data-si={input.status}>
        {clock ? t('时钟接收', 'Clock input') : t('数据接收', 'Data input')} · {input.to_pad}
        {input.rising_edges != null && (
          <>
            {' · '}
            {t('上升沿', 'Rising')} {input.rising_edges}
            {' · '}
            {t('下降沿', 'Falling')} {input.falling_edges ?? '—'}
          </>
        )}
        {' · '}
        {receiverLabel(input.status)}
        {input.nominal_status !== input.status && (
          <>
            {' '}
            · {t('标称结果', 'Nominal result')} {receiverLabel(input.nominal_status)}
          </>
        )}
      </p>
      <p>
        VIL {siNumber(input.vil_v)} V · VIH {siNumber(input.vih_v)} V
        {!clock && (
          <>
            {' · '}
            {t('采样', 'Sample')} {input.sample_ns} ns
            {' · '}
            {t('建立', 'Setup')} {input.setup_ns} ns
            {' · '}
            {t('保持', 'Hold')} {input.hold_ns} ns
            {' · '}
            {t('窗口最低电压', 'Window minimum')}{' '}
            {input.window_min_v == null ? '—' : receiverMinimum(input) + ' V'}
          </>
        )}
      </p>
      <p>
        {input.device} · {input.source_ref} · {input.conditions}
      </p>
      {input.scope && <p>{simulationText(input.scope)}</p>}
    </>
  );
}

export function SignalDetails({
  data,
  label,
  open,
}: {
  data: SignalEvidence;
  label?: string;
  open?: boolean;
}) {
  const { driver, reference_analysis: ref, verdict } = data;
  if (!verdict) return null;
  const alternative = ref?.alternative;
  const reasons = new Set([
    ...(verdict.reasons ?? []),
    ...(driver?.reasons ?? []),
    ...(ref?.reasons ?? []),
  ]);
  return (
    <details open={open}>
      <summary>
        {label ? (
          <span data-si={data.action === 'block' ? 'ERROR' : verdict.level}>
            {[label, siLabel(data), siModel(data)].filter(Boolean).join(' · ')}
          </span>
        ) : (
          t('驱动与参考面判定依据', 'Driver and reference evidence')
        )}
      </summary>
      {verdict.require_overshoot && (
        <p>
          {t(
            '已启用过冲硬限值，须有可信驱动和路径依据。',
            'A hard overshoot limit requires verified driver and path evidence.',
          )}
        </p>
      )}
      {verdict.receiver && <ReceiverDetails input={verdict.receiver} />}
      {driver && (
        <p>
          {t('源阻抗', 'Source')} {siNumber(driver.source_ohm)} Ω · {t('阶跃', 'Step')}{' '}
          {siNumber(driver.step_v)} V · {t('上升时间', 'Rise')} {siNumber(driver.rise_ns)} ns
        </p>
      )}
      {alternative && (
        <p>
          {t('另一参考面', 'Alternate reference')} · {t('过冲', 'Overshoot')}{' '}
          {siNumber(alternative.overshoot_pct)}% · {t('偏斜', 'Skew')}{' '}
          {siNumber(alternative.skew_ps)} ps ·{' '}
          {alternative.passed ? t('限值内', 'Within limits') : t('超限', 'Over limit')}
        </p>
      )}
      {ref?.regions?.map((region, i) => (
        <p key={i}>
          {region.signal_net} ({region.layer}) → {region.net} ({region.reference_layer}) ·{' '}
          {t('投影覆盖', 'Projected coverage')} {siNumber(region.coverage_pct)}%
        </p>
      ))}
      {!!reasons.size && <p>{[...reasons].map(simulationText).join(' · ')}</p>}
    </details>
  );
}
