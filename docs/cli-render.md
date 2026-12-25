# CLI 离屏三维渲染与仿真对比

`pcb render` 的三维子命令可以直接读取 PCB 文件，或通过 `--attach` 获取桌面中尚未保存的文档快照。渲染在本机完成，不启动工作台、不操作桌面窗口。`pcb simulation compare` 仅读取两份报告，使用 Rust 完成对比。

## 安装可选渲染依赖

在仓库根目录构建 CLI，并为三维渲染安装 Node.js 依赖和 Chromium。仓库使用 Vite 7，建议使用 Node.js 22.12 或更高版本。

```sh
cargo build -p pcb-cli
export PATH="$PWD/target/debug:$PATH"
npm ci --prefix frontend
(cd frontend && npx playwright install chromium)
pcb system info
```

- 已有 Chromium 或 Chrome 时，可改用 `PCBC_CHROMIUM` 指定可执行文件，省去浏览器下载。例如 macOS 可设置 `export PCBC_CHROMIUM="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"`。
- 源码构建默认使用 `frontend/scripts/headless-render.mjs`。移动仓库后，可用 `PCBCRAFT_RENDERER` 指向该脚本。请同时保留对应版本的前端源码与依赖。`pcb system info` 可核对脚本位置，`renderer_installed` 只检查脚本是否存在。
- PNG 和视频需要 WebGL 2，可使用 Chromium 的软件渲染。装配检查与 GLB 导出直接处理三维几何，无需 WebGL 上下文。STEP 资源使用本地 OCCT WebAssembly 解析。
- 离屏渲染器按 8 MiB 分块传输原始文档快照，避免大型装配超过 Chromium 单条消息的容量。分块在本机内存中完成，保留全部模型资源和位号。
- 视频还需要 FFmpeg。默认从 `PATH` 查找 `ffmpeg`，也可设置 `PCBC_FFMPEG`。MP4 使用 `libx264`，WebM 使用 `libvpx-vp9`。
- `simulation.compare` 和原生二维导出 `render.2d` 无需上述可选依赖。

## 装配检查、图片与模型

以下命令使用仓库自带的 StickHub 板。每个 `--path` 都要指向已存在目录下的新文件。三维导出拒绝覆盖现有文件。

```sh
board=corpus/boards/StickHub.kicad_pcb
pcb render assembly --open "$board" --path assembly.json
pcb render 3d --open "$board" --view iso --finish 4 --width 1600 --height 1000 --path board.png
pcb render glb --open "$board" --estimates false --path board.glb
pcb render video --open "$board" --fps 24 --seconds 6 --path orbit.mp4
```

渲染成功后，标准输出包含 `path`、`mime_type`、`bytes`、`sha256`、`document_id`、`revision`、板尺寸、孔数、装配数量及警告。`width` 和 `height` 表示板框毫米尺寸，`width_px` 和 `height_px` 表示图片或视频像素尺寸。需要将摘要另存为 JSON 时，使用另一条路径的 `--result`。

| 方法 | 文件与内容 |
|---|---|
| `render.assembly` | `.json`，`pcbcraft.assembly/1`。列出位号、面别、原点、旋转角、外形尺寸、模型来源、模型问题及潜在接触对。 |
| `render.3d` | `.png`，按指定视角生成装配图，可叠加仿真结果。 |
| `render.glb` | `.glb`，仅导出可见几何与材质，使用米制、Y 轴向上，附带完整装配摘要。 |
| `render.video` | `.mp4` 或 `.webm`，摄像机绕板一周，可叠加仿真结果。逐帧送入编码器，输出无音轨。 |
| `render.field` | `.png`，将指定仿真网格投影至板面并附数值图例。默认顶视、隐藏器件。 |

三维预览、PNG 和旋转视频每帧按可见装配范围更新相机裁剪面，缩放或旋转时可分辨紧邻的表面。对 STEP 中贴在实体外侧、厚度不超过 2 µm 的独立薄层，渲染器按局部轴向和支撑范围识别印字，只对朝外三角面做光栅化深度偏移。该处理保留顶点、装配位置和干涉检查结果。若两个实际零件共面或相交，仍需检查模型和装配。GLB 查看器使用自己的深度设置。

