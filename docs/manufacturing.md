# 嘉立创制造交付

在原生 PCB 上打开「设计 → 制造输出与规则检查」，选择「嘉立创 · RS-274X」。选择「仅裸板」或「PCB + SMT」，复核工艺后点击「运行预检」。正常选用通用配置时仍输出原来的 Gerber X2 包。导入的 KiCad 投影仅支持单项输出。

![制造预检与贴装复核设计稿](ui-ux/PCBCraft-Manufacturing.png)

需要在同一张拼板上重复排列单板、添加工艺边和定位孔时，参见[拼板与制造图](panelization.md)。

## 预检和交付

1. 板厚、铜厚、层序和介电参数取自当前叠层。设置生产阻焊颜色、表面处理、填孔和阻抗目标。生产阻焊和 3D 外观分别设置。绿色、沉金、未指定填孔是预设初值，需按实际订单核对。
2. 程序在副本上重铺，运行原生 DRC、器件库校验和板厂工艺检查。点问题旁的「定位」检查几何。错误始终阻止交付，桌面默认拦截警告。参考信息会单独列出。未通过时仍可查看已成功生成的图层。
3. 在 Gerber、钻孔和钢网页查看 ZIP 内的文件，核对物理层序、板框和开槽。回读器独立解码本程序写出的 RS-274X 与 Excellon 子集，比较孔径、孔位、槽、闪绘、笔画和区域等几何，再检查 ZIP 内的字节摘要。预览文本总量上限为 16 MiB，超出预览容量的层仍参与校验。
4. 选择 SMT 时，核对两张表中的位号、物料、中心、旋转、极性和排除原因。按需在「贴装策略与位号修正」中修正。改动制造参数会使旧预检失效。当前对话框内切换范围会保留修正，关窗前请保存需要长期使用的工艺记录或 CLI 计划。
5. 在「交付清单」可选择上一版 manifest.json 后重新预检。对比按文件和 ZIP 成员名列出新增、删除、修改与未变更的摘要，另列板图与工艺变更。它只读取旧清单，不验证旧目录中的实际文件，也不提供像素级差分。
6. 点击「生成交付包」。写出前重新生成并匹配指纹，成功后一次性发布到新目录。下单时只把 PCB 目录中的 ZIP 交给制板入口，SMT 表格分别提供给贴片入口。对照制造规格确认颜色、板厚、铜厚、表面处理、填孔、阻抗和板厂 CAM 预览。软件不上传文件或自动下单。

```text
manifest.json
PCB/Board-JLCPCB-Gerber.zip
Reports/DRC.pdf
Reports/DFM.pdf
Reports/Stackup.pdf
Reports/Manufacturing-Spec.pdf
SMT/BOM.xlsx
SMT/CPL.xlsx
Assembly/Assembly-Top.pdf
Assembly/Assembly-Bottom.pdf
```

