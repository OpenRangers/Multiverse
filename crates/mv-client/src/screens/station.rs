use crate::forms::{Form, Kind, Rect};
use mv_media::aft::{self, Font};

/// Владельцы по номеру расы.
const OWNERS: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];

#[derive(Default, Debug, Clone)]
pub struct Portrait {
    start: Option<u64>,
    speaking: bool,
    pub queued: bool,
}

impl Portrait {
    pub(super) fn opened(now: u64, mode: i32) -> Self {
        Self {
            start: Some(now),
            speaking: mode == 2,
            queued: false,
        }
    }

    /// Экран с портретом открыт (круги уже идут).
    pub(super) fn is_open(&self) -> bool {
        self.start.is_some()
    }

    /// Возврат с экрана корабля: под ним портрет стоял (`away` мс) — текущий круг доигрывает с того же места, следующий
    /// — «речь» с кадра 0.
    pub(super) fn resume(&mut self, away: u64) {
        self.start = self.start.map(|t| t + away);
        self.queued = true;
    }

    fn frame(&mut self, now: u64, mode: i32, lengths: [u64; 2]) -> (usize, usize) {
        if self.start.is_none() {
            self.speaking = mode == 2;
            self.start = Some(now);
        }
        if mode != 2 {
            self.speaking = false;
            self.queued = false;
        }
        if mode == 0 {
            return (0, 0);
        }
        let mut start = self.start.unwrap_or(now);
        loop {
            let which = usize::from(self.speaking);
            let n = lengths[which].max(1);
            let elapsed = now.saturating_sub(start);
            if elapsed < n * 75 || (!self.queued && !self.speaking) {
                self.start = Some(start + elapsed / (n * 75) * (n * 75));
                return (which, ((elapsed / 75) % n) as usize);
            }
            start += n * 75;
            self.speaking = std::mem::take(&mut self.queued);
        }
    }

    pub fn draw(
        &mut self,
        f: &mut Form,
        now: u64,
        sheet: &mut dyn FnMut(&str) -> Option<crate::assets::Sheet>,
    ) {
        let Some(g) = PANELS
            .iter()
            .filter_map(|n| f.find(n))
            .find(|&id| f.nodes[id].active)
        else {
            return;
        };
        let names = if super::gov::hd_portrait(f.size) {
            ["PanelHD_Anim0", "PanelHD_Anim1"]
        } else {
            ["Panel_Anim0", "Panel_Anim1"]
        };
        let [Some(a), Some(b)] = names.map(|name| f.find_under(g, name)) else {
            return;
        };
        let ids = [a, b];
        let seq = ids.map(|id| {
            f.nodes[id]
                .param("Frame")
                .and_then(crate::forms::res::frame_seq)
        });
        let lengths = [0, 1].map(|i| {
            if let Some(frames) = &seq[i] {
                return frames.len() as u64;
            }
            f.nodes[ids[i]]
                .param("Image")
                .and_then(|s| sheet(crate::forms::layout::key_of(s)))
                .map_or(0, |s| u64::from(s.n))
        });
        if lengths.contains(&0) {
            return;
        }
        let (which, k) = self.frame(now, super::settings::live().anim_gov, lengths);
        let frame = seq[which]
            .as_ref()
            .and_then(|v| v.get(k))
            .map_or(k as u32, |x| x.0);
        let flip = !f.nodes[ids[which]].active || f.nodes[ids[1 - which]].active;
        f.nodes[ids[which]].active = true;
        f.nodes[ids[1 - which]].active = false;
        f.nodes[ids[which]]
            .p
            .insert("MvFrame".into(), frame.to_string());
        if flip {
            f.relayout();
        }
    }
}

