//! Faceted AP214 mechanical interchange. Each prism is a closed shell with
//! shared vertices; the top and bottom faces have real cut-out loops.
//! This deliberately names package envelopes as such and reports each one.
//! It is not a substitute for an attached vendor model.
use super::{DesignFile, Point, Result, bottom, dim, drill::Holes, field, flag, gerber, mm};
use clipper2_rust::{self as clip, EndType, FillRule, JoinType, Path64, Paths64, Point64};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

fn timestamp() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut year = 1970;
    let mut days = seconds / 86_400;
    let leap = |y: u64| u64::from(y % 4 == 0 && (y % 100 != 0 || y % 400 == 0));
    while days >= 365 + leap(year) {
        days -= 365 + leap(year);
        year += 1;
    }
    let mut month = 1;
    for length in [31, 28 + leap(year), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    format!(
        "{year:04}-{month:02}-{:02}T{:02}:{:02}:{:02}Z",
        days + 1,
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

struct Step {
    body: String,
    next: usize,
    solids: Vec<usize>,
}

fn refs(seq: &[usize]) -> String {
    seq.iter()
        .map(|n| format!("#{n}"))
        .collect::<Vec<_>>()
        .join(",")
}

impl Step {
    fn start() -> Self {
        let body=format!("ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('PCBCraft faceted board with approximate package envelopes'),'2;1');
FILE_NAME('Board.step','{}',('PCBCraft'),('PCBCraft'),'PCBCraft','PCBCraft','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#2);
#2=APPLICATION_CONTEXT('automotive design');
#3=SHAPE_DEFINITION_REPRESENTATION(#4,#10);
#4=PRODUCT_DEFINITION_SHAPE('','',#5);
#5=PRODUCT_DEFINITION('design','',#6,#9);
#6=PRODUCT_DEFINITION_FORMATION('','',#7);
#7=PRODUCT('PCB','PCB','Mechanical preview',(#8));
#8=PRODUCT_CONTEXT('',#2,'mechanical');
#9=PRODUCT_DEFINITION_CONTEXT('part definition',#2,'design');
#11=(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#15)) GLOBAL_UNIT_ASSIGNED_CONTEXT((#12,#13,#14)) REPRESENTATION_CONTEXT('','3D'));
#12=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));
#13=(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.));
#14=(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT());
#15=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-06),#12,'distance_accuracy_value','');
#16=DIRECTION('',(0.,0.,1.));
#17=DIRECTION('',(0.,0.,-1.));
#18=DIRECTION('',(1.,0.,0.));
#19=CARTESIAN_POINT('',(0.,0.,0.));
#20=AXIS2_PLACEMENT_3D('',#19,#16,#18);
",timestamp());
        Self {
            body,
            next: 21,
            solids: vec![20],
        }
    }

    fn entity(&mut self, s: &str) -> usize {
        let n = self.next;
        writeln!(self.body, "#{n}={s};").unwrap();
        self.next += 1;
        n
    }

    fn vertex(&mut self, p: Point64, z: i64) -> usize {
        self.entity(&format!(
            "CARTESIAN_POINT('',({},{},{}))",
            mm(p.x),
            mm(p.y),
            mm(z)
        ))
    }

    fn bound(&mut self, vertices: &[usize], outer: bool) -> usize {
        let ring = self.entity(&format!("POLY_LOOP('',({}))", refs(vertices)));
        let tag = if outer {
            "FACE_OUTER_BOUND"
        } else {
            "FACE_BOUND"
        };
        self.entity(&format!("{tag}('',#{ring},.T.)"))
    }

    fn face(&mut self, edges: &[usize], origin: usize, normal: usize, axis: usize) -> usize {
        let axis = self.entity(&format!(
            "AXIS2_PLACEMENT_3D('',#{origin},#{normal},#{axis})"
        ));
        let plane = self.entity(&format!("PLANE('',#{axis})"));
        self.entity(&format!("FACE_SURFACE('',({}),#{plane},.T.)", refs(edges)))
    }

    // CCW exterior and clockwise interior rings keep material on the left
    // of the directed edge, so the outward wall normal is always (dy,-dx).
    fn prism(&mut self, label: &str, paths: &Paths64, low: i64, high: i64) {
        let mut faces = Vec::new();
        let mut top = Vec::new();
        let mut base = Vec::new();
        let mut origin = (0, 0);
        for (index, ring) in paths.iter().enumerate() {
            let lower: Vec<_> = ring.iter().map(|p| self.vertex(*p, low)).collect();
            let upper: Vec<_> = ring.iter().map(|p| self.vertex(*p, high)).collect();
            if index == 0 {
                origin = (lower[0], upper[0]);
            }
            top.push(self.bound(&upper, index == 0));
            base.push(self.bound(&lower.iter().copied().rev().collect::<Vec<_>>(), index == 0));
            for i in 0..ring.len() {
                let j = (i + 1) % ring.len();
                let edge = self.bound(&[lower[i], lower[j], upper[j], upper[i]], true);
                let dx = ring[j].x - ring[i].x;
                let dy = ring[j].y - ring[i].y;
                let normal = self.entity(&format!("DIRECTION('',({dy}.,{}.,0.))", -dx));
                faces.push(self.face(&[edge], lower[i], normal, 16));
            }
        }
        faces.push(self.face(&top, origin.1, 16, 18));
        faces.push(self.face(&base, origin.0, 17, 18));
        let shell = self.entity(&format!("CLOSED_SHELL('',({}))", refs(&faces)));
        let solid = self.entity(&format!("FACETED_BREP('{label}',#{shell})"));
        self.solids.push(solid);
    }
    fn finish(mut self) -> String {
        writeln!(
            self.body,
            "#10=FACETED_BREP_SHAPE_REPRESENTATION('',({}),#11);\nENDSEC;\nEND-ISO-10303-21;",
            refs(&self.solids)
        )
        .unwrap();
        self.body
    }
}

fn profile(o: &Value) -> Result<Path64> {
    let (ring, closed) = gerber::outline(o)?;
    if !closed {
        return Err("STEP 导出需要封闭板框".into());
    }
    let mut path: Path64 = ring.into_iter().map(|(x, y)| Point64::new(x, y)).collect();
    if !clip::is_positive(&path) {
        path.reverse();
    }
    Ok(path)
}

fn corner((x, y): Point) -> Point64 {
    Point64::new(x, y)
}

fn board(objects: &[Value], holes: &Holes, layer: usize) -> Result<Paths64> {
    let mut outlines = objects.iter().filter(|o| o["type"] == "outline");
    let outer = profile(outlines.next().ok_or("STEP 导出需要板框")?)?;
    if outlines.next().is_some() {
        return Err("STEP 导出要求单个封闭板框".into());
    }
    let mut cuts = Vec::new();
    for (diameter, start, end) in holes.tools(layer) {
        // Inflate the NC centreline by the actual drill radius. Curve
        // tessellation is independent of board size, chord error <= 1 µm.
        let line = if start == end {
            vec![corner(start)]
        } else {
            vec![corner(start), corner(end)]
        };
        let mut cut = clip::inflate_paths_64(
            &vec![line],
            diameter as f64 / 2.0,
            JoinType::Round,
            EndType::Round,
            2.0,
            1000.0,
        );
        if cut.len() != 1 || cut[0].len() < 3 {
            return Err("无法为钻孔构造 STEP 轮廓".into());
        }
        cuts.append(&mut cut);
    }
    let mut paths = clip::difference_64(&vec![outer], &cuts, FillRule::NonZero);
    if paths.len() != cuts.len() + 1
        || paths.iter().filter(|path| clip::is_positive(path)).count() != 1
    {
        return Err("STEP 孔槽重叠、穿过板边或板框拓扑无效".into());
    }
    paths.sort_by_key(|p| !clip::is_positive(p));
    Ok(paths)
}

pub(super) fn write(file: &DesignFile, holes: &Holes, path: &Path) -> Result<Value> {
    let objects = file.data["objects"].as_array().ok_or("缺少器件")?;
    let layers = super::stackup::names(&file.data);
    let thickness = dim(
        &file.data,
        "board_thickness_nm",
        field(
            &file.data,
            "thickness_nm",
            super::stackup::default_thickness(layers.len()),
        )?,
    )?;
    let low = -thickness / 2;
    let high = low + thickness;
    let mut scene = Step::start();
    let mut diagnostics = Vec::new();
    let boundaries = holes.boundaries();
    if boundaries.len() == 2 {
        scene.prism("BOARD", &board(objects, holes, 0)?, low, high);
    } else {
        let depths = super::stackup::positions_nm(&file.data, &layers);
        for pair in boundaries.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let label = format!("BOARD L{}-L{}", a + 1, b + 1);
            scene.prism(
                &label,
                &board(objects, holes, a)?,
                high - depths[b],
                high - depths[a],
            );
        }
    }
    if file.data.get("board_thickness_nm").is_none() && file.data.get("thickness_nm").is_none() {
        diagnostics.push(json!({"code":"DEFAULT_THICKNESS","severity":"warning","message":format!("未指定板厚，STEP 按 {} mm 建模。",mm(thickness))}));
    }
    let mut count = 0;
    for part in objects.iter().filter(|o| o["type"] == "footprint") {
        if flag(part, "dnp", false)? || flag(part, "exclude_from_step", false)? {
            continue;
        }
        let name = part["name"].as_str().unwrap_or("?");
        let envelope = if part.get("body_size_nm").is_some() {
            let ([dx, dy], [w, h]) =
                super::geometry::local_body(part).ok_or("封装本体尺寸或偏置无效")?;
            let rotation = super::angle(part)?;
            let (x, y) = super::place(super::at(part)?, (dx, dy), rotation);
            profile(&json!({"x":x,"y":y,"w":w,"h":h,"rotation":rotation}))?
        } else if part.get("w").is_some() && part.get("h").is_some() {
            profile(part)?
        } else {
            diagnostics.push(
                json!({"code":"MISSING_ENVELOPE","object_id":part["id"],"severity":"warning",
                "message":format!("{name} 缺少包络尺寸，STEP 已跳过此器件。")}),
            );
            continue;
        };
        let height = dim(part, "height_nm", 1_000_000)?;
        let (base, top) = if bottom(part)? {
            (low - height, low)
        } else {
            (high, high + height)
        };
        let label: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        scene.prism(&format!("ENVELOPE {label}"), &vec![envelope], base, top);
        diagnostics.push(
            json!({"code":"PACKAGE_ENVELOPE","object_id":part["id"],"severity":"warning",
            "message":format!("{name} 使用 {} mm 高的封装包络，未装配供应商模型。",mm(height))}),
        );
        count += 1;
    }
    fs::write(path, scene.finish()).map_err(|e| e.to_string())?;
    Ok(
        json!({"diagnostics":diagnostics,"envelopes":count,"board_solids":boundaries.len()-1,
        "log":format!("STEP AP214 机械预览，板厚 {} mm，{} 个孔槽，{count} 个器件包络。缺少高度时按 1 mm，未包含焊盘和器件实体细节。",mm(thickness),holes.len())}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_envelope_follows_declared_centre_and_size_after_rotation() {
        let file = DesignFile::new(
            "pcb",
            "Offset.PcbDoc".into(),
            json!({"board_thickness_nm":1_600_000, "objects":[
                {"id":"e","type":"outline","x":0,"y":0,"w":40_000_000,"h":40_000_000},
                {"id":"f","name":"J1","type":"footprint","x":10_000_000,"y":7_000_000,
                 "w":10_000_000,"h":6_000_000,"body_size_nm":[4_000_000,2_000_000],
                 "body_offset_nm":[2_000_000,1_000_000],"rotation":90,"layer":"B.Cu"}
            ]}),
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("offset.step");
        super::super::export(&file, "step", &path).unwrap();
        let text = fs::read_to_string(path).unwrap();
        for x in [8, 10] {
            for y in [3, 7] {
                assert!(text.contains(&format!(
                    "CARTESIAN_POINT('',({x}.000000,{y}.000000,-1.800000))"
                )));
            }
        }
    }
}
