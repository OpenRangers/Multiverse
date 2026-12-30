//! Комната текстового квеста — мультиплеер текстовых квестов из главного меню на форме
//! `ML.LoadQuest`: вход — «МУЛЬТИПЛЕЕР» на месте «Отмена» экрана квестов, выход — крестик, `Esc` — шаг назад.
//!
//! - Подключение: строка «Адрес» (щелчок — правка, `Enter` — войти); имя и портрет — из виджета игрока главного меню. «СОЗДАТЬ» — свой
//!   сервер на порту 27215 (остальные входят по адресу этого компьютера), «ВОЙТИ» — по адресу создателя. С сервером
//!   мультиплеера в настройках вместо адреса — строка «Квест» со списком комнат квестов сервера (щелчок —
//!   следующая): «СОЗДАТЬ» — комната на сервере, «ВОЙТИ» — в выбранную.
//! - Комната: игроки по порядку входа (значок создателя — синий, прочих — зелёный), строка «Квест: …», адрес для входа и
//!   что сейчас происходит; справа — карточка выбранного квеста. Создатель щелчком по строке квеста открывает список
//!   квестов (тот же экран, вкладки и строки): выбор строки — квест комнаты, «НАЗАД» или `Esc` — к игрокам.
//! - «СТАРТ» — у создателя (можно одному: остальные войдут по ходу); «ВЫЙТИ» — из комнаты (у создателя гаснет и его
//!   сервер). Квест идёт — экран квеста у владельца меню ([`Out::Screen`]); вошедший посреди квеста получает его сразу.
//!
//! Строки и значки — из формы и её картинок (`Bm.FormLoadQuest.2Slot*`, `Dif*` экрана арен), без нового арта. Адрес —
//! общий с лобби арены (`mv_arena.txt` профиля, `MV_ARENA_ADDR`), имя — профиль игрока или `MV_ARENA_NAME`.

use super::load_battle::label;
use super::load_quest::{LoadQuest, ROW_H, ROW_STEP, ROW_W};
use super::lobby_chat::{GREEN, LobbyChat};
use crate::forms::{Event, Form, Kind, NodeId, Rect, res::Res};
use crate::gfx::Gfx;
use crate::tq_link::{PORT, TqEv, TqLink};
use mv_proto::{ClientMsg, QuestScreen, TqRoom};
use std::path::PathBuf;

/// Что сделать владельцу меню.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// Назад, к экрану квестов.
    Back,
    ConfirmLeave(String),
    Notice(String),
    /// Экран квеста: показать или обновить; `closed` — итог (победа — отметка «пройден»).
    Screen(Box<QuestScreen>),
    /// Комната кончилась (ушёл создатель, связь потеряна): экран квеста закрыть, назад к экрану квестов с текстом.
    Closed(String),
}

/// Строка списка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Refresh,
    Addr,
    Player(usize),
    More(usize),
    Quest,
    Address,
    Status,
}

/// Строк на виду; ниже — чат. Игроки, которым строк не хватило, — «и ещё N».
const ROWS: usize = 7;
const COLOR: &str = "165,183,143";
const GREY: &str = "112,112,112";

pub struct TqLobby {
    pub verdict: Option<(i32, u64)>,
    deferred: Option<Box<QuestScreen>>,
    /// До «К ИГРЕ» не открываем экраны этого прохождения, высланные до получения TqWatch.
    watching: Option<u32>,
    pub voters: super::badge::RowFaces,
    card: Option<String>,
    lq: LoadQuest,
    link: Option<TqLink>,
    /// Создатель смотрит список квестов.
    list: bool,
    name: String,
    addr: String,
    focus: Option<Row>,
    rows: Vec<Row>,
    panel: Option<NodeId>,
    nodes: Vec<(NodeId, NodeId)>,
    hover: Option<usize>,
    out: Vec<Out>,
    game: Option<(PathBuf, String)>,
    /// Последний экран квеста (идёт ли квест у меня на экране).
    pub screen: Option<Box<QuestScreen>>,
    /// Портреты в строках.
    faces: super::badge::RowFaces,
    /// Комнаты квестов хаба; `None` — свой сервер и адрес.
    hub: Option<super::hub_pick::HubPick>,
    pub chat: LobbyChat,
    /// Чат комнаты строками окна экрана квеста (как чат партии в игре); новые — [`TqLobby::take_lines`].
    lines: Vec<super::chat::Line>,
}

