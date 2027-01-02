//! Слой форм: любой экран игры строится из дерева `ML.<экран>` в `Main.dat` копии игрока. Код экранов только привязывает к элементам данные по их именам (`Name`); HD-раскладку дают таблицы
//! привязок по экранам ([`hd`]).
//!
//! Устройство: [`build`] собирает дерево узлов из блоков; [`layout`] считает абсолютные прямоугольники и обрезку;
//! [`draw`] отдаёт тот же список [`crate::gfx::Draw`], что и сцена (конвейер `Sprite`), с обрезкой по родителю на
//! процессоре; [`input`] — мышь и кнопки; [`res`] — картинки и шрифты.

/// Строки текста: деление по `\n`, `\r` в конце строки отбрасывается — тексты `Lang.dat` и сервера идут с переводом
/// строки `\r\n`, клиент принимает и `\n`, и `\r\n`.
pub trait SplitNl {
    fn split_nl(&self) -> impl DoubleEndedIterator<Item = &str>;
}

impl SplitNl for str {
    fn split_nl(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l))
    }
}

/// Отбивка между абзацами своих окон: пустой абзац при переносе строки не даёт, поэтому между ними —
/// строка из пробела, как у метки `<ll>`.
pub fn gaps(text: &str) -> String {
    text.replace("\n\n", "\n \n")
}

/// Метки переноса из строк `Lang.dat`: `<br>` — перевод строки, `<ll>` — пустая строка. Нераскрытую
/// метку шрифт молча пропускает, и строки склеиваются.
pub fn breaks(text: &str) -> String {
    text.replace("<br>", "\n").replace("<ll>", "\n \n")
}

pub mod build;
pub mod draw;
pub mod edit;
pub mod hd;
pub mod input;
pub mod label;
pub mod layout;
pub(crate) mod redone;
pub mod res;

pub mod ui_over;

use std::collections::HashMap;
use std::sync::Arc;

pub type NodeId = usize;

/// Снимок узла для отрисовки делит параметры с формой до первой записи.
/// На обычном кадре достаточно сравнить ссылки, при изменении — содержимое.
#[derive(Clone, Debug, Default)]
pub struct Params(Arc<HashMap<String, String>>);

impl std::ops::Deref for Params {
    type Target = HashMap<String, String>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for Params {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}
impl PartialEq for Params {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}
impl Eq for Params {}
impl From<HashMap<String, String>> for Params {
    fn from(p: HashMap<String, String>) -> Self {
        Self(Arc::new(p))
    }
}

/// Прямоугольник `x, y, w, h` в пикселях экрана.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    /// Пересечение; пустое — нулевого размера.
    pub fn cut(&self, o: &Rect) -> Rect {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }

    pub fn empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    /// Точка внутри.
    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// Вид элемента. У Other сохраняются номер, параметры и дети для обработки конкретным экраном.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Panel,
    Image,
    Button,
    Label,
    Gai,
    GraphBuf,
    Zone,
    Window,
    Frame,
    Other(String),
}

/// Состояние кнопки.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Btn {
    pub down: bool,
    pub disable: bool,
    pub hover: bool,
}

/// Элемент формы.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: Kind,
    pub name: String,
    pub parent: Option<NodeId>,
    /// Дети в порядке загрузки.
    pub children: Vec<NodeId>,
    /// Положение от родителя, глубина, размер, сдвиг начала.
    pub pos: (i32, i32),
    pub depth: f64,
    pub size: (i32, i32),
    pub sme: (i32, i32),
    pub active: bool,
    /// Параметры блока: стиль, затем свои; код экранов меняет их через API.
    pub p: Params,
    /// Строки текста надписи.
    pub text: Vec<String>,
    pub btn: Btn,
    /// Добавлен кодом экрана (картинка-ребёнок), снимается [`Form::clear_added`].
    #[allow(dead_code)]
    pub added: bool,
    /// Картинка буфера, положенная кодом: текстура и размер.
    pub buf: Option<(crate::gfx::TexId, (u32, u32))>,
    /// Код интерфейса элемента: форма описания, номер элемента в ней (`mv_core::ml`) и
    /// биты видов кода (`1 << mv_core::ml::PRESS` …); код исполняет сервер.
    pub code: Option<(std::sync::Arc<str>, u32, u8)>,
    /// Точка, размер и глубина до первой раскладки ([`Form::layout`]): повторная считает от них.
    pub(crate) base: Option<Base>,
    /// Абсолютная точка, прямоугольник и видимая область после обрезки (считает [`layout`]).
    pub abs: (i32, i32),
    pub rect: Rect,
    pub clip: Rect,
}

