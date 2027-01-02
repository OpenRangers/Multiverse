//! Мышь: самый глубокий элемент под точкой — от ближних к дальним; кнопки —
//! «под мышью», «нажата», событие «щелчок» на отпускании; звуки кнопок — событиями; подсказка — `Help` элемента.

use super::{Event, Form, Kind, NodeId};
use mv_core::ml;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

thread_local! {
    /// Номер прохода цикла окна: правило «одно «вверх» за проход». Нет — цикл не идёт (тесты), правила нет.
    static PASS: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Событие кода: форма описания элемента, номер элемента в ней, вид кода.
pub type CodeEvent = (std::sync::Arc<str>, u32, u8);

/// Новый проход цикла окна: накопившиеся сообщения разобраны, часы окна сдвинулись.
pub fn next_pass() {
    PASS.with(|p| p.set(Some(p.get().map_or(0, |n| n.wrapping_add(1)))));
}

/// Какие события кнопки слушает экран.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Listens {
    /// Только «вниз».
    Down,
    /// «Вниз» и «вверх».
    Both,
    /// Только «вверх» или ничего (кнопка мода).
    Up,
}

/// Перечень штатных кнопок, слушающих «вниз»: форма, имя кнопки. Все прочие — [`Listens::Up`].
pub(crate) fn listens(form: &str, name: &str) -> Listens {
    let after = |p: &str| name.strip_prefix(p);
    let digit = |p: &str, lo: u32, hi: u32| {
        after(p)
            .filter(|s| s.len() == 1 || s.len() == 2 && !s.starts_with('0'))
            .and_then(|s| s.parse::<u32>().ok())
            .is_some_and(|n| (lo..=hi).contains(&n))
    };
    let race = || after("Race").is_some_and(|r| !r.is_empty());
    let down = match form {
        "GameSettings" => matches!(name, "FaceLeft" | "FaceRight" | "ButExtended"),
        "SelectFace" => matches!(name, "FaceLeft" | "FaceRight"),
        "EquipmentShop" => matches!(name, "Left" | "Right"),
        "StarMap" | "Film" => name == "CenterShip",
        "Rewards" => matches!(name, "Add" | "Sub"),
        _ => false,
    };
    if down {
        return Listens::Down;
    }
    let both = match form {
        "GameSettings" => {
            race()
                || digit("Char", 1, 5)
                || digit("Skill", 1, 6)
                || digit("Item", 1, 12)
                || digit("Level", 1, 4)
                || name == "LevelUser"
                || digit("ButGroup", 0, 2)
                || (1..=4).any(|l| digit(&format!("Level{l}_"), 0, 7))
        }
        "SelectFace" => race(),
        "CfgSettings" => digit("ButGroup", 0, 3),
        "Ship" => matches!(name, "S_Left" | "S_Right" | "UpRH" | "DownRH") || digit("Compl", 0, 9),
        "StarMap" => digit("PS_W", 0, 4),
        "PlanetQuest" => digit("Style", 1, 99),
        "Count" | "Number" => matches!(name, "Add" | "Sub"),
        "LoadAB" => digit("ButGroup", 0, 1),
        "LoadQuest" => digit("ButGroup", 0, 2),
        "LoadRobot" => digit("ButGroup", 0, 2) || digit("Dif", 1, 3),
        "ModsManager" => digit("ButGroup", 0, 99),
        _ => false,
    };
    if both { Listens::Both } else { Listens::Up }
}

static QUIET: AtomicBool = AtomicBool::new(false);

/// Выполнить `f` без звуков входа и ухода кнопок.
pub fn quiet<R>(f: impl FnOnce() -> R) -> R {
    QUIET.store(true, Ordering::Relaxed);
    let r = f();
    QUIET.store(false, Ordering::Relaxed);
    r
}

impl Form {
    /// Кнопка «под мышью» в точке. Мышь доходит до всех элементов под точкой, и чужие элементы её не
    /// перекрывают: недоступная кнопка и кнопка, чьё движение пропущено (её точка закрыта, [`Form::corner_blocked`]),
    /// не заслоняют кнопку под ними. Из доступных — ближайшая.
    fn button_at(&self, x: i32, y: i32) -> Option<NodeId> {
        if self.nodes.is_empty() {
            return None;
        }
        self.button_in(0, x, y)
    }

