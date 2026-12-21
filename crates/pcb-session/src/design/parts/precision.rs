//! Project a sealed source dimension's rounding interval into physical units.
//! Geometry stays in integer nm. Picometres here keep half-steps exact when a
//! decimal grid in mils is converted to mm, including a radius or a half-ring.
use super::{Value, bundle_geometry, digest, origin, rows};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
pub(in crate::design) enum Measurement {
    PadWidth,
    DrillWidth,
    SlotLength,
    Ring,
}

#[derive(Clone, Copy)]
pub(in crate::design) struct Grid {
    pub format: &'static str,
    pub step_pm: i64,
    pub inferred: bool,
}

#[derive(Clone, Copy)]
struct Interval {
    center: i64,
    half: i64,
}

impl Interval {
    fn from_source(mm: &Value, step: i64) -> Option<Self> {
        // Only accept an exact round trip to this source grid. Allow for
        // JSON/f64 parsing noise well below 0.01 pm, never a board nm.
        let pm = mm.as_f64()? * 1e9;
        let center = (pm / step as f64).round() as i64;
        let center = center.checked_mul(step)?;
        (center > 0 && center <= 2_000_000_000_000 && (pm - center as f64).abs() < 0.01).then_some(
            Self {
                center,
                half: step / 2,
            },
        )
    }

    fn upper(self) -> i64 {
        self.center + self.half
    }
}

pub(in crate::design) struct Dimensions {
    pub grid: Grid,
    copper: [Interval; 2],
    drill: Option<[Interval; 2]>,
}

impl Dimensions {
    fn parse(format: &'static str, pad: &Value) -> Option<Self> {
        let standard = format == "easyeda";
        let inferred = pad.get("dimension_decimals").is_none();
        // Legacy models retain the source in mm but not the token spelling.
        // Never extrapolate coarser precision from integers or trailing zeros.
        let decimals = if inferred {
            4
        } else {
            pad["dimension_decimals"].as_u64()?
        };
        let step_pm = match (standard, decimals) {
            (true, 4) => 25_400,
            (true, 5) | (false, 4) => 2_540,
            (true, 6) | (false, 5) => 254,
            _ => return None,
        };
        let grid = Grid {
            format,
            step_pm,
            inferred,
        };
        let size = |axis: usize| Interval::from_source(&pad["size_mm"][axis], step_pm);
        let copper = [size(0)?, size(1)?];
        let drill = if let Some(diameter) = pad.get("drill_mm") {
            let axis = |key| {
                let raw = pad.get(key).unwrap_or(diameter);
                // Standard stores the *radius* of round holes and the slot
                // cutter. The major slot axis is an independent length.
                let factor = if standard && raw == diameter { 2 } else { 1 };
                Interval::from_source(raw, step_pm * factor)
            };
            Some([axis("drill_x_mm")?, axis("drill_y_mm")?])
        } else {
            None
        };
        if inferred
            && copper
                .iter()
                .chain(drill.iter().flatten())
                .all(|dim| dim.center % (20 * dim.half) == 0)
        {
            return None;
        }
        Some(Self {
            grid,
            copper,
            drill,
        })
    }

    pub fn upper_pm(&self, measurement: Measurement) -> Option<i64> {
        let [w, h] = self.copper;
        match measurement {
            Measurement::PadWidth => Some(w.upper().min(h.upper())),
            Measurement::Ring => {
                let [x, y] = self.drill?;
                // Both axes must reach the limit, including the ends of a slot.
                let x_gap = w.upper() - (x.center - x.half);
                let y_gap = h.upper() - (y.center - y.half);
                Some(x_gap.min(y_gap) / 2)
            }
            Measurement::DrillWidth => self.drill?.map(Interval::upper).into_iter().min(),
            Measurement::SlotLength => self.drill?.map(Interval::upper).into_iter().max(),
        }
    }
}

fn source(model: &Value, key: &str) -> Option<(&'static str, Value)> {
    let m = &model["manifest"];
    let origin = &m["part"]["origin"];
    let source = if origin["kind"] == "native" {
        &origin["previous"]
    } else {
        origin
    };
    let input = &source["inputs"]["land"];
    let hash = input["source_sha256"].as_str()?;
    if source["kind"] != "imported"
        || !m["integrated_source"].is_object()
        || hash.len() != 64
        || !hash.bytes().all(|b| b.is_ascii_hexdigit())
        || m["facets"]["land"]["source"]["provenance"] != input["provenance"]
        || digest(model) != key
    {
        return None;
    }
    let format = match (source["format"].as_str()?, input["provenance"].as_str()?) {
        ("easyeda", "EasyEDA Standard JSON") => "easyeda",
        ("easyeda-pro", "EasyEDA Pro JSON Lines" | "EasyEDA Pro V2 .elibz") => "easyeda-pro",
        _ => return None,
    };
    Some((format, bundle_geometry(model, "land").ok()?))
}

// Only parse models referenced by failed dimension checks. A board pad is
// never itself a source of accuracy, even if given a plausible-looking tag.
pub(in crate::design) fn dimensions<'a>(
    data: &'a Value,
    ids: &BTreeSet<&str>,
) -> BTreeMap<&'a str, Dimensions> {
    let mut result = BTreeMap::new();
    if ids.is_empty() {
        return result;
    }
    let parents: BTreeMap<_, _> = rows(data, "objects")
        .filter(|o| o["type"] == "footprint")
        .filter_map(|fp| Some((fp["id"].as_str()?, fp)))
        .collect();
    let mut models = BTreeMap::new();
    for pad in rows(data, "objects").filter(|o| o["type"] == "pad") {
        let Some(id) = pad["id"].as_str().filter(|id| ids.contains(id)) else {
            continue;
        };
        let Some(fp) = pad["parent"].as_str().and_then(|p| parents.get(p)) else {
            continue;
        };
        let Some(key) = fp["model_key"].as_str() else {
            continue;
        };
        let Some((format, land)) = models
            .entry(key)
            .or_insert_with(|| source(&data["models"][key], key))
        else {
            continue;
        };
        if fp["library"] != land["footprint_id"] {
            continue;
        }
        if let Some(raw) = rows(land, "pads").find(|p| p["id"] == pad["land_id"])
            && origin::pad_matches(fp, pad, raw).unwrap_or(false)
            && let Some(dims) = Dimensions::parse(format, raw)
        {
            result.insert(id, dims);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{Dimensions, Measurement::*};
    use serde_json::json;

    #[test]
    fn the_limiting_axis_and_radius_encoding_are_both_significant() {
        let mut pad = json!({"dimension_decimals":4,"size_mm":[0.799_998_4,1.799_971],
            "drill_mm":0.500_024_4,"drill_x_mm":0.500_024_4,"drill_y_mm":1.499_997});
        let standard = Dimensions::parse("easyeda", &pad).unwrap();
        assert_eq!(standard.upper_pm(PadWidth), Some(800_011_100));
        assert_eq!(standard.upper_pm(DrillWidth), Some(500_049_800));
        assert_eq!(standard.upper_pm(SlotLength), Some(1_500_009_700));
        assert_eq!(standard.upper_pm(Ring), Some(149_999_700));
        let pro = Dimensions::parse("easyeda-pro", &pad).unwrap();
        assert_eq!(pro.upper_pm(DrillWidth), Some(500_025_670));
        assert_eq!(pro.upper_pm(Ring), Some(149_988_270));
        pad["size_mm"][0] = json!(0.799_998);
        assert!(Dimensions::parse("easyeda", &pad).is_none());
        pad["dimension_decimals"] = json!(2);
        assert!(Dimensions::parse("easyeda", &pad).is_none());
    }
}
