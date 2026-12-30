//! Переопределения окон скриптов на экранах клиента: сервер присылает список партии ([`mv_proto::UiOverrides`]), экран с именем формы накладывает свои
//! записи на элементы по пути через точку — каждый кадр, поверх того, что поставил код экрана.
//!
//! Состояние: 0 — элемент не виден; 1 — виден; у кнопки 2 — выключена, 3 — включена. Положение — сдвиг от
//! исходной точки элемента (от родителя, как `Pos` в данных) и прибавка к глубине. Исходные значения элемента запоминаются при первом наложении; запись снята —
//! они возвращаются.

use super::{Form, Kind, NodeId};
use std::collections::{BTreeMap, HashMap};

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

    pub fn apply_ui_with(
        &mut self,
        ui: &mv_proto::UiOverrides,
        style: &dyn Fn(&str) -> HashMap<String, String>,
    ) {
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
        for (
            id,
            Overrides {
                state,
                text,
                image,
                pos,
                size,
            },
        ) in want
        {
            let Some(n) = self.nodes.get_mut(id) else {
                self.ui_orig.remove(&id);
                continue;
            };
            let o = self.ui_orig.entry(id).or_insert(UiOrig {
                active: n.active,
                disable: n.btn.disable,
                pos: n.pos,
                depth: n.depth,
                text: None,
                image: None,
                size: None,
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
                let original = o.image.get_or_insert_with(|| n.p.clone());
                if let Some(path) = key.strip_prefix("Style:") {
                    if n.p.get("Style").is_none_or(|old| old != path) {
                        n.p.clone_from(original);
                        n.p.extend(style(path));
                        n.p.insert("Style".into(), path.into());
                        moved = true;
                    }
                } else if n.p.get("Image").is_none_or(|old| old != key)
                    || n.p.get("Style") != original.get("Style")
                {
                    n.p.clone_from(original);
                    n.p.insert("Image".into(), key.into());
                    moved = true;
                }
            } else if let Some(original) = o.image.take() {
                // При снятии Style: у узла без исходного стиля новый стиль остаётся.
                if original.get("Style").is_some_and(|s| !s.is_empty())
                    || n.p.get("Style") == original.get("Style")
                {
                    n.p = original;
                    moved = true;
                }
            }
            moved |= n.pos != p || n.depth != depth;
            n.pos = p;
            n.depth = depth;
            if let Some([x, y]) = size {
                let (w, h) = *o.size.get_or_insert(n.size);
                let new = (if x <= 0 { w } else { x }, if y <= 0 { h } else { y });
                moved |= n.size != new;
                n.size = new;
            } else if let Some(original) = o.size.take() {
                n.size = original;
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
