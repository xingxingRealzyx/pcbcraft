# 从布线要求到整板复核

在「设计 → 设计规则」中编辑板级草稿。在「走线风格」中选择模板，按网络覆盖个别选项。在「总线与匹配」「去耦回路」「目标阻抗」中填写工程数据。先试算草稿，检查每个受影响网络，再应用。命令行和编辑器都读写原生文档的同一份规则。保存时保留已有制造约束。

[走线风格、逐网报告与整理](routing-style.md) · [铜区、热焊盘与泪滴](copper-finishing.md) · [整板验收](design-workflow.md#整板验收) · [线宽与规则试算](ui-ux/Implementation.md#线宽与规则试算)

[S31 有线裸芯片样板](examples/s31/README.md)提供冻结计划、原理图与板图生成脚本、几何检查、临时拆线重布和只读优化复核。可从空目录复现实测流程。

## 先冻结要求

AI 建板前准备[验收计划](examples/design-plan.json)。将最终采用的**完整板级规则**放进顶层 `routing_rules`，包括网络类、作用域、工艺下限、参考面、差分对、风格及例外。用 `pcb project plan` 固定这份计划。建板后用同一个对象设置 `document.rules`，该命令替换整套规则。每次验收和发布逐字段比较保存板图和原计划，`rule_lock.changes` 列出新增、删除、修改。使用新风格、时钟、总线或去耦约束却未提供快照时保持 HOLD。没有这些约束的旧计划仍可复核，报告会标明 NOT_CONFIGURED。

下例是需要合入现有规则的片段。命令行坐标和尺寸均为整数纳米，时间为皮秒，容量为法拉。按器件、叠层及制造条件确定数值。

```json
{
  "clock_nets": ["FLASH_CLK"],
  "routing_groups": [{
    "name": "GPIO", "nets": ["GPIO8","GPIO9","GPIO10","GPIO11"],
    "layer": "F.Cu", "min_gap": 150000, "max_skew_nm": 4000000,
    "max_delay_ps": 28, "synchronized": false,
    "corridor_nm": [-17500000,-10000000,-3500000,1000000]
  }],
  "decoupling": [{
    "pad":"U1-11", "capacitor":"C4", "return_pad":"U1-81",
    "ground_net":"GND", "min_farads":9.9e-8, "max_feed_nm":3000000,
    "max_loop_nm":12500000
  }]
}
```

## 分阶段布线

```sh
pcb board routing-plan --open "$board" --result stages.json
pcb board routing-plan --open "$board" --template mcu --result draft.json
pcb board autoroute --open "$board" --params '{"staged":true,"algorithm":"grid","preview":true}'
pcb board routing-audit --open "$board" --result audit.json
```

- `routing-plan` 可接收 `rules` 草稿或一个[模板标识](../rules/routing-profiles.json)。模板只更新列出的字段。命令返回合并规则、未连接数量、测量结果、诊断和建议的下一步。草稿不会改板。
- 在工程工具中选择「自动布线 → 仅试布当前工序」或传 `staged:true`。先处理供电、地和已声明的去耦，再处理时钟、差分对、总线及其他信号。差分时钟按对布线。普通批次需完整连通本阶段，差分和总线一次处理一对或一组。预算耗尽、阻挡、复检出现新错误时整批退出。调整布局、布线走廊或拆线重布后再试。仍可手工布线。
- `next` 依据当前几何判断进度。它无法替代器件朝向、功能分区、机械和接口复核。完成布线后重铺并按计划逐层验铜。单独的工序检查通过不构成制造放行。

## 同层差分绕障

在「PCB 工程工具 → 差分对」选择正端起点、正端终点、负端起点、负端终点。试算会显示采用的策略、两根线各自的长度、线长差、线宽和目标线边间距。珊瑚色为正端，青色为负端。修改端点或参数后须重新试算。示例请求中的四个 ID 要换成当前板图中的焊盘 ID，长度单位为 nm。

```json
{"method":"board.route_pair","params":{"ids":["p1","p2","n1","n2"],"layer":"F.Cu","width":200000,"gap":200000,"preview":true}}
```

直连和单一公共通道都无法通过时，布线器会尝试 `coupled_detour`。两个端点组须同向排列，每组两个焊盘共用同一横坐标或同一纵坐标。组间允许错位，焊盘间距也可以不同。分阶段自动布线按行列匹配端点。手工明确指定的起止点会原样保留。AI 协同重布也会在常规候选不可用时尝试这条路径，最终仍由工作流判定能否接受。

两根线保持给定线宽，同步通过水平、垂直和 45° 线段。折弯处错开起折点，以免斜线之间的法向间距变窄。最小铜间距按真实几何检查。仅在测算失耦长度时，45° 平行线的上限取整数纳米网格上第一个不小于 `max_gap` 的可表达间距，差值小于 0.708 nm。板边、间距矩阵、通道保护及整对连通复核仍然生效。

搜索沿起点至终点方向前进，最多从 24 个障碍边界生成候选，最多尝试 8192 次转移。所有障碍均参与碰撞检查。该策略不换层、不缩线，也不沿主轴回退。找不到路径时保留原板，可调整周边走线或端点后重试。几何等长不代表阻抗和回流已经通过验证。

### 回归

在仓库根目录运行 `cargo test --locked -p pcb-session --test pair_detours`。[合成测试](../crates/pcb-session/tests/pair_detours.rs)覆盖三种线宽、两种方向和两种端点顺序，每类 12 例。直连、单障碍、交错障碍、错位变间距共 48 例需预览与应用几何一致、线长差为零、无 DRC 诊断且可撤销。另 12 个封死通道必须拒绝且不改板。独立测试还覆盖竖向变间距自动配对、板边余量和间距矩阵。完整板图的 USB 重布可按 [S31 有线样板](examples/s31/README.md) 运行 `python3 trial.py usb`。

## 总线与匹配

两端网络使用唯一具名焊盘。多端网络用 `endpoints` 指定测量方向，例如 `{"DQ0":["U1-1","U2-8"]}`。长度和时延复用 SI 的分段路径与实际层高。只要一条路径不可测，组状态即为 `unmeasured` 并阻止验收。时延差只反映所选路径的传播估算。走廊按铜边检查，`via_axis` 为 `x` 时要求对应换层孔的 Y 坐标和层对一致，`y` 则要求 X 坐标一致。

`synchronized:true` 要求折点相对起点的位移及铜层一致。关闭同步后可在两端针序一致的不同间距焊盘间做 45° 扇出。整组试布只生成同层路径，尝试多个折弯位置。若有原有铜路、针序交叉或任一成员不满足约束，保留原板。复杂多端网的其余分支仍须单独连接。以下命令在同一会话里演示试布、应用与复核，未写盘。

```sh
pcb design --batch --fail-fast --open "$board" <<'JSON'
{"method":"board.route_bus","params":{"group":"GPIO","preview":true},"as":"test"}
{"method":"board.route_bus","params":{"group":"GPIO","preview":false},"bind":{"expected_revision":"test#/revision","expected_fingerprint":"test#/trial_fingerprint"}}
{"method":"board.routing_audit"}
JSON
```

## 去耦与阻抗

去耦规则逐条绑定电源脚、独立两端电容和同一器件的回流脚。供电与回流都需要实际铜路。测量优先使用连续走线和孔深，也可用同一平面上完全被铜覆盖的直达线段及短引线。焊盘到金属化过孔可以经过同层、同网的实铺铜。检查器按长度下界筛选过孔，核对线段中心线的完整覆盖和沿途钻孔，计入接入段与换层深度。指定的回流焊盘保持不变。遇到开槽、复杂平面绕行或无法辨认的容量，保留未测原因。报告给出两段长度、提取方法和总和。该测量不包含芯片内部路径或电容本体，也不能确定寄生电感。仍应单独评估电源瞬态。未声明的引脚不自动计为合格。

```sh
pcb board impedance --open "$board" --params '{"net":"USB_DP","negative_net":"USB_DM","layer":"F.Cu","reference_layer":"In1.Cu","gap":170000,"target_ohm":90,"tolerance_pct":10}'
```

该命令使用外层裸微带近似，在两网生效线宽范围及差分间距内反算。省略负端网络则为单端。结果包含估计值、误差、参考面假设和制造范围。只有满足容差时才提供可写入作用域的推荐宽度。单端 `board.route` 和差分 `board.route_pair` 也接受 `target_ohm`，不得再传固定宽度。参考面覆盖、实际扇出、阻焊和板厂叠层公差须另行复核。
