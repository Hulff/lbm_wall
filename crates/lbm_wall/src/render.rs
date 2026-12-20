//! Surface-agnostic wgpu renderer for palette-indexed Living Worlds scenes.

use bytemuck::{Pod, Zeroable};
use lbm_core::{FillMode, FilterMode, FramingRect, Grade, Scene};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    scene_size: [f32; 2],
    out_size: [f32; 2],
    dst_rect: [f32; 4],
    // x = sat, y = bri, z = filter (0 nearest, 1 sharp-bilinear, 2 smooth), w = fill (0 black, 1 blur)
    grade_sat_bri_filter_fill: [f32; 4],
    grade_tint: [f32; 4],
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    uniform_buf: wgpu::Buffer,
    pal_tex: wgpu::Texture,
    pal_view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    scene_w: u32,
    scene_h: u32,
}

impl Renderer {
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        scene: &Scene,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lbm_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lbm_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lbm_pl"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lbm_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let uniform = Uniforms {
            scene_size: [scene.width as f32, scene.height as f32],
            out_size: [scene.width as f32, scene.height as f32],
            dst_rect: [0.0, 0.0, scene.width as f32, scene.height as f32],
            grade_sat_bri_filter_fill: [1.0, 1.0, 0.0, 0.0],
            grade_tint: [1.0, 1.0, 1.0, 0.0],
        };
        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("lbm_uniforms"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let pal_format = if format.is_srgb() || matches!(format, wgpu::TextureFormat::Rgba16Float) {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let pal_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lbm_palette"),
            size: wgpu::Extent3d { width: 256, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: pal_format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let pal_view = pal_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let (idx_view, scene_w, scene_h) = upload_indices(&device, &queue, scene);
        let bind_group =
            make_bind_group(&device, &bind_group_layout, &idx_view, &pal_view, &uniform_buf);

        Renderer {
            device,
            queue,
            pipeline,
            bind_group_layout,
            uniform_buf,
            pal_tex,
            pal_view,
            bind_group,
            scene_w,
            scene_h,
        }
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn set_scene(&mut self, scene: &Scene) {
        let (idx_view, w, h) = upload_indices(&self.device, &self.queue, scene);
        self.scene_w = w;
        self.scene_h = h;
        self.bind_group = make_bind_group(
            &self.device,
            &self.bind_group_layout,
            &idx_view,
            &self.pal_view,
            &self.uniform_buf,
        );
    }

    /// Upload a 256-entry RGB palette (1 KB RGBA texture write, zero heap allocation).
    pub fn upload_palette(&self, colors: &[[u8; 3]]) {
        let mut rgba = [255u8; 256 * 4];
        for (i, c) in colors.iter().take(256).enumerate() {
            rgba[i * 4] = c[0];
            rgba[i * 4 + 1] = c[1];
            rgba[i * 4 + 2] = c[2];
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.pal_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256 * 4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d { width: 256, height: 1, depth_or_array_layers: 1 },
        );
    }

    pub fn render_to_view(
        &self,
        view: &wgpu::TextureView,
        out_size: (u32, u32),
        framing: &FramingRect,
        grade: &Grade,
        filter: FilterMode,
        fill: FillMode,
    ) {
        let (out_w, out_h) = out_size;
        let filter_val = match filter {
            FilterMode::Nearest => 0.0,
            FilterMode::SharpBilinear => 1.0,
            FilterMode::Smooth => 2.0,
        };
        let fill_val = match fill {
            FillMode::Black => 0.0,
            FillMode::Blur => 1.0,
        };
        let uniform = Uniforms {
            scene_size: [self.scene_w as f32, self.scene_h as f32],
            out_size: [out_w.max(1) as f32, out_h.max(1) as f32],
            dst_rect: [framing.dst_x, framing.dst_y, framing.dst_w, framing.dst_h],
            grade_sat_bri_filter_fill: [grade.saturation, grade.brightness, filter_val, fill_val],
            grade_tint: [grade.tint[0], grade.tint[1], grade.tint[2], 0.0],
        };
        self.queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniform));

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("lbm_encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("lbm_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit(Some(encoder.finish()));
    }
}

fn upload_indices(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &Scene,
) -> (wgpu::TextureView, u32, u32) {
    let (w, h) = (scene.width as u32, scene.height as u32);
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lbm_indices"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &scene.indices,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    (tex.create_view(&wgpu::TextureViewDescriptor::default()), w, h)
}

fn make_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    idx_view: &wgpu::TextureView,
    pal_view: &wgpu::TextureView,
    uniform_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("lbm_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(idx_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(pal_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: uniform_buf.as_entire_binding(),
            },
        ],
    })
}

