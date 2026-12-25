# AI 设计任务

原生 PCB 工具栏、「设计 → AI 设计任务」和 Agent 面板可以启动原生 PCB 优化。点「自主探索」后，PCBCraft 分析当前板上的焊盘、已布铜线、网表、板框和规则，在独立副本上尝试调整器件与重布，也可以由外部 Agent 提交几何方案。每个候选都在同一版原板上重放。目标描述、器件和实际铜线共同用于推导[专项验证任务](verification-tasks.md)。通过状态由内核依据测量结果和可复核证据决定。

## 在设计前收集需求

新建设计前，先通过工作台的「设计需求」或 `project.requirements` 列出待回答的问题。可以导入和导出独立的[需求文件](examples/design-brief.json)。项目级验收计划还包含工程师设置的规则、网络、仿真和制造配置。把需求放入计划的 `policy.brief`，任务、候选、评审、检查点与整板核验使用同一份记录。

| 状态 | 含义 |
|---|---|
| 未提供 `missing` | 缺省类别补为未提供。返回问题，保留草案，可在副本试验 |
| 无限制 `unrestricted` | 用户明确无额外要求。基础规则、连通检查和显式工况继续有效 |
| 偏好 `preference` | 试算记录差距，参与候选比较。未达到目标或缺少证据时提醒 |
| 硬约束 `required` | 未达到几何、电气等可测指标时拦下候选。硬预算、文字要求在整板复核时还需报价或人工证据 |

每类有一项 `state`，可含多个同等级的指标。未提供和无限制不能带数值。偏好和硬约束至少有一个指标或一段 `note`。纯文字部分单独复核，不能用自动数值结果替代。

| 类别 | 结构化指标 | 核对依据 |
|---|---|---|
| function | nets | 必需网络和实际焊盘，整板另验网表和连通 |
| mechanical | width_mm、height_mm、thickness_mm | 实际板框包围盒和叠层。异形轮廓或孔位另写说明 |
| electrical | max_drop_mv | 显式 PI 工况最大压降 |
| manufacturing | layer_count、min_via_mm | 物理铜层和实际过孔钻径。没有过孔时没有小孔违规 |
| cost | quantity、currency、total | 同批裸板数量、三位大写币种、整批总价，最多两位小数，三项同填 |
| environment | max_temp_c | 显式热工况最高温度。仍需在工况中指定环境和负载 |
| appearance | min_score | 布局评分 0 至 100 |
| acceptance | max_vias | 全板过孔数量上限 |

```sh
pcb project requirements --result questions.json
pcb project requirements --brief @docs/examples/design-brief.json --result intake.json
jq '{status,questions,sha256}' intake.json
```

用户答复后修改文件、重新检查。提交前展示八项内容，只有明确确认后才把本次返回的 `sha256` 写入 `brief.confirmed_sha256`。指纹校验一致性，不能证明身份。更改已确认的需求应保留变更原因，移除旧指纹，重新检查、确认并冻结新计划。原始计划和结果应分别存档。导入外部文件须重新核对。

```sh
# 允许在答复不完整时创建试验副本
jq '.brief' intake.json > draft.json
pcb project create --name Trial --template multi_layer --brief @draft.json --path Trial
jq --slurpfile brief draft.json '.policy.brief=$brief[0]' docs/examples/design-plan.json > trial-plan.json
pcb project plan --params @trial-plan.json --result draft-plan.json
```

新建工程和 `sheet.to_pcb` 可传入 `brief`。新工程的矩形占位板框按所填宽高初始化，转换原理图时沿用已保存的需求。显式叠层可覆盖偏好，不能和硬性层数、板厚冲突。图纸中的需求保存在 `data.design_brief`。已有图纸可通过 `document.configure` 的 `changes.design_brief` 更新，关联图纸同步核对。整板验收计划须与图纸的需求内容相同。已有项目未使用需求文件时沿用原流程。

任务按显式 `policy.brief` 或当前文档需求评估原板和候选。比较 `baseline.requirements` 及候选 `evaluation.requirements`。未确认返回 `confirm_requirements`，可比较方案，采纳前应按确认版重新创建任务。计划状态 `DRAFT` 表示保留探索依据。即使工程检查通过，未确认也不能发布。采用硬性最小孔径时，网格重布会同时考虑原铜环规则，最终以重铺后的实板测量为准。

任务临时更改了工程中已有硬约束时，允许独立试算，返回 `sync_requirements` 并禁止直接采纳。核对、同步原理图和板图的需求后再重新创建任务。

`project.compare` 优先保留已经合格的原板。原板未通过时，在通过验收且保留已有合格仿真结果的候选中，先比较未满足或缺少证据的偏好数量，再比较美观评分。

### 报价与文字复核

首次运行 `project.verify` 可以缺少外部证据。查看 `requirement_review` 的 `pending`、`blockers`、`warnings` 和 `checks`。再次验证及发布时使用相同的 `--requirement-evidence @evidence.json`。比较多个工程时，证据随各自的 `candidates[]` 传入。证据格式示意如下。

```json
{
  "plan_sha256": "<plan_sha256>",
  "board_sha256": "<inputs.board_sha256>",
  "quote": {
    "quantity": 10, "currency": "CNY", "total": 165.5,
    "source": "<实际报价记录、日期、渠道与工艺>",
    "archive_sha256": "<fabrication.items 中 archive 项的 sha256>"
  },
  "reviews": {
    "mechanical": { "reviewer": "<实际复核人>", "source": "<记录出处>", "accepted": true }
  }
}
```

