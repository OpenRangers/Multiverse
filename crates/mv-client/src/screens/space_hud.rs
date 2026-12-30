use crate::forms::{Form, Kind, NodeId, Rect, build, res::Res};

/// Состояние кнопки орудия на панели `PS_Up` — по порядку проверки.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeaponState {
    /// Места нет в корпусе.
    #[default]
    NoPlace,
    /// Место пусто.
    Empty,
    /// Орудие негодно (сломано, не тянет технология).
    Bad,
    Selected,
    /// У орудия назначена цель.
    Target,
    Ready,
}

/// Орудия по местам: годные — надето, не сломано и по технологии игрока; выбираемые — годные, кроме
/// ракетного без зарядов (заряды — протокол 101).
pub fn weapon_masks(gear: &[mv_proto::ItemInfo]) -> (u8, u8) {
    let (mut usable, mut empty) = (0u8, 0u8);
    for i in gear.iter().filter(|i| i.installed && !i.broken && !i.unfit) {
        let (Some(w), Some(k)) = (&i.weapon, i.place.filter(|&k| k < 5)) else {
            continue;
        };
        usable |= 1 << k;
        if w.ammo.is_some_and(|(left, _)| left == 0) {
            empty |= 1 << k;
        }
    }
    (usable, usable & !empty)
}

/// Сканер надет и годен: цел и по технологии игрока.
pub fn scanner_ok(me: &mv_proto::MeView) -> bool {
    (me.gear.iter()).any(|i| i.kind == 46 && i.installed && !i.broken && !i.unfit)
}

/// Кнопка «Сканер» доступна: годны радар и сканер, а при режиме партии
/// «сверхсканер» — всегда. Дальность негодного радара — 0.
pub fn scan_ready(me: &mv_proto::MeView) -> bool {
    scanner_ok(me) && me.radar_range() > 0.0 || me.mods.iter().any(|k| k == "Cheat.Mod_Ultrascan")
}

/// Кнопка орудия: состояние и значок (ключ без окончания, `shop::icon_key`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeaponSlot {
    pub state: WeaponState,
    pub icon: Option<String>,
    /// Название орудия — подсказка кнопки «имя орудия (k)».
    pub name: Option<String>,
}

/// Кривая выезда с «перелётом».
const CURVE: [f32; 16] = [
    0.0, 0.033, 0.112, 0.269, 0.456, 0.675, 0.882, 1.023, 1.09, 1.127, 1.129, 1.111, 1.064, 1.036,
    1.011, 1.0,
];

pub const SLIDE_STEP: f32 = 0.07;
pub const SLIDE_MS: u64 = 30;

/// Пересадить узел `s` формы `src` (с детьми) в `dst` под `parent` в точку `pos`.
fn graft(src: &Form, s: NodeId, dst: &mut Form, parent: NodeId, pos: (i32, i32)) -> NodeId {
    let n = &src.nodes[s];
    let r = Rect::new(pos.0, pos.1, n.size.0, n.size.1);
    let id = dst.add_child(parent, n.kind.clone(), r, n.depth);
    let d = &mut dst.nodes[id];
    d.name = n.name.clone();
    d.p = n.p.clone();
    d.sme = n.sme;
    d.active = n.active;
    d.btn = n.btn;
    d.text = n.text.clone();
    // Код интерфейса — с формой и номером элемента его описания (`ML.StarMap`, протокол 139).
    d.code = n.code.clone();
    for c in src.nodes[s].children.clone() {
        let cp = src.nodes[c].pos;
        graft(src, c, dst, id, cp);
    }
    id
}