    fn button_in(&self, id: NodeId, x: i32, y: i32) -> Option<NodeId> {
        let n = &self.nodes[id];
        if !n.active || !n.clip.has(x, y) {
            return None;
        }
        if n.kind == Kind::Button {
            // `MvInert` — кнопка видна, но мыши не отвечает (нижняя панель под экраном корабля, `planet_ui`).
            return (!super::build::yes(n.param("MvInert"))
                && !n.btn.disable
                && self.graph_hit(id, x, y)
                && !self.corner_blocked(id))
            .then_some(id);
        }
        self.draw_order(id)
            .into_iter()
            .rev()
            .find_map(|c| self.button_in(c, x, y))
    }

    /// Движение мыши кнопка пропускает: при `MouseBlockingTest` (умолчание — да) закрыта точка самой кнопки —
    /// `Pos` на экране без вычета `Sme`, обычно левый верхний угол, — а не точка мыши.
    fn corner_blocked(&self, id: NodeId) -> bool {
        let n = &self.nodes[id];
        n.param("MouseBlockingTest")
            .is_none_or(|v| super::build::yes(Some(v)))
            && self.blocked(id, n.abs.0, n.abs.1)
    }

    /// Точку закрывает включённый элемент с `MouseBlocking`, который ближе элемента `id`.
    fn blocked(&self, id: NodeId, x: i32, y: i32) -> bool {
        let mut up = vec![id];
        while let Some(p) = self.nodes[up[up.len() - 1]].parent {
            up.push(p);
        }
        self.blocker_first(0, &up, x, y) == Some(true)
    }

    /// От ближних к дальним: `Some(true)` — раньше встретился заслоняющий, `Some(false)` — сам элемент `up[0]`.
    fn blocker_first(&self, id: NodeId, up: &[NodeId], x: i32, y: i32) -> Option<bool> {
        if id == up[0] {
            return Some(false);
        }
        let n = &self.nodes[id];
        let over = n.active && n.clip.has(x, y);
        if !over && !up.contains(&id) {
            return None;
        }
        self.draw_order(id)
            .into_iter()
            .rev()
            .find_map(|c| self.blocker_first(c, up, x, y))
            .or_else(|| (over && super::build::yes(n.param("MouseBlocking"))).then_some(true))
    }

    /// Точку закрывает видимая часть формы: кнопка (и выключенная — во время плёнки дня конец хода выключен) или
    /// непрозрачная точка картинки (`Image`, `GAI` с маской). Щелчок туда — форме, не космосу под ней.
    pub fn covers(&self, res: &mut super::res::Res, x: i32, y: i32) -> bool {
        !self.nodes.is_empty() && self.covers_in(0, res, x, y)
    }

    fn covers_in(&self, id: NodeId, res: &mut super::res::Res, x: i32, y: i32) -> bool {
        let n = &self.nodes[id];
        if !n.active || !n.clip.has(x, y) {
            return false;
        }
        match n.kind {
            Kind::Button => {
                return !super::build::yes(n.param("MvInert")) && self.graph_hit(id, x, y);
            }
            Kind::Image | Kind::Gai => {
                let key = n.param("Image").map(super::layout::key_of);
                let key = key
                    .map(|k| super::draw::pack_key(self.size, k).unwrap_or_else(|| k.to_string()));
                if let Some(k) = key
                    && let Some(p) = res.pic(&k)
                    && p.sheet.is_none()
                    && let Some(m) = p.mask.as_ref()
                {
                    let (dx, dy) = (x - n.rect.x, y - n.rect.y);
                    let hit = if let Some((l, r, right)) =
                        super::draw::slice_columns(n, p.size.0 as i32)
                    {
                        // При узкой рамке края могут перекрыться.
                        (dx < l && m.hit(dx, dy))
                            || (dx >= right && m.hit(r + dx - right, dy))
                            || ((l..right).contains(&dx) && m.hit(l + (dx - l) % (r - l), dy))
                    } else {
                        m.hit(dx, dy)
                    };
                    if hit {
                        return true;
                    }
                }
            }
            _ => {}
        }
        self.draw_order(id)
            .into_iter()
            .any(|c| self.covers_in(c, res, x, y))
    }

    /// Кнопка с `KindHit = Graph` — только по непрозрачным точкам картинок её состояний; масок ещё нет —
    /// прямоугольник.
    /// Точка на видимом элементе: в его рамке и, если у него есть маска картинки, на непрозрачной точке.
    pub fn opaque_at(&self, id: NodeId, x: i32, y: i32) -> bool {
        let n = &self.nodes[id];
        n.active && n.clip.has(x, y) && self.graph_hit(id, x, y)
    }

