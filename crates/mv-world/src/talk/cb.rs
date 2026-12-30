use super::menu::Sec;
use super::{StationTalk, yellow};
use crate::aidata::{LICENSE_MONEY, LICENSE_TICKS, LICENSE_WAIT};
use crate::model::*;
use crate::money::Size;

/// Срок лицензии, суток: покупка и продление ставят ровно столько.
pub const LICENSE_DAYS: i32 = 365;

/// Пиратские звания по порядку (`RankPirate.<ключ>.Name`).
pub(crate) const PIRATE_RANK_KEYS: [&str; 8] = [
    "Noobie", "Kid", "Rader", "Skipper", "Rough", "Ataman", "Khan", "Baron",
];

/// Сутки гипера перелёта «по очереди» на расстояние `d`:
/// `max(2, round(0,75 · max(2, round(d · 0,1) + 1)))`.
pub fn shuffle_days(d: f64) -> u32 {
    shuffle_days_with(&Default::default(), d)
}
pub(crate) fn shuffle_days_with(rules: &crate::balance::Balance, d: f64) -> u32 {
    let inner = ((d * rules.station_service.travel).round_ties_even() as i64 + 1)
        .max(rules.station_service.minimum);
    ((rules.station_service.days * inner as f64).round_ties_even() as i64)
        .max(rules.station_service.minimum) as u32
}

pub(super) enum BaseTrip {
    Shuffle,
    Relocate,
    Assault(bool),
}

impl World {
    /// Список целей и подтверждение проверяют одни условия: другой игрок
    /// мог уже заказать перелёт базы, пока первый читал список.
    pub(super) fn trip_refusal(&self, sid: ShipId, base: &Ship, trip: BaseTrip) -> Option<String> {
        if self.stars.get(&base.star).is_some_and(|x| x.ai.battle) {
            return Some(self.lines("FormRuins.CB.GenericRefuseBattle"));
        }
        if base.hyper {
            return Some(self.lines("FormRuins.CB.ShuffleTeleport.CBNoInHyper"));
        }
        let service = &self.rules.balance.station_service;
        let op = &self.rules.balance.operations;
        let (name, rank, credit, age) = match trip {
            BaseTrip::Shuffle => ("ShuffleTeleport", service.rank, service.credit, service.age),
            BaseTrip::Relocate => ("WarPlans.Relocate", op.relocate_rank, op.credit, op.age),
            BaseTrip::Assault(true) => {
                ("WarPlans.Assault", op.dominator_rank, op.dominator, op.age)
            }
            BaseTrip::Assault(false) => {
                ("WarPlans.Assault", op.coalition_rank, op.coalition, op.age)
            }
        };
        let key = |n: &str| format!("FormRuins.CB.{name}.{n}");
        if let Some(t) = self.cb_credit(sid, rank, credit, &key("CBRefusePrefix")) {
            return Some(t);
        }
        if base.ai.station_fly_to.0 != 0
            || base.order.kind == OrderKind::Teleport
            || super::special::under_script(self, base)
        {
            return Some(self.lines("FormRuins.CB.GenericRefuseHaveOtherPlans"));
        }
        (base.ai.station_age < age).then(|| self.lines(&key("CBNoEnergy")))
    }

    /// Кредит пиратских услуг базы для услуги с нужным званием `r` и «стоимостью» `c`: `None` — можно; иначе
    /// текст отказа (префикс услуги, пробел и `GenericRefuseNeedRank` / `NeedPoints` / `NeedLicense`).
    pub(super) fn cb_credit(&self, sid: ShipId, r: u8, c: f64, prefix: &str) -> Option<String> {
        let s = self.ships.get(&sid)?;
        let k = |n: &str| self.lines(&format!("FormRuins.CB.{n}"));
        let pre = self.lines(prefix);
        if s.ai.pirate_rank < r {
            let name = self.lines(&format!(
                "RankPirate.{}.Name",
                PIRATE_RANK_KEYS[usize::from(r.min(7))]
            ));
            return Some(format!(
                "{pre} {}",
                k("GenericRefuseNeedRank").replace("<PirateRank>", &yellow(&name))
            ));
        }
        let need = f64::from(self.ai.avg_capital) * c / self.rules.balance.station_service.capital;
        if need > f64::from(s.ai.policies[LICENSE_MONEY])
            && s.ai.pirate_rank < self.rules.balance.station_service.exempt
        {
            let key = if s.pirate_licensed() {
                "GenericRefuseNeedPoints"
            } else {
                "GenericRefuseNeedLicense"
            };
            return Some(format!("{pre} {}", k(key)));
        }
        None
    }

