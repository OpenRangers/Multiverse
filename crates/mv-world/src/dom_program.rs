use crate::ai::rng::ShipRng;
use crate::ai::view::LABEL_DOMINATOR;
use crate::model::*;
use crate::ship_talk::{ShipAct, ShipLine, ShipTalk};
use crate::talk::yellow;

/// Программа 2 — «Дематериализатор» против Келлера.
pub const DEMATERIAL: usize = 2;

/// Ключи программ 0…11 (`Programms.<имя>`).
pub const PROGRAM_KEYS: [&str; 12] = [
    "KellerCall",
    "LogicalNegation",
    "Dematerial",
    "Energotron",
    "SabCrack",
    "Intercom",
    "Shipwreck",
    "WeaponBlocking",
    "Insanity",
    "Shock",
    "SelfDestruction",
    "Disconnection",
];
/// Сроки программ по номерам, сутки: 7 — 10, 8 — 23, 9 — 7.
fn term(rules: &crate::balance::Balance, p: u8) -> i32 {
    match p {
        7 => rules.deployment.term7,
        8 => rules.deployment.term8,
        9 => rules.deployment.term9,
        _ => 0,
    }
}
/// Интерком — программа 5.
const INTERCOM: usize = 5;
/// Ответы «привет», «мир», «груз», «команда»: ключ игрока и ответа доминатора.
const SAYS: [&str; 4] = ["Hi", "Peace", "Goods", "Command"];
/// Серии доминаторов 0…2 в ключах.
const SERIES: [&str; 3] = ["Blazer", "Keller", "Terron"];
/// Оценка предмета при сбросе по виду доминатора 0…7.
pub(crate) const DROP_K: [f64; 8] = [0.2, 1.6, 1.8, 2.0, 4.0, 8.0, 1.4, 16.0];

/// Действующая программа корабля (день применения > 0) — её номер.
pub fn program_on(s: &Ship) -> Option<u8> {
    (s.ai.dom_program.0 > 0).then_some(s.ai.dom_program.1)
}

/// Признак «к уничтожению»: поставлен сценарием или у доминатора действует
/// «абсолютное оружие» (программа 10).
pub(crate) fn doomed(s: &Ship) -> bool {
    s.ai.to_destroy || program_on(s) == Some(10)
}

/// `Si[a, b](z)`.
fn si(a: i32, b: i32, z: u32) -> i32 {
    (z % (b - a + 1) as u32) as i32 + a
}

impl World {
    /// Сканер игрока `i` пробивает корабль `k`: защита цели не больше силы сканера.
    pub(crate) fn scan_pierces(&self, i: &Ship, k: &Ship) -> bool {
        let defense = ((1.0 - crate::ai::power::defense_k_of(self, k)) * 100.0).round_ties_even();
        self.scan_power(i).is_some_and(|p| defense <= p)
    }

    /// Доминатор не узнаёт игрока `i`: на игроке маскировка серии доминатора `k`, и эта серия
    /// ещё не раскрыта. Проверка без раскрытия.
    fn dom_fooled(i: &Ship, k: &Ship) -> bool {
        let series = crate::combat::dom_series(k).unwrap_or(0);
        i.look.chameleon
            && i.look.chameleon_series == series
            && !i
                .ai
                .chameleon_revealed
                .get(usize::from(series))
                .copied()
                .unwrap_or(true)
    }

    /// Меню через интерком доступно: не босс, без действующей программы, интерком ≥ 1, сканер пробивает.
    fn dom_menu_open(&self, i: &Ship, k: &Ship) -> bool {
        !self.ai.bosses.contains(&k.id)
            && k.ai.dom_program.0 <= 0
            && i.ai.programs[INTERCOM] >= 1
            && self.scan_pierces(i, k)
    }

    /// Пункты меню доминатора: программы 6…11 с запасом, затем «привет», «мир», «груз», «команда» — только если
    /// доминатор узнаёт игрока, серия маскировки раскрыта или другая ([`World::dom_fooled`]).
    pub(crate) fn dom_lines(&self, me: &Ship, k: &Ship) -> Vec<ShipLine> {
        let mut out = Vec::new();
        if !self.dom_menu_open(me, k) {
            return out;
        }
        if k.ai.dom_program.0 == 0 {
            for (p, key) in PROGRAM_KEYS.iter().enumerate().skip(6) {
                if me.ai.programs[p] > 0 {
                    let name = self.lines(&format!("Programms.{key}.Name"));
                    out.push(ShipLine {
                        text: self
                            .player_says(me, k, "Talk.Dominator.ProgrammPlayer")
                            .replace("<Name>", &yellow(&name)),
                        act: ShipAct::DomProgram(p),
                    });
                }
            }
        }
        if Self::dom_fooled(me, k) {
            return out;
        }
        // «Мир» — кроме звезды исследования Келлера при живом Келлере.
        let keller_alive = self.ships.contains_key(&self.ai.bosses[1]);
        let research = self.ai.boss_turns.get(5).copied().unwrap_or(0);
        let no_peace = keller_alive && research != 0 && research == i64::from(k.star);
        for (n, say) in SAYS.iter().enumerate() {
            if n == 1 && no_peace {
                continue;
            }
            out.push(ShipLine {
                text: self.player_says(me, k, &format!("Talk.Dominator.{say}Player")),
                act: ShipAct::DomSay(n as u8),
            });
        }
        out
    }

