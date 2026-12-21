//! Export workbench media and circuit traces. Only the OS dialog chooses the
//! destination. No path from a design document is ever used for writing.
use std::io::Write as _;
use tauri::ipc::{InvokeBody, Request};

// Return the remaining field list, respecting doubled quotes in names.
// Callers check the literal prefix before consuming each quoted header.
fn after_field(input: &str) -> Option<&str> {
    let mut rest = input.strip_prefix('"')?;
    loop {
        let (_, tail) = rest.split_once('"')?;
        if let Some(after_quote) = tail.strip_prefix('"') {
            rest = after_quote;
        } else {
            return Some(tail);
        }
    }
}

fn study_columns(header: &str) -> Option<usize> {
    if header.chars().any(char::is_control) {
        return None;
    }
    let mut rest = header.strip_prefix("run,")?;
    let mut count = 0;
    while rest.starts_with("\"part ") {
        rest = after_field(rest)?.strip_prefix(',')?;
        count += 1;
    }
    if !(1..=32).contains(&count) || !(rest.starts_with("\"V(") || rest.starts_with("\"I(")) {
        return None;
    }
    (after_field(rest)? == ",pass").then_some(count)
}

fn study_csv(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut lines = text.lines();
    let Some(columns) = lines.next().and_then(study_columns) else {
        return false;
    };
    let mut runs = 0;
    let mut limited = None;
    for line in lines {
        runs += 1;
        let mut row = line.split(',');
        if row.next().and_then(|v| v.parse::<usize>().ok()) != Some(runs)
            || !(0..=columns).all(|j| {
                row.next().is_some_and(|s| {
                    s.parse::<f64>()
                        .is_ok_and(|v| v.is_finite() && (j == columns || v > 0.))
                })
            })
        {
            return false;
        }
        let Some(pass @ ("" | "0" | "1")) = row.next() else {
            return false;
        };
        if row.next().is_some() || limited.is_some_and(|prior| prior == pass.is_empty()) {
            return false;
        }
        limited = Some(!pass.is_empty());
    }
    (2..=4096).contains(&runs)
}

fn probe_csv(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut lines = text.lines();
    let Some(header) = lines.next() else {
        return false;
    };
    let Some(rest) = header.strip_prefix("sample_index,") else {
        return false;
    };
    let Some((axis, traces)) = rest.split_once(',') else {
        return false;
    };
    if header.chars().any(char::is_control) {
        return false;
    }
    // Parse the exact quoted field form emitted by probeCSV. Commas and
    // doubled quotes are legal inside a net name. Never accept formulas.
    let mut rest = traces;
    let mut width = 2;
    loop {
        if !(rest.starts_with("\"V(") || rest.starts_with("\"I(")) {
            return false;
        }
        let Some(tail) = after_field(rest) else {
            return false;
        };
        rest = tail;
        width += 1;
        if rest.is_empty() {
            break;
        }
        let Some(next) = rest.strip_prefix(',') else {
            return false;
        };
        rest = next;
    }
    if !matches!(
        (axis, width),
        ("frequency_Hz", 4 | 6) | ("time_s" | "op" | "source_V", 3 | 4)
    ) {
        return false;
    }
    let mut count = 0;
    for row in lines {
        let mut cells = row.split(',');
        if cells.next().and_then(|v| v.parse::<usize>().ok()) != Some(count)
            || !(1..width).all(|_| {
                cells
                    .next()
                    .is_some_and(|s| s.parse::<f64>().is_ok_and(f64::is_finite))
            })
            || cells.next().is_some()
        {
            return false;
        }
        count += 1;
    }
    (1..=100_000).contains(&count)
}

fn media_type(bytes: &[u8]) -> Result<&'static str, String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok("png")
    } else if bytes.starts_with(b"glTF\x02\0\0\0") {
        Ok("glb")
    } else if bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        Ok("webm")
    } else if bytes.get(4..8) == Some(b"ftyp") {
        Ok("mp4")
    } else if (bytes.starts_with(b"sample_index,") && probe_csv(bytes))
        || (bytes.starts_with(b"run,") && study_csv(bytes))
    {
        Ok("csv")
    } else if matches!(bytes.first(), Some(b'{' | b'['))
        && serde_json::from_slice::<serde_json::Value>(bytes).is_ok()
    {
        Ok("json")
    } else {
        Err("输出格式无效".into())
    }
}

