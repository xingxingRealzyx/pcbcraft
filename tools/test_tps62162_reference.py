"""Test the reference checker without TI files, design data, a library or simulators."""
import math
from pathlib import Path
import struct
import tempfile
import unittest

from check_tps62162_reference import analyze, circuit, records, vendor_bytes, VENDOR_SHA


def waveform(*, sign=1, high=3.3, switching=True, gap=False):
    # Test input only. The steady interval alternates 1 ns and 9 ns steps.
    # The current residual must be computed using time weights.
    for index in range(100001):
        if gap and index in (141, 142):
            continue
        t = (index // 2 * 10 + index % 2) / 1e9
        v = high * max(0, min(1, (t - 140e-6) / 120e-6))
        yield t, 5 * min(t / 1e-4, 1), v, 5 if switching and index % 80 < 40 else 0, sign * v / 33


class ReferenceTests(unittest.TestCase):
    def test_vendor_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.lib"
            path.write_bytes(b"*" * 29946)
            with self.assertRaisesRegex(ValueError, "unrecognized"):
                vendor_bytes(path)

    def test_no_board_text_in_deck(self):
        # An invalid network or a port mismatch must not reach the solver.
        report = {"rail_pins": {"SW": ["L4.1", "U3.7"], "Net-U3-8": ["U3.8"]}}
        probe = {"sha256": VENDOR_SHA, "subcircuits": 51, "port_map": [{"net": "SW"}]}
        with self.assertRaisesRegex(ValueError, "pin connections"):
            circuit(report, probe)
        report["rail_pins"]["SW"].append("C5.1")
        with self.assertRaisesRegex(ValueError, "SW or PG"):
            circuit(report, probe)

    def test_passive_text_cannot_add_spice_statements(self):
        report = {"rail_pins": {"SW": ["L4.1", "U3.7"], "Net-U3-8": ["U3.8"]},
                  "models": {"C31": {"value": "10uF\n.end"}}}
        probe = {"sha256": VENDOR_SHA, "subcircuits": 51,
                 "port_map": [{"net": net} for net in
                              "VBUS VBUS GND GND GND Net-U3-8 GND 3V3 SW".split()]}
        with self.assertRaisesRegex(ValueError, "C31 value"):
            circuit(report, probe)

    def test_startup_trace(self):
        result = analyze(waveform())
        self.assertEqual(result["status"], "PASS")
        self.assertAlmostEqual(result["t90_s"], 248e-6)
        self.assertAlmostEqual(result["mean_v"], 3.3)
        self.assertAlmostEqual(result["mean_inductor_a"], .1)
        self.assertEqual(result["samples"], 100001)

    def test_nonuniform_current_samples(self):
        def irregular():
            # In each 10 ns interval, insert a current spike of 80 mA at
            # 1 ns, then restore the baseline at 2 ns. The pulse adds 8 mA
            # on average by time, but about 27 mA by sample count.
            for j in range(150001):
                cycle, phase = divmod(j, 3)
                t = (10 * cycle + phase) / 1e9
                v = 3.3 * max(0, min(1, (t - 140e-6) / 120e-6))
                current = v / 33 - .008 + (.08 if phase == 1 else 0)
                yield t, 5 * min(t / 1e-4, 1), v, 5 if cycle % 40 < 20 else 0, current

        result = analyze(irregular())
        self.assertEqual(result["status"], "PASS")
        self.assertAlmostEqual(result["mean_inductor_a"], .1)
        self.assertAlmostEqual(result["charge_balance_residual_a"], 0)

    def test_faults_are_not_passes(self):
        for args, criterion in [({"sign": -1}, "output_current_balance"),
                                ({"high": 2.9}, "starts"),
                                ({"high": 3.5}, "within_three_percent"),
                                ({"switching": False}, "switching")]:
            with self.subTest(criterion=criterion):
                result = analyze(waveform(**args))
                self.assertEqual(result["status"], "FAIL")
                self.assertFalse(result["criteria"][criterion])

    def test_bad_axis_and_nonfinite_samples(self):
        for rows in ([], [(0, 0, math.inf, 0, 0)], waveform(gap=True), [(0, 0, 0, 0, 0)]):
            with self.assertRaises(ValueError):
                analyze(rows)

    def test_misleading_raw_file(self):
        header = (b"Plotname: Transient Analysis\nFlags: real\nNo. Variables: 5\n"
                  b"No. Points: 50000\nVariables:\n0 time time\n1 v(in) voltage\n"
                  b"2 v(out) voltage\n3 v(sw) voltage\n4 i(l4) current\nBinary:\n")
        with tempfile.TemporaryFile() as f:
            f.write(header)
            f.write(struct.pack("=5d", 0, 0, 0, 0, 0))
            f.seek(0)
            with self.assertRaisesRegex(ValueError, "truncated"):
                next(records(f))
            f.seek(0)
            f.write(header.replace(b"v(sw)", b"v(xx)"))
            f.seek(0)
            with self.assertRaisesRegex(ValueError, "probe order"):
                next(records(f))


if __name__ == "__main__":
    unittest.main()
