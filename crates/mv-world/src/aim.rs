//! Цели-астероиды и цели-предметы: продолжение назначения целей п. 2.2 тем же счётчиком
//! назначений ([`crate::targets`]). Положения — на начало суток; астероиды и предметы — по порядку списка звезды,
//! каждому не больше одного орудия.
//!
//! Подбор NPC проверяет сохранённый признак уничтожения. В старых слепках движка поле могло отсутствовать.
//! Порог хлама `T` — правило партии 19 (`World::junk_t`, выключены — 7). Игроков в звезде может быть несколько:
//! условия «игрок рядом» проверяются по ближайшему к предмету кораблю игрока. Станция тянет `U` на каждое
//! проверенное орудие: в своих сутках — из своего генератора ([`World::station_aims`]), в проходе после решений — из его
//! копии. Транклюкатор с хозяином проходит астероиды после кораблей.

use crate::ai::buy::Shot;
use crate::ai::items::{free_space, hook_power};
use crate::ai::relation::relation;
use crate::ai::rng::ShipRng;
use crate::ai::view::{
    LABEL_DOMINATOR, LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT, OWNER_DOMINATORS,
    View,
};
use crate::look::SpaceItem;
use crate::missiles::TARGET_MISSILE;
use crate::model::*;
use crate::rocks::bomb_radius_squared;
use crate::targets::{Pick, TARGET_ITEM, TARGET_ROCK, TARGET_SHIP, Target, in_space};

/// Минералы.
pub const MINERALS: u8 = 4;
/// Спутник (вид 73) крюк не берёт.
const SATELLITE: u8 = 73;
/// Станция стреляет по астероиду, пока предметов в звезде меньше 10.
const STATION_ITEMS: usize = 10;

/// Орудие годно по астероиду или предмету: `Normal`, `Chain`, `Splash`, `Exploder`;
/// `area` — ещё и площадь вокруг стрелка (предметы у военного и доминатора). Ракетные не годятся никогда.
pub(crate) fn allowed(shot: Shot, area: bool) -> bool {
    !shot.missile() && (area || shot != Shot::Area)
}

fn d2(s: &Ship, at: (f64, f64)) -> f64 {
    (s.x - at.0).powi(2) + (s.y - at.1).powi(2)
}

impl Pick {
    /// Первое по слотам годное допустимое орудие, у которого `d2 ≤ дальность²`, берёт цель `t`; `replace` — и уже
    /// назначенное (с заменой цели), иначе только свободное. `true` — орудие нашлось.
    pub(crate) fn one(&mut self, d2: f64, t: Target, area: bool, replace: bool) -> bool {
        self.one_by(d2, t, replace, |shot| allowed(shot, area))
    }

    /// То же с правилом годности орудия по виду выстрела `ok`.
    pub(crate) fn one_by(
        &mut self,
        d2: f64,
        t: Target,
        replace: bool,
        ok: impl Fn(Shot) -> bool,
    ) -> bool {
        if self.full() {
            return false;
        }
        let slot = self
            .slots
            .iter()
            .zip(&self.target)
            .position(|(&(_, r, shot), cur)| (replace || cur.is_none()) && ok(shot) && d2 <= r * r);
        if let Some(k) = slot {
            self.target[k] = Some(t);
            self.count += 1;
        }
        slot.is_some()
    }
}

impl World {
    /// Перехват: на каждый снаряд звезды, который целится в этот корабль и пущен не им, — одно
    /// свободное неракетное орудие, у которого снаряд в дальности (положения — на начало суток).
    pub(crate) fn pick_missiles(&self, s: &Ship, p: &mut Pick) {
        let Some(st) = self.stars.get(&s.star) else {
            return;
        };
        for m in &st.missiles {
            if p.full() {
                return;
            }
            if m.target != (TARGET_SHIP, s.id) || m.owner == s.id {
                continue;
            }
            let d = d2(s, (f64::from(m.x), f64::from(m.y)));
            p.one_by(d, (TARGET_MISSILE, m.id), false, |shot| !shot.missile());
        }
    }

