# 设计规则与布线复核

在原生 PCB 的「设计 → 设计规则」维护全局规则、网络类、间距矩阵、作用域、差分对及质量阈值。先用「生效规则」验证草稿。规则写入文档后会重铺原生铜区。编辑旧板时请先确认规则值，未写入文档的工艺参数不能当成验收依据。

[布线工作流](routing-workbench.md)说明总线协同、时延差、去耦路径、目标阻抗和分阶段布线。[逐网复核](routing-style.md)可追溯每个折点、换层和风格例外。[铜工艺](copper-finishing.md)说明多个重叠区域与焊盘连接。

## 导入规则文件

在规则管理器选择「导入规则文件（替换草稿）」，选择不超过 1 MB 的 JSON 文件。导入会用文件中的完整 `rules` 替换当前规则草稿，并依据当前板的叠层校验；失败不会更改草稿或板文件。导入成功后显示规则包名称以及当前规则和草稿的错误数量，草稿检查包含整板 DRC 和原有连通关系保护。核对诊断后点击「应用」才写入板文件；再编辑草稿后需要重新预览。规则包的名称、说明、来源等元数据保留在原文件，仅 `rules` 内容写入板文件，`rules` 内未识别的字段会保留。

规则文件使用以下格式，距离值为整数纳米。数值只是格式示例，应按板厂工艺和项目需求确定：

```json
{
  "format": "pcbcraft-rules",
  "version": 1,
  "name": "项目规则",
  "description": "规则包说明",
  "sources": [],
  "rules": { "clearance": 150000, "avoid_right_angles": true }
}
```

内置规则文件为 [rules/default.json](../rules/default.json)，新建原生 PCB 使用其中的 `rules`。它是常规 FR-4 双层或四层、1 oz 铜厚板的设计起点，文件列出参考来源；其中所有距离均为纳米，例如最小线宽和铜间距各为 150000 nm（0.15 mm）。电源载流、绝缘安全间距、阻抗和具体加工工艺仍需按项目确定。已有板不会自动替换规则：旧板未设置 `avoid_right_angles` 时视为关闭，新建原生板的内置规则将其设为开启。

## 解析顺序

- 距离均为整数纳米。网络类按完整网络名匹配，一个网络只能加入一个类。作用域的网络名、网络类和铜层取交集，多个网络名之间为或关系。
- 对每个属性选择优先级数值最大的已启用匹配规则。相同优先级覆盖同一属性的作用域发生冲突，拒绝保存。最小值取全局、网络类和胜出规则的最大值。最大值取最严上限。允许层取交集。推荐宽度由作用域、网络类、全局依次回退。
- 全局、网络类和未指定铜层的作用域按网络统计过孔总数，每个孔计一次。指定铜层的作用域只统计贯穿该层或在该层终止的孔。换层需同时满足全网和所经各层的上限。把 `max_vias` 设为零可禁止打孔，省略则不增加限制。异网铜距取两侧和对象组合矩阵中更严格的数值。差分线间另计最小边距。
- 「检查文档」和「制造输出与规则检查 → 运行 DRC」对原生板使用相同整板检查。交互布线与拖线检查变更区域的硬性规则。半途允许尚有飞线，提交会重铺覆铜。粘贴、属性编辑、低级对象命令可以创建不合规对象，最终应运行整板检查。

## 铜层与换层

新建板或调整叠层时可选 2 到 64 之间的偶数层。用 `board.stackup` 查看从顶面到底面的铜层、厚度和位置。64 层板依次为 `F.Cu`、`In1.Cu` 到 `In62.Cu`、`B.Cu`。旧工程的 `Top Layer`、`Bottom Layer` 沿用顶面和底面的含义。规则和缩颈区域中引用的层必须存在于当前叠层。

