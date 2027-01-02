//! Экран магазина снаряжения `ML.EquipmentShop`: порядок и сетка ячеек, ключи значков, названия,
//! цена и «не по карману» — расчёт без формы и без сети. Привязка к форме — [`super::shop_form`].

use mv_proto::ItemInfo;

/// Вид предмета «корпус».
pub const HULL: u8 = 42;
/// Бак, двигатель, захват.
pub const TANK: u8 = 43;
pub const ENGINE: u8 = 44;
pub const HOOK: u8 = 48;

/// Имена видов оборудования 43…49 в ключах картинок и текстов.
pub const GEAR_NAMES: [&str; 7] = [
    "FuelTanks",
    "Engine",
    "Radar",
    "Scaner",
    "RepairRobot",
    "CargoHook",
    "DefGenerator",
];

/// Имена видов артефактов 8…41.
const ART_NAMES: [&str; 34] = [
    "Artefact",
    "Artefact2",
    "ArtHull",
    "ArtFuel",
    "ArtSpeed",
    "ArtPower",
    "ArtRadar",
    "ArtScaner",
    "ArtDroid",
    "ArtNano",
    "ArtHook",
    "ArtDef",
    "ArtAnalyzer",
    "ArtMiniExpl",
    "ArtAntigrav",
    "ArtTransmitter",
    "ArtBomb",
    "ArtTranclucator",
    "ArtDefToEnergy",
    "ArtEnergyPulse",
    "ArtEnergyDef",
    "ArtSplinter",
    "ArtDecelerate",
    "ArtMissileDef",
    "ArtForsage",
    "ArtWeaponToSpeed",
    "ArtGiperJump",
    "ArtBlackHole",
    "ArtDefToArms1",
    "ArtDefToArms2",
    "ArtArtefactor",
    "ArtBio",
    "ArtPDTurret",
    "ArtFastRacks",
];

/// Владелец-изготовитель → имя в ключе корпуса.
const OWNERS: [&str; 8] = [
    "Maloc",
    "Peleng",
    "People",
    "Fei",
    "Gaal",
    "Kling",
    "None",
    "PirateClan",
];

/// Цвет названия предмета.
pub const NAME_COLOR: &str = "57,239,255";

/// Ключ сортировки: корпус, оборудование и орудия (42…68) — `вид − 75`, прочие — сам вид.
fn sort_key(kind: u8) -> i32 {
    if (42..=68).contains(&kind) {
        i32::from(kind) - 75
    } else {
        i32::from(kind)
    }
}

/// Обменная сортировка: по ключу, при равном — по цене; при равных ключе и цене порядок даёт сам алгоритм.
pub fn sorted(items: &[ItemInfo]) -> Vec<ItemInfo> {
    let mut v = items.to_vec();
    for i in 0..v.len().saturating_sub(1) {
        for j in i + 1..v.len() {
            let (ki, kj) = (sort_key(v[i].kind), sort_key(v[j].kind));
            if ki > kj || (ki == kj && v[i].price > v[j].price) {
                v.swap(i, j);
            }
        }
    }
    v
}

/// Ячейки сетки: предметы по порядку сортировки и пустые — до `4 · cols`, а сверх того до кратного 4.
pub fn cells(items: &[ItemInfo], cols: usize) -> Vec<Option<ItemInfo>> {
    let n = items.len();
    let extra = if n < 4 * cols {
        4 * cols - n
    } else {
        (4 - n % 4) % 4
    };
    let mut v: Vec<Option<ItemInfo>> = sorted(items).into_iter().map(Some).collect();
    v.extend(std::iter::repeat_n(None, extra));
    v
}

/// Добавка ширины окна магазина при ширине экрана `w`: `E = min(198, (ΔW div 198) · 198)`.
pub fn extra_width(w: i32) -> i32 {
    ((w - 1024).max(0) / 198 * 198).min(198)
}

/// Видимых столбцов сетки: `6 + E div 99`.
pub fn visible_cols(w: i32) -> usize {
    6 + (extra_width(w) / 99) as usize
}

/// Место ячейки `i` из `total` (столбец, строка): ячейки идут по строкам.
pub fn place(i: usize, total: usize) -> (usize, usize) {
    let c = (total / 4).max(1);
    (i % c, i / c)
}

