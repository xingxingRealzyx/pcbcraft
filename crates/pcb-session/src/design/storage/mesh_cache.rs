//! Disposable, content-addressed pour meshes outside project directories.
//! Removing the entire mesh-v1 directory only causes a cold rebuild.
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use sha2::{Digest, Sha256};
use std::env;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

const MAX_RAW: usize = 256 << 20;
const MAX_ENTRY: usize = 64 << 20;
const MAX_BYTES: u64 = 1 << 30;
const MAX_FILES: usize = 1024;

fn root() -> Option<PathBuf> {
    let absolute = |name: &str| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base = if cfg!(target_os = "macos") {
        absolute("HOME")?.join("Library/Caches")
    } else if cfg!(windows) {
        absolute("LOCALAPPDATA")?.join("Cache")
    } else {
        absolute("XDG_CACHE_HOME").or_else(|| absolute("HOME").map(|p| p.join(".cache")))?
    };
    Some(base.join("PCBCraft/mesh-v1"))
}

fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

fn load(dir: &Path, key: &str) -> Option<Vec<u8>> {
    if !valid_key(key) || !dir.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let path = dir.join(key);
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_ENTRY as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take((MAX_ENTRY + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_ENTRY {
        return None;
    }
    // The prefix is only an allocation hint. Require one complete zlib stream,
    // the exact declared length, and the caller's independent content digest.
    let (prefix, compressed) = bytes.split_at_checked(4)?;
    let length = u32::from_le_bytes(prefix.try_into().ok()?) as usize;
    if length > MAX_RAW {
        return None;
    }
    let mut raw = Vec::new();
    raw.try_reserve_exact(length + 1).ok()?;
    let mut decoder = Decompress::new(true);
    let status = decoder
        .decompress_vec(compressed, &mut raw, FlushDecompress::Finish)
        .ok()?;
    (status == Status::StreamEnd
        && decoder.total_in() == compressed.len() as u64
        && raw.len() == length
        && format!("{:x}", Sha256::digest(&raw)) == key)
        .then_some(raw)
}

fn prune(dir: &Path, limit: u64, count: usize) -> Option<()> {
    let mut entries = Vec::new();
    let mut total = 0u64;
    for file in fs::read_dir(dir).ok()?.flatten() {
        if !file.file_name().to_str().is_some_and(valid_key) {
            continue;
        }
        let Ok(meta) = file.metadata() else { continue };
        if meta.is_file() {
            total = total.saturating_add(meta.len());
            entries.push((meta.modified().ok(), file.path(), meta.len()));
        }
    }
    if total > limit || entries.len() > count {
        entries.sort_unstable();
        let mut remaining = entries.len();
        for (_, path, size) in entries {
            if total <= limit && remaining <= count {
                break;
            }
            if fs::remove_file(path).is_ok() {
                remaining -= 1;
                total -= size;
            }
        }
    }
    Some(())
}

fn store(dir: &Path, key: &str, bytes: &[u8]) -> Option<()> {
    if bytes.len() > MAX_RAW || !valid_key(key) || format!("{:x}", Sha256::digest(bytes)) != key {
        return None;
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(dir).ok()?;
    if !dir.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let mut buf = Vec::new();
    buf.try_reserve_exact(MAX_ENTRY.min(bytes.len() + bytes.len() / 100 + 128))
        .ok()?;
    buf.extend_from_slice(&u32::try_from(bytes.len()).ok()?.to_le_bytes());
    let mut encoder = Compress::new(Compression::fast(), true);
    if encoder
        .compress_vec(bytes, &mut buf, FlushCompress::Finish)
        .ok()?
        != Status::StreamEnd
        || buf.len() > MAX_ENTRY
    {
        return None;
    }
    // Publish atomically so concurrent opens never observe an in-progress mesh.
    let mut temp = NamedTempFile::new_in(dir).ok()?;
    temp.write_all(&buf).ok()?;
    temp.persist(dir.join(key)).ok()?;
    prune(dir, MAX_BYTES, MAX_FILES)
}

pub(super) fn get(key: &str) -> Option<Vec<u8>> {
    load(&root()?, key)
}

pub(super) fn put(key: &str, bytes: &[u8]) {
    if let Some(dir) = root() {
        let _ = store(&dir, key, bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(b: &[u8]) -> String {
        format!("{:x}", Sha256::digest(b))
    }

    #[test]
    fn cold_warm_corrupt_and_deleted_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("cache");
        let blob = b"compact mesh \x00\xff";
        let hash = key(blob);
        let path = dir.join(&hash);
        assert!(load(&dir, &hash).is_none());
        store(&dir, &hash, blob).unwrap();
        assert_eq!(load(&dir, &hash).unwrap(), blob);
        let original = fs::read(&path).unwrap();
        let other = key(b"another mesh");
        fs::write(dir.join(&other), &original).unwrap();
        assert!(load(&dir, &other).is_none());
        assert!(store(&dir, &other, blob).is_none());
        for broken in [
            original[..original.len() - 1].to_vec(),
            [original.as_slice(), b"x"].concat(),
            u32::MAX.to_le_bytes().to_vec(),
            vec![1, 2],
        ] {
            fs::write(&path, broken).unwrap();
            assert!(load(&dir, &hash).is_none());
        }
        store(&dir, &hash, blob).unwrap();
        assert_eq!(load(&dir, &hash).unwrap(), blob);
        fs::remove_dir_all(&dir).unwrap();
        assert!(load(&dir, &hash).is_none());
        assert!(!dir.exists());
    }

    #[test]
    fn capped_pruning_ignores_unrelated_files_and_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        fs::write(dir.join("keep"), b"x").unwrap();
        for raw in [b"one", b"two", b"tri"] {
            store(dir, &key(raw), raw).unwrap();
        }
        assert!(load(dir, "../keep").is_none());
        assert!(store(dir, "../keep", b"x").is_none());
        prune(dir, MAX_BYTES, 1).unwrap();
        assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
        prune(dir, 0, 1).unwrap();
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
        assert_eq!(fs::read(dir.join("keep")).unwrap(), b"x");
    }
}
