# S31 Wired A1

PCBCraft 四层裸芯片开发板，供无头流程回归。工程入口为输出目录里的 `S31/project.json`，原理图和 PCB 分别为 `S31 Wired.SchDoc` 与 `S31 Wired.PcbDoc`。三份文件可一同移动。重建和复验使用独立启用的 PCBCraft 原生器件库 `S31-Wired`。默认验收目录为 `current`，可用 `S31_OUT` 改名。

**使用范围**　此版只做有线开发。U1 的 ANT 悬空，无匹配网络及天线，固件必须关闭 Wi-Fi、蓝牙和其他射频协议栈。此处记录软件验证，尚无打样、上电、烧录、USB 眼图或 EMC 实测。

## 板上资源

- U1 为 ESP32-S31NRV16 裸芯片，QFN80，8 × 8 mm，间距 0.35 mm，封装内有 16 MB PSRAM。U2 为独立的 W25Q64JVSSIQ，8 MB Quad SPI NOR，SOP-8 208 mil。两处均无模组。
- Y1 为 40 MHz 晶体，XTAL_P 串 24 nH 电感，负载电容初始各 16 pF。CHIP_PU 使用 10 kΩ 上拉和 1 µF 电容。GPIO36 上拉，片上 VDD_SPI 为外部 Flash 供电，VDD_LDO_1P8 供封装内 PSRAM。
- 36 × 36 mm，板厚 1.6 mm。四层均铺 GND，In1.Cu 为整面地，In2.Cu 负责主电源分配。主干 0.8 mm。叠层假设铜厚 35 µm、介电常数 4.25、顶层到 In1.Cu 距离 0.1225 mm。

| 接口 | 按 1 脚起的顺序 | 用途 |
|---|---|---|
| J1 | 3V3、GND、EN、BOOT、RX、TX、GND | 外部稳压 3.3 V，供电能力至少 600 mA。UART0 使用 3.3 V 逻辑，RX 和 TX 以板端为准。无板载稳压器和 USB 转串口。 |
| J2 | GND、GPIO8、GPIO9、GPIO10、GPIO11、GND | 2.54 mm 扩展排针，四路按同组长度差、时延差及走线区域约束。 |
| J3 | GND、D−、D+、GND | 1 mm 间距 USB 2.0 HS OTG 探针焊盘，仅引出数据和地，无 VBUS 与 USB 插座。 |

J1 的 EN 接 CHIP_PU，拉低复位。BOOT 接 GPIO61，拉低时保持 GPIO60 为高，再释放复位，可选择联合下载模式。UART0 分别经 GPIO59 接收、GPIO58 发送。GPIO61 默认上拉以从 SPI Flash 启动。

## 从零构建

使用带原生器件库管理功能的 PCBCraft CLI 和 Python 3.11 标准库。在本说明所在目录执行下列命令。若 `pcb` 不在 PATH 中，将 `PCB` 设为可执行文件的绝对路径。脚本依赖断言，请保留 Python 默认模式。

先在全新临时目录独立建库。脚本要求显式设置 `PCBCRAFT_LIBRARY_HOME`，拒绝沿用或覆盖已有目录。此示例不更换桌面软件的个人器件库。临时库仅供离线示例回归，日常器件库由软件的受控更新流程管理。

```sh
set -e
repo="$(cd ../../.. && pwd)"
cargo build --manifest-path "$repo/Cargo.toml" -p pcb-cli --features library-sandbox
export PCB="${CARGO_TARGET_DIR:-$repo/target}/debug/pcb"
S31_DEMO="$(mktemp -d)"
export PCBCRAFT_LIBRARY_HOME="$S31_DEMO/library"
python3 prepare_library.py
```

在同一终端保留上述环境变量，再指定尚不存在的工程输出目录。以下示例把工程放在当前目录下的 `rebuild` 中，可改为仓库外的路径。

```sh
export S31_OUT=rebuild
python3 build.py --save
python3 check_geometry.py
python3 build.py --verify-only
python3 trial.py
python3 preview.py
python3 check_rejections.py
```

