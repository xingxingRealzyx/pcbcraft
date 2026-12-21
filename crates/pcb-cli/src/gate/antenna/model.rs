//! Pre-layout bare substrate, continuous reference plane and etched radiator.
//! The full saved-board export remains a separate simulation and review.
use super::super::rf_model::artwork;
use clipper2_rust::{self as clip, FillRule, Path64, Paths64, Point64};
use pcb_session::design::stackup;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(in crate::gate) mod sweep;
#[cfg(test)]
mod tests;
mod verify;

type Result<T> = std::result::Result<T, String>;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Design {
    name: String,
    net: String,
    ground_net: String,
    board_mm: [f64; 2],
    keepout_mm: [f64; 4],
    #[serde(default)]
    ground_inset_mm: f64,
    reference_layer: String,
    layers: Vec<Layer>,
    port_mm: [f64; 2],
    port_width_mm: f64,
    loss_tangent: f64,
    reference_ohm: f64,
    start_mhz: f64,
    stop_mhz: f64,
    points: usize,
    target_mhz: f64,
    band_start_mhz: Option<f64>,
    band_stop_mhz: Option<f64>,
    max_s11_db: f64,
    min_efficiency_pct: Option<f64>,
    min_peak_gain_dbi: Option<f64>,
    mesh: String,
    candidates: Vec<Candidate>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    name: String,
    depth_mm: f64,
    er: f64,
    copper_um: f64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Candidate {
    name: String,
    tracks: Vec<Track>,
    short_mm: Option<[f64; 3]>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Track {
    width_mm: f64,
    points_mm: Vec<[f64; 2]>,
}

fn nm(mm: f64) -> i64 {
    (mm * 1e6).round() as i64
}

fn point([x, y]: [f64; 2]) -> Point64 {
    Point64::new(nm(x), nm(y))
}

fn rect([x, y, u, v]: [f64; 4]) -> Path64 {
    vec![point([x, y]), point([u, y]), point([u, v]), point([x, v])]
}

fn label(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= 128
        && !name.chars().any(char::is_control)
}

impl Design {
    fn read(value: &Value) -> Result<Self> {
        let d: Self =
            serde_json::from_value(value.clone()).map_err(|e| format!("天线设计参数无效，{e}"))?;
        let [width, height] = d.board_mm;
        let [left, bottom, right, top] = d.keepout_mm;
        if ![&d.name, &d.net, &d.ground_net].iter().all(|s| label(s))
            || (d.port_width_mm != 0. && !(0.1..=10.).contains(&d.port_width_mm))
            || d.net == d.ground_net
            || ![width, height].iter().all(|x| (1.0..=300.).contains(x))
            || left < 0.
            || bottom < 0.
            || right > width
            || top > height
            || right - left < 0.02
            || top - bottom < 0.02
            || d.ground_inset_mm < 0.
            || 2. * d.ground_inset_mm >= width.min(height)
        {
            return Err("请检查天线名称、信号和地网络、板框、净空及参考地内缩量".into());
        }
        let count = d.layers.len();
        if !(2..=32).contains(&count)
            || count % 2 != 0
            || !(0.0..=0.25).contains(&d.loss_tangent)
            || d.layers[0].depth_mm != 0.
            || !(0.1..=8.).contains(&d.layers[count - 1].depth_mm)
        {
            return Err("天线叠层需 2–32 个偶数铜层，顶层深度为零，板厚 0.1–8 mm".into());
        }
        let foil = d.layers[0].copper_um;
        for (i, name) in stackup::canonical(count).iter().enumerate() {
            let layer = &d.layers[i];
            if layer.name != *name
                || !(1.0..=25.).contains(&layer.er)
                || !(0.1..=500.).contains(&layer.copper_um)
                || i > 0
                    && layer.depth_mm - d.layers[i - 1].depth_mm
                        < 0.035_f64.max(foil * 0.001 + 1e-9)
            {
                return Err(format!("请检查 {name} 的层名、介电常数、铜厚及层间距"));
            }
        }
        let depth = d.reference()?.depth_mm;
        let thickness = d.layers[count - 1].depth_mm;
        if depth < 0.08 || (depth < thickness && thickness - depth < 0.04) {
            return Err("参考地深度至少为 0.08 mm，位于底层或距底层至少 0.04 mm".into());
        }
        let mut names = BTreeSet::new();
        if !(1..=16).contains(&d.candidates.len())
            || d.candidates
                .iter()
                .any(|candidate| !label(&candidate.name) || !names.insert(&candidate.name))
        {
            return Err("需要 1–16 个名称不重复的天线候选".into());
        }
        Ok(d)
    }

    fn reference(&self) -> Result<&Layer> {
        self.layers
            .iter()
            .find(|l| l.name == self.reference_layer)
            .ok_or_else(|| "缺少参考铜层".to_owned())
    }

    fn on_ground(&self, [x, y]: [f64; 2], width: f64) -> bool {
        let [w, h] = self.board_mm;
        let [left, bottom, right, top] = self.keepout_mm;
        let margin = self.ground_inset_mm;
        let radius = width / 2.;
        x - radius >= margin
            && x + radius <= w - margin
            && y - radius >= margin
            && y + radius <= h - margin
            && (x + radius < left || x - radius > right || y + radius < bottom || y - radius > top)
    }

    fn geometry(&self, candidate: &Candidate) -> Result<Paths64> {
        let [width, height] = self.board_mm;
        if candidate.tracks.is_empty()
            || candidate
                .tracks
                .iter()
                .map(|t| t.points_mm.len())
                .sum::<usize>()
                > 2048
            || !self.on_ground(self.port_mm, self.port_width_mm)
        {
            return Err("请检查天线路径点数量及端口下的参考地".into());
        }
        let mut top = vec![];
        for track in &candidate.tracks {
            let radius = track.width_mm / 2.;
            if !(0.02..=10.).contains(&track.width_mm)
                || track.points_mm.len() < 2
                || track.points_mm.iter().any(|&[x, y]| {
                    x < radius || y < radius || x > width - radius || y > height - radius
                })
            {
                return Err("天线轨迹须在板内，线宽为 0.02–10 mm，每条至少两个点".into());
            }
            for ends in track.points_mm.windows(2) {
                let (a, b) = (point(ends[0]), point(ends[1]));
                if a == b {
                    return Err("天线路径存在零长线段".into());
                }
                top.push(artwork::capsule(a, b, nm(track.width_mm))?);
            }
        }
        let [x, y] = self.port_mm;
        if point(candidate.tracks[0].points_mm[0]) != point(self.port_mm)
            || clip::intersect_64(&top, &vec![rect(self.keepout_mm)], FillRule::NonZero).is_empty()
        {
            return Err("首条走线应从馈点开始并覆盖端口，天线铜线必须进入净空".into());
        }
        if let Some([u, v, side]) = candidate.short_mm {
            if !(0.04..=10.).contains(&side)
                || !self.on_ground([u, v], side)
                || !artwork::covers(&top, point([u, v]), 0.)
                || ((x - u).abs() <= f64::midpoint(self.port_width_mm, side)
                    && (y - v).abs() <= side / 2.)
            {
                return Err("请检查短接柱尺寸、与顶面和地面的接触以及端口间距".into());
            }
        }
        Ok(top)
    }

    fn model(&self, candidate: &Candidate) -> Result<Value> {
        let [width, height] = self.board_mm;
        let margin = self.ground_inset_mm;
        let mut ground = clip::difference_64(
            &vec![rect([margin, margin, width - margin, height - margin])],
            &vec![rect(self.keepout_mm)],
            FillRule::NonZero,
        );
        let origin = Point64::new(0, 0);
        let mut vertices = 0;
        // EMCraft's port aperture always spans X. A horizontal feed needs the
        // entire model rotated together, including the plane and short.
        let mut top = self.geometry(candidate)?;
        let mut board = self.board_mm;
        let mut port = self.port_mm;
        let mut short = candidate.short_mm;
        if nm(candidate.tracks[0].points_mm[1][1]) == nm(port[1]) {
            board.swap(0, 1);
            let rotate = |x: f64, y: f64| [(nm(height) - nm(y)) as f64 / 1e6, x];
            port = rotate(port[0], port[1]);
            short = short.map(|[x, y, side]| {
                let [a, b] = rotate(x, y);
                [a, b, side]
            });
            for p in top.iter_mut().chain(&mut ground).flatten() {
                *p = Point64::new(nm(height) - p.y, p.x);
            }
        }
        if !artwork::covers(&top, point(port), self.port_width_mm) {
            return Err("顶层轨迹未覆盖整个端口横截面".into());
        }
        let top = artwork::layer(&top, origin, &mut vertices)?;
        let plane = artwork::layer(&ground, origin, &mut vertices)?;
        if top.len() != 1 || plane.len() != 1 {
            return Err("天线轨迹和参考地各自应连为一体".into());
        }
        let empty = vec![];
        let layers: Vec<_> = self
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let polygons = if i == 0 {
                    &top
                } else if l.name == self.reference_layer {
                    &plane
                } else {
                    &empty
                };
                json!({"name":l.name,"depth_mm":l.depth_mm,"polygons":polygons})
            })
            .collect();
        let dielectrics: Vec<_> = self
            .layers
            .windows(2)
            .map(|pair| {
                json!({
                    "name": format!("{} to {}", pair[0].name, pair[1].name),
                    "thickness_mm": pair[1].depth_mm - pair[0].depth_mm,
                    "er": pair[1].er,
                    "loss_tangent":self.loss_tangent
                })
            })
            .collect();
        let name: String = format!("PCB antenna · {}", candidate.name)
            .chars()
            .take(90)
            .collect();
        Ok(json!({"format":"emcraft/1","model":"pcb_fdtd","name":name,
            "substrate":{"width_mm":board[0],"height_mm":board[1],"thickness_mm":self.layers[self.layers.len()-1].depth_mm,
                "reference_depth_mm":self.reference()?.depth_mm,"er":self.layers[1].er,"loss_tangent":self.loss_tangent},
            "top_mm":[],"bottom_mm":[],"shorts_mm":short.as_slice(),"layers":layers,
            "fabrication":{"dielectrics":dielectrics,"copper":{"thickness_um":self.layers[0].copper_um,"conductivity_s_m":58e6}},
            "port_mm":port,"port_width_mm":self.port_width_mm,"mesh":self.mesh,
            "z0_ohm":self.reference_ohm,"start_mhz":self.start_mhz,"stop_mhz":self.stop_mhz,
            "points":self.points,"target_mhz":self.target_mhz}))
    }
}

pub(super) fn validate(design: &Value) -> Result<()> {
    let d = Design::read(design)?;
    for c in &d.candidates {
        d.model(c).map_err(|e| format!("{} · {e}", c.name))?;
    }
    Ok(())
}

fn select(design: &Value, candidate: &Value) -> Result<(Design, usize)> {
    let d = Design::read(design)?;
    let i = design["candidates"]
        .as_array()
        .and_then(|v| v.iter().position(|c| c == candidate))
        .ok_or("候选不属于已冻结的天线设计")?;
    Ok((d, i))
}

pub(super) fn build(design: &Value, candidate: &Value) -> Result<Value> {
    let (d, i) = select(design, candidate)?;
    d.model(&d.candidates[i])
}

pub(super) fn check(pcb: &Value, design: &Value, candidate: &Value) -> Result<()> {
    let (d, i) = select(design, candidate)?;
    verify::check(pcb, &d, &d.candidates[i])
}
