use crate::cmd::{Command, Reject};
use crate::model::*;
use crate::sim::{Brain, DayResult};
use mv_script::Value;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Вопрос окна игроку.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    /// `MessageBox(текст [, кнопки [, dx [, dy]]])`: кнопки — биты (1 «да», 2 «отмена», 8 предупреждение, 16 вопрос,
    /// 32 ошибка, 64 текст влево), по умолчанию 2 | 4.
    Message {
        text: String,
        buttons: u32,
        dx: i32,
        dy: i32,
    },
    /// `MessageBoxYesNo(текст [, кнопки [, dx [, dy]]])`: к кнопкам всегда «да» и «отмена», по умолчанию ещё «вопрос».
    YesNo {
        text: String,
        buttons: u32,
        dx: i32,
        dy: i32,
    },
    /// `NumberBox(заголовок, описание, мин, макс [, предел [, заголовок2 [, начальное [, варианты…]]]])`.
    Number {
        title: String,
        text: String,
        min: i32,
        max: i32,
        limit: i32,
        title2: String,
        start: i32,
        variants: Vec<String>,
    },
    /// `TextBox(заголовок [, текст [, длина [, dx [, dy]]]])`.
    Text {
        title: String,
        text: String,
        len: i32,
        dx: i32,
        dy: i32,
    },
    /// `CountBox(заголовок, описание, мин, макс [, цена [, — [, предел [, доступно [, всего [, начальное]]]]]])`.
    Count {
        title: String,
        text: String,
        min: i32,
        max: i32,
        price: i32,
        limit: i32,
        avail: i32,
        total: i32,
        start: i32,
    },
    /// Клиентская функция скрипта с итогом: `CurrentForm`,
    /// `FormChange`, `ButtonClick`, `UICheckElement`, `RunChildForm`, `OpenCustomForm`. Экраны — у клиента игрока, мир
    /// спрашивает его так же, как окно: единица ждёт ответа и повторяется с ним. Ответ — строка итога; текст ошибки
    /// клиента (`Error.Script …`, `… - cant find …`) — исключение скрипта ([`UI_ERROR`]).
    Ui { func: String, args: Vec<String> },
    /// Своё окно мода ждёт событие клиента: имя формы и отличия окна от описания.
    /// Ответ — [`Answer::Form`].
    Form {
        name: String,
        state: crate::uiform::FormState,
    },
    /// `ListBox(заголовок, варианты…)`: итог — номер варианта с 0, отказ −1.
    List {
        title: String,
        items: Vec<String>,
        dx: i32,
        dy: i32,
    },
}

/// Знаков текста, введённого в окно скрипта, не больше.
const TEXT_MAX: usize = 4096;
/// Знаков ошибки клиента и байт прочих его ответов, не больше: всё это ложится в мир и его копии.
const ERROR_MAX: usize = 512;
const ANSWER_MAX: usize = 64 << 10;
/// Окон, открытых командами одного игрока и ждущих ответа, не больше.
const WAITS_MAX: usize = 16;

/// Клиентское событие скрипта без итога.
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptUi {
    /// `StarMapCenterView(x, y [, кругов])`: центр карты галактики (дроби отброшены), кругов кольца `Bm.SI.Ring`.
    MapCenter {
        x: i32,
        y: i32,
        rings: i32,
    },
    Shot(mv_film::ScriptFx),
    /// `ShowStaticEffect(имя, x, y [, масштаб])`: эффект `Effect.<имя>` в точке системы игрока, масштаб длительности %.
    Effect {
        name: String,
        x: f64,
        y: f64,
        scale: i32,
    },
    /// Своё окно мода закрылось: клиент возвращается на экран под ним.
    FormClosed {
        name: String,
    },
    Sound {
        key: String,
    },
    ShipFilm {
        file: String,
        music: String,
    },
    ShipUpdate(Option<mv_core::ml::HandChange>),
    LargeHelp(String),
    UseNote {
        key: String,
    },
    /// `Chameleon(s, имя, 1)`: открытый экран системы закрывается и открывается заново.
    SystemReenter,
    /// Дыра `hole` создана между сутками в звезде игрока: появится с анимацией при ближайшем
    /// открытии экрана системы или после разговора на нём.
    HoleMade {
        hole: u32,
    },
    /// `ButtonClick('StarMap', 'CenterShip')` посреди суток (мод AutoBot, каждые сутки): ответа код не ждёт.
    CenterShip,
    /// `BlinkingWarning(вид)`: мигание денег (`money`) или места в трюме.
    Blink {
        money: bool,
    },
    /// Код применения предмета закрыл экран корабля; он же — после события 21 с итогом < 0.
    ShipClose,
    /// Исход события 21 «товар на предмет»: какой была рука `hand` (`Empty` — её забрал сам код),
    /// сколько товара в ней осталось (`left`), уложен ли он в трюм как обычно (`laid`) и перестроен ли экран (`again`).
    GoodsUsed {
        hand: mv_core::ml::ShipHand,
        left: u32,
        laid: bool,
        again: bool,
    },
}

