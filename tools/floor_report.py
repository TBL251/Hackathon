#!/usr/bin/env python3
"""Subset selector, floor-80% classifier, and non-regression CI reporter for fabric-nest."""

import argparse
import csv
import glob
import json
import math
import os
import platform
import shutil
import statistics
import subprocess
import sys
from pathlib import Path

DIAG22 = {
    498, 768, 491, 274, 547, 290, 948, 659, 223, 791, 751, 968, 499,
    628, 890, 661, 239, 119, 904, 921, 52, 233,
}
STRAT25 = {
    0, 12, 20, 43, 52, 56, 100, 105, 134, 181, 194, 200, 216, 285,
    333, 341, 347, 500, 652, 702, 760, 848, 861, 939, 948,
}
HARD45_NAMES = {f"set_{i:06d}.json" for i in sorted(DIAG22 | STRAT25)}


def poly_area(verts) -> float:
    m = len(verts)
    return 0.5 * abs(
        sum(verts[i][0] * verts[(i + 1) % m][1] - verts[(i + 1) % m][0] * verts[i][1] for i in range(m))
    )


def compute_problem_meta(prob_path: Path) -> dict:
    d = json.loads(prob_path.read_text(encoding="utf-8"))
    length = int(d["L"])
    width = int(d["W"])
    lw = float(length * width)
    types = len(d["pieces"])
    pps = sum(int(p["quantity"]) for p in d["pieces"])
    set_area = sum(
        int(p["quantity"])
        * (math.pi * (float(p["radius"]) ** 2) if "radius" in p else poly_area(p["vertices"]))
        for p in d["pieces"]
    )
    if set_area > 0.0:
        n_min_80 = math.ceil(0.80 * lw / set_area - 1e-12)
        req_80 = (n_min_80 * set_area) / lw
    else:
        n_min_80 = 0
        req_80 = 0.0
    return {
        "L": length,
        "W": width,
        "types": types,
        "pieces_per_set": pps,
        "set_area": set_area,
        "n_min_80": n_min_80,
        "req_util_80": req_80,
    }


def load_baseline(path: Path) -> dict:
    if not path or not path.exists():
        return {}
    out = {}
    with path.open("r", encoding="utf-8") as fp:
        for r in csv.DictReader(fp):
            out[r["file"]] = {
                "L": int(r["L"]),
                "W": int(r["W"]),
                "types": int(r["types"]),
                "pieces_per_set": int(r["pieces_per_set"]),
                "set_area": float(r["set_area"]),
                "v6_n": int(r["v6_n"]),
                "v7_n": int(r["v7_n"]),
                "v9_n": int(r["v9_n"]) if r.get("v9_n", "") != "" else None,
                "ref_n": int(r["ref_n"]),
                "ref_util": float(r["ref_util"]),
                "n_min_80": int(r["n_min_80"]),
                "req_util_80": float(r["req_util_80"]),
            }
    return out


ORACLE_BASELINE = Path(__file__).resolve().parent / "oracle_baseline.csv"
STRAT120_STRATA = ["low75", "mid75_80", "mid80_85", "pcs650", "dense85"]


def select_strat120(oracle_path: Path, per_stratum: int = 24) -> list:
    """Deterministic stratified 120-test subset: 24 tests per stratum of `oracle_baseline.csv`.

    Inside each stratum tests are ordered by `(v10_n - v9_n, file)` and picked at evenly spaced ranks, so the
    subset always contains the worst V10 regressions, the ties, and the best V10 wins.
    """
    rows = list(csv.DictReader(oracle_path.open(newline="", encoding="utf-8")))
    names = []
    for s in STRAT120_STRATA:
        sub = sorted(
            (r for r in rows if r["strat"] == s),
            key=lambda r: (int(r["v10_n"]) - int(r["v9_n"]), r["file"]),
        )
        if len(sub) <= per_stratum:
            names += [r["file"] for r in sub]
            continue
        step = (len(sub) - 1) / (per_stratum - 1)
        idxs = sorted({round(i * step) for i in range(per_stratum)})
        names += [sub[i]["file"] for i in idxs]
    return sorted(names)


