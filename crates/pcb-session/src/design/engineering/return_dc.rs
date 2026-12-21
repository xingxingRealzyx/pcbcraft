//! Reduced multi-sheet resistor network for a declared return-current case.
//! Occupancy is supersampled on the same outline as the thermal model.
//! Conductance between cells uses the shared copper aperture, never a
//! vertical connection without an actual plated via or through-hole pad.
use super::{
    Result, Value, copper, end, json, n,
    power::{
        self, MASK, Material, Matrix, Mesh, Raster, SAMPLE, bit, drill_mask, mask_for,
        terminal_layer,
    },
    rows,
    simulation::number,
    text, xy,
};
use std::collections::VecDeque;

fn terminal<'a>(data: &'a Value, key: &str) -> Result<&'a Value> {
    let mut pads =
        rows(data).filter(|o| o["type"] == "pad" && (o["name"] == key || o["id"] == key));
    let pad = pads.next().ok_or_else(|| format!("未找到焊盘 {key}"))?;
    if pads.next().is_some() {
        return Err(format!("焊盘 {key} 不唯一"));
    }
    Ok(pad)
}
fn nearest<'a>(data: &'a Value, key: &str, net: &str) -> Result<&'a Value> {
    let pad = terminal(data, key)?;
    let [x, y] = xy(pad);
    rows(data)
        .filter(|o| {
            o["type"] == "pad"
                && o["net"] == net
                && pad["parent"].is_string()
                && o["parent"] == pad["parent"]
        })
        .min_by_key(|o| {
            let [px, py] = xy(o);
            px.abs_diff(x).pow(2) + py.abs_diff(y).pow(2)
        })
        .ok_or_else(|| format!("{key} 所在器件缺少 {net} 回流焊盘，请显式设置回流端点"))
}
fn pos(pt: [i64; 2]) -> [f64; 2] {
    pt.map(|v| v as f64)
}
fn plated(o: &Value) -> bool {
    n(o, "drill", 0) > 0 && o["mount"] != "np_thru_hole" && o["plated"] != false
}

pub(super) type Edge = (usize, usize, f64);

pub(super) fn cell(mesh: &Mesh, obj: &Value) -> Result<usize> {
    let [x, y] = pos(xy(obj));
    let col = ((x - mesh.origin[0]) / mesh.step[0]).floor();
    let row = ((mesh.origin[1] - y) / mesh.step[1]).floor();
    if col < 0. || col >= mesh.cols as f64 || row < 0. || row >= mesh.rows as f64 {
        return Err("焊盘或过孔超出板框".into());
    }
    Ok(row as usize * mesh.cols + col as usize)
}

