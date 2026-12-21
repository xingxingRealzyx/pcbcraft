import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { t } from './i18n';

export type Analysis = 'op' | 'dc' | 'ac' | 'tran';
export type Probes = { voltage?: string; current?: string };
type Sample = number | [number, number];
export type Result = {
  kind: Analysis;
  axis: number[];
  voltage?: Sample[];
  current?: Sample[];
  version: string;
};

export function probeCSV(result: Result, probes: Probes) {
  const headers = [
    'sample_index',
    { tran: 'time_s', ac: 'frequency_Hz', dc: 'source_V', op: 'op' }[result.kind],
  ];
  for (const key of ['voltage', 'current'] as const) {
    if (!result[key]) continue;
    const symbol = key === 'voltage' ? 'V' : 'I';
    const unit = key === 'voltage' ? 'V' : 'A';
    const label = symbol + '(' + probes[key]!.replaceAll('"', '""').replace(/[\r\n]/g, ' ') + ')';
    for (const part of result.kind === 'ac' ? ['_real', '_imag'] : [''])
      headers.push('"' + label + part + '_' + unit + '"');
  }
  const rows = result.axis.map((x, i) => {
    const row = [i, x];
    for (const samples of [result.voltage, result.current]) {
      if (samples) row.push(...[samples[i]].flat());
    }
    return row.join(',');
  });
  return new Blob([headers.join(',') + '\r\n', rows.join('\r\n'), '\r\n'], {
    type: 'text/csv;charset=utf-8',
  });
}

export function number(x: number, digits = 6) {
  return Number(x.toPrecision(digits)).toString();
}
export function unitScale(peak: number) {
  return peak === 0 ? 0 : Math.max(-4, Math.min(2, Math.floor(Math.log10(peak) / 3)));
}

function axisValue(kind: Analysis, x: number) {
  if (kind === 'tran') return number(x * 1000) + ' ms';
  if (kind === 'dc') return number(x) + ' V';
  return number(x) + ' Hz';
}

