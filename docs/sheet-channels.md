# 原理图层次、通道复用与装配变体

在原生原理图中打开 **设计 → 层次与变体**。桌面和独立 CLI 使用同一会话操作。每次修改都需要先预览，再确认当前修订及预览指纹。应用后可撤销或重做，保存仍由文档命令负责。

## 从一张前置放大器子图生成四个通道

1. 在子图中从已启用的器件库放置器件，使用端口 `OUT`、`VDD` 和电源符号 `GND`。本地网络用普通网络标签。保存为 `Preamp.SchDoc`，保持打开。
2. 切换到父图 `Main.SchDoc`，打开「层次通道」，选择子图并填写组名 `MIC`、通道数 4。输入起始偏移和步距，面板以毫米为单位。第 i 个实例将整个子图平移 `起始偏移 + (i − 1) × 步距`，首通道的起始偏移以子图坐标原点为基准。
3. 将 `OUT` 映射到 `ADC_{n}`、`VDD` 映射到 `3V3`。预览中检查四组位号及网络。`ADC_1` 至 `ADC_4` 分开，`3V3` 和 `GND` 则跨通道连接。在父图使用对应名称的网络标签或端口接入。
4. 应用到父图后，在「提取网络表」与「电气规则检查」中复核连接，再通过「更新至 PCB」预览 ECO。原理图应用与 PCB 应用分别记入各自历史。

普通端口默认按 `端口名_{n}` 展开，固定的映射名在各通道间共用。同名电源跨通道共用。内部标签加实例前缀，如 `MIC1.BIAS`。子图端口在父图中转换为网络标签，继续嵌套时必须显式添加上层端口才会再次引出。组内每个对象都有稳定 ID 与 `channel_path`，如 `BANK1/MIC2`。位号冲突时保留已有编号，按子图前缀为新器件分配可用编号。

### 更新与移除

父图的 `sheet_groups` 保存源图设计 ID、修订、组名、偏移、映射、子图来源链、图元 ID 集合与校验值。展开结果采用普通原理图图元，关闭子图后仍可查看、进行 ERC、转板及保存。修改子图后，打开原子图，从最内层开始逐级更新。在父图面板点选已有实例组，检查映射和位置，重新预览并应用。相同子图、实例序号及源对象 ID 的器件保留父图 ID 与位号。通道数设为 0 可移除整组，移除时不要求源图打开。

未自动跟随磁盘文件变动。请在源图编辑通道电路。父图中直接改动或删除已展开的内容后，更新会被拒绝以保护本地更改，可先撤销这些改动。已应用的装配选择可保持。对于缺少设计 ID 的历史图纸，绑定只能使用本次会话的 ID。建议先将内容转入新建的原生图纸。

每组 1 至 64 个实例，展开后的整图最多 12,000 个图元。通道占用的矩形区域包含引脚和导线，边界相触也会阻止展开。仅通过映射的端口和同名电源连接不同区域。循环引用、同名组更换源图、网络冲突、电气错误及已变化的预览都不会改写文档。

## 装配变体

- 在「装配变体」填写新名称，例如 `Lite`。勾选表示该器件不装配。保存到新名称仅保存选择，预览后应用才切换装配。保存已有的当前活动变体会同时更新其装配状态。
- 变体按器件实例 ID 保存，改位号后继续跟随同一实例。最多保存 64 个命名变体。切换到基础装配或删除当前活动变体可恢复首次登记前的装配状态。删除其他变体不切换活动状态。
- 原理图 BOM 排除不装配器件，并在 `dnp` 列出省略的位号。网表和铜焊盘继续保留。转板或应用 ECO 后，封装上的 `dnp` 用于贴装、钢网和 STEP 等输出。应用变体会明确覆盖所关联封装的装配选择。未管理装配状态的原理图不自动覆盖 PCB 单独设置的标记。
- 这里管理相同电路和封装的装配选项。料号替换、封装改型和电路拓扑变更仍应通过正常的原理图编辑与 ECO 处理。

## 无头操作

以下命令在包含 `Preamp.SchDoc`、`Main.SchDoc` 的工作目录运行，假设源图具备上述端口，两图间距符合当前电路尺寸。示例仅在内存中修改父图，未写入磁盘。

```sh
pcb design --batch --fail-fast <<'NDJSON'
{"method":"document.open","params":{"path":"Preamp.SchDoc"},"as":"source"}
{"method":"document.open","params":{"path":"Main.SchDoc"},"as":"parent"}
{"method":"sheet.channels","params":{"group":"MIC","count":4,"x":10000000,"y":20000000,"dx":32000000,"dy":0,"ports":{"OUT":"ADC_{n}","VDD":"3V3"}},"bind":{"document_id":"parent#/active","source_id":"source#/active"},"as":"check"}
{"method":"sheet.channels","params":{"group":"MIC","count":4,"x":10000000,"y":20000000,"dx":32000000,"dy":0,"ports":{"OUT":"ADC_{n}","VDD":"3V3"},"preview":false},"bind":{"document_id":"parent#/active","source_id":"source#/active","expected_revision":"check#/revision","expected_fingerprint":"check#/fingerprint"}}
{"method":"sheet.netlist"}
{"method":"sheet.bom"}
NDJSON
```

`sheet.variants` 默认返回当前活动名称、基础装配不装位号及各变体的不装位号。将下列请求追加到同一批处理会话，可在存在 `R2` 的父图预览、应用并复核变体。

```jsonl
{"method":"sheet.variants","params":{"action":"apply","name":"Lite","dnp":["R2"]},"as":"choice"}
{"method":"sheet.variants","params":{"action":"apply","name":"Lite","dnp":["R2"],"preview":false},"bind":{"expected_revision":"choice#/revision","expected_fingerprint":"choice#/fingerprint"}}
{"method":"sheet.variants"}
{"method":"sheet.bom"}
```

只存储使用 `action=save`，切换已有变体时用 `action=apply` 并省略 `dnp`，恢复基础装配时名称传空字符串。删除使用 `action=delete` 和已有名称。所有改写操作均使用相同的两步预览协议。

## 验证

`cargo test -p pcb-session --test sheet_channels` 覆盖子图更新、嵌套、循环引用、错误映射、重叠、撤销、重开文档、BOM 与 ECO。在前端依赖和 Playwright Chromium 就绪后，`node --test frontend/scripts/sheet-channels.test.mjs` 使用隔离器件库与真实 CLI 复验设计菜单、双语明暗主题、窄窗布局及变体保存和删除。
