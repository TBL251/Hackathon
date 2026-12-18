#!/usr/bin/env python3
"""Digest FABRIC_NEST_TRACE logs into per-file Stage 1 winner, time-to-best, and G0-G3 group summary."""

import argparse
import csv
import glob
import re
import statistics
import sys
from pathlib import Path

RE_S1C = re.compile(r"\[trace\] stage1c lattice n=(\d+) used_max_x=([\d.]+) at ([\d.]+)s")
RE_S1E = re.compile(r"\[trace\] stage1e jostle n=(\d+)")
RE_REACH = re.compile(r"\[trace\] reach STAGE (1[ABD]): at ([\d.]+)s \(best_n=(\d+)\)")
RE_S1_END = re.compile(r"\[trace\] stage1 n=(\d+) \(n_max_strict=(\d+), used_max_x=([\d.]+)\) at ([\d.]+)s")
RE_BANDIT = re.compile(r"\[trace\] v13_bandit WIN n=(\d+) arm=(\S+)")
RE_TAIL = re.compile(r"\[trace\] stage2 tail-box instant append n=(\d+) -> (\d+)")
RE_LEVEL = re.compile(r"\[trace\] level n=(\d+) epoch=(\d+) solved=(true|false) in ([\d.]+)s")
RE_WINNER = re.compile(r"\| winner=(\S+)")
RE_LGROUP = re.compile(r"\| group=(\w+)")
RE_ROSTER = re.compile(r"\[trace\] roster n=(\d+) epoch=(\d+) group=(\w+):")
RE_TIMING = re.compile(r"\[trace\] stage1_timing ((?:\S+=[\d.]+ ?)+)")


def load_groups(groups_csv: Path) -> dict[str, tuple[str, str]]:
    if not groups_csv or not groups_csv.exists():
        return {}
    out = {}
    with groups_csv.open(newline="", encoding="utf-8") as fp:
        for r in csv.DictReader(fp):
            if r.get("special") == "True" or r.get("cluster") == "-1":
                g = "G0"
            else:
                g = {"0": "G1", "1": "G2", "2": "G3"}.get(r.get("cluster", ""), "UNK")
            out[r["file"]] = (g, r.get("solver_group", ""))
    return out


def parse_trace_text(text: str) -> dict:
    s1_n = 0
    s1_winner = "none"
    t_s1 = 0.0
    n_ub = 0

    best_seen = 0
    prev_stage = "stage0_or_1c"
    for raw_line in text.splitlines():
        line = raw_line.strip()
        m = RE_S1C.search(line)
        if m:
            n = int(m.group(1))
            if n > best_seen:
                best_seen = n
                s1_winner = "stage1c_lattice"
            continue
        m = RE_REACH.search(line)
        if m:
            stage_tag = m.group(1)
            reached_n = int(m.group(3))
            if reached_n > best_seen:
                best_seen = reached_n
                s1_winner = f"before_{stage_tag.lower()}"
            prev_stage = f"stage{stage_tag.lower()}"
            continue
        m = RE_S1E.search(line)
        if m:
            n = int(m.group(1))
            if n > best_seen:
                best_seen = n
                s1_winner = "stage1e_jostle"
            continue
        m = RE_S1_END.search(line)
        if m:
            s1_n = int(m.group(1))
            n_ub = int(m.group(2))
            t_s1 = float(m.group(4))
            if s1_n > best_seen:
                s1_winner = prev_stage
            elif s1_n == 0:
                s1_winner = "none"
            continue

    n_final = s1_n
    cum_t = t_s1
    time_to_best = t_s1
    level_epochs: dict[int, int] = {}
    roster_group: dict[tuple[int, int], str] = {}
    wins: list[tuple[str, str]] = []
    timing: dict[str, float] = {}

    for raw_line in text.splitlines():
        line = raw_line.strip()
        m = RE_ROSTER.search(line)
        if m:
            roster_group[(int(m.group(1)), int(m.group(2)))] = m.group(3)
            continue
        m = RE_TIMING.search(line)
        if m:
            timing = {k: float(v) for k, v in (kv.split("=") for kv in m.group(1).split())}
            continue
        m = RE_BANDIT.search(line)
        if m:
            n = int(m.group(1))
            if n > n_final:
                n_final = n
                if s1_n == 0:
                    s1_winner = f"bandit:{m.group(2)}"
            continue
        m = RE_TAIL.search(line)
        if m:
            n = int(m.group(2))
            if n > n_final:
                n_final = n
                time_to_best = cum_t
            continue
        m = RE_LEVEL.search(line)
        if m:
            lvl_n = int(m.group(1))
            solved = m.group(3) == "true"
            dt = float(m.group(4))
            cum_t += dt
            if solved:
                w = RE_WINNER.search(line)
                if w:
                    key = (lvl_n, int(m.group(2)))
                    lg = RE_LGROUP.search(line)
                    wins.append((lg.group(1) if lg else roster_group.get(key, "?"), w.group(1)))
                if lvl_n >= n_final:
                    n_final = lvl_n
                    time_to_best = cum_t
            else:
                level_epochs[lvl_n] = level_epochs.get(lvl_n, 0) + 1

    return {
        "n_stage1": s1_n,
        "n_max_strict": n_ub,
        "stage1_winner": s1_winner,
        "t_stage1_sec": round(t_s1, 3),
        "n_final": n_final,
        "time_to_best_sec": round(time_to_best, 3),
        "failed_epochs_next_level": level_epochs.get(n_final + 1, 0),
        "wins": wins,
        "timing": timing,
    }


