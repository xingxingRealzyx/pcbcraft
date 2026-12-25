# 从布线要求到整板复核

在「设计 → 设计规则」中编辑板级草稿。在「走线风格」中选择模板，按网络覆盖个别选项。在「总线与匹配」「去耦回路」「目标阻抗」中填写工程数据。先试算草稿，检查每个受影响网络，再应用。命令行和编辑器都读写原生文档的同一份规则。保存时保留已有制造约束。

[走线风格、逐网报告与整理](routing-style.md) · [铜区、热焊盘与泪滴](copper-finishing.md) · [整板验收](design-workflow.md#整板验收) · [线宽与规则试算](ui-ux/Implementation.md#线宽与规则试算)

[S31 有线裸芯片样板](examples/s31/README.md)提供冻结计划、原理图与板图生成脚本、几何检查、临时拆线重布和只读优化复核。可从空目录复现实测流程。

## 先冻结要求

AI 建板前准备[验收计划](examples/design-plan.json)。将最终采用的**完整板级规则**放进顶层 `routing_rules`，包括网络类、作用域、工艺下限、参考面、差分对、风格及例外。用 `pcb project plan` 固定这份计划。建板后用同一个对象设置 `document.rules`，该命令替换整套规则。每次验收和发布逐字段比较保存板图和原计划，`rule_lock.changes` 列出新增、删除、修改。使用布线质量策略、风格、时钟、总线或去耦约束却未提供快照时保持 HOLD。没有这些约束的旧计划仍可复核，报告会标明 NOT_CONFIGURED。

下例是需要合入现有规则的片段。命令行坐标和尺寸均为整数纳米，时间为皮秒，容量为法拉。按器件、叠层及制造条件确定数值。

```json
{
  "routing_quality": {"warnings": "hold"},
  "avoid_acute_angles": true,
  "min_segment_length": 100000,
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

## 布线质量验收

每次整板 DRC 计算同一份 `routing_quality`。默认 `warnings: "hold"` 保留编辑时的警告等级，复核和制造输出会被阻止。旧工程未声明该字段时同样生效，无需改写原计划。选择 `"error"` 还会在整板 DRC 中把警告升级为错误，并保留 `original_severity`。两种策略都要求完整连通、零错误和零未解决警告。规则文件不能关闭此检查。

- `board.drc.valid` 只反映是否有错误。以 `routing_quality.passed` 判定布线质量，按 `by_code` 汇总数和 `diagnostics` 中的网络、对象与坐标定位。锐角、过短线段、差分失耦、回流中断以及其他警告一律需要处理。回流投影缺口也可能来自过孔避空，先查参考面和实际回流结构。
- 即使飞线为零，仍有问题时 `board.routing_plan.next` 返回 `repair`，`board.routing_audit.valid` 为假。指定单网只筛选明细，整板结论保持不变。未完成布线时按工序继续。修复后重铺再复核。
- `info` 不计入错误和警告。多端差分拓扑提示仍须按专项要求补齐显式 SI 工况。只有 [整板验收](design-workflow.md#整板验收) 通过才能交付。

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
- 原生板的单次 `pcb drc`、`board.drc` 和 `board.routing_audit` 检查会先输出诊断，再在布线质量未达标时返回非零退出码。批处理请使用 `"expect":{"/routing_quality/passed":true}` 和 `--fail-fast`。

## 同层差分绕障

在「PCB 工程工具 → 差分对」选择正端起点、正端终点、负端起点、负端终点。试算会显示采用的策略、两根线各自的长度、线长差、线宽和目标线边间距。珊瑚色为正端，青色为负端。修改端点或参数后须重新试算。示例请求中的四个 ID 要换成当前板图中的焊盘 ID，长度单位为 nm。

```json
{"method":"board.route_pair","params":{"ids":["p1","p2","n1","n2"],"layer":"F.Cu","width":200000,"gap":200000,"preview":true}}
```

直连和单一公共通道都无法通过时，布线器会尝试 `coupled_detour`。两个端点组须同向排列，每组两个焊盘共用同一横坐标或同一纵坐标。组间允许错位，焊盘间距也可以不同。分阶段自动布线按行列匹配端点。手工明确指定的起止点会原样保留。AI 协同重布也会在常规候选不可用时尝试这条路径，最终仍由工作流判定能否接受。

两根线保持给定线宽，同步通过水平、垂直和 45° 线段。折弯处错开起折点，以免斜线之间的法向间距变窄。最小铜间距按真实几何检查。仅在测算失耦长度时，45° 平行线的上限取整数纳米网格上第一个不小于 `max_gap` 的可表达间距，差值小于 0.708 nm。板边、间距矩阵、通道保护及整对连通复核仍然生效。

搜索沿起点至终点方向前进，先尝试穿过当前差分走廊的障碍边界，必要时再加入周边边界。两轮合计最多从 24 个障碍边界生成候选，尝试 8192 次转移。所有障碍均参与碰撞检查。该策略不换层、不缩线，也不沿主轴回退。找不到路径时保留原板，可调整周边走线或端点后重试。几何等长不代表阻抗和回流已经通过验证。

### 回归

在仓库根目录运行 `cargo test --locked -p pcb-session --test pair_detours`。[合成测试](../crates/pcb-session/tests/pair_detours.rs)覆盖三种线宽、两种方向和两种端点顺序，每类 12 例。直连、单障碍、交错障碍、错位变间距共 48 例需预览与应用几何一致、线长差为零、无 DRC 诊断且可撤销。另 12 个封死通道必须拒绝且不改板。独立测试还覆盖竖向变间距自动配对、板边余量和间距矩阵。完整板图的 USB 重布可按 [S31 有线样板](examples/s31/README.md) 运行 `python3 trial.py usb`。

## 跨层差分绕障

在「差分对」勾选「换层绕障」，指定绕行铜层、每网最多换层次数、过孔外径和钻孔。默认关闭。打开后仍优先试布同层。若原层和绕行层上各有障碍交错封路，可将每网上限从 2 提高到 4，允许两次绕行。两网始终在同一位置成对换层，最后回到原层。预览中金色圆环为过孔，紫色为绕行层的线段。

```json
{"method":"board.route_pair","params":{"ids":["p1","p2","n1","n2"],"layer":"F.Cu","detour_layer":"B.Cu","max_transitions":4,"width":200000,"gap":200000,"via_diameter":600000,"via_drill":300000,"preview":true}}
```

- 两端焊盘须在同一铜层，满足同层配对的行列与极性要求。须有板框，绕行层须允许两网走线。分阶段自动布线的差分工序也接受 `detour_layer`、`max_transitions`、`via_diameter` 和 `via_drill`。
- `max_transitions` 只接受整数 2、4、6、8，省略时为 2，提供时须同时指定绕行层。两网剩余的通孔名额会进一步限制次数，取较小值并向下取偶数。设为 8 时若换层 2 次即可绕过障碍，软件只添加 4 个通孔。
- 第一次绕行先在每端采样至多六处换层位置，优先缩短宽间距焊盘的失耦引线，再按绕行段跨度从短到长检查至多十二种组合。上限允许更多换层时，搜索会从障碍边界、开口中点和均匀采样中选取至多 64 个纵向位置，每处尝试一对或两对候选孔位。两根线一起沿主轴前进，可在两个端点所在的走线通道间用错开转角的 45° 线段衔接。搜索优先少换层，最多复核十二条额外完整路径，不尝试沿主轴折返或改用第三层。候选耗尽时保留原板。
- 通孔贯穿全部铜层，选择内层绕行也要检查其余层的铜箔和钻孔。按过孔尺寸、间距矩阵和孔距扩大扇出，检查每网可用过孔数、线宽、间距、连通性和声明的线长差与失耦长度上限。指定目标阻抗时，只支持外层微带，绕行层按相同线宽与间距另行估算。

返回 `strategy: "coupled_layer_detour"` 时，`transition_limit` 是生效的每网上限，`transitions` 是每网实际换层次数，`layers` 按经过顺序列出铜层。例如 `["F.Cu","B.Cu","F.Cu","B.Cu","F.Cu"]` 对应每网 4 次，`via_count` 为两网合计 8 个通孔。`segments` 含实际走线及过孔，`lengths_nm` 按正负极顺序给出平面走线总长，不含孔深。两网的过孔层跨相同。回流路径、过孔残桩、时延与阻抗连续性仍须单独复核。

应用时沿用试算参数，将 `preview` 设为 `false`，并将试算返回的版本号传给 `expected_revision`。可运行 `cargo test --locked -p pcb-session --test pair_detours multi_hop` 检查交错障碍、错位端点、宽间距连接器、64 层通孔和失败回滚。

可在空目录用 `pcb design --batch --fail-fast < /path/to/paired-route.ndjson` 重放[交错障碍样例](examples/paired-route.ndjson)。命令会生成 `Paired-route.PcbDoc`，并校验每网换层 4 次、总计 8 个通孔、DRC 有效和零未连接。这是用于测试的几何样例，未绑定产品器件。

### 多板指标回归

运行 `cargo test --locked -p pcb-session --test pair_benchmark -- --nocapture` 可逐板输出 JSON 指标。[多板用例](../crates/pcb-session/tests/pair_benchmark.rs) 在内存中生成 8 张合成板，层数分别为 2、4、6、8、12、16、32、64。每张板在同一份设计中依次布四对线，覆盖交错障碍、错位、变间距和反向端点，线宽在板间轮换 0.16、0.20 和 0.24 mm。双层样板只需同层走线。其余各板的端点层有贯穿走廊的整排障碍，需经指定内层绕行。

回归目标为 64 条连接全部完成、8 张板 DRC 均无诊断、所有正负极按落板线段重算的平面长度差四舍五入后均为 0 nm，累计 112 个通孔。另在每张板的副本上堵死端点层和指定绕行层，32 次拒绝都须保持文档和版本不变。连通数来自前后两次连通检查，故意堵死的工况单独统计。这组数据只描述合成几何测试，无法推断实际产品板的布通率、电气时延或制造良率。

## 交互式蛇形调长

在「等长调节」选择一条未锁定的水平或垂直线段。目标长度指这条线段调整后的总长。设置节距、最大幅度和伸展方向，打开「实时试算」后拖动「蛇形位置」即可预览。0% 和 100% 对应保留两端引线后可移动范围的起点与终点，方向沿原线段的起点到终点。修改参数后旧试算失效，只有应用才会改板。

```json
{"method":"board.tune","params":{"id":"CLK-track-1","length":14500000,"pitch":750000,"amplitude":2000000,"side":1,"position_pct":50,"preview":true}}
```

`id` 为线段 ID，`side` 取 1 或 -1。`position_pct` 取 0 至 100 的整数。指定位置后以 45° 切角折返，按切角后的中心线长度补偿幅度，最多 512 次。返回的 `turns`、`bevel_nm`、`length_nm` 和 `error_nm` 分别为折返次数、切角边长、实际中心线长度和相对目标的有符号误差。省略位置参数会保留旧版直角调长方式。节距不足、空间不足、折返触及同网旁路或新增布线错误时可调整参数重试。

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
