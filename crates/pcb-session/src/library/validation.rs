use super::{FACETS, FORMATS, Fallible, component, diagnostic, list, text};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// CSV columns in the first row are matched by name and kept in schema order.
pub(super) struct Table {
    keys: Vec<String>,
    rows: Vec<Vec<f64>>,
}
fn cells(line: &str) -> Fallible<Vec<String>> {
    let mut fields = vec![];
    let mut chars = line.chars().peekable();
    loop {
        let mut value = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            loop {
                match chars.next() {
                    Some('"') if chars.peek() == Some(&'"') => {
                        chars.next();
                        value.push('"');
                    }
                    Some('"') => break,
                    Some(c) => value.push(c),
                    None => return Err("unterminated CSV quote".into()),
                }
            }
            if chars.peek().is_some_and(|x| *x != ',') {
                return Err("unexpected character after quoted field".into());
            }
        } else {
            while chars.peek().is_some_and(|c| *c != ',') {
                let c = chars.next().expect("peeked CSV field");
                if c == '"' {
                    return Err("unexpected CSV quote".into());
                }
                value.push(c);
            }
        }
        fields.push(value);
        if chars.next().is_none() {
            break;
        }
    }
    Ok(fields)
}
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-10 + 1e-9 * a.abs().max(b.abs())
}
// Decimal sample coordinates identify discrete records. Epsilon comparisons would merge distinct edges.
#[allow(clippy::float_cmp)]
impl Table {
    pub(super) fn new(raw: &str, props: &Value) -> Fallible<Self> {
        let mut keys = vec![text(&props["axis"], "key")?.to_owned()];
        text(&props["axis"], "unit")?;
        for c in list(props, "channels") {
            keys.push(text(c, "key")?.to_owned());
            text(c, "unit")?;
        }
        if keys.len() < 2 || keys.iter().collect::<BTreeSet<_>>().len() != keys.len() {
            return Err("curve columns must be distinct and include a channel".into());
        }
        let mut lines = raw.trim_start_matches('\u{feff}').lines();
        if keys != cells(lines.next().ok_or("empty CSV")?)? {
            return Err("CSV header disagrees with declared columns".into());
        }
        let mut rows: Vec<Vec<f64>> = vec![];
        for (i, line) in lines.enumerate() {
            let row: Vec<_> = cells(line)?
                .iter()
                .map(|s| {
                    s.trim()
                        .parse::<f64>()
                        .map_err(|_| format!("invalid number in CSV row {}", i + 2))
                })
                .collect::<Fallible<_>>()?;
            if row.len() != keys.len() || !row.iter().all(|x| x.is_finite()) {
                return Err(format!(
                    "invalid column count or non-finite value in row {}",
                    i + 2
                ));
            }
            if (props["axis_scale"] == "log10" && row[0] <= 0.)
                || rows.last().is_some_and(|last| {
                    row[0] < last[0]
                        || (row[0] == last[0]
                            && props["interpolation"] != "left_step_with_ordered_edges")
                })
            {
                return Err(format!("invalid axis in CSV row {}", i + 2));
            }
            rows.push(row);
        }
        let limits = &props["domain_range"];
        if rows.len() < 2
            || !close(
                rows[0][0],
                limits[0].as_f64().ok_or("invalid domain_range")?,
            )
            || !close(
                rows.last().expect("curve has rows")[0],
                limits[1].as_f64().ok_or("invalid domain_range")?,
            )
            || rows[0][0] >= rows.last().expect("curve has rows")[0]
        {
            return Err("samples do not span the declared domain".into());
        }
        Ok(Self { keys, rows })
    }
    fn values(&self, row: &[f64], skip: usize) -> Value {
        json!(
            self.keys
                .iter()
                .zip(row)
                .skip(skip)
                .collect::<BTreeMap<_, _>>()
        )
    }
    pub(super) fn json_rows(&self) -> Value {
        json!(
            self.rows
                .iter()
                .map(|r| self.values(r, 0))
                .collect::<Vec<_>>()
        )
    }
    pub(super) fn sample(&self, props: &Value, at: f64) -> Fallible<Value> {
        let lo = self.rows[0][0];
        let hi = self.rows.last().expect("curve has rows")[0];
        if !at.is_finite() || at < lo || at > hi {
            return Err(format!(
                "query outside [{lo}, {hi}] {}",
                props["axis"]["unit"]
            ));
        }
        let a = self.rows.partition_point(|r| r[0] < at);
        let (x, match_kind) = if self.rows[a][0] == at {
            (at, "exact")
        } else if props["interpolation"] == "left_step_with_ordered_edges" {
            (self.rows[a - 1][0], "preceding_step")
        } else {
            let nearest = if at - self.rows[a - 1][0] <= self.rows[a][0] - at {
                a - 1
            } else {
                a
            };
            (self.rows[nearest][0], "nearest")
        };
        let first = self.rows.partition_point(|p| p[0] < x);
        let last = self.rows.partition_point(|p| p[0] <= x);
        let mut units = json!({});
        for c in std::iter::once(&props["axis"]).chain(list(props, "channels")) {
            units[text(c, "key")?] = c["unit"].clone();
        }
        let mut out = json!({"requested":at,"actual":x,"distance":(at-x).abs(),"unit":props["axis"]["unit"],"match":match_kind,"units":units,"values":self.values(&self.rows[last-1],1)});
        if last - first > 1 {
            out["edge_policy"] = json!("post_edge_last_record");
            out["ordered_values"] = json!(
                self.rows[first..last]
                    .iter()
                    .map(|row| self.values(row, 1))
                    .collect::<Vec<_>>()
            );
        }
        Ok(out)
    }
}
fn named_fields(v: &Value, fields: &[&str]) -> Fallible<()> {
    for f in fields {
        text(v, f)?;
    }
    Ok(())
}
fn vector<const N: usize>(v: &Value) -> Fallible<[f64; N]> {
    let a = v
        .as_array()
        .filter(|a| a.len() == N)
        .ok_or("invalid coordinate dimensions")?;
    let mut out = [0.; N];
    for (dst, n) in out.iter_mut().zip(a) {
        *dst = n.as_f64().ok_or("invalid coordinate")?;
    }
    Ok(out)
}
fn geometry_check(geo: &Value, props: &Value, k: &str) -> Fallible<BTreeSet<String>> {
    let (group, id, fmt) = if k == "symbol" {
        ("pins", "symbol_id", FORMATS[0])
    } else {
        crate::design::paste::apertures(geo)?;
        ("pads", "footprint_id", FORMATS[1])
    };
    named_fields(geo, &[id, "frame"])?;
    if geo[id] != props[id] || geo["format"] != fmt || geo["unit"] != "mm" {
        return Err("geometry identity, format or units differ".into());
    }
    let mut ids = BTreeSet::new();
    let mut vertices = 0;
    for item in list(geo, group) {
        let n = text(item, "id")?;
        if !ids.insert(n.to_owned()) {
            return Err(format!("duplicate {group} identifier {n}"));
        }
        if k == "land" && item["mount"] == "np_thru_hole" && item["number"] == "" {
            // Non-plated locating holes carry no electrical pin mapping.
            if item["drill_mm"].as_f64().is_none_or(|d| d <= 0.) {
                return Err("invalid locating hole drill".into());
            }
        }
        if k == "symbol" {
            named_fields(item, &["name", "electrical_type"])?;
            vector::<2>(&item["connection_xy"])?;
            vector::<2>(&item["body_xy"])?;
        } else {
            named_fields(item, &["shape", "layer", "mount"])?;
            crate::design::pad_polygon::count_vertices(&mut vertices, item)?;
            crate::design::pad_polygon::validate_land(item)?;
            vector::<2>(&item["xy_mm"])?;
            if !vector::<2>(&item["size_mm"])?.iter().all(|n| *n > 0.) {
                return Err("invalid pad dimensions".into());
            }
        }
    }
    if ids.is_empty() {
        return Err(format!("no {group}"));
    }
    if k == "symbol" {
        let [x1, y1, x2, y2] = vector::<4>(&geo["body"]["bounds_xy"])?;
        if x2 <= x1 || y2 <= y1 {
            return Err("invalid symbol rectangle".into());
        }
    } else if !ids.contains(text(geo, "pin1_pad")?)
        || !vector::<2>(&geo["outline_size_mm"])?
            .iter()
            .all(|d| *d > 0.)
    {
        return Err("invalid footprint origin pad or bounds".into());
    }
    for hole in list(geo, "pads").filter(|p| p["mount"] == "np_thru_hole" && p["number"] == "") {
        ids.remove(text(hole, "id")?);
    }
    Ok(ids)
}
pub(super) fn body_transform(props: &Value) -> Fallible<impl Fn([f64; 3]) -> [f64; 3]> {
    let [rx, ry, rz] = vector::<3>(&props["rotation_xyz"])?.map(f64::to_radians);
    let [tx, ty, tz] = vector::<3>(&props["translation_xyz"])?;
    Ok(move |[x, y, z]: [f64; 3]| {
        let (y, z) = (y * rx.cos() - z * rx.sin(), y * rx.sin() + z * rx.cos());
        let (x, z) = (x * ry.cos() + z * ry.sin(), -x * ry.sin() + z * ry.cos());
        let (x, y) = (x * rz.cos() - y * rz.sin(), x * rz.sin() + y * rz.cos());
        [x + tx, y + ty, z + tz]
    })
}

