//! Экран ангара `ML.Hangar`: доступность кнопок починки, заправки и взлёта, проверка систем
//! (`PanelUp`), подсказки с ценой — расчёт по виду игрока и заполнение формы. Действия — команды серверу в
//! [`super::planet_ui`].
//!
//! «Не годится по технологии» (`CanNotUse`) — по флагу сервера у предмета [`ItemInfo::unfit`], станция в гипере —
//! [`MeView::docked_hyper`] (протокол 98).
//!
//! Места кораблей (`Ship0…8`) и их карточки — в [`super::planet_ui`] и [`super::pilot`] (`fill_hangar_others`).
//! Двигатель со скоростью ≤ 0 — тоже `CanNotUse`: скорость — характеристика `Speed` карточки предмета.

use crate::assets::Sheet;
use crate::forms::Form;
use crate::forms::SplitNl;
use mv_proto::{ItemInfo, MeView};

/// Виды бака и двигателя.
const TANK: u8 = 43;
const ENGINE: u8 = 44;

/// Что показывает ангар.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HangarView {
    pub hull: i32,
    pub hull_max: i32,
    pub fuel: u32,
    pub fuel_cap: u32,
    pub money: u64,
    pub free: i64,
    /// Цена починки корпуса и полной заправки; нет — не нужна.
    pub repair: Option<u32>,
    pub refuel: Option<u32>,
    pub tank: Option<ItemInfo>,
    pub engine: Option<ItemInfo>,
    /// Пристыкован к станции, а станция в гипере.
    pub station_hyper: bool,
}

/// Вид ангара из вида игрока.
///
/// Корабль — из вида игрока всегда (у станции «стола» планеты нет, а проверка взлёта нужна); цены — со стола места.
pub fn view(me: &MeView) -> Option<HangarView> {
    let desk = me.planet.as_ref();
    let worn = |k: u8| me.gear.iter().find(|g| g.kind == k && g.installed).cloned();
    Some(HangarView {
        hull: me.hull,
        hull_max: me.hull_max,
        fuel: me.fuel,
        fuel_cap: me.fuel_cap,
        money: u64::from(me.money),
        free: i64::from(me.free_space),
        repair: desk.and_then(|d| d.repair_hull),
        refuel: desk.and_then(|d| d.refuel),
        tank: worn(TANK),
        engine: worn(ENGINE),
        station_hyper: me.docked.is_some() && me.docked_hyper,
    })
}

/// Влияние строки проверки на взлёт.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fly {
    Good,
    Nearly,
    Bad,
}

/// Строка проверки: окончание ключа `FormHangar.<…>Status.<…>`, горит ли лампа, влияние на взлёт.
type Line = (&'static str, bool, Fly);

/// Износ и поломка предмета: сломан, состояние < 20 %, < 50 %.
fn wear(it: &ItemInfo) -> Option<&'static str> {
    if it.broken {
        Some("NeedRepair")
    } else if it.condition < 20.0 {
        Some("SmallDuration")
    } else if it.condition < 50.0 {
        Some("AverageDuration")
    } else {
        None
    }
}

/// Бак.
pub fn tank_line(v: &HangarView) -> Line {
    let Some(t) = &v.tank else {
        return ("Non", true, Fly::Bad);
    };
    if t.unfit {
        return ("CanNotUse", true, Fly::Bad);
    }
    if v.fuel == 0 {
        return ("Empty", true, Fly::Bad);
    }
    if let Some(w) = wear(t) {
        return (w, true, Fly::Nearly);
    }
    if v.fuel < v.fuel_cap {
        ("NeedFuel", false, Fly::Good)
    } else {
        ("Ok", false, Fly::Good)
    }
}

/// Двигатель.
pub fn engine_line(v: &HangarView) -> Line {
    let Some(e) = &v.engine else {
        return ("Non", true, Fly::Bad);
    };
    let no_speed = e.stats.iter().any(|s| s.label == "Speed" && s.value <= 0.0);
    if e.unfit || no_speed {
        return ("CanNotUse", true, Fly::Bad);
    }
    match wear(e) {
        Some(w) => (w, true, Fly::Nearly),
        None => ("Ok", false, Fly::Good),
    }
}

