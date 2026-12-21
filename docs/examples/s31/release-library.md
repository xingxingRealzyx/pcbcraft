# S31 器件来源复核

使用 [S31 Wired A1 回归工程](README.md) 测试旧板可读、正式选件和工程放行三个环节。示例使用独立测试库，不能证明已绑定正式自有库。下列检查仅供软件回归，不能作为样板或制造放行依据。

先按 [从零构建](README.md#从零构建) 的步骤完成隔离示例的建库、保存和复验。保留 `S31_DEMO` 与 `S31_OUT` 两个变量。另备默认配置构建的 CLI，本机应已按[自有库流程](../../parts-library.md)同步公共库。在本目录执行如下命令。

```sh
repo="$(cd ../../.. && pwd)"
cargo build --manifest-path "$repo/Cargo.toml" -p pcb-cli --release
export PCB="${CARGO_TARGET_DIR:-$repo/target}/release/pcb"
unset PCBCRAFT_LIBRARY_HOME
python3 check_release_library.py "$S31_OUT" \
  "$S31_DEMO/library/candidate/S31-Wired.IntLib" > "$S31_OUT/library-scope.json"
```

如需复核其他保存于正式库启用前的旧图，在命令末尾加 `--legacy old.SchDoc old.PcbDoc`。脚本用这对文件检查转板、制造预览和 AI 任务，用 A1 验证原计划下的工程放行。两种用法都保留输入图纸、示例库及本机正式库，所有放置操作都在临时会话内完成。

| 报告字段 | 需要核对的结果 |
|---|---|
| `catalog` | 活跃库来自正式发布仓库，保留提交号、版本、库摘要及器件总数。 |
| `placement` | 按料号查出的每个模型都能用同一指纹放置。转板前后位号、模型指纹和实例值一致。匹配仅表示来源一致，仍需人工复核。 |
| `rejected` | 正式版拒绝本地安装预览、外部候选库直接放置、库外 ID、过期指纹、直接添加器件或封装、旧图转板，以及在 AI 试算中改模型或插入封装。 |
| `legacy` | 旧图仍能创建 AI 任务，来源检查与制造预览禁止按正式库交付。 |
| `demo` | 对同一 A1 工程使用原计划指纹，正式版应返回 `HOLD`，其中 `parts` 与 `fabrication` 均未通过。检查 `stages` 中是否另有阻断项。 |

公共库第 3 版复测使用提交 `d6b2d56`。原理图和 PCB 的 29 个临时实例均与正式库一致。既有 A1 演示项目的 44 个位号仍绑定示例模型。另测的 ESP32-S31-WROOM-1 模组开发板 C3 的 21 个位号均未匹配正式库。公共库里的 ESP32-S31NRV16 为裸芯片，不能替代模组。既有板的布线或覆铜试算无法补全器件来源。需要先核对料号、封装和引脚，缺件经审核发布后重新绑定，并再次验收。
