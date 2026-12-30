//! Вступление новой игры `ML.Introduction`: фон прокручивается, как у главного меню; текст
//! `FormIntroduction.Text` поднимается снизу окна до середины; восемь этапов генерации зажигаются по одному не чаще
//! раза в 20 тактов по 20 мс; когда партия готова и все этапы показаны, «Продолжить» (`Ok`, `Space`, `Enter`, `→`)
//! мигает и ведёт
//! на место игрока (экран партии уже стоит под вступлением).
//!
//! Текст: шрифт `Font.2Big` при `ΔW > 127` и `ΔH > 127`, `Font.Verdana13` при одном `ΔW > 127`
//! (1280×720), иначе `Font.2Intro`; цвет FDFFD7, обводка 1 точка 373737; части `Text:0…` через перевод строки, `<br>` —
//! перевод строки, пустых строк нет (абзац — по отступу); `<clr>` / `<clrEnd>` не раскрываются; перенос — по ширине
//! буфера `552 + ΔW` − 6.
//!
//! Ход этапов и мигание: такт 20 мс, фаза +0,05 за такт; на 20-м такте фаза в ноль и
//! зажигается следующий этап; надпись следующего этапа — треугольник цвета A → B → A за цикл (400 мс).
//!
//! Этапы генерации — от своего сервера новой игры (`Host::stage`, протокол 140): на конце цикла зажигается следующий
//! этап, если генератор ушёл дальше показанного; «Продолжить» — когда партия пришла и все восемь зажжены. Без сведений
//! о генерации (сервер не свой) — этапы 1…7 по времени, восьмой — когда партия пришла.

use crate::forms::SplitNl;
use crate::forms::{Form, Kind, Rect, build, res::Res};

/// Мигание текущего этапа.
const BLINK_A: &str = "27,68,98";
const BLINK_B: &str = "93,152,166";
/// Подъём текста — 1 точка за 20 мс; этапы и мигание надписи этапа — цикл 20 тактов по 20 мс; мигание «Продолжить» —
/// 200 мс.
const RISE_MS: u64 = 20;
const TICK_MS: u64 = 20;
const CYCLE_TICKS: u64 = 20;
const OK_BLINK_MS: u64 = 200;

/// Таймер Introduction. Срок идёт от срабатывания.
/// Задержавшийся кадр не прокручивает сразу несколько строк и этапов.
#[derive(Default)]
struct IntroTimer {
    last: Option<u64>,
    ticks: u64,
}

impl IntroTimer {
    fn advance(&mut self, now: u64) -> u64 {
        let last = self.last.get_or_insert(now);
        if now.saturating_sub(*last) >= TICK_MS {
            *last = now;
            self.ticks += 1;
        }
        self.ticks
    }
}

pub struct Introduction {
    t0: Option<u64>,
    timer: IntroTimer,
    /// Высота текста и окна, точек.
    text_h: i32,
    panel_h: i32,
    panel_top: i32,
    /// Этапов зажжено (0…8) и циклов пройдено.
    lit: u8,
    cycles: u64,
    /// «Продолжить» доступна.
    pub done: bool,
}

impl Introduction {
    /// Этапов зажжено (0…8).
    pub fn lit(&self) -> u8 {
        self.lit
    }
}

/// Текст вступления: части `Text:0…` через перевод строки, `<br>` — перевод строки, метки `<clr>` / `<clrEnd>`
/// пропускаются, пустых строк нет; `<Player>` — имя цветом (255, 240, 100).
pub fn text(res: &Res, player: &str) -> String {
    let parts: Vec<String> = (0..)
        .map_while(|i| build::lang(&res.cfg, &format!("FormIntroduction.Text:{i}")))
        .collect();
    let s = if parts.is_empty() {
        build::lang(&res.cfg, "FormIntroduction.Text").unwrap_or_default()
    } else {
        parts.join("\n")
    };
    s.replace("<clr>", "")
        .replace("<clrEnd>", "")
        .replace("<br>", "\n")
        .replace("\r", "")
        .replace("<Player>", &format!("<color=255,240,100>{player}</color>"))
        .split_nl()
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Шрифт текста по размеру экрана.
pub fn font_key(dw: i32, dh: i32) -> &'static str {
    match (dw > 127, dh > 127) {
        (true, true) => "Font.2Big",
        (true, false) => "Font.Verdana13",
        _ => "Font.2Intro",
    }
}

/// Прокручиваемый GBText у вступления и конца игры.
/// Рабочая ширина на две точки меньше ширины буфера. Под обводку
/// оставляем по точке, после текста ещё четыре точки.
pub(super) fn story_text(
    f: &mut Form,
    res: &mut Res,
    panel: usize,
    body: &str,
    fk: &str,
    name: &str,
    color: &str,
) -> i32 {
    let (tw, ph) = f.nodes[panel].size;
    let font = res.font(fk);
    let text_h = font.map_or(ph, |font| {
        crate::forms::label::rows(&font, body, tw) * font.line_height() + 6
    });
    let id = f.add_child(panel, Kind::Label, Rect::new(0, ph, tw, text_h), -1.0);
    let n = &mut f.nodes[id];
    n.name = name.into();
    n.text = body.split_nl().map(str::to_string).collect();
    for (k, v) in [
        ("Font", fk),
        ("AlignX", "Auto"),
        ("AlignY", "Top"),
        ("WordWrap", "True"),
        ("TextColor", color),
        ("MvStoryText", "True"),
        ("TextBorder", "1"),
        ("TextBorderColor", "55,55,55"),
    ] {
        n.p.insert(k.into(), v.into());
    }
    text_h
}

