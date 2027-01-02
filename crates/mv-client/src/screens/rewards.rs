//! Награды (ордена) корабля:
//! - полоса `RewardsImg` на экране корабля: последние значки из видимых, окно `RewardWnd` при наведении;
//! - экран `ML.Rewards` — сетка подставок `PTable`, значки наград по порядку списка, имя и описание под курсором; у
//!   своего корабля — обмен двух наград местами (щелчок «взять», щелчок по другой) и число видимых `Add` / `Sub`.
//!
//! С экранов сканера (щелчок по полосе цели) и рейтинга (по полосе строки) — только смотреть.
//!
//! Полоса прокрутки сетки — при клетках больше 10: `RectBarY` и `StyleBarY` узла `PTable` (запасной вариант —
//! 450…470 × 10…434 окна, `2V2`). Прокрутка — по точкам: шаг `высота / 50` (кнопки, `↑`/`↓`), страница — высота
//! (дорожка, `PageUp`/`PageDown`), колесо — 5 шагов; кнопки и дорожка — сразу и с повтором, бегунок тащится
//! ([`super::textscroll::Sb`]).
//!
//! Значки полосы — с тенью +2,+2, прижаты влево и вниз. Альфа тени — A div 4.

use crate::forms::{Event, Form, Rect, build, res::Res};

/// Ширина полосы, значок и наибольшее число значков полосы.
const STRIP_W: i32 = 190;
const ICON: i32 = 20;
const STRIP_MAX: usize = 30;
/// Сетка экрана наград: 3 столбца по 140, ряды по 111, видно 4 ряда.
const COLS: usize = 3;
const CELL_W: i32 = 140;
const CELL_H: i32 = 111;
const ROWS_SEEN: usize = 4;
/// Метка узлов полосы прокрутки сетки (`textscroll::bar_styled`).
const SB: &str = "Rewards";
const BAR: (i32, i32, i32, i32) = (450, 10, 470, 434);

/// Картинка награды `n`.
pub fn icon_key(n: u8) -> String {
    format!("Bm.FormRewards.2_{n:02}")
}

/// Чёрная копия значка. Деление до смешения, включая полупрозрачные края.
pub(crate) fn shadow(im: &mut mv_media::Rgba) {
    for px in im.px.as_chunks_mut::<4>().0 {
        *px = [0, 0, 0, px[3] / 4];
    }
}

/// Полоса наград: число видимых `n = min(видимых, длина)`, сколько рисуется `V` и шаг. Рисуются последние `V` из первых
/// `n`; `x = Round(i · шаг)`.
pub fn strip_layout(len: usize, visible: i32) -> (usize, usize, f32) {
    let n = len.min(usize::try_from(visible.max(0)).unwrap_or(0));
    let fit = ((STRIP_W - 2) / ICON) as usize;
    if n <= fit {
        (n, n, ICON as f32)
    } else {
        let v = n.min(STRIP_MAX);
        (n, v, (STRIP_W - 2 - ICON) as f32 / (v - 1) as f32)
    }
}

/// Значок полосы под точкой `x` от левого края полосы: первый `i` с `Round(i · шаг) ≤ x < Round((i + 1) · шаг)`, за
/// краем — последний; номер — в списке наград.
pub fn strip_hit(len: usize, visible: i32, x: i32) -> Option<usize> {
    let (n, v, step) = strip_layout(len, visible);
    if v == 0 || x < 0 {
        return None;
    }
    let k = (0..v)
        .find(|&i| {
            let a = (i as f32 * step).round() as i32;
            let b = ((i + 1) as f32 * step).round() as i32;
            a <= x && x < b
        })
        .unwrap_or(v - 1);
    Some(n - v + k)
}

