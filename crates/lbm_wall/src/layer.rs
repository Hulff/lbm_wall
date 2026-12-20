//! Wayland wlr-layer-shell background wallpaper backend (Hyprland), multi-monitor.

use crate::app::App;
use crate::control::ControlServer;
use crate::render::{pick_surface_format, Renderer};
use crate::workers::{ExportRequest, ExportWorker, WeatherWorker};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopHandle};
use calloop_wayland_source::WaylandSource;
use lbm_core::{Colors, FillMode, FilterMode, Grade, ScaleMode};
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

type FrameKey = (Colors, Grade, ScaleMode, u32, u32, FilterMode, FillMode);

struct OutputSurface {
    wl_output: Option<wl_output::WlOutput>,
    layer: LayerSurface,
    surface: Option<wgpu::Surface<'static>>,
    config: wgpu::SurfaceConfiguration,
    viewport: Option<WpViewport>,
    fractional_scale: Option<WpFractionalScaleV1>,
    logical_w: u32,
    logical_h: u32,
    scale_factor: i32,
    fractional_scale_120: Option<u32>,
    configured: bool,
    frame_ready: bool,
    draw_due: bool,
    last_draw: Option<Instant>,
    last_frame: Option<FrameKey>,
}

impl OutputSurface {
    fn reconfigure(&mut self, device: &wgpu::Device) {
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
            self.last_frame = None;
            if let Some(surf) = &self.surface {
                surf.configure(device, &self.config);
            }
        }
    }

    fn frame_changed(&mut self, pal: &Colors, grade: &Grade, app: &App, eff_oy: f32) -> bool {
        let qx = (app.offset_x * 10000.0).round() as u32;
        let qy = (eff_oy * 10000.0).round() as u32;
        if let Some((ref lp, ref lg, sm, lox, loy, lf, lfill)) = self.last_frame {
            if *lp == *pal
                && *lg == *grade
                && sm == app.scale_mode
                && lox == qx
                && loy == qy
                && lf == app.filter
                && lfill == app.fill
            {
                return false;
            }
        }
        self.last_frame = Some((*pal, *grade, app.scale_mode, qx, qy, app.filter, app.fill));
        true
    }
}

struct LayerApp {
    registry_state: RegistryState,
    output_state: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    viewporter: Option<WpViewporter>,
    fractional_mgr: Option<WpFractionalScaleManagerV1>,
    conn: Connection,
    instance: wgpu::Instance,
    format: wgpu::TextureFormat,
    alpha_mode: wgpu::CompositeAlphaMode,
    renderer: Renderer,
    outputs: Vec<OutputSurface>,
    output_filter: Option<String>,
    app: App,
    control: ControlServer,
    weather: Option<WeatherWorker>,
    export: Option<ExportWorker>,
    last_export_check: Instant,
    loop_handle: LoopHandle<'static, LayerApp>,
    qh: QueueHandle<LayerApp>,
    timer_token: Option<calloop::RegistrationToken>,
    exit: bool,
}

