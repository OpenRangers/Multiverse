//! Лобби «ВОЙТИ» сетевой игры главного меню. Форма
//! `ML.LoadQuest`, как у комнаты квеста ([`super::tq_lobby`]): строки слева, карточка справа, «ВОЙТИ» и «ОБНОВИТЬ»,
//! крестик.
//!
//! - Сервер мультиплеера в настройках: строки — партии сервера (создатель, сутки, сколько игроков в сети);
//!   щелчок — выбор, двойной щелчок, «ВОЙТИ» или `Enter` — вход, стрелки — выбор, колесо — прокрутка; «ОБНОВИТЬ» и `F5`
//!   — список заново (и сам раз в [`AUTO_MS`], пока не идёт вход). Карточка — выбранная партия (протокол 148): сверху
//!   игровые портреты её рейнджеров (кто не в сети — темнее), ниже — сутки, рейнджеры с отметкой «в сети», настройки
//!   партии словами вкладки «Мультиплеер» (ходы, казна, склад, гибель, чат) и есть ли в ней рейнджер входа.
//! - Сервер не задан (свой компьютер): строка «Адрес хоста» (щелчок — правка, `Enter` — войти); без порта — 27215.
//! - Вход — подключение лобби ([`crate::net::start_probe`], протокол 95), как у прежнего окна: рейнджер с именем
//!   последнего входа (`mv_join.txt`; нет — имя виджета игрока) у хоста есть — вход сразу, к нему; нет — экран создания
//!   персонажа в режиме входа (там имя можно сменить и видны свободные рейнджеры партии). Нет связи или отказ — причина
//!   в карточке. `Esc` во время входа — отмена входа.
//! - Имя входа уже в игре — обычно его держит другое окно на том же компьютере: занятый рейнджер в списке не виден, а
//!   «Новому рейнджеру» достаётся другое имя.
//! - У партии другой набор модов: вместо «ВОЙТИ» —
//!   «ВКЛЮЧИТЬ МОДЫ», «СКАЧАТЬ МОДЫ» или «БЕЗ МОДОВ» ([`Step`]): набор партии докачивается с сервера и
//!   включается, меню перезапускается на нём и вход в ту же партию продолжается сам ([`rejoin`]).
//! - Партия закрыта паролем: в строке — «по паролю»; хост отказал без пароля — поле «Пароль партии»
//!   ([`Pass`]), «ВОЙТИ» и `Enter` — снова вход с ним, «НАЗАД» и `Esc` — к списку. Введённый помнится до выхода из игры.
//! - Внизу левой панели — чат сервера.
//! - Крестик и `Esc` — назад в меню.
//!
//! Строки и кнопки — из формы и её картинок (`Bm.FormLoadQuest.2Slot*`), без нового арта.

use super::hub_pick::HubPick;
use super::load_battle::label;
use super::load_quest::{LoadQuest, ROW_H, ROW_STEP, ROW_W};
use super::lobby_chat::{GREEN, LobbyChat};
use crate::forms::{Event, Form, Kind, NodeId, Rect, res::Res};
use crate::gfx::Gfx;
use crate::modsync::{self, Have, State};
use crate::selfupdate;
use mv_media::Rgba;
use mv_proto::{HubKind, HubParty, HubRanger, HubRoom};
use std::time::{Duration, Instant};

/// Партия, в которую меню войдёт само после перезапуска на её модах.
static REJOIN: std::sync::Mutex<Option<u32>> = std::sync::Mutex::new(None);

/// Ждёт ли партия входа после перезапуска меню: тогда открыть лобби.
pub fn rejoin() -> bool {
    REJOIN.lock().is_ok_and(|g| g.is_some())
}

/// Что сделать с модами до входа в выбранную партию.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    /// Набор на диске (у партии без модов — пустой): включить.
    Use(Vec<String>),
    /// Докачать столько байт и включить.
    Download(Vec<String>, u64),
    /// Этих модов нет и сервер их не даёт.
    Lacks(Vec<String>),
}

fn same_mods(mods: &[String], mine: Option<&[String]>) -> bool {
    let norm = |s: &String| s.replace('/', "\\").to_lowercase();
    mine.is_none_or(|my| {
        my.len() == mods.len() && my.iter().zip(mods).all(|(a, b)| norm(a) == norm(b))
    })
}

fn step_of(mods: &[String], mine: Option<&[String]>, have: impl FnOnce() -> Have) -> Option<Step> {
    if same_mods(mods, mine) {
        return None;
    }
    Some(match have() {
        Have::Ready => Step::Use(mods.to_vec()),
        Have::Need(n) => Step::Download(mods.to_vec(), n),
        Have::Lacks(l) => Step::Lacks(l),
    })
}

/// Что сделать владельцу меню.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Mods,
    /// Включить набор партии и перезапустить меню.
    UseMods(Vec<String>),
    /// Набор партии скачан ([`crate::modsync::take_fresh`]): включить и перезапустить меню.
    Fresh,
    /// Назад, в главное меню.
    Back,
    /// Рейнджер с этим именем у хоста есть — вход сразу, к нему.
    Direct {
        addr: String,
        name: String,
    },
    /// Рейнджера нет — экран создания персонажа в режиме входа.
    Create {
        addr: String,
        name: String,
    },
}

/// Строка списка.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    /// Партия сервера (номер в списке хаба).
    Party(usize),
    Pilot(usize),
    /// Адрес хоста (сервер не задан).
    Addr,
    /// Пароль закрытой партии.
    Pass,
    /// Серая строка-пояснение.
    Note(String),
}

/// Ввод пароля партии: адрес входа, набранное, прежний не подошёл.
struct Pass {
    addr: String,
    text: String,
    wrong: bool,
}

/// Список партий сам заново раз в это время, пока не идёт вход.
pub const AUTO_MS: u64 = 10_000;
/// Двойной щелчок по строке — не дольше.
const DOUBLE_MS: u64 = 450;
/// Порт входа без порта в адресе.
const PORT: u16 = 27215;
const COLOR: &str = "165,183,143";
const GREY: &str = "112,112,112";
const CAPTION: &str = "СЕТЕВАЯ ИГРА";
/// Строк партий на виду; ниже — чат.
const ROWS: i32 = 6;

/// Есть ли у хоста рейнджер с именем `name`: игрок партии или свободный рейнджер сохранения (имя — как сравнивает
/// сервер при входе: без пробелов по краям, буква в букву).
pub fn known_ranger(name: &str, players: &[mv_proto::PlayerInfo], free: &[String]) -> bool {
    let name = name.trim();
    players.iter().any(|p| p.name == name) || free.iter().any(|f| f == name)
}

/// Имя для «Нового рейнджера»: имя входа; занято в партии (его держит другое окно или им зовут рейнджера партии) — имя
/// виджета игрока `own`; занято и оно — пусто: экран создания возьмёт случайное.
fn fresh_name(name: &str, own: &str, players: &[mv_proto::PlayerInfo], free: &[String]) -> String {
    let taken = |n: &str| {
        let n = n.to_lowercase();
        n.is_empty()
            || players.iter().any(|p| p.name.to_lowercase() == n)
            || free.iter().any(|f| f.to_lowercase() == n)
    };
    let mut names = [name.trim(), own.trim()].into_iter();
    names.find(|n| !taken(n)).unwrap_or_default().to_string()
}

/// Адрес хоста с портом: без порта — [`PORT`].
pub fn with_port(a: &str) -> String {
    super::settings::server_addr(a).unwrap_or_default()
}

