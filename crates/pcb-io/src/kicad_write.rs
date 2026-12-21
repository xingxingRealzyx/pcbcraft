//! `.kicad_pcb` 写出。
//!
//! 与 [`crate::kicad`] 对称：那边读，这边写。目标是 KiCad 10（format 20260206）。
//!
//! 写出的文件必须满足两条：
//!
//! 1. **KiCad 能打开** —— 用 `kicad-cli pcb drc` 验（见 `corpus/README.md`）。
//! 2. **读回来与原模型逐字段相等** —— 见 [`crate::roundtrip`]。
//!
//! 第二条是这一层的判据。写不出来的东西，等于解析时白读了；
//! 往返对不上，说明读或写有一边在编造。

use crate::sexp::Sexp;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;

use pcb_ir::{
    Angle, Document, Drill, EntityId, Footprint, Graphic, GraphicKind, HAlign, LayerId, LayerKind,
    LayerSpec, Nm, PadShape, PadType, Point, TrackKind, VAlign,
};
use uuid::Uuid;

/// 写出的目标格式版本，与 KiCad 10 对齐。
pub const FORMAT_VERSION: &str = "20260206";

/// 把文档写成 `.kicad_pcb` 文本。
///
/// 确定性：同样的 [`Document`] 必然产生同样的字节（FORMAT.md F6）。
#[must_use]
pub fn write(doc: &Document) -> String {
    write_with_stackup(doc, Nm(1_600_000), &[], &BTreeSet::new())
}

/// Re-emit the imported physical stack alongside the planar IR. This path
/// retains multi-material sublayers without synthesizing a laminate recipe.
#[must_use]
pub fn write_report(report: &crate::ImportReport) -> String {
    let mut writer = Writer::new(&report.doc, &[]);
    writer.source = Some(&report.physical);
    writer.document(
        report.physical.thickness.unwrap_or(Nm(1_600_000)),
        &report.physical.microvias,
    );
    writer.out.buf
}

fn emit_sexp(value: &Sexp, out: &mut String) {
    match value {
        Sexp::Atom(s) => out.push_str(s),
        Sexp::Str(s) => out.push_str(&quote(s)),
        Sexp::List(items) => {
            out.push('(');
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                emit_sexp(v, out);
            }
            out.push(')');
        }
    }
}

/// Physical information provided by a native design in addition to the IR.
/// A dielectric belongs to the interval above this copper plane.
#[derive(Debug)]
pub struct StackLayer {
    pub id: LayerId,
    pub role: CopperRole,
    pub copper: Nm,
    pub dielectric: Option<(Nm, f64)>,
}

#[derive(Debug)]
pub enum CopperRole {
    Signal,
    Power,
    Mixed,
}

/// Emit a board with a physical stack and explicit microvia technology.
/// Blind and buried mechanical via types follow the layer pair.
#[must_use]
pub fn write_with_stackup(
    doc: &Document,
    thickness: Nm,
    stack: &[StackLayer],
    microvias: &BTreeSet<EntityId>,
) -> String {
    let mut w = Writer::new(doc, stack);
    w.document(thickness, microvias);
    w.out.buf
}

// ---------------------------------------------------------------- 输出缓冲

/// 带缩进的文本缓冲。KiCad 用 tab 缩进。
struct Out {
    buf: String,
    depth: usize,
}

impl Out {
    fn line(&mut self, text: &str) {
        for _ in 0..self.depth {
            self.buf.push('\t');
        }
        self.buf.push_str(text);
        self.buf.push('\n');
    }
}

// ---------------------------------------------------------------- 主结构

struct Writer<'a> {
    doc: &'a Document,
    stack: &'a [StackLayer],
    source: Option<&'a crate::kicad::PhysicalBoard>,
    out: Out,
    layer_name: HashMap<LayerId, &'a str>,
}

impl<'a> Writer<'a> {
    fn new(doc: &'a Document, stack: &'a [StackLayer]) -> Self {
        Self {
            doc,
            stack,
            source: None,
            out: Out {
                buf: String::new(),
                depth: 0,
            },
            layer_name: doc.layers.iter().map(|l| (l.id, l.name.as_str())).collect(),
        }
    }

