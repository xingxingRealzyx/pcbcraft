# CLI 二维画布、引脚联动与布局编辑

使用 `pcb render 2d` 导出文档快照，用 `pcb query pick` 和 `pcb query region` 拾取对象。它们支持 PCB、原理图、封装库和原理图库。独立进程不需要桌面或 GPU，附着时读取桌面里已打开的文档，包含尚未存盘的编辑。导出路径由 CLI 在本机处理。命令不会移动桌面视口，也不会修改桌面选区。要检查屏幕上的交互草稿，可用 `pcb view capture --attach agent.json`。

以下命令以项目根目录为工作目录。坐标、距离、间距和尺寸均使用整数纳米，1 mm 等于 1,000,000 nm。设计坐标 X 向右、Y 向上。以 JSON 数组传入图层、对象 ID 和矩形范围。

## 从导出图定位到对象

```sh
board=corpus/boards/StickHub.kicad_pcb
pcb render 2d --open "$board" --path stick-front.png \
  --layers '["F.Cu","F.SilkS","Edge.Cuts","Drills"]' \
  --highlight-net GND --width 800 --height 1600

pcb query pick --open "$board" --x 157250000 --y -102450000 \
  --tolerance-nm 0 --types '["via","track"]'

pcb query region --open "$board" --layers '["B.Cu"]' \
  --bounds-nm '[155000000,-104000000,158000000,-101000000]' \
  --mode contains --limit 25

pcb render 2d --open "$board" --path stick-detail.svg \
  --layers '["B.Cu","Drills"]' --mirrored --theme light \
  --bounds-nm '[155000000,-104000000,158000000,-101000000]'
```

通过 `pcb design` 也可以调用这些方法，例如以下命令与子命令形式使用相同的查询逻辑。

```sh
pcb design query.pick --open corpus/boards/StickHub.kicad_pcb \
  --params '{"x":157250000,"y":-102450000,"tolerance_nm":0,"types":["via","track"]}'
```

### 公共参数

| JSON 字段 | 含义 |
| --- | --- |
| `document_id`、`expected_revision` | 指定当前会话的文档及修订号。默认使用活动文档。修订不一致时拒绝请求。不同进程重新打开文档后需重新读取文档 ID |
| `types`、`object_ids` | 指定类型或 ID 列表，例如 `["pad","via"]`。不同筛选条件取交集，同一列表内任一项匹配即可 |
| `layers` | 指定可见层，例如 `["F.Cu","Edge.Cuts"]`。兼容 `Top Layer`、`Bottom Layer` 和 `Board Outline` 等别名。跨层对象按实际层集匹配。通孔在任一铜层可选，盲埋孔仅在实际贯穿的铜层可选 |
| `include_hidden` | 默认 `false`，排除隐藏对象及文档标为隐藏的层。明确列入 `layers` 的图层可单独显示 |
| `net` | 按名称精确筛选网络。原理图根据标签、电源符号、端口和显式网络名追踪导线与连接点。两线中途交叉需有接点、端子或引脚才连通。无标签的自动命名网络请使用 `sheet.netlist` 或 `query.probe` 查询 |

### 点选和框选

- `query.pick` 需要 `x` 与 `y`。`tolerance_nm` 默认为 100,000，填 0 仅匹配几何范围内的对象。结果按轮廓距离排序，距离相同时优先焊盘、过孔和接点，其次为导线。孔中心可选中对应焊盘或过孔。
- `query.region` 可选 `bounds_nm`，顺序为 `[xmin,ymin,xmax,ymax]`，要求宽高为正。省略时查询全部匹配对象。`mode` 默认为 `intersects`，含边界相交；`contains` 要求完整落入框内。框选结果保持文档顺序。
- 返回 `document_id`、`revision`、`total` 和本页 `objects`、`object_ids`。`offset` 从 0 开始，`limit` 默认为 50，范围为 1 到 500。每个对象带 `bounds_nm`，点选另带 `distance_nm`，完整属性用 `object.get` 获取。
- 查询以可编辑对象为单位。判断考虑线宽、圆头、旋转、焊盘形状、真实填充及图元路径。圆弧沿用渲染器的折线近似。导入板的板边、覆铜等纯显示图形会参与渲染，只有存在对象 ID 的记录才可被查询。原理图引脚随所属器件命中。

### PNG 和 SVG 导出

| JSON 字段 | 含义 |
| --- | --- |
| `path` | 必填，后缀 `.png` 或 `.svg`。目录需存在。已有文件默认保留，`overwrite: true` 才允许替换。输出成功后整体发布 |
| `width`、`height` | 输出像素尺寸，默认 1600 × 1000，单边 16 到 8192，最多 3200 万像素 |
| `bounds_nm`、`padding_px` | 与框选使用相同矩形。区域按原比例居中并裁切，留白默认 32 像素或短边的 1/12，取较小值。省略范围时自动取景，空文档按 60 × 40 mm 输出空白画布 |
| `theme`、`mirrored` | 主题使用 `dark` 或 `light`，PCB 默认深色，原理图默认浅色。水平镜像默认关闭，与图层筛选独立 |
| `highlight_net`、`highlight_ids` | 高亮一个网络或一组对象，其他图形降低对比度。限制只绘制某个网络时使用 `net` |
| `labels` | 控制额外位号、引脚名和焊盘编号。原理图默认开启，原生 PCB 默认关闭。文档内显式文字、网络标签和导入的丝印仍会绘制 |

