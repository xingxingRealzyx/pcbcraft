//! Shared multi-document editor used by the desktop, CLI and agent adapters.
mod application;
mod array_placements;
mod board;
pub mod catalog;
mod channels;
mod circuit;
mod clipboard;
mod compare;
mod connectivity;
pub mod desktop;
mod engineering;
pub(crate) mod pad_polygon;
mod pair_path;
mod panel;
mod parts;
pub(crate) mod paste;
mod plot;
pub mod preferences;
pub mod requirements;
mod routing;
mod rule_import;
pub mod stackup;
pub use board::{publish_directory, validate_manufacturing};
mod exchange;
pub use exchange::netlist as sheet_netlist;
mod geometry;
/// Board-space vertices shared by DRC and external electromagnetic analysis.
pub fn polygon_pad_vertices(pad: &serde_json::Value) -> Result<Vec<[i64; 2]>, String> {
    let width = pad["w"].as_i64().ok_or("缺少焊盘宽度")?;
    let height = pad["h"].as_i64().ok_or("缺少焊盘高度")?;
    pad_polygon::validate(pad, width, height)?;
    geometry::pad_polygon(pad).ok_or_else(|| "多边形焊盘坐标无效".into())
}
mod obligations;
mod storage;
mod workbench;
mod workflow;
pub use obligations::infer as verification_obligations;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
pub use storage::{
    DesignFile, ProjectLinks, read_design, write_design, write_new_document, write_project_document,
};
use uuid::Uuid;
pub use workflow::validate_task_policy;

/// Restore omitted native pour caches without recording an editor operation.
///
/// A project member leaves `filled` set on each previously filled zone and
/// omits `filled_polygons`. Rebuild the full scene for priority and clearance
/// calculations, then apply only the requested fills, all or none. An empty
/// polygon array is a valid retained result, distinct from an omitted field.
/// The project reader must check its original content digest after rebuilding.
pub fn rebuild_pours(data: &mut Value) -> Result<(), String> {
    let requested = data["objects"]
        .as_array()
        .ok_or("文档 data.objects 必须是数组")?
        .iter()
        .enumerate()
        .filter(|(_, o)| {
            o["type"] == "zone" && o["filled"] == true && o.get("filled_polygons").is_none()
        })
        .map(|(i, o)| Ok((i, text(o, "id")?.to_owned())))
        .collect::<Result<Vec<_>, String>>()?;
    if requested.is_empty() {
        return Ok(());
    }
    if data.get("imported_kicad").is_some() {
        return Err("导入文档必须保留原始铜区数据".into());
    }
    geometry::check_storage("pcb", data)?;
    let mut rebuilt = data.clone();
    engineering::refill(&mut rebuilt)?;
    let mut zones = rebuilt["objects"]
        .as_array_mut()
        .ok_or("重铺结果缺少图元")?
        .iter_mut()
        .filter(|o| o["type"] == "zone")
        .map(|o| Ok((text(o, "id")?.to_owned(), o)))
        .collect::<Result<std::collections::HashMap<_, _>, String>>()?;
    let restored = requested
        .into_iter()
        .map(|(index, key)| {
            let zone = zones
                .remove(&key)
                .ok_or_else(|| format!("无法重建铜区 {key}"))?;
            if !zone["filled_polygons"].is_array() {
                return Err(format!("重建铜区 {key} 未产生几何数据"));
            }
            Ok((index, zone.take()))
        })
        .collect::<Result<Vec<_>, String>>()?;
    for (index, zone) in restored {
        data["objects"][index] = zone;
    }
    Ok(())
}

/// Mounted body (local centre and size, nm), shared by DRC and renderers.
/// The back-face reflection is included. Callers only apply yaw and translation.
pub fn footprint_body(o: &Value) -> Option<([i64; 2], [i64; 2])> {
    geometry::local_body(o)
}

/// Validate a complete rule snapshot without creating a board.
pub fn validate_routing_rules(rules: &Value, layer_count: usize) -> Result<(), String> {
    if !(2..=64).contains(&layer_count) || layer_count % 2 != 0 {
        return Err("需要 2 至 64 偶数层".into());
    }
    engineering::validate_rules(rules, &stackup::canonical(layer_count))
}

pub(super) fn extension(kind: &str) -> Result<&'static str, String> {
    match kind {
        "sch" => Ok("SchDoc"),
        "schlib" => Ok("SchLib"),
        "pcb" => Ok("PcbDoc"),
        "pcblib" => Ok("PcbLib"),
        "libpkg" => Ok("LibPkg"),
        "intlib" => Ok("IntLib"),
        "dblib" => Ok("DbLib"),
        _ => Err(format!("未知文档类型：{kind}")),
    }
}

fn text<'a>(params: &'a Value, field: &str) -> Result<&'a str, String> {
    params[field]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("{field} 需要非空字符串"))
}

#[derive(Clone, Debug)]
enum HistoryEntry {
    Native(Value),
    KiCad(Arc<str>),
}

