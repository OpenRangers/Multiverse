//! Заполнение формы `ML.EquipmentShop`: сетка ячеек со слоями, разделители, «не по карману»,
//! наведение, строка подсказки и щелчок по ячейке. Данные — [`ShopView`]; откуда они (сервер или пример) — не здесь.
//!
//! Карточка предмета (`PII` / `InfoHull`): строки, эмблема, полоса прочности, серия и схема мест корпуса (протокол 89);
//! метка микромодуля на ячейке — `ItemInfo::mm_icon` (протокол 90).
//!
//! Анимации значков: ячейка под мышью играет свою `…a` по кругу, уход — до конца круга; «показ»
//! — через 100 мс после открытия и потом каждые 3…6 с случайная ячейка крутится до следующего «показа» или до мыши на
//! ячейке; значок `…i` такой ячейки убран до перестройки сетки. Всё — при настройке «Анимация оборудования».
//!
//! Листание поля по столбцу — плавное: цель `round(w · столбец)`, 12 точек каждые 20 мс ([`ShopGrid::page`]).
//!
//! Поле тянется правой кнопкой до границы последнего столбца. Окно-вопрос покупки —
//! [`super::msgbox`], мигание предупреждений при отказе — `PlanetUi`.

use super::shop::{self, HULL, NAME_COLOR};
use crate::assets::Sheet;
use crate::forms::{Form, Kind, NodeId, Rect};
use mv_proto::ItemInfo;

/// Карточки магазина и корабля при выключенных динамических подсказках стоят в левом верхнем углу.
pub(super) fn tip_position(dynamic: bool, at: (i32, i32)) -> (i32, i32) {
    if dynamic { at } else { (10, 10) }
}

/// Что показывает магазин.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShopView {
    pub items: Vec<ItemInfo>,
    pub money: u64,
    pub free: i64,
    pub noted: i64,
    /// Остаточная цена своего корпуса — зачёт при покупке корпуса.
    pub hull_sell: Option<u32>,
    /// Она же для рамки «не по карману»: запрет выброса и привязка корпуса к скрипту зачёт отменяют, а рамку — нет.
    pub hull_left: Option<u32>,
    /// Раса населения 0…4 и пиратская ли планета — узор расы.
    pub race: i32,
    pub pirate: bool,
}

/// Ячейка на форме.
struct Cell {
    item: Option<ItemInfo>,
    panel: NodeId,
    plate: Option<NodeId>,
    border: NodeId,
    /// Значок `…i` и анимация `…a`.
    icon: Option<NodeId>,
    anim: Option<NodeId>,
    /// Анимацию уже останавливали: до новой сборки картинок каждый запуск — ровно один круг.
    once: bool,
}

/// Идущая анимация ячейки: с какого момента; по кругу или последний круг.
struct Play {
    cell: usize,
    t0: u64,
    last: bool,
    /// Остановлена посреди круга: отсчёт переносится на начало текущего круга.
    anchor: bool,
}

/// Срок «показа» анимаций, мс от следующего кадра.
#[derive(Clone, Copy)]
enum Soon {
    /// Назначить заново: мышь ушла с ячейки, предмет куплен.
    After(u64),
    /// Не позже: листание колесом или клавишей.
    Within(u64),
}

/// Срок «показа» после ухода мыши, покупки и листания, мс.
const SHOW_SOON: u64 = 1000;

/// Что сделал щелчок по ячейке.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    /// Мимо ячейки с предметом.
    None,
    /// Вопрос о покупке предмета `id`: текст — [`ShopGrid::question`].
    Ask(u32),
    /// Не хватает денег или места: звук, мигание предупреждений денег и (или) места; у корпуса без
    /// денег — ещё окно «Не хватает N cr» (`short`).
    Refuse {
        sound: &'static str,
        short: Option<u64>,
        money: bool,
        space: bool,
    },
}

/// Сетка магазина на форме.
#[derive(Default)]
pub struct ShopGrid {
    cells: Vec<Cell>,
    hover: Option<usize>,
    view: ShopView,
    /// Вход в магазин или новые сутки: следующее построение — без пустых ячеек на месте купленного. Иначе ячейки прежние.
    pub fresh: bool,
    /// Купленное игроком с последнего построения: только на его месте остаётся пустая ячейка.
    pub bought: Vec<u32>,
    /// Анимации ячеек и время следующего «показа».
    plays: Vec<Play>,
    show_at: u64,
    shown: bool,
    soon: Option<Soon>,
    /// Ячейка, которую крутит «показ», и ячейка под мышью на прошлом кадре.
    demo: Option<usize>,
    over: Option<usize>,
    rng: u64,
    /// Листание: прокрутка поля и её цель, точки; время прошлого шага; ширина столбца, видимых и всех столбцов;
    /// что сдвигается с полем (ячейки и разделители) и их `x` без прокрутки.
    scroll: i32,
    target: i32,
    step_at: u64,
    drag_x: Option<i32>,
    col_w: f64,
    cols: usize,
    all_cols: usize,
    moving: Vec<(NodeId, i32)>,
}

/// Шаг плавного листания поля магазина: точек за такт и такт, мс.
const PAGE_STEP: i32 = 12;
const PAGE_MS: u64 = 20;

/// Рамка картинки по ключу: `(l, t, w, h)`.
pub type Frame<'a> = dyn Fn(&str) -> Option<(i32, i32, u32, u32)> + 'a;

/// Строки текста при ширине `w` и высота строки: `(строк, высота)` — шрифтом `Font.2Small`.
pub type Measure<'a> = dyn Fn(&str, i32) -> (i32, i32) + 'a;

/// Карточка: имена элементов, углы рамки и шаг сторон, поля, держится ли исходная высота, точки веса и цены
/// от нижнего левого угла.
struct Card {
    window: &'static str,
    name: &'static str,
    text: &'static str,
    image: &'static str,
    size: &'static str,
    price: &'static str,
    emblem: &'static str,
    corners: (i32, i32),
    margins: (i32, i32, i32, i32),
    keep_h: Option<i32>,
    size_at: (i32, i32),
    price_at: (i32, i32),
}

