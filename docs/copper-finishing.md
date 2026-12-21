# 铜区优先级、热焊盘与泪滴

原生 PCB 文档在编辑后按源走线、焊盘、过孔、禁布区和板框重算铜。预览、连通性、DRC、Gerber、地回路和热场使用这些铜区的实际填充。布线或改规则后重新检查 DRC 和使用到的仿真工况。尺寸均为整数纳米，面积用 mm²。

## 快速验证

在仓库根目录构建 `pcb`，将其加入 `PATH` 后运行。这个例子只在内存中生成测试图形，演示两个信号泪滴、一个通孔热焊盘及其独立复核。

```sh
pcb design --batch --fail-fast <<'JSON'
{"method":"document.new","params":{"kind":"pcb"}}
{"method":"board.outline","params":{"w":20000000,"h":10000000}}
{"method":"object.add_many","params":{"objects":[{"type":"pad","id":"a","net":"S","layer":"F.Cu","x":-4000000,"y":0,"w":1000000,"h":1000000,"shape":"circle"},{"type":"pad","id":"b","net":"S","layer":"F.Cu","x":4000000,"y":0,"w":1000000,"h":1000000,"shape":"circle"},{"type":"track","id":"t","net":"S","layer":"F.Cu","x":-4000000,"y":0,"x2":4000000,"y2":0,"width":200000},{"type":"pad","id":"p","net":"GND","layer":"F.Cu","x":0,"y":2500000,"w":1000000,"h":1000000,"drill":400000,"shape":"circle"}]}}
{"method":"board.teardrops","params":{"preview":true,"targets":"pads","nets":["S"],"length":500000,"width_ratio":0.8},"as":"trial","expect":{"/count":2,"/skipped":[],"/committed":false}}
{"method":"board.teardrops","params":{"targets":"pads","nets":["S"],"length":500000,"width_ratio":0.8},"bind":{"expected_revision":"trial#/revision"},"expect":{"/committed":true}}
{"method":"board.pour","params":{"net":"GND","layer":"F.Cu","priority":1,"remove_islands":true,"thermal":{"pads":"through","vias":"solid","width":200000,"gap":250000,"angle":45,"spokes":4}},"as":"zone","expect":{"/thermal_targets":1,"/thermal_spokes":4,"/thermal_deficits":[]}}
{"method":"board.pour","params":{"preview":true,"priority":2},"bind":{"zone_id":"zone#/id","expected_revision":"zone#/revision"},"expect":{"/committed":false,"/priority":2}}
{"method":"board.drc","expect":{"/valid":true,"/unconnected_count":0}}
JSON
```

预览和提交均接受 `expected_revision`。提交时应复用预览参数、去掉 `include_geometry` 并设 `preview:false`。提交后的改动可撤销。预览中的新铜区 ID 只供本次显示，后续更新应使用提交返回的 ID。

## 铜区与选择范围

- `board.pour` 指定 `net`、`layer` 新建铜区，可用 `points` 指定闭合多边形。省略轮廓时采用单一封闭板框。
- 省略 `net` 并提供 `zone_id`，可修改该区的 `priority`、`clearance`、`min_thickness`、`remove_islands`、`thermal`。其他区域也随之重算。锁定区域允许重算，修改参数前请先解锁。
- 省略两者时重铺全部。可批量设置 `remove_islands`、`priority`、`thermal`，如需调单个区域的宽度或间距请指定 `zone_id`。无参数重填沿用已存策略。
- `priority` 范围为 0 到 65535，默认 0。大数优先。低优先级铜区避让高优先级铜区的原始边界，保留其隔离窗口和移除的孤岛。异网退让取两区指定间距及该层生效间距规则的最大值，并保留圆角离散化裕量。同层同优先级异网区域间距不足会拒绝。同网同优先级重叠区域应使用相同热焊盘策略。完全遮挡低优先级区域、断开原有连接都会拒绝修改。
- `preview:true` 配合 `include_geometry:true` 可查看 `object.filled_polygons`。重填全部时查看 `objects` 和逐区摘要 `zones`。实际填充三角形在铜层上可直接显示，边界多边形只表示设计范围。

