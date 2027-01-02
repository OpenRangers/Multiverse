//! Карточка корабля `InfoShip` при наведении в космосе: окно формы `ML.StarMap` с
//! рамкой `Style.Window.2Simple` — имя, портрет, эмблема, пары «подпись — значение» по центру рабочей области, полоса
//! прочности вверху; размер окна — по строкам и плиткам рамки, место — по третям экрана от объекта под мышью.
//!
//! Данные — [`Card`]. Скорость, защиту, отношение, эмблему, скан и ширину полосы считает мир;
//! пока их нет — строки скрыты, корпус — `???` (у своего корабля — числа), полоса — 64 точки с отметкой в конце.

use crate::forms::{Form, Kind, SplitNl, build, res::Res};
use mv_media::aft::{self, Font};

/// Что показывает карточка.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    /// Полное имя; напарник — строкой «-партнёр-» под ним.
    pub name: String,
    pub partner: bool,
    /// Ключ картинки портрета (`Bm.ShipP.*`) и эмблемы.
    pub portrait: Option<String>,
    pub emblem: Option<String>,
    /// Строка типа (у станции нет).
    pub kind: Option<String>,
    pub speed: Option<i32>,
    /// Виден сканером игрока, или это сам игрок, напарник, транклюкатор.
    pub open: bool,
    pub hull: i32,
    pub hull_max: i32,
    pub defense: Option<i32>,
    pub armor: Option<i32>,
    pub scan: Option<mv_proto::ShipScan>,
    pub win: Option<i32>,
    /// Уровень отношения к игроку 0…4 (`Relations.Type.<N>`).
    pub relation: Option<u8>,
    /// Ширина полосы прочности (64 — без скана).
    pub bar: i32,
    /// Действующая программа 6…11 на доминаторе — красная строка под именем.
    pub program: Option<u8>,
    /// Рейнджер или пират в тюрьме — красная строка «(арестован)» `FormHangar.Prison` под именем.
    pub prison: bool,
    /// Строки эффектов: вид состояния и сила в скобках (`None` — без силы).
    pub effects: Vec<(u8, Option<i32>)>,
    /// Строки состояния особых сведений скриптов — после строк эффектов.
    pub status: Vec<String>,
}

/// Ключ строки эффекта по виду состояния мира (`effects.rs`): 5 усиление, 1 кислота, 0 шок, 2 магнит.
fn effect_key(kind: u8) -> Option<&'static str> {
    Some(match kind {
        5 => "FormInfo.ISEBWBuff",
        1 => "FormInfo.ISEAcid",
        0 => "FormInfo.ISECharged",
        2 => "FormInfo.ISEMagnetic",
        _ => return None,
    })
}

