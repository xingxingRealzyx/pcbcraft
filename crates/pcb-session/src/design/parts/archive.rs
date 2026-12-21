//! Read a V2 `.elibz` in memory. Only the device index and the two selected
//! JSON Lines members are inflated. Member names are never filesystem paths.
use super::{Fallible, Value, easyeda, import::Loaded, json, text};
use serde::{Deserialize, Deserializer, de};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};
use std::{fs::File, path::Path};
use zip::{CompressionMethod, ZipArchive};

const MIB: u64 = 1024 * 1024;
const MAX_FILE: u64 = 32 * MIB;
const MAX_TOTAL: u64 = 128 * MIB;
const MAX_ENTRIES: usize = 4096;

type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;
type Members = BTreeMap<String, usize>;

fn invalid(e: impl std::fmt::Display) -> String {
    format!("EasyEDA .elibz 读取失败：{e}")
}

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn le16(raw: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([raw[at], raw[at + 1]]))
}

// zip 4 coalesces duplicate names in its index. Check the original ZIP32
// single-disk entry count before parsing and compare it with the index.
fn open(raw: &[u8]) -> Fallible<Archive<'_>> {
    const END: usize = 22;
    let start = raw.len().saturating_sub(END + usize::from(u16::MAX));
    let pos = raw[start..]
        .windows(END)
        .rposition(|r| r.starts_with(b"PK\x05\x06"))
        .ok_or("缺少 ZIP 目录")?
        + start;
    let footer = &raw[pos..];
    let count = le16(footer, 10);
    let bytes = |i: usize| {
        u32::from_le_bytes([footer[i], footer[i + 1], footer[i + 2], footer[i + 3]]) as usize
    };
    let directory = bytes(16);
    if footer.len() != END + le16(footer, 20)
        || footer[4..8] != [0; 4]
        || !(1..=MAX_ENTRIES).contains(&count)
        || le16(footer, 8) != count
        || directory.checked_add(bytes(12)) != Some(pos)
        || (pos >= 20 && &raw[pos - 20..pos - 16] == b"PK\x06\x07")
    {
        return Err("只支持单卷、至多 4096 项的普通 ZIP32 器件库".into());
    }
    let zip = ZipArchive::new(Cursor::new(raw)).map_err(invalid)?;
    if zip.len() != count || zip.offset() != 0 || zip.central_directory_start() != directory as u64
    {
        return Err("ZIP 目录偏移无效或包含重复条目".into());
    }
    Ok(zip)
}

#[derive(Default)]
struct Index {
    manifest: Option<usize>,
    symbols: Members,
    footprints: Members,
}

pub(super) fn check_name(path: &str) -> Fallible<()> {
    if path.len() > 512
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
        || path
            .strip_suffix('/')
            .unwrap_or(path)
            .split('/')
            .any(|s| matches!(s, "" | "." | "..") || s.trim() != s)
    {
        return Err("压缩包成员路径无效".into());
    }
    Ok(())
}

impl Index {
    fn add(&mut self, path: &str, i: usize) -> Fallible<()> {
        let name = path.rsplit('/').next().ok_or("成员文件名无效")?;
        if name.eq_ignore_ascii_case("device.json") {
            if self.manifest.replace(i).is_some() {
                return Err("器件库包含多份 device.json".into());
            }
            return Ok(());
        }
        let Some((id, ext)) = name.rsplit_once('.') else {
            return Ok(());
        };
        let entries = match ext.to_ascii_lowercase().as_str() {
            "esym" => &mut self.symbols,
            "efoo" => &mut self.footprints,
            "esch" | "epcb" | "eprj" | "eprj3" => return Err("不支持将工程作为器件库导入".into()),
            _ if name.eq_ignore_ascii_case("project.json") => {
                return Err("请导入独立器件库，不能使用工程归档".into());
            }
            _ => return Ok(()),
        };
        if id.is_empty() || entries.insert(id.to_owned(), i).is_some() {
            return Err(format!("无效或重复的器件库成员标识 {name}"));
        }
        Ok(())
    }

