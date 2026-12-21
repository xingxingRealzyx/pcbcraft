//! 文档层面的不变量检查。
//!
//! 这些不是 DRC —— DRC 判的是「这块板做出来会不会有问题」，
//! 这里判的是「这份数据本身是否自洽」：引用的层是否存在、网 id 是否有效、
//! 几何是否退化。解析器的 bug 通常先在这里暴露。

use std::collections::{HashMap, HashSet};

use pcb_ir::{Document, EntityId, LayerId};

/// 严重级别。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// 数据自相矛盾，必然导致后续环节出错。
    Error,
    /// 可疑，可能是源文件的正常情况。
    Warning,
}

impl Severity {
    /// 标签。
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warn",
        }
    }
}

/// 一条检查结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// 严重级别。
    pub severity: Severity,
    /// 稳定错误码，用于对拍与文档引用。
    pub code: &'static str,
    /// 人类可读说明。
    pub message: String,
}

impl Issue {
    fn error(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code,
            message: message.into(),
        }
    }

    fn warn(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            code,
            message: message.into(),
        }
    }
}

fn short(id: EntityId) -> String {
    let s = id.0.to_string();
    s[..8].to_string()
}

/// 检查一份文档，返回全部问题。
#[must_use]
pub fn document(doc: &Document) -> Vec<Issue> {
    let mut ctx = Ctx::new(doc);
    ctx.tracks();
    ctx.vias();
    ctx.zones();
    ctx.graphics();
    ctx.footprints();
    ctx.duplicate_refs();
    ctx.unused_nets();
    ctx.issues
}

struct Ctx<'a> {
    doc: &'a Document,
    layers: HashSet<LayerId>,
    nets: HashSet<EntityId>,
    referenced: HashSet<EntityId>,
    refs: HashMap<&'a str, usize>,
    issues: Vec<Issue>,
}

impl<'a> Ctx<'a> {
    fn new(doc: &'a Document) -> Self {
        Self {
            doc,
            layers: doc.layers.iter().map(|l| l.id).collect(),
            nets: doc.nets.iter().map(|n| n.id).collect(),
            referenced: HashSet::new(),
            refs: HashMap::new(),
            issues: Vec::new(),
        }
    }

    /// 记下网络引用，同时判断它是否有效。
    fn note_net(&mut self, net: Option<EntityId>, out: &mut Vec<Issue>, what: &str) {
        match net {
            Some(n) if !self.nets.contains(&n) => {
                out.push(Issue::error("E102", format!("{what} 引用不存在的网")));
            }
            Some(n) => {
                self.referenced.insert(n);
            }
            None => {}
        }
    }

    /// 覆铜区：轮廓至少要能构成多边形，层必须有效。
    fn zones(&mut self) {
        let mut out = Vec::new();
        for z in &self.doc.zones {
            let what = format!("覆铜 {}", short(z.id));
            if z.outline.len() < 3 {
                out.push(Issue::error(
                    "E151",
                    format!("{what} 轮廓只有 {} 个点，构不成多边形", z.outline.len()),
                ));
            }
            if z.layers.is_empty() {
                out.push(Issue::error("E152", format!("{what} 没有指定层")));
            }
            for l in &z.layers {
                if !self.layers.contains(l) {
                    out.push(Issue::error(
                        "E153",
                        format!("{what} 引用不存在的层 {}", l.0),
                    ));
                }
            }
            self.note_net(z.net, &mut out, &what);
        }
        self.issues.extend(out);
    }

    /// 非电气图形：层必须有效，线宽与顶点数要能画出来。
    fn graphics(&mut self) {
        let mut out = Vec::new();
        for g in &self.doc.graphics {
            let what = format!("图形 {}", short(g.id));
            if !self.layers.contains(&g.layer) {
                out.push(Issue::error(
                    "E161",
                    format!("{what} 引用不存在的层 {}", g.layer.0),
                ));
            }
            if g.width.raw() < 0 {
                out.push(Issue::error(
                    "E162",
                    format!("{what} 线宽为负：{}", g.width.raw()),
                ));
            }
            if let pcb_ir::GraphicKind::Poly { points } = &g.kind {
                if points.len() < 2 {
                    out.push(Issue::error(
                        "E163",
                        format!("{what} 折线只有 {} 个顶点", points.len()),
                    ));
                }
            }
        }
        self.issues.extend(out);
    }

