import { useEffect, useMemo, useState } from 'react';
import { t } from './i18n';
import { circuitDiagnostic } from './circuitDiagnostic';
import { request } from './bridge';
import { Dialog } from './shared';
import type { Diagnostic, Doc } from './model';
import { save } from './studio/media';
import {
  CircuitProbes,
  probeCSV,
  type Probes,
  type Analysis as WaveAnalysis,
  type Result,
} from './CircuitProbes';
import { CircuitNoise, noiseCSV, validNoise, type NoiseResult } from './CircuitNoise';
import {
  StudyConfig,
  StudyPreview,
  StudyResults,
  studyCSV,
  studyRequest,
  verifyStudy,
  type Candidate,
  type StudyDraft,
  type StudyReport,
} from './CircuitStudy';
import { ModelCoverage } from './ModelCoverage';
import './CircuitSimulation.css';

type Analysis = WaveAnalysis | 'noise';
type Net = {
  name: string;
  pins: { reference: string; object_id: string; xy_nm: [number, number] }[];
};
type Network = { nets: Net[]; diagnostics: Diagnostic[] };
type Spice = {
  entry_point: string;
  source: string;
  basis: string;
  sha256: string;
  file_sha256: string;
  reviewer: string;
  evidence: string;
  license: string;
  ports: { name: string; symbol_pin: string }[];
};
type Report = StudyReport & {
  document_id: string;
  revision: number;
  preview: boolean;
  fingerprint: string;
  partial: boolean;
  basis: 'nominal' | 'spice';
  total: number;
  components: {
    reference: string;
    value: string;
    part_id: string;
    element: string;
    pins: string[];
    spice?: Spice;
  }[];
  boundary: { net: string; reference: string; pin: string; name: string }[];
  deck: string;
  result?: Result | NoiseResult;
};

const defaults = {
  voltage_v: '3.3',
  rise_s: '0.1',
  step_s: '0.01',
  stop_s: '50',
  start_v: '0',
  stop_v: '3.3',
  step_v: '0.1',
  amplitude_v: '1',
  bias_v: '0',
  start_hz: '1',
  stop_hz: '1000',
  points_per_decade: '10',
};
type Field = keyof typeof defaults;
const fields: Record<Analysis, Field[]> = {
  op: ['voltage_v'],
  dc: ['start_v', 'stop_v', 'step_v'],
  ac: ['amplitude_v', 'bias_v', 'start_hz', 'stop_hz', 'points_per_decade'],
  noise: ['bias_v', 'start_hz', 'stop_hz', 'points_per_decade'],
  tran: ['voltage_v', 'rise_s', 'step_s', 'stop_s'],
};
const labels: Record<Field, [string, string]> = {
  voltage_v: ['电压 (V)', 'Voltage (V)'],
  rise_s: ['上升时间 (ms)', 'Rise (ms)'],
  step_s: ['输出间隔 (ms)', 'Interval (ms)'],
  stop_s: ['结束时间 (ms)', 'Stop (ms)'],
  start_v: ['起始 (V)', 'Start (V)'],
  stop_v: ['终止 (V)', 'Stop (V)'],
  step_v: ['步进 (V)', 'Step (V)'],
  amplitude_v: ['幅值 (V)', 'Amplitude (V)'],
  bias_v: ['直流偏置 (V)', 'DC bias (V)'],
  start_hz: ['起始 (Hz)', 'Start (Hz)'],
  stop_hz: ['终止 (Hz)', 'Stop (Hz)'],
  points_per_decade: ['点数 / 十倍频程', 'Points per decade'],
};
const modes: Record<Analysis, [string, string]> = {
  op: ['工作点', 'OP'],
  dc: ['直流扫描', 'DC'],
  ac: ['交流', 'AC'],
  tran: ['瞬态', 'Transient'],
  noise: ['噪声', 'Noise'],
};
type Settings = {
  scope: string;
  drive: string;
  ground: string;
  supply: string;
  supplyVoltage: string;
  mode: Analysis;
  values: typeof defaults;
  voltage: string;
  current: string;
};
// Preserve inputs when locating a probe on the sheet. Never reuse results or boundary approvals.
const drafts = new Map<string, { revision: number; settings: Settings }>();

