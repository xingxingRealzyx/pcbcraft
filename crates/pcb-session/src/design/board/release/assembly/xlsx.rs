//! Minimal single-sheet OOXML for the two fixed JLCPCB schemas. Use only
//! numeric cells and literal inline strings, never formulas or external links.
//! Fixed ZIP timestamps keep preview and publication byte-for-byte identical.
use serde_json::Value;
use std::{fs::File, io::Write, path::Path};
use zip::{CompressionMethod, DateTime, ZipWriter, write::SimpleFileOptions};

const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>"#;
const ROOT: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;
const SHEET: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const BOM: [(&str, &str); 5] = [
    ("Comment", "value"),
    ("Designator", "reference"),
    ("Footprint", "package"),
    ("Quantity", "qty"),
    ("嘉立创元件编号", "lcsc"),
];
const CPL: [(&str, &str); 7] = [
    ("Designator", "reference"),
    ("Footprint", "package"),
    ("Mid X", "x_mm"),
    ("Mid Y", "y_mm"),
    ("Layer", "side"),
    ("Rotation", "rotation"),
    ("Comment", "value"),
];

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn cell(zip: &mut ZipWriter<File>, pos: &str, s: &str) -> Result<(), String> {
    if s.encode_utf16().count() > 32_767
        || s.chars()
            .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
    {
        return Err(format!("XLSX 单元格 {pos} 含控制字符或超过长度限制"));
    }
    let safe = s
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    write!(
        zip,
        r#"<c r="{pos}" t="inlineStr"><is><t xml:space="preserve">{safe}</t></is></c>"#
    )
    .map_err(error)
}

fn workbook(
    dir: &Path,
    name: &str,
    columns: &[(&str, &str)],
    rows: &[Value],
) -> Result<(), String> {
    if rows.len() >= 1_048_576 {
        return Err("贴装位号超过单工作表行数限制".into());
    }
    let file = File::create(dir.join(format!("{name}.xlsx"))).map_err(error)?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default());
    let book = format!(
        r#"<workbook xmlns="{NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="{name}" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    for (entry, xml) in [
        ("[Content_Types].xml", TYPES),
        ("_rels/.rels", ROOT),
        ("xl/workbook.xml", &book),
        ("xl/_rels/workbook.xml.rels", SHEET),
    ] {
        zip.start_file(entry, options).map_err(error)?;
        zip.write_all(xml.as_bytes()).map_err(error)?;
    }
    zip.start_file("xl/worksheets/sheet1.xml", options)
        .map_err(error)?;
    let end_col = char::from(b'A' + columns.len() as u8 - 1);
    write!(zip,r#"<worksheet xmlns="{NS}"><dimension ref="A1:{end_col}{}"/><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews><cols><col min="1" max="{}" width="22" customWidth="1"/></cols><sheetData>"#,rows.len()+1,columns.len()).map_err(error)?;
    for row in 1..=rows.len() + 1 {
        write!(zip, r#"<row r="{row}">"#).map_err(error)?;
        for (index, &(title, key)) in columns.iter().enumerate() {
            let pos = format!("{}{row}", char::from(b'A' + index as u8));
            if row == 1 {
                cell(&mut zip, &pos, title)?;
                continue;
            }
            let record = &rows[row - 2];
            let v = &record[key];
            if key == "qty" || v.is_number() {
                let n = if key == "qty" {
                    1.
                } else {
                    v.as_f64().ok_or("贴装数值无效")?
                };
                write!(zip, r#"<c r="{pos}"><v>{n}</v></c>"#).map_err(error)?;
            } else {
                let value = match key {
                    "side" if v == "bottom" => "B",
                    "side" => "T",
                    _ => v.as_str().unwrap_or(""),
                };
                cell(&mut zip, &pos, value)?;
            }
        }
        zip.write_all(b"</row>").map_err(error)?;
    }
    zip.write_all(b"</sheetData></worksheet>").map_err(error)?;
    zip.finish().map_err(error)?.sync_all().map_err(error)
}

pub(super) fn write(dir: &Path, placements: &[Value]) -> Result<(), String> {
    workbook(dir, "BOM", &BOM, placements)?;
    workbook(dir, "CPL", &CPL, placements)
}
