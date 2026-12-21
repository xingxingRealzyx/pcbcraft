//! One-shot observation of the actual desktop canvas. No per-pointer IPC.
use serde_json::{Value, json};
use std::sync::{
    Mutex,
    mpsc::{self, SyncSender},
};
use std::time::Duration;
use tauri::{Emitter, Manager};
#[derive(Default)]
pub(super) struct Captures(Mutex<(u64, Option<SyncSender<Value>>)>);
pub(super) fn read(app: &tauri::AppHandle, image: bool) -> Result<Value, String> {
    let (tx, rx) = mpsc::sync_channel(1);
    let captures = app.state::<Captures>();
    let id = {
        let mut slot = captures.0.lock().map_err(|_| "capture unavailable")?;
        slot.0 = slot.0.wrapping_add(1);
        slot.1 = Some(tx);
        slot.0
    };
    app.emit("view-capture-requested", json!({"id":id,"image":image}))
        .map_err(|e| e.to_string())?;
    let data = rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "桌面画布未响应")?;
    if let Some(err) = data["error"].as_str() {
        return Err(err.into());
    }
    Ok(data)
}
pub(super) fn publish(app: &tauri::AppHandle, p: &Value) -> Result<Value, String> {
    let captures = app.state::<Captures>();
    let mut slot = captures.0.lock().map_err(|_| "capture unavailable")?;
    if p["id"].as_u64() == Some(slot.0) {
        if let Some(tx) = slot.1.take() {
            let _ = tx.send(p["data"].clone());
        }
    }
    Ok(Value::Null)
}
