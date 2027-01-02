//! Код интерфейса модов на клиенте: код элементов исполняет сервер, клиент ловит
//! события и показывает своё окно мода.
//!
//! - Штатные экраны: нажатие кнопки с `OnPressCode`, вход и уход мыши у элементов с `OnMouseEnterCode` /
//!   `OnMouseLeaveCode`, правая кнопка у элементов с `OnMouseRightClick`, клавиша у форм с `OnKey` — команда серверу
//!   [`mv_proto::Cmd::UiCode`] (форма и номер элемента в её описании). Экраны без кода событий не шлют.
//! - Своё окно (`OpenCustomForm`): сервер присылает вопрос [`mv_proto::ScriptAsk::Form`] с отличиями окна от описания —
//!   окно открывается поверх экрана и принимает их; событие окна — ответ [`mv_proto::ScriptAnswer::Form`] с вводом
//!   игрока (тексты полей, нажатость фиксируемых кнопок, фокус). Пока сервер не прислал следующий вопрос, события окна
//!   ждут в очереди и уходят по порядку, по одному на вопрос. Закрытое окно ([`mv_proto::ScriptUiEvent::FormClosed`]) — назад на экран под ним. Окно перестало быть
//!   верхним (взлёт, другой экран) — событие закрытия (сервер закрывает с кодом 255). `Esc` у окна без `OnKey` — тоже
//!   закрытие.
//!
//! Смена стиля элемента: параметры
//! нового стиля `ML.<имя>`, поверх — свои параметры элемента из описания. Поле ввода — свой фокус
//! окна, щелчком или `SetFocus`.

use super::{PlanetUi, UiCmd};
use crate::forms::input::CodeEvent;
use crate::forms::redone::{MARKS, Redone, Shown};
use crate::forms::{Form, Kind, NodeId, build};
use mv_core::ml;
use mv_data::cfg::Cfg;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

/// Своё окно мода, код которого исполняет сервер.
pub struct OwnWin {
    pub name: String,
    parent: String,
    /// Вопрос сервера, который ждёт событие окна; `None` — событие ушло, ждём следующий вопрос.
    id: Option<u64>,
    orig: BTreeMap<NodeId, Orig>,
    state: mv_proto::FormState,
    focus: Option<NodeId>,
    caret: usize,
    /// Когда ушло последнее событие (мс экрана).
    sent: u64,
    /// События, случившиеся до следующего вопроса сервера.
    queue: VecDeque<Pend>,
    /// Ввод игрока, ушедший с последним событием: что изменено после — не затирать ответом сервера.
    told: Option<Pend>,
}

/// Ввод сохраняется в момент события, включая клавишу до её обработки полем.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Pend {
    ev: mv_proto::FormEvent,
    edit: Option<(String, String, usize)>,
}

impl Pend {
    /// Учитываем только изменения скрипта, не подменяя снимок более поздним вводом.
    fn update(&mut self, sent: &mv_proto::FormEvent, now: &mv_proto::FormEvent, caret: usize) {
        for (old, new) in sent.texts.iter().zip(&now.texts) {
            if old != new
                && let Some(t) = self.ev.texts.iter_mut().find(|t| t.0 == new.0)
            {
                t.1.clone_from(&new.1);
            }
        }
        for (old, new) in sent.downs.iter().zip(&now.downs) {
            if old != new
                && let Some(d) = self.ev.downs.iter_mut().find(|d| d.0 == new.0)
            {
                d.1 = new.1;
            }
        }
        if sent.focus != now.focus {
            self.ev.focus = now.focus;
        }
        if self.ev.focus == now.focus
            && let Some(edit) = &mut self.edit
        {
            edit.2 = caret;
        }
    }
}

fn edit_key(f: &mut Form, i: NodeId, caret: &mut usize, key: &str, text: &str, keymod: i32) {
    let mut t = f.nodes[i].text.concat();
    let max = f.nodes[i]
        .param("MaxLen")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(256);
    let mut changed = crate::forms::edit::key(&mut t, caret, key, keymod & 1 != 0);
    if !changed && keymod & 6 == 0 {
        for c in text.chars().filter(|c| !c.is_control()) {
            changed |= crate::forms::edit::insert(&mut t, caret, c, max);
        }
    }
    if changed {
        f.nodes[i].text = vec![t];
    }
}

