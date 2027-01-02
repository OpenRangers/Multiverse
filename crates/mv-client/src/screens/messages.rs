/// Сообщение полосы: ключ, вид, текст.
#[derive(Clone, Debug, PartialEq)]
pub struct Msg {
    pub key: String,
    pub kind: u8,
    pub text: String,
    /// Прочитано (сервером или наведением в этом запуске).
    pub read: bool,
    /// Своя картинка значка вместо картинки вида; пусто — по виду.
    pub pic: String,
}

/// Эфир к игроку: сообщение вида 1, у которого свой корабль — среди кораблей 1…3, становится видом 10
/// (значок, звук и порядок — как у вида 10).
pub fn ether_to_player(m: &mv_proto::MessageInfo, ship: u32) -> u8 {
    if m.kind == 1 && ship != 0 && m.ships.contains(&ship) {
        10
    } else {
        m.kind
    }
}

/// Мигает ли значок: непрочитанные виды 0 и 6.
pub fn blinks(m: &Msg) -> bool {
    !m.read && matches!(m.kind, 0 | 6)
}

pub fn blink_alpha(now: u64) -> f32 {
    let s = ((now / 40) % 32) as i32;
    let a = if s < 16 {
        255 - 8 * s
    } else {
        127 + 8 * (s - 16)
    };
    a as f32 / 255.0
}

/// Мигание: у мигающих значков — непрозрачность обычной картинки `MvAlpha`, у остальных — снята.
pub fn blink(f: &mut Form, msgs: &[Msg], now: u64) {
    let a = format!("{:.4}", blink_alpha(now));
    for n in f.nodes.iter_mut() {
        let Some(idx) = n
            .name
            .strip_prefix("MvMsg")
            .and_then(|s| s.parse::<usize>().ok())
        else {
            continue;
        };
        if msgs.get(idx).is_some_and(blinks) {
            n.p.insert("MvAlpha".into(), a.clone());
        } else {
            n.p.remove("MvAlpha");
        }
    }
}

/// Звуки новых сообщений при перестройке. У записи с ключом смена текста
/// (например, остатка дней задания) звук не повторяет. Смена вида 3 → 4 / 5 звучит.
/// Вид, сменившийся молча (`silent`), — тоже нет. Без ключа различаем записи по тексту. Звучат виды 0…6 и 8, по первому совпадению: вид 4 —
/// `QuestOk`, вид 5 — `QuestCancel`, иначе `NewMsg`; каждый звук — не больше раза.
pub fn sounds(
    ship: u32,
    old: &[mv_proto::MessageInfo],
    new: &[mv_proto::MessageInfo],
) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for m in new {
        let kind = ether_to_player(m, ship);
        let seen = old.iter().any(|o| {
            let old_kind = ether_to_player(o, ship);
            o.key == m.key
                && if m.key.is_empty() {
                    old_kind == kind && o.text == m.text
                } else {
                    old_kind == kind || m.silent
                }
        });
        if seen || !matches!(kind, 0..=6 | 8) {
            continue;
        }
        let pick = [
            (m.kind == 4, "Sound.QuestOk"),
            (m.kind == 5, "Sound.QuestCancel"),
            (m.sound == 0, "Sound.NewMsg"),
            (m.sound == 1, "Sound.LiberationSystem"),
        ]
        .into_iter()
        .find(|(ok, s)| *ok && !out.contains(s));
        if let Some((_, s)) = pick {
            out.push(s);
        }
    }
    out
}

/// Имена картинок значков по виду сообщения: `Bm.MsgPlayer.2<имя>N`.
const ICONS: [&str; 11] = [
    "Galaxy",
    "Ether",
    "ShipPlus",
    "QuestNormal",
    "QuestOk",
    "QuestCancel",
    "Tips",
    "User",
    "ShipMinus",
    "Storage",
    "Ether2",
];

/// Начало ключа картинок значка: своя картинка сообщения — имя вместо имени вида: у всех модов
/// SRU `CustomEther('MMStorage', …)` — это `Bm.MsgPlayer.2MMStorage<N/A/D>`.
fn icon(m: &Msg) -> String {
    let kind = || *ICONS.get(usize::from(m.kind)).unwrap_or(&"Tips");
    let name = if m.pic.is_empty() { kind() } else { &m.pic };
    format!("Bm.MsgPlayer.2{name}")
}

/// Можно ли удалить сообщение правой кнопкой: виды 3 (текущие задания) и 9 (склад) — нет.
pub fn deletable(kind: u8) -> bool {
    !matches!(kind, 3 | 9)
}

use crate::forms::{Form, Kind, Rect};

/// Шаг значков (ширина 20 + 2) и размер значка.
const STEP: i32 = 22;
const ICON: i32 = 20;
/// Поля стиля окна `Style.Window.2Tips` (`WorkSubRect`): слева, сверху, справа, снизу.
const TIPS: (i32, i32, i32, i32) = (50, 7, 10, 17);
/// Ширина переноса текста окна — надпись `PM_LabelMsg` 500 в данных.
const WRAP: i32 = 500;

