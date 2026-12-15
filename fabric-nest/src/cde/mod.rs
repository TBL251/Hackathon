pub mod layout;
pub mod quadtree;
pub mod rot_bank;
pub mod surrogate;

use std::sync::OnceLock;

/// Extra safety pad (mm) added per piece on top of `gap / 2` so `f32` quantization (~7e-4 mm at 6000 mm)
/// can never under-approximate exact `f64` Euclidean clearance.
pub const CDE_FLOAT_PAD_MM: f64 = 0.003;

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