仅为含 `note` 的类别附 `reviews`，没有文字复核时省略。仅在存在预算时附报价。若预览产生制板压缩包，必须附相同包指纹。报价和人工意见均来自外部，需审查出处与有效期。PCBCraft 校验计划、板图、包摘要、数量、币种和总额，不向板厂发送文件，也无法鉴别第三方报价或人工签字的真实性。报价变化会使上次发布指纹失效。不同网页、助手、券后价分开记录，不使用无资格领取的优惠或不匹配工艺的报价。

## 迭代复验

`project.verify` 的 `iteration` 给出后续动作、未通过阶段、布线问题计数、缺测项和仿真限值。收到 HOLD 后，先保留源工程，按冻结的计划在副本上修复。

```sh
pcb project iterate --params @requirements.json --path board --expected-plan-sha256 "$PLAN_SHA" --work-dir rework-01 --result iterations.json
```

工作目录必须在原工程之外且尚不存在。程序先读回原板，再执行清理和重铺，调用原生布局布线搜索和评审。只有评审推荐的方案才能在自动搜索中落盘。每个新工程独立打开并重新运行整板验收，产生 `review-00.json` 等记录。默认在有进展时继续下一轮，整板通过、策略停滞或达到 `policy.max_iterations` 时结束本批。单次搜索仍受原生任务的候选预算限制。

需要手动修改器件位置、修正支路或补充证据时，把以下字段加入本次调用参数。它们不属于冻结的需求文件。

```json
{
  "work_dir": "rework-02",
  "attempts": [
    {"kind": "candidate", "path": "rerouted-board"},
    {"kind": "cleanup"},
    {"kind": "search"}
  ]
}
```

显式列表按顺序执行。候选必须保持设计标识、逻辑引脚连接、器件及装配选择、层叠、板框、已锁定几何和规则。改动这些设计输入时须将变更单独复核后建立新基线。报价、文字复核、整板射频证据随对应候选提交，禁止沿用另一版板图的证据。既有通过项退化、仿真测量缺失或未取得进展时回退。核对 `history`、`retained_round` 与保留轮的诊断，继续下一批。只有整板通过才给出 `verified_path`。任何 HOLD 都返回非零退出码，不创建制造包。

### 设计筛查与量产证据

默认策略保持严格。用户明确同意后将相应选项写入新计划，重新冻结并进行全量复验。所有估算、缺测和超限原始值保留在报告里。

- `policy.thermal_advisory=true` 使热工况只作参考，存在硬性环境温度上限时拒绝启用。
- `policy.si_envelope={"source_tolerance_pct":10,"load_tolerance_pct":20}` 在标称值外计算源阻抗上下界与负载电容上下界的四种组合。支路电容随负载同比变化。限值、目标、偏斜、支路覆盖和明确的接收端要求仍生效。缺测、敏感参考面改变判定或任一边界超标仍拦截。估计结果保留原始 `verdict.qualified=false`，不得称为实测或量产验证。
- 顶层 `antenna_acceptance="dual_grid_design"` 要求独立 EMCraft 的两档相邻网格在工作带内所有采样点达到限值，覆盖边界，几何检查有效，时域收敛，实板铜几何及净空与方案匹配。仍保留独立的空间收敛结果和量产前实测要求。单档预览、无效时域数据或任一档超标不能通过。

裸铜探针使用已连接的原理图标签字段 `test_point` 对应 `required_pins` 内的唯一板端焊盘名。板端需显式 `test_point=true`，外层贴片、阻焊开窗、无锡膏，无父封装。无器件引脚、同名悬浮标签或未连通网络均不能通过。独立元件的并联输出声明 `output_group_source` 指定正式应用的 `id`、`revision`、`ref` 和有序 `pins`。ERC 重新解析已审核库，核对物料、模型、同名物理端子和实际网络，保留独立输出短接诊断。

## 整板验收

`project.plan` 会列出 `coverage`、`missing_antenna_designs` 与 `obligations`。设计板载天线时，先[用独立 EMCraft 比较天线方案](verification-tasks.md)，再按选定几何布局。核验与发布会比对实际设计条件。整板场解可单独选用。下例适用于无需外部仿真的项目。