/// Строка партии: слева — создатель, справа — сутки и сколько в сети (из скольких рейнджеров).
pub fn party_line(r: &HubRoom) -> (String, String) {
    let online = match (r.players.len(), r.rangers.len()) {
        (0, _) => "никого в сети".to_string(),
        (k, n) if n > k => format!("в сети {k} из {n}"),
        (k, _) => format!("в сети {k}"),
    };
    let key = if r.locked { " (по паролю)" } else { "" };
    (
        format!("{}{key}", r.title),
        format!("сутки {}, {online}", r.day),
    )
}

/// Настройки партии словами вкладки «Мультиплеер»: ходы, казна, склад, гибель, чат,
/// предел игроков, бои.
pub fn party_settings(p: &HubParty) -> String {
    use super::flow_bar::dur_text;
    use super::settings::mv_word as w;
    let turns = match p.continuous {
        Some(sp) if sp.max => format!("{}, {}", w("MvTurnFlow"), w("MvDayMax")),
        Some(sp) => format!("{}, {} на сутки", w("MvTurnFlow"), dur_text(sp.ms)),
        None => format!(
            "{}, таймер хода - {}",
            w("MvTurnReady"),
            p.timer_ms.map_or_else(|| w("MvNo").to_string(), dur_text)
        ),
    };
    let penalty = super::settings::death_option((p.death_penalty, p.death_capsule));
    let capsule = match (penalty, p.capsule_days) {
        (3 | 4, 0) if p.death_capsule => " Спасательная капсула: да.".to_string(),
        (3 | 4 | 6, n) if p.death_capsule && n > 0 => {
            format!(" Возврат капсулы: через {n} сут.")
        }
        _ => String::new(),
    };
    let prison = format!(
        " Смерть в тюрьме: {}.",
        w(if p.battle_pvp.prison_fine {
            "MvPrisonFineBail"
        } else {
            "MvPrisonFineNone"
        })
    );
    let battle = |pvp: bool| w(if pvp { "MvBattlePvp" } else { "MvBattleCoop" });
    let join = |j: mv_proto::JoinMode| {
        w(match j {
            mv_proto::JoinMode::Solo => "MvJoinSolo",
            mv_proto::JoinMode::All => "MvJoinAll",
            mv_proto::JoinMode::Ask => "MvJoinAsk",
        })
    };
    format!(
        "Ходы: {turns}.\nКазна: {}. Склад: {}. Звёздные карты: {}.\nИсследование планет: {}. Зонды и находки: {}.\nПереход к пиратам: {}. Сюжет пиратов: {}.\nШтраф за гибель: {}.{capsule}{prison}\nЧат партии: {}. Игроков: до {}.\n\
         Планетарные бои: {}{}. Аркадные бои: {}.\nУчастие: планетарные бои - {}, квесты - {}, аркада - {}.\n\
         Ответ в квестах: {}.",
        w(if p.private_treasury {
            "MvPersonal"
        } else {
            "MvShared"
        }),
        w(if p.private_storage {
            "MvStorePersonal"
        } else {
            "MvStoreShared"
        }),
        w(if p.private_maps {
            "MvMapsPersonal"
        } else {
            "MvMapsShared"
        }),
        w(if p.private_survey {
            "MvSurveyPersonal"
        } else {
            "MvSurveyRace"
        }),
        w(if p.private_probes {
            "MvProbesPersonal"
        } else {
            "MvProbesShared"
        }),
        w(if p.private_clan_side {
            "MvClanSideOwn"
        } else {
            "MvClanSideAll"
        }),
        w(if p.private_clan_story {
            "MvClanStoryOwn"
        } else {
            "MvClanStoryShared"
        }),
        w(&format!("MvDeath{penalty}")),
        w(if p.chat { "MvYes" } else { "MvNo" }),
        mv_proto::max_players(p.max_players),
        battle(p.battle_pvp.robot),
        if p.battle_pvp.robot_scale {
            format!(", награда {}", w("MvRewardScaled"))
        } else {
            String::new()
        },
        battle(p.battle_pvp.arcade),
        join(p.battle_pvp.robot_join),
        join(p.battle_pvp.quest_join),
        join(p.battle_pvp.arcade_join),
        w(if p.battle_pvp.quest_majority {
            "MvQVoteMajority"
        } else {
            "MvQVoteAll"
        }),
    )
}

/// Моды партии для карточки: имена папок по порядку; свой набор `mine` другой — что сделать для входа.
pub fn room_mods_line(mods: &[String], mine: Option<&[String]>) -> String {
    let name = |m: &String| m.rsplit(['\\', '/']).next().unwrap_or(m).to_string();
    let list = if mods.is_empty() {
        "без модов".to_string()
    } else {
        mods.iter().map(name).collect::<Vec<_>>().join(", ")
    };
    let norm = |s: &String| s.replace('/', "\\").to_lowercase();
    if same_mods(mods, mine) {
        format!("Моды: {list}.")
    } else {
        let missing = |a: &[String], b: &[String]| {
            let known: std::collections::HashSet<_> = b.iter().map(norm).collect();
            a.iter()
                .filter(|p| !known.contains(&norm(p)))
                .map(name)
                .collect::<Vec<_>>()
        };
        let mine = mine.unwrap_or_default();
        let add = missing(mods, mine);
        let extra = missing(mine, mods);
        let mut s = "У вас другой набор модов. M - выбрать вручную.".to_owned();
        if !add.is_empty() {
            s.push_str(&format!("\nВключить ({}): {}.", add.len(), add.join(", ")));
        }
        if !extra.is_empty() {
            s.push_str(&format!(
                "\nЛишние ({}): {}.",
                extra.len(),
                extra.join(", ")
            ));
        }
        s.push_str(&format!("\nПорядок сервера: {list}."));
        s
    }
}

/// Карточка партии `r` сервера `addr` для входа рейнджером `name` (длинного тире в шрифте экрана нет — дефис).
pub fn party_card(addr: &str, r: &HubRoom, name: &str) -> String {
    let mut s = format!("Партия: {}\nСутки: {}\n", r.title, r.day);
    if r.locked {
        s.push_str("Вход: по паролю\n");
    }
    if r.rangers.is_empty() {
        let who = if r.players.is_empty() {
            "никого - партия ждёт игроков".to_string()
        } else {
            r.players.join(", ")
        };
        s.push_str(&format!("В сети: {who}\n"));
    } else {
        let on = r.rangers.iter().filter(|x| x.online).count();
        s.push_str(&format!(
            "\nРейнджеры (в сети {on} из {}):\n",
            r.rangers.len()
        ));
        for x in &r.rangers {
            let mark = if x.online { " - в сети" } else { "" };
            s.push_str(&format!("  {}{mark}\n", x.name));
        }
    }
    if let Some(p) = &r.party {
        s.push('\n');
        s.push_str(&party_settings(p));
        s.push('\n');
    }
    s.push_str(&format!(
        "{}\n",
        room_mods_line(&r.mods, mv_data::install::current_choice().as_deref())
    ));
    let name = name.trim();
    let enter = if r.rangers.is_empty() {
        format!(
            "ВОЙТИ - рейнджером \"{name}\": если он есть в партии - сразу к нему, иначе - экран создания нового \
             рейнджера (там можно сменить имя и видны свободные рейнджеры партии)."
        )
    } else if r.rangers.iter().any(|x| x.name == name) {
        format!("ВОЙТИ - рейнджером \"{name}\": он есть в партии, вход сразу к нему.")
    } else {
        format!(
            "ВОЙТИ - рейнджером \"{name}\": его в партии нет - экран создания нового рейнджера (там можно сменить \
             имя и видны свободные рейнджеры партии)."
        )
    };
    s.push_str(&format!(
        "\n{enter}\n\nОБНОВИТЬ - список партий заново.\n\nСервер: {addr}."
    ));
    s
}