/// Нарисовать полосу наград в `RewardsImg` формы корабля (нет наград — полоса скрыта).
pub fn fill_strip(f: &mut Form, list: &[u8], visible: i32) {
    f.clear_added("RewardsImg");
    let (n, v, step) = strip_layout(list.len(), visible);
    f.set_active("RewardsImg", n > 0);
    for i in 0..v {
        let x = (i as f32 * step).round() as i32;
        let key = icon_key(list[n - v + i]);
        if let Some(id) = f.add_image("RewardsImg", &key, Rect::new(x, 0, ICON, ICON), 0.0) {
            let p = &mut f.nodes[id].p;
            p.insert("MvFitAny".into(), ICON.to_string());
            p.insert("KindX".into(), "Left".into());
            p.insert("KindY".into(), "Bottom".into());
            p.insert("MvShadow".into(), "2".into());
        }
    }
    f.relayout();
}

/// Окно `RewardWnd` при наведении на полосу: картинка, имя `Reward.<n>.Name` (цветом 57,239,255), текст `.Text`;
/// `None` — окно спрятать. Место — `(ΔW div 2 + 680 − ширина, ΔH div 2 + 160)`, размер — правилом карточки.
pub fn fill_strip_window(
    f: &mut Form,
    reward: Option<u8>,
    lang: &dyn Fn(&str) -> Option<String>,
    measure: &dyn Fn(&str, i32) -> (i32, i32),
) {
    f.clear_added("RewardImage");
    let Some(r) = reward else {
        f.set_active("RewardWnd", false);
        return;
    };
    let name = lang(&format!("Reward.{r}.Name")).unwrap_or_default();
    let text = lang(&format!("Reward.{r}.Text")).unwrap_or_default();
    let (w, h) = super::infoship::std_size(&|tw| {
        let (n, lh) = measure(&text, tw);
        n * lh
    });
    f.set_text("RewardName", &super::infoship::card_name(&name));
    f.resize("RewardName", w - 87, 43);
    f.set_text("RewardText", &text);
    f.move_to("RewardText", 16, 65);
    f.resize("RewardText", w - 28, h - 80);
    if let Some(id) = f.add_image("RewardImage", &icon_key(r), Rect::new(0, 0, 43, 43), 0.0) {
        f.nodes[id].p.insert("MvFitAny".into(), "43".into());
    }
    let (dw, dh) = (f.size.0 - 1024, f.size.1 - 768);
    if let Some(win) = f.find("RewardWnd") {
        f.nodes[win].size = (w, h);
        let pa = f.nodes[win].parent.map_or((0, 0), |p| f.nodes[p].abs);
        f.nodes[win].pos = (dw / 2 + 680 - w - pa.0, dh / 2 + 160 - pa.1);
    }
    f.set_active("RewardWnd", true);
    f.relayout();
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Swap(u32, u32),
    Visible(u32),
    Close,
}

/// Экран `ML.Rewards`.
pub struct RewardsWin {
    pub form: Form,
    list: Vec<u8>,
    visible: i32,
    /// Свой корабль с экрана корабля — можно править.
    own: bool,
    /// Сдвиг сетки, точки, и нажатая часть полосы.
    top: i32,
    sb: super::textscroll::Sb,
    /// Взятая награда (номер в списке) и награда под мышью.
    held: Option<usize>,
    hover: Option<usize>,
    /// Размеры подставки и картинки, когда они известны.
    platform: (i32, i32),
}

impl RewardsWin {
    /// Открыть экран: при видимых 0 у своего корабля число видимых становится длиной списка (команда — в `Out`).
    pub fn open(
        res: &mut Res,
        size: (i32, i32),
        list: &[u8],
        visible: i32,
        own: bool,
    ) -> Option<(Self, Option<Out>)> {
        let mut form = build::build(&res.cfg, "Rewards")?;
        form.layout(size.0, size.1, &|k| res.frame(k));
        let platform = res
            .pic("Bm.FormRewards.2PlatformN")
            .map_or((127, 65), |p| (p.size.0 as i32, p.size.1 as i32));
        let first =
            (own && visible == 0 && !list.is_empty()).then_some(Out::Visible(list.len() as u32));
        let mut w = Self {
            form,
            list: list.to_vec(),
            visible: if visible == 0 {
                list.len() as i32
            } else {
                visible
            },
            own,
            top: 0,
            sb: Default::default(),
            held: None,
            hover: None,
            platform,
        };
        w.fill(res);
        Some((w, first))
    }

