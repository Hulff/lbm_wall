//! Wayland wlr-layer-shell background wallpaper backend (Hyprland).

use crate::app::App;
use lbm_core::FillMode;
use crate::control::ControlServer;
use crate::render::{pick_surface_format, Renderer};
use crate::workers::{ExportRequest, ExportWorker, WeatherWorker};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopHandle};
use calloop_wayland_source::WaylandSource;
use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle,
};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::time::{Duration, Instant};
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_output, wl_surface},
    Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols::wp::{
    fractional_scale::v1::client::{
        wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
        wp_fractional_scale_v1::{self, WpFractionalScaleV1},
    },
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};

struct LayerApp {
    registry_state: RegistryState,
    output_state: OutputState,
    layer: LayerSurface,
    surface: Option<wgpu::Surface<'static>>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    app: App,
    control: ControlServer,
    weather: Option<WeatherWorker>,
    export: Option<ExportWorker>,
    last_export_check: Instant,
    loop_handle: LoopHandle<'static, LayerApp>,
    qh: QueueHandle<LayerApp>,
    timer_token: Option<calloop::RegistrationToken>,
    configured: bool,
    frame_ready: bool,
    draw_due: bool,
    last_draw: Option<Instant>,
    logical_w: u32,
    logical_h: u32,
    scale_factor: i32,
    fractional_scale_120: Option<u32>,
    viewport: Option<WpViewport>,
    _fractional_scale: Option<WpFractionalScaleV1>,
    exit: bool,
}

impl LayerApp {
    fn reconfigure(&mut self) {
        let (pw, ph) = if let (Some(_), Some(fs)) = (&self.viewport, self.fractional_scale_120) {
            (
                (self.logical_w.saturating_mul(fs) + 60) / 120,
                (self.logical_h.saturating_mul(fs) + 60) / 120,
            )
        } else {
            let s = self.scale_factor.max(1) as u32;
            (self.logical_w.saturating_mul(s), self.logical_h.saturating_mul(s))
        };
        if let Some(vp) = &self.viewport {
            if self.logical_w > 0 && self.logical_h > 0 {
                vp.set_destination(self.logical_w as i32, self.logical_h as i32);
            }
        }
        self.config.width = pw;
        self.config.height = ph;
        if pw > 0 && ph > 0 {
            self.app.invalidate_frame();
            if let Some(surf) = &self.surface {
                surf.configure(self.renderer.device(), &self.config);
            }
        }
    }

    fn schedule_next(&mut self) {
        if let Some(tok) = self.timer_token.take() {
            self.loop_handle.remove(tok);
        }
        if self.app.is_effectively_paused() {
            return;
        }
        let wait = if self.app.is_animating() {
            if let Some(fps) = self.app.anim_fps_cap() {
                let interval = Duration::from_secs_f64(1.0 / fps.max(1) as f64);
                let elapsed = self.last_draw.map_or(interval, |t| t.elapsed());
                if elapsed >= interval {
                    self.draw_due = true;
                    return;
                }
                interval - elapsed
            } else {
                let Some(w) = self.app.next_wait() else { return };
                w
            }
        } else {
            let Some(w) = self.app.next_wait() else { return };
            w
        };
        let token = self
            .loop_handle
            .insert_source(Timer::from_duration(wait), |_, _, state| {
                state.timer_token = None;
                state.draw_due = true;
                let qh = state.qh.clone();
                state.maybe_draw(&qh);
                TimeoutAction::Drop
            })
            .ok();
        self.timer_token = token;
    }

    fn maybe_draw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured || !self.frame_ready || !self.draw_due || self.app.is_effectively_paused() {
            return;
        }
        if self.config.width == 0 || self.config.height == 0 {
            return;
        }

        let now = Instant::now();
        let latest_w = self.weather.as_ref().map(|w| w.latest());
        self.app.tick(now, latest_w);