    /// Расход кредита при оплате услуги: `деньги := max(0, Round((деньги − К · c / 600) · 0,85))`.
    pub(super) fn cb_credit_spend(&mut self, sid: ShipId, c: f64) {
        let need = f64::from(self.ai.avg_capital) * c / self.rules.balance.station_service.capital;
        if let Some(s) = self.ships.get_mut(&sid) {
            let m = &mut s.ai.policies[LICENSE_MONEY];
            *m = ((f64::from(*m) - need) * self.rules.balance.station_service.remainder)
                .round_ties_even()
                .max(0.0) as i32;
        }
    }

    /// Звёзды перелёта «по очереди» с базы `st` для игрока `sid`: 4 тяги `I[0, звёзд − 1]` по состоянию
    /// `зерно станции + N div 31 + зерно звезды игрока`; годна не своя звезда видимого созвездия, не 20-го (пока
    /// коалиция не разгромлена); повтор — «выпала» +1. Итог по порядку выпадения: (звезда, цена, расстояние).
    pub fn shuffle_offer(&self, sid: ShipId, st: ShipId) -> Vec<(StarId, i64, f64)> {
        let (Some(s), Some(base)) = (self.ships.get(&sid), self.ships.get(&st)) else {
            return Vec::new();
        };
        let here = s.star;
        let star_seed = self.stars.get(&here).map_or(0, |x| x.seed as u32);
        let mut rng = crate::ai::rng::ShipRng(
            base.seed
                .wrapping_add(self.day / self.rules.balance.station_service.period)
                .wrapping_add(star_seed),
        );
        let ids: Vec<StarId> = self.stars.keys().copied().collect();
        let coalition_down = self.ai.boss_turns.get(13).is_some_and(|d| *d != 0);
        let mut hits: Vec<(StarId, u32)> = Vec::new();
        for _ in 0..self.rules.balance.station_service.attempts {
            let i = rng.int(0, ids.len() as i32 - 1);
            let Some(&id) = ids.get(i as usize) else {
                continue;
            };
            let c = self.stars.get(&id).map_or(0, |x| x.ai.constellation);
            let visible = self.sector_open_for(Some(sid), c);
            if id == here || !visible || (c == 20 && !coalition_down) {
                continue;
            }
            match hits.iter_mut().find(|h| h.0 == id) {
                Some(h) => h.1 += 1,
                None => hits.push((id, 1)),
            }
        }
        let huge = self.galaxy_money(Size::Huge, 2) as f64;
        let d = self.pirate_discount(s);
        hits.into_iter()
            .map(|(id, n)| {
                let dist = self.star_dist(here, id).unwrap_or(0.0);
                let p = (huge / f64::from(n) * dist * dist
                    / self.rules.balance.station_service.spread
                    * (100 - d) as f64
                    / 100.0)
                    .round_ties_even();
                (id, (p as i64).min(100_000_000), dist)
            })
            .collect()
    }

