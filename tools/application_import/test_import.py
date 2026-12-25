"""Application importer regressions with generated synthetic evidence only."""

import io
import json
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from tempfile import TemporaryDirectory

from tools.application_import import common, eagle, pdf
from tools.application_import.__main__ import main
from tools.application_import.annotations import expression

try:
    import pymupdf
except ImportError:
    pymupdf = None


XML = """<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE eagle SYSTEM "eagle.dtd">
<eagle version="9"><drawing>{}</drawing></eagle>"""

BOARD = XML.format("""<board>
<libraries><library name="Fixture"><packages>
<package name="PAIR"><smd name="A" x="-1" y="0"/><pad name="B" x="1" y="0"/></package>
<package name="LOGO"/>
</packages></library></libraries>
<elements>
<element name="U1" value="top" x="20" y="30" rot="R90" library="Fixture" package="PAIR"/>
<element name="R1" value="rear" x="25" y="31" rot="MR90" library="Fixture" package="PAIR"/>
<element name="X1" x="10" y="30" library="Fixture" package="LOGO"/>
</elements>
<signals>
<signal name="VIN"><contactref element="U1" pad="A"/><contactref element="R1" pad="A"/>
<wire x1="20" y1="29" x2="25" y2="32" layer="1" width="0.25" curve="-45"/>
<via x="25" y="32" extent="1-16" drill="0.3" diameter="0.6"/>
</signal>
<signal name="GND"><contactref element="U1" pad="B"/><contactref element="R1" pad="B"/>
<wire x1="20" y1="31" x2="25" y2="30" width="0" layer="19"/>
<polygon layer="16" width="0.1" thermals="no">
<vertex x="10" y="20"/><vertex x="30" y="20" curve="30"/><vertex x="25" y="37"/>
</polygon>
</signal>
</signals></board>""")

SCHEMATIC = XML.format("""<schematic>
<libraries><library name="Fixture"><devicesets><deviceset name="DEVICE">
<devices><device package="PAIR" name="S"><connects>
<connect gate="A" pin="IN" pad="A"/><connect gate="B" pin="RETURN" pad="B"/>
</connects></device><device name="ALT" package="OTHER"/></devices>
</deviceset></devicesets></library></libraries>
<parts><part name="U1" deviceset="DEVICE" device="S" library="Fixture"/>
<part name="R1" deviceset="DEVICE" device="S" library="Fixture"/></parts>
<sheets><sheet><instances><instance part="U1" x="10" y="200" gate="A"/></instances>
<nets><net name="VIN"><segment><pinref part="U1" gate="A" pin="IN"/>
<pinref part="R1" gate="A" pin="IN"/></segment></net></nets></sheet>
<sheet><nets><net name="GND"><segment><pinref part="U1" gate="B" pin="RETURN"/>
<pinref part="R1" gate="B" pin="RETURN"/></segment></net></nets></sheet>
</sheets></schematic>""")


