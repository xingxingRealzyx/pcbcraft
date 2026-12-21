import type { PairMeasurement } from './boardRules';
import { t } from './i18n';
import {
  bridgeLabel,
  bridgeStatus,
  pairColumns,
  pairValue,
  type PairNet,
  type PairView,
} from './pairMetrics';
import './PairDetails.css';

type Side = { id: string; pairs: PairMeasurement[] };
type Row = { pair: string; net: string; left?: PairNet; right?: PairNet };

// Match by pair and net. A reconstructed branch can change the order and
// number of vias, so transitions are listed per design instead of by index.
function rowsFor(sides: Side[]) {
  const pairs = new Map<string, Map<string, Row>>();
  sides.forEach(({ pairs: measurements }, index) => {
    for (const pair of measurements) {
      const nets = pairs.get(pair.name) ?? new Map<string, Row>();
      pairs.set(pair.name, nets);
      for (const n of pair.nets) {
        const row = nets.get(n.net) ?? { pair: pair.name, net: n.net };
        row[index === 0 ? 'left' : 'right'] = n;
        nets.set(n.net, row);
      }
    }
  });
  return [...pairs.values()].flatMap((nets) => [...nets.values()]);
}

function layers(names: (string | null)[]) {
  return names.map((layer) => layer ?? '—').join(' → ');
}

function point(xy: [number, number] | null) {
  return xy ? xy.map((x) => pairValue(x)).join(', ') : '—';
}

function Transitions({ sides }: { sides: Side[] }) {
  const rows = sides.flatMap(({ id, pairs }) =>
    pairs.flatMap((p) =>
      p.nets.flatMap((net) =>
        (net.return_topology?.transitions ?? []).map((transition) => ({ id, net, transition })),
      ),
    ),
  );
  if (!rows.length) return null;
  return (
    <>
      <h4 className="pair-transitions">{t('换层点与参考孔', 'Transitions and reference holes')}</h4>
      <div className="table-scroll">
        <table aria-label={t('换层点与参考孔', 'Transitions and reference holes')}>
          <thead>
            <tr>
              {sides.length > 1 && <th>{t('方案', 'Design')}</th>}
              <th>{t('网络', 'Net')}</th>
              <th>{t('信号孔位置', 'Signal via XY')}</th>
              <th>{t('信号层', 'Signal layers')}</th>
              <th>{t('参考层', 'Reference layers')}</th>
              <th>{t('回流连接', 'Return connection')}</th>
              <th>{t('参考孔位置', 'Reference hole XY')}</th>
              <th>{t('中心距', 'Center distance')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map(({ id, net, transition: v }, i) => (
              <tr key={i}>
                {sides.length > 1 && <td>{id}</td>}
                <th scope="row">{net.net}</th>
                <td title={v.object_id}>{point(v.location_nm)}</td>
                <td>{layers(v.layers)}</td>
                <td>{layers(v.reference_layers)}</td>
                <td data-bridge={v.status}>{bridgeStatus(v.status)}</td>
                <td title={v.bridge_id ?? undefined}>
                  {point(v.bridge_location_nm)}
                  {v.bridge_id && <small className="pair-bridge-name">{bridgeLabel(v)}</small>}
                </td>
                <td>{pairValue(v.bridge_distance_nm)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <small>
        {t(
          '位置和中心距单位为 mm。中心距取最近可连通参考孔的平面距离，实际回流路径需另行验证。',
          'Coordinates and center distances in mm. Distance is to the nearest connected reference hole in plan view. Verify actual return current separately.',
        )}
      </small>
    </>
  );
}

export function PairDetails({
  pairs,
  candidate,
  expanded = false,
}: {
  pairs: PairMeasurement[];
  candidate?: Side;
  expanded?: boolean;
}) {
  const sides = [{ id: t('原板', 'Baseline'), pairs }, ...(candidate ? [candidate] : [])];
  const rows = rowsFor(sides);
  function section(view: PairView) {
    const regions = view === 'regions';
    const measured = rows.filter(({ left, right }) =>
      regions
        ? left?.uncoupled_by_region_nm || right?.uncoupled_by_region_nm
        : left?.return_topology || right?.return_topology,
    );
    if (!measured.length) return null;
    const columns = pairColumns(view);
    const title = regions
      ? t('未耦合分区', 'Uncoupled by region')
      : t('回流拓扑', 'Return topology');
    const partial =
      !regions &&
      measured.some(
        ({ left, right }) =>
          left?.return_topology?.complete === false || right?.return_topology?.complete === false,
      );
    const commonRef = !regions && !candidate && measured[0]?.left?.return_topology?.reference_net;
    const shared =
      commonRef && measured.every(({ left }) => left?.return_topology?.reference_net === commonRef);
    return (
      <details className="pair-details" data-view={view} open={expanded}>
        <summary>
          {title}
          {candidate && ' · ' + sides[0].id + ' → ' + candidate.id}
          {shared && (
            <small className="pair-reference">
              {t('参考网', 'Reference')} {commonRef}
            </small>
          )}
          {partial && <strong> · {t('含未判定项', 'Contains unknowns')}</strong>}
        </summary>
        <p>
          {regions
            ? t(
                '焊盘外小计为主干、扇出和支路三项之和。支路表示识别出的同一器件同网重复引脚连线。分项以 mm 显示，分别四舍五入。',
                'Outside pads is the sum of trunk, breakout and branch lengths. Branches link repeated pins of the same net on one component. Lengths in mm are rounded independently.',
              )
            : t(
                '参考铜缺口分为过孔避空、平面缺口和未判定缺口，规则警告仍按原始缺口判定。最大中心距仅统计已跨接的换层点。单位为 mm。',
                'The three gap lengths partition the original reference gap used for rule warnings. Maximum distance includes bridged transitions only. Lengths in mm.',
              )}
        </p>
        <div className="table-scroll">
          <table aria-label={title}>
            <thead>
              <tr>
                <th>{t('差分对', 'Pair')}</th>
                <th>{t('网络', 'Net')}</th>
                {columns.map(({ title }) => (
                  <th key={title}>{title}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {measured.map(({ pair, net, left, right }) => {
                const reference =
                  left?.return_topology?.reference_net ?? right?.return_topology?.reference_net;
                return (
                  <tr key={JSON.stringify([pair, net])}>
                    <td>{pair}</td>
                    <th scope="row">
                      {net}
                      {!regions && !shared && (
                        <small>
                          {t('参考网', 'Reference')} {reference}
                        </small>
                      )}
                    </th>
                    {columns.map(({ title, value, count }) => {
                      const a = left && value(left),
                        b = right && value(right);
                      return (
                        <td
                          key={title}
                          title={
                            count
                              ? undefined
                              : [a, ...(candidate ? [b] : [])]
                                  .map((n) => (n == null ? '—' : n + ' nm'))
                                  .join(' → ')
                          }
                        >
                          {pairValue(a, count, b)}
                          {candidate && (
                            <>
                              {' '}
                              →{' '}
                              <span
                                className={
                                  a != null && b != null && a !== b ? 'pair-changed' : undefined
                                }
                              >
                                {pairValue(b, count, a)}
                              </span>
                            </>
                          )}
                        </td>
                      );
                    })}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
        {!regions && <Transitions sides={sides} />}
      </details>
    );
  }
  return (
    <>
      {section('regions')}
      {section('returns')}
    </>
  );
}