/// Ключи фонов станций всех видов и владельцев (`bg_key` без особых имён) — заказать заранее: экран станции после
/// стыковки — без чёрного кадра.
pub fn backdrop_keys() -> Vec<String> {
    let mut out = Vec::new();
    for k in ["RC", "PB", "SB", "WB", "BK", "MC", "CB"] {
        out.push(format!("Bm.FormRuins.2{k}bg"));
        for o in OWNERS {
            out.push(format!("Bm.FormRuins.2{k}{o}bg"));
        }
    }
    out
}
/// Панели портретов.
pub const PANELS: [&str; 13] = [
    "PanelMaloc",
    "PanelMalocWB",
    "PanelPeleng",
    "PanelPelengWB",
    "PanelPeoplePB",
    "PanelFei",
    "PanelFeiSB",
    "PanelGaal",
    "PanelGaalSB",
    "PanelGaalMC",
    "PanelPeople",
    "PanelPeopleHolo",
    "PanelFeiCB",
];
/// Высота строки ответа без шрифта.
const ROW_H: i32 = 24;
/// Встроенный объект в начале ответа: место под значок `2Answer`.
pub const ICON_OBJ: &str = "<Object=0,20,14,0>";

/// Разговор станции: вид (`RC`, `PB`, `WB`, `SB`, `BK`, `MC`, `CB`, `UB`), владелец (раса 0…4), особое имя вида, текст
/// и ответы — номер, подпись, заблокирован.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TalkView {
    pub kind: String,
    pub owner: u8,
    pub special: Option<String>,
    pub text: String,
    pub answers: Vec<(u32, String, bool)>,
    /// Фон вместо обычного фона станции.
    pub background: Option<String>,
    /// Стол `Table2` вместо `Table`.
    pub table2: bool,
}

fn owner(v: &TalkView) -> &'static str {
    OWNERS
        .get(usize::from(v.owner))
        .copied()
        .unwrap_or("People")
}

/// Панель портрета — первая, что есть в форме: `Panel<владелец><особое>` / `Panel<особое>`, `Panel<владелец><вид>`,
/// `Panel<владелец>`, иначе `PanelPeoplePB`.
pub fn panel_name(has: &dyn Fn(&str) -> bool, v: &TalkView) -> String {
    if v.kind == "Bridge"
        && let Some(panel) = v.special.as_ref().filter(|s| has(s))
    {
        return panel.clone();
    }
    let o = owner(v);
    let mut cands = Vec::new();
    if let Some(s) = &v.special {
        cands.push(format!("Panel{o}{s}"));
        cands.push(format!("Panel{s}"));
    }
    cands.push(format!("Panel{o}{}", v.kind));
    cands.push(format!("Panel{o}"));
    cands
        .into_iter()
        .find(|n| has(n))
        .unwrap_or_else(|| "PanelPeoplePB".into())
}

/// Фон: `Bm.FormRuins.2<вид><владелец>bg`, если он есть в данных, иначе `Bm.FormRuins.2<вид>bg`; при особом имени
/// вида — `Bm.FormRuins.2<особое>bg`, а нет такого в данных — `Bm.FormRuins.2<вид>bg`, без владельца.
pub fn bg_key(exists: &dyn Fn(&str) -> bool, v: &TalkView) -> String {
    if let Some(b) = &v.background {
        return b.clone();
    }
    let full = match &v.special {
        Some(s) => format!("Bm.FormRuins.2{s}bg"),
        None => format!("Bm.FormRuins.2{}{}bg", v.kind, owner(v)),
    };
    if exists(&full) {
        full
    } else {
        format!("Bm.FormRuins.2{}bg", v.kind)
    }
}

/// Небо звезды за военной базой: анимация
/// `DATA/BGObj/bgNN.gai` звезды станции, кадр 0 неподвижно; у прочих станций и без номера неба — выключено.
pub fn star_backdrop(f: &mut Form, node: &str, v: &TalkView, bg: Option<i32>) {
    let on = matches!(v.kind.as_str(), "WB" | "Bridge") && bg.is_some();
    if let (Some(id), Some(bg)) = (f.find(node), bg.filter(|_| on)) {
        let p = &mut f.nodes[id].p;
        p.insert("Image".into(), format!("GI,file:DATA/BGObj/bg{bg:02}.gai"));
        p.insert("MvFrame".into(), "0".into());
        p.insert("Stop".into(), "True".into());
    }
    f.set_active(node, on);
}

