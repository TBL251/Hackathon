use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

use serde::Deserialize;

use crate::geom::Vec2;
use crate::model::{
    Constraints, ObjectiveMode, PlacedShape, Placement, PieceSpec, Problem, RotationPolicy, Shape,
    Solution,
};

#[derive(Deserialize)]
struct RawProblem {
    #[serde(rename = "L")]
    l: f64,
    #[serde(rename = "W")]
    w: f64,
    pieces: Vec<RawPiece>,
    #[serde(default)]
    gap: Option<f64>,
    #[serde(default)]
    allow_flip: Option<bool>,
    #[serde(default)]
    allowed_angles_deg: Option<Vec<f64>>,
    #[serde(default)]
    defect_zones: Option<Vec<Vec<[f64; 2]>>>,
    // Temporary Finals JSON schema for `objective`; isolated in `RawProblem` until official Finals spec is published.
    #[serde(default)]
    objective: Option<RawObjective>,
}

#[derive(Deserialize)]
struct RawObjective {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    fixed_n: Option<usize>,
    #[serde(default)]
    set_weights: Option<Vec<f64>>,
}

#[derive(Deserialize)]
struct RawPiece {
    id: String,
    quantity: usize,
    vertices: Option<Vec<[f64; 2]>>,
    radius: Option<f64>,
    #[serde(default)]
    allowed_angles_deg: Option<Vec<f64>>,
}

#[derive(Deserialize)]
struct RawSolution {
    placements: Vec<RawPlacement>,
}

#[derive(Deserialize)]
struct RawPlacement {
    set_id: usize,
    piece_id: String,
    vertices: Option<Vec<[f64; 2]>>,
    center: Option<[f64; 2]>,
}

pub fn read_problem(path: &Path) -> Result<Problem, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    read_problem_str(&text)
}