#[tauri::command]
pub(super) async fn studio_save(request: Request<'_>) -> Result<Option<String>, String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("导出需要二进制数据".into());
    };
    let ext = media_type(bytes)?;
    let stem = request
        .headers()
        .get("x-board-name")
        .and_then(|value| value.to_str().ok())
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 96
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
        .unwrap_or("PCBCraft");
    let selected = rfd::AsyncFileDialog::new()
        .set_title("保存导出文件")
        .set_file_name(format!("{stem}.{ext}"))
        .add_filter(ext, &[ext])
        .save_file()
        .await;
    let Some(file) = selected else {
        return Ok(None);
    };
    let dest = file.path();
    if !dest
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case(ext))
    {
        return Err(format!("请选择 .{ext} 文件"));
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dest.parent().ok_or("无效输出目录")?)
        .map_err(|e| e.to_string())?;
    tmp.write_all(bytes).map_err(|e| e.to_string())?;
    tmp.persist_noclobber(dest)
        .map_err(|err| format!("输出失败，请选用新的文件名。{}", err.error))?;
    Ok(Some(dest.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identify_only_supported_media() {
        assert_eq!(media_type(b"glTF\x02\0\0\0").unwrap(), "glb");
        assert_eq!(media_type(b"\x89PNG\r\n\x1a\n").unwrap(), "png");
        assert_eq!(media_type(b"\0\0\0 ftypmp42").unwrap(), "mp4");
        assert_eq!(media_type(&[0x1a, 0x45, 0xdf, 0xa3]).unwrap(), "webm");
        assert_eq!(media_type(br#"{"version":1}"#).unwrap(), "json");
        assert!(media_type(b"not a video").is_err());
    }

    #[test]
    fn study_exports_require_numeric_rows_and_quoted_safe_headers() {
        let header = "run,\"part R7 (Ω)\",\"part C25 (F)\",\"V(R,\"\"ST)_last_V\",pass";
        let valid = format!("{header}\r\n1,9500,8e-7,3.1,0\r\n2,10500,1.2e-6,3.2,1\r\n");
        assert_eq!(media_type(valid.as_bytes()).unwrap(), "csv");
        assert_eq!(
            media_type(b"run,\"part R7 (ohm)\",\"I(R7)_min_A\",pass\n1,1,-2e-3,\n2,2,-1e-3,\n")
                .unwrap(),
            "csv"
        );
        for (before, after) in [
            ("part R7", "=1+R7"),
            ("9500", "NaN"),
            ("8e-7", "0"),
            ("3.1", "=1+2"),
            ("2,10500", "3,10500"),
            ("3.2,1", "3.2,"),
            ("3.2,1", "3.2,2"),
            ("3.2,1", "3.2,1,0"),
        ] {
            assert!(media_type(valid.replace(before, after).as_bytes()).is_err());
        }
    }

    #[test]
    fn only_well_formed_numerical_probe_csv_is_saved() {
        assert_eq!(
            media_type(
                b"sample_index,time_s,\"V(a,b)_V\",\"I(R7)_A\"\r\n0,0,0,-1e-5\r\n1,0.1,1,0\r\n"
            )
            .unwrap(),
            "csv"
        );
        assert_eq!(
            media_type(b"sample_index,frequency_Hz,\"V(x)_real_V\",\"V(x)_imag_V\"\n0,1,3,-2\n")
                .unwrap(),
            "csv"
        );
        for row in ["", "0,1,NaN", "0,3,=3+4", "0,1", "0,1,2,3", "1,1,2"] {
            assert!(
                media_type(format!("sample_index,source_V,\"V(n)_V\"\n{row}").as_bytes()).is_err()
            );
        }
    }
}