/// Начало ответа клиента на [`Ask::Ui`], которое становится исключением скрипта (остаток — текст исключения).
pub const UI_ERROR: &str = "\u{1}";

/// Ответ клиента «экран корабля закрыт, код прервать».
pub const UI_STOP: &str = mv_script::STOP;

/// Ответ игрока на окно.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// «Да» (у окна сообщения — любая кнопка).
    Ok,
    /// «Отмена», `Esc`, таймер хода.
    Cancel,
    /// Число окна выбора числа или количества.
    Number(i32),
    /// Строка окна ввода.
    Text(String),
    /// Событие своего окна мода ([`Ask::Form`]).
    Form(crate::uiform::FormEvent),
}

impl Ask {
    /// У своего окна важны имя и место в очереди ответов. Содержимое могло
    /// измениться из-за действий напарника. Доступность кнопки проверяется заново.
    /// Вложенные вопросы (цены, количество и т. п.) по-прежнему сравниваются целиком.
    fn kept(&self) -> Ask {
        match self {
            Ask::Form { name, .. } => Ask::Form {
                name: name.clone(),
                state: Default::default(),
            },
            _ => self.clone(),
        }
    }

    /// Коротко для журнала: функция скрипта и начало её доводов.
    pub fn label(&self) -> String {
        let (func, text) = match self {
            Ask::Message { text, .. } => ("MessageBox", text.clone()),
            Ask::YesNo { text, .. } => ("MessageBoxYesNo", text.clone()),
            Ask::Number { title, .. } => ("NumberBox", title.clone()),
            Ask::Text { title, .. } => ("TextBox", title.clone()),
            Ask::Count { title, .. } => ("CountBox", title.clone()),
            Ask::List { title, .. } => ("ListBox", title.clone()),
            Ask::Form { name, .. } => ("своё окно", name.clone()),
            Ask::Ui { func, args } => (func.as_str(), args.join(", ")),
        };
        let mut short: String = (text.chars().map(|c| if c.is_control() { ' ' } else { c }))
            .take(60)
            .collect();
        if short.len() < text.len() {
            short.push('…');
        }
        format!("{func}({short})")
    }

    /// Ждёт ли вопрос самого игрока: окно или экран, который он закроет. Прочее клиент отвечает сразу.
    pub fn waits_player(&self) -> bool {
        !matches!(self, Ask::Ui { func, .. }
            if !matches!(func.as_str(), "RunChildForm" | "OpenCustomForm" | "FormChange"))
    }

    /// Чтение клиента без побочных действий и доводов: на сутки хватает одного ответа, взятого до них.
    fn day_read(&self) -> bool {
        matches!(self, Ask::Ui { func, args } if args.is_empty()
            && matches!(func.as_str(), "CurrentForm" | "FormCurShip" | "StarMapCurPosX" | "StarMapCurPosY"))
    }

    /// Итог функции по ответу. Число больше предела — «отмена»: «ОК» при нём
    /// недоступна, и прислать его мог только изменённый клиент.
    pub fn value(&self, a: &Answer) -> Value {
        let v = self.answer_value(a);
        match (self, &v) {
            (Ask::Number { limit, .. } | Ask::Count { limit, .. }, Value::Int(n)) if n > limit => {
                Value::Str("Cancel".into())
            }
            _ => v,
        }
    }

