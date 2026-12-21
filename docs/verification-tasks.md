# AI 设计中的专项验证

PCBCraft 在三个时间点推导任务。制订计划时读取设计目标、必需网络和规则，布局探索时读取板上器件和实际铜线，整板验收时再读取保存的原理图及 PCB。旧计划无需改写即可发现缺项。自动识别有覆盖边界，评审时请核对 `obligations.tasks` 与实际用途。

| 检查对象 | 如何使用结果 |
|---|---|
| 印制天线 | 根据设计意图、网络、器件、匹配支路和开放铜线识别。逐个馈电网络检查前置设计、独立场解与实板条件 |
| RF 接口 | 复核馈线、参考地、匹配及终端。外接同轴连接器不会仅凭一个 ANT 名称被判定为板载天线 |
| 差分信号 | 核对同一 SI 工况是否对应两路信号，是否检查时差和参考面连续性 |
| 电源 | 核对实际供电网络与 PI 工况的对应关系，不能用另一路电源的压降代替 |
| 可识别的存储器 | 核对已识别的高速信号和时钟的 SI、时钟的 EMC 工况 |
| 晶振、开关电源、外部连接器等 | 提示复核晶体负载、开关回路、器件散热、ESD 和机械空间。缺少可选功耗保持提示 |

`COVERED` 表示找到对应的工况。是否满足限值由工程验收重新计算。人工复核项为 `REVIEW`。几何探索可以继续，`task.auto` 的 `satisfied` 仅表示当前布局与布线目标满足。查看 `obligations.verification_pending` 和 `obligations.next_actions`，在保存整板后使用 `project.verify` 核验。恢复检查点时也会重新推导。

## 多端信号的仿真覆盖

普通垂直出焊盘和 T 形接点不单独设角度或支线长度门槛。已有的连续折弯、制造、射频、差分和回流规则继续生效。SI 评估传输线网络，不能把过冲归因到某个转角。