def _self_test() -> None:
    sample = "\n".join([
        "[trace] stage1c cells classic=12 extended=4 at 0.45s",
        "[trace] stage1c lattice n=14 used_max_x=5890.0 at 1.20s",
        "[trace] reach STAGE 1E: at 1.21s (best_n=14)",
        "[trace] stage1e jostle n=15 used_max_x=5940.2",
        "[trace] reach STAGE 1A: at 3.10s (best_n=15)",
        "[trace] stage1 n=15 (n_max_strict=18, used_max_x=5940.2) at 6.50s",
        "[trace] level n=16 epoch=0 solved=false in 12.00s | evals/s=1000 | prev_len=5940.2 compressed_len=5880.0",
        "[trace] level n=16 epoch=1 solved=true in 8.50s | evals/s=1100 | prev_len=5880.0 compressed_len=5990.0",
        "[trace] level n=17 epoch=0 solved=false in 40.00s | evals/s=900 | prev_len=5990.0 compressed_len=5985.0",
        "[trace] level n=17 epoch=1 solved=false in 38.00s | evals/s=900 | prev_len=5985.0 compressed_len=5985.0",
    ])
    d = parse_trace_text(sample)
    assert d["n_stage1"] == 15, d
    assert d["stage1_winner"] == "stage1e_jostle", d
    assert d["t_stage1_sec"] == 6.5, d
    assert d["n_final"] == 16, d
    assert abs(d["time_to_best_sec"] - 27.0) < 1e-6, d
    assert d["failed_epochs_next_level"] == 2, d
    assert d["wins"] == [], d
    d2 = parse_trace_text("\n".join([
        "[trace] roster n=16 epoch=1 group=CrystalBand: [V12(Compress), V13Bandit]",
        "[trace] level n=16 epoch=1 solved=true in 8.50s | evals/s=1100 | evals_v13/s=10 | winner=V13Bandit:SparrowNg | prev_len=1.0 compressed_len=2.0",
        "[trace] level n=17 epoch=0 solved=true in 0.50s | evals/s=0 | evals_v13/s=0 | winner=Seed:Direct | group=UltraDense650 | prev_len=1.0 compressed_len=-1.0",
        "[trace] stage1_timing pre=0.20 1C=8.04 1E=0.00 1A=0.80 1A-pro=0.00 1B=0.81 1D=0.83 S2=9.33 final=0.04 total=20.05",
    ]))
    assert d2["wins"] == [("CrystalBand", "V13Bandit:SparrowNg"), ("UltraDense650", "Seed:Direct")], d2
    assert d2["timing"]["1C"] == 8.04 and d2["timing"]["total"] == 20.05, d2


