# 立创 EDA 器件导入

将本地 EasyEDA 标准版 JSON 或专业版 V2 符号与封装转成 PCBCraft 候选器件。可以在同一次预览中核对符号、封装、映射和来源，再按预览指纹生成 `.PcbPart` 或 `.IntLib`。构建不会修改正在使用的器件库。正式工程只能从已发布并同步的自有库放置器件。

专业版还可直接选用 [V2 器件库归档 `.elibz`](easyeda-archive.md)，按器件选择包内的符号与封装。

## 标准版输入

- **分开的库文件**。用 `symbol_path` 指向符号 JSON，`footprint_path` 指向封装 JSON。两份文件均需包含单个器件的 `head` 和 `shape`，支持裸对象及 `dataStr` 包装。若存在 `docType`，符号为 2，封装为 4。
- **一个文件含符号与封装**。传 `symbol_path` 即可。符号取自 `dataStr`，封装取自 `packageDetail.dataStr`。两者均支持 JSON 对象或编码成字符串的对象。可以有一层 `result` 包装。
- 每个文件须为 UTF-8 编码，最多 32 MiB。仅读取显式指定的文件。每个资源的 `source_sha256` 来自实际解析的整份文件字节，包括 BOM 和换行。合并文件的两个输入指纹相同。来源仅保存文件名，不保存机器绝对路径。文件中的链接和三维模型引用不会触发下载。

### 二端贴片无源器件

部分标准版符号会把电阻、电容或电感的两个端子都标为输入或未指定。导入器先按原始码解析，再同时核对以下信息。

- 有效位号前缀对应 R、C 或 L，源文件只有一个匹配的品类标签，原始 `Value` 含相应的 Ω、F 或 H 单位和有效数值。
- 符号只有 1、2 两脚，名称与编号一致，无时钟或反相标记。两脚同为输入或同为未指定。
- 封装只有编号 1、2 的两个贴片焊盘。

条件满足时两脚记为 `passive`，并在 `notes` 中说明依据。其余情况保留原始类型。若来源的位号前缀有误，应先核对原始分类及标称值，再传入正确的 `prefix`。例如功率电感 C2683174 的源前缀为 USB，重建时使用 `--prefix L`。手动指定前缀本身不会触发无源判断。

## 预览和构建

准备好 `sensor-symbol.json` 和 `sensor-land.json` 后，先预览。只有一个合并文件时删去 `footprint_path` 并修改 `symbol_path`。文件后缀为 `.json` 时可省略 `format`。

```sh
pcb design parts.import --params '{"preview":true,"format":"easyeda","part_id":"SENSOR","symbol_path":"sensor-symbol.json","footprint_path":"sensor-land.json"}'
```

核对 `pins`、`pads`、`pin_pad_map`、`origin` 和 `notes`。封装含独立钢网时，还要逐项核对 `paste_apertures` 的面别与轮廓。若有 `mapping_error`，先核对物理焊盘号。需要重新配对时可加入 `"mapping":{"1":"A1","2":["B1","B2"]}`，未列出的引脚默认按同号匹配。每个有电气编号的焊盘都须映射，且只能对应一个逻辑引脚。修改配对或其他输入后重新预览。

标准版 JSON 可在预览和构建时同传 `name`、`prefix`、`value`，分别指定显示名、默认位号前缀和器件值。前缀只填写英文字母，例如 `L` 或 `J`。省略时沿用原有导入行为。可在 `origin` 中填入 `library_id`、`revision`、`category`、`manufacturer` 和 `mpn`，以便不同工程按[共用分类](parts-library.md)查找同一物料。

复用预览中的 `model_key`，连同相同的文件、器件 ID、名称和映射写入 `candidate.json`。示例中的占位符需换成实际指纹。

```json
{
  "library_id": "sensors",
  "path": "sensor.PcbPart",
  "items": [
    {
      "part_id": "SENSOR",
      "format": "easyeda",
      "symbol_path": "sensor-symbol.json",
      "footprint_path": "sensor-land.json",
      "expected_model_key": "<预览返回的 model_key>"
    }
  ]
}
```

```sh
pcb design parts.build --params @candidate.json
```

单件输出只接收一个条目。多器件构建使用新的 `.IntLib` 目标路径和不同的 `part_id`。若源文件、映射或模型改变，指纹不符会中止写入。成功后 `installed` 为 `false`。将候选器件按团队流程复核并发布到自有库后，使用 `parts.sync` 更新本地库。

## 标准版转换和复核要点