function explain(error: string) {
  if (/CIRCUITCRAFT_BIN|未找到 CircuitCraft|CircuitCraft.*(not found|No such file)/i.test(error))
    return t(
      '请在主机安装 CircuitCraft，或配置 CIRCUITCRAFT_BIN。',
      'Install CircuitCraft or configure CIRCUITCRAFT_BIN on the host.',
    );
  if (/floating|singular|回路|悬空/i.test(error))
    return t(
      '核对参考地、电源与支路连接，检查每个节点的直流回路。',
      'Check the reference ground, power source and DC return paths.',
    );
  if (/模型|器件|未绑定|未建模/.test(error))
    return t(
      '请在器件来源中核对自有库绑定和已复核的 SPICE 模型，或选择标称 RLC 支路。',
      'Check the library binding and reviewed SPICE model, or select a nominal RLC branch.',
    );
  if (error.includes('噪声分析需要 CircuitCraft')) return '';
  if (/过期|失效|已修改|版本|指纹/.test(error))
    return t(
      '原理图或工况已更改，请重新检查电路。',
      'The schematic or setup has changed. Check the circuit again.',
    );
  return '';
}

function scopeRefs(s: string) {
  return s.split(/[\s,，;；]+/).filter(Boolean);
}
function options(list: string[], selected: string, fallback: string) {
  return list.includes(selected) ? selected : fallback;
}

function choices(network: Network, components: Doc['data']['objects'], cfg: Settings) {
  const references = scopeRefs(cfg.scope);
  const scope = new Set(references);
  const nets = network.nets
    .filter((n) => !scope.size || n.pins.some((pin) => scope.has(pin.reference)))
    .map((n) => n.name);
  const branches = components.filter((o) => !scope.size || scope.has(o.name!));
  const currents = branches
    .filter((o) => !/^0+(?:\.0+)?\s*(?:Ω|ohms?|R)?$/i.test(String(o.value || '').trim()))
    .map((o) => o.name!);
  const ground = options(nets, cfg.ground, nets.find((n) => /^(GND|0|VSS)$/i.test(n)) ?? '');
  const drive = options(
    nets,
    cfg.drive,
    nets.find((n) => /^(\+?3V3|\+?5V|VCC|VDD|VIN|IN)$/i.test(n)) ?? '',
  );
  const measurable = nets.filter((n) => n !== ground);
  const voltage =
    cfg.mode !== 'noise' && cfg.voltage === ''
      ? ''
      : options(
          measurable,
          cfg.voltage,
          measurable.find((n) => n !== drive) ?? measurable[0] ?? '',
        );
  const current =
    cfg.mode === 'noise' || cfg.current === ''
      ? ''
      : options(currents, cfg.current, currents.find((n) => /^R/i.test(n)) ?? currents[0] ?? '');
  return { references, nets, currents, drive, ground, voltage, current };
}

