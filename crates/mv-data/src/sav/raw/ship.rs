//! Корабли: общая часть и части по метке, все поля по порядку файла.

use super::{Field, Io, L8, L16, L32, L32u, News, OptStr, RawItem, SatelliteNoKind, record};
use crate::sav::Result;

/// Корабль в списке: `u8` метка и запись по метке.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawShip {
    pub label: u8,
    pub body: ShipBody,
}

impl Field for RawShip {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.label.io(io)?;
        if !matches!(self.label, 0..=13 | 255) {
            return Err(io.fail(format!("метка корабля {}", self.label)));
        }
        self.body.io_class(io, self.label)
    }
}

/// Запись корабля: общая часть и части класса.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShipBody {
    pub common: ShipCommon,
    pub tail: ShipTail,
}

/// Части корабля по классу (метке; у записи без метки — 5 для дрона, 6 для служебной станции).
#[derive(Clone, Debug, PartialEq)]
pub enum ShipTail {
    /// 0.
    Dominator(DominatorTail),
    /// 1.
    Ranger(Ordinary, RangerPart),
    /// 2 и 4: вид транспорта / военного.
    Transport(Ordinary, u8),
    /// 3.
    Pirate(Ordinary, PirateTail),
    /// 5.
    Trancluc(TranclucTail),
    /// 6–13.
    Station(Box<StationTail>),
    /// 255.
    Player(Ordinary, RangerPart, Box<PlayerPart>),
}

impl Default for ShipTail {
    fn default() -> Self {
        ShipTail::Dominator(DominatorTail::default())
    }
}

impl ShipTail {
    fn for_class(class: u8) -> Option<ShipTail> {
        Some(match class {
            0 => ShipTail::Dominator(DominatorTail::default()),
            1 => ShipTail::Ranger(Ordinary::default(), RangerPart::default()),
            2 | 4 => ShipTail::Transport(Ordinary::default(), 0),
            3 => ShipTail::Pirate(Ordinary::default(), PirateTail::default()),
            5 => ShipTail::Trancluc(TranclucTail::default()),
            6..=13 => ShipTail::Station(Box::default()),
            255 => ShipTail::Player(Ordinary::default(), RangerPart::default(), Box::default()),
            _ => return None,
        })
    }

    fn fits(&self, class: u8) -> bool {
        matches!(
            (self, class),
            (ShipTail::Dominator(_), 0)
                | (ShipTail::Ranger(..), 1)
                | (ShipTail::Transport(..), 2 | 4)
                | (ShipTail::Pirate(..), 3)
                | (ShipTail::Trancluc(_), 5)
                | (ShipTail::Station(_), 6..=13)
                | (ShipTail::Player(..), 255)
        )
    }
}

impl ShipBody {
    pub fn io_class<I: Io>(&mut self, io: &mut I, class: u8) -> Result<()> {
        self.common.io(io)?;
        if io.reading() {
            self.tail = ShipTail::for_class(class)
                .ok_or_else(|| io.fail(format!("класс корабля {class}")))?;
        } else if !self.tail.fits(class) {
            return Err(io.fail(format!(
                "корабль {}: класс {class} и части записи расходятся",
                self.common.id
            )));
        }
        match &mut self.tail {
            ShipTail::Dominator(d) => d.io(io),
            ShipTail::Ranger(o, r) => {
                o.io(io)?;
                r.io(io)
            }
            ShipTail::Transport(o, k) => {
                o.io(io)?;
                k.io(io)
            }
            ShipTail::Pirate(o, p) => {
                o.io(io)?;
                p.io(io)
            }
            ShipTail::Trancluc(t) => t.io(io),
            ShipTail::Station(s) => s.io(io),
            ShipTail::Player(o, r, p) => {
                o.io(io)?;
                r.io(io)?;
                p.io(io)
            }
        }
    }
}

/// Корабль-транклюкатор без метки.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drone(pub ShipBody);

impl Field for Drone {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.0.io_class(io, 5)
    }
}

/// Служебная станция игрока без метки.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServiceStation(pub ShipBody);

impl Field for ServiceStation {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.0.io_class(io, 6)
    }
}

