use crate::ai::buy::offer_item;
use crate::ai::shop::{OFFER_WEAPON, Offer};
use crate::ai::view::View;
use crate::model::*;
use crate::speed::{HULL, TANK, WEAPON_FIRST, WEAPON_LAST};

/// Строка характеристики: метка шаблона без угловых скобок (`Speed` для `<Speed>`), значение и значение «по уровню»
/// (`None` — сравнивать не с чем).
#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub label: &'static str,
    pub value: f64,
    pub level: Option<f64>,
    /// Цвет числа, если его решает не сравнение `value` с `level`: 1 — лучше, 0 — по умолчанию, −1 — хуже.
    pub tone: Option<i8>,
}

/// Карточка предмета.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub stats: Vec<Stat>,
    /// Хрупкость для полосы прочности.
    pub fragility: f64,
    /// Корпус: тип 0…5 (R, W, P, T, L, D) для значка `Bm.Items.2Hull_<владелец>_<тип>_`.
    pub hull_type: Option<u8>,
    /// Корпус: тип корабля для названия — 0 рейнджер, 1 воин, 2 пират, 3 транспорт, 4 лайнер, 5 дипломат,
    /// 6 доминатор (`Items.Hull.ShipType.<…>`).
    pub ship_type: Option<u8>,
    /// Орудие: прибавка микромодуля готовым текстом по меткам `Bonus` и `Radius`. Знак — цвет.
    pub gun_add: Vec<(&'static str, String)>,
}

fn stat(label: &'static str, value: f64, level: Option<f64>) -> Stat {
    Stat {
        label,
        value,
        level,
        tone: None,
    }
}

/// Части составного числа карточки: метка, ключ бонуса и полное значение
/// `З` предмета — прибавка обычного микромодуля в нём уже есть.
fn parts(it: &GearItem) -> Vec<(&'static str, &'static str, i32)> {
    match it.kind {
        HULL => vec![("HitProtect", "bonHull", it.armor)],
        TANK => vec![("Capacity", "bonFuel", it.cap.into())],
        44 => vec![
            ("Speed", "bonSpeed", it.speed),
            ("Parsec", "bonJump", it.jump_range()),
        ],
        45 => vec![("Radius", "bonRadar", it.radar.into())],
        46 => vec![("Percent", "bonScan", it.scan_level())],
        47 => vec![("RecoverHitPoints", "bonDroid", it.droid.into())],
        48 => vec![
            ("PickUpSize", "bonHook", it.hook_power.into()),
            ("Radius", "bonHookRadius", it.hook_range.into()),
        ],
        49 => vec![("Percent", "bonDef", defense_pct(it) as i32)],
        _ => Vec::new(),
    }
}

/// Защита генератора в процентах, `Round((1 − k) · 100)`.
fn defense_pct(it: &GearItem) -> f64 {
    ((1.0 - it.defense.unwrap_or(1.0)) * 100.0).round_ties_even()
}

/// Приписка обычного микромодуля к числу карточки: его бонус, а у двигателя и сканера — `max(0, З) − max(0, З − м)`.
fn mm_add(v: &View, it: &GearItem, key: &str, full: i32) -> i32 {
    let m = mm_bonus(v, it, key);
    match it.kind {
        44 | 46 => full.max(0) - (full - m).max(0),
        _ => m,
    }
}

/// Оранжевая приписка `О`: бонус особого и добавочных модулей предмета, у всех, кроме корпуса, — не меньше
/// `−max(0, З)`; у бака её нет.
fn special_add(v: &View, it: &GearItem, key: &str, full: i32) -> i32 {
    match it.kind {
        TANK => 0,
        HULL => v.w.item_bonus(it, key),
        _ => v.w.item_bonus(it, key).max(-full.max(0)),
    }
}

