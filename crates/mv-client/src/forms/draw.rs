//! Рисование формы тем же списком [`Draw`], что и сцена (конвейер `Sprite`). Обрезка по родителю — на
//! процессоре: режется прямоугольник спрайта и его участок текстуры (uv); конвейер и шейдеры не меняются.

use super::label::{self, Look};
use super::layout::key_of;
use super::res::{Pic, Res};
use super::{Form, Kind, Node, NodeId, Rect};
use crate::assets::Sheet;
use crate::gfx::{Draw, Gfx, Inst, Pipe, TexId};
use std::hash::{Hash, Hasher};

/// Спрайт `dst` с участком текстуры `uv`, обрезанный по `clip` (uv режется в той же доле).
pub fn push_clipped(
    out: &mut Vec<Draw>,
    tex: TexId,
    dst: Rect,
    uv: [f32; 4],
    clip: &Rect,
    alpha: f32,
) {
    push_tinted(out, tex, dst, uv, clip, [1.0, 1.0, 1.0, alpha]);
}

/// То же, с цветом-множителем `color` (сплошной прямоугольник — белая текстура `Gfx::white`).
pub fn push_tinted(
    out: &mut Vec<Draw>,
    tex: TexId,
    dst: Rect,
    uv: [f32; 4],
    clip: &Rect,
    color: [f32; 4],
) {
    let c = dst.cut(clip);
    if c.empty() || dst.empty() {
        return;
    }
    let (du, dv) = (uv[2] - uv[0], uv[3] - uv[1]);
    let fx = |x: i32| uv[0] + du * (x - dst.x) as f32 / dst.w as f32;
    let fy = |y: i32| uv[1] + dv * (y - dst.y) as f32 / dst.h as f32;
    let (w, h) = (c.w as f32, c.h as f32);
    out.push(Draw {
        tex,
        pipe: Pipe::Sprite,
        inst: Inst {
            center: [c.x as f32 + w / 2.0, c.y as f32 + h / 2.0],
            half: [w / 2.0, h / 2.0],
            rot: 0.0,
            color,
            extra: [0.0; 4],
            uv: [fx(c.x), fy(c.y), fx(c.x + c.w), fy(c.y + c.h)],
        },
    });
}

/// Заливка и контур прямоугольника.
/// У ImageFrame задан только ColorFill, у IntroRect также есть Color.
pub(super) fn frame_colors(n: &Node) -> (Option<&str>, Option<&str>) {
    let frame = n.kind == Kind::Frame && n.param("Kind") == Some("Rect");
    let fill = n.param("MvFill").or_else(|| {
        if frame && super::build::yes(n.param("Fill")) {
            n.param("ColorFill")
        } else {
            None
        }
    });
    let edge = n
        .param("MvBorder")
        .or_else(|| if frame { n.param("Color") } else { None });
    (fill, edge)
}

/// Цвет `r,g,b`.
pub fn color(v: Option<&str>, d: [u8; 3]) -> [u8; 3] {
    let n = v.map(super::build::ints).unwrap_or_default();
    if n.len() >= 3 {
        [n[0] as u8, n[1] as u8, n[2] as u8]
    } else {
        d
    }
}

/// Картинка кнопки по состоянию с запасной: параметр и его значение.
fn button_image(n: &Node) -> Option<(&'static str, &str)> {
    let b = n.btn;
    // Недоступная кнопка без своей картинки и не вида `Disable`/`FixDisable` рисуется обычной (см. подпись ниже).
    let off = b.disable
        && (n.param("ImageDisable").is_some()
            || matches!(
                n.param("Kind").map(str::trim),
                Some("Disable" | "FixDisable")
            ));
    let order: &[&'static str] = match (off, b.down, b.hover) {
        (true, _, _) => &["ImageDisable"],
        (false, true, true) => &["ImageDownA", "ImageDown"],
        (false, true, false) => &["ImageDown"],
        (false, false, true) => &["ImageNormalA", "ImageNormal"],
        _ => &["ImageNormal"],
    };
    order.iter().find_map(|k| Some((*k, n.param(k)?)))
}

/// Непрозрачность чёрной заливки `ShrLight`: 2 — 128 из 255, −2 — 64, 0 — не рисуется, иначе — сплошная.
fn shade(n: &Node) -> Option<f32> {
    match n.param("ShrLight").and_then(|v| v.trim().parse().ok()) {
        Some(2) => Some(128.0 / 255.0),
        Some(-2) => Some(64.0 / 255.0),
        Some(0) => None,
        _ => Some(1.0),
    }
}

/// Заливка середины окна: от толщины левой и верхней **сторон**, а не углов. `side` — толщины сторон (левой,
/// верхней, правой, нижней), `room` — место между углами по ширине и высоте: стороне, на которую его нет, толщина 0.
fn window_fill(r: Rect, side: (i32, i32, i32, i32), room: (i32, i32)) -> Option<Rect> {
    if room.0 <= 0 && room.1 <= 0 {
        return None;
    }
    let (l, rt) = if room.1 > 0 { (side.0, side.2) } else { (0, 0) };
    let (t, b) = if room.0 > 0 { (side.1, side.3) } else { (0, 0) };
    let f = Rect::new(r.x + l, r.y + t, r.w - l - rt, r.h - t - b);
    (f.w > 0 && f.h > 0).then_some(f)
}

/// Цвет подписи кнопки по её состоянию.
pub(super) fn caption_color(n: &Node) -> Option<&str> {
    // Картинка «недоступна» — у кнопок вида `Disable`/`FixDisable` и у тех, у кого она задана; у прочих
    // недоступность снимает лишь отклик на мышь («Удалить» в «Рекордах» — без картинки `ImageDisable`).
    let shows_off = n.param("ImageDisable").is_some()
        || matches!(
            n.param("Kind").map(str::trim),
            Some("Disable" | "FixDisable")
        );
    let st = match (n.btn.disable && shows_off, n.btn.down, n.btn.hover) {
        (true, _, _) => "Disable",
        (_, true, true) => "DownA",
        (_, true, _) => "Down",
        (_, _, true) => "NormalA",
        _ => "Normal",
    };
    n.param(&format!("CaptionColor{st}"))
        .or(n.param("CaptionColor"))
}

/// Вид надписи по её параметрам: выравнивание, перенос, цвет текста, тень и обводка.
pub fn label_look(n: &Node) -> Look {
    let num = |k: &str| n.param(k).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    Look {
        align_x: n.param("AlignX").unwrap_or("Center").trim().to_string(),
        align_y: n.param("AlignY").unwrap_or("Center").trim().to_string(),
        wrap: super::build::yes(n.param("WordWrap")),
        color: color(n.param("TextColor"), [255; 3]),
        shadow: (num("TextShadow"), color(n.param("TextShadowColor"), [0; 3])),
        border: (num("TextBorder"), color(n.param("TextBorderColor"), [0; 3])),
        origin: Some(n.rect.x),
        pen: None,
    }
}

/// Места копий картинки размера `iw` в отрезке `[l, r)` по `KindX`/`KindY`; `CenterFill` не рисуется.
pub fn spots(kind: &str, l: i32, r: i32, iw: i32) -> Vec<i32> {
    let iw = iw.max(1);
    match kind {
        "Left" | "Top" => vec![l],
        "Right" | "Bottom" => vec![r - iw],
        "LeftFill" | "TopFill" => (0..).map(|k| l + k * iw).take_while(|x| *x < r).collect(),
        "RightFill" | "BottomFill" => (1..)
            .map(|k| r - k * iw)
            .take_while(|x| x + iw > l)
            .collect(),
        "CenterFill" => vec![],
        _ => vec![l + (r - l) / 2 - iw / 2],
    }
}

/// Кадр картинки: у анимации — по времени и задержкам `.gai`, иначе 0; и его uv.
/// Курсор игры: анимация `GAI,Bm.Cursor.<имя>` по кругу, горячая точка — `Graph.Cursor.<имя>.Sme`
/// (`Main.dat`); `at` — точка мыши. `None` — картинки ещё нет (или нет вовсе). Имя с `Bm.` — картинка предмета в руке
/// (значок товара или предмета), горячая точка 16,16.
pub fn cursor(res: &mut Res, name: &str, at: (i32, i32), now_ms: u64) -> Option<Draw> {
    let (key, sme) = cursor_key(res, name);
    let p = res.pic(&key)?.clone();
    let r = Rect::new(at.0 - sme.0, at.1 - sme.1, p.size.0 as i32, p.size.1 as i32);
    let mut out = Vec::new();
    push_clipped(&mut out, p.tex, r, frame_uv(&p, now_ms, true), &r, 1.0);
    out.pop()
}

/// Ключ картинки курсора `name` и сдвиг картинки от точки мыши (`Graph.Cursor.<name>.Sme`).
pub fn cursor_key(res: &Res, name: &str) -> (String, (i32, i32)) {
    if name.starts_with("Bm.") {
        (name.to_string(), (16, 16))
    } else {
        let sme = res
            .cfg
            .main
            .get(&format!("Graph.Cursor.{name}.Sme"))
            .map(super::build::ints)
            .filter(|v| v.len() >= 2)
            .map_or((0, 0), |v| (v[0], v[1]));
        (format!("Bm.Cursor.{name}"), sme)
    }
}

