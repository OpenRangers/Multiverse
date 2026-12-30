//! Места событий кодов действий в мире вне боя: уничтожение предмета (40), надел и
//! снял (44, 45), новая запись склада (35), выброс (33 летящий, 34 рядом с игроком), подбор крюком (15), смена корпуса
//! (41), покупка (43), смена снаряжения в обход экрана (52), награда (57).
//!
//! Итог выброса и подбора (`drop_result`): 0 — как без скрипта; < 0 — предмет уничтожается (событие 40); > 0 — предмет
//! жив вне корабля и звезды (в мире — среди предметов скриптов, `ai.script_items`).
//!
//! Решения движка:
//! - товар склада не предмет: у события 35 новой записи товара объект 1 — 0;
//! - надел и снял у кораблей ИИ: раскладка «надеть лучшее» записывает каждое своё действие (`ShipAi::wear_log`), события
//!   идут по этой записи, когда итог занесён в мир ([`World::wear_replay`]); изменения мимо раскладки (продано, выброшено,
//!   куплено сразу надетым) — по разнице до и после.

use crate::model::*;
use crate::scripts::events::*;
use crate::scripts::{REF_ITEM, REF_PLANET, REF_SHIP};
use crate::speed::HULL;
use mv_script::Value;

fn item_ref(id: u32) -> Value {
    Value::Dword(if id == 0 { 0 } else { REF_ITEM | id })
}

/// Место склада (вид 0 — планета, 1 — станция) ссылкой скрипта.
pub(crate) fn place_ref((kind, id): (u8, u32)) -> Value {
    Value::Dword(if kind == 0 {
        REF_PLANET | id
    } else {
        REF_SHIP | id
    })
}

/// Действия раскладки, после которой надето то же, что было: по порядку трюма снимаются все орудия
/// и снаряжение видов 43…49 не из слотов, орудия надеваются заново, по видам снимается и надевается стоящее в слоте; затем
/// снимаются все артефакты и надеваются прежние.
pub(crate) fn rewear(s: &Ship) -> Vec<(u32, bool)> {
    wear_actions(
        (&s.gear.equipment, &s.gear.equipment),
        (&s.gear.artifacts, &s.gear.artifacts),
    )
}

/// То же для раскладки, сменившей снаряжение и артефакты с `.0` на `.1` (порядок списков прежний).
pub(crate) fn wear_actions(
    (eq, eq_now): (&[GearItem], &[GearItem]),
    (arts, arts_now): (&[GearItem], &[GearItem]),
) -> Vec<(u32, bool)> {
    use crate::shipcmd::is_weapon;
    let on = |list: &[GearItem], pick: &dyn Fn(u8) -> bool| -> Vec<(u32, bool)> {
        list.iter()
            .filter(|i| i.installed && pick(i.kind))
            .map(|i| (i.id, true))
            .collect()
    };
    let mut log = strip_actions(eq);
    log.extend(on(eq_now, &is_weapon));
    for kind in 43..=49 {
        let slot = eq.iter().filter(|i| i.installed && i.kind == kind);
        log.extend(slot.map(|i| (i.id, false)));
        log.extend(on(eq_now, &|k| k == kind));
    }
    log.extend(arts.iter().map(|i| (i.id, false)));
    log.extend(on(arts_now, &|_| true));
    log
}

/// Первый проход раскладки по трюму `eq`: «снять» у всех орудий и у снаряжения видов 43…49, кроме стоящего в слоте.
pub(crate) fn strip_actions(eq: &[GearItem]) -> Vec<(u32, bool)> {
    eq.iter()
        .filter(|i| {
            crate::shipcmd::is_weapon(i.kind) || (43..=49).contains(&i.kind) && !i.installed
        })
        .map(|i| (i.id, false))
        .collect()
}

impl World {
    /// Есть ли в галактике игрок (события 40, 44, 45 без игрока не шлются).
    fn any_player(&self) -> bool {
        self.ships.values().any(|s| self.is_player_ship(s))
    }

