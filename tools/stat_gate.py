#!/usr/bin/env python3
"""Statistical non-regression gate (WP2) comparing multi-run before/after benchmark CSVs."""

import argparse
import csv
import glob
import math
import random
import statistics
import sys
from collections import OrderedDict
from pathlib import Path

STRATA = ["low75", "mid75_80", "mid80_85", "pcs650", "dense85"]


def load_runs(pattern: str) -> list[dict[str, dict]]:
    paths = sorted(glob.glob(pattern))
    runs = []
    for p in paths:
        rows = {}
        with open(p, newline="", encoding="utf-8") as fp:
            for r in csv.DictReader(fp):
                rows[r["file"]] = r
        if rows:
            runs.append(rows)
    return runs


def load_strata(baseline_csv: Path) -> dict[str, str]:
    if not baseline_csv or not baseline_csv.exists():
        return {}
    with baseline_csv.open(newline="", encoding="utf-8") as fp:
        return {r["file"]: r.get("strat", "") for r in csv.DictReader(fp)}


def load_groups(groups_csv: Path) -> dict[str, str]:
    if not groups_csv or not groups_csv.exists():
        return {}
    out = {}
    with groups_csv.open(newline="", encoding="utf-8") as fp:
        for r in csv.DictReader(fp):
            if r.get("special") == "True" or r.get("cluster") == "-1":
                out[r["file"]] = "G0"
            else:
                out[r["file"]] = {"0": "G1", "1": "G2", "2": "G3"}.get(r.get("cluster", ""), "UNK")
    return out


def is_valid_row(r: dict) -> bool:
    return str(r.get("valid", "")).lower() in ("true", "1")


def binom_upper_tail_half(k: int, n: int) -> float:
    """Exact P(X >= k) for X ~ Binomial(n, 0.5)."""
    if n <= 0 or k <= 0:
        return 1.0
    if k > n:
        return 0.0
    # Use logs/comb scaled by 2^-n to avoid overflow for large n.
    total = sum(math.comb(n, i) for i in range(k, n + 1))
    return total / (2**n)


def compute_noise_bound(before_matrix: list[list[int]], boot_iters: int = 10_000, seed: int = 42) -> tuple[float, float, float, float]:
    """Compute B = max(B_pair, B_var, B_boot) across files x m runs (before_matrix[file_idx][run_idx])."""
    if not before_matrix or len(before_matrix[0]) < 2:
        return 0.0, 0.0, 0.0, 0.0
    m = len(before_matrix[0])

    run_totals = [sum(vals[r] for vals in before_matrix) for r in range(m)]
    b_pair = max(
        abs(run_totals[a] - run_totals[b])
        for a in range(m)
        for b in range(a + 1, m)
    )

    var_sum = sum(statistics.variance(vals) for vals in before_matrix)
    b_var = 2.0 * math.sqrt(var_sum)

    rng = random.Random(seed)
    pairs = [(a, b) for a in range(m) for b in range(m) if a != b]
    npairs = len(pairs)
    diffs = []
    for _ in range(boot_iters):
        s = 0
        for vals in before_matrix:
            a, b = pairs[rng.randrange(npairs)]
            s += vals[a] - vals[b]
        diffs.append(abs(s))
    diffs.sort()
    b_boot = float(diffs[min(len(diffs) - 1, int(0.95 * len(diffs)))])
    b = max(b_pair, b_var, b_boot)
    return b, float(b_pair), b_var, b_boot


