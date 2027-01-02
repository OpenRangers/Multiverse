//! Чат внизу лобби: лобби партий «ВОЙТИ», боёв арены и комнат текстовых квестов — под списком, как в лобби
//! MatrixNet: последние строки, поле ввода и кто сейчас в чате.
//!
//! Сервер мультиплеера в настройках — чат общий для всего сервера ([`crate::net::start_lounge`]): его видят все, у кого
//! открыто любое из трёх лобби; пропала связь — подключение заново раз в [`RETRY`]. Свой сервер без хаба — чат комнаты:
//! строки приносит и уносит лобби ([`LobbyChat::take`], [`LobbyChat::out`]), а до входа в комнату чата нет.
//!
//! Строк под списком помещается немного, поэтому «развернуть» в шапке чата раскрывает его поверх списка.
//!
//! Щелчок по чату — ввод: `Enter` отправляет, `Esc` и щелчок мимо возвращают клавиши лобби; колесо листает. Всё — узлы
//! формы шрифтом игры, без нового арта.

use super::load_battle::label;
use super::load_quest::ROW_STEP;
use crate::forms::{Form, Kind, NodeId, Rect, res::Res};
use crate::net::{Net, NetEvent};
use mv_media::aft::{self, Font};
use mv_proto::{ChatLine, ClientMsg, PlayerId, ServerMsg};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Пропала связь — подключение заново.
const RETRY: Duration = Duration::from_secs(10);
/// Строк помнит окно.
const KEEP: usize = mv_proto::CHAT_KEEP;
const PAD: i32 = 6;
const LINE_H: i32 = 15;
const HEAD_H: i32 = 17;
const EDIT_H: i32 = 21;
const GAP: i32 = 4;
/// Место «развернуть» справа в шапке.
const SIZE_W: i32 = 90;
/// Ширина правее строк — до полосы прокрутки списка.
const WIDTH: i32 = 519;
const FONT: &str = "Font.2Normal";

/// Цвета лобби: рамка, фон, подписи, имена, текст.
#[derive(Clone, Copy)]
pub struct Theme {
    pub border: &'static str,
    pub fill: &'static str,
    pub head: &'static str,
    pub name: &'static str,
    pub mine: &'static str,
    pub text: &'static str,
}

/// Форма `LoadQuest`: партии и квесты.
pub const GREEN: Theme = Theme {
    border: "52,70,44",
    fill: "6,11,6",
    head: "112,132,96",
    name: "205,223,160",
    mine: "255,214,110",
    text: "165,183,143",
};
/// Форма `LoadAB`: бои арены.
pub const RED: Theme = Theme {
    border: "96,30,34",
    fill: "14,5,6",
    head: "150,84,84",
    name: "235,150,140",
    mine: "255,214,110",
    text: "200,140,140",
};

/// Свои номера в чатах серверов за этот запуск: у чата сервера он свой у каждого входа, а прежние строки остаются своими.
static OWN: Mutex<BTreeSet<(String, PlayerId)>> = Mutex::new(BTreeSet::new());

struct Line {
    name: String,
    text: String,
    mine: bool,
}

struct Nodes {
    panel: NodeId,
    head: NodeId,
    people: NodeId,
    rows: Vec<NodeId>,
    edit: NodeId,
    /// «Развернуть» и «свернуть».
    size: NodeId,
}

pub struct LobbyChat {
    /// Чат сервера: адрес хаба; `None` — чат комнаты.
    addr: Option<String>,
    link: Option<Net>,
    lost: Option<Instant>,
    name: String,
    /// Свой номер в комнате; в чате сервера — [`OWN`]. Нет его — своё узнаётся по имени.
    me: Option<PlayerId>,
    lines: VecDeque<Line>,
    people: Vec<String>,
    input: String,
    pos: usize,
    pub focus: bool,
    /// Листание: строк показа вверх от последней.
    up: usize,
    out: Vec<String>,
    /// Комната есть — чат комнаты показан.
    room: bool,
    hidden: bool,
    /// Под списком и развёрнутый поверх него.
    nodes: Option<[Nodes; 2]>,
    big: bool,
    font: Option<Arc<Font>>,
    theme: Theme,
    dirty: bool,
    /// Объявление сервера, о котором уже есть строка.
    announced: u64,
}

