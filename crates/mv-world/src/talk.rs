//! Разговор игрока на станции: один механизм для
//! разговора скрипта и обычного меню станции — реплика (текст) и ответы с действием.
//!
//! - **Вход** (`TalkOpen`, корабль пристыкован к станции): если станция — корабль группы скрипта с диалогом группы и
//!   игрок — игрок скриптов, исполняется код диалога; поставил реплику — с `SkipGreeting` сразу она, без него — приветствие станции и
//!   «Далее». Иначе — обычное меню станции.
//! - **Ответ** (`TalkAnswer`): ответ скрипта — код выбора, затем реплика `DChange` или особый ответ; «Пока» —
//!   взлёт.
//! - **Меню** собирает [`World::station_build`]: с приветствием — вход,
//!   `main`, `restart`; под текстом ответа — после разделов и ответов скрипта `exit`, `fastexit`, `continue`. Диалог
//!   группы и третий блок исполняются в обеих.
//!
//! Третий блок скриптов (перехваты и вставки) — [`third`] (станция и правительство); разделы станций — `menu`. Особые
//! ответы без `~`: `exit` и `continue` — без строки, сразу код ответа и меню станции под текстом;
//! `takeoff` — «- Пока»; переходы — «- » без текста; `block` и `snap` — пустая строка.

use crate::cmd::{Command, Reject};
use crate::flagship::bridge::Bridge;
use crate::model::*;
use crate::scripts::{
    DialogBuf, DialogChoice, default_script_player, flow::TalkCode, script_player,
};

pub(crate) mod bank;
pub mod cb;
pub(crate) mod chameleon;
pub mod construct;
pub mod improve;
mod invest;
mod market;
mod mc;
pub(crate) mod menu;
mod modern;
mod nation;
pub(crate) mod nodes;
mod pb_nodes;
pub mod plans;
mod probe;
pub(crate) mod program;
mod rc_win;
pub(crate) mod repair;
pub(crate) mod science;
mod side;
mod special;
pub mod third;
pub(crate) mod view;
mod war;
mod warop;
mod wb_fly;
mod wb_prog;

pub use bank::{DebtOffer, deposit_accrued};
pub use repair::RepairCost;

pub use nodes::NodOffer;

pub use invest::{PROJECTS, Project};

pub use chameleon::chameleon_kind;
pub use menu::Sec;
pub use nation::{FACE_EXIT, NationPick};

/// Виды станций 6…13.
pub const STATION_KINDS: [&str; 8] = ["RC", "PB", "WB", "SB", "BK", "MC", "CB", "UB"];

/// Особый ответ скрипта.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Special {
    /// Обычный ответ: код выбора и реплика `DChange`.
    Normal,
    /// `exit`: код выбора и меню станции; в режиме мостика — закрыть его, код выбора не исполняется.
    Exit,
    /// `main`: сразу меню станции.
    Main,
    /// `fastexit` (космос): закрыть окно без кода выбора.
    FastExit,
    /// `takeoff`: взлёт.
    TakeOff,
    /// `block`: серый ответ без действия.
    Block,
    /// `snap`: как обычный ответ (прокрутка текста сохраняется — дело клиента).
    Snap,
    /// Переход на экран (`hangar`, `goods`, `shop`, `exit_news`…): код выбора, конец разговора.
    Screen(String),
    /// `continue` (станция): то же, что `exit`, но мостик не закрывает.
    Continue,
}

/// Действие ответа.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Act {
    /// Ответ `answer` скрипта номер `script` в списке скриптов.
    Script {
        script: usize,
        answer: u32,
        special: Special,
    },
    /// «Далее» после приветствия — реплика `reply` скрипта.
    Reply { script: usize, reply: i32 },
    /// «Пока» меню станции — взлёт.
    TakeOff,
    /// Раздел меню станции ([`Sec`]).
    Section(Sec),
    /// Строка вставки третьего блока скриптов.
    Inject(Box<third::Inject>),
    /// Ответ мостика флагмана (`flagship::bridge`).
    Bridge(crate::flagship::bridge::Bridge),
}

impl Act {
    /// Ответ `snap` скрипта или вставки: у следующего списка ответов прокрутка прежняя.
    pub fn keeps_scroll(&self) -> bool {
        match self {
            Act::Script { special, .. } => *special == Special::Snap,
            Act::Inject(i) => i.keeps_scroll(),
            _ => false,
        }
    }
}

/// Строка-ответ: номер, подпись, серый, действие.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TalkLine {
    pub id: u32,
    pub text: String,
    pub blocked: bool,
    pub act: Act,
}

/// Разговор игрока на станции: станция, текст, ответы; `exit` — разговор кончился переходом (`takeoff`, `hangar`…),
/// клиент закрывает экран разговора и открывает этот.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StationTalk {
    pub station: ShipId,
    pub text: String,
    pub answers: Vec<TalkLine>,
    pub exit: Option<String>,
    /// Разговор скрипта в правительстве планеты: станции нет (`station` = 0).
    pub planet: Option<PlanetId>,
    /// Вставки третьего блока поверх правительства: строки — над его встроенными ответами,
    /// `text` — дописать к тексту окна ([`third::GovOverlay`]).
    pub overlay: Option<third::GovOverlay>,
    /// Какая по счёту привязка диалога к планете говорит: `exit` берёт следующую.
    #[serde(default)]
    pub bind: Option<usize>,
    /// Главное меню станции, а не разговор внутри него: чужая покупка его не задевает ([`World::talk_changed`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub menu: bool,
    /// Фон окна разговора вместо обычного.
    pub background: Option<String>,
    /// Перелёт с базой: ключ видео `FormRuins.WB.HyperJumpVideo`
    /// (`FormRuins.CB.HyperJumpVideo` у `CB`); с выходом `hyperjump`.
    pub video: Option<String>,
}

impl StationTalk {
    /// Разговор мостика флагмана: служебная станция, ответы или выход — мостика.
    pub fn is_bridge(&self) -> bool {
        self.planet.is_none()
            && (self.answers.iter().any(|l| matches!(l.act, Act::Bridge(_)))
                || matches!(self.exit.as_deref(), Some("bridge_exit" | "bridge_map")))
    }
}

/// Что станция предлагает всем сразу ([`World::station_offers`]).
#[derive(PartialEq)]
struct StationOffers {
    infos: Vec<crate::scripts::infos::CustomInfo>,
    probe: Option<u32>,
    bounty: [i64; 2],
    /// Снаряжение станции: номер, вес, цена, броня. Корпус и орудия базы улучшают моды (`ExpHullsBases`).
    gear: Vec<(u32, i32, i32, i32)>,
}

/// Начало окна, когда предложение станции перехватил другой игрок.
const TAKEN: &str = "Пока вы выбирали, здесь побывал другой рейнджер, и предложение изменилось.";
/// То же, когда предложение поменяли сами сутки (непрерывные ходы).
const AGED: &str = "Пока вы выбирали, прошло время, и предложение изменилось.";
/// То же, когда товара, который мод продаёт издалека, на месте уже меньше, чем выбрано.
const SOLD_OUT: &str = "Пока вы выбирали, товар раскупили: столько его там уже нет.";

/// Окно разговора: набор слов-ответов у каждого свой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Window {
    Station,
    Space,
    Gov,
}

