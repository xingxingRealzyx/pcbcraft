//! wgpu 后端：把三角化结果画出来。
//!
//! 一份管线同时服务两种目标：窗口的表面（交互）和离屏纹理（无头出图）。
//! 两者唯一的区别是目标格式 —— 这正是 AGENT.md R2 想要的形状：
//! 同一个指令列表，两个后端（tiny-skia / wgpu），同一份几何。

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt as _;

use crate::tess::{Mesh, Vertex};

/// 相机：板面毫米 → 裁剪空间。
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Camera {
    /// 缩放：每毫米多少裁剪空间单位。
    pub scale: [f32; 2],
    /// 平移。
    pub offset: [f32; 2],
    /// Zero disables hover; a nonzero slot brightens that net in normal layer order.
    pub hovered: u32,
    padding: [u32; 3],
}

impl Camera {
    /// 把 `center` 放到画面中心，`zoom` 是**每像素多少毫米**。
    #[must_use]
    pub fn new(center: [f32; 2], zoom: f32, size: (u32, u32)) -> Self {
        let w = size.0.max(1) as f32;
        let h = size.1.max(1) as f32;
        let zoom = zoom.max(1e-6);
        let sx = 2.0 / (w * zoom);
        let sy = -2.0 / (h * zoom);
        Self {
            scale: [sx, sy],
            offset: [-center[0] * sx, -center[1] * sy],
            hovered: 0,
            padding: [0; 3],
        }
    }
}

/// 画一条网格。
pub struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

impl GpuMesh {
    /// 上传到显存。
    #[must_use]
    pub fn upload(device: &wgpu::Device, mesh: &Mesh) -> Self {
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("pcb vertices"),
            contents: bytemuck::cast_slice(&mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("pcb indices"),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            vertices,
            indices,
            count: u32::try_from(mesh.indices.len()).unwrap_or(0),
        }
    }
}

/// 一条渲染管线 + 相机。
pub struct Renderer {
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::Buffer,
    world: wgpu::BindGroup,
    /// 单位矩阵：HUD 与高亮用它，坐标已经是裁剪空间
    screen: wgpu::BindGroup,
}

impl Renderer {
    /// 针对某种目标格式建管线。
    #[must_use]
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pcb shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera"),
            size: std::mem::size_of::<Camera>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let world = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });

        // 缩放 1、平移 0：顶点直接当裁剪空间用。
        // 必须把数据写进去 —— 空缓冲全零，HUD 会缩成一个点。
        let identity_camera = Camera {
            scale: [1.0, 1.0],
            offset: [0.0, 0.0],
            hovered: 0,
            padding: [0; 3],
        };
        let identity = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("identity"),
                contents: bytemuck::bytes_of(&identity_camera),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let screen = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("screen"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: identity.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pcb layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });

        let pipeline = build_pipeline(device, &pipeline_layout, format, &shader);

        Self {
            pipeline,
            camera,
            world,
            screen,
        }
    }

    /// 画一层网格（世界坐标）。
    pub fn draw_world(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        meshes: &[&GpuMesh],
        camera: Camera,
        background: wgpu::Color,
    ) {
        queue.write_buffer(&self.camera, 0, bytemuck::bytes_of(&camera));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("pcb"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(background),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.world, &[]);
        for mesh in meshes {
            if mesh.count == 0 {
                continue;
            }
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.count, 0, 0..1);
        }
    }

    /// 画叠加层（HUD / 高亮），坐标已经是裁剪空间。
    pub fn draw_screen(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        meshes: &[&GpuMesh],
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("overlay"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.screen, &[]);
        for mesh in meshes {
            if mesh.count == 0 {
                continue;
            }
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.count, 0, 0..1);
        }
    }
}

/// 建管线：顶点布局 + 混合。
fn build_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("pcb pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute {
                        offset: 0,
                        shader_location: 0,
                        format: wgpu::VertexFormat::Float32x2,
                    },
                    wgpu::VertexAttribute {
                        offset: 8,
                        shader_location: 1,
                        format: wgpu::VertexFormat::Float32x4,
                    },
                    wgpu::VertexAttribute {
                        offset: 24,
                        shader_location: 2,
                        format: wgpu::VertexFormat::Uint32,
                    },
                ],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

const SHADER: &str = r"
struct Camera {
    scale: vec2<f32>,
    offset: vec2<f32>,
    hovered: u32,
};
@group(0) @binding(0) var<uniform> camera: Camera;

struct In {
    @location(0) pos: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) net_slot: u32,
};
struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

// Colors arrive in linear light. HSV value is the peak sRGB channel;
// scaling all sRGB channels together keeps the original hue and saturation.
fn brighten(linear: vec3<f32>) -> vec3<f32> {
    let rgb = select(1.055 * pow(linear, vec3<f32>(1.0 / 2.4)) - 0.055,
                     12.92 * linear, linear <= vec3<f32>(0.0031308));
    let value = max(max(rgb.r, rgb.g), rgb.b);
    let lifted = value + (1.0 - value) * 0.78;
    var bright = vec3<f32>(lifted);
    if value > 0.0 {
        bright = rgb * (lifted / value);
    }
    return select(pow((bright + 0.055) / 1.055, vec3<f32>(2.4)),
                  bright / 12.92, bright <= vec3<f32>(0.04045));
}

@vertex
fn vs(input: In) -> Out {
    var out: Out;
    out.clip = vec4<f32>(input.pos * camera.scale + camera.offset, 0.0, 1.0);
    out.color = input.color;
    if input.net_slot != 0u && input.net_slot == camera.hovered {
        out.color = vec4<f32>(brighten(input.color.rgb), input.color.a);
    }
    return out;
}

@fragment
fn fs(input: Out) -> @location(0) vec4<f32> {
    return input.color;
}
";
