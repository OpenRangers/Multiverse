//! Цвет готового кадра. Рабочий стол и остальные окна не затрагиваем.

use super::Gfx;

fn curve([brightness, contrast]: [i32; 2]) -> [u16; 256] {
    let slider = |v: i32| (v.clamp(0, 100) - 50) as f32 / 50.;
    let (b, c) = (slider(brightness), slider(contrast));
    let (mut x0, y0, mut x1, y1) = if b >= 0. {
        (0., b / 2., 1. - b / 2., 1.)
    } else {
        (-b / 2., 0., 1., 1. + b / 2.)
    };
    let k = (y1 - y0) / (x1 - x0);
    let middle = (0.5 - x0) * k + y0;
    x0 += 0.4 * c * middle;
    x1 -= 0.4 * c * (1. - middle);
    let (i0, i1) = (
        (x0 * 255.).round_ties_even() as i32,
        (x1 * 255.).round_ties_even() as i32,
    );
    let encode = |v: f32| (v.clamp(0., 1.) * 65535.).round_ties_even() as u16;
    let mut out = [encode(y0); 256];
    let step = (y1 - y0) / (i1 - i0) as f32;
    let mut value = y0;
    for i in i0..i1 {
        if let Some(y) = out.get_mut(i as usize) {
            *y = encode(value);
        }
        value += step;
    }
    out[i1.clamp(0, 256) as usize..].fill(encode(y1));
    out
}

const SHADER: &str = r#"
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var<uniform> table: array<vec4<f32>,128>;

@vertex
fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
    let uv=vec2<f32>(f32((i<<1u)&2u),f32(i&2u));
    return vec4<f32>(uv*2.0-1.0,0.0,1.0);
}

fn corrected(v:f32, offset:u32)->f32{
    let i=u32(round(clamp(v,0.0,1.0)*255.0));
    return table[offset+i/4u][i%4u];
}

@fragment
fn fs(@builtin(position) p:vec4<f32>)->@location(0) vec4<f32>{
    let c=textureLoad(image,vec2<i32>(p.xy),0);
    return vec4<f32>(corrected(c.r,0u),corrected(c.g,64u),corrected(c.b,0u),c.a);
}
"#;

pub(super) struct Gamma {
    size: (u32, u32),
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    view: wgpu::TextureView,
    texture: wgpu::Texture,
    hardware: bool,
    pixels: Vec<u16>,
    buffer: wgpu::Buffer,
    last: Option<([i32; 2], bool)>,
}

impl Gamma {
    fn new(g: &Gfx, hardware: bool) -> Self {
        let device = &g.device;
        let format = g.config.format;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gamma"),
            source: wgpu::ShaderSource::Wgsl(if hardware {
                SHADER.into()
            } else {
                // В WebGPU нет формата R5G6B5Unorm. Храним тот же пиксель в R16Uint.
                SHADER
                    .replace("texture_2d<f32>", "texture_2d<u32>")
                    .replace(
                        "let c=textureLoad(image,vec2<i32>(p.xy),0);",
                        "let n=textureLoad(image,vec2<i32>(p.xy),0).x;
                 let c=vec4<f32>(f32(n>>11u)/31.0,f32((n>>5u)&63u)/63.0,f32(n&31u)/31.0,1.0);",
                    )
                    .into()
            }),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gamma"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let (width, height) = (g.config.width, g.config.height);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("до гаммы"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if hardware {
                format
            } else {
                wgpu::TextureFormat::R16Uint
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | if hardware {
                    wgpu::TextureUsages::RENDER_ATTACHMENT
                } else {
                    wgpu::TextureUsages::COPY_DST
                },
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("гамма"),
            size: 2048,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("гамма"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: buffer.as_entire_binding(),
                },
            ],
        });
        Self {
            size: (width, height),
            pipeline,
            hardware,
            texture,
            pixels: Vec::new(),
            bind,
            view,
            buffer,
            last: None,
        }
    }
}

// Вход после распаковки текстуры на видеокарте.
fn levels(settings: [i32; 2]) -> [f32; 512] {
    let table = curve(settings);
    std::array::from_fn(|i| f32::from(table[i % 256]) / 65535.)
}

impl Gfx {
    pub(super) fn draw_frame(
        &mut self,
        view: &wgpu::TextureView,
        draws: &[super::Draw],
        settings: [i32; 2],
    ) {
        self.draw_frame_mode(
            view,
            draws,
            settings,
            crate::screens::settings::live().hardware_render,
        )
    }
    pub(super) fn draw_frame_mode(
        &mut self,
        view: &wgpu::TextureView,
        draws: &[super::Draw],
        settings: [i32; 2],
        hardware: bool,
    ) {
        if hardware && self.gamma.as_ref().is_some_and(|g| !g.hardware) {
            self.gamma = None;
        }
        if hardware && settings == [50, 50] {
            self.draw_into(view, draws);
            return;
        }
        let mut pass = self
            .gamma
            .take()
            .filter(|p| p.size == (self.config.width, self.config.height) && p.hardware == hardware)
            .unwrap_or_else(|| Gamma::new(self, hardware));
        if pass.last != Some((settings, hardware)) {
            let levels = levels(settings);
            self.queue
                .write_buffer(&pass.buffer, 0, bytemuck::cast_slice(&levels));
            pass.last = Some((settings, hardware));
        }
        if hardware {
            self.draw_into(&pass.view, draws);
        } else {
            self.software(draws, &mut pass.pixels);
            self.queue.write_texture(
                pass.texture.as_image_copy(),
                bytemuck::cast_slice(&pass.pixels),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(2 * pass.size.0),
                    rows_per_image: Some(pass.size.1),
                },
                pass.texture.size(),
            );
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut render = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("гамма"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            render.set_pipeline(&pass.pipeline);
            render.set_bind_group(0, &pass.bind, &[]);
            render.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
        self.gamma = Some(pass);
    }
}
