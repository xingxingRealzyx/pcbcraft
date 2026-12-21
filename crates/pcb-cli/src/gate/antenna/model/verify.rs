//! Compare the physical board, never object IDs or a cached "matched" flag.
use super::{
    Candidate, Design, FillRule, Path64, Paths64, Point64, Result, Value, artwork, clip, nm, point,
    rect, stackup,
};

fn integer(v: &Value, k: &str) -> Result<i64> {
    v[k].as_i64()
        .filter(|x| x.unsigned_abs() < (1 << 48))
        .ok_or_else(|| format!("缺少或越界的 {k}"))
}

fn shifted(mut path: Path64, origin: Point64) -> Path64 {
    for p in &mut path {
        p.x -= origin.x;
        p.y -= origin.y;
    }
    path
}

fn frame(d: &Design, data: &Value, objects: &[Value]) -> Result<(Point64, Path64)> {
    let mut outline = objects.iter().filter(|o| o["type"] == "outline");
    let contour = artwork::ring(&outline.next().ok_or("缺少板框")?["points"])?;
    let bounds = clip::get_bounds_path(&contour);
    let origin = Point64::new(bounds.left, bounds.top);
    if outline.next().is_some()
        || [bounds.right - bounds.left, bounds.bottom - bounds.top] != d.board_mm.map(nm)
    {
        return Err("板框外接尺寸与天线设计不符".into());
    }
    let layers = stackup::names(data);
    let raw = data["layers"].as_array().ok_or("缺少实际叠层")?;
    if layers != stackup::canonical(d.layers.len())
        || integer(data, "board_thickness_nm")? != nm(d.layers[d.layers.len() - 1].depth_mm)
    {
        return Err("铜层顺序、层数或板厚与天线设计不符".into());
    }
    for (i, l) in d.layers.iter().enumerate() {
        let actual = raw
            .iter()
            .find(|r| r["name"].as_str().and_then(|n| stackup::index(n, &layers)) == Some(i))
            .ok_or("实际铜层缺失")?;
        if integer(actual, "z_nm")? != nm(l.depth_mm)
            || integer(actual, "copper_nm")? != nm(l.copper_um / 1000.)
            || actual["er"].as_f64() != Some(l.er)
        {
            return Err(format!("{} 的层深、介电常数或铜厚与天线设计不符", l.name));
        }
    }
    Ok((origin, shifted(contour, origin)))
}

#[derive(Clone, Copy)]
struct Segment {
    a: Point64,
    b: Point64,
    width: i64,
}

impl Segment {
    // Compare collinear integer-nm intervals. The board can split, join or
    // reverse segments. Unmatched copper behind the drive plane is upstream
    // only when it is a direct continuation of the frozen first segment.
    fn covered(self, set: &[Self], upstream: Option<Self>) -> bool {
        let delta = |p: Point64| (i128::from(p.x - self.a.x), i128::from(p.y - self.a.y));
        let (dx, dy) = delta(self.b);
        let project = |p: Point64| {
            let (x, y) = delta(p);
            (x * dy == y * dx).then_some(x * dx + y * dy)
        };
        let length = dx * dx + dy * dy;
        let mut spans = vec![];
        for s in set.iter().filter(|s| s.width == self.width) {
            if let (Some(a), Some(b)) = (project(s.a), project(s.b)) {
                spans.push((a.min(b), a.max(b)));
            }
        }
        if let Some(s) = upstream.filter(|s| s.width == self.width) {
            if let (Some(a), Some(b)) = (project(s.a), project(s.b)) {
                if (0..=length).contains(&a) {
                    spans.push(if b > a { (0, a) } else { (a, length) });
                }
            }
        }
        spans.sort_unstable();
        let mut end = 0;
        for (a, b) in spans {
            if a > end {
                break;
            }
            end = end.max(b);
        }
        length > 0 && end >= length
    }
}

fn compare_tracks(candidate: &Candidate, board: &[Segment]) -> Result<()> {
    let design: Vec<_> = candidate
        .tracks
        .iter()
        .flat_map(|t| {
            t.points_mm.windows(2).map(|v| Segment {
                a: point(v[0]),
                b: point(v[1]),
                width: nm(t.width_mm),
            })
        })
        .collect();
    if !design.iter().all(|t| t.covered(board, None))
        || !board
            .iter()
            .all(|t| t.covered(&design, design.first().copied()))
    {
        return Err("顶层天线的走线宽度、中心线或分支与设计不符".into());
    }
    Ok(())
}

struct Board<'a> {
    design: &'a Design,
    layers: Vec<String>,
    reference: usize,
    origin: Point64,
    short: Option<[f64; 3]>,
    tracks: Vec<Segment>,
    other: Paths64,
    intermediate: Paths64,
    ground: Paths64,
}