def evaluate_gate(
    before_runs: list[dict[str, dict]],
    after_runs: list[dict[str, dict]],
    strata_map: dict[str, str] | None = None,
    groups_map: dict[str, str] | None = None,
    noise_bound_override: float | None = None,
    scale_from_n: int = 120,
    allow_zero_noise: bool = False,
) -> dict:
    strata_map = strata_map or {}
    groups_map = groups_map or {}

    common_files = sorted(
        set.intersection(
            *(set(r.keys()) for r in before_runs),
            *(set(r.keys()) for r in after_runs),
        )
    )
    if not common_files:
        raise ValueError("no common files across before and after CSV runs")

    invalid_after = []
    before_matrix = []
    per_file = []

    for fn in common_files:
        b_vals = []
        for run in before_runs:
            row = run[fn]
            b_vals.append(int(row["n"]) if is_valid_row(row) else 0)
        a_vals = []
        for run in after_runs:
            row = run[fn]
            if not is_valid_row(row):
                invalid_after.append(fn)
                a_vals.append(0)
            else:
                a_vals.append(int(row["n"]))

        before_matrix.append(b_vals)
        mb = float(statistics.median(b_vals))
        ma = float(statistics.median(a_vals))
        maxa = max(a_vals)
        delta = ma - mb
        flagged_loss = (ma < mb and maxa < mb) or (delta <= -2.0)
        per_file.append({
            "file": fn,
            "mb": mb,
            "ma": ma,
            "maxa": maxa,
            "delta": delta,
            "flagged_loss": flagged_loss,
            "strat": strata_map.get(fn, ""),
            "group": groups_map.get(fn, ""),
        })

    if noise_bound_override is not None:
        b = noise_bound_override * math.sqrt(len(common_files) / max(scale_from_n, 1))
        b_pair = b_var = b_boot = b
    else:
        if len(before_runs) < 2 and not allow_zero_noise:
            raise ValueError(
                "single-run baseline yields B=0; provide >=2 --before-glob runs, --noise-bound <B>, or --allow-zero-noise"
            )
        b, b_pair, b_var, b_boot = compute_noise_bound(before_matrix)

    total_d = sum(x["delta"] for x in per_file)
    k_plus = sum(1 for x in per_file if x["delta"] > 0)
    k_minus = sum(1 for x in per_file if x["delta"] < 0)
    sign_p = binom_upper_tail_half(k_minus, k_plus + k_minus) if (k_plus + k_minus) > 0 else 1.0
    sign_fail = (k_plus + k_minus) > 0 and sign_p < 0.05
    bound_fail = total_d < -b - 1e-9
    invalid_unique = sorted(set(invalid_after))
    failed = bool(invalid_unique) or bound_fail or sign_fail

    return {
        "files": len(common_files),
        "before_runs": len(before_runs),
        "after_runs": len(after_runs),
        "D": total_d,
        "B": b,
        "B_pair": b_pair,
        "B_var": b_var,
        "B_boot": b_boot,
        "k_plus": k_plus,
        "k_minus": k_minus,
        "sign_p": sign_p,
        "sign_fail": sign_fail,
        "bound_fail": bound_fail,
        "invalid": invalid_unique,
        "failed": failed,
        "per_file": per_file,
    }


def _self_test() -> None:
    rng = random.Random(12345)
    files = [f"t_{i:03d}.json" for i in range(120)]
    base_n = [15 + (i % 10) for i in range(120)]

    def make_run() -> dict[str, dict]:
        out = {}
        for fn, bn in zip(files, base_n):
            jitter = rng.choice([-1, 0, 0, 0, 0, 1]) if (hash(fn) % 5 == 0) else 0
            out[fn] = {"file": fn, "valid": "True", "n": str(bn + jitter)}
        return out

    r1, r2, r3 = make_run(), make_run(), make_run()
    # 1) Disjoint A/A check: [r2, r3] as before vs [r1] as after (no shared data) must PASS
    aa = evaluate_gate([r2, r3], [r1])
    assert not aa["failed"], f"A/A self-check unexpectedly failed: {aa}"
    assert aa["B"] > 0.0, aa

    # 1b) Single-run baseline without --noise-bound must raise unless allow_zero_noise=True
    try:
        evaluate_gate([r1], [r2])
        raise AssertionError("expected ValueError for single-run baseline without --noise-bound")
    except ValueError:
        pass
    aa_zero = evaluate_gate([r1], [r1], allow_zero_noise=True)
    assert not aa_zero["failed"] and aa_zero["B"] == 0.0

    # 2) Simulated regression: -1 set on 10% (12) of files across 3 runs must FAIL
    reg_runs = []
    for src in (r1, r2, r3):
        cp = {k: dict(v) for k, v in src.items()}
        for i in range(12):
            fn = files[i * 10]
            cp[fn]["n"] = str(int(cp[fn]["n"]) - 1)
        reg_runs.append(cp)
    ab = evaluate_gate([r1, r2, r3], reg_runs)
    assert ab["failed"], f"10% -1 regression failed to trip gate: {ab}"


