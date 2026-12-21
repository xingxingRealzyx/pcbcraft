//! `pcb-view`：wgpu 后端。
//!
//! 两种用法：
//!
//! ```bash
//! pcb-view board.kicad_pcb                 # 开窗口，滚轮缩放、拖动平移
//! pcb-view board.kicad_pcb --out x.png     # 无头出图，用于回归
//! ```
//!
//! 无头模式不是退而求其次：它就是「同一份指令、两个后端」里 wgpu 这一半的
//! 验证手段 —— 没有窗口也能证明几何画得对（AGENT.md R2）。

mod gpu;
mod hover;
mod hud;
mod pick;
mod tess;
mod window;

use std::path::PathBuf;
use std::process::ExitCode;

use pcb_render::raster::Theme;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        usage();
        return ExitCode::SUCCESS;
    }

    let path = PathBuf::from(&args[0]);
    let mut out: Option<PathBuf> = None;
    let mut size: u32 = 1400;
    let mut all_layers = false;
    let mut pick_at: Option<[f32; 2]> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--all-layers" => all_layers = true,
            "--out" | "-o" => {
                i += 1;
                out = args.get(i).map(PathBuf::from);
            }
            "--size" => {
                i += 1;
                size = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(size);
            }
            "--pick" => {
                i += 1;
                pick_at = args.get(i).and_then(|s| {
                    let n: Vec<f32> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    (n.len() == 2).then(|| [n[0], n[1]])
                });
            }
            other => {
                eprintln!("未知参数: {other}");
                usage();
                return ExitCode::FAILURE;
            }
        }
        i += 1;
    }

    let report = match pcb_io::read_kicad_pcb(&path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };

    let theme = Theme::default();
    let (mut list, owners) = pcb_render::build::editable_draw_list(&report.doc, &report.zone_fills);
    if out.is_some() && !all_layers {
        list.layers
            .retain(|l| pcb_render::raster::front_layer(&report.doc, l.layer));
    }
    let scene = tess::tessellate(&list, &report.doc, &theme, &owners);
    let tris: usize = scene.layers.iter().map(|l| l.mesh.triangle_count()).sum();
    let verts: usize = scene.layers.iter().map(|l| l.mesh.vertex_count()).sum();
    eprintln!(
        "三角化: {} 层 / {} 顶点 / {} 三角形",
        scene.layers.len(),
        verts,
        tris
    );

    match out {
        Some(file) => match render_headless(&scene, &report.doc, size, &theme, &file, pick_at, 0) {
            Ok(()) => {
                println!("已渲染 {}", file.display());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        None => match window::run(scene, report.doc, theme, pick_at, all_layers) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
    }
}

/// 无头渲染：离屏纹理 → 读回 → PNG。
fn render_headless(
    scene: &tess::Scene,
    doc: &pcb_ir::Document,
    size: u32,
    theme: &Theme,
    out: &std::path::Path,
    pick_at: Option<[f32; 2]>,
    hover_slot: u32,
) -> Result<(), String> {
    let (min, max) = scene.bounds.ok_or("板子没有可渲染的内容")?;
    let dims = aspect_size(min, max, size);

    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .map_err(|e| format!("没有可用的 GPU 适配器: {e}"))?;

    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("pcb-view"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        memory_hints: wgpu::MemoryHints::default(),
        trace: wgpu::Trace::Off,
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
    }))
    .map_err(|e| format!("创建设备失败: {e}"))?;

    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("target"),
        size: wgpu::Extent3d {
            width: dims.0,
            height: dims.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

    let renderer = gpu::Renderer::new(&device, format);
    let mut meshes: Vec<gpu::GpuMesh> = scene
        .layers
        .iter()
        .map(|l| gpu::GpuMesh::upload(&device, &l.mesh))
        .collect();
    meshes.push(gpu::GpuMesh::upload(&device, &scene.drills));

    // 选中高亮（世界坐标，跟板子一起变换）
    let selection = pick_at.and_then(|at| {
        pick::pick(doc, at, 0.5, |id| {
            scene.layers.iter().any(|l| l.layer == id)
        })
    });
    if let Some(sel) = &selection {
        let items = pick::highlight(doc, sel);
        let mesh = tess::tessellate_items(&items, [255, 215, 64, 255]);
        meshes.push(gpu::GpuMesh::upload(&device, &mesh));
    }
    let refs: Vec<&gpu::GpuMesh> = meshes.iter().collect();

    // HUD（裁剪空间，不跟缩放走）
    let mut lines = vec![
        hud::Line::strong(format!("PCBCraft - {}", doc.name)),
        hud::Line::plain(format!(
            "{} layers / {} parts",
            scene.layers.len(),
            doc.footprints.len()
        )),
    ];
    if let Some(sel) = &selection {
        lines.push(hud::Line::strong(format!(
            "pick: {}",
            pick::describe(doc, sel)
        )));
    }
    let hud_mesh = hud::build(&lines, dims);
    let hud_gpu = gpu::GpuMesh::upload(&device, &hud_mesh);

    // 让板子恰好铺满画面
    let center = [min[0].midpoint(max[0]), min[1].midpoint(max[1])];
    let span = (max[0] - min[0]).max(max[1] - min[1]).max(0.001);
    let mut camera = gpu::Camera::new(
        center,
        span / (f32::from(u16::try_from(size).unwrap_or(u16::MAX)) * 0.92),
        dims,
    );

    camera.hovered = hover_slot;
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("pcb") });
    renderer.draw_world(
        &queue,
        &mut encoder,
        &view,
        &refs,
        camera,
        background(theme),
    );
    renderer.draw_screen(&mut encoder, &view, &[&hud_gpu]);

    submit_and_readback(&device, &queue, encoder, &texture, dims, out)
}