/// Портретов на картинке карточки не больше (сетка 4 × 4); остальные — только строками текста.
const PIC_FACES: usize = 16;
/// Портрет крупнее своего размера не растягивается больше чем во столько раз.
const PIC_SCALE_MAX: f32 = 1.5;
/// Портрет рейнджера не в сети — темнее во столько раз.
const OFFLINE_DIM: f32 = 0.4;

/// Картинка карточки ([`super::load_quest::PIC`]): портреты сеткой по порядку рейнджеров (`online` — в сети), каждый
/// по середине своей клетки, не крупнее [`PIC_SCALE_MAX`] своего размера; кто не в сети — темнее; правый верхний угол
/// срезан, как у картинки квеста. Портретов нет — `None`.
pub fn compose_faces(faces: &[(Rgba, bool)]) -> Option<Rgba> {
    use super::load_quest::{CUT, PIC};
    let faces = &faces[..faces.len().min(PIC_FACES)];
    if faces.is_empty() {
        return None;
    }
    let n = faces.len() as u32;
    let cols = (1..=n).find(|c| c * c >= n).unwrap_or(n);
    let rows = n.div_ceil(cols);
    let (cw, ch) = (PIC.0 / cols, PIC.1 / rows);
    let mut out = image::RgbaImage::new(PIC.0, PIC.1);
    for (i, (im, online)) in faces.iter().enumerate() {
        let Some(src) = image::RgbaImage::from_raw(im.w, im.h, im.px.clone()) else {
            continue;
        };
        if im.w == 0 || im.h == 0 {
            continue;
        }
        let k = (cw as f32 / im.w as f32)
            .min(ch as f32 / im.h as f32)
            .min(PIC_SCALE_MAX);
        let (w, h) = (
            ((im.w as f32 * k) as u32).max(1),
            ((im.h as f32 * k) as u32).max(1),
        );
        let mut face = image::imageops::resize(&src, w, h, image::imageops::FilterType::Triangle);
        if !online {
            for p in face.pixels_mut() {
                for c in &mut p.0[..3] {
                    *c = (f32::from(*c) * OFFLINE_DIM) as u8;
                }
            }
        }
        let i = i as u32;
        let x = (i % cols) * cw + (cw - w) / 2;
        let y = (i / cols) * ch + (ch - h) / 2;
        image::imageops::overlay(&mut out, &face, i64::from(x), i64::from(y));
    }
    for y in 0..CUT.min(PIC.1) {
        for x in (PIC.0 - CUT + y + 1).min(PIC.0)..PIC.0 {
            out.get_pixel_mut(x, y).0[3] = 0;
        }
    }
    Some(Rgba {
        w: PIC.0,
        h: PIC.1,
        px: out.into_raw(),
    })
}

/// Картинка карточки по рейнджерам партии: игровые портреты `Bm.Captain.2<раса><лицо>i` (чужое лицо — без портрета).
fn party_picture(res: &Res, rangers: &[HubRanger]) -> Option<Rgba> {
    let faces: Vec<(Rgba, bool)> = rangers
        .iter()
        .filter(|r| r.face >= 0)
        .take(PIC_FACES)
        .filter_map(|r| {
            let key = crate::profile::face_key(r.race.clamp(0, 4) as usize, r.face as usize);
            res.rgba(&key).map(|im| (im, r.online))
        })
        .collect();
    compose_faces(&faces)
}

#[derive(Default)]
struct Pilots {
    addr: String,
    names: Vec<String>,
    index: usize,
    /// Имя для «Нового рейнджера» ([`fresh_name`]).
    fresh: String,
    /// Имена самого игрока: прошлого входа и виджета. Рейнджер с другим именем — скорее всего, чужой.
    own: Vec<String>,
    /// Чужого рейнджера уже выбрали один раз: следующее «ВОЙТИ» сажает за него.
    sure: bool,
}
impl Pilots {
    /// Строка, выбранная сразу: рейнджер со своим именем, а нет его — «Новый рейнджер», не чужой.
    fn first(names: &[String], own: &[String]) -> usize {
        (own.iter())
            .find_map(|o| names.iter().position(|n| n == o))
            .unwrap_or(names.len())
    }

    fn select(&mut self, i: usize) {
        self.sure &= i == self.index;
        self.index = i;
    }

    /// Имя выбранного рейнджера, если он не свой и подтверждения ещё не было.
    fn stranger(&self) -> Option<&str> {
        (self.names.get(self.index))
            .filter(|n| !self.sure && !self.own.contains(n))
            .map(String::as_str)
    }

    fn pick(&self) -> Out {
        if let Some(p) = self.names.get(self.index) {
            Out::Direct {
                addr: self.addr.clone(),
                name: p.clone(),
            }
        } else {
            Out::Create {
                addr: self.addr.clone(),
                name: self.fresh.clone(),
            }
        }
    }
}
pub struct PartyLobby {
    lq: LoadQuest,
    panel: Option<NodeId>,
    nodes: Vec<(NodeId, NodeId)>,
    rows: Vec<Row>,
    hover: Option<usize>,
    /// Первая видимая строка.
    top: usize,
    /// К какой партии уже подвели список. Обновление той же партии сохраняет ручную прокрутку.
    shown_party: Option<u32>,
    /// Партии хаба; `None` — сервер не задан, вход по адресу.
    hub: Option<HubPick>,
    /// Ответ хаба с ошибкой (нет связи).
    hub_err: Option<String>,
    /// Текст карточки во время загрузки обновления и до перезапуска.
    update: Option<String>,
    addr: String,
    editing: bool,
    /// Имя рейнджера для входа.
    name: String,
    /// Выбранная при начале входа партия. Поздний список не меняет адресата пароля.
    entering: Option<(u32, String)>,
    /// Вход: адрес, имя, связь.
    probe: Option<(String, String, crate::net::Net)>,
    pilots: Option<Pilots>,
    pass: Option<Pass>,
    pub chat: LobbyChat,
    /// Почему вход не удался.
    fail: Option<String>,
    /// Установка игры — чьи моды на диске.
    game: Option<std::path::PathBuf>,
    /// Вход в эту партию, как только придёт список (меню перезапущено на её модах).
    rejoin: Option<u32>,
    /// Моды партии с этим номером качаются; строка хода в карточке.
    loading: Option<(u32, String)>,
    /// Партия, которую выбрать в первом же списке.
    show: Option<u32>,
    checking: bool,
    out: Option<Out>,
    last_click: Option<(u32, Instant)>,
    fetched: Instant,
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

fn caption(form: &mut Form, name: &str, text: &str) {
    if let Some(id) = form.find(name) {
        form.nodes[id].p.insert("CaptionText".into(), text.into());
    }
}

/// Почему недостающих модов партии не скачать: «не раздаёт» — только если список сервера получен.
fn no_offer(s: &State) -> String {
    match s {
        State::Failed(e) => format!(
            ". Есть ли они у сервера, узнать не вышло: {e}. Проверяем ещё раз - попробуйте через несколько секунд."
        ),
        State::Busy { .. } => {
            ". Сейчас качаются другие моды - дождитесь конца загрузки и попробуйте снова.".into()
        }
        State::Checking | State::Off => {
            ". Моды ещё сверяются с сервером - попробуйте через несколько секунд.".into()
        }
        State::Offered { .. } | State::Ready { .. } => ". Сервер их не раздаёт.".into(),
    }
}

fn update_card(state: selfupdate::State) -> Option<String> {
    if state == selfupdate::State::Installed {
        return Some("Новая версия Multiverse установлена. Нужен перезапуск.".into());
    }
    selfupdate::progress_line_for(state).map(|line| {
        format!(
            "Идёт {line}.\n\nКогда новая версия скачается, Multiverse перезапустится.\n\n\
             Esc - выйти в меню: загрузка продолжится."
        )
    })
}

impl PartyLobby {
    /// Лобби на форме `LoadQuest` (собранной владельцем меню): сервер — из настройки «Сервер мультиплеера».
    pub fn open(form: &mut Form, res: &mut Res, game: Option<&std::path::Path>) -> Self {
        let hub = crate::screens::settings::server().map(|a| HubPick::start(a, HubKind::Party));
        let mut s = Self::open_with(form, res, hub);
        s.game = game.map(Into::into);
        s.rejoin = REJOIN.lock().ok().and_then(|mut g| g.take());
        // Лобби закрывали, пока моды партии качались: загрузка снова на виду, вход продолжится сам.
        s.loading = modsync::fetching()
            .filter(|(a, _)| s.hub.as_ref().is_some_and(|h| h.addr == *a))
            .map(|(_, id)| (id, String::new()));
        s.show = s.loading.as_ref().map(|l| l.0);
        s
    }

