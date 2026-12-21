//! Per-document headless recording. Archives share the desktop's image-only format.
use crate::{
    operations::{self, text},
    scene,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::Write,
    path::Path,
    process::Command,
    time::SystemTime,
};
const MAX_FRAMES: usize = 180;
const MAX_BYTES: usize = 24 * 1024 * 1024;
const JPEG: &str = "data:image/jpeg;base64,";

#[derive(Default)]
pub struct Timeline {
    tracks: HashMap<String, Track>,
}
struct Track {
    frames: VecDeque<(Value, usize)>,
    bytes: usize,
    skipped: usize,
    paused: bool,
    options: Value,
    last_error: Option<String>,
}

fn encode_cmd() -> Command {
    let mut cmd = Command::new(std::env::var_os("PCBC_FFMPEG").unwrap_or_else(|| "ffmpeg".into()));
    cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error"]);
    cmd
}
fn encode(cmd: &mut Command) -> Result<(), String> {
    let out = cmd
        .output()
        .map_err(|e| format!("无法运行 ffmpeg，记录和视频输出需要 FFmpeg ({e})"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!(
        "FFmpeg: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    ))
}

impl Track {
    fn capture(&mut self, action: &str, doc: &Value) -> Result<(), String> {
        if self.paused
            || self
                .frames
                .back()
                .is_some_and(|(last, _)| last["revision"] == doc["revision"])
        {
            return Ok(());
        }
        let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut params = self.options.clone();
        let image = tmp.path().join("frame.png");
        let jpeg = tmp.path().join("frame.jpg");
        params["path"] = json!(image);
        scene::request("render.2d", doc, &params)?;
        encode(
            encode_cmd()
                .arg("-i")
                .arg(image)
                .args(["-frames:v", "1", "-q:v", "3"])
                .arg(&jpeg),
        )?;
        let bytes = fs::read(jpeg).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_BYTES {
            return Err("单帧超出 24 MiB".into());
        }
        let time =
            DateTime::<Utc>::from(SystemTime::now()).to_rfc3339_opts(SecondsFormat::Millis, true);
        let face = if doc["kind"] == "sch" {
            "原理图"
        } else if params["mirrored"] == true {
            "PCB 底层"
        } else {
            "PCB 顶层"
        };
        let frame = json!({"revision":doc["revision"],"action":action,"time":time,"face":face,
            "count":doc["data"]["objects"].as_array().map_or(0,Vec::len),
            "image":format!("{JPEG}{}",STANDARD.encode(&bytes))});
        self.bytes += bytes.len();
        self.frames.push_back((frame, bytes.len()));
        while self.bytes > MAX_BYTES || self.frames.len() > MAX_FRAMES {
            self.bytes -= self.frames.pop_front().unwrap().1;
            self.skipped += 1;
        }
        Ok(())
    }
    fn archive(&self, doc: &Value) -> Value {
        json!({"format":"pcbcraft.history/1","kind":doc["kind"],"name":doc["name"],
            "frames":self.frames.iter().map(|(f,_)|f).collect::<Vec<_>>()})
    }
    fn status(&self) -> Value {
        let frames = self
            .frames
            .iter()
            .map(|(row, _)| {
                json!({
                    "revision":row["revision"],"action":row["action"],"count":row["count"],
                    "face":row["face"],"time":row["time"]
                })
            })
            .collect::<Vec<_>>();
        json!({"frames":frames,"paused":self.paused,"bytes":self.bytes,"skipped":self.skipped,"last_error":self.last_error})
    }
}
impl Timeline {
    pub fn active(&self) -> bool {
        !self.tracks.is_empty()
    }
    pub fn update(&mut self, method: &str, workspace: &Value) {
        let Some(docs) = workspace["documents"].as_array() else {
            return;
        };
        self.tracks.retain(|id, track| {
            let Some(doc) = docs.iter().find(|d| d["id"] == *id) else {
                return false;
            };
            if let Err(e) = track.capture(method, doc) {
                // A capture failure must never make the user retry a committed edit.
                eprintln!("设计修改已生效，录制暂停 {e}");
                track.last_error = Some(e);
                track.paused = true;
            }
            true
        });
    }
    pub fn request(
        &mut self,
        method: &str,
        p: &Value,
        doc: Option<&Value>,
    ) -> Result<Value, String> {
        if method == "history.video" && p.get("archive").is_some() {
            let path = Path::new(text(p, "archive")?);
            if fs::metadata(path).map_err(|e| e.to_string())?.len() > 34 * 1024 * 1024 {
                return Err("记录文件超过 34 MiB".into());
            }
            let archive = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            return video(p, &archive);
        }
        let doc = doc.ok_or("缺少文档")?;
        let id = text(doc, "id")?;
        if method == "history.start" {
            if self.tracks.contains_key(id) {
                return Err("该文档已经开始录制，重新开始前请先导出并清除记录".into());
            }
            if !matches!(doc["kind"].as_str(), Some("sch" | "pcb")) {
                return Err("录制仅适用于原理图或板图".into());
            }
            let mut options = json!({"width":1280,"height":720});
            for key in ["width", "height", "theme", "mirrored", "layers", "labels"] {
                if let Some(v) = p.get(key) {
                    options[key] = v.clone();
                }
            }
            let mut track = Track {
                frames: VecDeque::new(),
                bytes: 0,
                skipped: 0,
                paused: false,
                options,
                last_error: None,
            };
            track.capture("history.start", doc)?;
            self.tracks.insert(id.into(), track);
        }
        if method == "history.clear" {
            return Ok(json!({"cleared":self.tracks.remove(id).is_some()}));
        }
        let track = self
            .tracks
            .get_mut(id)
            .ok_or("请先在同一批处理中启动 history.start")?;
        match method {
            "history.start" | "history.list" => {}
            "history.pause" => track.paused = true,
            "history.resume" => {
                track.paused = false;
                if let Err(e) = track.capture("history.resume", doc) {
                    track.paused = true;
                    return Err(e);
                }
                track.last_error = None;
            }
            "history.export" => {
                let path = Path::new(text(p, "path")?);
                operations::store(path, &track.archive(doc))?;
                return Ok(
                    json!({"path":path,"frames":track.frames.len(),"skipped":track.skipped}),
                );
            }
            "history.video" => return video(p, &track.archive(doc)),
            _ => return Err(format!("未知记录操作 {method}")),
        }
        Ok(track.status())
    }
}

fn video(p: &Value, archive: &Value) -> Result<Value, String> {
    if archive["format"] != "pcbcraft.history/1"
        || !matches!(archive["kind"].as_str(), Some("sch" | "pcb"))
    {
        return Err("不支持的记录格式".into());
    }
    let frames = archive["frames"]
        .as_array()
        .filter(|fs| (1..=MAX_FRAMES).contains(&fs.len()))
        .ok_or("无效的记录帧数")?;
    let output = Path::new(text(p, "path")?);
    let ext = output
        .extension()
        .and_then(|s| s.to_str())
        .ok_or("缺少视频扩展名")?;
    let codec = match ext {
        "mp4" => "libx264",
        "webm" => "libvpx-vp9",
        _ => return Err("视频输出仅支持 .mp4 或 .webm".into()),
    };
    if output.symlink_metadata().is_ok() {
        return Err("视频已存在".into());
    }
    let fps = p
        .get("fps")
        .map_or(Some(24), Value::as_u64)
        .filter(|v| (1..=60).contains(v))
        .ok_or("fps 范围为 1 到 60")?;
    let seconds = p
        .get("seconds")
        .map_or(Some(1.), Value::as_f64)
        .filter(|v| (0.1..=10.).contains(v))
        .ok_or("每帧停留时间需在 0.1 到 10 秒之间")?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dir = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let mut total = 0;
    for (i, frame) in frames.iter().enumerate() {
        let raw = text(frame, "image")?
            .strip_prefix(JPEG)
            .ok_or("仅接受内嵌 JPEG")?;
        let data = STANDARD.decode(raw).map_err(|e| e.to_string())?;
        total += data.len();
        if !data.starts_with(&[255, 216, 255]) || total > MAX_BYTES || !frame["revision"].is_u64() {
            return Err("记录图像或修订号无效".into());
        }
        let mut f =
            fs::File::create(dir.path().join(format!("{i:04}.jpg"))).map_err(|e| e.to_string())?;
        f.write_all(&data).map_err(|e| e.to_string())?;
    }
    let stage = dir.path().join(format!("review.{ext}"));
    let filter = format!(
        "scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2,fps={fps}"
    );
    encode(
        encode_cmd()
            .args([
                "-f",
                "image2",
                "-framerate",
                &(1. / seconds).to_string(),
                "-c:v",
                "mjpeg",
                "-i",
            ])
            .arg(dir.path().join("%04d.jpg"))
            .args(["-vf", &filter, "-c:v", codec, "-pix_fmt", "yuv420p"])
            .arg(&stage),
    )?;
    fs::hard_link(stage, output).map_err(|e| e.to_string())?;
    Ok(json!({"path":output,"frames":frames.len(),"fps":fps,"seconds_per_frame":seconds}))
}
