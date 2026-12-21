//! Read-only copper connectivity and deterministic minimum spanning airwires.
use super::{Document, geometry};
mod nearest;
use nearest::{Connection, Index};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use uuid::Uuid;

type Point = [i64; 2];

struct Node {
    shape: Value,
    object_id: String,
    selectable: bool,
    part: usize,
    layer: String,
    anchors: Vec<Point>,
    plated: bool,
}

struct Islands(Vec<usize>);
impl Islands {
    fn new(len: usize) -> Self {
        Self((0..len).collect())
    }
    fn root(&mut self, mut at: usize) -> usize {
        while self.0[at] != at {
            self.0[at] = self.0[self.0[at]];
            at = self.0[at];
        }
        at
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[b.max(a)] = a.min(b);
    }
}

/// A component index per shape, with no electrical bridges. Unsupported
/// geometry remains isolated so a caller cannot infer an unproven contact.
pub(super) fn contact_groups(shapes: &[Value]) -> Vec<usize> {
    let mut islands = Islands::new(shapes.len());
    for (a, b) in geometry::connectivity_contacts(shapes, &[]).0 {
        islands.join(a, b);
    }
    (0..shapes.len()).map(|i| islands.root(i)).collect()
}

fn point(o: &Value, x: &str, y: &str) -> Option<Point> {
    Some([o[x].as_i64()?, o[y].as_i64()?])
}
fn coordinate(p: &Value) -> Option<Point> {
    Some([p[0].as_i64()?, p[1].as_i64()?])
}
pub(super) fn copper_layers(data: &Value) -> Vec<String> {
    let mut layers = Vec::new();
    for layer in data["layers"].as_array().into_iter().flatten() {
        if let Some(name) = layer.as_str().or_else(|| layer["name"].as_str()) {
            if geometry::layer_name(name).ends_with(".Cu") {
                layers.push(name.to_owned());
            }
        }
    }
    if data["imported_kicad"] == true {
        layers.sort_by_key(|s| super::stackup::ordinal(s));
    }
    if layers.is_empty() {
        layers = vec!["Top Layer".into(), "Bottom Layer".into()];
    }
    layers
}
fn actual_layer(name: &str, copper: &[String]) -> Option<String> {
    copper
        .iter()
        .find(|layer| geometry::layer_name(layer) == geometry::layer_name(name))
        .cloned()
}
pub(super) fn active_layers(o: &Value, copper: &[String], plated: bool) -> Vec<String> {
    if o["type"] == "via" {
        return super::stackup::span(o, copper)
            .map(|(a, b)| copper[a..=b].to_vec())
            .unwrap_or_default();
    }
    let mut names = Vec::new();
    if let Some(declared) = o["layers"].as_array() {
        for name in declared.iter().filter_map(Value::as_str) {
            if name == "*.Cu" {
                names.extend_from_slice(copper);
            } else if name == "F&B.Cu" {
                names.extend(
                    copper
                        .iter()
                        .filter(|l| matches!(geometry::layer_name(l), "F.Cu" | "B.Cu"))
                        .cloned(),
                );
            } else if let Some(name) = actual_layer(name, copper) {
                names.push(name);
            }
        }
    } else if plated {
        if let (Some(from), Some(to)) = (o["layer"].as_str(), o["end_layer"].as_str()) {
            let begin = copper
                .iter()
                .position(|name| geometry::layer_name(name) == geometry::layer_name(from));
            let end = copper
                .iter()
                .position(|name| geometry::layer_name(name) == geometry::layer_name(to));
            if let (Some(begin), Some(end)) = (begin, end) {
                names.extend_from_slice(&copper[begin.min(end)..=begin.max(end)]);
            }
        } else {
            names.extend_from_slice(copper);
        }
    } else if let Some(name) = actual_layer(o["layer"].as_str().unwrap_or("Top Layer"), copper) {
        names.push(name);
    }
    names.sort_by_key(|name| super::stackup::ordinal(name));
    names.dedup();
    names
}
fn anchors(o: &Value) -> Vec<Point> {
    let mut points = Vec::new();
    for (x, y) in [("x", "y"), ("x2", "y2")] {
        if let Some(point) = point(o, x, y) {
            points.push(point);
        }
    }
    if o["type"] == "track" {
        for p in o["pts"].as_array().into_iter().flatten() {
            if let Some(point) = coordinate(p) {
                points.push(point);
            }
        }
    }
    points.sort_unstable();
    points.dedup();
    points
}

