//! Quasi-TEM pair with independent widths. Extract Maxwell C in the real
//! dielectric and in vacuum, then propagate both ports of a uniform section.
//! See docs/simulation.md for assumptions, derivation and references.
use super::{C_MM_PS, Complex, PI, Result, Stack, Stimulus, Value, inverse, json};

type Pair = [[f64; 2]; 2];
const EPS0_PF_MM: f64 = 0.008_854_187_818_8;
const N: usize = 24;
const K: usize = 10;

// Widths and gaps in units of dielectric height. Map each strip to cos(theta)
// and expand its charge per d(theta)/pi in cos(m theta). The spectral Green
// function is 1/[eps0 k (1+er coth(kh))]. Its image series has ratio -r.
fn capacitance([a, b]: [f64; 2], gap: f64, er: f64) -> Result<Pair> {
    let radii = [a / 2., b / 2.];
    let centers = [0., a.midpoint(b) + gap];
    let angle = |i: usize| PI * (i as f64 + 0.5) / N as f64;
    let basis: [[f64; K]; N] =
        std::array::from_fn(|i| std::array::from_fn(|m| (angle(i) * m as f64).cos() / N as f64));
    let reflection = (er - 1.) / (er + 1.);
    let images = |dx: f64| {
        let mut weight = reflection.midpoint(1.);
        let mut sum = 0.;
        for k in 1..=320 {
            sum += weight * (dx * dx + 4. * f64::from(k * k)).ln();
            weight *= -reflection;
            if weight.abs() < 1e-13 {
                break;
            }
        }
        sum
    };
    let mut mat = [[0.; K * 2 + 2]; K * 2];
    for (p, radius) in radii.iter().enumerate() {
        let start = p * K;
        // Analytic integral of -ln|x-x'| on the same conductor. Only the
        // smooth image terms and the other conductor need quadrature.
        mat[start][start] = (2. / radius).ln();
        mat[start][2 * K + p] = 1.;
        for m in 1..K {
            mat[start + m][start + m] = 0.5 / m as f64;
        }
        for q in 0..=p {
            let mut kernel = [[0.; N]; N];
            for (i, row) in kernel.iter_mut().enumerate() {
                let x = centers[p] + radius * angle(i).cos();
                for (j, entry) in row.iter_mut().enumerate() {
                    let dx = x - centers[q] - radii[q] * angle(j).cos();
                    *entry = images(dx) - if p == q { 0. } else { dx.abs().ln() };
                }
            }
            for m in 0..K {
                let mut row = [0.; N];
                for (i, values) in kernel.iter().enumerate() {
                    for (sum, v) in row.iter_mut().zip(values) {
                        *sum += basis[i][m] * v;
                    }
                }
                for n in 0..K {
                    let term: f64 = row.iter().zip(&basis).map(|(v, t)| v * t[n]).sum();
                    mat[start + m][q * K + n] += term;
                    if p != q {
                        mat[q * K + n][start + m] = term;
                    }
                }
            }
        }
    }
    // Eliminate against two unit-voltage excitations. The energy matrix
    // must be positive definite, so reject a failed pivot.
    for i in 0..2 * K {
        let diagonal = mat[i][i];
        if !diagonal.is_finite() || diagonal <= 1e-12 {
            return Err("微带截面矩阵不可解".into());
        }
        for v in &mut mat[i][i..] {
            *v /= diagonal;
        }
        let pivot = mat[i];
        for (j, row) in mat.iter_mut().enumerate() {
            if j == i {
                continue;
            }
            let factor = row[i];
            for (v, u) in row[i..].iter_mut().zip(&pivot[i..]) {
                *v -= factor * u;
            }
        }
    }
    Ok(std::array::from_fn(|i| {
        std::array::from_fn(|j| mat[K * i][2 * K + j] * PI * EPS0_PF_MM * (1. + er))
    }))
}

fn extract(stack: Stack, widths: [f64; 2], gap: f64) -> Result<(Pair, Pair)> {
    let w = widths.map(|v| v / stack.h);
    let g = gap / stack.h;
    if !w.iter().all(|v| (0.01..=10.).contains(v))
        || !(0.01..=100.).contains(&g)
        || g < 0.05 * w[0].max(w[1])
    {
        return Err("非等宽线对的宽高比或间隙超出当前截面网格范围".into());
    }
    let air = capacitance(w, g, 1.)?;
    let c = capacitance(w, g, stack.er)?;
    let det = |a: Pair| a[0][0] * a[1][1] - a[0][1] * a[1][0];
    if det(air) <= 0. || det(c) <= 0. {
        return Err("非等宽线对电容矩阵异常".into());
    }
    let factor = 1. / (det(air) * C_MM_PS.powi(2));
    let l = [[air[1][1], -air[0][1]], [-air[1][0], air[0][0]]].map(|row| row.map(|v| v * factor));
    Ok((c, l))
}

const ZERO: Complex = Complex { re: 0., im: 0. };
const ONE: Complex = Complex { re: 1., im: 0. };
const Z: f64 = 100.; // Scale currents by Z for a balanced matrix.
type Matrix = [[Complex; 4]; 4];
fn product(a: &Matrix, b: &Matrix) -> Matrix {
    a.map(|row| std::array::from_fn(|j| (0..4).fold(ZERO, |s, k| s + row[k] * b[k][j])))
}

