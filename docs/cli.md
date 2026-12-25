# PCBCraft 命令行工作流

`pcb` 直接运行本地设计会话。脚本可以新建多页工程、编辑原理图和板图、同步器件、布线、检查、仿真、导出并保存。独立运行无需启动桌面或常驻服务。读取桌面未保存的内容时才需要连接窗口。

AI 整板工程先用 `pcb project requirements` [收集和复核需求](design-workflow.md#在设计前收集需求)，再执行 [计划、验收和发布](design-workflow.md#整板验收)。三个命令为 `pcb project plan`、`pcb project verify`、`pcb project publish`。单项检查或普通导出不能代替整板验收。

走线前用 `pcb board routing-plan` 检查工序，使用 `pcb board impedance` 反算约束。整组试布、应用和逐网复核见[布线工作流](routing-workbench.md)。[风格报告与整理](routing-style.md)及[铜区与泪滴](copper-finishing.md)均可直接在 CLI 执行。

[应用电路](application-design.md)介绍参数化选型、原理图、相对布局、试布、检查和复用。

[器件库工作流](parts-library.md) 介绍首次同步、立创 EDA 和 KiCad 导入、原生单件、候选审核发布与逐位号溯源。

`pcb sheet simulate` 默认预检原理图。可用 `--supply` 指定独立直流供电，交流激励另支持 `bias_v`。通过 `--study` 传入[参数扫描、容差角点或蒙特卡洛](circuit-simulation.md#参数研究)配置，确认预检指纹后执行。局部试算先核对开路端点，有 SPICE 子电路时先核对来源与端口，再传 `--preview false` 和 `--expected-fingerprint` 调用本机 CircuitCraft。详见[原理图电路仿真与 AIR 31 复位支路示例](circuit-simulation.md)。

`pcb board array-placements` 按自有库料号导出封装原点、面别、旋转和板厚。[阵列贴装导出与声道映射](array-placements.md)介绍与 ArrayCraft 的坐标约定和双面阵列验证。

## 先跑通一块小板

在仓库根目录执行以下命令。示例在临时目录创建一块 30 × 20 mm 的双层测试板，放两个焊盘并连接，要求走线已提交、DRC 通过且制造预检就绪，再写出预检对应的文件。

```sh
cargo build --locked -p pcb-cli --bin pcb
export PATH="$PWD/target/debug:$PATH"
pcb commands
pcb commands board.route --json
pcb board route --help

recipe="$PWD/docs/examples/routing.ndjson"
work="$(mktemp -d)"
(cd "$work" && pcb design --batch --fail-fast < "$recipe" > steps.jsonl)
ls "$work/fabrication"
```

[示例输入](examples/routing.ndjson)也由[集成测试](../crates/pcb-cli/tests/headless.rs)执行。示例先断言整板布线质量通过，再预检制造包，不会提交订单。原生制造输出强制拦截错误和警告。AI 正式交付还须通过 [整板验收](design-workflow.md#整板验收)。

## 单次调用

```sh
board=corpus/boards/StickHub.kicad_pcb
pcb document summary --open "$board"
pcb query find --open "$board" --type footprint --text USB --limit 5
pcb design query.find --open "$board" --params '{"type":"footprint","text":"USB","limit":5}'
pcb query measure --start '{"x":0,"y":0}' --end '{"x":3000000,"y":4000000}'
pcb render 2d --open "$board" --highlight-net GND --width 1200 --out "$work/gnd.png"

pcb document new --kind pcb --name Demo --save-as "$work/blank.PcbDoc"
pcb board outline --open "$work/blank.PcbDoc" --w 30000000 --h 20000000 \
  --save-as "$work/outlined.PcbDoc" --result "$work/outline.json"
pcb snapshot create --open "$work/outlined.PcbDoc" --out "$work/checkpoint.json"
pcb snapshot restore --path "$work/checkpoint.json" --save-as "$work/recovered.PcbDoc"
```

- `pcb commands --json` 与 `pcb design --list` 输出同一目录。按组查询用 `pcb commands board`，按方法查看必填字段、预览方式和权限用 `pcb commands board.width_trial --json`。原有的 `pcb render <KiCad 文件>`、`pcb drc`、`pcb conform` 等工具仍可用。
- 分组命令使用短横线，点号方法和 JSON 参数使用下划线。例如 `pcb board width-review --net VCC` 对应 `board.width_review`。对象、数组可直接输入 JSON 或 `@文件.json`。整组参数用 `--params @参数.json`，内嵌的 `params` 字段用 `--arguments`。坐标、长度和线宽默认使用整数纳米，1 mm 等于 1,000,000 nm。
- 单条命令成功时输出 JSON。指定 `--result` 后把结果写入新文件，并在标准输出报告文件路径。失败时返回非零退出码。方法执行成功仍可能返回 `valid=false`、`passed=false`、`routed=false` 等工程结论。CI 可以用下节的 `expect` 检查。独立的 `pcb drc <文件> --json` 在发现违例时退出码为 2。
- `--open` 可以重复，最后打开的文档成为活动文档。每次调用都从新会话开始。新建或直接编辑活动文档时用 `--save-as` 写出新文件，已有文件、预览和未提交的布线会被拒绝。针对多个文档的编辑、需要预检指纹的操作和撤销重做应放进同一批处理。显式执行 `document.save` 可以写回原文件。
- `snapshot.create` 只保存原生原理图或 PCB 的恢复点。恢复时生成独立副本，重新分配设计标识，解除原有工程关联。保留多页工程关系请用 `project.save` 和 `project.open`。

自动布线电源和地网络时，应检查结果中的 `power_clearance_relaxed`：非空表示这些成功线路未找到更宽裕的通道，已按原间距规则回退；每项给出网络、端点及原先尝试的额外间距。`grid` 和 `walkaround` 均返回该字段，后者还用 `power_clearance_preferred` 列出应用偏好的线路。此字段为空不表示全部布通，还应检查 `failed`、`connected` 和最终 DRC。需要强制预览不能回退时，批处理可使用 `"expect":{"/power_clearance_relaxed":[]}`；依据工程的电流和制造条件设定线宽，详见[布线规则](rules.md)。

## 让上一步的结果成为下一步参数

下面假设自有库已发布 `R_0603`，可用 `pcb parts inspect --part-id R_0603` 核对。示例创建含原理图和 PCB 的工程，在原理图放置 R1，生成并应用 ECO，再从引脚查找板上焊盘。请在空目录运行，避免与已有的 `Demo` 目录重名。

```sh
pcb design --batch --fail-fast <<'JSON'
{"method":"project.create","params":{"name":"Demo","template":"two_layer"},"as":"proj"}
{"method":"parts.place","params":{"part_id":"R_0603","reference":"R1","x":0,"y":0}}
{"method":"sheet.eco","bind":{"board_id":"proj#/documents/1/id"},"as":"eco","expect":{"/changes/0/reference":"R1"}}
{"method":"sheet.apply_eco","bind":{"board_id":"eco#/board_id","board_revision":"eco#/board_revision","expected_revision":"eco#/sheet_revision"}}
{"method":"query.probe","params":{"reference":"R1","pin":"1"},"expect":{"/matches/0/board_reference":"R1"}}
{"method":"document.summary","as":"board","expect":{"/counts/pad":2}}
{"method":"board.outline","params":{"w":40000000,"h":24000000},"bind":{"expected_revision":"board#/revision"},"expect":{"/committed":true}}
{"method":"project.save","params":{"path":"Demo"}}
JSON
pcb project open --path Demo
```

每个非空输入行是一个 JSON 对象，输出逐行返回 `{"result":…}` 或 `{"error":"…"}`。同一进程共享工作区、剪贴板、修订历史、命名结果和录制状态。

| 字段 | 用法 |
|---|---|
| `method` 和 `params` | 方法名必填，参数默认是空对象。省略文档标识时使用活动文档 |
| `as` | 给成功的返回值命名。最多缓存 64 个结果，名称非空、唯一且不含 `#`。大报告只在后续需要时缓存 |
| `bind` | 按 `名称#/JSON指针` 取值，填入指定的顶层参数，保留数组、数值和布尔值类型。例如 `{"report":"sim#"}` 引用完整报告。与 `params` 同名、结果不存在或指针无效会在执行前失败 |
| `expect` | 执行后核对返回值中每个 JSON 指针对应的精确值。例如 `{"/valid":true,"/unconnected_count":0}`。字段缺失也会失败，不保存本行的命名结果 |

默认逐行继续，即使某行出错，整个输入流也可能正常结束。自动化任务建议加 `--fail-fast`，第一条错误会返回非零退出码及行号。它会停下后续步骤，已执行的编辑和写出仍然生效。将预览、DRC 和仿真检查放在持久化步骤之前。保留更多诊断时可由上层程序逐行读写标准输入输出，根据返回值决定下一个请求。

## 记录编辑并回放

在空目录运行以下示例。录制使用 FFmpeg，可以通过 `PCBC_FFMPEG` 指定可执行文件。

```sh
pcb design --batch --fail-fast <<'JSON'
{"method":"document.new","params":{"kind":"pcb","name":"Recording"}}
{"method":"history.start","params":{"width":960,"height":540}}
{"method":"board.outline","params":{"w":30000000,"h":20000000}}
{"method":"object.pad_array","params":{"rows":2,"columns":3,"x":-5400000,"y":635000}}
{"method":"document.undo"}
{"method":"document.redo"}
{"method":"history.list"}
{"method":"history.export","params":{"path":"history.json"}}
JSON
pcb history video --archive history.json --out replay.mp4 --seconds 0.5 --fps 24
```

`history.start` 捕获初始画面，随后按文档修订生成二维画面。可暂停、继续、清空和查询，方法为 `history.pause`、`history.resume`、`history.clear`、`history.list`。每个文档最多保留 180 帧和 24 MiB 的 JPEG 数据。超限时移除最早的帧，`skipped` 给出数量。捕获失败会暂停录制，可读 `last_error` 排查，已提交的编辑仍有效。

`history.export` 生成桌面可导入的 `pcbcraft.history/1` 文件，包含可见图像及修订信息。请在关闭文档前导出。记录只能回放画面，用于继续编辑的设计数据需另存。`history.video` 可直接读取桌面导出的记录，也可在同一批次中省略 `archive`。支持 MP4 和 WebM，输出 1280 × 720，`seconds` 为每帧停留秒数。旋转三维板和热场动画用 `render.video`，该命令的 `seconds` 表示视频总时长。

## 选用对应的能力与运行环境

| 任务 | 说明 |
|---|---|
| AI 设计与验收 | [设计任务](design-workflow.md)。`pcb task auto --open board.PcbDoc` 自主比较重布、功能区重排和跨区组合，评审后复核，以一次可撤销操作采纳 |
| 设计、器件库、布线、规则、仿真和制造 | [原生工作流](native-eda.md)、[布线规则](rules.md)。原生板可独立完成检查和制造导出。KiCad 导入板的完整 DRC、部分重铺铜和制造输出使用本机 `kicad-cli` |
| 工程目录、方法覆盖与自动回归 | [命令目录说明](cli-coverage.md)。新增公开请求和静态参数由测试与实际 CLI 对照 |
| 二维导出、选择、布局和引脚关联 | [二维与布局](cli-scene.md)。纯 Rust 离屏渲染。几何移动用 `object.move`，需要邻线推挤用 `board.drag_tracks` |
| 三维装配、GLB、仿真投影、视频及报告对比 | [离屏渲染](cli-render.md)。三维使用 Node.js、前端依赖和无头 Chromium，视频需要 FFmpeg。工况对比直接读取报告。整板仿真须同时检查覆盖和假设 |
| 主题、语言、单位、布局、快捷键和恢复设置 | [偏好配置](cli-preferences.md)。桌面通过环境变量选择共享文件，默认继续使用原有本地偏好 |
| 实时视口、未保存的设计和人工审批 | [桌面连接](../AGENT.md)。`view.describe`、`view.capture` 和 `edit.propose` 需要 `--attach`。审批留在桌面。独立设计不需要连接文件 |