/// Точка, размер и глубина элемента по данным.
type Base = ((i32, i32), (i32, i32), f64);

impl Node {
    fn new(kind: Kind, parent: Option<NodeId>) -> Self {
        Self {
            kind,
            name: String::new(),
            parent,
            children: vec![],
            pos: (0, 0),
            depth: 0.0,
            size: (0, 0),
            sme: (0, 0),
            active: true,
            p: Params::default(),
            text: vec![],
            btn: Btn::default(),
            added: false,
            buf: None,
            code: None,
            base: None,
            abs: (0, 0),
            rect: Rect::default(),
            clip: Rect::default(),
        }
    }

    pub fn param(&self, k: &str) -> Option<&str> {
        self.p.get(k).map(String::as_str)
    }
}

/// Событие формы для кода экрана.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Нажатие и отпускание над той же кнопкой: имя кнопки.
    Click(String),
    /// Звук по ключу CacheData (`Sound.ButtonClick`).
    Sound(String),
}

/// Картинки состояний кнопки с `KindHit = Graph`: где лежат и их маски.
pub type HitMasks = Vec<(Rect, Arc<res::HitMask>)>;

/// Экран: дерево узлов, размер окна, события.
#[derive(Clone, Debug)]
pub struct Form {
    pub screen: String,
    pub nodes: Vec<Node>,
    /// Размер экрана `W × H`.
    pub size: (i32, i32),
    pub events: Vec<Event>,
    /// Кнопка под мышью и нажатая кнопка.
    pub hover: Option<NodeId>,
    pub pressed: Option<NodeId>,
    /// Проход цикла окна, в котором засчитано последнее отпускание над кнопкой ([`input::next_pass`]).
    pub up_pass: Option<u64>,
    pub mouse: (i32, i32),
    /// Кнопки с `KindHit = Graph`: где лежат картинки состояний кнопки и их маски (ставит рисование, читает мышь).
    memo: std::cell::RefCell<Vec<Option<draw::NodeDraw>>>,
    pub hits: std::cell::RefCell<HashMap<NodeId, HitMasks>>,
    /// Карточка предмета для ссылки в чате. При смене формы карточка остаётся у своего экрана.
    pub shown_card: Option<Box<mv_proto::ItemInfo>>,
    /// Исходные значения элементов под переопределениями скриптов ([`ui_over`], протокол 137).
    pub ui_orig: std::collections::BTreeMap<NodeId, ui_over::UiOrig>,
    /// Записи сняты на время кода экрана ([`Form::lift_ui`]): что было на экране.
    ui_was: Option<ui_over::Lifted>,
    /// События кода интерфейса за кадр (элемент, вид кода) и элементы с кодом входа и ухода мыши под мышью
    /// ([`input`], протокол 139).
    pub code_ev: Vec<(NodeId, u8)>,
    pub code_hover: Vec<NodeId>,
    /// Форму уже рисовали: на экране — то, что стояло в ней до нынешней правки ([`redone`]).
    drawn: std::cell::Cell<bool>,
    /// Номера убранных элементов ([`Form::clear_added_of`]) — на повторное занятие, старые первыми.
    free: std::collections::VecDeque<NodeId>,
}

/// Столько убранных элементов стоят нетронутыми, прежде чем их номера займут новые: событие кадра могло запомнить
/// номер убранного.
const FREE_HOLD: usize = 512;

// Доступ для кода экранов: пока им пользуются только режим `--form` и тесты.
#[allow(dead_code)]
impl Form {
    fn add(&mut self, kind: Kind, parent: Option<NodeId>) -> NodeId {
        let id = self.put(Node::new(kind, parent));
        if let Some(p) = parent {
            self.nodes[p].children.push(id);
        }
        id
    }

    /// Поставить узел на место давно убранного или в конец списка: экран перестраивает панели на каждое сообщение
    /// сервера, и без повторного занятия список рос бы, пока экран не закроют.
    fn put(&mut self, n: Node) -> NodeId {
        if self.free.len() > FREE_HOLD
            && let Some(id) = self.free.pop_front()
        {
            self.nodes[id] = n;
            return id;
        }
        self.nodes.push(n);
        self.nodes.len() - 1
    }

    /// Пустой экран `screen` размером `size` с корнем во весь экран — для окон, которые строит код.
    pub fn blank(screen: &str, size: (i32, i32)) -> Form {
        let mut f = Form {
            screen: screen.to_string(),
            nodes: vec![],
            size,
            events: vec![],
            hover: None,
            pressed: None,
            up_pass: None,
            mouse: (-1, -1),
            hits: Default::default(),
            shown_card: None,
            memo: Default::default(),
            ui_orig: Default::default(),
            ui_was: None,
            code_ev: Vec::new(),
            code_hover: Vec::new(),
            drawn: Default::default(),
            free: Default::default(),
        };
        let root = f.add(Kind::Panel, None);
        f.nodes[root].name = "Root".into();
        f.nodes[root].size = size;
        f
    }

