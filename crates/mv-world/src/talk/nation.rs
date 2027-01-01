//! Пиратская база: «Меня интересует смена подданства» и итог экрана выбора лица
//! `ML.SelectFace`.
//!
//! «Да» открывает у клиента экран выбора лица: разговор кончается выходом `face` (ответов нет, текст прежний), цены по
//! расам — [`World::nation_prices`]. Итог экрана — [`Command::ChangeNation`](crate::cmd::Command::ChangeNation):
//! выбор (раса, портрет, имя) или отказ; мир проверяет, что разговор ждёт экрана, имя и деньги.
//!
//! Событие содержит только новую расу. Считаются свои смены за год. «За последние 365
//! суток» — `N − день ≤ 365`, как у смены стороны (`side.rs`); счётчик смен подданства игрока ведётся
//! (`AiShip::nation_changes`, из сейва — счётчик записи игрока), смена — `MANYFACES` +1; число портретов расы — данные
//! клиента, портрет не проверяется (только `≥ 0`).

use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::ai::view::{LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT, OWNER_PIRATES};
use crate::cmd::Reject;
use crate::model::*;
use crate::money::Size;
use serde::{Deserialize, Serialize};

/// Расы 0…4: ключи `Choose<раса>`, `AfterOperation<раса>`, `<Money<раса>>`.
const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
/// Вид события галактики смены подданства.
pub const EVENT: &str = "PlayerChangesNationality";
/// Выход разговора: открыть экран выбора лица.
pub const FACE_EXIT: &str = "face";
/// Длина имени.
pub const NAME_MAX: usize = 13;

/// Выбор экрана лица: раса 0…4, портрет, имя.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NationPick {
    pub race: u8,
    pub face: i32,
    pub name: String,
}

/// Имя годно: после обрезки пробелов непустое, не длиннее 13, без `< > { }`.
pub fn name_ok(name: &str) -> bool {
    let t = name.trim();
    !t.is_empty()
        && name.chars().count() <= NAME_MAX
        && !name.chars().any(|c| c.is_control() || "<>{}".contains(c))
}

impl World {
    /// В .sav и прежних .mvsave события не содержат владельца. Только при чтении такого файла
    /// начинаем с прежней общей истории. Дальше у каждого игрока своя, в том числе пустая.
    pub fn restore_nation_days(&mut self) {
        let past: Vec<_> = self
            .ai
            .events
            .iter()
            .filter(|e| e.kind == EVENT)
            .map(|e| e.day)
            .collect();
        for s in self
            .ships
            .values_mut()
            .filter(|s| s.human && s.ai.nation_days.is_none())
        {
            s.ai.nation_days = Some(past.clone());
        }
    }

    /// Смены подданства этого игрока за год. Общий счётчик достижений хранит все годы.
    pub fn nation_changes(&self, sid: ShipId) -> usize {
        self.ships
            .get(&sid)
            .and_then(|s| s.ai.nation_days.as_deref())
            .unwrap_or_default()
            .iter()
            .filter(|&&d| {
                i64::from(self.day) - i64::from(d) <= self.rules.balance.station_service.memory
            })
            .count()
    }

    /// Цены смены подданства игрока `sid` по расам: «большие деньги» масштаба = раса, `Round(Б · 1,5^k)`.
    pub fn nation_prices(&self, sid: ShipId) -> [i64; 5] {
        let f = self
            .rules
            .balance
            .station_service
            .nation
            .powi(self.nation_changes(sid).min(64) as i32);
        std::array::from_fn(|r| {
            (self.galaxy_money(Size::Big, r as u8) as f64 * f).round_ties_even() as i64
        })
    }

