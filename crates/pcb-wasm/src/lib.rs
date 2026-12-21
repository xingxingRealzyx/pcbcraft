//! Integer geometry for the editor's high-frequency pointer path.

/// Round nanometres to the nearest grid point, symmetrically about the origin.
#[allow(unsafe_code)] // Stable symbol exported to WebAssembly, no unsafe instructions.
#[unsafe(no_mangle)]
pub extern "C" fn pcb_snap_nm(value: i64, grid: i64) -> i64 {
    if grid <= 1 {
        return value;
    }
    let v = i128::from(value);
    let g = i128::from(grid);
    let result = (v + v.signum() * (g / 2)) / g * g;
    i64::try_from(result).unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ties_round_away_from_origin() {
        assert_eq!(pcb_snap_nm(125_000, 250_000), 250_000);
        assert_eq!(pcb_snap_nm(-125_000, 250_000), -250_000);
        assert_eq!(pcb_snap_nm(-124_999, 250_000), 0);
    }
}