record! {
    /// Ячейка трюма: количество, сумма стоимости, куплено, сумма покупки.
    pub struct CargoSlot {
        count: u32,
        value: i32,
        bought: u32,
        bought_sum: u32,
    }
}

record! {
    /// Своя справка корабля: тип, описание, три числа, три строки.
    pub struct ShipInfo {
        kind: String,
        desc: String,
        data: [i32; 3],
        texts: [String; 3],
    }
}

record! {
    /// Приказ: вид, состояние, объект, точка.
    pub struct Order {
        kind: u8,
        state: u32,
        obj: u32,
        x: f32,
        y: f32,
    }
}

/// Общая часть корабля, поля по порядку.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShipCommon {
    pub id: u32,
    pub name: String,
    pub type_key: String,
    pub kind: u8,
    pub owner: u8,
    pub x: f32,
    pub y: f32,
    pub from_star: u32,
    pub planet: u32,
    pub docked_to: u32,
    pub home_planet: u32,
    pub cargo: [CargoSlot; 8],
    pub money: u32,
    pub seed: u32,
    pub rng: u32,
    pub birth_day: u32,
    pub face: i32,
    pub pilot_race: u8,
    pub equipment: L16<RawItem>,
    pub artifacts: L16<RawItem>,
    pub drop: L16<RawItem>,
    pub bonuses: L16<(u8, i32)>,
    pub effects: L16<(u8, f32, u32)>,
    pub infos: L32<ShipInfo>,
    pub pickups: L16<u32>,
    pub dropped: L16<u32>,
    pub enemy: u32,
    pub truce: u32,
    pub partner: u32,
    /// Дней напарничества — только при напарнике.
    pub partner_days: u32,
    pub afterburner: bool,
    pub course: f32,
    pub order: Order,
    pub order_absolute: bool,
    pub kidnapped: bool,
    pub days_docked: i32,
    pub script_absolute: u8,
    pub dom_graph: bool,
    pub graph: String,
    pub alpha: u8,
    pub hyper: bool,
    pub collision_radius: f32,
    pub relations: L16<u8>,
    pub rewards: L8<u8>,
    pub to_destroy: bool,
    pub skills: [u8; 6],
    pub nodes: u16,
    pub exp: u32,
    pub free_exp: u32,
    pub no_player_days: u16,
    pub money_copy: u32,
    pub group_step: u16,
    /// Болезни и стимуляторы: прогресс, день начала, день конца, применений.
    pub health: [(f32, i32, i32, i32); 24],
    pub last_day: i32,
    pub unk_54: i32,
    pub chameleon: bool,
    pub chameleon_series: u8,
    pub chameleon_kind: u8,
    pub chameleon_shown: i32,
    pub chameleon_series_state: [(bool, i32); 3],
    pub radiation: (f32, i32, i32, i32),
    pub tech_knowledge: u8,
    /// Баланс потерь, торговый опыт, доход с контрабанды, видимых наград.
    pub trade: [i32; 4],
    /// Без дропа, ограничение цели, без разговора, без скана, хамелеон скрипта, договор о дани.
    pub flags: [u8; 6],
    pub scratches: u16,
    pub swarm_runs: i32,
    pub swarm_source: u32,
    /// Графика перехватчиков — только при заходах > 0.
    pub swarm_graph: String,
    pub standing: u8,
    pub smooth_speed: i32,
    pub enemy_speed: i32,
    pub smooth_eff: f32,
    pub wealth: i32,
    pub money_share: f32,
    pub free_share: f32,
    pub price_sens: f32,
}