    fn open_with(form: &mut Form, res: &mut Res, hub: Option<HubPick>) -> Self {
        let mut lq = LoadQuest::open(form, res, 0);
        lq.show_list(form, false);
        // Своя панель строк на месте списка квестов.
        let panel = form.find("PanelSlot").and_then(|slot| {
            let n = &form.nodes[slot];
            let parent = n.parent?;
            let r = Rect::new(n.pos.0, n.pos.1, n.size.0, n.size.1);
            let depth = n.depth;
            let id = form.add_child(parent, Kind::Panel, r, depth);
            form.nodes[id].name = "MvPartySlot".into();
            Some(id)
        });
        let (saved_addr, saved_name) = super::new_game::saved_join();
        let name = saved_name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| crate::profile::get().name);
        // Адрес последнего входа — только адрес хоста, не комната хаба.
        let addr = if saved_addr.contains('#') {
            String::new()
        } else {
            saved_addr
        };
        if let Some(id) = form.find("Caption") {
            form.nodes[id].text = vec![CAPTION.into()];
        }
        let chat = LobbyChat::new(form, res, panel, ROWS, &name, GREEN);
        let mut s = Self {
            lq,
            chat,
            pass: None,
            panel,
            nodes: Vec::new(),
            rows: Vec::new(),
            hover: None,
            top: 0,
            shown_party: None,
            editing: hub.is_none() && addr.trim().is_empty(),
            hub,
            hub_err: None,
            update: update_card(selfupdate::state()),
            addr,
            name,
            entering: None,
            probe: None,
            pilots: None,
            fail: None,
            game: None,
            rejoin: None,
            loading: None,
            show: None,
            checking: false,
            out: None,
            last_click: None,
            fetched: Instant::now(),
        };
        s.refresh(form, res);
        s
    }

    /// Моды качаются для другой партии, не для выбранной.
    fn loading_other(&self) -> bool {
        match (&self.loading, self.selected()) {
            (Some((id, _)), Some((_, r))) => r.id != *id,
            _ => false,
        }
    }

    /// Выбранная партия: номер в списке и она сама.
    fn selected(&self) -> Option<(usize, &HubRoom)> {
        let h = self.hub.as_ref()?;
        let i = h.sel()?;
        Some((i, h.rooms.get(i)?))
    }

    /// Что сделать с модами до входа в выбранную партию; `None` — можно входить.
    fn step(&self) -> Option<Step> {
        if self.pilots.is_some() || self.pass.is_some() {
            return None;
        }
        let (_, r) = self.selected()?;
        let game = self.game.as_ref()?;
        step_of(
            &r.mods,
            mv_data::install::current_choice().as_deref(),
            || modsync::have(game, &r.mods),
        )
    }

    /// Щелчок «ВКЛЮЧИТЬ МОДЫ», «СКАЧАТЬ МОДЫ»: `true` — вход подождёт модов.
    fn take_mods(&mut self) -> bool {
        let (Some(step), Some((_, r))) = (self.step(), self.selected()) else {
            return false;
        };
        let id = r.id;
        let hub = self.hub.as_ref().map_or(String::new(), |h| h.addr.clone());
        self.fail = None;
        let checking = modsync::state() == State::Checking;
        match step {
            Step::Use(mods) if !checking || mods.is_empty() => {
                self.leave_for_mods(id, Out::UseMods(mods))
            }
            Step::Download(mods, _) => {
                if modsync::download_set(mods, (hub, id)) {
                    println!("лобби партий: моды партии {id} качаются");
                    self.loading = Some((id, String::new()));
                } else {
                    self.fail = Some(match modsync::state() {
                        State::Busy { .. } => {
                            "другие моды ещё качаются - дождитесь конца загрузки".into()
                        }
                        _ => modsync::blocking(false).unwrap_or(
                            "моды сервера сейчас не скачать, попробуйте чуть позже".into(),
                        ),
                    });
                }
            }
            Step::Use(_) | Step::Lacks(_) if checking => {
                self.fail = Some(
                    "моды ещё сверяются с сервером - попробуйте через несколько секунд".into(),
                );
            }
            Step::Use(_) => {}
            Step::Lacks(l) => {
                let more = l.len().saturating_sub(5);
                let mut t = format!(
                    "на компьютере нет модов партии: {}",
                    l[..l.len() - more].join(", ")
                );
                if more > 0 {
                    t.push_str(&format!(" и ещё {more}"));
                }
                t.push_str(&no_offer(&modsync::state()));
                self.fail = Some(t);
                modsync::follow(Some(hub), true);
            }
        }
        true
    }

    fn leave_for_mods(&mut self, id: u32, out: Out) {
        if let Ok(mut g) = REJOIN.lock() {
            *g = Some(id);
        }
        self.out = Some(out);
    }

    /// Ход загрузки модов партии; `true` — карточку обновить.
    fn load_tick(&mut self) -> bool {
        let Some((id, shown)) = &mut self.loading else {
            return false;
        };
        let id = *id;
        match modsync::state() {
            State::Ready { fresh: true, .. } => {
                self.loading = None;
                self.leave_for_mods(id, Out::Fresh);
            }
            State::Failed(e) => {
                self.loading = None;
                self.fail = Some(format!("моды партии не скачались: {e}"));
            }
            State::Busy { .. } => {
                let line = modsync::progress_line().unwrap_or_default();
                if *shown == line {
                    return false;
                }
                *shown = line;
            }
            // Качать было нечего: кнопка снова покажет, что осталось сделать.
            _ => self.loading = None,
        }
        true
    }

    /// Строк на виду.
    fn visible(&self, form: &Form) -> usize {
        self.panel
            .map_or(10, |p| (form.nodes[p].size.1 / ROW_STEP).max(1) as usize)
    }

