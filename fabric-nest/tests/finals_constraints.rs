use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use fabric_nest::geom::Vec2;
use fabric_nest::io::{read_problem_str, read_solution_str};
use fabric_nest::model::{
    Constraints, ObjectiveMode, PlacedShape, PieceSpec, Problem, RotationPolicy, Shape,
};
use fabric_nest::solver::{solve_problem, SolveConfig};
use fabric_nest::verifier::verify_solution;

fn fast_cfg(secs: f64) -> SolveConfig {
    SolveConfig {
        time_limit_secs: secs,
        seed: 2026_1215,
        early_stop: false,
        cancel: None,
        run_epoch: 0,
    }
}

fn sample_garment_kit(length: f64, width: f64, constraints: Constraints) -> Problem {
    Problem {
        length,
        width,
        pieces: vec![
            PieceSpec {
                id: "BODICE_L".into(),
                quantity: 1,
                shape: Shape::Polygon {
                    vertices: vec![
                        Vec2::new(0.0, 0.0),
                        Vec2::new(220.0, 0.0),
                        Vec2::new(220.0, 65.0),
                        Vec2::new(85.0, 65.0),
                        Vec2::new(85.0, 160.0),
                        Vec2::new(0.0, 160.0),
                    ],
                },
            },
            PieceSpec {
                id: "POCKET".into(),
                quantity: 2,
                shape: Shape::Polygon {
                    vertices: vec![
                        Vec2::new(0.0, 0.0),
                        Vec2::new(90.0, 0.0),
                        Vec2::new(90.0, 70.0),
                        Vec2::new(0.0, 70.0),
                    ],
                },
            },
            PieceSpec {
                id: "BUTTON".into(),
                quantity: 2,
                shape: Shape::Circle { radius: 22.0 },
            },
        ],
        constraints,
    }
}

#[test]
fn finals_01_three_interior_defect_zones_strictly_avoided() {
    let mut c = Constraints::default();
    c.defect_zones = vec![
        vec![
            Vec2::new(180.0, 120.0),
            Vec2::new(340.0, 120.0),
            Vec2::new(340.0, 280.0),
            Vec2::new(180.0, 280.0),
        ],
        vec![
            Vec2::new(520.0, 0.0),
            Vec2::new(660.0, 0.0),
            Vec2::new(660.0, 190.0),
            Vec2::new(520.0, 190.0),
        ],
        vec![
            Vec2::new(820.0, 220.0),
            Vec2::new(960.0, 220.0),
            Vec2::new(900.0, 390.0),
        ],
    ];
    let prob = sample_garment_kit(1200.0, 420.0, c);
    let out = solve_problem(&prob, &fast_cfg(1.8));
    let rep = verify_solution(&prob, &out.solution);
    assert!(rep.valid, "errs={:?}", rep.errors);
    assert!(out.n >= out.n_stage1);
    assert!(rep.n >= 5, "expected >= 5 sets around 3 defects, got {}", rep.n);
}

#[test]
fn finals_02_full_height_wall_defect_splits_sheet_cleanly() {
    let mut c = Constraints::default();
    // Vertical defect barrier cutting middle of sheet [450..530] x [0..400]
    c.defect_zones = vec![vec![
        Vec2::new(450.0, 0.0),
        Vec2::new(530.0, 0.0),
        Vec2::new(530.0, 400.0),
        Vec2::new(450.0, 400.0),
    ]];
    let prob = sample_garment_kit(1100.0, 400.0, c);
    let out = solve_problem(&prob, &fast_cfg(1.5));
    let rep = verify_solution(&prob, &out.solution);
    assert!(rep.valid, "errs={:?}", rep.errors);
    assert!(out.n >= out.n_stage1);
    assert!(rep.n >= 4, "expected sets packed on both sides of defect wall, got {}", rep.n);
}