fn message_size(text_height: i32) -> (i32, i32) {
    let h = (text_height + 4 + TIPS.1 + TIPS.3).max(84);
    (561, h + (3 - h % 3) % 3)
}

pub fn fill(f: &mut Form, msgs: &[Msg]) {
    let n = msgs.len();
    let Some(panel) = f.find("PM_PanelMsg") else {
        return;
    };
    f.clear_added_of(panel);
    f.nodes[panel].active = n > 0;
    let (w, h) = f.nodes[panel].size;
    let fit = ((w - 44) / STEP).max(0) as usize;
    let first = n.saturating_sub(fit + 1);
    for (slot, idx) in (first..n).enumerate() {
        let r = Rect::new(slot as i32 * STEP, (h - ICON) / 2, ICON, ICON);
        let id = f.add_child(panel, Kind::Button, r, 0.0);
        let node = &mut f.nodes[id];
        node.name = format!("MvMsg{idx}");
        let icon = icon(&msgs[idx]);
        for (k, s) in [
            ("ImageNormal", 'N'),
            ("ImageNormalA", 'A'),
            ("ImageDown", 'D'),
        ] {
            node.p.insert(k.into(), format!("GI,{icon}{s}"));
        }
        for (k, s) in [
            ("SoundEnter", "Sound.ButtonInfoEnter"),
            ("SoundLeave", "Sound.ButtonInfoLeave"),
            ("SoundClick", "Sound.ButtonInfoClick"),
        ] {
            node.p.insert(k.into(), s.into());
        }
    }
    if f.find("PM_WinMsg").is_some() {
        f.set_active("PM_WinMsg", false);
    }
    f.relayout();
}

/// Номер сообщения под мышью и рамка его значка.
pub fn under(f: &Form) -> Option<(usize, Rect)> {
    under_at(f, f.mouse)
}

/// Номер сообщения и рамка значка в точке `(x, y)`.
pub fn under_at(f: &Form, (x, y): (i32, i32)) -> Option<(usize, Rect)> {
    let panel = f.find("PM_PanelMsg")?;
    f.nodes.iter().enumerate().find_map(|(id, n)| {
        let idx: usize = n.name.strip_prefix("MvMsg")?.parse().ok()?;
        (n.parent == Some(panel) && n.clip.has(x, y) && f.shown(id)).then_some((idx, n.rect))
    })
}

/// У склада в сейве есть пустые строки перед разделителями сводки и конечный
/// перевод строки. На экране они не занимают места (пара lp2641030).
/// Сам текст оставляем прежним для проверки прочтения сообщения.
fn tooltip_text(kind: u8, text: &str) -> std::borrow::Cow<'_, str> {
    if kind == 9 {
        text.lines()
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
            .into()
    } else {
        text.into()
    }
}

/// Мышь над значком — окно сообщения. Левый край на середине значка, низ на 5 выше значка.
pub fn hover(f: &mut Form, msgs: &[Msg], res: &mut crate::forms::res::Res) {
    if f.find("PM_PanelMsg").is_none() {
        return;
    }
    let under = under(f);
    let shown = f.find("PM_WinMsg").is_some_and(|id| f.nodes[id].active);
    let Some((idx, icon)) = under.filter(|(i, _)| *i < msgs.len()) else {
        if shown {
            f.set_active("PM_WinMsg", false);
        }
        return;
    };
    let shown_text = tooltip_text(msgs[idx].kind, &msgs[idx].text);
    let text = shown_text.as_ref();
    f.set_text("PM_LabelMsg", text);
    let Some(label) = f.find("PM_LabelMsg") else {
        return;
    };
    let n = &mut f.nodes[label];
    n.p.insert("AlignY".into(), "Center".into());
    let font = n.param("Font").unwrap_or("Font.2Normal").trim();
    let font = super::settings::smooth_font(font, super::settings::font_smooth());
    let th = res.font(font).map_or(0, |font| {
        crate::forms::label::height(&font, &n.text, &crate::forms::draw::label_look(n), WRAP)
    });
    let (ww, wh) = message_size(th);
    n.pos = (TIPS.0, TIPS.1);
    n.size = (ww - TIPS.0 - TIPS.2, wh - TIPS.1 - TIPS.3);
    if let Some(id) = f.find("PM_WinMsg") {
        let n = &mut f.nodes[id];
        n.size = (ww, wh);
        n.pos = (icon.x + icon.w / 2, icon.y - 5 - wh);
        n.active = true;
    }
    f.relayout();
}

