//! JLCPCB SMT. Both workbooks and the assembly drawings share one placement list.
//! <https://www.jlc.com/portal/server_guide_48022.html>
//! <https://www.jlc.com/portal/q7i53182.html>
#[cfg(test)]
mod tests;
mod xlsx;

use crate::design::{engineering, exchange, geometry, parts, paste};
use crate::library::{StepCenter, step_center};
use clipper2_rust::{Path64, Point64, PointInPolygonResult, point_in_polygon};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Job {
    require_lcsc: bool,
    exclude: Vec<String>,
    overrides: BTreeMap<String, Value>,
}

fn designator(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|c| c.is_ascii_graphic() && !b",;|*@#+$%^&<>=".contains(&c))
}

impl Job {
    fn parse(settings: &Value) -> Result<Self, String> {
        let job: Self = serde_json::from_value(settings.clone())
            .map_err(|e| format!("assembly 贴装配置无效，{e}"))?;
        let mut unique = BTreeSet::new();
        for name in job.exclude.iter().chain(job.overrides.keys()) {
            if !designator(name) || !unique.insert(name.to_ascii_uppercase()) {
                return Err(format!("贴装配置的位号无效、重复或同时排除和修正，{name}"));
            }
        }
        for (name, patch) in &job.overrides {
            parts::validate_placement(patch, false).map_err(|e| format!("{name} · {e}"))?;
        }
        Ok(job)
    }
}

// The desktop sends explicit defaults. Store their effective values for CLI
// requests too, so an unchanged job compares equal across the two clients.
pub(super) fn normalize(settings: &Value) -> Result<Value, String> {
    let mut job = Job::parse(settings)?;
    job.exclude.sort();
    serde_json::to_value(job).map_err(|e| e.to_string())
}

fn angle(o: &Value) -> i64 {
    o["rotation"].as_i64().unwrap_or(0).rem_euclid(360)
}
fn xy(o: &Value) -> (i128, i128) {
    let coord = |key: &str| i128::from(o[key].as_i64().unwrap_or_default());
    (coord("x"), coord("y"))
}
fn mm(n: i128) -> f64 {
    n as f64 / 1e6
}

// Measure the copper envelope in the footprint's own axes. A board-space
// bounding box would move the estimated pickup point when the part rotates.
fn pad_offset(fp: &Value, pads: &[&Value]) -> (i128, i128) {
    let (x, y) = xy(fp);
    let mut bounds = [i128::MAX, i128::MAX, i128::MIN, i128::MIN];
    for p in pads {
        let (px, py) = xy(p);
        let (cx, cy) = geometry::rotate((2 * (px - x), 2 * (py - y)), -angle(fp));
        if p["shape"] == "polygon"
            && let Ok(points) = crate::design::pad_polygon::local(p)
        {
            for [x, y] in points {
                let (dx, dy) =
                    geometry::rotate((i128::from(x) * 2, i128::from(y) * 2), angle(p) - angle(fp));
                bounds = [
                    bounds[0].min(cx + dx),
                    bounds[1].min(cy + dy),
                    bounds[2].max(cx + dx),
                    bounds[3].max(cy + dy),
                ];
            }
            continue;
        }
        let width = i128::from(p["w"].as_i64().unwrap_or(0));
        let height = i128::from(p["h"].as_i64().unwrap_or(0));
        let radius = match p["shape"].as_str() {
            Some("circle" | "round" | "oval" | "oblong") => width.min(height),
            Some("roundrect") => {
                2 * ((width.min(height)
                    * i128::from(
                        p["roundrect_rratio"]
                            .as_i64()
                            .unwrap_or(250_000)
                            .clamp(0, 500_000),
                    )
                    + 500_000)
                    / 1_000_000)
            }
            _ => 0,
        };
        let relative = angle(p) - angle(fp);
        let (ax, ay) = geometry::rotate((width - radius, 0), relative);
        let (bx, by) = geometry::rotate((0, height - radius), relative);
        let (dx, dy) = (ax.abs() + bx.abs() + radius, ay.abs() + by.abs() + radius);
        bounds = [
            bounds[0].min(cx - dx),
            bounds[1].min(cy - dy),
            bounds[2].max(cx + dx),
            bounds[3].max(cy + dy),
        ];
    }
    ((bounds[0] + bounds[2]) / 4, (bounds[1] + bounds[3]) / 4)
}

