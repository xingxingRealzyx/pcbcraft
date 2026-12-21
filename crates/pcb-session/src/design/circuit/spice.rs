//! Resolve ordered pins against the installed library and an explicitly
//! configured, local craft.models/1 index. Never take paths from a document.
use super::{Digest, Result, Sha256, Value};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

const INDEX_FORMAT: &str = "craft.models/1";
const MODEL_FORMAT: &str = "craft.model/1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    format: String,
    revision: u64,
    library_revision: u64,
    library_sha256: String,
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    part_id: String,
    kind: String,
    sha256: String,
    review: Review,
}

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "lowercase", deny_unknown_fields)]
enum Review {
    Candidate,
    Reviewed { reviewer: String, evidence: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Descriptor {
    format: String,
    part_id: String,
    mpn: String,
    part_revision: String,
    symbol_sha256: String,
    land_sha256: String,
    basis: String,
    source: String,
    license: String,
    data: Data,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    kind: String,
    entry_point: String,
    file_sha256: String,
    ports: Vec<Port>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Port {
    name: String,
    pub symbol_pin: String,
}

#[derive(Serialize)]
pub(super) struct Model {
    pub entry_point: String,
    source: String,
    basis: String,
    license: String,
    sha256: String,
    file_sha256: String,
    index_sha256: String,
    index_revision: u64,
    reviewer: String,
    evidence: String,
    pub ports: Vec<Port>,
    #[serde(skip)]
    pub definition: String,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn valid_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn read(root: &Path, name: &str) -> Result<Vec<u8>> {
    const LIMIT: u64 = 2 * 1024 * 1024;
    let path = root.join(name);
    let error = |e: std::io::Error| format!("无法读取模型库 {name} · {e}");
    if path.canonicalize().map_err(error)? != path || !path.is_file() {
        return Err(format!("模型库拒绝链接或非文件路径 · {name}"));
    }
    let mut data = vec![];
    fs::File::open(path)
        .map_err(error)?
        .take(LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(error)?;
    if data.len() as u64 > LIMIT {
        return Err(format!("模型文件超过 2 MiB · {name}"));
    }
    Ok(data)
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_+-.".contains(&b))
}

// Exactly one isolated subcircuit. Its external pins must match the reviewed
// declaration in order. CircuitCraft validates every interior statement.
fn validate_body(data: &Data, body: &str) -> Result<()> {
    let bad = "SPICE 文件须为独立 .subckt，入口、引脚顺序与模型声明一致";
    let mut lines = body
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('*'));
    let mut header = lines.next().ok_or(bad)?.split_whitespace();
    let token = |s: Option<&str>, target: &str| s.is_some_and(|v| v.eq_ignore_ascii_case(target));
    if !identifier(&data.entry_point)
        || data.ports.len() < 2
        || !token(header.next(), ".subckt")
        || !token(header.next(), &data.entry_point)
        || !data
            .ports
            .iter()
            .all(|p| identifier(&p.name) && token(header.next(), &p.name))
        || header.next().is_some()
    {
        return Err(bad.into());
    }
    let mut end = lines.next_back().ok_or(bad)?.split_whitespace();
    if !token(end.next(), ".ends")
        || end
            .next()
            .is_some_and(|v| !v.eq_ignore_ascii_case(&data.entry_point))
        || end.next().is_some()
    {
        return Err(bad.into());
    }
    for s in lines {
        let prefix = s.split_whitespace().next().unwrap_or("");
        if !matches!(
            prefix.as_bytes()[0].to_ascii_lowercase(),
            b'r' | b'c' | b'l' | b'e' | b'm' | b'q' | b'a' | b'd'
        ) && !prefix.eq_ignore_ascii_case(".model")
        {
            return Err(format!(
                "不允许在器件模型中加入指令、外部激励或其他子电路 · {prefix}"
            ));
        }
    }
    Ok(())
}

pub(super) struct Library {
    root: PathBuf,
    index: Index,
    sha256: String,
    loaded: BTreeMap<String, Arc<Model>>,
    size: usize,
}

impl Library {
    pub fn open(audit: &Value) -> Result<Option<Self>> {
        let Some(path) = env::var_os("PCBCRAFT_SPICE_LIBRARY") else {
            return Ok(None);
        };
        let path = PathBuf::from(path);
        if !path.is_absolute() {
            return Err("PCBCRAFT_SPICE_LIBRARY 须为本机绝对路径".into());
        }
        let root = path
            .canonicalize()
            .map_err(|e| format!("无法打开本机模型库 · {e}"))?;
        let raw = read(&root, "models/manifest.json")?;
        let index: Index =
            serde_json::from_slice(&raw).map_err(|e| format!("无法解析模型库索引 · {e}"))?;
        let release: Value = serde_json::from_slice(&read(&root, "release/manifest.json")?)
            .map_err(|e| format!("器件库发布信息无效 · {e}"))?;
        if release["format"] != "pcbcraft.library-release/1"
            || release["file"] != "PCBCraft.IntLib"
            || release["sha256"] != index.library_sha256
            || release["revision"] != index.library_revision
            || index.format != INDEX_FORMAT
            || index.revision == 0
            || index.library_revision == 0
            || !valid_hash(&index.library_sha256)
            || audit["library"]["sha256"] != index.library_sha256
            || audit["library_revision"]
                .as_u64()
                .is_some_and(|r| r != index.library_revision)
        {
            return Err("模型库索引与当前自有器件库发布版本或 SHA-256 不一致".into());
        }
        let mut seen = BTreeSet::new();
        if index
            .entries
            .iter()
            .any(|e| !seen.insert((&e.part_id, &e.kind)) || !valid_hash(&e.sha256))
        {
            return Err("模型库索引包含重复记录或无效摘要".into());
        }
        Ok(Some(Self {
            root,
            index,
            sha256: digest(&raw),
            loaded: BTreeMap::new(),
            size: 0,
        }))
    }

    pub fn resolve(&mut self, manifest: &Value) -> Result<Option<Arc<Model>>> {
        let id = manifest["id"].as_str().ok_or("缺少器件编号")?;
        if let Some(model) = self.loaded.get(id) {
            return Ok(Some(Arc::clone(model)));
        }
        let Some(entry) = self
            .index
            .entries
            .iter()
            .find(|e| e.part_id == id && e.kind == "spice")
        else {
            return Ok(None);
        };
        let Review::Reviewed { reviewer, evidence } = &entry.review else {
            return Err(format!("{id} 的 SPICE 模型尚未复核"));
        };
        if reviewer.trim().is_empty()
            || evidence.trim().is_empty()
            || id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err("模型缺少复核依据或器件编号无效".into());
        }
        let bytes = read(&self.root, &format!("models/{id}/spice.json"))?;
        if digest(&bytes) != entry.sha256 {
            return Err(format!("{id} 模型记录 SHA-256 不符"));
        }
        let d: Descriptor =
            serde_json::from_slice(&bytes).map_err(|e| format!("{id} 模型声明无效 · {e}"))?;
        if d.format != MODEL_FORMAT
            || d.part_id != id
            || d.data.kind != "spice"
            || !matches!(d.basis.as_str(), "vendor" | "measured" | "estimated")
            || [d.source.as_str(), &d.license, &d.mpn, &d.part_revision]
                .iter()
                .any(|s| s.trim().is_empty())
            || manifest["part"]["origin"]["mpn"] != d.mpn
            || manifest["revision"] != d.part_revision
            || manifest["facets"]["symbol"]["source"]["sha256"] != d.symbol_sha256
            || manifest["facets"]["land"]["source"]["sha256"] != d.land_sha256
            || !valid_hash(&d.data.file_sha256)
        {
            return Err(format!("{id} 模型与自有库料号、修订、符号、封装或来源不符"));
        }
        let raw = read(&self.root, &format!("spice/{}.cir", d.data.file_sha256))?;
        self.size += raw.len() + bytes.len();
        if self.size > 2 * 1024 * 1024 {
            return Err("所选器件模型合计超过 2 MiB".into());
        }
        if digest(&raw) != d.data.file_sha256 {
            return Err(format!("{id} SPICE 文件 SHA-256 不符"));
        }
        let definition = String::from_utf8(raw).map_err(|_| "SPICE 文件不是 UTF-8")?;
        validate_body(&d.data, &definition)?;
        let model = Arc::new(Model {
            entry_point: d.data.entry_point,
            source: d.source,
            basis: d.basis,
            license: d.license,
            sha256: entry.sha256.clone(),
            file_sha256: d.data.file_sha256,
            index_sha256: self.sha256.clone(),
            index_revision: self.index.revision,
            reviewer: reviewer.clone(),
            evidence: evidence.clone(),
            ports: d.data.ports,
            definition,
        });
        self.loaded.insert(id.to_string(), Arc::clone(&model));
        Ok(Some(model))
    }
}

#[cfg(test)]
mod tests {
    use super::{Data, Port, validate_body};

    #[test]
    fn only_reviewed_entry_and_order_no_escape_to_top_level() {
        let d = Data {
            kind: "spice".into(),
            file_sha256: String::new(),
            entry_point: "st".into(),
            ports: ["D", "G", "S"]
                .iter()
                .enumerate()
                .map(|(i, s)| Port {
                    name: (*s).into(),
                    symbol_pin: (i + 1).to_string(),
                })
                .collect(),
        };
        let valid = "* stage\n.subckt ST d g s\nM1 d g s s ch\n.model ch nmos\n.ends ST\n";
        validate_body(&d, valid).unwrap();
        for bad in [
            "V1 d 0 5",
            "I1 0 d 1m",
            ".op",
            ".include bad",
            ".control",
            "X1 a b extra",
            ".end",
            ".ends\nV1 out 0 3\n.subckt ST d g s",
        ] {
            assert!(
                validate_body(&d, &valid.replace(".model ch nmos", bad)).is_err(),
                "{bad}"
            );
        }
        for bad in ["ST d s g", "ST d g", "ST d g s t", "foo d g s"] {
            assert!(validate_body(&d, &valid.replace("ST d g s", bad)).is_err());
        }
    }
}
