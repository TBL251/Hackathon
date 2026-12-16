use std::path::PathBuf;

use fabric_nest::io::{read_problem, read_problem_str};
use fabric_nest::solver::{solve_problem, SolveConfig};
use fabric_nest::verifier::verify_solution;

fn fuzz_cfg() -> SolveConfig {
    SolveConfig {
        time_limit_secs: 0.35,
        seed: 2026_1216,
        early_stop: true,
        cancel: None,
        run_epoch: 0,
    }
}

#[test]
fn degenerate_fuzz_inputs_never_panic_and_produce_valid_output() {
    let cases = [
        // 1. Consecutive duplicate vertices
        r#"{"L": 600, "W": 300, "pieces": [
            {"id": "DUP", "quantity": 2, "vertices": [[0,0],[0,0],[100,0],[100,0],[100,80],[0,80],[0,0]]}
        ]}"#,
        // 2. Three or more collinear vertices along edges + degenerate collinear triangle
        r#"{"L": 600, "W": 300, "pieces": [
            {"id": "COL_BOX", "quantity": 1, "vertices": [[0,0],[25,0],[50,0],[100,0],[100,60],[50,60],[0,60]]},
            {"id": "COL_LINE", "quantity": 1, "vertices": [[0,0],[50,0],[100,0]]}
        ]}"#,
        // 3. Triangle with near-zero area (~1e-9 mm^2: 0.5 * 100 * 2e-11 = 1e-9)
        r#"{"L": 600, "W": 300, "pieces": [
            {"id": "SLIVER", "quantity": 2, "vertices": [[0,0],[100,0],[50,0.00000000002]]}
        ]}"#,
        // 4. Micro-edge 0.05 mm step notch
        r#"{"L": 600, "W": 300, "pieces": [
            {"id": "MICRO005", "quantity": 2, "vertices": [[0,0],[80,0],[80,0.05],[80.05,0.05],[80.05,60],[0,60]]}
        ]}"#,
        // 5. Self-intersecting bowtie polygon
        r#"{"L": 600, "W": 300, "pieces": [
            {"id": "BOWTIE", "quantity": 1, "vertices": [[0,0],[90,90],[90,0],[0,90]]}
        ]}"#,
    ];

    for (idx, raw) in cases.iter().enumerate() {
        let prob = read_problem_str(raw).unwrap_or_else(|e| panic!("case #{idx} parse failed: {e}"));
        let out = solve_problem(&prob, &fuzz_cfg());
        let rep = verify_solution(&prob, &out.solution);
        assert!(rep.valid, "case #{idx} invalid output: {:?}", rep.errors);
    }

    // 6. Real stress_41 file (0.05 mm edges) if present in workspace
    let stress_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("stress_tests");
    if stress_dir.exists() {
        for entry in std::fs::read_dir(&stress_dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("stress_41") && name.ends_with(".json") {
                let prob = read_problem(&entry.path()).unwrap();
                let out = solve_problem(&prob, &fuzz_cfg());
                let rep = verify_solution(&prob, &out.solution);
                assert!(rep.valid, "{name} invalid output: {:?}", rep.errors);
            }
        }
    }
}
