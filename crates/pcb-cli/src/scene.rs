//! Read a document snapshot without touching the session, live selection or camera.
mod geometry;
mod image;
mod symbols;

use geometry::Bounds;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

type Result<T> = std::result::Result<T, String>;

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn kind(o: &Value) -> &str {
    o["type"].as_str().unwrap_or_default()
}

fn layer(name: &str) -> &str {
    match name {
        "Top" | "Top Layer" | "top_copper" => "F.Cu",
        "Bottom" | "Bottom Layer" | "bottom_copper" => "B.Cu",
        "Top Overlay" | "Top Silkscreen" => "F.SilkS",
        "Bottom Overlay" | "Bottom Silkscreen" => "B.SilkS",
        "Board Outline" => "Edge.Cuts",
        "Mechanical 1" => "F.Fab",
        name => name,
    }
}

fn object_layer(o: &Value) -> &str {
    layer(o["layer"].as_str().unwrap_or_else(|| match kind(o) {
        "outline" => "Edge.Cuts",
        "silk" => "F.SilkS",
        "pad" | "via" | "track" | "zone" | "footprint" | "keepout" => "F.Cu",
        _ => "",
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    document_id: Option<String>,
    expected_revision: Option<u64>,
    layers: Option<Vec<String>>,
    types: Option<Vec<String>>,
    object_ids: Option<HashSet<String>>,
    net: Option<String>,
    #[serde(default)]
    include_hidden: bool,
    bounds_nm: Option<[i64; 4]>,
    x: Option<i64>,
    y: Option<i64>,
    tolerance_nm: Option<u64>,
    mode: Option<String>,
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
    path: Option<std::path::PathBuf>,
    #[serde(default)]
    overwrite: bool,
    width: Option<u32>,
    height: Option<u32>,
    padding_px: Option<u32>,
    theme: Option<String>,
    #[serde(default)]
    mirrored: bool,
    highlight_net: Option<String>,
    #[serde(default)]
    highlight_ids: HashSet<String>,
    labels: Option<bool>,
}

struct Filter<'a> {
    options: &'a Options,
    copper: Vec<String>,
    hidden: HashSet<&'a str>,
    names: HashMap<&'a str, &'a str>,
}

impl<'a> Filter<'a> {
    fn new(doc: &'a Value, options: &'a Options) -> Self {
        let data = &doc["data"];
        let hidden = items(&data["layers"])
            .iter()
            .filter(|l| l["visible"] == false)
            .filter_map(|l| l["name"].as_str().map(layer))
            .collect();
        let names =
            if doc["kind"] == "sch" && (options.net.is_some() || options.highlight_net.is_some()) {
                symbols::wire_names(items(&data["objects"]))
            } else {
                HashMap::new()
            };
        Self {
            options,
            copper: pcb_session::design::stackup::names(data),
            hidden,
            names,
        }
    }

    fn net(&self, o: &'a Value) -> Option<&'a str> {
        o["net"].as_str().filter(|n| !n.is_empty()).or_else(|| {
            if matches!(kind(o), "power" | "net_label" | "port") {
                o["name"].as_str()
            } else {
                self.names.get(o["id"].as_str()?).copied()
            }
        })
    }

    fn visible(&self, name: &str) -> bool {
        let name = layer(name);
        self.options.layers.as_ref().map_or_else(
            || self.options.include_hidden || !self.hidden.contains(name),
            |names| names.iter().any(|n| layer(n) == name),
        )
    }

    fn accepts(&self, o: &Value, net: Option<&str>) -> bool {
        let p = self.options;
        (p.include_hidden || o["hidden"] != true)
            && p.object_ids
                .as_ref()
                .is_none_or(|ids| ids.contains(o["id"].as_str().unwrap_or_default()))
            && p.types
                .as_ref()
                .is_none_or(|types| types.iter().any(|t| t == kind(o)))
            && p.net.as_deref().is_none_or(|name| Some(name) == net)
    }

    fn accepts_layers(&self, o: &Value) -> bool {
        let explicit = items(&o["layers"]);
        if kind(o) == "via" || explicit.iter().any(|l| l == "*.Cu") {
            return pcb_session::design::stackup::span(o, &self.copper)
                .is_some_and(|(a, b)| self.copper[a..=b].iter().any(|l| self.visible(l)));
        }
        if !explicit.is_empty() {
            return explicit
                .iter()
                .filter_map(Value::as_str)
                .any(|name| self.visible(name));
        }
        if kind(o) == "pad" && (o["drill"].as_i64().unwrap_or_default() > 0 || o["plated"] == true)
        {
            return self.copper.iter().any(|l| self.visible(l));
        }
        self.visible(object_layer(o))
    }
}

// Distance breaks ties first. Prefer a small terminal to a trace through its
// centre, and a trace to a larger area or component underneath.
fn priority(o: &Value) -> u8 {
    match kind(o) {
        "pad" | "via" | "junction" | "pin" => 0,
        "track" | "wire" | "bus" => 1,
        "footprint" | "component" | "body" => 3,
        "zone" | "keepout" | "outline" => 4,
        _ => 2,
    }
}

fn copy_properties(o: &Value, row: &mut Value) {
    for key in [
        "name",
        "number",
        "x",
        "y",
        "x2",
        "y2",
        "mid_x",
        "mid_y",
        "w",
        "h",
        "rotation",
        "diameter",
        "drill",
        "layer",
        "layers",
        "end_layer",
        "via_type",
        "width",
        "parent",
        "locked",
    ] {
        if let Some(v) = o.get(key) {
            row[key] = v.clone();
        }
    }
}

fn query(doc: &Value, filter: &Filter, pick: bool, bounds: Option<Bounds>) -> Result<Value> {
    let p = filter.options;
    let point = if pick {
        if bounds.is_some() || p.mode.is_some() {
            return Err("query.pick takes x and y, not bounds_nm or mode".into());
        }
        Some([
            p.x.ok_or("missing x")? as f64,
            p.y.ok_or("missing y")? as f64,
        ])
    } else {
        if p.x.is_some() || p.y.is_some() || p.tolerance_nm.is_some() {
            return Err("query.region takes bounds_nm, not x, y or tolerance_nm".into());
        }
        None
    };
    let contains = match p.mode.as_deref().unwrap_or("intersects") {
        "intersects" => false,
        "contains" => true,
        _ => return Err("mode must be intersects or contains".into()),
    };
    let tolerance = p.tolerance_nm.unwrap_or(100_000) as f64;
    let limit = p.limit.unwrap_or(50);
    if !(1..=500).contains(&limit) {
        return Err("limit must be 1..500".into());
    }
    let mut hits = Vec::new();
    let board = matches!(doc["kind"].as_str(), Some("pcb" | "pcblib"));
    for o in items(&doc["data"]["objects"]) {
        let net = filter.net(o);
        if !filter.accepts(o, net) || !filter.accepts_layers(o) {
            continue;
        }
        let paths = geometry::object(o, board, false)?;
        let Some(extent) = Bounds::of(&paths) else {
            continue;
        };
        let distance = if let Some(at) = point {
            if extent.distance(at) > tolerance {
                continue;
            }
            let d = paths
                .iter()
                .map(|s| s.distance(at))
                .fold(f64::INFINITY, f64::min);
            if d > tolerance {
                continue;
            }
            d
        } else {
            if let Some(r) = bounds {
                let hit = if contains {
                    r.contains(extent)
                } else {
                    r.overlaps(extent) && paths.iter().any(|s| s.intersects(r))
                };
                if !hit {
                    continue;
                }
            }
            0.
        };
        hits.push((distance, o, net, extent));
    }
    if pick {
        hits.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| priority(a.1).cmp(&priority(b.1)))
        });
    }
    let mut objects = Vec::new();
    let mut ids = Vec::new();
    for &(d, o, net, extent) in hits.iter().skip(p.offset).take(limit) {
        let mut row = json!({"id":o["id"], "type":o["type"], "bounds_nm":extent.nm()});
        copy_properties(o, &mut row);
        if let Some(n) = net {
            row["net"] = json!(n);
        }
        if pick {
            row["distance_nm"] = json!(d.round() as u64);
        }
        ids.push(&o["id"]);
        objects.push(row);
    }
    Ok(
        json!({"objects":objects,"object_ids":ids,"total":hits.len(),"offset":p.offset,"limit":limit}),
    )
}

