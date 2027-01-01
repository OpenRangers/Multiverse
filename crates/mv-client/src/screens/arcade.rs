//! Экран боя аркады `ML.AB`: раскладка формы, панель оружия, значки врагов, полосы
//! прочности, панели итога и корабли на шаре. Бой приходит снаружи — снимок состояния [`AbView`] на такт; логику боя
//! считает крейт `mv-arcade` (части 3–5).

use crate::assets::{GfxDb, ShipGfx};
use crate::forms::{Form, Kind, NodeId, Rect, build, res::Res};
use crate::game::anim::ShipAnim;
use crate::gfx::{Draw, Inst, Pipe, Vert};
use mv_arcade::sphere::{Pos, azimuth_2d, to_xyz};
use mv_arcade::view::Camera;

/// Длина такта боя, мс.
pub const TICK_MS: u64 = 20;

/// Орудие в гнезде панели.
#[derive(Clone, Debug, PartialEq)]
pub struct Weapon {
    /// Вид предмета 50…67.
    pub kind: u32,
    /// Вторая группа огня.
    pub second: bool,
    pub energy: f64,
    /// Запас энергии.
    pub cap: f64,
    /// Цена выстрела.
    pub price: f64,
}

/// Корабль на шаре.
#[derive(Clone, Debug, PartialEq)]
pub struct Ship {
    /// Номер корабля в бою — по нему идёт своя анимация.
    pub id: u32,
    /// Ключ картинки: `Ship.People.Ranger`, `Ship.X.0…2`.
    pub graph: String,
    pub pos: Pos,
    pub hp: f64,
    pub max: f64,
    /// Диаметр в бою (меню — 64 у всех).
    pub diameter: f64,
    /// Своя непрозрачность 0…255: погибший гаснет на 10 за такт.
    pub fade: f64,
    /// В невидимости (игрок виден всегда).
    pub hidden: bool,
}

impl Ship {
    /// Станция: графика `Ruins.*`.
    pub fn station(&self) -> bool {
        self.graph.starts_with("Ruins.")
    }
}

/// Итог боя.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Win,
    Lose,
}

/// Состояние боя для экрана на такт.
#[derive(Clone, Debug)]
pub struct AbView {
    pub tick: u32,
    /// Орудия по гнёздам корпуса 1…5: пустое или сломанное — `None`.
    pub weapons: [Option<Weapon>; 5],
    /// Свой корабль партии: сколько у корпуса гнёзд и что в них стоит; бой из меню и чужой корабль — `None`.
    pub hull: Option<HullGuns>,
    /// Текущее гнездо первой и второй группы (0…4).
    pub current: [Option<usize>; 2],
    /// Автопилот включён.
    pub auto: bool,
    pub player: Ship,
    /// Враги игрока по начальному списку (до 8); `None` — погиб: место остаётся пустым.
    pub enemies: Vec<Option<Ship>>,
    /// Прочие корабли на шаре — союзники боя нескольких игроков; в бою из меню и партии пусто.
    pub allies: Vec<Ship>,
    pub outcome: Option<Outcome>,
    /// Строки наград (в меню пусто).
    pub rewards: Vec<String>,
    /// Подпись панели победы вместо «Для завершения…» — партнёру, который бой не заканчивает.
    pub exit_text: Option<String>,
    /// Бонусы игрока в столбике `PItem`.
    pub bonuses: Vec<Bonus>,
    /// Предпросмотр награды дыры по местам [`AbView::enemies`]: ключ картинки; нет — пусто.
    pub loot: Vec<Option<String>>,
}

/// Значок бонуса игрока: вид 0…7, место снизу вверх, кадр кольца, ключ подсказки.
#[derive(Clone, Debug, PartialEq)]
pub struct Bonus {
    pub kind: u8,
    pub place: usize,
    pub ring: u32,
    pub help: &'static str,
}

/// Экранный курс точки шара в градусах — как у корабля: азимут от точки к точке на 10 вперёд по курсу.
pub fn screen_deg(pos: Pos, cam: &Camera, r: f64) -> Option<f64> {
    let p = cam.project(to_xyz(pos.lon, pos.polar, r))?;
    let ahead = pos.moved(10.0, r);
    let q = cam.project(to_xyz(ahead.lon, ahead.polar, r))?;
    Some(azimuth_2d(p.x, p.y, q.x, q.y))
}

/// Кадр картинки, повёрнутой по курсу: `Round(экранный курс / 360 · 24)`, 24 → 0.
pub fn course_frame(deg: f64) -> u32 {
    ((deg / 360.0 * 24.0).round_ties_even() as i64).rem_euclid(24) as u32
}

pub type ShipArt = std::collections::HashMap<String, Option<ShipGfx>>;

