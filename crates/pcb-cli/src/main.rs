//! pcb 支持独立批处理、CI 及连接运行中的桌面会话。
//!
//! CLI 必须能独立工作，不要求 GUI 在跑（AGENT.md §10）。

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod commands;
mod comparison;
mod desktop;
mod gate;
mod history;
mod layout;
mod operations;
mod probe;
mod project;
mod scene;
mod workbench;
use clap::{Parser, Subcommand};
use pcb_io::ImportReport;
use pcb_ir::{Document, LayerId};
use pcb_render::raster::Theme;

#[derive(Debug, Parser)]
#[command(name = "pcb", version, about = "PCBCraft 命令行")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// 打开工程并打印概要
    Summary {
        /// 工程路径
        path: PathBuf,
    },
    /// 以归一化文本 dump 解析结果，用于对拍
    Dump {
        /// 工程路径
        path: PathBuf,
    },
    /// 对目录下的板子跑不变量检查，并比对快照
    Conform {
        /// 板子目录
        dir: PathBuf,
        /// 快照目录；省略则只做检查不比对
        #[arg(long)]
        expected: Option<PathBuf>,
        /// 覆盖写入快照
        #[arg(long)]
        update: bool,
    },
    /// 跑 DRC
    Drc {
        /// 工程路径
        path: PathBuf,
        /// 以 JSON 输出
        #[arg(long)]
        json: bool,
    },
    /// 二维与三维渲染、装配检查、仿真场和视频
    Render {
        /// 工程路径
        path: PathBuf,
        /// 区域：x0,y0,x1,y1（纳米），省略则整板
        #[arg(long)]
        bbox: Option<String>,
        /// 输出最长边（像素）
        #[arg(long, default_value_t = 1600, visible_alias = "width")]
        size: u32,
        /// 同时绘制正面、背面和内层。
        #[arg(long)]
        all_layers: bool,
        /// 输出文件
        #[arg(long)]
        out: PathBuf,
    },
    /// 解析 → 写出 → 再解析，检查模型是否原样往返
    Roundtrip {
        /// 工程路径
        path: PathBuf,
    },
    /// 解析后写回 `.kicad_pcb`
    Write {
        /// 工程路径
        path: PathBuf,
        /// 输出文件
        #[arg(long)]
        out: PathBuf,
    },
    /// 调用原生方法或逐行处理 JSON 请求
    Design(commands::Design),
    /// 按命令组或方法名查看操作、参数与权限
    Commands(commands::List),
}

fn main() -> ExitCode {
    let cli = match commands::parse() {
        Ok(cli) => cli,
        Err(error) => return workbench::status(Err(error)),
    };
    match cli.cmd {
        Cmd::Summary { path } => run_one(&path, print_summary),
        Cmd::Dump { path } => run_one(&path, print_dump),
        Cmd::Conform {
            dir,
            expected,
            update,
        } => conform(&dir, expected.as_deref(), update),
        Cmd::Roundtrip { path } => roundtrip(&path),
        Cmd::Write { path, out } => write_board(&path, &out),
        Cmd::Drc { path, json } => workbench::board_drc(&path, json),
        Cmd::Render {
            path,
            bbox,
            size,
            out,
            all_layers,
        } => render(&path, bbox.as_deref(), size, &out, all_layers),
        Cmd::Design(args) => workbench::status(workbench::design(&args)),
        Cmd::Commands(args) => workbench::status(commands::list(&args)),
    }
}

