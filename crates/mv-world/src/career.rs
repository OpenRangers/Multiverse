use crate::ai::rng::ShipRng;

/// Запись здоровья «Торговая маркировка».
const TRADE_MARK: usize = 22;
use crate::model::*;
use crate::path::r24;
use crate::rank::{PIRATE, TRADER, WARRIOR, add_activity};
use crate::speed::{lerp_clamped, round_even};

/// Новости о выдающихся по карьерам.
const NEWS: [(u8, &str); 3] = [
    (38, "GalaxyNews.EminentRangers.EminentTrader"),
    (39, "GalaxyNews.EminentRangers.EminentPirate"),
    (37, "GalaxyNews.EminentRangers.EminentWarrior"),
];

/// `Десятки`: округлить и отбросить единицы.
pub fn tens(x: f64) -> i64 {
    round_even(x) as i64 / 10 * 10
}

/// `δ = min(8, a′) div 2`, `a′` — `a`, округлённое вверх до чётного.
pub fn delta(a: u8) -> u8 {
    delta_with(&Default::default(), a)
}
fn delta_with(rules: &crate::balance::Balance, a: u8) -> u8 {
    let even = u16::from(a) + u16::from(a & 1);
    (even.min(rules.success.activity) / 2) as u8
}

/// Сдвиг карьеры `k` на `d`: главная `+d`, не выше 100; убавка двух других —
/// вся `d` (при сумме трёх карьер меньше 100 — только избыток над 100), не больше их суммы, хотя бы главная и упёрлась в
/// 100. Доли пропорциональны и округляются каждая отдельно к чётному, действия — одинарной точности; лишнее снимается с
/// доли большей, недостача добавляется доле меньшей. Сейв «Монтера»: 62/6/32 → 64/6/30 → 62/6/32.
pub fn shift_career(c: &mut [u8; 3], k: usize, d: u8) {
    let (old, d) = (i64::from(c[k]), i64::from(d));
    let (i, j) = match k {
        TRADER => (PIRATE, WARRIOR),
        PIRATE => (TRADER, WARRIOR),
        _ => (TRADER, PIRATE),
    };
    let sum = i64::from(c[i]) + i64::from(c[j]);
    let cut = if old + sum >= 100 {
        d
    } else {
        (old + sum + d - 100).max(0)
    }
    .min(sum);
    c[k] = (old + d).min(100) as u8;
    if cut <= 0 {
        return;
    }
    // Меньшая и большая из двух; при равенстве меньшая — вторая.
    let (lo, hi) = if c[i] >= c[j] { (j, i) } else { (i, j) };
    let (small, big) = (i64::from(c[lo]), i64::from(c[hi]));
    let part = r24(cut as f64 / sum as f64);
    let mut from_small = round_even(r24(part * small as f64)) as i64;
    let mut from_big = round_even(r24(part * big as f64)) as i64;
    if from_small + from_big > cut {
        from_big -= 1;
        if from_small + from_big < cut {
            from_small += 1;
        }
    } else if from_small + from_big < cut {
        from_small += 1;
    }
    let (small, big) = if from_small > small {
        (0, sum - cut)
    } else if from_big > big {
        (sum - cut, 0)
    } else {
        (small - from_small, big - from_big)
    };
    c[lo] = small as u8;
    c[hi] = big as u8;
}

