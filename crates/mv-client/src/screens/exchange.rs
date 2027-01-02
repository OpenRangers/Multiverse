//! Окно обмена между игроками партии: что предлагает собеседник — слева, что предлагаю я — справа, как в
//! торговле между кораблями; рядом — раскрытый трюм моего корабля.
//!
//! Корпус, портреты и имена — форма торговли `ML.GoodsShop` из данных игры без её строк, панель трюма — картинки экрана
//! корабля, окно количества — `ML.Count`. Свои тут только кнопка-рукопожатие и плашки строк. Правил обмена окно не знает: предложения, согласия и нехватку места присылает сервер
//! ([`mv_proto::ExchangeInfo`]), отсюда уходят [`Act`].
//!
//! - Щелчок по предмету трюма предлагает его, по предложенному — убирает; у товара и стопки — окно количества (0 —
//!   убрать). Щелчок по своей строке убирает её. Деньги — щелчок по их плашке.
//! - Рукопожатие — согласие с тем, что на экране; повторный щелчок его снимает.

use super::script_ask::ScriptWin;
use super::ship::Hold;
use super::{shop, trade_form};
use crate::forms::res::Res;
use crate::forms::{Event, Form, Kind, NodeId, Rect, build};
use crate::gfx::{Draw, Gfx};
use mv_proto::{
    ExchangeInfo, ExchangeLot, ExchangeSide, ItemInfo, PilotInfo, ScriptAnswer, ScriptAsk,
};

const ATLAS: &[u8] = include_bytes!("../../data/exchange/ExchangeAtlas.png");
/// Части атласа: имя, x, y, ширина, высота.
const PARTS: [(&str, [u32; 4]); 12] = [
    ("HandN", [0, 0, 136, 66]),
    ("HandA", [138, 0, 136, 66]),
    ("HandD", [276, 0, 136, 66]),
    ("HandH", [414, 0, 136, 66]),
    ("HandOk", [552, 0, 136, 66]),
    ("Row", [0, 68, 166, 39]),
    ("RowA", [168, 68, 166, 39]),
    ("RowNone", [336, 68, 166, 39]),
    ("RowOk", [504, 68, 166, 39]),
    ("Money", [0, 109, 209, 28]),
    ("MoneyNone", [211, 109, 209, 28]),
    ("MoneyOk", [422, 109, 209, 28]),
];

/// Корпус торговли и панель трюма: размеры и место друг против друга (трубы панели прячутся под корпус).
const SHELL: (i32, i32) = (789, 537);
const PANEL: (i32, i32) = (328, 598);
const PANEL_DX: i32 = 733;
const SHELL_DY: i32 = 30;
/// Клетки трюма: место первой, шаг, сторона, столбцов и рядов.
const CELLS: (i32, i32) = (82, 59);
const STEP: i32 = 42;
const CELL: i32 = 39;
const COLS: usize = 5;
const ROWS: usize = 11;
/// Страницы корпуса: левый край строк собеседника и моих, верх первой строки и шаг, верх плашки денег, центр кнопки.
const PAGES: [i32; 2] = [163, 417];
const LOT_Y: i32 = 97;
const LOT_STEP: i32 = 47;
const MONEY_Y: i32 = 386;
const HAND_Y: i32 = 466;
const PAGE_W: i32 = 209;

const WHITE: &str = "235,250,250";
const RED: &str = "255,120,110";

/// Что игрок сделал в окне.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Put {
        item: u32,
        goods: Option<u8>,
        count: u32,
    },
    Money(u32),
    Ok {
        rev: u32,
        ok: bool,
    },
    Close,
}

/// Всё, что показывает окно.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub info: ExchangeInfo,
    /// Собеседник: имя игрока для строк, надписи и портреты корпуса.
    pub name: String,
    pub title: String,
    pub kind_line: String,
    pub partner: trade_form::Partner,
    pub pilot: PilotInfo,
    /// Трюм моего корабля и эмблема на карточках товара.
    pub hold: Vec<Hold>,
    pub emblem: String,
}

/// Место под мышью.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Hold(usize),
    Mine(usize),
    Theirs(usize),
    Money,
}

/// О чём спрашивает окно количества.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Item(u32),
    Goods(u8),
    Money,
}

#[derive(Default)]
pub struct ExchangeWin {
    data: Data,
    form: Option<Form>,
    /// Первая показанная клетка трюма.
    off: usize,
    ask: Option<(Asked, ScriptWin)>,
    pressed: Option<Spot>,
    /// Согласие или отзыв на показанных условиях. Обновление может прийти и до следующей отрисовки.
    shown_ok: Option<Act>,
    pressed_ok: Option<Act>,
    /// Последняя попытка не удалась: строк больше некуда.
    full: bool,
    stale: bool,
}

