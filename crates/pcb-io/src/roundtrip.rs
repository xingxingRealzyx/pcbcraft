//! 往返比对：`解析 → 写出 → 再解析`，两份模型必须一致。
//!
//! 这是 `pcb-io` 的两条判据之一（另一条是元素对账）：
//!
//! - 对账管**有没有漏**：源文件里有的，模型里也必须有交代。
//! - 往返管**有没有编造**：写出去再读回来，模型不能变。
//!
//! 单独看任何一条都不够。解析器可以既完整又自洽，却把 `0.1mm` 读成 `0.2mm`；
//! 对账发现不了。写出器也可以「读得进、写得出」，却漏掉旋转；往返能发现。
//!
//! 网 id 是唯一的例外：KiCad 文件里没有网 uuid，两次解析必然生成不同的 id，
//! 比对前统一成「网名派生 id」，差异才只反映真实语义。

use std::collections::HashMap;

use pcb_ir::{Document, EntityId};
use uuid::Uuid;

use crate::Result;
use crate::kicad;
use crate::kicad_write;

/// 解析 → 写出 → 再解析，返回差异。空表示往返一致。
///
/// # Errors
/// 任一阶段的解析失败都会作为 [`crate::IoError`] 返回 —— 写出的文件
/// 读不回来本身就是最严重的往返失败。
pub fn check(src: &str, name: &str) -> Result<Vec<String>> {
    let first = kicad::parse(src, name)?;
    let text = kicad_write::write_report(&first);
    let second = kicad::parse(&text, name)?;
    let mut differences = diff(&first.doc, &second.doc);
    let (a, b) = (&first.physical, &second.physical);
    if a.stack != b.stack
        || a.layers != b.layers
        || (a.thickness.is_some() && a.thickness != b.thickness)
    {
        differences.push("板厚或叠层不同".to_owned());
    }
    if a.microvias != b.microvias {
        differences.push("微孔类型不同".to_owned());
    }
    Ok(differences)
}

/// 两份文档的差异。空表示逐字段相等。
#[must_use]
pub fn diff(a: &Document, b: &Document) -> Vec<String> {
    let (a, b) = (canonical(a), canonical(b));
    let mut out = Vec::new();
    if a == b {
        return out;
    }

    if a.name != b.name {
        out.push(format!("名字不同：{} / {}", a.name, b.name));
    }
    if a.layers != b.layers {
        out.push(format!(
            "层表不同：{} 层 / {} 层",
            a.layers.len(),
            b.layers.len()
        ));
    }
    if a.nets != b.nets {
        out.push(format!(
            "网表不同：{} 个 / {} 个",
            a.nets.len(),
            b.nets.len()
        ));
    }

    diff_list(&mut out, "元件", &a.footprints, &b.footprints, |f| {
        f.reference.clone()
    });
    diff_list(&mut out, "走线", &a.tracks, &b.tracks, |_| String::new());
    diff_list(&mut out, "过孔", &a.vias, &b.vias, |_| String::new());
    diff_list(&mut out, "覆铜", &a.zones, &b.zones, |_| String::new());
    diff_list(&mut out, "图形", &a.graphics, &b.graphics, |_| {
        String::new()
    });

    // 元件内部再细一层：位号对得上但焊盘变了，是最难查的那种
    for (x, y) in a.footprints.iter().zip(&b.footprints) {
        if x.pads != y.pads {
            let which = first_pad_diff(x, y);
            out.push(format!("元件 {} 的焊盘不同{which}", x.reference));
        }
        if x.graphics != y.graphics {
            out.push(format!("元件 {} 的封装图形不同", x.reference));
        }
        if (x.at, x.rotation, x.layer) != (y.at, y.rotation, y.layer) {
            out.push(format!("元件 {} 的位姿不同", x.reference));
        }
    }

    if out.is_empty() {
        out.push("模型不同（差异不在逐项比对的字段里）".to_string());
    }
    out
}

fn diff_list<T: PartialEq>(
    out: &mut Vec<String>,
    what: &str,
    a: &[T],
    b: &[T],
    label: impl Fn(&T) -> String,
) {
    if a.len() != b.len() {
        out.push(format!("{what}数不同：{} / {}", a.len(), b.len()));
        return;
    }
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if x != y {
            let l = label(x);
            if l.is_empty() {
                out.push(format!("第 {i} 个{what}不同"));
            } else {
                out.push(format!("{what} {l} 不同"));
            }
            return;
        }
    }
}

fn first_pad_diff(a: &pcb_ir::Footprint, b: &pcb_ir::Footprint) -> String {
    for (x, y) in a.pads.iter().zip(&b.pads) {
        if x != y {
            return format!("（焊盘 {}）", x.number);
        }
    }
    String::new()
}

