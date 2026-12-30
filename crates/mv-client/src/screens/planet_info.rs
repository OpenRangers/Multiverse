use super::trade_form::TradeView;
use crate::forms::Form;

const YELLOW: &str = "255,240,100";

/// Категория отношения 0…4 («война» … «отлично»): 0…9 → 0, 10…29 → 1, 30…59 → 2, 60…79 → 3, 80…100 → 4; вне
/// 0…100 — 2 «нормальное».
pub fn relation_type(r: i32) -> u8 {
    match r {
        0..10 => 0,
        10..30 => 1,
        30..60 => 2,
        60..80 => 3,
        80..=100 => 4,
        _ => 2,
    }
}

/// Целевое отношение сторон окна.
const RATIO: f64 = 1.623_036_6;

/// Размер окна стиля `2Simple` под текст без переноса: поля `WorkSubRect` 16, 65, 12, 15;
/// наименьший размер 250×0; углы рамки 119 + 121 по ширине и 66 + 61 по высоте, стороны — по 3 (`Bm.FormNote.2Simple*`);
/// затем ширина или высота растут на 10, пока отношение сторон не ближе 0,1 к 1,623.
pub fn window_size(text_w: i32, text_h: i32) -> (i32, i32) {
    fit_window(|_| (text_w, text_h))
}

/// Углы рамки `Bm.FormNote.2Simple*`: ширина и высота.
const CORNERS: (i32, i32) = (240, 127);

/// Размер по одной оси вверх до целых плиток рамки (сторона 3) при углах `c`.
fn round(v: i32, c: i32) -> i32 {
    c + ((v - c).max(0) + 2) / 3 * 3
}

/// Высота окна вверх до целых плиток рамки.
pub(super) fn tile_height(h: i32) -> i32 {
    round(h, CORNERS.1)
}

/// Размер окна планеты стиля 2Simple. Ширина рабочего поля задаёт перенос текста квеста.
pub(super) fn fit_window(extent: impl Fn(i32) -> (i32, i32)) -> (i32, i32) {
    // Кандидат — от наименьшего размера (углы рамки, но не уже `MinSize` 250), растёт сам, как у карточки магазина.
    let (mut cw, mut ch) = (CORNERS.0.max(250), CORNERS.1);
    let mut out = (cw, ch);
    for _ in 0..100 {
        let (text_w, text_h) = extent(round(cw, CORNERS.0) - 16 - 12);
        let w = round(cw.max(text_w + 16 + 12), CORNERS.0);
        let h = round(ch.max(text_h + 65 + 15), CORNERS.1);
        out = (w, h);
        let r = f64::from(w) / f64::from(h.max(1));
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

/// Заполнить окно, подогнать его размер под текст (`measure` — ширина строки с разметкой и высота строки шрифта
/// `Font.2Small`) и поставить в `(W − 10 − ширина, 10)`.
pub fn fill(
    f: &mut Form,
    v: &TradeView,
    lang: &dyn Fn(&str) -> Option<String>,
    measure: &dyn Fn(&str) -> (i32, i32),
) {
    // Многострочные тексты `Lang.dat` — ключи `<ключ>:0`, `<ключ>:1`, … подряд.
    let lines =
        |key: &str| -> Vec<String> { (0..).map_while(|i| lang(&format!("{key}:{i}"))).collect() };
    let y = |s: String| format!("<color={YELLOW}>{s}</color>");
    let title = lang("Planet.Civil.Info.TextNamePlanet")
        .unwrap_or_default()
        .replace("<Planet>", &v.planet);
    let race = lang(&format!("Race.Name.{}", v.race)).unwrap_or_default();
    let eco = lang(&format!("Economy.Name.{}", v.economy)).unwrap_or_default();
    let gov = lang(&format!("Goverment.Type.{}", v.government)).unwrap_or_default();
    let rel = v
        .relation
        .map(|r| relation_type(r).max(u8::from(v.main_pirate)))
        .map(|t| lang(&format!("Relations.Type.{t}")).unwrap_or_default());
    // `<Population>` = `Round(население / 1000)`, население в сейве — тысячи; без числа строки нет.
    let people = v.population.map(|p| population_millions(p).to_string());
    let mut text: Vec<String> = lines("Planet.Civil.Info.TextAboutPlanet")
        .into_iter()
        .filter(|l| people.is_some() || !l.contains("<Population>"))
        .map(|l| {
            l.replace("<Population>", &y(people.clone().unwrap_or_default()))
                .replace("<Race>", &y(race.clone()))
                .replace("<Economy>", &y(eco.clone()))
                .replace("<Goverment>", &y(gov.clone()))
                .replace("<Relation>", &y(rel.clone().unwrap_or_default()))
        })
        .collect();
    if v.relation.is_some_and(|r| relation_type(r) <= 1) {
        text.extend(lines("Planet.Civil.Info.BadDopInfo"));
    }
    f.set_text("PanelInfo_Name", &title);
    let text_w = text.iter().map(|l| measure(l).0).max().unwrap_or(0);
    let text_h = text.len() as i32 * measure("").1;
    let (win_w, win_h) = window_size(text_w, text_h);
    // Рабочее поле 2Simple и верхний отступ надписи.
    // На Земле верх всех пяти строк при отступе 5 оказывался на 3 точки ниже.
    if let Some(id) = f.find("PanelInfo_Text") {
        f.nodes[id].text = text;
        f.nodes[id].pos = (16, 65 + 2);
        f.nodes[id].size = (win_w - 16 - 12, win_h - 65 - 15);
    }
    if let Some(id) = f.find("PanelInfo") {
        f.nodes[id].size = (win_w, win_h);
    }
    f.set_active("PanelInfo", true);
    // Эмблема: `Race.Emblem.2<имя>` по центру ящика 40×40 в точке `(ширина − 48, высота − 37)` окна, без
    // масштаба; имя — с сервера (протокол 100), нет — эмблемы нет.
    if let Some(n) = &v.emblem {
        f.set_image("PanelInfo_Race", &format!("Bm.Race.Emblem.2{n}"));
    }
    f.set_active("PanelInfo_Race", v.emblem.is_some());
    if let Some(id) = f.find("PanelInfo") {
        let (w, h) = f.nodes[id].size;
        f.nodes[id].pos = (f.size.0 - 10 - w, 10);
        if let Some(e) = f.find("PanelInfo_Race") {
            f.nodes[e].pos = (w - 48, h - 37);
            f.nodes[e].size = (40, 40);
        }
        f.relayout();
    }
}

/// Round в карточках планеты округляет половины к чётному (Новые Фивы, 19 марта).
pub(super) fn population_millions(thousands: u32) -> u32 {
    (f64::from(thousands) / 1000.0).round_ties_even() as u32
}
