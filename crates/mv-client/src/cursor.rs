//! Курсор игры: картинки `Bm.Cursor.*` с анимацией листа.
//!
//! В окне с живой мышью курсор — системный курсор Windows с картинкой игры: его двигает сама система, без очереди
//! кадров показа. Шаги без рук (`--landed-clicks`, шаги космоса) двигают мышь игры, а не
//! системную, — тогда курсор рисуется в кадре, чтобы снимок показывал его.

use crate::assets::Sheet;
use crate::forms;
use crate::gfx::{Draw, Gfx};
use std::collections::HashMap;
use std::time::Instant;
use winit::event_loop::ActiveEventLoop;
use winit::window::CustomCursor;

/// Кадры одного курсора системными курсорами.
struct Anim {
    frames: Vec<CustomCursor>,
    sheet: Option<Sheet>,
}

pub struct GameCursor {
    res: Option<forms::res::Res>,
    anims: HashMap<String, Option<Anim>>,
    /// Показанный системный курсор: ключ и кадр.
    shown: Option<(String, usize)>,
    /// Системный курсор спрятан (рисуется в кадре или курсора нет).
    hidden: bool,
    blank: Option<CustomCursor>,
    /// Во сколько раз растянут кадр ([`Gfx::stretch_scale`]): картинки сделаны под него.
    scale: f32,
    started: Instant,
}

impl GameCursor {
    pub fn new(res: Option<forms::res::Res>) -> Self {
        Self {
            res,
            anims: HashMap::new(),
            shown: None,
            hidden: false,
            blank: None,
            scale: 1.,
            started: Instant::now(),
        }
    }

    /// Курсор `name` в точке `at` (окно): `soft` — в кадре (`draws`), иначе системным курсором; `None` — курсор
    /// спрятан (игра прячет его сама).
    pub fn put(
        &mut self,
        el: &ActiveEventLoop,
        gfx: &mut Gfx,
        at: Option<(i32, i32)>,
        soft: bool,
        name: &str,
        draws: &mut Vec<Draw>,
    ) {
        let now = self.started.elapsed().as_millis() as u64;
        let Some(res) = self.res.as_mut() else {
            return;
        };
        if soft || !crate::screens::settings::live().system_mouse {
            // Курсор живёт весь запуск — его картинки постоянные, не хозяина-экрана.
            let prev = gfx.set_scope(0);
            res.take_loaded(gfx);
            gfx.set_scope(prev);
            if let Some(at) = at
                && let Some(d) = forms::draw::cursor(res, name, at, now)
            {
                draws.push(d);
            }
            self.set_hidden(el, gfx, true);
            return;
        }
        if at.is_none() {
            self.set_hidden(el, gfx, true);
            return;
        }
        // Кадр растянут на экран — курсор растёт вместе с ним, как при смене режима монитора.
        let scale = gfx.stretch_scale();
        if scale != self.scale {
            self.scale = scale;
            self.anims.clear();
            self.shown = None;
        }
        let (key, sme) = forms::draw::cursor_key(res, name);
        if !self.anims.contains_key(&key) {
            let a = load(el, res, &key, sme, scale);
            self.anims.insert(key.clone(), a);
        }
        let Some(Some(a)) = self.anims.get(&key) else {
            // Картинки нет — остаётся системная стрелка.
            self.set_hidden(el, gfx, false);
            return;
        };
        let f = a
            .sheet
            .as_ref()
            .map_or(0, |s| s.frame_at(0, now, 50) as usize)
            .min(a.frames.len() - 1);
        if self.shown.as_ref() != Some(&(key.clone(), f)) {
            if let Some(w) = gfx.window.as_ref() {
                w.set_cursor(a.frames[f].clone());
            }
            self.shown = Some((key, f));
        }
        self.set_hidden(el, gfx, false);
    }

    fn set_hidden(&mut self, el: &ActiveEventLoop, gfx: &Gfx, hide: bool) {
        if self.hidden == hide {
            return;
        }
        let Some(w) = gfx.window.as_ref() else { return };
        // В Windows winit при сочетании Confined и скрытого курсора запирает
        // мышь в одной точке в центре. После возврата в игру координаты ещё
        // неизвестны, поэтому до первого движения показываем прозрачный курсор.
        if cfg!(windows) {
            if hide {
                let blank = self.blank.get_or_insert_with(|| {
                    let src = CustomCursor::from_rgba(vec![0; 4], 1, 1, 0, 0)
                        .expect("пиксель RGBA с точкой нажатия в начале");
                    el.create_custom_cursor(src)
                });
                w.set_cursor(blank.clone());
                self.shown = None;
            } else if self.shown.is_none() {
                w.set_cursor(winit::window::CursorIcon::Default);
            }
        } else {
            w.set_cursor_visible(!hide);
        }
        self.hidden = hide;
    }
}

