//! Standalone vector plotter. World coordinates use Y-up nanometres, SVG uses Y-down mm.
use pcb_ir::{Angle, HAlign, Nm, Point, VAlign};
use serde_json::Value;
use std::fmt::Write;

fn pos(o: &Value, k: &str) -> f64 {
    o[k].as_i64().unwrap_or_default() as f64 / 1e6
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn text(o: &Value, k: &str) -> String {
    esc(o[k].as_str().unwrap_or_default())
}
fn path(points: &Value) -> String {
    let mut s = String::new();
    for (i, p) in points.as_array().into_iter().flatten().enumerate() {
        let _ = write!(
            s,
            "{}{} {}",
            if i == 0 { "M" } else { "L" },
            p[0].as_f64().unwrap_or(0.) / 1e6,
            -p[1].as_f64().unwrap_or(0.) / 1e6
        );
    }
    s + "Z"
}
fn component(out: &mut String, component: &Value, w: f64, h: f64) {
    // Short symbols below connect to two pins at +/-2.54 mm. Four-pad
    // crystals have separate case pins; show their named package instead.
    let simple = component["pins"].as_array().is_some_and(|pins| {
        pins.len() == 2
            && pins.iter().all(|pin| {
                matches!(pin["x2"].as_i64(), Some(2_540_000 | -2_540_000)) && pin["y2"] == 0
            })
    });
    let icon = match component["symbol_kind"]
        .as_str()
        .filter(|_| simple)
        .unwrap_or_default()
    {
        "resistor" => "M-2.54 0H-2V-.75H2V.75H-2V0M2 0H2.54",
        "capacitor" => "M-2.54 0H-.38M-.38 -1.25V1.25M.38 -1.25V1.25M.38 0H2.54",
        "diode" | "led" => "M-2.54 0H-1M-1 -1.1V1.1M-1 0L1 -1.1V1.1ZM1 0H2.54",
        "crystal" => "M-2.54 0H-1M-1 -1V1M1 -1V1M1 0H2.54M-.55 -1.4H.55V1.4H-.55Z",
        "switch" => "M-2.54 0H-1.5L1.3 -1.3M1.5 0H2.54M1.3 0h.4",
        _ => "",
    };
    if icon.is_empty() {
        let _ = write!(
            out,
            "<rect x='{}' y='{}' width='{w}' height='{h}' fill='#f0f6f7'/>",
            -w / 2.,
            -h / 2.
        );
    } else {
        let _ = write!(out, "<path d='{icon}'/>");
        if component["symbol_kind"] == "led" {
            out.push_str("<path d='M-.6 -1.1l-1 -1m.6 0h-.6v.6M.5 -1.5l-1 -1m.6 0h-.6v.6'/>");
        }
    }
    for pin in component["pins"].as_array().into_iter().flatten() {
        let (x, y, end_x, end_y) = (
            pos(pin, "x"),
            -pos(pin, "y"),
            pos(pin, "x2"),
            -pos(pin, "y2"),
        );
        let _ = write!(
            out,
            "<path d='M{x} {y}L{end_x} {end_y}'/><text class='pin' x='{}' y='{}' text-anchor='middle'>{}</text>",
            x.midpoint(end_x),
            y.midpoint(end_y) - 0.25,
            text(pin, "number")
        );
        if icon.is_empty() {
            let _ = write!(
                out,
                "<text x='{}' y='{}' text-anchor='{}'>{}</text>",
                end_x + if x < end_x { 0.5 } else { -0.5 },
                end_y + 0.32,
                if x < end_x { "start" } else { "end" },
                text(pin, "name")
            );
        }
    }
    let _ = write!(
        out,
        "<text class='ref' text-anchor='middle' y='{}'>{}</text><text text-anchor='middle' y='{}'>{}</text>",
        -h / 2. - 1.6,
        text(component, "name"),
        h / 2. + 1.7,
        text(component, "value")
    );
}
fn text_size(o: &Value, board: bool) -> f64 {
    o["size"]
        .as_i64()
        .or_else(|| o["height"].as_i64())
        .filter(|v| *v > 0)
        .map_or(if board { 1. } else { 1.85 }, |v| v as f64 / 1e6)
}

// Use the same centered, single-stroke lettering and mirroring as the Gerbers.
// The surrounding SVG group already handles board rotation and translation.
fn board_text(out: &mut String, o: &Value) {
    let size = Nm((text_size(o, true).min(9999.) * 1e6).round() as i64);
    let thickness = o["thickness"]
        .as_i64()
        .unwrap_or(150_000)
        .clamp(1, 9_999_999_999);
    let layer = o["layer"].as_str().unwrap_or_default();
    let layout = pcb_render::font::Layout {
        size: (size, size),
        thickness: Nm(thickness),
        at: Point::new(0, 0),
        rotation: Angle::ZERO,
        mirrored: o["mirrored"].as_bool().unwrap_or(
            layer.starts_with("B.") || layer.starts_with("Bottom") || layer == "bottom_copper",
        ),
        h_align: HAlign::Center,
        v_align: VAlign::Center,
    };
    let name = o["text"]
        .as_str()
        .or_else(|| o["name"].as_str())
        .unwrap_or_default();
    let _ = write!(out, "<path stroke-width='{}' d='", thickness as f64 / 1e6);
    for row in layout.strokes(name) {
        for (i, p) in row.iter().enumerate() {
            let _ = write!(
                out,
                "{}{} {}",
                if i == 0 { "M" } else { "L" },
                p.x.raw() as f64 / 1e6,
                p.y.raw() as f64 / 1e6
            );
        }
    }
    out.push_str("'/>");
}

fn package(out: &mut String, object: &Value, w: f64, h: f64, kind: &str) {
    if kind == "pad" && object["shape"] == "polygon" {
        if let Ok(points) = super::pad_polygon::local(object) {
            out.push_str("<polygon stroke='none' fill='#b47030' points='");
            for [x, y] in points {
                let _ = write!(out, "{},{} ", x as f64 / 1e6, -(y as f64) / 1e6);
            }
            out.push_str("'/>");
        }
        return;
    }
    let radius = match object["shape"].as_str().unwrap_or("") {
        "oval" | "circle" | "oblong" | "round" => w.min(h) / 2.,
        "roundrect" => w.min(h) * object["roundrect_rratio"].as_f64().unwrap_or(250_000.) / 1e6,
        _ => 0.,
    };
    let _ = write!(
        out,
        "<rect x='{}' y='{}' width='{w}' height='{h}' rx='{radius}' {}/>",
        -w / 2.,
        -h / 2.,
        if kind == "pad" {
            "stroke='none' fill='#b47030'"
        } else {
            ""
        }
    );
    if kind == "footprint" {
        let len = object["name"]
            .as_str()
            .map_or(1, |s| s.chars().count().max(1));
        let size = 1.1_f64.min(h * 0.82).min(w / (len as f64 * 0.7)).max(0.27);
        let _ = write!(
            out,
            "<text text-anchor='middle' y='{}' style='font-size:{size}px;font-weight:bold'>{}</text>",
            size * 0.34,
            text(object, "name")
        );
    }
}
fn stroke_color(object: &Value) -> &'static str {
    match object["layer"].as_str().unwrap_or_default() {
        "B.Cu" | "Bottom Layer" => "#265295",
        "F.Cu" | "Top Layer" => "#ad4938",
        "F.SilkS" | "Top Overlay" | "Top Silkscreen" => "#284135",
        "B.SilkS" | "Bottom Overlay" | "Bottom Silkscreen" => "#51698f",
        layer if super::stackup::is_copper(layer) => "#39765b",
        _ if object["type"] == "wire" => "#007b77",
        _ => "#1c424a",
    }
}
fn schematic_note(object: &Value, out: &mut String) {
    let size = text_size(object, false);
    let weight = if object["bold"] == true {
        "bold"
    } else {
        "normal"
    };
    for (line, label) in object["text"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .enumerate()
    {
        let _ = write!(
            out,
            "<text class='note' y='{}' style='font-weight:{weight};font-size:{size}px'>{}</text>",
            line as f64 * size * 1.4,
            esc(label)
        );
    }
}

fn draw(object: &Value, out: &mut String, board: bool) {
    let (x, y, w, h) = (
        pos(object, "x"),
        -pos(object, "y"),
        pos(object, "w"),
        pos(object, "h"),
    );
    let body = super::footprint_body(object);
    let (x2, y2) = (pos(object, "x2"), -pos(object, "y2"));
    let rot = -object["rotation"].as_f64().unwrap_or_default();
    let ink = stroke_color(object);
    let kind = object["type"].as_str().unwrap_or_default();
    let _ = write!(out, "<g stroke='{ink}'>");
    if kind == "zone" {
        for poly in object["filled_polygons"].as_array().into_iter().flatten() {
            let _ = write!(
                out,
                "<path d='{}' fill='{ink}' stroke='none' opacity='.35'/>",
                path(poly)
            );
        }
    } else if object["points"].is_array() {
        let _ = write!(out, "<path d='{}'/>", path(&object["points"]));
    } else if object["x2"].is_i64() {
        let width = pos(object, "width").max(0.12);
        let _ = write!(out, "<path d='M{x} {y}L{x2} {y2}' stroke-width='{width}'/>");
    } else {
        let _ = write!(out, "<g transform='translate({x} {y}) rotate({rot})'>");
        match kind {
            "component" => component(out, object, w, h),
            "text" if board => board_text(out, object),
            "text" => schematic_note(object, out),
            "net_label" | "power" | "port" => {
                let _ = write!(
                    out,
                    "<circle r='.18' fill='#007b77' stroke='none'/><text class='{kind}' y='-.36'>{}</text>",
                    text(object, "name")
                );
            }
            "wire" | "bus" => {}
            "no_connect" => out.push_str("<path d='M-.65 -.65L.65 .65M-.65 .65L.65 -.65'/>"),
            "via" | "junction" => {
                let _ = write!(
                    out,
                    "<circle r='{}' fill='{ink}' stroke='none'/>",
                    (pos(object, "diameter") / 2.).max(0.2)
                );
            }
            "pad" | "outline" | "footprint" | "keepout" | "silk" => {
                if let Some(([dx, dy], [width, height])) = body {
                    let _ = write!(
                        out,
                        "<g transform='translate({} {})'>",
                        dx as f64 / 1e6,
                        -(dy as f64) / 1e6
                    );
                    package(out, object, width as f64 / 1e6, height as f64 / 1e6, kind);
                    out.push_str("</g>");
                } else {
                    package(out, object, w, h, kind);
                }
            }
            _ => {
                let _ = write!(
                    out,
                    "<text y='-.24'>{}</text>",
                    text(object, if kind == "text" { "text" } else { "name" })
                );
            }
        }
        if pos(object, "drill") > 0. {
            let (dx, dy) = (
                pos(object, "drill_x").max(pos(object, "drill")),
                pos(object, "drill_y").max(pos(object, "drill")),
            );
            let _ = write!(
                out,
                "<rect x='{}' y='{}' width='{dx}' height='{dy}' rx='{}' fill='white' stroke='none'/>",
                -dx / 2.,
                -dy / 2.,
                dx.min(dy) / 2.
            );
        }
        out.push_str("</g>");
    }
    out.push_str("</g>");
}
fn plot_bounds(xs: &[&Value], board: bool) -> [f64; 4] {
    let mut bounds = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut include = |x: f64, y: f64| {
        bounds[0] = bounds[0].min(x);
        bounds[1] = bounds[1].min(y);
        bounds[2] = bounds[2].max(x);
        bounds[3] = bounds[3].max(y);
    };

    for o in xs {
        for p in o["points"].as_array().into_iter().flatten() {
            include(
                p[0].as_f64().unwrap_or_default() / 1e6,
                -p[1].as_f64().unwrap_or_default() / 1e6,
            );
        }
        if o["x2"].is_i64() {
            include(pos(o, "x2"), -pos(o, "y2"));
        }
        // Compute bounds in object space. A long left-aligned annotation
        // must not introduce its full length above, below and to the left.
        if !o["points"].is_array() {
            let mut w = pos(o, "w").max(pos(o, "diameter")).max(pos(o, "width")) / 2.;
            let mut h = pos(o, "h").max(pos(o, "diameter")).max(pos(o, "width")) / 2.;
            let mut cx = 0.;
            let mut cy = 0.;
            match o["type"].as_str().unwrap_or_default() {
                "footprint" => {
                    if let Some(([dx, dy], [width, height])) = super::footprint_body(o) {
                        cx = dx as f64 / 1e6;
                        cy = -(dy as f64) / 1e6;
                        w = width as f64 / 2e6;
                        h = height as f64 / 2e6;
                    }
                }
                "component" => {
                    let chars = o["value"]
                        .as_str()
                        .unwrap_or_default()
                        .chars()
                        .count()
                        .max(o["name"].as_str().unwrap_or_default().chars().count());
                    w = (w + 2.54).max(chars as f64 * 0.5);
                    h += 3.;
                }
                k @ ("text" | "net_label" | "port" | "power") => {
                    let value = o[if k == "text" { "text" } else { "name" }]
                        .as_str()
                        .unwrap_or_default();
                    let size = if k == "text" {
                        text_size(o, board)
                    } else {
                        1.13
                    };
                    let chars = value
                        .lines()
                        .map(|line| line.chars().count())
                        .max()
                        .unwrap_or_default();
                    let rows = value.lines().count().max(1) as f64;
                    w = chars as f64 * size * if board { 0.57 } else { 0.38 };
                    h = rows * size * 0.85;
                    if !board {
                        cx = w;
                        cy = h - size * 1.2;
                    }
                }
                _ => {}
            }
            let (sin, cos) = (-o["rotation"].as_f64().unwrap_or_default())
                .to_radians()
                .sin_cos();
            for a in [cx - w, cx + w] {
                for b in [cy - h, cy + h] {
                    include(
                        pos(o, "x") + a * cos - b * sin,
                        -pos(o, "y") + a * sin + b * cos,
                    );
                }
            }
        }
    }

    bounds
}
// Keep an independently selectable group for every physical plane, including
// blank layers. Through lands are reused with SVG references to avoid bloating
// the document by the layer count on dense boards.
fn draw_board(data: &Value, objects: &[&Value], out: &mut String) -> Result<(), String> {
    use super::stackup;
    stackup::validate(data)?;
    let layers = stackup::names(data);
    let mut groups = vec![String::new(); layers.len()];
    let mut other = String::new();
    for (i, &o) in objects.iter().enumerate() {
        let span = match o["type"].as_str() {
            Some("track" | "zone" | "via" | "pad") => {
                Some(stackup::span(o, &layers).ok_or("无效铜层跨度")?)
            }
            Some("text" | "silk") => o["layer"]
                .as_str()
                .and_then(|l| stackup::index(l, &layers))
                .map(|i| (i, i)),
            _ => None,
        };
        match span {
            None => draw(o, &mut other, true),
            Some((a, b)) if a == b => draw(o, &mut groups[a], true),
            Some((a, b)) => {
                let _ = write!(out, "<defs><g id='land-{i}'>");
                draw(o, out, true);
                out.push_str("</g></defs>");
                for (j, group) in groups[a..=b].iter_mut().enumerate() {
                    if super::routing::on_layer(o, &layers[a + j]) {
                        let _ = write!(group, "<use href='#land-{i}'/>");
                    }
                }
            }
        }
    }
    for (i, group) in groups.iter().enumerate().rev() {
        let _ = write!(
            out,
            "<g id='L{}' data-layer='{}'>{group}</g>",
            i + 1,
            esc(&layers[i])
        );
    }
    out.push_str(&other);
    Ok(())
}

pub(super) fn svg(data: &Value, board: bool) -> Result<String, String> {
    let mut xs: Vec<_> = data["objects"]
        .as_array()
        .ok_or("缺少图元")?
        .iter()
        .collect();
    xs.retain(|o| o["hidden"] != true);
    if xs.is_empty() {
        return Err("没有可绘制的图元".into());
    }
    xs.sort_by_key(|o| match o["type"].as_str() {
        Some("zone") => 0,
        Some("track" | "wire") => 1,
        Some("footprint") => 3,
        Some("text" | "silk") => 4,
        _ => 2,
    });
    let bounds = plot_bounds(&xs, board);
    if !bounds.iter().all(|v| v.is_finite()) {
        return Err("图元范围无效".into());
    }
    let mut body = String::new();
    if board {
        draw_board(data, &xs, &mut body)?;
    } else {
        for o in xs {
            draw(o, &mut body, false);
        }
    }
    let [x, y, right, bottom] = bounds;
    let (w, h) = (right - x + 8., bottom - y + 8.);
    let title = if board { "PCB" } else { "Schematic" };
    Ok(format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{w}mm' height='{h}mm' viewBox='{} {} {w} {h}'><title>PCBCraft {title}</title><style>text{{font-family:Arial,'PingFang SC','Noto Sans CJK SC',sans-serif;font-size:1.18px;fill:#163446;stroke:none}}.ref{{font-weight:bold;fill:#b04a28;font-size:1.48px}}.pin{{fill:#586e7c;font-size:.99px}}.power{{fill:#a83c20;font-weight:bold}}.net_label,.port{{fill:#00726e;font-weight:bold}}.note{{fill:#105762}}</style><rect x='{}' y='{}' width='{w}' height='{h}' fill='white'/><g stroke-width='.15' fill='none' stroke-linecap='round' stroke-linejoin='round'>{body}</g></svg>",
        x - 4.,
        y - 4.,
        x - 4.,
        y - 4.
    ))
}
pub(super) fn pdf(data: &Value) -> Result<Vec<u8>, String> {
    let mut opts = svg2pdf::usvg::Options::default();
    opts.fontdb_mut().load_system_fonts();
    if opts.fontdb.faces().next().is_none() {
        return Err("缺少可用的系统字体，无法输出 PDF".into());
    }
    let tree =
        svg2pdf::usvg::Tree::from_str(&svg(data, false)?, &opts).map_err(|e| e.to_string())?;
    svg2pdf::to_pdf(
        &tree,
        svg2pdf::ConversionOptions::default(),
        svg2pdf::PageOptions::default(),
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::svg;
    use serde_json::json;

    #[test]
    fn crystal_case_pins_are_labeled_and_the_package_touches_all_four_pins() {
        let mut pins = Vec::new();
        for (i, (x, y)) in [(-1, 1), (-1, -1), (1, 1), (1, -1)].into_iter().enumerate() {
            pins.push(
                json!({"x":x*12_700_000,"x2":x*10_160_000,"y":y*1_270_000,"y2":y*1_270_000,
                "name":(["X1","CASE","X2","CASE"][i]),"number":(i+1).to_string()}),
            );
        }
        let layer = svg(
            &json!({"objects":[{
                "type":"component","symbol_kind":"crystal","w":20_320_000,"h":7_620_000,"pins":pins
            }]}),
            false,
        )
        .unwrap();
        assert_eq!(layer.matches(">CASE</text>").count(), 2);
        assert!(layer.contains("<rect x='-10.16' y='-3.81' width='20.32' height='7.62'"));
        assert_eq!(layer.matches("class='pin'").count(), 4);
    }

    #[test]
    fn back_envelope_mirrors_before_rotation_with_consistent_svg_bounds() {
        let o = json!({"type":"footprint","x":10_000_000,"y":7_000_000,"w":9_000_000,"h":8_000_000,
            "body_size_nm":[4_000_000,2_000_000],"body_offset_nm":[2_000_000,1_000_000],
            "layer":"Bottom Layer", "rotation":90});
        let bounds = super::plot_bounds(&[&o], true);
        for (got, expected) in bounds.into_iter().zip([8., -7., 10., -3.]) {
            assert!((got - expected).abs() < 1e-9);
        }
        let content = svg(&json!({"objects":[o]}), true).unwrap();
        assert!(content.contains("rotate(-90)'><g transform='translate(-2 -1)'"));
        assert!(content.contains("width='4' height='2'"));
    }

    #[test]
    fn board_text_follows_gerber_rotation_mirroring_and_scale() {
        let mut input = json!({"objects":[{"type":"text","text":"A1","rotation":90,
            "size":730_000,"thickness":125_000,"layer":"B.SilkS"}]});
        let mirrored = svg(&input, true).unwrap();
        assert!(mirrored.contains("rotate(-90)"));
        assert!(mirrored.contains("stroke-width='0.125' d='M"));
        input["objects"][0]["mirrored"] = true.into();
        assert_eq!(mirrored, svg(&input, true).unwrap());
        input["objects"][0]["mirrored"] = false.into();
        assert_ne!(mirrored, svg(&input, true).unwrap());
    }

    #[test]
    fn notes_are_escaped_and_do_not_inflate_the_page_height() {
        let input = json!({"objects":[
            {"type":"text","size":2_400_000,"bold":true,"text":"A & B <5V>   Prototype schematic"},
            {"type":"text","hidden":true,"text":"internal","y":500_000_000}
        ]});
        let result = svg(&input, false).unwrap();
        assert!(result.contains("A &amp; B &lt;5V&gt;"));
        assert!(result.contains("font-weight:bold;font-size:2.4px"));
        assert!(!result.contains("internal"));
        let height: f64 = result
            .split("height='")
            .nth(1)
            .unwrap()
            .split("mm")
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(height < 16.);
    }
}