/// Анимации кораблей боя: у каждого корабля своя, со случайного кадра; при переходе через горизонт корабль
/// ставится на сцену заново, и она начинается снова.
#[derive(Default)]
pub struct ShipAnims(std::collections::HashMap<u32, (bool, u64, ShipAnim)>);

impl ShipAnims {
    /// Кадр картинки из `n` кадров корабля `id`; `front` — сторона горизонта, `now` — мс.
    fn frame(
        &mut self,
        id: u32,
        art: &ShipGfx,
        sheet: &crate::assets::Sheet,
        front: bool,
        now: u64,
    ) -> u32 {
        let states = art.states_of(sheet.n).unwrap_or_default();
        let fresh = |from: u64| {
            let seed = id ^ (now as u32).wrapping_mul(0x9E37_79B9) ^ u32::from(front);
            (front, from, ShipAnim::new(seed, states, now))
        };
        let a = self.0.entry(id).or_insert_with(|| fresh(now));
        if a.0 != front {
            *a = fresh(now);
        }
        if states.is_empty() {
            // У станции может быть только последовательность самого файла.
            let start = id.wrapping_mul(2_654_435_761).wrapping_add(a.1 as u32) % sheet.n.max(1);
            return sheet.frame_at(start, now - a.1, 50);
        }
        a.2.frame(states, u64::from(art.state_time), now, true)
    }
}

/// Полная картинка корабля или сокращённая — выбирает только настройка «Анимация кораблей»;
/// у станции — всегда полная.
fn ship_key(art: Option<&ShipGfx>, s: &Ship, full: bool) -> String {
    let small = art.and_then(|a| a.image_s.as_ref());
    match small.filter(|_| !full && !s.station()) {
        Some(path) => format!("file:{path}"),
        None => s.graph.clone(),
    }
}

/// Графика корабля по имени — из данных один раз.
fn ship_art<'a>(cache: &'a mut ShipArt, res: &Res, graph: &str) -> Option<&'a ShipGfx> {
    if !cache.contains_key(graph) {
        cache.insert(graph.to_string(), GfxDb::ship_in(&res.cfg, graph));
    }
    cache[graph].as_ref()
}

/// Собрать форму боя под размер окна: прячутся загрузка, карта перелёта, `PRight`, `LInfo`, окна сведений, итог и
/// «экран корабля».
pub fn open(res: &Res, size: (i32, i32)) -> Option<Form> {
    let mut f = build::build(&res.cfg, "AB")?;
    f.layout(size.0, size.1, &|k| res.frame(k));
    for n in [
        "PanelLoad",
        "PRight",
        "LInfo",
        "PanelWin",
        "PanelMenuLose",
        "ButShip",
        "InfoPanel",
        "InfoStar",
        "InfoItem",
        "InfoDurable",
        "StarStart",
        "StarEnd",
        "ShipPathEnd",
        "ShipPath",
    ] {
        f.set_active(n, false);
    }
    // Начало строки заголовка на 1 правее общего центрирования.
    for name in ["WinText", "PanelLose"] {
        if let Some(id) = f.find(name) {
            f.nodes[id].pos.0 += 1;
        }
    }
    // Картинки кнопок гнёзд рисуют добавленные узлы; кнопка остаётся для мыши.
    for k in 1..=5 {
        if let Some(id) = f.find(&format!("F{k}")) {
            f.nodes[id].p.retain(|key, _| !key.starts_with("Image"));
        }
    }
    Some(f)
}

/// Узел-картинка `name` под `parent` (создаётся один раз).
fn image(f: &mut Form, parent: NodeId, name: &str, depth: f64) -> NodeId {
    if let Some(id) = f.find_under(parent, name) {
        return id;
    }
    let id = f.add_child(parent, Kind::Image, Rect::new(0, 0, 0, 0), depth);
    f.nodes[id].name = name.to_string();
    id
}

/// Поставить картинку узлу: место, ключ, выравнивание; `None` — спрятать.
fn put(f: &mut Form, id: NodeId, r: Rect, key: Option<String>, align_y: &str) {
    let n = &mut f.nodes[id];
    match key {
        Some(k) if r.h > 0 => {
            n.active = true;
            n.pos = (r.x, r.y);
            n.size = (r.w, r.h);
            n.p.insert("Image".into(), format!("GI,{k}"));
            n.p.insert("KindY".into(), align_y.into());
            n.p.insert("Stop".into(), "True".into());
        }
        _ => n.active = false,
    }
}

/// Доля заряда кнопки: `энергия / запас`, у нажатой − 0,05, не ниже 0.
pub fn charge(w: &Weapon, down: bool) -> f64 {
    let d = if w.cap > 0.0 { w.energy / w.cap } else { 0.0 };
    (d - if down { 0.05 } else { 0.0 }).clamp(0.0, 1.0)
}