#[test]
fn finals_03_verifier_catches_defect_zone_gap_violation() {
    let mut c = Constraints::default();
    c.defect_zones = vec![vec![
        Vec2::new(100.0, 0.0),
        Vec2::new(200.0, 0.0),
        Vec2::new(200.0, 200.0),
        Vec2::new(100.0, 200.0),
    ]];
    let prob = Problem {
        length: 500.0,
        width: 300.0,
        pieces: vec![PieceSpec {
            id: "C".into(),
            quantity: 1,
            shape: Shape::Circle { radius: 20.0 },
        }],
        constraints: c,
    };
    let bad_sol = read_solution_str(
        r#"{"placements":[{"set_id":1,"piece_id":"C","center":[220.5, 100.0]}]}"#,
    )
    .unwrap();
    assert!(!verify_solution(&prob, &bad_sol).valid);
}

#[test]
fn finals_04_global_grainline_0_180_only_enforced_and_solved() {
    let mut c = Constraints::default();
    c.rotation = RotationPolicy::AllowedAnglesRad(vec![0.0, PI]);
    let prob = sample_garment_kit(1000.0, 400.0, c);
    let out = solve_problem(&prob, &fast_cfg(1.5));
    let rep = verify_solution(&prob, &out.solution);
    assert!(rep.valid, "grainline errs={:?}", rep.errors);
    assert!(out.n >= out.n_stage1);
    assert!(rep.n >= 4);
}

#[test]
fn finals_05_verifier_rejects_unauthorized_grainline_rotation() {
    let mut prob = read_problem_str(
        r#"{"L": 500, "W": 300, "allowed_angles_deg": [0, 180], "pieces": [
            {"id": "R", "quantity": 1, "vertices": [[0,0],[80,0],[80,40],[0,40]]}
        ]}"#,
    )
    .unwrap();
    // Rotated 90 deg (`40 x 80`) violates `[0, 180]` deg policy!
    let bad_90 = read_solution_str(
        r#"{"placements":[{"set_id":1,"piece_id":"R","vertices":[[100,10],[100,90],[60,90],[60,10]]}]}"#,
    )
    .unwrap();
    assert!(!verify_solution(&prob, &bad_90).valid);
    prob.constraints.rotation = RotationPolicy::AllowedAnglesRad(vec![0.0, FRAC_PI_2, PI]);
    assert!(verify_solution(&prob, &bad_90).valid);
}

#[test]
fn finals_06_per_piece_grainline_locks_bodice_while_rotating_accessories() {
    let mut c = Constraints::default();
    c.piece_rotations = vec![
        Some(RotationPolicy::AllowedAnglesRad(vec![0.0, PI])),
        None,
        None,
    ];
    let prob = sample_garment_kit(1000.0, 400.0, c);
    let out = solve_problem(&prob, &fast_cfg(1.5));
    let rep = verify_solution(&prob, &out.solution);
    assert!(rep.valid, "per-piece grainline errs={:?}", rep.errors);
    assert!(out.n >= out.n_stage1);
    assert!(rep.n >= 4);
}

