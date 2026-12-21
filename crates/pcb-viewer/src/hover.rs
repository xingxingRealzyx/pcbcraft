//! Pick electrical nets from the same triangles that are sent to the GPU.
//! Per-primitive bounds make most pointer samples cheap even on dense boards.
use std::ops::Range;

use crate::tess::{Mesh, Scene};
use pcb_ir::EntityId;

pub(crate) struct CopperItem {
    pub(crate) net: Option<EntityId>,
    indices: Range<usize>,
    min: [f32; 2],
    max: [f32; 2],
}

impl CopperItem {
    pub(crate) fn from_mesh(
        net: Option<EntityId>,
        mesh: &Mesh,
        first_vertex: usize,
        first_index: usize,
    ) -> Option<Self> {
        let indices = first_index..mesh.indices.len();
        if indices.is_empty() {
            return None;
        }
        let vertices = first_vertex..mesh.vertices.len();
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for v in &mesh.vertices[vertices.clone()] {
            for i in 0..2 {
                min[i] = min[i].min(v.pos[i]);
                max[i] = max[i].max(v.pos[i]);
            }
        }
        Some(Self {
            net,
            indices,
            min,
            max,
        })
    }

    fn contains(&self, mesh: &Mesh, p: [f32; 2]) -> bool {
        if (0..2).any(|i| p[i] < self.min[i] || p[i] > self.max[i]) {
            return false;
        }
        mesh.indices[self.indices.clone()].chunks_exact(3).any(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.vertices[i as usize].pos);
            let cross = |u: [f32; 2], v: [f32; 2], w: [f32; 2]| {
                (v[0] - u[0]) * (w[1] - u[1]) - (v[1] - u[1]) * (w[0] - u[0])
            };
            let area = cross(a, b, c);
            if area == 0.0 {
                return false;
            }
            [cross(a, b, p), cross(b, c, p), cross(c, a, p)]
                .iter()
                .all(|x| x * area >= 0.0)
        })
    }
}

