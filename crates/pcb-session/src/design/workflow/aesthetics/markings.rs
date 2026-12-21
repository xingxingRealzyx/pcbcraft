use super::{Body, Evidence, Value, angle, dimensions, face, objects, point};
use pcb_ir::{Angle, HAlign, Nm, Point, VAlign};
use pcb_render::font::Layout;

struct Region {
    side: &'static str,
    low: [f64; 2],
    high: [f64; 2],
}

impl Region {
    fn overlaps(&self, other: &Self) -> bool {
        self.side == other.side
            && (0..2).all(|k| self.high[k] > other.low[k] && other.high[k] > self.low[k])
    }
}

fn label(o: &Value) -> Option<Region> {
    if o["type"] != "text" || o["hidden"] == true {
        return None;
    }
    let side = match o["layer"].as_str()? {
        "F.SilkS" | "Top Overlay" => "F.Cu",
        "B.SilkS" | "Bottom Overlay" => "B.Cu",
        _ => return None,
    };
    let text = o["text"].as_str().or_else(|| o["name"].as_str())?;
    if text.len() > 4096
        || !text
            .chars()
            .all(|c| c.is_ascii_graphic() || matches!(c, ' ' | '\n'))
    {
        return None;
    }
    let glyph = o["size"].as_i64().or_else(|| o["height"].as_i64())?;
    let stroke = o["thickness"].as_i64().unwrap_or(glyph / 7);
    if !(1..=2_000_000_000).contains(&glyph) || !(1..=2_000_000_000).contains(&stroke) {
        return None;
    }
    // Use the plotting font and centre justification. A proportional stroke
    // estimate preserves the visual scale when the pen size is unspecified.
    let [x, y] = point(o, ["x", "y"])?;
    let layout = Layout {
        at: Point::new(x, -y),
        size: (Nm(glyph), Nm(glyph)),
        thickness: Nm(stroke),
        rotation: Angle::from_deg(angle(o) as i32),
        mirrored: o["mirrored"].as_bool().unwrap_or(side == "B.Cu"),
        h_align: HAlign::Center,
        v_align: VAlign::Center,
    };
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for pt in layout.strokes(text).into_iter().flatten() {
        for (idx, coord) in [pt.x.raw(), -pt.y.raw()].into_iter().enumerate() {
            low[idx] = low[idx].min(coord as f64 - stroke as f64 / 2.0);
            high[idx] = high[idx].max(coord as f64 + stroke as f64 / 2.0);
        }
    }
    low[0].is_finite().then_some(Region { side, low, high })
}

fn obstacles(data: &Value, parts: &[Body<'_>]) -> Vec<Region> {
    let mut regions = Vec::new();
    for o in parts
        .iter()
        .map(|p| p.object)
        .chain(objects(data).filter(|o| o["type"] == "pad"))
    {
        let (Some(center), Some(size)) = (point(o, ["x", "y"]), dimensions(o)) else {
            continue;
        };
        for side in ["F.Cu", "B.Cu"] {
            if face(o) == side
                || (o["type"] == "pad"
                    && (o["drill"].as_i64().unwrap_or_default() > 0 || face(o) == "*.Cu"))
            {
                regions.push(Region {
                    side,
                    low: [0, 1].map(|k| center[k] as f64 - size[k] / 2.0),
                    high: [0, 1].map(|k| center[k] as f64 + size[k] / 2.0),
                });
            }
        }
    }
    regions
}

pub(super) fn assess(data: &Value, parts: &[Body<'_>]) -> Evidence {
    let labels: Vec<_> = objects(data).filter_map(label).collect();
    let mut result = Evidence::default();
    if labels.is_empty() {
        return result;
    }
    let obstacles = obstacles(data, parts);
    for (idx, text) in labels.iter().enumerate() {
        let hidden = labels
            .iter()
            .enumerate()
            .any(|(other, peer)| idx != other && text.overlaps(peer))
            || obstacles.iter().any(|item| text.overlaps(item));
        result.observe(f64::from(!hidden));
    }
    result
}
