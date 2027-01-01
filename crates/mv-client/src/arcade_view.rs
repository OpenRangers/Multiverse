use crate::forms::{Event, Form, res::Res};
use crate::gfx::{Draw, Gfx, Inst, Pipe, TexId};
use crate::screens::arcade::{self, AbView, Outcome, Ship, TICK_MS, Weapon};
use crate::screens::msgbox::{Answer, Icon, MsgBox};
use anyhow::Context;
use mv_arcade::battle::{Battle, Input, Sound, SoundEvent};
use mv_arcade::colors::Colors;
use mv_arcade::keller::{CAM_NEAR, CAM_TICKS, keller_camera};
use mv_arcade::map::Map;
use mv_arcade::opt::Opt;
use mv_arcade::sphere::{Pos, remap, to_xyz};
use mv_arcade::state::{Sprite, ViewState};
use mv_arcade::view::Camera;
use mv_proto::{ArcadeEnd, ArcadeInput, ArcadeStart, ArenaStart, PlayerId};
use std::path::Path;
use std::time::Instant;

mod arena;
mod pickup;

/// Дальнее положение камеры над шаром в начале боя и боевое.
const FAR: f64 = 20_000.0;
const NEAR: f64 = 1_300.0;
/// Возврат к экрану арен сам — через 500 тактов после панели поражения.
const LOSE_RETURN: u32 = 500;
/// Бой «все против всех»: панель итога видна после `ArcadeEnd` ещё столько, потом экран закрывается.
pub const END_HOLD_MS: u128 = 2_000;

/// Источник состояния: живой бой или образец без логики.
enum Source {
    Live {
        battle: Box<Battle>,
        /// Флаги клавиш (держатся) и разовые команды такта.
        held: Input,
        once: Input,
        state: Box<ViewState>,
    },
    Demo,
}

/// Выброшенный предмет — на арену.
fn throw_out(b: &mut Battle, slot: usize, it: &mv_proto::SpaceItemInfo) {
    let (mass, price) = it.info.as_ref().map_or((0, 0), |i| (i.size, i.price));
    b.throw_out(slot, it.kind, mass, price);
}

fn party_ship(b: &Battle, start: &ArcadeStart, me: PlayerId) -> Option<u32> {
    let k = start
        .participants
        .iter()
        .position(|&id| id == me)
        .unwrap_or(0);
    b.pilots.get(k).map(|p| p.ship)
}

/// Бой партии по сети: описание сервера, свой игрок, счёт тактов, вводы участников (для пересборки) и свои вводы к
/// отправке.
struct Net {
    scanner: bool,
    /// Гнёзда орудий своего корпуса — для кнопок и значков.
    hull: Option<arcade::HullGuns>,
    /// Предпросмотр награды дыры по порядку [`ArcadeStart::foes`].
    loot: Vec<Option<String>>,
    /// Серверу сказано, что поверх боя открыт вопрос ([`ArcadeView::take_asked`]).
    asked: bool,
    start: ArcadeStart,
    me: PlayerId,
    /// Номер следующего такта сервера.
    step: u32,
    /// Вводы всех участников по тактам с начала боя, в порядке ArcadeStart.
    log: Vec<Vec<Input>>,
    /// Выброшенное на экранах корабля: перед каким тактом, чьё место, что. Номера на арене — после куч узла.
    drops: Vec<(u32, usize, mv_proto::SpaceItemInfo)>,
    ship: Option<u32>,
    obs: Pos,
    /// Окно и камера разговора с Келлером: точка экрана зависит от окна, поэтому в бою одного игрока
    /// камера с начала вида 4 и до возврата к кораблю — своя, а не расчёта. Ведут её свои часы ([`ArcadeView::talk_step`]):
    /// такты сервера стоят, как только дошла камера расчёта. `talk_left` — сколько ещё тактов ей ехать.
    size: (f64, f64),
    talk: Option<Pos>,
    talk_left: u32,
    /// Зажатые клавиши последнего отправленного ввода и его такт.
    sent: ArcadeInput,
    sent_tick: Option<u32>,
    /// Свои вводы к отправке: (такт, ввод).
    out: Vec<(u32, ArcadeInput)>,
    /// Хэш сошёлся, пересборок, не сошёлся и после пересборки.
    hash_ok: u32,
    rebuilds: u32,
    diverged: u32,
    pace: Pace,
    /// Итог сервера и когда он пришёл.
    end: Option<(ArcadeEnd, Instant)>,
    /// Сколько мс экран ещё стоит после итога и сколько тактов боя за это время досчитано у себя.
    hold_ms: u128,
    after: u32,
    /// После победы бой идёт до выхода.
    won: Option<Won>,
}

/// Такт для ввода: следующий у сервера `step`, но не раньше прошлого отправленного + 1. Пока бой стоит, такт вперёд не
/// убегает: ввод дальше 50 тактов сервер не берёт, а вводы одного такта сводит сам.
fn input_tick(step: u32, sent: Option<u32>) -> u32 {
    sent.map_or(step, |s| step.max(s + 1)).min(step + 40)
}

/// Темп боя партии для журнала: такты сервера приходят 50 раз в секунду, и бой виден рывками, если они застревают в пути, даже когда сами кадры рисуются часто.
struct Pace {
    since: Instant,
    frames: u32,
    ticks: u32,
    last: Option<Instant>,
    /// Дольше всего без такта — за отрезок и за весь бой.
    gap: std::time::Duration,
    worst: std::time::Duration,
}

const PACE_SPAN: std::time::Duration = std::time::Duration::from_secs(5);
/// Перерыв между тактами, который уже виден как рывок.
const PACE_GAP: std::time::Duration = std::time::Duration::from_millis(200);

impl Pace {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            frames: 0,
            ticks: 0,
            last: None,
            gap: Default::default(),
            worst: Default::default(),
        }
    }

    fn tick(&mut self, now: Instant) {
        if let Some(l) = self.last.replace(now) {
            self.gap = self.gap.max(now.saturating_duration_since(l));
            self.worst = self.worst.max(self.gap);
        }
        self.ticks += 1;
    }

    /// Отрезок кончился: строка журнала, если бой шёл рывками; без тактов (бой ждёт экрана корабля) — ничего.
    fn frame(&mut self, now: Instant) -> Option<String> {
        self.frames += 1;
        let span = now.saturating_duration_since(self.since);
        if span < PACE_SPAN {
            return None;
        }
        let per = |n: u32| f64::from(n) / span.as_secs_f64();
        let (fps, tps, gap) = (per(self.frames), per(self.ticks), self.gap);
        let slow = self.ticks > 0 && (fps < 25.0 || tps < 45.0 || gap > PACE_GAP);
        (self.since, self.frames, self.ticks) = (now, 0, 0);
        self.gap = Default::default();
        slow.then(|| {
            let gap = gap.as_millis();
            format!("темп боя: кадров {fps:.0}, тактов {tps:.0} в секунду, без такта до {gap} мс")
        })
    }
}

/// Победа в бою партии: кто заканчивает бой и что досталось.
struct Won {
    leader: PlayerId,
    /// Подпись панели, если выводит другой игрок.
    text: Option<String>,
    rewards: Vec<String>,
}

/// Отъезд камеры к карте перелёта: объекты стоят, кроме корабля игрока, все убраны, он гаснет.
#[derive(Clone, Copy)]
struct Depart {
    /// Расстояние камеры и прошлый шаг.
    dist: f64,
    step: f64,
    /// Враги были живы — игра принимает их удаление за победу: видна её панель.
    panel: bool,
}

impl Depart {
    fn new(radius: f64, panel: bool) -> Self {
        Self {
            dist: radius + NEAR,
            step: 10.0,
            panel,
        }
    }

    /// Такт отъезда; `true` — дошли. Шаг стремится к 1 000, но растёт не больше чем на 20 за такт.
    fn tick(&mut self, radius: f64) -> bool {
        self.step = (self.step + 20.0).min(1_000.0);
        self.dist = (self.dist + self.step).min(radius + FAR);
        self.dist >= radius + FAR
    }
}

/// Слои панели `SE`: глубина, больше — раньше.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Layer {
    Tail,
    Ship,
    Barrier,
    /// Бонусы и кучи минералов.
    Item,
    /// Снаряды, их взрывы и следы, вспышки попаданий.
    Shot,
    /// Взрывы кораблей и барьеров.
    Blast,
}

impl Layer {
    /// Глубина перед горизонтом или за ним; `None` — там не рисуется. Взрыв бывает только перед горизонтом ([`Sides`]), и
    /// слой у него один.
    fn depth(self, front: bool) -> Option<u8> {
        Some(match (self, front) {
            (Layer::Tail, false) => 31,
            (Layer::Ship, false) => 30,
            (Layer::Shot, false) => 29,
            (Layer::Barrier, true) => 22,
            (Layer::Tail | Layer::Item, true) => 21,
            (Layer::Ship, true) => 20,
            (Layer::Shot, true) => 19,
            (Layer::Blast, _) => 18,
            (Layer::Barrier | Layer::Item, false) => return None,
        })
    }
}

/// Что рисовать в слое.
enum Thing {
    /// Картинка; `true` — один показ, без повтора.
    Sprite(Sprite, bool),
    Tail,
    Ships(bool),
    Heaps,
}

/// Стороны горизонта у вспышек попаданий и взрывов кораблей: выбираются один раз, при появлении. Один игрок —
/// их выбрал расчёт. В бою нескольких игроков расчёт считает «перед горизонтом» всё — решает своя камера, когда картинка
/// показана впервые.
#[derive(Default)]
struct Sides(std::collections::HashMap<(String, i64, [u64; 2]), bool>);

