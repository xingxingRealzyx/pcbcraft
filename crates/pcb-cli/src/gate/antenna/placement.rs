//! Translate an eligible radiator back to `PCBCraft`'s native, integer-nm
//! geometry. `EMCraft`'s port-axis transform is confined to the solver model.
use super::{Value, json, rows};

fn nm(value: &Value) -> i64 {
    // Coordinates and widths are bounded by model::validate before we get here.
    (value.as_f64().expect("validated antenna dimension") * 1e6).round() as i64
}

pub(super) fn proposal(layouts: &[Value], origin: [i64; 2]) -> Value {
    let mut objects = vec![];
    let mut shorts = vec![];
    for layout in layouts {
        let c = &layout["candidates"][0];
        let rect = &layout["keepout_mm"];
        let keepout = [
            nm(&rect[0]) + origin[0],
            nm(&rect[1]) + origin[1],
            nm(&rect[2]) + origin[0],
            nm(&rect[3]) + origin[1],
        ];
        let mut first = true;
        for t in rows(&c["tracks"]) {
            for ends in rows(&t["points_mm"]).windows(2) {
                let mut track = json!({"type":"track","layer":"F.Cu","net":layout["net"],"locked":true,
                    "width":nm(&t["width_mm"]),
                    "x":nm(&ends[0][0])+origin[0],"y":nm(&ends[0][1])+origin[1],
                    "x2":nm(&ends[1][0])+origin[0],"y2":nm(&ends[1][1])+origin[1]});
                if first {
                    track["antenna_keepout_nm"] = json!(keepout);
                    first = false;
                }
                objects.push(track);
            }
        }
        if c["short_mm"].is_array() {
            let s = &c["short_mm"];
            shorts.push(json!({"net":layout["net"],"ground_net":layout["ground_net"],
                "reference_layer":layout["reference_layer"],"x":nm(&s[0])+origin[0],"y":nm(&s[1])+origin[1],"drill":nm(&s[2])}));
        }
    }
    // A PEC short in an EM model is not authority to connect two different
    // logical nets. The schematic and physical net tie must agree first.
    if !shorts.is_empty() {
        return json!({"origin_nm":origin,"tracks":objects,"shorts":shorts,"requires_net_tie":true,
            "next":"先确认短接支路在原理图和 PCB 上的接地方式，不可直接跨网络短接"});
    }
    json!({"origin_nm":origin,"requires_net_tie":false,
        "proposal":{"method":"object.add_many","params":{"objects":objects}}})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn move_to_native_origin_and_protect_the_rect_on_all_layers() {
        let mut design = json!({"net":"RF","ground_net":"GND","reference_layer":"B.Cu","keepout_mm":[0,1,3,7],
          "candidates":[{"tracks":[{"width_mm":0.23,"points_mm":[[5,3],[2,3],[2,5]]}]}]});
        let value = proposal(std::slice::from_ref(&design), [-1_000_000, 2_000_000]);
        let tracks = rows(&value["proposal"]["params"]["objects"]);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0]["x"], 4_000_000);
        assert_eq!(
            tracks[0]["antenna_keepout_nm"],
            json!([-1_000_000, 3_000_000, 2_000_000, 9_000_000])
        );
        assert_eq!(tracks[1]["y2"], 7_000_000);
        assert_eq!(tracks[1]["width"], 230_000);
        assert!(tracks.iter().all(|t| t["locked"] == true));
        design["candidates"][0]["short_mm"] = json!([4, 3, 0.2]);
        let short = proposal(&[design], [0, 0]);
        assert_eq!(short["requires_net_tie"], true);
        assert!(short["proposal"].is_null());
    }
}