fn run_one(path: &Path, f: fn(&ImportReport) -> std::io::Result<()>) -> ExitCode {
    match pcb_io::read_kicad_pcb(path) {
        Ok(report) => {
            for d in &report.degradations {
                eprintln!("注意: {d}");
            }
            match f(&report) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("写入失败: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            ExitCode::FAILURE
        }
    }
}

// ---------------------------------------------------------------- conform

#[derive(Debug, Default)]
struct Stats {
    errors: usize,
    warnings: usize,
    mismatches: usize,
    roundtrip_failures: usize,
    parse_failures: usize,
}

impl Stats {
    fn failed(&self) -> bool {
        self.parse_failures + self.errors + self.mismatches + self.roundtrip_failures > 0
    }
}

fn conform(dir: &Path, expected: Option<&Path>, update: bool) -> ExitCode {
    if update && expected.is_none() {
        eprintln!("--update 没有意义：没有 --expected 就没有快照可写");
        return ExitCode::FAILURE;
    }

    let boards = match collect_boards(dir) {
        Ok(b) if !b.is_empty() => b,
        Ok(_) => {
            eprintln!("{} 下没有 .kicad_pcb", dir.display());
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("读不了 {}: {e}", dir.display());
            return ExitCode::FAILURE;
        }
    };

    let mut stats = Stats::default();
    for path in &boards {
        check_one(path, expected, update, &mut stats);
    }

    println!(
        "\n{} 块板子：{} 解析失败，{} 错误，{} 警告，{} 快照不符，{} 往返不符",
        boards.len(),
        stats.parse_failures,
        stats.errors,
        stats.warnings,
        stats.mismatches,
        stats.roundtrip_failures
    );

    if stats.failed() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn collect_boards(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut boards: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "kicad_pcb"))
        .collect();
    boards.sort();
    Ok(boards)
}

fn check_one(path: &Path, expected: Option<&Path>, update: bool, stats: &mut Stats) {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unnamed");
    println!("{stem}");

    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            println!("  读取失败: {e}");
            stats.parse_failures += 1;
            return;
        }
    };
    let Some(report) = load(&src, stem, stats) else {
        return;
    };

    print_counts(&report.doc);
    check_invariants(&report.doc, stats);
    check_census(&report, stats);
    for d in &report.degradations {
        println!("  降级: {d}");
    }

    if let Some(dir) = expected {
        snapshot(&report, stem, dir, update, stats);
    }

    check_render(&report, stats);
    check_roundtrip(&src, stem, stats);
}

/// 渲染冒烟检查：几何能不能变成绘制指令。
///
/// 不落盘、不比像素，只证明「这块板画得出来」——渲染管线崩了要在这里红，
/// 而不是等到有人手动跑 `pcb render`。
fn check_render(report: &ImportReport, stats: &mut Stats) {
    let list = pcb_render::build::draw_list_with_fills(&report.doc, &report.zone_fills);
    let n = list.item_count();
    if n == 0 {
        stats.errors += 1;
        println!("  渲染: 没有生成任何图元");
        return;
    }
    let (w, h) = list.bounds.size();
    println!(
        "  渲染: {} 个图元，{} 层，包围盒 {}×{} µm",
        n,
        list.layers.len(),
        w.raw() / 1000,
        h.raw() / 1000
    );
}

/// 往返：解析 → 写出 → 再解析。
///
/// 对账只能证明「没漏」，快照只能证明「没变」，往返才证明
/// 「读进来的东西能原样写出去」—— 写出器漏字段同样会丢数据。
fn check_roundtrip(src: &str, stem: &str, stats: &mut Stats) {
    match pcb_io::roundtrip::check(src, stem) {
        Ok(d) if d.is_empty() => println!("  往返: 一致"),
        Ok(d) => {
            stats.roundtrip_failures += 1;
            for line in d.iter().take(5) {
                println!("  往返不符: {line}");
            }
            if d.len() > 5 {
                println!("  往返不符: …还有 {} 处", d.len() - 5);
            }
        }
        Err(e) => {
            stats.roundtrip_failures += 1;
            println!("  往返: 写出的文件读不回来（{e}）");
        }
    }
}

