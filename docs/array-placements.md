# 阵列贴装导出

[FigCraft 第 23 页](ui-ux/PCBCraft-Array.figcraft) · [预览](ui-ux/PCBCraft-Array.png) · [ArrayCraft](https://github.com/xingxingRealzyx/arraycraft)

导出基于当前原生 PCB，不改动板图。源数据是同一料号的封装原点、装配面和旋转角。ArrayCraft 用匹配的麦克风模型计算声孔位置和声轴，再按录音通道映射阵元。

## 操作

1. 在「设计 → 叠层管理」核对板厚。打开「设计 → 器件来源」，选择阵元位号。核对库料号、制造商料号、型号和封装。
2. 点击「导出阵列贴装」，选择新的 JSON 文件。导出包含该库料号的所有已装配封装，DNP 位号单列。导出不会推断器件是否为麦克风。
3. 在 ArrayCraft 的「阵元模型」导入同一版本的 `craft.microphone/1` 快照。点「从 PCB 导入」，选择贴装文件。核对器件身份、装配面、声孔、朝向与 WAV 顺序后再应用。位置变化后重新导出。
4. 用已知方向的多通道录音复核设备连接和阵列坐标系。封装原点与贴片机吸取中心可能不同。实际声孔、外壳开口与声学通道仍需机械复核。

## 无头导出

```sh
pcb board array-placements --open Array.PcbDoc --part-id "$PART_ID" --result Board.json
```

`$PART_ID` 是经自有库核对的料号，位号可用 `pcb parts audit --open Array.PcbDoc` 查询。自动化可调用 `board.array_placements` 并传入 `part_id` 与 `expected_revision`。连接已打开工程时可用 `--attach` 读取未保存的板图。

结果格式为 `pcbcraft.array-placements/1`。板图摘要计算自当前原生文档的 data 内容，修订号单独提供。

| 字段 | 约定 |
| --- | --- |
| `board_sha256`、`revision`、`thickness_nm` | 板图内容 SHA-256、修订号、显式板厚，单位 nm |
| `part_id`、`mpn`、`library_sha256`、`library_revision` | 库料号、制造商料号、库文件摘要、发布版本。未发布的隔离测试库版本为 null |
| `placements` | 按位号排序，每项有 `reference`、`model_key`、`origin_nm`、`side`、`rotation_deg` |
| `dnp` | 同一料号的未装配位号，不占用 WAV 声道 |

`origin_nm` 为原生板图 XY 坐标。顶面为 `top`，底面为 `bottom`。采用三维装配的旋转约定，底面先绕封装局部 X 轴旋转 180°，再按 `rotation_deg` 绕 +Z 逆时针转动。角度归一到 [0, 360)。ArrayCraft 以板顶面为 Z = 0，板底面为负板厚。不得在导出前叠加声孔偏移、三维显示补偿或吸取中心校正。

未绑定而无法判定料号、重复位号、未明确板厚、所选器件焊盘被修改、型号缺失或模型不一致时会中止。封装和安装状态经核对不代表已经取得声学模型。正式项目需要与库发布版匹配且已复核的麦克风快照。

## 跨软件回归

在相邻目录检出两个仓库后，使用支持 `pcb-check` 的 ArrayCraft 0.4.0 或更高版本，从 PCBCraft 根目录运行以下命令。

```sh
cargo build --locked -p pcb-cli --features library-sandbox
cargo build --release --locked --manifest-path ../arraycraft/Cargo.toml
python3 tools/check_arraycraft.py
```

[测试脚本](../tools/check_arraycraft.py)在隔离临时目录建库、放置 7 颗合成器件、转板、设置双面装配和旋转，并排除 MIC7。导出后核对每个声孔、声轴和固件头文件内的通道顺序。采用独立计算的声孔位置生成 37° 六声道平面波，将工程指向改为 −91° 后分别用 SRP-PHAT、MVDR 和 MUSIC 检查单源定位误差是否在 1° 以内。再以 37° 为目标验证 MVDR 单声道输出的帧数、采样率和削波计数。正式库和用户工程保持不变。

需要保留可重放的合成样例时，运行 `python3 tools/check_arraycraft.py --demo target/PCB-6Mic-Demo`。输出目录须为新目录。用 ArrayCraft 打开 `6Mic.arraycraft`，在「录音验证」选择 `37deg.wav`。目录同时保留输入模型、贴装快照、通道表、分析和定位报告、两份方位谱、两种单声道波束音频与固件头文件。

样例中的 `Capture.json` 来自合成采集端的独立声道表。可在样例目录中核对工程、板图、麦克风快照与采集配置，再对同一份工程做定位。

```sh
arraycraft pcb-check 6Mic.arraycraft Board.json Test-Mic.json Capture.json
arraycraft locate 6Mic.arraycraft 37deg.wav --check-pcb Board.json Test-Mic.json Capture.json
```

实际使用时从当前板图重新导出贴装快照，从录音设备取得声道顺序和采样率。旧板图摘要或接错声道时，检查会在生成固件头文件或波束音频前中止。仅凭 WAV 文件无法识别实物接线，直接从待检工程复制声道顺序也无法发现接线错误。

该测试只验证合成声场下的几何、声道和处理链路。高频可能出现空间混叠，请留意报告中的警告。声孔遮挡、箱体反射和麦克风器差仍需实测。
