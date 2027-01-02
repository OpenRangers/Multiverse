//! Правила мира из CFG/MVRules.txt. Здесь нет файловых операций.
//! Один обход задаёт типы, допустимые значения и образец для моддера.
use crate::econ::{self, GOODS};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt::{Display, Write},
    str::FromStr,
};

/// Значения ползунков игрока по умолчанию и их верхняя граница.
pub const FORSAGE_OFF: u8 = 35;
pub const PLAYER_NEWS: u8 = 30;
pub const PLAYER_OPTION_MAX: u8 = 100;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Balance {
    pub voyage: Voyage,
    pub desk: Desk,
    pub swarm: Swarm,
    pub debris: Debris,
    pub deployment: Deployment,
    pub founding: Founding,
    pub scenarios: Scenarios,
    pub stores: Stores,
    pub decay: Box<Decay>,
    pub projectiles: Projectiles,
    pub station_service: StationService,
    pub success: Success,
    pub authority: Authority,
    pub conduct: Conduct,
    pub goods_trade: GoodsTrade,
    pub risk: Risk,
    pub on_ground: OnGround,
    pub collect: Collect,
    pub assistance: Assistance,
    pub fragments: Fragments,
    pub attrition: Attrition,
    pub bulletin: Bulletin,
    pub star_war: StarWar,
    pub special_hull: SpecialHull,
    pub clinic: Clinic,
    pub operations: Operations,
    pub supply: Box<Supply>,
    pub invader: Invader,
    pub raider: Raider,
    pub route_advice: RouteAdvice,
    pub base_trip: BaseTrip,
    pub hits: Hits,
    pub contract: Contract,
    pub birth_scale: BirthScale,
    pub delivery: Delivery,
    pub opponent: Opponent,
    pub arena: Arena,
    pub campaign: Campaign,
    pub diplomacy: Diplomacy,
    pub purchase: Purchase,
    pub extortion_rates: ExtortionRates,
    pub forces: Forces,
    pub strength: Strength,
    pub bargaining: Bargaining,
    pub routes: Routes,
    pub catch_up: CatchUp,
    pub prizes: Prizes,
    pub propulsion: Propulsion,
    pub nodes_deal: NodesDeal,
    pub probe_offer: ProbeOffer,
    pub services: Box<Services>,
    pub banking: Banking,
    pub keller: Keller,
    pub factors: Box<Factors>,
    pub stock: Stock,
    pub difficulty: Difficulty,
    pub galaxy: Galaxy,
    pub aftermath: Aftermath,
    pub opening: Opening,
    pub population: Population,
    pub projects: Box<Projects>,
    pub invest: Invest,
    pub station_kit: Box<StationKit>,
    pub construction: Construction,
    pub impact_value: ImpactValue,
    pub judgement: Judgement,
    pub new_ship: NewShip,
    pub hull_price: HullPrice,
    pub spawn: Box<Spawn>,
    pub relations: Relations,
    pub appraisal: Appraisal,
    pub medicine: Box<Medicine>,
    pub artifacts: Box<ArtifactRules>,
    pub starting_kit: Box<StartingKit>,
    pub improvement: Box<Improvement>,
    pub npc_progress: NpcProgress,
    pub dominator_kit: Box<DominatorKit>,
    pub dominator_growth: DominatorGrowth,
    pub generation: Generation,
    pub penalties: Penalties,
    pub conversation: Conversation,
    pub script_events: ScriptEvents,
    pub battle_state: BattleState,
    pub military: Military,
    pub pirate: Pirate,
    pub trader: Trader,
    pub ranger: Ranger,
    pub health: Health,
    pub series: Series,
    pub progress: Progress,
    pub rank: Rank,
    pub training: Training,
    pub experience: Experience,
    pub salvage: Salvage,
    pub movement: Movement,
    pub repair: Repair,
    pub garrison: Garrison,
    pub weekly: Weekly,
    pub birth: Birth,
    pub station_shop: StationShop,
    pub ship_trade: ShipTrade,
    pub rewards: Rewards,
    /// Штраф за гибель.
    pub death: Death,
    pub quests: Quests,
    pub ai: Ai,
    pub combat: Combat,
    pub economy: Economy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Economy {
    pub item_value: ItemValue,
    pub gear_range: [f64; 8],
    pub weapon_level: [u8; 18],
    pub variants: [[u8; 18]; 2],
    pub upgrade: [[i32; 3]; 4],
    pub hull_factor: [f64; 5],
    pub owner_price: [f64; 8],
    pub durability: [f64; 8],
    pub trade_factor: [f64; 8],
    pub money: [(f64, i64); 5],
    pub excess: f64,
    pub smuggle_point: i64,
    pub trade_step: u8,
    pub trade_gain: f64,
    pub trade_threshold: u8,
    pub need_general: [u8; 20],
    pub selection_step: f64,
    pub squeeze: [f64; 5],
    pub duration: [f64; 5],
    pub technology: [f64; 4],
    pub market: Market,
    pub base: [(f64, f64, f64, f64); GOODS],
    pub economy: [[f32; 3]; GOODS],
    pub pirate: [f32; GOODS],
    pub race: [[(f64, f64); GOODS]; 5],
    pub government: [[(f64, f64); GOODS]; 5],
    pub station: [[(f64, f64); GOODS]; 8],
    pub revolution_chance: [f64; 5],
    pub revolution_threshold: [[i32; 5]; 5],
    pub tech_economy: [f64; 3],
    pub tech_race: [f64; 5],
}

impl Default for Economy {
    fn default() -> Self {
        Self {
            need_general: econ::NEED_GENERAL,
            item_value: Default::default(),
            gear_range: crate::loot::RANGE_BY_LEVEL,
            selection_step: 0.03,
            squeeze: [-0.2, 0.0, 0.1, 0.15, 0.05],
            duration: [0.7, 1.0, 1.2, 1.5, 0.3],
            technology: [1.1, 1.0, 0.9, 0.8],
            weapon_level: crate::ai::shop::WEAPON_LEVEL,
            variants: crate::ai::shop::WEAPON_SPECIALS,
            upgrade: [[5, 7, -1], [70, 90, 100], [10, 20, 22], [10, 20, 23]],
            hull_factor: [2.0, 1.5, 1.0, 0.7, 0.5],
            owner_price: crate::loot::OWNER_PRICE,
            durability: crate::combat::DURABILITY,
            trade_factor: crate::career::T_GOODS,
            money: [
                (0.01, 250),
                (1.0 / 65.0, 1000),
                (0.025, 5000),
                (0.04, 10000),
                (1.0 / 15.0, 25000),
            ],
            excess: 0.3,
            smuggle_point: 3000,
            trade_step: 2,
            trade_gain: 0.0001,
            trade_threshold: 50,
            market: Default::default(),
            base: econ::BASE,
            economy: econ::ECON_MULT,
            pirate: econ::PIRATE_MULT,
            race: econ::RACE,
            government: econ::GOV,
            station: econ::STATION,
            revolution_chance: econ::REVOLUTION_CHANCE,
            revolution_threshold: econ::REVOLUTION_THRESHOLD,
            tech_economy: econ::TECH_ECON,
            tech_race: econ::TECH_RACE,
        }
    }
}

#[derive(Default)]
struct Fields {
    group: &'static str,
    input: BTreeMap<String, String>,
    dump: Option<String>,
}

impl Fields {
    fn ordered<T: PartialOrd + Display>(
        &self,
        lower: &str,
        lo: T,
        upper: &str,
        hi: T,
    ) -> Result<(), String> {
        if lo > hi {
            return Err(format!(
                "MVRules.txt, {}.{lower}={lo} больше {upper}={hi}",
                self.group
            ));
        }
        Ok(())
    }
    fn group(&mut self, group: &'static str) {
        if let Some(out) = &mut self.dump {
            if !self.group.is_empty() {
                out.push_str("}\n\n");
            }
            writeln!(out, "{group} {{").unwrap();
        }
        self.group = group;
    }
    fn key<T: Display + FromStr + PartialOrd + Copy>(
        &mut self,
        name: &str,
        val: &mut T,
        lo: T,
        hi: T,
        desc: &str,
    ) -> Result<(), String> {
        if let Some(out) = &mut self.dump {
            writeln!(out, "    // {desc}, {lo}..{hi}\n    {name}={val}").unwrap();
        }
        let full = format!("{}.{name}", self.group);
        if let Some(s) = self.input.remove(&full) {
            *val = s
                .parse::<T>()
                .ok()
                .filter(|x| (lo..=hi).contains(x))
                .ok_or_else(|| {
                    format!(
                        "MVRules.txt, {full}={s} — требуется {} от {lo} до {hi}",
                        std::any::type_name::<T>()
                    )
                })?;
        }
        Ok(())
    }
}

impl Balance {
    /// Общая основа из Lang.dat, до явных настроек MVRules.
    pub fn read_item_tables(&mut self, shop: &crate::shopdata::ShopTables) {
        self.factors.read_hull_tables(shop);
        // Базовый радиус торпеды берётся из её таблицы до наложения MVRules.
        if let Some(&r) = shop
            .item_levels
            .get("Weapon.15.SecondaryDamageRadius")
            .and_then(|v| v.first())
            && (0.0..=10_000_000.0).contains(&r)
        {
            self.projectiles.splash = r;
        }
        let number = |key: &str, lo: i32, hi: i32| {
            let x = *shop.item_levels.get(key)?.first()?;
            (x.fract() == 0. && (f64::from(lo)..=f64::from(hi)).contains(&x)).then_some(x as i32)
        };
        if let Some(n) = number("GalaxyNews.MaxCntPlanetNews", 1, 100) {
            self.bulletin.limit = n as usize;
            self.economy.market.event_limit = n as usize;
        }
        for (i, level) in self.economy.weapon_level.iter_mut().enumerate() {
            if let Some(x) = number(&format!("Weapon.{}.TechLevel", i + 1), 1, 9) {
                *level = x as u8;
            }
        }
        let b = &mut self.stores;
        let value = &mut self.economy.item_value;
        let min = number("Artefacts.MinTransmitterPower", 1, 10000).unwrap_or(value.power_min);
        let avg = number("Artefacts.AverageTransmitterPower", 1, 10000).unwrap_or(value.power_max);
        let max = number("Artefacts.MaxTransmitterPower", 1, 10000000).map_or(b.maximum, f64::from);
        if min <= avg && f64::from(avg) <= max {
            value.power_min = min;
            value.power_max = avg;
            b.charge = min;
            b.maximum = max;
        }
        if let Some(x) = number("Artefacts.kTransmitterPenaltyAnySystemDuration", 0, 1000000) {
            b.memory = i64::from(x);
        }
        if let Some(x) = number(
            "Artefacts.kTransmitterPenaltySameSystemDuration",
            0,
            1000000,
        ) {
            b.wait = i64::from(x);
        }
        if let Some(x) = number("Artefacts.kTransmitterPenaltyAnySystem", 0, 100) {
            b.any_penalty = x;
        }
        if let Some(x) = number("Artefacts.kTransmitterPenaltySameSystem", 0, 100) {
            b.penalty = x;
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    /// Слой накладывается целиком. При ошибке вызывающий оставляет прежние правила.
    pub fn overlay(&self, input: BTreeMap<String, String>) -> Result<(Self, Vec<String>), String> {
        let mut next = self.clone();
        let mut f = Fields {
            input,
            ..Fields::default()
        };
        next.visit(&mut f)?;
        Ok((next, f.input.into_keys().collect()))
    }
    pub fn dump() -> String {
        let mut f = Fields {
            dump: Some(String::new()),
            ..Fields::default()
        };
        Self::default()
            .visit(&mut f)
            .expect("значения по умолчанию");
        let mut out = f.dump.unwrap();
        out.push_str("}\n");
        out
    }
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        self.dominator_kit.visit(f)?;
        self.dominator_growth.visit(f)?;
        let d = &self.dominator_growth;
        if d.day_start >= d.day_end || d.day_start >= d.mid_end {
            return Err(format!(
                "DominatorGrowth.DayStart={} должен быть меньше DayEnd={} и MidEnd={}",
                d.day_start, d.day_end, d.mid_end
            ));
        }
        self.npc_progress.visit(f)?;
        let pairs = &self.npc_progress;
        f.ordered(
            "DomPointsMin",
            pairs.dom_points_min,
            "DomPointsMax",
            pairs.dom_points_max,
        )?;
        f.ordered(
            "DomExpMin",
            pairs.dom_exp_min,
            "DomExpMax",
            pairs.dom_exp_max,
        )?;
        f.ordered(
            "LiberateExpMin",
            pairs.liberate_exp_min,
            "LiberateExpMax",
            pairs.liberate_exp_max,
        )?;
        f.ordered("ExpMin", pairs.exp_min, "ExpMax", pairs.exp_max)?;
        f.ordered(
            "ExpMin",
            pairs.exp_min,
            "LeaderExpMax",
            pairs.leader_exp_max,
        )?;
        f.ordered("CatchMin", pairs.catch_min, "CatchMax", pairs.catch_max)?;
        f.ordered("PointsMin", pairs.points_min, "PointsMax", pairs.points_max)?;
        f.ordered(
            "PiratePointsMin",
            pairs.pirate_points_min,
            "PiratePointsMax",
            pairs.pirate_points_max,
        )?;
        f.ordered(
            "PirateExpMin",
            pairs.pirate_exp_min,
            "PirateExpMax",
            pairs.pirate_exp_max,
        )?;
        self.improvement.visit(f)?;

        self.starting_kit.visit(f)?;

        self.medicine.visit(f)?;
        self.artifacts.visit(f)?;

        self.appraisal.visit(f)?;

        self.relations.visit(f)?;

        self.spawn.visit(f)?;

        self.hull_price.visit(f)?;
        let pairs = &self.hull_price;
        f.ordered("Small", pairs.small, "Medium", pairs.medium)?;
        f.ordered("Medium", pairs.medium, "Large", pairs.large)?;
        // Вычеты не должны делать множители цены отрицательными на нижнем пороге.
        // Первое умножение округляется до f32, как в birth::hull_price.
        f.ordered(
            "SmallOffset",
            pairs.small_offset,
            "Small × SmallRate",
            f64::from((pairs.small * pairs.small_rate) as f32),
        )?;
        f.ordered(
            "MediumOffset",
            pairs.medium_offset,
            "Medium × MediumRate",
            f64::from((pairs.medium * pairs.medium_rate) as f32),
        )?;

        self.new_ship.visit(f)?;
        let pairs = &self.new_ship;
        f.ordered(
            "MerchantExtra",
            pairs.merchant_extra,
            "MerchantSkill",
            pairs.merchant_skill,
        )?;
        f.ordered("SizeMin", pairs.size_min, "SizeMax", pairs.size_max)?;
        f.ordered(
            "CapacityMin",
            pairs.capacity_min,
            "CapacityMax",
            pairs.capacity_max,
        )?;
        f.ordered("PirateMin", pairs.pirate_min, "PirateMax", pairs.pirate_max)?;
        f.ordered("RangerMin", pairs.ranger_min, "RangerMax", pairs.ranger_max)?;
        f.ordered("TraderMin", pairs.trader_min, "TraderMax", pairs.trader_max)?;
        f.ordered("BanditMin", pairs.bandit_min, "BanditMax", pairs.bandit_max)?;
        f.ordered(
            "MilitaryMin",
            pairs.military_min,
            "MilitaryMax",
            pairs.military_max,
        )?;

        self.judgement.visit(f)?;
        let pairs = &self.judgement;
        f.ordered("Poor", pairs.poor, "Rich", pairs.rich)?;

        self.impact_value.visit(f)?;

        self.construction.visit(f)?;
        let pairs = &self.construction;
        f.ordered("ShareMin", pairs.share_min, "ShareMax", pairs.share_max)?;
        f.ordered("MultMin", pairs.mult_min, "MultMax", pairs.mult_max)?;

        self.station_kit.visit(f)?;

        self.invest.visit(f)?;
        let pairs = &self.invest;
        f.ordered("ExpMin", pairs.exp_min, "ExpMax", pairs.exp_max)?;
        f.ordered("PointsMin", pairs.points_min, "PointsMax", pairs.points_max)?;
        f.ordered("GuardMin", pairs.guard_min, "GuardMax", pairs.guard_max)?;
        f.ordered("Absence", pairs.absence, "AbsenceMax", pairs.absence_max)?;

        self.projects.visit(f)?;

        self.population.visit(f)?;
        let pairs = &self.population;
        f.ordered("QuotaMin", pairs.quota_min, "QuotaMax", pairs.quota_max)?;
        f.ordered("ChanceMin", pairs.chance_min, "ChanceMax", pairs.chance_max)?;

        self.opening.visit(f)?;
        let pairs = &self.opening;
        f.ordered("NodeMin", pairs.node_min, "NodeMax", pairs.node_max)?;
        f.ordered("HullMin", pairs.hull_min, "HullMax", pairs.hull_max)?;
        f.ordered("DroidMin", pairs.droid_min, "DroidMax", pairs.droid_max)?;
        f.ordered("ShieldFloor", pairs.shield_floor, "Shield", pairs.shield)?;

        self.aftermath.visit(f)?;
        let pairs = &self.aftermath;
        f.ordered("WreckMin", pairs.wreck_min, "WreckMax", pairs.wreck_max)?;
        f.ordered("TierMin", pairs.tier_min, "TierMax", pairs.tier_max)?;

        let pairs = &self.aftermath;
        f.ordered("MassMin", pairs.mass_min, "MassMax", pairs.mass_max)?;
        f.ordered("PriceMin", pairs.price_min, "PriceMax", pairs.price_max)?;
        f.ordered("SizeMin", pairs.size_min, "SizeMax", pairs.size_max)?;
        f.ordered("ShareMin", pairs.share_min, "ShareMax", pairs.share_max)?;
        f.ordered("HullMin", pairs.hull_min, "HullMax", pairs.hull_max)?;
        f.ordered("TankMin", pairs.tank_min, "TankMax", pairs.tank_max)?;
        f.ordered("NoDrop", pairs.no_drop, "Double", pairs.double)?;
        f.ordered("RadiusMin", pairs.radius_min, "RadiusMax", pairs.radius_max)?;
        f.ordered(
            "DivisorMin",
            pairs.divisor_min,
            "DivisorMiddle",
            pairs.divisor_middle,
        )?;
        f.ordered(
            "DivisorMiddle",
            pairs.divisor_middle,
            "DivisorMax",
            pairs.divisor_max,
        )?;
        f.ordered("ExpMin", pairs.exp_min, "ExpMax", pairs.exp_max)?;
        f.ordered("PeaceMin", pairs.peace_min, "PeaceMax", pairs.peace_max)?;

        self.galaxy.visit(f)?;
        let pairs = &self.galaxy;
        f.ordered("RollMin", pairs.roll_min, "RollMax", pairs.roll_max)?;
        f.ordered("RateMax", pairs.rate_max, "RateHard", pairs.rate_hard)?;
        f.ordered("PeriodMin", pairs.period_min, "PeriodMax", pairs.period_max)?;
        f.ordered("HoleMin", pairs.hole_min, "HoleMax", pairs.hole_max)?;
        f.ordered("BonusMin", pairs.bonus_min, "BonusMax", pairs.bonus_max)?;
        f.ordered("RatioMin", pairs.ratio_min, "RatioMax", pairs.ratio_max)?;
        f.ordered("NearMin", pairs.near_min, "NearMax", pairs.near_max)?;
        f.ordered("RandomMin", pairs.random_min, "RandomMax", pairs.random_max)?;
        f.ordered("AttackMin", pairs.attack_min, "AttackMax", pairs.attack_max)?;

        self.difficulty.visit(f)?;

        self.stock.visit(f)?;
        let pairs = &self.stock;
        f.ordered("TechLower", pairs.tech_lower, "TechFull", pairs.tech_full)?;

        let pairs = &self.stock;
        f.ordered("GearMin", pairs.gear_min, "GearMax", pairs.gear_max)?;
        f.ordered("Start", pairs.start, "End", pairs.end)?;

        self.factors.visit(f)?;

        self.keller.visit(f)?;
        let pairs = &self.keller;
        f.ordered("AttackMin", pairs.attack_min, "AttackMax", pairs.attack_max)?;
        f.ordered("UrgentMin", pairs.urgent_min, "UrgentMax", pairs.urgent_max)?;
        f.ordered("HoleMin", pairs.hole_min, "HoleMax", pairs.hole_max)?;

        self.banking.visit(f)?;
        let pairs = &self.banking;
        f.ordered(
            "DepositMin",
            pairs.deposit_min,
            "DepositMax",
            pairs.deposit_max,
        )?;
        f.ordered("Reduction", pairs.reduction, "Rate", pairs.rate)?;
        f.ordered("Second", pairs.second, "Third", pairs.third)?;

        self.services.visit(f)?;

        self.probe_offer.visit(f)?;
        let pairs = &self.probe_offer;
        f.ordered("First", pairs.first, "Second", pairs.second)?;
        f.ordered("Second", pairs.second, "Third", pairs.third)?;
        f.ordered("AddMin", pairs.add_min, "AddMax", pairs.add_max)?;
        f.ordered("Early", pairs.early, "Late", pairs.late)?;

        self.nodes_deal.visit(f)?;
        let pairs = &self.nodes_deal;
        f.ordered("SpreadMin", pairs.spread_min, "SpreadMax", pairs.spread_max)?;

        self.propulsion.visit(f)?;
        let pairs = &self.propulsion;
        f.ordered("First", pairs.first, "Second", pairs.second)?;
        f.ordered("Second", pairs.second, "Third", pairs.third)?;

        self.prizes.visit(f)?;
        let pairs = &self.prizes;
        f.ordered("NoiseMin", pairs.noise_min, "NoiseMax", pairs.noise_max)?;
        f.ordered("PriceMin", pairs.price_min, "PriceMax", pairs.price_max)?;
        f.ordered("AddMin", pairs.add_min, "AddMax", pairs.add_max)?;
        f.ordered(
            "PointsLow",
            pairs.points_low,
            "PointsHigh",
            pairs.points_high,
        )?;

        self.catch_up.visit(f)?;
        let pairs = &self.catch_up;
        f.ordered("StartMin", pairs.start_min, "StartMax", pairs.start_max)?;

        self.routes.visit(f)?;
        let pairs = &self.routes;
        f.ordered("Landing", pairs.landing, "Approach", pairs.approach)?;
        f.ordered("BaseNear", pairs.base_near, "BaseFar", pairs.base_far)?;
        f.ordered("Reverse", pairs.reverse, "FullReverse", pairs.full_reverse)?;
        f.ordered("HoleNear", pairs.hole_near, "HoleFar", pairs.hole_far)?;

        self.bargaining.visit(f)?;

        self.strength.visit(f)?;

        self.forces.visit(f)?;

        self.extortion_rates.visit(f)?;
        let pairs = &self.extortion_rates;
        f.ordered("Close", pairs.close, "Far", pairs.far)?;
        f.ordered("DropMin", pairs.drop_min, "DropMax", pairs.drop_max)?;
        f.ordered(
            "GoodsDivMin",
            pairs.goods_div_min,
            "GoodsDivMax",
            pairs.goods_div_max,
        )?;

        self.purchase.visit(f)?;
        let pairs = &self.purchase;
        f.ordered("Aid", pairs.aid, "AidLimit", pairs.aid_limit)?;

        self.diplomacy.visit(f)?;
        let pairs = &self.diplomacy;
        f.ordered(
            "PirateLow",
            pairs.pirate_low,
            "PirateHigh",
            pairs.pirate_high,
        )?;
        f.ordered(
            "MerchantMin",
            pairs.merchant_min,
            "PirateCap",
            pairs.pirate_cap,
        )?;
        f.ordered(
            "MilitaryMin",
            pairs.military_min,
            "PirateCap",
            pairs.pirate_cap,
        )?;

        self.campaign.visit(f)?;
        let pairs = &self.campaign;
        f.ordered("PauseMin", pairs.pause_min, "PauseMax", pairs.pause_max)?;
        f.ordered("SeenMin", pairs.seen_min, "SeenMax", pairs.seen_max)?;
        f.ordered("BonusMin", pairs.bonus_min, "BonusMax", pairs.bonus_max)?;
        f.ordered("ExpMin", pairs.exp_min, "ExpMax", pairs.exp_max)?;

        self.arena.visit(f)?;
        let pairs = &self.arena;
        f.ordered("Hard", pairs.hard, "Extreme", pairs.extreme)?;
        f.ordered("LightMin", pairs.light_min, "LightMax", pairs.light_max)?;
        f.ordered("HeavyMin", pairs.heavy_min, "HeavyMax", pairs.heavy_max)?;
        f.ordered("CostMin", pairs.cost_min, "CostMax", pairs.cost_max)?;
        f.ordered("Weapon", pairs.weapon, "Roll", pairs.roll)?;

        self.opponent.visit(f)?;
        let pairs = &self.opponent;
        f.ordered("NoiseMin", pairs.noise_min, "NoiseMax", pairs.noise_max)?;
        f.ordered("ClanLow", pairs.clan_low, "ClanHigh", pairs.clan_high)?;
        f.ordered("Poor", pairs.poor, "Normal", pairs.normal)?;
        f.ordered("Normal", pairs.normal, "Good", pairs.good)?;
        f.ordered("Good", pairs.good, "Excellent", pairs.excellent)?;

        self.delivery.visit(f)?;
        let pairs = &self.delivery;
        f.ordered("FarDiv", pairs.far_div, "NearDiv", pairs.near_div)?;
        f.ordered("CostMin", pairs.cost_min, "CostMax", pairs.cost_max)?;
        f.ordered("AddMin", pairs.add_min, "AddMax", pairs.add_max)?;

        self.birth_scale.visit(f)?;
        let pairs = &self.birth_scale;
        f.ordered("Plateau", pairs.plateau, "Decline", pairs.decline)?;

        self.contract.visit(f)?;
        let pairs = &self.contract;
        f.ordered("MonthsMin", pairs.months_min, "MonthsMax", pairs.months_max)?;
        f.ordered("LossMin", pairs.loss_min, "LossMax", pairs.loss_max)?;
        f.ordered("Full", pairs.full, "Cheap", pairs.cheap)?;
        f.ordered("Weak", pairs.weak, "Strong", pairs.strong)?;

        self.hits.visit(f)?;
        let pairs = &self.hits;
        f.ordered("SlowMin", pairs.slow_min, "SlowMax", pairs.slow_max)?;
        f.ordered("AuraMin", pairs.aura_min, "AuraMax", pairs.aura_max)?;

        self.base_trip.visit(f)?;
        let pairs = &self.base_trip;
        f.ordered("AgeMin", pairs.age_min, "AgeMax", pairs.age_max)?;

        self.route_advice.visit(f)?;
        let pairs = &self.route_advice;
        f.ordered(
            "SellDivMin",
            pairs.sell_div_min,
            "SellDivMax",
            pairs.sell_div_max,
        )?;
        f.ordered("TechMin", pairs.tech_min, "TechMax", pairs.tech_max)?;

        self.raider.visit(f)?;
        let pairs = &self.raider;
        f.ordered("WeightMin", pairs.weight_min, "WeightMax", pairs.weight_max)?;

        self.invader.visit(f)?;
        let pairs = &self.invader;
        f.ordered("NoiseMin", pairs.noise_min, "NoiseMax", pairs.noise_max)?;
        f.ordered("RangeMin", pairs.range_min, "RangeMax", pairs.range_max)?;
        f.ordered("Few", pairs.few, "Many", pairs.many)?;

        self.supply.visit(f)?;

        self.operations.visit(f)?;

        self.clinic.visit(f)?;
        let pairs = &self.clinic;
        f.ordered(
            "DurationMin",
            pairs.duration_min,
            "DurationMax",
            pairs.duration_max,
        )?;

        self.special_hull.visit(f)?;

        self.star_war.visit(f)?;

        self.bulletin.visit(f)?;

        self.attrition.visit(f)?;
        let pairs = &self.attrition;
        f.ordered("MassMin", pairs.mass_min, "MassMax", pairs.mass_max)?;
        f.ordered("RandomMin", pairs.random_min, "RandomMax", pairs.random_max)?;

        self.fragments.visit(f)?;
        let pairs = &self.fragments;
        f.ordered("Near", pairs.near, "Far", pairs.far)?;
        f.ordered("DropMin", pairs.drop_min, "DropMax", pairs.drop_max)?;

        self.economy.item_value.visit(f)?;
        for (i, n) in self.economy.gear_range.iter_mut().enumerate() {
            f.key(&format!("Range{i}"), n, 0.0, 10.0, "Дальность по уровню")?;
        }
        let pairs = &self.economy.item_value;
        f.ordered("SizeMin", pairs.size_min, "SizeMax", pairs.size_max)?;
        f.ordered("PowerMin", pairs.power_min, "PowerMax", pairs.power_max)?;

        self.assistance.visit(f)?;

        self.collect.visit(f)?;
        let pairs = &self.collect;
        f.ordered("HullMin", pairs.hull_min, "HullMax", pairs.hull_max)?;

        self.on_ground.visit(f)?;
        let pairs = &self.on_ground;
        f.ordered("HighDiv", pairs.high_div, "LowDiv", pairs.low_div)?;
        f.ordered("DaysMin", pairs.days_min, "DaysMax", pairs.days_max)?;

        self.risk.visit(f)?;

        self.goods_trade.visit(f)?;
        let pairs = &self.goods_trade;
        f.ordered("Start", pairs.start, "Finish", pairs.finish)?;

        self.conduct.visit(f)?;

        self.authority.visit(f)?;
        f.ordered(
            "TechMin",
            self.authority.tech_min,
            "TechMax",
            self.authority.tech_max,
        )?;

        self.success.visit(f)?;
        let pairs = &self.success;
        f.ordered(
            "TradingMin",
            pairs.trading_min,
            "TradingMax",
            pairs.trading_max,
        )?;
        f.ordered("GoodsMin", pairs.goods_min, "GoodsMax", pairs.goods_max)?;
        f.ordered("OtherMin", pairs.other_min, "OtherMax", pairs.other_max)?;

        self.station_service.visit(f)?;
        let pairs = &self.station_service;
        f.ordered("TechMin", pairs.tech_min, "TechMax", pairs.tech_max)?;
        f.ordered("SizeMin", pairs.size_min, "SizeMax", pairs.size_max)?;
        f.ordered("RadioMin", pairs.radio_min, "RadioMax", pairs.radio_max)?;
        f.ordered("Decrease", pairs.decrease, "Initial", pairs.initial)?;
        f.ordered("Reduction", pairs.reduction, "Boundary", pairs.boundary)?;

        self.projectiles.visit(f)?;

        self.decay.visit(f)?;

        // Для явной настройки MVRules сохраняем проверку пары. В Lang.dat
        // обе длительности независимы, в том числе при чужой правке Economy.
        let edit_beacon =
            f.input.contains_key("Stores.Wait") || f.input.contains_key("Stores.Memory");
        self.stores.visit(f)?;
        let pairs = &self.stores;
        f.ordered("Low", pairs.low, "High", pairs.high)?;
        f.ordered("LimitMin", pairs.limit_min, "LimitMax", pairs.limit_max)?;
        f.ordered("ReduceMin", pairs.reduce_min, "ReduceMax", pairs.reduce_max)?;
        f.ordered("Min2", pairs.min2, "Max2", pairs.max2)?;
        if edit_beacon {
            f.ordered("Wait", pairs.wait, "Memory", pairs.memory)?;
        }

        let pairs = &self.stores;
        f.ordered("TechMin", pairs.tech_min, "TechMax", pairs.tech_max)?;

        self.scenarios.visit(f)?;
        let pairs = &self.scenarios;
        f.ordered("GoodsMin", pairs.goods_min, "GoodsMax", pairs.goods_max)?;
        f.ordered("TankTwice", pairs.tank_twice, "Tank", pairs.tank)?;

        let pairs = &self.scenarios;
        f.ordered("TechMin", pairs.tech_min, "TechMax", pairs.tech_max)?;

        self.founding.visit(f)?;
        let pairs = &self.founding;
        f.ordered("Minimum", pairs.minimum, "Maximum", pairs.maximum)?;

        self.deployment.visit(f)?;
        let pairs = &self.deployment;
        f.ordered("TechMin", pairs.tech_min, "TechMax", pairs.tech_max)?;
        f.ordered("NeedMin", pairs.need_min, "NeedMax", pairs.need_max)?;
        f.ordered("CountMin", pairs.count_min, "CountMax", pairs.count_max)?;
        f.ordered("DelayMin", pairs.delay_min, "DelayMax", pairs.delay_max)?;
        f.ordered("LevelMin", pairs.level_min, "LevelMax", pairs.level_max)?;
        f.ordered("ItemsMin", pairs.items_min, "ItemsMax", pairs.items_max)?;
        f.ordered("GiftMin", pairs.gift_min, "GiftMax", pairs.gift_max)?;

        self.debris.visit(f)?;
        let pairs = &self.debris;
        f.ordered("Fair", pairs.fair, "Good", pairs.good)?;
        f.ordered("Good", pairs.good, "Rich", pairs.rich)?;

        let pairs = &self.debris;
        f.ordered(
            "MineralMin",
            pairs.mineral_min,
            "MineralMax",
            pairs.mineral_max,
        )?;

        self.swarm.visit(f)?;
        let params = &self.swarm;
        f.ordered("ExitMin", params.exit_min, "ExitMax", params.exit_max)?;
        let pairs = &self.swarm;
        f.ordered("PassMin", pairs.pass_min, "Normal", pairs.normal)?;
        f.ordered("Normal", pairs.normal, "PassMax", pairs.pass_max)?;
        f.ordered("Low", pairs.low, "High", pairs.high)?;

        self.desk.visit(f)?;
        f.ordered("Good", self.desk.good, "Normal", self.desk.normal)?;
        let pairs = &self.desk;
        f.ordered(
            "PriorityLow",
            pairs.priority_low,
            "PriorityHigh",
            pairs.priority_high,
        )?;

        self.voyage.visit(f)?;
        f.ordered("Neutral", self.voyage.neutral, "Friend", self.voyage.friend)?;
        let pairs = &self.voyage;
        f.ordered("First", pairs.first, "Second", pairs.second)?;

        self.economy.visit(f)?;
        self.rewards.visit(f)?;
        self.generation.visit(f)?;
        let pairs = &self.generation;
        f.ordered(
            "MoonTimerMin",
            pairs.moon_timer_min,
            "MoonTimerMax",
            pairs.moon_timer_max,
        )?;
        f.ordered(
            "MoonTiltMin",
            pairs.moon_tilt_min,
            "MoonTiltMax",
            pairs.moon_tilt_max,
        )?;
        f.ordered(
            "MoonSpinMin",
            pairs.moon_spin_min,
            "MoonSpinMax",
            pairs.moon_spin_max,
        )?;
        f.ordered(
            "MoonSizeMin",
            pairs.moon_size_min,
            "MoonSizeMax",
            pairs.moon_size_max,
        )?;
        f.ordered(
            "MoonFactorSmall",
            pairs.moon_factor_small,
            "MoonFactorLarge",
            pairs.moon_factor_large,
        )?;

        let pairs = &self.generation;
        f.ordered(
            "TemplateSmall",
            pairs.template_small,
            "TemplateLarge",
            pairs.template_large,
        )?;

        let pairs = &self.generation;
        f.ordered(
            "CareerLow",
            pairs.career_low,
            "CareerMiddle",
            pairs.career_middle,
        )?;
        f.ordered(
            "CareerMiddle",
            pairs.career_middle,
            "CareerHigh",
            pairs.career_high,
        )?;
        f.ordered("SecondMin", pairs.second_min, "SecondMax", pairs.second_max)?;
        f.ordered("ThirdMin", pairs.third_min, "ThirdMax", pairs.third_max)?;
        f.ordered(
            "QuestSmall",
            pairs.quest_small,
            "QuestLarge",
            pairs.quest_large,
        )?;

        let pairs = &self.generation;
        f.ordered("Third", pairs.third, "Fourth", pairs.fourth)?;
        f.ordered("Fourth", pairs.fourth, "Last", pairs.last)?;
        f.ordered("VenusMin", pairs.venus_min, "VenusMax", pairs.venus_max)?;
        f.ordered(
            "SatelliteTimer",
            pairs.satellite_timer,
            "JupiterTimer",
            pairs.jupiter_timer,
        )?;
        f.ordered("TiltMin", pairs.tilt_min, "TiltMax", pairs.tilt_max)?;
        f.ordered(
            "RotationMin",
            pairs.rotation_min,
            "RotationMax",
            pairs.rotation_max,
        )?;
        f.ordered("MoonSmall", pairs.moon_small, "MoonLarge", pairs.moon_large)?;
        f.ordered(
            "JupiterMin",
            pairs.jupiter_min,
            "JupiterMax",
            pairs.jupiter_max,
        )?;
        f.ordered("RemoteMin", pairs.remote_min, "RemoteMax", pairs.remote_max)?;
        f.ordered(
            "SunOrbitMin",
            pairs.sun_orbit_min,
            "SunOrbitMax",
            pairs.sun_orbit_max,
        )?;
        f.ordered("GearCut", pairs.gear_cut, "GearRoll", pairs.gear_roll)?;

        let pairs = &self.generation;
        f.ordered(
            "CeilingMin",
            pairs.ceiling_min,
            "CeilingMax",
            pairs.ceiling_max,
        )?;
        f.ordered("StepMin", pairs.step_min, "StepMax", pairs.step_max)?;
        f.ordered(
            "ShopHullMin",
            pairs.shop_hull_min,
            "ShopHullMax",
            pairs.shop_hull_max,
        )?;
        f.ordered("TankMin", pairs.tank_min, "TankMax", pairs.tank_max)?;
        f.ordered(
            "TankFuelMin",
            pairs.tank_fuel_min,
            "TankFuelMax",
            pairs.tank_fuel_max,
        )?;
        f.ordered("TechMin", pairs.tech_min, "TechMax", pairs.tech_max)?;
        f.ordered("GearMin", pairs.gear_min, "GearMax", pairs.gear_max)?;
        f.ordered("GoodsMin", pairs.goods_min, "GoodsMax", pairs.goods_max)?;
        f.ordered(
            "PopulationMin",
            pairs.population_min,
            "PopulationMax",
            pairs.population_max,
        )?;
        f.ordered("MoneyMin", pairs.money_min, "MoneyMax", pairs.money_max)?;
        f.ordered("OrbitsMin", pairs.orbits_min, "OrbitsMax", pairs.orbits_max)?;
        f.ordered("SpinMin", pairs.spin_min, "SpinMax", pairs.spin_max)?;
        f.ordered(
            "AsteroidsMin",
            pairs.asteroids_min,
            "AsteroidsMax",
            pairs.asteroids_max,
        )?;
        f.ordered(
            "PlanetsMin",
            pairs.planets_min,
            "PlanetsMax",
            pairs.planets_max,
        )?;
        f.ordered(
            "PriceFirst",
            pairs.price_first,
            "PriceThird",
            pairs.price_third,
        )?;
        f.ordered(
            "PriceThird",
            pairs.price_third,
            "PriceFourth",
            pairs.price_fourth,
        )?;
        f.ordered(
            "GoodsLarge",
            pairs.goods_large,
            "GoodsSmall",
            pairs.goods_small,
        )?;
        f.ordered(
            "GoodsSmall",
            pairs.goods_small,
            "GoodsDivisor",
            pairs.goods_divisor,
        )?;
        if self.generation.radius_min >= self.generation.radius_max {
            return Err("Generation.RadiusMin должен быть меньше Generation.RadiusMax".into());
        }
        self.penalties.visit(f)?;
        self.conversation.visit(f)?;
        self.script_events.visit(f)?;
        let pairs = &self.script_events;
        f.ordered("HoleMin", pairs.hole_min, "HoleMax", pairs.hole_max)?;
        f.ordered("DroneMin", pairs.drone_min, "DroneMax", pairs.drone_max)?;
        f.ordered("DroneMax", pairs.drone_max, "DroneHigh", pairs.drone_high)?;

        if pairs.drone_low_tech >= pairs.drone_high_tech {
            return Err(
                "ScriptEvents.DroneLowTech должен быть меньше ScriptEvents.DroneHighTech".into(),
            );
        }
        self.battle_state.visit(f)?;
        self.military.visit(f)?;
        let pairs = &self.military;
        f.ordered("Enemy", pairs.enemy, "Friend", pairs.friend)?;
        self.pirate.visit(f)?;
        self.trader.visit(f)?;
        // Старое имя резерва пирата из MVRules.txt. Явный новый ключ имеет приоритет.
        if let Some(value) = f.input.remove("Ranger.ReserveFighter") {
            f.input
                .entry("Ranger.ReservePirate".into())
                .or_insert(value);
        }
        self.ranger.visit(f)?;
        self.health.visit(f)?;
        let pairs = &self.health;
        f.ordered("First", pairs.first, "Second", pairs.second)?;
        f.ordered("Second", pairs.second, "Third", pairs.third)?;
        f.ordered("Third", pairs.third, "Fourth", pairs.fourth)?;

        let pairs = &self.health;
        f.ordered("TossMin", pairs.toss_min, "TossMax", pairs.toss_max)?;

        self.series.visit(f)?;
        self.progress.visit(f)?;
        self.rank.visit(f)?;
        self.training.visit(f)?;
        self.experience.visit(f)?;
        self.salvage.visit(f)?;
        self.movement.visit(f)?;
        self.repair.visit(f)?;
        self.garrison.visit(f)?;
        let pairs = &self.garrison;
        f.ordered("SmallMin", pairs.small_min, "SmallMax", pairs.small_max)?;
        f.ordered("LargeMin", pairs.large_min, "LargeMax", pairs.large_max)?;
        f.ordered("ExtraMin", pairs.extra_min, "ExtraMax", pairs.extra_max)?;
        f.ordered(
            "ExperienceMin",
            pairs.experience_min,
            "ExperienceMax",
            pairs.experience_max,
        )?;

        self.weekly.visit(f)?;
        let pairs = &self.weekly;
        f.ordered("PopMin", pairs.pop_min, "PopMax", pairs.pop_max)?;

        self.birth.visit(f)?;
        self.station_shop.visit(f)?;
        self.ship_trade.visit(f)?;
        let m = &self.rewards;
        for (field, min, max) in [
            ("Module", m.module_min, m.module_max),
            ("RobotModule", m.robot_module_min, m.robot_module_max),
        ] {
            if min > max {
                return Err(format!(
                    "MVRules.txt, Rewards.{field}Min={min} больше {field}Max={max}, требуется Min <= Max"
                ));
            }
        }
        self.quests.visit(f)?;
        self.death.visit(f)?;
        let q = &self.quests;
        if q.guard_spread >= q.guard_base {
            return Err(format!(
                "MVRules.txt, Quests.GuardSpread={} должен быть меньше GuardBase={}",
                q.guard_spread, q.guard_base
            ));
        }
        for (field, min, max) in [
            ("Health", q.health_min, q.health_max),
            ("Experience", q.experience_min, q.experience_max),
        ] {
            if min > max {
                return Err(format!(
                    "MVRules.txt, Quests.{field}Min={min} больше {field}Max={max}, требуется Min <= Max"
                ));
            }
        }
        self.ai.visit(f)?;
        let ai = &self.ai;
        if ai.gather_min > ai.gather_max {
            return Err(format!(
                "MVRules.txt, Ai.GatherMin={}, GatherMax={} — требуется Min <= Max",
                ai.gather_min, ai.gather_max
            ));
        }
        if ai.min_group_size > ai.max_group_ships {
            return Err(format!(
                "MVRules.txt, Ai.MinGroupSize={}, MaxGroupShips={} — требуется Min <= Max",
                ai.min_group_size, ai.max_group_ships
            ));
        }
        self.combat.visit(f)?;
        let c = &self.combat;
        for (field, min, max) in [
            ("Missile", c.missile_min, c.missile_max),
            ("Destruct", c.destruct_min, c.destruct_max),
        ] {
            if min > max {
                return Err(format!(
                    "MVRules.txt, Combat.{field}Min={min}, {field}Max={max} — требуется Min <= Max"
                ));
            }
        }
        let m = &mut self.economy.market;
        m.visit(f)?;
        for (key, min, max) in [
            ("Planet", m.planet_min, m.planet_max),
            ("Price", m.price_min, m.price_max),
            ("Station", m.station_min, m.station_max),
            ("Stock", m.stock_min, m.stock_max),
        ] {
            if min > max {
                return Err(format!(
                    "MVRules.txt, Market.{key}Min={min} превышает {key}Max={max}, требуется Min <= Max"
                ));
            }
        }
        for (key, t, a) in [
            ("Price", m.price_toward, m.price_away),
            ("Stock", m.stock_toward, m.stock_away),
        ] {
            if t >= a {
                return Err(format!(
                    "MVRules.txt, Market.{key}Toward={t}, {key}Away={a} — требуется Toward < Away"
                ));
            }
        }
        Ok(())
    }
}

impl Economy {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Economy");
        for (i, v) in self.weapon_level.iter_mut().enumerate() {
            f.key(
                &format!("Weapon{}Level", i + 1),
                v,
                1,
                9,
                "Уровень по виду в магазине",
            )?;
            for (row, name) in ["Race", "Pirate"].into_iter().enumerate() {
                let cap = crate::ai::shop::WEAPON_SPECIALS[row][i];
                if cap > 0 {
                    f.key(
                        &format!("Weapon{}{name}Variants", i + 1),
                        &mut self.variants[row][i],
                        0,
                        cap,
                        "Число доступных особых модулей из списка",
                    )?;
                }
            }
        }
        for (name, values) in ["Planet", "Science", "Centre", "Station"]
            .into_iter()
            .zip(&mut self.upgrade)
        {
            let key = |i: usize| format!("{name}Upgrade{i}");
            for i in 0..values.len() {
                f.key(
                    &key(i),
                    &mut values[i],
                    -1,
                    100,
                    "Верхняя граница броска улучшения, −1 исключает ступень",
                )?;
                if values[i] != -1 {
                    for j in 0..i {
                        f.ordered(&key(j), values[j], &key(i), values[i])?;
                    }
                }
            }
        }
        for (i, v) in self.hull_factor.iter_mut().enumerate() {
            f.key(
                &format!("HullFactor{}", i + 1),
                v,
                0.1,
                10.0,
                "Множитель предела размера корпуса",
            )?;
        }
        for (i, k) in self.owner_price.iter_mut().enumerate() {
            f.key(
                &format!("OwnerPrice{i}"),
                k,
                0.001,
                10.0,
                "Множитель цены по владельцу",
            )?;
            f.key(
                &format!("Durability{i}"),
                &mut self.durability[i],
                0.001,
                10.0,
                "Стойкость предметов по владельцу",
            )?;
            f.key(
                &format!("TradeFactor{i}"),
                &mut self.trade_factor[i],
                0.0,
                100.0,
                "Множитель торгового опыта по товару",
            )?;
        }
        for (name, (share, limit)) in ["Mini", "Small", "Average", "Big", "Huge"]
            .into_iter()
            .zip(&mut self.money)
        {
            f.key(
                &format!("Money{name}Share"),
                share,
                0.000001,
                1.0,
                "Доля среднего капитала",
            )?;
            f.key(
                &format!("Money{name}Limit"),
                limit,
                1,
                100000000,
                "Порог суммы",
            )?;
        }
        f.key(
            "Excess",
            &mut self.excess,
            0.0,
            1.0,
            "Доля превышения порога суммы",
        )?;
        f.key(
            "SmugglePoint",
            &mut self.smuggle_point,
            1,
            100000000,
            "Доход от контрабанды на очко",
        )?;
        f.key(
            "TradeStep",
            &mut self.trade_step,
            0,
            100,
            "Активность за прибыль",
        )?;
        f.key(
            "TradeGain",
            &mut self.trade_gain,
            0.0,
            1.0,
            "База опыта за торговлю",
        )?;
        f.key(
            "TradeThreshold",
            &mut self.trade_threshold,
            0,
            100,
            "Порог карьеры торговца",
        )?;
        for (i, n) in self.need_general.iter_mut().enumerate() {
            f.key(
                &format!("GeneralFor{i}"),
                n,
                1,
                8,
                "Нужный общий уровень для изобретения",
            )?;
        }
        if self.need_general[7] != 1 {
            return Err(
                "Economy.GeneralFor7 должен быть равен 1 для развития общего уровня".into(),
            );
        }
        f.key(
            "SelectionStep",
            &mut self.selection_step,
            0.025,
            1.0,
            "Начальный шанс и шаг выбора изобретения за круг",
        )?;
        for (i, k) in self.squeeze.iter_mut().enumerate() {
            f.key(
                &format!("Squeeze{i}"),
                k,
                -0.5,
                1.0,
                "Сжатие цен при сложности 0…3, индекс 4 — шаг",
            )?;
        }
        for (i, k) in self.duration.iter_mut().enumerate() {
            f.key(
                &format!("Duration{i}"),
                k,
                if i == 4 { 0.0 } else { 0.1 },
                10.0,
                "Множитель длительности при сложности 0…3, индекс 4 — шаг",
            )?;
        }
        for (i, k) in self.technology.iter_mut().enumerate() {
            f.key(
                &format!("Technology{i}"),
                k,
                0.01,
                10.0,
                "Рост техники по уровням сложности 0…3, далее геометрически",
            )?;
        }
        f.ordered(
            "Technology3",
            self.technology[3],
            "Technology2",
            self.technology[2],
        )?;
        for (k, (stock, min, mid, max)) in self.base.iter_mut().enumerate() {
            f.key(
                &format!("Goods{k}Stock"),
                stock,
                1.,
                10000.,
                "Базовый запас",
            )?;
            for (field, v) in [("Min", &mut *min), ("Mid", &mut *mid), ("Max", &mut *max)] {
                f.key(
                    &format!("Goods{k}{field}"),
                    v,
                    1.,
                    100000.,
                    "Граница базовой цены",
                )?;
            }
            if !(*min < *mid && *mid < *max) {
                return Err(format!(
                    "MVRules.txt, Economy.Goods{k}Min={min}, Mid={mid}, Max={max} — ожидается Min < Mid < Max"
                ));
            }
            for (e, v) in self.economy[k].iter_mut().enumerate() {
                f.key(
                    &format!("Goods{k}Economy{e}"),
                    v,
                    0.01,
                    10.,
                    "Множитель типа экономики",
                )?;
            }
            f.key(
                &format!("Goods{k}Pirate"),
                &mut self.pirate[k],
                0.01,
                10.,
                "Множитель пиратов",
            )?;
        }
        for (name, table, section) in [
            ("Race", self.race.as_mut_slice(), ""),
            ("Government", self.government.as_mut_slice(), ""),
            ("Station", self.station.as_mut_slice(), ""),
        ] {
            for (i, row) in table.iter_mut().enumerate() {
                for (k, (price, stock)) in row.iter_mut().enumerate() {
                    f.key(
                        &format!("{name}{i}Goods{k}Price"),
                        price,
                        0.01,
                        10.,
                        &format!("Множитель цены, {section}"),
                    )?;
                    f.key(
                        &format!("{name}{i}Goods{k}Stock"),
                        stock,
                        0.01,
                        10.,
                        &format!("Множитель запаса, {section}"),
                    )?;
                }
            }
        }
        for (i, v) in self.revolution_chance.iter_mut().enumerate() {
            f.key(
                &format!("RevolutionChance{i}"),
                v,
                0.,
                1.,
                "Вероятность революции",
            )?;
            for (j, t) in self.revolution_threshold[i].iter_mut().enumerate() {
                f.key(
                    &format!("RevolutionRace{i}Government{j}"),
                    t,
                    0,
                    100,
                    "Порог правительства",
                )?;
            }
        }
        for (i, v) in self.tech_race.iter_mut().enumerate() {
            f.key(
                &format!("TechRace{i}"),
                v,
                0.,
                10.,
                "Темп исследований расы",
            )?;
        }
        for (i, v) in self.tech_economy.iter_mut().enumerate() {
            f.key(
                &format!("TechEconomy{i}"),
                v,
                0.,
                10.,
                "Темп исследований экономики",
            )?;
        }
        Ok(())
    }
}

// Одна строка правила задаёт и хранение, и умолчание, и чтение, и вывод образца.
macro_rules! parameters {
    ($group:ident { $($(#[$attr:meta])* $name:ident : $ty:ty = $default:expr, $lo:expr, $hi:expr, $key:literal, $desc:literal;)* }) => {
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct $group {
            $($(#[$attr])* #[doc=$desc] pub $name:$ty,)*
        }
        impl Default for $group {
            fn default()->Self { Self {$($name:$default,)*} }
        }
        impl $group {
            fn visit(&mut self,f:&mut Fields)->Result<(),String> {
                f.group(stringify!($group));
                $(f.key($key,&mut self.$name,$lo,$hi,$desc)?;)*
                Ok(())
            }
        }
    };
}
parameters! {
    Market {
        series_start: f64 = 2.0, 0.0, 100.0, "SeriesStart", "Начало шкалы серии";
        series_span: f64 = 6.0, 0.001, 1000.0, "SeriesSpan", "Ширина шкалы серии";
        series_year: f64 = 80.0, 0.0, 10000000.0, "SeriesYear", "Предел года серии";
        series_spread: i32 = 20, 0, 10000, "SeriesSpread", "Разброс года серии";
        planet_min: f64 = 60.0, 0.0, 10000000.0, "PlanetMin", "Нижний размер планеты";
        planet_max: f64 = 100.0, 0.0, 10000000.0, "PlanetMax", "Верхний размер планеты";
        checks: i32 = 40, 1, 10000, "Checks", "Попытки выбора изобретения";
        threshold: f32 = 100.0, 1.0, 10000.0, "Threshold", "Порог открытия";
        nearby: usize = 10, 1, 100, "Nearby", "Соседние звёзды";
        score: i32 = 2, 0, 10000, "Score", "Оценка союзной системы";
        scarcity_div: i32 = 10, 1, 10000, "ScarcityDiv", "Остаток при дефиците, делитель";
        event_sale: f64 = 0.98, 0.0, 1.0, "EventSale", "Доля закупки при событии";
        surplus_div: i32 = 5, 1, 10000, "SurplusDiv", "Прирост при избытке, делитель";
        surplus_max: i32 = 3, 1, 20, "SurplusMax", "Предел запасов при избытке";
        small_size: f64 = 60.0, 1.0, 79.0, "SmallSize", "Размер малой планеты для запасов";
        large_size: f64 = 100.0, 80.0, 1000.0, "LargeSize", "Размер крупной планеты для запасов";
        small_stock: f64 = 0.5, 0.0, 10.0, "SmallStock", "Запас малой планеты";
        large_stock: f64 = 1.5, 0.0, 10.0, "LargeStock", "Запас крупной планеты";
        price_floor_div: i32 = 2, 1, 100, "PriceFloorDiv", "Делитель нижней границы цены";
        price_ceiling: i32 = 2, 1, 10, "PriceCeiling", "Множитель верхней границы цены";
        empty: f64 = 0.1, 0.0, 0.99, "Empty", "Порог дефицита от цели";
        full: f64 = 3.0, 1.01, 100.0, "Full", "Порог избытка от цели";
        minimum: i32 = 2, 1, 10000, "Minimum", "Минимальная цена продажи";
        full_buy: f64 = 2.2, 1.01, 100.0, "FullBuy", "Полный запас планеты для закупки";
        sale_div: i32 = 2, 2, 100, "SaleDiv", "Делитель для нижней границы закупки";
        base_empty: f64 = 0.3, 0.0, 0.99, "BaseEmpty", "Порог дефицита базы";
        base_full: f64 = 2.0, 1.01, 100.0, "BaseFull", "Порог избытка базы";
        base_full_buy: f64 = 2.0, 1.01, 100.0, "BaseFullBuy", "Полный запас базы для закупки";
        repair_cycle: i32 = 60, 1, 10000, "RepairCycle", "Среднее время до обслуживания станции";
        probe_cycle: i32 = 17, 1, 10000, "ProbeCycle", "Среднее время до нового предложения зонда";
        pirate_dominance: i32 = 2, 1, 10000, "PirateDominance", "Множитель перевеса пиратов";
        pirate_low: i32 = 10, 0, 100, "PirateLow", "Доля пиратов для первого штрафа";
        pirate_strong: i32 = 4, 1, 10000, "PirateStrong", "Множитель сильного перевеса";
        pirate_high: i32 = 20, 0, 100, "PirateHigh", "Доля пиратов для второго штрафа";
        seed_change: f64 = 0.01, 0.0, 1.0, "SeedChange", "Шанс смены зерна планеты";
        price_min: f64 = 0.005, 0.0, 0.5, "PriceMin", "Минимальный шаг цены планеты";
        price_max: f64 = 0.008, 0.0, 0.5, "PriceMax", "Максимальный шаг цены планеты";
        station_min: f64 = 0.0035, 0.0, 0.5, "StationMin", "Минимальный шаг цены станции";
        station_max: f64 = 0.006, 0.0, 0.5, "StationMax", "Максимальный шаг цены станции";
        stock_min: f64 = 0.0025, 0.0, 0.5, "StockMin", "Минимальный шаг запаса";
        stock_max: f64 = 0.005, 0.0, 0.5, "StockMax", "Максимальный шаг запаса";
        price_toward: i32 = 70, 0, 100, "PriceToward", "Процент шага цены к цели";
        price_away: i32 = 91, 1, 101, "PriceAway", "Нижняя граница броска цены от цели";
        stock_toward: i32 = 20, 0, 100, "StockToward", "Процент шага запаса к цели";
        stock_away: i32 = 96, 1, 101, "StockAway", "Нижняя граница броска запаса от цели";
        shortage: f64 = 0.8, 0.05, 1.0, "Shortage", "Делитель цены при нехватке";
        excess: f64 = 1.2, 1.0, 5.0, "Excess", "Делитель цены при избытке";
        buy_normal: f64 = 0.99, 0.0, 1.0, "BuyNormal", "Доля закупки при нормальном запасе";
        buy_full: f64 = 0.5, 0.0, 1.0, "BuyFull", "Доля закупки при избытке";
        station_shortage: f64 = 0.8, 0.05, 1.0, "StationShortage", "Делитель цены при нехватке на базе";
        station_excess: f64 = 1.2, 1.0, 5.0, "StationExcess", "Делитель цены при избытке на базе";
        station_buy: f64 = 0.9, 0.0, 1.0, "StationBuy", "Доля закупки при нормальном запасе базы";
        station_full: f64 = 0.7, 0.0, 1.0, "StationFull", "Доля закупки при избытке на базе";
        initial_sale: f64 = 0.98, 0.0, 1.0, "InitialSale", "Доля закупки новой станции";
        event_days: f64 = 30.0, 1.0, 255.0, "EventDays", "Базовая длительность события";
        event_period: i64 = 30, 1, 10000, "EventPeriod", "Интервал проверки событий";
        event_gap: i32 = 30, 0, 10000, "EventGap", "Минимум дней без игрока";
        event_limit: usize = 9, 0, 1000, "EventLimit", "Предел видимых новостей";
        event_chance: u32 = 4, 0, 101, "EventChance", "Порог выбора ветви из 101";
        tech_small: f64 = 0.7, 0.0, 10.0, "TechSmall", "Темп исследований малой планеты";
        tech_large: f64 = 1.3, 0.0, 10.0, "TechLarge", "Темп исследований крупной планеты";
        faction_tech: f64 = 0.7, 0.0, 1.0, "FactionTech", "Вероятность исследований фракции";
        dom_tech: f64 = 0.7, 0.0, 1.0, "DomTech", "Вероятность исследований доминаторов";
        dom_shop: f64 = 0.2, 0.0, 1.0, "DomShop", "Вероятность проверки магазина доминаторов";
        pirate_tech: f64 = 0.85, 0.0, 1.0, "PirateTech", "Вероятность исследований пиратов";
        pirate_change: f64 = 0.2, 0.0, 1.0, "PirateChange", "Вероятность смены правительства";
        pirate_shop: f64 = 0.5, 0.0, 1.0, "PirateShop", "Вероятность проверки магазина пиратской планеты";
        small_pop: f64 = 100000.0, 1.0, 100000000.0, "SmallPop", "Порог роста малой планеты";
        large_pop: f64 = 1000000.0, 1.0, 100000000.0, "LargePop", "Порог роста крупной планеты";
        growth: f64 = 0.02, 0.0, 1.0, "Growth", "Относительный прирост до порога";
        growth_above: u32 = 300, 0, 1000000, "GrowthAbove", "Прирост выше порога";
        income: f64 = 0.001, 0.0, 1.0, "Income", "Суточный доход на жителя";
    }
}

parameters! {
    Combat {
        range_squared: f64 = 1.3, 0.01, 10.0, "RangeSquared", "Множитель квадрата дальности выстрела";
        weapon_wear: f64 = 2.0, 0.0, 100.0, "WeaponWear", "Износ при выстреле";
        weapon_skill: f64 = 0.2, 0.0, 10.0, "WeaponSkill", "Делитель износа за уровень техники стрелка";
        chain_factor: f64 = 3.0, 0.01, 50.0, "ChainFactor", "Сужение области цепного удара";
        explosion_mass: f64 = 0.1, 0.0, 10.0, "ExplosionMass", "Урон от массы при взрыве";
        blazer_aura: f64 = 1.25, 0.0, 10.0, "BlazerAura", "Аура Бертора для Блазера";
        keller_aura: f64 = 0.8, 0.0, 10.0, "KellerAura", "Аура Бертора для Келлера";
        shield_share: f64 = 0.5, 0.0, 1.0, "ShieldShare", "Доля защиты импульсного щита";
        direct_bonus: f64 = 1.15, 0.0, 10.0, "DirectBonus", "Прямое попадание при признаке 13";
        damaged_bonus: f64 = 0.33, 0.0, 10.0, "DamagedBonus", "Добавка от повреждения при признаке 14";
        energy_block: f64 = 0.3, 0.0, 1.0, "EnergyBlock", "Вероятность защиты от энергии";
        missile_min: f64 = 0.1, 0.0, 10.0, "MissileMin", "Минимальная защита от ракеты";
        missile_max: f64 = 0.4, 0.0, 10.0, "MissileMax", "Максимальная защита от ракеты";
        low_damage: f64 = 0.5, 0.0, 1.0, "LowDamage", "Вероятность единицы при малом уроне";
        boss_days: u16 = 20, 0, 65535, "BossDays", "Порог суток без игрока у босса";
        boss_defense: f64 = 0.5, 0.0, 10.0, "BossDefense", "Множитель урона боссу без игрока";
        boss_attack: f64 = 2.0, 0.0, 10.0, "BossAttack", "Множитель урона от босса";
        boss_level0: f64 = 0.7, 0.0, 10.0, "BossLevel0", "Нижняя точка силы босса";
        boss_level8: f64 = 1.0, 0.0, 10.0, "BossLevel8", "Сила босса на уровне 8";
        boss_level16: f64 = 1.2, 0.0, 10.0, "BossLevel16", "Сила босса на уровне 16";
        boss_level24: f64 = 1.5, 0.0, 10.0, "BossLevel24", "Сила босса на уровне 24";
        wear_low: f64 = 0.05, 0.0, 1.0, "WearLow", "Износ при слабом попадании";
        wear_high: f64 = 0.15, 0.0, 1.0, "WearHigh", "Износ при сильном попадании";
        wear_threshold: f64 = 0.1, 0.001, 1.0, "WearThreshold", "Доля размера корпуса для сильного попадания";
        destruct_min: f64 = 5.0, 0.0, 100.0, "DestructMin", "Нижний предел добавочного износа";
        destruct_max: f64 = 15.0, 0.0, 100.0, "DestructMax", "Верхний предел добавочного износа";
        destruct_scale: f64 = 0.1, 0.0, 10.0, "DestructScale", "Доля добавочного износа";
        block_weapon: f64 = 0.1, 0.0, 10.0, "BlockWeapon", "Блокировка орудия";
        block_droid: f64 = 0.1, 0.0, 10.0, "BlockDroid", "Блокировка дроида";
        shock: f64 = 0.2, 0.0, 10.0, "Shock", "Шок от урона";
        dom_shock: f64 = 0.12, 0.0, 10.0, "DomShock", "Шок доминатора от урона";
        acid: f64 = 1.0, 0.0, 10.0, "Acid", "Сила кислоты";
        dom_acid: f64 = 0.66, 0.0, 10.0, "DomAcid", "Сила кислоты для доминатора";
        magnet_base: f64 = 0.1, 0.0, 10.0, "MagnetBase", "Основа магнита";
        magnet_rate: f64 = 0.05, 0.0, 10.0, "MagnetRate", "Сила магнита по урону";
        dom_magnet_base: f64 = 0.07, 0.0, 10.0, "DomMagnetBase", "Основа магнита для доминатора";
        dom_magnet_rate: f64 = 0.075, 0.0, 10.0, "DomMagnetRate", "Сила магнита по урону для доминатора";
    }
}

parameters! {
    Death {
        fine_percent: f64 = 30.0, 0.0, 1000.0, "FinePercent", "Штраф за гибель, процент цены надетого снаряжения";
        wear: f64 = 20.0, 0.0, 100.0, "Wear", "Износ надетого снаряжения после штрафа, процент";
        capsule_size: i32 = 5, 1, 1000, "CapsuleSize", "Вес спасательной капсулы";
    }
}

parameters! {
    Ai {
        group_lifetime: u32 = 150, 1, 100000, "GroupLifetime", "Срок существования группы";
        max_groups: usize = 2, 0, 256, "MaxGroups", "Верхний предел групп";
        operations_from_day: u32 = 300, 0, 1000000, "OperationsFromDay", "Первый день плановых операций";
        min_group_size: usize = 5, 1, 500, "MinGroupSize", "Минимальное число военных";
        max_group_ships: usize = 30, 1, 500, "MaxGroupShips", "Порог окончания набора";
        war_limit: i32 = -5, -1000, 1000, "WarLimit", "Порог войны для создания группы";
        gather_max_distance: i64 = 28, 0, 100000, "GatherMaxDistance", "Максимальное расстояние до звезды сбора";
        shortage: usize = 5, 0, 500, "Shortage", "Порог нехватки звёзд коалиции";
        interval0: f64 = 25.0, 1.0, 10000.0, "Interval0", "Интервал операций на уровне 0";
        interval8: f64 = 30.0, 1.0, 10000.0, "Interval8", "Интервал операций на уровне 8";
        interval16: f64 = 50.0, 1.0, 10000.0, "Interval16", "Интервал операций на уровне 16";
        interval24: f64 = 80.0, 1.0, 10000.0, "Interval24", "Интервал операций на уровне 24";
        control_share: f64 = 0.9, 0.0, 1.0, "ControlShare", "Доля коалиции для проверки отмены";
        cancel_first: i32 = 3, -1000, 1000, "CancelFirst", "Первый порог отмены";
        cancel_second: i32 = 5, -1000, 1000, "CancelSecond", "Второй порог отмены";
        cancel_chance: f64 = 0.5, 0.0, 1.0, "CancelChance", "Первая вероятность отмены";
        cancel_extra: f64 = 0.8, 0.0, 1.0, "CancelExtra", "Вторая вероятность отмены";
        gather_min: i32 = 45, 1, 10000, "GatherMin", "Минимальный срок ожидания";
        gather_max: i32 = 55, 1, 10000, "GatherMax", "Максимальный срок ожидания";
        emergency_roll: i32 = 700, 1, 1000000, "EmergencyRoll", "Верхний предел броска аварийного набора";
        weight_low: f64 = 10.0, 0.01, 100.0, "WeightLow", "Вес пиратов при минимальной сложности";
        weight_normal: f64 = 5.0, 0.01, 100.0, "WeightNormal", "Вес пиратов на втором уровне сложности";
        weight_hard: f64 = 2.5, 0.01, 100.0, "WeightHard", "Вес пиратов на третьем уровне сложности";
        weight_max: f64 = 1.8, 0.01, 100.0, "WeightMax", "Вес пиратов на четвёртом уровне сложности";
        war_ratio1: f64 = 0.8, 0.0, 10.0, "WarRatio1", "Первая граница отношения сил";
        war_ratio2: f64 = 0.66, 0.0, 10.0, "WarRatio2", "Вторая граница отношения сил";
        war_ratio3: f64 = 0.5, 0.0, 10.0, "WarRatio3", "Третья граница отношения сил";
        war_chance1: i32 = 3, 0, 1000, "WarChance1", "Первый порог из тысячи";
        war_chance2: i32 = 10, 0, 1000, "WarChance2", "Второй порог из тысячи";
        war_chance3: i32 = 30, 0, 1000, "WarChance3", "Третий порог из тысячи";
        raid_base: f64 = 5.0, 0.0, 1000.0, "RaidBase", "Основа вероятности набега";
        raid_limit: f64 = 15.0, 1.0, 1000.0, "RaidLimit", "Ограничение доли пиратских звёзд";
        raid_level: f64 = 5.0, 0.0, 100.0, "RaidLevel", "Прирост предела при повышении уровня";
        raid_war: f64 = 0.3, 0.0, 10.0, "RaidWar", "Множитель набега при перевесе пиратов";
        raid_superior: f64 = 0.5, 0.0, 1.0, "RaidSuperior", "Выбор действия при перевесе сил";
        raid_exception: i32 = 5, 0, 100, "RaidException", "Шанс исключения при поиске цели";
        presence_roll: i32 = 60, 1, 10000, "PresenceRoll", "Верхний предел броска на присутствие";
        base_threshold: i32 = 70, 0, 100, "BaseThreshold", "Порог выступления базы";
    }
}

parameters! {
    Quests {
        delivery_base: i64 = 40, 1, 100000, "DeliveryBase", "Срок доставки без перелёта";
        delivery_days: i64 = 15, 1, 10000, "DeliveryDays", "Сутки доставки за участок";
        delivery_step: i64 = 20, 1, 10000, "DeliveryStep", "Единицы расстояния в участке доставки";
        health_term: f64 = 1.5, 0.01, 10.0, "HealthTerm", "Множитель срока по эффекту 24";
        guard_base: i32 = 50, 1, 100000, "GuardBase", "Срок защиты";
        guard_spread: i32 = 10, 0, 10000, "GuardSpread", "Разброс срока защиты";
        kill_base: i64 = 80, 1, 100000, "KillBase", "Базовый срок преследования";
        kill_extra: f64 = 30.0, 0.0, 10000.0, "KillExtra", "Добавка срока по капиталу";
        kill_low: f64 = 0.8, 0.01, 10.0, "KillLow", "Нижний множитель награды за преследование";
        kill_high: f64 = 1.2, 0.01, 10.0, "KillHigh", "Верхний множитель награды за преследование";
        quest_days: f64 = 15.0, 1.0, 10000.0, "QuestDays", "Сутки за участок пути к текстовому квесту";
        quest_distance: i64 = 20, 1, 10000, "QuestDistance", "Длина участка пути к квесту";
        quest_base: f64 = 50.0, 1.0, 100000.0, "QuestBase", "Базовый срок квеста";
        quest_return: f64 = 2.0, 1.0, 10.0, "QuestReturn", "Множитель пути с возвратом";
        quest_hard: f64 = 2.1, 0.01, 10.0, "QuestHard", "Множитель награды за сложный квест";
        bargain_money: f64 = 0.3, 0.0, 1.0, "BargainMoney", "Шаг торга за деньги";
        bargain_days: f64 = 0.5, 0.0, 1.0, "BargainDays", "Шаг торга за срок";
        charm: f64 = 0.1, 0.0, 1.0, "Charm", "Надбавка за уровень обаяния";
        health_min: f64 = 1.3, 0.01, 10.0, "HealthMin", "Нижний множитель по эффекту 23";
        health_max: f64 = 2.3, 0.01, 10.0, "HealthMax", "Верхний множитель по эффекту 23";
        payment_step: i64 = 100, 1, 10000, "PaymentStep", "Шаг округления оплаты";
        experience_step: i64 = 10, 1, 10000, "ExperienceStep", "Шаг округления опыта";
        experience_high: f64 = 2.0, 0.01, 10.0, "ExperienceHigh", "Рост опыта на высоком уровне";
        experience_min: f64 = 0.7, 0.01, 10.0, "ExperienceMin", "Нижний множитель опыта";
        experience_max: f64 = 1.5, 0.01, 10.0, "ExperienceMax", "Верхний множитель опыта";
        relation: i32 = 70, 0, 100, "Relation", "Минимум отношения после сдачи";
        pirate_hostile: u8 = 20, 0, 100, "PirateHostile", "От враждебности на главной пиратской";
        pirate_bad: u8 = 45, 0, 100, "PirateBad", "От плохих отношений";
        pirate_normal: u8 = 70, 0, 100, "PirateNormal", "От нормальных отношений";
        pirate_good: u8 = 90, 0, 100, "PirateGood", "От хороших отношений";
    }
}

parameters! {
    Rewards {
        none_low: f64 = 0.1, 0.0, 1.0, "NoneLow", "Отказ в награде на низком уровне";
        none_high: f64 = 0.5, 0.0, 1.0, "NoneHigh", "Отказ в награде на высоком уровне";
        orders_limit: f64 = 15.0, 1.0, 1000.0, "OrdersLimit", "Верхний порог числа орденов";
        robot_limit: f64 = 25.0, 1.0, 1000.0, "RobotLimit", "Порог числа орденов в планетарном бою";
        orders_high: f64 = 80.0, 0.0, 1000.0, "OrdersHigh", "Начальный вес орденов";
        orders_low: f64 = 10.0, 0.0, 1000.0, "OrdersLow", "Конечный вес орденов";
        program_limit: f64 = 10.0, 1.0, 1000.0, "ProgramLimit", "Порог числа программ";
        program_high: f64 = 80.0, 0.0, 1000.0, "ProgramHigh", "Начальный вес программ";
        program_low: f64 = 10.0, 0.0, 1000.0, "ProgramLow", "Конечный вес программ";
        robot_program: f64 = 1.0, 0.0, 1000.0, "RobotProgram", "Вес программ без коммуникатора в планетарном бою";
        quest_art_high: f64 = 80.0, 0.0, 1000.0, "QuestArtHigh", "Начальный вес артефактов за задание";
        quest_art_low: f64 = 10.0, 0.0, 1000.0, "QuestArtLow", "Конечный вес артефактов за задание";
        robot_art_high: f64 = 40.0, 0.0, 1000.0, "RobotArtHigh", "Начальный вес артефактов за бой";
        robot_art_low: f64 = 5.0, 0.0, 1000.0, "RobotArtLow", "Конечный вес артефактов за бой";
        ceremony_art_high: f64 = 80.0, 0.0, 1000.0, "CeremonyArtHigh", "Начальный вес артефактов за освобождение";
        ceremony_art_low: f64 = 10.0, 0.0, 1000.0, "CeremonyArtLow", "Конечный вес артефактов за освобождение";
        module_min: i32 = 10, 0, 1000, "ModuleMin", "Минимальный вес модуля";
        module_max: i32 = 90, 0, 1000, "ModuleMax", "Максимальный вес модуля";
        robot_module_min: i32 = 40, 0, 1000, "RobotModuleMin", "Минимальный вес модуля за бой";
        robot_module_max: i32 = 95, 0, 1000, "RobotModuleMax", "Максимальный вес модуля за бой";
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShipTrade {
    pub slot_pirate: [f64; 8],
    pub slot_trader: [f64; 8],
    pub slot_ranger: [[f64; 8]; 3],
    pub slot_warrior: [f64; 8],
    pub slot_base: [f64; 8],
    pub skill_base: [f64; 6],
    pub skill_pirate: [f64; 6],
    pub skill_trader: [f64; 6],
    pub skill_ranger: [[f64; 6]; 3],
    pub skill_warrior: [f64; 6],
    pub skill_station: [f64; 6],
    pub race_skill: [[f64; 6]; 5],
    pub station_noise: i32,
    pub health_skills: [(usize, [i32; 6]); 21],
}
impl Default for ShipTrade {
    fn default() -> Self {
        Self {
            slot_pirate: crate::ai::buy::SLOT_PIRATE,
            slot_trader: crate::ai::buy::SLOT_TRADER,
            slot_ranger: crate::ai::buy::SLOT_RANGER,
            slot_warrior: crate::ai::buy::SLOT_WARRIOR,
            slot_base: crate::ai::buy::SLOT_BASE,
            skill_base: crate::ai::buy::SKILL_BASE,
            skill_pirate: crate::ai::buy::SKILL_PIRATE,
            skill_trader: crate::ai::buy::SKILL_TRADER,
            skill_ranger: crate::ai::buy::SKILL_RANGER,
            skill_warrior: crate::ai::buy::SKILL_WARRIOR,
            skill_station: crate::ai::buy::SKILL_STATION,
            race_skill: crate::ai::buy::RACE_SKILL,
            station_noise: crate::ai::buy::STATION_NOISE,
            health_skills: crate::ai::buy::HEALTH_SKILLS,
        }
    }
}
impl ShipTrade {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("ShipTrade");
        for (i, value) in self.slot_pirate.iter_mut().enumerate() {
            f.key(
                &format!("SlotPirate{i}"),
                value,
                0.0,
                5000.0,
                "Вес слота при покупке",
            )?;
        }
        for (i, value) in self.slot_trader.iter_mut().enumerate() {
            f.key(
                &format!("SlotTrader{i}"),
                value,
                0.0,
                5000.0,
                "Вес слота при покупке",
            )?;
        }
        for (i, row) in self.slot_ranger.iter_mut().enumerate() {
            for (j, value) in row.iter_mut().enumerate() {
                f.key(
                    &format!("SlotRanger{i}_{j}"),
                    value,
                    0.0,
                    5000.0,
                    "Вес слота при покупке",
                )?;
            }
        }
        for (i, value) in self.slot_warrior.iter_mut().enumerate() {
            f.key(
                &format!("SlotWarrior{i}"),
                value,
                0.0,
                5000.0,
                "Вес слота при покупке",
            )?;
        }
        for (i, value) in self.slot_base.iter_mut().enumerate() {
            f.key(
                &format!("SlotBase{i}"),
                value,
                0.0,
                5000.0,
                "Вес слота при покупке",
            )?;
        }
        for (i, value) in self.skill_base.iter_mut().enumerate() {
            f.key(&format!("SkillBase{i}"), value, 0.0, 2000.0, "Вес навыка")?;
        }
        for (i, value) in self.skill_pirate.iter_mut().enumerate() {
            f.key(&format!("SkillPirate{i}"), value, 0.0, 2000.0, "Вес навыка")?;
        }
        for (i, value) in self.skill_trader.iter_mut().enumerate() {
            f.key(&format!("SkillTrader{i}"), value, 0.0, 2000.0, "Вес навыка")?;
        }
        for (i, row) in self.skill_ranger.iter_mut().enumerate() {
            for (j, value) in row.iter_mut().enumerate() {
                f.key(
                    &format!("SkillRanger{i}_{j}"),
                    value,
                    0.0,
                    2000.0,
                    "Вес навыка",
                )?;
            }
        }
        for (i, value) in self.skill_warrior.iter_mut().enumerate() {
            f.key(
                &format!("SkillWarrior{i}"),
                value,
                0.0,
                2000.0,
                "Вес навыка",
            )?;
        }
        for (i, value) in self.skill_station.iter_mut().enumerate() {
            f.key(
                &format!("SkillStation{i}"),
                value,
                0.0,
                2000.0,
                "Вес навыка",
            )?;
        }
        for (i, row) in self.race_skill.iter_mut().enumerate() {
            for (j, value) in row.iter_mut().enumerate() {
                f.key(
                    &format!("RaceSkill{i}_{j}"),
                    value,
                    0.0,
                    10.0,
                    "Множитель навыка по расе",
                )?;
            }
        }
        f.key(
            "StationNoise",
            &mut self.station_noise,
            0,
            100,
            "Шум решения станции",
        )?;
        for (id, row) in &mut self.health_skills {
            for (j, value) in row.iter_mut().enumerate() {
                f.key(
                    &format!("HealthSkills{id}_{j}"),
                    value,
                    -10,
                    10,
                    "Сдвиг навыка по состоянию",
                )?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StationShop {
    pub station_quota: [[u8; 9]; 8],
    pub gear_bonus: [[i32; 7]; 8],
    pub weapon_bonus: [i32; 8],
}
impl Default for StationShop {
    fn default() -> Self {
        Self {
            station_quota: crate::ai::station_shop::STATION_QUOTA,
            gear_bonus: crate::ai::station_shop::GEAR_BONUS,
            weapon_bonus: crate::ai::station_shop::WEAPON_BONUS,
        }
    }
}
impl StationShop {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("StationShop");
        for (i, row) in self.station_quota.iter_mut().enumerate() {
            for (j, value) in row.iter_mut().enumerate() {
                f.key(
                    &format!("StationQuota{i}_{j}"),
                    value,
                    1,
                    20,
                    "Квота предложений станции",
                )?;
            }
        }
        for (i, row) in self.gear_bonus.iter_mut().enumerate() {
            for (j, value) in row.iter_mut().enumerate() {
                f.key(
                    &format!("GearBonus{i}_{j}"),
                    value,
                    0,
                    5,
                    "Надбавка к уровню оборудования",
                )?;
            }
        }
        for (i, value) in self.weapon_bonus.iter_mut().enumerate() {
            f.key(
                &format!("WeaponBonus{i}"),
                value,
                0,
                5,
                "Надбавка к уровню орудия",
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Birth {
    pub pirate_rel: [f64; 5],
    pub dominator_money: [f64; 7],
    pub dominator_nodes: [f64; 7],
    pub skills_cost: f64,
}
impl Default for Birth {
    fn default() -> Self {
        Self {
            pirate_rel: crate::birth::PIRATE_REL,
            dominator_money: crate::birth::DOMINATOR_MONEY,
            dominator_nodes: crate::birth::DOMINATOR_NODES,
            skills_cost: crate::birth::SKILLS_COST,
        }
    }
}
impl Birth {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Birth");
        for (i, value) in self.pirate_rel.iter_mut().enumerate() {
            f.key(
                &format!("PirateRel{i}"),
                value,
                0.0,
                10.0,
                "Склонность к пиратству по расам",
            )?;
        }
        for (i, value) in self.dominator_money.iter_mut().enumerate() {
            f.key(
                &format!("DominatorMoney{i}"),
                value,
                0.0,
                10.0,
                "Доля капитала доминатора",
            )?;
        }
        for (i, value) in self.dominator_nodes.iter_mut().enumerate() {
            f.key(
                &format!("DominatorNodes{i}"),
                value,
                0.0,
                10000.0,
                "Средняя сумма узлов",
            )?;
        }
        f.key(
            "SkillsCost",
            &mut self.skills_cost,
            100.0,
            10000000.0,
            "Бюджет навыков",
        )?;
        Ok(())
    }
}

parameters! {
    Weekly {
        pop_min: f64 = 100000.0, 0.0, 10000000.0, "PopMin", "Население малой планеты";
        pop_max: f64 = 1000000.0, 0.0, 10000000.0, "PopMax", "Население большой планеты";
        spread: i32 = 2, 0, 100, "Spread", "Разброс числа предметов";
        cut: i32 = 2, 0, 100, "Cut", "Уменьшение для бедной экономики";
        add: i32 = 2, 0, 100, "Add", "Прибавка для богатой экономики";
        tries: u32 = 30, 0, 1000000, "Tries", "Попытки выбора до обхода квот";
        random_owner: f64 = 0.1, 0.0, 1.0, "RandomOwner", "Шанс случайного изготовителя";
        small: f64 = 0.5, 0.1, 3.0, "Small", "Коэффициент малой планеты";
        large: f64 = 1.3, 0.1, 5.0, "Large", "Коэффициент большой планеты";
        minimum: i32 = 10, 1, 15, "Minimum", "Нижняя граница количества";
        maximum: i32 = 20, 15, 100, "Maximum", "Верхняя граница количества";
        remove: f64 = 0.5, 0.0, 1.0, "Remove", "Шанс замены товара";
        supply: f64 = 0.5, 0.0, 1.0, "Supply", "Шанс пополнения лавки";
        roll: i32 = 30, 0, 101, "Roll", "Порог дополнительной поставки";
    }
}

parameters! {
    Garrison {
        weak_share: f64 = 5.0, 0.0, 100.0, "WeakShare", "Малая доля коалиции";
        rare_chance: f64 = 0.05, 0.0, 1.0, "RareChance", "Редкая помощь";
        last_share: f64 = 2.0, 0.0, 100.0, "LastShare", "Критическая доля коалиции";
        last_chance: f64 = 0.05, 0.0, 1.0, "LastChance", "Последняя помощь";
        small_div: i64 = 15, 1, 1000000, "SmallDiv", "Делитель малой выплаты";
        small_min: i64 = 1000, 1, 1000000, "SmallMin", "Минимум малой выплаты";
        small_max: i64 = 5000, 1, 1000000, "SmallMax", "Максимум малой выплаты";
        large_div: i64 = 7, 1, 1000000, "LargeDiv", "Делитель большой выплаты";
        large_min: i64 = 2000, 1, 1000000, "LargeMin", "Минимум большой выплаты";
        large_max: i64 = 10000, 1, 1000000, "LargeMax", "Максимум большой выплаты";
        poor: f64 = 0.6, 0.0, 1.0, "Poor", "Граница бедности";
        extra_div: i64 = 7, 1, 1000000, "ExtraDiv", "Делитель доплаты";
        extra_min: i64 = 3000, 1, 1000000, "ExtraMin", "Минимум доплаты";
        extra_max: i64 = 15000, 1, 1000000, "ExtraMax", "Максимум доплаты";
        bonus: f64 = 0.1, 0.0, 1.0, "Bonus", "Шанс дополнительного снабжения";
        upgrade: f64 = 0.5, 0.0, 1.0, "Upgrade", "Порог улучшения";
        teach: f64 = 0.3, 0.0, 1.0, "Teach", "Порог обучения";
        experience_min: i32 = 500, 1, 10000, "ExperienceMin", "Нижний опыт";
        experience_max: i32 = 1500, 1, 10000, "ExperienceMax", "Верхний опыт";
        buy: f64 = 0.2, 0.0, 1.0, "Buy", "Шанс покупки";
        rare: f64 = 0.02, 0.0, 1.0, "Rare", "Шанс редкого события";
        wealth: f64 = 0.3, 0.0, 3.0, "Wealth", "Порог богатства для выплаты";
        average: f64 = 0.7, 0.0, 3.0, "Average", "Порог доли среднего капитала";
        small_grant: f64 = 0.8, 0.0, 1.0, "SmallGrant", "Шанс малой выплаты";
        weak: f64 = 0.2, 0.0, 3.0, "Weak", "Сила для дополнительного орудия";
        improve: f64 = 0.2, 0.0, 1.0, "Improve", "Шанс улучшения";
        training: f64 = 0.1, 0.0, 1.0, "Training", "Шанс выдачи опыта";
        home_weak: f64 = 0.1, 0.0, 100.0, "HomeWeak", "Доля силы флагмана у слабого военного";
        home_weak_worth: f64 = 0.3, 0.0, 100.0, "HomeWeakWorth", "Вес слабого военного звезды";
        home_strong: f64 = 10.0, 0.0, 1000.0, "HomeStrong", "Доля силы флагмана у сильного военного";
        home_strong_worth: f64 = 3.0, 0.0, 100.0, "HomeStrongWorth", "Вес сильного военного звезды";
        home_same_race: f64 = 0.05, 0.0, 1.0, "HomeSameRace", "Чужой флагман той же расы в звезде";
        home_other_race: f64 = 0.2, 0.0, 1.0, "HomeOtherRace", "Чужой флагман другой расы в звезде";
        home_near: usize = 5, 1, 1000, "HomeNear", "Делитель числа звёзд для списка соседей";
        home_threat: f64 = 5.0, 0.0, 1000.0, "HomeThreat", "Угроза соседа под доминаторами";
        home_pirates: f64 = 1.0, 0.0, 1000.0, "HomePirates", "Угроза соседа под пиратами";
        home_shift: f64 = 5.0, 0.1, 1000.0, "HomeShift", "Сдвиг номера соседа в угрозе";
        home_stations: f64 = 3.0, 0.0, 1000.0, "HomeStations", "Прибавка к числу станций звезды";
        home_keep: f64 = 1.3, 0.0, 100.0, "HomeKeep", "Предпочтение нынешней родной";
        home_flagship: f64 = 0.1, 0.0, 1.0, "HomeFlagship", "Чужой флагман у планеты";
    }
}

parameters! {
    Repair {
        military: f64 = 0.9, 0.7, 3.0, "Military", "Доля цены на военной базе";
        rank_discount: f64 = 0.1, 0.0, 0.1, "RankDiscount", "Скидка за звание";
        pirate: f64 = 0.84, 0.01, 3.0, "Pirate", "Доля цены у пиратов";
        science: f64 = 0.84, 0.01, 3.0, "Science", "Ремонт артефактов на научной базе";
    }
}

parameters! {
    Movement {
        jump: f64 = 0.6, 0.0, 3.0, "Jump", "Поправка к дальности прыжка";
        hull_base: f64 = 0.6, 0.0, 2.0, "HullBase", "Доля массы корпуса первого уровня";
        hull_growth: f64 = 0.2, 0.0, 2.0, "HullGrowth", "Прирост доли массы корпуса";
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Salvage {
    pub pirate: [u32; 8],
    pub dom_cheap: [f64; 8],
    pub dom_value: [f64; 8],
}
impl Default for Salvage {
    fn default() -> Self {
        Self {
            pirate: crate::death::DOM_PIRATE,
            dom_cheap: crate::death::DOM_CHEAP,
            dom_value: crate::death::DOM_VALUE,
        }
    }
}
impl Salvage {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Salvage");
        for (i, k) in self.pirate.iter_mut().enumerate() {
            f.key(
                &format!("PiratePoints{i}"),
                k,
                0,
                100000,
                "Пиратские очки за вид доминатора",
            )?;
        }
        for (i, value) in self.dom_cheap.iter_mut().enumerate() {
            f.key(
                &format!("DomCheap{i}"),
                value,
                0.0,
                100.0,
                "Множитель обычной добычи доминаторов",
            )?;
        }
        for (i, value) in self.dom_value.iter_mut().enumerate() {
            f.key(
                &format!("DomValue{i}"),
                value,
                0.0,
                100.0,
                "Множитель ценной добычи доминаторов",
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Experience {
    pub dom_exp: [f64; 8],
}
impl Default for Experience {
    fn default() -> Self {
        Self {
            dom_exp: crate::death::DOM_EXP,
        }
    }
}
impl Experience {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Experience");
        for (i, value) in self.dom_exp.iter_mut().enumerate() {
            f.key(
                &format!("DomExp{i}"),
                value,
                0.0,
                1000000.0,
                "Опыт за доминатора по виду",
            )?;
        }
        Ok(())
    }
}

parameters! {
    Training {
        wreck_period: u32 = 10, 1, 10000, "WreckPeriod", "Период выбора обломка";
        pirate_div: i32 = 2, 1, 10000, "PirateDiv", "Делитель опыта за пирата для клана";
        military: i32 = 2, 1, 10, "Military", "Опыт за флагман";
        base: f64 = 0.9, 0.0, 5.0, "Base", "База опыта за доминатора";
        skill: f64 = 0.0125, 0.0, 0.5, "Skill", "Прирост опыта за навыки доминатора";
        rank: f64 = 0.1, 0.0, 1.0, "Rank", "Прирост опыта за звание";
        clan: f64 = 1.5, 0.0, 10.0, "Clan", "Поправка для пирата клана";
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rank {
    pub thresholds: [u32; 7],
    pub pirate_thresholds: [u32; 7],
    pub liberation_pirate: u32,
    pub liberation_exp: [i32; 2],
    pub gear_chance: i32,
    pub gift_size: f64,
    pub gift_size_max: f64,
    pub pirate_points: u32,
    pub liberation_points: u32,
    pub dominator_points: [u32; 8],
}
impl Default for Rank {
    fn default() -> Self {
        Self {
            thresholds: crate::rank::THRESHOLDS,
            pirate_thresholds: crate::rank::PIRATE_THRESHOLDS,
            liberation_pirate: 16,
            liberation_exp: [250, 500],
            gear_chance: 70,
            gift_size: 0.7,
            gift_size_max: 1.5,
            pirate_points: crate::rank::PIRATE_POINTS,
            liberation_points: crate::rank::LIBERATION_POINTS,
            dominator_points: crate::rank::DOMINATOR_POINTS,
        }
    }
}
impl Rank {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Rank");
        for (prefix, values) in [
            ("Threshold", &mut self.thresholds),
            ("PirateThreshold", &mut self.pirate_thresholds),
        ] {
            for (i, v) in values.iter_mut().enumerate() {
                f.key(
                    &format!("{prefix}{i}"),
                    v,
                    1,
                    1000000,
                    "Очки от текущего звания до следующего",
                )?;
            }
        }
        f.key(
            "LiberationPirate",
            &mut self.liberation_pirate,
            0,
            10000,
            "Пиратские очки за освобождение",
        )?;
        f.key(
            "LiberationExpMin",
            &mut self.liberation_exp[0],
            0,
            1000000,
            "Минимальный опыт за освобождение",
        )?;
        f.key(
            "LiberationExpMax",
            &mut self.liberation_exp[1],
            0,
            1000000,
            "Максимальный опыт за освобождение",
        )?;
        if self.liberation_exp[0] > self.liberation_exp[1] {
            return Err("Rank.LiberationExpMin больше Rank.LiberationExpMax".into());
        }
        f.key(
            "GearChance",
            &mut self.gear_chance,
            0,
            100,
            "Процент подарков снаряжением при повышении",
        )?;
        f.key(
            "GiftSize",
            &mut self.gift_size,
            0.1,
            10.0,
            "Минимальная доля среднего размера подарка",
        )?;
        f.key(
            "GiftSizeMax",
            &mut self.gift_size_max,
            0.1,
            10.0,
            "Максимальная доля среднего размера подарка",
        )?;
        if self.gift_size > self.gift_size_max {
            return Err("Rank.GiftSize больше Rank.GiftSizeMax".into());
        }
        f.key(
            "PiratePoints",
            &mut self.pirate_points,
            0,
            10000,
            "Очки за пирата",
        )?;
        f.key(
            "LiberationPoints",
            &mut self.liberation_points,
            0,
            10000,
            "Очки за освобождение",
        )?;
        for (i, value) in self.dominator_points.iter_mut().enumerate() {
            f.key(
                &format!("DominatorPoints{i}"),
                value,
                0,
                10000,
                "Очки за доминатора",
            )?;
        }
        Ok(())
    }
}

parameters! {
    Progress {
        early: u32 = 300, 1, 10000, "Early", "Граница начального развития рейнджера";
        dominator: f64 = 0.2, 0.0, 1.0, "Dominator", "Шанс победы над доминатором при наличии машин";
        leader: f64 = 0.5, 0.0, 1.0, "Leader", "Шанс для тройки лидеров";
    }
}

parameters! {
    Series {
        coalition: f64 = 3.0, 0.1, 20.0, "Coalition", "Множитель сил при поражении коалиции";
        offset: f64 = 100.0, 0.0, 3000.0, "Offset", "Сдвиг при появлении Террона";
    }
}

parameters! {
    Health {
        first: i32 = 10, 0, 100, "First", "Предел первой ступени рейтинга";
        second: i32 = 40, 0, 100, "Second", "Предел второй ступени";
        third: i32 = 60, 0, 100, "Third", "Предел третьей ступени";
        fourth: i32 = 90, 0, 100, "Fourth", "Предел четвёртой ступени";
        spread: u32 = 10, 1, 1000, "Spread", "Разброс периода иммунитета";
        decay_days: u32 = 2, 1, 1000, "DecayDays", "Минимальный период иммунитета";
        sick_resistance: f64 = 0.1, 0.0, 10.0, "SickResistance", "Множитель сопротивления при болезни";
        stim_resistance: f64 = 5.0, 0.0, 10.0, "StimResistance", "Множитель сопротивления от стимулятора";
        lose_illness: i32 = 20, 0, 100, "LoseIllness", "Шанс снять болезнь";
        lose_stim: i32 = 50, 0, 100, "LoseStim", "Шанс снять стимулятор";
        max_active: usize = 3, 1, 12, "MaxActive", "Предел активных болезней";
        immunity_days: i32 = 365, 0, 10000, "ImmunityDays", "Сутки защиты от повторения";
        infection_period: u32 = 3, 1, 10000, "InfectionPeriod", "Период броска заражения";
        battle_start: f64 = 99.9999, 0.0001, 99.99999, "BattleStart", "Прогресс при заражении в бою";
        start: f64 = 0.1, 0.0001, 99.99999, "Start", "Прогресс при заражении вне боя";
        excess: i32 = 2, 1, 12, "Excess", "Избыток стимуляторов для передозировки";
        reward_delay: i32 = 15, 0, 10000, "RewardDelay", "Задержка выигрыша";
        reward_period: i32 = 14, 1, 10000, "RewardPeriod", "Период выигрыша";
        reward_roll: f64 = 0.8, 0.0, 1.0, "RewardRoll", "Нижний порог выигрыша";
        loss_roll: f64 = 0.8, 0.0, 1.0, "LossRoll", "Нижний порог потери груза";
        loss_period: i32 = 21, 1, 10000, "LossPeriod", "Период потери груза";
        toss_tries: usize = 17, 1, 100, "TossTries", "Попытки размещения груза";
        toss_min: i32 = 100, 0, 10000, "TossMin", "Расстояние сброса от";
        toss_max: i32 = 200, 0, 10000, "TossMax", "Расстояние сброса до";
        toss_gap: f64 = 100.0, 0.0, 10000000.0, "TossGap", "Квадрат зазора груза";
        battle_hull: f64 = 50.0, 0.0, 100.0, "BattleHull", "Предел прочности для болезни в бою";
        overdose: f64 = 0.4, 0.0, 10.0, "Overdose", "Риск зависимости при передозировке";
        immunity_base: f64 = 50.0, 1.0, 100.0, "ImmunityBase", "Сопротивление без иммунитета";
        immunity_max: f64 = 300.0, 100.0, 1000.0, "ImmunityMax", "Сопротивление с полным иммунитетом";
    }
}

parameters! {
    Ranger {
        pickup_turns:i64=crate::ai::ranger::PICKUP_TURNS,1,1000,"PickupTurns","Дней сбора рейнджером без напарника";
        clan_rank: u8 = 7, 0, 7, "ClanRank", "Звание для особого отношения клана";
        neutral: i32 = 50, 0, 100, "Neutral", "Нейтральное отношение планеты";
        min_relation: i32 = 10, 0, 100, "MinRelation", "Нижняя граница отношения для посадки";
        distance: i64 = 1000, 1, 1000000, "Distance", "Предел поиска в сутках";
        crowd: usize = 13, 1, 100, "Crowd", "Скопление рейнджеров у базы";
        hp_scale: i32 = 10, 1, 100, "HpScale", "Шкала здоровья";
        healthy: i32 = 7, 0, 100, "Healthy", "Порог здоровья";
        discount: i64 = 10, 1, 1000000, "Discount", "Выигрыш дальнего пути при целом корпусе";
        fuel_div: u32 = 2, 1, 100, "FuelDiv", "Делитель запаса топлива";
        repeat_travel: i64 = 5, 1, 1000000, "RepeatTravel", "Срок повтора перелёта напарника";
        repeat_follow: i64 = 3, 1, 1000000, "RepeatFollow", "Срок повтора преследования";
        free_trade: f64 = 0.15, 0.0, 1.0, "FreeTrade", "Доля свободного места торговца";
        free: f64 = 0.1, 0.0, 1.0, "Free", "Доля свободного места остальных";
        reserve: i32 = 30, 0, 10000, "Reserve", "Резерв места";
        // В слепках сохраняем прежние имена и порядок полей со значениями тех же карьер.
        #[serde(rename = "reserve_fighter")]
        reserve_pirate: i32 = 40, 0, 10000, "ReservePirate", "Резерв места пирата";
        trade_avg: f64 = 1.5, 0.0, 10.0, "TradeAvg", "Доля среднего капитала торговца";
        trade_best: f64 = 0.4, 0.0, 10.0, "TradeBest", "Доля лучшего капитала торговца";
        #[serde(rename = "fighter_avg")]
        pirate_avg: f64 = 0.9, 0.0, 10.0, "PirateAvg", "Доля среднего капитала пирата";
        #[serde(rename = "fighter_best")]
        pirate_best: f64 = 0.35, 0.0, 10.0, "PirateBest", "Доля лучшего капитала пирата";
        #[serde(rename = "pirate_avg")]
        fighter_avg: f64 = 0.8, 0.0, 10.0, "FighterAvg", "Доля среднего капитала воина";
        #[serde(rename = "pirate_best")]
        fighter_best: f64 = 0.25, 0.0, 10.0, "FighterBest", "Доля лучшего капитала воина";
        cheap: f64 = 0.7, 0.0, 10.0, "Cheap", "Порог выгодной закупки";
        local: f64 = 1.6, 0.0, 10.0, "Local", "Множитель выгоды в своей системе";
        route_relation: u8 = 10, 0, 100, "RouteRelation", "Нижняя граница отношения для пути";
        route_allies: usize = 20, 1, 100, "RouteAllies", "Союзников на пути";
        route_rangers: usize = 9, 1, 100, "RouteRangers", "Рейнджеров на пути";
        trade_threshold: usize = 3, 1, 100, "TradeThreshold", "Порог выхода для торговца";
        aggression: i32 = 20, 0, 100, "Aggression", "Порог агрессии";
        ships: usize = 20, 1, 100, "Ships", "Порог числа кораблей";
        team: usize = 4, 1, 100, "Team", "Минимальная группа";
        advantage: f64 = 2.0, 0.0, 10.0, "Advantage", "Поправка силы против доминаторов";
        team_div: usize = 2, 1, 100, "TeamDiv", "Делитель числа кораблей";
        ally_margin: usize = 4, 1, 100, "AllyMargin", "Запас союзников";
        ally_limit: usize = 12, 1, 100, "AllyLimit", "Верх числа союзников";
        blazer_aggression: i32 = 30, 0, 100, "BlazerAggression", "Порог агрессии у Блазера";
        blazer_team: usize = 6, 1, 100, "BlazerTeam", "Число союзников у Блазера";
        repeat_days: i64 = 4, 1, 1000000, "RepeatDays", "Суток до повтора цели";
        nearby: i64 = 2, 1, 1000000, "Nearby", "Суток на подбор рядом с напарником";
        pursuit: f64 = 3.0, 0.0, 10.0, "Pursuit", "Множитель преследования";
        allies: usize = 6, 0, 100, "Allies", "Предел союзников при выходе";
        exit: f64 = 0.95, 0.0, 1.0, "Exit", "Порог при большом числе союзников";
        far: f64 = 0.9, 0.0, 1.0, "Far", "Порог пути без полного бака";
        refuge_aggression: i32 = 40, 0, 101, "RefugeAggression", "Агрессия, ниже которой рейнджер в страхе бежит от Блазера в убежище";
    }
}

parameters! {
    Trader {
        far: f64 = 0.9, 0.0, 1.0, "Far", "Порог дальнего рейса";
        dump_days: f64 = 4.0, 0.0, 1000.0, "DumpDays", "Сброс груза в страхе: сутки пути больше п. 4";
        dump_chase: f64 = 3.0, 0.0, 1000.0, "DumpChase", "Сброс груза в страхе: сутки пути врага меньше п. 4";
        dump_chance: f64 = 0.2, 0.0, 1.0, "DumpChance", "Сброс груза в страхе: порог U п. 4";
        dump_floor: f64 = 200.0, 0.0, 1000000.0, "DumpFloor", "Сброс груза в страхе: наименьшая сумма п. 4";
    }
}

parameters! {
    Pirate {
        retreat: f64 = 0.75, 0.0, 10.0, "Retreat", "Поправка к силе при отступлении";
        station: f64 = 0.8, 0.0, 1.0, "Station", "Порог выбора станции";
    }
}

parameters! {
    Military {
        damage: f64 = 0.002, 0.0, 10.0, "Damage", "Надбавка за запрет ремонта";
        hull_div: f64 = 10.0, 0.001, 1000.0, "HullDiv", "Корпус на узел";
        repair_div: f64 = 2.0, 0.001, 1000.0, "RepairDiv", "Делитель стоимости ремонта";
        base_repair: f64 = 0.01, 0.0, 1.0, "BaseRepair", "Минимальный ремонт";
        no_repair_div: f64 = 2.0, 0.001, 1000.0, "NoRepairDiv", "Делитель снижения запрета ремонта";
        condition_full: f64 = 90.0, 0.0, 100.0, "ConditionFull", "Порог ремонта при полном трюме";
        space_div: i32 = 4, 1, 10000, "SpaceDiv", "Делитель размера для ремонта";
        condition_free: f64 = 50.0, 0.0, 100.0, "ConditionFree", "Порог ремонта при свободном трюме";
        equipment: f64 = 0.0025, 0.0, 1.0, "Equipment", "Доля стоимости снаряжения в узлах";
        torpedo: f64 = 2.0, 0.0, 100.0, "Torpedo", "Вес торпеды";
        area: f64 = 5.0, 0.0, 100.0, "Area", "Вес площадного орудия";
        bertor: f64 = 12.0, 0.0, 100.0, "Bertor", "Вес бертора";
        minor: f64 = 3.0, 0.0, 100.0, "Minor", "Вес малого доминатора";
        enemy: i32 = 10, 0, 100, "Enemy", "Отношение врага";
        friend: i32 = 60, 0, 100, "Friend", "Отношение друга";
        field_threshold: usize = 2, 1, 100, "FieldThreshold", "Порог числа врагов для манёвра";
        near: f64 = 1.5, 0.0, 10.0, "Near", "Ближняя цель флагмана";
        low_ratio: f64 = 0.5, 0.0, 0.99, "LowRatio", "Слабое превосходство";
        weak: f64 = 0.25, 0.0, 1.0, "Weak", "Вес слабой цели";
        high_ratio: f64 = 2.0, 1.0, 100.0, "HighRatio", "Сильное превосходство";
        target_bertor: f64 = 5.0, 0.0, 100.0, "TargetBertor", "Приоритет бертора";
        target_minor: f64 = 0.25, 0.0, 10.0, "TargetMinor", "Приоритет малого доминатора";
        boost_crowded: f64 = 0.5, 0.0, 1.0, "BoostCrowded", "Вес полного трюма";
        boost_free: i32 = 4, 1, 10000, "BoostFree", "Делитель свободного места";
        boost_factor: f64 = 3.0, 0.0, 100.0, "BoostFactor", "Множитель усиления";
        boost_near: f64 = 2.0, 0.0, 10.0, "BoostNear", "Поправка на ближних врагов";
        boost_low: f64 = 0.1, 0.0, 1.0, "BoostLow", "Вес повреждённого корпуса";
        boost_hull: i32 = 2, 1, 10000, "BoostHull", "Делитель размера для усиления";
        boost_target: f64 = 50.0, 0.0, 100.0, "BoostTarget", "Предел усиления";
        boost_slope: f64 = 90.0, 0.0, 100.0, "BoostSlope", "Снижение предела усиления";
        boost_price: i32 = 50, 1, 10000, "BoostPrice", "Узлов за шаг усиления";
        boost_step: f64 = 20.0, 1.0, 100.0, "BoostStep", "Шаг усиления";
        field_scale: f64 = 100.0, 0.001, 1000.0, "FieldScale", "Ширина оценки сил";
        field_power: f64 = 2.0, 0.001, 1000.0, "FieldPower", "Предел оценки сил";
        healthy: f64 = 0.75, 0.0, 10.0, "Healthy", "Вес полного корпуса";
        wounded: f64 = 2.0, 0.0, 10.0, "Wounded", "Вес повреждённого корпуса";
        attack: f64 = 0.1, 0.0, 10.0, "Attack", "Вес площадной угрозы";
        small_attack: f64 = 0.1, 0.0, 10.0, "SmallAttack", "Минимум площадной угрозы";
        effective: f64 = 0.99, 0.0, 1.0, "Effective", "Порог эффективного выстрела";
        relative_speed: f64 = 0.5, 0.0, 0.99, "RelativeSpeed", "Порог отношения скоростей";
        area_defense: f64 = 0.1, 0.0, 10.0, "AreaDefense", "Вес площадной защиты";
        small_defense: f64 = 0.1, 0.0, 10.0, "SmallDefense", "Минимум площадной защиты";
        bertor_defense: f64 = 1.5, 0.0, 10.0, "BertorDefense", "Поправка защиты бертора";
        extra_gain: f64 = 0.1, 0.0, 10.0, "ExtraGain", "Вес выгоды от попадания";
        rest: f64 = 0.01, 0.0, 1.0, "Rest", "Порог остатка угрозы";
        penalty: f64 = 0.5, 0.0, 10.0, "Penalty", "Штраф за ответный урон";
        hook_gain: f64 = 0.5, 0.0, 10.0, "HookGain", "Выгода подбора вдали";
        hook_distance: f64 = 2.0, 1.01, 10.0, "HookDistance", "Множитель дистанции подбора";
        nodes_bonus: f64 = 2.0, 0.0, 10.0, "NodesBonus", "Множитель выгоды узлов";
        nodes: f64 = 0.05, 0.0, 10.0, "Nodes", "Вес узлов";
        near_edge: f64 = 0.7, 0.0, 0.99, "NearEdge", "Начало ослабления у края";
        far_edge: f64 = 1.2, 1.0, 10.0, "FarEdge", "Крайняя дистанция";
        edge_gain: f64 = 0.5, 0.0, 10.0, "EdgeGain", "Конечный вес у края";
        safe_radius: f64 = 250.0, 0.0, 10000000.0, "SafeRadius", "Резерв безопасного радиуса";
        trials: usize = 41, 1, 1000, "Trials", "Число вариантов манёвра";
        speed_div: i32 = 3, 1, 10000, "SpeedDiv", "Делитель минимальной скорости";
        center: f64 = 0.1, 0.0, 1.0, "Center", "Порог квадрата расстояния до центра";
        safe_factor: f64 = 1.3, 0.0, 10.0, "SafeFactor", "Запас безопасного радиуса";
        attempts: usize = 101, 1, 1000, "Attempts", "Попытки обхода";
        patrol: u32 = 25, 0, 100, "Patrol", "Доля патрульных дней в процентах";
        scatter: f64 = 100.0, 0.0, 10000000.0, "Scatter", "Разброс точки группы";
        alert_days: i32 = 7, 0, 10000, "AlertDays", "Группа у границы отвечает врагу, пока ждать дольше стольких суток";
        retreat: f64 = 0.5, 0.0, 1.0, "Retreat", "Порог отступления";
        minimum_range: f64 = 300.0, 1.0, 5000.0, "MinimumRange", "Минимальная дальность для манёвра";
        pay_div: i64 = 15, 1, 1000000, "PayDiv", "Делитель ежедневной выплаты флагману п. 5 (0)";
        pay_min: i64 = 1000, 0, 1000000, "PayMin", "Минимум ежедневной выплаты флагману п. 5 (0)";
        pay_max: i64 = 5000, 0, 1000000, "PayMax", "Максимум ежедневной выплаты флагману п. 5 (0)";
        station_chance: i32 = 80, 0, 100, "StationChance", "Порог I[1, 100] посадки флагмана на станцию";
        station_breakup: i32 = 40, 0, 100, "StationBreakup", "Порог I[1, 100] станции флагмана при распаде группы";
        flag_pickup: i64 = 50, 0, 10000, "FlagPickup", "Лимит ходов сбора предметов флагмана";
    }
}

parameters! {
    BattleState {
        charm: f64 = 0.2, 0.0, 1.0, "Charm", "Влияние обаяния вблизи боя";
    }
}

parameters! {
    ScriptEvents {
        weak_divisor: i32 = 2, 1, 100, "WeakDivisor", "Делитель размера для порога прочности кандидата";
        tech_attempts: i32 = 50, 1, 500, "TechAttempts", "Попытки рождения до повышения технологии";
        fit_steps: i32 = 11, 0, 100, "FitSteps", "Число подгонок корабля под условия группы";
        hook_size: i32 = 40, 1, 1000, "HookSize", "Размер добавляемого захвата";
        hole_min: i32 = 1000, 1, 5000, "HoleMin", "Нижний радиус HoleCreate2";
        hole_max: i32 = 2000, 1, 5000, "HoleMax", "Верхний радиус HoleCreate2";
        capital_energy: i32 = 1000, 1, 1000000, "CapitalEnergy", "Энергия CapitalShipStats при пропущенном аргументе";
        drone_size: f64 = 0.7, 0.05, 1.0, "DroneSize", "Нижний множитель размера предмета дрона";
        drone_min: i32 = 200, 1, 20000, "DroneMin", "Минимальный корпус дрона";
        drone_max: i32 = 300, 1, 20000, "DroneMax", "Максимальный корпус базового дрона";
        drone_high: i32 = 800, 1, 20000, "DroneHigh", "Максимальный корпус при высокой технологии";
        drone_tank: i32 = 10, 1, 255, "DroneTank", "Размер бака дрона";
        drone_base_engine: i32 = 2, 1, 8, "DroneBaseEngine", "Уровень двигателя базового дрона";
        drone_low_tech: f64 = 3.0, 1.0, 7.0, "DroneLowTech", "Уровень начала роста дрона";
        drone_high_tech: f64 = 8.0, 2.0, 8.0, "DroneHighTech", "Уровень конца роста дрона";
        drone_equipment: f64 = 4.0, 1.0, 8.0, "DroneEquipment", "Предел ТУ предмета дрона";
        drone_skill: f64 = 6.0, 0.0, 6.0, "DroneSkill", "Предел навыка дрона";
        ranger_limit: u32 = 500000, 1, 10000000, "RangerLimit", "Предел бюджета BuyRanger";
        first_money: f64 = 300.0, 0.0, 1000000.0, "FirstMoney", "Основа числа FirstGiveMoney";
    }
}

parameters! {
    Conversation {
        greeting_days: i64 = 120, 0, 10000, "GreetingDays", "Срок начального приветствия";
    }
}

parameters! {
    Penalties {
        credit_days: i64 = 1825, 0, 36500, "CreditDays", "Запрет кредита после уничтожения бизнес-центра";
    }
}

parameters! {
    Generation {
        moon_ring: i32 = 20, 1, 10000, "MoonRing", "Порог кольца для спутников";
        settled_population: i32 = 2, 1, 100, "SettledPopulation", "Делитель числа населённых планет";
        settled_share: i32 = 2, 1, 20, "SettledShare", "Числитель предела населённых";
        settled_scale: f64 = 3.0, 1.0, 100.0, "SettledScale", "Знаменатель предела населённых";
        settled_maximum: i32 = 3, 0, 3, "SettledMaximum", "Максимум населённых планет";
        moons: i32 = 4, 1, 8, "Moons", "Число спутников";
        moon_ring_orbit: f64 = 1.5, 0.001, 1000.0, "MoonRingOrbit", "Внутренняя орбита с кольцом";
        moon_orbit: f64 = 1.3, 0.001, 1000.0, "MoonOrbit", "Внутренняя орбита без кольца";
        moon_outer: i32 = 2, 1, 8, "MoonOuter", "Радиус внешней орбиты";
        moon_timer_min: i32 = 28, 1, 10000, "MoonTimerMin", "Минимальный таймер";
        moon_timer_max: i32 = 35, 1, 10000, "MoonTimerMax", "Максимальный таймер";
        moon_tilt_min: i32 = 50, 1, 10000, "MoonTiltMin", "Минимальный наклон";
        moon_tilt_max: i32 = 120, 1, 10000, "MoonTiltMax", "Максимальный наклон";
        moon_spin_min: i32 = 200, 1, 10000, "MoonSpinMin", "Минимальное вращение";
        moon_spin_max: i32 = 350, 1, 10000, "MoonSpinMax", "Максимальное вращение";
        moon_size_min: f64 = 13.0, 0.0, 100.0, "MoonSizeMin", "Нижний размер спутника";
        moon_size_max: f64 = 26.0, 0.0, 100.0, "MoonSizeMax", "Верхний размер спутника";
        moon_factor_small: f64 = 1.3, 0.001, 1000.0, "MoonFactorSmall", "Множитель малого размера";
        moon_factor_large: f64 = 2.0, 0.001, 1000.0, "MoonFactorLarge", "Множитель большого размера";
        moon_cap: f64 = 60.0, 0.0, 10000000.0, "MoonCap", "Предел размера спутника";
        template_squared: f32 = 2500.0, 0.0, 100000.0, "TemplateSquared", "Квадрат радиуса проверки повторов";
        template_small: i32 = 80, 1, 1000, "TemplateSmall", "Предел размера малых планет";
        template_large: i32 = 100, 1, 1000, "TemplateLarge", "Нижняя граница крупных планет";
        template_gap: i32 = 11, 0, 100, "TemplateGap", "Минимум разницы соседних радиусов";
        ring_tries: usize = 201, 1, 1000, "RingTries", "Попыток подбора кольца";
        invention_start: f32 = 101.0, 0.0, 1000.0, "InventionStart", "Начальные очки исследования";
        venus_radius_min: f64 = 60.0, 1.0, 79.0, "VenusRadiusMin", "Малый радиус Венеры";
        venus_radius_max: f64 = 100.0, 80.0, 1000.0, "VenusRadiusMax", "Большой радиус Венеры";
        rock_tries: usize = 10, 1, 100, "RockTries", "Попыток выбрать вариант астероида";
        home_planets: usize = 2, 1, 100, "HomePlanets", "Минимум своих планет для выбора центра";
        career_middle: i32 = 70, 0, 100, "CareerMiddle", "Средняя граница долей карьеры";
        career_high: i32 = 90, 0, 100, "CareerHigh", "Верхняя доля главной карьеры";
        career_low: i32 = 60, 0, 100, "CareerLow", "Нижняя доля главной карьеры";
        second_min: i32 = 2, 1, 20, "SecondMin", "Делитель второй карьеры от";
        second_max: i32 = 3, 1, 20, "SecondMax", "Делитель второй карьеры до";
        third_min: i32 = 3, 1, 20, "ThirdMin", "Делитель для смешанной карьеры от";
        third_max: i32 = 4, 1, 20, "ThirdMax", "Делитель для смешанной карьеры до";
        first_keep: f64 = 0.4, 0.0, 1.0, "FirstKeep", "Порог сохранения первых созвездий";
        later_take: f64 = 0.8, 0.0, 1.0, "LaterTake", "Шанс захвата дальней части";
        quest_late: f32 = 0.7, 0.0, 1.0, "QuestLate", "Доля перебора до ослабления требования";
        quest_small: f32 = 0.1f32, 0.0, 1.0, "QuestSmall", "Поздняя доля суши";
        quest_large: f32 = 0.2f32, 0.0, 1.0, "QuestLarge", "Начальная доля суши";
        extra_star: f64 = 0.6, 0.0, 1.0, "ExtraStar", "Шанс перераспределения звезды";
        empty_priority: f32 = 2.0, 1.0, 10.0, "EmptyPriority", "Вес пустого созвездия";
        min_offset: f64 = 2.0, 0.1, 2.0, "MinOffset", "Зазор от центра";
        star_gap: i32 = 4, 1, 4, "StarGap", "Минимальная дистанция звёзд";
        relax_after: i32 = 20, 1, 100, "RelaxAfter", "Попытки до смягчения ограничения";
        label_width: f32 = 7.0, 1.0, 7.0, "LabelWidth", "Ширина подписи";
        label_height: f32 = 2.0, 0.1, 2.0, "LabelHeight", "Высота подписи";
        research0:u32=200,0,1000000,"Research0","Материал исследований новой игры на уровне «сканирование» 0, т";
        research1:u32=100,0,1000000,"Research1","То же на уровне 1";
        research2:u32=70,0,1000000,"Research2","То же на уровне 2";
        research3:u32=30,0,1000000,"Research3","То же на уровне 3";
        promotions0:u32=5,0,32,"Promotions0","Начальных повышений техники у расы 0";
        promotions1:u32=6,0,32,"Promotions1","Начальных повышений техники у расы 1";
        promotions2:u32=7,0,32,"Promotions2","Начальных повышений техники у расы 2";
        promotions3:u32=8,0,32,"Promotions3","Начальных повышений техники у расы 3";
        promotions4:u32=9,0,32,"Promotions4","Начальных повышений техники у расы 4";
        ceiling: u8 = 30, 1, 100, "Ceiling", "Начальный потолок до выбора открытий";
        treasure_roll: i32 = 3000, 1, 10000, "TreasureRoll", "Верхний бросок для сокровища";
        gear_roll: i32 = 130, 1, 10000, "GearRoll", "Верхняя граница броска оборудования";
        extra_level: i32 = 2, 0, 7, "ExtraLevel", "Допустимое превышение уровня находки";
        third: i32 = 3, 1, 32, "Third", "Начало второго ценового порога";
        fourth: i32 = 4, 1, 32, "Fourth", "Начало третьего ценового порога";
        last: i32 = 5, 1, 32, "Last", "Последняя попытка найти предмет";
        guaranteed: i32 = 2, 0, 30, "Guaranteed", "Попытки без проверки пропуска товара";
        orbit_speed: f32 = 4.5, 0.1, 90.0, "OrbitSpeed", "Начальная скорость вращения";
        orbit_divisor: f32 = 2.0, 0.1, 100.0, "OrbitDivisor", "Делитель замедления по номеру орбиты";
        sun_spin: i32 = 60, 1, 10000, "SunSpin", "Базовый период вращения планет Солнца";
        sun_range: i32 = 41, 1, 10000, "SunRange", "Разброс периода вращения";
        sun_first: i32 = 175, 1, 10000, "SunFirst", "Зазор первой планеты Солнца";
        sun_gap: i32 = 200, 1, 10000, "SunGap", "Зазор планет Солнца";
        sun_extra: f64 = 200.0, 0.0, 10000000.0, "SunExtra", "Добавочный зазор в Солнечной системе";
        venus_min: f64 = 100000.0, 0.0, 10000000.0, "VenusMin", "Меньшее население Венеры";
        venus_max: f64 = 1000000.0, 0.0, 10000000.0, "VenusMax", "Большее население Венеры";
        earth: u32 = 1000000, 0, 1000000, "Earth", "Население Земли";
        mars: u32 = 100000, 0, 1000000, "Mars", "Население Марса";
        saturn: u32 = 120000, 0, 1000000, "Saturn", "Население Сатурна";
        moon_step: f32 = 1.1, 0.01, 90.0, "MoonStep", "Шаг Луны";
        satellite_timer: i32 = 30, 1, 10000, "SatelliteTimer", "Период вращения спутника";
        jupiter_timer: i32 = 35, 1, 10000, "JupiterTimer", "Верх периода для спутников Юпитера";
        moon_tilt: f32 = 70., 0.0, 180.0, "MoonTilt", "Наклон Луны";
        tilt_min: i32 = 50, 0, 180, "TiltMin", "Минимальный наклон спутника";
        tilt_max: i32 = 120, 0, 180, "TiltMax", "Максимальный наклон спутника";
        moon_rotation: f32 = 250., 0.0, 360.0, "MoonRotation", "Поворот Луны";
        rotation_min: i32 = 200, 0, 360, "RotationMin", "Нижняя граница поворота спутников";
        rotation_max: i32 = 350, 0, 360, "RotationMax", "Верхняя граница поворота спутников";
        moon_small: i32 = 16, 1, 10000, "MoonSmall", "Меньший размер Луны";
        moon_large: i32 = 20, 1, 10000, "MoonLarge", "Больший размер Луны";
        sun_small: i32 = 13, 1, 10000, "SunSmall", "Меньший размер остальных спутников";
        mars_large: i32 = 20, 1, 10000, "MarsLarge", "Верхний размер спутников Марса";
        jupiter_min: f64 = 16.9, 0.001, 1000.0, "JupiterMin", "Нижний предел спутников Юпитера";
        jupiter_max: f64 = 26., 0.001, 1000.0, "JupiterMax", "Верхний предел спутников Юпитера";
        remote_min: f64 = 30., 0.001, 1000.0, "RemoteMin", "Нижний предел дальних спутников";
        remote_max: f64 = 60., 0.001, 1000.0, "RemoteMax", "Верхний предел дальних спутников";
        sun_orbit_min: f64 = 1.3, 0.001, 1000.0, "SunOrbitMin", "Нижний радиус орбиты спутника";
        sun_orbit_max: f64 = 2., 0.001, 1000.0, "SunOrbitMax", "Верхний радиус орбиты спутника";
        special_radius: i32 = 80, 1, 500, "SpecialRadius", "Радиус особой планеты";
        ceiling_min: i32 = 20, 1, 100, "CeilingMin", "Нижний порог исследования";
        ceiling_max: i32 = 40, 1, 100, "CeilingMax", "Верхний порог исследования";
        step_min: i32 = 5, 1, 100, "StepMin", "Нижний шаг исследования";
        step_max: i32 = 10, 1, 100, "StepMax", "Верхний шаг исследования";
        stock_divisor: i32 = 2, 1, 100, "StockDivisor", "Делитель нижней границы запаса";
        shop_hulls: i32 = 5, 1, 30, "ShopHulls", "Максимум корпусов в первом магазине";
        shop_hull_min: i32 = 250, 10, 10000, "ShopHullMin", "Минимальный размер корпуса в продаже";
        shop_hull_max: i32 = 350, 10, 10000, "ShopHullMax", "Максимальный размер корпуса в продаже";
        shop_engines: i32 = 3, 1, 30, "ShopEngines", "Верх числа двигателей";
        shop_gear: i32 = 2, 1, 30, "ShopGear", "Верх числа прочего оборудования";
        shop_size_min: f64 = 0.5, 0.1, 1.0, "ShopSizeMin", "Нижний множитель размера оборудования в продаже";
        shop_size_max: f64 = 2.0, 1.0, 5.0, "ShopSizeMax", "Верхний множитель размера оборудования в продаже";
        shop_weapons: i32 = 2, 0, 20, "ShopWeapons", "База числа орудий в продаже";
        find_cells: i32 = 50, 0, 10000, "FindCells", "Минимум ячеек для находок, строго выше";
        radius_min: f64 = 60.0, 1.0, 99.0, "RadiusMin", "Нижний радиус для интерполяции";
        radius_max: f64 = 100.0, 61.0, 1000.0, "RadiusMax", "Верхний радиус для интерполяции";
        art_limit: f64 = 3.0, 1.0, 30.0, "ArtLimit", "Верх числа попыток найти артефакт";
        art_skip: f64 = 0.8, 0.0, 1.0, "ArtSkip", "Шанс пропуска артефакта";
        module_limit: f64 = 3.0, 1.0, 30.0, "ModuleLimit", "Верх числа попыток найти микромодуль";
        module_skip: f64 = 0.8, 0.0, 1.0, "ModuleSkip", "Шанс пропуска микромодуля";
        module_max: i32 = 50, 0, 100, "ModuleMax", "Верх броска для микромодуля";
        tank_min: f64 = 2.0, 0.0, 30.0, "TankMin", "Минимум попыток создать цистерну";
        tank_max: f64 = 4.0, 0.0, 30.0, "TankMax", "Максимум попыток создать цистерну";
        tank_skip: f64 = 0.4, 0.0, 1.0, "TankSkip", "Пропуск следующей цистерны";
        tank_fuel_min: i32 = 5, 1, 60, "TankFuelMin", "Минимальная исходная ёмкость цистерны";
        tank_fuel_max: i32 = 20, 1, 60, "TankFuelMax", "Максимальная исходная ёмкость цистерны";
        tech_min: i32 = 2, 1, 8, "TechMin", "Нижняя граница броска уровня находок";
        tech_max: i32 = 4, 1, 8, "TechMax", "Верхняя граница броска уровня находок";
        gear_min: f64 = 2.0, 0.0, 30.0, "GearMin", "Нижнее число попыток создать оборудование";
        gear_max: f64 = 3.0, 0.0, 30.0, "GearMax", "Верхнее число попыток создать оборудование";
        gear_skip: f64 = 0.75, 0.0, 1.0, "GearSkip", "Пропуск следующего предмета оборудования";
        gear_cut: i32 = 70, 0, 130, "GearCut", "Порог выбора орудия среди находок до GearRoll";
        find_size_min: f64 = 0.5, 0.1, 1.0, "FindSizeMin", "Нижний множитель размера находки";
        find_size_max: f64 = 2.0, 1.0, 5.0, "FindSizeMax", "Верхний множитель размера находки";
        find_level: i32 = 5, 1, 8, "FindLevel", "Верхний уровень найденного предмета";
        price_first: i32 = 5000, 0, 10000000, "PriceFirst", "Предельная цена на первых попытках";
        price_third: i32 = 7500, 0, 10000000, "PriceThird", "Предельная цена на третьей попытке";
        price_fourth: i32 = 10000, 0, 10000000, "PriceFourth", "Предельная цена на четвёртой попытке";
        goods_min: f64 = 2.0, 0.0, 30.0, "GoodsMin", "Нижнее число попыток создать товар";
        goods_max: f64 = 5.0, 0.0, 30.0, "GoodsMax", "Верхнее число попыток создать товар";
        goods_skip: f64 = 0.4, 0.0, 1.0, "GoodsSkip", "Пропуск следующего товара";
        goods_divisor: i32 = 20, 1, 1000, "GoodsDivisor", "Делитель запаса для нижней границы товара";
        goods_small: i32 = 15, 1, 1000, "GoodsSmall", "Делитель запаса для небольшой планеты";
        goods_large: i32 = 7, 1, 1000, "GoodsLarge", "Делитель запаса для крупной планеты";
        goods_split: i32 = 10, 1, 10000, "GoodsSplit", "Порог мелкой партии товара";
        goods_small_parts: i32 = 2, 1, 20, "GoodsSmallParts", "Верх числа частей мелкой партии товара";
        goods_large_parts: i32 = 4, 1, 20, "GoodsLargeParts", "Верх числа частей крупной партии товара";
        ring_radius: i32 = 90, 1, 1000, "RingRadius", "Нижний порог радиуса для крупного кольца";
        other_radius: i32 = 70, 1, 1000, "OtherRadius", "Нижний порог радиуса для малого кольца";
        population_min: f64 = 100000.0, 1.0, 10000000.0, "PopulationMin", "Минимум населения";
        population_max: f64 = 1000000.0, 1.0, 10000000.0, "PopulationMax", "Максимум населения";
        money_min: f64 = 10000.0, 0.0, 10000000.0, "MoneyMin", "Минимальная казна планеты";
        money_max: f64 = 100000.0, 0.0, 10000000.0, "MoneyMax", "Максимальная казна планеты";
        orbits_min: f64 = 1.0, 0.0, 3.0, "OrbitsMin", "Минимум исходных орбит зондов";
        orbits_max: f64 = 3.0, 0.0, 3.0, "OrbitsMax", "Максимум исходных орбит зондов";
        orbit_first: f64 = 0.5, 0.0, 1.0, "OrbitFirst", "Шанс первой добавочной орбиты";
        orbit_second: f64 = 0.8, 0.0, 1.0, "OrbitSecond", "Шанс второй добавочной орбиты";
        inhabited: f64 = 0.7, 0.0, 1.0, "Inhabited", "Заселение планеты при свободном выборе";
        other_race: f64 = 0.2, 0.0, 1.0, "OtherRace", "Смена расы при свободном выборе";
        spin_min: i32 = 60, 1, 255, "SpinMin", "Нижняя граница вращения планеты";
        spin_max: i32 = 100, 1, 255, "SpinMax", "Верхняя граница вращения планеты";
        first_gap: i32 = 350, 10, 1000, "FirstGap", "Отступ первой орбиты";
        planet_gap: i32 = 200, 10, 1000, "PlanetGap", "Отступ следующей орбиты";
        planet_extra: f64 = 200.0, 0.0, 1000.0, "PlanetExtra", "Добавочный отступ ближних орбит";
        asteroids_min: i32 = 8, 0, 100, "AsteroidsMin", "Минимум астероидов до множителя";
        asteroids_max: i32 = 10, 0, 100, "AsteroidsMax", "Максимум астероидов до множителя";
        hidden_asteroids: i32 = 30, 0, 100, "HiddenAsteroids", "Дополнительные астероиды скрытого созвездия";
        inhabited_weight: f32 = 10.0, 0.0, 500.0, "InhabitedWeight", "Вес заселённости при выборе центрального старта";
        terron_weight: f32 = 0.25, 0.0, 10.0, "TerronWeight", "Вес расстояния до Террона при центральном старте";
        planets_min: i32 = 3, 2, 6, "PlanetsMin", "Минимум планет обычной системы";
        planets_max: i32 = 6, 2, 6, "PlanetsMax", "Максимум планет обычной системы";
        center: i32 = 17, 10, 17, "Center", "Минимальное расстояние центров созвездий";
        area_min: f64 = 377.0, 100.0, 377.0, "AreaMin", "Минимальная площадь созвездия";
        area_max: f64 = 1087.5, 1087.5, 2000.0, "AreaMax", "Максимальная площадь созвездия";
        inhabited_ring: f64 = 0.8, 0.0, 1.0, "InhabitedRing", "Первый шанс кольца жилой планеты";
        large_ring: f64 = 0.4, 0.0, 1.0, "LargeRing", "Второй шанс кольца крупной планеты";
        other_ring: f64 = 0.7, 0.0, 1.0, "OtherRing", "Оставшийся шанс кольца жилой планеты";
        dominator_base: i32 = 45, 0, 90, "DominatorBase", "Начальная доля звёзд доминаторов";
        dominator_step: f64 = 1.25, 0.0, 5.0, "DominatorStep", "Прирост за сложность";
        pirate_base: i32 = 8, 0, 50, "PirateBase", "Начальная доля пиратских звёзд";
        pirate_step: i32 = 4, 0, 10, "PirateStep", "Прирост доли за сложность";
    }
}

// Идентификаторы видов и номера столбцов остаются в dom_kit. В файле
// правил настраиваются только численные значения существующих записей.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DominatorKit {
    pub stages: [(i32, [(i32, i32); 9]); 7],
    pub hulls: [(i32, i32); 7],
    pub sizes: [f64; 5],
    pub weights: [[i32; 6]; 13],
}

impl Default for DominatorKit {
    fn default() -> Self {
        use crate::dom_kit as kit;
        Self {
            stages: kit::STAGE,
            hulls: kit::HULL_SIZE,
            sizes: kit::F,
            weights: kit::SETS.map(|set| {
                let mut row = [0; 6];
                for (v, (_, weight)) in row.iter_mut().zip(set) {
                    *v = *weight;
                }
                row
            }),
        }
    }
}
impl DominatorKit {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("DominatorKit");
        for (i, (cap, ranges)) in self.stages.iter_mut().enumerate() {
            let row = i + 1;
            f.key(
                &format!("Stage{row}Limit"),
                cap,
                4,
                100,
                "Порог доли звёзд по ступени",
            )?;
            let columns = [
                ("Hull", 1, 8),
                ("Droid", 1, 8),
                ("Defense", 1, 8),
                ("Weapon", 1, 8),
                ("Engine", 1, 8),
                ("Guns", 0, 5),
                ("DroidChance", 0, 100),
                ("DefenseChance", 0, 100),
                ("SeriesChance", 0, 100),
            ];
            for ((a, b), (col, lo, hi)) in ranges.iter_mut().zip(columns) {
                let key = format!("Stage{row}{col}");
                f.key(
                    &format!("{key}Min"),
                    a,
                    lo,
                    hi,
                    "Нижняя граница по ступени доминатора",
                )?;
                f.key(
                    &format!("{key}Max"),
                    b,
                    lo,
                    hi,
                    "Верхняя граница по ступени доминатора",
                )?;
                if a > b {
                    return Err(format!("DominatorKit.{key}Min={a} больше {key}Max={b}"));
                }
            }
        }
        for (i, (a, b)) in self.hulls.iter_mut().enumerate() {
            let key = format!("Hull{}", i + 1);
            f.key(
                &format!("{key}Min"),
                a,
                1,
                20000,
                "Минимальный корпус по виду доминатора",
            )?;
            f.key(
                &format!("{key}Max"),
                b,
                1,
                20000,
                "Максимальный корпус по виду доминатора",
            )?;
            if a > b {
                return Err(format!("DominatorKit.{key}Min={a} больше {key}Max={b}"));
            }
        }
        for (i, v) in self.sizes.iter_mut().enumerate() {
            f.key(
                &format!("Size{}", i + 1),
                v,
                0.05,
                8.0,
                "Множитель размера снаряжения",
            )?;
        }
        for (i, set) in crate::dom_kit::SETS.iter().enumerate() {
            let mut sum = 0;
            for ((id, _), weight) in set.iter().zip(&mut self.weights[i]) {
                f.key(
                    &format!("Set{}Kind{id}", i + 1),
                    weight,
                    0,
                    10000,
                    "Вес вида орудия в наборе доминатора",
                )?;
                sum += *weight;
            }
            if sum == 0 {
                return Err(format!(
                    "DominatorKit.Set{}Kind{} и остальные веса набора равны нулю",
                    i + 1,
                    set[0].0
                ));
            }
        }
        Ok(())
    }
}
parameters! {
    DominatorGrowth {
        skill_step:f64=8.0,1.0,50.0,"SkillStep","Шаг сложности для роста навыков";
        skill_base:f64=2.0,0.0,6.0,"SkillBase","Базовый верх навыков";
        skill_slope:f64=2.0,0.0,10.0,"SkillSlope","Рост на последнем отрезке";
        skill_limit:i32=65,1,100,"SkillLimit","Базовый порог навыков";
        skill_factor:f64=1.25,0.0,10.0,"SkillFactor","Прибавка к порогу за уровень";
        level_weight:f64=125.0,0.0,1000.0,"LevelWeight","Вес уровня в силе доминатора";
        day_start:f64=300.0,0.0,100000.0,"DayStart","Начало роста силы";
        day_end:f64=22200.0,1.0,1000000.0,"DayEnd","Конец роста силы";
        day_bonus:f64=3000.0,0.0,30000.0,"DayBonus","Наибольшая прибавка к силе за время";
        war_weight:i32=150,0,1000,"WarWeight","Вес исхода войны";
        rear_weight:i32=40,0,1000,"RearWeight","Вес удалённости от фронта";
        reduction:i32=4,1,100,"Reduction","Делитель ослабленной поправки";
        stage_cost:i32=1000,1,100000,"StageCost","Цена ступени силы";
        mid_end:f64=11250.0,1.0,1000000.0,"MidEnd","Конец роста середины диапазона";
        size_min:f64=0.9,0.1,1.0,"SizeMin","Множитель нижней границы размера";
        condition_min:i32=5,0,100,"ConditionMin","Нижняя граница состояния снаряжения";
        hook_cap:i32=7,1,8,"HookCap","Верхний уровень захвата";
    }
}

parameters! {
    NpcProgress {
        need_wealth0: f64 = 0.9, 0.0, 5.0, "NeedWealth0", "Порог общей доли рейнджера с предпочтением 0";
        need_wealth1: f64 = 1.1, 0.0, 5.0, "NeedWealth1", "Порог общей доли рейнджера с предпочтением 1";
        need_wealth2: f64 = 1.2, 0.0, 5.0, "NeedWealth2", "Порог общей доли рейнджера с предпочтением 2";
        need_strength0: f64 = 0.3, 0.0, 1.0, "NeedStrength0", "Порог силы рейнджера с предпочтением 0";
        need_strength1: f64 = 0.5, 0.0, 1.0, "NeedStrength1", "Порог силы рейнджера с предпочтением 1";
        need_strength2: f64 = 0.6, 0.0, 1.0, "NeedStrength2", "Порог силы рейнджера с предпочтением 2";
        promote: f64 = 0.05, 0.0, 1.0, "Promote", "Попытка повысить звание рейнджера";
        money_limit: u32 = 50000, 0, 10000000, "MoneyLimit", "Предел денег для первой выплаты";
        money: f64 = 0.6, 0.0, 1.0, "Money", "Шанс первой выплаты рейнджеру";
        help: f64 = 0.05, 0.0, 1.0, "Help", "Шанс помощи с экипировкой";
        help_rich: f64 = 0.3, 0.0, 1.0, "HelpRich", "Допуск обеспеченного рейнджера к помощи";
        help_any: f64 = 0.01, 0.0, 1.0, "HelpAny", "Безусловная попытка помощи";
        money_roll: f64 = 0.7, 0.0, 5.0, "MoneyRoll", "Размах броска выбора денег вместо улучшения";
        money_cap: i64 = 25000, 0, 10000000, "MoneyCap", "Верх средств для выбора денег";
        improve_poor: f64 = 0.5, 0.0, 1.0, "ImprovePoor", "Улучшение отстающему рейнджеру";
        improve_any: f64 = 0.05, 0.0, 1.0, "ImproveAny", "Улучшение любому рейнджеру";
        weapon: f64 = 0.02, 0.0, 1.0, "Weapon", "Дополнительное орудие рейнджеру";
        weapon_rich: f64 = 0.001, 0.0, 1.0, "WeaponRich", "Допуск обеспеченного к орудию";
        early_win: f64 = 0.4, 0.0, 1.0, "EarlyWin", "Победа над доминатором в начале партии";
        early_seed: i32 = 5, 1, 1000, "EarlySeed", "Делитель зерна для дополнительной попытки";
        early_extra: f64 = 0.8, 0.0, 1.0, "EarlyExtra", "Дополнительная ранняя победа";
        dom_points_min: i32 = 3, 0, 10000, "DomPointsMin", "Минимум очков за доминатора";
        dom_points_max: i32 = 48, 0, 10000, "DomPointsMax", "Максимум очков за доминатора";
        dom_exp_min: i32 = 250, 0, 1000000, "DomExpMin", "Минимум опыта за доминатора";
        dom_exp_max: i32 = 500, 0, 1000000, "DomExpMax", "Максимум опыта за доминатора";
        liberation_roll: i32 = 13, 1, 1000, "LiberationRoll", "Период попытки освобождения по числу побед";
        liberation_chance: f64 = 0.3, 0.0, 1.0, "LiberationChance", "Шанс освобождения в попытке";
        liberation_period: i32 = 20, 1, 1000, "LiberationPeriod", "Период обязательного освобождения";
        liberate_exp_min: i32 = 500, 0, 1000000, "LiberateExpMin", "Минимум опыта за освобождение";
        liberate_exp_max: i32 = 1000, 0, 1000000, "LiberateExpMax", "Максимум опыта за освобождение";
        pirate_win: f64 = 0.1, 0.0, 1.0, "PirateWin", "Шанс победы над пиратом";
        pirate_fights_own: f64 = 0.1, 0.0, 1.0, "PirateFightsOwn", "Допуск пирата против своего";
        piracy: f64 = 0.2, 0.0, 1.0, "Piracy", "Шанс пиратства";
        piracy_other: f64 = 0.2, 0.0, 1.0, "PiracyOther", "Допуск к пиратству при другой карьере";
        experience: f64 = 0.09, 0.0, 1.0, "Experience", "Обычная прибавка опыта";
        leader_ahead: f64 = 0.4, 0.0, 1.0, "LeaderAhead", "Допуск опережающего рейнджера к опыту";
        leader_exp: f64 = 0.3, 0.0, 1.0, "LeaderExp", "Шанс опыта при игроке в лидерах";
        early_day: u32 = 300, 0, 100000, "EarlyDay", "Длительность ранней раздачи опыта";
        early_exp: f64 = 0.3, 0.0, 1.0, "EarlyExp", "Шанс раннего опыта";
        leader_cut: f64 = 20.0, 0.0, 100.0, "LeaderCut", "Порог места игрока для крупной прибавки опыта";
        exp_min: i32 = 100, 0, 100000, "ExpMin", "Минимум опыта рейнджера";
        leader_exp_max: i32 = 1000, 0, 100000, "LeaderExpMax", "Максимум опыта при игроке в лидерах";
        exp_max: i32 = 500, 0, 100000, "ExpMax", "Максимум обычного опыта рейнджера";
        catch_rank: u8 = 5, 0, 7, "CatchRank", "Верх звания отстающего рейнджера";
        catch: f64 = 0.05, 0.0, 1.0, "Catch", "Шанс догоняющей прибавки";
        catch_min: i32 = 2, 0, 10000, "CatchMin", "Минимум очков догоняющему";
        catch_max: i32 = 20, 0, 10000, "CatchMax", "Максимум очков догоняющему";
        award_wins: i32 = 10, 1, 10000, "AwardWins", "Побед над доминаторами на награду";
        award_limit: usize = 5, 0, 1000, "AwardLimit", "Предел наград при сравнении с игроком";
        award_below: f64 = 0.1, 0.0, 1.0, "AwardBelow", "Награда при отставании от игрока";
        award_lead: usize = 5, 0, 1000, "AwardLead", "Запас наград сверх числа у игрока";
        award_close: f64 = 0.004, 0.0, 1.0, "AwardClose", "Награда при небольшом опережении";
        award_alone_limit: usize = 4, 0, 1000, "AwardAloneLimit", "Предел наград при игроке без наград";
        award_alone: f64 = 0.006, 0.0, 1.0, "AwardAlone", "Награда при игроке без наград";
        award_dominators: f64 = 0.004, 0.0, 1.0, "AwardDominators", "Награда по числу побед над доминаторами";
        planet_tech: i32 = 3, 0, 8, "PlanetTech", "Минимум технологий для попытки получить орудие на планете, строго выше";
        planet_gun: f64 = 0.1, 0.0, 1.0, "PlanetGun", "Попытка получить орудие на планете";
        planet_always: i32 = 5, 0, 8, "PlanetAlways", "Допуск к орудию без второго броска, строго выше";
        planet_low: f64 = 0.2, 0.0, 1.0, "PlanetLow", "Допуск к орудию при низких технологиях";
        player_strong: f64 = 0.9, 0.0, 5.0, "PlayerStrong", "Доля силы сильного игрока";
        planet_weak: f64 = 0.7, 0.0, 5.0, "PlanetWeak", "Слабость рейнджера при сильном игроке";
        planet_very_weak: f64 = 0.3, 0.0, 5.0, "PlanetVeryWeak", "Безусловная слабость рейнджера";
        trader_exp: f64 = 0.06, 0.0, 1.0, "TraderExp", "Опыт торговцу";
        trader_promote: f64 = 0.03, 0.0, 1.0, "TraderPromote", "Повышение торговцу";
        limit: u8 = 4, 0, 7, "Limit", "Ограничение догоняющего повышения";
        points_min: i32 = 10, 0, 10000, "PointsMin", "Нижняя граница очков коалиции";
        points_max: i32 = 20, 0, 10000, "PointsMax", "Верхняя граница очков коалиции";
        trader_award: f64 = 0.01, 0.0, 1.0, "TraderAward", "Награда торговцу";
        awards_per_rank: usize = 2, 0, 100, "AwardsPerRank", "Наград на звание";
        clan_difficulty: f64 = 0.2, 0.0, 3.0, "ClanDifficulty", "Поправка шанса пирата клана за сложность";
        clan_base: f64 = 0.6, 0.0, 5.0, "ClanBase", "Начальный множитель шансов клана";
        clan_war_low: f64 = 1.3, 0.0, 5.0, "ClanWarLow", "Поправка при неудачах клана";
        clan_war_high: f64 = 0.7, 0.0, 5.0, "ClanWarHigh", "Поправка при успехах клана";
        clan_strength_step: f64 = 0.1, 0.0, 5.0, "ClanStrengthStep", "Поправка силы клана за сложность";
        clan_strength_base: f64 = 0.6, 0.0, 5.0, "ClanStrengthBase", "База порога силы клана";
        clan_help: f64 = 0.1, 0.0, 1.0, "ClanHelp", "Помощь пирату клана";
        clan_poor: f64 = 0.4, 0.0, 1.0, "ClanPoor", "Условие помощи слабому пирату клана";
        clan_help_any: f64 = 0.1, 0.0, 1.0, "ClanHelpAny", "Допуск любого пирата клана к помощи";
        clan_gun: f64 = 0.05, 0.0, 1.0, "ClanGun", "Дополнительное орудие клана";
        clan_weak: f64 = 0.3, 0.0, 1.0, "ClanWeak", "Доля силы для орудия клана";
        clan_need: f64 = 0.7, 0.0, 1.0, "ClanNeed", "Общая доля для орудия клана";
        clan_gun_any: f64 = 0.001, 0.0, 1.0, "ClanGunAny", "Допуск к орудию клана без отставания";
        clan_exp: f64 = 0.05, 0.0, 1.0, "ClanExp", "Опыт пирату клана";
        pirate_promote: f64 = 0.01, 0.0, 1.0, "PiratePromote", "Пиратское повышение";
        pirate_points_min: i32 = 16, 0, 10000, "PiratePointsMin", "Нижняя граница очков пирата";
        pirate_points_max: i32 = 32, 0, 10000, "PiratePointsMax", "Верхняя граница очков пирата";
        clan_award: f64 = 0.02, 0.0, 1.0, "ClanAward", "Награда пирату клана";
        pirate_help: f64 = 0.2, 0.0, 1.0, "PirateHelp", "Помощь пирату";
        pirate_poor: f64 = 0.7, 0.0, 1.0, "PiratePoor", "Порог помощи слабому пирату";
        pirate_help_any: f64 = 0.3, 0.0, 1.0, "PirateHelpAny", "Помощь любому пирату";
        pirate_gun: f64 = 0.05, 0.0, 1.0, "PirateGun", "Дополнительное орудие пирата";
        pirate_weak: f64 = 0.5, 0.0, 1.0, "PirateWeak", "Порог силы для орудия пирата";
        pirate_need: f64 = 1.0, 0.0, 5.0, "PirateNeed", "Порог общей доли для орудия пирата";
        pirate_gun_any: f64 = 0.001, 0.0, 1.0, "PirateGunAny", "Допуск к орудию пирата без отставания";
        pirate_exp: f64 = 0.2, 0.0, 1.0, "PirateExp", "Опыт пирату";
        pirate_exp_min: i32 = 250, 0, 1000000, "PirateExpMin", "Минимум опыта пирату";
        pirate_exp_max: i32 = 1000, 0, 1000000, "PirateExpMax", "Максимум опыта пирату";
        pirate_coalition: f64 = 0.1, 0.0, 1.0, "PirateCoalition", "Повышение пирата у коалиции";
        pirate_award: f64 = 0.03, 0.0, 1.0, "PirateAward", "Награда пирату";
        warrior_exp: f64 = 0.05, 0.0, 1.0, "WarriorExp", "Опыт военному";
        warrior_promote: f64 = 0.01, 0.0, 1.0, "WarriorPromote", "Повышение военного";
        flag_limit: u8 = 6, 0, 7, "FlagLimit", "Предел повышения флагмана";
        warrior_award: f64 = 0.02, 0.0, 1.0, "WarriorAward", "Награда военному";
        improve_pass: f64 = 0.5, 0.0, 1.0, "ImprovePass", "Попытка улучшить отдельный предмет";
    }
}

type DoubleBonus = (f64, f64, i32, i32, i32, i32);
type GunBonus = ((f64, f64), (f64, f64), i64, (f64, f64), (f64, f64));
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Improvement {
    pub armor: [(i32, i32); 3],
    pub drone: [(i32, i32); 3],
    pub drone_base: i32,
    pub tank: [(f64, f64, i64); 3],
    pub engine: [[DoubleBonus; 3]; 2],
    pub radar: [(i32, i32); 3],
    pub radar_rate: (f64, f64),
    pub scanner: [(i32, i32); 3],
    pub scanner_rate: (f64, f64),
    pub droid: [(i32, i32); 3],
    pub droid_rate: (f64, f64),
    pub hook: [[DoubleBonus; 3]; 2],
    pub defense: [(f64, f64); 3],
    pub weapon: [[GunBonus; 3]; 2],
    pub cost: [f64; 3],
    pub node_rate: f64,
    pub cb_node_rate: f64,
    pub price_divisor: i64,
    /// Орудие флагмана, «подвид 3»: доля дальности `Sf(Id·976247, мин…макс)`.
    pub flagship_range: (f64, f64),
    /// Орудие флагмана, «подвид 3»: прибавка `√(баз_дальн² + k) − баз_дальн`.
    pub flagship_range_square: f64,
}
impl Default for Improvement {
    fn default() -> Self {
        Self {
            armor: [(1, 2), (2, 3), (3, 4)],
            drone: [(3, 7), (8, 12), (13, 17)],
            drone_base: 500,
            tank: [(0.05, 0.10, 1), (0.10, 0.15, 3), (0.15, 0.20, 5)],
            engine: [
                [
                    (0.01, 0.05, 10, 30, 1, 2),
                    (0.02, 0.06, 30, 60, 2, 4),
                    (0.03, 0.07, 50, 80, 3, 7),
                ],
                [
                    (0.01, 0.03, 10, 20, 2, 5),
                    (0.01, 0.04, 20, 40, 5, 7),
                    (0.01, 0.05, 30, 50, 7, 12),
                ],
            ],
            radar: [(100, 200), (300, 400), (400, 500)],
            radar_rate: (0.05, 0.10),
            scanner: [(1, 3), (3, 5), (5, 7)],
            scanner_rate: (0.05, 0.10),
            droid: [(1, 4), (4, 7), (7, 10)],
            droid_rate: (0.07, 0.12),
            hook: [
                [
                    (0.07, 0.12, 5, 10, 2, 4),
                    (0.07, 0.12, 10, 15, 5, 7),
                    (0.07, 0.12, 15, 20, 8, 10),
                ],
                [
                    (0.01, 0.05, 2, 3, 10, 15),
                    (0.01, 0.05, 3, 4, 15, 20),
                    (0.01, 0.05, 4, 5, 20, 25),
                ],
            ],
            defense: [(0.01, 0.03), (0.02, 0.04), (0.03, 0.05)],
            weapon: [
                [
                    ((0.07, 0.12), (0.1, 0.2), 1, (0.02, 0.05), (0.02, 0.04)),
                    ((0.07, 0.12), (0.2, 0.3), 2, (0.02, 0.05), (0.03, 0.04)),
                    ((0.07, 0.12), (0.3, 0.4), 3, (0.02, 0.05), (0.04, 0.06)),
                ],
                [
                    ((0.03, 0.06), (0.05, 0.10), 1, (0.04, 0.07), (0.03, 0.06)),
                    ((0.06, 0.08), (0.1, 0.15), 2, (0.04, 0.07), (0.03, 0.06)),
                    ((0.03, 0.06), (0.15, 0.20), 3, (0.04, 0.07), (0.08, 0.11)),
                ],
            ],
            cost: [0.3, 0.6, 1.2],
            node_rate: 0.01,
            cb_node_rate: 0.015,
            price_divisor: 2,
            flagship_range: (0.12, 0.18),
            flagship_range_square: 90_000.0,
        }
    }
}
impl Fields {
    fn pair<T: Display + FromStr + PartialOrd + Copy>(
        &mut self,
        key: &str,
        ab: &mut (T, T),
        lo: T,
        hi: T,
        desc: &str,
    ) -> Result<(), String> {
        let a = format!("{key}Min");
        let b = format!("{key}Max");
        self.key(&a, &mut ab.0, lo, hi, desc)?;
        self.key(&b, &mut ab.1, lo, hi, desc)?;
        self.ordered(&a, ab.0, &b, ab.1)
    }
}
impl Improvement {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Improvement");
        let flat = "Прибавка к характеристике при улучшении";
        let rate = "Доля характеристики при улучшении";
        f.key(
            "DroneBase",
            &mut self.drone_base,
            1,
            10000,
            "Нижняя граница размера корпуса транклюкатора для расчёта прибавки",
        )?;
        f.key(
            "CbNodeRate",
            &mut self.cb_node_rate,
            0.0,
            1.0,
            "Доля цены в узлах на базе союзных доминаторов",
        )?;
        f.key(
            "NodeRate",
            &mut self.node_rate,
            0.0,
            1.0,
            "Доля цены в узлах на научной базе",
        )?;
        f.key(
            "PriceDivisor",
            &mut self.price_divisor,
            1,
            100,
            "Делитель прибавки к цене предмета",
        )?;
        f.pair("FlagshipRange", &mut self.flagship_range, 0.0, 1.0, rate)?;
        f.key(
            "FlagshipRangeSquare",
            &mut self.flagship_range_square,
            0.0,
            1.0e7,
            "Прибавка к дальности орудия флагмана: √(база² + k) − база",
        )?;
        f.pair("RadarRate", &mut self.radar_rate, 0.0, 1.0, rate)?;
        f.pair("ScannerRate", &mut self.scanner_rate, 0.0, 1.0, rate)?;
        f.pair("DroidRate", &mut self.droid_rate, 0.0, 1.0, rate)?;
        for (i, g) in ["Small", "Medium", "Large"].iter().enumerate() {
            f.key(
                &format!("{g}Cost"),
                &mut self.cost[i],
                0.0,
                10.0,
                "Доля цены улучшения на базе и в прибавке к стоимости",
            )?;
            for (name, p, max) in [
                ("Armor", &mut self.armor[i], 100),
                ("DronePercent", &mut self.drone[i], 100),
                ("Radar", &mut self.radar[i], 5000),
                ("Scanner", &mut self.scanner[i], 255),
                ("Droid", &mut self.droid[i], 255),
            ] {
                f.pair(&format!("{g}{name}"), p, 0, max, flat)?;
            }
            f.pair(&format!("{g}Defense"), &mut self.defense[i], 0.0, 0.5, rate)?;
            let (a, b, c) = &mut self.tank[i];
            let mut tank = (*a, *b);
            f.pair(&format!("{g}TankRate"), &mut tank, 0.0, 1.0, rate)?;
            (*a, *b) = tank;
            f.key(&format!("{g}TankAdd"), c, 0, 255, flat)?;
            for j in 0..2 {
                let key = format!("{g}Type{}", j + 1);
                for (name, first, second, p) in [
                    ("Engine", "Speed", "Jump", &mut self.engine[j][i]),
                    ("Hook", "Power", "Range", &mut self.hook[j][i]),
                ] {
                    let mut a = (p.0, p.1);
                    let mut b = (p.2, p.3);
                    let mut c = (p.4, p.5);
                    f.pair(&format!("{key}{name}Rate"), &mut a, 0.0, 1.0, rate)?;
                    f.pair(&format!("{key}{name}{first}"), &mut b, 0, 2000, flat)?;
                    f.pair(&format!("{key}{name}{second}"), &mut c, 0, 255, flat)?;
                    *p = (a.0, a.1, b.0, b.1, c.0, c.1);
                }
                let (x, y, add, r, q) = &mut self.weapon[j][i];
                for (name, p) in [
                    ("Damage", x),
                    ("DamageBase", y),
                    ("Range", r),
                    ("RangeBase", q),
                ] {
                    f.pair(&format!("{key}Weapon{name}"), p, 0.0, 1.0, rate)?;
                }
                f.key(&format!("{key}WeaponAdd"), add, 0, 1000, flat)?;
            }
        }
        Ok(())
    }
}

// Вид и порядок предметов, наличие броска и маски рас определяет строка
// таблицы. В правилах меняются только величины, с тем же числом тяг.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StartRow {
    pub money: (f64, f64),
    pub hull: (i32, i32),
    pub level: i32,
    pub condition: Option<(i32, i32)>,
    pub goods: Option<(i32, i32)>,
    pub relations: [Option<(i32, Option<i32>)>; 3],
    pub gear: [Option<StartGear>; 7],
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StartGear {
    pub size: i32,
    pub level: i32,
    pub condition: Option<(i32, i32)>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartingKit {
    pub rows: [StartRow; 25],
    pub items: [(i32, i32); 12],
    pub cash: [f64; 4],
    pub cash_decay: f64,
    pub charm: f64,
    pub cargo_divisor: i32,
    pub special_divisor: i32,
    pub reserve: f64,
    pub extra: [i32; 3],
}
impl Default for StartingKit {
    fn default() -> Self {
        Self {
            rows: std::array::from_fn(crate::newgame_start::start_row),
            items: std::array::from_fn(|i| {
                let (_, _, size, level) = crate::newgame_start::start_item(i as u8 + 1);
                (size, level)
            }),
            cash: [4000.0, 1300.0, 800.0, 400.0],
            cash_decay: 0.5,
            charm: 0.2,
            cargo_divisor: 2,
            special_divisor: 4,
            reserve: 15.0,
            extra: [30, 10, 5],
        }
    }
}
impl StartingKit {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("StartingKit");
        for (i, x) in self.cash.iter_mut().enumerate() {
            f.key(
                &format!("Cash{i}"),
                x,
                0.0,
                10000000.0,
                "Начальный капитал по сложности",
            )?;
        }
        f.key(
            "CashDecay",
            &mut self.cash_decay,
            0.0,
            1.0,
            "Спад средств после третьего уровня",
        )?;
        f.key(
            "Charm",
            &mut self.charm,
            0.0,
            5.0,
            "Прибавка за единицу обаяния",
        )?;
        f.key(
            "CargoDivisor",
            &mut self.cargo_divisor,
            1,
            1000,
            "Делитель цены складского товара",
        )?;
        f.key(
            "SpecialDivisor",
            &mut self.special_divisor,
            1,
            1000,
            "Делитель цены складского товара П4",
        )?;
        f.key(
            "Reserve",
            &mut self.reserve,
            0.0,
            1000.0,
            "Минимум свободного места до поправки за сложность",
        )?;
        for (i, v) in self.extra.iter_mut().enumerate() {
            f.key(
                &format!("Extra{i}"),
                v,
                0,
                1000,
                "Добавочный объём корпуса по сложности",
            )?;
        }
        for (i, (size, level)) in self.items.iter_mut().enumerate() {
            let k = i + 1;
            f.key(
                &format!("Item{k}Size"),
                size,
                1,
                2000,
                "Размер выбранного предмета",
            )?;
            f.key(
                &format!("Item{k}Level"),
                level,
                1,
                8,
                "Уровень выбранного предмета",
            )?;
        }
        for (i, row) in self.rows.iter_mut().enumerate() {
            let key = format!("Race{}Character{}", i / 5, i % 5 + 1);
            f.pair(
                &format!("{key}Money"),
                &mut row.money,
                0.0,
                100.0,
                "Множитель стартовых денег",
            )?;
            f.pair(
                &format!("{key}Hull"),
                &mut row.hull,
                1,
                20000,
                "Размер стартового корпуса",
            )?;
            f.key(
                &format!("{key}Level"),
                &mut row.level,
                1,
                8,
                "Уровень стартового корпуса",
            )?;
            if let Some(ab) = &mut row.condition {
                f.pair(
                    &format!("{key}HullRoll"),
                    ab,
                    1,
                    20000,
                    "Тяга прочности до пересчёта",
                )?;
            }
            if let Some(ab) = &mut row.goods {
                f.pair(
                    &format!("{key}Goods"),
                    ab,
                    1,
                    100000,
                    "Количество товара на складе",
                )?;
            }
            for (j, rel) in row.relations.iter_mut().enumerate() {
                let Some((v, b)) = rel else { continue };
                let name = format!("{key}Relation{}", j + 1);
                let desc = "Начальная поправка или граница отношения";
                if let Some(hi) = b {
                    let mut pair = (*v, *hi);
                    f.pair(&name, &mut pair, 0, 100, desc)?;
                    (*v, *hi) = pair;
                } else {
                    f.key(&name, v, 0, 100, desc)?;
                }
            }
            for (j, entry) in row.gear.iter_mut().enumerate() {
                let Some(it) = entry else { continue };
                let name = format!("{key}Gear{}", j + 1);
                f.key(
                    &format!("{name}Size"),
                    &mut it.size,
                    1,
                    2000,
                    "Размер предмета стартового набора",
                )?;
                f.key(
                    &format!("{name}Level"),
                    &mut it.level,
                    1,
                    8,
                    "Уровень предмета стартового набора",
                )?;
                if let Some(ab) = &mut it.condition {
                    f.pair(
                        &format!("{name}Condition"),
                        ab,
                        0,
                        100,
                        "Состояние стартового предмета",
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Medicine {
    pub(crate) illnesses: [crate::health::Ill; 12],
    pub stimulants: [(i32, f64); 12],
    pub first_day: i32,
    pub radiation_days: i32,
    pub chance_factor: f64,
    pub growth_factor: f64,
    pub growth_base: f64,
    pub duration: (f64, f64),
    pub active_duration: (f64, f64),
}
impl Default for Medicine {
    fn default() -> Self {
        Self {
            illnesses: crate::health::ILLS,
            stimulants: crate::health::STIMS,
            first_day: 300,
            radiation_days: 30,
            chance_factor: 2.0,
            growth_factor: 2.0,
            growth_base: 0.01,
            duration: (0.5, 3.0),
            active_duration: (0.9, 2.0),
        }
    }
}
impl Medicine {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Medicine");
        f.key(
            "FirstDay",
            &mut self.first_day,
            0,
            100000,
            "Первый день заражения",
        )?;
        f.key(
            "RadiationDays",
            &mut self.radiation_days,
            1,
            100000,
            "Срок облучения при запросе скрипта, ShipHealthFactor",
        )?;
        f.key(
            "ChanceFactor",
            &mut self.chance_factor,
            0.0,
            100.0,
            "Множитель шанса заражения",
        )?;
        f.key(
            "GrowthFactor",
            &mut self.growth_factor,
            0.0,
            100.0,
            "Множитель роста болезни",
        )?;
        f.key(
            "GrowthBase",
            &mut self.growth_base,
            0.0,
            100.0,
            "Постоянный рост болезни",
        )?;
        f.pair(
            "ActiveDuration",
            &mut self.active_duration,
            0.01,
            20.0,
            "Множители срока развившейся болезни",
        )?;
        f.pair(
            "Duration",
            &mut self.duration,
            0.01,
            20.0,
            "Множители срока болезни",
        )?;
        for (i, ill) in self.illnesses.iter_mut().enumerate() {
            let k = format!("Illness{}", i + 1);
            f.pair(
                &format!("{k}Rating"),
                &mut ill.steps,
                1,
                5,
                "Ступени рейтинга при заражении",
            )?;
            f.pair(
                &format!("{k}Rank"),
                &mut ill.ranks,
                0,
                7,
                "Звания при заражении",
            )?;
            f.key(
                &format!("{k}Class"),
                &mut ill.class,
                1,
                5,
                "Класс цены лечения",
            )?;
            f.key(
                &format!("{k}Growth"),
                &mut ill.growth,
                0.0,
                1000.0,
                "Рост болезни",
            )?;
            f.key(
                &format!("{k}Days"),
                &mut ill.len,
                1,
                100000,
                "Срок болезни в сутках",
            )?;
            f.key(
                &format!("{k}Chance"),
                &mut ill.chance,
                0.0,
                1.0,
                "Шанс заражения",
            )?;
        }
        for (i, (days, chance)) in self.stimulants.iter_mut().enumerate() {
            let k = format!("Stim{}", i + 13);
            f.key(
                &format!("{k}Days"),
                days,
                1,
                100000,
                "Срок действия стимулятора",
            )?;
            f.key(
                &format!("{k}Chance"),
                chance,
                0.0,
                1.0,
                "Шанс предложения в медцентре",
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArtifactRules {
    pub(crate) rows: [crate::loot::ArtRow; 32],
    pub(crate) other: crate::loot::ArtRow,
    pub hull: (f64, f64),
    pub tech: (f64, f64),
}
impl Default for ArtifactRules {
    fn default() -> Self {
        Self {
            rows: crate::loot::ART,
            other: crate::loot::CUSTOM_ART,
            hull: (375.0, 1000.0),
            tech: (4.0, 8.0),
        }
    }
}
impl ArtifactRules {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Artifacts");
        f.pair(
            "Hull",
            &mut self.hull,
            0.0,
            100000.0,
            "Границы размера корпуса для веса артефакта Б",
        )?;
        f.pair(
            "Tech",
            &mut self.tech,
            1.0,
            8.0,
            "Границы уровня для цены артефакта Б",
        )?;
        for (i, row) in self
            .rows
            .iter_mut()
            .chain(std::iter::once(&mut self.other))
            .enumerate()
        {
            let key = if i == 32 {
                "Custom".to_owned()
            } else {
                format!("Kind{}", i + 10)
            };
            if i != 32 {
                f.key(
                    &format!("{key}Size"),
                    &mut row.0,
                    1,
                    10000,
                    "Базовый вес артефакта Б",
                )?;
            }
            let mut extra = (row.1, row.2);
            let mut factors = (row.3, row.4);
            let mut costs = (row.5, row.6);
            f.pair(
                &format!("{key}Extra"),
                &mut extra,
                0,
                10000,
                "Случайная прибавка к весу Б",
            )?;
            f.pair(
                &format!("{key}Factor"),
                &mut factors,
                0.0,
                100.0,
                "Множитель прибавки по корпусу Б",
            )?;
            f.pair(
                &format!("{key}Price"),
                &mut costs,
                0,
                10000000,
                "Базовая цена артефакта Б",
            )?;
            f.key(
                &format!("{key}Tech"),
                &mut row.7,
                0.0,
                100.0,
                "Множитель цены за технологию Б",
            )?;
            (row.1, row.2) = extra;
            (row.3, row.4) = factors;
            (row.5, row.6) = costs;
        }
        Ok(())
    }
}

parameters! {
    Appraisal {
        speed_floor: f64 = 100.0, 1.0, 1000.0, "SpeedFloor", "Минимальная скорость для оценки дальности";
        blind_missile: f64 = 0.1, 0.0, 1.0, "BlindMissile", "Доля ракетного урона без радара";
        shield_floor: f64 = 5.0, 0.01, 100.0, "ShieldFloor", "Нижняя граница делителя защиты";
        shield_pivot: f64 = 45.0, 1.0, 100.0, "ShieldPivot", "Порог второй поправки защиты";
        hook_cap: f64 = 250.0, 0.0, 5000.0, "HookCap", "Верхний предел линейной части оценки захвата";
        hook_factor: f64 = 0.1, 0.0, 10.0, "HookFactor", "Коэффициент дополнительной части оценки захвата";
        size_limit: f64 = 4.0, 1.01, 100.0, "SizeLimit", "Максимум массы в средних корпусах";
        size_low: f64 = 0.333, 0.0, 1.0, "SizeLow", "Доля оценки при предельной массе";
        hull_part: f64 = 0.1, 0.0, 1.0, "HullPart", "Доля корпуса при оценке массы";
        frag_floor: f64 = 0.1, 0.001, 10.0, "FragFloor", "Минимальный делитель (хрупкость корпуса) в оценке дроида у всех видов кораблей";
        trader_bonus: f64 = 1.3, 0.0, 10.0, "TraderBonus", "Предпочтение торговца по специализации";
        pirate_speed_ratio: f64 = 1.2, 0.0, 10.0, "PirateSpeedRatio", "Поправка пирата на соотношение скоростей";
        pirate_bonus: f64 = 1.3, 0.0, 10.0, "PirateBonus", "Предпочтение пирата по специализации";
        pirate_penalty: f64 = 0.7, 0.0, 10.0, "PiratePenalty", "Ослабление оценки урона пиратом";
        ranger_bonus: f64 = 1.3, 0.0, 10.0, "RangerBonus", "Предпочтение рейнджера по карьере";
        trader_noise: i32 = 20, 0, 99, "TraderNoise", "Размах шума у торговца";
        pirate_noise: i32 = 25, 0, 99, "PirateNoise", "Размах шума у пирата";
        ranger_noise: i32 = 15, 0, 99, "RangerNoise", "Размах шума у рейнджера";
        warrior_noise: i32 = 10, 0, 99, "WarriorNoise", "Размах шума у воина";
        trader_armor: f64 = 150.0, 0.0, 5000.0, "TraderArmor", "Вес брони у торговца";
        trader_fuel: f64 = 3.5, 0.0, 5000.0, "TraderFuel", "Вес топлива у торговца";
        trader_speed: f64 = 1.1, 0.0, 5000.0, "TraderSpeed", "Вес скорости у торговца";
        trader_jump: f64 = 30.0, 0.0, 5000.0, "TraderJump", "Вес прыжка у торговца";
        trader_radar: f64 = 0.07, 0.0, 5000.0, "TraderRadar", "Вес радара у торговца";
        trader_scanner: f64 = 3.0, 0.0, 5000.0, "TraderScanner", "Вес сканера у торговца";
        trader_scan_tag: f64 = 20.0, 0.0, 5000.0, "TraderScanTag", "Вес метки сканера у торговца";
        trader_droid: f64 = 8.0, 0.0, 5000.0, "TraderDroid", "Вес дроида у торговца";
        trader_shield: f64 = 6.0, 0.0, 5000.0, "TraderShield", "Вес защиты у торговца";
        trader_damage: f64 = 9.0, 0.0, 5000.0, "TraderDamage", "Вес урона у торговца";
        trader_missile: f64 = 9.0, 0.0, 5000.0, "TraderMissile", "Вес ракетного урона у торговца";
        trader_range: f64 = 1.2, 0.0, 5000.0, "TraderRange", "Вес дальности у торговца";
        trader_mass: f64 = 5500.0, 0.0, 100000.0, "TraderMass", "Вес массы у торговца";
        trader_hull_part: f64 = 0.2, 0.0, 1.0, "TraderHullPart", "Доля корпуса при оценке массы у торговца";
        pirate_armor: f64 = 150.0, 0.0, 5000.0, "PirateArmor", "Вес брони у пирата";
        pirate_fuel: f64 = 2.0, 0.0, 5000.0, "PirateFuel", "Вес топлива у пирата";
        pirate_speed: f64 = 1.2, 0.0, 5000.0, "PirateSpeed", "Вес скорости у пирата";
        pirate_jump: f64 = 20.0, 0.0, 5000.0, "PirateJump", "Вес прыжка у пирата";
        pirate_radar: f64 = 0.05, 0.0, 5000.0, "PirateRadar", "Вес радара у пирата";
        pirate_scanner: f64 = 10.0, 0.0, 5000.0, "PirateScanner", "Вес сканера у пирата";
        pirate_scan_tag: f64 = 35.0, 0.0, 5000.0, "PirateScanTag", "Вес метки сканера у пирата";
        pirate_droid: f64 = 10.0, 0.0, 5000.0, "PirateDroid", "Вес дроида у пирата";
        pirate_hook: f64 = 1.3, 0.0, 5000.0, "PirateHook", "Вес захвата у пирата";
        pirate_shield: f64 = 5.0, 0.0, 5000.0, "PirateShield", "Вес защиты у пирата";
        pirate_damage: f64 = 12.0, 0.0, 5000.0, "PirateDamage", "Вес урона у пирата";
        pirate_missile: f64 = 12.0, 0.0, 5000.0, "PirateMissile", "Вес ракетного урона у пирата";
        pirate_hook_range: f64 = 0.1, 0.0, 5000.0, "PirateHookRange", "Вес дальности захвата у пирата";
        pirate_mass: f64 = 6000.0, 0.0, 100000.0, "PirateMass", "Вес массы у пирата";
        ranger_armor: f64 = 200.0, 0.0, 5000.0, "RangerArmor", "Вес брони у рейнджера";
        ranger_fuel: f64 = 2.5, 0.0, 5000.0, "RangerFuel", "Вес топлива у рейнджера";
        ranger_jump: f64 = 25.0, 0.0, 5000.0, "RangerJump", "Вес прыжка у рейнджера";
        ranger_radar: f64 = 0.063, 0.0, 5000.0, "RangerRadar", "Вес радара у рейнджера";
        ranger_scanner: f64 = 5.0, 0.0, 5000.0, "RangerScanner", "Вес сканера у рейнджера";
        ranger_scan_tag: f64 = 20.0, 0.0, 5000.0, "RangerScanTag", "Вес метки сканера у рейнджера";
        ranger_droid: f64 = 10.0, 0.0, 5000.0, "RangerDroid", "Вес дроида у рейнджера";
        ranger_hook: f64 = 1.5, 0.0, 5000.0, "RangerHook", "Вес захвата у рейнджера";
        ranger_shield: f64 = 5.0, 0.0, 5000.0, "RangerShield", "Вес защиты у рейнджера";
        ranger_damage: f64 = 10.0, 0.0, 5000.0, "RangerDamage", "Вес урона у рейнджера";
        ranger_missile: f64 = 10.0, 0.0, 5000.0, "RangerMissile", "Вес ракетного урона у рейнджера";
        ranger_hook_range: f64 = 0.15, 0.0, 5000.0, "RangerHookRange", "Вес дальности захвата у рейнджера";
        ranger_mass: f64 = 5000.0, 0.0, 100000.0, "RangerMass", "Вес массы у рейнджера";
        warrior_armor: f64 = 200.0, 0.0, 5000.0, "WarriorArmor", "Вес брони у военного";
        warrior_fuel: f64 = 0.5, 0.0, 5000.0, "WarriorFuel", "Вес топлива у военного";
        flag_fuel: f64 = 0.25, 0.0, 5000.0, "FlagFuel", "Вес топлива у флагмана";
        warrior_speed: f64 = 0.2, 0.0, 5000.0, "WarriorSpeed", "Вес скорости у военного";
        warrior_jump: f64 = 5.0, 0.0, 5000.0, "WarriorJump", "Вес прыжка у военного";
        warrior_radar: f64 = 0.025, 0.0, 5000.0, "WarriorRadar", "Вес радара у военного";
        flag_radar: f64 = 0.0375, 0.0, 5000.0, "FlagRadar", "Вес радара у флагмана";
        warrior_scanner: f64 = 3.0, 0.0, 5000.0, "WarriorScanner", "Вес сканера у военного";
        warrior_scan_tag: f64 = 30.0, 0.0, 5000.0, "WarriorScanTag", "Вес метки сканера у военного";
        warrior_droid: f64 = 10.0, 0.0, 5000.0, "WarriorDroid", "Вес дроида у военного";
        flag_droid: f64 = 1.5, 0.0, 5000.0, "FlagDroid", "Вес дроида у флагмана";
        warrior_hook: f64 = 1.3, 0.0, 5000.0, "WarriorHook", "Вес захвата у военного";
        warrior_shield: f64 = 5.0, 0.0, 5000.0, "WarriorShield", "Вес защиты у военного";
        warrior_damage: f64 = 12.0, 0.0, 5000.0, "WarriorDamage", "Вес урона у военного";
        warrior_missile: f64 = 12.0, 0.0, 5000.0, "WarriorMissile", "Вес ракетного урона у военного";
        flag_range: f64 = 3.0, 0.0, 5000.0, "FlagRange", "Вес дальности у флагмана";
        warrior_range: f64 = 1.5, 0.0, 5000.0, "WarriorRange", "Вес дальности у военного";
        warrior_mass: f64 = 1000.0, 0.0, 100000.0, "WarriorMass", "Вес массы у военного";
        base_fuel: f64 = 2.5, 0.0, 5000.0, "BaseFuel", "Вес топлива у доминатора";
        base_jump: f64 = 25.0, 0.0, 5000.0, "BaseJump", "Вес прыжка у доминатора";
        base_radar: f64 = 0.05, 0.0, 5000.0, "BaseRadar", "Вес радара у доминатора";
        base_scanner: f64 = 5.0, 0.0, 5000.0, "BaseScanner", "Вес сканера у доминатора";
        drone_armor: f64 = 200.0, 0.0, 5000.0, "DroneArmor", "Вес брони у дрона";
        drone_scan_tag: f64 = 20.0, 0.0, 5000.0, "DroneScanTag", "Вес метки сканера у дрона";
        drone_droid: f64 = 10.0, 0.0, 5000.0, "DroneDroid", "Вес дроида у дрона";
        drone_shield: f64 = 5.0, 0.0, 5000.0, "DroneShield", "Вес защиты у дрона";
        drone_damage: f64 = 10.0, 0.0, 5000.0, "DroneDamage", "Вес урона у дрона";
        drone_missile: f64 = 10.0, 0.0, 5000.0, "DroneMissile", "Вес ракетного урона у дрона";
        drone_hook_range: f64 = 0.1, 0.0, 5000.0, "DroneHookRange", "Вес дальности захвата у дрона";
        drone_mass: f64 = 5000.0, 0.0, 100000.0, "DroneMass", "Вес массы у дрона";
        station_armor: f64 = 300.0, 0.0, 5000.0, "StationArmor", "Вес брони у станции";
        station_scan_tag: f64 = 20.0, 0.0, 5000.0, "StationScanTag", "Вес метки сканера у станции";
        station_droid: f64 = 20.0, 0.0, 5000.0, "StationDroid", "Вес дроида у станции";
        station_shield: f64 = 8.0, 0.0, 5000.0, "StationShield", "Вес защиты у станции";
        station_damage: f64 = 10.0, 0.0, 5000.0, "StationDamage", "Вес урона у станции";
        station_missile: f64 = 10.0, 0.0, 5000.0, "StationMissile", "Вес ракетного урона у станции";
        station_hook_range: f64 = 1.5, 0.0, 5000.0, "StationHookRange", "Вес дальности захвата у станции";
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Relations {
    pub table: [[i32; 8]; 8],
    pub friend: [f64; 5],
    pub pirate: [f64; 5],
}
impl Default for Relations {
    fn default() -> Self {
        use crate::ai::relation;
        Self {
            table: relation::TABLE,
            friend: relation::FRIEND,
            pirate: relation::PIRATE,
        }
    }
}
impl Relations {
    pub(crate) fn between(&self, who: i32, to: i32) -> u8 {
        let at = |x: i32| usize::try_from(x).ok().filter(|x| *x < 8).unwrap_or(6);
        self.table[at(who)][at(to)] as u8
    }
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Relations");
        for (i, row) in self.table.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                f.key(
                    &format!("Owner{i}To{j}"),
                    v,
                    0,
                    100,
                    "Отношение по владельцу и расе",
                )?;
            }
        }
        for i in 0..5 {
            f.key(
                &format!("Friend{i}"),
                &mut self.friend[i],
                0.01,
                10.0,
                "Дружественность расы",
            )?;
            f.key(
                &format!("Pirate{i}"),
                &mut self.pirate[i],
                0.01,
                10.0,
                "Пиратство расы",
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spawn {
    pub career: [i32; 2],
    pub status: [[u8; 3]; 3],
    pub advance: [[u8; 3]; 3],
    pub series: [(f64, f64); 3],
    pub weights: [[i32; 7]; 5],
    pub skills: [[f64; 8]; 3],
    pub radar: [i32; 3],
    pub start: [f64; 4],
    pub trader: [i32; 2],
    pub window: (f64, f64),
    pub threshold: (f64, f64),
    pub battle: i32,
    pub empty: f64,
    pub delay: f64,
    pub decay: f64,
    pub limit: f64,
    pub deduction: f64,
    pub addition: f64,
}
impl Default for Spawn {
    fn default() -> Self {
        use crate::birth;
        Self {
            career: [39, 49],
            status: [[90, 5, 5], [30, 40, 30], [30, 30, 40]],
            advance: [[90, 0, 0], [0, 70, 0], [0, 0, 90]],
            series: birth::SERIES.map(|(_, _, base, limit)| (base, limit)),
            weights: birth::DOMINATOR_WEIGHTS,
            skills: birth::RANGER_SKILLS.map(|row| {
                let mut values = [0.0; 8];
                for (dst, (_, k)) in values.iter_mut().zip(row) {
                    *dst = *k;
                }
                values
            }),
            radar: [45, 30, 21],
            start: [2.0, 2.2, 2.6, 3.0],
            trader: [45, 79],
            window: (300.0, 11250.0),
            threshold: (40.0, 80.0),
            battle: 10,
            empty: 0.2,
            delay: 81.0,
            decay: 0.333,
            limit: 10.0,
            deduction: 3.0,
            addition: 3.0,
        }
    }
}
impl Spawn {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Spawn");
        f.key(
            "FirstEnd",
            &mut self.career[0],
            0,
            100,
            "Верхний порог первой карьеры",
        )?;
        f.key(
            "SecondEnd",
            &mut self.career[1],
            0,
            100,
            "Верхний порог второй карьеры",
        )?;
        f.ordered("FirstEnd", self.career[0], "SecondEnd", self.career[1])?;
        for (name, values, desc) in [
            ("Status", &mut self.status, "Статус по карьере рейнджера"),
            (
                "Advance",
                &mut self.advance,
                "Развитие по карьере рейнджера",
            ),
        ] {
            for (i, row) in values.iter_mut().enumerate() {
                for (j, v) in row.iter_mut().enumerate() {
                    f.key(&format!("{name}{i}Part{j}"), v, 0, 100, desc)?;
                }
            }
        }
        for (i, (chance, limit)) in self.series.iter_mut().enumerate() {
            f.key(
                &format!("Series{i}Chance"),
                chance,
                0.0,
                100.0,
                "База шанса рождения серии",
            )?;
            f.key(
                &format!("Series{i}Limit"),
                limit,
                0.0,
                100.0,
                "База предела численности серии",
            )?;
        }
        for (i, row) in self.weights.iter_mut().enumerate() {
            for (j, w) in row.iter_mut().enumerate() {
                f.key(
                    &format!("Level{}Kind{}", i + 1, j + 1),
                    w,
                    0,
                    100000,
                    "Вес вида при рождении доминатора",
                )?;
            }
            if !row.iter().enumerate().any(|(j, &v)| j != 5 && v > 0) {
                return Err(format!(
                    "Spawn.Level{}Kind1 и остальные веса кроме Бертора равны нулю",
                    i + 1
                ));
            }
        }
        for (i, row) in self.skills.iter_mut().enumerate() {
            for (j, (value, (slot, _))) in row
                .iter_mut()
                .zip(crate::birth::RANGER_SKILLS[i])
                .enumerate()
            {
                let key = format!("Career{i}Roll{}Skill{slot}", j + 1);
                f.key(
                    &key,
                    value,
                    0.0,
                    2.0,
                    "Навык при рождении рейнджера. До 1 шанс, 1 и 2 гарантированное число очков",
                )?;
                if *value > 1.0 && *value != 2.0 {
                    return Err(format!(
                        "Spawn.{key}={value} больше единицы и не равно двум"
                    ));
                }
            }
        }
        for (i, v) in self.radar.iter_mut().enumerate() {
            f.key(
                &format!("Radar{}", i + 2),
                v,
                1,
                1000,
                "Размер радара по броску",
            )?;
        }
        for (i, v) in self.start.iter_mut().enumerate() {
            f.key(
                &format!("Initial{i}"),
                v,
                0.0,
                20.0,
                "Порог заселения доминаторами в начале партии",
            )?;
        }
        f.key(
            "Transport",
            &mut self.trader[0],
            0,
            100,
            "Последнее значение броска транспорта",
        )?;
        f.key(
            "Liner",
            &mut self.trader[1],
            0,
            100,
            "Последнее значение броска лайнера",
        )?;
        f.ordered("Transport", self.trader[0], "Liner", self.trader[1])?;
        f.pair(
            "Day",
            &mut self.window,
            0.0,
            1000000.0,
            "Сроки изменения порога доли доминаторов",
        )?;
        f.pair(
            "Threshold",
            &mut self.threshold,
            1.0,
            99.0,
            "Порог доли доминаторов",
        )?;
        f.key(
            "Battle",
            &mut self.battle,
            0,
            100,
            "Прибавка к шансу при бое",
        )?;
        f.key(
            "Empty",
            &mut self.empty,
            0.0,
            1.0,
            "Доля шанса при отсутствии кораблей серии",
        )?;
        f.key("Delay", &mut self.delay, 1.0, 10000.0, "Начальная задержка")?;
        f.key(
            "Decay",
            &mut self.decay,
            0.001,
            1.0,
            "Спад задержки со сложностью",
        )?;
        f.key(
            "Limit",
            &mut self.limit,
            0.0,
            100.0,
            "Предел для трети звёзд",
        )?;
        f.key(
            "Deduction",
            &mut self.deduction,
            0.0,
            100.0,
            "Снижение предела многочисленной серии",
        )?;
        f.key(
            "Addition",
            &mut self.addition,
            0.0,
            100.0,
            "Добавка к пределу малочисленной серии",
        )?;
        Ok(())
    }
}

parameters! {
    HullPrice {
        unit: f64 = 2000.0, 0.0, 10000000.0, "Unit", "Базовая цена уровня";
        small: f64 = 250.0, 0.0, 10000000.0, "Small", "Первый порог размера";
        small_rate: f64 = 0.01, 0.0, 1.0, "SmallRate", "Первый коэффициент размера";
        small_offset: f64 = 0.006, 0.0, 1.0, "SmallOffset", "Вычет из первого множителя";
        medium: f64 = 1000.0, 0.0, 10000000.0, "Medium", "Второй порог размера";
        medium_rate: f64 = 0.002, 0.0, 1.0, "MediumRate", "Второй коэффициент размера";
        medium_offset: f64 = 0.001, 0.0, 1.0, "MediumOffset", "Вычет из второго множителя";
        large: f64 = 2000.0, 0.0, 10000000.0, "Large", "Третий порог размера";
        large_rate: f64 = 0.0005, 0.0, 1.0, "LargeRate", "Третий коэффициент размера";
        series_min: i32 = 250, 1, 10000, "SeriesMin", "Нижний предел при смене серии";
        flagship: f64 = 0.05, 0.0, 10.0, "Flagship", "Стоимость корпуса флагмана";
        radar: f64 = 0.7, 0.0, 10.0, "Radar", "Нет слота радара";
        scanner: f64 = 0.9, 0.0, 10.0, "Scanner", "Нет слота сканера";
        droid: f64 = 0.7, 0.0, 10.0, "Droid", "Нет слота дроида";
        hook: f64 = 0.6, 0.0, 10.0, "Hook", "Нет слота захвата";
        defense: f64 = 0.7, 0.0, 10.0, "Defense", "Нет слота защиты";
        weapon: f64 = 0.5, 0.0, 10.0, "Weapon", "Множитель двух орудийных слотов";
        artifact: f64 = 0.7, 0.0, 10.0, "Artifact", "Множитель при отсутствии слотов артефактов";
        penalty: f64 = 0.85, 0.0, 10.0, "Penalty", "Дополнительный штраф к стоимости";
        minimum: f64 = 0.2, 0.0, 10.0, "Minimum", "Минимальный множитель слотов";
    }
}

parameters! {
    NewShip {
        war_span: f64 = 5.0, 0.001, 1000.0, "WarSpan", "Ширина шкалы успеха";
        merchant_extra:f64 = 3.0,1.0,1000.0,"MerchantExtra","Минимальный делитель разброса опыта торговца";
        merchant_start:f64 = 10.0,1.0,1000.0,"MerchantStart","Делитель опыта новичка-торговца";
        merchant_end:f64 = 4.0,1.0,1000.0,"MerchantEnd","Делитель опыта старшего торговца";
        ranger: f64 = 0.04, 0.0, 1.0, "Ranger", "Шанс рождения рейнджера";
        transport: f64 = 0.05, 0.0, 1.0, "Transport", "Шанс транспорта Коалиции";
        max_transport: usize = 2, 1, 100, "MaxTransport", "Ограничение транспортов Коалиции";
        pirate_scale: f64 = 10.0, 0.001, 1000.0, "PirateScale", "Делитель частоты пиратов";
        last_star: f64 = 2.0, 0.0, 10.0, "LastStar", "Гарнизон последней звезды";
        military: f64 = 0.01, 0.0, 1.0, "Military", "Шанс воина";
        size_min: f64 = 60.0, 0.0, 100.0, "SizeMin", "Нижняя граница размера планеты";
        size_max: f64 = 100.0, 0.0, 100.0, "SizeMax", "Верхняя граница размера планеты";
        capacity_min: f64 = 1.0, 0.0, 100.0, "CapacityMin", "Гарнизон малой планеты";
        capacity_max: f64 = 3.0, 0.0, 100.0, "CapacityMax", "Гарнизон большой планеты";
        flagship: f64 = 0.1, 0.0, 1.0, "Flagship", "Шанс флагмана";
        pirate_capital: i32 = 200, 0, 10000, "PirateCapital", "Доля бюджета у особой планеты";
        hostile: f64 = 10.0, 0.0, 100.0, "Hostile", "Модуль нижней границы соседства";
        friendly: f64 = 20.0, 0.0, 100.0, "Friendly", "Верхняя граница соседства";
        pirate_min: f64 = 50.0, 0.001, 1000.0, "PirateMin", "Доля бюджета при враждебных соседях";
        pirate_max: f64 = 200.0, 0.001, 1000.0, "PirateMax", "Доля бюджета при дружественных соседях";
        clan: f64 = 0.02, 0.0, 1.0, "Clan", "База шанса клана";
        clan_warrior: f64 = 0.05, 0.0, 1.0, "ClanWarrior", "База шанса воина клана";
        clan_trader: f64 = 0.02, 0.0, 1.0, "ClanTrader", "Шанс транспорта клана";
        loss: f64 = 0.125, 0.0, 1.0, "Loss", "Снижение силы";
        gain: f64 = 0.375, 0.0, 10.0, "Gain", "Прибавка силы";
        pirate_strength: f64 = 1.25, 0.0, 10.0, "PirateStrength", "Множитель силы пирата";
        warrior_strength: f64 = 1.125, 0.0, 10.0, "WarriorStrength", "Множитель силы воина";
        ratio: f64 = 0.04, 0.0, 10.0, "Ratio", "Рост силы с долей звёзд";
        ratio_cap: f64 = 2.0, 0.0, 10.0, "RatioCap", "Предел роста";
        early_days: u32 = 300, 0, 1000000, "EarlyDays", "Срок раннего бюджета рейнджера";
        ranger_limit: f64 = 500000.0, 0.0, 10000000.0, "RangerLimit", "Предел бюджета рейнджера";
        ranger_min: f64 = 0.4, 0.0, 10.0, "RangerMin", "Нижняя доля капитала рейнджера";
        ranger_max: f64 = 0.6, 0.0, 10.0, "RangerMax", "Верхняя доля капитала рейнджера";
        trader_min: f64 = 0.2, 0.0, 10.0, "TraderMin", "Нижняя доля капитала торговца";
        trader_max: f64 = 0.4, 0.0, 10.0, "TraderMax", "Верхняя доля капитала торговца";
        trader_limit: f64 = 600000.0, 0.0, 10000000.0, "TraderLimit", "Предел бюджета торговца";
        bandit_min: f64 = 0.3, 0.0, 10.0, "BanditMin", "Нижняя доля капитала пирата";
        bandit_max: f64 = 0.5, 0.0, 10.0, "BanditMax", "Верхняя доля капитала пирата";
        bandit_limit: f64 = 800000.0, 0.0, 10000000.0, "BanditLimit", "Предел бюджета пирата";
        military_min: f64 = 0.3, 0.0, 10.0, "MilitaryMin", "Нижняя доля капитала воина";
        military_max: f64 = 0.5, 0.0, 10.0, "MilitaryMax", "Верхняя доля капитала воина";
        military_limit: f64 = 900000.0, 0.0, 10000000.0, "MilitaryLimit", "Предел бюджета воина";
        weak: f64 = 1.2, 0.0, 10.0, "Weak", "Бюджет слабой Коалиции";
        strong: f64 = 0.7, 0.0, 10.0, "Strong", "Бюджет сильной Коалиции";
        war: f64 = 0.8, 0.0, 1.0, "War", "Шанс учёта войны";
        war_loss: f64 = 2.0, 0.0, 10.0, "WarLoss", "Бюджет при поражении";
        war_win: f64 = 0.5, 0.0, 10.0, "WarWin", "Бюджет при победе";
        flagship_budget: f64 = 2.0, 0.0, 10.0, "FlagshipBudget", "Бюджет флагмана";
        merchant_skill: f64 = 20.0, 0.001, 1000.0, "MerchantSkill", "Делитель опыта торговца";
        trader_hook: i32 = 9, 0, 10, "TraderHook", "Выше этого броска торговец получает захват";
        tank: i32 = 20, 1, 10000, "Tank", "Размер бака";
        engine: i32 = 80, 1, 10000, "Engine", "Размер двигателя";
        weapon: i32 = 30, 1, 10000, "Weapon", "Размер начального орудия";
        transport_hull: i32 = 500, 1, 10000, "TransportHull", "Транспорт";
        liner_hull: i32 = 350, 1, 10000, "LinerHull", "Лайнер";
        diplomat_hull: i32 = 250, 1, 10000, "DiplomatHull", "Дипломат";
        hook: i32 = 40, 1, 10000, "Hook", "Размер захвата";
        pirate_rank: u8 = 3, 0, 6, "PirateRank", "Максимальное звание пирата";
        pirate_skill_min: f64 = 8.0, 0.001, 1000.0, "PirateSkillMin", "Делитель опыта пирата в начале";
        pirate_skill_max: f64 = 2.0, 0.001, 1000.0, "PirateSkillMax", "Делитель предельного опыта пирата";
        purse_divisor: u64 = 10, 1, 1000, "PurseDivisor", "Делитель цены для денег пирата";
        purse_base: u64 = 1000, 0, 1000000, "PurseBase", "Денежная добавка пирата";
        pirate_hull: i32 = 250, 1, 10000, "PirateHull", "Размер корпуса пирата";
        small_engine: i32 = 60, 1, 10000, "SmallEngine", "Малый двигатель";
        engine_level: i32 = 2, 1, 8, "EngineLevel", "Верхний уровень двигателя";
        hook_level: i32 = 2, 1, 8, "HookLevel", "Верхний уровень захвата";
        extra_exp: i64 = 7, 1, 1000000, "ExtraExp", "Делитель добавки опыта";
        money_divisor: u32 = 7, 1, 100, "MoneyDivisor", "Делитель денег";
        money_factor: u32 = 8, 1, 100, "MoneyFactor", "Множитель денег";
        decay: f64 = 0.85, 0.0, 0.99, "Decay", "Остаток усиления после улучшения";
        rank_bonus: i32 = 2, 0, 5, "RankBonus", "Прибавка к званию воина";
        flagship_rank: u8 = 4, 0, 5, "FlagshipRank", "Минимальное звание флагмана";
        military_age: f64 = 1000.0, 0.0, 10000000.0, "MilitaryAge", "Срок роста опыта воина";
        military_start: f64 = 6.0, 0.001, 1000.0, "MilitaryStart", "Начальный делитель опыта воина";
        military_end: f64 = 2.0, 0.001, 1000.0, "MilitaryEnd", "Конечный делитель опыта воина";
        military_extra: f64 = 2.0, 0.001, 1000.0, "MilitaryExtra", "Делитель случайной прибавки опыта";
        jitter: i32 = 2, 0, 7, "Jitter", "Разброс уровня корпуса воина";
        flagship_hull: i32 = 750, 1, 10000, "FlagshipHull", "Размер корпуса флагмана";
        flagship_tank: i32 = 40, 1, 10000, "FlagshipTank", "Бак флагмана";
        flagship_engine: i32 = 160, 1, 10000, "FlagshipEngine", "Двигатель флагмана";
        flagship_weapon: i32 = 100, 1, 10000, "FlagshipWeapon", "Размер орудий флагмана";
        flagship_radar: i32 = 60, 1, 10000, "FlagshipRadar", "Радар флагмана";
        flagship_scanner: i32 = 60, 1, 10000, "FlagshipScanner", "Сканер флагмана";
        military_hull: i32 = 250, 1, 10000, "MilitaryHull", "Размер корпуса воина";
        reserve: i32 = 10, 0, 10000, "Reserve", "Запас корпуса при росте";
        nodes: i32 = 200, 0, 10000, "Nodes", "Стартовый запас узлов рейнджера";
        ranger_hull: i32 = 250, 1, 10000, "RangerHull", "Корпус рейнджера";
    }
}

parameters! {
    Judgement {
        transport_cash: f64 = 0.2, 0.0, 10.0, "TransportCash", "Доля денег транспорта";
        liner_cash: f64 = 0.14, 0.0, 10.0, "LinerCash", "Доля денег лайнера";
        diplomat_cash: f64 = 0.1, 0.0, 10.0, "DiplomatCash", "Доля денег дипломата";
        poor: f64 = 0.3, 0.0, 10.0, "Poor", "Нижний порог богатства";
        poor_scale: f64 = 0.7, 0.0, 10.0, "PoorScale", "Доля денег бедного торговца";
        rich: f64 = 0.9, 0.0, 10.0, "Rich", "Верхний порог богатства";
        rich_scale: f64 = 1.5, 0.0, 10.0, "RichScale", "Доля денег богатого торговца";
        coalition_base: f64 = 0.1, 0.0, 10.0, "CoalitionBase", "Поправка к доле Коалиции";
        cash: f64 = 0.1, 0.01, 0.99, "Cash", "Базовая доля наличных";
        dominator_cash: f64 = 0.2, 0.01, 0.99, "DominatorCash", "Доля наличных доминатора";
        ranger_cash_a: f64 = 0.1, 0.01, 0.99, "RangerCashA", "Доля денег первой карьеры";
        ranger_cash_b: f64 = 0.07, 0.01, 0.99, "RangerCashB", "Доля денег второй карьеры";
        ranger_cash_c: f64 = 0.05, 0.01, 0.99, "RangerCashC", "Доля денег третьей карьеры";
        wealth: f64 = 0.05, 0.0, 10.0, "Wealth", "Доля богатства";
        wealth_min: f64 = 1000.0, 1.0, 1000000.0, "WealthMin", "Минимальное богатство";
        efficiency: f64 = 2.0, 0.0, 10.0, "Efficiency", "Вес эффективности";
        efficiency_min: f64 = 10.0, 0.001, 1000.0, "EfficiencyMin", "Минимальная эффективность";
        hull_min: f64 = 100.0, 0.001, 1000.0, "HullMin", "Порог корпуса для оценки свободного места";
        volume: f64 = 0.1, 0.0, 10.0, "Volume", "Вес объёма";
        volume_min: f64 = 10.0, 0.001, 1000.0, "VolumeMin", "Минимум объёма";
        scanner_boost: f64 = 12., 0.0, 100.0, "ScannerBoost", "Бонус сканера";
        lost_slot: f64 = 0.3, 0.0, 10.0, "LostSlot", "Поправка к оценке слота";
        scan_slot: f64 = 0.1, 0.0, 10.0, "ScanSlot", "Поправка сканера";
        weapon_slot: f64 = 0.6, 0.0, 10.0, "WeaponSlot", "Поправка потерянного орудия";
        artifact_loss: f64 = 1000.0, 0.0, 10000000.0, "ArtifactLoss", "Штраф потери слота";
        artifact: f64 = 5000.0, 0.0, 10000000.0, "Artifact", "Вес артефакта";
        artifact_floor: f64 = 0.25, 0.001, 1000.0, "ArtifactFloor", "Нижняя граница хрупкости артефакта";
        engine_min: i32 = 100, 1, 10000, "EngineMin", "Минимальная скорость";
        broken: f64 = 0.6, 0.0, 10.0, "Broken", "Доля скорости сломанного двигателя";
        speed_base: f64 = 200.0, 0.0, 10000000.0, "SpeedBase", "Порог скорости";
        eff_scale: f64 = 10.0, 0.0, 100.0, "EffScale", "Итоговый вес эффективности";
        hull_mass_low: f64 = 0.6, 0.0, 10.0, "HullMassLow", "Доля массы первого уровня";
        hull_mass_high: f64 = 0.8, 0.0, 10.0, "HullMassHigh", "Доля массы последнего уровня";
        pirate_noise: i32 = 75, 0, 100, "PirateNoise", "Разброс оценки навыка пирата";
        ranger_noise: i32 = 60, 0, 100, "RangerNoise", "Разброс оценки навыка рейнджера";
        warrior_noise: i32 = 30, 0, 100, "WarriorNoise", "Разброс оценки навыка воина";
        diplomat_bonus: f64 = 1.3, 0.0, 10.0, "DiplomatBonus", "Поправка дипломата";
        trader_noise: i32 = 50, 0, 100, "TraderNoise", "Разброс оценки навыка торговца";
        excess: f64 = 0.05, 0.0, 10.0, "Excess", "Вес навыка выше предела";
        deficit: f64 = 0.03, 0.0, 10.0, "Deficit", "Вес навыка ниже нуля";
        range_min: i32 = 100, 1, 10000, "RangeMin", "Минимальная дальность";
        stacks: f64 = 3.0, 1.01, 100.0, "Stacks", "Порог накопления замедления";
        slow: f64 = 2.0, 0.0, 10.0, "Slow", "Предельный множитель замедления";
        scan_low: f64 = 5.0, 0.001, 1000.0, "ScanLow", "Модуль нижнего порога сканирования";
        scan_low_weight: f64 = 0.1, 0.0, 10.0, "ScanLowWeight", "Вес у нижнего порога сканирования";
        scan_high: f64 = 10.0, 0.001, 1000.0, "ScanHigh", "Верхний порог сканирования";
        scan_high_weight: f64 = 2.0, 0.0, 10.0, "ScanHighWeight", "Вес у верхнего порога сканирования";
        trader_score: i32 = 15, 0, 100, "TraderScore", "Разброс итоговой оценки торговца";
        pirate_score: i32 = 25, 0, 100, "PirateScore", "Разброс итоговой оценки пирата";
        ranger_score: i32 = 20, 0, 100, "RangerScore", "Разброс итоговой оценки рейнджера";
        warrior_score: i32 = 10, 0, 100, "WarriorScore", "Разброс итоговой оценки воина";
        flagship: f64 = 2.0, 0.0, 10.0, "Flagship", "Множитель флагмана";
        domestic: f64 = 1.1, 0.0, 10.0, "Domestic", "Снаряжение своей расы";
        transport_wear: f64 = 0.8, 0.0, 10.0, "TransportWear", "Хрупкость для транспорта";
        liner_wear: f64 = 1.0, 0.0, 10.0, "LinerWear", "Хрупкость для лайнера";
        diplomat_wear: f64 = 1.2, 0.0, 10.0, "DiplomatWear", "Хрупкость для дипломата";
        pirate_wear_a: f64 = 1.2, 0.0, 10.0, "PirateWearA", "Хрупкость для пирата первого вида";
        pirate_wear_b: f64 = 0.8, 0.0, 10.0, "PirateWearB", "Хрупкость для пирата второго вида";
        pirate_wear_c: f64 = 1.0, 0.0, 10.0, "PirateWearC", "Хрупкость для пирата третьего вида";
        pirate_wear_d: f64 = 1.2, 0.0, 10.0, "PirateWearD", "Хрупкость для пирата четвёртого вида";
        ranger_wear_a: f64 = 0.8, 0.0, 10.0, "RangerWearA", "Хрупкость для первой карьеры";
        ranger_wear_b: f64 = 1.0, 0.0, 10.0, "RangerWearB", "Хрупкость для второй карьеры";
        ranger_wear_c: f64 = 1.2, 0.0, 10.0, "RangerWearC", "Хрупкость для третьей карьеры";
        warrior_wear: f64 = 1.5, 0.0, 10.0, "WarriorWear", "Хрупкость для воина";
        light: f64 = 0.5, 0.0, 10.0, "Light", "Поправка хрупкости лёгких предметов";
        sensitivity: f64 = 0.2, 0.0, 10.0, "Sensitivity", "Нижняя граница чувствительности к цене";
        transport_hull: f64 = 0.1, 0.0, 10.0, "TransportHull", "Вес корпуса транспорта";
        liner_hull: f64 = 0.5, 0.0, 10.0, "LinerHull", "Вес корпуса лайнера";
        diplomat_hull: f64 = 1.0, 0.0, 10.0, "DiplomatHull", "Вес корпуса дипломата";
        pirate_hull_a: f64 = 1.0, 0.0, 10.0, "PirateHullA", "Корпус пирата первого вида";
        pirate_hull_b: f64 = 2.0, 0.0, 10.0, "PirateHullB", "Корпус пирата второго вида";
        pirate_hull_c: f64 = 1.5, 0.0, 10.0, "PirateHullC", "Корпус пирата третьего вида";
        pirate_hull_d: f64 = 0.5, 0.0, 10.0, "PirateHullD", "Корпус пирата четвёртого вида";
        ranger_hull_a: f64 = 0.5, 0.0, 10.0, "RangerHullA", "Корпус первой карьеры";
        ranger_hull_b: f64 = 1.0, 0.0, 10.0, "RangerHullB", "Корпус второй карьеры";
        ranger_hull_c: f64 = 1.5, 0.0, 10.0, "RangerHullC", "Корпус третьей карьеры";
        hull_default: f64 = 2.0, 0.0, 10.0, "HullDefault", "Базовый вес корпуса";
        dominator_hull: f64 = 1.0, 0.0, 10.0, "DominatorHull", "Вес корпуса доминатора";
        hull_price: f64 = 0.25, 0.0, 10.0, "HullPrice", "Вес цены корпуса";
        durability: f64 = 2.0, 0.0, 10.0, "Durability", "База для вычитания хрупкости";
    }
}

parameters! {
    ImpactValue {
        station_drain: f64 = 1.5, 0.0, 10.0, "StationDrain", "Станция, откачка";
        station_shock: f64 = 1.05, 0.0, 10.0, "StationShock", "Станция, шок";
        station_shock_extra: f64 = 0.05, 0.0, 10.0, "StationShockExtra", "Станция, добавка шока";
        station_acid: f64 = 1.05, 0.0, 10.0, "StationAcid", "Станция, кислота";
        station_acid_extra: f64 = 2.0, 0.0, 10.0, "StationAcidExtra", "Станция, добавка кислоты";
        station_rocket: f64 = 1.1, 0.0, 10.0, "StationRocket", "Станция, ракета";
        station_splash: f64 = 1.0, 0.0, 10.0, "StationSplash", "Станция, соседние цели";
        station_torpedo: f64 = 0.5, 0.0, 10.0, "StationTorpedo", "Станция, торпеда и снаряд-ракета";
        station_chain: f64 = 1.1, 0.0, 10.0, "StationChain", "Станция, цепочка";
        station_chain_extra: f64 = 0.2, 0.0, 10.0, "StationChainExtra", "Станция, следующее звено";
        station_area: f64 = 1.3, 0.0, 10.0, "StationArea", "Станция, область";
        station_scan: f64 = 0.1, 0.0, 10.0, "StationScan", "Станция, сканирование";
        station_extra: f64 = 5.0, 0.0, 100.0, "StationExtra", "Станция, добавка блокировок";
        station_alone: f64 = 0.5, 0.0, 10.0, "StationAlone", "Станция, нет прямого урона";
        enemy_min: f64 = 100.0, 0.001, 1000.0, "EnemyMin", "Порог скорости противника";
        hull: f64 = 500.0, 0.001, 1000.0, "Hull", "База массы";
        own: f64 = 2.0, 0.001, 1000.0, "Own", "Вес своей скорости";
        own_min: f64 = 100.0, 0.001, 1000.0, "OwnMin", "Порог своей скорости";
        trade_scan: f64 = 0.1, 0.0, 10.0, "TradeScan", "Торговец, сканирование";
        trade_destruct: f64 = 1.1, 0.0, 10.0, "TradeDestruct", "Торговец, разрушение";
        trade_drain: f64 = 1.5, 0.0, 10.0, "TradeDrain", "Торговец, откачка";
        trade_shock: f64 = 1.1, 0.0, 10.0, "TradeShock", "Торговец, шок";
        trade_shock_extra: f64 = 0.05, 0.0, 10.0, "TradeShockExtra", "Торговец, добавка шока";
        trade_acid: f64 = 2.0, 0.0, 100.0, "TradeAcid", "Торговец, кислота";
        trade_extra: f64 = 10.0, 0.0, 100.0, "TradeExtra", "Торговец, добавка сканирования";
        trade_splash: f64 = 0.2, 0.0, 10.0, "TradeSplash", "Торговец, соседние цели";
        trade_torpedo: f64 = 0.2, 0.0, 10.0, "TradeTorpedo", "Торговец, торпеда";
        trade_chain: f64 = 1.1, 0.0, 10.0, "TradeChain", "Торговец, цепочка";
        trade_chain_extra: f64 = 0.2, 0.0, 10.0, "TradeChainExtra", "Торговец, следующее звено";
        trade_area: f64 = 0.16, 0.0, 10.0, "TradeArea", "Торговец, область";
        military_scan: f64 = 0.1, 0.0, 10.0, "MilitaryScan", "Воин, сканирование";
        flag_drain: f64 = 1.1, 0.0, 10.0, "FlagDrain", "Флагман, откачка";
        military_drain: f64 = 1.5, 0.0, 10.0, "MilitaryDrain", "Воин, откачка";
        military_shock: f64 = 1.05, 0.0, 10.0, "MilitaryShock", "Воин, шок";
        military_shock_extra: f64 = 0.05, 0.0, 10.0, "MilitaryShockExtra", "Воин, добавка шока";
        military_acid: f64 = 1.05, 0.0, 10.0, "MilitaryAcid", "Воин, кислота";
        military_extra: f64 = 5.0, 0.0, 100.0, "MilitaryExtra", "Воин, добавка сканирования";
        military_acid_extra: f64 = 2.0, 0.0, 10.0, "MilitaryAcidExtra", "Воин, добавка кислоты";
        military_rocket: f64 = 1.1, 0.0, 10.0, "MilitaryRocket", "Воин, ракета";
        military_splash: f64 = 1.5, 0.0, 10.0, "MilitarySplash", "Воин, соседние цели";
        military_chain: f64 = 1.1, 0.0, 10.0, "MilitaryChain", "Воин, цепочка";
        military_chain_extra: f64 = 0.2, 0.0, 10.0, "MilitaryChainExtra", "Воин, следующее звено";
        military_explosion: f64 = 0.8, 0.0, 10.0, "MilitaryExplosion", "Воин, взрыв";
        military_area: f64 = 2.2, 0.0, 10.0, "MilitaryArea", "Воин, область";
        pirate_scan: f64 = 0.1, 0.0, 10.0, "PirateScan", "Пират, сканирование";
        pirate_extra: f64 = 0.2, 0.0, 10.0, "PirateExtra", "Пират, добавка сканирования";
        pirate_slow: f64 = 2.0, 0.0, 10.0, "PirateSlow", "Пират, замедление";
        pirate_drain_b: f64 = 1.7, 0.0, 10.0, "PirateDrainB", "Пират второго вида, откачка";
        pirate_drain: f64 = 1.5, 0.0, 10.0, "PirateDrain", "Пират, откачка";
        pirate_shock_c: f64 = 1.3, 0.0, 10.0, "PirateShockC", "Пират третьего вида, шок";
        pirate_shock_extra_c: f64 = 0.15, 0.0, 10.0, "PirateShockExtraC", "Пират третьего вида, добавка шока";
        pirate_shock: f64 = 1.2, 0.0, 10.0, "PirateShock", "Пират, шок";
        pirate_shock_extra: f64 = 0.05, 0.0, 10.0, "PirateShockExtra", "Пират, добавка шока";
        pirate_base: f64 = 300.0, 0.0, 10000000.0, "PirateBase", "Пират четвёртого вида, база усреднения";
        pirate_slow_min: f64 = 0.01, 0.0, 1.0, "PirateSlowMin", "Порог замедления";
        pirate_acid_b: f64 = 5.0, 0.0, 10.0, "PirateAcidB", "Пират второго вида, кислота";
        pirate_acid: f64 = 3.0, 0.0, 10.0, "PirateAcid", "Пират, кислота";
        more_drop: f64 = 15.0, 0.0, 100.0, "MoreDrop", "Пират, MoreDrop";
        cargo: f64 = 15.0, 0.0, 100.0, "Cargo", "Пират, DropCargo";
        block_weapon: f64 = 5.0, 0.0, 100.0, "BlockWeapon", "Пират, BlockWeapon";
        block_droid: f64 = 5.0, 0.0, 100.0, "BlockDroid", "Пират, BlockDroid";
        pirate_rocket: f64 = 0.9, 0.0, 10.0, "PirateRocket", "Пират, ракета";
        pirate_splash: f64 = 0.4, 0.0, 10.0, "PirateSplash", "Пират, соседние цели";
        pirate_torpedo: f64 = 0.2, 0.0, 10.0, "PirateTorpedo", "Пират, торпеда";
        pirate_chain: f64 = 1.3, 0.0, 10.0, "PirateChain", "Пират, цепочка";
        pirate_chain_extra: f64 = 0.1, 0.0, 10.0, "PirateChainExtra", "Пират, следующее звено";
        pirate_area: f64 = 0.3, 0.0, 10.0, "PirateArea", "Пират, область";
        disable: f64 = 4.0, 0.0, 10.0, "Disable", "Пират, вывод из строя";
        missile: f64 = 1.2, 0.0, 10.0, "Missile", "Пират, ракетный класс";
        base_destruct: f64 = 1.05, 0.0, 10.0, "BaseDestruct", "Дрон и доминатор, разрушение";
        base_drain: f64 = 1.5, 0.0, 10.0, "BaseDrain", "Дрон и доминатор, откачка";
        base_shock: f64 = 1.1, 0.0, 10.0, "BaseShock", "Дрон и доминатор, шок";
        base_shock_extra: f64 = 0.05, 0.0, 10.0, "BaseShockExtra", "Дрон и доминатор, добавка шока";
        base_acid: f64 = 1.1, 0.0, 10.0, "BaseAcid", "Дрон и доминатор, кислота";
        base_magnetic: f64 = 1.1, 0.0, 10.0, "BaseMagnetic", "Дрон и доминатор, магнит";
        base_scan: f64 = 0.1, 0.0, 10.0, "BaseScan", "Дрон и доминатор, сканирование";
        base_scan_slow: f64 = 0.05, 0.0, 10.0, "BaseScanSlow", "Дрон и доминатор, сканирование с замедлением двигателя";
        base_destruct_extra: f64 = 1.0, 0.0, 100.0, "BaseDestructExtra", "Дрон и доминатор, добавка разрушения";
        base_decelerate: f64 = 2.0, 0.0, 100.0, "BaseDecelerate", "Дрон и доминатор, добавка сбоев";
        base_decelerate_art: f64 = 5.0, 0.0, 100.0, "BaseDecelerateArt", "Дрон и доминатор, добавка артефакта сбоев";
        base_acid_extra: f64 = 2.0, 0.0, 10.0, "BaseAcidExtra", "Дрон и доминатор, добавка кислоты";
        base_extra: f64 = 5.0, 0.0, 100.0, "BaseExtra", "Дрон и доминатор, добавка сканирования";
        base_slow_extra: f64 = 1.0, 0.0, 100.0, "BaseSlowExtra", "Дрон и доминатор, добавка замедления двигателя";
        base_torpedo: f64 = 0.5, 0.0, 10.0, "BaseTorpedo", "Дрон и доминатор, торпеда и снаряд-ракета";
        base_chain: f64 = 1.1, 0.0, 10.0, "BaseChain", "Дрон и доминатор, цепочка";
        base_chain_extra: f64 = 0.2, 0.0, 10.0, "BaseChainExtra", "Дрон и доминатор, следующее звено";
        base_splash: f64 = 1.0, 0.0, 10.0, "BaseSplash", "Дрон и доминатор, соседние цели";
        base_explosion: f64 = 0.1, 0.0, 10.0, "BaseExplosion", "Дрон и доминатор, взрыв";
        base_area: f64 = 1.3, 0.0, 10.0, "BaseArea", "Дрон и доминатор, область";
        noise: i32 = 20, 0, 100, "Noise", "Разброс";
        shield_start: f64 = 0.5, 0.0, 10.0, "ShieldStart", "Защита на первом уровне";
        shield_end: f64 = 1.2, 0.0, 10.0, "ShieldEnd", "Защита на восьмом уровне";
        armor_start: f64 = 0.5, 0.0, 10.0, "ArmorStart", "Броня на первом уровне";
        armor_end: f64 = 1.5, 0.0, 10.0, "ArmorEnd", "Броня на восьмом уровне";
        range_factor: f64 = 0.002, 0.0, 1.0, "RangeFactor", "Вес дальности";
        range_add: f64 = 0.5, 0.0, 10.0, "RangeAdd", "Добавка средней дальности";
        ammo_pivot: f64 = 30.0, 1.0, 99.0, "AmmoPivot", "Порог боезапаса";
        ammo_weight: f64 = 0.5, 0.0, 1.0, "AmmoWeight", "Вклад части боезапаса";
        magnetic_type0: f64 = 1.4, 0.0, 100.0, "MagneticType0", "Пират вида 0, магнитный эффект";
        magnetic_type1: f64 = 1.4, 0.0, 100.0, "MagneticType1", "Пират вида 1, магнитный эффект";
        magnetic_type2: f64 = 1.8, 0.0, 100.0, "MagneticType2", "Пират вида 2, магнитный эффект";
        magnetic_type3: f64 = 3.0, 0.0, 100.0, "MagneticType3", "Пират вида 3, магнитный эффект";
        slow_type0: f64 = 1.05, 0.0, 100.0, "SlowType0", "Пират вида 0, вес замедления";
        slow_type1: f64 = 1.05, 0.0, 100.0, "SlowType1", "Пират вида 1, вес замедления";
        slow_type2: f64 = 1.1, 0.0, 100.0, "SlowType2", "Пират вида 2, вес замедления";
        slow_type3: f64 = 1.5, 0.0, 100.0, "SlowType3", "Пират вида 3, вес замедления";
        bonus_type0: f64 = 10.0, 0.0, 100.0, "BonusType0", "Пират вида 0, надбавка за замедление";
        bonus_type1: f64 = 10.0, 0.0, 100.0, "BonusType1", "Пират вида 1, надбавка за замедление";
        bonus_type2: f64 = 5.0, 0.0, 100.0, "BonusType2", "Пират вида 2, надбавка за замедление";
        bonus_type3: f64 = 50.0, 0.0, 100.0, "BonusType3", "Пират вида 3, надбавка за замедление";
        effect_type0: f64 = 1.0, 0.0, 100.0, "EffectType0", "Пират вида 0, надбавка за эффект";
        effect_type1: f64 = 1.0, 0.0, 100.0, "EffectType1", "Пират вида 1, надбавка за эффект";
        effect_type2: f64 = 2.0, 0.0, 100.0, "EffectType2", "Пират вида 2, надбавка за эффект";
        effect_type3: f64 = 10.0, 0.0, 100.0, "EffectType3", "Пират вида 3, надбавка за эффект";
    }
}

parameters! {
    Construction {
        chance:f64=crate::ruins::CHANCE,0.0,1.0,"Chance","Порог пропуска суток и выбора отсутствующего вида";
        absent: i32 = 70, 0, 10000, "Absent", "Срок без игроков для выбора звезды";
        early: u32 = 300, 0, 1000000, "Early", "Срок раннего выбора расы";
        first_race: f64 = 0.5, 0.0, 1.0, "FirstRace", "Шанс первой расы";
        tech_base: f64 = 3.0, 1.0, 7.0, "TechBase", "Начало роста навыков";
        skill_growth: f64 = 4.0, 0.0, 6.0, "SkillGrowth", "Добавка навыков от техники";
        minority_penalty: i32 = 2, 0, 6, "MinorityPenalty", "Вычет при малой доле доминаторов";
        share_min: i32 = 40, 0, 100, "ShareMin", "Нижний порог доли";
        share_max: i32 = 80, 0, 100, "ShareMax", "Верхний порог доли";
        defeat: i32 = 3, 0, 5, "Defeat", "Модуль нижнего порога войны";
        victory: i32 = 3, 0, 5, "Victory", "Верхний порог войны";
        war_penalty: i32 = 2, 0, 6, "WarPenalty", "Вычет по войне";
        dispersion: i32 = 1, 0, 6, "Dispersion", "Разброс навыков";
        max_skill: i32 = 5, 0, 6, "MaxSkill", "Предел навыка";
        reroll: f64 = 0.6, 0.0, 1.0, "Reroll", "Порог выбора более сложного варианта";
        base: i32 = 4, 1, 7, "Base", "Базовый уровень у основных типов";
        secondary: i32 = 2, 1, 7, "Secondary", "Базовый уровень у прочих типов";
        hook_min: u16 = 200, 0, 10000, "HookMin", "Минимальный радиус захвата";
        mult_min: f64 = 3.0, 0.001, 1000.0, "MultMin", "Нижний множитель размера";
        mult_max: f64 = 4.0, 0.001, 1000.0, "MultMax", "Верхний множитель размера";
        empty_radius: f64 = 400.0, 0.0, 10000000.0, "EmptyRadius", "Орбита звезды без планет";
        planet_gap: f64 = 100.0, 0.0, 10000000.0, "PlanetGap", "Отступ от планеты";
        jitter: i32 = 50, 0, 10000, "Jitter", "Разброс отступа";
        gap: f64 = 700.0, 0.0, 10000000.0, "Gap", "Минимальное расстояние между станциями";
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StationKit {
    pub hulls: [(i32, i32, i32, i32); 7],
    pub bonus: [i32; 7],
    pub shield_min: [i32; 7],
    pub shield: [i32; 7],
    pub droid: [(i32, i32); 7],
    pub range: [u16; 7],
}
impl Default for StationKit {
    fn default() -> Self {
        use crate::ruins::*;
        Self {
            hulls: HULLS,
            bonus: HULL_BONUS,
            shield_min: [2; 7],
            shield: SHIELD_MAX,
            droid: DROID_LEVEL,
            range: MIN_RANGE,
        }
    }
}
impl StationKit {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("StationKit");
        for i in 0..self.hulls.len() {
            let name = |s: &str| format!("Station{}{s}", i + 6);
            let (lo, hi, lmin, lmax) = &mut self.hulls[i];
            let (a, b) = &mut self.droid[i];
            for (left, right, field, limit, desc) in [
                (lo, hi, "Mass", 100000, "Базовая масса корпуса станции"),
                (lmin, lmax, "Level", 8, "Уровень корпуса станции"),
                (a, b, "Droid", 8, "Уровень дроида станции"),
            ] {
                let low = name(field) + "Min";
                let high = name(field) + "Max";
                f.key(&low, left, 1, limit, desc)?;
                f.key(&high, right, 1, limit, desc)?;
                f.ordered(&low, *left, &high, *right)?;
            }
            f.key(
                &name("Bonus"),
                &mut self.bonus[i],
                0,
                100000,
                "Надбавка к массе станции с уровнем техники",
            )?;
            f.key(
                &name("ShieldMin"),
                &mut self.shield_min[i],
                1,
                8,
                "Нижний уровень защиты станции",
            )?;
            f.key(
                &name("Shield"),
                &mut self.shield[i],
                1,
                8,
                "Верхний уровень защиты станции",
            )?;
            f.ordered(
                &name("ShieldMin"),
                self.shield_min[i],
                &name("Shield"),
                self.shield[i],
            )?;
            f.key(
                &name("Range"),
                &mut self.range[i],
                0,
                10000,
                "Нижний предел дальности станции",
            )?;
        }
        Ok(())
    }
}

parameters! {
    Invest {
        charm: f64 = 0.2, 0.0, 10.0, "Charm", "Влияние обаяния";
        period: u32 = 71, 1, 10000, "Period", "Срок обновления списка";
        rated: usize = 20, 1, 100, "Rated", "Минимум рейнджеров для субсидии";
        skip_ranger: f64 = 0.5, 0.0, 1.0, "SkipRanger", "Шанс пропуска субсидии рейнджерам";
        skip_pirate: f64 = 0.7, 0.0, 1.0, "SkipPirate", "Шанс пропуска субсидии пиратам";
        skip_trader: f64 = 0.5, 0.0, 1.0, "SkipTrader", "Шанс пропуска субсидии торговцам";
        stars: usize = 2, 1, 100, "Stars", "Минимум звёзд";
        location_days: u32 = 60, 1, 10000, "LocationDays", "Срок смены мест и гарнизона";
        skip_star: f64 = 0.6, 0.0, 1.0, "SkipStar", "Шанс исключить звезду";
        cap_centre: usize = 2, 1, 100, "CapCentre", "Допустимо станций рядом с центром рейнджеров";
        cap: usize = 1, 1, 100, "Cap", "Допустимо станций рядом";
        absence: i32 = 30, 0, 10000, "Absence", "Минимум дней без игрока";
        absence_max: i32 = 40, 0, 10000, "AbsenceMax", "Предел учёта отсутствия";
        base: i64 = 200, 1, 1000000, "Base", "База оценки места";
        noise: i64 = 50, 1, 1000000, "Noise", "Верхняя граница случайного вычета";
        station_penalty: i64 = 10, 1, 1000000, "StationPenalty", "Штраф за станции";
        skip_planet: f64 = 0.9, 0.0, 1.0, "SkipPlanet", "Шанс исключить планету";
        soldier_penalty: i64 = 10, 1, 1000000, "SoldierPenalty", "Штраф за воинов";
        floor: i32 = 20, 0, 100, "Floor", "Нижний порог отношения";
        exp_min: i64 = 1000, 1, 1000000, "ExpMin", "Меньшая награда опытом";
        exp_max: i64 = 1500, 1, 1000000, "ExpMax", "Большая награда опытом";
        centre_planets: i32 = 10, 0, 100, "CentrePlanets", "Планеты при постройке центра";
        centre_rangers: i32 = 40, 0, 100, "CentreRangers", "Рейнджеры при постройке центра";
        pirate_up: i32 = 20, 0, 100, "PirateUp", "Рост отношения к строителю пиратской базы";
        pirate_major: i32 = 30, 0, 100, "PirateMajor", "Больший штраф за пиратскую базу";
        pirate_minor: i32 = 10, 0, 100, "PirateMinor", "Меньший штраф за пиратскую базу";
        points_min: i64 = 50, 1, 1000000, "PointsMin", "Минимум очков звания";
        points_max: i64 = 200, 1, 1000000, "PointsMax", "Максимум очков звания";
        military_planets: i32 = 30, 0, 100, "MilitaryPlanets", "Планеты при постройке военной базы";
        military_ships: i32 = 10, 0, 100, "MilitaryShips", "Корабли при постройке военной базы";
        military_pirates: i32 = 30, 0, 100, "MilitaryPirates", "Потеря отношения пиратов за военную базу";
        science_rangers: i32 = 25, 0, 100, "ScienceRangers", "Рейнджеры при постройке научной базы";
        bank_transports: i32 = 30, 0, 100, "BankTransports", "Транспорты при постройке бизнес-центра";
        bank_liners: i32 = 30, 0, 100, "BankLiners", "Лайнеры при постройке бизнес-центра";
        medical_ships: i32 = 30, 0, 100, "MedicalShips", "Корабли при постройке медицинской базы";
        lost_planets: i32 = 30, 0, 100, "LostPlanets", "Планеты при субсидии пострадавшим";
        lost_ships: i32 = 20, 0, 100, "LostShips", "Корабли при субсидии пострадавшим";
        lost_pirates: i32 = 20, 0, 100, "LostPirates", "Потеря отношения пиратов за субсидию пострадавшим";
        guard_min: i64 = 4, 1, 50, "GuardMin", "Минимум кораблей охраны";
        guard_max: i64 = 7, 1, 50, "GuardMax", "Максимум кораблей охраны";
        home: i32 = 100, 0, 100, "Home", "Отношение защищаемой планеты";
        defence_planets: i32 = 20, 0, 100, "DefencePlanets", "Планеты при защите";
        defence_pirates: i32 = 30, 0, 100, "DefencePirates", "Потеря отношения пиратов за защиту";
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Projects {
    pub repeat: [i32; 11],
    pub share: [f64; 6],
    pub price: [(i64, i64); 11],
}
impl Default for Projects {
    fn default() -> Self {
        Self {
            repeat: crate::talk::PROJECTS.map(|(_, days)| days),
            share: [0.33, 0.22, 0.22, 0.15, 0.1, 0.15],
            price: [
                (2, 2),
                (2, 2),
                (2, 3),
                (1, 4),
                (2, 2),
                (2, 2),
                (4, 2),
                (2, 2),
                (4, 1),
                (1, 4),
                (1, 5),
            ],
        }
    }
}
impl Projects {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Projects");
        for (i, (name, _)) in crate::talk::PROJECTS.iter().enumerate() {
            f.key(
                &format!("{name}Days"),
                &mut self.repeat[i],
                0,
                1000000,
                "Срок повтора проекта",
            )?;
            if let Some(k) = self.share.get_mut(i) {
                f.key(
                    &format!("{name}Share"),
                    k,
                    0.0,
                    10.0,
                    "Порог отношения числа станций к звёздам Коалиции",
                )?;
            }
            let (a, b) = &mut self.price[i];
            f.key(
                &format!("{name}Divider"),
                a,
                1,
                1000,
                "Делитель базовой суммы для нижней цены",
            )?;
            f.key(
                &format!("{name}Multiplier"),
                b,
                1,
                100,
                "Множитель базовой суммы для верхней цены",
            )?;
        }
        Ok(())
    }
}

parameters! {
    Population {
        pirate_trade: f64 = 3.0, 0.0, 100.0, "PirateTrade", "Торговцев на пиратскую звезду";
        coal_trade: f64 = 9.0, 0.0, 100.0, "CoalTrade", "Торговцев на звезду Коалиции";
        defeat: f64 = 0.25, 0.0, 1.0, "Defeat", "Снижение численности воинов";
        no_victory: f64 = 0.125, 0.0, 1.0, "NoVictory", "Рост шанса без победы";
        easy: f64 = 0.5, 0.0, 10.0, "Easy", "Появление на первом уровне сложности";
        mild: f64 = 0.85, 0.0, 10.0, "Mild", "Появление на втором уровне";
        normal: f64 = 1.0, 0.0, 10.0, "Normal", "Появление на третьем уровне";
        hard: f64 = 1.12, 0.0, 10.0, "Hard", "Появление на четвёртом уровне";
        increment: f64 = 0.12, 0.0, 1.0, "Increment", "Добавка за каждый следующий уровень";
        quota_min: f64 = 0.8, 0.0, 10.0, "QuotaMin", "Нижний множитель квоты по соседям";
        quota_max: f64 = 1.2, 0.0, 10.0, "QuotaMax", "Верхний множитель квоты по соседям";
        chance_min: f64 = 0.5, 0.0, 10.0, "ChanceMin", "Нижний множитель шанса по соседям";
        chance_max: f64 = 2.0, 0.0, 10.0, "ChanceMax", "Верхний множитель шанса по соседям";
        shot: f64 = 15.0, 0.001, 1000.0, "Shot", "Делитель числа сбитых пиратов";
        battle: f64 = 0.4, 0.0, 10.0, "Battle", "Множитель при сражении";
        clan_scale: f64 = 9.0, 0.001, 1000.0, "ClanScale", "Делитель числа клановых пиратов";
        warrior_scale: f64 = 21.0, 0.001, 1000.0, "WarriorScale", "Делитель числа воинов клана";
        rangers: f64 = 1.5, 0.0, 100.0, "Rangers", "Рейнджеров на звезду";
        ranger_cap: f64 = 63.0, 0.0, 10000000.0, "RangerCap", "Ограничение числа рейнджеров";
        local_ranger: i64 = 1, 0, 100, "LocalRanger", "Рейнджеров в звезде";
        local_trader: i32 = 5, 0, 10000, "LocalTrader", "Торговцев в звезде";
        local_pirate: i32 = 2, 0, 10000, "LocalPirate", "Пиратов в звезде";
        clan: f64 = 3.0, 0.0, 100.0, "Clan", "База квоты клана";
        galaxy_warrior: f64 = 6.0, 0.0, 100.0, "GalaxyWarrior", "База общей квоты воинов";
        warrior: f64 = 7.0, 0.0, 100.0, "Warrior", "База местной квоты воинов";
        node_days: u32 = 60, 1, 10000, "NodeDays", "Период пополнения узлов";
        node_absence: u16 = 30, 0, 10000, "NodeAbsence", "Срок отсутствия игрока для пополнения";
        node_floor: i64 = 500, 1, 1000000, "NodeFloor", "Нижняя граница порога по опыту";
        node_exp: i64 = 10, 1, 1000000, "NodeExp", "Делитель опыта для запаса";
        node_threshold: f64 = 200.0, 0.0, 10000000.0, "NodeThreshold", "Порог запаса узлов базы";
        node_target: f64 = 250.0, 0.0, 10000000.0, "NodeTarget", "Пополнение узлов базы";
    }
}

parameters! {
    Opening {
        boss_nodes:f32=crate::newgame_start::BOSS_NODES,0.0,65535.0,"BossNodes","Базовое число узлов босса";
        first_stage:i32=6,1,1000,"FirstStage","Начало смены стадий босса";
        stage_step:i32=8,1,1000,"StageStep","Шаг стадии босса";
        start:f64=0.8,0.1,5.0,"Start","Начальный множитель корпуса босса";
        growth:f64=0.025,0.0,0.25,"Growth","Рост корпуса на ранних уровнях";
        growth_end:f64=16.0,0.0,100.0,"GrowthEnd","Последний ранний уровень";
        late_start:f64=1.2,0.1,10.0,"LateStart","База роста на поздних уровнях";
        late_growth:f64=0.3,0.0,1.0,"LateGrowth","Рост корпуса за поздний шаг";
        late_step:f64=8.0,1.0,100.0,"LateStep","Поздний шаг роста";
        hull: i32 = 250, 1, 10000, "Hull", "Начальный корпус игрока до предпрогона";
        tank: i32 = 20, 1, 10000, "Tank", "Бак игрока";
        engine: i32 = 40, 1, 10000, "Engine", "Двигатель игрока";
        hook: i32 = 40, 1, 10000, "Hook", "Захват игрока";
        weapon: i32 = 30, 1, 10000, "Weapon", "Начальный размер орудия игрока";
        radar: i32 = 30, 1, 10000, "Radar", "Радар игрока";
        nodes: f32 = 200.0, 0.0, 100000.0, "Nodes", "Запас узлов игрока";
        home: i32 = 100, 0, 100, "Home", "Начальное отношение родной планеты";
        radius: f64 = 74.0, 1.0, 500.0, "Radius", "Радиус босса";
        node_min: f64 = 0.8, 0.0, 10.0, "NodeMin", "Нижний множитель узлов";
        node_max: f64 = 1.2, 0.0, 10.0, "NodeMax", "Верхний множитель узлов";
        blazer: f32 = 6000.0f32, 100.0, 100000.0, "Blazer", "Корпус Блазера";
        keller: f32 = 4000.0, 100.0, 100000.0, "Keller", "Корпус Келлера";
        terron: f32 = 10000.0, 100.0, 100000.0, "Terron", "Корпус Террона";
        hull_min: f64 = 0.9, 0.1, 5.0, "HullMin", "Нижний множитель корпуса";
        hull_max: f64 = 1.1, 0.1, 5.0, "HullMax", "Верхний множитель корпуса";
        droid_end: f64 = 24.0, 0.001, 1000.0, "DroidEnd", "Конец роста уровня дроида";
        droid_min: f64 = 4.0, 1.0, 8.0, "DroidMin", "Младший уровень дроида";
        droid_max: f64 = 8.0, 1.0, 8.0, "DroidMax", "Старший уровень дроида";
        boss_tank: i32 = 100, 1, 10000, "BossTank", "Размер бака босса";
        boss_engine: i32 = 80, 1, 10000, "BossEngine", "Размер двигателя босса";
        boss_weapon: f64 = 0.5, 0.0, 10.0, "BossWeapon", "Доля среднего размера орудия";
        boss_defense: i32 = 20, 1, 10000, "BossDefense", "Размер защиты босса";
        boss_droid: i32 = 20, 1, 10000, "BossDroid", "Размер дроида босса";
        armor_divisor: f64 = 8.0, 0.001, 1000.0, "ArmorDivisor", "Уровней на единицу брони";
        armor_base: i32 = 11, 0, 10000, "ArmorBase", "Базовая броня";
        shield: f64 = 0.7, 0.0, 1.0, "Shield", "Базовое пропускание урона";
        shield_step: f64 = 0.01, 0.0, 1.0, "ShieldStep", "Снижение пропускания за уровень";
        shield_floor: f64 = 0.14, 0.0, 1.0, "ShieldFloor", "Минимальное пропускание";
        range: i32 = 5, 0, 10000, "Range", "Добавка дальности за уровень";
        damage_step: i32 = 2, 1, 10000, "DamageStep", "Уровней на единицу урона";
        improve: f64 = 0.25, 0.0, 1.0, "Improve", "Вероятность улучшения";
        level_zero: f64 = 0.8, 0.0, 1.0, "LevelZero", "Порог раннего улучшения";
        level_next: f64 = 0.6, 0.0, 1.0, "LevelNext", "Порог последующих улучшений";
        terron_x: f64 = 1000.0, 0.0, 10000.0, "TerronX", "Начальная координата Террона";
    }
}

parameters! {
    Aftermath {
        wreck_min: f64 = 4.0, 0.0, 100.0, "WreckMin", "Минимальная техника обломка";
        wreck_max: f64 = 8.0, 0.0, 100.0, "WreckMax", "Максимальная техника обломка";
        rank_max: f64 = 7.0, 0.001, 1000.0, "RankMax", "Предел звания для модуля";
        tier_min: f64 = 2.0, 0.0, 100.0, "TierMin", "Минимальная техника модуля";
        tier_max: f64 = 7.0, 0.0, 100.0, "TierMax", "Максимальная техника модуля";
        double_count: i32 = 2, 1, 20, "DoubleCount", "Число предметов при двойном броске";
        idle_days:i32=100,0,100000,"IdleDays","Дней перегруза на посадке до удаления корабля";
        heaps:usize=3,1,32,"Heaps","Максимум куч товара";
        fade:f64=0.000001,0.0,1.0,"Fade","Снижение опыта с ростом накопленного";
        major: u8 = 8, 0, 100, "Major", "Игрок, основное очко активности пирата";
        major_npc: u8 = 2, 0, 100, "MajorNpc", "NPC, основной прирост пирата";
        minor: u8 = 4, 0, 100, "Minor", "Игрок, малый прирост пирата";
        minor_npc: u8 = 1, 0, 100, "MinorNpc", "NPC, малый прирост пирата";
        station: u8 = 4, 0, 100, "Station", "Игрок, воин за станцию";
        station_npc: u8 = 1, 0, 100, "StationNpc", "NPC, воин за станцию";
        dominator: u8 = 4, 0, 100, "Dominator", "Игрок, воин за доминатора";
        dominator_npc: u8 = 8, 0, 100, "DominatorNpc", "NPC, воин за доминатора";
        pirate: u8 = 4, 0, 100, "Pirate", "Игрок, воин за пирата";
        pirate_npc: u8 = 4, 0, 100, "PirateNpc", "NPC, воин за пирата";
        mass_min: f64 = 0.5, 0.0, 10.0, "MassMin", "Масса обломков при технике 4";
        mass_max: f64 = 3.0, 0.0, 10.0, "MassMax", "Масса обломков при технике 8";
        price_min: f64 = 0.5, 0.0, 10.0, "PriceMin", "Меньший множитель цены обломков";
        price_max: f64 = 1.2, 0.0, 10.0, "PriceMax", "Больший множитель цены обломков";
        base: u32 = 150, 0, 1000000, "Base", "База цены обломков";
        spread: u32 = 51, 1, 10000, "Spread", "Число вариантов цены обломков";
        price_tech: f64 = 3.0, 0.0, 10.0, "PriceTech", "Предельная технологическая надбавка";
        size_min: f64 = 10.0, 0.0, 10000000.0, "SizeMin", "Нижняя масса для цены";
        size_max: f64 = 100.0, 0.0, 10000000.0, "SizeMax", "Верхняя масса для цены";
        price_size: f64 = 6.0, 0.0, 10.0, "PriceSize", "Предельная надбавка за массу";
        base_two: u32 = 32, 0, 1000000, "BaseTwo", "Очки пирата за станцию положения 2";
        base_three: u32 = 24, 0, 1000000, "BaseThree", "Очки пирата за станцию положения 3";
        other: u32 = 8, 0, 1000000, "Other", "Очки пирата за прочие станции";
        transport: u32 = 8, 0, 1000000, "Transport", "Очки пирата за транспорт";
        ranger: u32 = 24, 0, 1000000, "Ranger", "Очки пирата за рейнджера";
        flag: u32 = 60, 0, 1000000, "Flag", "Очки пирата за флагмана";
        soldier: u32 = 16, 0, 1000000, "Soldier", "Очки пирата за воина";
        share_min: f64 = 0.5, 0.0, 10.0, "ShareMin", "Нижняя доля для модуля";
        share_max: f64 = 2.0, 0.0, 10.0, "ShareMax", "Верхняя доля для модуля";
        share: f64 = 10.0, 0.0, 100.0, "Share", "Вклад доли";
        place: f64 = 10.0, 0.0, 100.0, "Place", "Вклад места";
        rank: f64 = 10.0, 0.0, 100.0, "Rank", "Вклад звания";
        tech: f64 = 20.0, 0.0, 100.0, "Tech", "Вклад техники";
        options: u32 = 21, 1, 1000, "Options", "Число вариантов приоритета";
        offset: i32 = 10, 0, 10000, "Offset", "Вычет из приоритета";
        station_share: f64 = 15.0, 0.001, 1000.0, "StationShare", "Делитель капитала станции";
        station_cap: f64 = 25000.0, 0.0, 10000000.0, "StationCap", "Порог груза станции";
        cargo_share: f64 = 0.025, 0.0, 1.0, "CargoShare", "Доля капитала корабля";
        cargo_cap: f64 = 5000.0, 0.0, 10000000.0, "CargoCap", "Порог груза корабля";
        excess: f64 = 0.3, 0.0, 10.0, "Excess", "Учёт превышения";
        cheap: f64 = 3.0, 0.001, 1000.0, "Cheap", "Делитель нижней оценки товара";
        dear: f64 = 3.0, 0.001, 1000.0, "Dear", "Верхняя оценка товара";
        pile: f64 = 7.0, 1.0, 100.0, "Pile", "Предел одной кучи";
        items: usize = 20, 1, 100, "Items", "Порог числа предметов";
        item_roll: u64 = 31, 1, 10000, "ItemRoll", "Период дополнительного сброса";
        fuel: f64 = 0.5, 0.0, 1.0, "Fuel", "Шанс цистерны";
        hull_min: f64 = 200.0, 0.0, 10000000.0, "HullMin", "Малый корпус";
        tank_min: f64 = 10.0, 0.0, 10000.0, "TankMin", "Малая цистерна";
        hull_max: f64 = 2000.0, 0.0, 10000000.0, "HullMax", "Большой корпус";
        tank_max: f64 = 150.0, 0.0, 10000.0, "TankMax", "Большая цистерна";
        tank_floor: i32 = 10, 1, 10000, "TankFloor", "Нижняя граница массы цистерны";
        capacity_step: i32 = 5, 1, 10000, "CapacityStep", "Шаг вместимости";
        fuel_price: i32 = 10, 1, 10000, "FuelPrice", "Цена единицы топлива";
        no_drop: f64 = 0.1, 0.0, 1.0, "NoDrop", "Порог пропуска снаряжения";
        double: f64 = 0.85, 0.0, 1.0, "Double", "Порог удвоения";
        quality: f64 = 0.6, 0.0, 1.0, "Quality", "Порог ценного предмета";
        rarity: f64 = 0.8, 0.0, 1.0, "Rarity", "Порог по артефактам";
        artifact: f64 = 0.2, 0.0, 1.0, "Artifact", "Снижение за артефакт";
        more_rare: f64 = 0.9, 0.0, 1.0, "MoreRare", "Порог дополнительного ценного";
        more: f64 = 0.6, 0.0, 1.0, "More", "Порог дополнительного";
        valuable: i32 = 12, 1, 10000, "Valuable", "Делитель ценного предмета";
        common: i32 = 25, 1, 10000, "Common", "Делитель обычного предмета";
        value_base: f64 = 0.3, 0.0, 10.0, "ValueBase", "База ценного";
        value_slope: f64 = 0.3, 0.0, 10.0, "ValueSlope", "Убывание ценного";
        common_base: f64 = 2.0, 0.0, 10.0, "CommonBase", "База обычного";
        common_slope: f64 = 2.0, 0.0, 10.0, "CommonSlope", "Убывание обычного";
        price_floor: f64 = 1000.0, 0.0, 10000000.0, "PriceFloor", "Порог цены для отбора";
        condition: f64 = 0.5, 0.0, 1.0, "Condition", "Минимальная доля состояния";
        nodes_roll: u64 = 2, 1, 10000, "NodesRoll", "Период узлов";
        node_price: i32 = 10, 1, 10000, "NodePrice", "Цена узла";
        module_roll: u64 = 47, 1, 10000, "ModuleRoll", "Период модуля";
        unknown_size: i32 = 10, 0, 10000, "UnknownSize", "Размер неизвестного обломка";
        throws: usize = 17, 1, 100, "Throws", "Число попыток выброса";
        radius_min: i32 = 100, 0, 10000, "RadiusMin", "Нижний радиус выброса";
        radius_max: i32 = 200, 0, 10000, "RadiusMax", "Верхний радиус выброса";
        distance_sq: f64 = 100.0, 0.0, 10000000.0, "DistanceSq", "Квадрат порога сближения";
        cargo_hit: f64 = 0.95, 0.0, 1.0, "CargoHit", "Порог выброса при попадании";
        hit_roll: u64 = 4, 1, 10000, "HitRoll", "Период выброса узлов при попадании";
        hit_limit: usize = 25, 1, 100, "HitLimit", "Порог числа кусков";
        divisor_max: i32 = 8, 1, 10000, "DivisorMax", "Делитель минимальной порции";
        divisor_middle: i32 = 4, 1, 10000, "DivisorMiddle", "Делитель средней порции";
        divisor_min: i32 = 2, 1, 10000, "DivisorMin", "Делитель максимальной порции";
        bonus: f64 = 0.95, 0.0, 1.0, "Bonus", "Порог дополнительной порции узлов";
        war_base: f64 = 2000.0, 1.0, 1000000.0, "WarBase", "Делитель для военной базы";
        companion_period: u32 = 11, 1, 100000, "CompanionPeriod", "Делитель суток в выборе текста о гибели напарника";
        military: f64 = 6000.0, 1.0, 1000000.0, "Military", "Делитель для военного";
        exp_min: i32 = 250, 0, 10000, "ExpMin", "Нижняя награда за пирата или воина";
        exp_max: i32 = 500, 0, 10000, "ExpMax", "Верхняя награда за пирата или воина";
        peace_min: i32 = 100, 0, 10000, "PeaceMin", "Нижняя награда за мирного";
        peace_max: i32 = 250, 0, 10000, "PeaceMax", "Верхняя награда за мирного";
        pirate_divisor: u32 = 2, 1, 1000000, "PirateDivisor", "Делитель пиратских очков помощника";
        pirate_extra: u32 = 1, 0, 10000, "PirateExtra", "Прибавка пиратских очков помощника";
        assist_exp: i64 = 2, 1, 1000000, "AssistExp", "Делитель опыта помощника";
        assist_rank: u32 = 2, 1, 100, "AssistRank", "Делитель очков помощника";
        enemy: f64 = 0.05, 0.0, 10.0, "Enemy", "Отношение за противника";
        neutral: f64 = 0.1, 0.0, 10.0, "Neutral", "Отношение за прочих";
        base_relation: f64 = 3.0, 0.0, 10.0, "BaseRelation", "Отношение за станцию";
        other_relation: f64 = 2.0, 0.0, 10.0, "OtherRelation", "Отношение за особую цель";
        proximity: f64 = 0.5, 0.0, 10.0, "Proximity", "Отношение в ближайшей звезде";
        far: f64 = 0.05, 0.0, 10.0, "Far", "Отношение в дальней звезде";
        pirate_relation: f64 = 0.5, 0.0, 10.0, "PirateRelation", "База отношения пиратов";
        outside: f64 = 0.5, 0.0, 10.0, "Outside", "Вне пиратской звезды";
        loss_base: f64 = 3.0, 0.0, 10.0, "LossBase", "Отношение пиратов за станцию";
        loss_ship: f64 = 0.05, 0.0, 10.0, "LossShip", "Отношение пиратов за корабль";
        npc: f64 = 0.1, 0.0, 10.0, "Npc", "Доля для NPC";
        calm: f64 = 0.2, 0.0, 10.0, "Calm", "Мирная звезда";
        reach: usize = 3, 1, 100, "Reach", "Делитель числа звёзд влияния";
        extortion_npc: f64 = 0.1, 0.0, 10.0, "ExtortionNpc", "Доля NPC при вымогательстве";
        near_ext: f64 = 0.3, 0.0, 10.0, "NearExt", "Ближняя звезда при вымогательстве";
        far_ext: f64 = 0.05, 0.0, 10.0, "FarExt", "Дальняя звезда при вымогательстве";
        extortion: u8 = 8, 0, 100, "Extortion", "Активность за вымогательство";
        luck: f64 = 0.002, 0.0, 1.0, "Luck", "Шанс спасения";
        away: u16 = 20, 0, 10000, "Away", "Срок без игрока";
        density: f64 = 2.5, 0.0, 100.0, "Density", "Порог рейнджеров на звезду";
        rating: usize = 10, 1, 100, "Rating", "Отсечка места";
        max_rangers: i32 = 3, 0, 10000, "MaxRangers", "Порог местных рейнджеров";
        tank: f64 = 0.5, 0.0, 10.0, "Tank", "Вес бака при спасении";
        engine: f64 = 2.0, 0.0, 10.0, "Engine", "Вес двигателя при спасении";
        hull: i32 = 2, 1, 10000, "Hull", "Делитель прочности при спасении";
        aid: i64 = 2, 1, 1000000, "Aid", "Делитель помощи при спасении";
    }
}

parameters! {
    Galaxy {
        blazer_min:usize=9,1,500,"BlazerMin","Минимум Блазера для вторжения";
        keller_min:usize=11,1,500,"KellerMin","Минимум Келлера для вторжения";
        terron_min:usize=7,1,500,"TerronMin","Минимум Террона для вторжения";
        blazer_radius:usize=8,1,100,"BlazerRadius","Число соседей Блазера при вторжении";
        keller_radius:usize=9,1,100,"KellerRadius","Число соседей Келлера при вторжении";
        terron_radius:usize=7,1,100,"TerronRadius","Число соседей Террона при вторжении";
        alarm: u8 = 10, 0, 100, "Alarm", "Порог враждебности";
        attempts: usize = 12, 1, 100, "Attempts", "Попытки выбора группы";
        weight: f64 = 2.0, 1.0, 10.0, "Weight", "Верхний множитель оценки";
        emergency: f64 = 0.05, 0.0, 1.0, "Emergency", "Экстренная доля звёзд Коалиции";
        flagship: f64 = 0.5, 0.0, 10.0, "Flagship", "Доля силы флагмана";
        foe: f64 = 1.2, 0.0, 10.0, "Foe", "Вес силы противника";
        power: f64 = 10.0, 0.001, 1000.0, "Power", "Множитель своей силы";
        roll_min: i32 = 3, 1, 10000, "RollMin", "Нижний порог проверки сил";
        roll_max: i32 = 10, 1, 10000, "RollMax", "Верхний порог проверки сил";
        edge: f64 = 0.4, 0.0, 1.0, "Edge", "Отступ от центра при сборе";
        initial: f64 = 20.0, 0.0, 100.0, "Initial", "Начальная эффективность исследований";
        materials: f64 = 300.0, 0.001, 1000.0, "Materials", "Полный запас материалов";
        rate_easy: f64 = 0.05, 0.001, 1.0, "RateEasy", "Темп исследований на первом уровне";
        rate_normal: f64 = 0.04, 0.001, 1.0, "RateNormal", "Темп исследований на втором уровне";
        rate_hard: f64 = 0.03, 0.001, 1.0, "RateHard", "Темп исследований на третьем уровне";
        rate_max: f64 = 0.02, 0.001, 1.0, "RateMax", "Темп исследований на четвёртом уровне";
        floor: f64 = 0.00001, 0.00001, 1.0, "Floor", "Минимальный темп";
        blazer: f32 = 1.0f32, 0.1, 10.0, "Blazer", "Множитель исследований Блазера";
        keller: f32 = 1.2, 0.1, 10.0, "Keller", "Множитель исследований Келлера";
        terron: f32 = 0.8, 0.1, 10.0, "Terron", "Множитель исследований Террона";
        period_min: i32 = 2, 1, 10000, "PeriodMin", "Минимальный период расхода";
        period_max: i32 = 5, 1, 10000, "PeriodMax", "Максимальный период расхода";
        hole_easy: i32 = 80, 0, 10000, "HoleEasy", "Верх броска дыры при нулевой сложности";
        hole: i32 = 100, 0, 10000, "Hole", "Верх броска дыры на втором уровне сложности";
        hole_hard_roll: i32 = 130, 0, 10000, "HoleHardRoll", "Верх броска дыры на третьем уровне сложности";
        hole_max_roll: i32 = 170, 0, 10000, "HoleMaxRoll", "Верх броска дыры на четвёртом уровне сложности";
        hole_limit: usize = 2, 0, 30, "HoleLimit", "Порог количества дыр";
        hole_start: u32 = 300, 0, 1000000, "HoleStart", "Первые дни без новых дыр";
        hole_away: i32 = 30, 0, 10000, "HoleAway", "Дней без игрока для дыры";
        hole_min: f64 = 0.7, 0.0, 1.0, "HoleMin", "Минимальная доля радиуса";
        hole_max: f64 = 0.9, 0.0, 1.0, "HoleMax", "Максимальная доля радиуса";
        raid_step: f64 = 8.0, 0.001, 1000.0, "RaidStep", "Шаг сложности рейда";
        raid_growth: f64 = 2f64, 0.0, 10.0, "RaidGrowth", "Рост частоты за шаг";
        raid_one: f64 = 2.0, 0.0, 10.0, "RaidOne", "Множитель набега при исходе 1";
        limit_one: f64 = 2.0, 0.0, 10.0, "LimitOne", "Предел при исходе 1";
        raid_two: f64 = 0.75, 0.0, 10.0, "RaidTwo", "Множитель набега при исходе 2";
        limit_two: f64 = 1.5, 0.0, 10.0, "LimitTwo", "Предел при исходе 2";
        raid_five: f64 = 0.5, 0.0, 10.0, "RaidFive", "Множитель набега при исходе 5";
        limit_five: f64 = 2.0, 0.0, 10.0, "LimitFive", "Предел при исходе 5";
        war_end: f64 = 5.0, 0.001, 1000.0, "WarEnd", "Верхняя граница поправки на войну";
        neighbours: usize = 10, 1, 100, "Neighbours", "Число соседей";
        ally_score: i32 = 2, 0, 100, "AllyScore", "Баллы за союзного соседа";
        negative: f64 = 10.0, 0.001, 1000.0, "Negative", "Модуль отрицательной границы соседства";
        bonus_min: f64 = 0.8, 0.0, 10.0, "BonusMin", "Меньшая поправка соседства";
        positive: f64 = 20.0, 0.001, 1000.0, "Positive", "Положительная граница соседства";
        bonus_max: f64 = 1.2, 0.0, 10.0, "BonusMax", "Большая поправка соседства";
        safe_radius: f64 = 30.0, 0.0, 10000000.0, "SafeRadius", "Радиус защиты игроков при рейде";
        raid_count: usize = 5, 1, 100, "RaidCount", "Минимум участников рейда";
        strangers: usize = 4, 1, 100, "Strangers", "Делитель порога чужих кораблей";
        special_search: usize = 15, 1, 100, "SpecialSearch", "Число соседей запретного созвездия";
        search: usize = 10, 1, 100, "Search", "Обычное число соседей";
        advantage: f64 = 4.0, 0.0, 10.0, "Advantage", "Порог перевеса";
        raid_divisor: usize = 4, 2, 100, "RaidDivisor", "Делитель резерва рейда";
        base_delay: i32 = 10, 0, 10000, "BaseDelay", "Срок полёта базы";
        base_step: f64 = 8.0, 0.001, 1000.0, "BaseStep", "Шаг сложности рейда базы";
        interval: i64 = 55, 1, 1000000, "Interval", "Период рейда базы";
        reduction: i64 = 5, 1, 1000000, "Reduction", "Сокращение периода за уровень";
        chance_base: f64 = 4.0, 0.0, 100.0, "ChanceBase", "Добавка к уровню при рейде базы";
        ratio_min: f64 = 0.3, 0.0, 10.0, "RatioMin", "Нижний порог соотношения";
        weight_min: f64 = 0.1, 0.0, 10.0, "WeightMin", "Вес при малом соотношении";
        ratio_max: f64 = 3.0, 0.0, 10.0, "RatioMax", "Верхний порог соотношения";
        war_threshold: f64 = 5.0, 0.001, 1000.0, "WarThreshold", "Порог войны";
        war_weight: f64 = 0.3, 0.0, 10.0, "WarWeight", "Вес войны";
        base_protection: f64 = 25.0, 0.0, 10000000.0, "BaseProtection", "Радиус защиты при рейде базы";
        base_neighbours: usize = 10, 1, 100, "BaseNeighbours", "Число соседей при рейде базы";
        good: i32 = 2, 0, 100, "Good", "Баллы за дружественного соседа";
        bad: i32 = 2, 0, 100, "Bad", "Штраф за враждебного соседа";
        limit: f64 = 20.0, 0.001, 1000.0, "Limit", "Граница оценки соседей";
        near_min: f64 = 5.0, 0.0, 100.0, "NearMin", "Нижний вес соседей";
        near_max: f64 = 20.0, 0.0, 100.0, "NearMax", "Верхний вес соседей";
        random_min: i32 = 10, 1, 10000, "RandomMin", "Минимум случайной оценки";
        random_max: i32 = 15, 1, 10000, "RandomMax", "Максимум случайной оценки";
        peace: f64 = 10.0, 0.001, 1000.0, "Peace", "База числа мирных";
        military: f64 = 2.0, 0.0, 10.0, "Military", "Вес военных";
        attack_min: i32 = 6, 1, 64, "AttackMin", "Минимальное число нападающих";
        attack_max: i32 = 8, 1, 64, "AttackMax", "Максимальное число нападающих";
        invasion: f64 = 10.0, 0.0, 100.0, "Invasion", "База шанса вторжения";
        growth: f64 = 2f64, 0.0, 10.0, "Growth", "Экспонента вторжения";
        step: f64 = 8.0, 0.001, 1000.0, "Step", "Шаг уровня вторжения";
        gain: f64 = 5.0, 0.0, 100.0, "Gain", "Прирост предела на шаг";
        invasion_limit: f64 = 80.0, 0.0, 100.0, "InvasionLimit", "Базовый предел доли";
        invasion_war: f64 = 10.0, 0.001, 1000.0, "InvasionWar", "Порог войны для вторжения";
        invasion_weight: f64 = 0.3, 0.0, 10.0, "InvasionWeight", "Вес войны для вторжения";
        invasion_protection: f64 = 35.0, 0.0, 10000000.0, "InvasionProtection", "Радиус защиты при вторжении";
        superiority: usize = 4, 1, 100, "Superiority", "Перевес для помощи";
        divisor: usize = 4, 2, 100, "Divisor", "Делитель резерва вторжения";
        presence: i32 = 60, 1, 10000, "Presence", "Верх броска по присутствию";
        inner_share: f64 = 0.8, 0.0, 10.0, "InnerShare", "Перевес источника для подкрепления внутри серии";
        inner_divisor: usize = 6, 1, 100, "InnerDivisor", "Делитель отряда подкрепления внутри серии";
        war_day: i32 = 1000, 0, 1000000, "WarDay", "Добавка к броску дня войны серий";
        war_day_roll: i32 = 1000, 0, 1000000, "WarDayRoll", "Верх броска дня войны серий";
        defend_roll: i32 = 1000, 0, 1000000, "DefendRoll", "Верх броска доли серии при защите от чужой серии";
        strike_roll: i32 = 1400, 0, 1000000, "StrikeRoll", "Верх броска доли серии при ударе по чужой серии";
        strike: f64 = 3.0, 0.0, 100.0, "Strike", "Перевес для удара по чужой серии";
        strike_inner: f64 = 0.6, 0.0, 100.0, "StrikeInner", "То же вдали от звёзд не доминаторов";
        invasion_level1: i64 = 400, 0, 1000, "InvasionLevel1", "Шанс вторжения (‰) на уровне доминаторов 1";
        invasion_level2: i64 = 600, 0, 1000, "InvasionLevel2", "Шанс вторжения (‰) на уровне доминаторов 2";
        invasion_level3: i64 = 800, 0, 1000, "InvasionLevel3", "Шанс вторжения (‰) на уровне доминаторов 3";
        hole_attempts: i32 = 100, 1, 10000, "HoleAttempts", "Попытки выбрать звезду дыры";
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Difficulty {
    pub event: [f64; 4],
    pub term: [f64; 4],
    pub arcade: [f64; 4],
    pub money: [f64; 4],
    pub materials: [i32; 4],
}
impl Default for Difficulty {
    fn default() -> Self {
        Self {
            event: [0.7, 1.0, 1.2, 1.5],
            term: [0.85, 1.0, 1.15, 1.3],
            arcade: [1.3, 1.0, 0.6, 0.3],
            money: [1.2, 1.0, 0.7, 0.5],
            materials: [2, 4, 5, 6],
        }
    }
}
impl Difficulty {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Difficulty");
        for (name, values, desc, linear) in [
            ("Event", &mut self.event, "Множитель событий", true),
            ("Term", &mut self.term, "Множитель сроков", true),
            ("Arcade", &mut self.arcade, "Множитель аркады", false),
            ("Money", &mut self.money, "Множитель наград", false),
        ] {
            for (i, v) in values.iter_mut().enumerate() {
                f.key(
                    &format!("{name}{i}"),
                    v,
                    0.1,
                    5.0,
                    &format!("{desc} на уровне {i} «Уровни сложности»"),
                )?;
            }
            let (i, j) = if linear { (2, 3) } else { (3, 2) };
            f.ordered(
                &format!("{name}{i}"),
                values[i],
                &format!("{name}{j}"),
                values[j],
            )?;
            if !linear && values[3] / values[2] < 0.25 {
                return Err(format!("Difficulty.{name}3 меньше четверти {name}2"));
            }
        }
        for (i, v) in self.materials.iter_mut().enumerate() {
            f.key(
                &format!("Materials{i}"),
                v,
                1,
                1000,
                "Расход материала «Уровни сложности»",
            )?;
        }
        f.ordered(
            "Materials2",
            self.materials[2],
            "Materials3",
            self.materials[3],
        )?;
        Ok(())
    }
    pub fn event(&self, l: u8) -> f64 {
        crate::levels::linear(l, self.event)
    }
    pub fn term(&self, l: u8) -> f64 {
        crate::levels::linear(l, self.term)
    }
    pub fn arcade(&self, l: u8) -> f64 {
        crate::levels::geometric(l, self.arcade)
    }
    pub fn money(&self, l: u8) -> f64 {
        crate::levels::geometric(l, self.money)
    }
    pub fn materials(&self, l: u8) -> i32 {
        crate::levels::linear_int(l, self.materials)
    }
}

impl Generation {
    /// Материал исследований каждой серии в новой игре по уровню сложности «сканирование»: 200,
    /// 100, 70, 30 т, выше третьего — 0.
    pub fn research_start(&self, level: u8) -> u32 {
        [
            self.research0,
            self.research1,
            self.research2,
            self.research3,
        ]
        .get(usize::from(level))
        .copied()
        .unwrap_or(0)
    }
    pub fn promotions(&self) -> [u32; 5] {
        [
            self.promotions0,
            self.promotions1,
            self.promotions2,
            self.promotions3,
            self.promotions4,
        ]
    }
}

parameters! {
    Stock {
        pick_attempts: i32 = 1000, 1, 10000, "PickAttempts", "Попытки выбора модуля";
        pick_item_attempts: i32 = 2000, 1, 10000, "PickItemAttempts", "Предел попыток выбора модуля под предмет";
        pick_step: i32 = 99, 1, 10000, "PickStep", "Период расширения окна";
        pick_width: i32 = 10, 0, 10000, "PickWidth", "Расширение окна приоритета";
        tech_full: i32 = 5, 1, 10000, "TechFull", "Планет для полного уровня";
        tech_lower: i32 = 2, 1, 10000, "TechLower", "Планет для соседнего уровня";
        tech_penalty: i32 = 2, 1, 8, "TechPenalty", "Снижение при нехватке планет";
        rare_series: i32 = 100, 1, 100, "RareSeries", "Предел редкой серии станции";
        ordinary_series: i32 = 30, 1, 100, "OrdinarySeries", "Предел обычной серии станции";
        level_div: i32 = 2, 1, 8, "LevelDiv", "Делитель минимального уровня";
        pirate_owner: i32 = 70, 0, 100, "PirateOwner", "Порог выбора пиратского владельца";
        special_width: i32 = 40, 0, 100, "SpecialWidth", "Диапазон приоритета особого модуля";
        special_tries: usize = 11, 1, 100, "SpecialTries", "Попыток выбора особого модуля";
        bank_min: i32 = 70, 0, 100, "BankMin", "Прочность товара бизнес-центра от";
        worn_max: i32 = 60, 0, 100, "WornMax", "Прочность товара пиратов и строителей до";
        war_min: i32 = 60, 0, 100, "WarMin", "Прочность товара военной базы от";
        flagship_mass: i32 = 2, 1, 10, "FlagshipMass", "Множитель массы для флагмана";
        bank_divisor:i32=5,1,1000,"StationDivisor","Делитель шага приоритета станции";
        bank_span:i32=20,0,1000,"StationSpan","Исходная ширина окна станции";
        bank_growth:i32=4,0,1000,"StationGrowth","Рост окна станции";
        repair:i32=2,0,9,"Repair","Допуск к уровню техники для ремонта";
        priority: i32 = 40, 0, 100, "Priority", "Разброс приоритета главной пиратской планеты";
        draws: usize = 11, 1, 100, "Draws", "Попытки выбора особого модуля";
        level_divisor: i32 = 2, 1, 10000, "LevelDivisor", "Делитель нижнего уровня предмета";
        level_discount: i32 = 1, 0, 10000, "LevelDiscount", "Вычет нижнего уровня";
        flagship: f64 = 2.0, 0.001, 1000.0, "Flagship", "Размер на флагмане";
        gear_min: f64 = 0.5, 0.001, 1000.0, "GearMin", "Нижний размер от среднего";
        gear_max: f64 = 2.0, 0.001, 1000.0, "GearMax", "Верхний размер от среднего";
        start: f64 = 2.0, 1.0, 8.0, "Start", "Начало роста по технике";
        end: f64 = 7.0, 1.0, 8.0, "End", "Конец роста по технике";
        limit: f64 = 500.0, 0.0, 10000000.0, "Limit", "База верхнего предела корпуса";
        bank_floor: i32 = 350, 1, 10000, "BankFloor", "Минимум корпуса бизнес-центра";
        floor: i32 = 250, 1, 10000, "Floor", "Минимум прочих корпусов";
        bank_step: i32 = 50, 0, 10000, "BankStep", "Шаг бизнес-центра для типов 3 и 4";
        planet_step: i32 = 40, 0, 10000, "PlanetStep", "Обычный шаг для типов 3 и 4";
        small_step: i32 = 10, 0, 10000, "SmallStep", "Шаг для типа 5";
        step: i32 = 25, 0, 10000, "Step", "Шаг для прочих типов";
        hull_divisor: i32 = 2, 1, 10000, "HullDivisor", "Делитель нижнего предела корпуса";
        initial: f64 = 350.0, 1.0, 100000.0, "Initial", "Ранний верхний предел";
        bank: i32 = 400, 0, 10000, "Bank", "Бизнес-центр, добавка для типов 3 и 4";
        ordinary: i32 = 300, 0, 10000, "Ordinary", "Обычная добавка для типов 3 и 4";
        small: i32 = 50, 0, 10000, "Small", "Добавка для типа 5";
        other: i32 = 200, 0, 10000, "Other", "Добавка для прочих типов";
        flagship_hull: i32 = 2, 1, 10, "FlagshipHull", "Множитель корпуса флагмана";
        hull_draws: i32 = 101, 1, 10000, "HullDraws", "Попытки выбора типа корпуса";
        reject: f64 = 0.8, 0.0, 1.0, "Reject", "Шанс исключения корпуса по правительству";
        window_step: i32 = 7, 1, 10000, "WindowStep", "Делитель шага приоритета планеты";
        window_span: i32 = 10, 0, 10000, "WindowSpan", "Исходная ширина окна планеты";
        window_growth: i32 = 3, 0, 10000, "WindowGrowth", "Рост окна планеты";
        module_skip: i32 = 50, 0, 100, "ModuleSkip", "Верхний порог пропуска модуля";
        module_base: f64 = 70.0, 0.0, 100.0, "ModuleBase", "Начальный приоритет модуля";
        module_retries: i32 = 50, 0, 1000, "ModuleRetries", "Повторные попытки выбора модуля";
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Factors {
    pub workshop: Workshop,
    pub hull_kind: [f64; 11],
    pub level: [[f64; 8]; 3],
    pub owner: [[f64; 8]; 3],
    pub fear: [f64; 8],
    pub share: [[f64; 5]; 5],
    pub mining: [i32; 18],
    pub drop_value: [f64; 8],
    pub force: [f64; 8],
    pub attitude: [f64; 5],
    pub attitude_cap: [i32; 5],
    pub attitude_floor: i32,
    pub trade: [f64; 7],
    pub residual: [f64; 7],
    pub wealth: [f64; 6],
    pub wealth_edge: f64,
    pub wealth_excess: f64,
}
impl Default for Factors {
    fn default() -> Self {
        Self {
            workshop: Workshop::default(),
            hull_kind: crate::ai::power::HULL_KIND,
            level: crate::ai::power::LEVEL,
            owner: crate::ai::power::OWNER,
            fear: [0.8, 0.9, 1.0, 1.3, 1.2, 1.0, 1.0, 0.5],
            share: crate::gov_kinds::SHARES,
            mining: crate::rocks::MINING,
            drop_value: crate::dom_program::DROP_K,
            force: crate::ai::forces::DOM_K,
            attitude: [1.1, 1.5, 0.9, 0.7, 0.6],
            attitude_cap: [60, 80, 45, 35, 35],
            attitude_floor: 30,
            trade: crate::ai::trade::TRADE_PERCENT,
            residual: crate::ai::buy::RESIDUAL_PERCENT,
            wealth: [0.0, 0.01, 0.0125, 0.016667, 0.02, 0.025],
            wealth_edge: 5000.0,
            wealth_excess: 0.3,
        }
    }
}
impl Factors {
    /// Базовые коэффициенты корпуса из Lang.dat. При неполной таблице сохраняем
    /// значения отсутствующих ячеек. Явные настройки MVRules накладываются позже.
    pub fn read_hull_tables(&mut self, shop: &crate::shopdata::ShopTables) {
        let read = |key: &str, dst: &mut [f64]| {
            if let Some(row) = shop.item_levels.get(key) {
                for (out, &value) in dst.iter_mut().zip(row) {
                    if (0.01..=10.0).contains(&value) {
                        *out = value;
                    }
                }
            }
        };
        read("Hull.mFragilityByShipType", &mut self.hull_kind);
        for (class, name) in ["Energy", "Missile", "Splinter"].iter().enumerate() {
            read(
                &format!("Hull.mFragilityByLevel{name}"),
                &mut self.level[class],
            );
            read(
                &format!("Hull.mFragilityByOwner{name}"),
                &mut self.owner[class],
            );
        }
    }

    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        self.workshop.visit(f)?;
        f.group("Factors");
        for (i0, x) in self.hull_kind.iter_mut().enumerate() {
            f.key(
                &format!("HullKind{i0}"),
                x,
                0.01,
                10.0,
                "Хрупкость по типу корпуса",
            )?;
        }
        for (i1, x) in self.level.iter_mut().enumerate() {
            for (i0, x) in x.iter_mut().enumerate() {
                f.key(
                    &format!("Level{i1}_{i0}"),
                    x,
                    0.01,
                    10.0,
                    "Хрупкость по классу урона и уровню",
                )?;
            }
        }
        for (i1, x) in self.owner.iter_mut().enumerate() {
            for (i0, x) in x.iter_mut().enumerate() {
                f.key(
                    &format!("Owner{i1}_{i0}"),
                    x,
                    0.01,
                    10.0,
                    "Хрупкость по классу урона и владельцу",
                )?;
            }
        }
        for (i0, x) in self.fear.iter_mut().enumerate() {
            f.key(&format!("Fear{i0}"), x, 0.0, 10.0, "Порог страха владельца")?;
        }
        for (i1, x) in self.share.iter_mut().enumerate() {
            for (i0, x) in x.iter_mut().enumerate() {
                f.key(
                    &format!("Share{i1}_{i0}"),
                    x,
                    0.0,
                    1.0,
                    "Доля заданий по правлению и виду",
                )?;
            }
        }
        for (i0, x) in self.mining.iter_mut().enumerate() {
            f.key(
                &format!("Mining{i0}"),
                x,
                1,
                100,
                "Делитель выхода минералов по виду орудия",
            )?;
        }
        for (i0, x) in self.drop_value.iter_mut().enumerate() {
            f.key(
                &format!("DropValue{i0}"),
                x,
                0.0,
                100.0,
                "Ценность груза по виду доминатора",
            )?;
        }
        for (i0, x) in self.force.iter_mut().enumerate() {
            f.key(
                &format!("Force{i0}"),
                x,
                0.0,
                100.0,
                "Вклад вида доминатора в силу звезды",
            )?;
        }
        for (i0, x) in self.attitude.iter_mut().enumerate() {
            f.key(
                &format!("Attitude{i0}"),
                x,
                0.0,
                10.0,
                "Множитель отношения планеты по расе",
            )?;
        }
        for (i0, x) in self.attitude_cap.iter_mut().enumerate() {
            f.key(
                &format!("AttitudeCap{i0}"),
                x,
                0,
                100,
                "Максимум отношения планеты",
            )?;
        }
        f.key(
            "AttitudeFloor",
            &mut self.attitude_floor,
            0,
            100,
            "Минимум отношения планеты",
        )?;

        for (i0, x) in self.trade.iter_mut().enumerate() {
            f.key(
                &format!("Trade{i0}"),
                x,
                0.0,
                100.0,
                "Доля разницы цен по навыку торговли в процентах",
            )?;
        }
        for (i0, x) in self.residual.iter_mut().enumerate() {
            f.key(
                &format!("Residual{i0}"),
                x,
                0.0,
                100.0,
                "Доля цены снаряжения по навыку торговли в процентах",
            )?;
        }
        for (i0, x) in self.wealth.iter_mut().enumerate() {
            f.key(
                &format!("Wealth{i0}"),
                x,
                0.0,
                1.0,
                "Доля капитала при вымогательстве",
            )?;
        }
        f.key(
            "WealthEdge",
            &mut self.wealth_edge,
            0.0,
            100000000.0,
            "Порог снижения требования",
        )?;

        f.key(
            "WealthExcess",
            &mut self.wealth_excess,
            0.0,
            1.0,
            "Доля превышения порога требования",
        )?;

        for (i, &cap) in self.attitude_cap.iter().enumerate() {
            f.ordered(
                "AttitudeFloor",
                self.attitude_floor,
                &format!("AttitudeCap{i}"),
                cap,
            )?;
        }
        Ok(())
    }
}

parameters! {
    Keller {
        attack_min: i32 = 60, 1, 10000, "AttackMin", "Период атаки от";
        attack_max: i32 = 80, 1, 10000, "AttackMax", "Период атаки до";
        tech_low: f64 = 2.0, 0.0, 4.0, "TechLow", "Начало шкалы техники";
        tech_high: f64 = 7.0, 5.0, 8.0, "TechHigh", "Конец шкалы техники";
        extra_days: f64 = 20.0, 0.0, 10000000.0, "ExtraDays", "Задержка при низкой технике";
        cycle: i64 = 230, 1, 1000000, "Cycle", "Период безусловного выхода";
        urgent_min: i32 = 5, 1, 10000, "UrgentMin", "Частый выход от";
        urgent_max: i32 = 10, 1, 10000, "UrgentMax", "Частый выход до";
        last_stars: usize = 2, 1, 100, "LastStars", "Мало звёзд у доминаторов";
        reinforce_from: i64 = 1000, 1, 1000000, "ReinforceFrom", "Начало подкреплений";
        share_low: f64 = 0.7, 0.0, 0.99, "ShareLow", "Нижняя доля серии";
        share_high: f64 = 1.2, 1.0, 10.0, "ShareHigh", "Верхняя доля серии";
        grace: f64 = 300.0, 0.001, 1000.0, "Grace", "Срок защиты игрока";
        initial_radius: f64 = 70.0, 0.0, 10000000.0, "InitialRadius", "Прибавка к радиусу в начале";
        radius: f64 = 35.0, 0.0, 10000000.0, "Radius", "Базовый радиус защиты";
        defenders: usize = 6, 1, 100, "Defenders", "Предел защитников цели";
        easy: f64 = 1.2, 0.0, 10.0, "Easy", "Защита домов на лёгкой";
        normal: f64 = 1.0, 0.0, 10.0, "Normal", "Защита домов на обычной";
        hard: f64 = 0.7, 0.0, 10.0, "Hard", "Защита домов на трудной";
        very_hard: f64 = 0.5, 0.0, 10.0, "VeryHard", "Защита домов на очень трудной";
        extra_hard: f64 = 0.2, 0.0, 10.0, "ExtraHard", "Шаг выше очень трудной";
        distance: i64 = 2, 0, 100, "Distance", "Вес дальности";
        battle: i64 = 2, 0, 100, "Battle", "Вес идущего боя";
        crowd: f64 = 10.0, 2.0, 100.0, "Crowd", "Насыщение счёта по числу кораблей";
        single: f64 = 2.0, 0.0, 10.0, "Single", "Вес одного корабля";
        many: f64 = 10.0, 0.0, 100.0, "Many", "Вес толпы";
        noise: f64 = 3.0, 1.0, 10.0, "Noise", "Разброс оценки";
        home_days: f64 = 800.0, 0.0, 10000000.0, "HomeDays", "Длительность защиты домов";
        home_base: f64 = 300.0, 0.0, 10000000.0, "HomeBase", "Постоянная защиты домов";
        hole_min: i32 = 2000, 1, 10000, "HoleMin", "Радиус дыры от";
        hole_max: i32 = 3000, 1, 10000, "HoleMax", "Радиус дыры до";
        random_ships: f64 = 0.125, 0.0, 1.0, "RandomShips", "Разброс размера отряда";
        aggro: f64 = 1.25, 0.0, 10.0, "Aggro", "Вклад агрессии";
        base_share: i32 = 60, 1, 10000, "BaseShare", "Опорная доля доминаторов";
        small_side: f64 = 12.0, 0.0, 100.0, "SmallSide", "Отряд при малой доле";
        large_side: f64 = 2.0, 0.0, 100.0, "LargeSide", "Отряд при высокой доле";
        team: i32 = 13, 0, 100, "Team", "База отряда на особой сложности";
        team_step: i32 = 2, 0, 20, "TeamStep", "Шаг отряда по сложности";
        force_scale: f64 = 100.0, 0.001, 1000.0, "ForceScale", "Число звёзд для снижения класса";
        force_level: f64 = 5.0, 1.0, 8.0, "ForceLevel", "Начальный уровень отряда";
        slow: f64 = 30.0, 0.0, 100.0, "Slow", "Добавка к периоду ухода без игрока";
        early: f64 = 5.0, 0.0, 100.0, "Early", "Период ухода в начале";
        late: f64 = 30.0, 0.0, 100.0, "Late", "Период ухода в конце";
        retreat_hp: i32 = 1300, 1, 10000, "RetreatHp", "Порог прочности для ухода";
        retreat_tech: i32 = 7, 1, 8, "RetreatTech", "Техника для ухода при игроке";
        coalition: f64 = 70.0, 0.0, 100.0, "Coalition", "Процент коалиции для ухода";
        stay: i64 = 3, 1, 1000000, "Stay", "Минимум суток до ухода";
        research_hp: i32 = 700, 1, 10000, "ResearchHp", "Порог прочности при исследовании";
        keep: f64 = 10.0, 0.0, 100.0, "Keep", "Срок жизни дыры миссии";
        normal_life: i64 = 200, 1, 1000000, "NormalLife", "Срок жизни обычной дыры";
    }
}

parameters! {
    Banking {
        null_days: i64 = 1095, 1, 1000000, "NullDays", "Дней влияния списания долга";
        null_factor: f64 = 0.5f64, 0.0, 1.0, "NullFactor", "Остаток кредита после списания";
        capital_div: f64 = 3.0, 0.001, 1000.0, "CapitalDiv", "Делитель капитала";
        capital_spread: f64 = 3.0, 0.0, 100.0, "CapitalSpread", "Разброс делителя";
        credit_period: i64 = 191, 1, 1000000, "CreditPeriod", "Период смены суммы";
        credit_limit: i64 = 1000000, 1, 2000000, "CreditLimit", "Предел среднего кредита";
        small_div: i64 = 2, 1, 100, "SmallDiv", "Делитель малого кредита";
        term_spread: f64 = 2.0, 0.0, 10.0, "TermSpread", "Разброс срока";
        term_period: i64 = 377, 1, 1000000, "TermPeriod", "Период смены срока";
        days: f64 = 360.0, 0.001, 1000.0, "Days", "Базовый срок кредита";
        large_mult: i64 = 2, 1, 10, "LargeMult", "Множитель большого кредита";
        large_rate: f64 = 1.2, 1.0, 5.0, "LargeRate", "Возврат большого кредита";
        large_term: i64 = 2, 1, 10, "LargeTerm", "Делитель срока большого кредита";
        regular_rate: f64 = 1.15, 1.0, 5.0, "RegularRate", "Возврат среднего кредита";
        small_rate: f64 = 1.1, 1.0, 5.0, "SmallRate", "Возврат малого кредита";
        small_term: i64 = 3, 1, 10, "SmallTerm", "Множитель срока малого кредита";
        rate: f64 = 7.0, 0.0, 100.0, "Rate", "Ставка вклада";
        reduction: f64 = 6.0, 0.0, 100.0, "Reduction", "Снижение ставки";
        from: f64 = 5.0, 0.0, 100.0, "From", "Порог доли доминаторов";
        scale: f64 = 90.0, 0.001, 1000.0, "Scale", "Ширина шкалы доли";
        second: i64 = 2, 1, 100, "Second", "Делитель второго вклада";
        third: i64 = 4, 1, 100, "Third", "Делитель третьего вклада";
        deposit_min: i64 = 1000, 1, 1000000, "DepositMin", "Минимум вклада";
        deposit_max: i64 = 10000000, 1, 100000000, "DepositMax", "Максимум вклада";
        fine_div: i64 = 2, 1, 100, "FineDiv", "Делитель пени";
        fine_limit: i64 = 8, 1, 100, "FineLimit", "Ограничение пени по капиталу";
        renew: f64 = 0.7, 0.001, 1000.0, "Renew", "Множитель отсрочки";
        renew_spread: f64 = 0.8, 0.0, 10.0, "RenewSpread", "Разброс отсрочки";
        renew_period: i64 = 80, 1, 1000000, "RenewPeriod", "Период смены отсрочки";
        renew_days: f64 = 300.0, 0.001, 1000.0, "RenewDays", "Длина отсрочки";
        overdue: i32 = 3, 1, 10000, "Overdue", "Число просрочек до взыскания";
        prize_center: u32 = 33, 1, 3650, "PrizeCenter", "Период выбора центра для приза";
        prize: i32 = 30, 0, 100, "Prize", "Шанс приза";
        prize_step: i32 = 10, 0, 100, "PrizeStep", "Добавка за год";
        prize_period: u32 = 7, 1, 3650, "PrizePeriod", "Период розыгрыша приза";
        prize_cost: f64 = 0.1, 0.0, 1.0, "PrizeCost", "Нижняя доля стоимости приза";
        hate: i32 = 50, 0, 100, "Hate", "Потеря отношения за просрочку";
        policy_years: i32 = 5, 1, 100, "PolicyYears", "Срок полиса в годах";
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Services {
    pub probe_speed: [[u8; 3]; 6],
    pub probe_size: [i32; 6],
    pub probe_wear: [i32; 6],
    pub probe_limit: [i32; 7],
    pub program_cost: [i64; 7],
    pub program_count: [i32; 7],
    pub program_floor: i64,
    pub program_activity: u8,
    pub tech_cost: [f64; 3],
    pub tech_div: f64,
    pub tech_max: i64,
    pub node_low: [i32; 3],
    pub node_high: [i32; 3],
}
impl Default for Services {
    fn default() -> Self {
        Self {
            probe_speed: crate::probe::TYPES.map(|x| x.0),
            probe_size: crate::probe::TYPES.map(|x| x.1),
            probe_wear: crate::probe::TYPES.map(|x| x.3),
            probe_limit: crate::probe::LIMIT,
            program_cost: crate::talk::program::PROGRAMS.map(|x| x.3),
            program_count: crate::talk::program::PROGRAMS.map(|x| x.2),
            program_floor: 100,
            program_activity: 3,
            tech_cost: crate::talk::science::SERIES.map(|x| x.2),
            tech_div: 30.0,
            tech_max: 2,
            node_low: crate::talk::nodes::LEVELS.map(|x| x.1),
            node_high: crate::talk::nodes::LEVELS.map(|x| x.2),
        }
    }
}
impl Services {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Services");
        for (i1, x) in self.probe_speed.iter_mut().enumerate() {
            for (i0, x) in x.iter_mut().enumerate() {
                f.key(
                    &format!("ProbeSpeed{i1}_{i0}"),
                    x,
                    0,
                    100,
                    "Скорость зонда по модели и местности",
                )?;
            }
        }
        for (i0, x) in self.probe_size.iter_mut().enumerate() {
            f.key(&format!("ProbeSize{i0}"), x, 2, 1000, "Размер зонда")?;
        }
        for (i0, x) in self.probe_wear.iter_mut().enumerate() {
            f.key(&format!("ProbeWear{i0}"), x, 1, 5, "Уровень износа зонда")?;
        }
        for (i0, x) in self.probe_limit.iter_mut().enumerate() {
            f.key(
                &format!("ProbeLimit{i0}"),
                x,
                0,
                100,
                "Лимит зондов по технике",
            )?;
        }
        for (i0, x) in self.program_cost.iter_mut().enumerate() {
            f.key(
                &format!("ProgramCost{i0}"),
                x,
                1,
                1000000,
                "Базовая цена программы в узлах",
            )?;
        }
        for (i0, x) in self.program_count.iter_mut().enumerate() {
            f.key(
                &format!("ProgramCount{i0}"),
                x,
                1,
                1000,
                "Количество программ в наборе",
            )?;
        }
        f.key(
            "ProgramFloor",
            &mut self.program_floor,
            0,
            1000000,
            "Минимум узлов после скидки",
        )?;

        f.key(
            "ProgramActivity",
            &mut self.program_activity,
            0,
            100,
            "Активность пирата за покупку",
        )?;

        for (i0, x) in self.tech_cost.iter_mut().enumerate() {
            f.key(
                &format!("TechCost{i0}"),
                x,
                0.0,
                10.0,
                "Цена технологии по серии",
            )?;
        }
        f.key(
            "TechDiv",
            &mut self.tech_div,
            1.0,
            1000.0,
            "Делитель капитала для цены технологии",
        )?;

        f.key(
            "TechMax",
            &mut self.tech_max,
            1,
            100,
            "Максимум цены в крупных суммах",
        )?;

        for (i0, x) in self.node_low.iter_mut().enumerate() {
            f.key(&format!("NodeLow{i0}"), x, 0, 100, "Приоритет модуля от")?;
        }
        for (i0, x) in self.node_high.iter_mut().enumerate() {
            f.key(&format!("NodeHigh{i0}"), x, 0, 100, "Приоритет модуля до")?;
        }
        for i in 0..self.node_low.len() {
            f.ordered(
                &format!("NodeLow{i}"),
                self.node_low[i],
                &format!("NodeHigh{i}"),
                self.node_high[i],
            )?;
        }
        Ok(())
    }
}

parameters! {
    ProbeOffer {
        first: f64 = 0.2, 0.0, 1.0, "First", "Порог прибавки в первой местности";
        second: f64 = 0.4, 0.0, 1.0, "Second", "Порог прибавки во второй местности";
        third: f64 = 0.6, 0.0, 1.0, "Third", "Порог прибавки в третьей местности";
        tech_low: f64 = 4.0, 0.0, 5.0, "TechLow", "Техника в начале шкалы цены";
        tech_high: f64 = 8.0, 6.0, 10.0, "TechHigh", "Техника в конце шкалы цены";
        mass: f64 = 1.5, 0.0, 10.0, "Mass", "Множитель массы при высокой технике";
        base_div: i32 = 2, 1, 10000, "BaseDiv", "Делитель базовой массы";
        price_spread: f64 = 2.0, 1.0, 10.0, "PriceSpread", "Разброс цены";
        add_min: i32 = 150, 0, 10000, "AddMin", "Доплата от";
        add_max: i32 = 200, 0, 10000, "AddMax", "Доплата до";
        price_tech: f64 = 3.0, 0.0, 10.0, "PriceTech", "Рост доплаты с техникой";
        light: f64 = 10.0, 0.0, 25.0, "Light", "Малый вес";
        heavy: f64 = 50.0, 26.0, 1000.0, "Heavy", "Большой вес";
        light_extra: f64 = 2.0, 0.0, 10.0, "LightExtra", "Коэффициент лёгкого зонда";
        wear_max: i32 = 10, 1, 10000, "WearMax", "Верхняя граница износа";
        wear_spread: f64 = 30.0, 0.0, 100.0, "WearSpread", "Разброс износа";
        type_start: f64 = 2.0, 0.0, 4.0, "TypeStart", "Низкая техника для выбора модели";
        type_end: f64 = 7.0, 5.0, 10.0, "TypeEnd", "Высокая техника для выбора модели";
        early: f64 = 1.0, 0.0, 5.0, "Early", "Максимум номера ранней модели";
        late: f64 = 5.0, 0.0, 5.0, "Late", "Максимум номера поздней модели";
    }
}

parameters! {
    NodesDeal {
        base: f64 = 2000.0, 0.0, 10000000.0, "Base", "Базовая стоимость модуля";
        priority: f64 = 19.0, 0.0, 100.0, "Priority", "Скидка за единицу приоритета";
        spread_min: f64 = 0.8, 0.0, 1.0, "SpreadMin", "Разброс цены от";
        spread_max: f64 = 1.2, 1.0, 10.0, "SpreadMax", "Разброс цены до";
        div: f64 = 1.5, 0.001, 1000.0, "Div", "Делитель цены модуля";
        previous: i64 = 2, 1, 1000000, "Previous", "Делитель цены прошлого уровня";
        rare_cycle: i64 = 33, 1, 1000000, "RareCycle", "Период редкого предложения";
        rare_top: i32 = 20, 0, 100, "RareTop", "Верхний приоритет редкого модуля";
        refresh: i64 = 57, 1, 1000000, "Refresh", "Период обновления выбора";
        return_share: f64 = 0.3, 0.0, 1.0, "ReturnShare", "Доля цены при возврате";
        return_floor: i64 = 5, 1, 1000000, "ReturnFloor", "Минимум при возврате";
    }
}

parameters! {
    Propulsion {
        turn_min: f64 = 200.0, 1.0, 499.0, "TurnMin", "Скорость начала шкалы поворота";
        turn_max: f64 = 1000.0, 500.0, 5000.0, "TurnMax", "Скорость конца шкалы поворота";
        turn_factor: f64 = 5.0, 0.001, 1000.0, "TurnFactor", "Коэффициент поворота в конце шкалы";
        tech_gap: i32 = 4, 0, 8, "TechGap", "Допустимое отставание знания техники";
        magnet_range: i32 = 10, 0, 10000, "MagnetRange", "Снижение дальности магнитным эффектом";
        magnet_radar: i32 = 100, 0, 10000, "MagnetRadar", "Снижение радара магнитным эффектом";
        jump_penalty: f64 = 2.0, 1.0, 100.0, "JumpPenalty", "Делитель прыжка при незнании";
        disease: f64 = 1.2, 0.0, 10.0, "Disease", "Множитель массы больного малока";
        recovery: i32 = 10, 0, 100, "Recovery", "Восстановление тяги за сутки";
        heavy: f64 = 4.0, 1.01, 100.0, "Heavy", "Отношение тяжёлой массы к средней";
        heavy_speed: f64 = 0.333, 0.001, 1.0, "HeavySpeed", "Доля скорости тяжёлого корабля";
        power_floor: f64 = 0.5, 0.001, 1.0, "PowerFloor", "Доля скорости при нулевой тяге";
        classic_broken: f64 = 0.6, 0.0, 1.0, "ClassicBroken", "Сломанный двигатель в классической формуле";
        classic_program: f64 = 0.5, 0.0, 1.0, "ClassicProgram", "Программа в классической формуле";
        stim: f64 = 1.3, 0.0, 10.0, "Stim", "Множитель стимулятора";
        classic_floor: f64 = 167.0, 0.0, 10000000.0, "ClassicFloor", "Минимум классической скорости";
        broken: f64 = 0.6f64, 0.001, 1.0, "Broken", "Штраф поломки";
        ignorance: f64 = 0.4f64, 0.001, 1.0, "Ignorance", "Штраф незнания";
        program: f64 = 0.5f64, 0.001, 1.0, "Program", "Штраф программы";
        floor: f64 = 200.0f64, 0.0, 10000000.0, "Floor", "Опорная скорость снизу";
        below: f64 = 0.2, 0.0, 1.0, "Below", "Доля скорости ниже нижней границы";
        third: f64 = 2000.0, 0.0, 10000000.0, "Third", "Третий порог скорости";
        third_base: f64 = 1250.0, 0.0, 10000000.0, "ThirdBase", "Третья постоянная скорости";
        third_slope: f64 = 0.2, 0.0, 1.0, "ThirdSlope", "Третий коэффициент скорости";
        second: f64 = 1500.0, 0.0, 10000000.0, "Second", "Второй порог скорости";
        second_base: f64 = 650.0, 0.0, 10000000.0, "SecondBase", "Вторая постоянная скорости";
        second_slope: f64 = 0.5, 0.0, 1.0, "SecondSlope", "Второй коэффициент скорости";
        first: f64 = 1000.0, 0.0, 10000000.0, "First", "Первый порог скорости";
        first_base: f64 = 200.0, 0.0, 10000000.0, "FirstBase", "Первая постоянная скорости";
        first_slope: f64 = 0.8, 0.0, 1.0, "FirstSlope", "Первый коэффициент скорости";
        boss_floor: f64 = 350.0, 0.0, 10000000.0, "BossFloor", "Минимальная скорость босса";
    }
}

parameters! {
    Prizes {
        coward_from: i64 = 3, 1, 1000000, "CowardFrom", "Неудач до ордена за трусость";
        coward_mult: i64 = 2, 1, 10, "CowardMult", "Рост порога трусости";
        coward_count: usize = 10, 1, 32, "CowardCount", "Число порогов трусости";
        period: i32 = 51, 1, 10000, "Period", "Смена шанса награды";
        tech_low: f64 = 3.0, 0.0, 5.0, "TechLow", "Начало шкалы техники";
        tech_high: f64 = 8.0, 6.0, 10.0, "TechHigh", "Конец шкалы техники";
        quest_limit: f64 = 5.0, 2.0, 100.0, "QuestLimit", "Предел числа артефактов задания";
        battle_limit: f64 = 5.0, 0.001, 1000.0, "BattleLimit", "Предел числа артефактов боя";
        ceremony_limit: f64 = 6.0, 0.001, 1000.0, "CeremonyLimit", "Предел числа артефактов церемонии";
        order_cycle: i32 = 33, 1, 10000, "OrderCycle", "Смена веса орденов";
        program_cycle: i32 = 41, 1, 10000, "ProgramCycle", "Смена веса программ";
        artifact_cycle: i32 = 57, 1, 10000, "ArtifactCycle", "Смена веса артефактов";
        module_cycle: i32 = 77, 1, 10000, "ModuleCycle", "Смена веса модулей";
        celebration_cycle: i32 = 100, 1, 10000, "CelebrationCycle", "Смена весов церемонии";
        celebration_module: i32 = 107, 1, 10000, "CelebrationModule", "Смена веса модулей церемонии";
        noise_min: i32 = 5, 1, 10000, "NoiseMin", "Разброс веса от";
        noise_max: i32 = 25, 1, 10000, "NoiseMax", "Разброс веса до";
        type_cycle: u32 = 65, 1, 10000, "TypeCycle", "Смена вида программ";
        easy: f64 = 4.0, 1.0, 100.0, "Easy", "Число программ при нулевой сложности";
        normal: f64 = 3.0, 1.0, 100.0, "Normal", "Число программ при первой сложности";
        hard: f64 = 2.0, 1.0, 100.0, "Hard", "Число программ при второй и третьей сложности";
        low_stock: f64 = 2.0, 0.0, 5.0, "LowStock", "Малый запас программ";
        high_stock: f64 = 10.0, 6.0, 100.0, "HighStock", "Большой запас программ";
        amount_cycle: u32 = 25, 1, 10000, "AmountCycle", "Смена количества программ";
        start_priority: f64 = 70.0, 0.0, 100.0, "StartPriority", "Начальный приоритет модуля";
        battle_priority: f64 = 0.0, 0.0, 100.0, "BattlePriority", "Конечный приоритет модуля боя";
        end_priority: f64 = 20.0, 0.0, 100.0, "EndPriority", "Конечный приоритет модуля";
        width: i32 = 30, 0, 100, "Width", "Ширина приоритета";
        tries: u32 = 50u32, 1, 1000, "Tries", "Дополнительные попытки выбора";
        choice_cycle: u32 = 77, 1, 10000, "ChoiceCycle", "Смена выбора модуля";
        cost: f64 = 100.0, 0.001, 1000.0, "Cost", "Множитель цены модуля";
        offset: i32 = 20, 1, 10000, "Offset", "Сдвиг приоритета";
        price_min: f64 = 0.5, 0.0, 1.0, "PriceMin", "Разброс цены от";
        price_max: f64 = 1.2, 0.0, 10.0, "PriceMax", "Разброс цены до";
        add_min: i32 = 150, 0, 10000, "AddMin", "Доплата от";
        add_max: i32 = 200, 0, 10000, "AddMax", "Доплата до";
        price_from: f64 = 4.0, 0.0, 7.0, "PriceFrom", "Начало шкалы доплаты";
        price_to: f64 = 8.0, 8.0, 10.0, "PriceTo", "Конец шкалы доплаты";
        price_growth: f64 = 3.0, 0.0, 10.0, "PriceGrowth", "Рост доплаты";
        point_start: f64 = 2.0, 0.0, 4.0, "PointStart", "Начало шкалы очков";
        point_end: f64 = 7.0, 5.0, 10.0, "PointEnd", "Конец шкалы очков";
        points_low: f64 = 500.0, 0.0, 10000000.0, "PointsLow", "Очки при низкой технике";
        points_high: f64 = 1000.0, 0.0, 10000000.0, "PointsHigh", "Очки при высокой технике";
        points_base: i32 = 250, 0, 10000, "PointsBase", "Нижняя граница очков";
        stake_factor: f64 = 0.2, 0.0, 10.0, "StakeFactor", "Вклад ставки в очки";
        stake_scale: f64 = 1000.0, 0.0, 10000000.0, "StakeScale", "Масштаб ставки";
    }
}

parameters! {
    CatchUp {
        experience_decay: f64 = 1e-6, 0.0, 1.0, "ExperienceDecay", "Не действует: опыт прогресса прибавляется целиком; ключ оставлен для старых файлов";
        start_min: f64 = 5.0, 0.0, 100.0, "StartMin", "Стартовое число улучшений от";
        start_max: f64 = 50.0, 0.0, 100.0, "StartMax", "Стартовое число улучшений до";
        cycle: i32 = 53, 1, 10000, "Cycle", "Период развития в космосе";
        ranger_delay: f64 = 50.0, 0.0, 10000000.0, "RangerDelay", "Дней вдали от игрока для рейнджера";
        ship_delay: f64 = 60.0, 0.0, 10000000.0, "ShipDelay", "Дней вдали от игрока для остальных";
        top: usize = 3, 1, 100, "Top", "Делитель числа мест в лидерах";
        dom_activity: u8 = 4, 0, 100, "DomActivity", "Активность за доминатора";
        pirate_activity: u8 = 2, 0, 100, "PirateActivity", "Активность за пирата";
        wins: i32 = 2, 0, 100, "Wins", "Прибавка побед догоняющему";
        pirate_extra: f64 = 0.1, 0.0, 1.0, "PirateExtra", "Шанс дополнительной победы";
        trader_cycle: u32 = 59, 1, 10000, "TraderCycle", "Период опыта торговца";
        exp_base: i64 = 100, 1, 1000000, "ExpBase", "Базовый опыт";
        exp_span: u32 = 401, 1, 100000, "ExpSpan", "Разброс опыта";
        strong_tech: i32 = 6, 1, 8, "StrongTech", "Техника для сильного улучшения";
        player_power: f64 = 0.6, 0.0, 10.0, "PlayerPower", "Порог силы игрока";
        own_power: f64 = 0.5, 0.0, 10.0, "OwnPower", "Порог слабости корабля";
        big: f64 = 0.4, 0.0, 1.0, "Big", "Шанс сильного улучшения";
        module: f64 = 0.3, 0.0, 1.0, "Module", "Шанс установки модуля";
        second: f64 = 0.9, 0.0, 1.0, "Second", "Шанс следующего прохода";
        tech_low: f64 = 3.0, 0.0, 4.0, "TechLow", "Начало шкалы модулей";
        tech_high: f64 = 7.0, 5.0, 8.0, "TechHigh", "Конец шкалы модулей";
        priority: f64 = 70.0, 0.0, 100.0, "Priority", "Нижний приоритет модуля";
        attempts: usize = 51, 1, 100, "Attempts", "Число попыток выбора";
        candidates: usize = 3, 1, 6, "Candidates", "Число кандидатов";
        low_step: i32 = 5, 0, 5, "LowStep", "Шаг нижнего приоритета";
        width: i32 = 40, 0, 100, "Width", "Ширина выбора";
        high_step: i32 = 20, 0, 100, "HighStep", "Шаг верхнего приоритета";
        repeat: i32 = 65, 0, 100, "Repeat", "Порог повтора модуля";
        advanced: f64 = 0.05, 0.0, 1.0, "Advanced", "Шанс повышенной техники";
        min_level: i32 = 3, 1, 8, "MinLevel", "Опорный уровень оружия";
        spread: i32 = 2, 0, 7, "Spread", "Разброс уровня оружия";
        mass: f64 = 0.5, 0.0, 1.0, "Mass", "Доля средней массы";
        enhance: f64 = 0.5, 0.0, 1.0, "Enhance", "Шанс улучшить орудие";
        install: f64 = 0.5, 0.0, 1.0, "Install", "Шанс модуля у орудия";
    }
}

parameters! {
    Routes {
        margin: f64 = 800.0, 0.0, 10000000.0, "Margin", "Запас за последней орбитой";
        exit_angle: i32 = 4, 0, 100, "ExitAngle", "Разброс направления выхода";
        hyper_factor: f64 = 0.1, 0.0, 10.0, "HyperFactor", "Дней на единицу пути";
        hyper_min: i64 = 2, 2, 365, "HyperMin", "Минимум суток прыжка";
        approach: f64 = 150.0, 0.0, 10000000.0, "Approach", "Внешнее кольцо посадки";
        landing: f64 = 50.0, 0.0, 10000000.0, "Landing", "Внутреннее кольцо посадки";
        landing_angle: i32 = 20, 0, 100, "LandingAngle", "Разброс захода";
        landing_radius: f64 = 0.7, 0.0, 1.0, "LandingRadius", "Доля радиуса планеты";
        base_far: f64 = 400.0, 0.0, 10000000.0, "BaseFar", "Дальний подход к базе";
        base_near: f64 = 200.0, 0.0, 10000000.0, "BaseNear", "Точка подхода к базе";
        dock_shift: i32 = 5, 0, 100, "DockShift", "Сдвиг точки стыковки у стоящего ровно в ней";
        exit_tries: u32 = 5u32, 0, 100, "ExitTries", "Дополнительные попытки взлёта";
        takeoff: f64 = 400.0, 0.0, 10000000.0, "Takeoff", "Расстояние вылета";
        takeoff_angle: i32 = 5, 0, 100, "TakeoffAngle", "Разброс курса взлёта";
        separation: f64 = 20.0, 0.0, 100.0, "Separation", "Минимальная разница курсов";
        jump_distance: f64 = 400.0, 0.0, 10000000.0, "JumpDistance", "Удаление от края для прыжка";
        jump_angle: f64 = 5.0, 0.0, 100.0, "JumpAngle", "Угол выхода из системы";
        reverse: f64 = 125.0, 0.0, 180.0, "Reverse", "Разворот быстрого корабля";
        fast: f64 = 200.0, 0.0, 10000000.0, "Fast", "Скорость для быстрого разворота";
        full_reverse: f64 = 175.0, 0.0, 180.0, "FullReverse", "Обратное направление";
        extension: f64 = 250.0f64, 0.0, 10000000.0, "Extension", "Вылет за край системы";
        extend_div: f64 = 4.0, 0.001, 1000.0, "ExtendDiv", "Делитель скорости для вылета";
        hole_far: f64 = 200.0, 0.0, 10000000.0, "HoleFar", "Дальний подход к дыре";
        hole_angle: i32 = 20, 0, 100, "HoleAngle", "Разброс входа в дыру";
        hole_near: f64 = 100.0, 0.0, 10000000.0, "HoleNear", "Точка подхода к дыре";
        hole_circle: f64 = 30.0, 0.0, 10000000.0, "HoleCircle", "Радиус круга перед входом в дыру";
        entry_span: u32 = 10, 1, 180, "EntrySpan", "Разброс входа в систему";
        entry_offset: f64 = 5.0, 0.0, 100.0, "EntryOffset", "Смещение входа в систему";
        min_range: f64 = 100.0, 0.0, 10000000.0, "MinRange", "Предел дальности преследования снизу";
        gap: f64 = 15.0, 0.0, 10000000.0, "Gap", "Допустимый зазор корпусов";
        chase_roll: i32 = 6, 0, 100, "ChaseRoll", "Верхняя граница броска смены дистанции";
        pursuit: f64 = 0.85, 0.0, 10.0, "Pursuit", "Доля дальности при преследовании";
        rim: f64 = 0.7, 0.0, 1.0, "Rim", "Начало коррекции на краю карты";
        rim_width: f64 = 0.5, 0.001, 1000.0, "RimWidth", "Ширина зоны коррекции";
        rim_angle: f64 = 45.0, 0.0, 180.0, "RimAngle", "Поворот у края";
        yield_span: u32 = 11, 1, 100, "YieldSpan", "Разброс доли расхождения";
        yield_base: u32 = 95, 1, 150, "YieldBase", "Базовый процент расхождения";
        clearance: f64 = 5.0, 0.0, 100.0, "Clearance", "Зазор при расхождении";
        follow_cycle: u32 = 15, 1, 10000, "FollowCycle", "Период прыжка вслед";
        follow_hp: f64 = 0.3, 0.0, 1.0, "FollowHp", "Порог корпуса преследователя";
        target_hp: f64 = 0.1, 0.0, 1.0, "TargetHp", "Порог корпуса цели";
        pirate_cycle: u32 = 7, 1, 10000, "PirateCycle", "Период прыжка вслед у независимого пирата";
        pirate_hp: f64 = 0.9, 0.0, 1.0, "PirateHp", "Порог корпуса преследователя-пирата";
        pirate_chance: f64 = 1.0, 0.0, 1000.0, "PirateChance", "Порог Шанса пирата против ушедшей цели";
        minor_team: usize = 9, 1, 100, "MinorTeam", "Порог числа доминаторов для малых";
        team_div: usize = 2, 1, 100, "TeamDiv", "Делитель размера группы";
        skip_first: usize = 4, 1, 100, "SkipFirst", "Первые места группы";
        team: usize = 7, 1, 100, "Team", "Порог числа доминаторов";
        safe_days: u32 = 300, 0, 1000000, "SafeDays", "Срок защиты систем игрока";
        group_extra: f64 = 100.0, 0.0, 10000000.0, "GroupExtra", "Запас длины пути у группового ухода";
        group_reach: f64 = 800.0, 0.0, 10000000.0, "GroupReach", "Дальность группового ухода";
        group_angle: f64 = 90.0, 0.0, 180.0, "GroupAngle", "Угол разворота в групповом уходе";
        click_tail: f64 = 70.0, 0.0, 10000000.0, "ClickTail", "Короткий остаток пути по щелчку";
        click_back: f64 = 5.0, 0.0, 10000000.0, "ClickBack", "Отступ новой точки от начала суток";
    }
}

parameters! {
    Bargaining {
        pact_days: u32 = crate::ship_talk::PACT_DAYS, 1, 10000, "PactDays", "Срок договора";
        variant_days: u32 = 10, 1, 10000, "VariantDays", "Интервал смены варианта";
        greeting_period: i32 = 20, 1, 10000, "GreetingPeriod", "Обновление порядка приветствий";
        default_priority: i64 = 10, 0, 1000, "DefaultPriority", "Приоритет по умолчанию";
        weight_period: u32 = 20, 1, 10000, "WeightPeriod", "Период взвешивания приветствий";
        final_priority: i64 = 50, 1, 1000000, "FinalPriority", "Приоритет досрочного выбора";
        old_hull_div: u32 = 6, 1, 10000, "OldHullDiv", "Шаг отбора старого корпуса";
        old_hull_day: u32 = 666, 0, 1000000, "OldHullDay", "Предел даты рождения старого корпуса";
        old_hull_relation: i32 = 60, 0, 100, "OldHullRelation", "Отношение для старого корпуса";
        bargain: u32 = 2, 2, 10, "Bargain", "Множитель торга";
        truce_min: u32 = 100, 0, 1000000, "TruceMin", "Нижний порог перемирия";
        charm: f64 = 0.2, 0.0, 10.0, "Charm", "Вклад обаяния";
        partner_check: i32 = 30, 0, 100, "PartnerCheck", "Порог проверки напарника";
        hostility: i32 = 10, 0, 100, "Hostility", "Порог вражды";
        truce_gain: i32 = 10, 0, 100, "TruceGain", "Прибавка за мир с рейнджером";
        truce_return: i32 = 30, 0, 100, "TruceReturn", "Ответная прибавка за мир";
        weak_hull: f64 = 40.0, 0.0, 100.0, "WeakHull", "Порог слабого корпуса";
        weak_ranger: f64 = 0.25, 0.0, 10.0, "WeakRanger", "Шанс слабого рейнджера";
        weak_ship: f64 = 0.2, 0.0, 10.0, "WeakShip", "Шанс слабого транспорта или пирата";
        conflict: f64 = 2.0, 0.0, 10.0, "Conflict", "Надбавка за враждебность стороны";
        wealth_div: f64 = 15.0, 0.001, 1000.0, "WealthDiv", "Делитель капитала";
        pirate_planet: i32 = 10, 0, 100, "PiratePlanet", "Прибавка отношения планеты";
        offense: i32 = 15, 0, 100, "Offense", "Штраф за оскорбление";
        home_fine: i32 = 5, 0, 100, "HomeFine", "Штраф на родине рейнджера или военного";
        merchant_fine: i32 = 2, 0, 100, "MerchantFine", "Штраф на родине торговца";
        pirate_fine: i32 = 1, 0, 100, "PirateFine", "Штраф на родине пирата";
        ranger_activity: u8 = 2, 0, 100, "RangerActivity", "Активность за оскорбление рейнджера";
        merchant_activity: u8 = 2, 0, 100, "MerchantActivity", "Активность за оскорбление транспорта";
        pirate_activity: u8 = 1, 0, 100, "PirateActivity", "Активность за оскорбление пирата";
        military_activity: u8 = 4, 0, 100, "MilitaryActivity", "Активность за оскорбление военного";
        pay_div: f64 = 2.0, 0.001, 1000.0, "PayDiv", "Делитель начальной платы";
        pay_min: u32 = 10, 0, 1000000, "PayMin", "Нижний порог торга о плате";
        pay_max: f64 = 3.0, 0.0, 10.0, "PayMax", "Множитель предела платы";
        pay_step: f64 = 2.0, 0.001, 1000.0, "PayStep", "Множитель проверки суммы";
        partner_min: i32 = 30, 0, 100, "PartnerMin", "Порог предложения напарничества";
    }
}

parameters! {
    Strength {
        even: f64 = 50.0, 0.0, 100.0, "Even", "Шанс при равенстве сил";
        victory: f64 = 4.0, 1.01, 100.0, "Victory", "Превосходство для предельного шанса";
        kidnap: f64 = 0.5, 0.0, 10.0, "Kidnap", "Поправка для похищенного";
        license: f64 = 1.2, 0.0, 10.0, "License", "Влияние лицензии на транспорт";
        transport_hp: f64 = 0.5, 0.0, 10.0, "TransportHp", "Множитель целостности транспорта";
        transport_base: f64 = 0.2, 0.0, 10.0, "TransportBase", "Поправка целостности транспорта";
        pirate_hp: f64 = 0.6, 0.0, 10.0, "PirateHp", "Порог прочности пирата";
        military_hp: f64 = 0.5, 0.0, 10.0, "MilitaryHp", "Порог прочности военного для выкупа";
        pressure_div: f64 = 2.0, 0.001, 1000.0, "PressureDiv", "Делитель при давлении";
        ranger_license: f64 = 1.15, 0.0, 10.0, "RangerLicense", "Лицензия против рейнджера";
        ranger_hp: f64 = 80.0, 0.0, 100.0, "RangerHp", "Порог прочности рейнджера";
        aggression: f64 = 0.005, 0.0, 1.0, "Aggression", "Вклад агрессии";
        ranger_chance: f64 = 0.2, 0.0, 10.0, "RangerChance", "Порог шанса рейнджера";
        armor_base: f64 = 5.0, 0.001, 1000.0, "ArmorBase", "Добавка к броне";
        guns: i32 = 7, 1, 10000, "Guns", "Базовое число орудий";
        leader: f64 = 1.5, 0.0, 10.0, "Leader", "Сила старшего доминатора";
        small: f64 = 0.33, 0.0, 10.0, "Small", "Сила малого доминатора";
        bertor: f64 = 400.0, 0.0, 10000000.0, "Bertor", "Добавка бертора";
        klig_defense: f64 = 3.0, 0.0, 100.0, "KligDefense", "Множитель защиты Клига";
        droid_hp: f64 = 50.0, 0.0, 100.0, "DroidHp", "Порог учёта дроида";
        droid_base: f64 = 5.0, 0.001, 1000.0, "DroidBase", "База силы ремонта";
    }
}

parameters! {
    Forces {
        hyper: f64 = 0.25, 0.0, 1.0, "Hyper", "Снижение веса в гипере";
        jump: f64 = 0.5, 0.0, 1.0, "Jump", "Снижение веса при прыжке";
        low_hp: f64 = 0.25, 0.0, 1.0, "LowHp", "Порог повреждения";
        damage: f64 = 0.5, 0.0, 1.0, "Damage", "Потеря веса при повреждении";
        strength_min: f64 = 0.1, 0.0, 1.0, "StrengthMin", "Минимум относительной силы";
        strength_max: f64 = 10.0, 1.0, 100.0, "StrengthMax", "Максимум относительной силы";
        wins: f64 = 0.04, 0.0, 10.0, "Wins", "Вклад побед";
        dom_side: f64 = 2.5, 0.0, 10.0, "DomSide", "Вес доминаторов в дисбалансе";
        neutral: i32 = 50, 0, 100, "Neutral", "Отношение без записи";
        floor: i32 = 50, 0, 100, "Floor", "Минимум отношения";
        guns: f64 = 7.0, 0.001, 1000.0, "Guns", "Добавка к числу орудий";
        average: f64 = 0.1, 0.0, 10.0, "Average", "Доля средней силы";
        docked: f64 = 0.75, 0.0, 1.0, "Docked", "Вес пристыкованного корабля";
        friend: f64 = 0.5, 0.0, 1.0, "Friend", "Вес союзника";
        distance: f64 = 100.0, 0.001, 1000.0, "Distance", "Минимальное расстояние";
    }
}

parameters! {
    ExtortionRates {
        ranger_cycle: i32 = 4, 1, 10000, "RangerCycle", "Период проверки требования рейнджера";
        cycle: i32 = 5, 1, 10000, "Cycle", "Период проверки требования";
        close_days: f64 = 1.0, 0.0, 10.0, "CloseDays", "Суток до близкой посадки";
        close_hp: f64 = 50.0, 0.0, 100.0, "CloseHp", "Порог прочности при близкой посадке";
        far_days: f64 = 2.0, 0.0, 10.0, "FarDays", "Суток до дальней посадки";
        far_hp: f64 = 90.0, 0.0, 100.0, "FarHp", "Порог прочности при дальней посадке";
        close: f64 = 2.0, 0.0, 10.0, "Close", "Ближняя дистанция в сутках";
        far: f64 = 6.0, 0.0, 10.0, "Far", "Дальняя дистанция в сутках";
        landing: f64 = 3.0, 0.0, 10.0, "Landing", "Долгая посадка в сутках";
        jump: f64 = 6.0, 0.0, 100.0, "Jump", "Долгий путь цели при прыжке вымогателя в сутках";
        drop_tries: usize = 17, 1, 100, "DropTries", "Попытки выбора места сброса";
        drop_min: i32 = 100, 0, 10000, "DropMin", "Минимум дистанции сброса";
        drop_max: i32 = 200, 0, 10000, "DropMax", "Максимум дистанции сброса";
        clearance_squared: f64 = 100.0, 0.0, 10000000.0, "ClearanceSquared", "Квадрат зазора предметов";
        goods_free: i32 = 20, 0, 10000, "GoodsFree", "Свободное место для товара";
        goods_roll: f64 = 0.4, 0.0, 1.0, "GoodsRoll", "Нижний порог требования товара";
        pirate_offense: f64 = 0.05, 0.0, 1.0, "PirateOffense", "Шанс потери отношения у пирата";
        wealth_div: f64 = 30.0, 0.001, 1000.0, "WealthDiv", "Делитель капитала для суммы";
        ransom_funds: u32 = 100, 0, 1000000, "RansomFunds", "Минимум денег для выкупа";
        ransom_cycle: u32 = 3, 1, 10000, "RansomCycle", "Период попытки выкупа";
        ransom_roll: f64 = 0.2, 0.0, 1.0, "RansomRoll", "Порог попытки выкупа";
        ransom_hp: f64 = 20.0, 0.0, 100.0, "RansomHp", "Порог прочности для выкупа";
        ransom_div: f64 = 2.0, 0.001, 1000.0, "RansomDiv", "Делитель верхней суммы";
        ransom_min: f64 = 100.0, 0.0, 10000000.0, "RansomMin", "Минимальный выкуп";
        ranger_license: f64 = 1.15, 0.0, 10.0, "RangerLicense", "Влияние лицензии на рейнджера";
        trader_license: f64 = 0.8, 0.0, 10.0, "TraderLicense", "Влияние лицензии на транспорт";
        shown: f64 = 0.8, 0.0, 1.0, "Shown", "Порог показа отказа игроку";
        ranger_points: u32 = 2, 0, 10000, "RangerPoints", "Пиратские очки за вымогательство у рейнджера";
        trader_points: u32 = 1, 0, 10000, "TraderPoints", "Пиратские очки за вымогательство у транспорта";
        goods_passes: usize = 3, 1, 100, "GoodsPasses", "Число проходов по товарам";
        goods_div_min: f64 = 2.0, 1.0, 100.0, "GoodsDivMin", "Минимальный делитель количества";
        goods_div_max: f64 = 8.0, 1.0, 100.0, "GoodsDivMax", "Максимальный делитель количества";
    }
}

parameters! {
    Workshop {
        nodes: f64 = 0.0025,0.0,1.0,"Nodes","Доля цены ремонта в узлах";
        wear_div: i64 = 7, 1, 1000000, "WearDiv", "Делитель износа оборудования";
        fixed_div: i64 = 20, 1, 1000000, "FixedDiv", "Делитель постоянной части оборудования";
        broken: f64 = 1.3, 0.0, 10.0, "Broken", "Наценка за поломку";
        artifact_wear: i64 = 5, 1, 1000000, "ArtifactWear", "Делитель износа артефакта";
        artifact_fixed: i64 = 10, 1, 1000000, "ArtifactFixed", "Делитель постоянной части артефакта";
        artifact_mult: i64 = 2, 1, 10, "ArtifactMult", "Итоговый множитель артефакта";
        hull_div: i64 = 40, 1, 1000000, "HullDiv", "Делитель цены корпуса";
        cargo: f64 = 0.1, 0.0, 1.0, "Cargo", "Доля места у транспортов подвидов 1 и 2";
        first_extra: i64 = 30, 1, 1000000, "FirstExtra", "Запас места транспорта подвида 1";
        second_extra: i64 = 10, 1, 1000000, "SecondExtra", "Запас места транспорта подвида 2";
        other_cargo: f64 = 0.3, 0.0, 1.0, "OtherCargo", "Доля места других транспортов";
    }
}

parameters! {
    Purchase {
        drone_eff: f64 = 10.0, 0.001, 1000.0, "DroneEff", "Начальная оценка дрона";
        drone_money: f64 = 0.1, 0.0, 0.99, "DroneMoney", "Доля денег дрона";
        drone_space: f64 = 0.5, 0.0, 0.99, "DroneSpace", "Доля свободного места дрона";
        first_upgrade: f64 = 0.5, 0.0, 1.0, "FirstUpgrade", "Шанс первого вида улучшения";
        cost_floor: f64 = 10.0, 0.0, 10000000.0, "CostFloor", "Минимум цены предмета с модулем";
        bank_factor: f64 = 1.2, 0.0, 10.0, "BankFactor", "Наценка бизнес-центра";
        worse: f64 = 0.1, 0.0, 1.0, "Worse", "Штраф за менее эффективную замену";
        damage_weight: i64 = 3, 1, 10, "DamageWeight", "Вес крайнего урона";
        mass: f64 = 0.25, 0.0, 1.0, "Mass", "Предельная доля массы при переодевании";
        jump_bonus: f64 = 1.2, 0.0, 10.0, "JumpBonus", "Множитель дальности с артефактом";
        jump_floor: f64 = 40.0, 0.0, 10000000.0, "JumpFloor", "Нужная дальность прыжка";
        node_reward: i64 = 2, 1, 100, "NodeReward", "Опыт за узлы у флагмана";
        memory: f64 = 4.0, 0.0, 10.0, "Memory", "Вес прошлой оценки";
        smoothing: f64 = 0.2, 0.0, 1.0, "Smoothing", "Коэффициент сглаживания";
        ranger_factor: f64 = 1.2, 0.0, 10.0, "RangerFactor", "Запас оценки рейнджера";
        retain: f64 = 0.99, 0.0, 1.0, "Retain", "Сохранение чувствительности к цене";
        sense_step: f64 = 0.01, 0.0, 1.0, "SenseStep", "Прибавка при нехватке средств";
        attempts: usize = 16, 1, 100, "Attempts", "Предел покупок за посещение";
        aid: i64 = 1000i64, 100, 100000, "Aid", "Помощь на необходимый комплект";
        aid_limit: i64 = 1000000, 100, 10000000, "AidLimit", "Предел помощи";
        aid_growth: f64 = 1.3, 1.05, 10.0, "AidGrowth", "Рост суммы помощи";
        capital_share: f64 = 0.01, 0.0, 1.0, "CapitalShare", "Доля капитала для дохода транспорта";
        income_edge: i64 = 250, 1, 1000000, "IncomeEdge", "Порог дохода транспорта";
        excess: f64 = 0.3, 0.0, 1.0, "Excess", "Доля превышения порога дохода";
    }
}

parameters! {
    Diplomacy {
        pirate_cap: i32 = 50, 0, 100, "PirateCap", "Верх отношения пирата к чужим";
        merchant_min: i32 = 20, 0, 100, "MerchantMin", "Минимум отношения к транспорту";
        merchant_penalty: i32 = 20, 0, 100, "MerchantPenalty", "Вычет за транспорт";
        neutral: i32 = 50, 0, 100, "Neutral", "Нейтральное отношение";
        military_min: i32 = 10, 0, 100, "MilitaryMin", "Минимум отношения к военному";
        military_penalty: i32 = 30, 0, 100, "MilitaryPenalty", "Вычет за военного";
        military_base: i32 = 30, 0, 100, "MilitaryBase", "Отношение пирата к военной станции";
        pirate_min: i32 = 60, 0, 100, "PirateMin", "Минимум к другому пирату";
        trader_friend: i32 = 90, 0, 100, "TraderFriend", "Отношение торгового рейнджера к транспорту";
        ranger_div: i32 = 2, 1, 10000, "RangerDiv", "Делитель для другого предпочтения";
        pirate_hate: i32 = 10, 0, 100, "PirateHate", "Отношение при перевесе клана";
        builder_trade: i32 = 40, 0, 100, "BuilderTrade", "Отношение торгового рейнджера к строителю";
        builder_pirate: i32 = 45, 0, 100, "BuilderPirate", "Отношение пиратского рейнджера к строителю";
        to_pirate: f64 = 0.5, 0.0, 10.0, "ToPirate", "Военный к пирату";
        pirate_low: f64 = 10.0, 0.0, 100.0, "PirateLow", "Военный к пирату от";
        pirate_high: f64 = 20.0, 0.0, 100.0, "PirateHigh", "Военный к пирату до";
        trader_friend_factor: f64 = 0.7, 0.0, 10.0, "TraderFriendFactor", "Отношение транспортов";
        trader_pirate: i32 = 20, 0, 100, "TraderPirate", "Транспорт к пирату";
        trader_builder: i32 = 40, 0, 100, "TraderBuilder", "Транспорт к строителю";
        other_series: i32 = 40, 0, 100, "OtherSeries", "Между сериями доминаторов";
        pirate_share: f64 = 2.0, 0.001, 1000.0, "PirateShare", "Вес доли пиратов";
        coalition_share: f64 = 3.0, 0.001, 1000.0, "CoalitionShare", "Вес доли коалиции";
        hate_from: f64 = 7.0, 0.0, 100.0, "HateFrom", "Минимальная доля пиратов";
        clan_spread: i32 = 20, 0, 100, "ClanSpread", "Разброс отношения клана к своим пиратам";
    }
}

parameters! {
    Campaign {
        first_step: i32 = 6, 0, 10000, "FirstStep", "Начало шкалы сложности";
        step: i32 = 8, 1, 10000, "Step", "Ширина ступени сложности";
        line_period: i32 = 10, 1, 10000, "LinePeriod", "Период смены реплики";
        pause_min: f64 = 130.0, 0.0, 10000000.0, "PauseMin", "Пауза между заданиями от";
        pause_max: f64 = 360.0, 0.0, 10000000.0, "PauseMax", "Пауза между заданиями до";
        liberated: i32 = 40, 0, 10000, "Liberated", "Дней после освобождения";
        seen_min: i32 = 30, 0, 10000, "SeenMin", "Дней после посещения от";
        seen_max: i32 = 120, 0, 10000, "SeenMax", "Дней после посещения до";
        wealth: f64 = 0.03, 0.0, 1.0, "Wealth", "Доля капитала для суммы";
        average_max: f64 = 7.0, 0.0, 10.0, "AverageMax", "Предел в средних суммах";
        huge_max: f64 = 1.5, 0.0, 10.0, "HugeMax", "Предел в крупных суммах";
        loss_solo: f64 = 0.5, 0.0, 10.0, "LossSolo", "Поражение без поддержки";
        loss_help: f64 = 0.2, 0.0, 10.0, "LossHelp", "Поражение с поддержкой";
        loss_full: f64 = 0.1, 0.0, 10.0, "LossFull", "Поражение при максимальной поддержке";
        loss_relation: u8 = 40, 0, 100, "LossRelation", "Штраф отношения за поражение";
        bonus_period: i32 = 33, 1, 10000, "BonusPeriod", "Период бонуса эффекта";
        bonus_min: f64 = 1.3, 0.0, 10.0, "BonusMin", "Множитель бонуса от";
        bonus_max: f64 = 2.3, 0.0, 10.0, "BonusMax", "Множитель бонуса до";
        money_charm: f64 = 0.1, 0.0, 10.0, "MoneyCharm", "Вклад обаяния в сумму";
        win_solo: f64 = 4.0, 0.0, 10.0, "WinSolo", "Выплата без поддержки";
        win_help: f64 = 1.6, 0.0, 10.0, "WinHelp", "Выплата с поддержкой";
        win_full: f64 = 0.8, 0.0, 10.0, "WinFull", "Выплата при максимальной поддержке";
        exp_period: i32 = 100, 1, 10000, "ExpPeriod", "Период разброса опыта";
        exp_min: f64 = 0.7, 0.0, 10.0, "ExpMin", "Множитель опыта от";
        exp_max: f64 = 1.5, 0.0, 10.0, "ExpMax", "Множитель опыта до";
        tech_low: f64 = 2.0, 0.0, 5.0, "TechLow", "Нижняя техника";
        tech_high: f64 = 7.0, 6.0, 8.0, "TechHigh", "Верхняя техника";
        tech_bonus: f64 = 2.0, 0.0, 10.0, "TechBonus", "Рост опыта от техники";
        exp_solo: i64 = 2, 1, 10, "ExpSolo", "Опыт без поддержки";
        exp_help: f64 = 0.9, 0.0, 10.0, "ExpHelp", "Опыт с поддержкой";
        exp_full: f64 = 0.6, 0.0, 10.0, "ExpFull", "Опыт при максимальной поддержке";
        win_relation: i32 = 70, 0, 100, "WinRelation", "Отношение за победу";
        relation_charm: f64 = 0.2, 0.0, 10.0, "RelationCharm", "Вклад обаяния в отношение";
    }
}

parameters! {
    Arena {
        wins_low: f64 = 5.0, 0.0, 30.0, "WinsLow", "Нижний порог побед для боя Келлера";
        wins_high: f64 = 70.0, 31.0, 1000.0, "WinsHigh", "Верхний порог побед для боя Келлера";
        early: f64 = 0.1, 0.0, 1.0, "Early", "Начальный коэффициент боя Келлера";
        easy: f64 = 0.9, 0.0, 10.0, "Easy", "Множитель нулевой сложности";
        normal: f64 = 1.0, 0.0, 10.0, "Normal", "Множитель первой сложности";
        hard: f64 = 1.7, 0.0, 10.0, "Hard", "Множитель второй сложности";
        extreme: f64 = 2.3, 0.0, 10.0, "Extreme", "Множитель третьей сложности";
        hyper_rank: i32 = 2, 0, 10000, "HyperRank", "Очки за врага в гипере";
        take_near: i32 = 80, 0, 10000, "TakeNear", "Радиус подбора с Alt";
        take_reach: i32 = 200, 0, 10000, "TakeReach", "Радиус подбора мышью";
        loot_threshold: i32 = 20, 0, 10000, "LootThreshold", "Граница выдачи трофея";
        loot_penalty: f64 = 30.0, 0.0, 100.0, "LootPenalty", "Слагаемое порога трофея";
        one_foe: f64 = 50.0, 0.0, 100.0, "OneFoe", "Порог при одном враге";
        several_foes: f64 = 60.0, 0.0, 100.0, "SeveralFoes", "Порог при нескольких врагах";
        living: f64 = 5.0, 0.001, 1000.0, "Living", "Число противников для минимальной ценности";
        initial_value: f64 = 1.56, 0.0, 10.0, "InitialValue", "Базовая ценность";
        final_value: f64 = 0.26, 0.0, 10.0, "FinalValue", "Остаточная ценность";
        clear: f64 = 3.0, 0.0, 10.0, "Clear", "Множитель полной победы";
        hyper_low: f64 = 50.0, 0.0, 1000.0, "HyperLow", "Нижняя граница опасности и подхода в гипере";
        hyper_high: f64 = 250.0, 0.0, 1000.0, "HyperHigh", "Верхняя граница опасности и подхода в гипере";
        hyper_min: f64 = 0.3, 0.0, 10.0, "HyperMin", "Наименьший множитель награды гипера";
        hyper_max: f64 = 2.0, 0.0, 10.0, "HyperMax", "Наибольший множитель награды гипера";
        other: f64 = 1.2, 0.0, 10.0, "Other", "Множитель частичной победы";
        start_tech: f64 = 3.0, 0.0, 4.0, "StartTech", "Начало роста техники";
        end_tech: f64 = 8.0, 5.0, 8.0, "EndTech", "Конец роста техники";
        light_min: f64 = 0.7, 0.1, 3.0, "LightMin", "Нижний вес при слабой технике";
        heavy_min: f64 = 0.5, 0.1, 3.0, "HeavyMin", "Нижний вес при высокой технике";
        light_max: f64 = 1.5, 0.1, 3.0, "LightMax", "Верхний вес при слабой технике";
        heavy_max: f64 = 0.7, 0.1, 3.0, "HeavyMax", "Верхний вес при высокой технике";
        level_min: f64 = 0.75, 0.0, 1.0, "LevelMin", "Доля нижнего уровня";
        level_max: f64 = 0.5, 0.0, 1.0, "LevelMax", "Доля верхнего уровня";
        attempts: u32 = 10000, 1, 100000, "Attempts", "Предел попыток подбора";
        roll: i32 = 110, 1, 10000, "Roll", "Граница броска типа";
        weapon: i32 = 70, 0, 10000, "Weapon", "Порог оружия";
        hook: i32 = 17, 0, 10000, "Hook", "Порог проверки грузоподъёмности";
        cost_scale: f64 = 500.0, 0.001, 1000.0, "CostScale", "Рост цены с попытками";
        cost_min: f64 = 0.01, 0.0, 1.0, "CostMin", "Начальная доля капитала";
        cost_max: f64 = 0.03, 0.0, 1.0, "CostMax", "Конечная доля капитала";
        floor: f64 = 800.0, 0.0, 10000000.0, "Floor", "Минимальный предел цены";
        cheap: f64 = 0.008, 0.0, 1.0, "Cheap", "Доля капитала для отсечения дешёвых";
        cheap_until: u32 = 500, 0, 1000000, "CheapUntil", "Попыток до снятия нижней границы";
        loot_tries: usize = 5, 1, 100, "LootTries", "Число выборов трофея";
        loot_weak: i32 = 5, 0, 10000, "LootWeak", "Порог замены слабого трофея";
    }
}

parameters! {
    Opponent {
        docked: i32 = 3, 0, 10000, "Docked", "Дней стоянки до забывания цели";
        limit: f64 = 100000.0, 0.0, 10000000.0, "Limit", "Предел оценки цели клана";
        hostile: i32 = 10, 0, 100, "Hostile", "Порог вражды";
        noise_min: f64 = 0.3, 0.001, 1000.0, "NoiseMin", "Нижний разброс приоритета";
        noise_max: f64 = 3.0, 0.001, 1000.0, "NoiseMax", "Верхний разброс приоритета";
        ratio: f64 = 0.5, 0.0, 0.99, "Ratio", "Нижнее отношение сил";
        high_aggro: f64 = 100.0, 0.0, 10000000.0, "HighAggro", "Высокая агрессия";
        low_aggro: f64 = 200.0, 0.0, 10000000.0, "LowAggro", "Снижение агрессии";
        clan_low: f64 = 30.0, 0.0, 100.0, "ClanLow", "Нижняя доля клана";
        clan_high: f64 = 60.0, 0.0, 100.0, "ClanHigh", "Верхняя доля клана";
        pressure: f64 = 0.1, 0.0, 10.0, "Pressure", "Вес давления";
        excellent: i32 = 80, 0, 100, "Excellent", "Отличное отношение для проверки";
        good: i32 = 60, 0, 100, "Good", "Хорошее отношение для проверки";
        normal: i32 = 30, 0, 100, "Normal", "Нормальное отношение для проверки";
        poor: i32 = 10, 0, 100, "Poor", "Плохое отношение для проверки";
        good_add: i32 = 33, 0, 100, "GoodAdd", "Добавка хорошего отношения";
        normal_add: i32 = 66, 0, 100, "NormalAdd", "Добавка нормального отношения";
        poor_add: i32 = 100, 0, 100, "PoorAdd", "Добавка плохого отношения";
        same_race: i32 = 50, 0, 100, "SameRace", "Порог пропуска своей расы";
        senior: i32 = 70, 0, 100, "Senior", "Порог выбора врага старше пиратским званием";
        baron: i32 = 50, 0, 100, "Baron", "Порог выбора врага с пиратским званием 7";
        pressure_step: f64 = 0.001, 0.0, 1.0, "PressureStep", "Рост давления";
        sturdy: f64 = 70.0, 0.0, 100.0, "Sturdy", "Порог целого корпуса";
        guard: f64 = 5.0, 0.0, 10.0, "Guard", "Поправка к охраняемой цели";
        priority: f64 = 0.5, 0.0, 10.0, "Priority", "Порог шанса приоритета";
        relation_roll: i32 = 30, 0, 100, "RelationRoll", "Разброс отношения";
        friend: i32 = 60, 0, 100, "Friend", "Порог друга";
        grace: f64 = 100.0, 0.0, 10000000.0, "Grace", "Добавка к защите игрока";
        grace_base: f64 = 300.0, 0.0, 10000000.0, "GraceBase", "Базовая длительность защиты";
        player: f64 = 40.0, 0.0, 100.0, "Player", "Порог броска на игрока";
        chance: f64 = 0.3, 0.0, 10.0, "Chance", "Порог низкого шанса";
        power: f64 = 0.7, 0.0, 10.0, "Power", "Порог относительной силы";
        pirate_career: f64 = 3.5, 0.0, 10.0, "PirateCareer", "Порог пирата по карьере";
        other_career: f64 = 1.5, 0.0, 10.0, "OtherCareer", "Порог остальных карьер";
        pirate: f64 = 3.5, 0.0, 10.0, "Pirate", "Порог против пирата";
        jump: f64 = 2.0, 0.0, 10.0, "Jump", "Дальность до уходящего в прыжок";
        hull_factor: f64 = 0.1, 0.0, 10.0, "HullFactor", "Доля массы корпуса";
        hull_base: i32 = 40, 0, 10000, "HullBase", "Добавка к оценке корпуса";
        skip: f64 = 0.5, 0.0, 1.0, "Skip", "Шанс пропуска менее выгодной цели";
        ranger_power: f64 = 0.8, 0.0, 10.0, "RangerPower", "Порог силы рейнджера";
        aggressive: f64 = 2.0, 0.0, 10.0, "Aggressive", "Порог суммы шанса и агрессии";
        risk: f64 = 0.2, 0.0, 1.0, "Risk", "Риск нападения на друга";
        rival: f64 = 0.9, 0.0, 10.0, "Rival", "Порог против рейнджера";
        distance: f64 = 0.1, 0.001, 1000.0, "Distance", "Поправка к времени подлёта";
    }
}

parameters! {
    Delivery {
        mini: f64 = 0.01, 0.0, 1.0, "Mini", "Доля капитала для минимальной цены";
        mini_cap: f64 = 250.0, 0.0, 10000000.0, "MiniCap", "Порог минимальной цены";
        small_div: f64 = 65.0, 0.001, 1000.0, "SmallDiv", "Делитель капитала для малой цены";
        small_cap: f64 = 1000.0, 0.0, 10000000.0, "SmallCap", "Порог малой цены";
        average: f64 = 0.025, 0.0, 1.0, "Average", "Доля для средней цены";
        average_cap: f64 = 5000.0, 0.0, 10000000.0, "AverageCap", "Порог средней цены";
        big: f64 = 0.04, 0.0, 1.0, "Big", "Доля для большой цены";
        big_cap: f64 = 10000.0, 0.0, 10000000.0, "BigCap", "Порог большой цены";
        huge_div: f64 = 15.0, 0.001, 1000.0, "HugeDiv", "Делитель для огромной цены";
        huge_cap: f64 = 25000.0, 0.0, 10000000.0, "HugeCap", "Порог огромной цены";
        over: f64 = 0.3, 0.0, 1.0, "Over", "Доля сверх порога";
        pick_period: i32 = 10, 1, 10000, "PickPeriod", "Интервал выбора реплики";
        offer_relation: i32 = 60, 0, 100, "OfferRelation", "Требуемое отношение для задания";
        chance_period: i32 = 10, 1, 10000, "ChancePeriod", "Интервал обновления доли";
        chance: f32 = 0.2f32, 0.0, 1.0, "Chance", "Доля предложений доставки";
        attempts: i32 = 21, 1, 10000, "Attempts", "Попытки выбора планеты";
        near_div: i32 = 6, 1, 10000, "NearDiv", "Делитель ближней границы";
        far_div: i32 = 3, 1, 10000, "FarDiv", "Делитель дальней границы";
        delivery_period: i32 = 10, 1, 10000, "DeliveryPeriod", "Период смены цели доставки";
        destination: i32 = 10, 0, 100, "Destination", "Минимальное отношение в месте доставки";
        letter_period: i32 = 10, 1, 10000, "LetterPeriod", "Период смены письма";
        reward_period: i32 = 10, 1, 10000, "RewardPeriod", "Период изменения награды";
        early_tech: f64 = 2.0, 0.0, 5.0, "EarlyTech", "Нижняя техника для очков";
        late_tech: f64 = 7.0, 6.0, 8.0, "LateTech", "Верхняя техника для очков";
        tech_low: f64 = 4.0, 0.0, 5.0, "TechLow", "Начальная техника для посылки";
        tech_high: f64 = 8.0, 6.0, 8.0, "TechHigh", "Конечная техника для посылки";
        size_min: f64 = 0.5, 0.0, 10.0, "SizeMin", "Множитель размера в начале";
        size_max: f64 = 3.0, 0.0, 10.0, "SizeMax", "Множитель размера в конце";
        cost_min: f64 = 0.5, 0.0, 10.0, "CostMin", "Нижний разброс цены";
        cost_max: f64 = 1.2, 0.0, 10.0, "CostMax", "Верхний разброс цены";
        add_min: i32 = 150, 0, 10000, "AddMin", "Надбавка от";
        add_max: i32 = 200, 0, 10000, "AddMax", "Надбавка до";
        growth: f64 = 3.0, 0.0, 10.0, "Growth", "Рост надбавки";
        light: f64 = 10.0, 1.0, 50.0, "Light", "Лёгкая посылка";
        heavy: f64 = 100.0, 51.0, 1000.0, "Heavy", "Тяжёлая посылка";
        weight: f64 = 6.0, 0.0, 10.0, "Weight", "Весовой коэффициент цены";
        extra_text: i32 = 7, 1, 8, "ExtraText", "Верхний порог дополнительной подсказки";
        points: i32 = 300, 0, 10000, "Points", "Базовые очки при сдаче";
        news_cycle: u32 = 10, 1, 10000, "NewsCycle", "Интервал смены новости";
        failure_from: u8 = 30, 0, 100, "FailureFrom", "Минимум отношения для штрафа";
        failure_bad: u8 = 20, 0, 100, "FailureBad", "Плохое отношение за провал";
        failure_neutral: u8 = 45, 0, 100, "FailureNeutral", "Нейтральное отношение за провал";
        failure_good: u8 = 70, 0, 100, "FailureGood", "Хорошее отношение за провал";
    }
}

parameters! {
    BirthScale {
        chance_div: f64 = 2.0, 0.001, 1000.0, "ChanceDiv", "Делитель шанса доминатора";
        decay_scale: f64 = 8.0, 0.001, 1000.0, "DecayScale", "Шаг сложности для задержки";
        delay_div: f64 = 2.0, 0.001, 1000.0, "DelayDiv", "Делитель задержки";
        plateau: f64 = 33.0, 1.0, 99.0, "Plateau", "Конец роста лимита";
        decline: f64 = 34.0, 1.0, 99.0, "Decline", "Начало снижения лимита";
        chance_one: i32 = 70, 0, 100, "ChanceOne", "Шанс на первой ступени";
        chance_two: i32 = 85, 0, 100, "ChanceTwo", "Шанс на второй ступени";
        chance_three: i32 = 100, 0, 100, "ChanceThree", "Шанс на третьей ступени";
        delay_one: i32 = 3, 0, 100, "DelayOne", "Задержка на первой ступени";
        delay_two: i32 = 2, 0, 100, "DelayTwo", "Задержка на второй ступени";
        delay_three: i32 = 1, 0, 100, "DelayThree", "Задержка на третьей ступени";
        fixed_limit: i32 = 15, 1, 10000, "FixedLimit", "Лимит на особых ступенях";
        gun_min: f64 = 2.0, 0.0, 3.0, "GunMin", "Нижняя граница числа слотов оружия для цены";
        gun_max: f64 = 5.0, 4.0, 8.0, "GunMax", "Верхняя граница числа слотов оружия для цены";
        artifact_slots: f64 = 4.0, 0.001, 1000.0, "ArtifactSlots", "Верхняя граница числа артефактов для цены";
        rank_div: u32 = 2, 1, 100, "RankDiv", "Делитель порога очков";
        clan_roll: i32 = 9, 7, 100, "ClanRoll", "Максимум броска подвида пирата";
        boost_calls: usize = 3, 0, 50, "BoostCalls", "Покупки пирата после усиления";
        radius: f64 = 32.0, 0.001, 1000.0, "Radius", "Исходный радиус корабля";
        unseen: u16 = 100, 0, 10000, "Unseen", "Начальное число суток без игрока";
        series: i32 = 100, 1, 100, "Series", "Предел выбора серии";
        rank_ceiling: f64 = 3.0, 1.0, 8.0, "RankCeiling", "Предел звания для опыта";
        experience_tech: f64 = 3.0, 0.0, 7.0, "ExperienceTech", "Начальная техника для опыта";
        trader_calls: usize = 2, 0, 50, "TraderCalls", "Покупки транспорта";
        pirate_calls: usize = 3, 0, 50, "PirateCalls", "Покупки обычного пирата";
        clan_calls: usize = 5, 0, 50, "ClanCalls", "Покупки кланового пирата";
        flag_start: f64 = 3.0, 1.0, 8.0, "FlagStart", "Начальный уровень флагмана";
        flag_floor: i32 = 3, 1, 8, "FlagFloor", "Минимальный уровень флагмана";
        flag_calls: usize = 8, 0, 50, "FlagCalls", "Покупки флагмана";
        ship_end: f64 = 6.0, 1.0, 8.0, "ShipEnd", "Конечный уровень военного";
        ship_cap: i32 = 6, 1, 8, "ShipCap", "Максимум уровня военного";
        soldier_calls: usize = 5, 0, 50, "SoldierCalls", "Покупки военного";
        engine_roll: i32 = 2, 1, 10000, "EngineRoll", "Верхняя граница броска двигателя";
        ranger_calls: usize = 4, 0, 50, "RangerCalls", "Покупки рейнджера";
        spread_cycle: u32 = 500, 1, 10000, "SpreadCycle", "Период разброса лимита";
        spread: u32 = 6, 1, 100, "Spread", "Разброс лимита";
        strength_scale: f64 = 100.0, 0.001, 1000.0, "StrengthScale", "Размер владений для минимального уровня";
        top_level: f64 = 5.0, 1.0, 5.0, "TopLevel", "Верхний уровень доминаторов";
        nodes: f64 = 0.5, 0.0, 10.0, "Nodes", "Минимальная доля узлов";
        default_hull: i32 = 4, 1, 8, "DefaultHull", "Резерв уровня сильнейшего корпуса";
    }
}

parameters! {
    Contract {
        trade_distance2: f64 = 250000.0, 0.0, 10000000.0, "TradeDistance2", "Квадрат дальности торговли";
        followers: usize = 6, 1, 100, "Followers", "Лимит ведомых";
        rating: u8 = 50, 0, 100, "Rating", "Порог карьеры при пересмотре договора";
        mate: u8 = 60, 0, 100, "Mate", "Первый порог наёмника";
        second_mate: u8 = 75, 0, 100, "SecondMate", "Второй порог наёмника";
        cheap: f64 = 45.0, 0.001, 1000.0, "Cheap", "Делитель минимального взноса";
        full: f64 = 8.0, 0.001, 1000.0, "Full", "Делитель полного взноса";
        months_min: f64 = 8.0, 1.0, 120.0, "MonthsMin", "Малый срок найма";
        months_max: f64 = 36.0, 1.0, 120.0, "MonthsMax", "Большой срок найма";
        neutral: f64 = 50.0, 0.0, 99.0, "Neutral", "Нейтральное отношение";
        short: f64 = 0.7, 0.0, 10.0, "Short", "Срок при нейтральном отношении";
        long: f64 = 1.5, 0.0, 10.0, "Long", "Срок при дружбе";
        step: u32 = 2, 2, 10, "Step", "Шаг торга";
        gift_div: f64 = 32.0, 0.001, 1000.0, "GiftDiv", "Делитель первого подарка";
        ask: f64 = 1.1, 0.0, 10.0, "Ask", "Наценка на среднюю цену";
        ask_floor: f64 = 1.3, 0.0, 10.0, "AskFloor", "Нижняя граница цены продажи";
        bid: f64 = 0.7, 0.0, 10.0, "Bid", "Нижняя граница цены покупки";
        min_level: usize = 2, 0, 4, "MinLevel", "Уровень отношений для торговли";
        weak: f64 = 0.9, 0.0, 10.0, "Weak", "Слабая защита";
        strong: f64 = 3.0, 0.0, 10.0, "Strong", "Сильная защита";
        transport: f64 = 110.0, 0.0, 10000000.0, "Transport", "Порог транспорта";
        ranger: f64 = 120.0, 0.0, 10000000.0, "Ranger", "Порог рейнджера";
        pirate: f64 = 130.0, 0.0, 10000000.0, "Pirate", "Порог пирата";
        military: f64 = 160.0, 0.0, 10000000.0, "Military", "Порог военного";
        cover_div: f64 = 2.0, 0.001, 1000.0, "CoverDiv", "Делитель платы за защиту";
        hide_hp: f64 = 30.0, 0.0, 100.0, "HideHp", "Прочность для бегства";
        cover: f64 = 0.1, 0.0, 0.99, "Cover", "Нижняя точка платы";
        warrior: u8 = 4, 0, 100, "Warrior", "Активность воина";
        extort: u8 = 8, 0, 100, "Extort", "Активность пирата";
        passes: i32 = 3, 1, 10000, "Passes", "Проходов сброса";
        cheap_cargo: f64 = 3.0, 0.001, 1000.0, "CheapCargo", "Делитель малой цены";
        rich_cargo: f64 = 3.0, 0.001, 1000.0, "RichCargo", "Множитель большой цены";
        units: f64 = 7.0, 0.0, 10000000.0, "Units", "Число единиц дорогой партии";
        drops: i32 = 3, 1, 10000, "Drops", "Лимит сбросов";
        join: i32 = 45, 0, 100, "Join", "Отношение для найма";
        double: u32 = 2, 1, 10, "Double", "Продление договора";
        month: u32 = 30, 1, 365, "Month", "Дни за месяц договора";
        loss_min: i32 = 5, 0, 100, "LossMin", "Нижняя потеря отношений";
        loss_max: i32 = 15, 0, 100, "LossMax", "Верхняя потеря отношений";
        gift: f64 = 150.0, 0.0, 10000000.0, "Gift", "Сила подарка";
        refuse: i32 = 10, 0, 100, "Refuse", "Отказ от посадки";
        leave: i32 = 30, 0, 100, "Leave", "Уход партнёра";
        recruit_wealth_div: i32 = 20, 1, 10000, "RecruitWealthDiv", "Делитель богатства к деньгам вербующего";
        recruit_capital: f64 = 1.1, 0.0, 100.0, "RecruitCapital", "Доля среднего капитала у вербующего";
        recruit_strength: f64 = 1.1, 0.0, 100.0, "RecruitStrength", "Доля средней силы у вербующего";
        recruit_relation: i32 = 30, 0, 100, "RecruitRelation", "Отношение кандидата к вербующему";
        recruit_rank_roll: f64 = 0.7, 0.0, 1.0, "RecruitRankRoll", "Порог U при звании ниже кандидата";
        recruit_share: f64 = 0.7, 0.0, 1.0, "RecruitShare", "Доля денег в предложении";
        recruit_price_div: i32 = 8, 1, 10000, "RecruitPriceDiv", "Делитель богатства кандидата в предложении";
        recruit_retry: f64 = 0.1, 0.0, 1.0, "RecruitRetry", "Порог U после отказа";
        recruit_end: f64 = 0.8, 0.0, 1.0, "RecruitEnd", "Порог U конца обхода при игроке";
        recruit_offers: u32 = 3, 1, 100, "RecruitOffers", "Предложений вербовки за сутки";
    }
}

parameters! {
    Hits {
        min_range: f64 = 100.0, 0.0, 10000000.0, "MinRange", "Минимальная дальность";
        radar: f64 = 2.0, 0.0, 10.0, "Radar", "Увеличение обзора";
        radar_floor: f64 = 25000.0, 0.0, 10000000.0, "RadarFloor", "Особая нижняя граница радара";
        bomber: u32 = 5, 1, 1000, "Bomber", "Убийств одной бомбой";
        keep: usize = 3, 1, 100, "Keep", "Минимум исправного оружия военного";
        hostile: i32 = 10, 0, 100, "Hostile", "Граница вражды";
        dom_heat: f64 = 30.0, 0.0, 10000000.0, "DomHeat", "Базовый жар для доминатора";
        heat: f64 = 100.0, 0.0, 10000000.0, "Heat", "Базовый жар звезды";
        fuel: u32 = 5, 0, 1000000, "Fuel", "Пополнение топлива";
        small: f64 = 2.0, 1.0, 100.0, "Small", "Второй вариант малого урона";
        scratches: u16 = 20, 1, 65535, "Scratches", "Попаданий на единицу для достижения";
        loss: i32 = 2, 0, 100, "Loss", "Потеря скорости";
        slow_min: i32 = 5, 0, 100, "SlowMin", "Нижнее замедление";
        slow_max: i32 = 15, 0, 100, "SlowMax", "Верхнее замедление";
        ranger: f64 = 0.8, 0.0, 10.0, "Ranger", "Износ рейнджера";
        military: f64 = 0.5, 0.0, 10.0, "Military", "Износ военного";
        special: f64 = 0.6, 0.0, 10.0, "Special", "Дополнительная поправка военного";
        military_second: f64 = 0.3, 0.0, 10.0, "MilitarySecond", "Второй коэффициент военного";
        other_second: f64 = 0.6, 0.0, 10.0, "OtherSecond", "Второй коэффициент износа";
        direct: i32 = 10, 0, 100, "Direct", "Штраф за атаку";
        pirate_world: i32 = 3, 0, 100, "PirateWorld", "Штраф главной пиратской планеты";
        indirect: i32 = 5, 0, 100, "Indirect", "Штраф партнёру";
        pirate_mate: i32 = 1, 0, 100, "PirateMate", "Штраф партнёру на планете";
        ranger_hull: f64 = 0.5, 0.01, 0.99, "RangerHull", "Граница прочности";
        critical: f64 = 80.0, 0.0, 100.0, "Critical", "Штраф за сильное повреждение";
        intact: f64 = 20.0, 0.0, 100.0, "Intact", "Штраф за слабое повреждение";
        home: i32 = 3, 0, 100, "Home", "Штраф родины военного";
        civil: i32 = 10, 0, 100, "Civil", "Штраф остальных";
        partner: i32 = 5, 0, 100, "Partner", "Штраф напарника";
        radius: f64 = 500.0, 0.0, 10000000.0, "Radius", "Радиус ауры";
        heal: f64 = 0.05, 0.0, 1.0, "Heal", "Доля ремонта в ауре";
        aura_min: i32 = 5, 0, 10000, "AuraMin", "Нижний износ в ауре";
        aura_max: i32 = 10, 0, 10000, "AuraMax", "Верхний износ в ауре";
        station: i32 = 10, 0, 100, "Station", "Штраф станции";
        station_mate: i32 = 5, 0, 100, "StationMate", "Штраф станции партнёру";
    }
}

parameters! {
    BaseTrip {
        travel: u32 = 10, 1, 1000, "Travel", "Дни перелёта станции";
        delay: i32 = 30, 1, 10000, "Delay", "Отсрочка отлёта";
        deficit: f64 = 150.0, 0.0, 10000000.0, "Deficit", "Критическая нехватка";
        critical: f64 = 30.0, 0.0, 10000000.0, "Critical", "Критический перевес";
        horizon: i32 = 25, 1, 10000, "Horizon", "Окно ускорения";
        severe: f64 = 1.5, 0.001, 1000.0, "Severe", "Большой перевес";
        high: f64 = 8.0, 0.0, 10000000.0, "High", "Большая нехватка";
        rush: i32 = 15, 0, 10000, "Rush", "Большое ускорение";
        middle: f64 = 1.37, 0.001, 1000.0, "Middle", "Средний перевес";
        medium: f64 = 4.0, 0.0, 10000000.0, "Medium", "Средняя нехватка";
        hurry: i32 = 7, 0, 10000, "Hurry", "Среднее ускорение";
        small: f64 = 1.25, 0.001, 1000.0, "Small", "Малый перевес";
        low: f64 = 2.0, 0.0, 10000000.0, "Low", "Малая нехватка";
        advance: i32 = 3, 0, 10000, "Advance", "Малое ускорение";
        slight: f64 = 1.12, 0.001, 1000.0, "Slight", "Минимальный перевес";
        minimal: f64 = 1.0, 0.0, 10000000.0, "Minimal", "Минимальная нехватка";
        pull: i32 = 1, 0, 10000, "Pull", "Минимальное ускорение";
        earliest: i32 = 4, 1, 10000, "Earliest", "Нижняя граница даты";
        ready: i32 = 3, 1, 10000, "Ready", "Заблаговременный выбор цели";
        age: i32 = 45, 1, 10000, "Age", "Возраст базы";
        penalty: f64 = 10.0, 0.0, 10000000.0, "Penalty", "Порог неудачной позиции";
        lottery: i32 = 135, 1, 10000, "Lottery", "Возраст случайного цикла";
        late: f64 = 675.0, 0.0, 10000000.0, "Late", "Конец роста шанса";
        gate: f64 = 95.0, 0.0, 100.0, "Gate", "Конечный порог цикла";
        move_age: i32 = 30, 1, 10000, "MoveAge", "Возраст для перемещения";
        trials: i32 = 101, 1, 10000, "Trials", "Число проб положения";
        gain: f64 = 10.0, 0.0, 10000000.0, "Gain", "Выигрыш хорошей позиции";
        gain_min: f64 = 5.0, 0.0, 10000000.0, "GainMin", "Минимальный выигрыш";
        radius: f64 = 100.0, 0.0, 10000000.0, "Radius", "Радиус уточнения";
        refinements: i32 = 101, 1, 10000, "Refinements", "Число уточнений";
        safety: f64 = 1.1, 0.001, 1000.0, "Safety", "Запас безопасного радиуса в квадрате";
        shrink: f64 = 0.75, 0.0, 1.0, "Shrink", "Сжатие радиуса";
        departure: i32 = 150, 0, 10000, "Departure", "Вычет возраста при отлёте";
        age_div: i32 = 2, 1, 10000, "AgeDiv", "Делитель возраста";
        cycle: i32 = 90, 0, 10000, "Cycle", "Вычет при цикле";
        shift: i32 = 30, 0, 10000, "Shift", "Вычет при смещении";
        separation: f64 = 700.0, 0.0, 10000000.0, "Separation", "Разнос станций";
        money_min: i64 = 10, 1, 1000000, "MoneyMin", "Нижняя граница стоимости";
        age_min: f64 = 30.0, 0.0, 10000000.0, "AgeMin", "Начало роста оценки";
        age_max: f64 = 90.0, 0.0, 10000000.0, "AgeMax", "Конец роста оценки";
        young: f64 = 0.3, 0.0, 10.0, "Young", "Оценка молодой базы";
        reach: i64 = 40, 1, 1000000, "Reach", "Радиус захвата";
        wait: i32 = 10, 1, 10000, "Wait", "Задержка после захвата";
        guard: i32 = 70, 0, 100, "Guard", "Шанс при охране";
        grace: f64 = 300.0, 0.0, 10000000.0, "Grace", "Базовая отсрочка игрока";
        extra: f64 = 200.0, 0.0, 10000000.0, "Extra", "Добавка к отсрочке";
        barrier: f64 = 40.0, 0.0, 100.0, "Barrier", "Порог для игрока";
        trader: i32 = 30, 0, 100, "Trader", "Порог торговца";
        warrior: i32 = 70, 0, 100, "Warrior", "Порог воина";
        other: i32 = 50, 0, 100, "Other", "Порог остальных";
        free: usize = 5, 1, 100, "Free", "Число свободных пиратов";
        cycle_radius: f64 = 40.0, 0.0, 10000000.0, "CycleRadius", "Радиус цикла";
        hyper: u32 = 2, 0, 1000000, "Hyper", "Минимальная длина прыжка";
    }
}

parameters! {
    RouteAdvice {
        period: u32 = 10, 1, 10000, "Period", "Дней на один набор цен";
        money: i64 = 100, 1, 1000000, "Money", "Делитель наличных";
        draw_div: i64 = 2, 1, 1000000, "DrawDiv", "Делитель нижнего предела";
        draw_mul: i64 = 2, 1, 100, "DrawMul", "Множитель верхнего предела";
        buy_add: i64 = 30, 1, 1000000, "BuyAdd", "Доплата за покупку";
        sell_div_max: i64 = 3, 1, 1000000, "SellDivMax", "Большой делитель продажи";
        sell_div_min: i64 = 2, 1, 1000000, "SellDivMin", "Малый делитель продажи";
        sell_add: i64 = 10, 1, 1000000, "SellAdd", "Доплата за продажу";
        career: f64 = 1.3, 0.001, 1000.0, "Career", "Делитель торговой карьеры";
        buy_min: i64 = 10, 1, 1000000, "BuyMin", "Минимум покупки";
        sell_min: i64 = 5, 1, 1000000, "SellMin", "Минимум продажи";
        tech_min: f64 = 2.0, 0.0, 10.0, "TechMin", "Нижняя ступень техники";
        tech_max: f64 = 7.0, 0.0, 10.0, "TechMax", "Верхняя ступень техники";
        start: f64 = 8.0, 0.001, 1000.0, "Start", "Начальная дальность";
        local: f64 = 20.0, 0.001, 1000.0, "Local", "Ближняя дальность";
        distant: f64 = 30.0, 0.001, 1000.0, "Distant", "Дальняя дальность";
        relation: i32 = 20, 0, 100, "Relation", "Отношение планеты";
        first: f64 = 20.0, 0.001, 1000.0, "First", "Радиус первой точки";
        double: f64 = 2.0, 0.001, 1000.0, "Double", "Множитель второй точки";
        second: f64 = 40.0, 0.001, 1000.0, "Second", "Радиус второй точки";
        short: f64 = 30.0, 0.001, 1000.0, "Short", "Короткое плечо";
        length: f64 = 40.0, 0.001, 1000.0, "Length", "Минимум общей длины";
        buy_range: f64 = 20.0, 0.001, 1000.0, "BuyRange", "Минимум до покупки";
        sell_range: f64 = 30.0, 0.001, 1000.0, "SellRange", "Минимум до продажи";
        both: f64 = 70.0, 0.001, 1000.0, "Both", "Порог коротких плеч";
        skip: f64 = 0.2, 0.0, 1.0, "Skip", "Вероятность отбрасывания";
        profit: f64 = 1.11, 0.001, 1000.0, "Profit", "Минимальная доходность";
        margin: i64 = 5, 1, 1000000, "Margin", "Разница цен";
        supply: i32 = 3, 1, 10000, "Supply", "Делитель запаса";
        ample: f64 = 1.1, 0.001, 1000.0, "Ample", "Повышенный запас";
        poor: f64 = 0.7, 0.0, 10.0, "Poor", "Вес малого запаса";
        rich: f64 = 1.5, 0.0, 10.0, "Rich", "Вес большого запаса";
        to_buy: f64 = 2.0, 0.001, 1000.0, "ToBuy", "Шкала до покупки";
        to_sell: f64 = 3.0, 0.001, 1000.0, "ToSell", "Шкала до продажи";
        bonus: f64 = 1.3, 0.0, 10.0, "Bonus", "Вес близости";
        noise: f64 = 2.1, 1.0, 100.0, "Noise", "Максимальный разброс";
        passes: i32 = 3, 1, 10000, "Passes", "Проходов предложения";
        tries: i32 = 100, 1, 10000, "Tries", "Проб на проход";
    }
}

parameters! {
    Raider {
        pickup: i64 = 50, 1, 1000000, "Pickup", "Дней на сбор";
        tank: u32 = 2, 1, 100, "Tank", "Делитель радиуса вылета";
        advantage: i64 = 3, 1, 1000000, "Advantage", "Перевес над доминаторами";
        crowd: i64 = 13, 1, 1000000, "Crowd", "Граница скопления";
        boarding: usize = 3, 1, 100, "Boarding", "Другие пираты для абордажа";
        pursuit: f64 = 2.0, 0.001, 1000.0, "Pursuit", "Дальность погони";
        clan: i32 = 2, 0, 10, "Clan", "Первый выбор клана из десяти";
        collect: i32 = 3, 0, 10, "Collect", "Подбор клана из десяти";
        last: i32 = 2, 0, 10, "Last", "Повторный выбор клана из десяти";
        chased: i64 = 2, 1, 1000000, "Chased", "Близость погони в днях";
        scatter: i32 = 15, 0, 100, "Scatter", "Отклонение от среднего";
        sensitivity: f64 = 0.02, 0.0, 10.0, "Sensitivity", "Вес опасности";
        quiet: f64 = 0.5, 0.0, 10.0, "Quiet", "Без преследования";
        pressure: f64 = 15.0, 0.001, 1000.0, "Pressure", "Верхняя граница давления";
        pressed: f64 = 0.1, 0.0, 10.0, "Pressed", "Под давлением";
        fear: f64 = 1.4, 0.0, 10.0, "Fear", "Испуг";
        foreign: f64 = 0.25, 0.0, 10.0, "Foreign", "На чужой территории";
        weight_min: f64 = 0.1, 0.0, 10.0, "WeightMin", "Нижний вес силы";
        weight_max: f64 = 10.0, 0.0, 100.0, "WeightMax", "Верхний вес силы";
        enemy: f64 = 2.5, 0.0, 10.0, "Enemy", "Вес противников";
        danger: f64 = 2.0, 0.0, 10.0, "Danger", "Вес угрозы при испуге";
        escape: i32 = 5, 0, 10, "Escape", "Уход при страхе из десяти";
        solo: f64 = 0.8, 0.0, 1.0, "Solo", "Порог независимого";
        queue: f64 = 0.66, 0.0, 1.0, "Queue", "Порог очереди";
        fuel: f64 = 0.9, 0.0, 1.0, "Fuel", "Порог неполного бака";
        chance: f64 = 0.2, 0.0, 1.0, "Chance", "Шанс независимого";
        priority: f64 = 0.1, 0.0, 1.0, "Priority", "Приоритет посадки";
    }
}

parameters! {
    Invader {
        kamikaze_reach: f64 = 1.5, 0.0, 100.0, "KamikazeReach", "Дальность рывка Клига в днях";
        kamikaze_chance: f64 = 0.2, 0.0, 100.0, "KamikazeChance", "Порог шанса Клига";
        ram_reach: f64 = 100.0, 0.0, 10000.0, "RamReach", "Расстояние тарана Клига до цели приказа";
        ram_radius: f64 = 150.0, 0.0, 10000.0, "RamRadius", "Радиус взрыва при таране";
        ram_share: i32 = 3, 1, 10000, "RamShare", "Делитель веса корпуса в уроне тарана";
        dock: i32 = 2, 0, 10000, "Dock", "Дней преследования при стыковке";
        limit: f64 = 100000.0, 0.0, 10000000.0, "Limit", "Начальная граница оценки";
        noise_min: f64 = 0.3, 0.0, 10.0, "NoiseMin", "Нижний разброс";
        noise_max: f64 = 3.0, 0.0, 10.0, "NoiseMax", "Верхний разброс";
        roll: i32 = 10, 1, 10000, "Roll", "Диапазон проверки эскорта";
        guards: usize = 5, 1, 10, "Guards", "Численность эскорта";
        radius: f64 = 400.0, 0.0, 10000000.0, "Radius", "Радиус рождения эскорта";
        approach: i64 = 3, 1, 1000000, "Approach", "Близость цели в днях";
        jump: i64 = 3, 1, 1000000, "Jump", "Дальний прыжок в днях";
        lead: f64 = 8.0, 0.001, 1000.0, "Lead", "Радиус ведущего";
        follow: f64 = 2.0, 0.001, 1000.0, "Follow", "Радиус ведомого";
        patrol: i32 = 50, 1, 10000, "Patrol", "Знаменатель патруля минус один";
        junk: f64 = 4.0, 0.001, 1000.0, "Junk", "Множитель мусора";
        interval: i64 = 200, 1, 1000000, "Interval", "Интервал Бертора";
        step: i64 = 20, 1, 1000000, "Step", "Уменьшение интервала";
        escort: usize = 2, 1, 100, "Escort", "Минимум сопровождения";
        garrison: usize = 6, 1, 100, "Garrison", "Минимум гарнизона";
        options: usize = 2, 1, 100, "Options", "Граница числа вариантов";
        remote: f64 = 3.0, 0.001, 1000.0, "Remote", "Отступление вдали от дома";
        near: f64 = 2.0, 0.001, 1000.0, "Near", "Соседнее созвездие";
        second: f64 = 2.2, 0.001, 1000.0, "Second", "Второе кольцо";
        third: f64 = 2.6, 0.001, 1000.0, "Third", "Третье кольцо";
        few: usize = 6, 1, 100, "Few", "Малое число доминаторов";
        many: usize = 10, 1, 100, "Many", "Большое число доминаторов";
        paths: usize = 2, 1, 100, "Paths", "Граница вариантов ухода";
        offset: f64 = 100.0, 0.0, 10000000.0, "Offset", "Отступ Террона";
        period: i64 = 10, 1, 1000000, "Period", "Период Келлера";
        alone: u16 = 3, 0, 10000, "Alone", "Дней без игрока";
        escort_chance: i32 = 20, 0, 100, "EscortChance", "Процент посадки у цели исследований Келлера и полёта к нему";
        hurt: i32 = 3, 1, 100, "Hurt", "Делитель критической прочности";
        boss_hull: i32 = 4, 1, 100, "BossHull", "Делитель веса: прочность Блазера и Террона после суточного ремонта";
        keller_hull: i32 = 2, 1, 100, "KellerHull", "Делитель веса: прочность Келлера после суточного ремонта";
        worn: f64 = 10.0, 0.0, 100.0, "Worn", "Состояние, ниже которого босс чинит предмет";
        range_min: i32 = 100, 1, 10000, "RangeMin", "Ближний радиус";
        range_max: i32 = 150, 1, 10000, "RangeMax", "Дальний радиус";
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Supply {
    pub quota: [[u8; 9]; 5],
    pub tail: [usize; 2],
    pub period: i32,
}
impl Default for Supply {
    fn default() -> Self {
        Self {
            quota: crate::shopdata::RACE_QUOTA,
            tail: [4, 2],
            period: 7,
        }
    }
}
impl Supply {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Supply");
        for (i1, x) in self.quota.iter_mut().enumerate() {
            for (i0, x) in x.iter_mut().enumerate() {
                f.key(
                    &format!("Quota{i1}_{i0}"),
                    x,
                    0,
                    30,
                    "Квота по расе и товару",
                )?;
            }
        }
        for (i0, x) in self.tail.iter_mut().enumerate() {
            f.key(
                &format!("Tail{i0}"),
                x,
                0,
                30,
                "За концом квот последней расы",
            )?;
        }
        f.key(
            "Period",
            &mut self.period,
            1,
            365,
            "Период обновления лавки",
        )?;

        Ok(())
    }
}

parameters! {
    Operations {
        age: i32 = 150, 1, 10000, "Age", "Возраст для переноса базы";
        raid_rank: u8 = 1, 0, 9, "RaidRank", "Звание набега";
        relocate_rank: u8 = 3, 0, 9, "RelocateRank", "Звание переноса";
        credit: f64 = 1.0, 0.0, 10.0, "Credit", "Кредит переноса";
        coalition_rank: u8 = 5, 0, 9, "CoalitionRank", "Звание штурма коалиции";
        dominator_rank: u8 = 6, 0, 9, "DominatorRank", "Звание штурма доминаторов";
        coalition: f64 = 2.0, 0.0, 10.0, "Coalition", "Расход на штурм коалиции";
        dominator: f64 = 3.0, 0.0, 10.0, "Dominator", "Расход на штурм доминаторов";
        assault_days: i32 = 12, 1, 10000, "AssaultDays", "Сутки до штурма";
        ambush_rank: u8 = 4, 0, 9, "AmbushRank", "Звание засады";
        ambush: f64 = 1.5, 0.0, 10.0, "Ambush", "Расход на засаду";
        pirates: usize = 8, 1, 100, "Pirates", "Пираты для засады";
        cap: f64 = 100000000.0, 1.0, 1000000000.0, "Cap", "Предел цены";
        recent: i32 = 60, 1, 10000, "Recent", "Срок надбавки";
        markup: f64 = 1.5, 0.0, 10.0, "Markup", "Надбавка за услугу";
        min_div: i32 = 2, 1, 10000, "MinDiv", "Делитель минимальной цены";
        max_mul: i32 = 2, 1, 8, "MaxMul", "Множитель максимальной цены";
        scale: f64 = 6400.0, 1.0, 10000000.0, "Scale", "Квадрат базовой дальности";
        period: u32 = 60, 1, 10000, "Period", "Период предложений";
        skip_move: f64 = 0.6, 0.0, 1.0, "SkipMove", "Исключение цели переноса";
        stations: usize = 2, 1, 100, "Stations", "Допустимое число станций";
        skip_attack: f64 = 0.8, 0.0, 1.0, "SkipAttack", "Исключение цели атаки";
        assault_cost: f64 = 2.5, 0.0, 10.0, "AssaultCost", "Цена штурма";
        segments: usize = 3, 3, 100, "Segments", "Длина маршрута для засады";
        reach: f64 = 10.0, 0.0, 10000000.0, "Reach", "Запас прыжка";
        lead: i64 = 3, 1, 1000000, "Lead", "Кратность преимущества";
        wait: i32 = 21, 1, 10000, "Wait", "Окно засады";
        ambush_price: f64 = 1.5, 0.0, 10.0, "AmbushPrice", "Цена засады";
        age_div: i32 = 2, 1, 10000, "AgeDiv", "Делитель возраста";
        pirate_delay: i32 = 12, 1, 10000, "PirateDelay", "Задержка пиратов";
        delay: i32 = 16, 1, 10000, "Delay", "Задержка отлёта";
        reward: i32 = 10, 0, 100, "Reward", "Прирост отношения главной планеты";
        charm: f64 = 0.2, 0.0, 10.0, "Charm", "Вклад обаяния";
        total: usize = 10, 1, 100, "Total", "Минимум участников";
        free: usize = 7, 1, 100, "Free", "Минимум свободных";
        extra: usize = 7, 1, 100, "Extra", "Прибавка к званию";
        attempts: i32 = 100, 1, 10000, "Attempts", "Попытки подбора участников";
        send: i32 = 3, 1, 11, "Send", "Порог отправки из десяти";
        pressure: f64 = 10.0, 0.0, 10000000.0, "Pressure", "Давление участников";
    }
}

parameters! {
    Clinic {
        period: u32 = 10, 1, 1000, "Period", "Период цен лечения";
        treatment: f64 = 50.0, 0.0, 100.0, "Treatment", "Разброс лечения";
        package: i64 = 3, 1, 1000000, "Package", "Делитель за общее лечение";
        policy: i64 = 2, 1, 1000000, "Policy", "Делитель по полису";
        single: u8 = 40, 0, 100, "Single", "Иммунитет после одного лечения";
        all: u8 = 80, 0, 100, "All", "Иммунитет после курса";
        penalty: u8 = 20, 0, 100, "Penalty", "Снижение иммунитета";
        offer: usize = 2, 1, 10, "Offer", "Минимум предложений до прибавки";
        rank_div: usize = 2, 1, 10, "RankDiv", "Делитель звания";
        stim_period: u32 = 13, 1, 1000, "StimPeriod", "Период стимуляторов";
        duration_max: i32 = 10, 1, 10000, "DurationMax", "Большой делитель срока";
        duration_min: i32 = 3, 1, 10000, "DurationMin", "Малый делитель срока";
        price: i32 = 2, 1, 8, "Price", "Верхняя цена стимулятора";
        class: i32 = 2, 1, 8, "Class", "Класс цены стимулятора";
        stim: f64 = 50.0, 0.0, 100.0, "Stim", "Разброс цены стимулятора";
        limit_period: u32 = 70, 1, 1000, "LimitPeriod", "Период лимита";
        legal: i32 = 2, 1, 12, "Legal", "Базовый лимит";
    }
}

parameters! {
    SpecialHull {
        rank: u8 = 5, 0, 9, "Rank", "Наименьшее звание";
        pirate: i32 = 100, 0, 10000, "Pirate", "Победы для пиратской базы";
        military: i32 = 50, 0, 10000, "Military", "Победы для военной базы";
        science: i32 = 500, 0, 10000, "Science", "Победы для научной базы";
        jobs: usize = 20, 1, 100, "Jobs", "Число заданий";
        level: i32 = 8, 1, 8, "Level", "Уровень особого корпуса";
        size: i32 = 1000, 1, 10000, "Size", "Размер особого корпуса";
        price_floor: f64 = 10.0, 0.0, 10000000.0, "PriceFloor", "Минимальная цена";
        raise: i32 = 30, 0, 100, "Raise", "Прирост отношения";
        charm: f64 = 0.2, 0.0, 10.0, "Charm", "Вклад обаяния";
        floor: i32 = 20, 0, 100, "Floor", "Порог отношения";
        loss: i32 = 50, 0, 100, "Loss", "Потеря отношения";
        leave: u8 = 30, 0, 100, "Leave", "Отказ партнёра";
        period: i32 = 16, 1, 10000, "Period", "Период проверки";
        spread: i32 = 365, 0, 10000, "Spread", "Разброс даты";
        start: i32 = 2125, 0, 10000, "Start", "Первая дата";
        interval: i32 = 365, 1, 10000, "Interval", "Промежуток до следующей выдачи";
        change: i32 = 50, 0, 100, "Change", "Порог замены кандидата";
        seed_period: i32 = 10, 1, 10000, "SeedPeriod", "Период выбора";
    }
}

parameters! {
    StarWar {
        dock: i32 = 2, 0, 10000, "Dock", "Сутки учёта игрока на стоянке";
        cheat: u32 = 666, 0, 1000000, "Cheat", "День активации особой сложности";
        reports: usize = 2, 1, 100, "Reports", "Лимит повторов новостей";
        period: i32 = 10, 1, 10000, "Period", "Период смены текста";
        end: u32 = 11, 0, 1000000, "End", "Конец влияния на рынок";
        threshold: u32 = 20, 0, 101, "Threshold", "Вероятность из 101";
        scarcity_six: u32 = 5, 0, 1000000, "ScarcitySix", "Срок дефицита шестого товара";
        scarcity_one: u32 = 7, 0, 1000000, "ScarcityOne", "Срок дефицита первого товара";
        scarcity_zero: u32 = 3, 0, 1000000, "ScarcityZero", "Срок дефицита нулевого товара";
        surplus_three: u32 = 5, 0, 1000000, "SurplusThree", "Срок избытка третьего товара";
        surplus_five: u32 = 3, 0, 1000000, "SurplusFive", "Срок избытка пятого товара";
        surplus_seven: u32 = 11, 0, 1000000, "SurplusSeven", "Срок избытка седьмого товара";
    }
}

parameters! {
    Bulletin {
        limit: usize = 9, 1, 100, "Limit", "Лимит новостей";
        period: i32 = 10, 1, 10000, "Period", "Период смены текста";
        first: u32 = 300, 0, 1000000, "First", "Начало сообщений";
        start: f64 = 95.0, 0.0, 100.0, "Start", "Шанс первой новости";
        end: f64 = 5.0, 0.0, 100.0, "End", "Шанс при полном списке";
        quiet: i32 = 30, 0, 10000, "Quiet", "Дней без игрока";
        transports: usize = 9, 1, 100, "Transports", "Порог скопления транспортов";
        pirates: usize = 4, 1, 100, "Pirates", "Много пиратов";
        some_pirates: usize = 2, 1, 100, "SomePirates", "Несколько пиратов";
        no_pirates: i32 = 50, 0, 100, "NoPirates", "Нижняя граница броска при отсутствии пиратов";
        rangers: usize = 4, 1, 100, "Rangers", "Порог числа рейнджеров";
        rated: usize = 4, 1, 100, "Rated", "Порог числа участников рейтинга";
        chance: i32 = 90, 0, 100, "Chance", "Шанс сообщения о группе";
        best: i32 = 100, 0, 100, "Best", "Шанс сообщения о лидере";
        more: i32 = 2, 1, 10000, "More", "Добавка к числу атакующих";
    }
}

parameters! {
    Attrition {
        easy: f64 = 0.75, 0.0, 10.0, "Easy", "Нижняя ступень";
        standard: f64 = 1.0, 0.0, 10.0, "Standard", "Нормальная ступень";
        hard: f64 = 1.3, 0.0, 10.0, "Hard", "Повышенная ступень";
        extreme: f64 = 1.6, 0.0, 10.0, "Extreme", "Верхняя ступень";
        sick: f64 = 2.0, 0.0, 10.0, "Sick", "Болезнь";
        stim: f64 = 0.4, 0.0, 10.0, "Stim", "Стимулятор";
        leak_one: f64 = 0.1, 0.0, 1.0, "LeakOne", "Утечка бака 1 — тяга ниже";
        leak_two: f64 = 0.3, 0.0, 1.0, "LeakTwo", "Утечка бака 2 — тяга ниже";
        leak_three: f64 = 0.7, 0.0, 1.0, "LeakThree", "Утечка бака 3 — тяга ниже";
        leak_four: f64 = 0.9, 0.0, 1.0, "LeakFour", "Утечка бака 4 — тяга ниже, иначе 5";
        tech: f64 = 0.2, 0.0, 10.0, "Tech", "Навык техники";
        shield: f64 = 1.3, 0.0, 10.0, "Shield", "Установленная защита";
        droid: f64 = 1.25, 0.0, 10.0, "Droid", "Установленный дроид";
        gun: f64 = 1.15, 0.0, 10.0, "Gun", "Орудие";
        light: f64 = 0.3, 0.0, 10.0, "Light", "Малый износ";
        medium: f64 = 0.6, 0.0, 10.0, "Medium", "Средний износ";
        heavy: f64 = 0.9, 0.0, 10.0, "Heavy", "Большой износ";
        full: f64 = 1.2, 0.0, 10.0, "Full", "Полный износ";
        day: f64 = 3.0, 0.0, 10.0, "Day", "Болезнь в полёте";
        mass_min: f64 = 5000.0, 0.0, 10000000.0, "MassMin", "Нижняя масса";
        mass_max: f64 = 50000.0, 0.0, 10000000.0, "MassMax", "Верхняя масса";
        large: f64 = 10.0, 0.0, 100.0, "Large", "Тяжёлый корабль";
        engine: f64 = 0.5, 0.0, 10.0, "Engine", "Двигатель";
        tank: f64 = 0.5, 0.0, 10.0, "Tank", "Бак";
        landing: f64 = 15.0, 0.0, 100.0, "Landing", "Двигатель при посадке игрока на необитаемую планету";
        installed: f64 = 0.3, 0.0, 10.0, "Installed", "Снаряжение";
        random_min: f64 = 0.1, 0.0, 10.0, "RandomMin", "Нижний случайный износ";
        random_max: f64 = 0.3, 0.0, 10.0, "RandomMax", "Верхний случайный износ";
        broken: f64 = 95.0, 0.0, 100.0, "Broken", "Предел повреждения";
        hook: f64 = 3.0, 0.0, 100.0, "Hook", "Износ крюка за подобранный предмет";
    }
}

parameters! {
    Fragments {
        items: usize = 8, 1, 100, "Items", "Предел обломков у планеты";
        contact: f64 = 2500.0, 0.0, 10000000.0, "Contact", "Квадрат радиуса столкновения";
        whole: i32 = 10, 1, 10000, "Whole", "Минимум для распада";
        pieces: usize = 3, 1, 30, "Pieces", "Разбиений куска";
        spread: f64 = 0.2, 0.0, 1.0, "Spread", "Разброс размера";
        base: f64 = 0.55, 0.1, 1.0, "Base", "Начальная доля";
        near: i32 = 50, 0, 10000, "Near", "Минимальный радиус";
        far: i32 = 150, 0, 10000, "Far", "Максимальный радиус";
        angle: f64 = 0.3, 0.0, 10.0, "Angle", "Разброс угла";
        shift: f64 = 0.15, 0.0, 10.0, "Shift", "Смещение угла";
        fixed: f64 = 5.0, 0.0, 10000000.0, "Fixed", "Фиксированный радиус";
        arc: f64 = 1.2, 0.0, 10.0, "Arc", "Разброс у планеты";
        offset: f64 = 0.6, 0.0, 10.0, "Offset", "Смещение у планеты";
        ship_div: i32 = 4, 1, 10000, "ShipDiv", "Делитель добычи при ударе о корабль";
        planet_div: i32 = 5, 1, 10000, "PlanetDiv", "Делитель добычи при ударе о планету";
        lucky: i32 = 70, 0, 100, "Lucky", "Шанс вознаграждения";
        gain: i32 = 5, 0, 100, "Gain", "Прирост отношения";
        charm: f64 = 0.2, 0.0, 10.0, "Charm", "Вклад обаяния";
        loss: i32 = 10, 0, 100, "Loss", "Штраф отношения";
        minimum: i32 = 5, 1, 10000, "Minimum", "Минимальная масса куска для дробления";
        yield_rate: f64 = 0.8, 0.0, 1.0, "YieldRate", "Выход минералов";
        drop_min: i32 = 20, 1, 10000, "DropMin", "Минимум добычи";
        drop_max: i32 = 30, 1, 10000, "DropMax", "Максимум добычи";
        blast: f64 = 20.0, 0.0, 100.0, "Blast", "Начальный шанс уничтожения взрывом";
        anger: f64 = 80.0, 0.0, 100.0, "Anger", "Ухудшение отношений";
    }
}

parameters! {
    ItemValue {
        ammo_level: i32 = 5, 0, 10000, "AmmoLevel", "Боекомплект за уровень";
        ammo: i32 = 25, 0, 10000, "Ammo", "Начальный боекомплект";
        size_min: f64 = 0.5, 0.001, 1000.0, "SizeMin", "Нижнее отношение размера";
        size_max: f64 = 2.0, 0.001, 1000.0, "SizeMax", "Верхнее отношение размера";
        small: f64 = 2.0, 0.001, 1000.0, "Small", "Наценка за малый размер";
        high: f64 = 4.0, 0.001, 1000.0, "High", "Наценка за высокий уровень";
        gun: f64 = 250.0, 0.0, 10000000.0, "Gun", "Базовая цена оружия";
        capacity: f64 = 20.0, 0.0, 10000000.0, "Capacity", "Вместимость стандартного бака";
        device: f64 = 500.0, 0.0, 10000000.0, "Device", "Базовая цена устройства";
        period: i32 = 50, 1, 10000, "Period", "Период выбора награды";
        power_min: i32 = 100, 1, 10000, "PowerMin", "Нижняя мощность передатчика";
        power_max: i32 = 200, 1, 10000, "PowerMax", "Верхняя мощность передатчика";
    }
}

parameters! {
    Assistance {
        asked: usize = 2, 1, 100, "Asked", "Лимит просьб";
        transport: f64 = 0.9, 0.0, 1.0, "Transport", "Порог преследования транспорта";
        other: f64 = 0.8, 0.0, 1.0, "Other", "Порог остальных";
        pirate: i32 = 4, 1, 10000, "Pirate", "Период пирата";
        ranger: i32 = 6, 1, 10000, "Ranger", "Период рейнджера";
        trader: i32 = 7, 1, 10000, "Trader", "Период транспорта";
        limit: f64 = 1.1, 0.0, 10.0, "Limit", "Порог пирата и рейнджера";
        trade_limit: f64 = 1.3, 0.0, 10.0, "TradeLimit", "Порог транспорта";
        hull: f64 = 30.0, 0.0, 100.0, "Hull", "Прочность";
        upper: f64 = 2.0, 0.0, 10.0, "Upper", "Верхняя граница";
        candidate: i32 = 60, 0, 100, "Candidate", "Отношение к просителю";
        target: i32 = 59, 0, 100, "Target", "Отношение к цели";
        ratio: f64 = 0.33, 0.0, 0.99, "Ratio", "Нижняя точка силы";
        friend: f64 = 1.3, 0.0, 10.0, "Friend", "Вес отношения";
        friendly: i32 = 60, 0, 100, "Friendly", "Отказ из-за дружбы";
        ally: i32 = 80, 0, 100, "Ally", "Отказ рейнджера";
        threshold: i32 = 30, 0, 100, "Threshold", "Граница для остальных";
        refuse: i32 = 30, 0, 100, "Refuse", "Отказ просителю";
        shown: f64 = 0.8, 0.0, 1.0, "Shown", "Порог показа отказа игроку";
        request_activity: u8 = 1, 0, 100, "RequestActivity", "Воинская активность за просьбу";
        war_activity: u8 = 1, 0, 100, "WarActivity", "Активность за спрошенного против врага";
        raid_activity: u8 = 8, 0, 100, "RaidActivity", "Пиратская активность за спрошенного";
        pirate_activity: u8 = 1, 0, 100, "PirateActivity", "Пиратская активность за спрошенного пирата";
        chance: f64 = 0.9, 0.0, 1.0, "Chance", "Порог просьбы";
        offense: i32 = 20, 0, 100, "Offense", "Обида цели на рейнджера за каждого спрошенного";
    }
}

parameters! {
    Collect {
        clan_small: f64 = 10.0, 0.0, 10000000.0, "ClanSmall", "Малый резерв клана";
        clan_large: f64 = 50.0, 0.0, 10000000.0, "ClanLarge", "Большой резерв клана";
        small: f64 = 30.0, 0.0, 10000000.0, "Small", "Малый резерв пирата";
        large: f64 = 150.0, 0.0, 10000000.0, "Large", "Большой резерв пирата";
        hull_min: f64 = 250.0, 0.0, 10000000.0, "HullMin", "Малый корпус";
        hull_max: f64 = 1000.0, 0.0, 10000000.0, "HullMax", "Большой корпус";
        near: f64 = 0.01, 0.0, 1.0, "Near", "Ближняя доля состояния";
        days: f64 = 10.0, 0.001, 1000.0, "Days", "Дальний срок";
        far: f64 = 0.05, 0.0, 1.0, "Far", "Дальняя доля состояния";
        size: i32 = 30, 1, 10000, "Size", "Порог размера";
        turns: f64 = 3.0, 0.001, 1000.0, "Turns", "Порог времени";
        range: f64 = 1.2, 0.0, 10.0, "Range", "Доля суточного пути";
        flag_range: f64 = 30.0, 0.0, 1000.0, "FlagRange", "Доля суточного пути флагмана";
        others: usize = 2, 1, 100, "Others", "Число претендентов";
        advantage: f64 = 10.0, 0.0, 100.0, "Advantage", "Преимущество цены";
        share: f64 = 0.01, 0.0, 1.0, "Share", "Мин. доля состояния";
        closer: f64 = 1.3, 0.0, 10.0, "Closer", "Вес близости";
        difference: f64 = 2.0, 0.0, 10.0, "Difference", "Допустимая разница";
    }
}

parameters! {
    OnGround {
        piece: i32 = 10, 1, 10000, "Piece", "Доля ремонта";
        alone: u16 = 100, 0, 10000, "Alone", "Дней без игрока";
        low_div: i32 = 30, 1, 10000, "LowDiv", "Делитель нижнего порога контрабанды";
        high_div: i32 = 7, 1, 10000, "HighDiv", "Делитель верхнего порога контрабанды";
        min_loss: f64 = 20.0, 0.0, 100.0, "MinLoss", "Малый штраф";
        max_loss: f64 = 70.0, 0.0, 100.0, "MaxLoss", "Большой штраф";
        crime: f64 = 0.2, 0.0, 1.0, "Crime", "Шанс активности";
        gain: u8 = 4, 0, 100, "Gain", "Пиратская активность";
        repair: f64 = 50.0, 0.0, 100.0, "Repair", "Порог ремонта";
        clan_mend: f64 = 30.0, 0.0, 100.0, "ClanMend", "Порог бесплатной починки кланового пирата";
        trader_mend: f64 = 20.0, 0.0, 100.0, "TraderMend", "Порог бесплатной починки транспорта";
        military_mend: f64 = 30.0, 0.0, 100.0, "MilitaryMend", "Порог бесплатной починки военного и флагмана";
        dominator_mend: f64 = 10.0, 0.0, 100.0, "DominatorMend", "Порог починки доминатора на планете";
        pressure: f64 = 0.05, 0.0, 1.0, "Pressure", "Рост давления";
        prison: f64 = 0.01, 0.0, 1.0, "Prison", "Шанс тюрьмы";
        days_min: i32 = 61, 1, 10000, "DaysMin", "Нижний срок";
        days_max: i32 = 140, 1, 10000, "DaysMax", "Верхний срок";
    }
}

parameters! {
    Risk {
        hostile: i32 = 10, 0, 100, "Hostile", "Враждебность";
        trade_range: f64 = 500.0, 0.0, 10000000.0, "TradeRange", "Опасная дистанция транспорта";
        trader: f64 = 0.5, 0.0, 10.0, "Trader", "Вес группы для транспорта";
        direct: f64 = 1200.0, 0.0, 10000000.0, "Direct", "Прямая атака рейнджера";
        ranger_range: f64 = 600.0, 0.0, 10000000.0, "RangerRange", "Дистанция рейнджера";
        ranger: f64 = 0.3, 0.0, 10.0, "Ranger", "Вес группы для рейнджера";
        pirate_range: f64 = 500.0, 0.0, 10000000.0, "PirateRange", "Дистанция пирата";
        pirate: f64 = 0.33, 0.0, 10.0, "Pirate", "Вес группы для пирата";
        calm: f64 = 0.7, 0.0, 1.0, "Calm", "Порог мирного";
        aggressive: f64 = 0.9, 0.0, 1.0, "Aggressive", "Порог агрессивного";
        critical: i32 = 5, 1, 100, "Critical", "Делитель критической прочности";
        minimum: f64 = 50.0, 0.0, 10000000.0, "Minimum", "Граница прочности";
        tolerance: f64 = 3.0, 0.0, 10.0, "Tolerance", "Максимальная терпимость";
        chase: f64 = 35., 0.0, 100.0, "Chase", "Прочность для погони";
        div: f64 = 2.0, 0.001, 1000.0, "Div", "Делитель угрозы";
        clan_div: i32 = 20, 1, 100, "ClanDiv", "Делитель клана";
        clan_mul: i32 = 3, 1, 100, "ClanMul", "Числитель клана";
        clan_high: i32 = 100, 0, 10000, "ClanHigh", "Порог клана";
        clan_low: i32 = 65, 0, 10000, "ClanLow", "Нижняя граница клана";
        clan_risk: f64 = 0.25, 0.0, 1.0, "ClanRisk", "Угроза клана";
        army_div: i32 = 10, 1, 100, "ArmyDiv", "Делитель военного";
        army_mul: i32 = 3, 1, 100, "ArmyMul", "Числитель военного";
        army_high: i32 = 200, 0, 10000, "ArmyHigh", "Порог военного";
        army_low: i32 = 130, 0, 10000, "ArmyLow", "Нижняя граница военного";
        army_risk: f64 = 0.5, 0.0, 1.0, "ArmyRisk", "Угроза военного";
    }
}

parameters! {
    GoodsTrade {
        sell: f64 = 0.2, 0.0, 1.0, "Sell", "Шанс продажи транспортом";
        start: f64 = 1000.0, 0.0, 10000000.0, "Start", "Первый день роста";
        finish: f64 = 15000.0, 0.0, 10000000.0, "Finish", "Конец роста";
        factor: f64 = 10.0, 0.0, 100.0, "Factor", "Итоговый множитель";
        owner0: f64 = 0.7, 0.0, 10.0, "Owner0", "Топливо владельца 0";
        owner1: f64 = 0.9, 0.0, 10.0, "Owner1", "Топливо владельца 1";
        owner3: f64 = 1.15, 0.0, 10.0, "Owner3", "Топливо владельца 3";
        owner4: f64 = 1.3, 0.0, 10.0, "Owner4", "Топливо владельца 4";
        owner7: f64 = 0.8, 0.0, 10.0, "Owner7", "Топливо владельца 7";
        local: f64 = 1.4, 0.001, 1000.0, "Local", "Вес своей системы";
        remote: f64 = 2.0, 0.001, 1000.0, "Remote", "Вес чужой системы";
        outlet: i64 = 80, 0, 100, "Outlet", "Порог продажи";
        price: f64 = 1.1, 0.001, 1000.0, "Price", "Порог покупки";
        need: i64 = 50, 0, 100, "Need", "Оценка для закупки";
        cash: f64 = 0.2, 0.0, 1.0, "Cash", "Доля наличности";
        wealth: f64 = 0.05, 0.0, 1.0, "Wealth", "Доля капитала";
    }
}

parameters! {
    Conduct {
        art_one: u8 = 5, 0, 10, "ArtOne", "Порог слотов первого артефакта";
        art_two: u8 = 4, 0, 10, "ArtTwo", "Порог слотов второго артефакта";
        art_tries: usize = 4, 1, 100, "ArtTries", "Попытки расстановки";
        protection: u32 = 300, 1, 10000, "Protection", "Период защиты";
        distance: f64 = 70.0, 0.0, 10000000.0, "Distance", "Дальность защиты";
        growth: f64 = 5.0, 0.001, 1000.0, "Growth", "Верхний рост корпуса";
        station: f64 = 3.0, 0.001, 1000.0, "Station", "Ограничение станции";
        planet: f64 = 4.0, 0.001, 1000.0, "Planet", "Ограничение планеты";
        random_owner: f64 = 0.1, 0.0, 1.0, "RandomOwner", "Шанс случайного изготовителя";
        heavy: f64 = 0.2, 0.0, 1.0, "Heavy", "Тяжёлый предмет";
        radar: f64 = 500.0, 0.0, 10000000.0, "Radar", "Минимальный радиус обзора";
        ratio: f64 = 0.3, 0.0, 0.99, "Ratio", "Нижний коэффициент попыток";
        tries: f64 = 4.0, 1.0, 100.0, "Tries", "Число попыток";
        engine: f64 = 10.0, 0.0, 100.0, "Engine", "Состояние двигателя для форсажа";
        hull: i32 = 2, 1, 100, "Hull", "Делитель прочности";
        ships: usize = 15, 1, 100, "Ships", "Лимит кораблей для очереди";
        landing: i32 = 10, 0, 100, "Landing", "Отношение для посадки";
        area: i32 = 2000, 1, 10000, "Area", "Размер области полёта";
        outer: f64 = 300.0, 0.0, 10000000.0, "Outer", "Отступ за границей системы";
        hostile: i32 = 10, 0, 100, "Hostile", "Вражда";
        ally: i32 = 80, 0, 100, "Ally", "Союз";
        intervene: f64 = 0.1, 0.0, 1.0, "Intervene", "Шанс вмешательства";
        delta: i32 = 2, 0, 100, "Delta", "Изменение отношения";
        partner: i32 = 30, 0, 100, "Partner", "Разрыв договора";
        window: i32 = 30, 1, 100, "Window", "Период усреднения скоростей";
        grace: u16 = 100, 0, 10000, "Grace", "Начало проверок здоровья";
        medical: u16 = 100, 1, 10000, "Medical", "Период профилактики";
        illness: i32 = 3, 1, 24, "Illness", "Предел болезней";
        sick: f64 = 0.1, 0.0, 1.0, "Sick", "Шанс проверки вне базы";
        block: f64 = 0.01, 0.0, 1.0, "Block", "Допуск блокировки";
        piracy: u8 = 2, 0, 100, "Piracy", "Пиратская активность";
        activity: u32 = 8, 0, 100, "Activity", "Активность крупной сделки";
        small: u32 = 2, 0, 100, "Small", "Активность малой сделки";
        victim: u8 = 4, 0, 100, "Victim", "Активность жертвы вымогательства";
    }
}

parameters! {
    Authority {
        arrest: i32 = 10, 0, 100, "Arrest", "Порог ареста";
        forgive: i32 = 80, 0, 100, "Forgive", "Отношение при аресте";
        floor: u8 = 20, 0, 100, "Floor", "Минимальное отношение";
        ranger_floor: u8 = 45, 0, 100, "RangerFloor", "Минимальное отношение коалиции к задержанному рейнджеру-NPC";
        others: i32 = 30, 0, 100, "Others", "Остальные планеты";
        escape: u8 = 5, 0, 100, "Escape", "Отношение после побега";
        sentence: u32 = 140, 1, 10000, "Sentence", "Расчётный срок";
        bail: i64 = 100, 1, 1000000, "Bail", "Минимальный залог";
        freed: i32 = 100, 0, 100, "Freed", "Отношение освобождённого";
        years: u32 = 4, 0, 100, "Years", "Лет до предложения";
        wealth: i64 = 40, 1, 1000000, "Wealth", "Делитель состояния";
        extra: i64 = 50, 1, 1000000, "Extra", "Добавка к стоимости карты";
        bribe: i32 = 59, 0, 100, "Bribe", "Предельное отношение для взятки";
        step: f64 = 0.04, 0.0, 1.0, "Step", "Надбавка за пункт";
        cap: f64 = 5.0, 1.0, 100.0, "Cap", "Максимальный множитель";
        capital: i32 = 100, 1, 10000, "Capital", "Делитель капитала";
        home: i32 = 100, 0, 100, "Home", "Отношение к взяткодателю";
        neighbour: i32 = 20, 0, 100, "Neighbour", "Отношение соседей";
        charm: f64 = 0.2, 0.0, 10.0, "Charm", "Вклад обаяния";
        hostile: i32 = 10, 0, 100, "Hostile", "Враждебность";
        tech_min: f64 = 2.0, 0.0, 10.0, "TechMin", "Техника для простых заданий";
        tech_max: f64 = 7.0, 0.0, 10.0, "TechMax", "Техника для сложных заданий";
        gain: f64 = 71.0, 0.0, 10000000.0, "Gain", "Рост сложности";
        base: f64 = 30.0, 0.0, 10000000.0, "Base", "Базовая сложность";
        min_relation: i32 = 10, 0, 100, "MinRelation", "Порог планеты";
        hard: f64 = 50.0, 0.0, 99.0, "Hard", "Начало роста платы";
        allowance: i64 = 50000, 1, 1000000, "Allowance", "Запас денег";
        limit: i64 = 1000000000, 1, 2000000000, "Limit", "Лимит отдельного запуска";
        friendly: i32 = 20, 0, 100, "Friendly", "Отношение после победы";
        pirates: usize = 3, 1, 100, "Pirates", "Число пиратов для защиты системы";
        hunting: usize = 2, 1, 100, "Hunting", "Число пиратов при погоне";
        candidates: usize = 20, 1, 100, "Candidates", "Верхний индекс списка целей";
        jump: i64 = 6, 1, 1000000, "Jump", "Остаток перелёта в днях";
        hull: f64 = 0.6, 0.0, 1.0, "Hull", "Минимальная прочность сопровождаемого";
        guard: i32 = 10, 0, 100, "Guard", "Отношение планеты к сопровождаемому";
        first: i32 = 665, 0, 10000, "First", "Первый день проверки устранения";
        healthy: f64 = 1.5, 0.001, 1000.0, "Healthy", "Делитель прочности цели";
        salt_period: i32 = 10, 1, 10000, "SaltPeriod", "Сдвиг даты выбора цели";
        lucky: f64 = 0.99, 0.0, 1.0, "Lucky", "Исключение по зерну";
        ranger: i32 = 30, 0, 100, "Ranger", "Отношение к рейнджеру";
        other: i32 = 60, 0, 100, "Other", "Отношение к остальным";
        light: i64 = 2, 1, 1000000, "Light", "Делитель веса";
        heavy: f64 = 2.0, 0.001, 1000.0, "Heavy", "Множитель веса";
        points: i32 = 500, 0, 10000, "Points", "Очки текстового квеста";
    }
}

parameters! {
    Success {
        near2: f64 = 25.0, 0.0, 10000000.0, "Near2", "Квадрат расстояния Террона";
        war_div: i32 = 2, 1, 10000, "WarDiv", "Делитель военного счёта";
        tech_loss: i32 = 2, 0, 10000, "TechLoss", "Потеря уровня техники";
        weight: u32 = 3, 0, 1000000, "Weight", "Вес Бертора";
        boss: u32 = 10, 0, 1000000, "Boss", "Вес босса";
        capital: f64 = 1000.0, 0.001, 1000.0, "Capital", "Делитель капитала";
        coalition: i32 = 100, 0, 100, "Coalition", "Отношение коалиции";
        pirates: i32 = 10, 0, 100, "Pirates", "Отношение пиратов";
        activity: u16 = 8, 1, 100, "Activity", "Ограничение активности";
        top: usize = 2, 1, 100, "Top", "Знаменатель верхней части рейтинга";
        trading_min: f64 = 10.0, 0.0, 10000000.0, "TradingMin", "Начальный опыт";
        trading_max: f64 = 100.0, 0.0, 10000000.0, "TradingMax", "Конечный опыт";
        mark: f64 = 1.5, 0.0, 10.0, "Mark", "Торговая отметка";
        advance: u8 = 2, 1, 5, "Advance", "Прирост известности";
        fame: u8 = 60, 0, 100, "Fame", "Порог карьеры";
        boost: u8 = 2, 1, 10, "Boost", "Делитель прибавки";
        goods_min: i32 = 100, 1, 10000, "GoodsMin", "Нижняя торговая награда";
        goods_max: i32 = 250, 1, 10000, "GoodsMax", "Верхняя торговая награда";
        other_min: i32 = 250, 1, 10000, "OtherMin", "Нижняя прочая награда";
        other_max: i32 = 1000, 1, 10000, "OtherMax", "Верхняя прочая награда";
        fade: u8 = 2, 1, 100, "Fade", "Уменьшение известности";
        step: u32 = 50, 0, 1000000, "Step", "Прибавка сложности";
        base: u32 = 50, 0, 1000000, "Base", "База сложности";
        sprint: f64 = 7.0, 0.001, 1000.0, "Sprint", "Граница короткой игры";
        exponent: f64 = 1.3, 0.0, 10.0, "Exponent", "Степень срока";
        baron: u8 = 7, 1, 10, "Baron", "Пиратское звание";
        pirate: f64 = 0.75, 0.0, 1.0, "Pirate", "Доля очков пирата";
        incomplete: u64 = 2, 1, 100, "Incomplete", "Делитель неполной победы";
        champion: u64 = 50000, 1, 100000000, "Champion", "Порог чемпиона";
        long_score: u64 = 20000, 1, 100000000, "LongScore", "Порог долгой игры";
        long_day: i32 = 36800, 1, 10000000, "LongDay", "День долгой игры";
        nodes: i32 = 25000, 1, 10000000, "Nodes", "Число узлов";
        followers: usize = 6, 1, 100, "Followers", "Число напарников";
        science: u32 = 3, 0, 1000000, "Science", "Научные работы";
        sun: u32 = 40, 0, 1000000, "Sun", "Топливо от звезды";
        hate: i32 = 10, 0, 100, "Hate", "Вражда планет";
        money: u32 = 10000000, 0, 1000000000, "Money", "Состояние";
        speed: f64 = 2300.0, 0.0, 10000000.0, "Speed", "Скорость";
        rating: u32 = 300, 0, 1000000, "Rating", "Начало учёта рейтинга";
        drones: usize = 10, 1, 100, "Drones", "Число дронов";
    }
}

parameters! {
    StationService {
        blazer: f64 = 1.2, 0.0, 10.0, "Blazer", "Цена первой серии";
        keller: f64 = 1.1, 0.0, 10.0, "Keller", "Цена второй серии";
        terron: f64 = 1.3, 0.0, 10.0, "Terron", "Цена третьей серии";
        min_price: i64 = 1000, 1, 1000000, "MinPrice", "Минимальная цена";
        extra: f64 = 0.1, 0.0, 10.0, "Extra", "Доплата за заряд";
        cap: f64 = 100000000.0, 1.0, 1000000000.0, "Cap", "Предел цены";
        recent: i64 = 365, 1, 1000000, "Recent", "Срок наценки";
        increase: f64 = 1.5, 0.001, 1000.0, "Increase", "Коэффициент цены";
        begins: u32 = 2000, 0, 1000000, "Begins", "Начало предложений";
        timer: u32 = 11, 1, 10000, "Timer", "Разброс периода";
        every: u32 = 20, 1, 10000, "Every", "Период";
        until: u32 = 4000, 0, 1000000, "Until", "День постоянной доступности";
        price: f64 = 100000.0, 0.0, 10000000.0, "Price", "Базовая цена";
        half: i64 = 2, 1, 1000000, "Half", "Делитель скидки";
        friend: u8 = 45, 0, 100, "Friend", "Порог друзей";
        enemy: u8 = 20, 0, 100, "Enemy", "Порог противников";
        discount: f64 = 1.3, 1.01, 100.0, "Discount", "Делитель скидки";
        threshold: i64 = 10, 1, 1000000, "Threshold", "Делитель богатства";
        activity: u8 = 4, 0, 100, "Activity", "Активность после ремонта";
        batch: i32 = 250, 1, 10000, "Batch", "Лимит партии";
        nodes: f64 = 30.0, 0.0, 10000000.0, "Nodes", "Стоимость партии";
        seller: u8 = 4, 0, 100, "Seller", "Активность при выкупе";
        value: i64 = 10, 1, 1000000, "Value", "Стоимость единицы";
        memory: i64 = 365, 1, 1000000, "Memory", "Давность смены гражданства";
        nation: f64 = 1.5, 1.0, 2.0, "Nation", "Повторная смена гражданства";
        pirate: u8 = 8, 0, 100, "Pirate", "Пиратская активность";
        hostile: u8 = 45, 0, 100, "Hostile", "Отношение пиратов";
        friendly: u8 = 70, 0, 100, "Friendly", "Отношение коалиции";
        tech_min: f64 = 2.0, 0.0, 10.0, "TechMin", "Начальная ступень";
        tech_max: f64 = 7.0, 0.0, 10.0, "TechMax", "Конечная ступень";
        size_min: f64 = 500.0, 0.0, 10000000.0, "SizeMin", "Начальный размер";
        size_max: f64 = 3000.0, 0.0, 10000000.0, "SizeMax", "Конечный размер";
        delay: f64 = 365.0, 0.0, 10000000.0, "Delay", "Срок повторной выдачи";
        selection: u32 = 65, 1, 1000, "Selection", "Смена программы";
        count: u32 = 35, 1, 1000, "Count", "Смена количества";
        radio_min: i32 = 12, 1, 10000, "RadioMin", "Меньший запас связи";
        radio_max: i32 = 20, 1, 10000, "RadioMax", "Больший запас связи";
        programs: i32 = 3, 1, 10000, "Programs", "Запас программ";
        operation: f64 = 80.0, 0.001, 1000.0, "Operation", "Период операции";
        initial: f64 = 7.7, 0.001, 1000.0, "Initial", "Начальная стоимость";
        decrease: f64 = 6.7, 0.001, 1000.0, "Decrease", "Снижение цены операции";
        first_race: i32 = 25, 0, 100, "FirstRace", "Отношение расы 0";
        other: i32 = 15, 0, 100, "Other", "Отношение прочих рас";
        second_race: i32 = 5, 0, 100, "SecondRace", "Отношение расы 1";
        license: i32 = 365, 1, 10000, "License", "Срок лицензии";
        renewal: i32 = 304, 0, 10000, "Renewal", "Порог продления";
        age: i32 = 45, 0, 10000, "Age", "Возраст базы для переброски";
        rank: u8 = 2, 0, 7, "Rank", "Звание для переброски";
        credit: f64 = 0.5, 0.0, 10.0, "Credit", "Кредит переброски";
        travel: f64 = 0.1, 0.0, 10.0, "Travel", "Множитель расстояния";
        minimum: i64 = 2, 1, 1000000, "Minimum", "Минимальный перелёт";
        days: f64 = 0.75, 0.0, 10.0, "Days", "Множитель времени";
        capital: f64 = 600.0, 0.001, 1000.0, "Capital", "Делитель кредита";
        exempt: u8 = 7, 0, 7, "Exempt", "Звание без проверки кредита";
        remainder: f64 = 0.85, 0.0, 1.0, "Remainder", "Остаток кредита";
        period: u32 = 31, 1, 10000, "Period", "Период выбора звезды";
        attempts: usize = 4, 1, 100, "Attempts", "Число попыток";
        spread: f64 = 1600.0, 1.0, 1000000.0, "Spread", "Квадрат базовой дальности";
        age_div: i32 = 2, 1, 10000, "AgeDiv", "Делитель возраста";
        experience: f64 = 0.001, 0.0, 1.0, "Experience", "Опыт за лицензию";
        reduction: i32 = 1000, 0, 10000, "Reduction", "Снижение кредита";
        boundary: i32 = 20000, 1, 100000000, "Boundary", "Порог большого кредита";
        keep: f64 = 0.95, 0.0, 1.0, "Keep", "Сохранение большого кредита";
        hand: f64 = 0.9, 0.0, 1.0, "Hand", "Доля выкупа";
        budget: i64 = 100000000, 1, 1000000000, "Budget", "Предел денег лицензии";
    }
}

parameters! {
    Projectiles {
        foe: i32 = 10, 0, 100, "Foe", "Враждебная цель";
        flagship: f64 = 1.5, 0.0, 10.0, "Flagship", "Вес близости для флагмана";
        dominator: i32 = 50, 0, 100, "Dominator", "Отношение доминатора";
        station: f64 = 0.7, 0.0, 1.0, "Station", "Шанс огня станции";
        rock2: f64 = 1000000.0, 0.0, 10000000.0, "Rock2", "Квадрат дальности астероида";
        worn: f64 = 0.9, 0.0, 1.0, "Worn", "Износ станции";
        defend: f64 = 0.9, 0.0, 1.0, "Defend", "Шанс защиты станции";
        army: f64 = 1.5, 0.0, 10.0, "Army", "Военный порог мусора";
        trash: f64 = 2.0, 0.0, 10.0, "Trash", "Порог мусора транспорта";
        relation: i32 = 30, 0, 100, "Relation", "Отношение к игроку";
        close: f64 = 600.0, 0.0, 10000000.0, "Close", "Ближняя дистанция";
        near_chance: f64 = 0.2, 0.0, 1.0, "NearChance", "Ближний шанс";
        distant: f64 = 800.0, 0.0, 10000000.0, "Distant", "Дальняя дистанция";
        far_chance: f64 = 0.1, 0.0, 1.0, "FarChance", "Дальний шанс";
        safe: f64 = 200.0, 0.0, 10000000.0, "Safe", "Минимальная дистанция";
        ally: i32 = 10, 0, 100, "Ally", "Порог дружественного огня";
        extra: f64 = 200.0, 0.0, 10000000.0, "Extra", "Запас при пуске";
        div: f64 = 10.0, 0.001, 1000.0, "Div", "Делитель скорости";
        start: f64 = 100.0, 0.0, 10000000.0, "Start", "Прибавка в начале";
        minimum: f64 = 200.0, 0.0, 10000000.0, "Minimum", "Минимальная скорость старта";
        offset: f64 = 8.0, 0.0, 10000000.0, "Offset", "Отступ";
        hostile: i32 = 10, 0, 100, "Hostile", "Порог вражды";
        core: f64 = 0.7, 0.0, 10.0, "Core", "Радиус ядра";
        follow: i32 = 200, 1, 10000, "Follow", "Длительность следования";
        turn: f64 = 3.0, 0.0, 100.0, "Turn", "Поворот за шаг";
        speed: f64 = 10.0, 0.001, 1000.0, "Speed", "Изменение скорости";
        small: f64 = 10.0, 0.0, 10000000.0, "Small", "Радиус малой цели";
        ship: f64 = 20.0, 0.0, 10000000.0, "Ship", "Радиус корабля";
        life: i32 = 1000, 1, 10000, "Life", "Предельный срок";
        search: f64 = 700.0, 0.0, 10000000.0, "Search", "Радиус поиска";
        splash: f64 = 100.0, 0.0, 10000000.0, "Splash", "Радиус действия торпеды";
        triple: usize = 3, 1, 15, "Triple", "Первый залп";
        five: usize = 5, 1, 15, "Five", "Второй залп";
        arc: f64 = 60.0, 0.0, 10000000.0, "Arc", "Разлёт";
        shift: f64 = 3.0, 0.001, 1000.0, "Shift", "Сдвиг делителя угла";
        cut: f64 = 0.1, 0.0, 10.0, "Cut", "Поправка за номер";
        initial: f64 = 0.1, 0.0, 10.0, "Initial", "Начальная поправка";
        limit: f64 = 0.5, 0.0, 10.0, "Limit", "Предел поправки";
        short: f64 = 40.0, 0.001, 1000.0, "Short", "Большой делитель пролёта";
        long: f64 = 10.0, 0.001, 1000.0, "Long", "Малый делитель пролёта";
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Decay {
    pub hull: [f64; 7],
    pub slow: [f64; 7],
    pub reference: f64,
    pub weight: f64,
    pub shock: f64,
    pub shock_base: f64,
    pub acid_droid: f64,
    pub acid: f64,
    pub boost: f64,
    pub boost_base: f64,
    pub block: f64,
    pub block_base: f64,
    pub dominator: f64,
    /// Спад шока от артефакта корпуса и кислоты от артефакта-дроида: множитель на каждый…
    pub artifact: f64,
    /// …и прибавка к нему у усиленного.
    pub amplified: f64,
}
impl Default for Decay {
    fn default() -> Self {
        Self {
            hull: crate::effects::HULL_SHARE,
            slow: crate::effects::SLOW,
            reference: 2.0,
            weight: 0.5,
            shock: 0.1,
            shock_base: 5.0,
            acid_droid: 0.4,
            acid: 0.2,
            boost: 0.05,
            boost_base: 0.5,
            block: 0.01,
            block_base: 25.0,
            dominator: 2.0,
            artifact: 1.5,
            amplified: 0.5,
        }
    }
}
impl Decay {
    fn visit(&mut self, f: &mut Fields) -> Result<(), String> {
        f.group("Decay");
        for (i0, x) in self.hull.iter_mut().enumerate() {
            f.key(&format!("Hull{i0}"), x, 0.0, 1.0, "Влияние корпуса")?;
        }
        for (i0, x) in self.slow.iter_mut().enumerate() {
            f.key(&format!("Slow{i0}"), x, 0.0, 1.0, "Насыщение эффекта")?;
        }
        f.key(
            "Reference",
            &mut self.reference,
            0.1,
            10.0,
            "Опорный размер корпуса",
        )?;

        f.key("Weight", &mut self.weight, 0.0, 0.99, "Влияние размера")?;

        f.key(
            "Shock",
            &mut self.shock,
            0.0,
            1.0,
            "Доля спада шока и магнита",
        )?;

        f.key(
            "ShockBase",
            &mut self.shock_base,
            0.0,
            100.0,
            "Постоянный спад шока и магнита",
        )?;

        f.key(
            "AcidDroid",
            &mut self.acid_droid,
            0.0,
            10.0,
            "Спад кислоты при дроиде",
        )?;

        f.key("Acid", &mut self.acid, 0.0, 10.0, "Спад кислоты")?;

        f.key("Boost", &mut self.boost, 0.0, 1.0, "Доля спада усиления")?;

        f.key(
            "BoostBase",
            &mut self.boost_base,
            0.0,
            100.0,
            "Постоянный спад усиления",
        )?;

        f.key(
            "Block",
            &mut self.block,
            0.0,
            1.0,
            "Доля спада запрета ремонта",
        )?;

        f.key(
            "BlockBase",
            &mut self.block_base,
            0.0,
            100.0,
            "Постоянный спад запрета ремонта",
        )?;

        f.key(
            "Dominator",
            &mut self.dominator,
            0.0,
            10.0,
            "Поправка доминатора",
        )?;

        f.key(
            "Artifact",
            &mut self.artifact,
            0.0,
            10.0,
            "Множитель спада шока и кислоты за артефакт",
        )?;

        f.key(
            "Amplified",
            &mut self.amplified,
            0.0,
            10.0,
            "Прибавка усиленного артефакта к спаду",
        )?;

        Ok(())
    }
}

parameters! {
    Stores {
        weight: f64 = 0.25, 0.0, 1.0, "Weight", "Доля корпуса";
        installed: f64 = 10.0, 0.001, 1000.0, "Installed", "Вес установленного предмета";
        radius: f64 = 100.0, 0.0, 10000000.0, "Radius", "Радиус выпуска";
        alone: u16 = 100, 0, 10000, "Alone", "Начальный счётчик дней";
        arrived2: f64 = 25.0, 0.0, 10000000.0, "Arrived2", "Расстояние до цели в квадрате";
        duration: f64 = 50.0, 0.0, 10000000.0, "Duration", "Дальность поиска в сутках";
        deliver2: f64 = 10000.0, 0.0, 10000000.0, "Deliver2", "Квадрат дальности передачи";
        landing: i32 = 30, 0, 100, "Landing", "Отношение для посадки";
        size: i32 = 10, 1, 10000, "Size", "Размер в сложенном виде";
        low: f64 = 2.0, 0.0, 10.0, "Low", "Нижняя ступень боезапаса";
        high: f64 = 7.0, 0.0, 10.0, "High", "Верхняя ступень боезапаса";
        initial_cost: f64 = 10.0, 0.0, 10000000.0, "InitialCost", "Нижняя цена боезапаса";
        final_cost: f64 = 100.0, 0.0, 10000000.0, "FinalCost", "Верхняя цена боезапаса";
        relation: i32 = 30, 0, 100, "Relation", "Отказ по отношению";
        charge: i32 = 100, 1, 10000, "Charge", "Минимальный заряд маяка";
        memory: i64 = 90, 0, 1000000, "Memory", "Память о предыдущем вызове";
        wait: i64 = 30, 0, 1000000, "Wait", "Начало штрафа";
        any_penalty: i32 = 1, 0, 100, "AnyPenalty", "Штраф маяка в любой системе";
        penalty: i32 = 5, 0, 100, "Penalty", "Штраф маяка";
        maximum: f64 = 1000.0, 0.0, 10000000.0, "Maximum", "Полный заряд";
        scale: f64 = 3.0, 0.001, 1000.0, "Scale", "Полная сила";
        strong: f64 = 2.0, 0.001, 1000.0, "Strong", "Порог сильного сигнала";
        chance: f64 = 0.8, 0.0, 1.0, "Chance", "Порог броска";
        reduce_min: i32 = 2, 1, 10000, "ReduceMin", "Минимальное уменьшение";
        reduce_max: i32 = 5, 1, 10000, "ReduceMax", "Максимальное уменьшение";
        limit_min: i32 = 10, 1, 10000, "LimitMin", "Нижняя граница силы";
        limit_max: i32 = 12, 1, 10000, "LimitMax", "Верхняя граница силы";
        power: f64 = 8.0, 0.0, 10000000.0, "Power", "Базовая сила";
        star: f64 = 100.0, 0.0, 10000000.0, "Star", "Отступ от звезды";
        ship: f64 = 200.0, 0.0, 10000000.0, "Ship", "Отступ от корабля";
        min2: f64 = 400.0, 0.0, 10000000.0, "Min2", "Ближняя граница в квадрате";
        max2: f64 = 2500.0, 0.0, 10000000.0, "Max2", "Дальняя граница в квадрате";
        replace: i32 = 50, 0, 100, "Replace", "Замена цели";
        stop: i32 = 20, 0, 100, "Stop", "Остановка поиска";
        distance: u32 = 1000, 0, 1000000, "Distance", "Дальность выхода";
        spread: u32 = 1001, 1, 100000, "Spread", "Разброс выхода";
        nodes: i32 = 100, 1, 10000, "Nodes", "Цена усиления";
        boost: f64 = 20.0, 0.0, 10000000.0, "Boost", "Сила усиления";
        near: f64 = 400.0, 0.0, 10000000.0, "Near", "Дальность помощи";
        tech_min: f64 = 2.0, 0.0, 10.0, "TechMin", "Начальная техника";
        cost: f64 = 5.0, 0.001, 1000.0, "Cost", "Начальная стоимость";
        tech_max: f64 = 8.0, 0.0, 10.0, "TechMax", "Конечная техника";
        refuse: usize = 2, 0, 5, "Refuse", "Отказ по отношению";
        hull_div: f64 = 10.0, 0.001, 1000.0, "HullDiv", "Делитель недостающей прочности";
        hull_rate: f64 = 0.002, 0.0, 1.0, "HullRate", "Доплата за корпус";
        repair: f64 = 90.0, 0.0, 100.0, "Repair", "Порог починки";
        nano_limit: f64 = 60.0, 0.0, 100.0, "NanoLimit", "Наибольшее состояние предмета, который чинят нанороботы";
        nano: f64 = 5.0, 0.0, 100.0, "Nano", "Починка нанороботом за сутки до деления на прочность владельца";
        scrap: f64 = 1.5, 0.001, 1000.0, "Scrap", "Цена остатков";
        flag_scrap: f64 = 2.0, 0.001, 1000.0, "FlagScrap", "Множитель цены останков, поднятых флагманом";
    }
}

parameters! {
    Scenarios {
        tank: f64 = 0.2, 0.0, 1.0, "Tank", "Вероятность роста бака";
        tank_twice: f64 = 0.1, 0.0, 1.0, "TankTwice", "Вероятность повторного роста";
        double: i32 = 2, 1, 8, "Double", "Множитель запаса";
        quantum: i32 = 5, 1, 10000, "Quantum", "Шаг запаса";
        fuel: i32 = 10, 1, 10000, "Fuel", "Стоимость топлива";
        span: u32 = 90001, 1, 90001, "Span", "Разброс состояния в тысячных";
        condition: u32 = 10001, 0, 10001, "Condition", "Минимум состояния в тысячных";
        count: u32 = 5, 1, 1000, "Count", "Разброс количества находки";
        price: u32 = 4, 1, 1000, "Price", "Разброс делителя цены";
        price_add: u32 = 2, 1, 1000, "PriceAdd", "База делителя цены";
        goods_min: f64 = 0.9, 0.001, 1000.0, "GoodsMin", "Минимум цены товара";
        goods_max: f64 = 1.1, 0.001, 1000.0, "GoodsMax", "Максимум цены товара";
        stock: i32 = 10, 1, 10000, "Stock", "Делитель запаса";
        sale: f64 = 0.98, 0.0, 1.0, "Sale", "Цена скупки";
        level_one: u8 = 20, 0, 100, "LevelOne", "Отношение уровня 1";
        level_two: u8 = 45, 0, 100, "LevelTwo", "Отношение уровня 2";
        level_three: u8 = 70, 0, 100, "LevelThree", "Отношение уровня 3";
        level_four: u8 = 90, 0, 100, "LevelFour", "Отношение уровня 4";
        fallback: u8 = 5, 0, 100, "Fallback", "Отношение остальных уровней";
        detour: f64 = 10.0, 0.001, 1000.0, "Detour", "Базовый крюк пути";
        random: i32 = 500, 0, 10000, "Random", "Разброс цены артефакта";
        slope: f64 = 0.5, 0.0, 10.0, "Slope", "Рост цены от техники";
        threshold: f64 = 4., 0.0, 10.0, "Threshold", "Начало роста цены";
        cost: f64 = 0.85, 0.0, 10.0, "Cost", "Базовая стоимость артефакта";
        difficulty: f64 = 0.15, 0.0, 10.0, "Difficulty", "Влияние сложности";
        down: i32 = 50, 0, 10000, "Down", "Снижение цены";
        up: i32 = 100, 0, 10000, "Up", "Повышение цены";
        mass: f64 = 0.5, 0.0, 10.0, "Mass", "Множитель массы артефакта";
        added: i32 = 7, 0, 10000, "Added", "Прибавка к массе артефакта";
        delta: i32 = 40, 0, 100, "Delta", "Допуск приоритета";
        trials: i32 = 101, 1, 10000, "Trials", "Пробы особого модуля";
        unit: i32 = 10, 1, 10000, "Unit", "Цена единицы топлива";
        mode_one: f64 = 3.0, 0.001, 1000.0, "ModeOne", "Преследование режима 1";
        mode_three: f64 = 2.0, 0.001, 1000.0, "ModeThree", "Преследование режима 3";
        mode_four: f64 = 0.5, 0.001, 1000.0, "ModeFour", "Преследование режима 4";
        flee: f64 = 0.9, 0.0, 10.0, "Flee", "Порог бегства";
        size: i64 = 20, 1, 1000000, "Size", "Типовой размер особого предмета";
        hull_size: i64 = 250, 1, 1000000, "HullSize", "Вес корпуса CreateEquipmentWithSpecial без чисел";
        capital: u32 = 600000, 0, 100000000, "Capital", "Капитал торговца";
        tech_min: f64 = 3.0, 0.0, 10.0, "TechMin", "Нижняя техника модуля";
        tech_max: f64 = 7.0, 0.0, 10.0, "TechMax", "Верхняя техника модуля";
        priority: f64 = 70.0, 0.0, 100.0, "Priority", "Базовый приоритет";
        attempts: i32 = 51, 1, 10000, "Attempts", "Число попыток";
        step: i32 = 10, 1, 10000, "Step", "Попыток на шаг";
        low_step: i32 = 5, 0, 100, "LowStep", "Сдвиг нижнего порога";
        upper: i32 = 40, 0, 100, "Upper", "Верхний порог";
        upper_step: i32 = 20, 0, 100, "UpperStep", "Сдвиг верхнего порога";
        dom_level: f64 = 5.0, 1.0, 7.0, "DomLevel", "Верхний уровень доминатора";
    }
}

parameters! {
    Founding {
        trades: i64 = 5, 1, 1000000, "Trades", "Первое предательство транспорта";
        trades_mul: i64 = 5, 1, 10, "TradesMul", "Множитель транспорта";
        army: i64 = 3, 1, 1000000, "Army", "Первое предательство военного";
        army_mul: i64 = 3, 1, 10, "ArmyMul", "Множитель военного";
        ranger: i64 = 2, 1, 1000000, "Ranger", "Первое предательство рейнджера";
        ranger_mul: i64 = 4, 1, 10, "RangerMul", "Множитель рейнджера";
        number: usize = 8, 1, 10, "Number", "Число ступеней";
        relation_div: f64 = 2.0, 0.001, 1000.0, "RelationDiv", "Делитель отношения планеты";
        safe: f64 = 250.0, 0.0, 10000000.0, "Safe", "Отступ от зоны жара";
        radius: f64 = 100.0, 0.0, 10000000.0, "Radius", "Начальный радиус разброса";
        scatter: u32 = 101, 1, 10000, "Scatter", "Разброс радиуса";
        minimum: usize = 8, 1, 100, "Minimum", "Минимум доминаторов";
        maximum: usize = 10, 1, 100, "Maximum", "Максимум доминаторов";
        rangers: f64 = 1.2, 0.001, 1000.0, "Rangers", "Порог рейнджеров";
        hull: i32 = 500, 1, 10000, "Hull", "Размер корпуса";
        engine: i32 = 40, 1, 10000, "Engine", "Размер двигателя";
        speed: i32 = 400, 1, 10000, "Speed", "Скорость двигателя";
        tank: i32 = 20, 1, 10000, "Tank", "Размер бака";
        capacity: u8 = 100, 1, 255, "Capacity", "Вместимость бака";
        distance: f64 = 60.0, 0.0, 10000000.0, "Distance", "Смещение при входе";
        step: f64 = 25.0, 0.0, 10000000.0, "Step", "Шаг смещения";
        slots: u32 = 8, 1, 128, "Slots", "Период смещения";
        investment: i32 = 150, 0, 10000, "Investment", "Дата инвестиций";
        war: u32 = 150, 0, 1000000, "War", "Дата военной операции";
        immunity: u8 = 50, 0, 100, "Immunity", "Начальный иммунитет";
        dock: i32 = 10, 0, 100, "Dock", "Порог стыковки";
    }
}

parameters! {
    Deployment {
        steps: f64 = 5.0, 2.0, 8.0, "Steps", "Шкала оружия";
        gift_min: f64 = 3.0, 1.0, 8.0, "GiftMin", "Минимальный уровень подарка";
        gift_max: f64 = 8.0, 1.0, 8.0, "GiftMax", "Максимальный уровень подарка";
        above: i32 = 2, 0, 7, "Above", "Опережение по технологии";
        amplifier: u8 = 7, 1, 7, "Amplifier", "Звание усилителя";
        module: i32 = 15, 0, 100, "Module", "Верхний приоритет модуля";
        gift_period: u32 = 50, 1, 1000, "GiftPeriod", "Период выбора подарка";
        gift_type: u32 = 33, 1, 1000, "GiftType", "Период смены вида";
        term7: i32 = 10, 1, 10000, "Term7", "Срок программы 7";
        term8: i32 = 23, 1, 10000, "Term8", "Срок программы 8";
        term9: i32 = 7, 1, 10000, "Term9", "Срок программы 9";
        dropped: i32 = 3, 1, 10000, "Dropped", "Максимум выброса";
        unit: i32 = 12, 1, 10000, "Unit", "Делитель капитала";
        tries: i32 = 100, 1, 10000, "Tries", "Попытки сброса";
        cheap: f64 = 1000.0, 0.0, 10000000.0, "Cheap", "Порог дешёвого предмета";
        base: f64 = 0.3, 0.0, 10.0, "Base", "База оценки";
        first: f64 = 0.3, 0.0, 10.0, "First", "Первый коэффициент оценки";
        second: f64 = 0.15, 0.0, 10.0, "Second", "Второй коэффициент оценки";
        level_min: f64 = 2.0, 0.0, 10.0, "LevelMin", "Низкая техника станции";
        level_max: f64 = 7.0, 0.0, 10.0, "LevelMax", "Высокая техника станции";
        salt: u32 = 100, 0, 1000000, "Salt", "Сдвиг вида станции";
        start_level: i32 = 2, 1, 8, "StartLevel", "Начальный уровень";
        bottom: i32 = 5, 1, 8, "Bottom", "Нижняя ступень броска";
        locations: i32 = 1001, 1, 10000, "Locations", "Попытки выбора места";
        attempts: u32 = 21, 1, 1000, "Attempts", "Попытки выбора вида товара";
        floor: f64 = 10.0, 0.0, 10000000.0, "Floor", "Нижняя цена";
        trade: f64 = 1.2, 0.0, 10.0, "Trade", "Наценка торговой базы";
        cap: f64 = 100000000.0, 10.0, 1000000000.0, "Cap", "Верхняя цена";
        shop_period: i64 = 7, 1, 1000000, "ShopPeriod", "Период лавки базы";
        spread: i32 = 2, 0, 100, "Spread", "Разброс количества";
        items_min: i32 = 10, 1, 10000, "ItemsMin", "Минимум товаров";
        items_max: i32 = 18, 1, 10000, "ItemsMax", "Максимум товаров";
        stock: f64 = 0.7, 0.0, 1.0, "Stock", "Доля заполнения для покупки";
        limit: i32 = 10, 1, 10000, "Limit", "Лимит добавления";
        difference: i32 = 5, 1, 10000, "Difference", "Делитель различия размеров";
        start: u32 = 300, 0, 1000000, "Start", "Начало вылетов";
        period: u32 = 133, 1, 10000, "Period", "Период вылета";
        quota: f64 = 18.0, 0.001, 1000.0, "Quota", "База квоты флагманов";
        warriors: i32 = 3, 1, 10000, "Warriors", "Минимум военных";
        interval: i32 = 7, 1, 10000, "Interval", "Период пересчёта";
        skip: f64 = 0.5, 0.0, 1.0, "Skip", "Пропуск вылета";
        hold: f64 = 0.2, 0.0, 1.0, "Hold", "Удержание цели";
        bases: usize = 2, 1, 100, "Bases", "Минимум баз";
        tech_min: f64 = 2.0, 0.0, 10.0, "TechMin", "Нижняя техника";
        tech_max: f64 = 7.0, 0.0, 10.0, "TechMax", "Верхняя техника";
        need_min: f64 = 30.0, 0.0, 10000000.0, "NeedMin", "Минимальная потребность";
        need_max: f64 = 60.0, 0.0, 10000000.0, "NeedMax", "Максимальная потребность";
        enemies: usize = 5, 1, 100, "Enemies", "Минимум противников";
        cancel: f64 = 0.7, 0.0, 1.0, "Cancel", "Отмена выбора";
        count_min: i32 = 4, 1, 100, "CountMin", "Минимум вылета";
        count_max: i32 = 6, 1, 100, "CountMax", "Максимум вылета";
        funds: i64 = 200, 1, 10000, "Funds", "Процент средств";
        delay_min: i32 = 30, 1, 10000, "DelayMin", "Минимальная задержка";
        delay_max: i32 = 40, 1, 10000, "DelayMax", "Максимальная задержка";
    }
}

parameters! {
    Debris {
        spawn_mass: f32 = 1000000.0, 1.0, 1000000000.0, "SpawnMass", "Начальная масса астероида";
        map: i32 = 15, 0, 100, "Map", "Шанс карты";
        rich: f64 = 15.0, 0.0, 10000000.0, "Rich", "Порог лучшей находки";
        good: f64 = 5.0, 0.0, 10000000.0, "Good", "Порог хорошей находки";
        fair: f64 = 1.0, 0.0, 10000000.0, "Fair", "Порог обычной находки";
        art_base: f64 = 0.5, 0.0, 10.0, "ArtBase", "Базовый вес артефакта";
        art_rate: f64 = 0.5, 0.0, 10.0, "ArtRate", "Вес размера артефакта";
        art_scale: f64 = 10.0, 0.0, 10000000.0, "ArtScale", "Коэффициент артефакта";
        price: f64 = 2.5e-5, 0.0, 1.0, "Price", "Вес цены оборудования";
        module: f64 = 121.0, 0.0, 10000000.0, "Module", "Вес модуля";
        priority: i32 = 20, 1, 10000, "Priority", "Сдвиг приоритета";
        special: f64 = 10.0, 0.0, 10000000.0, "Special", "Вес особого предмета";
        fallback: f64 = 0.001, 0.0, 10.0, "Fallback", "Вес прочего предмета";
        idle: f64 = 0.1, 0.0, 10.0, "Idle", "Износ без исследования";
        offset: f64 = 2800.0, 0.0, 10000000.0, "Offset", "Сдвиг начального радиуса";
        spread: i32 = 1000, 0, 10000, "Spread", "Разброс радиуса";
        edge: f64 = 50.0, 0.0, 10000000.0, "Edge", "Отступ от края";
        edge_spread: i32 = 100, 0, 10000, "EdgeSpread", "Разброс у края";
        speed: f64 = 7000.0, 0.0, 10000000.0, "Speed", "Начальная скорость";
        random: i32 = 3000, 0, 10000, "Random", "Разброс скорости";
        angle: i32 = 25, 0, 180, "Angle", "Начальный угол";
        turn: i32 = 10, 0, 180, "Turn", "Разброс угла";
        mineral_min: i32 = 20, 1, 10000, "MineralMin", "Минимум минералов";
        mineral_max: i32 = 99, 1, 10000, "MineralMax", "Максимум минералов";
    }
}

parameters! {
    Swarm {
        reduce: f64 = 0.5, 0.0, 10.0, "Reduce", "Снижение износа";
        engine: f64 = 15.0, 0.001, 1000.0, "Engine", "Износ двигателя";
        skill_wear: f64 = 0.2, 0.0, 10.0, "SkillWear", "Влияние навыка на износ";
        wear: f64 = 2.0, 0.001, 1000.0, "Wear", "Множитель износа";
        block: f64 = 0.01, 0.0, 1.0, "Block", "Порог блокировки";
        speed: f64 = 0.1, 0.001, 1000.0, "Speed", "Минимальная скорость захвата";
        jitter: u32 = 201, 1, 1000, "Jitter", "Разброс смещения";
        offset: u32 = 101, 0, 1000000, "Offset", "Начальное смещение";
        scale: f64 = 1000.0, 0.001, 1000.0, "Scale", "Масштаб смещения";
        near: f64 = 5.0, 0.001, 1000.0, "Near", "Радиус завершения";
        pull: f64 = 2.5, 0.001, 1000.0, "Pull", "Коэффициент тяги";
        edge: f64 = 2.0, 0.001, 1000.0, "Edge", "Конечная тяга";
        pad: f64 = 100.0, 0.0, 10000000.0, "Pad", "Отступ от безопасной зоны";
        margin: f64 = 200.0, 0.0, 10000000.0, "Margin", "Отступ от флагмана";
        exit_min: i32 = 1000, 1, 10000, "ExitMin", "Ближний выход";
        exit_max: i32 = 2000, 1, 10000, "ExitMax", "Дальний выход";
        age: i32 = 190, 1, 10000, "Age", "Возраст дыры";
        switch: i32 = 10, 0, 10000, "Switch", "Цена переключения щитов";
        hole: i32 = 600, 0, 10000, "Hole", "Цена дыры";
        range: f64 = 1000.0, 0.0, 10000000.0, "Range", "Радиус цели";
        pass: i32 = 3, 0, 10000, "Pass", "Цена прохода";
        launch: i32 = 5, 0, 10000, "Launch", "Стоимость запуска за проход";
        base: i32 = 5, 0, 10000, "Base", "Базовая цена запуска";
        tech: f64 = 6.0, 0.001, 1000.0, "Tech", "Шкала технологии";
        power: f64 = 2.0, 0.001, 1000.0, "Power", "Максимальный множитель";
        damage: i32 = 25, 1, 10000, "Damage", "Урон перехватчиков";
        divide: i32 = 2, 1, 10000, "Divide", "Делитель урона";
        charge: f64 = 10.0, 0.0, 10000000.0, "Charge", "Заряд энергии";
        foe: i32 = 10, 0, 100, "Foe", "Порог вражды";
        skill: f64 = 6.0, 0.001, 1000.0, "Skill", "Шкала маневренности";
        high: f64 = 1.5, 0.001, 1000.0, "High", "Верхний множитель";
        low: f64 = 0.5, 0.001, 1000.0, "Low", "Нижний множитель";
        weight: f64 = 50.0, 0.0, 10000000.0, "Weight", "Вес стратегии";
        pass_min: u8 = 2, 1, 100, "PassMin", "Минимум проходов";
        pass_max: u8 = 10, 1, 100, "PassMax", "Максимум проходов";
        normal: u8 = 5, 1, 100, "Normal", "Обычное число проходов";
    }
}

parameters! {
    Desk {
        good: usize = 30, 0, 100, "Good", "Процент лучших";
        normal: usize = 66, 0, 100, "Normal", "Процент обычных";
        ratio: i64 = 3, 1, 1000000, "Ratio", "Отношение сил для отчёта";
        extra: i64 = 2, 1, 100, "Extra", "Оплата ненужных частей";
        period: u32 = 10, 1, 10000, "Period", "Период смещения стройки";
        award: i64 = 300000, 1, 100000000, "Award", "Порог достижения для вклада";
        history: i64 = 120, 1, 1000000, "History", "Длительность рассказа базы";
        deposit: i64 = 30, 0, 10000, "Deposit", "Ожидание выдачи вклада";
        capacity: f64 = 20.0, 0.001, 1000.0, "Capacity", "Делитель цены ёмкости";
        repair_gap: i32 = 2, 0, 8, "RepairGap", "Допуск ремонта при улучшении";
        trials: i64 = 50, 1, 1000000, "Trials", "Число попыток выбора модуля";
        priority_low: i32 = 30, 0, 100, "PriorityLow", "Предел низкого приоритета";
        priority_high: i32 = 69, 0, 100, "PriorityHigh", "Предел среднего приоритета";
    }
}

parameters! {
    Voyage {
        shift: u32 = 10, 1, 1000, "Shift", "Период выбора вылета";
        ready: u32 = 10, 1, 1000, "Ready", "Период сообщения о звании";
        station: i32 = 10, 1, 1000, "Station", "Период смещения базы";
        hull_scale: f64 = 500.0, 0.001, 1000.0, "HullScale", "Базовый вес корпуса";
        trials: u32 = 10000, 1, 100000, "Trials", "Попытки выбора программы";
        greeting: i32 = 20, 1, 10000, "Greeting", "Период поздравлений";
        increase: i32 = 5, 1, 100, "Increase", "Шаг увеличения корпуса";
        smuggling: u32 = 50, 1, 100000, "Smuggling", "Порог контрабанды";
        presence: i32 = 90, 1, 10000, "Presence", "Верхняя граница присутствия";
        age: i32 = 11, 1, 10000, "Age", "Возраст дыры после входа";
        hail: u32 = 7, 0, 1000000, "Hail", "Пауза между вызовами";
        friend: i32 = 80, 0, 100, "Friend", "Ответ друга";
        neutral: i32 = 60, 0, 100, "Neutral", "Ответ нейтрального";
        hull: f64 = 0.25, 0.0, 1.0, "Hull", "Доля прочности остановки";
        near_squared: f64 = 19600.0, 0.0, 100000000.0, "NearSquared", "Квадрат расстояния остановки";
        first: f64 = 1.0, 0.0, 100.0, "First", "Переход к первой скорости";
        second: f64 = 2.0, 0.0, 100.0, "Second", "Переход ко второй скорости";
    }
}
