//! Layout uses the exact integer profile used by the Gerber plotter.
//! Rail + row + tab union must yield a single connected workpiece. The
//! C+1 bridges per row separate the waste into exactly R+1 closed pockets.
use super::{MM, Point, Result, issue};
use crate::design::{board, geometry};
use clipper2_rust::{self as clip, FillRule, Path64, Point64 as Pt};
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
pub(in crate::design) struct Layout {
    pub rows: i64,
    pub columns: i64,
    pub gap: i64,
    pub rail: i64,
    pub bridge: i64,
    pub drill: i64,
    pub width: i64,
    pub height: i64,
    pub board_width: i64,
    pub board_height: i64,
    pub source_min: Point,
    pub board: Vec<Point>,
    pub origins: Vec<Point>,
    pub tabs: Vec<Point>,
    pub tooling: Vec<Point>,
    pub utilization_pct: f64,
}

fn param(p: &Value, key: &str, initial: i64, min: i64, max: i64) -> Result<i64> {
    let Some(v) = p.get(key) else {
        return Ok(initial);
    };
    v.as_i64()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{key} 需要 {min} 至 {max} 的整数"))
}

fn rectangle(x: i64, y: i64, w: i64, h: i64) -> Path64 {
    vec![
        Pt::new(x, y),
        Pt::new(x + w, y),
        Pt::new(x + w, y + h),
        Pt::new(x, y + h),
    ]
}

// A convex profile with straight, parallel sides at the tab anchors permits
// rounded corners and chamfers. Do not silently replace notches by a rectangle.
fn outline(data: &Value) -> Result<(Path64, Point, i64, i64)> {
    let mut edges = data["objects"]
        .as_array()
        .ok_or("板图需要对象列表")?
        .iter()
        .filter(|o| o["type"] == "outline");
    let edge = edges.next().ok_or("请先绘制一个闭合板框")?;
    let (points, closed) = board::panel_outline(edge)?;
    if edges.next().is_some() || !closed || points.len() > 512 {
        return Err("拼板需单个闭合轮廓，最多 512 个顶点".into());
    }
    let mut path = points
        .iter()
        .map(|&(x, y)| Pt::new(x, y))
        .collect::<Path64>();
    if !clip::is_positive(&path) {
        path.reverse();
    }
    if path.iter().enumerate().any(|(i, a)| {
        let b = path[(i + 1) % path.len()];
        path.iter().any(|c| {
            i128::from(b.x - a.x) * i128::from(c.y - a.y)
                < i128::from(b.y - a.y) * i128::from(c.x - a.x)
        })
    }) {
        return Err("拼板需要凸板框，凹槽、内切口或自交轮廓请单独处理".into());
    }
    let bounds = clip::get_bounds_path(&path);
    for pt in &mut path {
        pt.x -= bounds.left;
        pt.y -= bounds.top;
    }
    Ok((
        path,
        (bounds.left, bounds.top),
        bounds.right - bounds.left,
        bounds.bottom - bounds.top,
    ))
}

impl Layout {
    pub(super) fn build(data: &Value, params: &Value, out: &mut Vec<Value>) -> Result<Self> {
        let rows = param(params, "rows", 2, 1, 32)?;
        let columns = param(params, "columns", 3, 1, 32)?;
        let gap = param(params, "gap", 2 * MM, 1, 20 * MM)?;
        let rail = param(params, "rail", 5 * MM, 1, 50 * MM)?;
        let drill = param(params, "drill", 2 * MM, 0, 10 * MM)?;
        let bridge = param(params, "bridge", 3 * MM, 1, 50 * MM)?;
        if rows * columns > 128 {
            return Err("单个拼板最多 128 片".into());
        }
        let (path, source_min, w, h) = outline(data)?;
        if gap < MM {
            out.push(issue("PANEL_GAP", "铣槽宽度小于 1 mm，增大板间距后重试"));
        }
        if rail < 3 * MM {
            out.push(issue("PANEL_RAIL", "四周工艺边需要至少 3 mm"));
        }
        if drill > 0 && (rail / 2 * 2 < drill + 2 * MM || !(MM..=6 * MM).contains(&drill)) {
            out.push(issue(
                "PANEL_HOLE",
                "定位孔直径应为 1 至 6 mm，距工艺边内外沿各留 1 mm。设 0 可关闭",
            ));
        }
        let rule = |key: &str| data["rules"][key].as_i64().unwrap_or(0);
        // The nearer edge of the hole is at least this far from either
        // side of the rail. Round down when a rail is an odd number of nm.
        let land = (rail / 2 * 2 - drill) / 2;
        if drill > 0
            && (drill < rule("min_drill")
                || land < rule("board_edge_clearance")
                || land + gap < rule("hole_clearance"))
        {
            out.push(issue(
                "PANEL_TOOL_RULE",
                "定位孔不满足工程的最小孔径、孔距或板边净距，请调整工艺边与孔径",
            ));
        }
        if rows * columns > 1 && gap + 400_000 < rule("hole_clearance") {
            out.push(issue(
                "PANEL_HOLE_GAP",
                "板间距不足以保证跨单板的最小孔距，请加大铣槽间距",
            ));
        }
        let width = columns * w + (columns + 1) * gap + 2 * rail;
        let height = rows * h + (rows + 1) * gap + 2 * rail;
        let tab_y = (h - bridge) / 2;
        for x in [0, w] {
            let mut edge = path.iter().filter(|pt| pt.x == x).map(|pt| pt.y);
            let base = edge.next().ok_or("轮廓缺少边界")?;
            let (lo, hi) = edge.fold((base, base), |(a, b), y| (a.min(y), b.max(y)));
            if bridge < MM || lo + gap > tab_y || hi < tab_y + bridge + gap {
                out.push(issue(
                    "PANEL_BRIDGE",
                    "桥宽至少 1 mm，左右直边须覆盖桥位并在两端各预留一个铣槽宽度",
                ));
                break;
            }
        }
        let mut origins = vec![];
        let mut tabs = vec![];
        for row in (0..rows).rev() {
            let y = rail + gap + row * (gap + h);
            for col in 0..=columns {
                let x = rail + col * (gap + w);
                if col < columns {
                    origins.push((x + gap, y));
                }
                tabs.push((x, y + tab_y));
            }
        }
        let tooling = if drill == 0 {
            vec![]
        } else {
            let a = rail / 2;
            vec![
                (a, a),
                (width - a, a),
                (width - a, height - a),
                (a, height - a),
            ]
        };
        let utilization_pct =
            100. * clip::area(&path) * (rows * columns) as f64 / (width as f64 * height as f64);
        Ok(Self {
            rows,
            columns,
            gap,
            rail,
            bridge,
            drill,
            width,
            height,
            board_width: w,
            board_height: h,
            source_min,
            board: path.iter().map(|pt| (pt.x, pt.y)).collect(),
            origins,
            tabs,
            tooling,
            utilization_pct,
        })
    }

