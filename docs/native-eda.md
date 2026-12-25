# 原生多层板工作流

PCBCraft 的原理图、板图、规则和库资源保存在原生文档中。使用下列流程可以在未安装 KiCad 的环境完成设计。文件后缀沿用工程习惯，内部为 PCBCraft 版本化 JSON。几何量使用整数纳米，界面默认以毫米显示。

## 保存和移动工程

保存工程仍用 `project.save`，打开用 `project.open`。工程目录包含 `project.json`、`.SchDoc`、`.PcbDoc` 和按需生成的 `models/`。分享时把整个目录打成普通 ZIP。要单独发送一张图纸，用“另存为”写到新位置，得到内嵌模型和实铜的独立 v1 文件。

- 工程内的同一份模型快照只存一次。快照包含符号、封装、STEP 等资源，按内容的 SHA-256 命名。接收方无需从网络或已安装库下载模型。读取时会检查摘要，资源缺失或被改写时拒绝载入。
- 保存已铺铜的板图时，程序核对重铺结果。能精确重建的三角形只存于本机缓存，图纸保留铺铜参数、输入和几何摘要。手工修改、导入、含泪滴或无法精确重建的铜面保留原数据。清空缓存后首次打开可能较慢。重建结果与记录不一致时会中止打开，请使用保存该工程的版本导出独立图纸。
- 读取 v1 独立图纸和旧工程的方式不变。含共享快照或可重建铜面的成员使用同一文档的 v2 存储布局，扩展名不变。旧版读取器会拒绝 v2。脚本应通过 `pcb design` 读取完整文档，Rust 使用 `pcb_session::design::read_design`。直接解析磁盘 JSON 无法取得完整模型和实铜。
- 更换存储布局会改变文件摘要。旧验收记录仍绑定原文件，不能直接当作新存储文件的发布凭据。

### 多板工程组

同一上级目录中的多套工程可以共用一份 `models/`。在仓库根目录用下列示例迁移，源目录下的每个工程应含自己的 `project.json`。目标目录必须尚不存在，最后一个参数为并行数，省略时用 1 个工作线程。

```sh
cargo run --release -p pcb-session --example resave_collection -- ./boards ./shared-boards 2
```

示例逐张比较恢复后的完整文档，成功后将工程清单、清单列出的图纸、共用资源和 `storage-audit.json` 写入新目录。额外的项目资料、生产输出和验收记录由原工程保留。移动工程组时一同复制上级目录内的 `models/`。若只需其中一套工程，打开后用 `project.save` 保存到独立的新目录即可。

## 叠层与过孔

新建 PCB、从模板建立工程或从原理图生成 PCB 时，铜层数可选 **2 至 64 的偶数**。普通板和多页工程默认 2 层，`multi_layer` 模板省略层数时默认 4 层。阻焊、丝印、钢网和板框不计入铜层数。没有声明层表的旧原生板按双层读取，已有单层或奇数层文件可按原层数打开。导出 KiCad 需要偶数铜层，软件不会自动补层。

打开「设计 → 叠层管理」或左侧图层列表的「叠层管理」。顶层为 `F.Cu`，内层按物理顺序编号，64 层板的最后一层内铜为 `In62.Cu`，底层为 `B.Cu`。旧名称 `Top Layer`、`Bottom Layer` 继续有效。层用途可设为信号、电源、地或混合。指定电源或地用途后，仍需选定网络并实际覆铜。自动布线默认避开专用平面，具体可用层见规则查询。

默认板厚取 1.6 mm 和层数 × 0.075 mm 的较大值，64 层为 4.8 mm。等距分布从上表面 0 到下表面成品板厚，内层位置取铜箔中面。关闭等距分布可输入每个内层的 Z 高度。ΔZ 是相邻层坐标差，每行 εr 对应该层上方与前一层之间的介质。默认铜厚 35 µm、εr 4.3，仅供初步估算。请用制造商实际叠层表核对介质、材料、阻抗、层压次数和钻孔能力。

```sh
pcb document new --kind pcb --name Core --layer-count 64 --save-as Core.PcbDoc
pcb board stackup --open Core.PcbDoc
pcb board set-stackup --open Core.PcbDoc --layer-count 8 --board-thickness-nm 1600000 --preview
pcb board set-stackup --open Core.PcbDoc --layer-count 8 --board-thickness-nm 1600000 --save-as Core8.PcbDoc
pcb board analysis --open Core8.PcbDoc --layer In1.Cu --reference-layer In2.Cu --width 150000
```