| 内容 | 转换方式及限制 |
|---|---|
| 坐标 | 符号和封装分别减各自 `head.x`、`head.y` 原点，翻转 Y 轴，1 单位等于 0.254 mm。画布显示单位不影响换算。焊盘角度沿用物理逆时针正方向，要求整数度。 |
| 符号 | 取引脚的连接点、直线路径、名称及编号段中的真实引脚号。SPICE 序号可以不同。电气类型 0 或空、1、2、3、4 默认依次映射为未指定、输入、输出、双向、电源输入。原格式 Power 不区分输入和输出，稳压器等需额外复核。 |
| 图形 | 采用最大矩形或引脚内端点范围表示符号本体。反相及时钟信息保留在资源字段中，显示时需复核。省略原始图形、丝印、装配和文档标注及三维引用。封装外框按旋转后的焊盘包络估算，不用于确认真实装配净空。 |
| 焊盘 | 处理矩形、跑道形、等径圆和单轮廓多边形贴片。1、2 层映射为正反面贴片，11 层对应显式标注金属化状态的通孔。重复物理焊盘号保留原编号，每个焊盘另有唯一标识。独立 `HOLE` 及无编号非金属化孔不参与电气映射。 |
| 槽孔 | `holeR` 按半径读取。槽长为含两端圆弧的总长度。将端点逆旋转到焊盘局部坐标，复核中心、长轴和端点距离。允许 0.003 个源单位的坐标舍入差，约 0.76 µm。 |
| 制造开窗 | 保留焊盘级钢网和阻焊扩展，按有符号整数纳米写入 `solder_paste_margin` 和 `solder_mask_margin`。复核正反面、单位和实际制造输出。 |
| 多边形铜盘 | 标准版 `PAD~POLYGON` 按绝对顶点还原切角、凹口和外伸段。以焊盘中心为锚点，翻转图纸 Y 轴并逆旋转后量化到整数纳米。合并连续重复点和重复闭合点。宽高依据顶点重算。每个焊盘仍有独立的编号和电气映射。 |
| 独立钢网 | 第 5、6 层无网络的实心 `SOLIDREGION` 分别对应 `F.Paste` 和 `B.Paste`。支持绝对坐标 `M/L/A/Z` 单条闭合轮廓，包括凹形、圆弧、椭圆弧、多窗和单焊盘分窗。每个区域单独保留，不改变铜、阻焊或引脚映射。 |

当贴片焊盘的钢网扩展字段为 `-393.7008` 或 `-393.7` 时，导入器将其识别为关闭自动开窗的标记，保存为 `paste: false`。每个这样的焊盘都必须与同面独立开窗有正面积交叠，仅相切或接触轮廓会报错。普通焊盘仍按自己的扩展值生成开窗。转板后可在制造预检中核对钢网层。

