# OpenBasics

PCBCraft 首次启动即可在桌面器件选择器和 CLI 中使用的基础库。桌面和 CLI 读取同一份内嵌 [PCBCraft.IntLib](PCBCraft.IntLib)。首次使用无需 Git、账号或联网。已安装授权库的用户继续使用原有库。

OpenBasics is the offline starter library for a fresh public installation. Both the desktop picker and the CLI read the same embedded release. No Git installation, account or network connection is required. Existing authorized installations retain their own library.

```sh
pcb parts list --query "0603 10k"
pcb parts inspect --part-id HEADER_2x03_P254
```

| 类型 / Family | 数量 / Count | 示例 / Example |
|---|---:|---|
| 贴片电阻 / Resistors | 48 | `R_0603_10K` |
| 贴片电容 / Capacitors | 40 | `C_0603_100NF` |
| 贴片电感 / Inductors | 16 | `L_0805_10UH` |
| 发光二极管 / LEDs | 4 | `LED_0603_K1` |
| 直插排针 / Pin headers | 13 | `HEADER_2x03_P254` |
| 表贴测试点 / Test points | 3 | `TP_1000UM` |

## 适用范围 / Scope

第 1 版共 124 项。R、C、L 和 LED 各有 0402、0603、0805、1206 四种尺寸。LED 的 1 脚为阴极 K，2 脚为阳极 A。排针为 2.54 mm 节距、1.00 mm 孔径、1.70 mm 焊盘。顶视图从左上角方焊盘 1 开始，逐列向下编号。测试点直径为 0.8、1.0、1.5 mm，露铜、不开钢网，排除在贴装之外。

库中提供通用符号、封装和一一对应的引脚映射。未绑定厂商料号、库存、额定值、STEP 或仿真模型。尺寸来自项目自身的参数选择。审计中的 `baseline` 表示与发布库一致，`unreviewed` 和 `land_review.status=unverified` 表示没有人工审核和原厂图纸复核结论。采购或投产前请按实际物料核对电气规格、焊盘、引脚、极性、孔径和工艺。

Revision 1 contains 124 generic symbols and footprints. The four chip sizes are 0402, 0603, 0805 and 1206. LED pin 1 is the cathode. Headers use 2.54 mm pitch, 1.00 mm drills and 1.70 mm pads. Numbering runs down each column from square pin 1 at the top left in top view. Test points have no paste or placement. No manufacturer part numbers, ratings, STEP files or simulation models are supplied. A baseline match identifies this release. All entries remain unreviewed against vendor drawings. Check specifications, fit, polarity and manufacturing requirements against your actual parts before ordering.

## 来源和复现 / Source and reproduction

[参数表](recipe.json)、[原生生成器](../../crates/pcb-session/src/design/parts/open.rs)和生成的库按 [GPL-3.0-only](../../LICENSE) 提供。生成器使用 PCBCraft 自有的符号和焊盘构造函数，无需私有库或第三方器件文件。每项的符号和封装来源记录参数表 SHA-256。[发布清单](manifest.json) 固定整个 IntLib 的摘要和递增版本号。

The recipe, native generator and library are distributed under GPL-3.0-only. Generation uses PCBCraft primitives without external part files. Every symbol and footprint records the recipe hash. The manifest pins the complete IntLib digest. Run these checks from the repository root.

```sh
cargo test --locked -p pcb-session --lib design::parts::open
cargo test --locked -p pcb-cli --test open_library
```

测试会重新生成库及清单并比对摘要。独立检查读取发布文件，按微米核对贴片焊盘间距、对称性与本体覆盖，排针间距、编号和孔径，LED 极性，测试点钢网设置，以及全部引脚映射。CLI 测试在空用户目录下禁用 Git，放置六类器件并转 PCB，核对两份图纸的来源。

The tests rebuild the release, compare hashes, check footprint conventions in micrometres and verify pin mapping and provenance. The CLI test places all six families offline and audits the schematic and transferred PCB.

修改参数时递增 `recipe.json` 的 `revision`，在独立空目录生成候选版，复核后将完整库与清单一起更新。生成器拒绝覆盖已有文件。以下命令仅生成候选文件。

To prepare a revision, increment the recipe revision and generate into an empty directory. Review both files before replacing the release together. The generator rejects existing output files.

```sh
out="$(mktemp -d)"
PCBCRAFT_OPEN_OUTPUT="$out" cargo test --locked -p pcb-session --lib open_library_is_reproducible
ls "$out"
```

## 同步 / Updates

仅显式执行 `pcb parts sync` 或点击「同步器件库」时，公开版才通过 Git 读取本仓库 `main` 的 `library/open/`。清单和完整库取自同一提交，校验通过后原子切换。已缓存的其他授权库与公开库分目录保存，优先级和恢复方式见[器件库说明](../../docs/parts-library.md)。

Explicit sync uses Git to fetch the manifest and library from a single commit on the public main branch. Publication uses a separate cache and an atomic switch. Sync never rewrites placed components.
