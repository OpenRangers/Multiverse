//! Бой на экране системы без видеокарты: какие эффекты, вспышки, числа урона и взрывы видны на тике `t`.
//!
//! Всё здесь — функция от событий плёнки дня и номера тика: эффект не хранит хода, его вид на тике `t` считается
//! заново. Случайность — свой генератор клиента (зерно на день), не генератор мира.

use super::fx_clock::{FxClock, Lead};
use mv_core::Rng;
use mv_film::{Event, EventKind, FRAMES, Film, ShotEffect, TO_ASTEROID, TO_SHIP};

/// Наборов вспышек попадания `Data.Weapon.<1…5>`.
pub const HIT_SETS: u32 = 5;

/// Кто и когда поставил эффект: на паузе одни идут дальше, другие ждут ([`Fx::idle`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct By {
    /// Такт постановки; у взрыва — такт выстрела, который его вызовет.
    pub born: u32,
    /// Скрипт поставил его вне плёнки.
    pub own: bool,
}

impl By {
    fn film(born: u32) -> Self {
        Self { born, own: false }
    }

    /// Идёт ли он, пока часы суток стоят на такте `t`: в повторе (`replay`) — всё уже начатое, на паузе партии — только
    /// поставленное вне плёнки.
    fn goes(self, t: u32, replay: bool) -> bool {
        if replay { self.born <= t } else { self.own }
    }
}

/// Один выстрел — свой эффект.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    /// Тик постановки = шаг плёнки события.
    pub start: u32,
    pub from: u32,
    pub to: u32,
    pub look: ShotEffect,
    pub palette: u16,
    pub clip: u32,
    pub damage: i32,
    pub killed: bool,
    pub sound: bool,
    /// Число эффекта: выбор точек на корпусах и узор частиц, постоянное на всю жизнь эффекта.
    pub seed: u32,
    /// Набор вспышки попадания `1…5`; нет — у видов без вспышки.
    pub hit: Option<u8>,
    /// Чем была цель: корабль, астероид, предмет (`mv_film::TO_*`, протокол 7).
    pub to_kind: u8,
    /// Урон жаром звезды: число белым.
    pub heat: bool,
    /// Урон от взрыва предмета и тарана: число красным, и ноль тоже.
    pub red: bool,
    /// Чьей стороны цвет числа; нет — цели, у восстановления — стрелка.
    pub side: Option<u32>,
    /// Прожитое на паузе. Такты в запросах — часы суток, прибавляется оно само.
    pub lead: Lead,
}

pub(super) fn has_projectile(look: ShotEffect) -> bool {
    !matches!(
        look,
        ShotEffect::NoGraph
            | ShotEffect::Block(13)
            | ShotEffect::Shock
            | ShotEffect::Aura
            | ShotEffect::MissileHit
    )
}

impl Shot {
    /// Только число урона у корабля `ship`: удар астероида, жар звезды.
    fn number(start: u32, ship: u32, damage: i32, heat: bool, seed: u32) -> Self {
        Self {
            start,
            from: ship,
            to: ship,
            look: ShotEffect::NoGraph,
            palette: 0,
            clip: 0,
            damage,
            killed: false,
            sound: false,
            seed,
            hit: None,
            to_kind: TO_SHIP,
            heat,
            red: false,
            side: None,
            lead: Lead::default(),
        }
    }

    /// Снаряд, который снимает кнопка конца хода.
    pub(super) fn has_projectile(&self) -> bool {
        has_projectile(self.look)
    }

    /// Тик, когда кончился снаряд.
    pub fn proj_end(&self) -> u32 {
        self.start + span(self.look, self.clip)
    }

    /// Тик, после которого эффект снят: со вспышкой — её конец, даже если снаряд кончился раньше;
    /// без вспышки (виды 58, 59, 63, `NoGraph`) — конец снаряда. У вида 66 с живой целью — не позже анимации у цели.
    /// Число урона живёт столько же. Сколько длится вспышка, решают её картинки и часы `c`.
    pub fn end(&self, c: &FxClock) -> u32 {
        self.own_end(c).saturating_sub(self.lead.n())
    }

    /// [`Shot::end`] на часах самого эффекта, с прожитым на паузе.
    fn own_end(&self, c: &FxClock) -> u32 {
        let c = c.with(self.lead);
        let flash = self
            .hit
            .and_then(|v| c.flash_end(v, self.flash_start(c.left(v)?)));
        let end = flash.unwrap_or_else(|| self.proj_end());
        match anim_life(self.look, self.clip) {
            Some(life) if !self.killed => end.min(self.start + life),
            _ => end,
        }
    }

    /// Возраст эффекта на тике `t`; `None` — ещё не поставлен или уже снят.
    pub fn age(&self, t: u32, c: &FxClock) -> Option<u32> {
        let t = t + self.lead.n();
        (t >= self.start && t < self.own_end(c)).then(|| t - self.start)
    }

    /// Возраст снаряда (частиц или анимации) на тике `t`; `None` — его уже или ещё нет.
    pub fn proj_age(&self, t: u32) -> Option<u32> {
        let life = span(self.look, self.clip).max(anim_life(self.look, self.clip).unwrap_or(0));
        let t = t + self.lead.n();
        (t >= self.start && t < self.start + life).then(|| t - self.start)
    }

    /// Начало вспышки: когда у снаряда осталось не больше `left` тиков.
    pub fn flash_start(&self, left: u32) -> u32 {
        self.start + span(self.look, self.clip).saturating_sub(left)
    }

    /// Сдвиг числа урона от точки цели на тике `t`: `−(30, 30)` и ещё `(−1, −1)` за тик; `None` — числа
    /// нет (урон 0; у взрывов и тарана показывается и ноль) или эффект снят.
    pub fn number_shift(&self, t: u32, c: &FxClock) -> Option<f32> {
        if self.damage == 0 && !self.red || self.to_kind != TO_SHIP {
            return None;
        }
        self.age(t, c).map(|a| -30.0 - a as f32)
    }

    /// Надпись числа: урон, у восстановления — `+N`.
    pub fn number_text(&self) -> String {
        if self.damage < 0 {
            format!("+{}", -i64::from(self.damage))
        } else {
            self.damage.to_string()
        }
    }
}

/// Жизнь анимации у цели, если она длиннее снаряда: вид 66 — `W17`, 28 кадров по 2 тика.
fn anim_life(look: ShotEffect, clip: u32) -> Option<u32> {
    let frames = if clip > 0 { clip } else { 28 };
    (look == ShotEffect::Block(16)).then_some(2 * frames)
}

/// [`duration`] у анимации в `clip` кадров: столько живут виды, у которых кроме неё ничего нет.
fn span(look: ShotEffect, clip: u32) -> u32 {
    match look {
        _ if clip == 0 => duration(look),
        ShotEffect::Block(9) | ShotEffect::Shock | ShotEffect::Aura => 2 * clip,
        ShotEffect::Block(13) => clip,
        _ => duration(look),
    }
}

