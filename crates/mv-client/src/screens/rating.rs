//! Рейтинг рейнджеров `ML.Rating`: окно поверх экрана игры по `R` и `PM_Quest`. Данные — от
//! сервера (протокол 47): при открытии клиент шлёт `ClientMsg::Rating`, ответ `ServerMsg::Rating` строит таблицу.
//!
//! Таблица: строки по расе пилота (`2Normal<Раса>`, под мышью `2Select<Раса>`, выбранная — раскрытая `2Open<Раса>`
//! с победами, силой и богатством, портретом); сортировка по опыту при открытии, щелчок по заголовку «Имя», «Раса»,
//! «Звание», «Опыт» — тот столбец (тот же — направление наоборот); при открытии выбран свой игрок. Слева — три
//! выдающихся рейнджера: портрет и имя или «пусто», щелчок — выбор в таблице.
//!
//! Раскрытая строка — полоса последних ≤ 8 наград: щелчок — экран наград `ML.Rewards` этого рейнджера, только
//! смотреть. Окно `RewardWnd` у курсора: у награды, значка состояния, «характера» и «Доминаторов» своей строки.
//!
//! Полоса прокрутки таблицы — стиль `2V1` справа от таблицы: стрелки (870, 83) и (870, 550),
//! дорожка и бегунок; нажатие — строка или страница с повтором, бегунок тащится.
//!
//! Под окном видна нижняя панель игрового экрана. Пока открыт рейтинг, панель не получает щелчки мыши.
//! Игра сохраняет изображение первого кадра под окном до его закрытия. Отступы таблицы считаются от надписи,
//! дата — по сроку каждого подчинённого; имена сравниваются без учёта регистра, а не
//! правилами языка Windows. Щелчок вне окна закрывает при настройке `ClickAutoCloseForm` (по умолчанию да).

use crate::forms::{Event, Form, Kind, NodeId, Rect, build, res::Res};
use crate::gfx::{Draw, Gfx};
use mv_proto::{RatingRow, RatingView, ShipId};
use std::cmp::Ordering;

const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
/// Высота строки закрытой и раскрытой (картинки 657×48 и 657×153), высота таблицы.
const ROW_H: i32 = 48;
const OPEN_H: i32 = 153;
const TABLE_H: i32 = 492;
/// Полоса прокрутки таблицы: от окна x 870…887, y 83 (верх стрелки «вверх»)…572 (низ стрелки «вниз»).
const BAR: (i32, i32, i32, i32) = (870, 83, 887, 572);
const SB: &str = "Rt";
/// Полоса силы и богатства: ширина картинки `2Bar`.
const BAR_W: i32 = 203;
const STRIP: Rect = Rect {
    x: 93,
    y: 130,
    w: 92,
    h: 20,
};
const STRIP_MAX: usize = 8;
const STRIP_ICON: i32 = 20;
const STRIP_STEP: i32 = 10;

/// Награды полосы строки: последние ≤ 8 по списку.
pub fn strip_list(r: &RatingRow) -> &[u8] {
    &r.rewards[r.rewards.len().saturating_sub(STRIP_MAX)..]
}

/// Значок полосы под точкой `dx` от левого края полосы (значки внахлёст — сверху лежит правый): номер в
/// [`strip_list`]. Мышь принимает вся полоса: правее последнего значка — последняя награда.
pub fn strip_hit(n: usize, dx: i32) -> Option<usize> {
    if n == 0 || !(0..STRIP.w).contains(&dx) {
        return None;
    }
    Some(((dx / STRIP_STEP) as usize).min(n - 1))
}

/// Что под мышью для окна `RewardWnd`; номер строки — в `view.rows`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tip {
    /// Награда полосы: номер в [`strip_list`] и сама награда.
    Reward(usize, u8),
    Status(usize),
    Character(usize),
    Doms,
}

/// Значок состояния строки: свой игрок, в тюрьме, служит или командует; иначе нет.
fn status_of(r: &RatingRow, me: ShipId) -> Option<&'static str> {
    if r.ship == me {
        Some("2Player")
    } else if r.prison > 0 {
        Some("2Prison")
    } else if r.partner.is_some() || r.commands {
        Some("2Duty")
    } else {
        None
    }
}

/// Фон полосы наград: вертикальный градиент цвета (50, 250, 250), непрозрачность 10…250 сверху вниз.
fn strip_gradient() -> mv_media::Rgba {
    let h = STRIP.h as u32;
    let mut px = Vec::with_capacity(h as usize * 4);
    // Непрозрачность строки `j` — `Round(j/20 · 240) + 10`, 10…238; `Round` — половина к чётному.
    for j in 0..h {
        let a = (f64::from(j) / 20.0 * 240.0).round_ties_even() as u32 + 10;
        px.extend_from_slice(&[50, 250, 250, a as u8]);
    }
    mv_media::Rgba { w: 1, h, px }
}

/// Столбец сортировки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Col {
    Name,
    Race,
    Rank,
    Score,
}

impl Col {
    /// Направление при выборе столбца: имя и раса — по возрастанию, звание и опыт — по убыванию.
    fn first_desc(self) -> bool {
        matches!(self, Col::Rank | Col::Score)
    }

    fn header(self) -> &'static str {
        match self {
            Col::Name => "SortName",
            Col::Race => "SortRace",
            Col::Rank => "SortRank",
            Col::Score => "SortScore",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Close,
}

fn race_name(r: i32) -> &'static str {
    RACES.get(r.max(0) as usize).copied().unwrap_or("People")
}