impl LayerApp {
    fn create_output_surface(&self, output: Option<wl_output::WlOutput>) -> Result<OutputSurface, String> {
        let wl_surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(
            &self.qh,
            wl_surface,
            Layer::Background,
            Some("lbm_wall"),
            output.as_ref(),
        );
        layer.set_anchor(Anchor::all());
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        let region = Region::new(&self.compositor).map_err(|e| format!("wl_region: {e}"))?;
        layer.wl_surface().set_input_region(Some(region.wl_region()));
        layer.commit();

        let viewport = self
            .viewporter
            .as_ref()
            .map(|vp| vp.get_viewport(layer.wl_surface(), &self.qh, ()));
        let fractional_scale = if viewport.is_some() {
            self.fractional_mgr
                .as_ref()
                .map(|m| m.get_fractional_scale(layer.wl_surface(), &self.qh, ()))
        } else {
            None
        };

        let raw_display_handle = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(
            NonNull::new(self.conn.backend().display_ptr() as *mut _).ok_or("null wl_display")?,
        ));
        let raw_window_handle = RawWindowHandle::Wayland(WaylandWindowHandle::new(
            NonNull::new(layer.wl_surface().id().as_ptr() as *mut _).ok_or("null wl_surface")?,
        ));
        let surface = unsafe {
            self.instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle: Some(raw_display_handle),
                    raw_window_handle,
                })
                .map_err(|e| format!("create_surface: {e}"))?
        };

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: self.format,
            width: 1,
            height: 1,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: self.alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::default(),
        };

        Ok(OutputSurface {
            wl_output: output,
            layer,
            surface: Some(surface),
            config,
            viewport,
            fractional_scale,
            logical_w: 0,
            logical_h: 0,
            scale_factor: 1,
            fractional_scale_120: None,
            configured: false,
            frame_ready: false,
            draw_due: true,
            last_draw: None,
            last_frame: None,
        })
    }

    fn matches_filter(&self, output: &wl_output::WlOutput) -> bool {
        let Some(ref want) = self.output_filter else { return true };
        self.output_state
            .info(output)
            .and_then(|i| i.name)
            .is_some_and(|n| n == *want)
    }

    fn invalidate_all(&mut self) {
        for o in &mut self.outputs {
            o.last_frame = None;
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
                let min_elapsed = self
                    .outputs
                    .iter()
                    .filter_map(|o| o.last_draw.map(|t| t.elapsed()))
                    .min()
                    .unwrap_or(interval);
                if min_elapsed >= interval {
                    for o in &mut self.outputs {
                        o.draw_due = true;
                    }
                    return;
                }
                interval - min_elapsed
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
                for o in &mut state.outputs {
                    o.draw_due = true;
                }
                let qh = state.qh.clone();
                state.maybe_draw_all(&qh);
                TimeoutAction::Drop
            })
            .ok();
        self.timer_token = token;
    }

    fn maybe_draw_idx(&mut self, idx: usize, qh: &QueueHandle<Self>) {
        if idx >= self.outputs.len() || self.app.is_effectively_paused() {
            return;
        }
        {
            let o = &self.outputs[idx];
            if !o.configured || !o.frame_ready || !o.draw_due || o.config.width == 0 || o.config.height == 0 {
                return;
            }
        }

        let now = Instant::now();
        let latest_w = self.weather.as_ref().map(|w| w.latest());
        self.app.tick(now, latest_w);

        let (pal, grade) = self.app.current_palette_and_grade();
        let (pw, ph) = (self.outputs[idx].config.width, self.outputs[idx].config.height);
        let eff_oy = self.app.effective_offset_y(pw, ph);
        let framing = self.app.framing(pw, ph);

        let rain = (self.app.anim_t as f32, self.app.rain_strength());
        let changed = rain.1 > 0.001
            || self.outputs[idx].frame_changed(&pal, &grade, &self.app, eff_oy);

        if changed {
            self.renderer.upload_palette(&pal);
            let need_blur = self.app.fill == FillMode::Blur && framing.has_bars(pw, ph);
            self.renderer.maybe_update_blur(&pal, &grade, need_blur);

            let o = &mut self.outputs[idx];
            let wl_surface = o.layer.wl_surface();
            wl_surface.frame(qh, wl_surface.clone());
            o.frame_ready = false;
            o.draw_due = false;

            let mut need_reconfig = false;
            if let Some(surf) = &o.surface {
                match surf.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(tex) => {
                        let view = tex.texture.create_view(&wgpu::TextureViewDescriptor::default());
                        self.renderer.render_to_view(
                            &view,
                            (o.config.width, o.config.height),
                            &framing,
                            &grade,
                            self.app.filter,
                            self.app.fill,
                            rain,
                        );
                        self.renderer.queue().present(tex);
                        self.app.frames += 1;
                        o.last_draw = Some(Instant::now());
                    }
                    wgpu::CurrentSurfaceTexture::Suboptimal(tex) => {
                        let view = tex.texture.create_view(&wgpu::TextureViewDescriptor::default());
                        self.renderer.render_to_view(
                            &view,
                            (o.config.width, o.config.height),
                            &framing,
                            &grade,
                            self.app.filter,
                            self.app.fill,
                            rain,
                        );
                        self.renderer.queue().present(tex);
                        self.app.frames += 1;
                        o.last_draw = Some(Instant::now());
                        need_reconfig = true;
                    }
                    wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                        o.last_frame = None;
                        need_reconfig = true;
                    }
                    wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                        o.last_frame = None;
                    }
                    wgpu::CurrentSurfaceTexture::Validation => {
                        eprintln!("wgpu surface validation error");
                    }
                }
            }
            if need_reconfig {
                o.reconfigure(self.renderer.device());
            }
        } else {
            let o = &mut self.outputs[idx];
            o.draw_due = false;
            o.last_draw = Some(now);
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
    }

    fn maybe_draw_all(&mut self, qh: &QueueHandle<Self>) {
        for i in 0..self.outputs.len() {
            self.maybe_draw_idx(i, qh);
        }
        self.schedule_next();
    }

    fn drain_control(&mut self) {
        while let Some(msg) = self.control.try_recv() {
            let (reply, quit, scene_changed, need_redraw) = self.app.handle_command(msg.cmd);
            if scene_changed {
                self.renderer.set_scene(&self.app.scene);
                self.invalidate_all();
            }
            let _ = msg.reply.send(reply);
            if quit {
                self.exit = true;
                return;
            }
            if need_redraw {
                for o in &mut self.outputs {
                    o.draw_due = true;
                }
            }
            if self.app.is_effectively_paused() {
                if let Some(tok) = self.timer_token.take() {
                    self.loop_handle.remove(tok);
                }
            } else if need_redraw {
                self.schedule_next();
            }
        }
    }

    fn idx_for_surface(&self, surface: &wl_surface::WlSurface) -> Option<usize> {
        self.outputs.iter().position(|o| o.layer.wl_surface() == surface)
    }
}

