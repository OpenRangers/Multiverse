//! Лобби боя арены — мультиплеер аркадных боёв из главного меню на форме `ML.LoadAB`: вход —
//! «Мультиплеер» на месте «Отмены» экрана арен, выход — крестик, `Esc` — шаг назад.
//!
//! - Подключение: строка «Адрес» (щелчок — правка, `Enter` — войти); имя и портрет — из виджета игрока главного меню. «СОЗДАТЬ» — свой сервер на порту 27215 (остальные входят по адресу
//!   этого компьютера), «ВОЙТИ» — по адресу создателя.
//! - Лобби, вкладка «ИГРОКИ»: игроки по местам (значок: синий — создатель, зелёный — готов, красный — не готов,
//!   оранжевый — в бою), режим и число противников (щелчок у создателя — следующее значение), арена (щелчок — вкладка
//!   «АРЕНА»); настройки — по две в строке, ниже — чат. Вкладка «АРЕНА» — список арен экрана (выбор — у создателя, у прочих — выбранная им).
//! - «СТАРТ» — у создателя, «ГОТОВ» / «НЕ ГОТОВ» — у прочих, «ВЫЙТИ» — из лобби (у создателя — и его сервер).
//! - Бой начался — владелец меню забирает связь ([`ArenaScreen::take_fight`]) и открывает бой.
//!
//! Строки и значки — из формы и её картинок (`Bm.FormLoadAB.Slot*`, `Dif1…4`), без нового арта. Имя и адрес — в
//! `mv_arena.txt` папки профиля; `MV_ARENA_NAME` и `MV_ARENA_ADDR` задают их сразу (проверки без рук). Слева в строке
//! игрока — его портрет ([`super::badge::RowFaces`]).

use super::load_battle::{self, Entry, LoadBattle, Mode, ROW_H, ROW_STEP, ROW_W, label};
use super::lobby_chat::{LobbyChat, RED};
use crate::arena_link::{ArenaLink, LinkEv, PORT};
use crate::forms::{Event, Form, Kind, NodeId, Rect, build, res::Res};
use crate::gfx::Gfx;
use mv_proto::{ArenaMode, ArenaSettings, ArenaStart, ClientMsg};
use std::path::PathBuf;

/// Итог экрана.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// Назад, к экрану арен.
    Back,
    Notice(String),
}

/// Строка списка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Refresh,
    Limit,
    Password,
    More,
    Addr,
    Player(usize),
    Mode,
    Foes,
    Arena,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Players,
    Arenas,
}

/// Строк на виду; ниже — чат.
const LINES: i32 = 7;
/// Ширина половины строки и промежуток между половинами.
const HALF: i32 = (ROW_W - 5) / 2;

/// Места строк `rows` на панели: настройки боя — парами в одну строку, остальные — во всю ширину.
fn cells(rows: &[Row]) -> Vec<Rect> {
    let half = |r: &Row| {
        matches!(
            r,
            Row::More | Row::Limit | Row::Password | Row::Mode | Row::Foes
        )
    };
    let pairs = rows.contains(&Row::Limit);
    let (mut line, mut left) = (0, true);
    let mut out = Vec::with_capacity(rows.len());
    for (n, r) in rows.iter().enumerate() {
        let y = ROW_STEP * line;
        if pairs && half(r) {
            let x = if left { 0 } else { ROW_W - HALF };
            out.push(Rect::new(x, y, HALF, ROW_H));
            // Последняя настройка без пары строку занимает одна.
            if !left || !rows.get(n + 1).is_some_and(half) {
                line += 1;
                left = true;
            } else {
                left = false;
            }
        } else {
            out.push(Rect::new(0, y, ROW_W, ROW_H));
            line += 1;
        }
    }
    out
}
const COLOR: &str = "192,112,112";
const GREY: &str = "112,112,112";
const BLUE: &str = "0,71,234";

/// Сервер принимает настройки целиком. Следующее действие применяем к ответу на предыдущее.
enum Edit {
    Map(String),
    Mode,
    Foes,
}

impl Edit {
    fn apply(&self, s: &mut ArenaSettings) {
        match self {
            Self::Map(m) => s.map.clone_from(m),
            Self::Mode => {
                s.mode = match s.mode {
                    ArenaMode::Coop => ArenaMode::Versus,
                    ArenaMode::Versus => ArenaMode::Coop,
                }
            }
            Self::Foes => {
                s.foes = match s.foes {
                    None => Some(1),
                    Some(n) if n >= mv_server::arena::MAX_FOES => None,
                    Some(n) => Some(n + 1),
                }
            }
        }
    }
}

#[derive(Default)]
struct Edits {
    sent: Option<ArenaSettings>,
    queued: std::collections::VecDeque<Edit>,
}

impl Edits {
    fn preview(&self, current: &ArenaSettings) -> ArenaSettings {
        let mut settings = self.sent.as_ref().unwrap_or(current).clone();
        for edit in &self.queued {
            edit.apply(&mut settings);
        }
        settings
    }

