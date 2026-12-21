import { useState } from 'react';
import { t } from './i18n';
import type { Doc } from './model';
import { Dialog, Icon } from './shared';
import { actions as shortcuts, type Preferences, type Shortcut } from './preferences';

// Each entry opens a real workbench tool. A guide step never writes to a document.
export function TaskGuide({
  doc,
  prefs,
  close,
  jump,
}: {
  doc?: Doc;
  prefs: Preferences;
  close: () => void;
  jump: (page: string) => void;
}) {
  const [page, choose] = useState('workflows');
  const sections = [
    ['workflows', t('任务路径', 'Workflows'), 'ui/workflow'],
    ['map', t('设置导航', 'Settings map'), 'ui/folder-tree'],
    ['kit', t('设计系统', 'Design system'), 'ui/grid-2x2'],
  ];
  const pcb = doc?.kind === 'pcb',
    native = pcb && !doc?.data.imported_kicad,
    sheet = doc?.kind === 'sch';
  const actions = [
    [
      t('工程与原理图', 'Project & schematic'),
      [
        ['template', t('创建工程', 'Create project')],
        ['project', t('图纸与引脚联动', 'Sheets and pins')],
        ['parts', t('选择器件', 'Choose parts')],
        ['erc', t('电气规则检查', 'Check electrical rules')],
        ['simulation', t('原理图电路仿真', 'Schematic simulation')],
        ['pcb', t('更新至 PCB', 'Update PCB')],
      ],
    ],
    [
      t('板图与布线', 'Layout & routing'),
      [
        ['eng:outline', t('板框与厚度', 'Outline & thickness')],
        ['eng:analysis', t('叠层与阻抗', 'Stackup')],
        ['classes', t('网络类', 'Net classes')],
        ['widthSource', t('线宽来源', 'Width source')],
        ['eng:route_pair', t('差分对', 'Differential pair')],
        ['eng:tune', t('蛇形调长', 'Length tuning')],
        ['eng:pour', t('覆铜', 'Pour')],
        ['eng:stitch', t('缝合过孔', 'Stitching vias')],
      ],
    ],
    [
      t('规则与复核', 'Rules & review'),
      [
        ['rule:resolve', t('生效规则', 'Effective rules')],
        ['widths', t('线宽连续性', 'Width continuity')],
        ['widthReview', t('试算与复核', 'Preflight and review')],
        ['connections', t('连通性', 'Connectivity')],
        ['validate', t('检查文档', 'Validate')],
      ],
    ],
    [
      t('仿真与优化', 'Simulation & optimization'),
      [
        ['sim:loads', t('供电与负载', 'Power and loads')],
        ['sim:signal', t('信号与磁场', 'Signals and fields')],
        ['sim:heat', t('热源与边界', 'Thermal inputs')],
        ['sim:gaps', t('覆盖缺项', 'Coverage gaps')],
        ['sim:compare', t('工况对比', 'Compare cases')],
        ['sim:power', t('供电优化', 'Optimize power')],
      ],
    ],
    [
      t('制造与交付', 'Fabrication & release'),
      [
        ['3d', t('三维装配', '3D assembly')],
        ['fab:mask', t('阻焊与丝印', 'Mask and legend')],
        ['fab:gerber', t('铜层与板框', 'Copper and outline')],
        ['fab:drill', t('钻孔与槽孔', 'Drills and slots')],
        ['fab:paste', t('钢网开口', 'Paste')],
        ['fab:position', t('贴装坐标', 'Placement')],
        ['fab:release', t('交付清单', 'Release package')],
      ],
    ],
  ] as const;
  const settings = [
    [
      t('本机偏好', 'This device'),
      [
        ['settings:appearance', t('外观与语言')],
        ['settings:layout', t('工作空间')],
        ['settings:keys', t('快捷键')],
        ['settings:units', t('单位与保存')],
        ['recovery', t('恢复中心')],
      ],
    ],
    [
      t('当前文档', 'Current document'),
      [
        ['settings:display', t('显示与渲染')],
        ['settings:routing', t('交互与拖动')],
        ['settings:board', t('板图与规则')],
        ['settings:simulation', t('仿真工况')],
      ],
    ],
  ] as const;
  function enabled(key: string) {
    if (key.startsWith('settings:') || ['template', 'project', 'recovery'].includes(key))
      return true;
    if (key === 'validate') return !!doc;
    if (key === 'simulation') return sheet && !doc.data.imported_kicad;
    if (['parts', 'erc', 'pcb'].includes(key)) return sheet && (!doc.read_only || key !== 'parts');
    if (['connections', '3d'].includes(key)) return pcb;
    return native && (!doc.read_only || key.startsWith('sim:') || key.startsWith('fab:'));
  }
  return (
    <Dialog wide title={t('工作台指南', 'Workbench guide')} close={close}>
      <div className="wb-settings wb-guide">
        <nav>
          {sections.map(([id, title, icon]) => (
            <button key={id} className={page === id ? 'chosen' : ''} onClick={() => choose(id)}>
              <Icon name={icon} />
              {title}
            </button>
          ))}
        </nav>
        <section>
          <h1>{sections.find((s) => s[0] === page)?.[1]}</h1>
          {page === 'kit' ? (
            <>
              <p>
                {t(
                  '颜色与控件随当前主题实时更新。',
                  'Colors and controls follow the current theme.',
                )}
              </p>
              <div className="wb-palette">
                {[
                  ['ink', t('主要文字', 'Heading')],
                  ['text', t('正文', 'Body')],
                  ['blue', t('操作', 'Action')],
                  ['good', t('通过', 'Passed')],
                  ['warn', t('警告', 'Warning')],
                  ['danger', t('错误', 'Error')],
                ].map(([token, name]) => (
                  <span key={token}>
                    <i style={{ background: 'var(--' + token + ')' }} />
                    {name}
                  </span>
                ))}
              </div>
              <h3>{t('编辑器快捷键', 'Editor shortcuts')}</h3>
              <table>
                <tbody>
                  {Object.entries(prefs.keys).map(([key, value]) => (
                    <tr key={key}>
                      <td>{t(shortcuts[key as Shortcut])}</td>
                      <td>
                        <kbd>{value.toUpperCase()}</kbd>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <div className="action-row">
                <button onClick={() => jump('settings:keys')}>{t('快捷键')}</button>
                <button className="primary" onClick={() => jump('settings:appearance')}>
                  {t('外观与语言')}
                </button>
              </div>
            </>
          ) : (
            <>
              <p>
                {doc?.name || t('本地工作区')} ·{' '}
                {t(
                  '打开对应类型的文档后可使用相关工具。',
                  'Tools are enabled for compatible documents.',
                )}
              </p>
              {(page === 'map' ? settings : actions).map(([title, items]) => (
                <section key={title}>
                  <h3>{title}</h3>
                  <div className="action-row">
                    {items.map(([key, label]) => (
                      <button key={key} disabled={!enabled(key)} onClick={() => jump(key)}>
                        {label}
                        <Icon name="ui/chevron-right" size={13} />
                      </button>
                    ))}
                  </div>
                </section>
              ))}
            </>
          )}
        </section>
      </div>
    </Dialog>
  );
}
