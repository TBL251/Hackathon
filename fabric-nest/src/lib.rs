pub mod cde;
pub mod geom;
pub mod io;
pub mod model;
#[cfg_attr(not(test), warn(clippy::unwrap_used))]
pub mod solver;
pub mod spatial;
pub mod verifier;

pub const DEFAULT_TIME_LIMIT_SECS: f64 = 105.0;
