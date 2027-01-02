use super::textscroll::Sb;
use crate::forms::{Form, Kind, NodeId, Rect, build, res::Res};
use crate::gfx::{Gfx, TexId};
use mv_data::cfg::BlockPar;
use mv_media::Rgba;
use std::collections::BTreeMap;

pub(crate) const ROW_W: i32 = 519;
pub(crate) const ROW_H: i32 = 37;
pub const ROW_STEP: i32 = 42;
pub(crate) const LIST_H: i32 = 457;
const GREY: &str = "112,112,112";
/// Подпись кнопки на месте «Отмены» планетарных и аркадных боёв.
pub const MULTIPLAYER: &str = "МУЛЬТИПЛЕЕР";
const BLUE: &str = "0,71,234";

/// Какой экран.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Планетарные бои `ML.LoadRobot`.
    Robot,
    /// Аркадные бои `ML.LoadAB`.
    Arcade,
}

impl Mode {
    fn tabs(self) -> i32 {
        match self {
            Mode::Robot => 3,
            Mode::Arcade => 2,
        }
    }
    /// Полоса прокрутки списка (`RectBarY` от `MainPanel`).
    fn bar(self) -> (i32, i32, i32, i32) {
        match self {
            Mode::Robot => (574, 161, 591, 618),
            Mode::Arcade => (573, 200, 590, 657),
        }
    }
    /// Стиль полос (`StyleBarY` списка и описания в данных).
    fn style(self) -> &'static str {
        match self {
            Mode::Robot => "2V1",
            Mode::Arcade => "2V3",
        }
    }
    /// Картинка карточки: размер.
    fn pic(self) -> (u32, u32) {
        match self {
            Mode::Robot => (145, 145),
            Mode::Arcade => (255, 255),
        }
    }
    /// Цвет названия (стили `LoadRobot.MapsNameColor` / `LoadAB.MapsNameColor` в данных нет — умолчания кода).
    fn name_color(self) -> &'static str {
        match self {
            Mode::Robot => "88,229,255",
            Mode::Arcade => "192,112,112",
        }
    }
}

/// Запись списка.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// Имя блока (`03`, `01`); номер карты — его цифры.
    pub id: String,
    pub name: String,
    pub group: i32,
    pub access: i32,
    pub length: i32,
    /// Стороны противника: `Red` 1, `Green` 2, `Blue` 4.
    pub sides: u8,
    /// Файл карты (планетарные) или ключ арены (аркада).
    pub map: String,
    /// Файл картинки арены.
    pub image: Option<String>,
    /// Сложность арены (значок `Dif<n+1>`).
    pub dif: i32,
    /// Нет поддержки с воздуха.
    pub no_air: bool,
}

/// Записи экрана по порядку блоков `Lang.dat` (`RobotsMap` / `ABMap`).
pub fn entries(lang: &BlockPar, mode: Mode) -> Vec<Entry> {
    let block = match mode {
        Mode::Robot => "RobotsMap",
        Mode::Arcade => "ABMap",
    };
    let Some(b) = lang.block(block) else {
        return vec![];
    };
    b.blocks()
        .map(|(id, e)| {
            let s = |k: &str| e.get(k).map(|v| v.trim().to_string()).unwrap_or_default();
            let n = |k: &str, d: i32| e.get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(d);
            let sides = s("Side")
                .split(',')
                .map(|x| match x.trim() {
                    "Red" => 1,
                    "Green" => 2,
                    "Blue" => 4,
                    _ => 0,
                })
                .fold(0u8, |a, b| a | b);
            Entry {
                id: id.to_string(),
                name: s("Name"),
                // Вкладка: у планетарных пусто → −1, у аркады нет поля → 0.
                group: n("Group", if mode == Mode::Robot { -1 } else { 0 }),
                access: n("Access", 0),
                length: n("Length", 0),
                sides,
                map: s("Map"),
                image: Some(s("Image")).filter(|v| !v.is_empty()),
                dif: n("Dif", 0),
                no_air: e.get("ReinforcementsDisabled").is_some_and(|v| {
                    let v = v.trim();
                    !v.is_empty()
                        && v != "0"
                        && !v.eq_ignore_ascii_case("false")
                        && !v.eq_ignore_ascii_case("no")
                }),
            }
        })
        .collect()
}

