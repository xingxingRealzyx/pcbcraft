# PCBCraft 工作台实现与验收

[设计索引](Workbench.md) · [颜色与布局参数](Workbench.tokens.json)

从「帮助 → 工作台指南」进入任务页，或按 Ctrl / ⌘ + Shift + P 搜索命令与对象。工具随当前文档启用。

## 多图纸设计与工程交付

| 入口与稿件 | 操作与验收 |
| --- | --- |
| [设计 → 应用设计](PCBCraft-Applications.figcraft) | 原理图中选择器件库方案、打开文件或粘贴 JSON，核对工况、端口、公式、器件及依据。只有与当前库签核方案一致的文件才可应用。缺件和过期预览不能写入。转 PCB 后核对布局、参考与自动试布、未连通拦截和实测结果。提取候选只生成本地草稿，须由器件库维护者复核发布并同步后才可应用。中英文、浅深色与窄窗回归见 [application-design.test.mjs](../../frontend/scripts/application-design.test.mjs) |
| [差分对 → 换层绕障](PCBCraft-PairTransitions.figcraft) | 在交错障碍间以每网 2 次试算，失败时保留原板。改选 4 次后检查层序、金色过孔和试算结果。变更上限使预览失效，重新试算并应用后可一次撤销 |
| [设计规则 → 差分与回流 → 测量明细](PCBCraft-EndpointPaths.figcraft) | 多端网络手选两组收发端，检查孔深、线长差、分支和估算时延。切换端点应清除前次结果。未设限值时不显示达标 |
| [原理图电路仿真 → 外部模型预检](PCBCraft-ModelCompatibility.figcraft) | 选择器件和 UTF-8 文件。核对摘要、端口、物理行号及结构诊断。切换入口或位号使旧结果失效。模型覆盖、工程和库保持原样 |
| [设计 → 层次与变体](PCBCraft-Channels.figcraft) | 选源图、映射通道、刷新和撤销。切换装配变体后检查 BOM 与 ECO。用英文深色窄窗复验删除确认 |
| [设计 → 板框、覆铜与布线](PCBCraft-RoutingPro.figcraft) | 检查成对换层、通孔尺寸和封死通道时的阻断。连续改调长目标并移动折返位置，旧预览失效 |
| [原理图电路仿真 → 检查器件模型](PCBCraft-ModelReview.figcraft) | 逐件定位需复核项，核对标称值、端口顺序和装配状态。检查后改选位号，原结果应清除 |
| [设计 → 版本对比](PCBCraft-ProjectReview.figcraft) | 查看单图与打开工程范围。编辑备注、导出、导入、检查过期报告及关闭提示。在 940 × 630 窗口检查属性表滚动与备注框 |
| [整板 3D → 疑似干涉](PCBCraft-Review.figcraft) | 检查缺失模型、网格相交、包含与包围盒误报，点选时同时框选两个实例 |
| [设计 → 拼板与制造图](PCBCraft-Panelize.figcraft) | 预检、检查 DFM 阻断、变更工艺与工艺边尺寸，核对重新预检后导出的 SVG、Gerber 和钻孔 |

在前端依赖与 Chromium 就绪后，运行 `npm --prefix frontend run test:ui`。具体操作见[工程评审](../engineering-review.md)。

## 设计需求与 AI 任务