/// Собрать экран под размер `size`; `player` — имя игрока.
pub fn open(res: &mut Res, size: (i32, i32), player: &str) -> Option<(Form, Introduction)> {
    let mut f = build::build(&res.cfg, "Introduction")?;
    let r = &*res;
    f.layout(size.0, size.1, &|k| r.frame(k));
    f.set_disabled("Ok", true);
    for k in 1..=8 {
        f.set_active(&format!("ICW{k}"), false);
    }
    let panel = f.find("PanelText")?;
    let ph = f.nodes[panel].size.1;
    let panel_top = f.nodes[panel].pos.1;
    let (dw, dh) = (size.0 - 1024, size.1 - 768);
    let body = text(res, player);
    let text_h = story_text(
        &mut f,
        res,
        panel,
        &body,
        font_key(dw, dh),
        "MvIntroText",
        "253,255,215",
    );
    f.relayout();
    Some((
        f,
        Introduction {
            t0: None,
            timer: IntroTimer::default(),
            text_h,
            panel_h: ph,
            panel_top,
            lit: 0,
            cycles: 0,
            done: false,
        },
    ))
}

/// Верх текста через `ms` от показа: от низа окна вверх на 1 точку за 20 мс, до середины окна.
pub fn text_top(ms: u64, panel_top: i32, panel_h: i32, text_h: i32) -> i32 {
    let goal = (panel_top + panel_h) / 2 - text_h / 2 - 1;
    (panel_h - (ms / RISE_MS) as i32).max(goal)
}

/// Этап, до которого можно зажигать: партия пришла — все 8; иначе этап генератора (1…6, 8; этап 7
/// генератор не ставит), без сведений — 7 (по времени).
pub fn reach(ready: bool, stage: Option<u8>) -> u8 {
    if ready {
        8
    } else {
        stage.map_or(7, |s| s.min(8))
    }
}

/// Зажжено после циклов `from..to` при достижимом этапе `reach`: на конце каждого цикла +1, если генератор ушёл дальше
/// показанного.
pub fn light(lit: u8, from: u64, to: u64, reach: u8) -> u8 {
    let steps = to.saturating_sub(from).min(8) as u8;
    lit.max(lit.saturating_add(steps).min(reach))
}

/// Цвет надписи следующего этапа через `ms`: фаза `ф` — такты цикла по 0,05; `k = 2ф` до половины, дальше
/// `1 − 2(ф − 0,5)`; цвет `A + (B − A) · k`.
pub fn blink_color(ms: u64) -> String {
    let phase = ((ms / TICK_MS) % CYCLE_TICKS) as f32 * 0.05;
    let k = if phase < 0.5 {
        2.0 * phase
    } else {
        1.0 - 2.0 * (phase - 0.5)
    };
    let rgb =
        |s: &str| -> Vec<f32> { s.split(',').filter_map(|v| v.trim().parse().ok()).collect() };
    let (a, b) = (rgb(BLINK_A), rgb(BLINK_B));
    a.iter()
        .zip(&b)
        .map(|(a, b)| (a + (b - a) * k).round().to_string())
        .collect::<Vec<_>>()
        .join(",")
}

impl Introduction {
    /// Кадр: фон, текст, этапы, «Продолжить»; `ready` — партия пришла (генерация кончилась), `stage` — этап генератора
    /// своего сервера.
    pub fn tick(&mut self, f: &mut Form, now: u64, ready: bool, stage: Option<u8>) {
        let t0 = *self.t0.get_or_insert(now);
        let ms = now.saturating_sub(t0);
        let s = super::main_menu::scroll(ms);
        let y = f.size.1 - 1600;
        f.move_to("ImageFon1", -s, y);
        f.move_to("ImageFon2", 4200 - s, y);
        let ticks = self.timer.advance(now);
        f.move_to(
            "MvIntroText",
            0,
            text_top(ticks * TICK_MS, self.panel_top, self.panel_h, self.text_h),
        );
        let cycles = ticks / CYCLE_TICKS;
        self.lit = light(self.lit, self.cycles, cycles, reach(ready, stage));
        self.cycles = cycles;
        for k in 1..=8u8 {
            f.set_active(&format!("ICW{k}"), k <= self.lit);
            let c = if k == self.lit + 1 {
                blink_color(ticks * TICK_MS)
            } else {
                BLINK_A.to_string()
            };
            if let Some(id) = f.find(&format!("MCW{k}")) {
                f.nodes[id].p.insert("TextColor".into(), c);
            }
        }
        if self.lit == 8 && ready && !self.done {
            self.done = true;
            f.set_disabled("Ok", false);
        }
        // «Продолжить» мигает «под мышью» каждые 200 мс, пока мышь не наведена.
        if self.done
            && let Some(ok) = f.find("Ok")
            && f.hover != Some(ok)
        {
            f.nodes[ok].btn.hover = (ms / OK_BLINK_MS).is_multiple_of(2);
        }
        f.relayout();
    }

    /// Клавиша: `Space`, `Enter`, `→` — дальше (когда «Продолжить» доступна).
    pub fn key(&self, code: &str) -> bool {
        self.done && matches!(code, " " | "Space" | "Enter" | "ArrowRight")
    }

    /// Щелчки формы: `Ok` — дальше.
    pub fn click(&self, clicks: &[String]) -> bool {
        self.done && clicks.iter().any(|c| c == "Ok")
    }
}
