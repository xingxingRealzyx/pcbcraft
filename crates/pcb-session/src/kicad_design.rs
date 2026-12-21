//! Project the same `KiCad` draw list used by the native viewer into the editor.
use crate::design::stackup;
use pcb_ir::{Document, LayerId, Point};
use pcb_render::{Item, build, raster::Theme};
use serde_json::{Value, json};
use std::path::Path;

fn layer(doc: &Document, id: LayerId) -> &str {
    doc.layers
        .iter()
        .find(|l| l.id == id)
        .map_or("Unknown", |l| &l.name)
}
fn points(slice: &[Point]) -> Vec<[i64; 2]> {
    slice.iter().map(|p| [p.x.raw(), -p.y.raw()]).collect()
}
fn degrees(angle: pcb_ir::Angle) -> Value {
    let milli = angle.millideg();
    if milli % 1000 == 0 {
        json!(milli / 1000)
    } else {
        json!(f64::from(milli) / 1000.0)
    }
}
fn objects(doc: &Document, physical: &pcb_io::kicad::PhysicalBoard) -> Vec<Value> {
    let mut out = Vec::new();
    let net = |id: Option<pcb_ir::EntityId>| id.and_then(|n| doc.net_name(n)).unwrap_or("");
    for f in &doc.footprints {
        let (x, y) = (f.at.x.raw(), -f.at.y.raw());
        let bounds = build::footprint_bounds(doc, f)
            .map(|r| [r.min.x.raw(), -r.max.y.raw(), r.max.x.raw(), -r.min.y.raw()]);
        out.push(json!({"type":"footprint","id":f.id,"name":f.reference,"value":f.value,"library":f.library,"x":x,"y":y,"rotation":degrees(f.rotation),"layer":layer(doc,f.layer),"bounds_nm":bounds}));
        for p in &f.pads {
            let at = build::place_pad(Point::default(), p, f);
            let contours: Vec<_> = build::pad_contours(p, f)
                .iter()
                .map(|ring| points(ring))
                .collect();
            let active_layers = build::pad_layers(doc, p);
            let layers: Vec<_> = doc
                .layers
                .iter()
                .filter(|l| l.kind == pcb_ir::LayerKind::Copper && active_layers.contains(&l.id))
                .map(|l| l.name.as_str())
                .collect();
            let lname = layers.first().copied().unwrap_or_else(|| {
                if p.drill.is_some() {
                    "Drills"
                } else {
                    active_layers
                        .first()
                        .map_or("Unknown", |id| layer(doc, *id))
                }
            });
            out.push(json!({"type":"pad","id":p.id,"name":format!("{}-{}",f.reference,p.number),"number":p.number,"net":net(p.net),"x":at.x.raw(),"y":-at.y.raw(),"w":p.size.0.raw(),"h":p.size.1.raw(),"rotation":degrees(p.rotation),"contours":contours,"layers":layers,"layer":lname,"parent":f.id,"plated":matches!(p.r#type,pcb_ir::PadType::ThroughHole)}));
        }
    }
    for t in &doc.tracks {
        let (a, b) = (t.start(), t.end());
        let mut obj = json!({"type":"track","id":t.id,"pts":points(&build::track_points(&t.kind)),"x":a.x.raw(),"y":-a.y.raw(),"x2":b.x.raw(),"y2":-b.y.raw(),"width":t.width.raw(),"net":net(t.net),"layer":layer(doc,t.layer)});
        if let pcb_ir::TrackKind::Arc { mid, .. } = t.kind {
            obj["mid_x"] = json!(mid.x.raw());
            obj["mid_y"] = json!(-mid.y.raw());
        }
        out.push(obj);
    }
    for v in &doc.vias {
        let layers: Vec<_> = build::copper_span(doc, v.from, v.to)
            .into_iter()
            .map(|id| layer(doc, id))
            .collect();
        let outer = |id| matches!(layer(doc, id), "F.Cu" | "B.Cu");
        let kind = match (outer(v.from), outer(v.to)) {
            _ if physical.microvias.contains(&v.id) => "micro",
            (true, true) => "through",
            (false, false) => "buried",
            _ => "blind",
        };
        out.push(json!({"type":"via","id":v.id,"via_type":kind,"layers":layers,"x":v.at.x.raw(),"y":-v.at.y.raw(),"diameter":v.diameter.raw(),"drill":v.drill.raw(),"net":net(v.net),"layer":layer(doc,v.from),"end_layer":layer(doc,v.to)}));
    }
    out
}
fn project_drawing(
    doc: &Document,
    list: &pcb_render::DrawList,
    owners: &build::DrawingOwners,
    theme: &Theme,
) -> (Vec<Value>, Vec<Value>) {
    let net_names: std::collections::HashMap<_, _> = doc
        .nets
        .iter()
        .filter(|n| !n.name.is_empty())
        .map(|n| (n.id, &n.name))
        .collect();
    let mut drawing = Vec::new();
    let mut layers = Vec::new();
    for ld in &list.layers {
        let visible = theme.color(doc, ld.layer);
        let [r, g, b, _] = visible.unwrap_or([118, 137, 155, 255]);
        let color = format!("#{r:02x}{g:02x}{b:02x}");
        let name = layer(doc, ld.layer);
        let copper = doc
            .layers
            .iter()
            .any(|l| l.id == ld.layer && l.kind == pcb_ir::LayerKind::Copper);
        layers.push(json!({"name":name,"color":color,"visible":pcb_render::raster::front_layer(doc, ld.layer)}));
        for (index, item) in ld.items.iter().enumerate() {
            let owner = owners.items.get(&(ld.layer, index));
            let v = match item {
                Item::Quad { corners } => {
                    json!({"type":"polygon","pts":points(corners),"fill":true})
                }
                Item::Polygon { points: p } => {
                    json!({"type":"polygon","pts":points(p),"fill":true})
                }
                Item::Zone { points: p } => {
                    json!({"type":"polygon","pts":points(p),"fill":true,"role":"zone","opacity":0.35})
                }
                Item::Polyline {
                    points: p,
                    width,
                    closed,
                } => json!({"type":"path","pts":points(p),"width":width.raw(),"closed":closed}),
                Item::Text { text, layout } => {
                    for line in layout.strokes(text) {
                        drawing.push(json!({"type":"path","pts":points(&line),"width":layout.thickness.raw(),"layer":name,"color":color,"owner":owner}));
                    }
                    continue;
                }
            };
            let mut v = v;
            if copper
                && let Some(net) = owners
                    .nets
                    .get(&(ld.layer, index))
                    .and_then(|id| net_names.get(id))
            {
                v["net"] = json!(net);
            }
            if let Some(id) = owner {
                v["owner"] = json!(id);
            }
            v["layer"] = json!(name);
            v["color"] = json!(color);
            drawing.push(v);
        }
    }
    // A layer without artwork is still a legal destination for a route.
    for l in &doc.layers {
        if l.kind == pcb_ir::LayerKind::Copper && !list.layers.iter().any(|ld| ld.layer == l.id) {
            let [r, g, b, _] = theme.color(doc, l.id).unwrap_or([118, 137, 155, 255]);
            layers.push(json!({"name":l.name,"color":format!("#{r:02x}{g:02x}{b:02x}"),"visible":pcb_render::raster::front_layer(doc, l.id)}));
        }
    }
    layers.push(json!({"name":"Drills","color":"#131b21","visible":true}));
    for (index, d) in list.drills.iter().enumerate() {
        let mut shape = if d.size.0 == d.size.1 {
            json!({"type":"circle","x":d.center.x.raw(),"y":-d.center.y.raw(),"r":d.size.0.raw()/2,"color":"#131b21","fill":true,"layer":"Drills"})
        } else {
            json!({"type":"polygon","pts":points(&d.outline()),"color":"#131b21","fill":true,"layer":"Drills"})
        };
        if let Some(id) = owners.drills.get(&index) {
            shape["owner"] = json!(id);
        } else if let Some(v) = doc.vias.get(index).filter(|v| v.at == d.center) {
            // The draw list emits via drills in source order before footprint holes.
            shape["drill_layers"] = json!(
                build::copper_span(doc, v.from, v.to)
                    .into_iter()
                    .map(|id| layer(doc, id))
                    .collect::<Vec<_>>()
            );
        }
        drawing.push(shape);
    }
    (drawing, layers)
}
pub(crate) fn read(path: &Path, source: &str) -> Result<Value, String> {
    let mut report = pcb_io::kicad::parse(
        source,
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unnamed"),
    )
    .map_err(|e| e.to_string())?;
    // A draw list is ordered by paint priority. Its order (and its empty
    // layers) must never determine a via's physical span.
    report
        .doc
        .layers
        .sort_by_key(|l| stackup::ordinal(&l.name).unwrap_or(stackup::MAX_COPPER));
    let doc = &report.doc;
    let (list, owners) = build::editable_draw_list(doc, &report.zone_fills);
    let theme = Theme::default();
    let bounds = list.bounds_for(|id| theme.color(doc, id).is_some());
    let board_bounds = build::board_outline_bounds(doc)
        .map(|r| [r.min.x.raw(), -r.max.y.raw(), r.max.x.raw(), -r.min.y.raw()]);
    let (drawing, mut layers) = project_drawing(doc, &list, &owners, &theme);
    layers.sort_by_key(|l| {
        l["name"]
            .as_str()
            .and_then(stackup::ordinal)
            .unwrap_or(stackup::MAX_COPPER)
    });
    for row in &mut layers {
        if let Some(meta) = row["name"]
            .as_str()
            .and_then(|l| report.physical.layers.get(l))
        {
            row["role"] = json!(meta.role);
            if let Some(depth) = meta.depth {
                row["z_nm"] = json!(depth.raw());
            }
            if let Some(copper) = meta.copper {
                row["copper_nm"] = json!(copper.raw());
            }
            if let Some(er) = meta.epsilon_r {
                row["er"] = json!(er);
            }
        }
    }
    let unfilled_zones = doc
        .zones
        .iter()
        .filter(|zone| {
            zone.layers.iter().any(|layer| {
                !report
                    .zone_fills
                    .iter()
                    .any(|fill| fill.zone == zone.id && fill.layer == *layer)
            })
        })
        .count();
    let mut objects = objects(doc, &report.physical);
    let locked = crate::kicad_edit::locked_ids(source)?;
    for o in &mut objects {
        if o["id"]
            .as_str()
            .and_then(|id| uuid::Uuid::parse_str(id).ok())
            .is_some_and(|id| locked.contains(&id))
        {
            o["locked"] = json!(true);
        }
    }
    let mut file = json!({"format":"pcbcraft.design","version":1,"kind":"pcb","name":path.file_name().unwrap_or_default().to_string_lossy(),"data":{
        "imported_kicad":true,"source_path":path,"objects":objects,"layers":layers,"drawing":drawing,"grid_nm":250_000,"unfilled_zone_count":unfilled_zones,
        "board_bounds_nm":board_bounds,"edge_paths_nm":build::board_outline_paths(doc).iter().map(|path| points(path)).collect::<Vec<_>>(),"bounds":[bounds.min.x.raw(),-bounds.max.y.raw(),bounds.max.x.raw(),-bounds.min.y.raw()],
        "nets":doc.nets.iter().map(|n|&n.name).collect::<Vec<_>>(),"import_notes":report.degradations.iter().map(ToString::to_string).collect::<Vec<_>>()}});
    if let Some(thickness) = report.physical.thickness {
        file["data"]["board_thickness_nm"] = json!(thickness.raw());
    }
    Ok(file)
}

#[cfg(test)]
mod copper_tests {
    use super::*;

    #[test]
    fn net_membership_follows_each_physical_copper_primitive() {
        let src = r#"(kicad_pcb (version 20240108) (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (35 "F.Paste" user))
          (net 1 "GND") (net 2 "CLK")
          (footprint "P" (layer "F.Cu") (at 4 3)
            (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Paste") (net 1 "GND"))
            (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu") (net 2 "CLK"))
            (pad "3" smd rect (at 4 0) (size 1 1) (layers "F.Cu")))
          (segment (start 4 3) (end 4 2) (width 0.2) (layer "F.Cu") (net 1))
          (arc (start 6 3) (mid 7 2) (end 8 3) (width 0.2) (layer "F.Cu") (net 2))
          (via (at 4 2) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
          (zone (net 1) (net_name "GND") (layer "F.Cu")
             (polygon (pts (xy 1 1) (xy 1 2) (xy 2 2)))
             (filled_polygon (layer "F.Cu") (pts (xy 1 1) (xy 1 2) (xy 2 2)))))
        "#;
        let board = read(Path::new("Hover.kicad_pcb"), src).unwrap();
        let items = board["data"]["drawing"].as_array().unwrap();
        let tags = |layer: &str, net: &str| {
            items
                .iter()
                .filter(|p| p["layer"] == layer && p["net"] == net)
                .count()
        };
        assert_eq!(tags("F.Cu", "GND"), 4); // land, track, via annulus and pour
        assert_eq!(tags("F.Cu", "CLK"), 2); // second land and arc
        assert_eq!(tags("B.Cu", "GND"), 1);
        assert!(
            items
                .iter()
                .any(|p| p["role"] == "zone" && p["net"] == "GND")
        );
        assert_eq!(
            items
                .iter()
                .filter(|p| p["layer"] == "F.Cu" && p.get("net").is_none())
                .count(),
            1
        );
        assert!(
            items
                .iter()
                .filter(|p| p["layer"] == "Drills" || p["layer"] == "F.Paste")
                .all(|p| p.get("net").is_none())
        );
    }

    #[test]
    fn stickhub_geometry_matches_the_kicad_plot() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/StickHub.kicad_pcb");
        let source = match std::fs::read_to_string(&path) {
            Ok(source) => source,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => panic!("{}: {e}", path.display()),
        };
        let imported = read(&path, &source).unwrap();
        let data = &imported["data"];
        // KiCad's Edge.Cuts Gerber centerlines at 4.6 coordinate precision.
        assert_eq!(
            data["board_bounds_nm"],
            json!([141_750_000, -120_000_000, 158_250_000, -80_000_000])
        );
        let drawing = data["drawing"].as_array().unwrap();
        for (layer, islands) in [("F.Cu", 5), ("B.Cu", 6)] {
            assert_eq!(
                drawing
                    .iter()
                    .filter(|p| p["role"] == "zone" && p["layer"] == layer)
                    .count(),
                islands
            );
        }
        let objects = data["objects"].as_array().unwrap();
        let mut lines = 0;
        let mut arcs = 0;
        for t in objects.iter().filter(|o| o["type"] == "track") {
            let points = t["pts"].as_array().unwrap();
            assert_eq!(points.first().unwrap(), &json!([&t["x"], &t["y"]]));
            assert_eq!(points.last().unwrap(), &json!([&t["x2"], &t["y2"]]));
            if points.len() == 2 {
                lines += 1;
            } else {
                arcs += 1;
            }
        }
        // The desktop example can be saved after a drag adds new segments.
        // Compare the projection against the actual top-level KiCad records.
        let records = pcb_io::sexp::parse(&source).unwrap();
        assert_eq!(lines, records.children("segment").count());
        assert_eq!(arcs, records.children("arc").count());
        let vias: Vec<_> = objects.iter().filter(|o| o["type"] == "via").collect();
        assert_eq!(vias.len(), records.children("via").count());
        assert!(vias.iter().all(|v| v["layers"] == json!(["F.Cu", "B.Cu"])));
    }

    #[test]
    fn layer_specific_islands_and_curved_junctions_survive_import() {
        let src = r#"(kicad_pcb (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
          (gr_rect (start 0 -1) (end 9 8) (stroke (width 0.1)) (layer "Edge.Cuts"))
          (zone (layers "F.Cu" "B.Cu") (polygon (pts (xy -3 -2) (xy 12 -2) (xy 12 10)))
            (filled_polygon (layer "F.Cu") (pts (xy 1 1) (xy 5 1) (xy 5 5)))
            (filled_polygon (layer "B.Cu") (pts (xy 2 2) (xy 4 2) (xy 4 4))))
          (segment (start 0 0) (end 1 0) (width 0.3) (layer "F.Cu"))
          (arc (start 1 0) (mid 2 1) (end 3 0) (width 0.3) (layer "F.Cu"))
          (via (at 3 0) (size 0.7) (drill 0.3) (layers "F.Cu" "B.Cu")))"#;
        let value = read(Path::new("routes.kicad_pcb"), src).unwrap();
        let data = &value["data"];
        assert_eq!(
            data["board_bounds_nm"],
            json!([0, -8_000_000, 9_000_000, 1_000_000])
        );
        let drawing = data["drawing"].as_array().unwrap();
        for (l, x) in [("F.Cu", 1_000_000), ("B.Cu", 2_000_000)] {
            let island = drawing
                .iter()
                .find(|p| p["role"] == "zone" && p["layer"] == l)
                .unwrap();
            assert_eq!(island["pts"][0], json!([x, -x]));
        }
        let objects = data["objects"].as_array().unwrap();
        let tracks: Vec<_> = objects.iter().filter(|o| o["type"] == "track").collect();
        assert_eq!(tracks[0]["pts"][1], tracks[1]["pts"][0]);
        assert!(
            tracks[1]["pts"]
                .as_array()
                .unwrap()
                .contains(&json!([2_000_000, -1_000_000]))
        );
        let via = objects.iter().find(|o| o["type"] == "via").unwrap();
        assert_eq!(via["layers"], json!(["F.Cu", "B.Cu"]));
        assert_eq!(
            tracks[1]["pts"].as_array().unwrap().last().unwrap(),
            &json!([via["x"], via["y"]])
        );
    }

    #[test]
    fn unfilled_zone_draws_only_its_perimeter() {
        let src = r#"(kicad_pcb (layers (0 "F.Cu" signal)) (zone (layer "F.Cu")
          (polygon (pts (xy -2 -1) (xy 2 -1) (xy 2 1) (xy -2 1)))))"#;
        let value = read(Path::new("empty.kicad_pcb"), src).unwrap();
        let drawing = value["data"]["drawing"].as_array().unwrap();
        assert_eq!(drawing.len(), 1);
        assert_eq!(drawing[0]["type"], "path");
        assert_eq!(drawing[0]["closed"], true);
        assert!(value["data"]["board_bounds_nm"].is_null());
    }
}

#[cfg(test)]
mod pad_tests {
    use super::*;

    #[test]
    fn padstack_keeps_slot_anchor_copper_offset_and_outer_layers_independent() {
        let src = r#"(kicad_pcb (layers (0 "F.Cu" signal) (2 "In1.Cu" signal) (31 "B.Cu" signal))
            (footprint "test" (at 10 20 90) (layer "F.Cu")
                (pad "1" thru_hole oval (at 1 0 90) (size 1 3)
                     (drill oval 0.6 2 (offset 0.2 0)) (layers "F&B.Cu"))
                (pad "2" smd trapezoid (at 0 0) (size 4 2) (rect_delta 0.6 0.4)
                     (layers "F.Cu"))))"#;
        let report = pcb_io::kicad::parse(src, "padstack").unwrap();
        let f = &report.doc.footprints[0];
        let p = &f.pads[0];
        assert_eq!(build::pad_layers(&report.doc, p), [LayerId(0), LayerId(31)]);
        assert_eq!(
            build::place_pad(Point::default(), p, f),
            Point::new(10_000_000, 18_800_000)
        );
        let drill = build::draw_list(&report.doc).drills[0];
        assert_eq!(drill.center, Point::new(10_000_000, 19_000_000));
        let slot = drill.outline();
        assert_eq!(slot.iter().map(|p| p.x.raw()).max(), Some(11_000_000));
        assert_eq!(slot.iter().map(|p| p.y.raw()).min(), Some(18_700_000));
        assert_eq!(
            build::pad_outline(&f.pads[1]),
            [
                Point::new(-1_800_000, -1_300_000),
                Point::new(1_800_000, -700_000),
                Point::new(2_200_000, 700_000),
                Point::new(-2_200_000, 1_300_000),
            ]
        );
    }

    // StickHub F.Cu D10 and B.Cu D26 flashes, B.Cu FreePoly0, and H1 Excellon T3/G85.
    // These anchors and aperture extents come from the KiCad 10.0.8 manufacturing plots.
    #[test]
    fn imported_pad_geometry_matches_stickhub_manufacturing_features() {
        let src = r#"(kicad_pcb (layers (0 "F.Cu" signal) (2 "In1.Cu" signal) (31 "B.Cu" signal)
                  (38 "B.Mask" user) (39 "F.Mask" user))
            (footprint "D" (at 150.4 96.75 -90) (layer "F.Cu") (property "Reference" "D4")
                (pad "1" smd roundrect (at -0.45 0 270) (size 0.4 0.6)
                     (roundrect_rratio 0.125) (layers "F.Mask" "F.Cu")))
            (footprint "QFP" (at 150.75 98.75 -135) (layer "B.Cu") (property "Reference" "U1")
                (pad "1" smd roundrect (at -4.1625 2.75 225) (size 1.475 0.3)
                     (roundrect_rratio 0.25) (layers "B.Cu")))
            (footprint "JP" (at 157.25 105.9 90) (layer "B.Cu") (property "Reference" "JP1")
                (pad "1" connect custom (at -0.975 0.05) (size 1.5 1.5) (layers "B.Cu" "B.Mask")
                     (options (clearance outline) (anchor rect)) (primitives
                         (gr_poly (pts (xy -0.000001 -1.05) (xy -0.249999 -0.55) (xy 0.25 -0.55))
                             (width 0) (fill yes)))))
            (footprint "Hole" (at 150 109.25) (layer "F.Cu") (property "Reference" "H1")
                (pad "" np_thru_hole oval (at 0 0) (size 4 1.5) (drill oval 4 1.5)
                     (layers "*.Cu" "*.Mask"))))"#;
        let imported = read(Path::new("features.kicad_pcb"), src).unwrap();
        let data = &imported["data"];
        let pad = |name| {
            data["objects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["name"] == name)
                .unwrap()
        };
        let bounds = |ring: &Value| {
            let pts = ring.as_array().unwrap();
            let xs = pts.iter().map(|p| p[0].as_i64().unwrap());
            let ys = pts.iter().map(|p| p[1].as_i64().unwrap());
            [
                xs.clone().min().unwrap(),
                ys.clone().min().unwrap(),
                xs.max().unwrap(),
                ys.max().unwrap(),
            ]
        };
        let d4 = pad("D4-1");
        assert_eq!(d4["layers"], json!(["F.Cu"]));
        assert_eq!(
            bounds(&d4["contours"][0]),
            [150_100_000, -96_500_000, 150_700_000, -96_100_000]
        );
        let u1 = pad("U1-1");
        assert_eq!(
            (u1["x"].as_i64(), u1["y"].as_i64()),
            (Some(151_748_788), Some(-93_862_124))
        );
        // Non-cardinal rotation: sample the Gerber aperture along both diagonal axes.
        let ring = u1["contours"][0].as_array().unwrap();
        for ((nx, ny), width) in [((-1.0, -1.0), 1_475_000.0), ((-1.0, 1.0), 300_000.0)] {
            let w = ring.iter().map(|v| {
                (nx * v[0].as_i64().unwrap() as f64 + ny * v[1].as_i64().unwrap() as f64)
                    / 2_f64.sqrt()
            });
            assert!(
                (w.clone().fold(f64::NEG_INFINITY, f64::max)
                    - w.fold(f64::INFINITY, f64::min)
                    - width)
                    .abs()
                    <= 2.0
            );
        }
        let jp = pad("JP1-1");
        assert_eq!(jp["layer"], "B.Cu");
        assert_eq!(jp["contours"][1][0], json!([157_299_999, -105_825_000]));
        assert_eq!(pad("H1-")["layers"], json!([]));
        let hole = data["drawing"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["layer"] == "Drills")
            .unwrap();
        assert_eq!(
            bounds(&hole["pts"]),
            [148_000_000, -110_000_000, 152_000_000, -108_500_000]
        );
        assert!(
            pcb_io::roundtrip::check(src, "features")
                .unwrap()
                .is_empty()
        );
    }
}