/// Порядок строк: обход «для каждого i, для каждого j > i: j должен стоять раньше i — обмен»; равные не
/// меняются местами.
pub fn sort_order(rows: &[RatingRow], col: Col, desc: bool) -> Vec<usize> {
    let key = |a: &RatingRow, b: &RatingRow| match col {
        Col::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        Col::Race => a.race.cmp(&b.race),
        Col::Rank => a.rank.cmp(&b.rank),
        Col::Score => a.exp.cmp(&b.exp),
    };
    let before = |a: &RatingRow, b: &RatingRow| {
        let o = key(a, b);
        if desc {
            o == Ordering::Greater
        } else {
            o == Ordering::Less
        }
    };
    let mut o: Vec<usize> = (0..rows.len()).collect();
    for i in 0..o.len() {
        for j in i + 1..o.len() {
            if before(&rows[o[j]], &rows[o[i]]) {
                o.swap(i, j);
            }
        }
    }
    o
}

/// Сдвиг полосы силы или богатства: `x = 1 − Round((1 − д) · (203 div 2))`.
pub fn bar_x(share: f32) -> i32 {
    let d = f64::from(share.clamp(0.0, 1.0));
    1 - ((1.0 - d) * f64::from(BAR_W / 2)).round() as i32
}

pub struct Rating {
    pub form: Form,
    view: RatingView,
    me: ShipId,
    col: Col,
    desc: bool,
    order: Vec<usize>,
    sel: Option<ShipId>,
    /// Кто был выбран при прошлой сортировке по заголовку (до неё — свой игрок): его раскрывает щелчок по заголовку,
    /// когда никто не выбран.
    sorted_sel: ShipId,
    /// Корабли, чей портрет раскрытой строки уже показан серверу: лицо ставится один раз.
    faces_asked: std::collections::BTreeSet<ShipId>,
    top: i32,
    hover: Option<usize>,
    sounds: Vec<String>,
    size: (i32, i32),
    /// Экран наград выбранного рейнджера поверх рейтинга, только смотреть.
    rewards: Option<super::rewards::RewardsWin>,
    /// Что под мышью для окна `RewardWnd`.
    tip: Option<Tip>,
    /// Текущий день — даты контрактов в подсказках.
    day: u32,
    /// Фон полосы наград — картинка в видеопамяти (грузится при первом кадре).
    grad: Option<(crate::gfx::TexId, (u32, u32))>,
    /// Полоса прокрутки таблицы под мышью: нажатая часть, повтор, таскание бегунка.
    sb: super::textscroll::Sb,
}

impl Rating {
    /// Окно на экране `size`; `me` — свой корабль.
    pub fn open(res: &mut Res, size: (i32, i32), me: ShipId) -> Option<Self> {
        let mut form = build::build(&res.cfg, "Rating")?;
        form.layout(size.0, size.1, &|k| res.frame(k));
        form.set_active("BGBuf", false);
        form.set_active("PanelMain", false);
        form.set_active("RewardWnd", false);
        let mut r = Self {
            form,
            view: RatingView::default(),
            me,
            col: Col::Score,
            desc: true,
            order: Vec::new(),
            sel: Some(me),
            sorted_sel: me,
            faces_asked: Default::default(),
            top: 0,
            hover: None,
            sounds: Vec::new(),
            size,
            rewards: None,
            tip: None,
            day: 0,
            grad: None,
            sb: super::textscroll::Sb::default(),
        };
        r.fill(res);
        Some(r)
    }

    /// Данные от сервера: таблица заново, выбран свой игрок (или прежний выбранный, если он есть).
    /// Раскрыта строка рейнджера без лица — серверу «портрет показан»: лицо ставится
    /// при первом показе портрета, по одному разу на корабль.
    pub fn face_wanted(&mut self) -> Option<ShipId> {
        let sel = self.sel?;
        let r = self.view.rows.iter().find(|r| r.ship == sel)?;
        (r.face < 0 && self.faces_asked.insert(sel)).then_some(sel)
    }

    pub fn set_view(&mut self, res: &mut Res, v: RatingView) {
        self.view = v;
        self.order = sort_order(&self.view.rows, self.col, self.desc);
        // Никто не выбран после щелчка по выдающемуся вне рейтинга — так и остаётся.
        if self
            .sel
            .is_some_and(|s| !self.view.rows.iter().any(|r| r.ship == s))
        {
            self.sel = Some(self.me);
        }
        self.fill(res);
        self.show_selected(res);
    }

    fn panel(&self) -> Option<NodeId> {
        self.form.find("PTable")
    }

    /// Высоты строк по текущему порядку.
    fn heights(&self) -> Vec<i32> {
        self.order
            .iter()
            .map(|&i| {
                if Some(self.view.rows[i].ship) == self.sel {
                    OPEN_H
                } else {
                    ROW_H
                }
            })
            .collect()
    }

    fn content_h(&self) -> i32 {
        self.heights().iter().sum()
    }

    /// Выбранная строка — в видимую область.
    fn show_selected(&mut self, res: &mut Res) {
        let Some(k) = self
            .order
            .iter()
            .position(|&i| Some(self.view.rows[i].ship) == self.sel)
        else {
            return;
        };
        let hs = self.heights();
        let y: i32 = hs[..k].iter().sum();
        let h = hs[k];
        if y < self.top {
            self.top = y;
        } else if y + h > self.top + TABLE_H {
            self.top = y + h - TABLE_H;
        }
        self.clamp_top();
        self.fill(res);
    }

    fn clamp_top(&mut self) {
        self.top = self.top.clamp(0, (self.content_h() - TABLE_H).max(0));
    }

