//! RS-274X or Gerber X2. One image per physical layer. All apertures are
//! declared before the first operation; coordinate fields are signed 4.6 mm.
use super::{Point, Result, angle, at, dim, field, flag, place, shape::Aperture, stackup};
use crate::design::paste;
use pcb_ir::{Angle, HAlign, Nm, VAlign};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt::Write as _, fs, path::Path};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Layer {
    Copper(usize),
    Mask(bool),
    Paste(bool),
    Silk(bool),
    Profile,
}
impl Layer {
    pub(super) fn label(self, layers: &[String]) -> (String, String) {
        let (name, function) = match self {
            Self::Copper(i) => {
                let side = if i == 0 {
                    "Top"
                } else if i + 1 == layers.len() {
                    "Bot"
                } else {
                    "Inr"
                };
                return (
                    layers[i].replace('.', "_"),
                    format!("Copper,L{},{side}", i + 1),
                );
            }
            Self::Mask(false) => ("F_Mask", "Soldermask,Top"),
            Self::Mask(true) => ("B_Mask", "Soldermask,Bot"),
            Self::Paste(false) => ("F_Paste", "Paste,Top"),
            Self::Paste(true) => ("B_Paste", "Paste,Bot"),
            Self::Silk(false) => ("F_Silkscreen", "Legend,Top"),
            Self::Silk(true) => ("B_Silkscreen", "Legend,Bot"),
            Self::Profile => ("Edge_Cuts", "Profile,NP"),
        };
        (name.to_owned(), function.to_owned())
    }

    fn copper(o: &Value, layers: &[String]) -> Result<Self> {
        let name = o["layer"].as_str().unwrap_or("F.Cu");
        stackup::index(name, layers)
            .map(Self::Copper)
            .ok_or_else(|| format!("未启用铜层 {name}"))
    }

