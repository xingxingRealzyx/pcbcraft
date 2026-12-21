//! Reuse the successful parts audit made for this export. The board and the
//! manufacturing request cannot supply an audit or opt themselves into trust.
use super::{LcscSources, Value, github, json, native, rows, valid_lcsc};

fn source(data: &Value, report: &Value, item: &Value) -> Option<(String, Value)> {
    let origin = &item["origin"];
    let key = item["model_key"].as_str()?;
    let part = &data["models"][key]["manifest"]["part"];
    if origin["baseline"] != true
        || origin["kind"] != "integrated"
        || origin["expected_model_key"] != key
        || origin["library_sha256"] != report["library"]["sha256"]
        || item["value"] != part["value"]
    {
        return None;
    }

    // The signed-off land may differ from the importer output. The library
    // digest covers those revisions. Retain the *initial* CAD source as well.
    let declared = &part["origin"];
    let initial = if declared["kind"] == "native" {
        &declared["previous"]
    } else {
        declared
    };
    let lcsc = origin["lcsc"].as_str()?;
    let land = &initial["inputs"]["land"];
    if !valid_lcsc(lcsc)
        || initial["lcsc"] != lcsc
        || initial["kind"] != "imported"
        || initial["library_id"] != "LCSC"
        || initial["revision"].as_str()?.trim().is_empty()
        || land["source_file"].as_str()?.trim().is_empty()
        || !matches!(
            (initial["format"].as_str()?, land["provenance"].as_str()?),
            ("easyeda", "EasyEDA Standard JSON")
                | (
                    "easyeda-pro",
                    "EasyEDA Pro JSON Lines" | "EasyEDA Pro V2 .elibz"
                )
        )
    {
        return None;
    }
    let hash = native::fingerprint(land).ok()?;
    Some((
        item["id"].as_str()?.into(),
        json!({
            "part_id":origin["part_id"], "model_key":key, "lcsc":lcsc,
            "library_id":origin["library_id"], "revision":origin["revision"],
            "library_sha256":origin["library_sha256"], "commit":report["commit"],
            "source_format":initial["format"], "source_revision":initial["revision"],
            "source_sha256":hash
        }),
    ))
}

pub(super) fn lcsc_sources(data: &Value, report: &Value) -> LcscSources {
    if report["managed_by"] != "github"
        || report["repository"] != github::REPOSITORY
        || !report["commit"].is_string()
        || !report["part_lock"].is_object()
    {
        return LcscSources::new();
    }
    rows(report, "items")
        .filter_map(|item| source(data, report, item))
        .collect()
}
