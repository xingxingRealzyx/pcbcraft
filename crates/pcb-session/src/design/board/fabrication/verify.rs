//! Read the exact CAM subset generated for domestic orders. Decode tool
//! definitions, flashes, paths, contours and NC cuts as integer nm geometry.
//! Never regenerate bytes for comparison. Reject unsupported modes instead of
//! guessing their meaning or treating ignored operations as a passing check.
use super::{
    Point, Result,
    drill::{Group, Holes, Tools},
    gerber::{Image, Layer, Primitive, Stack},
    shape::Aperture,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    iter::Peekable,
    path::Path,
    str::Lines,
};

type Reader<'a> = Peekable<Lines<'a>>;

fn expect(input: &mut Reader, required: &str) -> Result<()> {
    if input.next() == Some(required) {
        Ok(())
    } else {
        Err(format!("缺少或错置 {required}"))
    }
}

// Gerber X/Y use fixed 4.6, without a decimal point. Tool dimensions and
// Excellon X/Y always have an explicit decimal point and six places.
fn nm(s: &str, decimal: bool) -> Result<i64> {
    fn digits(s: &str) -> Result<i64> {
        if s.len() > 10 || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err("超出 4.6 公制范围".into());
        }
        s.parse::<i64>().map_err(|_| "空坐标".into())
    }
    let unsigned = s.strip_prefix('-').unwrap_or(s);
    let n = if decimal {
        let (whole, frac) = unsigned.split_once('.').ok_or("缺少公制小数点")?;
        if whole.len() > 4 || frac.len() != 6 {
            return Err("公制小数位数无效".into());
        }
        digits(whole)? * 1_000_000 + digits(frac)?
    } else {
        digits(unsigned)?
    };
    Ok(if s.starts_with('-') { -n } else { n })
}

fn xy(s: &str, decimal: bool) -> Result<Point> {
    let (x, y) = s
        .strip_prefix('X')
        .and_then(|s| s.split_once('Y'))
        .ok_or("缺少 X/Y 坐标")?;
    Ok((nm(x, decimal)?, nm(y, decimal)?))
}

#[derive(Debug, PartialEq)]
enum Tool {
    Basic(Aperture),
    Macro(Vec<Part>),
}

#[derive(Debug, Ord, PartialOrd, Eq, PartialEq)]
enum Part {
    Box(i64, i64, i64),
    Disc(i64, Point, i64),
}

impl Tool {
    // Validate the entire macro, including rotation about the aperture
    // origin, against the physical pad. Never reduce it to a bounding box.
    fn matches(&self, expected: Aperture) -> bool {
        let Self::Macro(parts) = self else {
            return *self == Self::Basic(expected);
        };
        let Aperture::Rectangle {
            w,
            h,
            radius,
            rotation,
        } = expected
        else {
            return false;
        };
        let diameter = 2 * radius;
        let (x, y) = (w - diameter, h - diameter);
        let mut required = vec![];
        if x > 0 {
            required.push(Part::Box(x, h, rotation));
        }
        if diameter > 0 {
            if y > 0 {
                required.push(Part::Box(w, y, rotation));
            }
            let mut centres = BTreeSet::new();
            for a in [-x / 2, x / 2] {
                for b in [-y / 2, y / 2] {
                    centres.insert((a, b));
                }
            }
            for centre in centres {
                required.push(Part::Disc(diameter, centre, rotation));
            }
        }
        required.sort();
        &required == parts
    }
}

fn macro_tool(input: &mut Reader) -> Result<Tool> {
    let mut parts = Vec::new();
    for line in input.by_ref() {
        if line == "%" && !parts.is_empty() {
            parts.sort();
            return Ok(Tool::Macro(parts));
        }
        let fields = line
            .strip_suffix('*')
            .ok_or("宏指令未结束")?
            .split(',')
            .collect::<Vec<_>>();
        let rotation = |s: &str| s.parse::<i64>().map_err(|_| "光圈旋转角度无效");
        parts.push(match fields.as_slice() {
            ["21", "1", w, h, "0", "0", angle] => {
                Part::Box(nm(w, true)?, nm(h, true)?, rotation(angle)?)
            }
            ["1", "1", d, x, y, angle] => {
                Part::Disc(nm(d, true)?, (nm(x, true)?, nm(y, true)?), rotation(angle)?)
            }
            _ => return Err("光圈宏包含未知图元".into()),
        });
    }
    Err("光圈宏未结束".into())
}

