//! Power-on step response for the same heat flow matrix as the steady solver.
//! y = sqrt(C) (T - Ta) gives y' = f - H y, with symmetric H = G / sqrt(Ci Cj).
//! A rational Krylov projection resolves the slow spreading modes without an
//! explicit time step set by the smallest copper cell. Diagonalize the reduced
//! symmetric problem once, then evaluate both temperature and heat loss at t.
use super::{Material, Matrix, Mesh, Result, Value, json, number};

// Densities and specific heat capacities, Table 2, Micromachines 13 (2022).
// https://www.mdpi.com/2072-666X/13/4/634#table2
const FR4: f64 = 1850. * 1300.;
const COPPER: f64 = 8900. * 381.;
const ORDER: usize = 40;

fn inner(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn add(to: &mut [f64], scale: f64, from: &[f64]) {
    for (y, x) in to.iter_mut().zip(from) {
        *y += scale * x;
    }
}

// Only the five-point mesh stencil is factored here. A band row stores the
// diagonal first followed by entries to its left in reverse column order.
struct Cholesky(Vec<Vec<f64>>);
impl Cholesky {
    fn shifted(h: &Matrix, width: usize, shift: f64) -> Result<Self> {
        let mut l = vec![vec![0.; width + 1]; h.diagonal.len()];
        for &(i, j, g) in &h.edges {
            l[i.max(j)][i.abs_diff(j)] -= g;
        }
        for (i, &d) in h.diagonal.iter().enumerate() {
            let (prev, rest) = l.split_at_mut(i);
            let row = &mut rest[0];
            for k in (1..=width.min(i)).rev() {
                let prior = &prev[i - k];
                row[k] = (row[k] - inner(&row[k + 1..], &prior[1..])) / prior[0];
            }
            row[0] = (d + shift - inner(&row[1..], &row[1..])).sqrt();
            if !row[0].is_finite() || row[0] <= 0. {
                return Err("热瞬态矩阵分解失败".into());
            }
        }
        Ok(Self(l))
    }

    fn solve(&self, rhs: &[f64]) -> Vec<f64> {
        let mut y = rhs.to_vec();
        for (i, l) in self.0.iter().enumerate() {
            let mut total = y[i];
            for (v, &a) in y[..i].iter().rev().zip(&l[1..]) {
                total -= v * a;
            }
            y[i] = total / l[0];
        }
        for (i, l) in self.0.iter().enumerate().rev() {
            y[i] /= l[0];
            let current = y[i];
            for (v, &a) in y[..i].iter_mut().rev().zip(&l[1..]) {
                *v -= current * a;
            }
        }
        y
    }
}

fn append(q: &mut Vec<Vec<f64>>, mut v: Vec<f64>) -> bool {
    let orig = inner(&v, &v).sqrt();
    for _ in 0..2 {
        for col in q.iter() {
            let dot = inner(&v, col);
            add(&mut v, -dot, col);
        }
    }
    let norm = inner(&v, &v).sqrt();
    if norm <= orig * 1e-10 {
        return false;
    }
    for x in &mut v {
        *x /= norm;
    }
    q.push(v);
    true
}

// Cyclic Jacobi rotations. Each output row is one normalized eigenvector.
fn diagonalize(mut matrix: Vec<Vec<f64>>) -> Result<(Vec<f64>, Vec<Vec<f64>>)> {
    let size = matrix.len();
    let mut vectors = vec![vec![0.; size]; size];
    for (i, mode) in vectors.iter_mut().enumerate() {
        mode[i] = 1.;
    }
    for _ in 0..40 {
        let mut changed = false;
        for i in 0..size {
            for j in 0..i {
                let (diag_i, diag_j, coupling) = (matrix[i][i], matrix[j][j], matrix[i][j]);
                if coupling.abs() <= 1e-13 * (diag_i * diag_j).abs().sqrt() {
                    continue;
                }
                let ratio = (diag_j - diag_i) / (2. * coupling);
                let tangent = ratio.signum() / (ratio.abs() + ratio.hypot(1.));
                let cos = 1. / tangent.hypot(1.);
                let sin = tangent * cos;
                for k in 0..size {
                    let first = vectors[i][k];
                    let second = vectors[j][k];
                    vectors[i][k] = cos * first - sin * second;
                    vectors[j][k] = sin * first + cos * second;
                    if k == i || k == j {
                        continue;
                    }
                    let first = matrix[i][k];
                    let second = matrix[j][k];
                    matrix[i][k] = cos * first - sin * second;
                    matrix[j][k] = sin * first + cos * second;
                    matrix[k][i] = matrix[i][k];
                    matrix[k][j] = matrix[j][k];
                }
                matrix[i][i] = diag_i - tangent * coupling;
                matrix[j][j] = diag_j + tangent * coupling;
                matrix[i][j] = 0.;
                matrix[j][i] = 0.;
                changed = true;
            }
        }
        if !changed {
            let rates: Vec<_> = matrix.iter().enumerate().map(|(i, row)| row[i]).collect();
            if rates.iter().all(|mode| mode.is_finite() && *mode > 0.) {
                return Ok((rates, vectors));
            }
            break;
        }
    }
    Err("热瞬态模态求解未收敛".into())
}

struct Mode {
    rate: f64,
    amplitude: Vec<f64>,
    outflow: f64,
}

fn modes(
    conductance: &Matrix,
    mesh: &Mesh,
    cap: &[f64],
    steady: &[f64],
    convection: f64,
) -> Result<Vec<Mode>> {
    if conductance.rhs.iter().all(|column| *column == 0.) {
        return Ok(vec![]);
    }
    let sqrt: Vec<_> = cap.iter().map(|c| c.sqrt()).collect();
    let inv: Vec<_> = sqrt
        .iter()
        .map(|x| if *x > 0. { 1. / x } else { 0. })
        .collect();
    let forcing: Vec<_> = conductance
        .rhs
        .iter()
        .zip(&inv)
        .map(|(watts, d)| watts * d)
        .collect();
    let mut scaled = Matrix::new(cap.len());
    for &(i, j, weight) in &conductance.edges {
        scaled.edges.push((i, j, weight * inv[i] * inv[j]));
    }
    let mut low = f64::INFINITY;
    let mut high = 0.0_f64;
    for (i, &c) in cap.iter().enumerate() {
        scaled.diagonal[i] = if c > 0. {
            conductance.diagonal[i] / c
        } else {
            1.
        };
        if c > 0. {
            low = low.min(2. * convection * mesh.area[i] / c);
            high = high.max(2. * scaled.diagonal[i]);
        }
    }
    let solver = Cholesky::shifted(&scaled, mesh.cols, (high * low).sqrt())?;
    let mut basis = Vec::new();
    append(&mut basis, forcing.clone());
    append(
        &mut basis,
        steady.iter().zip(&sqrt).map(|(t, c)| t * c).collect(),
    );
    while basis.len() < ORDER - 1 {
        let column = solver.solve(basis.last().ok_or("热激励过小")?);
        if !append(&mut basis, column) {
            break;
        }
    }
    // Include the constant temperature test function to conserve total energy.
    append(&mut basis, sqrt);
    let mut reduced = Vec::new();
    let mut column = vec![0.; cap.len()];
    for col in &basis {
        scaled.mul(col, &mut column);
        reduced.push(basis.iter().map(|row| inner(row, &column)).collect());
    }
    let (rates, rotation) = diagonalize(reduced)?;
    let mut out = Vec::new();
    for (rate, coeff) in rates.into_iter().zip(rotation) {
        let mut amplitude = vec![0.; cap.len()];
        for (a, col) in coeff.into_iter().zip(&basis) {
            add(&mut amplitude, a, col);
        }
        let strength = inner(&amplitude, &forcing) / rate;
        for (y, d) in amplitude.iter_mut().zip(&inv) {
            *y *= d * strength;
        }
        let outflow = 2. * convection * inner(&mesh.area, &amplitude);
        out.push(Mode {
            rate,
            amplitude,
            outflow,
        });
    }
    Ok(out)
}

pub(super) fn run(
    p: &Value,
    mesh: &Mesh,
    m: &Matrix,
    material: &Material,
    steady: &[f64],
    packages: &[f64],
) -> Result<Option<Value>> {
    let duration = number(p, "duration_s", 0., 0., 86400.)?;
    let frames = p
        .get("frames")
        .map_or(Some(24), Value::as_u64)
        .filter(|n| (2..=96).contains(n))
        .ok_or("热瞬态帧数应为 2 至 96 的整数")?;
    if duration == 0. {
        return Ok(None);
    }
    let ambient = number(p, "ambient_c", 25., -100., 250.)?;
    let convection = number(p, "convection_w_m2k", 10., 0.1, 5000.)?;
    let cap: Vec<_> = mesh
        .area
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let fr4_volume = a * material.substrate;
            let cu_volume = (mesh.sheet[i] * mesh.step[0] * mesh.step[1] * 1e-18
                - super::FR4_K * fr4_volume)
                / super::CU_K;
            FR4 * fr4_volume + COPPER * cu_volume.max(0.) + packages[i]
        })
        .collect();
    let modes = modes(m, mesh, &cap, steady, convection)?;
    let area = mesh.area.iter().sum::<f64>();
    let mut times = vec![];
    let mut fields = vec![];
    let mut peaks = vec![];
    let mut means = vec![];
    let mut rise = vec![0.; cap.len()];
    let mut convected = 0.;
    for i in 0..frames {
        let t = duration * (i as f64 / (frames - 1) as f64).powi(3);
        times.push(t);
        rise.fill(0.);
        convected = 0.;
        for mode in &modes {
            let delta = -(-mode.rate * t).exp_m1();
            add(&mut rise, delta, &mode.amplitude);
            convected += mode.outflow * (t - delta / mode.rate);
        }
        peaks.push(ambient + rise.iter().copied().fold(0., f64::max));
        means.push(ambient + inner(&mesh.area, &rise) / area);
        fields.push(rise.iter().map(|v| ambient + v).collect::<Vec<_>>());
    }
    let input = duration * m.rhs.iter().sum::<f64>();
    let stored = inner(&cap, &rise);
    let error = (input - stored - convected).abs();
    if !error.is_finite() || error > 1e-6 * input.max(1e-8) {
        return Err("热瞬态能量平衡未收敛".into());
    }
    Ok(Some(json!({
        "model":"power_step_2d_fvm","backend":"cpu","solver":"rational_krylov","modes":modes.len(),
        "duration_s":duration,"times_s":times,"max_temp_c":peaks,"mean_temp_c":means,"temperatures_c":fields,
        "heat_capacity_j_k":cap.iter().sum::<f64>(),"input_j":input,"stored_j":stored,
        "convected_j":convected,"energy_balance_error_j":error,
        "package_capacity_j_k":packages.iter().sum::<f64>(),"fr4_j_m3k":FR4,"copper_j_m3k":COPPER,
        "assumptions":"从环境温度起恒功率上电，板材及铜箔贡献热容，两面等温。指定的器件热容均摊到封装投影，未给定的热容按零处理。热源与铜损恒定，未求解芯片结温、焊料热容和气流场。"
    })))
}
