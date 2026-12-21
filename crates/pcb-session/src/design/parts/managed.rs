//! One explicitly selected native `IntLib` per library home. Store the validated
//! bytes once and atomically switch a pointer, so a reader sees either complete
//! revision even while another process installs a replacement.
use crate::design::{storage, text};
use crate::library::{Fallible, request};
use fs2::FileExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tempfile::NamedTempFile;

pub(super) fn home() -> Fallible<PathBuf> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(key)
        .filter(|p| !p.is_empty())
        .map(|p| PathBuf::from(p).join(".pcbcraft"))
        .ok_or_else(|| "未找到当前用户的主目录".into())
}

pub(super) fn disk(error: impl std::fmt::Display) -> String {
    format!("访问本机器件库失败：{error}")
}

pub(super) fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

// Only accept regular files inside the managed directory. A dangling symlink
// or invalid pointer is corruption, never the absence of an installation.
pub(super) fn regular(path: &Path) -> Fallible<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => Ok(Some(meta)),
        Ok(_) => Err(format!("需要普通器件库文件 {}", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(disk(e)),
    }
}

pub(super) fn directory(dir: &Path) -> Fallible<bool> {
    match dir.symlink_metadata() {
        Ok(meta) if meta.is_dir() => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if meta.permissions().mode() & 0o077 != 0 {
                    return Err(format!("器件库目录必须仅限当前用户访问 {}", dir.display()));
                }
            }
            Ok(true)
        }
        Ok(_) => Err(format!("器件库目录无效 {}", dir.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(disk(e)),
    }
}

pub(super) fn validation(data: &Value) -> Fallible<Value> {
    let index = request("library.validate", &json!({}), "intlib", data, None)?.value;
    if index["can_compile"] != true {
        return Err(format!("IntLib 校验失败：{}", index["diagnostics"]));
    }
    // library.validate has run bundle_report for every component and collected
    // its diagnostics. Apply the stricter native policy to those same results.
    super::native::check_diagnostics(&index)?;
    let mut ids = BTreeSet::new();
    for bundle in super::rows(data, "bundles") {
        let id = text(&bundle["manifest"], "id")?;
        if !ids.insert(id) {
            return Err(format!("IntLib 器件 ID 重复：{id}"));
        }
        super::native::validate_after_report(bundle, id)?;
    }
    Ok(index["diagnostics"].clone())
}

struct Snapshot {
    library_id: String,
    digest: String,
    data: Value,
    bytes: Vec<u8>,
    diagnostics: Value,
}

impl Snapshot {
    fn read(path: &Path, fallback: &str) -> Fallible<Self> {
        let (file, bytes) = storage::read_with_bytes(path)?;
        Self::from_file(file, bytes, fallback)
    }
    fn from_file(file: storage::DesignFile, bytes: Vec<u8>, fallback: &str) -> Fallible<Self> {
        if file.kind != "intlib" {
            return Err("只能启用 PCBCraft 原生 IntLib 集成器件库".into());
        }
        let diagnostics = validation(&file.data)?;
        let id = file.data["project"]["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(fallback);
        if id.trim().is_empty() || id.chars().any(char::is_control) {
            return Err("IntLib 库名无效".into());
        }
        Ok(Self {
            library_id: id.to_owned(),
            digest: sha(&bytes),
            data: file.data,
            bytes,
            diagnostics,
        })
    }

    fn metadata(&self) -> Value {
        json!({"library_id":self.library_id,"revision":&self.digest[..12],"sha256":self.digest})
    }

    fn into_library(mut self) -> Fallible<Value> {
        let mut output = self.metadata();
        output["data_sha256"] = json!(sha(&serde_json::to_vec(&self.data).map_err(disk)?));
        output["bundles"] = self.data["bundles"].take();
        Ok(output)
    }
}

// Apply the same document, pin map, origin and geometry checks to compiled-in
// bytes as to any installed IntLib. Never write a fallback into a user's cache.
pub(super) fn embedded(bytes: &[u8], expected: &str) -> Fallible<Value> {
    if sha(bytes) != expected {
        return Err("内嵌器件库与发布摘要不符".into());
    }
    let file: storage::DesignFile = serde_json::from_slice(bytes).map_err(disk)?;
    file.check()?;
    Snapshot::from_file(file, bytes.to_vec(), "")?.into_library()
}

// Keep only the last verified library. Cache no desktop/session metadata or
// local supplements. A hit still requires the exact pointer, a read-only
// regular snapshot and verification of its entire content against the SHA.
struct CachedLibrary {
    metadata: Value,
    library: Arc<Value>,
}
static LAST: Mutex<Option<CachedLibrary>> = Mutex::new(None);

pub(super) fn load_from(home: &Path) -> Fallible<Option<Value>> {
    let dir = home.join("managed");
    let pointer = dir.join("current.json");
    if !directory(&dir)? || regular(&pointer)?.is_none() {
        return Ok(None);
    }
    let meta: Value = serde_json::from_slice(&fs::read(&pointer).map_err(disk)?).map_err(disk)?;
    let digest = text(&meta, "sha256")?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("本机库指纹无效".into());
    }
    let path = dir.join(format!("{digest}.IntLib"));
    if !regular(&path)?.is_some_and(|m| m.permissions().readonly()) {
        return Err("本机器件库快照丢失或只读保护失效".into());
    }
    let hit = LAST
        .lock()
        .map_err(disk)?
        .as_ref()
        .filter(|cached| cached.metadata == meta)
        .map(|cached| Arc::clone(&cached.library));
    if let Some(library) = hit {
        if sha(&fs::read(path).map_err(disk)?) != digest {
            return Err("本机库快照已更改，SHA-256 不一致".into());
        }
        return Ok(Some((*library).clone()));
    }
    let library = Snapshot::read(&path, text(&meta, "library_id")?)?;
    if library.metadata() != meta {
        return Err("本机库快照已更改，SHA-256 或库标识不一致".into());
    }
    let library = library.into_library()?;
    let cached = CachedLibrary {
        metadata: meta,
        library: Arc::new(library.clone()),
    };
    *LAST.lock().map_err(disk)? = Some(cached);
    Ok(Some(library))
}