fn changed_quest<'a>(old: Option<&str>, new: Option<&'a str>) -> Option<&'a str> {
    new.filter(|&q| Some(q) != old)
}

fn delayed_screen(watching: Option<u32>, screen: &QuestScreen) -> bool {
    !screen.closed && watching == Some(screen.run)
}

fn caption(form: &mut Form, name: &str, text: &str) {
    if let Some(id) = form.find(name) {
        form.nodes[id].p.insert("CaptionText".into(), text.into());
    }
}

fn set(form: &mut Form, id: NodeId, params: &[(&str, &str)]) {
    for (k, v) in params {
        form.nodes[id].p.insert((*k).into(), (*v).into());
    }
}

/// Щелчки формы с прошлого раза.
fn clicks(f: &mut Form) -> Vec<String> {
    let mut out = Vec::new();
    f.events.retain(|e| match e {
        Event::Click(n) => {
            out.push(n.clone());
            false
        }
        Event::Sound(_) => true,
    });
    out
}

impl TqLobby {
    /// Комната на форме `LoadQuest` (собранной заново владельцем меню); `tab` — вкладка списка квестов.
    pub fn open(form: &mut Form, res: &mut Res, tab: i32, game: Option<(PathBuf, String)>) -> Self {
        let lq = LoadQuest::open(form, res, tab);
        // Своя панель строк на месте списка квестов.
        let panel = form.find("PanelSlot").and_then(|slot| {
            let n = &form.nodes[slot];
            let parent = n.parent?;
            let r = Rect::new(n.pos.0, n.pos.1, n.size.0, n.size.1);
            let depth = n.depth;
            let id = form.add_child(parent, Kind::Panel, r, depth);
            form.nodes[id].name = "MvTqSlot".into();
            Some(id)
        });
        let (name, addr) = super::arena_lobby::saved();
        let chat = LobbyChat::new(form, res, panel, ROWS as i32, &name, GREEN);
        let mut s = Self {
            chat,
            lines: Vec::new(),
            lq,
            link: None,
            verdict: None,
            deferred: None,
            watching: None,
            voters: Default::default(),
            card: None,
            list: false,
            name,
            addr,
            focus: None,
            rows: Vec::new(),
            panel,
            nodes: Vec::new(),
            hover: None,
            out: Vec::new(),
            game,
            screen: None,
            hub: crate::screens::settings::server()
                .map(|a| super::hub_pick::HubPick::start(a, mv_proto::HubKind::Tq)),
            faces: super::badge::RowFaces::default(),
        };
        s.refresh(form, res);
        s
    }

    pub fn room(&self) -> Option<&TqRoom> {
        self.link.as_ref().and_then(|l| l.room.as_ref())
    }

    /// Создатель — я.
    pub fn host(&self) -> bool {
        self.link.as_ref().is_some_and(TqLink::is_host)
    }

    /// Имя игрока комнаты (подписи голосов).
    pub fn name_of(&self, id: mv_proto::PlayerId) -> String {
        self.link
            .as_ref()
            .map(|l| l.name_of(id))
            .unwrap_or_default()
    }

    /// Голос за ответ экрана квеста.
    pub fn vote(&self, id: i32) {
        if self.verdict.is_some() {
            return;
        }
        if let (Some(l), Some(q)) = (&self.link, &self.screen) {
            l.vote(id, q.run, q.page);
        }
    }

    /// Строка чата комнаты.
    pub fn say(&self, text: String) {
        if let Some(l) = &self.link {
            l.send(ClientMsg::Chat {
                text,
                items: vec![],
            });
        }
    }

    /// Новые строки чата комнаты — окну экрана квеста.
    pub fn take_lines(&mut self) -> Vec<super::chat::Line> {
        std::mem::take(&mut self.lines)
    }

