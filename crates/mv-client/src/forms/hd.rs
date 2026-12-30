//! Привязки HD по экранам: в данных их нет, их делает код каждого экрана. Таблица —
//! имя элемента → привязки. Экран без таблицы ничего не двигает. Есть таблица торговли и нижней панели.

use super::{Form, NodeId};

/// Привязка элемента.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// Размер `W × H`.
    Full,
    Cover,
    /// Ширина `W`.
    FullWidth,
    /// Ширина `+= ΔW`.
    Wider,
    /// `x += ΔW`.
    Right,
    /// `y += ΔH`.
    Down,
    /// `x += ΔW div 2`, `y += ΔH div 2`.
    Center,
    /// В точку `(x + ΔW, y)` (если `true`), иначе `(x, y)`.
    Point(i32, i32, bool),
}

use Anchor::*;

/// Экран торговли товарами `ML.GoodsShop`.
const GOODS_SHOP: &[(&str, &[Anchor])] = &[
    ("MainPanel", &[Full]),
    ("BGBuf", &[Full]),
    ("BGCity", &[Cover]),
    ("BGCity2", &[Cover]),
    ("BGShrLight", &[Full]),
    ("ADD_WarningSpace", &[Right, Down]),
    ("ADD_WarningMoney", &[Right, Down]),
    ("ADD_Space", &[Right, Down]),
    ("ADD_Money", &[Right, Down]),
    ("GS_Help", &[Down]),
    ("GoodsPanel", &[Center]),
    ("PanelPlanet", &[Right, Down]),
    // Кнопки разделов станции — как у планеты.
    ("PanelRuins", &[Right, Down]),
];

/// Нижняя панель `PanelMain`, общая для экранов планеты.
const PANEL_MAIN: &[(&str, &[Anchor])] = &[
    ("PanelMain", &[Full]),
    ("PM_PanelMsg", &[Wider, Down]),
    ("PM_WinMsg", &[Wider, Down]),
    ("PM_ImageBG", &[Point(0, 0, false), FullWidth]),
    ("PM_Ship", &[Right]),
    ("PM_Gal", &[Right]),
    ("PM_Quest", &[Right]),
    ("PM_WarningSpace", &[Right]),
    ("PM_WarningMoney", &[Right]),
    ("PM_Money", &[Right]),
    ("PM_FreeSpace", &[Right]),
    ("PM_PanelDate", &[Right]),
    ("PM_EndTurn", &[Point(899, 33, true)]),
    ("PM_Break", &[Point(899, 33, true)]),
    ("PM_Logo", &[Point(0, 42, false)]),
    ("PM_Help", &[Wider]),
];

/// Экран магазина снаряжения `ML.EquipmentShop`: общие части — как у торговли; окно магазина —
/// своим правилом, [`shop_window`].
const EQUIPMENT_SHOP: &[(&str, &[Anchor])] = &[
    ("MainPanel", &[Full]),
    ("BGCity", &[Cover]),
    ("BGCity2", &[Cover]),
    ("PanelPlanet", &[Right, Down]),
    ("PanelRuins", &[Right, Down]),
];

/// Экран ангара `ML.Hangar`: фон — на весь экран, содержимое — в центр, кнопки планеты — как у
/// торговли.
const HANGAR: &[(&str, &[Anchor])] = &[
    ("MainPanel", &[Full]),
    ("BGCity", &[Cover]),
    ("BGCity2", &[Cover]),
    ("AnimOpen", &[Center]),
    ("AnimRnd", &[Center]),
    ("OpenImage", &[Center]),
    ("AnimRepair", &[Center]),
    ("AnimFuel", &[Center]),
    ("Ship0", &[Center]),
    ("Ship1", &[Center]),
    ("Ship2", &[Center]),
    ("Ship3", &[Center]),
    ("Ship4", &[Center]),
    ("Ship5", &[Center]),
    ("Ship6", &[Center]),
    ("Ship7", &[Center]),
    ("Ship8", &[Center]),
    ("PanelUp", &[Center]),
    ("PanelDown", &[Center]),
    ("PanelPlanet", &[Right, Down]),
    ("PanelRuins", &[Right, Down]),
];

/// Экран корабля `ML.Ship`: фон и плёнка — на весь экран, деньги — вправо-вниз; центральная
/// панель, склад и окна звания — своим правилом, [`ship_window`].
const SHIP: &[(&str, &[Anchor])] = &[
    ("MainPanel", &[Full]),
    ("BGBuf", &[Full]),
    ("ShrLight", &[Full]),
    ("Film", &[Full]),
    ("ADD_Money", &[Right, Down]),
    ("ADD_WarningMoney", &[Right, Down]),
];

/// Экран корабля: центральная панель (родитель `UsePanel`) — в центр; сервисный центр `SC_Panel` —
/// `y := (H − 746) div 2 − 50`; `RankWnd`, `RewardWnd` — `x += ΔW div 2`.
fn ship_window(f: &mut Form) {
    // В отличие от DestrInto эта кнопка лежит вне центральной панели.
    f.anchor_name("CustomBridgeInto", &[Center]);
    let (w, h) = f.size;
    let (dw, dh) = (w - 1024, h - 768);
    if let Some(c) = f.find("UsePanel").and_then(|u| f.nodes[u].parent) {
        f.anchor(c, Center);
    }
    if let Some(id) = f.find("SC_Panel") {
        f.nodes[id].pos.1 = (h - 746) / 2 - 50;
    }
    for n in ["RankWnd", "RewardWnd"] {
        if let Some(id) = f.find(n) {
            f.nodes[id].pos.0 += dw / 2;
        }
    }
    let _ = dh;
}

/// Экран сканера `ML.Scaner`: фон, `MainPanel` и `ShrLight` — на весь экран.
const SCANER: &[(&str, &[Anchor])] = &[
    ("MainPanel", &[Full]),
    ("BGBuf", &[Full]),
    ("ShrLight", &[Full]),
];

/// Экран сканера: центральная панель (дед `PanelRight`) — в центр (при 1280×720 — `+128`,
/// `−24`); `RankWnd`, `RewardWnd` — `x += ΔW div 2`.
fn scaner_window(f: &mut Form) {
    let dw = f.size.0 - 1024;
    let grand = f
        .find("PanelRight")
        .and_then(|p| f.nodes[p].parent)
        .and_then(|p| f.nodes[p].parent);
    if let Some(c) = grand {
        f.anchor(c, Center);
    }
    for n in ["RankWnd", "RewardWnd"] {
        if let Some(id) = f.find(n) {
            f.nodes[id].pos.0 += dw / 2;
        }
    }
}

