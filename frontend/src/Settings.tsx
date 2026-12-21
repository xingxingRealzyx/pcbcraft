import { desktopState } from './bridge';
import { useEffect, useState } from 'react';
import { Dialog, Icon } from './shared';
import { boardLayers, type Doc } from './model';
import type { useBoardView } from './boardView';
import { actions, validKey, defaults, type Preferences, type Shortcut } from './preferences';
import { t } from './i18n';

const sections = {
  appearance: ['外观与语言', 'Appearance', 'ui/sliders-horizontal'],
  layout: ['工作空间', 'Workspace', 'ui/panels-top-left'],
  keys: ['快捷键', 'Shortcuts', 'ui/grid-2x2'],
  units: ['单位与保存', 'Units & saving', 'ui/ruler'],
  display: ['显示与渲染', 'Rendering', 'ui/layers'],
  routing: ['交互与拖动', 'Routing & drag', 'ui/route'],
  board: ['板图与规则', 'Board & rules', 'ui/circuit-board'],
  simulation: ['仿真工况', 'Simulation', 'ui/zap'],
};
export type SettingsPage = keyof typeof sections;
type Props = {
  page: SettingsPage;
  prefs: Preferences;
  update: (p: Partial<Preferences>) => void;
  temporary: boolean;
  doc?: Doc;
  view: ReturnType<typeof useBoardView>;
  jump: (target: string) => void;
  close: () => void;
};
const keys = Object.keys(actions) as Shortcut[];
const entries = Object.keys(sections) as SettingsPage[];
export default function Settings({
  page,
  prefs,
  update,
  temporary,
  doc,
  view,
  jump,
  close,
}: Props) {
  const [active, select] = useState(page);
  const [keysDraft, editKeys] = useState(prefs.keys);
  const [draft, edit] = useState({
    routeMode: view.routeMode,
    dragMode: view.dragMode,
    routeStyle: view.routeStyle,
  });
  const [confirm, ask] = useState<(() => void) | null>(null);

  const conflict = keys.find(
    (k) =>
      !validKey(keysDraft[k], k) ||
      keys.some((other) => other !== k && keysDraft[other] === keysDraft[k]),
  );
  const dirty =
    active === 'keys'
      ? keys.some((k) => keysDraft[k] !== prefs.keys[k])
      : active === 'routing' &&
        (draft.dragMode !== view.dragMode ||
          draft.routeMode !== view.routeMode ||
          draft.routeStyle !== view.routeStyle);
  useEffect(() => {
    desktopState('preferences', dirty);
    return () => desktopState('preferences', false);
  }, [dirty]);
  const leave = (next: () => void) => (dirty ? ask(() => next) : next());
  const apply = () => {
    if (active === 'keys' && !conflict) update({ keys: keysDraft });
    if (active === 'routing') {
      view.setDragMode(draft.dragMode);
      view.setRouteMode(draft.routeMode);
      view.setRouteStyle(draft.routeStyle);
    }
  };
  const pcb = doc?.kind === 'pcb',
    native = pcb && !doc?.data.imported_kicad;
  const links = (items: string[][]) => (
    <div className="setting-links">
      {items.map(([id, title, en]) => (
        <button
          key={id}
          disabled={!native || (doc?.read_only && !id.startsWith('sim:'))}
          onClick={() => jump(id)}
        >
          {t(title, en)}
          <Icon name="ui/chevron-right" />
        </button>
      ))}
    </div>
  );
  return (
    <Dialog wide title={t('设置中心')} close={() => (confirm ? ask(null) : leave(close))}>
      <div className="wb-settings">
        <nav>
          {entries.map((k, i) => (
            <div key={k}>
              {i === 0 && <small>{t('本机偏好', 'This device')}</small>}
              {i === 4 && <small>{t('当前文档', 'Current document')}</small>}
              <button
                className={k === active ? 'chosen' : ''}
                aria-current={k === active ? 'page' : undefined}
                onClick={() => k !== active && leave(() => select(k))}
              >
                <Icon name={sections[k][2]} />
                {t(sections[k][0], sections[k][1])}
              </button>
            </div>
          ))}
        </nav>
        <section key={active}>
          <h1>{t(sections[active][0], sections[active][1])}</h1>
          <p>
            {entries.indexOf(active) < 4
              ? t(
                  '偏好保存在本机，适用于所有工程。',
                  'Preferences apply to all projects on this device.',
                )
              : pcb
                ? doc.name + ' · R' + doc.revision
                : t('打开 PCB 后可编辑此页。', 'Open a PCB to edit these preferences.')}
          </p>
          {active === 'appearance' && (
            <>
              <h3>{t('外观', 'Theme')}</h3>
              <div className="theme-cards">
                {(['light', 'dark', 'system'] as const).map((theme, i) => (
                  <button
                    key={theme}
                    aria-pressed={prefs.theme === theme}
                    onClick={() => update({ theme })}
                  >
                    <span className={'theme-mini ' + theme}>
                      <i />
                      <i />
                      <i />
                    </span>
                    <b>{[t('浅色', 'Light'), t('深色', 'Dark'), t('跟随系统', 'System')][i]}</b>
                    {prefs.theme === theme && <Icon name="ui/circle-check" />}
                  </button>
                ))}
              </div>
              <h3>{t('界面语言', 'Language')}</h3>
              <div className="wb-segments">
                {(['zh', 'en'] as const).map((lang) => (
                  <button
                    key={lang}
                    aria-pressed={prefs.language === lang}
                    lang={lang}
                    onClick={() => update({ language: lang })}
                  >
                    {lang === 'zh' ? '简体中文' : 'English'}
                  </button>
                ))}
              </div>
              <p>
                {t(
                  '位号、网络、工程数据和单位保持原样。',
                  'Reference designators, nets, project data and units stay unchanged.',
                )}
              </p>
            </>
          )}
          {active === 'layout' && (
            <>
              <h3>{t('面板布局', 'Panel layout')}</h3>
              <div className="theme-cards">
                {(['design', 'review', 'focus'] as const).map((layout, i) => (
                  <button
                    key={layout}
                    aria-pressed={prefs.layout === layout}
                    onClick={() => update({ layout })}
                  >
                    <span className={'theme-mini ' + layout}>
                      <i />
                      <i />
                      <i />
                    </span>
                    {[t('设计', 'Design'), t('复核', 'Review'), t('专注', 'Focus')][i]}
                  </button>
                ))}
              </div>
              <h3>{t('界面密度', 'Density')}</h3>
              <div className="wb-segments">
                <button
                  aria-pressed={prefs.density === 'normal'}
                  onClick={() => update({ density: 'normal' })}
                >
                  {t('标准', 'Standard')}
                </button>
                <button
                  aria-pressed={prefs.density === 'compact'}
                  onClick={() => update({ density: 'compact' })}
                >
                  {t('紧凑', 'Compact')}
                </button>
              </div>
              <p>
                {t(
                  '窄窗口中面板悬浮在画布上方，可从顶栏独立收放。',
                  'In narrow windows the side panels float over the canvas. Toggle them in the toolbar.',
                )}
              </p>
            </>
          )}
          {active === 'keys' && (
            <>
              {keys.map((k) => (
                <label key={k}>
                  {t(actions[k])}
                  <input
                    aria-label={t(actions[k])}
                    className="shortcut"
                    maxLength={1}
                    value={keysDraft[k].toUpperCase()}
                    onFocus={(e) => e.target.select()}
                    onChange={(e) =>
                      editKeys({ ...keysDraft, [k]: e.target.value.trim().toLowerCase() })
                    }
                  />
                </label>
              ))}
              {conflict && (
                <p role="alert">
                  {t('快捷键冲突或不可用', 'Shortcut conflict or invalid key')} ·{' '}
                  {t(actions[conflict])} ·{' '}
                  {t(
                    '使用不同字母。R 旋转，L 锁宽，V 选择或换层。',
                    'Use unique letters. R rotates, L locks width and V selects or changes layer.',
                  )}
                </p>
              )}
              <button onClick={() => editKeys(defaults.keys)}>
                {t('恢复默认快捷键', 'Reset shortcuts')}
              </button>
            </>
          )}
          {active === 'units' && (
            <>
              <h3>{t('属性与坐标单位', 'Inspector and cursor units')}</h3>
              <div className="wb-segments">
                {(['mm', 'mil'] as const).map((unit) => (
                  <button
                    key={unit}
                    aria-pressed={unit === prefs.unit}
                    onClick={() => update({ unit })}
                  >
                    {unit}
                  </button>
                ))}
              </div>
              <p>
                {t(
                  '数值可以带 mm 或 mil 后缀。规则与仿真表单按字段标注的单位输入。',
                  'Use mm or mil suffixes. Rules and simulation fields use the units shown on each field.',
                )}
              </p>
              <label>
                {t('本机自动恢复快照', 'Local recovery snapshots')}
                <input
                  type="checkbox"
                  checked={prefs.snapshots}
                  onChange={(e) => update({ snapshots: e.target.checked })}
                />
              </label>
              <label>
                {t('快照间隔', 'Snapshot interval')}
                <select
                  value={prefs.interval}
                  disabled={!prefs.snapshots}
                  onChange={(e) => update({ interval: Number(e.target.value) })}
                >
                  {[30, 60, 180, 300].map((v) => (
                    <option value={v} key={v}>
                      {v} s
                    </option>
                  ))}
                </select>
              </label>
              <p>
                {t(
                  '在本机保留最近 12 份未保存的原生原理图和 PCB 快照，含嵌入模型。不会覆盖文件。',
                  'Keeps up to 12 snapshots of unsaved native sheets and PCBs, including embedded models. Files are untouched.',
                )}
              </p>
              <button onClick={() => jump('recovery')}>{t('恢复中心', 'Recovery')}</button>
            </>
          )}
          {pcb && active === 'display' && (
            <>
              <label>
                {t('绘制后端', 'Renderer')}
                <select
                  value={view.graphicsMode}
                  onChange={(e) => view.setGraphicsMode(e.target.value as typeof view.graphicsMode)}
                >
                  <option value="auto">{t('自动', 'Automatic')}</option>
                  <option value="webgl2">WebGL2</option>
                  <option value="canvas2d">Canvas 2D</option>
                </select>
              </label>
              <label>
                {t('显示飞线', 'Show airwires')}
                <input
                  type="checkbox"
                  checked={view.showAirwires}
                  onChange={(e) => view.setShowAirwires(e.target.checked)}
                />
              </label>
              <h3>{t('图层可见性', 'Layer visibility')}</h3>
              {boardLayers(doc).map((l) => {
                const n = typeof l === 'string' ? l : l.name;
                return (
                  <label key={n}>
                    {n}
                    <input
                      type="checkbox"
                      checked={!view.hidden.has(n)}
                      onChange={() => view.toggleLayer(n)}
                    />
                  </label>
                );
              })}
            </>
          )}
          {pcb && active === 'routing' && (
            <>
              <label>
                {t('布线模式', 'Route mode')}
                <select
                  value={draft.routeMode}
                  onChange={(e) =>
                    edit({ ...draft, routeMode: e.target.value as typeof draft.routeMode })
                  }
                >
                  <option value="direct">{t('直连', 'Direct')}</option>
                  <option value="walkaround">{t('绕障', 'Walk around')}</option>
                  <option value="shove">{t('推挤', 'Shove')}</option>
                </select>
              </label>
              <label>
                {t('布线角度', 'Bends')}
                <select
                  value={draft.routeStyle}
                  onChange={(e) =>
                    edit({ ...draft, routeStyle: e.target.value as typeof draft.routeStyle })
                  }
                >
                  <option value="45">45°</option>
                  <option value="orthogonal">90°</option>
                </select>
              </label>
              <label>
                {t('拖动已有走线', 'Drag existing traces')}
                <select
                  value={draft.dragMode}
                  onChange={(e) =>
                    edit({ ...draft, dragMode: e.target.value as typeof draft.dragMode })
                  }
                >
                  <option value="shove">{t('推挤', 'Shove')}</option>
                  <option value="direct">{t('直接移动', 'Direct move')}</option>
                </select>
              </label>
              <button disabled={!native} onClick={() => leave(() => jump('widths'))}>
                {t('线宽与缩颈', 'Width and neck-down')}
              </button>
            </>
          )}
          {pcb && active === 'board' && (
            <>
              <button disabled={doc.read_only} onClick={() => jump('grid')}>
                {t('栅格设置', 'Grid')}
              </button>
              {links([
                ['eng:outline', '板框与厚度', 'Outline & thickness'],
                ['eng:analysis', '叠层与阻抗', 'Stackup & impedance'],
                ['rules', '设计规则', 'Design rules'],
                ['widths', '线宽与缩颈', 'Trace widths'],
                ['classes', '网络类', 'Net classes'],
              ])}
            </>
          )}
          {pcb &&
            active === 'simulation' &&
            links([
              ['sim:model', '求解与模型', 'Solver & models'],
              ['sim:heat', '热源与边界', 'Thermal boundaries'],
              ['sim:loads', '供电与负载', 'Power & loads'],
              ['sim:signal', '信号与磁场', 'Signals & fields'],
            ])}
          {pcb && !native && ['simulation', 'board', 'routing'].includes(active) && (
            <p>{t('部分设置仅用于原生 PCB。', 'Some settings require a native PCB.')}</p>
          )}
          {temporary && (
            <p role="alert">
              {t(
                '本机存储不可用，本次设置仅在当前窗口有效。',
                'Storage unavailable. These settings are temporary.',
              )}
            </p>
          )}
        </section>
      </div>
      <footer>
        <span>
          {dirty ? t('未应用更改', 'Unapplied changes') : t('设置已生效', 'Settings active')}
        </span>
        <button onClick={() => leave(close)}>{t('关闭', 'Close')}</button>
        {dirty && (
          <button className="primary" onClick={apply} disabled={!!conflict}>
            {t('应用', 'Apply')}
          </button>
        )}
      </footer>
      {confirm && (
        <Dialog title={t('保留未应用的更改？')} close={() => ask(null)}>
          <div className="dialog-body">
            {t(
              '当前设置尚未应用。可以继续编辑或选择如何离开。',
              'Your changes are pending. Continue editing or choose how to leave.',
            )}
          </div>
          <footer>
            <button onClick={() => ask(null)}>{t('继续编辑', 'Keep editing')}</button>
            <button
              onClick={() => {
                editKeys(prefs.keys);
                edit({
                  routeMode: view.routeMode,
                  routeStyle: view.routeStyle,
                  dragMode: view.dragMode,
                });
                ask(null);
                confirm();
              }}
            >
              {t('放弃更改', 'Discard')}
            </button>
            <button
              disabled={!!conflict}
              className="primary"
              onClick={() => {
                apply();
                ask(null);
                confirm();
              }}
            >
              {t('应用并离开', 'Apply and leave')}
            </button>
          </footer>
        </Dialog>
      )}
    </Dialog>
  );
}