impl LobbyChat {
    /// Чат под панелью строк `list` (место `PanelSlot`): строкам остаётся `rows` мест, ниже — чат. `name` — имя игрока.
    pub fn new(
        form: &mut Form,
        res: &mut Res,
        list: Option<NodeId>,
        rows: i32,
        name: &str,
        theme: Theme,
    ) -> Self {
        let nodes = list.and_then(|list| {
            let n = &form.nodes[list];
            let (parent, depth) = (n.parent?, n.depth);
            let (x, y, h) = (n.pos.0, n.pos.1, n.size.1);
            let top = rows * ROW_STEP;
            form.nodes[list].size.1 = top;
            let r = Rect::new(x, y + top + GAP, WIDTH, h - top - GAP);
            let full = Rect::new(x, y, WIDTH, h);
            Some([
                build(form, parent, r, depth, theme, "развернуть"),
                build(form, parent, full, depth - 1.0, theme, "свернуть"),
            ])
        });
        let mut s = Self {
            addr: super::settings::server(),
            link: None,
            lost: None,
            name: name.trim().to_string(),
            me: None,
            lines: VecDeque::new(),
            people: Vec::new(),
            input: String::new(),
            pos: 0,
            focus: false,
            up: 0,
            out: Vec::new(),
            room: false,
            hidden: false,
            nodes,
            big: false,
            font: res.font(FONT),
            theme,
            dirty: true,
            announced: 0,
        };
        s.connect();
        s.refresh(form);
        s
    }

    fn connect(&mut self) {
        self.lost = None;
        if let Some(a) = &self.addr {
            self.link = Some(crate::net::start_lounge(a.clone(), self.name.clone()));
        }
    }

    /// Чат общий для сервера, а не комнаты.
    pub fn shared(&self) -> bool {
        self.addr.is_some()
    }

    fn shown(&self) -> bool {
        !self.hidden && (self.shared() || self.room)
    }

    /// Открыт список квестов или арен на всё место: чата на это время нет.
    pub fn hide(&mut self, form: &mut Form, hidden: bool) {
        if self.hidden != hidden {
            self.hidden = hidden;
            self.focus &= !hidden;
            self.dirty = true;
            self.refresh(form);
        }
    }

    /// Комната своего сервера: вошёл в неё или вышел (`people` — кто в ней).
    pub fn room(&mut self, people: Option<Vec<String>>) {
        if self.shared() {
            return;
        }
        let on = people.is_some();
        if self.room != on {
            self.room = on;
            self.lines.clear();
            self.up = 0;
            self.dirty = true;
        }
        let people = people.unwrap_or_default();
        if self.people != people {
            self.people = people;
            self.dirty = true;
        }
    }

    /// Свой номер в комнате своего сервера.
    pub fn me(&mut self, id: Option<PlayerId>) {
        if !self.shared() {
            self.me = id;
        }
    }

    /// Строка участника `from` — своя: по номеру, а не по имени — тёзка чата окрашивался бы как сам игрок.
    fn own(&self, from: PlayerId, name: &str) -> bool {
        match (&self.addr, self.me) {
            (Some(a), _) => (OWN.lock()).is_ok_and(|g| g.contains(&(a.clone(), from))),
            (None, Some(me)) => me == from,
            (None, None) => name == self.name,
        }
    }

    /// Сообщение чата от сервера.
    pub fn take(&mut self, m: ServerMsg) {
        match m {
            ServerMsg::Chat(l) => self.push(l),
            ServerMsg::ChatLog { lines, .. } => {
                self.lines.clear();
                self.up = 0;
                lines.into_iter().for_each(|l| self.push(l));
            }
            ServerMsg::HubPeople(p) => self.people = p,
            ServerMsg::HubYou { id, .. } => {
                if let (Some(a), Ok(mut g)) = (&self.addr, OWN.lock()) {
                    g.insert((a.clone(), id));
                }
                return;
            }
            _ => return,
        }
        self.dirty = true;
    }