// Some legacy faces switch copper layers without mirroring pad positions.
// Verify the actual land frame before applying a lateral STEP offset on B.Cu.
fn mirrored_lands(bundle: &Value, fp: &Value, pads: &[&Value]) -> Option<bool> {
    let land = crate::library::bundle_geometry(bundle, "land").ok()?;
    let lands = land["pads"].as_array()?;
    let mut distinct = false;
    let (x, y) = xy(fp);
    for pad in pads {
        let p = lands.iter().find(|p| p["id"] == pad["land_id"])?;
        let lx = i128::from(exchange::nm(&p["xy_mm"][0]).ok()?);
        let ly = i128::from(exchange::nm(&p["xy_mm"][1]).ok()?);
        let (dx, dy) = geometry::rotate((-lx, ly), angle(fp));
        let (px, py) = xy(pad);
        if (x + dx - px).abs() > 2 || (y + dy - py).abs() > 2 {
            return Some(false);
        }
        distinct |= lx.abs() > 2;
    }
    Some(distinct)
}

fn pickup(part: &Part<'_>, meta: &Value) -> Result<((i128, i128), &'static str), String> {
    let fp = part.fp;
    let mut choice = None;
    for (source, j) in [("override", part.patch), ("library", meta)] {
        if let Some(point) = j.get("center_mm") {
            let x = i128::from(exchange::nm(&point[0])?);
            let y = i128::from(exchange::nm(&point[1])?);
            choice = Some(((if geometry::bottom(fp) { -x } else { x }, y), source));
            break;
        }
    }
    let (local, source) = if let Some(v) = choice {
        v
    } else if fp.get("body_size_nm").is_some() {
        let ([x, y], _) = geometry::local_body(fp).ok_or("贴装本体尺寸或偏置无效")?;
        ((i128::from(x), i128::from(y)), "body")
    } else if let Some(step) = part.step {
        let [x, y] = step.local_mm;
        // A registered, symmetric footprint need not move by sub-tolerance
        // modelling noise when the pad envelope already agrees with its origin.
        let point = if x.hypot(y) <= step.tolerance_mm && pad_offset(fp, &part.pads) == (0, 0) {
            (0, 0)
        } else {
            let [dx, dy] = [x, y].map(|v| (v * 1e6).round() as i128);
            (if geometry::bottom(fp) { -dx } else { dx }, dy)
        };
        (point, "step")
    } else if part.needs_origin {
        // A connector's SMD contacts can all lie on one edge. Without a
        // body or a declared datum, preserve the original reference for review.
        ((0, 0), "origin")
    } else {
        (pad_offset(fp, &part.pads), "pads")
    };
    let (dx, dy) = geometry::rotate(local, angle(fp));
    let (x, y) = xy(fp);
    Ok(((x + dx, y + dy), source))
}

struct Part<'a> {
    fp: &'a Value,
    name: &'a str,
    model: &'a Value,
    pads: Vec<&'a Value>,
    patch: &'a Value,
    needs_origin: bool,
    step: Option<StepCenter>,
}

