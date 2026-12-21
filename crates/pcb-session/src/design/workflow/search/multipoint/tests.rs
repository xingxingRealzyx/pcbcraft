use super::*;

#[test]
fn adopted_fanout_can_be_replanned_without_reusing_any_board_ids() {
    let mut objects = vec![json!({"type":"outline","id":"edge","w":16_000_000,"h":10_000_000})];
    for (net, y) in [("a", -1_000_000), ("b", 1_000_000)] {
        for x in [-4_000_000, 0, 4_000_000] {
            objects.push(
                json!({"type":"pad","net":net,"id":format!("{net}-{x}"),"layer":"F.Cu",
              "shape":"rect","mount":"smd","w":600_000,"h":600_000,"x":x,"y":y}),
            );
            if x < 4_000_000 {
                objects.push(
                    json!({"type":"track","net":net,"id":format!("{net}-leg-{x}"),"layer":"F.Cu",
                  "width":200_000,"x":x,"y":y,"x2":x+4_000_000,"y2":y}),
                );
            }
        }
    }
    let pair = [json!({"name":"port","positive":"a","negative":"b","max_gap":250_000})];
    let mut data = json!({"objects":objects,"rules":{"clearance":150_000}});
    let search = |board: &Value| proposals(board, &pair, None, 4);
    let first = &search(&data)[0];
    let objects = data["objects"].as_array_mut().unwrap();
    objects.retain(|o| o["type"] != "track");
    objects.extend(rows(&first["add"]).cloned());
    // A non-copper object also occupies the first fallback ID.
    data["objects"][0]["id"] = search(&data)[0]["add"][0]["id"].clone();
    let retry = search(&data);
    assert_eq!(search(&data), retry);
    assert!(!retry.is_empty());
    for patch in retry {
        let mut occupied: HashSet<_> = rows(&data["objects"])
            .map(|o| o["id"].as_str().unwrap())
            .collect();
        assert!(rows(&patch["remove_ids"]).any(|id| id == &first["add"][0]["id"]));
        for track in rows(&patch["add"]) {
            let id = track["id"].as_str().unwrap();
            assert!(Uuid::parse_str(id).is_ok() && occupied.insert(id));
        }
    }
}

#[test]
fn deterministic_fallback_also_reserves_other_additions() {
    let mut selected = HashSet::new();
    let reserved = HashSet::new();
    let line = json!({"type":"track","net":"abc"});
    let first = fresh_id(0, &line, &reserved, &mut selected);
    let second = fresh_id(0, &line, &reserved, &mut selected);
    assert_ne!(first, second);
    assert_eq!(selected.len(), 2);
}