def select_subset(mode: str, baseline_path: Path, train_dir: Path, holdout_dir: Path, out_dir: Path):
    base = load_baseline(baseline_path)
    out_dir.mkdir(parents=True, exist_ok=True)
    for old in out_dir.glob("*.json"):
        old.unlink()

    chosen = []
    if mode == "holdout":
        chosen = sorted(holdout_dir.glob("*.json"))
    elif mode == "full":
        chosen = sorted(train_dir.glob("set_*.json"))
    elif mode in ("stress", "adversarial", "exam_edge"):
        # Robustness suites: tools/gen_stress_tests.py, gen_adversarial.py, gen_exam_edge_suite.py (sibling dirs of train/).
        chosen = sorted((train_dir.parent / f"{mode}_tests").glob("*.json"))
    elif mode == "hard45":
        chosen = [train_dir / fn for fn in sorted(HARD45_NAMES) if (train_dir / fn).exists()]
    elif mode == "below80":
        names = [fn for fn, b in sorted(base.items()) if b["ref_util"] < 0.80 - 1e-9]
        chosen = [train_dir / fn for fn in names if (train_dir / fn).exists()]
    elif mode == "hard100":
        selected_names = set(HARD45_NAMES)
        extra_cands = [
            (b["ref_util"], fn)
            for fn, b in base.items()
            if fn not in selected_names and b["ref_util"] < 0.80 - 1e-9 and b["req_util_80"] <= 0.885
        ]
        extra_cands.sort()
        for _, fn in extra_cands[: max(0, 100 - len(selected_names))]:
            selected_names.add(fn)
        chosen = [train_dir / fn for fn in sorted(selected_names) if (train_dir / fn).exists()]
    elif mode == "strat120":
        chosen = [train_dir / fn for fn in select_strat120(ORACLE_BASELINE) if (train_dir / fn).exists()]
    elif mode == "pcs650_arc":
        # plan_v13_5 M-A step 1: the 46 pcs650 files with long curved arcs (tools/layout_metrics.py arc rule).
        names = (Path(__file__).parent / "subset_pcs650_arc.txt").read_text(encoding="utf-8").split()
        chosen = [train_dir / fn for fn in names if (train_dir / fn).exists()]
    else:
        raise ValueError(f"unknown --select mode '{mode}'")

    if not chosen:
        raise RuntimeError(f"no input files found for subset '{mode}'")

    for src in chosen:
        shutil.copy2(src, out_dir / src.name)
    print(f"Selected {len(chosen)} files for subset '{mode}' -> {out_dir}")


def classify_floor(util: float, req_util_80: float, feas_cap: float) -> str:
    if util >= 0.80 - 1e-9:
        return "ok"
    if req_util_80 <= feas_cap + 1e-9:
        return "below_reachable"
    return "below_infeasible"


def detect_git_info(root: Path) -> tuple[str, str]:
    def _git(*cmd: str) -> str:
        try:
            r = subprocess.run(["git", *cmd], cwd=root, capture_output=True, text=True, timeout=3)
            return r.stdout.strip() if r.returncode == 0 else ""
        except Exception:
            return ""

    commit = _git("rev-parse", "--short", "HEAD") or "unknown"
    branch = _git("rev-parse", "--abbrev-ref", "HEAD") or "detached"
    return branch, commit