/// Панель действий `PanelSpace` из `ML.StarMap` — в панель `panel` формы `f`.
fn space_panel(res: &Res, f: &mut Form, panel: NodeId, mut sm: Form) {
    sm.layout(1024, 768, &|k| res.frame(k));
    let Some(ps) = sm.find("PanelSpace") else {
        return;
    };
    let r = sm.nodes[ps].rect;
    let (dw, dh) = (f.size.0 - 1024, f.size.1 - 768);
    let base = f.nodes[panel].abs;
    if let Some(id) = sm.find("FPS") {
        let sme = sm.nodes[id].sme;
        let x = f.size.0 / 2 - 80;
        let child = graft(&sm, id, f, panel, (x - base.0 + sme.0, 10 - base.1 + sme.1));
        f.nodes[child].active = false;
    }
    if let Some(id) = sm.find("Mods") {
        let sme = sm.nodes[id].sme;
        let x = f.size.0 / 2 - 260;
        let child = graft(&sm, id, f, panel, (x - base.0 + sme.0, sme.1 - base.1));
        f.nodes[child].active = false;
    }
    graft(
        &sm,
        ps,
        f,
        panel,
        (
            r.x + dw - base.0 + sm.nodes[ps].sme.0,
            r.y + dh - base.1 + sm.nodes[ps].sme.1,
        ),
    );
    // Панели модов — братья PanelSpace в системе координат от центра. В том числе скрытые: их затем открывает InterfaceState.
    sm.layout(f.size.0, f.size.1, &|k| res.frame(k));
    if let Some(root) = sm.nodes[ps].parent {
        graft_extra_panels(&sm, root, f, panel);
    }
}

pub fn mods_text(parts: &[String], lang: &dyn Fn(&str) -> Option<String>) -> String {
    let text = |p: &String| {
        if p.starts_with("Cheat.") {
            lang(p).unwrap_or_default()
        } else {
            p.clone()
        }
    };
    let parts: Vec<String> = (parts.iter().map(text)).filter(|t| !t.is_empty()).collect();
    parts.join(" + ")
}

/// Счётчик проходов цикла на экранах системы, плёнки и аркады.
#[derive(Default)]
pub(crate) struct Fps {
    since: Option<u64>,
    count: u32,
    value: u32,
}
impl Fps {
    pub(crate) fn tick(&mut self, now_ms: u64) {
        self.count += 1;
        if now_ms.saturating_sub(*self.since.get_or_insert(now_ms)) > 500 {
            self.value = self.count * 2;
            self.count = 0;
            self.since = Some(now_ms);
        }
    }
    pub(crate) fn show(&self, f: &mut Form, on: bool) {
        if f.find("FPS").is_some_and(|i| f.nodes[i].active != on) {
            f.set_active("FPS", on);
        }
        if on {
            f.set_text("FPS", &format!("FPS: {}", self.value));
        }
    }
    /// В аркаде надпись есть всегда, без настройки — пустая.
    pub(crate) fn write(&self, f: &mut Form, on: bool) {
        self.show(f, true);
        if !on {
            f.set_text("FPS", "");
        }
    }
}

fn graft_extra_panels(sm: &Form, root: NodeId, f: &mut Form, panel: NodeId) {
    let base = f.nodes[panel].abs;
    for &child in &sm.nodes[root].children {
        let n = &sm.nodes[child];
        if n.kind != Kind::Panel
            || matches!(
                n.name.as_str(),
                "" | "PanelMain" | "PanelSpace" | "PanelLoad"
            )
        {
            continue;
        }
        let pos = (
            n.pos.0 + f.size.0 / 2 - base.0,
            n.pos.1 + f.size.1 / 2 - base.1,
        );
        graft(sm, child, f, panel, pos);
    }
}