仅裸板时省略 SMT、Assembly 两个目录。ZIP 仅含实际制板图层与钻孔。内层按物理顺序从 InnerLayer2.gbr 排起，电镀孔和非电镀孔分别写为 Board-PTH.drl 和 Board-NPTH.drl。清单中 `name` 是预览索引，`archive_name` 是压缩包中的文件名。图层用途、工艺参数、检查证据与 SHA-256 摘要保存在包外的清单中。参考嘉立创的 [Gerber 要求](https://www.jlc.com/portal/server_guide_112.html)及[图层命名](https://www.jlc.com/portal/server_guide_41517.html)。

## 无头预检

[配置示例](examples/jlcpcb.json)是独立的制造配置对象。仅做裸板时可直接用 `{"profile":"jlcpcb"}`。提供 `"assembly":{}` 即启用贴装。单板预检仅供人工复核，不能代替整板验收。

```sh
pcb board export --open Main.PcbDoc --format release \
  --manufacturing @docs/examples/jlcpcb.json --preview true --block-warnings true \
  --result review.json
jq '{ready, revision, findings: .manifest.inspection.diagnostics,
     geometry: .manifest.manufacturing.geometry, changes: .manifest.comparison}' review.json
```

对比时增加 `--previous-manifest release-v1/manifest.json`。脚本必须检查 `ready`，预检命令成功也可能返回阻断结果。手工写出需要同样的文档和配置、`--preview false`、`--path` 指向尚不存在的目录、`--expected-revision` 和 `--preview-sha256`。嘉立创的 `pcbcraft.release/2` 指纹覆盖序列化清单。临时窗口 ID 仅在响应顶层返回，重新打开未变动的文件可以沿用预检。通用包继续使用原有 `pcbcraft.release/1` 会话行为。

## AI 整板验收

将制造对象放到原始需求的顶层 `manufacturing`，与 `policy` 平级。下面沿用[整板流程](design-workflow.md#整板验收)，示例需求和工况须在设计前按工程确定。命令使用 `jq`。

```sh
jq --slurpfile fab docs/examples/jlcpcb.json '.manufacturing = $fab[0]' \
  docs/examples/design-plan.json > requirements.json
pcb project plan --params @requirements.json --result plan.json
plan=$(jq -er .plan_sha256 plan.json)
# 完成工程、保存原理图与 PCB 后执行
pcb project verify --path project --params @requirements.json \
  --expected-plan-sha256 "$plan" --result review.json
jq '{status,blockers,checks: .fabrication.inspection,changes: .fabrication.comparison}' review.json
# 复核通过后写入新目录
if test "$(jq -er .status review.json)" = PASS; then
  pcb project publish --path project --params @requirements.json \
    --expected-plan-sha256 "$plan" --expected-fingerprint "$(jq -er .fingerprint review.json)" \
    --destination release
fi
```

如需对比，在 verify 和 publish 中提供相同的 `--previous-manifest`，制定计划时省略。计划指纹锁定工艺，评审指纹还覆盖工程、制造检查、文件摘要与上版清单内容。工程验收始终阻断警告，HOLD 时停止发布并保留报告。需要有意改变工艺时另存新计划及变更依据。

## 工艺参数与适用范围

[本地规则表](../rules/jlcpcb-fr4.json)记录依据的[嘉立创 FR-4 加工能力](https://www.jlc.com/portal/vtechnology.html)、版本及纳米单位阈值。适用于原生 2 至 64 个偶数铜层、常规 FR-4 单片锣边的本地筛查。按板厚、层数、标称铜厚检查外形、线宽线距、焊盘、孔槽、孔环、板边、丝印和阻焊。BGA 判别依赖封装命名。特殊叠构、HDI、拼板、工厂特批和实时可下单组合需单独确认。盲埋孔或微孔会在当前预设下阻断。

| process 字段 | 可选值和含义 |
| --- | --- |
| finish | `enig` 沉金、`osp`、`hasl` 有铅喷锡、`lead_free_hasl` 无铅喷锡 |
| mask | `green`、`red`、`blue`、`purple`、`yellow`、`black`、`white`、`pink`、`matte_green`、`matte_black`。外层 1 oz 且本地没有该颜色的桥宽参数时，仅在下单时提醒确认工艺 |
| via_fill | `none`、`ink` 油墨、`resin_cap` 树脂塞孔并盖镀、`copper_cap` 铜浆塞孔并盖镀。过孔侵入贴片焊盘时需移孔或选用适用的填孔盖镀工艺。选择工艺不会移动孔或改写阻焊开窗 |
| impedance | 目标数组。空数组表示未要求控阻。检查受控走线时应逐个提供网络、层和目标值 |
| via_mask_gap_nm | 可选。项目要求的过孔钻孔至贴片焊盘阻焊开窗最小净距，单位 nm，整数范围 1 至 1,000,000。省略时关闭 |

差分目标示例使用外层走线与相邻参考面。单端目标省略 `negative_net` 和 `gap`。可选 `gap` 是走线边缘净距，单位 nm。估算使用实际线宽与耦合间距。内层带状线、缺少参考铜面或无法测量的目标会阻断。无阻焊微带近似仅用于筛查，需按工厂实际叠构和阻抗测试复核。

```json
{"net":"USB_DP","negative_net":"USB_DM","layer":"F.Cu","reference_layer":"In1.Cu",
 "reference_net":"GND","target_ohm":90,"tolerance_pct":10}
```

外层 1 oz 时，粉色等未列桥宽限值的颜色保留 `JLC_MASK_REVIEW` 下单提醒（`info`），不计入警告，严格预检允许继续。此时 `mask_gap_nm` 为空，桥宽尚未按该颜色的工艺验证。规则已列出限值时仍按实测间距检查，包括 2 oz 的通用限值。修改颜色后仍需重新预检。

### 钻孔至贴片开窗

在「板厂工艺」选择「钻孔至贴片开窗 / µm」即可启用。阈值由项目指定，默认关闭，与阻焊桥宽和盘中孔检查相互独立。下面以项目要求 100 µm 为例，实际值等于阈值时通过。

```sh
pcb board export --open Main.PcbDoc --format release --preview true --block-warnings true \
  --manufacturing '{"profile":"jlcpcb","process":{"finish":"osp","mask":"green","via_mask_gap_nm":100000}}' \
  --result review.json
jq '.manifest.manufacturing.process.via_mask,
    (.manifest.inspection.diagnostics[] | select(.code=="VIA_MASK_CLEARANCE"))' review.json
```

检查使用 Excellon 钻孔或槽的外缘，以及同一面 Gerber 的贴片自动开窗轮廓。局部扩窗优先于全局规则。矩形沿两个坐标轴分别扩展，圆角按绘制半径计算。同网和盖油过孔也检查，盲孔只检查到达的外层。埋孔、插件焊盘、禁用的开窗和手绘阻焊图形不在范围内。

汇总给出到达表面的过孔数、开窗数和低于阈值的孔与开窗配对数。每对产生一条 `VIA_MASK_CLEARANCE` 警告，可定位到两个对象。净距向下取整到纳米，接触或重叠记为 0。启用「警告阻止交付」时需先处理警告。改阈值后须重新预检，Gerber 和钻孔数据不随阈值改变。

### 导入尺寸的量化尾差

嘉立创预检对 BGA 焊盘直径、机械孔径、槽宽、槽长和插件孔焊环的下限保留实际纳米值及原规则。若低于下限，程序核对已绑定的库模型指纹、封装来源和板上物理焊盘，再计算源数据四舍五入可能覆盖的尺寸范围。只有该范围能达到下限时才将对应错误列为 `warning`，保留原诊断码并标明 `reason=source_quantization`。可在 `quantization` 中查看 `source_step_pm`、`upper_bound_pm`（皮米）、`shortfall_nm`（纳米）和网格是否由旧数据推断的 `inferred`。

立创 EDA 标准版以 0.254 mm 为单位。导入时记录每个焊盘尺寸字段中最多的小数位数，按较细的步长保守计算。支持四至六位小数。标准版的孔半径换算直径时量化步长加倍。焊环按两轴分别计算后取较小值。未记录小数位数的旧版模型和以 mil 为单位的专业版模型，仅在尺寸能精确还原到原单位四位小数网格，且至少一项确实需要第四位时推断。其他来源、精度不明、焊盘被改动、超出量化范围或独立过孔仍按原下限处理。

例如标准版四位小数步长为 25.4 nm，铜宽与孔半径对单边环宽的合计舍入影响上限为 19.05 nm。这个数值只描述该来源、该计算方式的记录精度。板图、Gerber 和钻孔尺寸保持原值，布线间距及项目 DRC 保持原规则。`block_warnings=true` 仍会阻断发布。对有实质差异的器件还须完成[原厂封装尺寸复核](parts-library.md#原厂封装尺寸复核)。

## 物料与贴装

[自有库](parts-library.md)提供 `origin.lcsc`、`origin.mpn` 和 `origin.assembly`。缺少立创编号时保留空值和提示，启用 `assembly.require_lcsc` 则阻断。绑定料号的实例值偏离库默认值时阻断。软件不会猜测编号或核验商城库存。器件库摘要或实际焊盘不一致时需先修复模型绑定。

在原理图实例上设置布尔字段 `dnp`。新建 PCB 时，未设置或为 `false` 表示实装。应用 ECO 时，只有原理图显式设置的装配状态才会覆盖板上的选择。恢复基础装配时会传递显式的 `false`。变更预览在新增未装封装或切换装配状态时返回 `dnp` 的目标值。旧工程先预览 ECO，复核手工设置过的装配选项后再应用。手工放置且未关联原理图的封装保留自身选项。

`sheet.bom` 的 `items` 只统计实装位号，`dnp_items` 单列未装位号。另保留 `dnp` 位号列表和 `variant` 当前变体名称。两组按用料与值分别汇总，`quantity` 是各组内的位号数。普通 PCB 物料表的 Fit 栏仍区分 Fit 和 DNP，贴装坐标和 STEP 预览省略未装器件。

板上明确标为 DNP 的位号，在 Gerber 输出中同时省略自动锡膏和独立钢网开窗，保留焊盘、阻焊、钻孔及原库几何。仅在贴装清单中排除的器件仍保留钢网开窗，方便单独装配。

BOM 和 CPL 使用同一份贴装清单。DNP、工程或库排除、无同面贴片焊盘、无钢网开口及符合条件的测试点会从两份表同步移除，排除原因保留在清单和报告中。双面均按顶视坐标输出，单位 mm，逆时针角度。核对底面方向、极性、吸嘴位置和大面积焊盘钢网分窗。参见[嘉立创贴片文件说明](https://www.jlc.com/portal/server_guide_48022.html)。

立创料号本身不能证明封装来源。导出沿用本次 `parts.audit` 的正式库和实例校验。只有正式集成库中能追溯至立创 EDA 导入记录、源修订和摘要，且料号、器件值、模型与实际焊盘仍匹配的器件，才填入 `placements[].lcsc_source`。已发布的库内修订可以保留原始来源。普通导入、仅手填料号或缺少来源凭据的器件保留原有方向检查。

缺少方向声明的可信器件在 `orientation_preview` 标记为待核对，合并为一条 `SMT_ORIENTATION_PREVIEW` 参考信息，保留位号列表。不会写入假定的一脚或已确认的角度补偿。显式极性焊盘错误、无效补偿值、模型或实例偏离仍阻止交付。下单前在贴装预览中对照实物和料带方向。

#### 贴装中心

`center_source` 按下表顺序选择。在局部坐标系求中心，底面先镜像 X，再按板上角度旋转。旋转补偿只用于 CPL 角度。

| 来源 | 依据 |
|---|---|
| `override` / `library` | 位号修正或器件库声明的 `center_mm` |
| `body` | 显式本体尺寸与本体偏移 |
| `step` | 已配准的毫米制单坐标系 STEP 实体。按接触点校验使用的变换，取板面以上本体上半部边界顶点的包围框中点。在三分之一和四分之三高度复算，中心差异必须在配准容差内。若焊盘框中心恰好位于原点且估算偏移在容差内，保留原点。局部估算值见 `step_center_local_mm` |
| `origin` | 混合安装封装缺少可用本体，或底层 STEP 横向偏移超出配准容差且实际焊盘无法验证镜像时，保留封装原点并警告 |
| `pads` | 其余封装按同面贴片焊盘估算，偏离原点时警告 |

STEP 估算不求曲面精确极值、重心或吸嘴可用面积。多重装配变换、缺失引用或无法稳定估算的模型会退回上表中的后续选项。优先由独立器件库维护经确认的吸取坐标。

以下为 `assembly` 示例。修正只对本次交付生效，位号必须存在。同一位号不能同时排除和修正。局部中心相对封装原点，极性使用物理焊盘 ID。不可为消除提示而填入未核实的零偏移。

```json
{"require_lcsc":true,"exclude":["J1"],
 "overrides":{"D1":{"center_mm":[0.05,0],"rotation_offset_deg":90,"polarity_pad":"1"}}}
```
