use crate::fmath::DetMath;
use crate::map::Map;
use crate::rng::{ObjRng, ScreenRng, SysRng};
use crate::sphere::{PI, Pos, deg, diff, norm, rad, remap, to_xyz};
use crate::view::{BATTLE_LIFT, Camera, MAP_LIFT};
use crate::weapon::Slot;

/// Длительность картинок в тактах по 20 мс: взрывы корабля `Expl0` и `Expl1` (3 600 и 5 750 мс), попадание
/// `hit00` (650 мс).
pub const SHIP_BLAST_TICKS: [u32; 2] = [180, 288];
pub const HIT_TICKS: u32 = 33;
/// Артефакты-дроиды чинят корабль игрока раз в столько тактов.
const DROID_TICKS: u32 = 10;

/// Отсчёт до панели поражения и до возврата.
pub const LOSE_PANEL_TICKS: u32 = 150;
pub const LOSE_RETURN_TICKS: u32 = 500;
/// Невидимость открывается выстрелом на столько тактов.
pub const REVEAL_TICKS: u32 = 275;
/// Игрок, сменивший гнездо группы, стреляет не раньше чем через столько тактов после прошлого выстрела группы.
const SWITCH_DELAY: u32 = 60;
/// Уже оглушённого игрока новый удар оглушает не дольше чем на столько тактов.
const STUN_LIMIT: u32 = 350;
/// Диаметр барьера для разброса картинки попадания.
const BARRIER_SIZE: i32 = 20;
/// Осмотр на паузе, градусов за такт: клавиши полёта и они же с `Ctrl`.
const LOOK_STEP: [f64; 2] = [0.5, 5.0];

/// Вид объекта.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Ship(Box<ShipPart>),
    Shot(Box<ShotPart>),
    Barrier(BarrierPart),
    /// Бонус на шаре.
    Item(ItemPart),
}

/// Бонус на шаре: вид 0…7, зона появления, скрытый (значок «неизвестный»), часы появления (для кадра).
#[derive(Clone, Debug, PartialEq)]
pub struct ItemPart {
    pub kind: u8,
    pub zone: usize,
    pub hidden: bool,
    pub born: u32,
}

/// Звук для клиента: вид и точка на шаре.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// Выстрел вида 0…17: `Data.ABSound.WeaponFirst.<вид>` (`Sound.ab_shot<вид>`), стрелок перед горизонтом.
    Shot(u8),
    /// Попадание по игроку: `Data.ABSound.Hit` (`Sound.ab_Hit1`).
    Hit,
    /// Гибель корабля перед горизонтом: `Data.ABSound.Explosion`, вариант 0…5 (`Sound.expl0…5`).
    Explosion(u8),
    /// Гибель барьера перед горизонтом: `Sound.ab_Expl0` / `ab_Expl1`.
    BarrierExplosion(u8),
    /// Игрок подобрал бонус вида 0…7: `Data.ABSound.Item.<вид>`.
    Item(u8),
}

/// Звук такта в точке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundEvent {
    pub sound: Sound,
    pub pos: Pos,
}

/// Корабль.
#[derive(Clone, Debug, PartialEq)]
pub struct ShipPart {
    pub player: bool,
    /// ИИ включён (у игрока — только на автопилоте).
    pub ai_on: bool,
    pub diameter: f64,
    /// Картинка: `Ship.People.Ranger`, `Ship.X.0` …
    pub image: String,
    pub slots: Vec<Slot>,
    /// Текущее гнездо первой и второй группы.
    pub cur: [Option<usize>; 2],
    /// Прошлый выстрел группы: гнездо и такт. До первого выстрела — первое гнездо и такт 0.
    pub last_fired: [(usize, u32); 2],
    /// Отметка «стрелял» — с начала перелёта.
    pub fired: bool,
    /// Враги — номера объектов.
    pub enemies: Vec<u32>,
    /// Счётчики бонусов 0…7, тактов.
    pub bonus: [u32; 8],
    /// «Раскрытие» невидимости, тактов.
    pub reveal: u32,
    /// Такт гибели.
    pub died: Option<u32>,
    /// Датчики препятствий: уровни 0…3 направлений 0, 45, …, 315.
    pub sensors: [u8; 8],
    pub counter: u32,
    pub ai: crate::ai::AiState,
}

/// Снаряд.
#[derive(Clone, Debug, PartialEq)]
pub struct ShotPart {
    /// Аркадный вид 0…17.
    pub kind: u8,
    pub shooter: u32,
    pub damage: i32,
    /// Такт рождения и срок (взрыв при `T > рождение + срок`); `None` — без срока.
    pub born: u32,
    pub term: Option<u32>,
    /// Часы рождения — для кадра полёта.
    pub born_clock: u32,
    /// Взрыв: часы начала и конца картинки и её точка: сам снаряд летит дальше, невидимый.
    pub blast_from: u32,
    pub blast_until: Option<u32>,
    pub blast_pos: Pos,
    /// Последняя смена стороны, возраст в новом файле (мс) и показанная сторона.
    pub blast_anchor: u32,
    pub blast_age_ms: u32,
    pub image_front: bool,
    /// Картинка полёта и взрыва без `Bm.AB.` и `_f`/`_s` (`w03`, `w03a` …), длительность взрыва в тактах.
    pub image: &'static str,
    pub blast_image: &'static str,
    pub blast_ticks: u32,
    /// Начальный кадр полёта — сдвиг часов картинки, тактов.
    pub frame0: u32,
    /// Фаза вида (мина взведена, осколок навёлся, рой — фаза 1).
    pub phase: u8,
    /// Поколение кассеты (виды 7, 12) и признак «дочерний» (осколок, ребёнок, луч).
    pub generation: u8,
    pub child: bool,
    /// Родитель (рой) и напарник (пара).
    pub parent: Option<u32>,
    pub mate: Option<u32>,
    /// Кружащие (виды 11, 17): угол и радиус от стрелка.
    pub angle: f64,
    pub orbit: f64,
    /// Сдвиг веера (вид 4), смещение роя (вид 14), поправка спутника (вид 17).
    pub shift: f64,
    /// Точка прошлого следа и точка прошлого такта в пространстве (следы).
    pub trail: Pos,
    pub prev: [f64; 3],
}

/// Стена-барьер: зона карты и её невидимые стены.
#[derive(Clone, Debug, PartialEq)]
pub struct BarrierPart {
    pub zone: usize,
    pub walls: Vec<usize>,
    pub died: Option<u32>,
}

/// Объект боя.
#[derive(Clone, Debug, PartialEq)]
pub struct Obj {
    pub id: u32,
    pub pos: Pos,
    /// Скорость на местной плоскости: «вверх» — курс 0.
    pub vel: [f64; 2],
    pub limit: f64,
    pub mass: f64,
    pub thrust: f64,
    pub turn_in: f64,
    pub turn_rate: f64,
    pub speed_mult: f64,
    pub turn_mult: f64,
    pub move_mult: f64,
    pub grav_mult: f64,
    pub dmg_mult: f64,
    pub reload_mult: f64,
    pub taken_mult: f64,
    /// Своё восстановление `regen`: 0 — нет.
    pub regen: f64,
    /// Действующие артефакты-дроиды корабля игрока: раз в [`DROID_TICKS`] тактов прочность `+ droids`.
    pub droids: i32,
    pub walls: bool,
    pub gravity: bool,
    pub zone_damage: bool,
    pub solid: bool,
    /// Радиус столкновения и «радиус зоны».
    pub radius: f64,
    pub zone_radius: f64,
    /// Здоровье и предел (у снарядов 0).
    pub hp: i32,
    pub hp_max: i32,
    pub stun_until: u32,
    pub traveled: f64,
    pub rng: ObjRng,
    /// Удалить в конце прохода; взрыв кончается в такт.
    pub removed: bool,
    pub dying_until: Option<u32>,
    pub kind: Kind,
}

impl Obj {
    pub(crate) fn new(id: u32, pos: Pos, seed: u32, kind: Kind) -> Obj {
        Obj {
            id,
            pos,
            vel: [0.0, 0.0],
            limit: 5.0,
            mass: 1.0,
            thrust: 0.0,
            turn_in: 0.0,
            turn_rate: 0.0,
            speed_mult: 1.0,
            turn_mult: 1.0,
            move_mult: 1.0,
            grav_mult: 1.0,
            dmg_mult: 1.0,
            reload_mult: 1.0,
            taken_mult: 1.0,
            regen: 0.0,
            droids: 0,
            walls: false,
            gravity: false,
            zone_damage: false,
            solid: true,
            radius: 0.0,
            zone_radius: 0.0,
            hp: 0,
            hp_max: 0,
            stun_until: 0,
            traveled: 0.0,
            rng: ObjRng(seed),
            removed: false,
            dying_until: None,
            kind,
        }
    }

    pub fn ship(&self) -> Option<&ShipPart> {
        match &self.kind {
            Kind::Ship(s) => Some(s),
            _ => None,
        }
    }

    pub fn ship_mut(&mut self) -> Option<&mut ShipPart> {
        match &mut self.kind {
            Kind::Ship(s) => Some(s),
            _ => None,
        }
    }

    /// Объект со здоровьем: корабль или барьер.
    pub fn has_hp(&self) -> bool {
        matches!(self.kind, Kind::Ship(_) | Kind::Barrier(_))
    }

    pub fn alive(&self) -> bool {
        !self.removed && self.has_hp() && self.hp > 0
    }

    /// Невидим: счётчик невидимости > 0 и «раскрытие» = 0.
    pub fn invisible(&self) -> bool {
        self.ship().is_some_and(|s| s.bonus[7] > 0 && s.reveal == 0)
    }

    pub fn speed(&self) -> f64 {
        self.vel[0].dhypot(self.vel[1])
    }
}

/// Стена-дуга в пространстве: концы, твёрдая; у невидимой стены барьеров — зона барьера.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolidWall {
    pub a: [f64; 3],
    pub b: [f64; 3],
    pub solid: bool,
    pub barrier: bool,
}

/// Ввод на такт: флаги клавиш (зажатые) и разовые команды.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Input {
    pub take_near: bool,
    pub take: Option<u16>,
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub fire1: bool,
    pub fire2: bool,
    /// `1…5` — выбор орудия гнезда корпуса с этим номером.
    pub select: Option<u8>,
    /// `Shift+1…5` — перенос орудия этого гнезда между группами.
    pub swap_group: Option<u8>,
    /// `A` — автопилот вкл./выкл.
    pub autopilot: bool,
    /// `P` — пауза.
    pub pause: bool,
    /// Итог разговора Келлера: «добить», «уходит» — даёт сервер вводом владельца.
    pub keller: Option<(bool, bool)>,
    /// Пересборка орудий игрока после экрана корабля: число, аркадные виды 0…17 по порядку гнёзд, биты второй
    /// группы и гнёзда корпуса — даёт сервер вводом владельца.
    pub rearm: Option<(u8, [u8; 5], u8, [u8; 5])>,
    /// Трюм и захват после того же экрана корабля — от сервера.
    pub hold: Option<crate::pickup::Hold>,
    /// Бой нескольких игроков: игрок вышел из боя — его корабль убирается, как погибший. Бой партии и с
    /// одним игроком: корпус разбит кодом на экране корабля — только от сервера.
    pub quit: bool,
    /// Чит-код и режимы партии — даёт сервер.
    pub cheat: Option<Cheat>,
}

/// Чит-коды в бою: `BOOM` пилота и режимы партии «бог» (корабли игроков неуязвимы) и «патроны» (орудия игроков не
/// тратят энергию).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cheat {
    pub boom: bool,
    pub god: bool,
    pub ammo: bool,
}

impl Input {
    fn flags(&self) -> [bool; 6] {
        [
            self.forward,
            self.back,
            self.left,
            self.right,
            self.fire1,
            self.fire2,
        ]
    }
}

/// Итог боя: победа или поражение, такт итога и такт показа панели.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub win: bool,
    pub tick: u32,
    pub panel: u32,
    /// Возврат в меню сам (только поражение).
    pub back: Option<u32>,
    /// Бой партии: игрок жив и вышел через зону вида 2…4.
    pub exit: bool,
    /// Бой нескольких игроков «все против всех»: корабль последнего живого; ничья — `None`.
    pub winner: Option<u32>,
}

