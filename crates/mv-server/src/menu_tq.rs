//! Текстовый квест из главного меню: исполнитель `mv-tq` по правилам режима «из меню»,
//! без мира. Общий для квеста одного игрока у клиента (`mv-client`, `screens/menu_quest.rs`) и для комнаты квеста.
//!
//! Отличия от квеста в партии: подстановки — строки `FormLoadQuest.P*`, даты ходов 1500 и 300, награда 10000;
//! деньги не задаются; дней мира нет — счётчик дней +1 за событие; исход — кнопка исхода, отметку «пройден»
//! ставит клиент.

use mv_data::cfg::{BlockPar, Cfg};
use mv_proto::{QuestAnswer, QuestScreen};
use mv_tq::run::Action;
use std::sync::Arc;

/// Ответ «далее» и кнопка исхода (как у квеста партии, `mv-world::planet_quest`).
pub const NEXT: i32 = -1;
pub const DONE: i32 = -2;
/// Предел вызовов исполнителя за одно действие.
const CALLS: u32 = 100_000;

/// Исход квеста.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Win,
    Fail,
    Death,
}

impl End {
    /// Исход в [`QuestScreen::outcome`]: 0 победа, 1 провал, 2 смерть.
    pub fn code(self) -> u8 {
        match self {
            End::Win => 0,
            End::Fail => 1,
            End::Death => 2,
        }
    }
}

/// Строка `Lang.dat` по ключу; ключ с несколькими строками `:0`, `:1`, … — все строки через перевод строки (как у
/// клиента `forms::build::lang`).
pub fn lang(tree: &BlockPar, key: &str) -> Option<String> {
    let key = key.trim();
    let first = tree.get(key)?;
    if key
        .rsplit(['.', '/', '\\'])
        .next()
        .is_some_and(|c| c.contains(':'))
        || tree.get(&format!("{key}:1")).is_none()
    {
        return Some(first.to_string());
    }
    let v: Vec<&str> = (0..)
        .map_while(|i| tree.get(&format!("{key}:{i}")))
        .collect();
    Some(v.join("\n"))
}

/// Дата хода `day`: ход 301 — 1 января 3300, дальше и раньше — григорианский календарь; «<число>
/// <Month.мм> <год>».
pub fn date(tree: &BlockPar, day: u32) -> String {
    date_by(&months(tree), day)
}

fn months(tree: &BlockPar) -> Vec<String> {
    (1..=12)
        .map(|m| lang(tree, &format!("Month.{m:02}")).unwrap_or_default())
        .collect()
}

fn date_by(months: &[String], day: u32) -> String {
    if day == 0 {
        return String::new();
    }
    let (y, m, d) = civil(i64::from(day) - 301);
    let month = months.get(m as usize - 1).map_or("", String::as_str);
    format!("{d} {month} {y}")
}

/// Ход, с которого идёт квест из меню.
const MENU_DAY: u32 = 300;

/// Год, месяц, число дня `n` от 1 января 3300 (Hinnant, `civil_from_days`).
fn civil(n: i64) -> (i64, i64, i64) {
    let days_from_civil = |y: i64, m: i64, d: i64| {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe
    };
    let z = n + days_from_civil(3300, 1, 1);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn clr(s: &str) -> String {
    format!("<clr>{s}<clrEnd>")
}

/// Текст после исполнителя — подстановки экрана, как у квеста партии.
fn subst(tags: &[(String, String)], text: &str) -> String {
    let mut s = text.to_string();
    for (k, v) in tags {
        s = s.replace(k.as_str(), v);
    }
    if s.contains('<') {
        s = s.replace("<br>", "\r\n").replace("<ll>", "\r\n\r\n");
    }
    s.replace(&format!("\r\n{}", " ".repeat(10)), "\r\n")
}

/// Тексты режима «из меню»: подстановки экрана и подписи кнопок исхода и «далее».
#[derive(Clone, Debug, Default)]
pub struct MenuTexts {
    pub tags: Vec<(String, String)>,
    /// `MsgSuccess`, `MsgFail`, `MsgDeath`, `MsgContinue` (`Planet.NotCivil.QuestPlay.*`).
    pub msgs: [String; 4],
    /// Названия месяцев: `<CurDate>` растёт с днями квеста.
    pub months: Vec<String>,
}

impl MenuTexts {
    /// По `Lang.dat` установки (с модами).
    pub fn from_lang(tree: &BlockPar) -> Self {
        let l = |k: &str| lang(tree, k).unwrap_or_default();
        let tags = [
            ("<ToStar>", l("FormLoadQuest.PToStar")),
            ("<ToPlanet>", l("FormLoadQuest.PToPlanet")),
            ("<FromStar>", l("FormLoadQuest.PFromStar")),
            ("<FromPlanet>", l("FormLoadQuest.PFromPlanet")),
            ("<Date>", date(tree, 1500)),
            ("<Money>", "10000".to_string()),
            ("<Ranger>", l("FormLoadQuest.PRanger")),
            ("<CurDate>", date(tree, MENU_DAY)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), clr(v.trim())))
        .collect();
        let key = |k: &str| {
            let key = format!("Planet.NotCivil.QuestPlay.{k}");
            lang(tree, &key).unwrap_or(key)
        };
        Self {
            tags,
            msgs: [
                key("MsgSuccess"),
                key("MsgFail"),
                key("MsgDeath"),
                key("MsgContinue"),
            ],
            months: months(tree),
        }
    }
}