class LocalCase(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.out = self.root / "packet"
        self.src = self.root / "manual.pdf"
        self.brd = self.root / "design.brd"
        self.sch = self.root / "design.sch"
        self.brd.write_text(BOARD)
        self.sch.write_text(SCHEMATIC)

    def run_cli(self, *args, fails=False):
        stdout, stderr = io.StringIO(), io.StringIO()
        with redirect_stdout(stdout), redirect_stderr(stderr):
            code = main([str(a) for a in args])
        if fails:
            self.assertEqual(code, 2, stdout.getvalue())
            self.assertIn("application import:", stderr.getvalue())
        else:
            self.assertEqual(code, 0, stderr.getvalue())
            self.assertEqual(json.loads(stdout.getvalue())["status"], "HOLD")

    def board(self, *options, fails=False):
        self.run_cli(
            "board",
            self.brd,
            "--schematic",
            self.sch,
            "--anchor",
            "U1",
            "--id",
            "example",
            "--out",
            self.out,
            *options,
            fails=fails,
        )

    def read(self, file="evidence.json"):
        return common.load((self.out / file).read_bytes())

    def annotate(self, doc, fails=False):
        record = self.root / "response.json"
        record.write_text(json.dumps(doc))
        target = self.root / "answer"
        self.run_cli("annotate", self.out, "--annotations", record, "--out", target, fails=fails)
        if fails:
            self.assertFalse(target.exists())
            return
        return common.load((target / "application.draft.json").read_bytes())


class EagleTests(LocalCase):
    def test_top_and_back_pads_cross_checked(self):
        self.board()
        packet = self.read()
        facts = packet["facts"]
        self.assertEqual([p["page"] for p in packet["evidence"]], [1, 1, 2])
        self.assertEqual(packet["evidence"][0]["sha256"], common.digest(self.brd.read_bytes()))
        self.assertEqual(packet["evidence"][2]["sha256"], common.digest(self.sch.read_bytes()))
        self.assertEqual(facts["part_sources"]["U1"], [0, 1, 2])
        self.assertEqual(facts["cross_check"]["status"], "matched")
        self.assertEqual(facts["cross_check"]["connected_pads"], 4)
        self.assertEqual(set(facts["components"]), {"U1", "R1"})
        u = facts["components"]["U1"]
        self.assertEqual(u["pads"]["A"]["xy_mm"], [0, -1])
        self.assertEqual(u["pads"]["B"]["symbol_pins"], [{"gate": "B", "pin": "RETURN", "sheet": 2}])
        r = facts["components"]["R1"]
        self.assertEqual(r["side"], "bottom")
        self.assertEqual(r["pads"]["A"]["xy_mm"], [5, 2])
        self.assertEqual(r["pads"]["B"]["xy_mm"], [5, 0])
        draft = self.read("application.draft.json")
        self.assertEqual(draft["state"], "candidate")
        self.assertEqual(draft["metadata"]["import"]["omitted_nets"], ["GND", "VIN"])
        self.assertEqual([p["ref"] for p in draft["parts"]], ["U1"])
        self.assertTrue(any("R1" in s for s in packet["unresolved"]))

    def test_signal_geometry_and_excluded_airwires(self):
        self.board()
        facts = self.read()["facts"]
        self.assertEqual(
            facts["routes"],
            [{"net": "VIN", "layer": 1, "width_mm": 0.25, "points_mm": [[0, -1], [5, 2]], "curve_deg": -45}],
        )
        self.assertEqual(len(facts["airwires"]), 1)
        self.assertEqual(facts["vias"][0]["xy_mm"], [5, 2])
        self.assertEqual(facts["pours"][0]["vertices_mm"][1], [10, -10, 30])
        self.assertFalse(facts["pours"][0]["thermals"])

    def test_multiple_pads_per_symbol_pin(self):
        self.sch.write_text(
            SCHEMATIC.replace('pad="A"', 'pad="A B"').split("<sheet><nets>")[0]
            + "</sheets></schematic></drawing></eagle>"
        )
        self.brd.write_text(BOARD.replace('<signal name="GND">', "").replace("</signal>", "", 1))
        self.board()
        self.assertEqual(self.read()["facts"]["cross_check"]["status"], "matched")

    def test_conflicting_nets_remain_visible(self):
        self.sch.write_text(SCHEMATIC.replace('name="VIN"', 'name="VOUT"'))
        self.board()
        check = self.read()["facts"]["cross_check"]
        self.assertEqual(check["status"], "conflict")
        self.assertEqual(len(check["issues"]), 2)
        self.annotate(self.read("annotations.request.json"), fails=True)

    def test_different_component_value_is_not_a_verified_pair(self):
        self.sch.write_text(
            SCHEMATIC.replace('name="U1" deviceset=', 'name="U1" value="substitute" deviceset=')
        )
        self.board()
        check = self.read()["facts"]["cross_check"]
        self.assertEqual(check["status"], "conflict")
        self.assertIn("U1: component value differs", check["issues"])

    def test_unpaired_board_does_not_claim_validation(self):
        self.run_cli("board", self.brd, "--out", self.out, "--id", "board")
        self.assertEqual(self.read()["facts"]["cross_check"]["status"], "missing")

    def test_missing_pad_and_duplicate_net(self):
        for source in [BOARD.replace('pad="B"', 'pad="C"'), BOARD.replace('pad="A"', 'pad="B"')]:
            self.brd.write_text(source)
            self.board(fails=True)
            self.assertFalse(self.out.exists())

    def test_no_external_entities_or_declarations(self):
        for declaration in [
            '<!DOCTYPE eagle [<!ENTITY ent "expanded">]>',
            '<!DOCTYPE eagle SYSTEM "file:///unused">',
        ]:
            with self.assertRaises(ValueError):
                eagle.parse(
                    BOARD.replace('<!DOCTYPE eagle SYSTEM "eagle.dtd">', declaration).encode(), "board"
                )

    def test_nonfinite_drill_arc_and_extents(self):
        for old, new in [("0.25", "nan"), ("0.3", "0"), ("1-16", "0-3"), ("-45", "360"), ("MR90", "M90")]:
            with self.subTest(new=new):
                self.brd.write_text(BOARD.replace(old, new))
                self.board(fails=True)

    def test_scope_requires_real_provenance(self):
        self.board("--scope", "redistributable", fails=True)
        self.board("--source-url", "https://user@example.org/evm", fails=True)
        self.board(
            "--source-url",
            "https://example.org/a.brd",
            "--schematic-url",
            "https://example.org/a.sch",
            "--scope",
            "redistributable",
            "--license",
            "CC0-1.0",
            "--attribution",
            "test",
        )
        self.assertEqual(self.read()["license"], "CC0-1.0")
        self.assertTrue(all(item["license"] == "CC0-1.0" for item in self.read()["evidence"]))

    def test_no_overwrite(self):
        self.board()
        self.board(fails=True)
        self.assertEqual(self.read()["scope"], "local")


class AnnotationTests(LocalCase):
    def setUp(self):
        super().setUp()
        self.board()
        self.form = self.read("annotations.request.json")

    def test_exact_pin_mapping_survives(self):
        self.form["pad_map"] = {"U1": {"A": ["1", "3"], "B": ["2"]}}
        u = self.form["application"]["parts"][0]
        u["pins"] = {"1": "VIN", "3": "VIN", "2": "GND"}
        d = self.annotate(self.form)
        self.assertEqual(d["state"], "candidate")
        self.assertEqual(d["metadata"]["import"]["scope"], "local")
        self.assertEqual(d["metadata"]["import"]["pad_map"], self.form["pad_map"])
        self.assertTrue(d["metadata"]["import"]["unresolved"])
        self.assertEqual(d["evidence"], self.read()["evidence"])

    def test_no_approval_or_source_override(self):
        for key, value in [
            ("state", "reviewed"),
            ("evidence", []),
            ("metadata", {}),
            ("scope", "redistributable"),
        ]:
            self.form["application"][key] = value
            self.annotate(self.form, fails=True)
            del self.form["application"][key]
        self.form["packet_sha256"] = "0" * 64
        self.annotate(self.form, fails=True)

    def test_hard_threshold_needs_numeric_source(self):
        self.form["application"]["rules"] = [
            {"kind": "trace_width", "source": 0, "nets": ["VIN"], "level": "required", "message": "wide"}
        ]
        self.annotate(self.form, fails=True)
        self.form["application"]["rules"][0]["min_mm"] = 0.2
        self.assertEqual(self.annotate(self.form)["rules"][0]["min_mm"], 0.2)

    def test_unapproved_contact_changes(self):
        self.form["application"]["parts"][0]["pins"]["A"] = "other"
        self.annotate(self.form, fails=True)

    def test_net_aliases_preserve_copper_and_cannot_merge_nets(self):
        pins = self.form["application"]["parts"][0]["pins"]
        self.form["net_map"] = {"VIN": "GND"}
        pins["A"] = "GND"
        self.annotate(self.form, fails=True)
        self.form["net_map"] = {"VIN": "V33", "GND": "RETURN"}
        pins.update(A="V33", B="RETURN")
        result = self.annotate(self.form)
        meta = result["metadata"]["import"]
        self.assertEqual(meta["routes"][0]["net"], "V33")
        self.assertEqual(meta["vias"][0]["net"], "V33")
        self.assertEqual(meta["pours"][0]["net"], "RETURN")
        self.assertEqual(meta["omitted_nets"], ["RETURN", "V33"])
        self.assertEqual(self.read()["facts"]["routes"][0]["net"], "VIN")

    def test_missing_sources(self):
        for val in [[], [0, 1], [True], [-1], [99], ["1"]]:
            self.form["part_sources"]["U1"] = val
            self.annotate(self.form, fails=True)

    def test_no_script_or_unsupported_operators(self):
        expression("sqrt(x*x + 1e-6) / max(2,abs(-1))", {"x"})
        for e in [
            "x**2",
            "-" * 5 + "x",
            "(" * 25 + "1" + ")" * 25,
            "x" + " " * 512,
            "x%1",
            "min(x)",
            "call(x)",
            "exec(x)",
            "a[2]",
            "1e9999",
            "x.__class__",
            "sqrt(x,1)",
        ]:
            with self.subTest(expr=e), self.assertRaises(ValueError):
                expression(e, {"x"})

    def test_duplicate_json_fields(self):
        with self.assertRaises(ValueError):
            common.load('{"scope":"local","scope":"redistributable"}')


@unittest.skipUnless(pymupdf, "PyMuPDF optional PDF dependency")
class PdfTests(LocalCase):
    def setUp(self):
        super().setUp()
        with pymupdf.open() as d:
            p = d.new_page(width=350, height=220)
            p.insert_text((10, 21), "Typical Application", fontsize=11)
            p.draw_rect((110, 71, 230, 181))
            p.insert_text((154, 55), "U1", fontsize=9)
            for num, label, x, y, dx in [
                (1, "VIN", 110, 90, -1),
                (2, "SW", 230, 90, 1),
                (3, "GND", 110, 150, -1),
            ]:
                p.insert_text((x + 3 if dx < 0 else x - 20, y + 3), label, fontsize=8)
                p.insert_text((x - 8 if dx < 0 else x + 4, y - 4), str(num), fontsize=8)
                p.draw_line((x, y), (x + dx * 37, y))
            p = d.new_page(width=350, height=220)
            p.insert_text((10, 20), "PCB Layout Guidelines")
            p.insert_text((10, 50), "Keep FB away from SW.\nPlace the bypass capacitor near VIN.")
            p.draw_rect((40, 75, 180, 195), fill=(0.9, 0.9, 0.9))
            p.set_rotation(90)
            p = d.new_page(width=350, height=220)
            p.draw_rect((50, 30, 90, 120))
            d.save(self.src)

    def pdf(self, *options, fails=False):
        self.run_cli("pdf", self.src, "--out", self.out, "--id", "example", *options, fails=fails)

    def test_page_selection_and_numbered_evidence(self):
        self.pdf()
        packet = self.read()
        self.assertEqual([p["page"] for p in packet["evidence"]], [1, 2])
        self.assertTrue(all(p["sha256"] == common.digest(self.src.read_bytes()) for p in packet["evidence"]))
        self.assertEqual(packet["evidence"][0]["license"], "unverified")
        self.assertEqual(packet["evidence"][0]["scope"], "local")
        self.assertEqual(
            self.read("application.draft.json")["parts"][0]["pins"], {"1": "VIN", "2": "SW", "3": "GND"}
        )
        self.assertEqual(len(self.read("page-0001.json")["chip_candidates"]), 1)
        self.assertEqual(self.read("page-0002.json")["width_pt"], 350)
        self.assertTrue(
            any("separation" in h["kind_candidates"] for h in self.read("page-0002.json")["guidance"])
        )
        self.assertTrue((self.out / "page-0002.png").read_bytes().startswith(b"\x89PNG"))

    def test_image_only_manual_pages(self):
        self.pdf("--layout", "3")
        self.assertEqual(self.read()["evidence"][0]["page"], 3)
        self.assertTrue(any("no text" in s for s in self.read()["unresolved"]))
        self.assertEqual(self.read("application.draft.json")["parts"], [])

    def test_supplemental_pages(self):
        self.pdf("--pages", "1", "--support", self.src, "2-3", "https://example.org/manual.pdf")
        pages = self.read()["facts"]["pages"]
        self.assertEqual(pages[1]["roles"], ["support"])
        self.assertEqual([page["page"] for page in pages], [1, 2, 3])

    def test_forged_png_or_packet(self):
        self.pdf()
        (self.out / "page-0001.png").write_bytes(b"tampered")
        self.annotate(self.read("annotations.request.json"), fails=True)

    def test_reject_duplicate_or_impossible_pages(self):
        self.assertEqual(pdf.numbers("1-2,2", 3), {1, 2})
        for bad in ("1,2-4", "0", "-1", "2-1", "9"):
            self.pdf("--pages", bad, fails=True)

    def test_package_only_not_routing_reference(self):
        self.assertNotIn("layout", pdf.roles_for("Example Board Layout\nRecommended Pad Layout"))
        self.assertIn("schematic", pdf.roles_for("典型应用电路"))
        self.assertIn("layout", pdf.roles_for("参考布局示例"))


if __name__ == "__main__":
    unittest.main()