/// Экран правительства `ML.Gov`: панели портретов и фон — на весь экран, панель разговора — в центр,
/// портреты — вправо-вниз (HD-портрет выключен при высоте меньше 960), кнопки планеты — как у торговли.
const GOV: &[(&str, &[Anchor])] = &[
    ("MainPanel", &[Full]),
    ("GovMaloc", &[Full]),
    ("GovPeleng", &[Full]),
    ("GovPeople", &[Full]),
    ("GovFei", &[Full]),
    ("GovGaal", &[Full]),
    ("GovPirateClan", &[Full]),
    ("BG", &[Cover]),
    // Панель разговора — [`gov_talk`]; HD-портреты — [`gov_hd_portraits`].
    ("Gov_Anim0", &[Right, Down]),
    ("Gov_Anim1", &[Right, Down]),
    ("PanelPlanet", &[Right, Down]),
];

/// Экран планеты `ML.Planet`: фон города — на весь экран, кнопки планеты — вправо-вниз (697,645).
const PLANET: &[(&str, &[Anchor])] = &[
    ("MainPanel", &[Full]),
    ("BGCity", &[Cover]),
    ("PanelPlanet", &[Right, Down]),
];

/// Необитаемая планета `ML.PlanetNO`: фон, кабина и панель исследования — в центр, окно «о
/// планете» — `x + ΔW` (место потом ставит код экрана); панель кнопок (родитель `ButResearch`) — `+ (ΔW, ΔH)`, в
/// [`apply`]. При 1280×720: фон (128, −24), кабина (−396, −326), панель (331, 124), кнопки (813, 643). Ветки «фон
/// больше 1024×768 — во весь экран, кабина скрыта» нет: все 53 фона `DATA/PlanetBG/2/*.gi` — ровно 1024×768.
const PLANET_NO: &[(&str, &[Anchor])] = &[
    ("MainPanel", &[Full]),
    ("PlanetBG", &[Center]),
    ("CockpitImage", &[Center]),
    ("PanelResearch", &[Center]),
    ("PanelInfo", &[Right]),
];

/// Инфоцентр `ML.Info`: фоны — на весь экран, кнопки планеты — вправо-вниз; окно — своим правилом,
/// [`info_window`].
const INFO: &[(&str, &[Anchor])] = &[
    ("MainPanel", &[Full]),
    ("BGCity", &[Cover]),
    ("BGCity2", &[Cover]),
    ("PanelPlanet", &[Right, Down]),
    // Кнопки разделов станции.
    ("PanelRuins", &[Right, Down]),
];

fn info_window(f: &mut Form) {
    let (w, h) = f.size;
    let (dw, dh) = (w - 1024, (h - 768).max(0));
    let e = info_grow(h);
    let Some(id) = f.find("TV").and_then(|t| f.nodes[t].parent) else {
        return;
    };
    f.nodes[id].pos.0 += dw / 2;
    f.nodes[id].pos.1 += (dh - e) / 2;
    if e == 0 {
        return;
    }
    f.nodes[id].size.1 += e;
    let bg = f
        .nodes
        .iter()
        .position(|n| n.parent == Some(id) && n.param("Image") == Some("GI,Bm.FormInfo3.2BG"));
    if let Some(bg) = bg {
        f.nodes[bg].size.1 += e;
        f.nodes[bg].p.insert("VSlice3".into(), "449,452".into());
    }
    if let Some(p) = f.find("PanelInfo") {
        f.nodes[p].size.1 += e;
    }
    for b in ["ButSearch", "ButNews", "ButFormClose"] {
        if let Some(b) = f.find_under(id, b) {
            f.nodes[b].pos.1 += e;
        }
    }
}

/// Прибавки окна разговора правительства на экране высотой `h`: `(T, C)` — тексту и списку
/// ответов; `t = min(max(ΔH, 0), 250) div 3`, `C = (t div 4) · 3`, `T = 3t − C` (при 1080 — 189 и 60).
pub fn gov_grow(h: i32) -> (i32, i32) {
    let t = (h - 768).clamp(0, 250) / 3;
    let c = t / 4 * 3;
    (3 * t - c, c)
}

/// Панель разговора правительства: при `ΔH < 0` — `+ (ΔW div 2, ΔH div 2)`; иначе `x + ΔW div 2`
/// и рост на `T + C`: текст и его полоса `+T`, подложка и список ответов ниже на `T` и выше на `C`, нижние стрелки и
/// кнопки — вниз. Рамка `2TWin` и подложка `2TWinB` склеиваются повтором троек и шестёрки строк.
fn gov_talk(f: &mut Form) {
    let (w, h) = f.size;
    let (dw, dh) = (w - 1024, h - 768);
    let Some(p) = f.find("PanelTalk") else {
        return;
    };
    if dh < 0 {
        f.nodes[p].pos = (f.nodes[p].pos.0 + dw / 2, f.nodes[p].pos.1 + dh / 2);
        return;
    }
    f.nodes[p].pos.0 += dw / 2;
    let (t, c) = gov_grow(h);
    if t + c == 0 {
        return;
    }
    f.nodes[p].size.1 += t + c;
    let kids: Vec<usize> = (0..f.nodes.len())
        .filter(|&i| f.nodes[i].parent == Some(p))
        .collect();
    for i in kids {
        let img = f.nodes[i].param("Image").unwrap_or("").to_string();
        let n = &mut f.nodes[i];
        match (n.name.as_str(), img.as_str()) {
            (_, "GI,Bm.FormGov2.2TWin") => {
                n.size.1 += t + c;
                n.p.insert("MvVRep".into(), format!("380,383,{t};530,533,{c}"));
            }
            (_, "GI,Bm.FormGov2.2TWinB") => {
                n.pos.1 += t;
                n.size.1 += c;
                n.p.insert("MvVRep".into(), format!("97,103,{c}"));
            }
            ("TextScroll", _) => n.size.1 += t,
            ("TalkPA", _) => {
                n.pos.1 += t;
                n.size.1 += c;
            }
            ("UserMsgAdd", _) => n.pos.1 += t,
            ("ButFormClose", _) => n.pos.1 += t + c,
            // Стрелки полос: у текста верхняя на месте, нижняя `+T`; у ответов верхняя `+T`, нижняя `+T+C`.
            (_, k) if k.starts_with("GI,Bm.SB.2V1_") => match n.pos.1 {
                363 | 440 => n.pos.1 += t,
                526 => n.pos.1 += t + c,
                _ => {}
            },
            _ => {}
        }
    }
    if let Some(tt) = f.find("TalkText") {
        f.nodes[tt].size.1 += t;
    }
}

/// HD-портреты правительства: при `W ≥ 1280` и `H ≥ 960` — `x = W div 2 + (W div 2 − ширина) div 2`,
/// `y` из данных `+ ΔH`. Включает их код экрана ([`crate::screens::gov`]).
fn gov_hd_portraits(f: &mut Form) {
    let (w, h) = f.size;
    if w < 1280 || h < 960 {
        return;
    }
    for n in f
        .nodes
        .iter_mut()
        .filter(|n| matches!(n.name.as_str(), "GovHD_Anim0" | "GovHD_Anim1"))
    {
        n.pos = (w / 2 + (w / 2 - n.size.0) / 2, n.pos.1 + h - 768);
    }
}

