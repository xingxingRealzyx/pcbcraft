# PCBCraft 器件库

[OpenBasics](open/README.md) 是公开版可离线选用的基础库。它包含独立参数表、生成方法、原生 IntLib 和发布清单。已有其他授权库的安装继续使用原有渠道。

## 建库模板指纹

[baseline.json](baseline.json) 记录 `pcbcraft-native` 的版本和每种建库模板的模型包指纹。第 1 版共 31 项，全部为 `unreviewed`。用于复核添加来源信息前的模板内容。模板仅供制作候选库，不允许直接放置。正式选件只使用[自有器件库](../docs/parts-library.md)。引脚、焊盘、安装方向和选型仍待核对。图纸内的自定义模型及导入库不在这张清单中。

## 记录依据

[参数化目录](../crates/pcb-session/src/design/parts/catalog.rs) 使用毫米和顶视坐标，X 向右、Y 向上。`definition` 的 `#` 后是生成函数名。封装和符号由 [parts.rs](../crates/pcb-session/src/design/parts.rs) 配对并封装。[exchange.rs](../crates/pcb-session/src/design/exchange.rs) 对整个模型包的 `serde_json::to_vec` 字节求 SHA-256，得到 `model_key`。资源内容、引脚映射和清单元数据都可能改变该值。放置后的实例位号和坐标不在包内。

| 生成函数 | 项数 | 目录中的依据 |
|---|---:|---|
| `passives` | 16 | R、C、L、LED 的 0402、0603、0805、1206 通用模板 |
| `jst` | 7 | JST SH 2 至 8 位参数模板，两个固定焊盘共用一个逻辑引脚 |
| `sot` | 2 | `all` 中定义的 AP2112K-3.3、USBLC6-2SC6 引脚和 SOT-23 封装参数 |
| `all` | 3 | 直接定义的 B5819W、XTAL_3225 和 SW_KMR2 |
| `mcu` | 1 | STM32F405RGT6，注释提到 ST DS8626 |
| `imu` | 1 | BMI270，注释提到 Bosch BST-BMI270-DS000 |
| `usb` | 1 | USB4105-GF-A，注释提到 GCT USB4105 连接器图纸 |

只有最后三项附有原始注释。其 `manufacturer` 采用注释中的简称，`mpn` 沿用目录中的型号。未核对原始手册、图纸或修订版。其余条目省略未知的厂商、订货号和资料出处。`notes` 列出待复核事项。模型包内的 `manifest.revision` 和本清单的修订号独立维护。

## 复核模板

在程序仓库根目录执行 `cargo test -p pcb-session builtins_have_sealed_symbol_and_land_geometry`。测试在临时目录编译全部模板，逐一核对指纹、引脚映射和转板结果。测试不连接正式库，不写入已有工程。