fn basic_tool(body: &str) -> Result<Tool> {
    let (shape, params) = body.split_once(',').ok_or("缺少光圈参数")?;
    let aperture = match shape {
        "C" => Aperture::Circle(nm(params, true)?),
        "O" | "R" => {
            let (w, h) = params.split_once('X').ok_or("缺少光圈宽高")?;
            let (w, h) = (nm(w, true)?, nm(h, true)?);
            Aperture::Rectangle {
                w,
                h,
                radius: if shape == "O" { w.min(h) / 2 } else { 0 },
                rotation: 0,
            }
        }
        _ => return Err("未知光圈".into()),
    };
    Ok(Tool::Basic(aperture))
}

fn apertures<'a>(input: &mut Reader<'a>) -> Result<BTreeMap<&'a str, Tool>> {
    let mut tools = BTreeMap::new();
    while let Some(line) = input.next() {
        if line == "G01*" {
            return Ok(tools);
        }
        let mut add = line;
        let definition = if let Some(tag) = line
            .strip_prefix("%AMPCBC")
            .and_then(|s| s.strip_suffix('*'))
        {
            let tool = macro_tool(input)?;
            add = input.next().ok_or("缺少宏光圈")?;
            Some((tag, tool))
        } else {
            None
        };
        let add = add
            .strip_prefix("%ADD")
            .and_then(|s| s.strip_suffix("*%"))
            .ok_or("未知 Gerber 指令")?;
        let (code, body) = add.split_at(
            add.find(|c: char| !c.is_ascii_digit())
                .ok_or("光圈缺少形状")?,
        );
        if code.starts_with('0') || code.parse::<usize>().unwrap_or(0) < 10 {
            return Err("光圈编号无效".into());
        }
        let tool = if let Some((tag, tool)) = definition {
            if tag != code || body.strip_prefix("PCBC") != Some(tag) {
                return Err("光圈宏引用不一致".into());
            }
            tool
        } else {
            basic_tool(body)?
        };
        if tools.insert(code, tool).is_some() {
            return Err("光圈重复定义".into());
        }
    }
    Err("缺少直线插补指令".into())
}

fn operation(input: &mut Reader, op: &str, point: Point) -> Result<()> {
    let raw = input
        .next()
        .and_then(|s| s.strip_suffix(op))
        .ok_or_else(|| format!("缺少绘制指令 {op}"))?;
    let actual = xy(raw, false)?;
    if actual != point {
        return Err(format!("坐标偏差 {actual:?}，期望 {point:?} nm"));
    }
    Ok(())
}

#[derive(Default)]
struct Counts {
    strokes: usize,
    regions: usize,
    flashes: usize,
}

fn gerber(raw: &str, image: &Image) -> Result<Counts> {
    let mut input = raw.lines().peekable();
    for header in ["%FSLAX46Y46*%", "%MOMM*%", "%LPD*%"] {
        expect(&mut input, header)?;
    }
    let tools = apertures(&mut input)?;
    let mut selected = None;
    let mut used = BTreeSet::new();
    let mut counts = Counts::default();
    for primitive in &image.0 {
        if let Some(code) = input.next_if(|s| s.starts_with('D')) {
            let number = code[1..].strip_suffix('*').ok_or("D 码未结束")?;
            selected = Some(tools.get(number).ok_or("未定义的光圈")?);
            used.insert(number);
        }
        let tool = selected.ok_or("未选择光圈")?;
        match primitive {
            Primitive::Flash(aperture, point) => {
                if !tool.matches(*aperture) {
                    return Err(format!("闪绘光圈与焊盘不符 {point:?} nm"));
                }
                operation(&mut input, "D03*", *point)?;
                counts.flashes += 1;
            }
            Primitive::Stroke(width, points) => {
                if !tool.matches(Aperture::Circle(*width)) {
                    return Err("线宽或光圈形状不符".into());
                }
                operation(&mut input, "D02*", points[0])?;
                for &p in &points[1..] {
                    operation(&mut input, "D01*", p)?;
                }
                counts.strokes += points.len() - 1;
            }
            Primitive::Region(points) => {
                expect(&mut input, "G36*")?;
                operation(&mut input, "D02*", points[0])?;
                for &p in &points[1..] {
                    operation(&mut input, "D01*", p)?;
                }
                operation(&mut input, "D01*", points[0])?;
                expect(&mut input, "G37*")?;
                counts.regions += 1;
            }
        }
    }
    expect(&mut input, "M02*")?;
    if input.next().is_some() || used.len() != tools.len() {
        return Err("存在多余指令或未用光圈".into());
    }
    Ok(counts)
}