AI 新建整板前，先按 [工程原则](../AGENT.md#ai-工程验收原则) 编制 [计划文件](examples/design-plan.json)。示例中的网络、焊盘名、层覆盖率和工况只用于演示，需要按项目逐项确定。CLI 对照计划复核磁盘上已保存的一张原理图与一份 PCB 的关联工程。多页工程暂不能用此命令放行。桌面未保存的内容不会参与运算。

```sh
# 1. 画图前。把计划和原始指纹留在独立的评审记录或版本库
pcb project plan --params @requirements.json --result plan.json
plan=$(jq -er .plan_sha256 plan.json)

# 2. 用同一份 policy 创建或优化板级任务，保存完成的原理图和板图到 project/
# 3. 从已保存工程重新验收。HOLD 时仍可读取报告，单次命令返回非零
pcb project verify --path project --params @requirements.json \
  --expected-plan-sha256 "$plan" --result review.json
jq '{status,stages,blockers,routing_quality:.baseline.routing_quality,simulation_warnings,missing_or_disconnected_nets,mismatched_pins,copper:.baseline.copper_pour}' review.json

# 4. 仅在完成评审、确需输出时执行。输出到新目录
if jq -e '.status == "PASS" and .passed == true and .blockers == []' review.json >/dev/null; then
  pcb project publish --path project --params @requirements.json \
    --expected-plan-sha256 "$plan" --expected-fingerprint "$(jq -er .fingerprint review.json)" \
    --destination release
fi
```

- `project.plan` 在没有板图时检查计划格式、偶数层叠层、覆铜、各仿真工况和硬限值。返回 `PLANNED` 只说明计划成立。计划指纹覆盖所有传入要求，不能替代签名或审批。保留最初的指纹，避免以修改后的计划自行覆盖原依据。
- `project.verify` 逐项返回 `stages`。`stages.parts` 核对自有库及图板位号、器件值、模型指纹和实际引脚、焊盘。报告中的 `parts.sheet` 和 `parts.board` 可按位号追溯。已保存图纸需通过 ERC、网表、ECO，指定网络需有至少两个引脚且连通。可用 `required_pins` 指定物理焊盘名与网络。验收还检查板层数、厚度、DRC、飞线、覆铜、所有显式工况、差分 SI 覆盖、布局目标和严格的制造包预览。连通情况见 `stages.routing`，另查 `stages.routing_quality` 和 `baseline.routing_quality.by_code`。ERC、DRC 或制造检查存在错误或警告，必测项缺失、未收敛、超限或仍需复核时，整板返回 `HOLD`，不交付。检查 `simulation_warnings` 中的待核实输入。仅 `PASS` 且无阻断项、指纹一致的方案可发布。软偏好留在 `requirement_review.warnings` 供排序，选填热源缺项单列。单独盘点旧板可以省略计划指纹，此时 `stages.plan` 和总结果均为 `HOLD`。在批处理中使用 `"expect":{"/passed":true}` 与 `--fail-fast` 阻断后续命令。
- `project.publish` 需要原计划和评审两个指纹。重新载入工程、重算全部证据及输出摘要，通过后才在同一会话用最新预览写包。任一要求变化、当前检查不合格、旧报告或目标已存在均阻断。普通 `board.export` 仍用于手工检查，不授予 AI 整板发布结论。
- 目标板厂为嘉立创时，在计划顶层声明 [manufacturing](manufacturing.md#ai-整板验收)。验收与发布可用同一份 `previous_manifest` 比对上版，制造警告或旧清单被更改都会阻止发布。

- 通过仅限已建模的工况。人工仍需按数据手册核实器件额定值、时序、引脚功能、实际封装和机械尺寸。近场筛查不具备 EMC 认证效力。热筛查的覆盖以求解器识别的热源为准。

### 布线要求和复核

在 `routing_rules` 中保存将要写入板图的全部规则，含制造下限和风格例外。校验时 `rule_lock` 比较冻结快照和当前规则。新增的布线组与去耦回路必须逐项通过，未测得的路径保留原因。原有板级规则继续有效，任务中的差分要求只能收紧检查。采用这些规则的新计划须提供快照。详见[分阶段布线与总线试算](routing-workbench.md)。

对 `board.beautify` 或 `board.optimize_topology` 传入原计划的 `policy.simulations` 数组，先检查试算前后数值。改板后重新运行 `project.verify`。报告内的 `routing_plan` 是当前板的工序和约束结果，发布仍以所有阶段通过、计划和工程指纹一致为条件。

### 电源规划

在任务中设置 `policy.power_distribution` 后，可在原线、主干加宽、局部覆铜、混合供电和授权整层方案之间自动选择，详见[供电方案比较](power-distribution.md)。选中网络使用相同片电阻网，评审包含铜颈、地铜分片及信号参考缺口。目标电源缺少铜区时可在授权范围内生成，其他基础覆铜要求保持有效。

### 覆铜约束

在 AI 设计任务中启用覆铜约束，或使用示例的 `policy.copper_pour`。原有未声明策略的单板探索和旧检查点仍可使用。整板验收明确要求各层的覆铜约束，确实不铺的层用顶层字段 `exempt_layers` 逐层写明理由，如 `{"In2.Cu":"专用分割电源层，由单独的分区规则复核"}`。有差分对时必须指定参考网络并检查连续性。要求地过孔和去孤岛，存留浮铜为零。覆铜覆盖率用 0 至 1 的比例，按实铜面积除以板框面积，预留天线、隔离区和开槽面积应在定目标时考虑。

建板用 `board.pour` 创建基础铜区。指定网络、层和区域顶点，按实际净空设置，不能用整板矩形覆盖隔离区。改板后用 `board.pour` 的空参数重铺并保存。检查 `baseline.copper_pour` 及各候选的 `evaluation.copper_pour`。核对每层的实测面积、比例、浮铜、已移除孤岛、地缝合和差分参考面。普通信号任务不会扩大铜区或回写原板。验收失败先按 `blockers` 修复布局或铜区，然后用同一策略重跑。返回 `repair_pours` 时，布线试算自身无法补齐缺失的铜区或参考条件。

## 工作台操作

1. 在「目标与预算」选择验收策略和外观目标。「总试算上限」限制整个任务，底部的「本批试算上限」只影响这次探索。
2. 在「可编辑范围」设置可重布网络和可移动器件，再到「仿真工况」添加工况。按名称切换工况，确认每个端点和硬限值。切页保留设置。
3. 点「自主探索」在副本上试算。也可点「创建设计任务」建立基准，交给已附着的 Agent 提交候选。暂停在当前试算结束时生效。
4. 选中左侧原板或候选，在「验收结果」查看余量、外观与未解决的提示。点「端点与模型参数」查看可复制的工况。切换到「探索记录」可核对授权、验收依据与未通过的原因。
5. 仅在评审有效且选中推荐方案时可采纳。关闭窗口可稍后继续审阅，结束任务则保留当前板图。详见[工作台验收](ui-ux/Implementation.md#设计需求与-ai-任务)。

## 达到设计余量后停止

新任务默认使用 `policy.goal="sufficient"`。在工作台选择仿真类型，核对端点、载荷与限值后添加工况，或用高级 JSON 指定同一组任务参数。CLI 可把以下内容保存为 `review-input.json`，将示例网络、焊盘和数值换成项目数据，再运行 `pcb task auto --open board.PcbDoc --params @review-input.json --result review.json`。

```json
{
  "steps": 8,
  "policy": {
    "goal": "sufficient",
    "aesthetic_target": 80,
    "aesthetic_tolerance": 1,
    "simulations": [{
      "name": "接收端 A",
      "params": {
        "mode": "si",
        "signal_net": "P", "from_pad": "P-in", "to_pad": "P-out",
        "negative_net": "N", "negative_from_pad": "N-in", "negative_to_pad": "N-out",
        "source_ohm": 45, "load_ohm": 45, "load_pf": 3, "rise_ns": 0.8,
        "branch_load_pf": 0, "max_skew_ps": 20, "max_overshoot_pct": 10
      },
      "targets": {"skew_ps": 16, "overshoot_pct": 8}
    }]
  }
}
```

要运行自带的[延迟补偿与验收样例](design-margin.ndjson)，在仓库根目录运行以下命令。它在内存中创建两条测试线和参考地，使用合成的两点驱动数据，按 10 ps 目标调整已有弯折，满足探索覆盖后停止，不保存任何文件。

```sh
cargo run -p pcb-cli -- design --batch --fail-fast < docs/design-margin.ndjson
```

上面的 JSON 示例偏斜限值 20 ps、目标 16 ps 表示预留 4 ps，数值仅用于演示。仿真值等于目标时满足该项数值要求。结果为 17 ps 时仍在限值内，但余量不足。达到目标后，继续减小偏斜不再提高排名。每个工况单独通过，不对不同端点或不同物理量求平均。多端信号要核对[支路与端点覆盖](verification-tasks.md#多端信号的仿真覆盖)。

| 评审层次 | 默认行为 |
|---|---|
| 物理约束 | 先检查授权范围、锁定、板界、器件干涉、原网连接、DRC、差分几何覆盖及明确的长度预算。电源和地线不参与普通拆线，已有走线沿用原线宽。任何评分都不能抵消硬错误。 |
| 电气余量 | 对原板、每个候选和采纳前重放的副本，重铺后以相同输入调用原生 CPU 求解器。工况判定为错误、未达到收紧的目标或无法求解时不可推荐。仅有 SI 可信度警告时，保留标称数值并提示复核。未知测量不计入有效覆盖。 |
| 布局观感 | 比较同类器件对齐、等距、朝向、接口居中或对称、视觉平衡、功能聚集、走线规整和丝印避让。缺少样本的分项不计分。依据、权重与样本数见 `aesthetics.components`。总分及分项除以 100 即为百分制。目标与容差用 0～100 整数表示。与基线差距不超过容差时按持平处理，跨越目标除外。达标后外观得分也封顶。目标设为 0 可关闭外观要求。 |
| 布线与改动 | 达标方案优先保留。仍需选择时参考过孔数、折点、铜长、绕行和修改范围。仅靠剪短焊盘内线尾不能获得推荐。 |

`policy.simulations` 最多 64 个不同名工况，`params` 使用[原生仿真](simulation.md)对应模式的参数，`targets` 可以省略，省略的指标沿用工况限值。目标必须小于等于限值。过冲默认筛查，若要强制验收，在 `params` 中另设 `require_overshoot: true`。各模式只评估其模型覆盖的指标。器件功耗可选，缺项列入 `unmodeled_heat_sources`，不单独阻断验收。显式热工况仍需有有效热输入并满足温度上限。

| 模式 | 限值参数 | 目标及测量字段 |
|---|---|---|
| 单端 / 差分 SI · `si` | `max_overshoot_pct`，差分另有 `max_skew_ps` | `overshoot_pct`、`skew_ps` |
| 直流压降 · `pi` | `max_drop_mv` | `drop_mv` |
| 磁近场 · `emc` | `max_field_ut` | `field_ut` |
| 热 · `thermal` | `max_temp_c` | `temp_c` |

- 每个评审结果含 `simulation.cases`、`aesthetics` 和 `acceptance`。用 `metrics[].value/target/limit` 查看仿真值、目标、限值，`blockers` 与 `reasons` 解释拦截和待复核项。只有设定过的工况经过筛查。近场估算不覆盖 EMC 认证，未建模热源见 `unmodeled`，SI 模型也不计算参考铜缺口的完整电磁影响。
- `simulation.status`、`counts` 和单项 `status` 保留标称数值结果。`simulation.decision`、`decision_counts` 和单项 `decision` 给出验收结论。对照[驱动与参考面可信度](simulation.md#驱动与参考面可信度)检查每项 SI 的 `verdict`。存在来源不明确的驱动时，即使数值达标也要复核。差分偏斜超限、明确收紧的目标未达到、无法求解及覆盖不全仍会阻断。
- 逐项读取 `simulation.cases[].action`。显式收紧的目标未达到时，工况动作会升级为 `block`。原板仅余 `review` 时返回 `stage=warning`，保留原板并复核。若存在 `optimize`，`simulation.optimization_count` 给出可优化的工况数。仅余这两类提示时，`acceptance.eligible=false`、`requires_review=true`、`satisfied=false`。在默认目标下，如果仅因过冲重新搜索，推荐方案必须减少有依据的超限工况，并保留已有驱动、路径及接收端证据。工程比选的 `lost_qualified_cases` 记录失去依据的工况。
- 省略工况时，默认 `auto_si=true` 会尝试从差分几何和焊盘自动生成端点预检。预检复用基线选择的端点，原始参数见 `simulation.inputs`，结果标记 `inferred=true`。无法确定端点时跳过。推断通过、未配置或关闭预检的方案都只作几何评审，状态为 `unverified`，不能据此宣称电气达标。
- 附加 `max_gap` 单独使用时遵循零容差，未耦合警告同样阻断验收。板级原规则、显式 `max_uncoupled` 和 `max_skew` 继续约束验收。用分支使原有偏斜检查失效、出现新的真实参考面缺口或丢失桥接证据会阻止推荐。未被对应显式差分 SI 覆盖的线对见 `acceptance.geometric_pairs`，保留主干未耦合及铜长差的退化保护。过孔避空与真实平面缺口分别报告。
- 差分多端网络只有在两侧连通、可提取为树、能识别公共端和各组差分触点时，才将 `PAIR_TOPOLOGY` 列为制造参考信息。单板 DRC 的 `si_status=required` 表示仍需仿真，`si_scope` 记录端点。断线、环路及配对不明确时继续诊断。
- 整板复验依据冻结的端点逐组核对方向一致的显式树模型 SI 工况，汇总同一线对的所有显式 SI 结果到 `si_cases` 和 `si_status`。缺测、无法求解和硬限值失败继续拦截，驱动估算保留警告并阻止交付。制造预检通过仅表明满足本地制造检查，整板仍需按原计划验收。
- 有依据的过冲优化和可通过布线改善的阻断项进入 `hotspots`。用 `search.simulation_focus` 核对仿真优先探索的网络。`review` 或仅缺少接收端时窗、硬约束依据的工况不产生重布热点。其他几何与电气要求仍可触发独立探索。差分延迟不满足目标时，搜索器可据正负两侧的传播延迟估算已有带倒角 U 形段的移动距离，优先试缩短慢侧。每次试移后重新计算全部工况，不能通过放松限值修复。
- 原板物理合格、显式工况均满足目标、外观达标且无待复核的差分通道穿线、回流或分支长度问题时，直接返回 `stage=satisfied` 和 `keep_baseline`，无需重布。候选满足目标后仍须满足探索覆盖才能停止，`search.stop_reason=satisfied`。自动评审后 `ready` 仅表示有可供审阅的改进项，可能包含尚未验证的几何方案或外观仍可改进的中间方案。另查 `acceptance.satisfied` 判断是否满足全部已配置目标。提交始终需要单独采纳。
- 可选 `goal="optimize"` 保留严格几何比较，仿真沿用相同的判定和余量要求。不含 `goal` 的旧检查点按该模式恢复。检查点只保留策略与试验操作，恢复时重新求解。

## 自主探索

直接打开一块原生板并导出评审结果。以下命令不需要提供位号、网络、器件坐标或搜索脚本。结果含可重放的 `checkpoint`，输入板文件保持原样。

```sh
pcb task auto --open board.PcbDoc --steps 8 --result review.json
```

[五网重构样例](design-auto.ndjson) 显式选择 `optimize` 演示旧的几何排序，可以观察全板重布、联合移动两颗器件和复用分支走线的过程。它只在内存中采纳实际推荐项并验证整板连通。

```sh
cargo run -p pcb-cli -- design --batch --fail-fast < docs/design-auto.ndjson
```

| 调用 | 行为 |
|---|---|
| `task.auto {}` | 以当前修订建立任务，默认最多记录 4 个新方案。可传 `expected_revision` 防止在错误基线上启动 |
| `task.auto {"policy":{"movable":[]}}` | 固定所有器件，只探索布线。省略 `movable` 时自动筛选板内可移动的表贴器件，提供位号列表时按列表授权 |
| `task.auto {"task_id":"…","steps":1}` | 用原策略在原基线上继续一步，不重复已试过的策略。每批 1～12 个候选，总预算由 `policy.max_iterations` 控制 |
| `task.auto {"task_id":"…","review":false}` | 仅搜索，留待单独评审。桌面附着客户端只能继续现有任务，服务端强制关闭自动评审 |

满足覆盖条件时默认自动评审，所有模式均不自动采纳。桌面在每步结束后处理暂停和刷新。`search` 报告本批尝试、记录数、策略、跳过原因、网络排序和推断的差分对。`step_limit` 表示达到本批候选或试探上限，`no_more_candidates` 表示当前范围内已无更多策略，`budget_exhausted` 表示到达任务预算。若覆盖不足或没有可采纳项，保留基线。可另行提交手动方案或结束任务。

### 功能区全局重排

自主探索会先读取整板的器件、焊盘和信号连接。共用信号或共用小型接口的器件可以组成一个功能区。高扇出网络和大型芯片不会直接把所有相关电路划为一区。软件根据连接关系推断区域，不能代替原理图上的功能定义。

1. 搜索器先从固定端点估计各器件的位置，暂时释放同一组器件原来占用的空间。它会在板内采样，沿固定焊盘周围的通道试摆，并尝试从两个方向构建布局。符合条件的纯焊盘封装可按 90° 步进旋转。
2. 每一步保留最多 8 种部分布局，估算走线长度、焊盘出线绕行、拥塞、器件间距和板边空间。热点与有过孔的网络还会在固定端点附近做局部网格寻路估计。原有差分通道可整组联动，也可保留原走线作为对照。
3. 完整方案拆除受影响的普通信号线后重新连接，重新铺铜并运行整板验收。两个有改善、器件和网络互不冲突的方案还可以合并为新候选。组合稿同样从原版重放，重新验收。
4. 查看 `search.regions` 了解各区的可动位号 `members`、固定端点 `anchors`、信号 `nets`、协同差分器件 `paired` 和生成的备选数 `alternatives`。实际试算数受预算限制。工作台可在候选预览中选择「仅看器件布局」，按位号查看方向和位置。每个候选的 `changes.placements` 给出原位置和新位置，发生旋转时另附 `from_deg` 和 `to_deg`。

[四器件样例](design-global.ndjson) 中两端固定，中间四件起初上下交错。试算会尝试重排整条链并校验推荐稿的 DRC 和连通性。

```sh
cargo run -p pcb-cli -- design --batch --fail-fast < docs/design-global.ndjson
```

### 搜索依据

- 通用路由器按未连接、违例、绕行和过孔情况排列优先级。支持单网、邻近网络组合和多网同时拆线，尝试不同顺序，以真实铜连接岛为端点构造连接树，使用 45° 绕障或跨层网格寻路，再简化路径、复核间距与直角。
- 布局搜索根据相关网络端点、拥塞、器件包围框、板框与间距给单件平移、分组移动、交换和区域重排评分。每次实际移动都要重新连接相关信号。独立布局片段合并后重新计算整组代价。
- 显式差分规则优先。名称互补且确有同层等宽平行铜线时，软件可自动推断附加的监测对。对于两组差分对之间轴向对齐的双串联器件，还会依据端点和通道几何联动调整。推断结果只参与评审，不能替代设计者提供的电气目标。
- 大范围试验出现退化时，搜索器可以只提取其中无错误、能减少线长、线段或过孔的独立网络。恢复其他原走线后排除新冲突，再与已有更优布局组合，重跑全板验收。不会从失败方案中单独截取半个器件扇出或半对差分线。

### 差分布线与回流路径

在「AI 设计任务 → 差分与回流」中查看逐网指标。在「走线与布局」中选择一组差分对和高亮类型，即可对照原板和候选的未耦合区段、参考铜缺口。两图使用相同视口，可以同步放大参考缺口。CLI 的 `baseline` 与 `candidates[].evaluation` 提供相同数据。板级 DRC 只使用原板规则，任务还检查 `policy.differential_pairs` 和自动识别的差分对。要跨任务比较，请保留首次评审的 `policy.differential_pairs` 并在复核时传入。否则自动识别的间距上限可能随几何变化。

- 两端各有两个焊盘时，引擎在同一信号层联合搜索等宽双线，变化出线位置、间距和 45° 转折点。两侧都要避开周围铜箔，也要相互满足净距。支持正交矩形表贴焊盘内偏移落点，完整端帽留在铜面内。锁定线、现有换层和多端支路不参与双端整对替换。
- 常规候选全部受阻时，两排平行端点还可以尝试[成对绕障](routing-workbench.md#同层差分绕障)。候选生成时检查间距矩阵和板边余量，两根线一并送入独立试算。搜索失败不修改原板。
- 两组差分网通过可移动的相同双端元件连接时，可以同时移动两颗器件、收拢上游走线并对齐下游错列焊盘。移动后再按新焊盘位置搜索一次双线出线，保留第一次布线作对照。固定器件时仍可对独立线段和换层做优化。
- 对有 `reference_net` 的差分网，程序在实际填充的参考铜上投影。水平或竖直直线中部穿越局部空洞时，在两侧尝试 45° 绕行，存在等长对齐的另一根线时也会尝试同步绕行。对于两颗过孔之间的独立换层段，先尝试回到同层。通道受阻时可尝试拉直过孔引出并把转折移出避让区。引擎保留实际孔径，不会凭空补出参考平面。
- 位置互不冲突的差分和回流修改可组成新候选。每次试算均从原板重新应用，重铺铜并复查整板 DRC、连通性及各网指标。显式设置 `max_gap` 而省略 `max_uncoupled` 时，允许的未耦合长度为 0。参考铜缺口也按零容差报告，包括过孔周围实际避空的部分。

`pair_analysis[].nets[]` 中的 `uncoupled_spans` 和 `unreferenced_spans` 给出走线 ID、层名、起止坐标 `locations_nm`、长度 `length_nm` 及适用的参考层。每网每类保留前 64 段，完整段数见相应的 `*_span_count`，总长统计不截断。每个网络的同类区段汇总成一条警告，热点定位于第一段。缺少一侧有效走线时，评审会标记检查不完整。参考铜投影只检查中心线下方的填充覆盖，不能判断真实回流电流分布、过孔转换质量或差分阻抗。

### 多端网络与功能区重构

- 遇到混合线宽时，先找两端都落在焊盘上的等宽主干，再按焊盘边界提取自成一段的多端走线。宽度交界在焊盘外或新树需要拆除受保护铜时，跳过这次拆线。每条支路的正、负两网都必须在授权范围内。树搜索支持每侧 2 到 16 个可识别落点，至少一侧有 3 个或更多落点。
- 针对同一封装上的交错引脚，搜索同层连通树、两侧交叉、保留原换层并重接分支、重新安排成对过孔等方案。允许移动的串联或直通器件可与两侧出线一起调整。主干和分支有共同差分网、编辑对象互不重叠时，搜索器直接试算完整方案，即使某一部分单独使用时较差。功能区搜索还可同时重排附近的普通信号器件。
- `search.ordinary_router_skipped` 列出常规整网重布跳过的网络样本，`search.pair_trial_nets` 列出实际进入差分试验的网络。`search.frozen_nets` 从前者中排除已试算的差分网。具体改了哪些对象以候选的 `changes` 为准。

### 怎样阅读分区与回流证据

`uncoupled_by_region_nm` 将原始未耦合长度分为四部分。重叠处按表中顺序归类。四项相加等于 `uncoupled_nm`，分区仅参与比较与定位，所有原始规则继续生效。

| 字段 | 归类依据 |
|---|---|
| `pad` | 中心线落在本层同网的可识别矩形或圆形焊盘内 |
| `branch` | 同一封装两枚同网引脚夹着另一极引脚时，两者之间经过铜线和过孔的最短可识别连接。遇到 T 形接点先分段 |
| `breakout` | 其余位于同层同网焊盘附近的线段。局部矩形向外扩展一个焊盘长边尺寸 |
| `trunk` | 其余部分，包括无法归入上述类别的几何 |

`return_topology` 将投影缺口分为信号过孔避空 `via_clearance_nm`、其余平面缺口 `plane_gap_nm` 和证据不足的 `unknown_gap_nm`。这三项合计等于 `unreferenced_nm`。明细截断、缺少参考面或接触关系不明时，`complete` 会标为假。换层记录 `transitions` 指出参考铜是否连续、存在经两侧局部铜岛验证的金属化连接、没有找到连接，或无法确定。可用桥接对象包括同网过孔与镀通焊盘。`max_bridge_distance_nm` 取各换层点到最近已验证连接的最大平面中心距，须结合未桥接数与未知数阅读。上述统计不计算真实回流电流、时延或阻抗。

[多端集成测试](../crates/pcb-session/tests/multipoint_search.rs) 覆盖混合线宽、锁定延伸段、单边授权和采纳后的复查。

[原生集成测试](../crates/pcb-session/tests/differential_search.rs) 演示在参考铜区有凹口时等长绕行，以及走线锁定或缺少参考平面时保留原板。

### 差分通道让行

[差分通道保护](rules.md#差分通道保护)发现穿线后，任务将侵入信号列入 `search.channel_nets`，优先试算只重布该信号的方案。串联器件间穿线会触发复核，即使单独的差分 SI 工况已通过也会探索。每个候选重新执行 DRC、连通检查和相同的仿真工况。`metrics.channel_crossings` 按差分对、侵入网、板层、规则和受保护器件去重，拆短线段不能提高得分。向其他器件或差分对转移穿线的候选无法通过评审。

省略 `movable` 时，自动搜索还会检查连接侵入信号的双焊盘贴片器件。如果另一个焊盘只接在未锁定的水平或垂直供电干线内部，可尝试沿线滑移、维持同行器件间距或增加一段同层同宽正交支线。该例外只允许把新焊盘接回原干线，不能拆、移、缩窄原有电源铜或新增供电过孔。恢复检查点时会根据原板重新核验权限。

- 设置 `{"policy":{"follow_power_taps":false}}` 可固定这类电源支接器件。`{"policy":{"movable":[]}}` 将任务限定为只布线。手工指定可移动清单时需要同时明确开启 `follow_power_taps` 才能移动合格的支接器件。
- 在本批预算内比较可行的让行布局，再按原有仿真余量、外观目标、过孔、折点和线长等指标评审。只绕行已经满足目标时，调整布局仍须有实际收益才能优先入选。可在 `candidates[].changes.placements` 核对候选位置。

### 搜索边界

常规自动筛选会跳过带电源焊盘的器件、机械接口、锁定器件和板边器件。电源和地的已有独立走线、过孔保持固定。省略 `movable` 时，`task.auto` 默认开启 `policy.follow_ground_pours`。有可重布信号的封装可以带动依靠同层未锁定地铜接地的表贴焊盘。带有地走线或地过孔直接接触的焊盘不适用。每次重铺后复核接地条件和整板连通性。可用 `{"policy":{"follow_ground_pours":false}}` 固定这些器件。指定 `movable` 或用 `task.create` 建立任务时该项默认关闭。

常规整网重布对含锁定铜、铺铜、特殊曲线、混合线宽、不同尺寸过孔或超过 256 个焊盘的网络保守跳过，见 `search.frozen_nets`。差分算子可在不接触受保护片段的前提下局部改动这些网络的等宽直线段。局部布局预选最多 24 个器件。全局搜索从全板分组，每次最多优先探索 6 个功能区，每区最多 12 个器件、6 个备选，一份重布计划最多处理 128 个连接。大型设计可以限定 `policy.nets` 分区域运行。

搜索需要有效板框、网络归属与焊盘几何。软件无法仅凭封装猜出所有机械定位、天线净空、敏感模拟信号、测试点探针可达性或阻抗目标。应通过锁定、禁布区、网络类和允许移动列表表达这些约束。搜索有预算，可能找不到改善，无法证明全局最优。

## 运行示例

在仓库根目录运行以下命令即可在内存中比较保留测试点和内移 1 mm 的两种走法。示例验证推荐项，采纳后运行 DRC 并撤销，不写入板文件。

```sh
cargo run -p pcb-cli -- design --batch --fail-fast < docs/design-workflow.ndjson
```

[完整请求流](design-workflow.ndjson) 使用 `bind` 引用真实任务 ID、修订号和评审指纹。处理自己的板时，在同一进程用 `document.open` 打开副本，用 `document.get` 获取对象。需要自适应搜索时逐行读取结果再生成下一行。

## 谁控制主板

- 桌面操作员创建、评审、采纳或结束任务。附着的 Agent 用 `task.next` 读取任务，通过 `task.auto` 继续搜索或 `task.trial` 追加候选。任务期间禁止普通编辑提案和待审批提案改动该板。操作员手工改板会令任务过期，必须从新基线重新评估。
- 独立 CLI 在同一个 `pcb design --batch` 进程中保存任务。当前任务板不能直接编辑、改规则或保存。可信的批处理控制器可评审、采纳或取消。此限制只管当前会话，不隔离独立进程和文件系统。需要把采纳权留给操作员时使用桌面附着模式。
- 采纳只更新内存，整套布局与走线变更可以一次撤销。另存需要显式调用 `document.save_as`。关闭文档或进程会释放未导出的任务。

## 搜索与复核

1. `task.create` 需要 `objective` 和 `expected_revision`。可选的 `policy.nets` 指定可重布信号，省略时开放可识别的非电源和非地信号。建议明确列出目标网。电源识别使用板上网络类、仿真配置和常用电源地名，自定义电源请在板规则中归类。`policy.movable` 默认空，按位号精确授权。`policy.differential_pairs` 沿用板规则字段，附加检查只在评估副本中生效，同名约束只可收紧。
2. `task.next` 返回 `baseline.hotspots`、`guidance`、`candidates` 和 `remaining_budget`。`guidance.action` 给出当前建议，`nets` 和 `movable` 标出问题网络及直接相连的授权器件。`next_actions` 列出进入评审前缺少的工作。纯走线对照后若仍有未耦合或绕行，应退到布局层重试。遇到 `repair_candidate` 时从失败记录定位问题，提交相对原基线的完整新方案。
3. `task.trial` 接受 `task_id`、`name` 和增量操作。每个方案都从基线出发。`updates` 只改允许移动的器件、独立信号过孔和直线段坐标。纯焊盘封装还允许设置绝对角度 `rotation`，范围 0～359 度，相对原角度只能按 90° 步进。焊盘联动移动，禁止直接修改焊盘。`remove_ids` 和 `add` 允许重布独立直线和信号过孔，新过孔须为有效通孔。新走线必须在允许的信号层上沿用同网原线宽，尚无线段的网络按该层规则选宽。未旋转时平移至少 0.05 mm，每个变动器件必须重布相连网络。同层有尺寸的器件用旋转包围框初筛。图元改名、反向、共线拆分和重复覆盖不会产生新方案。
4. 基线未直接达标时，`task.review` 需要至少 `min_candidates` 个通过 DRC、连通和差分覆盖检查的不同方案，默认 2，范围 2～12。必须有仅重布对照，授权了移动还须有布局重布方案。物理不合格或缺少必需仿真测量的试验只计入预算。可测但未达标的方案可作为比较对照。`max_iterations` 默认 12，范围为候选下限至 32。预算耗尽且覆盖不足返回 `exhausted`。没有改善返回 `no_improvement`，两者均保留原板。
5. 只有 `ready` 状态下的 `recommended_id` 可传给 `task.adopt` 的 `candidate_id`。同时提供 `task_id`、`expected_revision` 和取自 `review_fingerprint` 的 `expected_fingerprint`。提交前重放获选操作、重铺铜、重算指标并核对内容与评审。新增候选会清除评审，基线变化令任务进入 `stale`。`task.cancel` 丢弃任务并保留当前板。
6. `task.checkpoint` 返回基线内容摘要、策略和每次试验的操作。将返回值作为 `checkpoint` 连同当前 `expected_revision` 传给 `task.resume`，仅能在内容相同的板上恢复。恢复会生成新任务 ID 并重算全部试验，需要重新评审。

## 严格几何模式的指标与取舍

以下比较顺序只适用于 `policy.goal="optimize"`。

每个受监控的差分网络分别检查未耦合长度、参考铜投影缺口，每对检查铜长差，允许 0.002 mm 测量容差。即使变化在容差内，新增任何差分或回流警告也会阻止推荐。已连通的板禁止增加过孔。当至少一项差分长度指标改善 0.020 mm 或以上，或未桥接、未知、证据不完整等计数减少时，才允许总走线增长最多 1%、折点最多增加 4 个，并将双端网络绕行增长列为取舍。其他情况要求整板指标均不退化。原板有飞线时，允许为完成连接增加铜线、折点和过孔，仍须满足板级限制、差分检查和全部连通要求。合格候选还必须有实际改善。

验收还会逐网检查主干和焊盘外未耦合长度、平面缺口、未知缺口与最远桥接中心距。缺少桥接、未知换层和证据不完整的计数不允许增加。初次找到可达连接时，之前缺失的距离不会按零距离参与比较。仅修剪焊盘内未配对线段带来的缩短不足以获得推荐。

通过后先依次比较证据不完整的网络数、未知换层数、未桥接数、未知缺口、平面缺口、主干和焊盘外未耦合总长。随后比较原始参考缺口、未耦合总长、各对铜长差之和、过孔数、整板走线总长、折点数和双端网络绕行估算。按序比较，前一项相同时才比较下一项。完整差异见 `comparison.delta`、`tradeoffs` 和 `regressions`。长度单位为 nm。分支网络按去重铜长统计，不能直接推断端到端时延。几何筛选不验证实际阻抗、回流质量或装配公差。