    fn answer_value(&self, a: &Answer) -> Value {
        match (self, a) {
            (Ask::Message { .. }, _) => Value::Empty,
            (Ask::YesNo { .. }, Answer::Ok) => Value::Int(1),
            (Ask::YesNo { .. }, _) => Value::Int(0),
            // Начальное и результат кнопки «Max» могут быть вне диапазона.
            (
                Ask::Number {
                    start, max, limit, ..
                },
                Answer::Number(n),
            ) if n == start || n == max.min(limit) => Value::Int(*n),
            (Ask::Number { min, max, .. }, Answer::Number(n)) => {
                Value::Int((*n).clamp(*min, (*max).max(*min)))
            }
            // `Max` окна количества — `min(доступно, предел, макс)` без подтягивания к `мин`.
            (
                Ask::Count {
                    min,
                    max,
                    limit,
                    avail,
                    ..
                },
                Answer::Number(n),
            ) => {
                let lo = (*min).min((*avail).min(*limit).min(*max));
                Value::Int((*n).clamp(lo, (*max).max(lo)))
            }
            (Ask::Number { start, .. } | Ask::Count { start, .. }, Answer::Ok) => {
                Value::Int(*start)
            }
            (Ask::Number { .. } | Ask::Count { .. }, _) => Value::Str("Cancel".into()),
            // «Да» — текст поля как есть: `Ctrl+V` кладёт буфер целиком, мимо предела знаков.
            // Чужой клиент мог прислать и четверть мегабайта — наш предел с большим запасом.
            (Ask::Text { .. }, Answer::Text(s)) => Value::Str(s.chars().take(TEXT_MAX).collect()),
            (Ask::Text { text, .. }, _) => Value::Str(text.clone()),
            (Ask::Ui { func, args }, a) => ui_value(func, args, a),
            // Событие окна — строкой для исполнителя (`scripts::uicode`); «отмена» — закрытие с кодом 255.
            (Ask::Form { .. }, Answer::Form(ev)) => {
                Value::Str(serde_json::to_string(&ev.bounded()).unwrap_or_default())
            }
            (Ask::Form { .. }, _) => Value::Empty,
            (Ask::List { items, .. }, Answer::Number(n)) if (0..items.len() as i32).contains(n) => {
                Value::Int(*n)
            }
            (Ask::List { .. }, _) => Value::Int(-1),
        }
    }
}

/// Итог клиентской функции по ответу: числа — у `RunChildForm` (1 — экран закрыт с кодом 1), `OpenCustomForm` (код
/// закрытия) и числовых запросов `UICheckElement`; без ответа (таймер, нет клиента) — итог по умолчанию: пустая строка
/// у `CurrentForm` и `FormChange` без аргументов, 0 у экранов, пусто у прочих.
fn ui_value(func: &str, args: &[String], a: &Answer) -> Value {
    let text = match a {
        Answer::Text(s) => Some(s.as_str()),
        _ => None,
    };
    let int = |s: &str| s.trim().parse::<i32>().ok();
    // Ошибка клиента — строкой с меткой: исключение делает исполнитель (`scripts::Host::ui_ask`).
    if let Some(s) = text.filter(|s| s.starts_with(UI_ERROR) || *s == UI_STOP) {
        return Value::Str(s.chars().take(ERROR_MAX).collect());
    }
    // Самое длинное — буфер обмена, у клиента до 64 КБ.
    let text = text.map(|s| &s[..s.floor_char_boundary(ANSWER_MAX)]);
    match (func, text) {
        ("GetParFromTxt" | "SetParFromTxt" | "GetStringFromClipboard", Some(s)) => {
            Value::Str(s.to_owned())
        }
        ("OpenExternalLink" | "IsShiftCtrlPressed", Some(s)) => {
            Value::Int(int(s).unwrap_or_default())
        }
        ("RunChildForm", t) => Value::Int(i32::from(t.and_then(int) == Some(1))),
        ("OpenCustomForm", t) => Value::Int(t.and_then(int).unwrap_or(0)),
        ("CurrentForm" | "FormChange", Some(s)) => Value::Str(s.to_string()),
        ("MusicControls", t) => Value::Str(t.unwrap_or_default().to_string()),
        ("CurrentForm", None) => Value::Str(String::new()),
        ("FormCurShip" | "StarMapCurPosX" | "StarMapCurPosY", t) => {
            Value::Int(t.and_then(int).unwrap_or(0))
        }
        ("UICheckElement", Some(s))
            if matches!(
                args.get(2).map(String::as_str),
                Some("Text" | "Help" | "Image")
            ) =>
        {
            Value::Str(s.to_owned())
        }
        ("UICheckElement", Some(s)) if !s.is_empty() => {
            int(s).map_or_else(|| Value::Str(s.to_string()), Value::Int)
        }
        _ => Value::Empty,
    }
}