    fn graph_hit(&self, id: NodeId, x: i32, y: i32) -> bool {
        self.hits
            .borrow()
            .get(&id)
            .is_none_or(|v| v.is_empty() || v.iter().any(|(r, m)| m.hit_in(*r, x, y)))
    }

    fn sound(&mut self, id: NodeId, k: &str) {
        if k != "SoundClick" && QUIET.load(Ordering::Relaxed) {
            return;
        }
        if let Some(s) = self.nodes[id].param(k) {
            let s = s.trim().to_string();
            self.events.push(Event::Sound(s));
        }
    }

    /// Мышь сдвинулась: «под мышью» у доступной кнопки, звуки входа и ухода; ушла с нажатой обычной кнопки —
    /// «нажата» снимается и событие «вверх» отправляется.
    pub fn mouse_move(&mut self, x: i32, y: i32) {
        self.mouse = (x, y);
        self.code_hover_at(x, y);
        let now = self.button_at(x, y);
        if now == self.hover {
            return;
        }
        // Кнопке с закрытым углом движение не приходит: пока мышь над ней, подсветка не снимается.
        if now.is_none()
            && let Some(old) = self.hover
            && self.shown(old)
            && self.nodes[old].clip.has(x, y)
            && self.corner_blocked(old)
        {
            return;
        }
        if let Some(old) = self.hover {
            self.nodes[old].btn.hover = false;
            self.sound(old, "SoundLeave");
            if self.pressed == Some(old) && !self.is_fix(old) {
                self.nodes[old].btn.down = false;
                self.pressed = None;
            }
        }
        if let Some(b) = now {
            self.nodes[b].btn.hover = true;
            self.sound(b, "SoundEnter");
        }
        self.hover = now;
    }

    /// Кнопка действует на нажатие: залипающая или та, у которой экран слушает только «вниз».
    pub(crate) fn acts_on_press(&self, id: NodeId) -> bool {
        self.is_fix(id) || self.listens(id) == Listens::Down
    }

    pub(crate) fn is_fix(&self, id: NodeId) -> bool {
        matches!(
            self.nodes[id].param("Kind").map(str::trim),
            Some("Fix" | "FixDisable")
        )
    }

    /// Левая кнопка вниз: обычная — «нажата», залипающая — переключение.
    pub fn mouse_down(&mut self) {
        // Нажатие проверяет заслонение в точке мыши, при любом `MouseBlockingTest`.
        let Some(b) = self
            .hover
            .filter(|&b| !self.blocked(b, self.mouse.0, self.mouse.1))
        else {
            return;
        };
        if self.is_fix(b) {
            let down = !self.nodes[b].btn.down;
            // У залипающей звук — только когда она становится нажатой; отжатие без звука.
            if down {
                self.sound(b, "SoundClick");
            }
            self.nodes[b].btn.down = down;
            // Код фиксируемой кнопки — при нажатии мыши: на включение и на отжатие, а если экран
            // слушает только «вниз» — лишь на включение.
            if down || self.listens(b) != Listens::Down {
                self.code_press(b);
            }
            if !down {
                self.click(b);
            }
            return;
        }
        self.sound(b, "SoundClick");
        self.nodes[b].btn.down = true;
        self.pressed = Some(b);
        let on = self.listens(b);
        // Действие кнопки, которая слушает только «вниз», — сразу; затем её код.
        if on == Listens::Down {
            self.click(b);
        }
        if on != Listens::Up {
            self.code_press(b);
        }
    }

    /// Мышь отпущена не здесь (окно потеряло фокус): нажатая кнопка поднимается без щелчка.
    pub fn release_mouse(&mut self) {
        if let Some(b) = self.pressed.take() {
            self.nodes[b].btn.down = false;
        }
    }

    /// Нажатая кнопка по имени — чтобы вернуть её форме, заполненной заново ([`Form::keep_pressed`]).
    pub fn pressed_name(&self) -> Option<String> {
        self.pressed.map(|b| self.nodes[b].name.clone())
    }

    /// Кнопка `name` той же формы, заполненной между нажатием и отпусканием заново, остаётся нажатой.
    pub fn keep_pressed(&mut self, name: Option<String>) {
        let b = name.and_then(|n| self.find(&n));
        if let Some(b) = b.filter(|&b| !self.nodes[b].btn.disable) {
            self.nodes[b].btn.down = true;
            self.pressed = Some(b);
        }
    }

