"""Headless PCBCraft ↔ CircuitCraft regression with disposable parts and SPICE data.

From PCBCraft with the two repositories side by side:
  cargo build --locked -p pcb-cli --features library-sandbox
  cargo build --release --locked --manifest-path ../circuitcraft/Cargo.toml
  python3 tools/check_circuitcraft.py
"""
import argparse
import hashlib
import json
import math
import os
import shutil
import subprocess
import tempfile
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
EXE = ".exe" if os.name == "nt" else ""
RC = {"references": ["R1", "C1"], "drive": "VDD", "ground": "GND",
      "probes": {"voltage": "RESET", "current": "R1"}}
R = 10_000
TAU = R * 100e-9
LED = "LED_0603"
MOS = "TEST_NMOS"
SUBCKT = b""".subckt TestLED A K
Dled A K clamp
.model clamp D(IS=1e-12 N=1.5)
.ends TestLED
"""
MOS_SUBCKT = b""".subckt TestNMOS D G S
Xcore D G S ChannelCore
.ends TestNMOS
.subckt ChannelCore D G S
M1 D G S S channel W=1u L=1u
.model channel NMOS(LEVEL=1 KP=1m VTO=1 LAMBDA=0)
.ends ChannelCore
"""
MOS_OVERLAP = b""".subckt GateOverlap D G S
RG G gate 10k
M1 D gate S S channel W=10u L=2u
.model channel NMOS(LEVEL=1 KP=100u VTO=1 CGSO=2n CGDO=1n CGBO=0.5n)
.ends GateOverlap
"""


def check(valid, message):
    if not valid:
        raise AssertionError(message)


def fixture(run, home):
    library = str(home / "Test.IntLib")
    full = home / "RC.SchDoc"
    branch = home / "Loaded.SchDoc"
    stage = home / "Stage.SchDoc"
    rows = []

    def add(method, **params):
        rows.append({"method": method, "params": params})

    def place(part, ref, y, positive, negative):
        add("parts.place", part_id=part, reference=ref, x=0, y=y)
        add("object.add_many", objects=[
            {"type": "net_label", "name": positive, "x": -5_080_000, "y": y},
            {"type": "net_label", "name": negative, "x": 5_080_000, "y": y},
        ])

    # Generic templates have no MPN. Use synthetic symbols and test-only
    # identities, reusing the built-in footprints for two-terminal devices.
    items = []
    for part, prefix, value, names in [("R_0603", "R", "10kΩ", "12"),
                                       ("C_0603", "C", "100nF", "12"),
                                       (LED, "D", "LED", "KA"), (MOS, "M", "NMOS", "GSD")]:
        path = home / (part + ".kicad_sym")
        pins = "".join(f'(pin passive line (name "{name}") (number "{n}"))'
                       for n, name in enumerate(names, 1))
        path.write_text(f'''(kicad_symbol_lib (version 20231120)
          (symbol "{part}" (property "Reference" "{prefix}") (symbol "{part}_1_1" {pins})))''',
                        encoding="utf-8")
        land = {"footprint_part_id": part}
        if part == MOS:
            footprint = home / "Test.kicad_mod"
            footprint.write_text('''(footprint "Test"
              (pad "1" smd rect (at -1 -1) (size 1 0.6) (layers "F.Cu" "F.Mask"))
              (pad "2" smd rect (at -1 1) (size 1 0.6) (layers "F.Cu" "F.Mask"))
              (pad "3" smd rect (at 1 0) (size 1 0.6) (layers "F.Cu" "F.Mask")))''',
                                 encoding="utf-8")
            land = {"footprint_path": str(footprint)}
        items.append({"part_id": part, "format": "kicad", "name": value,
                      "symbol_path": str(path), **land,
                      "origin": {"library_id": "ProbeTest", "revision": "1",
                                 "manufacturer": "SYNTHETIC", "category": "test",
                                 "mpn": "TEST-ONLY-" + part}})
    add("parts.build", path=library, library_id="ProbeTest", items=items)
    add("parts.install", path=library, preview=True)
    rows[-1].update({"as": "preview", "expect": {"/current_sha256": "none", "/total": len(items)}})
    add("parts.install", path=library, preview=False, expected_current="none")
    rows[-1].update(bind={"expected_sha256": "preview#/sha256"}, expect={"/installed": True})
    add("parts.list")
    output = run("design", "--batch", "--fail-fast",
                 text="".join(json.dumps(row) + "\n" for row in rows))
    summaries = json.loads(output.splitlines()[-1])["result"]["items"]
    catalog_fixture(home / "parts/release", Path(library), summaries)
    rows.clear()
    add("document.new", kind="sch", name="RC")
    place("R_0603", "R1", 0, "VDD", "RESET")
    place("C_0603", "C1", 10_000_000, "RESET", "GND")
    add("document.save_as", path=str(full))
    # Until a SPICE library is configured the LED is an omitted load at RESET.
    place(LED, "D1", 20_000_000, "GND", "RESET")
    add("document.save_as", path=str(branch))
    add("sheet.erc")
    add("sheet.netlist")
    branch_end = len(rows)
    add("document.new", kind="sch", name="Stage")
    place("R_0603", "R1", 0, "VDD", "OUT")
    add("parts.place", part_id=MOS, reference="M1", x=0, y=10_000_000)
    add("object.add_many", objects=[
        {"type": "net_label", "name": "IN", "x": -12_700_000, "y": 11_270_000},
        {"type": "net_label", "name": "GND", "x": -12_700_000, "y": 8_730_000},
        {"type": "net_label", "name": "OUT", "x": 12_700_000, "y": 11_270_000},
    ])
    add("document.save_as", path=str(stage))
    add("sheet.erc")
    add("sheet.netlist")
    output = run("design", "--batch", "--fail-fast",
                 text="".join(json.dumps(row) + "\n" for row in rows))
    replies = [json.loads(line)["result"] for line in output.splitlines()]

    def connectivity(end):
        erc, netlist = replies[end - 2:end]
        check(erc["valid"] and netlist["valid"], "invalid test schematic")
        return {net["name"]: {(p["reference"], p["pin"]) for p in net["pins"]}
                for net in netlist["nets"]}

    pins = connectivity(branch_end)
    check(pins == {"VDD": {("R1", "1")}, "RESET": {("R1", "2"), ("C1", "1"), ("D1", "2")},
                   "GND": {("C1", "2"), ("D1", "1")}}, f"unexpected connectivity {pins}")
    pins = connectivity(len(replies))
    check(pins == {"VDD": {("R1", "1")}, "OUT": {("R1", "2"), ("M1", "3")},
                   "IN": {("M1", "1")}, "GND": {("M1", "2")}}, f"unexpected MOS nets {pins}")
    return full, branch, stage