/// Позиция анимации, записанная `CurFrame`: позиция в последовательности и час записи;
/// анимация идёт дальше с неё.
pub fn cur_frame(n: &Node) -> Option<(u32, u64)> {
    let (k, at) = n.param("MvCurFrame")?.split_once(',')?;
    Some((k.trim().parse().ok()?, at.trim().parse().ok()?))
}

fn anim_key(n: &Node, v: &str, res: &mut Res) -> String {
    let key = key_of(v);
    let own = n.param("MvBuf").map_or(String::new(), |b| format!("||{b}"));
    match n.param("ImageFirst") {
        Some(first) if matches!(n.kind, Kind::Gai) && super::build::yes(n.param("PBuf")) => {
            format!("pbuf:{key}|{}{own}", key_of(first))
        }
        None if matches!(n.kind, Kind::Gai) && res.gai_accumulates(key) => {
            // `MvCarry` — буфер без стартовой картинки: её рисует элемент под анимацией, а новый круг идёт поверх
            // прошлого.
            let carry = super::build::yes(n.param("MvCarry"));
            format!("pbuf:{key}|{}{own}", if carry { "-" } else { "" })
        }
        _ => key.to_string(),
    }
}

/// Своя последовательность `Frame` у `GAI` без накопления: кадры и паузы элемента, а не файла. Заголовок меню
/// «Доминаторов» — `[1,0-0],[19999,0-0],[50,0-59],…`: 20 с покоя, затем блик. Путь поставил
/// скрипт (`MvSeqOf`, [`super::redone`]) — без своей `Frame` остаются номера и паузы прежнего файла.
fn own_seq(n: &Node, s: Sheet, res: &mut Res) -> Sheet {
    let seq = matches!(n.kind, Kind::Gai)
        .then(|| n.param("Frame"))
        .flatten()
        .and_then(super::res::frame_seq)
        .or_else(|| {
            let old = res.pic(n.param("MvSeqOf")?)?.sheet.clone()?;
            Some(if old.seq.is_empty() {
                (0..old.n).map(|k| (k, 50)).collect()
            } else {
                old.seq.to_vec()
            })
        });
    match seq {
        Some(seq) => Sheet {
            seq: seq.into(),
            ..s
        },
        None => s,
    }
}

/// Чьи часы у анимации элемента ([`super::res::Anims`]): скрипт сменил картинку показанному — часы новые (`MvTake`).
fn clock_owner(screen: &str, n: &Node) -> String {
    match n.param("MvTake") {
        Some(t) => format!("{screen}|{}|{t}", n.name),
        None => format!("{screen}|{}", n.name),
    }
}

/// Ход анимации элемента: позиция начала, сколько мс от неё прошло и нужен ли вместо этого ход часов элемента
/// ([`super::res::Anims`]).
fn clock_of(n: &Node, now: u64) -> (u32, u64, bool) {
    // Свой отсчёт анимации: анимация идёт с первого кадра от этого момента. Картинку с тех пор сменил скрипт — отсчёт отменён, пока экран не начнёт новый.
    let started = n
        .param("MvStart")
        .filter(|s| n.param("MvStartOff") != Some(*s))
        .and_then(|s| s.trim().parse::<u64>().ok());
    match (cur_frame(n), started) {
        // Поставленная `CurFrame` идёт дальше от мига записи, пока экран не начал анимацию заново.
        (Some((k, at)), s) if s.is_none_or(|s| s <= at) => (k, now.saturating_sub(at), false),
        (_, Some(s)) => (0, now.saturating_sub(s), false),
        // Без своего отсчёта — часы самого элемента: первый показ — с кадра 0, повторный — с кадра, на котором
        // остановились.
        _ => (0, now, n.param("MvFrame").is_none()),
    }
}

/// Позиция в последовательности и срок следующего тика. При записи CurFrame
/// сохраняется остаток предыдущего кадра (включая длинную паузу).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GaiStep {
    pos: i64,
    due: u64,
}

impl GaiStep {
    fn stopped(pos: i64) -> Self {
        Self { pos, due: u64::MAX }
    }

    fn at(s: &Sheet, start: u32, elapsed: u64, now: u64) -> Self {
        let pos = s.pos_at(start, elapsed, 50);
        let offset = if s.seq.is_empty() {
            0
        } else {
            s.seq[..(start % s.positions()) as usize]
                .iter()
                .map(|f| u64::from(f.1.max(1)))
                .sum()
        };
        let t = elapsed.saturating_add(offset);
        let delay = s
            .seq
            .get(pos as usize)
            .map_or(50, |f| u64::from(f.1.max(1)));
        let left = delay.saturating_sub(t - s.step_start(t, 50));
        Self {
            pos: i64::from(pos),
            due: now.saturating_add(left),
        }
    }

    fn write(self, n: &mut Node, pos: i32, now: u64) {
        let fixed = n.param("MvFrame").unwrap_or("");
        let mark = format!("{pos},{now},{},{fixed}", self.due);
        n.p.insert("MvCurFrame".into(), mark);
    }

    /// Метка из двух чисел — прежний запуск анимации экраном, его ведёт clock_of.
    fn written(n: &Node, sheet: Option<&Sheet>, now: u64) -> Option<Self> {
        let mut fields = n.param("MvCurFrame")?.split(',');
        let pos = fields.next()?.parse::<i32>().ok()?;
        let at = fields.next()?.parse::<u64>().ok()?;
        let due = fields.next()?.parse::<u64>().ok()?;
        if fields.next()? != n.param("MvFrame").unwrap_or("")
            || n.param("MvStart")
                .filter(|x| n.param("MvStartOff") != Some(*x))
                .and_then(|x| x.trim().parse::<u64>().ok())
                .is_some_and(|start| start > at)
        {
            return None;
        }
        let pos = i64::from(pos);
        let Some(s) = sheet else {
            return Some(Self::stopped(pos));
        };
        if due == u64::MAX || super::build::yes(n.param("Stop")) {
            return Some(Self::stopped(pos));
        }
        if now < due {
            return Some(Self { pos, due });
        }
        let mut elapsed = now - due;
        let mut next = pos + 1;
        if next < 0 {
            // У отрицательной позиции нет своей длительности. Показываем позицию 0 и считаем по её сроку.
            let delay = s.seq.first().map_or(50, |f| u64::from(f.1.max(1)));
            let wait = next.unsigned_abs().saturating_mul(delay);
            if elapsed < wait {
                return Some(Self {
                    pos: next + (elapsed / delay) as i64,
                    due: now.saturating_add(delay - elapsed % delay),
                });
            }
            elapsed -= wait;
            next = 0;
        }
        if next >= i64::from(s.positions()) {
            next = 0;
        }
        Some(Self::at(s, next as u32, elapsed, now))
    }

    fn display(n: &Node, s: &Sheet, now: u64) -> Option<u32> {
        let k = Self::written(n, Some(s), now)?.pos;
        let valid = (0..i64::from(s.positions())).contains(&k);
        Some(s.frame_at(if valid { k as u32 } else { 0 }, 0, 50))
    }
}

/// Позиция анимации элемента `n` экрана `screen`, которая сейчас показана, и число позиций — `CurFrame`: те же ключ, ход и часы, что у рисования. Картинка ещё не пришла — позиция 0, числа нет.
pub fn gai_pos(screen: &str, n: &Node, res: &mut Res, now: u64) -> (u32, Option<u32>) {
    let (step, len) = gai_step(screen, n, res, now);
    (u32::try_from(step.pos).unwrap_or_default(), len)
}

/// UICheckElement возвращает прежнюю позицию, в том числе отрицательную.
pub fn gai_query(screen: &str, n: &mut Node, res: &mut Res, now: u64, write: Option<i32>) -> i64 {
    let (step, _) = gai_step(screen, n, res, now);
    if let Some(pos) = write {
        step.write(n, pos, now);
    }
    step.pos
}

fn gai_step(screen: &str, n: &Node, res: &mut Res, now: u64) -> (GaiStep, Option<u32>) {
    let key = n.param("Image").map(str::to_string).unwrap_or_default();
    let key = anim_key(n, &key, res);
    let sheet = if key.starts_with("pbuf:") {
        res.pbuf_sheet(&key)
    } else {
        let s = res
            .pic(&key)
            .and_then(|p| p.sheet.clone())
            .or_else(|| res.anim_sheet(&key));
        s.map(|s| own_seq(n, s, res))
    };
    if let Some(step) = GaiStep::written(n, sheet.as_ref(), now) {
        return (step, sheet.as_ref().map(Sheet::positions));
    }
    let (start, t, own_clock) = clock_of(n, now);
    let fixed = n.param("MvFrame").and_then(|k| k.trim().parse().ok());
    let pos = match (fixed, &sheet) {
        (Some(k), _) => GaiStep::stopped(k),
        (None, _) if super::build::yes(n.param("Stop")) => GaiStep::stopped(i64::from(start)),
        (None, Some(s)) if s.positions() == 1 && n.param("Frame").is_none() => GaiStep::stopped(0),
        (None, Some(s)) => {
            let t = if own_clock {
                let owner = clock_owner(screen, n);
                let floor = |t| s.step_start(t, 50);
                res.clocks.time(&owner, &key, now, true, floor)
            } else {
                t
            };
            if super::build::yes(n.param("StopAfterOneCycle")) && t >= s.period(50) {
                GaiStep::stopped(i64::from(s.positions() - 1))
            } else {
                GaiStep::at(s, start, t, now)
            }
        }
        (None, None) => GaiStep::stopped(i64::from(start)),
    };
    (pos, sheet.map(|s| s.positions()))
}