pub fn read_problem_str(json_str: &str) -> Result<Problem, String> {
    let raw: RawProblem =
        serde_json::from_str(json_str).map_err(|e| format!("invalid problem JSON: {e}"))?;

    if !raw.l.is_finite() || raw.l <= 0.0 || raw.l.fract() != 0.0 {
        return Err(format!("L must be a positive integer, got {}", raw.l));
    }
    if !raw.w.is_finite() || raw.w <= 0.0 || raw.w.fract() != 0.0 {
        return Err(format!("W must be a positive integer, got {}", raw.w));
    }
    if raw.pieces.is_empty() {
        return Err("pieces list must not be empty".to_string());
    }

    let mut seen_ids = HashSet::with_capacity(raw.pieces.len());
    let mut pieces = Vec::with_capacity(raw.pieces.len());
    let mut piece_rotations: Vec<Option<RotationPolicy>> = Vec::new();
    let mut any_piece_rot = false;

    for rp in raw.pieces {
        if rp.id.is_empty() {
            return Err("piece id must not be empty".to_string());
        }
        if !seen_ids.insert(rp.id.clone()) {
            return Err(format!("duplicate piece id: {}", rp.id));
        }
        if rp.quantity == 0 {
            return Err(format!("piece {} has quantity 0", rp.id));
        }
        let shape = match (rp.vertices, rp.radius) {
            (Some(vs), None) => {
                if vs.len() < 3 {
                    return Err(format!("polygon {} has < 3 vertices", rp.id));
                }
                let vertices: Vec<Vec2> = vs
                    .into_iter()
                    .map(|[x, y]| Vec2::new(x, y))
                    .collect();
                if vertices.iter().any(|v| !v.x.is_finite() || !v.y.is_finite()) {
                    return Err(format!("polygon {} has non-finite coordinates", rp.id));
                }
                let area = crate::geom::polygon_area(&vertices);
                if area <= 1e-6 {
                    eprintln!(
                        "warning: polygon {} has near-zero area ({area:.3e} mm^2)",
                        rp.id
                    );
                }
                if polygon_self_intersects(&vertices) {
                    eprintln!("warning: polygon {} has self-intersecting edges", rp.id);
                }
                Shape::Polygon { vertices }
            }
            (None, Some(r)) => {
                if !r.is_finite() || r < 1.0 || r.fract() != 0.0 {
                    return Err(format!(
                        "circle {} radius must be an integer >= 1, got {r}",
                        rp.id
                    ));
                }
                Shape::Circle { radius: r }
            }
            (Some(_), Some(_)) => {
                return Err(format!(
                    "piece {} specifies both vertices and radius",
                    rp.id
                ));
            }
            (None, None) => {
                return Err(format!(
                    "piece {} must specify either vertices or radius",
                    rp.id
                ));
            }
        };
        let p_rot = match rp.allowed_angles_deg.filter(|v| !v.is_empty()) {
            Some(degs) => {
                any_piece_rot = true;
                Some(parse_allowed_angles(
                    degs,
                    &format!("piece {}", rp.id),
                )?)
            }
            None => None,
        };
        piece_rotations.push(p_rot);
        pieces.push(PieceSpec {
            id: rp.id,
            quantity: rp.quantity,
            shape,
        });
    }

    let mut constraints = Constraints::default();
    if let Some(g) = raw.gap {
        if !g.is_finite() || g < 0.0 {
            return Err(format!("gap must be finite and >= 0, got {g}"));
        }
        constraints.gap = g;
    }
    if let Some(fl) = raw.allow_flip {
        constraints.allow_flip = fl;
    }
    if let Some(degs) = raw.allowed_angles_deg.filter(|v| !v.is_empty()) {
        constraints.rotation = parse_allowed_angles(degs, "problem")?;
    }
    if any_piece_rot {
        constraints.piece_rotations = piece_rotations;
    }
    if let Some(dzs) = raw.defect_zones {
        let mut zones = Vec::with_capacity(dzs.len());
        for (z_idx, dz) in dzs.into_iter().enumerate() {
            if dz.len() < 3 {
                return Err(format!("defect_zones[{z_idx}] has < 3 vertices"));
            }
            let mut poly = Vec::with_capacity(dz.len());
            for [x, y] in dz {
                if !x.is_finite() || !y.is_finite() {
                    return Err(format!("defect_zones[{z_idx}] has non-finite coordinates"));
                }
                poly.push(Vec2::new(x, y));
            }
            zones.push(poly);
        }
        constraints.defect_zones = zones;
    }
    if let Some(raw_obj) = raw.objective {
        constraints.objective = parse_objective(raw_obj)?;
    }

    Ok(Problem {
        length: raw.l,
        width: raw.w,
        pieces,
        constraints,
    })
}

fn parse_objective(raw_obj: RawObjective) -> Result<ObjectiveMode, String> {
    match raw_obj.kind.as_str() {
        "max_complete_sets" => Ok(ObjectiveMode::MaxCompleteSets),
        "min_strip_length" => {
            let Some(fixed_n) = raw_obj.fixed_n else {
                return Err("objective 'min_strip_length' requires 'fixed_n'".to_string());
            };
            if fixed_n == 0 {
                return Err("objective 'min_strip_length' requires fixed_n >= 1".to_string());
            }
            Ok(ObjectiveMode::MinStripLength { fixed_n })
        }
        "max_weighted_bundles" => {
            let Some(weights) = raw_obj.set_weights else {
                return Err(
                    "objective 'max_weighted_bundles' requires 'set_weights'".to_string(),
                );
            };
            if weights.is_empty() {
                return Err(
                    "objective 'max_weighted_bundles' requires non-empty 'set_weights'".to_string(),
                );
            }
            if weights.iter().any(|w| !w.is_finite() || *w < 0.0)
                || weights.iter().all(|w| *w == 0.0)
            {
                return Err(
                    "objective 'max_weighted_bundles' requires finite non-negative 'set_weights' with at least one positive weight"
                        .to_string(),
                );
            }
            Ok(ObjectiveMode::MaxWeightedBundles {
                set_weights: weights,
            })
        }
        other => Err(format!(
            "unknown objective.type '{other}'; expected 'max_complete_sets', 'min_strip_length', or 'max_weighted_bundles'"
        )),
    }
}

