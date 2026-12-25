# 建立和使用自有器件库

公开版首次打开器件选择器或执行 `pcb parts list` 即可离线使用 [OpenBasics](../library/open/README.md)。首版提供 124 款通用器件，涵盖电阻、电容、电感、LED、排针及测试点。无需账号、Git 或手动安装。正常查询不会联网，不会覆盖已安装的授权库。建库模板、示例库或旧图纸里的器件仍需经过独立发布才能选用。

公开版将原生 IntLib 和发布清单编入程序，首次读取时校验摘要、资源、几何和引脚映射。内嵌版本的 `commit` 为 null，可通过 `release_revision` 和 `library.sha256` 标识版本。通用器件没有厂商料号、原厂图纸复核或实物适配承诺，投产前请自行核对。

公开基础库仅在点击「同步器件库」或运行 `pcb parts sync` 时才需 Git 和网络。公开渠道从 `xingxingRealzyx/pcbcraft` 的 `main` 读取 `library/open/`。为兼容改名前的缓存，继续使用用户目录下的 `.pcbcraft/github/xingxingRealzyx/pcbcraft-public/`。显式同步拒绝降版、同版本更换内容或发布空清单。已同步的版本会保留到下次主动同步。同步失败保留原版本，已安装缓存损坏时会报错，不会静默改用另一套器件。

## 本地演示库

在仓库根目录运行，使用 Python 3.11 及以上版本和独立临时目录。以下步骤会编译启用 `library-sandbox` 的 CLI，再使用仓库中的自建符号、焊盘和参数模板生成 13 项待审器件。

```sh
cargo build --locked -p pcb-cli --features library-sandbox
export PCB="$(pwd)/target/debug/pcb"
export PCBCRAFT_LIBRARY_HOME="$(mktemp -d)/library"
python3 -B docs/examples/s31/prepare_library.py
"$PCB" parts list
```

如设置了 `CARGO_TARGET_DIR`，请相应调整 `PCB` 的绝对路径。在同一终端按 [S31 示例](examples/s31/README.md)继续构建板卡，或在 macOS 上沿用临时库启动开发版桌面。

```sh
rustup target add wasm32-unknown-unknown
npm ci --prefix frontend
(cd crates/pcb-app && ../../frontend/node_modules/.bin/tauri dev --features desktop,library-sandbox)
```

退出演示后执行 `unset PCBCRAFT_LIBRARY_HOME PCB`。普通构建不读取隔离库环境变量。演示器件只供测试，生产前需要独立复核。

## 已安装的独立授权库

独立授权库由维护者另行管理，不随本仓库分发。用户目录已有 `.pcbcraft/github/xingxingRealzyx/pcbcraft-library/release.json`，或使用了编译时锁定授权库的套件时，程序优先读取已同步的授权版本。首次使用旧版安装记录时，请点击「同步器件库」或执行 `pcb parts sync`。旧记录只用于阻止降版和同版替换，不能继续用旧整包选件。升级失败会保留原记录并提示重新同步。

授权库只接受第 2 版分件发布。显式同步从 `xingxingRealzyx/pcbcraft-library` 的 `main` 读取同一提交的清单、`catalog.json`、`catalog.sha256` 和可选的应用目录 `applications.json`。程序校验库指纹、索引文件摘要、应用目录和分件目录引用后，再原子切换版本。索引缺失、摘要不符或分件目录异常时会停止，不会加载整包或切到公开库。

授权套件在没有本机同步记录时，直接使用与 PCBCraft 并列的 `PCBCraft-Library/release/`。程序核对编译时锁定的发布清单和应用目录摘要，按需读取同一份分件与 STEP，首次使用无需 Git、联网或复制库文件。

分件列表、搜索和旧工程的来源审核均可离线使用。首次检查、放置、绑定或导出未缓存的器件时，Git 会从固定提交读取单件和对应的 STEP。相同内容跨器件和版本复用。离线前可逐一执行 `pcb parts inspect --part-id <料号>` 缓存所需器件。缺少已登记的资源时会报错，避免断网改变模型。使用「同步器件库」或 `pcb parts sync` 获取更新。

`parts.list` 返回仓库、提交、清单版本、库名、库摘要和可用器件。原理图、PCB 的实例来自内嵌的模型快照。更换正式库不会自动改图、换料或替换焊盘。

