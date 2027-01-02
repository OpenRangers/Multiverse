//! Виды мира для игрока: что сервер отдаёт клиенту.

use mv_film::{AsteroidTrack, MissileTrack, PointKey};
use mv_film::{FRAMES, Film, Key, PlanetTrack, ShipTrack};
use mv_proto::{
    AsteroidInfo, CargoInfo, Cmd, GoodsInfo, GovLine, GovReply, GovView, GreetGoods, GreetingInfo,
    HangarShip, HoleInfo, ItemInfo, ItemStat, MeView, MessageInfo, NewsInfo, PilotInfo, PlanetDesk,
    PlanetInfo, PlayerInfo, QuestDone, QuestInfo, QuestOffer, RejectCode, ShipInfo, SlotsInfo,
    Snapshot, SpaceImageInfo, SpaceItemInfo, StarInfo, StarObject, StarObjectKind, StarView,
    WeaponInfo,
};
use mv_world::Reject;
use mv_world::ai::buy::{artifact_repair_price_with, hull_repair_price_with, repair_price_with};
use mv_world::ai::items::{free_space, noted_space};
use mv_world::ai::view::View;
use mv_world::gov::{GovTalk, Line, Quest, Talk};
use mv_world::planetcmd::{advert_goods, buy_price_with, needs_repair_with};
use mv_world::shipcmd::ARTIFACTS;
use mv_world::shipcmd::exchange::Lot;
use mv_world::speed::{HULL, TANK, WEAPON_FIRST, WEAPON_LAST};
use mv_world::targets::TARGET_SHIP;
use mv_world::{Command, Desk, GearItem, PlayerId, Ship, ShipId, StarId, World, item_pic};
use std::collections::BTreeMap;

pub fn command(c: &Cmd) -> Command {
    if let Cmd::ScriptAnswer { id, answer } = c {
        return Command::ScriptAnswer {
            id: *id,
            answer: match answer {
                mv_proto::ScriptAnswer::Ok => mv_world::modal::Answer::Ok,
                mv_proto::ScriptAnswer::Cancel => mv_world::modal::Answer::Cancel,
                mv_proto::ScriptAnswer::Number(n) => mv_world::modal::Answer::Number(*n),
                mv_proto::ScriptAnswer::Text(s) => mv_world::modal::Answer::Text(s.clone()),
                mv_proto::ScriptAnswer::Form(e) => {
                    mv_world::modal::Answer::Form(mv_world::uiform::FormEvent {
                        kind: e.kind,
                        node: e.node,
                        key: e.key,
                        keymod: e.keymod,
                        texts: e.texts.clone(),
                        downs: e.downs.clone(),
                        focus: e.focus,
                        film: e.film,
                    })
                }
            },
        };
    }
    if let Cmd::UiCode {
        form,
        node,
        kind,
        key,
        keymod,
        film,
        hand,
    } = c
    {
        return Command::UiCode {
            form: form.clone(),
            node: *node,
            kind: *kind,
            key: *key,
            keymod: *keymod,
            film: *film,
            hand: *hand,
        };
    }
    match *c {
        Cmd::MoveTo { x, y } => Command::MoveTo { x, y },
        Cmd::MoveClick { x, y } => Command::MoveClick { x, y },
        Cmd::MoveStar { x, y } => Command::MoveStar { x, y },
        Cmd::Stop => Command::Stop,
        Cmd::Land { planet } => Command::Land { planet },
        Cmd::LandAt { planet, x, y } => Command::LandAt { planet, x, y },
        Cmd::Dock { station, x, y } => Command::Dock { station, x, y },
        Cmd::TakeOff => Command::TakeOff,
        Cmd::Jump { star } => Command::Jump { star },
        Cmd::MapTeleport { star } => Command::MapTeleport { star },
        Cmd::Hole { hole, x, y } => Command::Hole { hole, x, y },
        Cmd::Ready(r) => Command::Ready(r),
        Cmd::BreakFlight => Command::BreakFlight,
        Cmd::ReadyNoFlight => Command::ReadyNoFlight,
        Cmd::Respawn => Command::Respawn,
        Cmd::Attack { target, pursue } => Command::Attack { target, pursue },
        Cmd::CeaseFire => Command::CeaseFire,
        Cmd::BridgeOpen => Command::BridgeOpen,
        Cmd::BridgeHole { star } => Command::BridgeHole { star },
        Cmd::InterceptorTarget { target } => Command::InterceptorTarget { target },
        Cmd::BuyGoods { kind, count } => Command::BuyGoods { kind, count },
        Cmd::SellGoods { kind, count } => Command::SellGoods { kind, count },
        Cmd::BuyItem { id, .. } => Command::BuyItem { id },
        Cmd::ShopOpen => Command::ShopOpen,
        Cmd::SellItem { id } => Command::SellItem { id },
        Cmd::SellAllItem { id } => Command::SellAllItem { id },
        Cmd::SellHoldItem { ship, id } => Command::SellHoldItem { ship, id },
        Cmd::HangarDrone { ship, pack } => Command::HangarDrone { ship, pack },
        Cmd::Install { id, on } => Command::Install { id, on },
        Cmd::RepairHull => Command::RepairHull,
        Cmd::RepairItem { id, nodes } => Command::RepairItem { id, nodes },
        Cmd::Refuel => Command::Refuel,
        Cmd::Refill { id, n } => Command::Refill { id, n },
        Cmd::LoadAll { hold, except } => Command::LoadAll { hold, except },
        Cmd::Chameleon { series } => Command::Chameleon { series },
        Cmd::Place { id, slot } => Command::Place { id, slot },
        Cmd::Drop { id } => Command::Drop { id },
        Cmd::StackPart { id, count, op } => Command::StackPart {
            id,
            count,
            op: match op {
                mv_proto::StackOp::Drop => mv_world::cmd::StackOp::Drop,
                mv_proto::StackOp::Sell => mv_world::cmd::StackOp::Sell,
                mv_proto::StackOp::FromStorage => mv_world::cmd::StackOp::FromStorage,
                mv_proto::StackOp::FromStorageOnto(t) => mv_world::cmd::StackOp::FromStorageOnto(t),
                mv_proto::StackOp::ToStorageAt(c) => mv_world::cmd::StackOp::ToStorageAt(c),
            },
        },
        Cmd::DropGoods { kind, count } => Command::DropGoods { kind, count },
        Cmd::UseItem { id, hand } => Command::UseItem { id, hand },
        Cmd::Implant { module, item } => Command::Implant { module, item },
        Cmd::ToStorage { id } => Command::ToStorage { id },
        Cmd::FromStorage { id } => Command::FromStorage { id },
        Cmd::SwapHull { id } => Command::SwapHull { id },
        Cmd::GoodsToStorage { kind, count } => Command::GoodsToStorage { kind, count },
        Cmd::StoreAt { id, cell } => Command::StoreAt { id, cell },
        Cmd::PlaceStored { id, slot } => Command::PlaceStored { id, slot },
        Cmd::StoreShift { cell } => Command::StoreShift { cell },
        Cmd::GoodsStoreAt { kind, count, cell } => Command::GoodsStoreAt { kind, count, cell },
        Cmd::StoredGoodsAt { kind, cell } => Command::StoredGoodsAt { kind, cell },
        Cmd::SortStorage(key) => Command::SortStorage(key),
        Cmd::HandPut { id, hold } => Command::HandPut { id, hold },
        Cmd::RenameDrone { ref name } => Command::RenameDrone { name: name.clone() },
        Cmd::ItemOnItem { hand, target } => Command::ItemOnItem { hand, target },
        Cmd::HoldPut { hand, target } => Command::HoldPut { hand, target },
        Cmd::HandBack { id, slot } => Command::HandBack { id, slot },
        Cmd::AllFromStorage { hand } => Command::AllFromStorage { hand },
        Cmd::AllToStorage { hand } => Command::AllToStorage { hand },
        Cmd::SellHandGoods { kind, count, store } => Command::SellHandGoods { kind, count, store },
        Cmd::GoodsOnItem {
            kind,
            count,
            target,
            store,
        } => Command::GoodsOnItem {
            kind,
            count,
            target,
            store,
        },
        Cmd::Form { form, open } => Command::Form { form, open },
        Cmd::ShipForm { ship, mode } => Command::ShipForm { ship, mode },
        Cmd::ScanClose { ship } => Command::ScanClose { ship },
        Cmd::Card {
            kind,
            id,
            ship,
            place,
        } => Command::Card {
            kind,
            id,
            ship,
            place,
        },
        Cmd::Usability {
            ship,
            hand,
            goods,
            count,
        } => Command::Usability {
            ship,
            hand,
            goods,
            count,
        },
        Cmd::CustomTarget { obj, click } => Command::CustomTarget { obj, click },
        Cmd::ScriptAnswer { .. } | Cmd::UiCode { .. } => unreachable!("выше"),
        Cmd::GoodsFromStorage { kind, count } => Command::GoodsFromStorage { kind, count },
        Cmd::SellStoredGoods { kind, count } => Command::SellStoredGoods { kind, count },
        Cmd::DropStoredGoods { kind, count } => Command::DropStoredGoods { kind, count },
        Cmd::ProbeToOrbit { item, orbit, .. } => Command::ProbeToOrbit { item, orbit },
        Cmd::ProbeFromOrbit { orbit, .. } => Command::ProbeFromOrbit { orbit },
        Cmd::ProbeSwap { from, to, .. } => Command::ProbeSwap { from, to },
        Cmd::ProbeLay { item } => Command::ProbeLay { item },
        Cmd::TakeFind { col, row, .. } => Command::TakeFind { col, row },
        Cmd::RepairAll { nodes, hand } => Command::RepairAll { nodes, hand },
        Cmd::GovOpen => Command::GovOpen,
        Cmd::QuestAsk => Command::QuestAsk,
        Cmd::QuestAccept { haggle } => Command::QuestAccept { haggle },
        Cmd::QuestDecline => Command::QuestDecline,
        Cmd::QuestClose => Command::QuestClose,
        Cmd::RobotTake { support } => Command::RobotTake { support },
        Cmd::RobotClose => Command::RobotClose,
        Cmd::RobotRejectAll => Command::RobotRejectAll,
        Cmd::RobotSurrender { prison } => Command::RobotSurrender { prison },
        Cmd::GovBribe => Command::GovBribe,
        Cmd::GovBuyMap { place, price } => Command::GovBuyMap {
            place: place as usize,
            price,
        },
        Cmd::GovBail { ship, price } => Command::GovBail { ship, price },
        Cmd::GovMenu => Command::GovMenu,
        Cmd::GoToPrison => Command::GoToPrison,
        Cmd::PrisonContinue => Command::PrisonContinue,
        Cmd::VideoDone { shown } => Command::VideoDone { shown },
        Cmd::RaiseSkill { skill } => Command::RaiseSkill { skill },
        Cmd::DeleteMessage { ref key } => Command::DeleteMessage { key: key.clone() },
        Cmd::DeleteMessageAt {
            index,
            ref key,
            ident,
        } => Command::DeleteMessageAt {
            index: index as usize,
            key: key.clone(),
            ident,
        },
        Cmd::ReadMessage {
            index,
            ref key,
            ident,
        } => Command::ReadMessage {
            index: index as usize,
            key: key.clone(),
            ident,
        },
        Cmd::RewardsSwap { i, j } => Command::RewardsSwap { i, j },
        Cmd::RewardsVisible { n } => Command::RewardsVisible { n },
        Cmd::JournalOpen => Command::JournalOpen,
        Cmd::JournalAdd { ref text } => Command::JournalAdd { text: text.clone() },
        Cmd::JournalDelete { index } => Command::JournalDelete {
            index: index as usize,
        },
        Cmd::JournalClear => Command::JournalClear,
        Cmd::JournalNewsClear => Command::JournalNewsClear,
        Cmd::Scan { target } => Command::Scan { target },
        Cmd::ScanRight { target } => Command::ScanRight { target },
        Cmd::TalkOpen => Command::TalkOpen,
        Cmd::TalkAnswer { id } => Command::TalkAnswer { id },
        Cmd::TalkClose => Command::TalkClose,
        Cmd::ChangeNation { ref pick } => Command::ChangeNation {
            pick: pick.as_ref().map(|p| mv_world::talk::NationPick {
                race: p.race,
                face: p.face,
                name: p.name.clone(),
            }),
        },
        Cmd::Afterburner { on } => Command::Afterburner { on },
        Cmd::PickupToggle { all } => Command::PickupToggle { all },
        Cmd::PickupItem { item } => Command::PickupItem { item },
        Cmd::PickupFirst { item } => Command::PickupFirst { item },
        Cmd::RememberPrices { obj } => Command::RememberPrices { obj },
        Cmd::ClearGoodsMessages => Command::ClearGoodsMessages,
        Cmd::UserNote { ref text, goods } => Command::UserNote {
            text: text.clone(),
            goods,
        },
        // Настройка клиента — у сервера (`lib.rs`), до мира не доходит; ответ окну разговора сервер уже разобрал.
        Cmd::FilmSpeed { .. }
        | Cmd::GameOptions { .. }
        | Cmd::HoldOrder(_)
        | Cmd::Cheat(_)
        | Cmd::WindowAnswer { .. } => Command::Ready(false),
        Cmd::ComplSave { k, hand } => Command::ComplSave { k, hand },
        Cmd::ComplPick { k, install, hand } => Command::ComplPick { k, install, hand },
        Cmd::QuestRun => Command::QuestRun,
        Cmd::QuestVote { id, .. } => Command::QuestVote { id },
        Cmd::ShipTalk { ship } => Command::ShipTalk { ship },
        Cmd::ShipTalkClose => Command::ShipTalkClose,
        Cmd::AimWeapon { place, kind, id } => Command::AimWeapon { place, kind, id },
        Cmd::ClearWeaponTarget { place } => Command::ClearWeaponTarget { place },
        Cmd::ClearTargets => Command::ClearTargets,
        Cmd::Pursue { ship } => Command::Pursue { target: ship },
        Cmd::PursueStop => Command::PursueStop,
        Cmd::Follow { ship, mode } => Command::Follow { target: ship, mode },
        Cmd::ShipTradeBuy { kind, count } => Command::ShipTradeBuy { kind, count },
        Cmd::ShipTradeSell { kind, count } => Command::ShipTradeSell { kind, count },
        Cmd::ShipTradeClose => Command::ShipTradeClose,
        Cmd::ExchangePut { item, goods, count } => Command::ExchangePut {
            lot: goods.map_or(Lot::Item(item), Lot::Goods),
            count,
        },
        Cmd::ExchangeMoney { money } => Command::ExchangeMoney { money },
        Cmd::ExchangeOk { rev, ok } => Command::ExchangeOk { rev, ok },
        Cmd::HailAnswer { id } => Command::HailAnswer { answer: id },
    }
}

/// Разговор игрока с кораблём по щелчку — окно оклика вида 4; нет — `None`.
/// Идущий обмен игрока с другим игроком.
fn exchange_info(w: &World, player: PlayerId, other: ShipId) -> Option<mv_proto::ExchangeInfo> {
    let e = w.exchange_view(player)?;
    let me = w.players.get(&player)?.ship;
    let v = View::new(w);
    let side = |s: mv_world::shipcmd::exchange::SideView, owner: ShipId| mv_proto::ExchangeSide {
        lots: (s.lots.iter())
            .map(|l| mv_proto::ExchangeLot {
                item: (l.item.as_ref())
                    .map(|it| item_info(&v, w.ships.get(&owner), w.ships.get(&me), it, false)),
                goods: match l.lot {
                    Lot::Goods(k) => Some(k),
                    Lot::Item(_) => None,
                },
                count: l.count,
                size: l.size,
                price: l.price,
            })
            .collect(),
        money: s.money,
        ok: s.ok,
        short: s.short,
    };
    Some(mv_proto::ExchangeInfo {
        rev: e.rev,
        mine: side(e.mine, me),
        theirs: side(e.theirs, other),
        money: e.money,
        max: mv_world::shipcmd::exchange::LOTS as u8,
    })
}