impl<'a> Part<'a> {
    fn from(
        data: &'a Value,
        fp: &'a Value,
        children: &[&'a Value],
        job: &'a Job,
        centers: &mut BTreeMap<String, Option<StepCenter>>,
    ) -> Self {
        let key = fp["model_key"].as_str().unwrap_or("");
        let bundle = &data["models"][key];
        let part = &bundle["manifest"]["part"];
        let name = fp["name"].as_str().unwrap_or("");
        let pads: Vec<_> = children
            .iter()
            .copied()
            .filter(|p| p["mount"] == "smd" && geometry::bottom(p) == geometry::bottom(fp))
            .collect();
        let patch = job.overrides.get(name).unwrap_or(&Value::Null);
        let step = if patch.get("center_mm").is_none()
            && part["origin"]["assembly"].get("center_mm").is_none()
            && fp.get("body_size_nm").is_none()
        {
            *centers
                .entry(key.into())
                .or_insert_with(|| step_center(bundle))
        } else {
            None
        };
        let ambiguous = geometry::bottom(fp)
            && step.is_some_and(|s| s.local_mm[0].abs() > s.tolerance_mm)
            && mirrored_lands(bundle, fp, &pads) != Some(true);
        Self {
            needs_origin: ambiguous
                || children
                    .iter()
                    .any(|p| matches!(p["mount"].as_str(), Some("thru_hole" | "np_thru_hole"))),
            step: if ambiguous { None } else { step },
            fp,
            name,
            model: part,
            pads,
            patch,
        }
    }

    // Preview still runs for a stale or modified model in order to show the
    // user what to repair. Do not consume invalid data even in that path.
    fn invalid_declaration(&self) -> Option<String> {
        let origin = &self.model["origin"];
        if let Some(code) = origin.get("lcsc")
            && !code.as_str().is_some_and(parts::valid_lcsc)
        {
            return Some("模型的立创料号无效".into());
        }
        origin
            .get("assembly")
            .and_then(|v| parts::validate_placement(v, true).err())
    }

    fn exclusion(&self, exclude: &BTreeSet<&str>) -> Option<&'static str> {
        let o = self.fp;
        let meta = &self.model["origin"]["assembly"];
        if exclude.contains(self.name) {
            return Some("manual");
        }
        if o["dnp"] == true {
            return Some("dnp");
        }
        if o["exclude_from_bom"] == true || o["exclude_from_pos_files"] == true {
            return Some("document");
        }
        if meta["mount"] == "exclude" {
            return Some("library");
        }
        if self.pads.is_empty() {
            return Some("no_smd");
        }
        // A populated test connector has an actual part number or explicit
        // mounting declaration. Keep these even if they have a TP designator.
        let name = self.name.to_ascii_uppercase();
        if self.pads.len() == 1
            && meta["mount"] != "smt"
            && !self.model["origin"]["lcsc"].is_string()
            && ["TP", "TEXT"].iter().any(|prefix| {
                name.strip_prefix(prefix)
                    .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            })
        {
            return Some("testpoint");
        }
        let paste = if geometry::bottom(o) {
            "B.Paste"
        } else {
            "F.Paste"
        };
        let custom = o["paste_apertures"]
            .as_array()
            .is_some_and(|a| a.iter().any(|w| w["layer"] == paste));
        if !custom && self.pads.iter().all(|p| p["paste"] == false) {
            return Some("no_paste");
        }
        None
    }

    fn diagnostic(&self, code: &str, severity: &str, reason: &str) -> Value {
        json!({"code":code,"severity":severity,"object_id":self.fp["id"],
            "message":format!("{} · {reason}",self.name)})
    }

    // JLCPCB's stencil guide recommends a bridge over large QFN/QFP
    // grounding apertures. For other packages flag broad single openings
    // for review only. Independent windows replace paste-disabled pads.
    // https://www.jlc.com/portal/q7i37227.html
    // https://m.jlc.com/portal/q7i49013.html
    fn stencil(&self, rules: &Value, issues: &mut Vec<Value>) -> Result<(), String> {
        let package = self.fp["library"]
            .as_str()
            .unwrap_or("")
            .to_ascii_uppercase();
        let limit = if package.contains("QFN") || package.contains("QFP") {
            1_500_000
        } else {
            2_000_000
        };
        let large = self.pads.iter().any(|p| {
            let margin = p
                .get("solder_paste_margin")
                .unwrap_or(&rules["solder_paste_margin"])
                .as_i64()
                .unwrap_or(0);
            p["paste"] != false
                && ["w", "h"].iter().all(|key| {
                    p[*key]
                        .as_i64()
                        .unwrap_or(0)
                        .saturating_add(margin.saturating_mul(2))
                        > limit
                })
        });
        if large
            || paste::apertures(self.fp)?.iter().any(|a| {
                if a.bottom != geometry::bottom(self.fp) {
                    return false;
                }
                // A rotated slit can have a large axis-aligned box. Check area
                // as well as span to avoid flagging a narrow independent region.
                let mut min = [i64::MAX; 2];
                let mut max = [i64::MIN; 2];
                let mut area2: i128 = 0;
                for (i, p) in a.points.iter().enumerate() {
                    let q = a.points[(i + 1) % a.points.len()];
                    area2 +=
                        i128::from(p[0]) * i128::from(q[1]) - i128::from(q[0]) * i128::from(p[1]);
                    for j in 0..2 {
                        min[j] = min[j].min(p[j]);
                        max[j] = max[j].max(p[j]);
                    }
                }
                area2.abs() > 2 * i128::from(limit).pow(2)
                    && (0..2).all(|j| max[j] - min[j] > limit)
            })
        {
            issues.push(self.diagnostic(
                "SMT_LARGE_PASTE",
                "warning",
                "大面积单个钢网开口，需按器件手册复核分窗、架桥与锡膏覆盖率",
            ));
        }
        Ok(())
    }