- `board.rules_report` 在 `effective.allowed_layers` 返回规则允许走线的层，在 `effective.automatic_layers` 返回自动布线可用的层。自动布线默认只走信号层和混合层。要在电源层或地层布线，应在全局、网络类或匹配的作用域中通过 `allowed_layers` 明确允许该层。
- `board.autoroute` 的 `grid` 算法在可用铜层之间搜索路径，按每层的首选线宽、间距和孔数上限处理。换层时创建通孔并检查沿途全部铜层。垂直方向已连通的过孔或金属化焊盘可用作接入点。网格细度和搜索量均有上限，未找到路径时查看 `failed`，再用交互布线指定转折点。
- 网格自动布线优先为电源与地网络选择更宽松的通道：依据线宽在原间距之外尝试增加 0.2～0.5 mm；找不到时使用原规则和相同线宽重试。成功回退的线路列在结果的 `power_clearance_relaxed`，含网络、端点和原先的额外间距（纳米）。此偏好与回退共享搜索预算，均受原有几何规则约束。电源与地通过仿真所选电源网、`POWER`／`PWR`／`电源` 或 `GND`／`GROUND`／`地` 网络类，以及已有常见电源、地名称识别；其他名称请设置网络类。额外空间偏好不计算载流能力，所用线宽仍须依据电流和工艺确定。
- `board.route` 通过 `waypoints[].layer` 指定下一段的铜层。省略 `via_type` 默认使用通孔。每个途经点可以覆盖本次布线的 `via_type`。已有同网金属化孔连通这两层时会复用。每段走线按所在层重新解析宽度和间距。
- 原生板 `board.route` 对按上述方式识别的电源和地网络默认使用 `walkaround`，先尝试在线宽不变、异网铜距额外增加线宽一半（限制为 0.2～0.5 mm）的条件下绕行，不会为了预留空间而推挤已有铜。找不到宽裕路径时按请求的模式与原硬规则尝试等宽布线；如果仍然失败，未锁定的 `smart` 来源才会根据规则尝试缩颈，并在 `necks` 报告。`power_clearance_preferred` 记录参与宽裕搜索的线段，`power_clearance_relaxed` 列出成功回退的线段。显式 `mode=direct` 只执行直接布线，不应用这一偏好。额外空间不是 DRC 规则，也不替代载流能力计算。
- `board.stitch` 默认生成通孔。布设其他孔型时同时提供 `layer`、`end_layer` 和 `via_type`。`board.move_via` 只移动孔跨度内与孔心相接的走线端点。钻孔间距检查、铜区避让及导通检查按实际孔跨度执行。
- `board.route_pair` 的 `layer` 指定差分对使用的共用铜层，四个焊盘都要在该层有铜。`board.pour` 可在任一已启用的铜层铺铜。

| `via_type` | 实际连接范围 |
|---|---|
| `through` | 从顶面贯穿到底面，走线从内层切换到另一内层时也会贯穿全板 |
| `blind` | 一面外层与一层内层之间 |
| `buried` | 两个不同的内层之间 |
| `micro` | 相邻两个铜层之间 |

以下预览在四层板上用一个盲孔、一个埋孔和一个微孔从顶面接到底面。孔径、环宽和纵向结构仍需结合具体加工工艺核对。

```json
{"method":"board.route","params":{"net":"CLK","layer":"F.Cu","start":{"x":-6000000,"y":0},"end":{"x":6000000,"y":0},"waypoints":[{"x":-3000000,"y":0,"layer":"In1.Cu","via_type":"blind"},{"x":0,"y":0,"layer":"In2.Cu","via_type":"buried"},{"x":3000000,"y":0,"layer":"B.Cu","via_type":"micro"}],"preview":true}}
```

## 诊断与清理

「设计 → 布线清理」先预览，核对后提交。按原生板的实际铜层和过孔跨度处理，保护锁定图元和原有连通关系。重叠、短段、锐角、同网平行窄缝和局部回路属于质量警告。程序不会为了消除警告而移动焊盘或随意改变拓扑。新板的内置默认规则启用锐角检查和 0.10 mm 最短线段检查。同网窄缝阈值按项目配置。现有板继续沿用已保存的几何阈值。