重复验收时保留同一个 `PCBCRAFT_LIBRARY_HOME`，将 `S31_OUT` 改为含有 `S31` 子目录的实际输出目录，跳过 `python3 build.py --save`。若临时目录已清理，先用原版本源文件在新的临时目录重新建库。CLI 的单次验收命令如下。工程移动后先跑一次 `--verify-only` 更新相对路径。

```sh
"$PCB" project verify --params "@$S31_OUT/verify.json"
```

[建库脚本](prepare_library.py) 按[源清单](library/manifest.json)核对 18 个文件的 SHA-256，调用 `pcb parts build` 生成 `S31-Wired.IntLib`，再通过安装预览核对摘要，确认目标无现有库后启用。整个过程无需联网、第三方元件库或 KiCad 进程。

建板、验收、审查和试布均先用 `pcb parts list` 核对启用库的名称、版本、摘要及 13 个器件 ID。绘制脚本按位号清单只调用 `parts.place`，无法匹配时停止。重建会生成新的对象 ID，比较时以规则、拓扑和测量值为准。升级铺铜算法后若提示缓存过期，应在新目录重建并检查新报告。

## 器件来源与审核范围

全板仅使用 `S31-Wired` 中的 13 种器件。其中九种由本仓库的[自绘候选库](library/README.md)编入，用于 U1、U2、J1–J3、Y1、D1、L1、R1–R5 共 13 个位号。其余 31 个位号复用建库时编入的四种通用模板。C3、C12、C16 是 0603 电容，其余 22 只电容是 0402。R6–R10、L2 分别使用 0402 电阻和电感。选型取实例值，例如 L2 的 2 nH、500 mA 覆盖了模板的默认值。J3 仅为探针焊盘。

全板 44 个位号都待审。基线匹配仅表示与已启用原生库的模型包一致。当前模型提供符号、引脚映射和焊盘，未绑定 STEP 或器件时域、频域模型。3D 预览依赖参数化外形或包围盒，J3 如显示立体外框，也不代表需安装连接器。器件审核与下列板级软件检查单独记录。

## 复查结果

`requirements.json` 冻结 32 条网络、138 个引脚连接、配对和分组规则、去耦要求、四层铺铜及 14 项仿真工况。`plan.json` 中验收计划的 SHA-256 为 `8811334e07dde037a5e26c908764dcde40ea87e3070592f67b625aa935b2ecc1`。设计脚本经 CLI 创建 44 个位号、186 个焊盘，其余 48 个引脚在原理图标记 NC。脚本按焊盘位置指定走线和过孔，调用原生泪滴和铺铜，再保存并重新打开验收。整板没有使用一键自动布线。

`iterations.json` 保留同一验收计划下八轮历史记录。前五轮先后发现短路、间距不足、去耦回路无法测量、布局评分过低和局部 GND 断开。修改了走线、去耦和过孔位置，第六轮开始通过，最后两轮继续调整元件和焊盘间距。仿真合格不代表几何和连接合格。当前重建是否通过以输出目录的 `verification.json` 为准。

当前源码重建 A1 的整板结论为 **WARNING**。14 项工况均满足数值目标，其中 USB 和 Flash 的 7 项 SI 工况使用估算驱动。缺少与发送焊盘绑定的器件、出处、测试条件和两组负载电压电流数据，仍需复核。对地负载 C1、C2 的类型可以从工程绑定的库符号确认，单板验收不会把它们当作独立接收端。此次 `plan.json` 补齐了 CLI 的覆盖检查字段，计划内容和摘要保持不变。

