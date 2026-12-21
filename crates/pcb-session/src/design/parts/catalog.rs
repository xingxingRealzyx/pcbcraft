//! Parametric, Y-up land patterns in millimetres. Dimensions are part-specific,
//! not a variant lookup in an external footprint directory.
use super::Part;
use serde_json::{Value, json};
use std::sync::OnceLock;

pub(super) fn smd(id: impl std::fmt::Display + Copy, x: f64, y: f64, w: f64, h: f64) -> Value {
    json!({"id":id.to_string(),"shape":"rect","mount":"smd","layer":"top_copper",
        "xy_mm":[x,y],"size_mm":[w,h]})
}
pub(super) fn land(id: &str, size: [f64; 2], pads: Vec<Value>) -> Value {
    let first = pads
        .iter()
        .find(|p| p["mount"] != "np_thru_hole")
        .map(|p| p["id"].clone());
    let mut out = json!({"format":"pcbcraft.land/1","frame":"top view, +X right, +Y up","unit":"mm",
        "footprint_id":id,"outline_size_mm":size,"pin1_pad":first});
    out["pads"] = Value::Array(pads);
    out
}
pub(super) fn pin(id: impl std::fmt::Display + Copy, name: &str, ty: &str) -> Value {
    json!({"id":id.to_string(),"name":name,"electrical_type":ty})
}
pub(super) fn symbol(id: &str, kind: &str, mut pins: Vec<Value>) -> Value {
    let split = pins.len().div_ceil(2);
    let a = if pins.len() == 2 { 2.54 } else { 10.16 };
    let b = if pins.len() == 2 {
        1.27
    } else {
        (split as f64 + 1.) * 1.27
    };
    for (i, p) in pins.iter_mut().enumerate() {
        let side = if i < split { -1. } else { 1. };
        let y = ((split as f64 - 1.) - 2. * (i % split) as f64) * 1.27;
        p["connection_xy"] = json!([side * (a + 2.54), y]);
        p["body_xy"] = json!([side * a, y]);
    }
    json!({"format":"pcbcraft.symbol/1","symbol_id":id,"unit":"mm","frame":"+X right, +Y up",
        "kind":kind,"body":{"shape":"rectangle","bounds_xy":[-a,-b,a,b]},"pins":pins})
}
fn package(id: &str, name: &str, prefix: &str, kind: &str, pins: Vec<Value>, land: Value) -> Part {
    Part {
        id: id.into(),
        name: name.into(),
        prefix: prefix.into(),
        value: id.into(),
        notes: vec![],
        origin: None,
        symbol: symbol(id, kind, pins),
        land,
    }
}
fn leads(names: &str) -> Vec<Value> {
    names
        .split_whitespace()
        .enumerate()
        .map(|(i, entry)| {
            let (n, kind) = entry.split_once(':').unwrap_or((entry, "passive"));
            pin(i + 1, n, kind)
        })
        .collect()
}
fn passives(out: &mut Vec<Part>) {
    for (prefix, kind, name, value) in [
        ("R", "resistor", "电阻", "10k"),
        ("C", "capacitor", "电容", "100nF"),
        ("L", "inductor", "电感", "10uH"),
        ("D", "led", "发光二极管 LED", "LED"),
    ] {
        for (size, body, x, w, h) in [
            ("0402", [1., 0.5], 0.48, 0.54, 0.64),
            ("0603", [1.6, 0.8], 0.8, 0.86, 0.95),
            ("0805", [2., 1.25], 1., 1., 1.4),
            ("1206", [3.2, 1.6], 1.55, 1.15, 1.8),
        ] {
            let base = if kind == "led" { "LED" } else { prefix };
            let id = format!("{base}_{size}");
            let mut part = package(
                &id,
                &format!("{name} · {size}"),
                prefix,
                kind,
                leads(if kind == "led" { "K A" } else { "1 2" }),
                land(&id, body, vec![smd(1, -x, 0., w, h), smd(2, x, 0., w, h)]),
            );
            value.clone_into(&mut part.value);
            out.push(part);
        }
    }
}
fn mcu() -> Part {
    // ST DS8626, LQFP64 top view. Counter-clockwise from upper left.
    let labels = "VBAT PC13 PC14 PC15 PH0 PH1 NRST PC0 PC1 PC2 PC3 VSSA VDDA PA0 PA1 PA2
        PA3 VSS VDD PA4 PA5 PA6 PA7 PC4 PC5 PB0 PB1 PB2 PB10 PB11 VCAP1 VDD
        PB12 PB13 PB14 PB15 PC6 PC7 PC8 PC9 PA8 PA9 PA10 PA11 PA12 PA13 VCAP2 VDD
        PA14 PA15 PC10 PC11 PC12 PD2 PB3 PB4 PB5 PB6 PB7 BOOT0 PB8 PB9 VSS VDD";
    let pins = labels
        .split_whitespace()
        .enumerate()
        .map(|(i, n)| {
            pin(
                i + 1,
                n,
                match n {
                    "VSS" | "VDD" | "VBAT" | "VDDA" | "VSSA" => "power_in",
                    "BOOT0" => "input",
                    "VCAP1" | "VCAP2" => "power_out",
                    _ => "bidirectional",
                },
            )
        })
        .collect();
    let pads = (0..64)
        .map(|i| {
            let d = f64::from(i % 16) * 0.5 - 3.75;
            let e = 5.675;
            match i / 16 {
                0 => smd(i + 1, -e, -d, 1.55, 0.30),
                1 => smd(i + 1, d, -e, 0.30, 1.55),
                2 => smd(i + 1, e, d, 1.55, 0.30),
                _ => smd(i + 1, -d, e, 0.30, 1.55),
            }
        })
        .collect();
    package(
        "STM32F405RGT6",
        "STM32F405RGT6 · 微控制器",
        "U",
        "ic",
        pins,
        land("LQFP-64_10x10_P0.5", [10., 10.], pads),
    )
}
fn imu() -> Part {
    // Bosch BST-BMI270-DS000, 14 lands in a 4/3/4/3 arrangement.
    let pins = leads(
        "SDO:bidirectional ASDx:bidirectional ASCx:bidirectional INT1:bidirectional VDDIO:power_in GNDIO:power_in GND:power_in VDD:power_in INT2:bidirectional OCSB:input OSDO:output CSB:input SCX:input SDX:bidirectional",
    );
    let pads = (1..=14)
        .map(|n| match n {
            1..=4 => smd(n, -1.2625, 1.25 - f64::from(n) * 0.5, 0.675, 0.25),
            5..=7 => smd(n, f64::from(n - 6) * 0.5, -1.0125, 0.25, 0.675),
            8..=11 => smd(n, 1.2625, f64::from(n - 8) * 0.5 - 0.75, 0.675, 0.25),
            _ => smd(n, f64::from(13 - n) * 0.5, 1.0125, 0.25, 0.675),
        })
        .collect();
    package(
        "BMI270",
        "BMI270 · 六轴 IMU",
        "U",
        "ic",
        pins,
        land("LGA-14_3x2.5_P0.5", [3., 2.5], pads),
    )
}
fn sot(id: &str, name: &str, labels: &str) -> Part {
    let pins = leads(labels);
    let n = pins.len();
    let pads = (0..n)
        .map(|i| {
            let x = if i < 3 { -1.1375 } else { 1.1375 };
            let y = if i < 3 {
                1. - i as f64
            } else if n == 5 && i == 4 {
                1.
            } else {
                i as f64 - 4.
            };
            smd(i + 1, x, y * 0.95, 1.325, 0.6)
        })
        .collect();
    package(
        id,
        name,
        "U",
        "ic",
        pins,
        land(&format!("SOT-23-{n}"), [1.6, 2.9], pads),
    )
}
fn jst(n: i32) -> Part {
    let span = f64::from(n - 1);
    let mut pads = (0..n)
        .map(|i| smd(i + 1, f64::from(i) - span * 0.5, 2., 0.6, 1.55))
        .collect::<Vec<_>>();
    let mut pins = (1..=n)
        .map(|i| pin(i, &i.to_string(), "passive"))
        .collect::<Vec<_>>();
    pins.push(pin("MP", "MP", "passive"));
    for (side, id) in [(-1., "MP"), (1., "MP@2")] {
        let mut pad = smd(id, side * (span * 0.5 + 1.3), -1.875, 1.2, 1.8);
        pad["number"] = json!("MP");
        pads.push(pad);
    }
    package(
        &format!("JST_SH_{n:02}"),
        &format!("JST SH · {n}P 卧贴"),
        "J",
        "connector",
        pins,
        land(
            &format!("SM{n:02}B-SRSS-TB_P1.0"),
            [span + 3.75, 4.25],
            pads,
        ),
    )
}
fn usb() -> Part {
    // GCT USB4105 connector drawing, nominal board edge at y = -3.1.
    let mut pins = vec![];
    let mut pads = vec![];
    for (row, sign) in [("A", 1.), ("B", -1.)] {
        for (n, x, label) in [
            (1, -3.2, "GND"),
            (4, -2.4, "VBUS"),
            (5, -1.25, "CC"),
            (6, -0.25, "D+"),
            (7, 0.25, "D-"),
            (8, 1.25, "SBU"),
            (9, 2.4, "VBUS"),
            (12, 3.2, "GND"),
        ] {
            let id = format!("{row}{n}");
            let name = if matches!(n, 5 | 8) {
                format!("{label}{}", if row == "A" { 1 } else { 2 })
            } else {
                label.to_owned()
            };
            pins.push(pin(&id, &name, "passive"));
            let x = if row == "A" {
                x
            } else {
                match n {
                    5 => 1.75,
                    6 => 0.75,
                    7 => -0.75,
                    8 => -1.75,
                    _ => sign * x,
                }
            };
            pads.push(smd(
                &id,
                x,
                3.68,
                if (5..=8).contains(&n) { 0.3 } else { 0.6 },
                1.15,
            ));
        }
    }
    pins.push(pin("SH", "SHIELD", "passive"));
    for (i, x) in [-4.32, 4.32].into_iter().enumerate() {
        for (j, (y, h, bore)) in [(3.105, 2.10, 1.70), (-1.075, 1.80, 1.40)]
            .into_iter()
            .enumerate()
        {
            let mut pad = smd(&format!("SH@{}", 2 * i + j + 1), x, y, 1., h);
            pad["number"] = json!("SH");
            pad["shape"] = json!("oval");
            pad["mount"] = json!("thru_hole");
            pad["drill_x_mm"] = json!(0.6);
            pad["drill_y_mm"] = json!(bore);
            pad["drill_mm"] = json!(0.6);
            pad["paste"] = json!(true);
            pads.push(pad);
        }
        pads.push(json!({"id":format!("@npth{}",i+1),"number":"","mount":"np_thru_hole","layer":"top_copper",
            "shape":"circle","size_mm":[0.65,0.65],"drill_mm":0.65,"xy_mm":[if i==0{-2.89}else{2.89},2.605]}));
    }
    let mut part = package(
        "USB4105-GF-A",
        "USB4105-GF-A · USB-C 16P",
        "J",
        "connector",
        pins,
        land("USB4105_16P", [8.94, 7.35], pads),
    );
    part.notes
        .push("板边位于封装中心下方 3.10 mm，四组同位接触脚应分别同网接地或 VBUS。".into());
    part
}

