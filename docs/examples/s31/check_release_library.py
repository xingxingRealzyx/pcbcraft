"""Check release-library enforcement on an existing S31 demo and a throwaway sheet.

Use a production CLI with an already synced public catalog. No saves or installs.
See release-library.md for the isolated demo setup and optional legacy board.
"""

import argparse
import json
import os
from pathlib import Path
import subprocess

if not __debug__:
    raise SystemExit("Use Python with assertions enabled.")

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("demo", type=Path, help="S31_OUT with the original verify.json")
parser.add_argument("candidate", type=Path, help="S31-Wired.IntLib from prepare_library.py")
parser.add_argument("--legacy", nargs=2, type=Path, metavar=("SCH", "PCB"))
args = parser.parse_args()
pcb = os.environ.get("PCB", "pcb")
if "PCBCRAFT_LIBRARY_HOME" in os.environ:
    raise SystemExit("Unset PCBCRAFT_LIBRARY_HOME and point PCB at the production CLI.")

report = {"rejected": {}}


def call(method, *, reject=None, **params):
    proc.stdin.write(json.dumps(dict(method=method, params=params)) + "\n")
    proc.stdin.flush()
    reply = json.loads(proc.stdout.readline())
    if reject:
        assert reply.get("error"), f"Unexpectedly accepted {method}: {reject}"
        report["rejected"][reject] = reply["error"]
        return
    assert "result" in reply, (method, reply.get("error"))
    return reply["result"]


def placement():
    catalog = call("parts.list")
    assert catalog["managed_by"] == "github" and catalog["commit"] and catalog["total"]
    report["catalog"] = {k: v for k, v in catalog.items() if k != "items"}
    known = catalog["items"][0]["part_id"]
    assert all(item["part_id"] != "__not_in_release__" for item in catalog["items"])
    library = call("document.open", path=str(args.candidate.resolve()))["active"]
    call("document.new", kind="sch")
    call("parts.install", path=str(args.candidate.resolve()), preview=True, reject="local_install")
    call(
        "sheet.place_component", library_id=library, component_id="R_0402",
        reference="R1", x=0, y=0, reject="draft_library",
    )
    call("object.add", object=dict(type="component", x=0, y=0), reject="bare_component")
    call("parts.place", part_id="__not_in_release__", reject="unknown_id")
    call("parts.place", part_id=known, expected_model_key="stale", reject="stale_model")
    assert not call("document.get")["data"]["objects"]
    keys = {}
    for i, item in enumerate(catalog["items"]):
        part = call("parts.inspect", part_id=item["part_id"])
        assert part["origin"]["baseline"]
        reference = item["prefix"] + str(i + 1)
        keys[item["part_id"]] = {"reference": reference, "model_key": part["model_key"]}
        call(
            "parts.place", part_id=item["part_id"], expected_model_key=part["model_key"],
            reference=reference, x=(i % 6) * 120_000_000, y=(i // 6) * 120_000_000,
        )
    sheet = call("parts.audit")
    call("sheet.to_pcb", layer_count=4)
    call("object.add", object=dict(type="footprint", x=0, y=0), reject="bare_footprint")
    board = call("parts.audit")
    assert len(keys) == catalog["total"] == sheet["counts"]["baseline"] == board["counts"]["baseline"]
    assert board["part_lock"] == sheet["part_lock"]
    for item in keys.values():
        assert board["part_lock"][item["reference"]]["model_key"] == item["model_key"]
    report["placement"] = dict(sheet=sheet["counts"], board=board["counts"], models=keys)


def legacy(sheet, board):
    call("document.open", path=str(sheet.resolve()))
    sch = call("parts.audit")
    assert sch["part_lock"] is None
    call("sheet.to_pcb", reject="legacy_conversion")
    call("document.open", path=str(board.resolve()))
    audit = call("parts.audit")
    assert audit["part_lock"] is None
    preview = call("board.export", format="release", preview=True, block_warnings=True)
    assert not preview["ready"] and preview["preview_sha256"] is None and preview["parts_error"]
    original = call("document.get")
    fp = next(o for o in original["data"]["objects"] if o["type"] == "footprint")
    task = call(
        "task.create", objective="Check legacy part isolation", expected_revision=original["revision"]
    )
    call(
        "task.trial", task_id=task["task_id"], name="Change a part",
        updates=[dict(id=fp["id"], changes={"model_key": "invalid"})], reject="trial_replace",
    )
    call(
        "task.trial", task_id=task["task_id"], name="Insert a part",
        add=[dict(id="extra", type="footprint", x=0, y=0)], reject="trial_insert",
    )
    assert call("document.get")["data"] == original["data"]
    report["legacy"] = dict(
        sheet=sch["counts"], board=audit["counts"], task_created=True,
        fabrication_error=preview["parts_error"],
    )


def project():
    params = json.loads((args.demo / "verify.json").read_text())
    params["path"] = str((args.demo / "S31").resolve())
    plan = json.loads(Path(__file__).with_name("plan.json").read_text())
    assert params["expected_plan_sha256"] == plan["plan_sha256"]
    run = subprocess.run(
        [pcb, "project", "verify", "--params", json.dumps(params)], capture_output=True, text=True
    )
    assert run.returncode and run.stdout, run.stderr
    review = json.loads(run.stdout)
    assert review["status"] == "HOLD" and review["stages"]["plan"] == "PASS"
    assert review["stages"]["parts"] == review["stages"]["fabrication"] == "HOLD"
    errors = review["fabrication"]["inspection"]["diagnostics"]
    assert any(d["code"] == "PARTS_OUTSIDE_LIBRARY" for d in errors)
    counts = {}
    for name, audit in review["parts"].items():
        assert audit["part_lock"] is None and audit["commit"] == report["catalog"]["commit"]
        counts[name] = audit["counts"]
    report["demo"] = dict(
        status=review["status"], stages=review["stages"], counts=counts,
        plan_sha256=review["plan_sha256"],
    )


with subprocess.Popen(
    [pcb, "design", "--batch"], text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE
) as proc:
    placement()
    legacy(*(args.legacy or (args.demo / "S31/S31 Wired.SchDoc", args.demo / "S31/S31 Wired.PcbDoc")))
    proc.stdin.close()
    assert proc.wait() == 0
project()
print(json.dumps(report, ensure_ascii=False, indent=2))