#[derive(Debug)]
struct Document {
    id: String,
    path: Option<PathBuf>,
    file: DesignFile,
    // None distinguishes never-saved tabs from clean on-disk documents.
    saved_data: Option<Value>,
    saved_revision: Option<u64>,
    disk: Option<Vec<u8>>,
    board_digest: Option<[u8; 32]>,
    // For a KiCad board the source is authoritative. History retains this compact
    // representation rather than duplicating the much larger render projection.
    kicad_source: Option<Arc<str>>,
    saved_kicad: Option<Arc<str>>,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    read_only: bool,
}

impl Document {
    fn preview_copy(&self) -> Self {
        Document {
            id: self.id.clone(),
            path: self.path.clone(),
            file: self.file.clone(),
            kicad_source: self.kicad_source.clone(),
            board_digest: self.board_digest,
            read_only: self.read_only,
            saved_data: None,
            saved_revision: None,
            saved_kicad: None,
            disk: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    fn dirty(&self) -> bool {
        if let (Some(source), Some(saved)) = (&self.kicad_source, &self.saved_kicad) {
            return !Arc::ptr_eq(source, saved) && source != saved;
        }
        !self.read_only && self.saved_data.as_ref() != Some(&self.file.data)
    }

    fn snapshot(&self) -> Value {
        json!({"id":self.id,"path":self.path,"name":self.file.name,"kind":self.file.kind,
            "revision":self.file.revision,"read_only":self.read_only,"dirty":self.dirty(),
            "can_undo":!self.undo.is_empty(),"can_redo":!self.redo.is_empty(),"data":self.file.data})
    }

    fn revision_check(&self, p: &Value) -> Result<(), String> {
        if let Some(expected) = p.get("expected_revision") {
            let expected = expected.as_u64().ok_or("expected_revision 需要非负整数")?;
            if self.file.revision != expected {
                return Err(format!(
                    "修订冲突：期望 {expected}，当前 {}",
                    self.file.revision
                ));
            }
        }
        Ok(())
    }

    fn writable(&self) -> Result<(), String> {
        if !self.read_only {
            return Ok(());
        }
        let reason = self.file.data["read_only_reason"]
            .as_str()
            .unwrap_or("此文档为只读");
        Err(format!("{}：{reason}", self.file.name))
    }

    fn save_path(&self, p: &Value, as_new: bool) -> Result<PathBuf, String> {
        let supplied = if p.get("path").is_some() {
            Some(PathBuf::from(text(p, "path")?))
        } else {
            None
        };
        if as_new && supplied.is_none() {
            return Err("另存为需要目标路径".into());
        }
        let mut path = supplied
            .or_else(|| self.path.clone())
            .ok_or("首次保存需要目标路径")?;
        let kicad = self.kicad_source.is_some();
        let ext = if kicad {
            "kicad_pcb"
        } else {
            extension(&self.file.kind)?
        };
        if path.extension().is_none() {
            path.set_extension(ext);
        }
        let actual = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        if kicad && !actual.eq_ignore_ascii_case(ext) {
            return Err("KiCad 板文件应保存为 .kicad_pcb".into());
        }
        if !actual.eq_ignore_ascii_case(ext) && !actual.eq_ignore_ascii_case("json") {
            return Err(format!("{} 文档应保存为 .{ext} 或 .json", self.file.kind));
        }
        storage::resolved(&path)
    }

    /// Apply native-format edits before presenting either their preview or their committed state.
    fn prepare_change(&self, candidate: Value) -> Result<(Value, Option<String>), String> {
        if let Some(source) = &self.kicad_source {
            let edited = crate::kicad_edit::apply(source, &self.file.data, &candidate)?;
            if edited == **source {
                return Ok((self.file.data.clone(), Some(edited)));
            }
            let path = self.path.as_deref().ok_or("缺少 KiCad 文件路径")?;
            let file = project_board(path, &edited)?;
            Ok((file.data, Some(edited)))
        } else {
            geometry::check_storage(&self.file.kind, &candidate)?;
            let mut candidate = candidate;
            if self.file.kind == "pcb" {
                engineering::refill(&mut candidate)?;
            }
            Ok((candidate, None))
        }
    }

    fn replace(&mut self, new_data: Value) -> Result<(), String> {
        if self.file.data == new_data {
            return Ok(());
        }
        self.writable()?;
        let (data, source) = self.prepare_change(new_data)?;
        self.publish_change(data, source)
    }

    fn publish_change(&mut self, data: Value, source: Option<String>) -> Result<(), String> {
        let next = self.file.revision.checked_add(1).ok_or("修订号已耗尽")?;
        let prior = match source {
            Some(text) => {
                if self.kicad_source.as_deref() == Some(&text) {
                    return Ok(());
                }
                let old = self
                    .kicad_source
                    .replace(text.into())
                    .expect("KiCad history");
                self.file.data = data;
                HistoryEntry::KiCad(old)
            }
            None => HistoryEntry::Native(std::mem::replace(&mut self.file.data, data)),
        };
        self.undo.push(prior);
        self.redo.clear();
        self.file.revision = next;
        Ok(())
    }

    fn step_history(&mut self, redo: bool) -> Result<(), String> {
        self.writable()?;
        let next = self.file.revision.checked_add(1).ok_or("修订号已耗尽")?;
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let prior = from.last().ok_or(if redo {
            "没有可重做的操作"
        } else {
            "没有可撤销的操作"
        })?;
        let current = match prior {
            HistoryEntry::KiCad(source) => {
                let path = self.path.as_deref().ok_or("缺少 KiCad 文件路径")?;
                let data = project_board(path, source)?.data;
                let current = self
                    .kicad_source
                    .replace(Arc::clone(source))
                    .expect("KiCad history");
                self.file.data = data;
                from.pop();
                HistoryEntry::KiCad(current)
            }
            HistoryEntry::Native(_) => {
                let Some(HistoryEntry::Native(data)) = from.pop() else {
                    unreachable!()
                };
                HistoryEntry::Native(std::mem::replace(&mut self.file.data, data))
            }
        };
        to.push(current);
        self.file.revision = next;
        Ok(())
    }
}

fn project_board(path: &Path, source: &str) -> Result<DesignFile, String> {
    serde_json::from_value(crate::kicad_design::read(path, source)?)
        .map_err(|e| format!("KiCad 导入失败：{e}"))
}

/// One user's in-memory workspace. Keep this instance alive between requests.
#[derive(Debug, Default)]
pub struct DesignSession {
    library_home: Option<PathBuf>,
    docs: Vec<Document>,
    tasks: std::collections::HashMap<String, workflow::Task>,
    active: Option<String>,
    clipboard: Option<clipboard::Clipboard>,
    // Order workspace snapshots even when responses cross on the desktop IPC.
    request_sequence: u64,
}

/// Run expensive read-only computations against a revision snapshot after
/// releasing the desktop edit lock. The caller can reject stale reports.
#[derive(Debug)]
pub struct BoardInspection {
    doc: Document,
    method: String,
    params: Value,
}
impl BoardInspection {
    pub fn run(mut self) -> Result<Value, String> {
        match self.method.as_str() {
            "board.width_review"
            | "board.routing_plan"
            | "board.routing_report"
            | "board.routing_audit"
            | "board.impedance"
            | "board.width_trial"
            | "board.optimize_power"
            | "board.reroute_track"
            | "board.beautify"
            | "board.optimize_topology"
            | "board.route_pair"
            | "board.route_bus" => engineering::request(&mut self.doc, &self.method, &self.params),
            "board.pair_path" => pair_path::request(&self.doc, &self.params),
            "board.simulate" => engineering::simulate(&self.doc, &self.params),
            "document.validate" => engineering::drc(&self.doc),
            "board.connectivity" => connectivity::request(&self.doc),
            "board.drc" => board::request(&self.doc, &self.method, &self.params),
            _ => Err("未知的板检查".into()),
        }
    }
}

/// Isolated computation for a potentially expensive desktop edit. Keep
/// live history and disk state out of the worker.
#[derive(Debug)]
pub struct BoardOptimization {
    method: &'static str,
    doc: Document,
    params: Value,
}
#[derive(Debug)]
pub struct BoardEdit {
    doc: Document,
    report: Value,
    revision: u64,
}
pub type PowerOptimization = BoardOptimization;
pub type PowerEdit = BoardEdit;
impl BoardOptimization {
    pub fn run(mut self) -> Result<BoardEdit, String> {
        let revision = self.doc.file.revision;
        let report = engineering::request(&mut self.doc, self.method, &self.params)?;
        Ok(BoardEdit {
            doc: self.doc,
            report,
            revision,
        })
    }
}

/// An isolated drag preview, ready to solve after releasing the editor lock.
#[derive(Debug)]
pub struct DragPreview {
    doc: Document,
    params: Value,
}

impl DragPreview {
    pub fn run(mut self) -> Result<Value, String> {
        routing::drag::request(&mut self.doc, &self.params)
    }
}

/// An isolated route preview, ready to solve after releasing the editor lock.
#[derive(Debug)]
pub struct RoutePreview {
    doc: Document,
    params: Value,
}

impl RoutePreview {
    pub fn run(mut self) -> Result<Value, String> {
        routing::request(&mut self.doc, &self.params)
    }
}

impl DesignSession {
    /// Take the document data needed by a library query without retaining
    /// editor history or a lock during disk and network access.
    pub fn parts_snapshot(&self, params: &Value) -> Result<Self, String> {
        let mut session = Self {
            library_home: self.library_home.clone(),
            ..Self::default()
        };
        if self.active.is_some() || params.get("document_id").is_some() {
            let doc = &self.docs[self.index(params, false)?];
            doc.revision_check(params)?;
            session.active = Some(doc.id.clone());
            session.docs.push(doc.preview_copy());
        }
        Ok(session)
    }

    /// An isolated profile for embedding and test fixtures. Production desktop
    /// and CLI requests cannot select or switch this directory.
    #[doc(hidden)]
    pub fn with_library_home(home: PathBuf) -> Self {
        Self {
            library_home: Some(home),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn open_paths(&self) -> (Vec<PathBuf>, Option<PathBuf>) {
        let paths = self.docs.iter().filter_map(|d| d.path.clone()).collect();
        let active = self
            .docs
            .iter()
            .find(|d| Some(d.id.as_str()) == self.active.as_deref())
            .and_then(|d| d.path.clone());
        (paths, active)
    }
    /// Borrow the complete native envelope, including preserved extension fields.
    pub fn native_file(&self, document_id: &str) -> Result<&DesignFile, String> {
        let doc = self
            .docs
            .iter()
            .find(|doc| doc.id == document_id)
            .ok_or("找不到已打开文档")?;
        if doc.kicad_source.is_some() || doc.file.data.get("imported_kicad").is_some() {
            return Err("此操作仅适用于原生文档".into());
        }
        Ok(&doc.file)
    }

    #[must_use]
    pub fn has_unsaved(&self) -> bool {
        self.docs.iter().any(Document::dirty)
    }

    #[must_use]
    pub fn workspace(&self) -> Value {
        json!({"active":self.active,"sequence":self.request_sequence,"documents":self.docs.iter().map(Document::snapshot).collect::<Vec<_>>()})
    }

    /// Whether a headless driver would target a board under review. The
    /// desktop owner can still edit it, which invalidates the old review.
    #[must_use]
    pub fn task_in_progress(&self, params: &Value) -> bool {
        params["document_id"]
            .as_str()
            .or(self.active.as_deref())
            .is_some_and(|id| self.tasks.contains_key(id))
            || params["board_id"]
                .as_str()
                .is_some_and(|id| self.tasks.contains_key(id))
    }

    fn activate(&mut self, idx: usize, include_documents: bool) -> Value {
        self.active = Some(self.docs[idx].id.clone());
        if include_documents {
            self.workspace()
        } else {
            json!({"active":self.active})
        }
    }

    fn index(&self, p: &Value, use_id: bool) -> Result<usize, String> {
        let field = p
            .get("document_id")
            .or_else(|| if use_id { p.get("id") } else { None });
        let id = if let Some(v) = field {
            v.as_str().ok_or("文档 id 需要字符串")?
        } else {
            self.active.as_deref().ok_or("没有活动文档")?
        };
        self.docs
            .iter()
            .position(|d| d.id == id)
            .ok_or_else(|| format!("找不到打开的文档：{id}"))
    }

    fn new_document(&mut self, p: &Value) -> Result<(), String> {
        let kind = text(p, "kind")?;
        let ext = extension(kind)?;
        if kind == "intlib" {
            return Err("集成库产物必须从 LibPkg 编译".into());
        }
        let mut name = if p.get("name").is_some() {
            text(p, "name")?.trim().to_owned()
        } else {
            (1..=self.docs.len() + 1)
                .map(|n| format!("Untitled{n}.{ext}"))
                .find(|s| !self.docs.iter().any(|d| d.file.name == *s))
                .ok_or("未能分配文档名称")?
        };
        if name.contains(['/', '\\', '\0']) || name == "." || name == ".." {
            return Err("文档名不应包含路径".into());
        }
        if !name
            .to_ascii_lowercase()
            .ends_with(&format!(".{}", ext.to_ascii_lowercase()))
        {
            name.push('.');
            name.push_str(ext);
        }
        let id = Uuid::now_v7().to_string();
        let mut data = json!({"objects":[]});
        if matches!(kind, "sch" | "pcb") {
            data["design_id"] = json!(id);
        }
        if kind == "pcb" {
            // New native boards use the versioned built-in rules file. Existing
            // boards retain their saved rules when opened.
            data["rules"] =
                serde_json::from_str::<Value>(include_str!("../../../rules/default.json"))
                    .map_err(|error| format!("内置规则文件无效：{error}"))?["rules"]
                    .clone();
            stackup::configure(&mut data, p)?;
            geometry::check_storage(kind, &data)?;
        } else if ["layer_count", "layers", "board_thickness_nm"]
            .iter()
            .any(|k| p.get(*k).is_some())
        {
            return Err("只有 PCB 可指定叠层".into());
        }
        if kind == "libpkg" {
            data["sources"] = json!([]);
        }
        self.docs.push(Document {
            id: id.clone(),
            path: None,
            file: DesignFile::new(kind, name, data),
            saved_data: None,
            saved_revision: None,
            disk: None,
            board_digest: None,
            kicad_source: None,
            saved_kicad: None,
            undo: vec![],
            redo: vec![],
            read_only: false,
        });
        self.active = Some(id);
        Ok(())
    }

    fn open(&mut self, p: &Value) -> Result<(), String> {
        let path = Path::new(text(p, "path")?)
            .canonicalize()
            .map_err(|e| format!("无法打开文件：{e}"))?;
        let existing = self
            .docs
            .iter()
            .position(|d| d.path.as_ref() == Some(&path));
        if let Some(index) = existing {
            let d = &self.docs[index];
            // Refresh a clean externally changed board; unsaved edits remain authoritative.
            let needs_refresh = if d.read_only || (d.kicad_source.is_some() && !d.dirty()) {
                if let Some(digest) = d.board_digest {
                    board::digest(&path)? != digest
                } else {
                    std::fs::read(&path).map_err(|e| e.to_string())?.as_slice()
                        != d.disk.as_deref().unwrap_or_default()
                }
            } else {
                false
            };
            if !needs_refresh {
                self.active = Some(d.id.clone());
                return Ok(());
            }
        }
        let kicad = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("kicad_pcb"));
        let (mut file, disk, board_digest, kicad_source) = if kicad {
            let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let digest: [u8; 32] = Sha256::digest(raw.as_bytes()).into();
            let (file, source) = match crate::kicad_edit::prepare(&raw) {
                Ok(source) => (
                    project_board(&path, &source)?,
                    Some(Arc::<str>::from(source)),
                ),
                Err(reason) => {
                    // A board with ambiguous IDs can still be viewed, but targeting one of
                    // those IDs must not silently change a different entity.
                    let mut file = project_board(&path, &raw)?;
                    file.data["read_only_reason"] = json!(reason);
                    (file, None)
                }
            };
            (file, raw.into_bytes(), Some(digest), source)
        } else {
            let (file, bytes) = storage::read_with_bytes(&path)?;
            (file, bytes, None, None)
        };
        let read_only = file.kind == "intlib" || (kicad && kicad_source.is_none());
        let saved_data = (!read_only && !kicad).then(|| file.data.clone());
        if let Some(index) = existing.filter(|_| kicad) {
            file.revision = self.docs[index]
                .file
                .revision
                .checked_add(1)
                .ok_or("修订号已耗尽")?;
        }
        let id = existing.map_or_else(|| Uuid::now_v7().to_string(), |i| self.docs[i].id.clone());
        let loaded = Document {
            id: id.clone(),
            path: Some(path),
            saved_revision: saved_data.as_ref().map(|_| file.revision),
            file,
            saved_data,
            disk: Some(disk),
            board_digest,
            saved_kicad: kicad_source.clone(),
            kicad_source,
            undo: vec![],
            redo: vec![],
            read_only,
        };
        if let Some(i) = existing {
            self.docs[i] = loaded;
        } else {
            self.docs.push(loaded);
        }
        self.active = Some(id);
        Ok(())
    }

    fn save(&mut self, idx: usize, p: &Value, as_new: bool) -> Result<(), String> {
        let d = &self.docs[idx];
        d.writable()?;
        let dest = d.save_path(p, as_new)?;
        if self
            .docs
            .iter()
            .enumerate()
            .any(|(i, d)| i != idx && d.path.as_ref() == Some(&dest))
        {
            return Err("目标已在其他标签页中打开".into());
        }
        let new_path = d.path.as_ref() != Some(&dest);
        let previous;
        let expected = if !new_path {
            d.disk.as_deref()
        } else if dest.try_exists().map_err(|e| e.to_string())? {
            if p.get("overwrite").and_then(Value::as_bool) != Some(true) {
                return Err("目标文件已存在；明确选择覆盖或使用新文件名".into());
            }
            previous = std::fs::read(&dest).map_err(|e| e.to_string())?;
            Some(previous.as_slice())
        } else {
            None
        };
        if let Some(source) = &d.kicad_source {
            let name = dest
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or("无法读取目标文件名")?
                .to_owned();
            let revision = if new_path {
                d.file.revision.checked_add(1).ok_or("修订号已耗尽")?
            } else {
                d.file.revision
            };
            storage::persist_bytes(&dest, source.as_bytes(), expected)?;
            let disk = source.as_bytes().to_vec();
            let saved = Arc::clone(source);
            let d = &mut self.docs[idx];
            d.file.name = name;
            d.file.revision = revision;
            d.file.data["source_path"] = json!(dest);
            d.path = Some(dest);
            d.saved_kicad = Some(saved);
            d.board_digest = Some(Sha256::digest(&disk).into());
            d.disk = Some(disk);
            return Ok(());
        }
        let mut file = d.file.clone();
        if new_path {
            file.name = dest
                .file_name()
                .and_then(|f| f.to_str())
                .ok_or("无法读取目标文件名")?
                .into();
        }
        // Relative source entries are interpreted against the containing package.
        // Rebase history as well so that undo after Save As still resolves them.
        let rebase = matches!(d.file.kind.as_str(), "libpkg" | "dblib") && new_path;
        let history = if rebase {
            let from = d.path.as_deref().and_then(Path::parent);
            let into = dest.parent().ok_or("缺少目标目录")?;
            rebase_sources(&mut file.data, from, into)?;
            let rebase_stack = |states: &[HistoryEntry]| -> Result<Vec<HistoryEntry>, String> {
                let mut result = states.to_vec();
                for state in &mut result {
                    if let HistoryEntry::Native(data) = state {
                        rebase_sources(data, from, into)?;
                    }
                }
                Ok(result)
            };
            Some((rebase_stack(&d.undo)?, rebase_stack(&d.redo)?))
        } else {
            None
        };
        // Renaming/rebasing is visible to agents just like other changes.
        if file.name != d.file.name || file.data != d.file.data {
            file.revision = file.revision.checked_add(1).ok_or("修订号已耗尽")?;
        }
        let disk = storage::persist_as(&dest, &file, expected, !new_path)?;
        let d = &mut self.docs[idx];
        d.path = Some(dest);
        if let Some((undo, redo)) = history {
            (d.undo, d.redo) = (undo, redo);
        }
        d.file = file;
        d.saved_data = Some(d.file.data.clone());
        d.saved_revision = Some(d.file.revision);
        d.disk = Some(disk);
        Ok(())
    }

    // Dirty source tabs are authoritative for this session. Clean tabs continue
    // to use disk, including changes a different program has saved since open.
    fn read_library_source(&self, path: &Path) -> Result<DesignFile, String> {
        let resolved = storage::resolved(path)?;
        if let Some(doc) = self.docs.iter().find(|d| {
            d.path.as_deref() == Some(resolved.as_path())
                && matches!(d.file.kind.as_str(), "schlib" | "pcblib")
                && d.dirty()
        }) {
            return Ok(doc.file.clone());
        }
        read_design(&resolved)
    }

    fn library(&mut self, method: &str, p: &Value) -> Result<Value, String> {
        let idx = if self.active.is_some() || p.get("document_id").is_some() {
            Some(self.index(p, false)?)
        } else {
            None
        };
        let empty = Value::Null;
        let (kind, data, path) = if let Some(i) = idx {
            let d = &self.docs[i];
            d.revision_check(p)?;
            (d.file.kind.as_str(), &d.file.data, d.path.as_deref())
        } else {
            ("", &empty, None)
        };
        let response =
            crate::library::request_with_sources(method, p, kind, data, path, &|source| {
                self.read_library_source(source)
            })?;
        if let Some(data) = response.updated_data {
            self.docs[idx.ok_or("没有活动文档")?].replace(data)?;
        }
        Ok(response.value)
    }

    fn validate(&self, idx: usize, p: &Value) -> Result<Value, String> {
        let d = &self.docs[idx];
        if d.file.kind == "libpkg" {
            let index = crate::library::request_with_sources(
                "library.validate",
                p,
                "libpkg",
                &d.file.data,
                d.path.as_deref(),
                &|source| self.read_library_source(source),
            )?
            .value;
            return Ok(json!({"document_id":d.id,"revision":d.file.revision,
                                "valid":index["can_compile"],"diagnostics":index["diagnostics"]}));
        }
        if d.file.kind == "pcb" && d.kicad_source.is_none() {
            return engineering::drc(d);
        }
        Ok(geometry::validate(&d.id, &d.file))
    }

    pub fn is_native_board(&self, p: &Value) -> bool {
        self.index(p, false)
            .is_ok_and(|i| self.docs[i].file.kind == "pcb" && self.docs[i].kicad_source.is_none())
    }

    pub fn prepare_power_optimization(&self, params: Value) -> Result<PowerOptimization, String> {
        self.prepare_optimization("board.optimize_power", params)
    }

    pub fn prepare_optimization(
        &self,
        method: &str,
        params: Value,
    ) -> Result<BoardOptimization, String> {
        let method = match method {
            "board.optimize_power" => "board.optimize_power",
            "board.width_trial" => "board.width_trial",
            "board.reroute_track" => "board.reroute_track",
            "board.beautify" => "board.beautify",
            "board.optimize_topology" => "board.optimize_topology",
            "board.route_pair" => "board.route_pair",
            "board.route_bus" => "board.route_bus",
            _ => return Err("不支持的优化操作".into()),
        };
        if params["preview"] != false {
            return Err("请通过只读检查准备预览".into());
        }
        let d = &self.docs[self.index(&params, false)?];
        d.writable()?;
        d.revision_check(&params)?;
        Ok(BoardOptimization {
            method,
            doc: d.preview_copy(),
            params,
        })
    }

    pub fn apply_power_optimization(&mut self, edit: PowerEdit) -> Result<Value, String> {
        self.apply_board_edit(edit)
    }

    pub fn apply_board_edit(&mut self, edit: BoardEdit) -> Result<Value, String> {
        let i = self.index(&json!({"document_id":edit.doc.id}), false)?;
        let d = &mut self.docs[i];
        d.writable()?;
        d.revision_check(&json!({"expected_revision":edit.revision}))?;
        self.request_sequence = self.request_sequence.saturating_add(1);
        if edit.report["committed"] == true {
            d.publish_change(edit.doc.file.data, None)?;
        }
        Ok(edit.report)
    }

    pub fn prepare_inspection(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<BoardInspection, String> {
        if !(matches!(
            method,
            "board.connectivity"
                | "board.drc"
                | "document.validate"
                | "board.simulate"
                | "board.pair_path"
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
        ) && params["preview"] == true))
        {
            return Err("仅支持只读板检查".into());
        }
        let d = &self.docs[self.index(&params, false)?];
        if method == "document.validate" && (d.file.kind != "pcb" || d.kicad_source.is_some()) {
            return Err("仅支持原生板".into());
        }
        d.revision_check(&params)?;
        self.request_sequence = self.request_sequence.saturating_add(1);
        Ok(BoardInspection {
            doc: d.preview_copy(),
            method: method.into(),
            params,
        })
    }

    /// Capture only the board and its project context. History and saved copies
    /// stay with the editor. A release must still check the live revision.
    pub fn prepare_drag_preview(&mut self, params: Value) -> Result<DragPreview, String> {
        if params["preview"] != true {
            return Err("仅可为拖动预览创建快照".into());
        }
        self.request_sequence = self.request_sequence.saturating_add(1);
        let d = &self.docs[self.index(&params, false)?];
        d.revision_check(&params)?;
        d.writable()?;
        let doc = d.preview_copy();
        Ok(DragPreview { doc, params })
    }

    /// Capture a revision for route preview without holding the live editor lock.
    pub fn prepare_route_preview(&mut self, params: Value) -> Result<RoutePreview, String> {
        if params["preview"] != true {
            return Err("仅可为布线预览创建快照".into());
        }
        self.request_sequence = self.request_sequence.saturating_add(1);
        let d = &self.docs[self.index(&params, false)?];
        d.revision_check(&params)?;
        d.writable()?;
        Ok(RoutePreview {
            doc: d.preview_copy(),
            params,
        })
    }

    /// Dispatch the common desktop and headless command contract.
    fn close_document(&mut self, idx: usize, discard: bool) -> Result<(), String> {
        if self.docs[idx].dirty() && !discard {
            return Err("文档有未保存的更改，请先保存或明确放弃".into());
        }
        let old = self.docs.remove(idx);
        self.tasks.remove(&old.id);
        if self.active.as_ref() == Some(&old.id) {
            self.active = self
                .docs
                .get(idx)
                .or_else(|| self.docs.last())
                .map(|d| d.id.clone());
        }
        Ok(())
    }

    fn list_objects(&self, idx: usize) -> Value {
        let d = &self.docs[idx];
        json!({"document_id":d.id,"revision":d.file.revision,"objects":d.file.data["objects"]})
    }

    fn get_object(&self, idx: usize, p: &Value) -> Result<Value, String> {
        let id = text(p, "id")?;
        let d = &self.docs[idx];
        let obj = d.file.data["objects"]
            .as_array()
            .and_then(|xs| xs.iter().find(|o| o["id"] == id))
            .ok_or("找不到对象")?;
        Ok(json!({"document_id":d.id,"revision":d.file.revision,"object":obj}))
    }

    fn export_board(&self, idx: usize, p: &Value) -> Result<Value, String> {
        let d = &self.docs[idx];
        if d.kicad_source.is_some() {
            return board::request(d, "board.export", p);
        }
        match parts::require(self, &d.file.kind, &d.file.data) {
            Ok(sources) => board::request_with_sources(d, "board.export", p, &sources),
            Err(reason) if p["format"] == "release" && p["preview"] == true => {
                let mut out = board::request(d, "board.export", p)?;
                out["ready"] = json!(false);
                out["parts_error"] = json!(reason);
                out["preview_sha256"] = Value::Null;
                let report = &mut out["manifest"]["inspection"];
                report["valid"] = json!(false);
                report["diagnostics"]
                    .as_array_mut()
                    .ok_or("缺少预检结果")?
                    .push(
                        json!({"code":"PARTS_OUTSIDE_LIBRARY","message":reason,"severity":"error"}),
                    );
                Ok(out)
            }
            Err(reason) => Err(reason),
        }
    }

    fn document_request(&mut self, method: &str, p: &Value) -> Result<Value, String> {
        let idx = self.index(
            p,
            matches!(
                method,
                "document.activate" | "document.close" | "document.get"
            ),
        )?;
        self.docs[idx].revision_check(p)?;
        match method {
            "task.create" | "task.auto" | "task.next" | "task.trial" | "task.review"
            | "task.adopt" | "task.cancel" | "task.checkpoint" | "task.resume" => {
                return workflow::request(&mut self.tasks, &mut self.docs[idx], method, p);
            }
            m if engineering::handles(m) => {
                return engineering::request(&mut self.docs[idx], method, p);
            }
            "board.stackup" | "board.set_stackup" => {
                return stackup::request(&mut self.docs[idx], method, p);
            }
            "board.simulate" => return engineering::simulate(&self.docs[idx], p),
            "board.array_placements" => {
                return array_placements::request(self, &self.docs[idx], p);
            }
            "board.pair_path" => return pair_path::request(&self.docs[idx], p),
            "board.panel" => return panel::request(self, &self.docs[idx], p),
            "document.compare" => return compare::request(self, &self.docs[idx], p),
            "sheet.model_preflight" => return circuit::preflight(&self.docs[idx], p),
            "sheet.model_coverage" => return circuit::coverage(self, &self.docs[idx], p),
            "board.connectivity" => return connectivity::request(&self.docs[idx]),
            "board.drag_tracks" => return routing::drag::request(&mut self.docs[idx], p),
            "board.route" => return routing::request(&mut self.docs[idx], p),
            "board.export" => return self.export_board(idx, p),
            "board.drc" => return board::request(&self.docs[idx], method, p),
            "document.import_rules" => return rule_import::request(&mut self.docs[idx], p),
            "document.get" => return Ok(self.docs[idx].snapshot()),
            "document.activate" => {
                return Ok(self.activate(idx, p["include_documents"] != false));
            }
            "document.close" => self.close_document(idx, p["discard"] == true)?,
            "document.save" | "document.save_as" => {
                self.save(idx, p, method == "document.save_as")?;
            }
            "document.undo" | "document.redo" => {
                self.docs[idx].step_history(method == "document.redo")?;
            }
            "document.validate" => return self.validate(idx, p),
            "object.list" => return Ok(self.list_objects(idx)),
            "object.get" => return self.get_object(idx, p),
            "document.configure" | "document.rules" | "object.add" | "object.add_many"
            | "object.update" | "object.update_many" | "object.remove" | "object.remove_many" => {
                let d = &mut self.docs[idx];
                d.writable()?;
                let mut result = d.file.data.clone();
                parts::check_edit(&d.file.kind, &d.file.data, method, p)?;
                geometry::edit(&d.file.kind, &mut result, method, p)?;
                d.replace(result)?;
            }
            _ => return Err(format!("未知方法：{method}")),
        }
        Ok(self.workspace())
    }

    #[allow(
        clippy::needless_pass_by_value,
        reason = "Owned JSON is the common IPC handler signature"
    )]
    pub fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.request_sequence = self.request_sequence.saturating_add(1);
        let p = &params;
        if !(p.is_object() || p.is_null()) {
            return Err("请求参数必须为 JSON 对象".into());
        }
        match method {
            "workspace.get" => return Ok(self.workspace()),
            "project.requirements" => return requirements::request(p),
            "preferences.get" | "preferences.set" | "preferences.reset" => {
                return preferences::request(method, p);
            }
            "document.clipboard_copy" | "document.clipboard_paste" => {
                return clipboard::request(self, method, p);
            }
            "sheet.channels" | "sheet.variants" => return channels::request(self, method, p),
            "edit.preview"
            | "document.summary"
            | "query.find"
            | "sheet.place_component"
            | "sheet.erc"
            | "sheet.simulate"
            | "sheet.netlist"
            | "sheet.eco"
            | "sheet.apply_eco"
            | "sheet.to_pcb"
            | "sheet.export"
            | "sheet.bom" => {
                return exchange::request(self, method, p);
            }
            s if s.starts_with("application.") => return application::request(self, method, p),
            s if s.starts_with("parts.") => return parts::request(self, method, p),
            "project.create" | "document.recover_copy" | "project.link_board" => {
                return workbench::request(self, method, p);
            }
            "document.new" => self.new_document(p)?,
            "document.open" => self.open(p)?,
            s if s.starts_with("library.")
                || s.starts_with("component.")
                || s.starts_with("database.") =>
            {
                return self.library(s, p);
            }
            _ => {
                return self.document_request(method, p);
            }
        }
        Ok(self.workspace())
    }
}

