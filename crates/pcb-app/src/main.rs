#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod capture;
mod live;
mod studio;
#[cfg(target_os = "macos")]
mod updates;
mod workspace;
use pcb_session::design::DesignSession;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::Mutex};
use tauri::{Emitter, Manager, State};

#[derive(Default)]
struct Editor {
    session: DesignSession,
    pending: Vec<Value>,
    next_id: u64,
}
#[derive(Default)]
struct Desktop(Mutex<Editor>);
fn stickhub() -> Option<PathBuf> {
    let mut paths = vec![std::env::var_os("PCBCRAFT_STICKHUB").map(PathBuf::from)];
    if let Ok(dir) = std::env::current_dir() {
        paths.push(Some(dir.join("corpus/boards/StickHub.kicad_pcb")));
    }
    paths.push(Some(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/StickHub.kicad_pcb"),
    ));
    paths.into_iter().flatten().find(|p| p.is_file())
}
fn inspect_snapshot(method: &str, editor: &Editor, params: &Value) -> bool {
    matches!(
        method,
        "board.connectivity"
            | "board.drc"
            | "board.pair_path"
            | "board.simulate"
            | "board.width_review"
            | "board.routing_plan"
            | "board.routing_report"
            | "board.routing_audit"
            | "board.impedance"
    ) || (matches!(
        method,
        "board.optimize_power"
            | "board.width_trial"
            | "board.reroute_track"
            | "board.beautify"
            | "board.optimize_topology"
            | "board.route_pair"
            | "board.route_bus"
    ) && params["preview"] == true)
        || (method == "document.validate" && editor.session.is_native_board(params))
}
fn example_path(
    app: &tauri::AppHandle,
    editor: &mut Editor,
    example: Option<&str>,
) -> Result<PathBuf, String> {
    Ok(match example {
        Some("stickhub") => stickhub().ok_or("找不到 StickHub，请打开本地 .kicad_pcb 文件")?,
        Some("ne555") => {
            let dir = app
                .path()
                .app_local_data_dir()
                .map_err(|e| e.to_string())?
                .join("Examples");
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let tmp = tempfile::Builder::new()
                .prefix("NE555-")
                .tempdir_in(dir)
                .map_err(|e| e.to_string())?;
            let sample = tmp.path().join("NE555");
            let generated = editor
                .session
                .request("library.example", json!({"path":sample}))?;
            let project = generated["project"]
                .as_str()
                .or(generated["project_path"].as_str())
                .map(PathBuf::from)
                .or_else(|| {
                    fs::read_dir(&sample)
                        .ok()?
                        .flatten()
                        .map(|f| f.path())
                        .find(|p| {
                            p.extension()
                                .is_some_and(|e| e.eq_ignore_ascii_case("LibPkg"))
                        })
                })
                .ok_or("示例工程缺少 LibPkg")?;
            let _ = tmp.keep();
            project
        }
        _ => return Err("未知示例".into()),
    })
}

