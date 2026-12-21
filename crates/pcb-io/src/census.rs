//! 元素对账：源文件里有什么、模型里有什么、明确不建模什么。
//!
//! 为什么需要它：快照冻结的是**解析器自己的输出**，只能发现「变了」，
//! 发现不了「漏了」。解析器从来没读过的东西不会出现在输出里，
//! 于是快照始终一致，回归测试永远全绿。
//!
//! 对账把判据换成「源文件里的元素个数」与「模型里的元素个数」：
//!
//! ```text
//! source == parsed + skipped + ignored
//! ```
//!
//! - `parsed`：真正进了模型的
//! - `skipped`：认得但还不支持，必须出现在降级报告里
//! - `ignored`：明确决定不建模的（元数据、派生数据），理由写在表里
//!
//! 三者之外还有剩余，就是解析器吞了数据 —— `conform` 直接判红。
//!
//! 新增一个 KiCad 元素而忘了处理时，对账会失败而不是静默通过。

use std::collections::BTreeMap;

use pcb_ir::{Document, GraphicKind, TrackKind};

use crate::sexp::Sexp;

/// 一行对账。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    /// 源文件里的个数。
    pub source: usize,
    /// 进入模型的个数。
    pub parsed: usize,
    /// 认得但不支持、已写进降级报告的个数。
    pub skipped: usize,
    /// 明确不建模的个数。
    pub ignored: usize,
}

impl Row {
    /// 已交代清楚的个数。
    #[must_use]
    pub fn accounted(&self) -> usize {
        self.parsed + self.skipped + self.ignored
    }

    /// 源文件里的个数是否已被完整交代。
    #[must_use]
    pub fn is_balanced(&self) -> bool {
        self.accounted() == self.source
    }
}

/// 整份导入的对账表。
///
/// 键形如 `kicad_pcb/segment`、`footprint/fp_line`、`pad/drill`。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Census {
    rows: BTreeMap<String, Row>,
}

/// 认得但暂不支持的元素，以及它的理由。
///
/// 每新增一项都会自动出现在降级报告里 —— 这就是「导入可以降级，
/// 但必须逐条列出」的执行面。数量不必手写，来自源文件计数。
const SKIPPED: &[(&str, &str)] = &[
    (
        "kicad_pcb/gr_text_box",
        "文字尚未建模（Stage 3 随丝印一起做）",
    ),
    ("kicad_pcb/dimension", "尺寸标注尚未建模"),
    ("kicad_pcb/image", "位图尚未建模"),
    ("kicad_pcb/table", "表格尚未建模"),
    ("kicad_pcb/target", "光学靶标尚未建模"),
    (
        "footprint/fp_text",
        "封装文字尚未建模（Stage 3 随丝印一起做）",
    ),
    (
        "footprint/fp_text_box",
        "封装文字尚未建模（Stage 3 随丝印一起做）",
    ),
    ("footprint/point", "点状图形（fab 层小圆点）尚未建模"),
];