/// Кнопки орудий по состоянию: картинки `Bm.PanelMain2.2W<k+1>…`, недоступность, значок `<значок>s` над кнопкой
/// (у выбранного — на 2 точки ниже).
pub fn weapons(f: &mut Form, slots: &[WeaponSlot]) {
    for k in 0..5usize {
        let s = slots.get(k).cloned().unwrap_or_default();
        let key = |st: &str| format!("GI,Bm.PanelMain2.2W{}{st}", k + 1);
        if let Some(id) = f.find(&format!("PS_W{k}")) {
            let (dis, normal, hover, down) = match s.state {
                WeaponState::NoPlace => (Some("Disabled"), "Normal", "Active", "Down"),
                WeaponState::Empty => (Some("Empty"), "Normal", "Active", "Down"),
                WeaponState::Bad => (Some("Red"), "Normal", "Active", "Down"),
                WeaponState::Selected => (None, "Down", "Down", "Normal"),
                WeaponState::Target => (None, "Select", "Select", "Down"),
                WeaponState::Ready => (None, "Normal", "Active", "Down"),
            };
            let n = &mut f.nodes[id];
            if let Some(d) = dis {
                n.p.insert("ImageDisable".into(), key(d));
            }
            n.p.insert("ImageNormal".into(), key(normal));
            n.p.insert("ImageNormalA".into(), key(hover));
            n.p.insert("ImageDown".into(), key(down));
            n.btn.disable = dis.is_some();
        }
        if let Some(id) = f.find(&format!("PS_W{k}I")) {
            let n = &mut f.nodes[id];
            let shown = !matches!(s.state, WeaponState::NoPlace | WeaponState::Empty);
            match s.icon.filter(|_| shown) {
                Some(icon) => {
                    n.p.insert("Image".into(), format!("GI,{icon}s"));
                }
                None => {
                    n.p.remove("Image");
                }
            }
            n.pos.1 = if s.state == WeaponState::Selected {
                2
            } else {
                0
            };
        }
    }
    f.relayout();
}

/// Выезд панели оружия на долю `p`: `покой + высота − Round(высота · кривая[Round(15p)])`, при `p = 0` скрыта;
/// видна кнопка `PS_Hide`, если панель открывается, иначе `PS_Show`.
pub fn weapon_slide(f: &mut Form, p: f32, open: bool) {
    if let Some(id) = f.find("PS_Up") {
        let n = &mut f.nodes[id];
        let rest: i32 =
            n.p.get("MvRestY")
                .and_then(|v| v.parse().ok())
                .unwrap_or(n.pos.1);
        n.p.insert("MvRestY".into(), rest.to_string());
        let h = n.size.1;
        let c = CURVE[(15.0 * p).round_ties_even().clamp(0.0, 15.0) as usize];
        n.pos.1 = rest + h - (h as f32 * c).round_ties_even() as i32;
        n.active = p > 0.0;
    }
    if f.find("PS_Show").is_some() {
        f.set_active("PS_Show", !open);
        f.set_active("PS_Hide", open);
    }
    f.relayout();
}

/// Выезд панели действий `PanelSpace` на долю `p`: та же кривая, что у
/// панели оружия; `PS_Up` внутри неё едет вместе с ней; при `p = 0` скрыта.
pub fn panel_slide(f: &mut Form, p: f32) {
    let Some(id) = f.find("PanelSpace") else {
        return;
    };
    let n = &mut f.nodes[id];
    let rest: i32 =
        n.p.get("MvRestY")
            .and_then(|v| v.parse().ok())
            .unwrap_or(n.pos.1);
    n.p.insert("MvRestY".into(), rest.to_string());
    let h = n.size.1;
    let c = CURVE[(15.0 * p).round_ties_even().clamp(0.0, 15.0) as usize];
    n.pos.1 = rest + h - (h as f32 * c).round_ties_even() as i32;
    n.active = p > 0.0;
    f.relayout();
}

/// Шаг выезда к цели `open` за прошедшее время: доля ±0,07 за каждые 30 мс; `t` — время последнего шага.
pub fn slide_step(p: f32, open: bool, t: &mut u64, now: u64) -> f32 {
    let target = if open { 1.0 } else { 0.0 };
    if p == target || *t == 0 {
        *t = now;
        return p;
    }
    let steps = now.saturating_sub(*t) / SLIDE_MS;
    *t += steps * SLIDE_MS;
    let mut p = p;
    for _ in 0..steps.min(40) {
        p = if open {
            (p + SLIDE_STEP).min(1.0)
        } else {
            (p - SLIDE_STEP).max(0.0)
        };
    }
    p
}

/// Название месяца — `Month.01…12` (`Lang.dat`).
fn month(res: &Res, m: u32) -> String {
    build::lang(&res.cfg, &format!("Month.{m:02}")).unwrap_or_default()
}

