//! Состояние боя для экрана `ML.AB`: на такт — номер такта, гнёзда
//! игрока, значки бонусов `PItem`, корабли, враги по начальному списку, итог, снаряды, бонусы на шаре, барьеры,
//! картинки и звуки такта. Рисует и играет клиент.
//!
//! Бой нескольких игроков: состояние у каждого игрока своё ([`view_for`]) — свой корабль, свои враги,
//! свой итог и своя камера (что перед горизонтом).

use crate::battle::{Battle, Kind, Multi, SoundEvent};
use crate::sphere::Pos;

/// Орудие игрока: вид предмета, вторая группа, энергия, запас, цена выстрела, номер орудия 1…18, гнездо корпуса 0…4.
#[derive(Clone, Debug, PartialEq)]
pub struct SlotView {
    pub item: u8,
    pub group2: bool,
    pub energy: i32,
    pub store: i32,
    pub cost: i32,
    pub weapon: u8,
    pub place: u8,
}

impl SlotView {
    pub fn new(x: &crate::weapon::Slot) -> Self {
        Self {
            item: x.item,
            group2: x.group2,
            energy: x.energy,
            store: x.store,
            cost: x.cost,
            weapon: x.item.saturating_sub(49),
            place: x.place,
        }
    }
}

/// Значок бонуса игрока в столбике `PItem`: вид 0…7, сколько осталось и длительность (тактов), место снизу
/// вверх (0 — у нижнего края, `y = 400 − 64`; следующее — на 64 выше), кадр кольца `Bm.ABItem.2_Ring` (0…51),
/// подсказка (`Help.ABItem…`). Значок — `Bm.ABItem.2_0<вид>_i`.
#[derive(Clone, Debug, PartialEq)]
pub struct PItemView {
    pub kind: u8,
    pub left: u32,
    pub duration: u32,
    pub place: usize,
    pub ring: u32,
    pub help: &'static str,
}

impl PItemView {
    /// Столбик по счётчикам бонусов корабля.
    pub fn column(bonus: &[u32; 8]) -> Vec<Self> {
        (0..8u8)
            .filter(|&k| bonus[usize::from(k)] > 0)
            .enumerate()
            .map(|(place, k)| {
                let left = bonus[usize::from(k)];
                PItemView {
                    kind: k,
                    left,
                    duration: crate::bonus::DURATION[usize::from(k)],
                    place,
                    ring: crate::bonus::ring_frame(k, left),
                    help: crate::bonus::HELP[usize::from(k)],
                }
            })
            .collect()
    }
}

/// Игрок: орудия по порядку гнёзд, место текущего орудия каждой группы в этом списке, автопилот, значки бонусов.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerView {
    pub id: u32,
    pub slots: Vec<SlotView>,
    pub current: [Option<usize>; 2],
    pub autopilot: bool,
    pub items: Vec<PItemView>,
}

/// Корабль: точка и курс на шаре, прочность и предел, диаметр, своя непрозрачность (погибший гаснет на 10 за такт),
/// невидимость, картинка.
#[derive(Clone, Debug, PartialEq)]
pub struct ShipView {
    pub id: u32,
    pub pos: Pos,
    pub hp: i32,
    pub hp_max: i32,
    pub diameter: f64,
    pub opacity: u8,
    pub invisible: bool,
    pub player: bool,
    pub image: String,
}

/// Картинка на шаре: снаряд, барьер, взрыв, попадание — точка, вид картинки (без суффикса `_f` / `_s` перед и за
/// горизонтом — его даёт `front`), кадр.
#[derive(Clone, Debug, PartialEq)]
pub struct Sprite {
    pub pos: Pos,
    pub image: String,
    pub frame: u32,
    pub front: bool,
    /// Сдвиг картинки (попадание), точек экрана.
    pub shift: (f64, f64),
    /// Курс снаряда на шаре, если от него зависит картинка (вид 13, кольцо `w14`): кадр — `Round(экранный курс / 360 ·
    /// 24)`, 24 → 0, экранный курс — как у корабля; `frame` тогда не используется.
    pub rot: Option<f64>,
    /// Заданный номер кадра (распад Келлера, его части и уход, `keller.rs`): `frame` тогда не используется.
    pub fixed: Option<u32>,
}

