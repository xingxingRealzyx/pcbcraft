# 立创 EDA 专业版 V2 器件库归档

PCBCraft 可离线读取专业版 V2 的 `.elibz` 文件，从中选择一个器件，将关联的符号和封装转换为[自有库候选件](parts-library.md)。选择和构建不会改变已启用的器件库。

## 预览、选件和构建

假设输入文件为 `Devices.elibz`。先预览并指定候选件 ID。输入格式可写 `easyeda`，也可让 CLI 按 `.elibz` 后缀识别。只传 `symbol_path`，不要另传封装路径。

```sh
pcb parts import --params '{"format":"easyeda","symbol_path":"Devices.elibz","part_id":"Lab","preview":true}'
```

归档只含一件器件时，命令直接返回预览。多件归档会先返回排序后的 `symbol_names`。选取其中一个值填入 `symbol_name` 再预览。该值是器件显示名，若显示名重复，整份列表改用唯一的器件 ID。

下面以列表中的 `Port A` 为例。单件归档可从两条命令中同时删去 `symbol_name`。核对 `pins`、`pads`、`pin_pad_map`、`notes` 及来源信息，确认没有 `mapping_error` 后，用刚才的 `model_key` 锁定构建输入。

```sh
pcb parts import --params '{"format":"easyeda","symbol_path":"Devices.elibz","symbol_name":"Port A","part_id":"Lab","preview":true}' > preview.json
key="$(python3 -c 'import json; print(json.load(open("preview.json"))["model_key"])')"
pcb parts build --library-id Lab --path Lab.PcbPart \
  --items "[{\"format\":\"easyeda\",\"symbol_path\":\"Devices.elibz\",\"symbol_name\":\"Port A\",\"part_id\":\"Lab\",\"expected_model_key\":\"$key\"}]"
pcb parts build --params '{"library_id":"Lab","path":"Lab.IntLib","items":[{"format":"pcbcraft","part_id":"Lab","path":"Lab.PcbPart"}]}'
```

重新读取生成的[原生单件和集成库](native-library.md)无需原始归档。输出文件须使用新路径，原归档应保留供审核。

## 器件配对和来源记录

[KiCad 的 EasyEDA 格式说明](https://dev-docs.kicad.org/en/import-formats/easyeda/)列出了专业版库归档和 JSON Lines 成员类型。PCBCraft 在内存中读取 `device.json` 中的 `devices` 表，以每个器件的 `attributes.Symbol` 和 `attributes.Footprint` 分别寻找同标识的 `.esym` 和 `.efoo`。若同时存在嵌套 UUID、符号表或封装表，引用必须一致。成员顺序不影响选择。多个器件可以共享同一个符号。

只有归档完全没有 `device.json` 且恰好各有一份符号与封装时，预览才允许暂时组合并提示人工复核。清单损坏、引用冲突、成员缺失和多种可能组合都会停止导入。符号到焊盘的电气映射仍须通过[专业版器件导入检查](easyeda-library.md)。

首次预览的 `origin.facets.symbol` 和 `origin.facets.land` 各自记录以下信息。

| 项目 | 内容 |
| --- | --- |
| `source_file`、`source_sha256` | 原始归档文件名和整个归档的 SHA-256 |
| `member_path`、`member_sha256` | 选中的包内路径、解压后原始字节的 SHA-256 |
| `device_id` | 使用清单配对时的器件 ID |
| `sha256` | 转换后对应原生资源的 SHA-256 |

从原生文件再次建库时，`manifest.part.origin.previous` 保留最初的来源记录。整个归档或选件变化时，需要重新预览。

## 范围与限制

- 支持单卷 ZIP32 的存储和 Deflate 压缩。归档及单个成员分别最多 32 MiB，目录最多 4096 项，所有成员声明的展开大小合计最多 128 MiB，`device.json` 最多 8 MiB。
- 仅在内存里展开清单和选中的两个模型。不会依据归档路径在磁盘上写文件，也不会访问清单中的网络链接。拒绝路径跳转、重复成员、符号链接、加密、压缩数据重叠、选中成员的长度或 CRC 不一致等情况。
- 支持专业版 V2 的单单元符号和可表达的焊盘几何。`.epro` 工程、`.elibz2`、偏心孔和独立钢网图形不在此流程的支持范围内。归档中的三维引用、装配图、供应商参数和仿真模型不会自动转换。

在公开项目 [TetherIA/aero-hand-open 的四份 V2 样本](https://github.com/TetherIA/aero-hand-open/tree/7bb2f23485a7d440960c21046da642de132b7745/hardware/PCB/Components)上，100 µF 电容和 MMBT2907A 完成了归档预览、单件构建和原生集成库回读，转换后的符号与封装资源逐字节一致。XT30PW-M 的偏心孔和保险丝的独立钢网图形被拒绝。这些样本用于检验格式兼容性，仍需依据原厂资料核对器件。
