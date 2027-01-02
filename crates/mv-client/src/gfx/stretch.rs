//! Кадр игры меньше экрана: выбранное разрешение рисуется в свою картинку, последний проход растягивает её на окно во
//! весь экран. Режим монитора не меняется: смена режима вешала игру на ноутбуке с двумя видеокартами.
//! Пропорции сохраняются, лишнее по краям — чёрное. Мышь пересчитывается в точки кадра ([`Gfx::window_to_frame`]).

use super::Gfx;

/// Место кадра в окне, точки окна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// Кадр игры.
    canvas: (u32, u32),
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl Place {
    pub(super) fn new(canvas: (u32, u32), window: (u32, u32)) -> Self {
        let (cw, ch) = (f64::from(canvas.0), f64::from(canvas.1));
        let k = (f64::from(window.0) / cw).min(f64::from(window.1) / ch);
        // Разница меньше сотой доли (1366×768 на 1920×1080) — не полоса в одну точку, а весь экран.
        let side = |size: f64, whole: u32| {
            let n = (size * k).round() as u32;
            if n >= whole || u64::from(whole - n) * 100 <= u64::from(whole) {
                whole
            } else {
                n.max(1)
            }
        };
        let (w, h) = (side(cw, window.0), side(ch, window.1));
        Self {
            canvas,
            x: (window.0 - w) / 2,
            y: (window.1 - h) / 2,
            w,
            h,
        }
    }

    /// Точка окна — точкой кадра; полосы по краям — краем кадра.
    fn inside(&self, x: f64, y: f64) -> (f64, f64) {
        let axis = |v: f64, from: u32, len: u32, max: u32| {
            ((v.floor() + 0.5 - f64::from(from)) * f64::from(max) / f64::from(len))
                .floor()
                .clamp(0., f64::from(max - 1))
        };
        (
            axis(x, self.x, self.w, self.canvas.0),
            axis(y, self.y, self.h, self.canvas.1),
        )
    }

    /// Точка кадра — точкой окна.
    fn outside(&self, x: f64, y: f64) -> (f64, f64) {
        let axis = |v: f64, from: u32, len: u32, max: u32| {
            ((v + 0.5) * f64::from(len) / f64::from(max) + f64::from(from)).floor()
        };
        (
            axis(x, self.x, self.w, self.canvas.0),
            axis(y, self.y, self.h, self.canvas.1),
        )
    }

    /// Прямоугольник кадра в окне, когда по краям есть полосы: слева, сверху, справа, снизу.
    fn framed(&self) -> Option<(u32, u32, u32, u32)> {
        (self.x != 0 || self.y != 0).then_some((self.x, self.y, self.x + self.w, self.y + self.h))
    }
}

// Кубическое растяжение (Катмулл — Ром) девятью выборками; выбросы у резких границ срезаны по четырём соседним точкам.
const SHADER: &str = r#"
struct Place { at: vec2<f32>, size: vec2<f32>, image: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var lin: sampler;
@group(0) @binding(2) var<uniform> place: Place;

@vertex
fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
    let uv=vec2<f32>(f32((i<<1u)&2u),f32(i&2u));
    return vec4<f32>(uv*2.0-1.0,0.0,1.0);
}

fn tap(x:f32,y:f32)->vec3<f32>{
    return textureSampleLevel(image,lin,vec2<f32>(x,y)/place.image,0.0).rgb;
}

fn texel(p:vec2<f32>)->vec3<f32>{
    return textureLoad(image,vec2<i32>(clamp(p,vec2<f32>(0.0),place.image-1.0)),0).rgb;
}

@fragment
fn fs(@builtin(position) p:vec4<f32>)->@location(0) vec4<f32>{
    let at=(p.xy-place.at)*place.image/place.size;
    let c=floor(at-0.5)+0.5;
    let f=at-c;
    let w0=f*(-0.5+f*(1.0-0.5*f));
    let w1=1.0+f*f*(-2.5+1.5*f);
    let w2=f*(0.5+f*(2.0-1.5*f));
    let w3=f*f*(-0.5+0.5*f);
    let wm=w1+w2;
    let a=c-1.0;
    let m=c+w2/wm;
    let b=c+2.0;
    let sum=
        tap(a.x,a.y)*w0.x*w0.y+tap(m.x,a.y)*wm.x*w0.y+tap(b.x,a.y)*w3.x*w0.y+
        tap(a.x,m.y)*w0.x*wm.y+tap(m.x,m.y)*wm.x*wm.y+tap(b.x,m.y)*w3.x*wm.y+
        tap(a.x,b.y)*w0.x*w3.y+tap(m.x,b.y)*wm.x*w3.y+tap(b.x,b.y)*w3.x*w3.y;
    let t0=texel(c-0.5);
    let t1=texel(c+vec2<f32>(0.5,-0.5));
    let t2=texel(c+vec2<f32>(-0.5,0.5));
    let t3=texel(c+0.5);
    return vec4<f32>(clamp(sum,min(min(t0,t1),min(t2,t3)),max(max(t0,t1),max(t2,t3))),1.0);
}
"#;

