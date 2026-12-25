//! Shared pad stack projection for copper, paste, solder mask and NC cuts.
use super::{
    Point, Result, angle, at, bottom, dim,
    drill::Holes,
    field, flag,
    gerber::{Layer, Stack},
    mm, place, stackup,
};
use crate::design::pad_polygon;
use serde_json::Value;
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Aperture {
    Circle(i64),
    Rectangle {
        w: i64,
        h: i64,
        radius: i64,
        rotation: i64,
    },
}

impl Aperture {
    fn pad(o: &Value) -> Result<Self> {
        if o["type"] == "via" {
            return Ok(Self::Circle(dim(o, "diameter", 600_000)?));
        }
        let w = dim(o, "w", 1_800_000)?;
        let h = dim(o, "h", 650_000)?;
        let radius = match o["shape"].as_str().unwrap_or("rect") {
            "rect" | "rectangle" => 0,
            "circle" | "round" if w == h => return Ok(Self::Circle(w)),
            "oblong" | "oval" => w.min(h) / 2,
            "roundrect" => {
                let ratio = field(o, "roundrect_rratio", 250_000)?;
                if !(0..=500_000).contains(&ratio) {
                    return Err("圆角半径比例超出 0..500000 ppm".into());
                }
                (w.min(h) * ratio + 500_000) / 1_000_000
            }
            shape => return Err(format!("不支持的焊盘形状或尺寸 {shape} ({w} × {h})")),
        };
        let mut rot = angle(o)? % 180;
        let (w, h) = if rot == 90 {
            rot = 0;
            (h, w)
        } else {
            (w, h)
        };
        Ok(Self::Rectangle {
            w,
            h,
            radius,
            rotation: rot,
        })
    }

    fn expand(self, margin: i64) -> Result<Self> {
        let adjust = |n: i64| {
            let value = n + 2 * margin;
            if !(1..10_000_000_000).contains(&value) {
                return Err("焊盘开窗尺寸无效".to_owned());
            }
            Ok(value)
        };
        Ok(match self {
            Self::Circle(d) => Self::Circle(adjust(d)?),
            Self::Rectangle {
                w,
                h,
                radius,
                rotation,
            } => Self::Rectangle {
                w: adjust(w)?,
                h: adjust(h)?,
                radius: if radius == 0 {
                    0
                } else {
                    (radius + margin).max(0)
                },
                rotation,
            },
        })
    }

