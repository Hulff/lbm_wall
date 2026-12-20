//! winit window backend for previewing scenes on any desktop.

use crate::app::{App, Stats};
use crate::control::ControlServer;
use crate::render::{pick_surface_format, Renderer};
use crate::workers::{ExportRequest, ExportWorker, WeatherWorker};
use lbm_core::{FillMode, FilterMode, PanMode, ScaleMode, Weather};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

struct GpuState {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
}

struct WindowApp {
    app: App,
    gpu: Option<GpuState>,
    control: ControlServer,
    weather: Option<WeatherWorker>,
    export: Option<ExportWorker>,
    last_export_check: Instant,
    stats: Stats,
    show_stats: bool,
    last_title_update: Instant,
    next_deadline: Option<Instant>,
    modifiers: ModifiersState,
}

impl WindowApp {
    fn refresh_title(&mut self, force: bool) {
        let now = Instant::now();
        if !force && now.duration_since(self.last_title_update) < Duration::from_millis(250) {
            return;
        }
        let Some(gpu) = &self.gpu else { return };
        self.last_title_update = now;
        let secs = self.app.secs_of_day() as u64 % 86400;
        let (hh, mm) = (secs / 3600, (secs % 3600) / 60);
        let (fps, ms) = self.stats.fps_and_ms();
        let mode = if self.app.smooth_cycle { "suave" } else { "discreto" };
        let wx = if self.app.weather_override.is_none() {
            format!("{}(auto)", self.app.weather_name())
        } else {
            self.app.weather_name().to_string()
        };
        let warp = if (self.app.time_warp - 1.0).abs() > 1e-6 {
            format!(" | {}x", self.app.time_warp)
        } else {
            String::new()
        };
        let spd = if (self.app.cycle_speed - 1.0).abs() > 1e-6 {
            format!(" | cyc {}x", self.app.cycle_speed)
        } else {
            String::new()
        };
        let sm = match self.app.scale_mode {
            ScaleMode::Cover => format!("cover({:.2})", self.app.offset_y),
            ScaleMode::Fit => "fit".into(),
            ScaleMode::Integer => "int".into(),
        };
        let filt = match self.app.filter {
            FilterMode::Nearest => "nearest",
            FilterMode::SharpBilinear => "sharp",
            FilterMode::Smooth => "smooth",
        };
        let pan_s = if self.app.pan == PanMode::Slow && self.app.scale_mode == ScaleMode::Cover {
            " pan"
        } else {
            ""
        };
        let rain_s = if self.app.rain_overlay { " rain" } else { "" };
        let paused = if self.app.is_effectively_paused() { " | PAUSED" } else { "" };
        let title = format!(
            "lbm_wall | {hh:02}:{mm:02}{warp} | {wx} | {sm} {filt}{pan_s}{rain_s} | {mode}{spd} | {fps:.1} fps ({ms:.2} ms){paused}"
        );
        gpu.window.set_title(&title);
    }
    fn drain_control(&mut self, event_loop: &ActiveEventLoop) {
        while let Some(msg) = self.control.try_recv() {
            let (reply, quit, scene_changed, need_redraw) = self.app.handle_command(msg.cmd);
            if scene_changed {
                if let Some(gpu) = &mut self.gpu {
                    gpu.renderer.set_scene(&self.app.scene);
                }
            }
            let _ = msg.reply.send(reply);
            if quit {
                event_loop.exit();
                return;
            }
            if need_redraw {
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
        }
    }

    fn draw(&mut self) {
        let now = Instant::now();
        let latest_w = self.weather.as_ref().map(|w| w.latest());
        self.app.tick(now, latest_w);

        let Some(gpu) = &mut self.gpu else { return };
        if gpu.config.width == 0 || gpu.config.height == 0 {
            return;
        }

        let (pal, grade) = self.app.current_palette_and_grade();
        let eff_oy = self.app.effective_offset_y(gpu.config.width, gpu.config.height);
        let rain = (self.app.anim_t as f32, self.app.rain_strength());
        if self.app.frame_if_changed(&pal, &grade, eff_oy) {
            let framing = self.app.framing(gpu.config.width, gpu.config.height);
            gpu.renderer.upload_palette(&pal);
            let need_blur = self.app.fill == FillMode::Blur
                && framing.has_bars(gpu.config.width, gpu.config.height);
            gpu.renderer.maybe_update_blur(&pal, &grade, need_blur);

            match gpu.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(tex) => {
                    let view = tex.texture.create_view(&wgpu::TextureViewDescriptor::default());
                    gpu.renderer.render_to_view(
                        &view,
                        (gpu.config.width, gpu.config.height),
                        &framing,
                        &grade,
                        self.app.filter,
                        self.app.fill,
                        rain,
                    );
                    gpu.renderer.queue().present(tex);
                    self.app.frames += 1;
                    self.stats.record_draw(Instant::now(), now.elapsed());
                }
                wgpu::CurrentSurfaceTexture::Suboptimal(tex) => {
                    let view = tex.texture.create_view(&wgpu::TextureViewDescriptor::default());
                    gpu.renderer.render_to_view(
                        &view,
                        (gpu.config.width, gpu.config.height),
                        &framing,
                        &grade,
                        self.app.filter,
                        self.app.fill,
                        rain,
                    );
                    gpu.renderer.queue().present(tex);
                    self.app.frames += 1;
                    self.stats.record_draw(Instant::now(), now.elapsed());
                    gpu.surface.configure(gpu.renderer.device(), &gpu.config);
                }
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    self.app.invalidate_frame();
                    gpu.surface.configure(gpu.renderer.device(), &gpu.config);
                }
                wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                    self.app.invalidate_frame();
                }
                wgpu::CurrentSurfaceTexture::Validation => {
                    eprintln!("wgpu surface validation error");
                }
            }
        } else {
            self.stats.frames_skipped += 1;
        }

        if let Some(ew) = &self.export {
            if now.duration_since(self.last_export_check) >= Duration::from_secs(60) {
                self.last_export_check = now;
                ew.submit(ExportRequest::from_scene(
                    &self.app.scene,
                    self.app.secs_of_day(),
                    self.app.weather_state.target(),
                    grade,
                ));
            }
        }
        self.refresh_title(false);
    }

    fn update_control_flow(&mut self, event_loop: &ActiveEventLoop) {
        if self.app.is_effectively_paused() {
            self.next_deadline = None;
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        if self.app.is_animating() {
            if let Some(fps) = self.app.anim_fps_cap() {
                let interval = Duration::from_secs_f64(1.0 / fps.max(1) as f64);
                let deadline = Instant::now() + interval;
                self.next_deadline = Some(deadline);
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            } else if let Some(wait) = self.app.next_wait() {
                // Discrete cycle mode: sleep until the next step boundary.
                let deadline = Instant::now() + wait;
                self.next_deadline = Some(deadline);
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
            } else {
                self.next_deadline = None;
                event_loop.set_control_flow(ControlFlow::Wait);
            }
        } else if let Some(wait) = self.app.next_wait() {
            let deadline = Instant::now() + wait;
            self.next_deadline = Some(deadline);
            event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
        } else {
            self.next_deadline = None;
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

impl ApplicationHandler<()> for WindowApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("lbm_wall preview")
            .with_inner_size(LogicalSize::new(
                self.app.scene.width as f64,
                self.app.scene.height as f64,
            ));
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        let size = window.inner_size();

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance.create_surface(window.clone()).expect("create surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .expect("no suitable GPU adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("request device");

        let caps = surface.get_capabilities(&adapter);
        let format = pick_surface_format(&caps);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::default(),
        };
        surface.configure(&device, &config);

        let renderer = Renderer::new(device, queue, format, &self.app.scene);
        self.gpu = Some(GpuState { window, surface, config, renderer });
        self.draw();
        self.update_control_flow(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, _event: ()) {
        self.drain_control(event_loop);
        self.update_control_flow(event_loop);
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        self.stats.wakeups += 1;
        self.drain_control(event_loop);
        match cause {
            winit::event::StartCause::ResumeTimeReached { .. } => {
                self.next_deadline = None;
                if let Some(gpu) = &self.gpu {
                    gpu.window.request_redraw();
                }
            }
            winit::event::StartCause::WaitCancelled { requested_resume, .. } => {
                if let Some(deadline) = requested_resume.or(self.next_deadline) {
                    if deadline <= Instant::now() {
                        self.next_deadline = None;
                        if let Some(gpu) = &self.gpu {
                            gpu.window.request_redraw();
                        }
                    } else {
                        self.next_deadline = Some(deadline);
                        event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
                    }
                }
            }
            _ => {}
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(gpu) = &mut self.gpu {
                    gpu.config.width = size.width;
                    gpu.config.height = size.height;
                    if size.width > 0 && size.height > 0 {
                        self.app.invalidate_frame();
                        gpu.surface.configure(gpu.renderer.device(), &gpu.config);
                        gpu.window.request_redraw();
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.draw();
                self.update_control_flow(event_loop);
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let mut redraw = true;
                let step = if self.modifiers.shift_key() { 300.0 } else { 1800.0 };
                match &event.logical_key {
                    Key::Named(NamedKey::Space) => {
                        self.app.paused = !self.app.paused;
                        if !self.app.paused {
                            self.app.last_tick = Instant::now();
                        }
                    }
                    Key::Named(NamedKey::Escape) => {
                        event_loop.exit();
                        return;
                    }
                    Key::Named(NamedKey::ArrowRight) => self.app.step_time(step),
                    Key::Named(NamedKey::ArrowLeft) => self.app.step_time(-step),
                    Key::Named(NamedKey::ArrowUp) => self.app.warp_up(),
                    Key::Named(NamedKey::ArrowDown) => self.app.warp_down(),
                    Key::Named(NamedKey::PageUp) => self.app.step_offset_y(-0.05),
                    Key::Named(NamedKey::PageDown) => self.app.step_offset_y(0.05),
                    Key::Named(NamedKey::Home) => self.app.step_offset_x(-0.05),
                    Key::Named(NamedKey::End) => self.app.step_offset_x(0.05),
                    Key::Character(c) if c.eq_ignore_ascii_case("q") => {
                        event_loop.exit();
                        return;
                    }
                    Key::Character(c) if c.eq_ignore_ascii_case("w") => {
                        self.app.weather_override = match self.app.weather_override {
                            None => Some(Weather::Clear),
                            Some(Weather::Clear) => Some(Weather::Cloudy),
                            Some(Weather::Cloudy) => Some(Weather::Rain),
                            Some(Weather::Rain) => None,
                        };
                    }
                    Key::Character(c) if c == "1" => self.app.weather_override = Some(Weather::Clear),
                    Key::Character(c) if c == "2" => self.app.weather_override = Some(Weather::Cloudy),
                    Key::Character(c) if c == "3" => self.app.weather_override = Some(Weather::Rain),
                    Key::Character(c) if c == "0" => self.app.weather_override = None,
                    Key::Character(c) if c == "[" => self.app.speed_down(),
                    Key::Character(c) if c == "]" => self.app.speed_up(),
                    Key::Character(c) if c.eq_ignore_ascii_case("m") => {
                        self.app.scale_mode = match self.app.scale_mode {
                            ScaleMode::Cover => ScaleMode::Fit,
                            ScaleMode::Fit => ScaleMode::Integer,
                            ScaleMode::Integer => ScaleMode::Cover,
                        };
                        self.app.invalidate_frame();
                    }
                    Key::Character(c) if c.eq_ignore_ascii_case("n") => {
                        self.app.filter = match self.app.filter {
                            FilterMode::Nearest => FilterMode::SharpBilinear,
                            FilterMode::SharpBilinear => FilterMode::Smooth,
                            FilterMode::Smooth => FilterMode::Nearest,
                        };
                        self.app.invalidate_frame();
                    }
                    Key::Character(c) if c.eq_ignore_ascii_case("f") => {
                        self.app.fill = match self.app.fill {
                            FillMode::Blur => FillMode::Black,
                            FillMode::Black => FillMode::Blur,
                        };
                        self.app.invalidate_frame();
                    }
                    Key::Character(c) if c.eq_ignore_ascii_case("p") => {
                        self.app.pan = match self.app.pan {
                            PanMode::Off => PanMode::Slow,
                            PanMode::Slow => PanMode::Off,
                        };
                        self.app.invalidate_frame();
                    }
                    Key::Character(c) if c.eq_ignore_ascii_case("r") => {
                        self.app.rain_overlay = !self.app.rain_overlay;
                        self.app.invalidate_frame();
                    }
                    Key::Character(c) if c.eq_ignore_ascii_case("b") => {
                        self.app.smooth_cycle = !self.app.smooth_cycle;
                        self.app.invalidate_frame();
                    }
                    _ => redraw = false,
                }
                if redraw {
                    self.refresh_title(true);
                    if let Some(gpu) = &self.gpu {
                        gpu.window.request_redraw();
                    }
                    self.update_control_flow(event_loop);
                }
            }
            _ => {}
        }
    }
}

pub fn run(
    app: App,
    socket_path: std::path::PathBuf,
    weather: Option<WeatherWorker>,
    export: Option<ExportWorker>,
    show_stats: bool,
) -> Result<(), String> {
    let event_loop = EventLoop::<()>::with_user_event()
        .build()
        .map_err(|e| format!("event loop: {e}"))?;
    let proxy = event_loop.create_proxy();
    let control = ControlServer::bind(socket_path, move || {
        let _ = proxy.send_event(());
    })?;
    let now = Instant::now();
    let mut state = WindowApp {
        app,
        gpu: None,
        control,
        weather,
        export,
        last_export_check: now - Duration::from_secs(120),
        stats: Stats::new(now),
        show_stats,
        last_title_update: now - Duration::from_secs(1),
        next_deadline: None,
        modifiers: ModifiersState::empty(),
    };
    let res = event_loop.run_app(&mut state).map_err(|e| format!("event loop: {e}"));
    if state.show_stats {
        println!("{}", state.stats.summary(Instant::now()));
    }
    res
}