/// Барьер: зона, прочность и предел, жив ли.
#[derive(Clone, Debug, PartialEq)]
pub struct BarrierView {
    pub zone: usize,
    pub pos: Pos,
    pub hp: i32,
    pub hp_max: i32,
}

/// Итог: победа или поражение и такт, с которого показывать панель; в бою «все против всех» — победитель (корабль).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutcomeView {
    pub win: bool,
    pub panel_tick: u32,
    pub winner: Option<u32>,
}

/// Всё, что экрану нужно на такт.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewState {
    pub tick: u32,
    /// Вид экрана (3 — наезд, 0 — бой), точка наблюдения и расстояние камеры.
    pub view: u8,
    pub obs: Pos,
    pub cam: f64,
    pub player: Option<PlayerView>,
    pub ships: Vec<ShipView>,
    /// Враги игрока по начальному списку; погибший — `None`.
    pub enemies: Vec<Option<ShipView>>,
    pub outcome: Option<OutcomeView>,
    pub shots: Vec<Sprite>,
    pub barriers: Vec<BarrierView>,
    pub effects: Vec<Sprite>,
    /// Бонусы на шаре: `Bm.ABItem.2_0<вид>_a` (скрытый — `Bm.ABItem.2_Unknown`), кадр по часам (30 кадров по
    /// 70 мс по кругу); показ — только перед горизонтом.
    pub items: Vec<Sprite>,
    /// Звуки этого такта.
    pub sounds: Vec<SoundEvent>,
    /// Келлер в дыре: анимация распада или ухода, части — картинки с заданным кадром; сам корабль Келлера в
    /// это время в `ships` не попадает.
    pub keller: Vec<Sprite>,
}

fn ship_view(b: &Battle, o: &crate::battle::Obj) -> Option<ShipView> {
    let s = o.ship()?;
    if b.keller
        .as_ref()
        .is_some_and(|k| k.id == o.id && k.hidden())
    {
        return None;
    }
    let opacity = match s.died {
        Some(d) => 255u32.saturating_sub(10 * b.tick.saturating_sub(d)) as u8,
        None => 255,
    };
    Some(ShipView {
        id: o.id,
        pos: o.pos,
        hp: o.hp,
        hp_max: o.hp_max,
        diameter: s.diameter,
        opacity,
        invisible: o.invisible(),
        player: s.player,
        image: s.image.clone(),
    })
}

pub(crate) fn view_of(b: &Battle) -> ViewState {
    view_with(b, b.player, b.autopilot, &b.first_enemies, b.obs)
}

/// Состояние для игрока боя нескольких игроков: корабль `me`, его автопилот и начальные враги, камера `obs`.
pub(crate) fn view_for(b: &Battle, me: u32, obs: Pos) -> ViewState {
    let pilot = b.pilot_of(me).map(|k| &b.pilots[k]);
    let enemies = pilot.map(|p| p.first_enemies.clone()).unwrap_or_default();
    view_with(b, me, pilot.is_some_and(|p| p.autopilot), &enemies, obs)
}