    /// `R` у создателя: тот же квест заново.
    pub fn restart(&self) {
        if self.host()
            && let Some(l) = &self.link
        {
            l.send(ClientMsg::TqGo);
        }
    }

    /// Строки, кнопки и карточка — по состоянию.
    fn refresh(&mut self, form: &mut Form, res: &Res) {
        let room = self.room().cloned();
        let host = self.host();
        if room.is_none() || !host {
            self.list = false;
        }
        let list = self.list;
        if list {
            self.card = None;
        }
        self.lq.show_list(form, list);
        let people = |r: &TqRoom| r.players.iter().map(|p| p.name.clone()).collect();
        self.chat.room(room.as_ref().map(people));
        self.chat.me(room.as_ref().map(|r| r.you));
        self.chat.hide(form, list);
        if let Some(p) = self.panel {
            form.nodes[p].active = !list;
        }
        // Карточка: у создателя в списке — выбранная строка; иначе — квест комнаты.
        if !list {
            let quest = room.as_ref().and_then(|r| r.quest.clone());
            if self.card != quest || quest.is_none() {
                self.lq.show_card(form, res, quest.as_deref());
                self.card = quest;
            }
            if room.is_none() {
                let connecting = self.link.is_some();
                let text = if connecting {
                    format!(
                        "Подключение к {}...",
                        self.link.as_ref().map_or("", |l| &l.addr)
                    )
                } else if let Some(h) = &self.hub {
                    h.details()
                } else {
                    format!(
                        "СОЗДАТЬ - свой квест на этом компьютере (порт {PORT}): другие игроки входят по его адресу, \
                         в любой момент, пока квест идёт.\n\nВОЙТИ - по адресу создателя (адрес:порт).\n\nЩелчок по \
                         строке адреса - правка. Имя и портрет - в виджете игрока главного меню."
                    )
                };
                form.set_text("MessageText", &crate::forms::gaps(&text));
            }
        }
        self.rows = match &room {
            None if self.hub.is_some() => vec![Row::Addr, Row::Refresh],
            None => vec![Row::Addr],
            Some(r) => {
                // Адрес нужен только комнате своего сервера: в комнату хаба входят по списку.
                let mut tail = vec![Row::Quest, Row::Status];
                if self.hub.is_none() {
                    tail.insert(1, Row::Address);
                }
                let (n, room) = (r.players.len(), ROWS - tail.len());
                let shown = if n > room { room - 1 } else { n };
                let mut v: Vec<Row> = (0..shown).map(Row::Player).collect();
                if n > shown {
                    v.push(Row::More(n - shown));
                }
                v.extend(tail);
                v
            }
        };
        self.build_rows(form, room.as_ref());
        let connecting = self.link.is_some() && room.is_none();
        let (start, cancel) = match (&room, list) {
            (None, _) => ("СОЗДАТЬ", "ВОЙТИ"),
            (Some(_), true) => ("ВЫБРАТЬ", "НАЗАД"),
            (Some(r), false) if r.run.is_some() => ("К ИГРЕ", "ВЫЙТИ"),
            (Some(r), false) if !host => (
                if r.players.iter().any(|p| p.id == r.you && p.ready) {
                    "НЕ ГОТОВ"
                } else {
                    "ГОТОВ"
                },
                "ВЫЙТИ",
            ),
            (Some(_), false) => ("СТАРТ", "ВЫЙТИ"),
        };
        caption(form, "ButStart", start);
        caption(form, "ButCancel", cancel);
        let can_start = match &room {
            None => !connecting,
            Some(_) if list => host && self.lq.selected().is_some(),
            Some(r) => {
                r.run.is_some()
                    || (r.quest.is_some() && (!host || r.players.iter().all(|p| p.host || p.ready)))
            }
        };
        form.set_disabled("ButStart", !can_start);
        form.set_disabled(
            "ButCancel",
            connecting || (self.link.is_none() && self.hub.as_ref().is_some_and(|h| h.busy())),
        );
        form.relayout();
    }