fn lang(res: &Res, key: &str) -> String {
    build::lang(&res.cfg, key).unwrap_or_default()
}

/// Число с пробелами между тысячами.
fn number(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// Кусок картинки `[x, y, ширина, высота]`.
fn cut(im: &mv_media::Rgba, [x, y, w, h]: [u32; 4]) -> mv_media::Rgba {
    let row = |j: u32| {
        let at = ((y + j) * im.w + x) as usize * 4;
        im.px[at..at + w as usize * 4].iter().copied()
    };
    mv_media::Rgba {
        w,
        h,
        px: (0..h).flat_map(row).collect(),
    }
}

/// Свои картинки окна: части атласа, пустая клетка трюма и монеты — вырезки из картинок самой игры.
fn pictures(res: &mut Res) {
    if res.has_made("Mv.Ex.Row") {
        return;
    }
    if let Ok(im) = image::load_from_memory(ATLAS) {
        let im = im.into_rgba8();
        let all = mv_media::Rgba {
            w: im.width(),
            h: im.height(),
            px: im.into_raw(),
        };
        for (name, part) in PARTS {
            res.insert_rgba(&format!("Mv.Ex.{name}"), cut(&all, part));
        }
    }
    if let Some(im) = res.rgba("Bm.FormShip2.2RHBg")
        && im.w >= 121
        && im.h >= 98
    {
        let cell = [CELLS.0 as u32, CELLS.1 as u32, CELL as u32, CELL as u32];
        res.insert_rgba("Mv.Ex.Cell", cut(&im, cell));
    }
    if let Some(im) = res.rgba("Bm.FormGoods2.2Image")
        && im.w >= 356
        && im.h >= 82
    {
        let mut coin = cut(&im, [332, 60, 24, 22]);
        for p in coin.px.as_chunks_mut::<4>().0 {
            if i32::from(p[0]) - i32::from(p[2]) <= 30 {
                p[3] = 0;
            }
        }
        // Плашка числа окна количества — с монетами вместо ящика.
        if let Some(mut k) = res
            .rgba("Bm.FormCount2.2Kind1")
            .filter(|k| k.w >= 106 && k.h >= 28)
        {
            let at = |x: u32, y: u32| ((y * k.w + x) * 4) as usize;
            let base: [u8; 3] = [0, 1, 2].map(|c| k.px[at(60, 14) + c]);
            for (y, x) in (6..28).flat_map(|y| (76..104).map(move |x| (y, x))) {
                let p = at(x, y);
                let (cx, cy) = (x.wrapping_sub(78), y - 6);
                let src = if cx < coin.w && cy < coin.h {
                    let c = ((cy * coin.w + cx) * 4) as usize;
                    if coin.px[c + 3] > 0 {
                        &coin.px[c..c + 3]
                    } else {
                        &base[..]
                    }
                } else {
                    &base[..]
                };
                k.px[p..p + 3].copy_from_slice(src);
            }
            res.insert_rgba("Mv.Ex.Count", k);
        }
        res.insert_rgba("Mv.Ex.Coin", coin);
    }
}

fn image(f: &mut Form, parent: NodeId, name: &str, key: &str, r: Rect, depth: f64) -> NodeId {
    let id = f.add_child(parent, Kind::Image, r, depth);
    let n = &mut f.nodes[id];
    n.name = name.into();
    n.p.insert("Image".into(), format!("GI,{key}"));
    n.p.insert("KindX".into(), "Left".into());
    n.p.insert("KindY".into(), "Top".into());
    id
}

struct Text<'a> {
    font: &'a str,
    color: &'a str,
    align: &'a str,
}

fn label(f: &mut Form, parent: NodeId, name: &str, text: &str, t: Text, r: Rect) -> NodeId {
    let id = f.add_child(parent, Kind::Label, r, 1.0);
    let n = &mut f.nodes[id];
    n.name = name.into();
    n.text = vec![text.to_string()];
    for (k, v) in [
        ("Font", t.font),
        ("TextColor", t.color),
        ("AlignX", t.align),
        ("AlignY", "Center"),
        ("WordWrap", "False"),
    ] {
        n.p.insert(k.into(), v.into());
    }
    id
}