fn filled_zone_nodes(
    object: &Value,
    id: &str,
    polys: &[Value],
    copper: &[String],
    nodes: &mut Vec<Node>,
    limitations: &mut BTreeSet<String>,
) {
    let Some(layer) = object["layer"]
        .as_str()
        .and_then(|l| actual_layer(l, copper))
    else {
        limitations.insert(format!("铜区 {id} 缺少有效层"));
        return;
    };
    for poly in polys {
        let anchors: Vec<_> = poly
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(coordinate)
            .collect();
        if anchors.len() < 3 {
            limitations.insert(format!("铜区 {id} 包含无效轮廓"));
            continue;
        }
        let shape = json!({"id":id,"type":"zone","x":anchors[0][0],"y":anchors[0][1],"net":object["net"],"layers":[layer],"points":poly});
        nodes.push(Node {
            shape,
            object_id: id.into(),
            selectable: true,
            part: 0,
            layer: layer.clone(),
            anchors,
            plated: false,
        });
    }
}

// Intentional open pins remain physical copper for clearance and short
// checks. Only their absence from the logical connectivity graph is expected.
fn intentional_open(o: &Value) -> bool {
    o["type"] == "pad"
        && (o["intentional_nc"] == true
            || o["mount"] == "np_thru_hole"
                && o["plated"] != true
                && o["drill"].as_i64().is_some_and(|d| d > 0)
            || o["plated"] == false && o["layers"].as_array().is_some_and(Vec::is_empty))
}

fn nodes(data: &Value, limitations: &mut BTreeSet<String>) -> Vec<Node> {
    let mut nodes = filtered_nodes(data, limitations, None);
    nodes.sort_by(|a, b| {
        (&a.object_id, &a.layer, &a.anchors).cmp(&(&b.object_id, &b.layer, &b.anchors))
    });
    nodes
}

fn filtered_nodes(
    data: &Value,
    limitations: &mut BTreeSet<String>,
    nets: Option<&HashSet<&str>>,
) -> Vec<Node> {
    let copper = copper_layers(data);
    let mut nodes = Vec::new();
    for object in data["objects"].as_array().into_iter().flatten() {
        let kind = object["type"].as_str().unwrap_or("");
        if !matches!(kind, "track" | "pad" | "via" | "zone")
            || nets.is_some_and(|ns| !ns.contains(object["net"].as_str().unwrap_or("")))
        {
            continue;
        }
        if object["net"].as_str().is_none_or(str::is_empty) {
            if !intentional_open(object) {
                limitations.insert("未分配网络的铜图元不参与网络连通性计算".into());
            }
            continue;
        }
        let Some(id) = object["id"].as_str() else {
            limitations.insert("铜图元缺少稳定的对象 ID".into());
            continue;
        };
        if object.get("mid_x").is_some() {
            limitations.insert("圆弧按当前离散铜轮廓计算，临界接触请用 KiCad DRC 确认".into());
        }
        if kind == "zone" && object["filled"] != true {
            limitations.insert("未填充的覆铜边界不参与连通性计算".into());
            continue;
        }
        if let Some(polys) = object["filled_polygons"]
            .as_array()
            .filter(|_| kind == "zone")
        {
            filled_zone_nodes(object, id, polys, &copper, &mut nodes, limitations);
            continue;
        }
        let plated = kind == "via"
            || kind == "pad"
                && object["plated"]
                    .as_bool()
                    .unwrap_or_else(|| object["drill"].as_i64().unwrap_or(0) > 0);
        let anchors = anchors(object);
        if anchors.is_empty() {
            limitations.insert(format!("图元 {id} 缺少可定位的铜坐标"));
            continue;
        }
        let layers = active_layers(object, &copper, plated);
        let bare_hole = kind == "pad"
            && object["plated"] == false
            && object["layers"].as_array().is_some_and(Vec::is_empty);
        if layers.is_empty() && !bare_hole {
            limitations.insert(format!("图元 {id} 未指定有效的铜层"));
        }
        if object["contours"].as_array().is_some_and(Vec::is_empty) && !bare_hole {
            limitations.insert(format!("图元 {id} 包含空的铜轮廓"));
        }
        for layer in layers {
            // Custom pad primitives form a copper union, not an automatic
            // electrical bridge between disconnected shapes with the same ID.
            let contours = object["contours"].as_array().filter(|_| kind == "pad");
            for part in 0..contours.map_or(1, Vec::len) {
                let mut shape = object.clone();
                shape["layers"] = json!([layer]);
                let mut part_anchors = anchors.clone();
                if let Some(contours) = contours {
                    shape["contours"] = json!([contours[part]]);
                    if part > 0 {
                        part_anchors = contours[part]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(coordinate)
                            .collect();
                    }
                }
                if part_anchors.is_empty() {
                    limitations.insert(format!("图元 {id} 包含无效的铜轮廓"));
                    continue;
                }
                nodes.push(Node {
                    shape,
                    object_id: id.into(),
                    selectable: true,
                    part,
                    layer: layer.clone(),
                    anchors: part_anchors,
                    plated: plated && part == 0,
                });
            }
        }
    }
    zone_nodes(data, &copper, &mut nodes, limitations, nets);
    if data["unfilled_zone_count"].as_u64().unwrap_or(0) > 0 {
        limitations.insert("未填充的覆铜边界不参与连通性计算".into());
    }
    nodes
}

