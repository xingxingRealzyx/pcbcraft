"""Exercise the native schematic bridge on both sides of the dense solver limit.

Run after building the sandbox pcb-cli and CircuitCraft 0.5+ as described in
docs/circuit-simulation.md. Only an isolated temporary library is used.
"""
import argparse
import json
import math
import os
from pathlib import Path
import subprocess
import tempfile

from check_circuitcraft import EXE, LED, R, ROOT, SUBCKT, TAU, check, fixture, spice_fixture


def bank(run, home):
    # Each independent RC branch contributes a node voltage and one capacitor
    # current. A final resistive divider adds one more voltage, so omitting
    # branch 127 gives 256 unknowns and the full bank gives 258.
    sheet = home / "Bank.SchDoc"
    rows = [{"method": "document.new", "params": {"kind": "sch", "name": "Bank"}}]
    labels = []
    small = []
    for i in range(1, 129):
        x = ((i - 1) % 16) * 25_400_000
        top = ((i - 1) // 16) * 25_400_000
        for j in range(2):
            kind = "C" if j and i < 128 else "R"
            ref = f"{kind}{129 if j and i == 128 else i}"
            if i != 127:
                small.append(ref)
            y = top + j * 10_160_000
            rows.append({"method": "parts.place", "params": {
                "part_id": kind + "_0603", "reference": ref, "x": x, "y": y}})
            a, b = ("VDD", f"TAP{i}") if not j else (f"TAP{i}", "GND")
            labels.extend([{"type": "net_label", "name": a, "x": x - 5_080_000, "y": y},
                           {"type": "net_label", "name": b, "x": x + 5_080_000, "y": y}])
    rows.append({"method": "object.add_many", "params": {"objects": labels}})
    rows.append({"method": "document.save_as", "params": {"path": str(sheet)}})
    run("design", "--batch", "--fail-fast", text="".join(json.dumps(row) + "\n" for row in rows))
    return sheet, small


def regression(pcb, solver, legacy, home):
    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home),
               PCBCRAFT_LIBRARY_HOME=str(home / "parts"), GIT_TERMINAL_PROMPT="0")
    env.pop("PCBCRAFT_SPICE_LIBRARY", None)

    def run(*args, text="", engine=solver, reject=None):
        proc = subprocess.run([pcb, *args], cwd=home,
                              env=dict(env, CIRCUITCRAFT_BIN=str(engine)),
                              input=text, capture_output=True, timeout=120,
                              text=True, encoding="utf-8")
        if reject:
            check(proc.returncode and reject in proc.stderr and not proc.stdout.strip(),
                  f"expected rejection containing {reject!r}, got {proc.stderr[:500]}")
        elif proc.returncode:
            raise RuntimeError(f"{args[:2]}: {proc.stderr[:500]} {proc.stdout[-300:]}")
        return proc.stdout

    _, macro_sheet, _ = fixture(run, home)
    sheet, small = bank(run, home)
    original = sheet.read_bytes()

    def simulate(params, **kwargs):
        raw = run("sheet", "simulate", "--open", sheet, "--params", json.dumps(params), **kwargs)
        return json.loads(raw) if raw else None

    setup = dict(drive="VDD", ground="GND", probes=dict(voltage="TAP1", current="R1"),
                 analysis=dict(kind="ac", amplitude_v=1, start_hz=10, stop_hz=10000,
                               points_per_decade=10))
    missing = home / "no-solver"
    local = dict(setup, references=small)
    offline = simulate(local, engine=missing)
    check(offline["preview"] and offline["partial"] and "matrix" not in offline, "offline preview")
    dense = simulate(dict(local, preview=False, expected_fingerprint=offline["fingerprint"]))
    check(dense["matrix"] == {"unknowns": 256, "backend": "dense"}, "dense boundary")
    check(dense["fingerprint"] == offline["fingerprint"], "offline preview fingerprint")
    simulate(setup, engine=missing, reject="CIRCUITCRAFT_BIN")
    if legacy:
        simulate(setup, engine=legacy, reject="0.5.0")
        old = simulate(dict(local, preview=False, expected_fingerprint=offline["fingerprint"]),
                       engine=legacy)
        check(old["fingerprint"] == offline["fingerprint"] and "matrix" not in old, "old solver")
    # Omit only the resistive divider to exercise the first sparse size.
    edge = dict(setup, references=[f"{kind}{i}" for i in range(1, 128) for kind in ("R", "C")])
    first = simulate(edge)
    sparse = simulate(dict(edge, preview=False, expected_fingerprint=first["fingerprint"]))
    check(first["matrix"] == sparse["matrix"] == {"unknowns": 257, "backend": "sparse"},
          "sparse boundary")
    large = {"unknowns": 258, "backend": "sparse"}
    preview = simulate(setup)
    check(preview["matrix"] == large and not preview["partial"], "sparse preflight")
    solved = simulate(dict(setup, preview=False, expected_fingerprint=preview["fingerprint"]))
    check(solved["matrix"] == large and solved["fingerprint"] == preview["fingerprint"],
          "sparse solve changed the approved deck")
    for report in (dense, sparse, solved):
        result = report["result"]
        check(len(result["axis"]) == len(result["voltage"]) == len(result["current"]) == 31,
              "incomplete AC sweep")
        for f, v, i in zip(result["axis"], result["voltage"], result["current"]):
            expected = 1 / (1 + 2j * math.pi * f * TAU)
            check(abs(complex(*v) - expected) < 1e-11 and abs(complex(*i) - (1 - expected) / R) < 1e-14,
                  f"wrong RC response at {f} Hz")
    study = dict(setup, study=dict(kind="corners", parts=[dict(reference="R1", tolerance_pct=5)],
                                   probe="voltage", measure="last"))
    planned = simulate(study)
    runs = simulate(dict(study, preview=False, expected_fingerprint=planned["fingerprint"]))
    check(planned["matrix"] == runs["matrix"] == large and runs["study_runs"] == 2,
          "wrong study matrix")
    for row, factor in zip(runs["study_result"]["rows"], (0.95, 1.05)):
        expected = 1 / abs(1 + 2j * math.pi * 10000 * TAU * factor)
        check(abs(row["value"] - expected) < 1e-11, "wrong corner value")
    many = dict(setup, analysis=dict(kind="dc", start_v=0, stop_v=10000, step_v=1))
    simulate(many, engine=missing, reject="采样点")
    check(original == sheet.read_bytes(), "simulation changed the source schematic")

    # Deliberately inflate the *test-only* macro with independent storage
    # branches. The selected schematic has just three visible components.
    # Its seven external unknowns include the sense node and current.
    macro_before = macro_sheet.read_bytes()
    settings = dict(setup, probes=dict(voltage="RESET", current="D1"),
                    analysis=dict(setup["analysis"], start_hz=1000, stop_hz=1000))

    def macro_run(params, reject=None):
        raw = run("sheet", "simulate", "--open", macro_sheet, "--params", json.dumps(params),
                  reject=reject)
        return json.loads(raw) if raw else None

    for count in (8185, 8186):
        lib = home / f"Storage{count}"
        caps = "".join(f"C{i} A K 1p\n" for i in range(count)).encode()
        spice_fixture(lib, macro_sheet, LED, SUBCKT.replace(b".ends", caps + b".ends"), "TestLED",
                      [("A", "2"), ("K", "1")])
        env["PCBCRAFT_SPICE_LIBRARY"] = str(lib)
        if count == 8186:
            macro_run(settings, reject="8192")
            continue
        review = macro_run(settings)
        result = macro_run(dict(settings, preview=False, expected_fingerprint=review["fingerprint"]))
        check(review["matrix"] == result["matrix"] == {"unknowns": 8192, "backend": "sparse"},
              "expanded macro lost storage branches")
        s = 2j * math.pi * 1000
        y = 1e-12 / (1.5 * 8.617333262145e-5 * 300.15) + s * count * 1e-12
        expected = 1 / (1 + R * y + s * TAU)
        measured = result["result"]
        check(abs(complex(*measured["voltage"][0]) - expected) < 1e-11
              and abs(complex(*measured["current"][0]) - expected * y) < 1e-14,
              "wrong voltage or sense current at matrix limit")
    check(macro_before == macro_sheet.read_bytes(), "macro trial changed schematic")
    print(f'CircuitCraft {solved["result"]["version"]} OK: 256 dense / 257 and 258 sparse, '
          '31 complex voltage and current pairs per circuit, two corners, sample budget, '
          '8192 expanded solve and 8193 rejected')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pcb", type=Path, default=ROOT / "target/debug" / ("pcb" + EXE))
    parser.add_argument("--circuitcraft", type=Path,
                        default=ROOT.parent / "circuitcraft/target/release" / ("circuitcraft" + EXE))
    parser.add_argument("--legacy", type=Path, help="optional CircuitCraft 0.4 binary")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="pcb-sparse-") as tmp:
        regression(args.pcb.resolve(strict=True), args.circuitcraft.resolve(strict=True),
                   args.legacy.resolve(strict=True) if args.legacy else None, Path(tmp).resolve())


if __name__ == "__main__":
    main()