/// Свои карты с диска дополняют записи RobotsMap.
fn add_disk_maps(list: &mut Vec<Entry>, game: &std::path::Path) {
    let install = std::fs::read(game.join("INSTALL.TXT"))
        .map(|b| mv_data::install::decode_text(&b))
        .unwrap_or_default();
    let root = install
        .lines()
        .filter_map(|l| l.split_once('='))
        .find_map(|(key, val)| {
            (key.trim().eq_ignore_ascii_case("RobotPath")).then(|| val.trim().trim_matches('"'))
        })
        .unwrap_or("");
    let Ok(files) = std::fs::read_dir(game.join(root).join("Matrix").join("Map")) else {
        return;
    };
    let paths = files
        .flatten()
        .filter(|f| f.file_type().is_ok_and(|ty| ty.is_file()))
        .map(|f| f.path());
    append_map_files(list, paths);
}

fn append_map_files(list: &mut Vec<Entry>, paths: impl Iterator<Item = std::path::PathBuf>) {
    let known: std::collections::BTreeSet<_> = list.iter().map(|e| e.map.to_lowercase()).collect();
    let mut maps = Vec::new();
    for path in paths {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmap"))
        {
            continue;
        }
        let Some(map) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !known.contains(&map.to_lowercase()) {
            maps.push(Entry {
                name: path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                map: map.to_owned(),
                group: 2,
                ..Default::default()
            });
        }
    }
    maps.sort_by_cached_key(|e| e.name.to_lowercase());
    list.extend(maps);
}

/// Номер карты — цифры имени блока.
pub(super) fn number(id: &str) -> Option<usize> {
    let d: String = id.chars().filter(char::is_ascii_digit).collect();
    d.parse().ok()
}

/// Время прохождения `ЧЧ:ММ:СС` по модулю значения.
pub fn time_text(v: i32) -> String {
    let v = v.unsigned_abs();
    format!("{:02}:{:02}:{:02}", v / 3600, v / 60 % 60, v % 60)
}

/// Пары (значение, признак) файла прохождений.
fn pairs(d: &[u8]) -> Vec<(i32, i32)> {
    super::menu_quest::read_ints(d)
        .chunks(2)
        .filter(|p| p.len() == 2)
        .map(|p| (p[0], p[1]))
        .collect()
}

/// Что сделать владельцу.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Close,
    /// «Мультиплеер» на месте «Отмены»: планетарные бои — лаунчер MatrixNet, аркадные — лобби арены.
    Multiplayer,
    /// Запуск боя: карта (файл или ключ арены), сложность (у аркады — 0), имя блока строки (`03`; номер карты для
    /// отметки и ключ текстов).
    Start {
        map: String,
        dif: i32,
        id: String,
    },
}

/// Экран запуска боёв поверх своей формы.
pub struct LoadBattle {
    pub mode: Mode,
    list: Vec<Entry>,
    /// Прохождения планетарных боёв по номеру карты: (значение, признак).
    done: Vec<(i32, i32)>,
    pub tab: i32,
    rows: Vec<usize>,
    groups: Vec<usize>,
    level: i32,
    pub sel: Option<usize>,
    hover: Option<usize>,
    scroll: i32,
    row_nodes: Vec<(NodeId, NodeId)>,
    picture: Option<Rgba>,
    pic_dirty: bool,
    tex: Option<TexId>,
    last_click: Option<(usize, std::time::Instant)>,
    /// Второе нажатие по той же строке — «Старт» на отпускании.
    start_req: Option<usize>,
    caps: BTreeMap<String, (i32, i32, u32, u32)>,
    /// Нажатые части полос списка и описания.
    sb: Sb,
    msg_sb: Sb,
    /// Шрифт описания (высота текста для полосы).
    font: Option<std::sync::Arc<mv_media::aft::Font>>,
    /// Сложность планетарного боя 1…3: помнится до конца запуска программы.
    pub dif: i32,
}

