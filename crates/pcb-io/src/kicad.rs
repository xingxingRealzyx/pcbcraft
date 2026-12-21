//! KiCad `.kicad_pcb` 读取。
//!
//! 市面上同时存在两代格式，必须都处理：
//!
//! | | 旧（≤ KiCad 9 部分版本） | 新（KiCad 10, format 20260206） |
//! |---|---|---|
//! | net 表 | 顶层 `(net 12 "GND")` | 没有顶层表 |
//! | 引用 | `(net 12)`，按 code | `(net "GND")`，按名字 |
//! | 实体 id | `(tstamp ...)` | `(uuid ...)` |
//!
//! 数字一律是毫米十进制文本，按十进制字符串精确转成纳米整数，不经过浮点。

use std::collections::{BTreeMap, BTreeSet, HashMap};

use pcb_ir::{
    Angle, Document, Drill, EntityId, Footprint, Graphic, GraphicKind, HAlign, Layer, LayerId,
    LayerKind, LayerSpec, Net, Nm, Pad, PadShape, PadType, Point, Property, Text, Track, TrackKind,
    VAlign, Via, Zone,
};
use uuid::Uuid;

use crate::census::Census;
use crate::sexp::{self, Sexp};
use crate::{ImportReport, IoError, Result};

/// 源格式名。
pub const FORMAT: &str = "kicad_pcb";

/// 解析一个 `.kicad_pcb`。
///
/// `name` 用作 `Document::name`（通常取文件名主干）。
///
/// # Errors
/// S 表达式语法错误、必需字段缺失、数值溢出时返回 [`IoError::Parse`]。
pub fn parse(src: &str, name: &str) -> Result<ImportReport> {
    let root = sexp::parse(src).map_err(|e| IoError::Parse(e.to_string()))?;
    if root.head() != Some("kicad_pcb") {
        return Err(IoError::Parse(format!(
            "顶节点不是 kicad_pcb，而是 {:?}",
            root.head()
        )));
    }
    let items = root
        .as_list()
        .ok_or_else(|| IoError::Parse("顶层不是列表".into()))?;

    let mut doc = Document {
        name: name.to_string(),
        ..Document::default()
    };

    // ---- 层表 ----
    let mut layer_ids: HashMap<String, LayerId> = HashMap::new();
    if let Some(layers) = child(items, "layers") {
        for entry in layers.iter().skip(1) {
            let l = entry
                .as_list()
                .ok_or_else(|| IoError::Parse("layer 项不是列表".into()))?;
            let num: u16 = text_at(l, 0)?
                .parse()
                .map_err(|_| IoError::Parse("非法层号".into()))?;
            let lname = text_at(l, 1)?.to_string();
            layer_ids.insert(lname.clone(), LayerId(num));
            doc.layers.push(Layer {
                id: LayerId(num),
                kind: layer_kind(&lname),
                name: lname,
            });
        }
    }

    // ---- 旧格式的顶层 net 表：code → 名字 ----
    let mut net_codes: HashMap<u32, String> = HashMap::new();
    for n in children(items, "net") {
        if let (Some(code), Some(nm)) = (
            n.get(1)
                .and_then(Sexp::as_text)
                .and_then(|s| s.parse().ok()),
            n.get(2).and_then(Sexp::as_text),
        ) {
            net_codes.insert(code, nm.to_string());
        }
    }

    let mut ctx = Ctx {
        layer_ids: &layer_ids,
        net_codes: &net_codes,
        net_ids: HashMap::new(),
        nets: Vec::new(),
        unresolved: BTreeSet::new(),
        dropped: BTreeMap::new(),
        skipped_primitives: BTreeSet::new(),
    };

    // 先按网表顺序建记录：声明了但没被引用的网也是板子的一部分，
    // 只按引用建会凭空少网，让「未使用网络」这条检查永远触发不了。
    let mut declared: Vec<(u32, String)> = net_codes
        .iter()
        .map(|(c, n)| (*c, n.clone()))
        .filter(|(c, n)| *c != 0 && !n.is_empty())
        .collect();
    declared.sort_unstable();
    for (_, name) in &declared {
        ctx.intern(name);
    }

    let zone_fills = elements(items, &mut ctx, &mut doc)?;

    doc.nets = ctx.nets;
    let dropped = ctx.dropped;
    let unresolved = ctx.unresolved;

    let census = Census::build(&root, &doc, &dropped);
    let mut degradations = census.degradations();
    degradations.extend(
        ctx.skipped_primitives
            .into_iter()
            .map(|name| format!("未导入自定义焊盘图元 {name}")),
    );
    if !unresolved.is_empty() {
        degradations.push(format!(
            "{} 个引用的 net code 在网表里不存在",
            unresolved.len()
        ));
    }

    Ok(ImportReport {
        physical: physical_board(items, &doc),
        doc,
        zone_fills,
        census,
        degradations,
    })
}

/// Optional native cross-section metadata. Coordinates in the 2D IR and
/// the original ordering of its layer table are unaffected.
#[derive(Debug, Default)]
pub struct PhysicalBoard {
    pub thickness: Option<Nm>,
    pub layers: BTreeMap<String, CopperLayer>,
    pub microvias: BTreeSet<EntityId>,
    // Preserve the parsed stack for lossless writing, including additional
    // material sublayers and finishes that the editor cannot model directly.
    pub(crate) stack: Option<Sexp>,
}

#[derive(Debug, Default, PartialEq)]
pub struct CopperLayer {
    pub role: String,
    pub copper: Option<Nm>,
    pub depth: Option<Nm>,
    pub epsilon_r: Option<f64>,
}

