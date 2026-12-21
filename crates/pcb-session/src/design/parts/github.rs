//! Synchronize only the owner's release from a single Git commit. Never execute
//! repository scripts, check out a worktree, or accept a URL from a document.
use super::{Fallible, Value, json, managed};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::Path, process::Command};

pub(super) const REPOSITORY: &str = "https://github.com/xingxingRealzyx/pcbcraft-library";
const RELEASE: &str = "PCBCraft.IntLib";

fn io(e: impl std::fmt::Display) -> String {
    format!("器件库同步失败 · {e}")
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    revision: u64,
    file: Option<String>,
    sha256: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Receipt {
    commit: String,
    manifest: Manifest,
}

fn valid_hash(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
impl Receipt {
    fn validate(&self) -> Fallible<()> {
        let m = &self.manifest;
        if m.format != "pcbcraft.library-release/1"
            || m.revision == 0
            || !valid_hash(&self.commit, 40)
            || !(matches!((&m.file, &m.sha256), (None, None))
                || m.file.as_deref() == Some(RELEASE)
                    && m.sha256.as_deref().is_some_and(|s| valid_hash(s, 64)))
        {
            return Err("器件库发布清单格式、版本或文件指纹无效".into());
        }
        Ok(())
    }
    fn library(&self, root: &Path) -> Fallible<Value> {
        self.validate()?;
        let mut lib = if let Some(digest) = &self.manifest.sha256 {
            let lib = managed::load_from(&root.join(digest))?
                .ok_or("已同步的器件库快照缺失，请重新同步")?;
            if &lib["sha256"] != digest {
                return Err("本地器件库与发布摘要不符".into());
            }
            lib
        } else {
            json!({"bundles":[]})
        };
        lib["commit"] = json!(self.commit);
        lib["release_revision"] = json!(self.manifest.revision);
        lib["repository"] = json!(REPOSITORY);
        Ok(lib)
    }
}

fn git(dir: &Path, args: &[&str]) -> Fallible<Vec<u8>> {
    let out = Command::new("git")
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "http.lowSpeedLimit=128",
            "-c",
            "http.lowSpeedTime=30",
        ])
        .args(args)
        .output()
        .map_err(io)?;
    if !out.status.success() {
        return Err(format!(
            "无法获取 {REPOSITORY} 的 main 发布清单或器件库，请检查 Git 登录、仓库读权限与网络。已缓存的发布版本保持不变。"
        ));
    }
    Ok(out.stdout)
}

fn fetch(root: &Path, old: Option<&Receipt>) -> Fallible<Receipt> {
    let temp = tempfile::tempdir().map_err(io)?;
    let dir = temp.path();
    git(dir, &["init", "--bare", "--quiet", "--template="])?;
    // Fetch only the commit and trees. Avoid downloading raw vendor files,
    // review material and alternative models from sources/ and candidates/.
    git(
        dir,
        &["config", "remote.origin.url", &format!("{REPOSITORY}.git")],
    )?;
    git(dir, &["config", "remote.origin.promisor", "true"])?;
    git(
        dir,
        &["config", "remote.origin.partialclonefilter", "blob:none"],
    )?;
    git(
        dir,
        &[
            "fetch",
            "--quiet",
            "--depth=1",
            "--no-tags",
            "--no-recurse-submodules",
            "--filter=blob:none",
            "origin",
            "refs/heads/main",
        ],
    )?;
    let commit = String::from_utf8(git(dir, &["rev-parse", "FETCH_HEAD"])?)
        .map_err(io)?
        .trim()
        .to_owned();
    let bytes = git(
        dir,
        &[
            "cat-file",
            "blob",
            &format!("{commit}:release/manifest.json"),
        ],
    )?;
    let receipt = Receipt {
        commit,
        manifest: serde_json::from_slice(&bytes).map_err(io)?,
    };
    apply(root, old, &receipt, || {
        git(
            dir,
            &[
                "cat-file",
                "blob",
                &format!("{}:release/{RELEASE}", receipt.commit),
            ],
        )
    })?;
    Ok(receipt)
}

fn apply(
    root: &Path,
    old: Option<&Receipt>,
    new: &Receipt,
    read: impl FnOnce() -> Fallible<Vec<u8>>,
) -> Fallible<()> {
    new.validate()?;
    let m = &new.manifest;
    if old.is_some_and(|o| {
        o.manifest.revision > m.revision || (o.manifest.revision == m.revision && o.manifest != *m)
    }) {
        return Err("拒绝降低版本或覆盖同版本的器件库发布，请递增清单 revision".into());
    }
    if let Some(sha) = &m.sha256 {
        let home = root.join(sha);
        if managed::load_from(&home)?.is_none() {
            let staging = tempfile::tempdir().map_err(io)?;
            let file = staging.path().join(RELEASE);
            fs::write(&file, read()?).map_err(io)?;
            managed::install_into(
                &home,
                &json!({"path":file,"preview":false,"expected_current":"none","expected_sha256":sha}),
            )?;
        }
    }
    new.library(root)?;
    let mut out = tempfile::NamedTempFile::new_in(root).map_err(io)?;
    out.write_all(&serde_json::to_vec(new).map_err(io)?)
        .map_err(io)?;
    out.as_file().sync_all().map_err(io)?;
    out.persist(root.join("release.json")).map_err(io)?;
    Ok(())
}

// Only a release build can pin a snapshot. Neither a board nor the runtime
// environment can select a library path or change the trusted digest.
fn bundled(root: &Path, resources: &Path, pin: &str) -> Fallible<Receipt> {
    let receipt: Receipt = serde_json::from_str(pin).map_err(io)?;
    receipt.validate()?;
    if receipt.manifest.sha256.is_none() {
        return Err("套件缺少正式器件库摘要".into());
    }
    apply(root, None, &receipt, || {
        fs::read(resources.join(RELEASE)).map_err(io)
    })?;
    Ok(receipt)
}

