//! Старые партии: что испортили прежние ошибки движка и само уже не пройдёт. Зовётся при загрузке ([`World::after_load`]),
//! каждое правило — только при явном следе своей ошибки, поэтому повторная загрузка и здоровая партия не меняются.
//!
//! До v2.0.5 движок не знал предметов модов: размер у них был 1, цена — около нуля. Прибавки мода уводили и то и другое в
//! минус:
//! - предмет размера −3…0 прибавлял места в трюме;
//! - предмет ценой «минус 27» продавался за четыре миллиарда. Один бот со 100 000 000 поднимал средний капитал в сто раз,
//!   а с ним всё, что считается от капитала: обломок доминатора стоил 457 930.

use crate::ai::view::{LABEL_MILITARY, LABEL_RANGER};
use crate::gov::USELESS;
use crate::model::*;
use crate::scripts::events::{ActFilter, Fire, ON_ITEM_DESTROY};
use mv_script::{Value, Var};
use std::collections::{BTreeMap, BTreeSet};

/// Меньше этого прибавка мода размер не сдвигала.
const SHIFT: i32 = 4;
/// Богатство, которого без той продажи не бывает: деньги корабля при загрузке — не больше 100 000 000.
const ABSURD: i32 = 300_000_000;
/// До этих суток и 99 000 000 — тоже след: у здоровых партий в сутки 1500 богатейшие боты не дошли и до 20 000 000.
const EARLY: u32 = 1500;
const EARLY_MONEY: u32 = 99_000_000;
/// Во сколько раз больше обычных денег своего вида бот становится «наследником».
const RICH: u32 = 10;

const TERMINAL: &str = "Script.Mod_ExpBK";

impl World {
    pub(crate) fn heal_old_party(&mut self) {
        let old_prices = self.heal_prices();
        self.heal_sizes();
        self.heal_rich(old_prices);
        self.heal_space();
        self.heal_capsules();
        self.heal_module_list();
        self.heal_flat_planets();
        self.heal_finds();
        self.heal_lost_goods();
    }

    pub(crate) fn heal_lost_goods(&mut self) {
        const ITEM: u32 = crate::scripts::REF_ITEM;
        fn held(v: &Value, out: &mut BTreeSet<u32>) {
            let raw = match v {
                Value::Dword(x) => *x,
                Value::Int(x) => *x as u32,
                Value::Array(a) => return a.items().iter().for_each(|c| held(&c.value, out)),
                _ => return,
            };
            if raw & crate::scripts::REF_MASK == ITEM {
                out.insert(raw & !crate::scripts::REF_MASK);
            }
        }
        let list = &self.ai.scripts.scripts;
        if !list.iter().any(|r| r.file == TERMINAL) {
            return;
        }
        let mut used = BTreeSet::new();
        for r in list {
            for v in r.init_vars.iter().chain(&r.turn_vars) {
                if r.file != TERMINAL || v.name != "goods" {
                    held(&v.value, &mut used);
                }
            }
        }
        (self.ai.scripts.globals.iter()).for_each(|v| held(&v.value, &mut used));
        used.extend(list.iter().flat_map(|r| &r.items).map(|i| i.id));
        let infos = self.ships.values().flat_map(|s| &s.ai.infos);
        infos
            .flat_map(|i| i.data)
            .for_each(|x| held(&Value::Int(x), &mut used));
        let lost: Vec<u32> = (self.ai.script_items.iter())
            .filter(|(id, it)| it.kind <= 7 && !used.contains(id))
            .map(|(id, _)| *id)
            .collect();
        let sum: i64 = (lost.iter())
            .filter_map(|id| self.ai.script_items.remove(id))
            .map(|it| i64::from(it.price))
            .sum();
        if lost.is_empty() {
            return;
        }
        let ships: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        if let Some(t) = self.treasury.as_mut().filter(|_| !self.private_treasury) {
            *t += sum;
        } else if !ships.is_empty() {
            let part = u32::try_from(sum / ships.len() as i64).unwrap_or(0);
            for id in ships {
                if let Some(s) = self.ships.get_mut(&id) {
                    s.ai.money = s.ai.money.saturating_add(part);
                }
            }
        }
        (self.script_log).push(format!(
            "загрузка: товар терминала ExpBK, партий {}, возвращён деньгами: {sum}",
            lost.len()
        ));
    }

