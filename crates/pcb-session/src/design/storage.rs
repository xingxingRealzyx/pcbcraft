//! Versioned document envelope and conflict-aware persistence.
mod mesh_cache;
mod project;
pub use project::{ProjectLinks, write_project_document};

use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DesignFile {
    pub format: String,
    pub version: u32,
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub revision: u64,
    pub data: Value,
    #[serde(default, flatten)]
    pub extra: Map<String, Value>,
}

impl DesignFile {
    pub(super) fn new(kind: &str, name: String, data: Value) -> Self {
        Self {
            format: "pcbcraft.design".into(),
            version: 1,
            kind: kind.into(),
            name,
            data,
            revision: 0,
            extra: Map::new(),
        }
    }

    pub(super) fn check(&self) -> Result<(), String> {
        if self.format != "pcbcraft.design" || self.version != 1 {
            return Err("无法识别此 PCBCraft 文档的格式或版本".into());
        }
        super::extension(&self.kind)?;
        if self.name.trim().is_empty() {
            return Err("缺少文档名称".into());
        }
        super::geometry::check_storage(&self.kind, &self.data)
    }
}

pub(super) fn read_with_bytes(path: &Path) -> Result<(DesignFile, Vec<u8>), String> {
    let bytes = fs::read(path).map_err(|err| format!("读取 {} 失败：{err}", path.display()))?;
    let mut file: DesignFile = serde_json::from_slice(&bytes)
        .map_err(|err| format!("{} 不是 PCBCraft 原生 JSON 文档：{err}", path.display()))?;
    project::hydrate(path, &mut file)?;
    file.check()?;
    Ok((file, bytes))
}

pub fn read_design(path: &Path) -> Result<DesignFile, String> {
    read_with_bytes(path).map(|(file, _)| file)
}

/// Canonicalizing the parent also detects aliases of a not-yet-created file.
pub(super) fn resolved(path: &Path) -> Result<PathBuf, String> {
    if path.try_exists().map_err(|e| e.to_string())? {
        return path.canonicalize().map_err(|e| e.to_string());
    }
    if path.symlink_metadata().is_ok() {
        return Err("目标是失效的符号链接".into());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(parent
        .canonicalize()
        .map_err(|e| format!("目录 {} 无法访问：{e}", parent.display()))?
        .join(path.file_name().ok_or("缺少文件名")?))
}

fn output_lock(path: &Path) -> Result<File, String> {
    let dir = std::env::temp_dir().join("pcbcraft-design-locks");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(format!("{digest:x}.lock")))
        .map_err(|e| e.to_string())?;
    FileExt::lock_exclusive(&lock).map_err(|e| e.to_string())?;
    Ok(lock)
}

/// Under a per-path advisory lock, replace precisely the snapshot the caller read.
/// A new destination uses atomic no-clobber publication. Staging beside the target
/// avoids cross-filesystem renames and leaves the prior document intact on error.
pub(super) fn persist(
    path: &Path,
    file: &DesignFile,
    expected: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    persist_as(path, file, expected, true)
}

pub(super) fn persist_as(
    path: &Path,
    file: &DesignFile,
    expected: Option<&[u8]>,
    same_path: bool,
) -> Result<Vec<u8>, String> {
    file.check()?;
    let bytes = match expected.filter(|_| same_path) {
        Some(previous) => project::resave(path, file, previous)?,
        None => standalone(file)?,
    };
    persist_bytes(path, &bytes, expected)?;
    Ok(bytes)
}

