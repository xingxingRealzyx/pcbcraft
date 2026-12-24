//! Editor symbols and text. The same stroke font is used in both file types.
use super::geometry::{Pose, Pt, Role, Shape, at, end, number};
use super::{items, kind, object_layer};
use pcb_ir::{Angle, HAlign, Nm, Point, VAlign};
use pcb_render::font::Layout;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

fn text(o: &Value, key: &str) -> String {
    match &o[key] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

struct Caption<'a> {
    pose: &'a Pose,
    center: Pt,
    size: f64,
    align: HAlign,
}

impl<'a> Caption<'a> {
    fn new(pose: &'a Pose, center: Pt, size: f64) -> Self {
        Self {
            pose,
            center,
            size,
            align: HAlign::Center,
        }
    }
    fn write(&self, list: &mut Vec<Shape>, s: &str, mirrored: bool, width: f64) {
        if s.is_empty() {
            return;
        }
        let size = Nm(self.size.clamp(1., 10_000_000_000.) as i64);
        let layout = Layout {
            at: Point::default(),
            size: (size, size),
            rotation: Angle::ZERO,
            thickness: Nm(width.clamp(1., 10_000_000_000.) as i64),
            mirrored,
            h_align: self.align,
            v_align: VAlign::Center,
        };
        for stroke in layout.strokes(s) {
            let points = stroke
                .iter()
                .map(|p| {
                    self.pose.place([
                        self.center[0] + p.x.raw() as f64,
                        self.center[1] - p.y.raw() as f64,
                    ])
                })
                .collect::<Vec<_>>();
            list.push(Shape::path(points, width, false, false).role(Role::Label));
        }
    }
    fn label(&self, list: &mut Vec<Shape>, s: &str) {
        self.write(list, s, false, self.size * 0.12);
    }
}

pub(super) fn pin_labels(list: &mut Vec<Shape>, pin: &Value, pose: &Pose) {
    let [ax, ay] = at(pin);
    let [bx, by] = end(pin);
    let dx = if ax < bx { 230_000. } else { -230_000. };
    let mut name = Caption::new(pose, [bx + dx, by], 430_000.);
    name.align = if ax < bx { HAlign::Left } else { HAlign::Right };
    name.label(list, &text(pin, "name"));
    Caption::new(
        pose,
        [ax.midpoint(bx), ay.midpoint(by) + 350_000.],
        370_000.,
    )
    .label(list, &text(pin, "number"));
}

pub(super) fn pad_number(list: &mut Vec<Shape>, o: &Value, pose: &Pose, w: f64, h: f64) {
    let number = text(o, "number");
    let size = (h * 0.52)
        .min(w * 0.75 / number.chars().count().max(1) as f64)
        .min(600_000.);
    Caption::new(pose, [0., 0.], size).label(list, &number);
}

// Standard two-terminal symbols in the same local coordinates as EditorCanvas.
fn symbol(list: &mut Vec<Shape>, pose: &Pose, name: &str) -> bool {
    let mut line = |points: &[Pt]| {
        let path = points
            .iter()
            .map(|[x, y]| pose.place([x * 1e6, y * 1e6]))
            .collect::<Vec<_>>();
        list.push(Shape::path(path, 140_000., false, false));
    };
    match name {
        "resistor" => {
            line(&[
                [-2.54, 0.],
                [-2., 0.],
                [-2., 0.75],
                [2., 0.75],
                [2., -0.75],
                [-2., -0.75],
                [-2., 0.],
            ]);
            line(&[[2., 0.], [2.54, 0.]]);
        }
        "capacitor" | "crystal" => {
            let x = if name == "crystal" {
                line(&[
                    [-0.55, 1.4],
                    [0.55, 1.4],
                    [0.55, -1.4],
                    [-0.55, -1.4],
                    [-0.55, 1.4],
                ]);
                1.
            } else {
                0.38
            };
            for d in [-1., 1.] {
                line(&[[d * x, 1.25], [d * x, -1.25]]);
                line(&[[d * 2.54, 0.], [d * x, 0.]]);
            }
        }
        "diode" | "led" => {
            line(&[
                [-2.54, 0.],
                [-1., 0.],
                [-1., 1.1],
                [-1., -1.1],
                [1., 0.],
                [-1., 1.1],
            ]);
            line(&[[1., 1.1], [1., -1.1]]);
            line(&[[1., 0.], [2.54, 0.]]);
            if name == "led" {
                for x in [-0.6, 0.5] {
                    line(&[[x, 1.1], [x - 1., 2.1], [x - 0.4, 2.1]]);
                    line(&[[x - 1., 2.1], [x - 1., 1.5]]);
                }
            }
        }
        "switch" => {
            line(&[[-2.54, 0.], [-1.5, 0.], [1.3, 1.3]]);
            line(&[[1.5, 0.], [2.54, 0.]]);
        }
        _ => return false,
    }
    true
}

