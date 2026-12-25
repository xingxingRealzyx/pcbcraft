//! DC supply on a union of actual copper fills and artwork. Use the same
//! apertures and barrel resistances as the return solver. A finer mesh is
//! needed here because the thin fan-outs carry the entire load current.
use super::super::return_dc::{self, Edge};
use super::{
    BTreeMap, COPPER_ALPHA, Loss, MASK, Material, Mesh, RESISTIVITY, Raster, Result, SAMPLE, Value,
    bit, json, mask_for, n, number, pos, resistivity, rows, terminal_layer, text, xy,
};
use crate::design::{connectivity, geometry};
use std::collections::HashMap;

fn terminal<'a>(data: &'a Value, net: &str, key: &str) -> Result<&'a Value> {
    let mut pads = rows(data)
        .filter(|o| o["type"] == "pad" && o["net"] == net && (o["name"] == key || o["id"] == key));
    let pad = pads
        .next()
        .ok_or_else(|| format!("{net} 找不到焊盘 {key}"))?;
    if pads.next().is_some() {
        return Err(format!("{net} 焊盘 {key} 不唯一，请用对象 ID"));
    }
    Ok(pad)
}

// At an asymmetric terminal the inscribed contact is bounded by the
// nearest edge to its electrical anchor, including any reentrant edge.
fn terminal_radius(pad: &Value) -> Result<f64> {
    if pad["shape"] != "polygon" {
        return Ok(n(pad, "w", 0).min(n(pad, "h", 0)) as f64 * 0.5);
    }
    let center = xy(pad);
    let path = geometry::pad_polygon(pad).ok_or("片电阻网的焊盘轮廓无效")?;
    let mut closest = f64::INFINITY;
    for (&a, &b) in path.iter().zip(path.iter().cycle().skip(1)) {
        let edge = super::difference(b, a);
        let from = super::difference(center, a);
        let d = super::dot(edge, edge);
        if d > 0 {
            let t = (super::dot(from, edge) as f64 / d as f64).clamp(0., 1.);
            let [x, y] = [0, 1].map(|i| from[i] as f64 - t * edge[i] as f64);
            closest = closest.min(x.hypot(y));
        }
    }
    if !closest.is_finite() || closest <= 0. {
        return Err("焊盘锚点没有可用的接触面积".into());
    }
    Ok(closest)
}