/// Итог проверки: ключ `TotalStatus.*` и можно ли лететь. После бака — `Bad` или «почти»; двигатель
/// не годен — `Bad`; годен — станция в гипере (`RuinInHyperSpace`), затем перегруз (`ShipOvercharging`), оба —
/// нельзя, независимо от бака; «почти» от двигателя — только если до этого лететь было можно.
pub fn total(v: &HangarView) -> (&'static str, bool) {
    let (_, _, tank) = tank_line(v);
    let (_, _, engine) = engine_line(v);
    let mut t = match tank {
        Fly::Bad => ("Bad", false),
        Fly::Nearly => ("Nearly", true),
        Fly::Good => ("Good", true),
    };
    if engine == Fly::Bad {
        return ("Bad", false);
    }
    if v.station_hyper {
        t = ("RuinInHyperSpace", false);
    }
    if v.free < 0 {
        t = ("ShipOvercharging", false);
    }
    if engine == Fly::Nearly && t.1 {
        t = ("Nearly", true);
    }
    t
}

/// Анимация ангара при настройке «анимация ангара»: ворота `AnimOpen` — один круг с открытия экрана, потом
/// последний кадр; через случайные 2…4 с один круг `AnimRnd`, и так по кругу. Без настройки — неподвижная
/// `OpenImage`.
#[derive(Clone, Debug)]
pub struct HangarAnim {
    gate_tick: u64,
    gate_deadline: Option<u64>,
    gate_step: usize,
    service: Option<(&'static str, u64)>,
    /// Начало следующего (или идущего) круга `AnimRnd`; 0 — ещё не назначено.
    rnd_at: u64,
    rng: u64,
    /// Диспетчер: 1 или 2 и начало его круга; `None` — круг ещё не начат (начальный кадр случайный).
    disp: Option<(u8, u64)>,
}

impl HangarAnim {
    pub fn new(now: u64) -> Self {
        Self {
            gate_tick: now,
            gate_deadline: None,
            gate_step: 0,
            service: None,
            rnd_at: 0,
            rng: now.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            disp: None,
        }
    }

    pub fn service(&mut self, key: &'static str, now: u64) {
        self.service = Some((key, now));
    }

    /// Следующее число генератора интерфейса.
    fn next(&mut self) -> u64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x
    }

    /// Диспетчер: после каждого круга первого с вероятностью 1/3 круг играет второй (`2Dispatcher2…`), после него —
    /// всегда первый; начальный кадр первого — случайный. Картинка и кадр — в `FaceI` / `FaceA`. `still` — «Анимация
    /// капитанов» выключена: стоит первый диспетчер, первым кадром.
    fn dispatcher(
        &mut self,
        f: &mut Form,
        now: u64,
        still: bool,
        sheet: &mut dyn FnMut(&str) -> Option<Sheet>,
    ) {
        if still {
            self.disp = None;
            self.dispatcher_frame(f, 1, 0);
            return;
        }
        let (who, at) = match self.disp {
            Some(d) => d,
            None => {
                let Some(s) = sheet(DISPATCHER[0].1) else {
                    return;
                };
                let len = loop_ms(&s).max(1);
                let at = now.saturating_sub(self.next() % len);
                self.disp = Some((1, at));
                (1, at)
            }
        };
        let Some(s) = sheet(DISPATCHER[usize::from(who - 1)].1) else {
            return;
        };
        let k = match s.frame_once(now.saturating_sub(at)) {
            Some(k) => k,
            None => {
                let next = if who == 1 && self.next().is_multiple_of(3) {
                    2
                } else {
                    1
                };
                self.disp = Some((next, now));
                0
            }
        };
        self.dispatcher_frame(f, self.disp.map_or(1, |d| d.0), k);
    }