/// Приписки «от корабля» к строкам карточки надетого предмета `it` корабля `s`: метка шаблона и готовый текст без цвета (клиент красит `255,167,84`). `Б` — суммарный бонус корабля вида
/// ([`World::ship_bonus`], с магнитом), `О` — оранжевая приписка модулей самого предмета ([`special_add`]):
/// - двигатель `Speed` / `Parsec`, радар `Radius`, сканер `Percent`, дроид `RecoverHitPoints`, захват `PickUpSize` /
///   `Radius`, генератор `Percent` — `X = max(Б − О, −(З + О))`, `З` — полное значение, вместе с прибавкой обычного
///   микромодуля; вид `(+X)` / `(X)`; у бака нет;
/// - орудие — в метке `Bonus`: `X = Б` класса урона, без вычитания;
/// - ракетное и торпедное орудие `Radius` — `X = max(R + Б, Д) − max(R, Д)` (`R` — дальность с модулями орудия, `Д` —
///   дальность ракеты вида); при `Б < 0` и `X < 0` — `X)` без открывающей скобки, при `Б < 0` и `X = 0` — `(-0)`;
///   приписка — при `Б ≠ 0`;
/// - прочее орудие `Radius` — `+Б` / `Б` без скобок;
/// - корпус `HitProtect` — `Б − О` (`bonHull`).
///
/// Приписка — только при `X ≠ 0` (у ракет — при `Б ≠ 0`); у снятого предмета приписок нет.
pub fn ship_adds(v: &View, s: &Ship, it: &GearItem) -> Vec<(&'static str, String)> {
    let w = v.w;
    // Корпус корабля — его, даже со снятым флагом «надет».
    let hull = crate::shipcmd::own_hull(&s.gear.equipment) == Some(it.id);
    if !it.installed && !hull {
        return Vec::new();
    }
    let paren = |x: i32| {
        if x > 0 {
            format!("(+{x})")
        } else {
            format!("({x})")
        }
    };
    let mut out = Vec::new();
    match it.kind {
        HULL | 44..=49 => {
            for (label, key, full) in parts(it) {
                let o = special_add(v, it, key, full);
                let mut x = w.ship_bonus(s, key) - o;
                if it.kind != HULL {
                    x = x.max(-(full + o));
                }
                if x != 0 {
                    out.push((label, paren(x)));
                }
            }
        }
        k if (WEAPON_FIRST..=WEAPON_LAST).contains(&k) => {
            let class = crate::combat::marks_class(w.gun_class_marks(it));
            let class = ["bonWEnergy", "bonWMissile", "bonWSplinter"][class];
            let x = w.ship_bonus(s, class);
            if x != 0 {
                out.push(("Bonus", paren(x)));
            }
            let b = w.ship_bonus(s, "bonWRadius");
            if b != 0 {
                if w.missile_gun(it) {
                    // Особый модуль уже в дальности предмета, добавочные — нет.
                    let r = i32::from(it.range) + extra_bonus(v, it, "bonWRadius");
                    let d = crate::combat::gun_param(w, k, &it.name, "MissileRadius")
                        .round_ties_even() as i32;
                    let x = (r + b).max(d) - r.max(d);
                    let t = match (b < 0, x) {
                        (true, 0) => "(-0)".to_string(),
                        (true, x) if x < 0 => format!("{x})"),
                        (_, x) => paren(x),
                    };
                    out.push(("Radius", t));
                } else {
                    out.push((
                        "Radius",
                        if b > 0 {
                            format!("+{b}")
                        } else {
                            b.to_string()
                        },
                    ));
                }
            }
        }
        _ => {}
    }
    out
}

/// Приписки брони корпуса и приборов: метка, обычный микромодуль
/// ([`mm_add`]) и особые ([`special_add`]). Микромодуль уже учтён в самой вещи при установке (`ai::buy`), особый — нет. У
/// орудия приписки — [`Card::gun_add`].
pub fn module_adds(v: &View, it: &GearItem) -> Vec<(String, i32, i32)> {
    if it.mm.is_none() && it.special.is_none() && it.extra.is_empty() {
        return Vec::new();
    }
    parts(it)
        .into_iter()
        .filter_map(|(label, key, full)| {
            let mm = mm_add(v, it, key, full);
            let special = special_add(v, it, key, full);
            (mm != 0 || special != 0).then(|| (label.to_owned(), mm, special))
        })
        .collect()
}