    /// Адрес входа: выбранная партия хаба или адрес хоста.
    fn target(&self) -> Option<String> {
        match &self.hub {
            Some(h) => self.selected().map(|(_, r)| format!("{}#{}", h.addr, r.id)),
            None => {
                let a = with_port(&self.addr);
                (!a.is_empty()).then_some(a)
            }
        }
    }

    /// Строки, кнопки и карточка — по состоянию.
    fn refresh(&mut self, form: &mut Form, res: &Res) {
        if self.probe.is_none() && self.pass.is_none() && self.pilots.is_none() {
            self.entering = None;
        }
        if self.last_click.is_some_and(|(id, _)| {
            self.selected().is_none_or(|(_, room)| room.id != id)
                || self.probe.is_some()
                || self.pass.is_some()
                || self.pilots.is_some()
        }) {
            self.last_click = None;
        }
        self.rows = if let Some(p) = &self.pilots {
            (0..=p.names.len()).map(Row::Pilot).collect()
        } else if let Some(p) = &self.pass {
            let title = match &self.entering {
                Some((_, title)) => format!("Партия: {title}"),
                None => format!("Хост: {}", p.addr),
            };
            vec![Row::Note(title), Row::Pass]
        } else {
            match &self.hub {
                None => vec![Row::Addr],
                Some(h) if h.rooms.is_empty() && h.busy() => {
                    vec![Row::Note("Список партий сервера...".into())]
                }
                Some(_) if self.outdated() => {
                    vec![Row::Note("Сервер новее вашей версии".into())]
                }
                Some(_) if self.hub_err.is_some() => vec![Row::Note("Нет связи с сервером".into())],
                Some(h) if h.rooms.is_empty() => vec![Row::Note("Партий на сервере нет".into())],
                Some(h) => (0..h.rooms.len()).map(Row::Party).collect(),
            }
        };
        let vis = self.visible(form);
        let party = self
            .selected()
            .filter(|_| self.pilots.is_none() && self.pass.is_none())
            .map(|(i, r)| (i, r.id));
        let changed = party.filter(|&(_, id)| self.shown_party != Some(id));
        self.shown_party = party.map(|(_, id)| id);
        if let Some(i) = self
            .pilots
            .as_ref()
            .map(|p| p.index)
            .or_else(|| changed.map(|(i, _)| i))
        {
            if i < self.top {
                self.top = i;
            } else if i >= self.top + vis {
                self.top = i + 1 - vis;
            }
        }
        self.top = self.top.min(self.rows.len().saturating_sub(vis));
        self.build_rows(form);
        let pic = match self.probe {
            None => self
                .selected()
                .and_then(|(_, r)| party_picture(res, &r.rangers)),
            Some(_) => None,
        };
        self.lq.set_picture(pic);
        let text = super::multiplayer::glyphs(&self.card());
        self.lq.card_text(form, &crate::forms::gaps(&text));
        caption(
            form,
            "ButStart",
            if let Some(p) = &self.pilots {
                if p.index < p.names.len() {
                    "ВОЙТИ"
                } else {
                    "СОЗДАТЬ"
                }
            } else {
                match self.step() {
                    None => "ВОЙТИ",
                    Some(Step::Use(m)) if m.is_empty() => "БЕЗ МОДОВ",
                    Some(Step::Use(_) | Step::Lacks(_)) => "ВКЛЮЧИТЬ МОДЫ",
                    Some(Step::Download(..)) => "СКАЧАТЬ МОДЫ",
                }
            },
        );
        caption(
            form,
            "ButCancel",
            if self.hub.is_some() && self.pilots.is_none() && self.pass.is_none() {
                "ОБНОВИТЬ"
            } else {
                "НАЗАД"
            },
        );
        let busy = self.probe.is_some() || self.loading.is_some();
        // Пока качаются моды одной партии, в другую можно войти, если свой набор ей подходит.
        let wait = busy && !(self.loading_other() && self.probe.is_none() && self.step().is_none());
        form.set_disabled("ButStart", wait || self.target().is_none());
        form.set_disabled("ButCancel", busy);
        form.relayout();
    }

    /// Сервер не дал списка, потому что он новее: поможет обновление.
    fn outdated(&self) -> bool {
        (self.hub_err.as_deref()).is_some_and(mv_proto::host_is_newer)
    }

    /// Текст карточки справа.
    fn card(&self) -> String {
        if let Some(text) = &self.update
            && !self.pilots.as_ref().is_some_and(|p| p.sure)
            && self.pass.is_none()
            && self.fail.is_none()
        {
            return text.clone();
        }
        if let Some(p) = &self.pilots {
            if p.sure
                && let Some(n) = p.names.get(p.index)
            {
                return format!(
                    "Рейнджер {n} - не ваше имя ({}). Скорее всего, за него играл другой человек: вы получите его \
                     корабль и деньги, а сам он, пока вы в игре, войти не сможет.\n\nВОЙТИ ещё раз - продолжить за него.\n\n\
                     Свой рейнджер - \"Новый рейнджер\" в конце списка.",
                    self.name
                );
            }
            return format!(
                "Ваше имя: {}\n\n{}\n\nВыберите свободного рейнджера или создайте нового. Занятые места скрыты.",
                self.name,
                p.names
                    .get(p.index)
                    .map_or("Новый рейнджер".into(), |n| format!(
                        "Продолжить за {n}"
                    ))
            );
        }
        let mut s = String::new();
        if let Some((addr, _, _)) = &self.probe {
            let what = match &self.entering {
                Some((_, title)) => format!("к партии \"{title}\""),
                _ => format!("к {addr}"),
            };
            return format!("Подключение {what}...\n\nEsc - отменить вход.");
        }
        if let Some(p) = &self.pass {
            let what = match &self.entering {
                Some((_, title)) => format!("\"{title}\""),
                None => p.addr.clone(),
            };
            if p.wrong {
                s.push_str("Пароль не подошёл.\n\n");
            }
            s.push_str(&format!(
                "Партия {what} закрыта паролем. Впишите его - пароль знает хозяин партии.\n\n\
                 ВОЙТИ или Enter - войти.\n\nНАЗАД или Esc - к списку."
            ));
            return s;
        }
        if let Some((_, line)) = &self.loading
            && !self.loading_other()
        {
            return format!(
                "{line}\n\nКогда моды партии скачаются, они включатся, меню перезапустится и вход продолжится сам.\n\n\
                 Esc - выйти в меню: загрузка дойдёт до конца, но в партию нужно будет войти самому."
            );
        }
        if let Some(e) = &self.fail {
            s.push_str(&format!("Войти не удалось: {e}\n\n"));
        }
        const THEN: &str =
            "меню перезапустится и вход продолжится сам. Ваш набор модов сменится на набор партии.";
        if let Some((id, line)) = &self.loading {
            let of = (self.hub.iter().flat_map(|h| &h.rooms))
                .find(|r| r.id == *id)
                .map_or(String::new(), |r| format!(" - для партии \"{}\"", r.title));
            s.push_str(&format!("{line}{of}.\n"));
            s.push_str(if self.step().is_none() {
                "В эту можно войти и сейчас: загрузка дойдёт до конца, но скачанные моды сами не включатся.\n\n"
            } else {
                "У этой партии свой набор модов: сменить его можно, когда загрузка кончится.\n\n"
            });
        }
        match self.step().filter(|_| self.loading.is_none()) {
            None => {}
            Some(Step::Use(m)) if m.is_empty() => s.push_str(&format!(
                "Партия идёт без модов, а у вас они включены.\nБЕЗ МОДОВ - моды отключатся, {THEN}\n\n"
            )),
            Some(Step::Download(_, n)) => s.push_str(&format!(
                "У партии свой набор модов.\nСКАЧАТЬ МОДЫ ({} МБ) - они скачаются и включатся, {THEN}\n\n",
                (n >> 20).max(1)
            )),
            Some(_) => s.push_str(&format!(
                "У партии свой набор модов.\nВКЛЮЧИТЬ МОДЫ - включить его: {THEN}\n\n"
            )),
        }
        match &self.hub {
            Some(h) => {
                if self.outdated() {
                    s.push_str(&format!(
                        "Сервер {} уже обновлён: с вашей версией Multiverse на него не войти.\n\n\
                         ОБНОВИТЬ - скачать новую версию.",
                        h.addr
                    ));
                } else if let Some(e) = &self.hub_err {
                    s.push_str(&format!(
                        "Сервер {} не ответил: {e}\n\nОБНОВИТЬ - попробовать снова. Сервер задаётся в настройках, \
                         вкладка \"Мультиплеер\".",
                        h.addr
                    ));
                } else if let Some((_, r)) = self.selected() {
                    let card = party_card(&h.addr, r, &self.name);
                    if self.step().is_none() {
                        s.push_str(&card);
                    } else {
                        // Кнопки «ВОЙТИ» пока нет — строки о ней тоже.
                        let rest = card.split("\n\n").filter(|p| !p.starts_with("ВОЙТИ"));
                        s.push_str(&rest.collect::<Vec<_>>().join("\n\n"));
                    }
                } else if h.busy() {
                    s.push_str(&format!("Список партий сервера {}...", h.addr));
                } else {
                    s.push_str(&format!(
                        "На сервере {} пока нет партий.\n\nСвою партию поднимает \"Создать\" или \"Загрузить\" \
                         главного меню - друзья войдут в неё отсюда.\n\nОБНОВИТЬ - список заново.",
                        h.addr
                    ));
                }
            }
            None => s.push_str(&format!(
                "Сервер мультиплеера в настройках не задан - вход по адресу хоста (адрес:порт, без порта - {PORT}).\n\n\
                 Щелчок по строке адреса - правка, Enter - войти.\n\nВОЙТИ - рейнджером \"{}\": если он есть в партии - \
                 сразу к нему, иначе - экран создания нового рейнджера.",
                self.name
            )),
        }
        s
    }