    fn tracks(&mut self) {
        let mut out = Vec::new();
        for t in &self.doc.tracks {
            if !self.layers.contains(&t.layer) {
                out.push(Issue::error(
                    "E101",
                    format!("走线 {} 引用不存在的层 {}", short(t.id), t.layer.0),
                ));
            }
            let what = format!("走线 {}", short(t.id));
            self.note_net(t.net, &mut out, &what);
            // 圆弧的起终点可以重合（整圆），只有直线段的零长度一定是数据错误
            if matches!(t.kind, pcb_ir::TrackKind::Line { .. }) && t.start() == t.end() {
                out.push(Issue::error("E103", format!("{what} 长度为 0")));
            }
            if t.width.raw() <= 0 {
                out.push(Issue::error(
                    "E104",
                    format!("{what} 线宽非正：{}", t.width.raw()),
                ));
            }
        }
        self.issues.extend(out);
    }

    fn vias(&mut self) {
        let mut out = Vec::new();
        for v in &self.doc.vias {
            let what = format!("过孔 {}", short(v.id));
            if v.drill.raw() <= 0 {
                out.push(Issue::error(
                    "E111",
                    format!("{what} 钻孔非正：{}", v.drill.raw()),
                ));
            }
            if v.diameter.raw() <= v.drill.raw() {
                out.push(Issue::error(
                    "E112",
                    format!(
                        "{what} 焊环非正：外径 {} <= 钻孔 {}",
                        v.diameter.raw(),
                        v.drill.raw()
                    ),
                ));
            }
            if !self.layers.contains(&v.from) || !self.layers.contains(&v.to) {
                out.push(Issue::error(
                    "E113",
                    format!("{what} 引用不存在的层 {}->{}", v.from.0, v.to.0),
                ));
            }
            self.note_net(v.net, &mut out, &what);
        }
        self.issues.extend(out);
    }

    fn footprints(&mut self) {
        let mut out = Vec::new();
        for f in &self.doc.footprints {
            if f.reference.is_empty() {
                out.push(Issue::warn(
                    "W201",
                    format!("元件 {} 没有位号（{}）", short(f.id), f.library),
                ));
            } else {
                *self.refs.entry(f.reference.as_str()).or_default() += 1;
            }

            if !self.layers.contains(&f.layer) {
                out.push(Issue::error(
                    "E121",
                    format!("元件 {} 引用不存在的层 {}", short(f.id), f.layer.0),
                ));
            }

            for p in &f.pads {
                self.check_pad(f, p, &mut out);
            }
        }
        self.issues.extend(out);
    }

    fn check_pad(&mut self, f: &pcb_ir::Footprint, p: &pcb_ir::Pad, out: &mut Vec<Issue>) {
        if p.size.0.raw() <= 0 || p.size.1.raw() <= 0 {
            out.push(Issue::error(
                "E131",
                format!(
                    "焊盘 {}#{} 尺寸非正：{}x{}",
                    f.reference,
                    p.number,
                    p.size.0.raw(),
                    p.size.1.raw()
                ),
            ));
        }
        for spec in &p.layers {
            if let pcb_ir::LayerSpec::Layer(l) = spec {
                if !self.layers.contains(l) {
                    out.push(Issue::error(
                        "E132",
                        format!("焊盘 {}#{} 引用不存在的层 {}", f.reference, p.number, l.0),
                    ));
                }
            }
        }
        let what = format!("焊盘 {}#{}", f.reference, p.number);
        self.note_net(p.net, out, &what);
    }

    fn duplicate_refs(&mut self) {
        let mut dup: Vec<(&str, usize)> = self
            .refs
            .iter()
            .filter(|&(_, &c)| c > 1)
            .map(|(&k, &v)| (k, v))
            .collect();
        dup.sort_unstable();
        let mut out = Vec::new();
        for (r, c) in dup {
            // KiCad 允许重复位号：缝合孔、工艺辅助图形常共用同一个隐藏位号。
            // 这对 BOM/装配映射是隐患，但不是数据自相矛盾，所以只报警告。
            out.push(Issue::warn("W203", format!("位号 {r} 重复出现 {c} 次")));
        }
        self.issues.extend(out);
    }

