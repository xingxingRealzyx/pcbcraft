import { useState } from 'react';
import { Icon } from './shared';
import './TaskRoutes.css';
import { type PairMeasurement } from './boardRules';
import { pairValue, regionLabel, type PairNet } from './pairMetrics';
import { t } from './i18n';
import { type Diagnostic, MM } from './model';

export type PairEvaluation = {
  pair_analysis: PairMeasurement[];
  pair_checks_complete: boolean;
  diagnostics: (Diagnostic & { pair?: string })[];
};

export function pairWarnings(e: PairEvaluation) {
  // Count the actual diagnostics. A nonzero measurement can be within a rule's allowance.
  return e.diagnostics.filter((d) => d.severity === 'warning' && d.pair != null);
}

function summarize(e: PairEvaluation) {
  const warnings = pairWarnings(e);
  const nets = e.pair_analysis.flatMap((p) => p.nets ?? []);
  // A missing measurement is not evidence that the check emitted no warnings.
  function count(code: string, measurement: 'uncoupled_nm' | 'unreferenced_nm') {
    const total = warnings.filter((d) => d.code === code).length;
    return total || nets.some((n) => n[measurement] != null) ? total : undefined;
  }
  return {
    warnings,
    uncoupled: count('PAIR_UNCOUPLED', 'uncoupled_nm'),
    returns: count('RETURN_PATH', 'unreferenced_nm'),
    errors: e.diagnostics.filter((d) => d.severity === 'error').length,
    pairs: new Map(e.pair_analysis.map((pair) => [pair.name, pair])),
  };
}

export function TaskPairs({
  baseline,
  candidate,
  board,
  additional,
}: {
  baseline: PairEvaluation;
  candidate?: { id: string; evaluation: PairEvaluation; changes?: { nets: string[] } };
  board: string[];
  additional: string[];
}) {
  const before = summarize(baseline);
  const after = candidate && summarize(candidate.evaluation);
  const pairs = new Set([...before.pairs.keys(), ...(after?.pairs.keys() ?? [])]);
  if (!pairs.size) return null;
  const incomplete =
    !baseline.pair_checks_complete || candidate?.evaluation.pair_checks_complete === false;

  function compare(a?: number, b?: number, unit = 1, color = true) {
    // Never round a residual gap to zero or render an unchecked field as a pass.
    const format = (n?: number) => pairValue(n, unit === 1, n === a ? b : a);
    if (!after) return format(a);
    const tone =
      !color || incomplete || a == null || b == null || a === b ? '' : b < a ? 'dt-down' : 'dt-up';
    return (
      <>
        {format(a)} → <span className={tone}>{format(b)}</span>
      </>
    );
  }

  const checked = [...before.pairs.values(), ...(after?.pairs.values() ?? [])];
  const complex = checked.some((p) => p.complex_topology);
  const nets = checked.flatMap((p) => p.nets ?? []);
  const missing = [
    nets.some((n) => n.uncoupled_nm == null) && t('未耦合', 'Uncoupled'),
    nets.some((n) => n.unreferenced_nm == null) && t('参考铜缺口', 'Reference gaps'),
  ].filter(Boolean);
  return (
    <div className="dt-pair-report">
      <Overview
        key={candidate?.id}
        baseline={before.pairs}
        data={after?.pairs ?? before.pairs}
        candidateId={candidate?.id}
        changed={candidate?.changes?.nets ?? []}
        incomplete={incomplete}
      />
      <details className="dt-pairs">
        <summary>
          <span>{t('差分对明细', 'Differential pair details')}</span>
          {' · '}
          {t('原板', 'Baseline')}
          {candidate && ' → ' + candidate.id}
          {' · '}
          {t('差分与回流警告', 'Pair and return warnings')}{' '}
          {compare(before.warnings.length, after?.warnings.length)}
          {' · '}
          {t('DRC 错误', 'DRC errors')} {compare(before.errors, after?.errors)}
          {!incomplete && !!missing.length && (
            <span>
              {' '}
              · {t('含未测项', 'Some metrics not measured')} ({missing.join(' / ')})
            </span>
          )}
          {incomplete && (
            <strong className="dt-failed"> · {t('检查不完整', 'Incomplete checks')}</strong>
          )}
        </summary>
        <p>
          {t('未耦合警告', 'Uncoupled warnings')} {compare(before.uncoupled, after?.uncoupled)}
          {' · '}
          {t('回流警告', 'Return path warnings')} {compare(before.returns, after?.returns)}
          {' · '}
          {t('长度单位 mm，— 表示没有测量值', 'Lengths in mm. A dash means no measurement.')}
        </p>
        <div className="table-scroll">
          <table aria-label={t('差分与回流几何检查', 'Pair and return path geometry')}>
            <thead>
              <tr>
                <th>{t('差分对', 'Pair')}</th>
                <th>{t('网络', 'Net')}</th>
                <th>{t('铜长', 'Copper length')}</th>
                <th>{t('未耦合', 'Uncoupled')}</th>
                <th>{t('参考铜缺口', 'Reference gap')}</th>
                <th>{t('对内铜长差', 'Pair mismatch')}</th>
                <th>{t('本对警告', 'Warnings')}</th>
              </tr>
            </thead>
            {[...pairs].map((name) => {
              const left = before.pairs.get(name);
              const right = after?.pairs.get(name);
              const nets = new Set(
                [...(left?.nets ?? []), ...(right?.nets ?? [])].map((n) => n.net),
              );
              const rows = Math.max(1, nets.size);
              return (
                <tbody key={name}>
                  {(nets.size ? [...nets] : ['—']).map((net, index) => {
                    const a = left?.nets.find((n) => n.net === net);
                    const b = right?.nets.find((n) => n.net === net);
                    return (
                      <tr key={net}>
                        {index === 0 && (
                          <th scope="rowgroup" rowSpan={rows}>
                            {name}
                            <small>
                              {additional.includes(name)
                                ? board.includes(name)
                                  ? t('板上规则 + 任务附加', 'Board + task')
                                  : t('任务附加', 'Task check')
                                : t('板上规则', 'Board rule')}
                              {(left?.complex_topology || right?.complex_topology) &&
                                t(' · 复杂拓扑', ' · Complex')}
                            </small>
                          </th>
                        )}
                        <th scope="row">{net}</th>
                        <td>{compare(a?.length_nm, b?.length_nm, MM, false)}</td>
                        <td>{compare(a?.uncoupled_nm, b?.uncoupled_nm, MM)}</td>
                        <td>{compare(a?.unreferenced_nm, b?.unreferenced_nm, MM)}</td>
                        {index === 0 && (
                          <>
                            <td rowSpan={rows}>
                              {compare(left?.length_delta_nm, right?.length_delta_nm, MM)}
                            </td>
                            <td rowSpan={rows}>
                              {compare(
                                left && before.warnings.filter((d) => d.pair === name).length,
                                right && after?.warnings.filter((d) => d.pair === name).length,
                              )}
                            </td>
                          </>
                        )}
                      </tr>
                    );
                  })}
                </tbody>
              );
            })}
          </table>
        </div>
        <small>
          {t(
            '几何警告与 DRC 错误分别统计。参考铜缺口按走线中心线投影计算。',
            'Geometric warnings and DRC errors are counted separately. Reference gaps use projected trace centerlines.',
          )}
          {complex &&
            t(
              '复杂拓扑可能含支路或断点，累计铜长差仅供参考，需按端点复核时延。',
              'For branches or gaps, copper mismatch is approximate. Verify delay between the actual endpoints.',
            )}
        </small>
      </details>
    </div>
  );
}