    /// Приветствие доминатора: без интеркома или если сканер не пробивает — `Rnd`; программа действует —
    /// `ProgrammRun`; иначе по серии.
    pub(crate) fn dom_greeting(&self, i: &Ship, k: &Ship) -> String {
        let rnd = || {
            self.variant("ShipGreetings.Dominator.Rnd", k.seed)
                .unwrap_or_default()
        };
        if i.ai.programs[INTERCOM] < 1 || !self.scan_pierces(i, k) {
            return rnd();
        }
        if let Some(p) = program_on(k) {
            let name = self.lines(&format!(
                "Programms.{}.Name",
                PROGRAM_KEYS[usize::from(p).min(11)]
            ));
            return self
                .variant("ShipGreetings.Dominator.ProgrammRun", k.seed)
                .unwrap_or_default()
                .replace("<Name>", &yellow(&name));
        }
        let series = crate::combat::dom_series(k).unwrap_or(0);
        // Маскировка игрока той же серии, ещё не раскрытая, — ключ с `Chameleon` на конце.
        let hidden = Self::dom_fooled(i, k);
        self.variant(
            &format!(
                "ShipGreetings.Dominator.{}{}",
                SERIES[usize::from(series.min(2))],
                if hidden { "Chameleon" } else { "" }
            ),
            k.seed,
        )
        .unwrap_or_else(rnd)
    }

    /// «Привет», «мир», «груз», «команда»: только текст доминатора по серии и то же меню; мир не меняется.
    pub(crate) fn dom_say(&mut self, me: ShipId, k: ShipId, n: u8) -> ShipTalk {
        let series = self
            .ships
            .get(&k)
            .and_then(crate::combat::dom_series)
            .unwrap_or(0);
        let key = format!(
            "Talk.Dominator.{}{}",
            SAYS[usize::from(n.min(3))],
            SERIES[usize::from(series.min(2))]
        );
        self.say_menu(me, k, &key)
    }

    /// Запуск программы `p`: запас −1; вид 0 или 6 — отказ и только «выход»; иначе день и номер программы у
    /// доминатора, разовое действие, текст согласия и меню (пустое — у доминатора теперь программа).
    pub(crate) fn dom_program_run(&mut self, me: ShipId, k: ShipId, p: usize) -> ShipTalk {
        if let Some(i) = self.ships.get_mut(&me) {
            i.ai.programs[p] = (i.ai.programs[p] - 1).max(0);
        }
        let kind = self
            .ships
            .get(&k)
            .and_then(|s| s.look.dominator)
            .map_or(0, |d| d.0);
        // Раскрытие маскировки — и при отказе, и при запуске.
        self.reveal_by(me, k);
        if kind == 0 || kind == 6 {
            let t = self.ship_says(
                &self.ships[&me],
                &self.ships[&k],
                "Talk.Dominator.ProgrammNo",
            );
            return self.say_exit(me, k, t);
        }
        let day = self.day as i32;
        self.ach_stat(me, crate::achievements::Stat::Hacker, 1);
        if let Some(s) = self.ships.get_mut(&k) {
            s.ai.dom_program = (day, p as u8);
            if p == 11 {
                s.order = Order::none();
                s.ai.absolute = false;
                for it in &mut s.gear.equipment {
                    it.target = (0, 0);
                }
            }
        }
        if p == 6 {
            self.dom_drop(k);
        }
        let name = self.lines(&format!("Programms.{}.Name", PROGRAM_KEYS[p]));
        let t = self
            .ship_says(
                &self.ships[&me],
                &self.ships[&k],
                "Talk.Dominator.ProgrammOk",
            )
            .replace("<Name>", &yellow(&name));
        self.answer_menu(me, k, t)
    }

    /// Интерком −1 при закрытии разговора с доминатором, если у игрока он есть и сканер пробивает.
    pub(crate) fn intercom_spend(&mut self, me: ShipId, k: ShipId) {
        let (Some(i), Some(s)) = (self.ships.get(&me), self.ships.get(&k)) else {
            return;
        };
        if s.look.label != LABEL_DOMINATOR
            || i.ai.programs[INTERCOM] < 1
            || !self.scan_pierces(i, s)
        {
            return;
        }
        if let Some(i) = self.ships.get_mut(&me) {
            i.ai.programs[INTERCOM] -= 1;
        }
    }

    /// «Аварийный сигнал»: сброс `Si[1, 3](N)` предметов трюма, до 100 попыток по случайной позиции
    /// `I[1, n − 1]` (генератор доминатора). Запрет сброса останавливает действие до тяг. Пропускаются защищённые
    /// предметы, корпус…двигатель, единственное орудие и орудия по площади.
    /// цена ≤ 1 000 — сброс; дороже — две тяги по оценке `В` и «отложенный» предмет.
    fn dom_drop(&mut self, k: ShipId) {
        self.dom_drop_n(k, None);
    }