/// Мигалка «нет энергии»: `(видна P, видна P2)`.
pub fn no_power(w: &Weapon, tick: u32) -> (bool, bool) {
    if w.energy >= w.price {
        return (false, false);
    }
    let first = (tick >> 2) & 1 == 0;
    (first, !first)
}

/// Метка гнезда `n` (0…4): `2CurB` — текущее первой группы, `2CurG` — второй, иначе `2CurH`.
pub fn cur_mark(current: [Option<usize>; 2], n: usize) -> &'static str {
    if current[0] == Some(n) {
        "2CurB"
    } else if current[1] == Some(n) {
        "2CurG"
    } else {
        "2CurH"
    }
}

/// Заполнить форму по состоянию боя: панель оружия, автопилот, значки врагов, панели итога, подсказка.
pub fn fill(f: &mut Form, res: &mut Res, art: &mut ShipArt, v: &AbView, show_rings: bool) {
    weapons(f, v);
    rings(f, res, art, v, show_rings);
    bonuses(f, v);
    outcome(f, res, v);
    let help = help(f, res, v);
    f.set_text("LHelp", &help);
    f.relayout();
}

/// Гнёзда орудий своего корпуса: сколько их и что стоит — для кнопок без годного орудия и значков.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct HullGuns {
    capacity: u8,
    guns: [Option<HullGun>; 5],
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HullGun {
    icon: Option<String>,
    broken: bool,
}

impl HullGuns {
    pub fn new(me: &mv_proto::MeView) -> Self {
        let mut panel = Self {
            capacity: me.slots.weapons,
            ..Self::default()
        };
        for item in &me.gear {
            if item.installed
                && item.weapon.is_some()
                && let Some(slot) = item.place.and_then(|p| panel.guns.get_mut(p as usize))
            {
                let number = super::shop::weapon_no(item.kind);
                *slot = Some(HullGun {
                    icon: (item.icon.clone())
                        .or_else(|| number.map(|n| format!("Bm.Items.2W{n:02}"))),
                    broken: item.broken,
                });
            }
        }
        panel
    }
}

/// Состояние панели на карте перелёта: те же правила, что в бою, — заряд, группы, выбор и
/// бонусы, какими остались после него; `hull` — свой корпус (у зрителя его нет).
pub fn map_view(panel: Option<&mv_proto::TransitPanel>, hull: Option<HullGuns>) -> AbView {
    use mv_arcade::state::{PItemView, SlotView};
    use mv_arcade::weapon::{FIRST_ITEM, Slot};
    let mut v = AbView {
        tick: panel.map_or(0, |p| p.tick),
        weapons: Default::default(),
        hull,
        current: [None; 2],
        auto: false,
        player: Ship {
            id: 0,
            graph: String::new(),
            pos: Pos::default(),
            hp: 1.0,
            max: 1.0,
            diameter: 0.0,
            fade: 0.0,
            hidden: false,
        },
        enemies: vec![],
        allies: vec![],
        outcome: None,
        rewards: vec![],
        exit_text: None,
        bonuses: vec![],
        loot: vec![],
    };
    let Some(panel) = panel else {
        return v;
    };
    let slots: Vec<SlotView> = (panel.guns.iter())
        .map(|g| {
            SlotView::new(&Slot {
                energy: g.energy,
                place: g.place,
                ..Slot::new(FIRST_ITEM + g.kind.min(17), g.second)
            })
        })
        .collect();
    v.arm(&slots, panel.cur.map(|c| c.map(usize::from)));
    v.bonuses = bonus_column(&PItemView::column(&panel.bonus));
    v
}

/// Столбик бонусов `PItem`.
pub fn bonus_column(items: &[mv_arcade::state::PItemView]) -> Vec<Bonus> {
    let icon = |b: &mv_arcade::state::PItemView| Bonus {
        kind: b.kind,
        place: b.place,
        ring: b.ring,
        help: b.help,
    };
    items.iter().map(icon).collect()
}

impl AbView {
    /// Орудия корабля `slots` — по кнопкам своих гнёзд, `cur` — места текущих в этом списке.
    pub fn arm(&mut self, slots: &[mv_arcade::state::SlotView], cur: [Option<usize>; 2]) {
        for s in slots {
            if let Some(w) = self.weapons.get_mut(usize::from(s.place)) {
                *w = Some(Weapon {
                    kind: u32::from(s.item),
                    second: s.group2,
                    energy: f64::from(s.energy),
                    cap: f64::from(s.store),
                    price: f64::from(s.cost),
                });
            }
        }
        self.current = cur.map(|c| c.and_then(|c| slots.get(c)).map(|s| usize::from(s.place)));
    }
}

/// Панель оружия и столбик бонусов карты перелёта; итог — подсказка под курсором.
pub fn fill_map(f: &mut Form, res: &Res, v: &AbView) -> String {
    weapons(f, v);
    bonuses(f, v);
    help(f, res, v)
}

