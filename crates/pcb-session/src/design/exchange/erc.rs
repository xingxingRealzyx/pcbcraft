//! Pin-level checks against the same connectivity graph used by ECO.
use super::{DesignSession, netlist, on_wire, rows, xy};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(super) fn report(session: &DesignSession, data: &Value) -> Result<Value, String> {
    let nl = netlist(data)?;
    check(Some(session), data, &nl)
}

pub(in crate::design) fn check(
    session: Option<&DesignSession>,
    data: &Value,
    nl: &Value,
) -> Result<Value, String> {
    let redundant = session
        .map(|s| super::super::application::redundant_outputs(s, data, nl))
        .unwrap_or_default();
    let mut diagnostics = nl["diagnostics"].as_array().cloned().unwrap_or_default();
    let mut marks = BTreeSet::new();
    let mut terminals = BTreeSet::new();
    for o in rows(data, "objects").filter(|o| o["type"] == "no_connect") {
        if !marks.insert(xy(o)) {
            diagnostics.push(json!({"code":"DUPLICATE_NC","severity":"warning","message":"重复未连接标记","object_id":o["id"]}));
        }
    }
    for net in rows(nl, "nets") {
        let pins = net["pins"].as_array().ok_or("缺少网络引脚")?;
        let mut outputs = 0;
        let mut inputs = 0;
        let mut powered = false;
        for pin in pins {
            let pos = (
                pin["xy_nm"][0].as_i64().unwrap_or_default(),
                pin["xy_nm"][1].as_i64().unwrap_or_default(),
            );
            terminals.insert(pos);
            let connected = pins.len() > 1
                || rows(data, "objects").any(|o| match o["type"].as_str() {
                    Some("net_label" | "power" | "port") => xy(o) == pos,
                    Some("wire") => on_wire(
                        pos,
                        xy(o),
                        (
                            o["x2"].as_i64().unwrap_or_default(),
                            o["y2"].as_i64().unwrap_or_default(),
                        ),
                    ),
                    _ => false,
                });
            let kind = pin["electrical_type"].as_str().unwrap_or("passive");
            let nc = marks.contains(&pos) || kind == "no_connect";
            let id = format!(
                "{}.{}",
                pin["reference"].as_str().unwrap_or_default(),
                pin["pin"].as_str().unwrap_or_default()
            );
            if nc && connected {
                diagnostics.push(json!({"code":"NC_CONNECTED","severity":"error","message":format!("{id} 标记未连接但已接入网络"),"object_id":pin["object_id"]}));
            } else if !nc && !connected {
                let level = if matches!(kind, "power_in" | "power_input") {
                    "error"
                } else {
                    "warning"
                };
                diagnostics.push(json!({"code":"FLOATING_PIN","severity":level,"message":format!("{id} 悬空，请连接或放置未连接标记"),"object_id":pin["object_id"]}));
            }
            outputs += usize::from(
                matches!(kind, "output" | "power_output" | "power_out") && !redundant.contains(&id),
            );
            inputs += usize::from((!nc || connected) && matches!(kind, "power_input" | "power_in"));
            powered |= matches!(kind, "power_output" | "power_out");
        }
        let name = net["name"].as_str().unwrap_or_default();
        if outputs > 1 {
            diagnostics.push(json!({"code":"DRIVER_CONFLICT","severity":"error","message":format!("{name} 有 {outputs} 个输出驱动"),"object_id":pins[0]["object_id"]}));
        }
        if inputs > 0
            && !powered
            && !rows(data, "objects").any(|o| o["type"] == "power" && o["name"] == name)
        {
            diagnostics.push(json!({"code":"UNDRIVEN_POWER","severity":"warning","message":format!("{name} 未发现电源输出，请核对外部供电"),"object_id":pins[0]["object_id"]}));
        }
        if pins.is_empty() {
            diagnostics.push(json!({"code":"EMPTY_NET","severity":"warning","message":format!("网络 {name} 没有引脚")}));
        }
    }
    for o in
        rows(data, "objects").filter(|o| o["type"] == "no_connect" && !terminals.contains(&xy(o)))
    {
        diagnostics.push(json!({"code":"ORPHAN_NC","severity":"error","message":"未连接标记没有对准引脚","object_id":o["id"]}));
    }
    let valid = !diagnostics.iter().any(|d| d["severity"] == "error");
    Ok(
        json!({"engine":"pcbcraft","valid":valid,"diagnostics":diagnostics,"pin_count":terminals.len()}),
    )
}

#[test]
fn nc_power_requires_an_isolated_explicit_mark() {
    let nl = json!({"nets":[{"name":"VDD","pins":[{"reference":"U","pin":"1","electrical_type":"power_input","xy_nm":[0,0]}]}]});
    let mut data = json!({"objects":[{"type":"no_connect","x":0,"y":0}]});
    assert_eq!(check(None, &data, &nl).unwrap()["diagnostics"], json!([]));
    data["objects"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"net_label","name":"VDD","x":0,"y":0}));
    assert_eq!(
        check(None, &data, &nl).unwrap()["diagnostics"][0]["code"],
        "NC_CONNECTED"
    );
    data["objects"] = json!([]);
    assert_eq!(check(None, &data, &nl).unwrap()["valid"], false);
}