    fn open(&mut self, head: &str) {
        self.out.line(&format!("({head}"));
        self.out.depth += 1;
    }

    fn close(&mut self) {
        self.out.depth -= 1;
        self.out.line(")");
    }

    fn atom(&mut self, text: &str) {
        self.out.line(text);
    }

    fn document(&mut self, thickness: Nm, microvias: &BTreeSet<EntityId>) {
        self.open("kicad_pcb");
        self.atom(&format!("(version {FORMAT_VERSION})"));
        self.atom("(generator \"pcbcraft\")");
        self.atom("(generator_version \"0.1\")");
        self.open("general");
        self.atom(&format!("(thickness {})", mm(thickness)));
        self.close();
        self.atom("(paper \"A4\")");

        self.layers();

        self.open("setup");
        if let Some(stack) = self.source.and_then(|p| p.stack.as_ref()) {
            let mut block = String::new();
            emit_sexp(stack, &mut block);
            self.atom(&block);
        } else if !self.stack.is_empty() {
            self.open("stackup");
            for (i, layer) in self.stack.iter().enumerate() {
                if let Some((gap, er)) = layer.dielectric {
                    self.open(&format!("layer \"dielectric {i}\""));
                    self.atom("(type \"dielectric\")");
                    self.atom(&format!("(thickness {})", mm(gap)));
                    self.atom(&format!("(epsilon_r {er})"));
                    self.close();
                }
                self.open(&format!("layer {}", quote(self.layer(layer.id))));
                self.atom("(type \"copper\")");
                self.atom(&format!("(thickness {})", mm(layer.copper)));
                self.close();
            }
            self.close();
        }
        self.atom("(pad_to_mask_clearance 0)");
        self.close();

        // KiCad 10 没有顶层网表：网按名字直接引用。
        // 这也意味着网序由「第一次被引用的顺序」决定，往返比对必须按集合比。

        for f in &self.doc.footprints {
            self.footprint(f);
        }
        for t in &self.doc.tracks {
            self.track(t);
        }
        for v in &self.doc.vias {
            self.via(v, microvias.contains(&v.id));
        }
        for z in &self.doc.zones {
            self.zone(z);
        }
        for t in &self.doc.texts {
            self.text(t, "gr_text", false);
        }
        for g in &self.doc.graphics {
            self.graphic(g, "gr_");
        }

        self.close();
    }

    fn layers(&mut self) {
        self.open("layers");
        let entries: Vec<String> = self
            .doc
            .layers
            .iter()
            .map(|l| {
                let kind = match l.kind {
                    LayerKind::Copper => {
                        match self.stack.iter().find(|c| c.id == l.id).map(|c| &c.role) {
                            Some(CopperRole::Power) => "power",
                            Some(CopperRole::Mixed) => "mixed",
                            _ => self.source.and_then(|p| p.layers.get(&l.name)).map_or(
                                "signal",
                                |l| match l.role.as_str() {
                                    "power" => "power",
                                    "mixed" => "mixed",
                                    "jumper" => "jumper",
                                    _ => "signal",
                                },
                            ),
                        }
                    }
                    _ => "user",
                };
                format!("({} {} {kind})", l.id.0, quote(&l.name))
            })
            .collect();
        for e in entries {
            self.atom(&e);
        }
        self.close();
    }

    fn footprint(&mut self, f: &Footprint) {
        self.open(&format!("footprint {}", quote(&f.library)));
        self.atom(&format!("(layer {})", quote(self.layer(f.layer))));
        self.atom(&format!("(uuid {})", quote_uuid(f.id)));
        self.atom(&format!(
            "(at {} {} {})",
            mm(f.at.x),
            mm(f.at.y),
            deg(f.rotation)
        ));

        for (i, p) in f.properties.iter().enumerate() {
            self.property(f, i, p);
        }
        if f.properties.is_empty() {
            // 程序化构造的文档没有字段列表：至少保证位号与值存在
            self.synth_property(f, 0, "Reference", &f.reference, "F.SilkS");
            self.synth_property(f, 1, "Value", &f.value, "F.Fab");
        }

        for t in &f.texts {
            self.text(t, "fp_text", true);
        }
        for g in &f.graphics {
            self.graphic(g, "fp_");
        }
        for p in &f.pads {
            self.pad(f, p);
        }
        self.close();
    }

