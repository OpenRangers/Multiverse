//! Карта сокровищ: выпадает, когда игрок
//! убивает независимого пирата (подвид 0) с `Si[1, 100](зерно) ≤ 15`; планета клада — первая необитаемая планета с
//! артефактом или микромодулем среди находок, по кругу звёзд по расстоянию со старта `Si[0, L](id + зерно галактики)`.
//! Две страницы таблицы находок строятся при выпадении. Применение — сообщение вида 7 со страницей и именем планеты;
//! карта не тратится.
//!
//! «Карты на эту планету» ищутся в трюме игрока и на складе партии.
//!
//! Страница применения — вторая (раскладка HD).

use crate::ai::view::{LABEL_PIRATE, View};
use crate::model::*;

/// Вид предмета «карта сокровищ».
pub const TREASURE_MAP: u8 = 74;
/// Необитаемая планета.
const WILD: i32 = 6;
/// Созвездие, где кладов нет.
const FORBIDDEN: u32 = 20;

/// `Si[a, b](x) = x mod (b − a + 1) + a`.
fn si(a: i64, b: i64, x: i64) -> i64 {
    x.rem_euclid(b - a + 1) + a
}

/// Данные карты сокровищ у предмета: планета клада, имя корабля-источника, две страницы.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Treasure {
    pub planet: PlanetId,
    pub source: String,
    pub pages: [String; 2],
}

use serde::{Deserialize, Serialize};

impl World {
    /// Планета клада для погибшего `v` и игрока `player`; нет — `None`.
    pub(crate) fn treasure_planet(&self, v: &Ship, player: ShipId) -> Option<PlanetId> {
        let mut order: Vec<(f64, StarId)> = self
            .stars
            .keys()
            .map(|&s| (self.star_dist(v.star, s).unwrap_or(f64::MAX), s))
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let n = order.len() as i64;
        if n == 0 {
            return None;
        }
        let i0 = si(0, n - 1, i64::from(v.id) + i64::from(self.ai.seed));
        // Карты на планету у игрока — в трюме и на складе.
        let mates = self.store_mates(player);
        let mut have: Vec<PlanetId> = self
            .ships
            .get(&player)
            .map(|s| {
                s.gear
                    .equipment
                    .iter()
                    .filter_map(|i| i.treasure.as_ref().map(|t| t.planet))
                    .collect()
            })
            .unwrap_or_default();
        have.extend(
            self.stored_items
                .iter()
                .filter(|x| mates.contains(&x.ship))
                .filter_map(|x| x.item.treasure.as_ref().map(|t| t.planet)),
        );
        let view = View::new(self);
        for j in 1..=n {
            let star = order[((i0 + j) % n) as usize].1;
            if self
                .stars
                .get(&star)
                .is_none_or(|s| s.ai.constellation == FORBIDDEN)
            {
                continue;
            }
            for p in view.planets_of(star) {
                let rich = || {
                    self.treasures_for(player, p.id)
                        .iter()
                        .any(|i| (8..=41).contains(&i.kind) || i.kind == 71)
                };
                if p.owner == WILD && !have.contains(&p.id) && rich() {
                    return Some(p.id);
                }
            }
        }
        None
    }

