//! A parent owns a flat electrical projection and persistent sheet bindings.
//! Refresh is explicit and keyed by the design ID, never by a path or file name.
use super::{
    DesignSession, Document, Result, Value, digest, identifier, json, key, objects, text, variants,
};
use crate::design::{clipboard, exchange, parts};
use serde::{Deserialize, Serialize};
use serde_json::Map;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use uuid::Uuid;

type Names = BTreeMap<String, String>;

#[derive(Serialize, Deserialize)]
struct SheetBinding {
    group: String,
    source_design_id: String,
    source_name: String,
    source_revision: u64,
    lineage: BTreeSet<String>,
    count: usize,
    x: i64,
    y: i64,
    dx: i64,
    dy: i64,
    ports: Names,
    // Only IDs assigned by this operation are replaced on refresh.
    members: BTreeSet<String>,
    snapshot: String,
}

fn groups(data: &Value) -> Result<Vec<SheetBinding>> {
    data.get("sheet_groups").map_or_else(
        || Ok(Vec::new()),
        |g| serde_json::from_value(g.clone()).map_err(|_| "层次原理图实例记录损坏".into()),
    )
}

fn signature(records: &[Value], ids: &BTreeSet<String>) -> Result<String> {
    let mut items = BTreeMap::new();
    for o in records {
        let id = text(o, "id")?;
        if ids.contains(id) {
            let mut copy = o.clone();
            copy.as_object_mut().ok_or("通道图元损坏")?.remove("dnp");
            items.insert(id, copy);
        }
    }
    if items.len() != ids.len() {
        return Err("通道图元已被删除，请先撤销父图内的局部修改".into());
    }
    digest(items)
}

fn source<'a>(s: &'a DesignSession, parent: &Document, p: &Value) -> Result<&'a Document> {
    let id = text(p, "source_id")?;
    let child = &s.docs[s.index(&json!({"document_id":id}), false)?];
    if child.file.kind != "sch"
        || key(parent) == key(child)
        || groups(&child.file.data)?
            .iter()
            .any(|g| g.lineage.contains(key(parent)))
    {
        return Err("子原理图无效或存在循环引用".into());
    }
    let rows = objects(&child.file.data)?;
    if !rows.iter().any(|o| o["type"] == "component") {
        return Err("子原理图至少需要一个器件".into());
    }
    for binding in groups(&child.file.data)? {
        if signature(rows, &binding.members)? != binding.snapshot {
            return Err("子图中的通道已被单独修改，请先核对层次结构".into());
        }
    }
    parts::require(s, "sch", &child.file.data)?;
    Ok(child)
}

fn mapped_ports(data: &Value, p: &Value) -> Result<Names> {
    let mut ports = Names::new();
    let power = objects(data)?
        .iter()
        .filter(|o| o["type"] == "power")
        .map(|o| text(o, "name"))
        .collect::<Result<BTreeSet<_>>>()?;
    for o in objects(data)?.iter().filter(|o| o["type"] == "port") {
        let name = text(o, "name")?;
        let target = p["ports"].get(name).map_or_else(
            || {
                Ok(if power.contains(name) {
                    name.to_owned()
                } else {
                    format!("{name}_{{n}}")
                })
            },
            |v| {
                v.as_str()
                    .filter(|n| {
                        n.trim() == *n
                            && !n.is_empty()
                            && n.len() <= 256
                            && !n.chars().any(char::is_control)
                            && !n.replace("{n}", "").contains(['{', '}'])
                    })
                    .map(str::to_string)
                    .ok_or_else(|| format!("端口映射无效 {name}"))
            },
        )?;
        if power.contains(name) && target != name {
            return Err(format!("电源端口 {name} 必须保持原名"));
        }
        ports.insert(name.to_string(), target);
    }
    if let Some(mapping) = p.get("ports") {
        for k in mapping.as_object().ok_or("ports 应为端口映射对象")?.keys() {
            if !ports.contains_key(k) {
                return Err(format!("子图中不存在端口 {k}"));
            }
        }
    }
    Ok(ports)
}