fn registration(props: &Value, land: &Value) -> Fallible<()> {
    named_fields(props, &["frame", "pin1_orientation", "quality"])?;
    if props["footprint_id"] != land["footprint_id"]
        || !matches!(props["mount_side"].as_str(), Some("top" | "bottom"))
        || props["coordinate_unit"] != "mm"
        || props["rotation_unit"] != "deg"
        || props["rotation_order"] != "XYZ"
    {
        return Err("placement frame differs from the associated footprint".into());
    }
    let transform = body_transform(props)?;
    let tol = props["registration_tolerance_mm"]
        .as_f64()
        .filter(|v| *v > 0.)
        .ok_or("missing positive registration tolerance")?;
    let mut visited = BTreeSet::new();
    for anchor in list(props, "contact_anchors") {
        let n = text(anchor, "pad_id")?;
        if !visited.insert(n) {
            return Err(format!("duplicate anchor {n}"));
        }
        let pad = list(land, "pads")
            .find(|p| p["id"] == n)
            .ok_or_else(|| format!("unknown anchor pad {n}"))?;
        let [x, y, z] = transform(vector::<3>(&anchor["xyz_mm"])?);
        let [px, py] = vector::<2>(&pad["xy_mm"])?;
        if (x - px).hypot(y - py).hypot(z) > tol {
            return Err(format!(
                "3D contact {n} is outside the registration tolerance"
            ));
        }
    }
    if !visited.contains(text(land, "pin1_pad")?) {
        return Err("missing pin 1 reference in 3D contact anchors".into());
    }
    Ok(())
}
fn check_curve(raw: &str, m: &Value) -> Fallible<()> {
    named_fields(
        m,
        &[
            "dataset_id",
            "test_setup",
            "applicability",
            "axis_scale",
            "interpolation",
        ],
    )?;
    if !matches!(
        m["data_class"].as_str(),
        Some("illustrative" | "measured" | "simulated" | "datasheet")
    ) {
        return Err("data provenance class is missing".into());
    }
    named_fields(&m["axis"], &["key", "quantity", "unit"])?;
    if !matches!(m["axis_scale"].as_str(), Some("log10" | "linear"))
        || !matches!(
            m["interpolation"].as_str(),
            Some("linear" | "log_frequency_linear_values" | "left_step_with_ordered_edges")
        )
    {
        return Err("unknown axis scale or interpolation method".into());
    }
    if list(m, "conditions").next().is_none() {
        return Err("operating conditions missing".into());
    }
    for c in list(m, "conditions") {
        named_fields(c, &["quantity", "unit"])?;
        if !c["value"].is_number() {
            return Err("invalid condition value".into());
        }
    }
    for c in list(m, "channels") {
        named_fields(c, &["quantity", "unit", "signal_pin", "reference_pin"])?;
    }
    Table::new(raw, m).map(|_| ())
}
type Failure = (&'static str, &'static str, String);

