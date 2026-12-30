//! Бизнес-центр: кредит и вклад — разговор (`TakeDebt`, `RetDebt`, `Deposit`,
//! `RetDeposit`) и сутки банка игрока ([`World::bank_day`]); страхование жизни — разговор `Policy` и сутки
//! полиса ([`World::policy_day`]). Что даёт полис: лечение и стимуляторы в медцентре вдвое дешевле вне пиратской звезды
//! (`talk/mc.rs`), страховка 20 000 на экране гибели (`death.rs`, клиент `game_end.rs`), строка полиса в доп. сведениях
//! корабля (`add_info.rs`).
//!
//! Списанный долг (нет бизнес-центров) — событие галактики `PlayerDebtNullified`: долг с пенями и — для
//! партии — чей он; каждое за 1095 суток — кредит вдвое меньше ([`World::debt_mult`]).
//!
//! Отказ `DebtNoPenalty` — по журналу событий галактики ([`World::debt_penalty_until`]): гибель
//! бизнес-центра от игрока, его напарника или транклюкатора за 1825 суток. Игрок в событии не различается — в
//! кооперативе запрет общий для партии.

use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::aidata::{Bank, POLICY_MED};
use crate::model::*;

/// `Su(z) = Si[1, 1000](z) / 1000`.
fn su(z: i64) -> f64 {
    (z.rem_euclid(1000) + 1) as f64 / 1000.0
}

fn rnd(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// Сутки от 1 марта 0000 до даты `y-m-d` по григорианскому календарю (Hinnant).
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe
}

/// Кредит: получить, вернуть, срок (номер суток); варианты 0 большой, 1 средний, 2 малый.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebtOffer {
    pub get: i64,
    pub ret: i64,
    pub day: i64,
}

/// Накоплено на вкладе: `Round(в · (1 + ставка / 1200)^(дни · 12 / 365))`, не больше 100 000 000.
pub fn deposit_accrued(b: &Bank) -> i64 {
    let k = (1.0 + f64::from(b.rate) / 1200.0).powf(f64::from(b.deposit_days) * 12.0 / 365.0);
    rnd(f64::from(b.deposit) * k).min(100_000_000)
}

impl World {
    /// Дата суток `day`: сутки 301 — 1 января 3300, дальше григорианский календарь;
    /// «<число> <Month.мм> <год>».
    pub fn date_text(&self, day: i64) -> String {
        let (d, m, y) = crate::newyear::date_of(day);
        let month = self.lines(&format!("Month.{m:02}"));
        format!("{d} {month} {y}")
    }

    /// Варианты кредита у бизнес-центра `st`: средняя `С = Сотни(min(1 000 000, К div Round(remap(Su(N div 191 +
    /// зерно); 0 → 3, 1 → 6))))`, малая `Сотни(С div 2)`, большая `2С`; `дни = Round(remap(Su(N div 377 + зерно);
    /// 0 → 1, 1 → 3) · 360)`.
    pub fn debt_offers(&self, st: ShipId) -> [DebtOffer; 3] {
        self.debt_offers_m(st, 1.0)
    }

    pub(crate) fn debt_mult(&self, sid: ShipId) -> f64 {
        let cfg = &self.rules.balance.banking;
        let n = i64::from(self.day);
        let human = |s: &Ship| self.is_player_ship(s);
        let k = self
            .ai
            .events
            .iter()
            .filter(|e| e.kind == "PlayerDebtNullified" && n - i64::from(e.day) < cfg.null_days)
            .filter(|e| match e.data[..] {
                [_, owner, ..] => owner as ShipId == sid,
                [x] => x as ShipId == sid || !self.ships.get(&(x as ShipId)).is_some_and(human),
                [] => true,
            })
            .count();
        cfg.null_factor.powi(k.min(64) as i32)
    }

