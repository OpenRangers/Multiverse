//! Рендер: 2D-спрайты на wgpu.
//!
//! Каждый объект кадра — экземпляр квадрата (центр, полуразмеры в пикселях, поворот, цвет, доп. параметры) с одной
//! текстурой. Фрагментные шейдеры: штрих (`fs_dash`), картинка (`fs_sprite`), кольцо (`fs_ring` — орбиты, выделение), шар планеты
//! (`fs_planet` — развёртка карты поверхности на сферу с освещением от звезды).
//!
//! Отдельный конвейер — сетка треугольников с цветом вершин (`Pipe::Mesh`, заливка арены аркады): вершины кадра
//! кладутся [`Gfx::set_mesh`], рисунок [`Draw::mesh`] рисует их участок на своём месте в списке рисунков.

use bytemuck::{Pod, Zeroable};
use mv_media::Rgba;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use winit::window::Window;

mod adapter;
mod atlas;
mod cold;
mod layer;
mod stretch;
pub(crate) use adapter::{DRIVER, Driver, prepare, searching};
mod gamma;
mod software;

const SHADER: &str = r#"
struct Screen { size: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> screen: Screen;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct Inst {
  @location(0) center: vec2<f32>,
  @location(1) half: vec2<f32>,
  @location(2) rot: f32,
  @location(3) color: vec4<f32>,
  @location(4) extra: vec4<f32>,
  @location(5) uvr: vec4<f32>,
  @location(6) region: vec4<f32>,
};

struct VOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) uv: vec2<f32>,
  @location(1) color: vec4<f32>,
  @location(2) extra: vec4<f32>,
  @location(3) local: vec2<f32>,
  @location(4) @interpolate(flat) region: vec4<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, i: Inst) -> VOut {
  var corners = array<vec2<f32>, 4>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0));
  let c = corners[vi];
  let p = c * i.half;
  let cs = cos(i.rot);
  let sn = sin(i.rot);
  let r = vec2<f32>(p.x * cs - p.y * sn, p.x * sn + p.y * cs) + i.center;
  var o: VOut;
  o.pos = vec4<f32>(r.x / screen.size.x * 2.0 - 1.0, 1.0 - r.y / screen.size.y * 2.0, 0.0, 1.0);
  o.uv = mix(i.uvr.xy, i.uvr.zw, c * 0.5 + vec2<f32>(0.5, 0.5));
  o.color = i.color;
  o.extra = i.extra;
  o.local = c;
  o.region=i.region;
  return o;
}

// Полоса B,C,A,D даёт ту же диагональ AC, что и тест попадания.
// Целые центры пикселей D3D9 в wgpu находятся на (0.5, 0.5).
@vertex
fn vs_ship(@builtin(vertex_index) vi: u32, i: Inst) -> VOut {
  var corners = array<vec2<f32>, 4>(i.half, i.extra.xy, i.center, i.extra.zw);
  var uv = array<vec2<f32>, 4>(i.uvr.zy, i.uvr.zw, i.uvr.xy, i.uvr.xw);
  let r = corners[vi] + vec2<f32>(0.5, 0.5);
  var o: VOut;
  o.pos = vec4<f32>(r.x / screen.size.x * 2.0 - 1.0, 1.0 - r.y / screen.size.y * 2.0, 0.0, 1.0);
  o.uv = uv[vi];
  o.color = i.color;
  o.extra = vec4<f32>(0.0);
  o.local = vec2<f32>(0.0);
  o.region=i.region;
  return o;
}

fn atlas_uv(uv:vec2<f32>,region:vec4<f32>)->vec2<f32> {
  if region.z == 1.0 && region.w==1.0 && region.x==0.0 && region.y==0.0 {return uv;}
  return region.xy+vec2<f32>(select(fract(uv.x),uv.x,uv.x >= -0.00001 && uv.x <= 1.00001),clamp(uv.y,0.0,1.0))*region.zw;
}

@fragment
fn fs_sprite(v: VOut) -> @location(0) vec4<f32> {
  return textureSampleLevel(tex, samp, atlas_uv(v.uv,v.region), 0.0) * v.color;
}

@fragment
fn fs_dash(v: VOut) -> @location(0) vec4<f32> {
  // Покрытие пикселя поперёк линии толщиной 1 и у её концов.
  let end = clamp((1.0 - abs(v.local.x)) * v.extra.x, 0.0, 1.0);
  return vec4<f32>(v.color.rgb, v.color.a * end * (1.0 - abs(v.local.y)));
}

// combat_view §6. Расстояние в единицах системы, независимо от масштаба.
@fragment
fn fs_wave(v: VOut) -> @location(0) vec4<f32> {
  let r = v.extra.x;
  let d = round(length(v.local) * r);
  if d > r || d < r - 100.0 { return vec4<f32>(0.0); }
  let t = d - max(0.0, r - 10.0);
  var a = v.color.a * 255.0;
  if t > 0.0 {
    a -= 10.0 * t * t;
  } else if t > -10.0 {
    a += 10.0 * t;
  } else {
    a += (t + 10.0) * 3.0 - 100.0;
  }
  let p = clamp(a / 255.0, 0.0, 1.0);
  return vec4<f32>(mix(v.color.rgb, v.extra.yzw, p * p), p);
}

@fragment
fn fs_ring(v: VOut) -> @location(0) vec4<f32> {
  let r = length(v.local);
  let t = max(v.extra.x, 0.0001);
  // У маски области действия заливка равномерна снаружи круга.
  if v.extra.y > 0.0 {
    return vec4<f32>(v.color.rgb, v.color.a * step(1.0 - t, r));
  }
  let d = abs(r - (1.0 - t));
  let a = clamp(1.0 - d / t, 0.0, 1.0);
  return vec4<f32>(v.color.rgb, v.color.a * a);
}

struct MOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) color: vec4<f32>,
};

@vertex
fn vs_mesh(@location(0) p: vec2<f32>, @location(1) color: vec4<f32>) -> MOut {
  var o: MOut;
  o.pos = vec4<f32>(p.x / screen.size.x * 2.0 - 1.0, 1.0 - p.y / screen.size.y * 2.0, 0.0, 1.0);
  o.color = color;
  return o;
}

@fragment
fn fs_mesh(v: MOut) -> @location(0) vec4<f32> {
  return v.color;
}

@fragment
fn fs_planet(v: VOut) -> @location(0) vec4<f32> {
  let p = v.local;
  let rr = dot(p, p);
  if (rr > 1.0) {
    discard;
  }
  let z = sqrt(1.0 - rr);
  let n = vec3<f32>(p.x, p.y, z);
  let lon = atan2(n.x, n.z) + v.extra.x;
  let lat = asin(clamp(n.y, -1.0, 1.0));
  let uv = vec2<f32>(fract(lon / 6.2831853 + 0.5), lat / 3.14159265 + 0.5);
  let c = textureSampleLevel(tex, samp, atlas_uv(uv,v.region), 0.0);
  let l = normalize(vec3<f32>(v.extra.y, v.extra.z, 0.45));
  let d = max(dot(n, l), 0.0) * 0.9 + 0.08;
  let edge = clamp((1.0 - sqrt(rr)) * 40.0, 0.0, 1.0);
  return vec4<f32>(c.rgb * d, edge) * v.color;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Pod, Zeroable)]