/// Разбор `DAnswer`: слово до `~` без регистра (пробелы не срезаются), после — подпись. `main` —
/// только целой строкой; слово, которого у окна `win` нет, — обычный ответ со всей строкой.
pub(crate) fn special_of(text: &str, win: Window) -> (Special, Option<String>) {
    let (word, label) = match text.split_once('~') {
        Some((w, l)) => (w, Some(l.to_string())),
        None => (text, None),
    };
    let (space, gov) = (win == Window::Space, win == Window::Gov);
    let sp = match word.to_lowercase().as_str() {
        "main" if label.is_none() => Special::Main,
        // На станции и в правительстве `fastexit` — то же, что `exit`; без кода выбора — только в космосе.
        "fastexit" if space => Special::FastExit,
        "exit" | "fastexit" => Special::Exit,
        "continue" if win == Window::Station => Special::Continue,
        "takeoff" => Special::TakeOff,
        "block" => Special::Block,
        "snap" => Special::Snap,
        "restart" => Special::Screen("restart".into()),
        "exit_end" if !gov => Special::Screen("exit_end".into()),
        w @ ("hangar" | "goods" | "exit_news") if !space => Special::Screen(w.to_string()),
        w @ ("planet" | "shop") if gov => Special::Screen(w.to_string()),
        _ => return (Special::Normal, Some(text.to_string())),
    };
    (sp, label)
}

/// Выход реплики в правительстве: ответ `exit` без подписи — следующая привязка планеты, нет её —
/// обычное правительство под текстом реплики ([`World::gov_after`]). Клиенту не уходит.
const GOV_NEXT: &str = "gov_next";
/// Выход реплики в правительстве: ответ `main` — правительство заново «как при входе», но
/// под текстом реплики ([`World::gov_main`]). Клиенту не уходит.
const GOV_MAIN: &str = "gov_main";

pub(crate) const MENU_NEST: u8 = 3;

/// Привязка диалога к планете, поставившая реплику ([`World::bind_find`]): её номер среди привязок, скрипт, реплика,
/// `SkipGreeting`.
pub(crate) struct Bound {
    n: usize,
    script: usize,
    reply: i32,
    skip: bool,
}

/// Обычное правительство, в окне которого нового текста нет: клиент возвращается под прежний текст правительства.
fn gov_shown(mut t: StationTalk) -> StationTalk {
    if t.is_bare_text() {
        t.exit = Some("exit".into());
    }
    t
}

/// Ответ — меню станции у разговора без станции (в правительстве `station_menu` строить не из чего).
fn n_is_station_menu(t: &StationTalk, st: ShipId) -> bool {
    st == 0 && t.exit.is_none() && t.text.is_empty() && t.answers.is_empty()
}

/// Подстановки при чтении любой строки `Lang.dat`:
/// `<br>` — `\r\n`, `<ll>` — `\r\n`, пробел, `\r\n`, `<clr>` / `<clrEnd>` — жёлтый цвет.
pub fn prep_text(s: &str) -> String {
    mv_core::dialog::dialog_colors(s, "<color=255,240,100>")
        .replace("<br>", "\r\n")
        .replace("<ll>", "\r\n \r\n")
}

/// Ссылка-значок за именем корабля `k` в тексте разговора с игроком `me`: разметка
/// `<Object=id,23,17,0>`, только если `k` в звезде игрока; иначе пусто. Номер — id корабля (планета в нашем протоколе
/// — `−id − 1`).
pub fn ship_link(me: &crate::model::Ship, k: &crate::model::Ship) -> String {
    if k.star == me.star && !k.in_hyper() && !me.in_hyper() {
        format!("<Object={},23,17,0>", k.id)
    } else {
        String::new()
    }
}

/// Ссылка-значок за именем планеты `p` в тексте разговора с игроком `me`: номер `−id − 1`, только
/// если планета в звезде игрока.
pub fn planet_link(me: &crate::model::Ship, p: &crate::model::Planet) -> String {
    if p.star == me.star && !me.in_hyper() {
        format!("<Object={},23,17,0>", -i64::from(p.id) - 1)
    } else {
        String::new()
    }
}

impl crate::model::World {
    /// Ссылки-значки, которые написал код мода, — номерами
    /// протокола: корабль — id, планета — `−id − 1`. Объекта уже нет или он другого вида — разметка убрана. Свои номера
    /// движка меньше любой ссылки скрипта и остаются как есть.
    pub(crate) fn script_links(&self, text: &str) -> String {
        use crate::scripts::{REF_MASK, REF_PLANET, REF_SHIP};
        const TAG: &str = "<Object=";
        let mut parts = text.split(TAG);
        let mut out = parts.next().unwrap_or_default().to_string();
        for part in parts {
            let n = part.find([',', '>']).unwrap_or(part.len());
            let raw = part[..n].trim().parse::<u32>().unwrap_or(0);
            let id = raw & !REF_MASK;
            let own = match raw & REF_MASK {
                0 => {
                    out.push_str(TAG);
                    out.push_str(part);
                    continue;
                }
                REF_SHIP if self.ships.contains_key(&id) => i64::from(id),
                REF_PLANET if self.planets.contains_key(&id) => -i64::from(id) - 1,
                _ => {
                    out.push_str(part.split_once('>').map_or("", |(_, rest)| rest));
                    continue;
                }
            };
            out.push_str(&format!("{TAG}{own}{}", &part[n..]));
        }
        out
    }
}

/// Имя жёлтым.
pub fn yellow(s: &str) -> String {
    format!("<color=255,240,100>{s}</color>")
}

/// Числовая подстановка в реплике. На экране станции жёлтый станет синим.
fn number(value: impl std::fmt::Display) -> String {
    yellow(&value.to_string())
}

/// Звания игрока 0…7 — ключи `FormRuins.WB.<звание>`.
const RANKS: [&str; 8] = [
    "Rookie",
    "Cadet",
    "Pilot",
    "Wingman",
    "Leader",
    "Ace",
    "Commander",
    "Admiral",
];

impl World {
    /// Подложить тексты `Lang.dat` (путь → строка): `CT` скриптов и разговоры станций.
    pub fn attach_texts(&mut self, texts: std::collections::BTreeMap<String, String>) {
        self.ai.texts = std::sync::Arc::new(texts);
    }

    /// Текст `Lang.dat` по пути (многострочный — части `ключ:0`, `ключ:1`… через перевод строки); нет — сам путь.
    fn text(&self, key: &str) -> String {
        self.lines_opt(key).unwrap_or_else(|| key.to_string())
    }

    /// Команды разговора на станции; `None` — команда не отсюда.
    pub(crate) fn talk_command(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        cmd: &Command,
    ) -> Option<Result<(), Reject>> {
        Some(match cmd {
            Command::TalkOpen => {
                // Вход в разговор заново — экран корабля станции закрыт.
                if let Some(p) = self.players.get_mut(&player) {
                    p.ship_screen = None;
                }
                self.talk_open(player, sid)
            }
            Command::TalkAnswer { id } => {
                self.step_open(sid);
                let r = self.talk_answer(player, sid, *id);
                self.step_close();
                r
            }
            Command::ChangeNation { pick } => self.nation_command(player, sid, pick.as_ref()),
            Command::TalkClose => {
                self.close_bridge(sid);
                if let Some(p) = self.players.get_mut(&player) {
                    p.station = None;
                    p.ship_screen = None;
                }
                Ok(())
            }
            _ => return None,
        })
    }

