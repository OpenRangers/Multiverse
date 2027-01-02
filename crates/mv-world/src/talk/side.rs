//! Пиратская база: переход на сторону клана и обратно и субкрэк.
//!
//! Строка меню: «Я хочу перейти на сторону пиратского клана» — игрок «настоящий» пират клана (`ShipJoinsClan`), не
//! пират и вид победы пиратов ≠ 3; «Я хочу получить обратно рейнджерское звание» — игрок пират и коалиция не
//! разгромлена. Цена — «огромные деньги» масштаба 2, ×1,5 за каждую смену стороны за последние 365 суток (не больше
//! 10⁸); «да» серое при нехватке.
//!
//! Субкрэк: доступен, если серия Террона не разбита, день > 2000 и (`N mod (N mod 11 + 20) = 0` или день > 4000), а
//! программы «Сабмодем» (4) у игрока нет; цена `Round(100 000 / к_денег)` по уровню «баланс»; строка серая, если денег
//! меньше цены; к приветствию — `SabCrack.PBGreetingAdd`. Ответы «купить» и «за половину» не серые (деньги проверяет
//! только строка меню).
//!
//! Журнал получает `PlayerChangesSide` с новой стороной. Дни для цены хранятся у игрока
//! (`AiShip::side_changes`); счётчик партии «смен стороны» +1 и `SIDECHANGER` до него; звук
//! `Sound.Sell` — с ответом.

use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::ai::view::OWNER_PIRATES;
use crate::model::*;
use crate::money::Size;

/// Программа «Сабмодем».
const PROG_SABCRACK: usize = 4;