/// Картинка эффекта: попадание или взрыв корабля.
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    pub pos: Pos,
    pub image: String,
    pub start: u32,
    pub ticks: u32,
    /// Сдвиг картинки попадания, целые точки экрана — одинаково по обе стороны горизонта.
    pub shift: (f64, f64),
    /// Корабль, за которым едет картинка попадания; 0 — стоит на месте.
    pub ship: u32,
}

/// Режим боя нескольких игроков.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Multi {
    /// Игроки вместе против противников чёрной дыры: игроки — союзники, противники — враги всем игрокам. Победа — все противники погибли, поражение — погибли все игроки.
    Coop,
    /// Все против всех: каждый игрок — враг каждому, противников нет. Побеждает последний живой.
    Versus,
}

/// Управляемый корабль боя нескольких игроков: номер объекта и своё управление — как у игрока боя из меню (автопилот
/// по `A` и сам после простоя, такт последнего ввода, зажатые клавиши прошлого такта), враги по начальному списку
/// (значки врагов), вышел ли игрок из боя.
#[derive(Clone, Debug, PartialEq)]
pub struct Pilot {
    pub ship: u32,
    pub autopilot: bool,
    pub last_input: u32,
    prev_flags: [bool; 6],
    pub first_enemies: Vec<u32>,
    pub quit: bool,
}

/// Бой.
#[derive(Clone, Debug)]
pub struct Battle {
    pub field: crate::pickup::Field,
    pub map: Map,
    /// Радиус шара.
    pub r: f64,
    pub objs: Vec<Obj>,
    pub walls: Vec<SolidWall>,
    /// Урон и гравитация зон (гибель барьера их обнуляет).
    pub zone_damage: Vec<i32>,
    pub zone_gravity: Vec<i32>,
    /// Номер такта `T`.
    pub tick: u32,
    /// Вид экрана: 3 — наезд камеры, 0 — бой.
    pub view: u8,
    /// Точка наблюдения и расстояние камеры.
    pub obs: Pos,
    pub cam: f64,
    prev_step: f64,
    pub player: u32,
    /// Враги игрока по начальному списку.
    pub first_enemies: Vec<u32>,
    /// Бой партии: выход через зоны 2…4 и множители урона по игроку.
    pub party: bool,
    /// Противники партии по порядку описания — номера объектов.
    pub foe_ids: Vec<u32>,
    /// Множители урона по игроку в партии: бой с Келлером и строка сложности `L6`.
    pub keller_factor: f64,
    pub hard_factor: f64,
    /// Режимы партии «бог» и «патроны» ([`Cheat`]).
    pub god: bool,
    pub ammo: bool,
    pub outcome: Option<Outcome>,
    pub effects: Vec<Effect>,
    pub paused: bool,
    pub autopilot: bool,
    pub autopilot_disabled: bool,
    /// `ChangeAutoPilot`, секунды без ввода до автопилота.
    pub autopilot_after_s: u32,
    /// Часы картинок: такты по 20 мс с начала боя, идут и в паузе.
    pub clock: u32,
    pub last_input: u32,
    prev_flags: [bool; 6],
    pub(crate) sys: SysRng,
    screen: ScreenRng,
    next_id: u32,
    pub routes: crate::ai::Routes,
    /// Бонусы зон: такт следующего бонуса (−1 — бонус лежит).
    pub zone_next: Vec<i64>,
    /// Звуки последнего такта.
    pub sounds: Vec<SoundEvent>,
    /// Келлер в дыре.
    pub keller: Option<crate::keller::KellerFight>,
    /// Бой нескольких игроков: режим и управляемые корабли по порядку игроков; у боя из меню и партии —
    /// `None` и пусто.
    pub multi: Option<Multi>,
    pub pilots: Vec<Pilot>,
}

/// Зона карты в единицах шара: центр, радиус дугой.
#[derive(Clone, Copy, Debug)]
pub struct ZoneGeo {
    pub lon: f64,
    pub polar: f64,
    pub r: f64,
    pub kind: i32,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: [f64; 3]) -> [f64; 3] {
    let l = dot(a, a).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}

/// Местная плоскость в точке объекта: камера на расстоянии `cam`, смотрит в центр шара; поворот на `rot`.
pub(crate) struct Frame {
    eye: [f64; 3],
    x: [f64; 3],
    y: [f64; 3],
    f: [f64; 3],
    rot: f64,
    /// Глубина центра шара.
    pub z0: f64,
}

impl Frame {
    pub(crate) fn new(p: Pos, cam: f64, rot: f64) -> Frame {
        let eye = to_xyz(p.lon, p.polar, cam);
        let f = unit([-eye[0], -eye[1], -eye[2]]);
        let up0 = to_xyz(p.lon, p.polar + 90.0, 1.0);
        let x = unit(cross(up0, f));
        let y = unit(cross(f, x));
        Frame {
            eye,
            x,
            y,
            f,
            rot,
            z0: cam,
        }
    }

    /// Плоские координаты точки (с поворотом) и глубина.
    pub(crate) fn local(&self, q: [f64; 3]) -> (f64, f64, f64) {
        let d = sub(q, self.eye);
        let (x, y, z) = (dot(d, self.x), dot(d, self.y), dot(d, self.f));
        if self.rot == 0.0 {
            return (x, y, z);
        }
        let b = rad(self.rot);
        (x * b.dcos() + y * b.dsin(), -x * b.dsin() + y * b.dcos(), z)
    }
}

pub(crate) fn align_flight(direction: f64, course: f64) -> f64 {
    let target = if diff(direction, course).abs() < 90.0 {
        course
    } else {
        norm(course + 180.0)
    };
    let delta = diff(direction, target);
    if delta.abs() > 1.8 {
        norm(direction + 1.8 * delta.signum())
    } else {
        direction
    }
}

impl Battle {
    /// Пустой бой на карте: стены, барьеры зон 5…8, маршруты ИИ; зерно — системного генератора.
    pub fn new(map: Map, seed: u32) -> Battle {
        let r = f64::from(map.radius);
        let mut walls = Vec::new();
        for w in map.walls.iter().filter(|w| w.solid) {
            let p = |i: i32| {
                let q = map.points[usize::try_from(i).unwrap_or(0)];
                to_xyz(f64::from(q.lon), f64::from(q.polar), f64::from(q.r))
            };
            walls.push(SolidWall {
                a: p(w.a),
                b: p(w.b),
                solid: true,
                barrier: false,
            });
        }
        let mut sys = SysRng(seed);
        let screen = ScreenRng(sys.int(100_000, i32::MAX) as u32);
        let mut b = Battle {
            zone_damage: map.zones.iter().map(|z| z.damage).collect(),
            zone_gravity: map.zones.iter().map(|z| z.gravity).collect(),
            r,
            objs: Vec::new(),
            walls,
            tick: 0,
            view: 3,
            obs: Pos::default(),
            cam: r + MAP_LIFT,
            prev_step: 500.0,
            player: 0,
            first_enemies: Vec::new(),
            party: false,
            foe_ids: Vec::new(),
            keller_factor: 1.0,
            hard_factor: 1.0,
            god: false,
            ammo: false,
            outcome: None,
            effects: Vec::new(),
            paused: false,
            autopilot: false,
            autopilot_disabled: false,
            // `ChangeAutoPilot` из `CFG.TXT`; без ключа — 4.
            autopilot_after_s: 4,
            clock: 0,
            last_input: 0,
            prev_flags: [false; 6],
            sys,
            screen,
            next_id: 1,
            routes: crate::ai::Routes::default(),
            zone_next: vec![0; map.zones.len()],
            sounds: Vec::new(),
            keller: None,
            multi: None,
            field: Default::default(),
            pilots: Vec::new(),
            map,
        };
        b.routes = crate::ai::Routes::build(&b);
        b
    }

    /// Зона `i` в единицах шара.
    pub fn zone(&self, i: usize) -> ZoneGeo {
        let z = &self.map.zones[i];
        ZoneGeo {
            lon: f64::from(z.lon),
            polar: f64::from(z.polar),
            r: f64::from(z.radius) * PI / 180.0 * self.r,
            kind: z.kind,
        }
    }

    pub(crate) fn take_id(&mut self) -> (u32, u32) {
        let id = self.next_id;
        self.next_id += 1;
        (id, self.screen.seed())
    }

    pub fn index_of(&self, id: u32) -> Option<usize> {
        self.objs.iter().position(|o| o.id == id)
    }

    pub fn obj(&self, id: u32) -> Option<&Obj> {
        self.objs.iter().find(|o| o.id == id)
    }

    /// Случайная точка зоны: дуга `R_зоны·(rand/2 + 1/4)` от центра, затем курс `I(0, 360)`. Курс точки —
    /// направление, по которому её перенесли: с ним корабль и появляется.
    fn zone_point(&mut self, zi: usize) -> Pos {
        let z = self.zone(zi);
        let arc = z.r * (self.sys.unit() / 2.0 + 0.25);
        let course = f64::from(self.sys.int(0, 360));
        Pos {
            lon: z.lon,
            polar: z.polar,
            course,
        }
        .moved(arc, self.r)
    }

    /// Точки берём тем же способом, что и для кораблей, из копии генератора.
    /// Число куч не должно сдвигать розыгрыш в самом бою.
    pub fn scatter(&mut self, items: impl IntoIterator<Item = (u8, i32, u32)>) {
        let saved = self.sys;
        for (kind, mass, price) in items {
            let pos = self
                .random_zone(0)
                .or_else(|| self.random_zone(1))
                .map_or(self.obs, |z| self.zone_point(z));
            self.field.pickups.push(crate::pickup::Pickup {
                pos,
                kind,
                mass,
                price,
                taken: None,
            });
        }
        self.sys = saved;
    }

    /// Случайная зона вида `kind` (системный генератор); нет — `None`.
    fn random_zone(&mut self, kind: i32) -> Option<usize> {
        let list: Vec<usize> = (0..self.map.zones.len())
            .filter(|&i| self.map.zones[i].kind == kind)
            .collect();
        if list.is_empty() {
            return None;
        }
        let n = self.sys.below(list.len() as i32);
        list.get(usize::try_from(n).ok()?).copied()
    }

    /// Корабль: диаметр, прочность, предел, поворот, орудия (виды предметов), гнёзда второй группы.
    pub fn add_ship(&mut self, at: Pos, player: bool, image: &str, hp: i32, items: &[u8]) -> u32 {
        let (id, seed) = self.take_id();
        let slots: Vec<Slot> = items
            .iter()
            .enumerate()
            .map(|(i, &it)| Slot {
                place: i as u8,
                ..Slot::new(it, player && i >= 3)
            })
            .collect();
        let diameter = 64.0;
        let mut o = Obj::new(
            id,
            at,
            seed,
            Kind::Ship(Box::new(ShipPart {
                player,
                ai_on: !player,
                diameter,
                image: image.to_string(),
                slots,
                cur: [None, None],
                last_fired: [(0, 0); 2],
                fired: false,
                enemies: Vec::new(),
                bonus: [0; 8],
                reveal: 0,
                died: None,
                sensors: [0; 8],
                counter: 0,
                ai: crate::ai::AiState::default(),
            })),
        );
        o.mass = 10.0;
        o.radius = diameter / 2.0 * 1.1;
        o.zone_radius = 0.9 * o.radius;
        o.hp = hp;
        o.hp_max = hp;
        o.walls = true;
        o.gravity = true;
        o.zone_damage = true;
        if player {
            (o.limit, o.turn_rate) = (11.0, 3.3);
        } else {
            (o.limit, o.turn_rate) = (12.0, 4.0);
        }
        if let Some(s) = o.ship_mut() {
            if player {
                // В меню текущие — 1-е и 4-е; затем приведение в порядок.
                s.cur = [Some(0), Some(3)];
                normalize(s);
            } else {
                // У противника выбрано орудие 1; номер второй группы — 0.
                s.cur = [Some(0), Some(0)];
            }
        }
        self.objs.push(o);
        id
    }