    /// Что станция `st` предлагает всем: сведения о ней (в них моды держат товар: зонд `EvoSB`), зонд и гонорар партии
    /// за сбитых (`ShuBounty`).
    fn station_offers(&self, st: ShipId) -> Option<StationOffers> {
        let s = self.ships.get(&st)?;
        Some(StationOffers {
            infos: s.ai.infos.clone(),
            probe: s.ai.probe_offer.as_ref().map(|p| p.id),
            bounty: self.party_bounty(),
            gear: (s.gear.equipment.iter())
                .map(|i| (i.id, i.size, i.price, i.armor))
                .collect(),
        })
    }

    /// Гонорар за пиратов и за военных у `ShuBounty`: счёт один на партию, забирает первый.
    fn party_bounty(&self) -> [i64; 2] {
        let rec = (self.ai.scripts.scripts.iter()).find(|r| r.file == "Script.Mod_ShuBounty");
        ["PirateBounty", "WarriorBounty"].map(|n| {
            rec.and_then(|r| r.init_vars.iter().find(|v| v.name == n))
                .map_or(0, |v| v.value.as_i64())
        })
    }

    fn talk_changed(&mut self, player: PlayerId, st: ShipId, menu: bool) {
        let there = (self.players.iter()).filter(|(id, p)| {
            **id != player
                && (p.station.as_ref()).is_some_and(|t| {
                    t.planet.is_none()
                        && t.exit.is_none()
                        && (menu || t.station == st && !t.menu)
                        && self
                            .ships
                            .get(&p.ship)
                            .is_some_and(|s| s.docked == Some(t.station))
                })
        });
        let there: Vec<PlayerId> = there.map(|(id, _)| *id).collect();
        self.talk_stale.extend(there);
    }

    /// Разговор заново, когда предложение перехватил другой: раздел зондов — сразу с новым зондом, прочее — меню станции.
    fn talk_anew(&mut self, sid: ShipId, st: ShipId, act: &Act, why: &str) -> StationTalk {
        let probe = matches!(act, Act::Section(Sec::ProbeYes));
        self.script_flow.ruled = false;
        let mut t = (probe.then(|| self.section(sid, st, Sec::Probe)).flatten())
            .unwrap_or_else(|| self.station_build(sid, st, None));
        t = self.section_ruled(t);
        t.text = format!("{why}\r\n{}", t.text);
        t
    }

    /// Показанное в строке покупки уже другое — другой игрок успел раньше: покупки
    /// нет, раздел `sec` — заново, по нынешним условиям.
    fn section_taken(&mut self, sid: ShipId, st: ShipId, sec: Sec) -> StationTalk {
        let mut t =
            (self.section(sid, st, sec)).unwrap_or_else(|| self.station_build(sid, st, None));
        t = self.section_ruled(t);
        t.text = format!("{TAKEN}\r\n{}", t.text);
        t
    }

    pub(crate) fn set_talk(&mut self, player: PlayerId, mut talk: StationTalk) {
        self.talk_stale.remove(&player);
        self.talk_dirty.remove(&player);
        self.talk_aged.remove(&player);
        // Реплики скриптов на двойнике мостика — на фоне мостика.
        if talk.background.is_none()
            && let Some(sid) = self.players.get(&player).map(|p| p.ship)
            && self.is_bridge_twin(sid, talk.station)
        {
            talk.background = self.bridge_background(sid);
        }
        if let Some(p) = self.players.get_mut(&player) {
            p.station = Some(talk);
        }
    }

    fn talk_open(&mut self, player: PlayerId, sid: ShipId) -> Result<(), Reject> {
        // Вошедший пристыкованным просит разговор станции, а у него открыт мостик: он и остаётся. Режим без разговора —
        // след прерванного выхода: иначе «конец хода» с него пуст.
        if self.bridge_mode(sid) > 0 {
            if self.bridge_shown(sid) {
                return Ok(());
            }
            self.close_bridge(sid);
        }
        self.page_over(sid);
        let st = self
            .ships
            .get(&sid)
            .and_then(|s| s.docked)
            .filter(|d| self.ships.get(d).is_some_and(Ship::is_station))
            .ok_or(Reject::NotDocked)?;
        // Разговор станции — вход 0, до выбора реплик этого игрока.
        // Сам вход на PB не заводит заново вступление в клан.
        let skip = (self.station_kind(st) == "PB").then_some("PC_part0");
        self.first_visit_launch(sid, skip);
        self.clan_story();
        // «Разговор после хода» 1 — одноразовый: вход в разговор станции его сбрасывает, и поставленный скриптами входа.
        self.goto_gov_shown(sid);
        let talk = self.station_build(sid, st, None);
        self.set_talk(player, talk);
        Ok(())
    }

    /// Экран разговора (станции или правительства) открыт: «разговор после хода» 1 → 0.
    pub(crate) fn goto_gov_shown(&mut self, sid: ShipId) {
        if let Some(s) = self.ships.get_mut(&sid)
            && s.ai.goto_gov == 1
        {
            s.ai.goto_gov = 0;
        }
    }

    fn talk_locked(&self, sid: ShipId) -> bool {
        self.ships.get(&sid).is_some_and(|s| s.ai.goto_gov >= 2)
    }

    /// Главное меню станции: `keep` —
    /// `None` с приветствием и его действиями (вход, `main`, «вопросов нет»), иначе под текстом ответа — без замены
    /// приветствия и текстов вставок. По порядку: разговор центра рейнджеров после победы; диалог группы станции (игроку
    /// скриптов) — реплика под «Далее» или сразу; третий блок и строки станции.
    pub(crate) fn station_build(
        &mut self,
        sid: ShipId,
        st: ShipId,
        keep: Option<String>,
    ) -> StationTalk {
        self.talk_nest += 1;
        let t = self.station_build_in(sid, st, keep);
        self.talk_nest -= 1;
        t
    }

    fn station_build_in(&mut self, sid: ShipId, st: ShipId, keep: Option<String>) -> StationTalk {
        let free = self.talk_nest <= MENU_NEST;
        let twin = self.is_bridge_twin(sid, st);
        // Сборка главного меню: прежние правила `AddDialogBlock` сняты.
        self.blocks_clear(sid);
        let mut said = None;
        if !twin {
            // «Далее» победного разговора ведёт в то же меню — следующая серия или приветствие.
            if self.station_kind(st) == "RC"
                && let Some(win) = self.series_greeting(sid, st)
            {
                return win;
            }
            // Кому: только игроку скриптов партии — при возврате из строки мода `Player()` на время
            // её кода — нажавший, а диалога группы и у него быть не должно, как при входе.
            let guest = default_script_player(self) != Some(sid);
            if free
                && let Some((i, code)) = self.group_dialog(st)
                && (!guest || self.ai.scripts.scripts[i].owner == sid)
                && self.script_heard(i, sid, guest)
            {
                let buf = self
                    .run_block(i, &code, st, Some(DialogBuf::default()))
                    .unwrap_or_default();
                said = (buf.reply >= 0).then_some((i, buf.reply, buf.skip));
            }
        }
        // Приветствие строится, даже если реплика поставлена: его действия с миром случаются и тогда.
        let kept = keep.is_some();
        let mut base = if twin {
            // Двойник мостика: приветствие и ответы режима вместо меню станции, дальше — тот же третий блок.
            self.bridge_talk(sid, crate::flagship::bridge::Bridge::Main)
        } else if kept {
            StationTalk {
                station: st,
                answers: self.section_lines(sid, st),
                ..StationTalk::default()
            }
        } else {
            self.station_greet(sid, st)
        };
        if let Some(t) = keep {
            base.text = t;
        }
        match said {
            Some((i, reply, true)) => self.script_reply(sid, i, st, reply),
            Some((script, reply, false)) => {
                base.answers = vec![TalkLine {
                    id: 0,
                    text: format!("- {}", self.text("FormRuins.I_Continue")),
                    blocked: false,
                    act: Act::Reply { script, reply },
                }];
                self.block_lines(&mut base.answers);
                base
            }
            None => StationTalk {
                menu: true,
                ..self.station_third(sid, st, base, kept, free)
            },
        }
    }

