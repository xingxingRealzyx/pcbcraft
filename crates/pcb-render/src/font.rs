//! Newstroke single-line lettering. The glyphs and their bearings come from the
//! author's CC0 release (see `assets/NEWSTROKE-LICENSE.txt`).

use std::sync::OnceLock;

use pcb_ir::{Angle, HAlign, Nm, Point, VAlign};

use crate::build::rotate;

fn glyph(c: char) -> &'static [u8] {
    static TABLE: OnceLock<Vec<(u32, &[u8])>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        include_str!("../assets/newstroke.txt")
            .lines()
            .map(|row| {
                let (codepoint, strokes) = row.split_once('\t').expect("Newstroke row");
                (
                    u32::from_str_radix(codepoint, 16).expect("Unicode code point"),
                    strokes.as_bytes(),
                )
            })
            .collect()
    });
    table
        .binary_search_by_key(&u32::from(c), |&(code, _)| code)
        .map_or(b"F^K[KFYFY[K[", |i| table[i].1)
}

// Cap height is 21 font units. Distances in the board representation are nm.
fn units(n: i64, size: Nm) -> i64 {
    (n * size.raw()).div_euclid(21) + i64::from((n * size.raw()).rem_euclid(21) >= 11)
}

fn advance(c: char, size: Nm) -> i64 {
    let bytes = glyph(c);
    units(i64::from(bytes[1]) - i64::from(bytes[0]), size)
}

fn line_width(line: &str, size: Nm) -> i64 {
    line.chars().map(|c| advance(c, size)).sum()
}

/// Longest line's advance, including side bearings.
#[must_use]
pub fn width(text: &str, size: Nm) -> Nm {
    Nm(text
        .split('\n')
        .map(|line| line_width(line, size))
        .max()
        .unwrap_or(0))
}

fn line_spacing(size: Nm) -> i64 {
    // Board file stroke text uses the legacy 1.68 * 0.9583 line pitch.
    size.raw() * 1_609_944 / 1_000_000
}

/// Height of the block used for vertical justification.
#[must_use]
pub fn height(text: &str, size: Nm) -> Nm {
    let gaps = i64::try_from(text.bytes().filter(|&b| b == b'\n').count()).unwrap_or(0);
    Nm(size.raw() * 117 / 100 + gaps * line_spacing(size))
}

/// Square lettering for the viewer's heads-up display.
#[must_use]
pub fn polylines(
    text: &str,
    at: Point,
    size: Nm,
    rotation: Angle,
    mirrored: bool,
    h_align: HAlign,
    v_align: VAlign,
) -> Vec<Vec<Point>> {
    Layout {
        at,
        size: (size, size),
        thickness: Nm::ZERO,
        rotation,
        mirrored,
        h_align,
        v_align,
    }
    .strokes(text)
}

/// Placement and metrics for a board text primitive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Board coordinates of the justification point.
    pub at: Point,
    /// KiCad file order: cap height, then horizontal scale.
    pub size: (Nm, Nm),
    /// Stroke diameter, also used for the end bearings and baseline.
    pub thickness: Nm,
    /// Absolute rotation in the board's Y-down coordinate system.
    pub rotation: Angle,
    /// Mirror about the local Y axis.
    pub mirrored: bool,
    /// Horizontal justification, before mirroring.
    pub h_align: HAlign,
    /// Vertical justification of the entire block.
    pub v_align: VAlign,
}

impl Layout {
    /// Expand the lettering to board-space continuous pen strokes.
    #[must_use]
    pub fn strokes(self, text: &str) -> Vec<Vec<Point>> {
        let (cap, horizontal) = self.size;
        if cap.raw() <= 0 || horizontal.raw() <= 0 {
            return Vec::new();
        }

        let block = height(text, cap).raw();
        let mut baseline = cap.raw()
            - self.thickness.raw() * 52 / 1000
            - match self.v_align {
                VAlign::Top => 0,
                VAlign::Center => block / 2,
                VAlign::Bottom => block,
            };
        let bearing = self.thickness.raw() * 100 / 152;
        let mut paths = Vec::new();
        for line in text.split('\n') {
            let extent = line_width(line, horizontal);
            let mut pen = match self.h_align {
                HAlign::Left => bearing,
                HAlign::Center => -extent / 2,
                HAlign::Right => -extent - bearing,
            };

            for c in line.chars() {
                let bytes = glyph(c);
                let mut stroke = Vec::new();
                for xy in bytes[2..].chunks_exact(2) {
                    if xy == b" R" {
                        if !stroke.is_empty() {
                            paths.push(std::mem::take(&mut stroke));
                        }
                        continue;
                    }
                    let x = pen + units(i64::from(xy[0]) - i64::from(bytes[0]), horizontal);
                    let y = baseline + units(i64::from(xy[1]) - i64::from(b'R') - 8, cap);
                    let q = rotate(
                        Point::new(if self.mirrored { -x } else { x }, y),
                        self.rotation,
                    );
                    stroke.push(Point::new(
                        self.at.x.raw() + q.x.raw(),
                        self.at.y.raw() + q.y.raw(),
                    ));
                }
                if !stroke.is_empty() {
                    paths.push(stroke);
                }
                pen += advance(c, horizontal);
            }
            baseline += line_spacing(cap);
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(size: (Nm, Nm)) -> Layout {
        Layout {
            at: Point::default(),
            size,
            thickness: Nm(150_000),
            rotation: Angle::ZERO,
            mirrored: false,
            h_align: HAlign::Left,
            v_align: VAlign::Center,
        }
    }

    fn close(p: Point, x: i64, y: i64) {
        // kicad-cli SVG coordinates are quantized to 0.0001 mm.
        assert!(
            (p.x.raw() - x).abs() <= 55 && (p.y.raw() - y).abs() <= 55,
            "{p:?} vs ({x}, {y})"
        );
    }

    #[test]
    fn tracks_kicad_svg_non_square_multiline_and_mirror() {
        let mm = Nm(1_000_000);
        let l = layout((mm, Nm(2_000_000)));
        let i = l.strokes("I");
        close(i[0][0], 574_900, 454_800);
        close(i[0][1], 574_900, -545_200);
        let l = Layout {
            size: (mm, mm),
            mirrored: true,
            ..l
        };
        let lines = l.strokes("I\nI");
        close(lines[0][0], -336_800, -350_200);
        close(lines[1][0], -336_800, 1_259_800);
    }

    #[test]
    fn preserves_case_punctuation_and_proportional_advance() {
        assert_ne!(glyph('h'), glyph('H'));
        assert_ne!(glyph('#'), glyph('@'));
        assert_ne!(glyph('Ω'), glyph('O'));
        assert!(advance('I', Nm(1000)) < advance('W', Nm(1000)));
        assert_eq!(width("", Nm(1000)), Nm::ZERO);
    }
}
