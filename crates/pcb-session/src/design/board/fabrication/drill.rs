//! Excellon with explicit metric decimals. A G85 canned slot goes between
//! tool centres; its overall length includes one tool diameter.
use super::{Point, Result, mm};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::Path,
};

pub(super) type Tools = BTreeMap<i64, Vec<(Point, Point)>>;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Group {
    first: usize,
    last: usize,
    pub(super) plated: bool,
    pub(super) micro: bool,
}

impl Group {
    pub(super) fn span(self) -> (usize, usize) {
        (self.first, self.last)
    }

    pub(super) fn labels(self, count: usize) -> (String, String) {
        let a = self.first + 1;
        let b = self.last + 1;
        let kind = match (a == 1, b == count) {
            (true, true) if self.plated => "PTH",
            (true, true) => "NPTH",
            (false, false) => "Buried",
            _ => "Blind",
        };
        let name = if self.micro {
            format!("Micro-L{a}-L{b}")
        } else if a == 1 && b == count {
            kind.to_owned()
        } else {
            format!("{kind}-L{a}-L{b}")
        };
        let plating = if self.plated { "Plated" } else { "NonPlated" };
        (name, format!("{plating},{a},{b},{kind}"))
    }
}

pub(super) struct Holes {
    count: usize,
    centres: BTreeMap<Point, Vec<(usize, usize)>>,
    pub(super) groups: BTreeMap<Group, Tools>,
}

impl Holes {
    pub(super) fn new(count: usize) -> Self {
        Self {
            count,
            centres: BTreeMap::new(),
            groups: BTreeMap::new(),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.centres.values().map(Vec::len).sum()
    }

    // STEP bodies only need to be split where the drill pattern changes.
    pub(super) fn boundaries(&self) -> Vec<usize> {
        let mut layers = BTreeSet::from([0, (self.count - 1).max(1)]);
        for g in self.groups.keys() {
            layers.extend([g.first, g.last]);
        }
        layers.into_iter().collect()
    }

    pub(super) fn tools(&self, layer: usize) -> impl Iterator<Item = (i64, Point, Point)> + '_ {
        self.groups
            .iter()
            .filter(move |(g, _)| self.count == 1 || (g.first <= layer && g.last > layer))
            .flat_map(|(_, tools)| tools)
            .flat_map(|(&size, hits)| hits.iter().map(move |&(start, end)| (size, start, end)))
    }

    pub(super) fn add(
        &mut self,
        centre: Point,
        plated: bool,
        micro: bool,
        (first, last): (usize, usize),
        size: i64,
        hit: (Point, Point),
    ) -> Result<()> {
        // Stacked microvias can meet at a copper plane. Never double-drill
        // the same interval, even if the tools or plating differ.
        let spans = self.centres.entry(centre).or_default();
        if spans
            .iter()
            .any(|&(a, b)| self.count == 1 || (first < b && a < last))
        {
            return Err(format!(
                "钻孔中心重复：{}, {} mm",
                mm(centre.0),
                mm(centre.1)
            ));
        }
        spans.push((first, last));
        let group = Group {
            first,
            last,
            plated,
            micro,
        };
        self.groups
            .entry(group)
            .or_default()
            .entry(size)
            .or_default()
            .push(hit);
        Ok(())
    }

    pub(super) fn write(&self, dir: &Path) -> Result<Value> {
        if self.centres.is_empty() {
            return Err("没有待钻的孔".into());
        }
        let mut groups = Vec::new();
        for (&group, tools) in &self.groups {
            let (name, function) = group.labels(self.count);
            let plating = if group.plated { "PLATED" } else { "NON_PLATED" };
            let mut data =
                format!("M48\n; #@! TF.FileFunction,{function}\nMETRIC\n;TYPE={plating}\n");
            if group.micro {
                data.push_str(";VIA=MICRO\n");
            }
            for (i, diameter) in tools.keys().enumerate() {
                writeln!(data, "T{:02}C{}", i + 1, mm(*diameter)).unwrap();
            }
            data.push_str("G90\n%\nG05\n");
            for (i, cuts) in tools.values().enumerate() {
                writeln!(data, "T{:02}", i + 1).unwrap();
                for &(a, b) in cuts {
                    write!(data, "X{}Y{}", mm(a.0), mm(a.1)).unwrap();
                    if a != b {
                        write!(data, "G85X{}Y{}", mm(b.0), mm(b.1)).unwrap();
                    }
                    data.push('\n');
                }
            }
            data.push_str("M30\n");
            let file = format!("Board-{name}.drl");
            fs::write(dir.join(&file), data).map_err(|e| e.to_string())?;
            groups.push(
                json!({"file":file, "file_function":function, "micro":group.micro,
                "first_layer":group.first+1, "last_layer":group.last+1, "plated":group.plated,
                "holes":tools.values().map(Vec::len).sum::<usize>()}),
            );
        }
        let count = self.len();
        Ok(
            json!({"holes":count, "drill_groups":groups,"diagnostics":[],
            "log":format!("Excellon 公制绝对坐标，{count} 个孔，按层对、微孔和金属化方式分组，槽孔使用 G85。")}),
        )
    }
}