function bridgeDistance(n?: PairNet) {
  const topology = n?.return_topology;
  // Zero is also used when no connected reference hole was found.
  return topology?.transitions.some((v) => v.status === 'bridged')
    ? topology.max_bridge_distance_nm
    : undefined;
}

function Overview({
  baseline,
  data,
  candidateId,
  changed,
  incomplete,
}: {
  baseline: Map<string, PairMeasurement>;
  data: Map<string, PairMeasurement>;
  candidateId?: string;
  changed: string[];
  incomplete: boolean;
}) {
  const pairs = [...data.values()];
  const [choice, setChoice] = useState('');
  const entry =
    data.get(choice) ?? pairs.find((p) => p.nets.some((n) => changed.includes(n.net))) ?? pairs[0];
  if (!entry)
    return (
      <p className="dt-route-note">{t('缺少候选差分检查数据。', 'No candidate pair data.')}</p>
    );
  const names = (p: PairMeasurement) => p.nets.map((n) => n.net).join(' / ') || p.name;
  const nets = entry.nets;
  const reference = nets.find((n) => n.return_topology)?.return_topology?.reference_net;
  const previous = candidateId ? baseline.get(entry.name) : undefined;
  const before = (n: PairNet) => previous?.nets.find((v) => v.net === n.net);
  const increases = nets.map((n) => {
    const old = before(n);
    const start = bridgeDistance(old),
      end = bridgeDistance(n);
    return !incomplete &&
      old?.return_topology?.complete &&
      n.return_topology?.complete &&
      start != null &&
      end != null &&
      end > start
      ? end - start
      : 0;
  });
  const growth = Math.max(0, ...increases);
  // If both legs have bridges, identify the leg whose own maximum grew.
  const leg =
    growth && nets.filter((n) => bridgeDistance(n) != null).length > 1
      ? nets[increases.indexOf(growth)].net + ' · '
      : '';
  const unknown = nets.some((n) => n.return_topology?.complete === false);
  const unbridged = nets.some((n) => n.return_topology?.unbridged_count);
  const gaps = nets.some((n) => n.return_topology?.plane_gap_nm);
  const issue =
    incomplete || !entry.complete
      ? t(
          '检查不完整，请在明细中核对缺失的测量值。',
          'Checks are incomplete. Review missing measurements in the details.',
        )
      : unknown
        ? t(
            '部分换层或缺口尚未判定，请核对参考铜和换层点。',
            'Some gaps or transitions are unresolved. Check the reference copper and transitions.',
          )
        : unbridged
          ? t(
              '存在未桥接的换层点，请核对附近的参考铜。',
              'Review the reference copper near unbridged transitions.',
            )
          : gaps
            ? t(
                '走线投影经过参考平面缺口，请核对回流路径。',
                'Trace projections cross a plane gap. Review the return path.',
              )
            : growth > 0
              ? leg +
                t(
                  `最远参考孔中心距增加 ${pairValue(growth)} mm。建议复核换层附近的参考铜。`,
                  `Maximum bridge distance grew by ${pairValue(growth)} mm. Review the copper at transitions.`,
                )
              : undefined;
  const regions = ['pad', 'branch', 'breakout', 'trunk'] as const;
  return (
    <>
      <div className="dt-route-head">
        <div className="dt-preview-scope">
          <Icon name="ui/git-compare" size={16} />
          <strong>{t('差分几何', 'Pair geometry')} · </strong>
          {pairs.length > 1 ? (
            <select
              aria-label={t('查看差分对', 'Inspect pair')}
              value={entry.name}
              onChange={(e) => setChoice(e.target.value)}
            >
              {pairs.map((p) => (
                <option key={p.name} value={p.name}>
                  {names(p)}
                </option>
              ))}
            </select>
          ) : (
            <strong>{names(entry)}</strong>
          )}
        </div>
        <span>
          {t('长度单位 mm', 'Lengths in mm')}　/　{candidateId ?? t('原板', 'Original')}
        </span>
      </div>
      {nets.length > 0 && (
        <>
          <div className="dt-pair-table">
            <table aria-label={t('差分几何分区', 'Pair geometry by region')}>
              <thead>
                <tr>
                  <th>{t('网络', 'Net')}</th>
                  {regions.map((r) => (
                    <th key={r}>{regionLabel(r)}</th>
                  ))}
                  <th>{t('未耦合总长', 'Uncoupled')}</th>
                </tr>
              </thead>
              <tbody>
                {nets.map((n) => (
                  <tr key={n.net}>
                    <th scope="row">{n.net}</th>
                    {regions.map((r) => (
                      <td key={r}>{pairValue(n.uncoupled_by_region_nm?.[r])}</td>
                    ))}
                    <td>{pairValue(n.uncoupled_nm)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <p className="dt-pair-note">
            {t(
              '铜长差仅作几何参考，实际偏斜以指定端点的仿真为准。',
              'Compare delay at the selected endpoints separately from copper lengths.',
            )}
            {nets.some((n) => !n.uncoupled_by_region_nm || !n.return_topology) &&
              t(' — 表示未测量。', ' A dash means no measurement.')}
          </p>
          <div className="dt-route-head dt-return-head">
            <div className="dt-preview-scope">
              <Icon name="ui/layers" size={16} />
              <strong>
                {t('回流路径', 'Return paths')}
                {reference && ' · ' + reference}
              </strong>
            </div>
          </div>
          {reference ? (
            <div className="dt-pair-table">
              <table aria-label={t('回流路径概览', 'Return path overview')}>
                <thead>
                  <tr>
                    <th>{t('网络', 'Net')}</th>
                    <th>{t('换层', 'Transitions')}</th>
                    <th>{t('未桥接', 'Unbridged')}</th>
                    <th>{t('避空', 'Antipad')}</th>
                    <th>{t('平面缺口', 'Plane gap')}</th>
                    <th>{t('最远桥接', 'Max. bridge')}</th>
                  </tr>
                </thead>
                <tbody>
                  {nets.map((n, i) => {
                    const ret = n.return_topology;
                    return (
                      <tr key={n.net}>
                        <th scope="row">{n.net}</th>
                        <td>{pairValue(ret?.transition_count, true)}</td>
                        <td className={ret?.unbridged_count ? 'dt-concern' : undefined}>
                          {pairValue(ret?.unbridged_count, true)}
                        </td>
                        <td>{pairValue(ret?.via_clearance_nm)}</td>
                        <td className={ret?.plane_gap_nm ? 'dt-concern' : undefined}>
                          {pairValue(ret?.plane_gap_nm)}
                        </td>
                        <td className={increases[i] > 0 ? 'dt-concern' : undefined}>
                          {pairValue(bridgeDistance(n), false, bridgeDistance(before(n)))}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          ) : (
            <p className="dt-route-note">
              {t(
                '未获得参考网络的回流测量结果。',
                'Return measurements for a reference net are unavailable.',
              )}
            </p>
          )}
        </>
      )}
      {issue && (
        <div className="dt-pair-issue" role="note">
          <Icon name="ui/triangle-alert" size={16} />
          {issue}
        </div>
      )}
    </>
  );
}
