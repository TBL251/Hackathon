use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fabric_nest::io::{read_problem, read_solution, write_solution};
use fabric_nest::model::{Problem, Solution};
use fabric_nest::solver::{
    begin_run_epoch, solve_problem, take_best_snapshot_for, try_take_best_snapshot_for,
    SolveConfig, SolveOutcome,
};
use fabric_nest::verifier::verify_solution;
use fabric_nest::DEFAULT_TIME_LIMIT_SECS;

#[derive(Debug, PartialEq)]
enum Mode {
    SingleFile { input: PathBuf, output: PathBuf },
    Directory { in_dir: PathBuf, out_dir: PathBuf },
}

#[derive(Debug, PartialEq)]
struct CliArgs {
    mode: Mode,
    time_limit: f64,
    threads: Option<usize>,
    verify_only: bool,
    seed: Option<u64>,
    early_stop: bool,
}

const HELP_TEXT: &str = "\
fabric-nest — Offline 2D fabric cutting layout solver

USAGE:
    fabric-nest [OPTIONS] <input.json> <output.json>
    fabric-nest [OPTIONS] --dir <in_dir> <out_dir>

OPTIONS:
    --dir <in_dir> <out_dir>    Process all .json files in a directory
    --time-limit <seconds>      Soft time limit per test in seconds [default: 105]
    --threads <N>               Number of worker threads [default: all logical cores]
    --verify-only               Verify existing output JSON against input JSON
    --seed <u64>                Fixed RNG seed for reproducible runs
    --early-stop                Stop Stage 2 on stagnation (V7-V10 behaviour) instead of using the full budget
    -h, --help                  Print this help message
    -V, --version               Print version
";

fn parse_args<I>(args: I) -> Result<Option<CliArgs>, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter().skip(1);
    let mut positionals: Vec<String> = Vec::new();
    let mut dir_mode: Option<(PathBuf, PathBuf)> = None;
    let mut time_limit = DEFAULT_TIME_LIMIT_SECS;
    let mut threads: Option<usize> = None;
    let mut verify_only = false;
    let mut seed: Option<u64> = None;
    let mut early_stop = false;

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP_TEXT}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("fabric-nest {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--dir" => {
                let in_dir = iter
                    .next()
                    .ok_or_else(|| "--dir requires <in_dir> <out_dir>".to_string())?;
                let out_dir = iter
                    .next()
                    .ok_or_else(|| "--dir requires <in_dir> <out_dir>".to_string())?;
                dir_mode = Some((PathBuf::from(in_dir), PathBuf::from(out_dir)));
            }
            "--time-limit" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--time-limit requires a number".to_string())?;
                let parsed: f64 = val
                    .parse()
                    .map_err(|_| format!("invalid --time-limit value: {val}"))?;
                if !parsed.is_finite() || parsed <= 0.0 {
                    return Err(format!("--time-limit must be positive: {val}"));
                }
                time_limit = parsed;
            }
            "--threads" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--threads requires a positive integer".to_string())?;
                let parsed: usize = val
                    .parse()
                    .map_err(|_| format!("invalid --threads value: {val}"))?;
                if parsed == 0 {
                    return Err("--threads must be >= 1".to_string());
                }
                threads = Some(parsed);
            }
            "--verify-only" => {
                verify_only = true;
            }
            "--early-stop" => {
                early_stop = true;
            }
            "--seed" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--seed requires a u64 integer".to_string())?;
                let parsed: u64 = val
                    .parse()
                    .map_err(|_| format!("invalid --seed value: {val}"))?;
                seed = Some(parsed);
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option: {other}"));
            }
            pos => positionals.push(pos.to_string()),
        }
    }

    let mode = match (dir_mode, positionals.len()) {
        (Some((in_dir, out_dir)), 0) => Mode::Directory { in_dir, out_dir },
        (Some(_), _) => {
            return Err("cannot combine --dir with positional <input.json> <output.json>".into())
        }
        (None, 2) => Mode::SingleFile {
            input: PathBuf::from(&positionals[0]),
            output: PathBuf::from(&positionals[1]),
        },
        (None, _) => {
            return Err(
                "expected <input.json> <output.json> or --dir <in_dir> <out_dir> (use --help)"
                    .into(),
            )
        }
    };

    Ok(Some(CliArgs {
        mode,
        time_limit,
        threads,
        verify_only,
        seed,
        early_stop,
    }))
}

