use std::f32::consts::TAU;
use std::sync::Arc;

use iced::mouse;
use iced::widget::shader::{self, Pipeline, Primitive, Shader, Viewport};
use iced::{Element, Length, Rectangle};
use image::imageops::FilterType;

pub const ARTWORK_TEXTURE_SIZE: u32 = 128;
pub const ARTWORK_TEXTURE_PADDING: u32 = 48;
pub const PADDED_TEX_DIM: u32 = ARTWORK_TEXTURE_SIZE + ARTWORK_TEXTURE_PADDING * 2;

#[derive(Debug, Clone)]
pub struct PreblurredArtwork {
    pub key: String,
    pub rgba_padded: Arc<Vec<u8>>,
    pub ratio: f32,
}

impl PreblurredArtwork {
    /// Pre-blurs and saturates cover art into a compact `224x224` RGBA texture (`128` core + `48` edge padding),
    /// matching `PlatformLiquidBackgroundCanvas.skiko.kt` & `ArtworkBackgroundShader.kt`.
    pub fn from_encoded_bytes(key: String, bytes: &[u8]) -> Option<Self> {
        let img = image::load_from_memory(bytes).ok()?;
        let ratio = (img.width() as f32 / img.height().max(1) as f32).clamp(0.4, 2.5);
        let core = img
            .resize_exact(
                ARTWORK_TEXTURE_SIZE,
                ARTWORK_TEXTURE_SIZE,
                FilterType::Triangle,
            )
            .to_rgba8();

        let blurred_core = image::imageops::blur(&core, 12.0);
        let pad = ARTWORK_TEXTURE_PADDING as i32;
        let full = PADDED_TEX_DIM as i32;
        let mut rgba = vec![0u8; (full * full * 4) as usize];

        for y in 0..full {
            for x in 0..full {
                let cx = x - pad;
                let cy = y - pad;
                if cx >= 0
                    && cy >= 0
                    && cx < ARTWORK_TEXTURE_SIZE as i32
                    && cy < ARTWORK_TEXTURE_SIZE as i32
                {
                    let px = blurred_core.get_pixel(cx as u32, cy as u32);
                    let [r, g, b, a] = boost_saturation_premul(px.0, 2.5);
                    let idx = ((y * full + x) * 4) as usize;
                    rgba[idx] = r;
                    rgba[idx + 1] = g;
                    rgba[idx + 2] = b;
                    rgba[idx + 3] = a;
                } else {
                    // Feather outside padding smoothly to transparent premultiplied alpha
                    let sx = cx.clamp(0, ARTWORK_TEXTURE_SIZE as i32 - 1) as u32;
                    let sy = cy.clamp(0, ARTWORK_TEXTURE_SIZE as i32 - 1) as u32;
                    let dx = if cx < 0 {
                        -cx
                    } else if cx >= ARTWORK_TEXTURE_SIZE as i32 {
                        cx - (ARTWORK_TEXTURE_SIZE as i32 - 1)
                    } else {
                        0
                    };
                    let dy = if cy < 0 {
                        -cy
                    } else if cy >= ARTWORK_TEXTURE_SIZE as i32 {
                        cy - (ARTWORK_TEXTURE_SIZE as i32 - 1)
                    } else {
                        0
                    };
                    let dist = ((dx * dx + dy * dy) as f32).sqrt();
                    let fade = (1.0 - dist / (ARTWORK_TEXTURE_PADDING as f32)).clamp(0.0, 1.0);
                    let px = blurred_core.get_pixel(sx, sy);
                    let [r, g, b, a] = boost_saturation_premul(px.0, 2.5);
                    let idx = ((y * full + x) * 4) as usize;
                    rgba[idx] = ((f32::from(r) * fade).round()) as u8;
                    rgba[idx + 1] = ((f32::from(g) * fade).round()) as u8;
                    rgba[idx + 2] = ((f32::from(b) * fade).round()) as u8;
                    rgba[idx + 3] = ((f32::from(a) * fade).round()) as u8;
                }
            }
        }

        Some(Self {
            key,
            rgba_padded: Arc::new(rgba),
            ratio,
        })
    }
}