    fn push(&mut self, l: ChatLine) {
        let line = Line {
            mine: l.from.is_some_and(|id| self.own(id, &l.name)),
            name: l.name,
            text: l.text,
        };
        // Пролистанное вверх стоит на месте.
        if self.up > 0 {
            self.up += self.wrap(&line).len();
        }
        self.lines.push_back(line);
        while self.lines.len() > KEEP {
            self.lines.pop_front();
        }
    }

    /// Набранное — серверу комнаты (у чата сервера — своё подключение).
    pub fn out(&mut self) -> Vec<String> {
        std::mem::take(&mut self.out)
    }

    /// Кадр: сообщения сервера, подключение заново, строки на экране.
    pub fn tick(&mut self, form: &mut Form) {
        let mut got = Vec::new();
        let mut lost = false;
        if let Some(net) = &self.link {
            while let Ok(ev) = net.rx.try_recv() {
                match ev {
                    NetEvent::Msg(m, _) => match *m {
                        ServerMsg::Error(e) => {
                            eprintln!("чат сервера: {e}");
                            lost = true;
                        }
                        m => got.push(m),
                    },
                    NetEvent::Lost(e) => {
                        eprintln!("чат сервера: {e}");
                        lost = true;
                    }
                }
            }
        }
        got.into_iter().for_each(|m| self.take(m));
        if let Some(text) = super::announce::chat_line(&mut self.announced) {
            self.push(ChatLine {
                from: None,
                name: String::new(),
                text,
                items: Vec::new(),
            });
            self.dirty = true;
        }
        if lost {
            self.link = None;
            self.people.clear();
            self.lost.get_or_insert_with(Instant::now);
            self.dirty = true;
        }
        if self.lost.is_some_and(|t| t.elapsed() >= RETRY) {
            self.connect();
        }
        if std::mem::take(&mut self.dirty) {
            self.refresh(form);
        }
    }

    fn width(&self, s: &str) -> i32 {
        let Some(f) = &self.font else {
            return 7 * s.chars().count() as i32;
        };
        aft::layout(f, s).rect.2
    }

    /// Строка чата строками показа — первая с именем.
    fn wrap(&self, l: &Line) -> Vec<String> {
        let name = if l.name.is_empty() {
            String::new()
        } else {
            format!("{}: ", shown(&l.name))
        };
        let text = shown(&l.text);
        let max = WIDTH - 2 * PAD - 4;
        let mut rows: Vec<String> = vec![name.clone()];
        for word in text.split(' ').filter(|w| !w.is_empty()) {
            let row = rows.last_mut().expect("строка есть");
            let gap = if row.is_empty() || (rows_is_head(row, &name)) {
                ""
            } else {
                " "
            };
            let with = format!("{row}{gap}{word}");
            if self.width(&with) <= max {
                *row = with;
                continue;
            }
            // Слово длиннее строки рвётся по знакам.
            let mut part = String::new();
            for c in word.chars() {
                if self.width(&format!("{part}{c}")) > max {
                    rows.push(std::mem::take(&mut part));
                }
                part.push(c);
            }
            rows.push(part);
        }
        // Имя — своим цветом.
        if let Some(rest) = rows[0].strip_prefix(&name)
            && !name.is_empty()
        {
            let color = if l.mine {
                self.theme.mine
            } else {
                self.theme.name
            };
            rows[0] = format!("<color={color}>{}</color> {rest}", name.trim_end());
        }
        rows
    }

