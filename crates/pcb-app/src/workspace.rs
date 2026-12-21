//! Restore file-backed tabs without writing user documents.
use pcb_session::design::DesignSession;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
fn location(app: &tauri::AppHandle) -> Option<PathBuf> {
    use tauri::Manager;
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|dir| dir.join("workspace.json"))
}
pub(super) fn persist(app: &tauri::AppHandle, session: &DesignSession) -> Result<(), String> {
    let file = location(app).ok_or("工作区目录不可用")?;
    let parent = file.parent().ok_or("工作区目录不可用")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let (paths, active) = session.open_paths();
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    write!(tmp, "{}", json!({"paths":paths,"active":active})).map_err(|e| e.to_string())?;
    tmp.persist(file).map_err(|e| e.to_string())?;
    Ok(())
}
pub(super) fn initial(app: &tauri::AppHandle) -> Vec<PathBuf> {
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .collect();
    if !args.is_empty() {
        return args;
    }
    let Some(data) = location(app)
        .and_then(|p| fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    else {
        return vec![];
    };
    let mut paths: Vec<_> = data["paths"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .collect();
    if let Some(p) = data["active"]
        .as_str()
        .map(Path::new)
        .filter(|p| p.is_file())
    {
        paths.push(p.to_owned());
    }
    paths
}
