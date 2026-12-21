//! Deterministic, paginated A4 reports. No OS fonts, dates, window IDs or
//! temporary paths are included in files covered by the release fingerprint.
use super::{Value, fabrication, text};
use crate::design::{DesignFile, geometry};
use pdf_writer::{
    Content, Finish, Name, Pdf, Rect, Ref, Str,
    types::{CidFontType, FontFlags, SystemInfo},
};
use std::{collections::BTreeMap, fs, path::Path};

fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("-")
}
fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or_default()
}
fn mm(v: &Value) -> f64 {
    number(v) / 1e6
}

fn write_text(c: &mut Content, x: f32, y: f32, size: f32, string: &str) {
    // ASCII uses Courier for aligned measurements. Chinese runs use the
    // predefined Adobe-GB1 CMap, independent of the host font collection.
    let mut x = x;
    let mut rest = string;
    while !rest.is_empty() {
        let latin = rest.as_bytes()[0].is_ascii();
        let index = rest
            .find(|ch: char| ch.is_ascii() != latin)
            .unwrap_or(rest.len());
        let (run, next) = rest.split_at(index);
        let chars = run.chars().count() as f32;
        let wide: Vec<u8>;
        let (font, bytes, advance) = if latin {
            (Name(b"Mono"), run.as_bytes(), 0.6)
        } else {
            wide = run.encode_utf16().flat_map(u16::to_be_bytes).collect();
            (Name(b"CN"), &wide[..], 1.)
        };
        c.begin_text()
            .set_font(font, size)
            .next_line(x, y)
            .show(Str(bytes))
            .end_text();
        x += size * chars * advance;
        rest = next;
    }
}