    /// 一个文本字段。位置与层必须原样写出去：位号落到原点就会压住焊盘。
    fn property(&mut self, f: &Footprint, index: usize, p: &pcb_ir::Property) {
        let id = Uuid::new_v5(
            &Uuid::NAMESPACE_OID,
            format!("{}/{index}/{}", f.id.0, p.key).as_bytes(),
        );
        self.open(&format!("property {} {}", quote(&p.key), quote(&p.value)));
        self.atom(&format!(
            "(at {} {} {})",
            mm(p.at.x),
            mm(p.at.y),
            deg(p.rotation)
        ));
        if let Some(layer) = p.layer {
            self.atom(&format!("(layer {})", quote(self.layer(layer))));
        }
        self.atom(&format!("(uuid {})", quote(&id.to_string())));
        // `(hide yes)` 必须与 `effects` 同级 —— 放进 effects 里 KiCad 不认，
        // 隐藏的位号会全部显示出来，丝印压到焊盘上。
        if p.unlocked {
            self.atom("(unlocked yes)");
        }
        if p.hidden {
            self.atom("(hide yes)");
        }
        self.open("effects");
        self.open("font");
        self.atom(&format!(
            "(size {} {})",
            mm(p.text_size.0),
            mm(p.text_size.1)
        ));
        self.atom(&format!("(thickness {})", mm(p.text_thickness)));
        self.close();
        self.justify(p.mirrored, p.h_align, p.v_align);
        self.close();
        self.close();
    }

    /// `(justify ...)`：只在非缺省时写。
    fn justify(&mut self, mirrored: bool, h: HAlign, v: VAlign) {
        let mut tokens: Vec<&str> = Vec::new();
        match h {
            HAlign::Left => tokens.push("left"),
            HAlign::Right => tokens.push("right"),
            HAlign::Center => {}
        }
        match v {
            VAlign::Top => tokens.push("top"),
            VAlign::Bottom => tokens.push("bottom"),
            VAlign::Center => {}
        }
        if mirrored {
            tokens.push("mirror");
        }
        if !tokens.is_empty() {
            self.atom(&format!("(justify {})", tokens.join(" ")));
        }
    }

    fn synth_property(&mut self, f: &Footprint, index: usize, key: &str, value: &str, layer: &str) {
        let p = pcb_ir::Property {
            key: key.to_string(),
            value: value.to_string(),
            at: Point::default(),
            rotation: Angle::ZERO,
            layer: None,
            text_size: (Nm(1_000_000), Nm(1_000_000)),
            text_thickness: Nm(150_000),
            hidden: false,
            unlocked: false,
            mirrored: false,
            h_align: HAlign::Center,
            v_align: VAlign::Center,
        };
        let id = Uuid::new_v5(
            &Uuid::NAMESPACE_OID,
            format!("{}/{index}/{key}", f.id.0).as_bytes(),
        );
        self.open(&format!("property {} {}", quote(&p.key), quote(&p.value)));
        self.atom("(at 0 0 0)");
        self.atom(&format!("(layer {})", quote(layer)));
        self.atom(&format!("(uuid {})", quote(&id.to_string())));
        self.open("effects");
        self.open("font");
        self.atom("(size 1 1)");
        self.atom("(thickness 0.15)");
        self.close();
        self.close();
        self.close();
    }

