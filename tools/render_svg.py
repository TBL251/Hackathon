#!/usr/bin/env python3
"""Render fabric-nest input + output JSON to an SVG (flips y-axis so (0,0) is bottom-left)."""

import argparse
import colorsys
import json
import math
from pathlib import Path


def _set_color(sid: int) -> str:
    # Pieces of one set span the whole sheet, so every set borders every other: give each set its own hue.
    # Golden-angle steps keep consecutive ids far apart; lightness cycles to separate hues that come close.
    r, g, b = colorsys.hls_to_rgb(sid * 137.508 % 360 / 360, (0.38, 0.50, 0.30)[sid % 3], 0.70)
    return f"#{round(r * 255):02x}{round(g * 255):02x}{round(b * 255):02x}"


def _poly_area(verts) -> float:
    return 0.5 * abs(sum(verts[i][0] * verts[i - 1][1] - verts[i - 1][0] * verts[i][1] for i in range(len(verts))))


def render_svg(prob: dict, sol: dict) -> str:
    length = float(prob["L"])
    width = float(prob["W"])
    radii = {p["id"]: float(p["radius"]) for p in prob["pieces"] if "radius" in p}

    placements = sol.get("placements", [])
    set_ids = sorted({pl["set_id"] for pl in placements})
    n_sets = len(set_ids)

    set_area = sum(
        int(p["quantity"]) * (math.pi * float(p["radius"]) ** 2 if "radius" in p else _poly_area(p["vertices"]))
        for p in prob["pieces"]
    )
    util = n_sets * set_area / (length * width) if length * width > 0 else 0.0
    used_max_x = max(
        (max(x for x, _ in pl["vertices"]) if pl.get("vertices") else pl["center"][0] + radii.get(pl["piece_id"], 0.0)
         for pl in placements),
        default=0.0,
    )

    pad = 40.0
    top = 80.0  # room for a title readable at 1600 px wide
    vw = length + 2 * pad
    vh = width + pad + top

    lines = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {vw:.1f} {vh:.1f}" '
        f'width="1600" height="{round(1600 * vh / vw)}">',
        f'  <rect x="0" y="0" width="{vw:.1f}" height="{vh:.1f}" fill="#f8fafc"/>',
        f'  <text x="{pad:.1f}" y="56" font-family="monospace" font-size="48" fill="#0f172a">'
        f'{int(length)}x{int(width)} mm | n={n_sets} | util={util * 100:.2f}% | used_max_x={used_max_x:.1f} '
        f'| tail={length - used_max_x:.1f} mm | placements={len(placements)}</text>',
        f'  <g transform="translate({pad:.1f},{top:.1f})">',
        f'    <rect x="0" y="0" width="{length:.1f}" height="{width:.1f}" fill="#ffffff" stroke="#0f172a" stroke-width="3"/>',
    ]

    for pl in placements:
        sid = int(pl["set_id"])
        color = _set_color(sid)
        pid = pl["piece_id"]
        if "vertices" in pl and pl["vertices"] is not None:
            pts_str = " ".join(f"{x:.4f},{(width - y):.4f}" for x, y in pl["vertices"])
            lines.append(
                f'    <polygon points="{pts_str}" fill="{color}" fill-opacity="0.35" '
                f'stroke="{color}" stroke-width="1.8"><title>set {sid}: {pid}</title></polygon>'
            )
        elif "center" in pl and pl["center"] is not None:
            cx, cy = pl["center"]
            r = radii.get(pid, 1.0)
            lines.append(
                f'    <circle cx="{cx:.4f}" cy="{(width - cy):.4f}" r="{r:.4f}" '
                f'fill="{color}" fill-opacity="0.35" stroke="{color}" stroke-width="1.8">'
                f'<title>set {sid}: {pid} (r={r:.0f})</title></circle>'
            )

    lines.append(
        f'    <line x1="{used_max_x:.1f}" y1="0" x2="{used_max_x:.1f}" y2="{width:.1f}" '
        f'stroke="#ef4444" stroke-width="6" stroke-dasharray="30,20"/>'
    )
    # Mark (0,0) at bottom-left
    lines.append(f'    <circle cx="0" cy="{width:.1f}" r="8" fill="#ef4444"/>')
    lines.append("  </g>")
    lines.append("</svg>\n")
    return "\n".join(lines)


def main():
    ap = argparse.ArgumentParser(description="Render input + output JSON to SVG")
    ap.add_argument("input_json", type=Path)
    ap.add_argument("output_json", type=Path)
    ap.add_argument("output_svg", type=Path)
    args = ap.parse_args()

    prob = json.loads(args.input_json.read_text(encoding="utf-8"))
    sol = json.loads(args.output_json.read_text(encoding="utf-8"))
    svg = render_svg(prob, sol)
    args.output_svg.parent.mkdir(parents=True, exist_ok=True)
    args.output_svg.write_text(svg, encoding="utf-8")
    print(f"Wrote SVG to {args.output_svg}")


if __name__ == "__main__":
    main()
