//! Resolve diagnostic references against the current canvas projection.
use serde_json::{Value, json};
use std::collections::HashMap;

fn unique<T: PartialEq>(values: &mut Vec<T>, value: T) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn position(value: &Value, x: &str, y: &str) -> Option<[i64; 2]> {
    Some([value[x].as_i64()?, value[y].as_i64()?])
}

fn layers(value: &Value, into: &mut Vec<String>) {
    for name in value["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .chain(
            [value["layer"].as_str(), value["end_layer"].as_str()]
                .into_iter()
                .flatten(),
        )
    {
        if !name.is_empty() {
            unique(into, name.to_owned());
        }
    }
}

pub(in crate::design) fn locate(data: &Value, diagnostics: &mut [Value]) {
    let copper = super::super::connectivity::copper_layers(data);
    let objects: HashMap<_, _> = data["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|object| Some((object["id"].as_str()?, object)))
        .collect();
    let mut drawings: HashMap<&str, Vec<&Value>> = HashMap::new();
    for shape in data["drawing"].as_array().into_iter().flatten() {
        if let Some(owner) = shape["owner"].as_str() {
            drawings.entry(owner).or_default().push(shape);
        }
    }
    for diagnostic in diagnostics {
        let mut references = Vec::new();
        for id in ["object_id", "related_id"] {
            if let Some(id) = diagnostic[id].as_str() {
                unique(&mut references, id.to_owned());
            }
        }
        for id in diagnostic["object_ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .chain(
                diagnostic["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|item| item["uuid"].as_str()),
            )
        {
            unique(&mut references, id.to_owned());
        }
        let mut object_ids = Vec::new();
        let mut locations = Vec::new();
        for location in diagnostic["locations_nm"].as_array().into_iter().flatten() {
            if let (Some(x), Some(y)) = (location[0].as_i64(), location[1].as_i64()) {
                unique(&mut locations, [x, y]);
            }
        }
        let mut visible_layers = Vec::new();
        for id in references {
            if let Some(object) = objects.get(id.as_str()) {
                unique(&mut object_ids, id.clone());
                if object["type"] == "via"
                    && let Some((a, b)) = super::super::stackup::span(object, &copper)
                {
                    for l in &copper[a..=b] {
                        unique(&mut visible_layers, l.clone());
                    }
                } else {
                    layers(object, &mut visible_layers);
                }
                for (x, y) in [("x", "y"), ("x2", "y2")] {
                    if let Some(point) = position(object, x, y) {
                        unique(&mut locations, point);
                    }
                }
            }
            if let Some(shapes) = drawings.get(id.as_str()) {
                for shape in shapes {
                    layers(shape, &mut visible_layers);
                }
            }
        }
        diagnostic["object_ids"] = json!(object_ids);
        diagnostic["locations_nm"] = json!(locations);
        if matches!(
            diagnostic["code"].as_str(),
            Some("COPPER_SHORT" | "COPPER_CLEARANCE" | "VIA_IN_PAD" | "KEEPOUT")
        ) {
            let involved: Vec<_> = object_ids
                .iter()
                .filter_map(|id| objects.get(id.as_str()).copied())
                .collect();
            if involved.len() > 1 && involved.iter().any(|o| o["type"] == "via") {
                visible_layers.retain(|name| {
                    !super::super::stackup::is_copper(name)
                        || involved
                            .iter()
                            .all(|o| super::super::routing::on_layer(o, name))
                });
            }
        }
        diagnostic["layers"] = json!(visible_layers);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_resolves_related_objects_and_uneditable_drawing_owners() {
        let data = json!({"objects":[
            {"id":"a","x":100,"y":-200,"layer":"Top Layer"},
            {"id":"b","x":300,"y":-400,"layers":["F.Cu","B.Cu"],"layer":"F.Cu"}
        ],"drawing":[{"owner":"zone","layer":"B.Cu"},{"owner":"a","layer":"F.Mask"}]});
        let mut diagnostics = vec![
            json!({"object_id":"a","related_id":"b"}),
            json!({"object_id":"zone","items":[{"uuid":"zone"}],"locations_nm":[[123,-456]]}),
        ];
        locate(&data, &mut diagnostics);
        assert_eq!(diagnostics[0]["object_ids"], json!(["a", "b"]));
        assert_eq!(
            diagnostics[0]["locations_nm"],
            json!([[100, -200], [300, -400]])
        );
        assert_eq!(
            diagnostics[0]["layers"],
            json!(["Top Layer", "F.Mask", "F.Cu", "B.Cu"])
        );
        assert_eq!(diagnostics[1]["object_ids"], json!([]));
        assert_eq!(diagnostics[1]["object_id"], "zone");
        assert_eq!(diagnostics[1]["locations_nm"], json!([[123, -456]]));
        assert_eq!(diagnostics[1]["layers"], json!(["B.Cu"]));
    }
}
