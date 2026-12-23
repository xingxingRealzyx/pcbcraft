# AIR 31 的 TPS62162 独立启动验证

[验证脚本](../tools/check_tps62162_reference.py)从 AIR 31 原理图提取降压支路，使用 TI 原版瞬态模型和外部 ngspice 检查一次标称启动。该结果只覆盖指定接线和激励。查看 JSON 时，请分别读取以下字段。

| 字段 | R12 实验结果 | 覆盖范围 |
| --- | --- | --- |
| `reset_rc.status` | PASS | CircuitCraft 计算 R7、C25 的独立 RESET 响应，与解析解逐点核对 |
| `vendor_probe.status` | HOLD | 核对 TI 子电路端口并记录 CircuitCraft 的兼容性诊断 |
| `power_stage.status` | HOLD | PCBCraft 原生电源级尚未求解，U3 在 R12 缺少已复核模型 |
| `external_reference.status` | PASS | 外部 ngspice 对指定五个器件及理想电源和负载的启动验证 |

原厂库含 51 个子电路，CircuitCraft 0.6.0 在第 47 行拒绝含参数的子电路调用。外部求解结果不会更改模型复核状态，不能据此放行整板或生产。

## 复跑

准备 AIR 31 的原始 `AIR 31.SchDoc`、自有器件库根目录和带 XSPICE 模型的可信 ngspice 可执行文件。通过 [TI TPS62162 产品页](https://www.ti.com/product/TPS62162)获取[未加密瞬态模型 SLVM430B](https://www.ti.com/lit/zip/slvm430b)，仅取 `TPS62162_PSPICE_TRANS/TPS62162_TRANS.lib`，保留原始换行。脚本只接受 29,946 字节且 SHA-256 为 `3b45f99c732bd4f46f6ef279a404f931ff6f47d860fc4aa79257f1b8eb1d3a82` 的文件。请勿将库文件、项目或原始波形加入仓库。

在 PCBCraft 根目录执行以下命令。将路径变量设为本地输入，结果文件必须位于器件库外且尚不存在。可用 `--pcb` 和 `--circuitcraft` 显式指定已有的沙盒 CLI 和引擎。

```sh
cargo build --locked -p pcb-cli --features library-sandbox
cargo build --locked --release --manifest-path ../circuitcraft/Cargo.toml
work="$(mktemp -d)"
python3 -B tools/check_tps62162_reference.py \
  --sheet "$sheet" --library "$library_root" \
  --ti-model "$ti_lib" --ngspice "$(command -v ngspice)" \
  --result "$work/air31-reference.json"
```

脚本用临时用户目录、库缓存和原理图副本，复用[电源支路回归](../tools/check_power_branch.py)的器件绑定预览与指纹检查。在内存中绑定 7 颗器件后逐项比较前后网表。脚本核对器件编号、值及网络，按固定映射生成求解输入，禁止插入原理图自由文本。ngspice 以 `-n -D ngbehavior=psa -b` 运行，不加载用户初始化脚本，也不运行厂商工程。求解超时为 900 秒。退出时清理模型副本和二进制波形，写报告前再次核对输入摘要。

若波形完整但未达到阈值，脚本会写入包含失败项的报告并返回非零。遇到输入、求解或波形完整性错误则直接报错。只运行验证器单测无需器件库、厂商文件或求解器。

```sh
python3 -B tools/test_tps62162_reference.py
```

## 电路边界

| 器件 | 自有库编号 | 接线及标称值 |
| --- | --- | --- |
| U3 | C40256 | TPS62162DSGR，VIN 和 EN 接 VBUS，VOS 接 3V3，PG 悬空，FB、AGND、PGND 和 EP 接地 |
| C31、C33 | C380331、C1525 | VBUS 对地，10 µF 和 100 nF |
| L4 | C2683174 | SW 至 3V3，2.2 µH |
| C32 | C380338 | 3V3 对地，22 µF |

按 [TI 数据手册](https://www.ti.com/lit/ds/symlink/tps62162.pdf)核对固定输出型号的引脚定义。模型端口顺序对应符号引脚 2、3、4、1、9、8、5、6、7，模型的 ETPAD 对应符号 EP。SW 或 PG 出现额外负载会中止验证。

本次实验选用 0 至 5 V 的 100 µs 线性输入斜坡和 33 Ω 纯阻负载，额定输出时约 100 mA。报告中的 `external_reference.omitted_pins` 列出未纳入的非地引脚。本次在 3V3 上省略了 25 个引脚，在 VBUS 上省略了 5 个，包括芯片负载、并联去耦和连接器。R7 与 C25 单独验证。无源件按理想标称值建模，未考虑 ESR、DCR、直流偏压降容、布局寄生、实际负载瞬变和温度角点。

## 判据与参考数据

瞬态仿真采用 Gear 积分，`reltol=0.001`，最大步长 10 ns，结束时间 500 µs。末段统计窗口为 450 至 500 µs。以下是本工具的回归阈值，不代表 TI 的规格保证。

- 输出首次达到 2.97 V 的时间在 100 和 450 µs 之间。
- 全程输出峰值不超过 3.399 V，末段最小值不低于 3.201 V。
- 末段 SW 电压最低低于 1 V、最高高于 4 V，至少 5 次上升穿越 2.5 V。
- 末段输出电流平衡误差绝对值小于 2 mA。按自适应时间步长做梯形积分，计算平均电感电流减去平均输出电压除以 33 Ω，再减去 C32 的净充电电流 `22 µF × ΔV / Δt`。

在 AIR 31 的 96 网络原理图、自有库 R12 和 ngspice 47 上，一次运行得到 1,741,366 个样本。输出达到 90% 用时 248.32 µs，全程峰值 3.30036 V。末段平均输出 3.29950 V，峰峰纹波 1.747 mV，平均电感电流 99.856 mA，电流平衡残差约 2.64 µA，SW 上升穿越 109 次。指标使用原始采样点。JSON 的 `sampled_startup` 约每 5 µs 保留一个点，仅供展示启动趋势。