- **新建工程**　打开「设计需求」，逐项填写功能、机械、电气、制造、成本、环境、外观和验收。每项可选未提供、无限制、偏好或硬约束。裸板预算需同时填写数量、整批总价和币种。检查需求后返回模板，核对初始板框、厚度与铜层数。硬性层数会锁定模板中的选择。
- **AI 设计任务**　任务继承工程需求。修改只影响任务草稿，保留工程原始记录。已保存板图按文件路径和设计标识在本机恢复草稿，工程需求变更后重新读取。未保存板图仅在当前会话内恢复。旧工程未启用需求时沿用原有任务设置。
- **确认与导入导出**　可导入单独的 [JSON 需求文件](../examples/design-brief.json)或包含需求的计划。导入后按草稿处理。检查后仍有未提供项时按提示逐项补充。只有用户点击「确认需求」才确认当前内容，编辑后须重新确认。设置和验收页都能导出需求。
- **试算与验收**　未确认的需求可以试算。采纳之前需结束试算，确认需求并重建任务。验收页按所选原板或候选显示目标、实测、约束级别及结果。报价和文字说明留待复核。硬性压降或温度要求缺少对应仿真值时显示未通过。

在 `frontend` 运行 `node --test --test-name-pattern='^AI 设计' scripts/native-engineering.test.mjs`，通过浏览器连接 Rust 设计会话，覆盖工程继承、草稿恢复、确认失效、文件往返、预算完整性、紧凑英文深色布局和原板验收。

### 信号完整性与接收端验收

- **读数与动作**　过冲和偏斜仍显示原始数值、目标与上限。驱动参数为估算或参考路径依据不足时，单凭过冲超限仅提示复核。驱动和路径有依据且已明确上限时，单独的过冲超限建议试算优化。两种警告都不计入已达标的工况。
- **验收依据**　在原板或候选的验收结果中，优先显示阻断原因，再显示优化建议和复核提示。「板图检查」与仿真分开计数。展开「端点与模型参数」可查看各工况的模型、门限和依据。自动差分预检仍仅供参考。
- **单端接收**　在工况的 `params.receiver_model` 填写 `role`、`to_pad`、`device`、`source_ref`、`conditions`、`vil_v`、`vih_v`。`clock` 检查额外边沿。`data` 还要设置 `sample_ns`、`setup_ns`、`hold_ns`，采样时刻相对发送上升沿 50% 处。查看接收边沿数或窗口最低电压，结合实际门限判断。仅筛查单次上升阶跃，未模拟完整位流、内部滤波与抖动。
- **强制条件**　可信模型下的接收功能违规、差分时差超限、未满足明确指定的更严格目标均阻断验收。需要强制检查过冲时，在 `params` 中同时提供 `require_overshoot: true` 和 `max_overshoot_pct`。此时证据不足显示「无法判定」，同样不能通过验收。

在 `frontend` 运行 `node --test --test-name-pattern='^AI 设计任务 · (SI|四种|替代)|^板级仿真通过' scripts/native-engineering.test.mjs`。核对原始读数、接收端判定、硬性要求、更严格目标及中英文界面，结束任务后原板应保持不变。

## 阵列贴装导出

[第 23 页 FigCraft 源文件](PCBCraft-Array.figcraft) · [四个画板](PCBCraft-Array.png) · [操作与验证](../array-placements.md)

在原生 PCB 的「器件来源」详情中按料号导出。原理图不显示导出控件。画板涵盖中文亮色、英文暗色、失败和紧凑窗口下的禁用状态。

## 原理图电路仿真

[第 22 页 FigCraft 源文件](./PCBCraft-Circuit.figcraft) · [六个画板](./PCBCraft-Circuit.png) · [桌面与命令行操作](../circuit-simulation.md)

[第 24 页供电与模型设计稿](PCBCraft-CircuitModels.figcraft) · [四种状态预览](PCBCraft-CircuitModels.png)

[第 25 页参数研究设计稿](PCBCraft-CircuitStudy.figcraft) · [四种状态预览](PCBCraft-CircuitStudy.png) · [实际面板](../../frontend/src/CircuitStudy.tsx)

原生原理图从「设计 → 原理图电路仿真」进入[仿真面板](../../frontend/src/CircuitSimulation.tsx)。从选区填入器件，检查未选端点，确认开路假设后运行。带模型的全图预检核对辅助供电、交流偏置、引脚顺序、复核信息与正电流方向。换工况或修改原理图时，核对旧结果失效和重新检查提示。[波形探针](../../frontend/src/CircuitProbes.tsx)支持联动游标、原理图定位、交流幅值与相位切换和全部采样导出。