/// 对账：源文件里的元素是否都被交代清楚。
///
/// 这一条才是「解析器有没有吞数据」的判据。快照只能发现变化。
fn check_census(report: &ImportReport, stats: &mut Stats) {
    let bad = report.census.unaccounted();
    if bad.is_empty() {
        println!("  对账: 通过（{} 类元素）", report.census.rows().count());
        return;
    }

    for (key, delta) in bad {
        stats.errors += 1;
        if delta > 0 {
            println!("  对账不符 [{key}]: 源文件比模型多 {delta} 个 —— 解析器吞了数据");
        } else {
            println!("  对账不符 [{key}]: 模型比源文件多 {} 个", -delta);
        }
    }
}

fn load(src: &str, stem: &str, stats: &mut Stats) -> Option<ImportReport> {
    match pcb_io::kicad::parse(src, stem) {
        Ok(r) => Some(r),
        Err(e) => {
            println!("  解析失败: {e}");
            stats.parse_failures += 1;
            None
        }
    }
}

fn print_counts(doc: &Document) {
    let pads: usize = doc.footprints.iter().map(|f| f.pads.len()).sum();
    println!(
        "  layers {}  nets {}  footprints {}  pads {}  tracks {}  vias {}",
        doc.layers.len(),
        doc.nets.len(),
        doc.footprints.len(),
        pads,
        doc.tracks.len(),
        doc.vias.len()
    );
}

fn check_invariants(doc: &Document, stats: &mut Stats) {
    let issues = pcb_core::check::document(doc);
    if issues.is_empty() {
        println!("  检查: 通过");
        return;
    }

    let mut by_code: BTreeMap<&str, usize> = BTreeMap::new();
    for i in &issues {
        *by_code.entry(i.code).or_default() += 1;
        if i.severity == pcb_core::check::Severity::Error {
            stats.errors += 1;
            println!("  错误 [{}] {}", i.code, i.message);
        } else {
            stats.warnings += 1;
        }
    }

    let warns: Vec<String> = by_code
        .iter()
        .filter(|(c, _)| c.starts_with('W'))
        .map(|(c, n)| format!("{c} x{n}"))
        .collect();
    if warns.is_empty() {
        println!("  检查: 有错误");
    } else {
        println!("  检查: 警告 {}", warns.join(", "));
    }
}

fn snapshot(report: &ImportReport, stem: &str, dir: &Path, update: bool, stats: &mut Stats) {
    let path = dir.join(format!("{stem}.dump.txt"));

    let mut buf = Vec::new();
    if write_dump(report, &mut buf).is_err() {
        println!("  快照: 生成失败");
        stats.mismatches += 1;
        return;
    }

    if update {
        let res = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, &buf));
        match res {
            Ok(()) => println!("  快照: 已写入 {}", path.display()),
            Err(e) => {
                println!("  快照: 写入失败 {e}");
                stats.mismatches += 1;
            }
        }
        return;
    }

    match std::fs::read(&path) {
        Ok(old) if old == buf => println!("  快照: 一致"),
        Ok(_) => {
            println!("  快照: 与 {} 不一致", path.display());
            stats.mismatches += 1;
        }
        Err(_) => {
            println!("  快照: 缺少 {}（用 --update 生成）", path.display());
            stats.mismatches += 1;
        }
    }
}

// ---------------------------------------------------------------- 输出

fn role(kind: pcb_ir::LayerKind) -> &'static str {
    use pcb_ir::LayerKind as K;
    match kind {
        K::Copper => "copper",
        K::Dielectric => "dielectric",
        K::Silkscreen => "silkscreen",
        K::SolderMask => "soldermask",
        K::Other => "other",
    }
}

fn layer_name(doc: &Document, id: LayerId) -> String {
    doc.layers
        .iter()
        .find(|l| l.id == id)
        .map_or_else(|| format!("<layer {}>", id.0), |l| l.name.clone())
}

fn net_name(doc: &Document, id: Option<pcb_ir::EntityId>) -> String {
    id.and_then(|i| doc.net_name(i))
        .unwrap_or("<none>")
        .to_string()
}