    /// Варианты кредита с множителем `m`: `С = Сотни(min(1 000 000, К div …) · м)`.
    pub(crate) fn debt_offers_m(&self, st: ShipId, m: f64) -> [DebtOffer; 3] {
        let cfg = &self.rules.balance.banking;
        let n = i64::from(self.day);
        let seed = self.ships.get(&st).map_or(0, |s| i64::from(s.seed));
        let k = i64::from(self.ai.avg_capital).max(0);
        let div =
            rnd(cfg.capital_div + cfg.capital_spread * su(n / cfg.credit_period + seed)).max(1);
        let c = rnd((k / div).min(cfg.credit_limit) as f64 * m) / 100 * 100;
        let small = c / cfg.small_div / 100 * 100;
        let days = rnd((1.0 + cfg.term_spread * su(n / cfg.term_period + seed)) * cfg.days);
        [
            DebtOffer {
                get: cfg.large_mult * c,
                ret: rnd(cfg.large_mult as f64 * c as f64 * cfg.large_rate),
                day: n + days / cfg.large_term,
            },
            DebtOffer {
                get: c,
                ret: rnd(c as f64 * cfg.regular_rate),
                day: n + days,
            },
            DebtOffer {
                get: small,
                ret: rnd(small as f64 * cfg.small_rate),
                day: n + cfg.small_term * days,
            },
        ]
    }

    /// Ставка вклада, % годовых: от 7 % при доле звёзд доминаторов ≤ 5 % до 1 % при ≥ 95 %, до десятых.
    pub fn deposit_rate(&self) -> f32 {
        let cfg = &self.rules.balance.banking;
        let (all, dom) = self
            .stars
            .values()
            .filter(|s| !s.ai.faction)
            .fold((0usize, 0usize), |(a, d), s| {
                (a + 1, d + usize::from(s.ai.control[0] == 1))
            });
        let share = dom as f64 * 100.0 / all.max(1) as f64;
        let r = cfg.rate - cfg.reduction * ((share - cfg.from) / cfg.scale).clamp(0.0, 1.0);
        ((r * 10.0).round_ties_even() / 10.0) as f32
    }

    /// Конец запрета кредита `DebtNoPenalty`: обход событий галактики с конца; событие старше 1825
    /// суток обрывает обход; `PlayerKillsShip`, `PlayerCompanionKillsShip` или `PlayerTranclucatorKillsShip` с видом
    /// жертвы 10 (бизнес-центр, число 0) — запрет до дня события + 1825.
    pub(crate) fn debt_penalty_until(&self) -> Option<i64> {
        let n = i64::from(self.day);
        for e in self.ai.events.iter().rev() {
            let end = i64::from(e.day) + self.rules.balance.penalties.credit_days;
            if end < n {
                break;
            }
            if matches!(
                e.kind.as_str(),
                "PlayerKillsShip" | "PlayerCompanionKillsShip" | "PlayerTranclucatorKillsShip"
            ) && e.data.first() == Some(&10)
            {
                return Some(end);
            }
        }
        None
    }

    /// Суммы вклада: все деньги, половина, четверть (`div`), каждая зажата в 1000…10 000 000.
    fn deposit_amounts(&self, money: i64) -> [i64; 3] {
        let cfg = &self.rules.balance.banking;
        [money, money / cfg.second, money / cfg.third]
            .map(|v| v.clamp(cfg.deposit_min, cfg.deposit_max))
    }