impl Field for ShipCommon {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.id.io(io)?;
        self.name.io(io)?;
        self.type_key.io(io)?;
        self.kind.io(io)?;
        self.owner.io(io)?;
        self.x.io(io)?;
        self.y.io(io)?;
        self.from_star.io(io)?;
        self.planet.io(io)?;
        self.docked_to.io(io)?;
        self.home_planet.io(io)?;
        self.cargo.io(io)?;
        self.money.io(io)?;
        self.seed.io(io)?;
        self.rng.io(io)?;
        self.birth_day.io(io)?;
        self.face.io(io)?;
        self.pilot_race.io(io)?;
        self.equipment.io(io)?;
        self.artifacts.io(io)?;
        self.drop.io(io)?;
        self.bonuses.io(io)?;
        self.effects.io(io)?;
        self.infos.io(io)?;
        self.pickups.io(io)?;
        self.dropped.io(io)?;
        self.enemy.io(io)?;
        self.truce.io(io)?;
        self.partner.io(io)?;
        if self.partner != 0 {
            self.partner_days.io(io)?;
        } else if io.reading() {
            self.partner_days = 0;
        }
        self.afterburner.io(io)?;
        self.course.io(io)?;
        self.order.io(io)?;
        self.order_absolute.io(io)?;
        self.kidnapped.io(io)?;
        self.days_docked.io(io)?;
        self.script_absolute.io(io)?;
        self.dom_graph.io(io)?;
        self.graph.io(io)?;
        self.alpha.io(io)?;
        self.hyper.io(io)?;
        self.collision_radius.io(io)?;
        self.relations.io(io)?;
        self.rewards.io(io)?;
        self.to_destroy.io(io)?;
        self.skills.io(io)?;
        self.nodes.io(io)?;
        self.exp.io(io)?;
        self.free_exp.io(io)?;
        self.no_player_days.io(io)?;
        self.money_copy.io(io)?;
        self.group_step.io(io)?;
        self.health.io(io)?;
        self.last_day.io(io)?;
        self.unk_54.io(io)?;
        self.chameleon.io(io)?;
        self.chameleon_series.io(io)?;
        self.chameleon_kind.io(io)?;
        self.chameleon_shown.io(io)?;
        self.chameleon_series_state.io(io)?;
        self.radiation.io(io)?;
        self.tech_knowledge.io(io)?;
        self.trade.io(io)?;
        self.flags.io(io)?;
        self.scratches.io(io)?;
        self.swarm_runs.io(io)?;
        self.swarm_source.io(io)?;
        if self.swarm_runs > 0 {
            self.swarm_graph.io(io)?;
        } else if io.reading() {
            self.swarm_graph.clear();
        }
        self.standing.io(io)?;
        self.smooth_speed.io(io)?;
        self.enemy_speed.io(io)?;
        self.smooth_eff.io(io)?;
        self.wealth.io(io)?;
        self.money_share.io(io)?;
        self.free_share.io(io)?;
        self.price_sens.io(io)
    }
}

record! {
    /// Доминатор: вид, серия, день и номер программы.
    pub struct DominatorTail {
        kind: u8,
        series: u8,
        program_day: i32,
        program: u8,
    }
}

record! {
    /// «Обычный» корабль.
    pub struct Ordinary {
        wins: [i32; 7],
        system_wins: [u16; 4],
        ceremony_planet: u32,
        ceremony_stake: i32,
        rank: u8,
        rank_points: u16,
        pirate_rank: u8,
        pirate_points: u32,
        last_planet: u32,
        /// День последнего требования к игроку.
        tribute_day: i32,
    }
}

record! {
    /// Задание рейнджера.
    pub struct RangerQuest {
        kind: u8,
        number: u16,
        deadline: i32,
        reward: i32,
        planet: u32,
        target: u32,
        done: bool,
        text: String,
        text2: String,
        text3: String,
    }
}

record! {
    /// Рейнджер.
    pub struct RangerPart {
        career: [u8; 3],
        advance: [u8; 3],
        preference: u8,
        aggression: u8,
        quests: L16<RangerQuest>,
        activity: [u8; 3],
        prison: u32,
        last_station: u32,
        base_nodes: i32,
        programs: [i32; 12],
        unrated: bool,
    }
}

record! {
    /// Пират: тюрьма, вид, давление.
    pub struct PirateTail {
        prison: u32,
        kind: u8,
        pressure: f32,
    }
}

record! {
    /// Транклюкатор.
    pub struct TranclucTail {
        master: u32,
        follow: bool,
        seek: bool,
        arrange: bool,
        art_size: i32,
        art_name: OptStr,
        collect: [bool; 7],
        land: [bool; 2],
        store: bool,
    }
}

record! {
    /// Ячейка рынка станции.
    pub struct StationMarket {
        count: i32,
        price_state: f32,
        buy: i32,
        sale: i32,
    }
}