    fn build_rows(&mut self, form: &mut Form) {
        let Some(panel) = self.panel else {
            return;
        };
        form.clear_added_of(panel);
        self.nodes.clear();
        let vis = self.visible(form);
        let rows: Vec<Row> = self.rows.iter().skip(self.top).take(vis).cloned().collect();
        for (slot, row) in rows.into_iter().enumerate() {
            let (text, right, color) = match &row {
                Row::Party(i) => {
                    let r = &self.hub.as_ref().expect("строка партии — хаб").rooms[*i];
                    let (l, rt) = party_line(r);
                    (l, rt, COLOR)
                }
                Row::Pilot(k) => (
                    self.pilots
                        .as_ref()
                        .and_then(|p| p.names.get(*k))
                        .map_or("Новый рейнджер".into(), |n| {
                            format!("Продолжить за {n}")
                        }),
                    String::new(),
                    COLOR,
                ),
                Row::Addr => (
                    format!(
                        "Адрес хоста: {}{}",
                        self.addr,
                        if self.editing { "_" } else { "" }
                    ),
                    String::new(),
                    COLOR,
                ),
                Row::Pass => (
                    format!(
                        "Пароль партии: {}{}",
                        self.pass.as_ref().map_or("", |p| p.text.as_str()),
                        if self.chat.focus { "" } else { "_" }
                    ),
                    String::new(),
                    COLOR,
                ),
                Row::Note(t) => (t.clone(), String::new(), GREY),
            };
            let r = form.add_child(
                panel,
                Kind::Panel,
                Rect::new(0, ROW_STEP * slot as i32, ROW_W, ROW_H),
                1.0,
            );
            if let Row::Party(i) = row {
                form.nodes[r].name = format!("MvParty{i}");
            }
            let bg = form.add_child(r, Kind::Image, Rect::new(0, 0, ROW_W, ROW_H), 10.0);
            for (k, v) in [("KindX", "Left"), ("KindY", "Top")] {
                form.nodes[bg].p.insert(k.into(), v.into());
            }
            let text = super::multiplayer::glyphs(&text);
            let right = super::multiplayer::glyphs(&right);
            let lw = if right.is_empty() { ROW_W - 28 } else { 280 };
            label(
                form,
                r,
                &text,
                Rect::new(14, 0, lw, ROW_H),
                "Font.2Normal",
                color,
                "Left",
            );
            if !right.is_empty() {
                label(
                    form,
                    r,
                    &right,
                    Rect::new(ROW_W - 14 - 200, 0, 200, ROW_H),
                    "Font.2Normal",
                    color,
                    "Right",
                );
            }
            self.nodes.push((r, bg));
        }
        self.restyle(form);
    }

    fn clickable(&self, row: &Row) -> bool {
        match row {
            Row::Pilot(_) | Row::Party(_) => self.probe.is_none(),
            Row::Addr => self.probe.is_none(),
            Row::Pass | Row::Note(_) => false,
        }
    }

    fn restyle(&self, form: &mut Form) {
        let sel = self.selected().map(|(i, _)| i);
        for (slot, &(_, bg)) in self.nodes.iter().enumerate() {
            let n = self.top + slot;
            let row = &self.rows[n];
            let chosen = match row {
                Row::Pilot(i) => self.pilots.as_ref().is_some_and(|p| p.index == *i),
                Row::Party(i) => sel == Some(*i),
                Row::Addr => self.editing,
                Row::Pass => true,
                Row::Note(_) => false,
            };
            let key = super::load_quest::slot_key(
                !matches!(row, Row::Note(_)),
                chosen,
                self.hover == Some(n) && self.clickable(row),
                0,
            );
            form.nodes[bg].p.insert("Image".into(), format!("GI,{key}"));
        }
        form.relayout();
    }

    /// Строка под точкой (номер в `rows`).
    fn row_at(&self, form: &Form, x: i32, y: i32) -> Option<usize> {
        let p = &form.nodes[self.panel?];
        if !p.active || !p.clip.has(x, y) {
            return None;
        }
        let ly = y - p.rect.y;
        let slot = (ly / ROW_STEP) as usize;
        let n = self.top + slot;
        (ly >= 0 && ly % ROW_STEP < ROW_H && slot < self.nodes.len() && n < self.rows.len())
            .then_some(n)
    }

    fn refetch(&mut self, asked: bool) {
        if asked {
            selfupdate::ask_again();
        }
        if let Some(h) = self.hub.as_mut() {
            modsync::follow(Some(h.addr.clone()), asked);
            h.refetch();
            self.fetched = Instant::now();
        }
    }

