//! Distances use doubled integer nanometres and squared rational comparisons.
//! Arbitrary-width intermediates keep extreme coordinates and thin diagonal
//! clearances exact, including coincidence and tangency at the design-rule limit.
use super::{diagnostic, field_nm};
use num_bigint::{BigInt, Sign};
use serde_json::Value;
use std::cmp::Ordering;

type Point = (i128, i128);
type Edge = (Point, Point);

fn sub(a: Point, b: Point) -> (BigInt, BigInt) {
    (BigInt::from(a.0 - b.0), BigInt::from(a.1 - b.1))
}
fn cross(a: Point, b: Point, c: Point) -> BigInt {
    let (ux, uy) = sub(b, a);
    let (vx, vy) = sub(c, a);
    ux * vy - uy * vx
}
fn opposite(a: &BigInt, b: &BigInt) -> bool {
    matches!(
        (a.sign(), b.sign()),
        (Sign::Minus, Sign::Plus) | (Sign::Plus, Sign::Minus)
    )
}
fn point_edge(point: Point, (beg, end): Edge, limit_sq: &BigInt) -> Ordering {
    let (dx, dy) = sub(end, beg);
    let (px, py) = sub(point, beg);
    let dot = &dx * &px + &dy * &py;
    let length = &dx * &dx + &dy * &dy;
    if dot <= BigInt::from(0) {
        return (&px * &px + &py * &py).cmp(limit_sq);
    }
    if dot >= length {
        let (ex, ey) = sub(point, end);
        return (&ex * &ex + &ey * &ey).cmp(limit_sq);
    }
    let area = dx * py - dy * px;
    (&area * &area).cmp(&(limit_sq * length))
}
fn edge_gap(first: Edge, second: Edge, limit_sq: &BigInt) -> Ordering {
    if opposite(
        &cross(first.0, first.1, second.0),
        &cross(first.0, first.1, second.1),
    ) && opposite(
        &cross(second.0, second.1, first.0),
        &cross(second.0, second.1, first.1),
    ) {
        return BigInt::from(0).cmp(limit_sq);
    }
    [
        point_edge(first.0, second, limit_sq),
        point_edge(first.1, second, limit_sq),
        point_edge(second.0, first, limit_sq),
        point_edge(second.1, first, limit_sq),
    ]
    .into_iter()
    .min()
    .unwrap_or(Ordering::Greater)
}

// Angles in native documents are integer degrees. Use a fixed-point sine table
// so that rotations use the same nanometre rounding on every client.
const SIN: [i64; 91] = [
    0,
    17_452_406_437,
    34_899_496_703,
    52_335_956_243,
    69_756_473_744,
    87_155_742_748,
    104_528_463_268,
    121_869_343_405,
    139_173_100_960,
    156_434_465_040,
    173_648_177_667,
    190_808_995_377,
    207_911_690_818,
    224_951_054_344,
    241_921_895_600,
    258_819_045_103,
    275_637_355_817,
    292_371_704_723,
    309_016_994_375,
    325_568_154_457,
    342_020_143_326,
    358_367_949_545,
    374_606_593_416,
    390_731_128_489,
    406_736_643_076,
    422_618_261_741,
    438_371_146_789,
    453_990_499_740,
    469_471_562_786,
    484_809_620_246,
    500_000_000_000,
    515_038_074_910,
    529_919_264_233,
    544_639_035_015,
    559_192_903_471,
    573_576_436_351,
    587_785_252_292,
    601_815_023_152,
    615_661_475_326,
    629_320_391_050,
    642_787_609_687,
    656_059_028_991,
    669_130_606_359,
    681_998_360_062,
    694_658_370_459,
    707_106_781_187,
    719_339_800_339,
    731_353_701_619,
    743_144_825_477,
    754_709_580_223,
    766_044_443_119,
    777_145_961_457,
    788_010_753_607,
    798_635_510_047,
    809_016_994_375,
    819_152_044_289,
    829_037_572_555,
    838_670_567_945,
    848_048_096_156,
    857_167_300_702,
    866_025_403_784,
    874_619_707_139,
    882_947_592_859,
    891_006_524_188,
    898_794_046_299,
    906_307_787_037,
    913_545_457_643,
    920_504_853_452,
    927_183_854_567,
    933_580_426_497,
    939_692_620_786,
    945_518_575_599,
    951_056_516_295,
    956_304_755_963,
    961_261_695_938,
    965_925_826_289,
    970_295_726_276,
    974_370_064_785,
    978_147_600_734,
    981_627_183_448,
    984_807_753_012,
    987_688_340_595,
    990_268_068_742,
    992_546_151_641,
    994_521_895_368,
    996_194_698_092,
    997_564_050_260,
    998_629_534_755,
    999_390_827_019,
    999_847_695_156,
    1_000_000_000_000,
];
fn sine(angle: i64) -> i128 {
    let theta = angle.rem_euclid(360);
    let index = if theta % 180 <= 90 {
        theta % 180
    } else {
        180 - theta % 180
    };
    let v = i128::from(SIN[usize::try_from(index).unwrap_or_default()]);
    if theta >= 180 { -v } else { v }
}
pub(in crate::design) fn rotate(point: Point, degrees: i64) -> Point {
    let scale = 1_000_000_000_000_i128;
    let sin = sine(degrees);
    let cos = sine(degrees.rem_euclid(360) + 90);
    let round = |n: i128| (n + scale / 2 * n.signum()) / scale;
    (
        round(point.0 * cos - point.1 * sin),
        round(point.0 * sin + point.1 * cos),
    )
}

fn doubled_points(points: &[Value]) -> Option<Vec<Point>> {
    points
        .iter()
        .map(|p| {
            Some((
                2 * i128::from(p[0].as_i64()?),
                2 * i128::from(p[1].as_i64()?),
            ))
        })
        .collect()
}
fn path_edges(path: &[Point], closed: bool) -> impl Iterator<Item = Edge> + '_ {
    path.windows(2)
        .map(|w| (w[0], w[1]))
        .chain((closed || path.len() == 1).then(|| (*path.last().expect("nonempty path"), path[0])))
}
fn ray_crosses(point: Point, (a, b): Edge) -> bool {
    (a.1 > point.1) != (b.1 > point.1) && ((cross(a, b, point).sign() == Sign::Plus) == (b.1 > a.1))
}

