import { useMemo, useState } from 'react';
import { t } from './i18n';
import { request } from './bridge';
import { Dialog } from './shared';
import { MM, type Doc, type Workspace } from './model';
import './Channels.css';

type Group = {
  group: string;
  count: number;
  source_design_id: string;
  source_name: string;
  source_revision: number;
  x: number;
  y: number;
  dx: number;
  dy: number;
  ports: Record<string, string>;
};
type Draft = Record<'group' | 'count' | 'x' | 'y' | 'dx' | 'dy' | 'source', string>;
type VariantState = { baseline: string[]; active: string; sets: Record<string, string[]> };
type Snapshot = {
  revision: number;
  fingerprint: string;
  replacing?: boolean;
  instances?: { path: string; references: Record<string, string>; ports: Record<string, string> }[];
  diagnostics?: { message: string; code: string }[];
  fitted?: number;
  previous_fitted?: number;
};
type Operation = 'channels' | 'save' | 'apply' | 'delete';
type Review = { action: Operation; parameters: Record<string, unknown>; snapshot: Snapshot };
const initial = { group: 'MIC', count: '4', x: '10', y: '20', dx: '32', dy: '0' };
const fields = [
  ['x', '起始 X (mm)', 'Start X (mm)'],
  ['y', '起始 Y (mm)', 'Start Y (mm)'],
  ['dx', 'X 步距 (mm)', 'Step X (mm)'],
  ['dy', 'Y 步距 (mm)', 'Step Y (mm)'],
] as const;
const sourceKey = (d: Doc) => d.data.design_id ?? d.id;
const defaultPort = (key: string, source?: Doc) =>
  source?.data.objects.some((o) => o.type === 'power' && o.name === key) ? key : key + '_{n}';

function fail(reason: unknown) {
  const msg = String(reason).replace(/^Error: /, '');
  if (document.documentElement.lang !== 'en' || !/[\u3400-\u9fff]/u.test(msg)) return msg;
  if (msg.includes('重叠'))
    return 'A channel would overlap another circuit. Adjust the origin or spacing.';
  if (msg.includes('循环')) return 'This sheet would create a circular reference.';
  if (msg.includes('已锁定')) return 'An affected component is locked.';
  if (msg.includes('端口') || msg.includes('网络'))
    return 'Port mapping or net name conflict. Review the mapped networks.';
  if (msg.includes('位号')) return 'Check the component references and library bindings.';
  if (msg.includes('修订') || msg.includes('预览'))
    return 'The document has changed. Preview again.';
  if (msg.includes('局部修改'))
    return 'An instance was edited in the parent sheet. Undo those edits before refreshing.';
  if (msg.includes('电气')) return 'Fix the schematic ERC errors before applying these channels.';
  return 'Check the sheet, names, dimensions and component bindings.';
}

