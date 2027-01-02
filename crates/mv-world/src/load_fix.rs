use crate::model::*;

/// Наибольшие деньги корабля после загрузки.
const MONEY_MAX: u32 = 100_000_000;

/// Деньги корабля из сейва: число знаковое, зажим в 0…100 000 000 (от 2³¹ — 0).
pub(crate) fn load_money(m: u32) -> u32 {
    if m > i32::MAX as u32 {
        0
    } else {
        m.min(MONEY_MAX)
    }
}

/// Неизнашиваемые артефакты.
fn never_worn(kind: u8) -> bool {
    matches!(kind, 9 | 23..=25 | 35..=38)
}

/// Предметы корабля: снаряжение, артефакты, обещанный дроп, магазин и зонд станции, спутники, предмет дрона.
pub(crate) fn ship_items(s: &mut Ship, f: &mut dyn FnMut(&mut GearItem)) {
    s.gear.items_mut().for_each(&mut *f);
    (s.ai.sure_drop.iter_mut())
        .chain(s.shop.iter_mut())
        .chain(s.ai.probe_offer.iter_mut())
        .chain(s.ai.satellites.iter_mut())
        .for_each(&mut *f);
    if let Some(it) = s.ai.drone.as_mut().and_then(|d| d.item.as_mut()) {
        f(it);
    }
}

impl World {
    /// Все корабли мира: звёзд, гарнизонов, дроны в предметах, станции мостиков.
    fn each_ship(&mut self, f: &mut dyn FnMut(&mut Ship)) {
        self.ships.values_mut().for_each(&mut *f);
        self.garrison.values_mut().flatten().for_each(&mut *f);
        self.drone_records.values_mut().for_each(&mut *f);
        self.bridges.values_mut().for_each(|b| f(&mut b.station));
    }

    /// Все предметы мира: корабли, магазины и клады планет, склады, космос, временные списки галактики.
    pub(crate) fn each_item(&mut self, f: &mut dyn FnMut(&mut GearItem)) {
        self.each_ship(&mut |s| ship_items(s, f));
        for p in self.planets.values_mut() {
            p.shop.iter_mut().for_each(&mut *f);
            p.finds.iter_mut().for_each(|x| f(&mut x.item));
        }
        self.stored_items.iter_mut().for_each(|x| f(&mut x.item));
        self.ai.vault.iter_mut().for_each(|x| f(&mut x.1));
        self.ai.space_gear.values_mut().for_each(&mut *f);
        self.ai.script_items.values_mut().for_each(&mut *f);
    }

    fn heal_lost_berth(&mut self) {
        let lost: Vec<(ShipId, StarId, PlanetId)> = (self.ships.values())
            .filter(|s| (s.human || s.player.is_some()) && s.docked.is_none())
            .filter_map(|s| Some((s.id, s.star, s.planet?)))
            .filter(|x| !self.planets.contains_key(&x.2))
            .collect();
        for (id, star, gone) in lost {
            let star = self.joiner_star(star);
            let Some((kind, place, at)) = self.start_berth(star) else {
                continue;
            };
            let s = self.ships.get_mut(&id).expect("корабль игрока");
            s.star = star;
            (s.x, s.y) = at;
            (s.planet, s.docked) = if kind == 0 {
                (Some(place), None)
            } else {
                (None, Some(place))
            };
            s.order.clear();
            for x in (self.stored_items.iter_mut())
                .filter(|x| x.ship == id && (x.place_kind, x.place) == (0, gone))
            {
                (x.place_kind, x.place) = (kind, place);
            }
            for x in (self.storage.iter_mut())
                .filter(|x| x.ship == id && (x.place_kind, x.place) == (0, gone))
            {
                (x.place_kind, x.place) = (kind, place);
            }
        }
    }

    fn free_rescued(&mut self) {
        // Сбитый в сутки прыжка до протокола 190 стоял на станции одной звезды, а числился в другой.
        let away: Vec<(ShipId, StarId)> = (self.players.values())
            .filter_map(|p| self.ships.get(&p.ship))
            .filter_map(|s| {
                let star = match (s.docked, s.planet) {
                    (Some(k), _) => self.ships.get(&k)?.star,
                    (None, Some(p)) => self.planets.get(&p)?.star,
                    _ => return None,
                };
                (!s.hyper && s.star != star).then_some((s.id, star))
            })
            .collect();
        for (id, star) in away {
            self.ships.get_mut(&id).expect("корабль игрока").star = star;
        }
        for s in self.ships.values_mut() {
            if s.planet.is_some() && s.hyper {
                s.hyper = false;
            }
            if s.order.kind == crate::OrderKind::None {
                s.order.obj = 0;
            }
            if s.look.label == crate::drone::LABEL_TRANCLUCATOR && s.ai.drone.is_none() {
                s.ai.drone = Some(crate::drone::DroneInfo::default());
            }
        }
    }

