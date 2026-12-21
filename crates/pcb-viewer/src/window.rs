//! 交互窗口：层可见性、选中高亮、HUD。

use std::sync::Arc;

use pcb_ir::Document;
use pcb_render::raster::Theme;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

use crate::gpu::{Camera, GpuMesh, Renderer};
use crate::hud;
use crate::pick::{self, Pick};
use crate::tess::{self, Scene};

/// 开窗口。
///
/// # Errors
/// 事件循环创建失败或 GPU 初始化失败时返回错误。
pub fn run(
    scene: Scene,
    doc: Document,
    theme: Theme,
    pick_at: Option<[f32; 2]>,
    all_layers: bool,
) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| format!("事件循环创建失败: {e}"))?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let visible = scene
        .layers
        .iter()
        .map(|l| all_layers || pcb_render::raster::front_layer(&doc, l.layer))
        .collect();
    let mut app = App {
        state: None,
        scene,
        doc,
        theme,
        center: [0.0, 0.0],
        zoom: 0.05,
        visible,
        selection: None,
        hover_net: None,
        pick_at,
        press: None,
        dragging: false,
        last_cursor: None,
    };
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("事件循环失败: {e}"))
}

struct State {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    layers: Vec<GpuMesh>,
    drills: GpuMesh,
    highlight: Option<GpuMesh>,
    hud: GpuMesh,
}

struct App {
    state: Option<State>,
    scene: Scene,
    doc: Document,
    theme: Theme,
    center: [f32; 2],
    zoom: f32,
    /// 与 `scene.layers` 一一对应。
    visible: Vec<bool>,
    selection: Option<Pick>,
    hover_net: Option<pcb_ir::EntityId>,
    /// 启动时先选中某个位置（板面毫米），用于脚本化截图与调试。
    pick_at: Option<[f32; 2]>,
    /// 按下时的像素位置，用来区分「点击」和「拖动」。
    press: Option<(f32, f32)>,
    dragging: bool,
    last_cursor: Option<(f64, f64)>,
}

impl App {
    fn layer_lines(&self) -> Vec<hud::Line> {
        let mut lines = vec![hud::Line::strong(format!("PCBCraft - {}", self.doc.name))];
        for (i, l) in self.scene.layers.iter().enumerate() {
            let name = self
                .doc
                .layers
                .iter()
                .find(|x| x.id == l.layer)
                .map_or("?", |x| x.name.as_str());
            let shown = if self.visible.get(i).copied().unwrap_or(true) {
                "[x]"
            } else {
                "[ ]"
            };
            let key = if i < 9 {
                format!("{}", i + 1)
            } else {
                " ".to_string()
            };
            lines.push(hud::Line::plain(format!("{key} {shown} {name}")));
        }
        if let Some(net) = self.hover_net.and_then(|id| self.doc.net_name(id)) {
            lines.push(hud::Line::strong(format!("Net: {net}")));
        }
        if let Some(sel) = &self.selection {
            lines.push(hud::Line::strong(format!(
                "pick: {}",
                pick::describe(&self.doc, sel)
            )));
        }
        lines.push(hud::Line::plain(
            "1-9 layer  0 all  LMB pick  Esc clear  Q quit",
        ));
        lines
    }

    fn rebuild_hud(&mut self) {
        let Some(size) = self
            .state
            .as_ref()
            .map(|s| (s.config.width, s.config.height))
        else {
            return;
        };
        let lines = self.layer_lines();
        let mesh = hud::build(&lines, size);
        if let Some(state) = self.state.as_mut() {
            state.hud = GpuMesh::upload(&state.device, &mesh);
        }
    }

    fn rebuild_highlight(&mut self) {
        if self.state.is_none() {
            return;
        }
        let mesh = self.selection.as_ref().map(|sel| {
            let items = pick::highlight(&self.doc, sel);
            tess::tessellate_items(&items, [255, 215, 64, 255])
        });
        if let Some(state) = self.state.as_mut() {
            state.highlight = mesh.map(|m| GpuMesh::upload(&state.device, &m));
        }
    }