/// Прибавка `x` микромодуля текстом: `+N` или `-N`.
fn signed(x: i32) -> String {
    format!("{x:+}")
}

/// Карточка предмета для игрока: у орудия и бака — свои правила чисел и цвета, у двигателя `max(0, З)`
/// (без приписки микромодуля выходит `max(0, З − м)`), у захвата `SpeedMin` и `SpeedMax` — округлённые скорости по уровню
/// цветом по умолчанию: записанные в предмете не показывают.
pub fn view_card(v: &View, it: &GearItem) -> Card {
    let mut c = card(v, it);
    match it.kind {
        TANK => tank_tone(v, it, &mut c),
        44 => {
            for s in &mut c.stats {
                s.value = s.value.max(0.0);
            }
        }
        48 => {
            for s in &mut c.stats {
                if let ("SpeedMin" | "SpeedMax", Some(level)) = (s.label, s.level) {
                    s.value = level.round_ties_even();
                    s.tone = Some(0);
                }
            }
        }
        WEAPON_FIRST..=WEAPON_LAST => gun_view(v, it, &mut c),
        _ => {}
    }
    c
}

/// Бак: цвет ёмкости — по ожидаемому весу `w = Round((ёмкость − м − mCapacity) · 40 / 20)`, умноженному на
/// `Size` обычного и особого модуля; отличие от веса не больше 1 — по умолчанию, бак легче — зелёный, тяжелее — красный.
fn tank_tone(v: &View, it: &GearItem, c: &mut Card) {
    let w = v.w;
    let tables = &w.rules.shop;
    let average = tables.item_avg_size.get("FuelTanks").copied();
    let base = crate::loot::level_value(
        tables,
        "FuelTanks.mCapacity",
        i32::from(it.tech).clamp(1, 8),
    );
    let cap = f64::from(i32::from(it.cap) - mm_bonus(v, it, "bonFuel"));
    let mut want =
        ((cap - base) * average.unwrap_or(40.0) / w.rules.balance.desk.capacity).round_ties_even();
    for p in [&it.mm, &it.special]
        .into_iter()
        .filter_map(|m| w.imp_size_pct(m))
        .filter(|p| *p > 0)
    {
        want = (want * f64::from(p) / 100.0).round_ties_even();
    }
    let d = want - f64::from(it.size);
    let tone = if d.abs() <= 1.0 { 0 } else { d.signum() as i8 };
    if let Some(s) = c.stats.iter_mut().find(|s| s.label == "Capacity") {
        s.tone = Some(tone);
    }
}