/// Режим «станция» экранов разделов — ангара и магазина: кнопки
/// станции `PR_*` вместо кнопок планеты, фон `BGCity` — `Bm.FormRuins.2<вид>bg` (по особому имени вида, если такая
/// картинка есть). Небо звезды `BGCity2` у военной базы — [`star_backdrop`].
pub fn section_mode(f: &mut Form, v: &TalkView, exists: &dyn Fn(&str) -> bool) {
    f.set_active("PanelPlanet", false);
    f.set_active("PanelRuins", true);
    let special = v
        .special
        .as_ref()
        .map(|s| format!("Bm.FormRuins.2{s}bg"))
        .filter(|k| exists(k));
    let bg = special.unwrap_or_else(|| format!("Bm.FormRuins.2{}bg", v.kind));
    f.set_image("BGCity", &bg);
    f.set_active("BGCity", true);
    f.set_active("BGCity2", false);
}

/// Обычный портрет панели `panel` у стола при HD-экране и настройке «столы»: `Y = H div 10`,
/// `TY = Y + (h₀ div 10) · 6`, оба вниз на `H − низ`, если экран ниже стола. Стол — `(W div 2 + (W div 2 − wт) div 2 +
/// xт, TY + yт)` по точке из данных; портрет `I` — `((W div 4) · 3 − w₀ div 2 − I · (x₀ − x₁), Y + I · (h₀ − h₁))`.
/// `second` — виден `Table2`, если он у панели есть.
fn tables(f: &mut Form, panel: usize, second: bool) {
    let (w, h) = f.size;
    let (Some(a0), Some(a1), Some(t)) = (
        f.find_under(panel, "Panel_Anim0"),
        f.find_under(panel, "Panel_Anim1"),
        f.find_under(panel, "Table"),
    ) else {
        return;
    };
    let t2 = f.find_under(panel, "Table2");
    let base = f.nodes[panel].abs;
    // Точка стола — из данных: форма заполняется не один раз.
    let data = |f: &Form, id: usize| {
        let mut v = (f.nodes[id].param("Pos").unwrap_or(""))
            .split(',')
            .map(|s| s.trim().parse().unwrap_or(0));
        (v.next().unwrap_or(0), v.next().unwrap_or(0))
    };
    let bottom = |f: &Form, id: usize, share: f64| {
        share * f64::from(f.nodes[id].size.1) + f64::from(data(f, id).1)
    };
    let (x0, (w0, h0)) = (f.nodes[a0].pos.0, f.nodes[a0].size);
    let (x1, h1) = (f.nodes[a1].pos.0, f.nodes[a1].size.1);
    let mut y = h / 10;
    let mut ty = y + (h0 / 10) * 6;
    let mut low = bottom(f, t, 0.95);
    if let Some(t2) = t2 {
        low = low.min(bottom(f, t2, 0.9));
    }
    let low = ty + low.round_ties_even() as i32;
    if h > low {
        y += h - low;
        ty += h - low;
    }
    let at = |x: i32, y: i32| (x - base.0, y - base.1);
    let shown = t2.filter(|_| second).unwrap_or(t);
    for id in [Some(t), t2].into_iter().flatten() {
        let ((dx, dy), tw) = (data(f, id), f.nodes[id].size.0);
        f.nodes[id].pos = at(w / 2 + (w / 2 - tw) / 2 + dx, ty + dy);
        f.nodes[id].active = id == shown;
    }
    let x = (w / 4) * 3 - w0 / 2;
    f.nodes[a0].pos = at(x, y);
    f.nodes[a1].pos = at(x - (x0 - x1), y + (h0 - h1));
    f.relayout();
}

