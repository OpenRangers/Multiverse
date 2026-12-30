//! Нижние слои карты и форм часто одинаковы при смене подсказки, рамки
//! или кадра значка. Храним их после смешивания в формате экрана.
//! Остаток команд смешивается в прежнем порядке поверх точной копии.
use super::{Draw, Gfx, Pipe};

#[derive(Default)]
pub(super) struct Layer {
    image: Option<Image>,
    previous: Vec<Draw>,
    pub(super) len: usize,
}

pub(super) struct Image {
    view: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
}

impl Image {
    fn new(g: &Gfx) -> Self {
        let device = &g.device;
        let format = g.config.format;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("слой"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
@group(0) @binding(0) var image: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
    let uv=vec2<f32>(f32((i<<1u)&2u),f32(i&2u));
    return vec4<f32>(uv*2.0-1.0,0.0,1.0);
}

@fragment
fn fs(@builtin(position) p:vec4<f32>)->@location(0) vec4<f32>{
    return textureLoad(image,vec2<i32>(p.xy),0);
}
"#
                .into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("слой"),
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
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("слой"),
                size: wgpu::Extent3d {
                    width: g.config.width,
                    height: g.config.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("слой"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        Self {
            pipeline,
            view,
            bind,
        }
    }
    pub(super) fn copy(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

impl Layer {
    pub(super) fn invalidate(&mut self) {
        self.len = 0;
        self.previous.clear();
    }
    pub(super) fn split(&mut self, g: &mut Gfx, draws: &[Draw]) -> (usize, Option<&Image>) {
        if draws.len() < 96 || g.atlas.separate || draws.iter().any(|d| d.pipe == Pipe::Mesh) {
            self.invalidate();
            return (0, None);
        }
        let same = draws
            .iter()
            .zip(&self.previous)
            .take_while(|(a, b)| a == b)
            .count();
        if self.len > 0 && same >= self.len {
            return (self.len, self.image.as_ref());
        }
        self.len = 0;
        self.previous.clear();
        self.previous.extend_from_slice(draws);
        if same * 4 < draws.len() * 3 {
            return (0, None);
        }
        let image = self.image.get_or_insert_with(|| Image::new(g));
        g.draw_sprites(&image.view, &draws[..same], None);
        self.len = same;
        (same, Some(image))
    }
}
