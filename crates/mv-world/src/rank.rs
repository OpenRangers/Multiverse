use crate::ai::rng::ShipRng;
use crate::ai::view::{LABEL_DOMINATOR, LABEL_PIRATE, SIDE_DOMINATORS};
use crate::custom_weapons::{
    COALITION, FREE, NODES, NOT_SOLD, PIRATE as PIRATE_GUNS, Pool, race_access,
};
use crate::econ::remap;
use crate::model::*;
use crate::talk::yellow;

/// Пороги очков до следующего звания 0…6; у звания 7 порога нет.
pub const THRESHOLDS: [u32; 7] = [100, 250, 450, 700, 1000, 1500, 2000];
/// Ключи званий 0…7 (`Rank.<ключ>.Name`, `FormRuins.WB.<ключ>.*`).
pub const RANK_KEYS: [&str; 8] = [
    "Rookie",
    "Cadet",
    "Pilot",
    "Wingman",
    "Leader",
    "Ace",
    "Commander",
    "Admiral",
];
/// Очки звания за доминатора вида 0…7.
pub const DOMINATOR_POINTS: [u32; 8] = [250, 48, 24, 12, 6, 3, 60, 1];
/// Очки за пирата и рейнджера пиратской карьеры и за освобождение системы.
pub const PIRATE_POINTS: u32 = 10;
pub const LIBERATION_POINTS: u32 = 30;

/// «Не хватает» до следующего звания: порог − очки; у звания 7 — 0.
pub fn need_points(s: &Ship) -> u32 {
    crate::balance::Rank::default().need_points(s)
}

/// Прибавка очков звания: `очки += min(П, не хватает)`; пират клана (владелец 7) очков коалиции не
/// получает. `true` — до прибавки не хватало, а теперь можно повыситься (повод для «пора на базу»).
pub fn add_rank_points(s: &mut Ship, p: u32) -> bool {
    crate::balance::Rank::default().add_rank_points(s, p)
}

/// Пиратских очков до следующего пиратского звания (пороги [`PIRATE_THRESHOLDS`]); 0 — набраны или звание 7.
pub fn pirate_need(s: &Ship) -> u32 {
    crate::balance::Rank::default().pirate_need(s)
}

/// «Можно повыситься»: звание < 7 и очки набраны; то же условие у «+» на экране корабля.
pub fn can_promote(s: &Ship) -> bool {
    crate::balance::Rank::default().can_promote(s)
}

/// Уровень орудия-подарка по новому званию `r`: `Round(remap(Round(remap(r; 0 → 1, 7 → 5)); 1 → 3, 5 → 8))`.
pub fn gift_weapon_level(r: u8) -> i32 {
    gift_weapon_level_with(&Default::default(), r)
}
fn gift_weapon_level_with(rules: &crate::balance::Balance, r: u8) -> i32 {
    let a = remap(f64::from(r), 0.0, 7.0, 1.0, rules.deployment.steps).round_ties_even();
    remap(
        a,
        1.0,
        rules.deployment.steps,
        rules.deployment.gift_min,
        rules.deployment.gift_max,
    )
    .round_ties_even() as i32
}

/// Уровень снаряжения-подарка: `Round(remap(r; 0 → 3, 7 → 8))`, зажат в 1…8.
pub fn gift_gear_level(r: u8) -> i32 {
    gift_gear_level_with(&Default::default(), r)
}
fn gift_gear_level_with(rules: &crate::balance::Balance, r: u8) -> i32 {
    (remap(
        f64::from(r),
        0.0,
        7.0,
        rules.deployment.gift_min,
        rules.deployment.gift_max,
    )
    .round_ties_even() as i32)
        .clamp(1, 8)
}