fn main() -> ExitCode {
    let cli = match parse_args(env::args()) {
        Ok(Some(cli)) => cli,
        Ok(None) => return ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::from(2);
        }
    };

    if cli.verify_only {
        let mut pool_builder = rayon::ThreadPoolBuilder::new().stack_size(16 << 20);
        if let Some(n) = cli.threads {
            pool_builder = pool_builder.num_threads(n);
        }
        if let Err(err) = pool_builder.build_global() {
            eprintln!("error: failed to configure thread pool: {err}");
            return ExitCode::FAILURE;
        }
        return run_verify_mode(&cli.mode);
    }

    if matches!(cli.mode, Mode::SingleFile { .. }) {
        let mut pool_builder = rayon::ThreadPoolBuilder::new().stack_size(16 << 20);
        if let Some(n) = cli.threads {
            pool_builder = pool_builder.num_threads(n);
        }
        if let Err(err) = pool_builder.build_global() {
            eprintln!("error: failed to configure thread pool: {err}");
            return ExitCode::FAILURE;
        }
    }

    let cfg = SolveConfig {
        time_limit_secs: cli.time_limit,
        seed: cli.seed.unwrap_or(2026_1211),
        early_stop: cli.early_stop,
        cancel: None,
        run_epoch: 0,
    };
    run_solve_mode(&cli, &cfg)
}

fn reconcile_with_snapshot(prob: &Problem, epoch: u64, o: SolveOutcome) -> (Solution, String) {
    if let Some((snap_n, snap_sol)) = take_best_snapshot_for(epoch) {
        if snap_n > o.n {
            let rep = verify_solution(prob, &snap_sol);
            if rep.valid && rep.n > o.n {
                eprintln!(
                    "warning: solver returned n={} < verified snapshot n={}; writing snapshot",
                    o.n, rep.n
                );
                let stats = format!(
                    "n={} (s1={}, ub={}) | WA={:.2} | util={:.4} | time={:.2}s",
                    rep.n,
                    o.n_stage1,
                    o.n_max_strict,
                    rep.waste_area,
                    rep.utilization,
                    o.elapsed_secs
                );
                return (snap_sol, stats);
            }
        }
    }
    let stats = format!(
        "n={} (s1={}, ub={}) | WA={:.2} | util={:.4} | time={:.2}s",
        o.n, o.n_stage1, o.n_max_strict, o.waste_area, o.utilization, o.elapsed_secs
    );
    (o.solution, stats)
}