/// Больше событий в очередь не берём: зажатая клавиша при медленной связи копила бы их без конца.
const QUEUE_MAX: usize = 32;

/// Событие — в очередь. Уход мыши с элемента, вход на который ещё не ушёл, снимает этот вход: мышь, проведённая по ряду
/// кнопок, иначе показывала бы их описания ещё секунды.
fn put_event(q: &mut VecDeque<Pend>, p: Pend) {
    if p.ev.kind == ml::LEAVE
        && q.back()
            .is_some_and(|b| b.ev.kind == ml::ENTER && b.ev.node == p.ev.node)
    {
        q.pop_back();
    } else if q.len() < QUEUE_MAX {
        q.push_back(p);
    }
}

/// Исполнится ли ждавшее событие: элемент, который код за это время скрыл, событий не получает, выключенная кнопка —
/// щелчка.
fn alive(f: &Form, p: &Pend) -> bool {
    let p = &p.ev;
    if matches!(p.kind, CLOSE | ml::KEY) {
        return true;
    }
    let id = p.node as usize;
    id < f.nodes.len() && f.shown(id) && !(p.kind == ml::PRESS && f.nodes[id].btn.disable)
}

/// Ввод игрока `was`, изменённый после отправки `told`, — снова в форму, если сервер вернул то, что ему послали.
fn keep_typed(f: &mut Form, told: &mv_proto::FormEvent, was: &mv_proto::FormEvent) {
    let now = form_event(f, None, 0, 0, (0, 0));
    for (id, cur) in &was.texts {
        let of = |ev: &mv_proto::FormEvent| ev.texts.iter().find(|t| t.0 == *id).cloned();
        let sent = of(told);
        if sent.as_ref().is_some_and(|s| s.1 != *cur) && of(&now) == sent {
            f.nodes[*id as usize].text = cur.split("\r\n").map(str::to_string).collect();
        }
    }
    for &(id, cur) in &was.downs {
        let of = |ev: &mv_proto::FormEvent| ev.downs.iter().find(|d| d.0 == id).copied();
        let sent = of(told);
        if sent.is_some_and(|s| s.1 != cur) && of(&now) == sent {
            f.nodes[id as usize].btn.down = cur;
        }
    }
}

/// После смены размера сервер не отвечал: восстанавливаем весь местный ввод, включая кнопки и каретку.
fn restore_input(f: &mut Form, input: mv_proto::FormEvent, caret: usize) {
    for (id, text) in input.texts {
        let i = id as usize;
        if i < f.nodes.len() && is_edit(f, i) {
            f.nodes[i].text = text.split("\r\n").map(str::to_string).collect();
            if input.focus == Some(id) {
                crate::forms::edit::mark(f, i, Some(caret), true);
            }
        }
    }
    for (id, down) in input.downs {
        let i = id as usize;
        if i < f.nodes.len() && f.is_fix(i) {
            f.nodes[i].btn.down = down;
        }
    }
}

/// Сервер молчит дольше — `Esc` закрывает своё окно сам, без его вопроса.
const ASK_WAIT_MS: u64 = 1000;

/// Исходные значения элемента своего окна до отличий сервера.
#[derive(Clone)]
struct Orig {
    active: bool,
    disable: bool,
    down: bool,
    text: Vec<String>,
    image: Option<String>,
    pos: (i32, i32),
    size: (i32, i32),
    depth: f64,
    /// Параметры элемента из описания (стиль и свои) — основа смены стиля.
    p: crate::forms::Params,
    /// Параметры, которые поменяла смена стиля: при следующем наложении возвращаются к описанию.
    styled: BTreeSet<String>,
    /// Что осталось на экране от вида до картинки и размера скрипта.
    redone: Redone,
}

/// Параметры элемента со стилем `name`: параметры `ML.<name>`, поверх — свои параметры описания. Свои — те
/// параметры описания, которых нет в прежнем стиле с тем же значением. У надписи тень и обводка из стиля не читаются. `Style` — новое имя.
fn restyle(
    cfg: &Cfg,
    label: bool,
    p0: &HashMap<String, String>,
    name: &str,
) -> HashMap<String, String> {
    let old = p0
        .get("Style")
        .map(|v| build::style(cfg, v))
        .unwrap_or_default();
    let mut out: HashMap<String, String> = build::style(cfg, name)
        .into_iter()
        .filter(|(k, _)| !(label && (k.starts_with("TextBorder") || k.starts_with("TextShadow"))))
        .collect();
    for (k, v) in p0 {
        if old.get(k) != Some(v) {
            out.insert(k.clone(), v.clone());
        }
    }
    out.insert("Style".into(), name.to_string());
    out
}