    pub(super) fn check_limits(&self, limits: &Value, out: &mut Vec<Value>) -> Result<()> {
        let max = &limits["max_size_nm"];
        if self.width.max(self.height) > max[0].as_i64().ok_or("缺少最大长边")?
            || self.width.min(self.height) > max[1].as_i64().ok_or("缺少最大短边")?
        {
            out.push(issue(
                "PANEL_SIZE",
                "拼板幅面超过当前叠层的常规 FR-4 尺寸上限，请减少行列数",
            ));
        }
        Ok(())
    }

    pub(in crate::design) fn profile(&self) -> Result<Vec<Vec<Point>>> {
        let (w, h, r) = (self.width, self.height, self.rail);
        let mut regions = vec![
            rectangle(0, 0, w, r),
            rectangle(0, h - r, w, r),
            rectangle(0, r, r, h - 2 * r),
            rectangle(w - r, r, r, h - 2 * r),
        ];
        for &(x, y) in &self.origins {
            regions.push(
                self.board
                    .iter()
                    .map(|&(u, v)| Pt::new(x + u, y + v))
                    .collect(),
            );
        }
        for &(x, y) in &self.tabs {
            regions.push(rectangle(x, y, self.gap, self.bridge));
        }
        let expected = regions.iter().map(clip::area).sum::<f64>();
        let paths = clip::union_subjects_64(&regions, FillRule::NonZero);
        let area = paths.iter().map(clip::area).sum::<f64>();
        if paths.len() != self.rows as usize + 2
            || paths.iter().filter(|p| clip::is_positive(p)).count() != 1
            || (area - expected).abs() > expected * 1e-10
        {
            return Err("拼板连接或铣槽拓扑异常，已阻止导出".into());
        }
        Ok(paths
            .iter()
            .map(|path| path.iter().map(|p| (p.x, p.y)).collect())
            .collect())
    }

    // A disk around each vertex must fit every inward half-plane of the
    // convex board. Use doubled integer nm so odd widths remain conservative.
    pub(in crate::design) fn contains(&self, (x, y): Point, diameter: i64) -> bool {
        let (u, v) = (x - self.source_min.0, y - self.source_min.1);
        self.board
            .iter()
            .zip(self.board.iter().cycle().skip(1))
            .all(|(&(ax, ay), &(bx, by))| {
                let (dx, dy) = (bx - ax, by - ay);
                let twice =
                    2 * (i128::from(dx) * i128::from(v - ay) - i128::from(dy) * i128::from(u - ax));
                twice >= 0 && twice as f64 >= (diameter as f64) * (dx as f64).hypot(dy as f64)
            })
    }

    pub(in crate::design) fn check_bodies(&self, objects: &[Value]) -> Result<()> {
        for obj in objects
            .iter()
            .filter(|o| o["type"] == "footprint" && o["dnp"] != true)
        {
            let id = &obj["name"];
            let ([ox, oy], [w, h]) =
                geometry::local_body(obj).ok_or_else(|| format!("器件 {id} 缺少尺寸包络"))?;
            let rotation = obj["rotation"].as_i64().unwrap_or(0);
            for a in [-1, 1] {
                for b in [-1, 1] {
                    let (dx, dy) = geometry::rotate(
                        ((2 * ox + a * w).into(), (2 * oy + b * h).into()),
                        rotation,
                    );
                    let x = obj["x"].as_i64().ok_or("器件缺少 X")? + (dx / 2) as i64;
                    let y = obj["y"].as_i64().ok_or("器件缺少 Y")? + (dy / 2) as i64;
                    if !self.contains((x, y), 400_002) {
                        return Err(format!(
                            "器件 {id} 包络距分板边不足 0.2 mm，请避让工艺边和连接桥"
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}