    /// Сброс «аварийного сигнала» с заданным числом предметов; `None` —
    /// `Si[1, 3](N)`. Выбросил — полный пересчёт показателей, кроме корабля игрока.
    pub(crate) fn dom_drop_n(&mut self, k: ShipId, n: Option<i32>) {
        let count = n.unwrap_or_else(|| si(1, self.rules.balance.deployment.dropped, self.day));
        let capital = f64::from(self.ai.avg_capital) * self.rule_mult(12);
        let Some(s) = self.ships.get_mut(&k) else {
            return;
        };
        if s.ai.no_drop {
            return;
        }
        let mut rng = ShipRng(s.ai.rng);
        let kind = s.look.dominator.map_or(0, |d| usize::from(d.0.min(7)));
        let unit =
            f64::from((crate::combat::rd(capital) / self.rules.balance.deployment.unit).max(1));
        // Каждый сброшенный вылетает тут же, как выпадение при гибели: точка — тяги того же генератора, 45 у
        // надетого и 33, прочие ещё в трюме.
        let (mut dropped, mut later) = (0, None);
        for _ in 0..self.rules.balance.deployment.tries {
            if dropped > 0 && dropped >= count {
                break;
            }
            let Some(s) = self.ships.get_mut(&k) else {
                return;
            };
            let n = s.gear.equipment.len();
            if n <= 1 {
                break;
            }
            let pos = rng.int(1, n as i32 - 1) as usize;
            let guns = s
                .gear
                .equipment
                .iter()
                .filter(|i| {
                    i.installed
                        && (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST)
                            .contains(&i.kind)
                })
                .count();
            let it = &s.gear.equipment[pos];
            let gun = (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&it.kind);
            if it.no_drop || matches!(it.kind, 42..=44 | 62 | 63) || (gun && guns <= 1) {
                continue;
            }
            let price = f64::from(it.price);
            let id = it.id;
            let take = if price <= self.rules.balance.deployment.cheap {
                Some(id)
            } else {
                let est = self.rules.balance.factors.drop_value[kind] * price / unit;
                if rng.int(1, 100)
                    > crate::combat::rd(
                        (self.rules.balance.deployment.base
                            - self.rules.balance.deployment.first * est)
                            .exp()
                            * 100.0,
                    )
                {
                    None
                } else if rng.int(1, 100)
                    <= crate::combat::rd(
                        (self.rules.balance.deployment.base
                            - self.rules.balance.deployment.second * est)
                            .exp()
                            * 100.0,
                    )
                {
                    Some(id)
                } else {
                    let cheaper = later
                        .and_then(|l| s.gear.equipment.iter().find(|x| x.id == l))
                        .is_none_or(|l| price < f64::from(l.price));
                    if cheaper {
                        later = Some(id);
                        None
                    } else {
                        later.take()
                    }
                }
            };
            if let Some(id) = take
                && let Some(i) = s.gear.equipment.iter().position(|x| x.id == id)
            {
                let series = crate::combat::dom_series(s).unwrap_or(0);
                s.gear.equipment[i].dom_series = series;
                s.ai.rng = rng.0;
                dropped += 1;
                self.throw_gear(k, id);
                rng = ShipRng(self.ships.get(&k).map_or(rng.0, |s| s.ai.rng));
                // После любого сброса отложенного больше нет.
                later = None;
            }
        }
        if let Some(s) = self.ships.get_mut(&k) {
            s.ai.rng = rng.0;
        }
        if dropped > 0 && (self.ships.get(&k)).is_some_and(|s| !self.is_player_ship(s)) {
            self.refresh_without_slots(k);
        }
    }

    /// Сутки программ на доминаторах: 6 снимается сразу, 7, 8, 9 — по сроку; 10 — гибель без убийцы и
    /// выпадения у того, кто ещё жив (в бою звезды он гибнет раньше, на шаге `⌊шагов/4⌋`); 11 — навсегда.
    pub(crate) fn dom_programs_day(&mut self) {
        let n = self.day as i32;
        let mut doomed: Vec<(StarId, ShipId)> = Vec::new();
        for s in self.ships.values_mut() {
            let Some(p) = program_on(s) else {
                continue;
            };
            match p {
                6 => s.ai.dom_program.0 = 0,
                7..=9 if n - term(&self.rules.balance, p) > s.ai.dom_program.0 => {
                    s.ai.dom_program.0 = 0
                }
                10 => doomed.push((s.star, s.id)),
                _ => {}
            }
        }
        for (star, id) in doomed {
            if let Some(h) = self.ships.get_mut(&id).and_then(|s| {
                s.gear
                    .equipment
                    .iter_mut()
                    .find(|i| i.kind == crate::speed::HULL)
            }) {
                h.hp = 0;
            }
            self.star_deaths(star, &[(id, 0)]);
        }
    }
}