pub(super) fn all() -> &'static [Part] {
    static PARTS: OnceLock<Vec<Part>> = OnceLock::new();
    PARTS.get_or_init(|| {
        let mut out = vec![
            mcu(),
            imu(),
            sot(
                "AP2112K-3.3",
                "AP2112K-3.3 · 线性稳压器",
                "VIN:power_in GND:power_in EN:input NC:no_connect VOUT:power_out",
            ),
            sot(
                "USBLC6-2SC6",
                "USBLC6-2SC6 · ESD 保护",
                "IO1 GND:power_in IO2 IO2 VBUS:power_in IO1",
            ),
            usb(),
        ];
        passives(&mut out);
        out.extend((2..=8).map(jst));
        out.push(package(
            "B5819W",
            "B5819W · 肖特基二极管",
            "D",
            "diode",
            leads("K A"),
            land(
                "SOD-123",
                [2.7, 1.65],
                vec![smd(1, -1.65, 0., 0.9, 1.2), smd(2, 1.65, 0., 0.9, 1.2)],
            ),
        ));
        out.push(package(
            "XTAL_3225",
            "晶体 · 3225 四脚",
            "Y",
            "crystal",
            leads("X1 CASE X2 CASE"),
            land(
                "XTAL_3225_4P",
                [3.2, 2.5],
                [
                    (1, -1.1, -0.85),
                    (2, 1.1, -0.85),
                    (3, 1.1, 0.85),
                    (4, -1.1, 0.85),
                ]
                .into_iter()
                .map(|(id, x, y)| smd(id, x, y, 1.4, 1.2))
                .collect(),
            ),
        ));
        let mut pads = Vec::new();
        for (i, y) in [(1, 0.8), (2, -0.8)] {
            for (j, x) in [-2.05, 2.05].into_iter().enumerate() {
                let mut pad = smd(&format!("{i}@{j}"), x, y, 0.9, 1.);
                pad["number"] = json!(i.to_string());
                pads.push(pad);
            }
        }
        out.push(package(
            "SW_KMR2",
            "KMR2 · 轻触开关",
            "SW",
            "switch",
            leads("1 2"),
            land("KMR2", [4.6, 2.8], pads),
        ));
        out
    })
}
pub(super) fn find(id: &str) -> Option<&'static Part> {
    all().iter().find(|p| p.id == id)
}