export default function CircuitSimulation({
  doc,
  selection,
  locate,
  close,
}: {
  doc: Doc;
  selection: string[];
  locate: (item: Diagnostic, report: { document_id: string; revision: number }) => void;
  close: () => void;
}) {
  const components = useMemo(
    () => doc.data.objects.filter((o) => o.type === 'component' && o.name),
    [doc.data],
  );
  const selected = components
    .filter((o) => selection.includes(o.id))
    .map((o) => o.name!)
    .join(', ');
  const [network, load] = useState<Network>();
  const [retry, reload] = useState(0);
  const [error, fail] = useState('');
  const [busy, wait] = useState(false);
  const [message, notify] = useState('');
  const [cfg, set] = useState<Settings>(() => {
    const saved = drafts.get(doc.id);
    const previous = saved?.revision === doc.revision ? saved.settings : undefined;
    return {
      drive: '',
      ground: '',
      supply: '',
      supplyVoltage: '3.3',
      mode: 'tran',
      values: defaults,
      voltage: '*',
      current: '*',
      ...previous,
      scope: selected || previous?.scope || '',
    };
  });
  const [report, show] = useState<Report>();
  const [approved, approve] = useState(false);
  const [changed, mark] = useState(false);
  const [studyPage, setStudyPage] = useState(false);
  const [studyDraft, setStudy] = useState<StudyDraft>();
  const noise = cfg.mode === 'noise';
  // Hide the study while in noise mode, and restore its draft on return.
  const study = noise ? undefined : studyDraft;
  const [parts, setParts] = useState<Candidate[]>();
  const [traces, setTraces] = useState(false);
  const { references, nets, currents, drive, ground, voltage, current } = useMemo(
    () => choices(network ?? { nets: [], diagnostics: [] }, components, cfg),
    [network, components, cfg],
  );
  const probes: Probes = { ...(voltage ? { voltage } : {}), ...(current ? { current } : {}) };
  const mode = cfg.mode;
  const supplyNets = nets.filter((n) => n !== drive && n !== ground);
  const source = cfg.supply ? { net: cfg.supply, voltage_v: Number(cfg.supplyVoltage) } : undefined;
  const models = (report?.components ?? []).filter((component) => component.spice);
  const currentPart = report?.components.find((component) => component.reference === current);
  const base = { document_id: doc.id, expected_revision: doc.revision };
  useEffect(() => {
    let live = true;
    request<Network>('sheet.netlist', { document_id: doc.id, expected_revision: doc.revision })
      .then((data) => {
        if (live) load(data);
      })
      .catch((e) => {
        if (live) fail(String(e));
      });
    return () => {
      live = false;
    };
  }, [doc.id, doc.revision, retry]);
  useEffect(() => {
    drafts.delete(doc.id);
    drafts.set(doc.id, { revision: doc.revision, settings: cfg });
    if (drafts.size > 16) drafts.delete(drafts.keys().next().value!);
  }, [doc.id, doc.revision, cfg]);

  function invalidate() {
    if (report) mark(true);
    fail('');
    notify('');
    show(undefined);
    approve(false);
    setTraces(false);
  }
  function edit(change: Partial<Settings>) {
    if (busy) return;
    if ('scope' in change) {
      setStudy(undefined);
      setParts(undefined);
    }
    set({ ...cfg, ...change });
    invalidate();
  }
  const plan = study && studyRequest(study, parts ?? [], probes);
  const studyIssue = typeof plan === 'string' ? plan : '';
  const partial =
    report?.partial ?? (references.length > 0 && references.length < components.length);
  const requiresReview = (partial && !approved) || (!!study && !report?.study);
  const title = t('原理图电路仿真', 'Schematic simulation');
  const preflight = t('检查电路', 'Check circuit');
  const banner = partial
    ? t('局部试算', 'Partial') +
      ' · ' +
      (report?.components.length ?? references.length) +
      ' / ' +
      (report?.total ?? components.length) +
      ' ' +
      t('个器件', 'parts')
    : t('全图', 'Full schematic');
  const checkNeeded =
    study && !report?.study
      ? t('请先检查参数研究设置。', 'Check the study setup first.')
      : t(
          '请先检查电路，核对未选端点的开路假设。',
          'Check the circuit and review open boundaries first.',
        );
  const issue = network?.diagnostics.find((d) => d.severity === 'error')?.message;
  const diagnostic = error || issue || '';
  const summary = circuitDiagnostic(diagnostic);
  const guidance = explain(diagnostic);
  function validate() {
    if (!network) return t('正在读取网络表…', 'Reading netlist…');
    if (issue) return summary;
    if (!components.length)
      return t('请先在原理图中放置器件。', 'Place components on this schematic first.');
    if (cfg.scope.trim() && !references.length)
      return t('请输入有效位号。', 'Enter a valid reference.');
    const missing = references.find((r) => !components.some((o) => o.name === r));
    if (missing) return t('未找到位号 ', 'Unknown reference ') + missing;
    if (new Set(references).size !== references.length)
      return t('请移除重复位号。', 'Remove duplicate references.');
    if (!ground || !drive || ground === drive)
      return t('请选择不同的激励网络和参考地。', 'Choose different drive and ground nets.');
    if (source && !supplyNets.includes(source.net))
      return t(
        '请选择范围内不同于激励和参考地的辅助供电网络。',
        'Choose a supply net in scope distinct from drive and ground.',
      );
    if (source && (!cfg.supplyVoltage.trim() || !Number.isFinite(source.voltage_v)))
      return t('请输入有效的供电值。', 'Enter a valid DC supply voltage.');
    if (noise && !voltage)
      return t('请选择非接地电压探针。', 'Select a voltage probe other than ground.');
    if (!voltage && !current) return t('请至少选择一个探针。', 'Select at least one probe.');
    if (voltage === ground)
      return t('电压探针不能是参考地。', 'Choose a voltage probe other than ground.');
    for (const key of fields[mode]) {
      const v = Number(cfg.values[key]);
      if (!cfg.values[key].trim() || !Number.isFinite(v))
        return t('请输入有效数字', 'Enter a number') + ' · ' + t(...labels[key]);
      if (key === 'rise_s' && (v < 0 || v > +cfg.values.stop_s))
        return t(
          '上升时间须在 0 和结束时间之间。',
          'Use a rise time between zero and the stop time.',
        );
      if (
        ((key.endsWith('_s') && key !== 'rise_s') ||
          key.endsWith('_hz') ||
          key === 'points_per_decade' ||
          key === 'amplitude_v') &&
        v <= 0
      )
        return t('请输入正数', 'Enter a positive value') + ' · ' + t(...labels[key]);
    }
    if (
      (mode === 'ac' || noise) &&
      (!Number.isInteger(+cfg.values.points_per_decade) ||
        +cfg.values.start_hz > +cfg.values.stop_hz)
    )
      return t(
        '请检查扫频范围及每十倍频程的整数点数。',
        'Check the frequency span and integer points per decade.',
      );
    if (
      mode === 'dc' &&
      (+cfg.values.step_v === 0 ||
        (+cfg.values.stop_v - +cfg.values.start_v) * +cfg.values.step_v < 0)
    )
      return t(
        '直流步进须非零且方向与扫描范围一致。',
        'Enter a non-zero step in the sweep direction.',
      );
    return '';
  }
  const problem = validate() || studyIssue;
  async function run(preview: boolean) {
    if (problem || busy || (!preview && requiresReview)) return;
    wait(true);
    fail('');
    notify('');
    mark(false);
    setTraces(false);
    const checked = report;
    show(undefined);
    approve(false);
    try {
      const analysis = {
        kind: mode,
        ...Object.fromEntries(
          fields[mode]
            .filter((key) => key !== 'bias_v' || +cfg.values.bias_v !== 0)
            .map((key) => [key, Number(cfg.values[key]) / (key.endsWith('_s') ? 1000 : 1)]),
        ),
      };
      const setup = {
        ...base,
        references,
        drive,
        ground,
        ...(source && { supply: source }),
        ...(plan && typeof plan !== 'string' && { study: plan }),
        analysis,
        probes,
      };
      async function simulate(fingerprint?: string) {
        const data = await request<Report>('sheet.simulate', {
          ...setup,
          preview: !fingerprint,
          ...(fingerprint && { expected_fingerprint: fingerprint }),
        });
        if (
          data.document_id !== doc.id ||
          data.revision !== doc.revision ||
          data.preview !== !fingerprint ||
          !data.fingerprint ||
          (fingerprint && fingerprint !== data.fingerprint)
        )
          throw Error(
            t(
              '工况或原理图已更改，请重新检查电路。',
              'Setup or schematic changed. Check the circuit again.',
            ),
          );
        if (setup.study && !verifyStudy(setup.study, data, !fingerprint))
          throw Error(
            t(
              '研究结果与工况不符，请重新检查。',
              'Study results do not match the setup. Check again.',
            ),
          );
        const candidates = data.components.filter(
          (c) => ['R', 'L', 'C'].includes(c.element) && !c.spice,
        );
        if (setup.study?.parts.some((p) => !candidates.some((c) => c.reference === p.reference)))
          throw Error(
            t('研究器件已改变，请重新检查。', 'Study parts changed. Check the circuit again.'),
          );
        setParts(candidates);
        return data;
      }
      // Only the backend can tell which library snapshots have SPICE bindings.
      // Keep the full-sheet shortcut for RLC, but pause on a new model or boundary.
      const review = (preview ? undefined : checked) ?? (await simulate());
      if (
        preview ||
        (!checked &&
          (review.partial || review.basis === 'spice' || review.components.some((c) => c.spice)))
      ) {
        show(review);
        return;
      }
      const data = await simulate(review.fingerprint);
      const result = data.result;
      if (
        !result ||
        !result.axis?.length ||
        result.kind !== mode ||
        (result.kind === 'noise'
          ? !validNoise(result)
          : (voltage && result.voltage?.length !== result.axis.length) ||
            (current && result.current?.length !== result.axis.length))
      )
        throw Error(t('探针采样与横轴不匹配。', 'Probe samples do not match the axis.'));
      show(data);
      approve(data.partial);
    } catch (e) {
      fail(String(e));
    } finally {
      wait(false);
    }
  }
  async function exportCSV(extra?: 'study' | 'sources') {
    if (!report?.result) return;
    wait(true);
    try {
      notify(
        await save(
          report.result.kind === 'noise'
            ? noiseCSV(report.result, voltage, drive, extra === 'sources')
            : extra === 'study'
              ? studyCSV(report.study!, report.study_result!, parts!, probes)
              : probeCSV(report.result, probes),
          doc.name.replace(/\.[^.]+$/, '') + '-' + mode + (extra ? '-' + extra : '') + '.csv',
          'csv',
        ),
      );
    } catch (e) {
      notify(String(e));
    } finally {
      wait(false);
    }
  }
  function focus(key: keyof Probes | 'drive', reference = current) {
    if (!report) return;
    const net = key === 'drive' ? drive : voltage;
    const pins = network?.nets.find((n) => n.name === net)?.pins ?? [];
    const ids =
      key === 'current'
        ? components.filter((o) => o.name === reference).map((o) => o.id)
        : pins.map((p) => p.object_id);
    locate(
      {
        code: 'PROBE',
        message:
          key === 'current' ? (noise ? reference : 'I(' + reference + ')') : 'V(' + net + ')',
        object_ids: ids,
        locations_nm: key !== 'current' ? pins.map((p) => p.xy_nm) : undefined,
      },
      report,
    );
  }
  const select = (
    key: 'voltage' | 'current' | 'drive' | 'ground' | 'supply',
    label: string,
    value: string,
    values: string[],
  ) => (
    <label>
      {label}
      <select value={value} onChange={(e) => edit({ [key]: e.target.value })}>
        <option
          value=""
          disabled={key === 'drive' || key === 'ground' || (noise && key === 'voltage')}
        >
          {key === 'drive' || key === 'ground' || (noise && key === 'voltage')
            ? t('请选择', 'Select')
            : t('无', 'None')}
        </option>
        {key === 'supply' && value && !values.includes(value) && (
          <option value={value} disabled>
            {value} · {t('不可用', 'Unavailable')}
          </option>
        )}
        {values.map((n) => (
          <option key={n} value={n}>
            {n}
          </option>
        ))}
      </select>
    </label>
  );
  return (
    <Dialog
      title={title}
      wide
      close={close}
      header={
        <div className="cs-title">
          <h2>{title}</h2>
          <span>{doc.name}　/　CircuitCraft</span>
        </div>
      }
    >
      <div className="cs-shell">
        <div className="cs-body">
          <fieldset className="cs-config" disabled={busy || !network}>
            {!noise && (
              <div className="cs-study-tabs">
                <button aria-pressed={!studyPage} onClick={() => setStudyPage(false)}>
                  {t('工况与探针', 'Setup & probes')}
                </button>
                <button
                  aria-pressed={studyPage}
                  onClick={() => {
                    setStudyPage(true);
                    if (!parts && !problem) void run(true);
                  }}
                >
                  {t('参数研究', 'Parameter study')}
                  {study ? ' · ' + study.parts.length : ''}
                </button>
              </div>
            )}
            {studyPage && !noise ? (
              <StudyConfig
                draft={study}
                parts={parts ?? []}
                probes={probes}
                ac={mode === 'ac'}
                change={(next) => {
                  setStudy(next);
                  invalidate();
                }}
              />
            ) : (
              <>
                <div className="cs-heading">
                  <h3>{t('电路范围', 'Circuit scope')}</h3>
                  <button
                    type="button"
                    className="cs-link"
                    disabled={!selected}
                    onClick={() => edit({ scope: selected })}
                  >
                    {t('从选区填入', 'Use selection')}
                  </button>
                </div>
                <label>
                  {t('位号 · 留空分析全图', 'References · blank for full schematic')}
                  <input
                    value={cfg.scope}
                    placeholder="R1, C1"
                    onChange={(e) => edit({ scope: e.target.value })}
                  />
                </label>
                <div className="cs-grid">
                  {select('drive', t('激励网络', 'Drive net'), drive, nets)}
                  {select('ground', t('参考地', 'Ground'), ground, nets)}
                  {select('supply', t('辅助供电', 'DC supply'), cfg.supply, supplyNets)}
                  <label>
                    {t('供电值 (V)', 'Supply (V)')}
                    <input
                      type="number"
                      step="any"
                      disabled={!source}
                      placeholder="—"
                      value={source ? cfg.supplyVoltage : ''}
                      onChange={(e) => edit({ supplyVoltage: e.target.value })}
                    />
                  </label>
                </div>
                <h3>{t('分析方式', 'Analysis')}</h3>
                <div className="cs-modes">
                  {(Object.keys(modes) as Analysis[]).map((k) => (
                    <button key={k} aria-pressed={mode === k} onClick={() => edit({ mode: k })}>
                      {t(...modes[k])}
                    </button>
                  ))}
                </div>
                <div className="cs-grid">
                  {fields[mode].map((key) => (
                    <label key={key}>
                      {t(...labels[key])}
                      <input
                        type="number"
                        step="any"
                        value={cfg.values[key]}
                        onChange={(e) => edit({ values: { ...cfg.values, [key]: e.target.value } })}
                      />
                    </label>
                  ))}
                </div>
                <h3>{t('探针', 'Probes')}</h3>
                <div className={noise ? undefined : 'cs-grid'}>
                  {select(
                    'voltage',
                    t('节点电压', 'Voltage probe'),
                    voltage,
                    nets.filter((n) => n !== ground),
                  )}
                  {!noise && select('current', t('支路电流', 'Branch current'), current, currents)}
                </div>
                <small>
                  {noise
                    ? t(
                        '输出相对于参考地，输入等效折算到激励网络。',
                        'Output relative to ground. Input referred to drive.',
                      )
                    : currentPart?.spice
                      ? t(
                          '子电路电流以流入首个端口为正。',
                          'Positive into the first subcircuit port.',
                        )
                      : currentPart
                        ? t('支路正向为引脚 1 → 2', 'Positive current from pin 1 to 2')
                        : t(
                            'RLC 电流从引脚 1 到 2，子电路电流流入首个端口。',
                            'RLC current flows from pin 1 to 2. SPICE current enters the first port.',
                          )}
                </small>
              </>
            )}
          </fieldset>
          <section className="cs-review" key={report?.fingerprint ?? 'pending'}>
            <div className="cs-heading">
              <h3>
                {diagnostic
                  ? t('电路检查', 'Circuit check')
                  : noise
                    ? t('噪声频谱', 'Noise spectrum')
                    : t('波形探针', 'Waveform probes')}
              </h3>
              <span className={partial ? 'cs-warn' : ''}>{banner}</span>
            </div>
            {diagnostic ? (
              <div className="cs-card" role="alert">
                <strong>{summary}</strong>
                {guidance && <p>{guidance}</p>}
                {summary !== diagnostic.replace(/^Error: /, '') && (
                  <details key={diagnostic}>
                    <summary>{t('原始诊断', 'Original diagnostic')}</summary>
                    <pre>{diagnostic}</pre>
                  </details>
                )}
                {!network && (
                  <button
                    onClick={() => {
                      fail('');
                      reload(retry + 1);
                    }}
                  >
                    {t('重试', 'Retry')}
                  </button>
                )}
              </div>
            ) : report?.result ? (
              <>
                {report.study_result && (
                  <div className="cs-heading">
                    <div className="cs-study-tabs">
                      <button aria-pressed={!traces} onClick={() => setTraces(false)}>
                        {t('研究结果', 'Study results')}
                      </button>
                      <button aria-pressed={traces} onClick={() => setTraces(true)}>
                        {t('标称波形', 'Nominal traces')}
                      </button>
                    </div>
                    <button disabled={busy} onClick={() => exportCSV('study')}>
                      {t('样本 CSV', 'Samples CSV')}
                    </button>
                  </div>
                )}
                {report.result.kind === 'noise' ? (
                  <CircuitNoise
                    result={report.result}
                    output={voltage}
                    drive={drive}
                    locateProbe={(input) => focus(input ? 'drive' : 'voltage')}
                    locatePart={(ref) => focus('current', ref)}
                    saveSources={() => exportCSV('sources')}
                    busy={busy}
                  />
                ) : report.study_result && report.study && !traces ? (
                  <StudyResults
                    plan={report.study}
                    result={report.study_result}
                    parts={parts!}
                    probes={probes}
                  />
                ) : (
                  <CircuitProbes result={report.result} probes={probes} locate={focus} />
                )}
              </>
            ) : (
              <>
                {report?.study && (
                  <StudyPreview
                    plan={report.study}
                    runs={report.study_runs!}
                    samples={report.study_samples!}
                    probes={probes}
                  />
                )}
                <h4>01　{t('电路范围与模型', 'Circuit scope and models')}</h4>
                <div className="cs-card">
                  <span>{references.join(', ') || t('全图', 'Full schematic')}</span>
                  {models.map((component) => (
                    <ModelSource
                      key={component.reference}
                      component={component}
                      current={current}
                    />
                  ))}
                  {report?.components
                    .filter((c) => !c.spice)
                    .map((c) => (
                      <div className="cs-item" key={c.reference}>
                        <b>{c.reference}</b>
                        <span>{c.part_id}</span>
                        <span>
                          {c.value} · {t('标称值', 'Nominal')}
                        </span>
                      </div>
                    ))}
                  {!report && (
                    <p>
                      {t(
                        '自动匹配自有库已复核的 SPICE 模型和标称 RLC。0 Ω 跳线合并网络。',
                        'Uses reviewed library SPICE models and nominal RLC values. A 0 Ω jumper joins nets.',
                      )}
                    </p>
                  )}
                </div>
                <ModelCoverage
                  key={JSON.stringify([doc.id, doc.revision, references])}
                  doc={doc}
                  references={references}
                  locate={(id, name) => locate(
                    { code: 'MODEL', message: name, object_ids: [id] },
                    { document_id: doc.id, revision: doc.revision },
                  )}
                />
                <h4>02　{t('确认仿真边界', 'Confirm boundaries')}</h4>
                {(source || mode === 'ac' || noise) && (
                  <div className="cs-note">
                    {source && (
                      <div>
                        {t('辅助供电', 'DC supply')} · {source.net} / {ground}　{source.voltage_v} V
                      </div>
                    )}
                    {noise && (
                      <div>
                        {t('激励', 'Drive')} · {drive} / {ground}　{cfg.values.bias_v} V DC
                        {' · '}
                        {cfg.values.start_hz} – {cfg.values.stop_hz} Hz · V({voltage})
                      </div>
                    )}
                    {mode === 'ac' && (
                      <div>
                        {t('激励', 'Drive')} · {drive} / {ground}　{cfg.values.bias_v} V DC +{' '}
                        {cfg.values.amplitude_v} V AC
                      </div>
                    )}
                  </div>
                )}
                {report ? (
                  <Boundary report={report} />
                ) : (
                  <p className="cs-note">
                    {busy
                      ? t('正在计算…', 'Computing…')
                      : problem ||
                        (partial || study
                          ? checkNeeded
                          : t(
                              '全图运行时自动预检。包含 SPICE 模型时会暂停，请先核对来源和端口。',
                              'Full simulations check the circuit first and pause for review when SPICE models are present.',
                            ))}
                  </p>
                )}
                {report?.partial && (
                  <label className="cs-accept">
                    <input
                      type="checkbox"
                      checked={approved}
                      disabled={busy}
                      onChange={(e) => approve(e.target.checked)}
                    />
                    {t(
                      '我已核对未建模的端点，按开路试算',
                      'I reviewed the omitted pins. Treat them as open circuits.',
                    )}
                  </label>
                )}
              </>
            )}
            {report?.result &&
              models.map((component) => (
                <details className="cs-model-detail" key={component.reference}>
                  <summary>
                    SPICE · {component.reference}　{component.spice?.entry_point} /{' '}
                    {component.spice?.source}
                  </summary>
                  <ModelSource component={component} current={current} />
                </details>
              ))}
            {report && (
              <details>
                <summary>
                  {t('电路网表与边界', 'Netlist & scope')} · {report.boundary.length}{' '}
                  {t(
                    '个未建模端点',
                    report.boundary.length === 1 ? 'unmodeled pin' : 'unmodeled pins',
                  )}
                </summary>
                {report.result && <Boundary report={report} />}
                <pre>{report.deck}</pre>
              </details>
            )}
            {report?.result && (
              <div className="cs-note">
                CircuitCraft {report.result.version} ·{' '}
                {models.length ? 'SPICE' : t('标称值', 'Nominal values')} ·{' '}
                {partial ? t('仅当前支路', 'Selected branch') : t('全图', 'Full schematic')}
                {mode === 'tran' ? ' · ' + t('内部自适应步长', 'Adaptive steps') : ''}
              </div>
            )}
          </section>
        </div>
        <footer>
          <span role="status">
            {busy
              ? t('正在处理…', 'Working…')
              : message ||
                (diagnostic
                  ? t('检查未通过', 'Check failed')
                  : report?.study_result
                    ? report.study_runs +
                      ' ' +
                      t('组样本', 'runs') +
                      ' · ' +
                      report.study_samples +
                      ' ' +
                      t('点 / 组', 'samples per run')
                    : report?.result
                      ? t(...modes[mode]) +
                        ' · ' +
                        report.result.axis.length.toLocaleString() +
                        ' ' +
                        t('个采样点', 'samples')
                      : report
                        ? requiresReview
                          ? t('预检完成 · 等待核对', 'Checked · review required')
                          : models.length
                            ? t(
                                '预检完成 · 请核对模型来源和端口',
                                'Checked · review model sources and ports',
                              )
                            : t('预检完成', 'Checked')
                        : problem ||
                          (changed
                            ? t(
                                '工况已更改，先前波形已失效。',
                                'Setup changed. Previous results cleared.',
                              )
                            : partial || study
                              ? t('请先检查电路', 'Check circuit first')
                              : t('就绪', 'Ready')))}
          </span>
          <button disabled={busy || !report?.result} onClick={() => exportCSV()}>
            {report?.study_result ? t('标称 CSV', 'Nominal CSV') : t('导出 CSV', 'Save CSV')}
          </button>
          <button disabled={busy || !!problem} onClick={() => run(true)}>
            {preflight}
          </button>
          <button
            className="primary"
            title={requiresReview ? checkNeeded : problem}
            disabled={busy || !!problem || requiresReview}
            onClick={() => run(false)}
          >
            {t('运行仿真', 'Simulate')}
          </button>
        </footer>
      </div>
    </Dialog>
  );
}

