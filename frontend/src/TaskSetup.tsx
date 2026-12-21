import { useState } from 'react';
import { networkList } from './boardRules';
import { t } from './i18n';
import type { Doc } from './model';
import { Icon } from './shared';
import { copperNames } from './stackup';
import { CriteriaInputs, defaults, readCriteria } from './TaskCriteria';
import { PowerInputs, usePowerSetup } from './TaskPower';
import { CopperInputs, useCopperSetup } from './TaskCopper';
import { useBrief } from './briefModel';
import { BriefInputs } from './TaskBrief';

export function useTaskSetup(doc: Doc) {
  const brief = useBrief(doc);
  const copper = useCopperSetup(doc);
  const [objective, setObjective] = useState(t('优化布局与布线', 'Optimize placement and routing'));
  const [draft, setDraft] = useState(defaults);
  const parsed = readCriteria(draft);
  const power = usePowerSetup(doc, parsed.cases);
  const [movable, setMovable] = useState<string[]>([]);
  const [discover, setDiscover] = useState(true);
  const [nets, setNets] = useState('');
  const [minimum, setMinimum] = useState(2);
  const [limit, setLimit] = useState(12);
  const goalsValid =
    !!objective.trim() &&
    Number.isInteger(draft.aesthetic_target) &&
    draft.aesthetic_target >= 0 &&
    draft.aesthetic_target <= 100 &&
    Number.isInteger(minimum) &&
    minimum >= 2 &&
    minimum <= 12 &&
    Number.isInteger(limit) &&
    limit >= minimum &&
    limit <= 32;

  function scope(automatic: boolean) {
    if (!brief.valid) throw Error(t('请先检查设计需求', 'Check the design brief first'));
    if (power.error) throw Error(power.error);
    if (copper.error) throw Error(copper.error);
    const allowed = networkList(nets);
    return {
      objective: objective.trim(),
      policy: {
        ...parsed.policy,
        ...(brief.policy ? { brief: brief.policy } : {}),
        ...(power.policy ? { power_distribution: power.policy } : {}),
        ...(copper.policy ? { copper_pour: copper.policy } : {}),
        ...(automatic && discover && !movable.length ? {} : { movable }),
        min_candidates: minimum,
        max_iterations: limit,
        ...(allowed.length ? { nets: allowed } : {}),
      },
    };
  }

  return {
    brief,
    copper,
    power,
    objective,
    setObjective,
    draft,
    setDraft,
    parsed,
    movable,
    setMovable,
    discover,
    setDiscover,
    nets,
    setNets,
    minimum,
    setMinimum,
    limit,
    setLimit,
    goalsValid,
    valid: goalsValid && !!parsed.policy && !copper.error && !power.error && brief.valid,
    scope,
  };
}

type Settings = ReturnType<typeof useTaskSetup>;