impl Sides {
    /// Эффекты кадра со слоем и стороной; `clock` — такт картинок боя. Взрыва корабля за горизонтом нет. У
    /// следов сторона — нынешняя.
    fn effects(&mut self, all: &[Sprite], clock: u32, multi: bool) -> Vec<(Layer, Sprite)> {
        let old = std::mem::take(&mut self.0);
        let mut out = Vec::new();
        for s in all {
            let hit = s.image.starts_with("Bm.AB.hit");
            let blast = s.image.starts_with("Bm.Weapon.");
            let front = if multi && (hit || blast) {
                // Вспышка едет за кораблём, её примета — сдвиг; взрыв стоит на месте.
                let mark = if hit {
                    [s.shift.0, s.shift.1]
                } else {
                    [s.pos.lon, s.pos.polar]
                };
                let born = i64::from(clock) - i64::from(s.frame);
                let key = (s.image.clone(), born, mark.map(f64::to_bits));
                let front = old.get(&key).copied().unwrap_or(s.front);
                self.0.insert(key, front);
                front
            } else if hit {
                !s.image.ends_with("_s")
            } else {
                blast || s.front
            };
            if front || !blast {
                let layer = if blast { Layer::Blast } else { Layer::Shot };
                out.push((layer, Sprite { front, ..s.clone() }));
            }
        }
        out
    }
}

/// Что спрашивает окно над боем.
#[derive(Clone, Copy, PartialEq)]
enum Ask {
    /// Выйти из боя.
    Battle,
    /// Бросить партию (`FormGameMenu.QExit`).
    Party,
    /// Ничего: сообщение с одной кнопкой.
    Note,
}

/// Что открывается: бой как из меню, образец без логики или бой партии.
#[derive(Clone, Copy)]
enum Kind<'a> {
    Menu,
    Demo,
    Net(&'a ArcadeStart, PlayerId),
    /// Бой арены.
    Arena(&'a ArenaStart),
}

/// Фон боя из меню: `2bg<1…3>` случайно, генератор экрана с зерном `seed`.
fn menu_bg(seed: u32) -> u32 {
    mv_core::Rng::new(seed).range(1, 3) as u32
}

/// На обеих раскладках фон аркады центрирован и занимает ширину поля.
fn bg_half(width: f32, w: u32, h: u32) -> [f32; 2] {
    [width * 0.5, width * 0.5 * h as f32 / w.max(1) as f32]
}

/// Номер фона по ключу `Bm.FormAB2.2bg<n>`; не разобрался — 1.
fn bg_number(key: &str) -> u32 {
    key.rsplit_once("2bg")
        .and_then(|(_, n)| n.parse().ok())
        .unwrap_or(1)
}

/// Самый долгий кадр (и самая долгая обработка тактов), мс, который ещё засчитывается часам боя.
const LAG_MS: u64 = 200;

/// Часы местного боя: такт 20 мс с догоном. За проход засчитывается время кадра, но не больше [`LAG_MS`], и
/// время обработки тактов прошлого прохода, а если оно больше [`LAG_MS`] — ничего из него.
#[derive(Default)]
struct TickClock {
    /// Конец обработки прошлого прохода; `None` — первый кадр, он не засчитывается.
    last: Option<u64>,
    work: u64,
    /// Накоплено с последнего такта, мс.
    left: u64,
}

impl TickClock {
    /// Сколько тактов исполнить в проходе, начатом в `now`.
    fn begin(&mut self, now: u64) -> u64 {
        let frame = self.last.map_or(0, |at| now.saturating_sub(at));
        let work = std::mem::take(&mut self.work);
        self.left += frame.min(LAG_MS) + if work > LAG_MS { 0 } else { work };
        let n = self.left / TICK_MS;
        self.left %= TICK_MS;
        n
    }

    /// Такты прохода, начатого в `from`, обработаны к `now`. Итог — срок следующего такта.
    fn end(&mut self, from: u64, now: u64) -> u64 {
        self.work = now.saturating_sub(from);
        self.last = Some(now);
        now + TICK_MS - self.left.min(TICK_MS)
    }

    /// Открыто окно вопроса: бой стоит, время не засчитывается.
    fn skip(&mut self, now: u64) -> u64 {
        self.work = 0;
        self.last = Some(now);
        now + TICK_MS
    }
}

/// Таймеры картинок не управляют удалением объектов из боя.
/// Одинаковые картинки с одинаковым начальным тактом идут синхронно.
struct PictureTimer {
    index: usize,
    due: u64,
    seen: bool,
}

impl PictureTimer {
    fn frame(
        &mut self,
        sh: &crate::assets::Sheet,
        now: u64,
        once: bool,
        delay: u64,
    ) -> Option<u32> {
        self.seen = true;
        let n = if sh.seq.is_empty() {
            sh.n.max(1) as usize
        } else {
            sh.seq.len()
        };
        if self.index >= n {
            return None;
        }
        // Догон — как у тактов боя, иначе картинка отстаёт от своего объекта.
        if now.saturating_sub(self.due) > LAG_MS {
            self.due = now;
        }
        while now >= self.due {
            self.index += 1;
            if self.index == n {
                if once {
                    return None;
                }
                self.index = 0;
            }
            self.due += sh
                .seq
                .get(self.index)
                .map_or(delay, |p| u64::from(p.1.max(1)));
        }
        Some(sh.seq.get(self.index).map_or(self.index as u32, |p| p.0))
    }

    fn start(sh: &crate::assets::Sheet, now: u64, age: u64, once: bool, delay: u64) -> Self {
        let period = sh.period(delay);
        let mut offset = if once { age } else { age % period };
        let mut index = 0;
        let n = if sh.seq.is_empty() {
            sh.n.max(1) as usize
        } else {
            sh.seq.len()
        };
        while index < n {
            let dt = sh.seq.get(index).map_or(delay, |p| u64::from(p.1.max(1)));
            if offset < dt {
                return Self {
                    index,
                    due: now + (dt - offset),
                    seen: true,
                };
            }
            offset -= dt;
            index += 1;
        }
        Self {
            index,
            due: now,
            seen: true,
        }
    }
}

pub struct ArcadeView {
    pub res: Res,
    /// Звук: музыка боя (держится, пока жив вид) и звуки такта.
    audio: crate::audio::Audio,
    /// Звуки тактов с прошлого кадра.
    sounds: Vec<SoundEvent>,
    /// Счётчик кадров `ShowFPS`.
    fps: crate::screens::space_hud::Fps,
    form: Form,
    map: Map,
    opt: Option<Opt>,
    colors: Colors,
    src: Source,
    pub view: AbView,
    cam: Camera,
    bg_img: Option<mv_media::Rgba>,
    bg: Option<(TexId, Inst)>,
    ship_art: arcade::ShipArt,
    ship_anims: arcade::ShipAnims,
    /// След двигателя своего корабля и сторона горизонта, на которой он начат.
    trail: crate::game::tails::TickTrail,
    trail_front: bool,
    rng: mv_arcade::rng::SysRng,
    /// Эффект здоровья делает корабли полупрозрачными — следа в бою нет. Ставит игра.
    pub pale_ships: bool,
    start: Instant,
    clock: TickClock,
    next_local_ms: u64,
    pictures: std::collections::HashMap<(String, i64, bool), PictureTimer>,
    sides: Sides,
    tick: u32,
    /// Наезд камеры идёт (вид 3); `false` — вид боя.
    approach: bool,
    /// Прошлый шаг наезда образца (начальный — 500).
    step: f64,
    /// Такт не идёт (показ без окна: первый такт вида боя).
    pub freeze: bool,
    /// Поверх боя открыто окно отчёта об ошибке: свой бой стоит, как под вопросом; бой арены идёт дальше.
    pub hold: bool,
    /// Отъезд камеры к карте перелёта после боя.
    depart: Option<Depart>,
    /// Наезд кончился: курсор — один раз в правый нижний угол окна. Забирает окно.
    corner: bool,
    msg: Option<MsgBox>,
    /// О чём окно `msg`.
    ask: Ask,
    pub cover: bool,
    /// Игрок бросил партию — забирает игра.
    leave_party: bool,
    /// Почему из партии сейчас не выйти: `Esc` до победы показывает это вместо вопроса. Ставит игра.
    pub stay: Option<&'static str>,
    /// Куча под курсором: строится один раз, при наведении.
    pickup_hover: Option<pickup::Hover>,
    /// Заполненная карточка кучи под мышью: место кучи и окно карточки.
    pickup_card: Option<(usize, &'static str)>,
    quit: bool,
    /// Бой партии по сети; `None` — бой из меню или образец.
    net: Option<Net>,
    /// Участник просит экран корабля — забирает игра.
    ship_req: bool,
    /// Бой арены по сети; `None` — другой бой.
    arena: Option<Box<arena::ArenaNet>>,
}

/// Файлы арены по ключу `ABMap.map_<n>` или по пути `.map`: карта и видимость (ключ с `_`).
fn map_files(res: &Res, map: &str) -> (String, Option<String>) {
    if map.to_ascii_lowercase().ends_with(".map") {
        return (
            map.to_string(),
            Some(format!("{}.opt", &map[..map.len() - 4])),
        );
    }
    let file = res.path(map).unwrap_or_else(|| map.to_string());
    (file, res.path(&format!("{map}_")))
}

/// Бой «как из меню» без логики: игрок — в первой зоне вида 1 (нет — первой), три противника — в первых
/// трёх зонах вида 0, курс 0. Орудия игрока и прочность врагов — образец, чтобы видеть все состояния панели.
pub fn demo(map: &Map) -> anyhow::Result<AbView> {
    let start = map
        .zones
        .iter()
        .find(|z| z.kind == 1)
        .or_else(|| map.zones.first())
        .context("в карте нет зон")?;
    let at = |z: &mv_arcade::map::Zone| Pos {
        lon: f64::from(z.lon),
        polar: f64::from(z.polar),
        course: 0.0,
    };
    let ship = |id: u32, graph: &str, pos: Pos, hp: f64, max: f64| Ship {
        id,
        graph: graph.to_string(),
        pos,
        hp,
        max,
        diameter: 64.0,
        fade: 255.0,
        hidden: false,
    };
    let enemies = map
        .zones
        .iter()
        .filter(|z| z.kind == 0)
        .take(3)
        .zip([500.0, 250.0, 400.0])
        .enumerate()
        .map(|(i, (z, hp))| Some(ship(i as u32 + 1, &format!("Ship.X.{i}"), at(z), hp, 500.0)))
        .collect();
    let gun = |kind: u32, second: bool, energy: f64| {
        Some(Weapon {
            kind,
            second,
            energy,
            cap: 100.0,
            price: 20.0,
        })
    };
    Ok(AbView {
        tick: 1,
        weapons: [
            gun(53, false, 100.0),
            gun(57, false, 60.0),
            gun(61, false, 10.0),
            gun(64, true, 100.0),
            gun(66, true, 30.0),
        ],
        current: [Some(0), Some(3)],
        auto: false,
        hull: None,
        player: ship(0, "Ship.People.Ranger", at(start), 1000.0, 1000.0),
        enemies,
        allies: vec![],
        outcome: None,
        rewards: vec![],
        exit_text: None,
        bonuses: vec![],
        loot: vec![],
    })
}

/// Корабль боя → корабль экрана.
fn ship_of(s: &mv_arcade::state::ShipView) -> Ship {
    Ship {
        id: s.id,
        graph: s.image.clone(),
        pos: s.pos,
        hp: f64::from(s.hp),
        max: f64::from(s.hp_max),
        diameter: s.diameter,
        fade: f64::from(s.opacity),
        hidden: s.invisible,
    }
}

/// Состояние боя → состояние экрана: гнёзда, корабли, враги по начальному списку, итог с такта панели.
pub fn ab_view(st: &ViewState) -> AbView {
    ab_view_with(st, None)
}

/// Как [`ab_view`]; `me` — свой корабль боя нескольких игроков: он — «игрок» экрана (погиб — пустое место
/// без картинки), прочие корабли, не враги, — союзники.
pub fn ab_view_with(st: &ViewState, me: Option<u32>) -> AbView {
    let player = st
        .ships
        .iter()
        .find(|s| me.map_or(s.player, |id| s.id == id))
        .map(ship_of)
        .unwrap_or_else(|| Ship {
            id: 0,
            graph: "Ship.People.Ranger".into(),
            pos: st.obs,
            hp: 0.0,
            max: 1.0,
            diameter: 64.0,
            fade: 0.0,
            hidden: true,
        });
    let outcome = st
        .outcome
        .filter(|o| st.tick >= o.panel_tick)
        .map(|o| if o.win { Outcome::Win } else { Outcome::Lose });
    let mut v = AbView {
        tick: st.tick,
        weapons: Default::default(),
        hull: None,
        current: [None; 2],
        auto: false,
        player,
        enemies: st.enemies.iter().map(|e| e.as_ref().map(ship_of)).collect(),
        allies: me.map_or_else(Vec::new, |id| {
            st.ships
                .iter()
                .filter(|s| s.id != id && !st.enemies.iter().flatten().any(|e| e.id == s.id))
                .map(ship_of)
                .collect()
        }),
        outcome,
        rewards: vec![],
        exit_text: None,
        bonuses: vec![],
        loot: vec![],
    };
    if let Some(p) = &st.player {
        v.arm(&p.slots, p.current);
        v.auto = p.autopilot;
        v.bonuses = arcade::bonus_column(&p.items);
    }
    v
}

/// Ключ звука боя по `Main.dat`: выстрел — `Data.ABSound.WeaponFirst.<вид>`, попадание —
/// `Data.ABSound.Hit`, взрыв корабля — `n`-й из `Data.ABSound.Explosion`, барьера — `Sound.ab_Expl<n>`, бонус —
/// `Data.ABSound.Item.<вид>`.
pub fn sound_key(main: &mv_data::cfg::BlockPar, s: Sound) -> Option<String> {
    let at = |block: &str, i: usize| {
        main.block(block)?
            .items
            .get(i)?
            .value
            .as_param()
            .map(|v| v.trim().to_string())
    };
    let named = |block: &str, k: u8| {
        let k = k.to_string();
        main.block(block)?
            .items
            .iter()
            .find(|it| it.name.trim() == k)?
            .value
            .as_param()
            .map(|v| v.trim().to_string())
    };
    match s {
        Sound::Shot(k) => named("Data.ABSound.WeaponFirst", k),
        Sound::Hit => at("Data.ABSound.Hit", 0),
        Sound::Explosion(n) => at("Data.ABSound.Explosion", usize::from(n)),
        Sound::BarrierExplosion(n) => Some(format!("Sound.ab_Expl{n}")),
        Sound::Item(k) => named("Data.ABSound.Item", k),
    }
}

fn binding(code: &str, scheme: u8) -> &str {
    match (scheme, code) {
        (1, "KeyZ") | (2, "KeyJ") => "ControlLeft",
        (1, "KeyX") | (2, "KeyK") => "Space",
        (1 | 2, "ControlLeft" | "ControlRight" | "ShiftLeft" | "ShiftRight" | "Space") => "",
        _ => code,
    }
}
pub fn fire_hint() -> &'static str {
    match crate::screens::settings::live().arcade_fire {
        1 => "Z и X",
        2 => "J и K",
        _ => "Ctrl и Пробел",
    }
}

/// Буквы полёта действуют только без `Shift` и `Ctrl`, стрелки — всегда.
fn flag<'a>(i: &'a mut Input, code: &str, shift: bool, ctrl: bool) -> Option<&'a mut bool> {
    if matches!(code, "KeyR" | "KeyF" | "KeyD" | "KeyG") && (shift || ctrl) {
        return None;
    }
    Some(match code {
        "AltLeft" | "AltRight" => &mut i.take_near,
        "ArrowUp" | "KeyR" => &mut i.forward,
        "ArrowDown" | "KeyF" => &mut i.back,
        "ArrowLeft" | "KeyD" => &mut i.left,
        "ArrowRight" | "KeyG" => &mut i.right,
        "ControlLeft" | "ControlRight" => &mut i.fire1,
        "Space" | "ShiftLeft" | "ShiftRight" => &mut i.fire2,
        _ => return None,
    })
}