export function Trace({
  axis,
  kind,
  samples,
  name,
  symbol,
  density,
  index,
  choose,
  locate,
}: {
  axis: number[];
  kind: Analysis;
  samples: (Sample | null)[];
  density?: { input: boolean; gain: number };
  name: string;
  symbol: 'I' | 'V';
  index: number;
  choose: (i: number) => void;
  locate: () => void;
}) {
  const plot = useRef<SVGSVGElement>(null);
  const [width, resize] = useState(500);
  const [phase, setPhase] = useState(false);
  useLayoutEffect(() => {
    const target = plot.current;
    if (!target) return;
    resize(Math.max(200, Math.floor(target.getBoundingClientRect().width)));
    const observer = new ResizeObserver(([entry]) =>
      resize(Math.max(200, Math.floor(entry.contentRect.width))),
    );
    observer.observe(target);
    return () => observer.disconnect();
  }, [kind]);
  const spectral = !!density;
  const data = useMemo(() => {
    const values = samples.map((v) =>
      v === null
        ? Number.NaN
        : typeof v === 'number'
          ? v
          : phase
            ? (Math.atan2(v[1], v[0]) * 180) / Math.PI
            : Math.hypot(v[0], v[1]),
    );
    const low = values.reduce((a, b) => (Number.isNaN(b) ? a : Math.min(a, b)), 0),
      high = values.reduce((a, b) => (Number.isNaN(b) ? a : Math.max(a, b)), 0);
    const peak = Math.max(-low, high);
    const exp = phase ? 0 : unitScale(peak);
    const scale = 10 ** (exp * 3);
    const unit = phase
      ? '°'
      : ['p', 'n', 'µ', 'm', '', 'k', 'M'][exp + 4] +
        (symbol === 'V' ? 'V' : 'A') +
        (spectral ? '/√Hz' : '');
    const bottom = phase ? -180 : low,
      top = phase ? 180 : high === low ? 1 : high;
    const y = (i: number) => 106 - ((values[i] - bottom) / (top - bottom)) * 92;
    const log = kind === 'ac';
    const horizontal = (v: number) => (log ? Math.log10(v) : v);
    const start = horizontal(axis[0]),
      delta = horizontal(axis[axis.length - 1]) - start;
    const x = (i: number) =>
      56 + (!delta ? 0.5 : (horizontal(axis[i]) - start) / delta) * (width - 80);
    const xticks = Array.from({ length: !delta ? 1 : width < 400 ? 3 : 6 }, (_, i) => {
      const f = !delta ? 0.5 : i / (width < 400 ? 2 : 5);
      const raw = start + f * delta;
      return {
        at: 56 + f * (width - 80),
        value: number(log ? 10 ** raw : kind === 'tran' ? raw * 1000 : raw, 3),
      };
    });
    // Preserve both extrema in each screen column. The slider and CSV use all samples.
    const points = [];
    // An undefined input-equivalent sample breaks the path. Never draw a
    // line across a zero in the transfer function or treat it as zero noise.
    let move = true;
    for (let i = 0; i < axis.length;) {
      if (Number.isNaN(values[i])) {
        move = true;
        i++;
        continue;
      }
      const col = Math.floor(x(i));
      let end = i + 1,
        min = i,
        max = i;
      while (end < axis.length && !Number.isNaN(values[end]) && Math.floor(x(end)) === col) {
        if (values[end] < values[min]) min = end;
        if (values[end] > values[max]) max = end;
        end++;
      }
      for (const j of new Set([i, Math.min(min, max), Math.max(min, max), end - 1])) {
        points.push((move ? 'M' : 'L') + x(j).toFixed(2) + ',' + y(j).toFixed(2));
        if (move && (j + 1 === axis.length || Number.isNaN(values[j + 1]))) points.push('h0');
        move = false;
      }
      i = end;
    }
    return { values, unit, scale, bottom, top, y, x, xticks, points: points.join(' ') };
  }, [axis, samples, phase, symbol, kind, width, spectral]);
  const { values, unit, scale, bottom, top, y, x, xticks, points } = data;
  const sample = samples[index];
  const id = symbol + '(' + name + ')';
  const angle = Array.isArray(sample)
    ? Math.hypot(...sample) === 0
      ? '—'
      : number((Math.atan2(sample[1], sample[0]) * 180) / Math.PI, 5) + '°'
    : '';
  const reading = phase
    ? angle
    : (sample === null ? '—' : number(values[index] / scale)) + ' ' + unit;
  return (
    <section
      className={'cs-trace ' + (symbol === 'V' && !density?.input ? 'cs-voltage' : 'cs-current')}
    >
      <div className="cs-heading">
        <button
          type="button"
          className="cs-probe"
          title={t('在原理图中定位', 'Locate on schematic')}
          onClick={locate}
        >
          {id}
        </button>
        {density && (
          <span className="cs-note">
            {t('增益', 'Gain')}　{number(density.gain, 5)} V/V
          </span>
        )}
        {kind === 'ac' && !density && (
          <button className="cs-phase" aria-pressed={phase} onClick={() => setPhase(!phase)}>
            {phase ? t('相位', 'Phase') : t('幅值', 'Magnitude')}
          </button>
        )}
        <output aria-label={id}>
          {reading}
          {angle && !phase ? ' ∠ ' + angle : ''}
        </output>
      </div>
      {kind !== 'op' && (
        <svg
          ref={plot}
          height="142"
          width="100%"
          role="img"
          aria-label={id + ' · ' + unit}
          onPointerDown={(e) => {
            const mouse = e.clientX - e.currentTarget.getBoundingClientRect().left;
            let a = 0,
              b = axis.length - 1;
            while (a < b) {
              const mid = Math.floor((a + b) / 2);
              if (mouse > (x(mid) + x(mid + 1)) / 2) a = mid + 1;
              else b = mid;
            }
            choose(a);
          }}
        >
          {xticks.map(({ at, value }, i) => (
            <g key={i}>
              <line x1={at} x2={at} y1="14" y2="106" />
              <text x={at} y="126" textAnchor="middle">
                {value}
              </text>
            </g>
          ))}
          {[top, (top + bottom) / 2, bottom].map((v, i) => (
            <g key={i}>
              <line x1="56" x2={width - 24} y1={14 + i * 46} y2={14 + i * 46} />
              <text x="48" y={18 + i * 46} textAnchor="end">
                {number(v / scale, 4)}
              </text>
            </g>
          ))}
          <path
            d={points}
            stroke="currentColor"
            strokeWidth="1.8"
            strokeLinecap="round"
            fill="none"
          />
          <line x1={x(index)} x2={x(index)} y1="14" y2="106" style={{ stroke: 'var(--blue)' }} />
          {sample !== null && <circle cx={x(index)} cy={y(index)} r="4" fill="currentColor" />}
          <title>{id + '  ' + axisValue(kind, axis[index]) + ' · ' + reading}</title>
        </svg>
      )}
    </section>
  );
}

export function CircuitProbes({
  result,
  probes,
  locate,
}: {
  result: Result;
  probes: Probes;
  locate: (key: keyof Probes) => void;
}) {
  const { axis, kind } = result;
  const [index, choose] = useState(() => {
    if (kind !== 'tran') return 0;
    const target = axis[axis.length - 1] / 5;
    return axis.reduce(
      (best, v, i) => (Math.abs(v - target) < Math.abs(axis[best] - target) ? i : best),
      0,
    );
  });
  const title =
    kind === 'ac'
      ? t('频率游标', 'Frequency cursor')
      : kind === 'dc'
        ? t('源电压游标', 'Source cursor')
        : t('时间游标', 'Time cursor');
  return (
    <>
      {(['voltage', 'current'] as const).map(
        (k) =>
          result[k] &&
          probes[k] && (
            <Trace
              key={k}
              samples={result[k]}
              symbol={k === 'voltage' ? 'V' : 'I'}
              axis={axis}
              kind={kind}
              index={index}
              name={probes[k]}
              choose={choose}
              locate={() => locate(k)}
            />
          ),
      )}
      {kind !== 'op' && (
        <div className="cs-cursor">
          <label htmlFor="cs-slider">{title}</label>
          <input
            id="cs-slider"
            type="range"
            min={0}
            max={axis.length - 1}
            step={1}
            value={index}
            aria-valuetext={axisValue(kind, axis[index])}
            onChange={(e) => choose(e.currentTarget.valueAsNumber)}
          />
          <output>{axisValue(kind, axis[index])}</output>
        </div>
      )}
    </>
  );
}