export default function Channels({
  doc,
  workspace,
  close,
  refresh,
}: {
  doc: Doc;
  workspace: Workspace;
  close: () => void;
  refresh: () => void;
}) {
  const sheets = workspace.documents.filter((d) => d.kind === 'sch' && d.id !== doc.id);
  const groups = (Array.isArray(doc.data.sheet_groups) ? doc.data.sheet_groups : []) as Group[];
  const components = useMemo(
    () => doc.data.objects.filter((o) => o.type === 'component'),
    [doc.data],
  );
  const variants = doc.data.assembly_variants as VariantState | undefined;
  const [tab, setTab] = useState<'channels' | 'variants'>('channels');
  const [draft, setDraft] = useState<Draft>({ ...initial, source: sheets[0]?.id ?? '' });
  const [ports, setPorts] = useState<Record<string, string>>({});
  const [current, setCurrent] = useState(variants?.active ?? '');
  const [name, setName] = useState(current);
  const [omit, setOmit] = useState(
    () => new Set(components.filter((o) => o.dnp === true).map((o) => o.id)),
  );
  const [review, setReview] = useState<Review>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const source = sheets.find((s) => s.id === draft.source);
  const portNames = [
    ...new Set(
      source?.data.objects.filter((o) => o.type === 'port' && o.name).map((o) => o.name!) ?? [],
    ),
  ];
  const currentGroup = groups.find((g) => g.group === draft.group);
  const remove = draft.count === '0' && !!currentGroup;
  const isSheet = tab === 'channels';
  const noChild = !sheets.length && !groups.length;
  const rows = review?.snapshot.instances;
  const deleting = review?.action === 'delete';
  const previewed = review && !deleting && review.action !== 'save';
  const disabled = isSheet
    ? (!remove && !source) || draft.group.trim() === '' || draft.count === ''
    : !components.length;
  const stage = review?.snapshot;
  function invalidate() {
    setError('');
    setNotice('');
    setReview(undefined);
  }
  function chooseVariant(id: string) {
    invalidate();
    setCurrent(id);
    setName(id);
    setOmit(
      new Set(
        id
          ? (variants?.sets[id] ?? [])
          : (variants?.baseline ?? components.filter((c) => c.dnp === true).map((o) => o.id)),
      ),
    );
  }
  function editGroup(g: Group) {
    invalidate();
    const open = sheets.find((d) => sourceKey(d) === g.source_design_id);
    setDraft({
      group: g.group,
      source: open?.id ?? '',
      count: String(g.count),
      x: String(g.x / MM),
      y: String(g.y / MM),
      dx: String(g.dx / MM),
      dy: String(g.dy / MM),
    });
    setPorts(g.ports);
  }
  function change(field: keyof Draft, value: string) {
    invalidate();
    setDraft((d) => ({ ...d, [field]: value }));
    if (field === 'source') setPorts({});
  }
  function parameters(action: Operation): Record<string, unknown> {
    const identity = { document_id: doc.id, expected_revision: doc.revision };
    if (action === 'channels') {
      const amount = Number(draft.count);
      if (!Number.isInteger(amount) || amount < 0 || amount > 64 || (!amount && !remove))
        throw Error(t('请输入 1 至 64 个通道', 'Enter 1–64 channels.'));
      if (remove) return { ...identity, group: draft.group, count: 0 };
      const offsets = Object.fromEntries(
        fields.map(([key]) => {
          const nm = Math.round(Number(draft[key]) * MM);
          if (!draft[key].trim() || !Number.isSafeInteger(nm))
            throw Error(t('请输入有效的毫米数', 'Enter valid dimensions in mm.'));
          return [key, nm];
        }),
      );
      return {
        ...identity,
        ...offsets,
        source_id: draft.source,
        group: draft.group,
        count: amount,
        ports: Object.fromEntries(
          portNames.map((k) => [k, Object.hasOwn(ports, k) ? ports[k] : defaultPort(k, source)]),
        ),
      };
    }
    if (action === 'delete') return { ...identity, action, name: current };
    if (!name.trim()) {
      const baseline = new Set(
        variants?.baseline ?? components.filter((c) => c.dnp === true).map((c) => c.id),
      );
      if (
        action === 'save' ||
        current ||
        components.some((c) => baseline.has(c.id) !== omit.has(c.id))
      )
        throw Error(t('请为修改后的装配命名', 'Name the modified assembly first.'));
      return { ...identity, action, name: '' };
    }
    return {
      ...identity,
      action,
      name: name.trim(),
      dnp: components.filter((c) => omit.has(c.id)).map((c) => c.name),
    };
  }
  async function preview(action: Operation) {
    invalidate();
    setBusy(true);
    try {
      const p = parameters(action);
      const snapshot = await request<Snapshot>(
        action === 'channels' ? 'sheet.channels' : 'sheet.variants',
        { ...p, preview: true },
      );
      setReview({ action, parameters: p, snapshot });
    } catch (e) {
      setError(fail(e));
    } finally {
      setBusy(false);
    }
  }
  async function apply() {
    if (!review) return;
    setBusy(true);
    setError('');
    try {
      const result = await request<Snapshot>(
        review.action === 'channels' ? 'sheet.channels' : 'sheet.variants',
        {
          ...review.parameters,
          preview: false,
          expected_revision: review.snapshot.revision,
          expected_fingerprint: review.snapshot.fingerprint,
        },
      );
      await refresh();
      if (review.action === 'save') {
        invalidate();
        setCurrent(name.trim());
        setName(name.trim());
        setNotice(t('变体已保存', 'Variant saved'));
      } else if (review.action === 'delete') {
        const next = result as unknown as VariantState;
        const active = next.active;
        const refs = new Set(active ? next.sets[active] : next.baseline);
        invalidate();
        setCurrent(active);
        setName(active);
        setOmit(new Set(components.filter((c) => refs.has(c.name ?? '')).map((c) => c.id)));
        setNotice(t('变体已删除', 'Variant deleted'));
      } else close();
    } catch (e) {
      setError(fail(e));
      setReview(undefined);
    } finally {
      setBusy(false);
    }
  }
  const parts = components.length;
  const omitted = components.filter((c) => omit.has(c.id)).length;
  const delta = (stage?.fitted ?? 0) - (stage?.previous_fitted ?? 0);
  const confirmation = deleting || review?.action === 'save';
  return (
    <Dialog
      wide
      title={t('层次与变体', 'Channels and variants')}
      close={() => {
        if (!busy) close();
      }}
    >
      <div className="wb-channels">
        <div className="channels-crumb">
          {t('设计', 'Design')}　 /　 {t('层次与变体', 'Channels and variants')}　 ·　 {doc.name}
        </div>
        <fieldset disabled={busy}>
          {!confirmation && (
            <nav aria-label={t('编辑模式', 'Editing mode')}>
              <button
                aria-pressed={isSheet}
                onClick={() => {
                  invalidate();
                  setTab('channels');
                }}
              >
                {t('层次通道', 'Sheet channels')}
              </button>
              <button
                aria-pressed={!isSheet}
                onClick={() => {
                  invalidate();
                  setTab('variants');
                }}
              >
                {t('装配变体', 'Assembly variants')}
              </button>
            </nav>
          )}
          {confirmation ? (
            <div className="channels-confirm">
              <b>
                {t('装配变体', 'Assembly variants')}　/　{String(review.parameters.name)}
              </b>
              <p>
                {deleting
                  ? current === variants?.active
                    ? t(
                        '删除当前变体并恢复基础装配？',
                        'Delete the active variant and restore the base assembly?',
                      )
                    : t('删除这个变体？', 'Delete this variant?')
                  : t(
                      '确认保存装配变体？同名变体将更新。',
                      'Save this assembly? An existing variant with this name will be updated.',
                    )}
              </p>
              <p>
                {t('装配', 'Fitted')} {stage?.previous_fitted} → {stage?.fitted}
              </p>
            </div>
          ) : isSheet ? (
            noChild ? (
              <p className="channels-empty">
                {t(
                  '请打开另一张原理图，复用其中的电路。',
                  'Open a second schematic to reuse its circuit.',
                )}
              </p>
            ) : (
              <div className="channels-grid">
                <div className="channels-fields">
                  <label className="channels-full">
                    {t('子原理图', 'Child sheet')}
                    <select value={draft.source} onChange={(e) => change('source', e.target.value)}>
                      {!source && (
                        <option value="">
                          {t('请先打开子原理图', 'Open the child sheet first')}
                        </option>
                      )}
                      {sheets.map((s) => (
                        <option value={s.id} key={s.id}>
                          {s.name}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label>
                    {t('实例组名', 'Instance group')}
                    <input value={draft.group} onChange={(e) => change('group', e.target.value)} />
                  </label>
                  <label>
                    {t('通道数', 'Channels')}
                    <input
                      type="number"
                      min={currentGroup ? 0 : 1}
                      max={64}
                      value={draft.count}
                      onChange={(e) => change('count', e.target.value)}
                    />
                  </label>
                  {fields.map(([key, zh, en]) => (
                    <label key={key}>
                      {t(zh, en)}
                      <input
                        type="number"
                        step="any"
                        value={draft[key]}
                        onChange={(e) => change(key, e.target.value)}
                      />
                    </label>
                  ))}
                  {!!groups.length && (
                    <div className="channels-full channels-existing">
                      {groups.map((g) => (
                        <button key={g.group} onClick={() => editGroup(g)}>
                          {g.group} × {g.count} · {g.source_name} r{g.source_revision}
                        </button>
                      ))}
                      {currentGroup && (
                        <small>
                          {t(
                            '预览同名组更新，通道数设为 0 移除',
                            'Preview updates to this group. Set the count to 0 to remove it.',
                          )}
                        </small>
                      )}
                    </div>
                  )}
                </div>
                <div className="channels-map">
                  <h3>{t('端口映射', 'Port mapping')}</h3>
                  {!portNames.length && (
                    <p>
                      {t(
                        '无信号端口。电源同名共用，内部标签按通道隔离。',
                        'No signal ports. Power is shared by name and internal labels stay local.',
                      )}
                    </p>
                  )}
                  {portNames.map((k) => (
                    <label key={k}>
                      {k}
                      <input
                        aria-label={k}
                        value={Object.hasOwn(ports, k) ? ports[k] : defaultPort(k, source)}
                        onChange={(e) => {
                          invalidate();
                          setPorts({ ...ports, [k]: e.target.value });
                        }}
                      />
                    </label>
                  ))}
                  <h3>
                    {t('通道预览', 'Channel preview')}{' '}
                    {rows && (
                      <>
                        {' '}
                        · {rows.length} {t('实例', 'instances')}
                      </>
                    )}
                  </h3>
                  {!rows ? (
                    <p>
                      {t(
                        '{n} 代入通道序号，固定名称会连接到同一网络。',
                        'Use {n} for the channel index. A fixed name shares one net.',
                      )}
                    </p>
                  ) : (
                    rows.map((r) => (
                      <div className="channels-instance" key={r.path}>
                        <b>└　{r.path}</b>
                        <span>{Object.values(r.references).join('　')}</span>
                        <span>{Object.values(r.ports).join(' · ')}</span>
                      </div>
                    ))
                  )}
                  {!!stage?.diagnostics?.length && (
                    <details>
                      <summary>
                        {t('电气提示', 'ERC notices')} · {stage.diagnostics.length}
                      </summary>
                      {stage.diagnostics.map((d, i) => (
                        <div key={i}>{t(d.message, d.code)}</div>
                      ))}
                    </details>
                  )}
                </div>
              </div>
            )
          ) : (
            <>
              <div className="channels-variants">
                <label>
                  {t('当前变体', 'Current variant')}
                  <select value={current} onChange={(e) => chooseVariant(e.target.value)}>
                    <option value="">{t('基础装配', 'Base assembly')}</option>
                    {Object.keys(variants?.sets ?? {}).map((k) => (
                      <option key={k}>{k}</option>
                    ))}
                  </select>
                </label>
                <label>
                  {t('变体名称', 'Variant name')}
                  <input
                    value={name}
                    placeholder={t('输入名称', 'Enter name')}
                    onChange={(e) => {
                      invalidate();
                      setName(e.target.value);
                    }}
                  />
                </label>
                <button disabled={!name.trim() || !parts} onClick={() => preview('save')}>
                  {t('保存变体', 'Save variant')}
                </button>
                <button disabled={!current} onClick={() => preview('delete')}>
                  {t('删除变体', 'Delete variant')}
                </button>
              </div>
              <h3>
                {t('装配清单', 'Assembly list')}　 ·　 {parts} {t('个器件', 'parts')}　 /　{' '}
                {t('装配', 'Fitted')} {parts - omitted}　 /　 {t('不装', 'DNP')} {omitted}
              </h3>
              <div className="channels-list">
                {components.map((c) => (
                  <label key={c.id} className={omit.has(c.id) ? 'off' : ''}>
                    <span>
                      {c.name}　 ·　 {String(c.value ?? '')}{' '}
                      {c.channel_path ? ' · ' + String(c.channel_path) : ''}
                    </span>
                    <span>
                      <input
                        type="checkbox"
                        aria-label={c.name}
                        checked={omit.has(c.id)}
                        onChange={(e) => {
                          invalidate();
                          const next = new Set(omit);
                          if (e.target.checked) next.add(c.id);
                          else next.delete(c.id);
                          setOmit(next);
                        }}
                      />
                      {omit.has(c.id) ? t('不装', 'DNP') : t('装配', 'Fitted')}
                    </span>
                  </label>
                ))}
              </div>
            </>
          )}
        </fieldset>
      </div>
      <footer className="channels-footer">
        <span
          role={error ? 'alert' : 'status'}
          className={error || deleting || (remove && isSheet) ? 'caution' : ''}
        >
          {error ||
            notice ||
            (deleting
              ? t('请核对装配清单', 'Review changes')
              : stage && !isSheet
                ? 'BOM　' + (delta > 0 ? '+' : '') + delta + '　' + t('件', 'parts')
                : remove && isSheet
                  ? t('移除此组及其全部实例', 'Remove this group and all its instances')
                  : rows
                    ? stage?.replacing
                      ? t('预览将更新已有通道', 'Existing instances will be refreshed')
                      : t('预览已生成，父图未修改', 'Preview ready. Parent unchanged.')
                    : isSheet
                      ? t('父图未修改', 'Parent unchanged')
                      : t(
                          '不装保留焊盘，更新已有板图需执行 ECO',
                          'DNP retains pads. Sync an existing board via ECO.',
                        ))}
        </span>
        {confirmation ? (
          <>
            <button disabled={busy} onClick={invalidate}>
              {t('取消', 'Cancel')}
            </button>
            <button className="primary" disabled={busy} onClick={apply}>
              {deleting ? t('删除', 'Delete') : t('保存', 'Save')}
            </button>
          </>
        ) : (
          <>
            {noChild && isSheet && (
              <button disabled={busy} onClick={close}>
                {t('关闭', 'Close')}
              </button>
            )}
            <button
              disabled={disabled || busy}
              onClick={() => preview(isSheet ? 'channels' : 'apply')}
            >
              {t('预览', 'Preview')}
            </button>
            {!(noChild && isSheet) && (
              <button className="primary" disabled={!previewed || busy} onClick={apply}>
                {isSheet ? t('应用到父图', 'Apply to parent') : t('应用变体', 'Apply variant')}
              </button>
            )}
          </>
        )}
      </footer>
    </Dialog>
  );
}
