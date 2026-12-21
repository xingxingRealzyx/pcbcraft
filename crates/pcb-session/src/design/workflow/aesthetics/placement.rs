use super::{
    BTreeMap, BTreeSet, Body, Evidence, Report, Value, angle, credit, distance, engineering,
    objects, point,
};

// The same neighbourhoods drive review and placement suggestions. Comparing
// only local peers avoids imposing rows on an entire board of 0603 passives.
#[derive(Default)]
pub(super) struct Neighbours {
    pub(super) pairs: BTreeSet<(usize, usize)>,
    pub(super) rows: Vec<[usize; 3]>,
}

pub(super) fn neighbours(parts: &[Body<'_>]) -> Neighbours {
    let mut groups = BTreeMap::new();
    for (idx, part) in parts.iter().enumerate() {
        if !part.package.is_empty() || !part.class.is_empty() {
            let shape = point(part.object, ["w", "h"]);
            groups
                .entry((part.side, part.package, &part.class, shape))
                .or_insert_with(Vec::new)
                .push(idx);
        }
    }
    let mut results = Neighbours::default();
    for group in groups.values().filter(|group| group.len() > 1) {
        for &idx in group {
            let part = &parts[idx];
            let reach = part.size[0].max(part.size[1]);
            let mut best = None;
            let mut ends = [[None; 2]; 2];
            for &other in group {
                let peer = &parts[other];
                let same = !part.value.is_empty() && part.value == peer.value;
                let separation = distance(part.center, peer.center);
                if idx == other || separation > reach * if same { 8.0 } else { 5.0 } {
                    continue;
                }
                let rank = (
                    separation * if same { 0.5 } else { 1.0 },
                    peer.center,
                    other,
                );
                if best.is_none_or(|prev| rank < prev) {
                    best = Some(rank);
                }
                for (axis, towards) in ends.iter_mut().enumerate() {
                    let cross = 1 - axis;
                    let offset = (peer.center[cross] - part.center[cross]).abs() as f64;
                    let along = peer.center[axis] - part.center[axis];
                    if offset <= part.size[cross] * 0.4 && along != 0 {
                        let slot = &mut towards[usize::from(along > 0)];
                        let candidate = (along.abs(), peer.center, other);
                        if slot.is_none_or(|prev| candidate < prev) {
                            *slot = Some(candidate);
                        }
                    }
                }
            }
            if let Some((_, _, peer)) = best {
                results.pairs.insert((idx.min(peer), idx.max(peer)));
            }
            for [before, after] in ends {
                if let (Some((left, _, first)), Some((right, _, last))) = (before, after)
                    && left.max(right) <= 3 * left.min(right)
                {
                    results.rows.push([first, idx, last]);
                }
            }
        }
    }
    results
}

fn regularity(parts: &[Body<'_>], report: &mut Report) {
    let peers = neighbours(parts);
    let mut alignment = Evidence::default();
    let mut orientation = Evidence::default();
    let mut spacing = Evidence::default();
    for (i, j) in peers.pairs {
        let (a, b) = (&parts[i], &parts[j]);
        let error = [0, 1].map(|axis| {
            let span = a.size[axis].min(b.size[axis]);
            (a.center[axis] - b.center[axis]).abs() as f64 / span
        });
        alignment.observe(credit(error[0].min(error[1]) / 0.25));
        let delta = ((angle(a.object) - angle(b.object)) as f64)
            .to_radians()
            .cos();
        // Only unpolarised families can freely exchange their two ends.
        let same_axis = matches!(a.class.as_str(), "R" | "L" | "FB");
        orientation.observe(if same_axis {
            delta.abs()
        } else {
            f64::midpoint(1.0, delta)
        });
    }
    for [first, middle, last] in peers.rows {
        let [a, b, c] = [first, middle, last].map(|i| parts[i].center);
        let axis = usize::from((a[1] - c[1]).abs() > (a[0] - c[0]).abs());
        let mean = (a[axis] - c[axis]).abs() as f64 / 2.0;
        if mean > 0.0 {
            spacing.observe(credit(
                (2 * b[axis] - a[axis] - c[axis]).abs() as f64 / (0.2 * mean),
            ));
        }
    }
    report.add(
        "alignment",
        "同类器件对齐",
        20,
        "同面同封装近邻的横向或纵向偏移，相对本体尺寸计算",
        &alignment,
    );
    report.add(
        "spacing",
        "行列等距",
        12,
        "同类器件成行时，相邻两段节距之差占平均节距的比例",
        &spacing,
    );
    report.add(
        "orientation",
        "朝向一致",
        10,
        "同类近邻旋转方向的一致性，电阻、电感和磁珠按轴向比较",
        &orientation,
    );
}

struct Board {
    center: [f64; 2],
    span: [f64; 2],
    rectangular: bool,
}

impl Board {
    fn read(data: &Value) -> Option<Self> {
        let outline = engineering::board_outline(data).ok()?;
        let bounds = outline.iter().fold(
            [i64::MAX, i64::MAX, i64::MIN, i64::MIN],
            |[x0, y0, x1, y1], p| [x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)],
        );
        let span = [0, 1].map(|axis| (bounds[axis + 2] - bounds[axis]) as f64);
        let center = [0, 1].map(|axis| bounds[axis] as f64 + 0.5 * span[axis]);
        let twice_area = outline
            .iter()
            .zip(outline.iter().cycle().skip(1))
            .map(|(a, b)| {
                (a.x - bounds[0]) as f64 * (b.y - bounds[1]) as f64
                    - (a.y - bounds[1]) as f64 * (b.x - bounds[0]) as f64
            })
            .sum::<f64>();
        let rectangular = twice_area.abs() > 1.8 * span[0] * span[1];
        Some(Self {
            center,
            span,
            rectangular,
        })
    }

    fn offset(&self, part: &Body<'_>) -> [f64; 2] {
        [0, 1].map(|axis| (part.center[axis] as f64 - self.center[axis]) / self.span[axis])
    }
}

fn connector(part: &Body<'_>) -> bool {
    matches!(part.class.as_str(), "CN" | "J" | "P" | "USB")
        || ["connector", "header", "jack", "socket", "conn_"]
            .iter()
            .any(|token| part.package.to_ascii_lowercase().contains(token))
}

fn composition(board: &Board, parts: &[Body<'_>], report: &mut Report) {
    // A bounding box is a poor proxy for the available area of a cut-out or
    // irregular board. In that case omit the two centre-dependent measures.
    if !board.rectangular {
        return;
    }
    let mut connectors = Evidence::default();
    let mut balance = Evidence::default();
    for face in ["F.Cu", "B.Cu"] {
        let mut edges = vec![];
        let mut weighted = [0.0; 2];
        let mut total = 0.0;
        let mut count = 0;
        for part in parts.iter().filter(|p| p.side == face) {
            let offset = board.offset(part);
            let mass = (part.size[0] * part.size[1]).sqrt();
            for axis in [0, 1] {
                weighted[axis] += offset[axis] * mass;
            }
            total += mass;
            count += 1;
            if connector(part) {
                let gaps = [0, 1].map(|axis| {
                    0.5 - offset[axis].abs() - 0.5 * part.size[axis] / board.span[axis]
                });
                let axis = usize::from(gaps[1] < gaps[0]);
                if gaps[axis] <= 0.10 {
                    edges.push((part, offset, axis));
                }
            }
        }
        if count >= 4 {
            balance.observe(credit(weighted[0].hypot(weighted[1]) / (0.18 * total)));
        }
        for (part, pos, normal) in &edges {
            let across = 1 - normal;
            let mut error = pos[across].abs();
            for (peer, other, axis) in &edges {
                if axis != normal
                    || part.package != peer.package
                    || part.class != peer.class
                    || std::ptr::eq(*part, *peer)
                {
                    continue;
                }
                // Mirror along this edge or match the opposite edge.
                let parallel = (pos[*normal] - other[*normal]).hypot(pos[across] + other[across]);
                let opposite = (pos[*normal] + other[*normal]).hypot(pos[across] - other[across]);
                error = error.min(parallel).min(opposite);
            }
            connectors.observe(credit(error / 0.15));
        }
    }
    report.add(
        "connectors",
        "板边接口居中与对称",
        12,
        "近矩形板的边缘接口，相对边中点或同类接口镜像的位置偏差",
        &connectors,
    );
    report.add(
        "balance",
        "视觉平衡",
        8,
        "器件较多时，按封装面积平方根加权的同面重心偏离板心程度",
        &balance,
    );
}

fn clustering(data: &Value, parts: &[Body<'_>], board: &Board) -> Evidence {
    let owners: BTreeSet<_> = parts
        .iter()
        .filter_map(|p| p.object["id"].as_str())
        .collect();
    let mut groups = BTreeMap::new();
    for pad in objects(data).filter(|o| o["type"] == "pad") {
        if let (Some(net), Some(owner), Some(pos)) = (
            pad["net"].as_str().filter(|s| !s.is_empty()),
            pad["parent"].as_str().filter(|id| owners.contains(id)),
            point(pad, ["x", "y"]),
        ) {
            groups
                .entry(net)
                .or_insert_with(Vec::new)
                .push((owner, pos));
        }
    }
    let mut links = BTreeMap::new();
    for (net, pads) in groups {
        // Small signal nets are evidence of functional proximity. A common
        // rail or a large bus does not imply all loads should be together.
        if !(2..=8).contains(&pads.len())
            || engineering::is_power_or_ground(data, net)
            || pads.iter().map(|p| p.0).collect::<BTreeSet<_>>().len() > 3
        {
            continue;
        }
        for &(first, a) in &pads {
            for &(second, b) in &pads {
                if first < second {
                    let length = distance(a, b);
                    let best = links.entry((first, second)).or_insert(length);
                    *best = best.min(length);
                }
            }
        }
    }
    let scale = 0.22 * board.span[0].hypot(board.span[1]);
    let mut evidence = Evidence::default();
    for length in links.values() {
        evidence.observe(credit(length / scale));
    }
    evidence
}

pub(super) fn assess(data: &Value, parts: &[Body<'_>], report: &mut Report) {
    regularity(parts, report);
    if let Some(board) = Board::read(data) {
        composition(&board, parts, report);
        report.add(
            "clustering",
            "功能聚集",
            12,
            "连接少量器件的信号网，按板框对角线归一化相连焊盘的间距",
            &clustering(data, parts, &board),
        );
    }
}