fn boost_saturation_premul(px: [u8; 4], saturation: f32) -> [u8; 4] {
    let r = f32::from(px[0]) / 255.0;
    let g = f32::from(px[1]) / 255.0;
    let b = f32::from(px[2]) / 255.0;
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let sr = (luma + (r - luma) * saturation).clamp(0.0, 1.0);
    let sg = (luma + (g - luma) * saturation).clamp(0.0, 1.0);
    let sb = (luma + (b - luma) * saturation).clamp(0.0, 1.0);
    [
        (sr * 255.0).round() as u8,
        (sg * 255.0).round() as u8,
        (sb * 255.0).round() as u8,
        px[3],
    ]
}

#[derive(Debug, Clone)]
pub struct ArtworkShaderProgram {
    pub current: Option<PreblurredArtwork>,
    pub previous: Option<PreblurredArtwork>,
    pub elapsed_secs: f32,
    pub crossfade: f32,
    pub liquid_mode: bool,
    pub scrim_alpha: f32,
    pub mirror_seam: f32,
    pub mirror_fade_start: f32,
    pub fallback_rgb: [f32; 4],
}

pub fn liquid_artwork_shader<'a, Message: 'a>(
    program: ArtworkShaderProgram,
) -> Element<'a, Message> {
    Shader::new(program)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

#[derive(Debug, Clone)]
pub struct ArtworkShaderPrimitive {
    current: Option<PreblurredArtwork>,
    previous: Option<PreblurredArtwork>,
    uniforms: [f32; 24],
}

impl<Message> shader::Program<Message> for ArtworkShaderProgram {
    type State = ();
    type Primitive = ArtworkShaderPrimitive;

    fn draw(
        &self,
        _state: &Self::State,
        _cursor: mouse::Cursor,
        bounds: Rectangle,
    ) -> Self::Primitive {
        let time_ms = (self.elapsed_secs.max(0.0) * 1000.0) as u64;
        let a0 = -TAU * ((time_ms % 130_000) as f32 / 130_000.0);
        let a1 = TAU * ((time_ms % 90_000) as f32 / 90_000.0);
        let a2 = TAU * ((time_ms % 70_000) as f32 / 70_000.0);

        let w = bounds.width.max(1.0);
        let h = bounds.height.max(1.0);
        let r0 = self.current.as_ref().map(|a| a.ratio).unwrap_or(1.0);
        let r1 = self.previous.as_ref().map(|a| a.ratio).unwrap_or(r0);

        let img_h = if self.mirror_seam > 0.0 {
            h * self.mirror_seam
        } else {
            h.max(w / r0)
        };
        let img_w = img_h * r0;
        let crop = [
            (w - img_w) * 0.5,
            if self.mirror_seam > 0.0 {
                0.0
            } else {
                (h - img_h) * 0.5
            },
            img_w.max(1.0),
            img_h.max(1.0),
        ];

        let uniforms = [
            // vec4(bounds.x, bounds.y, bounds.width, bounds.height)
            bounds.x,
            bounds.y,
            w,
            h,
            // vec4(ratio_cur, ratio_prev, crossfade, liquid_flag)
            r0,
            r1,
            self.crossfade.clamp(0.0, 1.0),
            if self.liquid_mode { 1.0 } else { 0.0 },
            // vec4 cosines
            a0.cos(),
            a1.cos(),
            a2.cos(),
            self.scrim_alpha,
            // vec4 sines + mirror
            a0.sin(),
            a1.sin(),
            a2.sin(),
            self.mirror_seam * h,
            // crop rect
            crop[0],
            crop[1],
            crop[2],
            crop[3],
            // fallback + fade
            self.fallback_rgb[0],
            self.fallback_rgb[1],
            self.fallback_rgb[2],
            self.mirror_fade_start * h,
        ];

        ArtworkShaderPrimitive {
            current: self.current.clone(),
            previous: self.previous.clone(),
            uniforms,
        }
    }
}