在 `frontend` 目录执行 `node --test scripts/circuit-simulation.test.mjs`，用[界面回归](../../frontend/scripts/circuit-simulation.test.mjs)检查边界确认、探针交互、复数 CSV 和紧凑布局。参数研究额外核对器件筛选、预检失效、三种研究设置、合格区间、分页和样本导出。可指定 `PCBC_CIRCUIT_SHEET` 指向 AIR 31 原理图，用真实求解器对照 RC 解析响应。用[无头回归](../../tools/check_circuitcraft.py)单独核对真实原理图网表和 CircuitCraft 求解结果。

### 噪声频谱

[第 27 页 FigCraft 设计稿](PCBCraft-CircuitNoise.figcraft) · [画板预览](PCBCraft-CircuitNoise.png) · [噪声面板](../../frontend/src/CircuitNoise.tsx) · [操作与字段](../circuit-simulation.md#噪声分析)

选择「噪声」后只保留电压探针。切换「输出噪声」和「输入等效」时共用频率游标。没有定义的输入等效值显示为横线，曲线在这里断开，CSV 对应单元格留空。单频点仅显示噪声密度。界面列出按输出均方值排序的前八项贡献，点位号回原理图，使用「贡献 CSV」核对全部来源及其内部层级名。点「导出 CSV」保存完整频谱，第一行采样另附全频带有效值和诊断代码。

## 嘉立创制造增补

[第 21 页 FigCraft](./PCBCraft-Manufacturing.figcraft)和[预览图](./PCBCraft-Manufacturing.png)独立于原型计数。前三个画板对应「制造预检」「贴装坐标与物料清单」「交付清单」。[固定检查画板](PCBCraft-Manufacturing-Checks.png)覆盖原生制造文件、STEP 预览与英文紧凑窗口。制造配置栏固定提示错误和警告均阻止交付，未通过时禁用生成。原生单项制造文件遵循相同规则，STEP 仍可选择是否在 DRC 有错时停止。在实际预检界面中，核对工艺、警告、极性、中心与排除项，再核对 ZIP 内的图层和上版变化。[验收用例](../../frontend/scripts/production-review.test.mjs)使用真实 Rust 会话检查预检失效、修正保留、写包和紧凑英文深色界面。

[钻孔至贴片开窗补充稿](PCBCraft-ViaMask.figcraft)对应板厂工艺中的项目预警值。实际预警界面使用同网过孔与 R1 的贴片开窗，实测净距 75 µm。用例先设置 100 µm，确认严格预检拦截并且「定位」返回过孔和焊盘。切换为英文紧凑窗口，将要求改为 75 µm 后重新检查，确认恰好达标。关闭这项检查后不保留旧的测量结果。

第 2 个画板的「中心依据」区分器件库、本体、STEP 估算、焊盘估算、封装原点和手动修正。方向待核对的正式立创器件共用一条下单提醒，保留位号定位。

第 4 至 6 个画板对应「制作候选库」中的贴装信息和原厂尺寸复核。预览时可指定结构化的 `.land.json`，也可让软件在单件源文件旁查找同名参考。表中按物理焊盘编号列出实际值与原厂值或推荐区间，展开图纸来源可查看摘要和核对范围。

画板 290 展示需要先复核的差异。画板 410 展示推荐尺寸差异，保留明细并允许加入候选，正式发布仍需审核。对 `status: "review"` 的结果，仅在后端明确返回 `blocking: false` 时允许继续。旧版未返回该字段时仍拦截。引脚映射、预览指纹和重复标识检查照常执行。

[候选库回归用例](../../frontend/scripts/native-engineering.test.mjs)覆盖无参考、拦截、部分核对、参考项一致、推荐值差异，以及候选库写入后重新导入核对。仅有标称值的参考表不显示「公差 ±0 mm」。[中英文界面用例](../../frontend/scripts/part-origins.test.mjs)核对加入候选的条件和旧版结果。

## 从工作台进入各项任务

| 设计路径 | 桌面入口 | 操作和核对点 |
| --- | --- | --- |
| A08 | [电源规划](../../frontend/src/TaskPower.tsx)、[供电方案](../../frontend/src/TaskPowerReview.tsx) | 检查缺少直流工况时的提示、分网授权、非地铜层限制和可选阈值。比较实际铜区、压降和地铜连通片，核对原板、试算、采纳和撤销 |
| A04–A07 | [任务约束](../../frontend/src/TaskCopper.tsx)、[覆铜验收](../../frontend/src/TaskPourEvidence.tsx)、[检查器](../../frontend/src/Panels.tsx) | 使用菜单和 Agent 入口。逐层检查目标、覆盖率、孤岛与参考连续性，在验收、失败原因和探索记录间往返 |
| R20、R21 | [总线与差分规则](../../frontend/src/RoutingRules.tsx)、[工程工具](../../frontend/src/Engineering.tsx) | 核查测量端点、分区及参考孔。试算泪滴生成和移除，检查缝合过孔的起止层与孔型。总线示意最多绘出四条线，端点设置和试布覆盖全组 |
| P06–P08 | [分类选件](../../frontend/src/PartsPicker.tsx)、[制作候选库](../../frontend/src/PartBuilder.tsx)、[器件来源](../../frontend/src/PartOrigins.tsx) | 核对同步失败时的本地版本、目录边界、独立钢网开窗、映射复检和来源筛选 |
| R19 | [布线规则与逐网复核](../../frontend/src/RoutingRules.tsx)、[工程工具](../../frontend/src/Engineering.tsx) | 试算规则草稿、整组布线、比较延时、检查去耦和目标阻抗，按网络定位与预览优化。铜区与热焊盘在覆铜页配置，泪滴在同一工程工具中管理。复核结果保留在 AI 任务中 |
| A01、A02、A03 | [AI 设计任务](../../frontend/src/DesignTask.tsx)、[设置](../../frontend/src/TaskSetup.tsx)、[审阅](../../frontend/src/TaskResults.tsx) | 设置授权和工况，暂停与继续，按候选切换六类审阅内容。检查原板达标、预检未验证、修订失效和采纳确认 |
| D03 | [规则导入](../../frontend/src/RuleManager.tsx) | 加载原生规则文件，在应用前比较直角错误、既有警告和连通性。改动草稿会使旧预检失效 |
| W01、W02、W03 | [工作台指南](../../frontend/src/TaskGuide.tsx)、[设置中心](../../frontend/src/Settings.tsx) | 搜索、切页、面板和密度、主题、语言、单位、快捷键。冲突键不能提交。以 1440 × 900 和 940 × 630 检查起点与换层期间的视口 |
| W04、W05 | [规则草稿](../../frontend/src/RuleManager.tsx)、[恢复中心](../../frontend/src/Recovery.tsx) | 按 Esc 可保留或放弃草稿，关闭文档时可返回复核。首次另名保存保留有效草稿。最近 12 份原生图纸快照保存在本机，恢复后创建无原路径、无原工程关联的新副本 |
| P01、P02 | [工程与图纸](../../frontend/src/WorkspaceTools.tsx) | 建立单页、2～64 层偶数板或多页模板，预检并确认板图关联。在图纸与板图之间按实例、引脚和物理焊盘双向定位。多页图纸各自维护网表，初始板图关联主图 |
| P03、P04、P05 | [选件器](../../frontend/src/PartsPicker.tsx)、[更新至 PCB](../../frontend/src/ExchangeDialog.tsx) | 连续放置自动递增位号。核对依赖、补绑定或复核替代料，既有引脚位置和编号受保护。ECO 提交同时检查源图与目标板修订 |
| E00、E01、E03 | [编辑器](../../frontend/src/EditorCanvas.tsx)、[选择](../../frontend/src/EditorSelection.tsx) | 点击焊盘锁定起点，换层、回退和取消。按图层及类型筛选，框选、重叠拾取、测量，检查批量属性的混合值 |
| E04、E05 | [拖动](../../frontend/src/trackDrag.ts)、[局部重布](../../frontend/src/LocalReroute.tsx) | 等待预览时保留最新目标，受限移动可切换。区分固定障碍与会话缺少方法。局部重布只替换原生双层板中无中途分支、未锁定的一条直线，两端固定 |
| E06 | [工程预览](../../frontend/src/EngineeringPreview.tsx) | 查看差分对、蛇形调长、铺铜、自动布线和叠层结果。差分对和调长支持的端点排列与线型见[原生工作流](../native-eda.md) |
| D01、D02 | [问题队列](../../frontend/src/App.tsx)、设计规则 | 运行整板检查，用 `[` 和 `]` 逐条定位，回到原视图，记录复核意见。修订变化后重新检查。复核备注不会消除警告 |
| S01、S02 | [覆盖缺项](../../frontend/src/BoardCoverage.tsx)、[工况对比](../../frontend/src/SimulationReview.tsx) | 核对负载、热源和来源，编辑后区分旧结果与复算结果。按保存路径保留最近四次结果，超过 24 MiB 的记录仅在会话中使用。详见[模型与适用范围](../simulation.md) |
| F01、F02 | [制造输出](../../frontend/src/BoardOutputs.tsx)、[三维装配](../../frontend/src/BoardStudio.tsx) | 共用 10 种阻焊颜色，按原生文件回读 Gerber、钻孔和槽孔，检查钢网、贴装和 BOM。预览总量上限 16 MiB。错误和警告均阻止交付，成功生成后可查 SHA-256。工厂 DFM 和最终签发需人工复核 |

## 线宽与规则试算

| 设计路径 | 桌面入口 | 操作和核对点 |
| --- | --- | --- |
| T01 | [线宽来源](../../frontend/src/RouteInspector.tsx) | `W` 打开线宽来源，选择规则首选、继承相邻线宽、手动或智能缩颈，`L` 锁定本次布线宽度。已有走线保留原宽 |
| T04 | [设计规则](../../frontend/src/WidthRules.tsx) | 配置标准系列、区域优先级、网络、图层和连续长度上限。区域不得放宽基础下限。带固定单位的规则输入按字段标记读写 |
| T02、T03 | [智能缩颈](../../crates/pcb-session/src/design/routing/neck.rs) | 直达候选遇阻时在允许区域内试窄线。每端最多四段实际铜线近似渐变，连续窄段跨折点累计。锁宽时不得自动改宽，超限或间距不足会阻止提交 |
| E02、T05 | [线宽复核](../../frontend/src/WidthReview.tsx) | 全网分布和连续路径分别统计。按端点遍历，分支、过孔或焊盘划分路径，中途搭接需结合连通性检查。草稿、批量调宽、折点补偿在副本上执行 DRC，合规后可整组提交或撤销 |
| T06 | [供电优化](../../crates/pcb-session/src/design/engineering/optimize.rs) | 在相同工况复算候选板，核对连通、压降、热边界与变宽次数。以修订和输入指纹保护提交。单独的几何试算不能证明电气与热表现合格 |

## 桌面回归

安装前端依赖和 Playwright Chromium 后从仓库根目录执行。可通过 `PCBC_CHROMIUM` 指定已安装的 Chrome。桌面测试需要本机 Tauri 构建依赖。

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -q -p xtask -- check-deps
cargo clippy -p pcb-app --features desktop --all-targets -- -D warnings
cargo test -p pcb-app --features desktop
(cd frontend && npm run test:ui)
```