/// HD-портреты станции: место как у
/// [`gov_hd_portraits`], но `x` из данных прибавляется — `x = W div 2 + (W div 2 − ширина) div 2 + x`, `y` из данных
/// `+ ΔH` (у «речи» Малоков `x` = −4). HD есть у всех 13 панелей, и у голограммы `PanelPeopleHolo`. Панели портретов при этом
/// встают в 0,0 на весь экран: привязанная вправо-вниз панель обрезала бы верх портрета (у людей `y` = −110 + ΔH,
/// выше верха панели). Классические портреты и столы при HD выключены ([`crate::screens::station::fill`]).
fn ruins_hd_portraits(f: &mut Form) {
    let (w, h) = f.size;
    if !gov_hd(f.size) {
        return;
    }
    for p in crate::screens::station::PANELS {
        let Some(pid) = f.find(p) else {
            continue;
        };
        f.nodes[pid].pos = (0, 0);
        f.nodes[pid].size = (w, h);
        for a in ["PanelHD_Anim0", "PanelHD_Anim1"] {
            if let Some(id) = f.find_under(pid, a) {
                let n = &mut f.nodes[id];
                n.pos = (w / 2 + (w / 2 - n.size.0) / 2 + n.pos.0, n.pos.1 + h - 768);
            }
        }
    }
}

/// Панели портретов станций модов (`PanelMalocTC` мода ExpTC, рубка мостика ExpPilotBridge): та же раскладка, что у
/// штатных — точка панели из данных, размер W×H, сдвиг только у портретов. Штатные
/// ставит таблица [`RUINS_TALK`]; без этого хозяин технологического центра стоял на 256 точек левее.
fn ruins_mod_portraits(f: &mut Form) {
    let (w, h) = f.size;
    let hd = gov_hd(f.size);
    let panels: Vec<usize> = (0..f.nodes.len())
        .filter(|&id| {
            let name = f.nodes[id].name.as_str();
            name.starts_with("Panel")
                && !crate::screens::station::PANELS.contains(&name)
                && f.find_under(id, "Panel_Anim0").is_some()
        })
        .collect();
    for panel in panels {
        f.nodes[panel].size = (w, h);
        for a in ["Panel_Anim0", "Panel_Anim1"] {
            if let Some(id) = f.find_under(panel, a) {
                let n = &mut f.nodes[id];
                n.pos = (n.pos.0 + w - 1024, n.pos.1 + h - 768);
            }
        }
        for a in ["PanelHD_Anim0", "PanelHD_Anim1"] {
            if let Some(id) = f.find_under(panel, a).filter(|_| hd) {
                let n = &mut f.nodes[id];
                n.pos = (w / 2 + (w / 2 - n.size.0) / 2 + n.pos.0, n.pos.1 + h - 768);
            }
        }
    }
}

/// HD-портрет правительства на экране `size`.
pub fn gov_hd(size: (i32, i32)) -> bool {
    size.0 >= 1280 && size.1 >= 960
}

/// Добавка высоты окна инфоцентра на экране высотой `h`: `min(max(ΔH, 0), 432) div 3 · 3`.
pub fn info_grow(h: i32) -> i32 {
    (h - 768).clamp(0, 432) / 3 * 3
}

/// Разговор на станции `ML.RuinsTalk`: фон и видео — на весь экран, панель разговора
/// растёт как в правительстве, портреты и кнопки станции — вправо-вниз. Фон 1920×1536 — с уменьшением по
/// большей доле, по центру.
const RUINS_TALK: &[(&str, &[Anchor])] = &[
    ("MainPanel", &[Full]),
    ("ImageBG", &[Cover]),
    ("ImageBG2", &[Cover]),
    ("Film", &[Full]),
    ("PanelRuins", &[Right, Down]),
    ("PanelMaloc", &[Right, Down]),
    ("PanelMalocWB", &[Right, Down]),
    ("PanelPeleng", &[Right, Down]),
    ("PanelPelengWB", &[Right, Down]),
    ("PanelPeoplePB", &[Right, Down]),
    ("PanelFei", &[Right, Down]),
    ("PanelFeiSB", &[Right, Down]),
    ("PanelGaal", &[Right, Down]),
    ("PanelGaalSB", &[Right, Down]),
    ("PanelGaalMC", &[Right, Down]),
    ("PanelPeople", &[Right, Down]),
    ("PanelPeopleHolo", &[Right, Down]),
    ("PanelFeiCB", &[Right, Down]),
];

/// Разговор в космосе `ML.Talk`: только по ширине — `+ΔW` у радара, его рамки, «к своему кораблю» и
/// панели разговора; по высоте не двигаются.
const TALK: &[(&str, &[Anchor])] = &[
    ("MainPanel", &[Full]),
    ("BGBuf", &[Full]),
    ("MapPanel", &[Right]),
    ("CenterPlayer", &[Right]),
    ("PanelTalk", &[Right]),
];

/// Таблица экрана (кроме нижней панели).
fn table(screen: &str) -> &'static [(&'static str, &'static [Anchor])] {
    match screen {
        "GoodsShop" => GOODS_SHOP,
        "EquipmentShop" => EQUIPMENT_SHOP,
        "Hangar" => HANGAR,
        "Ship" => SHIP,
        "Scaner" => SCANER,
        "Gov" => GOV,
        "Planet" => PLANET,
        "PlanetNO" => PLANET_NO,
        "Info" => INFO,
        "RuinsTalk" => RUINS_TALK,
        "Talk" => TALK,
        _ => &[],
    }
}

/// Сдвинуть все элементы с именем `name` на `(dx, dy)`.
/// Сдвиг элементов с именем `name`. Элемент внутри уже сдвинутого одноимённого не двигается второй раз: мод
/// «Доминаторов» кладёт картинку `Logo1C` в панель `Logo1C`, сдвиг панели уже несёт её с собой.
fn shift(f: &mut Form, name: &str, dx: i32, dy: i32) {
    let ids: Vec<NodeId> = (0..f.nodes.len())
        .filter(|&i| f.nodes[i].name == name)
        .collect();
    for &id in &ids {
        let mut up = f.nodes[id].parent;
        let mut nested = false;
        while let Some(p) = up {
            nested |= ids.contains(&p);
            up = f.nodes[p].parent;
        }
        if !nested {
            let n = &mut f.nodes[id];
            n.pos = (n.pos.0 + dx, n.pos.1 + dy);
        }
    }
}

