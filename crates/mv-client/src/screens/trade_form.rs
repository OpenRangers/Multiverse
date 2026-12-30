//! Заполнение формы `ML.GoodsShop`: строки товаров, значки, деньги и место, фон города.
//! Данные — [`TradeView`]; откуда они (сервер или пример) — не здесь.

use super::trade::{self, Good, ROW_GOODS};
use crate::forms::res::Res;
use crate::forms::{Form, Rect};

/// Что показывает экран торговли на планете.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TradeView {
    /// По номеру товара, не по строке.
    pub goods: [Good; 8],
    pub money: u64,
    /// Долг игрока: деньги на панели — он, красным.
    pub debt: u64,
    /// Свободное место в трюме.
    pub free: i64,
    pub planet: String,
    /// Раса населения (`Maloc`, `Peleng`, `People`, `Fei`, `Gaal`) и пиратская ли планета — фон.
    pub race: String,
    pub pirate: bool,
    /// Внутреннее имя владельца планеты (`Maloc` … `Gaal`, `PirateClan`; прочие — пусто): окно «нет лицензии на
    /// починку» `FormShip.NotLicenseForRepair<владелец>`.
    pub owner: String,
    /// Вид экономики (0…2) и правление (0…4) — подпись `CharFace`.
    pub economy: u8,
    pub government: u8,
    /// Отношение планеты к игроку (0…100; `None` — данных нет).
    pub relation: Option<i32>,
    /// Население планеты как в сейве, тысячи (протокол 14); нет — строки населения в окне «о планете» нет.
    pub population: Option<u32>,
    /// Эмблема окна «о планете» — `<имя>` картинки `Bm.Race.Emblem.2<имя>` (протокол 100); нет — эмблемы нет.
    pub emblem: Option<String>,
    /// Главная пиратская планета (по описанию звёзд, `PlanetUi::set_main_pirate`): отказа «плохие отношения» нет,
    /// категория отношения 0 поднимается до 1.
    pub main_pirate: bool,
    /// Записка с точно такими ценами у игрока уже есть — «записать цены» недоступна.
    pub prices_noted: bool,
}

/// Подпись `CharFace`: краткое название экономики `Economy.ShortName.<0…2>` и правление
/// `Goverment.Type.<0…4>` (ключ с опечаткой — как в данных), двумя строками; у главной пиратской планеты — пусто.
pub fn char_face(v: &TradeView, lang: &dyn Fn(&str) -> Option<String>) -> String {
    if v.main_pirate {
        return String::new();
    }
    let eco = lang(&format!("Economy.ShortName.{}", v.economy)).unwrap_or_default();
    let gov = lang(&format!("Goverment.Type.{}", v.government)).unwrap_or_default();
    format!("{eco}\n{gov}")
}

/// Цвет подписей нижней панели и цвет предупреждения.
const PANEL_COLOR: [u8; 3] = [200, 240, 255];
const WARN_COLOR: [u8; 3] = [255, 128, 61];

/// Торговец планеты и станции: три бота `Bm.Captain.2ShopBot1…3`. С бота 1 со
/// случайного кадра; после каждого круга бота 1 — жребий 1…5: 1–2 бот 1 дальше, 3–4 бот 2, 5 бот 3; после круга бота
/// 2 или 3 — снова бот 1. Смена — обе картинки, анимация с кадра 0. Круг: бот 1 — 51 кадр, боты 2 и 3 — 100, по 100 мс.
/// `FaceI` / `FaceA` торговли — зеркалом по горизонтали.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TradeBot {
    /// Номер бота 1…3 и время кадра 0 его круга.
    pub bot: u8,
    pub start: u64,
}

const BOT_FRAME_MS: u64 = 100;

fn bot_frames(bot: u8) -> u64 {
    if bot == 1 { 51 } else { 100 }
}

impl TradeBot {
    /// Вход в торговлю: бот 1 со случайного кадра (`first` — 0…50).
    pub fn new(now: u64, first: u32) -> Self {
        TradeBot {
            bot: 1,
            start: now.saturating_sub(u64::from(first) * BOT_FRAME_MS),
        }
    }