    /// Барьеры: зоны вида 5 и (враги есть) 6…8; связи режима 1 между двумя барьерами одной группы —
    /// невидимые твёрдые стены.
    fn add_barriers(&mut self) {
        let mut of_zone = Vec::new();
        for zi in 0..self.map.zones.len() {
            let z = self.map.zones[zi].clone();
            if !(5..=8).contains(&z.kind) {
                continue;
            }
            let (id, seed) = self.take_id();
            let mut o = Obj::new(
                id,
                Pos {
                    lon: f64::from(z.lon),
                    polar: f64::from(z.polar),
                    course: 0.0,
                },
                seed,
                Kind::Barrier(BarrierPart {
                    zone: zi,
                    walls: Vec::new(),
                    died: None,
                }),
            );
            o.hp = z.barrier_hp;
            o.hp_max = z.barrier_hp;
            o.radius = if z.barrier_hp >= 1_000_000 { 0.0 } else { 40.0 };
            o.zone_radius = self.zone(zi).r;
            o.mass = 10.0;
            o.limit = 0.0;
            o.walls = true;
            of_zone.push((zi, self.objs.len()));
            self.objs.push(o);
        }
        for l in self.map.links.clone().iter().filter(|l| l.mode == 1) {
            let (Ok(a), Ok(b)) = (usize::try_from(l.a), usize::try_from(l.b)) else {
                continue;
            };
            let group = |k: i32| if k == 5 { 0 } else { 1 };
            let (Some(&(_, ia)), Some(&(_, ib))) = (
                of_zone.iter().find(|x| x.0 == a),
                of_zone.iter().find(|x| x.0 == b),
            ) else {
                continue;
            };
            if group(self.map.zones[a].kind) != group(self.map.zones[b].kind) {
                continue;
            }
            let (za, zb) = (self.zone(a), self.zone(b));
            self.walls.push(SolidWall {
                a: to_xyz(za.lon, za.polar, self.r),
                b: to_xyz(zb.lon, zb.polar, self.r),
                solid: true,
                barrier: true,
            });
            let w = self.walls.len() - 1;
            for i in [ia, ib] {
                if let Kind::Barrier(bp) = &mut self.objs[i].kind {
                    bp.walls.push(w);
                }
            }
        }
    }

    /// Бой «один на один»: игрок в случайной зоне вида 1 (нет — 0) и один противник `Ship.X.0` в зоне вида 0;
    /// у обоих 5 случайных орудий (виды предметов 50…67, системный генератор); затем барьеры. Камера — наезд.
    pub fn one_on_one(map: Map, seed: u32) -> Battle {
        let mut b = Battle::new(map, seed);
        let pick =
            |b: &mut Battle| -> Vec<u8> { (0..5).map(|_| 50 + b.sys.below(18) as u8).collect() };
        let pz = b.random_zone(1).or_else(|| b.random_zone(0)).unwrap_or(0);
        let ppos = b.zone_point(pz);
        let items = pick(&mut b);
        let me = b.add_ship(ppos, true, "Ship.People.Ranger", 1000, &items);
        let ez = b.random_zone(0).unwrap_or(0);
        let epos = b.zone_point(ez);
        let items = pick(&mut b);
        let foe = b.add_ship(epos, false, "Ship.X.0", 500, &items);
        b.set_enemies(me, &[foe]);
        b.add_barriers();
        b.obs = Pos {
            course: 0.0,
            ..ppos
        };
        b
    }

    /// Бой «как из меню»: игрок в случайной зоне вида 1 (нет — 0), затем противники `Ship.X.0`,
    /// `X.1`, `X.2` по порядку — каждый в случайной зоне вида 0 и случайной точке в ней; у всех по 5 случайных орудий.
    /// Список объектов — игрок, три противника, барьеры. Враги игрока — в порядке `X.2`, `X.0`, `X.1`; у противника
    /// враг — только игрок, друг другу они не враги. Камера — наезд.
    pub fn menu(map: Map, seed: u32) -> Battle {
        let mut b = Battle::new(map, seed);
        let pick =
            |b: &mut Battle| -> Vec<u8> { (0..5).map(|_| 50 + b.sys.below(18) as u8).collect() };
        let pz = b.random_zone(1).or_else(|| b.random_zone(0)).unwrap_or(0);
        let ppos = b.zone_point(pz);
        let items = pick(&mut b);
        let me = b.add_ship(ppos, true, "Ship.People.Ranger", 1000, &items);
        let mut foes = Vec::new();
        for k in 0..3 {
            let ez = b.random_zone(0).unwrap_or(0);
            let epos = b.zone_point(ez);
            let items = pick(&mut b);
            foes.push(b.add_ship(epos, false, &format!("Ship.X.{k}"), 500, &items));
        }
        // Меню: после четырёх кораблей — угол карты.
        b.screen.int(0, 355);
        b.set_enemies(me, &[foes[2], foes[0], foes[1]]);
        b.add_barriers();
        b.obs = Pos {
            course: 0.0,
            ..ppos
        };
        b
    }

    /// Отладочные клавиши одиночного боя из главного меню.
    pub fn menu_debug(&mut self, key: char) {
        if self.multi.is_some() || !self.pilots.is_empty() || self.outcome.is_some() {
            return;
        }
        let first = match key {
            'Q' => 50,
            'W' => 55,
            'E' => 60,
            'K' => {
                for i in 0..self.objs.len() {
                    let o = &self.objs[i];
                    if o.id != self.player && o.alive() && o.ship().is_some() {
                        self.objs[i].hp = 0;
                        self.dies(i);
                    }
                }
                return;
            }
            _ => return,
        };
        if let Some(i) = self.index_of(self.player)
            && let Some(s) = self.objs[i].ship_mut()
        {
            s.slots = (0..5)
                .map(|k| Slot {
                    place: k,
                    ..Slot::new(first + k, k >= 3)
                })
                .collect();
            s.last_fired = [(0, 0); 2];
            normalize(s);
        }
    }

    /// Случайная зона вида `kind`, не занятая `used` (системный генератор); нет — `None`.
    fn free_zone(&mut self, kind: i32, used: &[usize]) -> Option<usize> {
        let list: Vec<usize> = (0..self.map.zones.len())
            .filter(|&i| self.map.zones[i].kind == kind && !used.contains(&i))
            .collect();
        if list.is_empty() {
            return None;
        }
        let n = self.sys.below(list.len() as i32);
        list.get(usize::try_from(n).ok()?).copied()
    }

    /// Бой нескольких игроков. Корабли игроков по порядку `images` — как в бою из меню, каждый в своей случайной зоне
    /// вида 1; свободных зон вида 1 нет — вида 0, нет и их — любая зона вида 1 (0). В кооперативе затем `foes`
    /// противников `Ship.X.<k mod 3>` — как в меню, каждый в случайной зоне вида 0. Враги:
    /// в кооперативе у игрока — все противники, у противника — все игроки; «все против всех» — у игрока все прочие
    /// игроки. Затем барьеры; камера — наезд.
    pub fn multi(map: Map, seed: u32, mode: Multi, images: &[String], foes: usize) -> Battle {
        let mut b = Battle::new(map, seed);
        b.multi = Some(mode);
        let pick =
            |b: &mut Battle| -> Vec<u8> { (0..5).map(|_| 50 + b.sys.below(18) as u8).collect() };
        let mut used = Vec::new();
        let mut ships = Vec::new();
        let mut first = None;
        for image in images {
            let z = b
                .free_zone(1, &used)
                .or_else(|| b.free_zone(0, &used))
                .or_else(|| b.random_zone(1))
                .or_else(|| b.random_zone(0))
                .unwrap_or(0);
            used.push(z);
            let pos = b.zone_point(z);
            first.get_or_insert(pos);
            let items = pick(&mut b);
            ships.push(b.add_ship(pos, true, image, 1000, &items));
        }
        if mode == Multi::Coop {
            for k in 0..foes {
                let ez = b.random_zone(0).unwrap_or(0);
                let epos = b.zone_point(ez);
                let items = pick(&mut b);
                let id = b.add_ship(epos, false, &format!("Ship.X.{}", k % 3), 500, &items);
                b.foe_ids.push(id);
            }
        }
        for &me in &ships {
            let enemies: Vec<u32> = match mode {
                Multi::Coop => b.foe_ids.clone(),
                Multi::Versus => ships.iter().copied().filter(|&x| x != me).collect(),
            };
            if let Some(s) = b.index_of(me).and_then(|i| b.objs[i].ship_mut()) {
                s.enemies = enemies.clone();
            }
            b.pilots.push(Pilot {
                ship: me,
                autopilot: false,
                last_input: 0,
                prev_flags: [false; 6],
                first_enemies: enemies,
                quit: false,
            });
        }
        for f in b.foe_ids.clone() {
            if let Some(s) = b.index_of(f).and_then(|i| b.objs[i].ship_mut()) {
                s.enemies = ships.clone();
            }
        }
        b.player = ships.first().copied().unwrap_or(0);
        b.first_enemies = b
            .pilots
            .first()
            .map(|p| p.first_enemies.clone())
            .unwrap_or_default();
        b.add_barriers();
        b.obs = Pos {
            course: 0.0,
            ..first.unwrap_or_default()
        };
        b
    }

    /// Номер игрока (место в [`Battle::pilots`]) корабля `ship`.
    pub fn pilot_of(&self, ship: u32) -> Option<usize> {
        self.pilots.iter().position(|p| p.ship == ship)
    }

    /// Бой в партии: игрок `player` в случайной зоне вида 1 (нет — 0), затем
    /// противники узла `foes` по порядку — каждый в случайной зоне вида 0; прочность и предел, размер, скорость и
    /// поворот, орудия (аркадные виды 0…17 → предметы 50…67) и множитель урона — из описания. Враги игрока —
    /// противники не из команды 1; корабли разных команд — враги друг другу. Затем барьеры.
    pub fn party(
        map: Map,
        seed: u32,
        player: &crate::party::Foe,
        foes: &[crate::party::Foe],
    ) -> Battle {
        Self::party_with(map, seed, player, foes, &[])
    }

    pub fn party_with(
        map: Map,
        seed: u32,
        player: &crate::party::Foe,
        foes: &[crate::party::Foe],
        partners: &[crate::party::Foe],
    ) -> Battle {
        Self::party_mode(map, seed, player, foes, partners, false)
    }