    fn pad(&mut self, f: &Footprint, p: &pcb_ir::Pad) {
        self.open(&format!(
            "pad {} {} {}",
            quote(&p.number),
            pad_type(&p.r#type),
            pad_shape(&p.shape)
        ));
        if p.rotation.millideg() == 0 {
            self.atom(&format!("(at {} {})", mm(p.offset.x), mm(p.offset.y)));
        } else {
            self.atom(&format!(
                "(at {} {} {})",
                mm(p.offset.x),
                mm(p.offset.y),
                deg(p.rotation)
            ));
        }
        self.atom(&format!("(size {} {})", mm(p.size.0), mm(p.size.1)));
        if let Some(d) = &p.drill {
            self.drill(d);
        }
        if let Some(r) = p.roundrect_rratio {
            self.atom(&format!("(roundrect_rratio {})", fixed(r, 6)));
        }
        if let Some(delta) = p.geometry.rect_delta {
            self.xy("rect_delta", delta);
        }
        if let Some(ratio) = p.geometry.chamfer_ratio {
            self.atom(&format!("(chamfer_ratio {})", fixed(ratio, 6)));
        }
        if !p.geometry.chamfer.is_empty() {
            self.atom(&format!("(chamfer {})", p.geometry.chamfer.join(" ")));
        }
        if let Some(custom) = &p.geometry.custom_options {
            self.open("options");
            self.atom(if custom.rectangular_anchor {
                "(anchor rect)"
            } else {
                "(anchor circle)"
            });
            self.atom(if custom.convex_clearance {
                "(clearance convexhull)"
            } else {
                "(clearance outline)"
            });
            self.close();
        }
        if let Some(primitives) = &p.geometry.primitives {
            self.open("primitives");
            for primitive in primitives {
                self.open(&format!("gr_{}", graphic_head(&primitive.kind)));
                self.graphic_coordinates(&primitive.kind);
                self.atom(&format!("(width {})", mm(primitive.width)));
                if is_closed(&primitive.kind) {
                    self.atom(if primitive.filled {
                        "(fill yes)"
                    } else {
                        "(fill no)"
                    });
                }
                self.close();
            }
            self.close();
        }
        let layers: Vec<String> = p.layers.iter().map(|s| quote(&self.spec(s))).collect();
        self.atom(&format!("(layers {})", layers.join(" ")));
        if let Some(net) = p.net {
            self.atom(&self.net_ref(net));
        }
        self.atom(&format!("(uuid {})", quote_uuid(p.id)));
        // f 目前只为将来按封装推导缺省值保留，显式忽略避免 unused
        let _ = f;
        self.close();
    }

    fn drill(&mut self, d: &Drill) {
        let (a, b) = (d.size.0, d.size.1);
        let mut text = String::from("(drill");
        if a == b {
            let _ = write!(text, " {}", mm(a));
        } else {
            let _ = write!(text, " oval {} {}", mm(a), mm(b));
        }
        if d.offset != Point::default() {
            let _ = write!(text, " (offset {} {})", mm(d.offset.x), mm(d.offset.y));
        }
        text.push(')');
        self.atom(&text);
    }

    fn track(&mut self, t: &pcb_ir::Track) {
        let head = if t.is_arc() { "arc" } else { "segment" };
        self.open(head);
        match &t.kind {
            TrackKind::Line { start, end } => {
                self.xy("start", *start);
                self.xy("end", *end);
            }
            TrackKind::Arc { start, mid, end } => {
                self.xy("start", *start);
                self.xy("mid", *mid);
                self.xy("end", *end);
            }
        }
        self.atom(&format!("(width {})", mm(t.width)));
        self.atom(&format!("(layer {})", quote(self.layer(t.layer))));
        if let Some(net) = t.net {
            self.atom(&self.net_ref(net));
        }
        self.atom(&format!("(uuid {})", quote_uuid(t.id)));
        self.close();
    }

    fn via(&mut self, v: &pcb_ir::Via, micro: bool) {
        let outer = |layer| matches!(self.layer(layer), "F.Cu" | "B.Cu");
        self.open(match (outer(v.from), outer(v.to)) {
            _ if micro => "via micro",
            (true, true) => "via",
            (false, false) => "via buried",
            _ => "via blind",
        });
        self.xy("at", v.at);
        self.atom(&format!("(size {})", mm(v.diameter)));
        self.atom(&format!("(drill {})", mm(v.drill)));
        self.atom(&format!(
            "(layers {} {})",
            quote(self.layer(v.from)),
            quote(self.layer(v.to))
        ));
        if let Some(net) = v.net {
            self.atom(&self.net_ref(net));
        }
        self.atom(&format!("(uuid {})", quote_uuid(v.id)));
        self.close();
    }

    fn zone(&mut self, z: &pcb_ir::Zone) {
        self.open("zone");
        let name = z.net.map_or("", |id| self.net_name(id));
        self.atom(&format!("(net {})", quote(name)));
        if z.layers.len() == 1 {
            self.atom(&format!("(layer {})", quote(self.layer(z.layers[0]))));
        } else {
            let names: Vec<String> = z.layers.iter().map(|l| quote(self.layer(*l))).collect();
            self.atom(&format!("(layers {})", names.join(" ")));
        }
        self.atom(&format!("(uuid {})", quote_uuid(z.id)));
        self.atom("(hatch edge 0.5)");
        self.atom(&format!("(priority {})", z.priority));
        if let Some(c) = z.connect_clearance {
            self.open("connect_pads yes");
            self.atom(&format!("(clearance {})", mm(c)));
            self.close();
        } else {
            self.atom("(connect_pads yes)");
        }
        if let Some(t) = z.min_thickness {
            self.atom(&format!("(min_thickness {})", mm(t)));
        }
        match (z.thermal_gap, z.thermal_bridge_width) {
            (None, None) => self.atom("(fill yes)"),
            (gap, width) => {
                self.open("fill yes");
                if let Some(g) = gap {
                    self.atom(&format!("(thermal_gap {})", mm(g)));
                }
                if let Some(w) = width {
                    self.atom(&format!("(thermal_bridge_width {})", mm(w)));
                }
                self.close();
            }
        }
        self.open("polygon");
        self.points(&z.outline);
        self.close();
        self.close();
    }

    /// 一条文字。`fp_text` 比 `gr_text` 多一个类型字段。
    fn text(&mut self, t: &pcb_ir::Text, head: &str, in_footprint: bool) {
        let _ = in_footprint;
        let mut open = format!("{head} ");
        if head == "fp_text" {
            let kind = if t.kind.is_empty() { "user" } else { &t.kind };
            open.push_str(kind);
            open.push(' ');
        }
        open.push_str(&quote(&t.text));
        self.open(&open);
        self.atom(&format!(
            "(at {} {} {})",
            mm(t.at.x),
            mm(t.at.y),
            deg(t.rotation)
        ));
        if in_footprint && t.unlocked {
            self.atom("(unlocked yes)");
        }
        if t.hidden {
            self.atom("(hide yes)");
        }
        self.atom(&format!("(layer {})", quote(self.layer(t.layer))));
        self.atom(&format!("(uuid {})", quote_uuid(t.id)));
        self.open("effects");
        self.open("font");
        self.atom(&format!("(size {} {})", mm(t.size.0), mm(t.size.1)));
        self.atom(&format!("(thickness {})", mm(t.thickness)));
        self.close();
        self.justify(t.mirrored, t.h_align, t.v_align);
        self.close();
        self.close();
    }

    fn graphic(&mut self, g: &Graphic, prefix: &str) {
        let head = format!("{prefix}{}", graphic_head(&g.kind));
        self.open(&head);
        self.graphic_coordinates(&g.kind);
        self.open("stroke");
        self.atom(&format!("(width {})", mm(g.width)));
        self.atom("(type solid)");
        self.close();
        if is_closed(&g.kind) {
            self.atom(if g.filled {
                "(fill solid)"
            } else {
                "(fill none)"
            });
        }
        self.atom(&format!("(layer {})", quote(self.layer(g.layer))));
        self.atom(&format!("(uuid {})", quote_uuid(g.id)));
        self.close();
    }

    fn graphic_coordinates(&mut self, kind: &GraphicKind) {
        match kind {
            GraphicKind::Line { start, end } | GraphicKind::Rect { start, end } => {
                self.xy("start", *start);
                self.xy("end", *end);
            }
            GraphicKind::Circle { center, end } => {
                self.xy("center", *center);
                self.xy("end", *end);
            }
            GraphicKind::Arc { start, mid, end } => {
                self.xy("start", *start);
                self.xy("mid", *mid);
                self.xy("end", *end);
            }
            GraphicKind::Poly { points } => self.points(points),
        }
    }

    fn points(&mut self, points: &[Point]) {
        self.open("pts");
        let rows: Vec<String> = points
            .iter()
            .map(|p| format!("(xy {} {})", mm(p.x), mm(p.y)))
            .collect();
        for r in rows {
            self.atom(&r);
        }
        self.close();
    }

    fn xy(&mut self, name: &str, p: Point) {
        self.atom(&format!("({name} {} {})", mm(p.x), mm(p.y)));
    }

    fn layer(&self, id: LayerId) -> &str {
        self.layer_name.get(&id).copied().unwrap_or("<unknown>")
    }

    fn spec(&self, s: &LayerSpec) -> String {
        match s {
            LayerSpec::Layer(id) => self.layer(*id).to_string(),
            LayerSpec::Wildcard(w) => w.clone(),
        }
    }

    fn net_ref(&self, net: EntityId) -> String {
        format!("(net {})", quote(self.net_name(net)))
    }

    fn net_name(&self, net: EntityId) -> &str {
        self.doc
            .nets
            .iter()
            .find(|n| n.id == net)
            .map_or("", |n| n.name.as_str())
    }
}

// ---------------------------------------------------------------- 文本工具

/// 定点小数，七位以内不出现浮点。`digits` 是小数位数。
fn fixed(v: i64, digits: u32) -> String {
    let scale = 10i64.checked_pow(digits).unwrap_or(1);
    let neg = v < 0;
    let a = v.unsigned_abs();
    let int = a / u64::try_from(scale).unwrap_or(1);
    let frac = a % u64::try_from(scale).unwrap_or(1);

    let mut s = String::new();
    if neg {
        s.push('-');
    }
    let _ = write!(s, "{int}");
    if frac != 0 {
        let mut f = format!("{frac:0width$}", width = digits as usize);
        while f.ends_with('0') {
            f.pop();
        }
        s.push('.');
        s.push_str(&f);
    }
    s
}

/// Format a board length as exact KiCad millimetres.
#[must_use]
pub fn mm(nm: Nm) -> String {
    fixed(nm.raw(), 6)
}

/// Format an angle as exact KiCad degrees.
#[must_use]
pub fn deg(a: Angle) -> String {
    fixed(i64::from(a.millideg()), 3)
}

/// Quote a KiCad string, including embedded quotes and backslashes.
#[must_use]
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn quote_uuid(id: EntityId) -> String {
    quote(&id.0.to_string())
}

fn pad_type(t: &PadType) -> &str {
    match t {
        PadType::Smd => "smd",
        PadType::ThroughHole => "thru_hole",
        PadType::NpThroughHole => "np_thru_hole",
        PadType::Connect => "connect",
        PadType::Unknown(s) => s,
    }
}

fn pad_shape(s: &PadShape) -> &str {
    match s {
        PadShape::Circle => "circle",
        PadShape::Rect => "rect",
        PadShape::RoundRect => "roundrect",
        PadShape::Oval => "oval",
        PadShape::Trapezoid => "trapezoid",
        PadShape::Custom => "custom",
        PadShape::Unknown(s) => s,
    }
}

fn is_closed(kind: &GraphicKind) -> bool {
    matches!(
        kind,
        GraphicKind::Rect { .. } | GraphicKind::Circle { .. } | GraphicKind::Poly { .. }
    )
}

fn graphic_head(k: &GraphicKind) -> &'static str {
    match k {
        GraphicKind::Line { .. } => "line",
        GraphicKind::Rect { .. } => "rect",
        GraphicKind::Circle { .. } => "circle",
        GraphicKind::Arc { .. } => "arc",
        GraphicKind::Poly { .. } => "poly",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_decimal_not_float() {
        assert_eq!(mm(Nm(110_490_000)), "110.49");
        assert_eq!(mm(Nm(0)), "0");
        assert_eq!(mm(Nm(-62_865_000)), "-62.865");
        assert_eq!(mm(Nm(1)), "0.000001");
        assert_eq!(deg(Angle(180_000)), "180");
        assert_eq!(deg(Angle(45_500)), "45.5");
        assert_eq!(fixed(104_167, 6), "0.104167");
    }

    #[test]
    fn strings_are_escaped() {
        assert_eq!(quote(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quote(r"a\b"), r#""a\\b""#);
    }
}