    /// Шаги раздела `ChangeNationality`.
    pub(super) fn nation_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let pre = "FormRuins.PB.ChangeNationality.";
        let prices = self.nation_prices(sid);
        let money = i64::from(self.ships.get(&sid)?.ai.money);
        let (text, answers, exit): (String, Vec<TalkLine>, Option<String>) = match sec {
            Sec::Nation | Sec::NationOk => {
                // Подряд, без своего перевода строки: пустую строку даёт конец первого текста.
                let mut t = format!(
                    "{}{}",
                    self.lines(&format!("{pre}AnswerChangeNationality")),
                    self.lines(&format!("{pre}PBNext"))
                );
                for (r, name) in RACES.iter().enumerate() {
                    t = t.replace(&format!("<Money{name}>"), &super::number(prices[r]));
                }
                let cheapest = prices.iter().copied().min().unwrap_or(0);
                if matches!(sec, Sec::NationOk) && cheapest <= money {
                    // Согласие — экран выбора лица поверх разговора.
                    (t, Vec::new(), Some(FACE_EXIT.to_string()))
                } else {
                    let ok = self.lines(&format!("{pre}PlayerOk"));
                    let no = self.lines(&format!("{pre}PlayerNo"));
                    let answers = vec![
                        self.section_line(0, &ok, (cheapest <= money).then_some(Sec::NationOk)),
                        self.section_line(1, &no, Some(Sec::NationNo)),
                    ];
                    (t, answers, None)
                }
            }
            Sec::NationNo => (self.nation_refusal(), self.nation_continue(), None),
            _ => return None,
        };
        Some(StationTalk {
            station: st,
            text: self.fill(sid, st, &text),
            answers,
            exit,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        })
    }

    /// Отказ: `PBAfterNo`, при разгромленной коалиции — `PBAfterNoAlt`.
    fn nation_refusal(&self) -> String {
        let lost = self.ai.boss_turns.get(13).copied().unwrap_or(0) != 0;
        let key = if lost { "PBAfterNoAlt" } else { "PBAfterNo" };
        self.lines(&format!("FormRuins.PB.ChangeNationality.{key}"))
    }

    /// «Продолжить» — снова меню станции.
    fn nation_continue(&self) -> Vec<TalkLine> {
        let cont = self.lines("FormRuins.I_Continue");
        vec![self.section_line(0, &cont, Some(Sec::Menu))]
    }

    /// Итог экрана выбора лица: разговор игрока `player` ждёт экрана ([`FACE_EXIT`]);
    /// `None` — отказ; выбор — проверки имени, расы и денег, затем смена и текст `AfterOperation<Раса>`.
    pub(crate) fn nation_command(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        pick: Option<&NationPick>,
    ) -> Result<(), Reject> {
        let talk = self
            .players
            .get(&player)
            .and_then(|p| p.station.clone())
            .filter(|t| t.exit.as_deref() == Some(FACE_EXIT))
            .ok_or(Reject::NoTalk)?;
        self.talk_here(player, sid, &talk)?;
        let st = talk.station;
        if let Some(p) = self.players.get_mut(&player) {
            p.talk_sound = None;
        }
        let text = match pick {
            None => self.nation_refusal(),
            Some(p) => {
                let r = usize::from(p.race);
                if r >= RACES.len() || p.face < 0 || !name_ok(&p.name) {
                    return Err(Reject::NoAnswer);
                }
                let price = self.nation_prices(sid)[r];
                let money = i64::from(self.ships.get(&sid).ok_or(Reject::NoPlayer)?.ai.money);
                if price > money {
                    return Err(Reject::NoMoney);
                }
                self.change_nation(sid, p, price);
                self.lines(&format!(
                    "FormRuins.PB.ChangeNationality.AfterOperation{}",
                    RACES[r]
                ))
            }
        };
        // Под ответом — сразу меню станции, как после любого раздела.
        let next = self.station_build(sid, st, Some(self.fill(sid, st, &text)));
        if let Some(p) = self.players.get_mut(&player) {
            p.station = Some(next);
        }
        Ok(())
    }

    /// Смена подданства: раса, портрет, имя; владелец := раса (если игрок не пират);
    /// деньги − цена; пиратская активность +8; болезни, которых у новой расы быть не может и которые не дошли до 100, —
    /// сброшены; отношения: планеты и корабли коалиции — не ниже 70, главная пиратская и корабли клана — не ниже 45.
    /// Корабли в обоих случаях — рейнджеры, пираты, транспорты, лайнеры и дипломаты не под скриптом: военные и станции не
    /// меняются. События: массовое изменение планет `[1, 70, 31]` с проверкой «ненавистник», звук, [`EVENT`].
    fn change_nation(&mut self, sid: ShipId, pick: &NationPick, price: i64) {
        let r = i32::from(pick.race);
        let mut pending_ach = false;
        if let Some(s) = self.ships.get_mut(&sid) {
            s.race = r;
            s.ai.face = pick.face;
            s.name = pick.name.trim().to_string();
            if s.owner != OWNER_PIRATES {
                s.owner = r;
            }
            s.ai.money = (i64::from(s.ai.money) - price).max(0) as u32;
            // Счётчик смен подданства +1.
            s.ai.nation_changes = s.ai.nation_changes.saturating_add(1);
            s.ai.nation_days
                .get_or_insert_with(Vec::new)
                .push(self.day as i32);
            crate::rank::add_activity(
                s,
                crate::rank::PIRATE,
                self.rules.balance.station_service.pirate,
            );
            pending_ach = true;
            s.ai.health.fill();
            for k in 1..=12usize {
                let can = self.rules.balance.medicine.illnesses[k - 1].races & (1 << r) != 0;
                if !can && s.gear.health.get(k - 1).is_some_and(|p| *p < 100.0) {
                    s.gear.health[k - 1] = 0.0;
                    s.ai.health.sources[k - 1].clear();
                }
            }
        }
        if pending_ach {
            self.ach_add(sid, "MANYFACES", 1);
        }
        self.nation_relations(sid);
        self.station_sound(sid, "Sound.Sell");
        self.ai.events.push(crate::aidata::GalaxyEvent {
            texts: Vec::new(),
            kind: EVENT.into(),
            day: self.day as i32,
            data: vec![r],
        });
    }

    /// Корабли массового изменения отношений: рейнджеры, пираты, транспорты, лайнеры и дипломаты
    /// всех звёзд, кроме самого `sid` и кораблей, привязанных к скрипту и под его управлением.
    pub(crate) fn mass_ships(&self, sid: ShipId) -> Vec<ShipId> {
        self.ships
            .values()
            .filter(|s| {
                s.id != sid
                    && matches!(s.look.label, LABEL_RANGER | LABEL_PIRATE | LABEL_TRANSPORT)
                    && !self.script_led(s)
            })
            .map(|s| s.id)
            .collect()
    }

    /// Отношения к игроку `sid` после смены подданства — режим «не ниже», без обаяния.
    fn nation_relations(&mut self, sid: ShipId) {
        let Some(i) = self.ai.ranger_ids.iter().position(|x| *x == sid) else {
            return;
        };
        for p in self.planets.values_mut() {
            let floor = if p.ai.main_pirate {
                self.rules.balance.station_service.hostile
            } else if (0..=4).contains(&p.owner) {
                self.rules.balance.station_service.friendly
            } else {
                continue;
            };
            if let Some(x) = p.ai.relations.get_mut(i) {
                *x = (*x).max(floor);
            }
        }
        self.ach_hater(sid);
        self.reputation_event(
            1,
            i32::from(self.rules.balance.station_service.friendly),
            31,
        );
        for id in self.mass_ships(sid) {
            let Some(s) = self.ships.get_mut(&id) else {
                continue;
            };
            let floor = match s.owner {
                OWNER_PIRATES => self.rules.balance.station_service.hostile,
                0..=4 => self.rules.balance.station_service.friendly,
                _ => continue,
            };
            if let Some(x) = s.ai.relations.get_mut(i) {
                *x = (*x).max(floor);
            }
        }
    }
}