    /// Таблица, стрелка сортировки и выдающиеся.
    fn fill(&mut self, res: &mut Res) {
        let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
        let res_ro = &*res;
        let character = |r: &RatingRow| {
            super::pilot::character(
                &mv_proto::PilotInfo {
                    race: r.race,
                    face: r.face,
                    careers: r.careers.clone(),
                    ..Default::default()
                },
                &|k| build::lang(&res_ro.cfg, k),
            )
        };
        let Some(panel) = self.panel() else {
            return;
        };
        let f = &mut self.form;
        f.clear_added_of(panel);
        let w = f.nodes[panel].size.0;
        let mut y = -self.top;
        for (n, &i) in self.order.iter().enumerate() {
            let r = &self.view.rows[i];
            let open = Some(r.ship) == self.sel;
            let h = if open { OPEN_H } else { ROW_H };
            if y + h > 0 && y < TABLE_H {
                let race = race_name(r.race);
                let bg = if open {
                    format!("Bm.FormRating2.2Open{race}")
                } else if self.hover == Some(n) {
                    format!("Bm.FormRating2.2Select{race}")
                } else {
                    format!("Bm.FormRating2.2Normal{race}")
                };
                image(f, panel, Rect::new(0, y, w, h), &bg, 2.0);
                let mine = r.ship == self.me;
                if let Some(s) = status_of(r, self.me) {
                    image(
                        f,
                        panel,
                        Rect::new(77, y + 4, 16, 12),
                        &format!("Bm.FormRating2.{s}"),
                        0.0,
                    );
                }
                label(
                    f,
                    panel,
                    Rect::new(24, y + 16, 45, 17),
                    &(n + 1).to_string(),
                    "Font.2Normal",
                    "Center",
                );
                label(
                    f,
                    panel,
                    Rect::new(73, y + 16, 130, 17),
                    &r.name,
                    "Font.2NormalBold",
                    "Center",
                );
                label(
                    f,
                    panel,
                    Rect::new(215, y + 16, 117, 17),
                    &character(r),
                    "Font.2Normal",
                    "Center",
                );
                image(
                    f,
                    panel,
                    Rect::new(442 + 2, y + 9 + 2, 96, 26),
                    &format!("Bm.FormRating2.2Rank{}", u32::from(r.rank) + 1),
                    0.0,
                );
                label(
                    f,
                    panel,
                    Rect::new(555, y + 16, 75, 17),
                    &r.exp.to_string(),
                    "Font.2NormalBold",
                    "Center",
                );
                if open {
                    open_row(f, panel, y, r, mine, &self.view, &lang);
                    strip(f, panel, y, r, self.grad);
                }
            }
            y += h;
        }
        // Стрелка сортировки — у правого края заголовка столбца.
        let hdr = f
            .find(self.col.header())
            .map(|id| (f.nodes[id].pos, f.nodes[id].size));
        if let (Some(((hx, _), (hw, _))), Some(id)) = (hdr, f.find("SortImage")) {
            let n = &mut f.nodes[id];
            n.pos.0 = hx + hw - n.size.0;
            let key = if self.desc { "2SortUp" } else { "2SortDown" };
            n.p.insert("Image".into(), format!("GI,Bm.FormRating2.{key}"));
        }
        // Выдающиеся: поле галактики — торговец, пират, воин; есть — портрет `<база>i` и имя, нет — «пусто».
        for (id, but, best, who, empty) in [
            (
                self.view.outstanding[2],
                "ButWarior",
                "BestWarrior",
                "Warrior",
                "WariorEmpty",
            ),
            (
                self.view.outstanding[0],
                "ButTrader",
                "BestTrader",
                "Trader",
                "TraderEmpty",
            ),
            (
                self.view.outstanding[1],
                "ButPirate",
                "BestPirate",
                "Pirate",
                "PirateEmpty",
            ),
        ] {
            // Имя, раса и лицо — из строки таблицы, у выдающегося вне рейтинга — отдельно.
            let row = self
                .view
                .rows
                .iter()
                .find(|r| id != 0 && r.ship == id)
                .map(|r| (&r.name, r.race, r.face))
                .or_else(|| {
                    let o = self.view.outside.iter().find(|o| id != 0 && o.0 == id)?;
                    Some((&o.1, o.2, o.3))
                });
            f.set_disabled(but, row.is_none());
            f.set_text(best, &row.map(|r| r.0.clone()).unwrap_or_default());
            f.set_active(empty, row.is_none());
            let face = row.filter(|r| r.2 >= 0);
            if let Some((_, race, n)) = face {
                let key = format!("Bm.Captain.2{}{n}i", race_name(race));
                f.set_image(&format!("{who}CaptainI"), &key);
                // Поверх — анимация `<база>a`.
                let node = format!("{who}CaptainA");
                let image = |f: &Form| {
                    let n = &f.nodes[f.find(&node)?];
                    n.param("Image").map(str::to_string)
                };
                let old = image(f);
                super::pilot::captain_anim(f, &node, &key);
                // Другое лицо — свой случайный кадр ([`Self::start_faces`]). Буфер свой: то же лицо бывает и в раскрытой
                // строке, и у соседа, а кадр у каждого другой.
                let new = image(f);
                if let Some(id) = f.find(&node) {
                    let p = &mut f.nodes[id].p;
                    p.insert("MvBuf".into(), who.into());
                    if old != new {
                        p.remove("MvCurFrame");
                    }
                }
            }
            f.set_active(&format!("{who}CaptainI"), face.is_some());
            f.set_active(&format!("{who}CaptainA"), face.is_some());
        }
        // Полоса прокрутки — справа от таблицы, в окне (родитель таблицы).
        if let Some(win) = f.nodes[panel].parent {
            let content = self
                .order
                .iter()
                .map(|&i| {
                    if Some(self.view.rows[i].ship) == self.sel {
                        OPEN_H
                    } else {
                        ROW_H
                    }
                })
                .sum::<i32>();
            super::textscroll::bar(
                f,
                win,
                BAR,
                super::textscroll::ScrollRange::panel(TABLE_H, content, self.top),
                &|k| res.frame(k),
                SB,
            );
        }
        f.relayout();
    }

