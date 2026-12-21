# 原生 PCB 多层仿真

用 `board.simulate` 检查当前工况或扫描整板的信号、电源、回流、磁近场和温升。仿真只读，支持 PCBCraft 原生 PCB 的 2 至 64 层偶数叠层，离线运行。`passed` 的范围取决于所选模式。单项 SI 保留数值判定，整板扫描另区分复核与阻断。设计仍需经过[布线与规则复核](rules.md)、器件规格核对和样板实测。

在[AI 设计任务](design-workflow.md#达到设计余量后停止)中，可将 SI、直流压降、近场或热仿真加入 `policy.simulations`，同时设定硬限值和余量目标。工作流在每个候选重铺后复算同一组工况，并在采纳前重放验证。

## 先核对叠层

在编辑器中查看叠层，或用 `board.stackup` 读取物理顺序和材料。新建及修改层数限 2、4、6 等偶数，最多 64 层。64 层从顶到底为 `F.Cu`、`In1.Cu` 至 `In62.Cu`、`B.Cu`。没有声明叠层的原生旧板沿用两层，读取原有单层板时仅有顶层，单端传输线和镜像回流使用假定的板外参考面。仿真报告以 `layer_count`、`copper_layers`、`layer_z_nm` 记录实际使用的叠层。

- 每层的 `z_nm` 从顶面向下递增，取顶层 0、底层为板厚、内层为铜箔中面。磁场的三维坐标以向上为正，因此其 z 值为负的层深，单位 mm。深度需要全填或全留空。留空时按板厚等间距分布。新建默认板厚为 1.6 mm 与每层 0.075 mm 累加值中的较大值，64 层默认 4.8 mm。请用板厂确认的真实叠层替换这些初始值。
- `copper_nm` 是本层铜厚。每个非顶层的 `er` 是该层上方、与前一铜层之间的相对介电常数。逐层指定值优先于工况的默认铜厚和介电常数。直流、回流及热仿真会检查相邻铜层不得重叠、铜厚总和须小于板厚。铜厚默认值为 35 μm，使用更薄板材或厚铜时需复核层间距。
- 信号参考网络由 `ground_net` 指定，默认 GND。逐个走线层选取物理距离最近且有该网络填充铜区的其他层。找不到时，传输线和单层走线的镜像回流依次尝试标为 `ground` 的其他层、最近的其他层，并按假定参考面处理。仅设置层用途不会生成地铜或建立导电连接。局部是否有连续铜面须结合 `reference_gaps` 和板图复查。

## 在编辑器中运行

1. 打开原生 PCB，核对板厚、走线和焊盘连接。热仿真、磁近场与片电阻网需要封闭板框。若有覆铜，先重铺，让模型使用最新铜区。
2. 打开「设计 → 信号、电源与热仿真…」。选择单项、「当前工况 · 四项仿真」或「整板扫描」，再选择计算后端。面板会读取板图 `data.parameters.simulation` 中的预设。请核对默认选中的网络和焊盘，它们未必是实际驱动端与接收端。
3. 信号线和负线都从驱动端选到接收端。单端信号在「返回网络」选择「单端」。直流电源填源焊盘，用「＋ 负载」逐项给出电流。用「＋ 热源」录入各器件实际耗散功率。仅看器件发热时，选「稳态温度」并删除全部负载。
4. 点击「运行仿真」。在结果页签查看阶跃响应、逐负载压降及场分布。波形虚线表示激励，实线表示接收端电压。在磁场或温度图上移动指针可以读数。每张图单独缩放色标，比较方案时应核对数值和单位。
5. 点击「导出报告」保存 JSON。更改参数后需要重新运行。板图修订变化后，面板会提示重新仿真并禁用过期报告的导出。

## 从整板筛查到修改走线

「整板扫描」按当前文档修订生成只读报告。结果包括 DRC、直流供电树、各候选信号端点、近场合成、相邻走线、地网络、主电源阻抗和板温。面板可点选铜层网络，按表格中的蓝色链接回到编辑器。地压降和板温图与三维覆盖视图分别展示。未提供工程预设时，面板的 0.1 A 负载和 0.25 W 热源为演示值。

`mode=board`、`rails`、`sweep`、`ground`、`pdn` 读取文档的仿真预设。显式参数覆盖同名预设，传入 `null` 可清除选项。求解器按模块报告失败原因，部分模型不支持当前板图时可继续检查其他项。`mode=all` 沿用单一工况的四项计算。下列批处理请求适用于已预设主负载、信号端点和器件功耗的原生板。

```json
{"method":"board.simulate","params":{"mode":"board","backend":"auto","duration_s":1800,"frames":24,"probe_samples":129}}
```

- `coverage.nets` 枚举板图中的具名铜网络。每行列出已计算模型、图元数、复核原因与参考铜投影缺口。只有布局检查、没有电气解的网络归入未覆盖。未分配网络的焊盘与原理图单引脚占位项不进入分母。
- `coverage.tested` 表示至少有一种电气结果的网络数。逐端点完整度另见 `sweep.tested_paths`、`total_paths`。只要有推断的驱动端、未知负载、投影缺口等，界面就会提醒复核。
- `complete` 表示各模型具备当前代码要求的输入和计算结果。`models_passed` 汇总各模块判定，部分模块会将缺失数据视为未通过。整板 `passed` 还要求范围完整、无待复核网络、无 DRC 告警。任何数值都不能替代器件模型、实测和法规测试。

### 供电网络和地回路

主电源用 `net`、`source` 和 `loads` 指定。可在 `rail_cases` 中显式提供多个含源和负载的工况，同名项替换主电源预设。未明确的电源方向按网表引脚、器件及连接器信息推断，标为 `inferred`。用 `rail_loads` 指定附加支路电流，同一焊盘的附加预算覆盖原电流。未填写的外设保持未知。多源按互斥工况分别求解，同一工况下的并联负载一起计算。

```json
{"method":"board.simulate","params":{"mode":"rails","copper_temp_c":50,"rail_loads":[{"pad":"J3-2","current_a":0.1},{"pad":"J5-2","current_a":0.25}]}}
```

显式指定 `rail_links` 时会替换全部自动推断的跨网连接。每项有输入焊盘 `input` 和输出焊盘 `output`。上游电流按下游电流乘 `ratio` 加 `quiescent_a` 计算，两者默认 1 和 0。供电图拒绝环路，独立供电组合最多 128 组。`scenarios` 列出各网各源的结果，`runs` 给出同时存在的组合，`paths` 累加沿途各网铜压降。该和不含器件压降、稳压器转换或电缆阻抗，不能当作负载端电压。

`mode=ground` 使用铜区、走线、焊盘和孔壁逐层构造片电阻网。面内电导按该层铜厚和每条网格边的铜覆盖比例计算，层间仅通过实际跨接的金属化孔导电。默认按主电源器件及负载器件的最近地脚匹配。手动填写 `ground_source` 和 `ground_loads` 可直接指定回流焊盘与电流。必须为同一工况列全各路，单独提供的 `rail_loads` 不自动并入地回路。地网络默认 GND，上限 `ground_limit_mv` 默认 10 mV。报告含收敛残差及损耗。网格可能漏掉窄缝或小铜颈，连通性仍以原始几何检查为准。

整板结果的「回流」页可切换已连通的铜层并读取层深和压降。`ground.layer_grids` 中每个条目包含 `layer`、`z_nm`、`mv` 和 `mask`。层内只读掩码为真的单元。`unreached_layers` 列出与回流源不连通的层，这些层没有求解电位。旧报告使用的 `top_mv`、`bottom_mv` 及对应掩码仍保留。单层板的底层数组为空。用 [CLI 场投影](cli-render.md) 可将选定回流网格投影到三维板面。

`reference_gaps` 逐段计算信号中心线在所选参考层地铜区之外的长度和坐标。该几何投影不计同层地线、缝合孔、跨接铜和频率相关的电流分布。

### PDN 阻抗与去耦

`mode=pdn` 对所选电源建立集总模型。供电端为串联 RL，各两端去耦器件形成并联的串联 RLC 支路。按 1 kHz 至 100 MHz 的 201 个对数采样点查找阻抗峰值。负载电流在指定时间内线性爬升，之后恒定，用后向欧拉法求解瞬态，在斜坡终点显式采样。纹波预算除以阶跃电流得到阻抗目标，频域和时域分别判断。

```json
{"method":"board.simulate","params":{"mode":"pdn","net":"+3V3","pdn":{"step_a":0.1,"rise_ns":10,"window_us":2,"ripple_mv":30,"max_bypass_mm":3,"source_mohm":35,"source_nh":3,"esr_mohm":20,"esl_nh":0.8,"capacitors":{"C1":{"farads":1e-7,"esr_mohm":25,"esl_nh":0.6}}}}}
```

示例为假设值。位号覆盖支持容量、ESR 和 ESL。电容必须直接跨目标电源和参考地。预设使用标称容量，未建模直流偏压、控制环或封装，也没有从走线提取高频寄生参数。因此只改走线后，集总阻抗曲线可能不变。另按直线最近电容计算供电侧铜路径并标记不可解或超长项，`dedicated_bypass` 单列 VCAP 电容。电容安装与回路寄生可参考 [Analog Devices AN-136](https://www.analog.com/en/resources/app-notes/an-136.html)。

### 供电优化和撤销

自动布线未指定网络顺序时优先处理电源和地，然后处理已声明差分对和其他信号。可传 `power_first=false` 关闭。电源优化依次检查局部最小线宽、`rail_min_width_nm`、电压预算及 `rail_rise_c` 温升预算。按走线所在层铜厚估算线宽下限，内层系数取 0.024，外层取 0.048。温升估值采用[历史 IPC-2221 经验曲线](https://www.digikey.com/en/resources/conversion-calculators/conversion-calculator-pcb-trace-width)，仅作筛查。

在整板结果「供电」页选「预览优化」，查看压降、受限理由、地回路和参考铜缺口变化。可勾选重布压降超限最严重的一路。默认只加宽，重布起始线宽 0.45 mm，支持指定寻路网格和过孔尺寸。整网重布会跳过含锁定铜、附加属性、曲线或本网络铺铜的路径。CLI 必须显式提供 `preview`。

```json
{"method":"board.optimize_power","params":{"preview":true,"nets":["+5V_BEC"],"rail_loads":[{"pad":"J3-2","current_a":0.1},{"pad":"J5-2","current_a":0.25}],"copper_temp_c":50,"reroute":true,"reroute_width_nm":475000}}
```

确认后使用相同工况、同一文档 ID、`preview=false` 和预览的 `expected_revision`。最多进行五轮加宽、256 次候选间距检查。提交前重铺铜区并重跑 DRC、连通性和直流校验。某路最大压降上升、原先通过的地回路超限或不可解、指定关键信号或差分对投影缺口增大时撤回。普通信号的缺口变化和未达到目标的段保留在报告中，部分改善仍可由用户选择应用。桌面计算在修订快照上执行，提交时再次校验版本，整次变更可一次撤销。界面会自动重新运行整板筛查。CLI 使用者应再次请求 `board.simulate` 并复核所有信号、近场和温升。


## 复现一根铜走线的压降

在仓库根目录使用已构建的 CLI。若还没有可执行文件，且本地已有 Cargo 依赖缓存，可先运行 `cargo build --offline -p pcb-cli --bin pcb`。批处理每行接收一条 JSON 请求，整个示例只在内存中新建板图，不保存文件。板图几何使用整数纳米，仿真参数按字段名标注的单位填写。

```sh
PCBCRAFT_KICAD_CLI=/nonexistent target/debug/pcb design --batch <<'JSON'
{"method":"document.new","params":{"kind":"pcb","name":"Strip.PcbDoc"}}
{"method":"board.outline","params":{"w":20000000,"h":10000000,"board_thickness_nm":1600000}}
{"method":"object.add_many","params":{"objects":[{"id":"S","type":"pad","net":"P","layer":"Top Layer","x":-5000000,"y":0,"w":600000,"h":600000,"shape":"rect"},{"id":"L","type":"pad","net":"P","layer":"Top Layer","x":5000000,"y":0,"w":600000,"h":600000,"shape":"rect"},{"id":"T","type":"track","net":"P","layer":"Top Layer","x":-5000000,"y":0,"x2":5000000,"y2":0,"width":1000000}]}}
{"method":"board.simulate","params":{"mode":"pi","backend":"cpu","net":"P","source":"S","loads":[{"pad":"L","current_a":1}],"copper_um":35,"max_drop_mv":4}}
JSON
```

查看最后一行的 `result.pi`。10 mm 长、1 mm 宽、35 μm 厚的铜条在模型中电阻为 4.926 mΩ。负载为 1 A 时，`max_drop_mv` 应为 4.926，`copper_loss_w` 应为 0.004926。压降超过 4 mV，所以 `status` 为 `solved` 且 `passed` 为 `false`。把输入的 `max_drop_mv` 改为 5，再运行同一组命令，压降保持不变，判定变为通过。

也可将最后一条请求替换为下面这行，分别把同一铜条当作测试信号线和供电线，检查四项计算。热源数组为空，因此热输入只含 0.004926 W 铜损。信号电流与直流负载是两个独立的测试条件。

```json
{"method":"board.simulate","params":{"mode":"all","backend":"cpu","net":"P","source":"S","loads":[{"pad":"L","current_a":1}],"copper_um":35,"max_drop_mv":5,"signal_net":"P","from_pad":"S","to_pad":"L","dielectric_mm":1.5,"heat_sources":[],"probe_samples":33}}
```

## 请求字段和后端

`board.simulate` 的参数直接放在 `params` 下。多文档客户端应传 `document_id` 和 `expected_revision`，避免拿另一张板或旧修订求解。界面列出同网内至少两个具名焊盘的网络。命令行可用网络内唯一的焊盘名或对象 ID。

| 参数 | 含义与默认值 |
|---|---|
| `mode` | `all` 默认为一组工况同时运行四项。`board` 执行整板扫描，可单独调用 `rails`、`sweep`、`ground`、`pdn`。基础单项为 `si` 信号完整性、`pi` 直流电源、`emc` 磁近场、`thermal` 稳态温度 |
| `backend` | `auto` 默认对磁场、热场尝试 Metal，调用失败时回退 CPU 并在对应子报告的 `fallback` 记录原因。`cpu` 只用 CPU。`metal` 要求所选场计算能调用 Metal，失败即报错 |
| `signal_net`、`from_pad`、`to_pad` | SI 与磁近场必填。两个端点应在同一网络且不同 |
| `negative_net`、`negative_from_pad`、`negative_to_pad` | 差分负线或显式返回路径，三个字段一并给出。网络需与信号网络不同。单端镜像回流时省略全部三个字段 |
| `er`、`dielectric_mm`、`copper_um` | SI 使用相对介电常数、到参考面的介质厚度及铜厚。命令行省略时依次取 `rules.stackup` 的 `er`、`height`、`thickness` 并换算单位，缺省取 4.3、1.5 mm、35 μm。多层板按信号层和参考层的深度差取间距，层属性优先于工况默认值。直流与热模型默认 35 μm |
| `source_ohm`、`load_ohm`、`load_pf` | SI 每线的源电阻、负载电阻、负载并联电容，默认 45 Ω、45 Ω、3 pF |
| `driver_model` | 可选的[两点驱动模型](#驱动与参考面可信度)，与 `source_ohm`、`step_v`、`rise_ns` 互斥 |
| `step_v`、`rise_ns` | 阶跃总幅度及 10% 至 90% 上升时间，默认 3.3 V、0.8 ns。差分激励两线各施加一半幅度，极性相反 |
| `max_overshoot_pct`、`max_skew_ps` | SI 过冲和传播偏斜上限，默认 10%、20 ps |
| `net`、`source`、`loads` | 供电网络、源焊盘和 1 至 1024 个负载。每项形如 `{"pad":"U1-19","current_a":0.08}`，电流非负。仅做热仿真时可省略负载 |
| `pi_model`、`sheet_cells` | 缺省时按供电网络自动选择。可传 `"sheet"` 强制采用片电阻网，或直接指定长边网格数（64 至 512 的整数）启用该模型。参数适用于带电流负载的直流和热仿真，以及整板和供电扫描 |
| `via_plating_um`、`max_drop_mv` | 孔壁镀铜厚度和相对源焊盘的压降上限，默认 20 μm、20 mV |
| `heat_sources` | 最多 1024 个器件热源。每项形如 `{"reference":"U3","watts":0.3}`，位号唯一。填器件损耗，供电网络铜损由求解器另计 |
| `ambient_c`、`convection_w_m2k`、`max_temp_c` | 环境温度、每一面的对流换热系数及最高板温限值，默认 25 °C、10 W/(m²·K)、70 °C |
| `signal_current_ma`、`probe_mm`、`probe_samples` | 回路电流、探头距板顶面的高度和正方形网格每边采样点数，默认 10 mA、2 mm、129。高度 0.05 至 100 mm，每边 9 至 257 个点 |
| `max_field_ut` | 探测平面上的磁通密度峰值上限，默认 1 μT |

SI 和直流电阻网络始终在 CPU 求解。Metal 需要在 macOS 本机构建时成功编入辅助程序，运行时有可用的 Metal 设备。实际执行后端见各子报告的 `backend`。在不同机器间复核数值时，建议固定 `cpu`，并显式传入材料参数和工况。

## 数值模型和判定边界

电路模型按同网铜图元建立中心线网络，在交点、分支和焊盘接触处分割直线。共线重叠段按最大宽度计一次，焊盘和铜边接触按理想等势接点连接，不同铜层投影交叉处保持电气隔离。通孔、盲孔、埋孔和微孔都在声明跨度内按相邻铜层分段。贯穿过孔可以在中间层接入，未跨越的层没有导通。金属化焊盘若显式声明 `layers`，则仅在列出的铜层形成焊环。例如四层板上仅列 `F.Cu` 与 `B.Cu` 的焊盘，孔壁连接两外层，不与内层走线接触。宽铜内横向电流分布、长距离侧向重叠和局部电流拥挤均无法从中心线准确推算。

自定义多轮廓焊盘、无钻孔的多层焊盘、非金属化导电孔或未离散化曲线会使电路模型拒绝建图。信号中心线不支持以覆铜代替走线。直流电源网络有铺铜时，按下文的片电阻网求解。`mode=thermal` 配置正负载电流后计入导体发热，空 `loads` 只估计器件发热。

### 信号完整性

在两个焊盘之间选取最短电气走线。等势焊盘内的理想连接不计入传输线长度，开启支路反射时主路径长度保持一致。磁场轮廓和去耦布线路径按几何长度选取。按线宽和叠层计算带铜厚修正的 [Hammerstad–Jensen 微带模型](https://qucs.sourceforge.net/tech/node75.html)。线宽与介质厚度之比需在 0.01 到 100 之间，铜厚须小于介质厚度。同层平行重叠区按实际边距估算每线奇模阻抗，参考 [NI Ultiboard 用户指南第 188 页](https://download.ni.com/support/manuals/374488a.pdf#page=188)。过孔以路径上实际经过的各段深度差和相应介电常数累加时延，阻抗沿用相邻线段的近似值。连续穿过多个间隔的同一过孔只计一次。

多层板按信号层与参考层的 `z_nm` 差近似微带介质厚度。跨越不同介质时，用厚度加权调和平均 `ΣΔz / Σ(Δz / εr)` 估算这两层之间的等效相对介电常数。这个近似忽略中间铜箔的局部屏蔽。内层也使用单参考面等效微带，未建模双参考面带状线或跨层耦合。可在「分层传输线参数」或 `si.stackup.sections_by_layer` 核对参与求解的走线层、参考层、间距、铜厚、介电常数和 `reference_assumed` 假定标记。

求解器级联无损传输线的 ABCD 矩阵，对平滑阶跃作[傅里叶级数数值反演](https://www.columbia.edu/~ww2040/FourierSeries1992.pdf)。`positive` 和可选的 `negative` 各列出 `length_mm`、`delay_ps`、`sections`、`coupled_mm`、`min_gap_mm` 和 `via_count`。`time_ns`、`input_v`、`voltage_v` 逐点对应。过冲相对接收端稳态值 `steady_v` 计算。差分 `delay_ps` 取较慢一线的传播时间，`skew_ps` 取两线传播时间差的绝对值。

标称数值检查时间窗内的 `overshoot_pct` 和 `skew_ps`。`undershoot_pct` 单独报告。单路径模型默认忽略支路反射，可用下文的 `branch_load_pf` 启用树状支路。模型忽略损耗、封装、连接器、参考面断裂及完整多线串扰。两条差分路径均需连通。

#### 驱动与参考面可信度

用 `si.verdict.nominal_passed` 查看原始过冲与偏斜是否达标。在单路径 `si.passed` 和整板扫描的 `si_passed` 中，数值超限或额外的接收端阻断都会返回 false。验收读取 `verdict.level` 和 `verdict.action`，保留失败读数供复核。整板扫描按路径返回相同的 `verdict`、`driver` 和 `reference_analysis`。

| 判定和动作 | 触发条件 | 评审行为 |
|---|---|---|
| WARNING · `review` | 驱动依赖估算或外推、限值使用默认值、多端网缺少支路模型、参考面不确定，或接收电平处于未定义区间 | 提示复核。估算过冲本身不触发重布 |
| WARNING · `optimize` | 驱动有依据、负载明确、参考面稳定且必要支路已建模，过冲超过明确的筛查值 | 可试算端接或走线改进，保留复核提示 |
| ERROR · `block` | 差分偏斜超限、可信的接收端功能风险，或有充分依据的过冲违反显式硬约束 | 阻止验收并检查相应工况 |
| UNKNOWN · `block` | 硬约束缺少可信依据，或指定的接收时窗超出波形覆盖范围 | 先补充依据或修正工况 |
| PASS · `none` | 可信工况在所检查的范围内达标 | 完成本次模型筛查 |

默认用 `max_overshoot_pct` 作过冲筛查。要求过冲作为硬约束时，在同一工况显式填写该限值和 `require_overshoot: true`。旧工况只有筛查值时按上述分级处理。复用计划前须逐项核对硬约束，修改计划应保留原指纹。路径断开、求解失败、输入无效或必测端点缺失仍会阻断。工作流独立检查显式收紧的余量目标、回流、差分通道和制造条件，见[设计任务](design-workflow.md)。

单项 `si` 或 `all` 请求可以给出下面的参数。扫描时把驱动写在各自的 `signal_cases[]` 内。示例数据纯属合成，只说明格式。

```json
{
  "mode": "si", "signal_net": "CLK", "from_pad": "TX-1", "to_pad": "RX-1",
  "load_ohm": 100000, "load_pf": 6, "max_overshoot_pct": 10,
  "driver_model": {
    "kind": "thevenin", "device": "Example buffer", "from_pad": "TX-1",
    "source_kind": "measurement", "source_ref": "Synthetic fixture A",
    "conditions": "3.3 V, 25 °C, fast drive", "rise_ns": 0.8,
    "points": [
      {"current_ma": 0, "voltage_v": 3.3},
      {"current_ma": 10, "voltage_v": 2.9}
    ]
  }
}
```

- 用同一工况下向负载输出的两组电流、电压拟合戴维南源。上述数据得到 40 Ω、3.3 V。电流增加时电压应降低。显式指定接收端 `load_ohm` 和 `load_pf`。稳态负载电流落在两点之外会标记 `extrapolated`。差分还须在模型内给出匹配的 `negative_from_pad`，并在工况中指定偏斜限值。两侧共用驱动参数。
- `source_kind` 允许 `datasheet` 或 `measurement`，另填具体器件、资料页码或记录编号、工作条件及 10% 到 90% 上升时间。软件检查输入结构、端点和拟合范围，无法认证出处、实际驱动档位和负载。该线性模型忽略封装寄生和驱动非线性。单填源阻抗或沿速仍按估算处理。
- 标称解保留原参考层。对主路径和支路按已填充铜区的中心线投影分段，只有存在更近电源铜的区段才在对照解中使用理想交流参考。查看 `reference_analysis.regions` 的层名、距离和覆盖率，`alternative` 为相同激励下的重算结果。缺少可比较区域时没有对照数值。任一限值的判定翻转标为 `sensitive`。缺少可用地、覆盖缺口、内层近似等会记录原因，未翻转但存在疑点时为 `uncertain`。其余为 `stable`。
- 对照解不覆盖标称结果。电源面实际交流阻抗、去耦效果、跨层回流连续性以及完整电磁场仍需单独验证。

#### 接收端功能筛查

在单端 SI 参数或扫描的 `signal_cases[]` 中选填 `receiver_model`。模型只作用于匹配的 `to_pad`。未提供时 `verdict.receiver` 为 null，软件不会根据网络名推断门限、采样时刻或速率。以下合成数据用于演示字段，实际设计需填写接收端资料及相应工况。

```json
{
  "receiver_model": {
    "role": "data", "to_pad": "RX-1", "device": "Example input",
    "source_ref": "Synthetic fixture B", "conditions": "3.3 V, 25 °C",
    "vil_v": 0.8, "vih_v": 2.0,
    "sample_ns": 3.0, "setup_ns": 0.5, "hold_ns": 0.2
  }
}
```

- 数据输入以源端阶跃首次达到半幅为时间零点。填写相对于该时刻的接收采样时间，以及建立和保持要求。在 `[sample_ns − setup_ns, sample_ns + hold_ns]` 内检查两端插值及区间采样点。预期为高电平时出现确定低电平判为风险，进入未定义区间提示复核。
- 时钟输入使用 `role: "clock"`，省略三个时间字段。检查一次上升激励中是否跨越保证高、低电平后再次回落，或全程保持低电平。仅在未定义区间内回摆需复核。
- `receiver.nominal_status` 保留模型输出，`receiver.status` 结合驱动及路径依据决定是否阻断。证据不足时从模型推测的额外边沿或采样违规只提示复核。单次上升阶跃无法验证完整位流、下降沿、接收器滤波、抖动或未建模外设。

### 直流电源

以源焊盘为零压降参考，按 20 °C [铜电阻率](https://www.copper.org/publications/pub_list/pdf/a1360.pdf#page=9) 取 `ρ = 1.7241 × 10⁻⁸ Ω·m`。直线电阻为 `ρL/(wt)`。孔壁电阻为 `ρH/[πp(d+p)]`，其中 H 为该段跨越的两层之间的深度差，p 为镀层厚度，d 为按成品孔径处理的钻孔直径。使用雅可比预条件共轭梯度法求解基尔霍夫节点方程，并检验铜损与各负载电流乘压降之和是否一致。

`loads[].drop_mv` 给出逐负载压降。输出 `max_drop_mv` 是计算值，`limit_mv` 是输入限值。纯走线默认 `model=centerline_dc`，其 `segments` 含图元 ID、端点、层、电阻、电流和损耗。孔段及走线用 `layer_from`、`layer_to`、`z_from_nm`、`z_to_nm` 标明跨度，`copper_um` 对孔段表示镀层厚度。分段 `drop_mv` 按起点压降减终点压降取符号，`current_a` 同号。分析发热可按 `loss_w` 从大到小定位。`trace_loss_w` 与 `via_loss_w` 之和为 `copper_loss_w`。单网直流求解忽略供电内阻、返回地压降和频率响应。默认按 20 °C 计算，可指定统一铜温，整板模式支持电热迭代。

若负载存在但无法从源焊盘到达，`status` 为 `disconnected`，`unconnected_pads` 列出断开的焊盘，`max_drop_mv` 为 `null`，判定失败。该工况下热报告仅计器件功耗，也会标记失败。焊盘不存在或名称有歧义会直接报错。

#### 含电源铜区的片电阻网

目标电源网络有普通铜区时自动启用 `model=sheet_dc`。只有泪滴或只有其他网络覆铜时保留纯走线的默认模型。若要比较两版布线，建议对两板使用相同叠层、源、负载、铜温和网格参数，均设 `pi_model="sheet"`。例如主干走线和局部电源铜均可运行下列工况，实际网络及焊盘名请按板图替换。

```json
{"method":"board.simulate","params":{"mode":"pi","backend":"cpu","pi_model":"sheet","sheet_cells":240,"net":"P","source":"S","loads":[{"pad":"L","current_a":1}],"copper_um":35,"max_drop_mv":5}}
```

按原始几何确认负载和电源在同一实铜连通分量后，逐层合并重铺后的填充多边形、走线、焊盘和孔环。每个网格单元以 4 × 4 个子样本表示铜的并集。相邻单元的电导按共享边上的通铜宽度、层铜厚及两单元中心距计算。焊盘端口以内切圆作为等势接触区。层间只通过实际金属化孔壁电阻导通，过孔未跨越的层及未声明焊环的内层不接入孔壁。

- 默认按 0.10 mm 目标步长将板框长边分为 96 至 384 格。查看 `pitch_mm` 的横、纵实际步长、`rows`、`cols`、`plane_count`、`via_count`（过孔）、`barrel_count`（含跨层金属化焊盘）、`residual_a` 和 `iterations`。后两项用于判断代数求解的收敛性。铜颈、窄缝、接点相对步长较小时，应加密网格比较压降、铜损和热点位置。实际开路会返回 `disconnected`，几何连通但网格无法解析会报错，不会退回中心线估算。
- `peak_current_density_a_mm2` 是各网格边法向平均电流密度和孔壁平均电流密度的最大值。`current_hotspot` 给出该边的两层名、端点、绝对电流和有效截面积。全零负载时热点为空。该量受网格和接点近似影响，用于定位待检查区域，不能证明局部温升或允许载流能力。
- `sheet_loss_w` 含同层铜区、走线及焊盘损耗，兼容字段 `trace_loss_w` 返回同一值。再加孔壁损耗得到 `copper_loss_w`。热网格与整板扫描共用分箱后的 `segments`，每项含同点 `from_nm`、`to_nm` 与 `loss_w`。多片铜并联时无法把网格电流唯一分给某条走线。`rails.tracks` 以 `width_check=rule_only` 标明仅检查显式线宽底限，电流和温升建议线宽留空，需另查电流密度和温度场。

### 磁近场

用[有限直导线的毕奥–萨伐尔积分](https://openstax.org/books/university-physics-volume-2/pages/12-2-magnetic-field-due-to-a-thin-straight-wire)叠加准静态磁场。显式返回线按反向电流处理，收发两端以直线闭合。省略返回线时，多层板上的同层走线在所选参考层构造理想镜像，双层板向板内偏移 `dielectric_mm` 构造理想镜像，默认取 1.5 mm 与板厚中较小者。信号换层时要求有已铺参考铜区，具体闭合条件见下文。在 `all` 模式下同一返回线也会被 SI 当作差分负线，单端信号配独立回流时应分开运行两项。

`return` 标明回流假设，`loop_area_mm2` 是回路矢量面积的模。`field_ut` 为板框包围盒上方各点的磁通密度模值，`rms_ut` 是空间均方根。`peak_ut` 与 `limit_ut` 比较，峰值位置见 `peak_xyz_mm`。网格可能漏过局部峰值，可提高采样密度复核。该模型未求解共模电流、外壳、线缆、远场辐射或抗扰度，不能判定 EMC 法规符合性。

### 稳态温度

使用二维有限体积法。板框包围盒长边分约 64 格，每格用 4 × 4 子采样估算板材、孔、各层走线、焊盘外接矩形与填充铜区的覆盖率。面内导热按铜 400 W/(m·K)、FR-4 0.23 W/(m·K) 估计，材料取值参考 [TI AN-2020 表 1](https://www.ti.com/lit/an/snva419c/snva419c.pdf#page=4)。同一铜层的重叠铜区只计一次，再按各层实际覆盖率和铜厚合计面内导热。通孔贯穿板材，盲埋孔只在相应层扣除铜覆盖，未单独求解孔壁的厚度方向热流。模型假定同一位置各层等温、两个外表面对流、板边绝热。打开「温升」页的「按层统计覆铜面积」或查看 `thermal.layer_coverage`，可核对每层深度、铜厚和网格估算的铜面积。

器件功耗分布在封装投影内。有负载时，将该供电网络的焦耳热沿铜段和孔位加入网格。`total_power_w` 等于 `component_power_w` 加 `copper_loss_w`。Metal 路径先做 2500 步预迭代，随后与 CPU 路径一样使用双精度共轭梯度求解，检查残差 `residual_w` 及输入功率与散热功率之差 `balance_error_w`。

判定比较最高板温 `max_temp_c` 与 `limit_c`。`hotspot_mm` 给出最热单元中心，`mean_temp_c` 是按有效板面积加权的平均值。狭窄铜桥和小热源可能受网格分辨率影响。模型未计算芯片结温、辐射或气流场。需要上电温升曲线时设置 `duration_s` 和 `frames`，见下文。

## 整板信号扫描、串扰与合成磁场

`board.simulate` 的 `mode=sweep` 单独执行信号扫描，`mode=board` 包含相同的 `sweep` 结果。以下为 Swift F405 样板的示例工况。示例值用于模型对比，实际工程需要依据驱动器、负载和叠层调整。

```json
{
  "method": "board.simulate",
  "params": {
    "mode": "sweep",
    "backend": "auto",
    "ground_net": "GND",
    "branch_load_pf": 0,
    "probe_mm": 2,
    "probe_samples": 129,
    "signal_current_ma": 10,
    "max_field_ut": 1,
    "coupling_gap_mm": 0.5,
    "coupling_length_mm": 1,
    "signal_cases": [
      {
        "signal_net": "USB_DP", "from_pad": "U1-45", "to_pad": "J1-B6",
        "negative_net": "USB_DM", "negative_from_pad": "U1-44", "negative_to_pad": "J1-B7",
        "source_ohm": 45, "load_ohm": 45, "load_pf": 3, "rise_ns": 0.8, "step_v": 3.3
      },
      {
        "signal_net": "SPI_SCK", "from_pad": "U1-21", "to_pad": "U2-13",
        "source_ohm": 33, "load_ohm": 1000000, "load_pf": 5, "rise_ns": 2, "signal_current_ma": 4
      }
    ]
  }
}
```

### 选择网络与端点

扫描按焊盘、走线、过孔和铜区的非空网名建表。电源类、参考地、指定电源工况及常见电源网名默认列入 `excluded`。可用 `signal_include` 和 `signal_exclude` 两个字符串数组强制纳入或排除网络。显式指定的信号也会纳入。扫描仍会检查其他候选网。

- `signal_cases` 的每个条目定义一个主信号网络，可附带差分负线。一个差分对只写一次。条目覆盖同名的顶层信号工况，未填写的电气参数沿用全局值。差分规则也可识别配对。焊盘允许使用唯一名称或图元 ID。
- 扫描时把驱动、接收器和过冲硬约束放入对应的 `signal_cases[]` 条目。逐路径检查 `verdict.action`。仅需复核或建议优化的网络显示 `status=review`，覆盖完整且没有其他阻断时允许 `sweep.passed=true`。指定时窗未覆盖或硬约束无法判定时，相关路径不计入已测覆盖。包括其他物理模型的 `mode=board` 仍要求没有待复核网络。
- 缺少驱动端时，程序优先选 U 开头的焊盘，其次选 J 开头的焊盘，并标记 `source_assumed`。缺少主接收端时，选直线距离最远的同网焊盘。请核对方向，尤其是双向总线、时钟、输入脚和被动器件。
- 每个驱动端分别对其余焊盘做阶跃响应和磁近场计算。差分主端点按两线共同激励，其他端点按单端扫描。双向总线可交换驱动端另跑一次。振荡器和模拟网的阶跃扫描仅用于比较铜路，无法验证电路功能。

### 树状支路反射

在 `sweep` 和 `board` 中，`branch_load_pf` 默认 0。单路径 `si` 和 `all` 只有在显式传入该参数时才启用支路模型。0 表示额外焊盘开路，正数表示为每个额外焊盘指定相同的并联电容，单位为 pF。每次只在当前接收端施加指定的电阻和电容。

程序合并等电位接点，从叶节点向主路径用[传输线 ABCD 矩阵](https://qucs.sourceforge.net/tech/node61.html)折算各支路的输入导纳，再于分叉处并联。开路支节也有传播和反射效应。主路径报告与支路长度 `branch_length_mm` 分开统计。闭环或并联铜路超出树状模型时会记录 `si_error`，保留其他端点及近场的独立结果。

### 近端与远端串扰

`couplings` 按层和网络对列出同层平行走线的总重叠长度、最小边距与图元 ID。默认筛选边距不超过 0.5 mm、累计平行长度至少 1 mm 的线对。指定差分对内部的相邻关系已在差分模型处理。用 `coupling_gap_mm` 和 `coupling_length_mm` 更改筛选值。

对同宽线对，使用 [Steer 第 5.6 节的 Hammerstad–Jensen 对称耦合微带模型](https://eng.libretexts.org/Bookshelves/Electrical_Engineering/Electronics/Microwave_and_RF_Design_II_-_Transmission_Lines_%28Steer%29/05%3A_Coupled_Lines_and_Applications/5.06%3A_Formulas_for_Impedance_of_Coupled_Microstrip_Lines)计算偶模与奇模参数。按累计重叠长度和最小边距等效成一段直线，两线均采用全局源阻及负载，一条输入全局阶跃，另一条保持静默。用两种模式响应之差的一半估算静默线的近端与远端干扰，`crosstalk.next_mv` 和 `fext_mv` 给出绝对峰值。此筛查忽略铜厚、过孔、其他网络同时切换及其余互连。估算值可用于排序和对比布局，需结合实际噪声裕量复核。

两网各自保持固定线宽且两线宽度不同时，`asymmetric_microstrip_mom` 对两条零厚微带线做[二维静电矩量法计算](https://www.polarinstruments.com/support/cits/AP135.html)。假设上方为空气、下方为均匀介质和无限参考面。截面按线宽和间隙建模，对带边电荷奇点作余弦变量代换，每条线保留 10 个基函数和 24 个积分点。对数核的自项解析积分，介质镜像按相对介电常数展开。实际介质和真空截面分别得到电容矩阵 C 和 C₀，按[多导体传输线的准 TEM 关系](https://amsacta.unibo.it/id/eprint/1779/1/GAAS_96_086.pdf#page=2)取 L = C₀⁻¹ / c²，其中 c 为真空光速。两个截面的线宽顺序对应网络 a、b。

用 4 阶传输矩阵指数传播电压与电流，分别激励 a、b，保持另一线静默。报告的 `a_to_b` 和 `b_to_a` 分别保存两次结果，界面按近端、远端分别显示两次峰值中的较大值。线宽与介质厚度之比限 0.01 到 10，间隙与介质厚度之比限 0.01 到 100，且间隙至少为较宽线的 5%。同一网络的参与线段存在多种线宽、超出范围或求解失败时，`crosstalk.error` 记录原因，扫描保留几何信息并标明覆盖不完整。

### 合成磁场与覆盖率

单端同层路径使用理想镜像回流。换层路径的每个水平走线层都要有已铺铜的参考层。若共用同一参考层，回流按 `shared_reference_plane` 闭合。若参考层发生变化，选取距离换层点最近且能跨接这两个参考层的参考网过孔或金属化通孔焊盘，缺少跨接孔则报告错误。信号过孔途中经过的内层无需逐层换参考面。`stitch_distance_mm` 记录最远一次横向偏移。这一近似没有求解铜区电流分布，仍需检查参考面开槽、孤岛与缝合过孔的实际连通性。差分回路沿负线反向闭合。

`combined.loops` 列出参加合成的主路径，每网取一个主端点，同一差分对只取一次。额外端点分别扫描，避免合成时重复叠加公共主干。所有入选回路按设定幅度同时同相激励，将各段磁场矢量相加后取模。此项可能发生相消，不能用作任意时序下的最坏值。单回路与合成场分别检查限值，均不能代替 EMC 测试。

`si_nets`、`emc_nets` 统计各有至少一条路径算出结果的候选网。每行的 `tested_paths` 仅统计两项都算出结果的端点，故障端点见 `paths` 中的 `si_error` 或 `emc_error`。扫描最多受理 192 条端点路径，每网最多 512 个铜图元，单路径场计算合计限制为 4000 万次线段与探针组合，邻线几何比较最多 200 万次，串扰最多估算累计平行长度最长的 64 组。达到限制时按 `notice`、`risks` 或各项错误定位并分组复算。

`complete` 表示本次候选端点、邻线筛查及合成任务完成。即使数值判据 `passed` 为真，推断激励、串扰、换层近似等风险仍显示为 `review`。请核对 `excluded`、工况和返回路径后再判断设计是否可接受。

## 保存与复核报告

批处理成功时读取 `result`，请求失败时检查 `error`。报告格式为 `pcbcraft.simulation/1`，包含 `document_id`、`revision`、`mode`、请求参数 `parameters` 和 `screening_only=true`。`board_data_sha256` 对序列化后的板图 `data` 计算，不包含完整文档外壳。保存对应板图和报告，复核时先比较板图摘要、输入工况及各项 `backend`。总 `passed` 要求所有请求的子项均通过。若某项因建模失败而中断全部仿真，可以按单项分别排查。

场数据按行存储，索引为 `row * cols + col`，从左上角开始向右、向下排列。`bounds_mm` 顺序是 `[xmin, ymin, xmax, ymax]`。磁场网格包含边界采样点，热网格按单元中心取样。读取 `temperatures_c` 时跳过 `active_mask` 为假的单元。

本地已缓存 Rust 依赖时，可在仓库根目录离线运行以下回归测试。

```sh
cargo test --offline -p pcb-session --test power --test simulation_layers
cargo test --offline -p pcb-session --lib design::engineering::si::tests
cargo test --offline -p pcb-session --lib design::engineering::simulation::tests
```

测试覆盖 64 层顶底面及内层隔离、盲埋孔跨距、非均匀叠层的等效介电常数、共享或切换参考层的回流、铜条解析值、共享干线、并联孔壁电阻、断路、热平衡、传输线反射和偏斜、有限导线磁场以及底层镜像回流。Metal 对照测试仅在构建启用了 Metal 时编入，无可用设备时会跳过相应核对。

## 热源覆盖与上电温升

在「整板扫描」中，展开「上电温升与电热反馈」设置时长、采样帧数与铜温。再到「散热与器件功耗」逐项核对位号与耗散功率。运行后，在「温升」页拖动滑块，读取该时刻的峰值和各位置板温。点击「稳态」返回最终平衡温度。最后一帧只代表设定时长结束的状态，可能尚未达到热平衡。每帧色标会自动缩放，比较温升请看数值。

下面的批处理请求仅计算当前板图上 U1 和 U3 示例功耗引起的板温。请将位号和数值替换为实际工况。若还需要单路供电铜损，请填写 `net`、`source` 和 `loads`。

```json
{"method":"board.simulate","params":{"mode":"thermal","backend":"cpu","duration_s":1800,"frames":24,"ambient_c":25,"convection_w_m2k":10,"heat_sources":[{"reference":"U1","watts":0.38,"heat_capacity_j_k":0.2},{"reference":"U3","watts":0.3}]}}
```

| 参数 | 使用方法 |
|---|---|
| `duration_s` | 0 至 86400 秒。显式设为 0 或无工况预设且省略时只计算稳态。整板扫描面板初始值为 1800 秒 |
| `frames` | 2 至 96 的整数，默认 24，含上电初始帧和结束帧。时刻按 `t = duration_s × (i / (frames − 1))³` 分布，初期更密集 |
| `heat_sources[].watts` | 器件自身的耗散功率，单位 W。每个位号只能录入一次。已知可忽略的器件可填 0，未核实的器件应留在未录入列表中 |
| `heat_sources[].heat_capacity_j_k` | 通过工况预设或请求传入的器件等效热容，单位 J/K，默认 0。按封装在板面上的投影分摊，只影响瞬态 |
| `copper_temp_c` | 指定统一铜温，范围 −100 至 500 °C。该范围用于输入校验，线性材料近似在远离室温时应另行核实 |
| `electrothermal` | 仅 `board` 模式使用，默认开启。指定 `copper_temp_c` 时改用固定铜温，关闭反馈且未指定铜温时使用 20 °C |

### 哪些功耗已计入

`thermal.coverage.sources` 列出录入的功耗，`unmodeled` 列出未录入的器件，`samples[].board_at_center_c` 给出器件中心附近的稳态板温，无法取样时为 `null`。未录入的器件仍可从邻近铜箔受热，其自身的发热没有计入。器件耗散功率可选。未填写的位号只作范围提示，供电优化、整板扫描、工程验收均不会仅因该清单非空而失败。可只用已配置电流产生的铜损做热工况。求解失败和温度超限仍会阻断。这里的 `complete` 只说明所有器件都填了功耗，不验证数值或封装热参数。核对稳压器等器件时填其自身损耗，勿将输出给下游负载的功率重复录入。

单网模式 `thermal` 和 `all` 使用所选电源网的走线及过孔损耗。`board` 取求解成功的供电组合中总铜损最大的一组，索引见 `rails.thermal_indices`，另加入所选地回路求解出的损耗。若供电或回流求解失败，仍可能得到温度图，需同时核查各子报告。未知负载、其他回流工况和未建模的器件损耗可能使板温估计偏低。

按 [NIST 铜线表的温度系数](https://nvlpubs.nist.gov/nistpubs/Legacy/circ/nbscircular31e2.pdf#page=18)，电阻率相对 20 °C 的倍率为 `1 + 0.00393 × (T − 20)`。整板反馈先按 20 °C 求解供电与回流，随后用稳态最高板温统一修正铜温，最多四轮。峰值与当前铜温相差小于 0.05 °C 时标记收敛。逐轮数值见 `feedback.iterations`。该估算忽略不同区域的铜温差，上电过程沿用最后一轮的固定铜损。

### 数值验证与局限

上电时全板从环境温度开始，功耗保持恒定。沿用稳态网格及散热边界，每格热容按材料体积乘以密度和比热计算。FR-4 取 1850 kg/m³、1300 J/(kg·K)，铜取 8900 kg/m³、381 J/(kg·K)，参考 [Micromachines 13 (2022), 634 表 2](https://www.mdpi.com/2072-666X/13/4/634#table2)。基材厚度按板厚减去全部铜层厚度计算，铜体积按各层铜厚和有效铜覆盖率累加。

设温升为 θ，热容矩阵为 C，导热及对流矩阵为 G，恒定热输入为 q。求解器用最多 40 个有理 Krylov 基向量降阶求解 `C dθ/dt + Gθ = q`，再按输出时刻计算温度。增加帧数只会加密输出。稳态可用 Metal 预迭代，瞬态在 CPU 上计算。模型忽略封装内部热阻、焊料热容、辐射和非均匀气流，无法用板温直接判定芯片结温。

`thermal.transient` 包含同一索引下的 `times_s`、`max_temp_c`、`mean_temp_c` 和整帧 `temperatures_c`。每帧沿用 `thermal.active_mask` 及行优先顺序。`heat_capacity_j_k` 是含器件的总热容，`package_capacity_j_k` 是其中录入的器件热容。末帧检查 `energy_balance_error_j = |input_j − stored_j − convected_j|`，分别对应输入、蓄热与对流散热。温度限值仍按稳态峰值判定。

```sh
cargo test --offline -p pcb-session --test thermal_transient
```

回归测试对照均匀受热板的指数温升解析解，检查附加热容对时间常数的影响、局部热源稳态极限、未知热源标记及升温后的走线和过孔铜损。有 SwiftF405-A2 R33 样板和预先生成的 SciPy BDF 结果时，可额外运行下列测试。它会匹配板图摘要并比较 96 帧全部单元温度，要求最大绝对偏差小于 0.0001 °C。两者共用热网格和功耗假设，核对的是数值求解的一致性。实际散热能力仍需样板实测。

```sh
PCB_THERMAL_FIXTURE="$PWD/../SwiftF405-A2" cargo test --offline -p pcb-session --test thermal_transient compare_f405_reference -- --ignored --nocapture
```

## 在三维板图上查看网络覆盖

整板扫描后打开「覆盖」。拖动板图旋转，滚轮缩放，点击「顶层」「底层」切换观察面，「分层」按物理层深展开叠层和实际跨层范围内的孔壁。多层板还可从「全部铜层」下拉框选择任意单层，在二维图上单独检查走线、焊盘、过孔、覆铜与覆盖状态。鼠标悬停读取网名与状态，点击走线、焊盘或填充区可筛选下方的网络表，点击「清除选择」恢复全部。浏览器不支持 WebGL 2 时提供二维视图。

绿色表示已通过所运行的筛查项，黄色表示需要复核，红色表示异常，灰色表示未覆盖。颜色按整条网络的检查结果绘制，局部失效位置需结合各页的图元定位与检查详情确认。板温属于独立的热网格，请到「温升」页读数。
