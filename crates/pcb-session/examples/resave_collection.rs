//! Re-save the native members of sibling projects using one model store.
//! Only project.json and its documents are migrated. Other files (such as
//! signed evidence referring to old hashes) must be retained separately.
use pcb_session::design::{ProjectLinks, publish_directory, read_design, write_project_document};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

fn sha(path: &Path) -> Result<String, String> {
    let mut hash = Sha256::new();
    let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
    std::io::copy(&mut f, &mut hash).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", hash.finalize()))
}
fn native_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}
fn migrate(src: &Path, dest: &Path, project: &str) -> Result<Vec<Value>, String> {
    let input = src.join(project);
    let folder = dest.join(project);
    let manifest = input.join("project.json");
    let raw = fs::read(&manifest).map_err(|e| e.to_string())?;
    let spec: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    if spec["format"] != "pcbcraft.project/1" {
        return Err("Unknown project format".into());
    }
    fs::create_dir(&folder).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut links = ProjectLinks::default();
    let mut names = std::collections::HashSet::new();
    let mut active = false;
    for doc in spec["documents"].as_array().ok_or("Missing members")? {
        let name = doc["file"].as_str().ok_or("Missing file")?;
        let ext = match doc["kind"].as_str() {
            Some("pcb") => ".pcbdoc",
            Some("sch") => ".schdoc",
            _ => return Err("Not a native design".into()),
        };
        if !native_name(name)
            || !name.to_ascii_lowercase().ends_with(ext)
            || !names.insert(name.to_lowercase())
        {
            return Err("Invalid project filename".into());
        }
        let old = input.join(name);
        if !old.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err("Not a regular file".into());
        }
        let digest = sha(&old)?;
        let original = read_design(&old)?;
        if original.name != name
            || doc["kind"] != original.kind
            || original.data["design_id"] != doc["design_id"]
            || !doc["design_id"].is_string()
        {
            return Err(format!("Stale manifest: {name}"));
        }
        links.add(&original)?;
        active |= spec["active"] == doc["design_id"];
        let new = folder.join(name);
        write_project_document(&new, &original, dest)?;
        let check = read_design(&new)?;
        let expected = serde_json::to_vec(&original).map_err(|e| e.to_string())?;
        if serde_json::to_vec(&check).map_err(|e| e.to_string())? != expected
            || sha(&old)? != digest
        {
            return Err(format!("Round trip mismatch: {name}"));
        }
        out.push(json!({"path":format!("{project}/{name}"),"original_sha256":digest,"stored_sha256":sha(&new)?,
          "native_sha256":format!("{:x}",Sha256::digest(&expected)),"rehydrated":true}));
    }
    links.check()?;
    if !active || fs::read(manifest).map_err(|e| e.to_string())? != raw {
        return Err("Missing active sheet or changed manifest".into());
    }
    fs::File::create_new(folder.join("project.json"))
        .and_then(|mut f| f.write_all(&raw))
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if !(3..=4).contains(&args.len()) {
        return Err("Usage: resave_collection SOURCE NEW_DIRECTORY [WORKERS]".into());
    }
    let src = Path::new(&args[1]);
    let target = Path::new(&args[2]);
    if target.symlink_metadata().is_ok() {
        return Err("Destination exists".into());
    }
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let dest = &temp.path().join("collection");
    fs::create_dir(dest).map_err(|e| e.to_string())?;
    let mut ids = Vec::new();
    for child in fs::read_dir(src).map_err(|e| e.to_string())? {
        let child = child.map_err(|e| e.to_string())?;
        if !child.path().join("project.json").exists() {
            continue;
        }
        let name = child
            .file_name()
            .into_string()
            .map_err(|_| "Expected UTF-8")?;
        if !native_name(&name)
            || !child.file_type().is_ok_and(|t| t.is_dir())
            || !child
                .path()
                .join("project.json")
                .symlink_metadata()
                .is_ok_and(|t| t.is_file())
        {
            return Err("Expected regular project folders".into());
        }
        ids.push(name);
    }
    if ids.is_empty() {
        return Err("No native projects".into());
    }
    ids.sort();
    let jobs = args
        .get(3)
        .map_or(Ok(1), |v| v.parse::<usize>())
        .map_err(|_| "Invalid job count")?;
    if !(1..=12).contains(&jobs) {
        return Err("Use 1 to 12 workers".into());
    }
    let next = AtomicUsize::new(0);
    let records = Mutex::new(Vec::new());
    thread::scope(|scope| -> Result<(), String> {
        let mut tasks = Vec::new();
        for _ in 0..jobs {
            tasks.push(scope.spawn(|| -> Result<(), String> {
                while let Some(id) = ids.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let rows = migrate(src, dest, id).map_err(|e| format!("{id}: {e}"))?;
                    eprintln!("{id} verified {}", rows.len());
                    records.lock().unwrap().extend(rows);
                }
                Ok(())
            }));
        }
        for job in tasks {
            job.join().map_err(|_| "Worker failed")??;
        }
        Ok(())
    })?;
    let mut docs = records.into_inner().map_err(|e| e.to_string())?;
    docs.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    let report = json!({"format":"pcbcraft.storage-audit/1","verified":true,"projects":ids.len(),"documents":docs});
    fs::write(
        dest.join("storage-audit.json"),
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    publish_directory(dest, target)
}