def main() -> int:
    _self_test()
    root = Path(__file__).resolve().parent.parent
    ap = argparse.ArgumentParser(description="Parse FABRIC_NEST_TRACE stderr files into trace_digest.csv")
    ap.add_argument("--trace-glob", type=str, help="glob matching *.trace.log files")
    ap.add_argument("--groups", type=Path, default=root / "analysis_v13_2" / "groups.csv")
    ap.add_argument("--out-csv", type=Path, default=None)
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()

    if args.self_test:
        print("trace_digest self-test PASSED")
        return 0
    if not args.trace_glob:
        ap.error("--trace-glob is required unless --self-test is passed")

    paths = sorted(glob.glob(args.trace_glob))
    if not paths:
        print(f"ERROR: no trace logs matched '{args.trace_glob}'", file=sys.stderr)
        return 1

    groups = load_groups(args.groups)
    rows = []
    by_group: dict[str, list[dict]] = {}

    for p_str in paths:
        p = Path(p_str)
        stem = p.name
        for suf in (".trace.log", ".err", ".log"):
            if stem.endswith(suf):
                stem = stem[: -len(suf)]
                break
        fn = f"{stem}.json"
        info = parse_trace_text(p.read_text(encoding="utf-8", errors="replace"))
        g, sg = groups.get(fn, ("UNK", ""))
        row = {"file": fn, "group": g, "solver_group": sg, **info}
        rows.append(row)
        by_group.setdefault(g, []).append(row)

    if args.out_csv:
        args.out_csv.parent.mkdir(parents=True, exist_ok=True)
        fields = [
            "file",
            "group",
            "solver_group",
            "n_stage1",
            "n_final",
            "n_max_strict",
            "stage1_winner",
            "t_stage1_sec",
            "time_to_best_sec",
            "failed_epochs_next_level",
        ]
        with args.out_csv.open("w", newline="", encoding="utf-8") as fp:
            w = csv.DictWriter(fp, fieldnames=fields, extrasaction="ignore")
            w.writeheader()
            w.writerows(rows)

    print(f"Digested {len(rows)} trace files.")
    print("| Group | Files | Sum s1 | Sum final | +Stage2 | Median t_best (s) | P90 t_best (s) |")
    print("|---|---:|---:|---:|---:|---:|---:|")
    for g in sorted(by_group.keys()):
        sub = by_group[g]
        s1 = sum(r["n_stage1"] for r in sub)
        sf = sum(r["n_final"] for r in sub)
        tbs = sorted(r["time_to_best_sec"] for r in sub)
        med = statistics.median(tbs)
        p90 = tbs[min(len(tbs) - 1, int(0.9 * len(tbs)))]
        print(f"| {g} | {len(sub)} | {s1} | {sf} | {sf - s1:+d} | {med:.2f} | {p90:.2f} |")

    wins = [w for r in rows for w in r["wins"]]
    if wins:
        kinds = sorted({k for _, k in wins})
        sgs = sorted({g for g, _ in wins})
        print(f"\nSolved-level winners ({len(wins)} levels), by worker and SetGroup:")
        print("| Worker | " + " | ".join(sgs) + " | Total | Share |")
        print("|---|" + "---:|" * (len(sgs) + 2))
        for k in sorted(kinds, key=lambda k: -sum(1 for _, x in wins if x == k)):
            cnt = [sum(1 for g, x in wins if x == k and g == sg) for sg in sgs]
            print(f"| {k} | " + " | ".join(map(str, cnt)) + f" | {sum(cnt)} | {100 * sum(cnt) / len(wins):.1f}% |")

    tims = [r["timing"] for r in rows if r["timing"]]
    if tims:
        print(f"\nstage1_timing over {len(tims)} files (seconds):")
        print("| Segment | Median | P90 | Max |")
        print("|---|---:|---:|---:|")
        for seg in tims[0]:
            v = sorted(t.get(seg, 0.0) for t in tims)
            print(f"| {seg} | {statistics.median(v):.2f} | {v[min(len(v) - 1, int(0.9 * len(v)))]:.2f} | {v[-1]:.2f} |")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