    fn metadata(&self, issues: &mut Vec<Value>, require_lcsc: bool) {
        let o = self.fp;
        let origin = &self.model["origin"];
        if ["value", "library"].iter().any(|k| {
            o[*k]
                .as_str()
                .is_none_or(|s| s.trim().is_empty() || s.chars().any(char::is_control))
        }) {
            issues.push(self.diagnostic(
                "SMT_BOM_FIELD",
                "error",
                "物料值与封装名需要有效的单行文字",
            ));
        }
        if origin["lcsc"].is_string() {
            if self.model["value"] != o["value"] {
                issues.push(self.diagnostic(
                    "SMT_LCSC_VALUE",
                    "error",
                    "实例值已偏离绑定料号的库默认值，请复核并重新绑定物料",
                ));
            }
        } else {
            issues.push(self.diagnostic(
                "SMT_LCSC_MISSING",
                if require_lcsc { "error" } else { "info" },
                "库中未绑定立创商城料号，需按型号和封装选料",
            ));
        }
    }

    fn placement(
        &self,
        issues: &mut Vec<Value>,
        outline: &Path64,
        provenance: Option<&Value>,
    ) -> Result<Value, String> {
        let fp = self.fp;
        let origin = &self.model["origin"];
        let meta = &origin["assembly"];
        let setting = |k: &str| self.patch.get(k).unwrap_or(&meta[k]);
        let back = geometry::bottom(fp);
        let ((x, y), source) = pickup(self, meta)?;
        if source == "origin" {
            issues.push(self.diagnostic(
                "SMT_ORIGIN_REVIEW",
                "warning",
                "缺少可靠的本体中心或底面镜像依据，暂用封装原点，请核对贴装坐标",
            ));
        } else if source == "step" && xy(fp) != (x, y) {
            issues.push(self.diagnostic(
                "SMT_STEP_CENTER",
                "info",
                "依据已配准的 STEP 本体估算中心，下单时核对贴装预览和吸取位置",
            ));
        } else if source == "pads" {
            let severity = if xy(fp) == (x, y) { "info" } else { "warning" };
            issues.push(self.diagnostic(
                "SMT_CENTER_ESTIMATED",
                severity,
                "按同面贴片焊盘估算中心，请按本体核对吸取位置",
            ));
        }
        let center = Point64::new(
            i64::try_from(x).map_err(|_| "中心 X 溢出")?,
            i64::try_from(y).map_err(|_| "中心 Y 溢出")?,
        );
        if point_in_polygon(center, outline) == PointInPolygonResult::IsOutside {
            issues.push(self.diagnostic(
                "SMT_OUTSIDE",
                "warning",
                "贴装中心在板框外，请复核外伸器件与局部偏置",
            ));
        }
        let offset = setting("rotation_offset_deg").as_f64();
        let rotation =
            (angle(fp) * 1000 + (offset.unwrap_or(0.) * 1000.).round() as i64).rem_euclid(360_000);
        let polarity = setting("polarity_pad").as_str().unwrap_or_default();
        let marker = self
            .pads
            .iter()
            .find(|p| !polarity.is_empty() && p["land_id"] == polarity)
            .map(|p| xy(p));
        let directional = matches!(
            self.model["prefix"].as_str(),
            Some("D" | "LED" | "Q" | "U" | "IC" | "J")
        ) || self.pads.len() > 2
            || !polarity.is_empty();
        if !polarity.is_empty() && (marker.is_none() || marker == Some((x, y))) {
            issues.push(self.diagnostic(
                "SMT_POLARITY_PAD",
                "error",
                "极性基准需要同面贴片焊盘的物理 ID，且不能与贴装中心重合",
            ));
        } else if directional && polarity.is_empty() && provenance.is_none() {
            issues.push(self.diagnostic(
                "SMT_POLARITY_REVIEW",
                "warning",
                "可能为有方向器件，请声明极性或一脚的物理焊盘 ID",
            ));
        }
        if (directional || back) && offset.is_none() && provenance.is_none() {
            issues.push(self.diagnostic(
                "SMT_ROTATION_REVIEW",
                "warning",
                "未指定顶视角度补偿，需对照实物及贴装预览核对旋转方向",
            ));
        }
        let preview = provenance.is_some()
            && ((directional && polarity.is_empty())
                || ((directional || back) && offset.is_none()));
        Ok(
            json!({"reference":self.name,"lcsc_source":provenance,"orientation_preview":preview,"object_id":fp["id"],"value":fp["value"],"package":fp["library"],
            "model_key":fp["model_key"],"lcsc":origin["lcsc"].as_str().unwrap_or(""),"mpn":origin["mpn"].as_str().unwrap_or(""),
            "side":if back{"bottom"}else{"top"},"rotation":rotation as f64 / 1000.,"rotation_offset_deg":offset,
            "step_center_local_mm":self.step.map(|v|v.local_mm.map(|mm| (mm*1e6).round()/1e6)),
            "board_rotation":angle(fp),"x_mm":mm(x),"y_mm":mm(y),"center_source":source,
            "polarity_pad":polarity,"polarity_x_mm":marker.map(|p|mm(p.0)),"polarity_y_mm":marker.map(|p|mm(p.1))}),
        )
    }
}