#[test]
fn finals_07_json_parses_optional_finals_fields_cleanly() {
    let prob = read_problem_str(
        r#"{
            "L": 800, "W": 350,
            "gap": 2.5,
            "allow_flip": false,
            "defect_zones": [[[350, 100], [420, 100], [420, 200], [350, 200]]],
            "objective": {"type": "max_complete_sets"},
            "pieces": [
                {"id": "MAIN", "quantity": 1, "allowed_angles_deg": [0, 180], "vertices": [[0,0],[120,0],[120,80],[0,80]]},
                {"id": "SUB", "quantity": 2, "vertices": [[0,0],[60,0],[60,35],[0,35]]}
            ]
        }"#,
    )
    .unwrap();
    assert!((prob.constraints.gap - 2.5).abs() < 1e-9);
    assert!(!prob.constraints.allow_flip);
    assert_eq!(prob.constraints.defect_zones.len(), 1);
    assert_eq!(prob.constraints.piece_rotations.len(), 2);
    assert_eq!(prob.constraints.objective, ObjectiveMode::MaxCompleteSets);
    let out = solve_problem(&prob, &fast_cfg(1.5));
    let rep = verify_solution(&prob, &out.solution);
    assert!(rep.valid && rep.n >= 5, "n={} errs={:?}", rep.n, rep.errors);
    assert!(out.n >= out.n_stage1);

    let min_len_prob = read_problem_str(
        r#"{"L": 800, "W": 350, "objective": {"type": "min_strip_length", "fixed_n": 3},
            "pieces": [{"id": "R", "quantity": 1, "vertices": [[0,0],[80,0],[80,50],[0,50]]}]}"#,
    )
    .unwrap();
    assert_eq!(
        min_len_prob.constraints.objective,
        ObjectiveMode::MinStripLength { fixed_n: 3 }
    );

    let weighted_prob = read_problem_str(
        r#"{"L": 800, "W": 350, "objective": {"type": "max_weighted_bundles", "set_weights": [1.0, 2.5]},
            "pieces": [{"id": "R", "quantity": 1, "vertices": [[0,0],[80,0],[80,50],[0,50]]}]}"#,
    )
    .unwrap();
    assert_eq!(
        weighted_prob.constraints.objective,
        ObjectiveMode::MaxWeightedBundles {
            set_weights: vec![1.0, 2.5]
        }
    );

    // Unknown objective type or missing required parameters must return clear errors
    assert!(read_problem_str(
        r#"{"L": 800, "W": 350, "objective": {"type": "bogus_mode"},
            "pieces": [{"id": "R", "quantity": 1, "vertices": [[0,0],[80,0],[80,50],[0,50]]}]}"#,
    )
    .is_err());
    assert!(read_problem_str(
        r#"{"L": 800, "W": 350, "objective": {"type": "min_strip_length"},
            "pieces": [{"id": "R", "quantity": 1, "vertices": [[0,0],[80,0],[80,50],[0,50]]}]}"#,
    )
    .is_err());
    assert!(read_problem_str(
        r#"{"L": 800, "W": 350, "objective": {"type": "max_weighted_bundles", "set_weights": []},
            "pieces": [{"id": "R", "quantity": 1, "vertices": [[0,0],[80,0],[80,50],[0,50]]}]}"#,
    )
    .is_err());
}

#[test]
fn finals_08_qualifiers_default_strictly_forbids_mirror_flip() {
    let prob = read_problem_str(
        r#"{"L": 600, "W": 300, "pieces": [
            {"id": "CHIRAL_L", "quantity": 1, "vertices": [[0,0],[90,0],[90,25],[30,25],[30,110],[0,110]]}
        ]}"#,
    )
    .unwrap();
    assert!(!prob.constraints.allow_flip, "allow_flip MUST default to false");
    let flipped = read_solution_str(
        r#"{"placements":[{"set_id":1,"piece_id":"CHIRAL_L","vertices":[[200,0],[110,0],[110,25],[170,25],[170,110],[200,110]]}]}"#,
    )
    .unwrap();
    assert!(!verify_solution(&prob, &flipped).valid);
}

#[test]
fn finals_09_opt_in_allow_flip_accepts_reflected_chiral_piece_in_verifier() {
    let mut prob = read_problem_str(
        r#"{"L": 600, "W": 300, "allow_flip": true, "pieces": [
            {"id": "CHIRAL_L", "quantity": 1, "vertices": [[0,0],[90,0],[90,25],[30,25],[30,110],[0,110]]}
        ]}"#,
    )
    .unwrap();
    assert!(prob.constraints.allow_flip);
    let flipped = read_solution_str(
        r#"{"placements":[{"set_id":1,"piece_id":"CHIRAL_L","vertices":[[200,0],[110,0],[110,25],[170,25],[170,110],[200,110]]}]}"#,
    )
    .unwrap();
    let rep = verify_solution(&prob, &flipped);
    assert!(rep.valid, "allow_flip=true should accept reflection: {:?}", rep.errors);
    prob.constraints.allow_flip = false;
    assert!(!verify_solution(&prob, &flipped).valid);
}

