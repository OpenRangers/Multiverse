//! Формы `ML.*` для кода интерфейса: дерево элементов формы из конфига мира
//! ([`crate::model::World::cfg_main`]) с кодом элементов, своё окно мода — копия формы на
//! сервере, на которой работают `CustomInterface*`, `SetFocus` и чтения своего окна; изменения окна уходят
//! клиенту списком отличий от описания ([`FormState`]).
//!
//! Номера элементов — порядок обхода описания (`mv_core::ml`), тот же, что у раскладки клиента: событие клиента и
//! отличие для клиента ссылаются на элемент номером.

use crate::cfgtree::{CfgNode, CfgTree};
use mv_core::ml;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerUi {
    pub state: Changes<i32>,
    pub pos: Changes<[i32; 3]>,
    pub text: Changes<String>,
    pub image: Changes<String>,
    pub size: Changes<[i32; 2]>,
}

type List<T> = Vec<(String, String, T)>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Changes<T>(List<Option<T>>);

fn set<T>(list: &mut List<T>, form: String, path: String, value: Option<T>, move_last: bool) {
    if let Some(i) = list.iter().position(|(f, p, _)| f == &form && p == &path) {
        if !move_last && let Some(v) = value {
            list[i].2 = v;
            return;
        }
        list.remove(i);
    }
    if let Some(v) = value {
        list.push((form, path, v));
    }
}

impl<T> Changes<T> {
    fn forget(&mut self, form: &str, path: &str) {
        self.0.retain(|(f, p, _)| f != form || p != path);
    }
}

impl crate::model::World {
    pub(crate) fn ui_for_all<T>(
        &mut self,
        list: fn(&mut PlayerUi) -> &mut Changes<T>,
        form: &str,
        path: &str,
    ) {
        if self.ui_owner.is_none() {
            for ui in self.ai.player_ui.values_mut() {
                list(ui).forget(form, path);
            }
        }
    }
}

impl<T: Clone> Changes<T> {
    pub fn apply(&self, list: &mut List<T>, move_last: bool) {
        for (form, path, value) in &self.0 {
            set(list, form.clone(), path.clone(), value.clone(), move_last);
        }
    }
}

/// Чтение возвращает значение до изменения. Положение и размер ставятся в конец
/// списка, остальные поля сохраняют свою позицию при обновлении.
pub(crate) fn interface<T: Clone>(
    common: &mut List<T>,
    personal: Option<&mut Changes<T>>,
    form: String,
    path: String,
    write: Option<Option<T>>,
    move_last: bool,
) -> Option<T> {
    let matches = |(f, p, _): &(String, String, T)| f == &form && p == &path;
    let shared = || common.iter().find(|e| matches(e)).map(|e| e.2.clone());
    if let Some(changes) = personal {
        let old = changes
            .0
            .iter()
            .find(|(f, p, _)| f == &form && p == &path)
            .map(|e| e.2.clone())
            .unwrap_or_else(shared);
        if let Some(v) = write {
            // «Вернуть как было» нужно помнить, только пока у всех стоит другое.
            let keep = v.is_some() || shared().is_some();
            set(&mut changes.0, form, path, keep.then_some(v), move_last);
        }
        old
    } else {
        let old = shared();
        if let Some(v) = write {
            set(common, form, path, v, move_last);
        }
        old
    }
}

/// Общая запись об элементе переходит одному игроку; есть у него своя — остаётся своя.
pub(crate) fn hand_over<'a, T: 'a>(
    common: &mut List<T>,
    mine: impl FnOnce() -> &'a mut Changes<T>,
    form: &str,
    path: &str,
) {
    let Some(i) = (common.iter()).position(|(f, p, _)| f == form && p == path) else {
        return;
    };
    let (f, p, v) = common.remove(i);
    let mine = &mut mine().0;
    if !mine.iter().any(|(a, b, _)| *a == f && *b == p) {
        mine.push((f, p, Some(v)));
    }
}