    /// Кадр `k` диспетчера `who` (1, 2).
    fn dispatcher_frame(&self, f: &mut Form, who: u8, k: u32) {
        let (i, a) = DISPATCHER[usize::from(who - 1)];
        f.set_image("FaceI", i);
        f.set_image("FaceA", a);
        if let Some(id) = f.find("FaceA") {
            f.nodes[id].p.insert("MvFrame".into(), k.to_string());
            // Стартовой картинки у лица нет: буфер пустой, новый круг — поверх прошлого.
            f.nodes[id].p.insert("MvCarry".into(), "True".into());
        }
    }

    /// Пауза перед кругом `AnimRnd`: случайные 2…4 с (генератор интерфейса, не мира).
    fn pause(&mut self) -> u64 {
        2000 + self.next() % 2001
    }

    /// Следующий кадр ворот считается от предыдущего прохода цикла,
    /// в отличие от таймера прозрачности.
    fn gate(&mut self, now: u64, seq: &[(u32, u32)], count: u32) -> (u32, bool) {
        let len = if seq.is_empty() {
            count as usize
        } else {
            seq.len()
        };
        let previous = std::mem::replace(&mut self.gate_tick, now);
        if self.gate_deadline.is_some_and(|t| t <= now) && now > previous {
            self.gate_step = (self.gate_step + 1).min(len);
            self.gate_deadline = None;
        }
        let step = self.gate_step.min(len.saturating_sub(1));
        let (frame, delay) = seq.get(step).copied().unwrap_or((step as u32, 50));
        self.gate_deadline
            .get_or_insert(previous.saturating_add(u64::from(delay.max(1))));
        (frame.min(count.saturating_sub(1)), self.gate_step >= len)
    }

    /// Кадр анимаций на момент `now`; `sheet` — ход анимации по ключу картинки элемента.
    pub fn tick(
        &mut self,
        f: &mut Form,
        now: u64,
        on: bool,
        sheet: &mut dyn FnMut(&str) -> Option<Sheet>,
    ) {
        let still = !super::settings::live().anim_captain;
        self.dispatcher(f, now, still, sheet);
        f.set_active("OpenImage", !on);
        f.set_active("AnimOpen", on);
        let key = |f: &Form, n: &str| {
            let id = f.find(n)?;
            let v = f.nodes[id].param("Image")?;
            Some(crate::forms::layout::key_of(v).to_string())
        };
        let frame = |f: &mut Form, n: &str, k: u32| {
            if let Some(id) = f.find(n) {
                f.nodes[id].p.insert("MvFrame".into(), k.to_string());
            }
        };
        // Ответ сервера заново заполняет форму. Один круг услуги живёт независимо от этого обновления.
        for name in ["AnimFuel", "AnimRepair"] {
            let active = self.service.filter(|(k, _)| *k == name);
            f.set_active(name, active.is_some());
            if let Some((_, start)) = active
                && let Some(s) = key(f, name).and_then(|k| sheet(&k))
            {
                if let Some(k) = s.frame_once(now.saturating_sub(start)) {
                    frame(f, name, k);
                } else {
                    self.service = None;
                    f.set_active(name, false);
                }
            }
        }
        if !on {
            f.set_active("AnimRnd", false);
            return;
        }
        // Ворота: один круг, потом последний кадр.
        let open = key(f, "AnimOpen").and_then(|k| sheet(&k));
        let (k, done) = match &open {
            Some(s) => self.gate(now, &s.seq, s.n),
            None => self.gate(now, &[], 40),
        };
        frame(f, "AnimOpen", k);
        if !done {
            f.set_active("AnimRnd", false);
            return;
        }
        if self.rnd_at == 0 {
            self.rnd_at = now + self.pause();
        }
        let rnd = key(f, "AnimRnd").and_then(|k| sheet(&k));
        let playing = match (&rnd, now >= self.rnd_at) {
            (Some(s), true) => match s.frame_once(now - self.rnd_at) {
                Some(k) => {
                    frame(f, "AnimRnd", k);
                    true
                }
                None => {
                    self.rnd_at = now + self.pause();
                    false
                }
            },
            _ => false,
        };
        f.set_active("AnimRnd", playing);
    }
}