pub struct ArtworkShaderPipeline {
    pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    tex_cur: wgpu::Texture,
    tex_prev: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    uploaded_cur_key: String,
    uploaded_prev_key: String,
}

impl Pipeline for ArtworkShaderPipeline {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("metrolist.artwork.shader"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(WGSL_SOURCE)),
        });

        let make_tex = |label: &str| -> wgpu::Texture {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: PADDED_TEX_DIM,
                    height: PADDED_TEX_DIM,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };

        let tex_cur = make_tex("metrolist.artwork.cur");
        let tex_prev = make_tex("metrolist.artwork.prev");
        let fallback = vec![24u8; (PADDED_TEX_DIM * PADDED_TEX_DIM * 4) as usize];
        write_padded_texture(queue, &tex_cur, &fallback);
        write_padded_texture(queue, &tex_prev, &fallback);

        let view_cur = tex_cur.create_view(&wgpu::TextureViewDescriptor::default());
        let view_prev = tex_prev.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("metrolist.artwork.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("metrolist.artwork.uniforms"),
            size: 96,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("metrolist.artwork.bgl"),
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

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("metrolist.artwork.bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view_cur),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&view_prev),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("metrolist.artwork.pl"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("metrolist.artwork.pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        Self {
            pipeline,
            uniform_buf,
            tex_cur,
            tex_prev,
            bind_group,
            uploaded_cur_key: String::new(),
            uploaded_prev_key: String::new(),
        }
    }
}

impl Primitive for ArtworkShaderPrimitive {
    type Pipeline = ArtworkShaderPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let mut uniforms = self.uniforms;
        let scale = viewport.scale_factor();
        let vp = viewport.physical_size();
        // Pack viewport physical dimensions + bounds scale cleanly for pixel-exact fragment coordinates.
        uniforms[0] = bounds.x * scale;
        uniforms[1] = bounds.y * scale;
        uniforms[2] = bounds.width.max(1.0) * scale;
        uniforms[3] = bounds.height.max(1.0) * scale;
        uniforms[15] *= scale;
        uniforms[16] *= scale;
        uniforms[17] *= scale;
        uniforms[18] *= scale;
        uniforms[19] *= scale;
        uniforms[23] *= scale;
        let _ = vp;

        let mut bytes = [0u8; 96];
        for (i, val) in uniforms.iter().enumerate() {
            bytes[i * 4..(i + 1) * 4].copy_from_slice(&val.to_le_bytes());
        }
        queue.write_buffer(&pipeline.uniform_buf, 0, &bytes);

        if let Some(ref cur) = self.current
            && pipeline.uploaded_cur_key != cur.key
        {
            write_padded_texture(queue, &pipeline.tex_cur, &cur.rgba_padded);
            pipeline.uploaded_cur_key = cur.key.clone();
        }
        if let Some(ref prev) = self.previous
            && pipeline.uploaded_prev_key != prev.key
        {
            write_padded_texture(queue, &pipeline.tex_prev, &prev.rgba_padded);
            pipeline.uploaded_prev_key = prev.key.clone();
        }
    }

    fn draw(&self, pipeline: &Self::Pipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        render_pass.set_pipeline(&pipeline.pipeline);
        render_pass.set_bind_group(0, &pipeline.bind_group, &[]);
        render_pass.draw(0..3, 0..1);
        true
    }
}

fn write_padded_texture(queue: &wgpu::Queue, texture: &wgpu::Texture, rgba: &[u8]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(PADDED_TEX_DIM * 4),
            rows_per_image: Some(PADDED_TEX_DIM),
        },
        wgpu::Extent3d {
            width: PADDED_TEX_DIM,
            height: PADDED_TEX_DIM,
            depth_or_array_layers: 1,
        },
    );
}