- 计划阶段从 `required_pins` 初步列出端点，暂把仅有两脚且一脚接电源或地的器件当作并联负载。验收时根据实际焊盘、装配状态和器件属性重新识别。串联器件两侧分别处理。
- 仅检查 PCB 时，封装若缺少符号类型，工作流可从工程内绑定的器件库模型读取。此路径要求模型摘要、符号资源校验均通过，符号为两脚电阻、电感或电容，两个引脚的电气类型均为无源。连接两条信号线的串联器件仍保留端点。不会仅凭位号或容值把焊盘排除在支路检查之外。
- 三个及以上信号端点的网络中，时钟、带同步或时序限制的布线组、已识别的存储器信号和显式 SI 网络需要支路工况。其他多端信号标为 `REVIEW`，须核实实际用途。已监测的双端信号若还带并联负载，也需纳入支路模型。可识别的多组差分触点须按正负配对各测一次。
- 在 `policy.simulations` 中为公共发送端到每个接收端，或各发送端到公共接收端，分别指定端点、激励、负载和限值。若有明确的输出引脚，按输出方向取路径。指定 `branch_load_pf` 表示每个额外焊盘的电容，填 0 表示开路。省略此项会忽略支路，不能覆盖支路工况。高阻上拉的开路近似、不同负载和多设备同时工作等假设须另行核实。
- 必测端点遗漏、模型无法求解、差分偏斜超限、可信接收端违规、显式硬约束未满足或未达到收紧的余量目标时保持 HOLD。估算过冲提示复核，有依据的过冲超出筛查值提示优化，二者均为 WARNING。在 `simulation_warnings` 核对标称值，在工况的 `verdict` 和 `reference_analysis` 核对[判定依据与对照解](simulation.md#驱动与参考面可信度)。可在 `obligations.tasks` 核对端点及工况名，在 `baseline.simulation.cases[].paths` 查看实际长度、时延、过孔和提取到的支路。落在主路径上的接点可能没有额外支段。树模型不能处理环路或断开的铜线。

## 布局前比较天线

先确定产品使用频段、板框、叠层、参考地、天线位置与净空。PCBCraft 和 EMCraft 分别安装。将可信 EMCraft CLI 的绝对路径设为 `EMCRAFT_BIN` 或放在 PATH 的绝对目录中。工程无法指定求解器。当前场解使用 macOS Metal，核验只读取本机程序的摘要及已保存的证据。

`project.antenna` 不需要原理图、PCB 文件或预先完成的整板仿真计划。参考[独立设计输入](examples/antenna-design.json)，可用同一频段和叠层比较不同拓扑、开路端长度或馈点分支。每个网络一组方案，每组 1–16 项，合计至多 32 项。首项放优先保留的方案。

```sh
pcb project antenna --params @study.json --antenna-dir mesh-01 --mesh-only true --result mesh.json
pcb project antenna --params @study.json --antenna-dir run-01 --result selection.json
```

输入的 `tip_offsets_mm` 可选，按顺序从同一基础几何沿最后一条轨迹的末段方向加长或缩短，0 保留原长。仅用于开放末端。程序会拒绝末段反向、重复增量、越界和触及其他轨迹的增量。计划和场解均使用展开后的坐标，输入示例可先另存为 study.json。

每次采集使用新目录。预检会导出可由独立 EMCraft 打开的工程，检查当前档和所需的相邻粗网格。查看每项 `levels` 的错误和几何结果。`MESH_ONLY` 没有 S11 数据，无法参与选型。

- 尺寸采用 mm，铜厚采用 µm。坐标以板框外接矩形左下角为原点。顶层辐射体由等宽折线组成，第一段从馈点起沿 X 或 Y 方向走线。水平馈线会随整个求解模型绕 Z 轴旋转 90°，使端口宽度横跨馈线。回写仍使用原坐标。
- 保留介质叠层，按外接矩形内缩 `ground_inset_mm`、扣除 `keepout_mm` 的区域建立参考地。非矩形板框、板上其他铜结构、器件实体、阻焊、外壳和线缆的影响需另行核对。可指定短接柱 `short_mm`，内容依次为 x、y、边长。
- 扫频应含两个工作带边界和至少三个带内点，限值 `max_s11_db` 作用于带内最差点。可补充目标频点的 `min_efficiency_pct` 与 `min_peak_gain_dbi`。示例中的损耗、端口与限值需要按实际设计确认。
- `preview` 单档结果用于初筛。`options[].usable_for_exploration` 表示当前网格可供探索，`sampled_targets_met` 表示本次采样是否满足给定性能限值。正式选择要求相邻网格收敛、几何和时域自检、功率与远场自检及显式性能目标均满足。`assessment.design_passed` 表示设计筛查结果。缺少硬件实测时 `physical_validation` 始终为 `UNMEASURED`，不阻止打样。仅凭中心频点达标不能选型。
- 从同一网络中按输入顺序选首个合格方案。确认 `ready_for_layout` 后读取 `layout`。对于无需短接的方案，`placement.proposal` 给出可预览的原生 `object.add_many` 编辑，首次建板时按实际板框指定 `--origin-nm '[0,0]'`。禁止在已有天线铜线上重复叠加。短接方案应先落实原理图和实际接地结构，接口只给轨迹和接地要求，不会擅自短接不同网络。
- AI 候选搜索保护天线走线及馈点器件。导入的首条轨迹携带绝对坐标 `antenna_keepout_nm`。自动任务会过滤破坏天线和净空的候选。人工调整后应重新核对；该标记不能代替制造检查。

## 复验与打样

将独立设计文件的 `antenna_designs` 原样纳入工程需求，先核对 `project.plan` 的 `missing_antenna_designs` 和 `obligations`。不能只声明一个虚构网络来覆盖独立识别的其他辐射体。已有设计的补审需保留原始计划和变更原因。

```sh
pcb project plan --params @requirements.json --result plan.json
plan=$(jq -er .plan_sha256 plan.json)
digest=$(jq -er .evidence_sha256 selection.json)
pcb project verify --path project --params @requirements.json \
  --expected-plan-sha256 "$plan" --antenna-dir run-01 \
  --expected-antenna-sha256 "$digest" --result review.json
```

前置证据绑定设计输入、EMCraft 可执行文件、重建模型和原始场解。改动无关信号或丝印后可以复用天线场解。每次验收均重新检查外接尺寸、叠层、端口轨迹、线宽、参考地外接范围、馈线下实铜及各层净空。实际条件改变时应还原设计或新建相应方案重算。简化模型不逐点拟合远处地平面、外壳及装配环境，遇到明显变动须单独复核。摘要提供一致性核对，无法独立证明任意文件来源。

`project.publish` 会重新执行相同的验收，还需提供评审指纹和目标目录。射频设计通过时，发布范围为样板，保留 `PROTOTYPE_ONLY` 和待实测项。样板回来后，结合实际装配与端口参考面验证匹配和辐射。

## 可选的整板场解

只有计划显式声明 [rf_cases](examples/rf-cases.json) 才要求整板射频复核。它独立于前置设计。新建工程时可不选，冻结后不可私自删除。模型包含实际铺铜多边形、走线、焊盘、过孔和叠层。信号焊盘对其正下方的指定铜面垂直激励，参考焊盘用于识别参考网络。同层双端贴片需用 `components` 显式提供串联等效 RLC，单位为 Ω、nH 和 pF。空数组按裸铜计算。

```sh
pcb project simulate --path project --params @requirements.json \
  --expected-plan-sha256 "$plan" --evidence-dir board-run --result board-run.json
```

核验时在原参数外附加 `--evidence-dir board-run` 与 `--expected-evidence-sha256`，指纹取 `board-run.json` 的 `.rf.evidence_sha256`。整板证据绑定完整板图和原理图。板图修改使整板报告过期。采集成功只表示有报告，`rf_evidence` 和 `rf_validation` 分别核对证据与筛查限值。

`guidance.action` 优先处理离散几何、时域衰减、网格收敛和远场自检。几何检查失败时不得据此调谐。数值可信后，性能不足可比较其他方案。满足目标后保留方案并等待实测。

## 比较重布局和重布线方案

`pcb project compare --params @requirements.json --expected-plan-sha256 "$plan" --candidates @candidates.json --result comparison.json` 按一份冻结计划分别打开并复算各个目录。前置天线证据通过命令顶层的 `antenna_dir` 和 `expected_antenna_sha256` 复用。候选文件可按下例填写，第一项为原板。有整板射频证据时每个条目还需一起提供对应的 `evidence_dir` 与 `expected_evidence_sha256`。

```json
[
  {"name":"原板","path":"project"},
  {"name":"重排电源区","path":"candidate-power"}
]
```

原板通过且没有 `optimize` 工况时保留原板。仅因过冲优化而更换原板时，候选需减少有依据的超限项。候选须通过整板验收并保留已有 SI 依据，依次比较优化项数、需求警告数和观感评分，平分时保持输入顺序。查看候选的 `lost_qualified_cases` 和 `simulation_warnings` 核对未被推荐的原因和待复核工况。无合格候选返回非零并保留各自的数值、失败原因及指纹。比较命令不修改工程或发布生产文件。