    fn status(&self, r: &TqRoom) -> String {
        let host = self.host();
        if r.run.is_some() {
            "Квест идёт - войти можно в любой момент.".into()
        } else if r.quest.is_none() && host {
            "Выберите квест: щелчок по строке квеста.".into()
        } else if r.quest.is_none() {
            "Создатель выбирает квест.".into()
        } else if host {
            if r.players.iter().all(|p| p.host || p.ready) {
                "Все готовы. Нажмите «Старт».".into()
            } else {
                "Ждём готовности игроков.".into()
            }
        } else {
            "Подтвердите готовность к выбранному квесту.".into()
        }
    }

    fn build_rows(&mut self, form: &mut Form, room: Option<&TqRoom>) {
        let Some(panel) = self.panel else {
            return;
        };
        form.clear_added_of(panel);
        self.nodes.clear();
        self.faces.clear();
        for (n, &row) in self.rows.clone().iter().enumerate() {
            let caret = |r: Row| if self.focus == Some(r) { "_" } else { "" };
            let face = match (row, room) {
                (Row::Player(k), Some(r)) => r.players.get(k).map(|p| p.face.clone()),
                _ => None,
            };
            let (text, right, icon, color): (String, String, Option<i32>, &str) = match (row, room)
            {
                (Row::Refresh, _) => ("Обновить список комнат".into(), String::new(), None, COLOR),
                (Row::Addr, _) if self.hub.is_some() => (
                    self.hub
                        .as_ref()
                        .map(|h| {
                            let line = h.line();
                            let Some(room) = h.sel().and_then(|i| h.rooms.get(i)) else {
                                return line;
                            };
                            let key = room.title.split(" · ").next().unwrap_or("");
                            if key.is_empty() {
                                line
                            } else {
                                line.replacen(key, &self.lq.name_of(key), 1)
                            }
                        })
                        .unwrap_or_default(),
                    String::new(),
                    None,
                    COLOR,
                ),
                (Row::Addr, _) => (
                    format!("Адрес: {}{}", self.addr, caret(Row::Addr)),
                    String::new(),
                    None,
                    COLOR,
                ),
                (Row::Player(k), Some(r)) => {
                    let p = &r.players[k];
                    let me = if p.id == r.you { " (вы)" } else { "" };
                    let state = if p.watching {
                        "в лобби"
                    } else if p.host {
                        "ведущий"
                    } else if r.run.is_some() {
                        "в игре"
                    } else if p.ready {
                        "готов"
                    } else {
                        "не готов"
                    };
                    (
                        format!("{}{me}", p.name),
                        state.to_string(),
                        Some(if p.host {
                            1
                        } else if p.ready || r.run.is_some() {
                            2
                        } else {
                            4
                        }),
                        COLOR,
                    )
                }
                (Row::More(m), Some(r)) => {
                    let rest = r.players.iter().skip(r.players.len() - m);
                    let names: Vec<&str> = rest.map(|p| p.name.as_str()).collect();
                    let mut t = format!("и ещё {m}: {}", names.join(", "));
                    if t.chars().count() > 60 {
                        t = t.chars().take(57).chain("...".chars()).collect();
                    }
                    (t, String::new(), None, GREY)
                }
                (Row::Quest, Some(r)) => (
                    match &r.quest {
                        Some(q) => format!("Квест: {}", self.lq.name_of(q)),
                        None => "Квест: не выбран".into(),
                    },
                    String::new(),
                    None,
                    COLOR,
                ),
                (Row::Address, _) => (
                    format!(
                        "Адрес для входа: {}",
                        self.link.as_ref().map_or("", |l| l.addr.as_str())
                    ),
                    String::new(),
                    None,
                    GREY,
                ),
                (Row::Status, Some(r)) => (self.status(r), String::new(), None, GREY),
                _ => (String::new(), String::new(), None, GREY),
            };
            let text = super::multiplayer::glyphs(&text);
            let r = form.add_child(
                panel,
                Kind::Panel,
                Rect::new(0, ROW_STEP * n as i32, ROW_W, ROW_H),
                1.0,
            );
            let bg = form.add_child(r, Kind::Image, Rect::new(0, 0, ROW_W, ROW_H), 10.0);
            set(form, bg, &[("KindX", "Left"), ("KindY", "Top")]);
            let tx = match &face {
                Some(code) if crate::profile::parse_face(code).is_some() => {
                    self.faces.add(form, r, ROW_H, code);
                    super::badge::ROW_FACE_TEXT_X
                }
                _ => 14,
            };
            label(
                form,
                r,
                &text,
                Rect::new(tx, 0, 434 - tx, ROW_H),
                "Font.2Normal",
                color,
                "Left",
            );
            if !right.is_empty() {
                label(
                    form,
                    r,
                    &right,
                    Rect::new(323, 0, 140, ROW_H),
                    "Font.2Normal",
                    color,
                    "Right",
                );
            }
            if let Some(d) = icon {
                let id = form.add_child(
                    r,
                    Kind::Image,
                    Rect::new(ROW_W - 10 - 35, (ROW_H - 34) / 2, 35, 34),
                    9.0,
                );
                let k = format!("GI,Bm.FormLoadAB.Dif{}", d.clamp(1, 4));
                set(
                    form,
                    id,
                    &[("Image", &k), ("KindX", "Left"), ("KindY", "Top")],
                );
            }
            self.nodes.push((r, bg));
        }
        self.restyle(form);
    }