fn print_summary(report: &ImportReport) -> std::io::Result<()> {
    let doc = &report.doc;
    let mut w = std::io::stdout().lock();
    let pads: usize = doc.footprints.iter().map(|f| f.pads.len()).sum();
    writeln!(w, "name:       {}", doc.name)?;
    writeln!(w, "layers:     {}", doc.layers.len())?;
    writeln!(w, "nets:       {}", doc.nets.len())?;
    writeln!(w, "footprints: {}", doc.footprints.len())?;
    writeln!(w, "pads:       {pads}")?;
    writeln!(w, "tracks:     {}", doc.tracks.len())?;
    writeln!(w, "vias:       {}", doc.vias.len())?;
    Ok(())
}

fn print_dump(report: &ImportReport) -> std::io::Result<()> {
    let mut w = std::io::stdout().lock();
    write_dump(report, &mut w)
}

/// 归一化文本形式。确定性的：同样的输入必然产生同样的字节。
fn write_dump(report: &ImportReport, out: &mut dyn std::io::Write) -> std::io::Result<()> {
    let doc = &report.doc;
    writeln!(out, "# pcbcraft dump v1")?;
    writeln!(out, "source: kicad_pcb")?;
    writeln!(out, "name: {}", doc.name)?;
    writeln!(out, "layers: {}", doc.layers.len())?;
    writeln!(out, "nets: {}", doc.nets.len())?;
    writeln!(out, "footprints: {}", doc.footprints.len())?;
    writeln!(out, "tracks: {}", doc.tracks.len())?;
    writeln!(out, "vias: {}", doc.vias.len())?;

    writeln!(out, "\n## layers")?;
    for l in &doc.layers {
        writeln!(out, "{} {} {}", l.id.0, l.name, role(l.kind))?;
    }

    // net 顺序按名字排序：解析顺序取决于引用出现次序，不稳定
    writeln!(out, "\n## nets")?;
    let mut names: Vec<&str> = doc.nets.iter().map(|n| n.name.as_str()).collect();
    names.sort_unstable();
    for n in names {
        writeln!(out, "{n}")?;
    }

    writeln!(out, "\n## footprints")?;
    for f in &doc.footprints {
        writeln!(
            out,
            "{} {} at={},{} rot={} layer={} pads={}",
            f.reference,
            f.library,
            f.at.x.raw(),
            f.at.y.raw(),
            f.rotation.millideg(),
            layer_name(doc, f.layer),
            f.pads.len()
        )?;
    }

    writeln!(out, "\n## tracks")?;
    for t in &doc.tracks {
        let geom = match &t.kind {
            pcb_ir::TrackKind::Line { start, end } => {
                format!("{} {}", point_str(start), point_str(end))
            }
            pcb_ir::TrackKind::Arc { start, mid, end } => format!(
                "arc {} {} {}",
                point_str(start),
                point_str(mid),
                point_str(end)
            ),
        };
        writeln!(
            out,
            "{} {} w={} net={}",
            layer_name(doc, t.layer),
            geom,
            t.width.raw(),
            net_name(doc, t.net)
        )?;
    }

    writeln!(out, "\n## vias")?;
    for v in &doc.vias {
        writeln!(
            out,
            "{},{} drill={} dia={} {}->{} net={}",
            v.at.x.raw(),
            v.at.y.raw(),
            v.drill.raw(),
            v.diameter.raw(),
            layer_name(doc, v.from),
            layer_name(doc, v.to),
            net_name(doc, v.net)
        )?;
    }

    writeln!(out, "\n## zones")?;
    for z in &doc.zones {
        let layers: Vec<String> = z.layers.iter().map(|l| layer_name(doc, *l)).collect();
        writeln!(
            out,
            "{} net={} priority={} pts={}",
            layers.join(","),
            net_name(doc, z.net),
            z.priority,
            z.outline.len()
        )?;
    }

    writeln!(out, "\n## graphics")?;
    for g in &doc.graphics {
        writeln!(
            out,
            "{} w={} {}",
            layer_name(doc, g.layer),
            g.width.raw(),
            describe_graphic(&g.kind)
        )?;
    }

    write_properties(doc, out)?;
    write_texts(doc, out)?;
    write_pads(doc, out)?;
    write_footprint_graphics(doc, out)?;
    write_census(report, out)?;

    Ok(())
}