struct Copper<'a> {
    kind: &'a str,
    smd: bool,
    id: &'a Value,
    net: &'a str,
    keepout: bool,
    routing_clearance: i128,
    layers: Option<Vec<&'a str>>,
    paths: Vec<Vec<Point>>,
    filled: bool,
    radius: i128,
    left: i128,
    right: i128,
    bottom: i128,
    top: i128,
}
fn pad_geometry(
    o: &Value,
    center: Point,
    around: impl Fn(Point) -> Point + Copy,
) -> Option<(Vec<Point>, i128)> {
    let width = i128::from(field_nm(o, "w", 1_800_000));
    let height = i128::from(field_nm(o, "h", 650_000));
    Some(match o["shape"].as_str().unwrap_or("rect") {
        "polygon" => (
            super::pad_polygon(o)?
                .into_iter()
                .map(|[x, y]| (i128::from(x) * 2, i128::from(y) * 2))
                .collect(),
            0,
        ),
        "circle" | "round" if width == height => (vec![center], width),
        "oval" | "oblong" => {
            let dx = (width - height).max(0);
            let dy = (height - width).max(0);
            (
                vec![around((-dx, -dy)), around((dx, dy))],
                width.min(height),
            )
        }
        "roundrect" => {
            let radius =
                (2 * width.min(height) * i128::from(field_nm(o, "roundrect_rratio", 250_000))
                    / 1_000_000)
                    .clamp(0, width.min(height));
            let (horizontal, vertical) = (width - radius, height - radius);
            if horizontal == 0 && vertical == 0 {
                (vec![center], radius)
            } else if horizontal == 0 || vertical == 0 {
                (
                    vec![
                        around((-horizontal, -vertical)),
                        around((horizontal, vertical)),
                    ],
                    radius,
                )
            } else {
                (
                    [
                        (-horizontal, -vertical),
                        (horizontal, -vertical),
                        (horizontal, vertical),
                        (-horizontal, vertical),
                    ]
                    .map(around)
                    .to_vec(),
                    radius,
                )
            }
        }
        "rect" | "rectangle" => (
            [
                (-width, -height),
                (width, -height),
                (width, height),
                (-width, height),
            ]
            .map(around)
            .to_vec(),
            0,
        ),
        _ => return None,
    })
}
// Use the same doubled-nm outline as the clearance engine. Only a positive
// area intersection can substitute for a disabled automatic paste opening.
pub(in crate::design) fn pad_overlaps_polygon(o: &Value, points: &[[i64; 2]]) -> Option<bool> {
    use clipper2_rust::{FillRule, Path64, Point64, intersect_64};
    let center = (
        2 * i128::from(o["x"].as_i64()?),
        2 * i128::from(o["y"].as_i64()?),
    );
    let around = |p| {
        let (x, y) = rotate(p, field_nm(o, "rotation", 0));
        (center.0 + x, center.1 + y)
    };
    let (path, radius) = pad_geometry(o, center, around)?;
    let window: Vec<_> = points
        .iter()
        .map(|&[x, y]| (2 * i128::from(x), 2 * i128::from(y)))
        .collect();
    if radius == 0 {
        let polygon = |path: &[Point]| -> Path64 {
            path.iter()
                .map(|&(x, y)| Point64::new(x as i64, y as i64))
                .collect()
        };
        return Some(
            !intersect_64(
                &vec![polygon(&path)],
                &vec![polygon(&window)],
                FillRule::NonZero,
            )
            .is_empty(),
        );
    }
    // Circles and oblongs are a point or line segment swept by a disk.
    let limit = BigInt::from(radius * radius);
    Some(
        path_edges(&window, true)
            .filter(|&edge| ray_crosses(path[0], edge))
            .count()
            % 2
            == 1
            || path_edges(&window, true).any(|edge| {
                path_edges(&path, false).any(|axis| edge_gap(axis, edge, &limit).is_lt())
            }),
    )
}

fn copper_layers<'a>(o: &'a Value, kind: &str) -> Option<Vec<&'a str>> {
    if o["mount"] == "np_thru_hole" {
        return None;
    }
    let declared = o["layers"].as_array();
    if kind == "keepout" && declared.is_none() && o.get("layer").is_none() {
        return None;
    }
    if declared.is_some_and(|v| v.iter().any(|l| l == "*.Cu")) {
        return None;
    }
    // A projected connectivity shape already represents a single foil.
    if kind == "via" && declared.is_none_or(|v| v.len() != 1) {
        use super::super::stackup;
        static ORDER: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        let order = ORDER.get_or_init(|| stackup::canonical(stackup::MAX_COPPER));
        if let Some((a, b)) = stackup::span(o, order) {
            return if a == 0 && b + 1 == order.len() {
                None
            } else {
                Some(order[a..=b].iter().map(String::as_str).collect())
            };
        }
    }
    if let Some(declared) = declared {
        if declared.iter().any(|v| v == "F&B.Cu") {
            return Some(vec!["F.Cu", "B.Cu"]);
        }
        Some(
            declared
                .iter()
                .filter_map(Value::as_str)
                .map(super::layer_name)
                .collect(),
        )
    } else if kind == "via" || (kind == "pad" && field_nm(o, "drill", 0) > 0) {
        None
    } else {
        Some(vec![super::layer_name(
            o["layer"].as_str().unwrap_or("Top Layer"),
        )])
    }
}