    /// Событие 40 `OnItemDestroy`: у предмета с кодом из данных — Д, затем П; у прочих — П. Без корабля, объектов
    /// нет, каждая с нуля.
    pub(crate) fn destroyed_event(&mut self, kind: u8, name: &str, id: u32) {
        if id == 0 || !self.act_ready() || !self.any_player() {
            return;
        }
        let f = Fire::bare(ON_ITEM_DESTROY, 0);
        self.data_event((kind, name, id), 0, f.clone());
        self.link_event(id, 0, f);
    }

    pub(crate) fn destroyed_gear(&mut self, it: &GearItem) {
        self.destroyed_event(it.kind, &it.name, it.id);
    }

    /// Корабль `s` убран из галактики: его предметы (снаряжение, артефакты, магазин) уничтожены — событие 40 каждому.
    pub(crate) fn ship_items_gone(&mut self, s: &Ship) {
        if !self.act_ready() {
            return;
        }
        for it in s
            .gear
            .equipment
            .iter()
            .chain(&s.gear.artifacts)
            .chain(&s.shop)
        {
            if self.item_has_act(it.kind, &it.name, it.id) {
                self.destroyed_gear(it);
            }
        }
    }

    /// События 44 `OnItemEquip` / 45 `OnItemDeEquip`: П, затем Д, без корабля, каждая с нуля.
    pub(crate) fn equip_event(&mut self, it: &GearItem, on: bool) {
        if it.id == 0 || !self.act_ready() || !self.any_player() {
            return;
        }
        let f = Fire::bare(if on { ON_ITEM_EQUIP } else { ON_ITEM_DE_EQUIP }, 0);
        self.link_event(it.id, 0, f.clone());
        self.data_event((it.kind, &it.name, it.id), 0, f);
    }

    /// Есть ли в мире код предмета, который берёт события 44 или 45: без него раскладки действий не записывают.
    pub(crate) fn wear_codes(&self) -> bool {
        let takes = |f: ActFilter| f.takes(ON_ITEM_EQUIP, 0) || f.takes(ON_ITEM_DE_EQUIP, 0);
        self.ai.scripts_on
            && (self.act_blocks.values().any(|d| takes(d.filter))
                || (self.ai.scripts.scripts.iter())
                    .flat_map(|r| &r.items)
                    .filter(|l| l.id != 0 && !l.action_text.trim().is_empty())
                    .any(|l| takes(ActFilter::split(&l.action_text).0)))
    }

    /// События 45 и 44 корабля `sid` после раскладок: каждое действие записи `log` по порядку — и повторное, и
    /// вхолостую. Затем то, что изменилось мимо раскладки, по разнице с прежним кораблём `before`: ушедшее с корабля
    /// надетым — 45, надетое без записи — 44; снятое пересборкой слотов после раскладки событий не даёт, смена корпуса —
    /// тоже (признак ставится напрямую). Без записи — только разница: сначала все снятые, затем надетые.
    pub(crate) fn wear_replay(&mut self, sid: ShipId, before: &Ship, log: &[(u32, bool)]) {
        self.wear_replay_shed(sid, before, log, None);
    }

    /// [`World::wear_replay`], если корабль за это же время сбросил лишнее: выброшенному 45 шлёт сам выброс, перед его 33.
    pub(crate) fn wear_replay_shed(
        &mut self,
        sid: ShipId,
        before: &Ship,
        log: &[(u32, bool)],
        shed: Option<&crate::ai::overload::Overload>,
    ) {
        if !self.act_ready() {
            return;
        }
        if let Some(now) = self.ships.get(&sid).cloned() {
            let out: Vec<u32> = (shed.iter().flat_map(|o| &o.thrown))
                .map(|t| t.0.id)
                .collect();
            self.wear_diff(before, &now, log, &out);
        }
    }

    /// [`World::wear_replay`] корабля, которого нет среди летающих (воин гарнизона): каким он стал — `now`.
    pub(crate) fn wear_events(&mut self, before: &Ship, now: &Ship, log: &[(u32, bool)]) {
        self.wear_diff(before, now, log, &[]);
        self.gone_events(before, now, &[]);
    }