返回 `path`、`format`、`size_px`、`bounds_nm`、文档与修订号，以及图层和对象筛选后的 `object_count` 和 `highlighted_count`。这两个统计在裁切前计算。SVG 与 PNG 使用同一套画笔路径和坐标投影。文字按内置笔画字体输出，字体未覆盖的字符会显示为占位框。

取 `transform.origin_px = [ox,oy]` 和 `transform.px_per_nm = [sx,sy]`。图像原点在左上角，Y 向下，通常 `sy < 0`。镜像时 `sx < 0`。若工具采用整数像素索引，取像素中心 `u = i + 0.5` 与 `v = j + 0.5`。

```text
u = ox + x_nm × sx        x_nm = round((u − ox) / sx)
v = oy + y_nm × sy        y_nm = round((v − oy) / sy)
```

## 原理图与 PCB 引脚联动

同时打开已关联的原理图和原生板后，`query.probe` 可从符号查找所有对应焊盘，也能从焊盘 ID 反查符号引脚。

```sh
pcb query probe --open Main.SchDoc --open Main.PcbDoc --reference J1 --pin SH
pcb query probe --open Main.SchDoc --open Main.PcbDoc --pad-id "$pad_id"
```

以下批次直接使用内置 USB-C 连接器。最后一行应返回四条屏蔽焊盘记录，具有相同的引脚名和不同的物理焊盘标识。

```sh
pcb design --batch <<'JSON'
{"method":"document.new","params":{"kind":"sch"}}
{"method":"parts.place","params":{"part_id":"USB4105-GF-A","reference":"J1"}}
{"method":"sheet.to_pcb"}
{"method":"query.probe","params":{"reference":"J1","pin":"SH"}}
JSON
```

- 仅接受 `source_sheet` 指向当前原理图设计 ID、路径或会话 ID 的板。存在多对候选时，传入 `sheet_id` 和 `board_id` 消除歧义。脱离关联的恢复副本必须先明确关联。
- `reference`、`instance_id`、`pin`、`pad_id`、`net` 均可选，按字符串精确匹配。保留 `"01"` 这样的引脚号。网络筛选接受原理图或板上的任一侧名称，便于找出尚未同步的改名。
- 按 `source_instance`、模型标识和 `pin_pad_map` 核对。一个引脚可对应多个 `land_id`。旧数据缺少 `land_id` 时使用唯一焊盘编号。重复封装或不明确的映射会返回错误。
- 返回两份文档 ID 和修订号、`matches`、`total`、`unresolved` 和网表诊断 `diagnostics`。每条记录带 `pin_xy_nm`、`pad_xy_nm`、`footprint_xy_nm`、`instance_id`、`footprint_id`、`pad_id` 等定位字段。`reference_matches` 与 `net_matches` 分别比较位号与网络名。`net` 来自 PCB，`sheet_net` 来自当前原理图网表。有意悬空的焊盘以 `intentional_nc: true` 标记，`net_matches` 为 `null`。

## 几何编辑和焊盘阵列

以下操作在独立设计会话中执行，支持 `document_id`、`expected_revision` 和 `preview`。预览时调用 `edit.preview`，可检查每个变动对象的 `before` 和 `after`。阵列预览产生的临时 ID 可能与提交时不同。默认执行编辑，实际变更一次提交，可用一次 `document.undo` 撤销。需要持久化时，在同一批次保存文档，或使用 `--save-as` 另存为新文件。

```sh
pcb design --batch <<'JSON'
{"method":"document.new","params":{"kind":"pcblib","name":"Header"}}
{"method":"object.pad_array","params":{"rows":4,"columns":2,"order":"serpentine","preview":true}}
{"method":"object.pad_array","params":{"rows":4,"columns":2,"order":"serpentine"}}
{"method":"render.2d","params":{"path":"header.svg","labels":true}}
JSON
```

| 方法 | 参数和动作 |
| --- | --- |
| `object.move` | `ids`、`dx`、`dy` 整体平移，线段终点、弧中点和多边形顶点同步移动 |
| `object.rotate` | `ids`、可选 `degrees`，默认逆时针 90°，仅支持 90° 的整数倍。每个对象绕自身锚点旋转，线段以起点为锚点 |
| `object.align` | `ids`、`axis`、可选 `anchor_id`。至少两个独立对象。取首个独立对象或指定对象的坐标，`x` 对齐 X 坐标，`y` 对齐 Y 坐标 |
| `object.distribute` | `ids`、`axis`。至少三个独立对象。按 X 或 Y 坐标排序，保留两端锚点，中间锚点等距排列并四舍五入到整数纳米 |
| `object.pad_array` | 原生 PCB 或封装库。必填正整数 `rows`、`columns`，总数不超过 1024。编号顺序 `order` 可选 `column`（默认）、`row` 或 `serpentine`（按列蛇形） |

阵列默认从原点 `x=0,y=0` 开始，列距 `pitch_x=5400000`，行距 `pitch_y=-1270000`，宽高 `w=1850000,h=640000`。默认放在顶层，`layer` 支持上下铜层，`rotation` 为整数角度。`first` 指定起始非负编号，默认从当前最大数字编号加一开始。重复编号或重复方向上的零间距会被拒绝。

`ids` 必须是非空且不重复的 ID 数组。选中父封装时，子焊盘只随封装变换一次。锁定对象、失效 ID 和无效坐标会阻止整组编辑。导入板仅支持移动或旋转可编辑封装和走线，包括对它们对齐、等距分布。几何编辑不会自动推挤邻线或修复端点连接。需要约束拖动时使用 `board.drag_tracks`，完成布局后用 `board.connectivity` 和 `board.drc` 复核。