/// Орудие-подарок: кандидаты 1…18 и свои орудия модов с доступностью из {0, 1, доступность владельца станции} и уровнем в
/// `[Т, min(Т + 2, 8)]` — `К[з1' mod |К|]`; нет — допущенное с наименьшим отступом уровня от отрезка (при равном —
/// первое по номеру); нет и его — орудие 1.
pub fn gift_weapon(owner: u8, tech: i32, z: u32) -> u8 {
    let levels = &crate::ai::shop::WEAPON_LEVEL;
    gift_weapon_with(
        &Default::default(),
        Pool {
            levels,
            custom: &[],
        },
        owner,
        tech,
        z,
    )
}
fn gift_weapon_with(
    rules: &crate::balance::Balance,
    pool: Pool,
    owner: u8,
    tech: i32,
    z: u32,
) -> u8 {
    let own = match owner {
        0..=4 => race_access(owner.into()),
        5 => NODES,
        6 => NOT_SOLD,
        _ => PIRATE_GUNS,
    };
    let hi = (tech + rules.deployment.above).min(8);
    pool.pick(FREE | COALITION | own, tech, hi, z)
}

/// Карьеры: торговец, пират, воин.
pub const TRADER: usize = 0;
pub const PIRATE: usize = 1;
pub const WARRIOR: usize = 2;
/// Пороги пиратских очков до следующего пиратского звания 0…6; у звания 7 прибавки нет.
pub const PIRATE_THRESHOLDS: [u32; 7] = [100, 250, 450, 700, 1000, 1500, 3000];

/// Прибавка активности карьеры `k`: 0…100 — прибавка, иначе 100.
pub fn add_activity(s: &mut Ship, k: usize, n: u8) {
    if let Some(a) = s.ai.activity.get_mut(k) {
        *a = a.saturating_add(n).min(100);
    }
}

/// Прибавка пиратских очков: `очки += min(П, порог − очки)`, сверх порога не копится.
pub fn add_pirate_points(s: &mut Ship, p: u32) {
    crate::balance::Rank::default().add_pirate_points(s, p)
}

impl crate::balance::Rank {
    pub fn need_points(&self, s: &Ship) -> u32 {
        self.thresholds
            .get(usize::from(s.ai.rank))
            .map_or(0, |t| t.saturating_sub(s.ai.rank_points))
    }
    pub fn pirate_need(&self, s: &Ship) -> u32 {
        self.pirate_thresholds
            .get(usize::from(s.ai.pirate_rank))
            .map_or(0, |t| t.saturating_sub(s.ai.pirate_points))
    }
    pub fn can_promote(&self, s: &Ship) -> bool {
        s.ai.rank < 7 && self.need_points(s) == 0
    }
    pub fn add_rank_points(&self, s: &mut Ship, p: u32) -> bool {
        if s.owner == 7 {
            return false;
        }
        let need = self.need_points(s);
        s.ai.rank_points += p.min(need);
        need > 0 && self.can_promote(s)
    }
    /// Очки лидеру убийцы: владелец не проверяется — их получает и пират клана.
    pub fn add_leader_points(&self, s: &mut Ship, p: u32) {
        s.ai.rank_points += p.min(self.need_points(s));
    }
    pub fn add_pirate_points(&self, s: &mut Ship, p: u32) {
        let cap = self
            .pirate_thresholds
            .get(usize::from(s.ai.pirate_rank))
            .copied()
            .unwrap_or(0);
        s.ai.pirate_points += p.min(cap.saturating_sub(s.ai.pirate_points));
    }
}

/// Очки звания за убийство жертвы `v` рейнджером или нет: доминатор — по виду, пират — 10,
/// рейнджер пиратской карьеры (убийца — рейнджер) — 10, жертва своей фракции любого вида — 10; прочие — нет.
pub fn kill_points(v: &Ship, killer_ranger: bool) -> u32 {
    kill_points_with(v, killer_ranger, &Default::default())
}

pub(crate) fn kill_points_with(v: &Ship, killer_ranger: bool, cfg: &crate::balance::Rank) -> u32 {
    if v.ai.standing == 9 {
        return cfg.pirate_points;
    }
    if v.look.label == LABEL_DOMINATOR {
        let kind = v.look.dominator.map_or(0, |d| usize::from(d.0.min(7)));
        return cfg.dominator_points[kind];
    }
    if v.look.label == LABEL_PIRATE {
        return cfg.pirate_points;
    }
    if killer_ranger && crate::death::is_ranger(v) && crate::gov::main_career(v) == "Pirate" {
        return cfg.pirate_points;
    }
    0
}