fn pos_auto_correction(f: &mut Form) {
    let (dw, dh) = (f64::from(f.size.0 - 1024), f64::from(f.size.1 - 768));
    for n in f.nodes.iter_mut() {
        if !super::build::yes(n.param("PosAutoCorrection")) {
            continue;
        }
        let coef = |k: &str| n.param(k).map_or(0.0, mv_data::sav::by_digits);
        let (kx, ky) = (
            coef("PosAutoCorrectionXCoef"),
            coef("PosAutoCorrectionYCoef"),
        );
        let repeats = match &n.kind {
            super::Kind::Button => 2,
            super::Kind::Other(k)
                if matches!(
                    k.as_str(),
                    "RotateImageGAI" | "SpaceImg" | "StarFieldImg" | "Tail"
                ) =>
            {
                0
            }
            _ => 1,
        };
        n.pos.0 += repeats * (dw * kx).round_ties_even() as i32;
        n.pos.1 += repeats * (dh * ky).round_ties_even() as i32;
    }
}

/// Панель загрузки `PanelLoad`: панель и рамка — `W×H`; фон — `y + ΔH div 2`, ширина `W`; анимация,
/// надпись и процент — `+ (ΔW div 2, ΔH div 2)`; части полосы `PLB<i>` — `W×H` (сама полоса выключается кодом экрана).
/// Шторки мода: части `PLLeft` … `PLBottom` и их картинки `PL<сторона>Image` — тоже `W×H`.
fn panel_load(f: &mut Form) {
    let (w, h) = f.size;
    let (dw, dh) = (w - 1024, h - 768);
    let bar_part = |n: &str| {
        n.strip_prefix("PLB")
            .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
    };
    for x in f.nodes.iter_mut() {
        match x.name.as_str() {
            "PanelLoad" | "ShipPanelImage" => x.size = (w, h),
            n if crate::screens::jump::SHUTTER_SIDES.iter().any(|s| {
                n.strip_prefix("PL")
                    .and_then(|r| r.strip_prefix(s))
                    .is_some_and(|r| r.is_empty() || r == "Image")
            }) =>
            {
                x.size = (w, h);
            }
            "BGImage" => {
                x.pos.1 += dh / 2;
                x.size.0 = w;
            }
            "LoadAnim" | "LoadAnimText" | "PLProgress" => {
                x.pos = (x.pos.0 + dw / 2, x.pos.1 + dh / 2);
            }
            n if bar_part(n) => x.size = (w, h),
            _ => {}
        }
    }
}

/// Конец игры `ML.GameEnd`: фон прижат к низу; верх — во всю ширину; низ — вниз на `ΔH`, во
/// всю ширину; «экран» и картинки исхода — вниз на `ΔH div 2`; `Ok`, `Load`, `LabelHelp` — `+ (ΔW, ΔH)`; окно текста
/// растёт на `(ΔW, ΔH)`, буфер `GBText` — на `ΔW`.
fn game_end(f: &mut Form) {
    let (w, h) = f.size;
    let (dw, dh) = (w - 1024, h - 768);
    for x in f.nodes.iter_mut() {
        let n = x.name.as_str();
        if n == "ImageFon1" || n == "ImageFon2" {
            x.pos.1 = h - 1600;
        }
        let outcome = matches!(n, "Maloc" | "Peleng" | "Fei" | "Gaal")
            || n.starts_with("PirateWin")
            || n.starts_with("CustomEnd")
            || n == "ImageScreen";
        if outcome {
            x.pos.1 += dh / 2;
        }
        if matches!(n, "Ok" | "Load" | "LabelHelp") {
            x.pos = (x.pos.0 + dw, x.pos.1 + dh);
        }
        if n == "PanelText" {
            x.size = (x.size.0 + dw, x.size.1 + dh);
        }
        if n == "GBText" {
            x.size.0 += dw;
        }
    }
    f.anchor_name("ImageTop", &[FullWidth]);
    f.anchor_name("ImageBottom", &[Down, FullWidth]);
    // Склейка при загрузке: верхняя полоса `PanelTop` (4×23) повторяется по всей ширине (п. 10);
    // нижняя `PanelBottom` (155×84) — правые 154 столбца у правого края, столбец 0 повторяется слева (п. 12). Без
    // склейки на 1920×1080 полоса стояла узким куском по центру.
    end_bars(f, "ImageTop", "0,4");
    end_bars(f, "ImageBottom", "0,1");
}

/// Полоса заставки во всю ширину склейкой `Slice3` от левого края.
fn end_bars(f: &mut Form, name: &str, cut: &str) {
    for x in f.nodes.iter_mut().filter(|x| x.name == name) {
        x.p.insert("Slice3".into(), cut.into());
        x.p.insert("KindX".into(), "Left".into());
    }
}

/// Вступление `ML.Introduction`: фон прижат к низу; верх и низ — во всю ширину, низ — вниз на `ΔH`;
/// «экран» — вниз на `ΔH div 2`; `Ok` — `+ (ΔW, ΔH)`; этапы — `+ (ΔW div 2, ΔH)`; окно текста растёт на `(ΔW, ΔH)`.
fn introduction(f: &mut Form) {
    let (w, h) = f.size;
    let (dw, dh) = (w - 1024, h - 768);
    for n in ["ImageFon1", "ImageFon2"] {
        for x in f.nodes.iter_mut().filter(|x| x.name == n) {
            x.pos.1 = h - 1600;
        }
    }
    f.anchor_name("ImageTop", &[FullWidth]);
    f.anchor_name("ImageBottom", &[Down, FullWidth]);
    end_bars(f, "ImageTop", "0,4");
    // Нижняя полоса `Bm.FormIntro2.PanelBottom`: столбцы 0…300 как есть, столбец 301
    // — до `x = ΔW div 2 + 301`; дальше 302…721 как есть (огоньки этапов и гнездо «Продолжить» — на `+ΔW div 2`),
    // столбец 722 — до правых 301 столбцов (723…1023) у правого края. Без склейки на 1920×1080 полоса стояла узкой.
    if dw > 0 {
        for x in f.nodes.iter_mut().filter(|x| x.name == "ImageBottom") {
            x.p.insert(
                "MvHRepRows".into(),
                format!("0,115:301,302,{},722,723,{}", dw / 2, dw - dw / 2),
            );
            x.p.insert("KindX".into(), "Left".into());
        }
    }
    shift(f, "ImageScreen", 0, dh / 2);
    // «Продолжить» — в гнезде стрелки на нижней полосе: со склейкой п. 11 гнездо (правые 301 столбец полосы) — у правого
    // края экрана, кнопка — на `+ΔW`; огоньки этапов — в середине полосы, на `+ΔW div 2`.
    shift(f, "Ok", dw, dh);
    for k in 1..=8 {
        shift(f, &format!("ICW{k}"), dw / 2, dh);
        shift(f, &format!("MCW{k}"), dw / 2, dh);
    }
    for x in f.nodes.iter_mut().filter(|x| x.name == "PanelText") {
        x.size = (x.size.0 + dw, x.size.1 + dh);
    }
}