pub fn ship_talk_info(w: &World, player: PlayerId) -> Option<mv_proto::HailInfo> {
    let t = w.ship_talk_view(player)?;
    // Окно обмена — только в разговоре с игроком.
    let peer = (w.players.get(&player)?.ship_talk.as_ref()).is_some_and(|t| t.peer);
    let exchange = (peer.then(|| exchange_info(w, player, t.ship)).flatten()).map(Box::new);
    let sound = w.players.get(&player).and_then(|p| p.talk_sound.clone());
    let repair = w.players.get(&player).and_then(|p| p.talk_repair);
    Some(mv_proto::HailInfo {
        close_disabled: t.close_disabled,
        exchange,
        sound,
        repair,
        from: t.ship,
        kind: 4,
        name: t.name,
        captain: t.captain,
        kind_line: t.kind_line,
        target: 0,
        text: t.text,
        answers: t
            .answers
            .into_iter()
            .enumerate()
            .map(|(i, text)| mv_proto::TalkLine {
                id: i as u32,
                text,
                blocked: t.blocked.get(i).copied().unwrap_or(false),
                snap: t.snaps.get(i).copied().unwrap_or(false),
            })
            .collect(),
        trade: t.trade.map(|x| mv_proto::ShipTradeInfo {
            goods: x
                .goods
                .iter()
                .map(|g| mv_proto::ShipGoodsInfo {
                    count: g.count,
                    buy: g.buy,
                    sell: g.sell,
                    max_buy: g.max_buy,
                    max_sell: g.max_sell,
                })
                .collect(),
            space: x.space,
            money: x.money,
            refusals: t.refusals,
            ranger: w
                .ships
                .get(&t.ship)
                .filter(|s| w.is_ranger_ship(s))
                .map(|s| pilot_info(&View::new(w), s)),
        }),
    })
}

/// Команда целей орудий: после неё игроку — новый `Me` (цели в снаряжении).
/// Команда журнала: после неё игроку — [`mv_proto::ServerMsg::Journal`] или
/// правка ([`journal_part`]).
pub fn is_journal_command(c: &Cmd) -> bool {
    matches!(
        c,
        Cmd::JournalOpen
            | Cmd::JournalAdd { .. }
            | Cmd::JournalDelete { .. }
            | Cmd::JournalClear
            | Cmd::JournalNewsClear
    )
}

/// Места по корпусу корабля.
fn slots_info(w: &World, s: &Ship) -> SlotsInfo {
    let c = w.slot_counts(s);
    SlotsInfo {
        tank: c.gear[0],
        engine: c.gear[1],
        radar: c.gear[2],
        scanner: c.gear[3],
        droid: c.gear[4],
        hook: c.gear[5],
        defense: c.gear[6],
        weapons: c.weapons,
        artifacts: c.artifacts,
        forsage: mv_world::shopdata::forsage_slot(w, s),
    }
}

/// Картинка звания по виду цели, независимо от имени её графики.
fn scan_rank(s: &Ship) -> Option<u8> {
    if s.is_station() {
        return Some(7);
    }
    if s.look.label == mv_world::drone::LABEL_TRANCLUCATOR {
        return Some(4);
    }
    let (kind, _) = s.look.dominator?;
    [7, 5, 4, 3, 2, 1, 7, 1].get(usize::from(kind)).copied()
}

/// Корабль цели для экрана сканера: как свой экран корабля, без цен и кнопок.
pub fn scan_view(w: &World, player: PlayerId, id: ShipId) -> Option<mv_proto::ScanView> {
    let me = w.players.get(&player)?.ship;
    let s = w.ships.get(&id)?;
    let card = w.ship_card(me, id)?;
    let v = View::new(w);
    let (hull, hull_max) = hull_of(s);
    let viewer = w.ships.get(&me);
    let info = |it: &GearItem| {
        let mut i = item_info(&v, None, viewer, it, false);
        // Бонусы цели — в приписках её надетых предметов и корпуса.
        i.ship_add = ship_adds(&v, s, it);
        // Свой корпус корабля — всегда на месте схемы, и со снятым флагом.
        if mv_world::shipcmd::own_hull(&s.gear.equipment) == Some(i.id) {
            i.installed = true;
            // Корпус ветерана — «старая серия».
            i.series = w.veteran_series_texts(s).or(i.series);
        }
        i
    };
    Some(mv_proto::ScanView {
        ship: id,
        name: w.full_ship_name(id),
        graph: s.graph.clone(),
        identity: Some(mv_proto::ScanIdentity {
            kind: card.kind,
            fixed_rank: scan_rank(s),
        }),
        // Доп. сведения цели: эффекты здоровья и особые сведения скриптов.
        pilot: PilotInfo {
            add_info: w
                .scan_add_info(id)
                .into_iter()
                .map(|a| mv_proto::AddInfoLine {
                    icon: a.icon,
                    name: a.name,
                    text: a.text,
                    info: a.info,
                })
                .collect(),
            ..pilot_info(&v, s)
        },
        hull,
        hull_max,
        speed: s.speed as f32,
        defense: card.defense,
        armor: card.armor.unwrap_or(0),
        cargo: s
            .ai
            .cargo
            .iter()
            .map(|c| CargoInfo {
                count: c.count,
                cost: c.cost.max(0) as u32,
            })
            .collect(),
        free_space: free_space(s),
        mass: w.ship_mass(s) as i32,
        gear: s.gear.equipment.iter().map(info).collect(),
        artifacts: s.gear.artifacts.iter().map(info).collect(),
        slots: slots_info(w, s),
        rewards: s.ai.rewards.clone(),
        rewards_visible: s.ai.rewards_visible,
        amplified: w.amplified_arts(s, true),
        afterburner: burning(w, s),
        cargo_emblem: w.cargo_emblem(s),
    })
}