/// Множитель торгового опыта для товаров 0…7.
pub(crate) const T_GOODS: [f64; 8] = [1.654, 2.038, 2.722, 3.0, 2.0, 1.833, 2.5, 1.833];
fn to_i32(x: i64) -> i32 {
    x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Продажа игроком `n` штук товара `k` по цене `price`: по учёту покупок (3-е и 4-е числа трюма)
/// — прибыль; убыток копится в балансе потерь, прибыль его гасит; пирату клана с запрещённого товара (`smuggle`) —
/// доход с контрабанды и пиратское очко с каждых полных 3 000; торговый опыт копится до разбора активности; прибыль
/// после зачёта — торговая активность +2. `k_trade` — множитель уровня сложности «торговля».
pub fn sell_exp(s: &mut Ship, k: usize, n: u32, price: i64, smuggle: bool, k_trade: f64) {
    sell_exp_with(s, k, n, price, smuggle, k_trade, &Default::default())
}

pub fn sell_exp_with(
    s: &mut Ship,
    k: usize,
    n: u32,
    price: i64,
    smuggle: bool,
    k_trade: f64,
    balance: &crate::balance::Balance,
) {
    let Some(&crate::CargoSlot {
        bought, paid: sum, ..
    }) = s.ai.cargo.get(k)
    else {
        return;
    };
    if bought == 0 {
        return;
    }
    let m = bought.min(n);
    let unit = round_even(f64::from(sum) / f64::from(bought)) as i64;
    let diff = price - unit;
    let mut profit = diff * i64::from(m);
    if profit < 0 {
        s.ai.trade[0] = to_i32(i64::from(s.ai.trade[0]) - profit);
    } else {
        if smuggle {
            let total = i64::from(s.ai.trade[2]) + profit;
            s.ai.trade[2] = to_i32(total % balance.economy.smuggle_point);
            let pts = total / balance.economy.smuggle_point;
            if pts > 0 {
                balance
                    .rank
                    .add_pirate_points(s, pts.min(i64::from(u32::MAX)) as u32);
            }
        }
        let loss = i64::from(s.ai.trade[0]);
        if loss > 0 {
            let used = loss.min(profit);
            s.ai.trade[0] = to_i32(loss - used);
            profit -= used;
        }
        let pieces = if diff > 0 { profit / diff } else { 0 };
        let f = balance.economy.trade_gain
            * k_trade
            * f64::from(s.ai.career[TRADER].saturating_sub(balance.economy.trade_threshold));
        let share = (diff as f64 * balance.economy.trade_factor[k] / price as f64).min(1.0);
        let exp = (pieces as f64 * f * balance.economy.base[k].2 * share).floor() as i64;
        s.ai.trade[1] = to_i32(i64::from(s.ai.trade[1]) + exp);
        if profit > 0 {
            add_activity(s, TRADER, balance.economy.trade_step);
        }
    }
    let c = &mut s.ai.cargo[k];
    let dec = round_even(f64::from(c.paid) / f64::from(c.bought) * f64::from(m)) as u32;
    c.paid = c.paid.saturating_sub(dec);
    c.bought -= m;
}

/// Опыт `+n` (отрицательный — снять, не ниже 0) — оба счётчика опыта.
fn add_exp(s: &mut Ship, n: i64) {
    s.ai.exp = (s.ai.exp + n).max(0);
    s.ai.free_exp = (s.ai.free_exp + n).max(0);
}

impl World {
    /// Разбор активности игроков: раз в сутки, в конце суток галактики, по порядку списка
    /// рейнджеров, затем игроки вне списка. NPC-рейнджеры разбираются в своих сутках ([`Self::careers_star`]).
    pub(crate) fn careers_day(&mut self) {
        let mut ids: Vec<ShipId> = self
            .ai
            .ranger_ids
            .iter()
            .copied()
            .filter(|id| self.ships.get(id).is_some_and(|s| self.is_player_ship(s)))
            .collect();
        for p in self.players.values() {
            if !ids.contains(&p.ship) {
                ids.push(p.ship);
            }
        }
        for id in ids {
            self.career_analysis(id);
        }
    }

    /// Разбор активности NPC-рейнджеров звезды `sid` в начале их суток: до решений, заданий и дел на планете, у станции и в космосе — опыт за активность прошлых суток. По
    /// порядку списка рейнджеров. `in_turn` — решения звезды ведёт наш ИИ: рейнджеру, которого ведёт дерево, разбор
    /// делает само решение — после тяг общей части суток, а летящему в гипере — его общая
    /// часть.
    pub(crate) fn careers_star(&mut self, sid: StarId, in_turn: bool) {
        let mut ids: Vec<ShipId> = self
            .ai
            .ranger_ids
            .iter()
            .copied()
            .filter(|id| {
                self.ships.get(id).is_some_and(|s| {
                    s.star == sid && !(in_turn && s.hyper) && !self.is_player_ship(s)
                })
            })
            .collect();
        if in_turn {
            let v = crate::ai::view::View::new(self);
            ids.retain(|id| {
                self.ships
                    .get(id)
                    .is_some_and(|s| s.ai.activity != [0; 3] && !crate::ai::careers_in_turn(&v, s))
            });
        }
        for id in ids {
            self.career_analysis(id);
        }
    }

    /// Разбор активности корабля `sid`.
    pub(crate) fn career_analysis(&mut self, sid: ShipId) {
        let Some(mut s) = self.ships.get(&sid).cloned() else {
            return;
        };
        if s.ai.activity == [0; 3] {
            return;
        }
        let became = self.analyse_activity(&mut s);
        if let Some(x) = self.ships.get_mut(&sid) {
            *x = s;
        }
        self.became_outstanding(sid, became);
    }

    /// Разбор активности на самом корабле `s` (рабочая копия корабля мира): опыт, карьеры, прогресс, тяги; активность :=
    /// 0. Возвращает карьеры, в которых он стал выдающимся, и очки — их записывает в мир [`Self::became_outstanding`].
    pub(crate) fn analyse_activity(&self, s: &mut Ship) -> Vec<(usize, i64)> {
        let sid = s.id;
        let player = self.is_player_ship(s);
        if !player && self.ai.outstanding.contains(&sid) {
            s.ai.activity = [0; 3];
            return Vec::new();
        }
        // «Верхняя половина» — `место < N div 2` строго, `N` — все рейнджеры списка, с исключёнными.
        let (place, total) = self.rating_place_all(sid);
        let upper = place < total / self.rules.balance.success.top;
        let coalition = self.ai.boss_turns.get(13).is_none_or(|d| *d == 0);
        // Множитель «баланса» `k`: 0,7 / 1,0 / 1,2 / 1,5 на 0…3, дальше линейно.
        let k_bal = self.rules.balance.difficulty.event(self.ai.difficulty[7]);
        let mut became: Vec<(usize, i64)> = Vec::new();
        let outstanding = self.ai.outstanding;
        for k in [TRADER, PIRATE, WARRIOR] {
            let a = s.ai.activity[k];
            if a == 0 {
                continue;
            }
            // 1. Торговец: опыт — у игрока весь торговый опыт (он обнуляется), у NPC `Round(remap(a; 1 → 10, 100 → 100))`.
            if k == TRADER {
                let base = if player {
                    i64::from(std::mem::take(&mut s.ai.trade[1]))
                } else {
                    round_even(lerp_clamped(
                        f64::from(a),
                        1.0,
                        self.rules.balance.success.trading_min,
                        100.0,
                        self.rules.balance.success.trading_max,
                    )) as i64
                };
                // Стимулятор «Торговая маркировка» действует — ×1,5.
                let gain = if s.gear.full_effect(TRADE_MARK) {
                    round_even(base as f64 * self.rules.balance.success.mark) as i64
                } else {
                    base
                };
                // Опыт рода «торговля» с делением: у NPC
                // `Round(x / (1 + общий опыт · 10⁻⁶))`, у игрока — по его счётчику торгового опыта.
                crate::death::give_exp(self.rules.balance.aftermath.fade, s, gain, 3, false);
            }
            // 2. Сдвиг карьеры.
            let d = delta_with(&self.rules.balance, a);
            shift_career(&mut s.ai.career, k, d);
            // 3. «Выдающийся».
            if outstanding[k] != sid && upper && !s.ai.unrated && coalition {
                s.ai.advance[k] = s.ai.advance[k]
                    .saturating_add(self.rules.balance.success.advance * d)
                    .min(100);
                if s.ai.advance[k] >= 100 {
                    s.ai.advance[k] = 0;
                    if s.ai.career[k] < self.rules.balance.success.fame {
                        let add = (self.rules.balance.success.fame - s.ai.career[k])
                            / self.rules.balance.success.boost
                            + 1;
                        shift_career(&mut s.ai.career, k, add);
                    }
                    let mut rng = ShipRng(s.ai.rng);
                    let pts = match k {
                        TRADER => tens(
                            f64::from(rng.int(
                                self.rules.balance.success.goods_min,
                                self.rules.balance.success.goods_max,
                            )) / k_bal,
                        ),
                        PIRATE => tens(
                            f64::from(rng.int(
                                self.rules.balance.success.other_min,
                                self.rules.balance.success.other_max,
                            )) * k_bal,
                        ),
                        _ => tens(
                            f64::from(rng.int(
                                self.rules.balance.success.other_min,
                                self.rules.balance.success.other_max,
                            )) / k_bal,
                        ),
                    };
                    s.ai.rng = rng.0;
                    add_exp(s, if k == PIRATE { -pts } else { pts });
                    became.push((k, pts));
                }
            }
        }
        // 4. Все три активности := 0.
        s.ai.activity = [0; 3];
        became
    }

    /// Прочие рейнджеры списка и игроки — у них прогресс карьеры, где `sid` стал выдающимся, падает.
    pub(crate) fn others_in_career(&self, sid: ShipId) -> std::collections::BTreeSet<ShipId> {
        self.ai
            .ranger_ids
            .iter()
            .copied()
            .chain(self.players.values().map(|p| p.ship))
            .filter(|&id| id != sid)
            .collect()
    }

    /// Прогресс карьеры `a` после чужого успеха.
    pub(crate) fn faded_advance(&self, a: u8) -> u8 {
        round_even(f64::from(a) / f64::from(self.rules.balance.success.fade)) as u8
    }

    /// Корабль `sid` стал выдающимся в карьерах `became`: место на галактику, прогресс прочих, новость.
    pub(crate) fn became_outstanding(&mut self, sid: ShipId, became: Vec<(usize, i64)>) {
        let Some(s) = self.ships.get(&sid).filter(|_| !became.is_empty()) else {
            return;
        };
        let player = self.is_player_ship(s);
        let (name, seed) = (s.name.clone(), s.seed);
        for (k, pts) in became {
            self.ai.outstanding[k] = sid;
            // У всех прочих рейнджеров списка, игроков тоже, прогресс этой карьеры делится пополам — по разу у каждого,
            // `Round(прогресс · 0,5)` к чётному.
            for id in self.others_in_career(sid) {
                let Some(a) = self.ships.get(&id).map(|o| o.ai.advance[k]) else {
                    continue;
                };
                let faded = self.faded_advance(a);
                if let Some(o) = self.ships.get_mut(&id) {
                    o.ai.advance[k] = faded;
                }
            }
            let (kind, key) = NEWS[k];
            let off = seed.wrapping_mul(self.day / 10) as i32;
            let subs = [("Name", name.clone()), ("Points", pts.to_string())];
            self.galaxy_news(kind, key, off, &subs, false);
            // Пузырь — только игроку о нём самом, а не всей партии.
            if player && self.day > self.rules.balance.bulletin.first {
                let text = self.news_text(key, off, &subs);
                self.upsert_message(sid, "", 0, self.day as i32, text);
            }
        }
    }
}