record! {
    /// Станция.
    pub struct StationTail {
        shop: L16<RawItem>,
        market: [StationMarket; 8],
        age: i32,
        fly_star: u32,
        fly_day: i32,
        probe: SatelliteNoKind,
        sponsored: bool,
        special: bool,
        no_landing: bool,
        shop_mode: u8,
    }
}

record! {
    /// Предмет на складе игрока: вид места, место, ячейка, предмет.
    pub struct StorageItem {
        place_kind: u8,
        place: u32,
        cell: i32,
        item: RawItem,
    }
}

record! {
    /// Банк игрока.
    pub struct Bank {
        debt: i32,
        debt_day: i32,
        overdue: i32,
        deposit: i32,
        deposit_day: i32,
        deposit_days: i32,
        rate: f32,
    }
}

/// Игрок, после частей 9.2–9.4.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerPart {
    pub in_prison: bool,
    pub talk_closed: bool,
    pub scan_closed: bool,
    pub wins: [i32; 2],
    pub dom_wins: [i32; 8],
    pub chameleon_logic: [u8; 3],
    pub storage: L32<StorageItem>,
    pub bank: Bank,
    pub policies: [i32; 4],
    pub route_star: u32,
    pub service_days: [i32; 12],
    pub sources: [String; 24],
    pub immunity: u8,
    pub prog_rewards: [i32; 12],
    pub prog_day: i32,
    pub dom_mass: i32,
    pub satellites: L32<SatelliteNoKind>,
    pub robots: L32<[i32; 10]>,
    pub robot_wins: i32,
    pub robot_day: i32,
    pub robot_reject: u8,
    pub ill_count: u16,
    pub stim_count: u16,
    pub prison_stays: u16,
    pub cells: i32,
    pub nation_changes: u16,
    pub side_changes: u16,
    pub config_selected: u8,
    pub configs: L8<(L16<u32>, L16<u32>)>,
    pub pirate_partners: L8<u32>,
    pub flags: L8<u8>,
    pub journal: L32u<(i32, String)>,
    pub news: L16<News>,
    pub pending_dialog: u8,
    pub no_jump: u8,
    pub true_clan: u8,
    pub ach_a: [u32; 4],
    pub ach_b: u8,
    pub ach_c: [u32; 6],
    pub exp_src: [i32; 4],
    pub station_mode: u8,
    pub service_station: ServiceStation,
    /// Место станции — только при режиме > 0.
    pub station_place: (u32, u32),
    pub station_text: String,
    pub achievements: L32<String>,
}

impl Field for PlayerPart {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.in_prison.io(io)?;
        self.talk_closed.io(io)?;
        self.scan_closed.io(io)?;
        self.wins.io(io)?;
        self.dom_wins.io(io)?;
        self.chameleon_logic.io(io)?;
        self.storage.io(io)?;
        self.bank.io(io)?;
        self.policies.io(io)?;
        self.route_star.io(io)?;
        self.service_days.io(io)?;
        self.sources.io(io)?;
        self.immunity.io(io)?;
        self.prog_rewards.io(io)?;
        self.prog_day.io(io)?;
        self.dom_mass.io(io)?;
        self.satellites.io(io)?;
        self.robots.io(io)?;
        self.robot_wins.io(io)?;
        self.robot_day.io(io)?;
        self.robot_reject.io(io)?;
        self.ill_count.io(io)?;
        self.stim_count.io(io)?;
        self.prison_stays.io(io)?;
        self.cells.io(io)?;
        self.nation_changes.io(io)?;
        self.side_changes.io(io)?;
        self.config_selected.io(io)?;
        self.configs.io(io)?;
        self.pirate_partners.io(io)?;
        self.flags.io(io)?;
        self.journal.io(io)?;
        self.news.io(io)?;
        self.pending_dialog.io(io)?;
        self.no_jump.io(io)?;
        self.true_clan.io(io)?;
        self.ach_a.io(io)?;
        self.ach_b.io(io)?;
        self.ach_c.io(io)?;
        self.exp_src.io(io)?;
        self.station_mode.io(io)?;
        self.service_station.io(io)?;
        if self.station_mode > 0 {
            self.station_place.io(io)?;
        } else if io.reading() {
            self.station_place = (0, 0);
        }
        self.station_text.io(io)?;
        self.achievements.io(io)
    }
}