fn frame_uv(p: &Pic, now_ms: u64, play: bool) -> [f32; 4] {
    match &p.sheet {
        Some(s) => s.uv(if play { s.frame_at(0, now_ms, 50) } else { 0 }),
        None => [0.0, 0.0, 1.0, 1.0],
    }
}

/// Место картинки, вписанной в квадрат `MvFit` с сохранением сторон (только уменьшение): по центру `rect`, а с
/// `MvMass` — центром масс непрозрачных точек в центр `rect`.
fn fit_dst(p: &Pic, n: &Node, rect: Rect) -> Option<Rect> {
    let m = n.param("MvFit")?.trim().parse::<f32>().ok()?;
    let (iw, ih) = (p.size.0 as i32, p.size.1 as i32);
    let s = (m / iw.max(ih).max(1) as f32).min(1.0);
    let (w, h) = (
        (iw as f32 * s).round() as i32,
        (ih as f32 * s).round() as i32,
    );
    let mass = super::build::yes(n.param("MvMass"))
        .then(|| p.mask.as_ref()?.mass())
        .flatten();
    Some(match mass {
        Some((mx, my)) => Rect::new(
            rect.x + rect.w / 2 - (mx * s).round() as i32,
            rect.y + rect.h / 2 - (my * s).round() as i32,
            w,
            h,
        ),
        None => Rect::new(rect.x + (rect.w - w) / 2, rect.y + (rect.h - h) / 2, w, h),
    })
}

/// Доля `uv` под «вырезку и растяжку» картинки `w×h` в прямоугольник `W×H`: кусок во всю
/// ширину высотой `round(H / W · w)`; выше картинки — во всю высоту шириной `round(W / H · h)`; по центру.
/// Большой фон: игра один раз вырезает и растягивает картинку до `W×H` экрана, если её
/// размер другой, — по ключу картинки, где бы она ни стояла (в том числе картинка, поставленная скриптом
/// `InterfaceImage`: рубка мостика ExpPilotBridge `Bm.FormRuins.2…Alphabg`).
pub fn big_background(key: &str, img: (i32, i32)) -> bool {
    if key.starts_with("Bm.City.") || key.starts_with("Bm.FormLoad2.Shutter") {
        return true;
    }
    if let Some(k) = key.strip_prefix("Bm.Gov.") {
        return [
            "MalocBG", "PelengBG", "PeopleBG", "FeiBG", "GaalBG", "PirateBG",
        ]
        .iter()
        .any(|w| k.contains(w));
    }
    if matches!(
        key,
        "Bm.FormAbout2.Bg" | "Bm.FormGameSet2.2bg" | "Bm.FormOptions2.2Bg" | "Bm.FormScore2.2bg"
    ) {
        return true;
    }
    if let Some(k) = key.strip_prefix("Bm.FormRuins.") {
        return ["MCbg", "PBbg", "RCbg", "SBbg", "WBbg2", "2WBbg", "2CBbg"]
            .iter()
            .any(|w| k.contains(w))
            || (k.contains("bg") && !k.contains("table"));
    }
    key.starts_with("Bm.PlanetBG.") && (img.0 > 1024 || img.1 > 768)
}

/// Ключ фона, уже перестроенного под экран `size`: `cover:<W>x<H>:<ключ>` — загрузчик
/// вырезает, растягивает и сводит к 565 ([`mv_media::cover`]). `None` — ключ не из списка фонов или это шторка: её
/// растягивает видеокарта ([`pack_key`]). Фон, который загрузчик не перестраивает (малый `PlanetBG`), приходит своим
/// размером.
pub fn cover_key(size: (i32, i32), key: &str) -> Option<String> {
    let any = (i32::MAX, i32::MAX);
    (size.0 > 0
        && size.1 > 0
        && !key.starts_with("Bm.FormLoad2.Shutter")
        && big_background(key, any))
    .then(|| format!("cover:{}x{}:{key}", size.0, size.1))
}

/// Ключ рамки или подложки, перестроенной под экран `size`:
/// `pack:<W>x<H>:<ключ>` — полупрозрачные точки загрузчик пакует заново ([`mv_media::gi::repack`]). `None` — при этом
/// размере экрана картинка не перестраивается.
pub fn pack_key(size: (i32, i32), key: &str) -> Option<String> {
    let (wide, tall) = (size.0 > 1024, size.1 > 768);
    let style = |k: &str| {
        k.contains("rescale")
            || k.strip_prefix("2S")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
    };
    let on = match key {
        "Bm.PanelMain2.2BG" | "Bm.FormGameSet2.2Footer" => wide,
        "Bm.FormGov2.2TWin" | "Bm.FormGov2.2TWinB" | "Bm.FormInfo3.2BG" => tall,
        "Bm.FormOptions2.2Left" | "Bm.FormOptions2.2Right" => tall,
        "Bm.FormShop2.2bg" | "Bm.FormShop2.2Fei" | "Bm.FormShop2.2Gaal" => size.0 - 1024 >= 198,
        "Bm.FormShop2.2Peleng" | "Bm.FormShop2.2People" => size.0 - 1024 >= 198,
        "Bm.FormPQuest2.2Panel" => wide || tall,
        // Шторки и части полосы мода пакуются до растяжки: их два десятка, и держать каждую размером с
        // экран 4К дорого, а разница — шаг цвета на полупрозрачном крае.
        _ if key.starts_with("Bm.FormLoad2.Shutter") => true,
        _ => (wide || tall) && key.strip_prefix("Bm.FormPQuest2.").is_some_and(style),
    };
    on.then(|| format!("pack:{}x{}:{key}", size.0, size.1))
}

/// Ключ, под которым картинку `key` рисует экран `size`: фон ([`cover_key`]), перестроенная рамка ([`pack_key`]) или она сама.
pub fn screen_key(size: (i32, i32), key: &str) -> String {
    cover_key(size, key)
        .or_else(|| pack_key(size, key))
        .unwrap_or_else(|| key.to_string())
}

pub fn cover_uv(uv: [f32; 4], img: (i32, i32), to: (i32, i32)) -> [f32; 4] {
    background_uv(uv, img, to, false)
}

fn background_uv(uv: [f32; 4], img: (i32, i32), to: (i32, i32), bottom: bool) -> [f32; 4] {
    let (w, h) = (f64::from(img.0.max(1)), f64::from(img.1.max(1)));
    let (tw, th) = (f64::from(to.0.max(1)), f64::from(to.1.max(1)));
    let mut ch = (th / tw * w).round_ties_even();
    let mut cw = w;
    if ch > h {
        ch = h;
        cw = (tw / th * h).round_ties_even();
    }
    let x0 = ((w - cw) / 2.0).floor();
    let y0 = if bottom {
        h - ch
    } else {
        ((h - ch) / 2.0).floor()
    };
    let (du, dv) = (uv[2] - uv[0], uv[3] - uv[1]);
    let fx = |x: f64| uv[0] + du * (x / w) as f32;
    let fy = |y: f64| uv[1] + dv * (y / h) as f32;
    // При увеличении фон заканчивается чуть раньше края исходного
    // прямоугольника. Вдвое больше — на полтекселя раньше.
    // Для вырезки без растяжки и для уменьшения берётся весь отрезок.
    let span = |src: f64, dst: f64| src - (1.0 - src / dst).max(0.0);
    [fx(x0), fy(y0), fx(x0 + span(cw, tw)), fy(y0 + span(ch, th))]
}

fn quest_margins(r: Rect, (w, h): (i32, i32)) -> [Rect; 4] {
    let dh = (r.h - 707) / 2;
    let panel = |start, end| Rect::new(r.x + 11, r.y + start, r.w - 37, end - start);
    let top = panel(12, 425 + dh);
    let bottom = panel(472 + dh, r.h - 7);
    let left = Rect::new(0, 0, (w - 1920).max(0), h.min(1200));
    let below = Rect::new(0, 1200, w, (h - 1200).max(0));
    [
        top.cut(&left),
        bottom.cut(&left),
        top.cut(&below),
        bottom.cut(&below),
    ]
}

/// Кусок рисунка по одной оси: точки исходной `(от, до)` и место `(от, до)`; исходная в одну точку — повтор строки или
/// столбца.
type Span = ((i32, i32), (i32, i32));

fn splice(src: (i32, i32), dst: (i32, i32), lead: i32, tail: i32) -> [Span; 3] {
    debug_assert_eq!(src.1 - src.0, lead + tail + 1);
    let tail = tail.min(dst.1 - dst.0);
    let end = dst.1 - tail;
    let lead = lead.min(end - dst.0);
    [
        ((src.0, src.0 + lead), (dst.0, dst.0 + lead)),
        ((src.0 + lead, src.0 + lead + 1), (dst.0 + lead, end)),
        ((src.1 - tail, src.1), (end, dst.1)),
    ]
}

/// Картинка `size` из двух полос по высоте, у каждой свои столбцы и строки, — в прямоугольнике от `at`.
fn put_spans(
    out: &mut Vec<Draw>,
    (tex, size): (TexId, (f32, f32)),
    at: (i32, i32),
    clip: &Rect,
    bands: [([Span; 3], [Span; 3]); 2],
) {
    for (cols, rows) in bands {
        for (ys, (y, y1)) in rows {
            for (xs, (x, x1)) in cols {
                let ((l, r), (t, b)) = (span_uv(xs, size.0), span_uv(ys, size.1));
                let place = Rect::new(at.0 + x, at.1 + y, x1 - x, y1 - y);
                push_clipped(out, tex, place, [l, t, r, b], clip, 1.);
            }
        }
    }
}