    /// Перелёт «по очереди»: предложение с отказами, список звёзд, выбор, подтверждение; пока звезда
    /// назначена — «отменить полёт».
    pub(super) fn shuffle_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let key = |n: &str| format!("FormRuins.CB.ShuffleTeleport.{n}");
        let cont = self.lines("FormRuins.I_Continue");
        let menu = |w: &World, text: String| StationTalk {
            station: st,
            text: w.fill(sid, st, &text),
            answers: vec![w.section_line(0, &cont, Some(Sec::Menu))],
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        };
        let talk = |w: &World, text: String, answers| StationTalk {
            station: st,
            text: w.fill(sid, st, &text),
            answers,
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        };
        let money = i64::from(self.ships.get(&sid)?.ai.money);
        let route = self.ships.get(&sid)?.ai.route_star;
        if matches!(sec, Sec::Shuffle | Sec::ShufflePick(_) | Sec::ShuffleYes(_)) {
            if route != 0 {
                return None;
            }
            if let Some(t) = self.trip_refusal(sid, self.ships.get(&st)?, BaseTrip::Shuffle) {
                return Some(menu(self, t));
            }
        }
        match sec {
            Sec::Shuffle => {
                let offer = self.shuffle_offer(sid, st);
                if offer.is_empty() {
                    return Some(menu(self, self.lines(&key("CBNoPath"))));
                }
                let mut text = self.lines(&key("CBChoseDestination"));
                let mut answers = Vec::new();
                for (n, (id, cost, dist)) in offer.iter().enumerate() {
                    let name = yellow(&self.star_name(*id));
                    let row = self
                        .lines(&key("ToList"))
                        .replace("<ToStar>", &name)
                        .replace("<Cost>", &crate::talk::yellow(&cost.to_string()))
                        .replace("<Dist>", &super::number(dist.round_ties_even() as i64));
                    text.push_str(&format!("\r\n{}) {row}", n + 1));
                    let pick = self
                        .lines(&key("ToStar"))
                        .replace("<ToStar>", &name)
                        .replace("<Cost>", &crate::talk::yellow(&cost.to_string()));
                    let act = (money >= *cost).then_some(Sec::ShufflePick(*id));
                    answers.push(self.section_line(answers.len() as u32, &pick, act));
                }
                let no = self.lines(&key("Refuse"));
                answers.push(self.section_line(
                    answers.len() as u32,
                    &no,
                    Some(Sec::ShuffleRefuse),
                ));
                Some(talk(self, text, answers))
            }
            Sec::ShufflePick(id) => {
                let &(_, cost, _) = self.shuffle_offer(sid, st).iter().find(|o| o.0 == *id)?;
                let name = yellow(&self.star_name(*id));
                let text = self
                    .lines(&key("CBConfirmation"))
                    .replace("<ToStar>", &name)
                    .replace("<Cost>", &crate::talk::yellow(&cost.to_string()));
                let answers = vec![
                    self.section_line(0, &self.lines(&key("Confirm")), Some(Sec::ShuffleYes(*id))),
                    self.section_line(
                        1,
                        &self.lines(&key("NoConfirm")),
                        Some(Sec::ShuffleNoConfirm),
                    ),
                ];
                Some(talk(self, text, answers))
            }
            Sec::ShuffleYes(id) => {
                let offer = self.shuffle_offer(sid, st);
                let &(_, cost, _) = offer.iter().find(|o| o.0 == *id)?;
                if money < cost {
                    return None;
                }
                if let Some(s) = self.ships.get_mut(&sid) {
                    s.ai.money = (money - cost).max(0) as u32;
                    s.ai.route_star = *id;
                }
                self.cb_credit_spend(sid, self.rules.balance.station_service.credit);
                if let Some(b) = self.ships.get_mut(&st) {
                    b.ai.station_age = (b.ai.station_age - self.rules.balance.station_service.age)
                        .div_euclid(self.rules.balance.station_service.age_div);
                }
                self.station_sound(sid, "Sound.Sell");
                self.script_log.push(format!(
                    "перелёт по очереди: игрок {sid} к звезде {id} за {cost}"
                ));
                let t = self
                    .lines(&key("CBAfterConfirm"))
                    .replace("<FlyToStar>", &yellow(&self.star_name(*id)));
                Some(menu(self, t))
            }
            Sec::ShuffleRefuse => Some(menu(self, self.lines(&key("CBAfterRefuse")))),
            Sec::ShuffleNoConfirm => Some(menu(self, self.lines(&key("CBAfterNoConfirm")))),
            Sec::ShuffleCancel => {
                let answers = vec![
                    self.section_line(
                        0,
                        &self.lines(&key("CancelYes")),
                        Some(Sec::ShuffleCancelYes),
                    ),
                    self.section_line(1, &self.lines(&key("CancelNo")), Some(Sec::ShuffleCancelNo)),
                ];
                Some(talk(self, self.lines(&key("CBCancelTeleport")), answers))
            }
            Sec::ShuffleCancelYes => {
                // Деньги, кредит и возраст станции не возвращаются.
                if let Some(s) = self.ships.get_mut(&sid) {
                    s.ai.route_star = 0;
                }
                Some(menu(self, self.lines(&key("CBAfterCancelTeleport"))))
            }
            Sec::ShuffleCancelNo => Some(menu(self, self.lines(&key("CBAfterNoCancel")))),
            _ => None,
        }
    }
}

/// Подпись строки лицензии в меню по тикам: `None` — строки нет.
pub(super) fn license_label(ticks: i32, limit: i32) -> Option<&'static str> {
    match ticks {
        ..=0 => Some("PlayerSend"),
        _ if ticks <= limit => Some("PlayerSendProlongate"),
        _ => None,
    }
}

