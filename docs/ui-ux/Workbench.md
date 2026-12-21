# PCBCraft 工作台设计索引

这里保留独立的 FigCraft 增补稿、图标源文件和[颜色与布局参数](Workbench.tokens.json)。含外部参考图片或项目画面的主稿与离线原型未随源码发布。桌面操作请参看[实现与验收](Implementation.md)。

| 功能 | 可编辑源文件 | 预览 |
| --- | --- | --- |
| 差分预览与成对绕障 | [PCBCraft-PairDetours.figcraft](PCBCraft-PairDetours.figcraft) | [画板](PCBCraft-PairDetours.png) |
| 制造预检 | [PCBCraft-Manufacturing.figcraft](PCBCraft-Manufacturing.figcraft) | [画板](PCBCraft-Manufacturing.png) |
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
