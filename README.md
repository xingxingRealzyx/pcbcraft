# PCBCraft

[English](README.en.md) · [安装与校验](INSTALL.md) · [GitHub Releases](https://github.com/xingxingRealzyx/pcbcraft/releases) · [贡献指南](CONTRIBUTING.md)

[GPL-3.0-only](LICENSE) · [第三方声明](THIRD_PARTY_NOTICES.md) · [官网](https://pcbcraft.ai/) · [EMCraft](https://github.com/xingxingRealzyx/emcraft-public) · [CircuitCraft](https://github.com/xingxingRealzyx/circuitcraft) · [ArrayCraft](https://github.com/xingxingRealzyx/arraycraft)

[![ci](https://github.com/xingxingRealzyx/pcbcraft/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/xingxingRealzyx/pcbcraft/actions/workflows/ci.yml)

PCBCraft 是基于 Rust 和 Tauri 的原生电子设计工具。从原理图、器件库、2～64 层偶数铜层 PCB 到规则检查、制造文件、整板三维和过程回放均可独立运行。KiCad 用于生态兼容和可选的外部复核。

## 从源码画第一块板

使用 Git、rustup 和平台编译工具，仓库会选择 Rust 1.92.0。本仓库的 `main` 是公开开发主线。首次构建会下载依赖，下面的示例无需访问私有器件库。Apple 芯片 Mac 可按[安装指南](INSTALL.md)使用公开预览包。

```sh
git clone https://github.com/xingxingRealzyx/pcbcraft.git
cd pcbcraft
cargo build --locked -p pcb-cli
root="$PWD"
out=$(mktemp -d)
(
  cd "$out" || exit 1
  "$root/target/debug/pcb" design --batch --fail-fast < "$root/docs/examples/routing.ndjson" > steps.jsonl
)
ls "$out/fabrication"
```

[七步示例](docs/examples/routing.ndjson)在 30 × 20 mm 双层板上放置两个焊盘，布设一段宽 0.50 mm、长 10 mm 的走线。检查通过后，输出目录中应有 6 份教学 Gerber 和 1 份清单。请勿直接投产。

## 离线选件

首次使用时，桌面与 CLI 可直接读取 [OpenBasics R1](library/open/README.md) 的 124 项自建通用器件。已有自有库优先。以下命令用于查看内置库中的 0603 电阻。

```sh
target/debug/pcb parts list --query '0603 10k'
target/debug/pcb parts inspect --part-id R_0603_10K
```

OpenBasics 涵盖电阻、电容、电感、LED、2.54 mm 排针和测试点，不含厂商订货号或实测模型。用于实物设计前请按实际器件核对尺寸、焊盘和极性。

公开源码包含自建 [TimingParts 示例](docs/ui-ux/NE555-器件模型/README.md)、[31 种建库模板](library/README.md)与 [S31 有线开发板演示](docs/examples/s31/README.md)。私有器件库、供应商模型和内部工程单独管理。可按[本地演示库](docs/parts-library.md#本地演示库)在隔离目录体验建库、选件和放置。

快速开始请看[原生多层板工作流](./docs/native-eda.md)，包括命令行示例、界面入口、验证范围和当前限制。

## 当前进展与后续计划

**0.1.0 · 公开预览**。具体工程能否投产取决于该工程的验收证据。

原理图与 PCB 同步、AI 布局布线、差分通道保护、DRC、板级信号与电源完整性筛查、热仿真、三维预览和制造文件导出均可用。工作台可调用 CircuitCraft 做电路分析，设计流程可用 EMCraft 复核天线，PCB 贴装数据可导入 ArrayCraft。

从[工程评审](docs/engineering-review.md)进入完整工作流。原理图支持[层次通道与装配变体](docs/sheet-channels.md)，布线工作台支持[跨层差分绕障](docs/routing-workbench.md#跨层差分绕障)和[交互式蛇形调长](docs/routing-workbench.md#交互式蛇形调长)。交付时可对比同一工程内已打开图纸的变更、核对 [STEP 网格](docs/cli-render.md#装配检查图片与模型)，并导出[拼板与制造图](docs/panelization.md)。

[Orion S31 双层板](https://pcbcraft.ai/cases/orion-s31/)已实现零飞线、零 DRC 错误和警告。天线预览未达到带内目标，外观、制造预检和需求确认仍有待处理项，整板保持 **HOLD**。这块板用于复验设计流程，尚未获准投产。

| 阶段 | 已有能力 | 仍需验证或扩展 |
| --- | --- | --- |
| P2 真实器件 | [逐件检查、层次模型和结构预检](docs/circuit-simulation.md#外部模型预检)，[TPS62162 独立启动验证](docs/tps62162-reference.md) | 原生参数化厂商模型、入库复核、实际负载与瞬态工况验证 |
| P3 设计工作台 | 子图显式更新、通道端口映射、选装变体、[成对多次换层](docs/routing-workbench.md)、调长与[端点路径复核](docs/pair-path.md) | 替代料变体、跨多个绕行层搜索、实测时延与回流验证 |
| P3 工程交付 | 同向拼板、工艺边、制造图、STEP 干涉筛查和版本评审 | 混拼、整拼贴装、机械公差及关闭图纸的历史比较 |
| P4 分发 | [本地升级回退演练](INSTALL.md#本地升级与回退验证)与 [Windows 和 Linux 构建矩阵](.github/workflows/native-builds.yml) | Developer ID 签名、公证、套件实际升级及跨平台原生发布验证 |

## 设计工作流

[应用电路](docs/application-design.md)支持从已审核模板计算外围选型、生成原理图、布局试布及按实际铜路复核。可从[原厂手册和评估板](docs/application-import.md)提取候选。

[布线工作流](docs/routing-workbench.md)将走线风格、总线匹配、去耦回路和目标阻抗接入设计规则。使用[逐网复核](docs/routing-style.md)检查结果，再处理[铜区、热焊盘与泪滴](docs/copper-finishing.md)。AI 新建整板时先[制定验收计划](docs/design-workflow.md#整板验收)。

在新建 PCB、工程模板或原理图转板时选择 2、4、6 至 64 的偶数铜层。通过「设计 → 叠层管理」查看或编辑铜层用途、层高、铜厚和介电常数。详见[叠层与过孔](./docs/native-eda.md#叠层与过孔)。

打开原生原理图，从「设计 → [原理图电路仿真](./docs/circuit-simulation.md)」核对器件和支路边界。公开 macOS 预览包已附带 CircuitCraft。源码构建可按[引擎准备说明](docs/circuit-simulation.md#准备本机引擎)单独安装。引擎可运行直流工作点、直流扫描、交流扫频和瞬态分析，查看电压与电流波形。CircuitCraft 0.3.0 还支持[参数扫描、容差角点和蒙特卡洛](docs/circuit-simulation.md#参数研究)，可导出样本和标称波形。CircuitCraft 0.6.0 新增[噪声分析](docs/circuit-simulation.md#噪声分析)，可查看输出和输入等效频谱、带内有效值，按噪声贡献回到原理图定位器件。

打开原生 PCB 后，可在「设计」菜单中配置[设计规则和布线检查](./docs/rules.md)，或选择「信号、电源与热仿真」运行[板级仿真](./docs/simulation.md)。大板可用 WebGL2 加速铜层绘制，状态栏显示实际渲染后端。信号阶跃和直流压降由 CPU 求解，macOS 可用 Metal 加速磁近场和稳态热计算。结果适用于方案筛查和改线对比。

从 PCB 的「器件来源」可[导出阵列贴装](docs/array-placements.md)，在 ArrayCraft 核对声孔、朝向与录音声道。ArrayCraft 0.3.0 可用 MVDR 和 MUSIC 分析多源方位并导出 MVDR 定向音频。

在仿真面板选择「整板扫描」，可按网络查看三维覆盖图、供电链和地压降、串扰、去耦与瞬态板温。在「供电」页预览加宽或重布，应用后整板复算，支持单步撤销。详见[整板筛查与供电优化](./docs/simulation.md#从整板筛查到修改走线)。

[嘉立创制造交付](docs/manufacturing.md)支持按工艺预检、回读 RS-274X 与钻孔、对比上版、输出制板 ZIP、SMT 工作簿和工程报告。桌面与 CLI 共用同一套检查。

当前版本提供 Tauri 2 桌面工作台、React/TypeScript 编辑界面和 Rust 文档引擎。画布使用纳米整数坐标，鼠标吸附由本地 WebAssembly 完成。

从「帮助 → 工作台指南」可直接进入工程、布线、规则、仿真和制造工具。「设置中心」集中管理中英文、浅色、深色、跟随系统、快捷键和布局。「恢复中心」将快照还原为独立副本。三维装配和制造预览共用 10 种阻焊颜色。

在原生 PCB 上按 `W` 选择规则首选、继承、手动或智能缩颈，布线中按 `L` 锁定宽度。「设计规则 → 线宽复核」可按全网或连续路径检查宽度，试算规则、批量调宽与折点补偿，再整组应用或撤销。检查后用 `[`、`]` 连续定位问题。

[桌面实现与验收](./docs/ui-ux/Implementation.md)列出各任务入口、实际界面、能力边界与复现方法。[设计索引](./docs/ui-ux/Workbench.md)包含可公开的 FigCraft 增补稿和图标源文件。

## 运行桌面版

在仓库根目录执行以下命令。开发环境使用 Rust 1.92、Node.js 24 和 npm。

```sh
rustup target add wasm32-unknown-unknown
npm ci --prefix frontend
cd crates/pcb-app
../../frontend/node_modules/.bin/tauri dev --features desktop
```

在 macOS 生成可离线启动的应用包：

```sh
# 工作目录为 crates/pcb-app
../../frontend/node_modules/.bin/tauri build --features desktop --bundles app --ci
open ../../target/release/bundle/macos/PCBCraft.app
```

### 文档与器件

[自有器件库](docs/parts-library.md) 支持从立创 EDA、KiCad 和原生文件制作候选器件。单件保存为 `.PcbPart`，发布库为 `.IntLib`。普通查询优先使用已安装的自有库，新装使用内置基础库。可在原理图和 PCB 上按位号检查来源及五类模型。

| 文档 | 可以完成的工作 |
|---|---|
| 原理图 `.SchDoc` | 放置器件、导线、连接点、电源端口和网络标签，仿真标称 RLC 与自有库已复核的 SPICE 子电路，提取网表、BOM 和 PCB |
| 原理图库 `.SchLib` | 编辑符号几何、引脚、编号和电气类型，绑定器件模型 |
| PCB `.PcbDoc` | 编辑板框、封装、走线、焊盘和过孔，控制图层、检查规则、导出制造文件 |
| PCB 库 `.PcbLib` | 编辑封装和焊盘，关联 STEP 模型、检查几何与映射 |
| 集成库工程 `.LibPkg` | 链接符号库和封装库，映射引脚、诊断未解析资源、编译为只读 `.IntLib`，从产物提取源库 |

数据库库作为独立的“其他库类型”保存为 `.DbLib`。它可以连接本地 SQLite、选择表，映射料号、符号与封装字段，并搜索和分页读取记录。

这些扩展名使用 PCBCraft 版本化 JSON 文件格式。KiCad 板可直接在 PCB 编辑器中移动封装、调整走线端点、弧中点和线宽。保存和另存为均使用原生 `.kicad_pcb` 文件，DRC 和制造输出使用当前编辑版本。文件对话框中的保存、撤销、重做与修订号校验由 Rust 管理。

从“帮助”打开 TimingParts 示例。在库工程中检查映射并编译，打开生成的 `.IntLib`。示例库可用于检查资源，只有经维护者审核并纳入正式库的器件才可放置。放置的器件携带符号、焊盘几何、三维封装、时域和频域资源，以及各自的单位、适用条件、来源和校验和。示例中的特性曲线是用于验证软件的演示数据。对于实际工程，应导入对应器件的模型和实测或供应商数据。

原理图可导出为自带符号定义的 KiCad 单页原理图、PDF、SVG 和 ERC 报告。通过“更新至 PCB”，可预览并应用已有布局的工程变更，保留已放置封装的坐标和走线。PCB 的交互布线支持正交和 45° 路径、网络继承与本地间距检查。

交互布线时点击起点和途经点，按 **V** 切到下一铜层，也可在图层列表直接选层。连接目标焊盘或按 **Enter** 提交整条线路。**Backspace** 退回一个途经点，**Esc** 取消草稿。线宽、过孔外径与孔径可在画布上方设置。预览期间不修改文档，提交后的走线、过孔和推挤修改可一起撤销、重做；导入 KiCad 板的过孔也可保存并重开。

布线模式包括直接、绕障和推挤。绕障搜索多个拐点并逐段验证铜间距和板边；推挤为阻挡的直线段重新布路，保留端点连接，支持有预算限制的级联。原生板可开启过孔推挤，连接的直线端点随动。锁定图元和焊盘保持固定。找不到合法路径时原图保持不变。换层默认使用通孔。手动布线可按层对选择盲孔、埋孔或相邻层微孔。

用选择工具拖动已有直线时，画布上方的「拖动模式」默认选中「推挤」。橙色虚线显示邻线让位后的位置，包括与直线相连的圆弧。沿已有连接段反复拖动时，简单接点会随之伸缩，缩至零长的连接段会移除。松手时按最后一次预览提交，一次撤销即可恢复。按 **Esc** 可取消拖动。要手动调整圆弧或直接平移图元，可切换为「直接移动」。

导入 KiCad 板的拖动栅格默认是 0.05 mm，可从状态栏按板调整。遇到过孔或焊盘等固定障碍时，预览会指出受限原因，有可用位移时会提前停下。推挤读取同名 `.kicad_pro` 的全局最小铜间距。有正值规则且新位置需要重铺铜时，松手后用本机 `kicad-cli` 在临时副本上重铺并检查，失败或出现新错误时保留原板。没有项目规则时仅检查本地几何与圆弧近似余量，覆铜保持固定。网络类和自定义规则仍需用完整的 KiCad DRC 复核。

飞线按网络的实际铜连接计算；“设计 → 未连接网络”支持筛选、定位和从连接起点开始布线，编辑和撤销后自动刷新。已填充覆铜参与连通分析；未填充覆铜、圆弧离散轮廓等分析限制会显示在面板中，制造前仍可用 KiCad DRC 复核。

制造输出支持 KiCad PCB、Gerber、Excellon、贴片坐标、SVG 和 STEP。KiCad 原始板的 DRC 及上述派生制造文件使用本机的 `kicad-cli`。工具可放在 PATH，也可通过 `PCBCRAFT_KICAD_CLI` 指定路径。原生 PCB 可独立检查连通性和几何规则，输出 Gerber、钻孔、贴片坐标、SVG 和 STEP 板体与器件包络。

文档检查和制造 DRC 的“定位”会聚焦问题位置、选中关联图元并显示相关图层；没有可选图元的 KiCad 问题也可按坐标标记。文档修改后须重新检查才能定位。KiCad DRC 在临时副本上重新填充覆铜并检查全部走线错误，保留当前文档和源文件。

### 命令行和自动化

从[命令行工作流](./docs/cli.md)开始。可直接运行[布线到制造预检的示例](./docs/examples/routing.ndjson)，在同一进程里用 `as` 保存返回值、`bind` 引用前面生成的文档标识和修订号、`expect` 核对工程结论。独立会话无需启动桌面。

常用入口包括[工程和命令目录](./docs/cli-coverage.md)、[图元选择与布局编辑](./docs/cli-scene.md)、[三维渲染与仿真对比](./docs/cli-render.md)及[偏好设置](./docs/cli-preferences.md)。三维导出使用 Node.js、前端依赖及无头 Chromium，过程录制与视频编码还需 FFmpeg。

```sh
cargo build -p pcb-cli
target/debug/pcb commands --json
target/debug/pcb board route --help
target/debug/pcb project create --name Demo --template multi_layer --layer-count 8 --path Demo
target/debug/pcb project open --path Demo
# 以下两行仅适用于通过 ./corpus/fetch.sh 自行下载了外部样例的用户
target/debug/pcb design document.summary --open corpus/boards/StickHub.kicad_pcb
target/debug/pcb design query.find --open corpus/boards/StickHub.kicad_pcb --params '{"type":"footprint","text":"USB"}'
```

`pcb design --batch` 为每行 `{"method":"…","params":{…}}` 输出一行 `{"result":…}` 或 `{"error":"…"}`。同一个进程保留打开的文档、活动标签及撤销历史。使用 `component.get`、`component.validate` 和 `component.sample` 可读取某个库器件或已放置实例的五项特性。

`board.connectivity` 返回当前修订的网络连通岛和飞线，也可在附着会话只读调用。`board.route` 接受 `waypoints`、`mode`（`direct` / `walkaround` / `shove`）、`via_diameter` 和 `via_drill`；途经点的 `layer` 表示从该点开始使用的铜层。`preview:true` 返回整条候选线路和被推挤的图元，默认在全部验证成功后以一次事务提交。坐标和尺寸均为整数纳米。

`board.drag_tracks` 接收走线 `ids` 和位移 `dx`、`dy`（纳米）。同时传入 `preview:true` 与 `allow_partial:true` 可预览受限位移。检查 `routed`、`limited`、`diagnostics` 和 `removed_ids`，再用 `applied_delta` 中的实际位移和原修订号 `expected_revision` 提交。正式提交始终要求位移完全匹配，不接受 `allow_partial:true`。

用 `pcb design --attach` 可以直接查询桌面正在编辑的内容，包括未保存的变更。启动 PCBCraft 并打开板图后，在 macOS 终端执行以下命令。

```sh
session="$HOME/Library/Application Support/cc.doublexing.pcbcraft/agent.json"
target/debug/pcb design document.summary --attach "$session"
target/debug/pcb design --batch --attach "$session" <<'JSON'
{"method":"view.describe"}
{"method":"board.connectivity"}
JSON
```

`--attach` 读取本机连接文件，和 `--open` 互斥。请勿分享连接文件。单次请求直接输出 JSON 结果，失败时向标准错误写入原因并返回非零退出码。批处理逐行返回结果或错误，单行失败后默认继续。需要出错即停时加 `--fail-fast`。

连接桌面可读取画布、坐标变换及当前文档，也可以用 `edit.propose` 携带目标文档和预期修订号提交编辑提案，由操作者在桌面审批。需要独立创建、修改、保存或编译文档时，使用不带 `--attach` 的独立会话。更多例子见 [CLI 与桌面会话](./AGENT.md)。

### 原有板级工具

已经能跑的：

- `.kicad_pcb` 双格式解析（旧版 net code / 新版 net 名）
- **写回**：6 块真板写出的文件 KiCad 10 都能打开，连通性与原文一致
- **元素对账**：`source == parsed + skipped + ignored`，解析器吞掉任何元素都判红
- **往返**：解析 → 写出 → 再解析，两份模型逐字段相等
- **渲染**：两个后端吃同一份绘制指令
  - `pcb render` → PNG，纯 CPU（tiny-skia），CI 和无头环境用
  - `pcb-view` → 开窗口，GPU（wgpu）：滚轮缩放、拖动平移、`1-9` 切层、
    左键选中图元并高亮、`Esc` 取消、`Q` 退出
  - 桌面工作台默认从顶面观察，可切换到底面或在图层列表叠加其他层。板框尺寸按 Edge.Cuts 中心线计算。鼠标指向铜箔时，同网走线、焊盘、过孔与覆铜按各自可见铜层的原色提亮，画布显示网络名。移开鼠标后恢复原亮度。
  - 工作台在本机按板文件记住观察板面、各面的图层显隐与活动层、缩放和平移位置，以及布线角度。切换标签或重新打开文件会恢复这些设置。另存的副本继承当前视图，之后可独立调整。
  - `pcb render` 和 `pcb-view` 默认显示顶面，传入 `--all-layers` 可叠加背面与内层。
  - 位号与丝印使用 [Newstroke 笔画字体](crates/pcb-render/assets/NEWSTROKE-LICENSE.txt)，保留原板的大小写、纵横尺寸、旋转与镜像

```bash
./corpus/fetch.sh
cargo run -p pcb-cli -- render corpus/boards/StickHub.kicad_pcb --out hub.png
```

两个后端吃的是同一份 `pcb-render` 指令列表（AGENT.md R2）：
`pcb-view` 用 lyon 三角化后交给 GPU，`pcb render` 直接光栅化。
「agent 看到的 = 人看到的」这条约束，现在有了第一个可执行的验证。

[路线图](ROADMAP.md)列出当前验证入口和早期阶段记录。

## 文档

| 文档 | 内容 |
|---|---|
| [ROADMAP.md](./ROADMAP.md) | 实现步骤、阶段 Gate、七条铁律、明确不做的事 |
| [命令行工作流](./docs/cli.md) | 原生工程、批处理、检查、离屏渲染和录制 |
| [AGENT.md](./AGENT.md) | CLI、桌面会话、视觉接口与编辑提案审批 |
| [FORMAT.md](./FORMAT.md) | 自有文件格式：id、排序、整数坐标、与 KiCad 的损失矩阵 |

## 架构

```
pcb-ir      数据模型（整数纳米坐标）
pcb-geom    几何内核
pcb-io      格式读写（kicad / gerber / excellon）
pcb-core    文档、事务、空间索引
pcb-drc     规则引擎
pcb-route   布线器
pcb-render  渲染指令列表（后端无关）
pcb-session 会话层：视口、选区、revision
pcb-cli     独立设计会话、批处理、离屏导出、对拍及桌面连接
pcb-wasm    wasm 绑定（前端交互走这里，不走 IPC）
pcb-app     Tauri 2 桌面壳、文件对话框、实时 agent 会话
frontend    React/TypeScript 桌面工作台和 Canvas 编辑器
```

依赖方向单向，反向依赖视为架构违规 —— 由 `cargo run -p xtask -- check-deps` 强制。

## 开发

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p xtask -- check-deps     # 依赖方向校验
```

CI 同时构建 macOS 应用包，并在浏览器中检验工作台与 Rust 会话。要在本地运行 UI 回归，在 `frontend` 目录执行 `npx playwright install chromium` 和 `npm run test:ui`。

### 真实板子对拍

`corpus/` 仅提供外部样例的清单和校验工具。下载后，在修改解析器前用基准版本生成本地快照，修改后执行最后一行对比。

```bash
./corpus/fetch.sh
cargo run -p pcb-cli -- conform corpus/boards --expected corpus/expected --update
cargo run -p pcb-cli -- conform corpus/boards --expected corpus/expected
```

它做三件事：不变量检查（引用的层/网是否存在、几何是否退化）、快照逐字节比对、
统计对账。详见 [corpus/README.md](./corpus/README.md)。

改动一律走分支 + PR，不直接推 `main`。分支命名、提交格式、PR 要求见
[CONTRIBUTING.md](./CONTRIBUTING.md)。

## 许可证

Copyright © 2026 PCBCraft contributors

本项目自研代码采用 [GNU General Public License 第 3 版](LICENSE)，仅限此版本（SPDX `GPL-3.0-only`）。软件按现状提供，不附带任何担保。第三方依赖和素材保留各自的许可与署名，详见[第三方声明](THIRD_PARTY_NOTICES.md)。单独获取的器件库、厂商模型和外部数据集不在本项目的授权范围内。
