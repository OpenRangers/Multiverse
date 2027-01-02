//! Картинка и размер элемента, поставленные скриптом поверх показанного: что от прежнего вида остаётся на экране.
//!
//! Рисование узнаёт об этом по своим параметрам элемента: `MvLaid` — размер, под который свёрстано показанное;
//! `MvCapZero` — подпись кнопки стоит в её начале; `MvSeqOf` — файл, чьи номера кадров и паузы у `GAI`; `MvTake` — ход
//! анимации заново; `MvStartOff` — начало отсчёта экрана (`MvStart`), которое новая картинка отменила.

use super::{Btn, Kind, Node, Params, label, layout::key_of};
use crate::screens::settings::{font_smooth, smooth_font};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Что наложению нужно от данных игры: параметры стиля и шрифт надписи.
pub trait UiData {
    fn style(&self, key: &str) -> HashMap<String, String>;
    fn font(&mut self, key: &str) -> Option<Arc<mv_media::aft::Font>>;
}

impl UiData for super::res::Res {
    fn style(&self, key: &str) -> HashMap<String, String> {
        super::build::style(&self.cfg, key)
    }

    fn font(&mut self, key: &str) -> Option<Arc<mv_media::aft::Font>> {
        Self::font(self, key)
    }
}

/// Параметры, которые ставит этот модуль.
pub(crate) const MARKS: [&str; 8] = [
    "KindX",
    "KindY",
    "HalfAlpha",
    "MvSeqOf",
    "MvTake",
    "MvStartOff",
    "MvLaid",
    "MvCapZero",
];

/// Чем задан показанный текст: он и вид надписи или подписи кнопки.
type Sig = (Vec<String>, Vec<Option<String>>);

fn sig(n: &Node) -> Sig {
    const KEYS: [&str; 13] = [
        "Font",
        "TextColor",
        "AlignX",
        "AlignY",
        "WordWrap",
        "TextShadow",
        "TextShadowColor",
        "TextBorder",
        "TextBorderColor",
        "Caption",
        "CaptionText",
        "CaptionAlignX",
        "CaptionAlignY",
    ];
    let mut look: Vec<Option<String>> = KEYS.iter().map(|k| n.param(k).map(String::from)).collect();
    if n.kind == Kind::Button {
        look.push(super::draw::caption_color(n).map(String::from));
    }
    (n.text.clone(), look)
}

/// Элемент перед наложением: на экране ли он, размер и текст.
#[derive(Clone, Debug)]
pub(crate) struct Shown {
    live: bool,
    size: (i32, i32),
    sig: Sig,
}

impl Shown {
    pub(crate) fn of(n: &Node, live: bool) -> Self {
        Self {
            live,
            size: n.size,
            sig: sig(n),
        }
    }
}

/// Что скрипт сделал с элементом.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Redone {
    /// Путь картинки, поставленный последним.
    path: Option<String>,
    /// Последним поставлен стиль, а не путь: он решает, чем вернётся исходное.
    pub(super) style: Option<String>,
    /// `Image` создан заново: по центру и непрозрачен.
    fresh: bool,
    take: Option<u64>,
    /// `MvStart`, при котором сменили картинку: её ход — с кадра 0, а не с этого отсчёта.
    start: Option<String>,
    /// Размер и текст прошлого наложения.
    last: Option<((i32, i32), Sig)>,
    /// Под какой размер свёрстано показанное.
    laid: Option<(i32, i32)>,
    /// Состояние кнопки, при котором её подпись встала в начало.
    cap: Option<Btn>,
}

impl Redone {
    /// Скрипт уже ставил элементу путь картинки.
    pub(crate) fn has_path(&self) -> bool {
        self.path.is_some()
    }