    /// Приветствие с действиями: пересчёт мест рейтинга у центра рейнджеров, повышение на военной базе — и строки станции.
    fn station_greet(&mut self, sid: ShipId, st: ShipId) -> StationTalk {
        if self.station_kind(st) == "RC" {
            self.recount_rating();
        }
        let promoted = self.wb_promote(sid, st);
        // Звание коалиции 7 на военной базе — `COMMANDOR`.
        if promoted.is_some() && self.ships.get(&sid).is_some_and(|s| s.ai.rank >= 7) {
            self.ach_once(sid, "COMMANDOR");
        }
        self.station_menu_with(sid, st, promoted.as_deref())
    }

    /// Привязки диалогов к планете `pid` с номера `from`: по скриптам в порядке
    /// списка, внутри по звёздам скрипта; диалоги исполняются по очереди до первого, поставившего реплику. Скрипты самой
    /// игры — только игроку скриптов, гостю — привязки модов ([`Self::as_speaker`]). Саму реплику показывает [`Self::bind_show`] — между ними сдаётся готовое задание.
    pub(crate) fn bind_find(&mut self, sid: ShipId, pid: PlanetId, from: usize) -> Option<Bound> {
        self.as_speaker(sid, |w, mods| w.bind_find_by(sid, pid, from, mods))
    }

    fn bind_find_by(
        &mut self,
        sid: ShipId,
        pid: PlanetId,
        from: usize,
        mods_only: bool,
    ) -> Option<Bound> {
        // Сборка правительства с начала: прежние правила `AddDialogBlock` сняты.
        if from == 0 {
            self.blocks_clear(sid);
        }
        if script_player(self) != Some(sid) {
            return None;
        }
        let mut binds = Vec::new();
        for (i, rec) in self.ai.scripts.scripts.iter().enumerate() {
            let Some(code) = self.script_code.get(&rec.file) else {
                continue;
            };
            if !self.script_heard(i, sid, mods_only) {
                continue;
            }
            for (k, sr) in rec.stars.iter().enumerate() {
                let Some(sf) = code.file.stars.get(k) else {
                    continue;
                };
                for (j, (_, p)) in sr.planets.iter().enumerate() {
                    let name = sf.planets.get(j).map_or("", |x| x.text.as_str());
                    if *p != pid || name.is_empty() {
                        continue;
                    }
                    if let Some(d) = code
                        .file
                        .dialogs
                        .iter()
                        .position(|d| d.name.eq_ignore_ascii_case(name))
                        && let Some(c) = code.dialogs.get(d)
                    {
                        binds.push((i, c.clone()));
                    }
                }
            }
        }
        for (n, (i, code)) in binds.into_iter().enumerate().skip(from) {
            let buf = self
                .run_block(i, &code, 0, Some(DialogBuf::default()))
                .unwrap_or_default();
            if buf.reply >= 0 {
                return Some(Bound {
                    n,
                    script: i,
                    reply: buf.reply,
                    skip: buf.skip,
                });
            }
        }
        None
    }

    /// Разговор привязки `b` планеты `pid` под текстом окна `text` (пусто — текст правительства): со `SkipGreeting` —
    /// сразу реплика, её текст — новый текст окна; без него и после ответа `exit` прежней привязки (`next`) — «Далее».
    pub(crate) fn bind_show(
        &mut self,
        sid: ShipId,
        pid: PlanetId,
        b: Bound,
        next: bool,
        text: String,
    ) -> StationTalk {
        let mut talk = if b.skip && !next {
            let mut t = self.as_speaker(sid, |w, _| w.script_reply(sid, b.script, 0, b.reply));
            if t.text.is_empty() {
                t.text = text;
            }
            match t.exit.as_deref() {
                Some(GOV_NEXT) => return self.gov_after(sid, pid, t.text, b.n + 1, None),
                Some(GOV_MAIN) => return self.gov_main(sid, pid, t),
                _ => t,
            }
        } else {
            StationTalk {
                text,
                answers: vec![TalkLine {
                    id: 0,
                    text: format!("- {}", self.text("FormGov.I_Continue")),
                    blocked: false,
                    act: Act::Reply {
                        script: b.script,
                        reply: b.reply,
                    },
                }],
                ..StationTalk::default()
            }
        };
        if !b.skip || next {
            self.block_lines(&mut talk.answers);
        }
        talk.planet = Some(pid);
        talk.bind = Some(b.n);
        talk
    }

    /// Разговор скрипта в правительстве кончился ответом `exit`: привязки планеты с номера `from`,
    /// нет их — сборка меню с начала ([`Self::gov_again`]).
    pub(crate) fn gov_after(
        &mut self,
        sid: ShipId,
        pid: PlanetId,
        text: String,
        from: usize,
        left: Option<&(usize, i32, String)>,
    ) -> StationTalk {
        if let Some(b) = self.bind_find(sid, pid, from) {
            return self.bind_show(sid, pid, b, true, text);
        }
        self.gov_again(sid, pid, text, left)
    }

    /// Реплика скрипта, сказанная игроку корабля `sid` в правительстве последней ([`Player::gov_said`]).
    fn gov_said(&self, sid: ShipId) -> Option<&(usize, i32, String)> {
        (self.players.values().find(|p| p.ship == sid))?
            .gov_said
            .as_ref()
    }

    /// Полная сборка правительства «с сохранением текста»: привязки планеты с первой, сдача готового задания, третий блок. `text` — текст окна (пусто — прежний
    /// текст правительства), текст сдачи его заменяет, а реплика, сказанная после сдачи, — и его. `left` — реплика
    /// ([`Player::gov_said`]), из которой вышли: перехват, который тут же ставит её снова, запер бы игрока в разговоре — его
    /// пропускаем.
    fn gov_again(
        &mut self,
        sid: ShipId,
        pid: PlanetId,
        text: String,
        left: Option<&(usize, i32, String)>,
    ) -> StationTalk {
        self.talk_nest += 1;
        let free = self.talk_nest <= MENU_NEST;
        let bound = if free {
            self.bind_find(sid, pid, 0)
        } else {
            None
        };
        let text = if self.gov_hand(sid, pid) {
            String::new()
        } else {
            text
        };
        let t = match bound {
            Some(b) => self.bind_show(sid, pid, b, false, text),
            None => {
                let mut t = self.gov_menu3(sid, pid, true, free, &text);
                // Без вставок ответила реплика перехвата — она и записана последней.
                if t.overlay.is_none() && left.is_some() && self.gov_said(sid) == left {
                    t = self.gov_menu3(sid, pid, true, false, &text);
                }
                gov_shown(t)
            }
        };
        self.talk_nest -= 1;
        t
    }