/// Рейтинг рейнджеров для игрока: рейнджеры галактики без «вне рейтинга» (свой игрок — всегда, в
/// конце, если его нет в списке рейнджеров), сила и богатство — к наибольшим среди строк.
pub fn rating_view(w: &World, player: PlayerId) -> mv_proto::RatingView {
    let me = w.players.get(&player).map(|p| p.ship);
    let mut ids: Vec<ShipId> =
        w.ai.ranger_ids
            .iter()
            .copied()
            .filter(|id| {
                w.ships
                    .get(id)
                    .is_some_and(|s| Some(s.id) == me || !s.ai.unrated)
            })
            .collect();
    if let Some(m) = me.filter(|m| !ids.contains(m) && w.ships.contains_key(m)) {
        ids.push(m);
    }
    let v = View::new(w);
    let ships: Vec<&Ship> = ids.iter().filter_map(|id| w.ships.get(id)).collect();
    let power: Vec<f64> = ships
        .iter()
        .map(|s| mv_world::ai::power::strength(&v, s))
        .collect();
    let money: Vec<i64> = ships.iter().map(|s| w.wealth(s)).collect();
    let top_p = power.iter().copied().fold(0.0, f64::max);
    let top_m = money.iter().copied().max().unwrap_or(0);
    let share = |a: f64, b: f64| {
        if b > 0.0 {
            (a / b).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    };
    let name = |id: ShipId| w.ships.get(&id).map(|s| s.name.clone()).unwrap_or_default();
    let rows = ships
        .iter()
        .enumerate()
        .map(|(i, s)| mv_proto::RatingRow {
            ship: s.id,
            name: s.name.clone(),
            race: s.race,
            face: s.ai.face,
            rank: s.ai.rank,
            exp: s.ai.exp,
            careers: s.ai.career.to_vec(),
            wins: s.ai.wins,
            strength: share(power[i], top_p),
            wealth: share(money[i] as f64, top_m as f64),
            rewards: s.ai.rewards.clone(),
            rewards_visible: s.ai.rewards_visible,
            // Игрок в тюрьме — флаг: срок не ведётся, строке — 1.
            prison: if s.ai.in_prison {
                s.ai.prison.max(1)
            } else {
                s.ai.prison
            },
            prison_name: s
                .ai
                .jailed()
                .then(|| s.landed_on().and_then(|p| w.planets.get(&p)))
                .flatten()
                .map(|p| p.name.clone())
                .unwrap_or_default(),
            // Подчинённые — по кораблю: в текст — рейнджеры, не игроки;
            // значок «командует» — по всем кораблям галактики.
            partner: (s.ai.partner != 0)
                .then(|| (s.ai.partner, name(s.ai.partner), s.ai.partner_days)),
            subordinates: ships
                .iter()
                .filter(|x| x.ai.partner == s.id && !x.human && x.player.is_none())
                .map(|x| (x.name.clone(), x.ai.partner_days))
                .collect(),
            commands: w.ships.values().any(|x| x.ai.partner == s.id),
        })
        .collect();
    let mine = me.and_then(|m| w.ships.get(&m));
    mv_proto::RatingView {
        rows,
        outside: w
            .ai
            .outstanding
            .iter()
            .filter(|id| !ids.contains(id))
            .filter_map(|id| w.ships.get(id))
            .map(|s| (s.id, s.name.clone(), s.race, s.ai.face))
            .collect(),
        outstanding: w.ai.outstanding,
        special_wins: mine.map_or([0; 2], |s| s.ai.special_wins),
        dom_wins: mine.map_or([0; 8], |s| s.ai.dom_wins),
        pirate_partners: mine
            .map(|s| {
                s.ai.pirate_partners
                    .iter()
                    .filter_map(|id| w.ships.get(id))
                    .map(|p| (p.name.clone(), p.ai.partner_days))
                    .collect()
            })
            .unwrap_or_default(),
    }
}

pub fn journal_part(w: &World, player: PlayerId, c: &Cmd) -> Option<mv_proto::ServerMsg> {
    let journal = || {
        let ship = w.players.get(&player).and_then(|p| w.ships.get(&p.ship));
        ship.map_or(&[][..], |s| &s.ai.journal)
    };
    let (add, delete) = match c {
        Cmd::JournalAdd { .. } => (journal().last().cloned(), None),
        Cmd::JournalDelete { index } => (None, Some(*index)),
        _ => return None,
    };
    Some(mv_proto::ServerMsg::JournalPart {
        add,
        delete,
        len: journal().len() as u32,
    })
}

pub fn journal_view(w: &World, player: PlayerId) -> mv_proto::JournalView {
    let Some(s) = w.players.get(&player).and_then(|p| w.ships.get(&p.ship)) else {
        return mv_proto::JournalView::default();
    };
    mv_proto::JournalView {
        records: s.ai.journal.clone(),
        news: s
            .ai
            .visible_news()
            .iter()
            .map(|n| mv_proto::NewsInfo {
                id: n.id,
                day: n.day,
                text: n.text.clone(),
            })
            .collect(),
    }
}

/// Приказ движения своего корабля: после него сервер шлёт игроку предсказанный путь.
pub fn is_move_command(c: &Cmd) -> bool {
    matches!(
        c,
        Cmd::MoveTo { .. }
            | Cmd::MoveClick { .. }
            | Cmd::MoveStar { .. }
            | Cmd::Stop
            | Cmd::Afterburner { .. }
            | Cmd::Land { .. }
            | Cmd::LandAt { .. }
            | Cmd::Dock { .. }
            | Cmd::Jump { .. }
            | Cmd::MapTeleport { .. }
            | Cmd::Hole { .. }
            | Cmd::Attack { pursue: true, .. }
            | Cmd::Pursue { .. }
            | Cmd::PursueStop
            | Cmd::Follow { .. }
    )
}

/// Значок конца пути для клиента.
fn path_end(e: mv_world::predict::PathEnd) -> mv_proto::PathEnd {
    use mv_proto::PathEnd as P;
    use mv_world::predict::PathEnd as E;
    match e {
        E::Move => P::Move,
        E::Landing => P::Landing,
        E::Hole => P::JumpHole,
        E::FollowNear => P::FollowNear,
        E::FollowMin => P::FollowMin,
        E::FollowMax => P::FollowMax,
        E::Kamikaze => P::Kamikaze,
        E::AutoBattle => P::AutoBattle,
    }
}

/// Предсказанный путь корабля `ship` (`None` — свой) для игрока `player`. Чужой — только в звезде
/// игрока, не в гипере, в радиусе радара (`View::radar_range`), не Террон; иначе — отказ. `actual` — «фактический» путь.
pub fn ship_path(
    w: &mut World,
    player: PlayerId,
    ship: Option<ShipId>,
    actual: bool,
) -> mv_proto::ShipPath {
    let me = w.players.get(&player).map(|p| p.ship);
    let id = ship.or(me).unwrap_or(0);
    let found = (|| {
        let s = w.ships.get(&id)?;
        if Some(id) != me {
            let m = w.ships.get(&me?)?;
            let terron = w.ai.bosses.get(2).copied() == Some(id);
            let far = (s.x - m.x).hypot(s.y - m.y) > View::new(w).radar_range(m);
            if terron || s.star != m.star || s.hyper || m.hyper || far {
                return None;
            }
        }
        if actual {
            w.predict_actual_path(id)
        } else {
            w.predict_path(id)
        }
    })();
    let xy = |&(x, y): &(f64, f64)| [x as f32, y as f32];
    match found {
        Some(p) => mv_proto::ShipPath {
            ship: id,
            nodes: p.nodes.iter().map(xy).collect(),
            days: p.days,
            day_ends: p.day_ends.iter().map(|&n| n as u32).collect(),
            end: path_end(p.end),
            refused: false,
            planet: p.planet.map(|(id, track)| mv_proto::PathPlanet {
                id,
                track: track.iter().map(xy).collect(),
                step: mv_world::predict::TRACK_STEPS as u32,
            }),
        },
        None => mv_proto::ShipPath {
            ship: id,
            refused: true,
            ..mv_proto::ShipPath::default()
        },
    }
}

/// Положений астероида в ответе.
pub const ASTEROID_POINTS: usize = 2400;

/// Путь и карточка астероида `id` звезды корабля игрока; нет такого — отказ.
pub fn asteroid_path(w: &World, player: PlayerId, id: u32) -> mv_proto::AsteroidPath {
    let star = w
        .players
        .get(&player)
        .and_then(|p| w.ships.get(&p.ship))
        .map_or(0, |s| s.star);
    match (
        w.asteroid_path(star, id, ASTEROID_POINTS),
        w.asteroid_card(star, id),
    ) {
        (Some(pts), Some((name, text, speed, count))) => mv_proto::AsteroidPath {
            id,
            points: pts.iter().map(|&(x, y)| [x as f32, y as f32]).collect(),
            name,
            text,
            speed,
            count,
            refused: false,
        },
        _ => mv_proto::AsteroidPath {
            id,
            refused: true,
            ..mv_proto::AsteroidPath::default()
        },
    }
}

/// Команда клавиш экрана системы (протокол 48): после неё игроку — новый `Me` (форсаж, подбор, сообщения,
/// комплектации).
pub fn is_keys_command(c: &Cmd) -> bool {
    matches!(
        c,
        Cmd::Afterburner { .. }
            | Cmd::PickupToggle { .. }
            | Cmd::PickupItem { .. }
            | Cmd::PickupFirst { .. }
            | Cmd::RememberPrices { .. }
            | Cmd::ClearGoodsMessages
            | Cmd::UserNote { .. }
            // Клиент до очередного Me перестраивает полосу из старой копии сообщений.
            | Cmd::DeleteMessageAt { .. }
            | Cmd::DeleteMessage { .. }
            | Cmd::ReadMessage { .. }
            | Cmd::ComplSave { .. }
            | Cmd::ComplPick { .. }
    )
}

pub fn is_aim_command(c: &Cmd) -> bool {
    matches!(
        c,
        Cmd::Attack { .. }
            | Cmd::CeaseFire
            | Cmd::AimWeapon { .. }
            | Cmd::InterceptorTarget { .. }
            | Cmd::ClearWeaponTarget { .. }
            | Cmd::ClearTargets
            | Cmd::Pursue { .. }
            | Cmd::PursueStop
            | Cmd::Follow { .. }
    )
}

/// Команда разговора с кораблём: открыть, закрыть или ответ при открытом разговоре (`talking` — открыт до команды).
pub fn is_ship_talk_command(c: &Cmd, talking: bool) -> bool {
    matches!(
        c,
        Cmd::ShipTalk { .. }
            | Cmd::ShipTalkClose
            | Cmd::ShipTradeBuy { .. }
            | Cmd::ShipTradeSell { .. }
            | Cmd::ShipTradeClose
            | Cmd::ExchangePut { .. }
            | Cmd::ExchangeMoney { .. }
            | Cmd::ExchangeOk { .. }
    ) || (talking && matches!(c, Cmd::HailAnswer { .. }))
}

/// Окно для игрока: открытый разговор с кораблём, иначе самый ранний оклик ИИ, ждущий ответа;
/// нет — `None`.
pub fn hail_info(w: &World, player: PlayerId) -> Option<mv_proto::HailInfo> {
    use mv_world::hail::HailKind;
    if let Some(t) = ship_talk_info(w, player) {
        return Some(t);
    }
    let h = w.hail_views(player).into_iter().next()?;
    Some(mv_proto::HailInfo {
        close_disabled: false,
        exchange: None,
        from: h.from,
        kind: match h.kind {
            HailKind::Help => 0,
            HailKind::Goods => 1,
            HailKind::Money => 2,
            HailKind::Truce => 3,
            HailKind::Partner => 5,
        },
        name: h.name,
        captain: h.captain,
        kind_line: h.kind_line,
        target: h.target,
        text: h.text,
        answers: h
            .answers
            .into_iter()
            .enumerate()
            .map(|(i, a)| mv_proto::TalkLine {
                id: u32::from(a.id(h.kind, i)),
                text: a.text,
                blocked: false,
                snap: false,
            })
            .collect(),
        trade: None,
        sound: None,
        repair: None,
    })
}

/// Команда разговора на станции: после неё сервер шлёт игроку [`mv_proto::ServerMsg::Talk`] (кроме `TalkClose`).
pub fn is_talk_command(c: &Cmd) -> bool {
    matches!(
        c,
        Cmd::TalkOpen | Cmd::TalkAnswer { .. } | Cmd::ChangeNation { .. } | Cmd::BridgeOpen
    )
}

/// Разговор на станции для клиента: вид станции, владелец — раса пилота станции (0…4).
pub fn talk_view(w: &World, t: &mv_world::talk::StationTalk) -> mv_proto::TalkView {
    let owner = match t.planet {
        // Разговор скрипта в правительстве: владелец — владелец планеты.
        Some(p) => w.planets.get(&p).map_or(2, |p| p.owner.clamp(0, 7) as u8),
        None => w
            .ships
            .get(&t.station)
            .map_or(2, |s| s.race.clamp(0, 4) as u8),
    };
    let bridge = t.planet.is_none() && (t.is_bridge() || w.bridge_station_active(t.station));
    mv_proto::TalkView {
        station: t.station,
        kind: if t.planet.is_some() {
            "Planet".to_string()
        } else if bridge {
            "Bridge".to_string()
        } else {
            w.station_kind(t.station).to_string()
        },
        owner,
        special: if bridge {
            w.bridge_panel(t.station)
        } else {
            // Особое имя вида станции от скрипта: своя панель портрета и свой фон.
            (w.ships.get(&t.station).filter(|_| t.planet.is_none()))
                .map(|s| s.ai.type_key.clone())
                .filter(|key| !key.is_empty())
        },
        text: t.text.clone(),
        answers: t
            .answers
            .iter()
            .map(|l| mv_proto::TalkLine {
                id: l.id,
                text: l.text.clone(),
                blocked: l.blocked,
                snap: l.act.keeps_scroll(),
            })
            .collect(),
        exit: t.exit.clone(),
        gov_inject: t.overlay.as_ref().map(|o| mv_proto::GovInject {
            replace: o.replace.clone(),
            rules: o.rules.clone(),
        }),
        // Цены экрана выбора лица ставит сервер — по кораблю игрока (отправка разговора в `lib.rs`).
        nation_prices: Vec::new(),
        background: t.background.clone(),
        sound: None,
        video: t.video.clone(),
        table2: w.second_table(t),
    }
}

/// Команда разговора с правительством: после неё сервер шлёт игроку [`mv_proto::ServerMsg::Gov`].
pub fn is_gov_command(c: &Cmd) -> bool {
    matches!(
        c,
        Cmd::GovOpen
            | Cmd::QuestAsk
            | Cmd::QuestAccept { .. }
            | Cmd::QuestDecline
            | Cmd::QuestClose
            | Cmd::RobotTake { .. }
            | Cmd::RobotClose
            | Cmd::RobotRejectAll
            | Cmd::RobotSurrender { .. }
            | Cmd::GovBribe
            | Cmd::GovBuyMap { .. }
            | Cmd::GovBail { .. }
            | Cmd::GovMenu
            | Cmd::GoToPrison
            | Cmd::PrisonContinue
    )
}

/// Заключённые под залог на планете игрока `player`: корабль, полное имя, цена.
pub fn prisoners_info(
    w: &World,
    player: mv_world::model::PlayerId,
    planet: u32,
) -> Vec<mv_proto::PrisonerInfo> {
    let Some(sid) = w.players.get(&player).map(|p| p.ship) else {
        return Vec::new();
    };
    w.prisoners(sid, planet)
        .into_iter()
        .map(|p| mv_proto::PrisonerInfo {
            ship: p.ship,
            name: w.full_ship_name(p.ship),
            price: p.price,
        })
        .collect()
}

/// Ответ «купить карту» правительства планеты игроку `player`.
pub fn map_info(
    w: &World,
    player: mv_world::model::PlayerId,
    planet: u32,
) -> Option<mv_proto::MapInfo> {
    let sid = w.players.get(&player)?.ship;
    let o = w.map_offer(sid, planet)?;
    Some(mv_proto::MapInfo {
        place: o.place as u32,
        price: o.price,
        picks: w.map_picks(planet),
    })
}

/// Ответ «взятка» правительства планеты игроку `player`: цена и варианты текстов.
pub fn bribe_info(
    w: &World,
    player: mv_world::model::PlayerId,
    planet: u32,
) -> Option<mv_proto::BribeInfo> {
    let sid = w.players.get(&player)?.ship;
    let offer = w.bribe_offer(sid, planet)?;
    Some(mv_proto::BribeInfo {
        price: match offer {
            mv_world::gov_bribe::BribeOffer::Pirate => None,
            mv_world::gov_bribe::BribeOffer::Price(c) => Some(c),
        },
        picks: w.bribe_picks(planet),
    })
}

/// Описание планетарного боя для клиентов: номер `battle`, владелец
/// `owner`; имена звезды, планеты, игрока, место.
pub fn robot_start(
    w: &World,
    call: &mv_world::robots::RobotCall,
    battle: u32,
    owner: PlayerId,
) -> Option<mv_proto::RobotStart> {
    use mv_world::robots::RobotEntry;
    let t = w.robot_task(call)?;
    let star = w
        .stars
        .get(&t.star)
        .map(|s| s.name.clone())
        .unwrap_or_default();
    let planet = t
        .planet
        .and_then(|p| w.planets.get(&p))
        .map(|p| p.name.clone())
        .unwrap_or_default();
    let player = w
        .players
        .get(&owner)
        .map(|p| p.name.clone())
        .unwrap_or_default();
    let (entry, place, place_star) = match (&call.entry, t.place_ship) {
        (RobotEntry::Gov { .. }, _) => (0, planet.clone(), star.clone()),
        (RobotEntry::Terron { .. }, id) => (
            1,
            id.and_then(|id| w.ship_card(call.owner, id))
                .map(|c| c.name)
                .unwrap_or_default(),
            String::new(),
        ),
        (RobotEntry::Script { .. }, _) => (2, t.place.clone(), String::new()),
    };
    Some(mv_proto::RobotStart {
        battle,
        owner,
        entry,
        map_id: t.map_id,
        map_file: t.map_file,
        race: t.race,
        difficulty: t.difficulty,
        start: t.start,
        win: t.win,
        loss: t.loss,
        star,
        planet,
        player,
        place,
        place_star,
        net: None,
    })
}

/// Задание для клиента: имена и звёзды заказчика и цели.
pub fn quest_info(w: &World, q: &Quest) -> QuestInfo {
    let planet = |id: u32| {
        w.planets
            .get(&id)
            .map_or((String::new(), 0), |p| (p.name.clone(), p.star))
    };
    let (planet_name, planet_star) = planet(q.planet);
    // Цель по виду: звезда (вид 3), корабль (виды 1, 4), иначе планета.
    let (target_name, target_star, target_full) = match q.kind {
        3 => (
            w.stars
                .get(&q.target)
                .map(|s| s.name.clone())
                .unwrap_or_default(),
            q.target,
            String::new(),
        ),
        1 | 4 => w
            .ships
            .get(&q.target)
            .map_or((String::new(), 0, String::new()), |s| {
                (s.name.clone(), s.star, w.full_ship_name(s.id))
            }),
        _ => {
            let (n, s) = planet(q.target);
            (n, s, String::new())
        }
    };
    QuestInfo {
        warn_certificate: q.kind == 2 && !q.done && w.tq_warn_certificate(q),
        kind: q.kind,
        number: q.number,
        planet: q.planet,
        planet_name,
        planet_star,
        target: q.target,
        target_name,
        target_star,
        deadline: q.deadline,
        reward: q.reward,
        target_full,
        done: q.done,
        text: q.text.clone(),
        played: q.kind == 2 && w.tq_number(q).is_none(),
    }
}

pub fn gov_line(l: &Line) -> GovLine {
    GovLine {
        key: l.key.clone(),
        pick: l.pick,
    }
}

/// Разговор с правительством для клиента.
pub fn gov_view(w: &World, player: PlayerId, t: &GovTalk) -> GovView {
    let reply = t.talk.as_ref().map(|talk| match talk {
        Talk::Refuse(l) => GovReply::Refuse(gov_line(l)),
        Talk::Offer(o) => GovReply::Offer(QuestOffer {
            quest: quest_info(w, &o.quest),
            parsec: o.dist,
            step_reward: o.step_reward,
            step_days: o.step_days,
            extra: o.quest.kind == mv_world::gov_kinds::DEF_SHIP
                && mv_world::shopdata::tech_level(w) < w.rules.balance.delivery.extra_text,
        }),
        Talk::Taken {
            quest,
            parcel,
            line,
        } => GovReply::Taken {
            quest: quest_info(w, quest),
            parcel: *parcel,
            line: gov_line(line),
        },
        Talk::Declined => GovReply::Declined,
        Talk::Robot {
            id,
            before,
            no_reinforcements,
            ..
        } => GovReply::Robot(mv_proto::RobotOffer {
            map_id: id.clone(),
            before: gov_line(before),
            no_reinforcements: *no_reinforcements,
            win_range: w.robot_win_range(player, t.planet, *no_reinforcements),
        }),
    });
    GovView {
        planet: t.planet,
        ceremony: t.ceremony.clone(),
        bribe: None,
        map: None,
        prisoners: Vec::new(),
        no_quest: !w.quest_answer(t.planet),
        prison: t.prison.as_ref().map(|p| mv_proto::PrisonView {
            text: gov_line(&p.line),
            answer: gov_line(&p.answer),
            freed: p.freed,
        }),
        handed: t.handed.as_ref().map(|h| QuestDone {
            quest: quest_info(w, &h.quest),
            key: h.key.clone(),
            points: h.points,
            text: h.text.clone(),
            award: h.award.join("\r\n"),
        }),
        reply,
        greeting: t.greeting.as_ref().map(|g| {
            let goods = |x: [i64; 3]| GreetGoods {
                cnt: x[0],
                sale: x[1],
                buy: x[2],
            };
            let to = g.to_planet.and_then(|id| w.planets.get(&id));
            GreetingInfo {
                rule: g.rule,
                to_planet: to.map(|p| p.name.clone()).unwrap_or_default(),
                to_star: to
                    .and_then(|p| w.stars.get(&p.star))
                    .map(|st| st.name.clone())
                    .unwrap_or_default(),
                goods: g.goods.map(goods),
                to_goods: g.to_goods.map(goods),
            }
        }),
    }
}

/// Вопрос окна скрипта для клиента (протокол 124).
pub fn script_ask(a: &mv_world::modal::Ask) -> mv_proto::ScriptAsk {
    use mv_world::modal::Ask;
    match a.clone() {
        Ask::Message {
            text,
            buttons,
            dx,
            dy,
        } => mv_proto::ScriptAsk::Message {
            text,
            buttons,
            dx,
            dy,
        },
        Ask::YesNo {
            text,
            buttons,
            dx,
            dy,
        } => mv_proto::ScriptAsk::YesNo {
            text,
            buttons,
            dx,
            dy,
        },
        Ask::Number {
            title,
            text,
            min,
            max,
            limit,
            title2,
            start,
            variants,
        } => mv_proto::ScriptAsk::Number {
            title,
            text,
            min,
            max,
            limit,
            title2,
            start,
            variants,
        },
        Ask::Text {
            title,
            text,
            len,
            dx,
            dy,
        } => mv_proto::ScriptAsk::Text {
            title,
            text,
            len,
            dx,
            dy,
        },
        Ask::Count {
            title,
            text,
            min,
            max,
            price,
            limit,
            avail,
            total,
            start,
        } => mv_proto::ScriptAsk::Count {
            title,
            text,
            min,
            max,
            price,
            limit,
            avail,
            total,
            start,
        },
        Ask::Ui { func, args } => mv_proto::ScriptAsk::Ui { func, args },
        Ask::Form { name, state } => mv_proto::ScriptAsk::Form {
            name,
            state: mv_proto::FormState {
                nodes: state
                    .nodes
                    .into_iter()
                    .map(|n| mv_proto::FormNode {
                        node: n.node,
                        active: n.active,
                        disable: n.disable,
                        down: n.down,
                        text: n.text,
                        image: n.image,
                        style: n.style,
                        pos: n.pos,
                        size: n.size,
                        depth: n.depth,
                    })
                    .collect(),
                focus: state.focus,
            },
        },
        Ask::List {
            title,
            items,
            dx,
            dy,
        } => mv_proto::ScriptAsk::List {
            title,
            items,
            dx,
            dy,
        },
    }
}

/// Клиентское событие скрипта — сообщению клиенту (протокол 128).
pub fn script_ui(e: mv_world::modal::ScriptUi) -> mv_proto::ScriptUiEvent {
    use mv_world::modal::ScriptUi;
    match e {
        ScriptUi::MapCenter { x, y, rings } => mv_proto::ScriptUiEvent::MapCenter { x, y, rings },
        ScriptUi::Effect { name, x, y, scale } => {
            mv_proto::ScriptUiEvent::Effect { name, x, y, scale }
        }
        ScriptUi::ShipUpdate(change) => mv_proto::ScriptUiEvent::ShipUpdate(change),
        ScriptUi::LargeHelp(text) => mv_proto::ScriptUiEvent::LargeHelp(text),
        ScriptUi::UseNote { key } => mv_proto::ScriptUiEvent::UseNote { key },
        ScriptUi::Shot(fx) => mv_proto::ScriptUiEvent::Shot(fx),
        ScriptUi::Sound { key } => mv_proto::ScriptUiEvent::Sound { key },
        ScriptUi::ShipFilm { file, music } => mv_proto::ScriptUiEvent::ShipFilm { file, music },
        ScriptUi::FormClosed { name } => mv_proto::ScriptUiEvent::FormClosed { name },
        ScriptUi::SystemReenter => mv_proto::ScriptUiEvent::SystemReenter,
        ScriptUi::HoleMade { hole } => mv_proto::ScriptUiEvent::HoleMade { hole },
        ScriptUi::Blink { money } => mv_proto::ScriptUiEvent::Blink { money },
        ScriptUi::CenterShip => mv_proto::ScriptUiEvent::CenterShip,
        ScriptUi::ShipClose => mv_proto::ScriptUiEvent::ShipClose,
        ScriptUi::GoodsUsed {
            hand,
            left,
            laid,
            again,
        } => mv_proto::ScriptUiEvent::GoodsUsed {
            hand,
            left,
            laid,
            again,
        },
    }
}

/// Общий склад может изменить и скрипт произвольной команды. Сравниваем состав,
/// количество, место, цену, состояние и имя, которое может заменить скрипт.
pub(crate) fn storage_mark(w: &World) -> impl PartialEq + use<> {
    (!w.private_storage).then(|| {
        let items = w
            .stored_items
            .iter()
            .map(|s| {
                let i = &s.item;
                (
                    (s.order, s.ship, s.place_kind, s.place, s.cell),
                    (
                        i.id,
                        i.kind,
                        i.size,
                        i.price,
                        i.count,
                        i.condition.to_bits(),
                        i.hp,
                        i.broken,
                        i.custom_name.clone(),
                    ),
                )
            })
            .collect::<Vec<_>>();
        (w.storage.clone(), items)
    })
}

pub(crate) fn station_stock(w: &World, player: PlayerId) -> Option<(ShipId, Vec<u32>)> {
    let station = w.ships.get(&w.players.get(&player)?.ship)?.docked?;
    Some((
        station,
        w.ships.get(&station)?.shop.iter().map(|i| i.id).collect(),
    ))
}

/// Оценка клада планеты посадки игрока: она в описании звезды, а меняют её и команды — взятая находка,
/// надетый анализатор. `None` — игрок не на необитаемой планете.
pub(crate) fn wild_grade(w: &World, player: PlayerId) -> Option<(u32, Option<u8>)> {
    let ship = w.players.get(&player)?.ship;
    let planet = w.wild_planet(ship).ok()?;
    Some((planet, w.treasure_grade(planet, ship)))
}

/// Команда называет то, что игрок видел, а мир с тех пор другой: корпус продаётся иначе, на орбите уже другой зонд.
pub fn stale(w: &World, player: PlayerId, c: &Cmd) -> Option<Reject> {
    match *c {
        Cmd::QuestVote { run, page, .. } => {
            let q = w
                .prison_runs
                .get(&player)
                .map(|r| &r.screen)
                .or_else(|| w.tq_view().map(|r| &r.screen))?;
            ((q.run, q.page) != (run, page)).then_some(Reject::NoAnswer)
        }
        Cmd::BuyItem { id, swap, price } => {
            let other = |now: i64| price.is_some_and(|p| to_u32(now).max(1) != p);
            let changed = (w.shop_price(player, id)).is_some_and(other)
                || (w.hull_deal(player, id)).is_some_and(|now| swap.is_some_and(|s| s != now));
            changed.then_some(Reject::DealChanged)
        }
        Cmd::TakeFind {
            planet,
            item,
            col,
            row,
        } => {
            let ship = w.players.get(&player)?.ship;
            if w.wild_planet(ship).ok() != Some(planet) {
                return Some(Reject::NoItem);
            }
            let first = w.finds_for(ship, planet).into_iter().find_map(|x| {
                let f = &w.planets[&planet].finds[x.index];
                (x.open.is_some() && (f.col, f.row) == (col, row)).then_some(f.item.id)
            });
            (first != Some(item)).then_some(Reject::NoItem)
        }
        Cmd::ProbeToOrbit { orbit, target, .. }
        | Cmd::ProbeSwap {
            to: orbit, target, ..
        } if w.probe_at(player, orbit) != target => Some(Reject::NoItem),
        Cmd::ProbeFromOrbit { orbit, item }
        | Cmd::ProbeSwap {
            from: orbit, item, ..
        } => (item != 0 && w.probe_at(player, orbit) != Some(item)).then_some(Reject::NoItem),
        _ => None,
    }
}

/// Команда с зондами на орбитах: при общих зондах меняет и чужие.
pub fn is_probe_command(c: &Cmd) -> bool {
    matches!(
        c,
        Cmd::ProbeToOrbit { .. } | Cmd::ProbeFromOrbit { .. } | Cmd::ProbeSwap { .. }
    )
}

/// Команда на планете или у станции: после неё сервер шлёт `Me` игроку и людям на том же месте.
pub fn is_planet_command(c: &Cmd) -> bool {
    matches!(
        c,
        Cmd::BuyGoods { .. }
            | Cmd::SellGoods { .. }
            | Cmd::BuyItem { .. }
            | Cmd::ShopOpen
            | Cmd::SellItem { .. }
            | Cmd::SellAllItem { .. }
            | Cmd::SellHoldItem { .. }
            | Cmd::HangarDrone { .. }
            | Cmd::Install { .. }
            | Cmd::RepairHull
            | Cmd::RepairItem { .. }
            | Cmd::Refuel
            | Cmd::Refill { .. }
            | Cmd::LoadAll { .. }
            | Cmd::Chameleon { .. }
            | Cmd::Place { .. }
            | Cmd::Drop { .. }
            | Cmd::StackPart { .. }
            | Cmd::DropGoods { .. }
            | Cmd::UseItem { .. }
            | Cmd::Implant { .. }
            | Cmd::ToStorage { .. }
            | Cmd::FromStorage { .. }
            | Cmd::SwapHull { .. }
            | Cmd::GoodsToStorage { .. }
            | Cmd::GoodsFromStorage { .. }
            | Cmd::SellStoredGoods { .. }
            | Cmd::DropStoredGoods { .. }
            | Cmd::StoreAt { .. }
            | Cmd::GoodsStoreAt { .. }
            | Cmd::StoredGoodsAt { .. }
            | Cmd::SortStorage(_)
            | Cmd::PlaceStored { .. }
            | Cmd::StoreShift { .. }
            | Cmd::HandPut { .. }
            | Cmd::RenameDrone { .. }
            | Cmd::ItemOnItem { .. }
            | Cmd::HoldPut { .. }
            | Cmd::HandBack { .. }
            | Cmd::AllFromStorage { .. }
            | Cmd::AllToStorage { .. }
            | Cmd::SellHandGoods { .. }
            | Cmd::GoodsOnItem { .. }
            | Cmd::ProbeToOrbit { .. }
            | Cmd::ProbeFromOrbit { .. }
            | Cmd::ProbeSwap { .. }
            | Cmd::ProbeLay { .. }
            | Cmd::TakeFind { .. }
            | Cmd::RepairAll { .. }
    )
}

/// Звёзды галактики для карты; строки окна звезды — с отношением планет к кораблю игрока `me`.
pub fn stars_info(w: &World, me: Option<ShipId>) -> Vec<StarInfo> {
    // Отношения планет к игроку — одним видом мира на все звёзды.
    let rel = me.map(|m| w.planet_relations_to(m)).unwrap_or_default();
    let here = (me.and_then(|m| w.ships.get(&m)).filter(|s| !s.hyper)).map(|s| s.star);
    w.stars
        .values()
        .map(|s| {
            let constellation = s.ai.constellation;
            StarInfo {
                id: s.id,
                map_radius: (w.kept_diameter(s) * 0.5) as f32,
                name: s.name.clone(),
                x: s.x as f32,
                y: s.y as f32,
                graph: s.graph.clone(),
                seed: s.seed,
                constellation,
                // Открыта на карте игрока. Своя звезда видна и в
                // закрытом секторе: туда попадают воскрешением, и без неё на карте не понять, где ты.
                visible: w.sector_open_for(me, constellation) || here == Some(s.id),
                owners: star_owners(w, s.id),
                faction: s.ai.faction,
                faction_name: s.ai.faction_name.clone(),
                objects: star_objects(w, s.id, me, &rel),
                battle: w.map_battle(s.id),
                hole: w.map_hole(s.id),
                hole_image: galaxy_hole_image(w, s.id),
                forces: me.map(|m| w.map_forces(m, s.id)).unwrap_or_default(),
                summary: me.map(|m| w.map_summary(m, s.id)).unwrap_or_default(),
                label: s.ai.map_label.clone(),
            }
        })
        .collect()
}

/// Дыра с наибольшим приоритетом, при равенстве остаётся первая.
fn galaxy_hole_image(w: &World, star: StarId) -> String {
    let mut choice = None;
    for h in w
        .holes
        .values()
        .filter(|h| h.star1 == star && h.map != "NoEntry")
    {
        let graph = if h.graph.is_empty() {
            "Hole.00"
        } else {
            &h.graph
        };
        let block = w.cfg_main.block(&format!("Data.SE.{graph}"));
        let priority = block
            .and_then(|b| b.get("GalaxyPriority"))
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(80);
        if choice.is_none_or(|(best, _)| priority > best) {
            choice = Some((
                priority,
                block.and_then(|b| b.get("GalaxyImage")).unwrap_or_default(),
            ));
        }
    }
    choice.map_or_else(String::new, |(_, image)| image.into())
}

/// Где строка корабля с графикой `graph` видна в окне звезды: на карте галактики и в режиме
/// приказов — только станции (`station`), параметр `HideOnStarInfo` не читается; на плёнке дня отбор — по графике, а не
/// по виду корабля. На численность сводки фильтр не влияет.
fn star_row_views(w: &World, graph: &str, station: bool) -> u8 {
    use mv_proto::{STAR_ROW_FILM, STAR_ROW_ORDERS};
    let param = |key: &str| w.cfg_main.get(&format!("Data.SE.{graph}.{key}"));
    let icon = || param("ImageI").is_some_and(|s| !s.trim().is_empty());
    let (shown, film) = if graph.starts_with("Ruins.") {
        let hidden = matches!(
            param("HideOnStarInfo"),
            Some("1" | "Yes" | "yes" | "True" | "true" | "TRUE")
        ) || matches!(
            graph,
            "Ruins.Blazer" | "Ruins.Keller" | "Ruins.Terron" | "Ruins.FighterSwarm"
        );
        (true, !hidden)
    } else {
        let shown = graph.starts_with("Ship.") && icon();
        (shown, shown)
    };
    u8::from(shown && station) * STAR_ROW_ORDERS + u8::from(film) * STAR_ROW_FILM
}

/// Строки окна звезды `InfoStar`: планеты — в порядке списка звезды; каждая
/// станция в обычном космосе (по номеру) — перед первым объектом, который дальше от центра звезды (по квадрату
/// расстояния; при равенстве — после). Расстояние планеты — радиус орбиты. Записи скриптов — потом; «полностью
/// исследована» — нет (клеток поверхности в мире нет).
fn star_objects(
    w: &World,
    star: StarId,
    me: Option<ShipId>,
    rel: &std::collections::BTreeMap<mv_world::PlanetId, i32>,
) -> Vec<StarObject> {
    let Some(st) = w.stars.get(&star) else {
        return Vec::new();
    };
    let mut rows: Vec<(f64, StarObject)> = st
        .planets
        .iter()
        .filter_map(|id| w.planets.get(id))
        .map(|p| {
            let inhabited = p.has_market();
            let kind = StarObjectKind::Planet {
                size: p.size,
                owner: inhabited.then(|| p.owner.clamp(0, 255) as u8),
                race: p.race.clamp(0, 255) as u8,
                main_pirate: p.ai.main_pirate,
                economy: p.econ.economy,
                relation: me
                    .filter(|_| inhabited)
                    .and_then(|_| rel.get(&p.id).copied())
                    .map(mv_world::infoship::relation_level),
                population: p.econ.population,
                government: p.econ.government,
                holder: p.owner.clamp(0, 255) as u8,
                // Неисследованных клеток: всего минус разведано — вода, суша, горы.
                // На карте игрока — по его прогрессу.
                unexplored: {
                    let done = me.map_or([1, 3, 5].map(|i| p.surface[i]), |m| w.explored(m, p.id));
                    [0, 1, 2].map(|k| (p.surface[2 * k] - done[k]).max(0) as u32)
                },
                // Оценка клада — только в своей звезде.
                treasure: me
                    .filter(|m| w.ships.get(m).is_some_and(|s| s.star == star))
                    .and_then(|m| w.treasure_grade(p.id, m)),
                faction: p.ai.faction_name.clone(),
                emblem: (p.owner != 6 && !p.ai.main_pirate)
                    .then(|| w.planet_emblem_image(p.id))
                    .flatten()
                    .unwrap_or_default(),
            };
            let row = StarObject {
                id: p.id,
                name: p.name.clone(),
                graph: p.graph.clone(),
                kind,
            };
            (p.orbit_r * p.orbit_r, row)
        })
        .collect();
    for x in w.ships_in_star(star).filter(|x| x.in_space()) {
        let views = star_row_views(w, &x.graph, x.is_station());
        if views == 0 {
            continue;
        }
        let d2 = x.x * x.x + x.y * x.y;
        let row = StarObject {
            id: x.id,
            name: x.name.clone(),
            graph: x.graph.clone(),
            kind: StarObjectKind::Station {
                kind: w.type_name_key(x).unwrap_or_default().to_string(),
                views,
            },
        };
        let at = rows.iter().position(|r| r.0 > d2).unwrap_or(rows.len());
        rows.insert(at, (d2, row));
    }
    rows.into_iter().map(|r| r.1).collect()
}

/// Владельцы обитаемых планет звезды для имени на карте: первый — владелец первой обитаемой
/// планеты (по порядку планет звезды), дальше — остальные разные владельцы по возрастанию номера.
/// Владельцы для имени звезды на карте: первый — владелец первой обитаемой планеты в списке
/// звезды (владелец ≠ 6, доминаторы — тоже обитаемые), дальше — остальные владельцы 0…5 и 7 по возрастанию. Обитаемых
/// нет — пусто (имя белым).
fn star_owners(w: &World, star: StarId) -> Vec<u8> {
    let Some(s) = w.stars.get(&star) else {
        return Vec::new();
    };
    let owners: Vec<u8> = s
        .planets
        .iter()
        .filter_map(|id| w.planets.get(id))
        .map(|p| p.owner as u8)
        .filter(|&o| o <= 7 && o != 6)
        .collect();
    let Some(&head) = owners.first() else {
        return Vec::new();
    };
    let mut rest = owners;
    rest.sort_unstable();
    rest.dedup();
    let mut out = vec![head];
    out.extend(rest.into_iter().filter(|&o| o != head));
    out
}

/// Игроки партии; `battle` — кто сейчас в планетарном бою, `busy` — кто не в основной игре.
pub fn players_info(
    w: &World,
    online: &dyn Fn(PlayerId) -> bool,
    battle: &[PlayerId],
    busy: &[PlayerId],
) -> Vec<PlayerInfo> {
    w.players
        .values()
        .map(|p| {
            let s = w.ships.get(&p.ship);
            let hyper_to = s.and_then(|s| s.hyper_info()).map(|(to, _)| to);
            let planet = s
                .and_then(|s| s.planet)
                .and_then(|id| w.planets.get(&id))
                .map(|pl| pl.name.clone());
            let station = s
                .and_then(|s| s.docked)
                .and_then(|id| w.ships.get(&id))
                .map(|st| st.name.clone());
            let (place_kind, place) = match (planet, station) {
                (Some(n), _) => (1, n),
                (None, Some(n)) => (2, n),
                _ => (0, String::new()),
            };
            PlayerInfo {
                id: p.id,
                name: p.name.clone(),
                ship: p.ship,
                star: s.map_or(0, |s| s.star),
                hyper_to,
                online: online(p.id),
                ready: w.player_ready(p),
                flight: p.auto,
                race: s.map_or(0, |s| s.race),
                face: s.map_or(0, |s| s.ai.face),
                graph: s.map(|s| s.graph.clone()).unwrap_or_default(),
                place_kind,
                place,
                battle: battle.contains(&p.id),
                busy: busy.contains(&p.id),
            }
        })
        .collect()
}

/// Корабли для клиента до расчёта дня — в звёздах `stars`: корпус на начало показанного дня и сведения о тех, кто
/// за день погибнет и уйдёт из мира.
pub fn ships_before(w: &World, stars: &[StarId]) -> ShipsBefore {
    w.ships
        .values()
        .filter(|s| stars.contains(&s.star))
        .map(|s| (s.id, (s.star, s.list_pos, ship_info(w, s))))
        .collect()
}

/// См. [`ships_before`]: звезда, место в её списке, сведения.
pub type ShipsBefore = BTreeMap<ShipId, (StarId, u32, ShipInfo)>;

fn still_track(x: &Ship) -> ShipTrack {
    ShipTrack {
        id: x.id,
        keys: vec![Key {
            frame: 0,
            x: x.x as f32,
            y: x.y as f32,
            angle: x.angle as f32,
        }],
        from: 0,
        to: FRAMES - 1,
    }
}

pub fn drone_released(w: &World, me: ShipId, drone: &Ship) -> mv_proto::ServerMsg {
    let mut ship = ship_info(w, drone);
    ship.card = card_view(w, me, drone.id);
    mv_proto::ServerMsg::DroneReleased {
        star: drone.star,
        ship: Box::new(ship),
        track: still_track(drone),
    }
}

fn ship_info(w: &World, x: &Ship) -> ShipInfo {
    let (hull, hull_max) = hull_of(x);
    ShipInfo {
        id: x.id,
        name: x.name.clone(),
        graph: x.graph.clone(),
        player: x.player,
        size: w.screen_size(x),
        station: x.draws_upright(),
        alpha: x.look.alpha,
        script_visibility: x.ai.script_visibility,
        tail_boost: x.afterburner,
        owner: x.owner,
        hull,
        hull_max,
        docked: x.docked.is_some(),
        card: None,
        dock: w.dockable(x.id),
        film_card: None,
        side_color: w.ship_side_color(x.id),
        pilot_race: x.player.map(|_| x.race),
        script_look: x.look.script_chameleon,
        newcomer: false,
    }
}

/// Карточки кораблей вида звезды для корабля игрока `me`: у погибших за день
/// (их уже нет в мире) карточки нет.
pub fn add_cards(view: &mut StarView, w: &World, me: ShipId) {
    use mv_proto::{PartnerInfo, PartnerSpot};
    // В строке напарников важен порядок списка, иначе нажатие выбирает
    // другой корабль. Номера кораблей после перелётов идут вразнобой.
    let mut partners: Vec<_> = w
        .ships
        .values()
        .filter(|s| s.id != me && s.ai.partner == me)
        .collect();
    partners.sort_by_key(|s| {
        (
            w.ai.star_order
                .iter()
                .position(|id| *id == s.star)
                .unwrap_or(usize::MAX),
            s.star,
            s.list_pos,
            s.id,
        )
    });
    view.partners = partners
        .into_iter()
        .map(|s| PartnerInfo {
            id: s.id,
            portrait: w.partner_portrait(s),
            spot: if s.hyper || s.star != view.id {
                PartnerSpot::Away
            } else if let Some(id) = s.planet {
                PartnerSpot::Planet(id)
            } else if let Some(id) = s.docked {
                PartnerSpot::Station(id)
            } else {
                PartnerSpot::Space
            },
        })
        .collect();
    // Одним видом мира на все карточки.
    let ids: Vec<ShipId> = view.ships.iter().map(|s| s.id).collect();
    for (s, c) in view.ships.iter_mut().zip(w.ship_cards(me, &ids)) {
        s.card = c.map(card_proto);
    }
    // Карточки предметов космоса: строка состояния — по знанию техники игрока.
    mark_items(w, me, &w.space_items_gear(view.id), &mut view.items);
}

pub(crate) fn mark_items(w: &World, me: ShipId, gear: &[GearItem], items: &mut [SpaceItemInfo]) {
    if let Some(me) = w.ships.get(&me) {
        // Карточки и снаряжение следуют списку звезды. Не ищем каждый предмет заново.
        for (i, g) in items.iter_mut().zip(gear) {
            debug_assert_eq!(i.id, g.id);
            if let Some(info) = &mut i.info {
                viewer_marks(w, me, g, info);
            }
        }
    }
}

/// Карточки плёнки: чья звезда, корабли и их карточки.
pub type FilmCards = (StarId, Vec<(ShipId, Option<mv_proto::ShipCard>)>);

/// Карточки кораблей звезды `star` на плёнке суток — по миру до их расчёта:
/// весь её список, и те, кто ещё в гипере, — за сутки они могут прилететь.
pub fn film_cards(w: &World, me: ShipId, star: StarId) -> FilmCards {
    let ids: Vec<ShipId> = (w.ships.values())
        .filter(|s| s.star == star)
        .map(|s| s.id)
        .collect();
    let cards = w.film_cards(me, &ids);
    let list = ids
        .into_iter()
        .zip(cards.into_iter().map(|c| c.map(card_proto)))
        .collect();
    (star, list)
}

/// Вписать в вид звезды карточки плёнки там, где они не те же, что на конец суток. Кого в начале суток в звезде не было,
/// у того на их плёнке карточки нет; сняты они в другой звезде — о здешних неизвестно.
pub fn add_film_cards(view: &mut StarView, (star, cards): &FilmCards) {
    for s in &mut view.ships {
        match cards.iter().find(|(id, _)| *id == s.id) {
            Some((_, c)) => s.film_card = c.clone().filter(|_| *c != s.card),
            None => s.newcomer = *star == view.id,
        }
    }
}

/// Карточка `InfoShip` корабля `id` для корабля игрока `me`: в космосе и в ангаре.
fn card_view(w: &World, me: ShipId, id: ShipId) -> Option<mv_proto::ShipCard> {
    w.ship_card(me, id).map(card_proto)
}

fn card_proto(c: mv_world::infoship::ShipCard) -> mv_proto::ShipCard {
    mv_proto::ShipCard {
        name: c.name,
        partner: c.partner,
        emblem: c.emblem,
        kind: c.kind,
        speed: c.speed,
        open: c.open,
        hull: c.hull,
        hull_max: c.hull_max,
        defense: c.defense,
        armor: c.armor,
        scan: c.scan.map(|a| mv_proto::ShipScan {
            accuracy: a.accuracy,
            repair: a.repair,
            mobility: a.mobility,
            damage: a.damage,
            armed: a.armed,
        }),
        win: c.win,
        relation: c.relation,
        bar: c.bar,
        program: c.program,
        effects: c.effects,
        status: c.status,
    }
}

/// Предметы в космосе звезды `star` — для клиента.
pub fn items_info(w: &World, star: StarId) -> Vec<SpaceItemInfo> {
    items_and_gear(w, star).0
}

pub(crate) fn items_and_gear(w: &World, star: StarId) -> (Vec<SpaceItemInfo>, Vec<GearItem>) {
    let Some(s) = w.stars.get(&star) else {
        return Default::default();
    };
    // Вид мира и записи предметов — одни на весь список: на каждый предмет они искались заново.
    let v = View::new(w);
    let gear = w.space_items_gear(star);
    let items = s.items.iter().zip(&gear);
    (
        items.map(|(i, g)| space_item_info(&v, i, g)).collect(),
        gear,
    )
}

fn space_item_info(v: &View, i: &mv_world::look::SpaceItem, g: &GearItem) -> SpaceItemInfo {
    let mut pic = item_pic(i);
    // В старых партиях при гибели корабля имя блока осталось лишь в полной записи.
    if i.kind == mv_world::item_look::USELESS && pic.first.is_none() && !g.name.is_empty() {
        pic.first = Some(g.name.clone());
    }
    SpaceItemInfo {
        id: i.id,
        kind: i.kind,
        x: i.x as f32,
        y: i.y as f32,
        block: pic.block,
        first: pic.first,
        info: Some(item_info(v, None, None, g, false)),
    }
}

/// Предметы звезды `star`, выброшенные и пропавшие за одни сутки ([`mv_world::sim::DayResult::fallen`]): ни в начале их, ни
/// в конце в звезде не лежали, а в плёнке летят.
pub fn fallen_info(
    w: &World,
    star: StarId,
    fallen: &[(StarId, mv_world::look::SpaceItem, GearItem)],
) -> Vec<SpaceItemInfo> {
    let v = View::new(w);
    (fallen.iter().filter(|f| f.0 == star))
        .map(|(_, i, g)| space_item_info(&v, i, g))
        .collect()
}

/// Предмет, выброшенный на арену: вид — как в космосе, место считает бой.
pub fn thrown_info(w: &World, it: &GearItem) -> SpaceItemInfo {
    let pic = item_pic(&mv_world::shipcmd::space_look(it));
    SpaceItemInfo {
        id: it.id,
        kind: it.kind,
        x: 0.0,
        y: 0.0,
        block: pic.block,
        first: pic.first,
        info: Some(item_info(&View::new(w), None, None, it, false)),
    }
}

/// См. [`items_mark`].
pub type ItemsMark = Vec<(u32, i32, String)>;

/// Номера, количества и скриптовые имена предметов звезды: сменились — клиенту нужен новый список ([`mv_proto::ServerMsg::StarItems`]).
pub fn items_mark(w: &World, star: StarId) -> ItemsMark {
    let items = w.stars.get(&star).map_or(&[][..], |s| &s.items);
    items
        .iter()
        .map(|i| {
            let name =
                w.ai.space_gear
                    .get(&i.id)
                    .map(|it| it.custom_name.clone())
                    .unwrap_or_default();
            (i.id, i.count, name)
        })
        .collect()
}

/// Предметы из `before` (начало суток), которых к концу суток в звезде нет, а плёнка `film` их показывает: крюк втянул
/// и подобрал, выстрел взорвал, скрипт забрал. Без них клиенту нечего вести по плёнке — предмет исчезал бы с её первым
/// кадром.
pub fn items_gone(
    before: &[SpaceItemInfo],
    after: &[SpaceItemInfo],
    film: &mv_film::Film,
) -> Vec<SpaceItemInfo> {
    use mv_film::EventKind as E;
    let shown = |id: u32| {
        film.items.iter().any(|t| t.id == id)
            || film.events.iter().any(|e| match e.kind {
                E::ItemTaken { item, .. } | E::ItemImpact { item, .. } => item == id,
                // Сгорел у звезды.
                E::Shot {
                    to,
                    to_kind: mv_film::TO_ITEM,
                    killed: true,
                    ..
                } => to == id,
                _ => false,
            })
    };
    before
        .iter()
        .filter(|i| !after.iter().any(|a| a.id == i.id) && shown(i.id))
        .cloned()
        .collect()
}

/// Вид звезды: планеты в начале текущего дня мира и корабли звезды плюс `extra` (кто встречается в плёнке). Корпус и
/// сведения о погибших за день — из `before` (снятого до расчёта дня).
pub fn star_view(
    w: &World,
    star: StarId,
    extra: impl IntoIterator<Item = ShipId>,
    before: &ShipsBefore,
) -> StarView {
    let s = &w.stars[&star];
    let bounds = w.price_bounds();
    let mut ids: Vec<ShipId> = w.ships_in_star(star).map(|x| x.id).collect();
    ids.extend(extra);
    // Порядок списка звезды: по нему корабли встают на сцену и ищутся под мышью. У кого он был в
    // начале суток — место тогдашнее (погибшие и улетевшие его хранят), прочие — за ними.
    ids.sort_unstable_by_key(|&id| match before.get(&id) {
        Some(&(at, pos, _)) if at == star => (false, pos, id),
        _ => (true, w.ships.get(&id).map_or(u32::MAX, |x| x.list_pos), id),
    });
    ids.dedup();
    StarView {
        partners: Vec::new(),
        id: s.id,
        name: s.name.clone(),
        graph: s.graph.clone(),
        bg: s.bg,
        planets: s
            .planets
            .iter()
            .filter_map(|p| w.planets.get(p))
            .map(|p| PlanetInfo {
                id: p.id,
                name: p.name.clone(),
                r: p.orbit_r as f32,
                angle: p.orbit_angle as f32,
                speed: p.orbit_speed as f32,
                size: p.size,
                graph: p.graph.clone(),
                race: p.race,
                owner: p.owner,
                spin_ms: p.spin_ms,
                moons: p.moons.clone(),
                spin_step: p.spin_step,
                ring: p.ring,
                // Радиус графики (протокол 136): 0 у рождённых в мире — клиент берёт `size`.
                graph_r: p.graph_radius,
                ad_goods: advert_goods(p, &bounds),
                no_landing: p.no_landing,
            })
            .collect(),
        ships: ids
            .iter()
            .filter_map(|id| {
                let old = before.get(id).map(|x| &x.2);
                let Some(x) = w.ships.get(id) else {
                    return old.cloned();
                };
                let mut info = ship_info(w, x);
                if let Some(o) = old {
                    (info.hull, info.hull_max) = (o.hull, o.hull_max);
                    info.tail_boost = o.tail_boost;
                } else {
                    info.tail_boost = false;
                }
                Some(info)
            })
            .collect(),
        asteroids: s
            .asteroids
            .iter()
            .map(|a| AsteroidInfo {
                id: a.id,
                graph: a.graph.clone(),
            })
            .collect(),
        items: items_info(w, star),
        gone: Vec::new(),
        holes: holes_info(w, star),
        radius: s.sys_radius as f32,
    }
}

/// Чёрные дыры звезды.
pub fn holes_info(w: &World, star: StarId) -> Vec<HoleInfo> {
    w.holes
        .values()
        .flat_map(|h| {
            h.points_in(star).into_iter().map(|(x, y)| HoleInfo {
                id: h.id,
                graph: h.graph.clone(),
                kind: h.kind,
                x: x as f32,
                y: y as f32,
                closed: h.map == "NoEntry",
                day: h.day,
            })
        })
        .collect()
}

/// Ворота сейва в звезде `star`, пока не посчитан ни один день: угол картинки — `(байт + 128)
/// mod 256`, сторона — не больше холста 200.
pub fn gates_info(w: &World, star: StarId) -> Vec<mv_proto::GateInfo> {
    w.saved_gates
        .iter()
        .filter(|g| g.star == star && g.day == w.day)
        .map(|g| mv_proto::GateInfo {
            x: g.x,
            y: g.y,
            angle: f32::from(g.angle.wrapping_add(128)) * 360.0 / 256.0,
            side: f32::from(g.side.min(200)),
            label: g.text.clone(),
        })
        .collect()
}

/// Фоновые образы экрана системы корабля `ship` для снимка.
pub fn space_images(w: &World, ship: ShipId) -> Vec<SpaceImageInfo> {
    w.sky_for(ship)
        .iter()
        .map(|i| SpaceImageInfo {
            template: i.template,
            center: i.center.map(|v| v as f32),
            point: i.point.map(|v| v as f32),
            step: i.step as f32,
            frame: i.frame,
        })
        .collect()
}

pub fn me_view(w: &World, player: PlayerId) -> Option<MeView> {
    let p = w.players.get(&player)?;
    let s = w.ships.get(&p.ship)?;
    let (camera_x, camera_y, camera_follow) = w.camera_for(player)?;
    let (hyper_to, hyper_days) = match s.hyper_info() {
        Some((to, days)) => (Some(to), days),
        None => (None, 0),
    };
    let (hull, hull_max) = hull_of(s);
    let tank = s
        .gear
        .equipment
        .iter()
        .find(|i| i.kind == TANK && i.installed);
    let desk = w.desk(s.id);
    let market = desk.is_some();
    let v = View::new(w);
    let info = |it: &GearItem, mine: bool, market: bool| {
        item_info(&v, mine.then_some(s), Some(s), it, market)
    };
    // Склад места: у пристыкованного к станции — склад станции (вид места 1), иначе планеты.
    let place = match s
        .docked
        .filter(|d| w.ships.get(d).is_some_and(|x| x.is_station()))
    {
        Some(st) => Some((1, st)),
        None => s.planet.map(|p| (0, p)),
    };
    // Склад места по номерам ячеек: повторы — как их чинит мир перед действием с ячейкой.
    let cells = place
        .map(|at| w.storage_cells(s.id, at))
        .unwrap_or_default();
    let storage = cells
        .iter()
        .filter_map(|&(r, cell)| match r {
            mv_world::shipcmd::store_cell::Rec::Item(i) => {
                let item = &w.stored_items[i].item;
                let mut it = info(item, true, market);
                it.cell = Some(cell);
                // Экран станции или транклюкатора: модуль со склада — в их предметы.
                if let Some(st) = w.station_screen(s.id) {
                    (it.fits, it.fit_locked) = module_fits(w, s.id, st, item);
                }
                Some(it)
            }
            mv_world::shipcmd::store_cell::Rec::Goods(_) => None,
        })
        .collect();
    // Товар склада того же места, без пустых записей.
    let storage_goods = cells
        .iter()
        .filter_map(|&(r, cell)| match r {
            mv_world::shipcmd::store_cell::Rec::Goods(i) => {
                let g = &w.storage[i];
                Some(mv_proto::StorageGoods {
                    kind: g.kind,
                    count: g.count as u32,
                    price: g.price,
                    cell,
                })
            }
            mv_world::shipcmd::store_cell::Rec::Item(_) => None,
        })
        .collect();
    let rescue = w.capsule_camera(player);
    let (view_star, camera_x, camera_y, carrier_ship) = rescue
        .map_or((s.star, camera_x, camera_y, None), |(id, x, y, carrier)| {
            (id, x as _, y as _, carrier)
        });
    Some(MeView {
        player,
        ship: s.id,
        star: view_star,
        landed_on: if rescue.is_some() {
            None
        } else {
            s.landed_on()
        },
        hyper_to,
        hyper_days,
        jump_targets: w.jump_targets_of(s.id),
        jump_order: (s.order.kind == mv_world::OrderKind::Jump
            && w.stars.contains_key(&s.order.obj))
        .then_some(s.order.obj),
        clicks: {
            let r = w.click_rules(s.id);
            mv_proto::ClickRules {
                no_scan: r.no_scan,
                no_talk: r.no_talk,
                talk_closed: s.ai.talk_closed,
                no_aim: r.no_aim,
                swarmed: r.swarmed,
                drones: r.drones,
            }
        },
        cargo_emblem: w.cargo_emblem(s),
        mods: w.mods_line(),
        star_terron: w
            .star_terron(s.star)
            .and_then(|id| w.ships.get(&id))
            .filter(|_| !s.hyper)
            .map(|t| {
                let mut info = ship_info(w, t);
                info.card = card_view(w, s.id, t.id);
                Box::new(info)
            }),
        jump_engine: w.jump_range(s) as f32,
        jump_fuel: w
            .fuel_reach(s)
            .map_or(1.0, |f| (f as f64).min(w.jump_range(s))) as f32,
        speed: s.speed as f32,
        camera_x,
        camera_y,
        camera_follow,
        panel_up: w.panel_for(player),
        scan_closed: s.ai.scan_closed,
        dead: p.dead,
        death: p.death,
        death_planet: p.death_planet.clone(),
        death_factions: p.death_factions.clone(),
        death_rule: (
            w.death_rule.penalty.number(),
            w.death_rule.capsule,
            w.death_rule.capsule_days,
        ),
        death_status: w.death_status(player).map(|d| {
            let star = |id: u32| w.stars.get(&id).map(|s| s.name.clone()).unwrap_or_default();
            let who = |id: PlayerId| {
                w.players
                    .get(&id)
                    .map(|p| p.name.clone())
                    .unwrap_or_default()
            };
            mv_proto::DeathView {
                capsule_left: w.capsule_remaining(player),
                carrier_ship,
                penalty: d.penalty,
                fine: d.fine,
                capsule_star: d.capsule.map(|c| star(c.0)).unwrap_or_default(),
                capsule_carrier: d.capsule.and_then(|c| c.1).map(who).unwrap_or_default(),
                wreck_star: d.wreck.map(star).unwrap_or_default(),
                can_respawn: d.can_respawn,
            }
        }),
        hull,
        hull_max,
        fuel: tank.map_or(0, |t| t.fuel),
        fuel_cap: tank.map_or(0, |t| u32::from(t.cap)),
        money: s.ai.money,
        debt: w.debt_of(player),
        cargo: s
            .ai
            .cargo
            .iter()
            .map(|c| CargoInfo {
                count: c.count,
                cost: c.cost.max(0) as u32,
            })
            .collect(),
        free_space: free_space(s),
        mass: w.ship_mass(s) as i32,
        defense: w
            .ship_card(s.id, s.id)
            .map(|c| (c.defense, c.armor.unwrap_or(0))),
        capital: {
            let flagship = mv_world::flagship::flagship(s);
            (flagship > 0).then(|| {
                // У собственного мостика мода может не быть перехватчиков.
                let c = mv_world::flagship::capital(s).copied().unwrap_or_default();
                let count = w.swarm_count(s.id) as u32;
                let cfg = &w.rules.balance.swarm;
                mv_proto::CapitalInfo {
                    flagship,
                    shields: c.shields,
                    interceptors: c.interceptors,
                    energy: c.energy,
                    energy_max: c.energy_max,
                    count,
                    deploy_cost: c.deploy_cost_with(cfg),
                    energy_out: cfg.pass * count as i32,
                    energy_in: mv_world::flagship::energy_gain(w, s),
                    swarm_range: Some(cfg.range as f32),
                    bridge_available: !s.hyper
                        && w.bridges.get(&s.id).is_none_or(|b| b.mode <= 0)
                        && !w.arcade_calls.iter().any(|a| a.owner == s.id),
                }
            })
        },
        attack: w.follow_targets.get(&s.id).copied(),
        follow: (s.order.kind == mv_world::OrderKind::Follow
            && !w.follow_targets.contains_key(&s.id))
        .then_some((s.order.obj, s.order.state.min(1) as u8)),
        docked: if rescue.is_some() { None } else { s.docked },
        docked_hyper: s
            .docked
            .and_then(|d| w.ships.get(&d))
            .is_some_and(|st| st.in_hyper()),
        gear: s
            .gear
            .equipment
            .iter()
            .map(|it| info(it, true, market))
            .collect(),
        planet: desk.map(|d| planet_desk(&v, &d, s.id)),
        artifacts: s
            .gear
            .artifacts
            .iter()
            .map(|it| info(it, true, market))
            .collect(),
        amp_arts: w.amplified_arts(s, false),
        art_repeat: w.rule_on(34),
        limits: mv_proto::RuleLimits {
            trade: w.rules.balance.stores.relation,
            arrest: w.rules.balance.authority.arrest,
            repair: w.rules.balance.stores.repair as f32,
        },
        storage,
        storage_goods,
        wild: wild_view(&v, s),
        station_ship: station_ship_view(&v, s),
        chameleon: (!s.look.script_chameleon && !w.module_waits(s.id, s.id)).then_some(
            mv_proto::ChameleonInfo {
                on: s.look.chameleon,
                series: s.look.chameleon_series,
                // Облик — из записи: пишется при выборе серии и смене корпуса, при загрузке — из сейва.
                kind: s.look.chameleon_kind,
                charges: s.ai.chameleon_charges,
            },
        ),
        wb_flight: w.wb_riding(s.id),
        in_prison: s.ai.in_prison,
        prison_exit: p.prison_exit.map(str::to_string),
        video: w.video_for(player).map(|v| mv_proto::VideoReq {
            n: v.n,
            file: v.video.clone(),
            music: v.music.clone(),
        }),
        slots: slots_info(w, s),
        nodes: s.ai.nodes,
        quests: s.ai.quests.iter().map(|q| quest_info(w, q)).collect(),
        exp: s.ai.exp,
        // Панель доп. сведений — только у своего корабля.
        pilot: PilotInfo {
            skill_prices: Some(skill_prices(&v, s)),
            add_info: w
                .add_info(s.id)
                .into_iter()
                .map(|a| mv_proto::AddInfoLine {
                    icon: a.icon,
                    name: a.name,
                    text: a.text,
                    info: a.info,
                })
                .collect(),
            ..pilot_info(&v, s)
        },
        // Склад партии общий (`World::store_mates`): кнопка склада — по записям всей партии.
        storage_any: {
            let mates = w.store_mates(s.id);
            w.stored_items.iter().any(|x| mates.contains(&x.ship))
                || w.storage
                    .iter()
                    .any(|g| mates.contains(&g.ship) && g.count > 0)
        },
        messages: s
            .ai
            .messages
            .iter()
            .map(|m| MessageInfo {
                key: m.key.clone(),
                kind: m.kind,
                day: m.day,
                text: m.text.clone(),
                read: m.read,
                ships: m.ships,
                planets: m.planets,
                sound: m.sound,
                pic: m.pic.clone(),
                silent: m.silent,
                same: 0,
            })
            .collect(),
        rewards: s.ai.rewards.clone(),
        rewards_visible: s.ai.rewards_visible,
        programs: s.ai.programs,
        no_jump: s.ai.no_jump,
        radar_map: w.map_radar(s.id).unwrap_or(0.0) as f32,
        radar_dist: w.radar_reach(s) as f32,
        goto_gov: s.ai.goto_gov,
        game_end: game_end_info(w, Some(s)),
        afterburner: s.afterburner,
        forsage_slot: mv_world::shopdata::forsage_slot(w, s),
        pickups: s.ai.pickups.clone(),
        takeable: w.takeable_items(s.id),
        hook_radius: w.hook_circle(s).map(|r| r as f32),
        config_sel: s.ai.config_sel,
        configs_set: (0..10)
            .map(|k| {
                s.ai.configs
                    .get(k)
                    .is_some_and(|c| c.0.iter().chain(&c.1).any(|i| *i != 0))
            })
            .collect(),
        usability_reply: false,
        usable: w
            .players
            .get(&player)
            .map_or_else(Vec::new, |p| p.usable.clone()),
        achievements: mv_proto::AchView {
            got: s.ai.achievements.got.keys().cloned().collect(),
            progress: w.ach_party(s.id),
        },
        custom_target: w.players.get(&player).and_then(|p| {
            let hint = p.custom_hint.clone();
            match (&p.custom_target, hint) {
                (None, None) => None,
                (t, hint) => {
                    let on = t.is_some();
                    let t = t.clone().unwrap_or_default();
                    Some(mv_proto::CustomTargetView {
                        on,
                        radius: t.radius,
                        cursor_ok: t.cursor_ok,
                        cursor_no: t.cursor_no,
                        color: t.color,
                        last: t.last,
                        hint,
                    })
                }
            }
        }),
        health_fx: mv_world::health::view_bits(s) | if w.dom_look.contains(&s.id) { 8 } else { 0 },
        hold: mv_world::hold_order::hold_cells(&s.ai.hold, s),
        noted_space: Some(noted_space(s)),
        gear_locked: w.module_slots_locked(s.id, s.id),
    })
}

/// Конец игры для клиента: ходы боссов и итогов — 9 и 10 дни завершения
/// серий Келлера и Блазера, 12 — вид победы пиратов, 13 — день разгрома коалиции; с кораблём игрока `me` — его запись
/// «Рекордов»: победа в ней — «успех», а не вид экрана.
pub fn game_end_info(w: &World, me: Option<&Ship>) -> Option<mv_proto::GameEndInfo> {
    let g = w.ai.game_end.as_ref()?;
    let turn = |i: usize| w.ai.boss_turns.get(i).copied().unwrap_or(0);
    Some(mv_proto::GameEndInfo {
        score: me.map(|s| score_record(w, s, w.end_success(s.id), g.day)),
        reason: g.reason,
        day: g.day,
        custom_win: g.custom.as_ref().map(|c| c.win),
        custom_text: g
            .custom
            .as_ref()
            .map(|c| c.text.clone())
            .unwrap_or_default(),
        custom_pic: g.custom.as_ref().map(|c| c.pic.clone()).unwrap_or_default(),
        coalition_defeated: turn(13) != 0,
        pirate_win: turn(12) as i32,
        boss_series_done: turn(9) != 0 || turn(10) != 0,
    })
}

/// Запись «Рекордов» игрока на корабле `s`: победа и ход конца — из конца
/// игры; счётчики побед: прочие — всего без пиратов и доминаторов; аркада — особые победы в гипере и
/// в дырах; задания — история; планетарных боёв — побед в боях правительства.
fn score_record(w: &World, s: &Ship, win: bool, day: i32) -> mv_proto::ScoreRecord {
    let a = &s.ai;
    let wins = a.wins;
    mv_proto::ScoreRecord {
        win,
        difficulty: w.ai.difficulty,
        name: s.name.clone(),
        face: a.face,
        race: s.race,
        day,
        rank: a.rank,
        pirate_rank: a.pirate_rank,
        killed_other: (wins[0] - wins[1] - wins[2]).max(0),
        killed_pirates: wins[1],
        killed_dominators: wins[2],
        systems_freed: wins[3],
        killed_arcade: a.special_wins[0] + a.special_wins[1],
        rewards_count: a.rewards.len() as i32,
        rewards: a.rewards.clone(),
        exp: a.exp,
        skills: a.skills,
        galaxy_seed: w.ai.seed as u32,
        quests: a
            .old_quests
            .iter()
            .map(|q| mv_proto::ScoreQuest {
                success: q.success,
                kind: q.kind,
                number: q.number,
            })
            .collect(),
        robot_battles: a.robots.wins,
        outcomes: [
            w.boss_outcome(0),
            w.boss_outcome(1),
            w.boss_outcome(2),
            w.ai.boss_turns.get(12).copied().unwrap_or(0) as i32,
        ],
        robot_history: a
            .robots
            .recs
            .iter()
            .map(|r| mv_proto::ScoreRobot {
                map: r.map,
                stats: r.stats,
                result: r.result,
                mode: r.mode,
                day: r.day,
            })
            .collect(),
        disqualified: w.disqualified(),
    }
}

/// На экране станции и транклюкатора уровень берётся у них, хотя расходуется опыт игрока.
fn skill_prices(v: &View, s: &Ship) -> mv_proto::SkillPrices {
    let level = mv_world::ai::buy::skill(v, s, 3).clamp(0, 6) as usize;
    let factors = &v.w.rules.balance.factors;
    mv_proto::SkillPrices {
        next: std::array::from_fn(|i| v.w.skill_price(i, s.ai.skills[i].saturating_add(1))),
        trade: factors.trade[level],
        residual: factors.residual[level],
    }
}

/// Пилот корабля игрока: из мира как есть.
fn pilot_info(v: &View, s: &Ship) -> PilotInfo {
    PilotInfo {
        char_name: s.name.clone(),
        race: s.race,
        face: s.ai.face,
        rank: s.ai.rank,
        pirate_rank: s.ai.pirate_rank,
        skills: s.ai.skills.to_vec(),
        skills_now: (0..6)
            .map(|i| mv_world::ai::buy::skill(v, s, i) as u8)
            .collect(),
        free_exp: s.ai.free_exp,
        graph: s.graph.clone(),
        careers: s.ai.career.to_vec(),
        rank_add: v.w.rules.balance.rank.can_promote(s),
        add_info: Vec::new(),
        rank_need: v.w.rules.balance.rank.need_points(s),
        pirate: s.owner == 7,
        pirate_need: v.w.rules.balance.rank.pirate_need(s),
        type_key: s.ai.type_key.clone(),
        probe_bonus: v.w.ship_bonus(s, "bonZonds"),
        life: v.w.captain_life(s),
        skill_prices: None,
    }
}

/// Корабль станции на экране корабля игрока `me`: экран открыт и игрок у неё пристыкован. Как
/// экран сканера; у предметов — цена продажи станции по навыку игрока (корпус не продаётся), починки (платит игрок) и
/// место схемы станции.
fn station_ship_view(v: &View, me: &Ship) -> Option<mv_proto::ScanView> {
    let w = v.w;
    let id = w.station_screen(me.id)?;
    let s = w.ships.get(&id)?;
    let card = w.ship_card(me.id, id);
    let (hull, hull_max) = hull_of(s);
    let info = |it: &GearItem| {
        let mut i = item_info(v, Some(s), Some(me), it, true);
        // Зарядка и заправка станции — за деньги игрока.
        i.refill = refill_info(w, me.id, it);
        i.sell = (it.kind != HULL && w.sale_slot(it)).then(|| to_u32(w.sell_price(me, it)));
        (i.fits, i.fit_locked) = module_fits(w, me.id, id, it);
        i
    };
    Some(mv_proto::ScanView {
        ship: id,
        name: w.full_ship_name(id),
        graph: s.graph.clone(),
        identity: Some(mv_proto::ScanIdentity {
            kind: None,
            fixed_rank: scan_rank(s),
        }),
        pilot: PilotInfo {
            skill_prices: Some(skill_prices(v, s)),
            ..pilot_info(v, s)
        },
        hull,
        hull_max,
        speed: s.speed as f32,
        defense: card.as_ref().map_or(0, |c| c.defense),
        armor: card.and_then(|c| c.armor).unwrap_or(0),
        cargo: s
            .ai
            .cargo
            .iter()
            .map(|c| CargoInfo {
                count: c.count,
                cost: c.cost.max(0) as u32,
            })
            .collect(),
        free_space: free_space(s),
        mass: w.ship_mass(s) as i32,
        gear: s.gear.equipment.iter().map(info).collect(),
        artifacts: s.gear.artifacts.iter().map(info).collect(),
        slots: slots_info(w, s),
        rewards: s.ai.rewards.clone(),
        rewards_visible: s.ai.rewards_visible,
        amplified: Vec::new(),
        afterburner: burning(w, s),
        cargo_emblem: w.cargo_emblem(s),
    })
}

/// Огонёк форсажа: форсаж включён и двигатель годен.
fn burning(w: &World, s: &Ship) -> bool {
    s.afterburner
        && (s.gear.equipment.iter()).any(|i| {
            i.installed && i.kind == mv_world::speed::ENGINE && !i.broken && w.usable_by_tech(s, i)
        })
}

/// Прочность корпуса и его вес.
fn hull_of(s: &Ship) -> (i32, i32) {
    s.gear
        .equipment
        .iter()
        .find(|i| i.kind == HULL)
        .map_or((0, 0), |h| (h.hp, h.size))
}

/// Предмет для клиента. `owner` — свой корабль (у предмета магазина `None`: у него есть цена покупки); `market` —
/// корабль на планете с рынком: тогда у своего предмета есть цена продажи и, если нужна, цена починки. Карточка —
/// `mv_world::card`.
/// Необитаемая планета посадки: клетки, исследовано и суток до конца по видам, орбиты, открытые
/// находки (при работающем анализаторе — и закрытые), свои зонды на орбитах.
fn wild_view(v: &View, s: &Ship) -> Option<mv_proto::WildView> {
    use mv_world::planet_finds::probe_days;
    let w = v.w;
    let pid = w.wild_planet(s.id).ok()?;
    let p = w.planets.get(&pid)?;
    let analyzer = w.analyzer_active(s, false);
    let days = w.terrain_days(s.id, pid);
    Some(mv_proto::WildView {
        planet: pid,
        cells: [p.surface[0], p.surface[2], p.surface[4]],
        explored: w.explored(s.id, pid),
        days,
        orbits: p.orbits,
        finds: w
            .finds_for(s.id, pid)
            .into_iter()
            .map(|x| (&p.finds[x.index], x.open.is_some()))
            .filter(|(_, open)| *open || analyzer)
            .map(|(f, open)| mv_proto::FindView {
                col: f.col,
                row: f.row,
                open,
                item: {
                    let mut it = item_info(v, None, Some(s), &f.item, false);
                    // У товара на поверхности эмблема — по расе пилота игрока.
                    if f.item.kind <= 7 {
                        let races = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
                        let race = usize::try_from(s.race).ok().and_then(|r| races.get(r));
                        it.emblem = Some(format!("Bm.Race.Emblem.2{}", race.unwrap_or(&"None")));
                    }
                    it
                },
            })
            .collect(),
        probes: w
            .probes_over(s.id, pid)
            .into_iter()
            .filter_map(|(owner, _, z)| {
                let t = z.satellite.as_ref()?;
                let mine = owner == s.id;
                let master = w.ships.get(&owner)?;
                // Индивидуальный прогресс: чужой зонд считает клетки своего хозяина.
                let days = if mine || !w.private_survey {
                    days
                } else {
                    w.terrain_days(owner, pid)
                };
                Some(mv_proto::OrbitProbe {
                    orbit: t.place.clamp(0, 255) as u8,
                    item: item_info(v, Some(master), Some(s), z, false),
                    days: if z.broken {
                        0
                    } else {
                        probe_days(days, t.speed)
                    },
                    owner: if mine {
                        String::new()
                    } else {
                        (w.players.values())
                            .find(|p| p.ship == owner)
                            .map_or_else(|| master.name.clone(), |p| p.name.clone())
                    },
                    locked: !mine && w.private_probes,
                })
            })
            .collect(),
    })
}

/// Предметы корабля экрана `ship`, в которые игрок корабля `me` вживит микромодуль `it`; у прочих
/// предметов — пусто. И закрыты ли сейчас места схемы для него и для цистерны.
fn module_fits(w: &World, me: ShipId, ship: ShipId, it: &GearItem) -> (Vec<u32>, bool) {
    match it.kind {
        71 if !it.installed => (
            w.module_targets(me, ship, it),
            w.module_slots_locked(me, ship),
        ),
        72 => (Vec::new(), w.module_slots_locked(me, ship)),
        _ => Default::default(),
    }
}

/// `viewer` — игрок, который смотрит карточку: годность по технологии и умение чинить — его; `None` — ставит вызывающий ([`viewer_marks`]).
fn item_info(
    v: &View,
    owner: Option<&Ship>,
    viewer: Option<&Ship>,
    it: &GearItem,
    market: bool,
) -> ItemInfo {
    let w = v.w;
    let weapon = (WEAPON_FIRST..=WEAPON_LAST)
        .contains(&it.kind)
        .then(|| WeaponInfo {
            range: owner.map_or(f64::from(it.range), |s| w.weapon_range(s, it)) as f32,
            dmg_min: it.dmg_min,
            dmg_max: it.dmg_max,
            target: (it.target.0 == TARGET_SHIP).then_some(it.target.1),
            aim: (it.target.0 != 0).then_some(it.target),
            ammo: it.ammo,
            missile: w.missile_gun(it),
            secondary: it.installed && it.cell & 0x80 != 0,
            pierce: owner.is_some_and(|s| w.pierces_target(s, it)),
        });
    let own = owner.filter(|_| market);
    // Корпус корабля — его, и со снятым флагом «надет»; корпус склада и магазина — не
    // надет, хотя флаг у него бывает.
    let installed = if it.kind == HULL {
        owner.is_some_and(|s| mv_world::shipcmd::own_hull(&s.gear.equipment) == Some(it.id))
    } else {
        it.installed
    };
    // В полном ремонте корпус считают отдельно по потерянной прочности,
    // даже при состоянии 100 %.
    let repair = own.and_then(|_| {
        if it.kind == HULL && installed {
            let cost = hull_repair_price_with(&w.rules.balance.factors, it);
            (cost > 0).then(|| to_u32(cost))
        } else if ((TANK..=WEAPON_LAST).contains(&it.kind) || it.satellite.is_some())
            && needs_repair_with(&w.rules.balance.stores, it)
        {
            Some(to_u32(repair_price_with(&w.rules.balance.factors, it)))
        } else if ARTIFACTS.contains(&it.kind) && needs_repair_with(&w.rules.balance.stores, it) {
            // Слот «починка» — и у артефакта; в «полный ремонт» артефакты не входят.
            let cost = artifact_repair_price_with(&w.rules.balance.factors, it);
            (cost > 0).then(|| to_u32(cost))
        } else {
            None
        }
    });
    let card = mv_world::card::view_card(v, it);
    let (fits, fit_locked) =
        owner.map_or_else(Default::default, |s| module_fits(w, s.id, s.id, it));
    let mut info = ItemInfo {
        id: it.id,
        kind: it.kind,
        size: it.size,
        tech: it.tech,
        maker: it.owner,
        price: it.price.max(0) as u32,
        buy: owner
            .is_none()
            .then(|| to_u32(buy_price_with(&w.rules.balance.factors, it))),
        installed,
        broken: it.broken,
        condition: it.condition as f32,
        weapon,
        sell: own
            .filter(|_| {
                if it.kind == HULL && installed {
                    !it.no_drop && !w.script_item(it.id)
                } else {
                    w.sale_slot(it)
                }
            })
            .map(|s| to_u32(w.sell_price(s, it))),
        repair,
        // Сумма «полного ремонта»: знание техники корабля экрана (у станции — её), у орудия
        // «за узлы» — лицензия места.
        full_repair: repair.is_some()
            && (it.kind == HULL
                || own.is_some_and(|s| {
                    w.repair_known(s, it) && (w.repair_nodes(it) == 0 || w.repair_licensed(s.id))
                })),
        repair_nodes: w.repair_nodes(it),
        hull_type: card.hull_type,
        ship_type: card.ship_type,
        stats: card
            .stats
            .iter()
            .map(|x| ItemStat {
                label: x.label.to_string(),
                value: x.value as f32,
                level: x.level.map(|l| l as f32),
                tone: x.tone,
            })
            .collect(),
        fragility: card.fragility as f32,
        module_add: mv_world::card::module_adds(v, it),
        place: owner.and_then(|s| w.item_place(s, it)),
        probe: it.satellite.as_ref().map(|t| t.kind),
        refill: own.and_then(|s| refill_info(w, s.id, it)),
        usable: w.on_use_code(it).is_some()
            || it.treasure.is_some()
            || w.link_use_code(it.id).is_some(),
        script_use: w.link_use_code(it.id).is_some(),
        icon: w.item_view_icon(it),
        // «Своё имя» предмета — вместо имени блока,
        // как на странице склада (`storage_page`): капсула в космосе и в трюме звалась «Координатор».
        name: if !it.custom_name.is_empty()
            || (it.kind == mv_world::drone::ART_TRANCLUCATOR
                && w.drone_records.contains_key(&it.id))
            || (mv_world::storage_page::module_in_name(it.kind)
                && (it.special.is_some() || it.mm.is_some()))
            || (matches!(it.kind, 8 | 9) && !it.name.is_empty())
            || ((43..=49).contains(&it.kind) && !it.faction.is_empty())
        {
            // Пустое имя особого модуля — пустое название, а не обычное.
            Some(w.item_name(it)).filter(|n| !n.is_empty() || it.special.is_some())
        } else {
            w.item_look_name(it)
        },
        text: w.item_look_text_for(it, owner.map(|s| s.name.as_str())),
        mods: w.item_modules_text(it),
        fits,
        slots: (it.kind == HULL).then(|| {
            let c = w.hull_slots(it);
            SlotsInfo {
                tank: c.gear[0],
                engine: c.gear[1],
                radar: c.gear[2],
                scanner: c.gear[3],
                droid: c.gear[4],
                hook: c.gear[5],
                defense: c.gear[6],
                weapons: c.weapons,
                artifacts: c.artifacts,
                forsage: mv_world::shopdata::hull_has_forsage(w, it, 0),
            }
        }),
        series: (it.kind == HULL).then(|| w.hull_series_texts(it)).flatten(),
        mm_icon: w.module_set_icon(it),
        unfit: false,
        no_repair: false,
        cell: None,
        ship_add: owner.map(|s| ship_adds(v, s, it)).unwrap_or_default(),
        stack: mv_world::countables::is_stack(it.kind).then(|| it.stack_n().max(0) as u32),
        amp: w.amp_kinds(it),
        tank: matches!(it.kind, 43 | 72).then_some((it.fuel, u32::from(it.cap))),
        no_drop: it.drop_ban(),
        art_group: ARTIFACTS.contains(&it.kind).then(|| match w.art_group(it) {
            mv_world::custom_art::ArtGroup::Kind(k) => format!("#{k}"),
            mv_world::custom_art::ArtGroup::Block(name) => name,
        }),
        script: w.script_item(it.id),
        art_kind: ARTIFACTS.contains(&it.kind).then(|| w.art_effect_kind(it)),
        emblem: Some(w.item_emblem(it)),
        text_key: w.item_text_key(it),
        data: w.item_text_data(it),
        gun_add: (card.gun_add.into_iter())
            .map(|(l, t)| (l.to_string(), t))
            .collect(),
        fit_locked,
    };
    if let Some(s) = viewer {
        viewer_marks(w, s, it, &mut info);
    }
    info
}

/// Приписки «от корабля» `s` к строкам карточки его надетого предмета.
fn ship_adds(v: &View, s: &Ship, it: &GearItem) -> Vec<(String, String)> {
    (mv_world::card::ship_adds(v, s, it).into_iter())
        .map(|(l, t)| (l.to_string(), t))
        .collect()
}

/// Предмет для игрока корабля `me`: годен ли по технологии и умеет ли он его
/// чинить.
pub(crate) fn viewer_marks(w: &World, me: &Ship, it: &GearItem, info: &mut ItemInfo) {
    info.unfit = !w.usable_by_tech(me, it);
    info.no_repair = !w.repair_known(me, it);
}

/// Пополнение предмета `it` за деньги игрока корабля `payer` на его месте услуг: недостача,
/// цена единицы и всей недостачи; полный, не пополняемый или места нет — `None`.
fn refill_info(w: &World, payer: ShipId, it: &GearItem) -> Option<mv_proto::RefillInfo> {
    use mv_world::shipcmd::refill::{Refill, refill_of};
    let (what, lack) = refill_of(it).filter(|r| r.1 > 0)?;
    Some(mv_proto::RefillInfo {
        fuel: what == Refill::Fuel,
        lack,
        unit: w.refill_unit(payer, what)?,
        full: to_u32(w.refill_price(payer, what, lack)?),
    })
}

fn to_u32(x: i64) -> u32 {
    x.clamp(0, i64::from(u32::MAX)) as u32
}

/// Планета с рынком для клиента: товары, магазин, цены заправки и починки, экономика, отношение.
/// Новости галактики с текстом: в порядке списка.
pub(crate) fn news_info(w: &World) -> Vec<NewsInfo> {
    let g = &w.ai;
    (0..g.news.len())
        .filter_map(|i| {
            let text = g.news_texts.get(i).filter(|t| !t.is_empty())?;
            Some(NewsInfo {
                id: g.news_ids.get(i).copied().unwrap_or(0),
                day: g.news_days.get(i).copied().unwrap_or(0),
                text: text.clone(),
            })
        })
        .collect()
}

/// Другие корабли в ангаре планеты: корабли звезды на этой планете по порядку списка звезды
/// (кроме корабля игрока `me`), затем гарнизон планеты; не больше 8.
fn hangar(v: &View, planet: u32, me: ShipId) -> Vec<HangarShip> {
    let w = v.w;
    w.hangar_ships(me, planet)
        .map(|s| HangarShip {
            id: s.id,
            graph: s.graph.clone(),
            dominator: s.look.dominator,
            card: w.ship_card_of(me, s).map(card_proto),
            prison: s.ai.jailed(),
            scan: s.hangar_scan_allowed(),
            drone: s.ai.drone.as_ref().is_some_and(|d| d.master == me),
        })
        .collect()
}

fn planet_desk(v: &View, d: &Desk, me: ShipId) -> PlanetDesk {
    // Пристыкован к станции — её постоянный магазин, иначе магазин планеты.
    let bridge = v.w.bridge_shop(me);
    let station = bridge.is_some() || v.w.ships.get(&me).and_then(|s| s.docked) == Some(d.planet);
    let list = if let Some(st) = bridge {
        Some(&st.shop)
    } else if station {
        v.w.ships.get(&d.planet).map(|s| &s.shop)
    } else {
        v.w.planets.get(&d.planet).map(|p| &p.shop)
    };
    let shop = list
        .map(|l| {
            (l.iter())
                .map(|it| item_info(v, None, v.w.ships.get(&me), it, false))
                .collect()
        })
        .unwrap_or_default();
    PlanetDesk {
        planet: d.planet,
        debt_no_access: station && v.w.debt_no_access(me),
        goods: d
            .goods
            .iter()
            .map(|q| GoodsInfo {
                count: q.count,
                buy: to_u32(q.buy),
                sell: to_u32(q.sell),
                legal: q.legal,
                stock: q.stock,
                min: q.min,
                max: q.max,
            })
            .collect(),
        shop,
        refuel: d.refuel.map(to_u32),
        repair_hull: d.repair_hull.map(to_u32),
        economy: d.economy,
        government: d.government,
        relation: d.relation,
        population: if station {
            0
        } else {
            v.w.planets.get(&d.planet).map_or(0, |p| p.econ.population)
        },
        news: news_info(v.w),
        hangar: hangar(v, d.planet, me),
        emblem: if station {
            None
        } else {
            planet_emblem(v.w, d.planet)
        },
        hangar_me: card_view(v.w, me, me).map(|mut c| {
            c.relation = c.relation.or(Some(4));
            c
        }),
        prices_noted: v.w.prices_noted(
            me,
            if station {
                mv_world::model::OBJ_SHIP_BIT | d.planet
            } else {
                d.planet
            },
        ),
    }
}

/// Эмблема окна «о планете» — `<имя>` ключа `Race.Emblem.2<имя>`: своя фракция планеты или звезды —
/// нет; звезда под доминаторами — серия (`Blazer`, `Keller`, `Terron`); главная пиратская —
/// `PirateClan`; пиратская — `PirateClan<раса жителей>`; иначе раса владельца, без владельца — `None`.
/// Правило — у мира ([`World::planet_emblem`]): то же и в выдаче поиска инфоцентра.
fn planet_emblem(w: &World, pid: mv_world::PlanetId) -> Option<String> {
    w.planet_emblem(pid)
}

/// «Стоящая» плёнка звезды: положения в начале дня без движения.
pub fn still_film(w: &World, star: StarId) -> Film {
    let s = &w.stars[&star];
    Film {
        star,
        day: w.day,
        planets: s
            .planets
            .iter()
            .filter_map(|p| w.planets.get(p))
            .map(|p| PlanetTrack {
                id: p.id,
                r: p.orbit_r as f32,
                angle0: p.orbit_angle as f32,
                speed: 0.0,
            })
            .collect(),
        ships: w
            .ships_in_star(star)
            .filter(|x| x.in_space())
            .map(still_track)
            .collect(),
        events: vec![],
        asteroids: s
            .asteroids
            .iter()
            .map(|a| {
                let (x, y) = a.pos();
                AsteroidTrack {
                    id: a.id,
                    keys: vec![PointKey {
                        frame: 0,
                        x: x as f32,
                        y: y as f32,
                    }],
                }
            })
            .collect(),
        items: vec![],
        fx: vec![],
        swarm: vec![],
        camera: vec![],
        // Снаряды стоят в своих точках весь день.
        missiles: s
            .missiles
            .iter()
            .map(|m| {
                let key = |frame| Key {
                    frame,
                    x: m.x,
                    y: m.y,
                    angle: m.heading,
                };
                MissileTrack {
                    keys: vec![key(0), key(FRAMES - 1)],
                    ..w.missile_track(m)
                }
            })
            .collect(),
    }
}

fn hull_bar<T>((form, element, _): &(String, String, T)) -> bool {
    form == "StarMap" && element == "HPbar_s"
}

/// SRU заполняет общую полосу у миникарты по корпусу одного игрока.
/// Пересчитываем только известную шкалу в 141 точку, до наложения личных правок мода.
/// Нулевой сдвиг или размер скрипт снимает из списка.
fn personal_hull_bar(w: &World, player: PlayerId, ui: &mut mv_proto::UiOverrides) {
    const HEIGHT: i32 = 141;
    let offset = ui.pos.iter().find(|v| hull_bar(v)).map_or([0; 3], |v| v.2);
    let size = ui.size.iter().find(|v| hull_bar(v)).map_or([0; 2], |v| v.2);
    let [0, y, 0] = offset else { return };
    if !(0..=HEIGHT).contains(&y) || size != [0, HEIGHT - y] {
        return;
    }
    let Some(ship) = w.players.get(&player).and_then(|p| w.ships.get(&p.ship)) else {
        return;
    };
    let (hp, max) = hull_of(ship);
    if max <= 0 {
        return;
    }
    let fill =
        (f64::from(hp.clamp(0, max)) * f64::from(HEIGHT) / f64::from(max)).round_ties_even() as i32;
    if fill == size[1] {
        return;
    }
    ui.pos.retain(|v| !hull_bar(v));
    ui.size.retain(|v| !hull_bar(v));
    if fill < HEIGHT {
        ui.pos
            .push(("StarMap".into(), "HPbar_s".into(), [0, HEIGHT - fill, 0]));
    }
    if fill > 0 {
        ui.size
            .push(("StarMap".into(), "HPbar_s".into(), [0, fill]));
    }
}

/// Общие правки без личной надстройки можно сверить до копирования строк.
pub(crate) fn ui_unchanged(w: &World, player: PlayerId, sent: &mv_proto::UiOverrides) -> bool {
    w.ui_pending(player).is_none()
        && !w.ai.player_ui.contains_key(&player)
        && sent.state == w.ai.interface_state
        && sent.pos == w.ai.interface_pos
        && sent.text == w.ai.interface_text
        && sent.image == w.ai.interface_image
        && sent.size == w.ai.interface_size
        // Корпус гостя мог измениться без единой общей правки.
        && !sent.size.iter().any(hull_bar)
        && !sent.pos.iter().any(hull_bar)
}

/// Вход и последующие сообщения игроку используют один список изменений окон.
pub(crate) fn ui_overrides(w: &World, player: PlayerId) -> mv_proto::UiOverrides {
    // Единица ждёт окно — вид окон на момент вопроса (`World::ui_pending`).
    if let Some(p) = w.ui_pending(player) {
        let mut ui = mv_proto::UiOverrides {
            state: p.state.clone(),
            pos: p.pos.clone(),
            text: p.text.clone(),
            image: p.image.clone(),
            size: p.size.clone(),
        };
        personal_hull_bar(w, player, &mut ui);
        if let Some(local) = p.player_ui.get(&player) {
            local.state.apply(&mut ui.state, false);
            local.pos.apply(&mut ui.pos, true);
            local.text.apply(&mut ui.text, false);
            local.image.apply(&mut ui.image, false);
            local.size.apply(&mut ui.size, true);
        }
        return ui;
    }
    let mut ui = mv_proto::UiOverrides {
        state: w.ai.interface_state.clone(),
        pos: w.ai.interface_pos.clone(),
        text: w.ai.interface_text.clone(),
        image: w.ai.interface_image.clone(),
        size: w.ai.interface_size.clone(),
    };
    personal_hull_bar(w, player, &mut ui);
    if let Some(local) = w.ai.player_ui.get(&player) {
        local.state.apply(&mut ui.state, false);
        local.pos.apply(&mut ui.pos, true);
        local.text.apply(&mut ui.text, false);
        local.image.apply(&mut ui.image, false);
        local.size.apply(&mut ui.size, true);
    }
    ui
}

pub fn snapshot(
    w: &World,
    player: PlayerId,
    online: &dyn Fn(PlayerId) -> bool,
) -> Option<Snapshot> {
    let me = me_view(w, player)?;
    let me_star = me.star;
    let mut star = star_view(w, me.star, [], &BTreeMap::new());
    add_cards(&mut star, w, me.ship);
    let pl = w.players.get(&player)?;
    let ship = w.ships.get(&pl.ship)?;
    Some(Snapshot {
        resume_station: pl.station.as_ref().is_some_and(|t| {
            t.exit.is_none()
                && !t.is_bridge()
                && t.planet.is_none()
                && ship.docked == Some(t.station)
        }),
        resume_gov: pl
            .talk
            .as_ref()
            .is_some_and(|t| ship.planet == Some(t.planet)),
        day: w.day,
        stars: stars_info(w, Some(me.ship)),
        // Кто в бою и квесте, скажет «ждут» сразу за входом.
        players: players_info(w, online, &[], &[]),
        star,
        film: still_film(w, me.star),
        me,
        space_images: space_images(w, pl.ship),
        gates: gates_info(w, me_star),
        constellations: constellations_info(w, Some(pl.ship)),
        history: Vec::new(),
        ui: ui_overrides(w, player),
    })
}

/// Созвездия с контурами для карты: во входе и в итоге суток, если изменились; `visible` —
/// открыто на карте корабля `me`.
pub fn constellations_info(w: &World, me: Option<ShipId>) -> Vec<mv_proto::ConstellationInfo> {
    w.ai.constellations
        .iter()
        .map(|c| mv_proto::ConstellationInfo {
            id: c.id,
            visible: w.constellation_open_for(me, c),
            edges: c.edges.clone(),
            links: c.links.clone(),
            polygons: c.polygons.clone(),
        })
        .collect()
}

/// Код отказа мира для протокола (версия 12).
pub fn reject_code(r: &Reject) -> RejectCode {
    match r {
        Reject::NoPlayer => RejectCode::NoPlayer,
        Reject::Landed => RejectCode::Landed,
        Reject::NotLanded => RejectCode::NotLanded,
        Reject::InHyper => RejectCode::InHyper,
        Reject::NoPlanet | Reject::PlanetClosed => RejectCode::NoPlanet,
        Reject::NoStar => RejectCode::NoStar,
        Reject::OutOfRange => RejectCode::OutOfRange,
        Reject::NoFuel => RejectCode::NoFuel,
        Reject::Jumping => RejectCode::Jumping,
        Reject::Dead => RejectCode::Dead,
        Reject::NotDead => RejectCode::NotDead,
        // Капсулу ещё везут: для клиента — «погиб», экран гибели держится.
        Reject::WaitCapsule => RejectCode::Dead,
        Reject::NoTarget => RejectCode::NoTarget,
        Reject::TargetAway => RejectCode::TargetAway,
        Reject::OwnShip => RejectCode::OwnShip,
        Reject::NoMarket => RejectCode::NoMarket,
        Reject::NoMoney => RejectCode::NoMoney,
        Reject::NoSpace => RejectCode::NoSpace,
        Reject::NoGoods => RejectCode::NoGoods,
        Reject::NoItem => RejectCode::NoItem,
        Reject::Hull => RejectCode::Hull,
        Reject::NotNeeded => RejectCode::NotNeeded,
        Reject::NotRepairable => RejectCode::NotRepairable,
        Reject::Broken => RejectCode::Broken,
        Reject::NoSlot => RejectCode::NoSlot,
        Reject::Overloaded => RejectCode::Overloaded,
        Reject::NoDrop => RejectCode::NoDrop,
        Reject::LastEngine => RejectCode::LastEngine,
        Reject::LastTank => RejectCode::LastTank,
        Reject::BadRelation => RejectCode::BadRelation,
        Reject::TooAdvanced => RejectCode::TooAdvanced,
        Reject::NoNodes => RejectCode::NoNodes,
        Reject::NoLicense => RejectCode::NoLicense,
        Reject::NoQuest => RejectCode::NoQuest,
        Reject::SkillMax => RejectCode::SkillMax,
        Reject::NoExp => RejectCode::NoExp,
        Reject::KeepMessage => RejectCode::KeepMessage,
        Reject::NotDocked => RejectCode::NotDocked,
        Reject::NotStation => RejectCode::NotStation,
        Reject::NoHole => RejectCode::NoHole,
        Reject::HoleClosed => RejectCode::HoleClosed,
        Reject::NoJump => RejectCode::NoJump,
        Reject::NoBridge => RejectCode::NoBridge,
        Reject::Speed0 => RejectCode::Speed0,
        Reject::RuinInHyperSpace => RejectCode::RuinInHyperSpace,
        Reject::EmptyRecord => RejectCode::EmptyRecord,
        Reject::ScanImpossible => RejectCode::ScanImpossible,
        Reject::ScanOutRange => RejectCode::ScanOutRange,
        Reject::ScanPowerLow => RejectCode::ScanPowerLow,
        Reject::ScanRefused => RejectCode::ScanRefused,
        Reject::CheatMiss => RejectCode::CheatMiss,
        Reject::OfferChanged | Reject::DealChanged => RejectCode::OfferChanged,
        Reject::LandingCancelScript => RejectCode::LandingCancelScript,
        Reject::LandingCancelPirate => RejectCode::LandingCancelPirate,
        Reject::LandingCancelWar => RejectCode::LandingCancelWar,
        Reject::NoTalk => RejectCode::NoTalk,
        Reject::QuestBusy => RejectCode::QuestBusy,
        Reject::NoVideo => RejectCode::NoVideo,
        Reject::PrisonLock | Reject::InPrison => RejectCode::PrisonLock,
        Reject::NoAnswer | Reject::QuestNotMember => RejectCode::NoAnswer,
        Reject::HailFirst => RejectCode::HailFirst,
        Reject::TalkStation => RejectCode::TalkStation,
        Reject::TalkBusy => RejectCode::TalkBusy,
        Reject::TalkImpossible => RejectCode::TalkImpossible,
        Reject::TargetForbidden => RejectCode::TargetForbidden,
        Reject::OnlyInSpace => RejectCode::OnlyInSpace,
        Reject::NoHangarPlace => RejectCode::NoHangarPlace,
        Reject::NoUse => RejectCode::NoUse,
        Reject::RuinItem(_) => RejectCode::RuinItem,
        Reject::TransmitterLow(_) => RejectCode::TransmitterLow,
        Reject::NeedNodes(_) => RejectCode::NoNodes,
        Reject::AskNodes(..) => RejectCode::AskNodes,
        Reject::AskAllNodes(_) => RejectCode::AskAllNodes,
        Reject::AllNeedNodes(_) => RejectCode::AllNeedNodes,
        Reject::NoScriptAsk | Reject::ScriptWait => RejectCode::NoScriptAsk,
        Reject::OrderLock => RejectCode::OrderLock,
    }
}

/// Экран текстового квеста для клиента: `None` — квест не идёт.
pub fn quest_screen(w: &World) -> Option<mv_proto::QuestScreen> {
    use mv_world::planet_quest::TqOutcome;
    let run = w.tq_view()?;
    let sc = &run.screen;
    Some(mv_proto::QuestScreen {
        owner: run.owner,
        number: run.number,
        name: run.name.clone(),
        text: sc.text.clone(),
        image: sc.image.clone(),
        params: sc.params.clone(),
        answers: sc
            .answers
            .iter()
            .map(|a| mv_proto::QuestAnswer {
                id: a.id,
                text: a.text.clone(),
                gray: a.gray,
                voters: run
                    .votes
                    .iter()
                    .filter(|(_, v)| **v == a.id && !a.gray)
                    .map(|(p, _)| *p)
                    .collect(),
            })
            .collect(),
        outcome: sc.outcome.map(|o| match o {
            TqOutcome::Win => 0,
            TqOutcome::Fail => 1,
            TqOutcome::Death => 2,
        }),
        closed: false,
        voters: Vec::new(),
        music: sc.music.clone(),
        sounds: sc.sounds.clone(),
        cue: sc.cue,
        run: sc.run,
        page: sc.page,
    })
}

pub fn film_star(
    start: Option<(StarId, bool)>,
    star: StarId,
    in_hyper: bool,
    dead: bool,
    ship: ShipId,
    films: &BTreeMap<StarId, Film>,
) -> StarId {
    match start {
        Some((s0, false))
            if (in_hyper || dead)
                && s0 != star
                && films
                    .get(&s0)
                    .is_some_and(|f| f.ships.iter().any(|t| t.id == ship)) =>
        {
            s0
        }
        _ => star,
    }
}