// Only the launching process selects the shared file. Do not expose the
// path to web content or accept path overrides from desktop IPC.
fn preferences_request(
    method: &str,
    mut params: Value,
    path: Option<&std::ffi::OsStr>,
) -> Result<Value, String> {
    let location = path
        .and_then(std::ffi::OsStr::to_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or("未配置有效的 PCBCRAFT_PREFERENCES")?;
    let fields = params.as_object_mut().ok_or("偏好设置需要参数对象")?;
    if fields.contains_key("path") {
        return Err("偏好文件位置由应用启动配置指定".into());
    }
    fields.insert("path".into(), json!(location));
    pcb_session::design::preferences::request(method, &params)
}

// Read-only queries may synchronize the catalog. Keep Git and file parsing
// outside the editor lock so the rest of the workspace stays responsive.
fn run_library(state: &Desktop, method: &str, p: Value) -> Result<Value, String> {
    let mut session = if matches!(
        method,
        "parts.list"
            | "parts.audit"
            | "parts.inspect"
            | "sheet.model_preflight"
            | "sheet.model_coverage"
    ) {
        state
            .0
            .lock()
            .map_err(|_| "编辑器锁不可用")?
            .session
            .parts_snapshot(&p)?
    } else {
        DesignSession::default()
    };
    session.request(method, p)
}

fn run_desktop(
    app: &tauri::AppHandle,
    state: &Desktop,
    method: &str,
    p: Value,
) -> Result<Value, String> {
    if method.starts_with("preferences.") {
        return preferences_request(
            method,
            p,
            std::env::var_os("PCBCRAFT_PREFERENCES").as_deref(),
        );
    }
    if method == "view.publish" {
        return capture::publish(app, &p);
    }
    if matches!(method, "sheet.model_preflight" | "sheet.model_coverage")
        || (method.starts_with("parts.") && !matches!(method, "parts.place" | "parts.bind"))
    {
        return run_library(state, method, p);
    }
    let mut editor = state.0.lock().map_err(|_| "编辑器锁不可用")?;
    if inspect_snapshot(method, &editor, &p) {
        let inspection = editor.session.prepare_inspection(method, p)?;
        drop(editor);
        return inspection.run();
    }
    if matches!(
        method,
        "board.optimize_power"
            | "board.width_trial"
            | "board.reroute_track"
            | "board.beautify"
            | "board.optimize_topology"
            | "board.route_pair"
            | "board.route_bus"
    ) && p["preview"] == false
    {
        let job = editor.session.prepare_optimization(method, p)?;
        drop(editor);
        let edit = job.run()?;
        return state
            .0
            .lock()
            .map_err(|_| "编辑器锁不可用")?
            .session
            .apply_board_edit(edit);
    }
    if method == "board.drag_tracks" && p["preview"] == true {
        let preview = editor.session.prepare_drag_preview(p)?;
        drop(editor);
        return preview.run();
    }
    if method == "board.route" && p["preview"] == true {
        let preview = editor.session.prepare_route_preview(p)?;
        drop(editor);
        return preview.run();
    }
    let result = match method {
        "system.info" => Ok(
            json!({"file_preferences":std::env::var_os("PCBCRAFT_PREFERENCES").is_some(),"stickhub":stickhub().is_some(),"agent_connection":app.path().app_local_data_dir().ok().map(|p|p.join("agent.json"))}),
        ),
        "agent.proposals" => Ok(json!({"proposals":editor.pending})),
        "agent.approve" | "agent.reject" => {
            let index = editor
                .pending
                .iter()
                .position(|v| v["id"] == p["id"])
                .ok_or("找不到待处理提案")?;
            let result = if method == "agent.approve" {
                let item = editor.pending[index].clone();
                live::ensure_proposal_allowed(&editor, &item["document_id"])?;
                editor.session.request(
                    item["method"].as_str().ok_or("无效提案")?,
                    item["params"].clone(),
                )?
            } else {
                editor.session.workspace()
            };
            editor.pending.remove(index);
            let _ = app.emit("workspace-changed", ());
            Ok(result)
        }
        "example.open" => {
            let path = example_path(app, &mut editor, p["example"].as_str())?;
            editor
                .session
                .request("document.open", json!({"path":path}))
        }
        _ => editor.session.request(method, p),
    }?;
    if matches!(
        method,
        "document.open"
            | "document.close"
            | "document.save"
            | "document.save_as"
            | "document.activate"
            | "example.open"
    ) {
        if let Err(e) = workspace::persist(app, &editor.session) {
            eprintln!("保存工作区失败：{e}");
        }
    }
    Ok(result)
}
#[derive(Default)]
struct WorkbenchState {
    pending: std::sync::atomic::AtomicBool,
    appearance: Mutex<Appearance>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Appearance {
    english: bool,
    theme: Option<tauri::Theme>,
}

impl Appearance {
    fn new(english: bool, theme: &str) -> Self {
        let theme = match theme {
            "light" => Some(tauri::Theme::Light),
            "dark" => Some(tauri::Theme::Dark),
            _ => None,
        };
        Self { english, theme }
    }

    #[cfg(target_os = "macos")]
    fn theme_name(self) -> &'static str {
        match self.theme {
            Some(tauri::Theme::Light) => "light",
            Some(tauri::Theme::Dark) => "dark",
            _ => "system",
        }
    }
}

impl WorkbenchState {
    fn appearance(&self) -> Appearance {
        *self
            .appearance
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State by value"
)]
fn workbench_state(
    app: tauri::AppHandle,
    state: State<WorkbenchState>,
    english: bool,
    pending: bool,
    theme: &str,
) {
    use std::sync::atomic::Ordering;
    state.pending.store(pending, Ordering::Release);
    let next = Appearance::new(english, theme);
    let previous = {
        let mut current = state
            .appearance
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::replace(&mut *current, next)
    };
    if previous.theme != next.theme {
        app.set_theme(next.theme);
    }
    #[cfg(target_os = "macos")]
    if previous.english != english {
        let _ = updates::localize(&app, english);
    }
}

#[tauri::command]
async fn design_request(
    app: tauri::AppHandle,
    method: String,
    params: Value,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        run_desktop(&app, &app.state::<Desktop>(), &method, params)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn file_dialog(
    kind: String,
    title: String,
    suggested: Option<String>,
) -> Result<Option<String>, String> {
    let mut dlg = rfd::AsyncFileDialog::new().set_title(title);
    if let Some(s) = suggested {
        let name = std::path::Path::new(&s);
        if kind == "save"
            && name
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("kicad_pcb"))
        {
            dlg = dlg.add_filter("KiCad PCB", &["kicad_pcb"]);
        }
        if let Some(dir) = name.parent().filter(|d| d.is_dir()) {
            dlg = dlg.set_directory(dir);
        }
        if let Some(n) = name.file_name() {
            dlg = dlg.set_file_name(n.to_string_lossy());
        }
    }
    let selected = match kind.as_str() {
        "open" => dlg.pick_file().await,
        "save" => dlg.save_file().await,
        "directory" => dlg.pick_folder().await,
        _ => return Err("未知对话框类型".into()),
    };
    Ok(selected.map(|v| v.path().to_string_lossy().into_owned()))
}
fn main() {
    tauri::Builder::default()
        .manage(Desktop::default())
        .manage(QuitDialog::default())
        .manage(WorkbenchState::default())
        .manage(capture::Captures::default())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            updates::attach(app)?;
            let state: State<Desktop> = app.state();
            for path in workspace::initial(app.handle()) {
                if let Err(err) =
                    run_desktop(app.handle(), &state, "document.open", json!({"path":path}))
                {
                    eprintln!("{err}");
                }
            }
            if let Err(e) = live::start(app.handle()) {
                eprintln!("Agent attachment: {e}");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if has_changes(window.app_handle()) {
                    api.prevent_close();
                    confirm_exit(window.app_handle());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            design_request,
            workbench_state,
            file_dialog,
            studio::studio_save
        ])
        .build(tauri::generate_context!())
        .expect("启动 PCBCraft")
        .run(|app, event| match event {
            tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } if has_changes(app) => {
                api.prevent_exit();
                confirm_exit(app);
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Opened { urls } => {
                for p in urls
                    .iter()
                    .filter_map(|url| url.to_file_path().ok())
                    .filter(|p| p.is_file())
                {
                    match run_desktop(
                        app,
                        &app.state::<Desktop>(),
                        "document.open",
                        json!({"path":p}),
                    ) {
                        Ok(workspace) => {
                            let _ = app
                                .emit("workspace-changed", json!({"opened":workspace["active"]}));
                        }
                        Err(e) => {
                            let _ = app.emit("document-open-error", e);
                        }
                    }
                }
            }
            _ => {}
        });
}
fn has_changes(app: &tauri::AppHandle) -> bool {
    app.state::<WorkbenchState>()
        .pending
        .load(std::sync::atomic::Ordering::Acquire)
        || app
            .state::<Desktop>()
            .0
            .lock()
            .is_ok_and(|s| s.session.has_unsaved())
}
#[derive(Default)]
struct QuitDialog(std::sync::atomic::AtomicBool);
fn confirm_exit(app: &tauri::AppHandle) {
    use std::sync::atomic::Ordering;
    if app.state::<QuitDialog>().0.swap(true, Ordering::AcqRel) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let english = app.state::<WorkbenchState>().appearance().english;
        let result = rfd::AsyncMessageDialog::new()
            .set_title(if english {
                "Close PCBCraft"
            } else {
                "关闭 PCBCraft"
            })
            .set_description(if english {
                "Discard unsaved documents and pending edits and quit?"
            } else {
                "文档或设置有未保存的更改。放弃修改并退出？"
            })
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            .await;
        if result == rfd::MessageDialogResult::Yes {
            app.exit(0);
        } else {
            app.state::<QuitDialog>().0.store(false, Ordering::Release);
        }
    });
}

#[cfg(test)]
mod preferences_tests {
    use super::*;

    #[test]
    fn only_the_configured_location_is_accessible() {
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path().join("workbench.json");
        let other = temp.path().join("other.json");
        let path = Some(profile.as_os_str());
        for method in ["preferences.get", "preferences.set", "preferences.reset"] {
            assert!(preferences_request(method, json!({}), None).is_err());
            assert!(
                preferences_request(
                    method,
                    json!({"path":other,"changes":{"theme":"light"}}),
                    path
                )
                .is_err()
            );
        }
        assert!(!profile.exists() && !other.exists());
        let updated = preferences_request(
            "preferences.set",
            json!({"changes":{"language":"en"}}),
            path,
        )
        .unwrap();
        assert_eq!(updated["language"], "en");
        assert_eq!(
            preferences_request("preferences.get", json!({}), path).unwrap(),
            updated
        );
        assert_eq!(
            preferences_request("preferences.reset", json!({}), path).unwrap()["language"],
            "zh"
        );
        assert!(!other.exists());
    }
}