    fn graphic(o: &Value, layers: &[String]) -> Result<Self> {
        match o["layer"].as_str() {
            None | Some("Top Overlay" | "Top Silkscreen" | "F.SilkS") => Ok(Self::Silk(false)),
            Some("Bottom Overlay" | "Bottom Silkscreen" | "B.SilkS") => Ok(Self::Silk(true)),
            Some("F.Mask") => Ok(Self::Mask(false)),
            Some("B.Mask") => Ok(Self::Mask(true)),
            Some("F.Paste") => Ok(Self::Paste(false)),
            Some("B.Paste") => Ok(Self::Paste(true)),
            _ => Self::copper(o, layers),
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Format {
    Rs274x,
    X2,
}

// Preserve the physical image in nm, independent of any D-code assignment,
// text encoding or file format. It is also the reference for CAM readback.
#[derive(Debug, PartialEq)]
pub(super) enum Primitive {
    Stroke(i64, Vec<Point>),
    Region(Vec<Point>),
    Flash(Aperture, Point),
}

impl Primitive {
    fn tool(&self) -> Aperture {
        match self {
            Self::Stroke(width, _) => Aperture::Circle(*width),
            Self::Region(_) => Aperture::Circle(100_000),
            Self::Flash(aperture, _) => *aperture,
        }
    }
}

#[derive(Default)]
pub(super) struct Image(pub(super) Vec<Primitive>);

fn check_xy((x, y): Point) -> Result<()> {
    if x.unsigned_abs() >= 10_000_000_000 || y.unsigned_abs() >= 10_000_000_000 {
        return Err("图元超出 4.6 公制范围".into());
    }
    Ok(())
}

impl Image {
    fn stroke(&mut self, pts: &[Point], width: i64, closed: bool) -> Result<()> {
        let first = *pts.first().ok_or("图形没有顶点")?;
        let mut path = pts.to_vec();
        path.iter().copied().try_for_each(check_xy)?;
        if closed {
            path.push(first);
        }
        self.0.push(Primitive::Stroke(width, path));
        Ok(())
    }

    fn region(&mut self, pts: &[Point]) -> Result<()> {
        if pts.len() < 3 || area(pts) == 0 {
            return Err("制造图形包含退化区域".into());
        }
        pts.iter().copied().try_for_each(check_xy)?;
        self.0.push(Primitive::Region(pts.to_vec()));
        Ok(())
    }

    fn serialize(&self, format: Format, layer: Layer, function: &str) -> String {
        let mut output = String::new();
        if format == Format::X2 {
            let polarity = if matches!(layer, Layer::Mask(_)) {
                "Negative"
            } else {
                "Positive"
            };
            writeln!(output,
                "%TF.GenerationSoftware,PCBCraft,PCBCraft,{}*%\n%TF.FileFunction,{function}*%\n%TF.FilePolarity,{polarity}*%\n%TF.Part,Single*%",
                env!("CARGO_PKG_VERSION")
            ).unwrap();
        }
        output.push_str("%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\n");
        let mut apertures = BTreeMap::new();
        for primitive in &self.0 {
            let next = apertures.len() + 10;
            apertures.entry(primitive.tool()).or_insert(next);
        }
        for (&aperture, &code) in &apertures {
            output.push_str(&aperture.define(code));
        }
        output.push_str("G01*\n");
        let mut active = None;
        for primitive in &self.0 {
            let code = apertures[&primitive.tool()];
            // D-code changes inside G36..G37 are invalid.
            if active != Some(code) {
                writeln!(output, "D{code}*").unwrap();
                active = Some(code);
            }
            match primitive {
                Primitive::Flash(_, (x, y)) => writeln!(output, "X{x}Y{y}D03*").unwrap(),
                Primitive::Stroke(_, points) | Primitive::Region(points) => {
                    let region = matches!(primitive, Primitive::Region(_));
                    if region {
                        output.push_str("G36*\n");
                    }
                    let (x, y) = points[0];
                    writeln!(output, "X{x}Y{y}D02*").unwrap();
                    for (x, y) in points.iter().skip(1).chain(region.then_some(&points[0])) {
                        writeln!(output, "X{x}Y{y}D01*").unwrap();
                    }
                    if region {
                        output.push_str("G37*\n");
                    }
                }
            }
        }
        output.push_str("M02*\n");
        output
    }
}

#[derive(Default)]
pub(super) struct Stack {
    pub(super) layers: Vec<String>,
    pub(super) images: BTreeMap<Layer, Image>,
}

// Compare physical profile segments, including edges of separate cutouts and
// outlines built from unordered straight segments. Using integer orientation
// tests keeps touching and near-parallel contours unambiguous at nm resolution.
fn turn(a: Point, b: Point, c: Point) -> i128 {
    i128::from(b.0 - a.0) * i128::from(c.1 - a.1) - i128::from(b.1 - a.1) * i128::from(c.0 - a.0)
}

fn check_profile(image: &Image) -> Result<()> {
    let mut edges = Vec::new();
    let mut degree = BTreeMap::<Point, usize>::new();
    for item in &image.0 {
        let Primitive::Stroke(_, path) = item else {
            return Err("板框只能包含线段".into());
        };
        for (&a, &b) in path.iter().zip(path.iter().skip(1)) {
            if a == b {
                return Err("板框含零长度边".into());
            }
            *degree.entry(a).or_default() += 1;
            *degree.entry(b).or_default() += 1;
            edges.push((a.min(b), a.max(b)));
        }
    }
    if degree.len() < 3 || degree.values().any(|&n| n != 2) {
        return Err("板框未闭合、缺失或包含分叉".into());
    }
    edges.sort_unstable();
    for (i, &(a, b)) in edges.iter().enumerate() {
        for &(c, d) in &edges[i + 1..] {
            if c.0 > b.0 {
                break;
            }
            if c.1.min(d.1) > a.1.max(b.1) || c.1.max(d.1) < a.1.min(b.1) {
                continue;
            }
            let (u, v) = (turn(a, b, c).signum(), turn(a, b, d).signum());
            if u == 0 && v == 0 {
                // Lexicographic order is also the segment order on a line.
                // Adjacent segments may meet but must never double back.
                if c < b {
                    return Err(format!("板框线段重叠，位置 {c:?} nm"));
                }
            } else if a != c
                && b != c
                && b != d
                && u * v <= 0
                && turn(c, d, a).signum() * turn(c, d, b).signum() <= 0
            {
                return Err(format!("板框自交或轮廓相交，线段 {a:?} 到 {b:?} nm"));
            }
        }
    }
    Ok(())
}

fn points(v: &Value) -> Result<Vec<Point>> {
    v.as_array()
        .ok_or("缺少顶点列表")?
        .iter()
        .map(|row| {
            let pair = row
                .as_array()
                .filter(|p| p.len() == 2)
                .ok_or("顶点必须是 X、Y 整数坐标")?;
            let p = (
                pair[0].as_i64().ok_or("X 必须为纳米整数")?,
                pair[1].as_i64().ok_or("Y 必须为纳米整数")?,
            );
            check_xy(p)?;
            Ok(p)
        })
        .collect()
}

fn area(pts: &[Point]) -> i128 {
    pts.iter()
        .zip(pts.iter().cycle().skip(1))
        .map(|(&(x, y), &(u, v))| i128::from(x) * i128::from(v) - i128::from(y) * i128::from(u))
        .sum()
}

fn rectangle(o: &Value) -> Result<Vec<Point>> {
    let (w, h) = (dim(o, "w", 0)?, dim(o, "h", 0)?);
    let radius = field(o, "radius", 0)?;
    if radius < 0 || radius * 2 > w.min(h) {
        return Err("板框圆角半径无效".into());
    }
    let (left, base) = (-w / 2, -h / 2);
    let (right, top) = (left + w, base + h);
    let centre = at(o)?;
    let rot = angle(o)?;
    if radius == 0 {
        return Ok([(left, base), (right, base), (right, top), (left, top)]
            .map(|q| place(centre, q, rot))
            .to_vec());
    }
    // Legacy outlines may store a corner radius without canonical points.
    // Match board.outline's 6-degree subdivision on each quarter circle.
    let mut pts = Vec::with_capacity(64);
    for (q, start) in [
        ((right - radius, top - radius), 0),
        ((left + radius, top - radius), 90),
        ((left + radius, base + radius), 180),
        ((right - radius, base + radius), 270),
    ] {
        for i in 0..=15 {
            let point = place(q, (radius, 0), start + i * 6);
            pts.push(place(centre, point, rot));
        }
    }
    if pts.first() == pts.last() {
        pts.pop();
    }
    Ok(pts)
}

pub(super) fn outline(o: &Value) -> Result<(Vec<Point>, bool)> {
    let mut pts = if let Some(list) = o.get("points") {
        let mut pts = points(list)?;
        if pts.len() > 1 && pts.first() == pts.last() {
            pts.pop();
        }
        pts
    } else if o["x2"].is_i64() {
        return Ok((
            vec![at(o)?, (field(o, "x2", 0)?, field(o, "y2", 0)?)],
            false,
        ));
    } else {
        rectangle(o)?
    };
    pts.dedup();
    if pts.len() < 3 || area(&pts) == 0 {
        return Err("轮廓至少需要三个不共线的顶点".into());
    }
    Ok((pts, true))
}

pub(super) fn text_paths(o: &Value, mirrored: bool) -> Result<Vec<Vec<Point>>> {
    if flag(o, "hidden", false)? {
        return Ok(vec![]);
    }
    let s = o["text"]
        .as_str()
        .or_else(|| o["name"].as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or("空文字")?;
    // The plotter must not silently replace characters with the font's
    // missing-glyph box. Restrict this path to the complete ASCII subset.
    if !s
        .chars()
        .all(|c| c.is_ascii_graphic() || c == ' ' || c == '\n')
    {
        return Err("制造丝印需要可打印 ASCII 字符；请将其他字形转为轮廓".into());
    }
    let (x, y) = at(o)?;
    let thickness = dim(o, "thickness", 150_000)?;
    let size = dim(o, "size", dim(o, "height", 1_000_000)?)?;
    let layout = pcb_render::font::Layout {
        at: pcb_ir::Point::new(x, -y),
        size: (Nm(size), Nm(size)),
        thickness: Nm(thickness),
        rotation: Angle::from_deg(angle(o)? as i32),
        mirrored: flag(o, "mirrored", mirrored)?,
        h_align: HAlign::Center,
        v_align: VAlign::Center,
    };
    Ok(layout
        .strokes(s)
        .into_iter()
        .map(|row| row.into_iter().map(|p| (p.x.raw(), -p.y.raw())).collect())
        .collect())
}

impl Stack {
    pub(super) fn new(layers: Vec<String>) -> Self {
        Self {
            layers,
            ..Self::default()
        }
    }

    pub(super) fn flash(&mut self, layer: Layer, aperture: Aperture, p: Point) -> Result<()> {
        let image = self.images.entry(layer).or_default();
        check_xy(p)?;
        image.0.push(Primitive::Flash(aperture, p));
        Ok(())
    }

    pub(super) fn pad_region(&mut self, layer: Layer, points: &[Point]) -> Result<()> {
        // Even a valid local contour can collapse when rotated and rounded.
        let vertices: Vec<_> = points.iter().copied().map(<[i64; 2]>::from).collect();
        paste::validate_polygon(&vertices).map_err(|e| e.replace("钢网", "焊盘"))?;
        self.images.entry(layer).or_default().region(points)
    }

    pub(super) fn paste_windows(&mut self, footprint: &Value) -> Result<()> {
        let windows = paste::apertures(footprint)?;
        if windows.is_empty() {
            return Ok(());
        }
        let centre = at(footprint)?;
        let rotation = angle(footprint)?;
        for (i, mut window) in windows.into_iter().enumerate() {
            let context = |e: String| format!("paste_apertures[{i}]：{e}");
            if window.bottom && self.layers.len() < 2 {
                return Err(context("单面铜板未启用底层钢网".into()));
            }
            // The instance declares the physical paste face. Both faces use
            // top-view coordinates, and pad expansion never applies here.
            for point in &mut window.points {
                *point = place(centre, (*point).into(), rotation).into();
            }
            // Rounding a non-orthogonal rotation to nm can collapse edges.
            if rotation % 90 != 0 {
                paste::validate_polygon(&window.points).map_err(context)?;
            }
            let points: Vec<_> = window.points.into_iter().map(Point::from).collect();
            self.images
                .entry(Layer::Paste(window.bottom))
                .or_default()
                .region(&points)
                .map_err(context)?;
        }
        Ok(())
    }

    pub(super) fn draw(&mut self, o: &Value) -> Result<()> {
        if o.get("mid_x").is_some() || o.get("mid_y").is_some() || o.get("pts").is_some() {
            return Err("原生制造不支持此曲线，请先离散为可审核的线段".into());
        }
        match o["type"].as_str() {
            Some("track") => {
                let layer = Layer::copper(o, &self.layers)?;
                let a = at(o)?;
                let b = (field(o, "x2", 0)?, field(o, "y2", 0)?);
                if a == b || o.get("points").is_some() {
                    return Err("无效直线走线".into());
                }
                self.images.entry(layer).or_default().stroke(
                    &[a, b],
                    dim(o, "width", 250_000)?,
                    false,
                )
            }
            Some("zone") => {
                let layer = Layer::copper(o, &self.layers)?;
                let regions = o["filled_polygons"]
                    .as_array()
                    .filter(|v| !v.is_empty())
                    .ok_or("覆铜尚未填充或为空，请先重新铺铜")?;
                let image = self.images.entry(layer).or_default();
                for region in regions {
                    image.region(&points(region)?)?;
                }
                Ok(())
            }
            Some("text") => {
                let layer = Layer::graphic(o, &self.layers)?;
                let mirrored = match layer {
                    Layer::Copper(i) => self.layers[i] == "B.Cu",
                    Layer::Silk(back) | Layer::Mask(back) | Layer::Paste(back) => back,
                    Layer::Profile => false,
                };
                let image = self.images.entry(layer).or_default();
                for path in text_paths(o, mirrored)? {
                    image.stroke(&path, dim(o, "thickness", 150_000)?, false)?;
                }
                Ok(())
            }
            Some("outline" | "silk") => {
                let profile = o["type"] == "outline";
                let layer = if profile {
                    Layer::Profile
                } else {
                    Layer::graphic(o, &self.layers)?
                };
                let (pts, closed) = outline(o)?;
                let width = dim(o, "width", if profile { 50_000 } else { 150_000 })?;
                self.images
                    .entry(layer)
                    .or_default()
                    .stroke(&pts, width, closed)
            }
            _ => Err("意外的绘图类型".into()),
        }
    }

    pub(super) fn complete(&mut self) -> Result<()> {
        check_profile(self.images.get(&Layer::Profile).ok_or("缺少板框")?)?;
        if !self.images.keys().any(|l| matches!(l, Layer::Copper(_))) {
            return Err("没有可输出的铜图形".into());
        }
        // Keep empty planes in the set. Omitting one would shift the layer
        // numbering expected by the drill files and downstream CAM tools.
        for i in 0..self.layers.len() {
            self.images.entry(Layer::Copper(i)).or_default();
        }
        self.images.entry(Layer::Mask(false)).or_default();
        if self.layers.len() > 1 {
            self.images.entry(Layer::Mask(true)).or_default();
        }
        Ok(())
    }

    pub(super) fn write(&self, dir: &Path, format: Format) -> Result<Value> {
        let mut names = Vec::new();
        let mut functions = BTreeMap::new();
        for (&layer, image) in &self.images {
            let (name, function) = layer.label(&self.layers);
            let filename = format!("Board-{name}.gbr");
            fs::write(
                dir.join(&filename),
                image.serialize(format, layer, &function),
            )
            .map_err(|e| e.to_string())?;
            functions.insert(filename, function.clone());
            names.push(function);
        }
        let kind = match format {
            Format::X2 => "Gerber X2",
            Format::Rs274x => "Gerber RS-274X",
        };
        let mut report = json!({"copper_layers":self.layers,"layers":names,"diagnostics":[],
            "log":format!("{kind}，{} 个铜层，共 {} 个文件，4.6 公制，阻焊为负片，底层保持顶视坐标。请另行输出钻孔。",self.layers.len(),names.len())});
        if format == Format::Rs274x {
            report["file_functions"] = json!(functions);
        }
        Ok(report)
    }
}