fn component(list: &mut Vec<Shape>, o: &Value, pose: &Pose, labels: bool) {
    let shifted;
    let (pose, w, h) = if let Some((offset, [w, h])) = pcb_session::design::footprint_body(o) {
        shifted = pose.shifted(offset.map(|n| n as f64));
        (&shifted, w as f64, h as f64)
    } else {
        (pose, number(o, "w", 4_000_000.), number(o, "h", 3_000_000.))
    };
    let pins = items(&o["pins"]);
    let icon = pins.len() == 2 && symbol(list, pose, o["symbol_kind"].as_str().unwrap_or_default());
    if !icon {
        let mut body = pose.land(w, h, 0.);
        body.radius = 65_000.;
        list.push(body.role(Role::Body));
    }
    for pin in pins {
        list.push(Shape::line(
            pose.place(at(pin)),
            pose.place(end(pin)),
            110_000.,
        ));
        list.push(Shape::dot(pose.place(at(pin)), 250_000.));
        if labels && !icon {
            pin_labels(list, pin, pose);
        }
    }
    if labels {
        Caption::new(pose, [0., h / 2. + 900_000.], 750_000.).label(list, &text(o, "name"));
        if kind(o) == "component" {
            Caption::new(pose, [0., -h / 2. - 900_000.], 670_000.).label(list, &text(o, "value"));
        }
    }
}

pub(super) fn draw(list: &mut Vec<Shape>, o: &Value, pose: &Pose, board: bool, labels: bool) {
    match kind(o) {
        "body" | "component" | "footprint" => component(list, o, pose, labels),
        "no_connect" => {
            for y in [-500_000., 500_000.] {
                list.push(Shape::line(
                    pose.place([-500_000., y]),
                    pose.place([500_000., -y]),
                    120_000.,
                ));
            }
        }
        "text" => {
            let size = number(
                o,
                "size",
                number(o, "height", if board { 1_000_000. } else { 1_850_000. }),
            );
            let mirror = o["mirrored"]
                .as_bool()
                .unwrap_or_else(|| object_layer(o).starts_with("B."));
            let mut caption = Caption::new(pose, [0., 0.], size);
            if !board {
                caption.align = HAlign::Left;
            }
            let width = number(
                o,
                "thickness",
                size * if o["bold"] == true { 0.18 } else { 0.12 },
            );
            let key = if o["text"].is_string() {
                "text"
            } else {
                "name"
            };
            caption.write(list, &text(o, key), mirror, width);
        }
        "net_label" | "port" | "power" => {
            list.push(Shape::dot(at(o), 310_000.));
            if kind(o) == "power" {
                list.push(Shape::line(at(o), pose.place([0., 1_200_000.]), 150_000.));
                list.push(Shape::line(
                    pose.place([-600_000., 1_200_000.]),
                    pose.place([600_000., 1_200_000.]),
                    150_000.,
                ));
            }
            let mut caption = Caption::new(
                pose,
                [if kind(o) == "power" { 850_000. } else { 0. }, 830_000.],
                970_000.,
            );
            caption.align = HAlign::Left;
            caption.label(list, &text(o, "name"));
        }
        _ => {}
    }
}

// A crossing is connected only when a terminal, label, junction or wire end
// exists at that point. Build adjacency from those coordinates, never by
// intersecting arbitrary wire pairs. Unlabelled nets are not invented here.
type Node = (i64, i64);
fn node([x, y]: Pt) -> Node {
    (x.round() as i64, y.round() as i64)
}

fn on_wire((x, y): Node, (ax, ay): Node, (bx, by): Node) -> bool {
    let sub = |x: i64, y: i64| i128::from(x) - i128::from(y);
    y >= ay.min(by)
        && y <= ay.max(by)
        && sub(x, ax)
            .checked_mul(sub(by, ay))
            .zip(sub(y, ay).checked_mul(sub(bx, ax)))
            .is_some_and(|(l, r)| l == r)
}

pub(super) fn wire_names(objects: &[Value]) -> HashMap<&str, &str> {
    let mut nodes = BTreeMap::<Node, Vec<usize>>::new();
    let mut wires = Vec::new();
    let mut names = Vec::new();
    for o in objects {
        let xy = node(at(o));
        match kind(o) {
            "wire" => {
                nodes.entry(xy).or_default();
                nodes.entry(node(end(o))).or_default();
                wires.push(o);
                if let Some(net) = o["net"].as_str().filter(|s| !s.is_empty()) {
                    names.push((net, xy));
                }
            }
            "net_label" | "port" | "power" => {
                nodes.entry(xy).or_default();
                if let Some(name) = o["name"].as_str() {
                    names.push((name, xy));
                }
            }
            "junction" => {
                nodes.entry(xy).or_default();
            }
            "component" => {
                let pose = Pose::new(o);
                for pin in items(&o["pins"]) {
                    nodes.entry(node(pose.place(at(pin)))).or_default();
                }
            }
            _ => {}
        }
    }
    let mut contacts = vec![Vec::new(); wires.len()];
    for (i, o) in wires.iter().enumerate() {
        let a = node(at(o));
        let b = node(end(o));
        let range = (a.0.min(b.0), i64::MIN)..=(a.0.max(b.0), i64::MAX);
        for (&p, adjacent) in nodes.range_mut(range) {
            if on_wire(p, a, b) {
                adjacent.push(i);
                contacts[i].push(p);
            }
        }
    }
    names.sort_unstable();
    let mut by_point = HashMap::new();
    let mut by_id = HashMap::new();
    for (name, seed) in names {
        let mut open = vec![seed];
        while let Some(xy) = open.pop() {
            if by_point.contains_key(&xy) {
                continue;
            }
            by_point.insert(xy, name);
            for &i in &nodes[&xy] {
                if let Some(id) = wires[i]["id"].as_str() {
                    by_id.insert(id, name);
                }
                open.append(&mut contacts[i]);
            }
        }
    }
    for o in objects.iter().filter(|o| kind(o) == "junction") {
        if let (Some(id), Some(&name)) = (o["id"].as_str(), by_point.get(&node(at(o)))) {
            by_id.insert(id, name);
        }
    }
    by_id
}