    /// Новые данные корабля (ответ сервера): список и видимые.
    pub fn update(&mut self, res: &mut Res, list: &[u8], visible: i32) {
        if self.list != list || self.visible != visible {
            self.list = list.to_vec();
            self.visible = if visible == 0 {
                list.len() as i32
            } else {
                visible
            };
            self.held = self.held.filter(|&i| i < self.list.len());
            self.fill(res);
        }
    }

    fn cells(&self) -> usize {
        let n = self.list.len();
        if n <= 10 { 10 } else { n.div_ceil(COLS) * COLS }
    }

    fn rows(&self) -> usize {
        self.cells().div_ceil(COLS)
    }

    /// Высота видимой части сетки (4 ряда) и шаг прокрутки `высота / 50`.
    const VIEW_H: i32 = ROWS_SEEN as i32 * CELL_H;
    const STEP: i32 = if Self::VIEW_H / 50 > 0 {
        Self::VIEW_H / 50
    } else {
        1
    };

    /// Наибольший сдвиг: все ряды минус видимая часть.
    fn max_top(&self) -> i32 {
        (self.rows() as i32 * CELL_H - Self::VIEW_H).max(0)
    }

    /// Клетки рядов, видимых хотя бы частью при сдвиге `top`.
    fn shown(&self) -> std::ops::Range<usize> {
        let first = (self.top / CELL_H) as usize * COLS;
        let last = ((self.top + Self::VIEW_H - 1) / CELL_H + 1) as usize * COLS;
        first..last.min(self.cells())
    }

    /// Центр (опора) клетки `k` от начала видимой части `PTable` при сдвиге.
    fn anchor(&self, k: usize) -> (i32, i32) {
        let (pw, ph) = self.platform;
        (
            CELL_W * (k % COLS) as i32 + CELL_W - pw / 2,
            CELL_H * (k / COLS) as i32 + CELL_H - ph / 2 - self.top,
        )
    }

    /// Сетка, тексты и кнопки заново.
    fn fill(&mut self, res: &mut Res) {
        let (pw, ph) = self.platform;
        let mut adds: Vec<(String, Rect, f64)> = Vec::new();
        for i in self.shown() {
            let (x, y) = self.anchor(i);
            let pkey = if self.hover == Some(i) {
                "Bm.FormRewards.2PlatformA"
            } else {
                "Bm.FormRewards.2PlatformN"
            };
            adds.push((
                pkey.to_string(),
                Rect::new(x - pw / 2, y - ph / 2, pw, ph),
                1.0,
            ));
            // Значок — опорой «середина низа» в той же точке; взятый — на месте не рисуется.
            if let Some(&r) = self.list.get(i)
                && self.held != Some(i)
            {
                let key = icon_key(r);
                let (iw, ih) = res
                    .pic(&key)
                    .map_or((40, 40), |p| (p.size.0 as i32, p.size.1 as i32));
                adds.push((key, Rect::new(x - iw / 2, y - ih, iw, ih), 0.0));
            }
        }
        let dims = (Self::VIEW_H, self.rows() as i32 * CELL_H, self.top);
        let f = &mut self.form;
        f.clear_added("PTable");
        for (key, r, depth) in &adds {
            f.add_image("PTable", key, *r, *depth);
        }
        // Полоса прокрутки сетки: окно — 4 ряда, содержимое — все ряды, сдвиг — в точках.
        if let Some(id) = f.find("PTable") {
            let node = &f.nodes[id];
            let bar = node
                .param("RectBarY")
                .map(build::ints)
                .filter(|v| v.len() >= 4)
                .map_or(BAR, |v| (v[0], v[1], v[2], v[3]));
            let style = node
                .param("StyleBarY")
                .map(|s| s.trim().trim_start_matches("Style.ScrollBar.").to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "2V2".into());
            if let Some(panel) = node.parent {
                super::textscroll::bar_styled(f, panel, bar, dims, &|k| res.frame(k), SB, &style);
            }
        }
        f.set_text("RewardCount", &self.visible.to_string());
        let n = self.list.len() as i32;
        f.set_disabled("Sub", !self.own || self.visible <= 1);
        f.set_disabled("Add", !self.own || self.visible >= n);
        f.relayout();
        self.info(res);
    }