const CARD_ITEM: Card = Card {
    window: "PII",
    name: "InfoName",
    text: "InfoText",
    image: "InfoImage",
    size: "InfoSize",
    price: "InfoPrice",
    emblem: "EmRace",
    corners: (118 + 122, 83 + 69),
    margins: (16, 63, 12, 45),
    keep_h: Some(155),
    size_at: (49, 37),
    price_at: (117, 37),
};

/// В ML.Ship и ML.EquipmentShop короткая карточка доходит до стыка углов рамки
/// (двигатель, бак и дроид на Земле, t348p). У InfoItem в космосе своя форма.
const CARD_COMPACT: Card = Card {
    keep_h: None,
    ..CARD_ITEM
};

fn item_frame(screen: &str) -> &'static Card {
    match screen {
        "Ship" | "EquipmentShop" => &CARD_COMPACT,
        _ => &CARD_ITEM,
    }
}

/// Карточка предмета в космосе — окно `InfoItem` формы `ML.StarMap`: рамка `2Item` 243×155, как
/// у `PII`; у корпуса — то же окно (своего `InfoHull` у вида системы нет).
const CARD_SPACE: Card = Card {
    window: "InfoItem",
    name: "InfoItemName",
    text: "InfoItemText",
    image: "InfoItemImage",
    size: "InfoItemSize",
    price: "InfoItemPrice",
    emblem: "InfoItemEmRace",
    ..CARD_ITEM
};

const CARD_HULL: Card = Card {
    window: "InfoHull",
    name: "InfoHullName",
    text: "InfoHullText",
    image: "InfoHullImage",
    size: "InfoHullSize",
    price: "InfoHullPrice",
    emblem: "InfoHullEmRace",
    corners: (265 + 67, 93 + 72),
    margins: (106, 63, 12, 45),
    keep_h: None,
    size_at: (167, 34),
    price_at: (237, 34),
};

/// Значки схемы мест корпуса.
const HULL_SCHEME: [&str; 17] = [
    "InfoHull_W1",
    "InfoHull_W2",
    "InfoHull_W3",
    "InfoHull_W4",
    "InfoHull_W5",
    "InfoHull_A1",
    "InfoHull_A2",
    "InfoHull_A3",
    "InfoHull_A4",
    "InfoHull_Engine",
    "InfoHull_FuelTanks",
    "InfoHull_Scaner",
    "InfoHull_Radar",
    "InfoHull_RepairRobot",
    "InfoHull_CargoHook",
    "InfoHull_DefGenerator",
    "InfoHull_Forsage",
];

/// Целевое отношение сторон карточки.
const CARD_RATIO: f64 = 1.623_036_6;

/// Размер карточки: наименьший по рамке; текст переносится по ширине без полей, окно — текст и поля;
/// высота — не меньше исходной (у `PII`); округление до шага сторон 3; затем ширина или высота растут на 10, пока
/// отношение не ближе 0,1 к цели. `text_h(w)` — высота текста при ширине `w`.
fn card_size(k: &Card, text_h: &dyn Fn(i32) -> i32) -> (i32, i32) {
    let round = |v: i32, c: i32| c + ((v - c).max(0) + 2) / 3 * 3;
    let (mut cw, mut ch) = k.corners;
    let mut out = k.corners;
    for _ in 0..100 {
        let w = round(cw.max(k.margins.0 + k.margins.2), k.corners.0);
        // PII: над и под строками ещё по две точки. На границе отношения
        // сторон они меняют и ширину рамки.
        let padding = match k.window {
            "PII" => 4,
            // У корпуса под последней строкой остаётся ещё один шаг рамки.
            "InfoHull" => 3,
            _ => 0,
        };
        let th = text_h(w - k.margins.0 - k.margins.2) + padding;
        let h = round(
            ch.max(th + k.margins.1 + k.margins.3)
                .max(k.keep_h.unwrap_or(0)),
            k.corners.1,
        );
        out = (w, h);
        let r = f64::from(w) / f64::from(h);
        if r < CARD_RATIO - 0.1 {
            cw += 10;
        } else if k.window != CARD_HULL.window && r > CARD_RATIO + 0.1 {
            // Ширину корпуса уже задаёт схема слотов. Не растягивать его по высоте ради пропорций предмета.
            ch += 10;
        } else {
            break;
        }
    }
    out
}

/// Высота ячейки: поле 328 на 4 строки.
const CELL_H: f64 = 82.0;

/// Режим «планета» магазина: кнопки планеты, фон города (как у торговли), узор расы — у пеленгов, людей,
/// фэян и гаалов, у малоков и пиратов его нет; фона военной базы нет.
pub fn planet_mode(f: &mut Form, v: &ShopView) {
    const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
    let race = RACES
        .get(v.race.max(0) as usize)
        .copied()
        .unwrap_or("People");
    f.set_active("PanelPlanet", true);
    f.set_active("PanelRuins", false);
    let bg = if v.pirate {
        format!("Bm.City.{race}Pirate")
    } else {
        format!("Bm.City.{race}")
    };
    f.set_image("BGCity", &bg);
    f.set_active("BGCity", true);
    f.set_active("BGCity2", false);
    let pattern = (1..=4).contains(&v.race) && !v.pirate;
    if pattern {
        f.set_image("BGImageRace", &format!("Bm.FormShop2.2{race}"));
    }
    f.set_active("BGImageRace", pattern);
}