impl<'a> Copper<'a> {
    fn from(o: &'a Value) -> Option<Self> {
        let net = o["net"].as_str().unwrap_or("");
        let keepout = o["type"] == "keepout";
        let center = (
            i128::from(o["x"].as_i64()?) * 2,
            i128::from(o["y"].as_i64()?) * 2,
        );
        let around = |point: Point| {
            let (x, y) = rotate(point, field_nm(o, "rotation", 0));
            (x + center.0, y + center.1)
        };
        let kind = o["type"].as_str()?;
        let layers = copper_layers(o, kind);
        let (paths, radius) = match kind {
            "track" => {
                let points = if let Some(pts) = o["pts"].as_array() {
                    let path = doubled_points(pts)?;
                    if path.len() < 2 {
                        return None;
                    }
                    path
                } else {
                    vec![
                        center,
                        (
                            2 * i128::from(o["x2"].as_i64()?),
                            2 * i128::from(o["y2"].as_i64()?),
                        ),
                    ]
                };
                (vec![points], i128::from(field_nm(o, "width", 250_000)))
            }
            "via" => (
                vec![vec![center]],
                i128::from(field_nm(o, "diameter", 600_000)),
            ),
            "zone" if o["filled_polygons"].is_array() => {
                let paths = o["filled_polygons"]
                    .as_array()?
                    .iter()
                    .map(|r| doubled_points(r.as_array()?))
                    .collect::<Option<Vec<_>>>()?;
                if paths.is_empty() || paths.iter().any(|r| r.len() < 3) {
                    return None;
                }
                (paths, 0)
            }
            "keepout" | "zone" => {
                let polygon = if let Some(points) = o["points"].as_array() {
                    doubled_points(points)?
                } else {
                    let w = i128::from(o["w"].as_i64()?);
                    let h = i128::from(o["h"].as_i64()?);
                    [(-w, -h), (w, -h), (w, h), (-w, h)].map(around).to_vec()
                };
                if polygon.len() < 3 {
                    return None;
                }
                (vec![polygon], 0)
            }
            "pad" => {
                if let Some(rings) = o["contours"].as_array() {
                    let contours = rings
                        .iter()
                        .map(|r| doubled_points(r.as_array()?))
                        .collect::<Option<Vec<_>>>()?;
                    if contours.is_empty() || contours.iter().any(|ring| ring.len() < 3) {
                        return None;
                    }
                    (contours, 0)
                } else {
                    let (points, radius) = pad_geometry(o, center, around)?;
                    (vec![points], radius)
                }
            }
            _ => return None,
        };
        let (left, right, bottom, top) = Self::bounds(&paths, radius);
        Some(Self {
            id: &o["id"],
            kind: if crate::design::engineering::is_teardrop(o) {
                "teardrop"
            } else {
                kind
            },
            smd: kind == "pad" && field_nm(o, "drill", 0) == 0,
            net,
            keepout,
            routing_clearance: 2 * i128::from(field_nm(o, "routing_clearance", 0)),
            layers,
            paths,
            filled: matches!(kind, "pad" | "zone" | "keepout"),
            radius,
            left,
            right,
            bottom,
            top,
        })
    }
    fn bounds(paths: &[Vec<Point>], radius: i128) -> (i128, i128, i128, i128) {
        let (mut left, mut right, mut bottom, mut top) =
            (i128::MAX, i128::MIN, i128::MAX, i128::MIN);
        for &(x, y) in paths.iter().flatten() {
            left = left.min(x - radius);
            right = right.max(x + radius);
            bottom = bottom.min(y - radius);
            top = top.max(y + radius);
        }
        (left, right, bottom, top)
    }
    // A teardrop is copper from both the trace and the derived zone. Resolve
    // whichever clearance is stricter, including differential-pair gaps.
    fn clearance(&self, other: &Self, rules: &Value, layer: &str) -> i64 {
        let gap = |a, b| {
            crate::design::engineering::pair_clearance(rules, self.net, a, other.net, b, layer)
        };
        match (self.kind, other.kind) {
            ("teardrop", "teardrop") => gap("track", "track")
                .max(gap("track", "zone"))
                .max(gap("zone", "zone")),
            ("teardrop", k) => gap("track", k).max(gap("zone", k)),
            (k, "teardrop") => gap(k, "track").max(gap(k, "zone")),
            (a, b) => gap(a, b),
        }
    }
    fn shares_layer(&self, other: &Self) -> bool {
        match (&self.layers, &other.layers) {
            (Some(a), Some(b)) => a.iter().any(|l| b.contains(l)),
            (None, Some(layers)) | (Some(layers), None) => !layers.is_empty(),
            (None, None) => true,
        }
    }
    fn edges(&self) -> impl Iterator<Item = Edge> + '_ {
        self.paths.iter().flat_map(|p| path_edges(p, self.filled))
    }
    fn contains(&self, point: Point) -> bool {
        self.filled
            && self.paths.iter().any(|p| {
                p.len() >= 3
                    && path_edges(p, true)
                        .filter(|&edge| ray_crosses(point, edge))
                        .count()
                        % 2
                        == 1
            })
    }
    fn gap(&self, other: &Self, clearance: i128) -> Ordering {
        let padding = (self.radius + other.radius + clearance).abs();
        let goal = BigInt::from(padding);
        let squared = &goal * &goal;
        if other.paths.iter().any(|p| self.contains(p[0]))
            || self.paths.iter().any(|p| other.contains(p[0]))
        {
            return BigInt::from(0).cmp(&squared);
        }
        // A large pour can span the whole board yet have only a few nearby
        // edges. Keep equality for exact tangency tests, even at i64 limits.
        let mut gap = Ordering::Greater;
        for (a, b) in self.edges() {
            let left = a.0.min(b.0) - padding;
            let right = a.0.max(b.0) + padding;
            let bottom = a.1.min(b.1) - padding;
            let top = a.1.max(b.1) + padding;
            for (c, d) in other.edges() {
                if c.0.max(d.0) < left
                    || c.0.min(d.0) > right
                    || c.1.max(d.1) < bottom
                    || c.1.min(d.1) > top
                {
                    continue;
                }
                gap = gap.min(edge_gap((a, b), (c, d), &squared));
                if gap == Ordering::Less {
                    return gap;
                }
            }
        }
        gap
    }
}
/// Test the center of a trace endpoint against the actual pad/via shape.
/// This also catches a slightly offset endpoint inside a plated barrel.
pub(in crate::design) fn covers(o: &Value, p: [i64; 2]) -> bool {
    let Some(shape) = Copper::from(o) else {
        return false;
    };
    let point = (2 * i128::from(p[0]), 2 * i128::from(p[1]));
    if point.0 < shape.left
        || point.0 > shape.right
        || point.1 < shape.bottom
        || point.1 > shape.top
    {
        return false;
    }
    let limit = BigInt::from(shape.radius) * BigInt::from(shape.radius);
    shape.contains(point)
        || shape
            .edges()
            .any(|e| point_edge(point, e, &limit) != Ordering::Greater)
}

struct ContactEdge {
    edge: Edge,
    left: i128,
    right: i128,
    bottom: i128,
    top: i128,
}
struct ContactShape<'a> {
    index: usize,
    copper: Copper<'a>,
    edges: Vec<ContactEdge>,
    right_prefix: Vec<i128>,
}
impl<'a> ContactShape<'a> {
    fn new(index: usize, object: &'a Value) -> Option<Self> {
        let copper = Copper::from(object)?;
        let mut edges: Vec<_> = copper
            .edges()
            .map(|edge| ContactEdge {
                edge,
                left: edge.0.0.min(edge.1.0),
                right: edge.0.0.max(edge.1.0),
                bottom: edge.0.1.min(edge.1.1),
                top: edge.0.1.max(edge.1.1),
            })
            .collect();
        edges.sort_by_key(|e| e.left);
        let mut right = i128::MIN;
        let right_prefix = edges
            .iter()
            .map(|edge| {
                right = right.max(edge.right);
                right
            })
            .collect();
        Some(Self {
            index,
            copper,
            edges,
            right_prefix,
        })
    }
    fn contains(&self, point: Point) -> bool {
        self.copper.filled
            && self
                .copper
                .paths
                .iter()
                .flat_map(|p| path_edges(p, true))
                .filter(|&edge| ray_crosses(point, edge))
                .count()
                % 2
                == 1
    }
    fn touches(&self, other: &Self) -> bool {
        if other.copper.paths.iter().any(|p| self.contains(p[0]))
            || self.copper.paths.iter().any(|p| other.contains(p[0]))
        {
            return true;
        }
        let (small, indexed) = if self.edges.len() < other.edges.len() {
            (self, other)
        } else {
            (other, self)
        };
        let padding = self.copper.radius + other.copper.radius;
        let radius = BigInt::from(padding);
        let squared = &radius * &radius;
        for edge in &small.edges {
            let end = indexed
                .edges
                .partition_point(|e| e.left <= edge.right + padding);
            let start =
                indexed.right_prefix[..end].partition_point(|&right| right < edge.left - padding);
            for candidate in &indexed.edges[start..end] {
                if candidate.right < edge.left - padding
                    || candidate.bottom > edge.top + padding
                    || candidate.top < edge.bottom - padding
                {
                    continue;
                }
                if edge_gap(edge.edge, candidate.edge, &squared) != Ordering::Greater {
                    return true;
                }
            }
        }
        false
    }
}
mod contacts;