pub fn request(method: &str, doc: &Value, params: &Value) -> Result<Value> {
    let p = Options::deserialize(params).map_err(|e| e.to_string())?;
    let incompatible: &[&str] = match method {
        "render.2d" => &["x", "y", "tolerance_nm", "mode", "offset", "limit"],
        _ => &[
            "path",
            "overwrite",
            "width",
            "height",
            "padding_px",
            "theme",
            "mirrored",
            "highlight_net",
            "highlight_ids",
            "labels",
        ],
    };
    if let Some(field) = incompatible.iter().find(|k| params.get(**k).is_some()) {
        return Err(format!("{method} does not accept {field}"));
    }
    if p.document_id.as_ref().is_some_and(|id| doc["id"] != *id)
        || p.expected_revision
            .is_some_and(|rev| doc["revision"] != rev)
    {
        return Err("document or revision mismatch".into());
    }
    if !matches!(
        doc["kind"].as_str(),
        Some("pcb" | "pcblib" | "sch" | "schlib")
    ) || !doc["data"]["objects"].is_array()
    {
        return Err("expected a PCB, schematic, symbol or footprint document".into());
    }
    let bounds = p.bounds_nm.map(Bounds::from_nm).transpose()?;
    let filter = Filter::new(doc, &p);
    let mut response = match method {
        "query.pick" | "query.region" => query(doc, &filter, method == "query.pick", bounds)?,
        "render.2d" => image::render(doc, &filter, bounds)?,
        _ => return Err(format!("unknown scene method {method}")),
    };
    response["document_id"] = doc["id"].clone();
    response["revision"] = doc["revision"].clone();
    Ok(response)
}
