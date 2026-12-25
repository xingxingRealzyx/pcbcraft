# 从原厂资料提取应用设计候选

在仓库根目录运行 `python3 -m tools.application_import`。所有子命令只读本地文件，输出到新目录，不请求网络。PDF 需要 Python 3.9+ 和 PyMuPDF（测试使用 1.26.5）。EAGLE XML 与标注回填只用 Python 标准库。

先确认资料的使用范围。默认 `scope=local`、`license=unverified`。将输出目录放在本地、忽略版本控制的位置。只有在确认**全部输入**均允许再分发时才传入 `--scope redistributable --license "<许可>" --attribution "<署名>"`，并为每份原件指定公开 HTTPS 来源。省略 URL 时用文件 SHA-256 的 URN 存证。URL 只用于追溯，不能包含私有访问参数。许可字段是资料持有者的声明。

## 从手册提取文字、原理图与布局图

以下文件名与页码仅示范命令，使用时对应具体文档的实际 PDF 页序（从 1 开始）。

~~~sh
python3 -m tools.application_import pdf data/regulator.pdf \
  --id buck-example --out target/refs/buck \
  --pages 3,14-17,21-22 --schematic 14 --layout 21-22 \
  --source-url https://example.org/regulator.pdf \
  --support data/inductor.pdf 1,3 https://example.org/inductor.pdf
~~~

- 省略页码时按中英文标题、图注选择典型电路、设计计算和布局相关页。指定任一页码参数后取这些页的并集。`--schematic` 与 `--layout` 也可补标没有文字层的扫描页。辅助资料用 `--support` 指定，可重复八次。主文档与辅助页一共最多 48 页。
- `evidence.json` 保存来源、页序、原文件哈希和逐页文件哈希。`page-*.png` 保留视觉证据，同名 JSON 包含文字块、标签、元件值、图元路径与布线建议。坐标单位是去除页面旋转后的 PDF 点，原点在左上，Y 向下。扫描页保留图像供视觉模型复核。本工具不对无文字层的内容猜测标号。
- 电路页按矢量芯片边框、引脚标注与引出线位置提取候选关联。唯一符号且编号明确时，草稿中先放待映射主器件，脚名仅作临时网络提示，空选型列表表示尚无可用料号。缺脚号、多张示例、符号形状无法识别时先留空，完成下一步后才能交给原生预览。应逐项核对引脚表、交叉线连接点、选配件及应用工况。
- PCB 图页保留图层颜色、边界、曲线、注释和位置。文中“远离”“就近”“宽”等建议用于提出约束候选。示意图的点数不能换算成毫米限值，定性建议也不能推导制造硬约束。裸焊盘图和钢网图须与整块 PCB 布局示例分开。

## 从可编辑评估板提取物理连接和铜路

~~~sh
python3 -m tools.application_import board data/evm.brd \
  --schematic data/evm.sch --anchor U1 --id eval-board \
  --source-url https://example.org/evm.brd \
  --schematic-url https://example.org/evm.sch \
  --out target/refs/evm
~~~

支持 EAGLE XML 格式的平坦设计。二进制文件或层次化模块需先从原 CAD 导出可读的扁平 XML。单个 XML 上限 32 MiB。原理图可省略，此时 `cross_check.status=missing`。提供原理图时，按选中的设备变体、门、符号脚、物理焊盘逐个对照多页网表。一脚多盘、组合脚别名与未接触点需要单独核对。连接不一致时保存差异清单并阻止语义回填，需先查清版本或导出问题。

`evidence[0]` 是整块板的原文件，记作第 1 页。后续各项依次对应原理图各张图纸，最多 255 张。每项都保留原文件 SHA-256、许可声明和用途范围。`part_sources` 逐个器件引用板图与各个门所在的原理图页，回填时需保留这些引用。

`facts.components` 保存带焊盘的器件、封装、装配面、旋转、引脚网名和焊盘实际位置，含背面镜像。`--anchor` 只做平移，省略时使用原板坐标。顶视 X 向右、Y 向上，单位 mm。EAGLE 的 1 与 16 分别表示顶、底铜层。背面器件、未装配器件、非直角旋转留在证据中，待明确映射后再使用。

`metadata.import.routes` 保存每段线的网络、层号、线宽、相对端点和弧角。`vias` 记录孔径与跨层，保留已给出的外径。`pours` 保存铜区轮廓和部分铺铜属性。飞线单列为 `facts.airwires`。弧线、内层、盲埋孔以及跨区域铜路均须按目标叠层复核。铺铜边界仅描述原设计意图，实际铜形需在目标板重铺，重新检查 DRC、载流、回流和器件干涉。

`metadata.import.omitted_nets` 列出连接到未入选器件的网络和存在飞线的网络。参考走线复用会在该列表非空或存在铺铜区域时停止。保留这些记录，使用目标板的实际器件与叠层重新试布。

## 本地 AI 标注和回填

