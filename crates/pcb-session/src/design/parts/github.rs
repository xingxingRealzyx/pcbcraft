//! Synchronize a fixed release channel from a single Git commit. Never execute
//! repository scripts, check out a worktree, or accept a URL from a document.
use super::{Fallible, Value, json, managed};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

pub(super) const REPOSITORY: &str = "https://github.com/xingxingRealzyx/pcbcraft-library";
const RELEASE: &str = "PCBCraft.IntLib";

#[derive(Clone, Copy, PartialEq)]
enum Channel {
    Open,
    Owner,
}

impl Channel {
    fn url(self) -> &'static str {
        match self {
            Self::Owner => REPOSITORY,
            Self::Open => "https://github.com/xingxingRealzyx/pcbcraft",
        }
    }

    fn cache(self, home: &Path) -> PathBuf {
        home.join("github/xingxingRealzyx").join(match self {
            Self::Owner => "pcbcraft-library",
            // Keep existing OpenBasics receipts and rollback checks across the repository rename.
            Self::Open => "pcbcraft-public",
        })
    }

    fn directory(self) -> &'static str {
        match self {
            Self::Owner => "release",
            Self::Open => "library/open",
        }
    }
}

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
impl Manifest {
    fn validate(&self) -> Fallible<()> {
        let m = self;
        if m.format != "pcbcraft.library-release/1"
            || m.revision == 0
            || !(matches!((&m.file, &m.sha256), (None, None))
                || m.file.as_deref() == Some(RELEASE)
                    && m.sha256.as_deref().is_some_and(|s| valid_hash(s, 64)))
        {
            return Err("器件库发布清单格式、版本或文件指纹无效".into());
        }
        Ok(())
    }
    fn can_follow(&self, old: &Manifest) -> Fallible<()> {
        if old.revision > self.revision || (old.revision == self.revision && old != self) {
            return Err("拒绝降低版本或覆盖同版本的器件库发布，请递增清单 revision".into());
        }
        Ok(())
    }

    fn check_open(&self, updating: bool) -> Fallible<()> {
        if self.sha256.is_none() {
            return Err("基础器件库发布需要完整的 IntLib".into());
        }
        let (included, _) = embedded()?;
        // An installed release predating the binary stays in place until
        // explicit sync. Different digests for one version are never valid.
        if updating || self.revision == included.revision {
            self.can_follow(included)?;
        }
        Ok(())
    }
}

impl Receipt {
    fn validate(&self) -> Fallible<()> {
        if !valid_hash(&self.commit, 40) {
            return Err("无效的器件库提交指纹".into());
        }
        self.manifest.validate()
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
        Ok(lib)
    }
}

fn git(channel: Channel, dir: &Path, args: &[&str]) -> Fallible<Vec<u8>> {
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
            "无法获取 {} 的 main 发布清单或器件库，请检查 Git 登录、仓库读权限与网络。已缓存的发布版本保持不变。",
            channel.url()
        ));
    }
    Ok(out.stdout)
}

