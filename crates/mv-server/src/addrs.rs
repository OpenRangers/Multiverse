use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Подключений и партий с одного адреса, если у сервера нет своих чисел ([`set_limits`]).
pub const CONNS: usize = 32;
pub const PARTIES: usize = 3;
/// Комнат боя арены и комнат квеста с одного адреса — каждых.
pub(crate) const ROOMS: usize = 8;
/// Раздач модов и обновления одному адресу разом — половина всех ([`crate::hub::MOD_DOWNLOADS`]).
pub(crate) const LOADS: usize = 4;
/// Отказов словами одному адресу разом; прочим сверх предела — закрытое подключение без слов.
const REFUSALS: usize = 4;
/// Подключений сервера всего: запас до `LimitNOFILE=65536` службы — файлам игры и сохранениям.
const ALL: usize = 8192;

static LIMITS: [AtomicUsize; 2] = [AtomicUsize::new(CONNS), AtomicUsize::new(PARTIES)];

/// Свои пределы сервера (`--addr-conns`, `--addr-parties`); 0 — без предела.
pub fn set_limits(conns: usize, parties: usize) {
    LIMITS[0].store(conns, Relaxed);
    LIMITS[1].store(parties, Relaxed);
}

fn limit(n: usize) -> usize {
    match LIMITS[n].load(Relaxed) {
        0 => usize::MAX,
        n => n,
    }
}

pub(crate) fn conns() -> usize {
    limit(0)
}

pub(crate) fn parties() -> usize {
    limit(1)
}

/// Чей адрес: у IPv6 — сеть `/64`, её целиком дают одному клиенту. `None` — свой компьютер.
pub(crate) fn key(ip: IpAddr) -> Option<IpAddr> {
    match ip.to_canonical() {
        ip if ip.is_loopback() => None,
        IpAddr::V6(v) => Some(IpAddr::V6(Ipv6Addr::from_bits(v.to_bits() >> 64 << 64))),
        ip => Some(ip),
    }
}

#[derive(Default)]
struct Counts {
    all: usize,
    by: BTreeMap<IpAddr, usize>,
}

/// Счёт занятых мест по адресам; копия — тот же счёт.
#[derive(Clone, Default)]
pub struct ByAddr(Arc<Mutex<Counts>>);

impl ByAddr {
    fn counts(&self) -> MutexGuard<'_, Counts> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Место адресу `ip`, если у него их меньше `max`; занято, пока жив [`Seat`].
    pub(crate) fn take(&self, ip: IpAddr, max: usize) -> Option<Seat> {
        let who = key(ip);
        let mut c = self.counts();
        if c.all >= ALL {
            return None;
        }
        if let Some(who) = who {
            let n = c.by.entry(who).or_default();
            if *n >= max {
                return None;
            }
            *n += 1;
        }
        c.all += 1;
        drop(c);
        Some(Seat {
            of: self.clone(),
            who,
        })
    }
}

/// Занятое место одного адреса ([`ByAddr::take`]).
pub struct Seat {
    of: ByAddr,
    who: Option<IpAddr>,
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut c = self.of.counts();
        c.all -= 1;
        if let Some(who) = self.who
            && let Some(n) = c.by.get_mut(&who)
        {
            *n -= 1;
            if *n == 0 {
                c.by.remove(&who);
            }
        }
    }
}

/// Подключения одного сервера и отказы сверх предела.
#[derive(Clone, Default)]
pub struct Door {
    conns: ByAddr,
    refusals: ByAddr,
}

/// Впускать ли подключение: место ему, место на отказ словами или закрыть молча.
pub(crate) enum Entry {
    In(Seat),
    Refuse(Seat, String),
    Shut,
}

impl Door {
    pub(crate) fn knock(&self, ip: IpAddr) -> Entry {
        let max = conns();
        if let Some(seat) = self.conns.take(ip, max) {
            return Entry::In(seat);
        }
        match self.refusals.take(ip, REFUSALS) {
            Some(seat) => Entry::Refuse(
                seat,
                format!(
                    "С вашего адреса на сервере уже {max} подключений. Закройте лишние окна игры и попробуйте снова."
                ),
            ),
            None => Entry::Shut,
        }
    }
}
