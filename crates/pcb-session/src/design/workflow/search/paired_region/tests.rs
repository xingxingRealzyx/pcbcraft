use super::*;

fn board(single: bool, transposed: bool) -> (Value, Vec<Value>, BTreeSet<String>) {
    let mut objects = vec![json!({"type":"outline","id":"board","w":20_000_000,"h":20_000_000})];
    let at = |x, y| if transposed { [y, x] } else { [x, y] };
    let mut movable = BTreeSet::new();
    let pad = |net: &str, p: [i64; 2], size: [i64; 2], name: &str| {
        json!({"type":"pad","net":net,"layer":"F.Cu","shape":"rect","mount":"smd","id":format!("{net}-{name}"),
            "x":p[0],"y":p[1],"w":size[0],"h":size[1]})
    };
    let trace = |net: &str, a: [i64; 2], b: [i64; 2], id: &str| {
        json!({"type":"track","net":net,"layer":"F.Cu","id":format!("{net}-{id}"),"width":200_000,
            "x":a[0],"y":a[1],"x2":b[0],"y2":b[1]})
    };
    for (sign, net, out) in [(-1, "left_in", "left_out"), (1, "right_in", "right_out")] {
        let name = if single {
            "filter"
        } else if sign < 0 {
            "series_a"
        } else {
            "series_b"
        };
        let x = sign * 500_000;
        let lane = sign * 220_000;
        if movable.insert(name.to_owned()) {
            let [px, py] = at(if single { 0 } else { x }, 0);
            let [w, h] = at(if single { 1_600_000 } else { 800_000 }, 1_600_000);
            objects.push(json!({"type":"footprint","id":name,"name":name,"layer":"F.Cu","x":px,"y":py,"w":w,"h":h}));
        }
        for (leg, y) in [(net, -800_000), (out, 800_000)] {
            let mut pin = pad(leg, at(x, y), at(800_000, 600_000), "local");
            pin["parent"] = json!(name);
            objects.push(pin);
        }
        objects.push(pad(net, at(lane, -4_900_000), at(290_000, 700_000), "pass"));
        objects.push(pad(
            net,
            at(lane, -7_000_000),
            at(290_000, 700_000),
            "remote",
        ));
        objects.push(trace(net, at(lane, -745_000), at(lane, -4_900_000), "lead"));
        let mut branch = trace(net, at(lane, -5_190_000), at(lane, -7_000_000), "locked");
        branch["locked"] = json!(true);
        branch["width"] = json!(150_000);
        objects.push(branch);
        let y = if sign < 0 { 4_500_000 } else { 5_800_000 };
        objects.push(pad(
            out,
            at(-680_000, y),
            at(1_300_000, 800_000),
            "staggered",
        ));
        if sign < 0 {
            objects.push(trace(out, at(lane, 845_000), at(lane, 4_790_000), "lead"));
        } else {
            objects.push(trace(
                out,
                at(250_000, 845_000),
                at(250_000, 5_120_000),
                "lead",
            ));
            objects.push(trace(
                out,
                at(250_000, 5_120_000),
                at(-140_000, 5_510_000),
                "tip",
            ));
        }
    }
    let pairs = vec![
        json!({"name":"before","positive":"left_in","negative":"right_in","max_gap":300_000}),
        json!({"name":"after","positive":"left_out","negative":"right_out","max_gap":300_000}),
    ];
    (
        json!({"objects":objects,"rules":{"clearance":150_000,"differential_pairs":pairs}}),
        pairs,
        movable,
    )
}

#[test]
fn preserves_fixed_branches_while_rebuilding_both_sides_of_a_series_group() {
    for single in [false, true] {
        for transposed in [false, true] {
            let (mut data, pairs, movable) = board(single, transposed);
            let baseline = engineering::inspect_pairs(&data);
            let drafts = proposals(&data, &pairs, &movable, None, 2, Goal::Optimize);
            let patch = drafts.first().expect("balanced group can move");
            assert_eq!(rows(&patch["updates"]).count(), movable.len());
            let changed: BTreeSet<_> = rows(&patch["add"])
                .map(|o| o["net"].as_str().unwrap())
                .collect();
            assert_eq!(changed.len(), 4);
            assert!(rows(&patch["add"]).all(|line| line["width"] == 200_000));
            assert!(rows(&patch["remove_ids"]).all(|id| !id.as_str().unwrap().ends_with("locked")));
            geometry::edit(
                "pcb",
                &mut data,
                "object.update_many",
                &json!({"updates":patch["updates"]}),
            )
            .unwrap();
            let objects = data["objects"].as_array_mut().unwrap();
            objects.retain(|o| !rows(&patch["remove_ids"]).any(|id| id == &o["id"]));
            objects.extend(rows(&patch["add"]).cloned());
            let after = engineering::inspect_pairs(&data);
            assert!(after[1]["length_delta_nm"].as_i64() < baseline[1]["length_delta_nm"].as_i64());
            assert_eq!(
                crate::design::connectivity::inspect(&data)["fully_connected"],
                true
            );
        }
    }
}

#[test]
fn refuses_incomplete_scopes_locks_and_parts_with_power_contacts() {
    let (mut data, pairs, movable) = board(false, false);
    let allowed = BTreeSet::from(["left_in".into(), "right_in".into()]);
    assert!(proposals(&data, &pairs, &movable, Some(&allowed), 1, Goal::Optimize).is_empty());
    let one = BTreeSet::from(["series_a".into()]);
    assert!(proposals(&data, &pairs, &one, None, 1, Goal::Optimize).is_empty());
    data["objects"][1]["locked"] = json!(true);
    assert!(proposals(&data, &pairs, &movable, None, 1, Goal::Optimize).is_empty());
    data["objects"][1]["locked"] = json!(false);
    data["objects"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"pad","id":"supply","parent":"series_b",
        "net":"GND","x":500_000,"y":0,"w":200_000,"h":200_000,"layer":"F.Cu"}));
    assert!(proposals(&data, &pairs, &movable, None, 1, Goal::Optimize).is_empty());
}