/// Путь файла квеста записи `id`: по ключу `PlanetQuest.PlanetQuest.<id>`, в виде пути
/// пакетов.
pub fn quest_path(cfg: &Cfg, id: &str) -> Option<String> {
    let p = lang(&cfg.lang, &format!("PlanetQuest.PlanetQuest.{id}"))?;
    let p = p.trim();
    (!p.is_empty()).then(|| mv_data::cfg::to_vfs_path(p))
}

/// Идущий квест из меню.
#[derive(Clone)]
pub struct MenuTq {
    /// Имя блока записи `PlanetQuest.List` (номер или имя).
    pub id: String,
    game: mv_tq::Game,
    rng: mv_tq::QuestRng,
    tags: Vec<(String, String)>,
    pending: Option<Action>,
    outcome: Option<End>,
    msgs: [String; 4],
    months: Vec<String>,
    pub screen: QuestScreen,
    /// Счётчик дней: +1 за каждое событие «прошло дней».
    pub days: u32,
}

impl MenuTq {
    /// Старт квеста `q` записи `id` с зерном генератора квеста `seed`.
    pub fn start(q: Arc<mv_tq::Quest>, id: &str, seed: u32, t: &MenuTexts) -> Option<Self> {
        let mut rng = mv_tq::QuestRng::new(seed);
        let game = mv_tq::Game::start(q, -1, CALLS, &mut rng)?;
        let mut m = Self {
            id: id.to_string(),
            game,
            rng,
            tags: t.tags.clone(),
            pending: None,
            outcome: None,
            msgs: t.msgs.clone(),
            months: t.months.clone(),
            screen: QuestScreen {
                number: id.parse().unwrap_or(0),
                ..QuestScreen::default()
            },
            days: 0,
        };
        m.collect();
        Some(m)
    }

    /// Экран из действий исполнителя (как `World::tq_screen`, без мира и голосов).
    fn collect(&mut self) {
        self.screen.page = self.screen.page.wrapping_add(1);
        let mut answers = Vec::new();
        let mut outcome = None;
        self.pending = None;
        let acts = self.game.take();
        // Музыка и звуки шага: экран играет их один раз, когда `cue` сменился.
        self.screen.music = None;
        self.screen.sounds.clear();
        if acts
            .iter()
            .any(|a| matches!(a, Action::Music(_) | Action::Sound(_)))
        {
            self.screen.cue += 1;
        }
        for a in acts {
            match a {
                Action::Music(m) => self.screen.music = Some(m),
                Action::Sound(s) => self.screen.sounds.push(s),
                Action::Text(t) => self.screen.text = subst(&self.tags, &t),
                Action::Image(i) => self.screen.image = Some(i),
                Action::Params(p) => {
                    self.screen.params = subst(&self.tags, &p)
                        .split("\r\n")
                        .map(str::to_string)
                        .collect();
                }
                Action::Days(d) if d > 0 => {
                    self.days += 1;
                    // Дата — ход 300 и дни квеста: тексты после события — уже с новой.
                    if let Some(t) = self.tags.iter_mut().find(|t| t.0 == "<CurDate>") {
                        t.1 = clr(&date_by(&self.months, MENU_DAY + self.days));
                    }
                }
                Action::Choice { label, id } => answers.push((id, label, false)),
                Action::Gray { label } => answers.push((0, label, true)),
                a @ (Action::NextLocation(_) | Action::NextTransition(_) | Action::NextOutcome) => {
                    self.pending = Some(a);
                }
                Action::Win => outcome = Some(End::Win),
                Action::Fail => outcome = Some(End::Fail),
                Action::Death => outcome = Some(End::Death),
                _ => {}
            }
        }
        let mut answers: Vec<QuestAnswer> = answers
            .into_iter()
            .map(|(id, label, gray)| QuestAnswer {
                id,
                text: subst(&self.tags, label.trim_start_matches(['-', ' '])),
                gray,
                voters: vec![],
            })
            .collect();
        let one = |id: i32, text: &str| {
            vec![QuestAnswer {
                id,
                text: text.to_string(),
                gray: false,
                voters: vec![],
            }]
        };
        if let Some(o) = outcome {
            answers = one(DONE, &self.msgs[o.code() as usize]);
        } else if self.pending.is_some() {
            answers = one(NEXT, &self.msgs[3]);
        } else if self.game.stuck || answers.iter().all(|a| a.gray) {
            // Тупик — провал (иначе экран не закрыть).
            outcome = Some(End::Fail);
            answers = one(DONE, &self.msgs[1]);
        }
        self.outcome = outcome;
        self.screen.answers = answers;
        self.screen.outcome = outcome.map(End::code);
    }

    /// Ответ `id` можно выбрать: есть на экране и не серый.
    pub fn can(&self, id: i32) -> bool {
        self.screen.answers.iter().any(|a| a.id == id && !a.gray)
    }

    /// Ответ `id`: переход, «далее» или кнопка исхода (тогда — исход).
    pub fn answer(&mut self, id: i32) -> Option<End> {
        if id == DONE {
            return Some(self.outcome.unwrap_or(End::Fail));
        }
        if !self.can(id) {
            return None;
        }
        let r = &mut self.rng;
        match (id, self.pending.take()) {
            (NEXT, Some(Action::NextLocation(l))) => self.game.enter(l, r),
            (NEXT, Some(Action::NextTransition(t))) => self.game.pass(t, r),
            (NEXT, Some(_)) => self.game.outcome(r),
            (t, _) => self.game.pass(t, r),
        }
        self.collect();
        None
    }
}
