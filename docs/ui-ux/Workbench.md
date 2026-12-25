# PCBCraft 工作台设计索引

这里保留独立的 FigCraft 增补稿、图标源文件和[颜色与布局参数](Workbench.tokens.json)。含外部参考图片或项目画面的主稿与离线原型未随源码发布。桌面操作请参看[实现与验收](Implementation.md)。

| 功能 | 可编辑源文件 | 预览 |
| --- | --- | --- |
| A01–A18 · 应用设计、方案导入与签核、物料与网络、布局、试布、现图检查与候选提取 | [PCBCraft-Applications.figcraft](PCBCraft-Applications.figcraft) | [画板](PCBCraft-Applications.png) |
| 差分对多次换层与预算 | [PCBCraft-PairTransitions.figcraft](PCBCraft-PairTransitions.figcraft) | [画板](PCBCraft-PairTransitions.png) |
| 差分端点路径与分支 | [PCBCraft-EndpointPaths.figcraft](PCBCraft-EndpointPaths.figcraft) | [画板](PCBCraft-EndpointPaths.png) |
| 外部模型结构预检与端点测量状态 | [PCBCraft-ModelCompatibility.figcraft](PCBCraft-ModelCompatibility.figcraft) | [画板](PCBCraft-ModelCompatibility.png) |
| 原理图层次、通道和装配变体 | [PCBCraft-Channels.figcraft](PCBCraft-Channels.figcraft) | [画板](PCBCraft-Channels.png) |
| 跨层差分与交互等长 | [PCBCraft-RoutingPro.figcraft](PCBCraft-RoutingPro.figcraft) | [画板](PCBCraft-RoutingPro.png) |
| 工程拼板、工艺边与制造图 | [PCBCraft-Panelize.figcraft](PCBCraft-Panelize.figcraft) | [画板](PCBCraft-Panelize.png) |
| 已打开工程的多图纸对比 | [PCBCraft-ProjectReview.figcraft](PCBCraft-ProjectReview.figcraft) | [画板](PCBCraft-ProjectReview.png) |
| 版本对比和整板三维干涉复核 | [PCBCraft-Review.figcraft](PCBCraft-Review.figcraft) | [画板](PCBCraft-Review.png) |
| 模型覆盖、评审交接和菜单入口 | [PCBCraft-ModelReview.figcraft](PCBCraft-ModelReview.figcraft) | [画板](PCBCraft-ModelReview.png) |
| 差分预览与成对绕障 | [PCBCraft-PairDetours.figcraft](PCBCraft-PairDetours.figcraft) | [画板](PCBCraft-PairDetours.png) |
| 制造预检 | [PCBCraft-Manufacturing.figcraft](PCBCraft-Manufacturing.figcraft) | [画板](PCBCraft-Manufacturing.png) · [制造文件的固定检查与紧凑布局](PCBCraft-Manufacturing-Checks.png) |
| 钻孔到贴片开窗 | [PCBCraft-ViaMask.figcraft](PCBCraft-ViaMask.figcraft) | [画板](PCBCraft-ViaMask.png) |
| 电路仿真 | [PCBCraft-Circuit.figcraft](PCBCraft-Circuit.figcraft) | [画板](PCBCraft-Circuit.png) |
| 仿真诊断 | [PCBCraft-Circuit-Diagnostics.figcraft](PCBCraft-Circuit-Diagnostics.figcraft) | [画板](PCBCraft-Circuit-Diagnostics.png) |
| 供电和模型 | [PCBCraft-CircuitModels.figcraft](PCBCraft-CircuitModels.figcraft) | [画板](PCBCraft-CircuitModels.png) |
| 参数研究 | [PCBCraft-CircuitStudy.figcraft](PCBCraft-CircuitStudy.figcraft) | [画板](PCBCraft-CircuitStudy.png) |
| 噪声分析 | [PCBCraft-CircuitNoise.figcraft](PCBCraft-CircuitNoise.figcraft) | [画板](PCBCraft-CircuitNoise.png) |
| 阵列贴装 | [PCBCraft-Array.figcraft](PCBCraft-Array.figcraft) | [画板](PCBCraft-Array.png) |
| 套件更新 | [PCBCraft-Updater.figcraft](PCBCraft-Updater.figcraft) | [画板](PCBCraft-Updater.png) |
| 外观与语言 | [PCBCraft-Updater-Appearance.figcraft](PCBCraft-Updater-Appearance.figcraft) | [画板](PCBCraft-Updater-Appearance.png) |

[通用图标](PCBCraft-通用图标.vectorcraft) · [EDA 图标](PCBCraft-EDA图标.vectorcraft)

## 阻焊与丝印

在整板三维右栏选择阻焊颜色，制造预览、正面图与透视图共用选色。色名参考 [JLCPCB 设计指南](https://jlcpcb.com/resources/pcb-design)。白色阻焊配黑色丝印，其余配白色丝印，参见[嘉立创丝印说明](https://m.jlc.com/portal/server_guide_10417.html)。哑绿和哑黑使用较高的表面粗糙度。屏幕颜色受光照和显示器影响，可选工艺以实际订单为准。
