//! Оружие аркады: таблица видов и гнездо.

/// Вид аркады 0…17 (предметы 50…67): рост энергии за такт, цена выстрела, интервал (тактов), урон, дальность.
pub const KINDS: [(i32, i32, u32, i32, f64); 18] = [
    (3, 100, 8, 4, 600.0),
    (2, 100, 5, 5, 400.0),
    (2, 200, 30, 12, 900.0),
    (2, 200, 30, 15, 500.0),
    (2, 300, 30, 1400, 500.0),
    (2, 25, 2, 2, 300.0),
    (1, 100, 10, 15, 700.0),
    (2, 300, 10, 50, 500.0),
    (1, 250, 20, 35, 900.0),
    (2, 500, 30, 80, 900.0),
    (3, 500, 30, 80, 1100.0),
    (2, 500, 50, 200, 500.0),
    (2, 400, 40, 80, 450.0),
    (10, 7000, 50, 80, 2000.0),
    (10, 9000, 60, 100, 1000.0),
    (1, 250, 20, 30, 900.0),
    (2, 150, 10, 14, 900.0),
    (2, 200, 20, 20, 150.0),
];

/// Первый вид предмета-орудия (орудие 1).
pub const FIRST_ITEM: u8 = 50;

/// Гнездо орудия.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    /// Вид предмета 50…67 и аркадный вид 0…17.
    pub item: u8,
    pub kind: u8,
    pub energy: i32,
    pub store: i32,
    pub growth: i32,
    pub cost: i32,
    pub interval: u32,
    /// Такт последнего выстрела.
    pub last: Option<u32>,
    pub damage: i32,
    pub range: f64,
    /// Признак второй группы огня.
    pub group2: bool,
    /// Гнездо корпуса 0…4: по нему клавиши `1…5` и кнопки `F1…F5`.
    pub place: u8,
}

impl Slot {
    /// Гнездо с орудием вида предмета `item` (50…67): энергия — полный запас, такт последнего выстрела 0 — первый
    /// выстрел не раньше такта «интервал».
    pub fn new(item: u8, group2: bool) -> Slot {
        let kind = item.saturating_sub(FIRST_ITEM).min(17);
        let (growth, cost, interval, damage, range) = KINDS[usize::from(kind)];
        let store = if matches!(kind, 13 | 14) {
            10_000
        } else {
            1000
        };
        Slot {
            item,
            kind,
            energy: store,
            store,
            growth,
            cost,
            interval,
            last: Some(0),
            damage,
            range,
            group2,
            place: 0,
        }
    }

    /// Орудия корабля партии: аркадные виды 0…17 по порядку, вторая группа — биты `second`, гнёзда корпуса — `places`.
    pub fn series(kinds: &[u8], second: u8, places: &[u8]) -> Vec<Slot> {
        kinds
            .iter()
            .enumerate()
            .map(|(i, &k)| Slot {
                place: places.get(i).copied().unwrap_or(i as u8),
                ..Slot::new(FIRST_ITEM + k.min(17), i < 8 && (second >> i) & 1 != 0)
            })
            .collect()
    }

    /// Место орудия гнезда `n` (1…5) в списке: пустое, сломанное или отсутствующее гнездо — `None`.
    pub fn at_place(slots: &[Slot], n: u8) -> Option<usize> {
        let place = n.checked_sub(1)?;
        slots.iter().position(|s| s.place == place)
    }

    /// Готово к выстрелу в такт `t` (без бонуса «блокировка»): энергии хватает и интервал прошёл.
    pub fn ready(&self, t: u32) -> bool {
        self.energy >= self.cost
            && self
                .last
                .is_none_or(|l| t.saturating_sub(l) >= self.interval)
    }
}
