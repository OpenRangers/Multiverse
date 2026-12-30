//! Выбор комнаты хаба: список комнат сервера из настройки «Сервер мультиплеера» одного вида (партии — лобби
//! «ВОЙТИ» [`super::party_lobby`], бои — лобби арены, квесты — комната квеста), выбранная, запрос списка в своём потоке;
//! после нового списка выбранной остаётся та же комната, если она ещё есть. Вход — по адресу `хост:порт#номер`
//! ([`crate::net::split_hub`]).

use mv_proto::{HubKind, HubRoom};
use std::sync::mpsc;

/// Поле адреса трёх лобби: Ctrl+V заменяет адрес первой строкой, как на экране «Войти».
pub fn edit_address(
    addr: &mut String,
    code: &str,
    text: &str,
    ctrl: bool,
    clipboard: impl FnOnce() -> Option<String>,
) {
    const MAX: usize = 64;
    if ctrl {
        if code == "KeyV"
            && let Some(s) = clipboard()
        {
            *addr = crate::clipboard::one_line(&s)
                .trim()
                .chars()
                .take(MAX)
                .collect();
        }
        return;
    }
    let left = MAX.saturating_sub(addr.chars().count());
    addr.extend(text.chars().filter(|c| !c.is_control()).take(left));
}

pub struct HubPick {
    pub addr: String,
    kind: HubKind,
    pub rooms: Vec<HubRoom>,
    sel: usize,
    failed: bool,
    fetch: Option<mpsc::Receiver<Result<Vec<HubRoom>, String>>>,
}

impl HubPick {
    /// Выбор комнат вида `kind` на хабе `addr`; список запрашивается сразу.
    pub fn start(addr: String, kind: HubKind) -> Self {
        crate::selfupdate::ask_again();
        let mut h = Self {
            addr,
            kind,
            rooms: vec![],
            sel: 0,
            failed: false,
            fetch: None,
        };
        h.refetch();
        h
    }

    /// Список заново — в своём потоке (ответ — [`HubPick::poll`]); уже идёт — ничего.
    pub fn refetch(&mut self) {
        if self.fetch.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let addr = self.addr.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::net::hub_list(&addr));
        });
        self.fetch = Some(rx);
    }

    /// Ответ на запрос списка, если пришёл: `Ok` — список обновлён, `Err` — текст ошибки.
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        let r = self.fetch.as_ref()?.try_recv().ok()?;
        self.fetch = None;
        let was = self.rooms.get(self.sel).map(|r| r.id);
        self.failed = r.is_err();
        if r.is_err() && self.kind != HubKind::Party {
            self.rooms.clear();
            self.sel = 0;
        }
        Some(r.map(|rooms| {
            self.rooms = rooms.into_iter().filter(|r| r.kind == self.kind).collect();
            self.sel = was
                .and_then(|id| self.rooms.iter().position(|r| r.id == id))
                .unwrap_or_else(|| {
                    if was.is_some() && self.kind != HubKind::Party {
                        self.rooms.len()
                    } else {
                        self.sel.min(self.rooms.len().saturating_sub(1))
                    }
                });
        }))
    }

    /// Список запрашивается.
    pub fn busy(&self) -> bool {
        self.fetch.is_some()
    }

    /// Номер выбранной комнаты в списке; комнат нет — `None`.
    pub fn sel(&self) -> Option<usize> {
        (self.sel < self.rooms.len()).then_some(self.sel)
    }

    /// Выбрать комнату по номеру в списке.
    pub fn pick(&mut self, i: usize) {
        if i < self.rooms.len() {
            self.sel = i;
        }
    }

    /// Следующая (`d` = 1) или прежняя (−1) комната; комнат нет — список заново.
    pub fn step(&mut self, d: i32) {
        if self.fetch.is_some() {
            return;
        }
        if self.rooms.is_empty() {
            self.refetch();
            return;
        }
        if self.sel >= self.rooms.len() {
            self.sel = 0;
            return;
        }
        let n = self.rooms.len() as i32;
        self.sel = (self.sel as i32 + d).rem_euclid(n) as usize;
    }

    /// Адрес входа в выбранную комнату.
    pub fn selected(&self) -> Option<String> {
        if self.fetch.is_some() {
            return None;
        }
        self.rooms
            .get(self.sel)
            .map(|r| format!("{}#{}", self.addr, r.id))
    }

    /// «Войти» в лобби квеста и арены. Отличаем полученный пустой список от ещё не пришедшего.
    pub fn join_addr(&self, empty: &'static str) -> Result<String, &'static str> {
        if self.busy() {
            return Err("Список комнат ещё загружается.");
        }
        if self.failed {
            return Err("Не удалось получить список комнат. Обновите список.");
        }
        self.selected().ok_or(if self.rooms.is_empty() {
            empty
        } else {
            "Комната закрыта. Выберите другую."
        })
    }

    /// Строка выбранной комнаты.
    pub fn details(&self) -> String {
        let mut text="Нажмите на строку комнаты, чтобы выбрать следующую. Затем нажмите «Войти». Для своей комнаты нажмите «Создать».".to_string();
        if let Some(room) = self.rooms.get(self.sel) {
            let names = room
                .players
                .iter()
                .take(8)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            if !names.is_empty() {
                text.push_str(&format!(
                    "\n\nВ комнате ({})\n{}",
                    room.players.len(),
                    names.replace(['<', '>'], "")
                ));
            }
        }
        text
    }

    pub fn line(&self) -> String {
        if self.fetch.is_some() {
            return "список…".into();
        }
        if self.failed {
            return "Список комнат недоступен".into();
        }
        if !self.rooms.is_empty() && self.sel >= self.rooms.len() {
            return "Комната закрыта. Выберите другую".into();
        }
        let Some(r) = self.rooms.get(self.sel) else {
            return match self.kind {
                HubKind::Party => "партий нет".into(),
                HubKind::Arena | HubKind::Tq => "Комнаты не найдены".into(),
            };
        };
        let n = format!("{}/{}", self.sel + 1, self.rooms.len());
        match self.kind {
            HubKind::Party => {
                let who = if r.players.is_empty() {
                    "никого в сети".to_string()
                } else {
                    r.players.join(", ")
                };
                format!("{n}: {} — сутки {} ({who})", r.title, r.day)
            }
            HubKind::Arena | HubKind::Tq => format!("{n}  {}", r.title),
        }
    }
}