impl LoadBattle {
    pub fn open(
        form: &mut Form,
        res: &mut Res,
        mode: Mode,
        tab: i32,
        dif: i32,
        game: Option<&std::path::Path>,
    ) -> Self {
        let done = match mode {
            Mode::Robot => super::main_menu::profile_dir()
                .and_then(|p| std::fs::read(p.join("robotcomplate.dat")).ok())
                .map(|d| pairs(&d))
                .unwrap_or_default(),
            Mode::Arcade => vec![],
        };
        let mut list = entries(&res.cfg.lang, mode);
        if mode == Mode::Robot
            && let Some(game) = game
        {
            add_disk_maps(&mut list, game);
        }
        let mut s = Self {
            mode,
            list,
            done,
            tab,
            rows: vec![],
            groups: vec![],
            level: 1,
            sel: None,
            hover: None,
            scroll: 0,
            row_nodes: vec![],
            picture: None,
            pic_dirty: false,
            tex: None,
            last_click: None,
            start_req: None,
            sb: Sb::default(),
            msg_sb: Sb::default(),
            font: super::textscroll::font_key(form, &super::textscroll::MESSAGE)
                .and_then(|k| res.font(&k)),
            caps: [
                "Bm.SB.2V1_TopN",
                "Bm.SB.2V1_BottomN",
                "Bm.SB.2V3_TopN",
                "Bm.SB.2V3_BottomN",
            ]
            .iter()
            .filter_map(|k| res.frame(k).map(|r| (k.to_string(), r)))
            .collect(),
            dif: dif.clamp(1, 3),
        };
        s.set_tab(form, res, tab.clamp(0, mode.tabs() - 1));
        // Мультиплеер: кнопка «Отмена» — «Мультиплеер», то же место и вид; выход — крестик, `Esc`, `R`
        // (`F` у аркадных).
        if let Some(id) = form.find("ButCancel") {
            form.nodes[id]
                .p
                .insert("CaptionText".into(), MULTIPLAYER.into());
        }
        s
    }

    fn flag(&self, e: &Entry) -> i32 {
        number(&e.id)
            .and_then(|n| self.done.get(n))
            .map_or(0, |p| p.1)
    }

    fn access(&self, i: usize) -> i32 {
        if self.tab == 2 {
            0
        } else {
            self.list[i].access
        }
    }

    fn available(&self, row: usize) -> bool {
        self.mode == Mode::Arcade || self.access(self.rows[row]) <= self.level
    }

    /// Вкладка: список с начала, выбрана первая запись.
    pub fn set_tab(&mut self, form: &mut Form, res: &Res, k: i32) {
        self.last_click = None;
        self.start_req = None;
        self.tab = k;
        let mut rows: Vec<usize> = (0..self.list.len())
            .filter(|&i| self.list[i].group == k)
            .collect();
        if self.mode == Mode::Robot && k != 2 {
            rows.sort_by_key(|&i| self.list[i].access);
        }
        self.rows = rows;
        // Ступень доступа — как у квестов.
        self.level = 1;
        if self.mode == Mode::Robot {
            let mut a = 0;
            let mut i = 0;
            while i < self.rows.len() {
                let acc = self.access(self.rows[i]);
                let j = i + self.rows[i..]
                    .iter()
                    .take_while(|&&r| self.access(r) == acc)
                    .count();
                a = acc;
                let passed = self.rows[i..j]
                    .iter()
                    .filter(|&&r| self.flag(&self.list[r]) != 0)
                    .count();
                if acc > 0 && passed + 1 < j - i {
                    break;
                }
                i = j;
            }
            self.level = if a == 0 { 1 } else { a };
        }
        self.groups = Vec::with_capacity(self.rows.len());
        let mut g = 0;
        for n in 0..self.rows.len() {
            if n > 0 && self.access(self.rows[n]) != self.access(self.rows[n - 1]) {
                g += 1;
            }
            self.groups.push(g);
        }
        self.scroll = 0;
        self.hover = None;
        for i in 0..3 {
            if let Some(id) = form.find(&format!("ButGroup{i}")) {
                form.nodes[id].btn.down = i == k;
            }
        }
        self.build_rows(form, res);
        let first = (!self.rows.is_empty() && self.available(0)).then_some(0);
        self.select(form, res, first);
    }