    fn unused_nets(&mut self) {
        let mut out = Vec::new();
        for n in &self.doc.nets {
            if !self.referenced.contains(&n.id) {
                out.push(Issue::warn(
                    "W202",
                    format!("网络 {} 没有被任何焊盘/走线/过孔引用", n.name),
                ));
            }
        }
        self.issues.extend(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcb_ir::{Nm, Point};

    fn doc_with(layer: LayerId, net: Option<EntityId>) -> Document {
        Document {
            name: "t".into(),
            layers: vec![pcb_ir::Layer {
                id: layer,
                name: "F.Cu".into(),
                kind: pcb_ir::LayerKind::Copper,
            }],
            nets: net
                .map(|id| {
                    vec![pcb_ir::Net {
                        id,
                        name: "GND".into(),
                    }]
                })
                .unwrap_or_default(),
            footprints: vec![],
            ..Document::default()
        }
    }

    fn track(layer: LayerId, net: Option<EntityId>, width: i64) -> pcb_ir::Track {
        pcb_ir::Track {
            id: EntityId::new(),
            net,
            layer,
            width: Nm(width),
            kind: pcb_ir::TrackKind::Line {
                start: Point::default(),
                end: Point::new(1_000_000, 0),
            },
        }
    }

    fn pad(net: Option<EntityId>) -> pcb_ir::Pad {
        pcb_ir::Pad {
            id: EntityId::new(),
            number: "1".into(),
            net,
            r#type: pcb_ir::PadType::Smd,
            shape: pcb_ir::PadShape::Rect,
            offset: Point::default(),
            size: (Nm(1), Nm(1)),
            rotation: pcb_ir::Angle::ZERO,
            geometry: pcb_ir::PadGeometry::default(),
            roundrect_rratio: None,
            drill: None,
            layers: vec![pcb_ir::LayerSpec::Layer(LayerId(0))],
        }
    }

    fn footprint(reference: &str, pads: Vec<pcb_ir::Pad>) -> pcb_ir::Footprint {
        pcb_ir::Footprint {
            id: EntityId::new(),
            library: "L:R".into(),
            reference: reference.into(),
            value: "10k".into(),
            at: Point::default(),
            rotation: pcb_ir::Angle::ZERO,
            layer: LayerId(0),
            properties: Vec::new(),
            texts: Vec::new(),
            pads,
            graphics: Vec::new(),
        }
    }

    #[test]
    fn clean_document_has_no_issues() {
        let net = EntityId::new();
        let mut doc = doc_with(LayerId(0), Some(net));
        doc.tracks.push(track(LayerId(0), Some(net), 250_000));
        doc.footprints.push(footprint("R1", vec![pad(Some(net))]));
        let issues = document(&doc);
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn catches_unknown_layer() {
        let mut doc = doc_with(LayerId(0), None);
        doc.tracks.push(track(LayerId(9), None, 250_000));
        assert!(document(&doc).iter().any(|i| i.code == "E101"));
    }

    #[test]
    fn catches_unknown_net() {
        let mut doc = doc_with(LayerId(0), None);
        doc.tracks
            .push(track(LayerId(0), Some(EntityId::new()), 250_000));
        assert!(document(&doc).iter().any(|i| i.code == "E102"));
    }

    #[test]
    fn catches_zero_length_and_nonpositive_width() {
        let mut doc = doc_with(LayerId(0), None);
        let mut t = track(LayerId(0), None, 0);
        let p = t.start();
        t.kind = pcb_ir::TrackKind::Line { start: p, end: p };
        doc.tracks.push(t);
        let codes: Vec<_> = document(&doc).into_iter().map(|i| i.code).collect();
        assert!(codes.contains(&"E103"));
        assert!(codes.contains(&"E104"));
    }

    #[test]
    fn catches_bad_via_annular_ring() {
        let mut doc = doc_with(LayerId(0), None);
        doc.vias.push(pcb_ir::Via {
            id: EntityId::new(),
            net: None,
            at: Point::default(),
            drill: Nm(600_000),
            diameter: Nm(500_000),
            from: LayerId(0),
            to: LayerId(0),
        });
        assert!(document(&doc).iter().any(|i| i.code == "E112"));
    }

    #[test]
    fn warns_on_duplicate_reference() {
        let mut doc = doc_with(LayerId(0), None);
        doc.footprints.push(footprint("R1", vec![pad(None)]));
        doc.footprints.push(footprint("R1", vec![pad(None)]));
        let issues = document(&doc);
        assert!(issues.iter().any(|i| i.code == "W203"));
        assert!(
            issues.iter().all(|i| i.severity != Severity::Error),
            "重复位号不应判为错误：{issues:?}"
        );
    }

    #[test]
    fn warns_on_unreferenced_net() {
        let doc = doc_with(LayerId(0), Some(EntityId::new()));
        assert!(document(&doc).iter().any(|i| i.code == "W202"));
    }

    #[test]
    fn warns_on_empty_reference() {
        let mut doc = doc_with(LayerId(0), None);
        doc.footprints.push(footprint("", vec![pad(None)]));
        assert!(document(&doc).iter().any(|i| i.code == "W201"));
    }
}