/// Бой аркады `ML.AB`: поле боя и фон — во весь экран; панель оружия и `PRight` —
/// `(x + ΔW div 2, y + ΔH)`; подсказка, сведения, бонусы и панели итога — вниз на `ΔH`, итог — во всю ширину.
fn arcade(f: &mut Form) {
    let (w, h) = f.size;
    let (dw, dh) = (w - 1024, h - 768);
    for n in ["MainPanel", "Map", "StarField", "SE", "UpdateObj"] {
        f.anchor_name(n, &[Full]);
    }
    shift(f, "FPS", dw / 2, 0);
    for n in ["PanelWeapon", "PRight"] {
        shift(f, n, dw / 2, dh);
    }
    for n in ["LHelp", "PItem", "PanelWin", "PanelMenuLose"] {
        shift(f, n, 0, dh);
    }
    // `LInfo` — верхний; второй с тем же именем — внутри `PRight` и едет с ней.
    if let Some(id) = f.find("LInfo") {
        let n = &mut f.nodes[id];
        n.pos.1 += dh;
        n.size.0 = w;
    }
    for n in [
        "ABInfo",
        "PanelWin",
        "PanelMenuLose",
        "PanelWinHide",
        "PanelLoseHide",
        "WinText",
        "PanelLose",
        "WinShr",
        "LoseShr",
    ] {
        f.anchor_name(n, &[FullWidth]);
    }
    for (n, k) in [("LHelp", 10), ("WinItem", 4), ("LoseKeyPress", 4)] {
        for x in f.nodes.iter_mut().filter(|x| x.name == n) {
            x.size.0 = w - k;
        }
    }
}

fn main_form(f: &mut Form) {
    let (w, h) = f.size;
    let (dw, dh) = (w - 1024, h - 768);
    // Логотипы и версия — к правому нижнему углу, при любом размере; уже 1280 — чуть выше (строка версии в две строки).
    let (vy, ly) = if w >= 1280 {
        (dh, dh)
    } else {
        (dh - 7, dh - 16)
    };
    shift(f, "LVersion", dw, vy);
    for n in ["LogoElemental", "Logo1C", "LogoKatauri", "LogoSNK"] {
        shift(f, n, dw, ly);
    }
    // Корабли: место и глубину ставит открытие меню; гаалов — только от 1600 по ширине.
    if let Some(id) = f.find("AnimAddonShip") {
        f.nodes[id].pos = (0, dh / 2 + 60);
        f.nodes[id].depth = 29.0;
    }
    if let Some(id) = f.find("AnimGaalShip") {
        f.nodes[id].active = w >= 1600;
        f.nodes[id].pos = (w - 661, (h - 642) / 2 + 70);
        f.nodes[id].depth = 29.0;
    }
    if dw == 0 && dh == 0 {
        return;
    }
    let off_x = if w >= 1600 { -250 } else { 0 };
    let off_y = if w >= 1600 && (900..1040).contains(&h) {
        (1040 - h) / 2
    } else {
        0
    };
    f.anchor_name("MainPanel", &[Full]);
    // Сетка-накладка: при `ΔH < 0` — `y + ΔH`, размер `W × 768`; иначе место прежнее, размер
    // `W × H`. Картинку под этот размер перестраивает меню (`main_menu::anim_main_grid`); до того — растянутая.
    if let Some(id) = f.find("AnimMain") {
        let n = &mut f.nodes[id];
        n.pos.1 += dh.min(0);
        n.size = (w, h.max(768));
        n.p.insert("MvStretch".into(), "True".into());
    }
    shift(f, "MicroText", 0, dh);
    shift(f, "Planet", 0, dh);
    for n in [
        "Circle",
        "New",
        "Score",
        "Achievements",
        "Load",
        "Settings",
        "About",
        "Exit",
    ] {
        shift(f, n, dw / 2 + off_x, dh / 2 + off_y);
    }
    for n in [
        "LoadRobot",
        "LoadQuest",
        "LoadAB",
        "Mods",
        "LoadRobotCnt",
        "LoadQuestCnt",
        "LoadABCnt",
        "ModsCnt",
        "LRobot",
        "LQuest",
        "LAB",
        "LMods",
    ] {
        shift(f, n, 0, dh);
    }
    if dw > 0 {
        if w >= 1600 && h >= 900 {
            if let Some(id) = f.find("Caption") {
                let n = &mut f.nodes[id];
                n.size = (843, 218);
                n.pos = ((w - 843) / 2, 57);
                n.p.insert("Image".into(), "GI,Bm.FormMain3.CaptionLarge".into());
            }
            if let Some(id) = f.find("CaptionBlur") {
                f.nodes[id].pos = ((w - 1618) / 2 - 7, -29);
            }
            if let Some(id) = f.find("SubName") {
                let n = &mut f.nodes[id];
                n.size = (932, 76);
                n.pos = ((w - 932) / 2 - 54, 320);
                n.p.insert("Image".into(), "GI,Bm.FormMain3.SubLarge".into());
            }
        } else {
            for n in ["Caption", "CaptionBlur", "SubName"] {
                shift(f, n, dw / 2 + 50, 0);
            }
        }
    }
}

/// «Об авторах» `ML.About`: фон — во весь экран, нижние полосы — вниз, окно титров и заголовки —
/// к центру, логотипы — сдвиг `s = x·W div 1024 − x` (и вниз), подписи — с тем же `s`.
fn about(f: &mut Form) {
    let (w, h) = f.size;
    let (dw, dh) = (w - 1024, h - 768);
    // Фон 1920×1200 — во весь экран с уменьшением, как фоны города и правительства.
    f.anchor_name("BGImage", &[Cover]);
    shift(f, "LogoPanel", 0, dh);
    shift(f, "ShadeBottom", 0, dh);
    shift(f, "PanelImage", dw / 2, 0);
    shift(f, "Caption", dw / 2, 0);
    shift(f, "SubCaption", dw / 2, dh);
    for (logo, label) in [
        ("LogoElemental", "LabelElemental"),
        ("Logo1C", "Label1C"),
        ("LogoKatauri", "LabelKatauri"),
        ("LogoSnk", "LabelSnk"),
    ] {
        let Some(id) = f.find(logo) else { continue };
        let x = f.nodes[id].pos.0;
        let s = x * w / 1024 - x;
        shift(f, logo, s, dh);
        shift(f, label, s, dh);
    }
    if let Some(id) = f.find("PAbout") {
        f.nodes[id].pos.0 += dw / 2;
        f.nodes[id].size.1 += dh;
    }
}