/// 明确不建模的元素，以及它的理由。
///
/// 与 [`SKIPPED`] 的区别：这些**不是**降级项，而是设计上就不进模型
/// （元数据、派生数据、或由别的字段表达的等价信息）。
const IGNORED: &[(&str, &str)] = &[
    ("kicad_pcb/version", "文件格式元数据"),
    ("kicad_pcb/generator", "生成器标识"),
    ("kicad_pcb/generator_version", "生成器版本"),
    ("kicad_pcb/general", "通用设置"),
    ("kicad_pcb/paper", "图纸设置"),
    ("kicad_pcb/title_block", "标题栏"),
    ("kicad_pcb/layers", "层表本身由 layers 段表达"),
    (
        "kicad_pcb/setup",
        "设计规则设置（Stage 3 由 rules.toml 承担）",
    ),
    (
        "kicad_pcb/net",
        "网表来源混合（声明表 + 引用），条目数不等于网数；网的变化由 nets 段体现",
    ),
    ("kicad_pcb/net_class", "net class 尚未建模"),
    ("kicad_pcb/property", "板级属性"),
    ("kicad_pcb/embedded_fonts", "内嵌字体"),
    ("kicad_pcb/uuid", "板级 id"),
    (
        "kicad_pcb/group",
        "分组容器：成员是同级图元，已按各自类型解析",
    ),
    (
        "footprint/group",
        "分组容器：成员是同级图元，已按各自类型解析",
    ),
    ("footprint/at", "位姿，已由 Footprint::at/rotation 表达"),
    ("footprint/layer", "层，已由 Footprint::layer 表达"),
    ("footprint/uuid", "id，已由 Footprint::id 表达"),
    (
        "footprint/property",
        "属性，Reference/Value 已提到 Footprint 字段",
    ),
    ("footprint/attr", "装配属性，尚未建模"),
    ("footprint/model", "3D 模型，尚未建模"),
    ("footprint/path", "原理图路径，尚未建模"),
    ("footprint/sheetname", "图纸名，尚未建模"),
    ("footprint/sheetfile", "图纸文件，尚未建模"),
    ("footprint/descr", "描述"),
    ("footprint/tags", "标签"),
    ("footprint/locked", "锁定标记"),
    ("footprint/net_tie_pad_groups", "网络绑定组，尚未建模"),
    ("footprint/private_layers", "私有层，尚未建模"),
    ("footprint/embedded_fonts", "内嵌字体标记"),
    (
        "footprint/duplicate_pad_numbers_are_jumpers",
        "焊盘号复用策略标记",
    ),
    ("footprint/units", "单位设置（全项目统一纳米，不保留）"),
    ("footprint/clearance", "局部间距，尚未建模"),
    ("footprint/zone_connect", "铺铜连接方式，尚未建模"),
    ("footprint/solder_mask_margin", "阻焊余量，尚未建模"),
    ("footprint/solder_paste_margin", "锡膏余量，尚未建模"),
    (
        "footprint/solder_paste_margin_ratio",
        "锡膏余量比例，尚未建模",
    ),
    ("pad/uuid", "id，已由 Pad::id 表达"),
    ("pad/at", "位姿，已由 Pad::offset 表达"),
    ("pad/size", "尺寸，已由 Pad::size 表达"),
    ("pad/layers", "层，已由 Pad::layers 表达"),
    ("pad/net", "网络，已由 Pad::net 表达"),
    ("pad/pinfunction", "引脚功能名未建模"),
    ("pad/pintype", "引脚电气类型未建模"),
    ("pad/die_length", "芯片裸片长度未建模"),
    ("pad/zone_connect", "铺铜连接方式未建模"),
    ("pad/thermal_bridge_angle", "热焊盘角度未建模"),
    ("pad/thermal_bridge_width", "热焊盘辐条宽度未建模"),
    ("pad/thermal_gap", "热焊盘间隙未建模"),
    ("pad/teardrops", "泪滴标记未建模（泪滴几何在 Stage 3 补）"),
    ("pad/tenting", "阻焊覆盖标记未建模"),
    ("pad/thermal_width", "热焊盘宽度未建模"),
    ("pad/solder_mask_margin", "阻焊余量未建模"),
    ("pad/solder_paste_margin", "锡膏余量未建模"),
    ("pad/solder_paste_margin_ratio", "锡膏余量比例未建模"),
    ("pad/clearance", "局部间距未建模"),
    ("pad/remove_unused_layers", "去除未用层标记未建模"),
    ("pad/keep_end_layers", "保留端层标记未建模"),
    ("pad/locked", "锁定标记未建模"),
];