    /// Шаг по часам: конец круга — следующий бот (жребий `roll` — 1…5, зовётся только после круга бота 1); картинки и
    /// кадр — в форму.
    pub fn tick(&mut self, f: &mut Form, now: u64, roll: &mut dyn FnMut() -> u32) {
        loop {
            let len = bot_frames(self.bot) * BOT_FRAME_MS;
            if now < self.start + len {
                break;
            }
            let end = self.start + len;
            self.bot = if self.bot == 1 {
                match roll() {
                    1 | 2 => 1,
                    3 | 4 => 2,
                    _ => 3,
                }
            } else {
                1
            };
            self.start = end;
        }
        // «Анимация капитанов» выключена — только первый кадр бота.
        let frame = if super::settings::live().anim_captain {
            (now - self.start) / BOT_FRAME_MS
        } else {
            0
        };
        let b = self.bot;
        f.set_image("FaceI", &format!("Bm.Captain.2ShopBot{b}i"));
        f.set_image("FaceA", &format!("Bm.Captain.2ShopBot{b}a"));
        for k in ["FaceI", "FaceA"] {
            if let Some(id) = f.find(k) {
                let n = &mut f.nodes[id];
                n.p.insert("MvMirror".into(), "1".into());
                if k == "FaceA" {
                    n.p.insert("MvFrame".into(), frame.to_string());
                    n.p.insert("MvCarry".into(), "True".into());
                }
            }
        }
    }
}

/// Собеседник торговли в космосе: ключ портрета капитана без `i` / `a` и ключ портрета его корабля.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Partner {
    pub captain: String,
    pub ship: Option<String>,
}

/// Портреты собеседника: `FaceI` / `FaceA` — его капитан зеркалом, `GraphBufFace` — его корабль, вписанный в 52×52,
/// рамка — `2AllL`. Буфер анимации свой: капитан с тем же лицом бывает и у игрока, и в окне разговора под
/// экраном, а кадр у каждого другой.
pub fn fill_partner(f: &mut Form, p: &Partner, exists: &dyn Fn(&str) -> bool) {
    let key = format!("{}i", p.captain);
    let key = super::pilot::resolve_portrait(&key, exists);
    f.set_image("FaceI", key);
    super::pilot::captain_anim(f, "FaceA", key);
    for k in ["FaceI", "FaceA"] {
        if let Some(id) = f.find(k) {
            f.nodes[id].p.insert("MvMirror".into(), "1".into());
        }
    }
    if let Some(id) = f.find("FaceA") {
        f.nodes[id].p.insert("MvBuf".into(), "Partner".into());
    }
    place_ship(f, p.ship.as_deref());
}

/// Анимация капитана собеседника начинается со случайного кадра; без «Анимации капитанов» — первый кадр.
pub fn start_partner(f: &mut Form, res: &mut Res, now: u64, rng: &mut u64) {
    let Some(id) = f.find("FaceA") else { return };
    let n = &f.nodes[id];
    if n.param("Stop").is_some() || n.param("MvCurFrame").is_some() {
        return;
    }
    if let (_, Some(len)) = crate::forms::draw::gai_pos(&f.screen, n, res, now) {
        let k = super::form_sound::rand_below(rng, len);
        let p = &mut f.nodes[id].p;
        p.insert("MvCurFrame".into(), format!("{k},{now}"));
    }
}

/// Портрет станции или корабля-собеседника в `GraphBufFace` — вписан в 52×52 с сохранением сторон; рамка `2AllL`.
pub fn place_ship(f: &mut Form, key: Option<&str>) {
    f.set_image("ImageFace", "Bm.FormGoods2.2AllL");
    f.set_active("ImageFace", true);
    if let (Some(k), Some(id)) = (key, f.find("GraphBufFace")) {
        let n = &mut f.nodes[id];
        n.kind = crate::forms::Kind::Image;
        n.p.insert("Image".into(), format!("GI,{k}"));
        n.p.insert("MvFitAny".into(), "52".into());
    }
}

/// Рамка картинки по ключу: `(l, t, w, h)`.
pub type FrameOf<'a> = &'a dyn Fn(&str) -> Option<(i32, i32, u32, u32)>;

/// Заполнить экран.
pub fn fill(f: &mut Form, v: &TradeView, frame: FrameOf) {
    for (i, &k) in ROW_GOODS.iter().enumerate() {
        fill_row(f, i, &v.goods[k], frame);
    }
    super::planet_ui::money_label(f, v.money, v.debt);
    f.set_text("PM_FreeSpace", &v.free.to_string());
    let warn = v.free < 0;
    f.set_text_color("PM_FreeSpace", if warn { WARN_COLOR } else { PANEL_COLOR });
    f.set_active("PM_WarningSpace", warn);
    f.set_active("PM_WarningMoney", false);
    f.set_text("NameFace", &v.planet);
    // Торговец на планете: картинка и анимация `Bm.Captain.2ShopBot1i` / `…1a`.
    f.set_image("FaceI", "Bm.Captain.2ShopBot1i");
    f.set_image("FaceA", "Bm.Captain.2ShopBot1a");
    let bg = if v.pirate {
        format!("Bm.City.{}Pirate", v.race)
    } else {
        format!("Bm.City.{}", v.race)
    };
    f.set_image("BGCity", &bg);
    f.set_active("BGCity", true);
    f.set_active("BGCity2", false);
    // Режим «планета»: кнопки станции и подписи режима «космос» выключены.
    for n in [
        "PanelRuins",
        "ADD_Space",
        "ADD_Money",
        "ADD_WarningSpace",
        "ADD_WarningMoney",
        "GS_Help",
    ] {
        f.set_active(n, false);
    }
    f.set_active("PanelPlanet", true);
    destination(f, None);
}