/// Окно магазина: добавка ширины `E`; окно шире на `E`, по центру по горизонтали,
/// `y = 166 + ΔH div 2`; правая стрелка и крестик — `x += E`; рамка, узор расы и поле ячеек — шире на `E`.
fn shop_window(f: &mut Form) {
    let Some(shop) = f.find("PanelShop") else {
        return;
    };
    let (w, h) = f.size;
    let e = crate::screens::shop::extra_width(w);
    for n in ["PanelImage", "BGImageRace", "PanelGoods"] {
        if let Some(id) = f.find_under(shop, n) {
            f.nodes[id].size.0 += e;
        }
    }
    for n in ["Right", "ButFormClose"] {
        if let Some(id) = f.find_under(shop, n) {
            f.nodes[id].pos.0 += e;
        }
    }
    // Рамка `2bg` (767×410) и витрина расы (605×56) шире на `S = e`. Рамка: строки 0…33
    // и 388…409 — столбец 225 повторяется `1 + S div 2` раз, пара 552…553 — до правых 213 столбцов; строки 34…387 —
    // столбец 218 повторяется до правых 548. Витрина: столбец 121 повторяется до правых 483.
    if e > 0 {
        let s2 = e / 2;
        if let Some(id) = f.find_under(shop, "PanelImage") {
            let edge = format!("225,226,{s2},552,554,{}", e - s2);
            f.nodes[id].p.insert(
                "MvHRepRows".into(),
                format!("0,34:{edge}|34,388:218,219,{e}|388,410:{edge}"),
            );
        }
        if let Some(id) = f.find_under(shop, "BGImageRace") {
            f.nodes[id]
                .p
                .insert("MvHRepRows".into(), format!("0,56:121,122,{e}"));
        }
    }
    let width = f.nodes[shop].size.0 + e;
    f.nodes[shop].size.0 = width;
    f.nodes[shop].pos = ((w - width) / 2, 166 + (h - 768) / 2);
}

/// Раскладка квеста. В исходных 1024×768
/// слева срезаются 39 пикселей панели. Сначала открываем их, затем растут окна.
fn planet_quest(f: &mut Form) {
    let (w, h) = f.size;
    let (dw, dh) = (w - 1024, h - 768);
    let c = dw.clamp(0, 39);
    let h2 = dh / 2;
    let set = |f: &mut Form, name: &str, pos: Option<(i32, i32)>, size: Option<(i32, i32)>| {
        if let Some(id) = f.find(name) {
            let n = &mut f.nodes[id];
            if let Some(p) = pos {
                n.pos = p;
            }
            if let Some(s) = size {
                n.size = s;
            }
        }
    };
    for n in ["MainPanel", "QuestPanel"] {
        set(f, n, Some((0, 0)), Some((w, h)));
    }
    set(f, "BGImage", Some((w - 1920, 0)), None);
    set(f, "PanelImage", Some((c - 39, 0)), Some((1063 + dw - c, h)));
    set(
        f,
        "BGStyle",
        Some((38 + c, 7)),
        Some((579 + dw - c, 707 + dh)),
    );
    if let Some(id) = f.find("PanelImage") {
        f.nodes[id].p.insert("MvQuestPanel".into(), "1".into());
    }
    if let Some(id) = f.find("BGStyle") {
        f.nodes[id].p.insert("MvQuestStyle".into(), "1".into());
    }
    if let Some(id) = f.find("BGImage") {
        let bg = &mut f.nodes[id];
        bg.p.insert("KindX".into(), "Right".into());
        bg.p.insert("KindY".into(), "Top".into());
        if w > bg.size.0 || h > bg.size.1 {
            bg.pos = (0, 0);
            bg.size = (w, h);
            bg.p.insert("MvQuestBg".into(), "1".into());
        }
    }
    let text = (515 + dw - c, 365 + h2);
    set(f, "MessageWindow", Some((59 + c, 55)), Some(text));
    set(f, "MessageText", None, Some(text));
    set(
        f,
        "ActionListWindow",
        Some((38 + c, 468 + h2)),
        Some((553 + dw - c, 244 + h2)),
    );
    set(f, "ImageFrame", Some((654 + dw, 31)), None);
    set(f, "PQI", Some((654 + dw, 31)), None);
    set(f, "ParamsShowWindowParent", Some((643 + dw, 457)), None);
    // Ширина ряда и места кнопок зависят от формы. У добавленной
    // модом кнопки может быть своя привязка, уже применённая выше.
    for n in &mut f.nodes {
        if (matches!(
            n.name.as_str(),
            "AnimTextOn" | "AnimTextOff" | "ButtonExit" | "LabelHelp"
        ) || n
            .name
            .strip_prefix("Style")
            .is_some_and(|num| num.parse::<u8>().is_ok()))
            && !super::build::yes(n.param("PosAutoCorrection"))
        {
            n.pos.0 += dw;
            n.pos.1 += dh;
        }
    }
}

impl Form {
    fn anchor(&mut self, id: usize, a: Anchor) {
        let (w, h) = self.size;
        let (dw, dh) = (w - 1024, h - 768);
        let n = &mut self.nodes[id];
        match a {
            Full => n.size = (w, h),
            Cover => {
                n.size = (w, h);
                n.p.insert("Cover".into(), "True".into());
            }
            FullWidth => n.size.0 = w,
            Wider => n.size.0 += dw,
            Right => n.pos.0 += dw,
            Down => n.pos.1 += dh,
            Center => n.pos = (n.pos.0 + dw / 2, n.pos.1 + dh / 2),
            Point(x, y, add) => n.pos = (x + if add { dw } else { 0 }, y),
        }
    }

    fn anchor_name(&mut self, name: &str, list: &[Anchor]) {
        for id in 0..self.nodes.len() {
            if self.nodes[id].name == name {
                for &a in list {
                    self.anchor(id, a);
                }
            }
        }
    }
}

/// Повтор плёнки `ML.Film`: `MainPanel` — `W×H`, начало координат — центр; радар, его рамка,
/// помехи и `CenterShip` — `+ (ΔW div 2, −(ΔH div 2))`; `FPS` — `y − ΔH div 2`; `PanelFilm` — `y + ΔH div 2`; слои
/// фона — `W×H`, центр в центре. Рамка — не по картинке, а следующий за `MapPanelA` брат: у модов SRU она `Alpha,Bm.PanelSpace2.2RadarF`.
fn film(f: &mut Form) {
    let (w, h) = f.size;
    let (dw, dh) = (w - 1024, h - 768);
    let frame = f.find("MapPanelA").and_then(|a| f.next_sibling(a));
    for (id, x) in f.nodes.iter_mut().enumerate() {
        let radar =
            matches!(x.name.as_str(), "MapPanel" | "MapPanelA" | "CenterShip") || Some(id) == frame;
        match x.name.as_str() {
            "MainPanel" => {
                x.pos = (w / 2, h / 2);
                x.sme = (w / 2, h / 2);
                x.size = (w, h);
            }
            "FPS" => x.pos.1 -= dh / 2,
            "PanelFilm" => x.pos.1 += dh / 2,
            "StarField" | "StarFieldImg" | "StarFieldM" | "SpaceImg" => {
                x.size = (w, h);
                x.sme = (w / 2, h / 2);
            }
            _ if radar => {
                x.pos.0 += dw / 2;
                x.pos.1 -= dh / 2;
            }
            _ => {}
        }
    }
}