pub fn demo() -> ShopView {
    let it = |id, kind, tech, maker, price, size| ItemInfo {
        id,
        kind,
        size,
        tech,
        maker,
        price,
        installed: false,
        broken: false,
        condition: 100.0,
        weapon: None,
        sell: None,
        repair: None,
        ..Default::default()
    };
    ShopView {
        items: vec![
            it(1, HULL, 3, 2, 21_400, 420),
            it(2, 43, 2, 2, 1_850, 25),
            it(3, 44, 3, 1, 4_900, 40),
            it(4, 45, 1, 3, 1_200, 14),
            it(5, 46, 2, 2, 2_300, 18),
            it(6, 47, 4, 4, 6_700, 30),
            it(7, 48, 1, 2, 900, 12),
            it(8, 49, 5, 5, 31_000, 35),
            it(9, 50, 1, 2, 2_340, 20),
            it(10, 52, 2, 1, 5_100, 28),
            it(11, 55, 3, 3, 9_800, 45),
            it(12, 61, 4, 2, 17_600, 60),
        ],
        money: 12_480,
        free: 120,
        noted: 120,
        hull_sell: Some(9_000),
        hull_left: Some(9_000),
        race: 2,
        pirate: false,
    }
}

/// Картинка-ребёнок узла `parent` по ключу CacheData, по центру своего прямоугольника.
fn image(f: &mut Form, parent: NodeId, key: &str, r: Rect, depth: f64) -> NodeId {
    let id = f.add_child(parent, Kind::Image, r, depth);
    f.nodes[id].p.insert("Image".into(), format!("GI,{key}"));
    id
}

impl ShopGrid {
    /// Прежняя раскладка ячеек для набора `v` — перестройка экрана, возврат с экрана корабля. `None` — раскладывать
    /// заново: сутки другие, в магазин лёг новый предмет (продажа) или пропал не купленный игроком (скрипт).
    fn kept(&self, v: &ShopView, cols: usize) -> Option<Vec<Option<ItemInfo>>> {
        if self.fresh || self.cells.is_empty() || self.cols != cols {
            return None;
        }
        let was: Vec<Option<u32>> = (self.cells.iter())
            .map(|c| c.item.as_ref().map(|i| i.id))
            .collect();
        let new = |id: u32| v.items.iter().find(|i| i.id == id);
        let same = v.items.iter().all(|i| was.contains(&Some(i.id)))
            && (was.iter().flatten()).all(|&id| new(id).is_some() || self.bought.contains(&id));
        same.then(|| was.iter().map(|id| id.and_then(new).cloned()).collect())
    }

    /// Построить сетку заново: открытие экрана, смена дня, новый набор магазина.
    pub fn build(&mut self, f: &mut Form, v: &ShopView, frame: &dyn Fn(&str) -> bool) {
        let cols = shop::visible_cols(f.size.0);
        let list = self
            .kept(v, cols)
            .unwrap_or_else(|| shop::cells(&v.items, cols));
        self.fresh = false;
        self.bought.clear();
        self.view = v.clone();
        self.hover = None;
        self.cells.clear();
        self.plays.clear();
        (self.soon, self.demo, self.over) = (None, None, None);
        // Новая форма — «показ» через 100 мс; сетка перестроена на открытом экране (сутки) — назначенный раньше остаётся,
        // без него — через 3…6 с.
        if f.find("ShopCell0").is_none() {
            self.show_at = 0;
            self.shown = false;
        }
        // Чужие изменения магазина и непрерывные сутки не сбивают прокрутку.
        self.drag_x = None;
        self.moving.clear();
        f.clear_added("PanelGoods");
        let Some(goods) = f.find("PanelGoods") else {
            return;
        };
        let w = f64::from(f.nodes[goods].size.0) / cols as f64;
        let total = list.len();
        (self.col_w, self.cols, self.all_cols) = (w, cols, total / 4);
        let end = self.scroll_end();
        self.scroll = self.scroll.min(end);
        self.target = self.target.min(end);
        for (i, item) in list.into_iter().enumerate() {
            let (x, y) = shop::place(i, total);
            let r = Rect::new(
                (x as f64 * w).round() as i32,
                (y as f64 * CELL_H).round() as i32,
                w as i32,
                CELL_H as i32,
            );
            let panel = f.add_child(goods, Kind::Panel, r, 3.0);
            f.nodes[panel].name = format!("ShopCell{i}");
            self.moving.push((panel, r.x));
            let full = Rect::new(0, 0, r.w, r.h);
            // Слои ячейки: плашка, кольцо, шкала (глубина 3, позже созданный — ниже), значок (2).
            let plate = item
                .as_ref()
                .map(|_| image(f, panel, "Bm.FormShop2.2SlotN", full, 3.0));
            let border = image(f, panel, "Bm.FormShop2.2SlotBorderN", full, 3.0);
            let (mut icon, mut anim) = (None, None);
            if let Some(it) = &item {
                if let Some(k) = shop::level_key(it) {
                    image(f, panel, &k, full, 3.0);
                }
                // Значок: элемент `(w − 10) × h` от левого края ячейки, картинка по его центру — на 5 точек левее
                // центра ячейки.
                if let Some(base) = shop::icon_key(it)
                    && frame(&format!("{base}i"))
                {
                    let at = Rect::new(0, 0, r.w - 10, r.h);
                    icon = Some(image(f, panel, &format!("{base}i"), at, 2.0));
                    // Анимация `…a` — там же, выключена до наведения или «показа».
                    let a = image(f, panel, &format!("{base}a"), at, 2.0);
                    f.nodes[a].kind = Kind::Gai;
                    f.nodes[a].p.insert("MvFrame".into(), "0".into());
                    f.nodes[a].active = false;
                    anim = Some(a);
                }
                // Микромодуль: `<модуль>Set` своим размером в точке ячейки (+5, +45), глубина 0.
                if let Some(k) = it.mm_icon.as_deref().filter(|k| frame(k)) {
                    let id = image(f, panel, k, Rect::new(5, 45, r.w - 5, r.h - 45), 0.0);
                    f.nodes[id].p.insert("KindX".into(), "Left".into());
                    f.nodes[id].p.insert("KindY".into(), "Top".into());
                }
            }
            self.cells.push(Cell {
                item,
                panel,
                plate,
                border,
                icon,
                anim,
                once: false,
            });
        }
        // Разделители столбцов: `2Line` 25×299 под ячейками, середина — в `round(I·w)`, верх — 15.
        for col in 1..total / 4 {
            let x = (col as f64 * w).round() as i32;
            let line = image(
                f,
                goods,
                "Bm.FormShop2.2Line",
                Rect::new(x - 12, 15, 25, 299),
                4.0,
            );
            self.moving.push((line, x - 12));
        }
        // Листание: при видимых всех столбцах обе стрелки недоступны и не видны.
        self.mark_unaffordable(f);
        self.position_cells(f);
    }