/// Шаг наезда камеры: `(новое D, шаг, дошли)`. Шаг — `max(10, (D − цель) / 20)`, от прошлого — не больше +50
/// и не меньше −10; дошли — `D` := цель.
pub fn approach_next(d: f64, prev: f64, goal: f64) -> (f64, f64, bool) {
    let want = ((d - goal) / 20.0).max(10.0);
    let step = want.min(prev + 50.0).max(prev - 10.0);
    let d = d - step;
    if d <= goal {
        (goal, step, true)
    } else {
        (d, step, false)
    }
}

fn scanner_active(arts: &[mv_proto::ItemInfo]) -> bool {
    arts.iter()
        .any(|a| a.kind == 15 && a.installed && !a.broken)
}

impl ArcadeView {
    /// Бой на арене `map` (ключ или путь `.map`) под экран `size`. `live` — живой бой с наездом камеры; иначе образец
    /// в виде боя (показ без окна).
    pub fn open(
        dir: &Path,
        lang: &str,
        map: &str,
        size: (i32, i32),
        live: bool,
        audio: crate::audio::Audio,
    ) -> anyhow::Result<Self> {
        let kind = if live { Kind::Menu } else { Kind::Demo };
        Self::open_with(dir, lang, map, size, kind, audio)
    }

    /// Бой партии по описанию сервера (`ArcadeStart`): арена — файл `map_file`, фон — `bg`; `me` — свой игрок
    /// (участник шлёт ввод, прочие смотрят).
    pub fn open_net(
        dir: &Path,
        lang: &str,
        start: &ArcadeStart,
        me: PlayerId,
        size: (i32, i32),
        audio: crate::audio::Audio,
    ) -> anyhow::Result<Self> {
        let mut v = Self::open_with(
            dir,
            lang,
            &start.map_file,
            size,
            Kind::Net(start, me),
            audio,
        )?;
        // Экран корабля — только в партии и у участника.
        if start.participants.contains(&me) {
            v.form.set_active("ButShip", true);
        }
        Ok(v)
    }

    /// Значки врагов в партии видны с надетым исправным артефактом-сканером.
    pub fn set_scanner(&mut self, arts: &[mv_proto::ItemInfo]) {
        if let Some(net) = &mut self.net {
            net.scanner = scanner_active(arts);
        }
    }

    /// Свой корпус — для панели оружия: значки, пустые и сломанные гнёзда. Смотрящему чужой бой он ни к чему.
    pub fn set_hull(&mut self, me: &mv_proto::MeView) {
        if let Some(net) = &mut self.net
            && net.start.participants.contains(&net.me)
        {
            net.hull = Some(arcade::HullGuns::new(me));
        }
    }

    /// Участник просил экран корабля (`S`, `ButShip`), бой ещё идёт (не режим выхода, итога нет) — один раз.
    pub fn take_ship_req(&mut self) -> bool {
        let ok = self
            .net
            .as_ref()
            .is_some_and(|n| n.start.participants.contains(&n.me) && n.end.is_none())
            && self.view.outcome != Some(Outcome::Lose)
            && self.view.player.hp > 0.;
        std::mem::take(&mut self.ship_req) && ok
    }