    /// Чего не стало у корабля за его дела без участия игрока (`before` → `now`): проданное на стоянке и истраченное
    /// перестаёт существовать — событие 40. Выброшенное, отданное и лежащее в магазине — не
    /// они. Без события мод не узнавал о продаже своего предмета: ShuMercs хранит награду за капсулу ShuBounty и, не
    /// найдя её, каждые сутки обрывал свой код. `done` — вещи, чей выброс отменил код: их судьбу он уже решил.
    pub(crate) fn gone_events(&mut self, before: &Ship, now: &Ship, done: &[u32]) {
        let gear = |s: &Ship| -> Vec<GearItem> {
            (s.gear.equipment.iter().chain(&s.gear.artifacts))
                .cloned()
                .collect()
        };
        let left: Vec<u32> = gear(now).iter().map(|i| i.id).collect();
        for it in gear(before) {
            if it.id != 0
                && !left.contains(&it.id)
                && !done.contains(&it.id)
                && self.item_takes(it.kind, &it.name, it.id, ON_ITEM_DESTROY, 0)
                && !self.item_lies(it.id)
            {
                self.destroyed_gear(&it);
            }
        }
    }

    /// Лежит ли предмет `id` где-нибудь в мире: в космосе, на складе, в магазине, у корабля, у скрипта.
    fn item_lies(&self, id: u32) -> bool {
        let at = |l: &[GearItem]| l.iter().any(|i| i.id == id);
        self.ai.space_gear.contains_key(&id)
            || self.ai.script_items.contains_key(&id)
            || self.ai.vault.iter().any(|(_, i)| i.id == id)
            || self.stored_items.iter().any(|s| s.item.id == id)
            || self.planets.values().any(|p| at(&p.shop))
            || (self.ships.values().chain(self.garrison.values().flatten()))
                .any(|s| at(&s.gear.equipment) || at(&s.gear.artifacts) || at(&s.shop))
    }

    /// События записи `log`, затем разницы `before` и `now`, кроме предметов `out`.
    fn wear_diff(&mut self, before: &Ship, now: &Ship, log: &[(u32, bool)], out: &[u32]) {
        fn gear(s: &Ship) -> impl Iterator<Item = &GearItem> {
            (s.gear.equipment.iter().chain(&s.gear.artifacts)).filter(|i| i.kind != HULL)
        }
        let all: Vec<GearItem> = gear(now).cloned().collect();
        let mut worn: Vec<u32> = (gear(before).filter(|i| i.installed))
            .map(|i| i.id)
            .collect();
        for &(id, on) in log {
            worn.retain(|&x| x != id);
            if on {
                worn.push(id);
            }
            let it = (all.iter().find(|i| i.id == id))
                .or_else(|| gear(before).find(|i| i.id == id))
                .cloned()
                .unwrap_or_else(|| GearItem {
                    id,
                    ..GearItem::default()
                });
            self.equip_event(&it, on);
        }
        for it in gear(before).filter(|i| worn.contains(&i.id) && !out.contains(&i.id)) {
            let here = all.iter().find(|n| n.id == it.id);
            if here.is_none_or(|n| log.is_empty() && !n.installed) {
                self.equip_event(it, false);
            }
        }
        for it in all.iter().filter(|i| i.installed && !worn.contains(&i.id)) {
            self.equip_event(it, true);
        }
    }

    /// Раскладка корабля `sid`, которой нечего менять: события
    /// [`rewear`].
    pub(crate) fn rewear_events(&mut self, sid: ShipId) {
        if !self.wear_codes() {
            return;
        }
        let Some(s) = self.ships.get(&sid).cloned() else {
            return;
        };
        self.wear_replay(sid, &s, &rewear(&s));
    }

    /// Событие 35 `OnMovingItemToStorage`: новая запись склада корабля `sid` в месте `at` (вид, номер). Предмет —
    /// Д и П без корабля, затем К корабля; товар (`it` нет) — только К. Объект 2 — место; каждая с нуля, итог
    /// отбрасывается.
    pub(crate) fn storage_event(&mut self, sid: ShipId, at: (u8, u32), it: Option<&GearItem>) {
        if !self.act_ready() {
            return;
        }
        let place = place_ref(at);
        let id = it.map_or(0, |i| i.id);
        let f = Fire::new(ON_MOVING_ITEM_TO_STORAGE, item_ref(id), place, 0);
        if let Some(it) = it {
            self.data_event((it.kind, &it.name, it.id), 0, f.clone());
            self.link_event(it.id, 0, f.clone());
        }
        self.ship_event(sid, f.ev, f.o1, f.o2, 0);
    }

