//! File-backed workbench preferences. CLI users always supply a path. The
//! desktop replaces that choice with its process configuration before dispatch.
use super::{storage, text};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashSet, fs, io::ErrorKind, path::Path};

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Preferences {
    language: String,
    theme: String,
    unit: String,
    density: String,
    layout: String,
    keys: Shortcuts,
    snapshots: bool,
    interval: u16,
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Shortcuts {
    select: char,
    fit: char,
    route: char,
    measure: char,
    width: char,
    filter: char,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            select: 'v',
            fit: 'f',
            route: 'x',
            measure: 'm',
            width: 'w',
            filter: 'q',
        }
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: "zh".into(),
            theme: "system".into(),
            unit: "mm".into(),
            density: "normal".into(),
            layout: "design".into(),
            keys: Shortcuts::default(),
            snapshots: true,
            interval: 60,
        }
    }
}

impl Preferences {
    fn validated(&self) -> Result<Value, String> {
        for (name, value, allowed) in [
            ("language", self.language.as_str(), &["zh", "en"][..]),
            ("theme", self.theme.as_str(), &["system", "light", "dark"]),
            ("unit", self.unit.as_str(), &["mm", "mil"]),
            ("density", self.density.as_str(), &["normal", "compact"]),
            (
                "layout",
                self.layout.as_str(),
                &["design", "review", "focus"],
            ),
        ] {
            if !allowed.contains(&value) {
                return Err(format!("偏好 {name} 必须取自 {}", allowed.join(", ")));
            }
        }
        if !matches!(self.interval, 30 | 60 | 180 | 300) {
            return Err("interval 必须是 30、60、180 或 300 秒".into());
        }
        let k = &self.keys;
        let mut used = HashSet::new();
        for (i, key) in [k.select, k.fit, k.route, k.measure, k.width, k.filter]
            .into_iter()
            .enumerate()
        {
            if !key.is_ascii_lowercase()
                || matches!(key, 'r' | 'l')
                || (key == 'v' && i != 0)
                || !used.insert(key)
            {
                return Err(format!("快捷键 {key} 无效、保留或重复"));
            }
        }
        serde_json::to_value(self).map_err(|e| e.to_string())
    }
}

fn read(path: &Path) -> Result<(Value, Option<Vec<u8>>), String> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err("偏好路径必须是普通文件，不能是符号链接或目录".into()),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Ok((Preferences::default().validated()?, None));
        }
        Err(e) => return Err(e.to_string()),
    }
    let raw = fs::read(path).map_err(|e| e.to_string())?;
    // Serde also permits structures as positional arrays. Explicitly
    // require named fields in both the root object and its key bindings.
    let shape: Value = serde_json::from_slice(&raw).map_err(|e| format!("偏好文件无效，{e}"))?;
    if !shape.is_object() || shape.get("keys").is_some_and(|v| !v.is_object()) {
        return Err("偏好设置及快捷键必须为 JSON 对象".into());
    }
    // Typed deserialization rejects unknown or duplicate fields, including
    // duplicate shortcut names. Never repair or overwrite an unrelated file.
    let prefs: Preferences =
        serde_json::from_slice(&raw).map_err(|e| format!("偏好文件无效，{e}"))?;
    Ok((prefs.validated()?, Some(raw)))
}

fn merge(mut current: Value, changes: &Value) -> Result<Value, String> {
    let fields = changes.as_object().ok_or("changes 必须为偏好对象")?;
    for (key, value) in fields {
        if key == "keys" {
            for (action, shortcut) in value.as_object().ok_or("keys 必须为快捷键对象")? {
                current["keys"][action] = shortcut.clone();
            }
        } else {
            current[key] = value.clone();
        }
    }
    serde_json::from_value::<Preferences>(current)
        .map_err(|e| format!("偏好设置无效，{e}"))?
        .validated()
}

/// Read, merge or reset an explicitly selected preference file. The write is
/// conditional on the bytes read before validation, as for design documents.
pub fn request(method: &str, params: &Value) -> Result<Value, String> {
    let path = Path::new(text(params, "path")?);
    if params
        .as_object()
        .ok_or("偏好命令需要 JSON 对象")?
        .keys()
        .any(|k| k != "path" && !(k == "changes" && method == "preferences.set"))
    {
        return Err("未知偏好命令参数".into());
    }
    let (current, previous) = read(path)?;
    let next = match method {
        "preferences.get" => return Ok(current),
        "preferences.set" => merge(current, &params["changes"])?,
        "preferences.reset" => Preferences::default().validated()?,
        _ => return Err("未知偏好命令".into()),
    };
    let mut bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    storage::persist_bytes(path, &bytes, previous.as_deref())?;
    Ok(next)
}

#[cfg(test)]
mod tests;