    fn open_with(
        dir: &Path,
        lang: &str,
        map: &str,
        size: (i32, i32),
        kind: Kind,
        audio: crate::audio::Audio,
    ) -> anyhow::Result<Self> {
        let live = !matches!(kind, Kind::Demo);
        let res = Res::open(dir, lang).context("ресурсы формы")?;
        if live {
            if crate::screens::settings::live().music_arcade {
                audio.menu(crate::screens::main_menu::music_of(
                    &res.cfg.main,
                    "ArcadeBattle",
                ));
                audio.mood(crate::audio::Mood::Menu);
            } else {
                audio.mood(crate::audio::Mood::Silent);
            }
        }
        let vfs = mv_data::Vfs::open_game(dir, lang)?;
        let (file, opt_file) = map_files(&res, map);
        let m = Map::parse(&vfs.read(&file).with_context(|| file.clone())?)?;
        let opt = opt_file
            .and_then(|p| vfs.read(&p).ok())
            .map(|b| Opt::parse(&b))
            .transpose()
            .map_err(anyhow::Error::msg)?;
        let mut colors = Colors::parse(&m.colors)
            .map_err(|at| anyhow::anyhow!("цвета карты: разбор сломался на {at}"))?;
        if let Kind::Net(start, _) = kind {
            colors.start_with_exits(start.exit_kinds);
        } else {
            colors.start_battle();
        }
        colors.tick();
        let r = f64::from(m.radius);
        let width = f64::from(size.0);
        let (src, view, cam) = if live {
            let b = match kind {
                // Бой партии — ровно как у сервера: иначе хэши разойдутся.
                Kind::Net(s, _) => mv_server::arcade::build(m.clone(), s),
                // Бой арены — ровно как у сервера арены.
                Kind::Arena(s) => mv_server::arena::build(m.clone(), s),
                _ => {
                    let seed = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(1, |d| d.subsec_nanos() | 1);
                    let mut b = Battle::menu(m.clone(), seed);
                    let settings = crate::screens::settings::live();
                    b.autopilot_after_s = settings.autopilot_after_s;
                    b.autopilot_disabled = settings.autopilot_disabled;
                    b
                }
            };
            let ship = match kind {
                Kind::Net(start, me) => party_ship(&b, start, me),
                _ => None,
            };
            let st = if let Some(id) = ship {
                let obs = b.obj(id).map_or(b.obs, |o| Pos {
                    course: 0.,
                    ..o.pos
                });
                b.view_for(id, obs)
            } else {
                b.view()
            };
            let view = if ship.is_some() {
                ab_view_with(&st, ship)
            } else {
                ab_view(&st)
            };
            let cam = Camera {
                at: st.obs,
                dist: st.cam,
                radius: r,
                width,
            };
            let src = Source::Live {
                battle: Box::new(b),
                held: Input::default(),
                once: Input::default(),
                state: Box::new(st),
            };
            (src, view, cam)
        } else {
            let view = demo(&m)?;
            let cam = Camera::battle(view.player.pos, r, width);
            (Source::Demo, view, cam)
        };
        let form = arcade::open(&res, size).context("нет экрана ML.AB")?;
        println!(
            "аркада: {file}, R {}, треугольников {}, блоков цвета {}, видимость {}, {}",
            m.radius,
            m.tris.len(),
            colors.len(),
            if opt.is_some() { ".opt" } else { "нет" },
            match kind {
                Kind::Menu => "бой как из меню: трое противников".to_string(),
                Kind::Demo => "образец".to_string(),
                Kind::Arena(s) => format!(
                    "бой арены №{}: {:?}, игроков {}, противников {}",
                    s.battle,
                    s.mode,
                    s.players.len(),
                    s.foes
                ),
                Kind::Net(s, me) => format!(
                    "бой партии №{}: владелец {}, {}, противников {}",
                    s.battle,
                    s.owner,
                    if s.participants.contains(&me) {
                        "участник"
                    } else {
                        "смотрю"
                    },
                    s.foes.len()
                ),
            }
        );
        let bg = match kind {
            Kind::Net(s, _) => bg_number(&s.bg),
            Kind::Arena(s) => s.bg.clamp(1, 3),
            Kind::Menu => menu_bg(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(1, |d| d.subsec_nanos()),
            ),
            Kind::Demo => 1,
        };
        let net = match kind {
            Kind::Net(s, me) => Some(Net {
                scanner: false,
                hull: None,
                loot: Vec::new(),
                asked: false,
                start: s.clone(),
                me,
                step: 0,
                log: Vec::new(),
                drops: Vec::new(),
                ship: match &src {
                    Source::Live { battle, .. } => party_ship(battle, s, me),
                    _ => None,
                },
                obs: cam.at,
                size: (f64::from(size.0), f64::from(size.1)),
                talk: None,
                talk_left: CAM_TICKS,
                sent: ArcadeInput::default(),
                sent_tick: None,
                out: Vec::new(),
                hash_ok: 0,
                rebuilds: 0,
                diverged: 0,
                pace: Pace::new(),
                end: None,
                hold_ms: 0,
                after: 0,
                won: None,
            }),
            _ => None,
        };
        let bg_img = res
            .path(&format!("Bm.FormAB2.2bg{bg}"))
            .and_then(|p| crate::arena::background(&vfs, &p, size));
        Ok(Self {
            ship_art: [(
                view.player.graph.clone(),
                crate::assets::GfxDb::ship_in(&res.cfg, &view.player.graph),
            )]
            .into(),
            ship_anims: Default::default(),
            trail: Default::default(),
            trail_front: true,
            rng: mv_arcade::rng::SysRng(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(1, |d| d.subsec_nanos()),
            ),
            pale_ships: false,
            res,
            audio,
            sounds: Vec::new(),
            fps: Default::default(),
            form,
            map: m,
            opt,
            colors,
            src,
            view,
            approach: cam.dist > r + NEAR + 1e-6,
            cam,
            bg_img,
            bg: None,
            start: Instant::now(),
            clock: TickClock::default(),
            next_local_ms: TICK_MS,
            pictures: Default::default(),
            tick: 1,
            step: 500.0,
            freeze: false,
            hold: false,
            depart: None,
            corner: false,
            msg: None,
            ask: Ask::Battle,
            cover: false,
            sides: Sides::default(),
            leave_party: false,
            stay: None,
            pickup_hover: None,
            pickup_card: None,
            quit: false,
            net,
            ship_req: false,
            arena: None,
        })
    }

    /// Местный бой — по своим часам. У сетевого боя такт ведёт сервер.
    fn advance(&mut self) {
        let approach = self.approach;
        self.step_view();
        self.corner |= approach && !self.approach;
    }

    fn step_view(&mut self) {
        if self.freeze {
            return;
        }
        if self.depart.is_some() {
            self.depart_step();
            return;
        }
        if self.arena.is_some() {
            self.arena_advance();
            return;
        }
        if self.net.is_some() {
            // Пока весть о вопросе шла к серверу, начался вид 4: поверх вопроса встало бы окно разговора.
            if self.msg.is_some() && self.keller_view() {
                self.msg = None;
            }
            self.net_input();
            self.talk_camera();
            self.after_end();
        } else if self.msg.is_some() || self.hold {
            self.next_local_ms = self.clock.skip(self.now_ms());
        } else {
            let from = self.now_ms();
            for _ in 0..self.clock.begin(from) {
                match &mut self.src {
                    Source::Live {
                        battle,
                        held,
                        once,
                        state,
                    } => {
                        let input = Input {
                            select: once.select.take(),
                            swap_group: once.swap_group.take(),
                            autopilot: std::mem::take(&mut once.autopilot),
                            pause: std::mem::take(&mut once.pause),
                            ..*held
                        };
                        let t0 = battle.tick;
                        battle.tick(&input);
                        if battle.tick != t0 {
                            self.colors.tick();
                        }
                        **state = battle.view();
                        self.sounds.extend(state.sounds.iter().copied());
                    }
                    Source::Demo => {
                        self.tick += 1;
                        self.colors.tick();
                        if self.approach {
                            let goal = self.cam.radius + NEAR;
                            let (d, s, done) = approach_next(self.cam.dist, self.step, goal);
                            self.cam.dist = d;
                            self.step = s;
                            self.approach = !done;
                        }
                        self.view.tick = self.tick;
                    }
                }
            }
            self.next_local_ms = self.clock.end(from, self.now_ms());
        }
        if let Source::Live { state, battle, .. } = &self.src {
            self.view = ab_view_with(state, self.net.as_ref().and_then(|n| n.ship));
            self.view.hull = self.net.as_ref().and_then(|n| n.hull.clone());
            if let Some(n) = self.net.as_ref().filter(|n| !n.loot.is_empty()) {
                let icon = |e: &mv_arcade::state::ShipView| {
                    let foe = battle.foe_ids.iter().position(|&id| id == e.id)?;
                    n.loot.get(foe)?.clone()
                };
                let foes = state.enemies.iter();
                self.view.loot = foes.map(|e| e.as_ref().and_then(icon)).collect();
            }
            // Панели поражения в партии нет; своё правило — «все против всех»: проигравшему она говорит,
            // чем кончилось.
            let versus = self.net.as_ref().is_some_and(|n| n.start.versus);
            if let Some((e, _)) = self.net.as_ref().and_then(|n| n.end.as_ref())
                && !e.exit
                && (versus || e.win && e.alive)
            {
                self.view.outcome = Some(if e.win && e.alive {
                    Outcome::Win
                } else {
                    Outcome::Lose
                });
            }
            if self.net.is_some() && !versus && self.view.outcome == Some(Outcome::Lose) {
                self.view.outcome = None;
            }
            if let Some(w) = self.net.as_ref().and_then(|n| n.won.as_ref()) {
                self.view.rewards.clone_from(&w.rewards);
                self.view.exit_text.clone_from(&w.text);
                // Команда победила без него: корабль погиб, и после боя будет экран гибели.
                let n = self.net.as_ref();
                if n.is_some_and(|n| n.start.participants.contains(&n.me))
                    && self.view.player.hp <= 0.0
                    && let Some(t) = &mut self.view.exit_text
                {
                    *t = format!("Ваш корабль погиб. {t}");
                }
            }
            self.cam.at = state.obs;
            self.cam.dist = state.cam;
            self.approach = state.view == 3;
            // Поражение: через 500 тактов после панели — к экрану арен.
            if self.net.is_none()
                && let Some(o) = state.outcome
                && !o.win
                && state.tick >= o.panel_tick + LOSE_RETURN
            {
                self.quit = true;
            }
        }
        if let Some(n) = self.net.as_ref()
            && let Some((_, at)) = &n.end
            && self.msg.is_none()
            && at.elapsed().as_millis() >= n.hold_ms
        {
            self.quit = true;
        }
    }