pub fn duration(look: ShotEffect) -> u32 {
    match look {
        ShotEffect::NoGraph => 50,
        ShotEffect::Nine => super::fx_dots::NINE_LIFE,
        ShotEffect::Shock => 56,
        // `FX_red` и другие — 39 кадров по 2 тика.
        ShotEffect::Aura => 78,
        // Анимация взрыва ракеты — отдельным `Blast`.
        ShotEffect::MissileHit => 3 * Blast::FRAMES - 4,
        ShotEffect::PdTurret => super::fx_dots::PD_LIFE,
        ShotEffect::Block(n) => match n {
            0 | 16 => 40,
            2 => 38,
            7 | 12 => 55,
            8 => 90,
            9 => 106,
            10 => 50,
            11 => 65,
            13 => 83,
            15 => 160,
            _ => 60,
        },
    }
}

/// Есть ли у вида вспышка попадания: у всех, кроме 58, 59, 63, Shock и NoGraph.
pub fn has_flash(look: ShotEffect) -> bool {
    matches!(look, ShotEffect::Nine | ShotEffect::PdTurret)
        || matches!(look, ShotEffect::Block(n) if !matches!(n, 8 | 9 | 13))
}

/// Взрыв гибели: обычный — `Expl0` или `Expl1`; у станции и большого корабля — пять `Expl0`.
#[derive(Clone, Debug, PartialEq)]
pub struct Boom {
    pub ship: u32,
    /// При смертельном ударе ракеты отдельного звука гибели нет.
    pub sound: bool,
    pub start: u32,
    /// 0 — `Expl0`, 1 — `Expl1`, 2 — таран доминатора, `Kamikaze`.
    pub expl: u8,
    /// Сдвиги четырёх добавочных взрывов большого корабля: 50…100 пикселей, угол случайный.
    pub extra: Vec<(f32, f32)>,
    /// Число эффекта — точка на корпусе, у которой взрывается таран.
    pub seed: u32,
    pub by: By,
    pub lead: Lead,
    /// Взрыв от `ShowEffect`: блок и палитра, чей `SoundExpl` звучит.
    pub block: Option<(String, u16)>,
}

/// Взрыв тарана — [`Boom::expl`].
pub const KAMIKAZE: u8 = 2;

impl Boom {
    /// Таран доминатора и способ 5 у `ShowEffect`: корабль сразу прозрачен, `Bm.Weapon.Kamikaze` — с того же шага.
    pub(super) fn kamikaze(ship: u32, start: u32, seed: u32) -> Self {
        Self {
            ship,
            sound: true,
            start,
            expl: KAMIKAZE,
            extra: vec![],
            seed,
            by: By::film(start),
            lead: Lead::default(),
            block: None,
        }
    }

    pub(super) fn new(ship: u32, start: u32, big: bool, rng: &mut Rng) -> Self {
        let expl = if big { 0 } else { rng.below(2) as u8 };
        let extra = if big {
            (0..4)
                .map(|_| {
                    let d = 50.0 + rng.below(51) as f32;
                    let a = rng.unit() as f32 * std::f32::consts::TAU;
                    (d * a.sin(), -d * a.cos())
                })
                .collect()
        } else {
            vec![]
        };
        Self {
            ship,
            sound: true,
            start,
            expl,
            extra,
            seed: 0,
            by: By::film(start),
            lead: Lead::default(),
            block: None,
        }
    }

    /// Кадров в анимации: `Expl0` — 72, `Expl1` — 115, `Kamikaze` — 33.
    pub fn frames(&self) -> u32 {
        match self.expl {
            0 => 72,
            KAMIKAZE => 33,
            _ => 115,
        }
    }

    /// Тик, с которого взрыва нет: кадр за 2 тика; таран — за 3 тика, всего `3N − 4`.
    pub fn end(&self) -> u32 {
        self.own_end().saturating_sub(self.lead.n())
    }

    fn own_end(&self) -> u32 {
        self.start
            + if self.expl == KAMIKAZE {
                3 * self.frames() - 4
            } else {
                2 * self.frames()
            }
    }

    /// Кадр взрыва на тике `t`; `None` — взрыва ещё нет или он кончился. У тарана на шаге постановки виден уже кадр 1.
    pub fn frame(&self, t: u32) -> Option<u32> {
        let t = t + self.lead.n();
        (t >= self.start && t < self.own_end()).then(|| {
            let k = t - self.start;
            if self.expl == KAMIKAZE {
                1 + k / 3
            } else {
                k / 2
            }
        })
    }

    /// Множитель прозрачности погибшего: от текущей до 0 за `кадров/2 − 1` тиков с начала взрыва; таранящий
    /// прозрачен сразу.
    pub fn fade(&self, t: u32) -> f32 {
        let t = t + self.lead.n();
        if t < self.start {
            return 1.0;
        }
        if self.expl == KAMIKAZE {
            return 0.0;
        }
        let k = (self.frames() / 2).saturating_sub(1).max(1);
        1.0 - ((t - self.start) as f32 / k as f32).min(1.0)
    }

    /// Корабль снят со сцены: взрыв дошёл до кадра `кадров div 3`. Большие корабли и станции к этому тику
    /// уже прозрачны (`fade` = 0), так что правило у всех одно.
    pub fn gone(&self, t: u32) -> bool {
        self.expl != KAMIKAZE && t + self.lead.n() >= self.start + self.frames() / 3 * 2
    }
}

/// Выпавший предмет: появляется в `from` на шаге `frame` и летит в `to` равными долями
/// оставшегося пути за шаг, то есть равномерно до конца дня.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    pub item: u32,
    pub frame: u16,
    pub from: (f32, f32),
    pub to: (f32, f32),
}

/// Взрыв в точке: разрушение астероида и сбитая ракета — `Bm.Asteroid.Des`,
/// удар ракеты — `MissileHit_normal`, конец полёта ракеты (столкновение, звезда, срок) — `Asteroid.Des`, оба —
/// кадр за 3 тика, всего `3N − 4` тиков. 80 кадров.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blast {
    pub start: u32,
    pub at: (f32, f32),
    /// Картинка `MissileHit_<палитра>` (удар ракеты), иначе `Asteroid.Des`.
    pub missile: bool,
    /// Палитра удара ракеты: из пути снаряда в плёнке.
    pub palette: u16,
    /// Кадров её анимации, как [`Shot::clip`].
    pub clip: u32,
    /// Эффект выстрела со снарядом снимается при нажатии конца хода.
    pub projectile: bool,
    /// Тиков на кадр: 1 у бомбы, 3 у ракеты и астероида, 4 у прочих предметов.
    pub takt: u32,
    pub by: By,
    /// Поставлен `ShowEffect`: звук выстрела уже решён при постановке, взрыв звучит из блока самого эффекта.
    pub script: bool,
    pub lead: Lead,
}