impl Census {
    /// 用源文件、解析结果与解析过程中丢弃的项，算出对账表。
    ///
    /// `dropped` 的键与 [`Census::rows`] 一致（例如 `kicad_pcb/gr_line`），
    /// 计为 `skipped`：它们已经写进降级报告，不是静默丢弃。
    #[must_use]
    pub fn build(root: &Sexp, doc: &Document, dropped: &BTreeMap<String, usize>) -> Self {
        let source = source_counts(root);
        let parsed = parsed_counts(doc);

        let skipped: BTreeMap<&str, &str> = SKIPPED.iter().copied().collect();
        let ignored: BTreeMap<&str, &str> = IGNORED.iter().copied().collect();

        let mut rows: BTreeMap<String, Row> = BTreeMap::new();

        for (key, n) in &source {
            rows.entry(key.clone()).or_default().source = *n;
        }
        for (key, n) in &parsed {
            let row = rows.entry(key.clone()).or_default();
            row.parsed = *n;
        }
        for (key, n) in dropped {
            let row = rows.entry(key.clone()).or_default();
            row.skipped += *n;
        }

        // 声明为「跳过」或「不建模」的，全部计入各自桶。
        // 它们的个数直接取源文件计数 —— 声明即覆盖，不必逐个记账。
        for (key, row) in &mut rows {
            let residual = row.source.saturating_sub(row.parsed + row.skipped);
            if skipped.contains_key(key.as_str()) {
                row.skipped += residual;
            } else if ignored.contains_key(key.as_str()) {
                row.ignored += residual;
            }
        }

        Self { rows }
    }