    /// Свой ввод в бою партии: зажатые клавиши сменились или есть разовая команда — ввод к следующему такту (не раньше
    /// прошлого отправленного + 1). Не участник и после итога — ничего не шлёт.
    fn net_input(&mut self) {
        let (Some(net), Source::Live { held, once, .. }) = (self.net.as_mut(), &mut self.src)
        else {
            return;
        };
        let i = ArcadeInput {
            take_near: held.take_near,
            take: once.take.take(),
            forward: held.forward,
            back: held.back,
            left: held.left,
            right: held.right,
            fire1: held.fire1,
            fire2: held.fire2,
            select: once.select.take(),
            swap_group: once.swap_group.take(),
            autopilot: std::mem::take(&mut once.autopilot),
            pause: std::mem::take(&mut once.pause),
            keller: None,
            rearm: None,
            quit: false,
            cheat: None,
        };
        if !net.start.participants.contains(&net.me) || net.end.is_some() {
            return;
        }
        let keys = ArcadeInput {
            take: None,
            select: None,
            swap_group: None,
            autopilot: false,
            pause: false,
            ..i
        };
        if i == keys && keys == net.sent {
            return;
        }
        let t = input_tick(net.step, net.sent_tick);
        net.out.push((t, i));
        net.sent = keys;
        net.sent_tick = Some(t);
    }

    /// Участник `player` выбросил предмет на экране корабля: ложится на арену перед тактом `tick`.
    pub fn net_drop(&mut self, tick: u32, player: PlayerId, item: mv_proto::SpaceItemInfo) {
        let (Some(net), Source::Live { battle, .. }) = (self.net.as_mut(), &mut self.src) else {
            return;
        };
        let slot = net.start.participants.iter().position(|&id| id == player);
        let slot = slot.unwrap_or(usize::MAX);
        throw_out(battle, slot, &item);
        net.drops.push((tick, slot, item));
    }

    pub fn net_tick(&mut self, tick: u32, inputs: &[(PlayerId, ArcadeInput)], hash: Option<u64>) {
        let (Some(net), Source::Live { battle, state, .. }) = (self.net.as_mut(), &mut self.src)
        else {
            return;
        };
        if tick < net.step {
            return;
        }
        net.pace.tick(Instant::now());
        let i = mv_server::arcade::inputs_of(&net.start, inputs);
        let t0 = battle.tick;
        battle.tick_all(&i);
        if battle.tick != t0 {
            self.colors.tick();
        }
        net.log.push(i);
        net.step = tick + 1;
        if let Some(h) = hash {
            if battle.hash() == h {
                net.hash_ok += 1;
            } else {
                let mut b = mv_server::arcade::build(self.map.clone(), &net.start);
                let mut drops = net.drops.iter().peekable();
                for (k, i) in net.log.iter().enumerate() {
                    while let Some((_, slot, it)) = drops.next_if(|d| d.0 as usize <= k) {
                        throw_out(&mut b, *slot, it);
                    }
                    b.tick_all(i);
                }
                net.rebuilds += 1;
                if b.hash() != h {
                    net.diverged += 1;
                }
                **battle = b;
            }
        }
        // Камера едет к распавшемуся Келлеру — по своим часам, `talk_step`.
        let to_keller = battle.view == 4;
        if !to_keller {
            net.talk_left = CAM_TICKS;
        }
        **state = if let Some(me) = net.ship {
            let own = battle.obj(me).filter(|o| o.hp > 0);
            let target = own.or_else(|| {
                battle
                    .pilots
                    .iter()
                    .filter_map(|p| battle.obj(p.ship))
                    .find(|o| o.hp > 0)
            });
            if let Some(o) = target.filter(|_| !to_keller) {
                mv_arcade::battle::chase(&mut net.obs, o.pos, battle.r);
            }
            if let Some(k) = battle.pilot_of(me)
                && own.is_some()
                && !battle.pilots[k].autopilot
                && battle.view == 0
                && let Some(input) = net.log.last().and_then(|v| v.get(k))
            {
                mv_arcade::battle::turn_view(&mut net.obs, input);
            }
            battle.view_for(me, net.obs)
        } else {
            if to_keller {
                net.talk.get_or_insert(state.obs);
            } else if let Some(obs) = &mut net.talk {
                // Возврат к кораблю — обычным шагом; догнала — снова камера расчёта.
                if let Some(p) = battle.obj(battle.player).map(|o| o.pos) {
                    mv_arcade::battle::chase(obs, p, battle.r);
                }
                obs.course = battle.obs.course;
                if battle.dist(*obs, battle.obs) < 1.0 {
                    net.talk = None;
                }
            }
            battle.view_from(net.talk.unwrap_or(battle.obs))
        };
        self.sounds.extend(state.sounds.iter().copied());
    }

    /// Камера разговора с Келлером — по часам клиента.
    fn talk_camera(&mut self) {
        let now = self.now_ms();
        let rides = matches!(&self.src, Source::Live { battle, .. } if battle.view == 4)
            && self.net.as_ref().is_some_and(|n| n.talk_left > 0);
        if !rides {
            self.clock.skip(now);
            return;
        }
        for _ in 0..self.clock.begin(now) {
            self.talk_step();
        }
        self.clock.end(now, self.now_ms());
    }

    /// Такт этой камеры: едет, пока Келлер не встал в свою точку окна.
    fn talk_step(&mut self) {
        let (Some(net), Source::Live { battle, state, .. }) = (self.net.as_mut(), &mut self.src)
        else {
            return;
        };
        let Some(at) = battle.keller.as_ref().map(|k| k.center) else {
            return;
        };
        if battle.view != 4 || net.talk_left == 0 {
            return;
        }
        let obs = match net.ship {
            Some(_) => &mut net.obs,
            None => net.talk.get_or_insert(state.obs),
        };
        let left = keller_camera(obs, at, battle.cam, battle.r, net.size);
        net.talk_left = if left < CAM_NEAR {
            0
        } else {
            net.talk_left - 1
        };
        **state = match net.ship {
            Some(me) => battle.view_for(me, net.obs),
            None => battle.view_from(*obs),
        };
    }

    /// Итог сервера пришёл, а экран ещё стоит: такты боя — у себя, по часам, без вводов, чтобы взрыв доиграл.
    fn after_end(&mut self) {
        let (Some(net), Source::Live { battle, state, .. }) = (self.net.as_mut(), &mut self.src)
        else {
            return;
        };
        let Some((_, at)) = &net.end else {
            return;
        };
        let want = (at.elapsed().as_millis().min(net.hold_ms) / u128::from(TICK_MS)) as u32;
        for _ in 0..want.saturating_sub(net.after).min(10) {
            net.after += 1;
            battle.tick_all(&[]);
            self.colors.tick();
            **state = match net.ship {
                Some(me) => battle.view_for(me, net.obs),
                None => battle.view_from(battle.obs),
            };
            self.sounds.extend(state.sounds.iter().copied());
        }
    }

    /// Сколько мс держать экран после итога `e`: у погибшего — пока не пройдут 150 тактов от его гибели, панели нет;
    /// в бою «все против всех» — [`END_HOLD_MS`], под панелью.
    fn end_hold(&self) -> u128 {
        let (Some(n), Source::Live { battle, .. }) = (self.net.as_ref(), &self.src) else {
            return 0;
        };
        if n.start.versus {
            return END_HOLD_MS;
        }
        let fell = battle.outcome.filter(|o| !o.win).map(|o| o.tick);
        let mine = || {
            let me = battle.obj(n.ship.unwrap_or(battle.player))?;
            me.ship()?.died
        };
        let t = fell.or_else(mine);
        let left = t.map_or(0, |t| {
            (t + mv_arcade::battle::LOSE_PANEL_TICKS).saturating_sub(battle.tick)
        });
        u128::from(left) * u128::from(TICK_MS)
    }

    /// Итог сервера: экран закроется через [`Self::end_hold`], а после победы и при выходе через зону — сразу; в старом
    /// гипере — когда камера отъедет к карте перелёта.
    pub fn net_end(&mut self, e: ArcadeEnd) {
        let hold = self.end_hold();
        if let Some(n) = self.net.as_mut() {
            (n.hold_ms, n.after) = (hold, 0);
            if e.alive && (n.won.is_some() || e.exit) {
                if n.start.entry == 2 {
                    self.depart = Some(Depart::new(self.cam.radius, e.exit && !e.win));
                    self.clock.skip(self.start.elapsed().as_millis() as u64);
                    self.pickup_hover = None;
                } else {
                    self.quit = true;
                }
            }
            n.end = Some((e, Instant::now()));
            self.msg = None;
        }
    }

    /// Идёт отъезд камеры к карте перелёта: карта ждёт.
    pub fn departing(&self) -> bool {
        self.depart.is_some() && !self.quit
    }