#[derive(Default)]
struct Verified {
    pins: BTreeSet<String>,
    pads: BTreeSet<String>,
    land: Value,
    ready: BTreeSet<&'static str>,
}

fn validate_step(raw: &str) -> Fallible<()> {
    let step: String = raw.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if !step.starts_with("ISO-10303-21;HEADER;")
        || !step.ends_with("END-ISO-10303-21;")
        || !step.contains("FILE_SCHEMA(")
        || !step.contains("ENDSEC;DATA;")
        || !step.contains("SI_UNIT(.MILLI.,.METRE.)")
        || !["MANIFOLD_SOLID_BREP(", "FACETED_BREP(", "BREP_WITH_VOIDS("]
            .iter()
            .any(|s| step.contains(s))
    {
        return Err("expected ISO 10303-21 STEP, a solid B-rep and millimetre length units".into());
    }
    Ok(())
}

impl Verified {
    fn check(&mut self, bundle: &Value, key: &'static str, format: &str) -> Result<(), Failure> {
        let f = &bundle["manifest"]["facets"][key];
        match f["status"].as_str() {
            Some("ready") => {}
            None | Some("missing") => {
                return Err(("FACET_MISSING", "status", "resource is missing".into()));
            }
            Some("needs_review") => {
                return Err((
                    "FACET_NEEDS_REVIEW",
                    "status",
                    "resource requires review".into(),
                ));
            }
            Some(s) => return Err(("SCHEMA_INVALID", "status", format!("unknown status {s}"))),
        }
        if f["source"]["format"] != format || text(&f["source"], "provenance").is_err() {
            return Err((
                "FORMAT_UNSUPPORTED",
                "source/format",
                "source format or provenance missing".into(),
            ));
        }
        let raw = component::contents(bundle, key).map_err(|e| {
            if e.starts_with("SHA-256") {
                ("HASH_MISMATCH", "source/sha256", e)
            } else {
                ("RESOURCE_UNREADABLE", "source/path", e)
            }
        })?;
        let result = match key {
            "symbol" | "land" => serde_json::from_str::<Value>(raw)
                .map_err(|e| e.to_string())
                .and_then(|g| {
                    let ids = geometry_check(&g, f, key)?;
                    if key == "symbol" {
                        self.pins = ids;
                    } else {
                        self.land = g;
                        self.pads = ids;
                    }
                    Ok(())
                }),
            "body" => validate_step(raw),
            _ => check_curve(raw, f),
        };
        result.map_err(|e| ("CONTENT_INVALID", "source/path", e))?;
        self.ready.insert(key);
        Ok(())
    }
    fn mapping(&self, land: &Value) -> Result<(), Failure> {
        if self.pins.is_empty() {
            return Err((
                "DEPENDENCY_UNVERIFIED",
                "pin_pad_map",
                "symbol pins unavailable".into(),
            ));
        }
        let pairs: Vec<_> = list(land, "pin_pad_map")
            .map(|p| {
                (
                    p["symbol_pin"].as_str().unwrap_or(""),
                    p["land_pad"].as_str().unwrap_or(""),
                )
            })
            .collect();
        let pins: BTreeSet<_> = pairs.iter().map(|p| p.0.to_owned()).collect();
        let pads: BTreeSet<_> = pairs.iter().map(|p| p.1.to_owned()).collect();
        if pairs.len() != pairs.iter().collect::<BTreeSet<_>>().len()
            || pins != self.pins
            || pads != self.pads
        {
            return Err((
                "PIN_PAD_MAPPING",
                "pin_pad_map",
                "mapping must cover every symbol pin and footprint pad".into(),
            ));
        }
        Ok(())
    }
    fn references(&self, key: &str, props: &Value) -> Result<(), Failure> {
        if !self.ready.contains(key) {
            return Ok(());
        }
        match key {
            "land" => self.mapping(props),
            "body" if self.land.is_null() => Err((
                "DEPENDENCY_UNVERIFIED",
                "footprint_id",
                "footprint geometry unavailable".into(),
            )),
            "body" => registration(props, &self.land)
                .map_err(|e| ("PLACEMENT_ALIGNMENT", "contact_anchors", e)),
            "time" | "freq" if self.pins.is_empty() => Err((
                "DEPENDENCY_UNVERIFIED",
                "channels",
                "symbol pins unavailable".into(),
            )),
            "time" | "freq"
                if list(props, "channels").any(|c| {
                    ["signal_pin", "reference_pin"]
                        .iter()
                        .any(|f| !self.pins.contains(c[f].as_str().unwrap_or("")))
                }) =>
            {
                Err((
                    "CHANNEL_REFERENCE",
                    "channels",
                    "unknown signal or reference pin".into(),
                ))
            }
            _ => Ok(()),
        }
    }
}