/// Диспетчеры ангара: картинка и анимация первого и второго.
const DISPATCHER: [(&str, &str); 2] = [
    ("Bm.Captain.2Dispatcheri", "Bm.Captain.2Dispatchera"),
    ("Bm.Captain.2Dispatcher2i", "Bm.Captain.2Dispatcher2a"),
];

/// Длина круга анимации, мс.
fn loop_ms(s: &Sheet) -> u64 {
    if s.seq.is_empty() {
        // Без последовательности — кадры по порядку по 50 мс (`Sheet::frame_once`).
        return u64::from(s.n) * 50;
    }
    s.seq.iter().map(|&(_, ms)| u64::from(ms.max(1))).sum()
}

/// Заполнить экран: диспетчер, кнопки, проверка систем.
pub fn fill(f: &mut Form, v: &HangarView, lang: &dyn Fn(&str) -> Option<String>) {
    // Диспетчер по умолчанию — первый; смену и кадр каждый кадр ставит [`HangarAnim::tick`].
    f.set_image("FaceI", DISPATCHER[0].0);
    f.set_image("FaceA", DISPATCHER[0].1);
    // Диспетчер — зеркалом по горизонтали.
    for k in ["FaceI", "FaceA"] {
        if let Some(id) = f.find(k) {
            f.nodes[id].p.insert("MvMirror".into(), "1".into());
        }
    }
    // Искры починки и заправка — только во время действия.
    f.set_active("AnimRepair", false);
    f.set_active("AnimFuel", false);
    let (fly_key, can_fly) = total(v);
    for (name, off) in [
        ("ButRepair", v.hull >= v.hull_max),
        ("ButRefuel", v.refuel.unwrap_or(0) == 0),
        ("ButTakeOff", !can_fly),
    ] {
        f.set_disabled(name, off);
    }
    let hull_bad = v.hull < v.hull_max;
    let hull = if hull_bad { "NeedRepair" } else { "Ok" };
    let (tank, tank_lamp, _) = tank_line(v);
    let (engine, engine_lamp, _) = engine_line(v);
    let Some(up) = f.find("PanelUp") else {
        return;
    };
    let lines = [
        (format!("FormHangar.HullStatus.{hull}"), hull_bad),
        (format!("FormHangar.FuelTankStatus.{tank}"), tank_lamp),
        (format!("FormHangar.EngineStatus.{engine}"), engine_lamp),
        (format!("FormHangar.TotalStatus.{fly_key}"), !can_fly),
    ];
    for (i, (key, lamp)) in lines.iter().enumerate() {
        if let Some(id) = f.find_under(up, &format!("Text{}", i + 1)) {
            let t = lang(key).unwrap_or_default();
            f.nodes[id].text = t.split_nl().map(str::to_string).collect();
        }
        if let Some(id) = f.find_under(up, &format!("Light{}", i + 1)) {
            f.nodes[id].active = *lamp;
        }
    }
    f.relayout();
}

/// Подсказка кнопки с ценой: к `Help.ButRepair` / `Help.ButRefuel` через пробел — `…Status.Cost` с ценой цветом
/// `255,240,100`.
pub fn help(
    key: &str,
    base: String,
    v: &HangarView,
    lang: &dyn Fn(&str) -> Option<String>,
) -> String {
    let (cost_key, price) = match key {
        "Help.ButRepair" if v.hull < v.hull_max => ("FormHangar.HullStatus.Cost", v.repair),
        "Help.ButRefuel" => ("FormHangar.FuelTankStatus.Cost", v.refuel),
        _ => return base,
    };
    match (price.filter(|&p| p > 0), lang(cost_key)) {
        (Some(p), Some(t)) => {
            let cost = t.replace("<Money>", &format!("<color=255,240,100>{p}</color>"));
            format!("{base} {cost}")
        }
        _ => base,
    }
}