    /// Щелчки, накопленные нажатием: действия кнопок «на вниз» экран исполняет сразу, не дожидаясь отпускания.
    pub fn press_clicks(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        self.events.retain(|e| match e {
            Event::Click(n) => {
                out.push(n.clone());
                false
            }
            Event::Sound(_) => true,
        });
        out
    }

    /// Левая кнопка вверх над той же кнопкой: «нажата» снимается, событие «щелчок». Код `OnPressCode` идёт и
    /// при отпускании, начатом не на этой кнопке. За один проход цикла окна засчитывается одно
    /// отпускание: второе не даёт ни щелчка, ни кода. Кнопку мода экран не слушает —
    /// правило её не касается, и другим кнопкам её отпускание не мешает.
    pub fn mouse_up(&mut self) {
        let pressed = self.pressed.take();
        if let Some(b) = pressed {
            self.nodes[b].btn.down = false;
        }
        // Место, закрытое другим элементом, не нажимается.
        let over = (self.hover).filter(|&b| !self.blocked(b, self.mouse.0, self.mouse.1));
        // Кнопка «только на вниз» отпускания не слышит; ставшая недоступной при нажатии (`Style<n>`) — тоже.
        let Some(b) = over.filter(|&b| {
            !self.is_fix(b) && !self.nodes[b].btn.disable && self.listens(b) != Listens::Down
        }) else {
            return;
        };
        if !super::build::yes(self.nodes[b].param("MvOwn"))
            && let Some(now) = PASS.with(Cell::get)
            && self.up_pass.replace(now) == Some(now)
        {
            return;
        }
        if pressed == Some(b) {
            self.click(b);
            // Обработчик оборвал раздачу — кода этой кнопки нет.
            if self.breaks(b) {
                return;
            }
        }
        self.code_press(b);
    }

    /// Штатные кнопки, чьё «вверх» обрывает раздачу всегда. Кто обрывает её при
    /// условии (экран корабля, отказ прыжка, ответы разговора), — сами экраны, [`Form::cut_press`].
    fn breaks(&self, id: NodeId) -> bool {
        let n = &self.nodes[id];
        let form = n.code.as_ref().map_or(self.screen.as_str(), |c| &*c.0);
        matches!(
            (form, n.name.as_str()),
            ("AB", "ButPlay" | "ButPause")
                | ("LoadAB" | "LoadQuest", "ButStart")
                | ("GameEnd", "Ok")
                | ("GameSettings", "LevelOpen" | "LevelClose")
                | ("Gov" | "RuinsTalk", "UserMsgAdd")
        )
    }

    /// Обработчик экрана оборвал раздачу этого отпускания: коды нажатия, поставленные после первых `from` событий кода,
    /// не исполнятся.
    pub fn cut_press(&mut self, from: usize) {
        self.cut_code(from, ml::PRESS);
    }

    /// То же для кодов вида `kind`.
    fn cut_code(&mut self, from: usize, kind: u8) {
        let mut i = 0;
        self.code_ev.retain(|&(_, k)| {
            i += 1;
            i <= from || k != kind
        });
    }

    /// Отпускание, которое экран забрал себе и оборвал: ни щелчков, ни кодов нажатия у кнопок.
    pub fn swallow_up(&mut self) {
        let from = self.code_ev.len();
        self.mouse_up();
        self.events.retain(|e| matches!(e, Event::Sound(_)));
        self.cut_press(from);
    }

    /// Что слушает экран у кнопки `id`: форма — описания элемента, а без кода — сама.
    fn listens(&self, id: NodeId) -> Listens {
        let n = &self.nodes[id];
        listens(
            n.code.as_ref().map_or(self.screen.as_str(), |c| &*c.0),
            &n.name,
        )
    }

    fn click(&mut self, id: NodeId) {
        let name = self.nodes[id].name.clone();
        self.events.push(Event::Click(name));
    }

    /// Элемент несёт код вида `k`.
    fn has_code(&self, id: NodeId, k: u8) -> bool {
        self.nodes[id]
            .code
            .as_ref()
            .is_some_and(|c| c.2 & (1 << k) != 0)
    }

    /// И у фиксируемой кнопки, чей OnPressCode мог уйти уже при нажатии.
    pub(crate) fn over_press_code(&self) -> bool {
        self.hover.is_some_and(|id| self.has_code(id, ml::PRESS))
    }

    /// Элемент виден: он и все предки включены.
    pub fn shown(&self, id: NodeId) -> bool {
        let mut cur = Some(id);
        while let Some(i) = cur {
            if !self.nodes[i].active {
                return false;
            }
            cur = self.nodes[i].parent;
        }
        true
    }