impl Blast {
    pub(super) fn sound_block(&self) -> &'static str {
        if self.takt == 3 && (self.missile || !self.script) {
            "MissileHit"
        } else {
            "Asteroid"
        }
    }
    pub const FRAMES: u32 = 80;

    /// Кадров анимации: удар ракеты с палитрой 1…3 — 78, иначе 80; у палитр модов — сколько есть.
    pub fn frames(&self) -> u32 {
        if self.takt == 1 {
            119
        } else if self.missile && self.clip > 0 {
            self.clip.max(2)
        } else if self.missile && (1..=3).contains(&self.palette) {
            78
        } else {
            Self::FRAMES
        }
    }

    /// Кадр на тике `t`; `None` — ещё нет или кончился. «Кадр за 3 тика» начинается с кадра 1.
    pub fn frame(&self, t: u32) -> Option<u32> {
        let t = t + self.lead.n();
        (t >= self.start && t < self.own_end())
            .then(|| u32::from(self.takt == 3) + (t - self.start) / self.takt)
    }

    pub fn end(&self) -> u32 {
        self.own_end().saturating_sub(self.lead.n())
    }

    fn own_end(&self) -> u32 {
        if self.takt == 3 {
            self.start + 3 * self.frames() - 4
        } else {
            self.start + self.frames() * self.takt
        }
    }
}

/// Звук плёнки у точки: уход и приход гипера, подбор предмета. Звучит один раз на тике
/// `start`, если точка на экране.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: u32,
    pub at: (f32, f32),
    /// Ключ `Sound.*`.
    pub key: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gate {
    /// Звезда, в которой стоят ворота.
    pub star: u32,
    /// Такт плёнки, с которого ворота стоят (для закрывающихся — 0).
    pub start: u32,
    /// Точка ворот в мире.
    pub at: (f32, f32),
    /// Поворот, градусы курса (0 — вверх, по часовой).
    pub angle: f32,
    /// Сторона квадрата картинки, точек мира.
    pub side: f32,
    /// Подпись под воротами.
    pub label: Option<String>,
    /// Ворота прошлых суток: закрываются.
    pub closing: bool,
    /// Эффект похитителя поверх ворот.
    pub effect: bool,
    /// Поставлены уже открытыми — круг с кадра 0.
    pub opened: bool,
}

impl Gate {
    /// Тактов на кадр.
    pub const TAKT: u32 = 5;

    /// Кадр `Bm.Gate2.00` на такте `t`; `None` — ворот нет (ещё не поставлены или закрылись).
    pub fn frame(&self, t: u32) -> Option<u32> {
        let k = t.checked_sub(self.start)? / Self::TAKT;
        if self.closing {
            return (k < 15).then_some(85 + k);
        }
        if self.opened {
            return Some(35 + k % 50);
        }
        Some(if k < 35 { k } else { 35 + (k - 35) % 50 })
    }

    /// Кадр эффекта похитителя `Bm.Gate2.GateEffect` на такте `t`: 70 кадров по 5 тактов с постановки ворот, один
    /// раз; `None` — эффекта нет или он кончился.
    pub fn effect_frame(&self, t: u32) -> Option<u32> {
        if !self.effect || self.closing {
            return None;
        }
        let k = t.checked_sub(self.start)? / Self::TAKT;
        (k < 70).then_some(k)
    }

    /// Ворота открыты (последовательность 1) — подпись видна.
    pub fn open(&self, t: u32) -> bool {
        !self.closing && self.frame(t).is_some_and(|f| f >= 35)
    }

    /// Те же ворота при новом открытии экрана системы между сутками, с такта `t`: открыты с кадра 0, эффекта нет.
    pub fn reopened(&self, t: u32) -> Gate {
        Gate {
            start: t,
            opened: true,
            effect: false,
            ..self.clone()
        }
    }

    /// Ворота из сейва, с такта `t`.
    pub fn saved(g: &mv_proto::GateInfo, star: u32, t: u32) -> Gate {
        Gate {
            star,
            start: t,
            at: (g.x, g.y),
            angle: g.angle,
            side: g.side,
            label: (!g.label.is_empty()).then(|| g.label.clone()),
            closing: false,
            effect: false,
            opened: true,
        }
    }

    pub fn closed_next_day(&self) -> Gate {
        Gate {
            start: 0,
            closing: true,
            ..self.clone()
        }
    }
}

/// Сторона ворот по размеру корабля на экране: `min(200, Round(1,5 · Size))`, половина — к чётному (63 → 94).
pub fn gate_side(size: u32) -> f32 {
    (1.5 * size as f32).round_ties_even().min(200.0)
}

/// Ворота суток плёнки: по событиям ухода и прихода гипера. `size(id)` — `Size` корабля,
/// `name(star)` — имя звезды для подписи.
pub fn gates_of(
    film: &Film,
    size: &dyn Fn(u32) -> u32,
    name: &dyn Fn(u32) -> Option<String>,
) -> Vec<Gate> {
    let track = |ship: u32| film.ships.iter().find(|t| t.id == ship);
    let mut out = Vec::new();
    for ev in &film.events {
        // (корабль, точка, звезда подписи, подпись, эффект, уход, шаг постановки).
        let (ship, gate, star, named, effect, out_way, step) = match ev.kind {
            EventKind::HyperOut {
                ship,
                to_star,
                gate,
                abducted,
                named,
                queued,
            } => (
                ship,
                gate,
                to_star,
                named,
                abducted || queued,
                true,
                u32::from(queued),
            ),
            EventKind::HyperIn {
                ship,
                from_star,
                gate,
                effect,
                named,
                ..
            } => (ship, gate, from_star, named, effect, false, 0),
            _ => continue,
        };
        // Уход: курс прямой части пути после разворота — у последнего ключа дорожки (там корабль исчезает), на байт
        // меньше. Приход: курс при появлении, развёрнутый на 180°.
        let t = track(ship);
        let angle = if out_way {
            t.and_then(|t| t.keys.last()).map_or(0.0, |k| k.angle) - 360.0 / 256.0
        } else {
            t.and_then(|t| t.keys.first()).map_or(0.0, |k| k.angle) + 180.0
        };
        out.push(Gate {
            star: film.star,
            start: u32::from(ev.frame.saturating_sub(1)) + step,
            at: gate,
            angle,
            side: gate_side(size(ship)),
            label: if named { name(star) } else { None },
            closing: false,
            effect,
            opened: false,
        });
    }
    out
}

/// Спрайт предмета снят с такта `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Removed {
    item: u32,
    at: u32,
    projectile: bool,
    by: By,
}