    /// Бой партии с партнёрами, кооператив или все против всех: тогда игроки — враги друг другу
    /// (каждому к противникам дыры добавлены остальные игроки), противники — враги всем; итог — [`Multi::Versus`]. Без партнёров `versus` ничего не меняет.
    pub fn party_mode(
        map: Map,
        seed: u32,
        player: &crate::party::Foe,
        foes: &[crate::party::Foe],
        partners: &[crate::party::Foe],
        versus: bool,
    ) -> Battle {
        let mut b = Battle::new(map, seed);
        b.party = true;
        let items = |f: &crate::party::Foe| -> Vec<u8> {
            f.weapons.iter().map(|&k| 50 + k.min(17)).collect()
        };
        let pz = b.random_zone(1).or_else(|| b.random_zone(0)).unwrap_or(0);
        let ppos = b.zone_point(pz);
        let me = b.add_ship(ppos, true, &player.image, player.hp, &items(player));
        b.shape(me, player);
        let mut ids = Vec::new();
        for f in foes {
            let ez = b.random_zone(0).unwrap_or(0);
            let epos = b.zone_point(ez);
            let id = b.add_ship(epos, false, &f.image, f.hp, &items(f));
            b.shape(id, f);
            ids.push((id, f.team));
            b.foe_ids.push(id);
        }
        let enemies: Vec<u32> = ids.iter().filter(|x| x.1 != 1).map(|x| x.0).collect();
        b.set_enemies(me, &enemies);
        let mut team = vec![me];
        if !partners.is_empty() {
            b.multi = Some(if versus { Multi::Versus } else { Multi::Coop });
            let (mut placed, mut rays) = (vec![ppos], Vec::new());
            for (i, f) in partners.iter().enumerate() {
                let radius = if f.size > 0 { f64::from(f.size) } else { 64. } / 2. * 1.1;
                let at = b.partner_place(i, radius, &placed, &mut rays);
                placed.push(at);
                let id = b.add_ship(at, true, &f.image, f.hp, &items(f));
                b.shape(id, f);
                team.push(id);
            }
            for &ship in &team {
                // Все против всех: к противникам дыры — остальные игроки.
                let mine: Vec<u32> = if versus {
                    enemies
                        .iter()
                        .copied()
                        .chain(team.iter().copied().filter(|&x| x != ship))
                        .collect()
                } else {
                    enemies.clone()
                };
                if let Some(s) = b.index_of(ship).and_then(|i| b.objs[i].ship_mut()) {
                    s.enemies = mine.clone();
                }
                b.pilots.push(Pilot {
                    ship,
                    autopilot: false,
                    last_input: 0,
                    prev_flags: [false; 6],
                    first_enemies: mine,
                    quit: false,
                });
            }
        }
        // Корабли разных команд — враги друг другу; союзник (команда 1) — враг противников игрока.
        for &(a, ta) in &ids {
            let foes_of: Vec<u32> = ids
                .iter()
                .filter(|x| x.1 != ta)
                .map(|x| x.0)
                .chain(team.iter().copied().filter(|_| ta != 1))
                .collect();
            if let Some(s) = b.index_of(a).and_then(|i| b.objs[i].ship_mut()) {
                s.enemies = foes_of;
            }
        }
        // В партии корабли созданы до расчёта выходов. Барьеры и снаряды —
        // после него, с сохранённого состояния генератора экрана.
        if player.object_seed.is_some() {
            b.screen = ScreenRng(seed);
        }
        b.add_barriers();
        b.obs = Pos {
            course: 0.0,
            ..ppos
        };
        b
    }

    /// Место партнёра `i` в начале боя партии: в 60, 120, … единицах от владельца вбок. Место за стеной
    /// арены или занято — ближайшее свободное вокруг владельца, куда по прямой нет стен, а такого нет — центр
    /// ближайшей свободной зоны появления. `placed` — занятые места, владелец — первый;
    /// `rays` — сколько свободно от него в каждую сторону.
    fn partner_place(&self, i: usize, radius: f64, placed: &[Pos], rays: &mut Vec<f64>) -> Pos {
        const STEP: f64 = 60.0;
        const RAYS: u32 = 24;
        let from = placed[0];
        // Дальше стены уходят за край шара, и их не проверить.
        let far = 1.2 * self.r;
        let free = |p: Pos| placed.iter().all(|&q| self.dist(p, q) > STEP - 1.0);
        let fits = |ahead: f64, dist: f64| dist < far && ahead > dist + radius;
        let dir = if i.is_multiple_of(2) { 90. } else { 270. };
        let dist = STEP * (i / 2 + 1) as f64;
        let side = from.moved_along(dir, dist, self.r);
        if fits(self.walls_on_line(from, dir).0, dist) && free(side) {
            return side;
        }
        let ray = |k: u32| 360.0 / f64::from(RAYS) * f64::from(k);
        if rays.is_empty() {
            rays.extend((0..RAYS).map(|k| self.walls_on_line(from, ray(k)).0));
        }
        for dist in (1..).map(|n| STEP * f64::from(n)).take_while(|&d| d < far) {
            for (k, &ahead) in (0..RAYS).zip(rays.iter()) {
                let p = from.moved_along(ray(k), dist, self.r);
                if fits(ahead, dist) && free(p) {
                    return p;
                }
            }
        }
        (0..self.map.zones.len())
            .map(|z| self.zone(z))
            .filter(|z| matches!(z.kind, 0 | 1))
            .map(|z| Pos {
                lon: z.lon,
                polar: z.polar,
                ..from
            })
            .filter(|&p| free(p))
            .min_by(|a, b| self.dist(from, *a).total_cmp(&self.dist(from, *b)))
            .unwrap_or(from)
    }

    /// Пересборка орудий игрока после экрана корабля: гнёзда — орудия по порядку (аркадные виды 0…17 →
    /// предметы 50…67), вторая группа — биты `second`, гнёзда корпуса — `places`;
    /// энергия того же орудия (первое ещё не взятое гнездо с тем же предметом) сохраняется, если не больше запаса, иначе
    /// ноль. Затем приведение выбора в порядок.
    pub fn rearm_player(&mut self, kinds: &[u8], second: u8, places: &[u8]) {
        self.rearm_ship(self.player, kinds, second, places);
    }

    fn rearm_ship(&mut self, id: u32, kinds: &[u8], second: u8, places: &[u8]) {
        let Some(i) = self.index_of(id) else {
            return;
        };
        let Some(s) = self.objs[i].ship_mut() else {
            return;
        };
        s.slots = refit(std::mem::take(&mut s.slots), kinds, second, places);
        normalize(s);
    }

    /// Что корабль `id` уносит в следующий бой того же перелёта; погибший — ничего.
    pub fn carry(&self, id: u32) -> Option<Carry> {
        let s = self.obj(id).filter(|o| o.alive())?.ship()?;
        Some(Carry {
            slots: s.slots.clone(),
            cur: s.cur,
            last_fired: s.last_fired,
            bonus: s.bonus,
            reveal: s.reveal,
            fired: s.fired,
        })
    }

    /// Биты второй группы гнёзд корабля `id` — в партии они хранятся в самих орудиях.
    pub fn groups(&self, id: u32) -> Option<u8> {
        let s = self.obj(id)?.ship()?;
        let bits = s.slots.iter().take(8).enumerate();
        Some(bits.fold(0, |m, (i, x)| m | (u8::from(x.group2) << i)))
    }

    /// Размер, предел прочности, скорость, поворот и урон корабля `id` по описанию `f` (0 — как у `add_ship`).
    fn shape(&mut self, id: u32, f: &crate::party::Foe) {
        let Some(i) = self.index_of(id) else {
            return;
        };
        let o = &mut self.objs[i];
        if let Some(seed) = f.object_seed {
            o.rng = ObjRng(seed);
        }
        if let Some(s) = o.ship_mut() {
            // Группы — из орудий: правила «с 4-го гнезда» в партии нет.
            s.slots = Slot::series(&f.weapons, f.second, &f.places);
            if s.player {
                s.cur = [None, None];
                if let Some(c) = &f.carry {
                    c.put_on(s, &f.weapons, f.second, &f.places);
                }
                normalize(s);
            }
        }
        o.droids = f.droids;
        if f.max_hp > 0 {
            o.hp_max = f.max_hp;
            o.hp = f.hp.min(f.max_hp);
        }
        if f.size > 0 {
            let d = f64::from(f.size);
            o.radius = d / 2.0 * 1.1;
            o.zone_radius = 0.9 * o.radius;
            if let Some(s) = o.ship_mut() {
                s.diameter = d;
            }
        }
        if f.speed > 0.0 {
            o.limit = f.speed;
        }
        if f.turn > 0.0 {
            o.turn_rate = f.turn;
        }
        if f.damage > 0.0 {
            o.dmg_mult = f.damage;
        }
        // `ABShipModifiers`: damage, recharge, speed, gravity, regen, fragility; luck — к наградам (мир).
        if let Some(m) = f.mods {
            let k = |i: usize| f64::from(m[i]) * 0.01;
            o.dmg_mult *= k(0);
            o.reload_mult = k(1);
            o.move_mult = k(2);
            o.grav_mult = k(3);
            o.regen = k(4);
            o.taken_mult = k(5);
        }
    }

    pub fn hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |x: u64| {
            for b in x.to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        eat(u64::from(self.tick));
        eat(u64::from(self.view));
        self.field.hash_into(&mut eat);
        if let Some(k) = &self.keller {
            eat(u64::from(k.decay));
            eat(k.phase as u64);
        }
        for o in &self.objs {
            eat(u64::from(o.id));
            eat(o.pos.lon.to_bits());
            eat(o.pos.polar.to_bits());
            eat(o.pos.course.to_bits());
            eat(o.vel[0].to_bits());
            eat(o.vel[1].to_bits());
            eat(o.hp as u64);
            eat(u64::from(o.removed));
        }
        h
    }

    /// Игрок `me` и враги `foes`: каждый — враг игрока, игрок — враг каждого.
    pub fn set_enemies(&mut self, me: u32, foes: &[u32]) {
        self.player = me;
        self.first_enemies = foes.to_vec();
        if let Some(s) = self.index_of(me).and_then(|i| self.objs[i].ship_mut()) {
            s.enemies = foes.to_vec();
        }
        for &f in foes {
            if let Some(s) = self.index_of(f).and_then(|i| self.objs[i].ship_mut()) {
                s.enemies = vec![me];
            }
        }
    }

    /// Точка шара объекта.
    pub fn xyz(&self, p: Pos) -> [f64; 3] {
        to_xyz(p.lon, p.polar, self.r)
    }

    /// Камера расчёта аркадного боя.
    pub(crate) fn camera(&self) -> Camera {
        Camera {
            at: self.obs,
            dist: self.cam,
            radius: self.r,
            width: 1280.0,
        }
    }

    /// Перед горизонтом камеры боя.
    pub fn front(&self, p: Pos) -> bool {
        self.front_at(self.obs, p)
    }

    /// Перед горизонтом камеры с точкой наблюдения `obs` (расстояние — камеры боя).
    pub fn front_at(&self, obs: Pos, p: Pos) -> bool {
        let c = Camera {
            at: obs,
            ..self.camera()
        };
        c.project(self.xyz(p))
            .is_some_and(|q| q.z < c.horizon_z(0.0))
    }

    /// `BOOM`: смертельный урон всем врагам корабля `ship`; кораблей игроков не трогает.
    fn boom(&mut self, ship: u32) {
        let foes =
            (self.obj(ship).and_then(|o| o.ship())).map_or(Vec::new(), |s| s.enemies.clone());
        for i in 0..self.objs.len() {
            let o = &self.objs[i];
            if foes.contains(&o.id) && !o.removed && o.ship().is_some_and(|s| !s.player) {
                self.damage(i, 1e9, Some(ship), false);
            }
        }
    }

    /// «Перед горизонтом» для расчёта: картинки взрывов и следов, звуки. В бою нескольких игроков камера у каждого своя
    /// — расчёт считает так всё, иначе копии боя у игроков разошлись бы.
    pub(crate) fn seen(&self, p: Pos) -> bool {
        self.multi.is_some() || Battle::front(self, p)
    }

    /// Расстояние по шару между объектами.
    pub fn dist(&self, a: Pos, b: Pos) -> f64 {
        a.toward(b.lon, b.polar, self.r).0
    }

    /// Один такт. Наезд камеры: объекты стоят, такт не растёт.
    pub fn tick(&mut self, input: &Input) {
        self.tick_all(std::slice::from_ref(input));
    }