/// Текст значения `InfoShipEffects`: строки через перевод строки, сила — « (N)»; строк нет — `None`.
fn effects_text(c: &Card, lang: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let lines: Vec<String> = c
        .effects
        .iter()
        .filter_map(|(k, n)| {
            let t = lang(effect_key(*k)?)?;
            Some(match n {
                Some(n) => format!("{t} ({n})"),
                None => t,
            })
        })
        .chain(c.status.iter().cloned())
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Карточка из готовых значений сервера (`ShipInfo.card`, `HangarShip.card`); портрет и тюрьму ставит вызывающий.
pub fn from_proto(c: &mv_proto::ShipCard) -> Card {
    Card {
        name: c.name.clone(),
        partner: c.partner,
        portrait: None,
        emblem: c.emblem.clone(),
        kind: c.kind.clone(),
        speed: Some(c.speed),
        open: c.open,
        hull: c.hull,
        hull_max: c.hull_max,
        defense: Some(c.defense),
        armor: c.armor,
        scan: c.scan,
        win: c.win,
        relation: c.relation,
        bar: c.bar,
        program: c.program,
        prison: false,
        effects: c.effects.clone(),
        status: c.status.clone(),
    }
}

/// Показанная карточка: данные, центр и размер объекта под мышью на экране.
pub type Shown = (Card, (i32, i32), (i32, i32));

/// При наведении на панель напарников опорная точка лежит в центре вида.
/// У летящего и у севшего корабля низ окна на одной высоте.
pub fn partner_at_center(card: Card, (w, h): (f32, f32)) -> Shown {
    (card, (w as i32 / 2, h as i32 / 2), (0, 0))
}

/// Высота пары «подпись — значение» (данные формы: надписи по 15).
const ROW: i32 = 15;
/// Половина эмблемы 35×35.
const HALF_EMBLEM: i32 = 35 / 2;
/// Цвет имени, «напарника», прочности на половине и меньше.
const NAME: &str = "57,239,255";
const PARTNER: &str = "255,240,100";
const WEAK: &str = "255,166,0";
/// Строка программы на доминаторе — красная.
const PROGRAM: &str = "255,0,0";
/// Программы по номерам.
const PROGRAMS: [&str; 12] = [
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

pub fn tiles(w: i32, h: i32) -> (i32, i32) {
    let w = w.max(250);
    let w = if w <= 240 {
        240
    } else {
        240 + (w - 240 + 2) / 3 * 3
    };
    let h = if h <= 127 {
        127
    } else {
        127 + (h - 127 + 2) / 3 * 3
    };
    (w, h)
}

/// Раскладка окна: `l`, `p` — ширины самой длинной подписи и значения, `rows` — сумма высот пар, `bar` —
/// ширина полосы прочности. Итог — размер окна и левый верх блока строк.
pub fn layout(l: i32, p: i32, rows: i32, bar: i32) -> ((i32, i32), (i32, i32)) {
    let w0 = l + p + HALF_EMBLEM + 28;
    let mut target = 127;
    let mut size = tiles(w0, target.max(rows + 80));
    for _ in 0..100 {
        if f64::from(size.0) / f64::from(size.1) <= 1.623 + 0.1 {
            break;
        }
        target += 10;
        size = tiles(w0, target.max(rows + 80));
    }
    let size = tiles(size.0.max(157 + bar), size.1);
    let x0 = 16 + (size.0 - 28) / 2 - (l + p + HALF_EMBLEM) / 2;
    let y0 = 65 + (size.1 - 80) / 2 - rows / 2;
    (size, (x0, y0))
}

/// Место окна `card` на экране `screen`: от центра объекта `at` и его размера `obj`, экран — по третям.
pub fn place(screen: (i32, i32), at: (i32, i32), obj: (i32, i32), card: (i32, i32)) -> (i32, i32) {
    if !super::settings::live().dynamic_tips_pos {
        return (10, 10);
    }
    let (sw, sh) = screen;
    let (x, y) = at;
    let (ow, oh) = (obj.0 / 2, obj.1 / 2);
    let (cw, ch) = card;
    let (left, right) = (x <= sw / 3, x >= 2 * (sw / 3));
    let (px, py) = if !left && !right {
        // Средняя треть: по центру объекта; в верхней половине — под ним (не влезает
        // — над ним), иначе над ним. Центр объекта считает вызывающий: `Round` положения минус целый центр вида.
        let py = if y < sh / 2 {
            let below = y + oh;
            if below + ch > sh - 10 {
                (y - oh - ch).max(10)
            } else {
                below
            }
        } else {
            y - oh - ch
        };
        (x - cw / 2, py)
    } else {
        let px = if left { x + ow } else { x - ow - cw };
        let py = if y <= sh / 3 {
            y + oh
        } else if y >= 2 * (sh / 3) {
            y - oh - ch
        } else {
            y - ch / 2
        };
        (px, py)
    };
    (px, py)
}

/// Форма карточки: `ML.StarMap` под размер экрана, видно только окно `InfoShip`.
pub fn build_form(res: &Res, size: (i32, i32)) -> Option<Form> {
    build_form_for(res, size, "InfoShip")
}

/// Форма вида системы, в которой видно только окно-подсказку `window` (`InfoShip`, `InfoStar`, `InfoPlanet`).
/// Предки окна — во весь экран: панель `MainPanel` в форме 1024×768, и карточка правее 1024 или ниже 768 (на
/// 1920×1080 — правая треть экрана) обрезалась её краем.
pub fn build_form_for(res: &Res, size: (i32, i32), window: &str) -> Option<Form> {
    let mut f = build::build(&res.cfg, "StarMap")?;
    f.layout(size.0, size.1, &|k| res.frame(k));
    let win = f.find(window)?;
    let mut cur = win;
    while let Some(p) = f.nodes[cur].parent {
        for c in f.nodes[p].children.clone() {
            if c != cur {
                f.nodes[c].active = false;
            }
        }
        f.nodes[p].active = true;
        let r = f.nodes[p].rect;
        f.nodes[p].size = (size.0 - r.x, size.1 - r.y);
        cur = p;
    }
    f.nodes[win].active = true;
    // Портрет — картинкой по ключу, вписанной в 43×43 (в данных — буфер кода).
    if window == "InfoShip"
        && let Some(id) = f.find("InfoShipImage2")
    {
        f.nodes[id].kind = Kind::Image;
        f.nodes[id].p.insert("MvFit".into(), "43".into());
    }
    f.relayout();
    Some(f)
}

/// Ширина текста шрифтом (подписи — `Font.2Small`, значения — `Font.2Normal`).
pub type TextWidth<'a> = &'a dyn Fn(&str) -> i32;

/// Расы по номеру (подписи `Race.Name.<раса>`, эмблемы `Bm.Race.Emblem.2<раса>`).
const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];

pub fn fill_planet(
    f: &mut Form,
    o: &mv_proto::StarObject,
    pic: Option<(crate::gfx::TexId, (u32, u32))>,
    lang: &dyn Fn(&str) -> Option<String>,
    widths: (TextWidth, TextWidth),
    place: &dyn Fn((i32, i32)) -> (i32, i32),
) {
    let mv_proto::StarObjectKind::Planet {
        owner,
        race,
        economy,
        relation,
        population,
        government,
        ..
    } = &o.kind
    else {
        return;
    };
    let race_name = RACES.get(usize::from(*race)).copied().unwrap_or("People");
    let get = |k: String| lang(&k).unwrap_or_default();
    f.set_text("InfoPlanetName", &card_name(&o.name));
    f.set_text("InfoPlanetOwner", &get(format!("Race.Name.{race_name}")));
    f.set_text(
        "InfoPlanetPop",
        &super::planet_info::population_millions(*population).to_string(),
    );
    f.set_text("InfoPlanetEco", &get(format!("Economy.Name.{economy}")));
    f.set_text(
        "InfoPlanetGov",
        &get(format!("Goverment.Type.{government}")),
    );
    f.set_text(
        "InfoPlanetRel",
        &relation
            .map(|r| get(format!("Relations.Type.{}", r.min(4))))
            .unwrap_or_default(),
    );
    if let Some(id) = f.find("InfoPlanetImage") {
        let n = &mut f.nodes[id];
        n.buf = pic;
        n.p.insert("MvFitAny".into(), "43".into());
    }
    if let Some(id) = f.find("InfoPlanetEmRace") {
        let key = match owner {
            Some(7) => Some(format!("GI,Bm.Race.Emblem.2PirateClan{race_name}")),
            Some(o) => RACES
                .get(usize::from(*o))
                .map(|r| format!("GI,Bm.Race.Emblem.2{r}")),
            None => None,
        };
        let n = &mut f.nodes[id];
        n.active = key.is_some();
        if let Some(k) = key {
            n.p.insert("Image".into(), k);
        }
    }
    const LABELS: [&str; 5] = ["IPOwner", "IPPop", "IPEco", "IPGov", "IPRel"];
    const VALUES: [&str; 5] = [
        "InfoPlanetOwner",
        "InfoPlanetPop",
        "InfoPlanetEco",
        "InfoPlanetGov",
        "InfoPlanetRel",
    ];
    let text_of = |f: &Form, n: &str| {
        f.find(n)
            .map(|id| f.nodes[id].text.concat())
            .unwrap_or_default()
    };
    let col = |names: &[&str], w: &dyn Fn(&str) -> i32| {
        names
            .iter()
            .map(|n| w(&text_of(f, n)) + 4)
            .max()
            .unwrap_or(0)
    };
    let (l, p) = (col(&LABELS, widths.0), col(&VALUES, widths.1));
    let (w, h) = tiles((l + p + 17 + 28).max(250), 155);
    let x0 = 16 + (w - 28) / 2 - (l + p + 17) / 2;
    let y0 = 65 + (h - 80) / 2 - 37;
    for (i, (lab, val)) in LABELS.iter().zip(VALUES).enumerate() {
        let y = y0 + 15 * i as i32;
        if let Some(id) = f.find(lab) {
            let n = &mut f.nodes[id];
            n.pos = (x0, y);
            n.size = (l, 15);
            n.p.insert("AlignX".into(), "Right".into());
        }
        if let Some(id) = f.find(val) {
            let n = &mut f.nodes[id];
            n.pos = (x0 + l, y);
            n.size = (p, 15);
            n.p.insert("AlignX".into(), "Left".into());
        }
    }
    if let Some(id) = f.find("InfoPlanetName") {
        f.nodes[id].size = (w - 87, 43);
    }
    if let Some(id) = f.find("InfoPlanetEmRace") {
        f.nodes[id].pos = (w - 48, h - 42);
    }
    if let Some(win) = f.find("InfoPlanet") {
        f.nodes[win].size = (w, h);
        let wh = (w, h);
        let (x, y) = place(wh);
        let pa = f.nodes[win].parent.map_or((0, 0), |p| f.nodes[p].abs);
        f.nodes[win].pos = (x - pa.0, y - pa.1);
    }
    f.relayout();
}

/// Расы по номеру жителей и владельца (`Race.Name.<…>`): 0…4 — расы, 5 — доминаторы, 6 — никто, 7 — пираты.
const RACE_KEYS: [&str; 8] = [
    "Maloc",
    "Peleng",
    "People",
    "Fei",
    "Gaal",
    "Kling",
    "None",
    "PirateClan",
];

/// Описание планеты для `InfoStd`: главная пиратская — `MainPiratePlanet` (захвачена —
/// `…Alt`); дальше по владельцу: расы и пираты — `Civil`, доминаторы — `Kling`, никто — `NotCivil`. Строки ключа —
/// `<ключ>:0…` через перевод строки; подстановки — цветом 255,240,100, клетки 0 — `-` без цвета; у необитаемой при
/// оценке клада от сервера — новой строкой `Planet.NotCivil.Treasure.<уровень>`. Особая фракция (протокол 140): у
/// обитаемой планеты своей фракции — `Planet.<фракция>.Info.TextAboutPlanet`, иначе фракции звезды `star.1` — так же
/// (правила 2 и 3); ключа нет в `Lang.dat` — по владельцу.
pub fn planet_std_text(
    o: &mv_proto::StarObject,
    star: (&str, &str),
    lang: &dyn Fn(&str) -> Option<String>,
) -> String {
    let mv_proto::StarObjectKind::Planet {
        race,
        main_pirate,
        economy,
        relation,
        population,
        government,
        holder,
        unexplored,
        treasure,
        faction,
        owner,
        ..
    } = &o.kind
    else {
        return String::new();
    };
    let (star, star_faction) = star;
    let has = |k: &str| lang(&format!("{k}:0")).is_some() || lang(k).is_some();
    let faction_key = [faction.as_str(), star_faction]
        .into_iter()
        .filter(|f| !*main_pirate && owner.is_some() && !f.is_empty())
        .map(|f| format!("Planet.{f}.Info.TextAboutPlanet"))
        .find(|k| has(k));
    let key = match (*main_pirate, *holder) {
        (true, 7) => "Planet.MainPiratePlanet.Info.TextAboutPlanet",
        (true, _) => "Planet.MainPiratePlanet.Info.TextAboutPlanetAlt",
        (false, 0..=4 | 7) => "Planet.Civil.Info.TextAboutPlanet",
        (false, 5) => "Planet.Kling.Info.TextAboutPlanet",
        _ => "Planet.NotCivil.Info.TextAboutPlanet",
    };
    let key = faction_key.as_deref().unwrap_or(key);
    let lines: Vec<String> = (0..).map_while(|i| lang(&format!("{key}:{i}"))).collect();
    let mut text = if lines.is_empty() {
        lang(key).unwrap_or_default()
    } else {
        lines.join("\n")
    };
    // Оценка клада анализатором — только у необитаемой.
    if let (6, Some(t)) = (*holder, treasure)
        && let Some(s) = treasure_line(*t, lang)
    {
        text.push('\n');
        text.push_str(&s);
    }
    let y = |s: String| format!("<color={PARTNER}>{s}</color>");
    let cells = |n: u32| {
        if n == 0 {
            "-".to_string()
        } else {
            y(n.to_string())
        }
    };
    let get = |k: String| lang(&k).unwrap_or_default();
    // У главной пиратской `<Race>` — владелец, у прочих — жители.
    let who = if *main_pirate { *holder } else { *race };
    let race_name = RACE_KEYS.get(usize::from(who)).copied().unwrap_or("None");
    text.replace("<Water>", &cells(unexplored[0]))
        .replace("<Land>", &cells(unexplored[1]))
        .replace("<Hill>", &cells(unexplored[2]))
        .replace("<Planet>", &y(o.name.clone()))
        .replace("<Star>", &y(star.to_string()))
        .replace("<Race>", &y(get(format!("Race.Name.{race_name}"))))
        .replace(
            "<Population>",
            &y(super::planet_info::population_millions(*population).to_string()),
        )
        .replace("<Economy>", &y(get(format!("Economy.Name.{economy}"))))
        .replace(
            "<Goverment>",
            &y(get(format!("Goverment.Type.{government}"))),
        )
        .replace(
            "<Relation>",
            &y(relation
                .map(|r| get(format!("Relations.Type.{}", r.min(4))))
                .unwrap_or_default()),
        )
}

/// Строка оценки клада необитаемой планеты: в карточке космоса и в окне «о планете» на её экране.
pub fn treasure_line(grade: u8, lang: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let name = ["Nothing", "Few", "Some", "Many", "Lots"][usize::from(grade.min(4))];
    lang(&format!("Planet.NotCivil.Treasure.{name}"))
}

/// Размер `InfoStd`: цель от наименьшего по рамке
/// 252×127; текст переносится по ширине `цель − 28`; окно — `(цель, max(цель, текст + 80))` по плиткам;
/// затем ширина или высота цели растут на 10, пока отношение сторон не ближе 0,1 к 1,6230366 (не больше 100 раз).
/// `text_h(w)` — высота текста при ширине переноса `w`.
pub fn std_size(text_h: &dyn Fn(i32) -> i32) -> (i32, i32) {
    simple_size(text_h)
}

pub fn simple_size(text_h: &dyn Fn(i32) -> i32) -> (i32, i32) {
    const RATIO: f64 = 1.623_036_6;
    let (mut cw, mut ch) = (252, 127);
    let mut out = (cw, ch);
    for _ in 0..100 {
        let (w, _) = tiles(cw, 0);
        // Высота надписи Auto включает поля по 2 точки.
        let (_, h) = tiles(0, ch.max(text_h(w - 28) + 4 + 80));
        out = (w, h);
        let r = f64::from(w) / f64::from(h);
        if r < RATIO - 0.1 {
            cw += 10;
        } else if r > RATIO + 0.1 {
            ch += 10;
        } else {
            break;
        }
    }
    out
}

/// Карточка `InfoStd` планеты: имя цветом 57,239,255 шириной `ш − 87`, живая картинка шара по центру (33, 31)
/// (больше 43×43 — уменьшается), описание [`planet_std_text`] на всю рабочую область `16,65 (ш − 28)×(в − 80)` по
/// центру; размер — [`std_size`]; `measure(текст, ширина)` — (строк, высота строки) `Font.2Small`.
pub fn fill_std_planet(
    f: &mut Form,
    o: &mv_proto::StarObject,
    star: (&str, &str),
    pic: Option<(crate::gfx::TexId, (u32, u32))>,
    lang: &dyn Fn(&str) -> Option<String>,
    measure: &dyn Fn(&str, i32) -> (i32, i32),
    place: &dyn Fn((i32, i32)) -> (i32, i32),
) {
    let text = planet_std_text(o, star, lang);
    fill_std(f, &o.name, &text, pic, measure, place);
}

/// Цвет имени задаётся меткой. Обычный TextColor округляется до RGB565.
pub(super) fn card_name(name: &str) -> String {
    // Внутренние метки, например цвет серии, сохраняются.
    name.split_nl()
        .map(|line| format!("<color={NAME}>{line}</color>"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Карточка `InfoStd`: имя цветом 57,239,255 шириной `ш − 87`; картинка — в буфер `InfoStdGB` (больше 43×43 —
/// уменьшается; `None` — без картинки); текст на всю рабочую область `16,65 (ш − 28)×(в − 80)` по центру; размер —
/// [`std_size`]. У астероида (протокол 38) имя и текст — готовые строки сервера.
pub fn fill_std(
    f: &mut Form,
    name: &str,
    text: &str,
    pic: Option<(crate::gfx::TexId, (u32, u32))>,
    measure: &dyn Fn(&str, i32) -> (i32, i32),
    place: &dyn Fn((i32, i32)) -> (i32, i32),
) {
    let (w, h) = std_size(&|tw| {
        let (n, lh) = measure(text, tw);
        n * lh
    });
    f.set_text("InfoStdName", &card_name(name));
    f.resize("InfoStdName", w - 87, 43);
    f.set_text("InfoStdText", text);
    f.move_to("InfoStdText", 16, 65);
    f.resize("InfoStdText", w - 28, h - 80);
    if let Some(id) = f.find("InfoStdText") {
        f.nodes[id].p.insert("AlignY".into(), "CenterEx".into());
    }
    // Шар — в буфер `InfoStdGB` (12,10 43×43, как `InfoStdImage`); картинки предмета здесь нет.
    if let Some(id) = f.find("InfoStdGB") {
        let n = &mut f.nodes[id];
        n.buf = pic;
        n.p.insert("MvFitAny".into(), "43".into());
    }
    f.set_active("InfoStdImage", false);
    if let Some(win) = f.find("InfoStd") {
        f.nodes[win].size = (w, h);
        let (x, y) = place((w, h));
        let pa = f.nodes[win].parent.map_or((0, 0), |p| f.nodes[p].abs);
        f.nodes[win].pos = (x - pa.0, y - pa.1);
    }
    f.relayout();
}

pub fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for ch in s.chars() {
        match ch {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Ширина текста без цветовых меток.
fn width(font: &Font, s: &str) -> i32 {
    let mut plain = String::new();
    let mut tag = false;
    for ch in s.chars() {
        match ch {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => plain.push(ch),
            _ => {}
        }
    }
    aft::layout(font, &plain).pen
}

/// Пары «подпись — значение» по порядку: узлы подписи и значения, ключ подписи, значение (нет — скрыта).
fn pairs(
    c: &Card,
    lang: &dyn Fn(&str) -> Option<String>,
) -> Vec<(&'static str, &'static str, &'static str, Option<String>)> {
    let weak = c.hull_max > 0 && c.hull * 2 <= c.hull_max;
    let paint = |s: String| {
        if weak {
            format!("<color={WEAK}>{s}</color>")
        } else {
            s
        }
    };
    let size = if c.open {
        let mut value = format!("{}/{}", paint(c.hull.to_string()), c.hull_max);
        if let Some(a) = c.scan {
            value.push_str(&format!(" + {}", a.repair));
        }
        value
    } else {
        paint("???".into())
    };
    // Броня есть только у открытого корабля и у напарника на плёнке; закрытый — только процент, и с
    // артефактом-сканером.
    let def = c.defense.map(|d| {
        let value = match c.armor {
            Some(a) => format!("{d}% + {a}"),
            None => format!("{d}%"),
        };
        if let Some(a) = c.scan.filter(|_| c.armor.is_some()) {
            format!("({}) {value}", a.mobility)
        } else {
            value
        }
    });
    // Урон: закрытый — `???`, без орудий в гнёздах — `0`, дефис серый.
    let damage = c.scan.map(|a| {
        if c.armor.is_none() {
            "???".into()
        } else if !a.armed {
            "0".into()
        } else {
            let (lo, hi) = a.damage;
            format!("({}) {lo}<color=127,127,127>-</color>{hi}", a.accuracy)
        }
    });
    let rel = c
        .relation
        .and_then(|r| lang(&format!("Relations.Type.{}", r.min(4))));
    vec![
        ("ISType", "InfoShipType", "FormInfo.ISType", c.kind.clone()),
        (
            "ISSpeed",
            "InfoShipSpeed",
            "FormInfo.ISSpeed",
            c.speed.map(|s| s.to_string()),
        ),
        ("ISSize", "InfoShipSize", "FormInfo.ISSize", Some(size)),
        ("ISDef", "InfoShipDef", "FormInfo.ISDef", def),
        ("ISDamage", "InfoShipDamage", "FormInfo.ISDamage", damage),
        ("ISRel", "InfoShipRel", "FormInfo.ISRel", rel),
        (
            "ISWin",
            "InfoShipWin",
            "FormInfo.ISWin",
            c.win.map(|n| format!("{n}%")),
        ),
        (
            "ISEffects",
            "InfoShipEffects",
            "FormInfo.ISEffects",
            effects_text(c, lang),
        ),
    ]
}

fn put(f: &mut Form, name: &str, pos: (i32, i32), size: Option<(i32, i32)>, on: bool) {
    if let Some(id) = f.find(name) {
        let n = &mut f.nodes[id];
        n.pos = pos;
        if let Some(s) = size {
            n.size = s;
        }
        n.active = on;
    }
}

/// Заполнить окно: тексты, строки, эмблема, полоса; окно — в точку `at` экрана (левый верх). Итог — размер окна.
pub fn fill(
    f: &mut Form,
    c: &Card,
    lang: &dyn Fn(&str) -> Option<String>,
    fonts: (&Font, &Font),
    place_at: &dyn Fn((i32, i32)) -> (i32, i32),
) -> Option<(i32, i32)> {
    let win = f.find("InfoShip")?;
    let (small, normal) = fonts;
    let mut name = card_name(&c.name);
    if c.partner
        && let Some(p) = lang("FormInfo.Partner")
    {
        name.push_str(&format!("\n<color={PARTNER}>{p}</color>"));
    }
    if let Some(t) = c
        .program
        .and_then(|k| PROGRAMS.get(usize::from(k)))
        .and_then(|n| lang(&format!("Programms.{n}.AddToShipInfo")))
    {
        name.push_str(&format!("\n<color={PROGRAM}>{t}</color>"));
    }
    if c.prison
        && let Some(t) = lang("FormHangar.Prison")
    {
        name.push_str(&format!("\n<color={PROGRAM}>{t}</color>"));
    }
    f.set_text("InfoShipName", &name);
    if let Some(id) = f.find("InfoShipImage2") {
        let n = &mut f.nodes[id];
        n.active = c.portrait.is_some();
        if let Some(k) = &c.portrait {
            n.p.insert("Image".into(), format!("GI,{k}"));
        }
    }
    let list = pairs(c, lang);
    let mut shown = Vec::new();
    let (mut l, mut p) = (0, 0);
    for (lab, val, key, v) in &list {
        let text = lang(key).unwrap_or_default();
        // Узлов нет — строки нет.
        match v.as_ref().filter(|_| f.find(lab).is_some()) {
            Some(v) => {
                l = l.max(width(small, &text));
                p = p.max(v.split('\n').map(|s| width(normal, s)).max().unwrap_or(0));
                f.set_text(lab, &text);
                f.set_text(val, v);
                // Многострочное значение (эффекты): «строк · высота строки + 2».
                let n = v.split('\n').count() as i32;
                let h = if n > 1 || *val == "InfoShipEffects" {
                    n * ROW + 2
                } else {
                    ROW
                };
                shown.push((*lab, *val, h));
            }
            None => {
                put(f, lab, (0, 0), None, false);
                put(f, val, (0, 0), None, false);
            }
        }
    }
    let rows = shown.iter().map(|x| x.2).sum();
    let bar = c.bar.clamp(32, 192);
    let ((w, h), (x0, y0)) = layout(l, p, rows, bar);
    let mut y = y0;
    for (lab, val, rh) in &shown {
        put(f, lab, (x0, y), Some((l, ROW)), true);
        put(f, val, (x0 + l, y), Some((p + 4, *rh)), true);
        if *val == "InfoShipEffects"
            && let Some(id) = f.find(val)
        {
            f.nodes[id].p.insert("WordWrap".into(), "True".into());
        }
        y += rh;
    }
    // Имя — по ширине окна: `ш − 12 − 60 − 15`.
    put(f, "InfoShipName", (60, 10), Some((w - 87, 43)), true);
    if let Some(id) = f.find("InfoShipEmRace") {
        let n = &mut f.nodes[id];
        n.pos = (w - 48, h - 42);
        n.active = c.emblem.is_some();
        if let Some(k) = &c.emblem {
            n.p.insert("Image".into(), format!("GI,{k}"));
        }
    }
    bar_fill(f, c, bar);
    // Окно — в точку экрана: место от родителя.
    let (ax, ay) = place_at((w, h));
    let parent_abs = f.nodes[win].parent.map_or((0, 0), |pp| f.nodes[pp].abs);
    let n = &mut f.nodes[win];
    n.pos = (ax - parent_abs.0, ay - parent_abs.1);
    n.size = (w, h);
    f.relayout();
    Some((w, h))
}

/// Полоса прочности: шапки, линия с видимой долей `прочность / вес` (без скана — вся), подложка; `bar` — ширина.
fn bar_fill(f: &mut Form, c: &Card, bar: i32) {
    let frac = if c.open && c.hull_max > 0 {
        (c.hull as f32 / c.hull_max as f32).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let parent = |f: &Form, n: &str| f.find(n).and_then(|id| f.nodes[id].parent);
    if let Some(outer) = parent(f, "InfoShipDurable").and_then(|p| f.nodes[p].parent) {
        f.nodes[outer].size = (2 * 17 + bar, 14);
    }
    let line_w = bar + 2;
    if let (Some(pp), Some(img)) = (parent(f, "InfoShipDurable"), f.find("InfoShipDurable")) {
        f.nodes[pp].size = (line_w, 4);
        f.nodes[img].pos = ((frac * line_w as f32).round() as i32 - 208, 0);
    }
    if let (Some(pp), Some(img)) = (
        parent(f, "InfoShipDurableBack"),
        f.find("InfoShipDurableBack"),
    ) {
        f.nodes[pp].size = (line_w, 4);
        f.nodes[img].pos = (bar + 1 - 210, 0);
    }
    // `2BarTopRight` (227×14) — весь корпус выемки: верхняя кромка, прорезь с прозрачной серединой и правый скат на
    // конце; правым краем у края внешней панели `2 · 17 + Б`, виден от конца левого ската `2BarTopLeft` (3 + 17). Прежде
    // окошко было `[Б, Б + 34]` — виден был только кусок корпуса, над полосой в рамке зияла дыра.
    if let (Some(pp), Some(img)) = (
        parent(f, "InfoShipDurableRight"),
        f.find("InfoShipDurableRight"),
    ) {
        const FROM: i32 = 3 + 17;
        let end = 2 * 17 + bar;
        f.nodes[pp].pos = (FROM, 0);
        f.nodes[pp].size = (end - FROM, 14);
        f.nodes[img].pos = (end - 227 - FROM, 0);
    }
}