/// Номер орудия 1…18 по виду предмета 50…67.
pub(super) fn weapon_no(kind: u8) -> Option<u8> {
    kind.checked_sub(49).filter(|k| (1..=18).contains(k))
}

/// Вид 68. В ключах CacheData и Lang имя описания одно, даже если скрипт
/// переименовал конкретный предмет. Строки берём на языке клиента. У орудия с особым модулем за именем стоит картинка
/// модуля: имя — самое длинное начало, у которого есть название.
fn custom_weapon<'a>(it: &'a ItemInfo, lang: &dyn Fn(&str) -> Option<String>) -> Option<&'a str> {
    if it.kind != 68 {
        return None;
    }
    let full = (it.icon.as_deref()?.strip_prefix("Bm.Items.2W")).filter(|s| !s.is_empty())?;
    let ends = (1..=full.len()).rev().filter(|&i| full.is_char_boundary(i));
    ends.map(|i| &full[..i])
        .find(|name| lang(&format!("Items.Weapon.Name.{name}")).is_some())
        .or(Some(full))
}

/// Буквы типов корпуса 0…5 в ключе значка.
const HULL_LETTERS: [&str; 6] = ["R", "W", "P", "T", "L", "D"];

/// Тип корабля корпуса 0…6 → ключ `Items.Hull.ShipType.<…>`.
const SHIP_TYPES: [&str; 7] = [
    "Ranger",
    "Warrior",
    "Pirate",
    "Transport",
    "Liner",
    "Diplomat",
    "Kling",
];

