"""S31-Wired demo library. Never use PCBCraft's default or personal library."""

from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess

LIBRARY_ID = "S31-Wired"
ROOT = Path(__file__).resolve().parent
MANIFEST = ROOT / "manifest.json"
PCB = os.environ.get("PCB", "pcb")


def demo_home():
    home = Path(os.environ.get("PCBCRAFT_LIBRARY_HOME", ""))
    if not home.is_absolute() or home.is_symlink():
        raise SystemExit('Set PCBCRAFT_LIBRARY_HOME to an isolated absolute path.')
    if home.resolve().is_relative_to((Path.home() / ".pcbcraft").resolve()):
        raise SystemExit("The S31 example cannot use the default personal library directory.")
    return home


def manifest():
    data = json.loads(MANIFEST.read_text(encoding="utf-8"))
    if (data["kind"], data["library_id"], data["revision"]) != ("generated", "s31-wired", "1"):
        raise ValueError("Unexpected S31 source library or revision")
    if data["review_status"] != "unreviewed":
        raise ValueError("Expected unreviewed S31 project sources")
    return data


def placements():
    data = manifest()
    if set(data["templates"]) != {"C_0402", "C_0603", "R_0402", "L_0402"}:
        raise ValueError("Unexpected S31 template selection")
    mapping = {}
    for name, refs in data["templates"].items():
        for ref in refs:
            if ref in mapping:
                raise ValueError(f"Duplicate template assignment for {ref}")
            mapping[ref] = name
    if len(mapping) != 31:
        raise ValueError("Expected 31 placements from four templates")
    for name, spec in data["parts"].items():
        for ref in spec["references"]:
            if ref in mapping:
                raise ValueError(f"Duplicate S31 assignment for {ref}")
            mapping[ref] = name
    if len(mapping) != 44 or len(set(mapping.values())) != 13:
        raise ValueError("Expected 13 library IDs for 44 placements")
    return mapping


def check_catalog(expected):
    result = json.loads(subprocess.check_output([PCB, "parts", "list"]))
    actual = result["library"]
    if any(actual[k] != expected[k] for k in ("library_id", "revision", "sha256")):
        raise ValueError("Active library differs from the isolated S31 installation")
    mapping = placements()
    ids = [p["part_id"] for p in result["items"]]
    if result["total"] != len(ids) or len(ids) != 13 or set(ids) != set(mapping.values()):
        raise ValueError("The active library does not contain exactly the S31 parts")
    return mapping


def active_parts():
    if not __debug__:
        raise SystemExit("Validation requires Python assertions.")
    receipt = demo_home() / "s31-demo.json"
    if not receipt.is_file():
        raise SystemExit("Run prepare_library.py in a fresh, isolated library first.")
    expected = json.loads(receipt.read_text(encoding="utf-8"))
    if expected["library_id"] != LIBRARY_ID or expected["manifest_sha256"] != sha256(
        MANIFEST.read_bytes()
    ).hexdigest():
        raise ValueError("S31 library receipt does not match the source manifest")
    return check_catalog(expected)


def check_origin(part_id, origin, data):
    assert origin["kind"] == "integrated" and origin["library_id"] == LIBRARY_ID
    assert origin["baseline"] and origin["status"] == "unreviewed"
    facets = origin["facets"]
    assert all(facets[k]["status"] == "ready" for k in ("symbol", "land"))
    assert all(facets[k]["status"] == "missing" for k in ("body", "time", "freq"))
    if part_id in data["templates"]:
        assert origin["original_kind"] == "builtin"
        return
    spec = data["parts"][part_id]
    assert origin["original_kind"] == data["kind"]
    assert origin["original_library_id"] == data["library_id"]
    assert origin["original_revision"] == data["revision"]
    for key in ("evidence", "notes", "manufacturer", "mpn"):
        if key in spec:
            assert origin[key] == spec[key]
    for facet, ext, key in (("symbol", "sym", "symbol_sha256"), ("land", "mod", "footprint_sha256")):
        assert facets[facet]["source_file"] == f"{part_id}.kicad_{ext}"
        assert facets[facet]["source_sha256"] == spec[key]