    fn scan(zip: &mut Archive<'_>, raw: &[u8]) -> Fallible<Self> {
        let mut index = Self::default();
        let mut names = BTreeSet::new();
        let mut ranges = Vec::new();
        let mut total = 0;
        let directory = zip.central_directory_start();
        for i in 0..zip.len() {
            let f = zip.by_index_raw(i).map_err(invalid)?;
            let name = f.name();
            check_name(name)?;
            if !names.insert(name.trim_end_matches('/').to_lowercase())
                || f.enclosed_name().is_none()
                || f.is_symlink()
                || f.encrypted()
                || (f.is_dir() && f.size() != 0)
                || !matches!(
                    f.compression(),
                    CompressionMethod::Stored | CompressionMethod::Deflated
                )
                || f.unix_mode()
                    .is_some_and(|mode| !matches!(mode & 0o170_000, 0 | 0o040_000 | 0o100_000))
            {
                return Err(format!("无效、重复、加密或不支持的 ZIP 成员 {name}"));
            }
            if f.size() > MAX_FILE || f.compressed_size() > MAX_FILE || total + f.size() > MAX_TOTAL
            {
                return Err("ZIP 单项超过 32 MiB 或总展开大小超过 128 MiB".into());
            }
            total += f.size();
            let start = usize::try_from(f.header_start()).map_err(invalid)?;
            let local = raw
                .get(start..)
                .filter(|b| b.len() >= 30 && b.starts_with(b"PK\x03\x04"))
                .ok_or("ZIP 本地头无效")?;
            let central = raw
                .get(usize::try_from(f.central_header_start()).map_err(invalid)?..)
                .filter(|b| b.len() >= 46 && b.starts_with(b"PK\x01\x02"))
                .ok_or("ZIP 目录项无效")?;
            if local.get(30..30 + le16(local, 26)) != Some(f.name_raw())
                || name.as_bytes() != f.name_raw()
                || local[6] & 1 != 0
                || local[6..10] != central[8..12]
                || (local[6] & 8 == 0 && local[14..26] != central[16..28])
                || f.data_start() > directory
                || f.compressed_size() > directory - f.data_start()
            {
                return Err("ZIP 本地头与目录不一致".into());
            }
            ranges.push((f.header_start(), f.data_start() + f.compressed_size()));
            if !f.is_dir() {
                index.add(name, i)?;
            }
        }
        ranges.sort_unstable();
        if ranges.windows(2).any(|r| r[1].0 < r[0].1) {
            return Err("ZIP 成员偏移重叠".into());
        }
        Ok(index)
    }
}

fn read(zip: &mut Archive<'_>, index: usize, limit: u64) -> Fallible<String> {
    let member = zip.by_index(index).map_err(invalid)?;
    let expected = member.size();
    if expected > limit {
        return Err("器件库成员过大".into());
    }
    let mut raw = String::new();
    // Read through EOF for the ZIP reader's CRC check. Never trust an
    // understated directory size as permission for an unbounded inflate.
    let read = member
        .take(expected + 1)
        .read_to_string(&mut raw)
        .map_err(invalid)?;
    if read as u64 != expected {
        return Err("ZIP 成员长度与目录不一致".into());
    }
    Ok(raw)
}

// Use typed fields and a unique-key visitor so duplicate IDs or conflicting
// Symbol / Footprint keys cannot silently overwrite an earlier association.
fn unique<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Unique<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> de::Visitor<'de> for Unique<T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a table of unique IDs")
        }
        fn visit_map<A: de::MapAccess<'de>>(self, mut a: A) -> Result<Self::Value, A::Error> {
            let mut items = BTreeMap::new();
            while let Some((id, entry)) = a.next_entry::<String, T>()? {
                if items.len() >= MAX_ENTRIES
                    || id.is_empty()
                    || id.len() > 512
                    || id.chars().any(char::is_control)
                    || items.insert(id, entry).is_some()
                {
                    return Err(de::Error::custom("器件表超限或标识重复、无效"));
                }
            }
            Ok(items)
        }
    }
    deserializer.deserialize_map(Unique(std::marker::PhantomData))
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(deserialize_with = "unique")]
    devices: BTreeMap<String, Device>,
    #[serde(default, deserialize_with = "unique")]
    symbols: BTreeMap<String, Entry>,
    #[serde(default, deserialize_with = "unique")]
    footprints: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "docType")]
    doc_type: Option<Value>,
}

#[derive(Deserialize)]
struct Device {
    title: Option<String>,
    display_title: Option<String>,
    attributes: Attributes,
    symbol: Option<Reference>,
    footprint: Option<Reference>,
}