fn parse_allowed_angles(degs: Vec<f64>, ctx: &str) -> Result<RotationPolicy, String> {
    if let Some(bad) = degs.iter().copied().find(|d| !d.is_finite()) {
        return Err(format!(
            "{ctx}: allowed_angles_deg must be finite, got {bad}"
        ));
    }
    Ok(RotationPolicy::AllowedAnglesRad(
        degs.into_iter().map(|d| d.to_radians()).collect(),
    ))
}

fn segments_properly_or_interior_intersect(a1: Vec2, a2: Vec2, b1: Vec2, b2: Vec2) -> bool {
    let eps = 1e-9;
    if a1.x.max(a2.x) < b1.x.min(b2.x) - eps
        || b1.x.max(b2.x) < a1.x.min(a2.x) - eps
        || a1.y.max(a2.y) < b1.y.min(b2.y) - eps
        || b1.y.max(b2.y) < a1.y.min(a2.y) - eps
    {
        return false;
    }
    let da = a2 - a1;
    let db = b2 - b1;
    let la = da.norm();
    let lb = db.norm();
    if la <= 1e-12 || lb <= 1e-12 {
        return false;
    }
    let o1 = da.cross(b1 - a1) / la;
    let o2 = da.cross(b2 - a1) / la;
    let o3 = db.cross(a1 - b1) / lb;
    let o4 = db.cross(a2 - b1) / lb;
    if ((o1 > eps && o2 < -eps) || (o1 < -eps && o2 > eps))
        && ((o3 > eps && o4 < -eps) || (o3 < -eps && o4 > eps))
    {
        return true;
    }
    let on_seg = |p: Vec2, s1: Vec2, s2: Vec2| -> bool {
        let d = s2 - s1;
        let l2 = d.norm_sq();
        if l2 <= 1e-24 {
            return false;
        }
        let t = (p - s1).dot(d) / l2;
        t > 1e-7 && t < 1.0 - 1e-7 && (d.cross(p - s1).abs() / l2.sqrt()) <= eps
    };
    on_seg(b1, a1, a2) || on_seg(b2, a1, a2) || on_seg(a1, b1, b2) || on_seg(a2, b1, b2)
}

fn polygon_self_intersects(pts: &[Vec2]) -> bool {
    let clean = crate::geom::clean_collinear(pts, 1e-10);
    let m = clean.len();
    if m < 4 {
        return false;
    }
    for i in 0..m {
        let a1 = clean[i];
        let a2 = clean[(i + 1) % m];
        for j in (i + 2)..m {
            if i == 0 && j + 1 == m {
                continue;
            }
            let b1 = clean[j];
            let b2 = clean[(j + 1) % m];
            if segments_properly_or_interior_intersect(a1, a2, b1, b2) {
                return true;
            }
        }
    }
    false
}

pub fn read_solution(path: &Path) -> Result<Solution, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    read_solution_str(&text)
}

pub fn read_solution_str(json_str: &str) -> Result<Solution, String> {
    let raw: RawSolution =
        serde_json::from_str(json_str).map_err(|e| format!("invalid solution JSON: {e}"))?;

    let mut placements = Vec::with_capacity(raw.placements.len());
    for rp in raw.placements {
        let shape = match (rp.vertices, rp.center) {
            (Some(vs), None) => {
                let vertices: Vec<Vec2> = vs
                    .into_iter()
                    .map(|[x, y]| Vec2::new(x, y))
                    .collect();
                if vertices.iter().any(|v| !v.x.is_finite() || !v.y.is_finite()) {
                    return Err(format!(
                        "placement {} (set {}) has non-finite vertex",
                        rp.piece_id, rp.set_id
                    ));
                }
                PlacedShape::Polygon { vertices }
            }
            (None, Some([cx, cy])) => {
                if !cx.is_finite() || !cy.is_finite() {
                    return Err(format!(
                        "placement {} (set {}) has non-finite center",
                        rp.piece_id, rp.set_id
                    ));
                }
                PlacedShape::Circle {
                    center: Vec2::new(cx, cy),
                }
            }
            _ => {
                return Err(format!(
                    "placement {} (set {}) must have exactly one of vertices or center",
                    rp.piece_id, rp.set_id
                ));
            }
        };
        placements.push(Placement {
            set_id: rp.set_id,
            piece_id: rp.piece_id,
            shape,
        });
    }
    Ok(Solution { placements })
}

