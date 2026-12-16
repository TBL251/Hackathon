pub mod layout;
pub mod quadtree;
pub mod rot_bank;
pub mod surrogate;

use std::sync::OnceLock;

/// Minimum safety pad (mm) added per piece on top of `gap / 2` for standard `<= 6000 mm` sheets.
pub const CDE_FLOAT_PAD_MM: f64 = 0.003;

/// Computes `f32` quantization safety pad scaled to sheet dimension `max(L, W)`.
/// Keeps `0.003 mm` bit-identical for `<= 6000 mm` (`8 * ulp_f32(6000) = 0.00390625`),
/// and scales as `max(0.003, 8 * ulp_f32(max(L, W)))` on larger sheets.
#[inline]
pub fn cde_float_pad_for_sheet(length: f64, width: f64) -> f64 {
    let max_dim = length.max(width);
    if !max_dim.is_finite() || max_dim <= 6000.0 {
        CDE_FLOAT_PAD_MM
    } else {
        let x = max_dim as f32;
        let ulp = (f32::from_bits(x.to_bits().saturating_add(1)) - x).abs() as f64;
        CDE_FLOAT_PAD_MM.max(8.0 * ulp)
    }
}

/// Maximum outer-enclosing convex parts per concave surrogate shape.
pub const MAX_SURR_PARTS: usize = 6;

/// Maximum vertices per convex surrogate part (`<= 8` keeps SAT register-resident).
pub const MAX_PART_VERTS: usize = 8;

/// Maximum medial-axis poles per piece in `f32` SoA layout.
pub const MAX_CDE_POLES: usize = 8;

/// Returns true when `FABRIC_NEST_TRACE` is set to a non-zero value (`1`, `true`, etc.).
/// Cached once so disabled tracing costs 0 syscalls.
#[inline]
pub fn trace_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("FABRIC_NEST_TRACE")
            .map(|v| {
                let t = v.trim();
                !t.is_empty() && t != "0" && !t.eq_ignore_ascii_case("false")
            })
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cde_float_pad_preserves_6000_exact_and_scales_with_large_sheet_ulp() {
        assert_eq!(cde_float_pad_for_sheet(6000.0, 1500.0), 0.003);
        assert_eq!(cde_float_pad_for_sheet(1200.0, 420.0), 0.003);
        let pad_9k = cde_float_pad_for_sheet(9000.0, 1500.0);
        let pad_20k = cde_float_pad_for_sheet(20000.0, 5000.0);
        assert!((pad_9k - 8.0 * (1.0 / 1024.0)).abs() < 1e-12);
        assert!((pad_20k - 8.0 * (1.0 / 512.0)).abs() < 1e-12);
        assert!(pad_20k > pad_9k && pad_9k > 0.003);
    }
}