/// Состояние для экрана: свой корабль `me` и его автопилот, враги по начальному списку `first`, камера с точкой
/// наблюдения `obs`.
pub(crate) fn view_with(
    b: &Battle,
    me: u32,
    autopilot: bool,
    first: &[u32],
    obs: Pos,
) -> ViewState {
    let t = b.tick;
    let front = |p: Pos| b.front_at(obs, p);
    let player = b.obj(me).and_then(|o| {
        let s = o.ship()?;
        Some(PlayerView {
            id: o.id,
            slots: s.slots.iter().map(SlotView::new).collect(),
            current: s.cur,
            autopilot,
            items: PItemView::column(&s.bonus),
        })
    });
    let ships = b.objs.iter().filter_map(|o| ship_view(b, o)).collect();
    let enemies = first
        .iter()
        .map(|&e| b.obj(e).and_then(|o| ship_view(b, o)))
        .collect();
    let mut shots = Vec::new();
    let mut barriers = Vec::new();
    let mut items = Vec::new();
    for o in &b.objs {
        match &o.kind {
            Kind::Shot(s) => {
                let (image, frame, rot) = match s.blast_until {
                    Some(_) => (
                        format!("Bm.AB.{}", s.blast_image),
                        b.clock.saturating_sub(s.blast_from),
                        None,
                    ),
                    None => (
                        format!("Bm.AB.{}", s.image),
                        s.frame0 + b.clock.saturating_sub(s.born_clock),
                        (s.kind == 13).then_some(o.pos.course),
                    ),
                };
                // Взрыв виден там, где случился; сам снаряд летит дальше.
                let at = if s.blast_until.is_some() {
                    s.blast_pos
                } else {
                    o.pos
                };
                shots.push(Sprite {
                    pos: at,
                    image,
                    frame,
                    front: front(at),
                    shift: (0.0, 0.0),
                    rot,
                    fixed: None,
                });
            }
            Kind::Item(it) => items.push(Sprite {
                pos: o.pos,
                image: if it.hidden {
                    "Bm.ABItem.2_Unknown".to_string()
                } else {
                    format!("Bm.ABItem.2_0{}_a", it.kind)
                },
                frame: b.clock.saturating_sub(it.born),
                front: front(o.pos),
                shift: (0.0, 0.0),
                rot: None,
                fixed: None,
            }),
            Kind::Barrier(bp) => barriers.push(BarrierView {
                zone: bp.zone,
                pos: o.pos,
                hp: o.hp,
                hp_max: o.hp_max,
            }),
            Kind::Ship(_) => {}
        }
    }
    let effects = b
        .effects
        .iter()
        .map(|e| Sprite {
            pos: e.pos,
            image: e.image.clone(),
            frame: b.clock.saturating_sub(e.start),
            front: front(e.pos),
            shift: e.shift,
            rot: None,
            fixed: None,
        })
        .collect();
    let keller = keller_sprites(b, &front);
    ViewState {
        tick: t,
        view: b.view,
        obs,
        cam: b.cam,
        player,
        ships,
        enemies,
        // Выход через зону в бою партии — ни победа, ни поражение: панели
        // итога нет.
        // «Все против всех» — победа только у победителя.
        outcome: b.outcome.filter(|o| !o.exit).map(|o| OutcomeView {
            win: match b.multi {
                Some(Multi::Versus) => o.winner == Some(me),
                _ => o.win,
            },
            panel_tick: o.panel,
            winner: o.winner,
        }),
        shots,
        barriers,
        effects,
        items,
        sounds: b.sounds.clone(),
        keller,
    }
}

/// Келлер: анимация распада или ухода в его точке, части — `Bm.Ruins.Keller_P1…P4` с кадром по счётчику.
fn keller_sprites(b: &Battle, front: &dyn Fn(Pos) -> bool) -> Vec<Sprite> {
    use crate::keller::Phase;
    let Some(k) = &b.keller else {
        return Vec::new();
    };
    let sprite = |pos: Pos, image: String, f: u32| Sprite {
        pos,
        image,
        frame: 0,
        front: front(pos),
        shift: (0.0, 0.0),
        rot: None,
        fixed: Some(f),
    };
    let at = b.obj(k.id).map(|o| o.pos);
    match k.phase {
        Phase::Anim => at
            .map(|p| sprite(p, "Bm.Ruins.Keller".into(), k.anim_frame(b.clock)))
            .into_iter()
            .collect(),
        Phase::Out => at
            .map(|p| sprite(p, "Bm.Ruins.Keller_Out".into(), k.anim_frame(b.clock)))
            .into_iter()
            .collect(),
        Phase::Parts => k
            .parts
            .iter()
            .enumerate()
            .map(|(i, p)| sprite(p.0, format!("Bm.Ruins.Keller_P{}", i + 1), k.part_frame()))
            .collect(),
        Phase::Fight | Phase::Gone => Vec::new(),
    }
}
