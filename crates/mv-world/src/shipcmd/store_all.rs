use super::Spot;
use super::store_cell::Rec;
use crate::cmd::Reject;
use crate::model::*;
use crate::speed::HULL;
use mv_core::ml::ShipHand;

/// Запись склада, которую надо забрать: номер предмета или вид товара (номера записей при обходе сдвигаются).
enum Row {
    Item(u32),
    Goods(u8),
}

impl World {
    /// Всё со склада места игрока `sid` в трюм корабля `hold` (свой или своего транклюкатора).
    pub(crate) fn all_from_storage(
        &mut self,
        sid: ShipId,
        hold: ShipId,
        hand: ShipHand,
    ) -> Result<(), Reject> {
        let at = self.service_place(sid)?;
        let rows: Vec<Row> = (self.storage_recs(sid, (at.kind, at.id)).into_iter().rev())
            .filter_map(|r| match r {
                Rec::Item(i) => {
                    let it = &self.stored_items[i].item;
                    (it.kind != HULL && hand != ShipHand::Item(it.id)).then_some(Row::Item(it.id))
                }
                Rec::Goods(i) => {
                    let k = self.storage[i].kind;
                    let held =
                        matches!(hand, ShipHand::Goods { kind, store: true, .. } if kind == k);
                    (!held).then_some(Row::Goods(k))
                }
            })
            .collect();
        for row in rows {
            match row {
                Row::Goods(k) => self.goods_from_storage_to(sid, hold, k, u32::MAX)?,
                Row::Item(id) => {
                    if let Some(spot @ Spot::Store(_)) = self.find(sid, id, Some(at)) {
                        let it = self.take(sid, spot);
                        self.stored_to_hold(hold, it);
                    }
                }
            }
        }
        self.refresh(hold);
        Ok(())
    }

    /// Всё не надетое из трюма корабля `hold` на склад места игрока `sid`.
    pub(crate) fn all_to_storage(
        &mut self,
        sid: ShipId,
        hold: ShipId,
        hand: ShipHand,
    ) -> Result<(), Reject> {
        let at = self.service_place(sid)?;
        let s = self.ships.get(&hold).ok_or(Reject::NoPlayer)?;
        let ids: Vec<u32> = (s.gear.equipment.iter().rev())
            .chain(s.gear.artifacts.iter().rev())
            .filter(|i| !i.installed && i.kind != HULL && !i.no_drop)
            .map(|i| i.id)
            .filter(|&id| hand != ShipHand::Item(id))
            .collect();
        for id in ids {
            if let Some(spot @ (Spot::Gear(_) | Spot::Art(_))) = self.find(hold, id, None) {
                let it = self.take(hold, spot);
                // Событие 35 — кораблю, из чьего трюма кладут.
                self.store_by(hold, sid, at, it);
            }
        }
        for k in 0..8u8 {
            let held = matches!(hand, ShipHand::Goods { kind, store: false, .. } if kind == k);
            let have = (self.ships.get(&hold))
                .and_then(|s| s.ai.cargo.get(usize::from(k)))
                .map_or(0, |c| c.count);
            if have > 0 && !held {
                self.goods_to_storage_by(hold, sid, hold, k, have)?;
            }
        }
        self.refresh(hold);
        Ok(())
    }
}
