//! Всплывающие уведомления о полученных достижениях.
//!
//! Окно — подложка `Bm.FormAchievements.MessageBG` своего размера, картинка достижения в `27,41`, текст справа от неё
//! (`y = 54`, высота 72, обычный жирный, чёрный, по центру). Окна стопкой у правого края (отступ 10) с зазором 10:
//! первое стартует под нижним краем экрана, стопка едет вверх со скоростью 0,07 точки в мс, пока низ последнего окна
//! не встанет в 10 от нижнего края, стоит 2 000 мс и уезжает вниз; ушедшие за край окна удаляются. Новое окно во время
//! показа встаёт под последним и снова пускает стопку вверх. Звука нет; поверх всех экранов.

use crate::forms::{Form, Kind, Rect, SplitNl, res::Res};
use crate::gfx::{Draw, Gfx};

/// Скорость стопки, точек в мс.
const SPEED: f64 = 0.07;
/// Отступ от краёв экрана и зазор между окнами.
const GAP: i32 = 10;
/// Стоянка наверху, мс.
const HOLD_MS: u64 = 2_000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Up,
    Hold(u64),
    Down,
}

/// Движение стопки окон высотой `hs`: верх первого окна `top`.
#[derive(Debug)]
struct Stack {
    hs: Vec<i32>,
    top: f64,
    phase: Phase,
    last: Option<u64>,
}

impl Stack {
    fn new() -> Self {
        Self {
            hs: Vec::new(),
            top: 0.0,
            phase: Phase::Up,
            last: None,
        }
    }

    /// Высота стопки с зазорами.
    fn total(&self) -> f64 {
        let n = self.hs.len() as i32;
        f64::from(self.hs.iter().sum::<i32>() + GAP * (n - 1).max(0))
    }

    /// Новое окно высотой `h` при высоте экрана `screen_h`: под последним, стопка снова едет вверх.
    fn push(&mut self, h: i32, screen_h: i32) {
        if self.hs.is_empty() {
            self.top = f64::from(screen_h + GAP);
        }
        self.hs.push(h);
        self.phase = Phase::Up;
    }

    /// Шаг к часам `now` (мс); итог — верх каждого окна.
    fn tick(&mut self, now: u64, screen_h: i32) -> Vec<i32> {
        let dt = self.last.map_or(0, |l| now.saturating_sub(l)) as f64;
        self.last = Some(now);
        let h = f64::from(screen_h);
        match self.phase {
            Phase::Up => {
                self.top -= SPEED * dt;
                let rest = h - f64::from(GAP) - self.total();
                if self.top <= rest {
                    self.top = rest;
                    self.phase = Phase::Hold(now);
                }
            }
            Phase::Hold(t) => {
                if now.saturating_sub(t) >= HOLD_MS {
                    self.phase = Phase::Down;
                }
            }
            Phase::Down => self.top += SPEED * dt,
        }
        let mut ys = self.ys();
        // Ушедшие за нижний край на пути вниз — снизу стопки.
        while self.phase == Phase::Down && ys.last().is_some_and(|&y| y >= screen_h) {
            ys.pop();
            self.hs.pop();
        }
        if self.hs.is_empty() {
            self.phase = Phase::Up;
        }
        ys
    }

    fn ys(&self) -> Vec<i32> {
        let mut y = self.top;
        self.hs
            .iter()
            .map(|&h| {
                let at = y.round() as i32;
                y += f64::from(h + GAP);
                at
            })
            .collect()
    }
}

/// Очередь уведомлений о достижениях.
pub struct AchToasts {
    stack: Stack,
    /// Окно и его панель.
    wins: Vec<(Form, usize)>,
}

impl Default for AchToasts {
    fn default() -> Self {
        Self {
            stack: Stack::new(),
            wins: Vec::new(),
        }
    }
}

impl AchToasts {
    /// Уведомление о достижении `key` с текстом `text` (с тегами цвета) при экране `size`.
    pub fn push(&mut self, res: &Res, size: (i32, i32), key: &str, text: &str) {
        let wh = |k: &str, d: (i32, i32)| res.frame(k).map_or(d, |r| (r.2 as i32, r.3 as i32));
        let (w, h) = wh("Bm.FormAchievements.MessageBG", (400, 150));
        let icon = format!("Bm.FormAchievements.Img.{key}");
        let (iw, ih) = wh(&icon, (64, 64));
        let mut f = Form::blank("AchievementMessage", size);
        let win = f.add_child(
            0,
            Kind::Panel,
            Rect::new(size.0 - GAP - w, size.1, w, h),
            0.0,
        );
        let image = |f: &mut Form, key: &str, r: Rect, depth: f64| {
            let id = f.add_child(win, Kind::Image, r, depth);
            f.nodes[id].p.insert("Image".into(), format!("GI,{key}"));
        };
        image(
            &mut f,
            "Bm.FormAchievements.MessageBG",
            Rect::new(0, 0, w, h),
            10.0,
        );
        image(&mut f, &icon, Rect::new(27, 41, iw, ih), 5.0);
        let label = f.add_child(
            win,
            Kind::Label,
            Rect::new(27 + iw + 15, 54, w - iw - 57, 72),
            1.0,
        );
        let n = &mut f.nodes[label];
        let text = crate::forms::breaks(text);
        n.text = text.split_nl().map(str::to_string).collect();
        for (k, v) in [
            ("Font", "Font.2NormalBold"),
            ("TextColor", "0,0,0"),
            ("WordWrap", "True"),
            ("AlignX", "Center"),
            ("AlignY", "CenterEx"),
        ] {
            n.p.insert(k.into(), v.into());
        }
        f.relayout();
        self.stack.push(h, size.1);
        self.wins.push((f, win));
    }

    /// Шаг и рисование при экране `size` и часах `now` (мс).
    pub fn draw(&mut self, res: &mut Res, gfx: &mut Gfx, size: (i32, i32), now: u64) -> Vec<Draw> {
        if self.wins.is_empty() {
            return Vec::new();
        }
        let ys = self.stack.tick(now, size.1);
        self.wins.truncate(ys.len());
        let mut out = Vec::new();
        for ((f, win), y) in self.wins.iter_mut().zip(ys) {
            let w = f.nodes[*win].size.0;
            f.size = size;
            f.nodes[0].size = size;
            f.nodes[*win].pos = (size.0 - GAP - w, y);
            f.relayout();
            out.extend(f.draw(res, gfx, now));
        }
        out
    }
}