    /// Такт с вводами по порядку игроков [`Battle::pilots`] (нет ввода — пустой): у боя нескольких игроков — ввод
    /// каждого его кораблю, у боя одного игрока — первый ввод, как [`Battle::tick`].
    pub fn tick_all(&mut self, inputs: &[Input]) {
        if self.multi.is_some() && !self.party && self.outcome.is_some_and(|o| o.win) {
            self.victory_flight(inputs);
            return;
        }
        let input = &inputs.first().copied().unwrap_or_default();
        self.sounds.clear();
        // Выход игрока — в любом такте, и во время наезда камеры: у всех копий в одном такте.
        if self.multi.is_some() {
            for (k, i) in inputs.iter().enumerate().take(self.pilots.len()) {
                if i.quit && !self.pilots[k].quit {
                    self.pilot_quit(k);
                }
            }
        }
        // Корпус разбит на экране корабля: гибель корабля, как в бою.
        if input.quit
            && self.multi.is_none()
            && self.party
            && let Some(i) = (self.index_of(self.player)).filter(|&i| self.objs[i].hp > 0)
        {
            self.objs[i].hp = 0;
            self.dies(i);
        }
        for (k, input) in inputs
            .iter()
            .enumerate()
            .skip(1)
            .take(self.pilots.len().saturating_sub(1))
        {
            if let Some((n, kinds, second, places)) = input.rearm
                && !self.pilots[k].quit
            {
                let kinds = &kinds[..usize::from(n.min(5))];
                self.rearm_ship(self.pilots[k].ship, kinds, second, &places);
            }
        }
        if let Some((n, kinds, second, places)) = input.rearm {
            self.rearm_player(&kinds[..usize::from(n.min(5))], second, &places);
        }
        for (hold, i) in self.field.holds.iter_mut().zip(inputs) {
            if let Some(h) = i.hold {
                *hold = h;
            }
        }
        for (k, i) in inputs.iter().enumerate() {
            if let Some(c) = i.cheat {
                (self.god, self.ammo) = (c.god, c.ammo);
                if c.boom {
                    let ship = self.pilots.get(k).map_or(self.player, |p| p.ship);
                    self.boom(ship);
                }
            }
        }
        // Вид 4: камера к распавшемуся Келлеру и разговор (`keller.rs`).
        if self.keller_hold(input) {
            return;
        }
        if self.view == 3 {
            self.approach();
            return;
        }
        self.clock += 1;
        let c = self.clock;
        self.effects.retain(|e| c < e.start + e.ticks);
        if input.pause && self.multi.is_none() {
            self.paused = !self.paused;
        }
        // Бонусы — в каждом такте вида боя, до роста `T`, и на паузе.
        self.bonuses();
        if self.paused {
            // Стоят только объекты: клавиши боя, подбор и панель работают.
            self.collect_inputs(inputs);
            self.player_keys(input);
            self.look_around(input);
            return;
        }
        self.collect_inputs(inputs);
        self.tick += 1;
        let t = self.tick;
        if self.multi.is_some() {
            self.pilots_input(inputs);
        } else {
            let enemies_left = !self.first_enemies.is_empty() && self.player_enemies() > 0;
            if !self.autopilot
                && enemies_left
                && !self.autopilot_disabled
                && u64::from(t.saturating_sub(self.last_input)) * 20
                    > u64::from(self.autopilot_after_s) * 1000
            {
                self.set_autopilot(true);
            }
            self.player_input(input);
        }
        // Первый проход — обновление состояния, второй — шаг; удаление — после второго.
        let mut i = 0;
        while i < self.objs.len() {
            self.update(i);
            i += 1;
        }
        let mut i = 0;
        while i < self.objs.len() {
            self.step(i);
            if self.objs[i].ship().is_some() {
                crate::ai::ai_step(self, i);
            }
            i += 1;
        }
        self.sweep();
        if t.is_multiple_of(2) {
            self.push_apart();
        }
        self.regen_step();
        self.hits_follow();
        self.keller_step();
        self.exit_check();
        if self.multi.is_none() {
            self.follow_camera(input);
        }
    }

    /// Картинки попаданий едут за своими кораблями.
    fn hits_follow(&mut self) {
        for e in self.effects.iter_mut().filter(|e| e.ship != 0) {
            if let Some(o) = self.objs.iter().find(|o| o.id == e.ship) {
                e.pos = o.pos;
            }
        }
    }

    /// Починка артефактами-дроидами и своё восстановление `regen`: при `0,01 ≤ r < 10` — +1 прочности раз в `Round(10 / r)` тактов, при
    /// `r ≥ 10` — каждый такт `+Round(r / 10)`; до предела.
    fn regen_step(&mut self) {
        let t = self.tick;
        for o in &mut self.objs {
            if o.droids > 0 && !o.removed && o.hp > 0 && (t - 1).is_multiple_of(DROID_TICKS) {
                o.hp = (o.hp + o.droids).min(o.hp_max).max(o.hp);
            }
            let r = o.regen;
            if o.removed || o.hp <= 0 || r < 0.01 || o.ship().is_none() {
                continue;
            }
            let add = if r < 10.0 {
                let every = ((10.0 / r).round_ties_even() as u32).max(1);
                i32::from(t.is_multiple_of(every))
            } else {
                (r / 10.0).round_ties_even() as i32
            };
            o.hp = (o.hp + add).min(o.hp_max);
        }
    }

    /// Выход из боя партии: игрок жив и стоит в зоне вида 2, 3 или 4 — итог «выход», до победы и после неё. Когда
    /// участников несколько, после победы бой кончает не всегда хозяин — его выход проверяет сервер.
    fn exit_check(&mut self) {
        let won = self.outcome.filter(|o| o.win && !o.exit);
        let ended = self.outcome.is_some() && (won.is_none() || self.multi.is_some());
        if !self.party || ended {
            return;
        }
        if self.in_exit(self.player) {
            let t = self.tick;
            self.outcome = Some(Outcome {
                win: won.is_some(),
                tick: t,
                panel: t,
                back: None,
                exit: true,
                winner: won.and_then(|o| o.winner),
            });
        }
    }

    /// Живой корабль `ship` — в зоне выхода: вида 2, 3 или 4.
    pub fn in_exit(&self, ship: u32) -> bool {
        let Some(me) = self.obj(ship).filter(|o| o.hp > 0).map(|o| o.pos) else {
            return false;
        };
        (0..self.map.zones.len()).any(|zi| {
            let z = self.zone(zi);
            (2..=4).contains(&z.kind)
                && self.dist(
                    me,
                    Pos {
                        lon: z.lon,
                        polar: z.polar,
                        course: 0.0,
                    },
                ) <= z.r
        })
    }

    /// Наезд камеры.
    fn approach(&mut self) {
        let goal = self.r + BATTLE_LIFT;
        let mut step = ((self.cam - goal) / 20.0).max(10.0);
        step = step.min(self.prev_step + 50.0).max(self.prev_step - 10.0);
        self.prev_step = step;
        self.cam -= step;
        if self.cam <= goal {
            self.cam = goal;
            self.view = 0;
            self.prev_flags = [false; 6];
            self.autopilot = false;
            self.last_input = self.tick;
            if let Some(i) = self.index_of(self.player) {
                self.objs[i].stun_until = 0;
            }
            for k in 0..self.pilots.len() {
                let p = &mut self.pilots[k];
                p.prev_flags = [false; 6];
                p.autopilot = false;
                p.last_input = self.tick;
                if let Some(i) = self.index_of(self.pilots[k].ship) {
                    self.objs[i].stun_until = 0;
                }
            }
        }
    }

    /// Дерётся ли кто из игроков: у живого корабля есть враги. В бою нескольких игроков — у любого, кто не вышел:
    /// гибель первого остальным боя не меняет.
    pub(crate) fn players_fight(&self) -> bool {
        if self.multi.is_none() {
            return self.player_enemies() > 0;
        }
        (self.pilots.iter().filter(|p| !p.quit)).any(|p| {
            self.obj(p.ship)
                .is_some_and(|o| o.hp > 0 && o.ship().is_some_and(|s| !s.enemies.is_empty()))
        })
    }

    /// Живых врагов-кораблей у игрока.
    pub(crate) fn player_enemies(&self) -> usize {
        self.obj(self.player)
            .and_then(|o| o.ship())
            .map_or(0, |s| s.enemies.len())
    }

    pub fn set_autopilot(&mut self, on: bool) {
        self.autopilot = on;
        if let Some(s) = self
            .index_of(self.player)
            .and_then(|i| self.objs[i].ship_mut())
        {
            s.ai_on = on;
        }
    }

    /// Клавиши игрока, в том числе на паузе: смена флагов — такт ввода и выключение автопилота; `A`; выбор и
    /// перенос гнёзд. Зажатая клавиша — ввод каждого такта: пока её держат, автопилот сам не включается. Итог — номер объекта игрока.
    fn player_keys(&mut self, input: &Input) -> Option<usize> {
        let flags = input.flags();
        if flags != self.prev_flags {
            self.last_input = self.tick;
            if self.autopilot {
                self.set_autopilot(false);
            }
            self.prev_flags = flags;
        } else if flags.contains(&true) {
            self.last_input = self.tick;
        }
        if input.autopilot {
            let on = !self.autopilot;
            self.set_autopilot(on);
            self.last_input = self.tick;
        }
        let i = self.index_of(self.player)?;
        self.choose_slots(i, input);
        Some(i)
    }

    /// Ввод игрока: клавиши; без автопилота — тяга, поворот, огонь.
    fn player_input(&mut self, input: &Input) {
        let Some(i) = self.player_keys(input) else {
            return;
        };
        // После победы бой идёт дальше: полёт и огонь — как прежде.
        if self.autopilot {
            return;
        }
        self.drive(i, input);
    }

    /// Автопилот игрока `k` боя нескольких игроков: у его корабля ИИ включён на автопилоте.
    pub fn set_pilot_autopilot(&mut self, k: usize, on: bool) {
        let Some(p) = self.pilots.get_mut(k) else {
            return;
        };
        p.autopilot = on;
        let ship = p.ship;
        if let Some(s) = self.index_of(ship).and_then(|i| self.objs[i].ship_mut()) {
            s.ai_on = on;
        }
    }

    /// Вводы игроков боя нескольких игроков: вышедший — корабль убирается; погибший — без
    /// ввода; живой — автопилот после простоя, как в бою из меню, затем ввод.
    // После победы в отдельной арене оставляем движение и лечение. ИИ, снаряды,
    // урон зон и смена исхода больше не исполняются. Бой партии сюда не попадает.
    fn victory_flight(&mut self, inputs: &[Input]) {
        self.clock += 1;
        self.tick += 1;
        self.sounds.clear();
        self.effects.retain(|e| self.clock < e.start + e.ticks);
        self.objs.retain(|o| !matches!(&o.kind, Kind::Shot(_)));
        self.bonuses();
        for k in 0..self.pilots.len() {
            let input = inputs.get(k).copied().unwrap_or_default();
            if input.quit {
                self.pilots[k].quit = true;
            }
            if self.pilots[k].quit {
                continue;
            }
            let Some(i) = self
                .index_of(self.pilots[k].ship)
                .filter(|&i| self.objs[i].hp > 0)
            else {
                continue;
            };
            self.objs[i].zone_damage = false;
            self.objs[i].stun_until = 0;
            self.drive(
                i,
                &Input {
                    forward: input.forward,
                    back: input.back,
                    left: input.left,
                    right: input.right,
                    ..Input::default()
                },
            );
            // Поворот и множители — здесь же, как в обычном такте.
            self.update(i);
            self.ship_step(i);
        }
    }

    fn pilots_input(&mut self, inputs: &[Input]) {
        let t = self.tick;
        for k in 0..self.pilots.len() {
            let input = inputs.get(k).copied().unwrap_or_default();
            if self.pilots[k].quit {
                continue;
            }
            let Some(i) = self
                .index_of(self.pilots[k].ship)
                .filter(|&i| self.objs[i].hp > 0)
            else {
                continue;
            };
            let p = &self.pilots[k];
            let enemies_left = !p.first_enemies.is_empty()
                && self.objs[i].ship().is_some_and(|s| !s.enemies.is_empty());
            if !p.autopilot
                && enemies_left
                && !self.autopilot_disabled
                && u64::from(t.saturating_sub(p.last_input)) * 20
                    > u64::from(self.autopilot_after_s) * 1000
            {
                self.set_pilot_autopilot(k, true);
            }
            self.pilot_input(k, i, &input);
        }
    }

    /// Ввод игрока `k` (его корабль — объект `i`): как [`Battle::player_input`]; после итога боя корабль не
    /// управляется.
    fn pilot_input(&mut self, k: usize, i: usize, input: &Input) {
        let flags = input.flags();
        if flags != self.pilots[k].prev_flags {
            self.pilots[k].last_input = self.tick;
            if self.pilots[k].autopilot {
                self.set_pilot_autopilot(k, false);
            }
            self.pilots[k].prev_flags = flags;
        } else if flags.contains(&true) {
            self.pilots[k].last_input = self.tick;
        }
        if input.autopilot {
            let on = !self.pilots[k].autopilot;
            self.set_pilot_autopilot(k, on);
            self.pilots[k].last_input = self.tick;
        }
        self.choose_slots(i, input);
        if self.pilots[k].autopilot || self.outcome.is_some_and(|o| !o.win) {
            return;
        }
        self.drive(i, input);
    }