/// Событие кода элемента штатного экрана — серверу командой [`mv_proto::Cmd::UiCode`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiCodeOut {
    pub form: String,
    pub node: u32,
    pub kind: u8,
    pub key: i32,
    pub keymod: i32,
}

fn is_edit(f: &Form, id: NodeId) -> bool {
    f.nodes[id].p.contains_key("MvOwnEdit")
}

// Слой форм рисует текст и каретку у Label с признаком MvEdit.
// Сохраняем индекс исходного Edit для фокуса и отправки значения скрипту.
// Подготовить и поля без фокуса: при повторном входе сервер заполняет их сам.
fn prepare_edits(f: &mut Form) {
    for id in 0..f.nodes.len() {
        let n = &mut f.nodes[id];
        if matches!(&n.kind, Kind::Other(k) if k == "Edit") {
            n.kind = Kind::Label;
            n.p.insert("MvOwnEdit".into(), "1".into());
            n.p.entry("AlignX".into()).or_insert_with(|| "Left".into());
            n.p.entry("TextColor".into())
                .or_insert_with(|| "0,0,0".into());
            crate::forms::edit::mark(f, id, None, false);
        }
    }
}

/// Наложить отличия своего окна на форму: исходные значения запоминаются при первом наложении, снятые возвращаются.
fn apply(
    res: &mut crate::forms::res::Res,
    f: &mut Form,
    orig: &mut BTreeMap<NodeId, Orig>,
    st: &mv_proto::FormState,
) {
    let want: BTreeMap<NodeId, &mv_proto::FormNode> = st
        .nodes
        .iter()
        .filter(|n| (n.node as usize) < f.nodes.len())
        .map(|n| (n.node as usize, n))
        .collect();
    // Кто был на экране — до правок этого же ответа: он мог показать предка.
    // Окно передаёт только отличия от описания. Сохраняем также исходные
    // поля и фиксаторы до первого ввода игрока, в том числе после resize.
    let input = (0..f.nodes.len())
        .filter(|&i| is_edit(f, i) || (f.nodes[i].kind == Kind::Button && f.is_fix(i)));
    let ids: BTreeMap<NodeId, bool> = orig
        .keys()
        .chain(want.keys())
        .copied()
        .chain(input)
        .map(|id| (id, f.was_shown(id)))
        .collect();
    for (id, live) in ids {
        let was = Shown::of(&f.nodes[id], live);
        let n = &mut f.nodes[id];
        let o = orig.entry(id).or_insert_with(|| Orig {
            active: n.active,
            disable: n.btn.disable,
            down: n.btn.down,
            text: n.text.clone(),
            image: n.p.get("Image").cloned(),
            pos: n.pos,
            size: n.size,
            depth: n.depth,
            p: n.p.clone(),
            styled: BTreeSet::new(),
            redone: Redone::default(),
        });
        for k in std::mem::take(&mut o.styled) {
            match o.p.get(&k) {
                Some(v) => n.p.insert(k, v.clone()),
                None => n.p.remove(&k),
            };
        }
        n.active = o.active;
        n.btn.disable = o.disable;
        n.btn.down = o.down;
        n.text = o.text.clone();
        match &o.image {
            Some(v) => n.p.insert("Image".into(), v.clone()),
            None => n.p.remove("Image"),
        };
        n.p.remove("MvRescale");
        n.pos = o.pos;
        n.depth = o.depth;
        let base = o.image.as_deref();
        let Some(s) = want.get(&id) else {
            o.redone.size(n, o.size, None, was, res);
            if let Some(v) = base.filter(|_| o.redone.has_path()) {
                o.styled.extend(MARKS.map(String::from));
                o.redone.image(n, base, v, live);
            }
            continue;
        };
        if let Some(name) = s.style.as_deref() {
            let label = n.kind == Kind::Label;
            let t = restyle(&res.cfg, label, &o.p, name);
            let keys: BTreeSet<String> = t.keys().chain(o.p.keys()).cloned().collect();
            for k in keys {
                let (want_v, base) = (t.get(&k), o.p.get(&k));
                if want_v == base {
                    continue;
                }
                match want_v {
                    Some(v) => n.p.insert(k.clone(), v.clone()),
                    None => n.p.remove(&k),
                };
                o.styled.insert(k);
            }
        }
        if let Some(v) = s.active {
            n.active = v;
        }
        if let Some(v) = s.disable {
            n.btn.disable = v;
        }
        if let Some(v) = s.down {
            n.btn.down = v;
        }
        if let Some(t) = &s.text {
            n.text = t
                .split('\n')
                .map(|l| l.trim_end_matches('\r').to_string())
                .collect();
        }
        if let Some(v) = &s.image {
            // У буфера картинка — от `Rescale`: вписать в элемент.
            if n.kind == crate::forms::Kind::GraphBuf {
                n.p.insert("MvRescale".into(), v.clone());
            } else {
                o.styled.extend(MARKS.map(String::from));
                o.redone.image(n, base, v, live);
            }
        } else if let Some(v) = base.filter(|_| o.redone.has_path()) {
            // Код вернул картинку описания: она тоже создана заново.
            o.styled.extend(MARKS.map(String::from));
            o.redone.image(n, base, v, live);
        }
        if let Some(v) = s.pos {
            n.pos = v;
        }
        o.redone.size(n, o.size, s.size, was, res);
        if let Some(v) = s.depth {
            n.depth = f64::from(v);
        }
    }
    f.relayout();
}