    /// Анимации выдающихся начинаются со случайного кадра, у каждого своего; без «Анимации капитанов» — первый
    /// кадр. `rng` — генератор интерфейса.
    pub fn start_faces(&mut self, res: &mut Res, now: u64, rng: &mut u64) {
        for who in ["Warrior", "Trader", "Pirate"] {
            let Some(id) = self.form.find(&format!("{who}CaptainA")) else {
                continue;
            };
            let n = &self.form.nodes[id];
            if !n.active || n.param("Stop").is_some() || n.param("MvCurFrame").is_some() {
                continue;
            }
            if let (_, Some(len)) = crate::forms::draw::gai_pos(&self.form.screen, n, res, now) {
                let k = super::form_sound::rand_below(rng, len);
                let p = &mut self.form.nodes[id].p;
                p.insert("MvCurFrame".into(), format!("{k},{now}"));
            }
        }
    }

    pub fn draw(&mut self, res: &mut Res, gfx: &mut Gfx, now: u64) -> Vec<Draw> {
        if self.grad.is_none() {
            let im = strip_gradient();
            self.grad = Some((gfx.upload(&im), (im.w, im.h)));
            self.fill(res);
        }
        // Полоса прокрутки: повтор нажатия и таскание бегунка, картинки частей по состоянию.
        let content = self.content_h();
        if let Some(t) = self.sb.tick(
            &self.form,
            SB,
            now,
            super::textscroll::ScrollRange::panel(TABLE_H, content, self.top),
            (ROW_H, TABLE_H),
        ) {
            self.top = t;
            self.clamp_top();
            self.fill(res);
        }
        super::textscroll::look(&mut self.form, SB, &self.sb);
        let mut out = self.form.draw(res, gfx, now);
        if let Some(w) = self.rewards.as_mut() {
            w.tick(res, now);
            out.extend(w.form.draw(res, gfx, now));
        }
        out
    }

    /// Звуки кнопок окна и свои (выбор строки — `Sound.ButtonClick`, наведение — `ButtonEnter`).
    pub fn take_sounds(&mut self) -> Vec<String> {
        let mut out = std::mem::take(&mut self.sounds);
        self.form.events.retain(|e| match e {
            Event::Sound(s) => {
                out.push(s.clone());
                false
            }
            Event::Click(_) => true,
        });
        if let Some(w) = self.rewards.as_mut() {
            w.form.events.retain(|e| match e {
                Event::Sound(s) => {
                    out.push(s.clone());
                    false
                }
                Event::Click(_) => true,
            });
        }
        out
    }