/// Уезд и въезд полосы: `down` — полоса опускается до `H − 5`, иначе поднимается до места покоя; 1 точка за
/// 10 мс, `t` — время последнего шага. Место покоя — где полоса стояла при первом вызове на этой форме (при открытии
/// экрана — сразу на месте).
pub fn slide(f: &mut Form, down: bool, t: &mut u64, now: u64) {
    let Some(id) = f.find("PM_PanelMsg") else {
        return;
    };
    let h = f.size.1;
    let parent_y = f.nodes[id].parent.map_or(0, |p| f.nodes[p].abs.1);
    let n = &mut f.nodes[id];
    let Some(rest) = n.p.get("MvRestY").and_then(|v| v.parse::<i32>().ok()) else {
        let top = parent_y + n.pos.1 - n.sme.1;
        n.p.insert("MvRestY".into(), n.pos.1.to_string());
        n.p.insert("MvLowY".into(), (n.pos.1 + (h - 5 - top)).to_string());
        *t = now;
        return;
    };
    let low =
        n.p.get("MvLowY")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(rest);
    let target = if down { low } else { rest };
    if n.pos.1 == target {
        *t = now;
        return;
    }
    let steps = (now.saturating_sub(*t) / 10).min(1000) as i32;
    if steps == 0 {
        return;
    }
    *t = now - now.saturating_sub(*t) % 10;
    n.pos.1 = if target > n.pos.1 {
        (n.pos.1 + steps).min(target)
    } else {
        (n.pos.1 - steps).max(target)
    };
    f.relayout();
}

/// Кадров и мс на кадр анимации удаления `MsgDel`.
const DEL_FRAMES: u64 = 16;
const DEL_MS: u64 = 25;
/// Размер кадра `MsgDel`.
const DEL_SIZE: i32 = 32;

/// Идущее удаление сообщения правой кнопкой.
#[derive(Clone, Debug)]
pub struct Deleting {
    /// Номер удаляемого сообщения в полосе и его ключ (команда серверу).
    pub idx: usize,
    pub key: String,
    start: u64,
    /// Номера сообщений видимых значков и их исходные `x` от панели.
    xs: Vec<(usize, i32)>,
    /// Есть скрытые слева — левые значки едут вправо; иначе правые влево.
    left: bool,
}

/// Начать удаление: окно текста прячется, значок выключается, на его центре — `Bm.PanelMain2.MsgDel`,
/// запоминаются `x` значков. Значка сообщения `idx` в полосе нет — `None`.
pub fn start_delete(f: &mut Form, msgs: &[Msg], idx: usize, now: u64) -> Option<Deleting> {
    let panel = f.find("PM_PanelMsg")?;
    let name = format!("MvMsg{idx}");
    let icon = f.nodes[panel]
        .children
        .iter()
        .copied()
        .find(|&c| f.nodes[c].active && f.nodes[c].name == name)?;
    let xs = f.nodes[panel]
        .children
        .iter()
        .filter_map(|&c| {
            let n = &f.nodes[c];
            let i: usize = n.name.strip_prefix("MvMsg")?.parse().ok()?;
            Some((i, n.pos.0))
        })
        .collect();
    let w = f.nodes[panel].size.0;
    let left = msgs.len() > ((w - STEP) / STEP).max(0) as usize;
    if f.find("PM_WinMsg").is_some() {
        f.set_active("PM_WinMsg", false);
    }
    let (x, y) = f.nodes[icon].pos;
    f.nodes[icon].active = false;
    let c = (DEL_SIZE - ICON) / 2;
    let r = Rect::new(x - c, y - c, DEL_SIZE, DEL_SIZE);
    let id = f.add_child(panel, Kind::Image, r, 0.0);
    let n = &mut f.nodes[id];
    n.name = "MvMsgDel".into();
    n.p.insert("Image".into(), "GI,Bm.PanelMain2.MsgDel".into());
    n.p.insert("MvFrame".into(), "0".into());
    n.p.insert("KindX".into(), "Left".into());
    n.p.insert("KindY".into(), "Top".into());
    f.relayout();
    Some(Deleting {
        idx,
        key: msgs.get(idx).map_or_else(String::new, |m| m.key.clone()),
        start: now,
        xs,
        left,
    })
}

/// Шаг удаления в момент `now`: `k` смен кадра, сдвиг `Round(22 · k / 16)` (к чётному, как `Round` Delphi);
/// `true` — цикл анимации кончился (16 кадров, 400 мс).
pub fn step_delete(f: &mut Form, d: &Deleting, now: u64) -> bool {
    let k = (now.saturating_sub(d.start) / DEL_MS).min(DEL_FRAMES);
    let shift = (f64::from(STEP) * k as f64 / DEL_FRAMES as f64).round_ties_even() as i32;
    let Some(panel) = f.find("PM_PanelMsg") else {
        return k >= DEL_FRAMES;
    };
    for c in f.nodes[panel].children.clone() {
        let n = &mut f.nodes[c];
        if n.name == "MvMsgDel" {
            n.p.insert("MvFrame".into(), k.min(DEL_FRAMES - 1).to_string());
            continue;
        }
        let Some(i) = n
            .name
            .strip_prefix("MvMsg")
            .and_then(|s| s.parse::<usize>().ok())
        else {
            continue;
        };
        let Some(&(_, x0)) = d.xs.iter().find(|(j, _)| *j == i) else {
            continue;
        };
        n.pos.0 = match (d.left, i.cmp(&d.idx)) {
            (true, std::cmp::Ordering::Less) => x0 + shift,
            (false, std::cmp::Ordering::Greater) => x0 - shift,
            _ => x0,
        };
    }
    f.relayout();
    k >= DEL_FRAMES
}