impl World {
    /// Имя звания `rank` (`Rank.<ключ>.Name`).
    /// Имя пиратского звания `r` 0…7 — `RankPirate.<ключ>.Name`; нет текста — ключ.
    pub fn pirate_rank_name(&self, r: u8) -> String {
        const KEYS: [&str; 8] = [
            "Noobie", "Kid", "Rader", "Skipper", "Rough", "Ataman", "Khan", "Baron",
        ];
        let key = KEYS[usize::from(r.min(7))];
        self.ai
            .texts
            .get(&format!("RankPirate.{key}.Name"))
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }

    pub fn rank_name(&self, rank: u8) -> String {
        let key = RANK_KEYS[usize::from(rank.min(7))];
        self.ai
            .texts
            .get(&format!("Rank.{key}.Name"))
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }

    /// Повышение при входе в разговор на военной базе `st`: звезда не под доминаторами, игрок не пират,
    /// звание < 7 и очки набраны — звание +1, очки 0; текст `FormRuins.WB.<новый ключ>.NewRank` (`<PredPoints>` — порог
    /// прежнего). `None` — повышения нет.
    pub(crate) fn wb_promote(&mut self, sid: ShipId, st: ShipId) -> Option<String> {
        let station = self.ships.get(&st)?;
        if self.station_kind(st) != "WB"
            || self
                .stars
                .get(&station.star)
                .is_some_and(|z| z.ai.control[0] == SIDE_DOMINATORS)
        {
            return None;
        }
        let s = self.ships.get_mut(&sid)?;
        if s.owner == 7 || s.ai.rank >= 7 || self.rules.balance.rank.need_points(s) > 0 {
            return None;
        }
        let pred = self.rules.balance.rank.thresholds[usize::from(s.ai.rank)];
        s.ai.rank += 1;
        s.ai.rank_points = 0;
        let r = s.ai.rank;
        let key = RANK_KEYS[usize::from(r)];
        // Звание 7 — сначала микромодуль, затем подарок (п. 4); оба — в трюм, в конец.
        let module = if r == self.rules.balance.deployment.amplifier {
            self.rules
                .shop
                .modules
                .iter()
                .position(|m| m.custom_tag == "AkrinAmplifier")
                .or_else(|| {
                    let station = &self.ships[&st];
                    let control = self
                        .stars
                        .get(&station.star)
                        .map_or(crate::ai::view::SIDE_COALITION, |star| star.ai.control[0]);
                    let owners = crate::ai::ranger::station_owners(station.ai.standing, control);
                    crate::shopdata::pick_module_by_with(
                        &self.rules.balance.stock,
                        &self.rules.shop.modules,
                        (self.ai.seed as u32).wrapping_add(self.day),
                        1,
                        self.rules.balance.deployment.module,
                        |m| {
                            owners
                                .clone()
                                .is_none_or(|mut range| range.any(|owner| m.base_fits(owner)))
                        },
                    )
                })
                .map(|pos| self.module_item(pos, 6))
        } else {
            None
        };
        let gift = self.rank_gift(st, r);
        let names = (
            module
                .as_ref()
                .map(|m| self.item_name(m))
                .unwrap_or_default(),
            gift.as_ref().map(|g| self.item_name(g)).unwrap_or_default(),
        );
        if let Some(s) = self.ships.get_mut(&sid) {
            s.gear.equipment.extend(module.into_iter().chain(gift));
        }
        // Награда за звание показателей не пересчитывает.
        self.keep_measures = true;
        Some(
            self.lines(&format!("FormRuins.WB.{key}.NewRank"))
                .replace("<PredPoints>", &yellow(&pred.to_string()))
                .replace("<MMName>", &yellow(&names.0))
                .replace("<ItemName>", &yellow(&names.1)),
        )
    }