    /// Строка таблицы под точкой (номер в порядке).
    fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        let p = self.panel()?;
        let r = self.form.nodes[p].rect;
        if !r.has(x, y) {
            return None;
        }
        let mut at = y - r.y + self.top;
        for (n, h) in self.heights().into_iter().enumerate() {
            if at < h {
                return Some(n);
            }
            at -= h;
        }
        None
    }

    /// Награда полосы выбранной строки под точкой.
    fn strip_at(&self, x: i32, y: i32) -> Option<(usize, u8)> {
        let p = self.panel()?;
        let pr = self.form.nodes[p].rect;
        if !pr.has(x, y) {
            return None;
        }
        let k = self
            .order
            .iter()
            .position(|&i| Some(self.view.rows[i].ship) == self.sel)?;
        let row_y = pr.y - self.top + self.heights()[..k].iter().sum::<i32>();
        let (sx, sy) = (pr.x + STRIP.x, row_y + STRIP.y);
        if y < sy || y >= sy + STRIP.h {
            return None;
        }
        let list = strip_list(&self.view.rows[self.order[k]]);
        strip_hit(list.len(), x - sx).map(|i| (i, list[i]))
    }

    /// Текущий день.
    pub fn set_day(&mut self, day: u32) {
        self.day = day;
    }

    /// Что под точкой для окна `RewardWnd`: награда полосы; значок состояния и «характер» любой строки;
    /// «Доминаторы» своей раскрытой строки.
    fn tip_at(&self, x: i32, y: i32) -> Option<Tip> {
        if let Some((i, r)) = self.strip_at(x, y) {
            return Some(Tip::Reward(i, r));
        }
        let p = self.panel()?;
        let pr = self.form.nodes[p].rect;
        if !pr.has(x, y) {
            return None;
        }
        let dx = x - pr.x;
        let mut ry = pr.y - self.top;
        for (n, h) in self.heights().into_iter().enumerate() {
            let dy = y - ry;
            if (0..h).contains(&dy) {
                let i = self.order[n];
                let r = &self.view.rows[i];
                let inside = |(rx, rr, w, hh): (i32, i32, i32, i32)| {
                    (rx..rx + w).contains(&dx) && (rr..rr + hh).contains(&dy)
                };
                if status_of(r, self.me).is_some() && inside((77, 4, 16, 12)) {
                    return Some(Tip::Status(i));
                }
                if inside((215, 16, 117, 17)) {
                    return Some(Tip::Character(i));
                }
                let open = Some(r.ship) == self.sel;
                if r.ship == self.me && open && inside((322, 77, 94, 24)) {
                    return Some(Tip::Doms);
                }
                return None;
            }
            ry += h;
        }
        None
    }

    /// Подсказка — картинка, имя, текст и строки таблицы «характера».
    fn tip_content(&self, res: &Res, t: Tip) -> TipText {
        let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
        let date = |days: u32| super::space_hud::date(res, self.day + days);
        let rows = &self.view.rows;
        // Подстановки `<Name>`, `<Date>`, `<Planet>`, `<Names>` — жёлтым.
        let yel = |s: &str| format!("<color={YELLOW}>{s}</color>");
        let partner_item = |n: &str, d: u32| {
            lang("FormRating.AddInfoAboutPartner")
                .replace("<Name>", n)
                .replace("<Date>", &date(d))
        };
        match t {
            Tip::Status(i) | Tip::Character(i) => {
                let r = &rows[i];
                let mine = r.ship == self.me;
                // У «характера» тюрьма не показывается: чужие — всегда `PartnerName` и `2DutyB`.
                let (key, pic) = if mine {
                    ("FormRating.PlayerName", "2PlayerB")
                } else if r.prison > 0 && matches!(t, Tip::Status(_)) {
                    ("FormRating.InPrisonName", "2PrisonB")
                } else {
                    ("FormRating.PartnerName", "2DutyB")
                };
                // Имя в заголовке — тоже подстановка, жёлтым.
                let name = lang(key)
                    .replace("<Name>", &yel(&r.name))
                    .replace("<br>", "\n");
                let image = Some(format!("Bm.FormRating2.{pic}"));
                if let Tip::Character(_) = t {
                    let c = |k: usize| r.careers.get(k).map_or(String::new(), |v| v.to_string());
                    // В подсказке характера числа начинаются на 15 точек правее двоеточия (t348p).
                    let table = vec![
                        (lang("FormRating.Rating.Title"), String::new()),
                        (lang("FormRating.Rating.Trader"), c(0)),
                        (lang("FormRating.Rating.Pirate"), c(1)),
                        (lang("FormRating.Rating.Warrior"), c(2)),
                    ];
                    return TipText {
                        image,
                        name,
                        text: String::new(),
                        table,
                        num: (130, false),
                    };
                }
                let text = if mine {
                    let mut names: Vec<String> = r
                        .subordinates
                        .iter()
                        .map(|(n, d)| partner_item(n, *d))
                        .collect();
                    names.extend(self.view.pirate_partners.iter().map(|(n, d)| {
                        lang("FormRating.AddInfoAboutPirate")
                            .replace("<Name>", n)
                            .replace("<Date>", &date(*d))
                    }));
                    // Список пиратов помнит и уволенных: без действующих ведомых его не показывают.
                    let info = if names.is_empty() || !r.commands {
                        lang("FormRating.PlayerPartnerNo")
                    } else {
                        lang("FormRating.PlayerPartnerOk")
                            .replace("<Names>", &yel(&names.join(", ")))
                    };
                    lang("FormRating.PlayerText").replace("<PartnerInfo>", &info)
                } else if r.prison > 0 {
                    // Не на планете — текст пуст.
                    if r.prison_name.is_empty() {
                        String::new()
                    } else {
                        lang("FormRating.InPrisonText").replace("<Planet>", &yel(&r.prison_name))
                    }
                } else {
                    let mut parts = Vec::new();
                    if let Some((_, boss, d)) = &r.partner {
                        let mut l = lang("FormRating.PartnerText")
                            .replace("<Name>", &yel(boss))
                            .replace("<Date>", &yel(&date(*d)));
                        if *d == 0 {
                            l = format!("{l} {}", lang("FormRating.PartnerTextDateEnd"));
                        }
                        parts.push(l);
                    }
                    match r.subordinates.as_slice() {
                        [] => {}
                        [(n, d)] => parts.push(
                            lang("FormRating.PartnerBossOneText")
                                .replace("<Name>", &yel(n))
                                .replace("<Date>", &yel(&date(*d))),
                        ),
                        many => {
                            let names: Vec<String> =
                                many.iter().map(|(n, d)| partner_item(n, *d)).collect();
                            parts.push(
                                lang("FormRating.PartnerBossManyText")
                                    .replace("<Names>", &yel(&names.join(", "))),
                            );
                        }
                    }
                    parts.join("\n")
                };
                TipText {
                    image,
                    name,
                    text,
                    ..TipText::default()
                }
            }
            // Заголовок — свой игрок (`PlayerName`, `2PlayerB`); таблица — «Доминаторы», затем виды в порядке показа
            // 6, 1, 2, 3, 4, 5, 7 (вид 0 — босс — пропускается), число жёлтым с 135 по левому краю.
            Tip::Doms => {
                let me = rows
                    .iter()
                    .find(|r| r.ship == self.me)
                    .map_or("", |r| r.name.as_str());
                let mut table = vec![(lang("FormRating.Dominator"), String::new())];
                table.extend(DOM_ORDER.iter().map(|&k| {
                    (
                        lang(&format!("ShipType.Dominator.Blazer.{k}")),
                        self.view.dom_wins.get(k).copied().unwrap_or(0).to_string(),
                    )
                }));
                TipText {
                    image: Some("Bm.FormRating2.2PlayerB".into()),
                    name: lang("FormRating.PlayerName")
                        .replace("<Name>", &format!("<color={YELLOW}>{me}</color>"))
                        .replace("<br>", "\n"),
                    text: String::new(),
                    table,
                    num: (135, false),
                }
            }
            Tip::Reward(..) => TipText::default(),
        }
    }

    /// Окно `RewardWnd` у курсора: `x = курсор + 100`, `y = max(0, курсор − высота − 20)`; у награды высота — от
    /// прошлой подсказки (размер подгоняется уже после).
    fn tip_window(&mut self, res: &mut Res, x: i32, y: i32) {
        let small = res.font("Font.2Small");
        let measure = |t: &str, w: i32| match &small {
            Some(font) => (crate::forms::label::rows(font, t, w), font.line_height()),
            None => (0, 0),
        };
        let content = match self.tip {
            Some(t @ (Tip::Status(_) | Tip::Character(_) | Tip::Doms)) => {
                Some(self.tip_content(res, t))
            }
            _ => None,
        };
        let f = &mut self.form;
        f.clear_added("RewardWnd");
        let old_h = f.find("RewardWnd").map_or(0, |win| f.nodes[win].size.1);
        let reward = match self.tip {
            Some(Tip::Reward(_, r)) => Some(r),
            _ => None,
        };
        match content {
            Some(c) => fill_tip(f, &c, &measure),
            None => super::rewards::fill_strip_window(
                f,
                reward,
                &|k| build::lang(&res.cfg, k),
                &measure,
            ),
        }
        if self.tip.is_some()
            && let Some(win) = f.find("RewardWnd")
        {
            let h = if reward.is_some() {
                old_h
            } else {
                f.nodes[win].size.1
            };
            let pa = f.nodes[win].parent.map_or((0, 0), |p| f.nodes[p].abs);
            f.nodes[win].pos = (x + 100 - pa.0, (y - h - 20).max(0) - pa.1);
            f.relayout();
        }
    }

    pub fn mouse_move(&mut self, res: &mut Res, x: i32, y: i32) {
        if let Some(w) = self.rewards.as_mut() {
            w.mouse_move(res, x, y);
            return;
        }
        self.form.mouse_move(x, y);
        let t = self.tip_at(x, y);
        // Окно награды ставится при смене награды под мышью и внутри неё за мышью не едет.
        if t != self.tip || matches!(t, Some(t) if !matches!(t, Tip::Reward(..))) {
            self.tip = t;
            self.tip_window(res, x, y);
        }
        let h = self.row_at(x, y);
        if h != self.hover {
            if h.is_some() {
                self.sounds.push("Sound.ButtonEnter".into());
            } else if self.hover.is_some() {
                self.sounds.push("Sound.ButtonLeave".into());
            }
            self.hover = h;
            self.fill(res);
        }
    }

    pub fn mouse_down(&mut self, res: &mut Res) {
        if let Some(w) = self.rewards.as_mut() {
            w.mouse_down(res);
            return;
        }
        if let Some(dy) = self.sb.down(&self.form, SB, self.top, (ROW_H, TABLE_H)) {
            self.top += dy;
            self.clamp_top();
            self.fill(res);
            return;
        }
        self.form.mouse_down();
    }

    /// Экран наград выбранного рейнджера, только смотреть.
    fn open_rewards(&mut self, res: &mut Res) {
        let Some(r) = self.view.rows.iter().find(|r| Some(r.ship) == self.sel) else {
            return;
        };
        let (list, visible) = (r.rewards.clone(), r.rewards_visible);
        if let Some((w, _)) =
            super::rewards::RewardsWin::open(res, self.size, &list, visible, false)
        {
            self.rewards = Some(w);
            self.tip = None;
            self.tip_window(res, 0, 0);
        }
    }

    /// Отпускание: кнопки окна, заголовки, полоса наград, строки, выдающиеся; щелчок вне окна — закрыть.
    pub fn mouse_up(&mut self, res: &mut Res) -> Vec<Out> {
        if let Some(w) = self.rewards.as_mut() {
            if w.mouse_up(res) == Some(super::rewards::Out::Close) {
                self.rewards = None;
            }
            return vec![];
        }
        if self.sb.up() {
            return vec![];
        }
        let (x, y) = self.form.mouse;
        let on_button = self.form.hover.is_some();
        self.form.mouse_up();
        let mut clicks = Vec::new();
        self.form.events.retain(|e| match e {
            Event::Click(n) => {
                clicks.push(n.clone());
                false
            }
            Event::Sound(_) => true,
        });
        for c in &clicks {
            match c.as_str() {
                "ButClose" => return vec![Out::Close],
                "ButWarior" => self.pick(res, self.view.outstanding[2]),
                "ButTrader" => self.pick(res, self.view.outstanding[0]),
                "ButPirate" => self.pick(res, self.view.outstanding[1]),
                _ => {}
            }
        }
        if !clicks.is_empty() {
            return vec![];
        }
        // Заголовки столбцов (по отпусканию левой кнопки).
        let hit = |f: &Form, n: &str| f.find(n).is_some_and(|id| f.nodes[id].rect.has(x, y));
        for col in [Col::Name, Col::Race, Col::Rank, Col::Score] {
            if hit(&self.form, col.header()) {
                self.resort(res, col);
                return vec![];
            }
        }
        if self.strip_at(x, y).is_some() {
            self.sounds.push("Sound.ButtonClick".into());
            self.open_rewards(res);
            return vec![];
        }
        if let Some(n) = self.row_at(x, y) {
            let ship = self.view.rows[self.order[n]].ship;
            self.sounds.push("Sound.ButtonClick".into());
            self.pick(res, ship);
            return vec![];
        }
        // Вне окна — закрыть, если включено «Автозакрытие формы при клике за ее пределами».
        if !on_button && !self.window_has(x, y) && super::settings::live().click_close {
            return vec![Out::Close];
        }
        vec![]
    }

    /// Точка внутри окна рейтинга (картинки `2BG`).
    fn window_has(&self, x: i32, y: i32) -> bool {
        self.form
            .find("ButClose")
            .and_then(|b| self.form.nodes[b].parent)
            .is_some_and(|p| self.form.nodes[p].rect.has(x, y))
    }

    /// Выбрать рейнджера `ship`; его нет в таблице — прежняя строка сворачивается, никто не
    /// выбран.
    fn pick(&mut self, res: &mut Res, ship: ShipId) {
        if ship == 0 {
            return;
        }
        self.sel = self
            .view
            .rows
            .iter()
            .any(|r| r.ship == ship)
            .then_some(ship);
        self.clamp_top();
        if self.sel.is_some() {
            self.show_selected(res);
        } else {
            self.fill(res);
        }
    }

    /// Щелчок по заголовку: тот же столбец — направление наоборот, другой — его направление по умолчанию;
    /// выбранный рейнджер сохраняется, а никто не выбран — раскрывается выбранный при прошлой сортировке.
    fn resort(&mut self, res: &mut Res, col: Col) {
        let sel = self.sel.unwrap_or(self.sorted_sel);
        let sel = if self.view.rows.iter().any(|r| r.ship == sel) {
            sel
        } else {
            self.me
        };
        self.sel = Some(sel);
        self.sorted_sel = sel;
        if col == self.col {
            self.desc = !self.desc;
        } else {
            self.col = col;
            self.desc = col.first_desc();
        }
        self.order = sort_order(&self.view.rows, self.col, self.desc);
        self.show_selected(res);
    }

    /// Колесо — на высоту строки.
    pub fn wheel(&mut self, res: &mut Res, lines: i32) {
        if let Some(w) = self.rewards.as_mut() {
            w.wheel(res, lines as f32);
            return;
        }
        self.top -= lines * ROW_H;
        self.clamp_top();
        self.fill(res);
    }

    /// Клавиши: `R`, `Esc` — закрыть; `↑`/`←`, `↓`/`→` — соседняя строка; `Home`/`End`; `PgUp`/`PgDn`.
    pub fn key(&mut self, res: &mut Res, code: &str) -> Vec<Out> {
        if let Some(w) = self.rewards.as_mut() {
            if w.key(res, code) == Some(super::rewards::Out::Close) {
                self.rewards = None;
            }
            return vec![];
        }
        let k = self
            .order
            .iter()
            .position(|&i| Some(self.view.rows[i].ship) == self.sel);
        let n = self.order.len();
        let go = match code {
            "Escape" | "r" | "к" => return vec![Out::Close],
            "ArrowUp" | "ArrowLeft" => k.map(|k| k.saturating_sub(1)),
            // Никто не выбран — первая строка.
            "ArrowDown" | "ArrowRight" => {
                (n > 0).then(|| k.map_or(0, |k| (k + 1).min(n.saturating_sub(1))))
            }
            "Home" => (n > 0).then_some(0),
            "End" => n.checked_sub(1),
            "PageUp" | "PageDown" => {
                self.top += if code == "PageUp" { -TABLE_H } else { TABLE_H };
                self.clamp_top();
                self.fill(res);
                None
            }
            _ => None,
        };
        if let Some(k) = go {
            let ship = self.view.rows[self.order[k]].ship;
            self.pick(res, ship);
        }
        vec![]
    }
}

