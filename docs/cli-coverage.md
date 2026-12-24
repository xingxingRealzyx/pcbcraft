# CLI 能力覆盖和工程目录

## 查找命令

在仓库根目录运行 `cargo build -p pcb-cli --bin pcb`。下文的 `pcb` 指编译出的 `target/debug/pcb`，也可以使用已加入 PATH 的同名程序。

```sh
pcb commands
pcb commands board
pcb commands board.width_trial --json
pcb board width-trial --help
pcb query measure --start '{"x":0,"y":0}' --end '{"x":3,"y":4}'
pcb commands --json
pcb design --list
```

完整目录返回 JSON 数组。指定单个方法，例如 `pcb commands board.route --json`，会返回对应对象。列表包含原生会话方法，以及 CLI 提供的工程目录、布局操作、定位、离屏渲染、过程记录、快照、工况对比和桌面连接等命令。以本机输出为准。

| 字段 | 含义 |
|---|---|
| `method`、`description` | 供批处理使用的点号方法名及功能说明 |
| `params`、`required` | 顶层参数名，以及所有调用都必须传入的参数名。按格式、预览阶段和文档类型变化的条件由处理函数校验 |
| `effect` | `read` 查询，`session` 改变会话状态，`edit` 修改内存文档，`file` 保存文档，`export` 生成输出或写入文件 |
| `preview` | `none` 无预览开关，`only` 只预览，`optional` 默认应用，`default` 默认预览，`required` 必须显式给布尔值，`format` 取决于输出格式 |
| `headless`、`attached` | 能否在独立进程执行，以及能否连接正在运行的桌面会话执行 |
| `batch_only` | 需要 `pcb design --batch` 的连续会话，例如 `history.start` 和 `history.export`。`history.video` 单独执行时需要指定 `archive` |
| `alias_of` | 兼容别名对应的正式名称。库资源列表建议使用 `library.assets`，兼容 `library.asset_list` 和 `library.assets/list`。带斜线的别名仅支持点号形式 |

`pcb board width-trial` 与 `pcb design board.width_trial` 使用相同方法。分组选项将下划线转成短横线，如 `--expected-revision`。可以用 `--params` 传入整个 JSON 对象或 `@文件.json`，也可以逐项传参。重复提供同名字段会报错。嵌套字段 `params` 在分组选项中写作 `--arguments`，用于 `edit.preview` 和 `edit.propose`。

独立模式的 `query.measure` 可直接读取两点坐标并计算距离，示例的两点相距 5 nm。更多定位和布局操作见[二维画布与布局](cli-scene.md)。

独立进程中的编辑保存在内存里。使用 `--open` 可按顺序打开多个文件。批处理按行读写 JSON，在一个进程内保留活动文档、对象 ID 和撤销历史。`--fail-fast` 遇到首条错误就停止，之前成功的编辑及磁盘写出仍生效。坐标、线宽、间距默认使用整数纳米，其他单位按字段名指定。

## 保存并重开多页原生工程

```sh
pcb project create --name Lab --template multi_sheet --unit mm --path ./Lab
pcb project open --path ./Lab
pcb design --batch --fail-fast <<'JSON'
{"method":"project.open","params":{"path":"./Lab"}}
{"method":"document.configure","params":{"expected_revision":0,"changes":{"title":"Lab v2"}}}
{"method":"project.save","params":{"path":"./Lab-v2","expected_revision":1}}
JSON
```