/// Элемент формы: то, что читает и пишет код интерфейса.
#[derive(Clone, Debug, PartialEq)]
pub struct Elem {
    /// Имя блока (вид элемента, `GraphButton`, `Label`, …).
    pub kind: String,
    /// `Name` элемента.
    pub name: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub active: bool,
    /// Графическая кнопка: «выключена», «нажата», фиксируемая.
    pub disable: bool,
    pub down: bool,
    pub fix: bool,
    /// Текст надписи или поля ввода (строки через `\r\n`).
    pub text: String,
    /// `Image` и `Style` элемента.
    pub image: String,
    pub style: String,
    /// Положение от родителя, размер; глубина — только поставленная кодом (`CustomInterfacePosZ`).
    pub pos: (i32, i32),
    pub size: (i32, i32),
    pub depth: Option<i32>,
    pub help: String,
    /// Перекрывает мышь; глубина описания (`None` — не число); место считает сама
    /// раскладка клиента (`PosAutoCorrection`); сдвиг начала (`Sme`).
    blocking: bool,
    z: Option<f64>,
    placed: bool,
    sme: (i32, i32),
    /// Код по видам `mv_core::ml::PRESS` … `KEY`: текст блока, пусто — нет кода.
    pub code: [String; 5],
}

/// Исходные значения элементов импортированной формы. Для копии .sav нужна также дробная глубина.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OriginalUi {
    pub state: List<u8>,
    pub text: List<String>,
    pub image: List<String>,
    pub pos: List<(i32, i32, f64)>,
    pub size: List<[i32; 2]>,
}

impl Elem {
    /// Глубина из описания формы до сдвигов скриптов.
    pub fn base_depth(&self) -> f64 {
        self.z.unwrap_or_default()
    }

    fn new(kind: &str, parent: Option<usize>) -> Self {
        Self {
            kind: kind.to_string(),
            name: String::new(),
            parent,
            children: Vec::new(),
            active: true,
            disable: false,
            down: false,
            fix: false,
            text: String::new(),
            image: String::new(),
            style: String::new(),
            pos: (0, 0),
            size: (0, 0),
            depth: None,
            help: String::new(),
            blocking: false,
            z: Some(0.0),
            placed: false,
            sme: (0, 0),
            code: Default::default(),
        }
    }

    pub fn is_button(&self) -> bool {
        self.kind == "GraphButton"
    }

    pub fn is_image(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "GAI"
                | "GAIFile"
                | "Image"
                | "SimpleImage"
                | "TransImage"
                | "AlphaImage"
                | "AImage"
                | "GI"
        ) || self.image.trim_start().starts_with("GI")
            || self.image.trim_end().to_ascii_lowercase().ends_with(".gi")
    }
}

/// Дерево формы `ML.<имя>`.
#[derive(Clone, Debug, PartialEq)]
pub struct FormTree {
    pub name: String,
    pub nodes: Vec<Elem>,
    /// `CodeBeforeRun`, `CodeAfterRun` корня формы.
    pub before: String,
    pub after: String,
}

impl FormTree {
    /// Форма `ML.<name>` конфига `main` (тексты — по `lang`); `None` — блока нет.
    pub fn build(main: &CfgTree, lang: &CfgTree, name: &str) -> Option<FormTree> {
        let b = main.block(&format!("ML.{name}"))?;
        let mut t = FormTree {
            name: name.to_string(),
            nodes: vec![Elem::new("Panel", None)],
            before: b
                .block("CodeBeforeRun")
                .map(CfgTree::code)
                .unwrap_or_default(),
            after: b
                .block("CodeAfterRun")
                .map(CfgTree::code)
                .unwrap_or_default(),
        };
        t.nodes[0].name = "Root".into();
        if let Some(p) = b.block("Panel") {
            let id = t.add("Panel", 0);
            t.node_from(main, lang, p, id);
        }
        Some(t)
    }