fn rebase_sources(data: &mut Value, from: Option<&Path>, into: &Path) -> Result<(), String> {
    if let Some(sources) = data["sources"].as_array_mut() {
        for source in sources {
            let entry = if source.is_string() {
                source
            } else {
                source.get_mut("path").ok_or("库源缺少路径")?
            };
            rebase_path(entry, from, into)?;
        }
    }
    if let Some(entry) = data.get_mut("connection").and_then(|c| c.get_mut("path")) {
        rebase_path(entry, from, into)?;
    }
    Ok(())
}

fn rebase_path(entry: &mut Value, from: Option<&Path>, into: &Path) -> Result<(), String> {
    let path = Path::new(entry.as_str().ok_or("无效的库路径")?);
    // Library commands create absolute references in an unsaved package.
    // Accept legacy relative inputs using the same cwd fallback as library resolution.
    let from = from.unwrap_or(Path::new("."));
    let absolute = std::path::absolute(from.join(path)).map_err(|error| error.to_string())?;
    let normalized = absolute.canonicalize().unwrap_or(absolute);
    let stored = normalized.strip_prefix(into).unwrap_or(&normalized);
    *entry = Value::String(stored.to_str().ok_or("无效的库路径")?.into());
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
fn legacy_objects(session: &mut DesignSession, objects: &Value) {
    let idx = session.index(&Value::Null, false).unwrap();
    let doc = &mut session.docs[idx];
    let mut data = doc.file.data.clone();
    geometry::edit(
        &doc.file.kind,
        &mut data,
        "object.add_many",
        &json!({"objects":objects}),
    )
    .unwrap();
    doc.replace(data).unwrap();
}