function ModelSource({
  component,
  current,
}: {
  component: Report['components'][number];
  current: string;
}) {
  const { spice, reference, part_id, pins } = component;
  if (!spice) return null;
  const first = spice.ports[0];
  return (
    <div className="cs-model">
      <b>
        {reference}　{part_id}　SPICE · {spice.entry_point}
      </b>
      <div>
        {t('来源', 'Source')}　{spice.source}
      </div>
      <div>
        {t('依据', 'Basis')}　{spice.basis}
      </div>
      <details>
        <summary>
          SHA-256　{spice.sha256.slice(0, 18)}…　{t('查看完整摘要', 'View full digest')}
        </summary>
        <div>
          {t('模型描述', 'Model description')}　<code>{spice.sha256}</code>
        </div>
        <div>
          {t('网表文件', 'Netlist file')}　<code>{spice.file_sha256}</code>
        </div>
        <div>
          {t('复核人', 'Reviewed by')}　{spice.reviewer}
        </div>
        <div>
          {t('复核依据', 'Review evidence')}　{spice.evidence}
        </div>
        <div>
          {t('许可', 'License')}　{spice.license}
        </div>
      </details>
      <div className="cs-ports">
        {t('端口映射', 'Port mapping')}
        {spice.ports.map((port, i) => (
          <span key={port.name}>
            {port.name} → {port.symbol_pin} · {pins[i]}
          </span>
        ))}
      </div>
      {current === reference && first && (
        <div className="cs-current">
          I({reference})　{t('正方向流入端口', 'Positive into port')} {first.name} ·{' '}
          {t('引脚', 'pin')} {first.symbol_pin}
        </div>
      )}
    </div>
  );
}

function Boundary({ report }: { report: Report }) {
  if (!report.boundary.length) return <p>{t('无未建模端点。', 'No unmodeled pins.')}</p>;
  return (
    <div className="cs-card">
      {report.boundary.map((p) => (
        <div key={p.reference + '.' + p.pin} className="cs-item">
          <b>
            {p.reference}.{p.pin}
            {p.name && p.name !== p.pin ? ' · ' + p.name : ''}
          </b>
          <span>{p.net}</span>
          <span>{t('按开路处理', 'Open circuit')}</span>
        </div>
      ))}
    </div>
  );
}
