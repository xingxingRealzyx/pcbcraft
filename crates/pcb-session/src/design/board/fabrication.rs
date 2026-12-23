//! Native multilayer manufacturing outputs. All files share the editor origin,
//! X-right / Y-up, viewed from the top, in mm with integer nm resolution.
//! Build and validate all geometry in memory before writing to the caller's
//! temporary staging directory. Never manufacture an imported display proxy.
mod drill;
mod gerber;
mod panel;
pub(in crate::design) use panel::panel_cam;
mod shape;
mod step;
mod verify;

pub(super) use shape::{drill_path, mask_core};

#[cfg(test)]
mod tests;

use crate::design::{DesignFile, geometry, stackup};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fmt::Write as _, fs, path::Path};

type Result<T> = std::result::Result<T, String>;
type Point = (i64, i64);

fn mm(n: i64) -> String {
    let abs = n.unsigned_abs();
    let sign = if n < 0 { "-" } else { "" };
    format!("{sign}{}.{:06}", abs / 1_000_000, abs % 1_000_000)
}

fn field(o: &Value, k: &str, default: i64) -> Result<i64> {
    let n = o.get(k).map_or(Ok(default), |value| {
        value.as_i64().ok_or_else(|| format!("{k} 需要整数"))
    })?;
    if n.unsigned_abs() >= 10_000_000_000 {
        return Err(format!("{k} 超出 4.6 公制坐标范围"));
    }
    Ok(n)
}

fn dim(o: &Value, k: &str, default: i64) -> Result<i64> {
    let n = field(o, k, default)?;
    if n <= 0 {
        return Err(format!("{k} 必须为正值（纳米）"));
    }
    Ok(n)
}

fn flag(o: &Value, k: &str, default: bool) -> Result<bool> {
    o.get(k).map_or(Ok(default), |value| {
        value.as_bool().ok_or_else(|| format!("{k} 需要布尔值"))
    })
}

fn at(o: &Value) -> Result<Point> {
    Ok((field(o, "x", 0)?, field(o, "y", 0)?))
}

fn angle(o: &Value) -> Result<i64> {
    Ok(field(o, "rotation", 0)?.rem_euclid(360))
}

fn place((a, b): Point, local: Point, rotation: i64) -> Point {
    let (x, y) = geometry::rotate((i128::from(local.0), i128::from(local.1)), rotation);
    (a + x as i64, b + y as i64)
}

fn bottom(o: &Value) -> Result<bool> {
    match geometry::layer_name(o["layer"].as_str().unwrap_or("F.Cu")) {
        "F.Cu" | "top_copper" => Ok(false),
        "B.Cu" | "bottom_copper" => Ok(true),
        layer => Err(format!("封装只能贴在外层，无法使用 {layer}")),
    }
}