/// Раскрытая строка: звание словами, победы, освобождённые системы, сила и богатство, портрет.
fn open_row(
    f: &mut Form,
    panel: NodeId,
    y: i32,
    r: &RatingRow,
    mine: bool,
    v: &RatingView,
    lang: &dyn Fn(&str) -> String,
) {
    let small = "Font.2Small";
    let normal = "Font.2Normal";
    let rank = super::score::RANKS
        .get(usize::from(r.rank))
        .copied()
        .unwrap_or("Rookie");
    label(
        f,
        panel,
        Rect::new(414, y + 39, 150, 30),
        &lang(&format!("Rank.{rank}.Name")),
        small,
        "Center",
    );
    label(
        f,
        panel,
        Rect::new(345, y + 62, 96, 19),
        &format!("{}:", lang("FormRating.Kill")),
        small,
        "Center",
    );
    let (total, pirates, doms) = (r.wins[0], r.wins[1], r.wins[2]);
    let others = total - pirates - doms;
    let special = if mine {
        v.special_wins[0] + v.special_wins[1]
    } else {
        0
    };
    let others_t = if mine {
        format!("{others}/{special}")
    } else {
        others.to_string()
    };
    for (x, w, head, num) in [
        (322, 94, lang("FormRating.Dominator"), doms.to_string()),
        (419, 69, lang("FormRating.Pirate"), pirates.to_string()),
        (490, 69, lang("FormRating.Other"), others_t),
        (
            557,
            74,
            lang("FormRating.KillAllShip"),
            (total + special).to_string(),
        ),
    ] {
        label(
            f,
            panel,
            Rect::new(x, y + 77, w, 24),
            &head,
            normal,
            "Center",
        );
        label(
            f,
            panel,
            Rect::new(x, y + 102, w, 22),
            &num,
            normal,
            "Center",
        );
    }
    label(
        f,
        panel,
        Rect::new(321, y + 126, 300, 22),
        &format!("{}: {}", lang("FormRating.LiberationSystem"), r.wins[3]),
        normal,
        "Center",
    );
    label(
        f,
        panel,
        Rect::new(208, y + 61, 120, 18),
        &lang("FormRating.Strength"),
        normal,
        "Left",
    );
    label(
        f,
        panel,
        Rect::new(208, y + 106, 120, 18),
        &lang("FormRating.Capital"),
        normal,
        "Left",
    );
    for (by, share) in [(83, r.strength), (128, r.wealth)] {
        let bar = f.add_child(panel, Kind::Panel, Rect::new(201, y + by, 103, 11), 1.0);
        image(
            f,
            bar,
            Rect::new(0, 0, 103, 11),
            "Bm.FormRating2.2BarFrame",
            0.0,
        );
        image(
            f,
            bar,
            Rect::new(bar_x(share), 1, BAR_W, 9),
            "Bm.FormRating2.2Bar",
            1.0,
        );
    }
    if r.face >= 0 {
        let key = format!("Bm.Captain.2{}{}i", race_name(r.race), r.face);
        let id = f.add_child(panel, Kind::Image, Rect::new(90, y + 43, 99, 110), 1.0);
        let n = &mut f.nodes[id];
        n.p.insert("Image".into(), format!("GI,{key}"));
        n.p.insert("MvFit".into(), "99".into());
        // Анимация `<база>a` поверх: холст портрета 93×104 — по центру рамки 99×110.
        let (aw, ah) = (93, 104);
        let id = f.add_child(
            panel,
            Kind::Image,
            Rect::new(90 + (99 - aw) / 2, y + 43 + (110 - ah) / 2, aw, ah),
            0.99,
        );
        let base = key.strip_suffix('i').unwrap_or(&key);
        let n = &mut f.nodes[id];
        n.kind = Kind::Gai;
        n.p.insert("Image".into(), format!("GI,{base}a"));
        n.p.insert("PBuf".into(), "True".into());
        n.p.insert("MvCarry".into(), "True".into());
        super::pilot::captain_still(n);
    }
}