/// Заряд, выбор и группы сменились, а такт стоит: кнопки собрать заново.
pub fn refresh(f: &mut Form) {
    for k in 1..=5 {
        if let Some(id) = f.find(&format!("F{k}")) {
            f.nodes[id].p.remove("MvWeaponView");
        }
    }
}

fn weapons(f: &mut Form, v: &AbView) {
    let Some(panel) = f.find("PanelWeapon") else {
        return;
    };
    // Гибель игрока — панель оружия и значки скрываются.
    f.nodes[panel].active = v.player.hp > 0.0;
    let auto = f.find("ButAuto");
    let manual = f.find("ButManual");
    if let (Some(a), Some(m)) = (auto, manual) {
        f.nodes[a].active = v.auto;
        f.nodes[m].active = !v.auto;
    }
    for n in 0..5 {
        let k = n + 1;
        let Some(btn) = f.find(&format!("F{k}")) else {
            continue;
        };
        let w = v.weapons[n].as_ref();
        let (pos, size, depth, b) = {
            let x = &f.nodes[btn];
            (x.pos, x.size, x.depth, x.btn)
        };
        let selected = cur_mark(v.current, n);
        let skin = w.map(|gun| (gun.kind, gun.second));
        let own = v.hull.as_ref().and_then(|h| h.guns[n].as_ref());
        // Нет годного орудия: гнезда нет — `H`, пустое — `E`, орудие не годно — `R`.
        let off = match (&v.hull, own) {
            (Some(_), Some(_)) => "R",
            (Some(h), None) if n < usize::from(h.capacity) => "E",
            _ => "H",
        };
        let stamp = format!(
            "{}:{selected}:{skin:?}:{off}:{own:?}:{pos:?}:{size:?}:{depth}:{}:{}",
            v.tick / 4,
            b.hover,
            b.down
        );
        if f.nodes[btn].param("MvWeaponView") == Some(stamp.as_str()) {
            continue;
        }
        f.nodes[btn].p.insert("MvWeaponView".into(), stamp);
        let parent = f.nodes[btn].parent.unwrap_or(panel);
        let low = image(f, parent, &format!("MvF{k}Low"), depth);
        let top = image(f, parent, &format!("MvF{k}Top"), depth);
        f.nodes[btn].btn.disable = w.is_none();
        let full = Rect::new(pos.0, pos.1, size.0, size.1);
        match w {
            None => {
                put(
                    f,
                    low,
                    full,
                    Some(format!("Bm.FormAB2.2W{k}{off}")),
                    "Bottom",
                );
                put(f, top, full, None, "Top");
            }
            Some(w) => {
                let g = if w.second { 'G' } else { 'B' };
                let s = if b.down {
                    'D'
                } else if b.hover {
                    'A'
                } else {
                    'N'
                };
                let h = size.1;
                let fill = (f64::from(h) * charge(w, b.down)).round() as i32;
                let lr = Rect::new(pos.0, pos.1 + h - fill, size.0, fill);
                let tr = Rect::new(pos.0, pos.1, size.0, h - fill);
                put(
                    f,
                    low,
                    lr,
                    Some(format!("Bm.FormAB2.2W{k}{g}{s}")),
                    "Bottom",
                );
                put(f, top, tr, Some(format!("Bm.FormAB2.2W{k}O{s}")), "Top");
            }
        }
        if let Some(id) = f.find(&format!("W{k}I")) {
            let number =
                (w.and_then(|w| u8::try_from(w.kind).ok())).and_then(super::shop::weapon_no);
            let plain = number.map(|n| format!("Bm.Items.2W{n:02}"));
            let key = own.and_then(|g| g.icon.clone()).or(plain);
            let n = &mut f.nodes[id];
            n.active = key.is_some();
            if let Some(key) = key {
                n.p.insert("Image".into(), format!("GI,{key}s"));
                n.p.insert("Stop".into(), "True".into());
            }
        }
        if let Some(id) = f.find(&format!("W{k}C")) {
            let key = format!("GI,Bm.FormAB2.{}", cur_mark(v.current, n));
            f.nodes[id].p.insert("Image".into(), key);
        }
        let (p, p2) = w.map_or((false, false), |w| no_power(w, v.tick));
        for (name, on, key) in [
            (format!("W{k}P"), p, "2NoPower"),
            (format!("W{k}P2"), p2, "2NoPower2"),
        ] {
            if let Some(id) = f.find(&name) {
                let n = &mut f.nodes[id];
                n.active = on;
                n.p.insert("Image".into(), format!("GI,Bm.FormAB2.{key}"));
            }
        }
    }
}