fn component_root(parents: &mut [usize], mut at: usize) -> usize {
    while parents[at] != at {
        parents[at] = parents[parents[at]];
        at = parents[at];
    }
    at
}

/// Contacts for network topology. Polygon interiors use the even-odd rule so
/// cached zone holes do not conduct. Plated bridges are supplied by the caller.
/// The shape and edge indexes prune distant copper before exact arithmetic;
/// already proven components need no repeated pairwise contact checks.
pub(in crate::design) fn connectivity_contacts(
    xs: &[Value],
    bridges: &[(usize, usize)],
) -> (Vec<(usize, usize)>, Vec<usize>) {
    let mut unknown = Vec::new();
    let mut copper = xs
        .iter()
        .enumerate()
        .filter_map(|(index, o)| {
            ContactShape::new(index, o).or_else(|| {
                unknown.push(index);
                None
            })
        })
        .collect::<Vec<_>>();
    let mut parents: Vec<_> = (0..xs.len()).collect();
    let mut contacts = bridges.to_vec();
    for &(a, b) in bridges {
        let (a, b) = (
            component_root(&mut parents, a),
            component_root(&mut parents, b),
        );
        parents[b] = a;
    }
    contacts::join(&mut copper, &mut parents, &mut contacts);
    (contacts, unknown)
}

// A single physical land can consist of several primitives. An unconnected
// pin has no net to identify those siblings. Resolve its identity through the
// bound symbol-to-land map, never by matching blank nets or a name suffix.
struct OpenLand<'a> {
    owner: &'a str,
    number: &'a str,
    terminal: &'a str,
    primitive: &'a str,
}
fn open_lands<'a>(
    xs: &'a [Value],
    models: &'a Value,
) -> std::collections::HashMap<&'a str, OpenLand<'a>> {
    use std::collections::HashMap;
    if !models.is_object() || !xs.iter().any(|o| o["intentional_nc"] == true) {
        return HashMap::new();
    }
    let parents: HashMap<_, _> = xs
        .iter()
        .filter(|o| o["type"] == "footprint")
        .filter_map(|o| Some((o["id"].as_str()?, o["model_key"].as_str()?)))
        .collect();
    xs.iter()
        .filter(|o| o["type"] == "pad" && o["intentional_nc"] == true && o["net"] == "")
        .filter_map(|o| {
            let owner = o["parent"].as_str().filter(|s| !s.is_empty())?;
            let key = *parents.get(owner)?;
            let number = o["number"].as_str().filter(|s| !s.is_empty())?;
            let primitive = o["land_id"].as_str().filter(|s| !s.is_empty())?;
            let map = models[key]["manifest"]["facets"]["land"]["pin_pad_map"].as_array()?;
            let mut links = map.iter().filter(|m| m["land_pad"] == primitive);
            let terminal = links.next()?["symbol_pin"]
                .as_str()
                .filter(|s| !s.is_empty())?;
            if links.next().is_some() {
                return None;
            }
            Some((
                o["id"].as_str()?,
                OpenLand {
                    owner,
                    number,
                    terminal,
                    primitive,
                },
            ))
        })
        .collect()
}
pub(in crate::design) fn check(xs: &[Value], rules: &Value, out: &mut Vec<Value>) {
    check_inner(xs, rules, &Value::Null, None, out);
}
pub(in crate::design) fn check_board(
    data: &Value,
    changed: Option<&std::collections::HashSet<&str>>,
    out: &mut Vec<Value>,
) {
    if let Some(xs) = data["objects"].as_array() {
        check_inner(xs, &data["rules"], &data["models"], changed, out);
    }
}
fn copper_parts(xs: &[Value], include_zones: bool) -> Vec<Copper<'_>> {
    // Keep each filled triangle's own bounds for the broad phase. A full
    // plane's overall box would cause every pad to scan every polygon.
    let mut copper = Vec::with_capacity(xs.len());
    for shape in xs
        .iter()
        .filter(|o| include_zones || o["type"] != "zone")
        .filter_map(Copper::from)
    {
        if shape.paths.len() <= 1 {
            copper.push(shape);
            continue;
        }
        for path in shape.paths {
            let mut part = Copper {
                layers: shape.layers.clone(),
                paths: vec![path],
                ..shape
            };
            (part.left, part.right, part.bottom, part.top) =
                Copper::bounds(&part.paths, part.radius);
            copper.push(part);
        }
    }
    copper.sort_by_key(|o| o.left);
    copper
}
fn same_open_land(
    a: &Copper<'_>,
    b: &Copper<'_>,
    open: &std::collections::HashMap<&str, OpenLand<'_>>,
) -> bool {
    let lookup = |shape: &Copper<'_>| shape.id.as_str().and_then(|id| open.get(id));
    let (Some(x), Some(y)) = (lookup(a), lookup(b)) else {
        return false;
    };
    x.owner == y.owner
        && x.number == y.number
        && x.terminal == y.terminal
        && x.primitive != y.primitive
}