fn standalone(file: &DesignFile) -> Result<Vec<u8>, String> {
    let mut bytes = serde_json::to_vec_pretty(file).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(super) fn persist_bytes(
    path: &Path,
    bytes: &[u8],
    expected: Option<&[u8]>,
) -> Result<(), String> {
    let path = resolved(path)?;
    let parent = path.parent().ok_or("目标没有父目录")?;
    let _guard = output_lock(&path)?;
    let mut staged = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    staged.write_all(bytes).map_err(|e| e.to_string())?;
    if let Some(previous) = expected {
        let actual = fs::read(&path)
            .map_err(|e| format!("保存冲突：无法读取原文件 {}：{e}", path.display()))?;
        if actual != previous {
            return Err(format!("保存冲突：{} 已在其他会话中更改", path.display()));
        }
        // A replacement should retain the existing file's access permissions.
        let permissions = fs::metadata(&path)
            .map_err(|e| e.to_string())?
            .permissions();
        if permissions.readonly() {
            return Err(format!("文件为只读：{}", path.display()));
        }
        staged
            .as_file()
            .set_permissions(permissions)
            .map_err(|e| e.to_string())?;
        staged.as_file().sync_all().map_err(|e| e.to_string())?;
        staged
            .persist(&path)
            .map_err(|e| format!("保存失败：{e}"))?;
    } else {
        staged.as_file().sync_all().map_err(|e| e.to_string())?;
        staged
            .persist_noclobber(&path)
            .map_err(|e| format!("无法创建 {}：{e}", path.display()))?;
    }
    Ok(())
}

pub fn write_design(
    path: &Path,
    kind: &str,
    name: &str,
    data: &Value,
    expected: Option<&[u8]>,
) -> Result<(), String> {
    let file = DesignFile::new(kind, name.into(), data.clone());
    persist(path, &file, expected).map(|_| ())
}

pub fn write_new_document(path: &Path, kind: &str, name: &str, data: &Value) -> Result<(), String> {
    write_design(path, kind, name, data, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::DesignSession;
    use serde_json::json;

    #[test]
    fn ambiguous_ids_still_allow_inspection_of_existing_artwork() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Duplicate.kicad_pcb");
        let line = "(segment (start 0 0) (end 2 0) (width 0.2) (layer \"F.Cu\") (uuid 00000000-0000-0000-0000-000000000011))";
        fs::write(
            &path,
            format!("(kicad_pcb (version 20240108) (layers (0 \"F.Cu\" signal)) {line} {line})"),
        )
        .unwrap();
        let mut session = DesignSession::default();
        session
            .request("document.open", json!({"path":path}))
            .unwrap();
        let doc = session.request("document.get", json!({})).unwrap();
        assert_eq!(doc["read_only"], true);
        assert!(
            doc["data"]["read_only_reason"]
                .as_str()
                .unwrap()
                .contains("重复")
        );
        assert_eq!(doc["data"]["objects"].as_array().unwrap().len(), 2);
        assert!(session.request("document.save", json!({})).is_err());
    }

    #[test]
    fn board_save_as_preserves_unsaved_source_and_history_after_external_replacement() {
        const TRACK: &str = "00000000-0000-0000-0000-000000000011";
        let src = format!(
            r#"(kicad_pcb (version 20240108) (generator pcbnew)
  (general (thickness 1.602)) (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (segment (start 1 2) (end 3 4) (width 0.25) (layer "F.Cu") (uuid {TRACK})))"#
        );
        let temp = tempfile::tempdir().unwrap();
        let board = temp.path().join("Board.kicad_pcb");
        let dest = temp.path().join("Variant.kicad_pcb");
        fs::write(&board, &src).unwrap();

        let mut session = DesignSession::default();
        let open = json!({"path":board});
        session.request("document.open", open.clone()).unwrap();
        assert!(!session.has_unsaved());
        let update = json!({"id":TRACK,"changes":{"width":500_000}});
        session.request("object.update", update).unwrap();
        fs::write(&board, src.replace("0.25", "0.75")).unwrap();
        // Reactivating a dirty tab must keep the user's edits available to Save As.
        session.request("document.open", open.clone()).unwrap();
        assert!(session.request("document.save", json!({})).is_err());
        assert!(
            session
                .request(
                    "document.save_as",
                    json!({"path":dest.with_extension("PcbDoc")})
                )
                .is_err()
        );
        session
            .request("document.save_as", json!({"path":dest.with_extension("")}))
            .unwrap();
        let saved = session.request("document.get", json!({})).unwrap();
        assert_eq!(saved["data"]["objects"][0]["width"], 500_000);
        assert_eq!(
            saved["data"]["source_path"],
            json!(dest.canonicalize().unwrap())
        );
        assert_eq!(saved["dirty"], false);
        assert_eq!(
            fs::read_to_string(&board).unwrap(),
            src.replace("0.25", "0.75")
        );
        assert!(
            fs::read_to_string(&dest)
                .unwrap()
                .contains("(general (thickness 1.602))")
        );

        session.request("document.undo", json!({})).unwrap();
        let undone = session.request("document.get", json!({})).unwrap();
        assert_eq!(undone["dirty"], true);
        assert_eq!(undone["data"]["source_path"], saved["data"]["source_path"]);
        assert_eq!(undone["data"]["objects"][0]["width"], 250_000);
        session.request("document.redo", json!({})).unwrap();
        assert!(!session.has_unsaved());
        let mut fresh = DesignSession::default();
        fresh
            .request("document.open", json!({"path":dest}))
            .unwrap();
        assert_eq!(
            fresh.request("document.get", json!({})).unwrap()["data"],
            saved["data"]
        );

        // A clean tab picks up an external change, invalidating stale agent revisions.
        fs::write(&dest, &src).unwrap();
        session
            .request("document.open", json!({"path":dest}))
            .unwrap();
        let reloaded = session.request("document.get", json!({})).unwrap();
        assert_eq!(reloaded["id"], saved["id"]);
        assert_eq!(reloaded["data"]["objects"][0]["width"], 250_000);
        assert!(reloaded["revision"].as_u64().unwrap() > saved["revision"].as_u64().unwrap());
        assert!(!session.has_unsaved());
    }
}
