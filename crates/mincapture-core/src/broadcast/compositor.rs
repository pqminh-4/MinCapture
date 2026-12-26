use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use image::codecs::jpeg::JpegEncoder;
use image::{ColorType, ImageEncoder};

use crate::broadcast::model::{parse_hex_rgb, Scene};
use crate::broadcast::sources::SourceManager;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LayerUniforms {
    rect_px: [f32; 4],
    canvas_flip: [f32; 4],
    crop: [f32; 4],
    style: [f32; 4],
    border_bright: [f32; 4],
    color_adj: [f32; 4],
    chroma_key: [f32; 4],
    // [smoothness, rotation_rad, glow_pad_px, 0.0]
    chroma_extra: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TransitionUniforms {
    params: [f32; 4],
}

struct CachedGpuTexture {
    width: u32,
    height: u32,
    generation: u64,
    tex_ver: u64,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

struct CachedLayerBinding {
    tex_ver: u64,
    ubuf: wgpu::Buffer,
    bg: wgpu::BindGroup,
}

struct InFlightReadback {
    buf_idx: usize,
    sub_idx: wgpu::SubmissionIndex,
    rx: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
}

struct RenderTarget {
    width: u32,
    height: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    padded_bytes_per_row: u32,
    staging_buffers: Option<[wgpu::Buffer; 2]>,
    next_write_idx: usize,
    in_flight: Option<InFlightReadback>,
}

impl RenderTarget {
    fn new(device: &wgpu::Device, width: u32, height: u32, label: &str, with_readback: bool) -> Self {
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        if with_readback {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let unpadded_row = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded_row.div_ceil(align) * align;

        let staging_buffers = if with_readback {
            let buf_size = (padded_bytes_per_row as u64) * (height as u64);
            let mk_buf = |idx: usize| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(&format!("{label}_staging_{idx}")),
                    size: buf_size,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                })
            };
            Some([mk_buf(0), mk_buf(1)])
        } else {
            None
        };

        Self {
            width,
            height,
            texture,
            view,
            padded_bytes_per_row,
            staging_buffers,
            next_write_idx: 0,
            in_flight: None,
        }
    }

    fn encode_copy(&mut self, enc: &mut wgpu::CommandEncoder) -> Option<usize> {
        let staging = self.staging_buffers.as_ref()?;
        let idx = self.next_write_idx;
        self.next_write_idx = (self.next_write_idx + 1) % 2;
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging[idx],
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        Some(idx)
    }

    /// Registers `map_async` immediately on the newly submitted staging buffer,
    /// then harvests the PREVIOUS frame's already-pending staging buffer without deadlocking.
    fn swap_and_read_previous(
        &mut self,
        device: &wgpu::Device,
        new_buf_idx: usize,
        new_sub_idx: wgpu::SubmissionIndex,
    ) -> Result<Option<Arc<Vec<u8>>>, String> {
        let Some(ref staging_buffers) = self.staging_buffers else {
            return Ok(None);
        };
        let (tx, rx) = std::sync::mpsc::channel();
        staging_buffers[new_buf_idx]
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx.send(res);
            });

        let prev = self.in_flight.replace(InFlightReadback {
            buf_idx: new_buf_idx,
            sub_idx: new_sub_idx,
            rx,
        });

        let Some(prev_rb) = prev else {
            return Ok(None);
        };

        device.poll(wgpu::Maintain::Poll);
        let map_res = match prev_rb.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                device.poll(wgpu::Maintain::WaitForSubmissionIndex(prev_rb.sub_idx));
                device.poll(wgpu::Maintain::Poll);
                match prev_rb.rx.try_recv() {
                    Ok(r) => r,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        device.poll(wgpu::Maintain::Wait);
                        prev_rb
                            .rx
                            .recv()
                            .map_err(|_| "GPU staging recv failed".to_string())?
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        return Err("GPU staging channel disconnected".to_string());
                    }
                }
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return Err("GPU staging channel disconnected".to_string());
            }
        };
        map_res.map_err(|e| format!("GPU staging map failed: {e}"))?;

        let staging = &self.staging_buffers.as_ref().unwrap()[prev_rb.buf_idx];
        let mapped = staging.slice(..).get_mapped_range();
        let row_bytes = (self.width * 4) as usize;
        let padded = self.padded_bytes_per_row as usize;
        let rgba = if padded == row_bytes {
            mapped.to_vec()
        } else {
            let mut out = vec![0u8; row_bytes * self.height as usize];
            for y in 0..self.height as usize {
                let s = y * padded;
                let d = y * row_bytes;
                out[d..d + row_bytes].copy_from_slice(&mapped[s..s + row_bytes]);
            }
            out
        };
        drop(mapped);
        staging.unmap();
        Ok(Some(Arc::new(rgba)))
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuCompositorProbe {
    pub available: bool,
    pub adapter_name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
    pub driver_info: String,
    pub error: Option<String>,
}

