"""PCBCraft CLI-only schematic, ECO, routing and project verification. All dimensions +Y up, mm."""

import json, os, subprocess, sys
from collections import Counter
from pathlib import Path
from freeze import caps, dump, gpio, pins, refs, requirements, rules
from library import active_parts

if not __debug__:
    raise SystemExit("Validation requires Python assertions.")

pcb = os.environ.get("PCB", "pcb")
arg = sys.argv[1:]
if set(arg) - {"--verify-only", "--raw", "--save"}:
    sys.exit("Unexpected argument")
part_ids = active_parts()
assert set(part_ids) == set(refs)
stage = Path(os.environ.get("S31_OUT", "current"))
if "--verify-only" not in arg:
    stage = Path(os.environ.get("S31_OUT", "rebuild"))
    if stage.exists():
        sys.exit("Please choose an unused S31_OUT directory")
    stage.mkdir(parents=True)
if "--verify-only" in arg and not stage.is_dir():
    sys.exit("Saved target is missing")
src = Path("requirements.json")
v = json.loads(src.read_text())
assert v == requirements
lock = Path("plan.json")
frozen = json.loads(lock.read_text())
verified_plan = json.loads(
    subprocess.check_output([pcb, "project", "plan", "--params", "@" + str(src)])
)
assert frozen == verified_plan, "The frozen plan does not match the requirements"
assert frozen["plan"] == dict(exempt_layers={}, **v)
print("Preflight plan", frozen["plan_sha256"])


def save(name, val):
    (stage / name).write_text(dump(val))


def nm(d):
    return round(d * 1e6)


def pos(x, y):
    return dict(x=nm(x), y=nm(y))


def point(o):
    return o["x"] / 1e6, o["y"] / 1e6


def check():
    request = dict(v, expected_plan_sha256=frozen["plan_sha256"], path=str(stage / "S31"))
    save("verify.json", request)
    run = subprocess.run(
        [pcb, "project", "verify", "--params", "@" + str(stage / "verify.json")],
        stdout=subprocess.PIPE,
    )
    if not run.stdout:
        sys.exit(run.returncode or 1)
    rep = json.loads(run.stdout)
    save("verification.json", rep)
    print("Verification", rep["status"], rep["blockers"])
    bas = rep["baseline"]
    print("Appearance", bas["aesthetics"]["score"], bas["acceptance"])
    print(
        "Simulation",
        [
            (c["name"], c["status"], c.get("error") or [round(m["value"], 4) for m in c["metrics"]])
            for c in bas["simulation"]["cases"]
        ],
    )
    print("Copper", [(l["layer"], round(l["coverage"], 3)) for l in bas["copper_pour"]["layers"]])
    print("Netlist", rep["missing_or_disconnected_nets"], rep["mismatched_pins"])
    if run.returncode != 0 or not rep["passed"] or rep["stages"]["fabrication"] != "PASS":
        sys.exit("HOLD")


if "--verify-only" in arg:
    check()
    sys.exit()
proc = subprocess.Popen(
    [pcb, "design", "--batch"], text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE
)


def call(method, **params):
    proc.stdin.write(json.dumps(dict(method=method, params=params)) + "\n")
    proc.stdin.flush()
    obj = json.loads(proc.stdout.readline())
    if "error" in obj:
        print(method, str(params)[:600])
        raise Exception(obj["error"][:1200])
    return obj["result"]


def objects():
    return call("document.get")["data"]["objects"]


def add(rows):
    return call("object.add_many", objects=rows)


call("document.new", kind="sch", name="S31 Wired.SchDoc")
coords = {}


def place(ref, value, sch, at, rot=0):
    call("parts.place", part_id=part_ids[ref], reference=ref, value=value, **pos(*sch))
    coords[ref] = dict(**pos(*at), rotation=rot)