/// Единица работы, которую окно откатывает и повторяет.
#[derive(Clone, Debug, PartialEq)]
pub enum Unit {
    /// Расчёт суток.
    Day,
    /// Команда игрока.
    Cmd(PlayerId, Command),
}

/// Окно, которое ждёт ответа.
#[derive(Clone, Debug, PartialEq)]
pub struct Wait {
    /// Номер ожидания (сервер шлёт вопрос с ним, ответ приходит с ним же).
    pub id: u64,
    /// Кого спрашивают: у команды — её игрока, у суток — игрока скриптов.
    pub ship: ShipId,
    pub unit: Unit,
    /// Ответы, которые единица уже взяла до этого окна.
    answers: Vec<(ShipId, Ask, Value)>,
    pub ask: Ask,
    /// Вид интерфейса на момент вопроса, до отката единицы.
    pending: Option<Box<UiPending>>,
}

/// Чтение клиента, которое скрипты делают посреди суток: спрашивается до них.
#[derive(Clone, Debug, PartialEq)]
struct DayRead {
    ship: ShipId,
    ask: Ask,
    /// Сутки подряд, которым ответ не понадобился.
    idle: u8,
}

/// Сутки подряд без чтения, после которых сервер перестаёт спрашивать заранее.
const DAY_READ_IDLE: u8 = 20;

/// Состояние окон мира (в слепок не пишется).
#[derive(Clone, Debug, Default)]
pub struct ModalState {
    /// Окна ждут ответа (включает сервер); выключено — ответ по умолчанию сразу.
    pub on: bool,
    /// Среди загруженных скриптов есть окна или исполнение кода из строки (ставит [`crate::World::attach_scripts`]).
    pub scripts: bool,
    active: bool,
    unit_ship: Option<ShipId>,
    answers: VecDeque<(ShipId, Ask, Value)>,
    used: Vec<(ShipId, Ask, Value)>,
    /// Игрок, у которого можно повторно взять последний ответ на чтение без побочных эффектов.
    read_ship: Option<ShipId>,
    ask: Option<(ShipId, Ask)>,
    /// Окна, которые ждут ответа.
    pub waits: Vec<Wait>,
    resume_day: Vec<(ShipId, Ask, Value)>,
    day_reads: Vec<DayRead>,
    /// Ответы, взятые до суток, — чей, на что и какой: годятся только своему игроку.
    ahead: Vec<(ShipId, Ask, Value)>,
    /// Номера вопросов, заданных до суток.
    ahead_ids: Vec<u64>,
    /// Кто читал экран в этом расчёте суток.
    readers: Vec<(ShipId, Ask)>,
    next_id: u64,
    /// Игроки, которым скрипт открыл карту галактики в режиме 0 «телепорт» через `FormChange('Galaxy')`; карта закрыта
    /// — снимается ([`World::map_teleport_open`]).
    pub(crate) map_teleport: std::collections::BTreeSet<ShipId>,
    rebuild: Vec<(PlayerId, Command)>,
}

/// Открывает ли клиентская функция скрипта карту галактики в режиме 0 «телепорт»: без вида карты
/// или с видом 0.
pub(crate) fn opens_teleport_map(func: &str, args: &[String]) -> bool {
    args.first().is_some_and(|a| a == "Galaxy")
        && match func {
            "FormChange" => true,
            "RunChildForm" => args.get(1).is_none_or(|m| m.trim().parse() == Ok(0)),
            _ => false,
        }
}

impl ModalState {
    /// То же состояние без идущей единицы и ожиданий — для копии мира, снятой посреди команды (`crate::autosave`).
    pub(crate) fn idle(&self) -> Self {
        Self {
            on: self.on,
            scripts: self.scripts,
            next_id: self.next_id,
            ..Self::default()
        }
    }

    /// Окно может ждать: окна включены и идёт единица работы.
    pub fn can_wait(&self) -> bool {
        self.on && self.active
    }

