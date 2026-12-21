## 做了什么

<!-- 一句话说清：这个 PR 合掉之后，什么能力从无到有 / 什么问题不再发生 -->

## 为什么

<!-- 动机。修 bug 的话说清症状和复现路径；还技术债说清不还的代价 -->

## 验证

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo run -p xtask -- check-deps`
- [ ] 新增逻辑有测试；确实没法测的部分，在下面说明了原因
- [ ] 动了 `ROADMAP.md` / `FORMAT.md` / `AGENT.md` 的话，已在「为什么」里说明

## 影响面

<!-- 依赖了哪些 crate？有没有改公共 API？有没有让某个 Stage Gate 从红变绿？ -->

## 风险 / 未解决

<!-- 已知的坑、留给后续的 TODO。没有就写「无」 -->