fn solve_one(input: &Path, output: &Path, cfg: &SolveConfig) -> bool {
    let prob = match read_problem(input) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error reading {}: {e}", input.display());
            return false;
        }
    };
    // Anytime watchdog with cooperative cancellation & epoch isolation:
    // If the solver overruns `soft + 5 s` or panics, we signal `cancel`, reap the thread cleanly
    // so `--dir` mode never leaks background CPU threads, and write the epoch-verified best snapshot.
    let soft = if cfg.time_limit_secs > 109.0 && cfg.time_limit_secs <= 120.5 {
        109.0
    } else {
        cfg.time_limit_secs
    };
    let hard = std::time::Duration::from_secs_f64(soft.max(0.2) + 5.0);
    let t0 = std::time::Instant::now();
    let epoch = begin_run_epoch();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel();
    let prob_t = prob.clone();
    let mut cfg_t = cfg.clone();
    cfg_t.cancel = Some(cancel.clone());
    cfg_t.run_epoch = epoch;

    // Release builds use `panic = "abort"`: the hook still runs first and writes the epoch-matched snapshot.
    let out_hook = output.to_path_buf();
    std::panic::set_hook(Box::new(move |info| {
        let (n, sol) = try_take_best_snapshot_for(epoch).unwrap_or((0, Solution::empty()));
        eprintln!("error: solver panic ({info}); writing best verified snapshot (n={n})");
        let _ = write_solution(&out_hook, &sol);
    }));
    // 64 MiB stack: the solver previously ran on the main thread (8 MiB on Linux); spawned threads get 2 MiB.
    let spawned = std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        let _ = tx.send(solve_problem(&prob_t, &cfg_t));
    });
    let handle = match spawned {
        Ok(h) => h,
        Err(e) => {
            eprintln!("error: cannot start solver thread: {e}");
            return false;
        }
    };
    let (solution, stats, t_reconcile_secs) = match rx.recv_timeout(hard) {
        Ok(o) => {
            let _ = handle.join();
            let tr = std::time::Instant::now();
            let (sol, st) = reconcile_with_snapshot(&prob, epoch, o);
            (sol, st, tr.elapsed().as_secs_f64())
        }
        Err(e) => {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            // Give cooperative cancellation up to 300 ms to exit cleanly before moving on in --dir mode
            if let Ok(o) = rx.recv_timeout(std::time::Duration::from_millis(300)) {
                let _ = handle.join();
                let tr = std::time::Instant::now();
                let (sol, st) = reconcile_with_snapshot(&prob, epoch, o);
                (sol, st, tr.elapsed().as_secs_f64())
            } else {
                let tr = std::time::Instant::now();
                let (n, sol) = take_best_snapshot_for(epoch).unwrap_or((0, Solution::empty()));
                let dt_r = tr.elapsed().as_secs_f64();
                let why = if matches!(e, std::sync::mpsc::RecvTimeoutError::Timeout) {
                    "overrun"
                } else {
                    "solver crashed"
                };
                eprintln!("warning: {why}; writing best verified snapshot (n={n})");
                (
                    sol,
                    format!("n={n} | watchdog ({why}) | time={:.2}s", t0.elapsed().as_secs_f64()),
                    dt_r,
                )
            }
        }
    };
    let tw = std::time::Instant::now();
    if let Err(e) = write_solution(output, &solution) {
        eprintln!("error writing {}: {e}", output.display());
        return false;
    }
    let t_write_secs = tw.elapsed().as_secs_f64();
    let total_elapsed = t0.elapsed();
    if total_elapsed > hard {
        eprintln!(
            "warning: post-solve overrun (elapsed={:.2}s > hard={:.2}s)",
            total_elapsed.as_secs_f64(),
            hard.as_secs_f64()
        );
    }
    if env::var_os("FABRIC_NEST_TRACE").is_some() {
        eprintln!(
            "[trace] post_solve cli pieces={} t_reconcile={:.3}s t_write={:.3}s total_elapsed={:.3}s",
            solution.placements.len(),
            t_reconcile_secs,
            t_write_secs,
            total_elapsed.as_secs_f64()
        );
    }
    println!("SOLVED {} -> {} | {stats}", input.display(), output.display());
    true
}

fn build_child_solve_args(cli: &CliArgs, input: &Path, output: &Path) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = Vec::with_capacity(10);
    args.push("--time-limit".into());
    args.push(cli.time_limit.to_string().into());
    if let Some(n) = cli.threads {
        args.push("--threads".into());
        args.push(n.to_string().into());
    }
    if let Some(s) = cli.seed {
        args.push("--seed".into());
        args.push(s.to_string().into());
    }
    if cli.early_stop {
        args.push("--early-stop".into());
    }
    args.push(input.as_os_str().to_os_string());
    args.push(output.as_os_str().to_os_string());
    args
}

fn spawn_child_solve(cli: &CliArgs, input: &Path, output: &Path) -> bool {
    let exe = match env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: cannot locate current executable: {e}");
            return false;
        }
    };
    let child_args = build_child_solve_args(cli, input, output);
    let mut child = match std::process::Command::new(&exe).args(&child_args).spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "error: failed to spawn child solver for {}: {e}",
                input.display()
            );
            return false;
        }
    };
    // The child has its own watchdog (soft + 5 s); this only guards against a child stuck past it.
    let limit = std::time::Duration::from_secs_f64((cli.time_limit + 15.0).max(20.0));
    match wait_with_timeout(&mut child, limit) {
        Some(st) if st.success() => true,
        Some(st) => {
            eprintln!(
                "error: child solver failed for {} (status: {st})",
                input.display()
            );
            false
        }
        None => {
            eprintln!(
                "error: child solver for {} exceeded {:.0}s; killed",
                input.display(),
                limit.as_secs_f64()
            );
            false
        }
    }
}