impl Scene {
    pub(crate) fn net_at(&self, p: [f32; 2], visible: &[bool]) -> Option<EntityId> {
        for (layer, _) in self.layers.iter().zip(visible).rev().filter(|(_, on)| **on) {
            if let Some(item) = layer
                .copper
                .iter()
                .rev()
                .find(|item| item.contains(&layer.mesh, p))
            {
                return item.net;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use pcb_render::{build, raster::Theme};

    #[test]
    fn samples_visible_copper_and_retains_the_same_net_slot_across_every_shape() {
        let report = pcb_io::kicad::parse(
            r#"(kicad_pcb (version 20260206)
          (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
          (segment (start 0 0) (end 2 0) (width .15) (layer "F.Cu") (net "SDA"))
          (arc (start 2 0) (mid 3 -1) (end 4 0) (width .15) (layer "F.Cu") (net "SDA"))
          (via (at 4 0) (size .8) (drill .3) (layers "F.Cu" "B.Cu") (net "SDA"))
          (footprint "R" (at 5 0) (layer "F.Cu")
             (pad "1" smd rect (at 0 0 45) (size 1 .6) (layers "F.Cu") (net "SDA")))
          (segment (start 0 0) (end 2 0) (width .5) (layer "B.Cu") (net "SCL"))
          (zone (net "SDA") (layer "F.Cu") (polygon (pts (xy 8 0) (xy 11 0) (xy 11 3)))
             (filled_polygon (layer "F.Cu") (pts (xy 8 0) (xy 11 0) (xy 11 3))))
        )"#,
            "hover",
        )
        .unwrap();
        let (list, owners) = build::editable_draw_list(&report.doc, &report.zone_fills);
        let scene = crate::tess::tessellate(&list, &report.doc, &Theme::default(), &owners);
        let id = |name| report.doc.nets.iter().find(|n| n.name == name).unwrap().id;
        let sda = id("SDA");
        let scl = id("SCL");
        let front: Vec<_> = scene
            .layers
            .iter()
            .map(|l| l.layer == pcb_ir::LayerId(0))
            .collect();
        let back: Vec<_> = front.iter().map(|on| !on).collect();
        for (position, name) in [
            ([1., 0.], "track"),
            ([3., -1.], "arc"),
            ([4., 0.], "via"),
            ([5., 0.], "land"),
            ([10.5, 1.], "pour"),
        ] {
            assert_eq!(scene.net_at(position, &front), Some(sda), "{name}");
        }
        assert_eq!(scene.net_at([3., 0.], &front), None); // Empty chord of the arc.
        assert_eq!(scene.net_at([1., 0.], &back), Some(scl));
        assert_eq!(scene.net_at([1., 0.], &[true, true]), Some(sda));
        assert_eq!(scene.net_at([5., 0.], &back), None);
        assert_eq!(scene.net_at([4., 0.], &[false, false]), None);
        assert_eq!(scene.net_at([50., 20.], &front), None);
        for layer in &scene.layers {
            for item in &layer.copper {
                let expected = scene.net_slots[&item.net.unwrap()];
                assert!(
                    layer.mesh.indices[item.indices.clone()]
                        .iter()
                        .all(|&i| layer.mesh.vertices[i as usize].net_slot == expected)
                );
            }
        }
        assert!(scene.drills.vertices.iter().all(|v| v.net_slot == 0));
    }
}

#[cfg(test)]
mod gpu_tests {
    use pcb_render::{build, raster::Theme};

    #[test]
    fn framebuffer_hover_brightens_each_layer_in_its_original_hue() {
        let report = pcb_io::kicad::parse(r#"(kicad_pcb (version 20260206)
          (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
          (gr_rect (start 0 0) (end 20 20) (layer "Edge.Cuts") (stroke (width 0.1)))
          (segment (start 4 8) (end 16 8) (width 1) (layer "F.Cu") (net "SHARED"))
          (segment (start 4 10) (end 16 10) (width 1) (layer "B.Cu") (net "SHARED"))
          (segment (start 4 12) (end 16 12) (width 1) (layer "F.Cu") (net "OTHER"))
          (zone (net "SHARED") (layer "B.Cu") (polygon (pts (xy 6 14) (xy 14 14) (xy 14 18) (xy 6 18)))
            (filled_polygon (layer "B.Cu") (pts (xy 6 14) (xy 14 14) (xy 14 18) (xy 6 18))))
        )"#, "hover").unwrap();
        let theme = Theme::default();
        let (list, owners) = build::editable_draw_list(&report.doc, &report.zone_fills);
        let scene = crate::tess::tessellate(&list, &report.doc, &theme, &owners);
        let shared = scene
            .net_at([10., 8.], &vec![true; scene.layers.len()])
            .unwrap();
        let slot = scene.net_slots[&shared];
        let path =
            std::env::temp_dir().join(format!("pcb-view-hover-{}.png", pcb_ir::EntityId::new().0));
        let mut samples = Vec::new();
        for hover_slot in [0, slot] {
            match crate::render_headless(&scene, &report.doc, 256, &theme, &path, None, hover_slot)
            {
                Err(e) if e.starts_with("没有可用的 GPU 适配器") => return,
                result => result.expect("offscreen rendering"),
            }
            let mut png = png::Decoder::new(std::fs::File::open(&path).unwrap())
                .read_info()
                .unwrap();
            let mut bytes = vec![0; png.output_buffer_size()];
            let info = png.next_frame(&mut bytes).unwrap();
            // Center of each object, away from the HUD, holes, and AA boundaries.
            let pixel = |y: usize| -> [u8; 3] {
                let i = 4 * (y * info.width as usize + 128);
                bytes[i..i + 3].try_into().unwrap()
            };
            samples.push([pixel(104), pixel(128), pixel(152), pixel(199)]);
        }
        std::fs::remove_file(&path).unwrap();
        let verify = |got: [u8; 3], expected: [u8; 3]| {
            assert!(
                got.iter().zip(expected).all(|(x, y)| x.abs_diff(y) <= 1),
                "sample {got:?} differs from {expected:?}"
            );
        };
        verify(samples[0][0], [200, 60, 60]);
        verify(samples[0][1], [80, 130, 200]);
        verify(samples[1][0], [243, 73, 73]); // proportional sRGB lift of top copper
        verify(samples[1][1], [97, 158, 243]); // same net, distinct blue inner/underside
        assert_eq!(samples[0][2], samples[1][2]);
        // A cached copper island uses the same transformed color with its original alpha.
        let blend = |rgb: [u8; 3]| {
            rgb.map(|v| {
                let channel = crate::tess::srgb_to_linear(f32::from(v) / 255.) * 90. / 255.
                    + crate::tess::srgb_to_linear(16. / 255.) * (1. - 90. / 255.);
                ((1.055 * channel.powf(1. / 2.4) - 0.055) * 255.).round() as u8
            })
        };
        verify(samples[0][3], blend([80, 130, 200]));
        verify(samples[1][3], blend([97, 158, 243]));
    }
}