/// Кадр кольца врага: `Round((1 − прочность / предел) · число кадров)`, не дальше последнего.
pub fn ring_frame(hp: f64, max: f64, frames: u32) -> u32 {
    let lost = if max > 0.0 { 1.0 - hp / max } else { 1.0 };
    let k = (lost.clamp(0.0, 1.0) * f64::from(frames)).round() as u32;
    k.min(frames.saturating_sub(1))
}

/// Кадр кольца со значком награды: `Round((1,04 − 0,96 · прочность / предел) · число кадров)`.
pub fn loot_ring_frame(hp: f64, max: f64, frames: u32) -> u32 {
    let left = if max > 0.0 { hp / max } else { 0.0 };
    let k = (1.04 - 0.96 * left.clamp(0.0, 1.0)) * f64::from(frames);
    (k.round() as u32).min(frames.saturating_sub(1))
}

/// Подложка значка награды.
const LOOT_SLOT: &str = "Bm.Items.2ABArtSlot";
/// Место подложки и значка: картинки родного размера встают по центру, центр — (`x + 31`, `y + 60`) от угла кольца.
const LOOT_BOX: i32 = 128;

/// Значки врагов слева сверху: кольцо 64×64 от (5, 5) вправо по номеру в начальном списке, внутри — картинка
/// корабля, вписанная в 48×48 (у станции — неподвижная `ImageI`); под кольцом — награда дыры ([`AbView::loot`]). В каждом бою перелёта список свой.
fn rings(f: &mut Form, res: &mut Res, art: &mut ShipArt, v: &AbView, show: bool) {
    let parent = f.find("MainPanel").unwrap_or(1.min(f.nodes.len() - 1));
    let frames = res
        .pic("Bm.ABItem.2_Ring")
        .and_then(|p| p.sheet.as_ref())
        .map_or(1, |s| s.n);
    for (i, e) in v.enemies.iter().enumerate().take(8) {
        let x = 5 + 64 * i as i32;
        let ring = image(f, parent, &format!("MvRing{i}"), -100.0);
        let ship = image(f, parent, &format!("MvRingShip{i}"), -101.0);
        let slot = image(f, parent, &format!("MvLootSlot{i}"), -102.0);
        let loot = image(f, parent, &format!("MvLoot{i}"), -103.0);
        let icon = v.loot.get(i).cloned().flatten();
        let icon = icon.filter(|_| show && e.is_some());
        // Нет значка — нет и подложки.
        for (id, key) in [
            (slot, icon.is_some().then(|| LOOT_SLOT.to_string())),
            (loot, icon.clone()),
        ] {
            let r = Rect::new(
                x + 31 - LOOT_BOX / 2,
                5 + 60 - LOOT_BOX / 2,
                LOOT_BOX,
                LOOT_BOX,
            );
            put(f, id, r, key, "Center");
        }
        match e.as_ref().filter(|_| show) {
            Some(e) => {
                put(
                    f,
                    ring,
                    Rect::new(x, 5, 64, 64),
                    Some("Bm.ABItem.2_Ring".into()),
                    "Top",
                );
                let k = if icon.is_some() {
                    loot_ring_frame(e.hp, e.max, frames)
                } else {
                    ring_frame(e.hp, e.max, frames)
                };
                f.nodes[ring].p.insert("MvFrame".into(), k.to_string());
                let full = crate::screens::settings::live().anim_ship;
                let still = e.station().then(|| {
                    let (main, cache) = (&res.cfg.main, &res.cfg.cache);
                    mv_data::cfg::resolve_graphic_param(main, cache, &e.graph, "ImageI")?.vfs_path()
                });
                let key = match still.flatten() {
                    Some(path) => format!("file:{path}"),
                    None => ship_key(ship_art(art, res, &e.graph), e, full),
                };
                put(f, ship, Rect::new(x + 8, 13, 48, 48), Some(key), "Center");
                f.nodes[ship].p.insert("MvFitAny".into(), "48".into());
            }
            None => {
                f.nodes[ring].active = false;
                f.nodes[ship].active = false;
            }
        }
    }
}

/// Столбик бонусов `PItem`: значок `Bm.ABItem.2_0<вид>_i` во всю ширину столбика, высота 64, места снизу вверх
/// (`y = 400 − 64 − 64 · место`), поверх — кольцо `Bm.ABItem.2_Ring` кадром 0…51.
fn bonuses(f: &mut Form, v: &AbView) {
    let Some(panel) = f.find("PItem") else {
        return;
    };
    f.nodes[panel].active = v.player.hp > 0.0;
    let (w, h) = f.nodes[panel].size;
    for i in 0..8 {
        let icon = image(f, panel, &format!("MvItem{i}"), -1.0);
        let ring = image(f, panel, &format!("MvItemRing{i}"), -2.0);
        match v.bonuses.get(i) {
            Some(b) => {
                let y = h - 64 - 64 * b.place as i32;
                put(
                    f,
                    icon,
                    Rect::new(0, y, w, 64),
                    Some(format!("Bm.ABItem.2_0{}_i", b.kind)),
                    "Center",
                );
                put(
                    f,
                    ring,
                    Rect::new(0, y, w, 64),
                    Some("Bm.ABItem.2_Ring".into()),
                    "Top",
                );
                f.nodes[ring]
                    .p
                    .insert("MvFrame".into(), b.ring.min(51).to_string());
            }
            None => {
                f.nodes[icon].active = false;
                f.nodes[ring].active = false;
            }
        }
    }
}

