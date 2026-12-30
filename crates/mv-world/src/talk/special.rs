//! Особая услуга станции — уникальный корабль: у пиратской, военной и научной базы с флагом
//! «спецуслуга» строка «Я бы хотел получить уникальный корабль» перед модернизацией, условия, цена и покупка особого
//! корпуса (тип 9) с модулем `SuperHullPB` / `WB` / `SB` на склад игрока у станции; у пиратской базы — отношения по
//! галактике. Флаг ставят сутки галактики: выбор станции, день следующего спецкорабля и
//! новость 44 — [`World::special_ship_day`].
//!
//! Кооператив: флаг — у станции, услуга одна на всех; первый купивший снимает её для всех.
//!
//! После каждого изменения отношений планет проверяется достижение «ненавистник».

use super::menu::Sec;
use super::{StationTalk, TalkLine, yellow};
use crate::ai::rng::ShipRng;
use crate::ai::view::{LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT, View};
use crate::aidata::GalaxyEvent;
use crate::model::*;

/// Вид новости «особая услуга станции».
pub const NEWS_SPECIAL_SHIP: u8 = 44;
/// Тип особого корпуса.
pub const HULL_SPECIAL: u8 = 9;

/// Требования станции вида `kind`: главная карьера (`None` — любая), место счётчика побед и порог, порог
/// успешных заданий старого списка (`None` — нет), признак `CustomTag` модуля.
struct Terms {
    career: Option<&'static str>,
    kills: (usize, i32),
    quests: Option<usize>,
    tag: &'static str,
}

fn terms(w: &World, kind: &str) -> Option<Terms> {
    let needs = &w.rules.balance.special_hull;
    Some(match kind {
        "PB" => Terms {
            career: Some("Pirate"),
            kills: (4, needs.pirate),
            quests: None,
            tag: "SuperHullPB",
        },
        "WB" => Terms {
            career: Some("Warrior"),
            kills: (1, needs.military),
            quests: None,
            tag: "SuperHullWB",
        },
        "SB" => Terms {
            career: None,
            kills: (2, needs.science),
            quests: Some(needs.jobs),
            tag: "SuperHullSB",
        },
        _ => return None,
    })
}

/// Выполненные условия игрока: карьера (`None` — условия нет), звание, победы, задания (`None` — условия нет).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Met {
    pub career: Option<bool>,
    pub rank: bool,
    pub kills: bool,
    pub quests: Option<bool>,
}

impl Met {
    pub fn all(&self) -> bool {
        self.career != Some(false) && self.rank && self.kills && self.quests != Some(false)
    }
}

/// Корабль под скриптом: абсолютный приказ скрипта или запись в списке кораблей скрипта.
pub(super) fn under_script(w: &World, s: &Ship) -> bool {
    s.ai.script_absolute != 0
        || w.ai
            .script_ships
            .iter()
            .any(|b| b.ship == s.id && b.state > 0)
}

impl World {
    /// Действует ли особая услуга у станции `st`.
    pub fn special_active(&self, st: ShipId) -> bool {
        self.ships.get(&st).is_some_and(|s| s.ai.special_service)
            && terms(self, self.station_kind(st)).is_some()
    }

    pub fn special_hull(&self, st: ShipId, id: u32) -> Option<GearItem> {
        let t = terms(self, self.station_kind(st))?;
        let owner = self.ships.get(&st)?.owner.clamp(0, 7) as u8;
        let (i, m) = self
            .rules
            .shop
            .modules
            .iter()
            .enumerate()
            .find(|(_, m)| m.custom_tag == t.tag)?;
        let v = View::new(self);
        let mut h = crate::birth::hull_item(
            &v,
            HULL_SPECIAL,
            self.rules.balance.special_hull.level,
            self.rules.balance.special_hull.size,
            owner,
            -1,
            id,
        );
        let size = crate::shopdata::module_weight(h.size, m.size);
        h.size = size;
        h.hp = size;
        let floor = self.rules.balance.special_hull.price_floor;
        h.price = crate::shopdata::special_price(h.price.into(), m.cost, floor) as i32;
        h.hull_kind = HULL_SPECIAL;
        h.special = Some(ModRef {
            index: i as i32 + 1,
            hash: m.hash,
        });
        Some(h)
    }