    /// Кольцо `2SlotBorderH` у предметов не по карману: при построении и после каждой покупки.
    fn mark_unaffordable(&self, f: &mut Form) {
        let v = &self.view;
        for c in &self.cells {
            let poor = c
                .item
                .as_ref()
                .is_some_and(|it| shop::unaffordable(it, v.money, v.free, v.hull_left));
            let key = if poor { "2SlotBorderH" } else { "2SlotBorderN" };
            f.nodes[c.border]
                .p
                .insert("Image".into(), format!("GI,Bm.FormShop2.{key}"));
        }
    }

    /// Новые данные игрока без перестройки: купленный предмет оставляет пустую ячейку на месте, сетка не
    /// сдвигается. `false` — набор поменялся иначе (смена дня, обновление магазина): сетку надо строить заново.
    pub fn sync(&mut self, f: &mut Form, v: &ShopView) -> bool {
        let shown: Vec<u32> = self
            .cells
            .iter()
            .filter_map(|c| c.item.as_ref().map(|i| i.id))
            .collect();
        if self.fresh || v.items.iter().any(|i| !shown.contains(&i.id)) {
            return false;
        }
        for c in &mut self.cells {
            // Предмет тот же, а цену скрипт мог сменить: вопрос о покупке и подсказка — по нынешним данным.
            if let Some(i) = &mut c.item
                && let Some(n) = v.items.iter().find(|n| n.id == i.id)
            {
                i.clone_from(n);
            } else if c.item.is_some() {
                c.item = None;
                f.clear_added_of(c.panel);
                c.plate = None;
                c.icon = None;
                c.anim = None;
                c.border = image(
                    f,
                    c.panel,
                    "Bm.FormShop2.2SlotBorderN",
                    Rect::new(0, 0, f.nodes[c.panel].size.0, f.nodes[c.panel].size.1),
                    3.0,
                );
            }
        }
        if v.items.len() != shown.len() {
            // Куплено: ближайший «показ» — через 1 с.
            self.soon = Some(Soon::After(SHOW_SOON));
        }
        self.view = v.clone();
        self.reset_hover(f);
        self.mark_unaffordable(f);
        f.relayout();
        true
    }