place("U1", "ESP32-S31NRV16", (0, 0), (0, 0))
place("U2", "W25Q64JVSSIQ", (68, 39), (4.4, -12.105))
place("J1", "3V3 + UART", (-68, 47), (0, 15.75))
place("J2", "Expansion", (-68, 27), (-15.75, -3.05))
place("J3", "OTG probe 1mm", (-68, 10), (15.75, -2.10))
place("Y1", "40MHz 10ppm CL10pF", (-68, -7), (-4.425, 9))
place("L1", "24nH", (-68, -20), (-3.3, 5.55), 90)
place("L2", "2nH 500mA", (-68, -30), (-9.1, 3.35))
place("D1", "3V3 ESD", (-68, -40), (-9.55, 13.3), 180)
rr = [
    (2.15, -5.65, -90),
    (2.75, -5.65, -90),
    (4.725, -5.65, -90),
    (6.25, -4.55, 0),
    (6.25, -3.8, 0),
    (4.15, 8.5, 90),
    (-7.65, 1.33, 180),
    (-0.45, 8.5, 90),
    (0.35, 8.5, 90),
    (6.0, -0.525, 0),
]
for i, (x, y, rot) in enumerate(rr, 1):
    place(
        f"R{i}",
        "0R" if i <= 5 else "499R" if i == 6 else "10k",
        (66, 19 - (i - 1) * 8),
        (x, y),
        rot,
    )