/// Применить привязки экрана и нижней панели. Панель кнопок — родитель `PM_Ship` без имени: на всю ширину и вниз.
pub fn apply(f: &mut Form) {
    pos_auto_correction(f);
    for (name, list) in table(&f.screen).iter().chain(PANEL_MAIN.iter()) {
        f.anchor_name(name, list);
    }
    if f.screen == "EquipmentShop" {
        shop_window(f);
    }
    if f.screen == "Ship" {
        ship_window(f);
    }
    if f.screen == "Scaner" {
        scaner_window(f);
    }
    // Бортовой журнал: фон и `MainPanel` — на весь экран, окно (родитель `ButFormClose`) —
    // `+ (ΔW div 2, ΔH div 2)`, при 1280×720 — (394, 96).
    // Рейтинг рейнджеров: фон и `MainPanel` — на весь экран, окно (родитель `ButClose`) —
    // `+ (ΔW div 2, ΔH div 2)`, при 1280×720 — (188, 13).
    if f.screen == "Rating" {
        let (dw, dh) = (f.size.0 - 1024, f.size.1 - 768);
        f.anchor_name("MainPanel", &[Full]);
        f.anchor_name("BGBuf", &[Full]);
        if let Some(p) = f.find("ButClose").and_then(|s| f.nodes[s].parent) {
            f.nodes[p].pos.0 += dw / 2;
            f.nodes[p].pos.1 += dh / 2;
        }
    }
    if f.screen == "Journal" {
        let (dw, dh) = (f.size.0 - 1024, f.size.1 - 768);
        f.anchor_name("MainPanel", &[Full]);
        f.anchor_name("BGBuf", &[Full]);
        if let Some(p) = f.find("ButFormClose").and_then(|s| f.nodes[s].parent) {
            f.nodes[p].pos.0 += dw / 2;
            f.nodes[p].pos.1 += dh / 2;
        }
    }
    if f.screen == "Info" {
        info_window(f);
    }
    if f.screen == "Gov" {
        gov_talk(f);
        gov_hd_portraits(f);
    }
    if f.screen == "RuinsTalk" {
        gov_talk(f);
        ruins_hd_portraits(f);
        ruins_mod_portraits(f);
    }
    if f.screen == "PlanetNO"
        && let Some(p) = f.find("ButResearch").and_then(|s| f.nodes[s].parent)
    {
        let (dw, dh) = (f.size.0 - 1024, f.size.1 - 768);
        f.nodes[p].pos.0 += dw;
        f.nodes[p].pos.1 += dh;
    }
    // Карта галактики: фон и `MainPanel` — на весь экран, рамка (родитель `ButExit`) — в центр.
    if f.screen == "Galaxy" {
        f.anchor_name("MainPanel", &[Full]);
        f.anchor_name("BGBuf", &[Full]);
        if let Some(p) = f.find("ButExit").and_then(|s| f.nodes[s].parent) {
            f.anchor(p, Center);
        }
    }
    if f.screen == "PlanetQuest" {
        planet_quest(f);
    }
    // Меню игры: окно (родитель картинки `ImageBG`) — `+ (ΔW div 2, ΔH div 2)`, при 1280×720 —
    // (414, 146); фон-снимок и `MainPanel` — во весь экран.
    if f.screen == "GameMenu" {
        let (dw, dh) = (f.size.0 - 1024, f.size.1 - 768);
        f.anchor_name("MainPanel", &[Full]);
        f.anchor_name("BGBuf", &[Full]);
        if let Some(p) = f.find("ImageBG").and_then(|s| f.nodes[s].parent) {
            f.nodes[p].pos.0 += dw / 2;
            f.nodes[p].pos.1 += dh / 2;
        }
    }
    if f.screen == "MainForm" {
        main_form(f);
    }
    if f.screen == "Film" {
        film(f);
    }
    if f.screen == "About" {
        about(f);
    }
    // Планетарные бои: окно — `x + ΔW div 2`, по `y` при `ΔH < 0` — по центру; аркада —
    // `+ (ΔW div 2, ΔH div 2)`. Фон-снимок — во весь экран.
    if f.screen == "LoadRobot" || f.screen == "LoadAB" {
        let (w, h) = f.size;
        let (dw, dh) = (w - 1024, h - 768);
        let robot = f.screen == "LoadRobot";
        f.anchor_name("BGBuf", &[Full]);
        if let Some(id) = f.find("MainPanel") {
            let n = &mut f.nodes[id];
            n.pos.0 += dw / 2;
            n.pos.1 = if robot && dh < 0 {
                (h - 701) / 2
            } else {
                n.pos.1 + dh / 2
            };
        }
    }
    // «Новая игра»: четыре панели — `+ (ΔW div 2, ΔH div 2)`; «ОК» и подсказка — `+ (ΔW, ΔH)`;
    // «Отмена» и нижняя полоса — вниз, полоса — во всю ширину; фон 1920×1200 — во весь экран с уменьшением.
    if f.screen == "GameSettings" {
        let (w, h) = f.size;
        let (dw, dh) = (w - 1024, h - 768);
        f.anchor_name("ImageBG", &[Cover]);
        for n in ["PanelChar", "PanelLevels", "PanelSkills", "PanelExtended"] {
            shift(f, n, dw / 2, dh / 2);
        }
        for n in ["Ok", "ImageHelp", "LabelHelp"] {
            shift(f, n, dw, dh);
        }
        shift(f, "Cancel", 0, dh);
        shift(f, "ImageFooter", 0, dh);
        // Полоса `2Footer` (1024×103) — во всю ширину: столбцы 0…341 у левого края, столбец 341 повторяется до середины, столбцы 342…681 — с
        // `x = ΔW div 2 + 342`, столбец 682 повторяется до правых 341, они — у правого края.
        if let Some(id) = f.find("ImageFooter") {
            f.nodes[id].size.0 = w;
            f.nodes[id].p.insert("Slice5".into(), "342,682".into());
        }
        f.set_active("PanelExtended", false);
    }
    // «Настройки»: фон 1920×1200 — во весь экран с уменьшением; верх, заголовок и основная
    // панель — `+ (ΔW div 2, 0)`; нижняя панель — `+ (ΔW div 2, ΔH)`, глубина 8 → 6 (перекрывает низ основной); при
    // `ΔH > 0` основная панель и список растут на `ΔH`.
    if f.screen == "CfgSettings" {
        let (dw, dh) = (f.size.0 - 1024, f.size.1 - 768);
        f.anchor_name("MainPanel", &[Full]);
        let by = |f: &Form, k: &str, v: &str| f.nodes.iter().position(|n| n.param(k) == Some(v));
        if let Some(id) = by(f, "Image", "GI,Bm.FormOptions2.2Bg") {
            f.anchor(id, Cover);
        }
        for (k, v) in [
            ("Image", "GI,Bm.FormOptions2.2Top"),
            ("Text", "FormCfgSettings.Caption"),
        ] {
            if let Some(id) = by(f, k, v) {
                f.nodes[id].pos.0 += dw / 2;
            }
        }
        if let Some(id) = f.find("ButGroup0").and_then(|b| f.nodes[b].parent) {
            f.nodes[id].pos.0 += dw / 2;
            if dh > 0 {
                f.nodes[id].size.1 += dh;
                if let Some(s) = f.find("PanelSet") {
                    f.nodes[s].size.1 += dh;
                }
                // Рамки режимов `2Left`/`2Right` (743×663) растут на `ΔH`: три группы
                // столбцов, у каждой верх 1:1, низ — к низу, между ними повторяется своя полоса строк — столбцы 0…36:
                // строка 324; 37…229: строки 280…287; 230…742: строка 325.
                for n in ["ModeLeft", "ModeRight"] {
                    if let Some(m) = f.find(n) {
                        f.nodes[m].size.1 += dh;
                        f.nodes[m].p.insert(
                            "MvVRepCols".into(),
                            format!("0,37:324,325,{dh}|37,230:280,288,{dh}|230,743:325,326,{dh}"),
                        );
                    }
                }
            }
        }
        if let Some(id) = f.find("Ok").and_then(|b| f.nodes[b].parent) {
            let n = &mut f.nodes[id];
            n.pos = (n.pos.0 + dw / 2, n.pos.1 + dh);
            n.depth = 6.0;
        }
    }
    // «Моды»: снимок меню — во весь экран, окно — `+ (ΔW div 2, ΔH div 2)`.
    if f.screen == "ModsManager" {
        f.anchor_name("MainPanel", &[Full]);
        f.anchor_name("BGBuf", &[Full]);
        if let Some(id) = f.find("Confirm").and_then(|b| f.nodes[b].parent) {
            f.anchor(id, Center);
        }
    }
    // «Рекорды»: фон 1920×1200 — во весь экран с уменьшением (как «Об авторах»), окно и панель
    // «на сервер» — `+ (ΔW div 2, ΔH div 2)`.
    if f.screen == "Score" {
        let (dw, dh) = (f.size.0 - 1024, f.size.1 - 768);
        if let Some(id) = f
            .nodes
            .iter()
            .position(|n| n.param("Image") == Some("GI,Bm.FormScore2.2bg"))
        {
            f.anchor(id, Cover);
        }
        shift(f, "PanelWin", dw / 2, dh / 2);
        shift(f, "PanelToServer", dw / 2, dh / 2);
    }
    // «Достижения»: фон-снимок — во весь экран, окно 973×740 — по центру экрана.
    if f.screen == "Achievements" {
        let (w, h) = f.size;
        f.anchor_name("BGBuf", &[Full]);
        if let Some(id) = f.find("MainPanel") {
            f.nodes[id].pos = ((w - 973) / 2, (h - 740) / 2);
        }
    }
    // Квесты из меню: фон — во весь экран, окно — по центру; при `ΔH < 0` — `(H − 692) div 2`.
    if f.screen == "LoadQuest" {
        let (w, h) = f.size;
        f.anchor_name("BGBuf", &[Full]);
        if let Some(id) = f.find("MainPanel") {
            let dh = h - 768;
            let n = &mut f.nodes[id];
            n.pos.0 += (w - 1024) / 2;
            n.pos.1 = if dh < 0 {
                (h - 692) / 2
            } else {
                n.pos.1 + dh / 2
            };
        }
    }
    // Разговор в космосе: рамка радара — следующий за `MapPanel` брат, тоже `+ΔW`.
    if f.screen == "Talk"
        && let Some(id) = f.find("MapPanel").and_then(|m| f.next_sibling(m))
    {
        f.anchor(id, Right);
    }
    if matches!(f.screen.as_str(), "Count" | "Number") {
        f.anchor_name("MainPanel", &[Full]);
        f.anchor_name("BGBuf", &[Full]);
        if let Some(p) = f.find("Ok").and_then(|s| f.nodes[s].parent) {
            f.anchor(p, Center);
        }
    }
    // Выбор лица: корень и фон — `W×H`; при `ΔH < 0` `SubPanel` — в `(0, ΔH)`, размер
    // `W × (H − ΔH)`; по горизонтали ничего не сдвигается (при 1280×720 всё поднято на 48, у левого края).
    if f.screen == "SelectFace" {
        f.anchor_name("MainPanel", &[Full]);
        f.anchor_name("BGBuf", &[Full]);
        let (w, h) = f.size;
        let dh = h - 768;
        if dh < 0
            && let Some(id) = f.find("SubPanel")
        {
            f.nodes[id].pos = (0, dh);
            f.nodes[id].size = (w, h - dh);
        }
    }
    // Экран наград: корень и фон — `W×H`, окно `RewardPanel` — `+ (ΔW div 2, ΔH div 2)`.
    if f.screen == "Rewards" {
        f.anchor_name("MainPanel", &[Full]);
        f.anchor_name("BGBuf", &[Full]);
        f.anchor_name("RewardPanel", &[Center]);
    }
    if f.screen == "AB" {
        arcade(f);
    }
    if f.screen == "Introduction" {
        introduction(f);
    }
    if f.screen == "GameEnd" {
        game_end(f);
    }
    if f.screen == "Jump" {
        f.anchor_name("Film", &[Full]);
        panel_load(f);
    }
    if f.screen == "GameLoad" {
        panel_load(f);
    }
    if f.screen == "Load" {
        for n in ["IntroRect", "Intro", "Film"] {
            f.anchor_name(n, &[Full]);
        }
        panel_load(f);
    }
    // Фон нижней панели `2BG` (1024×82) шире 1024: столбцы 0…429 — у левого края, правые
    // 593 (431…1023) — у правого, столбец 430 повторяется между ними.
    if f.size.0 > 1024
        && let Some(id) = f.find("PM_ImageBG")
    {
        f.nodes[id].p.insert("Slice3".into(), "430,431".into());
        f.nodes[id].p.insert("KindX".into(), "Left".into());
    }
    if let Some(p) = f.find("PM_Ship").and_then(|s| f.nodes[s].parent) {
        f.anchor(p, FullWidth);
        f.anchor(p, Down);
    }
}
