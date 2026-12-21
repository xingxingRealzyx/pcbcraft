//! Resolve symbol pins and physical lands against a single workspace snapshot.
use pcb_session::design::sheet_netlist;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Probe {
    sheet_id: Option<String>,
    board_id: Option<String>,
    instance_id: Option<String>,
    reference: Option<String>,
    pin: Option<String>,
    pad_id: Option<String>,
    net: Option<String>,
}

fn rows(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn selected(filter: Option<&str>, value: &Value) -> bool {
    filter.is_none_or(|id| value == id)
}

fn pair<'a>(workspace: &'a Value, p: &Probe) -> Result<(&'a Value, &'a Value), String> {
    let docs = rows(&workspace["documents"]);
    let mut found = None;
    for board in docs.iter().filter(|d| {
        d["kind"] == "pcb"
            && selected(p.board_id.as_deref(), &d["id"])
            && d["data"]["detached"] != true
            && d["data"]["imported_kicad"] != true
    }) {
        let Some(key) = board["data"]["source_sheet"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
        else {
            continue;
        };
        for sheet in docs
            .iter()
            .filter(|d| d["kind"] == "sch" && selected(p.sheet_id.as_deref(), &d["id"]))
        {
            if [&sheet["data"]["design_id"], &sheet["path"], &sheet["id"]]
                .iter()
                .any(|id| *id == key)
                && found.replace((sheet, board)).is_some()
            {
                return Err("multiple linked pairs, specify sheet_id and board_id".into());
            }
        }
    }
    found.ok_or_else(|| "open a native PCB and its explicitly linked source sheet".into())
}

fn xy(o: &Value) -> Value {
    json!([o["x"], o["y"]])
}

struct Links<'a> {
    footprints: HashMap<&'a str, &'a Value>,
    pads: HashMap<(&'a str, &'a str), &'a Value>,
    pins: HashMap<(&'a str, &'a str), (&'a Value, &'a Value)>,
}

impl<'a> Links<'a> {
    fn new(board: &'a Value, nl: &'a Value) -> Result<Self, String> {
        let mut footprints = HashMap::new();
        let mut pads = HashMap::new();
        for obj in rows(&board["data"]["objects"]) {
            if obj["type"] == "footprint" {
                if let Some(instance) = obj["source_instance"].as_str()
                    && footprints.insert(instance, obj).is_some()
                {
                    return Err(format!("multiple footprints for instance {instance}"));
                }
            } else if obj["type"] == "pad" {
                let Some(parent) = obj["parent"].as_str() else {
                    continue;
                };
                let Some(land) = obj.get("land_id").unwrap_or(&obj["number"]).as_str() else {
                    continue;
                };
                if pads.insert((parent, land), obj).is_some() {
                    return Err(format!("ambiguous land {land} on footprint {parent}"));
                }
            }
        }
        let mut pins = HashMap::new();
        for net in rows(&nl["nets"]) {
            for pin in rows(&net["pins"]) {
                let Some(instance) = pin["object_id"].as_str() else {
                    continue;
                };
                let Some(number) = pin["pin"].as_str() else {
                    continue;
                };
                if pins
                    .insert((instance, number), (pin, &net["name"]))
                    .is_some()
                {
                    return Err(format!("ambiguous pin {number} on instance {instance}"));
                }
            }
        }
        Ok(Self {
            footprints,
            pads,
            pins,
        })
    }
}

fn mapping<'a>(data: &'a Value, key: &str) -> &'a [Value] {
    rows(&data["models"][key]["manifest"]["facets"]["land"]["pin_pad_map"])
}

fn lands<'a>(entries: &'a [Value], number: &str) -> Result<Vec<&'a str>, String> {
    let mut result = Vec::new();
    for entry in entries.iter().filter(|row| row["symbol_pin"] == number) {
        let id = entry["land_pad"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("invalid land ID")?;
        if entries.iter().filter(|row| row["land_pad"] == id).count() != 1 {
            return Err(format!("ambiguous mapping for land {id}"));
        }
        result.push(id);
    }
    Ok(result)
}