    /// Партия загружена: поправки игры и событие `SaveLoaded`. Текстового дампа правок у движка нет.
    pub fn after_load(&mut self) {
        self.heal_lost_berth();
        self.free_rescued();
        // Обмен между игроками в запись не попадает — и его окна тоже. Точка отката — копия мира, а не файл: обмен,
        // шедший в миг сохранения, снимается здесь, иначе он держал бы сутки.
        for p in self.players.values_mut() {
            p.ship_talk.take_if(|t| t.peer);
        }
        self.exchanges.clear();
        self.exchange_news.clear();
        self.exchanged.clear();
        self.exchange_refused.clear();
        // Счёт удалённых скриптов в файл не пишется: записанные заявки уже подвинуты и считаются с нуля.
        self.removed_scripts.clear();
        self.order_mark = 0;
        for c in self.robot_calls.iter_mut().chain(&mut self.robot_held) {
            if let crate::robots::RobotEntry::Script { mark, .. } = &mut c.entry {
                *mark = 0;
            }
        }
        crate::custom_weapons::sort(&mut self.ai.custom_weapons);
        self.heal_old_party();
        self.load_fixes();
        self.unmark_guests();
        self.free_stuck_explorers();
        self.own_heal();
        self.own_bind();
        self.heal_hyperlinks();
        self.restart_station_talks();
        if self.merge_stored_goods() {
            self.compact_storage_cells();
            self.rebuild_party_storage();
        }
        self.shop_stock_loaded();
        self.forget_lost_stations();
        self.drop_lost_drones();
        self.heal_terron_berth();
        self.recount_sector_tiers();
        self.save_loaded_event();
    }

    fn heal_hyperlinks(&mut self) {
        use crate::scripts::REF_ITEM;
        use mv_script::{Value, Var};
        const FIRST: &str = "HyperlinkFirstPart";
        const WHOLE: &str = "ItemCost(s, ItemCost(f) * 2); ItemSize(s, ItemSize(f) * 2); \
             EquipmentImageName(s, 'Hyperlink'); SetName(s, CT('UselessItems.Hyperlink.Name')); \
             UselessItemText(s, CT('UselessItems.Hyperlink.Text')); UselessItemData(s, 1, Id(f)); \
             LinkItemToScript(s); CanSellItem(s, 1); AddItemToShip(p, s);";
        const HALF: &str = "ItemCost(s, ItemCost(f)); ItemSize(s, ItemSize(f)); \
             UselessItemData(s, 1, Id(f)); UselessItemData(f, 1, Id(s)); \
             LinkItemToScript(s); CanSellItem(s, 0); AddItemToShip(p, s);";
        let lone = |i: &GearItem, name: &str| i.name == name && i.data[0] == 0;
        let lost: Vec<u32> = (self.ai.script_items.values())
            .filter(|i| lone(i, "HyperlinkSecondPart"))
            .map(|i| i.id)
            .collect();
        let Some(host) = crate::scripts::default_script_player(self)
            .filter(|_| self.ai.scripts_on && !lost.is_empty())
        else {
            return;
        };
        let mut first: Vec<(u32, ShipId, &str)> = Vec::new();
        for (_, i) in self.ai.vault.iter().filter(|x| lone(&x.1, FIRST)) {
            first.push((i.id, host, WHOLE));
        }
        for x in self.stored_items.iter().filter(|x| lone(&x.item, FIRST)) {
            first.push((x.item.id, x.ship, HALF));
        }
        for s in self
            .players
            .values()
            .filter_map(|p| self.ships.get(&p.ship))
        {
            let mine = s.gear.equipment.iter().filter(|i| lone(i, FIRST));
            first.extend(mine.map(|i| (i.id, s.id, HALF)));
        }
        for (s, (f, ship, code)) in lost.into_iter().zip(first) {
            let Ok(code) = mv_script::lang::compile(code) else {
                continue;
            };
            let item = |id| Value::Dword(REF_ITEM | id);
            let ship = Value::Dword(crate::scripts::REF_SHIP | ship);
            let mut vars = [("s", item(s)), ("f", item(f)), ("p", ship)]
                .map(|(n, value)| Var {
                    name: n.into(),
                    value,
                })
                .to_vec();
            let (_, err) = self.run_loose(&code, &mut vars);
            self.script_log.push(match err {
                None => format!("загрузка: потерянная половина гиперлинка {s} возвращена"),
                Some(e) => format!("загрузка: половина гиперлинка {s} не вернулась: {e}"),
            });
        }
    }