def verify_trace(analysis, result):
    kind = analysis["kind"]
    axis, voltage, current = (result[k] for k in ("axis", "voltage", "current"))
    check(result["kind"] == kind and result["version"], "solver identity missing")
    check(len(axis) == len(voltage) == len(current) > 0, "probe length mismatch")
    if kind == "op":
        check(axis == [0], "OP axis")
    elif kind == "dc":
        check(len(axis) == 34 and axis[0] == 0 and axis[-1] == 3.3, "DC bounds")
    elif kind == "ac":
        check(len(axis) == 31 and axis[0] == 1 and axis[-1] == 1000, "AC bounds")
    else:
        check(len(axis) == 503 and analysis["rise_s"] in axis and axis[-1] == analysis["stop_s"],
              "missing off-grid source breakpoint or stop time")
    for x, v, i in zip(axis, voltage, current):
        if kind == "ac":
            drive = analysis["amplitude_v"]
            expected = drive / (1 + 2j * math.pi * x * TAU)
            v, i = complex(*v), complex(*i)
        elif kind == "tran":
            rise, peak = analysis["rise_s"], analysis["voltage_v"]
            u = min(x, rise)
            drive = peak * u / rise
            expected = peak / rise * (u + TAU * math.exp((u - x) / TAU) * math.expm1(-u / TAU))
        else:
            drive = expected = x if kind == "dc" else analysis["voltage_v"]
        tolerance = 1e-6 if kind == "tran" else 1e-10
        check(abs(v - expected) < tolerance, f"{kind} V(RESET) at {x}: {v} vs {expected}")
        check(abs(i - (drive - v) / R) < 1e-12, f"{kind} R1 current magnitude or sign at {x}")


def sha(data):
    return hashlib.sha256(data).hexdigest()


def catalog_fixture(release, library, summaries):
    """Publish four synthetic no-body parts for the isolated v2 reader."""
    def encode(value):
        return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()

    (release / "parts").mkdir(parents=True)
    parts = []
    for bundle in json.loads(library.read_bytes())["data"]["bundles"]:
        content = encode(dict(format="pcbcraft.catalog-part/1", bundle=bundle, supplement=None))
        digest = sha(content)
        (release / "parts" / (digest + ".json")).write_bytes(content)
        parts.append((digest, bundle))
    hashes = "".join(h + "\n" for h, _ in sorted(parts))
    base = sha(("pcbcraft.catalog-content/1\n" + hashes).encode())
    entries = []
    for digest, bundle in parts:
        part_id = bundle["manifest"]["id"]
        summary, = (row for row in summaries if row["part_id"] == part_id)
        bundle["manifest"]["integrated_source"] = dict(
            library_id="PCBCraft", revision=base[:12], source_sha256=base,
            component_sha256=sha(encode(bundle)))
        key = sha(encode(bundle))
        entries.append(dict(summary=summary, part_sha256=digest, base_model_key=key,
                            model_key=key, step_sha256=None, body_mode="missing"))
    catalog = encode(dict(format="pcbcraft.catalog/1", library_id="PCBCraft", revision=1,
                          library_sha256=base, data_sha256=base, parts=entries))
    manifest = dict(format="pcbcraft.library-release/2", revision=1, file="catalog.json",
                    sha256=base, catalog_sha256=sha(catalog))
    (release / "manifest.json").write_bytes(encode(manifest))
    (release / "catalog.json").write_bytes(catalog)
    (release / "catalog.sha256").write_bytes((sha(catalog) + "\n").encode())


