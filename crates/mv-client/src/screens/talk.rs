//! Разговор с кораблём в космосе `ML.Talk`: панель 428×540 у правого края, портрет капитана, имя корабля и вторая строка (вид или
//! характер), текст и ответы — тем же механизмом, что у станции ([`super::station`]: строки в `TalkPA`, подсветка
//! `2Line`, заблокированный — серым без действия); малый радар поверх — рисует игра.
//!
//! Подключён к оклику ИИ (протокол 25, `ServerMsg::Hail`): окно поверх вида системы, ответ — `Cmd::HailAnswer`.
//!
//! Портрет — `CaptainI` и анимация `CaptainA` накоплением, как у капитана игрока; малый радар в `MapPanel` — радар
//! экрана системы.
//!
//! Кнопки `CenterShip` / `CenterPlayer` — камера на собеседника или на себя и три кольца там; при открытии — кольца на
//! собеседнике; щелчок и протаскивание по малому радару — центр камеры; мимо окна — карта под ним тянется (левой и
//! правой кнопкой), приказов нет; текст и ответы прокручиваются стрелками и колесом, как у станции.
//!
//! Ссылка-значок за именем в тексте: разметка `<Object=номер,23,17,0>` от сервера — кнопка
//! `Bm.FormTalk2.2Center2N/A/D` 17×17 в месте 23×17 со сдвигом 3, дочерняя надписи `TalkText` (едет с прокруткой);
//! щелчок — камера на объект и три кольца ([`link_target`]: номер > 0 — корабль, < 0 — планета `−номер − 1`).
//!
//! Пока окно въезжает и выводится текст (20 × 30 + 20 мс от открытия), мышь окна не действует; щелчок по ссылке
//! «открывает окно заново» — портрет `CaptainA` с первого кадра.
//!
//! Вне панели подсказки объектов показывает карта. Во время открытия мышь заблокирована.

use crate::forms::{Form, Kind, Rect};
use mv_media::aft::Font;

/// Появление реплики при открытии.
pub const ENTRY_MS: u64 = 20 * 30;
pub const ANSWERS_MS: u64 = ENTRY_MS + 20;

pub fn entry_offset(width: i32, elapsed: u64) -> i32 {
    const K: [f32; 16] = [
        0., 0.033, 0.078, 0.149, 0.273, 0.44, 0.611, 0.753, 0.888, 0.963, 1.009, 1.025, 1.02,
        1.012, 1.008, 1.,
    ];
    if elapsed >= ENTRY_MS {
        return 0;
    }
    let mut p = 0f32;
    for _ in 0..elapsed / 30 {
        p += 0.05;
    }
    let i = (15. * p) as usize;
    let t = K[i] + (K[i + 1] - K[i]) * (p - i as f32 / 15.) * 15.;
    width - (width as f32 * t).round_ties_even() as i32
}

pub fn reveal(f: &mut Form, elapsed: u64) {
    for (name, at) in [("TalkText", ENTRY_MS + 10), ("TalkPA", ANSWERS_MS)] {
        if let Some(id) = f.find(name)
            && f.nodes[id].active != (elapsed >= at)
        {
            f.set_active(name, elapsed >= at);
        }
    }
}