/// Событие своего окна с вводом игрока.
fn form_event(
    f: &Form,
    focus: Option<NodeId>,
    kind: u8,
    node: u32,
    key: (i32, i32),
) -> mv_proto::FormEvent {
    let mut texts = Vec::new();
    let mut downs = Vec::new();
    for (i, n) in f.nodes.iter().enumerate() {
        if is_edit(f, i) {
            texts.push((i as u32, n.text.join("\r\n")));
        }
        if n.kind == Kind::Button && f.is_fix(i) {
            downs.push((i as u32, n.btn.down));
        }
    }
    mv_proto::FormEvent {
        kind,
        node,
        key: key.0,
        keymod: key.1,
        texts,
        downs,
        focus: focus.map(|f| f as u32),
        film: false,
    }
}

impl PlanetUi {
    /// Своё окно открыто и верхнее.
    pub fn own_shown(&self) -> bool {
        self.own
            .as_ref()
            .is_some_and(|o| o.name == self.screen && self.form.is_some())
    }

    /// Ждёт ли своё окно события для вопроса `id`.
    pub(super) fn own_waits(&self, id: u64) -> bool {
        self.own.as_ref().is_some_and(|o| o.id == Some(id))
    }

    /// Окно больше не ответит на свой вопрос (его сменило другое, сервер его закрыл) — «закрыто» (код 255).
    fn own_drop(&mut self) {
        if let Some(id) = self.own.as_mut().and_then(|o| o.id.take()) {
            let ev = mv_proto::FormEvent {
                kind: CLOSE,
                ..Default::default()
            };
            self.script_answers
                .push((id, mv_proto::ScriptAnswer::Form(ev)));
        }
    }

