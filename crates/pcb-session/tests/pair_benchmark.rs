//! Reproducible multi-pair routing regression, entirely in memory.
//! `cargo test -p pcb-session --test pair_benchmark -- --nocapture`
#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

const MM: i64 = 1_000_000;
const LANES: [i64; 4] = [-15, -5, 5, 15];
const STACKS: [usize; 8] = [2, 4, 6, 8, 12, 16, 32, 64];

fn run(s: &mut DesignSession, method: &str, args: Value) -> Value {
    s.request(method, args)
        .unwrap_or_else(|e| panic!("{method} {e}"))
}

struct Fixture {
    layers: usize,
    vertical: bool,
    alternate: String,
    width: i64,
}
impl Fixture {
    fn rect(&self, key: &str, net: &str, pos: [i64; 2], size: [i64; 2], foil: &str) -> Value {
        let i = usize::from(self.vertical);
        json!({"type":"pad","id":key,"shape":"rect","net":net,
            "x":pos[i],"y":pos[1-i],"w":size[i],"h":size[1-i],"layer":foil})
    }
    fn board(&self) -> DesignSession {
        let mut s = DesignSession::default();
        run(&mut s, "document.new", json!({"kind":"pcb"}));
        let (width, height) = if self.vertical { (42, 60) } else { (60, 42) };
        run(&mut s, "board.outline", json!({"w":width*MM,"h":height*MM}));
        if self.layers > 2 {
            run(
                &mut s,
                "board.set_stackup",
                json!({"layer_count":self.layers}),
            );
        }
        let mut objects = vec![];
        let mut pairs = vec![];
        let half = (self.width + 200_000) / 2;
        // Four links must coexist on the saved board. Alternate between
        // equal pitch, offset sockets, widened exits, and a reversed run.
        for (k, y) in LANES.into_iter().enumerate() {
            let positive = format!("P{k}");
            let negative = format!("N{k}");
            pairs.push(
                json!({"name":format!("link{k}"),"positive":positive,"negative":negative,
                "min_gap":200_000,"max_gap":200_000,"max_skew":1_000,"max_uncoupled":6*MM}),
            );
            let shift = [0, MM, -MM, 0][k];
            let pitch = half + [0, 0, 500_000, 400_000][k];
            for (net, sign) in [(&positive, -1), (&negative, 1)] {
                for (suffix, x, dy) in [
                    ("a", -26 * MM, sign * half),
                    ("b", 26 * MM, shift + sign * pitch),
                ] {
                    objects.push(self.rect(
                        &format!("{net}{suffix}"),
                        net,
                        [x, y * MM + dy],
                        [260_000, 220_000],
                        "Top Layer",
                    ));
                }
            }
            // Paired obstacles on the active routing layer; alternating
            // offsets leave separate local lanes without a shared trunk.
            let layer = if self.layers == 2 {
                "Top Layer"
            } else {
                &self.alternate
            };
            for (suffix, x, off) in [("L", -6, -1), ("R", 6, 1)] {
                let key = format!("{suffix}{k}");
                objects.push(self.rect(
                    &key,
                    &key,
                    [x * MM, (y + off) * MM],
                    [2 * MM, 3 * MM],
                    layer,
                ));
            }
        }
        if self.layers > 2 {
            objects.push(self.wall("front", "Top Layer"));
        }
        run(&mut s, "object.add_many", json!({"objects":objects}));
        run(
            &mut s,
            "document.rules",
            json!({"rules":{
            "min_track_width":150_000,"clearance":120_000,"board_edge_clearance":200_000,
            "hole_clearance":200_000,"min_drill":300_000,"min_annular_ring":150_000,
            "max_vias":2,"differential_pairs":pairs}}),
        );
        s
    }
    fn wall(&self, key: &str, layer: &str) -> Value {
        self.rect(key, key, [0, 0], [2 * MM, 41 * MM], layer)
    }
    fn params(&self, k: usize) -> Value {
        let mut ids = [
            format!("P{k}a"),
            format!("P{k}b"),
            format!("N{k}a"),
            format!("N{k}b"),
        ];
        if k == 3 {
            ids.swap(0, 1);
            ids.swap(2, 3);
        }
        json!({"ids":ids,"width":self.width,"gap":200_000,"detour_layer":self.alternate})
    }
}

