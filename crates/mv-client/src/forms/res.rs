//! Картинки и шрифты слоя форм: ключ CacheData → файл пакета; картинки грузит
//! фоновый загрузчик клиента ([`crate::assets::Loader`]), шрифты разбираются сразу при первом запросе.

use crate::assets::{Loader, Sheet};
use crate::gfx::{Gfx, TexId};
use mv_data::Vfs;
use mv_data::cfg::{Cfg, resolve_graphic_param, resolve_key, to_vfs_path};
use mv_media::aft::Font;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Загруженная картинка: текстура, размер, лист кадров (у `.gai`); у одиночной картинки — маска непрозрачных точек.
#[derive(Clone, Debug)]
pub struct Pic {
    pub tex: TexId,
    pub reward_shadow: Option<TexId>,
    pub size: (u32, u32),
    pub sheet: Option<Sheet>,
    pub mask: Option<Arc<HitMask>>,
}

/// Непрозрачные точки картинки — попадание мышью в кнопку с `KindHit = Graph`.
#[derive(Debug)]
pub struct HitMask {
    w: u32,
    h: u32,
    bits: Vec<bool>,
    mass: Option<(f32, f32)>,
}

impl HitMask {
    fn of(im: &mv_media::Rgba) -> Self {
        let bits: Vec<bool> = im.px.as_chunks::<4>().0.iter().map(|p| p[3] > 0).collect();
        let w = u64::from(im.w.max(1));
        let (mut n, mut sx, mut sy) = (0u64, 0u64, 0u64);
        for (i, _) in bits.iter().enumerate().filter(|(_, b)| **b) {
            n += 1;
            sx += i as u64 % w;
            sy += i as u64 / w;
        }
        let mass = (n > 0).then(|| {
            let n = n as f64;
            ((sx as f64 / n) as f32 + 0.5, (sy as f64 / n) as f32 + 0.5)
        });
        Self {
            w: im.w,
            h: im.h,
            bits,
            mass,
        }
    }

    /// Центр масс непрозрачных точек (по серединам точек) от левого верхнего угла картинки; `None` — картинка
    /// прозрачна целиком. Портреты кораблей в ангаре ставятся им в точку места.
    pub fn mass(&self) -> Option<(f32, f32)> {
        self.mass
    }

    /// Точка `(x, y)` экрана попадает в непрозрачную точку картинки, растянутой в прямоугольник `r`.
    pub fn hit_in(&self, r: super::Rect, x: i32, y: i32) -> bool {
        if r.w <= 0 || r.h <= 0 {
            return false;
        }
        let mx = (i64::from(x - r.x) * i64::from(self.w)).div_euclid(i64::from(r.w));
        let my = (i64::from(y - r.y) * i64::from(self.h)).div_euclid(i64::from(r.h));
        self.hit(mx as i32, my as i32)
    }

    /// Точка `(x, y)` от левого верхнего угла картинки непрозрачна.
    pub fn hit(&self, x: i32, y: i32) -> bool {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
            return false;
        };
        x < self.w
            && y < self.h
            && self
                .bits
                .get((y * self.w + x) as usize)
                .copied()
                .unwrap_or(false)
    }
}

/// Текстура надписи и её размер; `None` — шрифта нет.
pub type TextTex = Option<(TexId, (u32, u32))>;

/// Шрифт при назначении: со сглаживанием — сразу сглаженный, без него — как
/// назван (обратная замена — только при рисовании надписи и поля).
fn assigned_font(key: &str, smooth: bool) -> &str {
    if smooth {
        crate::screens::settings::smooth_font(key, true)
    } else {
        key
    }
}

/// Предел кэша надписей формы ([`Res::trim_text`]).
pub const TEXT_KEEP: usize = 4000;

