//! Переопределения окон скриптов на экранах клиента: сервер присылает список партии ([`mv_proto::UiOverrides`]), экран с именем формы накладывает свои
//! записи на элементы по пути через точку — каждый кадр, поверх того, что поставил код экрана.
//!
//! Состояние: 0 — элемент не виден; 1 — виден; у кнопки 2 — выключена, 3 — включена. Положение — сдвиг от
//! исходной точки элемента (от родителя, как `Pos` в данных) и прибавка к глубине. Исходные значения элемента запоминаются при первом наложении; запись снята —
//! они возвращаются.

use super::redone::{Redone, Shown, UiData};
use super::{Form, Kind, NodeId};
use std::collections::BTreeMap;

#[derive(Default)]
struct Overrides<'a> {
    state: Option<i32>,
    text: Option<&'a str>,
    image: Option<&'a str>,
    pos: Option<[i32; 3]>,
    size: Option<[i32; 2]>,
}

/// Исходные значения элемента до наложения.
#[derive(Clone, Debug, PartialEq)]
pub struct UiOrig {
    active: bool,
    disable: bool,
    pos: (i32, i32),
    depth: f64,
    text: Option<Vec<String>>,
    image: Option<super::Params>,
    size: Option<(i32, i32)>,
    /// Что осталось на экране от вида до картинки и размера скрипта.
    redone: Redone,
}

/// Что было на экране до кода экрана ([`Form::lift_ui`]).
#[derive(Clone, Debug)]
pub(super) struct Lifted {
    live: Vec<bool>,
    /// Размер и текст элементов под записями — с записями, как их видел игрок.
    shown: BTreeMap<NodeId, Shown>,
}

/// Исходный вид `original` со стилем `path` поверх.
fn restyle(n: &mut super::Node, original: &super::Params, path: &str, data: &dyn UiData) {
    n.p.clone_from(original);
    n.p.extend(data.style(path));
    n.p.insert("Style".into(), path.into());
}

impl Form {
    /// Элемент по пути имён через точку от корня (как у `UICheckElement`: каждое имя — среди потомков предыдущего).
    pub fn path(&self, path: &str) -> Option<NodeId> {
        if path.is_empty() || self.nodes.is_empty() {
            return None;
        }
        let mut cur = Some(0usize);
        for seg in path.split(['.', ':']).filter(|s| !s.is_empty()) {
            cur = cur.and_then(|c| self.find_under(c, seg));
        }
        cur
    }

    /// Экран пишет в форму каждый кадр (окно разговора в космосе): исходные значения — на место до его кода, а
    /// [`Form::apply_ui_with`] после него возьмёт новые исходные. Записи и то, что от них осталось на экране
    /// ([`super::redone`]), не забываются: картинка мода играет дальше, а не с кадра 0.
    pub fn lift_ui(&mut self) {
        if self.ui_orig.is_empty() {
            return;
        }
        let live: Vec<bool> = (0..self.nodes.len()).map(|i| self.was_shown(i)).collect();
        let shown = (self.ui_orig.keys())
            .filter_map(|&id| Some((id, Shown::of(self.nodes.get(id)?, live[id]))))
            .collect();
        self.ui_was = Some(Lifted { live, shown });
        for (&id, o) in &mut self.ui_orig {
            let Some(n) = self.nodes.get_mut(id) else {
                continue;
            };
            n.active = o.active;
            n.btn.disable = o.disable;
            n.pos = o.pos;
            n.depth = o.depth;
            if let Some(t) = o.text.take() {
                n.text = t;
            }
            if let Some(p) = &o.image {
                n.p.clone_from(p);
            }
            if let Some(s) = o.size {
                n.size = s;
            }
        }
        self.relayout();
    }