    /// Подарок при повышении до звания `r` на военной базе `st`: `з1 = (N div 50) · (id станции · (r + 11))`,
    /// `p = I[1, 100]` по `з1` (шаг ГПСЧ кораблей); `p > 70` — орудие [`gift_weapon`] по `з1'`, иначе снаряжение
    /// `43 + S(0, 6, з1')`; вес `I[Round(В · 0,7), Round(В · 1,5)]` по `з2 = (N div 33) · (id станции · (r + 17))`, `В` —
    /// `AverageSize` вида; уровень по званию; владелец — владелец станции; предмет новый, состояние 100 %.
    pub(crate) fn rank_gift(&mut self, st: ShipId, r: u8) -> Option<GearItem> {
        let owner = self.ships.get(&st)?.owner.clamp(0, 7) as u8;
        let n = self.day;
        let rr = u32::from(r);
        let mut g1 = ShipRng(
            (n / self.rules.balance.deployment.gift_period).wrapping_mul(st.wrapping_mul(rr + 11)),
        );
        let p = g1.int(1, 100);
        let z1 = g1.0;
        let mut g2 = ShipRng(
            (n / self.rules.balance.deployment.gift_type).wrapping_mul(st.wrapping_mul(rr + 17)),
        );
        let tables = &self.rules.shop;
        let avg = |key: &str, d: f64| tables.item_avg_size.get(key).copied().unwrap_or(d);
        let (kind, weapon, base, level) = if p > self.rules.balance.rank.gear_chance {
            let k = gift_weapon_with(
                &self.rules.balance,
                self.weapon_pool(),
                owner,
                crate::shopdata::tech_level(self),
                z1,
            );
            (
                crate::ai::shop::OFFER_WEAPON,
                k,
                self.weapon_avg_size(k),
                gift_weapon_level_with(&self.rules.balance, r),
            )
        } else {
            let i = (z1 % 7) as usize;
            (
                43 + i as u8,
                0,
                avg(crate::ai::shop::GEAR_BLOCKS[i], 40.0),
                gift_gear_level_with(&self.rules.balance, r),
            )
        };
        let size = g2.int(
            (base * self.rules.balance.rank.gift_size).round_ties_even() as i32,
            (base * self.rules.balance.rank.gift_size_max).round_ties_even() as i32,
        );
        let id = self.take_item_id();
        let mut it = self.new_gear(kind, weapon, level, size, owner, id);
        it.condition = 100.0;
        it.installed = false;
        Some(it)
    }

    /// «Пора на военную базу»: игроку — пузырь вида 0 `GalaxyNews.WB.NewRank` (вариант по `зерно корабля · (N div
    /// 10)`), `<Rank>` — имя следующего звания; после разгрома коалиции — нет; тот же текст уже в очереди — второго нет.
    pub(crate) fn rank_ready_message(&mut self, sid: ShipId) {
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        if !(s.human || s.player.is_some()) || self.coalition_beaten() {
            return;
        }
        let z = s
            .seed
            .wrapping_mul(self.day / self.rules.balance.voyage.ready);
        let next = self.rank_name(s.ai.rank + 1);
        let text = self.news_text_z("GalaxyNews.WB.NewRank", z, &[("Rank", next)]);
        self.upsert_message(sid, "", 0, self.day as i32, text);
    }

    /// Справка «Когда я получу звание»: `<NextRank>`,
    /// `<NeedPoints>`, классы доминаторов `<NameK>` (`ShipType.Dominator.Blazer.K`) и их очки `<RankPointsForKK>`, за
    /// освобождение системы и за пирата.
    pub(crate) fn next_rank_text(&self, sid: ShipId) -> String {
        let Some(s) = self.ships.get(&sid) else {
            return String::new();
        };
        let mut t = self
            .lines("FormRuins.WB.NextRank.WBAnswer")
            .replace("<NextRank>", &self.rank_name(s.ai.rank + 1))
            .replace(
                "<NeedPoints>",
                &self.rules.balance.rank.need_points(s).to_string(),
            )
            .replace(
                "<RankPointsForLiberationSystem>",
                &self.rules.balance.rank.liberation_points.to_string(),
            )
            .replace("<RankPointsForDeadPiratesInGiperSpace>", "2")
            .replace(
                "<RankPointsForDeadPirates>",
                &self.rules.balance.rank.pirate_points.to_string(),
            );
        for (k, points) in self
            .rules
            .balance
            .rank
            .dominator_points
            .iter()
            .enumerate()
            .skip(1)
        {
            let name = self
                .ai
                .texts
                .get(&format!("ShipType.Dominator.Blazer.{k}"))
                .cloned()
                .unwrap_or_default();
            t = t
                .replace(&format!("<Name{k}>"), &name)
                .replace(&format!("<RankPointsForK{k}>"), &points.to_string());
        }
        t
    }
}