    fn refresh(&mut self, form: &mut Form) {
        self.dirty = false;
        let Some(both) = &self.nodes else { return };
        let n = &both[usize::from(self.big)];
        form.nodes[both[usize::from(!self.big)].panel].active = false;
        form.nodes[n.panel].active = self.shown();
        if !self.shown() {
            return;
        }
        let head = if self.shared() {
            "ЧАТ СЕРВЕРА"
        } else {
            "ЧАТ КОМНАТЫ"
        };
        form.nodes[n.head].text = vec![head.into()];
        form.nodes[n.people].text = vec![self.people_text()];
        let all: Vec<String> = self.lines.iter().flat_map(|l| self.wrap(l)).collect();
        let vis = n.rows.len();
        self.up = self.up.min(all.len().saturating_sub(vis));
        let end = all.len() - self.up;
        let from = end.saturating_sub(vis);
        for (k, &id) in n.rows.iter().enumerate() {
            // Первые строки — сверху; окно полно — последняя у самого поля.
            form.nodes[id].text = vec![all.get(from + k).cloned().unwrap_or_default()];
        }
        let hint = !self.focus && self.input.is_empty();
        let e = &mut form.nodes[n.edit];
        e.text = vec![if hint {
            "Написать: щелчок сюда, Enter - отправить".into()
        } else {
            self.input.clone()
        }];
        let color = if hint { self.theme.head } else { "230,230,220" };
        e.p.insert("TextColor".into(), color.into());
        crate::forms::edit::mark(form, n.edit, self.focus.then_some(self.pos), true);
        form.relayout();
    }

    /// Кто в чате: имена, сколько входит; нет связи — об этом.
    fn people_text(&self) -> String {
        if self.shared() && self.link.is_none() {
            return "нет связи с сервером".into();
        }
        if self.people.is_empty() {
            return String::new();
        }
        let head = format!("в лобби {}: ", self.people.len());
        let max = WIDTH - 2 * PAD - 130 - SIZE_W;
        let mut s = head.clone();
        for (k, p) in self.people.iter().enumerate() {
            let gap = if k == 0 { "" } else { ", " };
            let with = format!("{s}{gap}{}", shown(p));
            if self.width(&with) > max {
                s.push_str("...");
                break;
            }
            s = with;
        }
        s
    }

    fn over(&self, form: &Form) -> bool {
        let (x, y) = form.mouse;
        self.shown() && (self.now()).is_some_and(|n| form.nodes[n.panel].rect.has(x, y))
    }

    fn now(&self) -> Option<&Nodes> {
        self.nodes.as_ref().map(|n| &n[usize::from(self.big)])
    }

    /// Открывается поле пароля лобби. Черновик оставляем, фокус отдаём полю.
    pub(super) fn blur(&mut self, form: &mut Form) {
        if self.focus || self.big {
            self.focus = false;
            self.big = false;
            self.refresh(form);
        }
    }

    /// Нажатие: по чату — ввод в него (`true` — лобби его не видит), мимо — клавиши лобби.
    pub fn mouse_down(&mut self, form: &mut Form) -> bool {
        let over = self.over(form);
        let (x, y) = form.mouse;
        if over && (self.now()).is_some_and(|n| form.nodes[n.size].rect.has(x, y)) {
            self.big = !self.big;
            self.refresh(form);
            return true;
        }
        if self.focus != over {
            self.focus = over;
            self.pos = self.input.chars().count();
            self.refresh(form);
        }
        over
    }

    /// Колесо над чатом: `true` — листает его.
    pub fn wheel(&mut self, form: &mut Form, lines: i32) -> bool {
        if !self.over(form) {
            return false;
        }
        self.up = (self.up as i32 + lines).max(0) as usize;
        self.refresh(form);
        true
    }

    /// Клавиша при вводе: `true` — съедена.
    pub fn key(&mut self, form: &mut Form, code: &str, text: &str, ctrl: bool) -> bool {
        if !self.focus {
            return false;
        }
        let max = mv_proto::CHAT_MAX;
        match code {
            "Enter" | "NumpadEnter" => {
                let t = self.input.trim().to_string();
                if t.is_empty() || self.send(t) {
                    self.input.clear();
                    self.pos = 0;
                    self.up = 0;
                }
            }
            "Escape" => self.focus = false,
            "Space" => {
                crate::forms::edit::insert(&mut self.input, &mut self.pos, ' ', max);
            }
            "KeyV" if ctrl => {
                let t = crate::clipboard::get_text().unwrap_or_default();
                self.typed(&crate::clipboard::one_line(&t));
            }
            _ if ctrl => {}
            _ => {
                if !crate::forms::edit::key(&mut self.input, &mut self.pos, code, false) {
                    self.typed(text);
                }
            }
        }
        self.refresh(form);
        true
    }