    /// Вопрос своего окна `id` (протокол 139): окно `name` поверх экрана (если ещё не оно), отличия — на него.
    pub fn own_ask(&mut self, size: (i32, i32), id: u64, name: &str, st: &mv_proto::FormState) {
        if !self.own_waits(id) {
            self.own_drop();
        }
        if !self.own_shown() || self.own.as_ref().is_some_and(|o| o.name != name) {
            let parent = match &self.own {
                Some(o) if self.own_shown() => o.parent.clone(),
                _ => self.top_screen(),
            };
            if self.screen != name || self.form.is_none() {
                self.open_over(name, size, true);
            }
            // open_over может сохранить прежнюю форму или перенаправить в Gov.
            if self.screen != name || self.form.as_ref().is_none_or(|f| f.screen != name) {
                self.script_answers
                    .push((id, mv_proto::ScriptAnswer::Cancel));
                return;
            }
            if let Some(f) = self.form.as_mut() {
                prepare_edits(f);
            }
            self.own = Some(OwnWin {
                name: name.to_string(),
                parent,
                id: None,
                orig: BTreeMap::new(),
                state: mv_proto::FormState::default(),
                focus: None,
                caret: 0,
                sent: 0,
                queue: VecDeque::new(),
                told: None,
            });
        }
        let (Some(o), Some(f)) = (self.own.as_mut(), self.form.as_mut()) else {
            // Описания окна у клиента нет — окно не открылось: ответ сразу, иначе партия стоит.
            self.own = None;
            self.script_answers
                .push((id, mv_proto::ScriptAnswer::Cancel));
            return;
        };
        let was = form_event(f, o.focus, 0, 0, (0, 0));
        o.state.clone_from(st);
        apply(&mut self.res, f, &mut o.orig, st);
        let mut focus = st.focus.map(|v| v as usize).filter(|&i| i < f.nodes.len());
        let mut edited = None;
        if let Some(p) = o.told.take() {
            let told = &p.ev;
            // Сначала OnKey сервера, затем та же клавиша у поля, выбранного кодом.
            let mut caret = o.caret;
            if let Some((key, text, before)) = p.edit
                && let Some(i) = focus.filter(|&i| is_edit(f, i))
            {
                caret = if st.focus == told.focus {
                    before
                } else {
                    f.nodes[i].text.concat().chars().count()
                };
                edit_key(f, i, &mut caret, &key, &text, told.keymod);
                edited = Some((i, caret));
            }
            if !o.queue.is_empty() {
                let now = form_event(f, focus, 0, 0, (0, 0));
                for pending in &mut o.queue {
                    pending.update(told, &now, caret);
                }
            }
            keep_typed(f, told, &was);
            // Поле, выбранное после отправки, остаётся выбранным.
            if was.focus != told.focus && st.focus == told.focus {
                focus = o.focus;
            }
        }
        if focus != o.focus {
            if let Some(old) = o.focus {
                crate::forms::edit::mark(f, old, None, false);
            }
            o.focus = focus;
            o.caret = focus.map_or(0, |i| f.nodes[i].text.concat().chars().count());
        }
        if let Some(i) = o.focus.filter(|&i| is_edit(f, i)) {
            if let Some((_, caret)) = edited.filter(|v| v.0 == i) {
                o.caret = caret;
            }
            o.caret = o.caret.min(f.nodes[i].text.concat().chars().count());
            crate::forms::edit::mark(f, i, Some(o.caret), true);
        }
        o.id = Some(id);
        // Случившееся за время ответа — следующим событием.
        while let (Some(o), Some(f)) = (self.own.as_mut(), self.form.as_ref())
            && o.id.is_some()
            && let Some(p) = o.queue.pop_front()
        {
            if alive(f, &p) {
                self.own_send(p);
            }
        }
    }

    /// Своя форма получила новый размер. Вопрос, очередь и ввод между двумя ответами остаются прежними.
    pub(super) fn own_resize(&mut self, size: (i32, i32)) {
        let (Some(o), Some(f)) = (&self.own, &self.form) else {
            return;
        };
        let input = form_event(f, o.focus, 0, 0, (0, 0));
        let name = o.name.clone();
        self.open_over(&name, size, true);
        if let (Some(o), Some(f)) = (&mut self.own, &mut self.form) {
            prepare_edits(f);
            o.orig.clear();
            apply(&mut self.res, f, &mut o.orig, &o.state);
            restore_input(f, input, o.caret);
        }
    }

    /// Вопрос `id` больше не ждёт (таймер хода, ответ ушёл).
    pub fn own_done(&mut self, id: u64) {
        if let Some(o) = self.own.as_mut()
            && o.id == Some(id)
        {
            o.id = None;
        }
    }

    /// Сервер закрыл своё окно `name`: назад на экран под ним.
    pub fn own_closed(&mut self, name: &str) {
        if self.own.as_ref().is_none_or(|o| o.name != name) {
            return;
        }
        let shown = self.own_shown();
        self.own_drop();
        let o = self.own.take().expect("есть");
        if !shown {
            return;
        }
        if o.parent.is_empty() || o.parent == "Galaxy" {
            self.close();
        } else {
            let size = self.form.as_ref().map_or((1024, 768), |f| f.size);
            self.open(&o.parent, size);
        }
    }

    /// Сервер окно больше не ведёт: закрыть самим.
    pub(super) fn own_stale(&mut self) {
        if let Some(o) = self.own.as_ref().filter(|o| o.id.is_none()) {
            let name = o.name.clone();
            self.own_closed(&name);
        }
    }