    fn add(&mut self, kind: &str, parent: usize) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Elem::new(kind, Some(parent)));
        self.nodes[parent].children.push(id);
        id
    }

    fn children(&mut self, main: &CfgTree, lang: &CfgTree, b: &CfgTree, parent: usize) {
        // Новый элемент мода — после всех элементов игры.
        for (name, cb) in b.blocks() {
            if ml::is_element(name) {
                let id = self.add(name, parent);
                self.node_from(main, lang, cb, id);
            } else if let Some(k) = ml::code_kind(name) {
                self.nodes[parent].code[usize::from(k)].push_str(&cb.code());
            } else {
                self.children(main, lang, cb, parent);
            }
        }
    }

    /// Узел из блока: дети, затем стиль и свои параметры.
    fn node_from(&mut self, main: &CfgTree, lang: &CfgTree, b: &CfgTree, id: usize) {
        self.children(main, lang, b, id);
        let mut p: Vec<(String, String)> = Vec::new();
        if let Some(style) = b.get("Style")
            && let Some(sb) = main.block(&format!("ML.{}", style.trim()))
        {
            for (k, v) in &sb.items {
                if let CfgNode::Param(v) = v {
                    p.push((k.clone(), v.clone()));
                }
            }
        }
        let mut text = String::new();
        for (k, v) in &b.items {
            if let CfgNode::Param(v) = v {
                if k == "Text" {
                    text.push_str(v);
                }
                p.push((k.clone(), v.clone()));
            }
        }
        let get = |k: &str| p.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.trim());
        let yes = |k: &str| matches!(get(k), Some("Yes" | "yes" | "True" | "true" | "TRUE" | "1"));
        let nums = |k: &str| -> Vec<i32> {
            get(k)
                .unwrap_or("")
                .split(',')
                .map(|s| s.trim().parse::<f64>().map_or(0, |v| v as i32))
                .collect()
        };
        let pair = |k: &str| {
            let v = nums(k);
            (
                v.first().copied().unwrap_or(0),
                v.get(1).copied().unwrap_or(0),
            )
        };
        // Глубина — третья часть `Pos` или `PosZ`: имя из блока `ZPos` либо число.
        let z = get("PosZ").or_else(|| get("Pos").and_then(|v| v.split(',').nth(2)));
        let z = z.map_or(Some(0.0), |v| {
            let v = v.trim();
            let v = main.get(&format!("ZPos.{v}")).unwrap_or(v);
            v.trim().parse::<f64>().ok()
        });
        let (blocking, placed) = (yes("MouseBlocking"), yes("PosAutoCorrection"));
        let kind_param = get("Kind").unwrap_or("").to_string();
        let n = &mut self.nodes[id];
        n.name = get("Name").unwrap_or("").to_string();
        n.active = get("Active") != Some("False");
        n.down = yes("Down");
        n.disable = yes("Disable") && matches!(kind_param.as_str(), "Disable" | "FixDisable");
        n.fix = matches!(kind_param.as_str(), "Fix" | "FixDisable");
        n.pos = pair("Pos");
        n.size = pair("Size");
        n.image = get("Image").unwrap_or("").to_string();
        n.style = get("Style").unwrap_or("").to_string();
        n.help = get("Help").unwrap_or("").to_string();
        (n.z, n.blocking, n.placed, n.sme) = (z, blocking, placed, pair("Sme"));
        n.text = lang_text(lang, &text);
    }

    /// Элемент по пути: без `:` — первый в глубину с таким `Name` от корня (сам узел, потом дети по
    /// порядку); `a:b` — `b` внутри найденного `a` (включая его самого).
    pub fn find(&self, path: &str) -> Option<usize> {
        let mut cur = 0;
        for seg in path.split(':') {
            cur = self.find_in(cur, seg)?;
        }
        Some(cur)
    }

    fn find_in(&self, id: usize, name: &str) -> Option<usize> {
        if self.nodes[id].name == name {
            return Some(id);
        }
        self.nodes[id]
            .children
            .iter()
            .find_map(|&c| self.find_in(c, name))
    }

    /// Элемент по пути имён через точку (каждое имя — среди потомков предыдущего, как `UICheckElement` клиента).
    pub fn find_dotted(&self, path: &str) -> Option<usize> {
        if path.is_empty() {
            return None;
        }
        let mut cur = 0;
        for seg in path.split('.').filter(|s| !s.is_empty()) {
            cur = (0..self.nodes.len()).find(|&id| {
                self.nodes[id].name == seg && {
                    let mut p = self.nodes[id].parent;
                    while let Some(q) = p.filter(|&q| q != cur) {
                        p = self.nodes[q].parent;
                    }
                    p == Some(cur)
                }
            })?;
        }
        Some(cur)
    }

    /// Наложить видимость, положение и размер штатной формы как на клиенте.
    /// Личные переопределения могут и отменять общие. К одному элементу могут вести разные пути.
    pub(crate) fn apply_overrides(&mut self, ai: &crate::AiWorld, ui: Option<&PlayerUi>) {
        fn for_form<T: Copy>(
            t: &FormTree,
            common: &List<T>,
            own: Option<&Changes<T>>,
            move_last: bool,
        ) -> std::collections::BTreeMap<usize, T> {
            let mut list = common.iter().filter(|r| r.0 == t.name).cloned().collect();
            if let Some(changes) = own {
                changes.apply(&mut list, move_last);
            }
            list.into_iter()
                .filter(|r| r.0 == t.name)
                .filter_map(|(_, path, v)| t.find_dotted(&path.replace(':', ".")).map(|id| (id, v)))
                .collect()
        }
        for (id, v) in for_form(self, &ai.interface_state, ui.map(|u| &u.state), false) {
            let n = &mut self.nodes[id];
            n.active = v > 0;
            if n.is_button() && v > 1 {
                n.disable = v == 2;
            }
        }
        for (id, [x, y, z]) in for_form(self, &ai.interface_pos, ui.map(|u| &u.pos), true) {
            let n = &mut self.nodes[id];
            n.pos = (n.pos.0.saturating_add(x), n.pos.1.saturating_add(y));
            n.z = n.z.map(|d| d + f64::from(z));
        }
        for (id, [x, y]) in for_form(self, &ai.interface_size, ui.map(|u| &u.size), true) {
            let n = &mut self.nodes[id];
            if x > 0 {
                n.size.0 = x;
            }
            if y > 0 {
                n.size.1 = y;
            }
        }
    }

    /// Мог ли игрок нажать элемент `id`: он и все его родители видимы, и его целиком не закрывает более близкий видимый
    /// элемент с `MouseBlocking`. Нажатие присылает клиент, а запрет мода бывает
    /// только в такой картинке поверх кнопки. Размер или глубина неизвестны — нажать можно.
    pub fn pressable(&self, id: usize) -> bool {
        let mut up = vec![id];
        while let Some(p) = self.nodes.get(up[up.len() - 1]).and_then(|n| n.parent) {
            up.push(p);
        }
        if up
            .iter()
            .any(|&i| self.nodes.get(i).is_none_or(|n| !n.active || n.disable))
        {
            return false;
        }
        let Some(b) = self.rect(id) else {
            return true;
        };
        let depth = |i: usize| self.nodes[i].depth.map(f64::from).or(self.nodes[i].z);
        // Порядок слоёв — среди братьев: на каждом уровне сравнивается предок кнопки.
        !up.windows(2).any(|w| {
            let (own, parent) = (w[0], w[1]);
            self.nodes[parent].children.iter().any(|&s| {
                let n = &self.nodes[s];
                s != own
                    && n.active
                    && n.blocking
                    && matches!((depth(s), depth(own)), (Some(a), Some(z)) if a < z)
                    && self
                        .rect(s)
                        .is_some_and(|r| r.0 <= b.0 && r.1 <= b.1 && r.2 >= b.2 && r.3 >= b.3)
            })
        })
    }

    /// Прямоугольник элемента: левый верхний и правый нижний углы. `None` — размера в описании нет
    /// или место считает раскладка клиента.
    fn rect(&self, id: usize) -> Option<(i64, i64, i64, i64)> {
        let n = &self.nodes[id];
        if n.size.0 <= 0 || n.size.1 <= 0 {
            return None;
        }
        let (mut x, mut y) = (-i64::from(n.sme.0), -i64::from(n.sme.1));
        let mut at = Some(id);
        while let Some(i) = at {
            let n = &self.nodes[i];
            if n.placed {
                return None;
            }
            x += i64::from(n.pos.0);
            y += i64::from(n.pos.1);
            at = n.parent;
        }
        Some((x, y, x + i64::from(n.size.0), y + i64::from(n.size.1)))
    }

    /// Номера элементов с кодом вида `k` по порядку обхода.
    pub fn with_code(&self, k: u8) -> Vec<usize> {
        (0..self.nodes.len())
            .filter(|&i| !self.nodes[i].code[usize::from(k)].trim().is_empty())
            .collect()
    }
}