def run_report(args) -> int:
    base = load_baseline(args.baseline)
    csv_files = sorted(glob.glob(args.csv_glob))
    if not csv_files:
        print(f"ERROR: no CSV files matched '{args.csv_glob}'", file=sys.stderr)
        return 1

    raw_rows = {}
    for p in csv_files:
        with open(p, "r", encoding="utf-8") as fp:
            for r in csv.DictReader(fp):
                raw_rows[r["file"]] = r

    if not raw_rows:
        print("ERROR: empty benchmark CSV results", file=sys.stderr)
        return 1

    records = []
    invalid_files = []
    overtime_files = []

    for fn in sorted(raw_rows.keys()):
        r = raw_rows[fn]
        valid = str(r["valid"]).lower() == "true"
        n = int(r["n"])
        wa = float(r["waste_area"])
        util = float(r["utilization"])
        elapsed = float(r["elapsed_sec"])
        if not valid:
            invalid_files.append(fn)
        if elapsed >= args.hard_time_cap:
            overtime_files.append((fn, elapsed))

        meta = base.get(fn)
        if meta is None and args.input_dir is not None:
            cand_p = args.input_dir / fn
            if cand_p.exists():
                meta = compute_problem_meta(cand_p)

        req_80 = meta["req_util_80"] if meta else 0.80
        n_min_80 = meta["n_min_80"] if meta else 0
        status = classify_floor(util, req_80, args.feas_cap)
        records.append({
            "file": fn,
            "valid": valid,
            "n": n,
            "wa": wa,
            "util": util,
            "elapsed": elapsed,
            "meta": meta,
            "n_min_80": n_min_80,
            "req_80": req_80,
            "status": status,
        })

    cnt = len(records)
    valid_cnt = sum(1 for x in records if x["valid"])
    tot_n = sum(x["n"] for x in records)
    tot_wa = sum(x["wa"] for x in records)
    utils_pct = [x["util"] * 100.0 for x in records]
    times = [x["elapsed"] for x in records]
    s_utils = sorted(utils_pct)
    p90 = s_utils[min(cnt - 1, int(0.9 * cnt))]

    ge80 = sum(1 for x in records if x["status"] == "ok")
    below_reach = [x for x in records if x["status"] == "below_reachable"]
    below_infeas = [x for x in records if x["status"] == "below_infeasible"]
    ge85 = sum(1 for u in utils_pct if u >= 85.0 - 1e-7)
    ge90 = sum(1 for u in utils_pct if u >= 90.0 - 1e-7)

    root = Path(__file__).resolve().parent.parent
    branch, git_commit = detect_git_info(root)
    label = args.label or branch
    commit = args.commit or git_commit
    host = args.host or platform.node() or "unknown-host"
    threads = args.threads if args.threads is not None else (os.cpu_count() or 0)
    auto_note = (
        " (auto-detected on report machine)"
        if (args.host is None or args.threads is None or args.commit is None)
        else ""
    )
    tl_str = f"{args.time_limit:g}s" if args.time_limit is not None else f"<={args.hard_time_cap:g}s"

    lines = []
    lines.append(
        f"# Fabric-Nest Benchmark & Floor-80% Audit — `{label}` @ `{commit}` ({valid_cnt}/{cnt} VALID){auto_note}\n"
    )
    lines.append(
        f"- Provenance: version=`{label}` | commit=`{commit}` | host=`{host}` | threads=`{threads}` "
        f"| runs=`{args.runs}` | time_limit=`{tl_str}` | csv_shards=`{len(csv_files)}`{auto_note}"
    )
    peaks = [float(r["peak_mb"]) for r in raw_rows.values() if r.get("peak_mb")]
    mem = f" | Peak memory: max `{max(peaks):.0f} MB` (mean `{statistics.mean(peaks):.0f} MB`)" if peaks else ""
    lines.append(f"- Valid solutions: `{valid_cnt}/{cnt}` | Max elapsed: `{max(times):.2f}s` (mean `{statistics.mean(times):.2f}s`){mem}")
    if args.time_limit is not None:
        # Deadline overruns hide behind a fine-looking max (TailFrontier, report_v13_5_status §4.4).
        tl = args.time_limit
        t_p90 = sorted(times)[min(cnt - 1, int(0.9 * cnt))]
        over2 = sum(1 for t in times if t > tl + 0.2)
        over5 = sum(1 for t in times if t > tl + 0.5)
        warn = " | **WARNING: runs over TL + 0.5 s**" if over5 else ""
        lines.append(
            f"- Time overrun: p90 `{t_p90:.2f}s` | `>TL+0.2s` = `{over2}/{cnt}` | `>TL+0.5s` = `{over5}/{cnt}`{warn}"
        )
    lines.append(f"- Total complete sets (`total_n`): `{tot_n:,}` | Total waste (`WA`): `{tot_wa:,.2f} mm^2`")
    lines.append(
        f"- Utilization: mean `{statistics.mean(utils_pct):.2f}%` | median `{statistics.median(utils_pct):.2f}%` "
        f"| min `{min(utils_pct):.2f}%` | P90 `{p90:.2f}%` | max `{max(utils_pct):.2f}%`"
    )
    lines.append(
        f"- Floor breakdown: `ok (>= 80%) = {ge80}` | `below_reachable (req <= {args.feas_cap*100:.1f}%) = {len(below_reach)}` "
        f"| `below_infeasible (quantization ceiling) = {len(below_infeas)}` | `>= 85% = {ge85}` | `>= 90% = {ge90}`"
    )

    has_base = [x for x in records if x["meta"] is not None and "ref_n" in x["meta"]]
    regressions_ref = []
    if has_base:
        v6_sum = sum(x["meta"]["v6_n"] for x in has_base)
        v7_sum = sum(x["meta"]["v7_n"] for x in has_base)
        ref_sum = sum(x["meta"]["ref_n"] for x in has_base)
        cur_sum = sum(x["n"] for x in has_base)
        w_v7 = sum(1 for x in has_base if x["n"] > x["meta"]["v7_n"])
        l_v7 = sum(1 for x in has_base if x["n"] < x["meta"]["v7_n"])
        w_ref = sum(1 for x in has_base if x["n"] > x["meta"]["ref_n"])
        regressions_ref = [x for x in has_base if x["n"] < x["meta"]["ref_n"]]
        lines.append(
            f"- Vs V7 (`{len(has_base)}` train files): `{cur_sum:,}` vs `{v7_sum:,}` (`{cur_sum - v7_sum:+,}` sets, "
            f"wins=`{w_v7}`, losses=`{l_v7}`; vs V6 `{cur_sum - v6_sum:+,}`)"
        )
        lines.append(
            f"- Vs strict Ref `max(V6,V7,V9)`: `{cur_sum:,}` vs `{ref_sum:,}` (`{cur_sum - ref_sum:+,}` sets, "
            f"wins=`{w_ref}`, losses=`{len(regressions_ref)}`)"
        )

        v9_sub = [x for x in has_base if x["meta"]["v9_n"] is not None]
        if v9_sub:
            v9_sum = sum(x["meta"]["v9_n"] for x in v9_sub)
            c9_sum = sum(x["n"] for x in v9_sub)
            w9 = sum(1 for x in v9_sub if x["n"] > x["meta"]["v9_n"])
            l9 = sum(1 for x in v9_sub if x["n"] < x["meta"]["v9_n"])
            ge80_c9 = sum(1 for x in v9_sub if x["util"] >= 0.80 - 1e-9)
            lines.append(
                f"- Vs V9 (`{len(v9_sub)}` V9-measured sets): `{c9_sum}` vs `{v9_sum}` (`{c9_sum - v9_sum:+d}` sets, "
                f"wins=`{w9}`, losses=`{l9}`, `>= 80%`=`{ge80_c9}/{len(v9_sub)}`)"
            )
    else:
        # Holdout group breakdown by filename prefix
        groups = {}
        for x in records:
            parts = x["file"].replace(".json", "").split("_")
            gkey = "_".join(parts[2:]) if len(parts) >= 3 and parts[0] == "holdout" else "all"
            groups.setdefault(gkey, []).append(x)
        if len(groups) > 1:
            lines.append("\n## Holdout generalization breakdown\n")
            lines.append("| Category | Files | Valid | Total `n` | Mean Util | `>= 80%` | Max Time |")
            lines.append("|---|---:|---:|---:|---:|---:|---:|")
            for gk, items in sorted(groups.items()):
                gu = statistics.mean(i["util"] * 100.0 for i in items)
                g80 = sum(1 for i in items if i["util"] >= 0.80 - 1e-9)
                gv = sum(1 for i in items if i["valid"])
                gn = sum(i["n"] for i in items)
                gt = max(i["elapsed"] for i in items)
                lines.append(f"| `{gk}` | {len(items)} | {gv}/{len(items)} | {gn} | {gu:.2f}% | {g80}/{len(items)} | {gt:.2f}s |")

    if regressions_ref:
        lines.append("\n## Regressions against Ref `max(V6, V7, V9)`\n")
        lines.append("| File | V6 | V7 | V9 | Ref | Current | Delta vs Ref | Util | Time |")
        lines.append("|---|---:|---:|---:|---:|---:|---:|---:|---:|")
        for x in regressions_ref:
            m = x["meta"]
            v9s = "-" if m["v9_n"] is None else str(m["v9_n"])
            lines.append(
                f"| `{x['file']}` | {m['v6_n']} | {m['v7_n']} | {v9s} | {m['ref_n']} | **{x['n']}** "
                f"| {x['n'] - m['ref_n']:+d} | {x['util']*100:.2f}% | {x['elapsed']:.2f}s |"
            )

    if below_reach:
        below_reach.sort(key=lambda x: x["util"])
        lines.append(f"\n## Remaining `below_reachable` sets ({len(below_reach)} files, showing lowest 35)\n")
        lines.append("| File | `n` | Util | `n_min_80` | Req Density for 80% | Ref `n` | Delta vs Ref | Time |")
        lines.append("|---|---:|---:|---:|---:|---:|---:|---:|")
        for x in below_reach[:35]:
            m = x["meta"]
            rn = m["ref_n"] if (m and "ref_n" in m) else "-"
            dl = f"{x['n'] - m['ref_n']:+d}" if (m and "ref_n" in m) else "-"
            lines.append(
                f"| `{x['file']}` | {x['n']} | {x['util']*100:.2f}% | {x['n_min_80']} "
                f"| {x['req_80']*100:.2f}% | {rn} | {dl} | {x['elapsed']:.2f}s |"
            )

    if below_infeas:
        below_infeas.sort(key=lambda x: x["util"])
        lines.append(f"\n## Integer-quantization ceiling `below_infeasible` sets ({len(below_infeas)} files)\n")
        lines.append("| File | `n` | Util | `n_min_80` | Req Density for 80% | Time |")
        lines.append("|---|---:|---:|---:|---:|---:|")
        for x in below_infeas:
            lines.append(
                f"| `{x['file']}` | {x['n']} | {x['util']*100:.2f}% | {x['n_min_80']} "
                f"| {x['req_80']*100:.2f}% | {x['elapsed']:.2f}s |"
            )

    if has_base:
        v9_all45 = [x for x in has_base if x["file"] in HARD45_NAMES]
        if len(v9_all45) >= 20:
            lines.append(f"\n## Detailed 45 Hard & Stratified Diagnostic Table ({len(v9_all45)} files)\n")
            lines.append("| File | V6 | V7 | V9 | Current | Delta vs V9 | Util | Req 80% | Status | Time |")
            lines.append("|---|---:|---:|---:|---:|---:|---:|---:|---|---:|")
            for x in v9_all45:
                m = x["meta"]
                v9n = m["v9_n"] if m["v9_n"] is not None else m["v7_n"]
                lines.append(
                    f"| `{x['file']}` | {m['v6_n']} | {m['v7_n']} | {v9n} | **{x['n']}** | {x['n'] - v9n:+d} "
                    f"| **{x['util']*100:.2f}%** | {x['req_80']*100:.2f}% | `{x['status']}` | {x['elapsed']:.2f}s |"
                )

    if args.sol_dir and args.input_dir:
        lines.append("\n## Layout geometry (S0-S4, polygon-exact)\n")
        try:
            from layout_metrics import compute, summary_lines  # needs shapely

            geo = compute(args.input_dir, args.sol_dir, max(1, (os.cpu_count() or 2) - 1))
            lines += [f"- {ln}" for ln in summary_lines(geo)] if geo else ["- no matching solution/input pairs"]
        except ImportError as e:
            lines.append(f"- skipped: {e}")

    report_md = "\n".join(lines) + "\n"
    print(report_md)
    if args.summary_out:
        args.summary_out.parent.mkdir(parents=True, exist_ok=True)
        args.summary_out.write_text(report_md, encoding="utf-8")

    if invalid_files:
        print(f"GATE FAILED: {len(invalid_files)} invalid outputs: {invalid_files[:10]}", file=sys.stderr)
        return 1
    if overtime_files:
        print(f"GATE FAILED: {len(overtime_files)} files exceeded {args.hard_time_cap}s: {overtime_files[:5]}", file=sys.stderr)
        return 1
    if args.max_regressions is not None and len(regressions_ref) > args.max_regressions:
        print(
            f"GATE FAILED: {len(regressions_ref)} regressions vs Ref exceeds tolerance {args.max_regressions}",
            file=sys.stderr,
        )
        return 1
    return 0