    /// Код нажатия кнопки — событием кода.
    fn code_press(&mut self, id: NodeId) {
        if self.has_code(id, ml::PRESS) {
            self.code_ev.push((id, ml::PRESS));
        }
    }

    /// Элемент уже рисовали, и сейчас он виден.
    pub(crate) fn was_shown(&self, id: NodeId) -> bool {
        self.drawn.get() && self.shown(id)
    }

    /// Вход и уход мыши у элементов с кодом мыши: видимые элементы под
    /// точкой — против прошлых. Скрытый под мышью остаётся «мышь внутри» до следующего показа: ухода нет, а показали —
    /// нет и входа, пока мышь не выйдет.
    fn code_hover_at(&mut self, x: i32, y: i32) {
        let hover = (1 << ml::ENTER) | (1 << ml::LEAVE);
        let now: Vec<NodeId> = (0..self.nodes.len())
            .filter(|&i| {
                let coded = self.nodes[i].code.as_ref();
                coded.is_some_and(|c| c.2 & hover != 0)
                    && if self.shown(i) {
                        self.nodes[i].clip.has(x, y)
                    } else {
                        self.code_hover.contains(&i)
                    }
            })
            .collect();
        if now == self.code_hover {
            return;
        }
        let old = std::mem::take(&mut self.code_hover);
        for &i in old.iter().filter(|i| !now.contains(i)) {
            if self.has_code(i, ml::LEAVE) {
                self.code_ev.push((i, ml::LEAVE));
            }
        }
        for &i in now.iter().filter(|i| !old.contains(i)) {
            if self.has_code(i, ml::ENTER) {
                self.code_ev.push((i, ml::ENTER));
            }
        }
        self.code_hover = now;
    }

    /// Правая кнопка мыши: видимые элементы с `OnMouseRightClick` под мышью — от дальних к ближним, сначала дети,
    /// потом родитель. На элементе `stop` экран обрывает раздачу: ему самому, его детям, более
    /// близким и родителям кода нет.
    pub fn code_right(&mut self, stop: Option<NodeId>) {
        let hits = self.right_hits(stop);
        self.code_ev
            .extend(hits.into_iter().map(|i| (i, ml::RIGHT)));
    }

    /// Коды правой кнопки, поставленные [`Form::code_right`] после первых `from` событий, действие экрана оборвало:
    /// остаются первые `kept` — тех, кого раздача прошла до места действия ([`Form::right_hits`]).
    pub fn cut_right(&mut self, from: usize, kept: usize) {
        self.cut_code(from + kept, ml::RIGHT);
    }

    /// Элементы, которым правая кнопка дала бы код при обрыве на `stop`, по порядку раздачи.
    pub fn right_hits(&self, stop: Option<NodeId>) -> Vec<NodeId> {
        let mut hits = Vec::new();
        if !self.nodes.is_empty() {
            self.right_in(0, stop, &mut hits);
        }
        hits
    }

    /// `false` — раздача оборвана.
    fn right_in(&self, id: NodeId, stop: Option<NodeId>, hits: &mut Vec<NodeId>) -> bool {
        let n = &self.nodes[id];
        if !n.active {
            return true;
        }
        // Обработчик элемента идёт раньше его детей.
        if stop == Some(id)
            || !(self.draw_order(id).into_iter()).all(|c| self.right_in(c, stop, hits))
        {
            return false;
        }
        if self.has_code(id, ml::RIGHT) && n.clip.has(self.mouse.0, self.mouse.1) {
            hits.push(id);
        }
        true
    }

    /// Закрытие окна завершает наведение на видимые элементы.
    /// Сохраняем и движение мыши в последнем кадре. Нажатие, оборвавшее раздачу, сюда не входит.
    pub(crate) fn close_hover_code(&mut self) -> Vec<CodeEvent> {
        for id in std::mem::take(&mut self.code_hover) {
            if !self.shown(id) {
                self.code_hover.push(id);
            } else if self.has_code(id, ml::LEAVE) {
                self.code_ev.push((id, ml::LEAVE));
            }
        }
        self.code_ev
            .retain(|&(_, kind)| matches!(kind, ml::ENTER | ml::LEAVE));
        self.drain_code()
    }