/// Корабль, который скрыл `ShowEffect` (способы 6 и 7) или снятый взрыв: с такта `at + fade` его нет.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hidden {
    pub ship: u32,
    pub at: u32,
    pub fade: u32,
    pub by: By,
}

/// Пуск ракеты: тик, вид с палитрой, точка.
pub type Launch = (u32, (u8, u16), (f32, f32));

/// Эффекты дня одной звезды.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fx {
    /// «Бертор»: тик, центр или получатель, палитра.
    pub waves: Vec<(i32, (f32, f32), u8)>,
    pub auras: Vec<(i32, u32, u8)>,
    items_removed: Vec<Removed>,
    pub script_hidden: Vec<Hidden>,
    pub shots: Vec<Shot>,
    pub booms: Vec<Boom>,
    pub drops: Vec<Drop>,
    pub blasts: Vec<Blast>,
    /// Новые пуски в текущих сутках.
    pub launches: Vec<Launch>,
    /// Ракеты, пущенные в эти сутки ([`Fx::missiles_today`]).
    pub fresh: Vec<u32>,
    /// Звуки гипера и подбора (протокол 40).
    pub cues: Vec<Cue>,
    /// Подобранные крюком предметы и кадр подбора: с этого кадра предмета нет.
    pub taken: Vec<(u32, u16)>,
    /// Втягиваемые крюком предметы — путь за день ([`Film::items`]).
    pub pulls: Vec<mv_film::AsteroidTrack>,
    /// В дне есть выстрелы (не только удары астероидов и жар).
    pub fight: bool,
    /// «Бой с игроком» — со своим кораблём: тогда тик — 18 мс.
    pub me_fight: bool,
    /// Прозрачность кораблей по пути дня: взлёт, посадка, прыжок, выход ([`PathAlpha`]).
    pub paths: Vec<PathAlpha>,
    /// Эффекты телепорта и похищения в точках системы ([`TeleFx`]), по кадрам.
    pub tele: Vec<TeleFx>,
}

/// Эффект `Effect.<name>` телепорта станции или похищения с кадра `frame`. `out` — уход
/// (`Some(true)`) или приход (`Some(false)`) самой станции `ship`: у станции со своими картинками перехода эффекта нет.
#[derive(Clone, Debug, PartialEq)]
pub struct TeleFx {
    pub frame: u16,
    pub ship: u32,
    pub at: (f32, f32),
    pub name: &'static str,
    pub scale: i32,
    pub out: Option<bool>,
}

/// Прозрачность корабля в плёнке: `α = α₀ + Δ·k` на `k`-м шаге пути от кадра
/// `from`, в плёнку — `Round(α)`, зажатая в 0…255. Шаги движения считаются между ключами записи.
/// Взлёт игрока сразу в прыжок отмечен событием HyperOut с queued.
#[derive(Clone, Debug, PartialEq)]
pub struct PathAlpha {
    pub ship: u32,
    pub from: u16,
    pub a0: f32,
    pub d: f32,
    /// Интервалы между ключами с разными координатами. None — для старой записи без дорожки.
    motion: Option<Vec<(u16, u16)>>,
    /// Ряд телепорта: у станции со своими картинками перехода не действует ([`Fx::with_pictures`]).
    tele: bool,
}

fn moved_steps(motion: Option<&[(u16, u16)]>, from: u16, to: u16) -> u16 {
    motion.map_or_else(
        || to.saturating_sub(from),
        |spans| {
            spans
                .iter()
                .map(|&(a, b)| b.min(to).saturating_sub(a.max(from)))
                .sum()
        },
    )
}

impl PathAlpha {
    /// Множитель прозрачности на кадре `frame` (0…1).
    pub fn at(&self, frame: u16) -> f32 {
        let k = f32::from(moved_steps(self.motion.as_deref(), self.from, frame));
        (self.a0 + self.d * k).round().clamp(0.0, 255.0) / 255.0
    }
}