    /// Пауза «показа»: случайные 3…6 с (генератор интерфейса, не мира).
    fn pause(&mut self) -> u64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        3000 + x % 3001
    }

    fn rand(&mut self, n: usize) -> usize {
        self.pause();
        (self.rng % n.max(1) as u64) as usize
    }

    /// Кадр анимаций значков на момент `now`; `on` — настройка «Анимация оборудования»; `sheet` — ход анимации
    /// по ключу картинки.
    pub fn tick(
        &mut self,
        f: &mut Form,
        now: u64,
        on: bool,
        sheet: &mut dyn FnMut(&str) -> Option<Sheet>,
    ) {
        self.scroll_step(f, now);
        if !on || self.cells.is_empty() {
            return;
        }
        if self.rng == 0 {
            self.rng = now.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        }
        self.plays
            .retain(|p| self.cells.get(p.cell).is_some_and(|c| c.anim.is_some()));
        self.launches(now);
        let mut done = Vec::new();
        // Узел анимации был выключен — раскладка его не ставила (место и обрезка нулевые): включённый — пересчитать
        // раскладку, иначе первый показ пуст, а значок уже снят.
        let mut shown = false;
        for (k, p) in self.plays.iter_mut().enumerate() {
            let c = &self.cells[p.cell];
            let Some(a) = c.anim else { continue };
            let key = f.nodes[a]
                .param("Image")
                .map(|v| crate::forms::layout::key_of(v).to_string())
                .unwrap_or_default();
            // Пока анимация не загружена — виден значок.
            let Some(s) = sheet(&key) else { continue };
            let period: u64 = if s.seq.is_empty() {
                u64::from(s.n.max(1)) * 50
            } else {
                s.seq.iter().map(|&(_, ms)| u64::from(ms.max(1))).sum()
            };
            let period = period.max(1);
            // Остановлена посреди круга: доигрывается текущий круг — отсчёт с его начала.
            if std::mem::take(&mut p.anchor) {
                p.t0 += now.saturating_sub(p.t0) / period * period;
            }
            let dt = now.saturating_sub(p.t0);
            let fr = if !p.last {
                s.frame_at(0, dt % period, 50)
            } else {
                match s.frame_once(dt) {
                    Some(fr) => fr,
                    None => {
                        done.push(k);
                        0
                    }
                }
            };
            shown |= !f.nodes[a].active;
            f.nodes[a].active = true;
            f.nodes[a].p.insert("MvFrame".into(), fr.to_string());
            if let Some(i) = c.icon {
                f.nodes[i].active = false;
            }
        }
        for k in done.into_iter().rev() {
            self.plays.remove(k);
        }
        if shown {
            f.relayout();
        }
    }

    /// Запуски и остановки анимаций на момент `now`: мышь вошла в ячейку — её анимация по кругу, а та, что крутит
    /// «показ», доигрывает (своей ячейке — тоже); ушла — доигрывает и она, «показ» — через 1 с. Пока мышь на ячейке,
    /// «показа» нет.
    fn launches(&mut self, now: u64) {
        let over = self.hover;
        if over != self.over {
            if let Some(left) = self.over {
                self.stop(left);
                self.soon = Some(Soon::After(SHOW_SOON));
            }
            if let Some(h) = over {
                let demo = self.demo.take();
                if let Some(d) = demo {
                    self.stop(d);
                }
                if demo != Some(h) {
                    self.launch(h, now);
                }
                self.show_at = 0;
            }
            self.over = over;
        }
        if over.is_some() {
            return;
        }
        match self.soon.take() {
            Some(Soon::Within(ms)) if self.show_at != 0 => {
                self.show_at = self.show_at.min(now + ms);
            }
            Some(Soon::After(ms) | Soon::Within(ms)) => self.show_at = now + ms,
            None if self.show_at == 0 => {
                self.show_at = now + if self.shown { self.pause() } else { 100 };
            }
            None => {}
        }
        if now < self.show_at {
            return;
        }
        self.shown = true;
        if let Some(d) = self.demo.take() {
            self.stop(d);
        }
        for _ in 0..20 {
            let i = self.rand(self.cells.len());
            if self.cells[i].anim.is_some() {
                self.launch(i, now);
                self.demo = Some(i);
                break;
            }
        }
        self.show_at = now + self.pause();
    }

    /// Запустить анимацию ячейки: по кругу, а если её уже останавливали — один круг. Доигрывающая — доигрывает.
    fn launch(&mut self, cell: usize, now: u64) {
        let c = &self.cells[cell];
        if c.anim.is_none() || self.plays.iter().any(|p| p.cell == cell) {
            return;
        }
        self.plays.push(Play {
            cell,
            t0: now,
            last: c.once,
            anchor: false,
        });
    }

    /// Остановить анимацию ячейки: доиграть текущий круг.
    fn stop(&mut self, cell: usize) {
        let Some(c) = self.cells.get_mut(cell) else {
            return;
        };
        c.once = true;
        if let Some(p) = self.plays.iter_mut().find(|p| p.cell == cell && !p.last) {
            (p.last, p.anchor) = (true, true);
        }
    }

    /// Листание колесом или клавишей: «показ» — не позже чем через 1 с.
    pub fn page_soon(&mut self, f: &mut Form, dir: i32) {
        if self.page(f, dir) && self.soon.is_none() {
            self.soon = Some(Soon::Within(SHOW_SOON));
        }
    }

    /// Ячейка с предметом под мышью.
    fn under(&self, f: &Form) -> Option<usize> {
        let (x, y) = f.mouse;
        self.cells
            .iter()
            .position(|c| c.item.is_some() && f.nodes[c.panel].clip.has(x, y))
    }

    pub(super) fn item_under(&self, f: &Form) -> Option<u32> {
        self.cells.get(self.under(f)?)?.item.as_ref().map(|i| i.id)
    }

    pub(super) fn scrolling(&self) -> bool {
        self.scroll != self.target
    }

    /// Мышь сдвинулась: плашка под мышью — `2SlotA`, карточка предмета под мышью.
    pub fn hover(
        &mut self,
        f: &mut Form,
        lang: &dyn Fn(&str) -> Option<String>,
        frame: &Frame,
        measure: &Measure,
    ) {
        let now = self.under(f);
        if now == self.hover {
            return;
        }
        self.card(f, now, lang, frame, measure);
        for (i, key) in [(self.hover, "2SlotN"), (now, "2SlotA")] {
            if let Some(plate) = i.and_then(|i| self.cells[i].plate) {
                f.nodes[plate]
                    .p
                    .insert("Image".into(), format!("GI,Bm.FormShop2.{key}"));
            }
        }
        self.hover = now;
    }

    /// Вход и собственный конец хода — сетка с начала.
    pub(super) fn restart(&mut self) {
        self.fresh = true;
        (self.scroll, self.target, self.step_at) = (0, 0, 0);
    }

    fn scroll_end(&self) -> i32 {
        (self.col_w * self.all_cols.saturating_sub(self.cols) as f64).round() as i32
    }

    /// Наибольшая прокрутка, при которой стрелка вправо ещё доступна: `round(w·C − w·c) − 1`.
    fn scroll_max(&self) -> i32 {
        self.scroll_end() - 1
    }

    pub fn dragging(&self) -> bool {
        self.drag_x.is_some()
    }

    pub fn right(&mut self, f: &Form, down: bool) -> bool {
        if !down {
            return self.drag_x.take().is_some();
        }
        let (x, y) = f.mouse;
        if f.find("PanelGoods")
            .is_some_and(|id| f.nodes[id].clip.has(x, y))
        {
            self.drag_x = Some(x);
            self.target = self.scroll;
            return true;
        }
        false
    }

    pub fn drag_to(&mut self, f: &mut Form, x: i32) {
        let max = self.scroll_end();
        if let Some(previous) = self.drag_x.as_mut() {
            self.target = (self.scroll + *previous - x).clamp(0, max);
            *previous = x;
            if self.scroll != self.target {
                self.scroll = self.target;
                self.position_cells(f);
            }
        }
    }

    /// Стрелки `Left` / `Right`: `Left` недоступна при прокрутке ≤ 0, `Right` — при прокрутке ≥
    /// [`Self::scroll_max`]; при `C ≤ c` обе недоступны.
    fn arrows(&self, f: &mut Form) {
        let more = self.all_cols > self.cols;
        if let Some(shop) = f.find("PanelShop") {
            let off = [
                ("Left", !more || self.scroll <= 0),
                ("Right", !more || self.scroll >= self.scroll_max()),
            ];
            for (name, off) in off {
                if let Some(id) = f.find_under(shop, name) {
                    f.nodes[id].btn.disable = off;
                }
            }
        }
    }

    /// Листание поля на столбец: `dir` −1 — `Left` (нажатие стрелки, колесо вверх, `←`, `↑`), +1 — `Right`.
    /// Только если стрелка доступна; карточка прячется. Цель — `round(w · столбец)`, столбец
    /// `round((прокрутка ∓ w) / w)` в `0 … max(C − c, 0)`; ход — по такту ([`Self::tick`]). `true` — листание пошло.
    pub fn page(&mut self, f: &mut Form, dir: i32) -> bool {
        let w = self.col_w;
        let can = self.all_cols > self.cols
            && w > 0.0
            && if dir < 0 {
                self.scroll > 0
            } else {
                self.scroll < self.scroll_max()
            };
        if !can {
            return false;
        }
        let last = self.all_cols.saturating_sub(self.cols) as f64;
        let col = ((f64::from(self.scroll) + f64::from(dir.signum()) * w) / w)
            .round()
            .clamp(0.0, last);
        self.target = (w * col).round() as i32;
        self.reset_hover(f);
        true
    }

    // После покупки ячейка может опустеть, даже если мышь не сдвинулась.
    pub(super) fn reset_hover(&mut self, f: &mut Form) {
        if let Some(plate) = self.hover.and_then(|i| self.cells[i].plate) {
            f.nodes[plate]
                .p
                .insert("Image".into(), "GI,Bm.FormShop2.2SlotN".into());
        }
        self.hover = None;
        f.set_active("PII", false);
        f.set_active("InfoHull", false);
        f.shown_card = None;
    }

    /// Шаг плавного листания: каждые 20 мс прокрутка — на 12 точек к цели (последний шаг — ровно до цели);
    /// ячейки и разделители сдвигаются, стрелки пересчитываются.
    fn scroll_step(&mut self, f: &mut Form, now: u64) {
        if self.scroll == self.target {
            self.step_at = now;
            return;
        }
        let mut moved = false;
        while self.scroll != self.target && now >= self.step_at + PAGE_MS {
            self.step_at += PAGE_MS;
            let d = self.target - self.scroll;
            self.scroll += d.signum() * d.abs().min(PAGE_STEP);
            moved = true;
        }
        if !moved {
            return;
        }
        self.position_cells(f);
    }

    fn position_cells(&self, f: &mut Form) {
        for &(id, x) in &self.moving {
            f.nodes[id].pos.0 = x - self.scroll;
        }
        self.arrows(f);
        f.relayout();
    }

    /// Карточка предмета ячейки `cell`; нет ячейки — карточки прячутся.
    fn card(
        &self,
        f: &mut Form,
        cell: Option<usize>,
        lang: &dyn Fn(&str) -> Option<String>,
        frame: &Frame<'_>,
        measure: &Measure<'_>,
    ) {
        f.set_active("PII", false);
        f.set_active("InfoHull", false);
        f.shown_card = None;
        let Some((c, it)) = cell.and_then(|i| Some((&self.cells[i], self.cells[i].item.as_ref()?)))
        else {
            return;
        };
        let v = &self.view;
        let cost = shop::price(it, v.money, v.hull_sell);
        // Цена меньше цены предмета (изношен) — красным, у корпуса — без красного.
        let red = it.kind != HULL && shop::full_price(it) < it.price;
        let (window, w, h) = fill_card(f, it, cost, red, &CardAt::default(), lang, frame, measure);
        // Место: середина ячейки по горизонтали, верх — низ ячейки, но не ниже `низ PanelShop − 82 − 24`.
        let r = f.nodes[c.panel].rect;
        let shop_bottom = f
            .find("PanelShop")
            .map_or(i32::MAX, |id| f.nodes[id].rect.y + f.nodes[id].rect.h);
        let (x, y) = (
            r.x + r.w / 2 - w / 2,
            (r.y + r.h).min(shop_bottom - 82 - 24),
        );
        let (x, y) = tip_position(super::settings::live().dynamic_tips_pos, (x, y));
        let (x, y) = card_on_screen((x, y), (w, h), f.size);
        f.move_to(window, x, y);
        f.set_active(window, true);
    }
}