fn physical_board(items: &[Sexp], doc: &Document) -> PhysicalBoard {
    let mut board = PhysicalBoard {
        thickness: child(items, "general")
            .and_then(|g| child(g, "thickness"))
            .and_then(|t| nm_at(t, 1).ok())
            .filter(|t| t.raw() > 0),
        microvias: children(items, "via")
            .zip(&doc.vias)
            .filter(|(v, _)| v.get(1).and_then(Sexp::as_text) == Some("micro"))
            .map(|(_, v)| v.id)
            .collect(),
        ..PhysicalBoard::default()
    };
    for row in child(items, "layers")
        .into_iter()
        .flatten()
        .filter_map(Sexp::as_list)
    {
        if let Ok(name) = text_at(row, 1)
            && name.ends_with(".Cu")
        {
            let role = match text_at(row, 2) {
                Ok("power") => "power",
                Ok("mixed") => "mixed",
                Ok("jumper") => "jumper",
                _ => "signal",
            };
            role.clone_into(&mut board.layers.entry(name.to_owned()).or_default().role);
        }
    }
    let Some(stack) = child(items, "setup").and_then(|s| child(s, "stackup")) else {
        return board;
    };
    board.stack = Some(Sexp::List(stack.to_vec()));
    // Retain total dielectric thickness across addsublayer blocks. Only use
    // an epsilon value if all sublayers give the same one.
    let mut depth = Some(0_i64);
    let mut epsilon = None;
    let mut uniform = true;
    for row in children(stack, "layer") {
        let Ok(name) = text_at(row, 1) else {
            continue;
        };
        if !name.starts_with("dielectric ") && !name.ends_with(".Cu") {
            continue;
        }
        let size = children(row, "thickness")
            .try_fold(0_i64, |n, t| {
                let value = nm_at(t, 1).ok()?.raw();
                if value <= 0 {
                    return None;
                }
                n.checked_add(value)
            })
            .filter(|&n| n > 0);
        if let Some(copper) = board.layers.get_mut(name) {
            copper.copper = size.map(Nm);
            copper.depth = depth.and_then(|d| d.checked_add(size? / 2)).map(Nm);
            if uniform {
                copper.epsilon_r = epsilon;
            }
            epsilon = None;
            uniform = true;
        } else {
            for value in children(row, "epsilon_r")
                .filter_map(|e| text_at(e, 1).ok()?.parse::<f64>().ok())
                .filter(|x| (1.0..=20.0).contains(x))
            {
                uniform &= epsilon.is_none_or(|prev| prev.total_cmp(&value).is_eq());
                epsilon = Some(value);
            }
        }
        depth = depth.and_then(|d| d.checked_add(size?));
    }
    if let Some(total) = depth.filter(|&d| d > 0) {
        board.thickness.get_or_insert(Nm(total));
    }
    if board
        .layers
        .values()
        .any(|l| l.depth.is_none() || l.depth >= board.thickness)
    {
        for row in board.layers.values_mut() {
            row.depth = None;
        }
    } else {
        if let Some(row) = board.layers.get_mut("F.Cu") {
            row.depth = Some(Nm::ZERO);
        }
        if let Some(row) = board.layers.get_mut("B.Cu") {
            row.depth = board.thickness;
        }
    }
    board
}

/// 把各类元素读进文档。
///
/// 从 `parse` 里拆出来只是为了让两个函数都短到能一眼看完；
/// 顺序按「先实体、后装饰」，方便出错时定位。
fn elements(items: &[Sexp], ctx: &mut Ctx, doc: &mut Document) -> Result<Vec<pcb_ir::ZoneFill>> {
    // ---- 元件 ----
    for fp in children(items, "footprint").chain(children(items, "module")) {
        doc.footprints.push(ctx.footprint(fp)?);
    }

    // ---- 走线（直线段与圆弧都是铜） ----
    for seg in children(items, "segment") {
        doc.tracks.push(ctx.segment(seg)?);
    }
    for arc in children(items, "arc") {
        doc.tracks.push(ctx.track_arc(arc)?);
    }

    // ---- 过孔 ----
    for via in children(items, "via") {
        doc.vias.push(ctx.via(via)?);
    }

    // ---- 覆铜 ----
    let mut fills = Vec::new();
    for z in children(items, "zone") {
        let zone = ctx.zone(z)?;
        for island in children(z, "filled_polygon") {
            // Older single-layer boards omit the layer on each cached island.
            let layer = match child(island, "layer") {
                Some(l) => ctx.layer(text_at(l, 1)?),
                None if zone.layers.len() == 1 => Some(zone.layers[0]),
                None => None,
            };
            if let (Some(layer), Some(vertices)) = (layer, child(island, "pts")) {
                let points = parse_pts(vertices)?;
                if points.len() >= 3 {
                    fills.push(pcb_ir::ZoneFill {
                        zone: zone.id,
                        layer,
                        points,
                    });
                }
            }
        }
        doc.zones.push(zone);
    }

    // ---- 板级文字 ----
    for t in children(items, "gr_text") {
        doc.texts.push(ctx.text(t, 1, "")?);
    }

    // ---- 板框与装配图形 ----
    for kind in ["gr_line", "gr_rect", "gr_circle", "gr_arc", "gr_poly"] {
        for g in children(items, kind) {
            match ctx.graphic(g, &kind[3..]) {
                Some(x) => doc.graphics.push(x),
                None => *ctx.dropped.entry(format!("kicad_pcb/{kind}")).or_default() += 1,
            }
        }
    }

    Ok(fills)
}

/// 解析过程中的共享状态。
struct Ctx<'a> {
    layer_ids: &'a HashMap<String, LayerId>,
    net_codes: &'a HashMap<u32, String>,
    net_ids: HashMap<String, EntityId>,
    nets: Vec<Net>,
    /// 引用到但表里没有的 net code。
    unresolved: BTreeSet<u32>,
    /// 源文件里有、但因为层名未知而没能进模型的图元。键是 S 表达式头。
    dropped: BTreeMap<String, usize>,
    skipped_primitives: BTreeSet<String>,
}

