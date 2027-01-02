//! Плёнка дня: запись того, как двигались объекты одной звезды за день.
//!
//! День звезды — [`FRAMES`] кадров. Мир пишет плёнку, пока считает
//! день; клиент её только проигрывает. Планеты записываются параметрами орбиты (их положение — формула от кадра),
//! корабли — ключевыми кадрами с линейным переходом между ними. [`Film::sample`] — единственный способ получить
//! положения из плёнки: одинаковый код у всех клиентов даёт одинаковую картинку (проверка П0 Д2).
//!
//! Астероиды летят по гравитации звезды и записываются ключевыми точками, как корабли:
//! положение астероида в любом кадре — [`Film::sample_asteroids`].
//!
//! Ракеты и торпеды — дорожки [`MissileTrack`] с ключами, как у кораблей; снаряд виден с первого
//! ключа по последний — [`Film::sample_missiles`].

use serde::{Deserialize, Serialize};

/// Кадров в дне звезды.
pub const FRAMES: u16 = 201;
/// Шаг первого события хвоста после движения.
pub const TAIL_START: u16 = FRAMES + 1;

/// Длина тика плёнки, мс, по активности `a` 0…2 (18, 14, 10) и настройке `FilmSpeed`: 0 — +2, 1 — как есть, 2 — −2, 3 и больше — половина с округлением.
pub fn act_tick_ms(a: u8, film_speed: u8) -> f64 {
    let base = [18.0, 14.0, 10.0][usize::from(a.min(2))];
    match film_speed {
        0 => base + 2.0,
        1 => base,
        2 => base - 2.0,
        _ => (base / 2.0f64).round(),
    }
}

/// Длины тиков плёнки по порядку: первый — `I(a0)`; при `a1 ≠ a0` после каждого тика интервал
/// меняется на `(I(a1) − I(a0)) / 180`, пока не дойдёт до `I(a1)`; таймер ставится с округлённым интервалом.
fn act_ticks(a0: u8, a1: u8, film_speed: u8) -> impl Iterator<Item = f64> {
    let (i0, i1) = (act_tick_ms(a0, film_speed), act_tick_ms(a1, film_speed));
    let d = (i1 - i0) / 180.0;
    std::iter::successors(Some(i0), move |&iv| {
        let next = iv + d;
        Some(if (d >= 0.0 && next >= i1) || (d < 0.0 && next <= i1) {
            i1
        } else {
            next
        })
    })
    .map(f64::round)
}

/// Начало тика `n` плёнки, мс от её начала.
pub fn act_tick_at(a0: u8, a1: u8, film_speed: u8, n: u32) -> f64 {
    act_ticks(a0, a1, film_speed).take(n as usize).sum()
}

/// Номер тика на `ms` от начала плёнки (обратное к [`act_tick_at`]); после смены (не дальше 182 тиков) интервал
/// постоянный — счёт без перебора.
pub fn act_tick_of(a0: u8, a1: u8, film_speed: u8, ms: f64) -> u32 {
    const SMOOTH: u32 = 182;
    let mut t = 0.0;
    let mut n = 0u32;
    for step in act_ticks(a0, a1, film_speed).take(SMOOTH as usize) {
        if t + step > ms {
            return n;
        }
        t += step;
        n += 1;
    }
    let last = act_tick_ms(a1, film_speed).round().max(1.0);
    let more = ((ms - t) / last)
        .floor()
        .clamp(0.0, f64::from(u32::MAX / 4));
    n + more as u32
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanetTrack {
    pub id: u32,
    /// Радиус орбиты.
    pub r: f32,
    /// Угол орбиты в начале дня, градусы.
    pub angle0: f32,
    /// Сдвиг угла за день, градусы.
    pub speed: f32,
}

impl PlanetTrack {
    pub fn at(&self, frame: u16) -> (f32, f32) {
        let t = f32::from(frame) / f32::from(FRAMES - 1);
        let a = (self.angle0 + self.speed * t).to_radians();
        (self.r * a.sin(), -self.r * a.cos())
    }
}

/// Ключевая точка астероида: положение в единицах системы.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PointKey {
    pub frame: u16,
    pub x: f32,
    pub y: f32,
}