    /// Страница `c` (1 или 2) таблицы находок планеты `pl`, которые ещё могут достаться игроку `me`.
    pub(crate) fn treasure_page(&self, me: ShipId, pl: &Planet, c: u8) -> String {
        let t = |k: &str| self.lines_opt(k).unwrap_or_default();
        let star = self
            .stars
            .get(&pl.star)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let (dash, cols) = if c == 1 {
            (76, [20, 40, 280, 380])
        } else {
            (98, [20, 40, 380, 490])
        };
        let dash = format!("<color=128,128,128>{}</color>\r\n", "-".repeat(dash));
        let mut out = format!(
            "{}<td={}><align=center><color=0,255,0>{}</color></align><td={}><align=right>{}</align>\r\n",
            t("FormGS.PlanetInfo").replace("<Planet>", &pl.name),
            cols[3] / 2,
            t("Items.TreasureMap.Name"),
            cols[3],
            t("FormGS.StarInfo").replace("<Star>", &star),
        );
        out.push_str(&dash);
        out.push_str(&format!(
            "<td={}>{}<td={}>{}<td={}>{}<td={}>{}\r\n",
            cols[0],
            t("FormGS.ColumnNumber"),
            cols[1],
            t("FormGS.ColumnName"),
            cols[2],
            t("FormShip.StorageInfo.Size"),
            cols[3],
            t("FormShip.StorageInfo.Cost"),
        ));
        out.push_str(&dash);
        let items = self
            .treasures_for(me, pl.id)
            .into_iter()
            .filter(|i| !matches!(i.kind, 0..=7 | 72));
        for (n, it) in items.enumerate() {
            let name = self.item_name(it);
            let name = match it.kind {
                8..=41 => format!("<color=255,0,0>{name}</color>"),
                71 => format!("<color=255,0,255>{name}</color>"),
                _ => format!("<color=254,217,7>{name}</color>"),
            };
            out.push_str(&format!(
                "<td={}>{}<td={}>{name}<td={}><color=0,255,0>{}</color><td={}><color=0,255,255>{}</color>\r\n",
                cols[0],
                n + 1,
                cols[1],
                cols[2],
                it.size,
                cols[3],
                it.price,
            ));
        }
        out
    }

    /// Применить карту `id`: сообщение вида 7 со страницей и именем планеты клада; карта остаётся.
    pub(crate) fn use_treasure_map(&mut self, sid: ShipId, id: u32) -> Option<()> {
        // Карта из трюма или со склада места.
        let t = self
            .hold_or_stored(sid, id)
            .filter(|i| i.kind == TREASURE_MAP)?
            .treasure?;
        let planet = self
            .planets
            .get(&t.planet)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let text = format!("{}\r\n<color=255,240,100>{planet}</color>", t.pages[1]);
        self.upsert_message(sid, &format!("TreasureMap_{id}"), 7, self.day as i32, text);
        Some(())
    }
}

impl crate::combat::Fight<'_> {
    /// Карта сокровищ с погибшего `v`, убитого кораблём игрока `player`: пират подвида 0, не напарник игрока,
    /// не под сценарием, без запрета выпадения, `Si[1, 100](зерно) ≤ 15`, есть планета клада. Номер — из счётчика
    /// предметов; тяг нет.
    pub(crate) fn treasure_map(&mut self, v: &Ship, player: ShipId) -> Option<GearItem> {
        if v.look.label != LABEL_PIRATE
            || v.look.pirate_kind != 0
            || v.ai.partner == player
            || v.ai.script_absolute != 0
            || self
                .w
                .ai
                .script_ships
                .iter()
                .any(|b| b.ship == v.id && b.state > 0)
            || v.ai.no_drop
            || si(1, 100, i64::from(v.seed)) > i64::from(self.w.rules.balance.debris.map)
        {
            return None;
        }
        let w = &*self.w;
        let planet = w.treasure_planet(v, player)?;
        let pl = w.planets.get(&planet)?;
        let pages = [
            w.treasure_page(player, pl, 1),
            w.treasure_page(player, pl, 2),
        ];
        let id = self
            .new_item(TREASURE_MAP, 1, v.owner.clamp(0, 255) as u8, 1)
            .id;
        Some(GearItem {
            id,
            kind: TREASURE_MAP,
            size: 1,
            price: 1,
            owner: v.owner.clamp(0, 255) as u8,
            condition: 100.0,
            treasure: Some(Box::new(Treasure {
                planet,
                source: self.w.card_name(v),
                pages,
            })),
            ..GearItem::default()
        })
    }
}