impl CompositorHandler for LayerApp {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        if let Some(idx) = self.idx_for_surface(surface) {
            let o = &mut self.outputs[idx];
            o.scale_factor = new_factor.max(1);
            if o.viewport.is_none() {
                o.layer.wl_surface().set_buffer_scale(o.scale_factor);
            }
            o.reconfigure(self.renderer.device());
            o.draw_due = true;
        }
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
        surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        if let Some(idx) = self.idx_for_surface(surface) {
            self.outputs[idx].frame_ready = true;
            self.app.visible = true;
            self.maybe_draw_idx(idx, qh);
            self.schedule_next();
        }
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
        self.app.visible = !self.outputs.is_empty();
    }
}

impl OutputHandler for LayerApp {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(&mut self, _c: &Connection, _qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        if !self.matches_filter(&output) {
            return;
        }
        if self.outputs.iter().any(|o| o.wl_output.as_ref() == Some(&output)) {
            return;
        }
        // Replace placeholder None-output surface if present.
        if self.outputs.len() == 1 && self.outputs[0].wl_output.is_none() {
            let mut old = self.outputs.remove(0);
            drop(old.surface.take());
            drop(old);
        }
        match self.create_output_surface(Some(output)) {
            Ok(o) => self.outputs.push(o),
            Err(e) => eprintln!("new_output surface error: {e}"),
        }
    }

    fn update_output(&mut self, _c: &Connection, _qh: &QueueHandle<Self>, _o: wl_output::WlOutput) {}

    fn output_destroyed(
        &mut self,
        _c: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if let Some(idx) = self.outputs.iter().position(|o| o.wl_output.as_ref() == Some(&output)) {
            let mut o = self.outputs.remove(idx);
            // Drop wgpu::Surface before LayerSurface.
            drop(o.surface.take());
            drop(o);
        }
    }
}

impl LayerShellHandler for LayerApp {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, layer: &LayerSurface) {
        if let Some(idx) = self.outputs.iter().position(|o| &o.layer == layer) {
            let mut o = self.outputs.remove(idx);
            drop(o.surface.take());
            drop(o);
        }
        if self.outputs.is_empty() {
            self.exit = true;
        }
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        if let Some(idx) = self.outputs.iter().position(|o| &o.layer == layer) {
            let (w, h) = configure.new_size;
            let o = &mut self.outputs[idx];
            if w > 0 {
                o.logical_w = w;
            }
            if h > 0 {
                o.logical_h = h;
            }
            o.configured = true;
            o.frame_ready = true;
            o.draw_due = true;
            o.reconfigure(self.renderer.device());
            self.maybe_draw_idx(idx, qh);
            self.schedule_next();
        }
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
        proxy: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            if let Some(idx) = state
                .outputs
                .iter()
                .position(|o| o.fractional_scale.as_ref() == Some(proxy))
            {
                let o = &mut state.outputs[idx];
                o.fractional_scale_120 = Some(scale.max(1));
                o.reconfigure(state.renderer.device());
                o.draw_due = true;
                state.maybe_draw_idx(idx, qh);
                state.schedule_next();
            }
        }
    }
}