/// Заполнить форму: фон, портрет, текст, ответы. `exists` — есть ли картинка с таким ключом в данных.
pub fn fill(f: &mut Form, v: &TalkView, exists: &dyn Fn(&str) -> bool, font: Option<&Font>) {
    if let Some(id) = f.find("ImageBG") {
        f.nodes[id]
            .p
            .insert("Image".into(), format!("GI,{}", bg_key(exists, v)));
    }
    f.set_active("ImageBG2", false);
    let names: Vec<String> = f.nodes.iter().map(|n| n.name.clone()).collect();
    let panel = panel_name(&|n| names.iter().any(|x| x == n), v);
    for p in PANELS {
        f.set_active(p, p == panel);
    }
    let custom: Vec<String> = f
        .nodes
        .iter()
        .enumerate()
        .filter(|(id, n)| {
            n.name.starts_with("Panel")
                && !PANELS.contains(&n.name.as_str())
                && f.find_under(*id, "Panel_Anim0").is_some()
        })
        .map(|(_, n)| n.name.clone())
        .collect();
    for p in custom {
        f.set_active(&p, p == panel);
    }
    if !PANELS.contains(&panel.as_str()) {
        f.set_active(&panel, true);
        // Своя панель мостика — размер W×H, точка из данных: рубка ExpPilotBridge
        // (`FirstLayerBridge`, `InterfaceSize` W×H) лежит на 0,0…W×H и не режется краем исходных 1024×768.
        if let Some(id) = f.find(&panel)
            && f.nodes[id].size != f.size
        {
            f.nodes[id].size = f.size;
            f.relayout();
        }
    }
    // Внутри панели — «покой»; «речь» включает портрет по кругу. При экране от 1280×960 — HD-портрет
    // `PanelHD_Anim0/1`, а с настройкой `UseTablesForGov` — обычный портрет у стола
    // ([`tables`]).
    let hd = super::gov::hd_portrait(f.size);
    if let Some(pid) = f.find(&panel) {
        for (name, on) in [
            ("Panel_Anim0", !hd),
            ("Panel_Anim1", false),
            ("PanelHD_Anim0", hd),
            ("PanelHD_Anim1", false),
            ("Table", false),
            ("Table2", false),
        ] {
            if let Some(id) = f.find_under(pid, name) {
                f.nodes[id].active = on;
            }
        }
        if !hd && crate::forms::hd::gov_hd(f.size) {
            tables(f, pid, v.table2);
        }
    }
    // Со станции уходят ответом «Пока», с мостика также крестиком.
    let bridge = v.kind == "Bridge";
    if let Some(id) = f.find("ButFormClose") {
        // В ML у крестика Kind=Disable, одной видимости недостаточно.
        f.nodes[id].active = bridge;
        f.nodes[id].btn.disable = !bridge;
    }
    f.set_active("PanelRuins", !bridge);
    // Текст: отступ 4 пробела, жёлтое — синим; `<br>` — новый абзац.
    f.set_text("TalkText", &dialog_text(&v.text));
    set_dialog_font(f);
    answers(f, &v.answers, font);
}

pub(super) fn dialog_text(raw: &str) -> String {
    let text = raw
        .replace("\r\n", "\n")
        .replace("<br>", "\n")
        .replace("<ll>", "\n \n");
    let text = text.trim();
    if text.is_empty() {
        String::new()
    } else {
        super::info::recolor(&format!("    {}", text.replace('\n', "\n    ")))
    }
}

/// Шрифт текста разговора `TalkText` — по настройке `FontDialog`.
pub fn set_dialog_font(f: &mut Form) {
    if let Some(id) = f.find("TalkText") {
        f.nodes[id]
            .p
            .insert("Font".into(), super::settings::dialog_font().into());
    }
}

/// «Выше базовой линии» шрифта `ВБ`: наибольшее `−Top + 1` по всем глифам файла (обе маски,
/// только маски с `Top ≤ 0`).
fn above_base(ft: &Font) -> i32 {
    ft.glyphs
        .values()
        .flat_map(|g| g.solid.iter().chain(g.soft.iter()))
        .filter(|pl| pl.t <= 0)
        .map(|pl| 1 - pl.t)
        .max()
        .unwrap_or(ft.up)
}