    fn advance(&mut self, link: &ArenaLink, refused: bool) {
        let Some(l) = link.lobby.as_ref() else {
            return;
        };
        if !refused && self.sent.as_ref().is_some_and(|s| *s != l.settings) {
            return;
        }
        self.sent = None;
        while let Some(edit) = self.queued.pop_front() {
            let mut next = l.settings.clone();
            edit.apply(&mut next);
            if next != l.settings {
                link.send(ClientMsg::ArenaSet(next.clone()));
                self.sent = Some(next);
                break;
            }
        }
    }
}

pub struct ArenaScreen {
    password: String,
    /// Пароль, набранный до «СОЗДАТЬ»: уходит серверу, как только лобби создано.
    new_password: String,
    edits: Edits,
    confirm_kick: Option<mv_proto::PlayerId>,
    page: usize,
    lb: LoadBattle,
    entries: Vec<Entry>,
    link: Option<ArenaLink>,
    tab: Tab,
    name: String,
    addr: String,
    focus: Option<Row>,
    rows: Vec<Row>,
    panel: Option<NodeId>,
    nodes: Vec<(NodeId, Vec<NodeId>)>,
    hover: Option<usize>,
    fight: Option<Box<ArenaStart>>,
    starting: bool,
    notice: Option<String>,
    game: Option<(PathBuf, String)>,
    /// Бои хаба: сервер из настроек — вместо адреса строка «Бой» по списку комнат.
    hub: Option<super::hub_pick::HubPick>,
    /// Портреты в строках.
    faces: super::badge::RowFaces,
    pub chat: LobbyChat,
    cells: Vec<Rect>,
}

/// Файл имени и адреса в папке профиля.
fn saved_file() -> Option<PathBuf> {
    super::main_menu::profile_dir().map(|p| p.join("mv_arena.txt"))
}

/// Имя и адрес: имя — профиль игрока или `MV_ARENA_NAME`; адрес — переменная
/// окружения, файл профиля, адрес окна «Присоединиться».
pub(crate) fn saved() -> (String, String) {
    let file = saved_file()
        .filter(|_| !cfg!(test))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    let addr0 = file.lines().map(str::trim).next().unwrap_or("");
    let jaddr = if cfg!(test) {
        String::new()
    } else {
        super::new_game::saved_join().0
    };
    let name = std::env::var("MV_ARENA_NAME")
        .ok()
        .map(|n| crate::profile::clean_name(&n))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(crate::profile::name);
    let addr = std::env::var("MV_ARENA_ADDR")
        .ok()
        .or_else(|| (!addr0.is_empty()).then(|| addr0.to_string()))
        .or_else(|| {
            (!jaddr.is_empty()).then(|| {
                let host = jaddr.rsplit_once(':').map_or(jaddr.as_str(), |(h, _)| h);
                format!("{host}:{PORT}")
            })
        })
        .unwrap_or_else(|| format!("127.0.0.1:{PORT}"));
    (name, addr)
}

pub(crate) fn save(addr: &str, name: &str) {
    if let Some(p) = saved_file().filter(|_| !cfg!(test)) {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, format!("{}\n{}", addr.trim(), name.trim()));
    }
}

fn set(form: &mut Form, id: NodeId, params: &[(&str, &str)]) {
    for (k, v) in params {
        form.nodes[id].p.insert((*k).into(), (*v).into());
    }
}