        let (pal, grade) = self.app.current_palette_and_grade();
        let eff_oy = self.app.effective_offset_y(self.config.width, self.config.height);
        if self.app.frame_if_changed(&pal, &grade, eff_oy) {
            let framing = self.app.framing(self.config.width, self.config.height);
            self.renderer.upload_palette(&pal);
            let need_blur = self.app.fill == FillMode::Blur
                && framing.has_bars(self.config.width, self.config.height);
            self.renderer.maybe_update_blur(&pal, &grade, need_blur);

            // Request the Wayland frame callback before presenting so the compositor
            // gates future draws when the wallpaper is covered by a fullscreen window.
            let wl_surface = self.layer.wl_surface();
            wl_surface.frame(qh, wl_surface.clone());
            self.frame_ready = false;
            self.draw_due = false;

            let mut need_reconfig = false;
            if let Some(surf) = &self.surface {
                match surf.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(tex) => {
                        let view = tex.texture.create_view(&wgpu::TextureViewDescriptor::default());
                        self.renderer.render_to_view(
                            &view,
                            (self.config.width, self.config.height),
                            &framing,
                            &grade,
                            self.app.filter,
                            self.app.fill,
                        );
                        self.renderer.queue().present(tex);
                        self.app.frames += 1;
                        self.last_draw = Some(Instant::now());
                    }
                    wgpu::CurrentSurfaceTexture::Suboptimal(tex) => {
                        let view = tex.texture.create_view(&wgpu::TextureViewDescriptor::default());
                        self.renderer.render_to_view(
                            &view,
                            (self.config.width, self.config.height),
                            &framing,
                            &grade,
                            self.app.filter,
                            self.app.fill,
                        );
                        self.renderer.queue().present(tex);
                        self.app.frames += 1;
                        self.last_draw = Some(Instant::now());
                        need_reconfig = true;
                    }
                    wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                        self.app.invalidate_frame();
                        need_reconfig = true;
                    }
                    wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                        self.app.invalidate_frame();
                    }
                    wgpu::CurrentSurfaceTexture::Validation => {
                        eprintln!("wgpu surface validation error");
                    }
                }
            }
            if need_reconfig {
                self.reconfigure();
            }
        } else {
            self.draw_due = false;
            self.last_draw = Some(now);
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

        self.schedule_next();
    }

    fn drain_control(&mut self) {
        while let Some(msg) = self.control.try_recv() {
            let (reply, quit, scene_changed, need_redraw) = self.app.handle_command(msg.cmd);
            if scene_changed {
                self.renderer.set_scene(&self.app.scene);
            }
            let _ = msg.reply.send(reply);
            if quit {
                self.exit = true;
                return;
            }
            if need_redraw {
                self.draw_due = true;
            }
            if self.app.paused {
                if let Some(tok) = self.timer_token.take() {
                    self.loop_handle.remove(tok);
                }
            } else if need_redraw {
                self.schedule_next();
            }
        }
    }
}

impl CompositorHandler for LayerApp {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        self.scale_factor = new_factor.max(1);
        if self.viewport.is_none() {
            self.layer.wl_surface().set_buffer_scale(self.scale_factor);
        }
        self.reconfigure();
        self.draw_due = true;
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        self.frame_ready = true;
        self.app.visible = true;
        if self.app.is_animating() && self.app.anim_fps_cap().is_none() {
            // Discrete mode wakes via timer; smooth mode wakes via timer at anim_fps_cap.
        }
        self.maybe_draw(qh);
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
        self.app.visible = true;
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
        self.app.visible = false;
    }
}

impl OutputHandler for LayerApp {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _c: &Connection, _qh: &QueueHandle<Self>, _o: wl_output::WlOutput) {}
    fn update_output(&mut self, _c: &Connection, _qh: &QueueHandle<Self>, _o: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _c: &Connection, _qh: &QueueHandle<Self>, _o: wl_output::WlOutput) {
        eprintln!("output destroyed");
    }
}

impl LayerShellHandler for LayerApp {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        _layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let (w, h) = configure.new_size;
        if w > 0 {
            self.logical_w = w;
        }
        if h > 0 {
            self.logical_h = h;
        }
        self.configured = true;
        self.frame_ready = true;
        self.draw_due = true;
        self.reconfigure();
        self.maybe_draw(qh);
    }
}

impl ProvidesRegistryState for LayerApp {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState];
}

delegate_compositor!(LayerApp);
delegate_output!(LayerApp);
delegate_layer!(LayerApp);
delegate_registry!(LayerApp);