function Scope({ doc, settings, next }: { doc: Doc; settings: Settings; next: () => void }) {
  const { nets, setNets, movable, setMovable, discover, setDiscover } = settings;
  const footprints = doc.data.objects.filter(
    (o) => o.type === 'footprint' && !o.locked && !!o.name,
  );
  return (
    <>
      <h3>{t('可编辑范围', 'Editable scope')}</h3>
      <p>{t('所有候选沿用相同授权范围。', 'These permissions apply to all candidates.')}</p>
      <label>
        {t('允许重布的信号网络', 'Routable signal nets')}
        <input
          aria-label={t('可重布信号网络（用逗号分隔）', 'Routable signal nets (comma-separated)')}
          value={nets}
          onChange={(e) => setNets(e.target.value)}
          placeholder={t(
            '留空允许所有可布信号网络，多个名称用逗号分隔',
            'Leave blank for all eligible signal nets, or list names separated by commas',
          )}
        />
      </label>
      <h4>{t('可移动器件', 'Movable components')}</h4>
      {footprints.length ? (
        <>
          <label className="dt-discover">
            <input
              type="checkbox"
              checked={discover}
              onChange={(e) => {
                if (e.target.checked) setMovable([]);
                setDiscover(e.target.checked);
              }}
            />
            {t(
              '自主探索时自动识别可移动器件',
              'Identify movable components during autonomous search',
            )}
          </label>
          <p className="dt-scope-help">
            {t(
              '取消自动筛选并留空可固定所有器件。手动任务只允许移动勾选的位号。',
              'Turn detection off and leave the list empty to fix all parts. Manual tasks can move only checked parts.',
            )}
          </p>
          <div className="dt-parts">
            {footprints.map((o) => (
              <label key={o.id}>
                <input
                  type="checkbox"
                  checked={movable.includes(o.name!)}
                  onChange={(e) => {
                    setDiscover(false);
                    setMovable(
                      e.target.checked
                        ? [...movable, o.name!]
                        : movable.filter((ref) => ref !== o.name),
                    );
                  }}
                />
                {o.name}
              </label>
            ))}
          </div>
        </>
      ) : (
        <p>{t('没有可移动的器件。', 'No movable components.')}</p>
      )}
      <div className="dt-note">
        <Icon name="ui/layers" />
        {settings.power.enabled
          ? t(
              '允许按电源规划调整供电。地层和锁定对象受保护。',
              'Supply edits follow power planning permissions. Ground layers and locked objects remain protected.',
            )
          : t(
              '保留现有电源线、地线和锁定对象。自动搜索可移动支接器件，避开差分通道。',
              'Existing power and ground traces and locked objects stay fixed. Auto search can move tapped parts clear of pairs.',
            )}
      </div>
      <div className="dt-scope-end">
        <details className="dt-case-json">
          <summary>{t('移动限制', 'Movement limits')}</summary>
          <div>
            <p>
              {t(
                '自动识别时，仅靠同层铺铜接地的表贴焊盘可随器件移动。',
                'Auto search can move surface pads grounded only by a same-layer pour.',
              )}
            </p>
            <p>
              {t(
                '连接穿线信号的双焊盘贴片器件可沿供电干线移动，或通过一段同层同宽支线接回原干线。',
                'Two-pad parts on a crossing signal can move along the supply trace or reconnect with one same-width branch on that layer.',
              )}
            </p>
            <p>
              {t('手动选择时，这两类器件固定。', 'Both types stay fixed during manual selection.')}
            </p>
          </div>
        </details>
        <button onClick={next}>
          <Icon name="ui/arrow-right" />
          {t('设置仿真工况', 'Set up cases')}
        </button>
      </div>
    </>
  );
}