    /// События выброса 33 `OnDropItem` / 34 `OnDropItemFixed`: К хозяина, затем Д и П предмета (`kind`,
    /// блок `name`, номер `id`) одной цепочкой с 0; корабль события — хозяин. Итог — см. шапку модуля.
    pub(crate) fn drop_event(
        &mut self,
        ev: u8,
        owner: ShipId,
        (kind, name, id): (u8, &str, u32),
    ) -> i32 {
        if !self.act_ready() {
            return 0;
        }
        let f = Fire::new(ev, item_ref(id), Value::Dword(0), 0);
        let r = self.ship_event(owner, ev, f.o1.clone(), f.o2.clone(), 0);
        let r = self.data_event(
            (kind, name, id),
            owner,
            Fire {
                param: r,
                ..f.clone()
            },
        );
        self.link_event(id, owner, Fire { param: r, ..f })
    }

    /// Событие выброса `ev` предмета `it`, который из корабля уже вынут, а в звезду ещё не лёг. На время кода он — среди
    /// предметов скриптов: код меняет его, и
    /// правки остаются в `it`. `true` — выброс отменён: итогом или потому, что код сам куда-то дел предмет.
    pub(crate) fn dropping(&mut self, ev: u8, owner: ShipId, it: &mut GearItem) -> bool {
        let id = it.id;
        self.ai.script_items.insert(id, it.clone());
        let r = self.drop_event(ev, owner, (it.kind, &it.name, id));
        let Some(now) = self.ai.script_items.remove(&id) else {
            return true;
        };
        *it = now;
        if r != 0 {
            self.drop_result(r, it.clone());
        }
        r != 0
    }

    /// Итог выброса или подбора `r` для предмета `it`, уже вынутого из корабля или звезды: < 0 — уничтожен (40), > 0 —
    /// жив вне корабля и звезды.
    pub(crate) fn drop_result(&mut self, r: i32, it: GearItem) {
        if r < 0 {
            self.destroyed_gear(&it);
        } else if r > 0 {
            self.ai.script_items.insert(it.id, it);
        }
    }

    /// Событие 15 `OnItemPickUp`: К подборщика, объект 1 — предмет; итог ≠ 0 — предмет вынимается из
    /// артефактов или трюма корабля (если он там) и уходит по [`World::drop_result`].
    pub(crate) fn pickup_event(&mut self, sid: ShipId, id: u32) {
        if !self.act_ready() {
            return;
        }
        let r = self.ship_event(sid, ON_ITEM_PICK_UP, item_ref(id), Value::Dword(0), 0);
        if r == 0 {
            return;
        }
        let taken = self.ships.get_mut(&sid).and_then(|s| {
            let gear = &mut *s.gear;
            for list in [&mut gear.equipment, &mut gear.artifacts] {
                if let Some(i) = list.iter().position(|x| x.id == id) {
                    return Some(list.remove(i));
                }
            }
            None
        });
        if let Some(it) = taken {
            self.refresh(sid);
            self.drop_result(r, it);
        }
    }

    /// Летящий выброс предмета звезды `i` (запись снаряжения `g`, у товара — нет) из корабля `owner` вне боя (перегруз,
    /// отдача груза): событие 33; `true` — выброс отменён. Правки кода остаются в `i` и `g` ([`World::dropping`]).
    pub(crate) fn flying_cancelled(
        &mut self,
        owner: ShipId,
        i: &mut crate::aidata::AiItem,
        g: Option<&mut GearItem>,
    ) -> bool {
        if !self.act_ready() {
            return false;
        }
        let was = g.as_deref().cloned().unwrap_or_else(|| GearItem {
            id: i.id,
            kind: i.kind,
            size: i.size,
            price: i.price,
            ..GearItem::default()
        });
        let mut now = was.clone();
        if self.dropping(ON_DROP_ITEM, owner, &mut now) {
            return true;
        }
        if now.size != was.size {
            i.size = now.size;
        }
        if now.price != was.price {
            i.price = now.price;
        }
        if let Some(g) = g {
            *g = now;
        }
        false
    }