pub struct Inst {
    pub center: [f32; 2],
    pub half: [f32; 2],
    pub rot: f32,
    pub color: [f32; 4],
    pub extra: [f32; 4],
    /// Участок текстуры: `u0, v0, u1, v1` (весь — `0, 0, 1, 1`).
    pub uv: [f32; 4],
}

impl Inst {
    /// Один четырёхугольник для экрана и точечного теста.
    /// extra — опора в кадре и положение корабля. Центр нечётного холста
    /// полуцелый, а его левый верхний угол всегда целый.
    pub(crate) fn ship_corners(&self) -> [[f32; 2]; 4] {
        let [px, py, sx, sy] = self.extra;
        let (l, r, t, b) = (
            -px,
            2. * self.half[0] - px - 1.,
            -py,
            2. * self.half[1] - py - 1.,
        );
        let side = (2. * l.abs().max(r.abs()).hypot(t.abs().max(b.abs())) + 2.).floor();
        let origin = [
            sx.trunc() - (side * 0.5).floor(),
            sy.trunc() - (side * 0.5).floor(),
        ];
        let index = (f64::from(self.rot) * 256. / std::f64::consts::TAU)
            .round()
            .rem_euclid(256.);
        #[allow(clippy::approx_constant)]
        let angle = index / 256. * 360. * 3.1415926 / 180.;
        let (sn, cs) = angle.sin_cos();
        [(l, t), (r, t), (r, b), (l, b)].map(|(x, y)| {
            let (x, y) = (f64::from(x), f64::from(y));
            [
                origin[0] + (x * cs - y * sn).trunc() as f32 + side * 0.5,
                origin[1] + (x * sn + y * cs).trunc() as f32 + side * 0.5,
            ]
        })
    }