    /// Скрытые элементы закрытого окна, в которых мышь осталась ([`Form::close_hover_code`]): форма описания и номер.
    pub(crate) fn hover_kept(&self) -> Vec<(std::sync::Arc<str>, u32)> {
        (self.code_hover.iter())
            .filter_map(|&i| self.nodes[i].code.as_ref().map(|c| (c.0.clone(), c.1)))
            .collect()
    }

    /// Окно открыто снова: в этих элементах игра по-прежнему числит мышь.
    pub(crate) fn hover_restore(&mut self, kept: &[(std::sync::Arc<str>, u32)]) {
        self.code_hover = (0..self.nodes.len())
            .filter(|&i| {
                let code = self.nodes[i].code.as_ref();
                code.is_some_and(|c| kept.iter().any(|k| k.0 == c.0 && k.1 == c.1))
            })
            .collect();
    }

    /// События кода за кадр: форма описания элемента, номер элемента в ней, вид кода.
    pub fn drain_code(&mut self) -> Vec<CodeEvent> {
        self.take_code(0)
    }

    /// То же — только события, поставленные после первых `from`.
    pub fn take_code(&mut self, from: usize) -> Vec<CodeEvent> {
        (self.code_ev)
            .split_off(from.min(self.code_ev.len()))
            .into_iter()
            .filter_map(|(id, k)| {
                let c = self.nodes.get(id)?.code.as_ref()?;
                Some((c.0.clone(), c.1, k))
            })
            .collect()
    }

    /// Формы описаний, чьи элементы на этой форме несут `OnKey`.
    pub fn key_forms(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for c in self.nodes.iter().filter_map(|n| n.code.as_ref()) {
            if c.2 & (1 << ml::KEY) != 0 && !v.iter().any(|s| *s == *c.0) {
                v.push(c.0.to_string());
            }
        }
        v
    }

    pub fn drop_hover(&mut self) {
        quiet(|| self.mouse_move(-1, -1));
    }

    /// Ключ подсказки (`Help`) под мышью: ближайший элемент с подсказкой или его предок. Поиск идёт сквозь
    /// элементы без `MouseBlocking`, как у кнопок: прозрачная панель во весь экран (`PanelMain` ангара на
    /// глубине −10) подсказку нижних кнопок не закрывает.
    pub fn help_key(&self) -> Option<String> {
        let n = &self.nodes[self.help_node()?];
        n.param("Help").map(|h| h.trim().to_string())
    }

    /// Текст подсказки под мышью: `Help` — всегда ключ `Lang.dat`, читается «как есть» (нет ключа — `[ключ]`);
    /// подсказка, записанная скриптом (`UICheckElement`), — готовый текст.
    pub fn help_text(&self, cfg: &mv_data::cfg::Cfg) -> Option<String> {
        let n = &self.nodes[self.help_node()?];
        let h = n.param("Help")?;
        if n.p.contains_key("MvHelpText") {
            return Some(h.to_string());
        }
        let key = h.trim();
        (!key.is_empty()).then(|| super::build::lang_as_is(cfg, key))
    }

    fn help_node(&self) -> Option<NodeId> {
        if self.nodes.is_empty() {
            return None;
        }
        self.help_in(0, self.mouse.0, self.mouse.1).flatten()
    }

    /// Подсказку дают кнопки и надписи; на экране новой игры — ещё поле имени и портрет.
    fn gives_help(&self, n: &super::Node) -> bool {
        match n.kind {
            Kind::Button => true,
            Kind::Label if !n.p.contains_key("MvOwnEdit") => true,
            _ => {
                self.screen == "GameSettings"
                    && matches!(n.name.as_str(), "PlayerName" | "CaptainI")
            }
        }
    }

    /// `Some(Some(элемент))` — нашлась; `Some(None)` — точку перекрыл элемент с `MouseBlocking`; `None` — дальше.
    fn help_in(&self, id: NodeId, x: i32, y: i32) -> Option<Option<NodeId>> {
        let n = &self.nodes[id];
        if !n.active || !n.clip.has(x, y) {
            return None;
        }
        // У недоступной кнопки подсказки нет; у кнопки по картинке — только над непрозрачными точками.
        if n.kind == Kind::Button && (n.btn.disable || !self.graph_hit(id, x, y)) {
            return None;
        }
        for c in self.draw_order(id).into_iter().rev() {
            if let Some(r) = self.help_in(c, x, y) {
                return Some(r);
            }
        }
        if n.param("Help").is_some() && self.gives_help(n) {
            return Some(Some(id));
        }
        super::build::yes(n.param("MouseBlocking")).then_some(None)
    }
}