    /// 像素坐标 → 板面毫米。
    fn cursor_to_world(&self, x: f64, y: f64) -> [f32; 2] {
        let Some(state) = self.state.as_ref() else {
            return [0.0, 0.0];
        };
        let w = state.config.width.max(1) as f32;
        let h = state.config.height.max(1) as f32;
        let camera = Camera::new(
            self.center,
            self.zoom,
            (state.config.width, state.config.height),
        );
        let cx = (2.0 * x as f32 / w - 1.0 - camera.offset[0]) / camera.scale[0];
        let cy = (1.0 - 2.0 * y as f32 / h - camera.offset[1]) / camera.scale[1];
        [cx, cy]
    }

    fn pick_visible(&self, at: [f32; 2]) -> Option<Pick> {
        pick::pick(&self.doc, at, self.zoom * 6.0, |id| {
            self.scene
                .layers
                .iter()
                .zip(&self.visible)
                .any(|(layer, on)| layer.layer == id && *on)
        })
    }

    fn set_hover(&mut self, net: Option<pcb_ir::EntityId>) {
        if self.hover_net == net {
            return;
        }
        self.hover_net = net;
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
        self.rebuild_hud();
    }

    fn do_pick(&mut self, x: f64, y: f64) {
        let world = self.cursor_to_world(x, y);
        self.selection = self.pick_visible(world);
        self.rebuild_highlight();
        self.rebuild_hud();
    }

    fn moved_enough(&self, pos: (f64, f64)) -> bool {
        match self.press {
            Some((px, py)) => {
                ((pos.0 as f32 - px).powi(2) + (pos.1 as f32 - py).powi(2)).sqrt() > 4.0
            }
            None => false,
        }
    }
}

