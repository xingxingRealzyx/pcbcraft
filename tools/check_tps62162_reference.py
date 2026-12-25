"""Run an isolated AIR 31 TPS62162 startup reference with the original TI SLVM430B file.

The external reference never approves a model, a PCBCraft simulation or a board.
See docs/tps62162-reference.md for required inputs, exclusions and limits.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import struct
import subprocess
import tempfile

from check_power_branch import EXE, ROOT, check, check_vendor_model, digest, regression


VENDOR_SHA = "3b45f99c732bd4f46f6ef279a404f931ff6f47d860fc4aa79257f1b8eb1d3a82"
CAPS = {"C31": ("C380331", ("VBUS", "GND")), "C33": ("C1525", ("VBUS", "GND")),
        "C32": ("C380338", ("3V3", "GND"))}
# Strictly map approved nominal values to fixed SPICE tokens. No board text,
# user-supplied parameters or filenames are ever interpolated into the deck.
PASSIVES = {"C31": ("10uF", "10u"), "C33": ("100nF", "100n"),
            "L4": ("2.2uH", "2.2u"), "C32": ("22uF", "22u")}
NODES = {"GND": "0", "SW": "sw", "3V3": "out", "VBUS": "in", "Net-U3-8": "pg"}


def vendor_bytes(path):
    check(path.is_file() and path.stat().st_size == 29946, "unexpected SLVM430B model size")
    raw = path.read_bytes()
    check(hashlib.sha256(raw).hexdigest() == VENDOR_SHA, "unrecognized TI library bytes")
    return raw


def circuit(report, probe):
    rails = report["rail_pins"]
    check(rails["SW"] == ["L4.1", "U3.7"] and rails["Net-U3-8"] == ["U3.8"],
          "unexpected SW or PG load")
    check(probe["sha256"] == VENDOR_SHA and probe["subcircuits"] == 51,
          "wrong TPS62162 model")
    ports = [NODES[row["net"]] for row in probe["port_map"]]
    check(ports == "in in 0 0 0 pg 0 out sw".split(), "unexpected TPS62162 pin connections")
    lines = ["AIR 31 isolated buck topology nominal values", ".include vendor.lib",
             "V1 in 0 PWL(0 0 100u 5)"]
    for ref, (value, token) in PASSIVES.items():
        check(report["models"][ref]["value"] == value, f"unexpected {ref} value")
        if ref == "L4":
            lines.append("XU3 " + " ".join(ports) + " TPS62162_TRANS")
        pins = report["pins"][ref]
        lines.append(" ".join((ref, NODES[pins["1"]["net"]], NODES[pins["2"]["net"]], token)))
    lines.extend(["Rload out 0 33", ".options method=gear reltol=0.001",
                  ".save v(in) v(out) v(sw) i(L4)", ".tran 100n 500u 0 10n", ".end"])
    return ("\n".join(lines) + "\n").encode("ascii")


def run_solver(binary, directory, deck):
    (directory / "startup.cir").write_bytes(deck)
    env = {"HOME": str(directory), "LC_ALL": "C", "USERPROFILE": str(directory)}
    if os.name == "nt":
        env["SYSTEMROOT"] = os.environ["SYSTEMROOT"]
    # No user initialization scripts or interactive commands. The system
    # installation must include ngspice code models for PSpice compatibility.
    proc = subprocess.run([binary, "-n", "-D", "ngbehavior=psa", "-b",
                           "-r", "startup.raw", "startup.cir"],
                          stdin=subprocess.DEVNULL, cwd=directory, env=env,
                          capture_output=True, timeout=900)
    log = (proc.stdout + proc.stderr).decode("utf-8", errors="replace")
    check(proc.returncode == 0 and not re.search(r"error|warning|failed|aborted|fatal", log, re.I),
          "ngspice reported a warning, failure or incomplete analysis")
    check("Compatibility modes selected: ps a" in log, "PSpice compatibility mode missing")
    return directory / "startup.raw"


def records(stream):
    # A fixed binary plot is considerably smaller than a text dump. Ngspice
    # writes native doubles on the same machine that reads the trace.
    record = struct.Struct("=5d")
    raw_header = stream.read(4096)
    header, marker, _ = raw_header.partition(b"Binary:\n")
    check(marker, "missing ngspice binary plot")
    stream.seek(len(header) + len(marker))
    header = header.decode("ascii")
    fields, variables = header.split("Variables:\n", 1)
    meta = dict(row.split(": ", 1) for row in fields.splitlines() if ": " in row)
    check(meta["Plotname"] == "Transient Analysis" and meta["Flags"] == "real"
          and meta["No. Variables"] == "5", "wrong plot type")
    check([row.split()[1] for row in variables.splitlines()] ==
          ["time", "v(in)", "v(out)", "v(sw)", "i(l4)"], "unexpected ngspice probe order")
    count = int(meta["No. Points"])
    check(50000 <= count <= 10_000_000 and
          os.fstat(stream.fileno()).st_size == stream.tell() + record.size * count,
          "invalid sample count or truncated ngspice plot")
    for _ in range(0, count, 8192):
        yield from record.iter_unpack(stream.read(record.size * 8192))


def analyze(rows):
    start, stop = 450e-6, 500e-6
    t90 = initial = prior = None
    v_area = i_area = edges = 0
    low, high, peak, min_sw, max_sw = math.inf, -math.inf, -math.inf, math.inf, -math.inf
    trace = []
    for n, row in enumerate(rows, 1):
        t, vin, out, sw, current = row
        check(all(map(math.isfinite, row)), "non-finite reference sample")
        check(abs(vin - 5 * min(t / 100e-6, 1)) < 1e-5, "incorrect supply waveform")
        if t >= len(trace) * 5e-6 - 1e-15:
            trace.append([t, vin, out])
        if prior is None:
            check(t == 0 and abs(out) < .01, "unexpected initial state")
        else:
            t0, _, out0, sw0, current0 = prior
            dt = t - t0
            check(0 < dt <= 10.001e-9, "non-monotonic or incomplete time axis")
            if t90 is None and out >= 2.97:
                t90 = t0 + (2.97 - out0) / (out - out0) * dt
            if t > start:
                # Trim the first interval to the measurement window. Adaptive
                # samples must be integrated by time, not averaged by count.
                span = t - max(t0, start)
                left_v = out + (out0 - out) * span / dt
                left_i = current + (current0 - current) * span / dt
                if initial is None:
                    initial = left_v
                v_area += (left_v + out) * span / 2
                i_area += (left_i + current) * span / 2
                low, high = min(low, left_v, out), max(high, left_v, out)
                min_sw, max_sw = min(min_sw, sw), max(max_sw, sw)
                edges += sw0 < 2.5 <= sw
        peak = max(peak, out)
        prior = row
    check(prior and abs(prior[0] - stop) < 1e-14 and initial is not None, "missing end of trace")
    mean_v = v_area / (stop - start)
    mean_i = i_area / (stop - start)
    residual = mean_i - mean_v / 33 - 22e-6 * (prior[2] - initial) / (stop - start)
    criteria = {"starts": t90 is not None and 100e-6 < t90 < start,
                "within_three_percent": low >= 3.3 * .97 and peak <= 3.3 * 1.03,
                "switching": edges >= 5 and min_sw < 1 and max_sw > 4,
                "output_current_balance": abs(residual) < .002}
    return dict(status="PASS" if all(criteria.values()) else "FAIL", criteria=criteria,
                samples=n, t90_s=t90, peak_v=peak, mean_v=mean_v, ripple_pp_v=high - low,
                mean_inductor_a=mean_i, charge_balance_residual_a=residual, rising_edges=edges,
                columns=["time_s", "vin_v", "vout_v"], sampled_startup=trace)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    for option in ("sheet", "library", "ti-model", "ngspice", "result"):
        ap.add_argument("--" + option, type=Path, required=True)
    ap.add_argument("--pcb", type=Path, default=ROOT / "target/debug" / ("pcb" + EXE))
    ap.add_argument("--circuitcraft", type=Path,
                    default=ROOT.parent / "circuitcraft/target/release" / ("circuitcraft" + EXE))
    args = ap.parse_args()
    for name in ("sheet", "library", "ti_model", "ngspice", "pcb", "circuitcraft"):
        setattr(args, name, getattr(args, name).resolve(strict=True))
    check(args.library not in args.result.resolve().parents and not args.result.exists()
          and args.result.parent.is_dir(), "use a new result path outside the library")
    vendor = vendor_bytes(args.ti_model)
    release = args.library / "release"
    inputs = [args.sheet, release / "catalog.json", release / "manifest.json",
              args.library / "models/manifest.json", args.ti_model, args.ngspice]
    digests = [digest(p) for p in inputs]
    manifest = json.loads(inputs[2].read_bytes())
    check(manifest["format"] == "pcbcraft.library-release/2" and manifest["file"] == inputs[1].name
          and manifest["catalog_sha256"] == digests[1]
          and digests[4] == VENDOR_SHA, "library or vendor hash mismatch")
    with tempfile.TemporaryDirectory(prefix="pcbcraft-reference-") as temp:
        home = Path(temp).resolve()
        report = regression(home, args, digests[0], manifest["sha256"], manifest["revision"],
                            extra_passives=CAPS)
        solve = home / "simulation"
        solve.mkdir()
        model = solve / "vendor.lib"
        model.write_bytes(vendor)
        probe = check_vendor_model(model, report, args.circuitcraft, solve)
        deck = circuit(report, probe)
        path = run_solver(args.ngspice, solve, deck)
        with path.open("rb") as stream:
            result = analyze(records(stream))
        excluded = {net: [pin for pin in pins if pin.split(".")[0] not in {*PASSIVES, "U3"}]
                    for net, pins in report.pop("rail_pins").items()}
        result.update(scope="isolated_reference_only", ngspice_sha256=digests[5],
                      vendor_sha256=VENDOR_SHA, deck_sha256=hashlib.sha256(deck).hexdigest(),
                      raw_sha256=digest(path), load_ohm=33, vin_v=5, rise_s=.0001, stop_s=.0005,
                      window_s=[.00045, .0005], omitted_pins=excluded,
                      references=["U3", *PASSIVES])
        report.update(vendor_probe=probe, external_reference=result)
    check([digest(p) for p in inputs] == digests, "source file changed during verification")
    with args.result.open("x", encoding="utf-8") as stream:
        json.dump(report, stream, sort_keys=True, allow_nan=False, indent=2, ensure_ascii=False)
        stream.write("\n")
    print(result["status"], "external reference only.", "Power stage:", report["power_stage"]["status"])
    check(result["status"] == "PASS", "external startup reference failed")


if __name__ == "__main__":
    main()