/// Дата дня партии: день 301 — 1 января 3300, дальше — григорианский календарь.
pub fn date(res: &Res, day: u32) -> String {
    let mut d = i64::from(day) - 301;
    let mut y = 3300i64;
    if day == 0 {
        return String::new();
    }
    // Ходы до 301 — назад от 3300 года.
    while d < 0 {
        y -= 1;
        let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
        d += if leap { 366 } else { 365 };
    }
    loop {
        let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
        let len = if leap { 366 } else { 365 };
        if d < len {
            let days = [
                31,
                if leap { 29 } else { 28 },
                31,
                30,
                31,
                30,
                31,
                31,
                30,
                31,
                30,
                31,
            ];
            let mut m = 0;
            while m < 11 && d >= days[m] {
                d -= days[m];
                m += 1;
            }
            return format!("{} {} {y}", d + 1, month(res, m as u32 + 1));
        }
        d -= len;
        y += 1;
    }
}

/// Собрать панель экрана системы под размер окна.
pub fn build_hud(res: &Res, size: (i32, i32)) -> Option<Form> {
    let sm = build::build(&res.cfg, "StarMap")?;
    hud_from(res, size, sm)
}

fn hud_from(res: &Res, size: (i32, i32), sm: Form) -> Option<Form> {
    // Рамка и кнопки у Planet похожи, но моды добавляют в PanelMain каждой формы
    // разные элементы и код. Номера для UiCode должны остаться из StarMap.
    let mut f = Form::blank("StarMap", size);
    let root = f.add_child(0, Kind::Panel, Rect::new(0, 0, size.0, size.1), 0.0);
    let main = graft(&sm, sm.find("PanelMain")?, &mut f, root, (0, 0));
    f.layout(size.0, size.1, &|k| res.frame(k));
    space_panel(res, &mut f, root, sm);
    if let Some(ps) = f.find("PanelSpace") {
        f.nodes[ps].depth = f.nodes[main].depth;
    }
    f.relayout();
    weapon_slide(&mut f, 0.0, false);
    Some(f)
}

/// Крупная подсказка `LargeHelp`: яркость через `ms` от показа — `(1 − cos 4πt) / 2`, `t = ms /
/// 2000` (дважды вспыхивает и гаснет за 2 с); после 2 с подсказки нет.
pub fn large_level(ms: u64) -> Option<f32> {
    (ms < 2000).then(|| (1.0 - (4.0 * std::f32::consts::PI * ms as f32 / 2000.0).cos()) / 2.0)
}

/// Надпись крупной подсказки на панели вида системы: центр по горизонтали `W/2 − 15` (625 при 1280×720), верх 60,
/// высота 40, `Font.2Normal` одной строкой; цвет — яркость × (224, 225, 183), ступенями по 1/16 (картинки надписей
/// кэшируются по виду). `None` — спрятать.
pub fn put_large(f: &mut Form, text: Option<(&str, f32)>) {
    let id = match f.find("MvLargeHelp") {
        Some(id) => id,
        None => {
            let w = 640;
            let x = f.size.0 / 2 - 15 - w / 2;
            let id = f.add_child(0, Kind::Label, Rect::new(x, 60, w, 40), -1000.0);
            let n = &mut f.nodes[id];
            n.name = "MvLargeHelp".into();
            for (k, v) in [
                ("Font", "Font.2Normal"),
                ("AlignX", "Center"),
                ("AlignY", "Center"),
                ("WordWrap", "False"),
            ] {
                n.p.insert(k.into(), v.into());
            }
            f.relayout();
            id
        }
    };
    let Some((t, level)) = text else {
        if f.nodes[id].active {
            f.nodes[id].active = false;
            f.relayout();
        }
        return;
    };
    let q = (level.clamp(0.0, 1.0) * 16.0).round() / 16.0;
    let c = |v: f32| (v * q).round() as u8;
    let n = &mut f.nodes[id];
    n.text = vec![t.to_string()];
    n.p.insert(
        "TextColor".into(),
        format!("{},{},{}", c(224.0), c(225.0), c(183.0)),
    );
    if !n.active {
        n.active = true;
        f.relayout();
    }
}
