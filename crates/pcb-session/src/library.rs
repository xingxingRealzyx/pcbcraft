//! File-backed component models and reproducible native integrated libraries.
//! All five supported resource formats are textual, including ISO 10303-21 STEP.
mod assets;
mod component;
mod geometry;
mod package;
mod step_center;
#[cfg(test)]
mod tests;
mod validation;

pub(crate) use component::{
    empty as new_bundle, object as bundle_geometry, set_resource as set_bundle_resource,
};
pub(crate) use geometry::copy_pad_attributes;
pub(crate) use step_center::{StepCenter, step_center};
pub(crate) use validation::report as bundle_report;

use serde_json::{Value, json};
use std::path::{Component, Path, PathBuf};

pub(crate) type Fallible<T> = Result<T, String>;
pub(crate) const FACETS: [&str; 5] = ["symbol", "land", "body", "time", "freq"];
pub(crate) const SYMBOL_FORMAT: &str = "pcbcraft.symbol/1";
const FORMATS: [&str; 5] = [
    SYMBOL_FORMAT,
    "pcbcraft.land/1",
    "ISO 10303-21 STEP",
    "text/csv",
    "text/csv",
];

#[derive(Debug)]
pub(crate) struct LibraryResult {
    pub value: Value,
    pub updated_data: Option<Value>,
}
impl LibraryResult {
    fn read(value: Value) -> Self {
        Self {
            value,
            updated_data: None,
        }
    }
    fn edit(data: Value, value: Value) -> Self {
        Self {
            value,
            updated_data: Some(data),
        }
    }
}
pub(crate) fn text<'a>(v: &'a Value, field: &str) -> Fallible<&'a str> {
    v[field]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("missing or invalid {field}"))
}
fn list<'a>(v: &'a Value, field: &str) -> impl Iterator<Item = &'a Value> {
    v[field].as_array().into_iter().flatten()
}
fn relative(s: &str) -> Fallible<&Path> {
    let path = Path::new(s);
    if s.is_empty()
        || s.contains(['\\', ':'])
        || !path.components().all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(format!("invalid relative resource path: {s}"));
    }
    Ok(path)
}
fn pick_facet(s: &str) -> Fallible<usize> {
    FACETS
        .iter()
        .position(|&f| f == s)
        .ok_or_else(|| format!("unknown facet {s}"))
}
fn input_path(p: &Value, key: &str) -> Fallible<PathBuf> {
    Ok(PathBuf::from(text(p, key)?))
}

type SourceReader<'a> = dyn Fn(&Path) -> Fallible<crate::design::DesignFile> + 'a;

pub(crate) fn request(
    method: &str,
    params: &Value,
    kind: &str,
    data: &Value,
    path: Option<&Path>,
) -> Fallible<LibraryResult> {
    request_with_sources(
        method,
        params,
        kind,
        data,
        path,
        &crate::design::read_design,
    )
}

pub(crate) fn request_with_sources(
    method: &str,
    params: &Value,
    kind: &str,
    data: &Value,
    path: Option<&Path>,
    read_source: &SourceReader<'_>,
) -> Fallible<LibraryResult> {
    match method {
        #[cfg(not(target_arch = "wasm32"))]
        m if kind == "dblib" && m.starts_with("database.") => {
            crate::db_library::request(m, params, data, path)
        }
        "library.example" => {
            package::example(&input_path(params, "path")?).map(LibraryResult::read)
        }
        "library.extract" if kind == "intlib" => {
            package::extract(data, &input_path(params, "path")?).map(LibraryResult::read)
        }
        "library.inspect" | "library.validate" if kind == "intlib" => {
            package::inspect_compiled(data).map(LibraryResult::read)
        }
        m if m.starts_with("library.asset") && matches!(kind, "schlib" | "pcblib") => {
            assets::handle(m, params, kind, data, path)
        }
        m if m.starts_with("library.") && kind == "libpkg" => {
            package::handle(m, params, data, path, read_source)
        }
        m if m.starts_with("component.") => {
            component::handle(m, params, kind, data, path, read_source)
        }
        _ => Err(format!("{method} is unavailable in document type {kind}")),
    }
}
fn diagnostic(code: &str, path: &str, message: impl Into<String>, severity: &str) -> Value {
    json!({"code":code,"path":path,"message":message.into(),"severity":severity})
}
