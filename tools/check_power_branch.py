"""Check AIR 31 connectivity, model coverage and the *isolated* nominal RESET branch.

Requires a pcb-cli build with library-sandbox and a real CircuitCraft binary.
Exit zero means the verification ran successfully. Check power_stage.status
separately. No supply-stage or full-board waveform is produced.
"""
import argparse
import hashlib
import json
import math
import os
import re
from pathlib import Path
import shutil
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]
EXE = ".exe" if os.name == "nt" else ""
PARTS = {"U3": "C40256", "L4": "C2683174", "R7": "C25744", "C25": "C52923"}
# Tuples are in symbol pin-number order, starting at pin 1.
NETS = {
    "U3": ("GND", "VBUS", "VBUS", "GND", "GND", "3V3", "SW", "Net-U3-8", "GND"),
    "L4": ("SW", "3V3"), "R7": ("RESET", "3V3"), "C25": ("RESET", "GND"),
}
ANALYSIS = dict(kind="tran", voltage_v=3.3, rise_s=1e-4, step_s=1e-4, stop_s=0.050)
RC = dict(references=["R7", "C25"], drive="3V3", ground="GND", analysis=ANALYSIS,
          probes={"voltage": "RESET", "current": "R7"})


def check(condition, message):
    if not condition:
        raise ValueError(message)


def digest(path):
    checksum = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            checksum.update(chunk)
    return checksum.hexdigest()


def pins(netlist, nets=NETS):
    check(netlist["valid"], "invalid AIR 31 source netlist")
    found = {ref: {} for ref in nets}
    for net in netlist["nets"]:
        for pin in net["pins"]:
            ref = pin["reference"]
            if ref in found:
                number = pin["pin"]
                check(number not in found[ref], f"duplicate pin {ref}.{number}")
                found[ref][number] = {"name": pin["name"], "net": net["name"]}
    for ref, expected in nets.items():
        mapped = {key: pin["net"] for key, pin in found[ref].items()}
        check(mapped == {str(j): net for j, net in enumerate(expected, 1)},
              f"{ref} pin connections changed: {mapped}")
    check([found["U3"][str(n)]["name"] for n in range(1, 10)] ==
          ["PGND", "VIN", "EN", "AGND", "FB", "VOS", "SW", "PG", "EP"],
          "unexpected TPS62162 symbol pin names")
    return found


def verify_reset(report):
    check(report["partial"] and report["basis"] == "nominal" and not report["preview"],
          "expected a solved nominal branch")
    check(all(report[k] == RC[k] for k in ("analysis", "drive", "ground", "probes")),
          "analysis or probes changed")
    parts = {c["reference"]: c for c in report["components"]}
    check(set(parts) == {"R7", "C25"}, "unexpected RESET components")
    for ref, value in (("R7", 10_000), ("C25", 1e-6)):
        part = parts[ref]
        check(part["part_id"] == PARTS[ref] and part["value_si"] == value and
              part["element"] == ref[0] and tuple(part["pins"]) == NETS[ref],
              f"invalid {ref} nominal model")
    excluded = sorted(f'{p["reference"]}.{p["pin"]}' for p in report["boundary"]
                      if p["net"] == "RESET")
    check(len(report["boundary"]) == 3 and excluded == ["J1.3", "SW1.4", "U1.4"],
          "omitted RESET loads changed")
    result = report["result"]
    axis, voltage, current = (result[key] for key in ("axis", "voltage", "current"))
    check(result["kind"] == "tran" and len(axis) == len(voltage) == len(current) == 501,
          "expected 501 transient samples on both probes")
    resistance, tau = 10_000, 10_000 * 1e-6
    rise, peak = ANALYSIS["rise_s"], ANALYSIS["voltage_v"]
    max_v = max_i = 0.0
    for j, (t, v, i) in enumerate(zip(axis, voltage, current)):
        check(abs(t - j * ANALYSIS["step_s"]) < 1e-14, f"unexpected time at sample {j}")
        # Closed form for a linear ramp followed by a constant voltage.
        u = min(t, rise)
        drive = peak * u / rise
        exact = peak / rise * (u + tau * math.exp((u - t) / tau) * math.expm1(-u / tau))
        # R7.1 is RESET and R7.2 is 3V3. Charging current is negative.
        err_v = abs(v - exact)
        err_i = abs(i - (exact - drive) / resistance)
        check(err_v < 1e-6 and err_i < 1e-10, f"RC analytical mismatch at {t} s")
        check(abs(i - (v - drive) / resistance) < 1e-12 and (j == 0 or i < 0),
              f"R7 current magnitude or direction at {t} s")
        max_v, max_i = max(max_v, err_v), max(max_i, err_i)
    return dict(status="PASS", scope=RC, excluded_reset_pins=excluded,
                solver_version=result["version"], samples=len(axis), tau_s=tau,
                max_abs_error_v=max_v, max_abs_error_a=max_i,
                readings=[dict(time_s=axis[j], reset_v=voltage[j], r7_a=current[j])
                          for j in (0, 1, 100, 500)])


