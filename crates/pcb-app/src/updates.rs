//! The release packager adds this helper to the signed application bundle.
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{Appearance, WorkbenchState};
use tauri::Manager;

// Tauri installs its default menu with English captions. Keep native roles,
// shortcuts, enabled state and OS-managed entries (Services, recent windows).
fn caption(current: &str, english: bool) -> Option<&'static str> {
    const LABELS: &[(&str, &str)] = &[
        ("文件", "File"),
        ("编辑", "Edit"),
        ("显示", "View"),
        ("窗口", "Window"),
        ("帮助", "Help"),
        ("服务", "Services"),
        ("检查更新…", "Check for Updates…"),
        ("关于 PCBCraft", "About PCBCraft"),
        ("隐藏 PCBCraft", "Hide PCBCraft"),
        ("隐藏其他应用", "Hide Others"),
        ("退出 PCBCraft", "Quit PCBCraft"),
        ("关闭窗口", "Close Window"),
        ("撤销", "Undo"),
        ("重做", "Redo"),
        ("剪切", "Cut"),
        ("复制", "Copy"),
        ("粘贴", "Paste"),
        ("全选", "Select All"),
        ("切换全屏幕", "Toggle Full Screen"),
        ("最小化", "Minimize"),
        ("缩放", "Zoom"),
    ];
    // When invoked from Cargo or a renamed bundle, AppKit may use the
    // process or bundle name instead of PCBCraft for these three roles.
    if !english {
        match current {
            "Hide Others" => return Some("隐藏其他应用"),
            s if s.starts_with("About ") => return Some("关于 PCBCraft"),
            s if s.starts_with("Hide ") => return Some("隐藏 PCBCraft"),
            s if s.starts_with("Quit ") => return Some("退出 PCBCraft"),
            _ => {}
        }
    }
    LABELS.iter().find_map(|&(zh, en)| {
        let (from, to) = if english { (zh, en) } else { (en, zh) };
        (current == from).then_some(to)
    })
}

pub(super) fn localize(app: &tauri::AppHandle, english: bool) -> tauri::Result<()> {
    use tauri::menu::MenuItemKind;
    let Some(menu) = app.menu() else {
        return Ok(());
    };
    for group in menu.items()? {
        let Some(group) = group.as_submenu() else {
            continue;
        };
        if let Some(text) = caption(&group.text()?, english) {
            group.set_text(text)?;
        }
        for item in group.items()? {
            match item {
                MenuItemKind::MenuItem(entry) if entry.id() == MENU_ID => {
                    if let Some(text) = caption(&entry.text()?, english) {
                        entry.set_text(text)?;
                    }
                }
                MenuItemKind::Predefined(entry) => {
                    if let Some(text) = caption(&entry.text()?, english) {
                        entry.set_text(text)?;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn command(program: &Path, appearance: Appearance) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(["--product", "pcbcraft"])
        .env(
            "CRAFT_UI_LANGUAGE",
            if appearance.english { "en" } else { "zh" },
        )
        .env("CRAFT_UI_THEME", appearance.theme_name());
    cmd
}

const MENU_ID: &str = "pcbcraft.check-updates";

fn helper(executable: &Path) -> Option<PathBuf> {
    let dir = executable.parent()?;
    if !dir.ends_with("Contents/MacOS") || dir.parent()?.parent()?.extension()? != "app" {
        return None;
    }
    let program = dir.join("craft-updater-gui");
    (program.canonicalize().ok()? == program && program.is_file()).then_some(program)
}

pub(super) fn attach(app: &tauri::App) -> tauri::Result<()> {
    let Some(menu) = app.menu() else {
        return Ok(());
    };
    let items = menu.items()?;
    let Some(application) = items.first().and_then(|item| item.as_submenu()) else {
        return Ok(());
    };
    let entry = tauri::menu::MenuItem::with_id(app, MENU_ID, "检查更新…", true, None::<&str>)?;
    application.insert(&entry, 1)?;
    localize(app.handle(), false)?;
    app.on_menu_event(move |app, event| {
        if event.id() != MENU_ID {
            return;
        }
        let appearance = app.state::<WorkbenchState>().appearance();
        let child = std::env::current_exe()
            .ok()
            .and_then(|exe| helper(&exe))
            .and_then(|program| command(&program, appearance).spawn().ok());
        if let Some(mut child) = child {
            let entry = entry.clone();
            let _ = entry.set_enabled(false);
            std::thread::spawn(move || {
                let _ = child.wait();
                let _ = entry.set_enabled(true);
            });
        } else {
            rfd::MessageDialog::new()
                .set_title(if appearance.english { "Updater unavailable" } else { "缺少更新工具" })
                .set_description(if appearance.english {
                    "This build does not include a working updater. Use the full suite preview package."
                } else {
                    "此版本未包含可用的更新工具，请使用完整的套件预览包。"
                })
                .show();
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn menu_language_round_trip_preserves_native_roles() {
        for item in [
            "Check for Updates…",
            "About PCBCraft",
            "File",
            "Copy",
            "Close Window",
            "Help",
        ] {
            let zh = caption(item, false).unwrap();
            assert_eq!(caption(zh, true), Some(item));
            assert_eq!(caption(zh, false), None);
        }
        assert_eq!(caption("About pcb-app", false), Some("关于 PCBCraft"));
        assert_eq!(caption("Hide Others", false), Some("隐藏其他应用"));
        assert_eq!(caption("Project.SchDoc", false), None);
        assert_eq!(caption("", false), None);
    }

    #[test]
    fn updater_inherits_the_selected_theme_and_language() {
        for (english, lang) in [(false, "zh"), (true, "en")] {
            for mode in ["light", "dark", "system", "invalid"] {
                let cmd = command(
                    Path::new("craft-updater-gui"),
                    Appearance::new(english, mode),
                );
                let env: std::collections::HashMap<_, _> = cmd.get_envs().collect();
                let expected = if mode == "invalid" { "system" } else { mode };
                assert_eq!(
                    env[std::ffi::OsStr::new("CRAFT_UI_THEME")],
                    Some(expected.as_ref())
                );
                assert_eq!(
                    env[std::ffi::OsStr::new("CRAFT_UI_LANGUAGE")],
                    Some(lang.as_ref())
                );
                assert!(cmd.get_args().eq(["--product", "pcbcraft"]));
            }
        }
    }

    #[test]
    fn updates_only_run_the_bundled_program() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let dir = root.join("PCBCraft.app/Contents/MacOS");
        fs::create_dir_all(&dir).unwrap();
        let executable = dir.join("pcb-app");
        let update = dir.join("craft-updater-gui");
        let outside = root.join("craft-updater-gui");
        fs::write(&outside, "").unwrap();
        assert_eq!(helper(&root.join("pcb-app")), None);
        assert_eq!(helper(&executable), None);
        symlink(&outside, &update).unwrap();
        assert_eq!(helper(&executable), None);
        fs::remove_file(&update).unwrap();
        fs::write(&update, "").unwrap();
        assert_eq!(helper(&executable), Some(update));
    }
}
