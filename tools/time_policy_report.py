#!/usr/bin/env python3
"""Analyze time-to-best curve from trace_digest.csv to evaluate soft time-cap policy (WP5)."""

import argparse
import csv
import statistics
import sys
from pathlib import Path

CUTOFFS_SEC = [30.0, 45.0, 60.0, 75.0, 90.0, 100.0]


def analyze_time_policy(rows: list[dict], cutoffs: list[float] | None = None) -> dict:
    cutoffs = cutoffs or CUTOFFS_SEC
    if not rows:
        raise ValueError("empty trace_digest rows")

    by_group: dict[str, list[dict]] = {}
    for r in rows:
        by_group.setdefault(r.get("group", "UNK"), []).append(r)

    group_stats = {}
    for g, sub in sorted(by_group.items()):
        tbs = sorted(float(r["time_to_best_sec"]) for r in sub)
        cnt = len(tbs)
        group_stats[g] = {
            "files": cnt,
            "median": statistics.median(tbs),
            "p75": tbs[min(cnt - 1, int(0.75 * cnt))],
            "p90": tbs[min(cnt - 1, int(0.90 * cnt))],
            "max": tbs[-1],
        }

    curve = []
    safe_cap = None
    for t in cutoffs:
        # Upper-bound estimate of sets lost if stopped at T: any file whose final improvement arrived after T
        # loses at least 1 set (or `min(n_final - n_stage1, 1)` when t >= t_stage1, `n_final` if t < t_stage1).
        files_late = 0
        min_sets_lost = 0
        max_sets_lost = 0
        for r in rows:
            t_best = float(r["time_to_best_sec"])
            t_s1 = float(r["t_stage1_sec"])
            s1 = int(r["n_stage1"])
            nf = int(r["n_final"])
            if t_best > t + 1e-9 and nf > 0:
                files_late += 1
                if t < t_s1:
                    min_sets_lost += 1
                    max_sets_lost += nf
                else:
                    gain = max(nf - s1, 1)
                    min_sets_lost += 1
                    max_sets_lost += gain
        curve.append({
            "cutoff_sec": t,
            "files_losing": files_late,
            "min_sets_lost": min_sets_lost,
            "max_sets_lost": max_sets_lost,
        })
        if safe_cap is None and files_late == 0:
            safe_cap = t

    return {
        "total_files": len(rows),
        "group_stats": group_stats,
        "curve": curve,
        "recommended_soft_cap_sec": safe_cap if safe_cap is not None else 105.0,
    }


def _self_test() -> None:
    sample_rows = [
        {"file": "a.json", "group": "G1", "n_stage1": "10", "n_final": "11", "t_stage1_sec": "4.0", "time_to_best_sec": "28.0"},
        {"file": "b.json", "group": "G2", "n_stage1": "12", "n_final": "13", "t_stage1_sec": "5.0", "time_to_best_sec": "55.0"},
    ]
    res = analyze_time_policy(sample_rows, [30.0, 60.0, 90.0])
    assert res["curve"][0]["files_losing"] == 1
    assert res["curve"][1]["files_losing"] == 0
    assert res["recommended_soft_cap_sec"] == 60.0

    late_rows = sample_rows + [
        {"file": "c.json", "group": "G2", "n_stage1": "8", "n_final": "9", "t_stage1_sec": "6.0", "time_to_best_sec": "98.5"}
    ]
    res2 = analyze_time_policy(late_rows, [30.0, 60.0, 90.0])
    assert res2["recommended_soft_cap_sec"] == 105.0


def format_markdown(res: dict) -> str:
    rec = res["recommended_soft_cap_sec"]
    verdict = (
        f"Recommend keeping default `105 s` (non-zero set loss below `100 s`)."
        if rec >= 105.0
        else f"Zero-loss cutoff found on measured set at `T = {rec:g} s` (verify on holdout via `stat_gate` before changing default)."
    )
    lines = [
        f"## Runtime policy & time-to-best report ({res['total_files']} files)",
        "",
        f"- Decision rule (WP5): {verdict}",
        "",
        "### Time-to-best distribution by group",
        "",
        "| Group | Files | Median (s) | P75 (s) | P90 (s) | Max (s) |",
        "|---|---:|---:|---:|---:|---:|",
    ]
    for g, st in res["group_stats"].items():
        lines.append(
            f"| `{g}` | {st['files']} | {st['median']:.2f} | {st['p75']:.2f} | {st['p90']:.2f} | {st['max']:.2f} |"
        )
    lines += [
        "",
        "### Sets at risk if stopped early at `T` seconds",
        "",
        "| Cutoff `T` (s) | Files improving after `T` | Min sets lost | Max Stage-2 sets lost |",
        "|---:|---:|---:|---:|",
    ]
    for c in res["curve"]:
        lines.append(
            f"| {c['cutoff_sec']:g} | {c['files_losing']} | {c['min_sets_lost']} | {c['max_sets_lost']} |"
        )
    return "\n".join(lines)


def main() -> int:
    _self_test()
    ap = argparse.ArgumentParser(description="Generate WP5 time-to-best distribution and cutoff curve from trace_digest.csv")
    ap.add_argument("--digest-csv", type=Path, help="path to trace_digest.csv produced by tools/trace_digest.py")
    ap.add_argument("--markdown", type=Path, default=None)
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()

    if args.self_test:
        print("time_policy_report self-test PASSED")
        return 0
    if not args.digest_csv or not args.digest_csv.exists():
        ap.error("--digest-csv pointing to an existing trace_digest.csv is required")

    with args.digest_csv.open(newline="", encoding="utf-8") as fp:
        rows = list(csv.DictReader(fp))
    if not rows:
        print("ERROR: empty digest CSV", file=sys.stderr)
        return 1

    res = analyze_time_policy(rows)
    md = format_markdown(res)
    print(md)
    if args.markdown:
        args.markdown.parent.mkdir(parents=True, exist_ok=True)
        args.markdown.write_text(md + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