#[test]
fn finals_10_large_kerf_gap_3mm_solved_and_verified() {
    let mut c = Constraints::default();
    c.gap = 3.0;
    let prob = sample_garment_kit(1100.0, 420.0, c);
    let out = solve_problem(&prob, &fast_cfg(1.6));
    let rep = verify_solution(&prob, &out.solution);
    assert!(rep.valid, "gap=3mm errs={:?}", rep.errors);
    assert!(out.n >= out.n_stage1);
    assert!(rep.n >= 5, "expected >= 5 sets at 3mm gap, got {}", rep.n);
}

#[test]
fn finals_11_extra_wide_kerf_gap_5mm_solved_and_verified() {
    let mut c = Constraints::default();
    c.gap = 5.0;
    let prob = sample_garment_kit(1100.0, 420.0, c);
    let out = solve_problem(&prob, &fast_cfg(1.6));
    let rep = verify_solution(&prob, &out.solution);
    assert!(rep.valid, "gap=5mm errs={:?}", rep.errors);
    assert!(out.n >= out.n_stage1);
    assert!(rep.n >= 4, "expected >= 4 sets at 5mm gap, got {}", rep.n);
}

#[test]
fn finals_12_tight_kerf_gap_0_2mm_solved_and_verified() {
    let mut c = Constraints::default();
    c.gap = 0.2;
    let prob = sample_garment_kit(900.0, 380.0, c);
    let out = solve_problem(&prob, &fast_cfg(1.5));
    let rep = verify_solution(&prob, &out.solution);
    assert!(rep.valid, "gap=0.2mm errs={:?}", rep.errors);
    assert!(out.n >= out.n_stage1);
    assert!(rep.n >= 5);
}

#[test]
fn finals_13_min_strip_length_objective_compresses_fixed_n_tightly() {
    let mut c = Constraints::default();
    c.objective = ObjectiveMode::MinStripLength { fixed_n: 4 };
    let prob = sample_garment_kit(2000.0, 400.0, c);
    let out = solve_problem(&prob, &fast_cfg(1.8));
    let rep = verify_solution(&prob, &out.solution);
    assert!(rep.valid && rep.n == 4, "errs={:?}", rep.errors);
    assert!(out.n >= out.n_stage1);

    let used_max_x = out
        .solution
        .placements
        .iter()
        .map(|pl| match &pl.shape {
            PlacedShape::Polygon { vertices } => {
                vertices.iter().map(|v| v.x).fold(0.0f64, f64::max)
            }
            PlacedShape::Circle { center } => center.x + 22.0,
        })
        .fold(0.0f64, f64::max);
    assert!(
        used_max_x < 780.0,
        "expected MinStripLength for 4 sets to compress < 780 mm on 2000 mm sheet, got {used_max_x:.1}"
    );
}

#[test]
fn finals_14_weighted_bundles_objective_solves_validly() {
    let mut c = Constraints::default();
    c.objective = ObjectiveMode::MaxWeightedBundles {
        set_weights: vec![1.0, 1.5, 2.0],
    };
    let prob = sample_garment_kit(1000.0, 400.0, c);
    let out = solve_problem(&prob, &fast_cfg(1.5));
    let rep = verify_solution(&prob, &out.solution);
    assert!(rep.valid && rep.n >= 5, "errs={:?}", rep.errors);
    assert!(out.n >= out.n_stage1);
}

#[test]
fn finals_15_cooperative_cancellation_stops_cleanly_within_budget() {
    let cancel = Arc::new(AtomicBool::new(true));
    let cfg = SolveConfig {
        time_limit_secs: 30.0,
        seed: 42,
        early_stop: false,
        cancel: Some(cancel),
        run_epoch: 0,
    };
    let prob = sample_garment_kit(2000.0, 600.0, Constraints::default());
    let t0 = std::time::Instant::now();
    let out = solve_problem(&prob, &cfg);
    assert!(
        t0.elapsed().as_millis() < 400,
        "pre-cancelled run must return almost immediately"
    );
    assert!(verify_solution(&prob, &out.solution).valid);
    assert!(out.n >= out.n_stage1);
}