// Fixing just one pixel causes a point-source singularity under refinement.
// Give the source/load an ideal circular contact inscribed in the pad. Tie
// the plated bore (not every layer that it passes) to its own annulus.
fn contact_nodes(
    mesh: &Mesh,
    material: &Material,
    obj: &Value,
    radius: f64,
    face: Raster,
    joints: &mut HashMap<usize, usize>,
) -> Result<()> {
    let cells = mesh.cols * mesh.rows;
    let center = return_dc::cell(mesh, obj)?;
    let [x, y] = pos(xy(obj));
    let [left, top, right, bottom] =
        mesh.bounds([x - radius, y - radius], [x + radius, y + radius]);
    for i in 0..material.layers.len() {
        if face & bit(i) == 0 {
            continue;
        }
        let aperture = i * cells + center;
        // A via inside a terminal pad picks up the terminal's potential.
        let target = if obj["type"] == "via" {
            joints.get(&aperture).copied().unwrap_or(aperture)
        } else {
            aperture
        };
        for row in top / SAMPLE..bottom.div_ceil(SAMPLE) {
            for col in left / SAMPLE..right.div_ceil(SAMPLE) {
                let index = row * mesh.cols + col;
                let [cx, cy] = mesh.center(index);
                if (index == center || (cx - x).hypot(cy - y) <= radius)
                    && let Some(old) = joints.insert(i * cells + index, target)
                    && old != target
                {
                    return Err("片电阻网无法区分相邻接点，请加密 sheet_cells 或复核叠孔".into());
                }
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct Heat {
    watts: [f64; 2],
    peak: f64,
    hotspot: Value,
    bins: BTreeMap<usize, f64>,
}
impl Heat {
    fn segments(&self, thermal: &Mesh, losses: &mut Vec<Loss>) -> Vec<Value> {
        let mut segments = vec![];
        for (&bin, &watts) in &self.bins {
            let pt = thermal.center(bin).map(|x| x.round() as i64);
            losses.push(Loss {
                start: pt,
                stop: pt,
                watts,
            });
            segments.push(json!({"from_nm":pt,"to_nm":pt,"loss_w":watts}));
        }
        segments
    }

    // Keep the original edge's length, even when a contact collapses several
    // mesh cells into a single matrix row. J = I/A = |dV|/(rho * length).
    fn add(&mut self, mesh: &Mesh, thermal: &Mesh, mat: &Material, edge: Edge, dv: f64) {
        let (a, b, g) = edge;
        let cells = mesh.cols * mesh.rows;
        let (first, last) = (a / cells, b / cells);
        let via = first != last;
        let watts = g * dv * dv;
        if watts <= 0. {
            return;
        }
        self.watts[usize::from(via)] += watts;
        let length_nm = if via {
            mat.depths[first].abs_diff(mat.depths[last]) as f64
        } else if a.abs_diff(b) == 1 && mesh.cols > 1 {
            mesh.step[0]
        } else {
            mesh.step[1]
        };
        let density = dv.abs() * 1e3 / (resistivity(mat.temp_c) * length_nm);
        if density > self.peak {
            self.peak = density;
            self.hotspot = json!({"layer_from":mat.layers[first],"layer_to":mat.layers[last],
                "from_nm":mesh.center(a%cells).map(|x|x.round() as i64),
                "to_nm":mesh.center(b%cells).map(|x|x.round() as i64),
                "current_a":g*dv.abs(),"area_mm2":g*resistivity(mat.temp_c)*length_nm*1e-3});
        }
        for node in [a, b] {
            let [col, row] = thermal.grid(mesh.center(node % cells));
            let bin = (row as usize).min(thermal.rows - 1) * thermal.cols
                + (col as usize).min(thermal.cols - 1);
            *self.bins.entry(bin).or_default() += 0.5 * watts;
        }
    }
}

type Load<'a> = (&'a Value, &'a str, f64);
struct Supply<'a> {
    source: &'a Value,
    loads: Vec<Load<'a>>,
    total: f64,
    missing: Vec<&'a str>,
}

fn supply<'a>(
    data: &'a Value,
    material: &Material,
    net: &str,
    key: &str,
    requested: &'a [Value],
) -> Result<Supply<'a>> {
    let layers = &material.layers;
    for o in rows(data).filter(|o| o["net"] == net) {
        match o["type"].as_str() {
            Some("zone") if o["filled"] != true || !o["filled_polygons"].is_array() => {
                return Err(format!("{net} 需要先重铺铜区"));
            }
            Some("pad" | "via") => {
                terminal_layer(o, layers)?;
                if o["plated"] == false || o["mount"] == "np_thru_hole" {
                    return Err("非金属化孔不能作为电源接点".into());
                }
                if o["type"] == "via" && !(1..n(o, "diameter", 600_000)).contains(&n(o, "drill", 0))
                {
                    return Err("过孔缺少有效孔径，无法求解".into());
                }
            }
            _ => {}
        }
    }
    // Resolve original polygon islands *before* rasterization so even a
    // sub-pixel insulating gap cannot turn an open load into a passing case.
    let groups = connectivity::routing_groups(data, net)?;
    let group = |pad: &Value| -> Result<usize> {
        let face = terminal_layer(pad, layers)?;
        groups
            .get(text(pad, "id")?)
            .and_then(|ids| ids[face])
            .ok_or_else(|| format!("{net} 焊盘铜连接无法验证"))
    };
    let source = terminal(data, net, key)?;
    let island = group(source)?;
    let mut missing = vec![];
    let mut loads = vec![];
    let mut total = 0.;
    for request in requested {
        let name = text(request, "pad")?;
        let current = number(request, "current_a", -1., 0., 1e4)?;
        let pad = terminal(data, net, name)?;
        if source["id"] == pad["id"] {
            return Err("电源和负载不能使用同一焊盘".into());
        }
        if group(pad)? != island {
            missing.push(name);
        }
        total += current;
        loads.push((pad, name, current));
    }

    Ok(Supply {
        source,
        loads,
        total,
        missing,
    })
}

struct Grid {
    mesh: Mesh,
    joints: HashMap<usize, usize>,
    edges: Vec<Edge>,
    barrel_count: usize,
}

fn grid(
    data: &Value,
    divisions: Option<usize>,
    material: &Material,
    net: &str,
    source: &Value,
    loads: &[Load<'_>],
) -> Result<Grid> {
    let layers = &material.layers;
    let (mesh, mut mask) = Mesh::with_cells(data, divisions)?;
    let mut joints = HashMap::new();
    for pad in std::iter::once(source).chain(loads.iter().map(|x| x.0)) {
        let radius = terminal_radius(pad)?;
        contact_nodes(
            &mesh,
            material,
            pad,
            radius,
            bit(terminal_layer(pad, layers)?),
            &mut joints,
        )?;
    }
    for o in rows(data).filter(|o| {
        o["net"] == net && matches!(o["type"].as_str(), Some("pad" | "via")) && n(o, "drill", 0) > 0
    }) {
        contact_nodes(
            &mesh,
            material,
            o,
            n(o, "drill", 0) as f64 * 0.5,
            mask_for(o, layers)?,
            &mut joints,
        )?;
    }
    let rho = resistivity(material.temp_c);
    let (barrels, barrel_count) =
        return_dc::rasterize(data, net, &mesh, &mut mask, material, true)?;
    // Bound the number of active sheets independently of stack depth.
    let active = mask
        .iter()
        .map(|v| (v & (MASK - 1)).count_ones() as usize)
        .sum::<usize>();
    if active > 300_000 * SAMPLE * SAMPLE {
        return Err("片电阻网的铜面积过大，请减小 sheet_cells 后复核精度".into());
    }
    let mut edges = return_dc::sheet_edges(&mesh, &mask, material, rho);
    drop(mask);
    edges.extend(barrels);
    if edges.len() > 650_000 {
        return Err("片电阻网过大，请减小 sheet_cells 后复核精度".into());
    }

    Ok(Grid {
        mesh,
        joints,
        edges,
        barrel_count,
    })
}

pub(super) fn solve(
    data: &Value,
    p: &Value,
    material: &Material,
    planes: usize,
    losses: &mut Vec<Loss>,
) -> Result<Value> {
    let net = text(p, "net")?;
    let key = text(p, "source")?;
    let limit = number(p, "max_drop_mv", 20., 0., 1e6)?;
    let divisions = p
        .get("sheet_cells")
        .map(|v| {
            v.as_u64()
                .filter(|d| (64..=512).contains(d))
                .map(|d| d as usize)
                .ok_or("sheet_cells 必须为 64 到 512 的整数")
        })
        .transpose()?;
    let requested = p["loads"].as_array().ok_or("需要负载工况")?;

    let input = supply(data, material, net, key, requested)?;
    if !input.missing.is_empty() {
        return Ok(
            json!({"model":"sheet_dc","status":"disconnected","connected":false,"passed":false,"net":net,"source":key,
            "backend":"cpu","unconnected_pads":input.missing,"max_drop_mv":null,"total_current_a":input.total,"loads":requested,
            "message":"电源与负载在实际铜区中不连通，未计算压降与焦耳热"}),
        );
    }

    let Grid {
        mesh,
        joints,
        edges,
        barrel_count,
    } = grid(data, divisions, material, net, input.source, &input.loads)?;
    let layers = &material.layers;
    let rho = resistivity(material.temp_c);
    let cells = mesh.rows * mesh.cols;
    let node = |o: &Value| -> Result<usize> {
        Ok(return_dc::cell(&mesh, o)? + terminal_layer(o, layers)? * cells)
    };
    // Compact occupied cells only. IDs are assigned in scan order, never
    // through map iteration. This also keeps sparse multilayer rails cheap.
    let mut ids = HashMap::new();
    let mut compact = |i: usize| {
        let electrode = *joints.get(&i).unwrap_or(&i);
        let next_index = ids.len();
        *ids.entry(electrode).or_insert(next_index)
    };
    let root = compact(node(input.source)?);
    let links: Vec<Edge> = edges
        .iter()
        .map(|&(a, b, g)| (compact(a), compact(b), g))
        .collect();
    let (mut matrix, indices) = return_dc::grounded_matrix(ids.len(), root, &links);
    let mut ports = vec![];
    for (pad, name, current) in input.loads {
        let i = node(pad)?;
        let contact = *joints.get(&i).unwrap_or(&i);
        let slot = ids
            .get(&contact)
            .filter(|&&v| v != root)
            .and_then(|&v| indices[v])
            .ok_or_else(|| format!("{name} 在当前片电阻网无法分辨或连通，请加密 sheet_cells"))?;
        matrix.rhs[slot] += current;
        ports.push((name, slot, current));
    }
    let mut volts = vec![0.; matrix.rhs.len()];
    let (iterations, residual) = matrix.solve(&mut volts)?;
    let mut peak = 0f64;
    let mut expected = 0.;
    let ports: Vec<_> = ports
        .into_iter()
        .map(|(name, slot, current)| {
            let drop = volts[slot] * 1000.;
            peak = peak.max(drop);
            expected += current * volts[slot];
            json!({"pad":name,"node":slot,"current_a":current,"drop_mv":drop,"passed":drop<=limit})
        })
        .collect();
    // Bucket heat onto the existing thermal grid, not one JSON segment per
    // resistor. The rail scan and the direct thermal solve use the same bins.
    let (thermal, _) = Mesh::new(data)?;
    let mut heat = Heat::default();
    for (edge, (a, b, _)) in edges.iter().zip(&links) {
        if let (Some(x), Some(y)) = (indices[*a], indices[*b])
            && x != y
        {
            heat.add(&mesh, &thermal, material, *edge, volts[x] - volts[y]);
        }
    }
    let sum = heat.watts[0] + heat.watts[1];
    if (expected - sum).abs() > expected.abs().max(1e-10) * 1e-5 {
        return Err("电源片电阻网功率不守恒".into());
    }
    let segments = heat.segments(&thermal, losses);
    let via_count = rows(data)
        .filter(|o| o["net"] == net && o["type"] == "via")
        .count();
    Ok(
        json!({"model":"sheet_dc","net":net,"source":key,"source_node":indices[root],"total_current_a":input.total,
       "loads":ports,"status":"solved","connected":true,"backend":"cpu",
       "sheet_loss_w":heat.watts[0],"trace_loss_w":heat.watts[0],"via_loss_w":heat.watts[1],
       "copper_loss_w":sum,"max_drop_mv":peak,"limit_mv":limit,"passed":peak<=limit,
       "plane_count":planes,"via_count":via_count,"barrel_count":barrel_count,"pitch_mm":mesh.step.map(|d|d/1e6),
       "rows":mesh.rows,"cols":mesh.cols,"samples_per_axis":SAMPLE,
       "peak_current_density_a_mm2":heat.peak,"current_hotspot":heat.hotspot,
       "iterations":iterations,"residual_a":residual,"nodes":volts.len(),"edges":edges.len(),
       "segments":segments,"copper_um":material.copper*1e6,"resistivity_ohm_m":rho,"via_plating_um":material.plating*1e6,
       "copper_temp_c":material.temp_c,"copper_alpha_per_k":COPPER_ALPHA,"resistivity_20c_ohm_m":RESISTIVITY,
       "assumptions":"按实铜并集、各层厚度与孔壁建立片电阻网，焊盘内切圆接点和镀孔孔口等势。峰值为网格边法向或孔壁平均电流密度，仅供筛查。小于网格的铜颈和绝缘缝可能失真，需加密复核。未含器件阻抗、地回路及动态效应。"}),
    )
}

#[cfg(test)]
mod polygon_tests {
    use super::*;

    #[test]
    fn polygon_power_contact_stays_in_the_actual_land() {
        let pad = json!({"type":"pad","shape":"polygon","x":150,"y":200,"rotation":90,
          "w":200,"h":200,"polygon_nm":[[-100,-100],[100,-100],[100,-40],[20,-40],[20,40],[100,40],[100,100],[-100,100]]});
        assert!((terminal_radius(&pad).unwrap() - 20.).abs() < 1e-6);
    }
}