pub fn request(workspace: &Value, params: &Value) -> Result<Value, String> {
    let p = Probe::deserialize(params).map_err(|e| e.to_string())?;
    let (sheet, board) = pair(workspace, &p)?;
    let nl = sheet_netlist(&sheet["data"])?;
    let links = Links::new(board, &nl)?;
    let mut unresolved = Vec::new();
    let mut matches = Vec::new();
    for instance in rows(&sheet["data"]["objects"]).iter().filter(|o| {
        o["type"] == "component"
            && selected(p.instance_id.as_deref(), &o["id"])
            && selected(p.reference.as_deref(), &o["name"])
    }) {
        let id = instance["id"].as_str().ok_or("missing component ID")?;
        let fp = links.footprints.get(id).copied();
        let key = instance["model_key"].as_str().filter(|s| !s.is_empty());
        let (fp, key) = match (fp, key) {
            (Some(footprint), Some(key)) if footprint["model_key"] == key => (footprint, key),
            _ => {
                if p.pad_id.is_none() {
                    let reason = if fp.is_none() {
                        "unplaced"
                    } else {
                        "model_mismatch"
                    };
                    unresolved.push(
                        json!({"instance_id":id,"reference":instance["name"],"reason":reason}),
                    );
                }
                continue;
            }
        };
        let fp_id = fp["id"].as_str().ok_or("missing footprint ID")?;
        let entries = mapping(&sheet["data"], key);
        for pin in rows(&instance["pins"])
            .iter()
            .filter(|o| selected(p.pin.as_deref(), &o["number"]))
        {
            let number = pin["number"].as_str().ok_or("invalid symbol pin number")?;
            let Some(&(terminal, sheet_net)) = links.pins.get(&(id, number)) else {
                continue;
            };
            let ids = lands(entries, number)?;
            if ids.is_empty() && p.pad_id.is_none() && selected(p.net.as_deref(), sheet_net) {
                unresolved.push(json!({"instance_id":id,"pin":number,"reference":instance["name"],"reason":"unmapped_pin"}));
            }
            for land in ids {
                let Some(&pad) = links.pads.get(&(fp_id, land)) else {
                    if p.pad_id.is_none() && selected(p.net.as_deref(), sheet_net) {
                        unresolved.push(json!({"instance_id":id,"pin":number,"land_id":land,"reason":"missing_pad"}));
                    }
                    continue;
                };
                if !selected(p.pad_id.as_deref(), &pad["id"])
                    || !(selected(p.net.as_deref(), &pad["net"])
                        || selected(p.net.as_deref(), sheet_net))
                {
                    continue;
                }
                let nc = pad["intentional_nc"] == true;
                matches.push(json!({
                    "instance_id":id,"reference":instance["name"],"component_id":instance["component_id"],
                    "pin":number,"pin_name":terminal["name"],"pin_xy_nm":terminal["xy_nm"],
                    "footprint_id":fp_id,"footprint_xy_nm":xy(fp),"board_reference":fp["name"],
                    "reference_matches":fp["name"]==instance["name"],
                    "pad_id":pad["id"],"pad_number":pad["number"],"land_id":land,
                    "pad_xy_nm":xy(pad),"layer":pad["layer"],"net":pad["net"],"sheet_net":sheet_net,
                    "net_matches":if nc {Value::Null} else {json!(pad["net"]==*sheet_net)},
                    "intentional_nc":nc
                }));
            }
        }
    }
    Ok(
        json!({"sheet_id":sheet["id"],"sheet_revision":sheet["revision"],"board_id":board["id"],
        "board_revision":board["revision"],"source_sheet":board["data"]["source_sheet"],
        "total":matches.len(),"matches":matches,"unresolved":unresolved,"diagnostics":nl["diagnostics"]}),
    )
}