    /// Проход «добыча»: рейнджер и пират — с годным крюком и не «абсолютным» приказом, астероиды с минералами
    /// не больше свободного места; транспорт, военный и доминатор — только в звезде игрока. Астероид не дальше 1000;
    /// орудие — первое годное допустимое в дальности, у дрона только свободное.
    pub(crate) fn pick_rocks(&self, v: &View, s: &Ship, players: &[&Ship], p: &mut Pick) {
        let Some(st) = self.stars.get(&s.star) else {
            return;
        };
        let miner = matches!(s.look.label, LABEL_RANGER | LABEL_PIRATE);
        if miner && (v.hook(s).is_none() || s.ai.absolute) || !miner && players.is_empty() {
            return;
        }
        let free = free_space(s);
        for a in &st.asteroids {
            if p.full() {
                return;
            }
            let d = d2(s, a.pos());
            if d <= self.rules.balance.projectiles.rock2 && !(miner && a.minerals > free) {
                let replace = s.look.label != crate::drone::LABEL_TRANCLUCATOR;
                p.one(d, (TARGET_ROCK, a.id), false, replace);
            }
        }
    }

    /// Станция: игрок в звезде и в обычном космосе, предметов в звезде < 10;
    /// по слотам — тяга `U`, затем «(`U ≤ 0,9` или целость корпуса ≤ 90 %) и допустимо, в дальности»; первое прошедшее
    /// берёт астероид с заменой цели.
    pub(crate) fn station_rocks(
        &self,
        s: &Ship,
        players: &[&Ship],
        p: &mut Pick,
        rng: &mut ShipRng,
    ) {
        let Some(st) = self.stars.get(&s.star) else {
            return;
        };
        if !players.iter().any(|x| in_space(x)) || st.items.len() >= STATION_ITEMS {
            return;
        }
        let hull = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == crate::speed::HULL);
        let worn = hull.is_some_and(|h| {
            f64::from(h.hp) <= self.rules.balance.projectiles.worn * f64::from(h.size)
        });
        for a in &st.asteroids {
            if p.full() {
                return;
            }
            let d = d2(s, a.pos());
            if d > self.rules.balance.projectiles.rock2 {
                continue;
            }
            for k in 0..p.slots.len() {
                let (_, r, shot) = p.slots[k];
                let u = rng.unit();
                if (u <= self.rules.balance.projectiles.defend || worn)
                    && allowed(shot, false)
                    && d <= r * r
                {
                    p.target[k] = Some((TARGET_ROCK, a.id));
                    p.count += 1;
                    break;
                }
            }
        }
    }

    /// Проход «расчистка»: пират и транспорт при предметах в звезде > `T`, военный при > `1,5·T`, доминатор
    /// всегда; каждому годному предмету — первое свободное допустимое орудие в дальности.
    pub(crate) fn pick_items(
        &self,
        v: &View,
        s: &Ship,
        here: &[&Ship],
        players: &[&Ship],
        p: &mut Pick,
    ) {
        let Some(st) = self.stars.get(&s.star) else {
            return;
        };
        let n = st.items.len() as f64;
        let label = s.look.label;
        // Порог `T` — правило партии «терпимость к хламу», выключены — 7.
        let t = self.junk_t();
        let on = match label {
            LABEL_PIRATE | LABEL_TRANSPORT => n > t,
            LABEL_MILITARY => n > self.rules.balance.projectiles.army * t,
            LABEL_DOMINATOR => true,
            _ => false,
        };
        if !on {
            return;
        }
        let area = matches!(label, LABEL_MILITARY | LABEL_DOMINATOR);
        for it in &st.items {
            if p.full() {
                return;
            }
            // Спасательную капсулу погибшего игрока NPC не видят.
            if self.is_capsule(it.id)
                || !self.junk(v, s, it, n)
                || flagship_takes(s, it)
                || label != LABEL_DOMINATOR && !player_lets(v, s, it, players, &mut p.rng)
                || unsafe_blast(v, s, it, here)
                || label == LABEL_TRANSPORT && s.ai.dropped.contains(&it.id)
            {
                continue;
            }
            p.one(d2(s, (it.x, it.y)), (TARGET_ITEM, it.id), area, false);
        }
    }

    /// Предмет годен к расчистке этим видом; `n` — предметов в звезде.
    fn junk(&self, v: &View, s: &Ship, it: &SpaceItem, n: f64) -> bool {
        if named_script_item(self, it.id) {
            return false;
        }
        let mine = s.ai.dropped.contains(&it.id);
        let dominators = i32::from(it.owner) == OWNER_DOMINATORS;
        match s.look.label {
            LABEL_PIRATE => {
                ((it.kind == MINERALS && !mine) || it.kind >= 8) && !hook_takes(v, s, it)
            }
            LABEL_TRANSPORT => {
                it.kind == MINERALS
                    || (n >= self.rules.balance.projectiles.trash * self.junk_t() && dominators)
            }
            LABEL_MILITARY => it.kind == MINERALS || dominators,
            _ => true,
        }
    }
}

