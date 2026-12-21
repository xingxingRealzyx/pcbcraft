"""Exercise PCBCraft placement exchange and ArrayCraft with synthetic test data.

With the two repositories side by side, run from PCBCraft:
  cargo build --locked -p pcb-cli --features library-sandbox
  cargo build --release --locked --manifest-path ../arraycraft/Cargo.toml
  python3 tools/check_arraycraft.py
"""
import argparse
import csv
import hashlib
import json
import math
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import wave


ROOT = Path(__file__).resolve().parents[1]
ARRAY = ROOT.parent / "arraycraft"
EXE = ".exe" if os.name == "nt" else ""
PART = "TEST-MIC-001"
MPN = "TEST-ONLY"
THICKNESS_NM = 1_200_000
CHANNELS = ["MIC2", "MIC1", "MIC6", "MIC3", "MIC5", "MIC4"]
# Physical footprint origins in nm, side, rotation, independently calculated
# acoustic port in mm and unit axis. The top surface lies at z = 0.
PLACEMENTS = {
    "MIC1": (25_000_000, 0, "top", 0, [25.25, 0.5, 0.5], [0, 0.6, 0.8]),
    "MIC2": (12_500_000, 21_650_000, "bottom", -90, [12, 21.4, -1.7], [-0.6, 0, -0.8]),
    "MIC3": (-12_500_000, 21_650_000, "top", 90, [-13, 21.9, 0.5], [-0.6, 0, 0.8]),
    "MIC4": (-25_000_000, 0, "top", 180, [-25.25, -0.5, 0.5], [0, -0.6, 0.8]),
    "MIC5": (-12_500_000, -21_650_000, "bottom", 0, [-12.25, -22.15, -1.7], [0, -0.6, -0.8]),
    "MIC6": (12_500_000, -21_650_000, "bottom", 180, [12.25, -21.15, -1.7], [0, 0.6, -0.8]),
}


def check(valid, message):
    if not valid:
        raise AssertionError(message)


def near(values, expected):
    return len(values) == len(expected) and all(
        math.isclose(a, b, rel_tol=0, abs_tol=1e-9) for a, b in zip(values, expected))


def easyeda():
    # Synthetic two-pin part. No vendor file, published model or real device.
    return {
        "dataStr": {
            "head": {"docType": 2, "x": 50, "y": 60, "c_para": {"pre": "MIC?", "name": MPN}},
            "shape": [
                "R~40~50~~~20~20~#000~1~0~none",
                "P~show~1~1~30~55~180~p1^^30~55^^M30,55h10~#000^^1~43~55~0~OUT^^1~35~55~0~1^^0^^0",
                "P~show~1~2~70~65~0~p2^^70~65^^M60,65h10~#000^^1~56~65~0~GND^^1~65~65~0~2^^0^^0",
            ],
        },
        "packageDetail": {"dataStr": {
            "head": {"docType": 4, "x": 4000, "y": 3000, "c_para": {"package": "TEST-MIC"}},
            "shape": ["PAD~RECT~3997~3000~2~3~1~~1~0~~0~p1~0~~Y~0",
                      "PAD~RECT~4003~3000~2~3~1~~2~0~~0~p2~0~~Y~0"],
        }},
    }