    /// Путь картинки `path` элементу, у которого по описанию `base`. У `Image` другой путь — картинка с
    /// нуля: по центру, непрозрачная. У `GAI` номера кадров и паузы — своей `Frame` или прежнего файла. Элемент на
    /// экране (`live`) начинает с кадра 0; только что открытый — по своим часам.
    pub(crate) fn image(&mut self, n: &mut Node, base: Option<&str>, path: &str, live: bool) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if self.path.as_deref().or(base) != Some(path) {
            self.fresh |= n.kind == Kind::Image;
            if live {
                self.take = Some(NEXT.fetch_add(1, Ordering::Relaxed));
                self.start = n.param("MvStart").map(String::from);
            }
        }
        self.path = Some(path.to_string());
        n.p.insert("Image".into(), path.to_string());
        if self.fresh {
            n.p.insert("KindX".into(), "Center".into());
            n.p.insert("KindY".into(), "Center".into());
            n.p.remove("HalfAlpha");
        }
        if let Some(b) = base.filter(|b| n.kind == Kind::Gai && *b != path) {
            n.p.insert("MvSeqOf".into(), key_of(b).to_string());
        }
        if let Some(t) = self.take {
            n.p.insert("MvTake".into(), t.to_string());
            n.p.put("MvStartOff", self.start.clone());
        }
    }

    /// Размер `want` (`None` — исходный `orig`) элементу, который до наложения был `was`; текст и параметры уже
    /// поставлены. Меняется прямоугольник; надпись и подпись кнопки, уже показанные, остаются
    /// свёрстанными по-старому до смены текста или вида, окно — всегда.
    pub(crate) fn size(
        &mut self,
        n: &mut Node,
        orig: (i32, i32),
        want: Option<(i32, i32)>,
        was: Shown,
        data: &mut dyn UiData,
    ) {
        let Some(want) = want else {
            (self.last, self.laid, self.cap) = (None, None, None);
            n.p.put("MvLaid", None);
            n.p.put("MvCapZero", None);
            n.size = orig;
            return;
        };
        let label = n.kind == Kind::Label && !super::build::yes(n.param("MvEdit"));
        // Ось с `Auto` включённая надпись сразу возвращает к размеру по тексту.
        let auto = if label && n.active {
            by_text(n, want, data)
        } else {
            (None, None)
        };
        let fit = |s: (i32, i32)| (auto.0.unwrap_or(s.0), auto.1.unwrap_or(s.1));
        let want = fit(want);
        n.size = want;
        if n.kind == Kind::Window {
            self.laid = Some(orig);
        } else if label || n.kind == Kind::Button {
            let now = sig(n);
            let (size, text) = self.last.take().unwrap_or((was.size, was.sig));
            let size = fit(size);
            if text != now {
                self.laid = None;
            } else if size != want && was.live {
                self.laid.get_or_insert(size);
            }
            if n.kind == Kind::Button && size != want && was.live {
                self.cap = Some(n.btn);
            } else if self.cap != Some(n.btn) {
                self.cap = None;
            }
            self.last = Some((want, now));
        }
        let laid = self.laid.map(fit).filter(|l| *l != want);
        n.p.put("MvLaid", laid.map(|l| format!("{},{}", l.0, l.1)));
        n.p.put("MvCapZero", self.cap.map(|_| "1".to_string()));
    }
}

/// Размер по тексту у осей с `Auto` надписи шириной не по тексту `size.0`: ширина — только без
/// переноса; шрифта нет — ничего.
fn by_text(n: &Node, size: (i32, i32), data: &mut dyn UiData) -> (Option<i32>, Option<i32>) {
    let auto = |k: &str| n.param(k).map(str::trim) == Some("Auto");
    let look = super::draw::label_look(n);
    let (x, y) = (auto("AlignX") && !look.wrap, auto("AlignY"));
    if !x && !y {
        return (None, None);
    }
    let font = (n.param("Font")).and_then(|k| data.font(smooth_font(k.trim(), font_smooth())));
    let Some(f) = font else {
        return (None, None);
    };
    let (w, h) = label::auto_size(&f, &n.text, &look, size.0);
    (x.then_some(w), y.then_some(h))
}

impl Params {
    /// Поставить (`None` — убрать) параметр, не копируя общий с рисованием снимок, когда он и так такой.
    pub(super) fn put(&mut self, k: &str, v: Option<String>) {
        if self.get(k) == v.as_ref() {
            return;
        }
        match v {
            Some(v) => self.insert(k.to_string(), v),
            None => self.remove(k),
        };
    }
}

impl Node {
    /// Размер, под который свёрстано показанное.
    pub(crate) fn laid_size(&self) -> (i32, i32) {
        (self.param("MvLaid").map(super::build::ints))
            .filter(|v| v.len() == 2)
            .map_or(self.size, |v| (v[0], v[1]))
    }
}