    /// Игрок `k` вышел из боя: его корабль убирается, как погибший (взрыв, итог боя — как при гибели).
    fn pilot_quit(&mut self, k: usize) {
        self.set_pilot_autopilot(k, false);
        self.pilots[k].quit = true;
        let Some(i) = self.index_of(self.pilots[k].ship) else {
            return;
        };
        if self.objs[i].hp > 0 {
            let o = &mut self.objs[i];
            o.hp = 0;
            o.thrust = 0.0;
            o.turn_in = 0.0;
            self.dies(i);
        }
    }

    /// Выбор и перенос гнёзд корабля `i` по вводу.
    fn choose_slots(&mut self, i: usize, input: &Input) {
        if let Some(s) = self.objs[i].ship_mut() {
            choose(&mut s.slots, &mut s.cur, input.select, input.swap_group);
        }
    }

    /// Тяга, поворот и огонь корабля `i` по вводу.
    fn drive(&mut self, i: usize, input: &Input) {
        let o = &mut self.objs[i];
        o.thrust = if input.forward {
            2.5
        } else if input.back {
            -1.8
        } else {
            0.0
        };
        o.turn_in = if input.left {
            -100.0
        } else if input.right {
            100.0
        } else {
            0.0
        };
        if input.fire1 {
            self.fire_group(i, 0);
        }
        if input.fire2 {
            self.fire_group(i, 1);
        }
    }

    /// Обновление состояния: энергия, поворот, множители; у корабля с ИИ — зона.
    fn update(&mut self, i: usize) {
        let t = self.tick;
        let o = &mut self.objs[i];
        if o.removed || o.ship().is_none() {
            return;
        }
        let mut rm = o.reload_mult;
        let bonus = o.ship().map_or([0; 8], |s| s.bonus);
        // Бонус «перезарядка» — рост энергии ещё × 2.
        if bonus[5] > 0 {
            rm *= 2.0;
        }
        if let Some(s) = o.ship_mut() {
            for sl in &mut s.slots {
                sl.energy = (sl.energy + (f64::from(sl.growth) * rm).round_ties_even() as i32)
                    .min(sl.store);
            }
        }
        if o.turn_in != 0.0 {
            // Множитель скорости скрипт может задать любым, и отрицательным.
            let lim = (o.turn_rate * o.turn_mult).abs();
            o.pos.course = norm(o.pos.course + o.turn_in.clamp(-lim, lim));
        }
        let player = o.ship().is_some_and(|s| s.player);
        let (sm, tm) = if o.stun_until > t {
            if player { (0.7, 0.6) } else { (0.5, 0.4) }
        } else {
            (1.0, 1.0)
        };
        o.speed_mult = sm * o.move_mult;
        o.turn_mult = tm * o.move_mult;
        // Бонусы «скорость» и «замедление» — множители скорости и поворота × 1,2 и × 0,7, вместе — перемножаются.
        for (k, m) in [(1, 1.2), (2, 0.7)] {
            if bonus[k] > 0 {
                o.speed_mult *= m;
                o.turn_mult *= m;
            }
        }
        if self.objs[i].ship().is_some_and(|s| s.ai_on) {
            crate::ai::locate(self, i);
        }
    }

    /// Шаг объекта.
    fn step(&mut self, i: usize) {
        if self.objs[i].removed {
            return;
        }
        match &self.objs[i].kind {
            Kind::Ship(_) => self.ship_step(i),
            Kind::Shot(_) => self.shot_step(i),
            Kind::Barrier(_) | Kind::Item(_) => {}
        }
    }

    /// Шаг корабля.
    fn ship_step(&mut self, i: usize) {
        let t = self.tick;
        self.move_step(i);
        let o = &mut self.objs[i];
        if o.hp <= 0 {
            o.vel = [0.0, 0.0];
            o.thrust = 0.0;
        } else {
            // Счётчики бонусов −1; «восстановление» — +1 прочности за такт; «раскрытие» убывает, пока невидимость
            // действует.
            let (hp, max) = (o.hp, o.hp_max);
            let mut heal = false;
            if let Some(s) = o.ship_mut() {
                heal = s.bonus[0] > 0;
                if s.bonus[7] > 0 {
                    s.reveal = s.reveal.saturating_sub(1);
                }
                for c in &mut s.bonus {
                    *c = c.saturating_sub(1);
                }
            }
            if heal {
                o.hp = (hp + 1).min(max);
            }
        }
        let o = &self.objs[i];
        if t.is_multiple_of(4) && o.hp > 0 {
            self.sense(i);
        }
        if t & 64 == 0 && self.objs[i].hp > 0 {
            self.out_of_walls(i);
        }
        if let Some(s) = self.objs[i].ship_mut() {
            s.counter = (s.counter + 1) % 10_000;
        }
    }

    /// Шаг движения.
    pub(crate) fn move_step(&mut self, i: usize) {
        let r = self.r;
        let player = self.objs[i].ship().is_some_and(|s| s.player);
        let o = &self.objs[i];
        let b = rad(o.pos.course);
        let mut f = [
            b.dsin() * o.thrust * o.move_mult,
            -b.dcos() * o.thrust * o.move_mult,
        ];
        if o.gravity {
            let mut best: Option<(f64, f64, f64, i32)> = None;
            for (zi, &g) in self.zone_gravity.iter().enumerate() {
                if g == 0 {
                    continue;
                }
                let z = self.zone(zi);
                let (d, a) = Pos {
                    course: 0.0,
                    ..o.pos
                }
                .toward(z.lon, z.polar, r);
                let key = if d < z.r { f64::NEG_INFINITY } else { d - z.r };
                if best.is_none_or(|x| key < x.0) {
                    best = Some((key, d, a, g));
                }
                if key == f64::NEG_INFINITY {
                    break;
                }
            }
            if let Some((_, d, a, g)) = best {
                let lim: f64 = if player && o.speed() > 2.0 { 8.0 } else { 2.0 };
                let x = f64::from(g.abs()) * o.mass / (d * d + 0.1);
                let val = if g < 0 {
                    -(lim / 2.0).min(x)
                } else {
                    lim.min(x)
                };
                let a = rad(a);
                f[0] += a.dsin() * val * o.grav_mult;
                f[1] += -a.dcos() * val * o.grav_mult;
            }
        }
        if o.zone_damage && o.hp > 0 {
            let mut hits = Vec::new();
            for (zi, &dmg) in self.zone_damage.iter().enumerate() {
                if dmg == 0 {
                    continue;
                }
                let z = self.zone(zi);
                let (d, _) = o.pos.toward(z.lon, z.polar, r);
                if z.r + o.zone_radius + 5.0 > d {
                    hits.push((zi, dmg));
                }
            }
            for (zi, dmg) in hits {
                if dmg < 0 {
                    let o = &mut self.objs[i];
                    o.hp = (o.hp - dmg).min(o.hp_max);
                } else {
                    self.damage(i, f64::from(dmg), None, false);
                    if self.sys.below(11) == 0
                        && let Some(s) = self.objs[i].ship_mut()
                        && s.ai_on
                    {
                        s.ai.harm = Some(zi);
                    }
                }
            }
        }
        let o = &mut self.objs[i];
        o.vel[0] += f[0] / o.mass;
        o.vel[1] += f[1] / o.mass;
        let mut s = o.speed().min(o.limit * o.speed_mult);
        s = (s - remap(s, 0.0, o.limit, 0.007, 0.18)).max(0.0);
        // Скорость поворота игрока на следующий такт — по этой скорости, до отражения от стен.
        if player {
            o.turn_rate = remap(s, 0.0, o.limit, 3.8, 2.5);
        }
        let mut d = deg(o.vel[0].datan2(-o.vel[1]));
        if player {
            d = align_flight(d, o.pos.course);
        }
        let pos = o.pos;
        let walls = o.walls;
        if walls
            && s != 0.0
            && let Some((s2, dd)) = self.reflect(pos, d, s)
        {
            s = s2;
            d = norm(d + dd);
        }
        let o = &mut self.objs[i];
        if s > 0.0 {
            let turn = diff(d, o.pos.course);
            let m = Pos { course: d, ..o.pos }.moved(s, r);
            let after = m.course;
            o.pos = Pos {
                course: norm(after + turn),
                ..m
            };
            o.traveled += s;
            let a = rad(after);
            o.vel = [a.dsin() * s, -a.dcos() * s];
        } else {
            o.vel = [0.0, 0.0];
        }
    }

    /// Отражение от твёрдых стен: `None` — стены нет.
    fn reflect(&self, pos: Pos, d: f64, s: f64) -> Option<(f64, f64)> {
        let fr = Frame::new(pos, self.cam, 0.0);
        let m = Pos { course: d, ..pos }.moved(s, self.r);
        let (mx, my, _) = fr.local(self.xyz(m));
        let h = deg(mx.datan2(-my));
        for w in self.walls.iter().filter(|w| w.solid) {
            let (ax, ay, az) = fr.local(w.a);
            let (bx, by, bz) = fr.local(w.b);
            if az >= fr.z0 || bz >= fr.z0 {
                continue;
            }
            let (ex, ey) = (bx - ax, by - ay);
            let len = ex.dhypot(ey);
            if len == 0.0 || (ax * ey - ay * ex).abs() / len > 11.0 {
                continue;
            }
            let den = ex * my - ey * mx;
            if den.abs() < 1e-12 {
                continue;
            }
            let u = -(ax * my - ay * mx) / den;
            let t = (ax * ey - ay * ex) / (mx * ey - my * ex);
            if !(-0.0001..=1.0001).contains(&u) || t < 0.0 {
                continue;
            }
            let (nx, ny) = (-ey / len, ex / len);
            let k = -(mx * nx + my * ny);
            let (rx, ry) = ((mx + 2.0 * k * nx) * 0.8, (my + 2.0 * k * ny) * 0.8);
            let dd = diff(h, deg(rx.datan2(-ry)));
            return Some((rx.dhypot(ry), dd));
        }
        None
    }

    /// Ближайшие стены на прямой направления `dir` (абсолютный курс) от точки: дугой впереди и позади.
    pub(crate) fn walls_on_line(&self, pos: Pos, dir: f64) -> (f64, f64) {
        let fr = Frame::new(pos, self.cam, dir);
        let (mut ahead, mut behind) = (f64::INFINITY, f64::INFINITY);
        for w in self.walls.iter().filter(|w| w.solid) {
            let (ax, ay, az) = fr.local(w.a);
            let (bx, by, bz) = fr.local(w.b);
            if az >= fr.z0 || bz >= fr.z0 || (ax > 0.0) == (bx > 0.0) {
                continue;
            }
            let y = ay + (by - ay) * (-ax) / (bx - ax);
            if y < 0.0 {
                ahead = ahead.min(-y);
            } else {
                behind = behind.min(y);
            }
        }
        let arc = |t: f64| {
            if t.is_finite() {
                deg((t / self.r).clamp(-1.0, 1.0).dasin()) * PI * self.r / 180.0
            } else {
                t
            }
        };
        (arc(ahead), arc(behind))
    }

    /// Путь от точки к цели закрыт: впереди в направлении цели стена ближе цели.
    pub(crate) fn path_closed(&self, from: Pos, to: Pos) -> bool {
        let (d, a) = from.toward(to.lon, to.polar, self.r);
        let (ahead, _) = self.walls_on_line(from, norm(from.course + a));
        ahead < d
    }

    /// Датчики препятствий.
    fn sense(&mut self, i: usize) {
        let o = &self.objs[i];
        let w = o.turn_rate * o.turn_mult;
        let v = o.limit;
        let (far, mid, near) = if w == 0.0 {
            (30.0, 30.0, 30.0)
        } else {
            (
                180.0 / w * 5.0 * v / PI * 2.0,
                180.0 / w * (5.0 * v / 4.0) / PI * 2.0,
                60.0,
            )
        };
        let level = |d: f64| {
            if d > far {
                0
            } else if d > mid {
                1
            } else if d > near {
                2
            } else {
                3
            }
        };
        let mut out = [0u8; 8];
        for k in 0..4 {
            let (a, b) = self.walls_on_line(o.pos, norm(o.pos.course + 45.0 * k as f64));
            out[k] = level(a);
            out[k + 4] = level(b);
        }
        if let Some(s) = self.objs[i].ship_mut() {
            s.sensors = out;
        }
    }