pub fn run(
    app: App,
    socket_path: PathBuf,
    weather: Option<WeatherWorker>,
    export: Option<ExportWorker>,
    output_filter: Option<String>,
) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("wayland connect: {e}"))?;
    let (globals, event_queue) =
        registry_queue_init(&conn).map_err(|e| format!("wayland registry: {e}"))?;
    let qh = event_queue.handle();

    let compositor =
        CompositorState::bind(&globals, &qh).map_err(|e| format!("wl_compositor: {e}"))?;
    let layer_shell =
        LayerShell::bind(&globals, &qh).map_err(|e| format!("wlr_layer_shell: {e}"))?;
    let viewporter = globals.bind::<WpViewporter, _, _>(&qh, 1..=1, ()).ok();
    let fractional_mgr = if viewporter.is_some() {
        globals.bind::<WpFractionalScaleManagerV1, _, _>(&qh, 1..=1, ()).ok()
    } else {
        None
    };

    // Create an initial probe surface to pick a compatible adapter/format.
    let probe_wl = compositor.create_surface(&qh);
    let probe_layer =
        layer_shell.create_layer_surface(&qh, probe_wl, Layer::Background, Some("lbm_wall"), None);
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let raw_display_handle = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(
        NonNull::new(conn.backend().display_ptr() as *mut _).ok_or("null wl_display")?,
    ));
    let raw_window_handle = RawWindowHandle::Wayland(WaylandWindowHandle::new(
        NonNull::new(probe_layer.wl_surface().id().as_ptr() as *mut _)
            .ok_or("null wl_surface")?,
    ));
    let probe_surface = unsafe {
        instance
            .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_display_handle),
                raw_window_handle,
            })
            .map_err(|e| format!("create_surface: {e}"))?
    };

    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: Some(&probe_surface),
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .map_err(|e| format!("request_adapter: {e}"))?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|e| format!("request_device: {e}"))?;
    let caps = probe_surface.get_capabilities(&adapter);
    let format = pick_surface_format(&caps);
    let alpha_mode = caps.alpha_modes[0];
    drop(probe_surface);
    drop(probe_layer);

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

    WaylandSource::new(conn.clone(), event_queue)
        .insert(loop_handle.clone())
        .map_err(|e| format!("insert wayland: {e}"))?;

    let mut state = LayerApp {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        compositor,
        layer_shell,
        viewporter,
        fractional_mgr,
        conn,
        instance,
        format,
        alpha_mode,
        renderer,
        outputs: Vec::new(),
        output_filter,
        app,
        control,
        weather,
        export,
        last_export_check: Instant::now() - Duration::from_secs(120),
        loop_handle,
        qh,
        timer_token: None,
        exit: false,
    };

    // Initial dispatch populates OutputState; if outputs arrive via new_output, surfaces are created.
    event_loop
        .dispatch(Some(Duration::from_millis(50)), &mut state)
        .map_err(|e| format!("dispatch: {e}"))?;
    if state.outputs.is_empty() && state.output_filter.is_none() {
        state.outputs.push(state.create_output_surface(None)?);
    }

    while !state.exit {
        state.drain_control();
        if state.exit {
            break;
        }
        let qh = state.qh.clone();
        state.maybe_draw_all(&qh);
        event_loop
            .dispatch(None, &mut state)
            .map_err(|e| format!("dispatch: {e}"))?;
    }

    // Drop every wgpu::Surface before its LayerSurface.
    for o in &mut state.outputs {
        drop(o.surface.take());
    }
    state.outputs.clear();
    Ok(())
}
