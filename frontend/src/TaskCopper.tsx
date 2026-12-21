import { useId, useMemo, useState } from 'react';
import { t } from './i18n';
import { Icon } from './shared';
import type { Doc } from './model';
import { copperKey, copperNames, layerColor } from './stackup';

type Target = { net: string; min_coverage: number };
const options = {
  required: true,
  remove_islands: true,
  max_floating_islands: 0,
  require_ground_stitching: false,
  require_reference_continuity: false,
  refill_after_routing: true,
};
export type CopperPolicy = typeof options & { layers: Record<string, Target> };

function boardPours(data: Doc['data']) {
  const nets = new Set<string>();
  const zones = new Map<string, Set<string>>();
  for (const o of data.objects) {
    if (!o.net || !['pad', 'via', 'zone', 'track'].includes(o.type)) continue;
    nets.add(o.net);
    if (o.type === 'zone' && o.layer) {
      const layer = copperKey(o.layer);
      if (!zones.has(layer)) zones.set(layer, new Set());
      zones.get(layer)!.add(o.net);
    }
  }
  const names = copperNames(data);
  const ground = nets.has('GND') ? 'GND' : ([...nets].find((n) => /^(gnd|vss)$/i.test(n)) ?? '');
  const layers: CopperPolicy['layers'] = {};
  const rows = names.map((layer) => {
    const row = data.layers?.find((l) => typeof l === 'object' && copperKey(l.name) === layer);
    const role = typeof row === 'object' ? row.role : undefined;
    const outer = layer === 'F.Cu' || layer === 'B.Cu';
    const existing = zones.get(layer);
    // Do not silently assign ground to power planes or choose between split supplies.
    const net = existing
      ? existing.size === 1
        ? [...existing][0]
        : ''
      : role === 'power'
        ? ''
        : ground;
    const target = {
      net,
      min_coverage: outer ? 0.6 : role === 'ground' || layer === 'In1.Cu' ? 0.85 : 0.7,
    };
    if (existing || outer || role === 'ground' || (names.length === 4 && role !== 'power'))
      layers[layer] = target;
    return { layer, target, existing };
  });
  const preset = {
    ...options,
    layers,
    require_ground_stitching: true,
    require_reference_continuity: !!data.rules?.differential_pairs?.length,
  };
  return { nets, rows, json: JSON.stringify(preset, null, 2) };
}

function parsePour(json: string, board: ReturnType<typeof boardPours>) {
  const object = (v: unknown): v is Record<string, unknown> =>
    !!v && typeof v === 'object' && !Array.isArray(v);
  let policy: CopperPolicy | undefined;
  let error = '';
  try {
    const input = JSON.parse(json);
    const data =
      object(input) && Object.keys(input).length === 1 && 'copper_pour' in input
        ? input.copper_pour
        : input;
    if (!object(data) || !object(data.layers))
      throw Error(t('请填写包含 layers 的覆铜策略。', 'Enter a copper pour policy with layers.'));
    for (const [key, value] of Object.entries(data)) {
      if (key === 'layers' || (key === 'max_floating_islands' && value === null)) continue;
      if (
        !Object.hasOwn(options, key) ||
        typeof value !== typeof options[key as keyof typeof options]
      )
        throw Error(t('覆铜参数无效', 'Invalid pour option') + ' · ' + key);
    }
    if (data.required === false || data.refill_after_routing === false)
      throw Error(
        t('启用时须强制覆铜并在布线后重铺。', 'Required pours must be refilled after routing.'),
      );
    const layers: CopperPolicy['layers'] = {};
    for (const [layer, row] of Object.entries(data.layers)) {
      if (!board.rows.some((r) => r.layer === layer))
        throw Error(t('本板无此铜层', 'Layer not in this stackup') + ' · ' + layer);
      if (
        !object(row) ||
        typeof row.net !== 'string' ||
        (row.min_coverage !== null && typeof row.min_coverage !== 'number') ||
        Object.keys(row).length !== 2
      )
        throw Error(
          layer + ' · ' + t('请填写 net 和 min_coverage。', 'Enter net and min_coverage.'),
        );
      layers[layer] = { net: row.net, min_coverage: row.min_coverage ?? NaN };
    }
    // Keep incomplete inputs editable until all fields pass validation.
    policy = { ...options, ...data, layers };
    if (!Object.keys(layers).length)
      throw Error(t('请至少勾选一个铜层。', 'Select at least one copper layer.'));
    for (const [layer, row] of Object.entries(layers)) {
      if (!board.nets.has(row.net) || row.net !== row.net.trim())
        throw Error(layer + ' · ' + t('请从本板选择覆铜网络。', 'Choose a net on this board.'));
      if (!(row.min_coverage > 0 && row.min_coverage <= 1))
        throw Error(
          layer +
            ' · ' +
            t('覆铜率须大于 0 且不超过 100%。', 'Coverage must be above 0 and at most 100%.'),
        );
    }
    if (!Number.isSafeInteger(policy.max_floating_islands) || policy.max_floating_islands < 0)
      throw Error(
        t(
          '悬浮铜岛上限必须为非负整数。',
          'Use a non-negative integer for the floating island limit.',
        ),
      );
  } catch (e) {
    error =
      e instanceof SyntaxError
        ? t('覆铜 JSON 格式有误。', 'Invalid copper pour JSON.')
        : (e as Error).message;
  }
  return { policy, error };
}