// Quoted UTF-8 fields, with Ref/Val/Package/PosX/PosY/Rot/Side order.
// Pick-and-place uses footprint origins (not pad bounding-box centres).
fn csv(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

fn position(objects: &[Value], path: &Path) -> Result<Value> {
    let mut rows = String::from("Ref,Val,Package,PosX,PosY,Rot,Side\r\n");
    let mut refs = BTreeSet::new();
    for o in objects.iter().filter(|o| o["type"] == "footprint") {
        if flag(o, "dnp", false)? || flag(o, "exclude_from_pos_files", false)? {
            continue;
        }
        let name = o["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("封装 {} 缺少位号", o["id"]))?;
        if !refs.insert(name) {
            return Err(format!("贴片位号重复：{name}"));
        }
        let side = if bottom(o)? { "bottom" } else { "top" };
        let (x, y) = at(o)?;
        write!(
            rows,
            "{},{},{},{},{},{},{side}\r\n",
            csv(name),
            csv(o["value"].as_str().unwrap_or_default()),
            csv(o["library"].as_str().unwrap_or_default()),
            mm(x),
            mm(y),
            angle(o)?,
        )
        .expect("writing to String");
    }
    let count = refs.len();
    if count == 0 {
        return Err("没有可导出的贴装封装".into());
    }
    fs::write(path, rows).map_err(|e| e.to_string())?;
    Ok(json!({"placements":count,"diagnostics":[],
        "log":format!("{count} 个贴装位置，单位 mm，板坐标原点，顶视逆时针角度，底面坐标不镜像。")}))
}

pub(in crate::design) fn profile_points(o: &Value) -> Result<(Vec<Point>, bool)> {
    gerber::outline(o)
}

pub(super) fn text_paths(o: &Value, mirrored: bool) -> Result<Vec<Vec<Point>>> {
    gerber::text_paths(o, mirrored)
}

fn checked_objects(file: &DesignFile) -> Result<&[Value]> {
    if file.kind != "pcb" || file.data["imported_kicad"] == true {
        return Err("原生制造输出只接受完整的 PCBCraft PCB 文档".into());
    }
    stackup::validate(&file.data)?;
    geometry::check_storage("pcb", &file.data)?;
    Ok(file.data["objects"].as_array().ok_or("缺少 PCB 对象")?)
}

pub(super) fn export_rs274x(file: &DesignFile, path: &Path) -> Result<Value> {
    let (stack, _) = project(file, checked_objects(file)?, true)?;
    stack.write(path, gerber::Format::Rs274x)
}

pub(super) fn verify_plots(file: &DesignFile, path: &Path) -> Result<Value> {
    let (stack, holes) = project(file, checked_objects(file)?, true)?;
    verify::check(stack, &holes, path)
}

pub(super) fn export(file: &DesignFile, format: &str, staged: &Path) -> Result<Value> {
    let objects = checked_objects(file)?;
    if format == "bom" {
        let mut rows = String::from("Ref,Val,Package,Fit\r\n");
        let mut refs = BTreeSet::new();
        for part in objects.iter().filter(|o| o["type"] == "footprint") {
            if flag(part, "exclude_from_bom", false)? {
                continue;
            }
            let name = part["name"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or("物料缺少位号")?;
            if !refs.insert(name) {
                return Err(format!("物料位号重复：{name}"));
            }
            write!(
                rows,
                "{},{},{},{}\r\n",
                csv(name),
                csv(part["value"].as_str().unwrap_or_default()),
                csv(part["library"].as_str().unwrap_or_default()),
                if flag(part, "dnp", false)? {
                    "DNP"
                } else {
                    "Fit"
                }
            )
            .unwrap();
        }
        fs::write(staged, rows).map_err(|e| e.to_string())?;
        return Ok(json!({"parts":refs.len()}));
    }
    if format == "position" {
        return position(objects, staged);
    }
    let (gerbers, holes) = project(file, objects, format == "gerber")?;
    match format {
        "step" => step::write(file, &holes, staged),
        "gerber" => gerbers.write(staged, gerber::Format::X2),
        "drill" => holes.write(staged),
        _ => Err(format!("未知制造格式 {format}")),
    }
}

fn project(
    file: &DesignFile,
    objects: &[Value],
    plots: bool,
) -> Result<(gerber::Stack, drill::Holes)> {
    let layers = stackup::names(&file.data);
    let mut holes = drill::Holes::new(layers.len());
    let mut gerbers = gerber::Stack::new(layers);
    // A DNP belongs to the board variant, not the sealed footprint. Omit
    // its stencil features only, irrespective of parent/child object order.
    let mut unpopulated = BTreeSet::new();
    if plots {
        for fp in objects.iter().filter(|o| o["type"] == "footprint") {
            if flag(fp, "dnp", false)? {
                unpopulated.insert(fp["id"].as_str().ok_or("不装器件缺少 ID")?);
            }
        }
    }
    for o in objects {
        let result = match o["type"].as_str() {
            Some("pad" | "via") => {
                let fitted = !o["parent"]
                    .as_str()
                    .is_some_and(|id| unpopulated.contains(id));
                shape::land(o, &file.data["rules"], &mut gerbers, &mut holes, fitted)
            }
            Some("track" | "outline" | "silk" | "text" | "zone") => {
                if plots || o["type"] == "outline" {
                    gerbers.draw(o)
                } else {
                    Ok(())
                }
            }
            Some("footprint") if plots && o["dnp"] != true => gerbers.paste_windows(o),
            Some("footprint" | "keepout") => Ok(()),
            _ => Err(format!("不支持制造的图元 {}", o["type"])),
        };
        result.map_err(|e| format!("图元 {}：{e}", o["id"]))?;
    }
    if plots {
        gerbers.complete()?;
    }
    Ok((gerbers, holes))
}