def build_board(run, home):
    source = home / "TEST-ONLY.json"
    source.write_text(json.dumps(easyeda()), encoding="utf-8")
    library = str(home / "Test.IntLib")
    raw = str(home / "Unplaced.PcbDoc")
    board = home / "Array.PcbDoc"
    rows = []

    def add(method, **params):
        rows.append({"method": method, "params": params})

    def submit():
        data = "".join(json.dumps(row) + "\n" for row in rows)
        rows.clear()
        output = run("design", "--batch", "--fail-fast", text=data)
        return [json.loads(line)["result"] for line in output.splitlines()]

    add("parts.build", path=library, library_id="ArrayTest", items=[{
        "part_id": PART, "format": "easyeda", "symbol_path": str(source),
        "origin": {"library_id": "ArrayTest", "revision": "1", "mpn": MPN},
    }])
    add("parts.install", path=library, preview=True)
    rows[-1].update({"as": "preview", "expect": {"/current_sha256": "none", "/total": 1}})
    add("parts.install", path=library, preview=False, expected_current="none")
    rows[-1].update(bind={"expected_sha256": "preview#/sha256"}, expect={"/installed": True})
    add("document.new", kind="sch", name="ArrayTest")
    for i, ref in enumerate([*PLACEMENTS, "MIC7"]):
        add("parts.place", part_id=PART, reference=ref, x=0, y=i * 10_000_000)
    add("sheet.to_pcb", board_thickness_nm=THICKNESS_NM, layer_count=2)
    add("document.save_as", path=raw)
    add("object.list")
    results = submit()
    sha = results[1]["sha256"]
    ids = {o["name"]: o["id"] for o in results[-1]["objects"] if o["type"] == "footprint"}
    check(ids.keys() == {*PLACEMENTS, "MIC7"}, "schematic transfer lost footprints")

    add("document.open", path=raw)
    for ref, (x, y, side, rotation, _, _) in PLACEMENTS.items():
        layer = "Top Layer" if side == "top" else "Bottom Layer"
        add("object.update", id=ids[ref], changes=dict(x=x, y=y, rotation=rotation, layer=layer))
    add("object.update", id=ids["MIC7"], changes={"dnp": True})
    add("document.save_as", path=str(board))
    submit()

    original = board.read_bytes()
    exported = home / "exported.json"
    run("board", "array-placements", "--part-id", PART, "--open", board, "--result", exported)
    check(board.read_bytes() == original, "array export modified the board")
    snapshot = json.loads(exported.read_text(encoding="utf-8"))
    check(snapshot["format"] == "pcbcraft.array-placements/1"
          and snapshot["library_sha256"] == sha and snapshot["library_revision"] is None
          and snapshot["part_id"] == PART and snapshot["mpn"] == MPN
          and snapshot["thickness_nm"] == THICKNESS_NM and snapshot["dnp"] == ["MIC7"],
          "incorrect placement identity or stackup")
    placements = snapshot["placements"]
    check([p["reference"] for p in placements] == sorted(PLACEMENTS), "board placement order")
    for p in placements:
        x, y, side, angle, _, _ = PLACEMENTS[p["reference"]]
        check(p["origin_nm"] == [x, y] and p["side"] == side and p["rotation_deg"] == angle % 360,
              f"incorrect footprint origin or orientation for {p['reference']}")
    return snapshot


def bind(run, home, example, board):
    model = {
        "format": "craft.microphone/1", "part_id": PART, "mpn": MPN,
        "basis": "estimated", "source": "Synthetic regression fixture only",
        "library_revision": 1, "library_sha256": board["library_sha256"],
        "port_mm": [0.25, 0.5, 0.5], "axis": [0, 0.6, 0.8], "pattern": "omni", "response": [],
    }
    model["model_sha256"] = hashlib.sha256(json.dumps(model, sort_keys=True).encode()).hexdigest()
    path = home / "Synthetic.json"
    path.write_text(json.dumps(model), encoding="utf-8")
    bound = json.loads(run("bind", example, path))
    check(bound["microphone"] == model, "synthetic model changed during bind")
    return bound


def remap(run, bound, board):
    request = dict(design=bound, board=board)
    preview = json.loads(run("pcb", "-", text=json.dumps(request)))
    check("design" not in preview and preview["board"] == board
          and [r["reference"] for r in preview["rows"]] == sorted(PLACEMENTS),
          "preview must preserve board order and require explicit channel mapping")

    request["channels"] = CHANNELS
    mapped = json.loads(run("pcb", "-", text=json.dumps(request)))
    design = mapped["design"]
    check(mapped["board"] == board and design["microphone"] == bound["microphone"]
          and design["pcb"]["board"] == board and design["pcb"]["channels"] == CHANNELS,
          "PCB provenance missing")
    check([r["reference"] for r in mapped["rows"]] == CHANNELS
          and [e["id"] for e in design["elements"]] == CHANNELS, "WAV channel reordering")
    for row, element in zip(mapped["rows"], design["elements"]):
        ref = row["reference"]
        _, _, side, _, port, axis = PLACEMENTS[ref]
        check(row["side"] == side, f"{ref} side")
        for record in (row, element):
            check(near(record["position_mm"], port) and near(record["axis"], axis),
                  f"wrong acoustic position or axis for {ref}")

    for changes, error in [
        (dict(board=dict(board, library_sha256="0" * 64)), "SHA-256"),
        (dict(board=dict(board, mpn="OTHER")), "MPN"),
        (dict(channels=CHANNELS[:-1]), "声道数"),
        (dict(channels=[*CHANNELS[:-1], "MIC2"]), "重复"),
        (dict(channels=[*CHANNELS[:-1], "MIC7"]), "未装配"),
    ]:
        run("pcb", "-", text=json.dumps(dict(request, **changes)), reject=error)
    return design