    /// Партия пришла целиком заново (вход, откат): вопросы прежнего мира никто не ждёт — их окна закрыты, ответов нет.
    pub fn script_reset(&mut self) {
        self.script_win = None;
        self.cheat_ask = None;
        self.script_queue.clear();
        self.child_wait.clear();
        if let Some(o) = self.own.as_mut() {
            o.id = None;
        }
        self.own_stale();
        self.script_answers.clear();
        self.talk_refused();
    }

    /// Событие своего окна — ответом серверу, а вопроса ещё нет — в очередь.
    fn own_event(&mut self, kind: u8, node: u32, key: (i32, i32)) {
        let (Some(o), Some(f)) = (self.own.as_mut(), self.form.as_ref()) else {
            return;
        };
        let ev = form_event(f, o.focus, kind, node, key);
        self.own_enqueue(Pend { ev, edit: None });
    }

    fn own_enqueue(&mut self, mut p: Pend) {
        let Some(o) = self.own.as_mut() else { return };
        p.ev.film = self.film_on;
        if o.id.is_none() {
            put_event(&mut o.queue, p);
        } else {
            self.own_send(p);
        }
    }

    /// Событие — ответом на вопрос, который ждёт.
    fn own_send(&mut self, p: Pend) {
        let Some(o) = self.own.as_mut() else { return };
        let Some(id) = o.id.take() else { return };
        o.sent = self.now;
        self.script_answers
            .push((id, mv_proto::ScriptAnswer::Form(p.ev.clone())));
        o.told = Some(p);
    }

    /// Уход мыши ещё относится к прежнему экрану, даже если к отправке уже открыт другой.
    pub(super) fn close_hover_code(&mut self, screen: &str) {
        if let Some(f) = &mut self.form
            && f.screen == screen
            && ml::runs_code(screen)
        {
            push_ev(&mut self.ui_keys, screen, f.close_hover_code());
            let kept = f.hover_kept();
            if kept.is_empty() {
                self.hover_kept.remove(screen);
            } else {
                self.hover_kept.insert(screen.to_string(), kept);
            }
        }
    }

    /// Игровое меню принимает код, пока его не перекрыло другое окно.
    fn menu_receives_code(&self) -> bool {
        self.game_menu.as_ref().is_some_and(|m| !m.asking())
            && self.script_win.is_none()
            && self.script_video.is_none()
            && self.intro.is_none()
            && self.quick.is_none()
            && self.sub_msg.is_none()
            && self.sub_win.is_none()
            && self.save_ask.is_none()
            && self.save_win.is_none()
            && self.game_end.is_none()
            && self.game_load.is_none()
            && self.space_load.is_none()
    }

    pub fn menu_key_code(&mut self, code: &str, phys: Option<&str>, keymod: i32) {
        if self.menu_receives_code()
            && let Some(key) = phys.and_then(ml::vk_physical).or_else(|| ml::vk_code(code))
            && let Some(menu) = &self.game_menu
            && menu.form.key_forms().iter().any(|form| form == "GameMenu")
        {
            self.ui_keys.push(UiCodeOut {
                form: "GameMenu".into(),
                node: 0,
                kind: ml::KEY,
                key,
                keymod,
            });
        }
    }

    pub fn menu_right_code(&mut self) {
        if self.menu_receives_code()
            && let Some(menu) = &mut self.game_menu
        {
            menu.form.code_right(None);
        }
    }

    /// События кода элементов меню игры — к отправке: кнопки модов в нём. Зовётся и перед закрытием меню: код закрывшей его кнопки не теряется.
    pub(super) fn menu_code(&mut self) {
        if let Some(m) = self.game_menu.as_mut() {
            push_ev(&mut self.ui_keys, "GameMenu", m.form.drain_code());
        }
    }

