"""Run non-mutating evaluations against one saved, linked PCBCraft target."""

import os, subprocess, json, hashlib
from pathlib import Path
from library import active_parts, check_origin, manifest

part_ids = active_parts()

pcb = os.environ.get("PCB", "pcb")
root = Path(os.environ.get("S31_OUT", "current"))
board = root / "S31" / "S31 Wired.PcbDoc"


def snapshot():
    return hashlib.sha256(board.read_bytes()).hexdigest()


source = snapshot()
cases = json.load(open("requirements.json"))["policy"]["simulations"]


def check_parts():
    raw = subprocess.check_output([pcb, "design", "parts.audit", "--open", str(board)])
    assert source == snapshot()
    (root / "parts-audit.json").write_bytes(raw)
    audit = json.loads(raw)
    print("parts.audit", audit["total"], audit["counts"])
    assert audit["total"] == len(audit["items"]) == 44
    assert audit["counts"]["baseline"] == 44 and audit["counts"]["unreviewed"] == 44
    assert not any(audit["counts"][k] for k in ("unknown", "changed", "unbound"))
    data = manifest()
    by_ref = {item["reference"]: item for item in audit["items"]}
    assert set(by_ref) == set(part_ids)
    for ref, part_id in part_ids.items():
        row = by_ref[ref]
        origin = row["origin"]
        assert origin["part_id"] == part_id
        check_origin(part_id, origin, data)
        if "mpn" in origin:
            assert row["value"] == origin["mpn"]
    assert len({item["model_key"] for item in audit["items"]}) == 13
    schematic = board.with_suffix(".SchDoc")
    sheet = json.loads(
        subprocess.check_output([pcb, "design", "parts.audit", "--open", str(schematic)])
    )
    assert sheet["counts"] == audit["counts"]
    assert sheet["part_lock"] == audit["part_lock"] and len(audit["part_lock"]) == 44


check_parts()


def run(method, **params):
    r = subprocess.run(
        [pcb, "board", method, "--open", str(board), "--params", json.dumps(params)],
        check=True,
        stdout=subprocess.PIPE,
    )
    assert source == snapshot()
    data = json.loads(r.stdout)
    (root / (method + ".json")).write_bytes(r.stdout)
    return data


z = run(
    "impedance",
    net="USB_DP",
    negative_net="USB_DM",
    layer="F.Cu",
    reference_layer="In1.Cu",
    target_ohm=90,
    gap=170000,
    tolerance_pct=10,
)
assert z["within_tolerance"] and z["width_nm"] == 180000 and not z["reference_assumed"]
print("USB pair", z["estimated_ohm"], "ohm")
for method in ["routing-plan", "routing-report", "routing-audit"]:
    a = run(method)
    print(method, a["valid"], len(a.get("nets", [])), len(a.get("waived", [])))
    assert a["valid"] and not a.get("waived")
    if method != "routing-plan":
        assert len(a["nets"]) == len(json.load(open("requirements.json"))["required_nets"])
for method in ["beautify", "optimize-topology"]:
    a = run(
        method,
        preview=True,
        nets=["GPIO8", "GPIO9", "GPIO10", "GPIO11", "RXD", "TXD", "BOOT", "USB_DP", "USB_DM"],
        simulations=cases,
    )
    print(
        method,
        "steps",
        a["steps"],
        "accepted",
        a["accepted"],
        "committed",
        a["committed"],
        "rejected",
        str(a["rejected"])[:200],
    )
    assert not a["committed"] and a["baseline_simulations"]["counts"]["satisfied"] == len(cases)