impl Ctx<'_> {
    fn layer(&self, name: &str) -> Option<LayerId> {
        self.layer_ids.get(name).copied()
    }

    /// 解析 `(net ...)` 的两种写法，返回网名的稳定 id。空网返回 `None`。
    fn net(&mut self, items: &[Sexp]) -> Option<EntityId> {
        let mut code: Option<u32> = None;
        let mut name: Option<String> = None;

        for it in items.iter().skip(1) {
            match it {
                Sexp::Str(s) => {
                    if !s.is_empty() {
                        name = Some(s.clone());
                    }
                }
                Sexp::Atom(a) => {
                    if let Ok(v) = a.parse::<u32>() {
                        code = Some(v);
                    } else if !a.is_empty() {
                        name = Some(a.clone());
                    }
                }
                Sexp::List(_) => {}
            }
        }

        if let Some(n) = name {
            return Some(self.intern(&n));
        }
        let c = code?;
        if c == 0 {
            return None;
        }
        match self.net_codes.get(&c) {
            Some(n) if !n.is_empty() => {
                let n = n.clone();
                Some(self.intern(&n))
            }
            _ => {
                self.unresolved.insert(c);
                None
            }
        }
    }

    fn intern(&mut self, name: &str) -> EntityId {
        if let Some(id) = self.net_ids.get(name) {
            return *id;
        }
        let id = EntityId::new();
        self.net_ids.insert(name.to_string(), id);
        self.nets.push(Net {
            id,
            name: name.to_string(),
        });
        id
    }

    fn footprint(&mut self, fp: &[Sexp]) -> Result<Footprint> {
        let library = fp.get(1).and_then(Sexp::as_text).unwrap_or("").to_string();
        let (at, rotation) = match child(fp, "at") {
            Some(items) => parse_at(items)?,
            None => (Point::default(), Angle::ZERO),
        };
        let layer = child(fp, "layer")
            .and_then(|l| l.get(1))
            .and_then(Sexp::as_text)
            .and_then(|n| self.layer(n))
            .unwrap_or_default();

        let mut reference = String::new();
        let mut value = String::new();
        let mut properties = Vec::new();
        for prop in children(fp, "property") {
            let key = prop.get(1).and_then(Sexp::as_text).unwrap_or("");
            let val = prop.get(2).and_then(Sexp::as_text).unwrap_or("");
            match key {
                "Reference" => reference = val.to_string(),
                "Value" => value = val.to_string(),
                _ => {}
            }
            properties.push(self.property(prop, key, val)?);
        }
        for ft in children(fp, "fp_text") {
            let key = ft.get(1).and_then(Sexp::as_text).unwrap_or("");
            let val = ft.get(2).and_then(Sexp::as_text).unwrap_or("");
            match key {
                "reference" if reference.is_empty() => reference = val.to_string(),
                "value" if value.is_empty() => value = val.to_string(),
                _ => {}
            }
        }

        let mut pads = Vec::new();
        for pad in children(fp, "pad") {
            pads.push(self.pad(pad)?);
        }

        // 封装内图形：坐标相对封装原点，与焊盘同一坐标系。
        // 解析不出来（层名不认识等）要记账，不能悄悄少几张丝印。
        let mut texts = Vec::new();
        for t in children(fp, "fp_text") {
            let kind = t.get(1).and_then(Sexp::as_text).unwrap_or("");
            texts.push(self.text(t, 2, kind)?);
        }

        let mut graphics = Vec::new();
        for kind in ["fp_line", "fp_arc", "fp_rect", "fp_circle", "fp_poly"] {
            for g in children(fp, kind) {
                match self.graphic(g, &kind[3..]) {
                    Some(x) => graphics.push(x),
                    None => *self.dropped.entry(format!("footprint/{kind}")).or_default() += 1,
                }
            }
        }

        Ok(Footprint {
            id: entity_id_of(fp),
            library,
            reference,
            value,
            at,
            rotation,
            layer,
            properties,
            texts,
            pads,
            graphics,
        })
    }

    /// 一条文字。`index` 是内容在列表里的下标（`gr_text` 是 1，`fp_text` 是 2）。
    ///
    /// KiCad 把镜像和对齐都塞在 `(justify ...)` 里：
    /// `(justify left bottom mirror)`。
    fn text(&self, t: &[Sexp], index: usize, kind: &str) -> Result<Text> {
        let content = t
            .get(index)
            .and_then(Sexp::as_text)
            .unwrap_or("")
            .to_string();
        let (at, rotation) = match child(t, "at") {
            Some(items) => parse_at(items)?,
            None => (Point::default(), Angle::ZERO),
        };
        let font = child(t, "effects").and_then(|e| child_of(e, "font"));
        let size = match font.and_then(|f| child_of(f, "size")) {
            Some(sz) => (nm_at(sz, 1)?, nm_at(sz, 2)?),
            None => (Nm(1_000_000), Nm(1_000_000)),
        };
        let thickness = match font.and_then(|f| child_of(f, "thickness")) {
            Some(x) => nm_at(x, 1)?,
            None => Nm(150_000),
        };
        let (mirrored, h_align, v_align) = justify(child(t, "effects"));
        let hidden =
            text_flag(t, "hide") || child(t, "effects").is_some_and(|e| text_flag(e, "hide"));

        Ok(Text {
            id: entity_id_of(t),
            kind: kind.to_string(),
            text: content,
            layer: self.layer_of(t),
            at,
            rotation,
            size,
            thickness,
            hidden,
            unlocked: text_flag(t, "unlocked")
                || child(t, "at").is_some_and(|a| text_flag(a, "unlocked")),
            mirrored,
            h_align,
            v_align,
        })
    }

    /// 一个文本字段。位置、层、隐藏标记都要留：写回时位号放错地方，
    /// 丝印就会压到焊盘上，DRC 立刻多出一堆 `silk_over_copper`。
    fn property(&self, prop: &[Sexp], key: &str, value: &str) -> Result<Property> {
        let (at, rotation) = match child(prop, "at") {
            Some(items) => parse_at(items)?,
            None => (Point::default(), Angle::ZERO),
        };
        let layer = child(prop, "layer")
            .and_then(|l| l.get(1))
            .and_then(Sexp::as_text)
            .and_then(|n| self.layer(n));
        let effects = child(prop, "effects");
        // KiCad 10：`(hide yes)` 与 `effects` 同级，不是它的子节点。
        // 按子节点去找，隐藏文字会全部变成可见，丝印立刻压到焊盘上。
        let hidden =
            text_flag(prop, "hide") || child(prop, "effects").is_some_and(|e| text_flag(e, "hide"));
        let (mirrored, h_align, v_align) = justify(effects);
        let font = effects.and_then(|e| child_of(e, "font"));
        let text_size = match font.and_then(|f| child_of(f, "size")) {
            Some(sz) => (nm_at(sz, 1)?, nm_at(sz, 2)?),
            None => (Nm(1_000_000), Nm(1_000_000)),
        };
        let text_thickness = font
            .and_then(|f| child_of(f, "thickness"))
            .map_or(Ok(Nm(150_000)), |t| nm_at(t, 1))?;
        Ok(Property {
            key: key.to_string(),
            value: value.to_string(),
            at,
            rotation,
            layer,
            text_size,
            text_thickness,
            hidden,
            unlocked: text_flag(prop, "unlocked")
                || child(prop, "at").is_some_and(|a| text_flag(a, "unlocked")),
            mirrored,
            h_align,
            v_align,
        })
    }

    fn pad(&mut self, pad: &[Sexp]) -> Result<Pad> {
        let number = pad.get(1).and_then(Sexp::as_text).unwrap_or("").to_string();
        let r#type = match pad.get(2).and_then(Sexp::as_text) {
            Some("smd") => PadType::Smd,
            Some("thru_hole") => PadType::ThroughHole,
            Some("np_thru_hole") => PadType::NpThroughHole,
            Some("connect") => PadType::Connect,
            Some(other) => PadType::Unknown(other.to_string()),
            None => PadType::Unknown(String::new()),
        };
        let shape = match pad.get(3).and_then(Sexp::as_text) {
            Some("circle") => PadShape::Circle,
            Some("rect") => PadShape::Rect,
            Some("roundrect") => PadShape::RoundRect,
            Some("oval") => PadShape::Oval,
            Some("trapezoid") => PadShape::Trapezoid,
            Some("custom") => PadShape::Custom,
            Some(other) => PadShape::Unknown(other.to_string()),
            None => PadShape::Unknown(String::new()),
        };

        let (offset, rotation) = match child(pad, "at") {
            Some(items) => parse_at(items)?,
            None => (Point::default(), Angle::ZERO),
        };

        let size = match child(pad, "size") {
            Some(items) => (nm_at(items, 1)?, nm_at(items, 2)?),
            None => (Nm::ZERO, Nm::ZERO),
        };

        let roundrect_rratio = ratio(pad, "roundrect_rratio")?;
        let geometry = pad_geometry(pad, &mut self.skipped_primitives)?;

        let mut layers = Vec::new();
        if let Some(items) = child(pad, "layers") {
            for name in items.iter().skip(1).filter_map(Sexp::as_text) {
                if let Some(id) = self.layer(name) {
                    layers.push(LayerSpec::Layer(id));
                } else if name.contains('*') || name.contains('&') {
                    // `*.Cu` / `*.Mask` / `F&B.Cu`：不能展开，原样保留
                    layers.push(LayerSpec::Wildcard(name.to_string()));
                }
            }
        }

        let net = child(pad, "net").and_then(|n| self.net(n));
        let drill = parse_drill(pad)?;

        Ok(Pad {
            id: entity_id_of(pad),
            number,
            net,
            r#type,
            shape,
            offset,
            rotation,
            size,
            geometry,
            roundrect_rratio,
            drill,
            layers,
        })
    }

    fn segment(&mut self, seg: &[Sexp]) -> Result<Track> {
        let start = point_of(seg, "start")?;
        let end = point_of(seg, "end")?;
        let width = nm_at(child(seg, "width").unwrap_or(&[]), 1)?;
        let net = child(seg, "net").and_then(|n| self.net(n));

        Ok(Track {
            id: entity_id_of(seg),
            net,
            layer: self.layer_of(seg),
            width,
            kind: TrackKind::Line { start, end },
        })
    }

    /// 顶层 `(arc ...)`：铜层上的圆弧走线，与直线段是同一种电气连接。
    fn track_arc(&mut self, arc: &[Sexp]) -> Result<Track> {
        let start = point_of(arc, "start")?;
        let mid = point_of(arc, "mid")?;
        let end = point_of(arc, "end")?;
        let width = nm_at(child(arc, "width").unwrap_or(&[]), 1)?;
        let net = child(arc, "net").and_then(|n| self.net(n));

        Ok(Track {
            id: entity_id_of(arc),
            net,
            layer: self.layer_of(arc),
            width,
            kind: TrackKind::Arc { start, mid, end },
        })
    }

    /// 元素上的 `(layer "F.Cu")`。名字不认识时退回 0 号层，由 `check` 报错。
    fn layer_of(&self, items: &[Sexp]) -> LayerId {
        child(items, "layer")
            .and_then(|l| l.get(1))
            .and_then(Sexp::as_text)
            .and_then(|n| self.layer(n))
            .unwrap_or_default()
    }

    fn via(&mut self, via: &[Sexp]) -> Result<Via> {
        let (at, _) = parse_at(child(via, "at").unwrap_or(&[]))?;
        let diameter = nm_at(child(via, "size").unwrap_or(&[]), 1)?;
        let drill = nm_at(child(via, "drill").unwrap_or(&[]), 1)?;

        let mut span = Vec::new();
        if let Some(items) = child(via, "layers") {
            for name in items.iter().skip(1).filter_map(Sexp::as_text) {
                if let Some(id) = self.layer(name) {
                    span.push(id);
                }
            }
        }
        let from = span.first().copied().unwrap_or_default();
        let to = span.last().copied().unwrap_or(from);
        let net = child(via, "net").and_then(|n| self.net(n));

        Ok(Via {
            id: entity_id_of(via),
            net,
            at,
            drill,
            diameter,
            from,
            to,
        })
    }

    /// 覆铜区的规则轮廓。显示用的逐层填充缓存单独存放在导入报告中。
    fn zone(&mut self, z: &[Sexp]) -> Result<Zone> {
        // zone 上常同时有 `(net 34)` 和 `(net_name "X")`。优先用名字：
        // 万一文件里没有顶层 net 表，光靠 code 就解析不出网名了。
        let explicit = child(z, "net_name")
            .and_then(|n| n.get(1))
            .and_then(Sexp::as_text)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let net = match explicit {
            Some(name) => Some(self.intern(&name)),
            None => child(z, "net").and_then(|n| self.net(n)),
        };

        let mut layers = Vec::new();
        if let Some(items) = child(z, "layers") {
            for name in items.iter().skip(1).filter_map(Sexp::as_text) {
                if let Some(id) = self.layer(name) {
                    layers.push(id);
                }
            }
        } else if let Some(name) = child(z, "layer")
            .and_then(|l| l.get(1))
            .and_then(Sexp::as_text)
        {
            if let Some(id) = self.layer(name) {
                layers.push(id);
            }
        }

        let priority = child(z, "priority")
            .and_then(|p| p.get(1))
            .and_then(Sexp::as_text)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);

        let outline = match child(z, "polygon").and_then(|p| child(p, "pts")) {
            Some(pts) => parse_pts(pts)?,
            None => Vec::new(),
        };

        // 铺铜参数决定「哪些焊盘/过孔真的连上了」。
        // 只写轮廓不写这些，热焊盘会按默认值重铺，GND 就会出现假的断点。
        let connect_clearance = child(z, "connect_pads")
            .and_then(|c| child_of(c, "clearance"))
            .map(|c| nm_at(c, 1))
            .transpose()?;
        let min_thickness = child(z, "min_thickness").map(|m| nm_at(m, 1)).transpose()?;
        let fill = child(z, "fill");
        let thermal_gap = fill
            .and_then(|f| child_of(f, "thermal_gap"))
            .map(|t| nm_at(t, 1))
            .transpose()?;
        let thermal_bridge_width = fill
            .and_then(|f| child_of(f, "thermal_bridge_width"))
            .map(|t| nm_at(t, 1))
            .transpose()?;

        Ok(Zone {
            id: entity_id_of(z),
            net,
            layers,
            priority,
            connect_clearance,
            min_thickness,
            thermal_gap,
            thermal_bridge_width,
            outline,
        })
    }

    /// 非电气图形。层名不认识时返回 `None`，由调用方记账。
    ///
    /// `kind` 是去掉前缀的形态名（`line` / `rect` / `circle` / `arc` / `poly`），
    /// 板级 `gr_*` 与封装级 `fp_*` 共用这一份实现。
    fn graphic(&self, g: &[Sexp], kind: &str) -> Option<Graphic> {
        let layer = child(g, "layer")
            .and_then(|l| l.get(1))
            .and_then(Sexp::as_text)
            .and_then(|n| self.layer(n))?;

        Some(Graphic {
            id: entity_id_of(g),
            layer,
            width: stroke_width(g),
            filled: filled(g),
            kind: graphic_kind(g, kind)?,
        })
    }
}

