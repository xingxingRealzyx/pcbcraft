# 贡献流程

`main` 永远可构建。所有改动走短生命周期分支 + PR，不直接推。

---

## 分支

Trunk-based，不搞 `develop`：

```
main                     永远可构建，可发版
 └── feat/xxx            短生命周期，合并后删除
```

命名 `<type>/<简短描述>`，type 与提交类型一致：

| 前缀 | 用途 | 例 |
|---|---|---|
| `feat/` | 新能力 | `feat/kicad-pcb-parser` |
| `fix/` | 修 bug | `fix/nm-overflow` |
| `refactor/` | 不改行为 | `refactor/split-ir-types` |
| `perf/` | 性能 | `perf/spatial-index` |
| `docs/` | 只改文档 | `docs/agent-tool-surface` |
| `test/` | 只改测试 | `test/gerber-roundtrip` |
| `chore/` | 杂项 | `chore/bump-uuid` |
| `ci/` | CI 配置 | `ci/add-macos-job` |

分支活过一周通常是拆得不够小。

---

## 提交信息

Conventional Commits：

```
<type>(<scope>): <subject>

<body>

<footer>
```

- **type**：`feat` `fix` `refactor` `docs` `perf` `test` `chore` `ci` `build`
- **scope**：crate 名或模块，如 `pcb-ir`、`io`、`ci`
- **subject**：中文，不加句号，一句话说清做了什么
- **body**：说明**为什么**和**取舍**，不复述 diff
- 破坏性变更加 `BREAKING CHANGE:`，并同步版本

一个提交做一件事。混了格式化改动和逻辑改动的提交会被打回。

---

## PR

- 标题与提交信息同格式
- 描述按模板填全，尤其「为什么」和「验证」
- **CI 全绿才能合并**：`fmt` / `clippy -D warnings` / `test` / `check-deps`
- 合并方式：**squash**，保持 `main` 线性、一 PR 一提交
- 合并后自动删除分支

小步提交比大 PR 好。能拆成两个 PR 的，就拆。

---

## 强制手段：没有

团队只有两个人，不设分支保护，不上钩子，不加拦截。全靠约定：

1. 改动走分支 + PR，合并用 squash
2. **不为绕过红色 CI 而合并**
3. 不强推 `main`
4. 合并前确认 CI 绿

代价是这四条只能靠自觉。其中只有一条真正常被破坏：

> 「先合了再说，我本地跑过了」

这是 `main` 变红的头号原因。CI 在 PR 上跑一次也就 20 秒，等它绿再合，比事后查为什么红了便宜得多。

**如果哪天人多起来**，按这个清单开真保护（GitHub Pro 或仓库转公开）：

- Require a pull request before merging（0 approvals）
- Require status checks to pass：`check`
- Require branches to be up to date before merging
- Block force pushes
- Require conversation resolution before merging

---

## 本地检查

提交前跑这四条，与 CI 一致：

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p xtask -- check-deps
```

---

## 架构约束

这些不是风格偏好，是 `ROADMAP.md` 里的不可逆决策，违反要重写：

| 约束 | 由什么保证 |
|---|---|
| 依赖方向单向 | `cargo run -p xtask -- check-deps` |
| 新 crate 必须登记在 `xtask` 的 `ALLOWED` 表 | 同上，未登记即报错 |
| 整数纳米坐标，零浮点几何 | `pcb-ir::Nm` 是唯一长度类型 |
| `pcb-core` 不依赖 UI / 渲染后端 | code review（待补自动检查） |
| 每个能力有 headless query 面 | code review（ROADMAP L7） |

---

## 设计变更

改这三个文件必须单独开 PR，并在描述里说明理由：

| 文件 | 为什么特殊 |
|---|---|
| `ROADMAP.md` | 阶段划分与 Gate，改它等于改项目方向 |
| `FORMAT.md` | 文件格式是永久兼容包袱，改它要写迁移方案 |
| `AGENT.md` | agent 接口是契约，改它会影响所有下游 |

顺手改在这些文件的 PR 里混进去，会被要求拆出来。

---

## 暂不要求

以下等有第二个人再加：

- 强制人工 review（现在 0 approval，只有 CI 门槛）
- CODEOWNERS
- 发布流程与 CHANGELOG
- 语义化版本