    /// Упаковка перед отправкой в vs_ship. В программном режиме остаётся обычный спрайт.
    fn ship_vertices(self) -> Self {
        let [a, b, c, d] = self.ship_corners();
        Self {
            center: a,
            half: b,
            extra: [c[0], c[1], d[0], d[1]],
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pipe {
    Sprite,
    Ring,
    Planet,
    /// Участок сетки треугольников кадра ([`Gfx::set_mesh`]): первая вершина и число — в `inst.extra[0..2]`.
    Mesh,
    /// Корабль с отдельно усечёнными координатами четырёх углов.
    Ship,
    /// Сглаженный штрих круга действия.
    Dash,
    /// Кольцо волны «Бертора». Радиус и второй цвет идут в extra.
    Wave,
}

/// Вершина сетки: точка экрана в пикселях и цвет RGBA 0…1.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable, PartialEq)]
pub struct Vert {
    pub pos: [f32; 2],
    pub color: [f32; 4],
}

pub type TexId = usize;

thread_local! {
    /// Текстуры, которые уже не нужны, но ещё могут стоять в собираемом кадре: их освобождает конец показа
    /// ([`Gfx::render`]).
    static GONE: std::cell::RefCell<Vec<TexId>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Освободить текстуру после ближайшего показа.
pub fn free_later(t: TexId) {
    GONE.with_borrow_mut(|v| v.push(t));
}

/// Текстура, которая живёт вместе с хозяином: ролик закрыт — его кадр памяти не занимает.
#[derive(Default)]
pub struct OwnTex(pub Option<TexId>);

impl Drop for OwnTex {
    fn drop(&mut self) {
        self.0.take().into_iter().for_each(free_later);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draw {
    pub tex: TexId,
    pub pipe: Pipe,
    pub inst: Inst,
}

impl Draw {
    // Сетка хранит углы отдельно. Для корабля обычный center не является
    // центром четырёхугольника, берём границы после усечения из vs_ship.
    fn on_screen(&self, (w, h): (f32, f32)) -> bool {
        let i = &self.inst;
        if self.pipe == Pipe::Mesh {
            return true;
        }
        if self.pipe == Pipe::Ship {
            let c = i.ship_corners();
            return !(c.iter().all(|p| p[0] < -1.)
                || c.iter().all(|p| p[0] > w)
                || c.iter().all(|p| p[1] < -1.)
                || c.iter().all(|p| p[1] > h));
        }
        let [x, y] = i.center;
        let [mut dx, mut dy] = i.half.map(f32::abs);
        if i.rot != 0. {
            dx += dy;
            dy = dx;
        }
        !(x + dx < -1. || x - dx > w + 1. || y + dy < -1. || y - dy > h + 1.)
    }
    /// Участок сетки кадра: вершины `first..first + count` (треугольниками по три).
    pub fn mesh(first: u32, count: u32) -> Draw {
        Draw {
            tex: 0,
            pipe: Pipe::Mesh,
            inst: Inst {
                center: [0.0; 2],
                half: [0.0; 2],
                rot: 0.0,
                color: [0.0; 4],
                extra: [first as f32, count as f32, 0.0, 0.0],
                uv: [0.0; 4],
            },
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuInst {
    inst: Inst,
    region: [f32; 4],
}

// Даже при равенстве чисел у -0 и +0 разные биты. После укорочения
// списка оставшийся в буфере хвост можно использовать при следующем росте.
fn changed_instances(old: &[GpuInst], new: &[GpuInst]) -> std::ops::Range<usize> {
    let same = |(a, b): (&GpuInst, &GpuInst)| bytemuck::bytes_of(a) == bytemuck::bytes_of(b);
    let first = old.iter().zip(new).take_while(|&pair| same(pair)).count();
    let mut end = new.len();
    if end <= old.len() {
        while end > first && same((&old[end - 1], &new[end - 1])) {
            end -= 1;
        }
    }
    first..end
}

struct Tex {
    pixels: Arc<Vec<u8>>,
    /// Давно не показанная картинка сжата ([`cold`]).
    cold: cold::Cold,
    /// Когда показана в последний раз ([`Gfx::mark`]).
    used: std::time::Instant,
    w: u32,
    h: u32,
    dirty: bool,
    patch: Option<atlas::Rect>,
    opaque: Option<bool>,
    reduce: bool,
    tiles: Vec<atlas::Tile>,
    slot: Option<atlas::Slot>,
}

impl Tex {
    fn new(im: &Rgba) -> Self {
        Self {
            pixels: Arc::new(im.px.clone()),
            cold: cold::Cold::No,
            used: std::time::Instant::now(),
            w: im.w,
            h: im.h,
            dirty: true,
            patch: None,
            opaque: None,
            reduce: false,
            tiles: Vec::new(),
            slot: None,
        }
    }
}

pub struct Gfx {
    /// Окно и его поверхность; без окна (`headless`) кадры идут только в картинку.
    pub window: Option<Arc<Window>>,
    surface: Option<wgpu::Surface<'static>>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// Размер здесь — кадр игры; поверхность окна — [`Gfx::outer`].
    config: wgpu::SurfaceConfiguration,
    /// Размер окна (поверхности).
    outer: (u32, u32),
    /// Выбранное разрешение, когда кадр растягивается на окно ([`stretch`]).
    canvas: Option<(u32, u32)>,
    stretch: Option<stretch::Stretch>,
    screen_buf: wgpu::Buffer,
    screen_bind: wgpu::BindGroup,
    gamma: Option<gamma::Gamma>,
    pub shot_pending: bool,
    /// Снять следующий кадр в [`Self::grabbed`].
    pub grab_pending: bool,
    pub grabbed: Option<Rgba>,
    pub present_period: std::time::Duration,
    last_present: Option<std::time::Instant>,
    /// Окно не дало кадра, строка в журнале уже есть.
    refused: bool,
    presented: Vec<Draw>,
    invalid: bool,
    video_mode: ([i32; 2], bool),
    tex_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipes: [wgpu::RenderPipeline; 7],
    /// Текстуры по номеру; `None` — освобождена ([`Gfx::free`], [`Gfx::free_scope`]): номер не переиспользуется,
    /// рисунок с ним пропускается.
    texes: Vec<Option<Tex>>,
    atlas: atlas::Atlas,
    cooler: cold::Cooler,
    /// Видеокарта потеряна (сброс или обновление драйвера): кадров нет, пока [`Gfx::revive`] не откроет её заново.
    lost: Arc<AtomicBool>,
    /// Сколько раз открывали заново и когда в последний.
    revived: (u32, Option<std::time::Instant>),
    /// Хозяин каждой текстуры: 0 — постоянные (белая точка, курсор), дальше — экран окна (меню, партия, аркада).
    tex_scope: Vec<u32>,
    /// Хозяин новых текстур и номер следующего хозяина.
    scope: u32,
    next_scope: u32,
    inst_buf: wgpu::Buffer,
    inst_cap: usize,
    inst_shadow: Vec<GpuInst>,
    spare: std::collections::VecDeque<(wgpu::Buffer, Vec<GpuInst>)>,
    calls: usize,
    timing: Option<FrameTimes>,
    layer: layer::Layer,
    /// Сетка треугольников кадра (`Pipe::Mesh`).
    mesh_buf: wgpu::Buffer,
    mesh_cap: usize,
    mesh_len: usize,
    mesh_cpu: Vec<Vert>,
    /// Белая точка: прямоугольники и кольца.
    pub white: TexId,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum GpuLimits {
    #[default]
    Normal,
    Old,
}
pub(crate) static GPU_LIMITS: std::sync::OnceLock<GpuLimits> = std::sync::OnceLock::new();

impl GpuLimits {
    fn request(self, available: wgpu::Limits) -> wgpu::Limits {
        let mut l = wgpu::Limits::downlevel_webgl2_defaults()
            .using_resolution(available.clone())
            .using_alignment(available);
        if self == Self::Old {
            l.max_texture_dimension_1d = l.max_texture_dimension_1d.min(8192);
            l.max_texture_dimension_2d = l.max_texture_dimension_2d.min(8192);
            l.max_texture_dimension_3d = l.max_texture_dimension_3d.min(256);
            l.max_storage_buffers_per_shader_stage = 0;
            l.max_storage_textures_per_shader_stage = 0;
            l.max_storage_buffer_binding_size = 0;
            l.max_compute_invocations_per_workgroup = 0;
            l.max_compute_workgroups_per_dimension = 0;
            l.max_compute_workgroup_size_x = 0;
            l.max_compute_workgroup_size_y = 0;
            l.max_compute_workgroup_size_z = 0;
            l.max_compute_workgroup_storage_size = 0;
        }
        l
    }
    pub(super) fn current() -> Self {
        GPU_LIMITS.get().copied().unwrap_or_default()
    }
}

/// Видеокарта должна вместить и страницу атласа, и весь кадр окна или снимка.
fn check_frame((w, h): (u32, u32), limit: u32) -> anyhow::Result<()> {
    anyhow::ensure!(limit >= 2048, "размер текстуры меньше 2048");
    anyhow::ensure!(
        w.max(h) <= limit,
        "кадр {w}×{h} превышает предел текстуры {limit}"
    );
    Ok(())
}

fn open_device(
    adapter: &wgpu::Adapter,
    limits: GpuLimits,
) -> anyhow::Result<(wgpu::Device, wgpu::Queue)> {
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("mv"),
        required_features: wgpu::Features::empty(),
        required_limits: limits.request(adapter.limits()),
        memory_hints: wgpu::MemoryHints::default(),
        trace: wgpu::Trace::Off,
    }))?;
    // Ошибка видеокарты — в журнал, а не падение всей программы. Первые 20 — полностью, дальше — молча.
    device.on_uncaptured_error(Box::new(|e| {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if n < 20 {
            eprintln!("ошибка видеокарты ({}): {e}", n + 1);
        }
    }));
    Ok((device, queue))
}

#[derive(Default)]
struct FrameTimes {
    atlas: std::time::Duration,
    vertices: std::time::Duration,
    encode: std::time::Duration,
    submit: std::time::Duration,
    same: usize,
    prefix: usize,
    visible: usize,
    uploads: std::collections::HashMap<(u32, u32), usize>,
    last: Vec<Draw>,
    layout: std::time::Duration,
    labels: std::time::Duration,
    stages: [std::time::Duration; 6],
}

impl Gfx {
    pub fn headless(w: u32, h: u32) -> anyhow::Result<Self> {
        Self::offscreen(
            w,
            h,
            DRIVER.get().copied().unwrap_or_default(),
            GpuLimits::current(),
        )
    }

    fn offscreen(w: u32, h: u32, driver: Driver, limits: GpuLimits) -> anyhow::Result<Self> {
        let adapter::Opened { device, queue, .. } =
            adapter::select(None, (w, h), driver, limits, true)?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Rgba8Unorm,
            width: w.max(1),
            height: h.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        Self::build(device, queue, config, None, None)
    }

    pub fn new(window: Arc<Window>) -> anyhow::Result<Self> {
        Self::windowed(window, true)
    }

    /// `soft` — можно и без видеокарты, расчётом процессора.
    fn windowed(window: Arc<Window>, soft: bool) -> anyhow::Result<Self> {
        let size = window.inner_size();
        let adapter::Opened {
            device,
            queue,
            adapter,
            surface,
        } = adapter::open(Some(&window), (size.width, size.height), soft)?;
        let surface = surface.expect("передано окно");
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
            .expect("формат проверен");
        crate::screens::settings::adapter_samples(&adapter, format);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            // Один кадр в очереди: отклик на мышь (подсветка кнопок) — на кадр раньше.
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &config);
        Self::build(device, queue, config, Some(window), Some(surface))
    }

    fn build(
        device: wgpu::Device,
        queue: wgpu::Queue,
        config: wgpu::SurfaceConfiguration,
        window: Option<Arc<Window>>,
        surface: Option<wgpu::Surface<'static>>,
    ) -> anyhow::Result<Self> {
        let format = config.format;
        let lost = Arc::new(AtomicBool::new(false));
        let flag = lost.clone();
        device.set_device_lost_callback(move |why, text| {
            if why != wgpu::DeviceLostReason::Destroyed {
                eprintln!("видеокарта потеряна: {text}");
            }
            flag.store(true, Ordering::Relaxed);
        });
        let screen_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screen"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self::send_size(&queue, &screen_buf, &config);
        let screen_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("screen"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let screen_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("screen"),
            layout: &screen_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: screen_buf.as_entire_binding(),
            }],
        });
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tex"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("lin"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mv"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mv"),
            bind_group_layouts: &[&screen_layout, &tex_layout],
            push_constant_ranges: &[],
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6=> Float32x4];
        let mk = |vs: &str, fs: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<GpuInst>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attrs,
                    }],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let mesh_attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4];
        let mesh_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fs_mesh"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_mesh"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vert>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &mesh_attrs,
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_mesh"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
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
        let pipes = [
            mk("vs", "fs_sprite"),
            mk("vs", "fs_ring"),
            mk("vs", "fs_planet"),
            mesh_pipe,
            mk("vs_ship", "fs_sprite"),
            mk("vs", "fs_dash"),
            mk("vs", "fs_wave"),
        ];
        let mesh_cap = 3;
        let mesh_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh"),
            size: (mesh_cap * std::mem::size_of::<Vert>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let inst_cap = 4096;
        let inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("inst"),
            size: (inst_cap * std::mem::size_of::<GpuInst>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut g = Self {
            window,
            surface,
            device,
            queue,
            outer: (config.width, config.height),
            canvas: None,
            stretch: None,
            config,
            screen_buf,
            screen_bind,
            gamma: None,
            shot_pending: false,
            grab_pending: false,
            grabbed: None,
            present_period: std::time::Duration::ZERO,
            last_present: None,
            refused: false,
            presented: Vec::new(),
            invalid: true,
            video_mode: ([50; 2], true),
            tex_layout,
            sampler,
            pipes,
            texes: Vec::new(),
            atlas: Default::default(),
            cooler: Default::default(),
            lost,
            revived: (0, None),
            tex_scope: Vec::new(),
            scope: 0,
            next_scope: 2,
            inst_buf,
            inst_cap,
            inst_shadow: Vec::new(),
            spare: Default::default(),
            calls: 0,
            timing: None,
            layer: Default::default(),
            mesh_buf,
            mesh_cap,
            mesh_len: 0,
            mesh_cpu: Vec::new(),
            white: 0,
        };
        g.white = g.upload(&Rgba {
            w: 1,
            h: 1,
            px: vec![255; 4],
        });
        // Первый экран окна — хозяин 1 (следующие — `new_scope`).
        g.scope = 1;
        Ok(g)
    }

    /// Видеокарта потеряна: открыть её заново на том же окне и вернуть картинки под прежними
    /// номерами — пиксели есть в памяти. Попытка — раз в секунду; первые десять ждут настоящую видеокарту: драйвер ещё
    /// ставится. Игра и сеть тем временем идут. `true` — рисовать снова можно.
    fn revive(&mut self) -> bool {
        const EVERY: std::time::Duration = std::time::Duration::from_secs(1);
        let (tries, last) = self.revived;
        if last.is_some_and(|t| t.elapsed() < EVERY) {
            return false;
        }
        self.revived = (tries + 1, Some(std::time::Instant::now()));
        // Новая поверхность окна открывается, только когда закрыта прежняя.
        self.surface = None;
        let opened =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &self.window {
                Some(w) => Self::windowed(w.clone(), tries >= 10),
                None => Self::headless(self.config.width, self.config.height),
            }));
        let mut g = match opened {
            Ok(Ok(g)) => g,
            Ok(Err(e)) => {
                if tries % 10 == 0 {
                    eprintln!("видеокарта пока не открылась: {e:#}");
                }
                return false;
            }
            Err(_) => return false,
        };
        if g.minimized() && g.check_size(self.outer).is_err() {
            return false;
        }
        g.texes = std::mem::take(&mut self.texes);
        for t in g.texes.iter_mut().flatten() {
            (t.slot, t.patch, t.dirty) = (None, None, true);
            t.tiles.clear();
        }
        g.atlas.separate = self.atlas.separate;
        g.cooler = std::mem::take(&mut self.cooler);
        g.tex_scope = std::mem::take(&mut self.tex_scope);
        (g.scope, g.next_scope, g.white) = (self.scope, self.next_scope, self.white);
        (g.shot_pending, g.grab_pending) = (self.shot_pending, self.grab_pending);
        g.grabbed = self.grabbed.take();
        (g.present_period, g.last_present) = (self.present_period, self.last_present);
        g.config.present_mode = self.config.present_mode;
        g.config.desired_maximum_frame_latency = self.config.desired_maximum_frame_latency;
        if g.minimized() {
            g.outer = self.outer;
        }
        g.canvas = self.canvas;
        g.fit();
        g.set_mesh(&std::mem::take(&mut self.mesh_cpu));
        *self = g;
        eprintln!("видеокарта открыта заново, попытка {}", tries + 1);
        true
    }

    /// Вызов wgpu, который при потере видеокарты паникует (`present`, `configure`, `poll`): паника — та же потеря.
    fn guarded<T>(&self, f: impl FnOnce() -> T) -> Option<T> {
        if self.lost.load(Ordering::Relaxed) {
            return None;
        }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        if r.is_err() {
            self.lost.store(true, Ordering::Relaxed);
        }
        r.ok()
    }

    /// Поверхность окна — по нынешним настройкам.
    fn configure(&self) {
        if let Some(s) = &self.surface {
            let config = wgpu::SurfaceConfiguration {
                width: self.outer.0,
                height: self.outer.1,
                ..self.config.clone()
            };
            self.guarded(|| s.configure(&self.device, &config));
        }
    }

    fn poll(&self) {
        self.guarded(|| {
            let _ = self.device.poll(wgpu::PollType::Poll);
        });
    }

    /// Кадр игры, в нём считают все экраны; окно может быть больше ([`Gfx::stretched`]).
    pub fn size(&self) -> (f32, f32) {
        (self.config.width as f32, self.config.height as f32)
    }

    pub fn sync_video(&mut self, vsync: bool, triple: bool) {
        let mode = if vsync {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        let latency = if triple { 2 } else { 1 };
        if (
            self.config.present_mode,
            self.config.desired_maximum_frame_latency,
        ) != (mode, latency)
        {
            self.invalid = true;
            self.layer.invalidate();
            self.config.present_mode = mode;
            self.config.desired_maximum_frame_latency = latency;
            self.configure();
        }
    }

    fn send_size(queue: &wgpu::Queue, buf: &wgpu::Buffer, config: &wgpu::SurfaceConfiguration) {
        let size = [config.width as f32, config.height as f32, 0., 0.];
        queue.write_buffer(buf, 0, bytemuck::bytes_of(&size));
    }

    fn minimized(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|w| w.is_minimized() == Some(true))
    }

    pub(crate) fn check_size(&self, size: (u32, u32)) -> anyhow::Result<()> {
        check_frame(size, self.device.limits().max_texture_dimension_2d)
    }

    fn needs_resize(current: (u32, u32), size: (u32, u32), minimized: bool) -> bool {
        !minimized && size.0 != 0 && size.1 != 0 && size != current
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        // Windows сообщает ненулевой размер свёрнутого окна. Сохраняем размер
        // кадра и раскладку. При возврате в тот же размер нужен только новый кадр.
        self.expose();
        if !Self::needs_resize(self.outer, (w, h), self.minimized()) {
            return;
        }
        if let Err(e) = self.check_size((w, h)) {
            eprintln!("размер окна оставлен прежним: {e}");
            if let Some(window) = &self.window {
                let _ = window
                    .request_inner_size(winit::dpi::PhysicalSize::new(self.outer.0, self.outer.1));
            }
            return;
        }
        self.outer = (w, h);
        self.fit();
    }

    pub fn tex_size(&self, t: TexId) -> (f32, f32) {
        match self.texes.get(t) {
            Some(Some(t)) => (t.w as f32, t.h as f32),
            _ => (1.0, 1.0),
        }
    }

    /// Новый хозяин текстур (экран окна): его текстуры уходят разом [`Gfx::free_scope`].
    pub fn new_scope(&mut self) -> u32 {
        self.next_scope += 1;
        self.next_scope - 1
    }

    /// Хозяин новых текстур; возвращает прежнего.
    pub fn set_scope(&mut self, s: u32) -> u32 {
        std::mem::replace(&mut self.scope, s)
    }

    /// Освободить все текстуры хозяина `s` (не постоянные): (текстур, байт).
    pub fn free_scope(&mut self, s: u32) -> (usize, u64) {
        if s == 0 {
            return (0, 0);
        }
        self.invalid = true;
        self.layer.invalidate();
        let mut n = (0, 0);
        for (t, sc) in self.texes.iter_mut().zip(&self.tex_scope) {
            if *sc == s
                && let Some(x) = t.take()
            {
                self.atlas.release(x.slot);
                self.atlas.clear_tiles(x.tiles);
                n.0 += 1;
                n.1 += u64::from(x.w) * u64::from(x.h) * 4;
            }
        }
        n
    }

    /// Освободить текстуру (кэш надписей); белую точку — нет.
    pub fn free(&mut self, t: TexId) {
        self.invalid = true;
        self.layer.invalidate();
        if t != self.white
            && let Some(x) = self.texes.get_mut(t)
            && let Some(t) = x.take()
        {
            self.atlas.release(t.slot);
            self.atlas.clear_tiles(t.tiles);
        }
    }

    /// Пик памяти самих текстур в видеокарте, включая свободные места на страницах.
    pub fn atlas_peak(&self) -> u64 {
        self.atlas.peak
    }
    /// Живых текстур и их байт до укладки.
    pub fn live(&self) -> (usize, u64) {
        self.texes.iter().flatten().fold((0, 0), |a, t| {
            (a.0 + 1, a.1 + u64::from(t.w) * u64::from(t.h) * 4)
        })
    }

    pub fn upload(&mut self, im: &Rgba) -> TexId {
        let t = Tex::new(im);
        self.texes.push(Some(t));
        self.tex_scope.push(self.scope);
        self.texes.len() - 1
    }

    /// Декодер отдаёт свой буфер. При вытеснении достаточно этой единственной
    /// копии. У шрифтов и кнопок сохраняем исходное разрешение.
    pub(crate) fn picture(&mut self, prev: Option<TexId>, im: Rgba, large: bool) -> TexId {
        let reduce =
            large && im.w.max(im.h) >= 512 && crate::screens::settings::live().small_textures;
        let id = self.video_frame(prev, im);
        if let Some(t) = self.texes[id].as_mut() {
            if t.reduce != reduce {
                self.atlas.release(t.slot.take());
            }
            t.reduce = reduce;
        }
        id
    }

    fn make_page(&self, w: u32, h: u32) -> Option<(wgpu::Texture, wgpu::BindGroup)> {
        self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        // При нехватке памяти texture непригодна даже для создания view.
        if pollster::block_on(self.device.pop_error_scope()).is_some() {
            return None;
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.tex_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Some((texture, bind))
    }

    /// Принять буфер декодера целиком. Читаем его до замены следующим кадром.
    pub(crate) fn video_frame(&mut self, prev: Option<TexId>, im: Rgba) -> TexId {
        self.invalid = true;
        self.layer.invalidate();
        let mut tex = Tex {
            opaque: None,
            reduce: false,
            tiles: Vec::new(),
            pixels: Arc::new(im.px),
            cold: cold::Cold::No,
            used: std::time::Instant::now(),
            w: im.w,
            h: im.h,
            slot: None,
            dirty: true,
            patch: None,
        };
        if let Some(id) = prev
            && let Some(place) = self.texes.get_mut(id)
        {
            if let Some(old) = place.take() {
                self.atlas.clear_tiles(old.tiles);
                if (old.w, old.h) == (im.w, im.h) {
                    tex.slot = old.slot;
                    tex.reduce = old.reduce;
                } else {
                    self.atlas.release(old.slot);
                }
            }
            *place = Some(tex);
            id
        } else {
            self.texes.push(Some(tex));
            self.tex_scope.push(self.scope);
            self.texes.len() - 1
        }
    }

    /// Заменить содержимое текстуры картинкой (планета при повороте, кадр видео). Другой размер или освобождена —
    /// новая текстура на том же номере (раньше — новый номер, а прежняя текстура оставалась в памяти навсегда).
    pub fn update(&mut self, t: TexId, im: &Rgba) -> TexId {
        if t >= self.texes.len() {
            return self.upload(im);
        }
        if let Some(tex) = &mut self.texes[t]
            && (tex.w, tex.h) == (im.w, im.h)
        {
            tex.wake();
            if *tex.pixels != im.px {
                self.invalid = true;
                self.layer.invalidate();
                // При нескольких заменах до показа нужна полная запись.
                tex.patch =
                    if !tex.dirty && tex.slot.is_some() && !tex.reduce && tex.w * tex.h > 4096 {
                        atlas::change(tex, &im.px)
                    } else {
                        None
                    };
                match Arc::get_mut(&mut tex.pixels) {
                    Some(px) => px.clone_from(&im.px),
                    None => tex.pixels = Arc::new(im.px.clone()),
                }
                tex.dirty = true;
                tex.opaque = None;
                self.atlas.clear_tiles(std::mem::take(&mut tex.tiles));
            }
        } else {
            if let Some(x) = self.texes[t].take() {
                self.atlas.release(x.slot);
                self.atlas.clear_tiles(x.tiles);
            }
            self.invalid = true;
            self.layer.invalidate();
            self.texes[t] = Some(Tex::new(im));
        }
        t
    }

    /// Сетка треугольников следующих кадров (`Pipe::Mesh`): заменяет прежнюю.
    pub fn set_mesh(&mut self, verts: &[Vert]) {
        if verts.len() > self.mesh_cap {
            self.mesh_cap = verts.len().next_power_of_two();
            self.mesh_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mesh"),
                size: (self.mesh_cap * std::mem::size_of::<Vert>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !verts.is_empty() {
            self.queue
                .write_buffer(&self.mesh_buf, 0, bytemuck::cast_slice(verts));
        }
        self.mesh_len = verts.len();
        self.mesh_cpu.clear();
        self.mesh_cpu.extend_from_slice(verts);
    }

    /// Снимок под окном (BGBuf). Формы передают прежнюю текстуру при повторном открытии.
    pub fn snapshot(
        &mut self,
        draws: &[Draw],
        cached: &mut Option<TexId>,
        gray: bool,
    ) -> Option<(TexId, (u32, u32))> {
        self.snapshot_with(draws, cached, |px| {
            if gray {
                gray_pixels(px);
            }
        })
    }

    /// Снимок под SelectFace с эффектами настроек: «Затенять задний план» —
    /// каждый канал `c div 2`, затем «в оттенках серого»; до отрисовки портретов и кнопок.
    pub fn shaded_snapshot(
        &mut self,
        draws: &[Draw],
        cached: &mut Option<TexId>,
        shade: bool,
        gray: bool,
    ) -> Option<(TexId, (u32, u32))> {
        self.snapshot_with(draws, cached, |px| {
            if shade {
                dim_pixels(px);
            }
            if gray {
                gray_pixels(px);
            }
        })
    }

    fn snapshot_with(
        &mut self,
        draws: &[Draw],
        cached: &mut Option<TexId>,
        filter: impl FnOnce(&mut [u8]),
    ) -> Option<(TexId, (u32, u32))> {
        let mut im = self.render_image(draws).ok()?;
        filter(&mut im.px);
        let t = match *cached {
            Some(t) => self.update(t, &im),
            None => self.upload(&im),
        };
        *cached = Some(t);
        Some((t, (im.w, im.h)))
    }

    /// Нарисовать кадр не на экран, а в картинку RGBA (снимок без захвата экрана).
    pub fn render_image(&mut self, draws: &[Draw]) -> anyhow::Result<Rgba> {
        self.image_with_gamma(draws, [50, 50])
    }

    fn image_with_gamma(&mut self, draws: &[Draw], settings: [i32; 2]) -> anyhow::Result<Rgba> {
        self.image_with_mode(
            draws,
            settings,
            crate::screens::settings::live().hardware_render,
        )
    }

    pub(crate) fn image_with_mode(
        &mut self,
        draws: &[Draw],
        settings: [i32; 2],
        hardware: bool,
    ) -> anyhow::Result<Rgba> {
        let (w, h) = (self.config.width, self.config.height);
        self.check_size((w, h))?;
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shot"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        self.draw_frame_mode(&view, draws, settings, hardware);
        self.read_rgba(&tex, w, h, true)
    }

    fn read_rgba(&self, tex: &wgpu::Texture, w: u32, h: u32, screen: bool) -> anyhow::Result<Rgba> {
        let row = (4 * w).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shot"),
            size: u64::from(row * h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let waited = self.guarded(|| self.device.poll(wgpu::PollType::Wait));
        anyhow::ensure!(waited.is_some_and(|r| r.is_ok()), "видеокарта не ответила");
        rx.try_recv()??;
        let data = slice.get_mapped_range();
        let bgra = screen
            && matches!(
                self.config.format,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
            );
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let line = &data[(y * row) as usize..(y * row + 4 * w) as usize];
            for p in line.chunks(4) {
                if bgra {
                    px.extend_from_slice(&[p[2], p[1], p[0], 255]);
                } else {
                    px.extend_from_slice(&[p[0], p[1], p[2], if screen { 255 } else { p[3] }]);
                }
            }
        }
        drop(data);
        buf.unmap();
        Ok(Rgba { w, h, px })
    }

    fn compare(&mut self, list: &[Draw]) -> anyhow::Result<()> {
        let draw = |g: &mut Self| g.image_with_mode(list, [50, 50], true);
        let main = draw(self)?;
        let gl_only = std::env::var("MV_FRAME_COMPARE").is_ok_and(|v| v == "gl");
        for driver in [Driver::Dx12, Driver::Gl] {
            if gl_only && driver != Driver::Gl {
                continue;
            }
            let mut other = Self::offscreen(
                self.config.width,
                self.config.height,
                driver,
                GpuLimits::Normal,
            )?;
            other.set_mesh(&self.mesh_cpu);
            other.texes.resize_with(self.texes.len(), || None);
            for d in list {
                if let Some(Some(t)) = self.texes.get_mut(d.tex)
                    && other.texes[d.tex].is_none()
                {
                    t.wake();
                    other.texes[d.tex] = Some(Tex {
                        w: t.w,
                        h: t.h,
                        pixels: t.pixels.clone(),
                        cold: cold::Cold::No,
                        used: t.used,
                        slot: None,
                        opaque: t.opaque,
                        reduce: t.reduce,
                        tiles: Vec::new(),
                        dirty: true,
                        patch: None,
                    });
                }
            }
            other.atlas.separate = true;
            let reference = draw(&mut other)?;
            let mut sum = 0u64;
            let mut diff = 0usize;
            let mut max = 0;
            let mut worst = (0, 0);
            let mut above = 0;
            for (index, (p, q)) in main
                .px
                .as_chunks::<4>()
                .0
                .iter()
                .zip(reference.px.as_chunks::<4>().0.iter())
                .enumerate()
            {
                let delta = [0, 1, 2].map(|k| p[k].abs_diff(q[k]));
                diff += usize::from(delta != [0; 3]);
                let d = *delta.iter().max().unwrap();
                if d > max {
                    max = d;
                    worst = (index as u32 % main.w, index as u32 / main.w);
                }
                above += usize::from(d > 2);
                sum += delta.into_iter().map(u64::from).sum::<u64>();
            }
            let mean = sum as f64 / (3. * f64::from(main.w) * f64::from(main.h));
            eprintln!(
                "сверка {driver:?} без атласа: RGB mean={mean:.8} max={max} pixels={diff} above2={above} worst={worst:?}"
            );
        }
        Ok(())
    }

    pub(crate) fn measure(&self) -> Option<std::time::Instant> {
        self.timing.as_ref().map(|_| std::time::Instant::now())
    }
    pub(crate) fn stage(&mut self, start: Option<std::time::Instant>, idx: usize) {
        if let (Some(t), Some(start)) = (&mut self.timing, start) {
            t.stages[idx] += start.elapsed();
        }
    }
    pub(crate) fn layout_time(&mut self, start: Option<std::time::Instant>, labels: bool) {
        if let (Some(t), Some(start)) = (&mut self.timing, start) {
            if labels {
                t.labels += start.elapsed();
            } else {
                t.layout += start.elapsed();
            }
        }
    }
    pub(crate) fn bench(&mut self, mut draw: impl FnMut(&mut Self) -> Vec<Draw>) {
        let Some(n) = std::env::var("MV_FRAME_BENCH")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|n| *n > 0)
        else {
            return;
        };
        let out = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bench"),
            size: wgpu::Extent3d {
                width: self.config.width,
                height: self.config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = out.create_view(&Default::default());
        let _ = self.device.poll(wgpu::PollType::Wait);
        let old = self.atlas.uploads;
        self.timing = std::env::var_os("MV_FRAME_PROFILE").map(|_| FrameTimes::default());
        let t = std::time::Instant::now();
        let mut lists = std::time::Duration::ZERO;
        let mut calls = 0usize;
        let mut sprites = 0usize;
        for _ in 0..n {
            let start = std::time::Instant::now();
            let frames = draw(self);
            lists += start.elapsed();
            self.draw_frame(&view, &frames, [50, 50]);
            sprites += frames.len();
            calls += self.calls;
        }
        let _ = self.device.poll(wgpu::PollType::Wait);
        let elapsed = t.elapsed().as_secs_f64();
        let count = f64::from(n);
        if let Some(t) = self.timing.take() {
            eprintln!(
                "details_us screen_system_hud_sky_planets_objects {:?}",
                t.stages.map(|d| d.as_micros() as f64 / count)
            );
            let mut counts = Vec::from_iter(t.uploads);
            counts.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
            eprintln!(
                "visible={:.1} uploads={:?}",
                t.visible as f64 / count,
                &counts[..counts.len().min(10)]
            );
            let us = |d: std::time::Duration| d.as_secs_f64() * 1e6 / count;
            eprintln!(
                "stages_us layout={:.2} labels={:.2} atlas={:.2} vertices={:.2} encode={:.2} submit={:.2} same={} prefix={:.1}",
                us(t.layout),
                us(t.labels),
                us(t.atlas),
                us(t.vertices),
                us(t.encode),
                us(t.submit),
                t.same,
                t.prefix as f64 / count
            );
        }
        eprintln!(
            "bench frames={n} fps={:.2} list_us={:.2} draws={:.2} sprites={:.2} peak={} uploads={} bytes={}",
            count / elapsed,
            lists.as_secs_f64() * 1e6 / count,
            calls as f64 / count,
            sprites as f64 / count,
            self.atlas.peak,
            self.atlas.uploads - old,
            self.live().1
        );
        if std::env::var_os("MV_FRAME_COMPARE").is_some() {
            let list = draw(self);
            if let Err(e) = self.compare(&list) {
                eprintln!("сверка: {e:#}");
            }
        }
    }

    pub(crate) fn next_present(&self) -> Option<std::time::Instant> {
        self.last_present.map(|t| t + self.present_period)
    }

    pub(crate) fn expose(&mut self) {
        self.invalid = true;
        self.layer.invalidate();
    }

    /// Кадр на экран. Без окна кадр не рисуется, но очередь сбрасывается: иначе записи текстур (планеты обновляются
    /// часто) копятся до снимка и выгружаются разом.
    pub fn render(&mut self, draws: &[Draw]) {
        self.show(draws);
        self.free_gone();
    }

    /// Кадр с ними уже показан — освободить отложенные текстуры ([`free_later`]).
    pub(crate) fn free_gone(&mut self) {
        for t in GONE.take() {
            self.free(t);
        }
    }

    fn show(&mut self, draws: &[Draw]) {
        if self.lost.load(Ordering::Relaxed) && !self.revive() {
            return;
        }
        self.mark(draws);
        self.cool();
        if std::mem::take(&mut self.shot_pending)
            && let Err(e) = self
                .render_image(draws)
                .and_then(|im| crate::screenshot::save(&im))
        {
            eprintln!("снимок: {e}");
        }
        if std::mem::take(&mut self.grab_pending) {
            match self.render_image(draws) {
                Ok(im) => self.grabbed = Some(im),
                Err(e) => eprintln!("кадр для отчёта об ошибке: {e}"),
            }
        }
        // Пока окно свёрнуто, продолжаем обрабатывать сеть и записи текстур,
        // но не запрашиваем кадр у поверхности и не пересоздаём её.
        let Some(surface) = self.surface.as_ref().filter(|_| !self.minimized()) else {
            self.queue.submit([]);
            self.poll();
            return;
        };
        // Повторная отрисовка до срока возможна по системному событию окна.
        if self
            .last_present
            .is_some_and(|t| t.elapsed() < self.present_period)
        {
            self.queue.submit([]);
            self.poll();
            return;
        }
        let gamma = if self
            .window
            .as_ref()
            .is_some_and(|w| w.fullscreen().is_some())
        {
            crate::screens::settings::live().gamma
        } else {
            [50, 50]
        };
        let mode = (gamma, crate::screens::settings::live().hardware_render);
        // Сетка меняет вершины без смены номеров. У текстур замены
        // помечены в update, у остального достаточно сравнить команды.
        if !self.invalid
            && self.video_mode == mode
            && self.presented == draws
            && !draws.iter().any(|d| d.pipe == Pipe::Mesh)
        {
            self.poll();
            return;
        }
        static TRACE: std::sync::LazyLock<bool> =
            std::sync::LazyLock::new(|| std::env::var_os("MV_PRESENT_TRACE").is_some());
        let t0 = TRACE.then(std::time::Instant::now);
        let frame = match self.guarded(|| surface.get_current_texture()) {
            Some(Ok(f)) => f,
            Some(Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost)) => {
                self.configure();
                return;
            }
            Some(Err(e)) => {
                // Кадра не дают: раньше экран молча застывал. Одна строка на беду.
                if !std::mem::replace(&mut self.refused, true) {
                    eprintln!("окно не даёт кадра: {e}");
                }
                return;
            }
            None => return,
        };
        self.refused = false;
        let t1 = t0.map(|t| t.elapsed().as_micros());
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.video_mode = mode;
        self.invalid = false;
        self.presented.clear();
        self.presented.extend_from_slice(draws);
        self.draw_screen(&view, draws, gamma);
        if let Some(w) = &self.window {
            w.pre_present_notify();
        }
        let t2 = std::time::Instant::now();
        let last = self.last_present.replace(t2);
        // Видеокарта могла пропасть на этом кадре: показ паникует, а без него паниковала бы уже его отмена.
        let shown = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| frame.present()));
        if shown.is_err() {
            self.lost.store(true, Ordering::Relaxed);
            return;
        }
        if crate::turn_bench::active() {
            crate::turn_bench::shown();
        }
        if let (Some(start), Some(wait), Some(prev)) = (t0, t1, last) {
            eprintln!(
                "present_us {} {} {} {}",
                start.duration_since(prev).as_micros(),
                wait,
                t2.duration_since(start).as_micros() - wait,
                t2.elapsed().as_micros()
            );
        }
    }

    /// Кадр игры — на поверхность окна: точка в точку или растянутым ([`stretch`]).
    fn draw_screen(&mut self, to: &wgpu::TextureView, draws: &[Draw], gamma: [i32; 2]) {
        let Some(place) = self.stretched() else {
            self.draw_frame(to, draws, gamma);
            return;
        };
        let s = self
            .stretch
            .take()
            .filter(|s| s.place == place)
            .unwrap_or_else(|| stretch::Stretch::new(self, place));
        self.draw_frame(&s.view, draws, gamma);
        s.show(self, to);
        self.stretch = Some(s);
    }

    /// До полностью непрозрачной подложки на весь экран не нужны
    /// ни вызовы отрисовки, ни загрузка картинок. Не гадаем по имени файла.
    fn visible_from(&mut self, draws: &[Draw]) -> usize {
        let (w, h) = self.size();
        draws
            .iter()
            .rposition(|d| {
                let i = d.inst;
                if d.pipe != Pipe::Sprite
                    || i.rot != 0.
                    || i.color[3] != 1.
                    || i.center[0] - i.half[0] > 0.
                    || i.center[1] - i.half[1] > 0.
                    || i.center[0] + i.half[0] < w
                    || i.center[1] + i.half[1] < h
                {
                    return false;
                }
                self.texes
                    .get_mut(d.tex)
                    .and_then(Option::as_mut)
                    .is_some_and(|t| {
                        if t.opaque.is_none() {
                            t.wake();
                        }
                        *t.opaque.get_or_insert_with(|| {
                            !t.pixels.is_empty()
                                && t.pixels.as_chunks::<4>().0.iter().all(|px| px[3] == 255)
                        })
                    })
            })
            .unwrap_or(0)
    }

    fn draw_into(&mut self, view: &wgpu::TextureView, draws: &[Draw]) {
        let draws = &draws[self.visible_from(draws)..];
        let size = self.size();
        let clipped;
        let draws = if let Some(first) = draws.iter().position(|d| !d.on_screen(size)) {
            let mut visible = Vec::with_capacity(draws.len());
            visible.extend_from_slice(&draws[..first]);
            visible.extend(draws[first + 1..].iter().filter(|d| d.on_screen(size)));
            clipped = visible;
            &clipped[..]
        } else {
            draws
        };
        if let Some(t) = &mut self.timing {
            t.visible += draws.len();
            t.same += usize::from(t.last == draws);
            t.prefix += t.last.iter().zip(draws).take_while(|(a, b)| a == b).count();
            t.last.clear();
            t.last.extend_from_slice(draws);
        }
        let mut layer = std::mem::take(&mut self.layer);
        let (n, image) = layer.split(self, draws);
        self.draw_sprites(view, &draws[n..], image);
        self.layer = layer;
    }

    fn draw_sprites(
        &mut self,
        view: &wgpu::TextureView,
        draws: &[Draw],
        image: Option<&layer::Image>,
    ) {
        let timer = self.measure();
        if draws.len() > self.inst_cap {
            self.inst_shadow.clear();
            self.spare.clear();
            self.inst_cap = draws.len().next_power_of_two();
            self.inst_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("inst"),
                size: (self.inst_cap * std::mem::size_of::<GpuInst>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        let slots = self.prepare(draws);
        if let (Some(t), Some(start)) = (&mut self.timing, timer) {
            t.atlas += start.elapsed();
        }
        let timer = self.measure();
        let insts: Vec<GpuInst> = draws
            .iter()
            .zip(&slots)
            .map(|(d, s)| GpuInst {
                inst: if d.pipe == Pipe::Ship {
                    d.inst.ship_vertices()
                } else {
                    d.inst
                },
                region: s.map_or([0.; 4], |s| s.uv),
            })
            .collect();
        // При движении нескольких значков не переписываем всю карту. Смена
        // страницы атласа меняет привязку, её координаты уже входят в GpuInst.
        let mut changed = changed_instances(&self.inst_shadow, &insts);
        // При массовой смене спрайтов даём видеокарте дочитать прежний буфер.
        // Для каждой копии сравниваем с её собственными экземплярами.
        if changed.len() > 64 {
            let (mut buf, mut shadow) = if self.spare.len() >= 2 {
                self.spare.pop_front().unwrap()
            } else {
                (
                    self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("inst next"),
                        size: (self.inst_cap * std::mem::size_of::<GpuInst>()) as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }),
                    Vec::new(),
                )
            };
            std::mem::swap(&mut self.inst_buf, &mut buf);
            std::mem::swap(&mut self.inst_shadow, &mut shadow);
            self.spare.push_back((buf, shadow));
            changed = changed_instances(&self.inst_shadow, &insts);
        }
        if !changed.is_empty() {
            let offset = changed.start * std::mem::size_of::<GpuInst>();
            self.queue.write_buffer(
                &self.inst_buf,
                offset as u64,
                bytemuck::cast_slice(&insts[changed]),
            );
            self.inst_shadow = insts;
        }
        if let (Some(t), Some(start)) = (&mut self.timing, timer) {
            t.vertices += start.elapsed();
        }
        let timer = self.measure();
        self.calls = 0;
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.004,
                            g: 0.004,
                            b: 0.01,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if let Some(image) = image {
                image.copy(&mut pass);
                self.calls += 1;
            }
            pass.set_bind_group(0, &self.screen_bind, &[]);
            pass.set_vertex_buffer(0, self.inst_buf.slice(..));
            // Подряд идущие рисунки с той же текстурой и тем же конвейером — одним вызовом (точки эффектов боя —
            // тысячи квадратов одной белой текстуры).
            let mut cur_pipe = None;
            let mut i = 0;
            while i < draws.len() {
                let d = &draws[i];
                // Участок сетки: свой конвейер и буфер вершин, затем снова экземпляры квадратов.
                if d.pipe == Pipe::Mesh {
                    let first = (d.inst.extra[0].max(0.0) as usize).min(self.mesh_len);
                    let end = (first + d.inst.extra[1].max(0.0) as usize).min(self.mesh_len);
                    if end > first {
                        pass.set_pipeline(&self.pipes[Pipe::Mesh as usize]);
                        if let Some(s) = self.slot(self.white) {
                            pass.set_bind_group(1, self.atlas.bind(s.page), &[]);
                        }
                        pass.set_vertex_buffer(0, self.mesh_buf.slice(..));
                        self.calls += 1;
                        pass.draw(first as u32..end as u32, 0..1);
                        pass.set_vertex_buffer(0, self.inst_buf.slice(..));
                        cur_pipe = Some(Pipe::Mesh);
                    }
                    i += 1;
                    continue;
                }
                let Some(slot) = slots[i] else {
                    i += 1;
                    continue;
                };
                let mut j = i + 1;
                while j < draws.len()
                    && draws[j].pipe == d.pipe
                    && slots[j].is_some_and(|s| s.page == slot.page)
                {
                    j += 1;
                }
                if cur_pipe != Some(d.pipe) {
                    pass.set_pipeline(&self.pipes[d.pipe as usize]);
                    cur_pipe = Some(d.pipe);
                }
                pass.set_bind_group(1, self.atlas.bind(slot.page), &[]);
                self.calls += 1;
                pass.draw(0..4, i as u32..j as u32);
                i = j;
            }
        }
        let buffer = enc.finish();
        if let (Some(t), Some(start)) = (&mut self.timing, timer) {
            t.encode += start.elapsed();
        }
        let timer = self.measure();
        self.queue.submit([buffer]);
        if let (Some(t), Some(start)) = (&mut self.timing, timer) {
            t.submit += start.elapsed();
        }
    }
}

/// Яркость RGB для серого снимка фона: `Trunc(0,299·R + 0,587·G + 0,114·B)`.
fn gray_channel([r, g, b]: [u8; 3]) -> u8 {
    ((299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b)) / 1000) as u8
}

fn dim_pixels(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        for channel in &mut px[..3] {
            *channel /= 2;
        }
    }
}

fn gray_pixels(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        let gray = gray_channel([px[0], px[1], px[2]]);
        px[..3].fill(gray);
    }
}