/// Probes available DirectX 12 / Vulkan / GL GPU adapters for the Settings Diagnostics panel.
pub fn probe_gpu_compositor() -> GpuCompositorProbe {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::DX12 | wgpu::Backends::VULKAN | wgpu::Backends::GL,
        ..Default::default()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))
    .or_else(|| {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: true,
        }))
    });

    match adapter {
        Some(ad) => {
            let info = ad.get_info();
            GpuCompositorProbe {
                available: true,
                adapter_name: info.name,
                backend: format!("{:?}", info.backend),
                device_type: format!("{:?}", info.device_type),
                driver: info.driver,
                driver_info: info.driver_info,
                error: None,
            }
        }
        None => GpuCompositorProbe {
            available: false,
            adapter_name: "None".to_string(),
            backend: "None".to_string(),
            device_type: "None".to_string(),
            driver: String::new(),
            driver_info: String::new(),
            error: Some("No DirectX 12 / Vulkan GPU adapter found".to_string()),
        },
    }
}

pub struct RenderedBroadcastFrame {
    pub width: u32,
    pub height: u32,
    pub program_rgba: Option<Arc<Vec<u8>>>,
    pub preview_rgba: Option<Arc<Vec<u8>>>,
    pub vcam_rgba: Option<Arc<Vec<u8>>>,
}

pub struct GpuCompositor {
    device: wgpu::Device,
    queue: wgpu::Queue,
    composite_pipeline: wgpu::RenderPipeline,
    composite_bgl: wgpu::BindGroupLayout,
    transition_pipeline: wgpu::RenderPipeline,
    transition_bgl: wgpu::BindGroupLayout,
    trans_ubuf: wgpu::Buffer,
    trans_bg: wgpu::BindGroup,
    sampler: wgpu::Sampler,
    source_textures: HashMap<String, CachedGpuTexture>,
    layer_bindings: HashMap<(u8, String), CachedLayerBinding>,
    next_tex_ver: u64,
    scene_a_target: RenderTarget,
    scene_b_target: RenderTarget,
    program_target: RenderTarget,
    preview_target: RenderTarget,
    vcam_target: Option<RenderTarget>,
    width: u32,
    height: u32,
}