// Both coordinate columns must fit within the shipment dimensions. Unlike
// one part overhanging an edge, an excessive span is a file-level error.
fn check_span(outline: &Path64, placements: &[Value], issues: &mut Vec<Value>) {
    let bounds = clipper2_rust::get_bounds_path(outline);
    for (axis, limit) in [("x_mm", bounds.width()), ("y_mm", bounds.height())] {
        let mut values = placements
            .iter()
            .filter_map(|p| exchange::nm(&p[axis]).ok());
        if let Some(start) = values.next() {
            let (min, max) = values.fold((start, start), |(min, max), n| (min.min(n), max.max(n)));
            if max - min > limit {
                issues.push(json!({"code":"SMT_CPL_SPAN","severity":"error","message":format!("贴装坐标 {axis} 跨度大于 PCB 出货尺寸，请复核贴装中心")}));
            }
        }
    }
}

fn orientation_note(placements: &[Value], issues: &mut Vec<Value>) {
    let pending: Vec<_> = placements
        .iter()
        .filter(|p| p["orientation_preview"] == true)
        .collect();
    if pending.is_empty() {
        return;
    }
    let ids: Vec<_> = pending.iter().map(|p| &p["object_id"]).collect();
    let refs: Vec<_> = pending
        .iter()
        .filter_map(|p| p["reference"].as_str())
        .collect();
    issues.push(json!({
        "code":"SMT_ORIENTATION_PREVIEW","severity":"info","object_ids":ids,
        "references":refs,
        "message":format!("{} · 已核对立创器件来源，下单时在贴装预览中确认极性和旋转方向",refs.join("、"))
    }));
}

