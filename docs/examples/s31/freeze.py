"""Create S31 wired development board requirements before any CAD operation."""

import json, hashlib
from pathlib import Path
from collections import Counter

# The test board deliberately uses external regulated 3.3 V and a wired UART.
# U1.1 ANT is explicitly NC, as are all unused GPIO pins.
pins = {}


def req(ref, nets):
    for i, n in (nets.items() if isinstance(nets, dict) else enumerate(nets.split(), 1)):
        assert f"{ref}-{i}" not in pins
        pins[f"{ref}-{i}"] = n


req(
    "U1",
    {
        2: "VDDA_RF",
        3: "VDDA_RF",
        4: "RESET",
        11: "3V3",
        14: "GPIO8",
        15: "GPIO9",
        16: "GPIO10",
        17: "GPIO11",
        30: "VDD_PSRAM",
        34: "VDD_PSRAM",
        35: "VDD_PSRAM",
        36: "FLASH_CS",
        37: "Q_SRC",
        38: "WP_SRC",
        39: "VDD_SPI",
        40: "HD_SRC",
        41: "CLK_SRC",
        42: "D_SRC",
        43: "3V3",
        44: "USB_DP",
        45: "USB_DM",
        49: "FLASH_3V3",
        54: "3V3",
        64: "3V3",
        73: "TX_SRC",
        74: "RXD",
        75: "DL_SEL",
        76: "BOOT",
        77: "3V3",
        78: "XT_IN",
        79: "XT_OUT",
        80: "3V3",
        81: "GND",
    },
)
req("U2", "FLASH_CS FLASH_Q FLASH_WP GND FLASH_D FLASH_CLK FLASH_HD VDD_SPI")
req("J1", "3V3 GND RESET BOOT RXD TXD GND")
req("J2", "GND GPIO8 GPIO9 GPIO10 GPIO11 GND")
req("J3", "GND USB_DM USB_DP GND")
req("Y1", "XT_L GND XT_IN GND")
req("L1", "XT_OUT XT_L")
req("L2", "3V3 VDDA_RF")
req("D1", "3V3 GND")
for idx, name in enumerate(["Q", "WP", "HD", "CLK", "D"], 1):
    req(f"R{idx}", name + "_SRC FLASH_" + name)
req("R6", "TX_SRC TXD")
req("R7", "RESET 3V3")
req("R8", "BOOT 3V3")
req("R9", "DL_SEL 3V3")
req("R10", "FLASH_3V3 3V3")
caps = [
    ("XT_L", "16pF"),
    ("XT_IN", "16pF"),
    ("3V3", "10uF"),
    ("3V3", "100n"),
    ("3V3", "100nF"),
    ("3V3", "100nF"),
    ("3V3", "100nF"),
    ("3V3", "10nF"),
    ("3V3", "1uF"),
    ("3V3", "10nF"),
    ("3V3", "1uF"),
    ("3V3", "10uF"),
    ("3V3", "1uF"),
    ("3V3", "100nF"),
    ("VDDA_RF", "100nF"),
    ("VDDA_RF", "10uF"),
    ("VDD_PSRAM", "100nF"),
    ("VDD_PSRAM", "1uF"),
    ("VDD_PSRAM", "100nF"),
    ("VDD_PSRAM", "1uF"),
    ("VDD_SPI", "100nF"),
    ("VDD_SPI", "1uF"),
    ("VDD_SPI", "100nF"),
    ("VDD_SPI", "1uF"),
    ("RESET", "1uF"),
]
for i, (name, value) in enumerate(caps, 1):
    req(f"C{i}", name + " GND")
refs = list(dict.fromkeys(k.split("-")[0] for k in pins))
nets = sorted(set(pins.values()))
assert min(Counter(pins.values()).values()) >= 2
usb = dict(
    name="USB 2.0 HS OTG",
    positive="USB_DP",
    negative="USB_DM",
    min_gap=140000,
    max_gap=240000,
    max_uncoupled=2550000,
    max_skew=200000,
    reference_net="GND",
)
gpio = [f"GPIO{i}" for i in range(8, 12)]
flash = ["FLASH_" + n for n in ["CS", "Q", "WP", "HD", "CLK", "D"]]
clock = ["XT_OUT", "XT_IN", "XT_L"]
bypass = [
    dict(
        pad=f"U1-{pin}",
        capacitor=f"C{cap}",
        return_pad="U1-81",
        max_loop_nm=12500000,
        max_feed_nm=3000000,
        min_farads=9.9e-8,
    )
    for pin, cap in [(11, 4), (43, 5), (54, 6), (64, 7)]
]
rules = dict(
    min_track_width=125000,
    preferred_track_width=150000,
    clearance=125000,
    min_drill=200000,
    min_via_diameter=425000,
    min_annular_ring=100000,
    board_edge_clearance=300000,
    hole_clearance=240000,
    avoid_acute_angles=True,
    avoid_right_angles=True,
    pair_channel_protection=True,
    pair_channel_clearance=300000,
    min_segment_length=100000,
    clock_nets=["CLK_SRC", "FLASH_CLK"] + clock,
    net_classes=[
        dict(
            name="POWER",
            nets=["3V3", "VDD_SPI", "VDD_PSRAM", "VDDA_RF"],
            min_track_width=180000,
            preferred_track_width=300000,
        ),
        dict(name="GND", nets=["GND"], min_track_width=220000, preferred_track_width=300000),
        dict(
            name="USB",
            nets=["USB_DP", "USB_DM"],
            min_track_width=180000,
            max_track_width=180000,
            preferred_track_width=180000,
            max_vias=0,
            allowed_layers=["F.Cu"],
        ),
        dict(
            name="XTAL",
            nets=clock,
            min_track_width=150000,
            preferred_track_width=150000,
            max_vias=0,
            allowed_layers=["F.Cu"],
        ),
        dict(name="IO", nets=gpio, max_vias=0, allowed_layers=["F.Cu"]),
    ],
    differential_pairs=[usb],
    decoupling=bypass,
    routing_style=dict(
        octilinear=True,
        severity="error",
        overrides=[dict(nets=gpio + ["USB_DP", "USB_DM"] + flash, uniform_width=True)],
    ),
    routing_groups=[
        dict(
            name="GPIO",
            nets=gpio,
            layer="F.Cu",
            min_gap=150000,
            max_skew_nm=4000000,
            max_delay_ps=28,
            corridor_nm=[-17500000, -10000000, -3500000, 1000000],
        )
    ],
)
cases = []