impl GpuCompositor {
    fn build_trans_bind_group(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        ubuf: &wgpu::Buffer,
        view_a: &wgpu::TextureView,
        view_b: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("trans_bg"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view_a),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(view_b),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    pub fn new(width: u32, height: u32) -> Result<Self, String> {
        let w = (width.max(320) & !1).max(320);
        let h = (height.max(240) & !1).max(240);

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12 | wgpu::Backends::VULKAN | wgpu::Backends::GL,
            ..Default::default()
        });

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .or_else(|| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: true,
            }))
        })
        .ok_or_else(|| "No GPU adapter available for wgpu compositor".to_string())?;

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("MinCapture Broadcast DX12 Device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .map_err(|e| format!("wgpu request_device error: {e}"))?;

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        // 1. Composite Shader & Pipeline
        let comp_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("composite_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/composite.wgsl").into()),
        });

        let composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("composite_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let comp_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("composite_layout"),
            bind_group_layouts: &[&composite_bgl],
            push_constant_ranges: &[],
        });

        let composite_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("composite_pipeline"),
            layout: Some(&comp_layout),
            vertex: wgpu::VertexState {
                module: &comp_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &comp_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        // 2. Transition Shader & Pipeline
        let trans_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("transition_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/transition.wgsl").into()),
        });

        let transition_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("transition_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let trans_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("transition_layout"),
            bind_group_layouts: &[&transition_bgl],
            push_constant_ranges: &[],
        });

        let transition_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("transition_pipeline"),
            layout: Some(&trans_layout),
            vertex: wgpu::VertexState {
                module: &trans_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &trans_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        // SceneA and SceneB never perform CPU readback — omit staging buffers (saves 33–133 MB VRAM/RAM!)
        let scene_a_target = RenderTarget::new(&device, w, h, "scene_a", false);
        let scene_b_target = RenderTarget::new(&device, w, h, "scene_b", false);
        let program_target = RenderTarget::new(&device, w, h, "program", true);
        let preview_target = RenderTarget::new(&device, w, h, "preview", true);

        let trans_ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("trans_ubuf_cached"),
            size: std::mem::size_of::<TransitionUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let trans_bg = Self::build_trans_bind_group(
            &device,
            &transition_bgl,
            &trans_ubuf,
            &scene_a_target.view,
            &scene_b_target.view,
            &sampler,
        );

        Ok(Self {
            device,
            queue,
            composite_pipeline,
            composite_bgl,
            transition_pipeline,
            transition_bgl,
            trans_ubuf,
            trans_bg,
            sampler,
            source_textures: HashMap::new(),
            layer_bindings: HashMap::new(),
            next_tex_ver: 1,
            scene_a_target,
            scene_b_target,
            program_target,
            preview_target,
            vcam_target: None,
            width: w,
            height: h,
        })
    }

    pub fn resize_if_needed(&mut self, width: u32, height: u32) {
        let w = (width.max(320) & !1).max(320);
        let h = (height.max(240) & !1).max(240);
        if w == self.width && h == self.height {
            return;
        }
        self.width = w;
        self.height = h;
        self.scene_a_target = RenderTarget::new(&self.device, w, h, "scene_a", false);
        self.scene_b_target = RenderTarget::new(&self.device, w, h, "scene_b", false);
        self.program_target = RenderTarget::new(&self.device, w, h, "program", true);
        self.preview_target = RenderTarget::new(&self.device, w, h, "preview", true);
        self.vcam_target = None;
        self.trans_bg = Self::build_trans_bind_group(
            &self.device,
            &self.transition_bgl,
            &self.trans_ubuf,
            &self.scene_a_target.view,
            &self.scene_b_target.view,
            &self.sampler,
        );
    }

    /// Evicts cached GPU textures and uniform bindings for deleted or inactive sources (prevents VRAM leak).
    pub fn retain_sources(&mut self, active_ids: &HashSet<String>) {
        self.source_textures.retain(|id, _| active_ids.contains(id));
        self.layer_bindings
            .retain(|(_, id), _| active_ids.contains(id));
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn upload_source_if_changed(&mut self, source_id: &str, source_mgr: &SourceManager) -> bool {
        let Some(frame) = source_mgr.get_frame(source_id) else {
            return false;
        };
        let max_dim = self.device.limits().max_texture_dimension_2d;
        if frame.width == 0 || frame.height == 0 || frame.width > max_dim || frame.height > max_dim {
            return false;
        }

        let needs_recreate = match self.source_textures.get(source_id) {
            Some(c) => c.width != frame.width || c.height != frame.height,
            None => true,
        };

        if needs_recreate {
            let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(source_id),
                size: wgpu::Extent3d {
                    width: frame.width,
                    height: frame.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            let tv = self.next_tex_ver;
            self.next_tex_ver = self.next_tex_ver.wrapping_add(1);
            self.source_textures.insert(
                source_id.to_string(),
                CachedGpuTexture {
                    width: frame.width,
                    height: frame.height,
                    generation: 0,
                    tex_ver: tv,
                    texture: tex,
                    view,
                },
            );
        }

        if let Some(entry) = self.source_textures.get_mut(source_id) {
            if entry.generation != frame.generation {
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &entry.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &frame.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(frame.width * 4),
                        rows_per_image: Some(frame.height),
                    },
                    wgpu::Extent3d {
                        width: frame.width,
                        height: frame.height,
                        depth_or_array_layers: 1,
                    },
                );
                entry.generation = frame.generation;
            }
            return true;
        }
        false
    }

    fn encode_scene_pass(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target_is: TargetSlot,
        scene: &Scene,
        source_mgr: &SourceManager,
    ) {
        let slot_key = target_is as u8;
        let mut draw_keys: Vec<(u8, String)> = Vec::new();

        for src in &scene.sources {
            if !src.visible {
                continue;
            }
            if self.upload_source_if_changed(&src.id, source_mgr) {
                let border_rgb = parse_hex_rgb(&src.filters.border_color);
                let key_rgb = parse_hex_rgb(&src.filters.chroma_key.key_color);
                let border_w = src.filters.border_width.max(0.0);
                let glow_pad = if border_w > 0.25 {
                    (border_w * 3.0 + 8.0).min(24.0)
                } else {
                    0.0
                };
                let uniforms = LayerUniforms {
                    rect_px: [
                        src.transform.x,
                        src.transform.y,
                        src.transform.width.max(1.0),
                        src.transform.height.max(1.0),
                    ],
                    canvas_flip: [
                        self.width as f32,
                        self.height as f32,
                        if src.transform.flip_h { 1.0 } else { 0.0 },
                        if src.transform.flip_v { 1.0 } else { 0.0 },
                    ],
                    crop: [
                        src.transform.crop_left,
                        src.transform.crop_top,
                        src.transform.crop_right,
                        src.transform.crop_bottom,
                    ],
                    style: [
                        src.filters.opacity.clamp(0.0, 1.0),
                        src.filters.corner_radius.max(0.0),
                        border_w,
                        if src.filters.chroma_key.enabled { 1.0 } else { 0.0 },
                    ],
                    border_bright: [
                        border_rgb[0],
                        border_rgb[1],
                        border_rgb[2],
                        src.filters.color_correction.brightness,
                    ],
                    color_adj: [
                        src.filters.color_correction.contrast,
                        src.filters.color_correction.saturation,
                        src.filters.color_correction.gamma,
                        src.filters.chroma_key.spill_reduction,
                    ],
                    chroma_key: [
                        key_rgb[0],
                        key_rgb[1],
                        key_rgb[2],
                        src.filters.chroma_key.similarity,
                    ],
                    chroma_extra: [
                        src.filters.chroma_key.smoothness,
                        src.transform.rotation_deg.to_radians(),
                        glow_pad,
                        0.0,
                    ],
                };

                if let Some(tex) = self.source_textures.get(&src.id) {
                    let key = (slot_key, src.id.clone());
                    let needs_bind = match self.layer_bindings.get(&key) {
                        Some(b) => b.tex_ver != tex.tex_ver,
                        None => true,
                    };
                    if needs_bind {
                        let ubuf = self.device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("layer_ubuf_cached"),
                            size: std::mem::size_of::<LayerUniforms>() as u64,
                            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                            mapped_at_creation: false,
                        });
                        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("layer_bg_cached"),
                            layout: &self.composite_bgl,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: ubuf.as_entire_binding(),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::TextureView(&tex.view),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 2,
                                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                                },
                            ],
                        });
                        self.layer_bindings.insert(
                            key.clone(),
                            CachedLayerBinding {
                                tex_ver: tex.tex_ver,
                                ubuf,
                                bg,
                            },
                        );
                    }
                    if let Some(binding) = self.layer_bindings.get(&key) {
                        self.queue
                            .write_buffer(&binding.ubuf, 0, bytemuck::bytes_of(&uniforms));
                        draw_keys.push(key);
                    }
                }
            }
        }

        if matches!(target_is, TargetSlot::VCam) && self.vcam_target.is_none() {
            self.vcam_target = Some(RenderTarget::new(
                &self.device,
                self.width,
                self.height,
                "vcam",
                true,
            ));
        }

        let target_view = match target_is {
            TargetSlot::SceneA => &self.scene_a_target.view,
            TargetSlot::SceneB => &self.scene_b_target.view,
            TargetSlot::Program => &self.program_target.view,
            TargetSlot::Preview => &self.preview_target.view,
            TargetSlot::VCam => &self.vcam_target.as_ref().unwrap().view,
        };

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene_composite_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.023,
                        g: 0.027,
                        b: 0.043,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
        });

        pass.set_pipeline(&self.composite_pipeline);
        for key in &draw_keys {
            if let Some(binding) = self.layer_bindings.get(key) {
                pass.set_bind_group(0, &binding.bg, &[]);
                pass.draw(0..6, 0..1);
            }
        }
    }

    /// Renders Program (with optional live GPU transition from `from_scene` -> `to_scene`),
    /// optional Preview (Studio Mode), and optional dedicated VCam scene (when VCam targets a
    /// distinct scene) in a single command batch using 1-frame pipelined double-buffered staging.
    #[allow(clippy::too_many_arguments)]
    pub fn render_frame(
        &mut self,
        program_scene: &Scene,
        transition_state: Option<(&Scene, &Scene, u32, f32)>,
        preview_scene: Option<&Scene>,
        vcam_scene: Option<&Scene>,
        source_mgr: &SourceManager,
        need_program_rgba: bool,
        need_preview_frame: bool,
    ) -> Result<RenderedBroadcastFrame, String> {
        let want_program = need_program_rgba || need_preview_frame;
        let want_preview = need_preview_frame && preview_scene.is_some();
        let want_vcam = vcam_scene.is_some();

        if !want_program && !want_preview && !want_vcam {
            return Ok(RenderedBroadcastFrame {
                width: self.width,
                height: self.height,
                program_rgba: None,
                preview_rgba: None,
                vcam_rgba: None,
            });
        }

        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("broadcast_frame"),
            });

        if want_program {
            if let Some((from_sc, to_sc, mode, progress)) = transition_state {
                self.encode_scene_pass(&mut enc, TargetSlot::SceneA, from_sc, source_mgr);
                self.encode_scene_pass(&mut enc, TargetSlot::SceneB, to_sc, source_mgr);

                let t_unif = TransitionUniforms {
                    params: [progress.clamp(0.0, 1.0), mode as f32, 0.0, 0.0],
                };
                self.queue
                    .write_buffer(&self.trans_ubuf, 0, bytemuck::bytes_of(&t_unif));

                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("transition_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.program_target.view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    occlusion_query_set: None,
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.transition_pipeline);
                pass.set_bind_group(0, &self.trans_bg, &[]);
                pass.draw(0..6, 0..1);
            } else {
                self.encode_scene_pass(&mut enc, TargetSlot::Program, program_scene, source_mgr);
            }
        }

        if want_preview {
            if let Some(prev_sc) = preview_scene {
                self.encode_scene_pass(&mut enc, TargetSlot::Preview, prev_sc, source_mgr);
            }
        }

        if want_vcam {
            if let Some(vc_sc) = vcam_scene {
                self.encode_scene_pass(&mut enc, TargetSlot::VCam, vc_sc, source_mgr);
            }
        } else if self.vcam_target.is_some() {
            // Release dedicated VCam render target + staging buffers when no longer needed
            self.vcam_target = None;
        }

        let prog_write_idx = if want_program {
            self.program_target.encode_copy(&mut enc)
        } else {
            None
        };
        let prev_write_idx = if want_preview {
            self.preview_target.encode_copy(&mut enc)
        } else {
            None
        };
        let vcam_write_idx = if want_vcam {
            self.vcam_target
                .as_mut()
                .and_then(|vt| vt.encode_copy(&mut enc))
        } else {
            None
        };

        let sub_idx = self.queue.submit(Some(enc.finish()));

        // Always harvest/unmap EVERY target that had `encode_copy` called before propagating any
        // error, so no staging buffer is ever left mapped for the next frame!
        let prog_res = if let Some(w_idx) = prog_write_idx {
            self.program_target
                .swap_and_read_previous(&self.device, w_idx, sub_idx.clone())
        } else {
            Ok(None)
        };

        let prev_res = if let Some(w_idx) = prev_write_idx {
            self.preview_target
                .swap_and_read_previous(&self.device, w_idx, sub_idx.clone())
        } else {
            Ok(None)
        };

        let vcam_res = if let Some(w_idx) = vcam_write_idx {
            if let Some(ref mut vt) = self.vcam_target {
                vt.swap_and_read_previous(&self.device, w_idx, sub_idx)
            } else {
                Ok(None)
            }
        } else {
            Ok(None)
        };

        let program_rgba = prog_res?;
        let preview_rgba = prev_res?;
        let vcam_rgba = vcam_res?;

        Ok(RenderedBroadcastFrame {
            width: self.width,
            height: self.height,
            program_rgba,
            preview_rgba,
            vcam_rgba,
        })
    }
}