def plane_wave(path, angle, rate, speed):
    # Independent source geometry in WAV order. The microphone closest to the
    # source hears the chirp first, so the sample time advances there.
    direction = math.radians(angle)
    offsets = []
    for ref in CHANNELS:
        x, y, _ = PLACEMENTS[ref][4]
        projection = x * math.cos(direction) + y * math.sin(direction)
        offsets.append(projection * rate / (speed * 1000))
    frames = 8192
    samples = bytearray()
    for n in range(frames):
        for offset in offsets:
            t = (n + offset) / rate
            phase = math.tau * (500 * t + 0.5 * 6500 * rate / frames * t * t)
            samples.extend(struct.pack("<h", round(19000 * math.sin(phase))))
    with wave.open(str(path), "wb") as wav:
        wav.setparams((len(CHANNELS), 2, rate, 0, "NONE", "NONE"))
        wav.writeframes(samples)
    return [(offset - min(offsets)) * 1e6 / rate for offset in offsets]


def verify_beam(run, home, design):
    design["name"] = "六麦双面阵列 · 合成验证"
    angle = 37
    design["azimuth_deg"] = angle
    rate = design["sample_rate_hz"]
    wav = home / "Synthetic.wav"
    delays = plane_wave(wav, angle, rate, design["speed_m_s"])
    project = home / "Mapped.arraycraft"
    project.write_text(json.dumps(design), encoding="utf-8")
    report = json.loads(run("analyze", project))
    check(report["pcb_matches"] and report["pcb"] == design["pcb"]
          and near(report["delays_us"], delays) and abs(report["target_db"]) < 1e-6,
          "beam steering differs from physical port geometry")
    header = run("header", project)
    # Use the independent PCBCraft export and the synthetic recorder fixture,
    # not the order or model serialized inside the project under test.
    source = home / "exported.json"
    board_sha = json.loads(source.read_text(encoding="utf-8"))["board_sha256"]
    capture = dict(format="arraycraft.capture/1", board_sha256=board_sha,
                   sample_rate_hz=rate, channels=CHANNELS)
    inputs = [source, home / "Synthetic.json", "-"]
    mapping = json.loads(run("pcb-check", project, *inputs, text=json.dumps(capture)))
    check(mapping["format"] == "arraycraft.pcb-check/1" and mapping["channels"] == CHANNELS
          and mapping["board_sha256"] == board_sha, "fresh PCB mapping mismatch")
    check(run("header", project, "--check-pcb", *inputs, text=json.dumps(capture)) == header,
          "PCB verification changed the firmware header")
    swapped = dict(capture, channels=[CHANNELS[1], CHANNELS[0], *CHANNELS[2:]])
    rejected = home / "Rejected.wav"
    run("beamform", project, wav, rejected, "--check-pcb", *inputs,
        text=json.dumps(swapped), reject="第 1 声道")
    check(not rejected.exists(), "mismatched capture wrote a WAV file")
    run("header", project, "--check-pcb", *inputs,
        text=json.dumps(dict(capture, board_sha256="0" * 64)), reject="板图摘要")
    check(f"#define ARRAYCRAFT_CHANNELS {len(CHANNELS)}\n" in header
          and f"#define ARRAYCRAFT_SAMPLE_RATE_HZ {rate}\n" in header, "header configuration")
    # Firmware IDs use fixed-width escaped UTF-8 bytes.
    ids = ["".join(f"\\{byte:03o}" for byte in ref.encode()) for ref in CHANNELS]
    offsets = [header.index(f'"{value}"') for value in ids]
    check(offsets == sorted(offsets), "firmware channel order")
    mono = home / "Beam.wav"
    beam = json.loads(run("beamform", project, wav, mono))
    with wave.open(str(mono), "rb") as decoded:
        check(decoded.getnchannels() == 1 and decoded.getframerate() == rate
              and decoded.getnframes() == 8192 and beam["beam"]["clipped_samples"] == 0,
              "invalid synthesized beam WAV")
    # Deliberately steer elsewhere to ensure location comes from WAV data.
    other = dict(design, azimuth_deg=-91)
    result = json.loads(run("locate", "-", wav, text=json.dumps(other)))
    check(result["channels"] == CHANNELS and result["pairs"] == 15
          and abs(result["azimuth_deg"] - angle) <= 1 and result["score"] > 0.9
          and not result["alternatives_deg"], "synthetic wave did not localize unambiguously")
    scans = {}
    for mode in ("mvdr", "music"):
        scan = json.loads(run("spectrum", "-", wav, mode, "1", text=json.dumps(other)))
        scans[mode] = scan
        check(scan["channels"] == CHANNELS and scan["active_channels"] == len(CHANNELS)
              and scan["method"] == mode and scan["frames"] == 8192
              and len(scan["spectrum_db"]) == 360 and len(scan["peaks"]) == 1
              and abs(scan["peaks"][0]["azimuth_deg"] - angle) <= 1, f"{mode} PCB bearing")
    out = home / "MVDR.wav"
    filtered = json.loads(run("mvdr-beam", project, wav, out, "0.01"))
    with wave.open(str(out), "rb") as decoded:
        check(filtered["channels"] == CHANNELS and filtered["clipped_samples"] == 0
              and decoded.getnchannels() == 1 and decoded.getframerate() == rate
              and decoded.getnframes() == 8192, "MVDR output on mapped geometry")
    print("ArrayCraft", report["version"], "OK", json.dumps({
        "channels": result["channels"], "dnp": design["pcb"]["board"]["dnp"],
        "synthetic_deg": angle, "located_deg": result["azimuth_deg"], "score": result["score"],
        "bearings": {k: v["peaks"][0]["azimuth_deg"] for k, v in scans.items()},
    }))
    return report, result, header, beam, scans, filtered, capture