struct Report {
    title: String,
    heading: String,
    pages: Vec<Content>,
    y: f32,
}
impl Report {
    fn new(title: &str, manifest: &Value) -> Self {
        let hash = s(&manifest["board_sha256"]);
        let heading = format!(
            "R{}   /   {} layers   /   SHA-256 {}",
            manifest["revision"],
            manifest["stackup"]["layer_count"],
            hash.get(..16).unwrap_or(hash)
        );
        let mut r = Self {
            title: title.into(),
            heading,
            pages: vec![],
            y: 0.,
        };
        r.page();
        r
    }
    fn page(&mut self) {
        let mut p = Content::new();
        p.set_fill_rgb(0.09, 0.16, 0.26)
            .rect(0., 754., 595., 88.)
            .fill_nonzero();
        p.set_fill_rgb(0.42, 0.94, 0.83);
        write_text(
            &mut p,
            32.,
            814.,
            10.,
            "PCBCRAFT    /    JLCPCB     +     ENGINEERING REVIEW",
        );
        p.set_fill_rgb(1., 1., 1.);
        write_text(&mut p, 32., 776., 18., &self.title);
        p.set_fill_rgb(0.26, 0.36, 0.49);
        write_text(&mut p, 32., 729., 9., &self.heading);
        write_text(
            &mut p,
            32.,
            29.,
            8.,
            "Local review only   /   Confirm factory options and CAM proofs before production.",
        );
        write_text(
            &mut p,
            535.,
            29.,
            9.,
            &format!("{:02}", self.pages.len() + 1),
        );
        self.pages.push(p);
        self.y = 706.;
    }
    fn line(&mut self, value: &str) {
        let mut part = String::new();
        let mut width = 0;
        for ch in value.chars() {
            let w = if ch.is_ascii() { 1 } else { 2 };
            if width + w > 96 {
                self.row(&part);
                width = 0;
                part.clear();
            }
            width += w;
            part.push(match ch {
                '·' => '-',
                c if c.is_control() => ' ',
                _ => ch,
            });
        }
        self.row(&part);
    }
    fn row(&mut self, line: &str) {
        if self.y < 58. {
            self.page();
        }
        let c = self.pages.last_mut().unwrap();
        c.set_fill_rgb(0.10, 0.18, 0.26);
        write_text(c, 34., self.y, 9., line);
        self.y -= 15.;
    }
    fn section(&mut self, title: &str) {
        if self.y < 100. {
            self.page();
        }
        let c = self.pages.last_mut().unwrap();
        c.set_fill_rgb(0.91, 0.95, 0.99)
            .rect(30., self.y - 14., 535., 22.)
            .fill_nonzero();
        c.set_fill_rgb(0.09, 0.26, 0.57);
        write_text(c, 36., self.y - 7., 10., title);
        self.y -= 30.;
    }
    fn diagnostics(&mut self, label: &str, checks: &Value) {
        let issues = rows(&checks["diagnostics"]);
        self.section(&format!("{label}   /   {} findings", issues.len()));
        if issues.is_empty() {
            self.line("No findings in the checks performed.");
        }
        for d in issues {
            self.line(&format!(
                "[{}] {}   {}",
                s(&d["severity"]),
                s(&d["code"]),
                s(&d["message"])
            ));
            if let Some(id) = d["object_id"].as_str() {
                self.line(&format!("    object   {id}"));
            }
        }
    }
    fn save(self, path: &Path) -> Result<(), String> {
        let mut pdf = Pdf::new();
        pdf.catalog(Ref::new(1)).pages(Ref::new(2));
        pdf.type1_font(Ref::new(3)).base_font(Name(b"Courier"));
        let cn = Name(b"STSong-Light");
        pdf.type0_font(Ref::new(4))
            .base_font(cn)
            .encoding_predefined(Name(b"UniGB-UCS2-H"))
            .descendant_font(Ref::new(5));
        pdf.cid_font(Ref::new(5))
            .subtype(CidFontType::Type0)
            .base_font(cn)
            .system_info(SystemInfo {
                registry: Str(b"Adobe"),
                ordering: Str(b"GB1"),
                supplement: 4,
            })
            .font_descriptor(Ref::new(6))
            .default_width(1000.);
        pdf.font_descriptor(Ref::new(6))
            .name(cn)
            .flags(FontFlags::SYMBOLIC)
            .bbox(Rect::new(-25., -254., 1000., 880.))
            .italic_angle(0.)
            .ascent(880.)
            .descent(-120.)
            .cap_height(700.)
            .stem_v(58.);
        let mut ids = vec![];
        let mut id = Ref::new(7);
        for stream in self.pages {
            let page_id = id.bump();
            let contents = id.bump();
            ids.push(page_id);
            let mut page = pdf.page(page_id);
            page.media_box(Rect::new(0., 0., 595., 842.))
                .parent(Ref::new(2))
                .contents(contents);
            page.resources()
                .fonts()
                .pair(Name(b"Mono"), Ref::new(3))
                .pair(Name(b"CN"), Ref::new(4));
            page.finish();
            pdf.stream(contents, &stream.finish());
        }
        pdf.pages(Ref::new(2))
            .count(i32::try_from(ids.len()).map_err(|e| e.to_string())?)
            .kids(ids);
        fs::write(path, pdf.finish()).map_err(|e| e.to_string())
    }
}

fn assembly_plot(
    r: &mut Report,
    file: &DesignFile,
    placements: &[&Value],
    bounds: &Value,
) -> Result<(), String> {
    let objects = rows(&file.data["objects"]);
    let (left, bottom, right, top) = (
        mm(&bounds[0]),
        mm(&bounds[1]),
        mm(&bounds[2]),
        mm(&bounds[3]),
    );
    if right <= left || top <= bottom {
        return Err("装配图缺少有效板框".into());
    }
    let scale = (495. / (right - left)).min(432. / (top - bottom));
    let xy = |x: f64, y: f64| {
        (
            (297. + (x - left.midpoint(right)) * scale) as f32,
            (441. + (y - top.midpoint(bottom)) * scale) as f32,
        )
    };
    r.line(
        "Top-view XY on both sides, mm. Blue dots mark pick centers. Orange squares mark polarity.",
    );
    r.line("Body or footprint envelope shown at board rotation. CPL includes machine angle corrections.");
    let canvas = r.pages.last_mut().unwrap();
    canvas.set_line_width(1.0).set_stroke_rgb(0.08, 0.26, 0.36);
    for o in objects.iter().filter(|o| o["type"] == "outline") {
        let (points, closed) = fabrication::profile_points(o)?;
        for (i, (x, y)) in points.iter().enumerate() {
            let (x, y) = xy(*x as f64 / 1e6, *y as f64 / 1e6);
            if i == 0 {
                canvas.move_to(x, y);
            } else {
                canvas.line_to(x, y);
            }
        }
        if closed {
            canvas.close_path();
        }
        canvas.stroke();
    }
    draw_parts(canvas, objects, placements, scale, xy)?;
    r.y = 194.;
    placement_list(r, placements);
    Ok(())
}