pub(crate) fn report(bundle: &Value) -> Value {
    let m = &bundle["manifest"];
    let mut errors = vec![];
    let invalid_header = m["schema_version"] != "1.0"
        || named_fields(m, &["id", "revision", "name"]).is_err()
        || !m["facets"].is_object();
    if invalid_header {
        errors.push(diagnostic(
            "SCHEMA_INVALID",
            "/",
            "component identity or schema version is invalid",
            "error",
        ));
    }
    let mut verified = Verified::default();
    let mut status = BTreeMap::from(FACETS.map(|f| (f, "ready")));
    let mut issue = |key: &'static str, (code, path, message): Failure| {
        let mut d = diagnostic(code, &format!("/facets/{key}/{path}"), message, "error");
        d["facet"] = json!(key);
        errors.push(d);
        let verified_status = match code {
            "DEPENDENCY_UNVERIFIED" => "unverified",
            "FACET_MISSING" => "missing",
            "FACET_NEEDS_REVIEW" => "needs_review",
            _ => "invalid",
        };
        status.insert(key, verified_status);
    };
    for (key, format) in FACETS.into_iter().zip(FORMATS) {
        if let Err(e) = verified.check(bundle, key, format) {
            issue(key, e);
        }
    }
    for key in FACETS {
        if let Err(e) = verified.references(key, &m["facets"][key]) {
            issue(key, e);
        }
    }
    json!({"id":m["id"],"name":m["name"],"content_sha256":component::hash(&m.to_string()),"component_id":m["id"],"revision":m["revision"],"ready_count":status.values().filter(|s|**s=="ready").count(),"facet_status":status,"total":5,"complete":errors.is_empty(),"diagnostics":errors})
}