    /// «ВОЙТИ»: подключение лобби к выбранной партии (адресу хоста).
    fn join(&mut self, form: &mut Form, res: &Res) {
        if self.probe.is_some() {
            return;
        }
        if self.loading.is_some() {
            if !self.loading_other() || self.step().is_some() {
                return;
            }
            self.loading = None;
            modsync::shelve();
        }
        if self.take_mods() {
            self.refresh(form, res);
            return;
        }
        // С паролем — туда же, где его спросили.
        let addr = match self.pass.take() {
            Some(p) if p.text.trim().is_empty() => {
                self.pass = Some(p);
                return;
            }
            Some(p) => {
                crate::net::remember_password(&p.addr, &p.text);
                Some(p.addr)
            }
            None => self.target(),
        };
        let Some(addr) = addr else {
            return;
        };
        self.editing = false;
        self.fail = None;
        let name = self.name.trim().to_string();
        let net = crate::net::start_probe(addr.clone(), name.clone());
        self.begin_probe(addr, name, net);
        self.refresh(form, res);
    }

    fn begin_probe(&mut self, addr: String, name: String, net: crate::net::Net) {
        if self.entering.is_none() {
            self.entering = self.selected().map(|(_, r)| (r.id, r.title.clone()));
        }
        self.probe = Some((addr, name, net));
    }

    /// Успешный ответ списка может прийти и до, и после запроса пароля.
    fn check_entry(&mut self) {
        let (Some((id, title)), Some(h)) = (&self.entering, &mut self.hub) else {
            return;
        };
        if let Some(i) = h.rooms.iter().position(|r| r.id == *id) {
            h.pick(i);
            return;
        }
        self.fail = Some(format!("партия «{title}» закрылась. Вход отменён."));
        self.entering = None;
        self.probe = None;
        self.pass = None;
        self.pilots = None;
        self.last_click = None;
    }

    /// Хост `addr` просит пароль: своя партия — сразу с паролем из настроек, иначе спросить игрока.
    fn need_password(&mut self, addr: &str, wrong: bool) -> bool {
        let own = self
            .entering
            .as_ref()
            .is_some_and(|(_, title)| title.trim() == self.name.trim());
        let mine = crate::screens::settings::party_password();
        if !wrong && own && !mine.is_empty() {
            crate::net::remember_password(addr, &mine);
            return true;
        }
        crate::net::remember_password(addr, "");
        self.pass = Some(Pass {
            addr: addr.to_string(),
            text: String::new(),
            wrong,
        });
        self.top = 0;
        self.hover = None;
        false
    }

    /// Кадр: ответ хаба на список, ответ хоста на вход, список сам заново.
    pub fn tick(&mut self, form: &mut Form, res: &mut Res, now: u64) -> Option<Out> {
        self.chat.tick(form);
        self.lq.sb_tick(form, now);
        let mut dirty = false;
        if let Some(r) = self.hub.as_mut().and_then(HubPick::poll) {
            self.hub_err = r.err();
            dirty = true;
            if self.hub_err.is_none()
                && let Some(id) = self.show.take()
                && let Some(h) = self.hub.as_mut()
                && let Some(i) = h.rooms.iter().position(|r| r.id == id)
            {
                h.pick(i);
            }
            if self.hub_err.is_none()
                && let Some(id) = self.rejoin.take()
                && let Some(h) = self.hub.as_mut()
            {
                match h.rooms.iter().position(|r| r.id == id) {
                    Some(i) => {
                        h.pick(i);
                        // Набор не встал (мод на диске оказался неполным) — второго перезапуска само лобби не просит.
                        if self.step().is_none() {
                            self.join(form, res);
                        }
                    }
                    None => self.fail = Some("партия уже закрылась".into()),
                }
            }
            if self.hub_err.is_none() {
                self.check_entry();
            }
        }
        dirty |= self.load_tick();
        let update = update_card(selfupdate::state());
        dirty |= update != self.update;
        self.update = update;
        if self.hub.as_ref().is_some_and(|h| !h.busy())
            && self.probe.is_none()
            && self.pilots.is_none()
            && self.pass.is_none()
            && self.fetched.elapsed() >= Duration::from_millis(AUTO_MS)
        {
            self.refetch(false);
        }
        let checking = modsync::state() == State::Checking;
        dirty |= self.checking && !checking;
        self.checking = checking;
        let mut out = None;
        if let Some((addr, name, net)) = self.probe.as_ref() {
            let (addr, name) = (addr.clone(), name.clone());
            let mut fail = None;
            let mut need = None;
            while let Ok(ev) = net.rx.try_recv() {
                match ev {
                    crate::net::NetEvent::Msg(m, _) => match *m {
                        mv_proto::ServerMsg::Waiting {
                            players,
                            free,
                            delta: false,
                            ..
                        } => {
                            let known = known_ranger(&name, &players, &free);
                            let own = crate::profile::get().name;
                            let fresh = fresh_name(&name, &own, &players, &free);
                            println!(
                                "лобби партий: {addr}, рейнджер «{name}» {}",
                                if known {
                                    "есть — вход"
                                } else {
                                    "новый — экран создания"
                                }
                            );
                            let mut names = free;
                            names.extend(
                                players.iter().filter(|p| !p.online).map(|p| p.name.clone()),
                            );
                            names.retain(|n| !players.iter().any(|p| p.online && p.name == *n));
                            names.sort();
                            names.dedup();
                            // Выбирать не из кого — сразу новый рейнджер.
                            if names.is_empty() {
                                out = Some(Out::Create {
                                    addr: addr.clone(),
                                    name: fresh,
                                });
                            } else {
                                let mine = vec![name.clone(), own];
                                self.pilots = Some(Pilots {
                                    addr: addr.clone(),
                                    index: Pilots::first(&names, &mine),
                                    names,
                                    fresh,
                                    own: mine,
                                    sure: false,
                                });
                                self.top = 0;
                                self.hover = None;
                                self.last_click = None;
                            }
                            break;
                        }
                        mv_proto::ServerMsg::Error(e) => fail = Some(e),
                        mv_proto::ServerMsg::PasswordNeeded { wrong } => {
                            need = Some(wrong);
                            break;
                        }
                        _ => {}
                    },
                    // Отказ сервера и обрыв следом приходят в одном кадре, когда хост далеко: причину
                    // отказа обрыв не затирает.
                    crate::net::NetEvent::Lost(e) => {
                        if fail.is_none() {
                            fail = Some(e);
                        }
                    }
                }
            }
            if let Some(wrong) = need {
                self.probe = None;
                println!("лобби партий: {addr} — нужен пароль");
                if self.need_password(&addr, wrong) {
                    let net = crate::net::start_probe(addr.clone(), name.clone());
                    self.probe = Some((addr, name, net));
                } else {
                    self.chat.blur(form);
                }
                dirty = true;
            } else if fail.is_some() || out.is_some() || self.pilots.is_some() {
                self.probe = None;
                self.fail = fail;
                dirty = true;
            }
        }
        if dirty {
            self.refresh(form, res);
        }
        out.or(self.out.take())
    }

