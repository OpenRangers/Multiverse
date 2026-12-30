//! Связь комнаты текстового квеста — мультиплеер текстовых квестов из главного меню:
//! подключение к серверу «только квест» и, у создавшего, сам этот сервер ([`mv_server::quest_room::QuestHost`]). Свой
//! сервер создавшего живёт, пока жива связь.
//!
//! Адрес сервера создавшего — порт [`PORT`] на всех адресах машины; `MV_TQ_BIND` (или `MV_ARENA_BIND`) задаёт другой
//! адрес (проверка на одной машине — `127.0.0.1`, без окна брандмауэра). С сервером мультиплеера в настройках комната — на хабе: [`TqLink::create_hub`], вход — по адресу комнаты `хост:порт#номер`.

pub use crate::arena_link::PORT;
use mv_proto::{ClientMsg, Cmd, PROTOCOL, PlayerId, QuestScreen, ServerMsg, TqRoom};
use std::path::Path;

/// Событие связи.
pub enum TqEv {
    Result(Box<QuestScreen>, i32),
    /// Комната сменилась (лежит в [`TqLink::room`]).
    Room,
    /// Экран квеста: смена, голос, вход посреди квеста; `closed` — итог.
    Screen(Box<QuestScreen>),
    /// Строка или журнал чата комнаты.
    Chat(Box<ServerMsg>),
    /// Текст сервера: до первой комнаты — отказ во входе (связь рвётся), «Создатель квеста вышел» — конец комнаты,
    /// иначе — ответ создателю.
    Error(String),
    /// Связь потеряна.
    Lost(String),
}

pub struct TqLink {
    net: crate::net::Net,
    /// Свой сервер (у создавшего): держится, пока жива связь.
    _host: Option<mv_server::quest_room::QuestHost>,
    /// Последняя комната.
    pub room: Option<TqRoom>,
    /// Адрес для входа: у создавшего — адрес этой машины в сети и порт, у прочих — адрес создателя.
    pub addr: String,
    gate: crate::screens::pquest::VoteGate,
}

fn hello(name: &str, key: Option<u64>) -> ClientMsg {
    ClientMsg::Tq {
        protocol: PROTOCOL,
        name: name.to_string(),
        mods: mv_data::install::network_choice(),
        key,
        face: crate::profile::get().code(),
    }
}

impl TqLink {
    /// «СОЗДАТЬ»: свой сервер на порту `port` с данными установки `game` и вход в него с ключом создателя.
    pub fn create(game: &Path, lang: &str, name: &str, port: u16) -> anyhow::Result<Self> {
        let bind = ["MV_TQ_BIND", "MV_ARENA_BIND"]
            .iter()
            .find_map(|k| std::env::var(k).ok().and_then(|v| v.trim().parse().ok()))
            .unwrap_or(std::net::IpAddr::from([0, 0, 0, 0]));
        Self::create_at(game, lang, name, bind, port)
    }

    /// Как [`TqLink::create`], сервер — на адресе `bind` (тесты — `127.0.0.1` и свободный порт).
    pub fn create_at(
        game: &Path,
        lang: &str,
        name: &str,
        bind: std::net::IpAddr,
        port: u16,
    ) -> anyhow::Result<Self> {
        let host = mv_server::quest_room::QuestHost::start(
            game.to_path_buf(),
            lang.to_string(),
            bind,
            port,
            Some(mv_data::install::network_mods(game)),
        )?;
        let net = crate::net::start_with(
            format!("127.0.0.1:{}", host.port),
            hello(name, Some(host.key)),
        );
        let ip = if bind.is_loopback() {
            bind.to_string()
        } else {
            crate::arena_link::local_ip().unwrap_or_else(|| "127.0.0.1".into())
        };
        let addr = format!("{ip}:{}", host.port);
        println!("комната квеста: свой сервер, адрес для входа {addr}");
        Ok(Self {
            net,
            _host: Some(host),
            room: None,
            addr,
            gate: Default::default(),
        })
    }

    /// «СОЗДАТЬ» через хаб: комната квеста на сервере `server`, вход с ключом создателя из `HubEnter`.
    pub fn create_hub(server: &str, name: &str) -> Self {
        let n = name.to_string();
        let net = crate::net::start_route(
            server.to_string(),
            crate::net::Route::Create {
                name: n.clone(),
                room: mv_proto::HubNew::Tq,
                upload: None,
                password: String::new(),
            },
            Box::new(move |key| hello(&n, key)),
        );
        println!("комната квеста: на сервере {server}");
        Self {
            net,
            _host: None,
            room: None,
            addr: server.to_string(),
            gate: Default::default(),
        }
    }

    /// «ВОЙТИ» по адресу создателя (без порта — [`PORT`]); комната хаба — `адрес#номер`.
    pub fn join(addr: &str, name: &str) -> Self {
        let addr = addr.trim();
        let addr = if addr.contains(':') {
            addr.to_string()
        } else {
            format!("{addr}:{PORT}")
        };
        let net = crate::net::start_with(addr.clone(), hello(name, None));
        println!("комната квеста: вход по адресу {addr}");
        Self {
            net,
            _host: None,
            room: None,
            addr,
            gate: Default::default(),
        }
    }

    pub fn send(&self, m: ClientMsg) {
        let _ = self.net.tx.send(m);
    }

    /// Голос за ответ экрана квеста; до следующего экрана — один.
    pub fn vote(&self, id: i32, run: u32, page: u32) {
        if self.gate.pass() {
            self.send(ClientMsg::Command(Cmd::QuestVote { id, run, page }));
        }
    }

    /// Создатель — я.
    pub fn is_host(&self) -> bool {
        self.room
            .as_ref()
            .is_some_and(|r| r.players.iter().any(|p| p.id == r.you && p.host))
    }

    /// Имя игрока комнаты (подписи голосов под ответами); ушедшего — пусто.
    pub fn name_of(&self, id: PlayerId) -> String {
        self.room
            .as_ref()
            .and_then(|r| r.players.iter().find(|p| p.id == id))
            .map(|p| p.name.clone())
            .unwrap_or_default()
    }

    /// Пришедшее с прошлого раза.
    pub fn poll(&mut self) -> Vec<TqEv> {
        let mut out = Vec::new();
        while let Ok(ev) = self.net.rx.try_recv() {
            match ev {
                crate::net::NetEvent::Msg(m, _) => match *m {
                    ServerMsg::TqRoom(r) => {
                        self.room = Some(*r);
                        out.push(TqEv::Room);
                    }
                    ServerMsg::TqResult { screen, answer } => {
                        self.gate.open();
                        out.push(TqEv::Result(screen, answer))
                    }
                    ServerMsg::Quest(s) => {
                        self.gate.open();
                        out.push(TqEv::Screen(s))
                    }
                    ServerMsg::Error(e) => out.push(TqEv::Error(e)),
                    m @ (ServerMsg::Chat(_) | ServerMsg::ChatLog { .. }) => {
                        out.push(TqEv::Chat(Box::new(m)))
                    }
                    _ => {}
                },
                crate::net::NetEvent::Lost(e) => out.push(TqEv::Lost(e)),
            }
        }
        out
    }
}