def spice_fixture(root, sheet, part_id, subckt, entry_point, pin_map):
    """Only the disposable test library gets a synthetic review record."""
    models = root / "models"
    release = root / "release"
    (models / part_id).mkdir(parents=True)
    shutil.copytree(root.parent / "parts/release", release)
    (root / "spice").mkdir()
    manifest = json.loads((release / "manifest.json").read_bytes())
    bundles = json.loads(sheet.read_bytes())["data"]["models"]
    part, = (b["manifest"] for b in bundles.values() if b["manifest"]["id"] == part_id)
    facets = part["facets"]
    ports = [{"name": name, "symbol_pin": pin} for name, pin in pin_map]
    model = {
        "format": "craft.model/1", "part_id": part_id, "mpn": part["part"]["origin"]["mpn"],
        "part_revision": part["revision"], "symbol_sha256": facets["symbol"]["source"]["sha256"],
        "land_sha256": facets["land"]["source"]["sha256"], "basis": "estimated",
        "source": "TEST ONLY / synthetic " + part_id, "license": "TEST-ONLY",
        "data": {"kind": "spice", "entry_point": entry_point, "ports": ports,
                 "file_sha256": sha(subckt)},
    }
    file = root / "spice" / (sha(subckt) + ".cir")
    file.write_bytes(subckt)
    data = json.dumps(model).encode()
    entry = {"part_id": part_id, "kind": "spice", "sha256": sha(data),
             "review": {"status": "reviewed", "reviewer": "TEST-ONLY",
                        "evidence": "synthetic integration fixture only"}}
    index = {"format": "craft.models/1", "revision": 1, "library_revision": 1,
             "library_sha256": manifest["sha256"], "entries": [entry]}
    (models / "manifest.json").write_bytes(json.dumps(index).encode())
    (models / part_id / "spice.json").write_bytes(data)
    return model, index, file


