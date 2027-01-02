//! Связь боя арены — мультиплеер аркадных боёв: подключение к серверу «только аркада» и, у
//! создавшего, сам этот сервер ([`mv_server::arena::ArenaHost`]). Связь переходит из лобби главного меню в бой и обратно:
//! свой сервер создавшего живёт, пока жива она.
//!
//! Адрес сервера создавшего — порт [`PORT`] на всех адресах машины; `MV_ARENA_BIND` задаёт другой адрес (проверка на
//! одной машине — `127.0.0.1`, без окна брандмауэра).

use mv_proto::{
    ArcadeInput, ArenaEnd, ArenaLobby, ArenaStart, ClientMsg, PROTOCOL, PlayerId, ServerMsg,
};
use std::collections::VecDeque;
use std::path::Path;

/// Порт своего сервера создавшего по умолчанию (как у партии).
pub const PORT: u16 = 27215;

/// Событие связи.
pub enum LinkEv {
    /// Лобби сменилось (лежит в [`ArenaLink::lobby`]).
    Lobby,
    Start(Box<ArenaStart>),
    Tick {
        battle: u32,
        tick: u32,
        inputs: Vec<(PlayerId, ArcadeInput)>,
        hash: Option<u64>,
    },
    End(ArenaEnd),
    /// Строка или журнал чата комнаты.
    Chat(Box<ServerMsg>),
    /// Текст сервера: до первого лобби — отказ во входе (связь рвётся), потом — ответ создателю.
    Error(String),
    /// Связь потеряна.
    Lost(String),
}

/// Уход создателя и исключение закрывают комнату для игрока. Отмена боя оставляет в лобби.
pub fn room_closed(error: &str) -> bool {
    error.starts_with("Создатель")
}

fn remember(chat: &mut VecDeque<mv_proto::ChatLine>, m: &ServerMsg) {
    match m {
        ServerMsg::Chat(l) => chat.push_back(l.clone()),
        ServerMsg::ChatLog { lines, .. } => {
            chat.clear();
            chat.extend(
                lines[lines.len().saturating_sub(mv_proto::CHAT_KEEP)..]
                    .iter()
                    .cloned(),
            );
        }
        _ => return,
    }
    if chat.len() > mv_proto::CHAT_KEEP {
        chat.pop_front();
    }
}

#[derive(Default)]
pub struct ArenaHistory {
    pub chat: VecDeque<mv_proto::ChatLine>,
    pub notice: Option<String>,
}

pub struct ArenaLink {
    /// Остаются со связью при переходах из лобби в бой и обратно.
    pub history: ArenaHistory,
    net: crate::net::Net,
    /// Свой сервер (у создавшего): держится, пока жива связь.
    _host: Option<mv_server::arena::ArenaHost>,
    /// Последнее лобби.
    pub lobby: Option<ArenaLobby>,
    /// Адрес для входа: у создавшего — адрес этой машины в сети и порт, у прочих — адрес создателя.
    pub addr: String,
}