    /// Идёт расчёт суток, и вопрос стоил бы второго расчёта.
    pub(crate) fn in_day(&self) -> bool {
        self.can_wait() && self.unit_ship.is_none()
    }

    /// Окно уже оборвало единицу: всё дальше в ней — впустую, следующее окно тоже обрывает блок.
    pub fn asking(&self) -> bool {
        self.ask.is_some()
    }

    /// Ответ окну `ask` для игрока `fallback` (игрок скриптов): записанный ответ — если вопрос совпал; иначе — обрыв
    /// единицы (`None`) или, без единицы, ответ по умолчанию.
    pub(crate) fn take(&mut self, ask: Ask, fallback: Option<ShipId>) -> Option<Value> {
        if self.ask.is_some() {
            return None;
        }
        // Пока считаются сутки, клиент не видит промежуточных переходов.
        // OnStep предмета может запросить верхнюю форму на каждом шаге боя.
        // Одинаковые чтения подряд используют один ответ. После любого
        // другого запроса читаем заново. В MusicControl построение списка
        // многократно читает одну настройку до первого изменения музыки.
        let stable = match &ask {
            Ask::Ui { func, args } if func == "CurrentForm" => {
                self.unit_ship.is_none() && args.is_empty()
            }
            Ask::Ui { func, args } if func == "MusicControls" => {
                args.len() == 1 && args[0] == "GetPlayListOverride"
            }
            _ => false,
        };
        let read_ship = if self.active && stable {
            self.unit_ship.or(fallback)
        } else {
            None
        };
        if read_ship.is_some()
            && self.read_ship == read_ship
            && let Some((_, last, v)) = self.used.last()
            && *last == ask
        {
            return Some(v.clone());
        }
        self.read_ship = read_ship;
        let ship = self.unit_ship.or(fallback);
        let day = self.active && self.unit_ship.is_none() && ask.day_read();
        if let Some(s) = ship.filter(|_| day) {
            self.readers.push((s, ask.clone()));
        }
        if let Some((owner, a, v)) = self.answers.front() {
            if Some(*owner) == ship
                && match (a, &ask) {
                    (Ask::Form { name: old, .. }, Ask::Form { name, .. }) => old == name,
                    _ => *a == ask,
                }
            {
                let v = v.clone();
                let rec = self.answers.pop_front().expect("есть");
                self.used.push(rec);
                return Some(v);
            }
            // Единица пошла иначе, чем в прошлый раз: дальше ответы не годятся.
            self.answers.clear();
        }
        // Спрошенное до суток — пока сутки только читают: после прочих вопросов экран мог смениться.
        if day
            && self.used.iter().all(|(_, a, _)| a.day_read())
            && let Some((owner, _, v)) =
                (self.ahead.iter()).find(|(s, a, _)| Some(*s) == ship && *a == ask)
        {
            let v = v.clone();
            self.used.push((*owner, ask, v.clone()));
            return Some(v);
        }
        match (self.active, ship) {
            (true, Some(s)) => {
                self.ask = Some((s, ask));
                None
            }
            _ => Some(ask.value(&Answer::Cancel)),
        }
    }
}

/// Правки окон скриптов, видные клиенту, пока единица ждёт окно ([`World::ui_pending`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiPending {
    pub state: Vec<(String, String, i32)>,
    pub pos: Vec<(String, String, [i32; 3])>,
    pub text: Vec<(String, String, String)>,
    pub image: Vec<(String, String, String)>,
    pub size: Vec<(String, String, [i32; 2])>,
    pub player_ui: std::collections::BTreeMap<PlayerId, crate::uiform::PlayerUi>,
}

impl UiPending {
    fn of(w: &World) -> Self {
        Self {
            state: w.ai.interface_state.clone(),
            pos: w.ai.interface_pos.clone(),
            text: w.ai.interface_text.clone(),
            image: w.ai.interface_image.clone(),
            size: w.ai.interface_size.clone(),
            player_ui: w.ai.player_ui.clone(),
        }
    }
}

