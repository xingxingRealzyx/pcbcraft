import { useMemo, useState } from 'react';
import { request } from './bridge';
import type { PairMeasurement } from './boardRules';
import { t } from './i18n';
import { type Doc, MM } from './model';
import { simulationText } from './simulationText';
import './EndpointPaths.css';

type Path = {
  net: string;
  planar_nm: number;
  via_nm: number;
  length_nm: number;
  via_count: number;
  branch_count: number;
  branch_nm: number;
  delay_ps: number;
};
type Comparison = {
  positive: Path;
  negative: Path;
  length_delta_nm: number;
  max_skew_nm: number | null;
  within_limit: boolean | null;
  skew_ps: number;
};
const mm = (n: number) => Number((n / MM).toFixed(6)).toString();

export function EndpointPaths({ doc, pair }: { doc: Doc; pair: PairMeasurement }) {
  const pads = useMemo(
    () =>
      pair.nets.map(({ net }) => {
        const names = new Set<string>();
        const duplicates = new Set<string>();
        const options = doc.data.objects
          .filter((o) => o.type === 'pad' && o.net === net)
          .map((o) => {
            const label = o.name || o.number || o.id;
            if (names.has(label)) duplicates.add(label);
            names.add(label);
            return { id: o.id, label };
          });
        for (const p of options) if (duplicates.has(p.label)) p.label += ' · ' + p.id;
        return options.sort((a, b) => a.label.localeCompare(b.label, undefined, { numeric: true }));
      }),
    [doc, pair],
  );
  const [ids, setIds] = useState(() =>
    pads.flatMap((list) => (list.length === 2 ? list.map((p) => p.id) : ['', ''])),
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [result, setResult] = useState<Comparison>();
  const ready = ids.every(Boolean) && ids[0] !== ids[1] && ids[2] !== ids[3];
  async function measure() {
    setBusy(true);
    setError('');
    setResult(undefined);
    try {
      setResult(
        await request<Comparison>('board.pair_path', {
          document_id: doc.id,
          expected_revision: doc.revision,
          signal_net: pair.nets[0].net,
          from_pad: ids[0],
          to_pad: ids[1],
          negative_net: pair.nets[1].net,
          negative_from_pad: ids[2],
          negative_to_pad: ids[3],
        }),
      );
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <details className="endpoint-paths">
      <summary>{t('端点路径复核', 'Check endpoint paths')}</summary>
      <p>
        {t(
          '按当前板图的焊盘和走线计算，保留原始 DRC 诊断。',
          'Uses the current pads and routing. DRC findings are preserved.',
        )}
      </p>
      <div className="endpoint-inputs">
        {ids.map((id, i) => {
          const slot = Math.floor(i / 2);
          const list = pads[slot];
          return (
            <label key={i}>
              {pair.nets[slot].net} / {i % 2 ? t('终点', 'To') : t('起点', 'From')}
              <select
                value={id}
                disabled={busy}
                onChange={(e) => {
                  setResult(undefined);
                  setError('');
                  setIds(ids.map((v, k) => (k === i ? e.target.value : v)));
                }}
              >
                <option value="">{t('选择焊盘', 'Choose pad')}</option>
                {list.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.label}
                  </option>
                ))}
              </select>
            </label>
          );
        })}
      </div>
      <div className="endpoint-run">
        {!ready && (
          <small>
            {t('请为每条网络选择两个不同的焊盘。', 'Select two different pads per net.')}
          </small>
        )}
        <button type="button" className="primary" disabled={!ready || busy} onClick={measure}>
          {busy ? t('测量中…', 'Measuring…') : t('复核路径', 'Check paths')}
        </button>
      </div>
      {error && <p role="alert">{simulationText(error)}</p>}
      {result && (
        <div aria-live="polite">
          <div className="table-scroll">
            <table>
              <thead>
                <tr>
                  <th>{t('网络', 'Net')}</th>
                  <th>{t('走线', 'Trace')} / mm</th>
                  <th>{t('孔深', 'Via depth')} / mm</th>
                  <th>{t('总长', 'Total')} / mm</th>
                  <th>{t('换层', 'Vias')}</th>
                  <th>{t('估算', 'Est.')} / ps</th>
                </tr>
              </thead>
              <tbody>
                {[result.positive, result.negative].map((p) => (
                  <tr key={p.net}>
                    <td>{p.net}</td>
                    <td>{mm(p.planar_nm)}</td>
                    <td>{mm(p.via_nm)}</td>
                    <td>{mm(p.length_nm)}</td>
                    <td>{p.via_count}</td>
                    <td>{p.delay_ps.toFixed(2)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <strong className={result.within_limit === false ? 'exceeds' : ''}>
            {t('端点线长差', 'Endpoint mismatch')} {mm(result.length_delta_nm)} mm ·{' '}
            {result.skew_ps.toFixed(2)} ps
            {result.max_skew_nm != null &&
              (result.within_limit
                ? t(' · 未超限 ', ' · Within limit of ')
                : t(' · 超过限值 ', ' · Exceeds limit of ')) +
                mm(result.max_skew_nm) +
                ' mm'}
          </strong>
          {[result.positive, result.negative].map(
            (p) =>
              p.branch_count > 0 && (
                <p key={p.net}>
                  {p.net} · {t('分支', 'Branches')} {p.branch_count} · {mm(p.branch_nm)} mm
                </p>
              ),
          )}
          <p>
            {t(
              '总长含孔深，不含分支。分支和回流路径仍需单独检查。',
              'Totals include via depth and exclude branches. Review branches and return paths separately.',
            )}
          </p>
        </div>
      )}
    </details>
  );
}