/// Карточка целиком на экране: у обычной игры длинное описание (модули и корпуса модов) у нижних ячеек уходит за край, и
/// цены не видно. Помещается — место прежнее.
fn card_on_screen(at: (i32, i32), card: (i32, i32), screen: (i32, i32)) -> (i32, i32) {
    let fit = |v: i32, len: i32, max: i32| v.min(max - len).max(0);
    (fit(at.0, card.0, screen.0), fit(at.1, card.1, screen.1))
}

/// Чем карточка экрана отличается от карточки магазина.
#[derive(Default)]
pub struct CardAt {
    /// Свой корпус на экране корабля — портрет корабля, вписанный в 43×43, вместо значка.
    pub portrait: Option<String>,
    /// Последние строки текста: усиление артефакта ([`shop::boost_text`]).
    pub tail: String,
    /// Экран сканера: у товара чужого трюма цена — прочерк, строки «Куплено за…» нет.
    pub scan: bool,
    /// Находка на поверхности планеты: у товара нет строки «Куплено за…».
    pub found: bool,
    /// Предмет в космосе на плёнке дня: полоса корпуса — [`film_bar`].
    pub film: bool,
}

/// Заполнить карточку предмета: имя, строки, вес, цена `cost` (красным при
/// `red`), значок, размер окна; отличия экрана — `at`.
/// Возвращает имя окна и его размер; окно не включено и не поставлено.
#[allow(clippy::too_many_arguments)]
pub fn fill_card(
    f: &mut Form,
    it: &ItemInfo,
    cost: u32,
    red: bool,
    at: &CardAt,
    lang: &dyn Fn(&str) -> Option<String>,
    frame: &Frame<'_>,
    measure: &Measure<'_>,
) -> (&'static str, i32, i32) {
    fill_card_in(f, it, cost, red, at, lang, frame, measure, false)
}

/// Карточка предмета в космосе: как [`fill_card`], цена — цена
/// предмета; `film` — на плёнке дня.
pub fn fill_space_card(
    f: &mut Form,
    it: &ItemInfo,
    film: bool,
    lang: &dyn Fn(&str) -> Option<String>,
    frame: &Frame<'_>,
    measure: &Measure<'_>,
) -> (&'static str, i32, i32) {
    let at = CardAt {
        film,
        ..CardAt::default()
    };
    fill_card_in(f, it, it.price, false, &at, lang, frame, measure, true)
}