def check_studies(simulate, sheet):
    # Judge every sample independently, including parameter order. The bridge
    # must translate C1 to its generated element C2, not a textual substitution.
    parts = [{"reference": "C1", "tolerance_pct": 20}, {"reference": "R1", "tolerance_pct": 5}]
    ac = {"kind": "ac", "amplitude_v": 1, "start_hz": 10, "stop_hz": 1000,
          "points_per_decade": 4}
    base = dict(probe="voltage", measure="min", lower=0.14, upper=0.17)
    for study, count in [
            (dict(base, kind="sweep", parts=parts[:1], points=11), 11),
            (dict(base, kind="corners", parts=parts), 4),
            (dict(base, kind="monte_carlo", parts=parts, seed=42, samples=64), 64)]:
        setup = dict(RC, analysis=ac, study=study)
        preview = simulate(sheet, setup)
        check(preview["study_runs"] == count and preview["study_samples"] == 9 and
              preview["study"] == study and "study_result" not in preview and
              "result" not in preview, "study preview")
        approved = dict(setup, preview=False, expected_fingerprint=preview["fingerprint"])
        simulate(sheet, dict(setup, preview=False), reject="expected_fingerprint")
        simulate(sheet, dict(approved, study=dict(study, lower=0.15)), reject="已更改")
        report = simulate(sheet, approved)
        data = report["study_result"]
        check(len(data["rows"]) == count and data["unit"] == "V" and
              abs(data["nominal"] - abs(complex(*report["result"]["voltage"][-1]))) < 1e-12,
              "missing nominal or study rows")
        passed = 0
        for i, row in enumerate(data["rows"]):
            values = row["values_si"]
            c = values[0]
            r = values[1] if len(values) > 1 else R
            if study["kind"] == "sweep":
                check(abs(c - (80 + 4 * i) * 1e-9) < 1e-19, "sweep endpoints")
            elif study["kind"] == "corners":
                check(abs(c - [80, 120][i % 2] * 1e-9) < 1e-19 and r == [9500, 10500][i // 2],
                      "corner traversal")
            else:
                for j, (nominal, tol) in enumerate([(100e-9, 0.2), (R, 0.05)]):
                    # Independently replay the signed binary64 uniform draw.
                    key = b"circuitcraft.uniform/1" + b"".join(
                        x.to_bytes(4, "big") for x in [42, i, j])
                    u = (int(sha(key)[:16], 16) >> 11) / 2**52 - 1
                    check(math.isclose(values[j], nominal * (1 + tol * u), rel_tol=1e-14),
                          "sample seed or parameter column changed")
            expected = abs(1 / (1 + 2j * math.pi * 1000 * r * c))
            good = 0.14 <= expected <= 0.17
            passed += int(good)
            check(abs(row["value"] - expected) < 1e-12 and row["pass"] == good, "AC metric")
        check(passed == data["summary"]["passed"], "study pass count")
        if study["kind"] == "monte_carlo":
            check(simulate(sheet, approved)["study_result"] == data, "MC results changed")
            simulate(sheet, dict(approved, study=dict(study, seed=43)), reject="已更改")
    for changes, expected in [
            ({"parts": [parts[0], parts[0]]}, "重复位号"),
            ({"parts": [dict(parts[0], reference="C2")]}, "非零"),
            ({"parts": [dict(parts[0], tolerance_pct=100)]}, "容差"),
            ({"samples": 4097}, "蒙特卡洛"), ({"seed": -1}, "参数无效"),
            ({"lower": 0.9}, "下限"), ({"target": "VDRIVE"}, "参数无效")]:
        simulate(sheet, dict(setup, study={**study, **changes}), reject=expected)
    simulate(sheet, dict(setup, probes={"current": "R1"}), reject="探针")
    print("Study: sweep 11, corners 4, seeded MC 64, all AC rows checked analytically")


def check_spice(simulate, sheet, root):
    model, index, file = spice_fixture(root, sheet, LED, SUBCKT, "TestLED", [("A", "2"), ("K", "1")])
    op = {"kind": "op", "voltage_v": 3.3}
    setup = dict(RC, references=[], probes={"voltage": "RESET", "current": "D1"}, analysis=op)
    preview = simulate(sheet, setup)
    check(preview["preview"] and "result" not in preview and preview["basis"] == "spice"
          and not preview["partial"] and preview["total"] == 3, "missing SPICE preflight")
    simulate(sheet, dict(setup, preview=False), reject="expected_fingerprint")
    led, = (c for c in preview["components"] if c["reference"] == "D1")
    spice = led["spice"]
    entry, = index["entries"]
    check(spice["source"] == model["source"] and spice["basis"] == model["basis"]
          and spice["entry_point"] == "TestLED" and spice["ports"] == model["data"]["ports"]
          and spice["sha256"] == entry["sha256"] and spice["file_sha256"] == sha(SUBCKT),
          "SPICE source or ordered port map lost")
    approved = dict(setup, preview=False, expected_fingerprint=preview["fingerprint"])
    actual = simulate(sheet, approved)
    check(actual["deck"] == preview["deck"] and actual["fingerprint"] == preview["fingerprint"],
          "SPICE deck changed after review")
    v, = actual["result"]["voltage"]
    i, = actual["result"]["current"]
    nvt = 1.5 * 8.617333262145e-5 * 300.15
    check(0 < v < 3.3 and i > 0 and abs(i - (3.3 - v) / R) < 1e-12
          and abs(i - 1e-12 * math.expm1(v / nvt)) < 1e-12, "LED operating point or polarity")

    # AC linearization at the same DC bias distinguishes the LED current probe
    # from the total resistor current, which also feeds the shunt capacitor.
    ac = {"kind": "ac", "amplitude_v": 1, "bias_v": 3.3, "start_hz": 1,
          "stop_hz": 1000, "points_per_decade": 10}
    ac_setup = dict(setup, analysis=ac)
    ac_preview = simulate(sheet, ac_setup)
    sweep = simulate(sheet, dict(ac_setup, preview=False,
                                 expected_fingerprint=ac_preview["fingerprint"]))["result"]
    conductance = (i + 1e-12) / nvt
    check(len(sweep["axis"]) == len(sweep["voltage"]) == len(sweep["current"]) == 31,
          "biased SPICE sweep bounds")
    for hz, vp, ip in zip(sweep["axis"], sweep["voltage"], sweep["current"]):
        expected = 1 / (1 + R * conductance + 2j * math.pi * hz * TAU)
        check(abs(complex(*vp) - expected) < 1e-10
              and abs(complex(*ip) - expected * conductance) < 1e-12, f"LED AC probe at {hz}")

    # Change one trust boundary at a time. Rehash modified JSON when testing
    # semantic pin checks so a stale file digest cannot mask a bad port map.
    descriptor = root / "models" / LED / "spice.json"
    catalog = root / "models/manifest.json"

    def replace_model(changed):
        data = json.dumps(changed).encode()
        descriptor.write_bytes(data)
        updated = dict(entry, sha256=sha(data))
        catalog.write_bytes(json.dumps(dict(index, entries=[updated])).encode())

    file.write_bytes(SUBCKT + b"\n")
    simulate(sheet, approved, reject="SHA")
    file.write_bytes(SUBCKT)
    descriptor.write_bytes(json.dumps(model).encode() + b"\n")
    simulate(sheet, setup, reject="SHA")
    bad = json.loads(descriptor.read_bytes())
    bad["data"]["ports"][0]["symbol_pin"] = "9"
    replace_model(bad)
    simulate(sheet, setup, reject="引脚")
    for field in ("mpn", "part_revision", "symbol_sha256", "land_sha256"):
        replace_model(dict(model, **{field: "0" * 64}))
        simulate(sheet, setup, reject="模型")
    for bad_body, message in [(SUBCKT.replace(b"TestLED A K", b"TestLED K A"), "引脚顺序"),
                              (SUBCKT.replace(b".ends", b".op\n.ends"), "不允许")]:
        digest = sha(bad_body)
        (root / "spice" / (digest + ".cir")).write_bytes(bad_body)
        replace_model(dict(model, data=dict(model["data"], file_sha256=digest)))
        simulate(sheet, setup, reject=message)
    # A valid but different source record must also invalidate the old preview.
    replace_model(dict(model, source="TEST ONLY / revised fixture"))
    simulate(sheet, approved, reject="已更改")
    replace_model(model)
    candidate = dict(entry, review={"status": "candidate"})
    catalog.write_bytes(json.dumps(dict(index, entries=[candidate])).encode())
    simulate(sheet, setup, reject="复核")
    # Model selection requires the exact installed catalog identity and intact files.
    release = root / "release/manifest.json"
    library = root / "release/catalog.json"
    original, manifest = library.read_bytes(), release.read_bytes()
    catalog.write_bytes(json.dumps(dict(index, library_sha256="0" * 64)).encode())
    simulate(sheet, setup, reject="库")
    catalog.write_bytes(json.dumps(index).encode())
    library.write_bytes(original + b" ")
    simulate(sheet, setup, reject="摘要")
    library.write_bytes(original)
    release.write_bytes(json.dumps(dict(json.loads(manifest), sha256="0" * 64)).encode())
    simulate(sheet, setup, reject="库")
    release.write_bytes(manifest)
    check(simulate(sheet, setup)["fingerprint"] == preview["fingerprint"], "restored SPICE fixture")
    print(f"SPICE TEST-ONLY: D1 at {v:.9f} V, {i * 1e6:.6f} uA, 31 biased AC points")


def check_mos(simulate, sheet, root):
    spice_fixture(root, sheet, MOS, MOS_SUBCKT, "TestNMOS", [("D", "3"), ("G", "1"), ("S", "2")])
    setup = {"references": [], "drive": "IN", "ground": "GND",
             "supply": {"net": "VDD", "voltage_v": 5},
             "probes": {"voltage": "OUT", "current": "M1"},
             "analysis": {"kind": "op", "voltage_v": 1.5}}
    preview = simulate(sheet, setup)
    transistor, = (part for part in preview["components"] if part["reference"] == "M1")
    check(transistor["spice"]["subcircuit_count"] == 2 and
          transistor["spice"]["file_sha256"] == sha(MOS_SUBCKT),
          "reviewed multi-level subcircuit did not preserve file identity")
    check(transistor["pins"] == ["OUT", "IN", "GND"] and preview["supply"] == setup["supply"],
          "MOS terminal order or independent supply changed")
    approved = dict(setup, preview=False, expected_fingerprint=preview["fingerprint"])
    simulate(sheet, dict(approved, supply={"net": "VDD", "voltage_v": 4}), reject="已更改")
    simulate(sheet, dict(setup, supply={"net": "IN", "voltage_v": 5}), reject="辅助供电")
    op = simulate(sheet, approved)["result"]
    # Saturated level-1 nMOS, KP=1 mA/V², Vov=0.5 V, W/L=1, lambda=0.
    check(abs(op["voltage"][0] - 3.75) < 1e-10 and abs(op["current"][0] - 125e-6) < 1e-12,
          "MOS DC operating point")
    ac = {"kind": "ac", "amplitude_v": 1, "bias_v": 1.5, "start_hz": 10,
          "stop_hz": 100, "points_per_decade": 1}
    setup["analysis"] = ac
    preview = simulate(sheet, setup)
    approved = dict(setup, preview=False, expected_fingerprint=preview["fingerprint"])
    simulate(sheet, dict(approved, analysis=dict(ac, bias_v=1.2)), reject="已更改")
    result = simulate(sheet, approved)["result"]
    check(result["axis"] == [10, 100] and len(result["voltage"]) == len(result["current"]) == 2,
          "MOS AC samples")
    for v, i in zip(result["voltage"], result["current"]):
        check(abs(complex(*v) + 5) < 1e-10 and abs(complex(*i) - 500e-6) < 1e-12,
              "MOS common-source gain or drain current")
    # A reviewed subcircuit is a valid probe, never a free-form parameter.
    study = {"kind": "sweep", "points": 3, "probe": "current", "measure": "max",
             "parts": [{"reference": "R1", "tolerance_pct": 10}]}
    simulate(sheet, dict(setup, study=dict(study, parts=[{"reference": "M1", "tolerance_pct": 10}])),
             reject="非零")
    settings = dict(setup, study=study)
    fingerprint = simulate(sheet, settings)["fingerprint"]
    data = simulate(sheet, dict(settings, preview=False, expected_fingerprint=fingerprint))["study_result"]
    check(data["unit"] == "A" and data["summary"]["passed"] is None and
          all(abs(r["value"] - 500e-6) < 1e-12 for r in data["rows"]), "SPICE study current")
    print("SPICE TEST-ONLY: M1 at 3.75 V, 125 uA, biased gain −5 V/V")


def check_mos_overlap(simulate, sheet, root):
    # Reuse the original schematic but keep its static-model UI fixture intact.
    # RG makes the response sensitive to CGSO and CGBO as well as CGDO.
    spice_fixture(root, sheet, MOS, MOS_OVERLAP, "GateOverlap",
                  [("D", "3"), ("G", "1"), ("S", "2")])
    setup = {"references": [], "drive": "IN", "ground": "GND",
             "supply": {"net": "VDD", "voltage_v": 3.3},
             "probes": {"voltage": "OUT", "current": "M1"},
             "analysis": {"kind": "ac", "amplitude_v": 1, "bias_v": 1.4,
                          "start_hz": 1e6, "stop_hz": 1e10, "points_per_decade": 10}}
    preview = simulate(sheet, setup)
    mos, = (part for part in preview["components"] if part["reference"] == "M1")
    check(mos["spice"]["file_sha256"] == sha(MOS_OVERLAP), "MOS overlap model digest")
    run = simulate(sheet, dict(setup, preview=False, expected_fingerprint=preview["fingerprint"]))
    check(run["deck"] == preview["deck"] and run["fingerprint"] == preview["fingerprint"],
          "MOS overlap review and solve disagree")
    result = run["result"]
    axis = result["axis"]
    check(len(axis) == len(result["voltage"]) == len(result["current"]) == 41 and
          axis[0] == 1e6 and axis[-1] == 1e10, "MOS overlap AC samples")
    # Independent two-node KCL. In saturation gm = KP * W/L * (Vgs - Vto).
    # Cgs includes gate-bulk overlap since source and bulk share a terminal.
    gm, cgs, cgd, rg = 200e-6, 21e-15, 10e-15, 10_000
    for hz, v, i in zip(axis, result["voltage"], result["current"]):
        s = 2j * math.pi * hz
        gain = (s * cgd - gm) / (1 / R + s * cgd)
        gate = 1 / (1 + rg * s * (cgs + cgd * (1 - gain)))
        drain = gain * gate
        current = gm * gate + s * cgd * (drain - gate)
        check(abs(complex(*v) - drain) < 1e-10 and abs(complex(*i) - current) < 1e-12,
              f"MOS overlap voltage or drain displacement current at {hz} Hz")
    print("SPICE TEST-ONLY: M1 gate overlap, 41 complex voltage and current pairs verified")


def check_structure(run, sheet, solver, home):
    """Compare static preflight with the engine, without executing any model."""
    cases = {
        "model missing": "D1 1 2 missing",
        "unsupported model": "D1 1 2 F\n.model F SCR",
        "mismatched model": "D1 1 2 F\n.model F NPN",
        "trailing value": "R1 1 2 10 20",
        "node named value": "R1 1 value 100\nR2 value 2 100",
        "local scope": ("Xc 1 2 diode\n.model body D\n.ends\n.subckt diode plus minus\n"
                        "D1 plus minus body"),
        "inline model": "D1 1 2 foo\n.model foo D(IS=1e-11)",
        "bulk": "M1 1 2 1 2 channel\n.model channel NMOS",
        "shorted rails": "A1 1 2 1 2 2 OA\n.model OA OPAMP",
        "unclosed model": "D1 1 2 F\n.model F D(IS=1e-11",
        "slash": "R1 1 VDD/A 100\nR2 VDD/A 2 100",
        "brackets": "R1 1 vv[0] 100\nR2 vv[0] 2 100",
        "bad parameters": "M1 1 2 2 2 id extra\n.model id NMOS",
        "aliased rails": ("Xinner 1 2 1 2 2 AMP\n.ends\n.subckt AMP out ps ms hi lo\n"
                          "A1 out ps ms hi lo oa\n.model oa OPAMP"),
    }

    def tree(depth):
        levels = [f".subckt S{i+1} 1 2\nXA 1 2 S{i}\nXB 1 2 S{i}\n.ends\n"
                  for i in range(depth)]
        return (f"XA 1 2 S{depth}\nXB 1 2 S{depth}\n.ends\n" + "".join(levels)
                + ".subckt S0 1 2\n")

    cases["local model count"] = (tree(9) + "".join(f".model f{i} D\n" for i in range(40))
                                  + "R1 1 2 10")
    cases["expanded bytes"] = tree(11) + "".join(f"R{i}" + "a"*85 + " 1 2 10\n" for i in range(6))
    pins = [f"p{i}" + "a"*16 for i in range(250)]
    cases["binding bytes"] = (tree(9) + "Xw " + "1 "*249 + "2 wide\n.ends\n.subckt wide "
                              + " ".join(pins) + f"\nR1 {pins[0]} {pins[-1]} 10")
    cases["wrapper count"] = tree(12) + "R1 1 2 10\nR2 1 2 20"
    for name, body in cases.items():
        source = f".subckt TOP 1 2\n{body.rstrip()}\n.ends\n"
        params = json.dumps(dict(reference="R1", source=source))
        result = json.loads(run("sheet", "model-preflight", "--open", sheet, "--params", params))
        check(result["sha256"] == sha(source.encode()) and result["pins_matched"]
              and not result["reviewed"] and not result["simulated"], f"preflight identity: {name}")
        deck = f"demo\nV1 in 0 1\nX1 in 0 TOP\n{source}.op\n.end\n"
        actual = subprocess.run([solver, "check", "-"], input=deck, cwd=home, text=True,
                                capture_output=True, timeout=15)
        if actual.returncode:
            check(json.loads(actual.stderr)["error"], f"solver error missing: {name}")
        else:
            check(json.loads(actual.stdout)["format"] == "circuitcraft.check/1", name)
        check(result["structural_support"] == (actual.returncode == 0),
              f"preflight mismatch: {name}, {result['issue']}, {actual.stderr[:200]}")
    print(f"Model preflight: {len(cases)} static checks agree with CircuitCraft")


def regression(pcb, solver, home):
    # A production build must fail parts.install before any parts can be placed.
    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home),
               PCBCRAFT_LIBRARY_HOME=str(home / "parts"), CIRCUITCRAFT_BIN=str(solver),
               GIT_TERMINAL_PROMPT="0")

    env.pop("PCBCRAFT_SPICE_LIBRARY", None)

    def run(*args, text="", reject=None, executable=pcb):
        proc = subprocess.run([executable, *args], cwd=home, env=env, input=text, text=True,
                              encoding="utf-8", capture_output=True, timeout=60)
        if reject:
            check(proc.returncode and reject in proc.stderr and not proc.stdout.strip(),
                  f"expected rejection containing {reject!r}, got {proc.stderr[:400]}")
        elif proc.returncode:
            raise RuntimeError(f"{args[:2]}: {proc.stderr[:400]} {proc.stdout[-300:]}")
        return proc.stdout

    full, branch, stage = sheets = fixture(run, home)
    initial = [path.read_bytes() for path in sheets]
    check_structure(run, full, solver, home)

    def simulate(sheet, params, reject=None):
        raw = run("sheet", "simulate", "--open", sheet, "--params", json.dumps(params), reject=reject)
        return None if reject else json.loads(raw)

    def coverage(sheet, *references):
        return json.loads(run("sheet", "model-coverage", "--open", sheet, "--params",
                              json.dumps({"references": references})))

    unbound = coverage(branch)
    check(not unbound["configured"] and unbound["counts"] ==
          {"nominal": 2, "spice": 0, "review": 1, "dnp": 0}, "missing model masked by RLC")
    check(coverage(branch, "D1")["items"][0].get("reason"), "missing model needs a reason")

    op = {"kind": "op", "voltage_v": 3.3}
    params = dict(RC, analysis=op)
    entire = simulate(full, dict(params, references=[], preview=False))
    check(not entire["partial"] and entire["total"] == 2, "expected entire RC sheet")
    verify_trace(op, entire["result"])
    simulate(branch, dict(params, references=[]), reject="D1")
    simulate(branch, dict(params, preview=False), reject="expected_fingerprint")
    simulate(branch, dict(params, preview=False, expected_fingerprint=entire["fingerprint"]),
             reject="已更改")
    summary = {}
    for analysis in [op, {"kind": "dc", "start_v": 0, "stop_v": 3.3, "step_v": 0.1},
                     {"kind": "ac", "amplitude_v": 1, "start_hz": 1, "stop_hz": 1000,
                      "points_per_decade": 10},
                     {"kind": "tran", "voltage_v": 3.3, "rise_s": 105e-6,
                      "step_s": 10e-6, "stop_s": 5.003e-3}]:
        settings = dict(RC, analysis=analysis)
        preview = simulate(branch, settings)
        check(preview["preview"] and preview["partial"] and "result" not in preview,
              "simulation bypassed review")
        check(any((pin["net"], pin["reference"], pin["pin"]) == ("RESET", "D1", "2")
                  for pin in preview["boundary"]), "omitted LED anode not disclosed")
        approved = dict(settings, preview=False, expected_fingerprint=preview["fingerprint"])
        actual = simulate(branch, approved)
        check(actual["fingerprint"] == preview["fingerprint"] and actual["deck"] == preview["deck"],
              "review and solve disagree")
        result = actual["result"]
        verify_trace(analysis, result)
        deck = actual["deck"]
        native = json.loads(run("solve", "-", text=deck, executable=solver))
        check(native["input_sha256"] == sha(deck.encode()), "deck digest")
        traces, = native["analyses"]
        resistor, = (c for c in actual["components"] if c["reference"] == "R1")
        for key, series in [("voltage", traces["voltages_v"][actual["nodes"]["RESET"]]),
                            ("current", traces["currents_a"][resistor["branch"]])]:
            # Different JSON readers can round the final mantissa bit differently.
            samples = result[key]
            check(len(samples) == len(series), f"solver sample count changed for {key}")
            for observed, reference in zip(samples, series):
                if analysis["kind"] == "ac":
                    observed, reference = complex(*observed), complex(*reference)
                check(abs(observed - reference) <= 2e-15 * abs(reference),
                      f"bridge and solver disagree for {key}")
        if analysis == op:
            simulate(branch, dict(approved, analysis=dict(op, voltage_v=2.5)), reject="已更改")
            simulate(branch, dict(approved, probes={"voltage": "GND"}), reject="已更改")
        summary[analysis["kind"]] = len(result["axis"])
    check_studies(simulate, full)
    for test, sheet in [(check_spice, branch), (check_mos, stage)]:
        root = home / sheet.stem
        env["PCBCRAFT_SPICE_LIBRARY"] = str(root)
        test(simulate, sheet, root)
        if sheet == stage:
            report = coverage(sheet, "M1")
            part, = report["items"]
            check(part["status"] == "spice" and part["nets"] == ["OUT", "IN", "GND"]
                  and [p["symbol_pin"] for p in part["model"]["ports"]] == ["3", "1", "2"]
                  and "result" not in report and MOS_SUBCKT.decode().splitlines()[-1] not in json.dumps(report),
                  "coverage must honor model port order without solving or exposing the deck")
    overlap = home / "Overlap"
    env["PCBCRAFT_SPICE_LIBRARY"] = str(overlap)
    check_mos_overlap(simulate, stage, overlap)
    check(initial == [path.read_bytes() for path in sheets], "simulation modified the sheets")
    print("CircuitCraft", result["version"], "OK", json.dumps(summary))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pcb", type=Path, default=ROOT / "target/debug" / ("pcb" + EXE),
                        help="pcb-cli built with --features library-sandbox")
    parser.add_argument("--circuitcraft", type=Path,
                        default=ROOT.parent / "circuitcraft/target/release" / ("circuitcraft" + EXE))
    parser.add_argument("--ui-fixture", type=Path, help="keep isolated test-only model files and schematic in a new folder")
    args = parser.parse_args()
    if args.ui_fixture and (args.ui_fixture.exists() or not args.ui_fixture.parent.is_dir()):
        parser.error("--ui-fixture requires a new directory in an existing parent")
    with tempfile.TemporaryDirectory(prefix="pcb-circuit-") as tmp:
        regression(args.pcb.resolve(strict=True), args.circuitcraft.resolve(strict=True),
                   Path(tmp).resolve())
        if args.ui_fixture:
            # No installation, machine settings or candidate data are exported.
            dest = args.ui_fixture.resolve()
            dest.mkdir()
            shutil.copyfile(Path(tmp) / "Stage.SchDoc", dest / "Stage.SchDoc")
            shutil.copytree(Path(tmp) / "Stage", dest / "Stage")
            print("Synthetic MOS fixture for UI regression only:", dest)


if __name__ == "__main__":
    main()
