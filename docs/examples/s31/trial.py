"""Read-only stress tests in temporary PCBCraft sessions. No project save calls."""

import sys, os, json, subprocess, hashlib
from pathlib import Path
from library import active_parts

active_parts()

root = Path(os.environ.get("S31_OUT", "current"))
src = root / "S31" / "S31 Wired.PcbDoc"
original = src.read_bytes()
pcb = os.environ.get("PCB", "pcb")
failed = []
assert set(sys.argv[1:]) <= {"usb", "io"}


def coordinates(result):
    return [{k: v for k, v in item.items() if k != "id"} for item in result["segments"]]


for name, nets in [("usb", ["USB_DP", "USB_DM"]), ("io", ["GPIO8", "GPIO9", "GPIO10", "GPIO11"])]:
    if len(sys.argv) > 1 and name not in sys.argv[1:]:
        continue
    session = subprocess.Popen(
        [pcb, "design", "--batch"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
    )

    def call(method, **params):
        session.stdin.write(json.dumps(dict(method=method, params=params)) + "\n")
        session.stdin.flush()
        rep = json.loads(session.stdout.readline())
        if "error" in rep:
            raise ValueError(rep["error"])
        return rep["result"]

    report = {
        "source_sha256": hashlib.sha256(original).hexdigest(),
        "nets": nets,
        "session_only": True,
    }
    call("document.open", path=str(src))
    data = call("document.get")["data"]["objects"]
    ids = {o["name"]: o["id"] for o in data if o["type"] == "pad"}
    tracks = [o["id"] for o in data if o["type"] == "track" and o["net"] in nets]
    assert tracks
    report["removed_tracks"] = len(tracks)
    call("object.remove_many", ids=tracks)
    before = call("document.get")
    report["planning"] = call("board.routing_plan")
    assert report["planning"]["next"] == ("differential" if name == "usb" else "bus")
    try:
        method = "board.route_pair" if name == "usb" else "board.route_bus"
        params = (
            dict(
                ids=[ids[s] for s in ["U1-44", "J3-3", "U1-45", "J3-2"]],
                layer="F.Cu",
                target_ohm=90,
                gap=170000,
                tolerance_pct=10,
                reference_layer="In1.Cu",
            )
            if name == "usb"
            else dict(group="GPIO", width=150000)
        )
        result = call(method, **params, preview=True)
        assert before == call("document.get")
        report["preview"] = result
        ticket = {
            k: v
            for k, v in [
                ("expected_revision", result.get("revision")),
                ("expected_fingerprint", result.get("trial_fingerprint")),
            ]
            if v is not None
        }
        report["applied_in_memory"] = call(method, **params, preview=False, **ticket)
        applied = report["applied_in_memory"]
        assert not result["committed"] and applied["committed"]
        assert result["revision"] + 1 == applied["revision"]
        assert coordinates(result) == coordinates(applied)
        assert set(item["net"] for item in applied["segments"]) == set(nets)
        if name == "io":
            assert result["trial_fingerprint"] == applied["trial_fingerprint"]
            assert applied["measurement"]["status"] == "pass"
        else:
            assert applied["impedance"]["within_tolerance"]
        report["refill"] = call("board.pour")
        report["drc"] = call("board.drc")
        group = report["drc"]["routing_groups"][0]
        pair = report["drc"]["pair_analysis"][0]
        assert report["drc"]["unconnected_count"] == 0
        assert pair["complete"] and pair["length_delta_nm"] == 0
        assert all(wire["unreferenced_nm"] == 0 for wire in pair["nets"])
        assert all(item["status"] == "pass" for item in report["drc"]["decoupling"])
        if name == "usb":
            print(
                name,
                "skew nm",
                pair["length_delta_nm"],
                "impedance",
                applied["impedance"]["estimated_ohm"],
            )
        else:
            print(
                name,
                "skew nm",
                group["skew_nm"],
                "spread ps",
                group["delay_spread_ps"],
                group["status"],
            )
        if group["status"] != "pass" or not report["drc"]["valid"] or report["drc"]["diagnostics"]:
            failed.append(name)
        print(
            name,
            "DRC",
            report["drc"]["valid"],
            report["drc"]["unconnected_count"],
            [d["code"] for d in report["drc"]["diagnostics"]],
        )
    except ValueError as err:
        report["error"] = str(err)
        failed.append(name)
        print(name, "Error", str(err)[:400])
        report["atomic_rejection"] = before == call("document.get")
        assert report["atomic_rejection"]
    session.stdin.close()
    session.wait()
    assert original == src.read_bytes()
    (root / f"trial-{name}.json").write_text(json.dumps(report, ensure_ascii=False, indent=2))
if failed:
    sys.exit("Rejected: " + ",".join(failed))