    fn build_rows(&mut self, form: &mut Form, res: &Res) {
        form.clear_added("PanelSlot");
        self.row_nodes.clear();
        let Some(slot) = form.find("PanelSlot") else {
            return;
        };
        for (n, &r) in self.rows.clone().iter().enumerate() {
            let e = self.list[r].clone();
            let avail = self.available(n);
            let color = if avail { self.mode.name_color() } else { GREY };
            let row = form.add_child(
                slot,
                Kind::Panel,
                Rect::new(0, ROW_STEP * n as i32, ROW_W, ROW_H),
                1.0,
            );
            let bg = form.add_child(row, Kind::Image, Rect::new(0, 0, ROW_W, ROW_H), 10.0);
            set(form, bg, &[("KindX", "Left"), ("KindY", "Top")]);
            let name_w = match self.mode {
                Mode::Robot => {
                    // Значки сторон — справа налево от x = 313: синие (Келлер), зелёные (Террон), красные (Блазер).
                    let mut right = 313;
                    for (bit, key, w) in [
                        (4, "2IconKeller", 32),
                        (2, "2IconTerron", 30),
                        (1, "2IconBlazer", 27),
                    ] {
                        if e.sides & bit == 0 {
                            continue;
                        }
                        let k =
                            format!("GI,Bm.FormLoadRobot.{key}{}", if avail { "" } else { "D" });
                        let id = form.add_child(
                            row,
                            Kind::Image,
                            Rect::new(right - w, (ROW_H - 24) / 2, w, 24),
                            9.0,
                        );
                        set(
                            form,
                            id,
                            &[("Image", &k), ("KindX", "Left"), ("KindY", "Top")],
                        );
                        right -= w + 1;
                    }
                    right - 14
                }
                Mode::Arcade => ROW_W - 38,
            };
            label(
                form,
                row,
                &e.name,
                Rect::new(14, 0, name_w, ROW_H),
                "Font.2Normal",
                color,
                "Left",
            );
            match self.mode {
                Mode::Robot => {
                    let (v, flag) = number(&e.id)
                        .and_then(|i| self.done.get(i).copied())
                        .unwrap_or((0, 0));
                    let text = if flag != 0 {
                        build::lang(&res.cfg, "FormLoadRobot.Time")
                            .unwrap_or_default()
                            .replace("<Val>", &time_text(v))
                    } else if e.id.is_empty() {
                        String::new()
                    } else {
                        build::lang(&res.cfg, &format!("FormLoadRobot.Length{}", e.length))
                            .unwrap_or_default()
                    };
                    label(
                        form,
                        row,
                        &text,
                        Rect::new(323, 0, 140, ROW_H),
                        "Font.2Normal",
                        color,
                        "Right",
                    );
                    if flag != 0 {
                        let k = if flag >= 2 {
                            "GI,Bm.FormRewards.2_13"
                        } else {
                            "GI,Bm.FormRewards.2_06"
                        };
                        let id = form.add_child(
                            row,
                            Kind::Image,
                            Rect::new(ROW_W - 10 - 43, (ROW_H - 43) / 2, 43, 43),
                            9.0,
                        );
                        set(
                            form,
                            id,
                            &[("Image", k), ("KindX", "Left"), ("KindY", "Top")],
                        );
                    }
                }
                Mode::Arcade => {
                    let k = format!("GI,Bm.FormLoadAB.Dif{}", e.dif + 1);
                    let id = form.add_child(
                        row,
                        Kind::Image,
                        Rect::new(ROW_W - 10 - 35, (ROW_H - 34) / 2, 35, 34),
                        9.0,
                    );
                    set(
                        form,
                        id,
                        &[("Image", &k), ("KindX", "Left"), ("KindY", "Top")],
                    );
                }
            }
            self.row_nodes.push((row, bg));
        }
        self.restyle(form);
    }