pub(super) fn rasterize(
    data: &Value,
    net: &str,
    mesh: &Mesh,
    mask: &mut [Raster],
    material: &Material,
    supply: bool,
) -> Result<(Vec<Edge>, usize)> {
    let rho = power::resistivity(material.temp_c);
    let mut barrels = vec![];
    let mut count = 0;
    let plating = material.plating;
    let cells = mesh.cols * mesh.rows;
    for obj in rows(data).filter(|o| {
        o["net"] == net
            && matches!(o["type"].as_str(), Some("zone" | "pad" | "track" | "via"))
            && o["mount"] != "np_thru_hole"
            && o["plated"] != false
    }) {
        let face = mask_for(obj, &material.layers)?;
        let center = pos(xy(obj));
        match obj["type"].as_str() {
            Some("zone") => {
                for tri in obj["filled_polygons"].as_array().ok_or("请先重铺铜区")? {
                    let path = tri
                        .as_array()
                        .ok_or("铜区多边形无效")?
                        .iter()
                        .map(|pt| Some([pt[0].as_f64()?, pt[1].as_f64()?]))
                        .collect::<Option<Vec<_>>>()
                        .ok_or("铜区顶点无效")?;
                    mesh.polygon(mask, &path, face);
                }
            }
            Some("track") => {
                if obj.get("pts").is_some() || obj.get("mid_x").is_some() {
                    return Err("片电阻网暂不支持曲线，请先离散化".into());
                }
                mesh.stamp(
                    mask,
                    center,
                    pos(end(obj)),
                    n(obj, "width", 250_000) as f64 * 0.5,
                    face,
                );
            }
            Some("pad") => {
                let [x, y] = xy(obj);
                let (profile, radius, _) =
                    copper::land_profile(obj, clipper2_rust::Point64::new(x, y))?;
                let path: Vec<_> = profile.iter().map(|p| pos([p.x, p.y])).collect();
                mesh.polygon(mask, &path, face);
                if radius > 0 {
                    let mut last = *path.last().ok_or("焊盘没有边界")?;
                    for &pt in &path {
                        mesh.stamp(mask, last, pt, radius as f64, face);
                        last = pt;
                    }
                }
            }
            Some("via") => mesh.stamp(
                mask,
                center,
                center,
                n(obj, "diameter", 600_000) as f64 * 0.5,
                face,
            ),
            _ => continue,
        }
        if plated(obj) {
            let area =
                std::f64::consts::PI * plating * (n(obj, "drill", 0) as f64 * 1e-9 + plating);
            let index = cell(mesh, obj)?;
            let mut contacts = (0..material.layers.len()).filter(|&i| face & bit(i) != 0);
            let mut previous = contacts.next().ok_or("过孔层对无效")?;
            // Between actual annuli the wall is a single series resistor,
            // even if it passes a sheet with no land.
            for layer in contacts {
                let height = (material.depths[layer] - material.depths[previous]) as f64 * 1e-9;
                barrels.push((
                    index + previous * cells,
                    index + layer * cells,
                    area / (rho * height),
                ));
                previous = layer;
            }
            count += usize::from(face.count_ones() > 1);
        }
    }
    for obj in rows(data)
        .filter(|obj| matches!(obj["type"].as_str(), Some("via" | "pad")) && n(obj, "drill", 0) > 0)
    {
        let center = pos(xy(obj));
        let mut cut = drill_mask(obj, &material.layers)?;
        // The finer PI mesh ties the plated bore to its annulus as an ideal
        // contact. Still cut any layer where this pad omits the annulus.
        if supply && obj["net"] == net && plated(obj) {
            let active = mask_for(obj, &material.layers)?;
            let all = if cut == 0 {
                bit(material.layers.len()) - 1
            } else {
                cut & (MASK - 1)
            };
            cut = power::ERASE | (all & !active);
        }
        mesh.stamp(mask, center, center, n(obj, "drill", 0) as f64 * 0.5, cut);
    }
    Ok((barrels, count))
}

// Couple adjacent cells in proportion to the copper shared across the boundary.
pub(super) fn sheet_edges(
    mesh: &Mesh,
    mask: &[Raster],
    material: &Material,
    rho: f64,
) -> Vec<Edge> {
    let cells = mesh.cols * mesh.rows;
    let mut edges = vec![];
    let used = mask.iter().fold(0, |v, m| v | m);
    for (layer_index, thickness) in material.thickness.iter().enumerate() {
        let face = bit(layer_index);
        if used & face == 0 {
            continue;
        }
        let conductance = thickness / rho;
        let inside = |index: usize| mask[index] & (MASK | face) == (MASK | face);
        let stride = mesh.cols * SAMPLE;
        for index in 0..cells {
            let col = index % mesh.cols;
            let row = index / mesh.cols;
            let base = col * SAMPLE + row * SAMPLE * stride;
            let node = index + layer_index * cells;
            for axis in 0..2 {
                if (axis == 0 && col == 0) || (axis == 1 && row == 0) {
                    continue;
                }
                let (along, across, delta) = if axis == 0 {
                    (stride, 1, 1)
                } else {
                    (1, stride, mesh.cols)
                };
                let open = (0..SAMPLE)
                    .filter(|offset| {
                        let sample = base + offset * along;
                        inside(sample) && inside(sample - across)
                    })
                    .count();
                if open > 0 {
                    let weight = conductance * mesh.step[1 - axis] / mesh.step[axis] * open as f64
                        / SAMPLE as f64;
                    edges.push((node, node - delta, weight));
                }
            }
        }
    }
    edges
}