    /// Имя и описание награды под курсором (`InfoZag`, `Info`); пустая клетка и вне сетки — пусто.
    fn info(&mut self, res: &Res) {
        let r = self.hover.and_then(|i| self.list.get(i).copied());
        let lang = |k: &str| build::lang(&res.cfg, k);
        let (name, text) = match r {
            Some(r) => (
                lang(&format!("Reward.{r}.Name")).unwrap_or_default(),
                lang(&format!("Reward.{r}.Text")).unwrap_or_default(),
            ),
            None => (String::new(), String::new()),
        };
        self.form.set_text("InfoZag", &name);
        self.form.set_text("Info", &text);
    }

    /// Точка экрана в видимой части сетки `PTable`.
    fn over_grid(&self, x: i32, y: i32) -> bool {
        (self.form.find("PTable")).is_some_and(|id| self.form.nodes[id].rect.has(x, y))
    }

    /// Награда, на значке 43×43 которой стоит точка экрана: `x` ±21, `y` −43…−1 от центра подставки. Место взятой
    /// ловит мышь так же.
    fn icon_at(&self, x: i32, y: i32) -> Option<usize> {
        self.reward_by(x, y, &|dx, dy| {
            (-21..=21).contains(&dx) && (-43..=-1).contains(&dy)
        })
    }

    /// Награда под точкой экрана: на подставке или на значке; пустая подставка на мышь не отвечает.
    fn reward_at(&self, x: i32, y: i32) -> Option<usize> {
        let (pw, ph) = self.platform;
        self.icon_at(x, y)
            .or_else(|| self.reward_by(x, y, &|dx, dy| dx.abs() <= pw / 2 && dy.abs() <= ph / 2))
    }

    /// Награда видимой части сетки, у которой точка экрана от центра подставки подходит под `on`.
    fn reward_by(&self, x: i32, y: i32, on: &dyn Fn(i32, i32) -> bool) -> Option<usize> {
        let p = (self.form.find("PTable")).map(|id| self.form.nodes[id].rect)?;
        if !p.has(x, y) {
            return None;
        }
        self.shown().find(|&i| {
            let (ax, ay) = self.anchor(i);
            i < self.list.len() && on(x - p.x - ax, y - p.y - ay)
        })
    }

    /// Наведение: на пустой подставке и между подставками остаётся последняя награда, всё гаснет за сеткой.
    pub fn mouse_move(&mut self, res: &mut Res, x: i32, y: i32) {
        self.form.mouse_move(x, y);
        let h = (self.reward_at(x, y)).or(self.hover.filter(|_| self.over_grid(x, y)));
        if h != self.hover {
            self.hover = h;
            self.fill(res);
        }
    }

    /// Нажатие: часть полосы прокрутки — шаг или страница сразу (дальше — повтор и таскание, [`Self::tick`]); значок
    /// своей награды — взять, обменять, положить обратно.
    pub fn mouse_down(&mut self, res: &mut Res) -> Option<Out> {
        if let Some(d) = self
            .sb
            .down(&self.form, SB, self.top, (Self::STEP, Self::VIEW_H))
        {
            self.scroll_to(res, self.top + d);
            return None;
        }
        self.form.mouse_down();
        // «Больше» и «меньше» видимых слушают «вниз».
        let mut out = None;
        for n in self.form.press_clicks() {
            out = self.step(&n).or(out);
        }
        if out.is_none() && self.form.hover.is_none() {
            out = self.icon_press();
        }
        self.fill(res);
        out
    }

