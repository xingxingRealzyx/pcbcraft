//! The suite carries one read-only release beside its applications. The
//! executable pins its identity. A project cannot supply or change this path.
use super::{
    Deserialize, Fallible, Manifest, Path, Value, fs, indexed, io, json, managed, valid_hash,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pin {
    commit: String,
    pub(super) manifest: Manifest,
    applications_sha256: Option<String>,
}

impl Pin {
    pub(super) fn parse(s: &str) -> Fallible<Self> {
        let pin: Self = serde_json::from_str(s).map_err(io)?;
        pin.manifest.owner_hash()?;
        if !valid_hash(&pin.commit, 40)
            || pin
                .applications_sha256
                .as_deref()
                .is_some_and(|s| !valid_hash(s, 64))
        {
            return Err("套件器件库锁定信息无效".into());
        }
        Ok(pin)
    }

    pub(super) fn library(&self, exe: &Path) -> Fallible<Value> {
        // products/PCBCraft/PCBCraft.app/Contents/MacOS/{pcb-app,pcb}
        let products = exe.ancestors().nth(5).ok_or("无法定位套件资源")?;
        let root = products.join("PCBCraft-Library/release");
        let mut lib = load(&root, Some(&self.manifest))?;
        lib["commit"] = json!(self.commit);
        lib["applications_sha256"] = json!(self.applications_sha256);
        Ok(lib)
    }
}

pub(super) fn read(root: &Path, name: &str) -> Fallible<Vec<u8>> {
    let path = root.join(name);
    if managed::regular(&path)?.is_none_or(|m| m.len() > indexed::MAX_BYTES)
        || path.canonicalize().map_err(io)? != path
    {
        return Err(format!("分件库文件缺失、超限或路径无效 {name}"));
    }
    fs::read(path).map_err(io)
}

pub(super) fn applications(lib: &Value, root: &Path) -> Fallible<Value> {
    let Some(hash) = lib["applications_sha256"].as_str() else {
        if managed::regular(&root.join("applications.json"))?.is_some() {
            #[cfg(feature = "library-sandbox")]
            if lib["managed_by"] == "local" {
                return super::application_index(lib, &read(root, "applications.json")?);
            }
            return Err("套件未锁定当前应用清单".into());
        }
        return Ok(json!({"items":[]}));
    };
    let bytes = read(root, "applications.json")?;
    if managed::sha(&bytes) != hash {
        return Err("应用清单与套件摘要不符".into());
    }
    super::application_index(lib, &bytes)
}

// SPICE and isolated integration tests share the Owner release validator.
// Loading a model index does not select a library or install any content.
pub(in crate::design::parts) fn catalog(root: &Path) -> Fallible<Value> {
    load(root, None)
}

fn load(root: &Path, expected: Option<&Manifest>) -> Fallible<Value> {
    let manifest: Manifest = serde_json::from_slice(&read(root, "manifest.json")?).map_err(io)?;
    if expected.is_some_and(|pin| pin != &manifest) {
        return Err("器件库与套件锁定的版本不符".into());
    }
    manifest.check_checksum(&read(root, "catalog.sha256")?)?;
    let mut lib = manifest.parse_index(&read(root, super::OWNER_RELEASE)?, root)?;
    lib["release_revision"] = json!(manifest.revision);
    lib["release_directory"] = json!(true);
    Ok(lib)
}