/// Кнопка с картинками `<key>N`, `A`, `D`, `H` и звуками кнопок игры.
fn button(res: &Res, f: &mut Form, parent: NodeId, name: &str, key: &str, r: Rect) {
    let id = f.add_child(parent, Kind::Button, r, 0.0);
    let n = &mut f.nodes[id];
    n.name = name.into();
    n.p.extend(build::style(&res.cfg, "Style.GB.SoundNormal"));
    for (k, s) in [
        ("ImageNormal", "N"),
        ("ImageNormalA", "A"),
        ("ImageDown", "D"),
        ("ImageDisable", "H"),
    ] {
        n.p.insert(k.into(), format!("GI,{key}{s}"));
    }
    n.p.insert("Kind".into(), "Disable".into());
    n.p.insert("KindHit".into(), "Rect".into());
}

fn lot_of(h: &Hold) -> Option<(u32, Option<u8>, u32)> {
    match h {
        Hold::Goods { kind, count } => Some((0, Some(*kind), *count)),
        Hold::Item(it) => Some((it.id, None, it.stack.unwrap_or(1).max(1))),
        Hold::Hole => None,
    }
}

fn same(l: &ExchangeLot, item: u32, goods: Option<u8>) -> bool {
    match goods {
        Some(_) => l.goods == goods,
        None => l.item.as_ref().is_some_and(|i| i.id == item),
    }
}

impl ExchangeWin {
    /// Новое состояние обмена; открытое окно количества и место в трюме остаются.
    pub fn set(&mut self, data: Data) {
        if self.data != data {
            if self.data.info.rev != data.info.rev || self.data.info.mine.ok != data.info.mine.ok {
                self.shown_ok = None;
                self.pressed_ok = None;
            }
            if let Some(Spot::Mine(k)) = self.pressed {
                let lot = |d: &Data| {
                    d.info
                        .mine
                        .lots
                        .get(k)
                        .map(|l| (l.item.as_ref().map(|i| i.id), l.goods))
                };
                if lot(&self.data) != lot(&data) {
                    self.pressed = None;
                }
            }
            self.full = false;
            self.data = data;
            self.stale = true;
        }
    }

    /// Левый верхний угол панели трюма и корпуса вместе и сдвиг панели от корпуса. Уже 1061 точки экран не вмещает их
    /// целиком: панель заходит под корпус глубже, лишнее уходит за левый край, чтобы стрелки трюма остались на экране.
    fn origin(size: (i32, i32)) -> (i32, i32, i32) {
        let y = ((size.1 - PANEL.1) / 2 - 13).max(0);
        let w = PANEL_DX + PANEL.0;
        if size.0 >= w {
            return ((size.0 - w) / 2, y, PANEL_DX);
        }
        (size.0 + 8 - (w - 10), y, PANEL_DX - 10)
    }

    /// Форма торговли без строк, фона и панелей; корпус — на своём месте.
    fn build(&self, res: &mut Res, size: (i32, i32)) -> Option<Form> {
        let mut f = build::build(&res.cfg, "GoodsShop")?;
        f.layout(size.0, size.1, &|k| res.frame(k));
        let main = f.find("MainPanel")?;
        let shell = f.find("GoodsPanel")?;
        for c in f.nodes[main].children.clone() {
            f.nodes[c].active = c == shell;
        }
        for c in f.nodes[shell].children.clone() {
            let n = &mut f.nodes[c];
            let off = ["Tov", "Down", "UserMsgAdd", "GS_"];
            if off.iter().any(|p| n.name.starts_with(p)) {
                n.active = false;
            }
        }
        let (x, y, dx) = Self::origin(size);
        let up = f.nodes[main].abs;
        f.nodes[shell].pos = (x - up.0, y + SHELL_DY - up.1);
        // Панель трюма — под корпусом.
        let depth = f.nodes[shell].depth + 1.0;
        let at = Rect::new(x + dx - up.0, y - up.1, PANEL.0, PANEL.1);
        let hold = f.add_child(main, Kind::Panel, at, depth);
        f.nodes[hold].name = "ExHold".into();
        image(
            &mut f,
            hold,
            "ExHoldBg",
            "Bm.FormShip2.2RHBg",
            Rect::new(0, 0, PANEL.0, PANEL.1),
            9.0,
        );
        let title = lang(res, "FormShip.LHold");
        let look = Text {
            font: "Font.2Ranger",
            color: "31,19,4",
            align: "Center",
        };
        let id = label(
            &mut f,
            hold,
            "ExHoldTitle",
            &title,
            look,
            Rect::new(154, 27, 68, 21),
        );
        f.nodes[id].p.insert("AlignY".into(), "CenterEx".into());
        for (name, key, r) in [
            ("ExUp", "Bm.FormShip2.2RHUp", Rect::new(301, 274, 24, 20)),
            (
                "ExDown",
                "Bm.FormShip2.2RHDown",
                Rect::new(301, 297, 24, 19),
            ),
        ] {
            button(res, &mut f, hold, name, key, r);
        }
        let cells = f.add_child(
            hold,
            Kind::Panel,
            Rect::new(CELLS.0, CELLS.1, 208, 460),
            1.0,
        );
        f.nodes[cells].name = "ExCells".into();
        // Страницы и строка над корпусом — слой поверх корпуса.
        let pages = f.add_child(shell, Kind::Panel, Rect::new(0, 0, SHELL.0, SHELL.1), 1.0);
        f.nodes[pages].name = "ExPages".into();
        let line = f.add_child(
            main,
            Kind::Panel,
            Rect::new(x - up.0, y - up.1, PANEL_DX, SHELL_DY),
            1.0,
        );
        f.nodes[line].name = "ExLine".into();
        f.relayout();
        Some(f)
    }