// Components not connected to the reference node cannot carry return current.
pub(super) fn grounded_matrix(
    nodes: usize,
    root: usize,
    edges: &[Edge],
) -> (Matrix, Vec<Option<usize>>) {
    let mut links = vec![vec![]; nodes];
    for &(first, second, _) in edges {
        if first == second {
            continue;
        }
        links[first].push(second);
        links[second].push(first);
    }
    let mut reached = vec![false; nodes];
    reached[root] = true;
    let mut queue = VecDeque::from([root]);
    while let Some(first) = queue.pop_front() {
        for &second in &links[first] {
            if !reached[second] {
                reached[second] = true;
                queue.push_back(second);
            }
        }
    }
    // Compact to connected nodes. Sparse return nets on 64-layer boards
    // must not carry a full unused 64 x 64 x 64 field through each iteration.
    let mut count = 0;
    let index: Vec<_> = reached
        .iter()
        .map(|&on| {
            on.then(|| {
                count += 1;
                count - 1
            })
        })
        .collect();
    let mut mat = Matrix::new(count);
    for &(first, second, conductance) in edges {
        if first == second {
            continue;
        }
        let (Some(i), Some(j)) = (index[first], index[second]) else {
            continue;
        };
        if first == root {
            mat.diagonal[j] += conductance;
        } else if second == root {
            mat.diagonal[i] += conductance;
        } else {
            mat.couple(i, j, conductance);
        }
    }
    for diagonal in &mut mat.diagonal {
        if *diagonal == 0. {
            *diagonal = 1.;
        }
    }
    (mat, index)
}

fn copper_losses(mesh: &Mesh, potential: &[f64], edges: &[Edge], power: f64) -> Result<Vec<Value>> {
    let cells = mesh.cols * mesh.rows;
    let mut heat = vec![0.; cells];
    for &(first, second, conductance) in edges {
        let loss = (potential[first] - potential[second]).powi(2) * conductance * 0.5;
        heat[first % cells] += loss;
        heat[second % cells] += loss;
    }
    if (heat.iter().sum::<f64>() - power).abs() > 1e-6 * power.abs().max(1e-10) {
        return Err("回流求解功率不守恒".into());
    }
    Ok(heat
        .iter()
        .enumerate()
        .filter(|(_, value)| **value > 1e-16)
        .map(|(index, watts)| {
            let pt = mesh.center(index).map(|value| value.round() as i64);
            json!({"from_nm":pt,"to_nm":pt,"loss_w":watts})
        })
        .collect())
}