例如，同步后用 `pcb parts inspect --part-id C25804` 可查到两个 `passive` 引脚。旧工程仍引用原模型时，从「器件来源」查看差异，在原理图复核后按需重新绑定，再运行 ERC。模型指纹与公共库一致仍需核对实际供电模式及复用引脚。

同步使用本机 Git 的非交互 HTTPS 凭证。可以通过 `GIT_TERMINAL_PROMPT=0 git ls-remote https://github.com/xingxingRealzyx/pcbcraft-library.git refs/heads/main` 检查。返回提交号表示该终端可以读取仓库。若桌面与终端结果不同，检查启动环境能否访问同一 Git 和凭证助手。请勿把访问令牌写入工程或清单。

## 独立授权库中的 STEP

若同步的正式器件已内嵌三维实体，桌面和 CLI 可直接放置和导出带 STEP 的原生单件，无需单独安装三维补充包。

```sh
pcb parts sync
pcb parts inspect --part-id C55601453
```

核查 `origin.facets.body.status` 为 `ready`，并记录来源和摘要。新建的原理图及转出的 PCB 都携带所选器件的实体。旧项目保留原有快照，先对照位号和原理图，再按需要重新绑定并检查 ECO。库升级会更新模型指纹。

三维显示保留 STEP 的面颜色。`pcb render assembly` 的 `kind=step` 表示已解析实体。核实实装数量和 STEP 数量，单独列出跳过的 DNP。使用 `pcb render 3d --estimates false` 隐藏估算外形。包围盒相交检查不覆盖机械公差和插拔空间。

### 本机 STEP 补充包

本机 STEP 补充包按正式库 SHA-256 隔离，只为缺失三维的型号提供资源，不能覆盖已发布的模型。`pcb parts bodies` 可查询当前关联。提供 `--path` 时默认只预览，需显式提供 `--preview false --expected-current <当前摘要或none> --expected-sha256 <补充包摘要>` 才能应用。解除关联时先用 `--remove` 预览。已保存工程的模型保持原样。

`parts.list` 的 `local_bodies.total` 仅计本机补充数量。判断模型可用性应查 `parts.inspect` 或 `parts.audit` 的 `origin.facets.body`。分件支持内嵌、补充和缺失三种三维状态。以补充方式绑定的 STEP 带有 `origin.local_body_sha256`，同一版本的本机补充包只有模型指纹匹配时才能替代对应的已发布补充资源。导出单件时仍以器件本体的原生资源为准。转交前请核查供应商资料的使用范围。

## 跨项目查找

所有工程沿用同一个正式器件仓库。先查现有器件，按稳定的 `part_id` 复用。位号、数量与板级用途留在项目中。

```sh
pcb parts list --category "无源器件/贴片电阻" --query "0603 10k"
pcb parts list --query "Pin header"
pcb parts inspect --part-id R_0603_10K
```

分类筛选包含该目录及全部子目录。查询词按空白拆分，允许在编号、名称、默认值、封装、符号类型、分类、厂商及型号等不同字段分别命中。各词须全部命中，英文字母不区分大小写。桌面选件器可直接输入 `电阻 0603 10k`。未分类的旧器件仍可从全库检索。

OpenBasics 缺件时，可按[复现与扩展说明](../library/open/README.md)准备候选版。独立授权库的维护者可以在对应仓库的 `CATALOG.md` 或 `candidates/` 中查重，也可运行 `python3 tools/catalog.py find 电阻 0603 10k`。候选目录按器件类型与封装分层。单件的 `origin.category` 与它所在的相对目录一致，例如 `无源器件/贴片电阻/0603`。分类会随原生单件和集成库一起保存，移动分类后需核对新指纹。正式库按下文的分件流程发布。

## 导入和建库

在「工具 → 制作候选库」选择来源，为每件器件指定稳定的 `part_id`，检查引脚、焊盘和工艺提示。允许把不同来源的器件加入同一个候选库。点击预览后再加入，修改来源或映射需重新预览。可以输出单件 `.PcbPart` 或多件 `.IntLib`。两个输出均要求新文件路径。需要修订时保留旧版以便对照。