pub(super) struct Stretch {
    pub(super) place: Place,
    /// Сюда рисуется кадр игры.
    pub(super) view: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
}

impl Stretch {
    pub(super) fn new(g: &Gfx, place: Place) -> Self {
        let device = &g.device;
        let format = g.config.format;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("растяжение"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("растяжение"),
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
                label: Some("кадр игры"),
                size: wgpu::Extent3d {
                    width: place.canvas.0,
                    height: place.canvas.1,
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("растяжение"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("растяжение"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let at = [
            place.x,
            place.y,
            place.w,
            place.h,
            place.canvas.0,
            place.canvas.1,
            0,
            0,
        ]
        .map(|v| v as f32);
        g.queue.write_buffer(&buffer, 0, bytemuck::bytes_of(&at));
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("растяжение"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: buffer.as_entire_binding(),
                },
            ],
        });
        Self {
            place,
            view,
            pipeline,
            bind,
        }
    }

    /// Готовый кадр — на экран `to`.
    pub(super) fn show(&self, g: &Gfx, to: &wgpu::TextureView) {
        let mut enc = g.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("растяжение"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: to,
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
            let p = self.place;
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_scissor_rect(p.x, p.y, p.w, p.h);
            pass.draw(0..3, 0..1);
        }
        g.queue.submit([enc.finish()]);
    }
}

impl Gfx {
    /// Кадр игры — размером `canvas` и растянут на окно; `None` — точка в точку по окну.
    pub(crate) fn set_canvas(&mut self, canvas: Option<(u32, u32)>) {
        if self.canvas != canvas {
            self.canvas = canvas;
            self.fit();
        }
    }

    /// Размер кадра — по окну и выбранному разрешению.
    pub(super) fn fit(&mut self) {
        let size = self.canvas.unwrap_or(self.outer);
        if size != (self.config.width, self.config.height) {
            self.layer = Default::default();
            (self.config.width, self.config.height) = size;
            Self::send_size(&self.queue, &self.screen_buf, &self.config);
        }
        self.stretch = None;
        self.expose();
        self.configure();
    }

    /// Где кадр в окне, если он растянут.
    pub(crate) fn stretched(&self) -> Option<Place> {
        self.canvas
            .filter(|&c| c != self.outer)
            .map(|c| Place::new(c, self.outer))
    }

    /// Точка окна (мышь) — точкой кадра игры.
    pub(crate) fn window_to_frame(&self, x: f64, y: f64) -> (f64, f64) {
        self.stretched().map_or((x, y), |p| p.inside(x, y))
    }

    /// Точка кадра игры — точкой окна.
    pub(crate) fn frame_to_window(&self, x: f64, y: f64) -> (f64, f64) {
        self.stretched().map_or((x, y), |p| p.outside(x, y))
    }

    /// Во сколько раз растянут кадр: системный курсор растёт вместе с ним.
    pub(crate) fn stretch_scale(&self) -> f32 {
        self.stretched()
            .map_or(1., |p| p.h as f32 / p.canvas.1.max(1) as f32)
    }

    /// Кадр в окне, когда по краям полосы: мышь за него не выпускают.
    pub(crate) fn framed(&self) -> Option<(u32, u32, u32, u32)> {
        self.stretched().and_then(|p| p.framed())
    }

    /// Мышь в окне, точки кадра: после `CursorLeft` winit о ней молчит.
    #[cfg(windows)]
    pub(crate) fn pointer(&self) -> Option<(f32, f32)> {
        let (x, y) = crate::game::outside_pointer(self.window.as_deref()?)?;
        let (x, y) = self.window_to_frame(f64::from(x), f64::from(y));
        Some((x as f32, y as f32))
    }
}