#[allow(clippy::too_many_arguments)]
fn fill_card_in(
    f: &mut Form,
    it: &ItemInfo,
    cost: u32,
    red: bool,
    at: &CardAt,
    lang: &dyn Fn(&str) -> Option<String>,
    frame: &Frame<'_>,
    measure: &Measure<'_>,
    space: bool,
) -> (&'static str, i32, i32) {
    f.shown_card = Some(Box::new(it.clone()));
    {
        let hull = it.kind == HULL && !space && !at.found;
        let k = if space {
            &CARD_SPACE
        } else if hull {
            &CARD_HULL
        } else {
            item_frame(&f.screen)
        };
        let mut text = format!("{}{}", shop::stats_text(it, lang), at.tail);
        let foreign = at.scan && it.kind <= 7;
        if it.kind <= 7 && !space && !at.scan && !at.found {
            let avg = (f64::from(it.price) / f64::from(it.size.max(1))).round_ties_even();
            let line = lang("FormShip.CostGoods")
                .unwrap_or_default()
                .replace("<OldCost>", &format!("<color=255,240,100>{avg}</color>"));
            if !line.is_empty() {
                text = format!("{text}\n{line}");
            }
        }
        let text_h = |w: i32| {
            let (n, lh) = measure(&text, w);
            n * lh
        };
        let (w, h) = card_size(k, &text_h);
        // Полоса прочности: окно не уже `L + 157`.
        let bar = if at.film {
            film_bar(it, lang)
        } else {
            durable_bar(it, lang)
        };
        let w = bar.map_or(w, |(l, _)| w.max(l + 157));
        set_bar(
            f,
            if hull {
                "InfoHullDurable"
            } else {
                "InfoDurable"
            },
            bar,
        );
        let mut name = shop::name(it, lang);
        // Серия корпуса — с новой строки цветом серии.
        if let Some((line, _)) = it.series.as_ref().filter(|_| hull) {
            name = format!("{name}\n<color=82,166,255>{line}</color>");
        }
        // У предмета и корпуса название растягивается вместе с рамкой.
        // Слева остаётся место под значок, справа отступ в 27 точек.
        if !space && let Some(id) = f.find(k.name) {
            let title = &f.nodes[id];
            f.resize(k.name, (w - title.pos.0 - 27).max(1), title.size.1);
        }
        f.set_text(k.name, &super::infoship::card_name(&name));
        // Текст — по центру поля внутри полей.
        f.set_text(k.text, &text);
        f.move_to(k.text, k.margins.0, k.margins.1);
        f.resize(
            k.text,
            w - k.margins.0 - k.margins.2,
            h - k.margins.1 - k.margins.3,
        );
        f.set_text(k.size, &it.size.to_string());
        let cost = if foreign {
            "-".to_owned()
        } else {
            cost.to_string()
        };
        f.set_text(k.price, &cost);
        f.set_text_color(k.price, if red { [255, 0, 0] } else { [255, 255, 255] });
        if let Some(key) = &at.portrait {
            f.set_image(k.image, key);
            f.resize(k.image, 43, 43);
            f.move_to(k.image, 33 - 21, 31 - 21);
            if let Some(id) = f.find(k.image) {
                f.nodes[id].p.insert("MvFit".into(), "43".into());
            }
        } else if let Some(key) =
            goods_icon(it).or_else(|| shop::icon_key(it).map(|k| format!("{k}s")))
        {
            f.set_image(k.image, &key);
            let (iw, ih) = frame(&key).map_or((43, 43), |r| (r.2 as i32, r.3 as i32));
            f.resize(k.image, iw, ih);
            f.move_to(k.image, 33 - iw / 2, 31 - ih / 2);
            if let Some(id) = f.find(k.image) {
                f.nodes[id].p.remove("MvFit");
            }
        }
        f.move_to(k.size, k.size_at.0, h - k.size_at.1);
        f.move_to(k.price, k.price_at.0, h - k.price_at.1);
        // Эмблема предмета — по центру исходного поля формы (`PII` — `(ширина − 48, высота − 37)`,
        // `InfoHull` — `(ширина − 43, высота − 43)`). Увеличение области до 40×40 сдвигало значок вправо и вниз.
        let key = emblem_of(it);
        f.set_active(k.emblem, !key.is_empty());
        if !key.is_empty() {
            f.set_image(k.emblem, &key);
            let (ex, ey) = if hull { (43, 43) } else { (48, 37) };
            f.move_to(k.emblem, w - ex, h - ey);
        }
        if hull {
            // Схема мест: значок места включён, если места нет (форсаж — наоборот).
            let s = it.slots.unwrap_or_default();
            let none = [
                s.weapons < 1,
                s.weapons < 2,
                s.weapons < 3,
                s.weapons < 4,
                s.weapons < 5,
                s.artifacts < 1,
                s.artifacts < 2,
                s.artifacts < 3,
                s.artifacts < 4,
                s.engine == 0,
                s.tank == 0,
                s.scanner == 0,
                s.radar == 0,
                s.droid == 0,
                s.hook == 0,
                s.defense == 0,
                s.forsage,
            ];
            for (n, on) in HULL_SCHEME.iter().zip(none) {
                f.set_active(n, it.slots.is_some() && on);
            }
        }
        f.resize(k.window, w, h);
        (k.window, w, h)
    }
}

/// Эмблема карточки — ключ картинки, пусто — нет: правило — у сервера
/// ([`ItemInfo::emblem`]); без него — по изготовителю, у товара (виды 0…7) и «ничьего» — `None`.
fn emblem_of(it: &ItemInfo) -> String {
    if let Some(key) = &it.emblem {
        return key.clone();
    }
    const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
    let name = match it.maker {
        _ if it.kind <= 7 => "None",
        m @ 0..=4 => RACES[usize::from(m)],
        5 => "Kling",
        7 => "PirateClan",
        _ => "None",
    };
    format!("Bm.Race.Emblem.2{name}")
}

/// Значок товара в карточке: `Bm.Items.2<имя товара>` без окончания `s`.
fn goods_icon(it: &ItemInfo) -> Option<String> {
    (it.kind <= 7 && it.icon.is_none()).then(|| {
        format!(
            "Bm.Items.2{}",
            super::planet_ui::GOODS_ICON[usize::from(it.kind)]
        )
    })
}