    /// Нажатие на значок награды своего корабля: пустой рукой — взять; с взятой — обмен с этой, а на её же месте —
    /// положить обратно, порядок прежний. Мимо значков — ничего, взятая остаётся на курсоре.
    fn icon_press(&mut self) -> Option<Out> {
        let (x, y) = self.form.mouse;
        let i = self.icon_at(x, y).filter(|_| self.own)?;
        let (sound, out) = match self.held.take() {
            None => {
                self.held = Some(i);
                ("Sound.SlotGet", None)
            }
            Some(h) if h == i => ("Sound.SlotPut", None),
            Some(h) => {
                self.list.swap(h, i);
                ("Sound.SlotPut", Some(Out::Swap(h as u32, i as u32)))
            }
        };
        self.form.events.push(Event::Sound(sound.into()));
        out
    }

    /// Кнопки числа видимых наград.
    fn step(&mut self, name: &str) -> Option<Out> {
        let n = self.list.len() as i32;
        self.visible += match name {
            "Add" if self.own && self.visible < n => 1,
            "Sub" if self.own && self.visible > 1 => -1,
            _ => return None,
        };
        Some(Out::Visible(self.visible as u32))
    }

    /// Кадр: повтор нажатия и таскание бегунка полосы, картинки её частей по состоянию.
    pub fn tick(&mut self, res: &mut Res, now: u64) {
        let dims = (Self::VIEW_H, self.rows() as i32 * CELL_H, self.top);
        if let Some(t) = self
            .sb
            .tick(&self.form, SB, now, dims, (Self::STEP, Self::VIEW_H))
        {
            self.scroll_to(res, t);
        }
        super::textscroll::look(&mut self.form, SB, &self.sb);
    }

    /// Отпускание: кнопки.
    pub fn mouse_up(&mut self, res: &mut Res) -> Option<Out> {
        if self.sb.up() {
            return None;
        }
        self.form.mouse_up();
        let ev = std::mem::take(&mut self.form.events);
        let mut out = None;
        for e in ev {
            match e {
                Event::Click(n) if n == "ButExit" => out = Some(Out::Close),
                Event::Click(_) => {}
                s @ Event::Sound(_) => self.form.events.push(s),
            }
        }
        self.fill(res);
        out
    }

    /// Клавиши: `Esc`, `Enter`, `R` — закрыть; `↑` / `↓` — шаг; `PageUp` / `PageDown` — страница.
    pub fn key(&mut self, res: &mut Res, k: &str) -> Option<Out> {
        match k {
            "Escape" | "Enter" | "r" | "к" => return Some(Out::Close),
            "ArrowUp" => self.scroll_to(res, self.top - Self::STEP),
            "ArrowDown" => self.scroll_to(res, self.top + Self::STEP),
            "PageUp" => self.scroll_to(res, self.top - Self::VIEW_H),
            "PageDown" => self.scroll_to(res, self.top + Self::VIEW_H),
            _ => {}
        }
        None
    }

    /// Колесо — 5 шагов за щелчок колеса.
    pub fn wheel(&mut self, res: &mut Res, lines: f32) {
        self.scroll_to(res, self.top - (lines * 5.0).round() as i32 * Self::STEP);
    }

    /// Сдвиг сетки в пределах `0 … max_top`.
    fn scroll_to(&mut self, res: &mut Res, top: i32) {
        let top = top.clamp(0, self.max_top());
        if top != self.top {
            self.top = top;
            self.fill(res);
        }
    }

    /// Курсор: взятая награда — её значок; над наградой своего корабля — `Take`.
    pub fn cursor(&self) -> Option<String> {
        if let Some(h) = self.held {
            return self.list.get(h).map(|&r| icon_key(r));
        }
        let (x, y) = self.form.mouse;
        (self.own && self.icon_at(x, y).is_some()).then(|| "Take".to_string())
    }
}