#[cfg(test)]
mod silk_tests {
    use super::*;

    #[test]
    fn footprint_labels_expand_fields_and_apply_the_absolute_angle_once() {
        let src = r#"(kicad_pcb (layers (0 "F.Cu" signal) (37 "F.SilkS" user))
          (footprint "Local:Probe" (layer "F.Cu") (at 20 10 45)
            (property "Reference" "I" (at 1 0 0) (layer "F.SilkS")
              (effects (font (size 1 1) (thickness 0.15)) (justify left)))
            (fp_text user "${REFERENCE}" (at 0 1 0) (layer "F.SilkS")
              (effects (font (size 1 1) (thickness 0.15)) (justify left)))
            (fp_text user "I" (at 0 0 180 unlocked) (layer "F.SilkS")
              (effects (font (size 1 1) (thickness 0.15)) (justify left)))
            (fp_text user "hidden" (at 10 10) (layer "F.SilkS")
              (effects (font (size 1 1)) hide))))"#;
        let design = read(Path::new("text.kicad_pcb"), src).unwrap();
        let strokes: Vec<_> = design["data"]["drawing"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["layer"] == "F.SilkS")
            .collect();
        assert_eq!(strokes.len(), 3);
        // From a KiCad 10.0.8 SVG, in the editor's Y-up coordinates, nm.
        for (x, y, tip_y) in [
            (21_043_900, -9_747_700, -8_747_700),
            (21_043_900, -11_161_900, -10_161_900),
            (19_663_200, -9_545_200, -10_545_200),
        ] {
            assert!(strokes.iter().any(|line| {
                let pts = line["pts"].as_array().unwrap();
                let near = |v: &Value, expected: i64| (v.as_i64().unwrap() - expected).abs() <= 55;
                pts.len() == 2
                    && near(&pts[0][0], x)
                    && near(&pts[0][1], y)
                    && near(&pts[1][0], x)
                    && near(&pts[1][1], tip_y)
            }));
        }
    }
}
