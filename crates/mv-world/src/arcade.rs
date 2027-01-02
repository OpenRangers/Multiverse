use crate::model::*;
use mv_arcade::party::{Entry, GameShip, OrderShip, PartyInput};
use serde::{Deserialize, Serialize};

/// Множители корабля заказа `ABShipModifiers` по порядку: `damage`, `recharge`, `speed`, `gravity`, `regen`,
/// `fragility`, `luck`.
pub const MODIFIERS: [&str; 7] = [
    "damage",
    "recharge",
    "speed",
    "gravity",
    "regen",
    "fragility",
    "luck",
];

/// Множители `ABShipModifiers` нового корабля ×100: все 1, кроме `regen` = 0.
pub const DEFAULT_MODS: [i32; 7] = [100, 100, 100, 100, 0, 100, 100];

/// Место Келлера среди врагов боя с ним: первый, дальше свита.
const KELLER_FOE: usize = 0;

/// Корабль заказа скрипта.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AbShip {
    pub image: String,
    pub team: i32,
    pub hp_pct: i32,
    pub dmg_pct: i32,
    pub label: String,
    /// Награда: `random` — случайные награды включены (`-1`); иначе объект (ссылка скрипта) или нет.
    pub random: bool,
    pub reward: Option<u32>,
    /// Корабль игры (`ConvertToABShip`).
    pub game_ship: Option<ShipId>,
    /// Его прочность, размер и орудия в миг вызова. Нет — заказ из старого сохранения:
    /// берутся у корабля при открытии боя.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<GameShip>,
    /// Множители ×100 по [`MODIFIERS`].
    pub mods: [i32; 7],
}

impl Default for AbShip {
    fn default() -> AbShip {
        AbShip {
            image: String::new(),
            team: 0,
            hp_pct: 100,
            dmg_pct: 100,
            label: String::new(),
            random: false,
            reward: None,
            game_ship: None,
            copy: None,
            mods: DEFAULT_MODS,
        }
    }
}

/// Заказ боя скриптом: скрипт (номер в списке), карта, фон, корабли.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AbOrder {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<ShipId>,
    pub script: usize,
    pub map: String,
    pub bg: String,
    pub ships: Vec<AbShip>,
    /// Дыра, в которую влетел игрок: заказ — вместо её боя.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hole: Option<u32>,
}

/// Заказы и сборка кораблей заказа (`ai`, в слепок).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AbState {
    pub orders: Vec<AbOrder>,
    /// Корабли, которые собирает скрипт (номер скрипта) для следующего `StartAB`.
    pub building: Option<(usize, Vec<AbShip>)>,
    /// Корабли игроков в текущем бою или перелёте, множители ×100. Сам бой в слепок не входит.
    #[serde(skip)]
    pub player_mods: std::collections::BTreeMap<ShipId, [i32; 7]>,
}

/// Заявка на бой — ждёт сервер после суток.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArcadeCall {
    /// Владелец боя: влетевший в дыру; у заказа — игрок скрипта.
    pub owner: ShipId,
    pub entry: Entry,
    /// Зерно генератора экрана.
    pub seed: u32,
    /// Дыра; заказ скрипта — номер скрипта.
    pub hole: Option<u32>,
    pub script: Option<usize>,
}

/// Итог боя — от сервера.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArcadeResult {
    /// Игрок жив и вышел; прочность корпуса в бою.
    pub alive: bool,
    pub hull_hp: i32,
    /// Побед за бой: в гипере и в дыре; очки звания.
    pub hk: i32,
    pub bk: i32,
    pub rank_points: u32,
    /// Опасность с подходом именно того узла, где был бой. Старый вызов без карты — старт.
    pub hyper_danger: Option<i32>,
    /// Награды и подобранное: снаряжение в конец трюма, артефакты — первыми, товар — в трюм.
    pub items: Vec<GearItem>,
    pub artifacts: Vec<GearItem>,
    pub goods: [u32; 8],
    /// Выжившие и погибшие корабли заказа с меткой: метка, прочность, предел.
    pub survived: Vec<(String, i32, i32)>,
    pub killed: Vec<String>,
    /// Келлер добит: корабль Келлера в мире уничтожается.
    pub keller_killed: bool,
    /// Номер Келлера, чью награду уже разыграли перед разговором.
    pub keller_rewarded: Option<usize>,
    /// Погибшие противники — номера в описании боя по порядку гибели.
    pub killed_foes: Vec<usize>,
    /// Начальные зёрна противников по порядку описания боя: с зерна погибшего идут тяги его награды.
    /// Нет — зерно боя.
    pub foe_seeds: Vec<u32>,
    /// Выход через зону 2…4: наград за живых нет.
    pub exit: bool,
    /// Противников в бою всего.
    pub foes: usize,
    /// Победа и отметка «стрелял» игрока — достижение `HOLEPEACE` (победа без выстрела).
    pub win: bool,
    pub fired: bool,
    /// Владелец был в гипере, когда бой начался: сутки могли идти и без него. Нет — как сейчас.
    pub hyper: Option<bool>,
    /// Все против всех: награды, победы, очки звания и подобранное — победителю `winner` (нет — никому);
    /// корпус, перелёт, Келлер и скрипт — у владельца. `fired` — отметка победителя.
    pub versus: bool,
    pub winner: Option<ShipId>,
    /// Награды уже выданы при победе ([`World::arcade_win`]): за сколько погибших из [`Self::killed_foes`] и сколько меток
    /// из [`Self::killed`].
    pub looted: Option<(usize, usize)>,
}

/// Множитель своего правила `0,5 + байт · 0,0625`. Прежде включался только вместе с
/// «хаотичной случайностью» (байт 20) — ошибка.
fn rule_k(w: &World, byte: usize) -> f64 {
    w.rule_mult(byte)
}

/// Старший бит «ячейки» надетого орудия: 1 — вторая группа огня.
const SECOND_GROUP: u8 = 0x80;

/// До пяти исправных штатных орудий в порядке гнёзд: место в снаряжении и аркадный вид; гнездо боя `k` — `k`-я
/// запись. Скриптовое орудие вида 68 требует отдельного аркадного вида.
fn arcade_guns(w: &World, s: &Ship) -> Vec<(usize, u8)> {
    let mut w: Vec<(u8, u8, usize)> = s
        .gear
        .equipment
        .iter()
        .enumerate()
        .filter(|(_, i)| i.installed && !i.broken)
        .filter_map(|(at, i)| {
            let kind = if i.kind == crate::custom_weapons::KIND {
                let cw = w.ai.custom_weapons.iter().find(|cw| cw.name == i.name)?;
                // В старых слепках образец хранился вместо номера изобретения.
                if cw.planet_kind == 0 {
                    cw.invention
                } else {
                    cw.planet_kind
                }
            } else {
                i.kind
            };
            (50..=67)
                .contains(&kind)
                .then(|| (i.cell & !SECOND_GROUP, kind - 50, at))
        })
        .collect();
    w.sort();
    w.into_iter().take(5).map(|x| (x.2, x.1)).collect()
}