/// Своя последовательность кадров элемента `GAI` — параметр `Frame`: группы
/// `[пауза,первый-последний]` подряд, кадры от первого до последнего в любую сторону; пусто или не разобралось — `None`.
pub fn frame_seq(spec: &str) -> Option<Vec<(u32, u32)>> {
    let mut out = Vec::new();
    for g in spec.split('[').skip(1) {
        let g = g.split(']').next()?;
        let (pause, range) = g.split_once(',')?;
        let pause: u32 = pause.trim().parse().ok()?;
        let (a, b) = range.split_once('-').unwrap_or((range, range));
        let (a, b): (u32, u32) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        let (a, b) = crate::assets::frame_span("Frame", a, b);
        if a <= b {
            out.extend((a..=b).map(|k| (k, pause)));
        } else {
            out.extend((b..=a).rev().map(|k| (k, pause)));
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Часы анимаций форм: у каждого элемента экрана — своё время хода каждой его картинки. Экран
/// закрыли, элемент выключили, кнопка сменила состояние — анимация стоит и потом идёт с того же кадра, пауза кадра —
/// заново. Формы у нас собираются при каждом открытии, поэтому часы живут при картинках экрана, а не в форме.
#[derive(Default)]
pub struct Anims {
    /// «Экран|элемент» и ключ картинки → время хода и когда показана в последний раз.
    clocks: HashMap<(String, String), (u64, u64)>,
    /// Последняя картинка элемента и когда показана.
    last: HashMap<String, (String, u64)>,
}

/// Не рисовали дольше — элемент был скрыт.
const ANIM_GAP_MS: u64 = 300;

impl Anims {
    /// Время хода картинки `image` элемента `owner` («экран|имя») на кадре клиента `now`; `floor` — начало её кадра,
    /// который идёт в это время. `restart` — смена картинки элемента кодом экрана начинает новую с кадра 0 (у кнопки
    /// картинки меняются по состоянию — каждая со своего кадра).
    pub fn tick(
        &mut self,
        owner: &str,
        image: &str,
        now: u64,
        restart: bool,
        floor: impl Fn(u64) -> u64,
    ) -> u64 {
        let t = self.time(owner, image, now, restart, floor);
        self.clocks
            .insert((owner.to_string(), image.to_string()), (t, now));
        self.last
            .insert(owner.to_string(), (image.to_string(), now));
        t
    }

    /// Экран начинает анимацию элемента с первого кадра: ход забыт.
    fn restart(&mut self, owner: &str) {
        self.clocks.retain(|(o, _), _| o != owner);
        self.last.remove(owner);
    }

    /// То же время без хода часов: какой кадр показан (`CurFrame` скрипта, [`super::draw::gai_pos`]).
    pub fn time(
        &self,
        owner: &str,
        image: &str,
        now: u64,
        restart: bool,
        floor: impl Fn(u64) -> u64,
    ) -> u64 {
        // Безымянных элементов на экране бывает много: кто из них сменил картинку, не узнать.
        let replaced = restart
            && !owner.ends_with('|')
            && self.last.get(owner).is_some_and(|(im, at)| {
                im != image && now.checked_sub(*at).is_some_and(|d| d <= ANIM_GAP_MS)
            });
        let clock = self.clocks.get(&(owner.to_string(), image.to_string()));
        let &(t, at) = clock.unwrap_or(&(0, now));
        match now.checked_sub(at) {
            Some(d) if d <= ANIM_GAP_MS => t + d,
            _ if replaced => 0,
            _ => floor(t),
        }
    }
}

/// Анимация с накоплением на экране: свой буфер размером со
/// стартовую картинку, кадры последовательности 0 накладываются по одному (разностные — поправками); переход на шаг
/// раньше текущего — заново со стартовой картинки. Так круг идёт целиком, без листа накопленных кадров.
struct PbufAnim {
    gai: Vec<u8>,
    start: mv_media::Rgba,
    /// Угол холста `.gai` в буфере (от рамки стартовой картинки).
    off: (i64, i64),
    /// Последовательность 0: кадр и задержка.
    order: Vec<(u32, u32)>,
    buf: mv_media::Rgba,
    /// Последний наложенный шаг.
    applied: Option<usize>,
    tex: Option<TexId>,
    /// Стартовой картинки нет (капитаны, кольцо экрана корабля): первый круг — по пустому буферу, следующие — поверх
    /// последнего кадра прошлого.
    carry: bool,
    /// Когда буфер показан в последний раз: элемент выключали или экран закрывали — буфер сброшен.
    shown: std::time::Instant,
    /// Ход анимации по шагам (лист из одного «кадра» — сам буфер).
    sheet: Sheet,
}

/// Показа не было дольше — элемент был выключен (кадры `.gai` идут чаще).
const PBUF_GAP_MS: u128 = 500;

/// Что сделать с буфером для шага `k` из `len` после шага `applied`: начать ли с чистого буфера и какие шаги
/// наложить. `carry` — новый круг кладётся поверх прошлого.
fn pbuf_steps(applied: Option<usize>, k: usize, len: usize, carry: bool) -> (bool, Vec<usize>) {
    match applied {
        Some(a) if a < k => (false, (a + 1..=k).collect()),
        Some(a) if carry => (false, (a + 1..len).chain(0..=k).collect()),
        _ => (true, (0..=k).collect()),
    }
}

impl PbufAnim {
    /// `first_path` — стартовая картинка; `None` — одноимённый `.gi` рядом с `.gai`, нет его — пустой
    /// холст. `carry` — стартовой картинки нет и рядом её не искать.
    fn load(
        vfs: &Vfs,
        gai_path: &str,
        first_path: Option<&str>,
        carry: bool,
        frames: Option<Vec<(u32, u32)>>,
    ) -> Option<Self> {
        let gai = vfs.read(gai_path).ok()?;
        let g = mv_media::gai::Gai::parse(&gai).ok()?;
        let near = gai_path
            .get(..gai_path.len().saturating_sub(4))
            .map(|stem| format!("{stem}.gi"));
        let first = first_path.map(str::to_string).or(near).filter(|_| !carry);
        let fd = first.as_deref().and_then(|p| vfs.read(p).ok());
        let start = match (&first, &fd) {
            (Some(p), Some(d)) => mv_media::decode(p, d).ok()?,
            _ => mv_media::Rgba::new(g.w.max(1), g.h.max(1)),
        };
        let (sl, st) = fd
            .as_deref()
            .and_then(mv_media::gi::frame)
            .map_or((g.l, g.t), |r| (r.0, r.1));
        // Своя последовательность элемента (`Frame`), иначе последовательность 0 файла, иначе кадры подряд по 50 мс.
        let order: Vec<(u32, u32)> = frames.unwrap_or_else(|| {
            g.seqs
                .first()
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| (0..g.frames() as u32).map(|f| (f, 50)).collect())
        });
        let sheet = Sheet {
            cols: 1,
            rows: 1,
            n: order.len().max(1) as u32,
            canvas: (start.w, start.h),
            seq: Arc::new(
                order
                    .iter()
                    .enumerate()
                    .map(|(k, &(_, ms))| (k as u32, ms))
                    .collect(),
            ),
        };
        let off = (i64::from(g.l - sl), i64::from(g.t - st));
        drop(g);
        Some(Self {
            buf: start.clone(),
            gai,
            start,
            off,
            order,
            applied: None,
            tex: None,
            carry,
            shown: std::time::Instant::now(),
            sheet,
        })
    }

    /// Довести буфер до шага `k`; `true` — буфер изменился.
    fn seek(&mut self, k: usize) -> bool {
        let k = k.min(self.order.len().saturating_sub(1));
        let gap = self.shown.elapsed().as_millis() > PBUF_GAP_MS;
        self.shown = std::time::Instant::now();
        if self.carry && gap {
            self.applied = None;
        }
        if self.applied == Some(k) {
            return false;
        }
        // Без «Аппаратного рендеринга» буфер перед кадром 0 чистится и без стартовой картинки.
        let carry = self.carry && crate::screens::settings::live().hardware_render;
        let (clean, steps) = pbuf_steps(self.applied, k, self.order.len(), carry);
        if clean {
            self.buf = self.start.clone();
        }
        let Ok(g) = mv_media::gai::Gai::parse(&self.gai) else {
            return false;
        };
        for s in steps {
            let Some(&(f, _)) = self.order.get(s) else {
                break;
            };
            if f == 0 && !carry {
                self.buf = self.start.clone();
            }
            let _ = g.overlay_frame(f as usize, &mut self.buf, self.off.0, self.off.1);
        }
        self.applied = Some(k);
        true
    }
}

/// Сколько держать прежний кадр, пока грузятся картинки нового экрана ([`Res::holding`]).
const HOLD_MS: u64 = 300;

fn next_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub struct Res {
    pub(super) generation: u64,
    pub cfg: Arc<Cfg>,
    vfs: Vfs,
    loader: Loader,
    pics: HashMap<String, Option<Pic>>,
    pending: HashSet<String>,
    /// Когда заказана первая из ещё не пришедших картинок ([`Res::holding`]).
    burst: Option<std::time::Instant>,
    fonts: HashMap<String, Option<Arc<Font>>>,
    /// Текстуры надписей по ключу содержимого.
    pub text: HashMap<u64, TextTex>,
    /// Ключи, которых нет в CacheData или чей файл не прочитался.
    pub missing: HashSet<String>,
    /// Анимации с накоплением по ключу `pbuf:<анимация>|<стартовая картинка>` ([`PbufAnim`]).
    pbufs: HashMap<String, Option<PbufAnim>>,
    /// Ход анимаций `.gai` по ключу — из заголовка, без картинок ([`Res::anim_sheet`]).
    anims: HashMap<String, Option<Sheet>>,
    /// Копит ли `.gai` кадры, по ключу ([`Res::gai_accumulates`]).
    accum: HashMap<String, bool>,
    /// Часы анимаций элементов ([`Anims`]).
    pub(super) clocks: Anims,
    /// Картинки, собранные кодом ([`Res::insert_rgba`]): ждут видеокарты.
    made: Vec<(String, mv_media::Rgba, Option<Sheet>)>,
}

impl Res {
    /// `vfs` — для шрифтов и рамок `.gi`, `loader_vfs` — для фонового загрузчика.
    pub fn new(cfg: Arc<Cfg>, vfs: Vfs, loader_vfs: Vfs) -> Self {
        Self {
            cfg,
            vfs,
            loader: Loader::start(loader_vfs),
            generation: next_generation(),
            pics: HashMap::new(),
            pending: HashSet::new(),
            burst: None,
            fonts: HashMap::new(),
            text: HashMap::new(),
            missing: HashSet::new(),
            pbufs: HashMap::new(),
            anims: HashMap::new(),
            accum: HashMap::new(),
            clocks: Anims::default(),
            made: Vec::new(),
        }
    }

    /// Анимация элемента `node` экрана `screen` при следующем показе идёт с первого кадра, а не с того, на котором
    /// остановилась.
    pub fn anim_restart(&mut self, screen: &str, node: &str) {
        self.clocks.restart(&format!("{screen}|{node}"));
    }

    /// Картинка, собранная кодом, под своим ключом (пункт меню «ВОЙТИ», `menu_word`): рисуется со следующего кадра.
    pub fn insert_rgba(&mut self, key: &str, im: mv_media::Rgba) {
        self.pics.remove(key);
        self.pending.insert(key.to_string());
        self.made.push((key.to_string(), im, None));
    }

    /// Картинка с этим ключом уже собрана кодом ([`Res::insert_rgba`]).
    pub fn has_made(&self, key: &str) -> bool {
        self.pending.contains(key) || self.pics.contains_key(key)
    }

    /// `.gai` по ключу копит кадры — рисовать своим буфером, а не листом.
    pub fn gai_accumulates(&mut self, key: &str) -> bool {
        if let Some(a) = self.accum.get(key) {
            return *a;
        }
        let a = self
            .path(key)
            .filter(|p| p.to_lowercase().ends_with(".gai"))
            .and_then(|p| self.vfs.read(&p).ok())
            .and_then(|d| mv_media::gai::Gai::parse(&d).ok().map(|g| g.accumulate))
            .unwrap_or(false);
        self.accum.insert(key.to_string(), a);
        a
    }

    /// Ход анимации `.gai` по ключу (число кадров, последовательность 0 с задержками; без неё — по 50 мс): из
    /// заголовка файла, сразу и без картинок — годится и для разностных кадров, у которых листа кадров нет.
    /// `key` — ключ картинки, можно с `|<Frame>` элемента: тогда ход — по своей последовательности элемента. Шаги
    /// листа — номера в последовательности (как у буфера с накоплением, [`Res::pbuf_pic`]).
    pub fn anim_sheet(&mut self, key: &str) -> Option<Sheet> {
        if !self.anims.contains_key(key) {
            let (base, fr) = key.split_once('|').unwrap_or((key, ""));
            let s = self.path(base).and_then(|p| {
                let d = self.vfs.read(&p).ok()?;
                let g = mv_media::gai::Gai::parse(&d).ok()?;
                let order: Vec<(u32, u32)> = frame_seq(fr).unwrap_or_else(|| {
                    g.seqs
                        .first()
                        .filter(|s| !s.is_empty())
                        .cloned()
                        .unwrap_or_else(|| (0..g.frames() as u32).map(|f| (f, 50)).collect())
                });
                let seq: Vec<(u32, u32)> = order
                    .iter()
                    .enumerate()
                    .map(|(k, &(_, ms))| (k as u32, ms))
                    .collect();
                Some(Sheet {
                    cols: 1,
                    rows: 1,
                    n: seq.len().max(1) as u32,
                    canvas: (g.w, g.h),
                    seq: Arc::new(seq),
                })
            });
            self.anims.insert(key.to_string(), s);
        }
        self.anims.get(key)?.clone()
    }

    /// Ход анимации с накоплением `key` (`pbuf:<анимация>|<стартовая картинка>`): шаги последовательности 0 и задержки.
    pub fn pbuf_sheet(&mut self, key: &str) -> Option<Sheet> {
        if !self.pbufs.contains_key(key) {
            // `pbuf:<анимация>|<стартовая картинка>|<Frame>|<имя своего буфера>`; стартовой нет (пусто или ключа нет в данных) —
            // одноимённый `.gi` рядом; `-` — буфер без стартовой картинки; `Frame` пуст — последовательность файла.
            let a = key.strip_prefix("pbuf:").and_then(|r| {
                let mut it = r.splitn(4, '|');
                let (a, b, fr) = (it.next()?, it.next().unwrap_or(""), it.next().unwrap_or(""));
                let pa = self.path(a)?;
                let carry = b == "-";
                let pb = (!b.is_empty() && !carry).then(|| self.path(b)).flatten();
                PbufAnim::load(&self.vfs, &pa, pb.as_deref(), carry, frame_seq(fr))
            });
            if a.is_none() {
                self.missing.insert(key.to_string());
            }
            self.pbufs.insert(key.to_string(), a);
        }
        self.pbufs.get(key)?.as_ref().map(|a| a.sheet.clone())
    }

    /// Буфер анимации с накоплением на шаге `k` — текстурой ([`PbufAnim::seek`]; текстура обновляется, когда шаг
    /// сменился).
    pub fn pbuf_pic(&mut self, key: &str, k: u32, gfx: &mut Gfx) -> Option<Pic> {
        self.pbuf_sheet(key)?;
        let a = self.pbufs.get_mut(key)?.as_mut()?;
        let changed = a.seek(k as usize);
        let tex = match a.tex {
            Some(t) if !changed => t,
            Some(t) => gfx.update(t, &a.buf),
            None => gfx.upload(&a.buf),
        };
        a.tex = Some(tex);
        Some(Pic {
            tex,
            reward_shadow: None,
            size: (a.buf.w, a.buf.h),
            sheet: Some(a.sheet.clone()),
            mask: None,
        })
    }

    /// Конфигурация и пакеты копии игры из папки установки; `None` — конфигурации нет.
    pub fn open(dir: &std::path::Path, lang: &str) -> Option<Self> {
        let db = crate::assets::GfxDb::load(dir, lang)?;
        let vfs = Vfs::open_game(dir, lang).ok()?;
        Some(Self::new(db.cfg, vfs.clone(), vfs))
    }

    pub(crate) fn shared(&self) -> Self {
        Self::new(self.cfg.clone(), self.vfs.clone(), self.vfs.clone())
    }

    /// Путь в пакетах по ключу.
    /// Файл по ключу `CacheData`: путь и байты — для кода, который рисует сам.
    pub fn bytes(&self, key: &str) -> Option<(String, Vec<u8>)> {
        let p = self.path(key)?;
        let d = self.vfs.read(&p).ok()?;
        Some((p, d))
    }

    /// Файл по пути в пакетах (`Data\\Quest\\Rus\\…qmm` из `Lang.dat`).
    pub fn read_path(&self, path: &str) -> Option<Vec<u8>> {
        self.vfs.read(&mv_data::cfg::to_vfs_path(path)).ok()
    }

    /// Картинка по ключу — сразу, мимо фонового загрузчика.
    pub fn rgba(&self, key: &str) -> Option<mv_media::Rgba> {
        crate::assets::load_any(&self.vfs, &[self.path(key)?]).map(|(im, _)| im)
    }

    pub fn rgba_vanilla(&self, key: &str) -> Option<mv_media::Rgba> {
        let p = self
            .cfg
            .base
            .as_ref()
            .and_then(|b| resolve_key(b, key))
            .or_else(|| self.path(key))?;
        crate::assets::load_any(&self.vfs, &[p]).map(|(im, _)| im)
    }

    /// Картинка с листом кадров по ключу — сразу, мимо фонового загрузчика (системный курсор, `cursor.rs`).
    pub fn load_now(&self, key: &str) -> Option<(mv_media::Rgba, Option<crate::assets::Sheet>)> {
        crate::assets::load_any(&self.vfs, &self.load_paths(key)?)
    }

    /// Картинку или лист кадров `key` — сразу, мимо очереди фонового загрузчика. Уже есть — ничего.
    pub fn load_sync(&mut self, key: &str) {
        if self.pics.get(key).is_some_and(Option::is_some) || self.made.iter().any(|m| m.0 == key) {
            return;
        }
        if let Some((im, sheet)) = self.load_now(key) {
            self.pics.remove(key);
            self.pending.insert(key.to_string());
            self.made.push((key.to_string(), im, sheet));
        }
    }

    pub fn path(&self, key: &str) -> Option<String> {
        // `file:<путь>` — файл установки напрямую (небо звезды `DATA/BGObj/bgNN.gai` за военной базой).
        if let Some(p) = key.strip_prefix("file:") {
            return Some(p.to_string());
        }
        resolve_key(&self.cfg.cache, key).or_else(|| {
            // Графика по имени описания (`Ship.X.0`, `Ship.People.Ranger`): `Data.SE.<имя>.Image`.
            resolve_graphic_param(&self.cfg.main, &self.cfg.cache, key, "Image")?
                .path
                .map(|p| to_vfs_path(&p))
        })
    }

    /// Что читать загрузчику по ключу: `cover:<W>x<H>:<ключ>` — фон под экран ([`super::draw::cover_key`]),
    /// `pack:<W>x<H>:<ключ>` — перестроенная рамка ([`super::draw::pack_key`]), иначе — файл.
    fn load_paths(&self, key: &str) -> Option<Vec<String>> {
        if let Some((size, file)) = key.strip_prefix("pack:").and_then(|r| r.split_once(':')) {
            return (self.path(file)).map(|p| vec!["pack".into(), size.into(), p]);
        }
        match key.strip_prefix("cover:").and_then(|r| r.split_once(':')) {
            Some((size, file)) => self
                .path(file)
                .map(|p| vec!["cover".into(), size.into(), file.into(), p]),
            None => self.path(key).map(|p| vec![p]),
        }
    }

    /// Картинка по ключу, если уже загружена; иначе — заказ (рисуется со следующих кадров).
    pub fn pic(&mut self, key: &str) -> Option<&Pic> {
        if !self.pics.contains_key(key) && self.pending.insert(key.to_string()) {
            // `pbuf:<анимация>|<стартовая картинка>` — анимация с накоплением.
            let paths = match key.strip_prefix("pbuf:").and_then(|r| r.split_once('|')) {
                Some((a, b)) => self
                    .path(a)
                    .zip(self.path(b))
                    .map(|(pa, pb)| vec!["pbuf".to_string(), pa, pb]),
                None => match key.strip_prefix("giframe:").and_then(|r| r.split_once(':')) {
                    Some((frame, file)) => self
                        .path(file)
                        .map(|p| vec!["giframe".into(), frame.into(), p]),
                    None => self.load_paths(key),
                },
            };
            match paths {
                Some(p) => self.loader.request(key.to_string(), p),
                None => {
                    self.pending.remove(key);
                    self.missing.insert(key.to_string());
                    self.pics.insert(key.to_string(), None);
                }
            }
        }
        if !self.pending.is_empty() && self.burst.is_none() {
            self.burst = Some(std::time::Instant::now());
        }
        self.pics.get(key).and_then(Option::as_ref)
    }

    /// Держать прежний кадр: заказанные картинки ещё не пришли, а с первого заказа прошло меньше [`HOLD_MS`]. Новый
    /// экран показывается, когда готов, — без чёрного кадра.
    pub fn holding(&self) -> bool {
        !self.pending.is_empty()
            && self
                .burst
                .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(HOLD_MS))
    }

    /// Кэш надписей дорос до [`TEXT_KEEP`] — освободить все его текстуры: надписи с меняющимися числами (деньги,
    /// день, расстояния) копили текстуры весь запуск. Нужные надписи растрируются заново.
    /// Освобождаются они после показа: часть уже стоит в этом кадре.
    pub fn trim_text(&mut self) {
        if self.text.len() < TEXT_KEEP {
            return;
        }
        self.generation = next_generation();
        for (t, _) in self.text.drain().filter_map(|(_, v)| v) {
            crate::gfx::free_later(t);
        }
    }

    /// Готовые картинки — видеокарте.
    pub fn take_loaded(&mut self, gfx: &mut Gfx) {
        let made = std::mem::take(&mut self.made);
        let ready = made
            .into_iter()
            .map(|(k, im, sheet)| (k, Some((im, sheet))))
            .chain(self.loader.ready());
        for (key, got) in ready {
            self.generation = next_generation();
            self.pending.remove(&key);
            let pic = got.map(|(im, sheet)| {
                let size = sheet.as_ref().map_or((im.w, im.h), |s| s.canvas);
                // Маска — только у одиночных картинок разумного размера (кнопки).
                let mask =
                    (sheet.is_none() && im.w * im.h <= 1 << 20).then(|| Arc::new(HitMask::of(&im)));
                let reward_shadow = key.starts_with("Bm.FormRewards.2_").then(|| {
                    let mut shadow = im.clone();
                    crate::screens::rewards::shadow(&mut shadow);
                    gfx.picture(None, shadow, false)
                });
                let large = sheet.is_none()
                    && (im.w >= 1024
                        || im.h >= 720
                        || key.to_ascii_lowercase().contains("portrait")
                        || key.contains("Face"));
                let tex = gfx.picture(None, im, large);
                Pic {
                    tex,
                    reward_shadow,
                    size,
                    sheet,
                    mask,
                }
            });
            if pic.is_none() {
                self.missing.insert(key.clone());
            }
            self.pics.insert(key, pic);
        }
        self.burst_done();
    }

    /// Заказанные картинки пришли все — следующая «пачка» заказов держит кадр заново.
    fn burst_done(&mut self) {
        if self.pending.is_empty() {
            self.burst = None;
        }
    }

    /// Заказать все картинки формы по всем состояниям кнопок: подсветка и нажатие без пустого кадра при первом
    /// наведении, экран — без пустых кадров при открытии.
    pub fn preload(&mut self, f: &super::Form) {
        for n in &f.nodes {
            for k in super::draw::image_keys(n) {
                self.preload_key(f.size, &k);
            }
        }
    }

    /// Заказать картинку `key` заранее; большой фон — сразу под экран `size`.
    pub fn preload_key(&mut self, size: (i32, i32), key: &str) {
        if self.path(key).is_some() {
            let _ = self.pic(&super::draw::screen_key(size, key));
        }
    }

    pub(super) fn still(&self, key: &str) -> bool {
        self.pics
            .get(key)
            .is_some_and(|pic| pic.as_ref().is_none_or(|p| p.sheet.is_none()))
    }

    /// Все заказанные картинки пришли.
    pub fn settled(&self) -> bool {
        self.pending.is_empty()
    }

    /// Шрифт по ключу `Font.*`; при «сглаживании маленьких шрифтов» — сразу сглаженный: им же меряется текст.
    pub fn font(&mut self, key: &str) -> Option<Arc<Font>> {
        let key = assigned_font(key, crate::screens::settings::font_smooth());
        if let Some(f) = self.fonts.get(key) {
            return f.clone();
        }
        let f = self
            .path(key)
            .and_then(|p| self.vfs.read(&p).ok())
            .and_then(|d| Font::parse(&d).ok())
            .map(Arc::new);
        self.fonts.insert(key.to_string(), f.clone());
        f
    }

    /// Рамка картинки по ключу: `.gi` — из заголовка, `.gai` — из его заголовка.
    pub fn frame(&self, key: &str) -> Option<(i32, i32, u32, u32)> {
        let p = self.path(key)?;
        let d = self.vfs.read(&p).ok()?;
        if p.to_lowercase().ends_with(".gai") {
            let g = mv_media::gai::Gai::parse(&d).ok()?;
            return Some((g.l, g.t, g.w, g.h));
        }
        // PNG, JPG и прочие: рамка — вся картинка.
        mv_media::gi::frame(&d).or_else(|| {
            let (w, h) =
                png_size(&d).or_else(|| mv_media::decode(&p, &d).ok().map(|im| (im.w, im.h)))?;
            Some((0, 0, w, h))
        })
    }
}

/// Размер PNG по заголовку `IHDR` (без распаковки).
fn png_size(d: &[u8]) -> Option<(u32, u32)> {
    if d.len() < 24 || &d[..8] != b"\x89PNG\r\n\x1a\n" || &d[12..16] != b"IHDR" {
        return None;
    }
    let be = |i: usize| u32::from_be_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
    Some((be(16), be(20)))
}
