//! Only populated signal terminals participate in topology inference. All
//! physical pads still participate in copper solving and name resolution.
use super::{BTreeMap, BTreeSet, Group, Parts, Pins, Value, mirrored, other_net};

pub(super) struct Contacts<'a> {
    pub(super) parts: Parts<'a>,
    pub(super) connectors: BTreeSet<&'a str>,
    nets: Parts<'a>,
    aliases: BTreeMap<(&'a str, &'a str), Option<&'a Value>>,
}

impl<'a> Contacts<'a> {
    pub(super) fn new(data: &'a Value) -> Self {
        let objects = data["objects"].as_array().map_or(&[][..], Vec::as_slice);
        let mut skipped = BTreeSet::new();
        let mut connectors = BTreeSet::new();
        for part in objects.iter().filter(|o| o["type"] == "footprint") {
            let Some(id) = part["id"].as_str() else {
                continue;
            };
            let origin = &data["models"][part["model_key"].as_str().unwrap_or_default()]["manifest"]
                ["part"]["origin"];
            let properties = [part, origin]
                .iter()
                .flat_map(|o| {
                    ["category", "symbol_kind", "library", "value"]
                        .into_iter()
                        .filter_map(|k| o[k].as_str())
                })
                .collect::<Vec<_>>()
                .join(" ")
                .to_ascii_uppercase();
            let connector = ["CONNECTOR", "RECEPTACLE", "连接器", "插座"]
                .iter()
                .any(|s| properties.contains(s));
            if part["dnp"] == true
                || !connector
                    && ["ESD", "TVS", "静电保护", "瞬态抑制"]
                        .iter()
                        .any(|s| properties.contains(s))
            {
                skipped.insert(id);
            } else if connector {
                connectors.insert(id);
            }
        }
        let mut parts = Parts::new();
        let mut nets = Parts::new();
        let mut aliases = BTreeMap::new();
        for o in objects.iter().filter(|o| o["type"] == "pad") {
            let parent = o["parent"].as_str().unwrap_or_default();
            let active = !skipped.contains(parent)
                && o["dnp"] != true
                && o["intentional_nc"] != true
                && o["mount"] != "np_thru_hole";
            if active && !parent.is_empty() {
                parts.entry(parent).or_default().push(o);
            }
            if let Some(net) = o["net"].as_str() {
                if active {
                    nets.entry(net).or_default().push(o);
                }
                for key in ["id", "name"]
                    .into_iter()
                    .filter_map(|k| o[k].as_str())
                    .filter(|k| !k.is_empty())
                {
                    aliases
                        .entry((net, key))
                        .and_modify(|p: &mut Option<&Value>| {
                            if p.is_some_and(|prev| !std::ptr::eq(prev, o)) {
                                *p = None;
                            }
                        })
                        .or_insert(Some(o));
                }
            }
        }
        Self {
            parts,
            connectors,
            nets,
            aliases,
        }
    }

    pub(super) fn matches(&self, pad: &Value, key: &Value) -> bool {
        pad["net"]
            .as_str()
            .zip(key.as_str())
            .and_then(|k| self.aliases.get(&k))
            .copied()
            .flatten()
            .is_some_and(|actual| std::ptr::eq(actual, pad))
    }

    pub(super) fn owners(&self, net: &str) -> BTreeSet<&'a str> {
        self.nets
            .get(net)
            .into_iter()
            .flatten()
            .filter_map(|pad| pad["parent"].as_str().filter(|owner| !owner.is_empty()))
            .collect()
    }

    pub(super) fn groups(
        &self,
        nets: [&str; 2],
        reference: &Value,
        limit: usize,
    ) -> Option<Parts<'a>> {
        // A fitted two-terminal shunt to this pair's declared reference is a
        // load, not a third driver. Never traverse it to another signal.
        let shunt = reference
            .as_str()
            .filter(|n| !n.is_empty() && !nets.contains(n));
        let [p, n] = nets.map(|net| {
            self.nets
                .get(net)
                .into_iter()
                .flatten()
                .copied()
                .filter(|pad| shunt.is_none() || other_net(&self.parts, pad) != shunt)
                .collect::<Vec<_>>()
        });
        if p.len() != n.len() || !(2..=limit).contains(&p.len()) {
            return None;
        }
        let mut ids = BTreeSet::new();
        let mut groups = Parts::new();
        for &pad in p.iter().chain(&n) {
            let id = pad["id"].as_str()?;
            if id.is_empty() || !ids.insert(id) {
                return None;
            }
            groups
                .entry(pad["parent"].as_str().unwrap_or_default())
                .or_default()
                .push(pad);
        }
        if let Some(pads) = groups.get_mut("") {
            if pads.len() != p.len() + n.len() {
                return None;
            }
            pads.sort_by_key(|o| o["id"].as_str());
        }
        Some(groups)
    }

    pub(super) fn alternatives(&self, owner: &str, pins: &Group<'a>) -> Option<Vec<Pins<'a>>> {
        if owner.is_empty() {
            return None;
        }
        let geometry = mirrored(pins);
        if !self.connectors.contains(owner) {
            return geometry;
        }
        // A connector can have separate physical rows. Require exactly one
        // same-number P and one same-number N in every labelled contact bank.
        let Some(rows) = banks(pins) else {
            return geometry;
        };
        if geometry.is_some_and(|g| g.iter().any(|p| !rows.contains(p))) {
            return None;
        }
        Some(rows)
    }
}

fn banks<'a>(pins: &Group<'a>) -> Option<Vec<Pins<'a>>> {
    if pins[0].len() < 2 || pins[0].len() != pins[1].len() {
        return None;
    }
    let mut rows = BTreeMap::new();
    for (side, pads) in pins.iter().enumerate() {
        let mut column = None;
        for &pad in pads {
            let number = pad["number"].as_str().or_else(|| pad["land_id"].as_str())?;
            let (bank, pin) = number.split_at(number.find(|c: char| c.is_ascii_digit())?);
            if bank.is_empty()
                || !bank.bytes().all(|c| c.is_ascii_alphabetic())
                || !pin.bytes().all(|c| c.is_ascii_digit())
                || column.replace(pin).is_some_and(|old| old != pin)
                || rows.entry(bank).or_insert([None, None])[side]
                    .replace(pad)
                    .is_some()
            {
                return None;
            }
        }
    }
    rows.into_values().map(|[p, n]| Some([p?, n?])).collect()
}