本样板拆除 USB 后采用 `coupled_fanout` 即可恢复连接。交错障碍下的 `coupled_detour` 另用[独立板例](../../routing-workbench.md#同层差分绕障)验证。

| 证据文件 | A1 复测要点 |
|---|---|
| `verification.json`、`drc.json`、`connectivity.json` | 工程关卡包括原理图、ECO 对应、DRC、铺铜、制造预检。通过版无飞线、无 DRC 诊断，布局观感为 81.72/100，门槛 78。 |
| `routing-audit.json`、`routing-report.json` | 逐网路径、线宽、换层、折角及检查结果。189 段走线、91 个过孔、15 处泪滴。四层地铜覆盖率依次约 80.0%、93.9%、90.6%、92.6%，无浮铜。底层 4 个接地通孔焊盘各有 4 条热焊盘连接。 |
| `impedance.json`、`trial-usb.json` | 保存版 D+/D− 各长 11.985 mm，顶层线宽 0.18 mm、间隙 0.17 mm，In1.Cu 参考连续，微带近似估算约 90 Ω。临时删线后调用 `board.route_pair`，再次检查等长和回流。 |
| `trial-io.json` | 临时移除 GPIO8–11 的 12 段走线，调用 `board.route_bus` 从 0.35 mm 扇出至 2.54 mm，预览与应用的坐标一致。重铺后组内长度差 1.814 mm、时延差 10.342 ps，低于 4 mm 和 28 ps 的限值。两组重布均只在内存中应用，退出后核对 PCB 哈希。 |
| `parts-audit.json` | `preview.py` 对新建工程逐位号核对器件来源，同时检查原理图与 PCB 的位号、值与模型指纹。预期 44 个位号都匹配所启用的原生库，44 个待审。逐项核对源文件名和摘要，确认符号与封装可用，并标明缺失的三维、时域和频域资源。 |
| `geometry.json` | 独立检查正交封装与焊盘包络，以及钻孔边缘到焊盘的间距。最小包络间隔 0.16 mm，除 EP 设计孔外最小孔缘间距 0.19 mm。 |
| `beautify.json`、`optimize-topology.json` | 预览候选，记录拒绝原因及设计基线工况，不写回已保存的 PCB。 |
| `rejections.json` | 分别在两个临时副本中把 GPIO 时延差上限从 28 ps 放宽至 999 ps、移除底层地铜。两次验收均须返回 HOLD，使用原工程指纹也不能发布加工文件。 |

U1 的 11、43、54、64 脚分别配 C4、C5、C6、C7 的 100 nF 去耦。供电段按铜线测量，回流按可达地平面上的直线估算至 EP81。四个回路约 8.48、11.16、9.32、11.05 mm，均低于 12.5 mm。此项只检查配置的四组去耦。

14 个 CPU 工况包括 7 个 SI、2 个 EMC 近场、4 个 PI 直流压降、1 个稳态热模型。SI 覆盖 USB 差分以及 Flash 六路指定引脚间的铜段，串联器件两侧未合并为完整时序模型。USB 与 Flash 时钟在 2 mm 处的近场估算分别为 0.736、0.125 µT。3V3 按 0.6 A 分配负载，最大压降约 8.31 mV，另三条供电轨各低于 1.11 mV。环境 30 °C、U1 按 0.46 W、U2 按 0.06 W 假设，稳态板温峰值约 52.8 °C。模型输入与适用范围见 `requirements.json`。

## 投板前还需核对

芯片资料为预发布版。需按最终料号复核 QFN 焊盘与阻焊、EP 钢网分窗和九个盘中孔的填孔盖镀工艺，确认晶体负载与起振裕量、ESD 器件、Flash 的启动兼容性和板厂实际叠层阻抗。封装包络仅做平面筛查。还需实物验证复位、启动、电源瞬态、USB 夹具、时序和电磁兼容性。此回归工程没有获得量产放行。

设计依据包括乐鑫 [ESP32-S31 系列数据手册 v0.6](https://documentation.espressif.com/esp32-s31_datasheet_en.pdf)、[原理图设计检查清单](https://docs.espressif.com/projects/esp-hardware-design-guidelines/en/latest/esp32s31/schematic-checklist.html)、[PCB 布局指南](https://docs.espressif.com/projects/esp-hardware-design-guidelines/en/latest/esp32s31/pcb-layout-design.html) 和华邦 [W25Q64JVSSIQ 规格](https://www.winbond.com/hq/product/code-storage-flash/qspi-nor/w25q-jv/?__locale=en&partNo=W25Q64JVSSIQ)。
