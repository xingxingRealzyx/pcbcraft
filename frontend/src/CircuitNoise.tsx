import { useState } from 'react';
import { t } from './i18n';
import { Trace, number, unitScale } from './CircuitProbes';
import './CircuitNoise.css';

export type NoiseResult = {
  kind: 'noise';
  version: string;
  axis: number[];
  gain: number[];
  output_v_per_sqrt_hz: number[];
  input_per_sqrt_hz: (number | null)[];
  output_rms_v: number;
  input_rms: number | null;
  warnings: string[];
  contributions: {
    reference: string;
    element: string;
    mechanism: string;
    output_rms_v: number;
  }[];
};

const mechanisms = new Map<string, [string, string]>([
  ['thermal', ['热噪声', 'Thermal']],
  ['shot', ['散粒噪声', 'Shot']],
  ['collector_shot', ['集电极散粒噪声', 'Collector shot']],
  ['base_shot', ['基极散粒噪声', 'Base shot']],
  ['channel_thermal', ['沟道热噪声', 'Channel thermal']],
  ['flicker', ['闪烁噪声', 'Flicker']],
  ['voltage_white', ['输入电压白噪声', 'White voltage']],
  ['voltage_flicker', ['输入电压闪烁噪声', 'Voltage flicker']],
  ['plus_current', ['同相端电流噪声', 'Non-inverting current']],
  ['minus_current', ['反相端电流噪声', 'Inverting current']],
]);
const warnings = new Map<string, [string, string]>([
  [
    'opamp_noise_unspecified',
    [
      '存在未指定噪声参数的运放，结果可能偏低。',
      'Missing op-amp noise parameters may underestimate noise.',
    ],
  ],
  [
    'opamp_saturated',
    ['运放已限幅，请检查偏置与供电。', 'An op-amp is saturated. Check bias and supply.'],
  ],
  [
    'zero_gain',
    [
      '部分频点增益接近零，无法折算输入等效噪声。',
      'Gain is near zero at some frequencies. Input noise is undefined there.',
    ],
  ],
  [
    'mos_triode_approximation',
    ['MOS 线性区的噪声采用近似模型。', 'MOS triode-region noise is approximate.'],
  ],
  [
    'single_point',
    [
      '单频点没有积分带宽，仅显示频谱密度。',
      'One frequency has no integration bandwidth. Only noise density is shown.',
    ],
  ],
]);

const nonnegative = (value: number) => Number.isFinite(value) && value >= 0;
export function validNoise(result: NoiseResult) {
  const axis = result.axis;
  return (
    Array.isArray(axis) &&
    axis.length > 0 &&
    axis.every((f, i) => Number.isFinite(f) && f > (i ? axis[i - 1] : 0)) &&
    [result.gain, result.output_v_per_sqrt_hz].every(
      (a) => Array.isArray(a) && a.length === axis.length && a.every(nonnegative),
    ) &&
    Array.isArray(result.input_per_sqrt_hz) &&
    result.input_per_sqrt_hz.length === axis.length &&
    result.input_per_sqrt_hz.every((v) => v === null || nonnegative(v)) &&
    nonnegative(result.output_rms_v) &&
    (result.input_rms === null || nonnegative(result.input_rms)) &&
    Array.isArray(result.warnings) &&
    result.warnings.every((w) => typeof w === 'string') &&
    Array.isArray(result.contributions) &&
    result.contributions.every(
      (row) =>
        row &&
        typeof row.reference === 'string' &&
        typeof row.element === 'string' &&
        typeof row.mechanism === 'string' &&
        nonnegative(row.output_rms_v),
    )
  );
}

function volts(value: number | null) {
  if (value === null) return '—';
  const exp = unitScale(value);
  return (
    number(value / 10 ** (exp * 3), 5) + ' ' + ['p', 'n', 'µ', 'm', '', 'k', 'M'][exp + 4] + 'V'
  );
}

function field(text: string) {
  const safe = text.replace(/[\r\n]/g, ' ').replaceAll('"', '""');
  return '"' + (/^\s*[=+@-]/.test(safe) ? "'" : '') + safe + '"';
}

// Noise contributions add in mean square, not as amplitudes.
function share(rms: number, total: number) {
  return total ? 100 * (rms / total) ** 2 : null;
}