    /// Что сейчас важно знать — строкой над корпусом.
    fn note(&self) -> String {
        let (i, name) = (&self.data.info, &self.data.name);
        if i.mine.short > 0 {
            format!("В вашем трюме не хватит места: {}.", i.mine.short)
        } else if i.theirs.short > 0 {
            format!(
                "У игрока {name} не хватит места в трюме: {}.",
                i.theirs.short
            )
        } else if self.full {
            format!("В предложении помещается строк: {}.", i.max)
        } else if i.theirs.ok {
            format!("{name} соглашается на обмен. Нажмите рукопожатие, чтобы завершить.")
        } else if i.mine.ok {
            format!("Вы согласились. Ждём согласия: {name}.")
        } else {
            "Щёлкните предмет в трюме, чтобы предложить его.".into()
        }
    }

    fn can_agree(&self) -> bool {
        let i = &self.data.info;
        let empty = |s: &ExchangeSide| s.lots.is_empty() && s.money == 0;
        i.mine.short <= 0 && i.theirs.short <= 0 && !(empty(&i.mine) && empty(&i.theirs))
    }

    fn page(&self, res: &Res, f: &mut Form, pages: NodeId, mine: bool, hover: Option<Spot>) {
        let i = &self.data.info;
        let s = if mine { &i.mine } else { &i.theirs };
        let x = PAGES[usize::from(mine)];
        let text = |font, color, align| Text { font, color, align };
        // Шапка: вес и цена предложенного.
        let weight: i32 = s.lots.iter().map(|l| l.size).sum();
        let price: u64 = s.lots.iter().map(|l| u64::from(l.price)).sum();
        let other = if mine { &i.theirs } else { &i.mine };
        let bad = if other.short > 0 { RED } else { WHITE };
        let look = text("Font.Verdana9bold", bad, "Left");
        label(
            f,
            pages,
            "ExWeight",
            &weight.to_string(),
            look,
            Rect::new(x + 43, 60, 60, 20),
        );
        let look = text("Font.Verdana9bold", WHITE, "Right");
        label(
            f,
            pages,
            "ExPrice",
            &number(price),
            look,
            Rect::new(x + 79, 57, 90, 20),
        );
        for k in 0..usize::from(i.max) {
            let y = LOT_Y + LOT_STEP * k as i32;
            image(
                f,
                pages,
                "ExCell",
                "Mv.Ex.Cell",
                Rect::new(x, y, CELL, CELL),
                5.0,
            );
            let lot = s.lots.get(k);
            let plate = match lot {
                None => "Mv.Ex.RowNone",
                Some(_) if mine && hover == Some(Spot::Mine(k)) => "Mv.Ex.RowA",
                Some(_) if s.ok => "Mv.Ex.RowOk",
                Some(_) => "Mv.Ex.Row",
            };
            image(f, pages, "ExRow", plate, Rect::new(x + 43, y, 166, 39), 5.0);
            let Some(l) = lot else { continue };
            let (icon, name) = match (&l.item, l.goods) {
                (Some(it), _) => (
                    shop::icon_key(it).map(|k| format!("{k}s")),
                    shop::name(it, &|k| build::lang(&res.cfg, k)),
                ),
                (None, Some(g)) => (
                    super::planet_ui::goods_icon_key(g),
                    lang(res, &format!("Items.Goods.Name.{}", g + 1)),
                ),
                _ => (None, String::new()),
            };
            if let Some(key) = icon {
                let id = image(f, pages, "ExIcon", &key, Rect::new(x, y, CELL, CELL), 4.0);
                f.nodes[id].p.insert("MvFit".into(), CELL.to_string());
            }
            let many = l.goods.is_some() || l.count > 1;
            let about = match (l.goods, many) {
                (Some(_), _) => format!("{} ед.", l.count),
                (None, true) => format!("{} шт.", l.count),
                _ => format!("вес {}", l.size),
            };
            let about = format!("{about}, {} кр.", number(l.price.into()));
            let name = super::infoship::plain(&name);
            let look = text("Font.Verdana8", "0,0,0", "Left");
            label(
                f,
                pages,
                "ExName",
                &name,
                look,
                Rect::new(x + 51, y + 3, 156, 17),
            );
            let look = text("Font.Verdana8", "20,58,66", "Left");
            label(
                f,
                pages,
                "ExAbout",
                &about,
                look,
                Rect::new(x + 51, y + 19, 156, 17),
            );
            if many {
                let look = text("Font.2SmallBold", "255,226,90", "Right");
                let at = Rect::new(x, y + 25, CELL - 2, 13);
                let id = label(f, pages, "ExCount", &l.count.to_string(), look, at);
                f.nodes[id].depth = 0.5;
                f.nodes[id].p.insert("TextBorder".into(), "1".into());
            }
        }
        // Деньги: при общей казне делить нечего.
        let own = mine && i.money.is_some();
        let (plate, color) = match (s.money > 0 || own, s.ok) {
            (true, true) => ("Mv.Ex.MoneyOk", WHITE),
            (true, false) => ("Mv.Ex.Money", WHITE),
            _ => ("Mv.Ex.MoneyNone", "60,84,88"),
        };
        image(
            f,
            pages,
            "ExMoneyBg",
            plate,
            Rect::new(x, MONEY_Y, PAGE_W, 28),
            5.0,
        );
        if i.money.is_none() {
            let look = text("Font.Verdana8", color, "Center");
            label(
                f,
                pages,
                "ExMoney",
                "казна общая",
                look,
                Rect::new(x, MONEY_Y, PAGE_W, 28),
            );
        } else {
            image(
                f,
                pages,
                "ExCoin",
                "Mv.Ex.Coin",
                Rect::new(x + 178, MONEY_Y + 3, 24, 22),
                4.0,
            );
            let look = text("Font.Verdana9bold", color, "Right");
            let at = Rect::new(x + 60, MONEY_Y, 110, 28);
            label(f, pages, "ExMoney", &number(s.money.into()), look, at);
        }
        if own {
            for (k, (name, key)) in [("ExSub", "Sub"), ("ExAdd", "Add")].into_iter().enumerate() {
                let at = Rect::new(x + 5 + 24 * k as i32, MONEY_Y + 4, 21, 21);
                button(res, f, pages, name, &format!("Bm.FormCount2.2{key}"), at);
            }
        }
        let at = Rect::new(x + PAGE_W / 2 - 68, HAND_Y - 33, 136, 66);
        if s.ok {
            image(f, pages, "ExHandOk", "Mv.Ex.HandOk", at, 2.0);
        } else if !mine {
            image(f, pages, "ExHandOff", "Mv.Ex.HandH", at, 2.0);
        }
        if mine {
            button(res, f, pages, "ExOk", "Mv.Ex.Hand", at);
            if let Some(id) = f.find("ExOk") {
                f.nodes[id].btn.disable = !s.ok && !self.can_agree();
                if s.ok {
                    // Согласие дано: кнопка светится картинкой под собой, сама остаётся местом щелчка.
                    for k in ["ImageNormal", "ImageNormalA", "ImageDown"] {
                        f.nodes[id].p.insert(k.into(), "GI,Mv.Ex.HandOk".into());
                    }
                }
            }
        }
    }