#[inline]
fn write_coord<W: Write>(w: &mut W, val: f64) -> std::io::Result<()> {
    let clean = if val == 0.0 { 0.0 } else { val };
    write!(w, "{clean:.10}")
}

fn write_json_escaped_str<W: Write>(w: &mut W, s: &str) -> std::io::Result<()> {
    serde_json::to_writer(&mut *w, s)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Writes solution JSON with fixed 10-decimal-place coordinates (never scientific notation)
/// via buffered I/O so even 25 MB layouts serialize in < 0.3s.
pub fn write_solution_to_writer<W: Write>(mut w: W, sol: &Solution) -> std::io::Result<()> {
    if sol.placements.is_empty() {
        return w.write_all(b"{\"placements\": []}\n");
    }
    w.write_all(b"{\"placements\": [\n")?;
    let last_idx = sol.placements.len() - 1;
    for (idx, p) in sol.placements.iter().enumerate() {
        write!(w, "  {{\"set_id\": {}, \"piece_id\": ", p.set_id)?;
        write_json_escaped_str(&mut w, &p.piece_id)?;
        match &p.shape {
            PlacedShape::Polygon { vertices } => {
                w.write_all(b", \"vertices\": [")?;
                for (vi, v) in vertices.iter().enumerate() {
                    if vi > 0 {
                        w.write_all(b",")?;
                    }
                    w.write_all(b"[")?;
                    write_coord(&mut w, v.x)?;
                    w.write_all(b",")?;
                    write_coord(&mut w, v.y)?;
                    w.write_all(b"]")?;
                }
                w.write_all(b"]}")?;
            }
            PlacedShape::Circle { center } => {
                w.write_all(b", \"center\": [")?;
                write_coord(&mut w, center.x)?;
                w.write_all(b", ")?;
                write_coord(&mut w, center.y)?;
                w.write_all(b"]}")?;
            }
        }
        if idx < last_idx {
            w.write_all(b",\n")?;
        } else {
            w.write_all(b"\n")?;
        }
    }
    w.write_all(b"]}\n")
}

fn temp_path_for(path: &Path) -> std::path::PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".tmp");
    std::path::PathBuf::from(os)
}

fn write_solution_direct(path: &Path, sol: &Solution) -> Result<(), String> {
    let file =
        File::create(path).map_err(|e| format!("failed to create {}: {e}", path.display()))?;
    let cap = if sol.placements.len() > 50_000 {
        1024 * 1024
    } else {
        256 * 1024
    };
    let mut buf = BufWriter::with_capacity(cap, file);
    write_solution_to_writer(&mut buf, sol)
        .and_then(|()| buf.flush())
        .map_err(|e| format!("failed to write {}: {e}", path.display()))
}

fn write_solution_with_renamer<F>(path: &Path, sol: &Solution, renamer: F) -> Result<(), String>
where
    F: FnOnce(&Path, &Path) -> std::io::Result<()>,
{
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
        }
    }
    let tmp = temp_path_for(path);
    if write_solution_direct(&tmp, sol).is_ok() && renamer(&tmp, path).is_ok() {
        return Ok(());
    }
    let res = write_solution_direct(path, sol);
    let _ = fs::remove_file(&tmp);
    res
}

pub fn write_solution(path: &Path, sol: &Solution) -> Result<(), String> {
    write_solution_with_renamer(path, sol, |from, to| fs::rename(from, to))
}