## 热焊盘

未设置 `thermal` 时沿用实连。传入对象时采用下表默认值，传入新对象会整体替换上次的热连接设置。

| 字段 | 默认 | 含义 |
|---|---|---|
| `pads` | `thermal` | `solid` 全部实连，`through` 仅金属化通孔热连接，`thermal` 同网焊盘热连接 |
| `vias` | `solid` | 实连或 `thermal` 热连接 |
| `solid_ids` | `[]` | 强制实连的焊盘和过孔对象 ID，可指定散热焊盘和主电流通道 |
| `gap` | 250000 | 热隔离窗口的名义间隙 |
| `width` | 250000 | 辐条宽度，至少达到该铜区最小厚度和网络在该层的最小线宽 |
| `spokes` | 4 | 等角分布的 2 或 4 根辐条 |
| `angle` | 0 | 以板上 +X 方向为起点逆时针旋转，允许 0 到 315 度的 45 度倍数 |

按中心落入有效区域、网络、层和焊盘安装方式选择热连接对象。切除隔离窗口时保留辐条，禁止覆盖异网或禁布区。对已裁切和去孤岛后的每个辐条，检查居中的半宽带是否连续穿过窗口并延伸至外侧。结果含目标数 `thermal_targets`、可用辐条总数 `thermal_spokes`、逐对象缺口 `thermal_deficits`。DRC 的 `THERMAL_SPOKES` 在部分缺失时告警，在全部缺失时报错。

热连接改变的是该区的覆铜。已有同网走线仍保留，可能旁路隔离窗口。辐条计数用于检查局部几何，仍需核查电气连通、载流与装配要求。

## 泪滴补强

`board.teardrops` 将策略保存为 `data.teardrops`，后续调用可以只提交变化字段。首次使用默认开启。设置 `enabled:false` 删除策略及其派生铜。首次启用前需创建封闭板框。

| 字段 | 默认 | 含义 |
|---|---|---|
| `targets` | `both` | `pads`、`vias` 或两者 |
| `nets` | 全部 | 非空网络名数组。传 `null` 恢复全部 |
| `length` | 500000 | 从焊盘边缘向外延伸的目标长度，上限为当前线段末端 |
| `width_ratio` | 0.8 | 相对走线法向焊盘宽度的比例，大于 0、不超过 1 |

识别直线端点与同网、同层焊盘或过孔中心重合的接头。沿焊盘真实外形计算肩部，用三次曲线采样成多边形。生成的 `type: "zone"` 图元含 `generated: "teardrop"`、`track_id` 和 `land_id`。图元随走线自动更新，改变线宽会重算几何，删除源线会移除相应泪滴。只允许通过策略修改派生铜。原生自动布线和设计任务不会将它当成参考平面、已铺铜证据或固定的手绘铜区。

- 每次重算同时检查走线和铜区适用的净距、差分对最小间距、禁布区及板边。已选热连接的接头优先保留热隔离。不同网络的覆铜会避让泪滴。
- 返回数量 `count`、多边形面积总和 `area_mm2` 和跳过清单 `skipped`。总和包括与原焊盘、走线重合的部分。预览可用 `include_geometry:true` 读取 `objects`。
- 检查 `skipped[].reason`。常见原因包括 `thermal_relief`、`short_exit`、`track_not_narrower`、`board_edge`、`COPPER_CLEARANCE`。偏心接入、仅跨过焊盘的走线和线宽变化处不列为候选。自定义焊盘或圆弧端点不生成。
- 走线中心线求解不模拟泪滴局部增宽对阻抗或电阻的影响。原生地回路与热场栅格按实际填充取样。兼容导出保留优先级和热焊盘基本参数，泪滴转为独立铜区轮廓。KiCad 重铺不会完整保留局部策略，详见导出告警。实际制造以通过检查的原生 Gerber 为准。

进一步核对可运行 `cargo test --release -p pcb-session --test copper_finishing`，包括保护原连接、反向创建铜区、矩阵避让、跨层泪滴、撤销、严格 Gerber 和兼容输出。