    fn restyle(&self, form: &mut Form) {
        for (n, &(row, bg)) in self.row_nodes.iter().enumerate() {
            let state = if !self.available(n) {
                "Disabled"
            } else if self.sel == Some(n) {
                "Active"
            } else if self.hover == Some(n) {
                "OnMouse"
            } else if self.mode == Mode::Robot && self.groups[n] % 2 == 1 {
                "Normal2"
            } else {
                "Normal"
            };
            let key = match self.mode {
                Mode::Robot => format!("GI,Bm.FormLoadRobot.2Slot{state}"),
                Mode::Arcade => format!("GI,Bm.FormLoadAB.Slot{state}"),
            };
            form.nodes[bg].p.insert("Image".into(), key);
            form.nodes[row].pos = (0, ROW_STEP * n as i32 - self.scroll);
        }
        if let Some(panel) = form.find("MainPanel") {
            let content = ROW_STEP * self.rows.len() as i32 - (ROW_STEP - ROW_H);
            let caps = &self.caps;
            super::textscroll::bar_styled(
                form,
                panel,
                self.mode.bar(),
                (LIST_H, content, self.scroll),
                &|k| caps.get(k).copied(),
                "Battle",
                self.mode.style(),
            );
        }
        form.relayout();
    }

    /// Выбор строки: «Старт», картинка, описание, доступность сложности 2.
    fn select(&mut self, form: &mut Form, res: &Res, row: Option<usize>) {
        self.sel = row.filter(|&n| n < self.rows.len() && self.available(n));
        form.set_disabled("ButStart", self.sel.is_none());
        let e = self.sel.map(|n| self.list[self.rows[n]].clone());
        self.picture = e.as_ref().and_then(|e| self.load_picture(res, e));
        self.pic_dirty = true;
        if self.mode == Mode::Arcade {
            form.set_active("ImageMapBG", self.picture.is_none());
        }
        let text = e
            .as_ref()
            .map(|e| self.describe(res, e))
            .unwrap_or_default();
        form.set_text("MessageText", &text);
        if let Some(font) = self.font.clone() {
            let caps = &self.caps;
            super::textscroll::reset_in(form, &super::textscroll::MESSAGE, &font, &|k| {
                caps.get(k).copied()
            });
        }
        if self.mode == Mode::Robot {
            let no_air = e.as_ref().is_some_and(|e| e.no_air);
            form.set_disabled("Dif2", no_air);
            if no_air && self.dif == 2 {
                self.dif = 1;
            }
            self.show_dif(form);
        }
        if let Some(n) = self.sel {
            let top = ROW_STEP * n as i32;
            if top < self.scroll {
                self.scroll = top;
            } else if top + ROW_H > self.scroll + LIST_H {
                self.scroll = top + ROW_H - LIST_H;
            }
        }
        self.restyle(form);
    }

    fn show_dif(&self, form: &mut Form) {
        for k in 1..=3 {
            if let Some(id) = form.find(&format!("Dif{k}")) {
                form.nodes[id].btn.down = k == self.dif;
            }
        }
    }