/// Орудие: наименьший урон — цветом по умолчанию, с меткой `NoDelta` — равен наибольшему; наибольший —
/// без прибавки микромодуля `м` (она в метке `Bonus`), с добавочными модулями; дальность — без прибавки `р`, у ракетного
/// орудия — не меньше дальности ракеты вида.
fn gun_view(v: &View, it: &GearItem, c: &mut Card) {
    let w = v.w;
    let class = crate::combat::marks_class(w.gun_class_marks(it));
    let class = ["bonWEnergy", "bonWMissile", "bonWSplinter"][class];
    let m = mm_bonus(v, it, class);
    let top = it.dmg_max.max(it.dmg_min);
    let sure = w.gun_marks(it) & crate::combat_events::mark::NO_DELTA != 0;
    if m != 0 {
        c.gun_add.push(("Bonus", signed(m)));
    }
    // Добавочные модули (моды): без микромодуля — в числе, с ним — в приписке; сравнивается с дальностью по уровню с ними же.
    let extra = extra_bonus(v, it, "bonWRadius");
    let r = i32::from(it.range) + extra;
    let p = if it.mm.is_some() {
        mm_bonus(v, it, "bonWRadius") + extra
    } else {
        0
    };
    let least = if w.missile_gun(it) {
        crate::combat::gun_param(w, it.kind, &it.name, "MissileRadius").round_ties_even() as i32
    } else {
        i32::MIN
    };
    let shown = (r - p).max(least);
    if p != 0 {
        let add = r.max(least) - shown;
        let text = if add == 0 && p < 0 {
            "-0".to_string()
        } else {
            signed(add)
        };
        c.gun_add.push(("Radius", text));
    }
    for s in &mut c.stats {
        match s.label {
            "MinDamage" => {
                s.value = f64::from(if sure { top } else { it.dmg_min });
                s.tone = Some(0);
            }
            "MaxDamage" => s.value = f64::from(top - m + extra_bonus(v, it, class)),
            "Radius" => {
                s.value = f64::from(shown);
                s.level = s.level.map(|l| l + f64::from(extra));
                // Через целые: `f64::signum(0.0)` — 1, а равная табличной дальность — обычным цветом.
                s.tone = (s.level).map(|l| (r - p - l.round() as i32).signum() as i8);
            }
            _ => {}
        }
    }
}

/// Карточка предмета `it` по слою мира `v`.
pub fn card(v: &View, it: &GearItem) -> Card {
    if it.kind == HULL {
        return hull_card(v, it);
    }
    let fresh = standard(v, it);
    let f = fresh.as_ref();
    let lv = |g: fn(&GearItem) -> f64| f.map(g);
    let mut stats = Vec::new();
    let mut add = |label, g: fn(&GearItem) -> f64| stats.push(stat(label, g(it), lv(g)));
    match it.kind {
        23 => add("Power", |x| f64::from(x.power.max(0))),
        43 => {
            add("Capacity", |x| f64::from(x.cap));
            stats.push(stat("Fuel", f64::from(it.fuel), None));
        }
        44 => {
            add("Speed", |x| f64::from(x.speed));
            add("Parsec", |x| f64::from(x.jump_range()));
        }
        45 => add("Radius", |x| f64::from(x.radar)),
        46 => {
            let m = f64::from(mm_bonus(v, it, "bonScan"));
            let lv = f.map(|x| f64::from(x.scan_level()));
            stats.push(stat(
                "Percent",
                (f64::from(it.scan_level()) - m).max(0.0),
                lv,
            ));
        }
        47 => add("RecoverHitPoints", |x| f64::from(x.droid)),
        48 => {
            add("PickUpSize", |x| f64::from(x.hook_power));
            add("Radius", |x| f64::from(x.hook_range));
            add("SpeedMin", |x| x.hook_min);
            add("SpeedMax", |x| x.hook_max);
        }
        49 => {
            let m = f64::from(mm_bonus(v, it, "bonDef"));
            stats.push(stat("Percent", defense_pct(it) - m, f.map(defense_pct)));
        }
        k if (WEAPON_FIRST..=WEAPON_LAST).contains(&k) => {
            add("MinDamage", |x| f64::from(x.dmg_min));
            add("MaxDamage", |x| f64::from(x.dmg_max));
            add("Radius", |x| f64::from(x.range));
            // Боезапас и выстрелы — только у торпед и ракет, атаки — у любого орудия.
            if v.w.missile_gun(it) {
                if let Some((count, max)) = it.ammo {
                    stats.push(stat("Count", f64::from(count), None));
                    stats.push(stat("MaxCount", f64::from(max), None));
                }
                stats.push(stat("CntShots", gun_shots(v.w, it) as f64, None));
            }
            stats.push(stat(
                "CntAttacks",
                crate::combat::weapon_attacks(v.w, it) as f64,
                None,
            ));
        }
        _ => {}
    }
    Card {
        stats,
        fragility: v.w.item_fragility(it),
        ..Card::default()
    }
}