/// Подложка стиля `2S<n>` (579×707), перестроенная под элемент `w×h`: столбцы и
/// строки двух её окон. Ниже 707 картинка не ужимается: стоит по центру, лишнее обрезает элемент.
fn quest_style_spans((w, h): (i32, i32)) -> [([Span; 3], [Span; 3]); 2] {
    let (wide, tall) = (w.max(579), h.max(707));
    let mid = 500 + (tall - 707) / 2;
    let (x, y) = ((w - wide) / 2, (h - tall) / 2);
    let cols = splice((0, 579), (x, x + wide), 289, 289);
    [
        (cols, splice((0, 500), (y, y + mid), 385, 114)),
        (cols, splice((500, 707), (y + mid, y + tall), 0, 206)),
    ]
}

/// Рамка квеста `2Panel` (1063×768) под элемент `w×h`: верхняя полоса с рамками окон и нижняя
/// с пультом, у каждой свой повторяемый столбец.
fn quest_panel_spans((w, h): (i32, i32)) -> [([Span; 3], [Span; 3]); 2] {
    let mid = 492 + (h - 768) / 2;
    [
        (
            splice((0, 1063), (0, w), 345, 717),
            splice((0, 492), (0, mid), 410, 81),
        ),
        (
            splice((0, 1063), (0, w), 302, 760),
            splice((492, 768), (mid, h), 0, 275),
        ),
    ]
}

/// Точки исходной `from` из `len` — текстурой: повторяемая берётся в середине, без примеси соседней.
fn span_uv((a, b): (i32, i32), len: f32) -> (f32, f32) {
    if b - a == 1 {
        let c = (a as f32 + 0.5) / len;
        (c, c)
    } else {
        (a as f32 / len, b as f32 / len)
    }
}

/// Картинка в прямоугольнике по `KindX`/`KindY`, копии обрезаются видимой областью.
fn put_pic(out: &mut Vec<Draw>, p: &Pic, n: &Node, rect: Rect, uv: [f32; 4]) {
    let (iw, ih) = (p.size.0 as i32, p.size.1 as i32);
    // Зеркало по горизонтали (`MvMirror`): диспетчер ангара.
    let uv = if super::build::yes(n.param("MvMirror")) {
        [uv[2], uv[1], uv[0], uv[3]]
    } else {
        uv
    };
    let kx = n.param("KindX").or(n.param("AlignX")).unwrap_or("Center");
    let ky = n.param("KindY").or(n.param("AlignY")).unwrap_or("Center");
    // Своя яркость `MvAlpha`, иначе `HalfAlpha`.
    let alpha = match n
        .param("MvAlpha")
        .and_then(|v| v.trim().parse::<f32>().ok())
    {
        Some(a) => a.clamp(0.0, 1.0),
        None if super::build::yes(n.param("HalfAlpha")) => 0.5,
        None => 1.0,
    };
    let clip = n.clip.cut(&rect);
    // Растянуть на весь прямоугольник элемента (`MvStretch`).
    if super::build::yes(n.param("MvStretch")) {
        push_clipped(out, p.tex, rect, uv, &clip, alpha);
        return;
    }
    // «Вырезка и растяжка»: кусок с пропорцией прямоугольника по центру картинки
    // растянут на весь прямоугольник — шторки загрузки `Bm.FormLoad2.Shutter*`.
    if super::build::yes(n.param("MvCover")) {
        let uv = cover_uv(uv, (iw, ih), (rect.w, rect.h));
        push_clipped(out, p.tex, rect, uv, &clip, alpha);
        return;
    }
    // Вписать в квадрат `MvFitAny`: длинная сторона — ровно столько (больше или меньше), вторая — `Round(s · короткая /
    // длинная)`, по центру; `KindX = Left`, `KindY = Bottom` — прижатие к
    // краю. `MvShadow = d` — тень силуэтом на `+d,+d` под картинкой.
    if let Some(m) = n
        .param("MvFitAny")
        .and_then(|v| v.trim().parse::<i32>().ok())
    {
        let long = iw.max(ih).max(1);
        let short = |v: i32| (f64::from(m) * f64::from(v) / f64::from(long)).round() as i32;
        let (w, h) = if iw >= ih {
            (m, short(ih))
        } else {
            (short(iw), m)
        };
        let x = match kx.trim() {
            "Left" => rect.x,
            "Right" => rect.x + rect.w - w,
            _ => rect.x + (rect.w - w) / 2,
        };
        let y = match ky.trim() {
            "Top" => rect.y,
            "Bottom" => rect.y + rect.h - h,
            _ => rect.y + (rect.h - h) / 2,
        };
        let dst = Rect::new(x, y, w, h);
        if let Some(d) = n
            .param("MvShadow")
            .and_then(|v| v.trim().parse::<i32>().ok())
            && let Some(shadow) = p.reward_shadow
        {
            push_clipped(out, shadow, Rect::new(x + d, y + d, w, h), uv, &clip, alpha);
        }
        push_clipped(out, p.tex, dst, uv, &clip, alpha);
        return;
    }
    // Вписать в квадрат `MvFit` с сохранением сторон (только уменьшение), по центру: портреты кораблей в ангаре.
    if let Some(dst) = fit_dst(p, n, rect) {
        push_clipped(out, p.tex, dst, uv, &clip, alpha);
        return;
    }
    if super::build::yes(n.param("Cover")) {
        // Центрируем в координатах исходника. Округление высоты уже
        // растянутой картинки сдвигало фон города на полточки.
        let bottom = n.param("Image").is_some_and(|k| k.contains("BKbg"));
        let src = background_uv(uv, (iw, ih), (rect.w, rect.h), bottom);
        push_clipped(out, p.tex, rect, src, &clip, alpha);
        return;
    }
    for x in spots(kx.trim(), rect.x, rect.x + rect.w, iw) {
        for y in spots(ky.trim(), rect.y, rect.y + rect.h, ih) {
            push_clipped(out, p.tex, Rect::new(x, y, iw, ih), uv, &clip, alpha);
        }
    }
}

/// Границы трёх участков общие для отрисовки и попадания мыши.
/// Первые две — в исходнике, третья — начало правого участка от левого края элемента.
pub(super) fn slice_columns(n: &Node, iw: i32) -> Option<(i32, i32, i32)> {
    let cut = super::build::ints(n.param("Slice3")?);
    let [l, r] = *cut.as_slice() else { return None };
    (0 <= l && l < r && r <= iw).then(|| (l, r, n.rect.w - (iw - r)))
}

/// Картинка, растянутая по ширине элемента из трёх частей: `[0, l)` — у левого края, `[r, w)` — у правого, середина
/// `[l, r)` повторяется между ними.
pub(super) fn slice3(out: &mut Vec<Draw>, p: &Pic, n: &Node, (l, r, right): (i32, i32, i32)) {
    let (iw, ih) = (p.size.0 as i32, p.size.1 as i32);
    let (x0, y0) = (n.rect.x, n.rect.y);
    let u = |x: i32| x as f32 / iw.max(1) as f32;
    let right_x = x0 + right;
    push_clipped(
        out,
        p.tex,
        Rect::new(x0, y0, l, ih),
        [0.0, 0.0, u(l), 1.0],
        &n.clip,
        1.0,
    );
    let mid = Rect::new(x0 + l, y0, (right_x - x0 - l).max(0), ih);
    let mut x = mid.x;
    while x < mid.x + mid.w {
        let seg = Rect::new(x, y0, r - l, ih);
        push_clipped(
            out,
            p.tex,
            seg,
            [u(l), 0.0, u(r), 1.0],
            &n.clip.cut(&mid),
            1.0,
        );
        x += (r - l).max(1);
    }
    let rr = Rect::new(right_x, y0, iw - r, ih);
    push_clipped(out, p.tex, rr, [u(r), 0.0, 1.0, 1.0], &n.clip, 1.0);
}

/// Картинка, растянутая по высоте элемента из трёх частей: строки `[0, t)` — у верхнего края, `[b, h)` — у нижнего,
/// полоса `[t, b)` повторяется между ними.
fn vslice3(out: &mut Vec<Draw>, p: &Pic, n: &Node, (t, b): (i32, i32)) {
    let (iw, ih) = (p.size.0 as i32, p.size.1 as i32);
    let (x0, y0, h) = (n.rect.x, n.rect.y, n.rect.h);
    let v = |y: i32| y as f32 / ih.max(1) as f32;
    let bottom_y = y0 + h - (ih - b);
    push_clipped(
        out,
        p.tex,
        Rect::new(x0, y0, iw, t),
        [0.0, 0.0, 1.0, v(t)],
        &n.clip,
        1.0,
    );
    let mid = Rect::new(x0, y0 + t, iw, (bottom_y - y0 - t).max(0));
    let mut y = mid.y;
    while y < mid.y + mid.h {
        let seg = Rect::new(x0, y, iw, b - t);
        push_clipped(
            out,
            p.tex,
            seg,
            [0.0, v(t), 1.0, v(b)],
            &n.clip.cut(&mid),
            1.0,
        );
        y += (b - t).max(1);
    }
    let rb = Rect::new(x0, bottom_y, iw, ih - b);
    push_clipped(out, p.tex, rb, [0.0, v(b), 1.0, 1.0], &n.clip, 1.0);
}