    /// Такты отъезда — по своим часам: бой у сервера уже кончен.
    fn depart_step(&mut self) {
        let now = self.now_ms();
        let n = self.clock.begin(now);
        self.clock.end(now, now);
        let Some(d) = self.depart.as_mut() else {
            return;
        };
        for _ in 0..n {
            if d.tick(self.cam.radius) {
                self.quit = true;
                break;
            }
        }
        self.cam.dist = d.dist;
        self.view.outcome = d.panel.then_some(Outcome::Win);
        self.view.enemies.clear();
        self.view.allies.clear();
        self.view.loot.clear();
    }

    /// Предпросмотр награды дыры от сервера.
    pub fn net_loot(&mut self, icons: Vec<Option<String>>) {
        if let Some(n) = self.net.as_mut() {
            n.loot = icons;
        }
    }

    /// Курсор — в правый нижний угол окна: один раз, когда кончился наезд; смотрящему чужой бой — нет.
    pub fn take_corner(&mut self) -> bool {
        let mine = (self.net.as_ref()).is_none_or(|n| n.start.participants.contains(&n.me));
        std::mem::take(&mut self.corner) && mine
    }

    /// Игрок бросил партию.
    pub fn take_leave_party(&mut self) -> bool {
        std::mem::take(&mut self.leave_party)
    }

    /// Враги разбиты (протокол 181): бой идёт дальше, закончит его `leader`; `name` — его имя для остальных.
    pub fn net_won(&mut self, leader: PlayerId, name: &str, rewards: Vec<String>) {
        if let Some(n) = self.net.as_mut() {
            let text =
                (leader != n.me).then(|| format!("Закончить бой может {name} (SPACE или ESC)"));
            // Сменился тот, кто заканчивает бой: наград в таком сообщении нет, показанные остаются.
            let old = n.won.take().map(|w| w.rewards).unwrap_or_default();
            let rewards = if rewards.is_empty() { old } else { rewards };
            n.won = Some(Won {
                leader,
                text,
                rewards,
            });
        }
    }

    /// Закончить бой после победы (вопрос `FormAB.QueryExit` — «ОК»).
    pub fn net_leave(&mut self) {
        if let Some(n) = self.net.as_mut()
            && n.end.is_none()
        {
            n.out.push((
                n.step,
                ArcadeInput {
                    quit: true,
                    ..n.sent
                },
            ));
        }
    }

    pub fn take_asked(&mut self) -> Option<bool> {
        let open = self.msg.is_some() || self.cover;
        let n = self.net.as_mut()?;
        if n.asked == open || !n.start.participants.contains(&n.me) {
            return None;
        }
        n.asked = open;
        Some(open)
    }

    /// Открыт вопрос или сообщение поверх боя.
    pub fn asking(&self) -> bool {
        self.msg.is_some()
    }

    /// Вопрос о выходе с текстом `key` из `Lang.dat`.
    fn ask(&mut self, key: &str, ask: Ask) {
        let text = crate::forms::build::lang_as_is(&self.res.cfg, key);
        self.open_msg(&text, ask);
    }

    fn open_msg(&mut self, text: &str, ask: Ask) {
        let (icon, two) = match ask {
            Ask::Note => (Icon::Info, false),
            _ => (Icon::Question, true),
        };
        self.msg = MsgBox::open(&mut self.res, self.form.size, text, icon, two, true);
        self.ask = ask;
    }

    /// Сообщение поверх боя вместо выхода из партии: бой стоит, пока его не закроют.
    pub fn tell(&mut self, text: &str) {
        self.open_msg(text, Ask::Note);
    }

    /// Келлер распался, камера едет к нему или идёт разговор.
    fn keller_view(&self) -> bool {
        matches!(&self.src, Source::Live { battle, .. } if battle.view == 4)
    }

    /// Номер боя партии (`None` — бой не по сети).
    pub fn net_battle(&self) -> Option<u32> {
        self.net.as_ref().map(|n| n.start.battle)
    }

    /// Свои вводы к отправке серверу: (такт, ввод).
    pub fn net_take_out(&mut self) -> Vec<(u32, ArcadeInput)> {
        self.net
            .as_mut()
            .map(|n| std::mem::take(&mut n.out))
            .unwrap_or_default()
    }

    /// Для журнала: тактов, сверок хэша, пересборок.
    pub fn net_report(&self) -> String {
        self.net.as_ref().map_or_else(String::new, |n| {
            format!(
                "тактов {}, хэш сошёлся {}, пересборок {}, не сошёлся и после пересборки {}, без такта до {} мс",
                n.step,
                n.hash_ok,
                n.rebuilds,
                n.diverged,
                n.pace.worst.as_millis()
            )
        })
    }

    /// Кадр боя партии показан: строка журнала, если последние секунды он шёл рывками.
    pub fn net_pace(&mut self) -> Option<String> {
        self.net.as_mut()?.pace.frame(Instant::now())
    }

    /// Автоигра в бою партии: автопилот и «вперёд» с первого такта.
    pub fn net_autoplay(&mut self) {
        if let Source::Live { held, once, .. } = &mut self.src {
            once.autopilot = true;
            held.forward = true;
        }
    }

    /// Наезд кончился, картинки загружены.
    pub fn settled(&self) -> bool {
        !self.approach && self.res.settled()
    }

    pub fn quit(&self) -> bool {
        self.quit
    }

    /// В местном бою не ставим в очередь показа копию предыдущего такта:
    /// ожидание свободной текстуры при VSync может занять ещё одну развёртку.
    /// В сети такты приходят с сервера, там нужен обычный опрос.
    pub fn next_redraw(&self) -> Option<Instant> {
        if self.net.is_some() || self.arena.is_some() || self.freeze || self.msg.is_some() {
            return None;
        }
        Some(self.start + std::time::Duration::from_millis(self.next_local_ms))
    }

    pub fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    /// Картинка на шаре: ключ с `_f` / `_s` по стороне горизонта, иначе без суффикса; кадр — по часам; размер — свой. Непрозрачность полная по обе стороны: бледнее за горизонтом сам файл `_s`.
    /// Вдвое прозрачнее там только корабли, и распавшийся Келлер — как корабль: со спадом у горизонта и местом без дроби.
    fn sprite_draw(&mut self, s: &Sprite, once: bool, centre: (f32, f32), out: &mut Vec<Draw>) {
        let Some(p) = self
            .cam
            .project(to_xyz(s.pos.lon, s.pos.polar, self.cam.radius))
        else {
            return;
        };
        // Ключ: бой даёт имя без суффикса (снаряды) или уже с ним (попадание); барьеры (`Bm.ABWall…`) — без пары.
        let base = s
            .image
            .strip_suffix("_f")
            .or_else(|| s.image.strip_suffix("_s"))
            .unwrap_or(&s.image);
        // Бонус на шаре — ключ без пары `_f` / `_s`, 70 мс на кадр по кругу.
        let item = base.starts_with("Bm.ABItem.");
        let (alpha, at) = if base.starts_with("Bm.Ruins.") {
            let (_, a) = arcade::horizon_alpha(&self.cam, p.z);
            ((a / 255.0) as f32, (p.x.trunc(), p.y.trunc()))
        } else {
            (1.0, (p.x.round_ties_even(), p.y.round_ties_even()))
        };
        let key = if base.starts_with("Bm.ABWall.") || item {
            base.to_string()
        } else {
            format!("{base}{}", if s.front { "_f" } else { "_s" })
        };
        let pic = match self.res.pic(&key).cloned() {
            Some(p) => Some(p),
            None if self.res.missing.contains(&key) && key != base => self.res.pic(base).cloned(),
            None => None,
        };
        let Some(pic) = pic else { return };

        // Картинка по курсу: кадр — от экранного курса.
        let turned = s
            .rot
            .and(arcade::screen_deg(s.pos, &self.cam, self.cam.radius))
            .map(arcade::course_frame);
        let uv = match &pic.sheet {
            Some(sh) if s.fixed.is_some() => sh.uv(s.fixed.unwrap_or(0) % sh.n.max(1)),
            Some(sh) if turned.is_some() => sh.uv(turned.unwrap_or(0) % sh.n.max(1)),
            Some(sh) => {
                let clock = match &self.src {
                    Source::Live { battle, .. } => battle.clock,
                    Source::Demo => self.tick,
                };
                let born = i64::from(clock) - i64::from(s.frame);
                let now = self.now_ms();
                let delay = if item { 70 } else { 50 };
                let timer = self.pictures.entry((key, born, once)).or_insert_with(|| {
                    PictureTimer::start(sh, now, u64::from(s.frame) * TICK_MS, once, delay)
                });
                let Some(f) = timer.frame(sh, now, once, delay) else {
                    return;
                };
                sh.uv(f)
            }
            None => [0.0, 0.0, 1.0, 1.0],
        };
        let (w, h) = (pic.size.0 as f32, pic.size.1 as f32);
        out.push(Draw {
            tex: pic.tex,
            pipe: Pipe::Sprite,
            inst: Inst {
                center: [
                    centre.0 + at.0 as f32 + s.shift.0 as f32,
                    centre.1 + at.1 as f32 + s.shift.1 as f32,
                ],
                half: [w / 2.0, h / 2.0],
                rot: 0.0,
                color: [1.0, 1.0, 1.0, alpha],
                extra: [0.0; 4],
                uv,
            },
        });
    }