    fn heal_module_list(&mut self) {
        let vault: BTreeSet<&str> = self.ai.vault.iter().map(|x| x.0.as_str()).collect();
        let Some(rec) = (self.ai.scripts.scripts.iter_mut()).find(|r| r.file == "Script.Mod_ExpRC")
        else {
            return;
        };
        let list = |name: &str| -> Option<Vec<Var>> {
            match &rec.init_vars.iter().find(|v| v.name == name)?.value {
                Value::Array(a) => Some(a.items().iter().cloned().collect()),
                _ => None,
            }
        };
        let (Some(keys), Some(names)) = (list("mm_storage"), list("mm_storage_name")) else {
            return;
        };
        // Нулевая ячейка — пустая: счёт мода с единицы.
        let keep: Vec<bool> = (keys.iter().enumerate())
            .map(|(i, k)| i == 0 || matches!(&k.value, Value::Str(s) if vault.contains(s.as_str())))
            .collect();
        if keys.len() != names.len() || keep.iter().all(|&k| k) {
            return;
        }
        for (name, all) in [("mm_storage", keys), ("mm_storage_name", names)] {
            let left = all.into_iter().zip(&keep).filter(|x| *x.1).map(|x| x.0);
            if let Some(v) = rec.init_vars.iter_mut().find(|v| v.name == name) {
                v.value = Value::Array(left.collect());
            }
        }
        self.script_log.push(format!(
            "загрузка: из хранилища микромодулей ExpRC убрано пустых записей: {}",
            keep.iter().filter(|k| !**k).count()
        ));
    }

    fn heal_capsules(&mut self) {
        const FILE: &str = "Script.Mod_ShuBounty";
        // Скрипты выключены — мод о пропаже не узнал бы, а запись пропала бы.
        if !self.act_ready() {
            return;
        }
        let mut there: BTreeSet<u32> = BTreeSet::new();
        self.each_item(&mut |it| {
            there.insert(it.id);
        });
        let lost: Vec<u32> = (self.ai.scripts.scripts.iter())
            .filter(|r| r.file == FILE)
            .flat_map(|r| &r.items)
            .filter(|l| l.id != 0 && !there.contains(&l.id))
            .filter(|l| ActFilter::split(&l.action_text).0.takes(ON_ITEM_DESTROY, 0))
            .map(|l| l.id)
            .collect();
        for &id in &lost {
            self.link_event(id, 0, Fire::bare(ON_ITEM_DESTROY, 0));
        }
        for r in self
            .ai
            .scripts
            .scripts
            .iter_mut()
            .filter(|r| r.file == FILE)
        {
            for l in r.items.iter_mut().filter(|l| lost.contains(&l.id)) {
                l.action_text.clear();
            }
        }
    }

    /// Цена, испорченная старой записью, — заново по блоку предмета; блока нет — 0.
    fn heal_prices(&mut self) -> bool {
        let mut bad: BTreeMap<u32, String> = BTreeMap::new();
        self.each_item(&mut |it| {
            if it.price == BROKEN_PRICE {
                bad.insert(it.id, it.name.clone());
            }
        });
        if bad.is_empty() {
            return false;
        }
        let price: BTreeMap<u32, i32> = (bad.into_iter())
            .map(|(id, name)| {
                let known = self.useless_size(&name) > 0;
                (
                    id,
                    if known {
                        self.parcel_item(&name, id).price
                    } else {
                        0
                    },
                )
            })
            .collect();
        self.each_item(&mut |it| {
            if it.price == BROKEN_PRICE {
                it.price = price.get(&it.id).copied().unwrap_or(0);
            }
        });
        true
    }

    /// Размер предметов модов, ушедший в минус. След ошибки — у вида предмета есть экземпляр размера −4…−1: нулевой
    /// размер сам по себе мод ставит и нарочно (`WeightReserve`). Найденное ещё не подобрано — размер, каким он вышел бы
    /// сейчас, с той же прибавкой мода; у игроков — 1, чтобы трюм не оказался переполнен.
    fn heal_sizes(&mut self) {
        let mut bad: BTreeMap<u32, (String, i32)> = BTreeMap::new();
        self.each_item(&mut |it| {
            if it.kind == USELESS && !it.name.is_empty() && (-SHIFT..=0).contains(&it.size) {
                bad.insert(it.id, (it.name.clone(), it.size));
            }
        });
        let names: BTreeSet<String> = (bad.values())
            .filter(|x| x.1 < 0)
            .map(|x| x.0.clone())
            .collect();
        bad.retain(|_, x| names.contains(&x.0) && self.useless_size(&x.0) > 0);
        if bad.is_empty() {
            return;
        }
        let held: BTreeSet<u32> = (self.players.values())
            .filter_map(|p| self.ships.get(&p.ship))
            .flat_map(|s| s.gear.equipment.iter().chain(&s.gear.artifacts))
            .chain(self.stored_items.iter().map(|x| &x.item))
            .map(|it| it.id)
            .collect();
        let size: BTreeMap<u32, i32> = (bad.iter())
            .map(|(&id, (name, was))| {
                let v = if held.contains(&id) {
                    1
                } else {
                    (self.parcel_item(name, id).size + was - 1).max(1)
                };
                (id, v)
            })
            .collect();
        self.each_item(&mut |it| {
            if let Some(v) = size.get(&it.id).filter(|_| it.kind == USELESS) {
                it.size = *v;
            }
        });
        self.script_log.push(format!(
            "загрузка: размер {} предметов модов исправлен",
            size.len()
        ));
    }