/// Картинка, перестроенная по высоте повтором полос строк: `bands` — `(a, b, n)`
/// по порядку: строки `[a, b)` повторяются, занимая `b − a + n` строк; всё между полосами — 1:1.
fn vrep(out: &mut Vec<Draw>, p: &Pic, n: &Node, bands: &[(i32, i32, i32)]) {
    vrep_cols(out, p, n, (0, p.size.0 as i32), bands);
}

/// [`vrep`] для столбцов `[c0, c1)` картинки (они ложатся в `x + c0`): у рамок настроек своя полоса у каждой группы
/// столбцов.
fn vrep_cols(
    out: &mut Vec<Draw>,
    p: &Pic,
    n: &Node,
    (c0, c1): (i32, i32),
    bands: &[(i32, i32, i32)],
) {
    let (iw, ih) = (p.size.0 as i32, p.size.1 as i32);
    let (c0, c1) = (c0.clamp(0, iw), c1.clamp(0, iw));
    if c1 <= c0 {
        return;
    }
    let (u0, u1) = (c0 as f32 / iw.max(1) as f32, c1 as f32 / iw.max(1) as f32);
    let (x0, mut y, iw) = (n.rect.x + c0, n.rect.y, c1 - c0);
    let v = |r: i32| r as f32 / ih.max(1) as f32;
    let mut src = 0;
    let put = |out: &mut Vec<Draw>, dst: Rect, s0: i32, s1: i32, clip: &Rect| {
        push_clipped(out, p.tex, dst, [u0, v(s0), u1, v(s1)], clip, 1.0);
    };
    for &(a, b, extra) in bands {
        if a < src || b <= a || b > ih {
            break;
        }
        put(out, Rect::new(x0, y, iw, a - src), src, a, &n.clip);
        y += a - src;
        let fill = Rect::new(x0, y, iw, b - a + extra.max(0));
        let clip = n.clip.cut(&fill);
        let mut t = y;
        while t < fill.y + fill.h {
            put(out, Rect::new(x0, t, iw, b - a), a, b, &clip);
            t += b - a;
        }
        y += fill.h;
        src = b;
    }
    put(out, Rect::new(x0, y, iw, ih - src), src, ih, &n.clip);
}

/// Склейка по ширине для строк `[r0, r1)` картинки (они ложатся в `y + r0`): `bands` — `(a, b, n)` по порядку,
/// столбцы `[a, b)` повторяются, занимая `b − a + n` столбцов, всё между полосами — 1:1.
fn hrep_rows(
    out: &mut Vec<Draw>,
    p: &Pic,
    n: &Node,
    (r0, r1): (i32, i32),
    bands: &[(i32, i32, i32)],
) {
    let (iw, ih) = (p.size.0 as i32, p.size.1 as i32);
    let (r0, r1) = (r0.clamp(0, ih), r1.clamp(0, ih));
    if r1 <= r0 {
        return;
    }
    let (v0, v1) = (r0 as f32 / ih.max(1) as f32, r1 as f32 / ih.max(1) as f32);
    let (mut x, y0, h) = (n.rect.x, n.rect.y + r0, r1 - r0);
    let u = |c: i32| c as f32 / iw.max(1) as f32;
    let mut src = 0;
    let put = |out: &mut Vec<Draw>, dst: Rect, s0: i32, s1: i32, clip: &Rect| {
        push_clipped(out, p.tex, dst, [u(s0), v0, u(s1), v1], clip, 1.0);
    };
    for &(a, b, extra) in bands {
        if a < src || b <= a || b > iw {
            break;
        }
        put(out, Rect::new(x, y0, a - src, h), src, a, &n.clip);
        x += a - src;
        let fill = Rect::new(x, y0, b - a + extra.max(0), h);
        let clip = n.clip.cut(&fill);
        let mut t = x;
        while t < fill.x + fill.w {
            put(out, Rect::new(t, y0, b - a, h), a, b, &clip);
            t += b - a;
        }
        x += fill.w;
        src = b;
    }
    put(out, Rect::new(x, y0, iw - src, h), src, iw, &n.clip);
}

/// Группа склейки: диапазон поперёк (столбцы или строки) и полосы повтора `(a, b, n)`.
pub(super) type RepGroup = ((i32, i32), Vec<(i32, i32, i32)>);

/// Группы склейки `"c0,c1:a,b,n,a,b,n|c0,c1:…"` (`MvVRepCols`, `MvHRepRows`): диапазон поперёк и полосы повтора.
pub(super) fn rep_groups(spec: &str) -> Vec<RepGroup> {
    spec.split('|')
        .filter_map(|g| {
            let (range, bands) = g.split_once(':')?;
            let r = super::build::ints(range);
            let b = super::build::ints(bands);
            (r.len() == 2 && b.len().is_multiple_of(3)).then(|| {
                (
                    (r[0], r[1]),
                    b.chunks(3).map(|c| (c[0], c[1], c[2])).collect(),
                )
            })
        })
        .collect()
}

/// Картинка, растянутая по ширине элемента из пяти частей: `[0, l)` — у левого края, `[r, w)` — у правого, середина
/// `[l, r)` — по центру элемента; промежутки залиты столбцами `l − 1` и `r` — точными копиями: оба края текстуры —
/// середина точки столбца, иначе линейная фильтрация подмешивает к краю соседний столбец.
fn slice5(out: &mut Vec<Draw>, p: &Pic, n: &Node, (l, r): (i32, i32)) {
    let (iw, ih) = (p.size.0 as i32, p.size.1 as i32);
    let (x0, y0, w) = (n.rect.x, n.rect.y, n.rect.w);
    let u = |x: i32| x as f32 / iw.max(1) as f32;
    let mid = |x: i32| (x as f32 + 0.5) / iw.max(1) as f32;
    let right_x = x0 + w - (iw - r);
    let cx = x0 + (w - (r - l)) / 2;
    let parts = [
        (Rect::new(x0, y0, l, ih), [0.0, 0.0, u(l), 1.0]),
        (
            Rect::new(x0 + l, y0, cx - x0 - l, ih),
            [mid(l - 1), 0.0, mid(l - 1), 1.0],
        ),
        (Rect::new(cx, y0, r - l, ih), [u(l), 0.0, u(r), 1.0]),
        (
            Rect::new(cx + r - l, y0, right_x - cx - (r - l), ih),
            [mid(r), 0.0, mid(r), 1.0],
        ),
        (Rect::new(right_x, y0, iw - r, ih), [u(r), 0.0, 1.0, 1.0]),
    ];
    for (dst, uv) in parts {
        if dst.w > 0 {
            push_clipped(out, p.tex, dst, uv, &n.clip, 1.0);
        }
    }
}

/// Кэшируем только собственные команды узла. Дети, их порядок и анимации независимы.
/// Снимок узла учитывает и прямые правки параметров из обработчиков и скриптов.
#[derive(Clone, Debug)]
pub(super) struct NodeDraw {
    node: Node,
    clip: Rect,
    generation: u64,
    /// Сглаживание шрифтов в миг рисования: после смены настройки надписи рисуются заново.
    smooth: bool,
    commands: Vec<Draw>,
}

impl Form {
    /// Список рисования всего экрана: от корня, дети — от дальних к ближним; выключенные — нет.
    pub fn draw(&self, res: &mut Res, gfx: &mut Gfx, now_ms: u64) -> Vec<Draw> {
        self.drawn.set(true);
        let mut out = Vec::new();
        if !self.nodes.is_empty() {
            self.draw_node(0, res, gfx, now_ms, &mut out);
        }
        out
    }

    /// Список рисования одного поддерева — первого узла с именем `name` (места и обрезка — по раскладке); нет узла или
    /// он выключен — пусто.
    pub fn draw_named(&self, name: &str, res: &mut Res, gfx: &mut Gfx, now_ms: u64) -> Vec<Draw> {
        self.drawn.set(true);
        let mut out = Vec::new();
        if let Some(id) = self.find(name) {
            self.draw_node(id, res, gfx, now_ms, &mut out);
        }
        out
    }