const WGSL_SOURCE: &str = r#"
struct Uniforms {
    viewport: vec4<f32>,
    meta: vec4<f32>,
    cosines: vec4<f32>,
    sines: vec4<f32>,
    crop: vec4<f32>,
    fallback: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var tex_cur: texture_2d<f32>;
@group(0) @binding(2) var tex_prev: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
        vec2<f32>(-1.0, 1.0)
    );
    return vec4<f32>(pos[idx], 0.0, 1.0);
}

fn unrotate(p: vec2<f32>, c: f32, s: f32) -> vec2<f32> {
    return vec2<f32>(c * p.x + s * p.y, -s * p.x + c * p.y);
}

fn over_col(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return a + b * (1.0 - a.a);
}

fn sample_art(uv: vec2<f32>, old: bool) -> vec4<f32> {
    let scaled = (uv * 128.0 + 48.0) / 224.0;
    if scaled.x < 0.0 || scaled.y < 0.0 || scaled.x > 1.0 || scaled.y > 1.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    if old {
        return textureSampleLevel(tex_prev, samp, scaled, 0.0);
    }
    return textureSampleLevel(tex_cur, samp, scaled, 0.0);
}

fn layers(p: vec2<f32>, ratio: f32, old: bool, alpha: f32) -> vec4<f32> {
    let vp = u.viewport.zw;
    let d = max(vp.x, vp.y) * 1.3;
    let pivot = vec2<f32>(d * 0.5, d * 0.5);
    let offset = (vp - vec2<f32>(d, d)) * 0.5;
    let dimensions = vec2<f32>(d * ratio, d);

    let a = (unrotate(p - offset - pivot, u.cosines.x, u.sines.x) + pivot) / dimensions;
    let b = (unrotate(p - offset + vp * vec2<f32>(0.95, 0.7) - pivot, u.cosines.y, u.sines.y) + pivot) / dimensions;
    let q = unrotate(p - vp * 0.5, u.cosines.z, u.sines.z) + vp * 0.5;
    let c = (unrotate(q - offset + vp * vec2<f32>(0.5, -0.7) - pivot, u.cosines.z, u.sines.z) + pivot) / dimensions;

    let first = sample_art(a, old) * alpha;
    let second = sample_art(b, old) * alpha;
    let third = sample_art(c, old) * alpha;
    return third + (second + first * (1.0 - second.a)) * (1.0 - third.a);
}

@fragment
fn fs_main(@builtin(position) frag_coord: vec4<f32>) -> @location(0) vec4<f32> {
    let p_local = frag_coord.xy - u.viewport.xy;
    let vp = u.viewport.zw;

    if u.meta.w > 0.5 {
        let p = (p_local - vp * 0.5) / 1.3 + vp * 0.5;
        var color = layers(p, u.meta.x, false, u.meta.z);
        if u.meta.z < 1.0 {
            color = over_col(color, layers(p, u.meta.y, true, 1.0 - u.meta.z));
        }
        color = over_col(vec4<f32>(0.0, 0.0, 0.0, 128.0 / 255.0), color);
        return over_col(vec4<f32>(13.0 / 255.0, 13.0 / 255.0, 13.0 / 255.0, 13.0 / 255.0), color);
    }

    let seam = u.sines.w;
    var color: vec4<f32>;
    if seam > 0.0 && p_local.y > seam {
        let m = vec2<f32>(p_local.x, seam - 0.4 * (p_local.y - seam));
        let uv = (m - u.crop.xy) / u.crop.zw;
        let refl = sample_art(uv, false);
        let d = (p_local.y - seam) / vp.y;
        let edge_col = vec4<f32>(u.fallback.xyz * 0.65, 1.0);
        color = mix(refl, edge_col, smoothstep(0.0, 0.35, d));
    } else {
        let uv = (p_local - u.crop.xy) / u.crop.zw;
        color = sample_art(uv, false);
    }

    color = over_col(vec4<f32>(0.0, 0.0, 0.0, u.cosines.w), color);
    if seam > 0.0 {
        let fade_len = max(1.0, seam - u.fallback.w);
        color = color * clamp((p_local.y - u.fallback.w) / fade_len, 0.0, 1.0);
    }
    return color;
}
"#;