def main():
    root = Path(__file__).resolve().parent.parent
    ap = argparse.ArgumentParser(description="Floor-80% classifier, subset selector & CI benchmark reporter")
    ap.add_argument("--select", choices=["hard45", "hard100", "below80", "holdout", "full", "strat120", "stress", "adversarial", "pcs650_arc", "exam_edge"], default=None)
    ap.add_argument("--report", action="store_true")
    ap.add_argument("--baseline", type=Path, default=root / "tools" / "baseline.csv")
    ap.add_argument("--train-dir", type=Path, default=root / "train")
    ap.add_argument("--holdout-dir", type=Path, default=root / "holdout")
    ap.add_argument("--input-dir", type=Path, default=None)
    ap.add_argument("--out-dir", type=Path, default=None)
    ap.add_argument("--csv-glob", type=str, default=None)
    ap.add_argument("--sol-dir", type=Path, default=None, help="solution JSON dir; with --input-dir adds layout geometry metrics")
    ap.add_argument("--summary-out", type=Path, default=None)
    ap.add_argument("--feas-cap", type=float, default=0.885)
    ap.add_argument("--hard-time-cap", type=float, default=120.0)
    ap.add_argument("--max-regressions", type=int, default=None)
    ap.add_argument("--label", type=str, default=None, help="version/branch label for report header")
    ap.add_argument("--commit", type=str, default=None, help="git commit hash of benchmarked binary")
    ap.add_argument("--host", type=str, default=None, help="machine identifier for report header")
    ap.add_argument("--threads", type=int, default=None, help="thread count used during benchmark")
    ap.add_argument("--runs", type=int, default=1, help="number of benchmark repetitions summarized")
    ap.add_argument("--time-limit", type=float, default=None, help="per-file --time-limit used")
    args = ap.parse_args()

    # Quick built-in self-check on floor classification boundary conditions
    assert classify_floor(0.80, 0.85, 0.885) == "ok"
    assert classify_floor(0.799, 0.86, 0.885) == "below_reachable"
    assert classify_floor(0.785, 0.916, 0.885) == "below_infeasible"

    if args.select:
        if args.out_dir is None:
            ap.error("--out-dir is required with --select")
        select_subset(args.select, args.baseline, args.train_dir, args.holdout_dir, args.out_dir)
        return

    if args.report:
        if not args.csv_glob:
            ap.error("--csv-glob is required with --report")
        sys.exit(run_report(args))

    ap.error("specify either --select or --report")


if __name__ == "__main__":
    main()