#[derive(Clone, Copy)]
#[repr(u8)]
enum TargetSlot {
    SceneA = 0,
    SceneB = 1,
    Program = 2,
    Preview = 3,
    VCam = 4,
}

pub fn transition_mode_id(kind: &str) -> u32 {
    match kind {
        "cut" => 0,
        "fade" => 1,
        "slide_left" => 2,
        "slide_right" => 3,
        "obsidian_wipe" => 4,
        "zoom" => 5,
        _ => 1,
    }
}

/// Zero-JPEG strided RGBA downscaler packed as a compact binary IPC frame:
/// `[width: u32 LE][height: u32 LE][seq_lo: u32 LE][RGBA8 pixels...]`.
/// Eliminates CPU JPEG encoding (Rust) and CPU JPEG decoding (WebView2) for low-latency preview.
pub fn encode_preview_rgba_packet(
    rgba: &[u8],
    width: u32,
    height: u32,
    seq: u64,
) -> Option<Vec<u8>> {
    if width < 2 || height < 2 || rgba.len() < (width as usize) * (height as usize) * 4 {
        return None;
    }
    let max_dim = width.max(height);
    let step = if max_dim > 960 {
        max_dim.div_ceil(960)
    } else {
        1
    };
    let out_w = (width / step).max(1);
    let out_h = (height / step).max(1);
    let pixel_bytes = (out_w as usize) * (out_h as usize) * 4;

    let mut packet = Vec::with_capacity(12 + pixel_bytes);
    packet.extend_from_slice(&out_w.to_le_bytes());
    packet.extend_from_slice(&out_h.to_le_bytes());
    packet.extend_from_slice(&((seq & 0xFFFF_FFFF) as u32).to_le_bytes());

    if step == 1 {
        let total = (width as usize) * (height as usize) * 4;
        packet.extend_from_slice(&rgba[..total]);
        return Some(packet);
    }

    let in_row_stride = (width as usize) * 4;
    let step_u = step as usize;
    let step_px = step_u * 4;
    packet.resize(12 + pixel_bytes, 0);
    let out_pixels = &mut packet[12..];
    let out_row_stride = (out_w as usize) * 4;

    for y in 0..out_h as usize {
        let in_row = &rgba[y * step_u * in_row_stride..(y * step_u + 1) * in_row_stride];
        let out_row = &mut out_pixels[y * out_row_stride..(y + 1) * out_row_stride];
        for (dst, src) in out_row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(in_row.chunks_exact(step_px))
        {
            dst.copy_from_slice(&src[..4]);
        }
    }

    Some(packet)
}

