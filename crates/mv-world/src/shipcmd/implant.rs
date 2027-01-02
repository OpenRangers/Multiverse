//! Вживление микромодуля игроком: модуль (вид 71) из трюма кладут на надетое
//! снаряжение, орудие, корпус или предмет в трюме; модуль подходит — предмет получает его (вес, цена, прибавки — как у
//! обычного микромодуля свежего предмета, `crate::ai::buy::install`), модуль исчезает. Снять модуль нельзя.
//!
//! Модуль — из трюма корабля экрана или со склада места, где стоит игрок. Корабль экрана — свой, станция или свой транклюкатор: событие 42 — ему.
//!
//! «Да» — сначала событие скрипта 42 `OnPlayerUseMM` кораблю игрока, затем вживление; код события мог убрать предмет или модуль — тогда ничего.
//!
//! Особый модуль предмета может запретить вживление через `BlockMM` своего шаблона.
//! Заявки аркадных боёв после передачи в очередь проверяет сервер.

use crate::ai::view::View;
use crate::cmd::Reject;
use crate::model::*;
use crate::shopdata::ModuleItem;
use crate::speed::HULL;

/// Правило партии «смена снаряжения в боях» (`ABChangeEq`).
pub(super) const EQUIP_IN_BATTLE: usize = 36;

/// Предмет-микромодуль.
pub(crate) const MODULE: u8 = 71;

impl World {
    /// Заявка корабля или заказ скрипта до передачи в серверную очередь аркады.
    pub(super) fn waits_for_arcade(&self, sid: ShipId) -> bool {
        self.arcade_calls.iter().any(|call| call.owner == sid)
            || self
                .ai
                .ab
                .orders
                .iter()
                .any(|o| o.owner.or_else(|| crate::scripts::script_player(self)) == Some(sid))
    }

    /// Модуль `m` (предмет вида 71) подходит предмету `it`: снаряжение, орудие или корпус без микромодуля; вид
    /// в `Equipments`, производитель, серия и фракция — по `Owner` шаблона; модуль с бонусом акрина —
    /// только на предмет с особым модулем.
    pub fn module_fits(&self, m: &GearItem, it: &GearItem) -> bool {
        m.kind == MODULE
            && m.mm
                .and_then(|r| usize::try_from(r.index - 1).ok())
                .is_some_and(|pos| self.module_fitter(it)(pos))
    }

    /// Шаблон номер `n` (с 0) подходит предмету по виду и изготовителю ([`crate::shopdata::MicroModule::suits_item`]);
    /// номера вне таблицы — нет.
    pub(crate) fn module_suits_item(&self, n: usize, it: &GearItem) -> bool {
        let names = self.module_tokens(it);
        let tokens: Vec<&str> = names.iter().map(String::as_str).collect();
        (self.rules.shop.modules.get(n)).is_some_and(|t| t.suits_item(&tokens, &it.into()))
    }

    /// Проверка «подходит» для предмета `it`: место шаблона в таблице модулей → ставится ли он. То, что зависит только от
    /// предмета, считается один раз — перебор «под предмет» спрашивает о сотнях шаблонов.
    pub(crate) fn module_fitter<'a>(&'a self, it: &'a GearItem) -> impl Fn(usize) -> bool + 'a {
        let open = (HULL..=crate::custom_weapons::KIND).contains(&it.kind)
            && it.mm.is_none()
            && !self.special_blocks_module(it);
        let names = self.module_tokens(it);
        move |pos| {
            let Some(t) = self.rules.shop.modules.get(pos).filter(|_| open) else {
                return false;
            };
            let r = ModRef {
                index: pos as i32 + 1,
                hash: t.hash,
            };
            let akrin = self.template(&r).is_some_and(|x| {
                x.bon.contains_key("bonExtraAkrinEff") || x.bon.contains_key("bonExtraAkrinPenalty")
            });
            if akrin && it.special.is_none() {
                return false;
            }
            let tokens: Vec<&str> = names.iter().map(String::as_str).collect();
            t.fits_item(&tokens, &it.into())
        }
    }