fn graphic_kind(g: &[Sexp], kind: &str) -> Option<GraphicKind> {
    Some(match kind {
        "line" => GraphicKind::Line {
            start: point_of(g, "start").ok()?,
            end: point_of(g, "end").ok()?,
        },
        "rect" => GraphicKind::Rect {
            start: point_of(g, "start").ok()?,
            end: point_of(g, "end").ok()?,
        },
        "circle" => GraphicKind::Circle {
            center: point_of(g, "center").ok()?,
            end: point_of(g, "end").ok()?,
        },
        "arc" => GraphicKind::Arc {
            start: point_of(g, "start").ok()?,
            mid: point_of(g, "mid").ok()?,
            end: point_of(g, "end").ok()?,
        },
        "poly" => GraphicKind::Poly {
            points: child(g, "pts").map(parse_pts).transpose().ok()??,
        },
        _ => return None,
    })
}

fn filled(g: &[Sexp]) -> bool {
    matches!(
        child(g, "fill")
            .and_then(|f| f.get(1))
            .and_then(Sexp::as_text),
        Some("solid" | "yes")
    )
}

fn ratio(items: &[Sexp], name: &str) -> Result<Option<i64>> {
    child(items, name)
        .map(|r| decode_fixed(text_at(r, 1)?, 6))
        .transpose()
}