impl World {
    /// Приветствие базы `CB`: станция в гипере — `GreetingHyperspace`; у игрока назначена звезда перелёта —
    /// `GreetingPlayerFlyToStar`; у базы запущен телепорт — `GreetingFlyToStar`; иначе `GreetingNormal`.
    pub(super) fn cb_greeting(&self, sid: ShipId, st: ShipId) -> String {
        let k = |n: &str| self.lines(&format!("FormRuins.CB.{n}"));
        let route = self.ships.get(&sid).map_or(0, |s| s.ai.route_star);
        if self.ships.get(&st).is_some_and(|s| s.hyper) {
            k("GreetingHyperspace")
        } else if route != 0 {
            k("GreetingPlayerFlyToStar").replace("<FlyToStar>", &yellow(&self.star_name(route)))
        } else if let Some(base) = self.ships.get(&st)
            && base.order.kind == OrderKind::Teleport
            && base.order.state as i32 > 0
        {
            k("GreetingFlyToStar").replace("<FlyToStar>", &yellow(&self.star_name(base.order.obj)))
        } else {
            k("GreetingNormal")
        }
    }

    /// Цена лицензии без скидки: `rd10(remap(тики; 0 → Средние(2), 365 → 0))` с зажимом по краям — чем
    /// больше осталось, тем дешевле продление.
    pub fn license_price(&self, ticks: i32) -> i64 {
        let full = self.galaxy_money(Size::Average, 2) as f64;
        let t = f64::from(ticks.clamp(0, self.rules.balance.station_service.license));
        crate::loot::rd10(full * (1.0 - t / f64::from(self.rules.balance.station_service.license)))
    }

