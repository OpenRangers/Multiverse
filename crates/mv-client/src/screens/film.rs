use crate::forms::{Form, Kind, Rect, build, res::Res};

/// Что видно на пульте.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// Номер записи (0 — самая старая) и сколько их.
    pub idx: usize,
    pub count: usize,
    /// Дата дня записи.
    pub date: String,
    /// Идёт воспроизведение (видна «пауза»).
    pub playing: bool,
}

/// Узлы, которые экран не показывает: фон рисует сцена, радар и помехи собирает PlanetUi, служебные ползунки скрыты.
const HIDDEN: [&str; 9] = [
    "StarField",
    "StarFieldImg",
    "StarFieldM",
    "SpaceImg",
    "MapPanel",
    "MapPanelA",
    "FPS",
    "SBSpeed",
    "SBFrame",
];

/// Форма `Film` под экран `size`.
pub fn open(res: &Res, size: (i32, i32)) -> Option<Form> {
    let mut f = build::build(&res.cfg, "Film")?;
    f.layout(size.0, size.1, &|k| res.frame(k));
    if let Some(id) = f.find("FPS") {
        let n = &mut f.nodes[id];
        n.pos.0 += size.0 / 2 - 50 - n.rect.x;
        n.pos.1 += 10 - n.rect.y;
        f.relayout();
    }
    for n in HIDDEN {
        if f.find(n).is_some() {
            f.set_active(n, false);
        }
    }
    Some(f)
}

/// Ширина картинки `key` (без `GI,`), иначе `def`.
fn width(res: &Res, key: &str, def: i32) -> i32 {
    res.frame(key).map_or(def, |r| r.2 as i32)
}

/// Рамка ползунка дня в координатах `PanelFilm` и ширины стрелок: (x, y, w, h), левая, правая.
fn bar(f: &Form, res: &Res) -> Option<(Rect, i32, i32)> {
    let id = f.find("PF_SBTurn")?;
    let n = &f.nodes[id];
    let r = Rect::new(n.pos.0, n.pos.1, n.size.0, n.size.1);
    let wl = width(res, "Bm.PanelFilm2.2LeftN", 19);
    let wr = width(res, "Bm.PanelFilm2.2RightN", 19);
    Some((r, wl, wr))
}

/// Бегунок: начало и длина на дорожке `[t0, t0 + track)`.
fn thumb(t0: i32, track: i32, idx: usize, count: usize, min: i32) -> (i32, i32) {
    let count = count.max(1);
    let len = (track / count as i32).max(min).min(track);
    let at = if count > 1 {
        t0 + (track - len) * idx.min(count - 1) as i32 / (count - 1) as i32
    } else {
        t0
    };
    (at, len)
}

/// Картинка-часть ползунка `name` в `PanelFilm`: найти или добавить.
fn part(f: &mut Form, panel: usize, name: &str, key: &str, r: Rect, stretch: bool) {
    let id = match f.nodes[panel]
        .children
        .iter()
        .copied()
        .find(|&c| f.nodes[c].name == name)
    {
        Some(id) => id,
        None => {
            let id = f.add_child(panel, Kind::Image, r, 7.0);
            let n = &mut f.nodes[id];
            n.name = name.into();
            n.p.insert("Image".into(), format!("GI,{key}"));
            n.p.insert("KindX".into(), "Left".into());
            n.p.insert("KindY".into(), "Top".into());
            if stretch {
                n.p.insert("MvStretch".into(), "True".into());
            }
            id
        }
    };
    let n = &mut f.nodes[id];
    n.pos = (r.x, r.y);
    n.size = (r.w, r.h);
    n.active = r.w > 0 && r.h > 0;
}