- `project.create` 支持 `sheet`、`two_layer`、`multi_layer`、`multi_sheet`。含 PCB 的模板可传 `--layer-count`，取 2 至 64 的偶数，详情见[叠层与过孔](native-eda.md#叠层与过孔)。指定 `--path` 时，新建完整工程目录并重新打开各页。不传路径时只创建内存工程。多页工程请使用 `project.save` 或创建时指定路径，单文档的 `--save-as` 不适用于工程命令。
- `project.save` 将当前工作区的原生原理图和板图导出到一个**尚不存在**的目录。默认按活动文档所属工程分组，也可以用 `document_id` 指定分组依据，`expected_revision` 校验该文档的修订号。没有分组或传入 `all=true` 时包含所有已打开的原生图纸。库文件及导入的 KiCad 板不加入目录。请先打开要一起保存的图纸及其主图、关联原理图。
- 原文件路径、未保存标记和撤销历史保持不变。目标目录与临时目录位于同一文件系统。程序先写入并校验所有成员，再以不覆盖已有目标的方式一次性发布。重名文件自动追加 `-2`、`-3` 等后缀。清单 `project.json` 记录格式 `pcbcraft.project/1`、按标签顺序排列的成员及活动页的持久 `design_id`。成员文件保留原生格式、修订号、工程关系和扩展字段。旧文档缺少 `design_id` 时会在导出副本中补入。
- 共享模型和覆铜缓存由存储层自动维护。工程交付需包含 `models/`，单张图纸另存到新位置时仍会内嵌全部数据。参见[保存和移动工程](native-eda.md#保存和移动工程)。
- `project.open` 与带路径的 `project.create` 需要空会话。程序先核对文件名、类型、持久标识、活动页、主图及 PCB 关联，拒绝重复标识、路径穿越、符号链接及残缺工程。所有文件都可读取后才切换会话。重开的成员为已保存状态，使用新的运行时标签 ID。后续调用请从返回的工作区读取当前 `id`，不能把 `design_id` 当成运行时 `document_id`。撤销历史、剪贴板和未提交的预览不随目录保存。

## 编辑和审批

用 `document.get` 读取当前修订号，在同一会话里将 `expected_revision` 传给后续试算和提交。对需要复核的操作先传 `preview=true`，核对返回的候选、诊断和可提交状态。再保持参数不变，传 `preview=false`。例如 `board.reroute_track` 要求同时将 `trial_fingerprint` 回填为 `expected_fingerprint`。`board.export` 仅在 `format=release` 时支持预检，正式交付还需相同的 `block_warnings`、目标路径及预检的 `preview_sha256`。完整设计和生产步骤见[原生工作流](native-eda.md)与[布线规则](rules.md)。

附着桌面时，`view.describe`、`view.capture` 读取实际窗口内的画布。`edit.propose` 将编辑加入待审批队列。操作员在桌面审查、批准或拒绝。附着下的离屏渲染和快照命令在 CLI 本地处理桌面返回的数据，文件路径由 CLI 处理。权限边界见[会话说明](../AGENT.md)，渲染依赖及参数见[渲染说明](cli-render.md)。

以下私有消息由桌面窗口使用。自动对照脚本逐项核实这些例外仍存在，并检查它们没有成为公开命令。

| 消息 | 仅供桌面使用的原因 |
|---|---|
| `design_request` | Tauri 的调用通道，实际设计方法逐项检查 |
| `file_dialog` | 由用户在原生文件选择框中指定路径 |
| `workbench_state` | 同步窗口外观、语言、未保存草稿和关闭提示 |
| `studio_save` | 处理窗口中已有画布的字节及保存对话框 |
| `view.publish` | 返回特定窗口捕获请求对应的像素及视口状态 |
| `agent.proposals` | 供桌面操作员查看待审核队列 |
| `agent.approve`、`agent.reject` | 保留人工审批，提交提案的客户端不能自行批准或拒绝 |

## 自动对照

```sh
cargo test -p pcb-session --lib design::catalog
cargo test -p pcb-cli --test project
npm ci --prefix frontend
node --test frontend/scripts/cli-coverage.test.mjs
```

- [Rust 目录测试](../crates/pcb-session/src/design/catalog/tests.rs)提取生产代码的点号分发名称，与[原生目录](../crates/pcb-session/src/design/catalog.rs)双向核对。检查重复字段、必填参数、别名及预览标记，并在隔离会话中调用每个已登记方法，验证能进入对应处理分支。
- [工程集成测试](../crates/pcb-cli/tests/project.rs)通过真实二进制创建、导出和重开多页工程，覆盖文件冲突、修订、无效关联和打开失败时的状态保护。
- [前端对照测试](../frontend/scripts/cli-coverage.test.mjs)使用 TypeScript 类型检查器解析调用点、条件表达式、字符串联合类型和本地转发函数。每个公共请求和可静态识别的顶层参数都要出现在实际二进制的命令目录中。同时核对 `pcb design --list`、每项 JSON 帮助和所有分组选项。已有最新调试二进制时，可设置 `PCBC_SKIP_BUILD=1` 跳过编译。
- 新增原生方法时同步更新分发、原生目录及行为测试。CLI 组合操作登记在 [operations.rs](../crates/pcb-cli/src/operations.rs)。开放附着权限需要独立审核。新增私有桌面消息时同步更新表格和脚本中的原因。

这些对照检查覆盖命令名称、能静态解析的参数和帮助入口。动态拼装对象的全部值域、求解器结果、界面手势及图像质量由各功能的行为测试单独验证。