/// Число выстрелов орудия для карточки и скриптов: число
/// вида; у цепных и ракетных — с `bonShots` всех модулей, не меньше 1.
pub(crate) fn gun_shots(w: &World, it: &GearItem) -> i64 {
    use crate::ai::buy::Shot;
    let custom = w.custom_of(it);
    let shot = custom.map_or_else(
        || w.rules.shop.guns.shot(it.kind),
        |cw| Some(Shot::named(&cw.shot, cw.shots)),
    );
    let n = match (custom, shot) {
        (Some(cw), _) => cw.shots.into(),
        (_, Some(Shot::Rocket(n) | Shot::Missile(n) | Shot::Chain(n))) => n.into(),
        _ => 1,
    };
    match shot {
        Some(Shot::Rocket(_) | Shot::Missile(_) | Shot::Chain(_)) => {
            (n + w.modules_sum(it, "bonShots")).max(1)
        }
        _ => n,
    }
}

/// Прибавка обычного микромодуля предмета по ключу бонуса (`bonScan`, `bonDef`); нет модуля или шаблона — 0.
pub(crate) fn mm_bonus(v: &View, it: &GearItem, key: &str) -> i32 {
    it.mm
        .as_ref()
        .and_then(|m| v.w.template(m))
        .and_then(|t| t.bon.get(key).copied())
        .unwrap_or(0)
}

/// Сумма бонуса `key` добавочных модулей предмета с их числом (моды).
fn extra_bonus(v: &View, it: &GearItem, key: &str) -> i32 {
    v.w.extra_module_bonus(it, key)
}

/// Свежий предмет стандартного вида того же уровня, веса и производителя без улучшения и модулей.
fn standard(v: &View, it: &GearItem) -> Option<GearItem> {
    let weapon = (WEAPON_FIRST..crate::custom_weapons::KIND).contains(&it.kind);
    if !weapon && !(43..=49).contains(&it.kind) {
        return None;
    }
    let o = Offer {
        kind: if weapon { OFFER_WEAPON } else { it.kind },
        weapon: if weapon { it.kind - 49 } else { 0 },
        level: i32::from(it.tech),
        size: it.size,
        owner: it.owner,
        hull_type: 0,
        hull_special: None,
        series: -1,
        special: None,
        upgrade: 100,
        mm: None,
        id: it.id,
        station: 0,
        condition: 100,
        pirate_built: false,
    };
    offer_item(v, &o)
}

/// Карточка корпуса: прочность, вес, броня (по уровню — `Hull.mAlloy`), восприимчивость к энергии, осколкам и
/// ракетам в % (`round(хрупкость · 100)`), хрупкость полосы — средняя по классам с множителем серии.
fn hull_card(v: &View, it: &GearItem) -> Card {
    let w = v.w;
    let values = [0, 1, 2].map(|c| crate::ai::power::hull_susceptibility(w, it, c));
    let class = |c: usize| crate::speed::round_even(values[c] * 100.0);
    let alloy = w
        .rules
        .shop
        .item_levels
        .get("Hull.mAlloy")
        .and_then(|t| t.get(usize::from(it.tech.clamp(1, 8)) - 1))
        .map(|x| x.round_ties_even());
    let mean = values.iter().sum::<f64>() / 3.0;
    Card {
        stats: vec![
            stat("Size", f64::from(it.hp), None),
            stat("MaxSize", f64::from(it.size), None),
            stat("HitProtect", f64::from(it.armor), alloy),
            stat("FragilityE", class(0), None),
            stat("FragilityS", class(2), None),
            stat("FragilityM", class(1), None),
        ],
        fragility: mean,
        hull_type: (it.hull_kind <= 5).then_some(it.hull_kind),
        ship_type: (it.hull_kind <= 6).then_some(it.hull_kind),
        ..Card::default()
    }
}
