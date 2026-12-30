//! Достижения: 82 ключа в порядке игры и цели `MaxValue`. Общая таблица мира (счётчики
//! партии) и клиента (экран достижений).

/// Порядок достижений, зашитый в игре.
pub const KEYS: [&str; 82] = [
    "AGENT",
    "ARCHEOLOGY",
    "BLACKHEAD",
    "BREZHNEV",
    "BUMMER",
    "CHAMPION",
    "DOLGOZHID",
    "HOLEMAN",
    "ILL",
    "KIBERMAN",
    "MANYFACES",
    "MONEY",
    "NARKOMAN",
    "OLDFAG",
    "PEACELOVER",
    "PIECECREATOR",
    "PRISON",
    "SHIELD",
    "SPEED",
    "SPRINTER",
    "TERMINATOR",
    "MASTER",
    "POSTMAN",
    "HULL",
    "PIRATE",
    "FRY",
    "COALLITION",
    "DEALER",
    "JUMPER",
    "DEFENDER",
    "NEGOCIANT",
    "HATER",
    "CREDITOR",
    "HOLEPEACE",
    "SKILL",
    "GUARD",
    "SCIENCE",
    "IRONMAN",
    "BOMBER",
    "ROCKET",
    "CONTRABAND",
    "ASTEROID",
    "QUEST",
    "KELLERRESEARCH",
    "KELLERDESTROY",
    "BLAZERPROGRAM",
    "BLAZERPIECE",
    "TERRONSTAR",
    "TERRONBATTLE",
    "PIRATESYSTEMS",
    "NODES",
    "RATING",
    "RUINS",
    "PIRATEWIN",
    "BEST",
    "COMMANDOR",
    "BARON",
    "GIRLSQUEST",
    "GIRLSHIRE",
    "SHU",
    "SIDECHANGER",
    "ENERGY",
    "SCRATCHDAMAGE",
    "SPLINTER",
    "EXPLORER",
    "TRANCLUCATORS",
    "SUNFUEL",
    "TERRORIST",
    "COUNTERTERRORIST",
    "BLUEKILLS",
    "GREENKILLS",
    "REDKILLS",
    "BERTORSLAYER",
    "MAPBUILDER",
    "HACKER",
    "DELIVERY",
    "INVESTOR",
    "INSURANCE",
    "PRISONBAIL",
    "ROBBER",
    "WARRIORKILLS",
    "DRAIN",
];

/// Цель `MaxValue`: больше нуля — «с прогрессом», иначе разовое.
pub fn goal(key: &str) -> u32 {
    match key {
        "PRISON" | "POSTMAN" | "PIRATE" | "FRY" => 10,
        "NEGOCIANT" | "SIDECHANGER" => 15,
        "DEFENDER" | "RUINS" => 20,
        "MANYFACES" | "GUARD" | "QUEST" | "TERRORIST" | "COUNTERTERRORIST" | "PRISONBAIL" => 30,
        "CREDITOR" => 3,
        "IRONMAN" => 40,
        "AGENT" | "BERTORSLAYER" | "DELIVERY" => 50,
        "ASTEROID" | "EXPLORER" | "HACKER" | "ROBBER" | "WARRIORKILLS" => 100,
        "ROCKET" => 150,
        "BLACKHEAD" | "CONTRABAND" | "SPLINTER" => 200,
        "ENERGY" => 250,
        "HOLEMAN" | "SHIELD" | "JUMPER" | "BLUEKILLS" | "GREENKILLS" | "REDKILLS" => 500,
        "DRAIN" => 10_000,
        "ARCHEOLOGY" => 30_000,
        "OLDFAG" | "DEALER" => 5_000_000,
        _ => 0,
    }
}

/// Действие с достижением в профиле игрока: засчитать разовое, прибавить (П+), поднять до
/// счётчика партии (П↑).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Op {
    Once,
    Add(u32),
    Max(u32),
}

/// Запись профиля `achievements.dat`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub got: bool,
    /// Секунды Unix (UTC).
    pub date: u32,
    pub value: u32,
}

/// Применить `op` к записи `st` ключа `key` в момент `now`. Итог — (запись изменилась и файл надо писать,
/// достижение получено сейчас — уведомление).
pub fn apply(st: &mut State, key: &str, op: Op, now: u32) -> (bool, bool) {
    let g = goal(key);
    let step = match op {
        Op::Once => {
            if st.got && st.date != 0 {
                return (false, false);
            }
            (st.got, st.date) = (true, now);
            return (true, true);
        }
        Op::Add(n) => n,
        Op::Max(v) if v > st.value => v - st.value,
        Op::Max(_) => return (false, false),
    };
    let step = step.min(g.saturating_sub(st.value));
    if step == 0 || g == 0 || st.got || st.value >= g {
        return (false, false);
    }
    st.value = (st.value + step).min(g);
    let reached = st.value >= g;
    if reached {
        (st.got, st.date) = (true, now);
    }
    (true, reached)
}