/// Pick an 8-bit surface format in preference order; avoid picking `Rgba16Float` blindly.
pub fn pick_surface_format(caps: &wgpu::SurfaceCapabilities) -> wgpu::TextureFormat {
    const PREFER: [wgpu::TextureFormat; 4] = [
        wgpu::TextureFormat::Bgra8Unorm,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ];
    PREFER
        .into_iter()
        .find(|f| caps.formats.contains(f))
        .unwrap_or(caps.formats[0])
}

/// Render offscreen to tightly packed RGB bytes. Returns `None` if no GPU adapter is available.
#[cfg(test)]
pub fn render_offscreen(
    scene: &Scene,
    palette: &[[u8; 3]],
    grade: &Grade,
    w: u32,
    h: u32,
    filter: FilterMode,
    srgb_target: bool,
) -> Option<Vec<u8>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .ok()?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;

    let format = if srgb_target {
        wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());

    let renderer = Renderer::new(device.clone(), queue.clone(), format, scene);
    renderer.upload_palette(palette);
    let framing = lbm_core::compute_framing(
        scene.width as u32,
        scene.height as u32,
        w,
        h,
        lbm_core::ScaleMode::Cover,
        0.5,
        0.5,
    );
    renderer.render_to_view(&view, (w, h), &framing, grade, filter, FillMode::Black);

    let bpr_unpadded = w * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let bpr = bpr_unpadded.div_ceil(align) * align;
    let read_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (bpr * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("copy") });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &read_buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bpr),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit(Some(encoder.finish()));

    let slice = read_buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None });
    rx.recv().ok()?.ok()?;

    let data = slice.get_mapped_range().ok()?;
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h as usize {
        let row = &data[y * bpr as usize..y * bpr as usize + bpr_unpadded as usize];
        for px in row.chunks_exact(4) {
            rgb.extend_from_slice(&px[..3]);
        }
    }
    drop(data);
    read_buf.unmap();
    Some(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn load_may() -> Option<Scene> {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bundles/may");
        p.exists().then(|| Scene::load(p).unwrap())
    }

    #[test]
    fn pick_surface_format_avoids_fp16() {
        let caps = |formats: Vec<wgpu::TextureFormat>| wgpu::SurfaceCapabilities {
            formats,
            present_modes: vec![],
            alpha_modes: vec![],
            usages: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format_capabilities: vec![],
        };
        assert_eq!(
            pick_surface_format(&caps(vec![
                wgpu::TextureFormat::Bgra8UnormSrgb,
                wgpu::TextureFormat::Rgba16Float,
                wgpu::TextureFormat::Bgra8Unorm,
            ])),
            wgpu::TextureFormat::Bgra8Unorm
        );
        assert_eq!(
            pick_surface_format(&caps(vec![
                wgpu::TextureFormat::Rgba16Float,
                wgpu::TextureFormat::Bgra8UnormSrgb,
            ])),
            wgpu::TextureFormat::Bgra8UnormSrgb
        );
    }

    #[test]
    fn offscreen_matches_cpu_palette() {
        let Some(scene) = load_may() else {
            eprintln!("skipped: bundles/may missing");
            return;
        };
        let pal = scene.palette_at(43200.0, 0.0, lbm_core::DEFAULT_BLEND_WINDOW);
        let Some(gpu) = render_offscreen(
            &scene,
            &pal,
            &Grade::IDENTITY,
            scene.width as u32,
            scene.height as u32,
            FilterMode::Nearest,
            false,
        ) else {
            eprintln!("skipped: no GPU adapter in this environment");
            return;
        };
        for (i, &idx) in scene.indices.iter().enumerate() {
            let want = pal[idx as usize];
            let got = [gpu[i * 3], gpu[i * 3 + 1], gpu[i * 3 + 2]];
            for c in 0..3 {
                assert!(
                    (want[c] as i32 - got[c] as i32).abs() <= 1,
                    "px {i} ch {c}: want {} got {}",
                    want[c],
                    got[c]
                );
            }
        }
    }

    #[test]
    fn offscreen_srgb_target_matches_cpu_palette() {
        let Some(scene) = load_may() else {
            eprintln!("skipped: bundles/may missing");
            return;
        };
        let pal = scene.palette_at(23.0 * 3600.0 + 39.0 * 60.0, 0.0, lbm_core::DEFAULT_BLEND_WINDOW);
        let Some(gpu) = render_offscreen(
            &scene,
            &pal,
            &Grade::IDENTITY,
            scene.width as u32,
            scene.height as u32,
            FilterMode::Nearest,
            true,
        ) else {
            eprintln!("skipped: no GPU adapter in this environment");
            return;
        };
        for (i, &idx) in scene.indices.iter().enumerate() {
            let want = pal[idx as usize];
            let got = [gpu[i * 3], gpu[i * 3 + 1], gpu[i * 3 + 2]];
            for c in 0..3 {
                assert!(
                    (want[c] as i32 - got[c] as i32).abs() <= 1,
                    "px {i} ch {c}: want {} got {}",
                    want[c],
                    got[c]
                );
            }
        }
    }

    #[test]
    fn offscreen_zero_saturation_is_gray() {
        let Some(scene) = load_may() else {
            eprintln!("skipped: bundles/may missing");
            return;
        };
        let pal = scene.palette_at(43200.0, 0.0, lbm_core::DEFAULT_BLEND_WINDOW);
        let gray = Grade { saturation: 0.0, ..Grade::IDENTITY };
        let Some(gpu) = render_offscreen(&scene, &pal, &gray, 64, 48, FilterMode::Nearest, false) else {
            eprintln!("skipped: no GPU adapter in this environment");
            return;
        };
        for px in gpu.chunks_exact(3) {
            assert!((px[0] as i32 - px[1] as i32).abs() <= 1, "{px:?}");
            assert!((px[1] as i32 - px[2] as i32).abs() <= 1, "{px:?}");
        }
    }

    #[test]
    fn filter_2_5x_sharp_bilinear_png_test() {
        use lbm_core::{bundle::Palette, GradeSet};
        let (sw, sh) = (32usize, 24usize);
        let mut indices = vec![0u8; sw * sh];
        for y in 0..sh {
            for x in 0..sw {
                indices[y * sw + x] = (x % 2) as u8;
            }
        }
        let mut colors = [[0u8; 3]; 256];
        colors[1] = [255, 255, 255];
        let g = Grade::IDENTITY;
        let scene = Scene {
            name: "stripes".into(),
            width: sw,
            height: sh,
            indices,
            palettes: vec![Palette { name: "base".into(), colors, cycles: vec![] }],
            timeline: vec![],
            grades: GradeSet { clear: g, cloudy: g, rain: g },
            hist: vec![0; 256],
        };
        let (ow, oh) = (80u32, 60u32); // exact 2.5x
        let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target");
        for (mode, name) in [
            (FilterMode::Nearest, "nearest"),
            (FilterMode::SharpBilinear, "sharp_bilinear"),
            (FilterMode::Smooth, "smooth"),
        ] {
            let Some(rgb) = render_offscreen(&scene, &colors, &g, ow, oh, mode, false) else {
                eprintln!("skipped: no GPU adapter in this environment");
                return;
            };
            let png = lbm_services::export::png_bytes(ow as usize, oh as usize, &rgb).unwrap();
            let _ = std::fs::write(out_dir.join(format!("filter_test_{name}.png")), png);
            if mode == FilterMode::SharpBilinear {
                // Every 5-pixel period (2 source texels at 2.5x) must repeat identically across rows.
                let row = &rgb[10 * ow as usize * 3..11 * ow as usize * 3];
                for x in 5..(ow as usize - 5) {
                    let a = row[x * 3] as i32;
                    let b = row[(x + 5) * 3] as i32;
                    assert!((a - b).abs() <= 2, "x={x}: {a} vs {b}");
                }
            }
        }
    }
}