pub fn solution_to_string(sol: &Solution) -> String {
    let mut buf = Vec::with_capacity(1024);
    write_solution_to_writer(&mut buf, sol).expect("writing to Vec cannot fail");
    String::from_utf8(buf).expect("JSON output is valid UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::RigidTransform;
    use std::path::PathBuf;
    use std::time::Instant;

    const SPEC_INPUT: &str = r#"{"L": 6000, "W": 1500, "pieces": [
      {"id": "R1", "quantity": 2, "vertices": [[0,0],[60,0],[60,80],[0,80]]},
      {"id": "C1", "quantity": 1, "radius": 50}]}"#;

    #[test]
    fn roundtrips_spec_r1_c1_examples_and_empty_n0() {
        let prob = read_problem_str(SPEC_INPUT).unwrap();
        assert_eq!(prob.length, 6000.0);
        assert_eq!(prob.width, 1500.0);
        assert_eq!(prob.pieces_per_set(), 3);

        let empty_json = solution_to_string(&Solution::empty());
        assert_eq!(empty_json.trim(), r#"{"placements": []}"#);
        assert_eq!(read_solution_str(&empty_json).unwrap().placements.len(), 0);

        // Build n = 1 example from problem statement:
        // R1 #1 identity; R1 #2 rotated 90 deg around centroid (30,40) placed at (140,30); C1 at (260,50)
        let r1 = &prob.pieces[0];
        let c1 = &prob.pieces[1];
        let p1 = Placement::from_transform_rounded(1, r1, RigidTransform::identity());
        let p2 = Placement::from_transform_rounded(
            1,
            r1,
            RigidTransform::around_pivot(
                std::f64::consts::FRAC_PI_2,
                Vec2::new(30.0, 40.0),
                Vec2::new(140.0, 30.0),
            ),
        );
        let p3 = Placement::from_transform_rounded(
            1,
            c1,
            RigidTransform::new(0.0, 260.0, 50.0),
        );

        let sol = Solution {
            placements: vec![p1, p2, p3],
        };
        let text = solution_to_string(&sol);
        assert!(!text.contains("e-") && !text.contains("e+") && !text.contains("E-") && !text.contains("E+"));

        let parsed = read_solution_str(&text).unwrap();
        assert_eq!(parsed.placements.len(), 3);
        if let PlacedShape::Polygon { vertices } = &parsed.placements[1].shape {
            let expected = [
                Vec2::new(180.0, 0.0),
                Vec2::new(180.0, 60.0),
                Vec2::new(100.0, 60.0),
                Vec2::new(100.0, 0.0),
            ];
            for (got, exp) in vertices.iter().zip(expected.iter()) {
                assert!(got.dist(*exp) < 1e-9, "got {got:?}, expected {exp:?}");
            }
        } else {
            panic!("expected polygon");
        }
    }

    #[test]
    fn formats_tiny_decimals_without_scientific_notation() {
        let sol = Solution {
            placements: vec![Placement {
                set_id: 1,
                piece_id: "C1".into(),
                shape: PlacedShape::Circle {
                    center: Vec2::new(1e-7, -0.0),
                },
            }],
        };
        let s = solution_to_string(&sol);
        assert!(s.contains("0.0000001000"), "unexpected output: {s}");
        assert!(s.contains("0.0000000000"), "unexpected output: {s}");
    }

    #[test]
    fn parses_all_1000_train_files_under_2_seconds() {
        let train_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("train");
        if !train_dir.exists() {
            return;
        }
        let start = Instant::now();
        let mut entries: Vec<_> = fs::read_dir(&train_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        entries.sort_by_key(|e| e.file_name());
        assert_eq!(entries.len(), 1000);

        for entry in &entries {
            let prob = read_problem(&entry.path()).unwrap();
            assert_eq!(prob.length, 6000.0);
            assert_eq!(prob.width, 1500.0);
            assert!(prob.pieces_per_set() >= 6);
        }
        let elapsed = start.elapsed();
        assert!(
            elapsed.as_secs_f64() < 2.0,
            "parsing 1000 train files took {:.3}s (> 2.0s)",
            elapsed.as_secs_f64()
        );
    }

    #[test]
    fn parses_all_stress_tests() {
        let stress_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("stress_tests");
        if !stress_dir.exists() {
            return;
        }
        let entries: Vec<_> = fs::read_dir(&stress_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        assert!(entries.len() >= 50, "expected >= 50 stress tests, got {}", entries.len());
        for entry in entries {
            read_problem(&entry.path()).unwrap();
        }
    }

    #[test]
    fn write_solution_is_atomic() {
        let dir = std::env::temp_dir().join(format!(
            "fabric_nest_atomic_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let out_path = dir.join("out.json");
        let tmp_path = temp_path_for(&out_path);

        // Pre-populate an older file at destination.
        fs::write(&out_path, b"{\"placements\": []}\n").unwrap();

        let sol = Solution {
            placements: vec![Placement {
                set_id: 1,
                piece_id: "C1".into(),
                shape: PlacedShape::Circle {
                    center: Vec2::new(25.0, 35.0),
                },
            }],
        };
        write_solution(&out_path, &sol).unwrap();
        assert!(!tmp_path.exists(), ".tmp file must be gone after atomic rename");
        let parsed = read_solution(&out_path).unwrap();
        assert_eq!(parsed.placements, sol.placements);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_solution_falls_back_when_rename_fails() {
        let dir = std::env::temp_dir().join(format!(
            "fabric_nest_fallback_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let out_path = dir.join("out.json");
        let tmp_path = temp_path_for(&out_path);

        let sol = Solution {
            placements: vec![Placement {
                set_id: 1,
                piece_id: "C1".into(),
                shape: PlacedShape::Circle {
                    center: Vec2::new(42.0, 64.0),
                },
            }],
        };
        write_solution_with_renamer(&out_path, &sol, |_from, _to| {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "simulated Windows rename lock",
            ))
        })
        .unwrap();

        assert!(!tmp_path.exists(), ".tmp file must be cleaned up after fallback");
        let parsed = read_solution(&out_path).unwrap();
        assert_eq!(parsed.placements, sol.placements);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates_defect_zones_angles_and_detects_self_intersection() {
        // 1. Defect zone with < 3 vertices must error instead of being silently dropped
        let bad_dz = r#"{"L": 500, "W": 300, "defect_zones": [[[10, 10], [20, 20]]], "pieces": [
            {"id": "R", "quantity": 1, "vertices": [[0,0],[50,0],[50,40],[0,40]]}
        ]}"#;
        let err = read_problem_str(bad_dz).unwrap_err();
        assert!(err.contains("defect_zones[0]"), "unexpected err: {err}");

        // 2. Non-finite allowed_angles_deg rejected
        assert!(parse_allowed_angles(vec![0.0, f64::NAN], "problem").is_err());
        assert!(parse_allowed_angles(vec![f64::INFINITY], "piece P").is_err());

        // 3. Self-intersecting bowtie detected, simple concave L not flagged
        let bowtie = [
            Vec2::new(0.0, 0.0),
            Vec2::new(80.0, 80.0),
            Vec2::new(80.0, 0.0),
            Vec2::new(0.0, 80.0),
        ];
        assert!(polygon_self_intersects(&bowtie));
        let l_shape = [
            Vec2::new(0.0, 0.0),
            Vec2::new(80.0, 0.0),
            Vec2::new(80.0, 30.0),
            Vec2::new(30.0, 30.0),
            Vec2::new(30.0, 80.0),
            Vec2::new(0.0, 80.0),
        ];
        assert!(!polygon_self_intersects(&l_shape));

        // 4. Near-zero-area and bowtie polygons warn but still parse for compatibility
        let compat = r#"{"L": 500, "W": 300, "pieces": [
            {"id": "BOW", "quantity": 1, "vertices": [[0,0],[80,80],[80,0],[0,80]]},
            {"id": "TINY", "quantity": 1, "vertices": [[0,0],[10,0],[5,0.00000001]]}
        ]}"#;
        assert!(read_problem_str(compat).is_ok());
    }
}