def demo_files(dest, home, design, report, location, header, beam, scans, filtered, capture):
    # Create only a new directory. The ephemeral sandbox and the unpublished
    # library are never copied to a user's active catalog.
    dest.mkdir()
    for name, item in [
        ("6Mic.arraycraft", design), ("Capture.json", capture), ("Analysis.json", report),
        ("Location.json", location), ("Beam.json", beam), ("MVDR-Beam.json", filtered),
        ("MVDR-Spectrum.json", scans["mvdr"]), ("MUSIC-Spectrum.json", scans["music"]),
    ]:
        (dest / name).write_text(json.dumps(item, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    (dest / "Board.json").write_bytes((home / "exported.json").read_bytes())
    (dest / "Test-Mic.json").write_bytes((home / "Synthetic.json").read_bytes())
    (dest / "arraycraft_beam.h").write_text(header, encoding="utf-8")
    (dest / "37deg.wav").write_bytes((home / "Synthetic.wav").read_bytes())
    (dest / "Beam.wav").write_bytes((home / "Beam.wav").read_bytes())
    (dest / "MVDR.wav").write_bytes((home / "MVDR.wav").read_bytes())
    with (dest / "Channels.csv").open("w", encoding="utf-8-sig", newline="") as f:
        rows = csv.writer(f)
        rows.writerow(["WAV", "位号", "面", "声孔 X (mm)", "声孔 Y (mm)", "声孔 Z (mm)",
                       "声轴 X", "声轴 Y", "声轴 Z"])
        for i, ref in enumerate(CHANNELS, 1):
            _, _, side, _, port, axis = PLACEMENTS[ref]
            rows.writerow([i, ref, "顶面" if side == "top" else "底面", *port, *axis])


def regression(pcb, arraycraft, example, home, output=None):
    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home),
               PCBCRAFT_LIBRARY_HOME=str(home / "parts"), GIT_TERMINAL_PROMPT="0")

    def run(*args, text="", reject=None):
        binary = pcb if args[0] in ("board", "design") else arraycraft
        proc = subprocess.run([binary, *args], cwd=home, env=env, input=text, text=True,
                              encoding="utf-8", capture_output=True, timeout=60)
        if reject:
            check(proc.returncode and not proc.stdout.strip() and reject in proc.stderr,
                  f"expected rejection containing {reject!r}, got {proc.stderr[:400]}")
        elif proc.returncode:
            raise RuntimeError(f"{args[:2]}: {proc.stderr[:400]} {proc.stdout[-300:]}")
        return proc.stdout

    board = build_board(run, home)
    bound = bind(run, home, example, board)
    design = remap(run, bound, board)
    files = verify_beam(run, home, design)
    if output:
        demo_files(output, home, design, *files)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pcb", type=Path, default=ROOT / "target/debug" / ("pcb" + EXE),
                        help="pcb-cli built with --features library-sandbox")
    parser.add_argument("--arraycraft", type=Path,
                        default=ARRAY / "target/release" / ("arraycraft" + EXE))
    parser.add_argument("--example", type=Path, default=ARRAY / "examples/six-mic.arraycraft")
    parser.add_argument("--demo", type=Path, help="write a self-contained synthetic example to a new folder")
    args = parser.parse_args()
    if args.demo and (args.demo.exists() or not args.demo.parent.is_dir()):
        parser.error("--demo expects a new folder with an existing parent")
    with tempfile.TemporaryDirectory(prefix="pcb-array-") as tmp:
        regression(args.pcb.resolve(strict=True), args.arraycraft.resolve(strict=True),
                   args.example.resolve(strict=True), Path(tmp).resolve(), args.demo)


if __name__ == "__main__":
    main()