impl Fx {
    /// Первый ключ есть и у ракет, оставшихся с прошлого дня. Их пуск уже звучал.
    /// На загрузке снимок мира служит предыдущей плёнкой (views.rs).
    fn started<'a>(
        previous: Option<&'a Film>,
        today: &'a Film,
    ) -> impl Iterator<Item = (&'a mv_film::MissileTrack, &'a mv_film::Key)> {
        let previous = previous.filter(|f| f.star == today.star);
        today.missiles.iter().filter_map(move |m| {
            let k = m.keys.first()?;
            let old = || previous.is_some_and(|f| f.missiles.iter().any(|old| old.id == m.id));
            (k.frame != 0 || !old()).then_some((m, k))
        })
    }

    pub(super) fn launches_today(previous: Option<&Film>, today: &Film) -> Vec<Launch> {
        Self::started(previous, today)
            .map(|(m, k)| (u32::from(k.frame), (m.kind, m.palette), (k.x, k.y)))
            .collect()
    }

    /// Ракеты, которых в начале суток не было.
    pub(super) fn missiles_today(previous: Option<&Film>, today: &Film) -> Vec<u32> {
        Self::started(previous, today).map(|(m, _)| m.id).collect()
    }

    /// Каждый видимый взрыв даёт свой звук, включая одновременные: блок, палитра, играть ли и звук выстрела.
    pub(super) fn blast_sounds(
        &self,
        (from, t): (u32, u32),
        visible: impl Fn((f32, f32)) -> bool,
    ) -> impl Iterator<Item = (&'static str, u16, bool)> {
        self.blasts
            .iter()
            .filter(move |b| b.lead.rings(b.start, from, t) && visible(b.at))
            .map(|b| (b.sound_block(), b.palette, !b.script))
    }

    /// Часы суток стоят на такте `t`, а сцене идут такты: начатое проживает ещё `n`
    /// тактов, чего плёнка ещё не поставила — ждёт ([`By::goes`]).
    pub(super) fn idle(&mut self, t: u32, n: u32, replay: bool) {
        if replay {
            for s in self.shots.iter_mut().filter(|s| s.start <= t) {
                s.lead.add(t, n);
            }
            let begun = |start: &mut i32| {
                if *start <= t as i32 {
                    *start -= n as i32;
                }
            };
            self.waves.iter_mut().for_each(|w| begun(&mut w.0));
            self.auras.iter_mut().for_each(|a| begun(&mut a.0));
        }
        for b in self.booms.iter_mut().filter(|b| b.by.goes(t, replay)) {
            b.lead.add(t, n);
        }
        for b in self.blasts.iter_mut().filter(|b| b.by.goes(t, replay)) {
            b.lead.add(t, n);
        }
        for r in &mut self.items_removed {
            if r.by.goes(t, replay) {
                r.at = r.at.saturating_sub(n);
            }
        }
        for h in self
            .script_hidden
            .iter_mut()
            .filter(|h| h.by.goes(t, replay))
        {
            let k = n.min(h.at);
            h.at -= k;
            h.fade = h.fade.saturating_sub(n - k);
        }
    }

    /// Есть ли такты, прожитые на паузе после прошлого разбора звуков.
    pub(super) fn unheard_idle(&self) -> bool {
        self.booms.iter().any(|b| b.lead.fresh()) || self.blasts.iter().any(|b| b.lead.fresh())
    }

    pub(super) fn heard(&mut self) {
        self.booms.iter_mut().for_each(|b| b.lead.heard());
        self.blasts.iter_mut().for_each(|b| b.lead.heard());
    }

    /// Какие рисунки и палитры нужны плёнке — чтобы узнать длину их анимаций до сборки.
    pub fn looks_of(film: &Film) -> std::collections::BTreeSet<(ShotEffect, u16)> {
        let shots = film.events.iter().filter_map(|e| match e.kind {
            EventKind::Shot {
                effect, palette, ..
            } => Some((effect, palette)),
            _ => None,
        });
        let missiles = film.missiles.iter();
        shots
            .chain(missiles.map(|m| (ShotEffect::MissileHit, m.palette)))
            .collect()
    }

    /// Эффекты по событиям плёнки. `big(id)` — станция или корабль с картинкой больше 128 пикселей; `clip` — кадров
    /// анимации у рисунка с палитрой.
    pub fn with_clips(
        film: &Film,
        seed: u32,
        big: &dyn Fn(u32) -> bool,
        clip: &dyn Fn(ShotEffect, u16) -> u32,
    ) -> Self {
        let mut rng = Rng::new(seed ^ film.day.wrapping_mul(0x9E37_79B9) ^ film.star);
        let mut fx = Fx {
            pulls: film.items.clone(),
            ..Fx::default()
        };
        for ev in &film.events {
            // Цвет числа у выстрела перед этим событием: 0 — числа нет.
            if let EventKind::ShotNumber { to, side } = ev.kind {
                if let Some(s) = fx.shots.last_mut().filter(|s| s.to == to) {
                    if side == 0 {
                        s.damage = 0;
                    } else {
                        s.side = Some(side);
                    }
                }
                continue;
            }
            // «Область» орудия мода — взрыв ракеты на корабле.
            if let EventKind::Shot {
                to,
                effect: ShotEffect::MissileHit,
                palette,
                ..
            } = ev.kind
            {
                let ship = film.ships.iter().find(|s| s.id == to);
                if let Some(p) = ship.and_then(|s| s.at(ev.frame.min(s.to))) {
                    fx.blasts.push(Blast {
                        start: u32::from(ev.frame),
                        at: (p.x, p.y),
                        missile: true,
                        palette,
                        clip: clip(ShotEffect::MissileHit, palette),
                        projectile: false,
                        takt: 3,
                        by: By::film(u32::from(ev.frame)),
                        script: false,
                        lead: Lead::default(),
                    });
                }
                continue;
            }
            // Взрыв предмета и таран: красное число на задетом корабле; погиб — взрыв на 50-м тике.
            if let EventKind::BlastDamage {
                ship,
                damage,
                killed,
            } = ev.kind
            {
                let shot = Shot {
                    killed,
                    red: true,
                    ..Shot::number(
                        u32::from(ev.frame),
                        ship,
                        damage,
                        false,
                        rng.below(u32::MAX),
                    )
                };
                if killed && fx.boom_of(ship).is_none() {
                    fx.booms.push(Boom {
                        by: By::film(shot.start),
                        ..Boom::new(ship, shot.proj_end(), big(ship), &mut rng)
                    });
                }
                fx.shots.push(shot);
                continue;
            }
            if let EventKind::Rammed { ship } = ev.kind {
                let seed = rng.below(u32::MAX);
                fx.booms
                    .push(Boom::kamikaze(ship, u32::from(ev.frame), seed));
                continue;
            }
            if let EventKind::Shot {
                from,
                to,
                to_kind,
                effect,
                palette,
                damage,
                killed,
                sound,
            } = ev.kind
            {
                let shot = Shot {
                    start: u32::from(ev.frame),
                    from,
                    to,
                    look: effect,
                    palette,
                    clip: clip(effect, palette),
                    damage,
                    killed,
                    sound,
                    seed: rng.below(u32::MAX),
                    hit: has_flash(effect).then(|| 1 + rng.below(HIT_SETS) as u8),
                    to_kind,
                    heat: false,
                    red: false,
                    side: None,
                    lead: Lead::default(),
                };
                fx.fight = true;
                // Предмет сгорел у звезды — с этого кадра его нет.
                if killed && to_kind == mv_film::TO_ITEM && from == 0 {
                    fx.taken.push((to, ev.frame));
                }
                // Взрыв — когда кончился снаряд; у `NoGraph` — на 50-м тике эффекта, это и есть его длина.
                if killed && to_kind == TO_SHIP && !fx.booms.iter().any(|b| b.ship == to) {
                    fx.booms.push(Boom {
                        by: By::film(shot.start),
                        ..Boom::new(to, shot.proj_end(), big(to), &mut rng)
                    });
                }
                fx.shots.push(shot);
            }
        }
        for ev in &film.events {
            fx.other(ev, big, &mut rng);
            fx.missile(film, ev, &mut rng, clip);
        }
        // Порядок MissileHit и Destroyed в одном кадре значения не имеет.
        for ev in &film.events {
            if let EventKind::MissileHit {
                target,
                to_kind: TO_SHIP,
                killed: true,
                ..
            } = ev.kind
                && let Some(boom) = fx.booms.iter_mut().find(|b| b.ship == target)
            {
                boom.sound = false;
            }
        }
        fx.fight |= !film.missiles.is_empty();
        fx.paths = path_alphas(film);
        fx.tele.sort_by_key(|t| t.frame);
        fx
    }

    /// Станции `pics` со своими картинками ухода и прихода: прозрачность не
    /// меняется (255). Эффекта телепорта у них тоже нет — его вместо картинок не ставит игра ([`TeleFx::out`]).
    pub fn with_pictures(&mut self, pics: &dyn Fn(u32) -> bool) {
        self.paths.retain(|p| !(p.tele && pics(p.ship)));
    }

    /// Ракеты и торпеды: попадание — взрыв `MissileHit` в точке снаряда и
    /// число урона у корабля; сбитый снаряд, столкновение, звезда и конец срока —
    /// `Asteroid.Des` по 3 тика. Палитра удара — из пути снаряда. Взрыв попадания — в позиции цели на шаге удара: корабля или
    /// астероида; в предмет — в точке снаряда (путей предметов в плёнке нет, на шаге удара они рядом).
    fn missile(
        &mut self,
        film: &Film,
        ev: &Event,
        rng: &mut Rng,
        clip: &dyn Fn(ShotEffect, u16) -> u32,
    ) {
        let t = u32::from(ev.frame);
        let at = |m: u32| {
            let tr = film.missiles.iter().find(|x| x.id == m)?;
            let last = tr.keys.last()?;
            tr.at(ev.frame.min(last.frame)).map(|p| (p.x, p.y))
        };
        match ev.kind {
            EventKind::MissileHit {
                missile,
                target,
                to_kind,
                damage,
                ..
            } => {
                let palette = film
                    .missiles
                    .iter()
                    .find(|x| x.id == missile)
                    .map_or(0, |x| x.palette);
                let target_at = match to_kind {
                    TO_SHIP => film
                        .ships
                        .iter()
                        .find(|x| x.id == target)
                        .and_then(|x| x.at(ev.frame)),
                    TO_ASTEROID => film
                        .asteroids
                        .iter()
                        .find(|x| x.id == target)
                        .and_then(|x| x.at(ev.frame)),
                    _ => None,
                };
                let item_at = || {
                    film.events.iter().find_map(|e| match e.kind {
                        EventKind::ItemImpact {
                            item,
                            at,
                            source: None,
                            ..
                        } if e.frame == ev.frame && item == target => Some(at),
                        _ => None,
                    })
                };
                let pos = if to_kind == mv_film::TO_ITEM {
                    item_at()
                } else {
                    target_at.map(|q| (q.x, q.y))
                };
                if let Some(p) = pos.or_else(|| at(missile)) {
                    self.blasts.push(Blast {
                        start: t,
                        at: p,
                        missile: true,
                        palette,
                        clip: clip(ShotEffect::MissileHit, palette),
                        projectile: false,
                        takt: 3,
                        by: By::film(t),
                        script: false,
                        lead: Lead::default(),
                    });
                }
                if to_kind == TO_SHIP && damage != 0 {
                    self.shots
                        .push(Shot::number(t, target, damage, false, rng.below(u32::MAX)));
                }
            }
            EventKind::MissileDown { missile, .. } => {
                if let Some(p) = at(missile) {
                    self.blasts.push(Blast {
                        start: t,
                        at: p,
                        missile: false,
                        palette: 0,
                        clip: 0,
                        projectile: false,
                        takt: 3,
                        by: By::film(t),
                        script: false,
                        lead: Lead::default(),
                    });
                }
            }
            _ => {}
        }
    }

    /// События без выстрела: гибель, выпавший предмет, удар астероида и жар (числа урона), разрушение астероида.
    fn other(&mut self, ev: &Event, big: &dyn Fn(u32) -> bool, rng: &mut Rng) {
        let t = u32::from(ev.frame);
        match ev.kind {
            EventKind::RadialEffect { palette, at, .. } => {
                self.waves.push((t as i32, at, palette));
            }
            EventKind::AuraEffect { ship, palette } => {
                self.auras.push((t as i32, ship, palette));
            }
            // Гибель без выстрела (астероид, жар и прочее) — обычный взрыв сразу.
            EventKind::Destroyed { ship } if !self.booms.iter().any(|b| b.ship == ship) => {
                self.booms.push(Boom::new(ship, t, big(ship), rng));
            }
            EventKind::ItemDropped { item, from, to, .. } => self.drops.push(Drop {
                item,
                frame: ev.frame,
                from,
                to,
            }),
            EventKind::AsteroidHit { target, damage, .. } if target != 0 && damage != 0 => {
                let s = Shot::number(t, target, damage, false, rng.below(u32::MAX));
                self.shots.push(s);
            }
            // Жар — только число: звука у него нет.
            EventKind::StarHeat { ship, damage, .. } if damage != 0 => {
                let s = Shot::number(t, ship, damage, true, rng.below(u32::MAX));
                self.shots.push(s);
            }
            EventKind::ItemImpact {
                item,
                at,
                source,
                method,
            } => {
                // Способ без своего взрыва — предмета просто нет с этого кадра.
                if !matches!(method, 1..=3 | 6 | 7) {
                    self.taken.push((item, ev.frame));
                }
                // «Снять на 10-м тике» — от начала самого выстрела, прихода снаряда не ждёт.
                let start = t + source.filter(|_| method != 6).map_or(0, duration);
                self.item_effect(
                    Some(item),
                    at,
                    start,
                    method,
                    source.is_some_and(has_projectile),
                    By::film(t),
                );
            }
            EventKind::AsteroidBroken { at, .. } => self.blasts.push(Blast {
                start: t,
                at,
                missile: false,
                palette: 0,
                clip: 0,
                projectile: false,
                takt: 3,
                by: By::film(t),
                script: false,
                lead: Lead::default(),
            }),
            // Гипер: звук у ворот на кадре 1 суток ухода и прихода; через похитителя — свой.
            EventKind::HyperOut { gate, abducted, .. } => self.cues.push(Cue {
                start: t,
                at: gate,
                key: if abducted {
                    "Sound.HyperJumpAbducted"
                } else {
                    "Sound.HyperJump"
                },
            }),
            EventKind::HyperIn {
                ship, gate, abduct, ..
            } => {
                self.cues.push(Cue {
                    start: t,
                    at: gate,
                    key: "Sound.HyperJump",
                });
                if let Some(at) = abduct {
                    self.tele.push(TeleFx {
                        frame: ev.frame,
                        ship,
                        at,
                        name: "CBAbductEffect",
                        scale: 50,
                        out: None,
                    });
                }
            }
            // Телепорт: уход и появление — в точке корабля; эффект ×0,5 у
            // переноса в той же звезде.
            EventKind::TeleportOut { ship, at, short } => {
                self.cues.push(Cue {
                    start: t,
                    at,
                    key: "Sound.TeleportOut",
                });
                self.tele.push(TeleFx {
                    frame: ev.frame,
                    ship,
                    at,
                    name: "TeleportOut",
                    scale: if short { 50 } else { 100 },
                    out: Some(true),
                });
            }
            EventKind::TeleportIn { ship, at, short } => {
                self.cues.push(Cue {
                    start: t,
                    at,
                    key: "Sound.TeleportIn",
                });
                self.tele.push(TeleFx {
                    frame: ev.frame,
                    ship,
                    at,
                    name: "TeleportIn",
                    scale: if short { 50 } else { 100 },
                    out: Some(false),
                });
            }
            EventKind::ItemTaken { item, ship, at } => {
                // GetItemFromStar убирает предмет без крюка и звука подбора.
                if ship != 0 {
                    self.cues.push(Cue {
                        start: t,
                        at,
                        key: "Sound.Take",
                    });
                }
                self.taken.push((item, ev.frame));
            }
            _ => {}
        }
    }

    /// Предмет подобран крюком к кадру `frame` — его больше не рисовать.
    pub fn taken_by(&self, item: u32, frame: u16) -> bool {
        self.taken.iter().any(|&(i, f)| i == item && f <= frame)
    }

    /// Есть ли в дне выстрелы: тогда тик — 18 мс.
    pub fn has_shots(&self) -> bool {
        self.fight
    }

    /// Взрыв предмета и снятие спрайта — разные моменты.
    pub(super) fn item_effect(
        &mut self,
        item: Option<u32>,
        at: (f32, f32),
        start: u32,
        method: u8,
        projectile: bool,
        by: By,
    ) {
        let (takt, delay) = match method {
            1 => (1, 39),
            2 => (3, 0),
            3 => (4, 64),
            6 => (0, 10),
            7 => (0, 0),
            _ => return,
        };
        if takt > 0 {
            self.blasts.push(Blast {
                start,
                at,
                missile: false,
                palette: 0,
                clip: 0,
                takt,
                projectile,
                by,
                script: false,
                lead: Lead::default(),
            });
        }
        if let Some(item) = item {
            self.items_removed.push(Removed {
                item,
                at: start + delay,
                projectile,
                by,
            });
        }
    }

    pub(super) fn item_removed(&self, item: u32, frame: u16, tick: u32) -> bool {
        self.taken_by(item, frame)
            || self
                .items_removed
                .iter()
                .any(|r| r.item == item && tick >= r.at)
    }

    /// При ручном конце хода убираются только выстрелы со снарядом.
    /// Убитый корабль не должен снова появиться вместо снятого взрыва.
    pub(super) fn dismiss_projectiles(&mut self) {
        let victims: Vec<_> = self
            .shots
            .iter()
            .filter(|s| s.has_projectile() && s.killed && s.to_kind == TO_SHIP)
            .map(|s| s.to)
            .collect();
        self.shots.retain(|s| !s.has_projectile());
        self.blasts.retain(|b| !b.projectile);
        for r in &mut self.items_removed {
            if r.projectile {
                r.at = 0;
            }
        }
        self.booms.retain(|b| !victims.contains(&b.ship));
        self.script_hidden
            .extend(victims.into_iter().map(|ship| Hidden {
                ship,
                at: 0,
                fade: 0,
                by: By::film(0),
            }));
    }

    /// Тик, после которого не осталось ни одного эффекта.
    pub fn end(&self, c: &FxClock) -> u32 {
        let s = self.shots.iter().map(|s| s.end(c)).max().unwrap_or(0);
        let b = self.booms.iter().map(Boom::end).max().unwrap_or(0);
        let r = self.blasts.iter().map(Blast::end).max().unwrap_or(0);
        s.max(b).max(r)
    }

    /// Взрыв корабля, если он погиб в этот день.
    pub fn boom_of(&self, ship: u32) -> Option<&Boom> {
        self.booms.iter().find(|b| b.ship == ship)
    }

    /// Как [`Fx::ship_fade`], но взрыв — на своём тике анимации `boom_t`.
    pub fn ship_fade_with(&self, ship: u32, t: u32, boom_t: u32) -> f32 {
        let script = self
            .script_hidden
            .iter()
            .any(|h| h.ship == ship && t >= h.at + h.fade);
        let script = if script { 0. } else { 1. };
        let boom = match self.boom_of(ship) {
            Some(b) if b.gone(boom_t) => 0.0,
            Some(b) => b.fade(boom_t),
            None => 1.0,
        };
        let frame = t.min(u32::from(FRAMES - 1)) as u16;
        let path = self
            .paths
            .iter()
            .rev()
            .find(|p| p.ship == ship && p.from <= frame)
            .map_or(1.0, |p| p.at(frame));
        boom * path * script
    }

    /// Где втягиваемый крюком предмет в кадре `frame`; `None` — за день не втягивался.
    pub fn pull_at(&self, item: u32, frame: u16) -> Option<(f32, f32)> {
        let p = self.pulls.iter().find(|t| t.id == item)?.at(frame)?;
        Some((p.x, p.y))
    }

    /// Где выпавший предмет в кадре `frame`: `None` — предмет не из выпавших за день; `Some(None)` — ещё не выпал. С
    /// первого втягивания крюком — по его дорожке: отпущенный летит дальше к своей точке.
    pub fn drop_at(&self, item: u32, frame: u16) -> Option<Option<(f32, f32)>> {
        let d = self.drops.iter().find(|d| d.item == item)?;
        if frame < d.frame {
            return Some(None);
        }
        let pulled = self.pulls.iter().find(|t| t.id == item);
        if let Some(p) = pulled
            .filter(|t| t.keys.first().is_some_and(|k| k.frame <= frame))
            .and_then(|t| t.at(frame))
        {
            return Some(Some((p.x, p.y)));
        }
        let span = f32::from((FRAMES - 1).saturating_sub(d.frame).max(1));
        let k = (f32::from(frame - d.frame) / span).min(1.0);
        Some(Some((
            d.from.0 + (d.to.0 - d.from.0) * k,
            d.from.1 + (d.to.1 - d.from.1) * k,
        )))
    }
}