    /// Особый модуль предмета занимает место обычного: `BlockMM` его шаблона не 0.
    pub(crate) fn special_blocks_module(&self, it: &GearItem) -> bool {
        self.blocks_module(it.special)
    }

    /// [`World::special_blocks_module`] по самой ссылке на особый модуль — у предложения магазина предмета ещё нет.
    pub(crate) fn blocks_module(&self, special: Option<ModRef>) -> bool {
        let (Some(special), Some(blocks)) = (special, self.cfg_lang.block("MicroModuls")) else {
            return false;
        };
        let hash = self
            .rules
            .shop
            .module_by(&special)
            .map_or(special.hash, |m| m.hash);
        let block = blocks
            .items
            .iter()
            .find(|(name, _)| crate::scripts::api_more6::module_block_hash(name) == hash);
        matches!(block, Some((_, crate::cfgtree::CfgNode::Block(block))) if block
            .get("BlockMM")
            .and_then(|v| v.trim().parse::<i32>().ok())
            .is_some_and(|v| v != 0))
    }

    /// Предложение магазина изготовителя `maker` с особым модулем `special` для проверки обычного модуля: есть ли особый и не запрещает ли он обычный.
    pub(crate) fn module_offer(&self, maker: u8, special: Option<ModRef>) -> ModuleItem<'static> {
        ModuleItem {
            special: special.is_some(),
            taken: self.blocks_module(special),
            ..ModuleItem::made_by(maker)
        }
    }

    /// То же по месту особого модуля в таблице (с 0) — [`crate::ai::shop::Offer::special`].
    pub(crate) fn module_offer_at(&self, maker: u8, place: Option<i32>) -> ModuleItem<'static> {
        self.module_offer(maker, place.map(ModRef::at_place))
    }

    /// Номера предметов корабля экрана `sid`, которым подходит модуль `m` игрока корабля `me`: надетое снаряжение и
    /// орудия (в гипере и перед боем аркады отказ даёт сама команда), корпус, предметы трюма (не в гипере и без ждущего
    /// или идущего аркадного боя).
    pub fn module_targets(&self, me: ShipId, sid: ShipId, m: &GearItem) -> Vec<u32> {
        let Some(s) = self.ships.get(&sid) else {
            return Vec::new();
        };
        let hold = !s.hyper && !self.module_waits(me, sid);
        let hull = super::own_hull(&s.gear.equipment);
        s.gear
            .equipment
            .iter()
            .filter(|it| it.id != m.id && (it.installed || Some(it.id) == hull || hold))
            .filter(|it| self.module_fits(m, it))
            .map(|it| it.id)
            .collect()
    }

    /// Места схемы корабля экрана `sid` сейчас не дают вживить модуль и перелить цистерну в надетый
    /// бак игроку корабля `me`: гипер, ждущий или идущий бой аркады — отказ, как при любой смене снаряжения, если правило партии её не разрешает.
    pub fn module_slots_locked(&self, me: ShipId, sid: ShipId) -> bool {
        !self.rule_on(EQUIP_IN_BATTLE)
            && (self.either_in_hyper(me, sid) || self.module_waits(me, sid))
    }

    /// В гипере игрок корабля `me` или сам корабль экрана `sid`.
    pub(super) fn either_in_hyper(&self, me: ShipId, sid: ShipId) -> bool {
        [me, sid]
            .iter()
            .any(|id| self.ships.get(id).is_some_and(|s| s.hyper))
    }

    /// Бой аркады ждёт игрока корабля `me` или идёт с экраном корабля `sid`.
    pub fn module_waits(&self, me: ShipId, sid: ShipId) -> bool {
        self.waits_for_arcade(me) || self.arcade_equip.contains_key(&sid)
    }

    /// Вживить модуль `module` из трюма или со склада места в
    /// предмет `item` корабля экрана `sid`; склад и бои аркады — игрока корабля `me`.
    pub(crate) fn implant(
        &mut self,
        me: ShipId,
        sid: ShipId,
        module: u32,
        item: u32,
    ) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let in_hold = s
            .gear
            .equipment
            .iter()
            .find(|i| i.id == module && i.kind == MODULE && !i.installed)
            .cloned();
        let (m, mut stored) = match in_hold {
            Some(m) => (m, None),
            None => {
                let Some(super::Spot::Store(i)) = self.find_held(me, sid, module) else {
                    return Err(Reject::NoItem);
                };
                let m = self.stored_items[i].item.clone();
                if m.kind != MODULE {
                    return Err(Reject::NoItem);
                }
                (m, Some(i))
            }
        };
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let k = s
            .gear
            .equipment
            .iter()
            .position(|i| i.id == item)
            .ok_or(Reject::NoItem)?;
        let mut k = k;
        let mut it = s.gear.equipment[k].clone();
        // В гипере и перед боем аркады: место схемы — отказ, если нет правила партии; ячейка трюма —
        // никогда; корпус — без проверки.
        let own_hull = super::own_hull(&s.gear.equipment) == Some(it.id);
        let in_hold = !it.installed && !own_hull;
        let worn = it.installed && !own_hull;
        if (in_hold && self.module_waits(me, sid)) || (worn && self.module_slots_locked(me, sid)) {
            return Err(Reject::InHyper);
        }
        if (in_hold && s.hyper) || !self.module_fits(&m, &it) {
            return Err(Reject::NoUse);
        }
        let mut pos =
            m.mm.and_then(|r| usize::try_from(r.index.checked_sub(1)?).ok())
                .ok_or(Reject::NoUse)?;
        // П. 1 «Да»: событие 42 — итог не читается; после кода предмет и модуль берутся заново.
        if self.act_codes_exist() {
            use crate::scripts::{REF_ITEM, events::ON_PLAYER_USE_MM};
            use mv_script::Value;
            self.ship_event(
                sid,
                ON_PLAYER_USE_MM,
                Value::Dword(REF_ITEM | item),
                Value::Dword(REF_ITEM | module),
                0,
            );
            let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
            let Some(k2) = s.gear.equipment.iter().position(|i| i.id == item) else {
                return Ok(());
            };
            it = s.gear.equipment[k2].clone();
            // Событие могло сдвинуть ячейку склада или изменить сам модуль.
            let actual = if stored.is_some() {
                let Some(super::Spot::Store(i)) = self.find_held(me, sid, module) else {
                    return Ok(());
                };
                stored = Some(i);
                &self.stored_items[i].item
            } else {
                let Some(m) = s
                    .gear
                    .equipment
                    .iter()
                    .find(|i| i.id == module && !i.installed)
                else {
                    return Ok(());
                };
                m
            };
            if actual.kind != MODULE || !self.module_fits(actual, &it) {
                return Ok(());
            }
            let Some(current) = actual
                .mm
                .and_then(|r| usize::try_from(r.index.checked_sub(1)?).ok())
            else {
                return Ok(());
            };
            pos = current;
            k = k2;
        }
        let t = self
            .rules
            .shop
            .modules
            .get(pos)
            .ok_or(Reject::NoUse)?
            .clone();
        crate::ai::buy::install(&View::new(self), &mut it, pos, &t);
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        s.gear.equipment[k] = it;
        let used = match stored {
            Some(i) => Some(self.stored_items.remove(i).item),
            None => {
                let p = s.gear.equipment.iter().position(|i| i.id == module);
                p.map(|p| s.gear.equipment.remove(p))
            }
        };
        // Модуль вживлён и уничтожен — событие 40 после 42, пересчёт — за ним.
        if let Some(m) = used {
            self.destroyed_gear(&m);
        }
        self.refresh(sid);
        Ok(())
    }
}