    /// Заполнить форму заново: кнопки под мышью и нажатая остаются.
    fn fill(&mut self, res: &mut Res, main_text: &dyn Fn(&str) -> Option<String>) {
        let Some(mut f) = self.form.take() else {
            return;
        };
        let d = &self.data;
        let exists = |k: &str| res.frame(k).is_some();
        trade_form::fill_partner(&mut f, &d.partner, &exists);
        f.set_text("NameFace", &d.title);
        f.set_text("CharFace", &d.kind_line);
        let cfg = res.cfg.clone();
        super::pilot::fill_captain(&mut f, &d.pilot, &|k| build::lang(&cfg, k));
        super::pilot::fill_goods_ship(&mut f, &d.pilot, main_text);
        f.set_image("ImageFace", "Bm.FormGoods2.2AllL");
        let hover = self.spot(&f);
        let pressed = f.pressed_name();
        for p in ["ExPages", "ExCells", "ExLine"] {
            f.clear_added(p);
        }
        if let Some(pages) = f.find("ExPages") {
            self.page(res, &mut f, pages, false, hover);
            self.page(res, &mut f, pages, true, hover);
        }
        if let Some(line) = f.find("ExLine") {
            let look = Text {
                font: "Font.Verdana9",
                color: "214,240,245",
                align: "Center",
            };
            let at = Rect::new(28, 4, SHELL.0 - 56, 20);
            label(&mut f, line, "ExNote", &self.note(), look, at);
        }
        if let Some(cells) = f.find("ExCells") {
            for c in 0..COLS * ROWS {
                let Some(h) = self.data.hold.get(self.off + c) else {
                    break;
                };
                let icon = match h {
                    Hold::Goods { kind, .. } => super::planet_ui::goods_icon_key(*kind),
                    Hold::Item(it) => shop::icon_key(it).map(|k| format!("{k}s")),
                    Hold::Hole => None,
                };
                let Some(key) = icon else { continue };
                let (x, y) = ((c % COLS) as i32 * STEP, (c / COLS) as i32 * STEP);
                let id = image(
                    &mut f,
                    cells,
                    "ExItem",
                    &key,
                    Rect::new(x, y, CELL, CELL),
                    1.0,
                );
                f.nodes[id].p.insert("MvFit".into(), CELL.to_string());
                // Предложенное целиком — бледное.
                let whole = lot_of(h).is_some_and(|(item, goods, n)| {
                    let mut lots = self.data.info.mine.lots.iter();
                    lots.any(|l| same(l, item, goods) && l.count >= n)
                });
                if whole {
                    f.nodes[id].p.insert("MvAlpha".into(), "0.3".into());
                }
            }
        }
        f.set_disabled("ExUp", self.off == 0);
        f.set_disabled("ExDown", self.off + COLS * ROWS >= self.data.hold.len());
        f.relayout();
        let (x, y) = f.mouse;
        f.hover = None;
        f.mouse_move(x, y);
        f.events.retain(|e| !matches!(e, Event::Sound(_)));
        f.keep_pressed(pressed);
        self.shown_ok = Some(Act::Ok {
            rev: d.info.rev,
            ok: !d.info.mine.ok,
        });
        self.form = Some(f);
        self.stale = false;
    }

