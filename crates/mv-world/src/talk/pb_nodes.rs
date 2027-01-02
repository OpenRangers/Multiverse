//! Пиратская база: «Мне нужны ноды» — покупка узлов из запаса базы за деньги.
//!
//! Строка меню — только при правиле «узлы у пиратов». Партия `п = min(запас, 250)`,
//! цена `Ц = Round(remap(N; рубежи инфляции; 30п · kInflationMin, 30п · kInflationMax))` по номеру идущих суток, скидка
//! `Р` — как у ремонта (по пиратской карьере), цена со скидкой `max(1, Ц − Round(Ц / 100 · Р))`; «да» есть, только если
//! денег хватает. Покупка: деньги −, запас базы −п, пиратская активность +4, узлы — в первую стопку протоплазмы трюма
//! (нет её — новая стопка). Запаса нет — `PBEnd`, а при другой пиратской базе с узлами — ещё `PBEndPlus` (созвездие и
//! имя базы). Рост запаса — в сутках станции (`econ.rs`, `pirate_nodes_cap`).
//!
//! Звук покупки `Sound.Sell` — с ответом (протокол 115).
//!
//! «Подменённое имя» — особый ключ названия типа: база с ним в `PBEndPlus` не
//! выбирается. Наличие базы — по последнему снимку Г6а.

use super::menu::Sec;
use super::{StationTalk, TalkLine, yellow};
use crate::ai::view::SIDE_DOMINATORS;
use crate::econ::{rd, remap};
use crate::model::*;

/// Протоплазма (узлы) — вид предмета.
const PROTOPLASM: u8 = 69;
/// Производитель узлов — доминаторы.
const OWNER_DOM: u8 = 5;

/// Предложение базы: партия, полная цена, скидка в процентах, цена со скидкой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NodesOffer {
    pub batch: i32,
    pub full: i64,
    pub percent: i64,
    pub price: i64,
}

impl World {
    /// Предложение базы `st` игроку `sid`; `None` — запаса нет.
    pub(crate) fn nodes_offer(&self, sid: ShipId, st: ShipId) -> Option<NodesOffer> {
        let stock = i32::from(self.ships.get(&st)?.ai.nodes);
        if stock <= 0 {
            return None;
        }
        let batch = stock.min(self.rules.balance.station_service.batch);
        let g = &self.rules.goods;
        let per = self.rules.balance.station_service.nodes * f64::from(batch);
        let full = i64::from(rd(remap(
            f64::from(self.day),
            g.turns.0,
            g.turns.1,
            per * g.inflation.0,
            per * g.inflation.1,
        )));
        let percent = self.pirate_discount(self.ships.get(&sid)?);
        let cut = Self::pirate_cut(full, percent);
        Some(NodesOffer {
            batch,
            full,
            percent,
            price: (full - cut).max(1),
        })
    }

    /// Другая пиратская база с запасом узлов: звёзды в порядке списка галактики со следующей за
    /// звездой игрока, по кругу (своя — последней); звезда без боя, не под доминаторами, без своей фракции; в ней — первая
    /// по списку пиратская база без подменённого имени и с запасом > 0.
    pub(crate) fn other_nodes_base(&self, sid: ShipId) -> Option<ShipId> {
        let here = self.ships.get(&sid)?.star;
        let stars: Vec<StarId> = self.stars.keys().copied().collect();
        let at = stars.iter().position(|z| *z == here).map_or(0, |i| i + 1);
        (0..stars.len())
            .map(|k| stars[(at + k) % stars.len()])
            .filter(|z| {
                self.stars.get(z).is_some_and(|s| {
                    s.ai.ship_counts[7] > 0
                        && !s.ai.battle
                        && s.ai.control[0] != SIDE_DOMINATORS
                        && !s.ai.faction
                })
            })
            .find_map(|z| {
                self.ships_in_star(z)
                    .find(|b| {
                        b.is_station()
                            && self.station_kind(b.id) == "PB"
                            && b.ai.type_key.is_empty()
                            && b.ai.nodes > 0
                    })
                    .map(|b| b.id)
            })
    }