    /// События кода элементов за кадр: своего окна — ответом серверу, штатных экранов — командами.
    pub fn take_ui_code(&mut self) -> Vec<UiCodeOut> {
        // Своё окно ждёт, а верхнее уже не оно — закрытие (сервер закроет с кодом 255).
        if self.own.as_ref().is_some_and(|o| o.id.is_some()) && !self.own_shown() {
            self.own_drop();
            self.own = None;
        }
        let top = self.top_screen();
        let cur = if top.is_empty() {
            "StarMap".to_string()
        } else {
            top
        };
        let own = self.own_shown();
        self.menu_code();
        let mut out = std::mem::take(&mut self.ui_keys);
        // Обработчик вернулся из окна, раздача не оборвана — его коды уходят.
        if !self.asking() {
            let held = std::mem::take(&mut self.held_code);
            push_ev(&mut out, &cur, held.into_iter().map(|(c, _)| c).collect());
        }
        let screen_ev = self
            .form
            .as_mut()
            .map(|f| f.drain_code())
            .unwrap_or_default();
        if own {
            let name = self
                .own
                .as_ref()
                .map(|o| o.name.clone())
                .unwrap_or_default();
            for (form, node, kind) in screen_ev {
                if *form == *name {
                    self.own_event(kind, node, (0, 0));
                }
            }
        } else {
            push_ev(&mut out, &cur, screen_ev);
        }
        let gal = self
            .galaxy
            .as_mut()
            .map(|f| f.drain_code())
            .unwrap_or_default();
        push_ev(&mut out, "Galaxy", gal);
        let hud = self
            .hud
            .as_mut()
            .map(|f| f.drain_code())
            .unwrap_or_default();
        push_ev(&mut out, &cur, hud);
        out
    }

    /// Клавиша: своё окно забирает все клавиши (поле ввода в фокусе, `OnKey` окна, `Esc` без `OnKey` —
    /// закрытие) — `true`; иначе `OnKey` форм на экране — командой серверу, клавиша идёт дальше — `false`.
    pub fn ui_code_key(&mut self, key: &str, phys: Option<&str>, text: &str, keymod: i32) -> bool {
        // Код `KEY` — по физической клавише, имя символа — запасной путь.
        let vk = phys.and_then(ml::vk_physical).or_else(|| ml::vk_code(key));
        if self.own_shown() {
            if self.script_win.is_some() {
                return false;
            }
            let has_key = self
                .form
                .as_ref()
                .is_some_and(|f| !f.key_forms().is_empty());
            let late = (self.own.as_ref())
                .is_some_and(|o| o.id.is_none() && self.now >= o.sent.saturating_add(ASK_WAIT_MS));
            if key == "Escape" && late {
                self.own_stale();
            } else if key == "Escape" && !has_key {
                self.own_event(CLOSE, 0, (0, 0));
            } else if let (true, Some(vk)) = (has_key, vk) {
                if let (Some(o), Some(f)) = (&self.own, &self.form) {
                    self.own_enqueue(Pend {
                        ev: form_event(f, o.focus, ml::KEY, 0, (vk, keymod)),
                        edit: Some((key.into(), text.into(), o.caret)),
                    });
                }
            } else if let (Some(o), Some(f)) = (&mut self.own, &mut self.form)
                && let Some(i) = o.focus.filter(|&i| is_edit(f, i))
            {
                edit_key(f, i, &mut o.caret, key, text, keymod);
                crate::forms::edit::mark(f, i, Some(o.caret), true);
            }
            return true;
        }
        let top = self.top_screen();
        let cur = if top.is_empty() {
            "StarMap"
        } else {
            top.as_str()
        };
        let Some(vk) = vk.filter(|_| ml::runs_code(cur)) else {
            return false;
        };
        let mut forms: Vec<String> = Vec::new();
        for f in [
            self.form.as_ref(),
            self.galaxy.as_ref().filter(|_| self.gal_open),
            self.hud.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            for name in f.key_forms() {
                if name == cur && !forms.contains(&name) {
                    forms.push(name);
                }
            }
        }
        // Вид системы: форма `ML.StarMap` у клиента не целиком (панель действий пересажена), её `OnKey` — по описанию.
        if top.is_empty() {
            let has = *self.starmap_key.get_or_insert_with(|| {
                build::build(&self.res.cfg, "StarMap").is_some_and(|f| !f.key_forms().is_empty())
            });
            if has && !forms.iter().any(|f| f == "StarMap") {
                forms.push("StarMap".into());
            }
        }
        for form in forms {
            self.ui_keys.push(UiCodeOut {
                form,
                node: 0,
                kind: ml::KEY,
                key: vk,
                keymod,
            });
        }
        false
    }

    /// Правая кнопка мыши: элементы с `OnMouseRightClick` под мышью; `hud` — у панели экрана системы.
    pub fn ui_code_right(&mut self, hud: bool) {
        let stop = self.right_break(hud);
        let form = if hud { &mut self.hud } else { &mut self.form };
        if let Some(f) = form {
            f.code_right(stop);
        }
    }

