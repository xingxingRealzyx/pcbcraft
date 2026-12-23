# 差分对端点路径复核

USB-C 等多焊盘网络的总铜长包含支线。两条网络即使总铜长相同，从芯片到连接器选定触点的路径仍可能相差很大。在差分对的「端点路径复核」中，为每条网络选择起点和终点，再点「复核路径」。若同一个接口有 A、B 两组触点，应分别核对两组结果。

## 用命令行复核

下面以 USB_DP 和 USB_DM 为例。将板文件和焊盘名替换为工程中的实际值。

```sh
board="SwiftF405.PcbDoc"
pcb board pair-path --open "$board" \
  --signal-net USB_DP --from-pad U1-45 --to-pad J1-A6 \
  --negative-net USB_DM --negative-from-pad U1-44 --negative-to-pad J1-A7 \
  --result usb-a.json
pcb board pair-path --open "$board" \
  --signal-net USB_DP --from-pad U1-45 --to-pad J1-B6 \
  --negative-net USB_DM --negative-from-pad U1-44 --negative-to-pad J1-B7 \
  --result usb-b.json
```

原生方法 `board.pair_path` 只读，要求打开原生 PCB。参数 `signal_net`、`from_pad`、`to_pad`、`negative_net`、`negative_from_pad`、`negative_to_pad` 均为非空字符串。两条网络必须不同。每个端点使用焊盘 ID 或所在网络内唯一的焊盘名。同名焊盘用 ID 区分。连接桌面会话时，可同时提交 `document_id` 和 `expected_revision`。修订号过期时请求会失败，调用方应对照结果的文档 ID 和修订号再使用结果。

## 读数与判定

`positive` 和 `negative` 按输入顺序返回。每侧包含网络名 `net`、解析后的 `from_pad` 和 `to_pad` 两个 ID，以及显示名 `from_name` 和 `to_name`。

| 字段 | 计算方法 |
| --- | --- |
| `planar_nm` | 主路径在各铜层上的走线中心线长度。焊盘接点与等势连接不额外计长。 |
| `via_nm`、`via_count` | 沿主路径实际穿过的镀孔深度之和与孔数。穿过同一孔的多个层间区段只算一次。 |
| `length_nm` | 主路径总长，等于平面走线长度加实际孔深。 |
| `branch_nm`、`branch_count` | 主路径之外所有支路总长，以及直接从主路径分出的支路数。远端再分叉只增加长度。未走过的孔筒残段也计入支路。 |
| `delay_ps` | 按板图叠层与线宽分段估算的主路径传播时延，单位为 ps。 |
| `object_ids` | 从起点到终点的图元 ID，按经过顺序去重。若一个图元跨越分叉点，定位会选中整个图元，长度仅计经过的区段。 |

例如四层板从顶层下到深度 0.53 mm 的内层，再沿内层到终点。若通孔总深度为 1.60 mm，主路径计 0.53 mm，剩余 1.07 mm 计入支路。若盲孔刚好终止在该内层，孔筒支路长度为零。

- `length_delta_nm` 对两个未舍入的主路径总长取绝对差，再四舍五入到纳米。与两条已舍入的长度直接相减最多相差 1 nm。`skew_ps` 为两条主路径估算时延的绝对差。
- 正反顺序均匹配板上 `rules.differential_pairs` 的同一条规则。`rule_name` 标明匹配到的规则。`max_skew_nm` 取该规则的 `max_skew`。`within_limit` 仅判断主路径长度差是否小于或等于该上限。未声明配对或未配置长度上限时，仍可测量，两个判定字段均为 `null`。
- `reference_net` 使用配对规则指定的参考网络，缺省为 `GND`。`stackup.sections_by_layer` 列出建模层、参考层与介质参数。`reference_assumed: true` 表示参考层依赖假定。此处采用与 [SI 仿真](simulation.md)相同的单参考平面近似，不验证局部回流连续性。

## 复核边界

求解器先在两条网络的铜图上核对全部支路和焊盘，合并等势接点与重复的共线区间，再按选定端点提取树状路径。遇到断路、孤立焊盘、闭环、并联路径、两网铜箔接触、信号网覆铜、未离散的曲线或模型容量超限时返回错误。请先检查拓扑和模型，再重新测量。其他网络与全板间距仍由 DRC 检查。

结果明确标记 `scope: "endpoint_path"` 和 `screening_only: true`。复核不会删除 `PAIR_TOPOLOGY` 诊断、改写走线或改变工程验收状态。还需检查其余端点、参考面、阻抗和支路反射。要查看波形，可将同一组六个参数交给 `board.simulate`，设置 `mode: "si"`、相同的 `ground_net` 和符合实际负载的 `branch_load_pf`。取 0 时把额外焊盘视作开路，仍保留支路反射。