def test(name, mode, **kwargs):
    cases.append(dict(name=name, params=dict(mode=mode, backend="cpu", **kwargs)))


dp = dict(
    signal_net="USB_DP",
    from_pad="U1-44",
    to_pad="J3-3",
    negative_net="USB_DM",
    negative_from_pad="U1-45",
    negative_to_pad="J3-2",
)
test(
    "HS pair · external 45 ohm termination",
    "si",
    **dp,
    max_skew_ps=8,
    max_overshoot_pct=10,
    source_ohm=45,
    load_ohm=45,
    step_v=0.8,
    rise_ns=0.5,
    load_pf=2,
)
test(
    "HS magnetic near field · 2 mm",
    "emc",
    **dp,
    signal_current_ma=18,
    probe_mm=2,
    probe_samples=33,
    max_field_ut=1,
)
for net, a, b in [
    ("FLASH_CS", "U1-36", "U2-1"),
    ("FLASH_CLK", "R4-2", "U2-6"),
    ("FLASH_D", "R5-2", "U2-5"),
    ("FLASH_Q", "U2-2", "R1-2"),
    ("FLASH_WP", "R2-2", "U2-3"),
    ("FLASH_HD", "R3-2", "U2-7"),
]:
    test(
        net + " · 3.3V port",
        "si",
        signal_net=net,
        from_pad=a,
        to_pad=b,
        max_overshoot_pct=10,
        source_ohm=36,
        load_ohm=100000,
        load_pf=6,
        step_v=3.3,
        rise_ns=1.2,
    )
test(
    "Flash SCK magnetic near field · 2 mm",
    "emc",
    signal_net="FLASH_CLK",
    from_pad="R4-2",
    to_pad="U2-6",
    signal_current_ma=20,
    probe_mm=2,
    probe_samples=33,
    max_field_ut=1,
)


def supply(net, source, loads, limit):
    test(
        net + " · copper DC",
        "pi",
        net=net,
        source=source,
        loads=[dict(pad=k, current_a=v) for k, v in loads.items()],
        copper_temp_c=60,
        max_drop_mv=limit,
    )


supply(
    "3V3",
    "J1-1",
    {
        "L2-1": 0.24,
        "U1-11": 0.04,
        "U1-43": 0.08,
        "U1-54": 0.09,
        "U1-64": 0.08,
        "U1-77": 0.035,
        "U1-80": 0.035,
    },
    30,
)
supply("VDDA_RF", "L2-2", {"U1-2": 0.12, "U1-3": 0.12}, 10)
supply("VDD_SPI", "U1-39", {"U2-8": 0.03}, 12)
supply("VDD_PSRAM", "U1-35", {"U1-30": 0.04, "U1-34": 0.04}, 10)
# Nominal wired CPU/flash development load. Real power and assembly to be characterized on a specimen.
watts = {
    "U1": 0.46,
    "U2": 0.060,
    "R6": 0.001,
    "D1": 0.0001,
    "Y1": 0.0001,
    "L1": 0.0001,
    "L2": 0.004,
    "J1": 0.002,
}
test(
    "Steady wired development · 30 C",
    "thermal",
    ambient_c=30,
    convection_w_m2k=10,
    max_temp_c=75,
    heat_sources=[
        dict(
            reference=r,
            watts=watts.get(r, 0.001 if r.startswith("R") else 0.0001 if r.startswith("C") else 0),
        )
        for r in refs
    ],
)
requirements = dict(
    objective="S31NRV16 bare QFN80 + quad NOR · wired 3V3 bench target, UART0, GPIO, USB HS probe. No RF.",
    layer_count=4,
    required_nets=nets,
    required_pins=pins,
    routing_rules=rules,
    policy=dict(
        goal="sufficient",
        max_iterations=32,
        aesthetic_target=78,
        differential_pairs=[usb],
        simulations=cases,
        copper_pour=dict(
            required=True,
            remove_islands=True,
            max_floating_islands=0,
            require_ground_stitching=True,
            require_reference_continuity=True,
            refill_after_routing=True,
            layers={
                k: dict(net="GND", min_coverage=x)
                for k, x in zip(["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"], [0.55, 0.85, 0.70, 0.80])
            },
        ),
    ),
)


def dump(v):
    return json.dumps(v, ensure_ascii=False, indent=2) + "\n"


if __name__ == "__main__":
    path = Path("requirements.json")
    if path.exists():
        assert json.loads(path.read_text()) == requirements, "Saved requirements differ"
    else:
        path.write_text(dump(requirements))
    print(path, hashlib.sha256(path.read_bytes()).hexdigest())