/// Надпись под `parent` (создаётся один раз).
fn label(f: &mut Form, parent: NodeId, name: &str) -> NodeId {
    if let Some(id) = f.find_under(parent, name) {
        return id;
    }
    let id = f.add_child(parent, Kind::Label, Rect::new(0, 0, 0, 0), -1.0);
    let n = &mut f.nodes[id];
    n.name = name.to_string();
    for (k, v) in [
        ("Font", "Font.2Normal"),
        ("AlignX", "Center"),
        ("AlignY", "Top"),
        ("WordWrap", "False"),
    ] {
        n.p.insert(k.into(), v.into());
    }
    id
}

/// В 720p полоса поражения занимает строки 452…569, победы без наград 452…568.
const CAPTION_H: i32 = 18;

/// Высота строки заголовка наград и самой награды: по вертикали они стоят `CenterEx`.
const REWARD_H: i32 = 20;

/// Панели итога: победа — `PanelWin` с наградами и подписью выхода; поражение — `PanelMenuLose`.
fn outcome(f: &mut Form, res: &mut Res, v: &AbView) {
    let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
    let win = v.outcome == Some(Outcome::Win);
    let lose = v.outcome == Some(Outcome::Lose);
    if let Some(id) = f.find("PanelWin") {
        f.nodes[id].active = win;
    }
    if let Some(id) = f.find("PanelMenuLose") {
        f.nodes[id].active = lose;
    }
    let w = f.size.0;
    if win && let Some(item) = f.find("WinItem") {
        if f.find("WinText")
            .is_some_and(|t| f.nodes[t].text.is_empty())
        {
            f.set_text("WinText", &lang("FormAB.Win"));
        }
        let mut h = 0;
        // Строк наград столько, сколько наград: прежние лишние не видны.
        for n in &mut f.nodes {
            if n.name == "MvWinHead" {
                n.active = !v.rewards.is_empty();
            } else if let Some(i) = n.name.strip_prefix("MvWinItem") {
                n.active = i.parse().is_ok_and(|i: usize| i < v.rewards.len());
            }
        }
        if !v.rewards.is_empty() {
            let id = label(f, item, "MvWinHead");
            f.nodes[id].text = vec![lang("FormAB.WinItems")];
            f.nodes[id].pos = (0, 0);
            f.nodes[id].size = (w - 4, REWARD_H);
            f.nodes[id].p.insert("AlignY".into(), "CenterEx".into());
            f.nodes[id]
                .p
                .insert("TextColor".into(), "219,218,156".into());
            for (i, r) in v.rewards.iter().enumerate() {
                let id = label(f, item, &format!("MvWinItem{i}"));
                f.nodes[id].text = vec![r.clone()];
                f.nodes[id].pos = (0, 20 * (i as i32 + 1) + 5);
                f.nodes[id].size = (w - 4, REWARD_H);
                f.nodes[id].p.insert("AlignY".into(), "CenterEx".into());
            }
            h = 20 * (v.rewards.len() as i32 + 1) + 5;
        }
        let y = 30 * (v.rewards.len() as i32 + 1);
        let id = label(f, item, "MvWinExit");
        let text = v.exit_text.clone();
        f.nodes[id].text = vec![text.unwrap_or_else(|| lang("FormAB.TextExit"))];
        f.nodes[id].pos = (0, y);
        f.nodes[id].size = (w - 4, CAPTION_H);
        let ih = 30 + h + CAPTION_H - 1;
        f.nodes[item].size.1 = ih;
        for n in ["PanelWin", "WinShr", "PanelWinHide"] {
            if let Some(id) = f.find(n) {
                f.nodes[id].size.1 = 50 + ih + 20;
            }
        }
    }
    if lose && let Some(item) = f.find("LoseKeyPress") {
        if f.find("PanelLose")
            .is_some_and(|t| f.nodes[t].text.is_empty())
        {
            f.set_text("PanelLose", &lang("FormAB.MenuLose"));
        }
        let id = label(f, item, "MvLoseExit");
        let text = v.exit_text.clone();
        f.nodes[id].text = vec![text.unwrap_or_else(|| lang("FormAB.TextExit"))];
        f.nodes[id].pos = (0, 30);
        f.nodes[id].size = (w - 4, CAPTION_H);
        let ih = 30 + CAPTION_H;
        f.nodes[item].size.1 = ih;
        for n in ["PanelMenuLose", "LoseShr", "PanelLoseHide"] {
            if let Some(id) = f.find(n) {
                f.nodes[id].size.1 = 50 + ih + 20;
            }
        }
    }
}