/// Адреса своего сервера: для создателя и для приглашения остальных.
/// При явной привязке оба используют тот интерфейс, который слушает сервер.
pub(crate) fn host_addresses(bind: std::net::IpAddr, port: u16) -> (String, String) {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
    let local = match bind {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    // По пути к частному адресу, без отправки пакетов. Нет маршрута — адрес этой машины.
    let lan = || {
        let socket = UdpSocket::bind((bind, 0)).ok()?;
        let peer = if bind.is_ipv4() {
            "10.255.255.255:1"
        } else {
            "[fd00::1]:1"
        };
        socket.connect(peer).ok()?;
        Some(socket.local_addr().ok()?.ip())
    };
    let invite = if bind.is_unspecified() {
        lan().unwrap_or(local)
    } else {
        bind
    };
    let address = |ip| SocketAddr::new(ip, port).to_string();
    (address(local), address(invite))
}

impl ArenaLink {
    /// «СОЗДАТЬ»: свой сервер на порту `port` с данными установки `game` и вход в него с ключом создателя.
    pub fn create(game: &Path, lang: &str, name: &str, port: u16) -> anyhow::Result<Self> {
        let bind = std::env::var("MV_ARENA_BIND")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(std::net::IpAddr::from([0, 0, 0, 0]));
        Self::create_at(game, lang, name, bind, port)
    }

    /// Как [`ArenaLink::create`], сервер — на адресе `bind` (тесты — `127.0.0.1` и свободный порт).
    pub fn create_at(
        game: &Path,
        lang: &str,
        name: &str,
        bind: std::net::IpAddr,
        port: u16,
    ) -> anyhow::Result<Self> {
        let host = mv_server::arena::ArenaHost::start(
            game.to_path_buf(),
            lang.to_string(),
            bind,
            port,
            Some(mv_data::install::network_mods(game)),
        )?;
        let (local, addr) = host_addresses(bind, host.port);
        let net = crate::net::start_with(
            local,
            ClientMsg::Arena {
                protocol: PROTOCOL,
                name: name.to_string(),
                mods: mv_data::install::network_choice(),
                key: Some(host.key),
                face: crate::profile::get().code(),
            },
        );
        println!("бой арены: свой сервер, адрес для входа {addr}");
        Ok(Self {
            net,
            _host: Some(host),
            lobby: None,
            history: ArenaHistory::default(),
            addr,
        })
    }

    /// «СОЗДАТЬ» через хаб: комната боя на сервере `server`, вход с ключом создателя из `HubEnter`.
    pub fn create_hub(server: &str, name: &str) -> Self {
        let n = name.to_string();
        let net = crate::net::start_route(
            server.to_string(),
            crate::net::Route::Create {
                name: n.clone(),
                room: mv_proto::HubNew::Arena,
                upload: None,
                password: String::new(),
            },
            Box::new(move |key| ClientMsg::Arena {
                protocol: PROTOCOL,
                name: n,
                mods: mv_data::install::network_choice(),
                key,
                face: crate::profile::get().code(),
            }),
        );
        println!("бой арены: комната на сервере {server}");
        Self {
            net,
            _host: None,
            lobby: None,
            history: ArenaHistory::default(),
            addr: server.to_string(),
        }
    }

    /// «ВОЙТИ» по адресу создателя (без порта — [`PORT`]); комната хаба — `адрес#номер`.
    pub fn join(addr: &str, name: &str) -> Self {
        Self::join_with_password(addr, name, "")
    }

    pub fn join_with_password(addr: &str, name: &str, password: &str) -> Self {
        let addr = addr.trim();
        let addr = if addr.contains(':') {
            addr.to_string()
        } else {
            format!("{addr}:{PORT}")
        };
        let net = crate::net::start_with(
            addr.clone(),
            ClientMsg::ArenaEnter {
                protocol: PROTOCOL,
                name: name.to_string(),
                mods: mv_data::install::network_choice(),
                password: password.into(),
                face: crate::profile::get().code(),
            },
        );
        println!("бой арены: вход по адресу {addr}");
        Self {
            net,
            _host: None,
            lobby: None,
            history: ArenaHistory::default(),
            addr,
        }
    }

    pub fn send(&self, m: ClientMsg) {
        let _ = self.net.tx.send(m);
    }

    /// Свой номер в лобби.
    pub fn me(&self) -> Option<PlayerId> {
        self.lobby.as_ref().map(|l| l.you)
    }

    /// Создатель — я.
    pub fn is_host(&self) -> bool {
        self.lobby
            .as_ref()
            .is_some_and(|l| l.players.iter().any(|p| p.id == l.you && p.host))
    }

    /// Пришедшее с прошлого раза.
    pub fn poll(&mut self) -> Vec<LinkEv> {
        let mut out = Vec::new();
        while let Ok(ev) = self.net.rx.try_recv() {
            match ev {
                crate::net::NetEvent::Msg(m, _) => match *m {
                    ServerMsg::ArenaLobby(l) => {
                        self.lobby = Some(*l);
                        out.push(LinkEv::Lobby);
                    }
                    ServerMsg::ArenaStart(s) => out.push(LinkEv::Start(s)),
                    ServerMsg::ArcadeTick {
                        battle,
                        tick,
                        inputs,
                        hash,
                    } => out.push(LinkEv::Tick {
                        battle,
                        tick,
                        inputs,
                        hash,
                    }),
                    ServerMsg::ArenaEnd(e) => out.push(LinkEv::End(e)),
                    ServerMsg::Error(e) => out.push(LinkEv::Error(e)),
                    m @ (ServerMsg::Chat(_) | ServerMsg::ChatLog { .. }) => {
                        remember(&mut self.history.chat, &m);
                        out.push(LinkEv::Chat(Box::new(m)))
                    }
                    // Комната хаба готова: её адрес — для журнала и входа других.
                    ServerMsg::HubEnter { room, .. } if !self.addr.contains('#') => {
                        self.addr = format!("{}#{room}", self.addr);
                    }
                    _ => {}
                },
                crate::net::NetEvent::Lost(e) => out.push(LinkEv::Lost(e)),
            }
        }
        out
    }
}