fn draw_parts(
    canvas: &mut Content,
    objects: &[Value],
    placements: &[&Value],
    scale: f64,
    xy: impl Fn(f64, f64) -> (f32, f32),
) -> Result<(), String> {
    let parts: BTreeMap<_, _> = objects
        .iter()
        .filter(|o| o["type"] == "footprint")
        .map(|o| (s(&o["name"]), o))
        .collect();
    for placement in placements {
        let reference = text(placement, "reference")?;
        let footprint = parts.get(reference).ok_or("装配图位号缺少封装")?;
        let (x, y) = xy(number(&placement["x_mm"]), number(&placement["y_mm"]));
        let mut width = 14.;
        if let Some(([dx, dy], [body_w, body_h])) = geometry::local_body(footprint) {
            let (sin, cos) = number(&footprint["rotation"]).to_radians().sin_cos();
            let (fx, fy) = xy(
                mm(&footprint["x"]) + (dx as f64 * cos - dy as f64 * sin) / 1e6,
                mm(&footprint["y"]) + (dx as f64 * sin + dy as f64 * cos) / 1e6,
            );
            let (body_w, body_h) = (
                (body_w as f64 / 1e6 * scale) as f32,
                (body_h as f64 / 1e6 * scale) as f32,
            );
            width = body_w.max(body_h);
            canvas
                .save_state()
                .transform([cos as f32, sin as f32, -sin as f32, cos as f32, fx, fy])
                .set_stroke_rgb(0.05, 0.45, 0.40)
                .set_line_width(0.6)
                .rect(-body_w / 2., -body_h / 2., body_w, body_h)
                .stroke()
                .restore_state();
        }
        canvas
            .set_fill_rgb(0.17, 0.34, 0.86)
            .rect(x - 1., y - 1., 2., 2.)
            .fill_nonzero();
        let size = (width * 1.35 / reference.len() as f32).clamp(3., 9.);
        write_text(
            canvas,
            x - 0.3 * size * reference.len() as f32,
            y + 1.7,
            size,
            reference,
        );
        if let (Some(px), Some(py)) = (
            placement["polarity_x_mm"].as_f64(),
            placement["polarity_y_mm"].as_f64(),
        ) {
            let (pin_x, pin_y) = xy(px, py);
            canvas
                .set_fill_rgb(0.92, 0.36, 0.12)
                .rect(pin_x - 1.35, pin_y - 1.35, 2.7, 2.7)
                .fill_nonzero();
        }
    }
    Ok(())
}
fn placement_list(r: &mut Report, placements: &[&Value]) {
    r.section(&format!(
        "{} placements    /    Ref      X mm      Y mm     CCW deg   Polarity   Part",
        placements.len()
    ));
    for placement in placements {
        r.line(&format!(
            "{:<12} {:>11.5} {:>11.5} {:>8.3}   {:<8} {}  {}",
            s(&placement["reference"]),
            number(&placement["x_mm"]),
            number(&placement["y_mm"]),
            number(&placement["rotation"]),
            s(&placement["polarity_pad"]),
            s(&placement["package"]),
            s(&placement["value"])
        ));
    }
}