/// 焊盘逐条落盘：少了几个靠对账抓，改了什么靠这里抓。
fn write_pads(doc: &Document, out: &mut dyn std::io::Write) -> std::io::Result<()> {
    writeln!(out, "\n## pads")?;
    for f in &doc.footprints {
        for p in &f.pads {
            let layers: Vec<String> = p
                .layers
                .iter()
                .map(|l| match l {
                    pcb_ir::LayerSpec::Layer(id) => layer_name(doc, *id),
                    pcb_ir::LayerSpec::Wildcard(w) => w.clone(),
                })
                .collect();
            let drill = match &p.drill {
                Some(d) => format!(
                    "{}x{}@{},{}",
                    d.size.0.raw(),
                    d.size.1.raw(),
                    d.offset.x.raw(),
                    d.offset.y.raw()
                ),
                None => "-".to_string(),
            };
            writeln!(
                out,
                "{}#{} {} at={},{} rot={} size={}x{} rratio={} drill={} layers={} net={}",
                f.reference,
                p.number,
                pad_shape(&p.shape),
                p.offset.x.raw(),
                p.offset.y.raw(),
                p.rotation.millideg(),
                p.size.0.raw(),
                p.size.1.raw(),
                p.roundrect_rratio
                    .map_or_else(|| "-".to_string(), |r| r.to_string()),
                drill,
                layers.join("|"),
                net_name(doc, p.net)
            )?;
        }
    }
    Ok(())
}

fn write_footprint_graphics(doc: &Document, out: &mut dyn std::io::Write) -> std::io::Result<()> {
    writeln!(out, "\n## footprint-graphics")?;
    for f in &doc.footprints {
        for g in &f.graphics {
            writeln!(
                out,
                "{} {} w={} {}",
                f.reference,
                layer_name(doc, g.layer),
                g.width.raw(),
                describe_graphic(&g.kind)
            )?;
        }
    }
    Ok(())
}

/// 对账表与降级项进快照：任何一条变化都是可见的 diff。
fn write_census(report: &ImportReport, out: &mut dyn std::io::Write) -> std::io::Result<()> {
    writeln!(out, "\n## census")?;
    for (key, row) in report.census.rows() {
        writeln!(
            out,
            "{key} source={} parsed={} skipped={} ignored={}",
            row.source, row.parsed, row.skipped, row.ignored
        )?;
    }

    writeln!(out, "\n## degradations")?;
    if report.degradations.is_empty() {
        writeln!(out, "(none)")?;
    }
    for d in &report.degradations {
        writeln!(out, "- {d}")?;
    }
    Ok(())
}

/// 位号与值的落点。
///
/// 进快照是因为往返查不出解析错误：往返比的是「我们解析的结果」和
/// 「我们解析另一份的结果」，两边一起错就永远一致。
fn write_properties(doc: &Document, out: &mut dyn std::io::Write) -> std::io::Result<()> {
    writeln!(out, "\n## properties")?;
    for f in &doc.footprints {
        for p in &f.properties {
            let layer = p
                .layer
                .map_or_else(|| "-".to_string(), |l| layer_name(doc, l));
            writeln!(
                out,
                "{} {} {}={} at={},{} rot={} size={}x{} th={} align={}{}",
                f.reference,
                layer,
                p.key,
                quote_text(&p.value),
                p.at.x.raw(),
                p.at.y.raw(),
                p.rotation.millideg(),
                p.text_size.0.raw(),
                p.text_size.1.raw(),
                p.text_thickness.raw(),
                align_code(p.h_align, p.v_align),
                if p.hidden { " hidden" } else { "" }
            )?;
        }
    }
    Ok(())
}