fn hull(s: &Ship) -> Option<&GearItem> {
    s.gear
        .equipment
        .iter()
        .find(|i| i.kind == crate::speed::HULL)
}

impl World {
    /// В бой попадают только действующие захваты. Ограничение проверяется и при
    /// передаче из боя, поскольку на паузе игрок может сменить снаряжение.
    pub fn arcade_hold(&self, ship: ShipId) -> mv_arcade::pickup::Hold {
        let Some(s) = self.ships.get(&ship) else {
            return Default::default();
        };
        let hook = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == 48 && i.installed && !i.broken && self.usable_by_tech(s, i))
            .map_or(0, |i| self.hook_strength(s, i));
        mv_arcade::pickup::Hold {
            hook,
            free: crate::ai::items::free_space(s),
        }
    }

    pub fn arcade_minerals(&self, mass: i32) -> GearItem {
        // Средняя цена таблицы товаров, а не середина границ.
        let price = (mass * self.price_bounds()[4].mid).max(0);
        GearItem {
            kind: 4,
            size: mass,
            price,
            owner: 6,
            ..GearItem::default()
        }
    }

    /// Подобранное на арене — в трюм. Место и захват проверил бой в том же такте ([`World::arcade_hold`]).
    pub fn arcade_take(&mut self, ship: ShipId, mut item: GearItem) -> bool {
        if !self.ships.contains_key(&ship) {
            return false;
        }
        if item.kind <= 7 {
            let s = self.ships.get_mut(&ship).expect("корабль есть");
            let slot = &mut s.ai.cargo[usize::from(item.kind)];
            slot.count = slot.count.saturating_add(item.size as u32);
            slot.cost = slot.cost.saturating_add(item.price);
            s.gear.cargo = s.gear.cargo.saturating_add(item.size as u32);
        } else {
            item.installed = false;
            item.target = (0, 0);
            self.packed_master(&item, ship);
            if let Err(item) = self.stack_to_hold(ship, item) {
                let s = self.ships.get_mut(&ship).expect("корабль есть");
                if crate::shipcmd::ARTIFACTS.contains(&item.kind) {
                    s.gear.artifacts.push(*item);
                } else {
                    s.gear.equipment.push(*item);
                }
            }
        }
        self.refresh_ship_measures(ship);
        true
    }

    /// Корпус корабля `ship`: номер предмета и прочность.
    pub fn arcade_hull(&self, ship: ShipId) -> Option<(u32, i32)> {
        let h = hull(self.ships.get(&ship)?)?;
        Some((h.id, h.hp))
    }

    /// Копия мира, в которой бой аркады начнётся заново: трюмы и корпуса — как до него
    /// ([`crate::autosave::ArenaHolds`]).
    pub(crate) fn arena_undo(&mut self, h: &crate::autosave::ArenaHolds) {
        self.arcade_equip.clear();
        // Экран корабля ещё открыт — выброшенное на нём на арену не легло.
        let out = std::mem::take(&mut self.arcade_out);
        for (ship, item) in h.thrown.iter().cloned().chain(out) {
            self.arcade_take(ship, item);
        }
        for (ship, item) in h.taken.iter().filter(|(_, it)| it.kind <= 7) {
            if let Some(s) = self.ships.get_mut(ship) {
                let slot = &mut s.ai.cargo[usize::from(item.kind)];
                let n = slot.count.min(item.size as u32);
                slot.count -= n;
                slot.cost = slot.cost.saturating_sub(item.price).max(0);
                s.gear.cargo = s.gear.cargo.saturating_sub(n);
                self.refresh_ship_measures(*ship);
            }
        }
        for &(ship, id, hp) in &h.hulls {
            if let Some(it) = (self.ships.get_mut(&ship)).and_then(|s| {
                let mut all = s.gear.equipment.iter_mut();
                all.find(|i| i.kind == crate::speed::HULL && i.id == id)
            }) {
                it.hp = hp;
                self.refresh_ship_measures(ship);
            }
        }
    }

    /// Корабль игры для боя: прочность и предел корпуса, размер, орудия.
    pub fn arcade_ship(&self, id: ShipId) -> Option<GameShip> {
        let s = self.ships.get(&id)?;
        let h = hull(s)?;
        let guns = arcade_guns(self, s);
        Some(GameShip {
            hp: h.hp,
            max_hp: h.size,
            size: s.collision_radius.round_ties_even() as i32 * 2,
            second: guns.iter().enumerate().fold(0, |m, (k, g)| {
                let second = s.gear.equipment[g.0].cell & SECOND_GROUP != 0;
                m | (u8::from(second) << k)
            }),
            places: (guns.iter())
                .map(|g| s.gear.equipment[g.0].cell & !SECOND_GROUP)
                .collect(),
            weapons: guns.iter().map(|g| g.1).collect(),
        })
    }

    /// Игрок перенёс гнездо между группами огня (`Shift+1…5`, щелчок по `F<n>`): группы гнёзд боя — биты `second` —
    /// записываются в сами орудия корабля, остаются после боя и в сейве.
    pub fn arcade_groups(&mut self, ship: ShipId, second: u8) {
        let Some(guns) = self.ships.get(&ship).map(|s| arcade_guns(self, s)) else {
            return;
        };
        let s = self.ships.get_mut(&ship).expect("корабль есть");
        for (k, (at, _)) in guns.into_iter().enumerate() {
            let cell = &mut s.gear.equipment[at].cell;
            *cell = (*cell & !SECOND_GROUP)
                | if (second >> k) & 1 != 0 {
                    SECOND_GROUP
                } else {
                    0
                };
        }
    }

    /// Бой по заявке `call` собран. Наполнение дыры и заказа скрипта пересчитывает уровень галактики по планетам: число противников взято по прежнему, минералы и награды — по новому. У старого гипера и
    /// встречи с Келлером пересчёта нет. Бой заказа скрипта — ещё и глобальный запуск со входом 2 от звезды, где стоит
    /// игрок; у боёв гипера и дыры он прошёл в сутках ухода.
    pub fn arcade_entered(&mut self, call: &ArcadeCall) {
        if call.script.is_some()
            && let Some(star) = self.ships.get(&call.owner).map(|s| s.star)
        {
            self.player_launch(call.owner, star, 2, None);
        }
        if matches!(
            call.entry,
            Entry::Hole { keller: false, .. } | Entry::Order { .. }
        ) {
            self.restore_galaxy_tech();
        }
    }

    /// Победы боя `call` идут в счёт «чёрной дырой»: решает приказ владельца, а не вид боя — заказ скрипта при
    /// приказе «в дыру» тоже.
    pub fn arcade_in_hole(&self, call: &ArcadeCall) -> bool {
        matches!(call.entry, Entry::Hole { .. })
            || self
                .ships
                .get(&call.owner)
                .is_some_and(|s| s.order.kind == OrderKind::Hole)
    }

    /// Действующие артефакты-дроиды (вид 16) корабля игрока: сам дроид не нужен.
    pub fn arcade_droids(&self, id: ShipId) -> i32 {
        (self.ships.get(&id)).map_or(0, |s| self.active_artifacts(s, 16) as i32)
    }

    /// Входы сборки боя для владельца `owner`.
    pub fn arcade_input(&self, owner: ShipId) -> PartyInput {
        let s = self.ships.get(&owner);
        let wins = s.map_or([0, 0], |s| s.ai.special_wins);
        let l6 = self.ai.difficulty[6];
        let tech = crate::shopdata::tech_level(self);
        let v = crate::ai::view::View::new(self);
        let measures = s.map(|s| self.ship_measures(s));
        let hook = |level: i32| {
            let avg = self
                .rules
                .shop
                .item_avg_size
                .get("CargoHook")
                .copied()
                .unwrap_or(40.0);
            let it = crate::birth::gear(&v, 48, 0, level.clamp(1, 8), avg as i32, 0, 0);
            i32::from(it.hook_power)
        };
        let keller = crate::ai::keller::keller_id(self).and_then(|k| self.arcade_ship(k));
        PartyInput {
            hk: wins[0],
            bk: wins[1],
            q: self.rules.balance.difficulty.term(l6),
            l6: i32::from(l6),
            tech: f64::from(tech),
            wealth: measures.map_or(0.0, |m| f64::from(m.wealth)),
            avg_capital: f64::from(self.ai.avg_capital),
            max_wealth: f64::from(self.ai.max_capital.max(1)),
            stb: measures.map_or(0.0, |m| f64::from(m.strength_share)),
            wb: measures.map_or(0.0, |m| f64::from(m.wealth_share)),
            hull_weight: s.and_then(hull).map_or(0, |h| h.size),
            hook_max: hook(8),
            hook_tech: hook(tech),
            hook_fresh: hook(crate::shopdata::fresh_tech_level(self)),
            mineral_price: f64::from(self.price_bounds()[4].mid),
            durability: rule_k(self, 17),
            damage: rule_k(self, 18),
            battle_royale: self.rule_on(26),
            arenas: self.transit_arenas(),
            keller,
        }
    }

    fn transit_arenas(&self) -> Vec<(String, Vec<i32>, i32)> {
        let Some(maps) = self.cfg_main.block("Data.ABMap") else {
            return (1..=15)
                .map(|k| (format!("ABMap.map_{k}"), vec![1, 2, 3], 100))
                .collect();
        };
        maps.blocks()
            .filter_map(|(_, b)| {
                let path = b.get("Path")?.trim();
                let weight: i32 = b.get("Priority")?.trim().parse().ok()?;
                let portal = b.get("Portal")?;
                let exits = portal
                    .split(',')
                    .filter_map(|s| s.trim().parse().ok())
                    .collect();
                (!path.is_empty() && weight > 0).then(|| (path.to_string(), exits, weight))
            })
            .collect()
    }

    fn travel_arcade_seed(&mut self, from: Option<u32>, to: u32) -> u32 {
        if self.players.len() <= 1 && self.rule_on(20) {
            self.process_r(100_000, i32::MAX) as u32
        } else {
            mv_arcade::party::screen_seed(from, to, self.day)
        }
    }

    /// Игрок `owner` вошёл в дыру `hole` из звезды `from` в звезду `to`: у карты дыры не `SkipAB` — заявка на
    /// бой. Келлер в узле конца — дыра вида 4, Келлер не ушёл, его корабль в гипере, миссия 4 или 5.
    pub(crate) fn arcade_hole(&mut self, owner: ShipId, hole: u32, from: StarId, to: StarId) {
        let Some(h) = self.holes.get(&hole) else {
            return;
        };
        if h.map.starts_with("SkipAB") {
            return;
        }
        let star = |id: StarId| self.stars.get(&id);
        let (fs, ts) = (star(from), star(to));
        let angle = match (fs, ts) {
            (Some(a), Some(b)) if from != to => (b.x - a.x).atan2(-(b.y - a.y)).to_degrees(),
            _ => 0.0,
        };
        let keller = h.kind == crate::ai::keller::MISSION_HOLE
            && self.keller_in_hyper()
            && matches!(self.ai.keller_state, 4 | 5);
        let map = if h.map == "NoEntry" {
            String::new()
        } else {
            h.map.clone()
        };
        let seed =
            self.travel_arcade_seed(fs.map(|z| z.seed as u32), ts.map_or(0, |z| z.seed as u32));
        self.arcade_calls.push(ArcadeCall {
            owner,
            entry: Entry::Hole { angle, map, keller },
            seed,
            hole: Some(hole),
            script: None,
        });
    }

    /// Келлер жив, в гипере и не уходит: день ухода 0.
    fn keller_in_hyper(&self) -> bool {
        self.ai.boss_turns.get(4).copied().unwrap_or(0) == 0
            && crate::ai::keller::keller_id(self).is_some_and(|k| self.ships[&k].hyper)
    }

    /// Заявка `call` дождалась своей очереди: Келлера в дыре мог убить или прогнать игрок, влетевший туда же раньше, —
    /// тогда это обычный бой дыры.
    pub fn arcade_recheck(&self, call: &mut ArcadeCall) {
        if let Entry::Hole { keller, .. } = &mut call.entry {
            *keller &= self.keller_in_hyper();
        }
    }

    /// Игрок `sid` влетел в дыру, и код суток скриптов заказал бой: идёт он, а не бой дыры.
    pub(crate) fn order_over_hole(&mut self, sid: ShipId) {
        let host = crate::scripts::script_player(self);
        let Some(o) = (self.ai.ab.orders.iter_mut()).find(|o| o.owner.or(host) == Some(sid)) else {
            return;
        };
        let hole = |c: &ArcadeCall| c.owner == sid && matches!(c.entry, Entry::Hole { .. });
        if let Some(i) = self.arcade_calls.iter().position(hole) {
            o.hole = self.arcade_calls.remove(i).hole;
        }
    }

    /// Обычный прыжок игрока `owner` из `from` в `to` при правиле «старый гипер»: заявка на бой в режиме карты перелёта — расстояние и угол прыжка, зерно экрана как у дыры.
    pub(crate) fn arcade_old_hyper(&mut self, owner: ShipId, from: StarId, to: StarId) {
        if !self.rule_on(30) || from == to {
            return;
        }
        let (Some(a), Some(b)) = (self.stars.get(&from), self.stars.get(&to)) else {
            return;
        };
        let angle = (b.x - a.x).atan2(-(b.y - a.y)).to_degrees();
        let seed = self.travel_arcade_seed(Some(a.seed as u32), b.seed as u32);
        let dist = self.star_dist(from, to).unwrap_or(0.0);
        self.arcade_calls.push(ArcadeCall {
            owner,
            entry: Entry::OldHyper { dist, angle },
            seed,
            hole: None,
            script: None,
        });
    }

    /// Первый заказ боя скрипта — заявка на бой игрока скриптов.
    pub fn arcade_order_call(&mut self) -> Option<ArcadeCall> {
        let o = self.ai.ab.orders.first()?.clone();
        let owner = o.owner.or_else(|| crate::scripts::script_player(self))?;
        let ships = o
            .ships
            .iter()
            .map(|x| OrderShip {
                image: x.image.clone(),
                team: x.team,
                hp_pct: x.hp_pct,
                dmg_pct: x.dmg_pct,
                label: x.label.clone(),
                from_game: (x.copy.clone())
                    .or_else(|| x.game_ship.and_then(|id| self.arcade_ship(id))),
                mods: x.mods,
            })
            .collect();
        let seed = self.process_r(100_000, i32::MAX) as u32;
        self.order_mark = self.removed_scripts.len();
        Some(ArcadeCall {
            owner,
            entry: Entry::Order {
                map: o.map,
                bg: o.bg,
                ships,
            },
            seed,
            hole: o.hole,
            script: Some(o.script),
        })
    }

    /// Итог боя `call` в мир: прочность корпуса, победы и очки звания, награды, товар; у заказа — события
    /// выживших и погибших с меткой, заказ снимается, `GABStatus` скрипта := 2 и код суток скрипта. Гибель игрока —
    /// решение сервера (конец игры, в кооперативе — откат), здесь только корпус.
    /// Множители урона по игроку в бою партии: бой с Келлером — `remap(HK + BK; 5, 70 → 0,1, 1)`, иначе 1;
    /// «урон по игроку в аркаде» строки сложности `L6` (0,9 / 1,0 / 1,7 / 2,3, выше — линейно).
    pub fn arcade_damage(&self, call: &ArcadeCall, keller: bool) -> (f64, f64) {
        let rates = &self.rules.balance.arena;
        let k = if keller {
            let w = self
                .ships
                .get(&call.owner)
                .map_or(0, |s| s.ai.special_wins[0] + s.ai.special_wins[1]);
            crate::econ::remap(
                f64::from(w),
                rates.wins_low,
                rates.wins_high,
                rates.early,
                1.0,
            )
        } else {
            1.0
        };
        let t = [rates.easy, rates.normal, rates.hard, rates.extreme];
        let hard = match self.ai.difficulty[6] {
            l @ 0..=3 => t[usize::from(l)],
            l => t[3] + (t[3] - t[2]) * f64::from(l - 3),
        };
        (k, hard)
    }

    /// Скрипт, заказавший бой `call`, — под нынешним номером: пока шёл бой, другие скрипты могли кончиться.
    fn call_script(&self, call: &ArcadeCall) -> Option<usize> {
        (call.script).map(|s| self.live_script(s, self.order_mark))
    }

    /// Множители `ABShipModifiers` корабля игрока на бой.
    pub fn player_mods(&self, ship: ShipId) -> [i32; 7] {
        self.ai
            .ab
            .player_mods
            .get(&ship)
            .copied()
            .unwrap_or(DEFAULT_MODS)
    }

    /// Заданные награды погибших кораблей заказа: предмет скрипта — владельцу боя; артефакт — первым в
    /// артефакты, прочее — в конец трюма. Награда-объект не предмет — пропуск.
    fn order_rewards(&mut self, call: &ArcadeCall, killed: &[usize]) {
        let Some(script) = self.call_script(call) else {
            return;
        };
        let Some(o) = self.ai.ab.orders.iter().find(|o| o.script == script) else {
            return;
        };
        let ids: Vec<u32> = killed
            .iter()
            .filter_map(|&i| o.ships.get(i).and_then(|x| x.reward))
            .filter(|x| x & 0xF000_0000 == crate::scripts::REF_ITEM)
            .map(|x| x & 0x0FFF_FFFF)
            .collect();
        for id in ids {
            let Some(it) = self.ai.script_items.remove(&id) else {
                continue;
            };
            // Трофей — событие 56 до того, как он лёг в корабль.
            let Some(mut it) = self.arcade_trophy_event(call.owner, it) else {
                continue;
            };
            let Some(s) = self.ships.get_mut(&call.owner) else {
                continue;
            };
            if (8..=41).contains(&it.kind) {
                s.gear.artifacts.insert(0, it);
            } else {
                it.installed = false;
                s.gear.equipment.push(it);
            }
        }
    }

    /// Штраф подпортала: вошёл ли игрок в дыру боя через подпортал и сколько штрафа накопили прежние такие
    /// бои.
    fn subportal_penalty(&self, call: &ArcadeCall) -> (bool, f64) {
        let entered = call
            .hole
            .and_then(|id| self.holes.get(&id))
            .is_some_and(|hole| {
                self.ai.events.iter().rev().any(|e| {
                    e.kind == "PlayerUsesSubportal"
                        && e.day == hole.day
                        && e.data.first() == Some(&(hole.id as i32))
                })
            });
        if !entered {
            return (false, 0.0);
        }
        let duration = self.artifact_number(("kSubportalPenaltyDuration", 30.0));
        let count = self
            .ai
            .events
            .iter()
            .rev()
            .take_while(|e| f64::from(self.day) - f64::from(e.day) <= duration)
            .filter(|e| e.kind == "PlayerJumpsThroughSubportal")
            .count();
        let penalty = self.artifact_number(("kSubportalPenalty", 30.0)) * count as f64;
        (true, penalty)
    }

    /// Корабли заказа `call` по порядку описания: враг ли он игрока и включены ли у него случайные награды.
    /// Не заказ — `None`.
    fn order_ships(&self, call: &ArcadeCall) -> Option<Vec<(bool, bool)>> {
        if !matches!(call.entry, Entry::Order { .. }) {
            return None;
        }
        let script = self.call_script(call);
        let o = (self.ai.ab.orders.iter()).find(|o| Some(o.script) == script);
        let ships = o.map_or(&[][..], |o| &o.ships);
        let luck = |x: &AbShip| (x.team != 1, x.random && x.reward.is_none());
        Some(ships.iter().map(luck).collect())
    }

    /// Награды боя в дыре, старом гипере и бою по заказу (у кораблей со случайными наградами) за погибших врагов, по порядку гибели в бою
    /// ([`ArcadeResult::killed_foes`] от сервера, погибшие в одном такте — по порядку описания боя): «живых» —
    /// противников минус погибшие до этого, `BK` — до боя плюс погибшие.
    /// Тяги `R` — генератор объекта погибшего с его начального зерна ([`ArcadeResult::foe_seeds`]), у награды дыры и у
    /// снаряжения — каждый раз заново; вид оборудования — свой генератор мира с зерном боя. Штраф подпортала считается по журналу галактики.
    /// Случайное снаряжение помещается в общий список сразу за корпусом. `in_hole` — приказ владельца «в дыру».
    fn travel_rewards(
        &mut self,
        call: &ArcadeCall,
        r: &ArcadeResult,
        only: Option<usize>,
        before: Option<[i32; 2]>,
        in_hole: bool,
    ) {
        let rates = self.rules.balance.arena.clone();
        use crate::ai::rng::ShipRng;
        use crate::ai::shop::{GEAR_BLOCKS, OFFER_WEAPON};
        use crate::econ::{rd, remap};
        use mv_arcade::rng::ObjRng;
        // Награда кладётся при гибели врага, поэтому выход через зону её не отнимает.
        if !r.alive || r.killed_foes.is_empty() {
            return;
        }
        // Без номера узла у старых вызовов восстанавливаем старт с зерна заявки.
        let order = self.order_ships(call);
        let hyper = match &call.entry {
            Entry::Order { .. } if in_hole => None,
            // Заказ не в дыре: у карты из одного узла опасность — его собственная, 0.
            Entry::OldHyper { .. } | Entry::Order { .. } => {
                let danger = r.hyper_danger.unwrap_or_else(|| {
                    let map = mv_arcade::party::transit(
                        &call.entry,
                        &self.arcade_input(call.owner),
                        call.seed,
                    );
                    let node = &map.nodes[map.start];
                    node.danger + node.approach
                });
                Some(remap(
                    f64::from(danger),
                    rates.hyper_low,
                    rates.hyper_high,
                    rates.hyper_min,
                    rates.hyper_max,
                ))
            }
            Entry::Hole { .. } if call.hole.is_some() => None,
            _ => return,
        };
        let keller = matches!(call.entry, Entry::Hole { keller: true, .. });
        let owner = call.owner;
        let Some(s) = self.ships.get(&owner) else {
            return;
        };
        let [hk0, bk0] = before.unwrap_or(s.ai.special_wins);
        let luck = f64::from(self.player_mods(owner)[6]) / 100.0;
        let t = crate::shopdata::tech_level(self);
        let tf = f64::from(t);
        let l7 = self.ai.difficulty.get(7).copied().unwrap_or(0);
        let drop = rule_k(self, 11) * self.rules.balance.difficulty.arcade(l7);
        let mut sys = ShipRng(call.seed ^ 0x5EED_0081);
        let (subportal, penalty) = self.subportal_penalty(call);
        // Союзники заказа — не враги: ни в счёт живых, ни наград за них.
        let mut live = (order.as_ref()).map_or(r.foes, |o| o.iter().filter(|x| x.0).count()) as i32;
        let mut bk = bk0;
        for &foe in &r.killed_foes {
            let (enemy, lucky) = (order.as_ref()).map_or((true, true), |o| {
                o.get(foe).copied().unwrap_or((false, false))
            });
            if !enemy {
                continue;
            }
            live -= 1;
            bk += 1;
            if !lucky || only.is_some_and(|wanted| wanted != foe) || r.keller_rewarded == Some(foe)
            {
                continue;
            }
            let seed = r.foe_seeds.get(foe).copied().unwrap_or(call.seed);
            let mut hr = ObjRng(seed);
            // Прыжок через подпортал — за каждый выигранный бой в такой дыре, выдана награда дыры или нет; на штраф этого
            // боя не влияет (он посчитан выше).
            if hyper.is_none() && live == 0 && subportal {
                self.ai.events.push(crate::aidata::GalaxyEvent {
                    kind: "PlayerJumpsThroughSubportal".into(),
                    day: self.day as i32,
                    ..Default::default()
                });
            }
            // П. 2: награда дыры — последний живой враг, Келлера среди врагов нет (сам погибший не в счёт).
            if hyper.is_none()
                && live == 0
                && (!keller || foe == KELLER_FOE)
                && !r.keller_killed
                && (live + bk < rates.loot_threshold
                    || f64::from(hr.int(0, 100)) > penalty + rates.loot_penalty)
            {
                self.hole_loot(owner, hr.0, live + bk);
                continue;
            }
            // П. 3: случайное снаряжение.
            let mut rr = ObjRng(seed);
            let chance = match live {
                0 => true,
                1 => f64::from(rr.int(0, 100)) * luck > rates.one_foe,
                _ => f64::from(rr.int(0, 100)) * luck > rates.several_foes,
            };
            if !chance {
                continue;
            }
            let worth =
                drop * remap(
                    f64::from(live),
                    0.0,
                    rates.living,
                    rates.initial_value,
                    rates.final_value,
                ) * hyper.unwrap_or(if live == 0 { rates.clear } else { rates.other });
            let (mn, mx) = (
                remap(
                    tf,
                    rates.start_tech,
                    rates.end_tech,
                    rates.light_min,
                    rates.heavy_min,
                ),
                remap(
                    tf,
                    rates.start_tech,
                    rates.end_tech,
                    rates.light_max,
                    rates.heavy_max,
                ),
            );
            let lmin =
                rd(remap(tf, rates.start_tech, rates.end_tech, 0.0, rates.level_min) * 7.0 + 1.0);
            let lmax = rd(remap(tf, 1.0, 7.0, rates.level_max, 1.0) * 7.0 + 1.0);
            let Some(ps) = self.ships.get(&owner) else {
                return;
            };
            let wealth = self.ship_wealth(ps);
            let hook = ps
                .gear
                .equipment
                .iter()
                .find(|i| i.kind == crate::ai::view::HOOK && i.installed)
                .map(|h| i32::from(h.hook_power));
            let avg =
                |key: &str, d: f64| self.rules.shop.item_avg_size.get(key).copied().unwrap_or(d);
            let mut got = None;
            for attempt in 0..=rates.attempts {
                let (kind, weapon, base) = if rr.int(1, rates.roll) > rates.weapon {
                    let w = rr.int((t - 1).max(1), (t + 1).min(8));
                    let (lo, hi) = ((w - 1).max(1), (w + 1).min(8));
                    let n = rr.int(1, 100_000) as u32;
                    let k = self
                        .weapon_pool()
                        .pick(crate::custom_weapons::FREE, lo, hi, n);
                    (OFFER_WEAPON, k, self.weapon_avg_size(k))
                } else {
                    let kind = 43 + sys.int(0, 6) as u8;
                    (kind, 0, avg(GEAR_BLOCKS[usize::from(kind - 43)], 40.0))
                };
                let size = rr.int(rd(base * mn), rd(base * mx));
                let lv = rr.int(lmin, lmax.max(lmin));
                let id = self.ai.next_item_id;
                let mut it = self.new_gear(kind, weapon, lv, size, 6, id);
                let cs = id.wrapping_mul(attempt + 11).wrapping_mul(123);
                it.condition = f64::from(
                    (self.rules.balance.scenarios.condition
                        + cs % self.rules.balance.scenarios.span) as i32,
                ) / 1000.0;
                if hook.is_some_and(|p| p < it.size) && hk0 + bk < rates.hook {
                    continue;
                }
                let p = f64::from(it.price) * it.condition / 100.0;
                let top = (wealth
                    * remap(
                        f64::from(attempt),
                        0.0,
                        rates.cost_scale,
                        rates.cost_min,
                        rates.cost_max,
                    )
                    * worth)
                    .max(rates.floor);
                if attempt == rates.attempts
                    || (p < top
                        && (p > wealth * rates.cheap * worth || attempt > rates.cheap_until))
                {
                    got = Some(it);
                    break;
                }
            }
            if let Some(it) = got {
                self.take_item_id();
                if let Some(it) = self.arcade_trophy_event(owner, it)
                    && let Some(s) = self.ships.get_mut(&owner)
                {
                    let position = 1.min(s.gear.equipment.len());
                    s.gear.equipment.insert(position, it);
                }
            }
        }
    }

    /// Награда дыры: до 5 попыток случайной добычи пула «бой в аркаде», владелец 6; зерно попытки —
    /// состояние погибшего корабля `seed` (начальное зерно, после броска штрафа — сдвинутое) после очередного шага `I`.
    /// Отказ (кроме 5-й) — такой артефакт у игрока уже есть, или захват игрока слабее веса и `живых + BK < 5`; номер
    /// отклонённого предмета возвращается. Артефакт — первым в артефакты, иное — в конец трюма.
    fn hole_loot(&mut self, owner: ShipId, seed: u32, live_bk: i32) {
        let rates = self.rules.balance.arena.clone();
        let mut g = crate::ai::rng::ShipRng(seed);
        for attempt in 1..=rates.loot_tries {
            g.int(0, 1);
            let next = self.ai.next_item_id;
            let Some(it) = self.loot(
                crate::loot::POOL_ARCADE,
                crate::loot::OWNER_NOBODY,
                g.0,
                Some(owner),
            ) else {
                return;
            };
            if attempt < rates.loot_tries && self.hole_loot_unfit(owner, &it, live_bk) {
                self.drone_records.remove(&it.id);
                self.ai.next_item_id = next;
                continue;
            }
            if let Some(d) = self
                .drone_records
                .get_mut(&it.id)
                .and_then(|d| d.ai.drone.as_mut())
            {
                d.master = owner;
            }
            let Some(it) = self.arcade_trophy_event(owner, it) else {
                return;
            };
            if let Some(s) = self.ships.get_mut(&owner) {
                if (8..=41).contains(&it.kind) {
                    s.gear.artifacts.insert(0, it);
                } else {
                    s.gear.equipment.push(it);
                }
            }
            return;
        }
    }

    /// Предмет награды дыры не подходит: такой у игрока `owner` уже есть, или захват слабее веса при `живых + BK < 5`.
    fn hole_loot_unfit(&self, owner: ShipId, it: &GearItem, live_bk: i32) -> bool {
        let Some(s) = self.ships.get(&owner) else {
            return false;
        };
        let has = s.gear.artifacts.iter().chain(&s.gear.equipment).any(|a| {
            a.kind == it.kind
                && match it.kind {
                    8 | 9 | crate::gov::USELESS => a.name.eq_ignore_ascii_case(&it.name),
                    10..=41 => true,
                    _ => false,
                }
        });
        has || live_bk < self.rules.balance.arena.loot_weak
            && s.gear
                .equipment
                .iter()
                .find(|i| i.kind == crate::ai::view::HOOK && i.installed)
                .is_some_and(|h| self.hook_strength(s, h) < it.size)
    }

    /// Предпросмотр награды дыры игроку `to` за каждого врага боя `call`: `foes` — зерно и «жив» по порядку
    /// описания боя, `keller_down` — Келлер в этом бою уже побеждён. Итог — ключ картинки `…ab` у тех, за кого награда
    /// полагается; мир не меняется.
    pub fn arcade_preview(
        &self,
        call: &ArcadeCall,
        to: ShipId,
        foes: &[(u32, bool)],
        keller_down: bool,
    ) -> Vec<Option<String>> {
        let rates = &self.rules.balance.arena;
        let keller = matches!(call.entry, Entry::Hole { keller: true, .. });
        let order = self.order_ships(call);
        let hole = call.hole.is_some() || order.is_some() && self.arcade_in_hole(call);
        let Some(s) = self.ships.get(&to).filter(|_| hole) else {
            return vec![None; foes.len()];
        };
        let (_, penalty) = self.subportal_penalty(call);
        // «Живых» — вместе с этим врагом, `BK` — с уже погибшими: сумма за бой не меняется.
        let enemies = (order.as_ref()).map_or(foes.len(), |o| o.iter().filter(|x| x.0).count());
        let live_bk = s.ai.special_wins[1] + enemies as i32;
        foes.iter()
            .enumerate()
            .map(|(i, &(seed, alive))| {
                let lucky = (order.as_ref()).is_none_or(|o| o.get(i) == Some(&(true, true)));
                if !alive || !lucky || keller_down || keller && i != KELLER_FOE {
                    return None;
                }
                let mut hr = mv_arcade::rng::ObjRng(seed);
                if live_bk >= rates.loot_threshold
                    && f64::from(hr.int(0, 100)) <= penalty + rates.loot_penalty
                {
                    return None;
                }
                let mut g = crate::ai::rng::ShipRng(hr.0);
                for attempt in 1..=rates.loot_tries {
                    g.int(0, 1);
                    let it = self.loot_look(
                        crate::loot::POOL_ARCADE,
                        crate::loot::OWNER_NOBODY,
                        g.0,
                        Some(to),
                    )?;
                    if attempt == rates.loot_tries || !self.hole_loot_unfit(to, &it, live_bk) {
                        // Показывается только артефакт.
                        let name = usize::from(it.kind.checked_sub(8)?);
                        let art = crate::storage_page::ART_NAMES.get(name)?;
                        let key = self
                            .item_view_icon(&it)
                            .unwrap_or_else(|| format!("Bm.Items.2{art}_"));
                        return Some(format!("{key}ab"));
                    }
                }
                None
            })
            .collect()
    }

    pub fn keller_arcade_reward(&mut self, call: &ArcadeCall, r: &ArcadeResult, foe: usize) {
        if matches!(call.entry, Entry::Hole { keller: true, .. }) && r.killed_foes.contains(&foe) {
            self.travel_rewards(call, r, Some(foe), None, true);
            self.refresh_ship_measures(call.owner);
        }
    }

    /// Келлер добит в бою аркады: корабль Келлера в мире ещё есть — у владельца боя `owner` +1 к победам
    /// над доминаторами вида 0, корабль уничтожается сразу. Сервер зовёт
    /// в такте добивания частей; `false` — корабля Келлера уже нет.
    pub fn keller_arcade_killed(&mut self, owner: ShipId) -> bool {
        let Some(k) = crate::ai::keller::keller_id(self) else {
            return false;
        };
        if let Some(s) = self.ships.get_mut(&owner) {
            s.ai.dom_wins[0] = s.ai.dom_wins[0].saturating_add(1);
        }
        self.destroy_ship(k);
        true
    }

    /// Экран корабля участника `ship` в бою аркады: открыт (`hp` — прочность корпуса в бою) —
    /// прочность корпуса := `hp` (сервер переносит в неё изменение за бой), смена снаряжения — только при правиле «смена снаряжения в боях» (`ABChangeEq`,
    /// байт 36), иначе отказ «в гипере»; закрыт (`None`) — снова обычные правила.
    pub fn arcade_ship_screen(&mut self, ship: ShipId, hp: Option<i32>) {
        let Some(hp) = hp else {
            self.arcade_equip.remove(&ship);
            self.arcade_out.retain(|(s, _)| *s != ship);
            return;
        };
        self.set_arcade_hp(ship, hp);
        self.arcade_equip.insert(ship, false);
    }

    /// Что участник `ship` выбросил на этом экране, по порядку: сервер кладёт это на арену, когда экран закрыт.
    pub fn arcade_thrown(&mut self, ship: ShipId) -> Vec<GearItem> {
        let all = std::mem::take(&mut self.arcade_out);
        let (own, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|(s, _)| *s == ship);
        self.arcade_out = rest;
        own.into_iter().map(|(_, it)| it).collect()
    }

    /// На карте перелёта снаряжение меняется по тому же правилу, прочность уже взята из мира.
    pub fn transit_ship_screen(&mut self, ship: ShipId) {
        self.arcade_equip.insert(ship, true);
    }

    /// Игрок корабля `ship` погиб в мире, пока шёл бой, и ещё не вернулся.
    fn arcade_fallen(&self, ship: ShipId) -> bool {
        (self.players.values()).any(|p| p.ship == ship && p.dead.is_some())
    }

    /// Прочность корпуса, новым весом корпуса не ограничена; погибшему в мире, пока шёл
    /// бой, она не пишется.
    fn set_arcade_hp(&mut self, ship: ShipId, hp: i32) {
        if self.arcade_fallen(ship) {
            return;
        }
        if let Some(h) = self.ships.get_mut(&ship).and_then(|s| {
            s.gear
                .equipment
                .iter_mut()
                .find(|i| i.kind == crate::speed::HULL)
        }) {
            h.hp = hp.max(0);
        }
    }

    /// Экран корабля закрыт: прочность корпуса `ship` — снова боевая. Что с ней на экране
    /// сделал код предмета или скрипта, пропадает.
    pub fn arcade_hull_back(&mut self, ship: ShipId, hp: i32) {
        self.set_arcade_hp(ship, hp);
        self.refresh_ship_measures(ship);
    }

    pub fn arcade_partner_result(&mut self, ship: ShipId, hp: i32) {
        self.arcade_equip.remove(&ship);
        if self.arcade_fallen(ship) {
            return;
        }
        self.set_arcade_hp(ship, hp.max(1));
        if hp <= 0 {
            self.player_death(ship);
        }
        self.refresh_ship_measures(ship);
    }

    /// Враги разбиты, бой идёт дальше: счёт и награды — сразу. Отдаёт имена полученных предметов для
    /// панели победы. Итог боя потом несёт [`ArcadeResult::looted`].
    pub fn arcade_win(&mut self, call: &ArcadeCall, r: &ArcadeResult) -> Vec<String> {
        let to = if r.versus { r.winner } else { Some(call.owner) };
        let items = |w: &World| -> Vec<(u32, String)> {
            let ship = to.and_then(|to| w.ships.get(&to));
            ship.map_or_else(Vec::new, |s| {
                let all = s.gear.artifacts.iter().chain(&s.gear.equipment);
                all.map(|i| (i.id, w.item_name(i))).collect()
            })
        };
        let had = items(self);
        self.arcade_loot(call, r);
        if let Some(to) = to {
            self.refresh_ship_measures(to);
        }
        let now = items(self).into_iter();
        now.filter(|(id, _)| had.iter().all(|h| h.0 != *id))
            .map(|(_, name)| name)
            .collect()
    }

    /// Счёт побед, звание, награды за погибших и события их меток; что выдано раньше, не повторяется.
    fn arcade_loot(&mut self, call: &ArcadeCall, r: &ArcadeResult) {
        // Кому награды: владельцу, а в бою «все против всех» — победителю.
        let to = if r.versus { r.winner } else { Some(call.owner) };
        let (foes, marks) = r.looted.unwrap_or_default();
        if let Some(to) = to
            && r.looted.is_none()
        {
            let rc = ArcadeCall {
                owner: to,
                ..call.clone()
            };
            // Очки звания — за победы в счёт гипера, пока владелец боя в гипере; пирату их не дают.
            let hyper =
                (r.hyper).unwrap_or_else(|| self.ships.get(&call.owner).is_some_and(|s| s.hyper));
            let in_hole = call.hole.is_some() || self.arcade_in_hole(call);
            // Счёт и звание предшествуют событиям и наградам. Формулы розыгрыша
            // сами накапливают BK, им нужен счёт на входе.
            let mut ready = false;
            let before = self.ships.get_mut(&to).map(|s| {
                let initial = s.ai.special_wins;
                s.ai.special_wins[0] = s.ai.special_wins[0].saturating_add(r.hk);
                s.ai.special_wins[1] = s.ai.special_wins[1].saturating_add(r.bk);
                let points = if hyper && !in_hole {
                    (r.hk.max(0) as u32).saturating_mul(self.rules.balance.arena.hyper_rank as u32)
                } else {
                    0
                };
                ready = self
                    .rules
                    .balance
                    .rank
                    .add_rank_points(s, points.saturating_add(r.rank_points));
                initial
            });
            if ready {
                self.rank_ready_message(to);
            }
            self.travel_rewards(&rc, r, None, before, in_hole);
            // Достижения боя: `HOLEMAN` +1 за каждого убитого в дыре или в гипере,
            // `HOLEPEACE` — победа без выстрела.
            self.ach_add(to, "HOLEMAN", (r.hk + r.bk).max(0) as u32);
            // Живых врагов, брошенных в зоне выхода на карту перелёта, игра тоже считает разбитыми;
            // из дыры так не выйти.
            let left = r.exit && r.alive && !self.arcade_in_hole(call);
            if (r.win || left) && !r.fired {
                self.ach_once(to, "HOLEPEACE");
            }
        }
        if let Some(script) = self.call_script(call) {
            // Метка относится к конкретному кораблю. Не выдаём награду следующего
            // корабля, пока не зарегистрирована его собственная гибель.
            let mut labels = r.killed.iter().skip(marks).peekable();
            for &foe in r.killed_foes.iter().skip(foes) {
                let label = self
                    .ai
                    .ab
                    .orders
                    .iter()
                    .find(|o| o.script == script)
                    .and_then(|o| o.ships.get(foe))
                    .map(|f| f.label.clone())
                    .unwrap_or_default();
                if !label.is_empty() && labels.next_if(|x| **x == label).is_some() {
                    self.galaxy_event("LabeledShipKilledInAB", Vec::new(), vec![label]);
                }
                if let Some(to) = to {
                    self.order_rewards(
                        &ArcadeCall {
                            owner: to,
                            ..call.clone()
                        },
                        &[foe],
                    );
                }
            }
            for label in labels {
                self.galaxy_event("LabeledShipKilledInAB", Vec::new(), vec![label.clone()]);
            }
        }
    }

    pub fn arcade_result(&mut self, call: &ArcadeCall, r: &ArcadeResult) {
        self.arcade_node_result(call, r);
        self.ai.ab.player_mods.clear();
    }

    /// Победа в узле не завершает перелёт. Корабли сохраняют множители до выхода с карты.
    pub fn arcade_node_result(&mut self, call: &ArcadeCall, r: &ArcadeResult) {
        let day = self.day as i32;
        let to = if r.versus { r.winner } else { Some(call.owner) };
        self.arcade_loot(call, r);
        // Погибший в мире, пока шёл бой, второй раз не гибнет: иначе пропадала запись о его капсуле. Его корабль уже у места
        // воскрешения, и корпус, положение и скрипты выхода из дыры бой не меняет.
        let dead = self.arcade_fallen(call.owner);
        self.set_arcade_hp(call.owner, r.hull_hp);
        let to = to.filter(|to| !self.arcade_fallen(*to));
        if let Some(s) = to.and_then(|to| self.ships.get_mut(&to)) {
            for a in r.artifacts.iter().rev() {
                s.gear.artifacts.insert(0, a.clone());
            }
            for it in &r.items {
                let mut it = it.clone();
                it.installed = false;
                s.gear.equipment.push(it);
            }
            for (k, n) in r.goods.iter().enumerate() {
                s.ai.cargo[k].count = s.ai.cargo[k].count.saturating_add(*n);
                s.gear.cargo = s.gear.cargo.saturating_add(*n);
            }
        }
        if let Some(s) = self.ships.get_mut(&call.owner).filter(|_| !dead) {
            if !matches!(s.order.kind, OrderKind::Jump | OrderKind::Hole)
                || (s.order.kind == OrderKind::Hole && s.order.state == (-65_536i32) as u32)
            {
                s.hyper = false;
            }
        }
        // Келлер добит: обычно сервер уже сделал это в такте добивания; итог боя повторяет — без корабля Келлера ничего.
        if r.keller_killed {
            self.keller_arcade_killed(call.owner);
        }
        if !r.alive && !dead {
            self.player_death(call.owner);
        }
        self.refresh_ship_measures(call.owner);
        if r.alive
            && !dead
            && call.hole.is_some()
            && let Some(ship) = self.ships.get(&call.owner)
        {
            self.player_launch(call.owner, ship.star, 3, None);
        }
        let Some(script) = self.call_script(call) else {
            return;
        };
        if r.alive {
            for (label, hp, max) in &r.survived {
                self.ai.events.push(crate::aidata::GalaxyEvent {
                    texts: vec![label.clone()],
                    kind: "LabeledShipSurvivedInAB".to_string(),
                    day,
                    data: vec![*hp, *max],
                });
            }
        }
        if let Some(i) = self.ai.ab.orders.iter().position(|o| o.script == script) {
            self.ai.ab.orders.remove(i);
        }
        self.last_request = Some(script);
        self.set_ab_status(script, 2);
        let old = self.script_speaker.replace(call.owner);
        self.run_script_turn(script);
        self.script_speaker = old;
        // Код суток не тронул `GABStatus` — он становится 0.
        if self.ab_status(script) == Some(2) {
            self.set_ab_status(script, 0);
        }
    }

    /// `GABStatus` скрипта номер `script`.
    pub fn ab_status(&self, script: usize) -> Option<i32> {
        let rec = self.ai.scripts.scripts.get(script)?;
        rec.init_vars
            .iter()
            .chain(rec.turn_vars.iter())
            .find(|x| x.name == "GABStatus")
            .map(|x| x.value.as_i64() as i32)
    }

    /// Заявка снята без боя (нет данных игры или арены): у заказа скрипта — заказ снимается, `GABStatus` := 0.
    pub fn arcade_skip(&mut self, call: &ArcadeCall) {
        self.ai.ab.player_mods.clear();
        if let Some(script) = self.call_script(call) {
            self.ai.ab.orders.retain(|o| o.script != script);
            self.set_ab_status(script, 0);
        }
    }

    /// `GABStatus` скрипта номер `script`.
    pub(crate) fn set_ab_status(&mut self, script: usize, v: i32) {
        // При вызове API Host::call_vars возвращает локальные переменные в запись скрипта.
        if let Some(status) = self
            .ai
            .scripts
            .scripts
            .get_mut(script)
            .and_then(|rec| rec.init_vars.iter_mut().find(|var| var.name == "GABStatus"))
        {
            status.value = mv_script::Value::Int(v);
            self.status_deferred
                .retain(|(owner, key, _)| *owner != script || key != "GABStatus");
        } else {
            self.set_script_status(script, "GABStatus", v);
        }
    }

    /// Переменная ответа экрана скрипта `name` := `v`.
    /// Во время вызова API Host::call_vars возвращает переменные инициализации в мир.
    /// Запись откладывается только для ещё не возвращённой переменной исполняемого блока.
    pub(crate) fn set_script_status(&mut self, script: usize, name: &str, v: i32) {
        if let Some(rec) = self.ai.scripts.scripts.get_mut(script)
            && let Some(x) = rec
                .init_vars
                .iter_mut()
                .chain(rec.turn_vars.iter_mut())
                .find(|x| x.name == name)
        {
            x.value = mv_script::Value::Int(v);
        } else if self.script_running.contains(&script) {
            self.status_deferred.push((script, name.to_string(), v));
        }
    }
}
