"""Test noise analysis through the real PCBCraft CLI with a temporary parts library.

Requires a library-sandbox build of pcb-cli and CircuitCraft 0.6+.
See docs/circuit-simulation.md for build and verification instructions.
"""
import argparse
import json
import math
import os
from pathlib import Path
import subprocess
import tempfile

from check_circuitcraft import (EXE, LED, MOS, MOS_SUBCKT, R, ROOT, SUBCKT, TAU,
                               check, fixture, spice_fixture)
from check_sparse_circuitcraft import bank

KT = 1.380649e-23 * 300.15
Q = 1.602176634e-19
SWEEP = dict(kind="noise", start_hz=20, stop_hz=22050, points_per_decade=100)
BAND = SWEEP["stop_hz"] - SWEEP["start_hz"]


def near(value, expected, tol=1e-9):
    check(math.isclose(value, expected, rel_tol=tol), f"{value} != {expected}")


def generator_map(result):
    return {(item["reference"], item["mechanism"]): item["output_rms_v"]
            for item in result["contributions"]}


def check_rc(result):
    f = result["axis"]
    check(f[0] == 20 and f[-1] == 22050 and len(f) == 306, "missing partial decade")
    thermal = math.sqrt(4 * KT * R)
    for j, hz in enumerate(f):
        gain = 1 / abs(1 + 2j * math.pi * hz * TAU)
        near(result["gain"][j], gain)
        near(result["output_v_per_sqrt_hz"][j], gain * thermal)
        near(result["input_per_sqrt_hz"][j], thermal)
    # Exact continuous integral of the Lorentzian, independent of grid choice.
    w = 2 * math.pi * TAU
    width = (math.atan(w * f[-1]) - math.atan(w * f[0])) / w
    near(result["output_rms_v"], thermal * math.sqrt(width), 3e-5)
    near(result["input_rms"], thermal * math.sqrt(BAND))
    check(generator_map(result) == {("R1", "thermal"): result["output_rms_v"]}, "RC sources")
    print(f'RC {len(f)} samples, {result["output_rms_v"]*1e9:.4f} nV output RMS, '
          f'{result["input_rms"]*1e6:.4f} µV input RMS')


def check_diode(result):
    # Solve the diode load line by bisection, then compute its AC conductance.
    vt = 1.5 * KT / Q
    lo, hi = 0.0, 3.3
    for _ in range(80):
        v = (lo + hi) / 2
        if 1e-12 * math.expm1(v / vt) > (3.3 - v) / R:
            hi = v
        else:
            lo = v
    current = (3.3 - v) / R
    g = (current + 1e-12) / vt
    white = 4 * KT * R + R**2 * 2 * Q * current
    flicker = R**2 * 1e-16 * current
    for j, hz in enumerate(result["axis"]):
        gain = 1 / abs(1 + R * g + 2j * math.pi * hz * TAU)
        density = math.sqrt(white + flicker / hz)
        near(result["gain"][j], gain)
        near(result["output_v_per_sqrt_hz"][j], gain * density)
        near(result["input_per_sqrt_hz"][j], density)
    near(result["input_rms"], math.sqrt(white * BAND + flicker * math.log(22050 / 20)))
    check(set(generator_map(result)) == {("D1", "shot"), ("D1", "flicker"), ("R1", "thermal")},
          "unmapped diode noise")
    print(f'Diode {len(result["axis"])} samples, shot and flicker mapped to D1')


def check_mos(result):
    gm = 0.5e-3
    white = 4 * KT * (R + (2 / 3) * gm * R**2)
    for j, _ in enumerate(result["axis"]):
        near(result["gain"][j], gm * R)
        near(result["output_v_per_sqrt_hz"][j], math.sqrt(white))
        near(result["input_per_sqrt_hz"][j], math.sqrt(white) / (gm * R))
    near(result["output_rms_v"], math.sqrt(white * BAND))
    near(result["input_rms"], math.sqrt(white * BAND) / (gm * R))
    sources = generator_map(result)
    near(sources[("M1", "channel_thermal")], math.sqrt(BAND * 4 * KT * (2 / 3) * gm * R**2))
    near(sources[("R1", "thermal")], math.sqrt(BAND * 4 * KT * R))
    print(f'MOS {len(result["axis"])} samples, gain {gm*R}, integrated channel and resistor noise')