cc = [
    (-7.15, 8.3, 180),
    (-3.525, 11.50, 90),
    (-6.4, 13.3, 0),
    (-5.83, -0.425, 180),
    (6.35, -2.93, 0),
    (6.05, 1.225, 0),
    (2.275, 5.83, 90),
    (-1.95, 6.43, 90),
    (-1.95, 8.65, -90),
    (-4.65, 6.43, 90),
    (-5.50, 6.43, 90),
    (-12.05, 3.6, 90),
    (-10.65, 3.56, 90),
    (-7.65, 5.56, 90),
    (-7.65, 3.56, 90),
    (-6.40, 3.6, 90),
    (-0.175, -5.83, -90),
    (-1.075, -5.83, -90),
    (0.725, -5.83, -90),
    (-1.975, -5.83, -90),
    (3.70, -6.10, -90),
    (3.70, -8.25, 90),
    (8.2, -8.35, 90),
    (9.3, -8.35, 90),
    (-6.4, 0.85, -90),
]
for i, (x, y, rot) in enumerate(cc, 1):
    value = caps[i - 1][1]
    place(
        f"C{i}",
        value,
        (116 + 51 * ((i - 1) // 13), 50 - 8 * ((i - 1) % 13)),
        (x, y),
        rot,
    )
assert set(coords) == set(refs)
labels = []
for comp in objects():
    if comp["type"] != "component":
        continue
    for pin in comp["pins"]:
        key = comp["name"] + "-" + pin["number"]
        x, y = comp["x"] + pin["x"], comp["y"] + pin["y"]
        if key not in pins:
            assert comp["name"] == "U1"
            labels.append(dict(type="no_connect", x=x, y=y))
            continue
        net = pins[key]
        x2 = x + (1 if pin["x"] > 0 else -1) * 2540000
        labels += [
            dict(type="wire", x=x, y=y, x2=x2, y2=y),
            dict(
                type="power" if net in ["GND", "3V3", "VDDA_RF"] else "net_label",
                name=net,
                x=x2,
                y=y,
            ),
        ]
add(labels)
erc = call("sheet.erc")
print(erc)
assert erc["valid"] and not erc["diagnostics"]
call("sheet.to_pcb", layer_count=4)
call("board.outline", w=36000000, h=36000000, radius=1800000, board_thickness_nm=1600000)
layers = [
    dict(name=layer, role=role, copper_nm=35000, er=4.25, z_nm=dep)
    for (layer, role, dep) in [
        ("F.Cu", "signal", 0),
        ("In1.Cu", "ground", 122500),
        ("In2.Cu", "power", 1477500),
        ("B.Cu", "signal", 1600000),
    ]
]
call("board.set_stackup", layers=layers, board_thickness_nm=1600000)
call("document.rules", rules=rules)
call(
    "object.update_many",
    updates=[
        dict(id=o["id"], changes=coords[o["name"]]) for o in objects() if o["type"] == "footprint"
    ],
)
obs = objects()
pads = {o["name"]: o for o in obs if o["type"] == "pad"}
assert {k: o["net"] for k, o in pads.items() if o["net"]} == pins
save(
    "pads.json",
    {
        k: [p["net"], *point(p), p["w"] / 1e6, p["h"] / 1e6, p.get("rotation", 0)]
        for k, p in pads.items()
    },
)


def desc(o):
    if not o:
        return ""
    return str(
        (
            o.get("name") or o.get("net"),
            o["type"],
            point(o),
            o.get("x2", 0) / 1e6,
            o.get("y2", 0) / 1e6,
        )
    )


def drc():
    r = call("board.drc")
    save("drc.json", r)
    errs = r.get("diagnostics", [])
    print("DRC", r["valid"], r["unconnected_count"], len(errs), Counter(e["code"] for e in errs))
    obj = {o["id"]: o for o in objects()}
    for e in errs:
        if e["code"] in ["UNCONNECTED", "UNROUTED", "AIRWIRE"]:
            continue
        print(
            e["code"],
            e["message"],
            desc(obj.get(e.get("object_id"))),
            desc(obj.get(e.get("related_id"))),
        )


if "--place" in arg:
    drc()
    sys.exit()
# The drawing is specified pin by pin and checked against the native ECO geometry.
copper = []


def pt(p, net):
    if type(p) == str:
        assert pins[p] == net, (p, net, pins[p])
        return point(pads[p])
    return p


F = "F.Cu"
I = "In2.Cu"
B = "B.Cu"


def tr(net, w, *chain, layer=F):
    path = [pt(p, net) for p in chain]
    for (x, y), (u, v) in zip(path, path[1:]):
        dx, dy = abs(nm(x - u)), abs(nm(y - v))
        assert dx == dy or dx * dy == 0, (net, x, y, u, v)
        assert max(dx, dy) > 0, (net, x, y, u, v)
        copper.append(
            dict(type="track", net=net, layer=layer, **pos(x, y), x2=nm(u), y2=nm(v), width=nm(w))
        )


def via(net, x, y, d=0.50, h=0.26):
    copper.append(
        dict(
            type="via",
            net=net,
            **pos(x, y),
            layer=F,
            end_layer=B,
            via_type="through",
            diameter=nm(d),
            drill=nm(h),
        )
    )
    return x, y


def g(x, y):
    return via("GND", x, y)


def gs(pin, x, y):
    tr("GND", 0.26, pin, g(x, y))


def pwr(x, y):
    return via("3V3", x, y, 0.54, 0.30)


# U1 centre pad, filled and capped vias intended. Vendor paste windowing review mandatory.
for x in [-2, 0, 2]:
    for y in [-2, 0, 2]:
        g(x, y)
# Four local supply pins, each a distinct bypass loop returned to the central EP.
tr("3V3", 0.22, "U1-11", pwr(-4.70, -0.175), (-4.95, -0.425), "C4-1")
tr("3V3", 0.19, "U1-43", (5.565, -2.625), "C5-1")
tr("3V3", 0.22, "U1-54", pwr(4.70, 1.225), "C6-1")
tr("3V3", 0.22, "U1-64", pwr(2.275, 4.7), "C7-1")
pwr(5.20, -2.78)
gs("C4-2", -5.45, 0.435)
gs("C5-2", 7.55, -2.93)
gs("C6-2", 6.53, 0.36)
gs("C7-2", 4.1, 6.31)
# Power entrance protected by D1, C3 and a two-via feed to inner copper.
tr("3V3", 0.80, "J1-1", (-7.62, 15.00), (-7.20, 14.58), "C3-1", "D1-1")
for x in [-7.20, -8.70]:
    tr("3V3", 0.50, (x, 13.3), pwr(x, 12.2))
tr("3V3", 0.80, (-8.70, 12.2), (-7.20, 12.2), layer=I)
tr(
    "3V3",
    0.80,
    (-8.70, 12.2),
    (-9.40, 11.5),
    (-9.40, 5.2),
    (-8.9, 4.7),
    (-3.925, 4.7),
    (-1.7, 4.7),
    (2.275, 4.7),
    (3.50, 4.7),
    (4.70, 3.50),
    (4.70, 1.225),
    (4.70, -2.28),
    (5.20, -2.78),
    layer=I,
)
tr("3V3", 0.50, (-8.90, 4.70), (-8.90, 2.67), (-9.58, 2.67), layer=I)
tr("3V3", 0.30, (-8.90, 2.67), (-8.90, 1.28), (-8.13, 0.51), layer=I)
tr("3V3", 0.30, (-8.13, 0.51), (-7.445, -0.175), (-4.70, -0.175), layer=I)
tr("3V3", 0.30, (4.70, -0.525), (7.18, -0.525), layer=I)
# VDDA3/4 at the QFN share a 0.52 mm approach close to the pads.
tr("3V3", 0.54, "C12-1", (-10.93, 2.80), "C13-1", (-10.38, 3.35), "L2-1")
tr("3V3", 0.54, "L2-1", pwr(-9.58, 2.67))
tr("3V3", 0.24, "L2-1", (-9.58, 4.51), (-9.01, 5.08), "C14-1")
tr("VDDA_RF", 0.52, "L2-2", (-7.92, 3.35), "C15-1", (-7.37, 2.8), "C16-1", (-4.875, 2.8))
tr("VDDA_RF", 0.21, "U1-2", (-4.7, 2.975), (-4.875, 2.8))
tr("VDDA_RF", 0.21, "U1-3", (-4.7, 2.625), (-4.875, 2.8))

# Analog and crystal, including the mandatory 24 nH series inductor.
tr("3V3", 0.20, "U1-80", (-3.325, 4.35), (-4.65, 5.675), "C10-1", "C11-1")
tr("3V3", 0.30, pwr(-3.925, 4.95), (-3.925, 4.7), layer=I)
tr("3V3", 0.20, "U1-77", (-2.275, 5.20), (-1.95, 5.525), "C8-1")
tr("3V3", 0.22, "C8-1", (-1.35, 6.55), (-1.35, 8.53), "C9-1")
pwr(-2.125, 5.285)
tr("3V3", 0.25, (-2.125, 5.285), (-2.125, 4.70), layer=I)
tr("XT_OUT", 0.15, "U1-79", (-2.975, 4.65), (-3.3, 4.975), "L1-1")
tr("XT_L", 0.15, "L1-2", (-3.3, 6.6), (-4.40, 7.70), (-4.725, 7.70), "Y1-1", "C1-1")
tr("XT_IN", 0.15, "U1-78", (-2.625, 8.8), "Y1-3", "C2-1")
# UART0 and download straps. Boot asserted on J1.4 while resetting J1.3.
tr("BOOT", 0.15, "U1-76", (-1.925, 4.72), (-0.45, 6.195), "R8-1")
tr("BOOT", 0.15, "R8-1", (-1.04, 8.61), (-1.04, 11.50), (0, 12.54), "J1-4")
tr("DL_SEL", 0.15, "U1-75", (-1.575, 4.62), (0.35, 6.545), "R9-1")
tr("3V3", 0.25, "R8-2", "R9-2", pwr(1.02, 8.98))
tr("3V3", 0.30, (1.02, 8.98), (1.02, 4.70), layer=I)
tr("RXD", 0.15, "U1-74", (-1.225, 4.52), (1.55, 7.295), (1.55, 10.2), (2.54, 11.19), "J1-5")
tr("TX_SRC", 0.15, "U1-73", (-0.875, 4.42), (1.725, 7.02), (3.15, 7.02), "R6-1")
tr("TXD", 0.15, "R6-2", (4.15, 10.20), (5.08, 11.13), "J1-6")
tr("FLASH_3V3", 0.15, "U1-49", "R10-1")
tr("3V3", 0.25, "R10-2", pwr(7.18, -0.525))
tr("RESET", 0.15, "U1-4", (-4.40, 2.275), (-5.345, 1.33), "C25-1", "R7-1")
tr("3V3", 0.25, "R7-2", pwr(-8.13, 0.51))
vreset = via("RESET", -7.17, 0.48)
tr("RESET", 0.15, "R7-1", vreset)
tr("RESET", 0.15, vreset, (-7.17, 10.2), (-2.54, 14.83), "J1-3", layer=B)
# VDD_PSRAM, the 1.8 V output feeds two dedicated 100 nF + 1 uF pairs.
tr("VDD_PSRAM", 0.22, "U1-30", "C17-1")
tr("VDD_PSRAM", 0.22, "U1-34", (1.225, -4.85), "C19-1")
tr("VDD_PSRAM", 0.22, "U1-35", "U1-34")
tr("VDD_PSRAM", 0.30, "C20-1", "C18-1", "C17-1", "C19-1")
# SPI power and individually adjustable QSPI fanout.
tr("VDD_SPI", 0.22, "U1-39", (2.975, -4.40), (3.70, -5.125), "C21-1")
va = via("VDD_SPI", 3.40, -4.925, 0.425, 0.20)
vb = via("VDD_SPI", 3.70, -9.4)
vc = via("VDD_SPI", 6.4, -10.20)
tr("VDD_SPI", 0.30, va, (3.05, -5.275), (3.05, -8.75), vb, layer=I)
tr("VDD_SPI", 0.30, vb, (5.60, -9.4), vc, layer=I)
tr("VDD_SPI", 0.25, "C22-1", vb)
tr("VDD_SPI", 0.30, vc, "U2-8", (7.8, -9.23), "C23-1", "C24-1")
tr("FLASH_CS", 0.15, "U1-36", (1.925, -4.8), (1.55, -5.175), (1.55, -9.65), "U2-1")
tr("Q_SRC", 0.15, "U1-37", (2.275, -5.00), (2.15, -5.125), "R1-1")
tr("WP_SRC", 0.15, "U1-38", (2.625, -4.65), (2.75, -4.775), "R2-1")
tr("HD_SRC", 0.15, "U1-40", (3.325, -4.0), "R3-1")
tr("CLK_SRC", 0.15, "U1-41", (4.45, -3.325), (5.675, -4.55), "R4-1")
tr("D_SRC", 0.15, "U1-42", (4.72, -2.975), (5.545, -3.80), "R5-1")
tr("FLASH_Q", 0.15, "R1-2", (2.15, -10.82), (1.50, -11.47), "U2-2")
tr("FLASH_WP", 0.15, "R2-2", (2.75, -11.49), (1.50, -12.74), "U2-3")
tr("FLASH_HD", 0.15, "R3-2", (4.725, -10.195), (6.00, -11.47), "U2-7")
tr(
    "FLASH_CLK",
    0.15,
    "R4-2",
    (8.90, -4.55),
    (10.50, -6.15),
    (10.50, -11.45),
    (9.21, -12.74),
    "U2-6",
)
tr("FLASH_D", 0.15, "R5-2", (9.15, -3.8), (11.25, -5.9), (11.25, -11.95), (9.19, -14.01), "U2-5")
# Differential probe, 0.18 mm traces / 0.17 mm gap with symmetric fanout.
tr("USB_DP", 0.18, "U1-44", (13.5, -2.275), (13.825, -2.6), "J3-3")
tr("USB_DM", 0.18, "U1-45", (13.5, -1.925), (13.825, -1.6), "J3-2")
# GPIO handoff to 2.54 mm header.
for i, (x, y) in enumerate([(-8.7, -1.225), (-9.4, -1.575), (-8.9, -1.925), (-7.4, -2.275)]):
    name = "J2-" + str(i + 2)
    dst = point(pads[name])[1]
    tr(f"GPIO{i+8}", 0.15, f"U1-{14+i}", (x, y), (x - abs(y - dst), dst), name)

# Additional ground stitches and short returns. All other return legs are solid pours.
for x in [-15, -10, -5, 0, 5, 10, 15]:
    for y in [-17.12, 17.12]:
        if y < 0 or abs(x) > 8:
            g(x, y)
for y in [-14, -10, -6, 0, 3, 6, 10, 14]:
    for x in [-17.12, 17.12]:
        g(x, y)
for x, y in [
    (-7.95, 9.10),
    (-6.55, 7.10),
    (-5.35, 10.8),
    (-3.50, 7.55),
    (-6.05, 7.47),
    (-3.50, 13.0),
    (-6.55, 5.65),
    (-7.65, 6.77),
    (-6.26, 12.37),
    (-10.7, 6.8),
    (-10.95, 13.3),
    (-1.95, 7.54),
    (0.725, -7.05),
    (-0.175, -7.05),
    (-1.075, -7.05),
    (-1.975, -7.05),
    (-3.2, -5.2),
    (3.7, -7.175),
    (0.8, -14.94),
    (8.2, -7.0),
    (9.3, -7.0),
    (5.6, -6.7),
    (8.6, -1.15),
    (10.6, -1.15),
    (12.6, -1.15),
    (7.5, -1.15),
    (13, -3.05),
    (14.40, -3.10),
    (14, -0.9),
    (9.5, 2),
    (12, 2),
    (-8.8, -5),
    (-10.0, -6.0),
    (-13, -8),
    (-7.6, -7.6),
]:
    g(x, y)


def ink(x, y, text, size=0.72, layer="F.SilkS"):
    copper.append(
        dict(
            type="text",
            text=text,
            **pos(x, y),
            size=nm(size),
            thickness=nm(size * 0.15),
            layer=layer,
        )
    )


for i, label in enumerate(["3V3", "G", "EN", "BT", "RX", "TX", "G"]):
    ink((i - 3) * 2.54, 17.18, label, 0.64)
for i, label in enumerate(["G", "IO8", "IO9", "IO10", "IO11", "G"]):
    ink(-13.15, -3.05 - (i - 2.5) * 2.54, label, 0.68)
ink(12.35, 0.07, "USB HS", 0.60)
ink(12.35, -4.25, "D- / D+", 0.60)
ink(-9.45, -11.6, "S31", 2.7)
ink(-9.45, -14.40, "WIRED  /  16 + 8", 0.74)
ink(-9.45, -15.9, "3V3 INPUT ONLY", 0.68)
ink(4.40, -15.53, "QUAD NOR 8 MB", 0.68)
ink(12.6, -15.53, "A1", 0.70)
ink(-7.15, -8.8, "PCBCraft", 0.92)
ink(11.75, 11.9, "UART0", 1.05)
ink(11.75, 10.35, "3V3 LOGIC", 0.70)
ink(11.75, 8.65, "BOOT LOW", 0.70)
ink(11.75, 7.35, "RESET LOW", 0.70)
ink(11.75, 5.20, "NO RF", 0.82)
ink(-13.48, 11.2, "40 MHz", 0.76)
ink(-13.48, 9.72, "XTAL", 0.76)
ink(-4.46, 4.44, "*", 0.68)
ink(-0.42, -10.2, "*", 0.68)
add(copper)
if "--raw" in arg:
    drc()
    sys.exit()
print(
    "Teardrop",
    str(
        call(
            "board.teardrops",
            nets=gpio + ["RESET", "TXD", "RXD", "BOOT"],
            targets="pads",
            length=420000,
            width_ratio=0.70,
        )
    )[:300],
)
for l in ["In1.Cu", "In2.Cu", "B.Cu", "F.Cu"]:
    print(
        "Pour",
        l,
        call(
            "board.pour",
            layer=l,
            net="GND",
            clearance=165000,
            remove_islands=True,
            **(
                dict(
                    thermal=dict(
                        pads="through", vias="solid", gap=180000, width=240000, spokes=4, angle=45
                    )
                )
                if l == "B.Cu"
                else {}
            ),
        ),
    )
call("board.pour")
drc()
a = call("board.connectivity")
save("connectivity.json", a)
print("Airwires", str(a["airwires"])[:1000])
if "--save" in arg:
    path = stage / "S31"
    call("project.save", path=str(path), all=True)
    print("Project", path)
    check()