// exp(s*length*[0 L/Z; Z*C 0]) maps the receiver voltages and currents
// back to the source. Use scaling and squaring, avoiding modal eigenvectors
// that become singular for degenerate velocities in a homogeneous medium.
fn transfer(
    capacitance: Pair,
    inductance: Pair,
    length: f64,
    s: Complex,
    drive: Stimulus,
) -> [(Complex, Complex); 2] {
    let mut matrix = [[ZERO; 4]; 4];
    let mut result = matrix;
    for i in 0..2 {
        for j in 0..2 {
            matrix[i][j + 2] = s * (inductance[i][j] * length / Z);
            matrix[i + 2][j] = s * (capacitance[i][j] * length * Z);
        }
        result[i][i] = ONE;
        result[i + 2][i + 2] = ONE;
    }
    let norm = matrix
        .iter()
        .map(|row| row.iter().map(|v| v.re.hypot(v.im)).sum::<f64>())
        .fold(0f64, f64::max);
    let count = (4. * norm).log2().ceil().clamp(0., 48.) as i32;
    let factor = 2f64.powi(-count);
    for v in matrix.iter_mut().flatten() {
        *v = *v * factor;
    }
    let mut term = result;
    for i in 1..=13 {
        term = product(&term, &matrix);
        for (v, delta) in result.iter_mut().flatten().zip(term.iter_mut().flatten()) {
            *delta = *delta * (1. / f64::from(i));
            *v = *v + *delta;
        }
    }
    for _ in 0..count {
        result = product(&result, &result);
    }
    let load_y = (ONE * drive.load.recip() + s * drive.capacitance) * Z;
    let ports = result.map(|row| [row[0] + row[2] * load_y, row[1] + row[3] * load_y]);
    let input = |i: usize, j: usize| ports[i][j] + ports[i + 2][j] * (drive.source / Z);
    let det = (input(0, 0) * input(1, 1) + input(0, 1) * input(1, 0) * (-1.)).reciprocal();
    [0, 1].map(|a| {
        let b = 1 - a;
        let far_quiet = input(b, a) * det * (-1.);
        let near_quiet = ports[b][a] * input(b, b) * det + ports[b][b] * far_quiet;
        (near_quiet, far_quiet)
    })
}

pub(super) fn solve(
    stack: Stack,
    p: &Value,
    widths: [f64; 2],
    gap: f64,
    length: f64,
) -> Result<Value> {
    let drive = Stimulus::read(p)?;
    let (c, l) = extract(stack, widths, gap)?;
    // trace(LC) bounds the largest eigenvalue and hence squared delay.
    let trace = l[0][0] * c[0][0] + l[1][1] * c[1][1] + 2. * l[0][1] * c[1][0];
    let rc = drive.capacitance / (drive.source.recip() + drive.load.recip());
    let duration = 16. * drive.sigma + 24. * length * trace.sqrt() + 8. * rc;
    let peak = |v: &[f64]| v.iter().map(|x| x.abs()).fold(0f64, f64::max) * 1000.;
    let mut next = [0.; 2];
    let mut fext = [0.; 2];
    for i in 0..2 {
        let wave = inverse(duration, drive, 256, |s| {
            transfer(c, l, length, s, drive)[i]
        })?;
        next[i] = peak(&wave.input);
        fext[i] = peak(&wave.output);
    }
    Ok(
        json!({"model":"asymmetric_microstrip_mom","widths_mm":widths,"capacitance_pf_mm":c,
        "inductance_ph_mm":l,"next_mv":next[0].max(next[1]),"fext_mv":fext[0].max(fext[1]),
        "a_to_b":{"next_mv":next[0],"fext_mv":fext[0]},"b_to_a":{"next_mv":next[1],"fext_mv":fext[1]}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dielectric_interface_matches_independent_field_solution() {
        let stack = Stack {
            h: 1.5,
            t: 0.035,
            er: 4.3,
        };
        let (c, l) = extract(stack, [0.2, 0.15], 0.525).unwrap();
        // Spectral reference checked with an independent finite-difference mesh
        // (641 x 257 nodes, outer boundary at 120 mm).
        for (got, expected) in [
            (c, [[0.043_046, -0.012_536], [-0.012_536, 0.040_035]]),
            (l, [[817.915, 298.067], [298.067, 874.581]]),
        ] {
            for (v, w) in got.iter().flatten().zip(expected.iter().flatten()) {
                assert!((v / w - 1.).abs() < 0.002, "{v} vs {w}");
            }
        }
        assert!(extract(stack, [0.2, 0.15], 0.).is_err());
    }
    #[test]
    fn symmetric_transfer_agrees_with_modal_solution() {
        let drive = Stimulus::read(&json!({})).unwrap();
        let s = Complex {
            re: 0.001,
            im: 0.01,
        };
        let c: Pair = [[0.048, -0.012], [-0.012, 0.048]];
        let l = [[720., 250.], [250., 720.]];
        let modes = [1., -1.].map(|sign| {
            let c = c[0][0] + sign * c[0][1];
            let l = l[0][0] + sign * l[0][1];
            let impedance = (l / c).sqrt();
            let (cosh, sinh) = super::super::abcd(s, 10. * (l * c).sqrt());
            let load_y = ONE * drive.load.recip() + s * drive.capacitance;
            let near = cosh + sinh * load_y * impedance;
            let far =
                (near + (sinh * impedance.recip() + cosh * load_y) * drive.source).reciprocal();
            [near * far, far]
        });
        for (a, b) in transfer(c, l, 10., s, drive) {
            for (i, port) in [a, b].into_iter().enumerate() {
                let e = port + (modes[1][i] + modes[0][i] * (-1.)) * 0.5;
                assert!(e.re.hypot(e.im) < 1e-12);
            }
        }
    }
}