/// Флагман военных не целит предмет, который берёт в принципе: протоплазму
/// (вид 69) при свободном месте в трюме и останки доминаторов (вид 70, блок `Remains…`), если раса пилота 1…3. Крюк, его
/// радиус и вес предмета не проверяются; проверка — до «игрок рядом», тяги `U` на такой предмет нет.
fn flagship_takes(s: &Ship, it: &SpaceItem) -> bool {
    s.look.label == LABEL_MILITARY
        && s.ai.sub_kind == 1
        && match it.kind {
            69 => free_space(s) > 0,
            70 => it.config_name.contains("Remains") && (1..=3).contains(&s.race),
            _ => false,
        }
}

pub(crate) fn named_script_item(w: &World, id: u32) -> bool {
    w.ai.scripts.scripts.iter().any(|script| {
        script
            .items
            .iter()
            .any(|rec| rec.id == id && !rec.name.is_empty())
    })
}

/// «Пример астероида»: бесполезный предмет `id` звезды `star` с блоком `ExampleAsteroid` — захват его не берёт. Имя
/// блока лежит у предмета космоса, а не в слое ИИ.
pub(crate) fn example_asteroid(w: &World, star: StarId, id: u32, kind: u8) -> bool {
    kind == crate::item_look::USELESS
        && (w.stars.get(&star)).is_some_and(|st| {
            (st.items.iter()).any(|i| i.id == id && i.config_name.contains("ExampleAsteroid"))
        })
}

/// Крюк корабля может взять предмет: годен, мощность не меньше размера, не «пример астероида», не спутник.
pub(crate) fn hook_takes(v: &View, s: &Ship, it: &SpaceItem) -> bool {
    v.hook(s).is_some()
        && hook_power(v, s) >= it.size
        && !named_script_item(v.w, it.id)
        && v.w.ai.space_gear.get(&it.id).is_none_or(|g| g.destroy <= 0)
        && !it.config_name.contains("ExampleAsteroid")
        && it.kind != SATELLITE
}

/// «Можно взять» для игрока: курсор `Take`, щелчок, `Num 0` и средняя кнопка. Захват
/// надет, не сломан и годен по технике; мощность — захват + бонус 7 + прибавки работающих артефактов захвата (не
/// меньше 0) — не меньше веса; не «пример астероида», не спутник. Список «недавно выброшенных» — у вызывающего.
pub(crate) fn player_hook_takes(v: &View, s: &Ship, it: &SpaceItem) -> bool {
    let Some(h) = v.hook(s) else {
        return false;
    };
    let power = v.w.hook_strength(s, h).max(0);
    power >= it.size && !it.config_name.contains("ExampleAsteroid") && it.kind != SATELLITE
}

/// «Игрок рядом»: предмет можно расчищать, если верно одно из условий по порядку; тяга `U` корабля — только
/// когда условия 1–4 не выполнились.
fn player_lets(v: &View, s: &Ship, it: &SpaceItem, players: &[&Ship], rng: &mut ShipRng) -> bool {
    let at = (it.x, it.y);
    let transport = s.look.label == LABEL_TRANSPORT;
    let Some(pl) = players
        .iter()
        .filter(|pl| !transport || in_space(pl))
        .min_by(|a, b| d2(a, at).total_cmp(&d2(b, at)))
    else {
        return true;
    };
    if relation(v, s, pl) < v.w.rules.balance.projectiles.relation {
        return true;
    }
    let (far, chance) = if s.look.label == LABEL_PIRATE {
        (
            v.w.rules.balance.projectiles.close,
            v.w.rules.balance.projectiles.near_chance,
        )
    } else {
        (
            v.w.rules.balance.projectiles.distant,
            v.w.rules.balance.projectiles.far_chance,
        )
    };
    let d = d2(pl, at);
    if d >= far * far {
        return true;
    }
    rng.unit() <= chance
        && d >= v.w.rules.balance.projectiles.safe * v.w.rules.balance.projectiles.safe
}

/// Безопасный подрыв: бомбу и цистерну не трогают, если в радиусе взрыва есть корабль звезды в космосе, к
/// которому стрелок не враждебен (отношение ≥ 10); сам стрелок тоже считается.
fn unsafe_blast(v: &View, s: &Ship, it: &SpaceItem, here: &[&Ship]) -> bool {
    if !matches!(it.kind, 24 | 72) {
        return false;
    }
    let radius2 = bomb_radius_squared(v.w);
    here.iter().any(|t| {
        d2(t, (it.x, it.y)) <= radius2
            && (t.id == s.id || relation(v, s, t) >= v.w.rules.balance.projectiles.ally)
    })
}