    /// 全部行，按 key 有序。
    pub fn rows(&self) -> impl Iterator<Item = (&str, &Row)> {
        self.rows.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// 源文件有、但没交代清楚的元素。空表示对账通过。
    ///
    /// 返回 `(key, 差额)`，差额为正表示有元素被吞掉，为负表示模型里多出东西。
    #[must_use]
    pub fn unaccounted(&self) -> Vec<(String, i64)> {
        self.rows
            .iter()
            .filter(|(_, r)| !r.is_balanced())
            .map(|(k, r)| {
                let source = i64::try_from(r.source).unwrap_or(i64::MAX);
                let accounted = i64::try_from(r.accounted()).unwrap_or(i64::MAX);
                (k.clone(), source.saturating_sub(accounted))
            })
            .collect()
    }

    /// 对账是否通过。
    #[must_use]
    pub fn is_balanced(&self) -> bool {
        self.rows.values().all(Row::is_balanced)
    }

    /// 人类可读的降级报告。空表示无损。
    #[must_use]
    pub fn degradations(&self) -> Vec<String> {
        let known: BTreeMap<&str, &str> = SKIPPED.iter().copied().collect();
        let mut out = Vec::new();
        for (key, row) in &self.rows {
            if row.skipped == 0 {
                continue;
            }
            let Some((_, head)) = key.split_once('/') else {
                continue;
            };
            let reason = known
                .get(key.as_str())
                .copied()
                .unwrap_or("无法解析，已丢弃");
            out.push(format!("{} 个 `{head}`：{reason}", row.skipped));
        }
        out
    }
}

// ---------------------------------------------------------------- 源文件计数

/// 各类元素的源文件个数。只下潜到会丢数据的三层：板、封装、焊盘。
fn source_counts(root: &Sexp) -> BTreeMap<String, usize> {
    let mut m: BTreeMap<String, usize> = BTreeMap::new();
    let Some(items) = root.as_list() else {
        return m;
    };

    for e in items.iter().skip(1) {
        let Some(head) = e.head() else { continue };
        // `(net 0 "")` 是「无网络」占位，不是网表项
        if head == "net" && is_null_net(e) {
            continue;
        }
        *m.entry(format!("kicad_pcb/{}", canon(head))).or_default() += 1;
    }

    for fp in items
        .iter()
        .filter(|e| matches!(e.head(), Some("footprint" | "module")))
    {
        let Some(kids) = fp.as_list() else { continue };
        for e in kids.iter().skip(1) {
            let Some(head) = e.head() else { continue };
            *m.entry(format!("footprint/{head}")).or_default() += 1;
        }
        for pad in kids
            .iter()
            .filter(|e| e.head() == Some("pad"))
            .filter_map(Sexp::as_list)
        {
            for e in pad.iter().skip(1) {
                let Some(head) = e.head() else { continue };
                *m.entry(format!("pad/{head}")).or_default() += 1;
            }
        }
    }

    m
}

/// 旧格式用 `module`，新格式用 `footprint`，对账时视为同一类。
fn canon(head: &str) -> &str {
    if head == "module" { "footprint" } else { head }
}

fn is_null_net(e: &Sexp) -> bool {
    let Some(items) = e.as_list() else {
        return false;
    };
    // (net 0 "") 或 (net "") —— 无名字的 0 号网
    items
        .get(2)
        .and_then(Sexp::as_text)
        .is_none_or(str::is_empty)
}

// ---------------------------------------------------------------- 模型计数

/// 从模型反推各元素个数。
///
/// 刻意不从解析器里手工计数：手工计数会和解析器一起错。
/// 这里只看「模型里到底有什么」，与解析代码是两条独立路径。
fn parsed_counts(doc: &Document) -> BTreeMap<String, usize> {
    let mut m: BTreeMap<String, usize> = BTreeMap::new();

    bump(&mut m, "kicad_pcb/footprint", doc.footprints.len());
    bump(&mut m, "kicad_pcb/via", doc.vias.len());
    bump(&mut m, "kicad_pcb/zone", doc.zones.len());
    bump(
        &mut m,
        "kicad_pcb/segment",
        doc.tracks
            .iter()
            .filter(|t| matches!(t.kind, TrackKind::Line { .. }))
            .count(),
    );
    bump(
        &mut m,
        "kicad_pcb/arc",
        doc.tracks.iter().filter(|t| t.is_arc()).count(),
    );

    count_graphics(&mut m, "kicad_pcb", doc.graphics.iter().map(|g| &g.kind));
    count_graphics(
        &mut m,
        "footprint",
        doc.footprints
            .iter()
            .flat_map(|f| f.graphics.iter().map(|g| &g.kind)),
    );

    bump(&mut m, "kicad_pcb/gr_text", doc.texts.len());
    bump(
        &mut m,
        "footprint/fp_text",
        doc.footprints.iter().map(|f| f.texts.len()).sum(),
    );
    bump(
        &mut m,
        "footprint/property",
        doc.footprints.iter().map(|f| f.properties.len()).sum(),
    );
    bump(
        &mut m,
        "footprint/pad",
        doc.footprints.iter().map(|f| f.pads.len()).sum(),
    );
    for p in doc.footprints.iter().flat_map(|f| &f.pads) {
        let g = &p.geometry;
        for (key, present) in [
            ("pad/rect_delta", g.rect_delta.is_some()),
            ("pad/chamfer", !g.chamfer.is_empty()),
            ("pad/chamfer_ratio", g.chamfer_ratio.is_some()),
            ("pad/options", g.custom_options.is_some()),
            ("pad/primitives", g.primitives.is_some()),
        ] {
            bump(&mut m, key, usize::from(present));
        }
    }
    bump(
        &mut m,
        "pad/roundrect_rratio",
        doc.footprints
            .iter()
            .flat_map(|f| &f.pads)
            .filter(|p| p.roundrect_rratio.is_some())
            .count(),
    );
    bump(
        &mut m,
        "pad/drill",
        doc.footprints
            .iter()
            .flat_map(|f| &f.pads)
            .filter(|p| p.drill.is_some())
            .count(),
    );

    m
}

fn bump(m: &mut BTreeMap<String, usize>, key: &str, n: usize) {
    if n > 0 {
        *m.entry(key.to_string()).or_default() += n;
    }
}

/// 图形按 `GraphicKind` 回到它来自的 S 表达式头，一一对应。
fn count_graphics<'a>(
    m: &mut BTreeMap<String, usize>,
    level: &str,
    kinds: impl Iterator<Item = &'a GraphicKind>,
) {
    let tail = |k: &GraphicKind| match k {
        GraphicKind::Line { .. } => "line",
        GraphicKind::Rect { .. } => "rect",
        GraphicKind::Circle { .. } => "circle",
        GraphicKind::Arc { .. } => "arc",
        GraphicKind::Poly { .. } => "poly",
    };
    for kind in kinds {
        let head = if level == "kicad_pcb" { "gr" } else { "fp" };
        *m.entry(format!("{level}/{head}_{}", tail(kind)))
            .or_default() += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kicad;
    use std::collections::BTreeMap as Map;

    /// 一块最小的、各项都解析得到的板子，对账必须通过。
    #[test]
    fn balanced_minimal_board() {
        let src = r#"
(kicad_pcb
  (version 20260206)
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (footprint "R:R_0603" (layer "F.Cu") (at 0 0)
    (property "Reference" "R1")
    (fp_line (start 0 0) (end 1 1) (stroke (width 0.1)) (layer "F.Cu"))
    (pad "1" thru_hole circle (at 0 0) (size 1 1) (drill 0.5) (layers "*.Cu"))
  )
  (segment (start 0 0) (end 1 1) (width 0.2) (layer "F.Cu") (net "GND"))
)
"#;
        let report = kicad::parse(src, "t").unwrap();
        assert!(
            report.census.is_balanced(),
            "{:?}",
            report.census.unaccounted()
        );
    }

    /// 模型里少一个图形，对账必须报告 —— 这正是旧代码的 bug 形态。
    #[test]
    fn detects_dropped_element() {
        let src = r#"
(kicad_pcb
  (version 20260206)
  (layers (0 "F.Cu" signal))
  (footprint "R:R" (layer "F.Cu") (at 0 0)
    (fp_line (start 0 0) (end 1 1) (stroke (width 0.1)) (layer "F.Cu"))
    (fp_line (start 1 1) (end 2 2) (stroke (width 0.1)) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu"))
  )
)
"#;
        let report = kicad::parse(src, "t").unwrap();
        assert_eq!(
            report.doc.footprints[0].graphics.len(),
            2,
            "两条 fp_line 都应进模型"
        );

        // 手动少放一条，模拟解析器吞数据
        let mut doc = report.doc.clone();
        doc.footprints[0].graphics.pop();
        let census = Census::build(&crate::sexp::parse(src).unwrap(), &doc, &Map::new());
        let bad = census.unaccounted();
        assert_eq!(bad.len(), 1, "{bad:?}");
        assert_eq!(bad[0].0, "footprint/fp_line");
        assert_eq!(bad[0].1, 1);
    }

    /// 认得但没实现的元素要进降级报告，且算已交代。
    #[test]
    fn skipped_elements_are_reported() {
        let src = r#"
(kicad_pcb
  (version 20260206)
  (layers (0 "F.Cu" signal) (25 "Edge.Cuts" user))
  (dimension 1 (at 0 0) (layer "Edge.Cuts"))
  (gr_line (start 0 0) (end 1 0) (stroke (width 0.1)) (layer "Edge.Cuts"))
)
"#;
        let report = kicad::parse(src, "t").unwrap();
        assert!(
            report.census.is_balanced(),
            "{:?}",
            report.census.unaccounted()
        );
        assert!(
            report.degradations.iter().any(|d| d.contains("dimension")),
            "{:?}",
            report.degradations
        );
    }

    /// 完全不认识的元素不能被当成"没有"，必须是未交代。
    #[test]
    fn unknown_element_is_unaccounted() {
        let src = r#"
(kicad_pcb
  (version 20260206)
  (layers (0 "F.Cu" signal))
  (some_future_thing 1 2 3)
)
"#;
        let report = kicad::parse(src, "t").unwrap();
        assert!(!report.census.is_balanced());
        assert_eq!(
            report.census.unaccounted()[0].0,
            "kicad_pcb/some_future_thing"
        );
    }
}
