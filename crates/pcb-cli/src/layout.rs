//! Materialize editor layout gestures as one native edit (or its read-only preview).
use pcb_session::design::DesignSession;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

type Result<T> = std::result::Result<T, String>;

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Axis {
    X,
    Y,
}

impl Axis {
    fn key(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
        }
    }
}

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Order {
    #[default]
    Column,
    Row,
    Serpentine,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Array {
    rows: u32,
    columns: u32,
    first: Option<u64>,
    #[serde(default)]
    x: i64,
    #[serde(default)]
    y: i64,
    pitch_x: Option<i64>,
    pitch_y: Option<i64>,
    w: Option<i64>,
    h: Option<i64>,
    layer: Option<String>,
    rotation: Option<i64>,
    #[serde(default)]
    order: Order,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
enum Gesture {
    Move {
        ids: Vec<String>,
        dx: i64,
        dy: i64,
    },
    Rotate {
        ids: Vec<String>,
        degrees: Option<i64>,
    },
    Align {
        ids: Vec<String>,
        axis: Axis,
        anchor_id: Option<String>,
    },
    Distribute {
        ids: Vec<String>,
        axis: Axis,
    },
    PadArray(Array),
}

// Stay within exact integer nanometres in desktop clients as well as Rust.
fn nm(n: i128) -> Result<i64> {
    if n.unsigned_abs() > (1_u128 << 53) - 1 {
        return Err("coordinate outside the exact nanometre range".into());
    }
    Ok(n as i64)
}

fn pad_number(o: &Value) -> Option<String> {
    match &o["number"] {
        Value::String(s) => Some(s.to_owned()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

impl Array {
    fn objects(&self, doc: &Value, objects: &[Value]) -> Result<Vec<Value>> {
        if doc["data"]["imported_kicad"] == true
            || !matches!(doc["kind"].as_str(), Some("pcb" | "pcblib"))
        {
            return Err("pad arrays require a native PCB or footprint library".into());
        }
        let count = self
            .rows
            .checked_mul(self.columns)
            .filter(|v| (1..=1024).contains(v))
            .ok_or("rows × columns must be in 1..1024")?;
        let pitch_x = self.pitch_x.unwrap_or(5_400_000);
        let pitch_y = self.pitch_y.unwrap_or(-1_270_000);
        if (pitch_x == 0 && self.columns > 1) || (pitch_y == 0 && self.rows > 1) {
            return Err("pitch must be nonzero on repeated axes".into());
        }
        let (w, h) = (self.w.unwrap_or(1_850_000), self.h.unwrap_or(640_000));
        if w <= 0 || h <= 0 || nm(i128::from(w)).is_err() || nm(i128::from(h)).is_err() {
            return Err("invalid pad dimensions".into());
        }
        let layer = self.layer.as_deref().unwrap_or("Top Layer");
        let copper = pcb_session::design::stackup::names(&doc["data"]);
        if pcb_session::design::stackup::index(layer, &copper).is_none() {
            return Err("expected an enabled copper layer".into());
        }
        let used = objects
            .iter()
            .filter(|o| o["type"] == "pad")
            .filter_map(pad_number)
            .collect::<HashSet<_>>();
        let first = match self.first {
            Some(value) => value,
            None => used
                .iter()
                .filter_map(|s| s.parse::<u64>().ok())
                .max()
                .unwrap_or_default()
                .checked_add(1)
                .ok_or("pad number overflow")?,
        };
        (0..count)
            .map(|index| {
                let mut column = index / self.rows;
                let mut row = index % self.rows;
                match self.order {
                    Order::Row => {
                        column = index % self.columns;
                        row = index / self.columns;
                    }
                    Order::Serpentine if column % 2 == 1 => row = self.rows - row - 1,
                    _ => {}
                }
                let number = first
                    .checked_add(u64::from(index))
                    .ok_or("pad number overflow")?
                    .to_string();
                if used.contains(&number) {
                    return Err(format!("pad number {number} already in use"));
                }
                let x = nm(i128::from(self.x) + i128::from(pitch_x) * i128::from(column))?;
                let y = nm(i128::from(self.y) + i128::from(pitch_y) * i128::from(row))?;
                let mut pad =
                    json!({"type":"pad","x":x,"y":y,"w":w,"h":h,"number":number,"layer":layer});
                if let Some(rotation) = self.rotation {
                    pad["rotation"] = json!(rotation.rem_euclid(360));
                }
                Ok(pad)
            })
            .collect()
    }
}

fn roots<'a>(objects: &'a [Value], ids: &[String], imported: bool) -> Result<Vec<&'a Value>> {
    let chosen = ids.iter().map(String::as_str).collect::<HashSet<_>>();
    if ids.is_empty() || chosen.len() != ids.len() {
        return Err("provide a nonempty list of unique ids".into());
    }
    let lookup: HashMap<_, _> = objects
        .iter()
        .filter_map(|o| Some((o["id"].as_str()?, o)))
        .collect();
    let mut result = Vec::new();
    for id in ids {
        let &o = lookup
            .get(id.as_str())
            .ok_or_else(|| format!("unknown object {id}"))?;
        if o["locked"] == true {
            return Err(format!("locked object {id}"));
        }
        if let Some(parent) = o["parent"].as_str() {
            let fp = lookup.get(parent).ok_or("unresolved parent")?;
            if fp["type"] != "footprint" || fp["locked"] == true || fp["parent"].is_string() {
                return Err("unsupported or locked parent".into());
            }
            if chosen.contains(parent) {
                continue;
            }
        }
        if !matches!(
            o["type"].as_str(),
            Some(
                "track"
                    | "via"
                    | "footprint"
                    | "pad"
                    | "silk"
                    | "text"
                    | "zone"
                    | "outline"
                    | "keepout"
                    | "body"
                    | "component"
                    | "wire"
                    | "net_label"
                    | "power"
                    | "junction"
                    | "no_connect"
                    | "port"
                    | "bus"
                    | "pin"
                    | "model3d"
            )
        ) {
            return Err(format!("unsupported object {id}"));
        }
        if imported && !matches!(o["type"].as_str(), Some("track" | "footprint")) {
            return Err("only tracks and footprints can move on an imported board".into());
        }
        result.push(o);
    }
    for child in objects.iter().filter(|o| {
        o["parent"]
            .as_str()
            .is_some_and(|parent| chosen.contains(parent))
    }) {
        if child["locked"] == true {
            return Err(format!("locked child {}", child["id"]));
        }
        // Native footprint transforms update a child's anchor and rotation only.
        if !imported
            && (child["type"] != "pad"
                || child.get("contours").is_some()
                || child.get("points").is_some())
        {
            return Err("unsupported footprint child geometry".into());
        }
    }
    Ok(result)
}

fn coordinate(v: &Value) -> Result<i128> {
    v.as_i64()
        .map(i128::from)
        .ok_or_else(|| "expected integer coordinates".into())
}

struct Transform {
    dx: i128,
    dy: i128,
    degrees: i64,
}

impl Transform {
    fn changes(&self, o: &Value, imported: bool) -> Result<Value> {
        let (ox, oy) = (coordinate(&o["x"])?, coordinate(&o["y"])?);
        let apply = |x: &Value, y: &Value| -> Result<[i64; 2]> {
            let (x, y) = (coordinate(x)? - ox, coordinate(y)? - oy);
            let (rx, ry) = match self.degrees {
                90 => (-y, x),
                180 => (-x, -y),
                270 => (y, -x),
                _ => (x, y),
            };
            Ok([nm(ox + self.dx + rx)?, nm(oy + self.dy + ry)?])
        };
        let mut patch = json!({"x":nm(ox+self.dx)?,"y":nm(oy+self.dy)?});
        for (x, y) in [("x2", "y2"), ("mid_x", "mid_y")] {
            if o.get(x).is_some() || o.get(y).is_some() {
                let [a, b] = apply(&o[x], &o[y])?;
                patch[x] = json!(a);
                patch[y] = json!(b);
            }
        }
        if !imported {
            if o.get("bounds_nm").is_some() {
                return Err("cannot transform cached object bounds".into());
            }
            let transform_path = |list: &Value| -> Result<Value> {
                let vertices = list.as_array().ok_or("expected a list of vertices")?;
                let points = vertices
                    .iter()
                    .map(|p| apply(&p[0], &p[1]))
                    .collect::<Result<Vec<_>>>()?;
                Ok(json!(points))
            };
            for key in ["points", "pts"] {
                if let Some(list) = o.get(key) {
                    patch[key] = transform_path(list)?;
                }
            }
            if let Some(value) = o.get("contours") {
                let rings = value.as_array().ok_or("expected an array of contours")?;
                patch["contours"] =
                    Value::Array(rings.iter().map(transform_path).collect::<Result<_>>()?);
            }
        }
        if self.degrees % 180 != 0 && o["points"].is_array() && o["w"].is_i64() && o["h"].is_i64() {
            patch["w"] = o["h"].clone();
            patch["h"] = o["w"].clone();
        }
        if self.degrees != 0 && o.get("x2").is_none() && o.get("points").is_none() {
            patch["rotation"] = if imported {
                let angle = (o["rotation"].as_f64().unwrap_or(0.) * 1000.).round() as i64;
                let next = (angle + 1000 * self.degrees).rem_euclid(360_000);
                if next % 1000 == 0 {
                    json!(next / 1000)
                } else {
                    json!(next as f64 / 1000.)
                }
            } else {
                let angle = o["rotation"].as_i64().unwrap_or_default().rem_euclid(360);
                json!((angle + self.degrees) % 360)
            };
        }
        Ok(patch)
    }
}

fn layout(
    objects: &mut [&Value],
    axis: Axis,
    anchor: Option<&str>,
    even: bool,
) -> Result<Vec<Transform>> {
    if objects.len() < if even { 3 } else { 2 } {
        return Err("too few independent objects".into());
    }
    let key = axis.key();
    let fixed = match anchor {
        Some(id) => *objects
            .iter()
            .find(|o| o["id"] == id)
            .ok_or("anchor_id must refer to a selected root")?,
        None => objects[0],
    };
    let origin = coordinate(&fixed[key])?;
    objects.sort_by_key(|o| o[key].as_i64());
    let first = coordinate(&objects[0][key])?;
    let last = coordinate(&objects[objects.len() - 1][key])?;
    let intervals = (objects.len() - 1) as i128;
    objects
        .iter()
        .enumerate()
        .map(|(i, o)| {
            // Round to nearest nm with positive ties, like Math.round in the editor.
            let target = if even {
                first + ((last - first) * i as i128 + intervals / 2) / intervals
            } else {
                origin
            };
            let delta = target - coordinate(&o[key])?;
            let (dx, dy) = match axis {
                Axis::X => (delta, 0),
                Axis::Y => (0, delta),
            };
            Ok(Transform { dx, dy, degrees: 0 })
        })
        .collect()
}

fn edit(doc: &Value, gesture: &Gesture) -> Result<(&'static str, Value)> {
    let objs = doc["data"]["objects"].as_array().ok_or("no objects")?;
    let imported = doc["data"]["imported_kicad"] == true;
    let ids = match gesture {
        Gesture::Move { ids, .. }
        | Gesture::Rotate { ids, .. }
        | Gesture::Align { ids, .. }
        | Gesture::Distribute { ids, .. } => ids,
        Gesture::PadArray(array) => {
            return Ok((
                "object.add_many",
                json!({"objects":array.objects(doc,objs)?}),
            ));
        }
    };
    let mut selected = roots(objs, ids, imported)?;
    let transforms = match gesture {
        Gesture::Move { dx, dy, .. } => selected
            .iter()
            .map(|_| Transform {
                dx: i128::from(*dx),
                dy: i128::from(*dy),
                degrees: 0,
            })
            .collect(),
        Gesture::Rotate { degrees, .. } => {
            let angle = degrees.unwrap_or(90).rem_euclid(360);
            if angle % 90 != 0 {
                return Err("degrees must be a multiple of 90".into());
            }
            selected
                .iter()
                .map(|_| Transform {
                    dx: 0,
                    dy: 0,
                    degrees: angle,
                })
                .collect()
        }
        Gesture::Align {
            axis, anchor_id, ..
        } => layout(&mut selected, *axis, anchor_id.as_deref(), false)?,
        Gesture::Distribute { axis, .. } => layout(&mut selected, *axis, None, true)?,
        Gesture::PadArray(_) => unreachable!(),
    };
    let mut updates = Vec::new();
    for (obj, transform) in selected.into_iter().zip(transforms) {
        let changes = transform.changes(obj, imported)?;
        updates.push(json!({"id":obj["id"],"changes":changes}));
    }
    Ok(("object.update_many", json!({"updates":updates})))
}

pub fn request(session: &mut DesignSession, method: &str, params: &Value) -> Result<Value> {
    let mut fields = params.as_object().ok_or("expected an object")?.clone();
    let mut target = json!({});
    for key in ["document_id", "expected_revision"] {
        if let Some(v) = fields.remove(key) {
            target[key] = v;
        }
    }
    let preview = fields
        .remove("preview")
        .unwrap_or(Value::Bool(false))
        .as_bool()
        .ok_or("preview must be boolean")?;
    let op = method
        .strip_prefix("object.")
        .ok_or("unsupported gesture")?;
    let gesture = Gesture::deserialize(json!({(op):fields})).map_err(|e| e.to_string())?;
    let doc = session.request("document.get", target)?;
    if doc["read_only"] == true
        || !matches!(
            doc["kind"].as_str(),
            Some("pcb" | "pcblib" | "sch" | "schlib")
        )
    {
        return Err("expected an editable board, sheet, symbol or footprint".into());
    }
    let (command, mut args) = edit(&doc, &gesture)?;
    args["document_id"] = doc["id"].clone();
    args["expected_revision"] = doc["revision"].clone();
    if preview {
        session.request(
            "edit.preview",
            json!({"method":command,"params":args,
            "document_id":doc["id"],"expected_revision":doc["revision"]}),
        )
    } else {
        session.request(command, args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(kind: &str, objects: &Value) -> DesignSession {
        let mut session = DesignSession::default();
        if kind == "pcb" {
            // These gesture fixtures contain legacy footprints with child pads.
            session
                .request(
                    "document.recover_copy",
                    json!({"kind":kind,"name":"Layout","data":{"objects":objects}}),
                )
                .unwrap();
            return session;
        }
        session
            .request("document.new", json!({"kind":kind}))
            .unwrap();
        if !objects.as_array().unwrap().is_empty() {
            session
                .request("object.add_many", json!({"objects":objects}))
                .unwrap();
        }
        session
    }

    fn data(s: &mut DesignSession) -> Value {
        s.request("document.get", json!({})).unwrap()
    }

    #[test]
    fn movement_and_rotation_apply_once_to_selected_children_and_undo_in_one_step() {
        let mut s = start(
            "pcb",
            &json!([
                {"type":"footprint","id":"f","name":"U1","x":1,"y":2},
                {"type":"pad","id":"pad","parent":"f","x":4,"y":8,"rotation":30},
                {"type":"track","id":"arc","x":1,"y":2,"mid_x":5,"mid_y":3,"x2":8,"y2":2},
                {"type":"outline","id":"edge","x":0,"y":0,"w":12,"h":4,"points":[[-6,-2],[6,-2],[6,2],[-6,2]]}
            ]),
        );
        let original = data(&mut s);
        let mut p = json!({"ids":["pad","f","arc","edge"],"dx":10,"dy":-20,
            "preview":true,"expected_revision":original["revision"]});
        let trial = request(&mut s, "object.move", &p).unwrap();
        assert_eq!(trial["changes"].as_array().unwrap().len(), 4);
        assert_eq!(original, data(&mut s));
        p["preview"] = json!(false);
        request(&mut s, "object.move", &p).unwrap();
        let moved = data(&mut s);
        assert_eq!(moved["data"]["objects"][1]["x"], 14);
        assert_eq!(moved["data"]["objects"][2]["mid_y"], -17);
        assert_eq!(moved["data"]["objects"][3]["points"][0], json!([4, -22]));
        assert!(request(&mut s, "object.move", &p).is_err());
        assert_eq!(moved, data(&mut s));
        request(&mut s, "object.rotate", &json!({"ids":p["ids"]})).unwrap();
        let next = data(&mut s);
        let rotated = &next["data"]["objects"];
        assert_eq!(rotated[1]["x"], 5);
        assert_eq!(rotated[1]["y"], -15);
        assert_eq!(rotated[1]["rotation"], 120);
        assert_eq!(rotated[2]["mid_x"], 10);
        assert_eq!(rotated[2]["mid_y"], -14);
        assert_eq!(rotated[2]["x2"], 11);
        assert_eq!(rotated[2]["y2"], -11);
        assert_eq!(rotated[3]["points"][0], json!([12, -26]));
        assert_eq!(rotated[3]["w"], 4);
        s.request("document.undo", json!({})).unwrap();
        assert_eq!(data(&mut s)["data"], moved["data"]);
        s.request("document.undo", json!({})).unwrap();
        assert_eq!(data(&mut s)["data"], original["data"]);
    }

    #[test]
    fn distribute_rounds_half_nm_towards_positive_and_alignment_keeps_segments_intact() {
        let mut s = start(
            "schlib",
            &json!([
                {"type":"pin","id":"a","x":1,"y":4,"x2":5,"y2":2},
                {"type":"pin","id":"b","x":-8,"y":10,"x2":-4,"y2":10},
                {"type":"pin","id":"c","x":-2,"y":6,"x2":2,"y2":6}
            ]),
        );
        request(
            &mut s,
            "object.distribute",
            &json!({"ids":["b","a","c"],"axis":"x"}),
        )
        .unwrap();
        request(
            &mut s,
            "object.align",
            &json!({"ids":["a","c","b"],"axis":"y","anchor_id":"b"}),
        )
        .unwrap();
        let doc = data(&mut s);
        let xs = &doc["data"]["objects"];
        assert_eq!(xs[2]["x"], -3);
        assert_eq!(xs[2]["x2"], 1);
        assert_eq!(xs[2]["y"], 10);
        assert_eq!(xs[0]["y2"], 8);
        assert_eq!(xs[0]["x"], 1);
    }

    #[test]
    fn invalid_layout_is_atomic_even_when_a_descendant_is_locked() {
        let mut s = start(
            "pcb",
            &json!([
                {"type":"footprint","id":"f","name":"U1","x":1,"y":2},
                {"type":"pad","id":"pad","parent":"f","x":4,"y":8,"locked":true},
                {"type":"track","id":"t","x":1,"y":2,"x2":5,"y2":5}
            ]),
        );
        let initial = data(&mut s);
        for (method, p) in [
            ("object.move", json!({"ids":["t","f"],"dx":2,"dy":7})),
            ("object.move", json!({"ids":["t","t"],"dx":1,"dy":0})),
            ("object.move", json!({"ids":["t"],"dx":i64::MAX,"dy":7})),
            ("object.move", json!({"ids":["t"],"dx":1.5,"dy":7})),
            ("object.rotate", json!({"ids":["t"],"degrees":45})),
            ("object.rotate", json!({"ids":["t"],"preview":"true"})),
            ("object.align", json!({"ids":["t","ghost"],"axis":"y"})),
            ("object.distribute", json!({"ids":["t"],"axis":"x"})),
        ] {
            assert!(request(&mut s, method, &p).is_err(), "{method}: {p}");
        }
        assert_eq!(initial, data(&mut s));
    }

    #[test]
    fn array_previews_numbering_and_rejects_duplicate_or_excessive_grids() {
        let mut s = start(
            "pcblib",
            &json!([{"id":"p","type":"pad","x":0,"y":0,"number":4}]),
        );
        let original = data(&mut s);
        let mut p =
            json!({"rows":2,"columns":2,"x":100,"y":200,"order":"serpentine","preview":true});
        let trial = request(&mut s, "object.pad_array", &p).unwrap();
        assert_eq!(trial["changes"].as_array().unwrap().len(), 4);
        assert_eq!(original, data(&mut s));
        p["preview"] = json!(false);
        request(&mut s, "object.pad_array", &p).unwrap();
        let now = data(&mut s);
        let xs = &now["data"]["objects"];
        assert_eq!(xs[1]["number"], "5");
        assert_eq!(xs[3]["x"], 5_400_100);
        assert_eq!(xs[3]["y"], -1_269_800);
        assert_eq!(xs[4]["number"], "8");
        assert_eq!(xs[4]["y"], 200);
        for bad in [
            json!({"rows":1,"columns":8,"first":3}),
            json!({"rows":2,"columns":1,"pitch_y":0}),
            json!({"rows":u32::MAX,"columns":2}),
            json!({"rows":1,"columns":1025}),
            json!({"rows":1,"columns":1,"layer":"F.Mask"}),
        ] {
            assert!(request(&mut s, "object.pad_array", &bad).is_err());
        }
        assert_eq!(data(&mut s), now);
        s.request("document.undo", json!({})).unwrap();
        assert_eq!(data(&mut s)["data"], original["data"]);
    }
}