/// Ход статичного эффекта `Effect.<имя>`: задержки файла не участвуют, кадр держится
/// `s = max(1; Round(k · 200 / N))` тактов. Эффект плёнки, не кончившийся к её последнему шагу, идёт дальше своим
/// таймером — кадр за `s · q` мс, между сутками ещё и кадр за каждые `s` тактов сцены.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StaticAnim {
    /// Множитель длительности.
    k: f64,
    /// Поставлен плёнкой суток.
    film: bool,
    ticks: u32,
    /// После последнего шага: кадр на этот миг, мс таймера и такты сцены.
    late: Option<(u32, f64, u32)>,
}

impl StaticAnim {
    /// `scale` — масштаб длительности в процентах; `ticks` — сколько тактов уже прошло после первого.
    pub fn new(scale: i32, film: bool, ticks: u32) -> Self {
        Self {
            k: f64::from(scale.max(1)) / 100.0,
            film,
            ticks,
            late: None,
        }
    }

    /// Тактов на кадр при `n` кадрах.
    fn takt(&self, n: u32) -> u32 {
        ((self.k * 200.0 / f64::from(n.max(1))).round_ties_even() as u32).max(1)
    }

    /// Позиция в последовательности из `n` кадров; `None` — эффект снят. `q` — мс таймера на такт.
    pub fn frame(&self, n: u32, q: f64) -> Option<u32> {
        let s = self.takt(n);
        match self.late {
            Some((base, ms, ticks)) => {
                let f = base + (ms / (f64::from(s) * q)) as u32 + ticks / s;
                (f < n).then_some(f)
            }
            None => (self.ticks <= n.saturating_sub(2) * s)
                .then(|| (1 + self.ticks / s).min(n.saturating_sub(1))),
        }
    }