    /// Боты с миллиардами от продажи предмета «за минус»: деньги — как у обычного бота того же вида, средний капитал
    /// пересчитан, подскочившие от него цены мелких предметов — во столько же раз меньше.
    fn heal_rich(&mut self, old_prices: bool) {
        let bot = |s: &Ship| {
            (LABEL_RANGER..=LABEL_MILITARY).contains(&s.look.label)
                && s.player.is_none()
                && !s.human
                && !s.is_station()
        };
        // Сумма до 100 млн законна и в начале игры (ShipMoney).
        // Эту подсказку учитываем только при старых беззнаковых ценах.
        let early = old_prices && self.day < EARLY;
        let affected = |s: &Ship| {
            !(0..=ABSURD).contains(&s.ai.wealth)
                || s.ai.measures.is_some_and(|m| m.wealth > ABSURD)
                || early && s.ai.money >= EARLY_MONEY
        };
        if !self.ships.values().any(|s| bot(s) && affected(s)) {
            return;
        }
        for label in LABEL_RANGER..=LABEL_MILITARY {
            let like = |s: &Ship| bot(s) && s.look.label == label;
            let mut money: Vec<u32> = (self.ships.values())
                .filter(|s| like(s))
                .map(|s| s.ai.money)
                .collect();
            money.sort_unstable();
            let Some(&usual) = money.get(money.len() / 2) else {
                continue;
            };
            let ids: Vec<ShipId> = (self.ships.values())
                .filter(|s| {
                    like(s) && affected(s) && s.ai.money > usual.max(10_000).saturating_mul(RICH)
                })
                .map(|s| s.id)
                .collect();
            for id in ids {
                let s = self.ships.get_mut(&id).expect("корабль из списка");
                self.script_log
                    .push(format!("загрузка: деньги «{}» — {usual}", s.name));
                s.ai.money = usual;
                s.ai.wealth = s.ai.wealth.min(i32::try_from(usual).unwrap_or(i32::MAX));
            }
        }
        let huge = |w: &World| w.galaxy_money(crate::money::Size::Huge, 2).max(1) as f64;
        let was = huge(self);
        self.recount_loaded_capital();
        // Сглаженное богатство помнит ошибку и у уже разорившегося бота.
        for s in self.ships.values_mut().filter(|s| bot(s)) {
            if !(0..=ABSURD).contains(&s.ai.wealth) {
                s.ai.wealth = s.ai.measures.map_or(0, |m| m.wealth.clamp(0, ABSURD));
            }
        }
        let now = huge(self);
        if now * 2.0 > was {
            return;
        }
        self.each_item(&mut |it| {
            if it.kind == USELESS && f64::from(it.price) > now * 3.0 {
                it.price = ((f64::from(it.price) * now / was / 10.0).round() as i32).max(1) * 10;
            }
        });
    }

    /// Предмет в космосе лежит и списком звезды — размер и цена в нём те же.
    fn heal_space(&mut self) {
        let gear = &self.ai.space_gear;
        for st in self.stars.values_mut() {
            for x in st.ai.items.iter_mut().chain(&mut st.ai.flying) {
                if let Some(g) = gear.get(&x.id).filter(|_| x.kind == USELESS) {
                    (x.size, x.price) = (g.size, g.price);
                } else if x.price == BROKEN_PRICE {
                    x.price = 0;
                }
            }
            for x in st.items.iter_mut().filter(|x| x.kind == USELESS) {
                if let Some(g) = gear.get(&x.id) {
                    x.size = g.size;
                }
            }
        }
    }
}
