use super::{GpuLimits, open_device};
use std::sync::{Arc, OnceLock};
use wgpu::{Adapter, AdapterInfo, Backend, Backends, DeviceType, Instance, Surface};
use winit::window::Window;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Driver {
    #[default]
    Auto,
    Dx12,
    Vulkan,
    Gl,
    Warp,
}

pub(crate) static DRIVER: OnceLock<Driver> = OnceLock::new();
impl Driver {
    pub fn from_setting(n: i32) -> Self {
        match n {
            1 => Self::Dx12,
            2 => Self::Vulkan,
            3 => Self::Gl,
            4 => Self::Warp,
            _ => Self::Auto,
        }
    }
    fn rank(self, backend: Backend, kind: DeviceType) -> Option<u8> {
        let cpu = kind == DeviceType::Cpu;
        let primary = matches!(backend, Backend::Vulkan | Backend::Dx12 | Backend::Metal);
        let gl = backend == Backend::Gl;
        let warp = cpu && backend == Backend::Dx12;
        match self {
            Self::Auto if !cpu && primary => Some(0),
            Self::Auto if !cpu && gl => Some(1),
            Self::Auto if warp => Some(2),
            Self::Auto if cpu => Some(3),
            Self::Gl if gl => Some(0),
            Self::Dx12 if !cpu && backend == Backend::Dx12 => Some(0),
            Self::Vulkan if !cpu && backend == Backend::Vulkan => Some(0),
            Self::Warp if warp => Some(0),
            _ => None,
        }
    }
}

// Инициализация библиотек драйвера на холодном старте занимает заметное
// время. Пока читаются ресурсы, ищем адаптеры для первой попытки. Проверка
// поверхности окна и окончательный выбор остаются на потоке окна. WGL требует
// контекст этого потока, поэтому сам OpenGL всегда открываем на месте.
type Enumerated = (Instance, Vec<Adapter>);
struct Search {
    backends: Backends,
    work: std::thread::JoinHandle<Enumerated>,
}
thread_local! {
    static SEARCH: std::cell::RefCell<Option<Search>> = const { std::cell::RefCell::new(None) };
}

fn enumerate(backends: Backends) -> Enumerated {
    let instance = Instance::new(&wgpu::InstanceDescriptor {
        backends,
        ..Default::default()
    });
    let adapters = instance.enumerate_adapters(backends);
    (instance, adapters)
}

pub(crate) fn prepare() {
    let backends = match DRIVER.get().copied().unwrap_or_default() {
        Driver::Auto => Backends::PRIMARY,
        Driver::Dx12 | Driver::Warp => Backends::DX12,
        Driver::Vulkan => Backends::VULKAN,
        Driver::Gl => return,
    };
    if !cfg!(windows) || (backends & Instance::enabled_backend_features()).is_empty() {
        return;
    }
    if let Ok(work) = std::thread::Builder::new()
        .name("mv-adapters".into())
        .spawn(move || enumerate(backends))
    {
        SEARCH.replace(Some(Search { backends, work }));
    }
}

pub(crate) fn searching() -> bool {
    SEARCH.with_borrow(|s| s.as_ref().is_some_and(|s| !s.work.is_finished()))
}

pub(super) struct Opened {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter: Adapter,
    pub surface: Option<Surface<'static>>,
}

fn suitable(adapter: &Adapter, surface: Option<&Surface<'_>>) -> bool {
    surface.is_none_or(|s| {
        adapter.is_surface_supported(s)
            && s.get_capabilities(adapter).formats.iter().any(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
    })
}
#[cfg(windows)]
fn video_memory(info: &AdapterInfo) -> Option<usize> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    // SAFETY: перечисление локальных адаптеров DXGI. Сравниваем идентификаторы
    // именно выбранной карты, а не первой карты в системе.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        for id in 0.. {
            let adapter = factory.EnumAdapters1(id).ok()?;
            let desc = adapter.GetDesc1().ok()?;
            if (desc.VendorId, desc.DeviceId) == (info.vendor, info.device) {
                return Some(desc.DedicatedVideoMemory);
            }
        }
    }
    None
}

fn report(info: &AdapterInfo, windowed: bool) {
    eprintln!(
        "видеокарта: {} ({:?}, {:?}), драйвер {} {}",
        info.name, info.backend, info.device_type, info.driver, info.driver_info
    );
    if windowed {
        #[cfg(windows)]
        let bytes = video_memory(info);
        #[cfg(not(windows))]
        let bytes: Option<usize> = None;
        eprintln!("видеопамять адаптера, байт: {bytes:?}");
        // Слабый адаптер настроек графики не меняет; профиль, который так записала сборка f76430ce, — снять.
        crate::screens::settings::undo_auto_weak_profile();
    }
    if info.device_type == DeviceType::Cpu && windowed {
        static WARN: std::sync::Once = std::sync::Once::new();
        WARN.call_once(|| {
            let msg = "Видеокарта не поддерживается. Игра будет медленной.";
            eprintln!("{msg}");
            #[cfg(windows)]
            if *DRIVER.get_or_init(Driver::default) != Driver::Warp {
                crate::warning_box(msg);
            }
        });
    }
}