impl World {
    /// Строка смены стороны для игрока `sid`: ключ подписи (`ChangeSideToNormal` / `ChangeSideToPirate`) или
    /// `None` — строки нет.
    pub(super) fn side_line(&self, sid: ShipId) -> Option<&'static str> {
        let s = self.ships.get(&sid)?;
        if s.owner == OWNER_PIRATES {
            return (!self.coalition_beaten()).then_some("ChangeSideToNormal");
        }
        let kind = self.ai.boss_turns.get(12).copied().unwrap_or(0);
        (s.ai.true_clan && kind != 3).then_some("ChangeSideToPirate")
    }

    /// Цена смены стороны: «огромные деньги» масштаба 2, по сменам за последние 365 суток с конца —
    /// `min(10⁸, Round(ц · 1,5))`.
    pub fn side_price(&self, sid: ShipId) -> i64 {
        let mut c =
            (self.galaxy_money(Size::Huge, 2) as f64).min(self.rules.balance.station_service.cap);
        if let Some(s) = self.ships.get(&sid) {
            for d in s.ai.side_changes.iter().rev() {
                if i64::from(self.day) - i64::from(*d) > self.rules.balance.station_service.recent {
                    break;
                }
                c = (c * self.rules.balance.station_service.increase)
                    .round_ties_even()
                    .min(self.rules.balance.station_service.cap);
            }
        }
        c as i64
    }

    /// Субкрэк доступен игроку `sid`.
    pub fn subcrack_open(&self, sid: ShipId) -> bool {
        let n = self.day;
        let terron_beaten = self.ai.boss_turns.get(8).copied().unwrap_or(0) != 0;
        let has = self
            .ships
            .get(&sid)
            .is_none_or(|s| s.ai.programs[PROG_SABCRACK] > 0);
        !terron_beaten
            && !has
            && n > self.rules.balance.station_service.begins
            && (n.is_multiple_of(
                n % self.rules.balance.station_service.timer
                    + self.rules.balance.station_service.every,
            ) || n > self.rules.balance.station_service.until)
    }

    /// Цена субкрэка: `Round(100 000 / к_денег)`, `к_денег` — по уровню «баланс».
    pub fn subcrack_price(&self) -> i64 {
        let k = self.rules.balance.difficulty.money(self.ai.difficulty[7]);
        (self.rules.balance.station_service.price / k).round_ties_even() as i64
    }

    /// Шаги раздела `SabCrack`: рассказ, продолжение и три ответа, покупка, отказ.
    pub(super) fn subcrack_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let pre = "FormRuins.PB.SabCrack.";
        let cont = self.lines("FormRuins.I_Continue");
        let menu = |w: &World| vec![w.section_line(0, &cont, Some(Sec::Menu))];
        let price = self.subcrack_price();
        let k = |w: &World, n: &str| {
            w.lines(&format!("{pre}{n}"))
                .replace("<Money>", &crate::talk::yellow(&price.to_string()))
        };
        let (text, answers): (String, Vec<TalkLine>) = match sec {
            Sec::Sub => (
                k(self, "PBInfo"),
                vec![self.section_line(0, &k(self, "PlayerContinue"), Some(Sec::SubMore))],
            ),
            Sec::SubMore => (
                k(self, "PBContinue"),
                vec![
                    self.section_line(0, &k(self, "PlayerOk"), Some(Sec::SubBuy(false))),
                    self.section_line(1, &k(self, "PlayerOkHalf"), Some(Sec::SubBuy(true))),
                    self.section_line(2, &k(self, "PlayerNo"), Some(Sec::SubNo)),
                ],
            ),
            Sec::SubBuy(half) => {
                if !self.subcrack_open(sid) {
                    return None;
                }
                let paid = if *half {
                    price / self.rules.balance.station_service.half
                } else {
                    price
                };
                let s = self.ships.get_mut(&sid)?;
                if i64::from(s.ai.money) < paid {
                    return None;
                }
                s.ai.money -= paid as u32;
                s.ai.programs[PROG_SABCRACK] = 1;
                let key = if *half { "PBAfterOkHalf" } else { "PBAfterOk" };
                (
                    self.lines(&format!("{pre}{key}"))
                        .replace("<Money>", &crate::talk::yellow(&paid.to_string())),
                    menu(self),
                )
            }
            Sec::SubNo => (k(self, "PBAfterNo"), menu(self)),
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

    /// Шаги раздела `ChangeSide`.
    pub(super) fn side_step(&mut self, sid: ShipId, st: ShipId, sec: &Sec) -> Option<StationTalk> {
        let pre = "FormRuins.PB.ChangeSide.";
        let cont = self.lines("FormRuins.I_Continue");
        let menu = |w: &World| vec![w.section_line(0, &cont, Some(Sec::Menu))];
        let pirate = self.ships.get(&sid)?.owner == OWNER_PIRATES;
        let price = self.side_price(sid);
        let money = i64::from(self.ships.get(&sid)?.ai.money);
        let (text, answers): (String, Vec<TalkLine>) = match sec {
            Sec::Side => {
                let key = if pirate {
                    "AnswerChangeSideToNormal"
                } else {
                    "AnswerChangeSideToPirate"
                };
                let t = self
                    .lines(&format!("{pre}{key}"))
                    .replace("<Cost>", &crate::talk::yellow(&price.to_string()));
                let ok = self.lines(&format!("{pre}PlayerOk"));
                let no = self.lines(&format!("{pre}PlayerNo"));
                let answers = vec![
                    self.section_line(0, &ok, (price <= money).then_some(Sec::SideOk)),
                    self.section_line(1, &no, Some(Sec::SideNo)),
                ];
                (t, answers)
            }
            Sec::SideOk => {
                if price > money || self.side_line(sid).is_none() {
                    return None;
                }
                self.player_change_side(sid, !pirate, price);
                let key = if pirate {
                    "AnswerPlayerOkNormal"
                } else {
                    "AnswerPlayerOkPirate"
                };
                (self.lines(&format!("{pre}{key}")), menu(self))
            }
            Sec::SideNo => {
                let key = if pirate {
                    "AnswerPlayerNoNormal"
                } else {
                    "AnswerPlayerNoPirate"
                };
                (self.lines(&format!("{pre}{key}")), menu(self))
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

    /// Смена стороны: деньги − цена, день смены в историю; в пираты — владелец := пираты, главная пиратская
    /// планета и корабли клана — не ниже 45, планеты и корабли коалиции — не выше 20; обратно — владелец := раса,
    /// коалиция — не ниже 45, главная пиратская и клан — не выше 20. Корабли — рейнджеры, пираты, транспорты, лайнеры и
    /// дипломаты не под скриптом (воины не трогаются). События: массовое изменение планет `[0, 20, 31]` в пираты или
    /// `[1, 45, 31]` обратно с проверкой «ненавистник», затем `PlayerChangesSide`. За игроком идёт вся партия
    /// ([`World::party_changes_side`]), событие одно.
    pub(crate) fn player_change_side(&mut self, sid: ShipId, to_pirate: bool, price: i64) {
        self.take_side(sid, to_pirate, price);
        self.party_changes_side(sid, to_pirate);
        self.station_sound(sid, "Sound.Sell");
        self.ai.events.push(crate::aidata::GalaxyEvent {
            kind: "PlayerChangesSide".into(),
            day: self.day as i32,
            data: vec![i32::from(to_pirate)],
            texts: Vec::new(),
        });
    }

    /// Сторона, плата и отношения одного игрока `sid`.
    pub(crate) fn take_side(&mut self, sid: ShipId, to_pirate: bool, price: i64) {
        let day = self.day;
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.money = (i64::from(s.ai.money) - price).max(0) as u32;
            s.ai.side_changes.push(day);
            s.owner = if to_pirate { OWNER_PIRATES } else { s.race };
            let a = &mut s.ai.achievements;
            a.sides = a.sides.saturating_add(1);
            let n = u32::from(a.sides);
            self.ach_max(sid, "SIDECHANGER", n);
        }
        self.side_relations(sid, to_pirate);
    }

    /// Отношения к игроку `sid` после смены стороны — режимы «не выше» и «не ниже», без обаяния.
    fn side_relations(&mut self, sid: ShipId, to_pirate: bool) {
        let ids = self.mass_ships(sid);
        let Some(i) = self.ai.ranger_ids.iter().position(|x| *x == sid) else {
            return;
        };
        let (friend, enemy) = (
            self.rules.balance.station_service.friend,
            self.rules.balance.station_service.enemy,
        );
        let clan = |x: u8| {
            if to_pirate {
                x.max(friend)
            } else {
                x.min(enemy)
            }
        };
        let coal = |x: u8| {
            if to_pirate {
                x.min(enemy)
            } else {
                x.max(friend)
            }
        };
        let (clan_rel, coal_rel): (&dyn Fn(u8) -> u8, &dyn Fn(u8) -> u8) = (&clan, &coal);
        for p in self.planets.values_mut() {
            let f = if p.ai.main_pirate {
                clan_rel
            } else if (0..=4).contains(&p.owner) {
                coal_rel
            } else {
                continue;
            };
            if let Some(x) = p.ai.relations.get_mut(i) {
                *x = f(*x);
            }
        }
        self.ach_hater(sid);
        let (mode, value) = if to_pirate { (0, enemy) } else { (1, friend) };
        self.reputation_event(mode, i32::from(value), 31);
        for id in ids {
            let Some(s) = self.ships.get_mut(&id) else {
                continue;
            };
            let f = if s.owner == OWNER_PIRATES {
                clan_rel
            } else if (0..=4).contains(&s.owner) {
                coal_rel
            } else {
                continue;
            };
            if let Some(x) = s.ai.relations.get_mut(i) {
                *x = f(*x);
            }
        }
    }
}