[布线质量验收](routing-workbench.md#布线质量验收)要求所有未解决的错误和警告清零。`routing_quality.warnings` 默认为 `hold`，可设为 `error` 让整板 DRC 也把警告标为错误。`board.rules_report` 返回生效策略。

在「设计规则 → 布线质量」启用“禁止走线直角”，或在完整规则中设置 `avoid_right_angles: true`，整板 DRC 会将直角报告为 `RIGHT_ANGLE` 错误。检查对象为同网、同层、恰有两段直线相接形成的精确 90° 转角，包括一条多段折线中的相邻线段；焊盘或过孔接入处、分叉处和曲线接入处不作为直角检查。该规则与报告锐角警告的 `avoid_acute_angles` 独立，修改线路后应重新运行 DRC 和连通性检查。

差分规则使用相同铜层上平行线的投影区间并集计算耦合。最大间距和未耦合长度用于评审，最小间距为硬限制。扇出段和转弯也计入统计。含支路时，整网长度差仅作预警。参考地报告优先选择与走线物理间距最近、已有指定参考网填充铜区的其他铜层，按走线中心线投影统计覆盖。仅标为地层不会产生参考铜。未考虑焊盘、走线、连接器内的回流或外部线缆。跨层投影相交本身并非短路。

### 同面封装本体重叠

原生 PCB 的 `board.drc` 与 `document.validate` 按安装面检查已装配的封装。若已核对器件图纸，在 `footprint` 上填写 `"body_size_nm":[4000000,1000000]` 指定未旋转本体矩形的宽和高。矩形中心默认在封装原点，可以用 `"body_offset_nm":[250000,0]` 指定局部偏移。尺寸和偏移均为整数纳米。背面先镜像局部 X 坐标，再按 `rotation` 旋转。检查沿两个矩形各自的轴投影，边缘刚好接触时通过。

发现重叠时，`FOOTPRINT_OVERLAP` 返回两个位号、对象 ID、位置、层和最小分离距离 `penetration_nm`。双方都声明本体尺寸时报错误。缺少声明时可沿用封装的 `w` 和 `h` 估算，报告 `estimated:true` 警告，需复核本体。制造预检及 `project.verify` 都会拦截该警告。缺少有效尺寸、标记为 `dnp:true`、分处正反面或来自 KiCad 导入文档的封装跳过此检查。检查不从焊盘推算轮廓，也不覆盖非矩形本体细节、装配净空或三维干涉。

### 差分通道保护

原生板默认开启 `pair_channel_protection`，旧板省略该字段时也会检查，读板不会改写文件。完整规则可设置 `"pair_channel_protection": false` 关闭这项检查和对应的布线代价。`pair_channel_clearance` 是非负整数纳米值，默认 300000（0.30 mm）。这个距离用于引导布线，设为 0 仍会保护通道内部。它独立于加工净距、差分间距、阻抗和等长要求。

优先读取 `differential_pairs`。未声明的网络需有成对命名（如 `_P/_N`、`_DP/_DM` 或 `+/-`）和同层、近距平行的几何证据。命名不常见时请显式声明差分对。任务中附加的差分对只对该任务生效。

| 区域 | 整板检查 | 自动布线 |
| --- | --- | --- |
| 同层相邻平行差分线两条内铜边之间的重叠段 | `PAIR_CHANNEL_CROSSING` 错误 | 阻止其他网络穿入，检查过孔实际跨越的铜层 |
| 成对串联器件或匹配四焊盘器件的焊盘间隙 | `PAIR_COMPONENT_CROSSING` 警告 | 优先绕行，找不到替代路径时保留警告供复核 |
| 上述区域周围的引导距离 | 不单独报错 | 在满足原有规则的可行路径中优先避开 |

检查考虑走线半宽和过孔半径，差分对自身的扇出及器件两侧对应网络豁免。不同层的走线投影重叠不会触发同层穿线规则。诊断中的 `net` 是侵入网络，`pair` 是受保护的差分对，`protected_refs`、`layer`、`span_nm` 指出器件、板层和位置。该检查识别的是几何风险，无法估算串扰电压或代替回流路径和信号完整性验证。

## 批处理

下列只读查询可在任意已打开的原生板上试算草稿。若省略 rules 则使用当前板的已保存或未保存规则。用 document.rules 提交时必须传入完整规则，客户端应保留未知字段并校验 expected_revision。

CLI 可使用 `document.import_rules` 从本地规则文件预览完整替换。预览返回旧规则、新规则、文档 `revision` 和文件内容的 `fingerprint`；它不会修改文档。核对规则以及用草稿运行的整板 DRC 后，使用同一个文件、预览返回的修订号和指纹提交。文件内容或文档修订改变后需重新预览。下面是同一 `pcb design --batch` 会话中的 JSON Lines 示例，`bind` 引用前一步结果；应用行应在人工核对后发送：

```json
{"method":"document.import_rules","params":{"path":"rules/default.json","preview":true},"as":"rule_preview"}
{"method":"board.width_trial","params":{"net":"__rule_import__","preview":true},"bind":{"rules":"rule_preview#/rules","expected_revision":"rule_preview#/revision"}}
{"method":"document.import_rules","params":{"path":"rules/default.json","preview":false},"bind":{"expected_revision":"rule_preview#/revision","expected_fingerprint":"rule_preview#/fingerprint"}}
```

其中 `board.width_trial` 未传线宽或折点修改，只在副本上检查规则草稿；结果包括整板 DRC 诊断及额外的原有连通关系保护。提交会替换整个 `data.rules` 并重铺已有覆铜区，不会自动修复走线。

例如，新板只有下列规则时，可以在批处理会话中启用直角检查；编辑已有板时应先读取并保留全部现有规则，再设置 `avoid_right_angles`，并提供当前修订号：

```json
{"method":"document.rules","params":{"rules":{"avoid_right_angles":true}}}
{"method":"board.drc"}
```

```json
{"method":"board.rules_report","params":{"net":"USB_DP","layer":"F.Cu","rules":{"min_track_width":150000,"net_classes":[{"name":"USB","nets":["USB_DP","USB_DM"],"max_vias":0,"allowed_layers":["F.Cu"]}],"scopes":[{"name":"USB 正面","priority":20,"layer":"F.Cu","net_class":"USB","preferred_track_width":180000}],"clearance_matrix":[{"a":"via","b":"pad","clearance":160000}]}}}
```

```json
{"method":"board.cleanup","params":{"preview":true,"nets":["IMU_CS"]}}
```

上述参数用于说明调用方式。生产前还需结合板厂提供的叠层、孔径、纵横比、压合次数和工厂 DFM 要求确认可制造性。

## 线宽与缩颈

在规则管理器查询生效规则时，`board.rules_report` 返回 `effective`、`matched_scopes`、`selected_scopes`、`net_class` 和 `width_policy`。原生 `board.route` 的 `width_source` 仅决定本次草稿。切换来源不会重写已有铜线。

| 来源 | 取值与失败条件 |
|---|---|
| `rule` | 按网络和铜层取首选宽度，省略时回退至 250000 nm，再约束到有效最小值和最大值之间。换层后重新解析 |
| `inherit` | 从同网、同层、起点相接的走线端点继承。优先使用 `inherit_id` 或起点指定的走线。多种线宽同时命中时返回 `WIDTH_AMBIGUOUS` 和 `candidates` |
| `manual` | 使用传入的 `width`。越界会阻止布线 |
| `smart` | 先按 `mode` 尝试首选宽度，包括等宽绕行或推挤；无法通过时再按启用区域尝试缩颈。未锁定且未指定 `mode` 时默认为 `walkaround`，显式 `direct` 只尝试直达路径。锁定线宽后不自动缩颈 |

默认传入 `width` 时视作手动，省略时按规则。`width_locked=true` 时必须提供 `width`，所有来源都固定该值且接受硬规则检查。只锁定本次布线的宽度。保护已放置图元需使用对象属性 `locked`。

在完整规则对象中加入可选的 `width_policy`。以下均使用纳米，1 mm 等于 1000000 nm。

- `presets_nm` 最多 64 个互不重复的正整数。智能缩颈从大到小试用小于首选宽度的合规规格，最后可试区域与基础下限中更严的宽度。手动宽度允许使用系列以外的合规值。
- `regions` 最多 128 项，每项包含唯一的 `name`、矩形边界 `x1 < x2`、`y1 < y2`、下限 `min_width_nm`、限长 `max_length_nm` 及单端渐变长度 `taper_nm`。坐标范围为 ±2 m。宽度和限长必须为正，渐变可以为零，双端渐变总长必须小于限长。
- 区域默认启用，`enabled=false` 可停用。省略 `net` 匹配所有网络，省略 `layer` 匹配全部铜层。优先级 `priority` 默认为零，范围为 0 到 1000000。重叠处按中心线逐段取最高优先级。作用对象相同且有公共边界或重叠的启用区域必须使用不同优先级。
- 某网络在某层匹配任一启用区域后，该层所有低于首选宽度的线段均按缩颈检查。中心线必须全程位于允许区内。连续低于首选宽度的部分沿实际中心线累加，含两端渐变、折角、反向存储和不同窄线宽度。跨区域采用整段命中规则中最严的限长。拖线、布线和整板 DRC 都会报告 `NECK_WIDTH`、`NECK_OUTSIDE_REGION` 或 `NECK_TOO_LONG`。无匹配区域时沿用普通线宽和间距检查。
- 智能缩颈沿直达候选的每条直线边求解，每端渐变最多使用四段实际铜线。若转角或区域边界处没有足够渐变空间，可能需要调整折点。返回的 `segments` 是实际几何，`necks` 提供区域、长度、宽度、对象 ID 与起止位置。手工线段按实际几何检查，程序不会为其自动添加渐变。

## 复核、试算与提交

`board.width_review` 接受 `net`。全网分布 `widths` 按原始对象数与长度统计。`paths` 按同层端点连接依次遍历，遇到分支、焊盘或过孔结束。相邻等宽走线合并为 `runs`，分别记录折角数 `bends` 和宽度变化数 `changes`。未拆段的中途搭接无法从端点序列还原，应结合 `board.connectivity` 检查。

`board.width_trial` 在副本上应用完整规则草稿、调宽和折点补偿，重铺后执行整板 DRC 以及已有连通性保护。必填 `net` 和 `preview`。可以只传规则草稿，也可组合以下参数。

| 参数 | 语义 |
|---|---|
| `rules` | 完整替换当前规则，省略则保留原值 |
| `layer`、`object_ids` | 可选图层及走线 ID 列表，省略时作用于该网全部可编辑直线。锁定或不支持的对象列入 `skipped_ids` |
| `width_nm`、`widen_only` | 目标宽度。默认只加宽，设为 `false` 后也允许收窄 |
| `moves` | 最多 128 个折点，每项为整数 `x,y,new_x,new_y` 和 `layer`。原坐标须连接两条可编辑走线且无焊盘、过孔或第三条支路。邻接线段的共有端点一起移动，可能超出调宽选择范围 |

先用 `preview=true` 核对 `before`、`after`、`changed_ids`、`diagnostics` 和 `valid`。提交时使用相同参数及文档 ID，改用 `preview=false`，传入预览的 `revision` 作为 `expected_revision`，建议同时传入 `trial_fingerprint` 作为 `expected_fingerprint`。应用会重新校验。只有 `committed=true` 才有变更，可整体撤销一次。桌面端在编辑锁外完成计算，发布前再次核对活动文档修订。

[供电优化](simulation.md)的 `board.optimize_power` 可加 `tighten_continuity=true`，尝试加宽相邻走线间的较窄区段，优先使用标准规格，跳过闭环、锁定段和启用缩颈策略的网络层。返回 `width_before/width_after`、`thermal_before/thermal_after` 及 `ready_to_apply`。按相同工况复算供电与稳态热模型，要求连通、DRC、压降、热源覆盖和温度检查通过，启用的电热反馈须收敛。存在回流网焊盘或指定回流工况时，还要提供完整地回路工况并通过检查。供电压降及宽度变化次数不得增加。此模式提交时必须同时传入 `expected_revision` 和 `expected_fingerprint`。

## 拖动受阻后的局部重布

`board.drag_tracks` 拒绝移动时保留原线。原生板上可另行请求 `board.reroute_track`，传入走线 `id`、`dx`、`dy`、`preview=true` 及可选的 `style`（`45` 或 `orthogonal`）。偏移量以原线中点为基准，使用整数纳米。仅接受未锁定、无中途分支的可编辑直线，保留原层、两端位置、网络和宽度，尝试经过 `waypoint_nm` 绕行。若必经点受阻、路径自交或将破坏已有连接，原板保持不变。

先查看 `routed`、`diagnostics`、`removed_ids`、`segments`。确认后用 `preview=false` 和相同输入提交，必须携带预览的 `expected_revision` 和 `expected_fingerprint`。旧线和新路径作为一次编辑，可整体撤销。

## CLI 示例

在仓库根目录运行 `cargo build -p pcb-cli --bin pcb`，然后执行以下批处理。示例在内存中新建板，两个焊盘之间可用铜宽为 196000 nm。预览应选择 150000 nm 的缩颈，最后一项试算把该网重新加宽至 250000 nm，会因净距不足被阻止。

```sh
target/debug/pcb design --batch <<'JSON'
{"method":"document.new","params":{"kind":"pcb"}}
{"method":"board.outline","params":{"w":20000000,"h":14000000}}
{"method":"document.rules","params":{"rules":{"min_track_width":150000,"preferred_track_width":250000,"clearance":127000,"width_policy":{"presets_nm":[150000,200000,250000],"regions":[{"name":"IO","net":"IO","layer":"F.Cu","priority":20,"x1":-1100000,"x2":1100000,"y1":-1100000,"y2":1100000,"min_width_nm":150000,"max_length_nm":1500000,"taper_nm":100000}]}}}}
{"method":"object.add_many","params":{"objects":[{"type":"pad","id":"A","name":"A","net":"A","shape":"rect","x":0,"y":-525000,"w":600000,"h":600000,"layer":"Top Layer"},{"type":"pad","id":"B","name":"B","net":"B","shape":"rect","x":0,"y":525000,"w":600000,"h":600000,"layer":"Top Layer"}]}}
{"method":"board.route","params":{"net":"IO","start":{"x":-2000000,"y":0},"end":{"x":2000000,"y":0},"layer":"F.Cu","width_source":"smart","mode":"direct","preview":true}}
{"method":"board.route","params":{"net":"IO","start":{"x":-2000000,"y":0},"end":{"x":2000000,"y":0},"layer":"F.Cu","width_source":"smart","mode":"direct","preview":false}}
{"method":"board.width_review","params":{"net":"IO"}}
{"method":"board.width_trial","params":{"net":"IO","preview":true,"width_nm":250000}}
JSON
```

连接已打开原生 PCB 的桌面会话后，可以查询生效规则和实际线宽。下例中的 `session` 指向本机连接文件，路径见[命令行和 agent](../README.md#命令行和-agent)。

```sh
target/debug/pcb design board.width_review --attach "$session" --params '{"net":"+5V_BEC"}'
target/debug/pcb design board.rules_report --attach "$session" --params '{"net":"+5V_BEC","layer":"B.Cu"}'
```

`board.route`、`board.reroute_track`、`board.width_trial` 和 `board.optimize_power` 需要独立会话，即使只做预览也要省略 `--attach`。智能缩颈、批量线宽试算及供电优化只面向原生 PCB。