    /// Строку можно нажать.
    fn clickable(&self, row: Row) -> bool {
        match row {
            Row::Addr | Row::Refresh => self.link.is_none(),
            Row::Quest => self.host() && self.room().is_some_and(|r| r.run.is_none()),
            _ => false,
        }
    }

    fn restyle(&self, form: &mut Form) {
        for (n, &(_, bg)) in self.nodes.iter().enumerate() {
            let row = self.rows[n];
            let key = super::load_quest::slot_key(
                !matches!(row, Row::More(_) | Row::Address | Row::Status),
                self.focus == Some(row),
                self.hover == Some(n) && self.clickable(row),
                0,
            );
            form.nodes[bg].p.insert("Image".into(), format!("GI,{key}"));
        }
        form.relayout();
    }

    fn row_at(&self, form: &Form, x: i32, y: i32) -> Option<usize> {
        let p = &form.nodes[self.panel?];
        if !p.active || !p.clip.has(x, y) {
            return None;
        }
        let ly = y - p.rect.y;
        let n = (ly / ROW_STEP) as usize;
        (ly >= 0 && ly % ROW_STEP < ROW_H && n < self.rows.len()).then_some(n)
    }

    /// Кадр: события связи; ответы владельцу меню — по порядку.
    pub fn tick(&mut self, form: &mut Form, res: &mut Res, now: u64) -> Vec<Out> {
        self.lq.sb_tick(form, now);
        self.chat.tick(form);
        for text in self.chat.out() {
            self.say(text);
        }
        if let Some(r) = self.hub.as_mut().and_then(|h| h.poll()) {
            if let Err(e) = r {
                self.out.push(Out::Notice(e));
            }
            self.refresh(form, res);
        }
        if self.verdict.is_some_and(|(_, until)| now >= until) {
            self.verdict = None;
            if let Some(s) = self.deferred.take() {
                self.screen = (!s.closed).then(|| s.clone());
                self.out.push(Out::Screen(s));
            }
        }
        let Some(link) = self.link.as_mut() else {
            return std::mem::take(&mut self.out);
        };
        let mut dirty = false;
        let mut closed = None;
        let mut refused = None;
        let previous = link.room.as_ref().and_then(|r| r.quest.clone());
        for ev in link.poll() {
            match ev {
                TqEv::Screen(s) | TqEv::Result(s, _) if delayed_screen(self.watching, &s) => {
                    continue;
                }
                TqEv::Room => dirty = true,
                TqEv::Chat(m) => {
                    let you = link.room.as_ref().map(|r| r.you);
                    let new = match &*m {
                        mv_proto::ServerMsg::Chat(l) => std::slice::from_ref(l),
                        mv_proto::ServerMsg::ChatLog { lines, .. } => &lines[..],
                        _ => &[],
                    };
                    self.lines.extend(new.iter().map(|l| super::chat::Line {
                        name: l.name.clone(),
                        text: l.text.clone(),
                        mine: l.from.is_some() && l.from == you,
                        sys: l.from.is_none(),
                        links: vec![],
                    }));
                    if !self.chat.shared() {
                        self.chat.take(*m);
                    }
                }
                TqEv::Result(s, answer) => {
                    self.watching = None;
                    self.verdict = Some((answer, now.saturating_add(1000)));
                    self.screen = Some(s.clone());
                    self.out.push(Out::Screen(s));
                }
                TqEv::Screen(s) if self.verdict.is_some() => self.deferred = Some(s),
                TqEv::Screen(s) => {
                    self.watching = None;
                    self.screen = (!s.closed).then(|| s.clone());
                    self.out.push(Out::Screen(s));
                }
                TqEv::Error(e) if link.room.is_none() => refused = Some(e),
                TqEv::Error(e) if e.starts_with("Создатель") => closed = Some(e),
                TqEv::Error(e) => self.out.push(Out::Notice(e)),
                TqEv::Lost(e) => {
                    if link.room.is_some() {
                        closed.get_or_insert(format!("Связь с комнатой квеста потеряна: {e}"));
                    } else {
                        refused.get_or_insert(format!("Нет связи с комнатой квеста: {e}"));
                    }
                }
            }
        }
        if let Some(e) = closed {
            self.leave();
            self.out.push(Out::Closed(e));
            dirty = true;
        } else if let Some(e) = refused {
            self.leave();
            self.out.push(Out::Notice(e));
            dirty = true;
        }
        if dirty {
            // Вход, выход и готовность участника не сбрасывают ещё не подтверждённый выбор.
            let now = self.room().and_then(|r| r.quest.as_deref());
            if self.list
                && let Some(q) = changed_quest(previous.as_deref(), now).map(str::to_owned)
            {
                self.lq.select_id(form, res, &q);
            }
            self.refresh(form, res);
        }
        std::mem::take(&mut self.out)
    }