/// Zero-copy strided RGBA -> downscaled RGB JPEG encoder intended to run on a background worker
/// thread or on-demand fallback endpoint.
pub fn encode_preview_jpeg_fast(
    rgba: &[u8],
    width: u32,
    height: u32,
    rgb_scratch: &mut Vec<u8>,
) -> Option<Vec<u8>> {
    if width < 2 || height < 2 || rgba.len() < (width as usize) * (height as usize) * 4 {
        return None;
    }
    // Check max(width, height) so vertical 1080x1920 canvases also downscale cleanly for preview
    let max_dim = width.max(height);
    let step = if max_dim > 1280 {
        max_dim.div_ceil(960)
    } else {
        1
    };
    let out_w = (width / step).max(1);
    let out_h = (height / step).max(1);

    let needed = (out_w as usize) * (out_h as usize) * 3;
    rgb_scratch.resize(needed, 0);

    let in_row_stride = (width as usize) * 4;
    let out_row_stride = (out_w as usize) * 3;
    let step_u = step as usize;
    let step_px = step_u * 4;

    for y in 0..out_h as usize {
        let in_row = &rgba[y * step_u * in_row_stride..(y * step_u + 1) * in_row_stride];
        let out_row = &mut rgb_scratch[y * out_row_stride..(y + 1) * out_row_stride];
        for (dst, src) in out_row
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(in_row.chunks_exact(step_px))
        {
            dst[0] = src[0];
            dst[1] = src[1];
            dst[2] = src[2];
        }
    }

    let mut out = Cursor::new(Vec::with_capacity(48 * 1024));
    let enc = JpegEncoder::new_with_quality(&mut out, 74);
    enc.write_image(rgb_scratch, out_w, out_h, ColorType::Rgb8.into())
        .ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broadcast::model::Scene;

    #[test]
    fn gpu_compositor_renders_pipelined_frames_without_deadlock() {
        let probe = probe_gpu_compositor();
        if !probe.available {
            return;
        }
        let mut comp = GpuCompositor::new(640, 360).expect("GPU compositor init");
        let scene = Scene {
            id: "test".to_string(),
            name: "Test".to_string(),
            hotkey: None,
            sources: vec![],
        };
        let src_mgr = SourceManager::default();
        let mut produced = 0usize;
        let mut rgb_scratch = Vec::new();
        for _ in 0..4 {
            let frame = comp
                .render_frame(&scene, None, None, None, &src_mgr, true, true)
                .expect("render_frame");
            if let Some(rgba) = frame.program_rgba {
                assert_eq!(rgba.len(), 640 * 360 * 4);
                let jpg = encode_preview_jpeg_fast(&rgba, 640, 360, &mut rgb_scratch)
                    .expect("jpeg encode");
                assert!(jpg.len() > 100);
                produced += 1;
            }
        }
        assert_eq!(
            produced, 3,
            "1st frame warms pipeline, frames 2..4 must return RGBA"
        );
    }

    #[test]
    fn preview_rgba_packet_downscales_and_encodes_header() {
        // 1920x1080 -> step 2 -> 960x540
        let w = 1920u32;
        let h = 1080u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        // Stamp first pixel with Studio Crimson #D4455D
        rgba[0] = 0xD4;
        rgba[1] = 0x45;
        rgba[2] = 0x5D;
        rgba[3] = 0xFF;

        let pkt = encode_preview_rgba_packet(&rgba, w, h, 42).expect("packet");
        let out_w = u32::from_le_bytes(pkt[0..4].try_into().unwrap());
        let out_h = u32::from_le_bytes(pkt[4..8].try_into().unwrap());
        let seq = u32::from_le_bytes(pkt[8..12].try_into().unwrap());
        assert_eq!(out_w, 960);
        assert_eq!(out_h, 540);
        assert_eq!(seq, 42);
        assert_eq!(pkt.len(), 12 + (960 * 540 * 4));
        assert_eq!(&pkt[12..16], &[0xD4, 0x45, 0x5D, 0xFF]);

        // Vertical 1080x1920 -> step 2 -> 540x960
        let v_rgba = vec![255u8; (1080 * 1920 * 4) as usize];
        let v_pkt = encode_preview_rgba_packet(&v_rgba, 1080, 1920, 7).expect("vertical");
        assert_eq!(u32::from_le_bytes(v_pkt[0..4].try_into().unwrap()), 540);
        assert_eq!(u32::from_le_bytes(v_pkt[4..8].try_into().unwrap()), 960);
    }
}