    /// Первый элемент с таким именем (в порядке загрузки).
    pub fn find(&self, name: &str) -> Option<NodeId> {
        self.nodes.iter().position(|n| n.name == name)
    }

    /// Элемент `name` внутри узла `root` (имена детей у разных панелей экрана повторяются: `Left`, `Right`, …).
    pub fn find_under(&self, root: NodeId, name: &str) -> Option<NodeId> {
        (0..self.nodes.len()).find(|&id| {
            let mut cur = self.nodes[id].parent;
            while let Some(p) = cur.filter(|&p| p != root) {
                cur = self.nodes[p].parent;
            }
            self.nodes[id].name == name && cur == Some(root)
        })
    }

    /// Дети в порядке рисования — от дальних к ближним: большая глубина раньше; при равной глубине позже
    /// загруженный — под раньше загруженным, то есть рисуется раньше.
    pub fn draw_order(&self, id: NodeId) -> Vec<NodeId> {
        let mut v: Vec<(usize, NodeId)> = self.nodes[id]
            .children
            .iter()
            .copied()
            .enumerate()
            .collect();
        v.sort_by(|a, b| {
            let (da, db) = (self.nodes[a.1].depth, self.nodes[b.1].depth);
            db.total_cmp(&da).then(b.0.cmp(&a.0))
        });
        v.into_iter().map(|x| x.1).collect()
    }