    /// Картинка карточки: превью карты `Matrix\Map\<имя>.jpg` или картинка арены `Data\ABMap\<Image>`.
    fn load_picture(&self, res: &Res, e: &Entry) -> Option<Rgba> {
        let path = match self.mode {
            Mode::Robot => {
                let stem = e.map.rsplit_once('.').map_or(e.map.as_str(), |(s, _)| s);
                if stem.contains(['\\', '/']) {
                    format!("{stem}.jpg")
                } else {
                    format!("Matrix\\Map\\{stem}.jpg")
                }
            }
            Mode::Arcade => {
                let img = e.image.as_ref()?;
                if img.contains(['\\', '/']) {
                    img.clone()
                } else {
                    format!("Data\\ABMap\\{img}")
                }
            }
        };
        let bytes = res.read_path(&path)?;
        let im = mv_media::decode(&path, &bytes).ok()?;
        let (w, h) = self.mode.pic();
        if im.px.len() != im.w as usize * im.h as usize * 4 {
            return None;
        }
        let mut out = super::load_quest::scaled(&im, w, h);
        for a in out.px.iter_mut().skip(3).step_by(4) {
            *a = 255;
        }
        Some(out)
    }

    /// Описание: у планетарных — `GovTextStart` с подстановками синим и приписка автора; у аркады — `Desc`.
    fn describe(&self, res: &Res, e: &Entry) -> String {
        let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
        let text = match self.mode {
            Mode::Arcade => lang(&format!("ABMap.{}.Desc", e.id)),
            Mode::Robot => {
                let blue = |v: &str| format!("<color={BLUE}>{v}</color>");
                let mut s = lang(&format!("RobotsMap.{}.GovTextStart", e.id));
                for (tag, key) in [
                    ("<Star>", "FormLoadRobot.PStar"),
                    ("<Planet>", "FormLoadRobot.PPlanet"),
                    ("<Player>", "FormLoadRobot.PPlayer"),
                ] {
                    s = s.replace(tag, &blue(&lang(key)));
                }
                s = s.replace("<Money>", &blue("1000"));
                let author = lang(&format!("RobotsMap.{}.FromAuthor", e.id));
                if !author.trim().is_empty() {
                    s = format!("{s}\n \n{author}");
                }
                s
            }
        };
        text.replace("<br>", "\n")
            .replace("\r\n", "\n")
            .replace("<clr>", &format!("<color={BLUE}>"))
            .replace("<clrEnd>", "</color>")
    }

    pub fn scroll_by(&mut self, form: &mut Form, dy: i32) {
        let max = (ROW_STEP * self.rows.len() as i32 - (ROW_STEP - ROW_H) - LIST_H).max(0);
        self.scroll = (self.scroll + dy).clamp(0, max);
        self.restyle(form);
    }

    /// Нажатие мыши: полосы прокрутки; `true` — полоса взяла мышь.
    pub fn mouse_down(&mut self, form: &mut Form) -> bool {
        if let Some(dy) = self
            .sb
            .down(form, "Battle", self.scroll, (ROW_STEP, LIST_H))
        {
            self.scroll_by(form, dy);
            super::textscroll::look(form, "Battle", &self.sb);
            return true;
        }
        let caps = &self.caps;
        super::textscroll::down_in(form, &super::textscroll::MESSAGE, &mut self.msg_sb, &|k| {
            caps.get(k).copied()
        })
    }

    /// Отпускание: `true` — была нажата полоса.
    pub fn sb_up(&mut self) -> bool {
        self.sb.up() | self.msg_sb.up()
    }

    /// Кадр: повтор нажатия, таскание бегунка, картинки полос по состоянию.
    pub fn sb_tick(&mut self, form: &mut Form, now: u64) {
        let content = (ROW_STEP * self.rows.len() as i32 - (ROW_STEP - ROW_H)).max(LIST_H);
        if let Some(t) = self.sb.tick(
            form,
            "Battle",
            now,
            (LIST_H, content, self.scroll),
            (ROW_STEP, LIST_H),
        ) {
            self.scroll = t;
            self.restyle(form);
        }
        super::textscroll::look(form, "Battle", &self.sb);
        let caps = &self.caps;
        super::textscroll::tick_in(
            form,
            &super::textscroll::MESSAGE,
            &mut self.msg_sb,
            now,
            &|k| caps.get(k).copied(),
        );
    }

