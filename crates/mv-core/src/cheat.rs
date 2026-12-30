use serde::{Deserialize, Serialize};

/// Чит-код: слово и цена в очках читов.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Code {
    pub word: &'static str,
    pub price: i32,
}

const fn c(word: &'static str, price: i32) -> Code {
    Code { word, price }
}

/// Коды по порядку подбора: порядок важен.
pub const CODES: [Code; 62] = [
    c("REPAIR", 40),
    c("KLISSANMAX", 20),
    c("PIRATEMAX", 20),
    c("WARRIORMAX", 20),
    c("KLISSANCALL", 20),
    c("PIRATECALL", 20),
    c("RANGERPOINTS", 150),
    c("NEXTRANK", 90),
    c("COOLWEAPON", 100),
    c("LOWCOSTWEAPON", 20),
    c("BOMB", 60),
    c("ARTEFACT", 40),
    c("MONEY", 40),
    c("DROP", 60),
    c("PACKING", 300),
    c("KLISSANITEM", 160),
    c("WEAPONSTRENGTH", 200),
    c("TENBOMB", 140),
    c("RNDBASE", 30),
    c("MAPSECTOR", 20),
    c("HUGEMONEY", 300),
    c("PELENGSURPRISE", 100),
    c("SUPERHULL", 250),
    c("BOOM", 30),
    c("HATERANGERS", 10),
    c("PIRATES", 100),
    c("GUN", 10),
    c("VERTIX", 10),
    c("DEVICE", 10),
    c("ARTS", 10),
    c("MODULE", 10),
    c("SKILL", 10),
    c("PROGRAM", 10),
    c("ILLNESS", 10),
    c("STIMULANT", 10),
    c("IDEAL", 10),
    c("SHOWMAP", 10),
    c("MEDAL", 10),
    c("HORROR", 10),
    c("NIGHTMARE", 10),
    c("HELL", 10),
    c("TECHNIC", 10),
    c("AMMO", 10),
    c("GOD", 10),
    c("HOLE", 10),
    c("WIN", 10),
    c("HWEAPON", 10),
    c("ULTRASCAN", 10),
    c("TENTM", 10),
    c("ENCHARGE", 10),
    c("EXPA", 10),
    c("MADEINCHINA", 10),
    c("ZAWARUDO", 10),
    c("FITNESS", 0),
    c("EXTRAONE", 10),
    c("ROBOTFORCE", 60),
    c("RANGERSDREAM", 140),
    c("MAKEDUMP", 0),
    c("SEED", 0),
    c("SUDO", 0),
    c("EVENTS", 0),
    c("INFOS", 0),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    /// Экран системы.
    System,
    /// Экран обитаемой планеты.
    Planet,
    DeadPlanet,
    Shop,
    Market,
    Hangar,
    /// Экран корабля поверх любого экрана.
    Ship,
    /// Сканер корабля.
    Scan,
    #[default]
    Other,
}

/// Набранный код: номер в [`CODES`], экран и выбор игрока.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub code: u8,
    pub place: Place,
    /// Экран системы — в режиме приказов (не плёнка суток).
    pub orders: bool,
    /// Осматриваемый корабль (`SKILL`): ангар, сканер, экран корабля.
    pub ship: Option<u32>,
    /// `HOLE` — ключ карты (`ABMap.map_1`), `SUDO` — строка скрипта; у прочих пусто.
    pub text: String,
}

/// Код по слову.
pub fn find(word: &str) -> Option<u8> {
    CODES.iter().position(|c| c.word == word).map(|i| i as u8)
}

/// Набранное: номер кандидата, длина и сумма кодов букв.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Typing {
    at: usize,
    len: usize,
    sum: u32,
}

impl Typing {
    /// Нажатие с виртуальным кодом `vk` (у букв — код заглавной латинской); слово набрано — номер кода. Не подошло —
    /// следующий по списку код с той же буквой на том же месте и той же суммой букв перед ней; назад подбор не идёт.
    /// Список кончился — всё с начала, нажатие пропадает.
    pub fn press(&mut self, vk: u8) -> Option<u8> {
        let fits = |w: &[u8]| {
            w.get(self.len) == Some(&vk)
                && w[..self.len].iter().map(|&x| u32::from(x)).sum::<u32>() == self.sum
        };
        let Some(at) = (self.at..CODES.len()).find(|&i| fits(CODES[i].word.as_bytes())) else {
            *self = Self::default();
            return None;
        };
        *self = Self {
            at,
            len: self.len + 1,
            sum: self.sum + u32::from(vk),
        };
        if self.len < CODES[at].word.len() {
            return None;
        }
        *self = Self::default();
        Some(at as u8)
    }
}
