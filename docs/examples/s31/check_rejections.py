"""Verify that two defective S31 copies cannot reuse the original release evidence."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from library import active_parts

active_parts()

pcb = os.environ.get("PCB", "pcb")
root = Path(os.environ.get("S31_OUT", "current"))
board = root / "S31" / "S31 Wired.PcbDoc"
original = board.read_bytes()
request = json.loads((root / "verify.json").read_text())
verified = json.loads((root / "verification.json").read_text())
assert verified["passed"] and verified["plan_sha256"] == request["expected_plan_sha256"]


def run(command, params):
    return subprocess.run(
        [pcb, "project", command, "--params", json.dumps(params)], capture_output=True, text=True
    )


def check(stage):
    # Inject faults in serialized input so the editor cannot auto-repair them.
    with tempfile.TemporaryDirectory() as folder:
        project = Path(folder) / "S31"
        shutil.copytree(root / "S31", project)
        # Use a standalone copy so deliberate faults reach the rule/coverage
        # checks instead of invalidating the project member's cache key.
        standalone = Path(folder) / board.name
        subprocess.run(
            [
                pcb, "design", "document.save_as", "--open", str(board),
                "--params", json.dumps({"path": str(standalone)}),
            ],
            stdout=subprocess.DEVNULL,
            check=True,
        )
        doc = json.loads(standalone.read_bytes())
        data = doc["data"]
        if stage == "routing_rules":
            group = data["rules"]["routing_groups"][0]
            assert group["name"] == "GPIO" and group["max_delay_ps"] == 28
            group["max_delay_ps"] = 999
        else:
            zones = [
                o
                for o in data["objects"]
                if o["type"] == "zone" and not o.get("generated") and o["layer"] == "B.Cu"
            ]
            assert len(zones) == 1
            data["objects"].remove(zones[0])
        (project / board.name).write_text(json.dumps(doc, ensure_ascii=False))
        params = dict(request, path=str(project))
        result = run("verify", params)
        assert result.returncode and result.stdout, result.stderr
        review = json.loads(result.stdout)
        assert review["status"] == "HOLD" and review["stages"][stage] == "HOLD"
        assert review["fingerprint"] != verified["fingerprint"]
        assert review["plan_sha256"] == verified["plan_sha256"]
        dest = Path(folder) / "denied"
        publish = run(
            "publish",
            dict(params, expected_fingerprint=verified["fingerprint"], destination=str(dest)),
        )
        assert publish.returncode and "HOLD" in publish.stderr and not dest.exists()
        return dict(blockers=review["blockers"], release_blocked=True)


report = {
    "source_sha256": hashlib.sha256(original).hexdigest(),
    "plan_sha256": verified["plan_sha256"],
    "relaxed_gpio_delay": check("routing_rules"),
    "missing_bottom_pour": check("copper_pour"),
}
assert original == board.read_bytes()
(root / "rejections.json").write_text(json.dumps(report, indent=2) + "\n")
print(report)
