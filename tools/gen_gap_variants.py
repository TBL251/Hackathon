#!/usr/bin/env python3
"""Generate kerf-gap variants (e.g. gap in {0.2, 0.5, 1.5, 2.0, 3.0}) from a benchmark subset (WP3)."""

import argparse
import json
import sys
import tempfile
from pathlib import Path


def write_gap_variants(src_files: list[Path], out_root: Path, gaps: list[float]) -> dict[float, Path]:
    created: dict[float, Path] = {}
    for g in gaps:
        tag = f"gap_{g:g}".replace(".", "p")
        g_dir = out_root / tag
        g_dir.mkdir(parents=True, exist_ok=True)
        for old in g_dir.glob("*.json"):
            old.unlink()
        for src in src_files:
            data = json.loads(src.read_text(encoding="utf-8"))
            data["gap"] = g
            (g_dir / src.name).write_text(
                json.dumps(data, separators=(",", ":")) + "\n",
                encoding="utf-8",
            )
        created[g] = g_dir
    return created


def _self_test() -> None:
    with tempfile.TemporaryDirectory() as td:
        t_path = Path(td)
        in_dir = t_path / "in"
        in_dir.mkdir()
        sample = {"L": 600, "W": 300, "pieces": [{"id": "R", "quantity": 1, "vertices": [[0, 0], [50, 0], [50, 40], [0, 40]]}]}
        (in_dir / "s0.json").write_text(json.dumps(sample), encoding="utf-8")
        out_root = t_path / "out"
        dirs = write_gap_variants([in_dir / "s0.json"], out_root, [0.5, 3.0])
        assert (dirs[0.5] / "s0.json").exists()
        assert json.loads((dirs[0.5] / "s0.json").read_text(encoding="utf-8"))["gap"] == 0.5
        assert json.loads((dirs[3.0] / "s0.json").read_text(encoding="utf-8"))["gap"] == 3.0


def main() -> int:
    _self_test()
    root = Path(__file__).resolve().parent.parent
    ap = argparse.ArgumentParser(description="Generate multi-gap problem directories for WP3 validation")
    ap.add_argument("--input-dir", type=Path, help="source directory containing *.json problems")
    ap.add_argument("--select", choices=["hard45", "strat120"], default=None, help="optional subset from train/")
    ap.add_argument("--train-dir", type=Path, default=root / "train")
    ap.add_argument("--out-dir", type=Path, help="output parent directory (creates gap_0p5/, gap_3/, ...)")
    ap.add_argument("--gaps", type=str, default="0.2,0.5,1.5,2.0,3.0", help="comma-separated gap values in mm")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()

    if args.self_test:
        print("gen_gap_variants self-test PASSED")
        return 0
    if args.out_dir is None or (args.input_dir is None and args.select is None):
        ap.error("specify --out-dir and either --input-dir or --select")

    gaps = [float(x.strip()) for x in args.gaps.split(",") if x.strip()]
    if any(g < 0.0 for g in gaps):
        ap.error("all gaps must be >= 0")

    if args.select is not None:
        sys.path.insert(0, str(Path(__file__).resolve().parent))
        import floor_report  # type: ignore

        if args.select == "hard45":
            names = sorted(floor_report.HARD45_NAMES)
        else:
            names = floor_report.select_strat120(floor_report.ORACLE_BASELINE)
        files = [args.train_dir / fn for fn in names if (args.train_dir / fn).exists()]
    else:
        files = sorted(args.input_dir.glob("*.json"))

    if not files:
        print("ERROR: no input JSON files found", file=sys.stderr)
        return 1

    created = write_gap_variants(files, args.out_dir, gaps)
    for g, d in created.items():
        print(f"Generated {len(files)} files with gap={g:g} mm -> {d}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