fn check_blocked(f: &Fixture, s: &mut DesignSession) {
    if f.layers == 2 {
        run(
            s,
            "object.add",
            json!({"object":f.wall("front","Top Layer")}),
        );
    }
    run(
        s,
        "object.add",
        json!({"object":f.wall("back",&f.alternate)}),
    );
    let before = run(s, "document.get", json!({}));
    for k in 0..LANES.len() {
        assert!(s.request("board.route_pair", f.params(k)).is_err());
        assert_eq!(before, run(s, "document.get", json!({})));
    }
}

fn copper_length(document: &Value, net: &str) -> f64 {
    let dist =
        |o: &Value, a: &str, b: &str| (o[a].as_i64().unwrap() - o[b].as_i64().unwrap()) as f64;
    document["data"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["type"] == "track" && o["net"] == net)
        .map(|o| dist(o, "x", "x2").hypot(dist(o, "y", "y2")))
        .sum()
}

fn open_count(s: &mut DesignSession) -> u64 {
    run(s, "board.connectivity", json!({}))["unconnected_count"]
        .as_u64()
        .unwrap()
}

#[test]
fn multi_board_pair_metrics() {
    let mut total = 0;
    let mut connected = 0;
    let mut worst_skew = 0;
    let mut through = 0;
    let mut rejected = 0;
    let mut clean = 0;
    for (i, layers) in STACKS.into_iter().enumerate() {
        let f = Fixture {
            layers,
            vertical: i % 2 == 1,
            alternate: if layers == 2 {
                "B.Cu".into()
            } else {
                format!("In{}.Cu", layers - 2)
            },
            width: [160_000, 200_000, 240_000][i % 3],
        };
        let mut s = f.board();
        let start = open_count(&mut s);
        assert_eq!(start, 8);
        let mut max_skew = 0;
        let mut vias = 0;
        for k in 0..LANES.len() {
            let mut p = f.params(k);
            p["preview"] = json!(true);
            let before = run(&mut s, "document.get", json!({}));
            let trial = run(&mut s, "board.route_pair", p.clone());
            assert_eq!(before, run(&mut s, "document.get", json!({})));
            p["preview"] = json!(false);
            p["expected_revision"] = trial["revision"].clone();
            let result = run(&mut s, "board.route_pair", p);
            assert_eq!(result["committed"], true);
            assert_eq!(result["strategy"], trial["strategy"]);
            assert_eq!(open_count(&mut s), start - 2 * (k + 1) as u64);
            let doc = run(&mut s, "document.get", json!({}));
            let lengths = ["P", "N"].map(|prefix| copper_length(&doc, &format!("{prefix}{k}")));
            assert!(lengths.iter().all(|v| *v >= 52. * MM as f64));
            let skew = (lengths[0] - lengths[1]).abs().round() as i64;
            assert_eq!(result["skew_nm"], skew);
            max_skew = max_skew.max(skew);
            vias = doc["data"]["objects"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|o| o["type"] == "via")
                .count();
        }
        assert_eq!(vias, if layers == 2 { 0 } else { 16 });
        let drc = run(&mut s, "board.drc", json!({}));
        assert_eq!(drc["valid"], true, "{drc}");
        assert_eq!(drc["diagnostics"], json!([]), "{drc}");
        let remaining = open_count(&mut s);
        assert_eq!(remaining, 0);
        assert_eq!(drc["unconnected_count"], remaining);
        check_blocked(&f, &mut f.board());
        total += start;
        connected += start - remaining;
        worst_skew = worst_skew.max(max_skew);
        through += vias;
        rejected += LANES.len();
        clean += 1;
        println!(
            "{}",
            json!({"layers":layers,"vertical":f.vertical,"width_nm":f.width,"connected":start-remaining,
          "drc_diagnostics":drc["diagnostics"].as_array().unwrap().len(),"max_skew_nm":max_skew,"vias":vias,
          "blocked_unchanged":LANES.len()})
        );
    }
    assert_eq!(worst_skew, 0);
    println!(
        "{}",
        json!({"boards":STACKS.len(),"required":total,"connected":connected,
        "clean_boards":clean,"max_skew_nm":worst_skew,"vias":through,"blocked_unchanged":rejected})
    );
}