pub(super) fn write(
    path: &Path,
    file: &DesignFile,
    manifest: &Value,
    drc: &Value,
) -> Result<(), String> {
    let dir = path.join("Reports");
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let m = &manifest["manufacturing"];
    let dfm = &m["process"];
    let g = &m["geometry"];
    let stack = &manifest["stackup"];
    let mut r = Report::new("DRC   /   Design rule check", manifest);
    r.line(&format!(
        "Native DRC valid = {}     Unconnected = {}",
        drc["valid"], drc["unconnected_count"]
    ));
    r.diagnostics("Refilled board", drc);
    r.save(&dir.join("DRC.pdf"))?;

    stack_report(&dir, manifest)?;
    dfm_report(&dir, manifest)?;
    let mut r = Report::new("Manufacturing specification   /   FR-4", manifest);
    r.line(&format!(
        "{}    |    {} copper layers    |    {:.3} mm",
        file.name,
        stack["layer_count"],
        mm(&stack["board_thickness_nm"])
    ));
    r.line(&format!("Board SHA-256   {}", s(&manifest["board_sha256"])));
    r.line(
        "Select these options when ordering. The CAM archive cannot configure the factory order.",
    );
    r.section("Process selection / confirm mask, finish, filling and capping");
    process_spec(&mut r, dfm);
    r.section("RS-274X + Excellon   /   zipped CAM file contents");
    r.line(&format!(
        "Verified {} Gerbers, {} holes including {} slots, {} profile segments.",
        g["gerbers"], g["holes"], g["slots"], g["profile_edges"]
    ));
    for item in rows(&m["plots"]) {
        r.line(&format!(
            "{:<27} {:<30} {}",
            s(&item["archive_name"]),
            s(&item["file_function"]),
            &s(&item["sha256"])[..16]
        ));
    }
    r.save(&dir.join("Manufacturing-Spec.pdf"))?;
    if let Some(a) = m.get("assembly") {
        let dir = path.join("Assembly");
        fs::create_dir(&dir).map_err(|e| e.to_string())?;
        for side in ["Top", "Bottom"] {
            let mut r = Report::new(&format!("Assembly   /   {side}"), manifest);
            let parts = rows(&a["placements"])
                .iter()
                .filter(|p| s(&p["side"]).eq_ignore_ascii_case(side))
                .collect::<Vec<_>>();
            assembly_plot(&mut r, file, &parts, &g["profile_bounds_nm"])?;
            r.save(&dir.join(format!("Assembly-{side}.pdf")))?;
        }
    }
    Ok(())
}