#[derive(Deserialize)]
struct Reference {
    uuid: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Attributes {
    symbol: String,
    footprint: String,
}

struct Choice {
    id: Option<String>,
    title: Option<String>,
    name: String,
    symbol: usize,
    land: usize,
}

fn resolve(
    entries: &Members,
    table: &BTreeMap<String, Entry>,
    expected: u8,
    key: &str,
    reference: Option<&Reference>,
) -> Fallible<usize> {
    if reference.is_some_and(|r| r.uuid != key) || (!table.is_empty() && !table.contains_key(key)) {
        return Err(format!("device.json 中器件引用不一致：{key}"));
    }
    if table
        .get(key)
        .and_then(|e| e.doc_type.as_ref())
        .is_some_and(|ty| {
            ty != expected && ty.as_str().and_then(|s| s.parse::<u8>().ok()) != Some(expected)
        })
    {
        return Err(format!("device.json 中器件成员类型不符：{key}"));
    }
    entries
        .get(key)
        .copied()
        .ok_or_else(|| format!("器件库缺少成员 {key}"))
}

fn choices(zip: &mut Archive<'_>, index: &Index) -> Fallible<Vec<Choice>> {
    let Some(pos) = index.manifest else {
        if index.symbols.len() != 1 || index.footprints.len() != 1 {
            return Err("无 device.json 时只能导入唯一的一对 .esym 和 .efoo".into());
        }
        let (id, symbol) = index.symbols.first_key_value().ok_or("缺少符号")?;
        let (_, land) = index.footprints.first_key_value().ok_or("缺少封装")?;
        return Ok(vec![Choice {
            id: None,
            title: None,
            name: id.clone(),
            symbol: *symbol,
            land: *land,
        }]);
    };
    let raw = read(zip, pos, 8 * MIB)?;
    let model: Manifest =
        serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(invalid)?;
    if model.devices.is_empty() {
        return Err("device.json 未列出器件".into());
    }
    let mut list = vec![];
    let mut names = BTreeSet::new();
    let mut collision = false;
    for (id, device) in model.devices {
        let name = device
            .display_title
            .filter(|v| !v.trim().is_empty())
            .or(device.title)
            .unwrap_or_else(|| id.clone());
        if name.trim().is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
            return Err("器件显示名称无效".into());
        }
        collision |= !names.insert(name.clone());
        list.push(Choice {
            symbol: resolve(
                &index.symbols,
                &model.symbols,
                2,
                &device.attributes.symbol,
                device.symbol.as_ref(),
            )?,
            land: resolve(
                &index.footprints,
                &model.footprints,
                4,
                &device.attributes.footprint,
                device.footprint.as_ref(),
            )?,
            id: Some(id),
            title: Some(name.clone()),
            name,
        });
    }
    // If labels collide, expose device IDs for every item. No positional or
    // first-match fallback, even when two devices share a symbol.
    if collision {
        for item in &mut list {
            item.name = item.id.clone().ok_or("器件没有 UUID")?;
        }
    }
    list.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}

pub(super) fn load(p: &Value) -> Fallible<Loaded> {
    if p.get("footprint_path").is_some()
        || p.get("footprint_part_id").is_some()
        || p.get("path").is_some()
    {
        return Err(".elibz 器件库不能混用外部封装或其他来源".into());
    }
    let path = Path::new(text(p, "symbol_path")?);
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("elibz"))
        || !path.symlink_metadata().is_ok_and(|m| m.is_file())
    {
        return Err("请选择普通的 .elibz 器件库文件".into());
    }
    let source = path
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.chars().any(char::is_control))
        .ok_or("库文件名无效")?;
    let mut raw = Vec::new();
    File::open(path)
        .and_then(|f| f.take(MAX_FILE + 1).read_to_end(&mut raw))
        .map_err(invalid)?;
    if raw.len() as u64 > MAX_FILE {
        return Err(".elibz 文件不能超过 32 MiB".into());
    }
    let mut zip = open(&raw)?;
    let index = Index::scan(&mut zip, &raw)?;
    let mut list = choices(&mut zip, &index)?;
    let selected = if p.get("symbol_name").is_some() {
        let key = text(p, "symbol_name")?;
        list.into_iter()
            .find(|item| item.name == key)
            .ok_or_else(|| format!(".elibz 中找不到器件 {key}"))?
    } else if list.len() == 1 {
        list.remove(0)
    } else {
        return Ok(Loaded::Names(
            list.into_iter().map(|item| item.name).collect(),
        ));
    };
    let symbol = read(&mut zip, selected.symbol, MAX_FILE)?;
    let footprint = read(&mut zip, selected.land, MAX_FILE)?;
    let hash = digest(&raw);
    let meta = |i: usize, data: &str| {
        let mut info = json!({"source_file":source,"source_sha256":hash,
            "member_path":zip.name_for_index(i),"member_sha256":digest(data.as_bytes()),
            "provenance":"EasyEDA Pro V2 .elibz"});
        if let Some(id) = &selected.id {
            info["device_id"] = json!(id);
        }
        info
    };
    let mut params = p.clone();
    let fields = params.as_object_mut().ok_or("需要器件来源对象")?;
    fields.remove("symbol_name");
    fields.remove("symbol_path");
    if let Some(title) = selected.title {
        fields.entry("name").or_insert(Value::String(title));
    }
    let mut loaded = easyeda::load_text(
        &params,
        &symbol,
        &footprint,
        meta(selected.symbol, &symbol),
        meta(selected.land, &footprint),
    )?;
    if let Loaded::Part(part) = &mut loaded {
        part.notes.push(if selected.id.is_some() {
            "按 .elibz 的 device.json 关联符号与封装，请复核器件及引脚映射。".into()
        } else {
            "归档缺少 device.json，仅依据唯一一对符号与封装组合，请先核对型号和映射。".into()
        });
    }
    Ok(loaded)
}

#[cfg(test)]
mod tests;