fn coordinate(p: &Value, k: &str) -> Result<i64> {
    p.get(k)
        .map_or(Some(0), Value::as_i64)
        .filter(|n| n.unsigned_abs() <= 1_000_000_000_000)
        .ok_or_else(|| format!("{k} 需要有效纳米坐标"))
}

impl SheetBinding {
    fn new(doc: &Document, p: &Value, name: &str, count: usize) -> Result<Self> {
        let data = &doc.file.data;
        let mut lineage = BTreeSet::from([key(doc).to_owned()]);
        for g in groups(data)? {
            lineage.extend(g.lineage);
        }
        Ok(Self {
            group: name.to_owned(),
            source_design_id: key(doc).to_owned(),
            source_name: doc.file.name.clone(),
            source_revision: doc.file.revision,
            lineage,
            count,
            x: coordinate(p, "x")?,
            y: coordinate(p, "y")?,
            dx: coordinate(p, "dx")?,
            dy: coordinate(p, "dy")?,
            ports: mapped_ports(data, p)?,
            members: BTreeSet::new(),
            snapshot: String::new(),
        })
    }
    fn path(&self, n: usize) -> String {
        format!("{}{n}", self.group)
    }
    fn id(&self, parent: &str, n: usize, id: &str) -> String {
        let seed = json!([
            "pcbcraft.channel/1",
            parent,
            self.source_design_id,
            self.group,
            n,
            id
        ]);
        Uuid::new_v5(&Uuid::NAMESPACE_OID, seed.to_string().as_bytes()).to_string()
    }
    fn offset(&self, n: usize) -> Result<(i64, i64)> {
        let k = i64::try_from(n - 1).map_err(|_| "实例号超出范围")?;
        Ok((self.x + k * self.dx, self.y + k * self.dy))
    }
}

// A child occupies a dedicated region. Keeping those regions disjoint (pins
// included) prevents a moved wire or junction in one sheet joining another.
struct Bounds {
    x: i128,
    y: i128,
    r: i128,
    b: i128,
}
impl Bounds {
    fn of(item: &Value) -> Result<Self> {
        let x = i128::from(item["x"].as_i64().ok_or("缺少图元 X")?);
        let y = i128::from(item["y"].as_i64().ok_or("缺少图元 Y")?);
        let mut w = i128::from(item["w"].as_i64().unwrap_or(0)) / 2;
        let mut h = i128::from(item["h"].as_i64().unwrap_or(0)) / 2;
        if item["rotation"].as_i64().unwrap_or(0).rem_euclid(180) == 90 {
            std::mem::swap(&mut w, &mut h);
        }
        let mut bx = Self {
            x: x - w,
            y: y - h,
            r: x + w,
            b: y + h,
        };
        if let (Some(x2), Some(y2)) = (item["x2"].as_i64(), item["y2"].as_i64()) {
            bx.add((x2, y2));
        }
        for pin in item["pins"].as_array().into_iter().flatten() {
            bx.add(exchange::pin_position(item, pin)?);
        }
        Ok(bx)
    }
    fn add(&mut self, (x, y): (i64, i64)) {
        self.x = self.x.min(x.into());
        self.r = self.r.max(x.into());
        self.y = self.y.min(y.into());
        self.b = self.b.max(y.into());
    }
    fn overlaps(&self, other: &Self) -> bool {
        self.x <= other.r && self.r >= other.x && self.y <= other.b && self.b >= other.y
    }
}

fn label(o: &Value) -> bool {
    matches!(o["type"].as_str(), Some("net_label" | "power" | "port"))
}

struct Expansion<'a> {
    parent: &'a str,
    source: &'a [Value],
    prior: BTreeMap<String, String>,
    occupied: Vec<Bounds>,
    refs: HashSet<String>,
    power: BTreeSet<&'a str>,
    parent_labels: BTreeSet<String>,
    nets: Names,
    model_keys: std::collections::HashMap<String, String>,
}

