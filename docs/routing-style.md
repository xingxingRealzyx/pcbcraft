# 走线风格、逐网报告和整理

在设计规则中选「布线风格」，可先从[模板](../rules/routing-profiles.json)选择检查项。建议按网络用途配置覆盖，检查一遍实际板图，再决定哪些要求在布线时强制执行。线宽、铜间距、叠层、差分对、载流能力等继续使用[制造与电气规则](rules.md)。风格检查与这些约束同时生效。

## 规则示例

以下为一段规则配置。使用 `document.rules` 前请与当前完整规则合并，该命令会替换整个规则对象。也可使用规则导入预览核对差异。坐标和长度单位为纳米。

```json
{
  "routing_style": {
    "severity": "warning",
    "octilinear": true,
    "min_bend_deg": 135,
    "min_segment_nm": 100000,
    "overrides": [
      {
        "nets": ["SENSOR_CLK"],
        "severity": "error",
        "via_straight": true,
        "max_vias": 2,
        "uniform_width": true,
        "neck_max_nm": 200000,
        "max_detour_ratio": 1.4,
        "parallel_gap_widths": 2,
        "parallel_min_overlap_nm": 3000000
      }
    ]
  }
}
```

未配置的检查默认关闭。每个网络最多匹配一组 `overrides`，只覆盖显式给出的字段。`board.rules_report` 返回选定网络实际生效的 `routing_style`。严重性默认为 `error`，新增错误阻止交互布线、推挤、拖动和批量布线。网格自动布线按待连接端点逐项检查并记录失败原因。`warning` 保留诊断，按[布线质量验收](routing-workbench.md#布线质量验收)阻止交付。低层对象编辑允许暂存未完成的设计，重新执行 DRC 可检查整板。

| 检查项 | 配置与测量方法 | 诊断码 |
|---|---|---|
| 方向 | `octilinear` 只接受水平、垂直或 45° 直线段 | `STYLE_ANGLE` |
| 拐角 | `min_bend_deg` 是两线内角下限。填 135 允许 45° 转向。焊盘、过孔和明确分支处不算同层弯角 | `STYLE_BEND` |
| 短线 | `min_segment_nm` 检查每个走线图元的长度 | `STYLE_SHORT` |
| 网格 | `grid_nm` 检查走线端点和过孔中心，`pad_grid_nm` 单独检查焊盘中心，均以坐标原点为基准。避免强行移动封装焊盘 | `STYLE_GRID` |
| 整网等宽 | `uniform_width` 对照该网所有铜层的最宽线段。只有直接连到焊盘、连续窄段累计长度不超过 `neck_max_nm` 的引出段可例外。已有区域缩颈规则仍独立检查 | `STYLE_WIDTH` |
| 过孔预算 | `max_vias` 按网络统计，包括缝合孔。自动规划使用风格硬限值和原有分层、分网预算中的最小余量 | `STYLE_VIA_COUNT` |
| 短换层 | `min_layer_run_nm` 检查两过孔间同层连续路径的累计线长 | `STYLE_LAYER_RUN` |
| 过孔方向 | `via_straight` 检查只有两条不同层引线的过孔，要求两侧方向互为反向 | `STYLE_VIA_EXIT` |
| 焊盘出口 | `pad_exit_orthogonal` 要求沿旋转后的焊盘局部坐标轴出线。圆形和自定义轮廓跳过此项 | `STYLE_PAD_EXIT` |
| 绕行 | `max_detour_ratio` 为无分支路径线长除以两端平面直线距离。跨越仅有进出两线的过孔，忽略孔深。闭环及两端投影重合时不计算比例 | `STYLE_DETOUR` |
| 平行间距 | `parallel_gap_widths` 乘两段中较大的线宽得到铜边间距下限。只比较同层异网严格平行的线段，投影重叠须达到 `parallel_min_overlap_nm`。同一差分对内采用专属间距规则 | `STYLE_PARALLEL` |
| 穿越焊盘阵列 | `avoid_pad_rows` 默认关闭。检查直线段的中心线是否从同一封装、同一铜层的相邻焊盘之间穿过，返回交点、焊盘 ID 和封装 ID | `STYLE_PAD_ROW` |
| 沿本体贴边 | `body_edge_nm` 默认为 0，表示关闭。只检查同面、中心线位于本体外侧且平行于本体边的直线段。投影有重叠时，要求铜边至本体边的距离不小于设定值 | `STYLE_BODY_EDGE` |

两项检查都跳过直接引出的线段，即任一端点落在该封装同层同网的焊盘上。多段扇出只豁免直接连接的那一段。焊盘通过 `parent` 关联到封装，按封装旋转后的局部坐标寻找共行、共列的相邻中心，允许 2 nm 舍入误差。线段端点落在行列间隙也会报告，避免拆成两段后漏检。没有间距上限，因此连接器中央通道、稀疏阵列及有意穿行的 BGA 逃线可能需要按网覆盖或逐对象例外。错列、不规则阵列或缺少父封装的焊盘无法可靠判定。

贴边检查与布局检查共用矩形本体、旋转和背面镜像数据，优先用 `body_size_nm` 和可选的 `body_offset_nm`。只有 `w`、`h` 时按估算矩形检查并标记 `estimated=true`。缺少尺寸或标为 `dnp` 时跳过本体检查。它不检查器件下方走线，也不替代机械禁布区和铜间距规则。

在逐网检查中，选中一项风格诊断并填写理由即可为该对象记录例外。例如在 `routing_style` 内加入 `"waivers":[{"code":"STYLE_PAD_EXIT","net":"SENSOR_CLK","object_id":"trace-7","reason":"连接器下方仅允许从此方向引出"}]`。例外仅按诊断码、网络名和对象 ID 匹配。命中项进入 `waived`，保留原测量值和理由，其他 DRC 仍然有效。不同网络各自配置的平行间距分别判定，两个约束都要满足。

## 检查与定位

```sh
pcb board routing-report --open "$board" --net SENSOR_CLK
pcb board routing-audit --open "$board" --result audit.json
pcb board beautify --open "$board" --net STATUS --preview true --result preview.json
pcb board optimize-topology --open "$board" --nets '["STATUS","LED"]' --preview true
```

- `routing-report` 返回风格检查和几何统计。`routing-audit` 额外运行整板 DRC、连通性检查和参考铜投影分析。`net` 与 `nets` 二选一，省略时显示所有有名网络。筛选只影响 `nets` 明细，风格报告的 `valid` 表示没有风格错误。布线复核的 `valid` 要求整板连通且没有错误或警告。脚本应单独读取 `diagnostics`、`waived` 与工况结果。
- `nets[].length_nm` 按同层共线区间去重，`width_histogram` 汇总原始图元，重复铜段在两处的处理不同。`segments` 给出可定位的 `object_id`、`layer`、`width_nm`、`start_nm`、`end_nm`。同一 `walk_index` 的线段按实际连接顺序排列。焊盘、明确分支、过孔和断点会分段。`paths` 再跨过可确定进出方向的过孔，`detour_ratio` 取有定义的最大值。
- `vias` 覆盖所有过孔及其跨层范围，`transitions` 只列具有唯一进出线的换层点。`width_change_count` 包含这些换层点的宽度变化。`bend_count` 只统计同层连续直线转角。导入的曲线附带 `curve_count` 和已有离散点，角度及平行间距分析只支持直线。复杂网络的中心线统计无法代替接触图连通检查，调时与信号质量应使用明确端点的时延和仿真结果。
- `reference_gaps` 列出投影到参考层时缺铜的线段位置，优先选取差分对的 `reference_net`，其余默认 GND。投影数据用于定位和比较，无法证明真实电流回路满足要求。未设置参考层时也须查看 `plane_missing`。

## 从预览到应用

`beautify` 在普通信号线上尝试合并冗余共线段、清理小回路、用较短的 45° 路径替换局部折返。根据生效规则尝试统一线宽、调整焊盘出口方向、拉直两端过孔，并在两侧为平行 45° 斜段时平移中段以改善间距。`optimize-topology` 另尝试把无分支、未受阻的双孔跨层段放回原层，并尝试加宽局部窄段。不会自动减小线宽。候选搜索有步数上限，`budget_exhausted` 表示已碰到预算。

锁定对象、带额外属性的走线与曲线不会被重写。电源、地、时钟、差分、布线组、拥有铜面或带例外记录的网络以及标记过调长的网络都列入 `protected_nets`。导入工程和旧工程中的蛇形线可能没有调长标记，请先锁定或加入匹配组。

传入 `simulations` 时使用与[设计任务](design-workflow.md)一致的工况数组，对基线和重铺后的候选各运行一次。缺少结果、超过硬限值、热覆盖不全或指标变差都阻止应用。未提供工况时返回 `not_configured`。几何整理不会替代完整工程验收。

先看 `before`、`after`、`rejected`、`changed_ids` 和 `removed_ids`。只有产生改动且重铺后 DRC 无错误、没有新增告警、保持原连接、参考铜缺口总长逐网未增加并满足指定仿真约束时才返回 `accepted=true`。被拒绝的候选可能仍含变化明细，源板以 `committed` 为准。

应用需保持网络范围、方法与工况一致，将 `preview` 改为 `false`，并提交预览中的 `revision` 和 `trial_fingerprint`。指纹绑定原生板数据、修订号、方法和参数，允许在独立 CLI 进程重新打开同一文件。以下命令使用上例 `preview.json` 中的两个值，写入新文件。

```sh
pcb board beautify --open "$board" --net STATUS --preview false \
  --expected-revision "$revision" --expected-fingerprint "$trial_fingerprint" \
  --save-as reviewed.PcbDoc
```

桌面应用会记录为一次可撤销编辑。应用后需要重新执行项目验收。