装配检查使用旋转包围盒做干涉初筛，允许 1 µm 的网格舍入误差。`kind` 为 `step` 时表示已校验并载入绑定的 STEP，`parametric` 和 `bounds` 分别表示参数化估算与包围盒估算。`problem` 说明模型缺失或降级原因。`contact_count=0` 仍需结合模型覆盖率和机械公差进行复核。

报告保留初筛的 `contacts` 和 `contact_count`，另以 `mesh_checks` 按实例 ID 与位号逐对列出窄阶段结果。检查使用装配坐标下的三角网格，对两者执行表面相交和三方向射线奇偶测试。桌面可在「疑似干涉」点选一对器件。命令行摘要中的 `mesh_contact_count` 只计接触和疑似包含，`unchecked_pairs` 统计缺模型或无法判定的候选对。没有初筛候选时，两项均为零。单个器件缺少 STEP 请核对 `step_count` 和 `parts[].problem`。

| finding | 解释 |
| --- | --- |
| `surface_contact` | 三角形接触或相交，需核对实际装配面 |
| `contained` | 网格代表点落在另一网格内，疑似完全包含 |
| `no_intersection_found` | 此次筛查未发现网格相交 |
| `estimated` | 至少一件没有可用 STEP，保留包围盒提示 |
| `unresolved` | 射线结论不一致、网格异常或计算失败 |

非封闭网格、非常薄的形体、单网格内分离的多个实体及公差累积都可能影响结论。本检查仅处理器件对，仍须核对机械壳体、器件最大外形及装配公差。

### 外观与相机

整板 3D、离屏 PNG 和视频共用同一套环境反射与正反面照明。板面将阻焊、开窗、覆铜和丝印分层着色，表面起伏只影响光照。颜色相近的材料可能呈现相同的反射效果，因为 STEP 材质依据面色估算，保留模型原有颜色。环境光、背景和投影不会写入装配文件。GLB 包含颜色、粗糙度及金属度，在其他查看器中会使用该查看器的光照。加工尺寸与装配检查仍按原始几何计算。

| 参数 | 适用范围 | 约定 |
|---|---|---|
| `--finish` | PNG、GLB、视频 | 0 绿、1 紫、2 红、3 黄、4 蓝、5 白、6 黑、7 粉、8 哑绿、9 哑黑。默认 0。 |
| `--mask`、`--silk` | PNG、GLB、视频 | 分别控制阻焊和丝印。布尔值，默认开启。 |
| `--components`、`--estimates` | PNG、GLB、视频 | 分别控制元件与估算外形。默认开启，`render.field` 默认关闭元件。 |
| `--view` | PNG、视频 | `iso`、`top`、`bottom`、`side`、`reverse`。普通 PNG 默认等轴视图，视频根据视角选择环绕俯仰角。 |
| `--width`、`--height` | PNG、视频 | 128 至 4096 的整数。默认 PNG 为 1920 × 1080，视频为 1280 × 720。视频宽高均需为偶数。 |
| `--fps`、`--seconds` | 视频 | 每秒 1 至 60 帧，时长 0.1 至 60 秒，默认 24 帧、6 秒。总帧数取乘积四舍五入，至少两帧。 |

## 生成仿真场投影

使用已配置电源负载、激励和热源的原生 PCB（支持 2 至 64 层偶数叠层），例如仓库外的 SwiftF405 A3。先运行整板仿真并保存返回的报告。通过 `--report @文件` 引用它。

```sh
board=../SwiftF405-A3/SwiftF405.PcbDoc
pcb board simulate --open "$board" --mode board --backend cpu --duration-s 1800 --frames 24 --result board.json
pcb render field --open "$board" --report @board.json --field thermal --path thermal.png
pcb render field --open "$board" --report @board.json --field ground --view bottom --path ground.png
pcb render 3d --open "$board" --report @board.json --field emc --opacity 0.85 --path near-field.png
pcb render video --open "$board" --report @board.json --field thermal --transient true --seconds 4 --path thermal.webm
```

`--field` 默认 `thermal`，`--opacity` 取 0 至 1，默认 0.8。报告必须来自 `board.simulate`。有 `board_data_sha256` 时，板图指纹必须匹配，重新打开同一文件仍可复用。旧报告缺少指纹时，要求文档 ID 和修订号同时一致。缺失通道、无效掩码、网格与板框不匹配均会终止导出。