    fn asking(&self) -> bool {
        self.msg.is_some() || self.count.is_some() || self.cham.is_some()
    }

    /// Обработчик экрана корабля открыл окно: коды, поставленные после первых `from`, ждут его ответа. Первые `kept` из них стояли в очереди раньше обработчика — их ответ не снимет.
    pub(super) fn hold_code(&mut self, from: usize, kept: usize) {
        if self.screen == "Ship"
            && self.asking()
            && let Some(f) = self.form.as_mut()
        {
            let held = f.take_code(from);
            self.held_code
                .extend(held.into_iter().enumerate().map(|(i, c)| (c, i < kept)));
        }
    }

    /// Ответ окна `act`: перестроил или закрыл экран корабля — раздача оборвана, отложенных кодов нет.
    pub(super) fn answer_held(&mut self, act: impl FnOnce(&mut Self) -> Vec<UiCmd>) -> Vec<UiCmd> {
        let told = self.script_out.len();
        let out = act(self);
        if self.ship_broke(told, &out) {
            self.held_code.retain(|(_, kept)| *kept);
        }
        out
    }

    /// Экран закрыт вместе с окном без ответа (срок хода вышел, пошла плёнка): действия, о котором спрашивали, не было —
    /// коды его кнопки не уходят.
    pub(super) fn drop_held(&mut self) {
        if self.asking() {
            self.held_code.retain(|(_, kept)| *kept);
        }
    }

    /// Команды `out` и события скриптов после первых `told` закрывают экран корабля или строят его заново.
    pub(super) fn ship_broke(&self, told: usize, out: &[UiCmd]) -> bool {
        let again = |c: &UiCmd| matches!(c, UiCmd::ShipForm { mode, .. } if *mode == mv_proto::form::SHIP_AGAIN);
        self.screen == "Ship"
            && (self.script_out.iter().skip(told).any(again)
                || (out.iter()).any(|c| {
                    matches!(c, UiCmd::CloseShip) || super::ship_rebuilds(c, &self.ship_view)
                }))
    }

    /// Элемент экрана, на котором правая кнопка обрывает раздачу: значок сообщения нижней панели или
    /// корабль ангара.
    fn right_break(&self, hud: bool) -> Option<crate::forms::NodeId> {
        if self.msg.is_some() || self.count.is_some() {
            return None;
        }
        let f = if hud { &self.hud } else { &self.form }.as_ref()?;
        let name = match crate::screens::messages::under(f) {
            Some((i, _)) => format!("MvMsg{i}"),
            None => format!("MvShip{}", self.hangar_order[self.hangar_hover()?.0]),
        };
        (f.nodes.iter()).rposition(|n| n.name == name && n.active)
    }

    /// Левая кнопка вниз в своём окне: щелчок по полю ввода — фокус ему.
    pub fn own_mouse_down(&mut self) {
        if !self.own_shown() {
            return;
        }
        let (Some(o), Some(f)) = (self.own.as_mut(), self.form.as_mut()) else {
            return;
        };
        let (x, y) = f.mouse;
        let hit = (0..f.nodes.len())
            .rev()
            .find(|&i| is_edit(f, i) && f.shown(i) && f.nodes[i].clip.has(x, y));
        let Some(i) = hit else {
            return;
        };
        if let Some(old) = o.focus.filter(|&old| old != i) {
            crate::forms::edit::mark(f, old, None, false);
        }
        o.focus = Some(i);
        o.caret = f.nodes[i].text.concat().chars().count();
        crate::forms::edit::mark(f, i, Some(o.caret), true);
    }
}

/// Вид события закрытия своего окна (`mv_world::uiform::CLOSE`).
const CLOSE: u8 = 9;

/// События формы — командами, если экран `cur` и форма элемента исполняют код.
fn push_ev(out: &mut Vec<UiCodeOut>, cur: &str, ev: Vec<CodeEvent>) {
    if !ml::runs_code(cur) {
        return;
    }
    for (form, node, kind) in ev {
        if ml::runs_code(&form) {
            out.push(UiCodeOut {
                form: form.to_string(),
                node,
                kind,
                key: 0,
                keymod: 0,
            });
        }
    }
}
