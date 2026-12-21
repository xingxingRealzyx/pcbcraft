//! 格式读写：`.kicad_pcb` / `.kicad_sch` / Gerber X2 / Excellon。
//!
//! 目前实现的是 `.kicad_pcb` 的读（[`kicad`]）、写（[`kicad_write`]）
//! 与往返比对（[`roundtrip`]）。
//!
//! 每种格式实现同一组 trait。导入必须返回**降级报告**（FORMAT.md §7），
//! 不允许静默丢弃。
//!
//! 文档里频繁出现 `KiCad` 这类产品名，会被 `doc_markdown` 判成标识符，故此关闭。

#![allow(clippy::doc_markdown)]

use std::path::Path;

use pcb_ir::Document;
use thiserror::Error;

pub mod census;
pub mod kicad;
pub mod kicad_write;
pub mod roundtrip;
pub mod sexp;

/// 导入结果：文档 + 对账表 + 逐条降级说明。
#[derive(Debug)]
pub struct ImportReport {
    /// 解析出的文档。
    pub doc: Document,
    /// Board cross-section and fabrication metadata absent from the planar IR.
    pub physical: kicad::PhysicalBoard,
    /// Cached, layer-specific copper geometry from this source revision.
    pub zone_fills: Vec<pcb_ir::ZoneFill>,
    /// 元素对账表。`source == parsed + skipped + ignored` 必须成立。
    pub census: census::Census,
    /// 无法完整表达的内容，逐条列出。空表示无损。
    pub degradations: Vec<String>,
}

/// 读写的统一错误。
#[derive(Debug, Error)]
pub enum IoError {
    /// 该格式或版本尚未实现。
    #[error("格式未实现: {0}")]
    Unsupported(&'static str),
    /// 语法或语义解析失败。
    #[error("解析失败: {0}")]
    Parse(String),
    /// 底层 IO 错误。
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// 本 crate 的 Result 别名。
pub type Result<T> = std::result::Result<T, IoError>;

/// 读一个 `.kicad_pcb` 文件。
///
/// # Errors
/// 文件读失败返回 [`IoError::Io`]；内容解析失败返回 [`IoError::Parse`]。
pub fn read_kicad_pcb(path: &Path) -> Result<ImportReport> {
    let src = std::fs::read_to_string(path)?;
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unnamed");
    kicad::parse(&src, name)
}