    fn restart_station_talks(&mut self) {
        if self.players.len() < 2 {
            return;
        }
        for p in self.players.values_mut() {
            if (p.station.as_ref()).is_some_and(|t| {
                t.station != 0 && t.planet.is_none() && t.overlay.is_none() && t.exit.is_none()
            }) {
                p.station = None;
            }
        }
    }

    fn load_fixes(&mut self) {
        // Деньги из .sav уже зажаты при импорте (ship_from_json). В своей партии
        // кошелёк игрока сохраняется целиком, в том числе после деления казны.
        let players: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        self.each_ship(&mut |s| {
            if !players.contains(&s.id) {
                s.ai.money = load_money(s.ai.money);
            }
            crate::journal::trim_records(&mut s.ai.journal);
        });
        let mut missing: std::collections::BTreeSet<_> = self
            .ai
            .scripts
            .scripts
            .iter()
            .flat_map(|r| &r.items)
            .filter(|l| l.name.is_empty() && l.id != 0)
            .map(|l| l.id)
            .collect();
        for g in &self.storage {
            missing.remove(&g.id);
        }
        for st in self.stars.values() {
            for it in &st.items {
                missing.remove(&it.id);
            }
            for it in st.ai.items.iter().chain(&st.ai.flying) {
                missing.remove(&it.id);
            }
        }
        let mut blocks: Vec<String> = Vec::new();
        self.each_item(&mut |it| {
            missing.remove(&it.id);
            if matches!(it.kind, 8 | 9) && !blocks.contains(&it.name) {
                blocks.push(it.name.clone());
            }
        });
        for link in self
            .ai
            .scripts
            .scripts
            .iter_mut()
            .flat_map(|r| &mut r.items)
        {
            if link.name.is_empty() && missing.contains(&link.id) {
                link.id = 0;
            }
        }
        let kinds: Vec<(String, Option<u8>)> = blocks
            .into_iter()
            .map(|b| {
                let kind = self.art_template_known(&b).then(|| self.art_kind_of(&b));
                if kind.is_none() {
                    self.script_log
                        .push(format!("загрузка: шаблона артефакта «{b}» нет"));
                }
                (b, kind)
            })
            .collect();
        self.each_item(&mut |it| {
            if matches!(it.kind, 8 | 9)
                && let Some(k) = kinds.iter().find(|x| x.0 == it.name).and_then(|x| x.1)
            {
                it.kind = k;
            }
            if never_worn(it.kind) {
                it.condition = 100.0;
                it.broken = false;
            }
        });
        // Сведения вида, которого нет в `ShipInfo.AddInfo.CustomInfos`. Без текстов игры виды не проверить.
        if self.ai.texts.is_empty() {
            return;
        }
        let mut found: Vec<String> = Vec::new();
        self.each_ship(&mut |s| found.extend(s.ai.infos.iter().map(|i| i.kind.clone())));
        found.sort_unstable();
        found.dedup();
        found.retain(|k| !self.info_kind_known(k));
        if found.is_empty() {
            return;
        }
        for k in &found {
            self.script_log
                .push(format!("загрузка: сведения вида «{k}» выброшены"));
        }
        self.each_ship(&mut |s| s.ai.infos.retain(|i| !found.contains(&i.kind)));
    }

    /// `SaveLoaded`: день сейва, число 0, тексты — включённые сейчас моды строки `CurrentMod` по запятым, без
    /// обрезки пробелов.
    pub(crate) fn save_loaded_event(&mut self) {
        let mods: Vec<String> = if self.mods_line.is_empty() {
            Vec::new()
        } else {
            self.mods_line.split(',').map(str::to_string).collect()
        };
        self.galaxy_event("SaveLoaded", vec![0], mods);
    }
}