pub(super) fn current(home: &Path, sync: bool) -> Fallible<Value> {
    let root = home
        .join("github")
        .join("xingxingRealzyx")
        .join("pcbcraft-library");
    fs::create_dir_all(&root).map_err(io)?;
    let receipt = || -> Fallible<Option<Receipt>> {
        match fs::read(root.join("release.json")) {
            Ok(raw) => serde_json::from_slice(&raw).map(Some).map_err(io),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io(e)),
        }
    };
    if !sync && let Some(r) = receipt()? {
        return r.library(&root);
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(root.join("sync.lock"))
        .map_err(io)?;
    lock.lock_exclusive().map_err(io)?;
    let old = receipt()?;
    if !sync && let Some(r) = &old {
        return r.library(&root);
    }
    if !sync && let Some(pin) = option_env!("PCBCRAFT_SUITE_LIBRARY_RECEIPT") {
        let exe = std::env::current_exe().map_err(io)?;
        let contents = exe
            .parent()
            .and_then(Path::parent)
            .ok_or("无法定位套件资源")?;
        return bundled(&root, &contents.join("Resources"), pin)?.library(&root);
    }
    // A fresh source build has no managed library. Only an explicit parts.sync
    // request may contact the remote. Never report a fictitious signed release.
    if !sync {
        return Ok(json!({"repository": REPOSITORY, "bundles": []}));
    }
    fetch(&root, old.as_ref())?.library(&root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    fn release(version: u64, bytes: Option<&[u8]>) -> Receipt {
        Receipt {
            commit: "a".repeat(40),
            manifest: Manifest {
                format: "pcbcraft.library-release/1".into(),
                revision: version,
                file: bytes.map(|_| RELEASE.to_string()),
                sha256: bytes.map(|b| format!("{:x}", Sha256::digest(b))),
            },
        }
    }
    #[test]
    fn first_read_without_a_bundled_snapshot_stays_offline() {
        if option_env!("PCBCRAFT_SUITE_LIBRARY_RECEIPT").is_some() {
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let library = current(home.path(), false).unwrap();
        assert_eq!(library, json!({"repository": REPOSITORY, "bundles": []}));
        assert!(
            !home
                .path()
                .join("github/xingxingRealzyx/pcbcraft-library/release.json")
                .exists()
        );
    }

    #[test]
    fn offline_cache_and_atomic_update_reject_rollback_and_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let empty = release(1, None);
        apply(root, None, &empty, || panic!("empty release")).unwrap();
        assert_eq!(empty.library(root).unwrap()["bundles"], json!([]));
        let state = || fs::read(root.join("release.json")).unwrap();
        let before = state();
        let file = root.join("Part.IntLib");
        super::super::builder::build(&json!({"path":file,"library_id":"Demo","items":[{"part_id":"R","template_id":"R_0603"}]})).unwrap();
        let bytes = fs::read(file).unwrap();
        let mut next = release(2, Some(&bytes));
        assert!(apply(root, Some(&empty), &next, || Ok(b"broken".to_vec())).is_err());
        let mut other = bytes.clone();
        other.push(b' ');
        assert!(apply(root, Some(&empty), &next, || Ok(other)).is_err());
        assert_eq!(state(), before);
        apply(root, Some(&empty), &next, || Ok(bytes.clone())).unwrap();
        let after = state();
        assert_ne!(before, after);
        assert_eq!(
            next.library(root).unwrap()["bundles"][0]["manifest"]["id"],
            "R"
        );
        assert!(apply(root, Some(&next), &empty, || panic!()).is_err());
        assert!(apply(root, Some(&next), &release(2, None), || panic!()).is_err());
        assert_eq!(state(), after);
        next.commit = "b".repeat(40);
        apply(root, None, &next, || panic!("reuse cached library")).unwrap();
        assert_eq!(next.library(root).unwrap()["commit"], next.commit);
    }

    #[test]
    fn bundled_snapshot_requires_exact_bytes_and_uses_the_native_validator() {
        let root = tempfile::tempdir().unwrap();
        let resources = tempfile::tempdir().unwrap();
        let file = resources.path().join(RELEASE);
        super::super::builder::build(&json!({"path":file,"library_id":"Demo","items":[{"part_id":"R","template_id":"R_0603"}]})).unwrap();
        let pin = serde_json::to_string(&release(6, Some(&fs::read(&file).unwrap()))).unwrap();
        let invalid = tempfile::tempdir().unwrap();
        fs::write(invalid.path().join(RELEASE), b"other").unwrap();
        assert!(bundled(root.path(), invalid.path(), &pin).is_err());
        assert!(!root.path().join("release.json").exists());
        let receipt = bundled(root.path(), resources.path(), &pin).unwrap();
        assert_eq!(receipt.library(root.path()).unwrap()["release_revision"], 6);
    }

    #[test]
    fn only_fixed_release_names_and_complete_fingerprints_are_accepted() {
        let mut r = release(1, Some(b"x"));
        for name in ["../file", "Other.IntLib", "https://example.org/file"] {
            r.manifest.file = Some(name.to_owned());
            assert!(r.validate().is_err());
        }
        r.manifest.file = Some(RELEASE.into());
        for hash in [None, Some("a".repeat(63)), Some("X".repeat(64))] {
            r.manifest.sha256 = hash;
            assert!(r.validate().is_err());
        }
        assert!(release(0, None).validate().is_err());
    }
}