pub(super) fn writer_lock(dir: &Path) -> Fallible<File> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(dir).map_err(disk)?;
    if !directory(dir)? {
        return Err("本机库目录丢失".into());
    }
    let path = dir.join("install.lock");
    regular(&path)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(disk)?;
    FileExt::lock_exclusive(&file).map_err(disk)?;
    Ok(file)
}

fn publish(dir: &Path, library: &Snapshot) -> Fallible<()> {
    let path = dir.join(format!("{}.IntLib", library.digest));
    if let Some(meta) = regular(&path)? {
        if !meta.permissions().readonly() || fs::read(&path).map_err(disk)? != library.bytes {
            return Err("已有同名快照已被更改，拒绝替换".into());
        }
    } else {
        let mut tmp = NamedTempFile::new_in(dir).map_err(disk)?;
        tmp.write_all(&library.bytes).map_err(disk)?;
        let mut mode = tmp.as_file().metadata().map_err(disk)?.permissions();
        mode.set_readonly(true);
        tmp.as_file().set_permissions(mode).map_err(disk)?;
        tmp.as_file().sync_all().map_err(disk)?;
        tmp.persist_noclobber(&path).map_err(disk)?;
    }
    let mut next = NamedTempFile::new_in(dir).map_err(disk)?;
    serde_json::to_writer(&mut next, &library.metadata()).map_err(disk)?;
    next.as_file().sync_all().map_err(disk)?;
    next.persist(dir.join("current.json")).map_err(disk)?;
    Ok(())
}

pub(super) fn install_into(home: &Path, p: &Value) -> Fallible<Value> {
    let preview = p["preview"].as_bool().ok_or("请明确指定 preview")?;
    let path = Path::new(text(p, "path")?);
    if !path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("IntLib"))
        || !path.is_file()
    {
        return Err("请指定磁盘上的 .IntLib 文件".into());
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("库文件名无效")?;
    let library = Snapshot::read(path, stem)?;
    let dir = home.join("managed");
    let _guard = if preview {
        None
    } else {
        if text(p, "expected_sha256")? != library.digest {
            return Err("待启用的 IntLib 在预览后已变化，请重新预览".into());
        }
        text(p, "expected_current")?;
        Some(writer_lock(&dir)?)
    };
    let current = load_from(home)?.map_or_else(|| json!("none"), |c| c["sha256"].clone());
    if !preview {
        if p["expected_current"] != current {
            return Err("当前器件库已变化，请重新预览".into());
        }
        publish(&dir, &library)?;
    }
    let mut result = library.metadata();
    result["installed"] = json!(!preview);
    result["total"] = json!(super::rows(&library.data, "bundles").count());
    result["current_sha256"] = json!(current);
    result["diagnostics"] = library.diagnostics;
    Ok(result)
}

#[cfg(test)]
mod tests;