impl<'a> Expansion<'a> {
    fn new(
        parent: &'a Document,
        child: &'a Value,
        data: &mut Value,
        prior: BTreeMap<String, String>,
    ) -> Result<Self> {
        let source = objects(child)?;
        let power = source
            .iter()
            .filter(|o| o["type"] == "power")
            .map(|o| text(o, "name"))
            .collect::<Result<_>>()?;
        let mut models = Map::new();
        for o in source {
            if let Some(model) = o["model_key"].as_str() {
                if !models.contains_key(model) {
                    models.insert(model.to_owned(), child["models"][model].clone());
                }
            }
        }
        let model_keys = clipboard::merge_models(data, &models)?;
        let taken = objects(data)?;
        let occupied = taken.iter().map(Bounds::of).collect::<Result<_>>()?;
        let parent_labels = taken
            .iter()
            .filter(|o| label(o))
            .map(|o| text(o, "name").map(str::to_owned))
            .collect::<Result<_>>()?;
        let mut refs = taken
            .iter()
            .filter(|o| o["type"] == "component")
            .map(|o| text(o, "name").map(str::to_owned))
            .collect::<Result<HashSet<_>>>()?;
        refs.extend(prior.values().cloned());
        Ok(Self {
            parent: key(parent),
            source,
            prior,
            occupied,
            refs,
            power,
            parent_labels,
            nets: Names::new(),
            model_keys,
        })
    }

    fn net_names(&mut self, g: &SheetBinding, n: usize) -> Result<Names> {
        let mut map = Names::new();
        for o in self.source.iter().filter(|o| label(o)) {
            let name = text(o, "name")?;
            let path = g.path(n);
            let (net, owner) = if self.power.contains(name) {
                (name.to_owned(), format!("power:{name}"))
            } else if let Some(pattern) = g.ports.get(name) {
                let target = pattern.replace("{n}", &n.to_string());
                if self.power.contains(target.as_str()) {
                    return Err(format!("信号端口与电源冲突 {target}"));
                }
                (target, format!("port:{name}"))
            } else {
                let net = format!("{path}.{name}");
                if self.parent_labels.contains(&net) {
                    return Err(format!("内部网络与父图重名 {net}"));
                }
                (net, format!("{path}:{name}"))
            };
            if self
                .nets
                .insert(net.clone(), owner.clone())
                .is_some_and(|other| other != owner)
            {
                return Err(format!("端口或网络冲突 {net}"));
            }
            map.insert(name.to_string(), net);
        }
        Ok(map)
    }

    fn instance(
        &mut self,
        g: &mut SheetBinding,
        n: usize,
        items: &mut Vec<Value>,
    ) -> Result<Value> {
        let mapping = self.net_names(g, n)?;
        let path = g.path(n);
        let mut references = Names::new();
        let mut ports = Names::new();
        let mut region = Bounds {
            x: i128::MAX,
            y: i128::MAX,
            r: i128::MIN,
            b: i128::MIN,
        };
        let offset = g.offset(n)?;
        for original in self.source {
            let mut o = original.clone();
            let id = g.id(self.parent, n, text(original, "id")?);
            g.members.insert(id.clone());
            o["id"] = json!(id);
            o["channel_path"] = json!(
                original["channel_path"]
                    .as_str()
                    .map_or_else(|| path.clone(), |child| format!("{path}/{child}"))
            );
            if let Some(k) = original["model_key"].as_str() {
                o["model_key"] = json!(self.model_keys.get(k).ok_or("子图器件缺少模型")?);
            }
            if o["type"] == "component" {
                let old = text(original, "name")?;
                let reference = self
                    .prior
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| clipboard::allocate(old, &mut self.refs));
                o["name"] = json!(reference);
                references.insert(old.to_owned(), reference);
            } else if label(original) {
                let old = text(original, "name")?;
                o["name"] = json!(mapping[old]);
                if original["type"] == "port" {
                    ports.insert(old.to_owned(), mapping[old].clone());
                    o["type"] = json!("net_label");
                }
            }
            clipboard::translate(&mut o, offset)?;
            let b = Bounds::of(&o)?;
            region.x = region.x.min(b.x);
            region.y = region.y.min(b.y);
            region.r = region.r.max(b.r);
            region.b = region.b.max(b.b);
            items.push(o);
        }
        if self.occupied.iter().any(|b| b.overlaps(&region)) {
            return Err(format!(
                "通道 {path} 与父图或其他通道重叠，请调整起始位置或步距"
            ));
        }
        self.occupied.push(region);
        Ok(json!({"path":path,"references":references,"ports":ports,"offset_nm":offset}))
    }
}