    pub fn upload(&mut self, form: &mut Form, res: &Res, gfx: &mut Gfx) {
        self.lq.upload(form, gfx);
        self.faces.upload(form, res, gfx);
    }

    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        if self.list {
            self.lq.mouse_move(form, x, y);
            return;
        }
        let h = self.row_at(form, x, y);
        if h != self.hover {
            self.hover = h;
            self.restyle(form);
        }
    }

    pub fn wheel(&mut self, form: &mut Form, lines: i32) {
        if self.list {
            self.lq.wheel(form, lines);
        } else if !self.chat.wheel(form, lines) {
            self.lq.card_wheel(form, lines);
        }
    }

    /// Нажатие (форма уже знает о нём): строка — сразу.
    pub fn mouse_down(&mut self, form: &mut Form, res: &mut Res) {
        if self.chat.mouse_down(form) {
            return;
        }
        if self.lq.mouse_down(form) {
            return;
        }
        if self.list {
            if let Some(h) = form.hover.filter(|&h| form.is_fix(h)) {
                let _ = h;
                self.lq.sync_tabs(form, res);
                let own = format!("ButGroup{}", self.lq.tab);
                if let Some(id) = form.find(&own) {
                    form.nodes[id].btn.down = true;
                }
                return;
            }
            if form.hover.is_some() {
                return;
            }
            let (x, y) = form.mouse;
            self.lq.click_row(form, res, x, y);
            return;
        }
        if form.hover.is_some() {
            return;
        }
        let (x, y) = form.mouse;
        let Some(n) = self.row_at(form, x, y) else {
            if self.focus.take().is_some() {
                self.refresh(form, res);
            }
            return;
        };
        let row = self.rows[n];
        if !self.clickable(row) {
            return;
        }
        match row {
            // Хаб: щелчок по строке «Квест» — следующая комната сервера.
            Row::Refresh => {
                if let Some(h) = &mut self.hub {
                    crate::selfupdate::ask_again();
                    h.refetch();
                }
            }
            Row::Addr if self.hub.is_some() => {
                if let Some(h) = self.hub.as_mut() {
                    h.step(1);
                }
            }
            Row::Addr => self.focus = Some(row),
            Row::Quest => {
                self.list = true;
                if let Some(q) = self.room().and_then(|r| r.quest.clone()) {
                    self.lq.select_id(form, res, &q);
                }
            }
            _ => {}
        }
        self.refresh(form, res);
    }

    /// Выбор создателя в списке — квест комнаты.
    fn pick(&mut self) {
        let Some(sel) = self.lq.selected().map(str::to_string) else {
            return;
        };
        if self
            .room()
            .is_some_and(|r| r.quest.as_deref() != Some(sel.as_str()))
            && let Some(l) = &self.link
        {
            l.send(ClientMsg::TqPick(sel));
        }
    }

    /// Отпускание: кнопки и вкладки.
    pub fn mouse_up(&mut self, form: &mut Form, res: &mut Res) -> Option<Out> {
        let bar = self.lq.sb_up();
        form.mouse_up();
        let list = clicks(form);
        if bar {
            return None;
        }
        let mut out = None;
        let double = self.list && list.is_empty() && self.lq.take_start().is_some();
        if double {
            out = self.button(form, res, "ButStart");
        }
        for c in list {
            out = out.or(self.button(form, res, &c));
        }
        self.refresh(form, res);
        out
    }

    fn button(&mut self, form: &mut Form, res: &mut Res, name: &str) -> Option<Out> {
        match name {
            "ButClose" if self.list => self.list = false,
            "ButClose" if self.link.is_some() => return self.ask_leave(),
            "ButClose" => return Some(Out::Back),
            "ButStart" => match self.room().cloned() {
                None if self.link.is_none() => return self.create(),
                Some(_) if self.list && self.host() => {
                    self.pick();
                    self.list = false;
                }
                Some(r) => {
                    if let Some(l) = &self.link {
                        if r.run.is_some() {
                            self.watching = None;
                            l.send(ClientMsg::TqWatch(false));
                        } else if self.host() {
                            l.send(ClientMsg::TqGo);
                        } else if let Some(quest) = r.quest {
                            l.send(ClientMsg::TqReady {
                                quest,
                                ready: !r.players.iter().any(|p| p.id == r.you && p.ready),
                            });
                        }
                    }
                }
                _ => {}
            },
            "ButCancel" => {
                if self.list {
                    self.list = false;
                } else if self.room().is_some() {
                    return self.ask_leave();
                } else if self.link.is_none() {
                    self.join();
                }
            }
            n if n.starts_with("ButGroup") && self.list => {
                let _ = self.lq.button(form, res, n);
            }
            _ => {}
        }
        None
    }

    /// «СОЗДАТЬ»: свой сервер и вход в него.
    fn create(&mut self) -> Option<Out> {
        self.focus = None;
        let Some((dir, lang)) = self.game.clone() else {
            return Some(Out::Notice("Нет папки установки игры.".into()));
        };
        let name = self.name.trim().to_string();
        if let Some(h) = &self.hub {
            super::arena_lobby::save(&self.addr, &name);
            self.link = Some(TqLink::create_hub(&h.addr, &name));
            return None;
        }
        match TqLink::create(&dir, &lang, &name, PORT) {
            Ok(l) => {
                super::arena_lobby::save(&self.addr, &name);
                self.link = Some(l);
                None
            }
            Err(e) => Some(Out::Notice(format!("Комната квеста не создалась: {e:#}"))),
        }
    }

    /// «ВОЙТИ»: по адресу создателя.
    fn join(&mut self) {
        self.focus = None;
        let name = self.name.trim().to_string();
        super::arena_lobby::save(&self.addr, &name);
        let addr = match &self.hub {
            Some(h) => match h.join_addr("На сервере нет комнат квестов - создайте свою (СОЗДАТЬ)")
            {
                Ok(a) => a,
                Err(reason) => {
                    self.out.push(Out::Notice(reason.into()));
                    return;
                }
            },
            None => self.addr.clone(),
        };
        self.link = Some(TqLink::join(&addr, &name));
    }

    /// Из прохождения в лобби. Участник на это время не голосует.
    pub fn return_to_lobby(&mut self) {
        if let Some(l) = &self.link {
            l.send(ClientMsg::TqWatch(true));
        }
        self.watching = self.screen.take().map(|s| s.run);
        self.verdict = None;
        // Победа могла уже прийти, пока показывался выбранный ответ.
        if let Some(s) = self.deferred.take().filter(|s| s.closed) {
            self.out.push(Out::Screen(s));
        }
    }

    fn ask_leave(&mut self) -> Option<Out> {
        if !self.host() {
            self.leave();
            return None;
        }
        let text = match (&self.hub, self.room()) {
            (None, _) => "Выйти из комнаты? Локальный сервер закроется для всех.",
            (Some(_), Some(r)) if r.players.len() > 1 => {
                "Выйти из комнаты? Ведущим станет следующий игрок."
            }
            _ => "Выйти из комнаты? Сервер сохранит пустую комнату на час.",
        };
        Some(Out::ConfirmLeave(text.to_owned()))
    }
    pub fn confirmed_leave(&mut self, form: &mut Form, res: &Res) {
        self.leave();
        self.refresh(form, res);
    }
    pub fn leave(&mut self) {
        self.watching = None;
        self.verdict = None;
        self.deferred = None;
        if let Some(h) = &mut self.hub {
            h.refetch();
        }
        self.link = None;
        self.lines.clear();
        self.list = false;
        self.screen = None;
    }

    /// Клавиши: правка адреса, `Esc` — шаг назад, `Enter` — войти (поле одно: `Tab` ничего не делает).
    pub fn key(
        &mut self,
        form: &mut Form,
        res: &mut Res,
        code: &str,
        text: &str,
        ctrl: bool,
    ) -> Option<Out> {
        if self.chat.key(form, code, text, ctrl) {
            return None;
        }
        if self.focus.is_some() {
            let field = &mut self.addr;
            match code {
                "Backspace" => {
                    field.pop();
                }
                "Escape" => self.focus = None,
                "Tab" => {}
                "Enter" | "NumpadEnter" => {
                    self.focus = None;
                    self.join();
                }
                _ => super::hub_pick::edit_address(
                    field,
                    code,
                    text,
                    ctrl,
                    crate::clipboard::get_text,
                ),
            }
            self.refresh(form, res);
            return None;
        }
        match code {
            "Escape" if self.list => self.list = false,
            "Escape" if self.link.is_some() => {
                let out = self.ask_leave();
                self.refresh(form, res);
                return out;
            }
            "Escape" => return Some(Out::Back),
            "Enter" | "NumpadEnter" if self.list => {
                return self.button(form, res, "ButStart");
            }
            _ if self.list => {
                let _ = self.lq.key(form, res, code);
            }
            _ => return None,
        }
        self.refresh(form, res);
        None
    }

    /// Экран закрыт: связь рвётся (у создателя — и его сервер).
    pub fn close(&mut self) {
        self.link = None;
    }

    /// Состояние для журнала шагов.
    pub fn state(&self) -> String {
        match self.room() {
            None if self.link.is_some() => "комната квеста: подключение".into(),
            None => format!(
                "комната квеста: вход, имя «{}», адрес {}",
                self.name, self.addr
            ),
            Some(r) => format!(
                "комната квеста: {} игрок(а), я {}{}, квест {}, {}{}",
                r.players.len(),
                r.you,
                if self.host() {
                    " (создатель)"
                } else {
                    ""
                },
                r.quest.as_deref().unwrap_or("-"),
                r.run.map_or("не идёт".to_string(), |n| format!(
                    "идёт прохождение {n}"
                )),
                if self.list { ", список" } else { "" }
            ),
        }
    }

    /// Условие шага без рук `until:<…>`: `room` — комната есть, `players<N>` — в ней N игроков, `quest` — квест выбран,
    /// `run` — квест идёт, `norun` — не идёт.
    pub fn until(&self, cond: &str) -> bool {
        let r = self.room();
        match cond {
            "room" => r.is_some(),
            "quest" => r.is_some_and(|r| r.quest.is_some()),
            "run" => r.is_some_and(|r| r.run.is_some()),
            "norun" => r.is_some_and(|r| r.run.is_none()),
            c => c
                .strip_prefix("players")
                .and_then(|n| n.parse::<usize>().ok())
                .is_some_and(|n| r.is_some_and(|r| r.players.len() >= n)),
        }
    }
}