def format_report(res: dict) -> str:
    verdict = "FAIL" if res["failed"] else "PASS"
    lines = [
        f"## Statistical regression gate: **{verdict}** ({res['files']} files, {res['before_runs']} before vs {res['after_runs']} after runs)",
        "",
        f"- Net median delta `D = {res['D']:+.1f}` | Noise bound `B = {res['B']:.2f}` "
        f"(`B_pair={res['B_pair']:.2f}`, `B_var={res['B_var']:.2f}`, `B_boot={res['B_boot']:.2f}`)",
        f"- Sign test: `k+ = {res['k_plus']}`, `k- = {res['k_minus']}`, one-sided `p = {res['sign_p']:.4f}` "
        f"({'FAIL' if res['sign_fail'] else 'OK'})",
    ]
    if res["invalid"]:
        lines.append(f"- INVALID after files ({len(res['invalid'])}): {', '.join(res['invalid'][:20])}")

    for title, key, order in [
        ("By stratum", "strat", STRATA),
        ("By group (G0-G3)", "group", ["G0", "G1", "G2", "G3"]),
    ]:
        buckets = OrderedDict((k, [0, 0.0, 0.0, 0, 0]) for k in order)
        any_hit = False
        for x in res["per_file"]:
            k = x[key]
            if k in buckets:
                any_hit = True
                b = buckets[k]
                b[0] += 1
                b[1] += x["mb"]
                b[2] += x["ma"]
                if x["delta"] > 0:
                    b[3] += 1
                elif x["delta"] < 0:
                    b[4] += 1
        if any_hit:
            lines += ["", f"### {title}", "", "| Bucket | Files | Median Before | Median After | Net Δ | k+ / k- |", "|---|---:|---:|---:|---:|---:|"]
            for k, (cnt, sb, sa, kp, km) in buckets.items():
                if cnt:
                    lines.append(f"| `{k}` | {cnt} | {sb:.1f} | {sa:.1f} | {sa - sb:+.1f} | {kp} / {km} |")

    losses = [x for x in res["per_file"] if x["flagged_loss"]]
    if losses:
        losses.sort(key=lambda x: (x["delta"], x["file"]))
        lines += ["", f"### Flagged file losses ({len(losses)})", ""]
        for x in losses[:40]:
            tag = x["group"] or x["strat"] or "-"
            lines.append(
                f"- `{x['file']}` ({tag}): median `{x['mb']:g} -> {x['ma']:g}` (`max_after={x['maxa']}`, `Δ={x['delta']:+g}`)"
            )
    return "\n".join(lines)


def main() -> int:
    _self_test()
    root = Path(__file__).resolve().parent.parent
    ap = argparse.ArgumentParser(description="Statistical non-regression gate across multi-run benchmark CSVs")
    ap.add_argument("--before-glob", type=str, help="glob for baseline CSV runs (e.g. 'bench/v13_2_baseline/strat120_r*.csv')")
    ap.add_argument("--after-glob", type=str, help="glob for candidate CSV runs")
    ap.add_argument("--baseline", type=Path, default=root / "tools" / "oracle_baseline.csv")
    ap.add_argument("--groups", type=Path, default=root / "analysis_v13_2" / "groups.csv")
    ap.add_argument("--noise-bound", type=float, default=None, help="override strat120 B for single-run holdout/stress")
    ap.add_argument("--scale-from-n", type=int, default=120, help="reference file count for --noise-bound scaling")
    ap.add_argument("--allow-zero-noise", action="store_true", help="allow B=0 when --before-glob matches only 1 run")
    ap.add_argument("--markdown", type=Path, default=None)
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()

    if args.self_test:
        print("stat_gate self-test PASSED")
        return 0
    if not args.before_glob or not args.after_glob:
        ap.error("--before-glob and --after-glob are required unless --self-test is passed")

    before_runs = load_runs(args.before_glob)
    after_runs = load_runs(args.after_glob)
    if not before_runs:
        print(f"ERROR: no CSVs matched --before-glob '{args.before_glob}'", file=sys.stderr)
        return 1
    if not after_runs:
        print(f"ERROR: no CSVs matched --after-glob '{args.after_glob}'", file=sys.stderr)
        return 1

    try:
        res = evaluate_gate(
            before_runs,
            after_runs,
            strata_map=load_strata(args.baseline),
            groups_map=load_groups(args.groups),
            noise_bound_override=args.noise_bound,
            scale_from_n=args.scale_from_n,
            allow_zero_noise=args.allow_zero_noise,
        )
    except ValueError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1
    text = format_report(res)
    print(text)
    if args.markdown:
        args.markdown.parent.mkdir(parents=True, exist_ok=True)
        args.markdown.write_text(text + "\n", encoding="utf-8")
    return 1 if res["failed"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