def regression(pcb, engine, legacy, home):
    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home), GIT_TERMINAL_PROMPT="0",
               PCBCRAFT_LIBRARY_HOME=str(home / "parts"))
    env.pop("PCBCRAFT_SPICE_LIBRARY", None)

    def run(*args, text="", reject=None, solver=engine):
        p = subprocess.run([pcb, *args], cwd=home, env=dict(env, CIRCUITCRAFT_BIN=str(solver)),
                           input=text, capture_output=True, timeout=120, text=True, encoding="utf-8")
        if reject:
            check(p.returncode and reject in p.stderr and not p.stdout.strip(),
                  f"expected rejection containing {reject!r}, got {p.stderr[:500]}")
        elif p.returncode:
            raise RuntimeError(f"{args[:2]}: {p.stderr[:500]} {p.stdout[-300:]}")
        return p.stdout

    def simulate(sheet, settings, **kwargs):
        raw = run("sheet", "simulate", "--open", sheet, "--params", json.dumps(settings), **kwargs)
        return json.loads(raw) if raw else None

    def approved(sheet, settings):
        review = simulate(sheet, settings)
        check(review["preview"] and "result" not in review, "missing preflight")
        target = review["nodes"][settings["probes"]["voltage"]]
        check(f".noise V({target}) VDRIVE dec " in review["deck"], "wrong noise port")
        params = dict(settings, preview=False, expected_fingerprint=review["fingerprint"])
        simulate(sheet, dict(params, analysis=dict(settings["analysis"], bias_v=0.24)),
                 reject="已更改")
        report = simulate(sheet, params)
        for field in ("matrix", "fingerprint", "deck"):
            check(review[field] == report[field], f"{field} changed after preflight")
        return report["result"]

    rc, diode, stage = fixture(run, home)
    many, _ = bank(run, home)
    before = {s: s.read_bytes() for s in (rc, diode, stage, many)}
    base = dict(drive="VDD", ground="GND", probes={"voltage": "RESET"}, analysis=SWEEP)
    if legacy:
        simulate(rc, base, solver=legacy, reject="0.6.0")
        simulate(rc, dict(base, preview=False), solver=legacy, reject="0.6.0")
        old = simulate(rc, dict(base, analysis=dict(kind="op", voltage_v=1), preview=False),
                       solver=legacy)
        near(old["result"]["voltage"][0], 1)
    for probes in ({}, {"voltage": "RESET", "current": "R1"}, {"voltage": "GND"}):
        simulate(rc, dict(base, probes=probes), reject="非接地电压探针")
    study = dict(kind="sweep", probe="voltage", measure="max", points=5,
                 parts=[dict(reference="R1", tolerance_pct=5)])
    simulate(rc, dict(base, study=study), reject="参数研究")
    simulate(rc, dict(base, analysis=dict(SWEEP, start_hz=0)), reject="起始频率")
    simulate(rc, dict(base, analysis=dict(SWEEP, amplitude_v=1)), reject="参数无效")
    check_rc(approved(rc, base))
    one = approved(rc, dict(base, analysis=dict(SWEEP, start_hz=22050)))
    check(one["warnings"] == ["single_point"] and one["output_rms_v"] == one["input_rms"] == 0
          and one["output_v_per_sqrt_hz"][0] > 0, "incorrect single-frequency result")

    taps = dict(base, probes={"voltage": "TAP128"}, analysis=dict(SWEEP, points_per_decade=10))
    check(simulate(many, taps)["matrix"] == {"backend": "sparse", "unknowns": 258}, "backend")
    sparse = approved(many, taps)
    near(sparse["output_rms_v"], math.sqrt(BAND * 4 * KT * R / 2))
    sources = generator_map(sparse)
    for ref in ["R128", "R129"]:
        near(sources[(ref, "thermal")], math.sqrt(BAND * KT * R))
    check(sum(v > 0 for v in sources.values()) == 2, "unrelated noise on divider")
    print("Sparse 258 unknowns, two independent resistor sources at TAP128")

    led = home / "LED"
    spice_fixture(led, diode, LED, SUBCKT.replace(b"N=1.5", b"N=1.5 KF=1e-16"), "TestLED",
                  [("A", "2"), ("K", "1")])
    env["PCBCRAFT_SPICE_LIBRARY"] = str(led)
    loaded = dict(base, analysis=dict(SWEEP, bias_v=3.3))
    simulate(diode, dict(loaded, preview=False), reject="expected_fingerprint")
    check_diode(approved(diode, loaded))

    mos = home / "MOS"
    spice_fixture(mos, stage, MOS, MOS_SUBCKT, "TestNMOS", [("D", "3"), ("G", "1"), ("S", "2")])
    env["PCBCRAFT_SPICE_LIBRARY"] = str(mos)
    stage_params = dict(base, drive="IN", supply=dict(net="VDD", voltage_v=5),
                        probes=dict(voltage="OUT"), analysis=dict(SWEEP, bias_v=1.5))
    check_mos(approved(stage, stage_params))
    off = approved(stage, dict(stage_params, analysis=SWEEP))
    check(off["warnings"] == ["zero_gain"] and off["input_rms"] is None
          and all(x is None for x in off["input_per_sqrt_hz"]), "undefined gain reported as zero")
    near(off["output_rms_v"], math.sqrt(BAND * 4 * KT * R))
    check(all(path.read_bytes() == data for path, data in before.items()), "schematic changed")
    print(f'CircuitCraft {off["version"]} OK, zero gain and single-point states verified')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pcb", type=Path, default=ROOT / "target/debug" / ("pcb" + EXE))
    parser.add_argument("--circuitcraft", type=Path,
                        default=ROOT.parent / "circuitcraft/target/release" / ("circuitcraft" + EXE))
    parser.add_argument("--legacy", type=Path, help="Optional pre-noise CircuitCraft binary")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="pcb-noise-") as tmp:
        regression(args.pcb.resolve(strict=True), args.circuitcraft.resolve(strict=True),
                   args.legacy.resolve(strict=True) if args.legacy else None, Path(tmp).resolve())


if __name__ == "__main__":
    main()
