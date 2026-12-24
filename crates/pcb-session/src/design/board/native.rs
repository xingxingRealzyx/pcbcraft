//! Project the native editor's Y-up coordinates into the `KiCad` IR (Y-down).
use crate::design::{DesignFile, stackup};
use pcb_io::kicad_write::{CopperRole, StackLayer};
use pcb_ir::{
    Angle, Document, Drill, EntityId, Footprint, Graphic, GraphicKind, Layer, LayerId, LayerKind,
    LayerSpec, Net, Nm, Pad, PadShape, PadType, Point, Text, Track, TrackKind, Via,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;
fn n(o: &Value, k: &str, default: i64) -> i64 {
    o[k].as_i64().unwrap_or(default)
}
fn s<'a>(o: &'a Value, k: &str, default: &'a str) -> &'a str {
    o[k].as_str().unwrap_or(default)
}
fn id(key: &str) -> EntityId {
    EntityId::from_uuid(
        Uuid::parse_str(key).unwrap_or_else(|_| Uuid::new_v5(&Uuid::NAMESPACE_OID, key.as_bytes())),
    )
}
fn coord(v: i64) -> Result<i64> {
    // KiCad's board-space coordinates use signed 32-bit nanometres.
    i32::try_from(v)
        .map(i64::from)
        .map_err(|_| format!("KiCad 坐标超出可表示范围：{v} nm"))
}
fn point(o: &Value, x: &str, y: &str) -> Result<Point> {
    Ok(Point::new(coord(n(o, x, 0))?, -coord(n(o, y, 0))?))
}
fn at(o: &Value) -> Result<Point> {
    point(o, "x", "y")
}
fn angle(o: &Value) -> Angle {
    Angle::from_deg(i32::try_from(n(o, "rotation", 0).rem_euclid(360)).unwrap_or(0))
}
// KiCad 10 uses even IDs for copper. B.Cu is ID 2 regardless of the
// number of inner layers; a numeric sort would put it directly below F.Cu.
fn copper_id(name: &str) -> Result<LayerId> {
    match stackup::ordinal(name) {
        Some(0) => Ok(LayerId(0)),
        Some(i) if i + 1 == stackup::MAX_COPPER => Ok(LayerId(2)),
        Some(i) => Ok(LayerId(
            2 * u16::try_from(i + 1).map_err(|_| "铜层编号越界")?,
        )),
        None => Err(format!("KiCad 无法表示铜层 {name}")),
    }
}

fn layer(o: &Value, default: &str) -> Result<LayerId> {
    match s(o, "layer", default) {
        name if stackup::is_copper(name) => copper_id(name),
        "F.Mask" => Ok(LayerId(1)),
        "B.Mask" => Ok(LayerId(3)),
        "F.Paste" => Ok(LayerId(13)),
        "B.Paste" => Ok(LayerId(15)),
        "Top Overlay" | "Top Silkscreen" | "F.SilkS" => Ok(LayerId(5)),
        "Bottom Overlay" | "Bottom Silkscreen" | "B.SilkS" => Ok(LayerId(7)),
        "Board Outline" | "Edge.Cuts" => Ok(LayerId(25)),
        "Mechanical 1" | "F.Fab" => Ok(LayerId(35)),
        "B.Fab" => Ok(LayerId(33)),
        other => Err(format!("图元 {} 的图层 {other} 尚无 KiCad 映射", o["id"])),
    }
}
fn surface(o: &Value) -> Result<LayerId> {
    let l = layer(o, "F.Cu")?;
    if matches!(l.0, 0 | 2) {
        Ok(l)
    } else {
        Err(format!("图元 {} 需要外层铜面", o["id"]))
    }
}
fn stack(names: &[String]) -> Result<Vec<Layer>> {
    use LayerKind::{Copper, Other, Silkscreen, SolderMask};
    let mut layers = Vec::new();
    for name in names {
        layers.push(Layer {
            id: copper_id(name)?,
            name: name.clone(),
            kind: Copper,
        });
    }
    layers.extend(
        [
            (5, "F.SilkS", Silkscreen),
            (7, "B.SilkS", Silkscreen),
            (1, "F.Mask", SolderMask),
            (3, "B.Mask", SolderMask),
            (13, "F.Paste", Other),
            (15, "B.Paste", Other),
            (25, "Edge.Cuts", Other),
            (35, "F.Fab", Other),
            (33, "B.Fab", Other),
        ]
        .into_iter()
        .map(|(n, name, kind)| Layer {
            id: LayerId(n),
            name: name.into(),
            kind,
        }),
    );
    Ok(layers)
}
fn bounds(center: Point, o: &Value, rotation: Angle) -> Result<GraphicKind> {
    let w = coord(o["w"].as_i64().ok_or("矩形图元缺少 w")?)?;
    let h = coord(o["h"].as_i64().ok_or("矩形图元缺少 h")?)?;
    let left = -w / 2;
    let top = -h / 2;
    let corners = [
        (left, top),
        (left + w, top),
        (left + w, top + h),
        (left, top + h),
    ];
    let pts = corners.map(|(x, y)| {
        let v = pcb_render::build::rotate(Point::new(x, y), rotation);
        Point::new(center.x.raw() + v.x.raw(), center.y.raw() + v.y.raw())
    });
    for p in &pts {
        coord(p.x.raw())?;
        coord(p.y.raw())?;
    }
    if rotation.millideg() % 90_000 == 0 {
        Ok(GraphicKind::Rect {
            start: pts[0],
            end: pts[2],
        })
    } else {
        Ok(GraphicKind::Poly {
            points: pts.to_vec(),
        })
    }
}
fn footprint(o: &Value) -> Result<Footprint> {
    let layer = surface(o)?;
    let key = s(o, "id", "");
    let graphics = if let Some(([dx, dy], [w, h])) = crate::design::footprint_body(o) {
        vec![Graphic {
            filled: false,
            id: id(&format!("{key}/assembly_outline")),
            kind: bounds(Point::new(dx, -dy), &json!({"w":w,"h":h}), Angle::ZERO)?,
            width: Nm(100_000),
            layer: LayerId(if layer.0 == 0 { 35 } else { 33 }),
        }]
    } else {
        vec![]
    };
    Ok(Footprint {
        id: id(key),
        library: s(o, "library", "PCBCraft:Footprint").into(),
        reference: s(o, "name", "").into(),
        value: s(o, "value", "").into(),
        at: at(o)?,
        rotation: angle(o),
        layer,
        properties: vec![],
        texts: vec![],
        pads: vec![],
        graphics,
    })
}
fn pad(o: &Value, fp: &Footprint, net: Option<EntityId>, planes: &[String]) -> Result<Pad> {
    let key = s(o, "id", "");
    let drill = n(o, "drill", 0);
    let through = drill > 0;
    let mount = s(o, "mount", if through { "thru_hole" } else { "smd" });
    let ty = match mount {
        "smd" | "SMD" if !through => PadType::Smd,
        "thru_hole" | "tht" | "through_hole" if through => PadType::ThroughHole,
        "np_thru_hole" if through => PadType::NpThroughHole,
        _ => return Err(format!("焊盘 {key} 的安装方式与钻孔不匹配：{mount}")),
    };
    let rect = matches!(s(o, "shape", "rect"), "roundrect");
    let shape = match s(o, "shape", "rect") {
        "rect" | "rectangle" => PadShape::Rect,
        "circle" | "round" => PadShape::Circle,
        "oval" | "oblong" => PadShape::Oval,
        "roundrect" => PadShape::RoundRect,
        other => return Err(format!("焊盘 {key} 的形状 {other} 暂不支持")),
    };
    let pos = at(o)?;
    let offset = pcb_render::build::rotate(
        Point::new(pos.x.raw() - fp.at.x.raw(), pos.y.raw() - fp.at.y.raw()),
        Angle(-fp.rotation.millideg()),
    );
    let layers = if through {
        // KiCad normalizes drilled through pads to *.Cu on load, even
        // when the source explicitly names just the two exterior foils.
        if ty == PadType::ThroughHole && scope(o, planes)?.len() != planes.len() {
            return Err(format!(
                "KiCad 会将通孔焊盘 {key} 的局部焊环扩展到全部铜层。请使用原生制造输出。"
            ));
        }
        vec![
            LayerSpec::Wildcard("*.Cu".into()),
            LayerSpec::Wildcard("*.Mask".into()),
        ]
    } else {
        let l = surface(o)?;
        if scope(o, planes)? != [l] {
            return Err(format!("焊盘 {key} 不支持跨层贴片"));
        }
        [l, LayerId(l.0 + 1), LayerId(if l.0 == 0 { 13 } else { 15 })]
            .map(LayerSpec::Layer)
            .to_vec()
    };
    let number = o["number"].as_str().map_or_else(
        || {
            o["number"]
                .as_u64()
                .map(|v| v.to_string())
                .unwrap_or_default()
        },
        str::to_owned,
    );
    Ok(Pad {
        id: id(key),
        number,
        net,
        r#type: ty,
        shape,
        offset,
        rotation: angle(o),
        size: (
            Nm(coord(n(o, "w", 1_800_000))?),
            Nm(coord(n(o, "h", 650_000))?),
        ),
        geometry: pcb_ir::PadGeometry::default(),
        roundrect_rratio: rect.then_some(n(o, "roundrect_rratio", 250_000)),
        drill: through.then_some(Drill {
            size: (
                Nm(coord(n(o, "drill_x", drill))?),
                Nm(coord(n(o, "drill_y", drill))?),
            ),
            offset: Point::default(),
        }),
        layers,
    })
}
fn graphic(o: &Value) -> Result<Graphic> {
    let kind = if let Some(vertices) = o["points"].as_array() {
        GraphicKind::Poly {
            points: vertices
                .iter()
                .map(|p| {
                    Ok(Point::new(
                        coord(p[0].as_i64().ok_or("无效的 X 顶点")?)?,
                        -coord(p[1].as_i64().ok_or("无效的 Y 顶点")?)?,
                    ))
                })
                .collect::<Result<Vec<_>>>()?,
        }
    } else if o["x2"].is_i64() {
        GraphicKind::Line {
            start: at(o)?,
            end: point(o, "x2", "y2")?,
        }
    } else {
        bounds(at(o)?, o, angle(o))?
    };
    let outline = o["type"] == "outline";
    Ok(Graphic {
        filled: false,
        id: id(s(o, "id", "")),
        layer: if outline {
            LayerId(25)
        } else {
            layer(o, "F.SilkS")?
        },
        width: Nm(coord(n(
            o,
            "width",
            if outline { 50_000 } else { 150_000 },
        ))?),
        kind,
    })
}

fn scope(o: &Value, planes: &[String]) -> Result<Vec<LayerId>> {
    let ids = planes
        .iter()
        .filter(|name| crate::design::routing::on_layer(o, name))
        .map(|name| copper_id(name))
        .collect::<Result<Vec<_>>>()?;
    if ids.is_empty() {
        return Err(format!("图元 {} 没有可用铜层", o["id"]));
    }
    Ok(ids)
}

fn zone(o: &Value, net: Option<EntityId>, planes: &[String]) -> Result<pcb_ir::Zone> {
    let outline = if let Some(vertices) = o.get("points") {
        let points = vertices
            .as_array()
            .ok_or("覆铜或禁布区的 points 需要点数组")?;
        points
            .iter()
            .map(|p| {
                let x = coord(p[0].as_i64().ok_or("无效的 X 顶点坐标")?)?;
                let y = coord(p[1].as_i64().ok_or("无效的 Y 顶点坐标")?)?;
                Ok(Point::new(x, -y))
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        match bounds(at(o)?, o, angle(o))? {
            GraphicKind::Rect { start, end } => vec![
                start,
                Point::new(end.x.raw(), start.y.raw()),
                end,
                Point::new(start.x.raw(), end.y.raw()),
            ],
            GraphicKind::Poly { points } => points,
            _ => return Err("区域需要封闭轮廓".into()),
        }
    };
    if outline.len() < 3 {
        return Err(format!("区域 {} 至少需要三个顶点", o["id"]));
    }
    let relief = o.get("thermal").filter(|t| t["pads"] != "solid");
    Ok(pcb_ir::Zone {
        id: id(s(o, "id", "")),
        net,
        layers: scope(o, planes)?,
        priority: i32::try_from(n(o, "priority", 0)).map_err(|_| "铜区优先级超出范围")?,
        connect_clearance: Some(Nm(n(o, "clearance", 250_000))),
        min_thickness: Some(Nm(n(o, "min_thickness", 250_000))),
        thermal_gap: relief.map(|t| Nm(n(t, "gap", 250_000))),
        thermal_bridge_width: relief.map(|t| Nm(n(t, "width", 250_000))),
        outline,
    })
}

fn kicad_layers(file: &DesignFile) -> Result<Vec<String>> {
    stackup::validate(&file.data)?;
    let layers = stackup::names(&file.data);
    if layers.len() % 2 != 0 {
        return Err(format!(
            "KiCad 10 只接受 2 至 64 的偶数铜层，当前为 {} 层。请选用原生制造输出。",
            layers.len()
        ));
    }
    for o in file.data["objects"].as_array().into_iter().flatten() {
        if let Some(name) = o["layer"].as_str()
            && stackup::is_copper(name)
            && stackup::index(name, &layers).is_none()
        {
            return Err(format!("图元 {} 引用了未启用的铜层 {name}", o["id"]));
        }
    }
    Ok(layers)
}

pub(super) fn convert(file: &DesignFile) -> Result<(Document, Vec<Value>)> {
    let layers = kicad_layers(file)?;
    let objects = file.data["objects"].as_array().ok_or("缺少对象数组")?;
    let mut doc = Document {
        name: file.name.clone(),
        layers: stack(&layers)?,
        ..Document::default()
    };
    let mut indices = BTreeMap::new();
    let mut warnings = Vec::new();
    for o in objects.iter().filter(|o| o["type"] == "footprint") {
        indices.insert(s(o, "id", ""), doc.footprints.len());
        doc.footprints.push(footprint(o)?);
    }
    for o in objects {
        let key = s(o, "id", "");
        let eid = id(key);
        let net = o["net"].as_str().filter(|n| !n.is_empty()).map(|name| {
            let eid = id(&format!("pcbcraft/net/{name}"));
            if doc.net_by_name(name).is_none() {
                doc.nets.push(Net {
                    id: eid,
                    name: name.into(),
                });
            }
            eid
        });
        match s(o, "type", "") {
            "footprint" => {}
            "track" => doc.tracks.push(Track {
                id: eid,
                net,
                layer: copper_id(s(o, "layer", "F.Cu"))?,
                width: Nm(coord(n(o, "width", 250_000))?),
                kind: TrackKind::Line {
                    start: at(o)?,
                    end: point(o, "x2", "y2")?,
                },
            }),
            "via" => {
                let (a, b) = stackup::span(o, &layers).ok_or("过孔缺少有效层对")?;
                doc.vias.push(Via {
                    id: eid,
                    net,
                    at: at(o)?,
                    diameter: Nm(coord(n(o, "diameter", 600_000))?),
                    drill: Nm(coord(n(o, "drill", 300_000))?),
                    from: doc.layers[a].id,
                    to: doc.layers[b].id,
                });
            }
            "pad" => {
                let i = if let Some(owner) = o["parent"].as_str() {
                    *indices
                        .get(owner)
                        .ok_or_else(|| format!("焊盘 {key} 所属封装不存在：{owner}"))?
                } else {
                    let mut carrier = o.clone();
                    carrier["id"] = json!(format!("{key}/carrier"));
                    carrier["name"] = json!(format!("PAD{}", doc.footprints.len() + 1));
                    carrier["library"] = json!("PCBCraft:SinglePad");
                    let mut fp = footprint(&carrier)?;
                    fp.graphics.clear();
                    fp.rotation = Angle::ZERO;
                    doc.footprints.push(fp);
                    warnings.push(json!({"severity":"info","code":"STANDALONE_PAD","object_id":key,"message":"独立焊盘已封装为单焊盘封装。"}));
                    doc.footprints.len() - 1
                };
                let item = pad(o, &doc.footprints[i], net, &layers)?;
                doc.footprints[i].pads.push(item);
            }
            "zone" | "keepout" => doc.zones.push(zone(o, net, &layers)?),
            "outline" | "silk" => doc.graphics.push(graphic(o)?),
            "text" => {
                let face = layer(o, "F.SilkS")?;
                doc.texts.push(Text {
                    id: eid,
                    kind: String::new(),
                    text: s(o, "text", s(o, "name", "")).into(),
                    layer: face,
                    at: at(o)?,
                    rotation: angle(o),
                    size: (Nm(1_000_000), Nm(1_000_000)),
                    thickness: Nm(150_000),
                    hidden: false,
                    unlocked: false,
                    mirrored: o["mirrored"]
                        .as_bool()
                        .unwrap_or(matches!(face.0, 2 | 3 | 7 | 15 | 33)),
                    h_align: pcb_ir::HAlign::default(),
                    v_align: pcb_ir::VAlign::default(),
                });
            }
            ty => {
                return Err(format!(
                    "图元 {key}（{ty}）不支持 KiCad 转换，未生成制造输出"
                ));
            }
        }
    }
    Ok((doc, warnings))
}

fn xyz(body: &Value, field: &str) -> Result<String> {
    let a = body[field]
        .as_array()
        .ok_or_else(|| format!("模型缺少 {field}"))?;
    if a.len() != 3 || a.iter().any(|n| !n.is_number()) {
        return Err(format!("模型 {field} 应为三个数值"));
    }
    Ok(a.iter().map(Value::to_string).collect::<Vec<_>>().join(" "))
}

fn physical_stack(profile: &Value) -> Result<Vec<StackLayer>> {
    let layers = profile["layers"].as_array().ok_or("缺少叠层")?;
    let mut stack = Vec::new();
    // z_nm refers to the two exterior faces and inner copper midplanes.
    // Split odd nanometres deterministically, so the sum equals board thickness.
    let mut previous_bottom = 0;
    for (i, l) in layers.iter().enumerate() {
        let name = s(l, "name", "");
        let role = match s(l, "role", "signal") {
            "power" | "ground" => CopperRole::Power,
            "mixed" => CopperRole::Mixed,
            _ => CopperRole::Signal,
        };
        let copper = n(l, "copper_nm", 0);
        let top = n(l, "z_nm", 0)
            - if i == 0 {
                0
            } else if i + 1 == layers.len() {
                copper
            } else {
                copper / 2
            };
        let gap = top - previous_bottom;
        if copper <= 0 || (i > 0 && gap <= 0) {
            return Err(format!(
                "KiCad 叠层 {name} 铜厚或介质间距不足，请检查板厚、铜厚和层高"
            ));
        }
        previous_bottom = top + copper;
        stack.push(StackLayer {
            id: copper_id(name)?,
            role,
            copper: Nm(copper),
            dielectric: (i > 0).then_some((Nm(gap), l["er"].as_f64().ok_or("缺少介电常数")?)),
        });
    }
    Ok(stack)
}

// The common IR has no pad attachment mode. Patch only the generated
// zone's own connection record, without changing imported KiCad documents.
fn copper_modes(
    file: &DesignFile,
    source: &mut String,
    diagnostics: &mut Vec<Value>,
) -> Result<()> {
    let mut thermal = false;
    let mut teardrops = false;
    for o in file.data["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["type"] == "zone")
    {
        if crate::design::engineering::is_teardrop(o) {
            teardrops = true;
            continue;
        }
        let Some(t) = o.get("thermal") else {
            continue;
        };
        thermal |= t["pads"] != "solid" || t["vias"] == "thermal";
        if t["pads"] == "solid" {
            continue;
        }
        let marker = format!("(uuid \"{}\")", id(s(o, "id", "")).0);
        let index = source.find(&marker).ok_or("无法定位热焊盘铜区")? + marker.len();
        let tail = &source[index..];
        let end = tail.find("(polygon").ok_or("无法定位热焊盘铜区边界")?;
        let token = "(connect_pads yes";
        let begin = index + tail[..end].find(token).ok_or("无法定位铜区连接方式")?;
        let replacement = if t["pads"] == "through" {
            "(connect_pads thru_hole_only"
        } else {
            "(connect_pads"
        };
        source.replace_range(begin..begin + token.len(), replacement);
    }
    if thermal {
        diagnostics.push(json!({"severity":"warning","code":"THERMAL_COMPATIBILITY",
            "message":"KiCad 输出保留焊盘连接模式、热间距和宽度。过孔、实连例外、辐条数量或角度可能不同，请复核重铺结果。"}));
    }
    if teardrops {
        diagnostics.push(json!({"severity":"warning","code":"TEARDROP_COMPATIBILITY",
            "message":"KiCad 输出将泪滴转成独立的铜区轮廓，无法随走线自动更新。请用原生 Gerber 制造。"}));
    }
    Ok(())
}

/// Built-in footprint models are staged only for the actual STEP exporter. Single
/// board exports report missing transferable attachments in their diagnostic list.
pub(super) fn write_source(file: &DesignFile, path: &Path, format: &str) -> Result<Vec<Value>> {
    let (ir, mut diagnostics) = convert(file)?;
    let profile = stackup::profile(&file.data);
    let thickness = Nm(profile["board_thickness_nm"].as_i64().ok_or("缺少板厚")?);
    let stack = physical_stack(&profile)?;
    let microvias = file.data["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["type"] == "via" && o["via_type"] == "micro")
        .map(|o| id(s(o, "id", "")))
        .collect();
    let mut source = pcb_io::kicad_write::write_with_stackup(&ir, thickness, &stack, &microvias);
    copper_modes(file, &mut source, &mut diagnostics)?;
    // The common IR stores zone contours. A KiCad rule area additionally specifies
    // the classes of geometry that may not enter this region.
    for obj in file.data["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["type"] == "keepout")
    {
        let marker = format!("(uuid \"{}\")", id(s(obj, "id", "")).0);
        let pos = source.find(&marker).ok_or("无法定位禁布区")? + marker.len();
        source.insert_str(pos,"\n\t\t(keepout (tracks not_allowed) (vias not_allowed) (pads not_allowed) (copperpour not_allowed) (footprints allowed))");
    }
    for obj in file.data["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["type"] == "footprint" && o["model_key"].is_string())
    {
        let bundle = &file.data["models"][s(obj, "model_key", "")];
        let body = &bundle["manifest"]["facets"]["body"];
        if !matches!(format, "step" | "kicad") {
            continue;
        }
        if format == "kicad" || body["status"] != "ready" {
            diagnostics.push(
                json!({"severity":"warning","code":"MODEL_ATTACHMENT","object_id":obj["id"],
                "message":"此输出的封装不含独立 STEP 附件。原生文档保留器件五类资源。"}),
            );
            continue;
        }
        let key = body["source"]["path"].as_str().ok_or("3D 模型缺少源路径")?;
        let raw = bundle["resources"][key].as_str().ok_or("3D 模型资源缺失")?;
        let hash = format!("{:x}", Sha256::digest(raw.as_bytes()));
        if body["source"]["sha256"] != hash {
            return Err(format!("3D 模型 SHA-256 不匹配：{key}"));
        }
        let name = format!("{hash}.step");
        let model = path.with_file_name(&name);
        fs::write(&model, raw).map_err(|e| e.to_string())?;
        let marker = format!("(uuid \"{}\")", id(s(obj, "id", "")).0);
        let pos = source.find(&marker).ok_or("无法定位 KiCad 封装")? + marker.len();
        let block = format!(
            "\n\t\t(model \"\u{24}{{KIPRJMOD}}/{name}\" (offset (xyz {})) (scale (xyz 1 1 1)) (rotate (xyz {})))",
            xyz(body, "translation_xyz")?,
            xyz(body, "rotation_xyz")?
        );
        source.insert_str(pos, &block);
    }
    fs::write(path, source).map_err(|e| e.to_string())?;
    Ok(diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_projection_keeps_world_pads_and_mirrors_local_body_and_silk_once() {
        let file = DesignFile::new(
            "pcb",
            "Offset.PcbDoc".into(),
            json!({"objects":[
                {"type":"footprint","id":"f","name":"J1","layer":"Bottom Layer","rotation":90,
                 "x":10_000_000,"y":7_000_000,"w":8_000_000,"h":5_000_000,
                 "body_size_nm":[4_000_000,2_000_000],"body_offset_nm":[2_000_000,1_000_000]},
                {"type":"pad","id":"p","parent":"f","number":"1","layer":"B.Cu",
                 "x":9_000_000,"y":5_000_000,"w":500_000,"h":500_000},
                {"type":"text","id":"s","text":"ABC","layer":"Bottom Overlay"},
                {"type":"text","id":"t","text":"ABC","layer":"B.SilkS","mirrored":false}
            ]}),
        );
        let (doc, _) = convert(&file).unwrap();
        let fp = &doc.footprints[0];
        assert!(doc.texts[0].mirrored && !doc.texts[1].mirrored);
        let GraphicKind::Rect { start, end } = fp.graphics[0].kind else {
            panic!("expected a rectangle")
        };
        assert_eq!(start, Point::new(-4_000_000, -2_000_000));
        assert_eq!(end, Point::new(0, 0));
        assert_eq!(fp.pads[0].offset, Point::new(-2_000_000, -1_000_000));
    }
}