fn check_inner(
    xs: &[Value],
    rules: &Value,
    models: &Value,
    changed: Option<&std::collections::HashSet<&str>>,
    out: &mut Vec<Value>,
) {
    use crate::design::engineering;
    let max_gap = engineering::broad_gap(rules);
    let via_in_pad = rules["forbid_via_in_pad"] == true;
    let clearance = 2 * i128::from(max_gap);
    let copper = copper_parts(xs, changed.is_none());
    let open = open_lands(xs, models);
    let mut emitted = std::collections::HashSet::new();
    for (idx, a) in copper.iter().enumerate() {
        for b in &copper[idx + 1..] {
            if b.left > a.right + clearance {
                break;
            }
            if b.top + clearance < a.bottom
                || b.bottom > a.top + clearance
                || a.keepout && b.keepout
                || !a.shares_layer(b)
                || changed.is_some_and(|ids| {
                    !ids.contains(a.id.as_str().unwrap_or_default())
                        && !ids.contains(b.id.as_str().unwrap_or_default())
                })
            {
                continue;
            }
            if !open.is_empty() && same_open_land(a, b, &open) {
                continue;
            }
            if !a.keepout && !b.keepout && a.net == b.net && (!a.net.is_empty() || a.id == b.id) {
                if via_in_pad
                    && ((a.kind == "via" && b.smd) || (b.kind == "via" && a.smd))
                    && a.gap(b, 0) == Ordering::Less
                {
                    let mut d = diagnostic("VIA_IN_PAD", "error", "同网过孔铜环侵入贴片焊盘", a.id);
                    d["related_id"] = b.id.clone();
                    out.push(d);
                }
                continue;
            }
            let gap = |l: &str| a.clearance(b, rules, l);
            let distance = match (&a.layers, &b.layers) {
                (None, None) => rules["scopes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s["layer"].as_str())
                    .map(gap)
                    .fold(gap("F.Cu").max(gap("B.Cu")), i64::max),
                (Some(l), None) | (None, Some(l)) => l.iter().map(|s| gap(s)).max().unwrap_or(0),
                (Some(x), Some(y)) => x
                    .iter()
                    .filter(|l| y.contains(l))
                    .map(|l| gap(l))
                    .max()
                    .unwrap_or(0),
            };
            let clearance = 2 * i128::from(distance);
            let blocked = a.keepout || b.keepout;
            let code = if a.gap(b, 0) != Ordering::Greater {
                if blocked { "KEEPOUT" } else { "COPPER_SHORT" }
            } else if !blocked && clearance > 0 && a.gap(b, clearance) == Ordering::Less {
                "COPPER_CLEARANCE"
            } else {
                continue;
            };
            let ids = (a.id.as_str(), b.id.as_str());
            if !emitted.insert((ids.0.min(ids.1), ids.0.max(ids.1), code)) {
                continue;
            }
            let message = if blocked {
                "铜箔侵入禁布区域".into()
            } else if code == "COPPER_SHORT" {
                format!("网络 {} 与 {} 的铜箔接触", a.net, b.net)
            } else {
                format!(
                    "网络 {} 与 {} 的铜间距小于 {} nm",
                    a.net,
                    b.net,
                    clearance / 2
                )
            };
            let mut d = diagnostic(code, "error", &message, a.id);
            d["related_id"] = b.id.clone();
            d["required_nm"] = Value::from(distance);
            if code == "COPPER_CLEARANCE" && changed.is_none() && out.len() < 64 {
                a.describe_clearance(b, clearance, &mut d);
            }
            out.push(d);
        }
    }
}

impl Copper<'_> {
    // Determine the conservative whole-nm clearance only for a reported
    // violation. Keep the hot path of candidate checking boolean and exact.
    fn describe_clearance(&self, obstacle: &Self, padding: i128, diagnostic: &mut Value) {
        let required = padding
            .max(self.routing_clearance)
            .max(obstacle.routing_clearance)
            / 2;
        diagnostic["required_nm"] = Value::from(required as i64);
        if diagnostic["code"] != "COPPER_CLEARANCE" {
            return;
        }
        diagnostic["actual_nm"] = Value::from(self.gap_floor_nm(obstacle, required));
    }
    // Caller establishes a strict upper bound. Intersections and tangencies
    // have zero free space, irrespective of the amount of penetration.
    fn gap_floor_nm(&self, obstacle: &Self, mut required: i128) -> i64 {
        let mut lower = 0_i128;
        while required - lower > 1 {
            let mid = lower + (required - lower) / 2;
            if self.gap(obstacle, 2 * mid) == Ordering::Less {
                required = mid;
            } else {
                lower = mid;
            }
        }
        lower as i64
    }
    fn conflict(&self, obstacle: &Self, padding: i128) -> Option<&'static str> {
        let padding = padding
            .max(obstacle.routing_clearance)
            .max(self.routing_clearance);
        if self.net == obstacle.net && !obstacle.keepout
            || self.right + padding < obstacle.left
            || self.left > obstacle.right + padding
            || self.top + padding < obstacle.bottom
            || self.bottom > obstacle.top + padding
            || !self.shares_layer(obstacle)
        {
            return None;
        }
        if self.gap(obstacle, 0) != Ordering::Greater {
            Some(if obstacle.keepout {
                "KEEPOUT"
            } else {
                "COPPER_SHORT"
            })
        } else if !obstacle.keepout && padding > 0 && self.gap(obstacle, padding) == Ordering::Less
        {
            Some("COPPER_CLEARANCE")
        } else {
            None
        }
    }
}

enum Obstacle<'a> {
    Outline(&'a Value),
    Copper(Copper<'a>),
    Unknown(&'a Value),
}

fn obstacles<'a>(
    board: &'a Value,
    adopted: &'a std::collections::HashSet<String>,
) -> impl Iterator<Item = Obstacle<'a>> {
    board["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(move |obj| {
            if adopted.contains(obj["id"].as_str()?) {
                return None;
            }
            match obj["type"].as_str()? {
                "outline" => Some(Obstacle::Outline(obj)),
                "track" | "pad" | "via" | "keepout" | "zone" => Some(
                    Copper::from(obj)
                        .map_or_else(|| Obstacle::Unknown(&obj["id"]), Obstacle::Copper),
                ),
                _ => None,
            }
        })
}

// The board is immutable for one path search. Decode all copper and cuts
// once, then stop at the first illegal edge instead of generating diagnostics
// and re-projecting thousands of JSON objects for every expansion.
pub(in crate::design) fn route_check<'a>(
    board: &'a Value,
    adopted: &'a std::collections::HashSet<String>,
    clearance_nm: i64,
) -> impl Fn(&[Value]) -> bool + 'a {
    route_check_with_edge(board, adopted, clearance_nm, 0)
}

/// Check clearance to the board separately from spacing to other copper.
/// Compile polygonal profiles once, even during a many-thousand-edge search.
pub(in crate::design) fn route_check_with_edge<'a>(
    board: &'a Value,
    adopted: &'a std::collections::HashSet<String>,
    clearance_nm: i64,
    edge_nm: i64,
) -> impl Fn(&[Value]) -> bool + 'a {
    let padding = 2 * i128::from(clearance_nm);
    let margin = 2 * i128::from(edge_nm.max(0));
    let mut copper = vec![];
    let mut outlines = vec![];
    let mut cuts: Vec<_> = board["edge_paths_nm"]
        .as_array()
        .and_then(|paths| CutEdges::new(paths))
        .into_iter()
        .collect();
    let mut known = true;
    for item in obstacles(board, adopted) {
        match item {
            Obstacle::Outline(o) => {
                if let Some(edges) = profile(o) {
                    cuts.push(edges);
                } else {
                    outlines.push(o);
                }
            }
            Obstacle::Copper(o) => copper.push(o),
            Obstacle::Unknown(_) => known = false,
        }
    }
    move |segments| {
        segments.iter().all(|segment| {
            let Some(mut candidate) = Copper::from(segment) else {
                return false;
            };
            if !known
                || copper
                    .iter()
                    .any(|o| candidate.conflict(o, padding).is_some())
            {
                return false;
            }
            candidate.radius += margin;
            candidate.left -= margin;
            candidate.bottom -= margin;
            candidate.right += margin;
            candidate.top += margin;
            let one = std::slice::from_ref(&candidate);
            cuts.iter().all(|cut| cut.outside(one).is_none())
                && outlines.iter().all(|o| outside(o, one).is_none())
        })
    }
}

