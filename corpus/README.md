# corpus

真实板子。用来回答一个问题：**解析器改了一行，那些真板子还读得对吗？**

## 为什么板子本身不入库

- 体积（单个 0.6–6 MB，几块就上几十 MB）
- 许可证（KiCad 官方 demo 随源码走 GPL，放进本仓库不合适）

仓库只保存样例清单和工具。外部板卡与几何快照仅在本地使用，按需执行下载命令。

```bash
./corpus/fetch.sh
```

拉下来的板子在 `corpus/boards/`，已被 gitignore。StickHub 还会下载同名的 `.kicad_pro` 以加载工程规则。脚本遇到校验值不符的本地文件会保留原文件并报错。要重新下载原始样本，请先把修改过的文件移到其他位置。

## 目录

```
corpus/
├── manifest.toml          每块板的来源、sha256、期望特征
├── fetch.sh               按清单下载并校验
├── boards/                板子本体（不入库）
└── expected/              本地生成的几何快照（不入库）
    ├── pic_programmer.dump.txt
    └── video.dump.txt
```

## 跑

```bash
# 下载
./corpus/fetch.sh

# 改动前，用已核对的基准版本建立本地快照
cargo run -p pcb-cli -- conform corpus/boards --expected corpus/expected --update

# 改动后对比，保留差异供本地复核
cargo run -p pcb-cli -- conform corpus/boards --expected corpus/expected
```

`conform` 做五件事：

1. **不变量检查** —— 引用的层/网是否存在、几何是否退化、位号是否重复。
   解析器 bug 通常先在这里暴露。
2. **元素对账** —— 源文件里每类元素有几个，模型里进了几个：

   ```
   source == parsed + skipped + ignored
   ```

   `skipped` 是认得但没实现的（会进降级报告），`ignored` 是明确不建模的。
   对不上就说明解析器**吞了数据**，直接红。这是唯一能发现「从来没读过」的检查 ——
   快照只能发现「变了」，发现不了「漏了」。
3. **快照比对** —— 归一化 dump 逐字节比。dump 里除了解析结果，还带对账表
   与降级项，所以多一条丢弃、少一个焊盘都会是可见的 diff。
4. **统计输出** —— 层/网/元件/焊盘/走线/过孔数量，方便和上游对账。
5. **往返** —— 解析 → 写出 `.kicad_pcb` → 再解析，两份模型必须逐字段相等。
   对账管「有没有漏」，往返管「有没有编造」：解析器可以把 0.1mm 读成 0.2mm
   而依然自洽，往返能发现。

## KiCad 语义闸门（本地）

对拍和往返都只证明「我们这个模型自洽」。要证明「KiCad 也认为这是一块正常的板子」，
得让 KiCad 自己读一遍：

```bash
./corpus/drc.sh
```

它把每块板子写回成 `.kicad_pcb`，用 `kicad-cli pcb drc --refill-zones` 分别跑
原文和写回件，对比 DRC 条数与未连接项。下表为 KiCad 10.0.6 检查原始样本的结果，包含警告。StickHub 原文和写回件都使用清单中的 `.kicad_pro`。

| 板子 | 原文 DRC | 写回 DRC | 未连接 |
|---|---|---|---|
| microwave | 24 | 24 | 0 → 0 |
| complex_hierarchy | 68 | 71 | 0 → 0 |
| pic_programmer | 71 | 71 | 0 → 0 |
| video | 246 | 246 | 0 → 0 |
| StickHub | 94 | 95 | 0 → 0 |
| tinytapeout-demo | 910 | 975 | 1 → 1 |

**连通性全部保持**。DRC 条数的差来自尚未建模的细节：文字对齐（`justify`）、
自定义焊盘原语（`primitives`）、部分铺铜平滑参数。这些都在元素对账里登记着，
不查不知道；要消灭它们，先把对应字段补进 IR。

`--refill-zones` 是必须的：写回的文件里没有 `filled_polygon`（派生数据，
按 FORMAT.md F5 不存），不重铺的话所有靠覆铜连通的焊盘都会被判成未连接。

## 为什么 CI 不跑它

CI 不下载外部板子：依赖外网会让红色信号不可信（网络抖动和真 bug 分不清）。

所以 corpus 是**本地闸门**：

- 改 `pcb-io` 的解析逻辑 → 本地跑一次 `conform`
- 改到解析结果 → 复核本地快照差异，PR 中说明受影响的元素和计数。请勿上传外部板卡或几何快照

等我们有自己的、可以公开的板子，再把 corpus 直接入库，CI 就能跑。

## 加一块新板子

1. 在 `manifest.toml` 里加一条，写清来源、版本、许可证
2. `./corpus/fetch.sh` 下载
3. `cargo run -p pcb-cli -- conform corpus/boards --expected corpus/expected --update`
4. 检查生成的快照是否合理，提交清单修改

优先挑**特征互补**的板子：层数不同、有无覆铜、有无线弧、刚柔板、大板小板。
同一类板子堆十块没有额外价值。