/// `soft` — годится и адаптер без видеокарты; выбранный самим игроком — всегда.
pub(super) fn open(
    window: Option<&Arc<Window>>,
    size: (u32, u32),
    soft: bool,
) -> anyhow::Result<Opened> {
    let driver = DRIVER.get().copied().unwrap_or_default();
    select(
        window,
        size,
        driver,
        GpuLimits::current(),
        soft || driver == Driver::Warp,
    )
}
pub(super) fn select(
    window: Option<&Arc<Window>>,
    size: (u32, u32),
    driver: Driver,
    limits: GpuLimits,
    soft: bool,
) -> anyhow::Result<Opened> {
    let mut reasons = Vec::new();
    // WGL выбирает формат окна. Не трогаем его, если окно уже можно рисовать через DX12/Vulkan.
    let tries: &[(Backends, bool)] = match driver {
        Driver::Auto => &[
            (Backends::PRIMARY, false),
            (Backends::GL, false),
            (Backends::DX12, true),
            (Backends::VULKAN | Backends::GL, true),
        ],
        Driver::Gl => &[(Backends::GL, false), (Backends::GL, true)],
        Driver::Vulkan => &[(Backends::VULKAN, false)],
        Driver::Dx12 => &[(Backends::DX12, false)],
        Driver::Warp => &[(Backends::DX12, true)],
    };
    for &(backends, cpu) in tries {
        if cpu && !soft || (backends & Instance::enabled_backend_features()).is_empty() {
            continue;
        }
        let prepared = SEARCH
            .take()
            .filter(|s| s.backends == backends)
            .and_then(|s| s.work.join().ok());
        let (instance, adapters) = match prepared {
            Some((instance, adapters)) => (instance, Some(adapters)),
            None => (
                Instance::new(&wgpu::InstanceDescriptor {
                    backends,
                    ..Default::default()
                }),
                None,
            ),
        };
        let surface = if let Some(w) = window {
            match instance.create_surface(w.clone()) {
                Ok(s) => Some(s),
                Err(e) => {
                    reasons.push(e.to_string());
                    continue;
                }
            }
        } else {
            None
        };
        let mut adapters = adapters.unwrap_or_else(|| instance.enumerate_adapters(backends));
        if cpu
            && !adapters
                .iter()
                .any(|a| a.get_info().device_type == DeviceType::Cpu)
            && let Ok(a) =
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    force_fallback_adapter: true,
                    compatible_surface: surface.as_ref(),
                    ..Default::default()
                }))
        {
            adapters.push(a);
        }
        adapters.sort_by_key(|a| {
            let i = a.get_info();
            (
                driver.rank(i.backend, i.device_type),
                match i.device_type {
                    DeviceType::DiscreteGpu => 0,
                    DeviceType::IntegratedGpu => 1,
                    _ => 2,
                },
            )
        });
        for adapter in adapters {
            let info = adapter.get_info();
            if (info.device_type == DeviceType::Cpu) != cpu
                || driver.rank(info.backend, info.device_type).is_none()
            {
                continue;
            }
            let name = format!(
                "{} ({:?}), драйвер {} {}",
                info.name, info.backend, info.driver, info.driver_info
            );
            if !suitable(&adapter, surface.as_ref()) {
                reasons.push(format!("{name} — нет подходящего формата окна"));
                continue;
            }
            let limit = limits.request(adapter.limits()).max_texture_dimension_2d;
            if let Err(e) = super::check_frame(size, limit) {
                reasons.push(format!("{name} — {e}"));
                continue;
            }
            match open_device(&adapter, limits) {
                Ok((device, queue)) => {
                    report(&info, window.is_some());
                    for reason in &reasons {
                        eprintln!("пропущен адаптер: {reason}");
                    }
                    let req = device.limits();
                    let why = match (driver, cpu, info.backend) {
                        (Driver::Auto, true, _) => "аппаратное ускорение недоступно",
                        (Driver::Auto, _, Backend::Gl) => {
                            "основные драйверы недоступны, выбран OpenGL"
                        }
                        (Driver::Auto, _, _) => "первый подходящий аппаратный адаптер",
                        _ => "выбор игрока или ключ --gpu",
                    };
                    eprintln!("причина выбора: {why}");
                    let mode = match limits {
                        GpuLimits::Normal => "normal",
                        GpuLimits::Old => "old",
                    };
                    eprintln!(
                        "выбор видеокарты {driver:?}, ограничения {mode}, текстура {}, вычисления {}, буферы хранения {}, возможности {:?}",
                        req.max_texture_dimension_2d,
                        req.max_compute_invocations_per_workgroup,
                        req.max_storage_buffers_per_shader_stage,
                        device.features()
                    );
                    return Ok(Opened {
                        device,
                        queue,
                        adapter,
                        surface,
                    });
                }
                Err(e) => reasons.push(format!("{name} — {e}")),
            }
        }
    }
    if reasons.is_empty() {
        reasons.push("Драйвер не сообщил о доступных адаптерах.".into());
    }
    anyhow::bail!(
        "Нет подходящего адаптера для {driver:?}. {}\nОбновите драйвер видеокарты. Попробуйте OpenGL (--gpu gl) или автоматический выбор (--gpu auto).",
        reasons.join(", ")
    )
}