/// Only compare new candidate copper with the existing board. Historical
/// violations elsewhere on the board cannot block an unrelated edit.
pub(in crate::design) fn blockers(
    board: &Value,
    segments: &[Value],
    adopted: &std::collections::HashSet<String>,
    clearance_nm: i64,
) -> Vec<Value> {
    let padding = 2 * i128::from(clearance_nm);
    let mut errors = vec![];
    let mut candidates = Vec::new();
    for segment in segments {
        if let Some(copper) = Copper::from(segment) {
            candidates.push(copper);
        } else {
            errors.push(diagnostic(
                "UNKNOWN_COPPER",
                "error",
                "端点的铜几何无法验证，不能更改其网络",
                &segment["id"],
            ));
        }
    }
    if let Some(paths) = board["edge_paths_nm"].as_array()
        && let Some(cuts) = CutEdges::new(paths)
        && let Some(error) = cuts.outside(&candidates)
    {
        errors.push(error);
    }
    for item in obstacles(board, adopted) {
        let obstacle = match item {
            Obstacle::Outline(outline) => {
                if let Some(error) = outside(outline, &candidates) {
                    errors.push(error);
                }
                continue;
            }
            Obstacle::Unknown(id) => {
                errors.push(diagnostic(
                    "UNKNOWN_COPPER",
                    "error",
                    "无法验证此铜图元的几何，不能安全提交布线",
                    id,
                ));
                continue;
            }
            Obstacle::Copper(copper) => copper,
        };
        for candidate in &candidates {
            let Some(code) = candidate.conflict(&obstacle, padding) else {
                continue;
            };
            let id = obstacle.id.as_str().expect("object id");
            let msg = format!("路径与图元 {id} 冲突（{code}）");
            let mut issue = diagnostic(code, "error", &msg, obstacle.id);
            issue["related_id"] = obstacle.id.clone();
            issue["segment_id"] = candidate.id.clone();
            errors.push(issue);
            break;
        }
    }
    errors
}

/// Only measure the leading failed candidate. Collision probes inside drag,
/// walkaround and shove use the cheaper yes/no predicates above.
pub(in crate::design) fn measure_clearance(
    board: &Value,
    segments: &[Value],
    clearance_nm: i64,
    issue: &mut Value,
) {
    let Some(obstacle) = board["objects"]
        .as_array()
        .and_then(|objects| objects.iter().find(|o| o["id"] == issue["object_id"]))
        .and_then(Copper::from)
    else {
        return;
    };
    let Some(candidate) = segments
        .iter()
        .find(|s| s["id"] == issue["segment_id"])
        .and_then(Copper::from)
    else {
        return;
    };
    candidate.describe_clearance(&obstacle, 2 * i128::from(clearance_nm), issue);
}

/// Measure between two sets of projected CAM shapes. A rounded flash is its
/// rectangular core swept by a disk. Keep that offset separate from the
/// design's pad ratio and routing rules. Only measure pairs below the limit.
pub(in crate::design) fn projected_gaps(
    cuts: &[Value],
    flashes: &[(Value, i64)],
    required_nm: i64,
    mut emit: impl FnMut(usize, usize, i64),
) -> Result<(), String> {
    let mut shapes = Vec::with_capacity(cuts.len() + flashes.len());
    for (index, cut) in cuts.iter().enumerate() {
        let s = Copper::from(cut).ok_or("钻孔投影无效")?;
        shapes.push((s, index, true));
    }
    for (index, (core, radius)) in flashes.iter().enumerate() {
        let mut s = Copper::from(core).ok_or("开窗投影无效")?;
        s.radius += 2 * i128::from(*radius);
        (s.left, s.right, s.bottom, s.top) = Copper::bounds(&s.paths, s.radius);
        shapes.push((s, index, false));
    }
    shapes.sort_by_key(|(s, ..)| s.left);
    let gap = 2 * i128::from(required_nm);
    for (i, (a, ai, cut)) in shapes.iter().enumerate() {
        for (b, bi, other_cut) in &shapes[i + 1..] {
            if b.left >= a.right + gap {
                break;
            }
            if cut == other_cut
                || b.top + gap <= a.bottom
                || b.bottom >= a.top + gap
                || !a.shares_layer(b)
                || a.gap(b, gap) != Ordering::Less
            {
                continue;
            }
            let (tool, flash) = if *cut { (*ai, *bi) } else { (*bi, *ai) };
            emit(tool, flash, a.gap_floor_nm(b, i128::from(required_nm)));
        }
    }
    Ok(())
}

struct CutEdges {
    edges: Vec<Edge>,
    closed: bool,
}