    /// Следующий брат в списке детей родителя — в порядке [`Form::draw_order`]. К нему код экрана привязывает рамку радара: за `MapPanelA` у экрана
    /// системы и плёнки, за `MapPanel` у разговора.
    pub fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        let order = self.draw_order(self.nodes[id].parent?);
        let k = order.iter().position(|&c| c == id)?;
        order.get(k + 1).copied()
    }

    /// Включить или выключить элемент.
    pub fn set_active(&mut self, name: &str, on: bool) {
        if let Some(id) = self.find(name)
            && self.nodes[id].active != on
        {
            self.nodes[id].active = on;
            self.relayout();
        }
    }

    /// Текст надписи (одна или несколько строк через `\n`).
    pub fn set_text(&mut self, name: &str, text: &str) {
        if let Some(id) = self.find(name)
            && !self.nodes[id]
                .text
                .iter()
                .map(String::as_str)
                .eq(text.split_nl())
        {
            self.nodes[id].text = text.split_nl().map(str::to_string).collect();
        }
    }

    /// Цвет текста надписи.
    pub fn set_text_color(&mut self, name: &str, c: [u8; 3]) {
        self.set_param(name, "TextColor", &format!("{},{},{}", c[0], c[1], c[2]));
    }

    /// Подсказка готовым текстом вместо своей; `None` — своя снова.
    pub fn set_own_help(&mut self, name: &str, text: Option<&str>) {
        const KEY: &str = "Help";
        const ORIG: &str = "MvHelpOwn";
        const READY: &str = "MvHelpText";
        let Some(id) = self.find(name) else {
            return;
        };
        let p = &mut self.nodes[id].p;
        match text {
            Some(t) => {
                if !p.contains_key(ORIG) {
                    let own = p.get(KEY).cloned().unwrap_or_default();
                    p.insert(ORIG.into(), own);
                }
                p.insert(KEY.into(), t.into());
                p.insert(READY.into(), "1".into());
            }
            None => {
                if let Some(own) = p.remove(ORIG) {
                    p.insert(KEY.into(), own);
                    p.remove(READY);
                }
            }
        }
    }

    /// Шрифт надписи (ключ `Font.*`).
    pub fn set_font(&mut self, name: &str, font: &str) {
        self.set_param(name, "Font", font);
    }

    /// Картинка элемента по ключу CacheData (`Bm.FormGoods2.2Goods1`).
    pub fn set_image(&mut self, name: &str, key: &str) {
        self.set_param(name, "Image", &format!("GI,{key}"));
    }

    fn set_param(&mut self, name: &str, k: &str, v: &str) {
        if let Some(id) = self.find(name) {
            self.nodes[id].p.insert(k.to_string(), v.to_string());
        }
    }

    /// Сдвинуть элемент (положение от родителя).
    pub fn move_to(&mut self, name: &str, x: i32, y: i32) {
        if let Some(id) = self.find(name)
            && self.nodes[id].pos != (x, y)
        {
            self.nodes[id].pos = (x, y);
            self.relayout();
        }
    }

    /// Изменить размер элемента.
    pub fn resize(&mut self, name: &str, w: i32, h: i32) {
        if let Some(id) = self.find(name)
            && self.nodes[id].size != (w, h)
        {
            self.nodes[id].size = (w, h);
            self.relayout();
        }
    }

    /// Сделать кнопку недоступной или доступной.
    pub fn set_disabled(&mut self, name: &str, off: bool) {
        if let Some(id) = self.find(name) {
            self.nodes[id].btn.disable = off;
        }
    }

    /// Добавить в панель картинку-ребёнка по ключу: прямоугольник `r` от панели, глубина `depth`.
    pub fn add_image(&mut self, panel: &str, key: &str, r: Rect, depth: f64) -> Option<NodeId> {
        let p = self.find(panel)?;
        let id = self.add(Kind::Image, Some(p));
        let n = &mut self.nodes[id];
        n.pos = (r.x, r.y);
        n.size = (r.w, r.h);
        n.depth = depth;
        n.added = true;
        n.p.insert("Image".into(), format!("GI,{key}"));
        n.p.insert("KindX".into(), "Left".into());
        n.p.insert("KindY".into(), "Top".into());
        self.relayout();
        Some(id)
    }

    /// Добавить кодом элемент вида `kind` в узел `parent`: прямоугольник `r` от родителя, глубина `depth`.
    pub fn add_child(&mut self, parent: NodeId, kind: Kind, r: Rect, depth: f64) -> NodeId {
        let id = self.add(kind, Some(parent));
        let n = &mut self.nodes[id];
        n.pos = (r.x, r.y);
        n.size = (r.w, r.h);
        n.depth = depth;
        n.added = true;
        id
    }

    /// Копия узла `id` с детьми под тем же родителем, имя копии — `name`; копия — добавленная кодом.
    pub fn clone_node(&mut self, id: NodeId, name: &str) -> NodeId {
        fn copy(f: &mut Form, id: NodeId, parent: Option<NodeId>) -> NodeId {
            let mut n = f.nodes[id].clone();
            n.parent = parent;
            n.children = vec![];
            n.added = true;
            n.base = None;
            let new = f.put(n);
            for c in f.nodes[id].children.clone() {
                let k = copy(f, c, Some(new));
                f.nodes[new].children.push(k);
            }
            new
        }
        let parent = self.nodes[id].parent;
        let new = copy(self, id, parent);
        self.nodes[new].name = name.to_string();
        if let Some(p) = parent {
            self.nodes[p].children.push(new);
        }
        new
    }

    /// Убрать всех детей панели, добавленных кодом.
    pub fn clear_added(&mut self, panel: &str) {
        if let Some(p) = self.find(panel) {
            self.clear_added_of(p);
        }
    }

    /// Убрать всех детей узла `p`, добавленных кодом.
    pub fn clear_added_of(&mut self, p: NodeId) {
        let keep: Vec<NodeId> = self.nodes[p]
            .children
            .iter()
            .copied()
            .filter(|&c| !self.nodes[c].added)
            .collect();
        for c in self.nodes[p].children.clone() {
            if self.nodes[c].added {
                let mut stack = vec![c];
                while let Some(n) = stack.pop() {
                    stack.extend(std::mem::take(&mut self.nodes[n].children));
                    self.release(n);
                }
            }
        }
        self.nodes[p].children = keep;
    }

    /// Элемент убран: не рисуется, мыши не отвечает, номер — на повторное занятие. Сам узел до занятия цел: событие его
    /// кода, поставленное в этом кадре, ещё уйдёт.
    fn release(&mut self, id: NodeId) {
        let n = &mut self.nodes[id];
        n.active = false;
        n.parent = None;
        // Без имени: `find` не должен находить убранный узел вместо нового с тем же именем.
        n.name.clear();
        for at in [&mut self.hover, &mut self.pressed] {
            if *at == Some(id) {
                *at = None;
            }
        }
        self.hits.get_mut().remove(&id);
        if let Some(m) = self.memo.get_mut().get_mut(id) {
            *m = None;
        }
        self.ui_orig.remove(&id);
        self.code_hover.retain(|i| *i != id);
        self.free.push_back(id);
    }

    /// Положить свою картинку в буфер `GraphBuf`.
    pub fn set_buf(&mut self, name: &str, tex: crate::gfx::TexId, size: (u32, u32)) {
        if let Some(id) = self.find(name) {
            self.nodes[id].buf = Some((tex, size));
        }
    }
}