fn excellon(raw: &str, group: Group, function: &str, expected: &Tools) -> Result<usize> {
    let mut input = raw.lines().peekable();
    let plating = if group.plated { "PLATED" } else { "NON_PLATED" };
    for header in [
        "M48",
        &format!("; #@! TF.FileFunction,{function}"),
        "METRIC",
        &format!(";TYPE={plating}"),
    ] {
        expect(&mut input, header)?;
    }
    if group.micro {
        expect(&mut input, ";VIA=MICRO")?;
    }
    let mut tools = BTreeMap::new();
    while let Some(tool) = input.next_if(|s| s.starts_with('T')) {
        let (code, size) = tool.split_once('C').ok_or("缺少钻头直径")?;
        let number = code[1..].parse::<usize>().map_err(|_| "钻头编号无效")?;
        if code != format!("T{number:02}")
            || number == 0
            || tools.insert(code, nm(size, true)?).is_some()
        {
            return Err("钻头编号无效或重复".into());
        }
    }
    for line in ["G90", "%", "G05"] {
        expect(&mut input, line)?;
    }
    let mut slots = 0;
    let mut actual = Tools::new();
    while let Some(code) = input.next_if(|s| s.starts_with('T')) {
        let diameter = tools.remove(code).ok_or("未定义钻头或重复切换")?;
        let hits = actual.entry(diameter).or_default();
        while let Some(cut) = input.next_if(|s| s.starts_with('X')) {
            let cut = if let Some((a, b)) = cut.split_once("G85") {
                slots += 1;
                let (a, b) = (xy(a, true)?, xy(b, true)?);
                if a == b {
                    return Err("零长度槽孔".into());
                }
                (a, b)
            } else {
                let point = xy(cut, true)?;
                (point, point)
            };
            hits.push(cut);
        }
    }
    expect(&mut input, "M30")?;
    if input.next().is_some() || !tools.is_empty() || &actual != expected {
        return Err("钻孔数、孔径、孔位或槽孔端点不符".into());
    }
    Ok(slots)
}

fn read(path: &Path, name: &str, hashes: &mut Value) -> Result<String> {
    let file = path.join(name);
    let error = |e| format!("{name} 读取失败 {e}");
    if !file.symlink_metadata().map_err(error)?.is_file() {
        return Err(format!("制造文件需要常规文件 {name}"));
    }
    let raw = fs::read_to_string(file).map_err(error)?;
    hashes[name] = json!(format!("{:x}", Sha256::digest(raw.as_bytes())));
    Ok(raw)
}

pub(super) fn check(stack: Stack, holes: &Holes, path: &Path) -> Result<Value> {
    let mut hashes = json!({});
    let mut totals = Counts::default();
    let mut layers = vec![];
    let mut profile_edges = 0;
    let mut bounds = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    for (layer, image) in stack.images {
        let (name, function) = layer.label(&stack.layers);
        let file = format!("Board-{name}.gbr");
        let counts = gerber(&read(path, &file, &mut hashes)?, &image)
            .map_err(|e| format!("{file} 反解析失败，{e}"))?;
        if layer == Layer::Profile {
            profile_edges = counts.strokes;
            for primitive in &image.0 {
                let Primitive::Stroke(_, points) = primitive else {
                    return Err("板框图元不符".into());
                };
                for &(x, y) in points {
                    bounds = [
                        bounds[0].min(x),
                        bounds[1].min(y),
                        bounds[2].max(x),
                        bounds[3].max(y),
                    ];
                }
            }
        }
        layers.push(json!({"file":file,"file_function":function,
            "strokes":counts.strokes,"flashes":counts.flashes,"regions":counts.regions}));
        totals.strokes += counts.strokes;
        totals.flashes += counts.flashes;
        totals.regions += counts.regions;
    }
    let mut slots = 0;
    for (&group, tools) in &holes.groups {
        let (name, function) = group.labels(stack.layers.len());
        let file = format!("Board-{name}.drl");
        slots += excellon(&read(path, &file, &mut hashes)?, group, &function, tools)
            .map_err(|e| format!("{file} 反解析失败，{e}"))?;
    }
    for item in fs::read_dir(path).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        let name = item.file_name();
        let name = name.to_str().ok_or("无效制造文件名")?;
        let plot = Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("gbr") || ext.eq_ignore_ascii_case("drl"));
        if plot && hashes.get(name).is_none() {
            return Err(format!("意外制造文件 {name}"));
        }
    }
    Ok(
        json!({"valid":true,"format":"RS-274X","gerbers":layers.len(),"drill_files":holes.groups.len(),
        "strokes":totals.strokes,"regions":totals.regions,"flashes":totals.flashes,
        "holes":holes.len(),"slots":slots,"profile_edges":profile_edges,"profile_bounds_nm":bounds,
        "layers":layers,"sha256":hashes}),
    )
}