    /// Условия покупки у станции `st` для корабля игрока `sid`: главная карьера, звание коалиции ≥ 5, счётчик
    /// побед, у научной базы — успешные задания старого списка.
    pub fn special_met(&self, sid: ShipId, st: ShipId) -> Option<Met> {
        let t = terms(self, self.station_kind(st))?;
        let s = self.ships.get(&sid)?;
        let done = s.ai.old_quests.iter().filter(|q| q.success).count();
        Some(Met {
            career: t.career.map(|c| crate::gov::main_career(s) == c),
            rank: s.ai.rank >= self.rules.balance.special_hull.rank,
            kills: s.ai.wins[t.kills.0] >= t.kills.1,
            quests: t.quests.map(|n| done >= n),
        })
    }

    /// Шаги особой услуги: «Ask» → `Info` с ответами, «PlayerBuy» → покупка и `AfterBuy`, «PlayerNo» →
    /// `AfterNo`; дальше — меню станции.
    pub(super) fn special_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let kind = self.station_kind(st);
        let t = terms(self, kind)?;
        let key = |n: &str| format!("FormRuins.{kind}.SpecialShip.{n}");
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
        match sec {
            Sec::Special => {
                if !self.special_active(st) {
                    return None;
                }
                // Пробный корпус ради цены: его номер предмета назад не отдаётся.
                let id = self.take_item_id();
                let price = i64::from(self.special_hull(st, id)?.price);
                let met = self.special_met(sid, st)?;
                let money = i64::from(self.ships.get(&sid)?.ai.money);
                let complate = self.lines(&key("Complate"));
                let mark = |ok: Option<bool>| {
                    if ok == Some(true) {
                        complate.clone()
                    } else {
                        String::new()
                    }
                };
                let text = self
                    .lines(&key("Info"))
                    .replace("<Price>", &yellow(&price.to_string()))
                    .replace("<KillCnt>", &yellow(&t.kills.1.to_string()))
                    .replace("<QuestCnt>", &yellow(&t.quests.unwrap_or(0).to_string()))
                    .replace("<PirateComplate>", &mark(met.career))
                    .replace("<WarriorComplate>", &mark(met.career))
                    .replace("<RankComplate>", &mark(Some(met.rank)))
                    .replace("<KillComplate>", &mark(Some(met.kills)))
                    .replace("<QuestComplate>", &mark(met.quests));
                let mut answers: Vec<TalkLine> = Vec::new();
                if met.all() && money >= price {
                    let buy = self.lines(&key("PlayerBuy"));
                    answers.push(self.section_line(0, &buy, Some(Sec::SpecialBuy)));
                }
                let no = self.lines(&key("PlayerNo"));
                answers.push(self.section_line(answers.len() as u32, &no, Some(Sec::SpecialNo)));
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
            Sec::SpecialBuy => {
                // Услуга уже кончилась (её купил другой игрок) или условия не выполнены — меню без изменений.
                if !self.special_active(st) || !self.special_met(sid, st)?.all() {
                    return None;
                }
                // Общая казна могла уйти между вопросом и согласием: услуга остаётся, меню без изменений.
                if !self.special_buy(sid, st) {
                    return None;
                }
                Some(menu(self, self.lines(&key("AfterBuy"))))
            }
            Sec::SpecialNo => Some(menu(self, self.lines(&key("AfterNo")))),
            _ => None,
        }
    }