| 来源 | 输入 | 导入范围 |
|---|---|---|
| [立创 EDA](easyeda-library.md) | 标准版符号与封装 JSON、含封装的单件 JSON、专业版 V2 独立 `.esym` 和 `.efoo`、[器件库归档 `.elibz`](easyeda-archive.md) | 按器件选择归档内的符号和封装，记录归档及成员摘要。详见各版本的图形限制和检查表 |
| KiCad | `.kicad_sym` 和 `.kicad_mod` | 支持选择符号、继承、逻辑引脚、同号多焊盘、贴片、金属化孔、非金属化孔、槽孔、圆角矩形及绝对开窗余量。焊盘几何转为毫米顶视坐标 |
| [PCBCraft 原生](native-library.md) | `.PcbPart` 或 `.IntLib` 中按 ID 选择的单件 | 保留符号、封装、引脚映射以及已有的 STEP、时域和频域资源。原生源库也能通过 `.SchLib`、`.PcbLib`、`.LibPkg` 编辑和编译 |

KiCad 符号按原生单元重排。外框按焊盘范围估计，符号图形、丝印、局部间距规则、备选功能和外部三维引用不会完整转入。只给封装会按焊盘编号生成无源引脚，必须另行复核。自定义铜形、偏孔、比例钢网开窗及独立铜层图形等无法可靠转换的输入会报错。参见 [KiCad S 表达式格式](https://dev-docs.kicad.org/en/file-formats/sexpr-intro/)。导入过程只读指定文件，不运行第三方 EDA 或下载关联模型。

### 物料与贴装

从立创 EDA 或 KiCad 制作候选器件时，在「物料与贴装」录入来源库和修订号，可同时声明立创编号、贴装方式、吸取中心、补偿角和极性。对应 `origin.lcsc` 为大写 C 后接数字。只有采购型号与具体器件值和封装确认匹配后才绑定。缺料号可留空。

`origin.assembly` 可包含 `mount`（`smt` 或 `exclude`）、`center_mm`（封装局部毫米坐标数组）、`rotation_offset_deg`（顶视逆时针角度补偿）和 `polarity_pad`（实际导电焊盘的物理 ID）。已有的原生模型保留其绑定。经审核编入集成库后，检查原理图和板图的器件指纹，再按[制造交付](manufacturing.md#物料与贴装)核对 BOM、CPL 和装配图。

## 从命令行制作候选库

以下示例在程序仓库根目录执行，使用现有的 S31 测试源，输出到新的临时目录。演示文件均待复核。脚本先预览，再传回指纹，演示如何在正式库为空时完成建库。

```sh
set -e
out="$(mktemp -d)"
src=docs/examples/s31/library/UART-1x7
pcb parts import --format kicad --part-id J-UART --preview true \
    --symbol-path "$src.kicad_sym" --footprint-path "$src.kicad_mod" > "$out/preview.json"
key="$(python3 -c 'import json,sys; print(json.load(sys.stdin)["model_key"])' < "$out/preview.json")"
pcb parts build --library-id Lab --path "$out/J-UART.PcbPart" \
    --items "[{\"format\":\"kicad\",\"part_id\":\"J-UART\",\"symbol_path\":\"$src.kicad_sym\",\"footprint_path\":\"$src.kicad_mod\",\"expected_model_key\":\"$key\"}]"
pcb parts build --library-id Lab --path "$out/Candidate.IntLib" \
    --items "[{\"format\":\"pcbcraft\",\"path\":\"$out/J-UART.PcbPart\",\"part_id\":\"J-UART\"}]"
pcb library inspect --open "$out/Candidate.IntLib"
```

多符号库先读 `symbol_names`，然后用 `--symbol-name` 选择。显示 `mapping_error` 时，核对资料后按逻辑引脚指定物理焊盘号，例如 `--mapping '{"1":"A","2":["B","C"]}'`。一个物理焊盘只能对应一个引脚。自定义来源可附带 `origin` 对象记录 `kind`（imported 或 generated）、`library_id`、`revision`、`category`、`manufacturer`、`mpn`、`evidence`、`notes`。声明来源时库名和修订号必填。原始字节摘要由程序计算，源文件不能自行声明审核通过。

## 原厂封装尺寸复核

在「制作候选库」预览时，程序自动查找封装文件旁的同名 `.land.json`，例如 `Socket.PcbPart` 对应 `Socket.land.json`。符号内嵌封装时沿用符号文件名。也可选择「原厂尺寸」或传入 `--land-reference-path`。多器件容器 `.IntLib` 和 `.elibz` 要按所选器件指定参考或使用已内嵌的记录。多个来源同时存在时，尺寸表内容须一致。

尺寸表由建库人员按原厂推荐焊盘图整理，程序只读取本地 JSON，不解析 PDF，也不会访问图纸链接。记录 `part_id`，以及与器件来源一致的 `manufacturer` 和 `mpn`。用 `source` 标明图号或链接及页码，用 `revision` 标明修订。下面用虚构的连接器演示格式。

```json
{
  "format": "pcbcraft.land-reference/1",
  "part_id": "J-test",
  "manufacturer": "Example",
  "mpn": "Socket",
  "source": "Socket drawing, Recommended PCB Layout, p.1",
  "revision": "B",
  "tolerance_mm": 0.05,
  "pads": [
    {"id": "S1", "size_mm": [1.0, 2.1], "drill_mm": [0.6, 1.7], "mount": "thru_hole"},
    {"id": "1", "size_mm": [0.3, 1.15], "xy_mm": [-1.25, 2.0], "shape": "rect"}
  ]
}
```

按物理焊盘 `id` 对照，同号触点、定位孔也各用独立 ID。每行至少填写一组尺寸或位置。所有尺寸使用毫米，`size_mm` 和 `drill_mm` 分别为焊盘局部 X、Y 方向的外形和完整孔尺寸。圆孔填两次直径，槽长含两端半圆。`xy_mm` 是封装局部坐标，需先统一原点和方向。可选的 `shape`、`mount` 单独核对。`tolerance_mm` 是本表所列尺寸共用的双向公差，边界值包含在内。只填写图纸明确支持的项目。不同公差的尺寸不能套用同一个宽松值。
若图纸只给出标称值，填 0 可精确比较标称值。结果包含换算尾差，不能由此推定制造公差为零。

两枚对置贴片焊盘可保留相同的身份和图纸字段，改用 `pair_mm` 代替 `pads` 及 `tolerance_mm`。例如下面的区间取自虚拟算例。

```json
{
  "pair_mm": {
    "ids": ["1", "2"],
    "axis": "x",
    "length": [0.38, 0.42],
    "width": [0.25, 0.35],
    "gap": [0.45, 0.55],
    "span": [1.25, 1.35]
  }
}
```

`axis` 表示封装坐标中的排列轴，取 `x` 或 `y`。焊盘须沿该轴对齐，旋转角为 90° 的整数倍。单盘长 `length` 沿排列轴，单盘宽 `width` 垂直于该轴。两盘中心距减去两盘长度的半和得到内间隙 `gap`，加上半和得到外跨距 `span`。每一项使用毫米闭区间，标称值写成两个相同的数。只写有图纸支持的项目，至少一项。检查各轴时保留半纳米边缘差。

核对完整性要求覆盖单盘宽度、长度和间隙或外跨距。对于等长焊盘，同时核对间隙和外跨距即可确定单盘长。缺项且无差异时返回 `partial`。区间互斥或格式不明时拒绝参考。


```sh
pcb parts import --format pcbcraft --part-id J-test --path Socket.PcbPart \
  --land-reference-path Socket.land.json --preview true \
  | jq '.land_review | {status, blocking, blocking_finding, checked_pads, total_pads, findings}'
```

| `land_review.status` | 含义 |
|---|---|
| `unverified` | 缺少参考，或审核时实例与模型不一致 |
| `partial` | 已列项目相符，还有焊盘、外形或孔尺寸未覆盖 |
| `match` | 所有焊盘外形及已有孔尺寸均覆盖且相符。位置、形状和安装方式只核对已声明项 |
| `review` | 预览逐项列出差异，按 `blocking` 决定是否允许加入候选及构建 |

对 `review`，只有明确返回 `blocking: false` 才可带提示构建。缺少指定焊盘、安装方式冲突、错位、孔槽偏小、超出明确填写的正公差等仍会阻止构建。`blocking_finding` 给出首个阻断项在 `findings` 中从 0 开始的索引。没有阻断项时该值为空。

- 图纸仅给标称值时，贴片焊盘的尺寸、形状差异可以保留为提示。中心偏移时须有可比较的正交尺寸，两个中心须分别落在对方焊盘尺寸的内切椭圆内。
- 镀通圆孔仅在图纸列出孔位、中心一致、孔径偏大且仍有铜环时允许保留孔径提示。槽孔与定位孔不适用。
- 对置贴片焊盘的推荐长、宽、间隙与外跨距按区间提示。错轴、非正间隙或不适用的安装形式仍会阻止构建。

这些规则只判断通用几何条件。采购来源、料号处置、工艺适用性及发布决定由器件库维护，板级间距、孔环和钢网检查独立执行。

预览报告中的 `delta_nm` 等于模型值减图纸值。区间项给出 `min_nm` 和 `max_nm`，差值相对最近的边界计算。格式或身份不符会报错。将相同的选择参数及 `expected_model_key` 传给 `parts.build` 的每个条目。尺寸表会随模型内嵌并参与指纹计算，换版或移除参考后须重新预览。构建返回按器件 ID 索引的 `land_reviews`，原生库载入时重新计算差异。对照结果不授予人工审批或放置权限。

`parts.inspect` 和 `parts.audit` 的每一个位号可读到 `land_review`。工程只依据随库发布、随实例保存的资料复核。候选目录新加的参考不会自动改变既有正式库和板图。发布复核通过的新版本后，按常规流程同步并重新绑定。

## 审核和发布

公开版 OpenBasics 使用本仓库的[参数表和复现测试](../library/open/README.md)，发布路径是 `library/open/`，只接受完整的 IntLib。以下流程适用于独立授权库。

1. 将有分发权的原始资料放入器件仓库的 `sources/`，待评审器件放入 `candidates/`。用料号和修订号区分版本。检查符号方向、引脚电气类型、一脚位置、同名焊盘、孔径与开槽、层面、阻焊与钢网余量。按资料核对外形和禁布区。逐项确认三维及仿真模型是否真实可用。
2. 为复核通过的器件生成 `release/parts/<part_sha256>.json`，三维实体按内容去重保存到 `release/steps/<step_sha256>.step`。计算库指纹时，以 ASCII 文本 `pcbcraft.catalog-content/1` 和一个换行符开头，追加所有按字典序升序排列的小写十六进制 `part_sha256`，每个摘要后均加一个换行符。对这些字节计算 SHA-256。
3. 生成 `release/catalog.json`，保留 `pcbcraft.catalog/1` 结构，`library_sha256` 和 `data_sha256` 均填库指纹。对索引实际字节计算 SHA-256，将小写十六进制摘要和一个换行符写入 `release/catalog.sha256`。以上换行均使用 LF。
4. 在 `release/manifest.json` 写入且只写入五个字段。用 `format` 指定 `pcbcraft.library-release/2`，`revision` 为单调递增的正整数，`file` 固定为 `catalog.json`，`sha256` 为库指纹，`catalog_sha256` 为索引文件摘要。应用和仿真模型目录使用同一库指纹，在同一提交发布。
5. 缓存位于用户目录下的 `.pcbcraft/github/xingxingRealzyx/pcbcraft-library/`。同步后可用 `pcb parts inspect --part-id ID` 核对单件资源、几何和模型指纹。用 `pcb parts export --part-id ID --path Part.PcbPart` 导出原生单件。独立文件的 `.IntLib` 导入、编辑和导出流程不变。

## 画板和溯源

使用 `pcb parts list` 和 `pcb parts inspect --part-id ID` 选件。自动化在放置或重新绑定时传递 `expected_model_key`，避免预览与应用之间发生库变化。旧工程可打开和检查，按位号用 `parts.bind` 预览替换，确认引脚编号、坐标和接线再提交。生成 PCB 或应用 ECO 前会重新核对。直接添加裸器件、从任意外部 IntLib 放置和粘贴库外器件都会被拒绝。

模型绑定中包含整份发布库的内容指纹。即使某个器件几何没有变化，发布库内容变化后，旧工程也可能显示版本不匹配。同步前可先保存工程和原库版本。按位号预览并确认绑定后，再用 ECO 更新 PCB，复核变更范围。

运行 `pcb parts audit --open Main.SchDoc` 和 `pcb parts audit --open Main.PcbDoc`，按位号核对器件 ID、来源文件与摘要、库版本、模型摘要、引脚或实际焊盘及五类资源。`baseline` 表示匹配当前自有库，`unreviewed` 表示软件没有独立的人工审核结论。即便器件来源匹配，仍须核对模型适用范围。`project.verify` 的 `parts` 阶段要求两份图的位号、值和已验证模型逐项一致。模型缺失、变更或来源不明时，原生制造交付受阻。

仅针对软件回归，可显式编译 `cargo build -p pcb-cli --features library-sandbox`，并设置独立绝对目录 `PCBCRAFT_LIBRARY_HOME`。该配置才开放本地隔离测试库。若该目录包含 `release/manifest.json`，测试进程会直接读取并检查第 2 版分件发布。标准构建忽略这一环境变量，正式器件仓库不接收测试数据。
