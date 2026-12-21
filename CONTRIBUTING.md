# Contributing to PCBCraft

[简体中文](#中文贡献指南) · [Install](INSTALL.md) · [Open issues](https://github.com/xingxingRealzyx/pcbcraft-public/issues)

Development happens on the public `main` branch. Anyone can reproduce the [first example](README.en.md) from a clean checkout. No separate supplier repository or private keys are required.

## Report a problem

Search for related issues first. Give the release or commit, OS and architecture, smallest reproducer, expected result and actual output. Link a public example or write a synthetic fixture. Remove personal information, tokens, internal projects, restricted vendor models and raw customer data. Avoid posting details of an unpatched security issue publicly.

## Prepare a change

1. Fork this repository. Branch from the latest `main` with a short name such as `fix/input-validation`, `feat/analysis` or `docs/example`.
2. Keep one change per pull request. Add a regression for a bug and update the relevant examples or protocol notes for a new behavior.
3. For any UI or UX change, **edit and render the FigCraft source before coding**. Cover affected states and window sizes, keep the editable source and previews, then compare the running application with the design. For workbench changes, follow [AGENTS.md](AGENTS.md) and update the [design index](docs/ui-ux/Workbench.md). Run the desktop checks on macOS and use the bundled examples for public bug reports.
4. Use a Conventional Commit title such as `fix(cli): 修复输入校验`. Use a Chinese subject without a trailing period, following the existing commit convention. Describe why the change matters and flag any breaking change with a migration path.

## Run checks

Run these commands in the repository root.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --locked -p xtask -- check-deps
```

Keep integer nanometer geometry, dependency direction and headless access intact. Register new crates in the dependency checks. Changes to `AGENT.md`, `FORMAT.md` or `ROADMAP.md` require a dedicated PR with a rationale and any migration plan.

The [CI workflow](.github/workflows/ci.yml) also builds the Mac app. With Node.js 24 and the toolchain described in [Install](INSTALL.md), run these checks from the repository root.

```sh
rustup target add wasm32-unknown-unknown
npm ci --prefix frontend
cd frontend
npx --no-install playwright install chromium
npm run test:ui
```

## Submit a pull request

Open a PR against public `main` and complete the [template](.github/pull_request_template.md). Include commands, results and any skipped checks with the reason. Review CLI behavior, saved file compatibility and undo. Preserve attribution in [third-party notices](THIRD_PARTY_NOTICES.md) for dependency changes. Submit only material you have permission to distribute under the applicable terms.

Maintainers review changes on short-lived branches, wait for applicable checks to pass and squash merge. Keep `main` buildable. Do not push directly or force-push to `main`.

## 中文贡献指南

PCBCraft 在本公开仓库的 `main` 分支开发。[安装与示例](INSTALL.md)无需私有器件库或签名密钥。

1. **反馈问题。** 先查已有 Issue。注明版本或提交号、系统、芯片、复现步骤、预期与实际结果。优先使用自建最小示例。请移除个人信息、凭据、内部工程和受限资料，勿在公开帖中披露未修复漏洞的利用细节。
2. **准备改动。** 从最新 `main` 建立 `feat/`、`fix/`、`docs/` 等短期分支，一次 PR 处理一个问题。修复缺陷时补回归测试，行为变化时同步文档和示例。
3. **先设计再实现。** 涉及 UI 或 UX 时先在 FigCraft 更新各入口、状态与窗口尺寸，渲染复核后再改代码。保留可编辑源稿和预览，最后对照应用实测。工作台改动遵循 [AGENTS.md](AGENTS.md)，并更新[设计索引](docs/ui-ux/Workbench.md)。在 macOS 上复核桌面与浏览器行为，优先用仓库示例复现问题。
4. **本地验证。** 从仓库根目录运行上方[检查命令](#run-checks)。保持整数纳米几何、单向依赖和无界面查询能力。新增 crate 要登记在依赖检查中。更改 `AGENT.md`、`FORMAT.md` 或 `ROADMAP.md` 时单独发起 PR，说明理由及迁移方案。
5. **提交与合并。** 标题采用 Conventional Commits 格式，例如 `fix(cli): 修复输入校验`。主题用中文，末尾不加句号。说明动机、兼容性与迁移方案。依赖变更需复查[第三方声明](THIRD_PARTY_NOTICES.md)。按 [PR 模板](.github/pull_request_template.md)列明执行结果和未验证项。检查通过后以 squash 方式合并，禁止直接推送或强推 `main`。