/// 把网 id 换成由网名派生的确定值，并同步改写所有引用。
fn canonical(doc: &Document) -> Document {
    let mut d = doc.clone();
    let map: HashMap<EntityId, EntityId> = d
        .nets
        .iter()
        .map(|n| {
            (
                n.id,
                EntityId::from_uuid(Uuid::new_v5(&Uuid::NAMESPACE_OID, n.name.as_bytes())),
            )
        })
        .collect();

    for n in &mut d.nets {
        n.id = map.get(&n.id).copied().unwrap_or(n.id);
    }
    let fix = |net: &mut Option<EntityId>| {
        if let Some(x) = net {
            if let Some(y) = map.get(x) {
                *x = *y;
            }
        }
    };
    for f in &mut d.footprints {
        for p in &mut f.pads {
            fix(&mut p.net);
        }
    }
    for t in &mut d.tracks {
        fix(&mut t.net);
    }
    for v in &mut d.vias {
        fix(&mut v.net);
    }
    for z in &mut d.zones {
        fix(&mut z.net);
    }
    // 网是集合，不是序列：KiCad 10 没有顶层网表，网序由引用顺序决定，
    // 按名字排一下，差异才只反映「少了/多了哪个网」。
    d.nets.sort_by(|x, y| x.name.cmp(&y.name));
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"
(kicad_pcb
  (version 20260206)
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net "GND")
  (footprint "R:R_0603" (layer "F.Cu") (at 10 20 90)
    (property "Reference" "R1")
    (property "Value" "10k")
    (fp_line (start 0 0) (end 1 1) (stroke (width 0.12)) (layer "F.Cu"))
    (pad "1" thru_hole roundrect (at -0.5 0 180) (size 2 2)
         (drill oval 1 0.6 (offset 0.1 0)) (roundrect_rratio 0.25)
         (layers "*.Cu" "*.Mask") (net "GND"))
  )
  (segment (start 0 0) (end 1 1) (width 0.2) (layer "F.Cu") (net "GND"))
  (arc (start 1 1) (mid 2 2) (end 3 3) (width 0.2) (layer "F.Cu") (net "GND"))
  (via (at 5 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net "GND"))
  (zone (net "GND") (layer "B.Cu") (priority 1)
        (polygon (pts (xy 0 0) (xy 10 0) (xy 10 10))))
  (gr_line (start 0 0) (end 100 0) (stroke (width 0.05)) (layer "Edge.Cuts"))
)
"#;

    #[test]
    fn physical_stack_roundtrip_preserves_microvias_and_sublayers() {
        let src = r#"(kicad_pcb (general (thickness 0.92))
          (layers (0 "F.Cu" signal) (4 "In1.Cu" power) (6 "In2.Cu" mixed) (2 "B.Cu" signal))
          (setup (stackup
            (layer "F.Cu" (type "copper") (thickness 0.035))
            (layer "dielectric 1" (type "prepreg") (thickness 0.08) (epsilon_r 4.2)
               addsublayer (thickness 0.1) (epsilon_r 4.2))
            (layer "In1.Cu" (type "copper") (thickness 0.025))
            (layer "dielectric 2" (type "core") (thickness 0.44))
            (layer "In2.Cu" (type "copper") (thickness 0.025))
            (layer "dielectric 3" (type "prepreg") (thickness 0.18))
            (layer "B.Cu" (type "copper") (thickness 0.035))))
          (via micro (at 0 0) (size 0.4) (drill 0.2) (layers "F.Cu" "In1.Cu")))"#;
        let first = kicad::parse(src, "physical").unwrap();
        assert_eq!(
            first.physical.layers["In1.Cu"].depth,
            Some(pcb_ir::Nm(227_500))
        );
        assert!(check(src, "physical").unwrap().is_empty());
        let raw = kicad_write::write_report(&first);
        assert!(raw.contains("addsublayer"));
        assert!(raw.contains("(via micro"));
        assert!(raw.contains("(thickness 0.92)"));
    }

    #[test]
    fn full_board_round_trips() {
        let d = check(SRC, "t").unwrap();
        assert!(d.is_empty(), "{d:?}");
    }

    /// 写出必须是确定性的：两次写同一份文档，字节相同。
    #[test]
    fn write_is_deterministic() {
        let doc = kicad::parse(SRC, "t").unwrap().doc;
        assert_eq!(
            kicad_write::write(&doc),
            kicad_write::write(&doc),
            "同一份文档必须写出同样的字节（FORMAT.md F6）"
        );
    }

    /// 写出器漏字段时，往返必须能发现。
    #[test]
    fn detects_dropped_field() {
        let first = kicad::parse(SRC, "t").unwrap();
        let text = kicad_write::write(&first.doc);
        let mut second = kicad::parse(&text, "t").unwrap();
        second.doc.tracks[0].width = pcb_ir::Nm(999_000);
        let d = diff(&first.doc, &second.doc);
        assert!(d.iter().any(|x| x.contains("走线")), "{d:?}");
    }
}
