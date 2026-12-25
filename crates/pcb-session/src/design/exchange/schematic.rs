//! Export a self-contained single-sheet schematic, including its library symbols.
use super::{geometry_resource, rows, text, xy};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt::Write as _, fs, path::Path, process::Command};
use uuid::Uuid;
const EFFECT: &str = "(effects (font (size 1.27 1.27)))";
fn quoted(s: &str) -> String {
    format!(
        "\"{}\"",
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "")
    )
}
fn id(v: &str) -> Uuid {
    Uuid::parse_str(v).unwrap_or_else(|_| Uuid::new_v5(&Uuid::NAMESPACE_OID, v.as_bytes()))
}
fn value(v: &Value, k: &str) -> i64 {
    v[k].as_i64().unwrap_or(0)
}
fn mm(n: i128) -> String {
    let sign = if n < 0 { "-" } else { "" };
    let a = n.abs();
    format!("{sign}{}.{:06}", a / 1_000_000, a % 1_000_000)
}
fn element_id(o: &Value) -> Result<Uuid, String> {
    Ok(id(text(o, "id")?))
}
fn libname(o: &Value) -> Result<String, String> {
    Ok(format!("Part_{}", element_id(o)?.simple()))
}
fn symbol(o: &Value) -> Result<String, String> {
    if o["pins"].as_array().is_none_or(Vec::is_empty) {
        return Err(format!("请先为 {} 绑定库器件", o["name"]));
    }
    let name = libname(o)?;
    let width = i128::from(value(o, "w"));
    let height = i128::from(value(o, "h"));
    let mut out = format!(
        "(symbol \"PCBCraft:{name}\" (pin_names (offset 0.7)) (in_bom yes) (on_board yes) (symbol \"{name}_1_1\" (rectangle (start {} {}) (end {} {}) (stroke (width 0.2) (type default)) (fill (type background)))",
        mm(-width / 2),
        mm(height / 2),
        mm(width / 2),
        mm(-height / 2)
    );
    for p in rows(o, "pins") {
        let (x, y) = xy(p);
        let dx = i128::from(value(p, "x2")) - i128::from(x);
        let dy = i128::from(value(p, "y2")) - i128::from(y);
        let angle = match (dx.signum(), dy.signum()) {
            (1, 0) => 0,
            (0, 1) => 90,
            (-1, 0) => 180,
            (0, -1) => 270,
            _ => return Err(format!("引脚 {} 不是水平或垂直引脚", p["number"])),
        };
        let ty = p["electrical_type"].as_str().unwrap_or("passive");
        if !matches!(
            ty,
            "input"
                | "output"
                | "bidirectional"
                | "tri_state"
                | "passive"
                | "free"
                | "unspecified"
                | "power_in"
                | "power_out"
                | "power_input"
                | "power_output"
                | "open_collector"
                | "open_emitter"
                | "no_connect"
        ) {
            return Err(format!("未映射电气类型 {ty}"));
        }
        let ty = match ty {
            "power_input" => "power_in",
            "power_output" => "power_out",
            other => other,
        };
        write!(out," (pin {ty} line (at {} {} {angle}) (length {}) (name {} {EFFECT}) (number {} {EFFECT}))",mm(x.into()),mm(y.into()),mm(dx.abs()+dy.abs()),quoted(text(p,"name")?),quoted(text(p,"number")?)).map_err(|e|e.to_string())?;
    }
    out.push_str("))");
    Ok(out)
}
fn property(k: &str, v: &str, pos: &str, hide: bool) -> String {
    let hidden = if hide { " (hide yes)" } else { "" };
    format!(
        "(property {} {} (at {pos} 0) (effects (font (size 1.27 1.27)){hidden}))",
        quoted(k),
        quoted(v)
    )
}
fn render_object(
    o: &Value,
    data: &Value,
    project: &str,
    sheet: Uuid,
    pos: &impl Fn(i128, i128) -> String,
) -> Result<String, String> {
    let uid = element_id(o)?;
    let (x, y) = xy(o);
    let (x, y) = (i128::from(x), i128::from(y));
    let at = pos(x, y);
    let mut rot = value(o, "rotation").rem_euclid(360);
    Ok(match text(o, "type")? {
        t @ ("wire" | "bus") => format!(
            "({t} (pts (xy {at}) (xy {})) (stroke (width 0) (type default)) (uuid {uid}))",
            pos(i128::from(value(o, "x2")), i128::from(value(o, "y2")))
        ),
        "no_connect" => format!("(no_connect (at {at}) (uuid {uid}))"),
        "junction" => format!("(junction (at {at}) (diameter 0) (color 0 0 0 0) (uuid {uid}))"),
        t @ ("net_label" | "power" | "port" | "text") => {
            let (kind, shape) = match t {
                "text" => ("text", ""),
                "net_label" => ("label", ""),
                _ => ("global_label", "(shape bidirectional)"),
            };
            let label = if t == "text" {
                o["text"].as_str().unwrap_or("")
            } else {
                text(o, "name")?
            };
            if t == "text" {
                rot = rot.rem_euclid(180);
            }
            format!(
                "({kind} {} {shape} (at {at} {rot}) {EFFECT} (uuid {uid}))",
                quoted(label)
            )
        }
        "component" => {
            let name = libname(o)?;
            let reference = text(o, "name")?;
            let dnp = if o["dnp"] == true { "yes" } else { "no" };
            let value = o["value"].as_str().unwrap_or("");
            let model = &data["models"][text(o, "model_key")?];
            let land = geometry_resource(model, "land")?;
            let half_height = i128::from(o["h"].as_i64().unwrap_or(0)) / 2;
            let props = [
                property(
                    "Reference",
                    reference,
                    &pos(x, y + half_height + 2_000_000),
                    false,
                ),
                property("Value", value, &pos(x, y - half_height - 2_000_000), false),
                property("Footprint", text(&land, "footprint_id")?, &at, true),
            ]
            .join(" ");
            let mut pins = String::new();
            for p in rows(o, "pins") {
                let number = text(p, "number")?;
                write!(
                    pins,
                    "(pin {} (uuid {}))",
                    quoted(number),
                    Uuid::new_v5(&uid, number.as_bytes())
                )
                .map_err(|e| e.to_string())?;
            }
            format!(
                "(symbol (lib_id \"PCBCraft:{name}\") (at {at} {rot}) (unit 1) (in_bom yes) (on_board yes) (dnp {dnp}) (uuid {uid}) {props} {pins} (instances (project {} (path \"/{sheet}\" (reference {}) (unit 1)))))",
                quoted(project),
                quoted(reference)
            )
        }
        other => return Err(format!("未实现 {other} 的原理图格式映射")),
    })
}
fn sheet_text(data: &Value, project: &str) -> Result<String, String> {
    let sheet = id(data["design_id"].as_str().unwrap_or(project));
    // Translate the workbench origin onto the printable page. Each coordinate uses the same affine transform.
    let mut xmin = 0i128;
    let mut xmax = 0i128;
    let mut ymin = 0i128;
    let mut ymax = 0i128;
    let mut definitions = BTreeMap::new();
    for o in rows(data, "objects") {
        let (x, y) = xy(o);
        let margin = i128::from(value(o, "w").max(value(o, "h"))) / 2 + 5_000_000;
        xmin = xmin.min(i128::from(x) - margin);
        xmax = xmax.max(i128::from(x) + margin);
        ymin = ymin.min(i128::from(y) - margin);
        ymax = ymax.max(i128::from(y) + margin);
        if o.get("x2").is_some() {
            let ex = i128::from(value(o, "x2"));
            let ey = i128::from(value(o, "y2"));
            xmin = xmin.min(ex);
            xmax = xmax.max(ex);
            ymin = ymin.min(ey);
            ymax = ymax.max(ey);
        }
        if o["type"] == "component" {
            definitions.insert(libname(o)?, symbol(o)?);
        }
    }
    let pos = |x: i128, y: i128| {
        format!(
            "{} {}",
            mm(x - xmin + 15_000_000),
            mm(ymax - y + 15_000_000)
        )
    };
    let (paper_width, paper_height) = (
        (xmax - xmin + 30_000_000).max(297_000_000),
        (ymax - ymin + 30_000_000).max(210_000_000),
    );
    if paper_width > 1_200_000_000 || paper_height > 1_200_000_000 {
        return Err("导出图纸边界超出 KiCad 支持的纸张范围".into());
    }
    let mut out = format!(
        "(kicad_sch (version 20250114) (generator pcbcraft) (uuid {sheet}) (paper \"User\" {} {}) (lib_symbols\n{}\n)\n",
        mm(paper_width),
        mm(paper_height),
        definitions.into_values().collect::<Vec<_>>().join("\n")
    );
    for o in rows(data, "objects") {
        let line = render_object(o, data, project, sheet, &pos)?;
        writeln!(out, "{line}").map_err(|e| e.to_string())?;
    }
    out.push_str("(sheet_instances (path \"/\" (page \"1\"))))\n");
    Ok(out)
}
pub(super) fn export(
    session: &super::DesignSession,
    data: &Value,
    p: &Value,
) -> Result<Value, String> {
    let fmt = text(p, "format")?;
    let dest = Path::new(text(p, "path")?);
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let project = dest
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("需要输出文件名")?;
    let tmp = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let schem = tmp.path().join(format!("{project}.kicad_sch"));
    if fmt == "kicad" || p["engine"] == "kicad-cli" {
        fs::write(&schem, sheet_text(data, project)?).map_err(|e| e.to_string())?;
    }
    let output = match fmt {
        "kicad" => schem,
        "pdf" | "svg" | "erc" if p["engine"] != "kicad-cli" => {
            let out = tmp.path().join("drawing");
            let bytes = match fmt {
                "erc" => serde_json::to_vec_pretty(&super::erc::report(session, data)?)
                    .map_err(|e| e.to_string())?,
                "pdf" => super::super::plot::pdf(data)?,
                _ => super::super::plot::svg(data, false)?.into_bytes(),
            };
            fs::write(&out, bytes).map_err(|e| e.to_string())?;
            out
        }
        "pdf" | "svg" | "erc" => {
            let program = super::super::board::program();
            let mut cmd = Command::new(program);
            cmd.arg("sch");
            if fmt == "erc" {
                cmd.args(["erc", "--format", "json"]);
            } else {
                cmd.args(["export", fmt]);
            }
            let out = if fmt == "svg" {
                tmp.path().join("plots")
            } else {
                tmp.path().join("output")
            };
            let r = cmd
                .arg("--output")
                .arg(&out)
                .arg(&schem)
                .output()
                .map_err(|e| e.to_string())?;
            if !r.status.success() {
                return Err(String::from_utf8_lossy(&r.stderr).into_owned());
            }
            if fmt == "svg" {
                out.join(format!("{project}.svg"))
            } else {
                out
            }
        }
        other => return Err(format!("未知原理图导出格式 {other}")),
    };
    let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    let bytes = std::io::copy(
        &mut fs::File::open(output).map_err(|e| e.to_string())?,
        &mut staged,
    )
    .map_err(|e| e.to_string())?;
    if bytes == 0 {
        return Err("导出器未生成内容".into());
    }
    staged.persist_noclobber(dest).map_err(|e| e.to_string())?;
    Ok(json!({"format":fmt,"path":dest,"bytes":bytes}))
}