    /// Покупка уникального корабля: флаг услуги := нет; корпус заново с новым номером; денег хватает —
    /// деньги −цена, корпус на склад игрока у станции (у планеты, если игрок на планете), у пиратской базы — отношения;
    /// иначе услуга остаётся.
    /// `true` — куплен.
    pub fn special_buy(&mut self, sid: ShipId, st: ShipId) -> bool {
        let id = self.take_item_id();
        let Some(hull) = self.special_hull(st, id) else {
            return false;
        };
        let Some(s) = self.ships.get(&sid) else {
            return false;
        };
        let price = i64::from(hull.price);
        if i64::from(s.ai.money) < price {
            return false;
        }
        let (place_kind, place) = match s.planet {
            Some(p) => (0, p),
            None => (1, st),
        };
        if let Some(s) = self.ships.get_mut(&st) {
            s.ai.special_service = false;
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.money = (i64::from(s.ai.money) - price).max(0) as u32;
        }
        self.store(
            sid,
            crate::shipcmd::Place {
                kind: place_kind,
                id: place,
            },
            hull,
        );
        self.rebuild_storage(sid);
        if self.station_kind(st) == "PB" {
            self.special_pb_relations(sid);
        }
        self.script_log.push(format!(
            "особая услуга {st}: уникальный корпус {id} игроку {sid} за {price}"
        ));
        true
    }

    /// Отношения к покупателю после покупки на пиратской базе: планеты и корабли
    /// владельца 1 (виды «рейнджер, пират, транспорт», не под скриптом, со списком отношений) — обычной прибавкой +30 с
    /// обаянием; планеты и такие же корабли владельцев 0, 2, 3, 4 — −50, но не ниже 20 (у кого ≤ 20 — без изменений);
    /// напарник покупателя, у которого отношение стало ≤ 30, — проверка конца напарничества. Корабли других
    /// людей меняются так же. После действий над планетами — событие
    /// `GlobalChangeToPlayerReputation`: [2, 30, маска 2] и [4, 50, маска 29] (режим 4 — «отнять, не ниже 20»).
    fn special_pb_relations(&mut self, sid: ShipId) {
        let Some(idx) = self.ai.ranger_ids.iter().position(|&r| r == sid) else {
            return;
        };
        let charm = self
            .ships
            .get(&sid)
            .map_or(0, |s| crate::ai::buy::skill_of(self, s, 4));
        let up = if charm > 0 {
            self.rules.balance.special_hull.raise
                + crate::econ::rd(
                    f64::from(charm)
                        * f64::from(self.rules.balance.special_hull.raise)
                        * self.rules.balance.special_hull.charm,
                )
        } else {
            self.rules.balance.special_hull.raise
        };
        let (floor, loss) = (
            self.rules.balance.special_hull.floor,
            self.rules.balance.special_hull.loss,
        );
        let down = |old: i32| {
            if old <= floor {
                old
            } else {
                (old - loss).max(floor)
            }
        };
        for p in self.planets.values_mut() {
            if p.owner == 1
                && let Some(v) = p.ai.relations.get_mut(idx)
            {
                *v = (i32::from(*v) + up).clamp(0, 100) as u8;
            }
        }
        self.ach_hater(sid);
        self.ai.events.push(GalaxyEvent {
            texts: Vec::new(),
            kind: "GlobalChangeToPlayerReputation".into(),
            day: self.day as i32,
            data: vec![2, self.rules.balance.special_hull.raise, 1 << 1],
        });
        for p in self.planets.values_mut() {
            if matches!(p.owner, 0 | 2 | 3 | 4)
                && let Some(v) = p.ai.relations.get_mut(idx)
            {
                *v = down(i32::from(*v)).clamp(0, 100) as u8;
            }
        }
        self.ach_hater(sid);
        self.ai.events.push(GalaxyEvent {
            texts: Vec::new(),
            kind: "GlobalChangeToPlayerReputation".into(),
            day: self.day as i32,
            data: vec![4, self.rules.balance.special_hull.loss, 0b1_1101],
        });
        let ids: Vec<ShipId> = self
            .ships
            .values()
            .filter(|s| {
                matches!(s.look.label, LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE)
                    && (0..=4).contains(&s.owner)
                    && s.id != sid
                    && !under_script(self, s)
            })
            .map(|s| s.id)
            .collect();
        let mut mates = Vec::new();
        for id in ids {
            let Some(s) = self.ships.get_mut(&id) else {
                continue;
            };
            let owner = s.owner;
            let mate = s.ai.partner == sid;
            if let Some(v) = s.ai.relations.get_mut(idx) {
                let old = i32::from(*v);
                *v = if owner == 1 { old + up } else { down(old) }.clamp(0, 100) as u8;
                if owner != 1 && mate && *v <= self.rules.balance.special_hull.leave {
                    mates.push(id);
                }
            }
        }
        for id in mates {
            self.partner_leave_check(id);
        }
    }