/// Waits for `child` up to `limit`; on timeout (or wait error) kills and reaps it and returns `None`.
fn wait_with_timeout(
    child: &mut std::process::Child,
    limit: std::time::Duration,
) -> Option<std::process::ExitStatus> {
    let t0 = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Some(st),
            Ok(None) if t0.elapsed() < limit => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

fn run_dir_solve_with<F>(in_dir: &Path, out_dir: &Path, mut runner: F) -> ExitCode
where
    F: FnMut(&Path, &Path) -> bool,
{
    let files = match collect_json_files(in_dir) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = fs::create_dir_all(out_dir) {
        eprintln!("error creating {}: {e}", out_dir.display());
        return ExitCode::FAILURE;
    }
    // Checked after create_dir_all so a not-yet-existing out_dir canonicalizes; same dir would overwrite inputs.
    if fs::canonicalize(in_dir).ok() == fs::canonicalize(out_dir).ok() {
        eprintln!(
            "error: output directory {} is the input directory; refusing to overwrite inputs",
            out_dir.display()
        );
        return ExitCode::FAILURE;
    }
    let mut ok_all = true;
    for in_path in files {
        let Some(fname) = in_path.file_name() else {
            eprintln!("error: invalid input file path {}", in_path.display());
            ok_all = false;
            continue;
        };
        let out_path = out_dir.join(fname);
        // Drop any stale output first so a child that dies without writing falls back to an empty solution.
        // (remove_file on a symlink removes only the link, never the input it points to.)
        if let Err(e) = fs::remove_file(&out_path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                eprintln!("error: cannot remove stale output {}: {e}", out_path.display());
                ok_all = false;
                continue;
            }
        }
        if !runner(&in_path, &out_path) {
            ok_all = false;
            if read_solution(&out_path).is_err() {
                if let Err(e) = write_solution(&out_path, &Solution::empty()) {
                    eprintln!(
                        "error: failed to write empty fallback for {}: {e}",
                        out_path.display()
                    );
                }
            }
        }
    }
    if ok_all {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Processes single file directly, or directory sequentially via isolated child processes.
fn run_solve_mode(cli: &CliArgs, cfg: &SolveConfig) -> ExitCode {
    match &cli.mode {
        Mode::SingleFile { input, output } => {
            if solve_one(input, output, cfg) {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Mode::Directory { in_dir, out_dir } => {
            run_dir_solve_with(in_dir, out_dir, |in_path, out_path| {
                spawn_child_solve(cli, in_path, out_path)
            })
        }
    }
}

fn collect_json_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries =
        fs::read_dir(dir).map_err(|e| format!("failed to read directory {}: {e}", dir.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    files.sort();
    Ok(files)
}

fn verify_one(input: &Path, output: &Path) -> bool {
    let prob = match read_problem(input) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("INVALID {}: {e}", input.display());
            return false;
        }
    };
    let sol = match read_solution(output) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("INVALID {}: {e}", output.display());
            return false;
        }
    };
    let rep = verify_solution(&prob, &sol);
    if rep.valid {
        println!(
            "VALID {} | n={} | WA={:.2} | util={:.4}",
            output.display(),
            rep.n,
            rep.waste_area,
            rep.utilization
        );
        true
    } else {
        eprintln!(
            "INVALID {} ({} errors): {}",
            output.display(),
            rep.errors.len(),
            rep.errors.first().map(|s| s.as_str()).unwrap_or("")
        );
        false
    }
}

fn run_verify_mode(mode: &Mode) -> ExitCode {
    match mode {
        Mode::SingleFile { input, output } => {
            if verify_one(input, output) {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Mode::Directory { in_dir, out_dir } => {
            let files = match collect_json_files(in_dir) {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let mut ok_all = true;
            for in_path in files {
                let Some(fname) = in_path.file_name() else {
                    eprintln!("error: invalid input file path {}", in_path.display());
                    ok_all = false;
                    continue;
                };
                let out_path = out_dir.join(fname);
                if !verify_one(&in_path, &out_path) {
                    ok_all = false;
                }
            }
            if ok_all {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn parses_single_file_with_flags() {
        let cli = parse_args(to_args(&[
            "fabric-nest",
            "--time-limit",
            "90",
            "--threads",
            "16",
            "--seed",
            "42",
            "--verify-only",
            "in.json",
            "out.json",
        ]))
        .unwrap()
        .unwrap();

        assert_eq!(
            cli,
            CliArgs {
                mode: Mode::SingleFile {
                    input: PathBuf::from("in.json"),
                    output: PathBuf::from("out.json"),
                },
                time_limit: 90.0,
                threads: Some(16),
                verify_only: true,
                seed: Some(42),
                early_stop: false,
            }
        );
    }

    #[test]
    fn parses_dir_mode() {
        let cli = parse_args(to_args(&["fabric-nest", "--dir", "train", "out"]))
            .unwrap()
            .unwrap();

        assert_eq!(
            cli,
            CliArgs {
                mode: Mode::Directory {
                    in_dir: PathBuf::from("train"),
                    out_dir: PathBuf::from("out"),
                },
                time_limit: DEFAULT_TIME_LIMIT_SECS,
                threads: None,
                verify_only: false,
                seed: None,
                early_stop: false,
            }
        );
    }

    #[test]
    fn rejects_invalid_combinations() {
        assert!(parse_args(to_args(&["fabric-nest"])).is_err());
        assert!(parse_args(to_args(&["fabric-nest", "--threads", "0", "a", "b"])).is_err());
        assert!(parse_args(to_args(&["fabric-nest", "--dir", "a", "b", "c"])).is_err());
    }

    #[test]
    fn reconcile_prefers_larger_verified_snapshot() {
        let prob = fabric_nest::io::read_problem_str(
            r#"{"L": 500, "W": 300, "pieces": [{"id": "C", "quantity": 1, "radius": 20}]}"#,
        )
        .unwrap();
        let snap_sol = fabric_nest::io::read_solution_str(
            r#"{"placements":[
                {"set_id":1,"piece_id":"C","center":[40,50]},
                {"set_id":2,"piece_id":"C","center":[100,50]}
            ]}"#,
        )
        .unwrap();
        let ep = begin_run_epoch();
        fabric_nest::solver::publish_best(2, &snap_sol);

        let weaker = SolveOutcome {
            solution: Solution::empty(),
            n: 0,
            n_stage1: 1,
            n_max_strict: 10,
            waste_area: prob.sheet_area(),
            utilization: 0.0,
            elapsed_secs: 0.1,
        };
        let (chosen, stats) = reconcile_with_snapshot(&prob, ep, weaker);
        assert_eq!(chosen.placements.len(), 2);
        assert!(stats.starts_with("n=2 "));
    }

    #[test]
    fn child_solve_args_forward_every_solve_flag() {
        // Guard against adding a new CLI option in HELP_TEXT without forwarding it in build_child_solve_args.
        let non_child_flags = [
            "--dir",
            "--verify-only",
            "-h",
            "--help",
            "-V",
            "--version",
        ];
        let forwarded_flags = ["--time-limit", "--threads", "--seed", "--early-stop"];
        for token in HELP_TEXT.split_whitespace() {
            let clean = token.trim_end_matches(',');
            if clean.starts_with('-') {
                assert!(
                    non_child_flags.contains(&clean) || forwarded_flags.contains(&clean),
                    "CLI option {clean} in HELP_TEXT is missing from build_child_solve_args forwarding list"
                );
            }
        }

        let parent = CliArgs {
            mode: Mode::Directory {
                in_dir: PathBuf::from("in_d"),
                out_dir: PathBuf::from("out_d"),
            },
            time_limit: 42.5,
            threads: Some(8),
            verify_only: false,
            seed: Some(777),
            early_stop: true,
        };
        let os_args = build_child_solve_args(&parent, Path::new("a.json"), Path::new("b.json"));
        let mut full = vec!["fabric-nest".to_string()];
        full.extend(os_args.into_iter().map(|s| s.to_string_lossy().into_owned()));
        let parsed = parse_args(full).unwrap().unwrap();
        assert_eq!(
            parsed,
            CliArgs {
                mode: Mode::SingleFile {
                    input: PathBuf::from("a.json"),
                    output: PathBuf::from("b.json"),
                },
                time_limit: 42.5,
                threads: Some(8),
                verify_only: false,
                seed: Some(777),
                early_stop: true,
            }
        );
    }

    #[test]
    fn dir_mode_isolates_failed_child_and_writes_empty_fallback() {
        let tmp = env::temp_dir().join(format!(
            "fabric_nest_dir_iso_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let in_dir = tmp.join("in");
        let out_dir = tmp.join("out");
        fs::create_dir_all(&in_dir).unwrap();

        let prob_json =
            r#"{"L": 500, "W": 300, "pieces": [{"id": "C", "quantity": 1, "radius": 20}]}"#;
        let ok_sol_json =
            r#"{"placements":[{"set_id":1,"piece_id":"C","center":[40,50]}]}"#;
        for name in ["f1.json", "f2.json", "f3.json"] {
            fs::write(in_dir.join(name), prob_json).unwrap();
        }
        // Stale valid output from an earlier run must not survive a child that dies without writing.
        fs::create_dir_all(&out_dir).unwrap();
        fs::write(out_dir.join("f2.json"), ok_sol_json).unwrap();

        let rc = run_dir_solve_with(&in_dir, &out_dir, |in_path, out_path| {
            if in_path.file_name().and_then(|s| s.to_str()) == Some("f2.json") {
                // Simulate aborted child process that produced no output file.
                return false;
            }
            fs::write(out_path, ok_sol_json).unwrap();
            true
        });
        assert_eq!(rc, ExitCode::FAILURE);

        let prob = fabric_nest::io::read_problem_str(prob_json).unwrap();
        let s1 = read_solution(&out_dir.join("f1.json")).unwrap();
        let s2 = read_solution(&out_dir.join("f2.json")).unwrap();
        let s3 = read_solution(&out_dir.join("f3.json")).unwrap();
        assert_eq!(verify_solution(&prob, &s1).n, 1);
        let r2 = verify_solution(&prob, &s2);
        assert!(r2.valid && r2.n == 0);
        assert_eq!(verify_solution(&prob, &s3).n, 1);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn dir_mode_refuses_output_dir_equal_to_input_dir() {
        let tmp = env::temp_dir().join(format!("fabric_nest_dir_same_{}", std::process::id()));
        let in_dir = tmp.join("in");
        fs::create_dir_all(&in_dir).unwrap();
        let prob_json =
            r#"{"L": 500, "W": 300, "pieces": [{"id": "C", "quantity": 1, "radius": 20}]}"#;
        fs::write(in_dir.join("f1.json"), prob_json).unwrap();

        // Same dir spelled differently (`in/.`) must still be caught.
        let rc = run_dir_solve_with(&in_dir, &in_dir.join("."), |_, _| {
            panic!("runner must not run when out_dir == in_dir")
        });
        assert_eq!(rc, ExitCode::FAILURE);
        assert_eq!(fs::read_to_string(in_dir.join("f1.json")).unwrap(), prob_json);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn wait_with_timeout_kills_overrunning_child() {
        let mut child = sleeper_cmd().spawn().unwrap();
        let t0 = std::time::Instant::now();
        assert!(wait_with_timeout(&mut child, std::time::Duration::from_millis(300)).is_none());
        assert!(t0.elapsed() < std::time::Duration::from_secs(3));
        assert!(child.try_wait().unwrap().is_some(), "child must be reaped after kill");
    }

    fn sleeper_cmd() -> std::process::Command {
        #[cfg(windows)]
        {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "ping -n 6 127.0.0.1 >NUL"]);
            c
        }
        #[cfg(not(windows))]
        {
            let mut c = std::process::Command::new("sleep");
            c.arg("5");
            c
        }
    }

    #[test]
    fn dir_mode_creates_missing_output_dir() {
        let tmp = env::temp_dir().join(format!("fabric_nest_dir_new_{}", std::process::id()));
        let in_dir = tmp.join("in");
        // Missing parent too: `--dir in new/out` must create both levels and still solve.
        let out_dir = tmp.join("new").join("out");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&in_dir).unwrap();
        let prob_json =
            r#"{"L": 500, "W": 300, "pieces": [{"id": "C", "quantity": 1, "radius": 20}]}"#;
        fs::write(in_dir.join("f1.json"), prob_json).unwrap();

        let rc = run_dir_solve_with(&in_dir, &out_dir, |_, out_path| {
            fs::write(out_path, r#"{"placements":[]}"#).unwrap();
            true
        });
        assert_eq!(rc, ExitCode::SUCCESS);
        assert!(out_dir.join("f1.json").is_file());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn dir_mode_timed_out_child_fails_with_empty_fallback() {
        let tmp = env::temp_dir().join(format!("fabric_nest_dir_to_{}", std::process::id()));
        let in_dir = tmp.join("in");
        let out_dir = tmp.join("out");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&in_dir).unwrap();
        let prob_json =
            r#"{"L": 500, "W": 300, "pieces": [{"id": "C", "quantity": 1, "radius": 20}]}"#;
        fs::write(in_dir.join("f1.json"), prob_json).unwrap();

        // Same wiring as spawn_child_solve: a child killed by wait_with_timeout counts as a failure.
        let rc = run_dir_solve_with(&in_dir, &out_dir, |_, _| {
            let mut child = sleeper_cmd().spawn().unwrap();
            wait_with_timeout(&mut child, std::time::Duration::from_millis(300))
                .is_some_and(|st| st.success())
        });
        assert_eq!(rc, ExitCode::FAILURE);
        let prob = fabric_nest::io::read_problem_str(prob_json).unwrap();
        let r = verify_solution(&prob, &read_solution(&out_dir.join("f1.json")).unwrap());
        assert!(r.valid && r.n == 0);

        let _ = fs::remove_dir_all(&tmp);
    }
}