fn zone_nodes(
    data: &Value,
    copper: &[String],
    nodes: &mut Vec<Node>,
    limitations: &mut BTreeSet<String>,
    nets: Option<&HashSet<&str>>,
) {
    for (index, drawing) in data["drawing"].as_array().into_iter().flatten().enumerate() {
        if drawing["role"] != "zone" || drawing["fill"] != true {
            continue;
        }
        let Some(net) = drawing["net"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        if nets.is_some_and(|ns| !ns.contains(net)) {
            continue;
        }
        let Some(layer) = drawing["layer"]
            .as_str()
            .and_then(|name| actual_layer(name, copper))
        else {
            continue;
        };
        let Some(points) = drawing["pts"].as_array() else {
            limitations.insert("覆铜填充缺少可验证的轮廓".into());
            continue;
        };
        let anchors: Vec<_> = points.iter().filter_map(coordinate).collect();
        if anchors.len() != points.len() || anchors.len() < 3 {
            limitations.insert("覆铜填充包含无效的纳米坐标".into());
            continue;
        }
        let id = drawing["owner"]
            .as_str()
            .map_or_else(|| format!("zone-fill-{index}"), str::to_owned);
        let shape = json!({"id":id,"type":"pad","x":anchors[0][0],"y":anchors[0][1],"net":net,"layers":[layer],"contours":[points]});
        nodes.push(Node {
            shape,
            object_id: id,
            selectable: false,
            part: 0,
            layer,
            anchors,
            plated: false,
        });
    }
}

// A shared vertex proves exact contact. Seed those unions before testing
// edges/interiors, which are still required for partial edges and overlaps.
fn bridge_vertices<K: Eq + std::hash::Hash>(
    vertices: impl Iterator<Item = (usize, K)>,
    bridges: &mut Vec<(usize, usize)>,
) {
    let mut first = HashMap::new();
    for (idx, key) in vertices {
        if let Some(other) = first.insert(key, idx) {
            if other != idx {
                bridges.push((idx, other));
            }
        }
    }
}

/// Keep entire connected triangle meshes, never only triangles under a pad.
/// All contacts are on this single layer and net. Zones are not anchors.
pub(super) fn prune_islands(
    polys: &mut Vec<Value>,
    all: &[Value],
    copper: &[String],
    layer: &str,
    net: &str,
) -> Result<usize, String> {
    let mut bridges = Vec::new();
    let vertices = polys.iter().enumerate().flat_map(|(i, poly)| {
        poly.as_array()
            .into_iter()
            .flatten()
            .filter_map(coordinate)
            .map(move |v| (i, v))
    });
    bridge_vertices(vertices, &mut bridges);
    let mut shapes: Vec<Value> = polys
        .iter_mut()
        .map(|poly| {
            let mut triangle =
                json!({"type":"zone","x":poly[0][0],"y":poly[0][1],"net":net,"layer":layer});
            triangle["points"] = poly.take();
            triangle
        })
        .collect();
    for item in all
        .iter()
        .filter(|o| o["net"] == net && matches!(o["type"].as_str(), Some("via" | "pad" | "track")))
    {
        if item["mount"] == "np_thru_hole" {
            continue;
        }
        let plated = item["type"] == "via"
            || item["type"] == "pad"
                && item["plated"]
                    .as_bool()
                    .unwrap_or_else(|| item["drill"].as_i64().unwrap_or_default() > 0);
        if active_layers(item, copper, plated)
            .iter()
            .any(|name| geometry::layer_name(name) == layer)
        {
            let mut anchor = item.clone();
            anchor["layers"] = json!([layer]);
            shapes.push(anchor);
        }
    }
    let (contacts, unknown) = geometry::connectivity_contacts(&shapes, &bridges);
    if !unknown.is_empty() {
        return Err("同网铜几何无法精确验证，未移除孤岛".into());
    }
    let mut islands = Islands::new(shapes.len());
    for (a, b) in contacts {
        islands.join(a, b);
    }
    let anchored: HashSet<_> = (polys.len()..shapes.len())
        .map(|i| islands.root(i))
        .collect();
    let mut removed = HashSet::new();
    let count = polys.len();
    polys.clear();
    for (i, mut shape) in shapes.into_iter().take(count).enumerate() {
        let island = islands.root(i);
        if anchored.contains(&island) {
            polys.push(shape["points"].take());
        } else {
            removed.insert(island);
        }
    }
    Ok(removed.len())
}

fn airwire(net: &str, connection: &Connection, nodes: &[Node]) -> Value {
    let (from, to) = (&nodes[connection.from], &nodes[connection.to]);
    let mut layers = vec![from.layer.clone(), to.layer.clone()];
    layers.sort_by_key(|name| super::stackup::ordinal(name));
    layers.dedup();
    let mut ids = Vec::new();
    for node in [from, to] {
        if node.selectable && !ids.contains(&node.object_id) {
            ids.push(node.object_id.clone());
        }
    }
    let seed = format!(
        "{net}/{}/{}/{:?}/{}/{}/{:?}",
        from.object_id, from.layer, connection.a, to.object_id, to.layer, connection.b
    );
    json!({"id":Uuid::new_v5(&Uuid::NAMESPACE_OID,seed.as_bytes()),"net":net,
        "from":{"object_id":from.object_id,"x":connection.a[0],"y":connection.a[1],"layer":from.layer},
        "to":{"object_id":to.object_id,"x":connection.b[0],"y":connection.b[1],"layer":to.layer},
        "object_ids":ids,"locations_nm":[connection.a,connection.b],"layers":layers})
}

// Compute the physical contact graph once, without constructing airwires.
// Move shapes out of the transient nodes rather than cloning large polygons.
fn components(nodes: &mut [Node]) -> (Islands, Vec<Value>, Vec<usize>) {
    let mut plated = BTreeMap::new();
    let mut bridges = Vec::new();
    for (index, node) in nodes.iter().enumerate().filter(|(_, n)| n.plated) {
        if let Some(&other) = plated.get(&node.object_id) {
            bridges.push((index, other));
        } else {
            plated.insert(&node.object_id, index);
        }
    }
    let zone_vertices = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.shape["type"] == "zone")
        .flat_map(|(i, n)| {
            n.anchors
                .iter()
                .map(move |&v| (i, (n.layer.as_str(), n.shape["net"].as_str(), v)))
        });
    bridge_vertices(zone_vertices, &mut bridges);
    let shapes = nodes
        .iter_mut()
        .map(|n| std::mem::take(&mut n.shape))
        .collect::<Vec<_>>();
    let (contacts, unknown) = geometry::connectivity_contacts(&shapes, &bridges);
    let mut islands = Islands::new(nodes.len());
    for (a, b) in contacts {
        islands.join(a, b);
    }
    (islands, shapes, unknown)
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Terminal {
    id: String,
    layer: String,
    part: usize,
}

fn terminal_groups(
    data: &Value,
    nets: &HashSet<&str>,
) -> Result<BTreeMap<Terminal, usize>, String> {
    let mut nodes = filtered_nodes(data, &mut BTreeSet::new(), Some(nets));
    let (mut islands, shapes, unknown) = components(&mut nodes);
    if let Some(&index) = unknown.first() {
        return Err(format!(
            "图元 {} 的铜几何无法验证，不能确认原有连接",
            nodes[index].object_id
        ));
    }
    let mut groups = BTreeMap::new();
    for (i, node) in nodes.into_iter().enumerate() {
        if !node.selectable || shapes[i]["type"] == "zone" {
            continue;
        }
        let key = Terminal {
            id: node.object_id,
            layer: geometry::layer_name(&node.layer).to_owned(),
            part: node.part,
        };
        groups.insert(key, islands.root(i));
    }
    Ok(groups)
}

/// Active islands by copper object and physical layer for the planner.
/// Do not treat independent contours of a custom pad as one landing site.
pub(super) fn routing_groups(
    data: &Value,
    net: &str,
) -> Result<HashMap<String, Vec<Option<usize>>>, String> {
    let mut groups = HashMap::new();
    let layers = super::stackup::names(data);
    for (terminal, group) in terminal_groups(data, &HashSet::from([net]))? {
        let plane =
            super::stackup::index(&terminal.layer, &layers).ok_or("端点引用未启用的铜层")?;
        let entry = groups
            .entry(terminal.id)
            .or_insert_with(|| vec![None; layers.len()]);
        if terminal.part == 0 {
            entry[plane] = Some(group);
        } else if entry[plane] != Some(group) {
            entry[plane] = None;
        }
    }
    Ok(groups)
}

/// Existing copper can merge into a larger island, but a connection must never
/// be traded for an unrelated connection on the same net. A filled zone can
/// connect terminals even though none of its triangles have stable identities.
pub(in crate::design) fn preserves_connections(
    before: &Value,
    after: &Value,
) -> Result<(), String> {
    let current: HashMap<_, _> = after["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| Some((o["id"].as_str()?, o)))
        .collect();
    let mut affected = HashSet::new();
    let layers_or_fills =
        before["layers"] != after["layers"] || before["drawing"] != after["drawing"];
    for old in before["objects"].as_array().into_iter().flatten() {
        if !matches!(old["type"].as_str(), Some("track" | "pad" | "via" | "zone")) {
            continue;
        }
        let Some(net) = old["net"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let id = old["id"].as_str().ok_or("铜图元缺少稳定的对象 ID")?;
        let new = current.get(id).copied();
        // A drag can collapse a collinear link to zero length. Its surviving
        // neighbours, not a deleted link, are the terminals to compare.
        if old["type"] != "zone" && new.is_some_and(|n| n["net"] != net) {
            return Err(format!("图元 {id} 的原有网络 {net} 被更改"));
        }
        if layers_or_fills || new != Some(old) {
            affected.insert(net);
        }
    }
    // Pure additions cannot split copper unless a pour was re-filled. In that
    // case the changed zone has already contributed its net to `affected`.
    if affected.is_empty() {
        return Ok(());
    }
    let prior = terminal_groups(before, &affected)?;
    let next = terminal_groups(after, &affected)?;
    let mut owners = HashMap::new();
    for (terminal, group) in &prior {
        let Some(obj) = current.get(terminal.id.as_str()) else {
            continue;
        };
        let new = next.get(terminal).ok_or_else(|| {
            format!(
                "图元 {} 在 {} 上的原有连接无法确认",
                terminal.id, terminal.layer
            )
        })?;
        let (expected, first) = owners.entry(group).or_insert((new, terminal));
        if *expected != new {
            return Err(format!(
                "网络 {} 的原有连接将断开（{}、{}）",
                obj["net"].as_str().unwrap_or_default(),
                first.id,
                terminal.id
            ));
        }
    }
    Ok(())
}

// Use the DRC contact graph, including actual plated spans. A via or track
// floating together with a mesh is not enough to ground the mesh.
#[derive(Debug, Default)]
pub(super) struct PourContacts {
    pub floating_by_zone: HashMap<String, BTreeSet<usize>>,
    pub anchored_vias: HashSet<String>,
}

impl PourContacts {
    fn record(&mut self, component: usize, indices: &[usize], shapes: &[Value]) {
        let anchored = indices.iter().any(|&i| {
            let o = &shapes[i];
            o["type"] == "pad" && o["id"].is_string() && !intentional_open(o)
        });
        for &i in indices {
            let o = &shapes[i];
            if anchored && o["type"] == "via" {
                self.anchored_vias
                    .insert(o["id"].as_str().unwrap().to_owned());
            } else if !anchored && o["type"] == "zone" {
                let id = o["id"].as_str().unwrap();
                if let Some(ids) = self.floating_by_zone.get_mut(id) {
                    ids.insert(component);
                } else {
                    self.floating_by_zone
                        .insert(id.to_owned(), BTreeSet::from([component]));
                }
            }
        }
    }
}

pub(super) fn inspect(data: &Value) -> Value {
    inspect_with_pours(data, None)
}

pub(super) fn inspect_with_pours(data: &Value, mut pours: Option<&mut PourContacts>) -> Value {
    let mut limitations = BTreeSet::new();
    let mut nodes = nodes(data, &mut limitations);
    let (mut islands, shapes, unknown) = components(&mut nodes);
    for index in unknown {
        limitations.insert(format!(
            "图元 {} 的铜几何无法精确验证",
            nodes[index].object_id
        ));
    }
    let mut networks: BTreeMap<&str, BTreeMap<usize, Vec<usize>>> = BTreeMap::new();
    for (index, shape) in shapes.iter().enumerate() {
        networks
            .entry(shape["net"].as_str().unwrap_or(""))
            .or_default()
            .entry(islands.root(index))
            .or_default()
            .push(index);
    }
    let mut nets = Vec::new();
    let mut airwires = Vec::new();
    for (net, components) in networks {
        if let Some(pours) = &mut pours {
            for (&component, indices) in &components {
                pours.record(component, indices, &shapes);
            }
        }
        let groups: Vec<_> = components.into_values().collect();
        nets.push(json!({"name":net,"component_count":groups.len(),"unconnected_count":groups.len().saturating_sub(1)}));
        if groups.len() < 2 {
            continue;
        }
        // Prim computes the minimum spanning tree without storing all O(n²)
        // island edges. Ties use stable object/layer/coordinate ordering.
        let indexes: Vec<_> = groups.iter().map(|g| Index::new(&nodes, g)).collect();
        let mut used = vec![false; groups.len()];
        let mut best: Vec<Option<Connection>> = vec![None; groups.len()];
        let mut current = 0;
        for _ in 1..groups.len() {
            used[current] = true;
            for candidate in 0..groups.len() {
                if used[candidate] {
                    continue;
                }
                let edge = indexes[current].nearest(&indexes[candidate]);
                if best[candidate]
                    .as_ref()
                    .is_none_or(|prior| edge.key() < prior.key())
                {
                    best[candidate] = Some(edge);
                }
            }
            let next = (0..groups.len())
                .filter(|&i| !used[i])
                .min_by(|&a, &b| {
                    best[a]
                        .as_ref()
                        .unwrap()
                        .key()
                        .cmp(&best[b].as_ref().unwrap().key())
                })
                .expect("remaining copper island");
            airwires.push(airwire(net, best[next].as_ref().unwrap(), &nodes));
            current = next;
        }
    }
    json!({"unconnected_count":airwires.len(),"nets":nets,"airwires":airwires,
        "complete":limitations.is_empty(),"fully_connected":airwires.is_empty() && limitations.is_empty(),"limitations":limitations})
}

pub(super) fn request(d: &Document) -> Result<Value, String> {
    if d.file.kind != "pcb" {
        return Err("网络连通性查询需要 PCB 文档".into());
    }
    let mut report = inspect(&d.file.data);
    report["document_id"] = json!(d.id);
    report["revision"] = json!(d.file.revision);
    if d.file.data["imported_kicad"] == true
        && d.dirty()
        && d.file.data["drawing"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|shape| shape["role"] == "zone")
    {
        report["limitations"].as_array_mut().unwrap().push(json!(
            "已编辑板子的覆铜使用保存的填充缓存，请运行 KiCad DRC 确认"
        ));
        report["complete"] = json!(false);
        report["fully_connected"] = json!(false);
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