    /// Лицензия на базе `CB`: `License` → `CBAnswer` (`<Money>` цена, `<Discount>` скидка пиратских услуг,
    /// `<DiscountMoney>` цена со скидкой), «да» (серая, если денег меньше цены со скидкой) и «нет»; «да» — деньги −
    /// цена со скидкой, тики := 365, `CBAfterOk`; «нет» — `CBAfterNo` (`<Days>` = тики). У продления — те же ключи с
    /// окончанием `Prolongate`. Дальше — меню станции.
    pub(super) fn license_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let key = |n: &str| format!("FormRuins.CB.PirateLicense.{n}");
        let cont = self.lines("FormRuins.I_Continue");
        let s = self.ships.get(&sid)?;
        let ticks = s.ai.policies[LICENSE_TICKS];
        let suffix = if ticks > 0 { "Prolongate" } else { "" };
        let k2 = |n: &str| key(&format!("{n}{suffix}"));
        let price = self.license_price(ticks);
        let d = self.pirate_discount(s);
        let cut = (price as f64 * (100 - d) as f64 / 100.0).round_ties_even() as i64;
        let money = i64::from(s.ai.money);
        let menu = |w: &World, text: String| StationTalk {
            station: st,
            text: w.fill(sid, st, &text),
            answers: vec![w.section_line(0, &cont, Some(Sec::Menu))],
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        };
        license_label(ticks, self.rules.balance.station_service.renewal)?;
        match sec {
            Sec::License => {
                let text = self
                    .lines(&k2("CBAnswer"))
                    .replace("<Money>", &crate::talk::yellow(&price.to_string()))
                    .replace("<Discount>", &d.to_string())
                    .replace("<DiscountMoney>", &cut.to_string());
                let ok = self.lines(&k2("PlayerOk"));
                let no = self.lines(&key("PlayerNo"));
                let answers = vec![
                    self.section_line(0, &ok, (money >= cut).then_some(Sec::LicenseYes)),
                    self.section_line(1, &no, Some(Sec::LicenseNo)),
                ];
                Some(StationTalk {
                    station: st,
                    text: self.fill(sid, st, &text),
                    answers,
                    exit: None,
                    planet: None,
                    overlay: None,
                    bind: None,
                    menu: false,
                    background: None,
                    video: None,
                })
            }
            Sec::LicenseYes => {
                if money < cut {
                    return None;
                }
                let s = self.ships.get_mut(&sid)?;
                s.ai.money = (money - cut).max(0) as u32;
                s.ai.policies[LICENSE_TICKS] = self.rules.balance.station_service.license;
                self.station_sound(sid, "Sound.Sell");
                self.script_log.push(format!(
                    "лицензия пирата: игрок {sid}, {cut} cr, {} суток",
                    self.rules.balance.station_service.license
                ));
                Some(menu(self, self.lines(&k2("CBAfterOk"))))
            }
            Sec::LicenseNo => {
                let t = self
                    .lines(&k2("CBAfterNo"))
                    .replace("<Days>", &super::number(ticks));
                Some(menu(self, t))
            }
            _ => None,
        }
    }

    /// Сутки лицензии игрока: ожидание → опыт (`Round(ожидание · пиратская карьера ·
    /// 0,001)`, источник 3) и деньги лицензии (до 10⁸); тики −1 (кончилась — новость игроку `GalaxyNews.PirateLicense.End`;
    /// в галактике нет ни одной `CB` — тики := 0 и `…DeadAllCB`); без тиков деньги лицензии тают (≤ 1 000 → 0, ≤ 20 000 →
    /// −1 000, иначе ×0,95).
    pub(crate) fn license_day(&mut self) {
        let any_cb = self
            .ships
            .values()
            .any(|s| s.is_station() && self.station_kind(s.id) == "CB");
        let ids: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        for sid in ids {
            let mut news: Option<&str> = None;
            let Some(s) = self.ships.get_mut(&sid) else {
                continue;
            };
            let p = &mut s.ai.policies;
            let wait = p[LICENSE_WAIT];
            if wait > 0 {
                let exp = (f64::from(wait)
                    * f64::from(s.ai.career[1])
                    * self.rules.balance.station_service.experience)
                    .round_ties_even() as i64;
                p[LICENSE_MONEY] = (i64::from(p[LICENSE_MONEY]) + i64::from(wait))
                    .min(self.rules.balance.station_service.budget)
                    as i32;
                p[LICENSE_WAIT] = 0;
                if exp > 0 {
                    crate::death::give_exp(self.rules.balance.aftermath.fade, s, exp, 3, false);
                }
            }
            let p = &mut s.ai.policies;
            if p[LICENSE_TICKS] > 0 {
                p[LICENSE_TICKS] -= 1;
                if p[LICENSE_TICKS] == 0 {
                    news = Some("GalaxyNews.PirateLicense.End");
                } else if !any_cb {
                    p[LICENSE_TICKS] = 0;
                    news = Some("GalaxyNews.PirateLicense.DeadAllCB");
                }
            }
            let m = p[LICENSE_MONEY];
            if m > 0 && p[LICENSE_TICKS] <= 0 {
                p[LICENSE_MONEY] = match m {
                    _ if m <= self.rules.balance.station_service.reduction => 0,
                    _ if m <= self.rules.balance.station_service.boundary => {
                        m - self.rules.balance.station_service.reduction
                    }
                    _ => (f64::from(m) * self.rules.balance.station_service.keep).round_ties_even()
                        as i32,
                };
            }
            if let Some(k) = news {
                self.license_news(sid, k);
            }
        }
    }

    /// Выкуп или плата за перемирие игроку `sid`: с пиратской лицензией, если платит
    /// рейнджер не пиратской карьеры или транспорт, — 90 % на руки и 10 % в «ожидание» лицензии (до 10⁸); иначе всё на
    /// руки. Итог — сколько на руки.
    pub(crate) fn ransom_income(
        &mut self,
        sid: ShipId,
        payer: ShipId,
        paid: u32,
        demanded: bool,
    ) -> u32 {
        use crate::ai::view::{LABEL_RANGER, LABEL_TRANSPORT};
        let split = self.ships.get(&payer).is_some_and(|p| match p.look.label {
            LABEL_TRANSPORT => true,
            LABEL_RANGER => demanded || crate::gov::main_career(p) != "Pirate",
            _ => false,
        });
        let Some(s) = self
            .ships
            .get_mut(&sid)
            .filter(|s| split && s.pirate_licensed())
        else {
            return paid;
        };
        let hand =
            (f64::from(paid) * self.rules.balance.station_service.hand).round_ties_even() as u32;
        let w = &mut s.ai.policies[LICENSE_WAIT];
        *w = (i64::from(*w) + i64::from(paid - hand)).min(self.rules.balance.station_service.budget)
            as i32;
        hand
    }

    /// Пузырь новостей игроку о лицензии: вариант текста по `N div 10`.
    fn license_news(&mut self, sid: ShipId, key: &str) {
        let pick = (self.day / 10) as usize;
        let variants: Vec<String> = std::iter::once(key.to_string())
            .chain((1..20).map(|i| format!("{key}{i}")))
            .map(|k| self.lines(&k))
            .take_while(|t| !t.is_empty())
            .collect();
        let Some(text) = (!variants.is_empty()).then(|| variants[pick % variants.len()].clone())
        else {
            return;
        };
        let day = self.day as i32;
        self.upsert_message(sid, "", 0, day, text);
    }
}