    /// След двигателя — только у своего корабля, пока тяга не 0, при любой его непрозрачности и по обе стороны горизонта: частица за такт из каждого сопла, живые каждый такт отходят назад на 2 или 2,3 точки.
    fn draw_tail(&mut self, centre: (f32, f32), out: &mut Vec<Draw>) {
        let Source::Live { battle, .. } = &self.src else {
            return;
        };
        let Some(Some(art)) = self.ship_art.get(&self.view.player.graph) else {
            return;
        };
        if crate::screens::settings::live().ship_tail == 0 || self.pale_ships {
            self.trail = Default::default();
            return;
        }
        // В бою арены `player` — первый игрок комнаты.
        let own = match (&self.net, &self.arena) {
            (Some(n), _) => n.ship,
            (_, Some(a)) => a.ship,
            _ => None,
        };
        // Участник один — списка пилотов нет, корабль — владельца.
        let sid = own.unwrap_or(battle.player);
        let thrust = battle.obj(sid).is_some_and(|o| o.thrust != 0.);
        let s = &self.view.player;
        let Some(o) = arcade::on_screen(s, &self.cam, centre, self.cam.radius, true) else {
            self.trail = Default::default();
            return;
        };
        let (sn, cs) = o.rot.sin_cos();
        let points = (art.tails.iter())
            .map(|p| {
                let x = (p.0 - art.sme.0) * o.size / art.size.0.max(1.);
                let y = (p.1 - art.sme.1) * o.size / art.size.1.max(1.);
                (o.at[0] + cs * x - sn * y, o.at[1] + sn * x + cs * y)
            })
            .collect();
        // Горизонт пройден — прежние частицы пропали.
        if self.trail_front != o.front {
            self.trail = Default::default();
            self.trail_front = o.front;
        }
        let at = (
            battle.clock,
            battle.tick,
            self.start.elapsed().as_millis() as u64,
        );
        let rng = &mut self.rng;
        self.trail.show(at, thrust, points, || {
            crate::game::tails::back(o.rot, 2.0 + 0.3 * rng.below(2) as f32)
        });
        if self.trail.particles.is_empty() {
            return;
        }
        let Some(pic) = self.res.pic(&art.tail_keys[0]) else {
            return;
        };
        let Some(sh) = &pic.sheet else { return };
        for &(_, frame, (x, y)) in &self.trail.particles {
            out.push(Draw {
                tex: pic.tex,
                pipe: Pipe::Sprite,
                inst: Inst {
                    center: [x.round_ties_even() + 0.5, y.round_ties_even() + 0.5],
                    half: [3.5; 2],
                    rot: 0.,
                    color: [1.; 4],
                    extra: [0.; 4],
                    uv: sh.uv(frame.min(sh.n.saturating_sub(1))),
                },
            });
        }
    }

    /// Кадр: фон, заливка, полосы прочности, стены, объекты на шаре по слоям ([`Layer`]), форма, вопрос.
    pub fn draw(&mut self, gfx: &mut Gfx) -> Vec<Draw> {
        self.res.take_loaded(gfx);
        self.advance();
        let (w, h) = gfx.size();
        let centre = (w / 2.0, h / 2.0);
        if self.bg.is_none()
            && let Some(im) = self.bg_img.take()
        {
            let t = gfx.upload(&im);
            let inst = Inst {
                center: [centre.0, centre.1],
                half: bg_half(w, im.w, im.h),
                rot: 0.0,
                color: [1.0; 4],
                extra: [0.0; 4],
                uv: [0.0, 0.0, 1.0, 1.0],
            };
            self.bg = Some((t, inst));
        }
        let r = self.cam.radius;
        let mut verts = crate::arena::mesh(
            &self.map,
            &self.colors,
            self.opt.as_ref(),
            &self.cam,
            (w, h),
        );
        // Полосы видны и в наезде, сразу полной ширины и непрозрачные.
        verts.extend(arcade::bars(&self.view, &self.cam, centre, r));
        crate::arena::walls(&self.map, &self.colors, &self.cam, centre, &mut verts);
        if let Source::Live { battle, .. } = &self.src
            && self.depart.is_none()
        {
            crate::arena::barrier_lines(&battle.walls, &self.cam, centre, &mut verts);
        }
        self.pickup_circle(centre, &mut verts);
        gfx.set_mesh(&verts);
        let mut out = Vec::new();
        if let Some((tex, inst)) = self.bg {
            out.push(Draw {
                tex,
                pipe: Pipe::Sprite,
                inst,
            });
        }
        out.push(Draw::mesh(0, verts.len() as u32));
        let mut things: Vec<(u8, Thing)> = Vec::new();
        let mut add = |layer: Layer, front: bool, t: Thing| {
            things.extend(layer.depth(front).map(|d| (d, t)));
        };
        for front in [false, true] {
            add(Layer::Ship, front, Thing::Ships(front));
        }
        let tail = self.cam_front(self.view.player.pos);
        add(Layer::Tail, tail, Thing::Tail);
        add(Layer::Item, true, Thing::Heaps);
        if let Source::Live { state, battle, .. } = &self.src
            && self.depart.is_none()
        {
            // Место барьеру даёт первый такт боя: в наезде его нет.
            let placed = state.barriers.iter().filter(|_| battle.clock > 0);
            for b in placed.filter(|b| b.hp > 0) {
                let name = self.map.zones.get(b.zone).map_or("", |z| z.name.as_str());
                let image = format!("Bm.ABWall.2.{name}");
                // Кадр «на направление» и кольцо по удалённости от центра.
                let frames = self
                    .res
                    .pic(&image)
                    .and_then(|p| p.sheet.as_ref().map(|s| s.n))
                    .unwrap_or(1);
                let at = to_xyz(b.pos.lon, b.pos.polar, self.cam.radius);
                let frame = self.cam.barrier_frame(at, frames);
                let front = self.cam_front(b.pos);
                let s = Sprite {
                    pos: b.pos,
                    image,
                    frame: 0,
                    front,
                    shift: (0.0, 0.0),
                    rot: None,
                    fixed: Some(frame),
                };
                add(Layer::Barrier, front, Thing::Sprite(s, false));
            }
            for s in &state.items {
                add(Layer::Item, s.front, Thing::Sprite(s.clone(), false));
            }
            for s in &state.shots {
                add(Layer::Shot, s.front, Thing::Sprite(s.clone(), false));
            }
            // Келлер в дыре: анимация распада или ухода, части — с заданным кадром.
            for s in &state.keller {
                add(Layer::Ship, s.front, Thing::Sprite(s.clone(), false));
            }
            let multi = battle.multi.is_some();
            for (layer, s) in self.sides.effects(&state.effects, battle.clock, multi) {
                add(layer, s.front, Thing::Sprite(s, true));
            }
        }
        // Порядок внутри слоя сохраняется.
        things.sort_by_key(|t| std::cmp::Reverse(t.0));
        for t in self.pictures.values_mut() {
            t.seen = false;
        }
        // В наезде и отъезде непрозрачность × ремап(D; R + 1 300, (R + 20 000) / 3; 1, 0).
        let k = if self.approach || self.depart.is_some() {
            remap(self.cam.dist, r + NEAR, (r + FAR) / 3.0, 1.0, 0.0) as f32
        } else {
            1.0
        };
        let now = self.now_ms();
        for (_, t) in things {
            match t {
                Thing::Sprite(s, once) => self.sprite_draw(&s, once, centre, &mut out),
                Thing::Tail => self.draw_tail(centre, &mut out),
                Thing::Ships(front) => out.extend(arcade::ship_draws(
                    &mut self.res,
                    &mut self.ship_art,
                    (&mut self.ship_anims, now),
                    &self.view,
                    &self.cam,
                    centre,
                    r,
                    k,
                    front,
                )),
                Thing::Heaps => self.pickup_draw(centre, &mut out),
            }
        }
        self.pictures.retain(|_, t| t.seen);
        self.arena_names(centre);
        arcade::fill(
            &mut self.form,
            &mut self.res,
            &mut self.ship_art,
            &self.view,
            self.net.as_ref().is_none_or(|n| n.scanner),
        );
        let now = self.now_ms();
        self.fps.tick(now);
        let on = crate::screens::settings::live().show_fps;
        self.fps.write(&mut self.form, on);
        out.extend(self.form.draw(&mut self.res, gfx, now));
        if let Some(m) = &self.msg {
            out.extend(m.form.draw(&mut self.res, gfx, now));
        }
        self.form_clicks();
        // Звуки тактов кадра.
        for e in std::mem::take(&mut self.sounds) {
            if !self.hears(e.pos) {
                continue;
            }
            if let Some(path) =
                sound_key(&self.res.cfg.main, e.sound).and_then(|k| self.res.path(&k))
            {
                self.audio.play(&path);
            }
        }
        out
    }

    /// Точка перед горизонтом камеры.
    fn cam_front(&self, p: Pos) -> bool {
        self.cam
            .project(to_xyz(p.lon, p.polar, self.cam.radius))
            .is_some_and(|q| q.z < self.cam.horizon_z(0.0))
    }

    /// Щелчки формы: кнопка гнезда — перенос между группами; `ButAuto` / `ButManual` — автопилот.
    fn form_clicks(&mut self) {
        let mut clicks = Vec::new();
        self.form.events.retain(|e| match e {
            Event::Click(n) => {
                clicks.push(n.clone());
                false
            }
            Event::Sound(_) => false,
        });
        if clicks.iter().any(|n| n == "ButShip") {
            self.ship_req = true;
        }
        let Source::Live { once, .. } = &mut self.src else {
            return;
        };
        for n in clicks {
            match n.as_str() {
                "ButAuto" | "ButManual" => once.autopilot = true,
                f => {
                    if let Some(k) = f
                        .strip_prefix('F')
                        .and_then(|d| d.parse::<u8>().ok())
                        .filter(|k| (1..=5).contains(k))
                    {
                        once.swap_group = Some(k);
                    }
                }
            }
        }
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) {
        match self.msg.as_mut() {
            Some(m) => m.mouse_move(x, y),
            None => {
                // Наведение на кучу — только при движении мыши.
                let moved = self.form.mouse != (x, y);
                self.form.mouse_move(x, y);
                if moved {
                    self.pickup_hover();
                }
            }
        }
    }