/// Текст надписи: ключ `Lang.dat` — его текст (строки через `\r\n`), иначе как есть.
fn lang_text(lang: &CfgTree, text: &str) -> String {
    let key = text.trim();
    if key.is_empty() {
        return String::new();
    }
    if let Some(v) = lang.get(key) {
        return v.to_string();
    }
    if let Some(b) = lang.block(key) {
        let lines: Vec<&str> = b.params().map(|(_, v)| v).collect();
        return lines.join("\r\n");
    }
    text.to_string()
}

/// Своё окно мода: копия формы, описание (для отличий), фокус ввода, код закрытия.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnForm {
    pub tree: FormTree,
    orig: Vec<Elem>,
    pub focus: Option<usize>,
    /// `CloseCustomForm` вызван: код закрытия.
    pub close: Option<i32>,
}

impl OwnForm {
    pub fn new(tree: FormTree) -> Self {
        Self {
            orig: tree.nodes.clone(),
            tree,
            focus: None,
            close: None,
        }
    }

    /// Отличия окна от описания — клиенту.
    pub fn state(&self) -> FormState {
        let mut nodes = Vec::new();
        for (i, (n, o)) in self.tree.nodes.iter().zip(&self.orig).enumerate() {
            let d = |a: bool, b: bool| (a != b).then_some(a);
            let s = NodeState {
                node: i as u32,
                active: d(n.active, o.active),
                disable: d(n.disable, o.disable),
                down: d(n.down, o.down),
                text: (n.text != o.text).then(|| n.text.clone()),
                image: (n.image != o.image).then(|| n.image.clone()),
                style: (n.style != o.style).then(|| n.style.clone()),
                pos: (n.pos != o.pos).then_some(n.pos),
                size: (n.size != o.size).then_some(n.size),
                depth: n.depth,
            };
            if s != NodeState::bare(i as u32) {
                nodes.push(s);
            }
        }
        FormState {
            nodes,
            focus: self.focus.map(|f| f as u32),
        }
    }

