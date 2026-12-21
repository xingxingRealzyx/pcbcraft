"""Build a separate, unreviewed PCBCraft library in a new demo directory only."""

from hashlib import sha256
import json
import subprocess
from library import LIBRARY_ID, MANIFEST, PCB, ROOT, check_catalog, demo_home, manifest, placements


def source_items():
    data = manifest()
    common = {k: data[k] for k in ("kind", "library_id", "revision")}
    items = []
    for name, spec in data["parts"].items():
        metadata = {k: spec[k] for k in ("manufacturer", "mpn", "evidence", "notes") if k in spec}
        item = dict(part_id=name, origin={**common, **metadata})
        for facet, ext in (("symbol", "kicad_sym"), ("footprint", "kicad_mod")):
            path = ROOT / f"{name}.{ext}"
            if path.resolve().parent != ROOT or path.is_symlink():
                raise ValueError(f"Expected a local S31 library source for {name}")
            if sha256(path.read_bytes()).hexdigest() != spec[f"{facet}_sha256"]:
                raise ValueError(f"S31 source checksum mismatch for {path.name}")
            item[facet + "_path"] = str(path)
        items.append(item)
    items.extend(dict(part_id=key, template_id=key) for key in data["templates"])
    assert len(items) == 13 and {p["part_id"] for p in items} == set(placements().values())
    return items


def parts(method, **params):
    return json.loads(
        subprocess.check_output([PCB, "parts", method, "--params", json.dumps(params)])
    )


def prepare():
    if not __debug__:
        raise SystemExit("Validation requires Python assertions.")
    home = demo_home()
    items = source_items()
    # Do not inspect, replace or add to an existing personal installation.
    try:
        home.mkdir(mode=0o700, exist_ok=False)
    except FileExistsError:
        raise SystemExit(f"Choose a fresh S31 demo library directory. Already exists: {home}")
    candidate = home / "candidate" / f"{LIBRARY_ID}.IntLib"
    candidate.parent.mkdir()
    path = str(candidate)
    built = parts("build", path=path, library_id=LIBRARY_ID, items=items)
    assert built["total"] == 13 and candidate.is_file()
    preview = parts("install", path=path, preview=True)
    assert not preview["installed"] and preview["current_sha256"] == "none"
    assert preview["library_id"] == LIBRARY_ID and preview["total"] == 13
    assert preview["sha256"] == built["sha256"] == sha256(candidate.read_bytes()).hexdigest()
    installed = parts(
        "install",
        path=path,
        preview=False,
        expected_sha256=preview["sha256"],
        expected_current=preview["current_sha256"],
    )
    assert installed["installed"] and installed["sha256"] == preview["sha256"]
    check_catalog(preview)
    receipt = {k: preview[k] for k in ("library_id", "revision", "sha256", "total")}
    receipt["manifest_sha256"] = sha256(MANIFEST.read_bytes()).hexdigest()
    (home / "s31-demo.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    print("Active S31 demo library", receipt)


if __name__ == "__main__":
    prepare()