    pub(crate) fn goods_deal_event(
        &mut self,
        sid: ShipId,
        kind: u8,
        (n, sum): (u32, i64),
        bought: Option<(u32, i64)>,
        illegal: bool,
    ) -> bool {
        if !self.act_ready() || !self.ships.get(&sid).is_some_and(|s| self.act_any_on(s)) {
            return illegal;
        }
        let goods = |w: &mut World, n: u32, sum: i64| {
            let id = w.take_item_id();
            let it = GearItem {
                id,
                kind,
                size: i32::try_from(n).unwrap_or(i32::MAX),
                price: sum.clamp(0, i64::from(i32::MAX)) as i32,
                ..GearItem::default()
            };
            w.ai.script_items.insert(id, it);
            id
        };
        let o1 = if bought.is_some() {
            goods(self, n, sum)
        } else {
            let mid = i64::from(self.price_bounds()[usize::from(kind)].mid);
            goods(self, n, mid * i64::from(n))
        };
        let o2 = bought.map_or(0, |(m, s)| goods(self, m, s));
        let ev = if bought.is_some() {
            ON_SHIP_SELLS_GOODS
        } else {
            ON_SHIP_BUYS_GOODS
        };
        let r = self.ship_event(sid, ev, item_ref(o1), item_ref(o2), i32::from(illegal));
        for id in [o1, o2] {
            self.ai.script_items.remove(&id);
        }
        r != 0
    }

    /// Сделки корабля ИИ `sid` с товаром у места по порядку (`before` — корабль до них): 47 у купленного, 48 у проданного —
    /// с его выручкой. Решение движка: незаконность NPC решена в расчёте решения, итог события не
    /// читается.
    pub(crate) fn npc_deal_events(
        &mut self,
        sid: ShipId,
        before: &Ship,
        planet: Option<PlanetId>,
        deals: &[crate::ai::trade::GoodsDeal],
    ) {
        for d in deals {
            let k = usize::from(d.kind);
            let illegal = planet
                .and_then(|p| self.planets.get(&p))
                .zip(self.ships.get(&sid))
                .is_some_and(|(p, s)| !crate::planetcmd::legal_for(p, k, s));
            // Закупочная часть: цена единицы — половина к чётному, потом умножение; «куплено» NPC не ведёт — 0.
            let part = d.sold.then(|| {
                let was = before.ai.cargo[k];
                let m = d.n.min(was.bought);
                let unit = (f64::from(was.paid) / f64::from(was.bought.max(1))).round_ties_even();
                (m, unit as i64 * i64::from(m))
            });
            self.goods_deal_event(sid, d.kind, (d.n, d.sum), part, illegal);
        }
    }

    /// Разговор игрока `me` с кораблём `k` открыт (`open`) или закрыт: 24 / 25 игроку (объект 1 — собеседник),
    /// затем собеседнику; верхний экран в них — `Talk`. Собеседник-планета (`k` = 0) — только игроку, объект 1 — 0.
    pub(crate) fn talk_form_events(&mut self, me: ShipId, k: ShipId, open: bool) {
        if !self.act_ready() {
            return;
        }
        let ev = if open {
            ON_ENTERING_FORM
        } else {
            ON_LEAVING_FORM
        };
        let none = Value::Dword(0);
        let old = self.form_now.replace("Talk");
        let with = Value::Dword(if k == 0 { 0 } else { REF_SHIP | k });
        self.ship_event(me, ev, with, none.clone(), 0);
        if self.ships.contains_key(&k) {
            self.ship_event(k, ev, none.clone(), none, 0);
        }
        self.form_now = old;
    }

    /// Простое событие К без объекта 2: 41, 43, 52, 57; итог отбрасывается.
    pub(crate) fn ship_note(&mut self, sid: ShipId, ev: u8, o1: Value, o2: Value, param: i32) {
        if self.act_ready() {
            self.ship_event(sid, ev, o1, o2, param);
        }
    }
}