impl CutEdges {
    fn new(paths: &[Value]) -> Option<Self> {
        let mut edges = Vec::new();
        let mut degree = std::collections::HashMap::new();
        for path in paths {
            let points = doubled_points(path.as_array()?)?;
            for (a, b) in path_edges(&points, false).filter(|(a, b)| a != b) {
                *degree.entry(a).or_insert(0_u32) += 1;
                *degree.entry(b).or_insert(0_u32) += 1;
                edges.push((a, b));
            }
        }
        if edges.is_empty() {
            return None;
        }
        // Only closed contours define an interior. For incomplete or branched
        // artwork, individual cuts are still real obstacles but imply no enclosure.
        let closed = degree.values().all(|&n| n == 2);
        Some(Self { edges, closed })
    }
    fn outside(&self, candidates: &[Copper<'_>]) -> Option<Value> {
        let edges = &self.edges;
        for candidate in candidates {
            let leaves_board = self.closed
                && candidate
                    .paths
                    .iter()
                    .any(|p| edges.iter().filter(|&&e| ray_crosses(p[0], e)).count() % 2 == 0);
            let radius = BigInt::from(candidate.radius);
            let limit = &radius * &radius;
            let touches = edges.iter().any(|&(a, b)| {
                a.0.min(b.0) <= candidate.right
                    && a.0.max(b.0) >= candidate.left
                    && a.1.min(b.1) <= candidate.top
                    && a.1.max(b.1) >= candidate.bottom
                    && (candidate.contains(a)
                        || candidate
                            .edges()
                            .any(|e| edge_gap(e, (a, b), &limit) != Ordering::Greater))
            });
            if leaves_board || touches {
                let mut issue = diagnostic(
                    "BOARD_EDGE",
                    "error",
                    "走线超出板框或触碰铣槽",
                    candidate.id,
                );
                issue["segment_id"] = candidate.id.clone();
                return Some(issue);
            }
        }
        None
    }
}

fn profile(outline: &Value) -> Option<CutEdges> {
    let mut points = outline["points"]
        .as_array()
        .filter(|p| p.len() >= 3)?
        .clone();
    if points.first() != points.last() {
        points.push(points[0].clone());
    }
    CutEdges::new(&[Value::Array(points)])
}

fn outside(outline: &Value, candidates: &[Copper<'_>]) -> Option<Value> {
    if outline["points"].as_array().is_some_and(|p| p.len() >= 3) {
        return profile(outline)?.outside(candidates);
    }
    // A closed rectangular outline owns its interior. For an individual edge
    // segment, physical intersection with the edge is independently prohibited.
    let xy = (
        i128::from(outline["x"].as_i64()?) * 2,
        i128::from(outline["y"].as_i64()?) * 2,
    );
    let size = outline["w"].as_i64().zip(outline["h"].as_i64());
    let end = outline["x2"].as_i64().zip(outline["y2"].as_i64());
    let rotation = -field_nm(outline, "rotation", 0).rem_euclid(360);
    for candidate in candidates {
        let outside = if let Some((w, h)) = size {
            candidate.paths.iter().flatten().any(|point| {
                let local = rotate((point.0 - xy.0, point.1 - xy.1), rotation);
                local.0.abs() + candidate.radius > i128::from(w)
                    || local.1.abs() + candidate.radius > i128::from(h)
            })
        } else if let Some((ex, ey)) = end {
            let goal = BigInt::from(candidate.radius);
            let squared = &goal * &goal;
            candidate.edges().any(|edge| {
                edge_gap(
                    edge,
                    (xy, (i128::from(ex) * 2, i128::from(ey) * 2)),
                    &squared,
                ) != Ordering::Greater
            })
        } else {
            true
        };
        if outside {
            let mut issue = diagnostic(
                "BOARD_EDGE",
                "error",
                "走线超出板框或触碰板边",
                &outline["id"],
            );
            issue["related_id"] = outline["id"].clone();
            issue["segment_id"] = candidate.id.clone();
            return Some(issue);
        }
    }
    None
}

/// Closest actual same-layer copper edges, rounded down to whole nm.
/// A missing plane or incomplete routing must not become an infinite pass.
pub(in crate::design) fn net_gap(data: &Value, a: &str, b: &str) -> Option<i64> {
    let selected: Vec<_> = data["objects"]
        .as_array()?
        .iter()
        .filter(|o| o["net"] == a || o["net"] == b)
        .cloned()
        .collect();
    let shapes = copper_parts(&selected, true);
    let mut limit = 40_000_000_000_i128;
    let mut measured = false;
    let mut candidates = 0usize;
    for (i, c) in shapes.iter().enumerate() {
        for t in &shapes[i + 1..] {
            if t.left - c.right >= 2 * limit {
                break;
            }
            if !c.shares_layer(t)
                || t.net == c.net
                || t.bottom - c.top >= 2 * limit
                || c.bottom - t.top >= 2 * limit
            {
                continue;
            }
            candidates += 1;
            if candidates > 100_000 {
                return None;
            }
            if c.gap(t, 2 * limit).is_lt() {
                limit = i128::from(c.gap_floor_nm(t, limit));
                measured = true;
                if limit == 0 {
                    return Some(0);
                }
            }
        }
    }
    measured.then_some(limit as i64)
}
pub(in crate::design) fn touches(a: &Value, b: &Value) -> bool {
    let (Some(x), Some(y)) = (Copper::from(a), Copper::from(b)) else {
        return false;
    };
    x.shares_layer(&y) && !x.gap(&y, 0).is_gt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn notched_pad() -> Value {
        json!({"type":"pad","shape":"polygon","x":0,"y":0,"rotation":0,
              "polygon_nm":[[-100,-100],[100,-100],[100,-40],[20,-40],[20,40],[100,40],[100,100],[-100,100]],
              "w":200,"h":200,"id":"p","layer":"F.Cu","net":"A"})
    }

    #[test]
    fn polygon_native_object_rejects_invalid_geometry_and_overflow() {
        let mut pad = notched_pad();
        super::super::valid_object(&pad, false).unwrap();
        for (key, value) in [
            ("shape", json!("rect")),
            ("w", json!(300)),
            (
                "polygon_nm",
                json!([[-100, -100], [100, 100], [-100, 100], [100, -100]]),
            ),
            ("polygon_nm", json!([[10, -100], [100, 0], [10, 100]])),
            ("x", json!(i64::MAX - 5)),
            ("drill", json!(5)),
        ] {
            let previous = std::mem::replace(&mut pad[key], value);
            assert!(super::super::valid_object(&pad, false).is_err(), "{key}");
            pad[key] = previous;
        }
    }

    #[test]
    fn polygon_copper_clearance_and_contacts_respect_a_recess() {
        let pad = notched_pad();
        assert!(!covers(&pad, [60, 0]));
        assert!(covers(&pad, [10, 0]));
        assert_eq!(
            pad_overlaps_polygon(&pad, &[[40, -10], [80, -10], [80, 10], [40, 10]]),
            Some(false)
        );
        assert_eq!(
            pad_overlaps_polygon(&pad, &[[10, -10], [80, -10], [80, 10], [10, 10]]),
            Some(true)
        );
        let data = json!({"objects":[pad]});
        let adopted = std::collections::HashSet::new();
        let mut line = json!({"type":"track","id":"t","net":"B","layer":"F.Cu","width":2,
            "x":60,"y":-5,"x2":60,"y2":5});
        for (gap, allowed) in [(34, true), (35, false)] {
            assert_eq!(
                route_check(&data, &adopted, gap)(std::slice::from_ref(&line)),
                allowed
            );
            let mut issues = Vec::new();
            check(
                &[pad.clone(), line.clone()],
                &json!({"clearance":gap}),
                &mut issues,
            );
            assert_eq!(issues.is_empty(), allowed, "{issues:?}");
        }
        line["net"] = json!("A");
        assert_eq!(
            connectivity_contacts(&[pad.clone(), line.clone()], &[]),
            (vec![], vec![])
        );
        line["x"] = json!(10);
        let (bridges, unknown) = connectivity_contacts(&[pad.clone(), line.clone()], &[]);
        assert_eq!(bridges.len(), 1);
        assert!(unknown.is_empty());
        line["net"] = json!("B");
        let mut issues = vec![];
        check(&[pad, line], &json!({}), &mut issues);
        assert_eq!(issues[0]["code"], "COPPER_SHORT");
    }

    #[test]
    fn polygon_flip_then_rotate_projects_the_recess_only_once() {
        let mut pad = notched_pad();
        let top = json!({"x":0,"y":0,"layer":"F.Cu"});
        let bottom = json!({"x":1000,"y":500,"layer":"B.Cu","rotation":90});
        super::super::project_child(&mut pad, &top, &bottom).unwrap();
        assert_eq!(pad["layer"], "B.Cu");
        assert!(!covers(&pad, [1000, 440]));
        assert!(covers(&pad, [1000, 560]));
        super::super::project_child(&mut pad, &bottom, &top).unwrap();
        assert_eq!(pad, notched_pad());
    }

    #[test]
    fn edge_pruning_preserves_contact_and_clearance_at_extreme_coordinates() {
        let far = i64::MAX - 10;
        let wire = json!({"type":"track","x":i64::MIN,"y":far,"x2":far,"y2":far,"width":2});
        let line = Copper::from(&wire).unwrap();
        for (offset, clearance, expected) in [
            (2, 0, Ordering::Equal),
            (3, 0, Ordering::Greater),
            (3, 2, Ordering::Less),
            (4, 2, Ordering::Equal),
            (5, 2, Ordering::Greater),
        ] {
            let via = json!({"type":"via","x":far,"y":far + offset,"diameter":2});
            let circle = Copper::from(&via).unwrap();
            assert_eq!(line.gap(&circle, 2 * clearance), expected);
            assert_eq!(circle.gap(&line, 2 * clearance), expected);
        }
        // An exact tangent on the first edge must not hide a later intersection.
        let path = json!({"type":"track","x":0,"y":far+2,"width":2,
            "pts":[[0,far+2],[1,far+2],[2,far-1]]});
        assert_eq!(line.gap(&Copper::from(&path).unwrap(), 0), Ordering::Less);
    }

    #[test]
    fn compound_open_land_needs_the_same_instance_number_and_bound_terminal() {
        let a = json!({"id":"a","type":"pad","x":0,"y":0,"w":500_000,"h":500_000,"parent":"q","land_id":"left","number":"P","net":"","intentional_nc":true});
        let mut b = a.clone();
        b["id"] = json!("b");
        b["land_id"] = json!("right");
        b["x"] = json!(500_001);
        let data = json!({"objects":[a,b,{"type":"footprint","id":"q","model_key":"K"},{"type":"footprint","id":"z","model_key":"K"}],
          "models":{"K":{"manifest":{"facets":{"land":{"pin_pad_map":[
          {"symbol_pin":"pin3","land_pad":"left"},{"symbol_pin":"pin3","land_pad":"right"}]}}}}},
          "rules":{"clearance":150_000}});
        let changed = std::collections::HashSet::from(["b"]);
        for scope in [None, Some(&changed)] {
            let check = |d: &Value| {
                let mut issues = vec![];
                check_board(d, scope, &mut issues);
                issues
            };
            assert!(check(&data).is_empty());
            for (key, value) in [
                ("number", json!("Q")),
                ("parent", json!("z")),
                ("net", json!("VCC")),
                ("intentional_nc", json!(false)),
                ("land_id", json!("missing")),
                ("land_id", json!("left")),
            ] {
                let mut d = data.clone();
                d["objects"][1][key] = value;
                assert_eq!(check(&d)[0]["code"], "COPPER_CLEARANCE");
            }
            let mut d = data.clone();
            d["objects"][1]["x"] = json!(100);
            assert!(check(&d).is_empty());
            d["models"]["K"]["manifest"]["facets"]["land"]["pin_pad_map"][1]["symbol_pin"] =
                json!("pin4");
            assert_eq!(check(&d)[0]["code"], "COPPER_SHORT");
            d["models"] = Value::Null;
            assert_eq!(check(&d)[0]["code"], "COPPER_SHORT");
        }
    }

    fn issues(board: &Value, layer: &str, a: (i64, i64), b: (i64, i64)) -> Vec<Value> {
        let line = json!({"id":"candidate","type":"track","layer":layer,"net":"NEW","width":2,
            "x":a.0,"y":a.1,"x2":b.0,"y2":b.1});
        let adopted = std::collections::HashSet::new();
        let segments = [line];
        let result = blockers(board, &segments, &adopted, 0);
        assert_eq!(
            route_check(board, &adopted, 0)(&segments),
            result.is_empty()
        );
        result
    }

    #[test]
    fn cached_search_respects_clearance_adopted_copper_and_unverifiable_geometry() {
        let board = json!({"objects":[
            {"type":"via","id":"v","net":"OTHER","x":0,"y":0,"diameter":10,"layer":"F.Cu"},
            {"type":"pad","id":"bad","layer":"F.Cu"}
        ], "edge_paths_nm":[[[-20,-20],[20,-20],[20,20],[-20,20],[-20,-20]]]});
        let line = |y| {
            json!({"id":"candidate","type":"track","layer":"F.Cu","net":"NEW",
            "width":2,"x":-10,"y":y,"x2":10,"y2":y})
        };
        let adopted = std::collections::HashSet::from(["bad".to_owned()]);
        let legal = route_check(&board, &adopted, 4);
        for y in [0, 9, 10, 12, 21] {
            let segments = [line(y)];
            assert_eq!(
                legal(&segments),
                blockers(&board, &segments, &adopted, 4).is_empty()
            );
        }
        assert!(legal(&[line(10)]));
        assert!(!legal(&[line(10), line(9)]));
        assert!(!legal(&[line(21)]));
        assert!(!legal(&[json!({"id":"invalid"})]));
        assert!(!route_check(&board, &std::collections::HashSet::new(), 4)(
            &[line(12)]
        ));
    }

    #[test]
    fn actual_contours_track_centerlines_and_blind_spans_block_routes() {
        let arc = json!({"objects":[{"type":"track","id":"arc","net":"OTHER","layer":"F.Cu",
            "x":0,"y":0,"x2":50,"y2":50,"width":2,"pts":[[0,0],[0,30],[20,50],[50,50]]}]});
        assert!(issues(&arc, "F.Cu", (24, 24), (25, 25)).is_empty()); // the chord is not copper
        assert_eq!(
            issues(&arc, "F.Cu", (30, 47), (30, 54))[0]["code"],
            "COPPER_SHORT"
        );
        let pad = json!({"objects":[{"type":"pad","id":"p","net":"OTHER","layer":"F.Cu","layers":["F.Cu","B.Cu"],
            "x":10,"y":10,"w":4,"h":4,"contours":[[[8,8],[12,8],[12,12],[8,12]],
                [[70,5],[75,6],[76,12],[70,11]]]}]});
        assert!(issues(&pad, "F.Cu", (40, 8), (40, 12)).is_empty()); // the gap between two islands is empty
        assert_eq!(issues(&pad, "B.Cu", (72, 5), (72, 15))[0]["object_id"], "p");
        let via = json!({"objects":[{"type":"via","id":"v","net":"OTHER","x":0,"y":0,
            "diameter":10,"layer":"F.Cu","end_layer":"In1.Cu","layers":["F.Cu","In1.Cu"]}]});
        assert!(issues(&via, "B.Cu", (-20, 0), (20, 0)).is_empty());
        assert_eq!(
            issues(&via, "In1.Cu", (-20, 0), (20, 0))[0]["object_id"],
            "v"
        );
    }

    #[test]
    fn routed_copper_respects_closed_contours_cutouts_and_separate_boards() {
        let board = json!({"objects":[],"edge_paths_nm":[[[0,0],[100,0]],[[100,100],[100,0]],
            [[0,0],[0,100]],[[0,100],[100,100]],[[40,40],[60,40],[60,60],[40,60],[40,40]],
            [[200,0],[300,0],[300,100],[200,100],[200,0]]]});
        assert!(issues(&board, "F.Cu", (4, 4), (8, 8)).is_empty());
        assert!(issues(&board, "F.Cu", (245, 4), (296, 98)).is_empty());
        for (a, b) in [
            ((45, 45), (55, 55)),
            ((20, 50), (70, 50)),
            ((115, 20), (185, 40)),
            ((4, 1), (8, 1)),
        ] {
            assert_eq!(issues(&board, "F.Cu", a, b)[0]["code"], "BOARD_EDGE");
        }
        let open = json!({"objects":[],"edge_paths_nm":[[[0,0],[100,0]],[[100,0],[100,100]]]});
        assert!(issues(&open, "F.Cu", (300, 200), (400, 200)).is_empty());
        assert_eq!(
            issues(&open, "F.Cu", (40, 5), (40, -2))[0]["code"],
            "BOARD_EDGE"
        );
        assert!(issues(&json!({"objects":[]}), "F.Cu", (1, 5), (2, 5)).is_empty());
    }
}