impl World {
    /// Единица работы `f` под окнами: с копией мира, если окна могут ждать; окно без ответа — откат и ожидание
    /// (`None`).
    fn modal_unit<R>(
        &mut self,
        unit: Unit,
        answers: Vec<(ShipId, Ask, Value)>,
        f: impl FnOnce(&mut World) -> R,
    ) -> Option<R> {
        // Код интерфейса (`scripts::uicode`) может открыть окно и без окон в скриптах.
        let ui = matches!(&unit, Unit::Cmd(_, Command::UiCode { .. }));
        if !self.modal.on || !(self.modal.scripts || ui) || self.modal.active {
            return Some(f(self));
        }
        let snap = self.clone();
        let unit_ship = match &unit {
            Unit::Day => None,
            Unit::Cmd(p, _) => self.players.get(p).map(|p| p.ship),
        };
        self.modal.active = true;
        self.modal.unit_ship = unit_ship;
        self.modal.answers = answers.into();
        self.modal.used.clear();
        self.modal.readers.clear();
        self.modal.ask = None;
        let r = f(self);
        self.modal.active = false;
        self.modal.unit_ship = None;
        self.modal.answers.clear();
        self.modal.read_ship = None;
        let used = std::mem::take(&mut self.modal.used);
        let readers = std::mem::take(&mut self.modal.readers);
        let Some((ship, ask)) = self.modal.ask.take() else {
            if unit == Unit::Day {
                self.modal.ahead.clear();
                self.modal.day_reads.retain_mut(|d| {
                    let read = readers.iter().any(|(s, a)| *s == d.ship && *a == d.ask);
                    d.idle = if read { 0 } else { d.idle + 1 };
                    d.idle < DAY_READ_IDLE
                });
            }
            return Some(r);
        };
        // Правки окон до вопроса клиент видит, пока окно открыто; мир — как до единицы.
        let pending = UiPending::of(self);
        *self = snap;
        let pending = (pending != UiPending::of(self)).then(|| Box::new(pending));
        if unit == Unit::Day
            && ask.day_read()
            && used.iter().all(|(_, a, _)| a.day_read())
            && !(self.modal.day_reads.iter()).any(|d| d.ship == ship && d.ask == ask)
        {
            self.modal.day_reads.push(DayRead {
                ship,
                ask: ask.clone(),
                idle: 0,
            });
        }
        self.modal_wait(ship, unit, used, ask, pending);
        None
    }

    /// Последняя временная правка этого игрока. Удаляется вместе с конкретным ожиданием.
    pub fn ui_pending(&self, player: PlayerId) -> Option<&UiPending> {
        let ship = self.players.get(&player)?.ship;
        self.modal
            .waits
            .iter()
            .rev()
            .filter(|w| w.ship == ship)
            .find_map(|w| w.pending.as_deref())
    }

    fn modal_wait(
        &mut self,
        ship: ShipId,
        unit: Unit,
        answers: Vec<(ShipId, Ask, Value)>,
        ask: Ask,
        pending: Option<Box<UiPending>>,
    ) {
        let id = self.modal.next_id + 1;
        self.modal.next_id = id;
        self.modal.waits.push(Wait {
            id,
            ship,
            unit,
            answers,
            ask,
            pending,
        });
    }

    /// Команды, которые сами не запускают код модов. Общая часть команды
    /// может закрыть покупку корпуса (событие 43) или выдать отложенный квест (OnSave).
    /// Для них и для новых видов команд сохраняем обычный откат.
    fn without_script_windows(&self, player: PlayerId, cmd: &Command) -> bool {
        matches!(cmd,
            Command::MoveTo { .. } | Command::MoveClick { .. } | Command::MoveStar { .. }
            | Command::Stop | Command::Land { .. } | Command::LandAt { .. } | Command::Dock { .. }
            | Command::Jump { .. } | Command::Hole { .. } | Command::BreakFlight
            | Command::Attack { .. } | Command::CeaseFire | Command::AimWeapon { .. }
            | Command::ClearWeaponTarget { .. } | Command::ClearTargets | Command::Pursue { .. }
            | Command::PursueStop | Command::Follow { .. }
            | Command::Ready(_) | Command::ReadyNoFlight
            | Command::DeleteMessage { .. } | Command::DeleteMessageAt { .. }
            | Command::ReadMessage { .. } | Command::RewardsSwap { .. } | Command::RewardsVisible { .. }
        ) && self.players.get(&player).is_some_and(|p| p.hull_note.is_none())
          // У пристыкованного «готов» может вызвать автосохранение перед вылетом с базы.
          && (!matches!(cmd, Command::Ready(true)) || self.players.get(&player)
              .and_then(|p| self.ships.get(&p.ship)).is_some_and(|s| s.docked.is_none()))
          && self.script_requests.is_empty()
          && !self.bridges.values().any(|b| b.pending)
    }