fn extract(data: &mut Value, g: &SheetBinding) -> Result<BTreeMap<String, String>> {
    if signature(objects(data)?, &g.members)? != g.snapshot {
        return Err("父图中通道已被单独修改，请先撤销局部修改".into());
    }
    if objects(data)?
        .iter()
        .any(|o| o["locked"] == true && o["id"].as_str().is_some_and(|id| g.members.contains(id)))
    {
        return Err("原通道存在已锁定图元，不能替换或移除".into());
    }
    let rows = data["objects"].as_array_mut().ok_or("父图图元无效")?;
    let mut prior = BTreeMap::new();
    for item in rows.iter().filter(|o| o["type"] == "component") {
        let id = text(item, "id")?;
        if g.members.contains(id) {
            prior.insert(id.to_owned(), text(item, "name")?.to_owned());
        }
    }
    rows.retain(|o| !o["id"].as_str().is_some_and(|id| g.members.contains(id)));
    Ok(prior)
}

pub(super) fn plan(
    s: &DesignSession,
    doc: &Document,
    data: &mut Value,
    p: &Value,
) -> Result<Value> {
    let name = identifier(p, "group")?;
    let count = p["count"]
        .as_u64()
        .filter(|n| *n <= 64)
        .ok_or("通道数应为 0 至 64 的整数")?;
    let count = usize::try_from(count).map_err(|_| "通道数量过多")?;
    let mut all = groups(data)?;
    let previous = all
        .iter()
        .position(|g| g.group == name)
        .map(|i| all.remove(i));
    // Group names with numeric suffixes can otherwise alias another path,
    // e.g. the first instance of A1 and the eleventh instance of A.
    if all.iter().any(|g| {
        (1..=g.count.min(64)).any(|i| (1..=count).any(|n| g.path(i) == format!("{name}{n}")))
    }) {
        return Err("通道路径与其他实例组重复，请更换组名".into());
    }
    let mut items = Vec::new();
    let mut added = BTreeSet::new();
    let prior = if let Some(old) = &previous {
        extract(data, old)?
    } else {
        BTreeMap::new()
    };
    if count > 0 {
        let child = source(s, doc, p)?;
        if previous
            .as_ref()
            .is_some_and(|old| old.source_design_id != key(child))
        {
            return Err("同名组已关联另一张子原理图，请更换组名".into());
        }
        let src = &child.file.data;
        if objects(src)?
            .len()
            .saturating_mul(count)
            .saturating_add(objects(data)?.len())
            > 12_000
        {
            return Err("通道展开超过 12000 个图元，请减少通道数".into());
        }
        let mut group = SheetBinding::new(child, p, name, count)?;
        let mut expansion = Expansion::new(doc, src, data, prior)?;
        let rows = data["objects"].as_array_mut().ok_or("父图图元无效")?;
        for n in 1..=count {
            let record = expansion.instance(&mut group, n, rows)?;
            items.push(record);
        }
        for id in &group.members {
            if !previous.as_ref().is_some_and(|g| g.members.contains(id)) {
                added.insert(id.clone());
            }
        }
        group.snapshot = signature(rows, &group.members)?;
        all.push(group);
    } else if previous.is_none() {
        return Err("找不到要移除的通道组".into());
    }
    data["sheet_groups"] = json!(all);
    variants::reconcile(data, &added)?;
    let nets = exchange::netlist(data)?;
    let erc = exchange::check_erc(Some(s), data, &nets)?;
    if let Some(error) = erc["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|d| d["severity"] == "error")
    {
        return Err(format!("通道电气检查失败 {}", error["message"]));
    }
    let mut labels = BTreeSet::new();
    for net in nets["nets"].as_array().into_iter().flatten() {
        if !labels.insert(text(net, "name")?) {
            return Err(format!("网络名重复 {}", net["name"]));
        }
    }
    Ok(
        json!({"group":name,"instances":items,"replacing":previous.is_some(),"diagnostics":erc["diagnostics"],"net_count":labels.len()}),
    )
}