pub(super) fn solve(data: &Value, p: &Value) -> Result<Value> {
    let net = p["ground_net"].as_str().unwrap_or("GND");
    let inferred = p.get("ground_source").is_none() || p.get("ground_loads").is_none();
    let actual = |key: &str| -> Result<&Value> {
        let pad = terminal(data, key)?;
        if pad["net"] != net {
            return Err(format!("{key} 不在回流网络 {net} 上"));
        }
        Ok(pad)
    };
    let source = if let Some(key) = p["ground_source"].as_str() {
        actual(key)?
    } else {
        nearest(data, text(p, "source")?, net)?
    };
    let explicit = p.get("ground_loads").is_some();
    let loads = if explicit {
        &p["ground_loads"]
    } else {
        &p["loads"]
    };
    let loads = loads
        .as_array()
        .filter(|l| !l.is_empty() && l.len() <= 256)
        .ok_or("需要 1 到 256 个回流电流端点")?;
    let material = Material::new(data, p)?;
    let limit = number(p, "ground_limit_mv", 10., 0., 1e6)?;

    let (mesh, mut mask) = Mesh::new(data)?;
    let cells = mesh.cols * mesh.rows;
    let rho = power::resistivity(material.temp_c);
    let (barrels, via_count) = rasterize(data, net, &mesh, &mut mask, &material, false)?;
    let mut edges = sheet_edges(&mesh, &mask, &material, rho);
    edges.extend(barrels);
    let node = |pad: &Value| -> Result<usize> {
        if pad["mount"] == "np_thru_hole" || pad["plated"] == false {
            return Err("非金属化孔不能作为地回流端点".into());
        }
        Ok(cell(&mesh, pad)? + terminal_layer(pad, &material.layers)? * cells)
    };
    let root = node(source)?;
    let (mut mat, indices) = grounded_matrix(cells * material.layers.len(), root, &edges);
    let mut pads = vec![];
    for item in loads {
        let key = text(item, "pad")?;
        let pad = if explicit {
            actual(key)?
        } else {
            nearest(data, key, net)?
        };
        let index = node(pad)?;
        let slot = indices[index]
            .filter(|_| index != root)
            .ok_or_else(|| format!("{key} 的回流在当前网格不可分辨或不连通"))?;
        let current = number(item, "current_a", -1., 0., 1e4)?;
        mat.rhs[slot] += current;
        pads.push((key, pad, index, current));
    }
    let mut solution = vec![0.; mat.rhs.len()];
    let (iterations, residual) = mat.solve(&mut solution)?;
    let potential: Vec<_> = indices
        .iter()
        .map(|i| i.map_or(0., |slot| solution[slot]))
        .collect();
    let mut peak = 0f64;
    let mut power = 0.;
    let mut ports = vec![];
    for (key, pad, index, current) in pads {
        let drop = potential[index] * 1e3;
        peak = peak.max(drop);
        power += potential[index] * current;
        ports.push(json!({"load":key,"return_pad":pad["name"],"current_a":current,"drop_mv":drop}));
    }
    let losses = copper_losses(&mesh, &potential, &edges, power)?;
    let mv: Vec<_> = potential.iter().map(|v| v * 1e3).collect();
    let reached: Vec<_> = indices.iter().map(Option::is_some).collect();
    let mut layer_grids = vec![];
    let mut unreached = vec![];
    for (i, layer) in material.layers.iter().enumerate() {
        let range = i * cells..(i + 1) * cells;
        if reached[range.clone()].contains(&true) {
            layer_grids.push(json!({"layer":layer,"z_nm":material.depths[i],"mv":&mv[range.clone()],"mask":&reached[range]}));
        } else {
            unreached.push(layer);
        }
    }
    let bottom = (material.layers.len() - 1).max(1) * cells;
    let bounds = [
        mesh.origin[0],
        mesh.origin[1] - mesh.step[1] * mesh.rows as f64,
        mesh.origin[0] + mesh.step[0] * mesh.cols as f64,
        mesh.origin[1],
    ]
    .map(|x| x / 1e6);
    Ok(
        json!({"net":net,"backend":"cpu","source":source["name"],"assumed":inferred,"complete":!inferred,
        "loads":ports,"max_drop_mv":peak,"limit_mv":limit,"copper_loss_w":power,"passed":peak<=limit,"rows":mesh.rows,"cols":mesh.cols,"via_count":via_count,
        "copper_layers":material.layers,"layer_grids":layer_grids,"unreached_layers":unreached,
        "top_mv":&mv[..cells],"bottom_mv":&mv[bottom..],"top_mask":&reached[..cells],"bottom_mask":&reached[bottom..],
        "iterations":iterations,"residual_a":residual,"pitch_mm":mesh.step.map(|x|x/1e6),"bounds_mm":bounds,"losses":losses,
        "assumptions":"各铜层片电阻与按孔跨距分段的孔壁电阻，未连通层不输出电位场，单工况、统一铜温。默认就近匹配同一器件的地脚。小于单元的缝隙和铜颈可能被合并或遗漏，未计算动态地弹。"}),
    )
}