    pub fn mouse_down(&mut self) {
        if let Some(i) = self.take_click()
            && let Source::Live { once, .. } = &mut self.src
        {
            once.take = Some(i);
            return;
        }
        match self.msg.as_mut() {
            Some(m) => m.mouse_down(),
            None => self.form.mouse_down(),
        }
    }

    pub fn mouse_up(&mut self) {
        if let Some(m) = self.msg.as_mut() {
            if let Some(a) = m.mouse_up() {
                self.answer(a);
            }
            return;
        }
        self.form.mouse_up();
    }

    fn answer(&mut self, a: Answer) {
        self.msg = None;
        // Сообщение закрывают, а не соглашаются с ним.
        let a = if self.ask == Ask::Note { Answer::No } else { a };
        if a != Answer::Yes
            && let Some((_, at)) = self.net.as_mut().and_then(|n| n.end.as_mut())
        {
            // Отмена возвращает к панели. На время вопроса таймер стоял.
            *at = Instant::now();
        }
        if a == Answer::Yes {
            if self.ask == Ask::Party {
                self.leave_party = true;
            } else if self.net.as_ref().is_some_and(|n| n.end.is_none()) {
                self.net_leave();
            } else if self.arena.is_some() {
                self.arena_leave();
            } else {
                self.quit = true;
            }
        }
    }

    /// Отладочные клавиши меню. Только бой из меню. В партии и на арене состав задаёт сервер.
    pub fn menu_debug(&mut self, key: char) {
        if self.net.is_none()
            && self.arena.is_none()
            && self.msg.is_none()
            && let Source::Live { battle, .. } = &mut self.src
        {
            battle.menu_debug(key);
        }
    }

    /// Любая клавиша и её автоповтор убирают окно кучи и круг — до следующего движения мыши. Больше повтор ничего
    /// не делает.
    pub fn key_repeat(&mut self) {
        if self.msg.is_none() {
            self.pickup_hover = None;
        }
    }

    /// Нажатие: флаги полёта и огня, `1…5` и `Shift+1…5`, `A` — автопилот, `P` — пауза; `Esc` — вопрос
    /// `FormGameMenu.QExit`; при панели итога `Esc` и пробел — выход.
    pub fn key(&mut self, code: &str, text: &str, shift: bool, ctrl: bool) {
        if self.depart.is_some() {
            return;
        }
        if let Some(m) = &self.msg {
            let k = if text.is_empty() { code } else { text };
            if let Some(a) = m.key(k) {
                self.answer(a);
            }
            return;
        }
        self.key_repeat();
        if !shift
            && !ctrl
            && let Some(key) = match code {
                "KeyQ" => Some('Q'),
                "KeyW" => Some('W'),
                "KeyE" => Some('E'),
                _ => None,
            }
        {
            self.menu_debug(key);
        }
        if self.arena.is_some() && self.arena_key(code) {
            return;
        }
        if code == "Tab"
            && self.view.outcome == Some(Outcome::Win)
            && let Some(id) = self.form.find("PanelWinHide")
        {
            self.form.nodes[id].active = !self.form.nodes[id].active;
            return;
        }
        let shown = self.view.outcome.is_some();
        if matches!(code, "Escape" | "Space")
            && shown
            && let Some(net) = &self.net
        {
            if net.end.is_some() {
                self.quit = true;
            } else if net.won.as_ref().is_some_and(|w| w.leader == net.me) {
                self.ask("FormAB.QueryExit", Ask::Battle);
            }
            return;
        }
        match code {
            // Итог пришёл — экран закроется сам.
            "Escape" if self.net.as_ref().is_some_and(|n| n.end.is_some()) => return,
            "Escape" | "Space" if shown => {
                if self.net.is_none() {
                    self.quit = true;
                }
                return;
            }
            // В разговоре с Келлером, и пока камера едет к нему, клавиши — не бою.
            "Escape" if self.keller_view() => return,
            "Escape" => {
                if let Some(why) = self.stay.filter(|_| self.net.is_some()) {
                    self.tell(why);
                    return;
                }
                let ask = if self.net.is_some() {
                    Ask::Party
                } else {
                    Ask::Battle
                };
                self.ask("FormGameMenu.QExit", ask);
                return;
            }
            _ => {}
        }
        if code == "KeyS" && !shift && !ctrl && self.net.is_some() {
            self.ship_req = true;
            return;
        }
        let Source::Live { held, once, .. } = &mut self.src else {
            return;
        };
        if let Some(f) = flag(
            held,
            binding(code, crate::screens::settings::live().arcade_fire),
            shift,
            ctrl,
        ) {
            *f = true;
            return;
        }
        match code {
            d if d.starts_with("Digit") => {
                if let Some(k) = d[5..].parse::<u8>().ok().filter(|k| (1..=5).contains(k)) {
                    if shift {
                        once.swap_group = Some(k);
                    } else {
                        once.select = Some(k);
                    }
                }
            }
            "KeyA" => once.autopilot = true,
            "KeyP" | "Pause" => once.pause = true,
            _ => {}
        }
    }

    /// Отпускание: флаг снимается.
    /// Файл пакетов игры и модов (вид окна отчёта об ошибке).
    pub fn read_path(&self, p: &str) -> Option<Vec<u8>> {
        self.res.read_path(p)
    }

    pub fn release_keys(&mut self) {
        if let Source::Live { held, once, .. } = &mut self.src {
            *held = Input::default();
            *once = Input::default();
        }
    }

    pub fn key_up(&mut self, code: &str) {
        if let Source::Live { held, .. } = &mut self.src
            && let Some(f) = flag(
                held,
                binding(code, crate::screens::settings::live().arcade_fire),
                false,
                false,
            )
        {
            *f = false;
        }
    }

    /// Итог для показа без окна (`MV_AB_OUTCOME`).
    pub fn set_outcome(&mut self, o: Option<Outcome>) {
        self.view.outcome = o;
    }

    /// Места добавленных узлов формы (`MV_FORM_RECTS`).
    pub fn rects(&self) -> Vec<String> {
        self.form
            .nodes
            .iter()
            .filter(|n| n.name.starts_with("Mv") && n.active)
            .map(|n| {
                let r = n.rect;
                format!("rect {} {} {} {} {}", n.name, r.x, r.y, r.w, r.h)
            })
            .collect()
    }

    /// Строки о кораблях на экране — для показа без окна.
    pub fn ships_report(&self, size: (f32, f32)) -> Vec<String> {
        let centre = (size.0 / 2.0, size.1 / 2.0);
        let all = std::iter::once((&self.view.player, true))
            .chain(self.view.enemies.iter().flatten().map(|e| (e, false)));
        all.map(
            |(s, me)| match arcade::on_screen(s, &self.cam, centre, self.cam.radius, me) {
                Some(o) => format!(
                    "  {}: экран ({:.0}, {:.0}), {}, размер {}, непрозрачность {:.2}, байт {:.0}, прочность {}",
                    s.graph,
                    o.at[0],
                    o.at[1],
                    if o.front {
                        "перед горизонтом"
                    } else {
                        "за горизонтом"
                    },
                    o.size,
                    o.alpha,
                    o.rot * 256.0 / std::f32::consts::TAU,
                    s.hp
                ),
                None => format!("  {}: за камерой", s.graph),
            },
        )
        .collect()
    }

    /// Камера: расстояние от центра шара и идёт ли наезд; такт боя.
    pub fn camera(&self) -> (f64, bool, u32) {
        (self.cam.dist, self.approach, self.view.tick)
    }

    /// Снарядов, барьеров и картинок-эффектов на шаре (живой бой).
    pub fn objects(&self) -> (usize, usize, usize) {
        match &self.src {
            Source::Live { state, .. } => {
                (state.shots.len(), state.barriers.len(), state.effects.len())
            }
            Source::Demo => (0, 0, 0),
        }
    }

    /// Бой окончен: итог и такт.
    pub fn outcome(&self) -> Option<Outcome> {
        self.view.outcome
    }
}

/// Без окна: до конца наезда и загрузки картинок (не дольше 30 с), затем ещё `MV_AB_MS` мс боя (по умолчанию 0) и
/// снимок `shot`.
pub fn run_headless(v: &mut ArcadeView, gfx: &mut Gfx, shot: Option<&Path>) -> anyhow::Result<()> {
    let t0 = Instant::now();
    let extra = std::env::var("MV_AB_MS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let mut frames = 0;
    let mut settled_at: Option<Instant> = None;
    let draws = loop {
        let draws = v.draw(gfx);
        gfx.render(&draws);
        frames += 1;
        if frames > 3 && v.settled() && settled_at.is_none() {
            settled_at = Some(Instant::now());
        }
        if settled_at.is_some_and(|s| s.elapsed().as_millis() as u64 >= extra)
            || t0.elapsed().as_secs() > 30 + extra / 1000
        {
            break draws;
        }
        std::thread::sleep(std::time::Duration::from_millis(16));
    };
    let (d, approach, tick) = v.camera();
    let (shots, barriers, effects) = v.objects();
    println!(
        "аркада: кадров {frames}, такт боя {tick}, камера {d:.0}{}; снарядов {shots}, барьеров {barriers}, \
         картинок {effects}, итог {:?}",
        if approach {
            " (наезд не кончился)"
        } else {
            ""
        },
        v.outcome()
    );
    let (w, h) = gfx.size();
    for l in v.ships_report((w, h)) {
        println!("{l}");
    }
    let mut miss: Vec<&String> = v.res.missing.iter().collect();
    miss.sort();
    for k in miss {
        println!("  нет картинки: {k}");
    }
    if std::env::var_os("MV_FORM_RECTS").is_some() {
        for l in v.rects() {
            println!("{l}");
        }
    }
    if let Some(p) = shot {
        crate::save_png(gfx, &draws, p);
        gfx.bench(|g| v.draw(g));
    }
    Ok(())
}
