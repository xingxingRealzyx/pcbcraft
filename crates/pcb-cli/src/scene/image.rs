use super::geometry::{self, Bounds, Pt, Role, Shape, at, number};
use super::{Filter, Options, Result, items, kind, object_layer};
use serde_json::{Value, json};
use std::{fmt::Write as _, io::Write as _, path::Path};
use tiny_skia::{
    FillRule, LineCap, LineJoin, Mask, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

struct Mark {
    path: Shape,
    color: u32,
    alpha: u8,
}

struct Artwork {
    marks: Vec<Mark>,
    count: usize,
    highlighted: usize,
    dark: bool,
    background: u32,
}

impl Artwork {
    fn ink(&self, layer: &str, ty: &str) -> u32 {
        match (ty, layer, self.dark) {
            ("keepout", _, _) => 0xc9_7d_ad,
            ("wire" | "junction" | "power" | "net_label" | "port", _, true) => 0x45_d3_aa,
            ("wire" | "junction" | "power" | "net_label" | "port", _, false) => 0x00_7b_77,
            ("bus", _, _) => 0x57_8d_e0,
            ("footprint", _, _) | (_, "Edge.Cuts", _) => 0xbc_a9_6b,
            ("via", _, true) => 0xe6_c1_90,
            ("via", _, false) => 0x91_56_2c,
            (_, "F.Cu", true) => 0xd9_82_67,
            (_, "F.Cu", false) => 0xb3_50_31,
            (_, "B.Cu", true) => 0x73_9c_d3,
            (_, "B.Cu", false) => 0x26_52_95,
            (_, l, _) if pcb_session::design::stackup::is_copper(l) => {
                let i = pcb_session::design::stackup::ordinal(l).unwrap_or(0);
                [
                    0xd4_9f_41, 0x3a_b4_7c, 0x95_75_d2, 0x27_a5_b5, 0xcb_69_9b, 0x88_ab_46,
                ][i % 6]
            }
            (_, "F.SilkS", true) => 0xd7_ca_93,
            (_, "B.SilkS", true) => 0xac_9e_b7,
            (_, _, true) => 0xd2_d9_de,
            (_, _, false) => 0x31_46_4e,
        }
    }
    fn add(&mut self, path: Shape, ink: u32, lit: bool, dim: bool) {
        let color = if path.role == Role::Hole {
            self.background
        } else if lit {
            if self.dark { 0x55_ed_ff } else { 0x00_7a_cc }
        } else {
            ink
        };
        let mut alpha = match path.role {
            Role::Zone => 90,
            Role::Body => 42,
            _ => 255,
        };
        if dim && !lit && path.role != Role::Hole {
            alpha /= 3;
        }
        self.marks.push(Mark { path, color, alpha });
    }

    fn build(doc: &Value, f: &Filter) -> Result<Self> {
        let p = f.options;
        let board = matches!(doc["kind"].as_str(), Some("pcb" | "pcblib"));
        let dark = match p.theme.as_deref() {
            None => board,
            Some("dark") => true,
            Some("light") => false,
            _ => return Err("theme must be light or dark".into()),
        };
        let mut art = Self {
            marks: Vec::new(),
            count: 0,
            highlighted: 0,
            dark,
            background: if dark { 0x19_21_29 } else { 0xfc_fb_f5 },
        };
        let data = &doc["data"];
        let dim = p.highlight_net.is_some() || !p.highlight_ids.is_empty();
        let labels = p.labels.unwrap_or(!board);
        let mut objects = items(&data["objects"]).iter().collect::<Vec<_>>();
        objects.sort_by_key(|o| match kind(o) {
            "zone" | "keepout" => 0,
            "footprint" | "component" => 1,
            "track" if object_layer(o) == "B.Cu" => 2,
            "track" | "wire" | "bus" => 3,
            "pad" | "junction" | "via" => 4,
            _ => 5,
        });
        let imported = data["imported_kicad"] == true;
        for o in objects {
            let net = f.net(o);
            if !f.accepts(o, net) || !f.accepts_layers(o) {
                continue;
            }
            let lit = p
                .highlight_ids
                .contains(o["id"].as_str().unwrap_or_default())
                || p.highlight_net.as_deref().is_some_and(|n| Some(n) == net);
            let paths = geometry::object(o, board, labels && !imported)?;
            let mut color = art.ink(object_layer(o), kind(o));
            if kind(o) == "pad"
                && p.layers
                    .as_ref()
                    .is_some_and(|l| l.len() == 1 && super::layer(&l[0]) == "B.Cu")
            {
                color = art.ink("B.Cu", "pad");
            }
            for path in paths {
                if imported
                    && kind(o) == "footprint"
                    && !lit
                    && p.object_ids.is_none()
                    && p.types.is_none()
                {
                    continue;
                }
                let ink = match path.role {
                    Role::Label if kind(o) == "pad" => {
                        if dark {
                            0x40_23_1b
                        } else {
                            0xff_ff_ff
                        }
                    }
                    Role::Label if kind(o) != "text" => art.ink("", ""),
                    _ => color,
                };
                let number = kind(o) == "pad" && path.role == Role::Label;
                art.add(path, ink, lit && !number, dim && !number);
            }
            art.count += 1;
            art.highlighted += usize::from(lit);
        }
        if imported {
            art.artwork(data, f, dim)?;
        }
        art.marks.sort_by_key(|m| match m.path.role {
            Role::Zone => 0,
            Role::Hole => 3,
            Role::Label => 2,
            _ => 1,
        });
        Ok(art)
    }

    // The projected drawing also contains graphics that have no editable
    // object: board edges, text strokes, filled zones and drill apertures.
    fn artwork(&mut self, data: &Value, f: &Filter, dim: bool) -> Result<()> {
        let p = f.options;
        let by_id: std::collections::HashMap<_, _> = items(&data["objects"])
            .iter()
            .filter_map(|o| o["id"].as_str().map(|id| (id, o)))
            .collect();
        for item in items(&data["drawing"]) {
            let layer = object_layer(item);
            let owner = item["owner"].as_str().unwrap_or_default();
            let drill = layer == "Drills";
            let zone = item["role"] == "zone";
            if !f.visible(layer)
                || (drill
                    && item["drill_layers"].as_array().is_some_and(|ls| {
                        !ls.iter().filter_map(Value::as_str).any(|l| f.visible(l))
                    }))
                || (layer.ends_with(".Cu") && !zone)
                || p.object_ids
                    .as_ref()
                    .is_some_and(|ids| !ids.contains(owner))
                || p.types.as_ref().is_some_and(|ts| {
                    !ts.iter().any(|ty| {
                        ty == if zone {
                            "zone"
                        } else {
                            by_id.get(owner).map_or("", |o| kind(o))
                        }
                    })
                })
            {
                continue;
            }
            let net = item["net"].as_str();
            if p.net.as_deref().is_some_and(|name| Some(name) != net) {
                continue;
            }
            let lit = p.highlight_ids.contains(owner)
                || p.highlight_net.as_deref().is_some_and(|s| Some(s) == net);
            let path = if kind(item) == "circle" {
                Shape::dot(at(item), 2. * number(item, "r", 0.))
            } else {
                let filled = item["fill"] == true || kind(item) == "polygon";
                Shape::path(
                    geometry::vertices(&item["pts"])?,
                    number(item, "width", 0.),
                    filled || item["closed"] == true,
                    filled,
                )
            };
            let role = if drill {
                Role::Hole
            } else if zone {
                Role::Zone
            } else {
                Role::Main
            };
            self.add(path.role(role), self.ink(layer, ""), lit, dim);
        }
        Ok(())
    }
}

struct View {
    width: u32,
    height: u32,
    origin: Pt,
    sx: f64,
    sy: f64,
    clip: Rect,
}

impl View {
    fn new(opts: &Options, bounds: Bounds) -> Result<Self> {
        let w = opts.width.unwrap_or(1600);
        let h = opts.height.unwrap_or(1000);
        let pad = opts.padding_px.unwrap_or(32.min(w.min(h) / 12));
        if !(16..=8192).contains(&w)
            || !(16..=8192).contains(&h)
            || w * h > 32_000_000
            || pad > (w.min(h) - 1) / 2
        {
            return Err("invalid image size or padding_px".into());
        }
        let [left, bottom, right, top] = bounds.0;
        let scale =
            (f64::from(w - 2 * pad) / (right - left)).min(f64::from(h - 2 * pad) / (top - bottom));
        let sx = if opts.mirrored { -scale } else { scale };
        let sy = -scale;
        let origin = [
            f64::from(w) / 2. - left.midpoint(right) * sx,
            f64::from(h) / 2. - bottom.midpoint(top) * sy,
        ];
        let dx = (right - left) * scale;
        let dy = (top - bottom) * scale;
        let clip = Rect::from_xywh(
            ((f64::from(w) - dx) / 2.) as f32,
            ((f64::from(h) - dy) / 2.) as f32,
            dx as f32,
            dy as f32,
        )
        .ok_or("invalid projection")?;
        Ok(Self {
            width: w,
            height: h,
            origin,
            sx,
            sy,
            clip,
        })
    }
    fn project(&self, [x, y]: Pt) -> [f32; 2] {
        [
            (self.origin[0] + x * self.sx) as f32,
            (self.origin[1] + y * self.sy) as f32,
        ]
    }
}

fn rgb(color: u32) -> [u8; 3] {
    [(color >> 16) as u8, (color >> 8) as u8, color as u8]
}

struct Canvas {
    svg: String,
    png: Option<Pixmap>,
    mask: Option<Mask>,
}

impl Canvas {
    fn new(view: &View, background: u32, format: &str) -> Result<Self> {
        let (w, h) = (view.width, view.height);
        let r = view.clip;
        if format == "svg" {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">
<rect width="{w}" height="{h}" fill="#{background:06x}"/>
<defs><clipPath id="crop"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath></defs>
<g clip-path="url(#crop)" stroke-linecap="round" stroke-linejoin="round" fill-rule="evenodd">
"##,
                r.x(),
                r.y(),
                r.width(),
                r.height()
            );
            return Ok(Self {
                svg,
                png: None,
                mask: None,
            });
        }
        let [red, green, blue] = rgb(background);
        let mut png = Pixmap::new(w, h).ok_or("invalid PNG dimensions")?;
        png.fill(tiny_skia::Color::from_rgba8(red, green, blue, 255));
        let mut mask = Mask::new(w, h).ok_or("invalid crop")?;
        mask.fill_path(
            &PathBuilder::from_rect(r),
            FillRule::Winding,
            true,
            Transform::identity(),
        );
        Ok(Self {
            svg: String::new(),
            png: Some(png),
            mask: Some(mask),
        })
    }

    fn paint(&mut self, group: &[Mark], view: &View) {
        let first = &group[0];
        let s = &first.path;
        let Some(&start) = s.points.first() else {
            return;
        };
        let ink = first.color;
        let dot = s.points.len() == 1;
        let width = (s.radius * -view.sy * 2.).max(0.72) as f32;
        let fill = dot || s.filled;
        let stroke = !dot && (!s.filled || s.radius > 0.);
        let mut pb = PathBuilder::new();
        let mut path = String::new();
        if dot {
            let [x, y] = view.project(start);
            pb.push_circle(x, y, width / 2.);
            if self.png.is_none() {
                let _ = writeln!(
                    self.svg,
                    r##"<circle cx="{x}" cy="{y}" r="{}" fill="#{ink:06x}" opacity="{:.3}"/>"##,
                    width / 2.,
                    f64::from(first.alpha) / 255.
                );
                return;
            }
        } else {
            for m in group {
                for (i, &at) in m.path.points.iter().enumerate() {
                    let [x, y] = view.project(at);
                    if self.png.is_some() {
                        if i == 0 {
                            pb.move_to(x, y);
                        } else {
                            pb.line_to(x, y);
                        }
                    } else {
                        let _ = write!(path, "{}{x:.3} {y:.3}", if i == 0 { "M" } else { "L" });
                    }
                }
                if m.path.closed {
                    if self.png.is_some() {
                        pb.close();
                    } else {
                        path.push('Z');
                    }
                }
            }
        }
        if let Some(png) = &mut self.png {
            let Some(curve) = pb.finish() else { return };
            let mut paint = Paint::default();
            let [red, green, blue] = rgb(ink);
            paint.set_color_rgba8(red, green, blue, first.alpha);
            if fill {
                png.fill_path(
                    &curve,
                    &paint,
                    FillRule::EvenOdd,
                    Transform::identity(),
                    self.mask.as_ref(),
                );
            }
            if stroke {
                let style = Stroke {
                    width,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                if s.role == Role::Body {
                    paint.set_color_rgba8(red, green, blue, first.alpha.saturating_mul(5));
                }
                png.stroke_path(
                    &curve,
                    &paint,
                    &style,
                    Transform::identity(),
                    self.mask.as_ref(),
                );
            }
        } else {
            let color = format!("#{ink:06x}");
            let alpha = f64::from(first.alpha) / 255.;
            let _ = writeln!(
                self.svg,
                r#"<path d="{path}" fill="{}" fill-opacity="{alpha:.3}" stroke="{}" stroke-width="{width}" stroke-opacity="{:.3}"/>"#,
                if fill { &color } else { "none" },
                if stroke { &color } else { "none" },
                if s.role == Role::Body {
                    alpha * 5.
                } else {
                    alpha
                }
            );
        }
    }

    fn finish(mut self) -> Result<Vec<u8>> {
        if let Some(png) = self.png {
            png.encode_png().map_err(|e| e.to_string())
        } else {
            self.svg.push_str("</g></svg>\n");
            Ok(self.svg.into_bytes())
        }
    }
}

fn save(path: &Path, overwrite: bool, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    tmp.write_all(bytes).map_err(|e| e.to_string())?;
    if overwrite {
        tmp.persist(path)
    } else {
        tmp.persist_noclobber(path)
    }
    .map_err(|e| format!("{}: {}", path.display(), e.error))?;
    Ok(())
}

pub(super) fn render(doc: &Value, f: &Filter, crop: Option<Bounds>) -> Result<Value> {
    let p = f.options;
    let path = p.path.as_deref().ok_or("missing output path")?;
    let format = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(format.as_str(), "png" | "svg") {
        return Err("path must end in .png or .svg".into());
    }
    if !p.overwrite && path.exists() {
        return Err(format!("output already exists: {}", path.display()));
    }
    let art = Artwork::build(doc, f)?;
    let bounds = crop.unwrap_or_else(|| {
        let projected = art
            .marks
            .iter()
            .filter_map(|m| m.path.bounds())
            .reduce(Bounds::union);
        let [left, bottom, right, top] = projected.unwrap_or(Bounds([-30e6, -20e6, 30e6, 20e6])).0;
        let pad_x = (100_000. - (right - left)).max(0.) / 2.;
        let pad_y = (100_000. - (top - bottom)).max(0.) / 2.;
        Bounds([left - pad_x, bottom - pad_y, right + pad_x, top + pad_y])
    });
    let view = View::new(p, bounds)?;
    let mut canvas = Canvas::new(&view, art.background, &format)?;
    // Group adjacent native fill triangles so their common edges don't create
    // visible cracks. Imported copper uses its original even-odd contours.
    for group in art.marks.chunk_by(|a, b| {
        a.path.role == Role::Zone
            && b.path.role == Role::Zone
            && a.color == b.color
            && a.alpha == b.alpha
    }) {
        if group
            .iter()
            .any(|m| m.path.bounds().is_some_and(|r| r.overlaps(bounds)))
        {
            canvas.paint(group, &view);
        }
    }
    let bytes = canvas.finish()?;
    save(path, p.overwrite, &bytes)?;
    Ok(
        json!({"path":path,"format":format,"width":view.width,"height":view.height,
        "size_px":[view.width,view.height],"mirrored_x":p.mirrored,"nm_per_px":-1./view.sy,
        "bounds_nm":bounds.nm(),"object_count":art.count,"highlighted_count":art.highlighted,
        "transform":{"origin_px":view.origin,"px_per_nm":[view.sx,view.sy]}}),
    )
}