impl Board<'_> {
    fn collect(&mut self, obj: &Value) -> Result<()> {
        let kind = obj["type"].as_str().ok_or("缺少图元类型")?;
        if !matches!(kind, "zone" | "track" | "pad" | "via") {
            if !matches!(kind, "footprint" | "keepout")
                && obj["layer"].as_str().is_some_and(stackup::is_copper)
            {
                return Err(format!("未识别铜层图元 {kind}"));
            }
            return Ok(());
        }
        let (first, last) = stackup::span(obj, &self.layers).ok_or("缺少图元层信息")?;
        let local = |x: &str, y: &str| -> Result<Point64> {
            Ok(Point64::new(
                integer(obj, x)? - self.origin.x,
                integer(obj, y)? - self.origin.y,
            ))
        };
        let signal = obj["net"] == self.design.net;
        let ground = obj["net"] == self.design.ground_net;
        if let Some(bounds) = obj.get("antenna_keepout_nm").filter(|_| signal) {
            let [x1, y1, x2, y2] = self.design.keepout_mm.map(nm);
            let expected = [
                x1 + self.origin.x,
                y1 + self.origin.y,
                x2 + self.origin.x,
                y2 + self.origin.y,
            ];
            if *bounds != serde_json::json!(expected) {
                return Err("走线声明的天线净空与设计不符".into());
            }
        }
        let other = if (1..self.reference).contains(&first) {
            &mut self.intermediate
        } else {
            &mut self.other
        };
        match kind {
            "zone" => {
                let polygons = obj["filled_polygons"]
                    .as_array()
                    .filter(|v| obj["filled"] == true && !v.is_empty())
                    .ok_or("天线净空核验需要先重铺铜")?;
                let set = if first == self.reference && ground {
                    &mut self.ground
                } else {
                    other
                };
                for p in polygons {
                    set.push(shifted(artwork::ring(p)?, self.origin));
                }
            }
            "track" => {
                if obj["pts"].is_array() || obj["arc"].is_object() || obj["mid_x"].is_number() {
                    return Err("请将非直线走线转换为线段后再核验".into());
                }
                let (a, b, width) = (local("x", "y")?, local("x2", "y2")?, integer(obj, "width")?);
                if signal && (first, last) == (0, 0) {
                    self.tracks.push(Segment { a, b, width });
                } else {
                    other.push(artwork::capsule(a, b, width)?);
                }
            }
            _ => {
                if kind == "pad"
                    && (obj["mount"] == "np_thru_hole"
                        || obj["plated"] == false && obj["drill"].as_i64().unwrap_or(0) > 0)
                {
                    return Ok(());
                }
                if kind == "via" && first == 0 && last >= self.reference {
                    if let Some([x, y, d]) = self.short {
                        if ground
                            && local("x", "y")? == point([x, y])
                            && integer(obj, "drill")? == nm(d)
                        {
                            self.short = None;
                        }
                    }
                }
                other.push(shifted(artwork::land(obj)?, self.origin));
            }
        }
        Ok(())
    }
}

pub(super) fn check(pcb: &Value, design: &Design, candidate: &Candidate) -> Result<()> {
    let top = design.geometry(candidate)?;
    let data = pcb.get("data").unwrap_or(pcb);
    let objects = data["objects"].as_array().ok_or("缺少实际板图对象")?;
    let (origin, outline) = frame(design, data, objects)?;
    let layers = stackup::names(data);
    let reference = stackup::index(&design.reference_layer, &layers).ok_or("缺少实际参考层")?;
    let mut board = Board {
        design,
        layers,
        reference,
        origin,
        short: candidate.short_mm,
        tracks: vec![],
        other: vec![],
        intermediate: vec![],
        ground: vec![],
    };
    for o in objects {
        board.collect(o)?;
    }
    compare_tracks(candidate, &board.tracks)?;
    if board.short.is_some() {
        return Err("缺少位置、钻径及接地跨度对应的天线短接过孔".into());
    }
    if !clip::difference_64(&top, &vec![outline], FillRule::NonZero).is_empty() {
        return Err("天线铜线超出实际板框".into());
    }
    let keepout = vec![rect(design.keepout_mm)];
    let area = clip::get_bounds_paths(&keepout);
    let foreign: Paths64 = board
        .other
        .iter()
        .chain(&board.intermediate)
        .chain(&board.ground)
        .filter(|p| {
            let b = clip::get_bounds_path(p);
            b.left < area.right && b.right > area.left && b.top < area.bottom && b.bottom > area.top
        })
        .cloned()
        .collect();
    if !clip::intersect_64(&foreign, &keepout, FillRule::NonZero).is_empty() {
        return Err("各层实铜侵入天线净空".into());
    }
    let [width, height] = design.board_mm;
    let margin = design.ground_inset_mm;
    if board.ground.is_empty()
        || clip::get_bounds_paths(&board.ground)
            != clip::get_bounds_path(&rect([margin, margin, width - margin, height - margin]))
    {
        return Err("参考地铜面的实际范围或内缩量与设计不符".into());
    }
    let feed = clip::difference_64(&top, &keepout, FillRule::NonZero);
    if feed.is_empty() {
        return Err("缺少位于参考地上的馈线".into());
    }
    let bounds = clip::get_bounds_paths(&feed);
    board
        .intermediate
        .retain(|p| bounds.intersects(&clip::get_bounds_path(p)));
    if !clip::intersect_64(&board.intermediate, &feed, FillRule::NonZero).is_empty() {
        return Err("天线馈线与指定参考地之间出现中间层铜线或铜面".into());
    }
    board
        .ground
        .retain(|p| bounds.intersects(&clip::get_bounds_path(p)));
    if !clip::difference_64(&feed, &board.ground, FillRule::NonZero).is_empty() {
        return Err("净空外的天线馈线下方缺少连续参考地实铜".into());
    }
    Ok(())
}