    /// Покупка: деньги −, запас базы −партия, активность +4, узлы в первую стопку протоплазмы или новую.
    pub(crate) fn buy_base_nodes(&mut self, sid: ShipId, st: ShipId, o: NodesOffer) {
        if let Some(b) = self.ships.get_mut(&st) {
            b.ai.nodes =
                b.ai.nodes
                    .saturating_sub(o.batch.clamp(0, i32::from(u16::MAX)) as u16);
        }
        // Первая протоплазма трюма со второго предмета, любой серии.
        let stack = self.ships.get(&sid).and_then(|s| {
            s.gear
                .equipment
                .iter()
                .skip(1)
                .position(|i| i.kind == PROTOPLASM && !i.installed)
                .map(|k| k + 1)
        });
        let id = if stack.is_none() {
            self.take_item_id()
        } else {
            0
        };
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        s.ai.money = (i64::from(s.ai.money) - o.price).max(0) as u32;
        crate::rank::add_activity(
            s,
            crate::rank::PIRATE,
            self.rules.balance.station_service.seller,
        );
        // Число += партия, цена := 10 · число (накопленная цена теряется), «россыпь», доминаторы; нет стопки — новая.
        match stack {
            Some(k) => {
                let it = &mut s.gear.equipment[k];
                it.size += o.batch;
                it.price = (self.rules.balance.station_service.value * i64::from(it.size))
                    .clamp(0, i64::from(i32::MAX)) as i32;
                it.scatter = true;
                it.owner = OWNER_DOM;
            }
            None => s.gear.equipment.push(GearItem {
                id,
                kind: PROTOPLASM,
                size: o.batch,
                price: (self.rules.balance.station_service.value as i32 * o.batch).max(0),
                owner: OWNER_DOM,
                broken: true,
                scatter: true,
                ..GearItem::default()
            }),
        }
    }

    /// Шаги раздела `Nod`: предложение или «запаса нет», покупка, отказ.
    pub(super) fn base_nodes_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let pre = "FormRuins.PB.Nod.";
        let cont = self.lines("FormRuins.I_Continue");
        let menu = |w: &World| vec![w.section_line(0, &cont, Some(Sec::Menu))];
        let offer = self.nodes_offer(sid, st);
        let (text, answers): (String, Vec<TalkLine>) = match (sec, offer) {
            (Sec::Nod, Some(o)) => {
                let t = self
                    .lines(&format!("{pre}PBStart"))
                    .replace("<Count>", &yellow(&o.batch.to_string()))
                    .replace("<MoneyAll>", &yellow(&o.full.to_string()))
                    .replace("<Percent>", &yellow(&o.percent.to_string()))
                    .replace("<MoneyDec>", &yellow(&o.price.to_string()));
                let money = i64::from(self.ships.get(&sid)?.ai.money);
                let mut answers = Vec::new();
                if money >= o.price {
                    let ok = self.lines(&format!("{pre}PlayerOk"));
                    answers.push(self.section_line(0, &ok, Some(Sec::NodAt(o.batch, o.price))));
                }
                let no = self.lines(&format!("{pre}PlayerNo"));
                answers.push(self.section_line(answers.len() as u32, &no, Some(Sec::NodNo)));
                (t, answers)
            }
            (Sec::Nod, None) => {
                let mut t = self.lines(&format!("{pre}PBEnd"));
                if let Some(b) = self.other_nodes_base(sid) {
                    let star = self.ships[&b].star;
                    let add = self
                        .lines(&format!("{pre}PBEndPlus"))
                        .replace("<ToSector>", &yellow(&self.sector_name(star)))
                        .replace("<ToBase>", &yellow(&self.ships[&b].name));
                    t = format!("{t}\n{add}");
                }
                (t, menu(self))
            }
            (Sec::NodAt(batch, price), Some(o))
                if (*batch, *price) == (o.batch, o.price)
                    && i64::from(self.ships.get(&sid)?.ai.money) >= o.price =>
            {
                self.buy_base_nodes(sid, st, o);
                // Купленная протоплазма показателей не пересчитывает.
                self.keep_measures = true;
                self.station_sound(sid, "Sound.Sell");
                (self.lines(&format!("{pre}PBSell")), menu(self))
            }
            (Sec::NodBuy | Sec::NodAt(..), _) => {
                return Some(self.section_taken(sid, st, Sec::Nod));
            }
            (Sec::NodNo, _) => (self.lines(&format!("{pre}PBAfterNo")), menu(self)),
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
}