    /// Ответ `main` реплики `said` в правительстве: сборка с начала —
    /// привязки планеты, сдача задания, перехваты, вставки; приветствия нет, замена и тексты вставок ложатся на текст
    /// реплики (или сдачи). Прочие ответы реплики — над строками вставок.
    pub(crate) fn gov_main(
        &mut self,
        sid: ShipId,
        pid: PlanetId,
        mut said: StationTalk,
    ) -> StationTalk {
        self.talk_nest += 1;
        let free = self.talk_nest <= MENU_NEST;
        let bound = if free {
            self.bind_find(sid, pid, 0)
        } else {
            None
        };
        if self.gov_hand(sid, pid) {
            said.text.clear();
        }
        let t = match bound {
            Some(b) => self.bind_show(sid, pid, b, false, said.text),
            None => {
                let mut t = self.gov_menu3(sid, pid, false, free, &said.text);
                if t.overlay.is_some() {
                    let mut answers = said.answers;
                    answers.append(&mut t.answers);
                    for (k, l) in answers.iter_mut().enumerate() {
                        l.id = k as u32;
                    }
                    t.answers = answers;
                    t = gov_shown(t);
                }
                t
            }
        };
        self.talk_nest -= 1;
        t
    }

    /// Скрипт и код диалога группы станции `st`.
    fn group_dialog(&self, st: ShipId) -> Option<(usize, Vec<mv_script::lang::Stmt>)> {
        let (i, g) = self
            .ai
            .scripts
            .scripts
            .iter()
            .enumerate()
            .find_map(|(i, r)| r.ships.iter().find(|s| s.ship == st).map(|s| (i, s.group)))?;
        let code = self.script_code.get(&self.ai.scripts.scripts[i].file)?;
        let name = &code.file.groups.get(usize::try_from(g).ok()?)?.text;
        if name.is_empty() {
            return None;
        }
        let d = code
            .file
            .dialogs
            .iter()
            .position(|d| d.name.eq_ignore_ascii_case(name))?;
        Some((i, code.dialogs.get(d)?.clone()))
    }

    /// Код выбора ответа `answer` скрипта номер `script`.
    pub(crate) fn run_choose(&mut self, script: usize, st: ShipId, answer: u32) -> DialogBuf {
        let file = self.ai.scripts.scripts.get(script).map(|r| r.file.clone());
        let code = file
            .and_then(|f| self.script_code.get(&f).cloned())
            .and_then(|c| c.answer_choose.get(answer as usize).cloned())
            .unwrap_or_default();
        self.run_block(script, &code, st, Some(DialogBuf::default()))
            .unwrap_or_default()
    }

    /// Реплика `n` скрипта номер `i`: её код пишет текст и ответы. Ответ `exit` / `fastexit` /
    /// `continue` без подписи не показывается: его код выбора исполняется сразу, под текстом реплики —
    /// меню станции; `main` — сразу меню с приветствием.
    fn script_reply(&mut self, sid: ShipId, i: usize, st: ShipId, n: i32) -> StationTalk {
        let file = self.ai.scripts.scripts.get(i).map(|r| r.file.clone());
        let code = file
            .and_then(|f| self.script_code.get(&f).cloned())
            .and_then(|c| c.replies.get(usize::try_from(n).ok()?).cloned());
        let Some(code) = code else {
            self.script_log.push(format!("разговор: нет реплики {n}"));
            return StationTalk {
                station: st,
                ..StationTalk::default()
            };
        };
        let start = DialogBuf {
            reply: n,
            ..DialogBuf::default()
        };
        let buf = self
            .run_block(i, &code, st, Some(start))
            .unwrap_or_default();
        let win = if st == 0 {
            Window::Gov
        } else {
            Window::Station
        };
        self.script_flow.ruled = true;
        let mut answers: Vec<TalkLine> = Vec::new();
        let mut exits = Vec::new();
        let mut main = false;
        for (choice, rules) in buf.answers.into_iter().zip(buf.rules) {
            let id = answers.len() as u32;
            let mut line = match choice {
                DialogChoice::Answer(k, text) => match special_of(&text, win) {
                    // В режиме мостика `exit` закрывает его сразу.
                    (Special::Exit, None) if self.is_bridge_twin(sid, st) => {
                        return self.bridge_answer(sid, Bridge::Exit);
                    }
                    (Special::Exit | Special::Continue, None) => {
                        exits.push(k);
                        continue;
                    }
                    (Special::Main, _) => {
                        main = true;
                        continue;
                    }
                    _ => self.script_line(i, id, k, &text, win),
                },
                DialogChoice::Inject(inj) => inj.talk_line(id),
            };
            // Строка — под правилами `AddDialogBlock`, которые стояли, когда код её добавил:
            // ExpPilotBridge, пустой склад.
            match third::block_mode(&rules, &line.text) {
                2.. => continue,
                1 => line.blocked = true,
                _ => {}
            }
            answers.push(line);
        }
        // В правительстве (станции нет) `exit` код выбора не исполняет, меню собирает вызывающий.
        if st == 0 {
            if let Some(p) = self.players.values_mut().find(|p| p.ship == sid) {
                p.gov_said = Some((i, n, buf.text.clone()));
            }
            let exit = if main {
                Some(GOV_MAIN.to_string())
            } else {
                (!exits.is_empty() && answers.is_empty()).then(|| GOV_NEXT.to_string())
            };
            return StationTalk {
                text: buf.text,
                answers,
                exit,
                ..StationTalk::default()
            };
        }
        if main || !exits.is_empty() {
            for k in exits {
                self.run_choose(i, st, k);
            }
            // `exit` — меню под текстом реплики, `main` — как при входе, с приветствием.
            let keep = (!main).then_some(buf.text);
            let mut menu = self.station_build(sid, st, keep);
            answers.append(&mut menu.answers);
            for (k, l) in answers.iter_mut().enumerate() {
                l.id = k as u32;
            }
            return StationTalk { answers, ..menu };
        }
        StationTalk {
            station: st,
            text: buf.text,
            answers,
            ..StationTalk::default()
        }
    }

    /// Строка-ответ скрипта: подпись (особые — после `~` или по умолчанию), серый у `block`.
    fn script_line(
        &self,
        script: usize,
        id: u32,
        answer: u32,
        text: &str,
        win: Window,
    ) -> TalkLine {
        let (special, label) = special_of(text, win);
        // Подписи без `~`: `takeoff` — «- Пока», переходы — «- » без текста, `block` и `snap` —
        // пустая строка без «- ».
        let text = match (label, &special) {
            (Some(l), _) => format!("- {}", prep_text(&l)),
            (None, Special::TakeOff) => format!("- {}", self.text("FormRuins.I_TakeOff")),
            (None, Special::Block | Special::Snap) => String::new(),
            (None, _) => "- ".to_string(),
        };
        TalkLine {
            id,
            text,
            blocked: special == Special::Block,
            act: Act::Script {
                script,
                answer,
                special,
            },
        }
    }