/// «Графика доминаторов» игрока: значки оборудования 43…49 — как у
/// доминаторов. Ставит игра при каждом `Me`.
pub static DOM_LOOK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Поставить [`DOM_LOOK`] по виду игрока.
pub fn set_dom_look(me: Option<&mv_proto::MeView>) {
    let on = me.is_some_and(|m| m.health_fx & 4 != 0);
    DOM_LOOK.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Порог «требует ремонта» партии (`MeView::limits`), % — биты `f32`. Ставит игра при каждом `Me`, как [`DOM_LOOK`].
static REPAIR_BELOW: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(90.0f32.to_bits());

/// Поставить порог ремонта по виду игрока.
pub fn set_repair_limit(me: Option<&mv_proto::MeView>) {
    let below = me.map_or_else(Default::default, |m| m.limits).repair;
    REPAIR_BELOW.store(below.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// Состояние ниже — предмет «требует ремонта», %.
pub fn repair_limit() -> f32 {
    f32::from_bits(REPAIR_BELOW.load(std::sync::atomic::Ordering::Relaxed))
}

/// Ключ значка без окончания `i` / `a` / `s`; тип корпуса — из протокола 9 (без него — `R`).
pub fn icon_key(it: &ItemInfo) -> Option<String> {
    icon_key_with(it, DOM_LOOK.load(std::sync::atomic::Ordering::Relaxed))
}

/// [`icon_key`] с явной «графикой доминаторов» `dom`.
pub fn icon_key_with(it: &ItemInfo, dom: bool) -> Option<String> {
    // Виды 69–72, 74 — ключ от сервера.
    if let Some(key) = &it.icon {
        return Some(key.clone());
    }
    let k = it.kind;
    if let Some(name) = k
        .checked_sub(43)
        .and_then(|i| GEAR_NAMES.get(usize::from(i)))
    {
        return Some(if it.maker == 5 || dom {
            format!("Bm.Items.2{name}Kling0")
        } else {
            format!("Bm.Items.2{name}{}", it.tech.max(1) - 1)
        });
    }
    if let Some(w) = weapon_no(k) {
        return Some(format!("Bm.Items.2W{w:02}"));
    }
    if k == HULL {
        let owner = OWNERS.get(usize::from(it.maker)).unwrap_or(&"None");
        let t = it
            .hull_type
            .and_then(|t| HULL_LETTERS.get(usize::from(t)))
            .unwrap_or(&"R");
        return Some(format!("Bm.Items.2Hull_{owner}_{t}_"));
    }
    // Зонд: `Bm.Items.2Satellite<тип>_` (тип — протокол 64).
    if k == 73 {
        return Some(format!("Bm.Items.2Satellite{}_", it.probe.unwrap_or(0)));
    }
    let art = k
        .checked_sub(8)
        .and_then(|i| ART_NAMES.get(usize::from(i)))?;
    Some(format!("Bm.Items.2{art}_"))
}

pub fn level_key(it: &ItemInfo) -> Option<String> {
    ((42..=68).contains(&it.kind) && (1..=8).contains(&it.tech))
        .then(|| format!("Bm.FormShop2.2SlotLevel{}", it.tech))
}

/// Название предмета по строкам `Lang.dat`; тип корабля корпуса — из протокола 9 (нет — пусто);
/// артефакты — пусто (ключей их названий в спецификации нет).
pub fn name(it: &ItemInfo, lang: &dyn Fn(&str) -> Option<String>) -> String {
    // Виды 69–72, 74 — название от сервера.
    if let Some(n) = &it.name {
        return n.clone();
    }
    let k = it.kind;
    // Зонд: `Items.Satellite.Name` + тип + «-» + (номер предмета mod 100) + 1.
    if k == 73 {
        let t = it.probe.unwrap_or(0);
        return format!(
            "{} {}-{}",
            lang("Items.Satellite.Name").unwrap_or_default(),
            lang(&format!("Items.Satellite.{t}.Name")).unwrap_or_default(),
            it.id % 100 + 1
        );
    }
    // Товар — рыночное имя; артефакт — `Artefacts.<вид>.Name`.
    if k <= 7 {
        return lang(&format!("Items.Goods.Name.{}", k + 1)).unwrap_or_default();
    }
    if let Some(art) = k.checked_sub(8).and_then(|i| ART_NAMES.get(usize::from(i))) {
        return lang(&format!("Artefacts.{art}.Name")).unwrap_or_default();
    }
    let typed = |base: &str, tech: u8| {
        lang(&format!("{base}.Name")).unwrap_or_default().replace(
            "<Type>",
            &lang(&format!("{base}.Type.{tech}")).unwrap_or_default(),
        )
    };
    if let Some(gear) = k
        .checked_sub(43)
        .and_then(|i| GEAR_NAMES.get(usize::from(i)))
    {
        let base = format!("Items.{gear}");
        if it.maker == 5 {
            return lang(&format!("{base}.KlingName")).unwrap_or_default();
        }
        return typed(&base, it.tech);
    }
    if let Some(w) = custom_weapon(it, lang) {
        return lang(&format!("Items.Weapon.Name.{w}")).unwrap_or_default();
    }
    if let Some(w) = weapon_no(k) {
        return lang(&format!("Items.Weapon.Name.{w}")).unwrap_or_default();
    }
    if k == HULL {
        // Корпуса вне типов 0…6 (флагман, особый) — `<ShipType>` пустой.
        let ship = it
            .ship_type
            .and_then(|t| SHIP_TYPES.get(usize::from(t)))
            .and_then(|st| lang(&format!("Items.Hull.ShipType.{st}")))
            .unwrap_or_default();
        return typed("Items.Hull", it.tech).replace("<ShipType>", &ship);
    }
    String::new()
}

/// Полная цена покупки: `max(1, цена − ремонт)` — поле `buy` протокола 9; без него — цена предмета.
pub fn full_price(it: &ItemInfo) -> u32 {
    it.buy.unwrap_or(it.price).max(1)
}

/// Цена покупки. `hull_sell` — остаточная цена своего корпуса: корпус, на который не хватает денег,
/// покупается с зачётом.
pub fn price(it: &ItemInfo, money: u64, hull_sell: Option<u32>) -> u32 {
    let p = full_price(it);
    match hull_sell {
        Some(old) if it.kind == HULL && u64::from(p) > money => p.saturating_sub(old).max(1),
        _ => p,
    }
}

/// Остаточная цена предмета с долей навыка торговли `percent`: действия — одинарной точности, как
/// у мира (`residual_with`).
pub fn residual(price: u32, repair: u32, percent: f64) -> u32 {
    let base = f64::from((f64::from(price.saturating_sub(repair)) * 0.01) as f32);
    (f64::from((base * percent) as f32).round_ties_even() as u32).max(1)
}

/// «Не по карману»: денег меньше цены (у корпуса — всегда с зачётом своего) или, если не корпус, места
/// меньше веса.
pub fn unaffordable(it: &ItemInfo, money: u64, free: i64, hull_sell: Option<u32>) -> bool {
    let cost = if it.kind == HULL {
        full_price(it).saturating_sub(hull_sell.unwrap_or(0)).max(1)
    } else {
        full_price(it)
    };
    money < u64::from(cost) || (it.kind != HULL && free < i64::from(it.size))
}

/// Цвет значения характеристики по умолчанию, лучше и хуже уровня.
const STAT_DEFAULT: &str = "255,240,100";
const STAT_BETTER: &str = "0,255,0";
const STAT_WORSE: &str = "255,0,0";
/// Серый строк состояния.
const STATE_GRAY: &str = "127,127,127";

/// Метки шаблонов характеристик: чего нет у предмета — прочерк, чтобы метка не осталась в тексте.
/// Цвет приписки «от корабля».
const SHIP_ADD: &str = "255,167,84";

const STAT_LABELS: [&str; 23] = [
    "Capacity",
    "Fuel",
    "Speed",
    "Parsec",
    "Radius",
    "Percent",
    "RecoverHitPoints",
    "PickUpSize",
    "SpeedMin",
    "SpeedMax",
    "Size",
    "MaxSize",
    "HitProtect",
    "FragilityE",
    "FragilityS",
    "FragilityM",
    "MinDamage",
    "MaxDamage",
    "Bonus",
    "Count",
    "MaxCount",
    "CntShots",
    "CntAttacks",
];

/// Число характеристики: целое без дробной части, иначе одна цифра после запятой.
fn stat_number(v: f32) -> String {
    if (v - v.round()).abs() < 0.05 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

/// Виды с износом: полоса прочности и строка состояния карточки.
pub fn wears(kind: u8) -> bool {
    matches!(kind, 8 | 10..=22 | 26..=34 | 39..=41 | 43..=68 | 73)
}

/// Число характеристики цветом: лучше, хуже, по умолчанию.
fn tone_color(tone: i8) -> &'static str {
    match tone {
        1.. => STAT_BETTER,
        0 => STAT_DEFAULT,
        _ => STAT_WORSE,
    }
}

/// Готовая приписка микромодуля орудия: `+N` — зелёным, `-N` (и `-0`) — красным.
fn gun_add(it: &ItemInfo, label: &str) -> String {
    let find = |(l, t): &(String, String)| (l == label).then(|| t.clone());
    it.gun_add
        .iter()
        .find_map(find)
        .map_or_else(String::new, |t| {
            let color = tone_color(if t.starts_with('-') { -1 } else { 1 });
            format!("<color={color}>{t}</color>")
        })
}

/// Строки характеристик карточки: шаблон `Lang.dat` по виду (особый — [`ItemInfo::text_key`]), метки — значениями цветом: совпадает с «по
/// уровню» — по умолчанию, лучше — зелёным, хуже — красным (у восприимчивости корпуса лучше — меньше); у прочности
/// корпуса не больше половины веса — жёлтым; у ёмкости бака и чисел орудия цвет решает сервер (`ItemStat::tone`), прибавка
/// микромодуля орудия — в метке `<Bonus>` и за дальностью. У орудия — новой строкой `Items.Weapon.AddText` «Тип: `<WeaponType>`»:
/// класс урона `Items.Weapon.Type<DamageSet>` и буква уровня A…H в скобках, цветом значения. Затем описание особого модуля, подстановка данных скрипта и строка состояния ([`state_text`]).
pub fn stats_text(it: &ItemInfo, lang: &dyn Fn(&str) -> Option<String>) -> String {
    // Виды 69–74, включая зонд. Сервер подставляет характеристики экземпляра.
    if let Some(t) = &it.text {
        return card_markup(&format!("{t}{}", state_text(it, lang)));
    }
    let k = it.kind;
    let gear = gear_name(k);
    let key = match (gear, weapon_no(k)) {
        (Some(g), _) if it.maker == 5 => format!("Items.{g}.KlingText"),
        (Some(g), _) => format!("Items.{g}.Text"),
        (None, Some(w)) => format!("Items.Weapon.Text.{w}"),
        _ if k == 68 => match custom_weapon(it, lang) {
            Some(w) => format!("Items.Weapon.Text.{w}"),
            None => return String::new(),
        },
        _ if k == HULL => "Items.Hull.Text".into(),
        // Товар — `Items.Goods.Text.<n + 1>`, артефакт — `Artefacts.<вид>.Text`.
        _ if k <= 7 => format!("Items.Goods.Text.{}", k + 1),
        _ => match k.checked_sub(8).and_then(|i| ART_NAMES.get(usize::from(i))) {
            Some(art) => format!("Artefacts.{art}.Text"),
            None => return String::new(),
        },
    };
    let own = it.text_key.as_deref().and_then(lang);
    let mut t = own.unwrap_or_else(|| lang(&key).unwrap_or_default());
    // Абзац серии корпуса — перед строками, через пробел.
    if let Some((_, s)) = it
        .series
        .as_ref()
        .filter(|(_, s)| k == HULL && !s.is_empty())
    {
        t = format!("{s} {t}");
    }
    let weight = it
        .stats
        .iter()
        .find(|s| s.label == "MaxSize")
        .map(|s| s.value);
    for st in &it.stats {
        let (mm, special) = it
            .module_add
            .iter()
            .find(|a| a.0 == st.label)
            .map_or((0, 0), |a| (a.1, a.2));
        // Число — без приписки микромодуля: у брони, приборов и двигателя его
        // вычитаем здесь, для сканера и защиты сервер уже передаёт Percent без него.
        let value = if st.label == "Percent" {
            st.value
        } else {
            st.value - mm as f32
        };
        let lower_better = st.label.starts_with("Fragility");
        let color = match st.level {
            _ if st.tone.is_some() => tone_color(st.tone.unwrap_or(0)),
            _ if st.label == "Size" && weight.is_some_and(|w| value <= w / 2.0) => "254,217,7",
            Some(l) if (value - l).abs() < 0.05 => STAT_DEFAULT,
            Some(l) if (value > l) != lower_better => STAT_BETTER,
            Some(_) => STAT_WORSE,
            None => STAT_DEFAULT,
        };
        let mut v = format!("<color={color}>{}</color>", stat_number(value));
        if mm != 0 {
            let color = if mm > 0 { STAT_BETTER } else { STAT_WORSE };
            v.push_str(&format!("<color={color}>{mm:+}</color>"));
        }
        if special != 0 {
            v.push_str(&format!("<color={SHIP_ADD}>{special:+}</color>"));
        }
        v.push_str(&gun_add(it, &st.label));
        // Приписка «от корабля» — оранжевым сразу за числом.
        if let Some((_, add)) = it.ship_add.iter().find(|a| a.0 == st.label) {
            v.push_str(&format!("<color={SHIP_ADD}>{add}</color>"));
        }
        t = t.replace(&format!("<{}>", st.label), &v);
    }
    // `<Bonus>` орудия — прибавка микромодуля и приписка «от корабля» к урону; нет их — пусто.
    let ship = it
        .ship_add
        .iter()
        .find(|a| a.0 == "Bonus")
        .map(|(_, add)| format!("<color={SHIP_ADD}>{add}</color>"))
        .unwrap_or_default();
    t = t.replace("<Bonus>", &format!("{}{ship}", gun_add(it, "Bonus")));
    for l in STAT_LABELS {
        t = t.replace(&format!("<{l}>"), "—");
    }
    // Тип орудия: класс — первое слово `DamageSet` вида (`Energy`, `Splinter`, `Missile`), буква — уровень.
    let stats_key = weapon_no(k)
        .map(|w| format!("Items.Weapon.Stats.{w}.DamageSet"))
        .or_else(|| {
            custom_weapon(it, lang).map(|w| format!("Items.Weapon.CustomWeapon.{w}.DamageSet"))
        });
    if let Some(stats_key) = stats_key
        && let Some(add) = lang("Items.Weapon.AddText")
    {
        let class = lang(&stats_key).unwrap_or_default();
        let class = class
            .split([',', ' '])
            .find(|s| !s.is_empty())
            .unwrap_or("Energy");
        if let Some(name) = lang(&format!("Items.Weapon.Type{class}")) {
            let letter = char::from(b'A' + it.tech.clamp(1, 8) - 1);
            let v = format!("<color={STAT_DEFAULT}>{name} ({letter})</color>");
            t = format!("{t}\n{}", add.replace("<WeaponType>", &v));
        }
    }
    // Описание особого модуля — готовое от сервера, до строки состояния.
    if let Some(m) = &it.mods {
        t.push_str(m);
    }
    // Данные скрипта — во весь собранный текст.
    for (label, v) in &it.data {
        t = t.replace(
            &format!("<{label}>"),
            &format!("<color={STAT_DEFAULT}>{v}</color>"),
        );
    }
    t.push_str(&state_text(it, lang));
    // `<br>` — перевод строки, `<ll>` — перевод, пробел, перевод.
    card_markup(&t)
}

/// Имя вида оборудования 43…49 в ключах.
fn gear_name(kind: u8) -> Option<&'static str> {
    let i = kind.checked_sub(43)?;
    GEAR_NAMES.get(usize::from(i)).copied()
}

/// Строка состояния, каждая часть — с новой строки: предмет не по знанию техники игрока (`unfit`) или сломан, а
/// чинить его игрок не умеет (кроме бака и двигателя), — «(использование недоступно)» красным, и всё; иначе «(ремонт
/// недоступен)» серым, если чинить не умеет, и состояние: сломан — красным, прочее — [`wear_line`]. Виды без износа —
/// ничего.
fn state_text(it: &ItemInfo, lang: &dyn Fn(&str) -> Option<String>) -> String {
    let k = it.kind;
    if !wears(k) {
        return String::new();
    }
    let line = |key: &str, color: &str| {
        lang(key).map_or_else(String::new, |t| format!("\n<color={color}>{t}</color>"))
    };
    if it.unfit || (it.broken && it.no_repair && !matches!(k, TANK | ENGINE)) {
        return line("Items.Equpments.CanNotBeUsed", STAT_WORSE);
    }
    let mut out = String::new();
    if it.no_repair {
        out.push_str(&line("Items.Equpments.CanNotBeRepaired", STATE_GRAY));
    }
    if it.broken {
        let key = match (gear_name(k), it.text_key.as_deref()) {
            (Some(g), _) => format!("Items.{g}.Broken"),
            (None, Some(own)) if k == 8 => own.replace(".Text", ".Broken"),
            _ if k == 73 => "Items.Satellite.Broken".into(),
            _ => match k.checked_sub(8).and_then(|i| ART_NAMES.get(usize::from(i))) {
                Some(art) => format!("Artefacts.{art}.Broken"),
                None => "Items.Weapon.Broken".into(),
            },
        };
        out.push_str(&line(&key, STAT_WORSE));
    } else if let Some((key, color)) = wear_line(it) {
        out.push_str(&line(key, color));
    }
    out
}

/// Строка усиления артефакта — последней в карточке, через пустую строку: только у
/// целого артефакта и только на экранах корабля, сканера и ангара. `gear` — снаряжение корабля экрана. Нужный усилитель
/// надет (целый или нет — неважно) — у надетого артефакта «получает бонус», у прочих «может»; усилитель лежит в трюме —
/// «может»; нет его — пусто.
pub fn boost_text(
    it: &ItemInfo,
    gear: &[ItemInfo],
    lang: &dyn Fn(&str) -> Option<String>,
) -> String {
    let Some(kind) = it.art_kind.filter(|k| *k < 64 && !it.broken) else {
        return String::new();
    };
    let mut amps = gear.iter().filter(|g| g.amp & (1 << kind) != 0);
    let Some(first) = amps.next() else {
        return String::new();
    };
    let on = first.installed || amps.any(|g| g.installed);
    let key = if on && it.installed {
        "Artefacts.TextArtGettingBoost"
    } else {
        "Artefacts.TextArtCanGetBoost"
    };
    lang(key).map_or_else(String::new, |t| card_markup(&format!("\n \n{t}")))
}

fn card_markup(text: &str) -> String {
    // В описании модулей сервер присылает U+2212. В шрифте карточки
    // этого знака нет, поэтому для штрафа нужен тот же '-' что в строке чисел.
    text.replace('−', "-")
        .replace("<br>", "\n")
        .replace("<ll>", "\n \n")
        .replace("<clr>", "<color=255,240,100>")
        .replace("<clrEnd>", "</color>")
}

/// Строка износа исправного предмета: ключ и цвет, пороги 20 % и 50 %; у артефактов и видов без износа её нет.
fn wear_line(it: &ItemInfo) -> Option<(&'static str, &'static str)> {
    if !wears(it.kind) || (8..=41).contains(&it.kind) {
        return None;
    }
    if it.condition < 20.0 {
        Some(("Items.Equpments.SmallDuration", "254,217,7"))
    } else if it.condition < 50.0 {
        Some(("Items.Equpments.AverageDuration", STATE_GRAY))
    } else {
        None
    }
}