    /// Шаги плёнки этого кадра с тактами паузы `idle`: в повторе (`replay`) они идут всем, на паузе партии
    /// эффект плёнки стоит вместе с ней, а поставленный вне плёнки идёт дальше.
    pub fn steps(&self, film: u32, idle: u32, replay: bool) -> u32 {
        film + if replay || !self.film { idle } else { 0 }
    }

    /// Прошло `film` шагов плёнки, `rest` тактов сцены после неё и `ms` показа; `over` — последний шаг уже был.
    pub fn advance(&mut self, n: u32, q: f64, (film, rest, ms): (u32, u32, f64), over: bool) {
        if !self.film {
            self.ticks = self.ticks.saturating_add(film).saturating_add(rest);
        } else if let Some((_, own, ticks)) = self.late.as_mut() {
            *own += ms;
            *ticks = ticks.saturating_add(rest);
        } else {
            self.ticks = self.ticks.saturating_add(film);
            if over && let Some(f) = self.frame(n, q) {
                self.late = Some((f, 0.0, rest));
            }
        }
    }
}

/// Прозрачность кораблей по событиям пути: взлёт — с 0, `+1,33875` за шаг; посадка и уход
/// в прыжок или дыру — с 510, `−510 / N` (`N` — шагов пути до события); выход из гипера — с −255, `+510 / N` (`N` —
/// шагов движения после выхода); выход из чёрной дыры — с 0, `+1,275` (поверх выхода из гипера того же кадра); дрон,
/// который в эти сутки вернётся в хозяина, — с 255, `−200 / N`; потерявший цель стыковки тает, как при ней, до места,
/// где встал.
pub fn path_alphas(film: &Film) -> Vec<PathAlpha> {
    let track = |ship: u32| film.ships.iter().find(|t| t.id == ship);
    let mut out = Vec::new();
    // При немедленном вылете из дока мир может записать только ворота, без отдельного Undock.
    let queued: std::collections::BTreeSet<_> = film
        .events
        .iter()
        .filter_map(|ev| match ev.kind {
            EventKind::HyperOut {
                ship, queued: true, ..
            } => Some(ship),
            _ => None,
        })
        .collect();
    for ev in &film.events {
        let p = |ship, from, a0, d| PathAlpha {
            ship,
            from,
            a0,
            d,
            motion: track(ship).map(|t| {
                t.keys
                    .windows(2)
                    .filter(|w| (w[0].x, w[0].y) != (w[1].x, w[1].y))
                    .map(|w| (w[0].frame, w[1].frame))
                    .collect()
            }),
            tele: false,
        };
        // Телепорт: по шагам суток, без учёта движения.
        let t = |ship, from, a0, d| PathAlpha {
            ship,
            from,
            a0,
            d,
            motion: None,
            tele: true,
        };
        match ev.kind {
            EventKind::TakeOff { ship, .. } | EventKind::Undock { ship, .. } => {
                if !queued.contains(&ship) {
                    out.push(p(ship, ev.frame, 0.0, 1.33875));
                }
            }
            EventKind::HyperOut {
                ship, queued: true, ..
            } => out.push(p(ship, track(ship).map_or(0, |t| t.from), 0.0, 5.1)),
            EventKind::JumpOut { ship, .. } if queued.contains(&ship) => {}
            EventKind::Land { ship, .. }
            | EventKind::Dock { ship, .. }
            | EventKind::JumpOut { ship, .. } => {
                let from = track(ship).map_or(0, |t| t.from).min(ev.frame);
                let mut path = p(ship, from, 510.0, 0.0);
                let n = moved_steps(path.motion.as_deref(), from, ev.frame);
                path.d = -510.0 / f32::from(n.max(1));
                out.push(path);
            }
            // Дальше корабль стоит, и прозрачность не меняется.
            EventKind::DockLost { ship, path } => {
                let from = track(ship).map_or(0, |t| t.from).min(ev.frame);
                out.push(p(ship, from, 510.0, -510.0 / f32::from(path.max(1))));
            }
            EventKind::JumpIn { ship, .. } => {
                // Конец движения — последний ключ, где корабль ещё сдвинулся.
                let end = track(ship)
                    .and_then(|t| {
                        t.keys
                            .windows(2)
                            .filter(|w| (w[1].x, w[1].y) != (w[0].x, w[0].y))
                            .map(|w| w[1].frame)
                            .max()
                    })
                    .unwrap_or(FRAMES - 1)
                    .max(ev.frame);
                let mut path = p(ship, ev.frame, -255.0, 0.0);
                let n = moved_steps(path.motion.as_deref(), ev.frame, end);
                path.d = 510.0 / f32::from(n.max(1));
                out.push(path);
            }
            EventKind::HoleOut { ship, .. } => out.push(p(ship, ev.frame, 0.0, 1.275)),
            // Дрон, долетающий до хозяина: с 255 до 55 к последнему узлу пути.
            EventKind::DroneReturn { ship } => {
                let mut path = p(ship, ev.frame, 255.0, 0.0);
                let n = moved_steps(path.motion.as_deref(), ev.frame, FRAMES - 1);
                path.d = -200.0 / f32::from(n.max(1));
                out.push(path);
            }
            // Уход телепортом — с 510 вниз: −7,65 за шаг у переноса в той же звезде, иначе −3,825; приход — с −255:
            // +7,65 у переноса, +3,825 из гипера.
            EventKind::TeleportOut { ship, short, .. } => {
                out.push(t(ship, ev.frame, 510.0, if short { -7.65 } else { -3.825 }));
            }
            EventKind::TeleportIn { ship, short, .. } => {
                out.push(t(ship, ev.frame, -255.0, if short { 7.65 } else { 3.825 }));
            }
            _ => {}
        }
    }
    out
}