    /// Звук ответа станции (`Sound.*`) — игроку корабля `sid`; уходит клиенту с этим ответом (протокол 115).
    pub(crate) fn station_sound(&mut self, sid: ShipId, key: &str) {
        if let Some(p) = self.players.values_mut().find(|p| p.ship == sid) {
            p.talk_sound = Some(key.to_string());
        }
    }

    /// Разговор станции и правительства — только на месте: корабль улетел — разговора больше нет.
    pub(crate) fn talk_here(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        t: &StationTalk,
    ) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let here = match t.planet {
            Some(p) => s.planet == Some(p),
            None => {
                s.docked == Some(t.station) || t.is_bridge() || self.is_bridge_twin(sid, t.station)
            }
        };
        if here {
            return Ok(());
        }
        if let Some(p) = self.players.get_mut(&player) {
            p.station = None;
        }
        Err(Reject::NoTalk)
    }

    fn talk_answer(&mut self, player: PlayerId, sid: ShipId, id: u32) -> Result<(), Reject> {
        if let Some(p) = self.players.get_mut(&player) {
            p.talk_sound = None;
            p.talk_handed = false;
        }
        let talk = self
            .players
            .get(&player)
            .and_then(|p| p.station.clone())
            .filter(|t| t.exit.is_none() || t.overlay.is_some())
            .ok_or(Reject::NoTalk)?;
        if talk.planet.is_some()
            || !self
                .ships
                .get(&sid)
                .is_some_and(|s| s.docked == Some(talk.station))
        {
            self.talk_stale.remove(&player);
        }
        self.talk_here(player, sid, &talk)?;
        let line = talk
            .answers
            .iter()
            .find(|l| l.id == id)
            .cloned()
            .ok_or(Reject::NoAnswer)?;
        if line.blocked {
            return Ok(());
        }
        self.view_restore(sid);
        let st = talk.station;
        let planet = talk.planet;
        let taken = self.talk_stale.remove(&player)
            || (planet.is_none()
                && (self.mod_offer_changed(sid, st, &line.act)
                    || self.talk_outdated(self.talk_dirty.get(&player), &line.act)));
        let aged = !taken
            && planet.is_none()
            && self.talk_outdated(self.talk_aged.get(&player), &line.act);
        if (taken || aged)
            && (matches!(
                line.act,
                Act::Section(Sec::ProbeYes)
                    | Act::Inject(_)
                    | Act::Script {
                        special: Special::Normal | Special::Snap | Special::Screen(_),
                        ..
                    }
            ) || (st != 0
                && matches!(
                    line.act,
                    Act::Script {
                        special: Special::Continue | Special::TakeOff,
                        ..
                    }
                )
                || st != 0
                    && !self.is_bridge_twin(sid, st)
                    && matches!(
                        line.act,
                        Act::Script {
                            special: Special::Exit,
                            ..
                        }
                    )))
        {
            if aged {
                self.step_drop();
            }
            let why = if aged { AGED } else { TAKEN };
            let next = self.talk_anew(sid, st, &line.act, why);
            self.set_talk(player, next);
            return Ok(());
        }
        if matches!(
            line.act,
            Act::TakeOff
                | Act::Script {
                    special: Special::TakeOff,
                    ..
                }
        ) {
            self.autosave_before(player, false);
        }
        let shared = self.players.len() > 1 && st != 0;
        // Покупка товара издалека (терминал `ExpBK`): мод помнит выбранное, а остаток на рынке заново не проверяет.
        self.script_flow.oversold = 0;
        // Выбор может списать товар в следующей реплике или в коде вставки.
        // Цель перехода скрипт вычисляет уже во время ответа.
        let before = (shared
            && planet.is_none()
            && matches!(
                line.act,
                Act::Inject(_) | Act::Script { .. } | Act::Reply { .. }
            ))
        .then(|| Box::new(self.clone()));
        let offers = shared.then(|| self.station_offers(st));
        let left = self.gov_said(sid).cloned();
        // Диалог и его вложенное окно принадлежат тому, кто нажал строку мода.
        // По выходе возвращаем прежнего игрока скриптов.
        let script = match &line.act {
            Act::Inject(i) => Some(i.script),
            Act::Reply { script, .. } | Act::Script { script, .. } => Some(*script),
            _ => None,
        };
        let old = self.script_speaker;
        if script.is_some_and(|i| self.script_from_mod(i) || self.script_owner(i) == sid) {
            self.script_speaker = Some(sid);
        }
        // Разговор скрипта ведёт та же привязка планеты; у вставки и перехвата привязки нет.
        let bind = match &line.act {
            Act::Inject(_) => None,
            _ => talk.bind,
        };
        // Ответ `exit` в правительстве: код выбора не исполняется, дальше — следующая привязка.
        let gov_exit = planet.is_some()
            && matches!(
                &line.act,
                Act::Script {
                    special: Special::Exit | Special::FastExit,
                    ..
                }
            );
        self.script_flow.ruled = false;
        let act = line.act.clone();
        let next = match line.act {
            _ if gov_exit => StationTalk {
                exit: Some(GOV_NEXT.into()),
                ..StationTalk::default()
            },
            Act::Reply { script, reply } => self.script_reply(sid, script, st, reply),
            Act::TakeOff => self.talk_takeoff(sid, st),
            // «В ангар» идёт через кнопку раздела: заперт скриптом — ничего.
            Act::Section(Sec::Hangar) if self.talk_locked(sid) => {
                self.script_flow.ruled = true;
                talk.clone()
            }
            // Строка «→ меню», которую видно щелчком, — «Далее» победного разговора центра и «вопросов нет», «оставить как
            // есть» военных планов: меню с приветствием.
            Act::Section(sec) => match self.section(sid, st, sec) {
                Some(t) => self.menu_after(sid, st, t),
                None => self.station_build(sid, st, None),
            },
            Act::Inject(i) => self.inject_chosen(sid, st, &i, &talk.text),
            Act::Bridge(b) => self.bridge_answer(sid, b),
            Act::Script {
                script,
                answer,
                special,
            } => self.script_answer(sid, &talk, script, answer, special),
        };
        self.script_speaker = old;
        // Сам по себе отрицательный запас допустим. Сделка требует ещё списания
        // денег игрока или выдачи ему товара этого вида.
        let below = std::mem::take(&mut self.script_flow.oversold);
        let received = |w: &World, k: usize| {
            let cargo = w.ships.get(&sid).map_or(0, |s| s.ai.cargo[k].count);
            let mates = w.store_mates(sid);
            i64::from(cargo)
                + w.storage
                    .iter()
                    .filter(|g| usize::from(g.kind) == k && mates.contains(&g.ship))
                    .map(|g| i64::from(g.count))
                    .sum::<i64>()
        };
        let purse = |w: &World| w.ships.get(&sid).map(|s| s.ai.money);
        if let Some(was) = before
            && below != 0
            && !self.modal.asking()
            && (purse(self).zip(purse(&was)).is_some_and(|(a, b)| a < b)
                || (0..8).any(|k| below & (1 << k) != 0 && received(self, k) > received(&was, k)))
        {
            *self = *was;
            let next = self.talk_anew(sid, st, &act, SOLD_OUT);
            self.set_talk(player, next);
            return Ok(());
        }
        let next = if st == 0 {
            next
        } else {
            self.section_ruled(next)
        };
        if let Some(was) = offers.flatten()
            && let Some(now) = self.station_offers(st)
            && was != now
        {
            self.talk_changed(player, st, was.bounty != now.bounty);
        }
        // Разговор в правительстве: меню станции нет — его меню собирается заново «с сохранённым текстом» и с самого
        // начала: привязки планеты, перехваты, вставки.
        let next = match planet {
            Some(p) => {
                let mut next = next;
                // В окне — текст реплики (в меню правительства его держит клиент): ответ `exit`, вставка без реплики и
                // реплика без текста его не меняют.
                let bare = n_is_station_menu(&next, st);
                if next.text.is_empty()
                    && talk.overlay.is_none()
                    && matches!(next.exit.as_deref(), None | Some(GOV_NEXT | GOV_MAIN))
                {
                    next.text = talk.text.clone();
                }
                let mut n = if next.exit.as_deref() == Some(GOV_NEXT) {
                    let from = bind.map_or(usize::MAX, |b| b + 1);
                    self.gov_after(sid, p, next.text, from, left.as_ref())
                } else if next.exit.as_deref() == Some(GOV_MAIN) {
                    self.gov_main(sid, p, next)
                } else if bare {
                    self.gov_again(sid, p, next.text, None)
                } else {
                    StationTalk { bind, ..next }
                };
                n.planet = Some(p);
                n
            }
            None => next,
        };
        self.set_talk(player, next);
        Ok(())
    }

    /// Выбор ответа скрипта в разговоре `talk`.
    fn script_answer(
        &mut self,
        sid: ShipId,
        talk: &StationTalk,
        script: usize,
        answer: u32,
        special: Special,
    ) -> StationTalk {
        let st = talk.station;
        // Сразу, без щелчка; строкой `main` бывает только в разговоре из старого слепка.
        if special == Special::Main {
            return if st == 0 {
                StationTalk {
                    text: talk.text.clone(),
                    exit: Some(GOV_MAIN.into()),
                    ..StationTalk::default()
                }
            } else {
                self.station_build(sid, st, None)
            };
        }
        if special == Special::Exit && self.is_bridge_twin(sid, st) {
            return self.bridge_answer(sid, Bridge::Exit);
        }
        // Ответ, который после кода ставит свой экран: переход и конец игры из кода теряются; у станции так — `takeoff~` и `exit_end~`, прочие переходы кода не отменяют.
        let own = match &special {
            Special::TakeOff => true,
            Special::Screen(w) if st == 0 => w != "restart",
            Special::Screen(w) => w == "exit_end",
            _ => false,
        };
        let buf = if own {
            let old = self.script_flow.no_end.replace(None);
            let buf =
                self.with_talk_code(TalkCode::OwnScreen, |w| w.run_choose(script, st, answer));
            self.script_flow.no_end = old;
            buf
        } else {
            self.run_choose(script, st, answer)
        };
        // `exit_end` на станции — как выход, плюс конец игры с причиной 0.
        if special == Special::Screen("exit_end".into()) {
            self.end_game(0, None);
        }
        match special {
            Special::TakeOff => self.talk_takeoff(sid, st),
            // У мостика нет экрана станции, который заново начал бы разговор.
            // «Назад» у скрипта возвращает в меню текущего режима (например, банка).
            Special::Screen(w) if w == "restart" && self.is_bridge_twin(sid, st) => {
                self.bridge_menu(sid)
            }
            // Ангар, рынок и сведения станции — через кнопки разделов: код исполнен, а заперт скриптом — перехода нет.
            Special::Screen(w)
                if st != 0
                    && matches!(w.as_str(), "hangar" | "goods" | "exit_news")
                    && self.talk_locked(sid) =>
            {
                self.script_flow.ruled = true;
                talk.clone()
            }
            Special::Screen(w) => StationTalk {
                station: st,
                exit: Some(w),
                ..StationTalk::default()
            },
            Special::Normal | Special::Snap if buf.reply >= 0 => {
                self.script_reply(sid, script, st, buf.reply)
            }
            Special::Normal | Special::Snap => {
                self.script_log
                    .push(format!("разговор: ответ {answer} без DChange"));
                if st == 0 {
                    StationTalk::default()
                } else {
                    self.station_build(sid, st, Some(talk.text.clone()))
                }
            }
            _ if st == 0 => StationTalk::default(),
            // `exit~`, `fastexit~`, `continue~` — меню под текстом реплики.
            _ => self.station_build(sid, st, Some(talk.text.clone())),
        }
    }

    /// «Пока»: взлёт со станции, разговор кончается. Взлёт не вышел (замок приказов скрипта) — ангар.
    fn talk_takeoff(&mut self, sid: ShipId, st: ShipId) -> StationTalk {
        let order = Order {
            kind: OrderKind::TakeOff,
            ..Order::none()
        };
        let up = if self
            .ships
            .get(&sid)
            .is_some_and(|s| self.can_takeoff(s).is_err())
        {
            self.give_order(sid, Order::none());
            false
        } else {
            self.give_order(sid, order)
                || (self.ships.get(&sid)).is_some_and(|s| s.order.kind == OrderKind::TakeOff)
        };
        StationTalk {
            station: st,
            exit: Some(if up { "takeoff" } else { "hangar" }.into()),
            ..StationTalk::default()
        }
    }

    /// Место корабля `sid` в рейтинге рейнджеров и их число: рейнджеры галактики (с игроком), кроме
    /// исключённых из рейтинга (игрок — всегда), по убыванию общего опыта проходом «для каждого i: для каждого j ≥ i:
    /// опыт`[i]` < опыт`[j]` — поменять».
    pub fn rating_place(&self, sid: ShipId) -> (usize, usize) {
        self.rating_place_in(sid, false)
    }

    /// То же по всему списку рейнджеров галактики, с исключёнными из рейтинга.
    pub fn rating_place_all(&self, sid: ShipId) -> (usize, usize) {
        self.rating_place_in(sid, true)
    }

    /// Пересчёт мест рейтинга — все рейнджеры, с исключёнными из рейтинга.
    pub(crate) fn recount_rating(&mut self) {
        self.ai.rating_order = self
            .ordered_rangers(0, true)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
    }

    /// Место корабля `sid` и число мест из последнего пересчёта ([`Self::recount_rating`]).
    pub(crate) fn last_rating(&self, sid: ShipId) -> (usize, usize) {
        let order = &self.ai.rating_order;
        order
            .iter()
            .position(|&id| id == sid)
            .map_or_else(|| self.rating_place_all(sid), |pos| (pos + 1, order.len()))
    }

    fn ordered_rangers(&self, sid: ShipId, all: bool) -> Vec<(ShipId, i64)> {
        let mut list: Vec<(ShipId, i64)> = self
            .ai
            .ranger_ids
            .iter()
            .filter_map(|id| self.ships.get(id))
            .filter(|s| all || s.id == sid || !s.ai.unrated)
            .map(|s| (s.id, s.ai.exp))
            .collect();
        if !list.iter().any(|(id, _)| *id == sid)
            && let Some(s) = self.ships.get(&sid)
        {
            list.push((sid, s.ai.exp));
        }
        for i in 0..list.len() {
            for j in i..list.len() {
                if list[i].1 < list[j].1 {
                    list.swap(i, j);
                }
            }
        }
        list
    }

    fn rating_place_in(&self, sid: ShipId, all: bool) -> (usize, usize) {
        let list = self.ordered_rangers(sid, all);
        let place = list
            .iter()
            .position(|(id, _)| *id == sid)
            .map_or(list.len(), |p| p + 1);
        (place, list.len())
    }

    /// Приветствие станции по виду и добавка действующей особой услуги; `promoted` — текст повышения
    /// на военной базе.
    fn station_greeting(&self, sid: ShipId, st: ShipId, promoted: Option<&str>) -> String {
        let g = self.kind_greeting(sid, st, promoted);
        // Пока действует особая услуга — через перевод строки её рассказ `….SpecialShip.Before`.
        if self.special_active(st) {
            let kind = self.station_kind(st);
            return format!(
                "{g}\r\n{}",
                self.lines(&format!("FormRuins.{kind}.SpecialShip.Before"))
            );
        }
        g
    }

    /// Приветствие станции по её виду, без добавки особой услуги.
    fn kind_greeting(&self, sid: ShipId, st: ShipId, promoted: Option<&str>) -> String {
        let kind = self.station_kind(st);
        let k = |n: &str| self.lines(&format!("FormRuins.{kind}.{n}"));
        let rank = self
            .ships
            .get(&sid)
            .map_or(0, |s| usize::from(s.ai.rank.min(7)));
        match kind {
            "RC" => {
                // Оценка по месту в рейтинге: 1-е — `Best`, иначе `100 · место div число`: ≤ 30 `Good`, ≤ 66
                // `Normal`, больше — `Bad`.
                let (place, count) = self.rating_place(sid);
                let grade = match (place, 100 * place / count.max(1)) {
                    (1, _) => "GreetingBest",
                    (_, x) if x <= self.rules.balance.desk.good => "GreetingGood",
                    (_, x) if x <= self.rules.balance.desk.normal => "GreetingNormal",
                    _ => "GreetingBad",
                };
                let grade = k(grade).replace("<Number>", &yellow(&place.to_string()));
                format!("{}\n{grade}\n{}", k("Greeting"), k("GreetingAdd"))
            }
            // Субкрэк доступен — к приветствию его предложение с ценой.
            "PB" => {
                let mut g = format!(
                    "{}{}{}",
                    k("GreetingPre"),
                    k("GreetingMod"),
                    k("GreetingAft")
                );
                if self.subcrack_open(sid) {
                    let add = k("SabCrack.PBGreetingAdd").replace(
                        "<Money>",
                        &crate::talk::yellow(&self.subcrack_price().to_string()),
                    );
                    g = format!("{g}\r\n{add}");
                }
                g
            }
            // Исследования всех трёх серий готовы или все три серии закрыты — «после исследований».
            "SB" => {
                let key = if self.science_done() {
                    "GreetingAfterScn"
                } else {
                    "GreetingBeforeScn"
                };
                let g = format!("{}\n{}", k(key), k("GreetingAdd"));
                // Первые 120 суток игры — ещё вставка об истории войны.
                if i64::from(self.day) - 300 < self.rules.balance.conversation.greeting_days {
                    format!("{g}\n{}", self.lines("FormRuinsSB.History.SB"))
                } else {
                    g
                }
            }
            // Приветствие звания: `<Rank>` — имя звания, `<NeedPoints>` — «не хватает»; повышение — его
            // текст вместо приветствия звания, добавки те же.
            "WB" => {
                let need = self
                    .ships
                    .get(&sid)
                    .map_or(0, |s| self.rules.balance.rank.need_points(s));
                let g = promoted
                    .map_or_else(|| k(&format!("{}.Greeting", RANKS[rank])), str::to_string)
                    .replace("<Rank>", &yellow(&self.rank_name(rank as u8)))
                    .replace("<NeedPoints>", &number(need));
                // Звезда под доминаторами — `FlyToEnemy.WBAfterQuestions`; цель полёта в другой звезде —
                // `FlyToEnemy.GreetingAdd`, только не пирату клана.
                if self.wb_under_dominators(st) {
                    return k("FlyToEnemy.WBAfterQuestions");
                }
                let clan = self.ships.get(&sid).is_some_and(|s| s.owner == 7);
                let g = if !clan && self.wb_fly_target(st).is_some() {
                    let add = self.wb_fly_fill(st, &k("FlyToEnemy.GreetingAdd"));
                    format!("{g}\n{add}")
                } else {
                    g
                };
                // Запас программ-наград не пуст — `Programms.GreetingAdd`.
                if self.wb_prog_any(sid) {
                    format!("{g}\n{}", k("Programms.GreetingAdd"))
                } else {
                    g
                }
            }
            "BK" => {
                // Долг есть — `AddDebtYes` (`<Money>` долг, `<Date>` срок), нет — `AddDebtNot`; просрочек ≥ 3 — ещё и
                // `AddDebtContinue` с новой строки.
                let b = self.ships.get(&sid).map(|s| s.ai.bank).unwrap_or_default();
                let mut g = format!(
                    "{}\n{}",
                    k("Greeting"),
                    k(if b.debt > 0 {
                        "AddDebtYes"
                    } else {
                        "AddDebtNot"
                    })
                );
                if b.overdue >= self.rules.balance.banking.overdue {
                    g = format!("{g}\n{}", k("AddDebtContinue"));
                }
                g.replace("<Money>", &number(b.debt)).replace(
                    "<Date>",
                    &crate::talk::yellow(&self.date_text(i64::from(b.debt_day))),
                )
            }
            "CB" => self.cb_greeting(sid, st),
            _ => k("Greeting"),
        }
    }

    fn station_menu_with(&self, sid: ShipId, st: ShipId, promoted: Option<&str>) -> StationTalk {
        let text = self.station_greeting(sid, st, promoted);
        // «Пока» в обычном меню нет: уход — ангар станции и взлёт (или ответ скрипта `takeoff`).
        let answers = self.section_lines(sid, st);
        StationTalk {
            station: st,
            text: self.fill(sid, st, &text),
            answers,
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        }
    }

    /// После действия раздела — сразу меню станции под текстом, без «Далее»: единственный ответ «Далее → меню» заменяется меню под этим текстом, собранным
    /// уже после действия. «Далее» остаётся, где он ведёт дальше по разделу.
    fn menu_after(&mut self, sid: ShipId, st: ShipId, t: StationTalk) -> StationTalk {
        if let [only] = t.answers.as_slice()
            && matches!(only.act, Act::Section(Sec::Menu))
        {
            return self.station_build(sid, st, Some(t.text));
        }
        t
    }

    /// Вид станции (`RC`, `PB`, …) по метке корабля 6…13.
    pub fn station_kind(&self, st: ShipId) -> &'static str {
        let k = self.ships.get(&st).map_or(0, |s| {
            if (6..=13).contains(&s.look.label) {
                s.look.label
            } else {
                s.ship_type.clamp(0, 255) as u8
            }
        });
        k.checked_sub(6)
            .and_then(|i| STATION_KINDS.get(usize::from(i)))
            .copied()
            .unwrap_or("RC")
    }
}