    /// Команда игрока под окнами; ждёт окно — `Ok` (команда исполнится после ответа).
    pub(crate) fn apply_modal(&mut self, player: PlayerId, cmd: &Command) -> Result<(), Reject> {
        if let Command::UiCode {
            form, node, kind, ..
        } = cmd
        {
            // Кода у элемента нет — и копия мира не нужна.
            if self.ui_code_srcs(form, *node, *kind).is_empty() {
                return Ok(());
            }
            let mine = |w: &&Wait| matches!(&w.unit, Unit::Cmd(p, _) if *p == player);
            if self.modal.waits.iter().filter(mine).count() >= WAITS_MAX {
                return Err(Reject::NoScriptAsk);
            }
        }
        if self.without_script_windows(player, cmd) {
            return self.apply_plain(player, cmd);
        }
        if let Command::ShipForm { mode, .. } = cmd {
            self.modal.rebuild.retain(|(p, _)| *p != player);
            if *mode == crate::act_screens::SHIP_FORM_AGAIN && self.use_code_waits(player) {
                self.modal.rebuild.push((player, cmd.clone()));
                return Ok(());
            }
        }
        self.modal_unit(Unit::Cmd(player, cmd.clone()), Vec::new(), |w| {
            w.apply_plain(player, cmd)
        })
        .unwrap_or(Ok(()))
    }

    /// Код применения предмета (`OnUseCode`) игрока `player` стоит на вопросе.
    fn use_code_waits(&self, player: PlayerId) -> bool {
        self.modal
            .waits
            .iter()
            .any(|w| matches!(&w.unit, Unit::Cmd(p, Command::UseItem { .. }) if *p == player))
    }

    /// Код применения дошёл до конца — отложенная перестройка экрана корабля.
    fn rebuild_after_use(&mut self, player: PlayerId) {
        if self.use_code_waits(player) {
            return;
        }
        if let Some(k) = self.modal.rebuild.iter().position(|(p, _)| *p == player) {
            let (_, cmd) = self.modal.rebuild.remove(k);
            let _ = self.apply_modal(player, &cmd);
        }
    }

    /// Сутки под окнами (сервер): окно без ответа — сутки не посчитаны (`None`), мир как до них; после ответа — те же
    /// сутки заново с ответами.
    pub fn try_next_day_with(&mut self, brain: &mut dyn Brain) -> Option<DayResult> {
        let answers = std::mem::take(&mut self.modal.resume_day);
        if answers.is_empty() && self.modal.ahead.is_empty() && self.modal.on && self.modal.scripts
        {
            self.modal.ahead_ids.clear();
            for d in self.modal.day_reads.clone() {
                if self.ships.contains_key(&d.ship) {
                    self.modal_wait(d.ship, Unit::Day, Vec::new(), d.ask, None);
                    self.modal.ahead_ids.push(self.modal.next_id);
                }
            }
            if !self.modal.ahead_ids.is_empty() {
                return None;
            }
        }
        self.modal_unit(Unit::Day, answers, |w| w.next_day_with(brain))
    }

    /// Открыта ли у корабля игрока `ship` карта галактики в режиме 0: скрипт ждёт закрытия `RunChildForm('Galaxy')` или
    /// сменил экран на карту `FormChange('Galaxy')`.
    pub(crate) fn map_teleport_open(&self, ship: ShipId) -> bool {
        self.modal.map_teleport.contains(&ship)
            || self.modal.waits.iter().any(|w| {
                w.ship == ship
                    && matches!(&w.ask, Ask::Ui { func, args } if opens_teleport_map(func, args))
            })
    }

    /// Ждёт ли хоть одно окно (ход стоит).
    pub fn modal_waiting(&self) -> bool {
        !self.modal.waits.is_empty()
    }

