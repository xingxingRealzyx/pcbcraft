# 拼板与制造图

在原生 PCB 上打开「设计 → 拼板与制造图…」。窗口会按当前工艺启动预检。改变行列、间距、工艺边、定位孔、连接桥或板厂工艺后，点击「预检拼板」更新图形与检查结果。通过后点击「导出拼板包」，选定上级目录。软件会创建带板名、修订号和预检指纹前缀的新目录，不修改单板，不覆盖旧目录。

![拼板与制造图设计稿](ui-ux/PCBCraft-Panelize.png)

## 拼板方式

同一块单板按原方向排列，四边均有工艺边。每行的单板之间及左右两端用实心连接桥固定。上下行之间开整条槽。四角可带非金属化定位孔。界面显示毫米，CLI 和清单中的几何坐标使用整数纳米。

| 参数 | 默认值 | 预检要求 |
| --- | --- | --- |
| `rows`、`columns` | 2 行 × 3 列 | 各 1–32，合计最多 128 片 |
| `gap` | 2 mm | 1–20 mm，同时用于板间和单板至工艺边的铣槽 |
| `rail` | 5 mm | 每边 3–50 mm |
| `bridge` | 3 mm | 1–50 mm，位于左右直边中部，上下须各留足一个铣槽宽度 |
| `drill` | 2 mm | 1–6 mm，孔边到工艺边内外沿各至少 1 mm。填 0 关闭 |
| `process` | 单板工艺预设 | 与[嘉立创制造交付](manufacturing.md)的制板参数相同 |

总宽为列数 × 单板宽 +（列数 + 1）× 铣槽宽 + 2 × 工艺边。总高按行数和单板高同理计算。利用率按单板实际外形面积之和除以整张拼板面积计算。

## 检查和导出

1. 在副本上重铺铜，复核器件库、单板 DRC 和常规 FR-4 工艺，再检查拼板尺寸、定位孔与连接桥。警告和错误均阻断导出。
2. 保留单板真实轮廓。检查器件本体包络、铜、钻孔及槽距分板边至少 0.2 mm，阻焊、锡膏、丝印图形须在轮廓内。按单板偏移量复制成像图元、钻孔及槽，合并工艺边与连接桥生成外形和内铣轮廓。回读 Gerber 和 Excellon 核对几何及 ZIP 成员摘要。
3. 导出前重新执行检查并复核指纹。板图、工艺或制板数据变化后需要重新预检。导出目录包含下列文件。

| 文件 | 复核内容 |
| --- | --- |
| `Panel-Gerber.zip` | 整张拼板的 RS-274X、外形和钻孔文件。已包含工艺边、桥和定位孔，避免再让工厂重复拼板 |
| `Panel.svg` | 制造图，包含幅面、单板尺寸、行列节距、桥位、孔槽分布和钻孔表。琥珀色为需要分离的实心桥 |
| `Panel.json` | 单板摘要、工艺、叠层、检查结果、坐标、文件和校验摘要。清单本身的 SHA-256 即预检指纹 |

清单坐标原点在整张拼板左下角，顶视，向右为 +X，向上为 +Y。`layout.origins` 是单板包围框左下角，从左上按行编号。原单板坐标先减 `layout.source_min`，再加对应的 `origins[i]` 即可转换至拼板坐标。`tabs` 给出实心桥左下角，`tooling` 给出定位孔中心。

## 无头操作

下例在当前目录生成预检报告。先复核 `ready`、尺寸、工艺和诊断，再用同一组参数、修订号和指纹发布到尚不存在的目录。

```sh
pcb board panel --open Main.PcbDoc --rows 2 --columns 3 \
  --process '{"finish":"osp"}' --result review.json
jq '{ready,revision,fingerprint,layout:.manifest.layout,process:.manifest.process,diagnostics:.manifest.diagnostics}' review.json

if test "$(jq -er '.ready' review.json)" = true; then
  pcb board panel --open Main.PcbDoc --rows 2 --columns 3 \
    --process '{"finish":"osp"}' --preview false --path Panel \
    --expected-revision "$(jq -er .revision review.json)" \
    --expected-fingerprint "$(jq -er .fingerprint review.json)"
fi
```

## 适用范围

支持单一闭合凸外框，允许圆角和倒角，最多 512 个顶点。左右必须有足够长的平行直边。凹形、内部切口、多板混拼、旋转排版、盲埋孔和微孔不在当前范围内。板内通孔和 Excellon 铣槽可复制。当前采用实心桥，不生成邮票孔、V 割、贴装定位点或整拼贴装坐标表。

上述拼板阈值属于软件本地检查。板厂单板工艺规则不能代替整拼确认。投产前请与板厂核对铣刀半径、最小残料、分板工具、桥数量及强度、工艺边夹持要求、尺寸公差和 CAM 预览。软件不会上传文件或自动下单。