    fn draw_node(&self, id: NodeId, res: &mut Res, gfx: &mut Gfx, now: u64, out: &mut Vec<Draw>) {
        let n = &self.nodes[id];
        if !n.active || n.clip.empty() && !matches!(n.kind, Kind::Panel) {
            return;
        }
        let parent_clip = n.parent.map_or(n.clip, |p| self.nodes[p].clip);
        let start = out.len();
        let smooth = crate::screens::settings::font_smooth();
        let mut memo = self.memo.borrow_mut();
        // В memo попадают только неподвижные элементы. Загрузившееся
        // изображение меняет generation, замена его ключа меняет сам узел.
        // Повторный поиск картинки нужен лишь при промахе.
        let hit = memo.get(id).and_then(Option::as_ref).is_some_and(|old| {
            let same = old.generation == res.generation && old.smooth == smooth;
            if !same || old.clip != parent_clip || old.node != *n {
                return false;
            }
            out.extend_from_slice(&old.commands);
            true
        });
        if !hit {
            let reusable = match n.kind {
                Kind::Gai => false,
                Kind::Label => !super::build::yes(n.param("MvEdit")),
                Kind::Image => n.param("Image").is_none_or(|s| {
                    let key = key_of(s);
                    res.still(key) || res.still(&screen_key(self.size, key))
                }),
                Kind::Button => button_image(n)
                    .is_none_or(|(_, v)| res.pic(key_of(v)).is_none_or(|p| p.sheet.is_none())),
                _ => true,
            };
            self.draw_element(n, res, gfx, now, out);
            if reusable && res.settled() {
                if memo.len() <= id {
                    memo.resize_with(self.nodes.len(), || None)
                }
                memo[id] = Some(NodeDraw {
                    node: n.clone(),
                    clip: parent_clip,
                    generation: res.generation,
                    smooth,
                    commands: out[start..].to_vec(),
                });
            } else if let Some(old) = memo.get_mut(id) {
                *old = None;
            }
        }
        drop(memo);
        if n.clip.empty() {
            return;
        }
        if n.children.windows(2).all(|pair| {
            self.nodes[pair[0]]
                .depth
                .total_cmp(&self.nodes[pair[1]].depth)
                .is_le()
        }) {
            for &c in n.children.iter().rev() {
                self.draw_node(c, res, gfx, now, out);
            }
        } else {
            for c in self.draw_order(id) {
                self.draw_node(c, res, gfx, now, out);
            }
        }
    }

    fn draw_element(&self, n: &Node, res: &mut Res, gfx: &mut Gfx, now: u64, out: &mut Vec<Draw>) {
        // Заливка элемента цветом `MvFill = r,g,b` под содержимым (поля окна «Присоединиться»).
        let (fill, edge) = frame_colors(n);
        if let Some(b) = fill {
            let c = color(Some(b), [0, 0, 0]);
            let tint = [
                f32::from(c[0]) / 255.0,
                f32::from(c[1]) / 255.0,
                f32::from(c[2]) / 255.0,
                1.0,
            ];
            let clip = n.parent.map_or(n.clip, |p| self.nodes[p].clip);
            push_tinted(out, gfx.white, n.rect, [0.0, 0.0, 1.0, 1.0], &clip, tint);
        }
        match n.kind {
            Kind::Image => self.draw_image(n, res, gfx, now, out),
            Kind::Gai => self.draw_image(n, res, gfx, now, out),
            Kind::Button => self.draw_button(n, res, gfx, now, out),
            Kind::Other(ref k) if k == "ShrLight" => {
                if let Some(a) = shade(n) {
                    let clip = n.parent.map_or(n.clip, |p| self.nodes[p].clip);
                    let uv = [0.0, 0.0, 1.0, 1.0];
                    push_tinted(out, gfx.white, n.rect, uv, &clip, [0.0, 0.0, 0.0, a]);
                }
            }
            Kind::Label if super::build::yes(n.param("MvEdit")) => {
                self.draw_edit(n, res, gfx, now, out)
            }
            Kind::Label => self.draw_label(n, res, gfx, out),
            Kind::Window => self.draw_window(n, res, out),
            // Картинка `Rescale`: вписана в `Size` элемента с сохранением
            // сторон (увеличение и уменьшение) и стоит по центру элемента по обеим осям; остальное место элемента не
            // рисуется. Путь с `|GI` — ресурс GI (тот же поиск картинки по ключу). Фильтр — линейная выборка текстуры. `HalfAlpha` — вполовину прозрачнее (127/255).
            Kind::GraphBuf if n.buf.is_none() && n.param("MvRescale").is_some() => {
                let v = n.param("MvRescale").unwrap_or_default();
                let key = super::layout::key_of(v.trim_end_matches("|GI")).to_string();
                if let Some(p) = res.pic(&key).cloned() {
                    let r = n.rect;
                    let (w, h) = rescaled(p.size, (r.w, r.h));
                    let dst = Rect::new(r.x + r.w / 2 - w / 2, r.y + r.h / 2 - h / 2, w, h);
                    let clip = n.clip.cut(&r);
                    let alpha = if super::build::yes(n.param("HalfAlpha")) {
                        127.0 / 255.0
                    } else {
                        1.0
                    };
                    push_clipped(out, p.tex, dst, frame_uv(&p, 0, false), &clip, alpha);
                }
            }
            Kind::GraphBuf => {
                if let Some((t, (w, h))) = n.buf {
                    let pic = Pic {
                        tex: t,
                        reward_shadow: None,
                        size: (w, h),
                        sheet: None,
                        mask: None,
                    };
                    put_pic(out, &pic, n, n.rect, [0.0, 0.0, 1.0, 1.0]);
                }
            }
            _ => {}
        }
        // Рамка в одну линию цветом `MvBorder = r,g,b` по краю элемента.
        if let Some(b) = edge {
            let c = color(Some(b), [0, 0, 0]);
            let tint = [
                f32::from(c[0]) / 255.0,
                f32::from(c[1]) / 255.0,
                f32::from(c[2]) / 255.0,
                1.0,
            ];
            let r = n.rect;
            let clip = n.parent.map_or(n.clip, |p| self.nodes[p].clip);
            for e in [
                Rect::new(r.x, r.y, r.w, 1),
                Rect::new(r.x, r.y + r.h - 1, r.w, 1),
                Rect::new(r.x, r.y, 1, r.h),
                Rect::new(r.x + r.w - 1, r.y, 1, r.h),
            ] {
                push_tinted(out, gfx.white, e, [0.0, 0.0, 1.0, 1.0], &clip, tint);
            }
        }
    }