| 场 | 数据来源与解释 |
|---|---|
| `thermal` | `thermal.temperatures_c`，按 `active_mask` 显示有效网格。按所有铜层覆盖率与铜厚合计面内导热，两面投影同一二维稳态板温，单位 °C。器件结温需要另行评估。 |
| `ground` | `ground.layer_grids` 给出每个与回流源连通的铜层及可读掩码，单位 mV。旧报告可沿用 `ground.top_mv`、`bottom_mv` 及其掩码。 |
| `emc` | `emc.field_ut` 或整板 `sweep.combined.field_ut`。按采样顶点插值，将指定探头高度的准静态磁场投影到板面，单位 µT。 |

对于 `render.field`、`render.3d` 和 `render.video`，仅 `--field ground` 接受 `--layer`。可从报告的 `ground.layer_grids[].layer` 中选择回流铜层。例如，在含有 `In62.Cu` 回流结果的 64 层板上生成单层压降图。

```sh
pcb render field --open "$board" --report @board.json --field ground --layer In62.Cu --view top --path inner-return.png
```

所选层的电位网格会投影到两个可见外表面，图例标出实际铜层及深度，`projection.layer` 和 `projection.z_nm` 记录所选切片。相机方向由 `--view` 决定。缺少指定层或该层与回流源不连通时导出失败。省略 `--layer` 时，若顶、底层都有结果，则两面分别绘制各自的网格，使用同一量程。其余情况自动选择已连通单元数最多的层。可用 `projection.projected_layers` 查看实际投影的层名。

摘要中 `projection` 记录有效样本数、网格尺寸、量程、单位和采样区域。元件可能遮挡投影，可用 `--components false` 查看板面。视频默认绕静态场旋转。使用 `--transient true` 可在热场视频中按物理时间回放上电升温。此模式要求报告含有 `thermal.transient`。每个视频帧在相邻采样点之间对温度线性插值，整段沿用同一量程，图例显示仿真秒数和当前峰值。工程判定应查看原报告里的 `passed`、`complete`、覆盖范围及模型假设。

## 比较两份工况

```sh
pcb board simulate --open "$board" --mode board --backend cpu --duration-s 1800 --frames 24 --ambient-c 45 --result warm.json
pcb simulation compare --before @board.json --after @warm.json --result comparison.json
```

`pcbcraft.simulation_comparison/1` 记录两份报告的文档、修订号、板图指纹、求解模式和通道消息。`same_inputs` 比较求解模式及参数，忽略会话标识 `document_id` 和 `expected_revision`。`changed_inputs` 列出新增、移除和变化的参数。`same_board` 按板图指纹判定，缺少指纹时为 `null`。

`metrics` 包含板温峰值、单网最大压降、最大地压降、近场峰值、最大过冲和已计算网络数。`delta` 为后值减前值。缺失数据或求解模式不同会返回 `null`。板图或多项输入同时变化时，`warnings` 提醒不能将结果变化归因于单个参数。

`thermal_grid` 按坐标对齐两份报告的板温数据，排除任一方掩码无效的格点。求解范围、板框坐标和网格尺寸一致时，它列出共有有效样本数、最小温差、最大温差、平均温差和绝对温差最大的网格中心坐标。网格不一致或无重合样本时返回 `comparable=false` 及原因。

`gaps` 分别列出未覆盖网络、未知负载焊盘和未录入耗散功率的器件。`added` 与 `removed` 表示缺项列表的变化。列表为空表示报告明确列出零项，`null` 表示缺乏该项数据。

## 脚本与回归测试

上述命令也可使用点号方法和 JSON 参数，例如下列两种形式。`--params @文件` 读取完整参数对象。`report`、`before` 和 `after` 均可在参数对象中使用 `@文件`。

```sh
pcb design render.field --open "$board" --params '{"path":"map.png","report":"@board.json","field":"thermal"}'
pcb design simulation.compare --params '{"before":"@board.json","after":"@warm.json"}'
```

运行渲染器回归测试。若已设置 `PCBC_A3_DIR` 并提供 SwiftF405 A3 R51 目录，将额外检查三种实板投影。视频测试要求 FFmpeg 可执行。

```sh
(cd frontend && node --test scripts/headless-render.test.mjs)
cargo test -p pcb-cli comparison
```