export function noiseCSV(result: NoiseResult, output: string, drive: string, sources: boolean) {
  const rows = sources
    ? [
        'reference,element,mechanism,output_rms_V,mean_square_percent',
        ...result.contributions.map((c) =>
          [
            field(c.reference),
            field(c.element),
            field(c.mechanism),
            c.output_rms_v,
            share(c.output_rms_v, result.output_rms_v),
          ].join(','),
        ),
      ]
    : [
        [
          'sample_index',
          'frequency_Hz',
          'gain_V_per_V',
          field('V(' + output + ')_output_V_per_sqrt_Hz'),
          field('V(' + drive + ')_input_referred_V_per_sqrt_Hz'),
          'output_rms_V',
          'input_referred_rms_V',
          'warnings',
        ].join(','),
        ...result.axis.map((f, i) =>
          [
            i,
            f,
            result.gain[i],
            result.output_v_per_sqrt_hz[i],
            result.input_per_sqrt_hz[i],
            i === 0 && result.axis.length > 1 ? result.output_rms_v : null,
            i === 0 && result.axis.length > 1 ? result.input_rms : null,
            i === 0 ? field(result.warnings.join(' ')) : null,
          ].join(','),
        ),
      ];
  return new Blob([rows.join('\r\n'), '\r\n'], { type: 'text/csv;charset=utf-8' });
}

export function CircuitNoise({
  result,
  output,
  drive,
  locateProbe,
  locatePart,
  saveSources,
  busy,
}: {
  result: NoiseResult;
  output: string;
  drive: string;
  locateProbe: (input: boolean) => void;
  locatePart: (reference: string) => void;
  saveSources: () => void;
  busy: boolean;
}) {
  const [index, choose] = useState(0);
  const [input, select] = useState(false);
  const { axis, gain, contributions, output_rms_v: total } = result;
  const frequency = number(axis[index]) + ' Hz';
  const single = axis.length === 1;
  const limit = 8;
  const summaries = [
    { title: t('输出噪声', 'Output noise'), name: output, rms: total },
    { title: t('输入等效', 'Input-referred'), name: drive, rms: result.input_rms },
  ];
  return (
    <>
      {result.warnings.map((code) => {
        const label = warnings.get(code);
        return (
          <div className="cs-warn" key={code}>
            {label ? t(...label) : code}
          </div>
        );
      })}
      <div className="cs-noise-rms">
        {summaries.map(({ title, name, rms }, i) => (
          <button
            key={i}
            title={'V(' + name + ')'}
            aria-pressed={input === !!i}
            onClick={() => select(!!i)}
          >
            {title} · RMS
            <b>{single ? '—' : volts(rms)}</b>
          </button>
        ))}
      </div>
      <Trace
        kind="ac"
        axis={axis}
        samples={input ? result.input_per_sqrt_hz : result.output_v_per_sqrt_hz}
        symbol="V"
        name={input ? drive : output}
        index={index}
        choose={choose}
        locate={() => locateProbe(input)}
        density={{ input, gain: gain[index] }}
      />
      <div className="cs-cursor">
        <label htmlFor="cs-slider">{t('频率游标', 'Frequency cursor')}</label>
        <input
          id="cs-slider"
          type="range"
          min={0}
          max={axis.length - 1}
          step={1}
          value={index}
          disabled={single}
          aria-valuetext={frequency}
          onChange={(e) => choose(e.currentTarget.valueAsNumber)}
        />
        <output>{frequency}</output>
      </div>
      {!single && (
        <div className="cs-noise-contributions">
          <div className="cs-heading">
            <h3>
              {t('输出噪声贡献', 'Output contributions')}
              {contributions.length > limit && ' · ' + limit + ' / ' + contributions.length}
            </h3>
            <button disabled={busy || !contributions.length} onClick={saveSources}>
              {t('贡献 CSV', 'Sources CSV')}
            </button>
          </div>
          {total === 0 ? (
            <p className="cs-note">{t('当前模型未产生输出噪声。', 'No modeled output noise.')}</p>
          ) : (
            contributions
              .slice(0, limit)
              .map(({ reference, element, mechanism, output_rms_v: rms }, i) => {
                const label = mechanisms.get(mechanism);
                const percent = share(rms, total)!;
                return (
                  <div className="cs-noise-source" key={i}>
                    <button
                      className="cs-link"
                      title={t('在原理图中定位', 'Locate on schematic') + ' · ' + element}
                      onClick={() => locatePart(reference)}
                    >
                      {reference}
                    </button>
                    <span title={element}>{label ? t(...label) : mechanism}</span>
                    <div className="cs-noise-bar">
                      <div style={{ width: Math.min(100, percent) + '%' }} />
                    </div>
                    <span title={t('输出噪声均方占比', 'Share of output mean square')}>
                      {number(percent, 4)}%
                    </span>
                    <b>{volts(rms)}</b>
                  </div>
                );
              })
          )}
        </div>
      )}
    </>
  );
}
