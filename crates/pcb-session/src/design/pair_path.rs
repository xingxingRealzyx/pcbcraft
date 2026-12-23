//! Read-only review of a selected pair of pad-to-pad routes.
use super::{Document, engineering::si, text};
use serde_json::{Value, json};

struct Endpoints<'a> {
    net: &'a str,
    from: &'a Value,
    to: &'a Value,
}

impl<'a> Endpoints<'a> {
    fn read(data: &'a Value, p: &'a Value, fields: [&str; 3]) -> Result<Self, String> {
        let net = text(p, fields[0])?;
        let pad = |key: &str| {
            let mut pads = data["objects"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|o| {
                    o["type"] == "pad" && o["net"] == net && (o["id"] == key || o["name"] == key)
                });
            let first = pads
                .next()
                .filter(|o| o["id"].as_str().is_some_and(|id| !id.is_empty()));
            first
                .filter(|_| pads.next().is_none())
                .ok_or_else(|| format!("网络 {net} 未找到唯一焊盘 {key}"))
        };
        let from = pad(text(p, fields[1])?)?;
        let to = pad(text(p, fields[2])?)?;
        if from["id"] == to["id"] {
            return Err("请选择两个不同的端点焊盘".into());
        }
        Ok(Self { net, from, to })
    }

    fn keys(&self) -> [&str; 3] {
        [
            self.net,
            self.from["id"].as_str().unwrap(),
            self.to["id"].as_str().unwrap(),
        ]
    }

    fn describe(&self, result: &mut Value) {
        result["net"] = json!(self.net);
        for (side, pad) in [("from", self.from), ("to", self.to)] {
            result[format!("{side}_pad")] = pad["id"].clone();
            result[format!("{side}_name")] = pad["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map_or_else(|| pad["id"].clone(), |name| json!(name));
        }
    }
}

pub(super) fn request(doc: &Document, p: &Value) -> Result<Value, String> {
    let data = &doc.file.data;
    if doc.file.kind != "pcb" || doc.kicad_source.is_some() || data.get("imported_kicad").is_some()
    {
        return Err("仿真需要原生 PCB 文档".into());
    }
    let positive = Endpoints::read(data, p, ["signal_net", "from_pad", "to_pad"])?;
    let negative = Endpoints::read(
        data,
        p,
        ["negative_net", "negative_from_pad", "negative_to_pad"],
    )?;
    if positive.net == negative.net {
        return Err("差分两线必须使用不同网络".into());
    }
    let rule = data["rules"]["differential_pairs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| {
            (r["positive"] == positive.net && r["negative"] == negative.net)
                || (r["positive"] == negative.net && r["negative"] == positive.net)
        });
    let reference = rule
        .and_then(|r| r["reference_net"].as_str())
        .unwrap_or("GND");
    let limit = rule.and_then(|r| r["max_skew"].as_i64());
    let (mut report, delta) =
        si::endpoint_paths(data, [positive.keys(), negative.keys()], reference)?;
    positive.describe(&mut report["positive"]);
    negative.describe(&mut report["negative"]);
    report["scope"] = json!("endpoint_path");
    report["screening_only"] = json!(true);
    report["document_id"] = json!(doc.id);
    report["revision"] = json!(doc.file.revision);
    report["reference_net"] = json!(reference);
    report["rule_name"] = json!(rule.and_then(|r| r["name"].as_str()));
    report["max_skew_nm"] = json!(limit);
    report["within_limit"] = json!(limit.map(|max| delta <= max));
    Ok(report)
}