/// Жёлтый подстановок и чисел подсказок.
const YELLOW: &str = "255,240,100";

/// Порядок строк видов в подсказке «Доминаторов»: вид 0 (босс) пропускается.
const DOM_ORDER: [usize; 7] = [6, 1, 2, 3, 4, 5, 7];

/// Содержание окна `RewardWnd`.
#[derive(Clone, Debug, Default)]
struct TipText {
    image: Option<String>,
    name: String,
    text: String,
    /// Таблица «характера» и «Доминаторов»: подпись и число; первая строка — заголовок без числа.
    table: Vec<(String, String)>,
    /// Колонка числа: x и «по правому краю».
    num: (i32, bool),
}

/// Окно `RewardWnd` по содержанию: размер — правилом карточки (`infoship::std_size`) по тексту или строкам таблицы;
/// раскладка — как у окна награды (`rewards::fill_strip_window`).
fn fill_tip(f: &mut Form, c: &TipText, measure: &dyn Fn(&str, i32) -> (i32, i32)) {
    f.clear_added("RewardImage");
    let body = if c.table.is_empty() {
        c.text.clone()
    } else {
        c.table
            .iter()
            .map(|(a, _)| a.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let body = super::infoship::plain(&body);
    let (w, h) = super::infoship::simple_size(&|tw| {
        let (n, lh) = measure(&body, tw);
        n * lh
    });
    f.set_text("RewardName", &super::infoship::card_name(&c.name));
    f.resize("RewardName", w - 87, 43);
    f.set_text("RewardText", &c.text);
    f.move_to("RewardText", 16, 65);
    f.resize("RewardText", w - 28, h - 80);
    if let Some(key) = &c.image
        && let Some(id) = f.add_image("RewardImage", key, Rect::new(0, 0, 43, 43), 0.0)
    {
        f.nodes[id].p.insert("MvFitAny".into(), "43".into());
    }
    if !c.table.is_empty()
        && let (Some(win), Some(t)) = (f.find("RewardWnd"), f.find("RewardText"))
    {
        let font = f.nodes[t]
            .p
            .get("Font")
            .cloned()
            .unwrap_or_else(|| "Font.2Small".into());
        let color = f.nodes[t]
            .p
            .get("TextColor")
            .cloned()
            .unwrap_or_else(|| "255,255,255".into());
        let (_, lh) = measure("", 100);
        // Таблица — строки одной надписи RewardText.
        // Высота строки по шрифту, центр по высоте всего блока.
        let lh = lh.max(1);
        // Позиции `<td>`: подпись с 50, `:` с 115, число — с `num.0`.
        let (left, top) = f.nodes[t].pos;
        let top = top + (f.nodes[t].size.1 - lh * c.table.len() as i32) / 2;
        let (nx, right) = c.num;
        let nw = if right {
            (w - left - 16 - nx).max(20)
        } else {
            40
        };
        let colon = ":".to_string();
        for (k, (a, b)) in c.table.iter().enumerate() {
            let y = top + lh * k as i32;
            let label_w = if k == 0 { w - left - 50 - 12 } else { 115 - 50 };
            let mut cells = vec![(Rect::new(50, y, label_w, lh), a, "Left", color.as_str())];
            if k > 0 {
                cells.push((Rect::new(115, y, 10, lh), &colon, "Left", color.as_str()));
                let align = if right { "Right" } else { "Left" };
                cells.push((Rect::new(nx, y, nw, lh), b, align, YELLOW));
            }
            for (mut r, text, align, tc) in cells {
                r.x += left;
                let id = f.add_child(win, Kind::Label, r, 0.0);
                let n = &mut f.nodes[id];
                n.text = vec![text.clone()];
                for (kk, v) in [
                    ("Font", font.as_str()),
                    ("TextColor", tc),
                    // Общая база всех ячеек строки, независимо от высоты букв.
                    ("AlignY", "Top"),
                    ("AlignX", align),
                    ("WordWrap", "False"),
                ] {
                    n.p.insert(kk.into(), v.into());
                }
            }
        }
    }
    if let Some(win) = f.find("RewardWnd") {
        f.nodes[win].size = (w, h);
    }
    f.set_active("RewardWnd", true);
    f.relayout();
}

/// Полоса наград раскрытой строки: фон-градиент и последние ≤ 8 значков, вписанных в 20×20, внахлёст.
fn strip(
    f: &mut Form,
    panel: NodeId,
    y: i32,
    r: &RatingRow,
    grad: Option<(crate::gfx::TexId, (u32, u32))>,
) {
    let list = strip_list(r);
    if list.is_empty() {
        return;
    }
    if let Some(g) = grad {
        let id = f.add_child(
            panel,
            Kind::GraphBuf,
            Rect::new(STRIP.x, y + STRIP.y, STRIP.w, STRIP.h),
            0.5,
        );
        f.nodes[id].buf = Some(g);
    }
    for (i, &n) in list.iter().enumerate() {
        let x = STRIP.x + STRIP_STEP * i as i32;
        let id = f.add_child(
            panel,
            Kind::Image,
            Rect::new(x, y + STRIP.y, STRIP_ICON, STRIP_ICON),
            0.4 - 0.01 * i as f64,
        );
        let node = &mut f.nodes[id];
        node.p.insert(
            "Image".into(),
            format!("GI,{}", super::rewards::icon_key(n)),
        );
        node.p.insert("MvFitAny".into(), STRIP_ICON.to_string());
    }
}

fn image(f: &mut Form, parent: NodeId, r: Rect, key: &str, depth: f64) {
    let id = f.add_child(parent, Kind::Image, r, depth);
    let n = &mut f.nodes[id];
    n.p.insert("Image".into(), format!("GI,{key}"));
    n.p.insert("KindX".into(), "Left".into());
    n.p.insert("KindY".into(), "Top".into());
}

fn label(f: &mut Form, parent: NodeId, r: Rect, text: &str, font: &str, align: &str) {
    let id = f.add_child(parent, Kind::Label, r, 0.0);
    let n = &mut f.nodes[id];
    n.text = vec![text.to_string()];
    for (k, v) in [
        ("Font", font),
        ("TextColor", "0,0,0"),
        ("AlignX", align),
        ("AlignY", "CenterEx"),
        ("WordWrap", "False"),
    ] {
        n.p.insert(k.into(), v.into());
    }
}