/// Длина полосы `L` и отметка `R`: у предмета `L = min(192, max(32, round(64 / max(0,1; хрупкость))))`,
/// доля — состояние / 100; у корпуса `L = min(192, max(32, round(√(вес / ср / max(0,1; хрупкость)) · 64)))`, `ср` —
/// `Items.Hull.AverageSize` (500), доля — прочность / вес. Нет полосы — `None`.
fn durable_bar(it: &ItemInfo, lang: &dyn Fn(&str) -> Option<String>) -> Option<(i32, i32)> {
    // Хрупкость 0 — сервер её не прислал (старый протокол, пример): как у обычного предмета, 1.
    let frag = if it.fragility > 0.0 {
        f64::from(it.fragility).max(0.1)
    } else {
        1.0
    };
    let round = |x: f64| x.round_ties_even() as i32;
    if it.kind == HULL {
        let stat = |l: &str| {
            it.stats
                .iter()
                .find(|s| s.label == l)
                .map(|s| f64::from(s.value))
        };
        let weight = stat("MaxSize").unwrap_or(f64::from(it.size)).max(1.0);
        let hp = stat("Size").unwrap_or(weight);
        let avg: f64 = lang("Items.Hull.AverageSize")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(500.0);
        let l = round((weight / avg / frag).sqrt() * 64.0).clamp(32, 192);
        return Some((l, round(hp / weight * f64::from(l))));
    }
    if !shop::wears(it.kind) {
        return None;
    }
    let l = round(64.0 / frag).clamp(32, 192);
    Some((l, round(f64::from(it.condition) / 100.0 * f64::from(l))))
}

/// [`durable_bar`] на плёнке дня: корпусу в сведениях начала суток пишутся «100 %» и хрупкость 1 —
/// полоса целая, её ширина — по одному весу.
fn film_bar(it: &ItemInfo, lang: &dyn Fn(&str) -> Option<String>) -> Option<(i32, i32)> {
    if it.kind != HULL {
        return durable_bar(it, lang);
    }
    let whole = ItemInfo {
        fragility: 1.0,
        stats: (it.stats.iter())
            .filter(|s| s.label != "Size")
            .cloned()
            .collect(),
        ..it.clone()
    };
    durable_bar(&whole, lang)
}

/// Узлы полосы прочности `base` (`InfoDurable` / `InfoHullDurable`) по длине и отметке: внешняя
/// панель `L + 34`; обрезка линии `L + 2`, линия в `R − 208`; обрезка фона `L + 17`, фон в `L − 209`; правый край —
/// панель в 17 шириной `L + 17`, картинка в `L − 210`. Нет полосы — внешняя панель выключена.
fn set_bar(f: &mut Form, base: &str, bar: Option<(i32, i32)>) {
    let parent = |f: &Form, n: &str| f.find(n).and_then(|id| f.nodes[id].parent);
    let Some(clip_line) = parent(f, base) else {
        return;
    };
    let Some(outer) = f.nodes[clip_line].parent else {
        return;
    };
    let Some((l, r)) = bar else {
        f.nodes[outer].active = false;
        f.relayout();
        return;
    };
    f.nodes[outer].active = true;
    f.nodes[outer].size.0 = l + 34;
    f.nodes[clip_line].size.0 = l + 2;
    let set = |f: &mut Form, n: &str, x: i32| {
        if let Some(id) = f.find(n) {
            f.nodes[id].pos.0 = x;
        }
    };
    set(f, base, r - 208);
    if let Some(p) = parent(f, &format!("{base}Back")) {
        f.nodes[p].size.0 = l + 17;
    }
    set(f, &format!("{base}Back"), l - 209);
    let right = format!("{base}Right");
    if let Some(p) = parent(f, &right) {
        f.nodes[p].pos.0 = 17;
        f.nodes[p].size.0 = l + 17;
    }
    set(f, &right, l - 210);
    f.relayout();
}

impl ShopGrid {
    /// Предмет под мышью.
    pub fn hovered(&self) -> Option<&ItemInfo> {
        self.hover.and_then(|i| self.cells[i].item.as_ref())
    }

    /// Щелчок (отпускание) над ячейкой: проверки денег и места, затем вопрос о покупке.
    pub fn click(&mut self, f: &Form) -> Click {
        let Some(it) = self.under(f).and_then(|i| self.cells[i].item.clone()) else {
            return Click::None;
        };
        let v = &self.view;
        let cost = u64::from(shop::price(&it, v.money, v.hull_sell));
        let no_space = it.kind != HULL && v.noted < i64::from(it.size);
        if cost > v.money {
            let short = (it.kind == HULL).then(|| cost - v.money);
            return Click::Refuse {
                sound: "Sound.NoMoney",
                short,
                money: true,
                space: no_space,
            };
        }
        if no_space {
            return Click::Refuse {
                sound: "Sound.NoSize",
                short: None,
                money: false,
                space: true,
            };
        }
        Click::Ask(it.id)
    }

    /// Текст окна-вопроса о покупке предмета `id`: `FormShop.Buy` с выделением названия и суммы,
    /// `BuyHull` — корпус на полную цену, `UpgradeHull` — корпус с зачётом.
    pub fn question(&self, id: u32, lang: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        let it = self
            .cells
            .iter()
            .find_map(|c| c.item.as_ref().filter(|i| i.id == id))?;
        let v = &self.view;
        let cost = shop::price(it, v.money, v.hull_sell);
        let key = match (it.kind == HULL, cost < shop::full_price(it)) {
            (false, _) => "FormShop.Buy",
            (true, false) => "FormShop.BuyHull",
            (true, true) => "FormShop.UpgradeHull",
        };
        Some(
            lang(key)?
                .replace(
                    "<Item>",
                    &format!("<color=0,50,200>{}</color>", shop::name(it, lang)),
                )
                .replace("<Money>", &format!("<color=0,50,200>{cost}</color>")),
        )
    }

    pub fn help(&self, lang: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        let it = self.hovered()?;
        let colored = format!("<color={NAME_COLOR}>{}</color>", shop::name(it, lang));
        lang("FormShop.BuyHelp").map(|t| t.replace("<Item>", &colored))
    }
}
