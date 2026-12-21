//! Import just the fill cache from a temporary board rewritten by `KiCad`.
use super::{Edits, HashMap, HashSet, Result, Spanned, Uuid, decode_fixed, syntax};

fn zones(board: &Spanned) -> Result<HashMap<Uuid, &Spanned>> {
    let mut zones = HashMap::new();
    for zone in board.items.iter().filter(|n| n.word(0) == Some("zone")) {
        let mut ids = zone
            .items
            .iter()
            .filter(|n| matches!(n.word(0), Some("uuid" | "tstamp")));
        let id = ids
            .next()
            .and_then(|n| n.word(1))
            .and_then(|s| Uuid::parse_str(s).ok())
            .filter(|id| !id.is_nil())
            .ok_or("覆铜区域缺少有效的 UUID")?;
        if ids.next().is_some() || zones.insert(id, zone).is_some() {
            return Err(format!("覆铜区域 UUID 重复：{id}"));
        }
    }
    Ok(zones)
}

// A modern KiCad save replaces the numeric net and net_name pair with a
// single textual net. Never copy a polygon to a different net or layer.
fn net(zone: &Spanned) -> Option<&str> {
    zone.field("net_name")
        .or_else(|| zone.field("net"))?
        .word(1)
}

fn polygons(zone: &Spanned) -> impl Iterator<Item = &Spanned> {
    zone.items
        .iter()
        .filter(|n| n.word(0) == Some("filled_polygon"))
}

fn layers(zone: &Spanned) -> Result<HashSet<&str>> {
    let layers = zone
        .field("layer")
        .or_else(|| zone.field("layers"))
        .ok_or("覆铜区域缺少图层")?;
    layers
        .items
        .iter()
        .skip(1)
        .map(|item| item.text.as_deref().ok_or_else(|| "覆铜图层无效".into()))
        .collect()
}

fn filled_layers(zone: &Spanned) -> Result<HashSet<&str>> {
    let declared = layers(zone)?;
    let mut filled = HashSet::new();
    for poly in polygons(zone) {
        let layer = match poly.field("layer") {
            Some(layer) => layer.word(1),
            None if declared.len() == 1 => declared.iter().copied().next(),
            None => None,
        }
        .filter(|layer| declared.contains(layer))
        .ok_or("覆铜多边形图层不匹配")?;
        let pts = poly.field("pts").ok_or("覆铜多边形缺少顶点")?;
        if pts.items.len() < 4
            || !pts.items.iter().skip(1).all(|p| {
                p.word(0) == Some("xy")
                    && p.items.len() == 3
                    && [1, 2].into_iter().all(|i| {
                        p.word(i)
                            .and_then(|s| decode_fixed(s, 6).ok())
                            .is_some_and(|v| i32::try_from(v).is_ok())
                    })
            })
        {
            return Err("覆铜多边形顶点无效".into());
        }
        filled.insert(layer);
    }
    Ok(filled)
}

/// Keep the candidate's version, zone outlines, settings, tracks and unknown
/// fields verbatim. Zone order and island count may change during refill.
pub(crate) fn update_zone_fills(source: &str, refilled: &str) -> Result<String> {
    let original = syntax(source)?;
    let regenerated = syntax(refilled)?;
    let old = zones(&original)?;
    let mut new = zones(&regenerated)?;
    if old.is_empty() || old.len() != new.len() {
        return Err("重新填充后的覆铜区域数量不匹配".into());
    }
    let mut edits = Edits::default();
    for (id, zone) in old {
        let other = new
            .remove(&id)
            .ok_or_else(|| format!("重新填充后缺少覆铜区域 {id}"))?;
        if net(zone) != net(other)
            || layers(zone)? != layers(other)?
            || zone.field("keepout").is_some() != other.field("keepout").is_some()
        {
            return Err(format!(
                "重新填充后覆铜区域 {id} 的网络、类型或图层发生变化"
            ));
        }
        let filled = filled_layers(other)?;
        if !filled_layers(zone)?.is_subset(&filled) {
            return Err(format!("重新填充后覆铜区域 {id} 缺少原有图层上的铜箔"));
        }
        let mut islands = polygons(other).map(|p| &refilled[p.range.clone()]);
        let mut at = zone.range.end - 1;
        for polygon in polygons(zone) {
            edits.replace(polygon, islands.next().unwrap_or_default().to_owned());
            at = polygon.range.end;
        }
        for island in islands {
            edits.insert(at, format!("\n\t\t{island}"));
        }
    }
    if edits.0.is_empty() {
        return Err("重新填充后没有可用的覆铜多边形".into());
    }
    edits.finish(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "10000000-0000-4000-8000-000000000001";
    const B: &str = "10000000-0000-4000-8000-000000000002";
    const P: &str = "(filled_polygon (layer F.Cu) (pts (xy 0 0) (xy 1 0) (xy 1 1)))";

    #[test]
    fn only_the_matching_top_level_fill_records_change() {
        let board = |a: &str, b: &str| {
            format!(
                r#"(kicad_pcb (version 20241229)
  (footprint "keep" (zone (unknown 42)))
  (zone (uuid "{A}") (net 1) (net_name "GND") (layer "F.Cu") (future "原文") {a})
  (zone (uuid {B}) (layer F.Cu) {b} (keep_this_exactly)) (other  1))"#
            )
        };
        let a = P.replace("1 1", "1 2");
        let b = P.replace("1 1", "1 3");
        let rewritten = format!(
            r#"(kicad_pcb (version 20260206)
            (zone (uuid {B}) (layer F.Cu) {b})
            (zone (uuid {A}) (net "GND") (layer F.Cu) {a} {P}) (new_field ignore))"#
        );
        let next = update_zone_fills(&board(P, &format!("{P} {P}")), &rewritten).unwrap();
        assert_eq!(next, board(&format!("{a}\n\t\t{P}"), &format!("{b} ")));
        assert_eq!(update_zone_fills(&next, &rewritten).unwrap(), next);
    }

    #[test]
    fn ambiguous_missing_or_invalid_zone_data_is_refused() {
        let board = format!("(kicad_pcb (zone (uuid {A}) (layer F.Cu) (net GND) {P}))");
        for bad in [
            board.replace(A, B),
            board.replace(&format!("(uuid {A})"), ""),
            board.replace(A, "01234567"),
            board.replace(A, &format!("{A}) (uuid {B}")),
            board.replace("GND", "VCC"),
            board.replace("F.Cu", "B.Cu"),
            board.replace(P, ""),
            board.replace("(xy 1 1)", ""),
            board.replace("(xy 1 1)", "(xy ? 1)"),
        ] {
            assert!(update_zone_fills(&board, &bad).is_err(), "{bad}");
        }
        let duplicate = format!(
            "(kicad_pcb (zone (uuid {A}) (layer F.Cu) {P}) (zone (uuid {A}) (layer F.Cu) {P}))"
        );
        assert!(update_zone_fills(&duplicate, &duplicate).is_err());
    }
}
