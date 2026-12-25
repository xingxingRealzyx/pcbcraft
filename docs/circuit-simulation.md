# 原理图电路仿真

打开原生 `.SchDoc`，从「设计 → 原理图电路仿真」或 `pcb sheet simulate` 分析一张图或一组器件。PCBCraft 从原理图提取连接，核对[自有器件库](parts-library.md)的标称值、已复核模型与引脚映射，再调用本机 [CircuitCraft](https://github.com/xingxingRealzyx/circuitcraft) 求解。若要评估已布线 PCB 的压降、信号和温升，请用[板级仿真](simulation.md)。

## 桌面操作

1. 选中要分析的器件，打开仿真面板，点「从选区填入」。也可输入逗号分隔的位号，留空会检查整张图。
2. 选激励网络和参考地，按需设置一路独立的辅助直流供电。交流模式可同时填写激励的直流偏置和小信号幅值。噪声模式选一个非接地电压探针，其他模式至少选一个电压或电流探针。桌面瞬态时间用毫秒，CLI 用秒。
3. 点「检查电路」，展开「电路网表与边界」。有 SPICE 模型时核对来源、复核信息、引脚和网络顺序。即使直接运行全图，遇到 SPICE 模型也会停在检查页。局部试算会省去范围外的器件。核对其负载确实可以忽略后，勾选「我已核对未建模的端点，按开路试算」。
4. 点「运行仿真」。拖动游标读取同一采样点的电压和电流，点探针名称可回到原理图定位。交流分析可切换幅值和相位。「导出 CSV」保存全部采样，交流结果分实部和虚部两列。

## 模型覆盖与实板工程复核

「检查器件模型」使用当前位号范围。选择一项可返回原理图定位。无头模式运行 `pcb sheet model-coverage --open "$sheet" --references '["R7","C25","U3","L4"]'`。省略位号检查全图。只读检查复用仿真预检的器件、引脚与库校验，结果中不含子电路正文。重复位号或不存在的位号会导致请求失败。

| 状态 | 下一步 |
| --- | --- |
| `nominal` | 检查 R、L、C 或 0 Ω 跳线标称值和两端网络 |
| `spice` | 顺序核对模型端口、符号引脚、实际网络和模型适用范围 |
| `review` | 依照原因核对器件来源、模型、引脚或网络 |
| `dnp` | 确认当前装配方案省略该位号 |

覆盖统计与求解成功、工况达标是三个独立结论。模型检查不分析偏置、收敛、时序和承载能力。绑定器件或切换变体后重新检查。

[实板工程回归](../tools/check_power_branch.py)仅适用于下文的 AIR 31 版本及匹配的自有库。使用隔离目录、原图副本和仅供测试的 CLI。原图、器件库和厂商模型均不随本仓库分发。若需复核供应商模型，可由使用者从 [TI 产品页](https://www.ti.com/product/TPS62162)取得 SLVM430B 中的 TPS62162_TRANS.lib。

```sh
cargo build --locked -p pcb-cli --features library-sandbox
python3 tools/check_power_branch.py --sheet "$sheet" --library "$library_root" \
  --ti-model "$ti_lib" --result "$work/air31-check.json"
```

可省略 `--ti-model`。脚本校验库摘要，在内存中重新绑定 U3、L4、R7、C25，逐网比较前后结果。另取 501 点，将 RESET 电压与 R7 电流同线性上升激励下的解析解比较。检查过程成功时仍须分别读取 `reset_rc.status` 和 `power_stage.status`。

本地复验的 AIR 31 工程共有 96 个网络，绑定后均保持不变。复位 RC 单独试算在 50 ms 得到 3.277653 V 和 −2.234672 µA。外部 RESET 负载按开路处理。U3 缺少已复核的电路模型。可选诊断按 [TPS62162 数据手册第 4 页](https://www.ti.com/lit/ds/symlink/tps62162.pdf)的端子名称核对原理图，并从厂商模型读出 9 个端口。该文件有 51 个子电路，CircuitCraft 0.6.0 在第 47 行拒绝含参数调用。工作台也在第 47 行标记带参数调用。降压级保持 HOLD。[独立启动验证](tps62162-reference.md)另以 ngspice 在 5 V 输入、33 Ω 理想负载下运行该厂商模型。该项结果不改变原生模型状态。

## 外部模型预检

在「原理图电路仿真 → 模型覆盖 → 外部模型预检」选择器件、可选的子电路入口和 UTF-8 模型文件。默认核对首个子电路。更改位号或入口后重新选择文件。下列 CLI 操作保留原始换行，以便核对 SHA-256。只通过标准输入传入模型文本，避免长参数和终端历史保留模型内容。

```sh
python3 - "$sheet" "$ti_lib" <<'PYMODEL' | pcb design --batch --fail-fast
import json, pathlib, sys
def send(method, **params):
    print(json.dumps(dict(method=method, params=params)))
send("document.open", path=str(pathlib.Path(sys.argv[1]).resolve()))
send("sheet.model_preflight", reference="U3", entry_point="TPS62162_TRANS",
     source=pathlib.Path(sys.argv[2]).read_bytes().decode("utf-8"))
PYMODEL
```

方法只检查传入文本，最大 2 MiB。端口按符号引脚名称或编号唯一对应，忽略 ASCII 大小写。C40256 的 ETPAD 可匹配 EP 9。名称重复或同一引脚对应多个端口时，保留未匹配状态。端口和网络供人工核对，入库仍需审核完整的有序端口声明。

- `pins_matched` 表示端口和所有符号脚一一对应。
- `structural_support` 检查声明、有效调用、端口数和展开边界。诊断 `issue.line` 指向原始文件的逻辑语句起始行，包含空行和注释。元件参数、收敛和工况仍须单独检查。
- `reviewed`、`simulated` 固定为假。预检不把模型写入图纸、库或仿真网表。

## 准备本机引擎

[噪声分析](#噪声分析)在预检时始终调用本机 CircuitCraft，要求 0.6.0 或更高版本。其他单次标称 RLC 电路在 256 个未知量以内可由 PCBCraft 独立预检。超过 256 个未知量时需要 CircuitCraft 0.5.0 或更高版本，预检会调用 `circuitcraft check -`。含 SPICE 子电路时也会调用 `check -`（自 0.2.0 起提供），展开模型并验证语法、未知量和采样预算。[参数研究](#参数研究)使用自 0.3.0 起提供的批量接口。

预检成功仍可能在实际求解时遇到浮空节点、奇异矩阵或不收敛。运行单次仿真时，PCBCraft 把网表送入 `circuitcraft solve -`，原理图和请求参数都不能指定可执行文件。已在本机核对过的器件库可以离线使用。

按以下顺序查找引擎。

1. 环境变量 `CIRCUITCRAFT_BIN` 指定的可执行文件，必须用绝对路径。设置有误时直接报错。
2. 当前应用或 CLI 可执行文件同目录的 `circuitcraft`，Windows 下为 `circuitcraft.exe`。
3. 从编译时 PCBCraft 仓库的 `target` 目录运行时，尝试同级仓库的 `circuitcraft/target/release/circuitcraft`。
4. 系统 `PATH` 中的绝对目录。

若两个仓库并排检出，可在 PCBCraft 根目录用以下命令构建并验证。桌面版也要在启动时继承相应环境变量。

```sh
cargo build --locked --release -p pcb-cli --bin pcb
cargo build --locked --release --manifest-path ../circuitcraft/Cargo.toml
export CIRCUITCRAFT_BIN="$(cd ../circuitcraft/target/release && pwd)/circuitcraft"
export PATH="$PWD/target/release:$PATH"
"$CIRCUITCRAFT_BIN" --version
pcb sheet simulate --help
```

macOS 上完成前端依赖安装并构建 CircuitCraft 后，可在 PCBCraft 根目录运行 `tools/bundle_circuitcraft.sh`。它会在打包时单独加入求解器并验签，生成的 `target/release/bundle/macos/PCBCraft.app` 可从 Finder 启动。常规桌面构建仍可独立进行。

## 实例 · AIR 31 的复位支路

在 ESP32-S31 AIR 31 原理图的 66 个器件中，选取 R7 和 C25。R7 为 10 kΩ 上拉电阻，C25 为 1 µF 对地电容，标称时间常数为 10 ms。这次要看 3V3 在 0.1 ms 内从零升至 3.3 V 时，RESET 如何充电。

以下命令需要对应的原理图和匹配的自有库。把 `sheet` 改成实际文件路径，在同一终端分两步执行。没有这张图时可用下文的[独立回归](#独立回归)生成测试电路。

### 第一步 · 预检并核对边界

```sh
sheet='AIR 31.SchDoc'
work=$(mktemp -d)
simulate_air31() {
  pcb sheet simulate --open "$sheet" \
    --references '["R7","C25"]' --drive 3V3 --ground GND \
    --analysis '{"kind":"tran","voltage_v":3.3,"rise_s":0.0001,"step_s":0.00001,"stop_s":0.05}' \
    --probes '{"voltage":"RESET","current":"R7"}' "$@"
}
simulate_air31 --result "$work/check.json"
python3 -m json.tool "$work/check.json"
```

`sheet.simulate` 默认 `preview=true`。先看 `erc_warnings`、`components`、`nodes` 和 `deck`，再按 `boundary` 逐项检查未选器件接到内部网络的端点。此列表跳过激励和参考地。示例应得到以下连接。

| 器件 | 连接 | 本次处理 |
| --- | --- | --- |
| R7 · C25744 | 1 接 RESET，2 接 3V3 | 10 kΩ |
| C25 · C52923 | 1 接 RESET，2 接 GND | 1 µF |
| J1.3 | RESET | 假设未接外部设备 |
| SW1.4 | RESET | 假设按键松开 |
| U1.4 · CHIP_PU | RESET | 忽略芯片输入负载 |

若外部设备或输入负载会影响结果，应先修正模型范围。即便 `boundary` 为空，只要 `partial=true`，运行时就要带上刚核对过的 `fingerprint`。省略 `references` 或传空数组会选中全图，所有器件都要有受支持的模型。

### 第二步 · 运行并读取探针

确认假设适用后，用同一份参数和预检指纹运行。变更原理图、器件库、探针或分析条件后，旧指纹会失效。重新预检时请使用新的输出文件名，`--result` 只写新文件。

```sh
fingerprint=$(python3 - "$work/check.json" <<'PY'
import json
import sys
with open(sys.argv[1], encoding="utf-8") as f:
    print(json.load(f)["fingerprint"])
PY
)
simulate_air31 --preview false --expected-fingerprint "$fingerprint" \
  --result "$work/trace.json"
python3 - "$work/trace.json" <<'PY'
import json
import sys
with open(sys.argv[1], encoding="utf-8") as f:
    result = json.load(f)["result"]
print(len(result["axis"]), "samples")
for i in (1000, -1):
    print(result["axis"][i], "s", result["voltage"][i], "V", result["current"][i] * 1e6, "µA")
PY
```

用 CircuitCraft 0.2.0 和自有库版本 `fd3ae96d9c74` 运行，共得到 5,001 个采样点。两处读数如下。

| 时间 | RESET 对 GND | R7 电流 |
| --- | ---: | ---: |
| 10 ms | 2.07991 V | −122.009 µA |
| 50 ms | 3.27765 V | −2.235 µA |

电压探针填原理图网络名，电流探针填位号，标称 RLC 正方向从引脚 1 指向引脚 2。这里 R7 充电电流从 3V3 流向 RESET，方向为 2 到 1，读数为负。可从 `components[].pins` 核对方向，用 `branch` 对照求解器网表里的名称。本例只验证理想 RC 充电曲线，判断芯片能否正常复位还需要输入阈值、漏电和上电时序等资料。

## 噪声分析

在[原理图仿真面板](ui-ux/PCBCraft-CircuitNoise.png)中选择「噪声」，填写激励、参考地、输出电压探针、直流偏置、频带和每十倍频程的点数。对于放大器，先用工作点分析确认偏置和供电，再用相同工况计算噪声。该模式目前只测一个对地输出电压，暂不支持电流探针或参数研究。

例如要估算 20 Hz 至 22.05 kHz 内 RC 支路的热噪声，可在上例的 `sheet` 和 `work` 环境中执行下列预检。确认省略负载和原理图边界后，使用这次返回的指纹运行。

```sh
simulate_noise() {
  pcb sheet simulate --open "$sheet" \
    --references '["R7","C25"]' --drive 3V3 --ground GND \
    --analysis '{"kind":"noise","bias_v":3.3,"start_hz":20,"stop_hz":22050,"points_per_decade":100}' \
    --probes '{"voltage":"RESET"}' "$@"
}
simulate_noise --result "$work/noise-check.json"
python3 -m json.tool "$work/noise-check.json"
```

```sh
fingerprint=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["fingerprint"])' < "$work/noise-check.json")
simulate_noise --preview false --expected-fingerprint "$fingerprint" \
  --result "$work/noise.json"
python3 - "$work/noise.json" <<'PY'
import json
import sys
with open(sys.argv[1], encoding="utf-8") as stream:
    result = json.load(stream)["result"]
print(result["output_rms_v"], result["input_rms"], result["warnings"])
for item in result["contributions"][:8]:
    print(item["reference"], item["mechanism"], item["output_rms_v"])
PY
```

PCBCraft 将激励映射为独立电压源 `VDRIVE`，直流偏置 `bias_v` 默认 0 V，计算增益时用 1 V 小信号归一化。辅助直流供电的交流分量为零。输出探针使用网表中分配的节点名。频带覆盖两个端点，末端不足一个常规间隔时也会补上终止频率。

| `result` 字段 | 读数 |
| --- | --- |
| `axis`、`gain` | 频率 Hz 和每点电压增益幅值 V/V |
| `output_v_per_sqrt_hz`、`input_per_sqrt_hz` | 单边输出、输入等效电压噪声密度，单位 V/√Hz |
| `output_rms_v`、`input_rms` | 全频带输出、输入等效噪声有效值，单位 V |
| `contributions` | 按输出有效值降序，含原理图位号 `reference`、展开后的器件名 `element`、机制 `mechanism` 和 `output_rms_v` |
| `warnings` | 可能同时出现多条模型和频带提示 |

模型把各噪声源视为相互独立。每个源的功率谱按频带积分，输出总有效值等于各贡献有效值的平方和开方。贡献占比是各项均方值占总均方值的比例。输入等效量在每个频率按增益折算后积分。点位过稀可能漏掉窄带峰值，应加密采样复核。桌面「噪声频谱」可切换输出和输入等效曲线。点贡献位号回到原理图定位，使用「贡献 CSV」导出完整列表。

- `zero_gain` 表示存在增益幅值不大于 1e−15 的频点。对应的输入等效密度和全频带 `input_rms` 为 `null`，输出读数仍可用。
- `single_point` 表示起止频率相同，积分带宽为零。此时应读取噪声密度。
- `opamp_noise_unspecified` 表示缺少运放自身噪声参数，`opamp_saturated` 提醒检查限幅及偏置，`mos_triode_approximation` 表示 MOS 线性区使用了近似噪声模型。

电阻热噪声按 27 °C 计算。半导体散粒噪声、MOS 沟道热噪声及闪烁噪声取决于工作点和模型，闪烁噪声需要相应参数。理想电源不会自动加入实际电源的本底噪声。输出为零时需核对模型，缺失噪声参数可能低估实际噪声。

## 参数研究

使用 CircuitCraft 0.3.0 或更高版本。在「工况与探针」里设好基础分析，切换到「参数研究」后检查电路。只有所选范围内已核对标称值的非零 R、L、C 可以调整。0 Ω 跳线、未装配器件、SPICE 子电路及其内部元件不在可选范围内。带模型的电路仍可改变外部 RLC，再测量模型端口电流。器件值仅在内存中的独立试算里变化，不修改器件库或原理图。

1. 选择研究方式、器件、容差、探针和测量值。容差用百分数，需大于 0 且小于 100。需要判断时再填写下限或上限，单位为 V 或 A。
2. 点「检查电路」，核对每个器件的标称值、范围、运行次数、每组采样点及局部边界。切换器件范围会清空原研究。修改工况、模型、容差、随机种子、顺序或限值后须重新检查。
3. 点「运行仿真」，在「研究结果」查看样本、统计值和合格情况，切到「标称波形」可查独立标称解的全部采样点。用「样本 CSV」导出每组器件值、测量值及判定，用「标称 CSV」导出基准波形。未设限时样本 CSV 的 pass 列留空。

| 方法 | 接口参数 | 取值 |
| --- | --- | --- |
| 线性扫描 | `kind=sweep`，`points` 为 2 至 1001 | 单个器件在标称值 ± 容差内等距扫描，包含两个端点 |
| 容差角点 | `kind=corners` | 对 1 至 8 个器件枚举 2ⁿ 组端点组合。第一列变化最快 |
| 蒙特卡洛 | `kind=monte_carlo`，`samples` 为 2 至 4096，`seed` 为 0 至 4294967295 的整数 | 对 1 至 32 个器件按各自容差独立均匀抽样。相同输入、器件顺序与种子可复算 |

每个器件须用原理图位号 `reference` 和容差 `tolerance_pct` 指定。只填写该方法支持的参数。研究探针 `probe` 为已启用的 `voltage` 或 `current`，`measure` 为末点 `last`、最小值 `min` 或最大值 `max`。交流取复数幅值，其余保留正负号。上下限 `lower`、`upper` 包含端点，只作用于所选测量值。瞬态最值只检查输出点，短时峰值需要加密复核。

### AIR 31 复位支路容差演示

沿用上面的 `simulate_air31` 函数和工作目录。也可以直接下载[完整请求](examples/air31-study.json)用 `pcb sheet simulate --open "$sheet" --params @docs/examples/air31-study.json` 预检。

```sh
study='{"kind":"monte_carlo","parts":[{"reference":"R7","tolerance_pct":5},{"reference":"C25","tolerance_pct":20}],"samples":64,"seed":42,"probe":"voltage","measure":"last","lower":3.25,"upper":3.3}'
simulate_air31 --study "$study" --result "$work/study-check.json"
python3 -m json.tool "$work/study-check.json"
```

确认器件、所选测量、运行次数、边界和输入条件后，使用同一份配置和新指纹。

```sh
fingerprint=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["fingerprint"])' "$work/study-check.json")
simulate_air31 --study "$study" --preview false --expected-fingerprint "$fingerprint" \
  --result "$work/study.json"
python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["study_result"]["summary"])' "$work/study.json"
```

以下是同一支路在 50 ms 时的输出，激励在 0.1 ms 内升至 3.3 V。R7 取 ±5%，C25 取 ±20%，示例判定范围为 3.25 至 3.30 V。容差和判据均为测试输入，未引用器件规格。额外标称解为 3.277653 V。

| 方法 | 最小值 | 最大值 | 区间内 |
| --- | ---: | ---: | ---: |
| 只扫 R7，C25 保持标称 | 3.271653 V | 3.282819 V | 11 / 11 |
| 两器件角点 | 3.237361 V | 3.295385 V | 3 / 4 |
| 两器件蒙特卡洛，种子 42 | 3.241766 V | 3.294362 V | 59 / 64 |

R7 为 10.5 kΩ 且 C25 为 1.2 µF 时得到最低角点电压。该例没有纳入芯片输入负载、按键和外部设备。角点不能保证非单调响应的全局极值，样本通过比例也无法代表量产良率。

### 预检与结果格式

所有研究均先执行 `check-study`。报告中的 `study` 保留原位号，`study_runs` 为组数，`study_samples` 为每组输出点数。指纹包含 `study_version`、实际传给求解器的请求摘要 `study_sha256` 和电路条件。即使计算全图也必须传 `expected_fingerprint`。正式计算执行 `study`，保留 `result` 中的标称波形，另返回 `study_result`。

- `nominal` 为标称测量值，`unit` 为单位。每行 `rows[].values_si` 按 `study.parts` 顺序列出器件值，单位分别为 Ω、H、F。`value` 是本组测量值，`pass` 为本组判定。
- `summary` 包含最小值、最大值、均值、总体标准差、线性插值分位数 P05、P50、P95 和合格数 `passed`。未设限时 `pass` 和 `passed` 均为 null。统计不含额外标称解。
- 每组仍受单次采样预算约束。计入标称解后，整批最多 200 万个输出点、3200 万个节点与支路采样值，瞬态内部最多 400 万次试步。预检不保证收敛，求解超时或任一组失败时整批报告无效。可缩小电路、减少样本或调整输出步长。

## 分析参数与结果

`--analysis` 接受 JSON。下表给出各模式的分析参数。每次变更后重新检查电路。

| 分析 | 参数 | `result.axis` |
| --- | --- | --- |
| 直流工作点 | `{"kind":"op","voltage_v":3.3}` | 单点 `[0]` |
| 直流扫描 | `{"kind":"dc","start_v":3.3,"stop_v":0,"step_v":-0.1}` | 源电压，单位 V，步进方向与扫描方向一致 |
| 交流扫频 | `{"kind":"ac","bias_v":0,"amplitude_v":1,"start_hz":1,"stop_hz":1000,"points_per_decade":10}` | 频率，单位 Hz，按十倍频程采样 |
| 噪声 | `{"kind":"noise","bias_v":0,"start_hz":20,"stop_hz":22050,"points_per_decade":100}` | 频率，单位 Hz，包含起止频率 |
| 瞬态 | `{"kind":"tran","voltage_v":3.3,"rise_s":0.0001,"step_s":0.00001,"stop_s":0.05}` | 时间，单位 s，`step_s` 控制输出间隔 |

瞬态的激励从零伏直流工作点开始，辅助供电维持在设定值，`rise_s=0` 表示理想阶跃。若关心短时峰值，请缩小输出间隔。报告格式为 `pcbcraft.circuit/1`，`basis=nominal` 表示采用标称值。运行后 `result` 增加分析类型 `kind`、引擎版本 `version` 和采样轴。[噪声分析](#噪声分析)使用独立的频谱字段。其他模式提供所选探针的等长数组 `voltage` 和 `current`。单位分别为 V 和 A。交流每点为 `[实部, 虚部]`，直流和瞬态每点为实数。

## 自有器件库与 SPICE 模型

PCBCraft 优先使用标称的 R、L、C 和 0 Ω 跳线。对于其他器件，只有本机指定的自有库复核记录能生成子电路。没有模型时会提示缩小范围或补全器件库。软件不按位号猜测型号，也不会向网络请求或执行未知模型。可用模型以本机库的实际索引和逐件检查为准。

从终端启动 CLI 或桌面可执行文件前，把环境变量 `PCBCRAFT_SPICE_LIBRARY` 设为受信任的自有库根目录绝对路径。桌面进程须继承该变量。仅配置对应本机已启用版本的库。原理图、仿真请求不能另行指定目录、文件或模型文本。

1. 先校验[第 2 版分件发布](parts-library.md#审核和发布)的清单、索引文件摘要和库指纹。`release/manifest.json`、`models/manifest.json` 与当前启用的器件库须使用相同的库修订和库指纹。优先用器件库 SDK 的 `craft-library check ROOT` 验证整个快照。摘要保障一致性，来源与复核身份仍需由库维护者确认。
2. 按正式库的模型规范登记 `models/<part_id>/spice.json`，由维护者独立复核。模型须匹配器件 ID、MPN、修订、符号与封装摘要。模型索引中须有相应记录摘要、复核人和依据。候选记录不能用于仿真。
3. 根据模型分发许可另行取得原始 UTF-8 文件，放到 `spice/<file_sha256>.cir`。同一文件可包含多个并列的 `.subckt` 定义，以无参数的 `X` 实例分级调用，所有定义须从入口可达。允许局部 `.model`、RLC、D、M、Q、E 和 A。禁止外部激励、文件读取、行为表达式、递归、嵌套声明和控制脚本。不同文件的子电路名称不得冲突。展开限制为 32 层和 32768 条语句，最终以求解器检查为准。端口按声明顺序逐一映射到符号引脚，须完整且无重复。宏模型首端串入一个 0 V 测量源，正电流流入首端。
4. 预检和执行均核对源字节与器件。报告中 `basis=spice` 表示含已复核子电路，`components[].spice` 记录模型依据、来源、许可、复核证据、描述文件与网表摘要及端口映射。报告的 `deck` 包含模型正文，转交报告前须核对许可。所有 SPICE 试算都需传回同一份预检的 `expected_fingerprint`。

### 例子 · 带偏置的共源放大级

下面是[隔离测试](../tools/check_circuitcraft.py)中三端 NMOS 的参数。电路以 VDD 供电，IN 作为小信号激励，OUT 接 10 kΩ 上拉。M1 的模型端口 D、G、S 分别映射到符号引脚 3、1、2。DC 1.5 V 偏置下，OUT 为 3.75 V，漏极电流为 125 µA。小信号增益 −5 V/V，10 mV 交流幅度对应 −50 mV 的输出相量。此处使用合成的 LEVEL=1 参数，未计体二极管、寄生电容和频率滚降。

```json
{
  "drive":"IN", "ground":"GND", "supply":{"net":"VDD","voltage_v":5},
  "analysis":{"kind":"ac","bias_v":1.5,"amplitude_v":0.01,"start_hz":1,"stop_hz":1000,"points_per_decade":10},
  "probes":{"voltage":"OUT","current":"M1"}
}
```

`--supply` 接受 JSON 对象，五种分析均可选用，电压相对参考地。辅助供电网络须与激励及地不同，0 Ω 合并后也要不同。交流参数 `bias_v` 默认为 0 V，`amplitude_v` 指小信号幅度。辅助供电的交流分量为零。

## 模型和规模限制

- 标称值仅适用于自有库中引脚为 1 和 2 的两端电阻、电感和电容。选中未绑定、实例值或符号不符、标记不装配的器件会中止预检。0 Ω 跳线合并节点，无法单独测量其电流。
- 每次使用一个激励电压源及至多一路固定辅助供电，最多各选一个电压和电流探针。器件能力以所用模型为准，默认使用标称值，容差需在参数研究中明确填写，未自动加入布线寄生。
- 全图 ERC 错误会阻止局部试算。所选支路须连通激励和参考地。工作点、直流扫描与瞬态还会检查直流通路和理想电感回路。
- CircuitCraft 自 0.5.0 起支持最多 8,192 个未知量。跳线合并、模型展开后，按节点电压（含地）和求解所需的支路电流计数，包括电压源、测量源、电感和电容的电流。总数不超过 256 时使用稠密矩阵，257 至 8,192 个使用稀疏矩阵。
- 调用 0.5.0 或更高版本的引擎后，预检和求解报告的顶层 `matrix.unknowns` 给出未知量总数，`matrix.backend` 为 `dense` 或 `sparse`。本地独立预检与旧版引擎报告省略 `matrix`。此字段不参与电路指纹计算。
- 单次最多 100,000 个采样点，节点与支路合计最多 2,000,000 个采样值。预检计入地、电源、激励折点和终点。网表上限 2 MiB，求解报告上限 128 MiB，引擎预检超时为 10 秒，求解超时为 30 秒。规模超限时缩小范围或减少采样点。

## 独立回归

[无头回归脚本](../tools/check_circuitcraft.py)在临时目录中隔离用户主目录和器件库，构建并安装测试器件，创建 10 kΩ 与 100 nF 的 RC 电路，再接入 LED 测试局部边界。它调用真实 CLI 和求解器，核对四种分析、扫描和角点的全部样本、种子与采样顺序、LED 与 MOS 的供电和偏置、端口映射、复核状态、文件篡改和旧指纹拒绝路径。需使用启用 `library-sandbox` 的测试 CLI。

```sh
cargo build --locked -p pcb-cli --features library-sandbox
cargo build --locked --release --manifest-path ../circuitcraft/Cargo.toml
python3 tools/check_circuitcraft.py
python3 -B tools/check_sparse_circuitcraft.py
python3 -B tools/check_noise_circuitcraft.py
```

[噪声回归](../tools/check_noise_circuitcraft.py)在临时库中核对三组电路各 306 个频点，包括 10 kΩ 和 100 nF 组成的独立 RC 支路、加载合成二极管的 RC 支路及合成共源放大级。独立 RC 支路在 20 Hz 至 22.05 kHz、每十倍频程 100 点时，输出噪声约为 194.81 nV RMS，输入等效噪声约为 1.911 µV RMS。脚本还检查稀疏矩阵下的电阻分压、零增益、单频、旧指纹拒绝和只读性。可传 `--legacy /path/to/circuitcraft-0.5` 复核旧引擎提示。

[稀疏求解回归](../tools/check_sparse_circuitcraft.py)用同一张 RC 原理图选取 256、257 和 258 个未知量的电路，逐频点核对复数电压、电流，并对全图进行容差角点分析。脚本还会用合成 SPICE 模型核对展开后恰好 8,192 个未知量时的电压和测量源电流，以及 8,193 个未知量时的超限提示。可传 `--legacy /path/to/circuitcraft-0.4` 额外验证旧版引擎兼容性。

另一个共源级样例使用支持 `CGSO`、`CGDO`、`CGBO` 的 CircuitCraft，给栅极串入电阻。脚本独立求解节点电流方程，逐点核对 1 MHz 至 10 GHz 的 41 组复数输出电压和漏极电流，覆盖交叠电容造成的相位变化与位移电流。该模型只包含固定交叠电容，不能据此推断器件在高频下的实测响应。

自定义构建目录可传 `--pcb` 和 `--circuitcraft` 指定两个可执行文件。桌面交互见[第 22 页设计稿与验收](ui-ux/Implementation.md#原理图电路仿真)。


若要复跑真实 MOS 界面测试，给脚本传入 `--ui-fixture <新目录>` 后，在 `frontend` 目录运行 `node --test --test-name-pattern "Live synthetic" scripts/circuit-simulation.test.mjs`。设置 `PCBC_CIRCUIT_STAGE` 指向生成的 `Stage.SchDoc`，`PCBCRAFT_SPICE_LIBRARY` 指向同目录的 `Stage` 子目录。测试进程会把合成的分件库复制到临时沙盒。参见[供电与模型 FigCraft 设计稿](ui-ux/PCBCraft-CircuitModels.figcraft)和[界面预览](ui-ux/PCBCraft-CircuitModels.png)。