/// Подсказка под курсором: у кнопки гнезда с орудием — `Help.ABWeapon1/2` с `<SelectKey>` и `<WeaponName>`.
fn help(f: &Form, res: &Res, v: &AbView) -> String {
    let Some(h) = f.hover else {
        return String::new();
    };
    let name = &f.nodes[h].name;
    // Значок бонуса: `Help.ABItem…`.
    if let Some(i) = name
        .strip_prefix("MvItemRing")
        .or_else(|| name.strip_prefix("MvItem"))
        .and_then(|d| d.parse::<usize>().ok())
    {
        return v
            .bonuses
            .get(i)
            .and_then(|b| build::lang(&res.cfg, b.help))
            .unwrap_or_default();
    }
    let Some(n) = name
        .strip_prefix('F')
        .and_then(|d| d.parse::<usize>().ok())
        .filter(|k| (1..=5).contains(k))
    else {
        return String::new();
    };
    let Some(w) = v.weapons[n - 1].as_ref() else {
        return String::new();
    };
    let key = if w.second {
        "Help.ABWeapon2"
    } else {
        "Help.ABWeapon1"
    };
    let wname = build::lang(
        &res.cfg,
        &format!("Items.Weapon.Name.{}", w.kind.saturating_sub(49)),
    )
    .unwrap_or_default();
    build::lang(&res.cfg, key)
        .unwrap_or_default()
        .replace("<SelectKey>", &n.to_string())
        .replace("<WeaponName>", &wname)
}

/// Корабль на экране: точка проекции, «перед горизонтом», размер квадрата, непрозрачность 0…1, поворот (радианы).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnScreen {
    pub at: [f32; 2],
    /// То же место без дроби — для станции.
    pub cut: [f32; 2],
    pub front: bool,
    pub size: f32,
    pub alpha: f32,
    pub rot: f32,
}

/// Байт угла на экране: `Round(град·256/360)`, 254…255 и 0…2 → 0.
pub fn screen_byte(deg: f64) -> u8 {
    let b = ((deg * 256.0 / 360.0).round() as i64).rem_euclid(256) as u8;
    if b >= 254 || b <= 2 { 0 } else { b }
}

/// Сторона горизонта и непрозрачность 0…255 корабля в точке глубины `z`: 255 перед горизонтом и 128 за ним, в
/// полосе ближнего и дальнего горизонта — линейный спад к 0.
pub fn horizon_alpha(cam: &Camera, z: f64) -> (bool, f64) {
    let z0 = cam.horizon_z(0.0);
    let (za, zb) = (cam.horizon_z(-15.0), cam.horizon_z(15.0));
    let (lo, hi) = (za.min(zb), za.max(zb));
    let front = z < z0;
    let mut a = if front { 255.0 } else { 128.0 };
    if z > lo && z < z0 {
        a *= (z0 - z) / (z0 - lo);
    } else if z >= z0 && z < hi {
        a *= (z - z0) / (hi - z0);
    }
    (front, a)
}

/// Проекция корабля: размер — диаметр перед горизонтом, вдвое меньше за ним; непрозрачность 255 / 128 с
/// линейным спадом к 0 у горизонта в полосе ближнего и дальнего горизонта; поворот — по направлению «вперёд».
pub fn on_screen(
    s: &Ship,
    cam: &Camera,
    centre: (f32, f32),
    r: f64,
    player: bool,
) -> Option<OnScreen> {
    let p = cam.project(to_xyz(s.pos.lon, s.pos.polar, r))?;
    let ahead = s.pos.moved(10.0, r);
    let q = cam.project(to_xyz(ahead.lon, ahead.polar, r))?;
    let (front, mut a) = horizon_alpha(cam, p.z);
    a *= (s.fade / 255.0).clamp(0.0, 1.0);
    if s.hidden {
        a *= if player { 0.5 } else { 0.2 };
    }
    let deg = azimuth_2d(p.x, p.y, q.x, q.y);
    let rot = f32::from(screen_byte(deg)) * std::f32::consts::TAU / 256.0;
    Some(OnScreen {
        at: [
            centre.0 + p.x.round_ties_even() as f32,
            centre.1 + p.y.round_ties_even() as f32,
        ],
        cut: [centre.0 + p.x.trunc() as f32, centre.1 + p.y.trunc() as f32],
        front,
        size: if front { s.diameter } else { s.diameter / 2.0 } as f32,
        alpha: (a / 255.0) as f32,
        rot,
    })
}