fn fetch(channel: Channel, root: &Path, old: Option<&Receipt>) -> Fallible<Receipt> {
    let directory = channel.directory();
    let temp = tempfile::tempdir().map_err(io)?;
    let git = |dir: &Path, args: &[&str]| git(channel, dir, args);
    let dir = temp.path();
    git(dir, &["init", "--bare", "--quiet", "--template="])?;
    // Fetch only the commit and trees. Avoid downloading raw vendor files,
    // review material and alternative models from sources/ and candidates/.
    git(
        dir,
        &[
            "config",
            "remote.origin.url",
            &format!("{}.git", channel.url()),
        ],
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
            &format!("{commit}:{directory}/manifest.json"),
        ],
    )?;
    let receipt = Receipt {
        commit,
        manifest: serde_json::from_slice(&bytes).map_err(io)?,
    };
    if channel == Channel::Open {
        receipt.manifest.check_open(true)?;
    }
    apply(root, old, &receipt, || {
        git(
            dir,
            &[
                "cat-file",
                "blob",
                &format!("{}:{directory}/{RELEASE}", receipt.commit),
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
    if let Some(old) = old {
        m.can_follow(&old.manifest)?;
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

const OPEN_MANIFEST: &[u8] = include_bytes!("../../../../../library/open/manifest.json");
const OPEN_FILE: &[u8] = include_bytes!("../../../../../library/open/PCBCraft.IntLib");

fn embedded() -> Fallible<&'static (Manifest, Value)> {
    static OPEN: OnceLock<Fallible<(Manifest, Value)>> = OnceLock::new();
    OPEN.get_or_init(|| {
        let manifest: Manifest = serde_json::from_slice(OPEN_MANIFEST).map_err(io)?;
        manifest.validate()?;
        let digest = manifest.sha256.as_deref().ok_or("基础器件库缺少发布摘要")?;
        let mut lib = managed::embedded(OPEN_FILE, digest)?;
        lib["release_revision"] = json!(manifest.revision);
        // The release bytes are pinned by this executable. There is no fetched
        // Git commit to attribute to them until the user explicitly syncs.
        Ok((manifest, lib))
    })
    .as_ref()
    .map_err(Clone::clone)
}

fn cached(root: &Path) -> Fallible<Option<Receipt>> {
    let path = root.join("release.json");
    if managed::regular(&path)?.is_none() {
        return Ok(None);
    }
    let receipt: Receipt = serde_json::from_slice(&fs::read(path).map_err(io)?).map_err(io)?;
    receipt.validate()?;
    Ok(Some(receipt))
}

fn select(home: &Path, sync: bool, pin: Option<&str>) -> Fallible<Value> {
    // Existing authorized installations, including an intentionally empty
    // release, keep their original channel. Corruption must fail closed.
    let owner = Channel::Owner.cache(home);
    let channel = if pin.is_some() || managed::regular(&owner.join("release.json"))?.is_some() {
        Channel::Owner
    } else {
        Channel::Open
    };
    let root = channel.cache(home);
    let mut library = resolve(channel, &root, sync, pin)?;
    library["repository"] = json!(channel.url());
    Ok(library)
}

fn resolve(channel: Channel, root: &Path, sync: bool, pin: Option<&str>) -> Fallible<Value> {
    if !sync {
        if let Some(r) = cached(root)? {
            if channel == Channel::Open {
                r.manifest.check_open(false)?;
            }
            return r.library(root);
        }
        if channel == Channel::Open {
            return Ok(embedded()?.1.clone());
        }
    }
    fs::create_dir_all(root).map_err(io)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(root.join("sync.lock"))
        .map_err(io)?;
    lock.lock_exclusive().map_err(io)?;
    let old = cached(root)?;
    if sync {
        return fetch(channel, root, old.as_ref())?.library(root);
    }
    if let Some(r) = old {
        return r.library(root);
    }
    let pin = pin.ok_or("套件缺少正式器件库清单")?;
    let exe = std::env::current_exe().map_err(io)?;
    let contents = exe
        .parent()
        .and_then(Path::parent)
        .ok_or("无法定位套件资源")?;
    bundled(root, &contents.join("Resources"), pin)?.library(root)
}

pub(super) fn current(home: &Path, sync: bool) -> Fallible<Value> {
    select(home, sync, option_env!("PCBCRAFT_SUITE_LIBRARY_RECEIPT"))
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
    fn first_read_uses_the_embedded_release_without_git_or_disk_installation() {
        let home = tempfile::tempdir().unwrap();
        let library = select(home.path(), false, None).unwrap();
        assert_eq!(library["repository"], Channel::Open.url());
        assert!(library["commit"].is_null());
        assert_eq!(library["library_id"], "OpenBasics");
        assert_eq!(library["sha256"], managed::sha(OPEN_FILE));
        assert_eq!(library["release_revision"], 1);
        assert_eq!(library["bundles"].as_array().unwrap().len(), 124);
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
        let mut damaged = OPEN_FILE.to_vec();
        damaged.push(b' ');
        assert!(managed::embedded(&damaged, &managed::sha(OPEN_FILE)).is_err());
        assert!(managed::embedded(b"{}", &managed::sha(b"{}")).is_err());
    }

    #[test]
    fn owner_and_open_snapshots_are_separate_and_never_mask_corruption() {
        let home = tempfile::tempdir().unwrap();
        let public = Channel::Open.cache(home.path());
        let owner = Channel::Owner.cache(home.path());
        fs::create_dir_all(&public).unwrap();
        fs::create_dir_all(&owner).unwrap();
        let open = release(1, Some(OPEN_FILE));
        apply(&public, None, &open, || Ok(OPEN_FILE.to_vec())).unwrap();
        let view = || select(home.path(), false, None);
        let lib = view().unwrap();
        assert_eq!(lib["repository"], Channel::Open.url());
        assert_eq!(lib["commit"], open.commit);
        assert!(select(home.path(), false, Some("invalid pin")).is_err());
        let receipt = release(2, None);
        apply(&owner, None, &receipt, || panic!("empty release")).unwrap();
        let lib = view().unwrap();
        assert_eq!(lib["repository"], REPOSITORY);
        assert_eq!(lib["bundles"], json!([]));
        assert_eq!(lib["release_revision"], 2);
        let file = home.path().join("Owner.IntLib");
        super::super::builder::build(&json!({"path":file,"library_id":"Owner","items":[{"part_id":"OWNER_R","template_id":"R_0603"}]})).unwrap();
        let bytes = fs::read(file).unwrap();
        let next = release(3, Some(&bytes));
        apply(&owner, Some(&receipt), &next, || Ok(bytes)).unwrap();
        let before = fs::read(owner.join("release.json")).unwrap();
        let lib = view().unwrap();
        assert_eq!(lib["repository"], REPOSITORY);
        assert_eq!(lib["library_id"], "Owner");
        assert_eq!(lib["bundles"].as_array().unwrap().len(), 1);
        assert_eq!(lib["bundles"][0]["manifest"]["id"], "OWNER_R");
        assert_eq!(fs::read(owner.join("release.json")).unwrap(), before);
        fs::write(owner.join("release.json"), b"broken").unwrap();
        assert!(view().is_err());
        assert_eq!(cached(&public).unwrap().unwrap().manifest, open.manifest);
    }

    #[test]
    fn open_releases_must_have_content_and_match_the_embedded_revision() {
        for updating in [true, false] {
            assert!(release(2, None).manifest.check_open(updating).is_err());
            assert!(
                release(1, Some(b"alternate"))
                    .manifest
                    .check_open(updating)
                    .is_err()
            );
            assert!(
                release(1, Some(OPEN_FILE))
                    .manifest
                    .check_open(updating)
                    .is_ok()
            );
        }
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
