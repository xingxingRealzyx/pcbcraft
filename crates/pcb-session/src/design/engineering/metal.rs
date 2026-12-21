//! Safe process boundary to the optional Apple Metal kernels. The helper
//! and shaders are compiled into the application, never loaded from a board.
use super::Result;
#[cfg(pcb_metal)]
fn dispatch(
    mode: u32,
    cols: usize,
    rows: usize,
    steps: usize,
    values: impl Iterator<Item = f32>,
) -> Result<(Vec<f32>, String)> {
    use std::{
        io::Write,
        os::unix::fs::PermissionsExt,
        process::{Command, Stdio},
    };
    let count = cols * rows;
    let kernel = include_bytes!("../../../metal/compute.metal");
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let bin = dir.path().join("solver");
    std::fs::write(&bin, include_bytes!(concat!(env!("OUT_DIR"), "/pcb-metal")))
        .map_err(|e| e.to_string())?;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| e.to_string())?;
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut input = Vec::new();
    for v in [
        kernel.len() as u32,
        mode,
        cols as u32,
        rows as u32,
        steps as u32,
    ] {
        input.extend(v.to_le_bytes());
    }
    input.extend(kernel);
    for x in values {
        input.extend(x.to_le_bytes());
    }
    let wrote = child
        .stdin
        .take()
        .ok_or("缺少 GPU 输入通道")?
        .write_all(&input);
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let device = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    if !out.status.success() || out.stdout.len() != count * 4 || wrote.is_err() {
        return Err(format!("Metal 计算失败 {device}"));
    }
    let result: Vec<_> = out
        .stdout
        .chunks_exact(4)
        .map(|a| f32::from_le_bytes([a[0], a[1], a[2], a[3]]))
        .collect();
    if result.iter().any(|x| !x.is_finite()) {
        return Err("Metal 计算产生了无效数值".into());
    }
    Ok((result, device))
}
#[cfg(not(pcb_metal))]
fn dispatch(
    _: u32,
    _: usize,
    _: usize,
    _: usize,
    _: impl Iterator<Item = f32>,
) -> Result<(Vec<f32>, String)> {
    Err("此构建不含 Apple Metal 后端".into())
}
pub(super) fn solve(
    cols: usize,
    rows: usize,
    cells: &[[f32; 6]],
    steps: usize,
) -> Result<Vec<f32>> {
    if !(1..=1024).contains(&cols)
        || !(1..=1024).contains(&rows)
        || cells.len() != cols * rows
        || !(1..=50000).contains(&steps)
    {
        return Err("热网格或迭代次数无效".into());
    }
    dispatch(0, cols, rows, steps, cells.iter().flatten().copied()).map(|p| p.0)
}
pub(super) fn field(
    cols: usize,
    rows: usize,
    lines: &[[f32; 7]],
    probes: &[[f32; 3]],
) -> Result<(Vec<f32>, String)> {
    if !(1..=1024).contains(&cols)
        || !(1..=1024).contains(&rows)
        || probes.len() != cols * rows
        || !(1..=50000).contains(&lines.len())
    {
        return Err("近场网格或导线数无效".into());
    }
    dispatch(
        1,
        cols,
        rows,
        lines.len(),
        lines
            .iter()
            .flatten()
            .chain(probes.iter().flatten())
            .copied(),
    )
}