    /// Сутки галактики, вид 44: только при своих правилах с настройкой «особые корабли» и в дни `N mod 16 = 0`. День следующего спецкорабля 0 — он := `Si[0, 365](id игрока xor
    /// ЗГ) + 2125`; `N` меньше — выход. Иначе зерно `z = id игрока xor ЗГ xor N`, день := `I[0, 365](z) + день + 365`;
    /// обход звёзд и их кораблей по порядку: у PB / SB / WB с действующей услугой — вид «занят», прочие (не под
    /// скриптом, в обычном космосе) — кандидат своего вида: первая сразу, следующая — если `I[0, 100](z) < 50`.
    /// Кандидаты свободных видов (PB, SB, WB) — станция `[I[0, 100·k − 1](z) div 100]`, услуга := действует, новость
    /// 44 с сообщением.
    pub fn special_ship_day(&mut self) {
        let on = matches!(self.ai.rules.as_slice(), [on, ..] if *on != 0)
            && self.ai.rules.get(24).is_some_and(|&b| b != 0);
        let n = self.day as i32;
        if !on || n % self.rules.balance.special_hull.period != 0 {
            return;
        }
        let player = self
            .players
            .values()
            .next()
            .map(|p| p.ship)
            .or(self.local_ship)
            .unwrap_or(0);
        let base = player ^ self.ai.seed as u32;
        if self.ai.next_special_day == 0 {
            self.ai.next_special_day =
                crate::news::si(0, self.rules.balance.special_hull.spread, base)
                    + self.rules.balance.special_hull.start;
        }
        if n < self.ai.next_special_day {
            return;
        }
        let mut z = ShipRng(base ^ n as u32);
        self.ai.next_special_day = z.int(0, self.rules.balance.special_hull.spread)
            + self.ai.next_special_day
            + self.rules.balance.special_hull.interval;
        const ORDER: [&str; 3] = ["PB", "SB", "WB"];
        let mut busy = [false; 3];
        let mut cand: [Option<ShipId>; 3] = [None; 3];
        let stars: Vec<StarId> = self.stars.keys().copied().collect();
        for star in stars {
            let mut ships: Vec<&Ship> = self.ships.values().filter(|s| s.star == star).collect();
            ships.sort_by_key(|s| s.list_pos);
            for s in ships {
                let Some(k) = ORDER.iter().position(|k| *k == self.station_kind(s.id)) else {
                    continue;
                };
                if !s.is_station() {
                    continue;
                }
                if s.ai.special_service {
                    busy[k] = true;
                    continue;
                }
                // Станция с переопределённым ключом вида (`ShipType(к, ключ)`) — не кандидат.
                if under_script(self, s)
                    || s.hyper
                    || s.planet.is_some()
                    || !s.ai.type_key.is_empty()
                {
                    continue;
                }
                if cand[k].is_none() || z.int(0, 100) < self.rules.balance.special_hull.change {
                    cand[k] = Some(s.id);
                }
            }
        }
        let free: Vec<ShipId> = (0..3)
            .filter(|&k| !busy[k])
            .filter_map(|k| cand[k])
            .collect();
        if free.is_empty() {
            return;
        }
        let pick = z.int(0, 100 * free.len() as i32 - 1) / 100;
        let st = free[pick as usize];
        let Some(s) = self.ships.get_mut(&st) else {
            return;
        };
        s.ai.special_service = true;
        let (name, star) = (s.name.clone(), s.star);
        let key = format!("FormRuins.{}.SpecialShip.News", self.station_kind(st));
        let off = (n / self.rules.balance.special_hull.seed_period).wrapping_mul(self.ai.seed);
        let subs = [
            ("Name", name),
            ("Star", self.star_name(star)),
            ("Sector", self.sector_name(star)),
        ];
        self.galaxy_news(NEWS_SPECIAL_SHIP, &key, off, &subs, true);
        self.script_log
            .push(format!("вид 44: особая услуга у станции {st}"));
    }
}