def regression(home, args, sheet_hash, lib_hash, revision, *, extra_passives=None):
    parts = dict(PARTS)
    nets = dict(NETS)
    for ref, (part_id, connections) in (extra_passives or {}).items():
        check(ref not in parts, f"{ref} is already part of the RESET check")
        parts[ref], nets[ref] = part_id, connections
    # Work on a private copy. Only the sandbox CLI accepts parts.install.
    sheet = home / "AIR31.SchDoc"
    shutil.copyfile(args.sheet, sheet)
    check(digest(sheet) == sheet_hash, "source changed while copying")
    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home),
               PCBCRAFT_LIBRARY_HOME=str(home / "cache"), PCBCRAFT_SPICE_LIBRARY=str(args.library),
               CIRCUITCRAFT_BIN=str(args.circuitcraft), GIT_TERMINAL_PROMPT="0")

    def batch(rows):
        payload = "".join(json.dumps(row) + "\n" for row in rows)
        # Opening and rebinding can return a complete sheet including STEP.
        # Keep only the small results required here or by a subsequent bind.
        results = {}
        with tempfile.TemporaryFile(dir=home) as output:
            proc = subprocess.run([args.pcb, "design", "--batch", "--fail-fast"], input=payload,
                                  env=env, cwd=home, stdout=output, stderr=subprocess.PIPE,
                                  encoding="utf-8", timeout=300)
            output.seek(0)
            for row in rows:
                line = output.readline()
                check(line, f"incomplete pcb batch: {proc.stderr[:400]}")
                if "as" not in row and line.startswith(b'{"result":'):
                    continue
                reply = json.loads(line)
                if "error" in reply:
                    raise RuntimeError(f'{row["method"]}: {reply["error"]}')
                if "as" in row:
                    results[row["as"]] = reply["result"]
            check(proc.returncode == 0 and not output.read(1), f"bad batch: {proc.stderr[:400]}")
        return results

    def job(name, method, params=None, **extras):
        if name:
            extras["as"] = name
        return {"method": method, "params": params or {}, **extras}

    install = dict(path=str(args.library / "release" / "PCBCraft.IntLib"))
    opened = job(None, "document.open", dict(path=str(sheet)))
    coverage = job("coverage", "sheet.model_coverage", dict(references=list(parts)))
    initial = batch([
        job("library", "parts.install", dict(install, preview=True),
            expect={"/current_sha256": "none", "/sha256": lib_hash}),
        job("activate", "parts.install", dict(install, preview=False, expected_current="none",
                                              expected_sha256=lib_hash), expect={"/installed": True}),
        opened, coverage,
    ])["coverage"]
    original = {p["reference"]: p for p in initial["items"]}
    rows = [opened, job("before", "sheet.netlist", expect={"/valid": True})]
    for ref, part_id in parts.items():
        part = original[ref]
        check(part["part_id"] == part_id, f"unexpected source component {ref}")
        params = dict(id=part["id"], part_id=part_id, value=part["value"])
        rows.append(job(ref, "parts.bind", dict(params, preview=True)))
        rows.append(job(None, "parts.bind", dict(params, preview=False),
                        bind={"expected_revision": ref + "#/revision",
                              "expected_model_key": ref + "#/component/model_key"}))
    rows.extend([job("after", "sheet.netlist", expect={"/valid": True}), coverage,
                 job("preview", "sheet.simulate", dict(RC, preview=True),
                     expect={"/partial": True, "/basis": "nominal"}),
                 job("solved", "sheet.simulate", dict(RC, preview=False),
                     bind={"expected_fingerprint": "preview#/fingerprint"})])
    if args.ti_model:
        check(args.ti_model.stat().st_size <= 2 * 1024 * 1024, "oversized model")
        rows.append(job("structure", "sheet.model_preflight", {
            "reference": "U3", "entry_point": "TPS62162_TRANS",
            "source": args.ti_model.read_bytes().decode("ascii"),
        }))
    result = batch(rows)
    check(digest(sheet) == sheet_hash, "temporary schematic was persisted")
    before = result["before"]
    check(before == result["after"], "sheet.netlist changed during binding")
    connected = pins(before, nets)
    models = result["coverage"]
    check(models["configured"] and not models["library_error"] and
          models["library"]["sha256"] == lib_hash, "model library mismatch")
    items = {p["reference"]: p for p in models["items"]}
    for ref, part_id in parts.items():
        part = items[ref]
        check(part["id"] == original[ref]["id"] and part["part_id"] == part_id,
              f"component identity changed: {ref}")
        if ref != "U3":
            check(part["status"] == "nominal" and part["element"] == ref[0] and
                  tuple(part["nets"]) == nets[ref], f"{ref} model unavailable")
    regulator = items["U3"]
    check(regulator["value"] == "TPS62162DSGR" and items["L4"]["value"] == "2.2uH",
          "unexpected regulator or inductor")
    if regulator["status"] == "spice":
        reason = "U3 has a model. The full converter still needs its own verified test setup."
    else:
        check(regulator["status"] == "review" and "缺少已复核的电路模型" in regulator["reason"],
              f'unexpected U3 issue: {regulator.get("reason")}')
        reason = regulator["reason"]
    check(result["solved"]["fingerprint"] == result["preview"]["fingerprint"],
          "simulation fingerprint changed")
    report = dict(sheet_sha256=sheet_hash, library_revision=revision, library_sha256=lib_hash,
                  netlist_unchanged=True, nets=len(before["nets"]), pins=connected,
                  models={r: dict(part_id=p["part_id"], value=p["value"],
                                  before=original[r]["status"], after=p["status"])
                          for r, p in items.items()},
                  power_stage=dict(status="HOLD", simulated=False, reason=reason),
                  reset_rc=verify_reset(result["solved"]))
    if args.ti_model:
        report["model_preflight"] = result["structure"]
    if extra_passives:
        report["rail_pins"] = {
            net["name"]: sorted(f'{p["reference"]}.{p["pin"]}' for p in net["pins"])
            for net in before["nets"] if net["name"] in NETS["U3"] and net["name"] != "GND"
        }
    return report


