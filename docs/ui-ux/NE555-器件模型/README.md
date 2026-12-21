# PCBCraft 器件模型样例

`component.json` 是器件 `timingparts.ne555` 的 `r1` 版本。它引用同一目录下的工程资源。所有命令使用 Python 3 标准库，结果写到标准输出，格式为 JSON。

| 模型键 | 资源 | 可查询内容 |
| --- | --- | --- |
| `symbol` | `resources/NE555.symbol.json` | 符号几何、引脚编号、名称和电气类型 |
| `land` | `resources/SOIC-8.land.json` | 2D 封装几何、8 个焊盘、引脚到焊盘的映射 |
| `body` | `resources/SOIC-8.step` | 3D 实体、长度单位、安装面、原点与朝向 |
| `time` | `resources/NE555-transient.csv` | 单稳态条件下 TRIG 和 OUT 随时间变化的示例采样 |
| `freq` | `resources/NE555-zout.csv` | 高电平工作点下的输出阻抗幅值和相位示例采样 |

## 读取与检查

在本目录执行以下命令。

```sh
python3 verify.py component.json
python3 read_model.py
python3 read_model.py --facet land
python3 read_model.py --facet time --at 0.75
python3 read_model.py --facet freq --at 1000000
```

查询坐标的单位由各属性的 `axis.unit` 给出，此例中分别为 ms 和 Hz。读取 `sample.actual` 和 `sample.match` 可区分精确命中和最近采样点。遇到瞬态跳变时，`ordered_values` 保留同一时刻两侧的记录。越界查询返回结构化错误。

`verify.py` 检查字段结构、资源摘要和跨属性引用。诊断包含可定位的 `code` 与 `path`。校验完整时退出码为 0，模型存在诊断时为 1，输入读取失败时为 2。`read_model.py` 查询成功时退出码为 0，查询失败时为 2。

## 示例适用范围

两条曲线的 `data_class` 均为 `illustrative`。时间数据来自理想单稳态模型，频率数据来自输出高电平时设定的串联 R-L 等效模型。使用采样值时一并读取 `test_setup`、`conditions`、`domain_range` 和 `applicability`。3D 外形用于核对安装基准，尺寸为示例值。`complete` 表示五项资源与约束通过该样例校验器的检查。

`component.schema.json` 定义器件清单格式，`symbol.schema.json` 和 `land.schema.json` 分别定义两类几何资源。`source.design_document` 记录设计原型中的上游库名，实际可读取的文件由 `source.path` 指定。