/// Колонка, куда перейдёт выбранный товар.
pub fn destination(f: &mut Form, buy: Option<bool>) {
    f.set_active("DownLeft", buy == Some(false));
    f.set_active("DownRight", buy == Some(true));
}

/// Строка `i`: числа, значки запаса, «выгодно», «запрещено», доступность строк-кнопок.
fn fill_row(f: &mut Form, i: usize, g: &Good, frame: FrameOf) {
    let (l, r) = (i, i + 10);
    f.set_text(&format!("TovCnt{l}"), &trade::number(g.stock, g.stock));
    f.set_text(&format!("TovPrice{l}"), &trade::number(g.buy, g.stock));
    f.set_text(&format!("TovCnt{r}"), &trade::number(g.hold, g.hold));
    f.set_text(&format!("TovPrice{r}"), &trade::number(g.sell, g.hold));
    // Шрифт чисел — по настройке `FontDialog`.
    let font = super::settings::dialog_font();
    for name in [
        format!("TovCnt{l}"),
        format!("TovPrice{l}"),
        format!("TovCnt{r}"),
        format!("TovPrice{r}"),
    ] {
        if let Some(id) = f.find(&name) {
            f.nodes[id].p.insert("Font".into(), font.into());
        }
    }
    let icon = format!("Bm.FormGoods2.2Goods{}", i + 1);
    icons(
        f,
        &format!("TovImgCnt{l}"),
        &icon,
        trade::stock_icons(g.stock, g.base_stock),
        trade::icon_step(i, false),
        frame,
    );
    icons(
        f,
        &format!("TovImgCnt{r}"),
        &icon,
        trade::stock_icons(g.hold, g.base_stock),
        trade::icon_step(i, true),
        frame,
    );
    cool(f, &format!("TovCool{}", l + 1), trade::cool_stock(g), frame);
    cool(
        f,
        &format!("TovCool{}", r + 1),
        u32::from(trade::cool_hold(g)),
        frame,
    );
    f.set_active(&format!("TovPermit{}", l + 1), g.illegal);
    f.set_active(&format!("TovPermit{}", r + 1), g.illegal);
    f.set_disabled(&format!("Tov{l}"), g.stock == 0);
    f.set_disabled(&format!("Tov{r}"), g.hold == 0);
}

/// `m` значков в панели в точках `(j · шаг, 0)`, глубина `j` — левый сверху.
fn icons(f: &mut Form, panel: &str, key: &str, m: u32, step: i32, frame: FrameOf) {
    f.clear_added(panel);
    let (w, h) = frame(key).map_or((1, 1), |r| (r.2 as i32, r.3 as i32));
    for j in 0..m as i32 {
        f.add_image(panel, key, Rect::new(j * step, 0, w, h), f64::from(j));
    }
}

/// `m` значков «выгодно» справа налево от правого края панели: `x = 90 − (ширина + 1)·(j + 1)`.
fn cool(f: &mut Form, panel: &str, m: u32, frame: FrameOf) {
    let key = "Bm.FormGoods2.2Good";
    f.clear_added(panel);
    let (w, h) = frame(key).map_or((1, 1), |r| (r.2 as i32, r.3 as i32));
    for j in 0..m as i32 {
        f.add_image(panel, key, Rect::new(90 - (w + 1) * (j + 1), 0, w, h), 0.0);
    }
}

/// Пример данных для показа экрана без сервера (`--form GoodsShop --demo`).
pub fn demo() -> TradeView {
    let row = |stock, hold, buy, sell, illegal| Good {
        stock,
        hold,
        buy,
        sell,
        base_stock: 600,
        min_price: buy * 7 / 10,
        max_price: buy * 2,
        avg_cost: sell.saturating_sub(5),
        illegal,
    };
    TradeView {
        goods: [
            row(812, 20, 34, 30, false),
            row(240, 0, 98, 88, false),
            row(55, 3, 410, 380, false),
            row(0, 12, 190, 172, false),
            row(1300, 0, 21, 18, false),
            row(64, 0, 260, 236, true),
            row(9, 2, 520, 470, true),
            row(170, 0, 1210, 1100, true),
        ],
        money: 12_480,
        debt: 0,
        free: -6,
        planet: "Эйпентак".into(),
        race: "Fei".into(),
        pirate: false,
        owner: "Fei".into(),
        economy: 1,
        government: 2,
        relation: Some(60),
        population: Some(2_350_000),
        emblem: Some("Fei".into()),
        main_pirate: false,
        prices_noted: false,
    }
}