/// 文字段。板级文字在前、封装内文字在后，顺序稳定，快照才对得上。
fn write_texts(doc: &Document, out: &mut dyn std::io::Write) -> std::io::Result<()> {
    writeln!(out, "\n## texts")?;
    for t in &doc.texts {
        writeln!(
            out,
            "{} at={},{} rot={} size={}x{} th={} {}",
            layer_name(doc, t.layer),
            t.at.x.raw(),
            t.at.y.raw(),
            t.rotation.millideg(),
            t.size.0.raw(),
            t.size.1.raw(),
            t.thickness.raw(),
            describe_text(t)
        )?;
    }
    for f in &doc.footprints {
        for t in &f.texts {
            writeln!(
                out,
                "{} {} at={},{} rot={} size={}x{} th={} {}",
                f.reference,
                layer_name(doc, t.layer),
                t.at.x.raw(),
                t.at.y.raw(),
                t.rotation.millideg(),
                t.size.0.raw(),
                t.size.1.raw(),
                t.thickness.raw(),
                describe_text(t)
            )?;
        }
    }

    Ok(())
}

/// 对齐的短码：水平用 L/C/R，垂直用 T/C/B。
fn align_code(h: pcb_ir::HAlign, v: pcb_ir::VAlign) -> String {
    use pcb_ir::{HAlign as H, VAlign as V};
    let h = match h {
        H::Left => "L",
        H::Center => "C",
        H::Right => "R",
    };
    let v = match v {
        V::Top => "T",
        V::Center => "C",
        V::Bottom => "B",
    };
    format!("{h}{v}")
}

fn describe_text(t: &pcb_ir::Text) -> String {
    let flags = match (t.hidden, t.mirrored) {
        (true, true) => " hidden mirror",
        (true, false) => " hidden",
        (false, true) => " mirror",
        (false, false) => "",
    };
    format!(
        "{}kind={} align={}{}",
        quote_text(&t.text),
        t.kind,
        align_code(t.h_align, t.v_align),
        flags
    )
}

fn quote_text(s: &str) -> String {
    format!("\"{s}\"")
}

fn pad_shape(shape: &pcb_ir::PadShape) -> String {
    use pcb_ir::PadShape as S;
    match shape {
        S::Circle => "circle".into(),
        S::Rect => "rect".into(),
        S::RoundRect => "roundrect".into(),
        S::Oval => "oval".into(),
        S::Trapezoid => "trapezoid".into(),
        S::Custom => "custom".into(),
        S::Unknown(s) => format!("unknown({s})"),
    }
}

/// 图形的单行描述。dump 要对拍，所以格式必须稳定。
fn describe_graphic(kind: &pcb_ir::GraphicKind) -> String {
    use pcb_ir::GraphicKind as K;
    match kind {
        K::Line { start, end } => format!("line {}", pair(start, end)),
        K::Rect { start, end } => format!("rect {}", pair(start, end)),
        K::Circle { center, end } => format!(
            "circle {},{} r={}",
            center.x.raw(),
            center.y.raw(),
            distance(*center, *end)
        ),
        K::Arc { start, mid, end } => {
            format!(
                "arc {} {} {}",
                point_str(start),
                point_str(mid),
                point_str(end)
            )
        }
        K::Poly { points } => format!("poly pts={}", points.len()),
    }
}

fn point_str(p: &pcb_ir::Point) -> String {
    format!("{},{}", p.x.raw(), p.y.raw())
}

fn pair(a: &pcb_ir::Point, b: &pcb_ir::Point) -> String {
    format!("{} {}", point_str(a), point_str(b))
}