    pub fn upload(&mut self, form: &mut Form, gfx: &mut Gfx) {
        self.lq.upload(form, gfx);
    }

    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        let h = self.row_at(form, x, y);
        if h != self.hover {
            self.hover = h;
            self.restyle(form);
        }
    }

    pub fn wheel(&mut self, form: &mut Form, lines: i32) {
        if self.chat.wheel(form, lines) {
            return;
        }
        if self.lq.card_wheel(form, lines) {
            return;
        }
        let vis = self.visible(form);
        let max = self.rows.len().saturating_sub(vis);
        let top = (self.top as i32 - lines).clamp(0, max as i32) as usize;
        if top != self.top {
            self.top = top;
            self.build_rows(form);
        }
    }

    fn click_party(&mut self, i: usize, now: Instant) -> bool {
        let Some(h) = self.hub.as_mut() else {
            return false;
        };
        let Some(id) = h.rooms.get(i).map(|r| r.id) else {
            return false;
        };
        h.pick(i);
        self.fail = None;
        let double = self.last_click.is_some_and(|(prev, at)| {
            prev == id && now.duration_since(at) < Duration::from_millis(DOUBLE_MS)
        });
        self.last_click = (!double).then_some((id, now));
        double
    }

    /// Нажатие (форма уже знает о нём): строка — сразу; двойной щелчок по партии — вход.
    pub fn mouse_down(&mut self, form: &mut Form, res: &mut Res) {
        let focused = self.chat.focus;
        let chat = self.chat.mouse_down(form);
        if self.pass.is_some() && focused != self.chat.focus {
            self.refresh(form, res);
        }
        if chat {
            return;
        }
        if self.lq.mouse_down(form) {
            return;
        }
        if form.hover.is_some() {
            return;
        }
        let (x, y) = form.mouse;
        let Some(n) = self.row_at(form, x, y) else {
            if self.editing {
                self.editing = false;
                self.refresh(form, res);
            }
            return;
        };
        let row = self.rows[n].clone();
        if !self.clickable(&row) {
            return;
        }
        match row {
            Row::Party(i) => {
                if self.click_party(i, Instant::now()) {
                    self.join(form, res);
                    return;
                }
            }
            Row::Pilot(i) => {
                if let Some(p) = &mut self.pilots {
                    p.select(i);
                }
            }
            Row::Addr => self.editing = true,
            Row::Pass | Row::Note(_) => {}
        }
        self.refresh(form, res);
    }

    /// Отпускание: кнопки формы.
    pub fn mouse_up(&mut self, form: &mut Form, res: &mut Res) -> Option<Out> {
        if self.lq.sb_up() {
            form.mouse_up();
            return None;
        }
        form.mouse_up();
        let mut out = None;
        for c in clicks(form) {
            out = out.or(self.button(form, res, &c));
        }
        out
    }

    /// Рейнджер выбран: за чужого — только со второго раза, после предупреждения в карточке.
    fn pick_pilot(&mut self, form: &mut Form, res: &Res) -> Option<Out> {
        let p = self.pilots.as_mut()?;
        if p.stranger().is_some() {
            p.sure = true;
            self.refresh(form, res);
            return None;
        }
        Some(p.pick())
    }

    fn button(&mut self, form: &mut Form, res: &mut Res, name: &str) -> Option<Out> {
        if self.pilots.is_some() {
            match name {
                "ButStart" => return self.pick_pilot(form, res),
                "ButCancel" | "ButClose" => {
                    self.pilots = None;
                    self.top = 0;
                    self.refresh(form, res);
                }
                _ => {}
            }
            return None;
        }
        if self.pass.is_some() && matches!(name, "ButCancel" | "ButClose") {
            self.pass = None;
            self.refresh(form, res);
            return None;
        }
        match name {
            "ButClose" => return Some(Out::Back),
            "ButStart" => self.join(form, res),
            "ButCancel" if self.hub.is_some() => {
                self.refetch(true);
                self.refresh(form, res);
            }
            "ButCancel" => return Some(Out::Back),
            _ => {}
        }
        None
    }

    /// Клавиши: правка адреса, стрелки — выбор, `Enter` — войти, `F5` — список заново, `Esc` — отмена входа или назад.
    pub fn key(
        &mut self,
        form: &mut Form,
        res: &mut Res,
        code: &str,
        text: &str,
        ctrl: bool,
    ) -> Option<Out> {
        if self.chat.key(form, code, text, ctrl) {
            if self.pass.is_some() && !self.chat.focus {
                self.refresh(form, res);
            }
            return None;
        }
        if let Some(p) = &mut self.pilots {
            match code {
                "Enter" | "NumpadEnter" => return self.pick_pilot(form, res),
                "Escape" => return self.button(form, res, "ButCancel"),
                "ArrowUp" => p.select(p.index.saturating_sub(1)),
                "ArrowDown" => p.select((p.index + 1).min(p.names.len())),
                _ => return None,
            }
            self.refresh(form, res);
            return None;
        }
        if self.probe.is_some() {
            if code == "Escape" {
                self.probe = None;
                self.refresh(form, res);
            }
            return None;
        }
        if let Some(p) = &mut self.pass {
            match code {
                "Backspace" => {
                    p.text.pop();
                }
                "Escape" => self.pass = None,
                "Enter" | "NumpadEnter" => {
                    self.join(form, res);
                    return None;
                }
                _ => {
                    let paste = (ctrl && code == "KeyV")
                        .then(crate::clipboard::get_text)
                        .flatten()
                        .map(|t| crate::clipboard::one_line(&t));
                    let text = match code {
                        "Space" => " ",
                        _ if ctrl => paste.as_deref().unwrap_or(""),
                        _ => text,
                    };
                    for ch in text.chars().filter(|c| !c.is_control()) {
                        if p.text.chars().count() < mv_proto::PASSWORD_MAX {
                            p.text.push(ch);
                        }
                    }
                }
            }
            self.refresh(form, res);
            return None;
        }
        if self.editing {
            match code {
                "Backspace" => {
                    self.addr.pop();
                }
                "Escape" => self.editing = false,
                "Enter" | "NumpadEnter" => {
                    self.join(form, res);
                    return None;
                }
                _ => super::hub_pick::edit_address(
                    &mut self.addr,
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
            "KeyM" => return Some(Out::Mods),
            "Escape" => return Some(Out::Back),
            "Enter" | "NumpadEnter" => self.join(form, res),
            "F5" => {
                self.refetch(true);
                self.refresh(form, res);
            }
            "ArrowUp" | "ArrowDown" | "PageUp" | "PageDown" | "Home" | "End" => {
                let vis = self.visible(form);
                if let Some(h) = self.hub.as_mut()
                    && !h.rooms.is_empty()
                {
                    let n = h.rooms.len();
                    let cur = h.sel().unwrap_or(0);
                    let to = match code {
                        "ArrowUp" => cur.saturating_sub(1),
                        "ArrowDown" => (cur + 1).min(n - 1),
                        "PageUp" => cur.saturating_sub(vis),
                        "PageDown" => (cur + vis).min(n - 1),
                        "Home" => 0,
                        _ => n - 1,
                    };
                    h.pick(to);
                    self.fail = None;
                    self.refresh(form, res);
                }
            }
            _ => {}
        }
        None
    }

    /// Состояние для журнала шагов.
    pub fn state(&self) -> String {
        let tail = if self.probe.is_some() {
            ", вход".to_string()
        } else if let Some(p) = &self.pass {
            format!(
                ", пароль партии{}",
                if p.wrong { " не подошёл" } else { "" }
            )
        } else if let Some(e) = &self.fail {
            format!(", не вошёл: {e}")
        } else {
            String::new()
        };
        match &self.hub {
            Some(h) => format!(
                "лобби партий: сервер {}, партий {}{}{}, рейнджер «{}»{tail}",
                h.addr,
                h.rooms.len(),
                if h.busy() { " (список…)" } else { "" },
                self.selected()
                    .map(|(i, r)| format!(", выбрана {} «{}» (#{})", i + 1, r.title, r.id))
                    .unwrap_or_default(),
                self.name
            ),
            None => format!(
                "лобби партий: адрес {}, рейнджер «{}»{tail}",
                self.addr, self.name
            ),
        }
    }
}