    pub(super) fn define(self, code: usize) -> String {
        match self {
            Self::Circle(d) => format!("%ADD{code}C,{}*%\n", mm(d)),
            Self::Rectangle {
                w,
                h,
                radius: 0,
                rotation: 0,
            } => format!("%ADD{code}R,{}X{}*%\n", mm(w), mm(h)),
            Self::Rectangle {
                w,
                h,
                radius,
                rotation: 0,
            } if w.min(h) == 2 * radius => format!("%ADD{code}O,{}X{}*%\n", mm(w), mm(h)),
            // Flash a single macro, never four strokes over the pad centre.
            // Gerber rotates both the primitives and their centres about (0,0).
            Self::Rectangle {
                w,
                h,
                radius,
                rotation,
            } => {
                let mut am = format!("%AMPCBC{code}*\n");
                let (core_w, core_h) = (w - 2 * radius, h - 2 * radius);
                if core_w > 0 {
                    writeln!(am, "21,1,{},{},0,0,{rotation}*", mm(core_w), mm(h)).unwrap();
                }
                if radius > 0 {
                    if core_h > 0 {
                        writeln!(am, "21,1,{},{},0,0,{rotation}*", mm(w), mm(core_h)).unwrap();
                    }
                    for x in [-core_w / 2, core_w / 2] {
                        for y in [-core_h / 2, core_h / 2] {
                            writeln!(am, "1,1,{},{},{},{rotation}*", mm(radius * 2), mm(x), mm(y))
                                .unwrap();
                            if core_h == 0 {
                                break;
                            }
                        }
                        if core_w == 0 {
                            break;
                        }
                    }
                }
                writeln!(am, "%\n%ADD{code}PCBC{code}*%").unwrap();
                am
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mount {
    Smd,
    Plated,
    Mechanical,
    Via,
}

fn check_layers(o: &Value, mount: Mount, layers: &[String]) -> Result<(usize, usize)> {
    let span = stackup::span(o, layers).ok_or("焊盘或过孔层对无效")?;
    let expected = match mount {
        Mount::Via => return Ok(span),
        Mount::Smd => {
            let i = if bottom(o)? { layers.len() - 1 } else { 0 };
            (i, i)
        }
        Mount::Plated | Mount::Mechanical => (0, layers.len() - 1),
    };
    if o["layers"].as_array().is_some_and(Vec::is_empty) || span != expected {
        return Err("铜层跨度与安装方式不符".into());
    }
    Ok(span)
}

fn mount(o: &Value, drill: i64) -> Result<Mount> {
    if o["type"] == "via" {
        if drill == 0 || !flag(o, "plated", true)? {
            return Err("过孔需有金属化圆孔".to_owned());
        }
        return Ok(Mount::Via);
    }
    let plated = flag(o, "plated", o["mount"] != "np_thru_hole" && drill > 0)?;
    match o["mount"].as_str() {
        None | Some("smd" | "SMD") if !plated && drill == 0 => Ok(Mount::Smd),
        Some("thru_hole" | "through_hole" | "tht") | None if plated && drill > 0 => {
            Ok(Mount::Plated)
        }
        Some("np_thru_hole") | None if !plated && drill > 0 => Ok(Mount::Mechanical),
        _ => Err("焊盘安装方式、镀铜属性和孔径不一致".into()),
    }
}

fn cut(
    o: &Value,
    rules: &Value,
    mount: Mount,
    drill: i64,
    span: (usize, usize),
    holes: &mut Holes,
) -> Result<()> {
    if drill < field(rules, "min_drill", 0)? {
        return Err("孔径小于最小钻孔规则".into());
    }
    let (bore_x, bore_y) = (dim(o, "drill_x", drill)?, dim(o, "drill_y", drill)?);
    let (width, height) = if mount == Mount::Via {
        let d = dim(o, "diameter", 600_000)?;
        (d, d)
    } else {
        (dim(o, "w", 1_800_000)?, dim(o, "h", 650_000)?)
    };
    if bore_x > width || bore_y > height || drill != bore_x.min(bore_y) {
        return Err("孔径或槽宽超出焊盘".into());
    }
    if mount != Mount::Mechanical
        && ((width - bore_x).min(height - bore_y) < 2 * field(rules, "min_annular_ring", 0)?
            || width == bore_x
            || height == bore_y)
    {
        return Err("孔径或槽长不满足最小环宽".into());
    }
    let centre = at(o)?;
    let (a, b) = drill_path(o, drill)?;
    if bore_x != bore_y && a == b {
        return Err("槽长低于制图分辨率".into());
    }
    holes.add(
        centre,
        mount != Mount::Mechanical,
        mount == Mount::Via && o["via_type"] == "micro",
        span,
        drill,
        (a, b),
    )
}

fn margin(o: &Value, rules: &Value, key: &str) -> Result<i64> {
    field(o, key, field(rules, key, 0)?)
}

pub(in crate::design::board) fn drill_path(o: &Value, drill: i64) -> Result<(Point, Point)> {
    let dx = (dim(o, "drill_x", drill)? - drill) / 2;
    let dy = (dim(o, "drill_y", drill)? - drill) / 2;
    let centre = at(o)?;
    let rotation = angle(o)?;
    Ok((
        place(centre, (-dx, -dy), rotation),
        place(centre, (dx, dy), rotation),
    ))
}

fn mask_flash(land: Aperture, o: &Value, rules: &Value) -> Result<Aperture> {
    land.expand(margin(o, rules, "solder_mask_margin")?)
}

/// Reuse the plotted radius, including the margin and any 90° axis swap.
/// Reapplying the pad's radius ratio to the expanded width would be wrong.
pub(in crate::design::board) fn mask_core(o: &Value, rules: &Value) -> Result<(Value, i64)> {
    if o["shape"] == "polygon" {
        let size = margin(o, rules, "solder_mask_margin")?;
        return Ok((pad_polygon::expanded(o, size)?, 0));
    }
    let (x, y) = at(o)?;
    let mut core = serde_json::json!({"type":"pad","id":o["id"],"x":x,"y":y});
    let r = match mask_flash(Aperture::pad(o)?, o, rules)? {
        Aperture::Circle(d) => {
            core["shape"] = Value::from("circle");
            core["w"] = Value::from(d);
            core["h"] = Value::from(d);
            0
        }
        Aperture::Rectangle {
            w,
            h,
            radius,
            rotation,
        } => {
            core["w"] = Value::from((w - 2 * radius).max(0));
            core["h"] = Value::from((h - 2 * radius).max(0));
            core["rotation"] = Value::from(rotation);
            radius
        }
    };
    Ok((core, r))
}

pub(super) fn land(
    o: &Value,
    rules: &Value,
    stack: &mut Stack,
    holes: &mut Holes,
    fitted: bool,
) -> Result<()> {
    let point: Point = at(o)?;
    let drill = field(o, "drill", if o["type"] == "via" { 300_000 } else { 0 })?;
    let m = mount(o, drill)?;
    let span = check_layers(o, m, &stack.layers)?;
    if o.get("contours").is_some()
        || o.get("points").is_some()
        || o.get("drill_offset").is_some()
        || field(o, "drill_offset_x", 0)? != 0
        || field(o, "drill_offset_y", 0)? != 0
        || o.get("solder_paste_margin_ratio").is_some()
    {
        return Err("不支持自定义焊盘堆叠、非中心孔、独立轮廓或比例开窗".into());
    }
    if o["shape"] == "polygon" || o.get("polygon_nm").is_some() {
        if m != Mount::Smd || drill != 0 || o["type"] != "pad" {
            return Err("多边形仅适用于无孔贴片焊盘".into());
        }
        pad_polygon::validate(o, dim(o, "w", 0)?, dim(o, "h", 0)?)?;
        let side = bottom(o)?;
        if span.0 != span.1 || stack.layers[span.0] != if side { "B.Cu" } else { "F.Cu" } {
            return Err("多边形贴片焊盘只能位于单一外层".into());
        }
        let local = pad_polygon::local(o)?;
        let rotation = angle(o)?;
        let mut plot = |layer, delta| {
            let points: Vec<_> = pad_polygon::offset(&local, delta)?
                .into_iter()
                .map(|p| place(point, p.into(), rotation))
                .collect();
            stack.pad_region(layer, &points)
        };
        plot(Layer::Copper(span.0), 0)?;
        if flag(o, "mask", true)? {
            plot(Layer::Mask(side), margin(o, rules, "solder_mask_margin")?)?;
        }
        if fitted && flag(o, "paste", true)? {
            plot(Layer::Paste(side), margin(o, rules, "solder_paste_margin")?)?;
        }
        return Ok(());
    }
    if m != Mount::Smd {
        cut(o, rules, m, drill, span, holes)?;
    }
    let land = Aperture::pad(o)?;
    let mask = flag(o, "mask", m != Mount::Via || !flag(o, "tented", true)?)?;
    let paste = flag(o, "paste", m == Mount::Smd)?;
    if (matches!(m, Mount::Mechanical | Mount::Via) && paste)
        || (m == Mount::Mechanical && o["net"].as_str().is_some_and(|s| !s.is_empty()))
    {
        return Err("非金属化孔不能接网络，机械孔和过孔不能印锡膏".into());
    }
    for index in span.0..=span.1 {
        if m != Mount::Mechanical && crate::design::routing::on_layer(o, &stack.layers[index]) {
            stack.flash(Layer::Copper(index), land, point)?;
        }
        // Inner lands have no mask or paste. Blind vias open only on the
        // surface they reach, buried vias never open on either surface.
        let side = match stack.layers[index].as_str() {
            "F.Cu" => false,
            "B.Cu" => true,
            _ => continue,
        };
        if mask {
            stack.flash(Layer::Mask(side), mask_flash(land, o, rules)?, point)?;
        }
        if fitted && paste && side == bottom(o)? {
            stack.flash(
                Layer::Paste(side),
                land.expand(margin(o, rules, "solder_paste_margin")?)?,
                point,
            )?;
        }
    }
    Ok(())
}