    pub fn apply_ui_with(&mut self, ui: &mv_proto::UiOverrides, data: &mut dyn UiData) {
        let mut was = self.ui_was.take();
        let lifted = was.is_some();
        if self.ui_orig.is_empty()
            && ui.state.is_empty()
            && ui.pos.is_empty()
            && ui.text.is_empty()
            && ui.image.is_empty()
            && ui.size.is_empty()
        {
            return;
        }
        let mut want: BTreeMap<NodeId, Overrides<'_>> = BTreeMap::new();
        let find = |f: &str, p: &str| if f == self.screen { self.path(p) } else { None };
        for (f, p, v) in &ui.state {
            if let Some(id) = find(f, p) {
                want.entry(id).or_default().state = Some(*v);
            }
        }
        for (f, p, v) in &ui.text {
            if let Some(id) = find(f, p) {
                want.entry(id).or_default().text = Some(v);
            }
        }
        for (f, p, v) in &ui.image {
            if let Some(id) = find(f, p) {
                want.entry(id).or_default().image = Some(v);
            }
        }
        for (f, p, v) in &ui.pos {
            if let Some(id) = find(f, p) {
                want.entry(id).or_default().pos = Some(*v);
            }
        }
        for (f, p, v) in &ui.size {
            if let Some(id) = find(f, p) {
                want.entry(id).or_default().size = Some(*v);
            }
        }
        for &id in self.ui_orig.keys() {
            want.entry(id).or_default();
        }
        let mut moved = false;
        let live: Vec<bool> = (want.keys())
            .map(|&id| match &was {
                Some(was) => was.live.get(id).copied().unwrap_or(false),
                None => id < self.nodes.len() && self.was_shown(id),
            })
            .collect();
        for (
            (
                id,
                Overrides {
                    state,
                    text,
                    image,
                    pos,
                    size,
                },
            ),
            live,
        ) in want.into_iter().zip(live)
        {
            let Some(n) = self.nodes.get_mut(id) else {
                self.ui_orig.remove(&id);
                continue;
            };
            let was = (was.as_mut().and_then(|w| w.shown.remove(&id)))
                .unwrap_or_else(|| Shown::of(n, live));
            if lifted && let Some(o) = self.ui_orig.get_mut(&id) {
                (o.active, o.disable) = (n.active, n.btn.disable);
                (o.pos, o.depth) = (n.pos, n.depth);
                if let Some(p) = &mut o.image {
                    p.clone_from(&n.p);
                }
                if let Some(s) = &mut o.size {
                    *s = n.size;
                }
            }
            let o = self.ui_orig.entry(id).or_insert(UiOrig {
                active: n.active,
                disable: n.btn.disable,
                pos: n.pos,
                depth: n.depth,
                text: None,
                image: None,
                size: None,
                redone: Redone::default(),
            });
            let (active, disable) = match state {
                Some(v) => {
                    let button = n.kind == Kind::Button;
                    (
                        v > 0,
                        if button && v > 1 {
                            v == 2
                        } else {
                            n.btn.disable
                        },
                    )
                }
                None => (o.active, o.disable),
            };
            let (p, depth) = match pos {
                Some([x, y, z]) => (
                    (o.pos.0.saturating_add(x), o.pos.1.saturating_add(y)),
                    o.depth + f64::from(z),
                ),
                None => (o.pos, o.depth),
            };
            moved |= n.active != active;
            n.active = active;
            n.btn.disable = disable;
            if let Some(t) = text {
                o.text.get_or_insert_with(|| std::mem::take(&mut n.text));
                n.text = t
                    .split('\n')
                    .map(|s| s.trim_end_matches('\r').to_owned())
                    .collect();
            } else if let Some(orig) = o.text.take() {
                n.text = orig;
            }
            if let Some(key) = image {
                let original = o.image.get_or_insert_with(|| {
                    let mut p = n.p.clone();
                    p.put("MvLaid", None);
                    p.put("MvCapZero", None);
                    p
                });
                o.redone.style = key.strip_prefix("Style:").map(String::from);
                if let Some(path) = key.strip_prefix("Style:") {
                    if n.p.get("Style").is_none_or(|old| old != path) {
                        restyle(n, original, path, data);
                        moved = true;
                    }
                } else if n.p.get("Image").is_none_or(|old| old != key)
                    || n.p.get("Style") != original.get("Style")
                    || lifted && o.redone.has_path()
                {
                    n.p.clone_from(original);
                    let base = original.get("Image").map(String::as_str);
                    o.redone.image(n, base, key, live);
                    moved = true;
                }
            } else if let Some(original) = o.image.take() {
                // Чем возвращается исходное, решает последняя запись: был стиль — стилем, и у
                // элемента без своего стиля новый остаётся; был путь — картинкой.
                let own = original.get("Style").is_some_and(|s| !s.is_empty());
                match o.redone.style.take() {
                    Some(path) if !own => restyle(n, &original, &path, data),
                    Some(_) => n.p = original,
                    None => {
                        n.p = original;
                        if o.redone.has_path()
                            && let Some(base) = n.p.get("Image").cloned()
                        {
                            o.redone.image(n, Some(&base), &base, live);
                        }
                    }
                }
                moved = true;
            }
            moved |= n.pos != p || n.depth != depth;
            n.pos = p;
            n.depth = depth;
            if let Some([x, y]) = size {
                let (w, h) = *o.size.get_or_insert(n.size);
                let new = (if x <= 0 { w } else { x }, if y <= 0 { h } else { y });
                let old = n.size;
                o.redone.size(n, (w, h), Some(new), was, data);
                moved |= n.size != old;
            } else if let Some(original) = o.size.take() {
                o.redone.size(n, original, None, was, data);
                moved = true;
            }
            if state.is_none()
                && pos.is_none()
                && o.text.is_none()
                && o.image.is_none()
                && o.size.is_none()
            {
                self.ui_orig.remove(&id);
            }
        }
        if moved {
            self.relayout();
        }
    }
}