fn caption(form: &mut Form, name: &str, text: &str) {
    if let Some(id) = form.find(name) {
        form.nodes[id].p.insert("CaptionText".into(), text.into());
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

impl ArenaScreen {
    /// Экран на форме `LoadAB` (собранной заново владельцем меню); `link` — связь, если лобби уже есть (возврат из боя).
    pub fn open(
        form: &mut Form,
        res: &mut Res,
        game: Option<(PathBuf, String)>,
        link: Option<ArenaLink>,
    ) -> Self {
        let lb = LoadBattle::open(form, res, Mode::Arcade, 0, 1, None);
        let entries = load_battle::entries(&res.cfg.lang, Mode::Arcade)
            .into_iter()
            .filter(|e| e.group == 0)
            .collect();
        // Своя панель строк поверх списка арен: то же место, список остаётся вкладке «АРЕНА».
        let panel = form.find("PanelSlot").and_then(|slot| {
            let n = &form.nodes[slot];
            let parent = n.parent?;
            let r = Rect::new(n.pos.0, n.pos.1, n.size.0, n.size.1);
            let depth = n.depth;
            let id = form.add_child(parent, Kind::Panel, r, depth);
            form.nodes[id].name = "MvArenaSlot".into();
            Some(id)
        });
        let (name, addr) = saved();
        let chat = LobbyChat::new(form, res, panel, LINES, &name, RED);
        let mut s = Self {
            chat,
            cells: Vec::new(),
            password: String::new(),
            new_password: String::new(),
            edits: Edits::default(),
            confirm_kick: None,
            page: 0,
            lb,
            entries,
            link,
            tab: Tab::Players,
            name,
            addr,
            focus: None,
            rows: Vec::new(),
            panel,
            nodes: Vec::new(),
            hover: None,
            fight: None,
            starting: false,
            notice: None,
            game,
            hub: crate::screens::settings::server()
                .map(|a| super::hub_pick::HubPick::start(a, mv_proto::HubKind::Arena)),
            faces: super::badge::RowFaces::default(),
        };
        s.refresh(form, res);
        s.notice = s.link.as_mut().and_then(|l| l.history.notice.take());
        s.restore_chat();
        s
    }

    /// При входе и возврате из боя панель чата создаёт пустую комнату. Журнал хранится у связи.
    fn restore_chat(&mut self) {
        if !self.chat.shared()
            && let Some(link) = self.link.as_ref().filter(|l| l.lobby.is_some())
        {
            self.chat.take(mv_proto::ServerMsg::ChatLog {
                on: true,
                lines: link.history.chat.iter().cloned().collect(),
            });
        }
    }

    fn in_lobby(&self) -> bool {
        self.link.as_ref().is_some_and(|l| l.lobby.is_some())
    }

    fn host(&self) -> bool {
        self.link.as_ref().is_some_and(ArenaLink::is_host)
    }

    /// Мест на странице: все строки лобби — в [`LINES`].
    fn per_page(limit: usize) -> usize {
        if limit > 4 { 3 } else { 4 }
    }

    fn page_start(limit: usize, page: usize) -> usize {
        let step = Self::per_page(limit);
        if limit <= step || page >= limit || !page.is_multiple_of(step) {
            0
        } else {
            page
        }
    }

    fn arena_name(&self, map: &str) -> (String, i32) {
        self.entries
            .iter()
            .find(|e| e.map == map)
            .map_or_else(|| (map.to_string(), 0), |e| (e.name.clone(), e.dif))
    }

    /// Строки, кнопки, вкладки и текст справа — по состоянию.
    fn refresh(&mut self, form: &mut Form, res: &Res) {
        let mut lobby = self.link.as_ref().and_then(|l| l.lobby.clone());
        if let Some(l) = lobby.as_mut() {
            if self.tab == Tab::Arenas || l.battle.is_some() {
                self.focus = None;
            }
            if self.edits.sent.is_some() {
                l.settings = self.edits.preview(&l.settings);
                l.foes = l
                    .settings
                    .foes
                    .unwrap_or_else(|| mv_server::arena::default_foes(l.players.len()));
            }
        }
        // Набранное в лобби без Enter не ушло: звёздочки вместо «задан» обманывали бы создателя.
        if lobby.is_some() && self.focus != Some(Row::Password) {
            self.password.clear();
        }
        let host = self.host();
        if lobby.is_none() {
            self.tab = Tab::Players;
        }
        let arenas = lobby.is_some() && self.tab == Tab::Arenas;
        for (k, cap) in [(0, "ИГРОКИ"), (1, "АРЕНА")] {
            let n = format!("ButGroup{k}");
            if let Some(id) = form.find(&n) {
                form.nodes[id].active = lobby.is_some();
                form.nodes[id].btn.down = (k == 1) == arenas;
            }
            caption(form, &n, cap);
        }
        if let Some(p) = self.panel {
            form.nodes[p].active = !arenas;
        }
        if let Some(l) = &lobby {
            self.lb.select_map(form, res, &l.settings.map);
        }
        self.lb.show_list(form, arenas);
        let people = |l: &mv_proto::ArenaLobby| l.players.iter().map(|p| p.name.clone()).collect();
        self.chat.room(lobby.as_ref().map(people));
        self.chat.me(lobby.as_ref().map(|l| l.you));
        self.chat.hide(form, arenas);
        // Строки.
        self.rows = match &lobby {
            None if self.hub.is_some() => vec![Row::Addr, Row::Refresh, Row::Password],
            None => vec![Row::Addr, Row::Password],
            Some(l) => {
                let limit = usize::from(l.limit);
                self.page = Self::page_start(limit, self.page);
                let page = Self::per_page(limit);
                let mut r: Vec<Row> = (self.page..(self.page + page).min(limit))
                    .map(Row::Player)
                    .collect();
                if limit > page {
                    r.push(Row::More);
                }
                r.push(Row::Limit);
                if host {
                    r.push(Row::Password);
                }
                r.push(Row::Mode);
                if l.settings.mode == ArenaMode::Coop {
                    r.push(Row::Foes);
                }
                r.push(Row::Arena);
                r
            }
        };
        self.build_rows(form, lobby.as_ref());
        // Кнопки.
        let connecting = self.link.is_some() && lobby.is_none();
        let (start, cancel) = match &lobby {
            None => ("СОЗДАТЬ", "ВОЙТИ"),
            Some(_) if arenas => ("К ИГРОКАМ", "НАЗАД"),
            Some(l) => {
                let ready = l.players.iter().any(|p| p.id == l.you && p.ready);
                (
                    if host {
                        "СТАРТ"
                    } else if ready {
                        "НЕ ГОТОВ"
                    } else {
                        "ГОТОВ"
                    },
                    "ВЫЙТИ",
                )
            }
        };
        caption(form, "ButStart", start);
        caption(form, "ButCancel", cancel);
        form.set_disabled(
            "ButStart",
            self.starting
                || connecting
                || (!arenas && self.edits.sent.is_some())
                || lobby.as_ref().is_some_and(|l| l.battle.is_some()),
        );
        form.set_disabled(
            "ButCancel",
            connecting || (self.link.is_none() && self.hub.as_ref().is_some_and(|h| h.busy())),
        );
        // Текст справа.
        let text = match &lobby {
            None if connecting => format!(
                "Подключение к {}…",
                self.link.as_ref().map_or("", |l| &l.addr)
            ),
            None if self.hub.is_some() => self.hub.as_ref().unwrap().details(),
            None => format!(
                "<color={BLUE}>СОЗДАТЬ</color> — свой бой на этом компьютере (порт {PORT}): другие игроки входят по его \
                 адресу.\n\n<color={BLUE}>ВОЙТИ</color> — по адресу создателя (адрес:порт).\n\nЩелчок по строке \
                 адреса — правка. Имя и портрет — в виджете игрока главного меню."
            ),
            Some(l) if arenas => {
                let id = self
                    .entries
                    .iter()
                    .find(|e| e.map == l.settings.map)
                    .map_or("", |e| e.id.as_str());
                build::lang(&res.cfg, &format!("ABMap.{id}.Desc"))
                    .unwrap_or_default()
                    .replace("<br>", "\n")
                    .replace("\r\n", "\n")
                    .replace("<clr>", &format!("<color={BLUE}>"))
                    .replace("<clrEnd>", "</color>")
            }
            Some(l) => {
                let (arena, _) = self.arena_name(&l.settings.map);
                let mode = match l.settings.mode {
                    ArenaMode::Coop => {
                        "кооператив — вместе против противников чёрной дыры".to_string()
                    }
                    ArenaMode::Versus => "все против всех".to_string(),
                };
                let mut t = format!(
                    "Арена: <color={BLUE}>{arena}</color>\nРежим: <color={BLUE}>{mode}</color>\n"
                );
                if l.settings.mode == ArenaMode::Coop {
                    t += &format!("Противников: <color={BLUE}>{}</color>\n", l.foes);
                }
                let addr = self.link.as_ref().map_or("", |x| x.addr.as_str());
                t += &format!("Адрес для входа: <color={BLUE}>{addr}</color>\n\n");
                let others_ready = l.players.iter().all(|p| p.host || p.ready);
                t += if l.result {
                    "Победа! Ждём возвращения игроков в комнату."
                } else if l.battle.is_some() {
                    "Идёт бой — ждём его конца."
                } else if host && l.players.len() < mv_server::arena::MIN_PLAYERS {
                    "Ждём игроков: для боя нужно хотя бы двое."
                } else if host && others_ready {
                    "Все готовы — «СТАРТ»."
                } else if host {
                    "Ждём готовности игроков."
                } else if l.players.iter().any(|p| p.id == l.you && p.ready) {
                    "Вы готовы — ждём «СТАРТ» создателя."
                } else {
                    "Нажмите «ГОТОВ», когда будете готовы."
                };
                t += &format!(
                    "\nСтрелки - полёт, {} - огонь. Esc - в комнату.",
                    crate::arcade_view::fire_hint()
                );
                if host && l.battle.is_some() {
                    t += "\nЛимит и пароль доступны после боя.";
                }
                if host && (l.battle.is_none() || l.result) {
                    t += "\nДва щелчка по игроку - исключить.";
                }
                t
            }
        };
        // Ёлочек, тире и многоточия в шрифтах игры нет.
        let text = crate::forms::gaps(&super::multiplayer::glyphs(&text));
        form.set_text("MessageText", &text);
        form.relayout();
    }

    fn build_rows(&mut self, form: &mut Form, lobby: Option<&mv_proto::ArenaLobby>) {
        let Some(panel) = self.panel else {
            return;
        };
        form.clear_added_of(panel);
        self.nodes.clear();
        self.faces.clear();
        self.cells = cells(&self.rows);
        for (n, &row) in self.rows.clone().iter().enumerate() {
            let cell = self.cells[n];
            let half = cell.w < ROW_W;
            let caret = |r: Row| if self.focus == Some(r) { "_" } else { "" };
            let face = match (row, lobby) {
                (Row::Player(k), Some(l)) => l.players.get(k).map(|p| p.face.clone()),
                _ => None,
            };
            let (text, right, icon, color): (String, String, Option<i32>, &str) = match (row, lobby)
            {
                (Row::Refresh, _) => ("Обновить список комнат".into(), String::new(), None, COLOR),
                (Row::More, Some(l)) => (
                    format!(
                        "Места {}-{} из {}. Ещё",
                        self.page + 1,
                        (self.page + Self::per_page(usize::from(l.limit)))
                            .min(usize::from(l.limit)),
                        l.limit
                    ),
                    String::new(),
                    None,
                    COLOR,
                ),
                (Row::Limit, Some(l)) => (
                    format!("Лимит игроков: {} из {}", l.limit, l.capacity),
                    String::new(),
                    None,
                    COLOR,
                ),
                (Row::Password, _) => {
                    let state = if self.focus == Some(Row::Password) || !self.password.is_empty() {
                        format!(
                            "{}{}",
                            "*".repeat(self.password.chars().count().min(14)),
                            caret(Row::Password)
                        )
                    } else if lobby.is_some_and(|l| l.locked) || !self.new_password.is_empty() {
                        "задан".into()
                    } else {
                        "нет".into()
                    };
                    let hint = if half { "" } else { "Enter" };
                    (format!("Пароль: {state}"), hint.into(), None, COLOR)
                }
                (Row::Addr, _) if self.hub.is_some() => (
                    self.hub
                        .as_ref()
                        .map(|h| {
                            let line = h.line();
                            let key = h
                                .sel()
                                .and_then(|i| h.rooms.get(i))
                                .and_then(|r| r.title.split(" · ").next())
                                .unwrap_or("");
                            if key.is_empty() {
                                line
                            } else {
                                line.replacen(key, &self.arena_name(key).0, 1)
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
                (Row::Player(k), Some(l)) => match l.players.get(k) {
                    Some(p) => {
                        let (state, dif) = if self.confirm_kick == Some(p.id) {
                            ("Исключить?", 4)
                        } else if p.fighting {
                            ("в бою", 3)
                        } else if p.host {
                            ("создатель", 1)
                        } else if p.ready {
                            ("готов", 2)
                        } else {
                            ("не готов", 4)
                        };
                        let me = if p.id == l.you { " (вы)" } else { "" };
                        (
                            format!("{}{me}", p.name),
                            state.to_string(),
                            Some(dif),
                            COLOR,
                        )
                    }
                    None => ("— свободно —".into(), String::new(), None, GREY),
                },
                (Row::Mode, Some(l)) => (
                    format!(
                        "Режим: {}",
                        match l.settings.mode {
                            ArenaMode::Coop => "КООПЕРАТИВ",
                            ArenaMode::Versus => "ВСЕ ПРОТИВ ВСЕХ",
                        }
                    ),
                    String::new(),
                    None,
                    COLOR,
                ),
                (Row::Foes, Some(l)) => (
                    format!(
                        "Противников: {}{}",
                        l.foes,
                        if l.settings.foes.is_none() {
                            " (обычно)"
                        } else {
                            ""
                        }
                    ),
                    String::new(),
                    None,
                    COLOR,
                ),
                (Row::Arena, Some(l)) => {
                    let (name, dif) = self.arena_name(&l.settings.map);
                    (
                        format!("Арена: {name}"),
                        String::new(),
                        Some(dif + 1),
                        COLOR,
                    )
                }
                _ => (String::new(), String::new(), None, GREY),
            };
            let r = form.add_child(panel, Kind::Panel, cell, 1.0);
            // Половина строки — левая часть той же картинки и её правый край.
            let edge = 20;
            let body = if half { cell.w - edge } else { cell.w };
            let clip = form.add_child(r, Kind::Panel, Rect::new(0, 0, body, ROW_H), 10.0);
            let bg = form.add_child(clip, Kind::Image, Rect::new(0, 0, ROW_W, ROW_H), 0.0);
            let mut bgs = vec![bg];
            if half {
                let clip = form.add_child(r, Kind::Panel, Rect::new(body, 0, edge, ROW_H), 10.0);
                let x = edge - ROW_W;
                bgs.push(form.add_child(clip, Kind::Image, Rect::new(x, 0, ROW_W, ROW_H), 0.0));
            }
            for &bg in &bgs {
                set(form, bg, &[("KindX", "Left"), ("KindY", "Top")]);
            }
            let text = super::multiplayer::glyphs(&text);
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
                Rect::new(tx, 0, (cell.w - 4).min(344) - tx, ROW_H),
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
            self.nodes.push((r, bgs));
        }
        self.restyle(form, lobby);
    }

    /// Строку можно нажать.
    fn clickable(&self, row: Row, lobby: Option<&mv_proto::ArenaLobby>) -> bool {
        let host = self.host();
        match row {
            Row::Addr => lobby.is_none() && self.link.is_none(),
            Row::Player(k) => {
                host && lobby.is_some_and(|l| {
                    l.players
                        .get(k)
                        .is_some_and(|p| !p.host && (l.battle.is_none() || l.result && p.fighting))
                })
            }
            Row::Limit => host && lobby.is_some_and(|l| l.battle.is_none()),
            Row::More => true,
            Row::Refresh => self.link.is_none(),
            Row::Password => {
                self.link.is_none() || (host && lobby.is_some_and(|l| l.battle.is_none()))
            }
            Row::Mode | Row::Foes => host,
            Row::Arena => true,
        }
    }

    fn restyle(&self, form: &mut Form, lobby: Option<&mv_proto::ArenaLobby>) {
        for (n, (_, bgs)) in self.nodes.iter().enumerate() {
            let row = self.rows[n];
            let empty = matches!(row, Row::Player(k) if lobby.is_none_or(|l| k >= l.players.len()));
            let state = if empty
                || (matches!(row, Row::Limit | Row::Password) && !self.clickable(row, lobby))
            {
                "Disabled"
            } else if self.focus == Some(row) {
                "Active"
            } else if self.hover == Some(n) && self.clickable(row, lobby) {
                "OnMouse"
            } else {
                "Normal"
            };
            for &bg in bgs {
                form.nodes[bg]
                    .p
                    .insert("Image".into(), format!("GI,Bm.FormLoadAB.Slot{state}"));
            }
        }
        form.relayout();
    }

    fn row_at(&self, form: &Form, x: i32, y: i32) -> Option<usize> {
        let p = &form.nodes[self.panel?];
        if !p.active || !p.clip.has(x, y) {
            return None;
        }
        let (lx, ly) = (x - p.rect.x, y - p.rect.y);
        self.cells.iter().position(|c| c.has(lx, ly))
    }

    /// Кадр: события связи — лобби, начало боя, отказ, разрыв.
    pub fn tick(&mut self, form: &mut Form, res: &mut Res, now: u64) -> Option<Out> {
        self.lb.sb_tick(form, now);
        self.chat.tick(form);
        for text in self.chat.out() {
            if let Some(l) = &self.link {
                l.send(ClientMsg::Chat {
                    text,
                    items: vec![],
                });
            }
        }
        if let Some(r) = self.hub.as_mut().and_then(|h| h.poll()) {
            if let Err(e) = r {
                self.notice = Some(e);
            }
            self.refresh(form, res);
        }
        let Some(link) = self.link.as_mut() else {
            return self.notice.take().map(Out::Notice);
        };
        let mut dirty = false;
        let mut drop_link = false;
        let mut refused = false;
        let entering = link.lobby.is_none();
        for ev in link.poll() {
            match ev {
                LinkEv::Lobby => dirty = true,
                LinkEv::Start(s) => {
                    self.starting = false;
                    self.fight = Some(s);
                }
                LinkEv::Error(e) => {
                    refused = true;
                    self.starting = false;
                    dirty = true;
                    // До лобби — отказ во входе; «Создатель боя вышел» — конец лобби.
                    if link.lobby.is_none() || crate::arena_link::room_closed(&e) {
                        drop_link = true;
                    }
                    self.notice = Some(e);
                }
                LinkEv::Lost(e) => {
                    drop_link = true;
                    if self.notice.is_none() {
                        self.notice = Some(format!("Связь с сервером боя потеряна: {e}"));
                    }
                }
                LinkEv::Chat(m) => {
                    if !entering && !self.chat.shared() {
                        self.chat.take(*m);
                    }
                }
                LinkEv::Tick { .. } | LinkEv::End(_) => {}
            }
        }
        if dirty && !drop_link {
            self.edits.advance(link, refused);
        }
        // Пароль, набранный до «СОЗДАТЬ», — первым же лобби создателя.
        if !self.new_password.is_empty() && link.is_host() {
            link.send(ClientMsg::ArenaPassword(std::mem::take(
                &mut self.new_password,
            )));
        }
        if drop_link {
            // Бой не создался — набранный пароль ещё пригодится.
            if !self.new_password.is_empty() {
                self.password = std::mem::take(&mut self.new_password);
            }
            self.drop_link();
            dirty = true;
        }
        if dirty {
            self.refresh(form, res);
            if entering {
                self.restore_chat();
            }
        }
        self.notice.take().map(Out::Notice)
    }

    /// Бой начался: связь и описание — владельцу меню.
    pub fn take_fight(&mut self) -> Option<(ArenaLink, Box<ArenaStart>)> {
        self.fight.as_ref()?;
        let s = self.fight.take()?;
        let l = self.link.take()?;
        Some((l, s))
    }

    pub fn upload(&mut self, form: &mut Form, res: &Res, gfx: &mut Gfx) {
        self.lb.upload(form, gfx);
        self.faces.upload(form, res, gfx);
    }

    fn arenas_tab(&self) -> bool {
        self.in_lobby() && self.tab == Tab::Arenas
    }

    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        if self.arenas_tab() {
            self.lb.mouse_move(form, x, y);
            return;
        }
        let h = self.row_at(form, x, y);
        if h != self.hover {
            self.hover = h;
            let lobby = self.link.as_ref().and_then(|l| l.lobby.clone());
            self.restyle(form, lobby.as_ref());
        }
    }

    pub fn wheel(&mut self, form: &mut Form, lines: i32) {
        if self.arenas_tab() {
            self.lb.wheel(form, lines);
        } else {
            self.chat.wheel(form, lines);
        }
    }

    /// Нажатие (форма уже знает о нём): строка списка — сразу.
    pub fn mouse_down(&mut self, form: &mut Form, res: &mut Res) {
        if self.chat.mouse_down(form) {
            return;
        }
        if self.arenas_tab() {
            if self.lb.mouse_down(form) || form.hover.is_some() {
                return;
            }
            self.lb.row_down(form, res);
            self.arena_chosen(form, res);
            return;
        }
        if form.hover.is_some() {
            return;
        }
        let (x, y) = form.mouse;
        let Some(n) = self.row_at(form, x, y) else {
            self.focus = None;
            self.refresh(form, res);
            return;
        };
        let lobby = self.link.as_ref().and_then(|l| l.lobby.clone());
        let row = self.rows[n];
        if !self.clickable(row, lobby.as_ref()) {
            return;
        }
        let prev = self.confirm_kick.take();
        if row != Row::Password {
            self.focus = None;
        }
        match (row, &lobby) {
            // Хаб: щелчок по строке «Бой» — следующий бой сервера.
            (Row::Refresh, _) => {
                if let Some(h) = &mut self.hub {
                    crate::selfupdate::ask_again();
                    h.refetch();
                }
            }
            (Row::Password, _) => {
                self.focus = Some(row);
                self.password.clear();
            }
            // Последняя страница — дальше первая (номер за пределом сбрасывает `refresh`).
            (Row::More, Some(l)) => self.page += Self::per_page(usize::from(l.limit)),
            (Row::Limit, Some(l)) => {
                let n = if l.limit >= l.capacity {
                    2.max(l.players.len() as u8)
                } else {
                    l.limit + 1
                };
                if let Some(link) = &self.link {
                    link.send(ClientMsg::ArenaLimit(n));
                }
            }
            (Row::Player(k), Some(l)) => {
                if let Some(p) = l.players.get(k) {
                    if prev == Some(p.id) {
                        if let Some(link) = &self.link {
                            link.send(ClientMsg::ArenaKick(p.id));
                        }
                    } else {
                        self.confirm_kick = Some(p.id);
                    }
                }
            }
            (Row::Addr, _) if self.hub.is_some() => {
                if let Some(h) = self.hub.as_mut() {
                    h.step(1);
                }
                self.refresh(form, res);
            }
            (Row::Addr, _) => self.focus = Some(row),
            (Row::Mode, Some(_)) => self.edit(Edit::Mode),
            (Row::Foes, Some(_)) => self.edit(Edit::Foes),
            (Row::Arena, Some(_)) => self.tab = Tab::Arenas,
            _ => {}
        }
        self.refresh(form, res);
    }

    fn edit(&mut self, edit: Edit) {
        if let Some(link) = &self.link {
            self.edits.queued.push_back(edit);
            self.edits.advance(link, false);
        }
    }

    /// Выбор арены во вкладке «АРЕНА»: у создателя — настройка лобби, у прочих — назад к выбранной создателем.
    fn arena_chosen(&mut self, form: &mut Form, res: &mut Res) {
        let Some(l) = self.link.as_ref().and_then(|l| l.lobby.clone()) else {
            return;
        };
        let chosen = self.lb.selected_map().map(str::to_string);
        if self.host() {
            if let Some(map) = chosen.filter(|m| *m != self.edits.preview(&l.settings).map) {
                self.edit(Edit::Map(map));
            }
        } else {
            self.lb.select_map(form, res, &l.settings.map);
        }
    }

    /// Отпускание: кнопки и вкладки.
    pub fn mouse_up(&mut self, form: &mut Form, res: &mut Res) -> Option<Out> {
        let bar = self.lb.sb_up();
        form.mouse_up();
        let list = clicks(form);
        if bar {
            return None;
        }
        let mut out = None;
        for c in list {
            out = out.or(self.button(form, res, &c));
        }
        // Залипшая вкладка — по своему состоянию.
        self.refresh(form, res);
        out
    }

    fn button(&mut self, form: &mut Form, res: &mut Res, name: &str) -> Option<Out> {
        match name {
            "ButClose" | "ButCancel" | "ButStart" if self.arenas_tab() => self.tab = Tab::Players,
            "ButClose" if self.link.is_some() => self.leave(),
            "ButClose" => return Some(Out::Back),
            "ButGroup0" => self.tab = Tab::Players,
            "ButGroup1" if self.in_lobby() => self.tab = Tab::Arenas,
            "ButStart" => match self.link.as_ref().and_then(|l| l.lobby.clone()) {
                None if self.link.is_none() => return self.create(form, res),
                Some(_) if self.host() => {
                    if !self.starting
                        && self.edits.sent.is_none()
                        && let Some(x) = &self.link
                    {
                        self.starting = true;
                        x.send(ClientMsg::ArenaGo);
                    }
                }
                Some(l) => {
                    let ready = l.players.iter().any(|p| p.id == l.you && p.ready);
                    if let Some(x) = &self.link {
                        x.send(ClientMsg::ArenaReady(!ready));
                    }
                }
                None => {}
            },
            "ButCancel" => {
                if self.in_lobby() {
                    self.leave();
                } else if self.link.is_none() {
                    self.join();
                }
            }
            _ => {}
        }
        None
    }

    /// «СОЗДАТЬ»: свой сервер и вход в него.
    fn create(&mut self, form: &mut Form, res: &mut Res) -> Option<Out> {
        self.focus = None;
        let Some((dir, lang)) = self.game.clone() else {
            return Some(Out::Notice("Нет папки установки игры.".into()));
        };
        let name = self.name.trim().to_string();
        if let Some(h) = &self.hub {
            save(&self.addr, &name);
            self.link = Some(ArenaLink::create_hub(&h.addr, &name));
            self.new_password = std::mem::take(&mut self.password);
            self.refresh(form, res);
            return None;
        }
        match ArenaLink::create(&dir, &lang, &name, PORT) {
            Ok(l) => {
                save(&self.addr, &name);
                self.link = Some(l);
                self.new_password = std::mem::take(&mut self.password);
                self.refresh(form, res);
                None
            }
            Err(e) => Some(Out::Notice(format!("Бой не создался: {e:#}"))),
        }
    }

    /// «ВОЙТИ»: по адресу создателя.
    fn join(&mut self) {
        self.focus = None;
        let name = self.name.trim().to_string();
        save(&self.addr, &name);
        let addr = match &self.hub {
            Some(h) => match h.join_addr("На сервере нет боёв — создайте свой («СОЗДАТЬ»)")
            {
                Ok(a) => a,
                Err(reason) => {
                    self.notice = Some(reason.into());
                    return;
                }
            },
            None => self.addr.clone(),
        };
        self.link = Some(if self.password.is_empty() {
            ArenaLink::join(&addr, &name)
        } else {
            ArenaLink::join_with_password(&addr, &name, &self.password)
        });
        self.password.clear();
    }

    /// «ВЫЙТИ» из лобби: связь рвётся (у создателя останавливается и его сервер).
    fn leave(&mut self) {
        self.password.clear();
        self.new_password.clear();
        self.drop_link();
    }

    fn drop_link(&mut self) {
        self.edits = Edits::default();
        self.starting = false;
        self.confirm_kick = None;
        self.focus = None;
        self.page = 0;
        if let Some(h) = &mut self.hub {
            h.refetch();
        }
        self.link = None;
        self.fight = None;
        self.tab = Tab::Players;
    }

    /// Клавиши: правка поля, `Esc` — шаг назад, `Tab` — поле или вкладка, `F` — к экрану арен.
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
        if self.focus == Some(Row::Password) {
            match code {
                "Backspace" => {
                    self.password.pop();
                }
                "Escape" => {
                    self.password.clear();
                    self.focus = None;
                }
                "Enter" | "NumpadEnter" => {
                    self.focus = None;
                    if self.host()
                        && let Some(link) = &self.link
                    {
                        link.send(ClientMsg::ArenaPassword(std::mem::take(&mut self.password)));
                    }
                }
                _ => {
                    for ch in text.chars().filter(|c| !c.is_control()) {
                        if self.password.chars().count() < 32 {
                            self.password.push(ch);
                        }
                    }
                }
            }
            self.refresh(form, res);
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
        let lobby = self.in_lobby();
        match code {
            "Escape" if self.arenas_tab() => self.tab = Tab::Players,
            "Escape" if self.link.is_some() => self.leave(),
            "Escape" | "KeyF" => return Some(Out::Back),
            "Tab" if lobby => {
                self.tab = match self.tab {
                    Tab::Players => Tab::Arenas,
                    Tab::Arenas => Tab::Players,
                }
            }
            "ArrowUp" | "ArrowDown" | "Home" | "End" | "PageUp" | "PageDown"
                if self.arenas_tab() =>
            {
                let _ = self.lb.key(form, res, code, text);
                self.arena_chosen(form, res);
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
        match self.link.as_ref().and_then(|l| l.lobby.as_ref()) {
            None if self.link.is_some() => "лобби арены: подключение".into(),
            None => format!(
                "лобби арены: вход, имя «{}», адрес {}",
                self.name, self.addr
            ),
            Some(l) => format!(
                "лобби арены: {} игрок(а), я {}{}, готовы {}, {:?}, противников {}, арена {}, вкладка {:?}{}",
                l.players.len(),
                l.you,
                if self.host() {
                    " (создатель)"
                } else {
                    ""
                },
                l.players.iter().filter(|p| p.ready).count(),
                l.settings.mode,
                l.foes,
                l.settings.map,
                self.tab,
                l.battle
                    .map_or(String::new(), |b| format!(", идёт бой {b}"))
            ),
        }
    }

    /// Условие шага без рук `until:<…>`: `players<N>` — в лобби N игроков, `ready` — все прочие готовы, `lobby` — лобби
    /// есть, `nofight` — боя нет.
    pub fn until(&self, cond: &str) -> bool {
        let l = self.link.as_ref().and_then(|l| l.lobby.as_ref());
        match cond {
            "lobby" => l.is_some(),
            "ready" => l.is_some_and(|l| {
                l.players.len() >= 2 && l.players.iter().all(|p| p.host || p.ready)
            }),
            "nofight" => l.is_some_and(|l| l.battle.is_none()),
            c => c
                .strip_prefix("players")
                .and_then(|n| n.parse::<usize>().ok())
                .is_some_and(|n| l.is_some_and(|l| l.players.len() >= n)),
        }
    }
}