    /// Колесо: над описанием — описание, иначе список.
    pub fn wheel(&mut self, form: &mut Form, lines: i32) {
        let caps = &self.caps;
        if !super::textscroll::wheel_in(form, &super::textscroll::MESSAGE, lines, &|k| {
            caps.get(k).copied()
        }) {
            self.scroll_by(form, -lines * ROW_STEP);
        }
    }

    fn row_at(&self, form: &Form, x: i32, y: i32) -> Option<usize> {
        let slot = &form.nodes[form.find("PanelSlot")?];
        if !slot.clip.has(x, y) {
            return None;
        }
        let ly = y - slot.rect.y + self.scroll;
        let n = (ly / ROW_STEP) as usize;
        (ly % ROW_STEP < ROW_H && n < self.rows.len()).then_some(n)
    }

    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        let h = self.row_at(form, x, y);
        if h != self.hover {
            self.hover = h;
            self.restyle(form);
        }
    }

    pub fn row_down(&mut self, form: &mut Form, res: &Res) {
        let (x, y) = form.mouse;
        let Some(n) = self.row_at(form, x, y) else {
            return;
        };
        let now = std::time::Instant::now();
        let entry = self.rows[n];
        self.start_req = self
            .last_click
            .is_some_and(|(r, t)| r == entry && now.duration_since(t).as_millis() < 500)
            .then_some(entry);
        self.last_click = Some((entry, now));
        self.select(form, res, Some(n));
    }

    /// Нажатие залипающей кнопки (вкладка, сложность): выбор сразу; своя вкладка не отжимается.
    pub fn fix_down(&mut self, form: &mut Form, res: &Res) {
        self.mouse_up(form, res, &[]);
        let own = format!("ButGroup{}", self.tab);
        if let Some(id) = form.find(&own) {
            form.nodes[id].btn.down = true;
        }
    }

    /// Отпускание мыши: залипшие вкладки и сложность, кнопки; двойное нажатие по строке — «Старт».
    pub fn mouse_up(&mut self, form: &mut Form, res: &Res, clicks: &[String]) -> Option<Out> {
        let tab = (0..self.mode.tabs()).find(|&k| {
            k != self.tab
                && form
                    .find(&format!("ButGroup{k}"))
                    .is_some_and(|id| form.nodes[id].btn.down)
        });
        if let Some(k) = tab {
            self.set_tab(form, res, k);
            return None;
        }
        if self.mode == Mode::Robot {
            let dif = (1..=3).find(|&k| {
                k != self.dif
                    && form
                        .find(&format!("Dif{k}"))
                        .is_some_and(|id| form.nodes[id].btn.down && !form.nodes[id].btn.disable)
            });
            if let Some(k) = dif {
                self.dif = k;
            }
            self.show_dif(form);
        }
        for c in clicks {
            match c.as_str() {
                "ButCancel" => return Some(Out::Multiplayer),
                "ButClose" => return Some(Out::Close),
                "ButStart" => return self.start(),
                n if n.starts_with("ButGroup") => {
                    // Повторный щелчок по своей вкладке: залипающая кнопка не отжимается.
                    if let Some(id) = form.find(n) {
                        form.nodes[id].btn.down = true;
                    }
                }
                _ => {}
            }
        }
        if self
            .start_req
            .take()
            .is_some_and(|i| self.sel.is_some_and(|n| self.rows[n] == i))
            && clicks.is_empty()
        {
            return self.start();
        }
        None
    }

    fn start(&self) -> Option<Out> {
        let e = &self.list[self.rows[self.sel?]];
        Some(Out::Start {
            map: e.map.clone(),
            dif: if self.mode == Mode::Robot {
                self.dif
            } else {
                0
            },
            id: e.id.clone(),
        })
    }

    /// Клавиши.
    pub fn key(&mut self, form: &mut Form, res: &Res, code: &str, text: &str) -> Option<Out> {
        let exit = match self.mode {
            Mode::Robot => "KeyR",
            Mode::Arcade => "KeyF",
        };
        let last_avail = (0..self.rows.len()).rev().find(|&n| self.available(n));
        // Без ввода цифры физическая клавиша цифрового блока означает стрелку.
        let key = match (code, text) {
            ("Numpad2", "") => "ArrowDown",
            ("Numpad8", "") => "ArrowUp",
            _ => code,
        };
        match key {
            "Escape" => return Some(Out::Close),
            c if c == exit => return Some(Out::Close),
            "Enter" | "NumpadEnter" => return self.start(),
            "ArrowUp" => {
                let n = self.sel.map_or(0, |s| s.saturating_sub(1));
                self.select(form, res, Some(n));
            }
            "ArrowDown" => {
                let n = match self.sel {
                    Some(s) if s + 1 < self.rows.len() && self.available(s + 1) => s + 1,
                    Some(s) => s,
                    None => 0,
                };
                self.select(form, res, Some(n));
            }
            "Home" => self.select(form, res, Some(0)),
            "End" => self.select(form, res, last_avail),
            "PageUp" => self.scroll_by(form, -LIST_H),
            "PageDown" => self.scroll_by(form, LIST_H),
            "Tab" => self.set_tab(form, res, (self.tab + 1) % self.mode.tabs()),
            _ => {}
        }
        None
    }

    /// Картинка карточки — видеокарте.
    pub fn upload(&mut self, form: &mut Form, gfx: &mut Gfx) {
        if !std::mem::take(&mut self.pic_dirty) {
            return;
        }
        let Some(id) = form.find("ImageMap") else {
            return;
        };
        form.nodes[id].kind = Kind::GraphBuf;
        match &self.picture {
            Some(p) => {
                let t = match self.tex {
                    Some(t) => gfx.update(t, p),
                    None => gfx.upload(p),
                };
                self.tex = Some(t);
                form.nodes[id].buf = Some((t, (p.w, p.h)));
            }
            None => form.nodes[id].buf = None,
        }
    }

    /// Выбранная запись (журнал шагов).
    pub fn selected(&self) -> Option<&str> {
        self.sel.map(|n| self.list[self.rows[n]].id.as_str())
    }

    /// Ключ карты выбранной записи (лобби боя арены).
    pub fn selected_map(&self) -> Option<&str> {
        self.sel.map(|n| self.list[self.rows[n]].map.as_str())
    }

    /// В лобби панель списка скрывается отдельно от полосы: у полосы родитель MainPanel.
    pub fn show_list(&mut self, form: &mut Form, visible: bool) {
        form.set_active("PanelSlot", visible);
        if visible {
            self.restyle(form);
        } else {
            self.sb_up();
            for n in &mut form.nodes {
                if n.name.starts_with("MvSbBattle") {
                    n.active = false;
                }
            }
        }
    }

    /// Выбрать запись с ключом карты `map` в открытой вкладке (лобби боя арены); нет такой — выбор прежний.
    pub fn select_map(&mut self, form: &mut Form, res: &Res, map: &str) {
        if let Some(n) = (0..self.rows.len()).find(|&n| self.list[self.rows[n]].map == map)
            && self.sel != Some(n)
        {
            self.select(form, res, Some(n));
        }
    }
}

fn set(form: &mut Form, id: NodeId, params: &[(&str, &str)]) {
    for (k, v) in params {
        form.nodes[id].p.insert((*k).into(), (*v).into());
    }
}

pub(crate) fn label(
    form: &mut Form,
    parent: NodeId,
    text: &str,
    r: Rect,
    font: &str,
    color: &str,
    align: &str,
) -> NodeId {
    let id = form.add_child(parent, Kind::Label, r, 7.0);
    form.nodes[id].text = vec![text.to_string()];
    set(
        form,
        id,
        &[
            ("Font", font),
            ("TextColor", color),
            ("AlignX", align),
            ("AlignY", "CenterEx"),
            ("WordWrap", "False"),
        ],
    );
    id
}
