use crate::battle::{Battle, ItemPart, Kind, Obj, Sound};
use crate::sphere::Pos;

/// Длительность бонусов 0…7, тактов: `20 × (12, 50, 40, 50, 40, 50, 60, 60)`.
pub const DURATION: [u32; 8] = [240, 1000, 800, 1000, 800, 1000, 1200, 1200];
/// Пауза до нового бонуса по классу зоны 0…2, «секунды».
pub const PAUSE: [(i32, i32); 3] = [(40, 60), (80, 100), (100, 150)];
/// Подбор: центр корабля ближе этого.
pub const PICK_RANGE: f64 = 60.0;
/// Подсказки значков `PItem` видов 0…7.
pub const HELP: [&str; 8] = [
    "Help.ABItemLife",
    "Help.ABItemFast",
    "Help.ABItemSlow",
    "Help.ABItemLock",
    "Help.ABItemDamage",
    "Help.ABItemReload",
    "Help.ABItemDefence",
    "Help.ABItemInvisible",
];
/// Кадров кольца `Bm.ABItem.2_Ring`.
pub const RING_FRAMES: u32 = 52;
/// Бит «скрытый» в флагах зоны.
const HIDDEN: u32 = 1 << 31;

/// «Хороший» бонус для ИИ: всё, кроме замедления (2) и блокировки (3).
pub fn good(kind: u8) -> bool {
    matches!(kind, 0 | 1 | 4 | 5 | 6 | 7)
}

/// Кадр кольца значка: `Round((1 − осталось / длительность) · 52)`, не больше 51.
pub fn ring_frame(kind: u8, left: u32) -> u32 {
    let d = f64::from(DURATION[usize::from(kind) % 8]);
    let f = ((1.0 - f64::from(left) / d) * f64::from(RING_FRAMES)).round_ties_even();
    (f.max(0.0) as u32).min(RING_FRAMES - 1)
}

impl Battle {
    /// Проверка бонусов такта: у игрока есть враги (в бою нескольких игроков — хоть у
    /// одного живого) — на зонах, где пора, появляются бонусы; затем подбор.
    pub(crate) fn bonuses(&mut self) {
        let t = i64::from(self.tick);
        if self.players_fight() {
            for zi in 0..self.map.zones.len() {
                let bits = self.map.zones[zi].bonuses;
                let next = self.zone_next[zi];
                if bits & 0xFF == 0 || !(0..=t).contains(&next) {
                    continue;
                }
                self.zone_next[zi] = -1;
                // Вид — `I(0, n − 1)`-й из видов зоны по возрастанию.
                let kinds: Vec<u8> = (0..8u8).filter(|k| bits & (1 << k) != 0).collect();
                let k = self.sys.int(0, kinds.len() as i32 - 1);
                let kind = kinds[usize::try_from(k).unwrap_or(0).min(kinds.len() - 1)];
                let z = self.zone(zi);
                let course = f64::from(self.sys.int(0, 359));
                let (id, seed) = self.take_id();
                let mut o = Obj::new(
                    id,
                    Pos {
                        lon: z.lon,
                        polar: z.polar,
                        course,
                    },
                    seed,
                    Kind::Item(ItemPart {
                        kind,
                        zone: zi,
                        hidden: bits & HIDDEN != 0,
                        born: self.clock,
                    }),
                );
                o.mass = 10.0;
                o.limit = 0.0;
                self.objs.push(o);
            }
        }
        self.pick_up();
    }

    /// Подбор: каждый бонус по порядку списка берёт первый по списку корабль (любой, и погибший), чей центр
    /// ближе 60. Пауза зоны, «раскрытие» для новой невидимости, счётчик — на полную длительность, звук игроку,
    /// бонус удаляется; цель-бонус ИИ сбрасывается у всех.
    fn pick_up(&mut self) {
        let mut k = 0;
        while k < self.objs.len() {
            let (kind, zone, pos, id) = match &self.objs[k].kind {
                Kind::Item(it) if !self.objs[k].removed => {
                    (it.kind, it.zone, self.objs[k].pos, self.objs[k].id)
                }
                _ => {
                    k += 1;
                    continue;
                }
            };
            let safe = self.multi.is_some() && !self.party && self.outcome.is_some_and(|o| o.win);
            if safe && kind != 0 {
                k += 1;
                continue;
            }
            let taker = self.objs.iter().position(|o| {
                !o.removed
                    && o.ship().is_some()
                    && (!safe
                        || (o.hp > 0 && self.pilots.iter().any(|p| !p.quit && p.ship == o.id)))
                    && self.dist(o.pos, pos) < PICK_RANGE
            });
            let Some(j) = taker else {
                k += 1;
                continue;
            };
            let class = usize::try_from(self.map.zones[zone].bonus_class.clamp(0, 2)).unwrap_or(0);
            let (lo, hi) = PAUSE[class];
            self.zone_next[zone] = i64::from(self.tick) + 20 * i64::from(self.sys.int(lo, hi));
            let ship_pos = self.objs[j].pos;
            let mut player = false;
            if let Some(s) = self.objs[j].ship_mut() {
                let b = usize::from(kind);
                if b == 7 && s.bonus[7] == 0 {
                    s.reveal = 0;
                }
                s.bonus[b] = DURATION[b];
                player = s.player;
            }
            if player {
                self.sound(Sound::Item(kind), ship_pos);
            }
            for o in &mut self.objs {
                if let Some(s) = o.ship_mut()
                    && s.ai.bonus == Some(id)
                {
                    s.ai.bonus = None;
                }
            }
            self.objs.remove(k);
        }
    }
}