/// 两点距离，向下取整到纳米。
///
/// 整数牛顿迭代开方 —— 全项目不用浮点，连打印也不例外（FORMAT.md F4）。
fn distance(a: pcb_ir::Point, b: pcb_ir::Point) -> i64 {
    let dx = i128::from(a.x.raw() - b.x.raw());
    let dy = i128::from(a.y.raw() - b.y.raw());
    let sq = dx * dx + dy * dy;
    i64::try_from(isqrt(sq)).unwrap_or(i64::MAX)
}

fn isqrt(n: i128) -> i128 {
    if n <= 0 {
        return 0;
    }
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// `pcb render <file> --out <png>`：离屏渲染。
///
/// 与 wgpu 后端共用一个 [`pcb_render::DrawList`]（AGENT.md R2）：
/// 这里画出来的，就是将来界面上显示的。
fn render(path: &Path, bbox: Option<&str>, size: u32, out: &Path, all_layers: bool) -> ExitCode {
    let report = match pcb_io::read_kicad_pcb(path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };

    let theme = Theme::default();
    let mut list = pcb_render::build::draw_list_with_fills(&report.doc, &report.zone_fills);
    if !all_layers {
        list.layers
            .retain(|l| pcb_render::raster::front_layer(&report.doc, l.layer));
    }
    // 取景只看画得出来的层：fab / courtyard 这些只有图形的层会把画面撑大
    let visible = list.bounds_for(|id| theme.color(&report.doc, id).is_some());
    let bounds = if let Some(spec) = bbox {
        let Some(r) = parse_bbox(spec) else {
            eprintln!("--bbox 要写成 x0,y0,x1,y1（纳米）");
            return ExitCode::FAILURE;
        };
        r
    } else if let Some(outline) = pcb_render::build::board_outline_bounds(&report.doc) {
        outline
    } else if visible.min == visible.max {
        list.bounds
    } else {
        visible
    };
    if bounds.min == bounds.max {
        eprintln!("板子没有可渲染的内容");
        return ExitCode::FAILURE;
    }

    let view = pcb_render::raster::View::fit(bounds, size, 32);
    match pcb_render::raster::png(&list, &report.doc, &view, &theme) {
        Ok(png) => match std::fs::write(out, png) {
            Ok(()) => {
                println!(
                    "已渲染 {}（{}x{}）",
                    out.display(),
                    view.size.0,
                    view.size.1
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{}: {e}", out.display());
                ExitCode::FAILURE
            }
        },
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn parse_bbox(spec: &str) -> Option<pcb_ir::Rect> {
    let n: Vec<i64> = spec
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    if n.len() != 4 {
        return None;
    }
    Some(pcb_ir::Rect::from_points(
        pcb_ir::Point::new(n[0], n[1]),
        pcb_ir::Point::new(n[2], n[3]),
    ))
}

/// `pcb roundtrip <file>`：解析 → 写出 → 再解析。
fn roundtrip(path: &Path) -> ExitCode {
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unnamed");
    match pcb_io::roundtrip::check(&src, stem) {
        Ok(d) if d.is_empty() => {
            println!("往返一致：{stem}");
            ExitCode::SUCCESS
        }
        Ok(d) => {
            println!("往返不符：{stem}");
            for line in d {
                println!("  {line}");
            }
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            ExitCode::FAILURE
        }
    }
}

/// `pcb write <file> --out <file>`：把模型写回 `KiCad` 格式。
fn write_board(path: &Path, out: &Path) -> ExitCode {
    match pcb_io::read_kicad_pcb(path) {
        Ok(report) => {
            let text = pcb_io::kicad_write::write_report(&report);
            match std::fs::write(out, text) {
                Ok(()) => {
                    println!("已写出 {}", out.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{}: {e}", out.display());
                    ExitCode::FAILURE
                }
            }
        }
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            ExitCode::FAILURE
        }
    }
}