fn pad_geometry(pad: &[Sexp], skipped: &mut BTreeSet<String>) -> Result<pcb_ir::PadGeometry> {
    let custom_options = child(pad, "options").map(|options| {
        let option = |name| {
            child(options, name)
                .and_then(|v| v.get(1))
                .and_then(Sexp::as_text)
        };
        pcb_ir::CustomPadOptions {
            rectangular_anchor: option("anchor") == Some("rect"),
            convex_clearance: option("clearance") == Some("convexhull"),
        }
    });
    let primitives = child(pad, "primitives").map(|items| {
        items
            .iter()
            .filter_map(|g| {
                let name = g.head()?;
                let items = g.as_list()?;
                let Some(kind) = name
                    .strip_prefix("gr_")
                    .and_then(|k| graphic_kind(items, k))
                else {
                    skipped.insert(name.to_owned());
                    return None;
                };
                Some(pcb_ir::PadPrimitive {
                    kind,
                    width: stroke_width(items),
                    filled: filled(items),
                })
            })
            .collect()
    });
    Ok(pcb_ir::PadGeometry {
        rect_delta: child(pad, "rect_delta")
            .map(|_| point_of(pad, "rect_delta"))
            .transpose()?,
        chamfer_ratio: ratio(pad, "chamfer_ratio")?,
        chamfer: child(pad, "chamfer")
            .into_iter()
            .flat_map(|x| x.iter().skip(1))
            .filter_map(Sexp::as_text)
            .map(str::to_owned)
            .collect(),
        custom_options,
        primitives,
    })
}

// ---------------------------------------------------------------- 工具函数

// Older files use a bare flag or place it inside `at` / `effects`.
fn text_flag(items: &[Sexp], flag: &str) -> bool {
    items
        .iter()
        .skip(1)
        .any(|v| matches!(v, Sexp::Atom(word) if word == flag))
        || child(items, flag).is_some_and(|v| v.get(1).and_then(Sexp::as_text) != Some("no"))
}

/// 解析 `(justify ...)`：水平、垂直、镜像。
fn justify(effects: Option<&[Sexp]>) -> (bool, HAlign, VAlign) {
    let mut mirrored = false;
    let mut h = HAlign::Center;
    let mut v = VAlign::Center;
    let Some(tokens) = effects.and_then(|e| child_of(e, "justify")) else {
        return (mirrored, h, v);
    };
    for t in tokens.iter().skip(1).filter_map(Sexp::as_text) {
        match t {
            "left" => h = HAlign::Left,
            "right" => h = HAlign::Right,
            "top" => v = VAlign::Top,
            "bottom" => v = VAlign::Bottom,
            "mirror" => mirrored = true,
            _ => {}
        }
    }
    (mirrored, h, v)
}

fn layer_kind(name: &str) -> LayerKind {
    if name.ends_with(".Cu") {
        LayerKind::Copper
    } else if name.contains("SilkS") {
        LayerKind::Silkscreen
    } else if name.ends_with(".Mask") {
        LayerKind::SolderMask
    } else {
        LayerKind::Other
    }
}

fn child_of<'a>(items: &'a [Sexp], name: &str) -> Option<&'a [Sexp]> {
    child(items, name)
}

fn child<'a>(items: &'a [Sexp], name: &str) -> Option<&'a [Sexp]> {
    items
        .iter()
        .find(|e| e.head() == Some(name))
        .and_then(Sexp::as_list)
}

fn children<'a>(items: &'a [Sexp], name: &'a str) -> impl Iterator<Item = &'a [Sexp]> + 'a {
    items
        .iter()
        .filter(move |e| e.head() == Some(name))
        .filter_map(Sexp::as_list)
}

fn text_at(items: &[Sexp], i: usize) -> Result<&str> {
    items
        .get(i)
        .and_then(Sexp::as_text)
        .ok_or_else(|| IoError::Parse(format!("缺少第 {i} 个字段")))
}

fn nm_at(items: &[Sexp], i: usize) -> Result<Nm> {
    if items.is_empty() {
        return Ok(Nm::ZERO);
    }
    Ok(Nm(decode_fixed(text_at(items, i)?, 6)?))
}

fn point_of(items: &[Sexp], name: &str) -> Result<Point> {
    let sub = child(items, name).ok_or_else(|| IoError::Parse(format!("缺少 `{name}`")))?;
    Ok(Point::new(nm_at(sub, 1)?.raw(), nm_at(sub, 2)?.raw()))
}

/// `(pts (xy 1 2) (xy 3 4) ...)` → 顶点序列。弧段（`(arc ...)`）暂不支持。
fn parse_pts(items: &[Sexp]) -> Result<Vec<Point>> {
    let mut pts = Vec::new();
    for e in items.iter().skip(1) {
        let Some(xy) = e.as_list() else { continue };
        if xy.first().and_then(Sexp::as_text) != Some("xy") {
            continue;
        }
        pts.push(Point::new(nm_at(xy, 1)?.raw(), nm_at(xy, 2)?.raw()));
    }
    Ok(pts)
}