弧线按 [SVG 端点参数](https://www.w3.org/TR/SVG2/implnote.html#ArcConversionEndpointToCenter)解析。转换时保留端点，在源坐标系内按最大弦高 0.1 µm 离散，再把顶点取整为整数纳米。仅接受正半径、不同端点和 0 或 1 的弧线标记。弧线离散后的顶点计入[原生钢网限制](native-library.md)，超限时拒绝导入。钢网关闭标记只作用于标准版贴片焊盘的锡膏扩展字段，其他负扩展量仍按实际尺寸校验。

不支持专业版工程、多单元符号、整页原理图、整板文件、嵌套库图元和非直线引脚。不支持的关键几何会终止导入，包括多轮廓、带孔、自交或锚点在铜外的多边形焊盘、非圆椭圆焊盘、偏心孔、斜跨焊盘局部轴的槽孔、额外走铜、独立阻焊、含贝塞尔曲线或挖孔的钢网、未闭合或自交的钢网轮廓、板框切口以及其他导致开窗尺寸非正的扩展值。出现这些错误时应依照原图纸补建原生器件，保留原始文件用于复核。

标准版 `SOLIDREGION` 的 `cutout` 只有在第 100 层明确声明为 `LeadShapeLayer` 时才可作为引脚示意图的一部分省略。钢网、阻焊、铜和板框上的独立图形不适用。仅省略第 19 层的 `outline3D` 三维外框节点，其他 SVG 节点会阻止导入。

## 专业版独立文件

使用 V2 的 `.esym` 和 `.efoo` 配对，按行读取 `DOCTYPE` 版本 1.x 的 JSON 数组。每份输入限 UTF-8、32 MiB 和 10 万条记录。导入参数用 `"format":"easyeda"` 或根据后缀自动识别，输出来源为 `origin.format = "easyeda-pro"`。预览和后续构建均需使用同一对文件，每份文件分别保存原始字节的 SHA-256。

```sh
pcb design parts.import --params '{"preview":true,"format":"easyeda","part_id":"CAP_0603","symbol_path":"cap.esym","footprint_path":"C0603.efoo"}'
```

先确认这两份独立文件对应同一个器件。同号映射成功仅说明编号匹配，无法证明极性、引脚定义、额定值或封装选择正确。检查方式和构建流程与标准版相同。

| 内容 | 专业版处理 |
|---|---|
| 坐标 | 采用右手平面坐标，X 向右、Y 向上，逆时针为正角。符号减去 `HEAD.originX/Y`，每单位 0.254 mm。封装减去 `CANVAS` 原点，每单位 0.0254 mm，显示单位不改变数据。 |
| 符号 | 一个普通器件 `PART`，以 `BBOX` 或引脚内端点表示本体。按父对象 ID 关联 `NAME`、`NUMBER` 和 `Pin Type`，兼容 `Pin Name`、`Pin Number`。保留正交引脚端点、时钟和反相标志。未标注、输入、输出、双向、无源、电源及不连接可区分。未知或冲突的电气类型、重号引脚、悬空引脚属性、多单元符号会被拒绝。 |
| 层与焊盘 | 根据文件内 `LAYER` 声明的 `TOP`、`BOTTOM`、`MULTI` 选择面或通孔。支持普通矩形、指定圆角比例的矩形、正圆及跑道形。使用实际贴装面的焊盘级阻焊与钢网扩展，通孔两面阻焊必须一致。未声明的层、预绑定网络、层间异形焊盘栈、非普通焊盘和自定义热连接规则会被拒绝。 |
| 孔 | 读取 `ROUND` 或 `SLOT` 的直径或总长宽。槽孔方向相对焊盘局部轴计算，允许正交旋转。保留金属化状态和无编号非金属化孔。拒绝矩形孔、偏心孔、斜槽和无铜环的金属化孔。 |
| 复核 | 符号图形会简化，省略丝印、装配、器件示意和三维引用。独立铜皮、开槽、禁布区及钢网或阻焊图形会阻止构建，尤其需要注意用独立 `FILL` 替换焊盘钢网的封装。暂不接收整板、整页、合并多文档或 V3 文件。 |

## 格式与样例依据

坐标和单位见 [EasyEDA 标准版坐标说明](https://docs.easyeda.com/en/API/2-Coordinate-System-and-Unit/)。引脚分段和电气类型见[原理图格式](https://docs.easyeda.com/en/DocumentFormat/2-EasyEDA-Schematic-File-Format/)。层号、孔半径、孔槽和焊盘属性见 [PCB 格式](https://docs.easyeda.com/en/DocumentFormat/3-EasyEDA-PCB-File-Format/)及[标准版文档字段表](https://docs.easyeda.com/en/DocumentFormat/EasyEDA-Format-Standard/)。

公开测试样例中，[C12084](https://github.com/tscircuit/easyeda-converter/blob/main/tests/assets/C12084.raweasy.json) 展示合并源和跑道形焊盘，[C124375](https://github.com/tscircuit/easyeda-converter/blob/main/tests/assets/C124375.raweasy.json) 展示排针通孔，[C2040](https://github.com/tscircuit/easyeda-converter/blob/main/tests/assets/C2040.raweasy.json) 包含旋转焊盘及空电气类型，[C165948](https://github.com/tscircuit/easyeda-converter/blob/main/tests/assets/C165948.raweasy.json) 包含槽孔、定位孔和独立钢网图形。独立钢网的转换范围见上表。以上样例用于核对格式，均未加入自有库。

专业版字段参考立创官方 [V2 格式约定](https://github.com/easyeda/easyeda-pro-file-format-v2/blob/main/docs/en/general/conventions.md)、[符号](https://github.com/easyeda/easyeda-pro-file-format-v2/blob/main/docs/en/schematic/symbol.md)、[引脚](https://github.com/easyeda/easyeda-pro-file-format-v2/blob/main/docs/en/schematic/primitives/pin.md)、[图层](https://github.com/easyeda/easyeda-pro-file-format-v2/blob/main/docs/en/pcb/layer.md)、[画布](https://github.com/easyeda/easyeda-pro-file-format-v2/blob/main/docs/en/pcb/canvas.md)和[焊盘](https://github.com/easyeda/easyeda-pro-file-format-v2/blob/main/docs/en/pcb/primitives/pad.md)。两种数据单位及圆角百分比另与 [KiCad 导入格式说明](https://dev-docs.kicad.org/en/import-formats/easyeda/)交叉核对。

复现时可以将官方[电容符号](https://github.com/easyeda/easyeda-pro-file-format-v2/blob/63f38c2758cbe2456e8b5c7e76469369430d94af/examples/easyeda-pro-v2.2-format-example/SYMBOL/3f2c29b996aa438aa7b974afacb3062c.esym)和 [C0603 封装](https://github.com/easyeda/easyeda-pro-file-format-v2/blob/63f38c2758cbe2456e8b5c7e76469369430d94af/examples/easyeda-pro-v2.2-format-example/FOOTPRINT/1a0a2da531884ff4ba52e3c819043637.efoo)保存为上例文件名。其 2 号焊盘位于 X = 27.56 mil，即 0.700024 mm。相同示例工程中的 [R0603](https://github.com/easyeda/easyeda-pro-file-format-v2/blob/63f38c2758cbe2456e8b5c7e76469369430d94af/examples/easyeda-pro-v2.2-format-example/FOOTPRINT/7e30682893f74f5f9297a8d0e547deba.efoo) 有单独的顶层钢网图形，预期在导入时收到 `TOP_PASTE_MASK` 错误。