pub(super) fn prepare(
    data: &Value,
    settings: &Value,
    dir: &Path,
    sources: &parts::LcscSources,
) -> Result<Value, String> {
    let job = Job::parse(settings)?;
    let outline = engineering::board_outline(data)?;
    let objects = data["objects"].as_array().ok_or("缺少 PCB 对象")?;
    let mut pads = BTreeMap::<_, Vec<_>>::new();
    for pad in objects.iter().filter(|p| p["type"] == "pad") {
        if let Some(id) = pad["parent"].as_str() {
            pads.entry(id).or_default().push(pad);
        }
    }
    let exclude = job.exclude.iter().map(String::as_str).collect();
    let mut names = BTreeSet::new();
    let mut issues = vec![];
    let mut placements = vec![];
    let mut excluded = vec![];
    let mut seen = BTreeSet::new();
    let mut centers = BTreeMap::new();
    for fp in objects.iter().filter(|p| p["type"] == "footprint") {
        let children = pads
            .get(fp["id"].as_str().unwrap_or(""))
            .map_or(&[][..], Vec::as_slice);
        let part = Part::from(data, fp, children, &job, &mut centers);
        seen.insert(part.name);
        if !names.insert(part.name.to_ascii_uppercase()) {
            issues.push(part.diagnostic(
                "SMT_DUPLICATE_REF",
                "error",
                "位号重复，嘉立创不区分大小写",
            ));
        }
        if ["dnp", "exclude_from_bom", "exclude_from_pos_files"]
            .iter()
            .any(|k| fp.get(*k).is_some_and(|v| !v.is_boolean()))
        {
            issues.push(part.diagnostic("SMT_FLAG", "error", "贴装排除标志需要布尔值"));
        }
        if let Some(reason) = part.invalid_declaration() {
            issues.push(part.diagnostic("SMT_LIBRARY_DATA", "error", &reason));
            excluded.push(json!({"reference":part.name,"object_id":fp["id"],"reason":"library"}));
            continue;
        }
        if let Some(reason) = part.exclusion(&exclude) {
            if !part.patch.is_null() {
                issues.push(part.diagnostic(
                    "SMT_EXCLUDED_OVERRIDE",
                    "error",
                    "排除的位号仍有贴装修正，请重新核对",
                ));
            }
            if matches!(reason, "no_smd" | "no_paste")
                && part.model["origin"]["assembly"]["mount"] == "smt"
            {
                issues.push(part.diagnostic(
                    "SMT_PASTE_MISSING",
                    "error",
                    "器件库指定贴装，但该面无贴片焊盘或无钢网开窗",
                ));
            }
            excluded.push(json!({"reference":part.name,"object_id":fp["id"],"reason":reason}));
            continue;
        }
        if !designator(part.name) {
            issues.push(part.diagnostic(
                "SMT_REFERENCE",
                "error",
                "位号须为单个 ASCII 标识，最长 64 字符",
            ));
        }
        part.metadata(&mut issues, job.require_lcsc);
        part.stencil(&data["rules"], &mut issues)?;
        let provenance = sources.get(fp["id"].as_str().unwrap_or(""));
        placements.push(part.placement(&mut issues, &outline, provenance)?);
    }
    for name in job.exclude.iter().chain(job.overrides.keys()) {
        if !seen.contains(name.as_str()) {
            issues.push(json!({"code":"SMT_UNKNOWN_REF","severity":"error","message":format!("贴装配置中的位号 {name} 不在板图中")}));
        }
    }
    if placements.is_empty() {
        issues.push(json!({"code":"SMT_EMPTY","severity":"error","message":"没有可贴装的位号，请核对钢网开窗与排除列表，裸板请关闭 SMT"}));
    }
    check_span(&outline, &placements, &mut issues);
    placements.sort_by(|a, b| a["reference"].as_str().cmp(&b["reference"].as_str()));
    orientation_note(&placements, &mut issues);
    geometry::locate_diagnostics(data, &mut issues);
    xlsx::write(dir, &placements)?;
    Ok(
        json!({"diagnostics":issues,"placements":placements,"excluded":excluded,
        "unit":"mm","view":"top","rotation_positive":"ccw"}),
    )
}