    /// `Image` и `GAI`: картинка или кадр анимации; `Stop` — первый кадр.
    fn draw_image(&self, n: &Node, res: &mut Res, gfx: &mut Gfx, now: u64, out: &mut Vec<Draw>) {
        let Some(v) = n.param("Image") else { return };
        let owner = clock_owner(&self.screen, n);
        let (start, t, own_clock) = clock_of(n, now);
        let key = anim_key(n, v, res);
        if key.starts_with("pbuf:") {
            let Some(s) = res.pbuf_sheet(&key) else {
                return;
            };
            let play = !super::build::yes(n.param("Stop"));
            let t = if own_clock && play {
                res.clocks
                    .tick(&owner, &key, now, true, |t| s.step_start(t, 50))
            } else {
                t
            };
            let k = match GaiStep::display(n, &s, now).or_else(|| {
                n.param("MvFrame")
                    .and_then(|v| v.trim().parse::<u32>().ok())
            }) {
                Some(k) => k,
                None if play => s.frame_at(start, t, 50),
                None => start,
            };
            if let Some(p) = res.pbuf_pic(&key, k, gfx) {
                put_pic(out, &p, n, n.rect, [0.0, 0.0, 1.0, 1.0]);
            }
            return;
        }
        // Большой фон — уже вырезанный и растянутый под экран.
        // Перестроенные рамки и подложки — с заново упакованной прозрачностью.
        let shown = if super::build::yes(n.param("MvStretch")) {
            key.clone()
        } else {
            screen_key(self.size, &key)
        };
        let Some(p) = res.pic(&shown).cloned() else {
            return;
        };
        // Большой фон без своей привязки (`Cover`, `MvStretch`): картинка размера экрана `W×H` после вырезки и растяжки
        // встаёт в прямоугольник элемента по `KindX`/`KindY`.
        if p.sheet.is_none()
            && p.size != (self.size.0 as u32, self.size.1 as u32)
            && !super::build::yes(n.param("Cover"))
            && !super::build::yes(n.param("MvStretch"))
            && big_background(&key, (p.size.0 as i32, p.size.1 as i32))
        {
            let (w, h) = self.size;
            let r = n.rect;
            let kx = n.param("KindX").or(n.param("AlignX")).unwrap_or("Center");
            let ky = n.param("KindY").or(n.param("AlignY")).unwrap_or("Center");
            let x = match kx.trim() {
                "Left" => r.x,
                "Right" => r.x + r.w - w,
                _ => r.x + r.w / 2 - w / 2,
            };
            let y = match ky.trim() {
                "Top" => r.y,
                "Bottom" => r.y + r.h - h,
                _ => r.y + r.h / 2 - h / 2,
            };
            let uv = background_uv(
                [0.0, 0.0, 1.0, 1.0],
                (p.size.0 as i32, p.size.1 as i32),
                (w, h),
                key.contains("BKbg"),
            );
            let alpha = if super::build::yes(n.param("HalfAlpha")) {
                0.5
            } else {
                1.0
            };
            push_clipped(
                out,
                p.tex,
                Rect::new(x, y, w, h),
                uv,
                &n.clip.cut(&r),
                alpha,
            );
            return;
        }
        if n.param("MvQuestStyle").is_some() {
            let r = n.rect;
            let spans = quest_style_spans((r.w, r.h));
            put_spans(
                out,
                (p.tex, (579., 707.)),
                (r.x, r.y),
                &n.clip.cut(&r),
                spans,
            );
            if n.param("QuestStyle") == Some("1") && (self.size.0 > 1920 || self.size.1 > 1200) {
                for rect in quest_margins(r, self.size) {
                    if !rect.empty() {
                        push_tinted(
                            out,
                            gfx.white,
                            rect,
                            [0., 0., 1., 1.],
                            &n.clip,
                            [40. / 255., 50. / 255., 40. / 255., 1.],
                        );
                    }
                }
            }
            return;
        }
        if n.param("MvQuestBg").is_some() && p.size == (1920, 1200) {
            // Ободок рисунка входит в фон. При разрешениях выше 1920×1200
            // сохраняем его размер и правую привязку, дополняем только
            // пустые поля фрагментами фона без ободка.
            let (w, h) = (n.rect.w, n.rect.h);
            if w > 1920 {
                push_clipped(
                    out,
                    p.tex,
                    Rect::new(0, 0, w - 1920, h),
                    [0., 0., 0.5, 1.],
                    &n.clip,
                    1.,
                );
            }
            if h > 1200 {
                push_clipped(
                    out,
                    p.tex,
                    Rect::new(w - 1920, 1200, 1920, h - 1200),
                    [0., 0.5, 1., 1.],
                    &n.clip,
                    1.,
                );
            }
        }
        if n.param("MvQuestPanel").is_some() && p.size == (1063, 768) {
            let r = n.rect;
            let spans = quest_panel_spans((r.w, r.h));
            put_spans(out, (p.tex, (1063., 768.)), (r.x, r.y), &n.clip, spans);
            return;
        }
        if let Some(cut) = slice_columns(n, p.size.0 as i32) {
            slice3(out, &p, n, cut);
            return;
        }
        if let Some(cut) = n
            .param("Slice5")
            .map(super::build::ints)
            .filter(|v| v.len() == 2)
        {
            slice5(out, &p, n, (cut[0], cut[1]));
            return;
        }
        if let Some(cut) = n
            .param("VSlice3")
            .map(super::build::ints)
            .filter(|v| v.len() == 2)
        {
            vslice3(out, &p, n, (cut[0], cut[1]));
            return;
        }
        // `MvVRep` = «a,b,n;a,b,n…» — повтор полос строк ([`vrep`]).
        if let Some(spec) = n.param("MvVRep") {
            let bands: Vec<(i32, i32, i32)> = spec
                .split(';')
                .map(super::build::ints)
                .filter(|v| v.len() == 3)
                .map(|v| (v[0], v[1], v[2]))
                .collect();
            vrep(out, &p, n, &bands);
            return;
        }
        if let Some(spec) = n.param("MvVRepCols") {
            for (cols, bands) in rep_groups(spec) {
                vrep_cols(out, &p, n, cols, &bands);
            }
            return;
        }
        if let Some(spec) = n.param("MvHRepRows") {
            for (rows, bands) in rep_groups(spec) {
                hrep_rows(out, &p, n, rows, &bands);
            }
            return;
        }
        let play = !super::build::yes(n.param("Stop"));
        // Свой кадр анимации без проигрывания (`MvFrame`): кольцо врага аркады.
        let fixed = n
            .param("MvFrame")
            .and_then(|v| v.trim().parse::<u32>().ok())
            .zip(p.sheet.as_ref());
        let uv = match (fixed, &p.sheet) {
            (Some((k, s)), _) => s.uv(GaiStep::display(n, s, now).unwrap_or(k)),
            (None, Some(s)) => {
                let s = own_seq(n, s.clone(), res);
                let t = match (play, own_clock) {
                    (false, _) => 0,
                    (true, true) => {
                        let floor = |t| s.step_start(t, 50);
                        res.clocks.tick(&owner, &key, now, true, floor)
                    }
                    (true, false) => t,
                };
                // Стоящая анимация без поставленной позиции — первый кадр файла или своей последовательности.
                if let Some(k) = GaiStep::display(n, &s, now) {
                    s.uv(k)
                } else if !play && cur_frame(n).is_none() && n.param("Frame").is_none() {
                    s.uv(0)
                } else if n.param("MvSeqOf").is_some()
                    && (s.seq.get(s.pos_at(start, t, 50) as usize)).is_some_and(|f| f.0 >= s.n)
                {
                    // Кадра с таким номером в новом файле нет.
                    return;
                } else {
                    s.uv(s.frame_at(start, t, 50))
                }
            }
            (None, None) => [0.0, 0.0, 1.0, 1.0],
        };
        // `MvMass`: мышь попадает только в непрозрачные точки картинки.
        if super::build::yes(n.param("MvMass"))
            && let (Some(m), Some(dst)) = (p.mask.clone(), fit_dst(&p, n, n.rect))
            && let Some(id) = self.nodes.iter().position(|x| std::ptr::eq(x, n))
        {
            self.hits.borrow_mut().insert(id, vec![(dst, m)]);
        }
        put_pic(out, &p, n, n.rect, uv);
    }

    /// Кнопка: картинка по состоянию с запасной; место — `Image…_Pos` (точка в координатах родителя) или
    /// начало кнопки; поверх — подпись.
    fn draw_button(&self, n: &Node, res: &mut Res, gfx: &mut Gfx, now: u64, out: &mut Vec<Draw>) {
        let image = button_image(n);
        // Мигание значка сообщения — непрозрачность только обычной картинки.
        let alpha = match image {
            Some(("ImageNormal", _)) => n
                .param("MvAlpha")
                .and_then(|v| v.trim().parse::<f32>().ok())
                .map_or(1.0, |a| a.clamp(0.0, 1.0)),
            _ => 1.0,
        };
        if let Some((k, v)) = image
            && let Some(p) = res.pic(key_of(v)).cloned()
        {
            // Анимированная картинка состояния идёт со своего кадра: он у каждой свой и при смене состояния стоит.
            let now = match p.sheet.as_ref() {
                Some(s) => {
                    let owner = format!("{}|{}", self.screen, n.name);
                    let at = |t| s.step_start(t, 50);
                    res.clocks.tick(&owner, key_of(v), now, false, at)
                }
                None => 0,
            };
            let pa = n.parent.map_or((0, 0), |q| self.nodes[q].abs);
            let at = n
                .param(&format!("{k}_Pos"))
                .map(super::build::ints)
                .filter(|v| v.len() >= 2)
                .map_or((n.rect.x, n.rect.y), |v| (pa.0 + v[0], pa.1 + v[1]));
            let r = Rect::new(at.0, at.1, p.size.0 as i32, p.size.1 as i32);
            // `KindHit = Graph`: мышь попадает только в непрозрачные точки картинок кнопки —
            // всех её доступных состояний.
            if n.param("KindHit").map(str::trim) == Some("Graph")
                && let Some(id) = self.nodes.iter().position(|x| std::ptr::eq(x, n))
            {
                let mut masks = Vec::new();
                for k in ["ImageNormal", "ImageNormalA", "ImageDown", "ImageDownA"] {
                    let Some(v) = n.param(k) else { continue };
                    let Some(q) = res.pic(key_of(v)) else {
                        continue;
                    };
                    let Some(m) = q.mask.clone() else { continue };
                    let size = q.size;
                    let at = n
                        .param(&format!("{k}_Pos"))
                        .map(super::build::ints)
                        .filter(|v| v.len() >= 2)
                        .map_or((n.rect.x, n.rect.y), |v| (pa.0 + v[0], pa.1 + v[1]));
                    masks.push((Rect::new(at.0, at.1, size.0 as i32, size.1 as i32), m));
                }
                self.hits.borrow_mut().insert(id, masks);
            }
            push_clipped(
                out,
                p.tex,
                r,
                frame_uv(&p, now, true),
                &self.button_clip(n),
                alpha,
            );
        }
        self.draw_caption(n, res, gfx, out);
    }

    /// Картинки кнопки обрезаются только родителем: рамка `.gi` может быть шире `Size`.
    fn button_clip(&self, n: &Node) -> Rect {
        n.parent.map_or(n.clip, |p| self.nodes[p].clip)
    }

    /// Подпись кнопки: текст `Caption`, шрифт, выравнивание Center/CenterEx, цвет по состоянию.
    fn draw_caption(&self, n: &Node, res: &mut Res, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let Some(cap) = n.param("CaptionText").or(n.param("Caption")) else {
            return;
        };
        let c = caption_color(n);
        let look = Look {
            align_x: n
                .param("CaptionAlignX")
                .unwrap_or("Center")
                .trim()
                .to_string(),
            align_y: n
                .param("CaptionAlignY")
                .unwrap_or("CenterEx")
                .trim()
                .to_string(),
            wrap: false,
            color: color(c, [255; 3]),
            shadow: (0, [0; 3]),
            border: (0, [0; 3]),
            origin: Some(n.rect.x),
            pen: None,
        };
        // `CaptionSme`: `x1,y1,x2,y2` — сдвиг подписи у ненажатой и у нажатой кнопки.
        let sme = n
            .param("CaptionSme")
            .map(super::build::ints)
            .unwrap_or_default();
        let k = if n.btn.down { 2 } else { 0 };
        // Скрипт сменил размер показанной кнопки: подпись — в её начале ([`super::redone`]).
        let at = if n.param("MvCapZero").is_some() {
            (0, 0)
        } else {
            (
                sme.get(k).copied().unwrap_or(0),
                sme.get(k + 1).copied().unwrap_or(0),
            )
        };
        let lines = vec![cap.to_string()];
        self.put_text_at(n, res, gfx, out, &lines, &look, at, self.button_clip(n));
    }

    /// При рисовании текста и расстановке ссылок отсчёт должен быть одинаковым.
    pub(crate) fn label_layout(&self, n: &Node) -> Look {
        let mut look = label_look(n);
        if n.name == "TalkText" && matches!(self.screen.as_str(), "Gov" | "RuinsTalk" | "Talk") {
            look.origin = None;
        }
        look
    }