    /// Строка, клетка трюма или плашка денег под мышью.
    fn spot(&self, f: &Form) -> Option<Spot> {
        let (x, y) = f.mouse;
        if let Some(r) = f.find("ExCells").map(|id| f.nodes[id].rect)
            && r.has(x, y)
        {
            let (c, l) = ((x - r.x) / STEP, (y - r.y) / STEP);
            let inside = (x - r.x) % STEP < CELL && (y - r.y) % STEP < CELL;
            let k = self.off + l as usize * COLS + c as usize;
            let there = (c as usize) < COLS && k < self.data.hold.len();
            return (inside && there).then_some(Spot::Hold(k));
        }
        let r = f.find("ExPages").map(|id| f.nodes[id].rect)?;
        let (x, y) = (x - r.x, y - r.y);
        let mine = (0..2).find(|&k| (PAGES[k]..PAGES[k] + PAGE_W).contains(&x))? == 1;
        if (MONEY_Y..MONEY_Y + 28).contains(&y) {
            return (mine && self.data.info.money.is_some()).then_some(Spot::Money);
        }
        let k = usize::try_from(y - LOT_Y).ok()? / LOT_STEP as usize;
        let i = &self.data.info;
        let side = if mine { &i.mine } else { &i.theirs };
        let there = k < side.lots.len() && (y - LOT_Y) % LOT_STEP < CELL;
        there.then_some(if mine { Spot::Mine(k) } else { Spot::Theirs(k) })
    }

    /// Карточка предмета или товара под мышью и место, у которого ей стоять.
    pub fn card(&self) -> Option<(ItemInfo, (i32, i32, i32, i32))> {
        let f = self.form.as_ref().filter(|_| self.ask.is_none())?;
        let goods = |kind: u8, count: u32, price: u32| ItemInfo {
            id: u32::MAX - u32::from(kind),
            kind,
            size: i32::try_from(count).unwrap_or(i32::MAX),
            price,
            maker: 6,
            emblem: Some(self.data.emblem.clone()),
            ..ItemInfo::default()
        };
        let lot = |l: &ExchangeLot| match (&l.item, l.goods) {
            (Some(it), _) => Some(it.clone()),
            (None, Some(g)) => Some(goods(g, l.count, l.price)),
            _ => None,
        };
        let row = |k: usize, page: usize| {
            let r = f.nodes[f.find("ExPages").unwrap_or(0)].rect;
            (
                r.x + PAGES[page],
                r.y + LOT_Y + LOT_STEP * k as i32,
                CELL,
                CELL,
            )
        };
        let i = &self.data.info;
        match self.spot(f)? {
            Spot::Hold(k) => {
                let r = f.nodes[f.find("ExCells")?].rect;
                let c = k - self.off;
                let at = (
                    r.x + (c % COLS) as i32 * STEP,
                    r.y + (c / COLS) as i32 * STEP,
                    CELL,
                    CELL,
                );
                match self.data.hold.get(k)? {
                    Hold::Item(it) => Some((it.clone(), at)),
                    Hold::Goods { kind, count } => Some((goods(*kind, *count, 0), at)),
                    Hold::Hole => None,
                }
            }
            Spot::Mine(k) => Some((lot(i.mine.lots.get(k)?)?, row(k, 1))),
            Spot::Theirs(k) => Some((lot(i.theirs.lots.get(k)?)?, row(k, 0))),
            Spot::Money => None,
        }
    }