/// Место ответа в строке: высота строки, верх надписи и верх значка от
/// верха строки, высота надписи. Всё от базовой линии первой строки: рамки глифов строк (строка `k` — на `k · ш`),
/// значок 14 по середине глифов первой строки `M = (верх₀ + низ₀) / 2` с отбрасыванием к нулю; строка = чернила + 10;
/// базовая линия первой строки — `ВБ − 2 + d`, `d = (h div 2) − ((чернила + 2) div 2) + п`, `п` — на сколько значок
/// выше глифов первой строки; значок — с `базовая + M − 7`, где `M` при рисовании делится вниз. Надпись ставит
/// базовую линию на `верх + В↑`.
pub fn row_geometry(ft: &Font, text: &str, label_w: i32) -> (i32, i32, i32, i32) {
    let sh = ft.line_height();
    let mut first: Option<(i32, i32)> = None;
    let (mut top, mut bot) = (i32::MAX, i32::MIN);
    let mut link_pad = 0;
    for (k, s) in aft::wrap(ft, text, label_w - 4).iter().enumerate() {
        let ln = aft::layout(ft, s);
        if ln.glyphs.is_empty() || ln.rect.3 <= ln.rect.1 {
            continue;
        }
        let (t, b) = (k as i32 * sh + ln.rect.1, k as i32 * sh + ln.rect.3);
        if k == 0 {
            first = Some((t, b));
            // Рамка layout уже включает кнопку цели. Для сдвига первой строки
            // нужна высота самих букв без кнопки.
            if let Some(h) = ln.objects.iter().filter(|o| o.id != 0).map(|o| o.h).max() {
                let (a, z) = ln
                    .glyphs
                    .iter()
                    .filter_map(|p| ft.glyph(p.c))
                    .flat_map(|g| g.solid.iter().chain(g.soft.iter()))
                    .fold((0i32, 0i32), |(a, z), pl| (a.min(pl.t), z.max(pl.t + pl.h)));
                link_pad = (h - 1 - (z - a)) / 2;
            }
        }
        top = top.min(t);
        bot = bot.max(b);
    }
    let (t0, b0) = first.unwrap_or((-7, 0));
    let m = (t0 + b0) / 2;
    top = top.min(m - 7);
    bot = bot.max(m + 7);
    let ink = bot - top;
    let h = ink + 10;
    let d = h / 2 - (ink + 2) / 2 + (t0 - (m - 7)).max(0).max(link_pad);
    let base = above_base(ft) - 2 + d;
    let label_y = base - ft.up;
    let m_draw = (t0 + b0).div_euclid(2);
    (h, label_y, base + m_draw - 7, (h - label_y).max(1))
}

