# S31 Wired 自绘器件库

**第 1 版，全部待审。** 本目录只供独立建库，画板时仅使用显式启用的 `S31-Wired.IntLib`。 [清单](manifest.json) 记录九组符号与焊盘源文件、十三个位号、参考资料和设计假设。`templates` 另列建库采用的四种通用模板和 31 个位号。初版文件沿用仓库提交 `51bb43bac57092a1a71a465cb89f2aa285bb8224` 中 A1 设计脚本产生的原始字节。厂商名称和订货号标识设计目标，几何和符号均由项目自建。

## 引用依据

### U1 · ESP32-S31NRV16

采用乐鑫 [ESP32-S31 系列预发布数据手册 v0.6](https://documentation.espressif.com/esp32-s31_datasheet_en.pdf)。图 2-1 用于顶视引脚顺序，表 2-13 用于外接 Flash 的接口分配，图 7-1 给出 8 × 8 mm QFN80、0.35 mm 节距和中心散热焊盘的机械尺寸。核对资料时的 PDF SHA-256 为 `6610f7e625c0769dfe7f43efa2ade590db2e5e90404a982bcc9291914decb243`，在线版本可能更新。

本板按四边各二十脚编号，EP81 接地。符号只记录主要功能，电气类型依据本板用法简化，未覆盖引脚所有复用模式。外圈铜焊盘长 0.70 mm、宽 0.19 mm，每排中心线离封装中心 3.90 mm。中心铜焊盘为 6.50 mm 方形，直接沿用 EP 标称尺寸。以上铜图形为项目选值，需按封装公差、板厂阻焊和组装厂钢网能力复核。EP 当前为整块锡膏层，未分窗。九个接地盘中孔由板级布线脚本布置，须另行确认填孔盖镀工艺。

### U2 · W25Q64JVSSIQ

[华邦料号页](https://www.winbond.com/hq/product/code-storage-flash/qspi-nor/w25q-jv/?__locale=en&partNo=W25Q64JVSSIQ) 对应 64 Mbit、208 mil 的八脚 SOP 器件。参照华邦 W25Q64JV Rev. K 的[图 1a 顶视引脚](https://media.digikey.com/pdf/Data%20Sheets/Winbond%20PDFs/W25Q64JV_RevK_3-10-21.pdf#page=6)及[第 10.1 节 SS 封装](https://media.digikey.com/pdf/Data%20Sheets/Winbond%20PDFs/W25Q64JV_RevK_3-10-21.pdf#page=67)。库名中的 SOIC 对应手册的 SS 封装。核对时的 PDF SHA-256 为 `2b1a0b90d88b9731145add0972c16346de0ee381892368744816c8220192b1f6`。

符号按 Quad SPI 简写，脚 1 的 CS 低电平有效，脚 2、3、5、7 分别对应 IO1、IO2、IO0、IO3。脚距 1.27 mm。项目自选焊盘 1.65 × 0.62 mm，列距 6.80 mm。须按实际采购的后缀、引脚公差和装配工艺复核焊盘，另验启动与时序。

### 其余七组

| 位号 | 来源及待核事项 |
|---|---|
| J1、J2 | 由本板定义的 2.54 mm 间距排针接口，各为独立封装。方形首脚边长和圆形焊盘直径均为 1.62 mm，标称孔径 1.00 mm。须按选定排针核对方针截面、孔径和外壳。J1 第 1 脚按外部供电源标记。 |
| J3 | 面向探针夹具的四个裸铜测试焊盘，间距 1.00 mm，无锡膏。无实装连接器。须复核夹具尺寸与接触。 |
| Y1、L1 | 时钟电路参考乐鑫[原理图检查清单](https://docs.espressif.com/projects/esp-hardware-design-guidelines/en/latest/esp32s31/schematic-checklist.html)。晶体与 24 nH 串联电感采用自建 2520 和英制 0201 焊盘。须核实晶体 1、3 信号脚、2、4 接壳地、负载、寄生参数和起振裕量。 |
| R1–R5 | 五个 Flash 信号串联 0 Ω 位置，复用同一英制 0201 焊盘。须结合选料与实测时序确定阻值。 |
| D1 | 假定 3.3 V 入口用单向保护管。脚 1 阴极接 3V3，脚 2 阳极接地。须按实选料号核对极性、英制 0402 焊盘及钳位参数。 |

## 版本与复核

- 每组同名 `.kicad_sym` 与 `.kicad_mod` 是供 PCBCraft 读取的最小 S 表达式，仅包含引脚、焊盘、孔和层等信息。焊盘坐标为毫米，源文件 Y 轴向下，导入后原生坐标 Y 轴向上。原生符号按引脚重排。未提供厂商丝印、装配层、STEP、IBIS、SPICE 或 S 参数资源。
- `manifest.json` 中的 `symbol_sha256` 与 `footprint_sha256` 分别针对两个源文件的原始字节，Git 以 LF 保留换行。`prepare_library.py` 先核对原始文件，随后独立构建并启用隔离演示库。`preview.py` 通过 `parts.audit` 对比板上保存的来源说明、文件名和源摘要。原生模型包的 `model_key` 还取决于导入结果、映射与来源元数据。文件一致只能证明版本一致。
- 要更新源文件，逐项检查原始资料、位号、引脚与焊盘编号、形状、层及证据。在独立修订中更新源文件、摘要、清单版本与加载器版本，保留待审状态。历史版本由 Git 保存。调整后按[示例流程](../README.md)重新建板并审查工程及器件报告。
- 仅检查本库完整性时，在示例目录运行以下命令。此项不调用 PCB 引擎，不更改工程。

```sh
python3 -B -c 'import prepare_library as p; print(len(p.source_items()), "library entries")'
```