fn stack_report(dir: &Path, manifest: &Value) -> Result<(), String> {
    let stack = &manifest["stackup"];
    let dfm = &manifest["manufacturing"]["process"];
    let mut r = Report::new("Stackup   /   Physical copper order", manifest);
    r.line(&format!(
        "Board thickness   {:.4} mm    |    Uniform spacing estimate   {}",
        mm(&stack["board_thickness_nm"]),
        stack["even_spacing"]
    ));
    r.section("Layer      Function          Z mm       Gap mm    Copper um     Er");
    for l in rows(&stack["layers"]) {
        r.line(&format!(
            "{:<11}{:<12}{:>10.5}{:>12.5}{:>12.2}{:>8.3}",
            s(&l["name"]),
            s(&l["role"]),
            mm(&l["z_nm"]),
            mm(&l["gap_nm"]),
            number(&l["copper_nm"]) / 1000.,
            number(&l["er"])
        ));
    }
    r.section("Impedance / verify final dielectric construction with the fabricator");
    if rows(&dfm["impedance"]).is_empty() {
        r.line("No explicit controlled impedance measurements.");
    }
    for z in rows(&dfm["impedance"]) {
        let req = &z["request"];
        r.line(&format!(
            "{}   {}    {} over {}    target {} ohm",
            s(&req["net"]),
            req["negative_net"].as_str().unwrap_or_default(),
            s(&req["layer"]),
            s(&req["reference_layer"]),
            req["target_ohm"]
        ));
        if let Some(reason) = z["error"].as_str() {
            r.line(reason);
            continue;
        }
        r.line(&format!(
            "Uncoated microstrip estimate, reference {}   gaps {}   tolerance {}%",
            s(&z["reference_net"]),
            z["reference_gaps"],
            z["tolerance_pct"]
        ));
        for m in rows(&z["measurements"]) {
            let gap = if m["gap_nm"].is_number() {
                format!("{:.5} mm", mm(&m["gap_nm"]))
            } else {
                "n/a".into()
            };
            r.line(&format!(
                "    Width {:.5} mm    Gap {gap}    {:.2} ohm    Error {:.2}%",
                mm(&m["width_nm"]),
                number(&m["estimated_ohm"]),
                number(&m["error_pct"])
            ));
        }
    }
    r.save(&dir.join("Stackup.pdf"))
}
fn dfm_report(dir: &Path, manifest: &Value) -> Result<(), String> {
    let m = &manifest["manufacturing"];
    let dfm = &m["process"];

    let mut r = Report::new("DFM   /   Manufacturing review", manifest);
    r.line(&format!(
        "Local rule set    {}    /    Board size   {:.3} x {:.3} mm",
        s(&dfm["rule_version"]),
        mm(&dfm["board_size_nm"][0]),
        mm(&dfm["board_size_nm"][1])
    ));
    r.section("Applied process limits");
    if let Some(map) = dfm["limits"].as_object() {
        for (k, v) in map {
            let (key, unit) = if let Some(key) = k.strip_suffix("_nm") {
                (key, "mm")
            } else if k == "copper_oz" {
                ("layer copper", "oz")
            } else {
                ("impedance tolerance", "%")
            };
            let value = |v: &Value| match (unit, v.as_f64()) {
                (_, None) => "review".into(),
                ("mm", Some(_)) => format!("{:.4}", mm(v)),
                _ => v.to_string(),
            };
            let values = if let Some(arr) = v.as_array() {
                arr.iter().map(value).collect::<Vec<_>>().join(" / ")
            } else {
                value(v)
            };
            r.line(&format!("{:<28} {unit:<4} {values}", key.replace('_', " ")));
        }
    }
    r.diagnostics("Board fabrication", dfm);
    if let Some(a) = m.get("assembly") {
        r.diagnostics("SMT checks", a);
        r.section("Excluded from both BOM and CPL");
        for row in rows(&a["excluded"]) {
            r.line(&format!(
                "{}    {}",
                s(&row["reference"]),
                s(&row["reason"])
            ));
        }
    }
    r.save(&dir.join("DFM.pdf"))
}

fn process_spec(r: &mut Report, dfm: &Value) {
    let cfg = &dfm["settings"];
    let treatment = match s(&cfg["via_fill"]) {
        "resin_cap" => "Resin fill with plated copper caps / 树脂塞孔并电镀盖帽",
        "copper_cap" => "Copper paste fill with plated caps / 铜浆塞孔并电镀盖帽",
        "ink" => "Ink fill / 油墨塞孔",
        _ => "No via fill specified / 未指定填孔",
    };
    r.line(&format!(
        "Board size     {:.3} x {:.3} mm",
        mm(&dfm["board_size_nm"][0]),
        mm(&dfm["board_size_nm"][1])
    ));
    r.line(&format!(
        "Solder mask    {}",
        s(&cfg["mask"]).replace('_', " ")
    ));
    r.line(&format!(
        "Finish         {}",
        s(&cfg["finish"]).replace('_', " ").to_uppercase()
    ));
    r.line(&format!("Vias           {treatment}"));
    if let Some(review) = dfm.get("via_mask") {
        r.line(&format!(
            "Project drill to SMD mask gap   {} nm    /    {} pairs below limit",
            review["required_nm"], review["below_limit"]
        ));
    }
    r.line(&format!(
        "Impedance targets   {}    /    See Stackup.pdf for copper and dielectrics",
        rows(&dfm["impedance"]).len()
    ));
    r.section("Via-in-pad     /     center X,Y and drill in mm");
    r.line(&format!("{} intersections", rows(&dfm["via_in_pad"]).len()));
    for via in rows(&dfm["via_in_pad"]) {
        r.line(&format!(
            "{:>10.5}  {:>10.5}   D {:.4}    pad {}",
            mm(&via["x_nm"]),
            mm(&via["y_nm"]),
            mm(&via["drill_nm"]),
            s(&via["pad_id"])
        ));
    }
}