/// Путь астероида за день: ключевые точки по возрастанию кадра, между ними — линейно; виден весь день.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AsteroidTrack {
    pub id: u32,
    pub keys: Vec<PointKey>,
}

impl AsteroidTrack {
    /// Положение в кадре (до первого ключа и после последнего — крайние точки).
    pub fn at(&self, frame: u16) -> Option<Pose> {
        let i = self.keys.partition_point(|k| k.frame <= frame);
        let (x, y) = if self.keys.is_empty() {
            return None;
        } else if i == 0 {
            (self.keys[0].x, self.keys[0].y)
        } else if i == self.keys.len() {
            (self.keys[i - 1].x, self.keys[i - 1].y)
        } else {
            let (a, b) = (self.keys[i - 1], self.keys[i]);
            let t = f32::from(frame - a.frame) / f32::from(b.frame - a.frame).max(1.0);
            (a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
        };
        Some(Pose {
            id: self.id,
            x,
            y,
            angle: 0.0,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub frame: u16,
    pub x: f32,
    pub y: f32,
    /// Куда смотрит нос, градусы.
    pub angle: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShipTrack {
    pub id: u32,
    /// Ключевые кадры по возрастанию; между ними — линейно.
    pub keys: Vec<Key>,
    /// Корабль виден с кадра `from` по кадр `to` включительно (сел на планету, прыгнул, появился — короче дня).
    pub from: u16,
    pub to: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum EventKind {
    Land {
        ship: u32,
        planet: u32,
    },
    TakeOff {
        ship: u32,
        planet: u32,
    },
    JumpOut {
        ship: u32,
        to_star: u32,
    },
    JumpIn {
        ship: u32,
        from_star: u32,
    },
    /// Одно попадание: эффект от объекта `from` к кораблю `to`. Цепь — событие на каждый
    /// перескок (`from` — предыдущая цель); площадь цели — к цели и от цели к каждому задетому; площадь вокруг
    /// стрелка — от стрелка к каждому задетому; взрыв при гибели — от взорвавшегося к каждому задетому.
    Shot {
        from: u32,
        to: u32,
        /// Чем была цель `to`: [`TO_SHIP`], [`TO_ASTEROID`] или [`TO_ITEM`] — номера кораблей, астероидов и предметов
        /// пересекаются.
        to_kind: u8,
        /// Какой блок рисовать.
        effect: ShotEffect,
        /// Палитра: параметр `ShotVisual` особого модуля орудия, иначе палитра своего орудия мода, иначе 0. С версии 185 —
        /// больше байта (у модов SRU — до 444).
        palette: u16,
        /// Урон корпусу цели этим попаданием; 0 — числа нет; отрицательное — восстановление стрелка (высасывание).
        damage: i32,
        /// Цель погибла этим попаданием.
        killed: bool,
        /// Играть ли звук выстрела (нет у перескоков цепи и у вторых и следующих попаданий площади вокруг стрелка).
        sound: bool,
    },
    /// Корабль погиб; его дорожка кончается на этом кадре.
    Destroyed {
        ship: u32,
    },
    /// Предмет `item` вида `kind` выпал: появился в точке `from` и летит до точки `to`, где
    /// лежит в конце суток.
    ItemDropped {
        item: u32,
        kind: u8,
        from: (f32, f32),
        to: (f32, f32),
    },
    /// Удар астероида на шаге удара: о корабль или станцию `target` с уроном корпусу `damage`
    /// (`killed` — корабль погиб); `target` = 0 — удар о планету или звезду, урона нет. Следом идёт
    /// [`EventKind::AsteroidBroken`].
    AsteroidHit {
        asteroid: u32,
        target: u32,
        damage: i32,
        killed: bool,
    },
    /// Астероид уничтожен (ударом или выстрелом) в точке `at`. Тут же он возрождается с тем же номером: его дорожка
    /// в плёнке в этом кадре скачком переходит в новую точку.
    AsteroidBroken {
        asteroid: u32,
        at: (f32, f32),
    },
    /// Жар звезды на одном из трёх шагов жара: урон корпусу корабля `ship`; `killed` — погиб.
    StarHeat {
        ship: u32,
        damage: i32,
        killed: bool,
    },
    /// Снаряд `missile` попал в объект `target` вида `to_kind` ([`TO_SHIP`], [`TO_ASTEROID`],
    /// [`TO_ITEM`], [`TO_MISSILE`]): урон корпусу корабля `damage` (у прочих 0), `killed` — корабль погиб или объект
    /// уничтожен. Побочное попадание торпеды — отдельное событие с тем же снарядом.
    MissileHit {
        missile: u32,
        target: u32,
        to_kind: u8,
        damage: i32,
        killed: bool,
    },
    /// Снаряд `missile` сбит выстрелом корабля `by` (0 — столкнулся с другим снарядом или звездой,
    /// вышел срок).
    MissileDown {
        missile: u32,
        by: u32,
    },
    /// Чёрная дыра `hole` вида `kind` открылась в точке `at` звезды. С этого кадра она видна.
    HoleOpened {
        hole: u32,
        kind: i32,
        at: (f32, f32),
    },
    /// Чёрная дыра `hole` вида `kind` в точке `at` закрылась: до этого кадра она видна.
    HoleClosed {
        hole: u32,
        kind: i32,
        at: (f32, f32),
    },
    /// Начало ухода в гипер: в эти сутки корабль начинает путь ухода — кадр 1 (не кадр
    /// исчезновения: его пишет [`EventKind::JumpOut`]). `gate` — точка ворот: от последнего узла прямого начала пути
    /// (курс ещё как в начале суток) на 180 вперёд по курсу; `abducted` — корабль «похищен кланом» (звук
    /// `Sound.HyperJumpAbducted`, у ворот эффект похитителя). У входа в дыру этого события нет. С протокола 40.
    /// `named` — под воротами подпись звезды назначения; `queued` — перелёт игрока по очереди. С протокола 105.
    HyperOut {
        ship: u32,
        to_star: u32,
        gate: (f32, f32),
        abducted: bool,
        #[serde(default)]
        named: bool,
        #[serde(default)]
        queued: bool,
    },
    /// Приход из гипера (не из дыры): кадр 1; `gate` — точка ворот на пути прихода, 150 не доходя до его конца. Звук
    /// `Sound.HyperJump` — и при похищении. Появление корабля — по-прежнему [`EventKind::JumpIn`] на кадре 0.
    /// `effect` — эффект похитителя у ворот (похищен или игрок перелёта по очереди), `named` — подпись звезды, откуда
    /// пришёл (те же условия, что у ухода). С протокола 105. `abduct` — похищенный базой `CB` пришёл в её точку: эффект `Effect.CBAbductEffect` (×0,5) в этой точке с кадра события. С протокола 135.
    HyperIn {
        ship: u32,
        from_star: u32,
        gate: (f32, f32),
        #[serde(default)]
        effect: bool,
        #[serde(default)]
        named: bool,
        #[serde(default)]
        abduct: Option<(f32, f32)>,
    },
    /// Вход в чёрную дыру `hole`: тот же кадр, что у [`EventKind::JumpOut`] этого корабля; звука гипера у дыры нет.
    HoleIn {
        ship: u32,
        hole: u32,
    },
    /// Выход из чёрной дыры `hole`: кадр 0, вместе с [`EventKind::JumpIn`].
    HoleOut {
        ship: u32,
        hole: u32,
    },
    TeleportOut {
        ship: u32,
        at: (f32, f32),
        short: bool,
    },
    TeleportIn {
        ship: u32,
        at: (f32, f32),
        short: bool,
    },
    /// Корабль `ship` подобрал предмет `item` крюком: кадр шага подбора (как у боя), `at` —
    /// где предмет был в этот момент. С этого кадра предмета нет.
    /// Корабль 0 — скрипт убрал предмет через GetItemFromStar без звука подбора.
    ItemTaken {
        item: u32,
        ship: u32,
        at: (f32, f32),
    },
    /// Стыковка со станцией `station` в этот день: как [`EventKind::Land`] —
    /// кадр, когда корабль пристыкован и снят со сцены; путь дня тает с 510 по `−510 / N`. С протокола 112.
    Dock {
        ship: u32,
        station: u32,
    },
    /// Вылет со станции `station`: как [`EventKind::TakeOff`] — кадр 0, корабль проявляется с 0 по `+1,33875`. С
    /// протокола 112.
    Undock {
        ship: u32,
        station: u32,
    },
    /// Гибель предмета. У ракеты нет
    /// собственного снаряда выстрела. Цепная реакция идёт через NoGraph.
    ItemImpact {
        item: u32,
        at: (f32, f32),
        source: Option<ShotEffect>,
        method: u8,
    },
    /// Волна «Бертора» остаётся в точке излучения.
    RadialEffect {
        ship: u32,
        palette: u8,
        at: (f32, f32),
    },
    /// Срабатывание усиления на получателе. Анимация движется с ним.
    AuraEffect {
        ship: u32,
        palette: u8,
    },
    /// Число урона предыдущего [`EventKind::Shot`] по кораблю `to`: цвет — стороны
    /// корабля `side`, 0 — числа нет, хотя урон нанесён. Идёт в плёнке сразу за своим выстрелом. С протокола 182.
    ShotNumber {
        to: u32,
        side: u32,
    },
    /// Дрон `ship` возвращается в хозяина и в эти сутки долетает: кадр 0, прозрачность падает с
    /// 255 до 55 к концу его пути. С протокола 182.
    DroneReturn {
        ship: u32,
    },
    /// Урон корпусу корабля `ship` от взрыва предмета или от тарана доминатора: эффект `NoGraph`
    /// на самом корабле с красным числом — и при уроне 0; `killed` — погиб, взрыв гибели на 50-м тике. В «бой с игроком»
    /// не входит. С протокола 182.
    BlastDamage {
        ship: u32,
        damage: i32,
        killed: bool,
    },
    /// Доминатор `ship` пошёл на таран и взорвался: корабль сразу прозрачен, анимация
    /// `Bm.Weapon.Kamikaze` и звук — с этого же кадра. С протокола 182.
    Rammed {
        ship: u32,
    },
    /// Станция или корабль, к которым `ship` в эти сутки долетал на стыковку, погибли: с этого кадра он стоит до конца плёнки с последней прозрачностью. `path` — узлов во всём пути:
    /// прозрачность — с 510 по `−510 / path` за шаг. С протокола 191.
    DockLost {
        ship: u32,
        path: u16,
    },
}

/// Цель выстрела — корабль, астероид, предмет в космосе (поле `to_kind` события [`EventKind::Shot`]).
pub const TO_SHIP: u8 = 0;
pub const TO_ASTEROID: u8 = 1;
pub const TO_ITEM: u8 = 2;
/// Цель — снаряд.
pub const TO_MISSILE: u8 = 3;

/// Блок эффекта выстрела.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ShotEffect {
    /// Блок `n` = вид орудия − 50.
    Block(u8),
    /// Вспышки-«звёздочки» побочного попадания площади вида 58.
    Nine,
    /// Только число урона: побочное площади 59 и 63, высасывание.
    NoGraph,
    /// Урон шоком (боевой статус): анимация блока `Shock` (`Bm.Weapon.W17`) на цели и число.
    /// С версии протокола 118.
    Shock,
    /// Турель ПРО по снаряду. Протокол 167.
    PdTurret,
    /// Взрыв `MissileHit` на корабле — «область» орудия мода. С протокола 182.
    MissileHit,
    /// Анимация блока `AuraEffect` на цели и число — «вторичная» графика орудий модов. С протокола 185.
    Aura,
}

/// Путь снаряда за день: вид орудия (53, 64, 67) и ключи — кадр, точка, курс;
/// между ключами — линейно. Снаряд виден с первого ключа по последний: пущенный в этот день появляется в кадре пуска,
/// уничтоженный или попавший пропадает в кадре события.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MissileTrack {
    pub id: u32,
    pub kind: u8,
    pub keys: Vec<Key>,
    /// Пустивший (0 — нет): «бой с игроком» у стрелка попадания. С протокола 140.
    #[serde(default)]
    pub owner: u32,
    /// Палитра удара `MissileHit`: `ShotVisual` особого модуля снаряда, иначе 0. С протокола
    /// 140.
    #[serde(default)]
    pub palette: u16,
    /// Суффикс графики и ключа текста. В старых плёнках определяется по виду.
    #[serde(default)]
    pub graph: String,
    #[serde(default)]
    pub special_name: String,
    /// Класс и номер цели для строки карточки.
    #[serde(default)]
    pub target: (u8, u32),
    /// Скорость, нижняя и верхняя границы урона.
    /// В старых плёнках нет показаний.
    #[serde(default)]
    pub readout: Option<(i32, i32, i32)>,
}

impl MissileTrack {
    pub fn graph_code(&self) -> &str {
        if !self.graph.is_empty() {
            return &self.graph;
        }
        match self.kind {
            64 => "15",
            67 => "18",
            _ => "4",
        }
    }

    /// Положение в кадре; вне `[первый ключ, последний ключ]` — нет.
    pub fn at(&self, frame: u16) -> Option<Pose> {
        let first = self.keys.first()?;
        let last = self.keys.last()?;
        if frame < first.frame || frame > last.frame {
            return None;
        }
        let i = self.keys.partition_point(|k| k.frame <= frame);
        let (x, y, angle) = if i == self.keys.len() {
            (last.x, last.y, last.angle)
        } else {
            let (a, b) = (self.keys[i - 1], self.keys[i]);
            let t = f32::from(frame - a.frame) / f32::from(b.frame - a.frame).max(1.0);
            (
                a.x + (b.x - a.x) * t,
                a.y + (b.y - a.y) * t,
                lerp_angle(a.angle, b.angle, t),
            )
        };
        Some(Pose {
            id: self.id,
            x,
            y,
            angle,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub frame: u16,
    pub kind: EventKind,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Film {
    pub star: u32,
    pub day: u32,
    pub planets: Vec<PlanetTrack>,
    pub ships: Vec<ShipTrack>,
    pub events: Vec<Event>,
    /// Астероиды звезды.
    pub asteroids: Vec<AsteroidTrack>,
    /// Ракеты и торпеды звезды.
    #[serde(default)]
    pub missiles: Vec<MissileTrack>,
    /// Перехватчики суток: пары «цель — источник». С протокола 140.
    #[serde(default)]
    pub swarm: Vec<(u32, u32)>,
    /// Предметы, которые крюк втягивал за день: путь по шагам втягивания — ключ на кадре шага
    /// с точкой после него, перед первым шагом (и перед шагом после паузы) — прежняя точка. Подобранный исчезает на
    /// кадре события [`EventKind::ItemTaken`] — последнем ключе. С протокола 126.
    #[serde(default)]
    pub items: Vec<AsteroidTrack>,
    /// Эффекты скриптов `ShowStaticEffect` посреди суток: на кадре шага вызова. С протокола 134.
    #[serde(default)]
    pub fx: Vec<ScriptFx>,
    /// Цели камеры при показе суток, в порядке расчёта. Старые записи без них.
    #[serde(default)]
    pub camera: Vec<CameraEvent>,
}

/// Личная цель камеры. Приоритет у всех событий один.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraEvent {
    pub ship: u32,
    pub frame: u16,
    pub start: (f32, f32),
    pub end: (f32, f32),
}

/// Эффект скрипта в плёнке: кадр, имя (`Effect.<имя>`), точка системы, масштаб длительности в процентах.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScriptFx {
    pub frame: u16,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub scale: i32,
    /// Параметры ShowEffect. Без них и без звука — прежний статический эффект.
    #[serde(default)]
    pub shot: Option<ScriptShot>,
    /// FilmSound: номер объекта звука. 0 — объекта нет, звук молчит.
    #[serde(default)]
    pub sound: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScriptShot {
    /// Номер палитры блока, у ауры и волны — серия; рисунок задаёт только имя эффекта.
    pub kind: i32,
    pub target: Option<u32>,
    pub from: Option<(f32, f32)>,
    pub damage: i32,
    pub death: i32,
    pub sound: bool,
    pub rgb: Option<[u8; 3]>,
    /// Набор вспышки попадания: −1 — по обычному правилу, 0 — нет, иначе — именно этот.
    pub variant: i32,
}

/// Положение объекта в кадре.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub angle: f32,
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let d = (b - a + 540.0).rem_euclid(360.0) - 180.0;
    a + d * t
}

impl ShipTrack {
    pub fn at(&self, frame: u16) -> Option<Pose> {
        if frame < self.from || frame > self.to || self.keys.is_empty() {
            return None;
        }
        let i = self.keys.partition_point(|k| k.frame <= frame);
        let (x, y, angle) = if i == 0 {
            let k = self.keys[0];
            (k.x, k.y, k.angle)
        } else if i == self.keys.len() {
            let k = self.keys[i - 1];
            (k.x, k.y, k.angle)
        } else {
            let a = self.keys[i - 1];
            let b = self.keys[i];
            let span = f32::from(b.frame - a.frame).max(1.0);
            let t = f32::from(frame - a.frame) / span;
            (
                a.x + (b.x - a.x) * t,
                a.y + (b.y - a.y) * t,
                lerp_angle(a.angle, b.angle, t),
            )
        };
        Some(Pose {
            id: self.id,
            x,
            y,
            angle,
        })
    }
}

impl Film {
    /// В гипере показывается только плёнка ухода, в которой ещё есть
    /// корабль игрока. В остальные дни видна панель перелёта.
    pub fn behind_jump_panel(&self, ship: u32, in_hyper: bool) -> bool {
        in_hyper && !self.ships.iter().any(|t| t.id == ship)
    }

    /// «Бой с игроком» для корабля `ship` в этой плёнке: он стрелок или цель выстрела по кораблю,
    /// получил попадание ракеты, урон от жара звезды, цель перехватчиков или их источник. Пуск ракет, попадание своих
    /// ракет и стрельба по астероидам, предметам и ракетам — нет. В кооперативе у каждого игрока своя отметка — по своему
    /// кораблю.
    pub fn fight_with(&self, ship: u32) -> bool {
        self.swarm.iter().any(|&(t, s)| t == ship || s == ship)
            || self.events.iter().any(|e| match e.kind {
                EventKind::Shot {
                    from, to, to_kind, ..
                } => to_kind == TO_SHIP && (from == ship || to == ship),
                EventKind::MissileHit {
                    target, to_kind, ..
                } => target == ship && to_kind == TO_SHIP,
                EventKind::StarHeat { ship: s, .. } => s == ship,
                _ => false,
            })
    }

    /// Планеты и видимые корабли в кадре: `(планеты, корабли)`.
    pub fn sample(&self, frame: u16) -> (Vec<Pose>, Vec<Pose>) {
        let frame = frame.min(FRAMES - 1);
        let planets = self
            .planets
            .iter()
            .map(|p| {
                let (x, y) = p.at(frame);
                Pose {
                    id: p.id,
                    x,
                    y,
                    angle: 0.0,
                }
            })
            .collect();
        let ships = self.ships.iter().filter_map(|s| s.at(frame)).collect();
        (planets, ships)
    }

    /// Положения астероидов в кадре.
    pub fn sample_asteroids(&self, frame: u16) -> Vec<Pose> {
        let frame = frame.min(FRAMES - 1);
        self.asteroids.iter().filter_map(|a| a.at(frame)).collect()
    }

    /// Снаряды, видимые в кадре.
    pub fn sample_missiles(&self, frame: u16) -> Vec<Pose> {
        let frame = frame.min(FRAMES - 1);
        self.missiles.iter().filter_map(|m| m.at(frame)).collect()
    }

    pub fn playback_hash(&self) -> u64 {
        // FNV-1a по битам f32: одинаковый код и одинаковая плёнка дают одинаковое число.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |v: u32| {
            for b in v.to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01B3);
            }
        };
        for f in 0..FRAMES {
            let (pl, sh) = self.sample(f);
            for p in pl
                .iter()
                .chain(sh.iter())
                .chain(self.sample_asteroids(f).iter())
                .chain(self.sample_missiles(f).iter())
            {
                eat(p.id);
                eat(p.x.to_bits());
                eat(p.y.to_bits());
                eat(p.angle.to_bits());
            }
        }
        h
    }
}