    /// «Внутренность стен»: корабль в зоне вида 10 — в центр ближайшей зоны вида 0 или 1, в чьём круге он
    /// не находится; курс прежний.
    fn out_of_walls(&mut self, i: usize) {
        let pos = self.objs[i].pos;
        let inside = |b: &Battle, zi: usize| {
            let z = b.zone(zi);
            pos.toward(z.lon, z.polar, b.r).0 < z.r
        };
        let n = self.map.zones.len();
        if !(0..n).any(|zi| self.map.zones[zi].kind == 10 && inside(self, zi)) {
            return;
        }
        let best = (0..n)
            .filter(|&zi| matches!(self.map.zones[zi].kind, 0 | 1) && !inside(self, zi))
            .map(|zi| {
                let z = self.zone(zi);
                (pos.toward(z.lon, z.polar, self.r).0, zi)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, zi)) = best {
            let z = self.zone(zi);
            let o = &mut self.objs[i];
            (o.pos.lon, o.pos.polar) = (z.lon, z.polar);
        }
    }

    /// Первое столкновение объекта `i`: первый по списку объект, с которым столкновение возможно; если
    /// он «не в счёт» (`skip`), столкновения в этот такт нет — дальше по списку не ищется.
    pub(crate) fn first_collision(&self, i: usize, skip: impl Fn(&Obj) -> bool) -> Option<usize> {
        let a = &self.objs[i];
        if a.radius <= 0.0 {
            return None;
        }
        (0..self.objs.len())
            .find(|&j| {
                let b = &self.objs[j];
                j != i
                    && !b.removed
                    && b.radius > 0.0
                    && (a.solid || b.solid)
                    && (!b.has_hp() || b.hp > 0)
                    && a.radius + b.radius >= self.dist(a.pos, b.pos)
            })
            .filter(|&j| !skip(&self.objs[j]))
    }

    /// Выстрел группой `g`. Итог — выстрел был.
    pub(crate) fn fire_group(&mut self, i: usize, g: usize) -> bool {
        let t = self.tick;
        let o = &self.objs[i];
        if o.hp <= 0 {
            return false;
        }
        let Some(s) = o.ship() else {
            return false;
        };
        // Бонус «блокировка оружия» — стрелять нельзя.
        if s.bonus[3] > 0 {
            return false;
        }
        let Some(cur) = s.cur[g].filter(|&c| c < s.slots.len()) else {
            return false;
        };
        if s.player
            && s.last_fired[g].0 != cur
            && t.saturating_sub(s.last_fired[g].1) < SWITCH_DELAY
        {
            return false;
        }
        if !s.slots[cur].ready(t) {
            return false;
        }
        // Множитель урона: 1,5 при бонусе «урон», иначе 1; × множитель урона объекта.
        let mult = o.dmg_mult * if s.bonus[4] > 0 { 1.5 } else { 1.0 };
        let player = s.player;
        let pos = o.pos;
        let (kind, base) = (s.slots[cur].kind, s.slots[cur].damage);
        if let Some(s) = self.objs[i].ship_mut() {
            s.reveal = REVEAL_TICKS;
            s.slots[cur].last = Some(t);
            if !(player && self.ammo) {
                s.slots[cur].energy -= s.slots[cur].cost;
            }
            s.last_fired[g] = (cur, t);
            s.fired = true;
        }
        if self.seen(pos) {
            self.sound(Sound::Shot(kind), pos);
        }
        self.fire_shots(i, kind, f64::from(base) * mult);
        let low = self.objs[i]
            .ship()
            .is_some_and(|s| s.slots[cur].energy < s.slots[cur].cost);
        if low && (g == 0 || player) {
            let t = self.tick;
            if let Some(s) = self.objs[i].ship_mut() {
                reselect(s, g, t);
            }
        }
        true
    }

    /// Урон объекту `i`: сумма, источник, «оглушающий».
    pub fn damage(&mut self, i: usize, a: f64, source: Option<u32>, stun: bool) {
        let t = self.tick;
        if self.objs[i].hp <= 0 || self.keller_immune(i) {
            return;
        }
        // Щит (бонус): получаемый урон × 0,4. Свой огонь — только корабль по кораблю:
        // барьер получает урон целиком (п. 3). Стрелок удалён — урон без источника.
        let is_ship = self.objs[i].ship().is_some();
        let source = source.filter(|&s| self.obj(s).is_some_and(|o| !o.removed));
        let shield = self.objs[i].ship().is_some_and(|s| s.bonus[6] > 0);
        let k = if shield { 0.4 } else { 1.0 };
        let mut a = (a * k * self.objs[i].taken_mult).round_ties_even() as i32;
        let target = self.objs[i].id;
        if is_ship
            && let Some(src) = source.and_then(|s| self.obj(s)).and_then(|o| o.ship())
            && !src.enemies.contains(&target)
        {
            a /= 4;
        }
        let player = self.objs[i].ship().is_some_and(|s| s.player);
        if player && self.god {
            return;
        }
        // Урон по игроку в партии: × 0,7 на автопилоте, × множитель боя с Келлером, × строка сложности `L6` —
        // каждый со своим `Round`.
        if player && self.party {
            let auto = self
                .pilot_of(self.objs[i].id)
                .map_or(self.autopilot, |k| self.pilots[k].autopilot);
            if auto {
                a = (f64::from(a) * 0.7).round_ties_even() as i32;
            }
            a = (f64::from(a) * self.keller_factor).round_ties_even() as i32;
            a = (f64::from(a) * self.hard_factor).round_ties_even() as i32;
        }
        let o = &mut self.objs[i];
        if stun {
            // Первый удар ставит срок без предела, предел игрока — только у удара по уже оглушённому.
            let more = a.max(0) as u32;
            o.stun_until = if o.stun_until <= t {
                t + more
            } else if player {
                (o.stun_until + more).min(t + STUN_LIMIT)
            } else {
                o.stun_until + more
            };
            o.hp = (o.hp - 2).max(0);
        } else {
            o.hp = (o.hp - a).max(0);
        }
        let pos = o.pos;
        if o.hp > 0 {
            let hits = self
                .effects
                .iter()
                .filter(|e| e.ship == target && e.image.starts_with("Bm.AB.hit00"))
                .count();
            if hits < if source.is_some() { 5 } else { 1 } {
                // Две целые тяги `I(−D div 4, D div 4)`; `D` — полный диаметр и за горизонтом.
                let d = self.objs[i]
                    .ship()
                    .map_or(BARRIER_SIZE, |s| s.diameter.round_ties_even() as i32)
                    / 4;
                let shift = (
                    f64::from(self.sys.int(-d, d)),
                    f64::from(self.sys.int(-d, d)),
                );
                let front = self.seen(pos);
                self.effects.push(Effect {
                    pos,
                    image: format!("Bm.AB.hit00_{}", if front { 'f' } else { 's' }),
                    start: self.clock,
                    ticks: HIT_TICKS,
                    shift,
                    ship: target,
                });
                if player {
                    self.sound(Sound::Hit, pos);
                }
            }
        } else {
            self.dies(i);
        }
        // ИИ после урона: такт урона, попадания, цель := источник-враг, если цели нет или она дальше дальности.
        let src = source.and_then(|s| self.obj(s)).map(|o| (o.id, o.pos));
        let max_range = self.objs[i]
            .ship()
            .map_or(0.0, |s| s.slots.iter().map(|x| x.range).fold(0.0, f64::max));
        let tpos = self.objs[i]
            .ship()
            .and_then(|s| s.ai.target)
            .and_then(|x| self.obj(x))
            .map(|o| o.pos);
        let me = self.objs[i].pos;
        let far = tpos.is_none_or(|p| self.dist(me, p) > max_range);
        if let Some(s) = self.objs[i].ship_mut() {
            s.ai.last_hit = Some(t);
            s.ai.hits += 1;
            if let Some((id, _)) = src
                && s.enemies.contains(&id)
                && far
            {
                s.ai.target = Some(id);
            }
        }
    }

    /// Гибель: перед горизонтом — взрыв и удаление по его концу, за горизонтом — удаление сразу.
    /// Барьер: невидимые стены — не твёрдые, урон и гравитация зоны — 0. Игрок — поражение.
    fn dies(&mut self, i: usize) {
        if self.keller_decay_start(i) {
            return;
        }
        let t = self.tick;
        let pos = self.objs[i].pos;
        let front = self.seen(pos);
        if let Kind::Barrier(bp) = &mut self.objs[i].kind {
            bp.died = Some(t);
            let (zone, walls) = (bp.zone, bp.walls.clone());
            for w in walls {
                self.walls[w].solid = false;
            }
            self.zone_damage[zone] = 0;
            self.zone_gravity[zone] = 0;
        }
        if let Some(s) = self.objs[i].ship_mut() {
            s.died = Some(t);
        }
        if front {
            let k = usize::try_from(self.sys.below(2)).unwrap_or(0);
            // Звук гибели: у барьера — `ab_Expl0` / `ab_Expl1`, у корабля — один из шести взрывов.
            let sound = if matches!(self.objs[i].kind, Kind::Barrier(_)) {
                Sound::BarrierExplosion(self.sys.below(2) as u8)
            } else {
                Sound::Explosion(self.sys.below(6) as u8)
            };
            self.sound(sound, pos);
            let c = self.clock;
            self.effects.push(Effect {
                pos,
                image: format!("Bm.Weapon.Expl{k}"),
                start: c,
                ticks: SHIP_BLAST_TICKS[k],
                shift: (0.0, 0.0),
                ship: 0,
            });
            self.objs[i].dying_until = Some(c + SHIP_BLAST_TICKS[k]);
        } else {
            self.objs[i].removed = true;
        }
        if self.multi.is_some() {
            self.multi_death(i);
        } else if self.objs[i].id == self.player && self.outcome.is_none_or(|o| o.win) {
            // После победы можно и погибнуть — тогда это поражение.
            self.outcome = Some(Outcome {
                win: false,
                tick: t,
                panel: t + LOSE_PANEL_TICKS,
                back: Some(t + LOSE_PANEL_TICKS + LOSE_RETURN_TICKS),
                exit: false,
                winner: None,
            });
        }
    }

    fn multi_death(&mut self, i: usize) {
        let t = self.tick;
        let id = self.objs[i].id;
        if self.multi != Some(Multi::Coop)
            || self.outcome.is_some_and(|o| !o.win)
            || self.pilot_of(id).is_none()
        {
            return;
        }
        if self
            .pilots
            .iter()
            .any(|p| self.obj(p.ship).is_some_and(Obj::alive))
        {
            return;
        }
        self.outcome = Some(Outcome {
            win: false,
            tick: t,
            panel: t + LOSE_PANEL_TICKS,
            back: Some(t + LOSE_PANEL_TICKS + LOSE_RETURN_TICKS),
            exit: false,
            winner: None,
        });
    }

    fn multi_outcome(&mut self) {
        if self.outcome.is_some() {
            return;
        }
        let t = self.tick;
        let alive: Vec<u32> = self
            .pilots
            .iter()
            .map(|p| p.ship)
            .filter(|&id| self.obj(id).is_some_and(Obj::alive))
            .collect();
        let win = match self.multi {
            Some(Multi::Coop) => {
                let enemies = if self.party {
                    &self.first_enemies
                } else {
                    &self.foe_ids
                };
                if alive.is_empty() || enemies.iter().any(|&id| self.obj(id).is_some()) {
                    return;
                }
                for o in &mut self.objs {
                    if matches!(o.kind, Kind::Barrier(_)) && o.hp > 20 {
                        o.hp = 20;
                    }
                }
                true
            }
            Some(Multi::Versus) => {
                let dying = self
                    .pilots
                    .iter()
                    .any(|p| self.obj(p.ship).is_some_and(|o| !o.alive()));
                if alive.len() > 1 || dying {
                    return;
                }
                if self.party
                    && !alive.is_empty()
                    && self.first_enemies.iter().any(|&id| self.obj(id).is_some())
                {
                    return;
                }
                !alive.is_empty()
            }
            None => return,
        };
        for k in 0..self.pilots.len() {
            self.set_pilot_autopilot(k, false);
            if let Some(i) = self.index_of(self.pilots[k].ship) {
                self.objs[i].thrust = 0.0;
                self.objs[i].turn_in = 0.0;
            }
        }
        self.outcome = Some(Outcome {
            win,
            tick: t,
            panel: t,
            back: None,
            exit: false,
            winner: (self.multi == Some(Multi::Versus))
                .then(|| alive.first().copied())
                .flatten(),
        });
    }