`board.set_stackup` 接受 `layer_count` 或完整的 `layers` 表。每项是层名或含 `name` 的对象，可带 `role`、`copper_nm`、`er`、`z_nm`。自定义深度须全部给出并严格递增。仅传层数调整时，会保留同名层材料和用途并重新等距布置。缩减层数若会移除图元、过孔端点或规则使用的铜层，预检和提交都会拒绝。通过预检后请使用相同修订号提交。可撤销和重做。

交互布线按 **V** 顺序换层，或在左侧直接选层。通孔贯通全板，盲孔连接外层与内层，埋孔连接内层，微孔要求相邻层。检查器可调整原生过孔的两个端点。CLI 用 `board.route` 的 `waypoints[].layer` 和 `via_type`，或 `board.stitch` 的 `layer`、`end_layer` 和 `via_type` 指定层对。孔壁经过的所有铜层都参与过孔间距检查。原生制造包按物理顺序输出每层铜箔，并按钻孔层对分组。热模型仍采用二维等效板温，内层传输线阻抗采用单参考面近似，详见[仿真范围](simulation.md)。

## 从原理图到板图

1. 新建原理图，搜索[自有器件库](parts-library.md)，确认封装、引脚映射和器件值。缺少器件时先制作候选库，审核发布后再同步放置。支持一个引脚对应多个物理焊盘。
2. 放置导线、网络标签和电源端子。在明确留空的引脚放置未连接标记。运行「设计 → 电气规则检查」，检查悬空、未驱动电源、输出冲突和无效标记。ERC 的覆盖取决于库中引脚的电气类型。
3. 「设计 → 更新至 PCB」支持从原理图生成新板或预览已关联板图的 ECO。核对变更后再应用。重复编号的物理焊盘按 land_id 区分，保留槽孔轴向和未连接意图。NC 仍是铜，参与短路与间距检查。
4. 在「设计 → 板框、覆铜与布线」创建板框，设置成品板厚，添加圆孔或非金属槽。板框支持单个闭合的简单多边形。圆角按 6° 步长离散。调整全局规则，再配置网络类。网络类可以收紧线宽和间距，不能降低全局最小值。详见[设计规则与布线复核](rules.md)。
5. 在二维编辑器布局和布线。原生文档中可启用「推挤过孔」。未锁定过孔让位时，连接的直线端点随动。受阻、锁定、复杂支点或不支持的几何会拒绝整次更改或返回受限预览。通过「未连接」逐条检查剩余飞线。
6. 可分网试算多层自动布线。网格越细，内存和时间开销越大。大板会先在飞线附近寻路，必要时扩大范围；单次窗口限制为 150 万格、总计 400 万次节点展开，单条最多 26 万次。端点范围超过网格预算时，可分段布线或调整网格。布线顺序按网络列表和端点距离确定，预览与提交使用相同几何规则。无法完成的网络保留飞线，可分批重试。
7. 在指定铜层覆铜，必要时移除孤岛。重铺按板边、异网铜箔、孔和禁布区裁切。去孤岛判定每个铜片是否接触同网铜图元，仍应复查地回流路径。缝合过孔按阵列生成，须检查实际是否连通。
8. 运行「设计 → 制造输出与规则检查」。原生 DRC 计算开放端点、短路、铜间距、孔间距、过孔环宽、最小线宽和板边界。制造导出默认勾选阻止有错误的板。输出到新文件或新目录。严格导出对重铺后的同一版几何执行检查并生成制板文件。
9. 「设计 → 整板 3D 与渲染」导出 PNG、GLB、装配检查 JSON 和旋转视频。使用绑定的 STEP、内置参数化外形或显式占位模型。旋转包围盒初筛后，对具备 STEP 模型的候选对执行[网格接触与包含检查](cli-render.md#装配检查图片与模型)。「工具 → 设计过程与回放」按文档记录二维画布修订，支持暂停、导入导出、视频。记录保存在内存，单文档最多 180 帧、24 MiB，关闭前请导出。

### 整板预览选色

打开「设计 → 整板 3D 与渲染」，在右侧「表面与装配」中选择阻焊颜色。启用阻焊和丝印时，白色板自动显示黑色丝印，其余颜色显示白色丝印。哑绿和哑黑的表面反光更柔和。三维与制造预览共用选色，已保存文档按路径记住偏好，未保存板图仅在本次会话生效。选色影响 PNG、GLB 和视频外观，不会修改 PCB 文档或制造文件。可在[阻焊与丝印对照页](./ui-ux/Workbench.md#阻焊与丝印)查看工艺参考。

### 工况对比和制造交付

在板级仿真中打开「覆盖缺项」，核实未计算网络，补录未知负载与器件耗散功率及来源。两次求解后进入「工况对比」查看板图与输入摘要。相同坐标范围及网格的热图共用温标和探针。每个已保存板图按路径在本机保留最近四次结果，合计超过 24 MiB、存储不可用或未保存时提示仅在当前会话可用。重开后的历史快照仅用于比对，应用优化前应在当前板图复算。

原生板在「制造输出与规则检查」运行预检，核对 Gerber、钻孔、钢网、贴装及物料清单。预检在临时副本中重铺、检查并生成文件，按实际图层和器件决定文件数。图层查看器回读本机生成的 Gerber 和 Excellon，预览数据上限共 16 MiB。预检不会在交付目录生成文件。错误和警告均阻止交付，变更后须重新预检。检查通过后才可生成交付包，程序会重新生成文件并核对摘要，再写入新子目录。文件格式标记和 SHA-256 校验不能代替工厂工艺复核及签发。

带[独立钢网开窗](native-library.md)的封装会随放置位置和角度更新，换面时钢网和焊盘同步换层。每个开窗在对应的 `Board-F_Paste.gbr` 或 `Board-B_Paste.gbr` 中单独输出为 `G36` 至 `G37` 区域。焊盘扩展量只作用于自动开窗。制造预检时请核对分窗间隙、凹角和面别。旋转量化后轮廓退化或越界会阻止出图。

## 批处理

先运行 `cargo build -p pcb-cli --bin pcb`。以下命令主动禁用外部工具。每行是一条命令，同一进程共享当前文档。

```sh
PCBCRAFT_KICAD_CLI=/nonexistent target/debug/pcb design --batch <<'JSON'
{"method":"document.new","params":{"kind":"pcb","name":"Example.PcbDoc"}}
{"method":"board.outline","params":{"w":44000000,"h":44000000,"radius":3000000,"board_thickness_nm":1600000}}
{"method":"document.rules","params":{"rules":{"clearance":150000,"min_track_width":150000,"board_edge_clearance":250000,"hole_clearance":250000}}}
{"method":"object.add_many","params":{"objects":[{"type":"pad","id":"a","x":-4000000,"y":0,"w":900000,"h":900000,"net":"DATA","layer":"Top Layer"},{"type":"pad","id":"b","x":4000000,"y":0,"w":900000,"h":900000,"net":"DATA","layer":"Bottom Layer"}]}}
{"method":"board.autoroute","params":{"algorithm":"grid","nets":["DATA"],"grid_nm":100000,"width":200000,"via_diameter":600000,"via_drill":300000}}
{"method":"board.drc","params":{}}
JSON
```

在「设置中心 → 单位与保存」选择 mm 或 mil。坐标与布线宽度使用整数纳米存储，带固定单位的规则字段按标签输入。多页模板中的图纸各有独立网表，初始 PCB 与主图关联。恢复副本不自动加入原工程的 ECO 列表。要恢复同步，从「图纸与模块」选择源图、目标板并核对关联。

在原理图选中占位实例后，从检查器选择「补绑定模型」。确认预览才会写入。对已绑定器件使用「替代料复核」时，若既有引脚的编号或位置改变，须先在原理图处理连接。

在集成客户端中传入 document_id 和 expected_revision。工程命令支持 preview 试算，成功后再以原修订提交。失败不会写入文档。原生 Gerber、钻孔和贴片坐标的单项输出同样复核重铺后的板图和输出诊断，`strict=false` 无法跳过。STEP 保留可选检查。使用方法和桌面会话权限见 [CLI 操作说明](../AGENT.md)。

| 命令 | 用途与边界 |
|---|---|
| document.compare | [图纸与工程评审](engineering-review.md)，支持已保存快照、另一张已打开图纸及本工程内已打开图纸 |
| sheet.channels / sheet.variants | [更新子图通道和选择装配变体](sheet-channels.md)，预检通过后提交 |
| sheet.model_coverage | [逐件检查](circuit-simulation.md#模型覆盖与实板工程复核)模型、端口映射与缺项 |
| board.panel | [拼板与制造图](panelization.md)，核对工艺和预览指纹后导出到新目录 |
| project.create | 使用 name、template 和可选 unit 建立工程。template 可选 sheet、two_layer、multi_layer 或 multi_sheet，unit 可选 mm 或 mil。多页模板建立主图、电源页、I/O 页和板图 |
| project.link_board | 传入原理图 expected_revision、目标 board_id、board_revision 和 preview。先预检实例、位号及模型，再按相同修订更新来源关联 |
| document.recover_copy | 传入 name、kind（sch 或 pcb）和原生文档的 data 对象。在新文档中恢复，分配独立标识并清除工程与原理图来源关联 |
| parts.bind | 按实例 id、part_id、expected_revision、preview 和可选 value 绑定器件。先预览连接关系，已绑定器件更换时须保持原引脚编号和坐标 |
| parts.list / inspect / place / audit / sync | 同步和检索自有库、按指纹放置器件、核对每个位号的来源和模型 |
| parts.import / build / export | 预览立创 EDA、KiCad 或原生器件，制作候选库，导出原生单件 |
| sheet.erc / export / to_pcb / eco / apply_eco | 原理图检查、单页 PDF 与 SVG、板图生成及增量变更。将 eco 预览返回的 sheet_revision 作为 expected_revision，与 board_id、board_revision 一同传给 apply_eco。任一修订变化后须重新复核 |
| board.stackup / set_stackup | 读取叠层或设置偶数层数、物理层表、成品板厚。修改支持 preview 与 expected_revision |
| board.outline / pour / stitch / teardrops | 单一板框、[铜区优先级、热焊盘、泪滴补强](copper-finishing.md)与指定层对的缝合孔阵列。同时指定 preview=true 与 include_geometry=true 可获取实际裁切后的铜区或泪滴填充 |
| board.move_via / drag_tracks | 过孔直连端点随动。拖线时设置 shove_vias=true 可让原生过孔尝试移位 |
| board.routing_plan / impedance / route_bus | [布线工序、目标阻抗与总线匹配](routing-workbench.md)，支持可撤销的变间距整组扇出 |
| board.routing_report / routing_audit / beautify / optimize_topology | [逐网审查与走线整理](routing-style.md)，应用需预览版本及指纹 |
| board.rules_report / cleanup | 查询指定网络和层的生效规则，预览和执行冗余线清理 |
| board.route / reroute_track | 首选、继承、手动和智能缩颈布线。拖动受阻后可预览保留两端的[局部重布](rules.md#拖动受阻后的局部重布) |
| board.width_review / width_trial | [复核走线宽度](rules.md#复核试算与提交)、连续路径及缩颈。可在副本上同时试算规则、批量调宽与折点补偿 |
| board.route_pair / tune | 两端成行或成列的差分对，支持不等距扇出、[同层绕障](routing-workbench.md#同层差分绕障)、[成对换层](routing-workbench.md#跨层差分绕障)和水平或垂直单段的[交互式调长](routing-workbench.md#交互式蛇形调长) |
| board.autoroute | grid 多层有界搜索或 walkaround 逐条绕障。没有全局拆线重布保证 |
| board.analysis | 同层去重铜长、估计延时与裸微带阻抗。按连续参考面假设，忽略分支路径和过孔时延。公式参考 [NI Ultiboard User Guide，第 188 页](https://download.ni.com/support/manuals/374488a.pdf#page=188) |
| board.connectivity / drc / export | 物理连接分组、规则检查与原生 Gerber X2、Excellon、贴片 CSV、SVG、机械 STEP。无贴装的面不生成空钢网层 |

### 交付包接口

在原生板上选择[嘉立创配置](manufacturing.md)可生成 RS-274X 制板压缩包、可选 BOM/CPL 和装配图。指定 `previous_manifest` 可比较交付物及压缩包内图层。通用配置保留原有 X2 输出。

调用 `board.export` 并指定 `format="release"`、`preview=true` 和 `block_warnings=true`。旧调用传入的布尔值记在 `manifest.requested_block_warnings`，生效的 `manifest.block_warnings` 始终为真。在回复中检查 `ready`、`manifest.inspection` 和 `manifest.items`。正式输出时传入相同格式、文档、修订及警告策略，设置 `preview=false`，并提供预检返回的 `preview_sha256` 及尚不存在的目标目录 `path`。若内容、策略或修订发生变化，重新预检。成功后 `files` 列出交付路径，目录内的 `manifest.json` 记录各文件校验值。

## 验证范围

- 原生设计文档独立运行。KiCad 作为文件交换格式或显式选择的外部检查工具。直接编辑导入板时，完整项目规则、重铺和派生制造输出仍可调用 kicad-cli。指定 engine=pcbcraft 可以检查导入板的当前投影，报告会说明省略的外部规则。
- 原生 STEP 输出供板框、孔槽和位置核对。器件使用外形包络，缺高度时用 1 mm 并报告警告。GLB 的参数化器件和 STEP 包络不能代替厂商公差数据。
- 新建与网格布线回归覆盖 2 至 64 的全部偶数层数，另有高层数过孔、层间规则、制造与仿真样板。任意多次换层和差分相位调节、替代料变体、三维场求解及板厂完整 DFM 仍待扩展。通过本地 DRC 后还需独立检查器件数据、制造工艺与样板。

运行 `cargo test -p pcb-session --test native_eda` 和 `npm --prefix frontend run test:ui` 可回归关键路径。UI 测试需要 Chromium，可用 PCBC_CHROMIUM 指定可执行文件。