    /// Ввод игрока из события клиента: тексты полей, нажатость фиксируемых кнопок, фокус. Текст берётся только у поля
    /// ввода: надпись окна клиент менять не может.
    pub fn apply_input(&mut self, ev: &FormEvent) {
        for (i, t) in &ev.texts {
            if let Some(n) = (self.tree.nodes.get_mut(*i as usize)).filter(|n| n.kind == "Edit") {
                n.text = t.clone();
            }
        }
        for (i, d) in &ev.downs {
            if let Some(n) = self.tree.nodes.get_mut(*i as usize) {
                n.down = *d;
            }
        }
        if let Some(f) = ev.focus
            && (f as usize) < self.tree.nodes.len()
        {
            self.focus = Some(f as usize);
        }
    }
}

/// Отличие элемента своего окна от описания.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeState {
    pub node: u32,
    pub active: Option<bool>,
    pub disable: Option<bool>,
    pub down: Option<bool>,
    pub text: Option<String>,
    pub image: Option<String>,
    pub style: Option<String>,
    pub pos: Option<(i32, i32)>,
    pub size: Option<(i32, i32)>,
    pub depth: Option<i32>,
}

impl NodeState {
    fn bare(node: u32) -> Self {
        Self {
            node,
            active: None,
            disable: None,
            down: None,
            text: None,
            image: None,
            style: None,
            pos: None,
            size: None,
            depth: None,
        }
    }
}

/// Своё окно для клиента: отличия элементов и фокус ввода.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormState {
    pub nodes: Vec<NodeState>,
    pub focus: Option<u32>,
}

/// Вид события закрытия окна без кода (`Esc` у окна без `OnKey`; сервер закрывает его с кодом 255).
pub const CLOSE: u8 = 9;

/// Событие своего окна от клиента: вид (`mv_core::ml::PRESS` … `KEY`, [`CLOSE`]), элемент, клавиша, ввод игрока.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormEvent {
    pub kind: u8,
    pub node: u32,
    pub key: i32,
    pub keymod: i32,
    /// Тексты полей ввода и нажатость фиксируемых кнопок окна у клиента, элемент в фокусе.
    pub texts: Vec<(u32, String)>,
    pub downs: Vec<(u32, bool)>,
    pub focus: Option<u32>,
    /// У клиента идёт плёнка суток — `IsFilm` кода (W173).
    #[serde(default)]
    pub film: bool,
}

impl FormEvent {
    /// Событие в разумных пределах: полей в окне — десятки, текст поля — строка.
    pub(crate) fn bounded(&self) -> Self {
        const FIELDS: usize = 256;
        const TEXT: usize = 1024;
        Self {
            texts: (self.texts.iter().take(FIELDS))
                .map(|(i, t)| (*i, t.chars().take(TEXT).collect()))
                .collect(),
            downs: self.downs.iter().take(FIELDS).copied().collect(),
            ..self.clone()
        }
    }
}