impl Dispatch<WpViewporter, ()> for LayerApp {
    fn event(
        _: &mut Self,
        _: &WpViewporter,
        _: <WpViewporter as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewport, ()> for LayerApp {
    fn event(
        _: &mut Self,
        _: &WpViewport,
        _: <WpViewport as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpFractionalScaleManagerV1, ()> for LayerApp {
    fn event(
        _: &mut Self,
        _: &WpFractionalScaleManagerV1,
        _: <WpFractionalScaleManagerV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for LayerApp {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.fractional_scale_120 = Some(scale.max(1));
            state.reconfigure();
            state.draw_due = true;
            state.maybe_draw(qh);
        }
    }
}

pub fn run(
    app: App,
    socket_path: PathBuf,
    weather: Option<WeatherWorker>,
    export: Option<ExportWorker>,
) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("wayland connect: {e}"))?;
    let (globals, event_queue) =
        registry_queue_init(&conn).map_err(|e| format!("wayland registry: {e}"))?;
    let qh = event_queue.handle();

    let compositor =
        CompositorState::bind(&globals, &qh).map_err(|e| format!("wl_compositor: {e}"))?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|e| format!("wlr_layer_shell: {e}"))?;

    let wl_surface = compositor.create_surface(&qh);
    let layer =
        layer_shell.create_layer_surface(&qh, wl_surface, Layer::Background, Some("lbm_wall"), None);
    layer.set_anchor(Anchor::all());
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    // Empty input region so clicks pass through to whatever sits behind/above.
    let region = Region::new(&compositor).map_err(|e| format!("wl_region: {e}"))?;
    layer.wl_surface().set_input_region(Some(region.wl_region()));
    layer.commit();

    let viewport = globals
        .bind::<WpViewporter, _, _>(&qh, 1..=1, ())
        .ok()
        .map(|vp| vp.get_viewport(layer.wl_surface(), &qh, ()));
    let fractional_scale = if viewport.is_some() {
        globals
            .bind::<WpFractionalScaleManagerV1, _, _>(&qh, 1..=1, ())
            .ok()
            .map(|m| m.get_fractional_scale(layer.wl_surface(), &qh, ()))
    } else {
        None
    };

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let raw_display_handle = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(
        NonNull::new(conn.backend().display_ptr() as *mut _).ok_or("null wl_display")?,
    ));
    let raw_window_handle = RawWindowHandle::Wayland(WaylandWindowHandle::new(
        NonNull::new(layer.wl_surface().id().as_ptr() as *mut _).ok_or("null wl_surface")?,
    ));
    let surface = unsafe {
        instance
            .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_display_handle),
                raw_window_handle,
            })
            .map_err(|e| format!("create_surface: {e}"))?
    };

    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: Some(&surface),
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .map_err(|e| format!("request_adapter: {e}"))?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|e| format!("request_device: {e}"))?;

    let caps = surface.get_capabilities(&adapter);
    let format = pick_surface_format(&caps);
    let config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        width: 1,
        height: 1,
        present_mode: wgpu::PresentMode::Fifo,
        alpha_mode: caps.alpha_modes[0],
        view_formats: vec![],
        desired_maximum_frame_latency: 2,
        color_space: wgpu::SurfaceColorSpace::default(),
    };

    let renderer = Renderer::new(device, queue, format, &app.scene);

    let mut event_loop: EventLoop<LayerApp> =
        EventLoop::try_new().map_err(|e| format!("calloop: {e}"))?;
    let loop_handle = event_loop.handle();

    let (ping, ping_src) = calloop::ping::make_ping().map_err(|e| format!("ping: {e}"))?;
    let control = ControlServer::bind(socket_path, move || {
        ping.ping();
    })?;

    loop_handle
        .insert_source(ping_src, |_, _, state| {
            state.drain_control();
        })
        .map_err(|e| format!("insert ping: {e}"))?;

    WaylandSource::new(conn, event_queue)
        .insert(loop_handle.clone())
        .map_err(|e| format!("insert wayland: {e}"))?;

    let mut state = LayerApp {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        layer,
        surface: Some(surface),
        config,
        renderer,
        app,
        control,
        weather,
        export,
        last_export_check: Instant::now() - Duration::from_secs(120),
        loop_handle,
        qh: qh.clone(),
        timer_token: None,
        configured: false,
        frame_ready: false,
        draw_due: true,
        last_draw: None,
        logical_w: 0,
        logical_h: 0,
        scale_factor: 1,
        fractional_scale_120: None,
        viewport,
        _fractional_scale: fractional_scale,
        exit: false,
    };

    while !state.exit {
        state.drain_control();
        if state.exit {
            break;
        }
        state.maybe_draw(&qh);
        event_loop
            .dispatch(None, &mut state)
            .map_err(|e| format!("dispatch: {e}"))?;
    }

    // Drop wgpu::Surface before LayerSurface (required by Wayland/Vulkan).
    drop(state.surface.take());
    drop(state.layer);
    Ok(())
}
