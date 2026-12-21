# PCBCraft 原生单件与集成库

`.PcbPart` 保存一个完整器件，方便单独评审、归档和交换。`.IntLib` 按唯一的 `part_id` 组织一个或多个器件。两种文件都是带版本标记的 PCBCraft JSON。

正式版的放置和绑定只从已同步的自有库读取。生成候选文件、从中选件、导入预览都不会改动当前库或板图，也不会向远端发布。正式库尚未发布时，可以先离线准备候选文件。

## 离线建立候选件

在空目录执行下面四条命令。示例用通用 0603 电阻模板建立一个待审器件，预览符号与封装，编入候选库，再按 ID 选回单件。

```sh
pcb parts build --params '{"library_id":"Lab","path":"R-Lab.PcbPart","items":[{"part_id":"R-Lab","template_id":"R_0603"}]}'
pcb parts import --params '{"format":"pcbcraft","part_id":"R-Lab","path":"R-Lab.PcbPart","preview":true}'
pcb parts build --params '{"library_id":"Lab","path":"Lab.IntLib","items":[{"format":"pcbcraft","part_id":"R-Lab","path":"R-Lab.PcbPart"}]}'
pcb parts build --params '{"library_id":"Review","path":"Review.PcbPart","items":[{"format":"pcbcraft","part_id":"R-Lab","path":"Lab.IntLib"}]}'
```

- `parts.build` 输出 `.PcbPart` 时，`items` 必须恰好包含一件。输出 `.IntLib` 时，每一项都要有唯一的 `part_id`。目标文件必须尚不存在。
- 选择原生来源时，`format` 固定为 `pcbcraft`，`part_id` 必须与 `bundle.manifest.id` 完全一致。不会按名称猜测器件、自动选择第一件或重建引脚映射。
- 预览返回 `model_key`。自动化时可把这个值填入对应的 `items[].expected_model_key`。若预览后文件字节、文件名或模型发生变化，构建会停止。
- `installed: false` 表示只生成了候选件或候选库。请保留原厂资料、几何依据和复核记录，经自有库的发布流程后再同步到设计环境。

## 导出已发布的器件

先用 `pcb parts list` 查本机已同步库的器件 ID。假设库中已有 `R-Lab`，可执行以下命令。

```sh
pcb parts inspect --params '{"part_id":"R-Lab"}'
pcb parts export --params '{"part_id":"R-Lab","path":"Published-R.PcbPart"}'
```

`parts.export` 可附带上一步返回的 `expected_model_key` 来锁定导出版本。命令导出库中原始器件包，保留资源原文、属性、原始来源和所有映射。位号、板上坐标、用户修改的实例值以及工程绑定信息都不写入单件文件。写入采用原子新建，重复导出到同一路径会失败。

## 文件结构与校验

`.PcbPart` 的顶层只含三个字段。

| 字段 | 含义 |
| --- | --- |
| `format` | 固定为 `pcbcraft.part/1` |
| `bundle` | 与原生 `.IntLib` 的一条未绑定 `bundles[]` 记录结构相同，包含 `manifest` 和 `resources` |
| `bundle_sha256` | PCBCraft 对 `bundle` 的紧凑 JSON 序列化计算的 SHA-256，与导出命令另行返回的整文件 `sha256` 分开 |

资源存为 UTF-8 文本，键为包内相对路径。每个就绪模型的 `source` 声明路径、格式、来源和资源原文的 SHA-256。导入不会追寻原始工程目录、外部模型路径或下载链接。缺文件、摘要不符、目录跳转和未引用的资源都会使导入失败。

| 模型 | 可用条件 |
| --- | --- |
| `symbol` | 必须提供原理图符号、边界、引脚坐标和电气类型 |
| `land` | 必须提供封装、焊盘、1 脚定位和完整引脚映射。同一逻辑引脚可对应多个物理焊盘 |
| `body` | 可选。提供时检查 STEP 格式特征、计量单位及与封装的配准信息 |
| `time`、`freq` | 可选。提供时检查 CSV 数据、采样范围、工况和引脚引用 |

原生符号与封装的几何按毫米填写，导入时检查转换到整数纳米后尺寸仍有效。焊盘的 `solder_mask_margin` 和 `solder_paste_margin` 是每边增减的有符号整数纳米值，宽、高分别加上两倍余量后均须大于零并在 CAM 输出范围内。可选模型缺失会保留缺失状态，通用模板不会自动获得三维模型或仿真曲线。资源检查无法代替原厂引脚、封装尺寸、装配方向和仿真工况复核。

封装资源可在 `pads` 同级提供 `paste_apertures`。每个开窗用 `layer` 指定 `F.Paste` 或 `B.Paste`，用 `points_nm` 按轮廓顺序列出封装局部顶视坐标，单位为整数纳米，Y 向上。末边自动闭合，末尾无需重复起点。以下片段在一个焊盘上方留出两块开窗，焊盘自身应设置 `"paste": false` 以关闭整块自动开窗。

```json
{
  "paste_apertures": [
    {"layer":"F.Paste","points_nm":[[-900000,-400000],[-100000,-400000],[-100000,400000],[-900000,400000]]},
    {"layer":"F.Paste","points_nm":[[100000,-400000],[900000,-400000],[900000,400000],[100000,400000]]}
  ]
}
```

单个开窗支持 3 至 1024 个顶点，坐标范围为 ±2 m。每封装最多 4096 个开窗、合计 32768 个顶点。自交、折返、零面积、重复点和未知字段会阻止导入。含独立钢网的库与板图应使用支持该字段的版本打开、出图，旧版可能忽略这些开窗。

## 来源与复核

原生文件导入会更新 `manifest.part.origin`，其中 `kind` 为 `native`，`format` 为 `pcbcraft`。每个就绪模型的 `inputs` 记录本次读取的文件名和完整文件摘要。导入 `.IntLib` 时记录整库文件的摘要。若存在最初的模板或外部来源声明，`previous` 保留这份记录。多次往返只刷新本次导入记录，资源文本和模型映射保持原样。

声明来自内置模板的记录须与当前模板及来源基线逐项一致。工程的 `integrated_source` 绑定由放置流程生成。外部文件携带这类绑定或声称已审核会被拒绝。文件指纹只能标识内容，历史来源说明仍需独立核对。
