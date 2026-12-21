"""Conservative independent screening against pad extents and package envelopes.
Units are mm. Endpoint contacts and the planned 3x3 filled EP vias are treated explicitly."""

import json, math, itertools, sys, os
from pathlib import Path

stage = Path(sys.argv[1] if len(sys.argv) > 1 else os.environ.get("S31_OUT", "current"))
objects = json.loads((stage / "S31" / "S31 Wired.PcbDoc").read_text())["data"]["objects"]


def by_kind(name):
    return [o for o in objects if o["type"] == name]


def center(o):
    return o["x"] / 1e6, o["y"] / 1e6


def box(p):
    lib = p.get("library")
    # Use the broadest footprint/body projection for each orthogonal dimension.
    extra = {
        "NOR-SOIC8-208": (8.45, 5.4),
        "XTAL-2520": (2.8, 2.26),
        "S31-QFN80-8x8-P035-EP65": (8.5, 8.5),
        "C_0402": (1.50, 0.64),
        "C_0603": (2.46, 0.95),
        "L_0402": (1.50, 0.64),
        "R_0402": (1.50, 0.64),
        "UART-1x7": (17.78, 2.54),
        "GPIO-1x6": (2.54, 15.24),
    }
    width, height = extra.get(lib, (0, 0))
    w = max(width, p["w"] / 1e6)
    h = max(height, p["h"] / 1e6)
    assert p.get("rotation", 0) % 90 == 0
    if p.get("rotation", 0) % 180 == 90:
        w, h = h, w
    return *center(p), w, h


bodies = []
for a, b in itertools.combinations(by_kind("footprint"), 2):
    x, y, w, h = box(a)
    i, j, u, v = box(b)
    gap = max(abs(i - x) - (w + u) / 2, abs(j - y) - (h + v) / 2)
    bodies.append(dict(pair=[a["name"], b["name"]], gap_mm=round(gap, 6)))
holes = []
ep = []
for via in by_kind("via"):
    i, j = center(via)
    for pad in by_kind("pad"):
        x, y, w, h = box(pad)
        gap = (
            math.hypot(max(0, abs(i - x) - w / 2), max(0, abs(j - y) - h / 2)) - via["drill"] / 2e6
        )
        if pad["name"] == "U1-81" and gap < 0 and via["net"] == "GND":
            ep.append([i, j])
            continue
        holes.append(dict(via_xy_mm=[i, j], pad=pad["name"], gap_mm=round(gap, 6)))
out = dict(
    assumptions="Rectangular footprint union including SMD land extents, nominal unplated hole radius for clearance, excluding intentional GND holes on EP81.",
    body_pairs=len(bodies),
    nearest_body=min(bodies, key=lambda obj: obj["gap_mm"]),
    hole_pairs=len(holes),
    nearest_hole=min(holes, key=lambda obj: obj["gap_mm"]),
    planned_filled_capped_ep_vias=ep,
)
print(out)
assert (
    out["nearest_body"]["gap_mm"] >= 0.15 and out["nearest_hole"]["gap_mm"] >= 0.15 and len(ep) == 9
)
(stage / "geometry.json").write_text(json.dumps(out, indent=2) + "\n")