export function useCopperSetup(doc: Doc) {
  const [enabled, setEnabled] = useState(false);
  const [draft, setJson] = useState<string>();
  const board = useMemo(() => boardPours(doc.data), [doc.data]);
  const json = draft ?? board.json;
  const { policy, error } = enabled ? parsePour(json, board) : { policy: undefined, error: '' };
  const count = Object.keys(policy?.layers ?? {}).length;
  return { board, enabled, setEnabled, json, setJson, policy, error, count };
}

export function CopperInputs({ settings }: { settings: ReturnType<typeof useCopperSetup> }) {
  const { board, enabled, setEnabled, json, setJson, policy, error, count } = settings;
  const list = useId();
  const update = (patch: Partial<CopperPolicy>) =>
    setJson(JSON.stringify({ ...policy, ...patch }, null, 2));
  const missing = board.rows.filter(({ layer, existing }) => {
    const selected = policy?.layers[layer];
    return selected && !existing?.has(selected.net);
  });
  const checks = [
    ['remove_islands', t('要求移除孤岛', 'Require island removal'), ''],
    [
      'require_ground_stitching',
      t('要求接地缝合过孔', 'Require ground stitching vias'),
      t(
        '至少一个接地过孔须连通两个验收层上的地铜区。',
        'At least one ground via must connect ground pours on two selected layers.',
      ),
    ],
    [
      'require_reference_continuity',
      t('要求参考平面连续', 'Require continuous reference planes'),
      t(
        '差分对须指定 reference_net，缺少可验证的回流证据会阻止验收。',
        'Set reference_net for pairs. Missing return path evidence blocks acceptance.',
      ),
    ],
  ] as const;
  return (
    <section className="dt-criteria dt-pours">
      <div className="dt-criteria-head">
        <h2>{t('覆铜约束', 'Copper pours')}</h2>
        <label className="dt-discover">
          <input type="checkbox" checked={enabled} onChange={(e) => setEnabled(e.target.checked)} />
          {t('强制覆铜验收', 'Require copper pours')}
        </label>
      </div>
      <p className="dt-case-help">
        {t(
          '原板和候选均按布线后重铺的结果验收。缺少指定铜区或任一硬性检查未通过时，不能采纳方案。',
          'Checks use refilled pours on the original board and each trial. Missing zones or failed hard checks block adoption.',
        )}
      </p>
      {!enabled && (
        <div className="dt-case-empty">
          <Icon name="ui/layers-3" size={34} />
          <strong>{t('尚未启用覆铜约束', 'Copper pour checks are off')}</strong>
          <p>
            {t(
              '启用后可按层指定网络和最低覆铜率，并检查悬浮铜岛、缝合过孔与回流路径。',
              'Enable checks to set per-layer nets and coverage, and verify floating islands, stitching and return paths.',
            )}
          </p>
        </div>
      )}
      {policy && (
        <>
          <datalist id={list}>
            {[...board.nets].sort().map((n) => (
              <option key={n} value={n} />
            ))}
          </datalist>
          <div className="dt-e-table dt-pour-layers">
            <table aria-label={t('覆铜目标', 'Pour targets')}>
              <thead>
                <tr>
                  <th scope="col">{t('验收层', 'Layer')}</th>
                  <th scope="col">{t('覆铜网络', 'Pour net')}</th>
                  <th scope="col">{t('最低覆铜率', 'Min. coverage')}</th>
                  <th scope="col">{t('原板铜区', 'Original zones')}</th>
                </tr>
              </thead>
              <tbody>
                {board.rows.map(({ layer, target, existing }) => {
                  const selected = policy.layers[layer];
                  const { net, min_coverage } = selected ?? target;
                  const edit = (patch?: Partial<Target>) => {
                    const layers = { ...policy.layers };
                    if (patch) layers[layer] = { ...target, ...selected, ...patch };
                    else delete layers[layer];
                    update({ layers });
                  };
                  return (
                    <tr key={layer}>
                      <th scope="row">
                        <label className="dt-discover">
                          <input
                            type="checkbox"
                            checked={!!selected}
                            onChange={(e) => edit(e.target.checked ? target : undefined)}
                          />
                          <i style={{ background: layerColor(layer) }} />
                          {layer}
                        </label>
                      </th>
                      <td>
                        <input
                          aria-label={layer + ' ' + t('覆铜网络', 'pour net')}
                          list={list}
                          aria-invalid={!!selected && (!board.nets.has(net) || net !== net.trim())}
                          disabled={!selected}
                          value={net}
                          placeholder={t('选择网络', 'Select net')}
                          onChange={(e) => edit({ net: e.target.value })}
                        />
                      </td>
                      <td>
                        <span className="dt-case-value">
                          <input
                            type="number"
                            aria-invalid={!!selected && !(min_coverage > 0 && min_coverage <= 1)}
                            step="any"
                            min="0"
                            max="100"
                            aria-label={layer + ' ' + t('最低覆铜率', 'minimum coverage')}
                            disabled={!selected}
                            value={
                              !Number.isFinite(min_coverage)
                                ? ''
                                : Number((min_coverage * 100).toPrecision(14))
                            }
                            onChange={(e) => edit({ min_coverage: e.target.valueAsNumber / 100 })}
                          />
                          <small aria-hidden="true">%</small>
                        </span>
                      </td>
                      <td data-result={selected && !existing?.has(net) ? 'margin' : undefined}>
                        {selected && !existing?.has(net) && (
                          <Icon name="ui/triangle-alert" size={15} />
                        )}
                        {existing ? [...existing].join(', ') : t('无', 'None')}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          {error ? (
            <p className="dt-pour-issues" role="alert">
              <Icon name="ui/circle-x" size={16} />
              {error}
            </p>
          ) : missing.length ? (
            <p className="dt-e-note" data-tone="warn" role="status">
              {missing.map(({ layer }) => layer + ' · ' + policy.layers[layer].net).join(' / ')}
              {t(
                ' 缺少指定铜区，请先在「板框、覆铜与布线」中创建。',
                ' · Create the missing zones in Outline, zones and routing before starting.',
              )}
            </p>
          ) : (
            <p className="dt-case-help">
              {t(
                '请按实际叠层调整预设比例。缺少铜区时，先到「板框、覆铜与布线」创建。',
                'Adjust targets to your stackup. Create missing zones in Outline, zones and routing before starting.',
              )}
            </p>
          )}
          <div className="dt-pour-limits">
            <label>
              {t('悬浮铜岛上限', 'Floating island limit')}
              <input
                type="number"
                min="0"
                step="1"
                aria-invalid={
                  !Number.isSafeInteger(policy.max_floating_islands) ||
                  policy.max_floating_islands < 0
                }
                value={policy.max_floating_islands ?? ''}
                onChange={(e) => update({ max_floating_islands: e.target.valueAsNumber })}
              />
            </label>
            <div className="dt-pour-checks">
              {checks.map(([key, label, hint]) => (
                <div key={key}>
                  <label className="dt-discover">
                    <input
                      type="checkbox"
                      checked={policy[key]}
                      onChange={(e) => update({ [key]: e.target.checked })}
                    />
                    {label}
                  </label>
                  {policy[key] && hint && <small>{hint}</small>}
                </div>
              ))}
            </div>
          </div>
        </>
      )}
      {!policy && error && (
        <p className="dt-pour-issues" role="alert">
          <Icon name="ui/circle-x" size={16} />
          {error}
        </p>
      )}
      {enabled && (
        <details
          className="dt-case-json"
          onToggle={(e) => {
            if (e.currentTarget.open)
              e.currentTarget.querySelector('textarea')?.scrollIntoView({ block: 'nearest' });
          }}
        >
          <summary>
            <span>{t('高级参数 · JSON', 'Advanced parameters · JSON')}</span>
            <small>
              {count} / {board.rows.length}　{t('铜层', 'layers')}
            </small>
          </summary>
          <label>
            {t(
              '覆铜策略 · min_coverage 为 0 到 1 的比例，例如 0.60 表示 60%',
              'Copper pour policy · min_coverage is a fraction, e.g. 0.60 for 60%',
            )}
            <textarea
              aria-invalid={!!error}
              rows={14}
              spellCheck={false}
              aria-label={t('覆铜策略 JSON', 'Copper pour JSON')}
              value={json}
              onChange={(e) => setJson(e.target.value)}
            />
          </label>
          <button onClick={() => setJson(undefined)}>
            {t('重置覆铜预设', 'Reset pour defaults')}
          </button>
        </details>
      )}
    </section>
  );
}