/// Точка корпуса для конца эффекта: `(s mod ширина, (45452·s + 3247) mod высота)` картинки.
pub fn hull_point(seed: u32, w: u32, h: u32) -> (u32, u32) {
    let w = w.max(1);
    let h = h.max(1);
    let y = (45452u64 * u64::from(seed) + 3247) % u64::from(h);
    (seed % w, y as u32)
}

/// У игрока цвет определяется расой пилота даже при пиратском владельце корабля.
pub fn number_color(ship: &mv_proto::ShipInfo) -> [u8; 3] {
    ship.pilot_race
        .map(side_color)
        .or(ship.side_color)
        .unwrap_or_else(|| side_color(ship.owner))
}

/// Цвет стороны по владельцу корабля: малоки, пеленги, люди, фэяне, гаальцы, доминаторы (все серии), пираты (и клановые); 6 и прочее —
/// пурпурный. У корабля названной фракции скрипта цвет свой — [`ShipInfo::side_color`](mv_proto::ShipInfo).
pub fn side_color(owner: i32) -> [u8; 3] {
    match owner {
        0 => [255, 0, 0],
        1 => [0, 255, 0],
        2 => [0, 71, 234],
        3 => [255, 147, 241],
        4 => [237, 247, 62],
        5 => [97, 167, 190],
        7 => [255, 255, 255],
        _ => [255, 0, 255],
    }
}