/// 提交、读回、写 PNG。
fn submit_and_readback(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mut encoder: wgpu::CommandEncoder,
    texture: &wgpu::Texture,
    dims: (u32, u32),
    out: &std::path::Path,
) -> Result<(), String> {
    // 读回：每行按 256 字节对齐
    let bytes_per_pixel = 4u32;
    let unpadded = dims.0 * bytes_per_pixel;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded = unpadded.div_ceil(align) * align;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: u64::from(padded) * u64::from(dims.1),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(dims.1),
            },
        },
        wgpu::Extent3d {
            width: dims.0,
            height: dims.1,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));

    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .map_err(|e| format!("等待 GPU 失败: {e}"))?;

    let data = slice
        .get_mapped_range()
        .map_err(|e| format!("读取回传缓冲失败: {e}"))?;
    let mut rgba = Vec::with_capacity((unpadded * dims.1) as usize);
    for row in 0..dims.1 {
        let start = (row * padded) as usize;
        rgba.extend_from_slice(&data[start..start + unpadded as usize]);
    }
    drop(data);
    buffer.unmap();

    let file = std::fs::File::create(out).map_err(|e| format!("写文件失败: {e}"))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), dims.0, dims.1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(&rgba))
        .map_err(|e| format!("PNG 编码失败: {e}"))?;
    Ok(())
}

fn background(theme: &Theme) -> wgpu::Color {
    let c = tess::to_f32(theme.background);
    wgpu::Color {
        r: f64::from(c[0]),
        g: f64::from(c[1]),
        b: f64::from(c[2]),
        a: 1.0,
    }
}

/// 按板子长宽比定画布。
fn aspect_size(min: [f32; 2], max: [f32; 2], longest: u32) -> (u32, u32) {
    let w = (max[0] - min[0]).max(0.001);
    let h = (max[1] - min[1]).max(0.001);
    let scale = longest as f32 / w.max(h);
    (
        ((w * scale).ceil() as u32).max(1),
        ((h * scale).ceil() as u32).max(1),
    )
}

fn usage() {
    eprintln!("用法: pcb-view <board.kicad_pcb> [--out <png>] [--size <px>] [--all-layers]");
    eprintln!("不给 --out 就开窗口。");
}