    /// Надпись.
    fn draw_label(&self, n: &Node, res: &mut Res, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let started = gfx.measure();
        let look = self.label_layout(n);
        self.put_text(n, res, gfx, out, &n.text, &look);
        gfx.layout_time(started, true);
    }

    /// Поле ввода: знаки — по одному, без разметки; начало пера —
    /// левый край + 2 или по центру всего текста (`AlignX = Center`), базовая линия `h div 2 − (В↑ + В↓) div 2 + В↑`;
    /// прокрутка за кареткой — знаки до первого видимого не рисуются. Каретка — две линии цвета `CursorColor`
    /// (255,0,0) в столбцах `X`, `X + 1`, от `Y − (В↑ − 1)` на `В↑ + В↓` точек, в фазе «видна» мигания; обрезка — по
    /// родителю: у поля без прокрутки каретка может уйти за край.
    fn draw_edit(&self, n: &Node, res: &mut Res, gfx: &mut Gfx, now: u64, out: &mut Vec<Draw>) {
        let smooth = crate::screens::settings::font_smooth();
        let Some(f) = n
            .param("Font")
            .and_then(|k| res.font(crate::screens::settings::smooth_font(k.trim(), smooth)))
        else {
            return;
        };
        let chars: Vec<char> = n
            .text
            .first()
            .map(|t| t.chars().collect())
            .unwrap_or_default();
        let adv: Vec<i32> = chars
            .iter()
            .map(|&c| f.glyph(c).map_or(0, |g| g.advance()))
            .collect();
        let caret = n
            .param("MvCaret")
            .and_then(|v| v.trim().parse::<usize>().ok())
            .map(|k| k.min(chars.len()));
        let first = match caret {
            Some(k) if super::build::yes(n.param("MvEditScroll")) => {
                super::edit::first_visible(&adv, k, n.rect.w)
            }
            _ => 0,
        };
        let mut look = label_look(n);
        let x0 = match look.align_x.as_str() {
            "Center" => n.rect.w / 2 - adv.iter().sum::<i32>() / 2,
            _ => 2,
        };
        let base = n.rect.h / 2 - (f.up + f.down) / 2 + f.up;
        look.pen = Some((x0, base));
        look.wrap = false;
        let shown: String = chars[first..].iter().collect();
        self.put_text(n, res, gfx, out, &[shown], &look);
        if let Some(k) = caret
            && super::edit::blink_on(now)
        {
            let x = n.rect.x + x0 + adv[first..k.max(first)].iter().sum::<i32>();
            let y = n.rect.y + base - (f.up - 1);
            let c = color(n.param("CursorColor"), [255, 0, 0]);
            let tint = [
                f32::from(c[0]) / 255.0,
                f32::from(c[1]) / 255.0,
                f32::from(c[2]) / 255.0,
                1.0,
            ];
            let clip = n.parent.map_or(n.clip, |p| self.nodes[p].clip);
            push_tinted(
                out,
                gfx.white,
                Rect::new(x, y, 2, f.up + f.down),
                [0.0, 0.0, 1.0, 1.0],
                &clip,
                tint,
            );
        }
    }

    /// Текст в прямоугольнике элемента: картинка надписи из кэша по содержимому.
    fn put_text(
        &self,
        n: &Node,
        res: &mut Res,
        gfx: &mut Gfx,
        out: &mut Vec<Draw>,
        text: &[String],
        look: &Look,
    ) {
        self.put_text_at(n, res, gfx, out, text, look, (0, 0), n.clip);
    }

    /// Текст в прямоугольнике элемента, сдвинутом на `at`, с обрезкой `clip`.
    #[allow(clippy::too_many_arguments)]
    fn put_text_at(
        &self,
        n: &Node,
        res: &mut Res,
        gfx: &mut Gfx,
        out: &mut Vec<Draw>,
        text: &[String],
        look: &Look,
        at: (i32, i32),
        clip: Rect,
    ) {
        let Some(fk) = n.param("Font").map(str::trim) else {
            return;
        };
        let fk = crate::screens::settings::smooth_font(fk, crate::screens::settings::font_smooth());
        let story = super::build::yes(n.param("MvStoryText"));
        // Показанный текст остаётся свёрстанным под прежний размер ([`super::redone`]).
        let (w, h) = n.laid_size();
        if text.iter().all(|t| t.is_empty()) || n.rect.empty() {
            return;
        }
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        (fk, text, look, w, h, story).hash(&mut hash);
        let key = hash.finish();
        if !res.text.contains_key(&key) {
            res.trim_text();
            let t = res.font(fk).map(|f| {
                let render = if story {
                    label::render_story
                } else {
                    label::render
                };
                let im = render(&f, text, look, w, h);
                (gfx.upload(&im), (im.w, im.h))
            });
            res.text.insert(key, t);
        }
        if let Some(Some((t, _))) = res.text.get(&key) {
            let r = Rect::new(n.rect.x + at.0, n.rect.y + at.1, w, h);
            push_clipped(out, *t, r, [0.0, 0.0, 1.0, 1.0], &clip, 1.0);
        }
    }

    /// Окно из девяти частей: углы своим размером, стороны — повтором между углами, середина — заливкой.
    fn draw_window(&self, n: &Node, res: &mut Res, out: &mut Vec<Draw>) {
        // Размер от скрипта частей окна не двигает ([`super::redone`]).
        let (w, h) = n.laid_size();
        let r = Rect::new(n.rect.x, n.rect.y, w, h);
        let mut get = |k: &str| n.param(k).and_then(|v| res.pic(key_of(v)).cloned());
        let (tl, tr, bl, br) = (
            get("ImageTopLeft"),
            get("ImageTopRight"),
            get("ImageBottomLeft"),
            get("ImageBottomRight"),
        );
        let (top, bottom, left, right, tex) = (
            get("ImageTop"),
            get("ImageBottom"),
            get("ImageLeft"),
            get("ImageRight"),
            get("ImageTexture"),
        );
        let sz = |p: &Option<Pic>| {
            p.as_ref()
                .map_or((0, 0), |p| (p.size.0 as i32, p.size.1 as i32))
        };
        let (tlw, tlh) = sz(&tl);
        let (brw, brh) = sz(&br);
        let inner = Rect::new(r.x + tlw, r.y + tlh, r.w - tlw - brw, r.h - tlh - brh);
        let uv = [0.0, 0.0, 1.0, 1.0];
        let mut tile = |p: &Option<Pic>, area: Rect| {
            if let Some(p) = p {
                let (w, h) = (p.size.0 as i32, p.size.1 as i32);
                for x in spots("LeftFill", area.x, area.x + area.w, w) {
                    for y in spots("TopFill", area.y, area.y + area.h, h) {
                        push_clipped(
                            out,
                            p.tex,
                            Rect::new(x, y, w, h),
                            uv,
                            &n.clip.cut(&area),
                            1.0,
                        );
                    }
                }
            }
        };
        let side = (sz(&left).0, sz(&top).1, sz(&right).0, sz(&bottom).1);
        if let Some(area) = window_fill(r, side, (inner.w, inner.h)) {
            tile(&tex, area);
        }
        tile(&top, Rect::new(inner.x, r.y, inner.w, sz(&top).1));
        tile(
            &bottom,
            Rect::new(inner.x, r.y + r.h - sz(&bottom).1, inner.w, sz(&bottom).1),
        );
        tile(&left, Rect::new(r.x, inner.y, sz(&left).0, inner.h));
        tile(
            &right,
            Rect::new(r.x + r.w - sz(&right).0, inner.y, sz(&right).0, inner.h),
        );
        let corners = [
            (tl, r.x, r.y),
            (tr.clone(), r.x + r.w - sz(&tr).0, r.y),
            (bl.clone(), r.x, r.y + r.h - sz(&bl).1),
            (br, r.x + r.w - brw, r.y + r.h - brh),
        ];
        for (p, x, y) in corners {
            if let Some(p) = p {
                let rr = Rect::new(x, y, p.size.0 as i32, p.size.1 as i32);
                push_clipped(out, p.tex, rr, uv, &n.clip, 1.0);
            }
        }
    }
}

/// Все ключи картинок элемента (по состояниям кнопки): проверка данных и предзагрузка разделов планеты.
pub fn image_keys(n: &Node) -> Vec<String> {
    let mut v: Vec<String> = super::layout::BUTTON_IMAGES
        .iter()
        .chain(["Image", "ImageHit", "ImageFirst", "MvImageA", "MvImageD"].iter())
        .chain(
            [
                "ImageTopLeft",
                "ImageTopRight",
                "ImageBottomLeft",
                "ImageBottomRight",
                "ImageTop",
                "ImageBottom",
                "ImageLeft",
                "ImageRight",
                "ImageTexture",
            ]
            .iter(),
        )
        .filter_map(|k| n.param(k).map(|v| key_of(v).to_string()))
        .collect();
    v.dedup();
    v
}

/// Размер картинки `Rescale`: одна сторона равна стороне элемента, другая не больше
/// её; картинка нужного размера не пересчитывается.
pub(crate) fn rescaled(img: (u32, u32), area: (i32, i32)) -> (i32, i32) {
    let (iw, ih) = (img.0.max(1) as f32, img.1.max(1) as f32);
    let k = (area.0 as f32 / iw).min(area.1 as f32 / ih);
    ((iw * k).round() as i32, (ih * k).round() as i32)
}