    /// Шаги разделов бизнес-центра; `None` — не отсюда.
    pub(super) fn bank_step(&mut self, sid: ShipId, st: ShipId, sec: &Sec) -> Option<StationTalk> {
        let pre = "FormRuins.BK.";
        let cont = self.lines("FormRuins.I_Continue");
        let menu = |w: &World| vec![w.section_line(0, &cont, Some(Sec::Menu))];
        let war = self
            .ships
            .get(&st)
            .and_then(|x| self.stars.get(&x.star))
            .is_some_and(|z| z.ai.battle);
        let s = self.ships.get(&sid)?.clone();
        let (text, answers) = match sec {
            Sec::TakeDebt if war => (self.lines(&format!("{pre}DebtNoWar")), menu(self)),
            Sec::TakeDebt if let Some(end) = self.debt_penalty_until() => {
                let t = self
                    .lines(&format!("{pre}DebtNoPenalty"))
                    .replace("<Date>", &crate::talk::yellow(&self.date_text(end)));
                (t, menu(self))
            }
            Sec::TakeDebt => self.take_debt_view(sid, st),
            Sec::TakeDebtYes(v) => {
                let o = self.debt_offers_m(st, self.debt_mult(sid))[*v];
                if let Some(x) = self.ships.get_mut(&sid) {
                    x.ai.bank.debt = o.ret as i32;
                    x.ai.bank.debt_day = o.day as i32;
                    x.ai.bank.overdue = 0;
                    x.ai.money = (i64::from(x.ai.money) + o.get).min(i64::from(u32::MAX)) as u32;
                }
                self.station_sound(sid, "Sound.Sell");
                let t = self
                    .lines(&format!("{pre}TakeDebt.BKAfterOk"))
                    .replace("<SendMoney>", &super::number(o.get))
                    .replace("<DebtMoney>", &super::number(o.ret))
                    .replace("<Date>", &crate::talk::yellow(&self.date_text(o.day)));
                (t, menu(self))
            }
            Sec::TakeDebtNo => (self.lines(&format!("{pre}TakeDebt.BKAfterNo")), menu(self)),
            Sec::RetDebt => {
                let debt = i64::from(s.ai.bank.debt);
                // Денег строго больше долга.
                if debt >= i64::from(s.ai.money) {
                    return None;
                }
                if let Some(x) = self.ships.get_mut(&sid) {
                    x.ai.money = (i64::from(x.ai.money) - debt) as u32;
                    x.ai.bank.debt = 0;
                    x.ai.bank.debt_day = 0;
                    x.ai.bank.overdue = 0;
                }
                (self.lines(&format!("{pre}RetDebt.BK")), menu(self))
            }
            Sec::Deposit => self.deposit_view(&s),
            // Кладут названную сумму: общая казна могла смениться, пока разговор открыт. Названного уже нет — предложение заново, с новыми суммами.
            Sec::DepositSum(sum) if *sum > i64::from(s.ai.money) => self.deposit_view(&s),
            Sec::DepositYes(_) | Sec::DepositSum(_) => {
                let amount = match *sec {
                    Sec::DepositSum(sum) => sum,
                    Sec::DepositYes(v) => self.deposit_amounts(i64::from(s.ai.money))[v],
                    _ => 0,
                };
                if amount > i64::from(s.ai.money) {
                    return None;
                }
                let rate = self.deposit_rate();
                let day = self.day as i32;
                if let Some(x) = self.ships.get_mut(&sid) {
                    x.ai.money = (i64::from(x.ai.money) - amount) as u32;
                    x.ai.bank.deposit = amount as i32;
                    x.ai.bank.deposit_day = day;
                    x.ai.bank.deposit_days = 0;
                    x.ai.bank.rate = rate;
                }
                self.station_sound(sid, "Sound.Sell");
                let t = self
                    .lines(&format!("{pre}Deposit.BKAfterOk"))
                    .replace("<SendMoney>", &super::yellow(&amount.to_string()))
                    .replace("<Percent>", &Self::deposit_percent(rate));
                (t, menu(self))
            }
            Sec::DepositNo => (self.lines(&format!("{pre}Deposit.BKAfterNo")), menu(self)),
            Sec::RetDeposit if war => (self.lines(&format!("{pre}RetDeposit.War")), menu(self)),
            Sec::RetDeposit => {
                let got = deposit_accrued(&s.ai.bank);
                if let Some(x) = self.ships.get_mut(&sid) {
                    x.ai.money = (i64::from(x.ai.money) + got).min(i64::from(u32::MAX)) as u32;
                    x.ai.bank.deposit = 0;
                    x.ai.bank.deposit_day = 0;
                    x.ai.bank.deposit_days = 0;
                    x.ai.bank.rate = 0.0;
                }
                // Прибыль по вкладу при снятии не меньше 300 000 — `INVESTOR`.
                if got - i64::from(s.ai.bank.deposit) >= self.rules.balance.desk.award {
                    self.ach_once(sid, "INVESTOR");
                }
                self.station_sound(sid, "Sound.Sell");
                (self.lines(&format!("{pre}RetDeposit.BK")), menu(self))
            }
            Sec::Policy => self.policy_view(&s, true),
            Sec::PolicyAsk => self.policy_view(&s, false),
            Sec::PolicyYes => {
                let price = self.policy_price();
                if price > i64::from(s.ai.money) {
                    return None;
                }
                if let Some(x) = self.ships.get_mut(&sid) {
                    x.ai.money = (i64::from(x.ai.money) - price) as u32;
                    x.ai.policies[POLICY_MED] = self.rules.balance.banking.policy_years * 365;
                }
                self.station_sound(sid, "Sound.Sell");
                // Срок — и в ответе «приходите продлить через <Year> лет».
                let years = super::number(self.rules.balance.banking.policy_years);
                let t = self
                    .lines(&format!("{pre}Policy.BKAfterOk"))
                    .replace("<Year>", &years);
                (t, menu(self))
            }
            Sec::PolicyNo => {
                let date = self.date_text(i64::from(self.day));
                let year = date.rsplit(' ').next().unwrap_or_default();
                let t = self
                    .lines(&format!("{pre}Policy.BKAfterNo"))
                    .replace("<CurYear>", year);
                (t, menu(self))
            }
            _ => return None,
        };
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

    /// Цена медполиса: «средние деньги» масштаба 2.
    pub fn policy_price(&self) -> i64 {
        self.galaxy_money(crate::money::Size::Average, 2)
    }

    /// Страхование жизни: `Policy.BK` (`<Money>` — цена, `<Year>` — 5) или после вопроса `BKAfterAsk`;
    /// ответы — «приобрести» (серый при нехватке денег), «что такое компенсация?» (только в первом шаге), «обойдусь».
    fn policy_view(&self, s: &Ship, first: bool) -> (String, Vec<TalkLine>) {
        let pre = "FormRuins.BK.Policy.";
        let price = self.policy_price();
        let text = self
            .lines(&format!("{pre}{}", if first { "BK" } else { "BKAfterAsk" }))
            .replace("<Money>", &crate::talk::yellow(&price.to_string()))
            .replace(
                "<Year>",
                &super::number(self.rules.balance.banking.policy_years),
            );
        let ok = (price <= i64::from(s.ai.money)).then_some(Sec::PolicyYes);
        let mut answers = vec![self.section_line(0, &self.lines(&format!("{pre}PlayerOk")), ok)];
        if first {
            let ask = self.lines(&format!("{pre}PlayerAsk"));
            answers.push(self.section_line(1, &ask, Some(Sec::PolicyAsk)));
        }
        let no = self.lines(&format!("{pre}PlayerNo"));
        answers.push(self.section_line(answers.len() as u32, &no, Some(Sec::PolicyNo)));
        (text, answers)
    }

    /// Сутки медполиса игроков: счётчик −1, на нуле — пузырь вида 0
    /// `GalaxyNews.MedPolicy.End` (вариант по `N div 10`, `<Player>` — имя игрока).
    pub(crate) fn policy_day(&mut self) {
        let ids: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        for sid in ids {
            let Some(s) = self.ships.get_mut(&sid) else {
                continue;
            };
            let p = &mut s.ai.policies[POLICY_MED];
            if *p <= 0 {
                continue;
            }
            *p -= 1;
            if *p == 0 {
                let name = s.name.clone();
                let text = self.news_text("GalaxyNews.MedPolicy.End", 0, &[("Player", name)]);
                self.upsert_message(sid, "", 0, self.day as i32, text);
            }
        }
    }

    /// Предложение кредита: суммы, сроки, надбавки и «вернуть»; ответы — три варианта и «нет».
    fn take_debt_view(&self, sid: ShipId, st: ShipId) -> (String, Vec<TalkLine>) {
        let pre = "FormRuins.BK.TakeDebt.";
        let o = self.debt_offers_m(st, self.debt_mult(sid));
        let n = i64::from(self.day);
        let names = ["Max", "Ave", "Min"];
        let days = ["MinDay", "AveDay", "MaxDay"];
        let mut t = self.lines(&format!("{pre}BK"));
        for (i, x) in o.iter().enumerate() {
            let k = names[i];
            t = t
                .replace(&format!("<{k}MoneyAdd>"), &super::number(x.ret - x.get))
                .replace(&format!("<{k}MoneyReturn>"), &super::number(x.ret))
                .replace(&format!("<{k}Money>"), &super::number(x.get))
                .replace(&format!("<{}>", days[i]), &super::number(x.day - n));
        }
        let mut answers: Vec<TalkLine> =
            ["PlayerOkMaxMoney", "PlayerOkAveMoney", "PlayerOkMinMoney"]
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    let label = self.lines(&format!("{pre}{k}"));
                    self.section_line(
                        i as u32,
                        &label,
                        (o[i].get > 0).then_some(Sec::TakeDebtYes(i)),
                    )
                })
                .collect();
        let no = self.lines(&format!("{pre}PlayerNo"));
        answers.push(self.section_line(3, &no, Some(Sec::TakeDebtNo)));
        (t, answers)
    }

    // Разговор банка показывает фактическую ставку до десятых. Проверено по паре t348p.
    fn deposit_percent(rate: f32) -> String {
        super::yellow(&format!("{rate:.1}"))
    }

    /// Предложение вклада: все деньги, половина, четверть и «нет».
    fn deposit_view(&self, s: &Ship) -> (String, Vec<TalkLine>) {
        let pre = "FormRuins.BK.Deposit.";
        let money = i64::from(s.ai.money);
        let a = self.deposit_amounts(money);
        // В ответах суммы — жёлтым кодом, в тексте банка — как есть.
        let fill = |t: String, paint: bool| {
            let m = |v: i64| {
                if paint {
                    super::yellow(&v.to_string())
                } else {
                    v.to_string()
                }
            };
            t.replace("<MaxMoney>", &m(a[0]))
                .replace("<AveMoney>", &m(a[1]))
                .replace("<MinMoney>", &m(a[2]))
                .replace("<Percent>", &Self::deposit_percent(self.deposit_rate()))
        };
        // Средняя — только если ≠ большой, малая — если ≠ большой и средней; серая — денег меньше суммы.
        let shown = [true, a[1] != a[0], a[2] != a[0] && a[2] != a[1]];
        let mut answers: Vec<TalkLine> = Vec::new();
        let keys = ["PlayerOkMaxMoney", "PlayerOkAveMoney", "PlayerOkMinMoney"];
        for (i, k) in keys.iter().enumerate().filter(|(i, _)| shown[*i]) {
            let label = fill(self.lines(&format!("{pre}{k}")), true);
            let act = (a[i] <= money).then_some(Sec::DepositSum(a[i]));
            answers.push(self.section_line(answers.len() as u32, &label, act));
        }
        let no = self.lines(&format!("{pre}PlayerNo"));
        answers.push(self.section_line(answers.len() as u32, &no, Some(Sec::DepositNo)));
        (fill(self.lines(&format!("{pre}BK")), false), answers)
    }

    /// Сутки банка игроков, конец суток галактики: нет ни одного бизнес-центра — долг списан, вклад пропал;
    /// иначе вклад без долга — дней вклада +1; просрочка — просрочек +1, пеня `Десятки(min(долг · 0,5 · просрочки,
    /// богатство div 8))` (долг ≤ 100 000 000), новый срок `N + Round(remap(Su(N div 80); 0 → 0,7, 1 → 1,5) · 300)`;
    /// с 3-й просрочки — массовое «−50» к игроку ([`World::pirates_hate`]).
    pub(crate) fn bank_day(&mut self) {
        let cfg = self.rules.balance.banking.clone();
        let n = i64::from(self.day);
        let has_bk = self
            .ships
            .keys()
            .any(|id| self.ships[id].is_station() && self.station_kind(*id) == "BK");
        let owners: Vec<ShipId> = self
            .ships
            .values()
            .filter(|s| s.ai.bank != Bank::default())
            .map(|s| s.id)
            .collect();
        let mut prizes = Vec::new();
        for sid in owners {
            // Богатство — запомненное при последнем пересчёте: сглаженное число сейва у игрока не меняется.
            let Some(wealth) = (self.ships.get(&sid)).map(|s| self.ship_measures(s).wealth) else {
                continue;
            };
            let Some(s) = self.ships.get_mut(&sid) else {
                continue;
            };
            let b = &mut s.ai.bank;
            if !has_bk {
                if b.debt > 0 || b.deposit > 0 {
                    let (debt, deposit) = (b.debt, deposit_accrued(b));
                    if debt > 0 {
                        let data = vec![debt, sid as i32];
                        self.galaxy_event("PlayerDebtNullified", data, Vec::new());
                    }
                    if let Some(s) = self.ships.get_mut(&sid) {
                        s.ai.bank = Bank::default();
                    }
                    let mut parts = Vec::new();
                    if let Some(start) = self.bank_news(sid, "DeadAllBKStart", &[]) {
                        parts.push(start);
                    }
                    for (sum, key) in [
                        (i64::from(debt), "DeadAllBKDebt"),
                        (deposit, "DeadAllBKDeposit"),
                    ] {
                        if sum > 0
                            && let Some(body) =
                                self.bank_news(sid, key, &[("Money", sum.to_string())])
                        {
                            parts.push(body);
                        }
                    }
                    if !parts.is_empty() {
                        self.upsert_message(sid, "", 0, n as i32, parts.join("<br>"));
                    }
                    self.script_log.push(format!(
                        "банк {sid}: бизнес-центров нет — долг и вклад сняты"
                    ));
                }
                continue;
            }
            if b.deposit > 0 && b.debt == 0 {
                b.deposit_days += 1;
                if b.deposit_days % 365 == 0 {
                    prizes.push((sid, deposit_accrued(b), b.deposit_days));
                }
            }
            if b.debt > 0 && i64::from(b.debt_day) <= n {
                b.overdue += 1;
                let pen = (i64::from(b.debt) * i64::from(b.overdue) / cfg.fine_div)
                    .min(i64::from(wealth) / cfg.fine_limit);
                let pen = pen.max(0) / 10 * 10;
                let old = b.debt;
                b.debt = (i64::from(b.debt) + pen).min(100_000_000) as i32;
                b.debt_day = (n + rnd(
                    (cfg.renew + cfg.renew_spread * su(n / cfg.renew_period)) * cfg.renew_days
                )) as i32;
                let (first, third) = (b.overdue == 1, b.overdue >= cfg.overdue);
                self.script_log.push(format!(
                    "банк {sid}: просрочка, пеня {pen}, долг {}",
                    b.debt
                ));
                let (new, due) = (b.debt, b.debt_day);
                let key = if third {
                    "DebtInfoContinue"
                } else {
                    "DebtInfo"
                };
                if let Some(text) = self.bank_news(
                    sid,
                    key,
                    &[
                        ("OldMoney", old.to_string()),
                        ("NewMoney", new.to_string()),
                        ("Penalty", pen.to_string()),
                        ("NewDate", self.date_text(i64::from(due))),
                    ],
                ) {
                    self.upsert_message(sid, "", 0, n as i32, text);
                }
                if third {
                    self.pirates_hate(sid);
                }
                // Первая просрочка этого кредита — `CREDITOR` +1: счётчик снимают новый кредит,
                // возврат и списание долга.
                if first {
                    self.ach_add(sid, "CREDITOR", 1);
                }
            }
        }
        for (sid, accrued, days) in prizes {
            self.deposit_prize(sid, accrued, days);
        }
    }

    /// Личные банковские новости. Получатель и суммы относятся к одному счёту.
    fn bank_news(&self, sid: ShipId, suffix: &str, subs: &[(&str, String)]) -> Option<String> {
        let key = format!("GalaxyNews.BK.{suffix}");
        self.lines_opt(&key)?;
        let text = self.news_text(&key, 0, subs);
        Some(text.replace("<Player>", &super::yellow(&self.ships.get(&sid)?.name)))
    }

    fn prize_news(&mut self, sid: ShipId, st: ShipId, item: Option<String>) {
        let center = &self.ships[&st];
        let star = self
            .stars
            .get(&center.star)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let key = if item.is_some() {
            "DepositPrizeWin"
        } else {
            "DepositPrizeLose"
        };
        let subs = [
            ("BKName", self.full_ship_name(center.id)),
            ("Star", star),
            ("Item", item.unwrap_or_default()),
        ];
        if let Some(text) = self.bank_news(sid, key, &subs) {
            self.upsert_message(sid, "", 0, self.day as i32, text);
        }
    }

    /// Приз вклада раз в 365 дней вклада: бизнес-центр `Si[1, число центров](зерно галактики + N div 33)`-й по
    /// списку (по номеру); шанс `30 + 10 · (дни div 365)`, бросок `Si[1, 100](зерно центра + N div 7) < шанс` — самый
    /// дорогой предмет его магазина, кроме корпусов, ценой от 10 % до 100 % накопленного уходит на склад игрока у этого центра.
    /// Итог — номер предмета (нет приза — `None`).
    pub(crate) fn deposit_prize(&mut self, sid: ShipId, accrued: i64, days: i32) -> Option<u32> {
        let cfg = &self.rules.balance.banking;
        use crate::news::si;
        let n = self.day;
        let centers: Vec<ShipId> = self
            .ships
            .keys()
            .copied()
            .filter(|id| self.ships[id].is_station() && self.station_kind(*id) == "BK")
            .collect();
        if centers.is_empty() {
            return None;
        }
        let z = (self.ai.seed as u32).wrapping_add(n / cfg.prize_center);
        let st = centers[(si(1, centers.len() as i32, z) - 1) as usize];
        let chance = cfg.prize + cfg.prize_step * (days / 365);
        let roll = si(
            1,
            100,
            self.ships[&st].seed.wrapping_add(n / cfg.prize_period),
        );
        if roll >= chance {
            self.prize_news(sid, st, None);
            self.script_log
                .push(format!("банк {sid}: приз вклада не выпал"));
            return None;
        }
        // Нижняя граница — округлённая десятая часть, корпуса не годятся.
        let (lo, hi) = (rnd(accrued as f64 * cfg.prize_cost), accrued);
        let best = self.ships[&st]
            .shop
            .iter()
            .enumerate()
            .filter(|(_, it)| {
                it.kind != crate::speed::HULL && (lo..=hi).contains(&i64::from(it.price))
            })
            .max_by_key(|(i, it)| (it.price, std::cmp::Reverse(*i)))
            .map(|(i, _)| i);
        let Some(best) = best else {
            self.prize_news(sid, st, None);
            return None;
        };
        let mut item = self.ships.get_mut(&st)?.shop.remove(best);
        item.installed = false;
        item.target = (0, 0);
        let id = item.id;
        self.prize_news(sid, st, Some(self.item_name(&item)));
        self.store(sid, crate::shipcmd::Place { kind: 1, id: st }, item);
        self.rebuild_storage(sid);
        self.script_log.push(format!(
            "банк {sid}: приз вклада — предмет {id} у центра {st}"
        ));
        Some(id)
    }

    /// С 3-й просрочки: массовое «−50» к игроку по всей галактике — корабли-пираты любого владельца (не под скриптом, со списком отношений) правилом корабля,
    /// затем планеты коалиции (владельцы 0…4) правилом планеты; событие `GlobalChangeToPlayerReputation` [3, 50, 255].
    fn pirates_hate(&mut self, sid: ShipId) {
        let hate = self.rules.balance.banking.hate;
        if !self.ai.ranger_ids.contains(&sid) {
            return;
        }
        let ships: Vec<ShipId> = self
            .ships
            .values()
            .filter(|s| {
                s.look.label == crate::ai::view::LABEL_PIRATE
                    && !s.ai.relations.is_empty()
                    && !super::special::under_script(self, s)
            })
            .map(|s| s.id)
            .collect();
        for k in ships {
            self.bump_relation(k, sid, -hate);
        }
        let planets: Vec<PlanetId> = self
            .planets
            .values()
            .filter(|p| (0..=4).contains(&p.owner))
            .map(|p| p.id)
            .collect();
        for p in planets {
            self.player_relation_add(p, sid, -hate);
        }
        self.reputation_event(3, hate, 255);
    }

    /// Событие галактики `GlobalChangeToPlayerReputation` `[режим, величина, маска владельцев]` — после массового
    /// изменения отношений планет по всей галактике.
    pub(crate) fn reputation_event(&mut self, mode: i32, value: i32, mask: i32) {
        self.ai.events.push(crate::aidata::GalaxyEvent {
            kind: "GlobalChangeToPlayerReputation".into(),
            day: self.day as i32,
            data: vec![mode, value, mask],
            texts: Vec::new(),
        });
    }
}