/// Текст окна заметкой «в журнал»: синий обратно в жёлтый, значки-ссылки вырезаны.
pub fn note_text(text: &str) -> Option<String> {
    let text = text
        .replace("<br>", "\n")
        .replace("<color=0,50,200>", "<color=255,240,100>");
    let (mut out, mut rest) = (String::new(), text.as_str());
    while let Some((head, tail)) = rest.split_once("<Object=") {
        out.push_str(head);
        rest = tail.split_once('>').map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    let t = out.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Имя кнопки-ссылки в тексте разговора: `TalkLink<номер>`.
pub const LINK: &str = "TalkLink";

/// Объект ссылки по номеру разметки: `> 0` — корабль, `< 0` — планета `−номер − 1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    Ship(u32),
    Planet(u32),
}

/// Номер разметки ссылки → объект; 0 — значок ответа, не ссылка.
pub fn link_target(id: i32) -> Option<LinkTarget> {
    match id {
        0 => None,
        1.. => Some(LinkTarget::Ship(id as u32)),
        _ => Some(LinkTarget::Planet((-(id as i64) - 1) as u32)),
    }
}

/// Кнопки-ссылки текста разговора: за каждым объектом разметки с номером ≠ 0 — кнопка 17×17 со
/// сдвигом 3 вправо в его месте, по раскладке надписи `TalkText`.
pub fn links(f: &mut Form, font: &Font) {
    let Some(t) = f.find("TalkText") else {
        return;
    };
    f.clear_added_of(t);
    link_buttons(f, t, font);
}

/// Кнопки-ссылки надписи `t` по её раскладке (текст разговора, строка ответа): у каждого объекта разметки с номером ≠ 0
/// — кнопка 17×17 со сдвигом 3 вправо в его месте.
pub fn link_buttons(f: &mut Form, t: crate::forms::NodeId, font: &Font) {
    let n = &f.nodes[t];
    let look = f.label_layout(n);
    let (w, h) = n.laid_size();
    let objs = crate::forms::label::objects(font, &n.text, &look, w, h);
    for o in objs.into_iter().filter(|o| o.id != 0) {
        let id = f.add_child(t, Kind::Button, Rect::new(o.x + 3, o.y, 17, 17), 0.5);
        let b = &mut f.nodes[id];
        b.name = format!("{LINK}{}", o.id);
        for (k, s) in [
            ("ImageNormal", "N"),
            ("ImageNormalA", "A"),
            ("ImageDown", "D"),
            ("ImageDownA", "D"),
        ] {
            b.p.insert(k.into(), format!("GI,Bm.FormTalk2.2Center2{s}"));
        }
        for (k, s) in [
            ("SoundEnter", "Sound.ButtonEnter"),
            ("SoundLeave", "Sound.ButtonLeave"),
            ("SoundClick", "Sound.ButtonClick"),
        ] {
            b.p.insert(k.into(), s.into());
        }
    }
}

/// Разговор в космосе: портрет капитана (ключ картинки), имя корабля, вторая строка, текст, ответы (номер, подпись,
/// заблокирован).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpaceTalkView {
    pub close_disabled: bool,
    pub portrait: String,
    pub ship: String,
    pub second: String,
    pub text: String,
    pub answers: Vec<(u32, String, bool)>,
    pub snaps: Vec<u32>,
}

/// Разговор из оклика ИИ (протокол 25): портрет — ключ капитана + `i`, вторая строка — вид или характер.
pub fn from_hail(h: &mv_proto::HailInfo) -> SpaceTalkView {
    SpaceTalkView {
        close_disabled: h.close_disabled,
        portrait: format!("{}i", h.captain),
        ship: h.name.clone(),
        second: h.kind_line.clone().unwrap_or_default(),
        text: h.text.clone(),
        answers: h
            .answers
            .iter()
            .map(|a| (a.id, a.text.clone(), a.blocked))
            .collect(),
        snaps: h.answers.iter().filter(|a| a.snap).map(|a| a.id).collect(),
    }
}

pub(super) fn drone_title(f: &mut Form, name: &str, font: &Font) {
    if let Some(i) = f.find("TalkShip") {
        let width = f.nodes[i].size.0;
        f.nodes[i].text = mv_media::aft::wrap(font, name, (width - 12).max(1));
    }
}

pub(super) fn fill_dialog(f: &mut Form, v: &SpaceTalkView, font: Option<&Font>, portrait: &str) {
    super::pilot::captain_anim(f, "CaptainA", portrait);
    f.set_active("CaptainA", true);
    if let Some(id) = f.find("CaptainI") {
        f.nodes[id].active = true;
        f.nodes[id]
            .p
            .insert("Image".into(), format!("GI,{portrait}"));
    }
    f.set_disabled("Close", v.close_disabled);
    // «В журнал» снова доступна с каждым новым текстом.
    f.set_disabled("UserMsgAdd", false);
    f.set_text("TalkShip", &v.ship);
    f.set_text("TalkShipChar", &v.second);
    let text = v.text.replace("<br>", "\n");
    f.set_text("TalkText", &super::info::recolor(text.trim()));
    super::station::set_dialog_font(f);
    // На новой реплике в космосе ответы начинаются сверху, даже если их
    // подписи прежние.
    let top = f.find("TalkPA").and_then(|pa| {
        f.nodes[pa].p.remove("MvAnsSig");
        // Исключение — ответ с признаком `snap` ([`super::station::answer_chosen`]).
        let snap = f.nodes[pa].p.remove("MvAnsKeep").is_some();
        let offset = f.nodes[pa].p.get("MvAnsTop")?.parse::<i32>().ok()?;
        snap.then_some((pa, offset, f.mouse))
    });
    super::station::answers(f, &v.answers, font);
    if let Some((pa, offset, mouse)) = top {
        // Список на том же месте — мышь тоже. Иначе колесо над последним
        // переключателем крутит текст, пока мышь снова не сдвинется.
        f.mouse = mouse;
        super::station::set_answers_top(f, pa, offset);
        f.relayout();
    }
}