export function TaskSetup({
  doc,
  settings,
  unconnected,
}: {
  doc: Doc;
  settings: Settings;
  unconnected?: number;
}) {
  const { brief } = settings;
  const [page, setPage] = useState<'brief' | 'goals' | 'scope' | 'copper' | 'cases' | 'power'>(
    brief.enabled ? 'brief' : 'goals',
  );
  const {
    copper,
    power,
    objective,
    setObjective,
    draft,
    setDraft,
    parsed,
    movable,
    discover,
    nets,
    minimum,
    setMinimum,
    limit,
    setLimit,
  } = settings;
  const count = parsed.cases?.length ?? 0;
  const sections = [
    ['goals', 'crosshair', t('目标与预算', 'Goals and budget')],
    ['scope', 'layers', t('可编辑范围', 'Editable scope')],
    ['copper', 'layers-3', t('覆铜约束', 'Copper pours')],
    ['cases', 'zap', t('仿真工况', 'Simulation cases')],
    ['power', 'zap', t('电源规划', 'Power planning')],
  ] as const;
  const summaries = {
    power:
      power.error ||
      (power.enabled
        ? power.nets.join(' · ')
        : t('未启用 · 按直流工况比较供电方式', 'Off · Compare delivery methods using DC cases')),
    scope: [
      discover
        ? t('自动筛选器件', 'Auto-select parts')
        : movable.join(', ') || t('固定所有器件', 'All parts fixed'),
      networkList(nets).join(', ') || t('全部可布信号网', 'All eligible signal nets'),
    ].join(' · '),
    copper:
      copper.error ||
      (copper.enabled
        ? t('强制验收', 'Required') +
          ' · ' +
          copper.count +
          ' / ' +
          copper.board.rows.length +
          ' ' +
          t('铜层', 'layers')
        : t('未启用 · 按层设置网络和最低覆铜率', 'Off · Set per-layer nets and minimum coverage')),
    cases:
      parsed.error ||
      (count
        ? parsed.cases?.map((c) => c.name).join(' · ')
        : parsed.policy?.auto_si
          ? t('尚未指定 · 自动差分预检仅供参考', 'No cases · Automatic pair screening is advisory')
          : t('尚未指定', 'No cases')),
  };
  const options = [
    [
      'sufficient',
      t('达标即停', 'Stop at targets'),
      t(
        '满足已配置的余量和外观要求后停止。',
        'Stop when the configured margins and appearance targets are met.',
      ),
    ],
    [
      'optimize',
      t('继续优化', 'Keep optimizing'),
      t(
        '按严格几何规则比较，保留工况限制。',
        'Compare using strict geometry rules and retain case limits.',
      ),
    ],
  ] as const;
  return (
    <>
      <aside className="dt-rail">
        <strong>{t('任务设置', 'Task setup')}</strong>
        <nav>
          <button
            aria-label={t('设计需求', 'Design requirements')}
            aria-current={page === 'brief' ? 'page' : undefined}
            onClick={() => setPage('brief')}
          >
            <Icon name="ui/workflow" />
            {t('设计需求', 'Design requirements')}
            {brief.enabled && (
              <span
                data-result={!brief.valid ? 'failed' : brief.confirmed ? 'satisfied' : 'warning'}
              >
                {!brief.valid ? '!' : brief.confirmed ? '✓' : brief.missing.length || '·'}
              </span>
            )}
          </button>
          {sections.map(([key, icon, label]) => (
            <button
              key={key}
              aria-label={label}
              aria-current={page === key ? 'page' : undefined}
              onClick={() => setPage(key)}
            >
              <Icon name={'ui/' + icon} />
              {label}
              {key === 'copper' && copper.enabled && (
                <span className={copper.error ? 'dt-failed' : ''}>
                  {copper.error ? '!' : copper.count}
                </span>
              )}
              {key === 'power' && power.enabled && (
                <span className={power.error ? 'dt-failed' : ''}>
                  {power.error ? '!' : power.nets.length}
                </span>
              )}
              {key === 'cases' && (
                <span className={parsed.error ? 'dt-failed' : ''}>
                  {parsed.error ? '!' : count}
                </span>
              )}
              {key === 'goals' && !settings.goalsValid && <span className="dt-failed">!</span>}
            </button>
          ))}
        </nav>
        <section>
          <strong>{t('当前板图', 'Current board')}</strong>
          <dl>
            <dt>{t('铜层', 'Copper layers')}</dt>
            <dd>{copperNames(doc.data).length}</dd>
            {unconnected != null && (
              <>
                <dt>{t('未连接', 'Unconnected')}</dt>
                <dd>{unconnected}</dd>
              </>
            )}
            <dt>{t('修订', 'Revision')}</dt>
            <dd>r{doc.revision}</dd>
          </dl>
        </section>
        <section className="dt-footnote">
          <b>
            <Icon name="ui/files" size={15} />
            {t('独立副本试算', 'Trials on copies')}
          </b>
          {t('采纳前不改动原板', 'No edits until adoption')}
        </section>
      </aside>
      <div className="dt-pane dt-setup" key={page}>
        {page === 'brief' && <BriefInputs doc={doc} model={brief} next={() => setPage('goals')} />}
        {page === 'goals' && (
          <>
            <div className="brief-heading">
              <h3>{sections[0][2]}</h3>
              <button onClick={() => setPage('brief')}>
                <Icon name="ui/workflow" size={15} />
                {t('设计需求', 'Design requirements')} · {brief.summary}
                {!brief.enabled && !brief.missing.length && t('（未启用）', ' (off)')}
              </button>
            </div>
            <p>
              {power.policy?.mode === 'compare'
                ? t(
                    '即使原板达标也会比较供电方案，采纳前不改动原板。',
                    'Compare supplies even when the baseline meets the targets. Adoption requires confirmation.',
                  )
                : t(
                    '达到电气余量和外观目标后保留原板，候选方案由你确认后采纳。',
                    'Keep the board if electrical margins and appearance meet the targets. You decide whether to adopt a candidate.',
                  )}
            </p>
            <label>
              {t('任务目标', 'Objective')}
              <input
                aria-label={t('优化目标', 'Objective')}
                value={objective}
                required
                onChange={(e) => setObjective(e.target.value)}
              />
            </label>
            <fieldset className="dt-options">
              <legend>{t('验收策略', 'Acceptance policy')}</legend>
              {options.map(([value, label, hint]) => (
                <label key={value}>
                  <input
                    type="radio"
                    name="goal"
                    aria-label={label}
                    checked={draft.goal === value}
                    onChange={() => setDraft({ ...draft, goal: value })}
                  />
                  <b>{label}</b>
                  <small>{hint}</small>
                </label>
              ))}
            </fieldset>
            <div className="dt-budget">
              <label>
                {t('外观目标', 'Appearance target')}
                <input
                  type="number"
                  required
                  min={0}
                  max={100}
                  aria-label={t('外观目标（0–100）', 'Appearance target (0–100)')}
                  value={Number.isNaN(draft.aesthetic_target) ? '' : draft.aesthetic_target}
                  onChange={(e) => setDraft({ ...draft, aesthetic_target: e.target.valueAsNumber })}
                />
                <small>{t('0–100 分，0 表示不限制', '0–100. Use 0 for no minimum.')}</small>
              </label>
              <label>
                {t('最少有效方案', 'Minimum candidates')}
                <input
                  type="number"
                  required
                  min={2}
                  max={12}
                  aria-label={t('最少不同方案数', 'Minimum distinct candidates')}
                  value={Number.isNaN(minimum) ? '' : minimum}
                  onChange={(e) => setMinimum(e.target.valueAsNumber)}
                />
                <small>{t('至少 2 个，最多 12 个', 'From 2 to 12')}</small>
              </label>
              <label>
                {t('总试算上限', 'Total trial limit')}
                <input
                  type="number"
                  required
                  min={minimum || 2}
                  max={32}
                  aria-label={t('试算次数上限', 'Trial limit')}
                  value={Number.isNaN(limit) ? '' : limit}
                  onChange={(e) => setLimit(e.target.valueAsNumber)}
                />
                <small>
                  {t('不小于最少方案数，最多 32 次', 'At least the minimum count, up to 32')}
                </small>
              </label>
            </div>
            <div className="dt-links">
              {sections.slice(1).map(([key, icon, label]) => (
                <button key={key} onClick={() => setPage(key)}>
                  <Icon name={'ui/' + icon} />
                  <span>
                    <b>{label}</b>
                    <small>{key !== 'goals' && summaries[key]}</small>
                  </span>
                  {t('设置', 'Edit')}
                  <Icon name="ui/chevron-right" />
                </button>
              ))}
            </div>
          </>
        )}
        {page === 'scope' && <Scope doc={doc} settings={settings} next={() => setPage('cases')} />}
        {page === 'power' && <PowerInputs settings={power} editCases={() => setPage('cases')} />}
        {page === 'copper' && <CopperInputs settings={copper} />}
        {page === 'cases' && (
          <CriteriaInputs doc={doc} draft={draft} setDraft={setDraft} parsed={parsed} />
        )}
      </div>
    </>
  );
}