    fn typed(&mut self, t: &str) {
        for c in t.chars().filter(|c| !c.is_control()) {
            crate::forms::edit::insert(&mut self.input, &mut self.pos, c, mv_proto::CHAT_MAX);
        }
    }

    fn send(&mut self, text: String) -> bool {
        if !self.shared() {
            self.out.push(text);
            return true;
        }
        self.link.as_ref().is_some_and(|net| {
            net.tx
                .send(ClientMsg::Chat {
                    text,
                    items: vec![],
                })
                .is_ok()
        })
    }

    /// Состояние для журнала шагов.
    pub fn state(&self) -> String {
        if !self.shown() {
            return "чата нет".into();
        }
        format!(
            "чат {}: строк {}, людей {}{}",
            if self.shared() {
                "сервера"
            } else {
                "комнаты"
            },
            self.lines.len(),
            self.people.len(),
            if self.focus { ", ввод" } else { "" }
        )
    }
}

/// Пока в первой строке только имя, пробел перед словом уже есть.
fn rows_is_head(row: &str, name: &str) -> bool {
    !name.is_empty() && row == name
}

/// Текст игрока без разметки и знаков, которых нет в шрифте.
fn shown(s: &str) -> String {
    super::multiplayer::glyphs(&s.replace('<', "(").replace('>', ")"))
}

fn build(form: &mut Form, parent: NodeId, r: Rect, depth: f64, t: Theme, size: &str) -> Nodes {
    let (w, h) = (r.w, r.h);
    let panel = form.add_child(parent, Kind::Panel, r, depth);
    form.nodes[panel].name = "MvLobbyChat".into();
    let back = label(form, panel, "", Rect::new(0, 0, w, h), FONT, t.text, "Left");
    form.nodes[back].depth = 9.0;
    for (k, v) in [("MvFill", t.fill), ("MvBorder", t.border)] {
        form.nodes[back].p.insert(k.into(), v.into());
    }
    let row = |form: &mut Form, x: i32, y: i32, w: i32, color: &str, align: &str| {
        let r = Rect::new(x, y, w, LINE_H);
        label(form, panel, "", r, FONT, color, align)
    };
    let head = row(form, PAD, 3, 130, t.head, "Left");
    let people = row(
        form,
        PAD + 130,
        3,
        w - 2 * PAD - 130 - SIZE_W,
        t.head,
        "Right",
    );
    let toggle = row(form, w - PAD - SIZE_W + 10, 3, SIZE_W - 10, t.mine, "Right");
    form.nodes[toggle].name = "MvLobbyChatSize".into();
    form.nodes[toggle].text = vec![size.into()];
    let edit_y = h - EDIT_H - PAD;
    let count = ((edit_y - 3 - HEAD_H - 3) / LINE_H).max(1);
    let rows = (0..count)
        .map(|k| {
            let y = 3 + HEAD_H + k * LINE_H;
            row(form, PAD, y, w - 2 * PAD, t.text, "Left")
        })
        .collect();
    let r = Rect::new(PAD, edit_y, w - 2 * PAD, EDIT_H);
    let edit = label(form, panel, "", r, FONT, t.text, "Left");
    let e = &mut form.nodes[edit];
    e.name = "MvLobbyChatEdit".into();
    for (k, v) in [
        ("MvFill", "0,0,0"),
        ("MvBorder", t.border),
        ("CursorColor", t.mine),
    ] {
        e.p.insert(k.into(), v.into());
    }
    Nodes {
        panel,
        head,
        people,
        rows,
        edit,
        size: toggle,
    }
}
