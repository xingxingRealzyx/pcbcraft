import { t } from './i18n';
import { stackNames, maxCopper } from './stackup';
import { Icon } from './shared';
import { simulationText } from './simulationText';
import type { CopperPolicy } from './TaskCopper';

export type PourEvidence = {
  passed: boolean;
  layers: {
    layer: string;
    net: string;
    min_coverage: number;
    coverage: number;
    area_mm2: number;
    zones: number;
    filled: number;
    removed_islands: number;
    floating_islands: number;
    passed: boolean;
  }[];
  floating_islands: number;
  board_area_mm2: number;
  stitching_vias: number;
  reference_checks: number;
  blockers: string[];
};

type Row = PourEvidence['layers'][number];

function percent(value: number, minimum?: number): string {
  if (!Number.isFinite(value)) return '—';
  const rounded = Number((value * 100).toFixed(2));
  // A value just below a hard limit must not round up to a passing result.
  if (minimum != null && value < minimum && rounded >= minimum * 100)
    return '< ' + percent(minimum);
  return (minimum == null ? Number((value * 100).toPrecision(14)) : rounded) + '%';
}

function Coverage({ row }: { row?: Row }) {
  return (
    <td data-result={row && (row.passed ? 'satisfied' : 'failed')}>
      {row ? (row.zones ? percent(row.coverage, row.min_coverage) : t('缺失', 'Missing')) : '—'}
    </td>
  );
}

export function TaskPourEvidence({
  policy,
  original,
  candidate,
  onHistory,
}: {
  policy: CopperPolicy;
  original?: PourEvidence;
  onHistory?: () => void;
  candidate?: { id: string; evaluation: { copper_pour?: PourEvidence } };
}) {
  const current = candidate ? candidate.evaluation.copper_pour : original;
  const passed = current?.passed;
  const result = passed ? 'satisfied' : 'failed';
  const layers = stackNames(maxCopper).filter((name) => Object.hasOwn(policy.layers, name));
  return (
    <section className="dt-pour-evidence dt-assessment">
      <div className="dt-e-heading">
        <h3>
          <Icon name="ui/layers-3" />
          {t('覆铜验收', 'Copper pour checks')}
        </h3>
        <strong className="dt-pour-badge" data-result={result}>
          {passed ? t('通过', 'Passed') : t('阻止采纳', 'Adoption blocked')}
        </strong>
      </div>
      <div className="dt-e-table">
        <table aria-label={t('逐层覆铜对比', 'Pour comparison by layer')}>
          <thead>
            <tr>
              <th scope="col">{t('铜层 / 网络', 'Layer / net')}</th>
              <th scope="col">{t('最低覆铜率', 'Minimum')}</th>
              <th scope="col">{t('原板', 'Original')}</th>
              {candidate && <th scope="col">{candidate.id}</th>}
              <th scope="col">{t('面积', 'Area')} (mm²)</th>
              <th scope="col">{t('已铺 / 总数', 'Filled / total')}</th>
              <th scope="col" title={t('孤岛移除 / 悬浮', 'Removed / floating islands')}>
                {t('孤岛移除 / 悬浮', 'Removed / floating')}
              </th>
              <th scope="col">{t('状态', 'Status')}</th>
            </tr>
          </thead>
          <tbody>
            {layers.map((layer) => {
              const { net, min_coverage } = policy.layers[layer];
              const find = (row: Row) => row.layer === layer && row.net === net;
              const row = current?.layers.find(find);
              return (
                <tr key={layer}>
                  <th scope="row">
                    {layer} · {net}
                  </th>
                  <td>{percent(min_coverage)}</td>
                  <Coverage row={original?.layers.find(find)} />
                  {candidate && <Coverage row={row} />}
                  <td>{row && Number.isFinite(row.area_mm2) ? row.area_mm2.toFixed(2) : '—'}</td>
                  <td>{row ? row.filled + ' / ' + row.zones : '—'}</td>
                  <td>{row ? row.removed_islands + ' / ' + row.floating_islands : '—'}</td>
                  <td data-result={row?.passed ? 'satisfied' : 'failed'}>
                    {!row
                      ? t('未验证', 'Unverified')
                      : row.passed
                        ? t('通过', 'Passed')
                        : t('未通过', 'Failed')}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      <p>
        {[
          t('布线后重铺', 'Refill after routing'),
          current && t('板面积', 'Board area') + ' ' + current.board_area_mm2.toFixed(2) + ' mm²',
          policy.remove_islands && t('要求移除孤岛', 'Island removal required'),
        ]
          .filter(Boolean)
          .join('　/　')}
      </p>
      <dl className="dt-pour-stats">
        <div>
          <dt>{t('悬浮铜岛', 'Floating islands')}</dt>
          <dd
            data-result={
              current && current.floating_islands > policy.max_floating_islands
                ? 'failed'
                : undefined
            }
          >
            {current?.floating_islands ?? '—'} / {policy.max_floating_islands}
          </dd>
        </div>
        {policy.require_ground_stitching && (
          <div>
            <dt>{t('缝合过孔', 'Stitching vias')}</dt>
            <dd>{current?.stitching_vias ?? '—'}</dd>
          </div>
        )}
        {policy.require_reference_continuity && (
          <div>
            <dt>{t('回流检查', 'Return checks')}</dt>
            <dd>{current?.reference_checks ?? '—'}</dd>
          </div>
        )}
      </dl>
      {!passed && (
        <ul role="alert" className="dt-pour-issues">
          {current?.blockers.length ? (
            current.blockers.map((line, i) => <li key={i}>{simulationText(line)}</li>)
          ) : (
            <li>{t('缺少可验证的覆铜证据', 'No verifiable copper pour evidence')}</li>
          )}
        </ul>
      )}
      {onHistory && (
        <div className="dt-pour-repair">
          {t(
            '结束任务，修复覆铜后重新创建任务。',
            'End the task, correct the pours and start a new task.',
          )}
          <button onClick={onHistory}>
            {t('查看探索记录', 'View history')}
            <Icon name="ui/arrow-right" size={14} />
          </button>
        </div>
      )}
      <details
        className="dt-case-json"
        onToggle={(e) => {
          if (e.currentTarget.open)
            e.currentTarget.querySelector('textarea')?.scrollIntoView({ block: 'nearest' });
        }}
      >
        <summary>
          {t('查看覆铜策略 · JSON', 'View pour policy · JSON')}
          <small>
            {t('只读', 'Read only')} · {layers.length} {t('层', 'layers')}
          </small>
        </summary>
        <p>
          {t('已应用的覆铜策略 · 可复制到新任务', 'Applied pour policy · Copy into a new task')}
        </p>
        <textarea
          readOnly
          rows={14}
          aria-label={t('覆铜策略 JSON', 'Copper pour JSON')}
          onFocus={(e) => e.target.select()}
          value={JSON.stringify(policy, null, 2)}
        />
      </details>
    </section>
  );
}