/// Картинка курсора в `scale` раз больше: плавно, с учётом прозрачности.
fn scaled(px: Vec<u8>, (w, h): (u32, u32), scale: f32) -> (Vec<u8>, u32, u32) {
    let side = |v: u32| ((v as f32 * scale).round() as u32).clamp(1, 2048);
    let to = (side(w), side(h));
    if to == (w, h) {
        return (px, w, h);
    }
    let axis = |i: u32, from: u32, to: u32| {
        let at = ((i as f32 + 0.5) * from as f32 / to as f32 - 0.5).clamp(0., from as f32 - 1.);
        let a = at as u32;
        (a, (a + 1).min(from - 1), at - a as f32)
    };
    let mut out = Vec::with_capacity((to.0 * to.1 * 4) as usize);
    for y in 0..to.1 {
        let (y0, y1, fy) = axis(y, h, to.1);
        for x in 0..to.0 {
            let (x0, x1, fx) = axis(x, w, to.0);
            let mut sum = [0f32; 4];
            for (cx, cy, k) in [
                (x0, y0, (1. - fx) * (1. - fy)),
                (x1, y0, fx * (1. - fy)),
                (x0, y1, (1. - fx) * fy),
                (x1, y1, fx * fy),
            ] {
                let p = &px[((cy * w + cx) * 4) as usize..][..4];
                let a = f32::from(p[3]) * k;
                for c in 0..3 {
                    sum[c] += f32::from(p[c]) * a;
                }
                sum[3] += a;
            }
            let a = sum[3];
            let colour = |v: f32| if a > 0. { (v / a).round() as u8 } else { 0 };
            out.extend([
                colour(sum[0]),
                colour(sum[1]),
                colour(sum[2]),
                a.round() as u8,
            ]);
        }
    }
    (out, to.0, to.1)
}

/// Кадры картинки `key` системными курсорами; точка курсора — `sme` (сдвиг картинки от точки мыши).
fn load(
    el: &ActiveEventLoop,
    res: &forms::res::Res,
    key: &str,
    sme: (i32, i32),
    scale: f32,
) -> Option<Anim> {
    let (im, sheet) = res.load_now(key)?;
    let (cols, rows, n) = sheet
        .as_ref()
        .map_or((1, 1, 1), |s| (s.cols.max(1), s.rows.max(1), s.n.max(1)));
    let (fw, fh) = (im.w / cols, im.h / rows);
    if fw == 0 || fh == 0 || fw > u32::from(u16::MAX) || fh > u32::from(u16::MAX) {
        return None;
    }
    // Лист мог быть уменьшен против холста — точка курсора в том же масштабе.
    let canvas = sheet.as_ref().map_or((im.w, im.h), |s| s.canvas);
    let hx =
        (i64::from(sme.0) * i64::from(fw) / i64::from(canvas.0.max(1))).clamp(0, i64::from(fw) - 1);
    let hy =
        (i64::from(sme.1) * i64::from(fh) / i64::from(canvas.1.max(1))).clamp(0, i64::from(fh) - 1);
    let mut frames = Vec::new();
    for i in 0..n {
        let (ox, oy) = ((i % cols) * fw, (i / cols) * fh);
        let mut px = Vec::with_capacity((fw * fh * 4) as usize);
        for y in 0..fh {
            let s = (((oy + y) * im.w + ox) * 4) as usize;
            px.extend_from_slice(&im.px[s..s + (fw * 4) as usize]);
        }
        let (px, w, h) = scaled(px, (fw, fh), scale);
        let spot = |v: i64, from: u32, to: u32| {
            (v * i64::from(to) / i64::from(from)).clamp(0, i64::from(to) - 1) as u16
        };
        let (hx, hy) = (spot(hx, fw, w), spot(hy, fh, h));
        let src = CustomCursor::from_rgba(px, w as u16, h as u16, hx, hy).ok()?;
        frames.push(el.create_custom_cursor(src));
    }
    Some(Anim { frames, sheet })
}
