"""Summarize win sources per CI trace log: Stage 1C variant, Stage 1 winner, Stage 2 level winners + seed origin."""
import re, sys, glob, collections, os, csv
RV = re.compile(r"\[trace\] s1c_var n=(\d+) var=(\d+) with_ext=(\w+)")
RS1C = re.compile(r"\[trace\] stage1c lattice n=(\d+)")
RS1 = re.compile(r"\[trace\] stage1 n=(\d+)")
RSV = re.compile(r"\[trace\] seed_vars n=(\d+) best_var=(-?\d+) best_var_mx=(\S+) best_ext=(-?\d+) best_ext_mx=(\S+) n_vars=(\d+) cand0_mx=(\S+)")
RL = re.compile(r"\[trace\] level n=(\d+) epoch=(\d+) solved=true .*\| winner=(\S+)")
RT = re.compile(r"\[trace\] stage2 tail-box instant append n=(\d+) -> (\d+)")
def seed_origin(sv):
    if sv is None: return "no_seed_line"
    bv, bvmx, be, bemx, c0 = int(sv[1]), float(sv[2]), int(sv[3]), float(sv[4]), float(sv[6])
    if bv < 0 or c0 + 0.05 < bvmx: return "non_lattice"
    return "lattice_ext" if bv >= 22 else "lattice_classic"
out = []
for f in sorted(glob.glob(sys.argv[1] + "/**/*.trace.log", recursive=True)):
    name = os.path.basename(f).replace(".trace.log", ".json")
    var = s1c_n = s1_n = None; sv_by_n = {}; wins = []
    for line in open(f, encoding="utf-8", errors="replace"):
        if m := RV.search(line): var = (int(m[1]), int(m[2]), m[3])
        elif m := RS1C.search(line): s1c_n = int(m[1])
        elif m := RS1.search(line): s1_n = int(m[1])
        elif m := RSV.search(line): sv_by_n[int(m[1])] = m.groups()
        elif m := RL.search(line):
            n, w = int(m[1]), m[3]
            wins.append((n, w, seed_origin(sv_by_n.get(n)) if w.startswith("Seed") or w == "LatticeSeed" else ""))
        elif m := RT.search(line): wins.append((int(m[2]), "TailBox", ""))
    s1_src = "stage1c" if s1c_n is not None and s1c_n == s1_n else "other"
    out.append(dict(file=name, s1_n=s1_n, s1_src=s1_src, s1c_var=var[1] if var else "", s1c_with_ext=var[2] if var else "",
                    wins=";".join(f"{n}|{w}|{o}" for n, w, o in wins),
                    s1c_ext_any=bool(sv_by_n) and any(int(v[3]) >= 0 for v in sv_by_n.values())))
with open(sys.argv[2], "w", newline="") as fp:
    w = csv.DictWriter(fp, fieldnames=list(out[0])); w.writeheader(); w.writerows(out)
C = collections.Counter
print("files", len(out))
print("stage1 source:", C(r["s1_src"] for r in out))
print("s1c winning var kind:", C(("ext" if int(r["s1c_var"]) >= 22 else "classic") if r["s1c_var"] != "" else "none" for r in out),
      "| ext probed:", C(r["s1c_with_ext"] for r in out))
lw = [x.split("|") for r in out for x in r["wins"].split(";") if x]
print("stage2 level wins:", len(lw), C(w for _, w, _ in lw).most_common())
print("seed origin of Seed*/LatticeSeed wins:", C(o for _, w, o in lw if o).most_common())
print("levels where an ext variant packed at all:", sum(1 for r in out if r["s1c_ext_any"]), "files")