    /// Ответ игрока `player` на окно `id`: команда — повтор сразу, сутки — при следующем расчёте суток.
    pub(crate) fn modal_answer(
        &mut self,
        player: PlayerId,
        id: u64,
        a: &Answer,
    ) -> Result<(), Reject> {
        let ship = self.players.get(&player).ok_or(Reject::NoPlayer)?.ship;
        let Some(k) = self
            .modal
            .waits
            .iter()
            .position(|w| w.id == id && w.ship == ship)
        else {
            return Err(Reject::NoScriptAsk);
        };
        let w = self.modal.waits.remove(k);
        self.answer_wait(w, a)
    }

    /// Ответ на окно `id` без проверки игрока (сервер: игрок не в сети, таймер хода). `false` — такого окна нет.
    pub fn modal_answer_id(&mut self, id: u64, a: &Answer) -> bool {
        let Some(k) = self.modal.waits.iter().position(|w| w.id == id) else {
            return false;
        };
        let w = self.modal.waits.remove(k);
        let _ = self.answer_wait(w, a);
        true
    }

    /// Ответ на окно суток получен — сутки ждут повторного расчёта.
    pub fn modal_day_pending(&self) -> bool {
        !self.modal.resume_day.is_empty() || !self.modal.ahead.is_empty()
    }

    /// Номер последнего заведённого ожидания (новые ожидания — с номерами больше).
    pub fn modal_last_id(&self) -> u64 {
        self.modal.next_id
    }

    /// Ответ на ожидание `w`: итог повторённой команды (окно снова ждёт — `Ok`).
    fn answer_wait(&mut self, w: Wait, a: &Answer) -> Result<(), Reject> {
        let mut answers = w.answers;
        let v = w.ask.value(a);
        if let Some(k) = self.modal.ahead_ids.iter().position(|&id| id == w.id) {
            self.modal.ahead_ids.remove(k);
            self.modal.ahead.push((w.ship, w.ask, v));
            return Ok(());
        }
        answers.push((w.ship, w.ask.kept(), v));
        match w.unit {
            Unit::Day => {
                self.modal.resume_day = answers;
                Ok(())
            }
            Unit::Cmd(p, cmd) => {
                let r = self
                    .modal_unit(Unit::Cmd(p, cmd.clone()), answers, |w| {
                        w.apply_plain(p, &cmd)
                    })
                    .unwrap_or(Ok(()));
                if matches!(cmd, Command::UseItem { .. }) {
                    self.rebuild_after_use(p);
                }
                r
            }
        }
    }

    /// Таймер хода истёк: всем окнам — «отмена» (как `Esc` на оклик, `hail.rs`).
    pub fn modal_timeout(&mut self) {
        // Окна подряд в одной единице — каждое «отменой»; предел — от вечного цикла окон в коде скрипта.
        for _ in 0..256 {
            if self.modal.waits.is_empty() {
                return;
            }
            let w = self.modal.waits.remove(0);
            let _ = self.answer_wait(w, &Answer::Cancel);
        }
        self.script_log
            .push("окна скрипта: 256 «отмен» подряд — ожидания сняты".into());
        self.modal.waits.clear();
    }

    /// Чужой корабль `x`, который сейчас показывает `FormChange('Ship', x)` игроку корабля `sid`: код
    /// ждёт закрытия экрана, а выбор живёт, пока идёт ожидание. На планете и у станции; корабли игроков не показываются.
    pub fn script_shown_ship(&self, sid: ShipId) -> Option<ShipId> {
        use crate::scripts::{REF_MASK, REF_SHIP};
        let x = self
            .modal
            .waits
            .iter()
            .filter(|w| w.ship == sid)
            .find_map(|w| {
                let Ask::Ui { func, args } = &w.ask else {
                    return None;
                };
                let [form, x] = args.as_slice() else {
                    return None;
                };
                let x = x.parse::<u32>().ok()?;
                (func == "FormChange" && form == "Ship" && x & REF_MASK == REF_SHIP)
                    .then_some(x & !REF_MASK)
            })?;
        let s = self.ships.get(&sid)?;
        let there = !s.hyper && (s.planet.is_some() || s.docked.is_some());
        let own = |k: &Ship| k.human || k.player.is_some();
        (there && self.ships.get(&x).is_some_and(|k| !own(k))).then_some(x)
    }

    /// Включить окна с ожиданием (сервер).
    pub fn modal_enable(&mut self) {
        self.modal.on = true;
    }
}