    pub fn draw(
        &mut self,
        res: &mut Res,
        gfx: &mut Gfx,
        now: u64,
        main_text: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<Draw> {
        let (w, h) = gfx.size();
        let size = ((w as i32).max(1024), (h as i32).max(600));
        pictures(res);
        if self.form.as_ref().is_none_or(|f| f.size != size) {
            let mouse = self.form.as_ref().map(|f| f.mouse);
            self.form = self.build(res, size);
            if let (Some(f), Some(m)) = (self.form.as_mut(), mouse) {
                f.mouse = m;
            }
            self.ask = None;
            self.stale = true;
        }
        if self.stale {
            self.fill(res, main_text);
        }
        let mut out = (self.form.as_ref()).map_or_else(Vec::new, |f| f.draw(res, gfx, now));
        if let Some((_, w)) = self.ask.as_mut() {
            w.tick(now);
            out.extend(w.form().draw(res, gfx, now));
        }
        out
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) {
        if let Some((_, w)) = self.ask.as_mut() {
            w.mouse_move(x, y);
        }
        let Some(mut f) = self.form.take() else {
            return;
        };
        let was = self.spot(&f);
        if self.ask.is_some() {
            f.mouse = (x, y);
        } else {
            f.mouse_move(x, y);
        }
        self.stale |= self.spot(&f) != was;
        self.form = Some(f);
    }

    pub fn mouse_down(&mut self) {
        if let Some((_, w)) = self.ask.as_mut() {
            w.mouse_down();
            return;
        }
        let Some(mut f) = self.form.take() else {
            return;
        };
        f.mouse_down();
        self.pressed = self.spot(&f).filter(|_| f.pressed.is_none());
        self.pressed_ok = self.shown_ok;
        self.form = Some(f);
    }

    pub fn mouse_up(&mut self, res: &mut Res) -> Option<Act> {
        if let Some((_, w)) = self.ask.as_mut() {
            let a = w.mouse_up();
            return self.answered(a);
        }
        let mut f = self.form.take()?;
        f.mouse_up();
        let mut clicks = Vec::new();
        f.events.retain(|e| match e {
            Event::Click(n) => {
                clicks.push(n.clone());
                false
            }
            Event::Sound(_) => true,
        });
        let spot = self.spot(&f).filter(|s| self.pressed == Some(*s));
        self.pressed = None;
        let size = f.size;
        self.form = Some(f);
        for c in clicks {
            match c.as_str() {
                "ButFormClose" => return Some(Act::Close),
                "ExOk" => return self.pressed_ok.take(),
                "ExSub" | "ExAdd" => self.ask_money(res, size),
                "ExUp" => self.scroll(false),
                "ExDown" => self.scroll(true),
                _ => {}
            }
        }
        match spot? {
            Spot::Hold(k) => self.offer(res, size, k),
            Spot::Mine(k) => {
                let l = self.data.info.mine.lots.get(k)?;
                let act = Act::Put {
                    item: l.item.as_ref().map_or(0, |i| i.id),
                    goods: l.goods,
                    count: 0,
                };
                self.click_sound();
                Some(act)
            }
            Spot::Money => {
                self.ask_money(res, size);
                None
            }
            Spot::Theirs(_) => None,
        }
    }

    fn click_sound(&mut self) {
        if let Some(f) = self.form.as_mut() {
            f.events.push(Event::Sound("Sound.ButtonClick".into()));
        }
    }

    /// Щелчок по клетке трюма: предложить, убрать или спросить число.
    fn offer(&mut self, res: &mut Res, size: (i32, i32), k: usize) -> Option<Act> {
        let h = self.data.hold.get(k)?.clone();
        let (item, goods, have) = lot_of(&h)?;
        let i = &self.data.info;
        let now = i
            .mine
            .lots
            .iter()
            .find(|l| same(l, item, goods))
            .map(|l| l.count);
        if now.is_none() && i.mine.lots.len() >= usize::from(i.max) {
            self.full = true;
            self.stale = true;
            if let Some(f) = self.form.as_mut() {
                f.events.push(Event::Sound("Sound.NoMoney".into()));
            }
            return None;
        }
        self.click_sound();
        if goods.is_none() && have <= 1 {
            return Some(Act::Put {
                item,
                goods,
                count: u32::from(now.is_none()),
            });
        }
        let (asked, name, icon) = match &h {
            Hold::Item(it) => (
                Asked::Item(item),
                super::infoship::plain(&shop::name(it, &|k| build::lang(&res.cfg, k))),
                shop::icon_key(it).map(|k| format!("{k}s")),
            ),
            _ => {
                let g = goods?;
                (
                    Asked::Goods(g),
                    lang(res, &format!("Items.Goods.Name.{}", g + 1)),
                    super::planet_ui::goods_icon_key(g),
                )
            }
        };
        let icon = icon.unwrap_or_default();
        self.ask(
            res,
            size,
            asked,
            &name.to_lowercase(),
            &icon,
            have,
            now.unwrap_or(have),
        );
        None
    }

    fn ask_money(&mut self, res: &mut Res, size: (i32, i32)) {
        if let Some(have) = self.data.info.money {
            let now = self.data.info.mine.money;
            self.ask(res, size, Asked::Money, "кредиты", "Mv.Ex.Coin", have, now);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ask(
        &mut self,
        res: &mut Res,
        size: (i32, i32),
        asked: Asked,
        name: &str,
        icon: &str,
        have: u32,
        now: u32,
    ) {
        let top = i32::try_from(have).unwrap_or(i32::MAX);
        let q = ScriptAsk::Count {
            title: icon.to_string(),
            text: format!("Предложить <color=0,50,200>{name}</color>"),
            min: 0,
            max: top,
            price: 0,
            limit: top,
            avail: top,
            total: i32::MAX,
            start: i32::try_from(now).unwrap_or(i32::MAX).min(top),
        };
        if let Some(mut w) = ScriptWin::open(res, size, 0, &q) {
            w.typing();
            if asked == Asked::Money && res.has_made("Mv.Ex.Count") {
                w.form_mut().set_image("Kind1", "Mv.Ex.Count");
            }
            if let Some(f) = &self.form {
                w.mouse_move(f.mouse.0, f.mouse.1);
            }
            self.ask = Some((asked, w));
        }
    }

    fn answered(&mut self, a: Option<ScriptAnswer>) -> Option<Act> {
        let a = a?;
        let (asked, mut w) = self.ask.take()?;
        if let Some(f) = self.form.as_mut() {
            let sounds = w.form_mut().events.drain(..);
            f.events
                .extend(sounds.filter(|e| matches!(e, Event::Sound(_))));
        }
        let ScriptAnswer::Number(n) = a else {
            return None;
        };
        let count = u32::try_from(n).unwrap_or(0);
        Some(match asked {
            Asked::Money => Act::Money(count),
            Asked::Item(item) => Act::Put {
                item,
                goods: None,
                count,
            },
            Asked::Goods(g) => Act::Put {
                item: 0,
                goods: Some(g),
                count,
            },
        })
    }

    /// Клавиша: окну количества — цифры и правка, `Esc` закрывает его, а без него — обмен.
    pub fn key(&mut self, code: &str, text: &str) -> Option<Act> {
        if let Some((_, w)) = self.ask.as_mut() {
            let a = w.key(code, text, false, false);
            return self.answered(a);
        }
        match code {
            "Escape" => Some(Act::Close),
            "ArrowUp" | "PageUp" => {
                self.scroll(false);
                None
            }
            "ArrowDown" | "PageDown" => {
                self.scroll(true);
                None
            }
            _ => None,
        }
    }

    /// Колесо: окну количества — его ползунок, иначе трюм по ряду.
    pub fn wheel(&mut self, lines: f32) {
        if let Some((_, w)) = self.ask.as_mut() {
            w.wheel(lines.signum() as i32);
        } else if lines != 0.0 {
            self.scroll(lines < 0.0);
        }
    }

    fn scroll(&mut self, down: bool) {
        let rows = self.data.hold.len().div_ceil(COLS);
        let last = rows.saturating_sub(ROWS) * COLS;
        let to = if down {
            (self.off + COLS).min(last)
        } else {
            self.off.saturating_sub(COLS)
        };
        self.stale |= to != self.off;
        self.off = to;
    }

    /// Звуки окна.
    pub fn sounds(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        let ask = self.ask.iter_mut().map(|(_, w)| w.form_mut());
        for f in self.form.iter_mut().chain(ask) {
            f.events.retain(|e| match e {
                Event::Sound(k) => {
                    out.push(k.clone());
                    false
                }
                Event::Click(_) => true,
            });
        }
        out
    }
}