/// Пульт по состоянию: «пуск» или «пауза», дата, ползунок дня (стрелки и бегунок `2Top` / `2Center` / `2Bottom`).
pub fn set(f: &mut Form, res: &Res, s: &State) {
    if f.find("PF_Play").is_some() {
        f.set_active("PF_Play", !s.playing);
        f.set_active("PF_Stop", s.playing);
    }
    f.set_text("PF_Date", &s.date);
    let (Some(panel), Some((r, wl, wr))) = (f.find("PanelFilm"), bar(f, res)) else {
        return;
    };
    let ht = width(res, "Bm.PanelFilm2.2TopN", 4);
    let hb = width(res, "Bm.PanelFilm2.2BottomN", 4);
    let (t0, track) = (r.x + wl, r.w - wl - wr);
    // Страница равна одному дню. Минимум — сумма концов бегунка.
    let (at, len) = thumb(t0, track, s.idx, s.count, ht + hb);
    let mid = (len - ht - hb).max(0);
    let parts = [
        (
            "MvSbLeft",
            "Bm.PanelFilm2.2LeftN",
            Rect::new(r.x, r.y, wl, r.h),
            false,
        ),
        (
            "MvSbRight",
            "Bm.PanelFilm2.2RightN",
            Rect::new(r.x + r.w - wr, r.y, wr, r.h),
            false,
        ),
        (
            "MvSbTop",
            "Bm.PanelFilm2.2TopN",
            Rect::new(at, r.y, ht, r.h),
            false,
        ),
        (
            "MvSbCenter",
            "Bm.PanelFilm2.2CenterN",
            Rect::new(at + ht, r.y, mid, r.h),
            true,
        ),
        (
            "MvSbBottom",
            "Bm.PanelFilm2.2BottomN",
            Rect::new(at + ht + mid, r.y, hb, r.h),
            false,
        ),
    ];
    for (name, key, rect, stretch) in parts {
        part(f, panel, name, key, rect, stretch);
    }
    f.relayout();
}

/// Щелчок по ползунку дня: стрелки и дорожка сдвигают на одну запись (оба шага равны 1).
pub fn bar_click(f: &Form, res: &Res, (x, y): (i32, i32), s: &State) -> Option<usize> {
    let panel = f.find("PanelFilm")?;
    let (r, wl, wr) = bar(f, res)?;
    let abs = f.nodes[panel].rect;
    let (lx, ly) = (x - abs.x, y - abs.y);
    if !r.has(lx, ly) || s.count == 0 {
        return None;
    }
    let last = s.count - 1;
    let (t0, track) = (r.x + wl, r.w - wl - wr);
    let min = width(res, "Bm.PanelFilm2.2TopN", 4) + width(res, "Bm.PanelFilm2.2BottomN", 4);
    let (at, len) = thumb(t0, track, s.idx, s.count, min);
    Some(if lx < at {
        s.idx.saturating_sub(1)
    } else if lx >= at + len {
        (s.idx + 1).min(last)
    } else {
        s.idx
    })
}

/// Запись, чей бегунок ближе всего к точке `lx` (в координатах `PanelFilm`) на дорожке `(t0, длина)`.
fn nearest(res: &Res, (t0, track): (i32, i32), lx: i32, s: &State) -> usize {
    let last = s.count.saturating_sub(1);
    if last == 0 {
        return 0;
    }
    let ht = width(res, "Bm.PanelFilm2.2TopN", 4);
    let hb = width(res, "Bm.PanelFilm2.2BottomN", 4);
    (0..=last)
        .min_by_key(|&i| {
            let (at, len) = thumb(t0, track, i, s.count, ht + hb);
            (at + len / 2 - lx).abs()
        })
        .unwrap_or(s.idx)
}

/// Нажатие начинается на бегунке. Щелчок по дорожке сразу меняет позицию на один шаг.
pub fn on_track(f: &Form, res: &Res, (x, y): (i32, i32)) -> bool {
    let (Some(panel), Some((r, wl, wr))) = (f.find("PanelFilm"), bar(f, res)) else {
        return false;
    };
    let abs = f.nodes[panel].rect;
    let (lx, ly) = (x - abs.x, y - abs.y);
    let (Some(first), Some(last)) = (f.find("MvSbTop"), f.find("MvSbBottom")) else {
        return false;
    };
    let a = f.nodes[first].rect;
    let b = f.nodes[last].rect;
    r.has(lx, ly) && lx >= r.x + wl && lx < r.x + r.w - wr && x >= a.x && x < b.x + b.w
}

/// Бегунок дня тащат: запись, чей бегунок ближе всего к `x` экрана (за краями дорожки — крайняя).
pub fn drag_idx(f: &Form, res: &Res, x: i32, s: &State) -> Option<usize> {
    let panel = f.find("PanelFilm")?;
    let (r, wl, wr) = bar(f, res)?;
    if s.count == 0 {
        return None;
    }
    let lx = x - f.nodes[panel].rect.x;
    Some(nearest(res, (r.x + wl, r.w - wl - wr), lx, s))
}