    /// Удаление помеченных и итог: удалённый корабль уходит из списков врагов; у игрока не осталось
    /// врагов с ИИ — победа (после конца взрыва последнего).
    fn sweep(&mut self) {
        let t = self.tick;
        let c = self.clock;
        for o in &mut self.objs {
            if o.dying_until.is_some_and(|e| c >= e) {
                o.removed = true;
            }
        }
        let gone: Vec<u32> = self
            .objs
            .iter()
            .filter(|o| o.removed && o.ship().is_some())
            .map(|o| o.id)
            .collect();
        self.objs.retain(|o| !o.removed);
        if gone.is_empty() {
            return;
        }
        for o in &mut self.objs {
            if let Some(s) = o.ship_mut() {
                s.enemies.retain(|e| !gone.contains(e));
                if s.ai.target.is_some_and(|x| gone.contains(&x)) {
                    s.ai.target = None;
                }
            }
        }
        if self.multi.is_some() {
            self.multi_outcome();
            return;
        }
        let player_alive = self.obj(self.player).is_some_and(|o| o.hp > 0);
        if player_alive && self.player_enemies() == 0 && self.outcome.is_none() {
            self.set_autopilot(false);
            if let Some(i) = self.index_of(self.player) {
                self.objs[i].thrust = 0.0;
                self.objs[i].turn_in = 0.0;
            }
            for o in &mut self.objs {
                if matches!(o.kind, Kind::Barrier(_)) && o.hp > 20 {
                    o.hp = 20;
                }
            }
            self.outcome = Some(Outcome {
                win: true,
                tick: t,
                panel: t,
                back: None,
                exit: false,
                winner: None,
            });
        }
    }

    /// Расталкивание: в чётные такты, после всего такта.
    fn push_apart(&mut self) {
        let n = self.objs.len();
        for a in 0..n {
            if !self.objs[a].alive() || matches!(self.objs[a].kind, Kind::Barrier(_)) {
                continue;
            }
            for b in 0..n {
                if a == b || !self.objs[b].alive() {
                    continue;
                }
                if matches!(self.objs[b].kind, Kind::Barrier(_)) && self.objs[b].zone_radius <= 1.0
                {
                    continue;
                }
                let (pa, pb) = (self.objs[a].pos, self.objs[b].pos);
                let (d, az) = Pos { course: 0.0, ..pa }.toward(pb.lon, pb.polar, self.r);
                let rr = self.objs[a].zone_radius + self.objs[b].zone_radius;
                if !(rr > d && d > 0.0) {
                    continue;
                }
                let o = &mut self.objs[a];
                let v = (o.speed() / 2.0).max(1.0);
                let away = rad(norm(az + 180.0));
                o.vel = [away.dsin() * v, -away.dcos() * v];
                crate::ai::collided(self, a);
            }
        }
    }

    /// Камера: точка наблюдения догоняет игрока не больше чем на 14; клавиши поворота вертят кадр.
    fn follow_camera(&mut self, input: &Input) {
        let Some(p) = self.obj(self.player).map(|o| o.pos) else {
            return;
        };
        chase(&mut self.obs, p, self.r);
        if !self.autopilot {
            turn_view(&mut self.obs, input);
        }
    }

    /// Осмотр на паузе: клавиши полёта двигают точку наблюдения, следом камера, как обычно, возвращается к
    /// кораблю. `Ctrl` — клавиша огня первой группы. Курс точки не меняется.
    fn look_around(&mut self, input: &Input) {
        let s = LOOK_STEP[usize::from(input.fire1)];
        if input.forward {
            self.obs.polar = (self.obs.polar - s).max(0.0);
        } else if input.back {
            self.obs.polar = (self.obs.polar + s).min(180.0);
        }
        if input.left {
            self.obs.lon = norm(self.obs.lon - s);
        } else if input.right {
            self.obs.lon = norm(self.obs.lon + s);
        }
        if let Some(p) = self.obj(self.player).map(|o| o.pos) {
            chase(&mut self.obs, p, self.r);
        }
    }

    /// Звук такта в точке (играет клиент).
    pub(crate) fn sound(&mut self, sound: Sound, pos: Pos) {
        self.sounds.push(SoundEvent { sound, pos });
    }

    /// Состояние для экрана.
    pub fn view(&self) -> crate::state::ViewState {
        crate::state::view_of(self)
    }

    /// Как [`Battle::view`], но камера — `obs`.
    pub fn view_from(&self, obs: Pos) -> crate::state::ViewState {
        crate::state::view_with(self, self.player, self.autopilot, &self.first_enemies, obs)
    }

    /// Состояние для экрана игрока боя нескольких игроков: свой корабль `me` (гнёзда, автопилот, значки врагов по
    /// его начальному списку, итог — его), камера — `obs` (своя у каждого).
    pub fn view_for(&self, me: u32, obs: Pos) -> crate::state::ViewState {
        crate::state::view_for(self, me, obs)
    }
}

/// Что корабль игрока уносит из боя в следующий бой того же перелёта: гнёзда с энергией и тактами последних
/// выстрелов, текущие гнёзда, прошлые выстрелы групп, бонусы, «раскрытие», отметка «стрелял». Прочность несёт мир,
/// номер такта — описание боя.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Carry {
    pub slots: Vec<Slot>,
    pub cur: [Option<usize>; 2],
    pub last_fired: [(usize, u32); 2],
    pub bonus: [u32; 8],
    pub reveal: u32,
    pub fired: bool,
}

impl Carry {
    /// Корабль при открытии аркады: полная энергия у орудий `kinds`, прошлых выстрелов и бонусов нет.
    pub fn open(kinds: &[u8], second: u8, places: &[u8]) -> Carry {
        let mut c = Carry {
            slots: Slot::series(kinds, second, places),
            ..Carry::default()
        };
        settle(&c.slots, &mut c.cur);
        c
    }

    /// Экран корабля на карте перелёта закрыт — орудия заново, как в бою ([`Battle::rearm_player`]).
    pub fn rearm(&mut self, kinds: &[u8], second: u8, places: &[u8]) {
        self.slots = refit(std::mem::take(&mut self.slots), kinds, second, places);
        settle(&self.slots, &mut self.cur);
    }

    /// Выбор (`1…5`) и перенос орудия между группами (`Shift+1…5`, щелчок по `F<n>`) на карте перелёта — как в бою.
    pub fn choose(&mut self, select: Option<u8>, swap_group: Option<u8>) {
        choose(&mut self.slots, &mut self.cur, select, swap_group);
    }

    /// Биты второй группы — для записи в сами орудия, как [`Battle::groups`].
    pub fn groups(&self) -> u8 {
        let bits = self.slots.iter().take(8).enumerate();
        bits.fold(0, |m, (i, x)| m | (u8::from(x.group2) << i))
    }

    /// Надеть на корабль с орудиями `kinds` и группами `second`. Орудия на карте перелёта сменили — как после экрана
    /// корабля: энергия остаётся только у прежних.
    fn put_on(&self, s: &mut ShipPart, kinds: &[u8], second: u8, places: &[u8]) {
        let same = |a: &[Slot], b: &[Slot]| {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.item == y.item)
        };
        s.slots = if same(&self.slots, &s.slots) {
            let groups = s.slots.iter().map(|x| (x.group2, x.place));
            let old = self.slots.iter().cloned();
            old.zip(groups)
                .map(|(x, (group2, place))| Slot { group2, place, ..x })
                .collect()
        } else {
            refit(self.slots.clone(), kinds, second, places)
        };
        s.cur = self.cur;
        s.last_fired = self.last_fired;
        s.bonus = self.bonus;
        s.reveal = self.reveal;
        s.fired = self.fired;
    }
}

/// Гнёзда заново по орудиям `kinds`: энергия того же орудия из `old` — прежняя, если не больше запаса, иначе 0.
fn refit(mut old: Vec<Slot>, kinds: &[u8], second: u8, places: &[u8]) -> Vec<Slot> {
    let mut slots = Slot::series(kinds, second, places);
    for slot in &mut slots {
        slot.energy = 0;
        if let Some(j) = old.iter().position(|o| o.item == slot.item) {
            let o = old.remove(j);
            if o.energy <= slot.store {
                slot.energy = o.energy;
            }
        }
    }
    slots
}

/// Камера: точка наблюдения `obs` догоняет точку `p` не больше чем на 14 за такт.
pub fn chase(obs: &mut Pos, p: Pos, r: f64) {
    let (d, a) = obs.toward(p.lon, p.polar, r);
    let d = d.min(14.0);
    if d > 0.0 {
        let m = Pos {
            course: norm(obs.course + a),
            ..*obs
        }
        .moved(d, r);
        (obs.lon, obs.polar) = (m.lon, m.polar);
    }
}

/// Клавиши поворота вертят кадр. Знак — как у входа поворота корабля: влево — минус.
pub fn turn_view(obs: &mut Pos, input: &Input) {
    if input.left {
        obs.course = norm(obs.course - 0.3);
    } else if input.right {
        obs.course = norm(obs.course + 0.3);
    }
}

/// Выбор и перенос: номера — гнёзда корпуса 1…5, а не места в списке орудий; в гнезде нет годного орудия —
/// ничего.
fn choose(
    slots: &mut [Slot],
    cur: &mut [Option<usize>; 2],
    select: Option<u8>,
    swap_group: Option<u8>,
) {
    if let Some(k) = select.and_then(|n| Slot::at_place(slots, n)) {
        cur[usize::from(slots[k].group2)] = Some(k);
        settle(slots, cur);
    }
    if let Some(k) = swap_group.and_then(|n| Slot::at_place(slots, n)) {
        slots[k].group2 = !slots[k].group2;
        settle(slots, cur);
    }
}

/// Приведение выбора в порядок: текущее первой группы, оказавшееся во второй, — сброс; нет текущего — первое
/// гнездо группы по порядку. Так же для второй.
pub fn normalize(s: &mut ShipPart) {
    settle(&s.slots, &mut s.cur);
}

fn settle(slots: &[Slot], cur: &mut [Option<usize>; 2]) {
    for (g, second) in [(0, false), (1, true)] {
        if cur[g].is_some_and(|c| slots.get(c).is_none_or(|x| x.group2 != second)) {
            cur[g] = None;
        }
        if cur[g].is_none() {
            cur[g] = slots.iter().position(|x| x.group2 == second);
        }
    }
}

/// Перевыбор в группе `g`: обход гнёзд группы по кругу от текущего; оценка `Round(энергия/запас·100)` и
/// +100, если из гнезда можно стрелять; лучшее (первое при равенстве) — текущее.
pub fn reselect(s: &mut ShipPart, g: usize, t: u32) {
    let n = s.slots.len();
    let Some(cur) = s.cur[g] else {
        return;
    };
    let second = g == 1;
    let mut best: Option<(i32, usize)> = None;
    for k in 0..n {
        let j = (cur + k) % n;
        let x = &s.slots[j];
        if x.group2 != second && !(g == 1 && !s.player) {
            continue;
        }
        let score = (f64::from(x.energy) / f64::from(x.store.max(1)) * 100.0).round_ties_even()
            as i32
            + if x.ready(t) { 100 } else { 0 };
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, j));
        }
    }
    if let Some((_, j)) = best {
        s.cur[g] = Some(j);
    }
}