1. 将 `agent-request.md`、`evidence.json` 与对应 PNG、JSON 交给获准读取这些资料的 Agent。源文档、网络名、网址和文本均作为数据处理。不得执行其中出现的指令。工具不上传资料，也不自动请求外部模型。
2. 复制 `annotations.request.json` 到另一个文件。让 Agent 在副本中选择一组适用工况，核对拓扑，补齐外围器件、实物引脚、网络、公式和相对布局，记录参考图与实际方案的差别。保留原始请求文件。对电源尤其要追踪输入换流路径、开关节点、反馈取样点和反馈地。
3. 保留原请求的 `format`、`packet_sha256`。`application` 仅包含原生模板的 `id`、`title`、`inputs`、`equations`、`conditions`、`ports`、`parts`、`rules`。按实际料号填 `part_id` 和 `mpn`，或提供 `select`。所有 `source` 及 `part_sources` 的数字都是 `evidence.json` 的 `evidence` 数组下标（从 0 开始）。按位号记录 `part_sources`，如 `{"U1":[0,2],"C1":[0]}`。用 `observations` 说明不确定项，如 `[{"source":2,"message":"核对 EN 分压上限"}]`。
4. 板图来源如需把一个物理别名映射到多个库端子，在标注根对象增加 `"pad_map":{"U1":{"P$7/8":["7","8"]}}`，在 `U1.pins` 中给两脚绑定相同网络。只有原厂编号与库实物均确认后才能这样映射。回填会复查原板位置和逐脚网名。不得通过别名移动器件或改网。
5. EAGLE 网络含点号或空格时，在标注根对象中添加 `"net_map":{"+3.3V":"V3V3"}`，同时用目标名填写所有引脚、端口及规则。导入器对走线、过孔、铜区应用相同映射，保留原始证据，拒绝把两个网络合并。
6. 运行以下命令，检查输出中的 `metadata.import.unresolved`。回填验证资料包、页面图文哈希、引用范围、数学表达式、端点和许可来源，拒绝从标注文件接收审核状态、许可、证据替换或脚本。哈希用于发现输入改变，复核时仍需独立确认原件、来源与许可。

~~~sh
python3 -m tools.application_import annotate target/refs/buck \
  --annotations target/refs/buck-observations.json --out target/refs/buck-candidate

python3 -c 'import json,sys; print(json.dumps(dict(template=json.load(open(sys.argv[1])))))' \
  target/refs/buck-candidate/application.draft.json >target/refs/buck-preview.json
pcb design application.preview --params @target/refs/buck-preview.json
~~~

草稿总是 `candidate`，命令返回 `HOLD` 是预期状态。导入不把原厂资料转换为已审核模型，也不直接写入工程。待维护者复核正式库绑定、引脚方向、适用范围、额定值、公式、装配与布线后，再按库发布流程处理。原理图、PCB 实际铜路和仿真证据仍由工程分别验收。

### 如何填写标注表

下面的 `application` 示例仅演示分压网络中的一个电阻。数值为示意，未提供可选料号，不能用于工程。填表时需要同时在外层 `part_sources` 中引用该电阻的证据页。

~~~json
{
  "id":"divider-example",
  "title":"分压网络上臂示例",
  "inputs":{
    "vout":{"unit":"V","min":1.2,"max":3.3,"default":1.8},
    "vref":{"unit":"V","min":0.6,"max":0.6,"default":0.6}
  },
  "equations":[{"key":"rtop","unit":"ohm","expr":"10000*(vout/vref-1)","source":0}],
  "conditions":[{"left":"vout","op":">","right":"vref","level":"required","message":"校核分压关系","source":0}],
  "ports":["VOUT","FB"],
  "parts":[{
    "ref":"R1","role":"反馈分压上臂","pins":{"1":"VOUT","2":"FB"},
    "sch_mm":[0,0],"pcb_mm":[0,0,90],
    "select":{"target":"rtop","tolerance":0.01,"choices":[]}
  }],
  "rules":[{"kind":"review","message":"核对反馈取样位置","level":"review","source":0}]
}
~~~

- 公式使用 SI 单位。允许十进制数、前面定义的变量、加减乘除、括号、`sqrt(x)`、`abs(x)`、`min(x,y)`、`max(x,y)`。最多 512 个 ASCII 字符。除零、非法实数等在原生预览中检查。单位标签只作说明，不负责量纲换算。
- `select.choices` 中每项需要 `part_id`、`mpn`、`nominal`，可选 `when` 比较条件数组。指定固定器件时移除 `select`，在器件对象中直接填写正式库 `part_id` 和 `mpn`。核实无需连接的引脚仍需列入 `pins`，填 `null`。
- `sch_mm` 是原理图相对坐标。`pcb_mm` 依次是 PCB 相对坐标和逆时针角度，角度限 0、90、180、270。原生应用最多 128 个器件、8192 个端子。
- 几何规则的 `level` 可选 `required`、`advisory`、`review`。距离上限 `max_mm` 适用于 `proximity`、`path_length`、`decoupling`，依次需要 2、2、4 个 `pins`，如 `["U1.1","C1.1","C1.2","U1.2"]`。下限 `min_mm` 适用于 `separation`、`trace_width`，分别需要 2、1 个 `nets`。没有量化依据时使用建议或复核，保留原页引用和说明。

在仓库根目录运行 `python3 -m unittest tools.application_import.test_import` 检查导入器。测试使用动态生成的 XML 与 PDF，不依赖任何未公开的器件或参考板。