/// Спрайты кораблей одной стороны горизонта `front`; `k` — общий множитель
/// непрозрачности, `now` — мс показа для анимаций. Станция — родным размером файла по обе
/// стороны, без поворота.
#[allow(clippy::too_many_arguments)]
pub fn ship_draws(
    res: &mut Res,
    cache: &mut ShipArt,
    (anims, now): (&mut ShipAnims, u64),
    v: &AbView,
    cam: &Camera,
    centre: (f32, f32),
    r: f64,
    k: f32,
    front: bool,
) -> Vec<Draw> {
    let mut list: Vec<(&Ship, OnScreen)> = Vec::new();
    let all = std::iter::once((&v.player, true))
        .chain(v.enemies.iter().flatten().map(|e| (e, false)))
        .chain(v.allies.iter().map(|e| (e, false)));
    for (s, me) in all {
        if let Some(o) = on_screen(s, cam, centre, r, me)
            && o.front == front
            && o.alpha * k > 0.0
        {
            list.push((s, o));
        }
    }
    let full = crate::screens::settings::live().anim_ship;
    let mut out = Vec::new();
    for (s, o) in list {
        let art = ship_art(cache, res, &s.graph);
        let Some(p) = res.pic(&ship_key(art, s, full)) else {
            continue;
        };
        let uv = match &p.sheet {
            Some(sh) => {
                let art = art.cloned().unwrap_or_default();
                sh.uv(anims.frame(s.id, &art, sh, front, now))
            }
            None => [0.0, 0.0, 1.0, 1.0],
        };
        let inst = |center, half, rot| Inst {
            center,
            half,
            rot,
            color: [1.0, 1.0, 1.0, o.alpha * k],
            extra: [0.0; 4],
            uv,
        };
        let inst = if s.station() {
            let (w, h) = p.sheet.as_ref().map_or(p.size, |sh| sh.canvas);
            inst(o.cut, [w as f32 / 2.0, h as f32 / 2.0], 0.0)
        } else {
            let pivot = art.map_or((0.5, 0.5), |a| {
                (a.sme.0 / a.size.0.max(1.), a.sme.1 / a.size.1.max(1.))
            });
            let (px, py) = ((pivot.0 * o.size).round(), (pivot.1 * o.size).round());
            let (dx, dy) = (o.size / 2.0 - px, o.size / 2.0 - py);
            let (cs, sn) = (o.rot.cos(), o.rot.sin());
            let center = [o.at[0] + dx * cs - dy * sn, o.at[1] + dx * sn + dy * cs];
            inst(center, [o.size / 2.0; 2], o.rot)
        };
        out.push(Draw {
            tex: p.tex,
            pipe: Pipe::Sprite,
            inst,
        });
    }
    out
}

/// Полосы прочности — сетка: для видимых кораблей перед горизонтом, ширина — экранный диаметр, высота 3, верх
/// на `диаметр / 2` ниже центра; заполненная часть слева — переход сверху вниз от красного к белому, остаток — от
/// синего к белому.
pub fn bars(v: &AbView, cam: &Camera, centre: (f32, f32), r: f64) -> Vec<Vert> {
    let mut out = Vec::new();
    let all = std::iter::once((&v.player, true))
        .chain(v.enemies.iter().flatten().map(|e| (e, false)))
        .chain(v.allies.iter().map(|e| (e, false)));
    for (s, me) in all {
        let Some(o) = on_screen(s, cam, centre, r, me) else {
            continue;
        };
        if !o.front || s.max <= 0.0 || (s.hidden && !me) {
            continue;
        }
        let w = o.size;
        let x0 = o.at[0] - (w / 2.0).floor();
        let y0 = o.at[1] + (w / 2.0).floor();
        let done = (s.hp.max(0.0) / s.max * f64::from(w)).round() as f32;
        let white = [1.0, 1.0, 1.0, 1.0];
        quad(&mut out, [x0, y0, done, 3.0], [1.0, 0.0, 0.0, 1.0], white);
        quad(
            &mut out,
            [x0 + done, y0, w - done, 3.0],
            [0.0, 0.0, 1.0, 1.0],
            white,
        );
    }
    out
}

/// Прямоугольник `[x, y, w, h]` двумя треугольниками: сверху цвет `top`, снизу `bottom`.
fn quad(out: &mut Vec<Vert>, r: [f32; 4], top: [f32; 4], bottom: [f32; 4]) {
    if r[2] <= 0.0 || r[3] <= 0.0 {
        return;
    }
    let v = |x: f32, y: f32, c: [f32; 4]| Vert {
        pos: [x, y],
        color: c,
    };
    let (x1, y1) = (r[0] + r[2], r[1] + r[3]);
    out.extend([
        v(r[0], r[1], top),
        v(x1, r[1], top),
        v(r[0], y1, bottom),
        v(x1, r[1], top),
        v(x1, y1, bottom),
        v(r[0], y1, bottom),
    ]);
}