/// 焊盘钻孔。`(drill 1.0)`、`(drill oval 1.2 0.8)`、`(drill 1.0 (offset 0.2 0))`。
///
/// 没有 `(drill ...)` 即贴片焊盘，返回 `None`。
fn parse_drill(pad: &[Sexp]) -> Result<Option<Drill>> {
    let Some(items) = child(pad, "drill") else {
        return Ok(None);
    };

    let mut sizes: Vec<Nm> = Vec::new();
    let mut offset = Point::default();
    for it in items.iter().skip(1) {
        match it {
            Sexp::List(_) => {
                if it.head() == Some("offset") {
                    let l = it.as_list().unwrap_or(&[]);
                    offset = Point::new(nm_at(l, 1)?.raw(), nm_at(l, 2)?.raw());
                }
            }
            Sexp::Atom(a) | Sexp::Str(a) => {
                if a == "oval" {
                    continue;
                }
                sizes.push(Nm(decode_fixed(a, 6)?));
            }
        }
    }

    let size = match sizes.as_slice() {
        [] => return Ok(None),
        [one] => (*one, *one),
        [x, y, ..] => (*x, *y),
    };
    Ok(Some(Drill { size, offset }))
}

/// 图形线宽。新版放在 `(stroke (width ...))`，旧版是直接的 `(width ...)`。
fn stroke_width(g: &[Sexp]) -> Nm {
    if let Some(w) = child(g, "stroke").and_then(|s| child(s, "width")) {
        return nm_at(w, 1).unwrap_or(Nm::ZERO);
    }
    if let Some(w) = child(g, "width") {
        return nm_at(w, 1).unwrap_or(Nm::ZERO);
    }
    Nm::ZERO
}

fn parse_at(items: &[Sexp]) -> Result<(Point, Angle)> {
    if items.is_empty() {
        return Ok((Point::default(), Angle::ZERO));
    }
    let x = nm_at(items, 1)?;
    let y = nm_at(items, 2)?;
    let a = if items.len() > 3 && items[3].as_text() != Some("unlocked") {
        let v = decode_fixed(text_at(items, 3)?, 3)?;
        Angle(i32::try_from(v).map_err(|_| IoError::Parse(format!("角度越界: {v}")))?)
    } else {
        Angle::ZERO
    };
    Ok((Point::new(x.raw(), y.raw()), a))
}

/// Map a KiCad UUID or legacy hexadecimal timestamp to a stable editor ID.
/// The latter stays unchanged in the source file and in group references.
#[must_use]
pub fn object_uuid(raw: &str) -> Option<Uuid> {
    Uuid::parse_str(raw).ok().or_else(|| {
        (raw.len() == 8)
            .then(|| u32::from_str_radix(raw, 16).ok())
            .flatten()
            .map(|timestamp| Uuid::from_u128(u128::from(timestamp)))
    })
}

fn entity_id_of(items: &[Sexp]) -> EntityId {
    child(items, "uuid")
        .or_else(|| child(items, "tstamp"))
        .and_then(|u| u.get(1))
        .and_then(Sexp::as_text)
        .and_then(object_uuid)
        .map_or_else(EntityId::new, EntityId::from_uuid)
}