/// Подпись ответа: у доступного жёлтое — синим; у ответа без действия все цветовые метки сняты.
pub fn answer_text(text: &str, blocked: bool) -> String {
    let prepared = super::info::recolor(text)
        .replace("<br>", "\n")
        .replace("<ll>", "\n \n");
    let text = prepared.trim_start_matches(['-', ' ']);
    if !blocked {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let low = tail.to_lowercase();
        match tail.find('>') {
            Some(j) if low.starts_with("<color=") || low.starts_with("</color>") => {
                rest = &tail[j + 1..]
            }
            _ => {
                out.push('<');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Ответы строками в `TalkPA`: надпись с `x = 10` шириной `w − 20`, в начале — встроенный объект
/// 20×14 со значком `2Answer`, перенос по словам (вторая строка — под значком), высота строки — по закрашенным
/// пикселям,
/// подсветка `2Line` на всю строку. Общие для станции и разговора в космосе (`ML.Talk`, [`super::talk`]). Без шрифта —
/// по строке 24 на ответ.
pub fn answers(f: &mut Form, list: &[(u32, String, bool)], font: Option<&Font>) {
    let Some(pa) = f.find("TalkPA") else {
        return;
    };
    f.clear_added_of(pa);
    let w = f.nodes[pa].size.0;
    let lw = w - 20;
    let mut y = 0;
    for (i, (id, text, blocked)) in list.iter().enumerate() {
        let text = format!("{ICON_OBJ}{}", answer_text(text, *blocked));
        let (h, ly, iy, lh) = match font {
            Some(ft) => row_geometry(ft, &text, lw),
            None => (ROW_H, 3, 5, 18),
        };
        let line = f.add_child(pa, Kind::Image, Rect::new(0, y, w, h), 2.0);
        let n = &mut f.nodes[line];
        n.name = format!("TalkLine{i}");
        n.active = false;
        n.p.insert("Image".into(), "GI,Bm.FormGov2.2Line".into());
        // Копиями от левого верхнего угла, лишнее обрезано — не растянута.
        n.p.insert("KindX".into(), "LeftFill".into());
        n.p.insert("KindY".into(), "TopFill".into());
        let icon = f.add_child(pa, Kind::Image, Rect::new(12, y + iy, 14, 14), 1.0);
        f.nodes[icon]
            .p
            .insert("Image".into(), "GI,Bm.FormGov2.2Answer".into());
        let label = f.add_child(pa, Kind::Label, Rect::new(10, y + ly, lw, lh), 1.0);
        let n = &mut f.nodes[label];
        n.name = format!("TalkAns{i}");
        n.text = vec![text];
        let color = if *blocked { "127,127,127" } else { "0,0,0" };
        for (k, v) in [
            ("Font", super::settings::dialog_font()),
            ("TextColor", color),
            ("WordWrap", "True"),
            ("AlignX", "Left"),
            ("AlignY", "Top"),
        ] {
            n.p.insert(k.into(), v.into());
        }
        n.p.insert("TalkId".into(), id.to_string());
        n.p.insert("TalkBlocked".into(), blocked.to_string());
        // Ссылки-значки за именами в строке ответа.
        if let Some(ft) = font {
            super::talk::link_buttons(f, label, ft);
        }
        y += h;
    }
    let sig: String = list
        .iter()
        .map(|(_, t, _)| t.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if !answers_scroll(f, pa, sig, y) {
        forget_mouse(f);
    }
    f.relayout();
    hover(f);
}

pub fn forget_mouse(f: &mut Form) {
    f.mouse = (-1, -1);
}

/// Ответ выбран: следующий список встанет в начало, а после ответа `snap` (`keep`) — на том же месте, один раз.
pub fn answer_chosen(f: &mut Form, keep: bool) {
    let Some(pa) = f.find("TalkPA") else {
        return;
    };
    let p = &mut f.nodes[pa].p;
    if keep {
        p.insert("MvAnsKeep".into(), "True".into());
    } else {
        p.remove("MvAnsKeep");
        p.remove("MvAnsSig");
    }
}

/// Реплика сервера показана: признак ответа `snap` ([`answer_chosen`]) своё отработал — и когда новый список совпал с
/// прежним.
pub fn snap_done(f: &mut Form) {
    if let Some(pa) = f.find("TalkPA") {
        f.nodes[pa].p.remove("MvAnsKeep");
    }
}

/// Прокрутка ответов, общая для станции и правительства: место строк без сдвига — в `MvY`; `sig` — подписи
/// списка: новый список — в начало (после `snap` — где был прежний, [`answer_chosen`]), тот же — где был; `content` —
/// высота всех строк.
pub fn answers_scroll(f: &mut Form, pa: usize, sig: String, content: i32) -> bool {
    for n in f
        .nodes
        .iter_mut()
        .filter(|n| n.added && n.parent == Some(pa))
    {
        n.p.insert("MvY".into(), n.pos.1.to_string());
    }
    let same = f.nodes[pa].p.get("MvAnsSig") == Some(&sig);
    let keep = !same && f.nodes[pa].p.remove("MvAnsKeep").is_some();
    let top = if same || keep {
        ans_num(f, pa, "MvAnsTop")
    } else {
        0
    };
    f.nodes[pa].p.insert("MvAnsSig".into(), sig);
    f.nodes[pa]
        .p
        .insert("MvAnsContent".into(), content.to_string());
    set_answers_top(f, pa, top);
    same
}

/// Размер картинки по ключу (`Res::frame`).
type Frame<'a> = &'a dyn Fn(&str) -> Option<(i32, i32, u32, u32)>;
/// Шаг кнопок и колеса у полосы ответов — строка шрифта текста разговора.
const ANS_STEP: i32 = 13;
/// Высота полосы ответов.
const ANS_BAR_H: i32 = 108;

fn ans_num(f: &Form, id: usize, k: &str) -> i32 {
    f.nodes[id]
        .p
        .get(k)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// Сдвиг строк ответов на `top` (в пределах «содержимое − окно»).
pub(super) fn set_answers_top(f: &mut Form, pa: usize, top: i32) {
    let view = f.nodes[pa].size.1;
    let content = ans_num(f, pa, "MvAnsContent").max(view);
    let top = top.clamp(0, content - view);
    f.nodes[pa].p.insert("MvAnsTop".into(), top.to_string());
    for n in f
        .nodes
        .iter_mut()
        .filter(|n| n.added && n.parent == Some(pa))
    {
        if let Some(y) = n.p.get("MvY").and_then(|v| v.parse::<i32>().ok()) {
            n.pos.1 = y - top;
        }
    }
}

/// Полоса прокрутки ответов: справа от `TalkPA` — x 380…397 от `PanelTalk`, от
/// верха окна ответов высотой 108, стиль `2V1` (кнопки 17×22, дорожки нет); видна, если ответы выше окна.
pub fn answers_bar(f: &mut Form, frame: Frame<'_>) {
    let (Some(pa), Some(panel)) = (f.find("TalkPA"), f.find("PanelTalk")) else {
        return;
    };
    let view = f.nodes[pa].size.1;
    let content = ans_num(f, pa, "MvAnsContent").max(view);
    let top = ans_num(f, pa, "MvAnsTop");
    let y0 = f.nodes[pa].abs.1 - f.nodes[panel].abs.1;
    // Список выше данных (120) — полоса длиннее на столько же.
    let grow = (view - 120).max(0);
    // У разговора в космосе своя полоса в координатах PanelTalk.
    let rect = if f.find("TalkShip").is_some() {
        f.nodes[pa]
            .param("RectBarY")
            .map(crate::forms::build::ints)
            .filter(|v| v.len() >= 4)
            .map_or((379, y0 - 4, 396, y0 + view - 3), |v| {
                (v[0], v[1], v[2], v[3])
            })
    } else {
        (380, y0, 397, y0 + ANS_BAR_H + grow)
    };
    super::textscroll::bar(f, panel, rect, (view, content, top), frame, "Ans");
}

/// Колесо над ответами: `lines` щелчков колеса — по 13 точек; `false` — мышь не над окном ответов (колесо
/// — тексту).
pub fn answers_wheel(f: &mut Form, lines: f32, frame: Frame<'_>) -> bool {
    let Some(pa) = f.find("TalkPA") else {
        return false;
    };
    let (x, y) = f.mouse;
    if !f.nodes[pa].clip.has(x, y) {
        return false;
    }
    move_answers(f, pa, -(lines * ANS_STEP as f32).round() as i32, frame);
    true
}

/// Стрелки и PgUp/PgDn в ML.Talk прокручивают ответы независимо от курсора.
pub fn answers_key(f: &mut Form, down: bool, page: bool, frame: Frame<'_>) {
    if let Some(pa) = f.find("TalkPA") {
        let dy = if page { f.nodes[pa].size.1 } else { ANS_STEP };
        move_answers(f, pa, if down { dy } else { -dy }, frame);
    }
}

fn move_answers(f: &mut Form, pa: usize, dy: i32, frame: Frame<'_>) {
    let top = ans_num(f, pa, "MvAnsTop");
    set_answers_top(f, pa, top + dy);
    f.relayout();
    answers_bar(f, frame);
    hover(f);
}

/// Нажатие над полосой ответов: часть под мышью нажата, кнопка — строка сразу, дорожка — окно; `true` —
/// полоса взяла мышь. Повтор и бегунок — [`answers_tick`].
pub fn answers_down(f: &mut Form, sb: &mut super::textscroll::Sb, frame: Frame<'_>) -> bool {
    let Some(pa) = f.find("TalkPA") else {
        return false;
    };
    let page = f.nodes[pa].size.1;
    let top = ans_num(f, pa, "MvAnsTop");
    let Some(dy) = sb.down(f, "Ans", top, (ANS_STEP, page)) else {
        return false;
    };
    if dy != 0 {
        set_answers_top(f, pa, top + dy);
        f.relayout();
        answers_bar(f, frame);
    }
    super::textscroll::look(f, "Ans", sb);
    true
}

/// Кадр полосы ответов: повтор нажатия (500, затем 50 мс), таскание бегунка, картинки частей; `true` — ответы сдвинулись.
pub fn answers_tick(
    f: &mut Form,
    sb: &mut super::textscroll::Sb,
    now: u64,
    frame: Frame<'_>,
) -> bool {
    let Some(pa) = f.find("TalkPA") else {
        return false;
    };
    let view = f.nodes[pa].size.1;
    let content = ans_num(f, pa, "MvAnsContent").max(view);
    let top = ans_num(f, pa, "MvAnsTop");
    let moved = sb.tick(f, "Ans", now, (view, content, top), (ANS_STEP, view));
    if let Some(t) = moved {
        set_answers_top(f, pa, t);
        f.relayout();
        answers_bar(f, frame);
    }
    super::textscroll::look(f, "Ans", sb);
    moved.is_some()
}

/// Щелчок по полосе ответов: кнопки — на строку, дорожка выше или ниже бегунка — на окно; `true` — щелчок полосе.
pub fn answers_click(f: &mut Form, frame: Frame<'_>) -> bool {
    let (x, y) = f.mouse;
    let Some(pa) = f.find("TalkPA") else {
        return false;
    };
    let hit = |f: &Form, name: &str| {
        f.find(name)
            .is_some_and(|id| f.nodes[id].active && f.nodes[id].rect.has(x, y))
    };
    let page = f.nodes[pa].size.1;
    let dy = if hit(f, "MvSbAnsUp") {
        -ANS_STEP
    } else if hit(f, "MvSbAnsDown") {
        ANS_STEP
    } else if hit(f, "MvSbAnsTrack") {
        let thumb = f
            .find("MvSbAnsTop")
            .map(|id| f.nodes[id].rect.y)
            .unwrap_or(0);
        if y < thumb { -page } else { page }
    } else {
        return false;
    };
    let top = ans_num(f, pa, "MvAnsTop") + dy;
    set_answers_top(f, pa, top);
    f.relayout();
    answers_bar(f, frame);
    hover(f);
    true
}

/// Номер строки ответа под мышью — по месту подсветки `<prefix><номер>` в `TalkPA` (высоты строк разные; выключенная
/// подсветка своего прямоугольника не пересчитывает — место берётся от `TalkPA`). Общая для станции и правительства:
/// щелчок — по всей строке.
pub fn row_at(f: &Form, prefix: &str) -> Option<String> {
    let (x, y) = f.mouse;
    let pa = f.find("TalkPA")?;
    let (clip, top) = (f.nodes[pa].clip, f.nodes[pa].abs.1);
    if !clip.has(x, y) {
        return None;
    }
    f.nodes
        .iter()
        .find(|n| {
            n.added
                && n.parent == Some(pa)
                && n.name.starts_with(prefix)
                && top + n.pos.1 <= y
                && y < top + n.pos.1 + n.size.1
        })
        .map(|n| n.name[prefix.len()..].to_string())
}

/// Подсветка строки ответа под мышью; у заблокированного — нет.
pub fn hover(f: &mut Form) {
    let Some(pa) = f.find("TalkPA") else {
        return;
    };
    let row = row_at(f, "TalkLine");
    let blocked = |i: &str| {
        f.nodes.iter().any(|n| {
            n.added
                && n.parent == Some(pa)
                && n.name == format!("TalkAns{i}")
                && n.p.get("TalkBlocked").map(String::as_str) == Some("true")
        })
    };
    let row = row.filter(|i| !blocked(i));
    let mut changed = false;
    for n in f.nodes.iter_mut() {
        if n.added && n.parent == Some(pa) && n.name.starts_with("TalkLine") {
            let on = row.as_deref() == Some(&n.name["TalkLine".len()..]);
            changed |= n.active != on;
            n.active = on;
        }
    }
    if changed {
        f.relayout();
    }
}

/// Номер ответа под мышью (щелчок по строке), кроме заблокированных.
pub fn answer_at(f: &Form) -> Option<u32> {
    // Ссылка-значок в строке перехватывает мышь: ответ под ней не выбирается.
    if f.hover
        .is_some_and(|b| f.nodes[b].name.starts_with(super::talk::LINK))
    {
        return None;
    }
    let i = row_at(f, "TalkLine")?;
    let pa = f.find("TalkPA")?;
    let name = format!("TalkAns{i}");
    f.nodes
        .iter()
        .find(|n| n.added && n.parent == Some(pa) && n.name == name)
        .filter(|n| n.p.get("TalkBlocked").map(String::as_str) != Some("true"))
        .and_then(|n| n.p.get("TalkId")?.parse().ok())
}