def check_vendor_model(model, report, solver, home):
    # A read-only diagnostic for the TI transient library. It never grants
    # approval, installs the model, or executes the vendor project files.
    check(model.stat().st_size <= 2 * 1024 * 1024, "oversized model")
    raw = model.read_bytes()
    lines = raw.decode("ascii").splitlines()
    logical = []
    for line in lines:
        line = line.strip()
        if line.startswith("+") and logical:
            logical[-1] += " " + line[1:].strip()
        elif line and not line.startswith("*"):
            logical.append(line)
    headers = [line.upper().split() for line in logical if line.lower().startswith(".subckt ")]
    primary, = (row for row in headers if row[1] == "TPS62162_TRANS")
    symbols = report["pins"]["U3"]
    by_name = {("ETPAD" if pin["name"] == "EP" else pin["name"]): number
               for number, pin in symbols.items()}
    ports = primary[2:]
    check(len(ports) == 9 and set(ports) == set(by_name), "TI model port set mismatch")
    mapping = [dict(port=name, pin=by_name[name], net=symbols[by_name[name]]["net"])
               for name in ports]
    check([row["pin"] for row in mapping] == list("234198567"),
          "unexpected TI model port order")
    check(not any(re.match(r"^\.(inc(lude)?|lib|control|shell)\b", line, re.I) for line in logical),
          "external resources are not accepted")
    structure = report["model_preflight"]
    checked = [dict(port=p["name"], pin=p["symbol_pin"], net=p["net"]) for p in structure["ports"]]
    check(structure["sha256"] == hashlib.sha256(raw).hexdigest() and
          structure["subcircuit_count"] == len(headers) and structure["pins_matched"] and
          not structure["simulated"] and not structure["reviewed"] and checked == mapping,
          "PCBCraft preflight disagrees with independent model or terminal check")
    probe = subprocess.run([solver, "check", "-"], input=raw, cwd=home,
                           capture_output=True, timeout=15)
    if probe.returncode:
        error = json.loads(probe.stderr)["error"]
        check(error, "missing parser diagnostic")
    else:
        error = None
    return dict(status="HOLD", sha256=hashlib.sha256(raw).hexdigest(), port_map=mapping,
                subcircuits=len(headers), parser_error=error, simulated=False,
                reviewed=False, kind="vendor_library_compatibility_only")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sheet", type=Path, required=True, help="AIR 31.SchDoc")
    parser.add_argument("--library", type=Path, required=True, help="PCBCraft library root")
    parser.add_argument("--pcb", type=Path, default=ROOT / "target/debug" / ("pcb" + EXE))
    parser.add_argument("--circuitcraft", type=Path,
                        default=ROOT.parent / "circuitcraft/target/release" / ("circuitcraft" + EXE))
    parser.add_argument("--ti-model", type=Path, help="optional TI TPS62162_TRANS.lib from SLVM430B")
    parser.add_argument("--result", type=Path, help="new verification JSON outside library")
    args = parser.parse_args()
    for key in ("sheet", "library", "pcb", "circuitcraft"):
        setattr(args, key, getattr(args, key).resolve(strict=True))
    if args.result:
        check(args.library not in args.result.resolve().parents and not args.result.exists(),
              "--result needs a new file outside the library")
    release = args.library / "release"
    bundle = release / "PCBCraft.IntLib"
    inputs = (args.sheet, bundle, release / "manifest.json", args.library / "models/manifest.json")
    hashes = [digest(path) for path in inputs]
    manifest = json.loads(inputs[2].read_bytes())
    check(manifest["file"] == bundle.name and manifest["sha256"] == hashes[1],
          "release manifest does not match PCBCraft.IntLib")
    with tempfile.TemporaryDirectory(prefix="pcbcraft-air31-") as tmp:
        report = regression(Path(tmp).resolve(), args, hashes[0], hashes[1], manifest["revision"])
        if args.ti_model:
            report["vendor_probe"] = check_vendor_model(args.ti_model.resolve(strict=True),
                                                        report, args.circuitcraft, tmp)
    check([digest(path) for path in inputs] == hashes, "source or library changed")
    text = json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True, allow_nan=False)
    if args.result:
        with args.result.open("x", encoding="utf-8") as stream:
            stream.write(text + "\n")
    print(text)


if __name__ == "__main__":
    main()