/// 十进制字符串 → 定标整数，**不经过浮点**。
///
/// `frac_digits` 是小数点后保留的位数：毫米→纳米用 6，度→千分之一度用 3。
/// 超出位数按四舍五入（远离零）。
///
/// # Errors
/// Rejects malformed or out-of-range fixed-point values.
pub fn decode_fixed(s: &str, frac_digits: u32) -> Result<i64> {
    let s = s.trim();
    let (neg, body) = if let Some(r) = s.strip_prefix('-') {
        (true, r)
    } else {
        (false, s.strip_prefix('+').unwrap_or(s))
    };
    let (int_s, frac_s) = body.split_once('.').unwrap_or((body, ""));

    if int_s.is_empty() && frac_s.is_empty() {
        return Err(IoError::Parse(format!("空数值: {s:?}")));
    }
    if !frac_s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(IoError::Parse(format!("小数部分非法: {s:?}")));
    }

    let int_v: i64 = if int_s.is_empty() {
        0
    } else {
        int_s
            .parse()
            .map_err(|_| IoError::Parse(format!("整数部分非法: {s:?}")))?
    };

    let keep = frac_digits as usize;
    let round_up = frac_s.len() > keep && frac_s.as_bytes()[keep] >= b'5';

    let mut digits: Vec<u8> = frac_s.bytes().take(keep).collect();
    digits.resize(keep, b'0');
    let frac_v: i64 = if digits.is_empty() {
        0
    } else {
        std::str::from_utf8(&digits)
            .ok()
            .and_then(|d| d.parse().ok())
            .ok_or_else(|| IoError::Parse(format!("小数部分非法: {s:?}")))?
    };

    let scale = 10i64
        .checked_pow(frac_digits)
        .ok_or_else(|| IoError::Parse("定标溢出".into()))?;

    let mut v = int_v
        .checked_mul(scale)
        .and_then(|x| x.checked_add(frac_v))
        .ok_or_else(|| IoError::Parse(format!("数值溢出: {s:?}")))?;
    if round_up {
        v += 1;
    }

    Ok(if neg { -v } else { v })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mm_decodes_exactly() {
        assert_eq!(decode_fixed("1.6", 6).unwrap(), 1_600_000);
        assert_eq!(decode_fixed("0.25", 6).unwrap(), 250_000);
        assert_eq!(decode_fixed("110.49", 6).unwrap(), 110_490_000);
        assert_eq!(decode_fixed("0", 6).unwrap(), 0);
        assert_eq!(decode_fixed("-12.5", 6).unwrap(), -12_500_000);
        assert_eq!(decode_fixed(".5", 6).unwrap(), 500_000);
        assert_eq!(decode_fixed("3.", 6).unwrap(), 3_000_000);
    }

    #[test]
    fn mm_rounds_beyond_six_digits() {
        assert_eq!(decode_fixed("0.0000005", 6).unwrap(), 1);
        assert_eq!(decode_fixed("0.0000004", 6).unwrap(), 0);
        assert_eq!(decode_fixed("-0.0000005", 6).unwrap(), -1);
    }

    #[test]
    fn angle_decodes_to_millidegrees() {
        assert_eq!(decode_fixed("180", 3).unwrap(), 180_000);
        assert_eq!(decode_fixed("45.5", 3).unwrap(), 45_500);
        assert_eq!(decode_fixed("0.1", 3).unwrap(), 100);
    }

    #[test]
    fn rejects_garbage_numbers() {
        assert!(decode_fixed("abc", 6).is_err());
        assert!(decode_fixed("", 6).is_err());
        assert!(decode_fixed("1.2.3", 6).is_err());
    }

    #[test]
    fn layer_kinds_by_name() {
        assert_eq!(layer_kind("F.Cu"), LayerKind::Copper);
        assert_eq!(layer_kind("In1.Cu"), LayerKind::Copper);
        assert_eq!(layer_kind("F.SilkS"), LayerKind::Silkscreen);
        assert_eq!(layer_kind("B.Mask"), LayerKind::SolderMask);
        assert_eq!(layer_kind("Edge.Cuts"), LayerKind::Other);
    }

    /// 新格式：net 按名字引用，没有顶层表。
    #[test]
    fn parses_modern_net_by_name() {
        let src = r#"
(kicad_pcb
  (version 20260206)
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (segment (start 1 2) (end 3 4) (width 0.25) (layer "F.Cu") (net "VCC")
           (uuid "00000000-0000-0000-0000-000000000001"))
)
"#;
        let r = parse(src, "t").unwrap();
        assert_eq!(r.doc.nets.len(), 1);
        assert_eq!(r.doc.nets[0].name, "VCC");
        assert_eq!(r.doc.tracks.len(), 1);
        assert_eq!(r.doc.tracks[0].width.raw(), 250_000);
        assert_eq!(r.doc.tracks[0].start(), Point::new(1_000_000, 2_000_000));
    }

    /// 旧格式：顶层 net 表 + 按 code 引用，必须解析出**名字**而不是 code。
    #[test]
    fn parses_legacy_net_by_code() {
        let src = r#"
(kicad_pcb
  (version 20240108)
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (net 1 "GND")
  (net 2 "+3.3V")
  (segment (start 0 0) (end 1 1) (width 0.2) (layer "F.Cu") (net 1)
           (tstamp "00000000-0000-0000-0000-000000000002"))
  (via (at 5 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2)
       (tstamp "00000000-0000-0000-0000-000000000003"))
)
"#;
        let r = parse(src, "t").unwrap();
        let names: Vec<&str> = r.doc.nets.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, vec!["GND", "+3.3V"]);
        assert_eq!(
            r.doc.net_name(r.doc.tracks[0].net.unwrap()),
            Some("GND"),
            "走线应解析到网名 GND，而不是 code"
        );
        assert_eq!(r.doc.net_name(r.doc.vias[0].net.unwrap()), Some("+3.3V"));
        assert!(r.degradations.is_empty());
    }

    /// net code 在表里找不到时要记账，不能悄悄变成 None。
    #[test]
    fn records_unresolved_net_code() {
        let src = r#"
(kicad_pcb
  (layers (0 "F.Cu" signal))
  (segment (start 0 0) (end 1 1) (width 0.2) (layer "F.Cu") (net 7))
)
"#;
        let r = parse(src, "t").unwrap();
        assert!(r.doc.tracks[0].net.is_none());
        assert_eq!(r.degradations.len(), 1);
        assert!(
            r.degradations[0].contains("net code"),
            "{}",
            r.degradations[0]
        );
    }

    #[test]
    fn rejects_non_kicad_input() {
        assert!(parse("(nope)", "t").is_err());
        assert!(parse("(kicad_pcb (layers", "t").is_err());
    }

    /// 编辑轮廓和各层的显示缓存分别保存。
    #[test]
    fn parses_zone_outline() {
        let src = r#"
(kicad_pcb
  (layers (0 "F.Cu" signal))
  (zone
    (net "GND")
    (layer "F.Cu")
    (priority 2)
    (polygon
      (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10))
    )
    (filled_polygon (layer "F.Cu") (pts (xy 1 1) (xy 9 1) (xy 9 9)))
    (uuid "00000000-0000-0000-0000-00000000000a")
  )
)
"#;
        let r = parse(src, "t").unwrap();
        assert_eq!(r.doc.zones.len(), 1);
        let z = &r.doc.zones[0];
        assert_eq!(z.outline.len(), 4);
        assert_eq!(z.priority, 2);
        assert_eq!(r.zone_fills.len(), 1);
        assert_eq!(r.zone_fills[0].zone, z.id);
        assert_eq!(r.zone_fills[0].layer, LayerId(0));
        assert_eq!(r.zone_fills[0].points[0], Point::new(1_000_000, 1_000_000));
        assert_eq!(z.layers, vec![LayerId(0)]);
        assert_eq!(r.doc.net_name(z.net.unwrap()), Some("GND"));
    }

    /// zone 上同时有 `(net N)` 和 `(net_name "...")` 时，优先用名字：
    /// 没有顶层 net 表的文件只能靠它。
    #[test]
    fn zone_prefers_net_name_over_code() {
        let src = r#"
(kicad_pcb
  (layers (0 "F.Cu" signal))
  (zone
    (net 34)
    (net_name "VCC")
    (layer "F.Cu")
    (polygon (pts (xy 0 0) (xy 10 0) (xy 10 10)))
  )
)
"#;
        let r = parse(src, "t").unwrap();
        assert_eq!(r.doc.nets.len(), 1);
        assert_eq!(r.doc.nets[0].name, "VCC");
    }

    /// 板框：新格式的线宽在 `(stroke (width ...))` 里。
    #[test]
    fn parses_graphics_with_stroke_width() {
        let src = r#"
(kicad_pcb
  (layers (0 "F.Cu" signal) (25 "Edge.Cuts" user))
  (gr_line
    (start 0 0) (end 100 0)
    (stroke (width 0.05) (type solid))
    (layer "Edge.Cuts")
    (uuid "00000000-0000-0000-0000-00000000000b")
  )
  (gr_arc
    (start 0 0) (mid 5 5) (end 10 0)
    (stroke (width 0.1) (type solid))
    (layer "Edge.Cuts")
  )
)
"#;
        let r = parse(src, "t").unwrap();
        assert_eq!(r.doc.graphics.len(), 2);
        assert_eq!(r.doc.graphics[0].width.raw(), 50_000);
        assert!("Edge.Cuts" == r.doc.layer_by_name("Edge.Cuts").unwrap().name);
        match &r.doc.graphics[1].kind {
            GraphicKind::Arc { mid, .. } => assert_eq!(*mid, Point::new(5_000_000, 5_000_000)),
            other => panic!("应为圆弧，实际 {other:?}"),
        }
        assert!(r.degradations.is_empty(), "{:?}", r.degradations);
    }

    /// 层名认识不了的图形要记账，不能悄悄吞掉。
    #[test]
    fn records_unknown_layer_graphics() {
        let src = r#"
(kicad_pcb
  (layers (0 "F.Cu" signal))
  (gr_line (start 0 0) (end 1 1) (layer "No.Such.Layer"))
)
"#;
        let r = parse(src, "t").unwrap();
        assert!(r.doc.graphics.is_empty());
        assert!(
            r.degradations.iter().any(|d| d.contains("gr_line")),
            "{:?}",
            r.degradations
        );
        // 已经记账，所以对账仍成立：丢的是「报过的」，不是「没发现的」
        assert!(r.census.is_balanced(), "{:?}", r.census.unaccounted());
    }

    /// 封装内图形：丝印、装配框、courtyard 都要进模型，且坐标保持相对封装原点。
    #[test]
    fn parses_footprint_graphics() {
        let src = r#"
(kicad_pcb
  (layers (0 "F.Cu" signal) (37 "F.SilkS" user) (35 "F.Fab" user) (31 "B.Cu" signal))
  (footprint "R:R_0603" (layer "F.Cu") (at 10 20)
    (property "Reference" "R1")
    (fp_line (start 0 0) (end 1 1) (stroke (width 0.12)) (layer "F.SilkS"))
    (fp_rect (start 0 0) (end 2 2) (stroke (width 0.1)) (layer "F.Fab"))
    (fp_circle (center 0 0) (end 1 0) (stroke (width 0.1)) (layer "F.Fab"))
    (fp_arc (start 0 0) (mid 1 1) (end 2 0) (stroke (width 0.1)) (layer "F.Fab"))
    (fp_poly (pts (xy 0 0) (xy 1 0) (xy 1 1)) (stroke (width 0)) (fill solid) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu"))
  )
)
"#;
        let r = parse(src, "t").unwrap();
        let fp = &r.doc.footprints[0];
        assert_eq!(fp.graphics.len(), 5, "五种封装图形都要进模型");
        // 相对坐标：封装在 (10,20)，图形仍从 0,0 起算
        match &fp.graphics[0].kind {
            GraphicKind::Line { start, .. } => {
                assert_eq!(*start, Point::default(), "封装内图形应是相对坐标");
            }
            other => panic!("应为直线，实际 {other:?}"),
        }
        assert!(r.census.is_balanced(), "{:?}", r.census.unaccounted());
        assert!(
            r.degradations.iter().all(|d| !d.contains("fp_")),
            "{:?}",
            r.degradations
        );
    }

    /// 通孔焊盘必须有钻孔，贴片焊盘必须没有 —— 这是 SMT/THT 的唯一区分。
    #[test]
    fn parses_pad_drills() {
        let src = r#"
(kicad_pcb
  (layers (0 "F.Cu" signal))
  (footprint "J:Conn" (layer "F.Cu") (at 0 0)
    (property "Reference" "J1")
    (pad "1" thru_hole circle (at 0 0) (size 1.7 1.7) (drill 1.0) (layers "*.Cu"))
    (pad "2" thru_hole oval (at 2 0) (size 2 1) (drill oval 1.2 0.7) (layers "*.Cu"))
    (pad "3" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 1.0 (offset 0.25 -0.5)) (layers "*.Cu"))
    (pad "4" smd rect (at 6 0) (size 1 1) (layers "F.Cu"))
  )
)
"#;
        let r = parse(src, "t").unwrap();
        let pads = &r.doc.footprints[0].pads;
        assert_eq!(pads.len(), 4);

        let round = pads[0].drill.expect("1 号焊盘应有钻孔");
        assert_eq!(round.size, (Nm(1_000_000), Nm(1_000_000)));
        assert_eq!(round.offset, Point::default());

        let oval = pads[1].drill.expect("2 号焊盘应有长圆孔");
        assert_eq!(oval.size, (Nm(1_200_000), Nm(700_000)));

        let shifted = pads[2].drill.expect("3 号焊盘应有偏置钻孔");
        assert_eq!(shifted.offset, Point::new(250_000, -500_000));

        assert!(pads[3].drill.is_none(), "贴片焊盘不应有钻孔");
        assert!(r.census.is_balanced(), "{:?}", r.census.unaccounted());
    }

    /// 顶层 `(arc ...)` 是铜，不是装饰图形：必须进走线，且带层与网。
    #[test]
    fn parses_track_arc() {
        let src = r#"
(kicad_pcb
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (segment (start 0 0) (end 1 0) (width 0.2) (layer "F.Cu") (net "GND"))
  (arc (start 1 0) (mid 2 1) (end 3 0) (width 0.2) (layer "F.Cu") (net "GND"))
)
"#;
        let r = parse(src, "t").unwrap();
        assert_eq!(r.doc.tracks.len(), 2, "弧也是走线");
        let arc = &r.doc.tracks[1];
        assert!(arc.is_arc());
        assert_eq!(arc.width.raw(), 200_000);
        assert_eq!(r.doc.net_name(arc.net.unwrap()), Some("GND"));
        match arc.kind {
            TrackKind::Arc { mid, .. } => assert_eq!(mid, Point::new(2_000_000, 1_000_000)),
            other @ TrackKind::Line { .. } => panic!("应为圆弧，实际 {other:?}"),
        }
        assert!(r.degradations.is_empty(), "{:?}", r.degradations);
    }

    /// 对齐与镜像都在 `(justify ...)` 里。
    #[test]
    fn parses_justify() {
        let src = r#"
(kicad_pcb
  (layers (0 "F.Cu" signal) (37 "F.SilkS" user))
  (footprint "R:R" (layer "F.Cu") (at 0 0)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS")
      (effects (font (size 1 1)) (justify left bottom)))
    (fp_text user "HI" (at 0 0) (layer "F.SilkS")
      (effects (font (size 1 1)) (justify right mirror)))
  )
)
"#;
        let r = parse(src, "t").unwrap();
        let p = &r.doc.footprints[0].properties[0];
        assert_eq!((p.h_align, p.v_align), (HAlign::Left, VAlign::Bottom));
        let t = &r.doc.footprints[0].texts[0];
        assert_eq!((t.h_align, t.v_align), (HAlign::Right, VAlign::Center));
        assert!(t.mirrored);
    }

    /// 层表顺序即叠层顺序；层号只是源文件编号，不能拿来做排序键。
    #[test]
    fn layers_keep_file_order() {
        let src = r#"
(kicad_pcb
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal))
)
"#;
        let r = parse(src, "t").unwrap();
        let names: Vec<&str> = r.doc.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"],
            "保持文件顺序"
        );
        let ids: Vec<u16> = r.doc.layers.iter().map(|l| l.id.0).collect();
        assert_eq!(ids, vec![0, 4, 6, 2], "层号原样保留，不重排");
    }

    /// 网表里声明了但没被引用的网也要进模型：否则 nets 数与 KiCad 对不上，
    /// 「未使用网络」这条检查也永远触发不了。
    #[test]
    fn declared_nets_survive_without_references() {
        let src = r#"
(kicad_pcb
  (layers (0 "F.Cu" signal))
  (net 0 "")
  (net 1 "GND")
  (net 2 "UNUSED")
  (segment (start 0 0) (end 1 1) (width 0.2) (layer "F.Cu") (net 1))
)
"#;
        let r = parse(src, "t").unwrap();
        let names: Vec<&str> = r.doc.nets.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, vec!["GND", "UNUSED"]);
    }
}
