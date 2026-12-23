//! Dimensioned SVG generated from the same outline as the panel CAM.
use super::{DrillMark, Layout, MM};
use serde_json::Value;
use std::fmt::Write as _;

fn mm(n: i64) -> f64 {
    n as f64 / MM as f64
}

fn drill_symbol(svg: &mut String, layout: &Layout, scale: f64, marks: &[DrillMark]) {
    // Reuse one symbol instead of expanding the drill pattern for each unit.
    svg.push_str(r##"<defs><g id="unit-drills" fill="#456384" stroke-linecap="round">"##);
    for &(dia, a, b) in marks {
        let px = mm(a.0 - layout.source_min.0) * scale;
        let py = -mm(a.1 - layout.source_min.1) * scale;
        let d = mm(dia) * scale;
        if a == b {
            write!(
                svg,
                r#"<circle cx="{px:.5}" cy="{py:.5}" r="{:.5}"/>"#,
                d / 2.
            )
            .unwrap();
        } else {
            write!(svg,r##"<path d="M{px:.5} {py:.5}l{:.5} {:.5}" stroke="#456384" stroke-width="{d:.5}"/>"##, mm(b.0-a.0)*scale,mm(a.1-b.1)*scale).unwrap();
        }
    }
    svg.push_str("</g></defs>");
}

pub(super) fn drawing(
    layout: &Layout,
    manifest: &Value,
    cam: &Value,
    marks: &[DrillMark],
) -> super::Result<String> {
    let tools = cam["tools"].as_array().expect("CAM tools");
    let height = 732 + (tools.len().div_ceil(3)) * 22;
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1120 {height}" width="1120" height="{height}" font-family="sans-serif" fill="#182940" font-size="14">
<rect width="1120" height="{height}" fill="white"/>
<path d="M32 78 H1088 M32 592 H1088 M32 672 H1088" stroke="#9aaec1"/>
<text x="36" y="40" font-size="23" font-weight="bold">PCBCraft   /   Panel fabrication drawing</text>
<text x="1084" y="39" text-anchor="end">R{}   /   {} copper layers   /   {} mm stack</text>
<text x="36" y="64">Top view   ·   +X right / +Y up   ·   Origin at bottom left   ·   Dimensions in mm   ·   Not to scale</text>
<text x="1084" y="64" text-anchor="end">Source SHA-256   {}</text>
"##,
        manifest["revision"],
        manifest["stackup"]["layer_count"],
        mm(manifest["stackup"]["board_thickness_nm"]
            .as_i64()
            .unwrap_or_default()),
        &manifest["board_sha256"].as_str().expect("source hash")[..16]
    );
    let scale = (820. / mm(layout.width)).min(400. / mm(layout.height));
    let (width, plot_height) = (mm(layout.width) * scale, mm(layout.height) * scale);
    let (x, y) = (540. - width / 2., 343. + plot_height / 2.);
    let map = |(u, v)| (x + mm(u) * scale, y - mm(v) * scale);
    let top = y - plot_height;
    let right = x + width;
    write!(svg,r##"<path d="M{x} {top}V115 M{right} {top}V115 M{x} 124H{right} M{right} {top}H991 M{right} {y}H991 M981 {top}V{y}" stroke="#4b6c92" fill="none"/>
<text x="540" y="113" text-anchor="middle">{} mm</text>
<text transform="translate(1004 343) rotate(-90)" text-anchor="middle">{} mm</text>
<path fill="#e6eef6" stroke="#1d354f" stroke-width="1.1" fill-rule="evenodd" d=""##, mm(layout.width),mm(layout.height)).unwrap();
    for pts in layout.profile()? {
        for (i, point) in pts.into_iter().enumerate() {
            let (px, py) = map(point);
            write!(svg, "{}{px:.5} {py:.5}", if i == 0 { "M" } else { "L" }).unwrap();
        }
        svg.push('Z');
    }
    svg.push_str(r#""/>"#);
    drill_symbol(&mut svg, layout, scale, marks);
    for &origin in &layout.origins {
        let (px, py) = map(origin);
        write!(
            svg,
            r##"<use href="#unit-drills" x="{px:.5}" y="{py:.5}"/>"##
        )
        .unwrap();
    }
    for &at in &layout.tooling {
        let (a, b) = map(at);
        write!(
            svg,
            r##"<circle cx="{a}" cy="{b}" r="{}" fill="white" stroke="#123149"/>"##,
            mm(layout.drill) * scale / 2.
        )
        .unwrap();
    }
    for &(a, b) in &layout.tabs {
        let (px, py) = map((a, b + layout.bridge));
        let (gw, bh) = (mm(layout.gap) * scale, mm(layout.bridge) * scale);
        write!(
            svg,
            r##"<rect x="{px}" y="{py}" width="{gw}" height="{bh}" fill="#ffc66e"/>
<path d="M{px} {py}v{bh} M{} {py}v{bh}" stroke="#8f5911" stroke-dasharray="3 2"/>"##,
            px + gw
        )
        .unwrap();
    }
    for (i, &(a, b)) in layout.origins.iter().enumerate() {
        let (px, py) = map((a + layout.board_width / 2, b + layout.board_height / 2));
        let font = (mm(layout.board_width) * scale / 4.)
            .min(mm(layout.board_height) * scale / 2.)
            .min(16.);
        write!(svg,r#"<text x="{px}" y="{py}" text-anchor="middle" dominant-baseline="middle" font-size="{font}" paint-order="stroke" stroke="white" stroke-width="2">A{:02}</text>"#,i+1).unwrap();
    }
    write!(svg,r##"<text x="{x}" y="{}">0,0</text>
<text x="36" y="617">{} rows × {} columns    /    Unit {} × {}    /    X pitch {}    /    Y pitch {}    /    Utilization {:.2}%</text>
<text x="36" y="640">Rails {}    /    Routed gap {}    /    Solid tab {} wide × {}    /    Tooling NPTH {} × Ø{}    /    Inset {}</text>
<text x="36" y="662" fill="#8c4904">Confirm cutter radius, tab removal and tolerances with fabricator before release. Solid tabs shown in amber.</text>
<text x="36" y="700" font-weight="bold">Drill chart   /   {} hits including {} slots</text>"##,
        y+20., layout.rows,layout.columns,mm(layout.board_width),mm(layout.board_height),mm(layout.board_width+layout.gap),mm(layout.board_height+layout.gap),layout.utilization_pct,
        mm(layout.rail),mm(layout.gap),mm(layout.bridge),layout.tabs.len(),layout.tooling.len(),mm(layout.drill),mm(layout.rail/2),cam["holes"],cam["slots"]).unwrap();
    for (i, tool) in tools.iter().enumerate() {
        write!(
            svg,
            r#"<text x="{}" y="{}">{}    Ø{}    × {}    /    {} slots</text>"#,
            36 + (i % 3) * 360,
            725 + i / 3 * 22,
            if tool["plated"] == true {
                "PTH"
            } else {
                "NPTH"
            },
            mm(tool["diameter_nm"].as_i64().unwrap_or_default()),
            tool["count"],
            tool["slots"]
        )
        .unwrap();
    }
    svg.push_str("</svg>\n");
    Ok(svg)
}