impl App {
    /// 键盘：切层、取消选中、退出。
    fn on_key(&mut self, event_loop: &ActiveEventLoop, key: &Key) {
        match key {
            Key::Named(NamedKey::Escape) => {
                if self.selection.take().is_some() {
                    self.rebuild_highlight();
                    self.rebuild_hud();
                } else {
                    event_loop.exit();
                }
            }
            Key::Character(c) => match c.as_str() {
                "q" => event_loop.exit(),
                "0" => {
                    let all_on = self.visible.iter().all(|v| *v);
                    self.visible.iter_mut().for_each(|v| *v = !all_on);
                    self.set_hover(None);
                    self.rebuild_hud();
                }
                digit => {
                    if let Ok(n) = digit.parse::<usize>() {
                        if n >= 1 && n <= self.scene.layers.len() {
                            if let Some(v) = self.visible.get_mut(n - 1) {
                                *v = !*v;
                                self.set_hover(None);
                            }
                            self.rebuild_hud();
                        }
                    }
                }
            },
            _ => {}
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        match State::new(event_loop, &self.scene, &self.theme) {
            Ok(state) => {
                let viewport = state.window.inner_size();
                self.state = Some(state);
                if let Some((min, max)) = self.scene.bounds {
                    self.center = [min[0].midpoint(max[0]), min[1].midpoint(max[1])];
                    let x_scale = (max[0] - min[0]) / viewport.width.max(1) as f32;
                    let y_scale = (max[1] - min[1]) / viewport.height.max(1) as f32;
                    self.zoom = x_scale.max(y_scale).max(1e-6) / 0.92;
                }
                if let Some(at) = self.pick_at {
                    self.selection = self.pick_visible(at);
                    self.rebuild_highlight();
                }
                self.rebuild_hud();
            }
            Err(e) => {
                eprintln!("{e}");
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if self.state.is_none() {
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return;
                }
                {
                    let key = event.logical_key.clone();
                    self.on_key(event_loop, &key);
                }
            }
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    if let Some(state) = self.state.as_mut() {
                        state.config.width = size.width;
                        state.config.height = size.height;
                        state.surface.configure(&state.device, &state.config);
                    }
                    self.rebuild_hud();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.set_hover(None);
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(p) => p.y / 40.0,
                };
                self.zoom *= 0.9_f32.powf(steps as f32);
                if let Some(state) = self.state.as_ref() {
                    state.window.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                state: button_state,
                button: MouseButton::Left,
                ..
            } => {
                if button_state == ElementState::Pressed {
                    self.press = self.last_cursor.map(|(x, y)| (x as f32, y as f32));
                    self.dragging = false;
                } else {
                    let moved = match (self.press, self.last_cursor) {
                        (Some((px, py)), Some((x, y))) => {
                            ((x as f32 - px).powi(2) + (y as f32 - py).powi(2)).sqrt()
                        }
                        _ => 0.0,
                    };
                    if moved < 4.0 {
                        if let Some((x, y)) = self.last_cursor {
                            self.do_pick(x, y);
                        }
                    }
                    self.dragging = false;
                    self.press = None;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let pos = (position.x, position.y);
                if (self.dragging || self.moved_enough(pos)) && self.press.is_some() {
                    if let Some(last) = self.last_cursor {
                        self.center[0] -= (pos.0 - last.0) as f32 * self.zoom;
                        self.center[1] -= (pos.1 - last.1) as f32 * self.zoom;
                        self.dragging = true;
                        if let Some(state) = self.state.as_ref() {
                            state.window.request_redraw();
                        }
                    }
                }
                if self.dragging {
                    self.set_hover(None);
                } else {
                    let at = self.cursor_to_world(pos.0, pos.1);
                    self.set_hover(self.scene.net_at(at, &self.visible));
                }
                self.last_cursor = Some(pos);
            }
            WindowEvent::CursorLeft { .. } | WindowEvent::Focused(false) => {
                self.last_cursor = None;
                self.set_hover(None);
            }
            WindowEvent::RedrawRequested => {
                if let Some(state) = self.state.as_mut() {
                    let slot = self
                        .hover_net
                        .and_then(|net| self.scene.net_slots.get(&net))
                        .copied()
                        .unwrap_or(0);
                    state.draw(&self.theme, self.center, self.zoom, &self.visible, slot);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }
}

impl State {
    fn new(event_loop: &ActiveEventLoop, scene: &Scene, theme: &Theme) -> Result<Self, String> {
        let window = Arc::new(
            event_loop
                .create_window(
                    Window::default_attributes()
                        .with_title("PCBCraft")
                        .with_inner_size(winit::dpi::LogicalSize::new(1400.0, 900.0)),
                )
                .map_err(|e| format!("建窗口失败: {e}"))?,
        );

        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| format!("建表面失败: {e}"))?;

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("没有可用的 GPU: {e}"))?;

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("pcb-view"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::default(),
            trace: wgpu::Trace::Off,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
        }))
        .map_err(|e| format!("创建设备失败: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .unwrap_or(caps.formats[0]);
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);

        let renderer = Renderer::new(&device, format);
        let layers = scene
            .layers
            .iter()
            .map(|l| GpuMesh::upload(&device, &l.mesh))
            .collect();
        let drills = GpuMesh::upload(&device, &scene.drills);
        let hud = GpuMesh::upload(&device, &crate::tess::Mesh::default());
        let _ = theme;

        Ok(Self {
            window,
            surface,
            device,
            queue,
            config,
            renderer,
            layers,
            drills,
            highlight: None,
            hud,
        })
    }

    fn draw(
        &mut self,
        theme: &Theme,
        center: [f32; 2],
        zoom: f32,
        visible: &[bool],
        hover_slot: u32,
    ) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut camera = Camera::new(center, zoom, (self.config.width, self.config.height));
        camera.hovered = hover_slot;

        let mut meshes: Vec<&GpuMesh> = self
            .layers
            .iter()
            .enumerate()
            .filter(|(i, _)| visible.get(*i).copied().unwrap_or(true))
            .map(|(_, m)| m)
            .collect();
        meshes.push(&self.drills);
        if let Some(h) = &self.highlight {
            meshes.push(h);
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        self.renderer.draw_world(
            &self.queue,
            &mut encoder,
            &view,
            &meshes,
            camera,
            background(theme),
        );
        self.renderer.draw_screen(&mut encoder, &view, &[&self.hud]);
        self.queue.submit(Some(encoder.finish()));
        self.queue.present(frame);
    }
}

fn background(theme: &Theme) -> wgpu::Color {
    let c = crate::tess::to_f32(theme.background);
    wgpu::Color {
        r: f64::from(c[0]),
        g: f64::from(c[1]),
        b: f64::from(c[2]),
        a: 1.0,
    }
}
