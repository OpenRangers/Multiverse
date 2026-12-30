//! Экран конца игры `ML.GameEnd` — у нас экран гибели игрока. Фон-панорама едет влево, слева — картинка расы, справа снизу вверх
//! ползёт текст `FormGameEnd.Loss` с подстановками; «Загрузить» (`Load`, `F3`) — окно загрузки; музыка `Loss`.
//!
//! Конец игры: причина 4 — «обращение в Террон» (`LossConvertToTerron*`
//! по коалиции, победе пиратов, сериям боссов), 5 и выше — финалы сюжета (`WinPirate<n>`, картинки `PirateWin*`),
//! свой конец скрипта `CustomWin` / `CustomLose` (его текст, своя картинка `CustomEnd<имя>`). Победа — фон
//! `Bm.FormIntro2.2bg`, музыка `Win`, «Загрузить» нет (`F3` работает). «Далее» после конца игры:
//! причина ≤ 4 — «Рекорды», иначе — «Об авторах» с возвратом в «Рекорды».
//!
//! Гибель (протокол 85, `MeView.death`): текст по причине — `LossKilledByWeaponHit`, `…MissileHit`,
//! `…InterceptorHit`, `…AsteroidHit`, `LossKilledByExplosion`, `LossKilledBySunDamage`, с протокола 110 — `LossInPlanet`
//! (планета захвачена доминаторами, `<Planet>` — её имя) и `LossInShip` (погибла станция стыковки); `<Money>` — 20.000
//! при медполисе, иначе 10.000.
//!
//! Вариант ключа: `K`, `K1`, `K2`, … (до 10, без пропусков) — `Si[0, n − 1]((день + офсет) div 10)`, офсет —
//! `R(0, 99 999)` генератора интерфейса при открытии экрана.
//!
//! Захват планеты с особой фракцией: непустой `LossInPlanet<фракция планеты>`, затем
//! `<фракция звезды>` (`MeView.death_factions`, ключи только у модов).

use crate::forms::SplitNl;
use crate::forms::{Form, Kind, Rect, build, res::Res};
use mv_proto::GameEndInfo;

/// Подъём текста — 1 точка за 20 мс.
const RISE_MS: u64 = 20;
const TEXT_X: i32 = 3;

/// Что игрок выбрал.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    /// «Далее» (`Ok`, `Esc`, `Enter`) — воскрешение.
    Next,
    /// «Загрузить» (`Load`, `F3`).
    Load,
}

pub struct GameEnd {
    /// Причина больше 4: кнопка «Загрузить» выключена и закрыта; при `CustomWin` она обычная.
    pub no_load: bool,
    t0: Option<u64>,
    text_h: i32,
    panel_top: i32,
    panel_h: i32,
    /// Штраф партии и капсула: строки над текстом; `hold` — капсулу везут, «Далее» не воскрешает.
    status: Vec<String>,
    pub hold: bool,
}

/// Шрифт текста: `Font.2Big`, если `ΔW > 127` или `ΔH > 127`, иначе `Font.2Intro`.
pub fn font_key(dw: i32, dh: i32) -> &'static str {
    if dw > 127 || dh > 127 {
        "Font.2Big"
    } else {
        "Font.2Intro"
    }
}

/// Картинка поражения по расе: у людей нет.
pub fn race_image(race: &str) -> Option<&'static str> {
    Some(match race {
        "Maloc" => "Maloc",
        "Peleng" => "Peleng",
        "Fei" => "Fei",
        "Gaal" => "Gaal",
        _ => return None,
    })
}

/// Победа: причина больше 4 или `CustomWin`.
pub fn is_win(end: Option<&GameEndInfo>) -> bool {
    end.is_some_and(|e| e.reason > 4 || e.custom_win == Some(true))
}

/// Ключ «обращения в Террон»: коалиция разгромлена — `3`; иначе вид победы пиратов не 3 — `2`;
/// иначе завершена серия Келлера или Блазера — без номера; иначе — `1`.
pub fn terron_key(e: &GameEndInfo) -> &'static str {
    if e.coalition_defeated {
        "FormGameEnd.LossConvertToTerron3"
    } else if e.pirate_win != 3 {
        "FormGameEnd.LossConvertToTerron2"
    } else if e.boss_series_done {
        "FormGameEnd.LossConvertToTerron"
    } else {
        "FormGameEnd.LossConvertToTerron1"
    }
}

/// Картинка исхода — имя элемента формы: своя картинка скрипта — `CustomEnd<имя>`; финалы — `PirateWin<k>` (с
/// расой у 1, 3, 4, 5); победа сверх таблицы и `CustomWin` без картинки — `PirateWin` (клан); поражение — раса (у людей
/// нет).
pub fn outcome_pic(end: Option<&GameEndInfo>, race: &str) -> Option<String> {
    if let Some(e) = end.filter(|e| !e.custom_pic.is_empty()) {
        return Some(format!("CustomEnd{}", e.custom_pic));
    }
    let with_race = |k: u8| Some(format!("PirateWin{k}{race}"));
    match end.map(|e| (e.reason, e.custom_win)) {
        Some((5 | 9 | 11, _)) => with_race(1),
        Some((6 | 10, _)) => Some("PirateWin2".into()),
        Some((7 | 18, _)) => with_race(3),
        Some((8, _)) => with_race(4),
        Some((12..=14, _)) => with_race(5),
        Some((15, _)) => Some("PirateWin6".into()),
        Some((16, _)) => Some("PirateWin7".into()),
        Some((17, _)) => Some("PirateWin8".into()),
        Some((r, _)) if r > 18 => Some("PirateWin".into()),
        Some((_, Some(true))) => Some("PirateWin".into()),
        _ => race_image(race).map(str::to_string),
    }
}

/// Ключ текста гибели по причине: 1 луч, 2 ракета, 3 перехватчик, 4 астероид, 5 взрыв, 6 звезда, 7 планета
/// захвачена, 8 погибла станция; иначе `Loss`.
pub fn loss_key(cause: u8) -> &'static str {
    match cause {
        1 => "FormGameEnd.LossKilledByWeaponHit",
        2 => "FormGameEnd.LossKilledByMissileHit",
        3 => "FormGameEnd.LossKilledByInterceptorHit",
        4 => "FormGameEnd.LossKilledByAsteroidHit",
        5 => "FormGameEnd.LossKilledByExplosion",
        6 => "FormGameEnd.LossKilledBySunDamage",
        7 => "FormGameEnd.LossInPlanet",
        8 => "FormGameEnd.LossInShip",
        _ => "FormGameEnd.Loss",
    }
}

/// Текст экрана: причина больше 4 — `WinPirate<n>`; 4 — «обращение в Террон»; свой конец — его текст; иначе —
/// гибель по причине `cause` ([`loss_key`]; нет ключа — `Loss`). `<clr>` раскрывается только у `Loss*` и
/// `LossConvertToTerron*`.
#[allow(clippy::too_many_arguments)]
pub fn end_text(
    res: &Res,
    end: Option<&GameEndInfo>,
    cause: u8,
    factions: &[String],
    who: (&str, &str),
    date: &str,
    money: &str,
    pick: (u32, u32),
) -> String {
    let lang = |k: &str| variant(&|k| build::lang(&res.cfg, k), k, pick).unwrap_or_default();
    let (raw, clr) = match end {
        // Один текст, без вариантов, «как есть».
        Some(e) if e.reason > 4 => {
            let key = format!("FormGameEnd.WinPirate{}", e.reason);
            (build::lang_as_is(&res.cfg, &key), false)
        }
        Some(e) if e.reason == 4 => (lang(terron_key(e)), true),
        Some(e) if e.custom_win.is_some() => (e.custom_text.clone(), false),
        _ => {
            let own = (cause == 7)
                .then(|| {
                    factions.iter().filter(|f| !f.is_empty()).find_map(|f| {
                        variant(
                            &|k| build::lang(&res.cfg, k),
                            &format!("FormGameEnd.LossInPlanet{f}"),
                            pick,
                        )
                        .filter(|t| !t.is_empty())
                    })
                })
                .flatten();
            (
                own.or_else(|| variant(&|k| build::lang(&res.cfg, k), loss_key(cause), pick))
                    .unwrap_or_else(|| lang("FormGameEnd.Loss")),
                true,
            )
        }
    };
    subst(&raw, clr, who, date, money)
}

/// Вариант ключа: `K`, `K1`, `K2`, … — номер в имени — число уже найденных, попыток 10, после
/// пропуска дальше не ищется; выбор `Si[0, n − 1]((день + офсет) div 10)` (32 бита со знаком, результат как `u32`).
/// `pick` — (день, офсет). Нет ни одного — `None`.
pub fn variant(
    lang: &dyn Fn(&str) -> Option<String>,
    key: &str,
    (day, offset): (u32, u32),
) -> Option<String> {
    let mut all = Vec::new();
    for i in 0..10 {
        let k = if i == 0 {
            key.to_string()
        } else {
            format!("{key}{}", all.len())
        };
        match lang(&k) {
            Some(t) => all.push(t),
            None if i == 0 => return None,
            None => break,
        }
    }
    let x = ((day as i32).wrapping_add(offset as i32) / 10) as u32;
    let n = all.len() as u32;
    all.into_iter().nth((x % n) as usize)
}

/// Подстановки текста: `clr` — раскрыть `<clr>`; `<br>` — перевод строки; `<Player>`, `<Planet>`, `<Date>`,
/// `<Money>` — цветом (255, 240, 100), пустая планета — пусто; пустых строк нет.
fn subst(raw: &str, clr: bool, (player, planet): (&str, &str), date: &str, money: &str) -> String {
    let hi = |v: &str| format!("<color=255,240,100>{v}</color>");
    let raw = if clr {
        raw.replace("<clr>", "<color=255,240,100>")
            .replace("<clrEnd>", "</color>")
    } else {
        raw.to_string()
    };
    raw.replace("<br>", "\n")
        .replace("\r", "")
        .replace("<Player>", &hi(player))
        .replace(
            "<Planet>",
            &if planet.is_empty() {
                String::new()
            } else {
                hi(planet)
            },
        )
        .replace("<Date>", &hi(date))
        .replace("<Money>", &hi(money))
        .split_nl()
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Граница остановки текста: `(верх окна + высота) · 0,45 − высота текста · 0,5`; отрицательная — вдвое.
pub fn stop_y(panel_top: i32, panel_h: i32, text_h: i32) -> i32 {
    let s = (f64::from(panel_top + panel_h) * 0.45 - f64::from(text_h) * 0.5) as i32;
    if s < 0 { 2 * s } else { s }
}

/// Верх текста через `ms`: от низа окна вверх на 1 точку за 20 мс до границы остановки.
pub fn text_top(ms: u64, panel_top: i32, panel_h: i32, text_h: i32) -> i32 {
    (panel_h - (ms / RISE_MS) as i32).max(stop_y(panel_top, panel_h, text_h))
}

/// Собрать экран: `who` — имя игрока и планета гибели (`MeView.death_planet`), `race` — раса игрока (`Maloc`…),
/// `day_text` — дата дня; `end` — конец игры (нет — гибель); `death` — причина гибели и медполис (`MeView.death`);
/// `pick` — день и офсет варианта текста.
#[allow(clippy::too_many_arguments)]
pub fn open(
    res: &mut Res,
    size: (i32, i32),
    who: (&str, &str),
    race: &str,
    day_text: &str,
    end: Option<&GameEndInfo>,
    death: (u8, bool),
    factions: &[String],
    pick: (u32, u32),
) -> Option<(Form, GameEnd)> {
    let mut f = build::build(&res.cfg, "GameEnd")?;
    let r = &*res;
    f.layout(size.0, size.1, &|k| r.frame(k));
    let win = is_win(end);
    if win {
        f.set_image("ImageFon1", "Bm.FormIntro2.2bg");
        f.set_image("ImageFon2", "Bm.FormIntro2.2bg");
    }
    let no_load = end.is_some_and(|e| e.reason > 4);
    if no_load {
        cover_load(&mut f, res)?;
    }
    let pic = outcome_pic(end, race);
    let pic = pic.as_deref();
    let names: Vec<String> = f
        .nodes
        .iter()
        .filter(|n| outcome_image(&n.name))
        .map(|n| n.name.clone())
        .collect();
    for n in names {
        let on = Some(n.as_str()) == pic;
        f.set_active(&n, on);
    }
    let panel = f.find("PanelText")?;
    let (ptop, ph) = (f.nodes[panel].pos.1, f.nodes[panel].size.1);
    let (dw, dh) = (size.0 - 1024, size.1 - 768);
    let money = if death.1 { "20.000" } else { "10.000" };
    let body = end_text(res, end, death.0, factions, who, day_text, money, pick);
    let text_h = super::introduction::story_text(
        &mut f,
        res,
        panel,
        &body,
        font_key(dw, dh),
        "MvEndText",
        "255,243,210",
    );
    f.set_text("LabelHelp", "");
    f.relayout();
    Some((
        f,
        GameEnd {
            no_load,
            t0: None,
            text_h,
            panel_top: ptop,
            panel_h: ph,
            status: Vec::new(),
            hold: false,
        },
    ))
}

/// Строки экрана гибели по правилу партии. Знаков, которых нет в шрифте экрана (длинное тире, кавычки
/// «»), нет. `money`, `debt` — счёт игрока: штраф списывается при воскрешении, нехватка станет долгом.
pub fn status_lines(d: &mv_proto::DeathView, money: u32, debt: u64) -> Vec<String> {
    let mut out = Vec::new();
    match d.penalty {
        1 => out.push("Игра окончена: Далее - откат партии к последнему сохранению.".to_string()),
        3 => {
            out.push(format!(
                "Штраф за восстановление корабля: {} кр., снаряжение будет изношено.",
                d.fine
            ));
            let owed = d.fine - i64::from(money);
            if owed > 0 {
                let owed = owed.unsigned_abs() + debt;
                out.push(format!(
                    "Денег на счету не хватает. Долг: {owed} кр., заработанное сперва пойдёт на него."
                ));
            }
        }
        4 => {
            out.push("Корабль потерян: в центре рейнджеров - корабль новичка.".to_string());
            if !d.wreck_star.is_empty() {
                out.push(format!("Обломки остались в системе {}.", d.wreck_star));
            }
        }
        5 => out.push("Персонаж потерян: в центре рейнджеров - новый рейнджер.".to_string()),
        _ => {}
    }
    if !d.capsule_star.is_empty() {
        out.push(if d.can_respawn {
            // Партия на одного: подобрать капсулу некому, ждать нечего.
            "Капсулу подобрать некому: Далее - жизнь в центре рейнджеров.".to_string()
        } else if d.capsule_carrier.is_empty() {
            format!(
                "Спасательная капсула в системе {} ждёт товарища.",
                d.capsule_star
            )
        } else {
            format!(
                "Капсулу везёт {} (система {}).",
                d.capsule_carrier, d.capsule_star
            )
        });
        if !d.can_respawn {
            out.push(
                "Воскрешение - когда капсулу доставят на обитаемую планету или станцию."
                    .to_string(),
            );
        }
    }
    out
}

/// Картинки исхода: расы, `PirateWin*`, `CustomEnd*`.
fn outcome_image(name: &str) -> bool {
    matches!(name, "Maloc" | "Peleng" | "Fei" | "Gaal")
        || name.starts_with("PirateWin")
        || name.starts_with("CustomEnd")
}

/// Кнопка «Загрузить» выключена и закрыта чёрной рамкой.
fn cover_load(f: &mut Form, res: &mut Res) -> Option<()> {
    f.set_disabled("Load", true);
    let load = f.find("Load")?;
    let n = &f.nodes[load];
    let (x, y) = n.pos;
    let (w, h) = n.size;
    let rect = Rect::new(x - 5, y - 5, w + 10, h + 10);
    let parent = n.parent?;
    let frame = f.add_child(parent, Kind::Image, rect, 1.0);
    f.nodes[frame].name = "FrameLoad".into();
    const COVER: &str = "Mv.GameEnd.FrameLoad";
    if !res.has_made(COVER) {
        res.insert_rgba(
            COVER,
            mv_media::Rgba {
                w: 1,
                h: 1,
                px: vec![0, 0, 0, 255],
            },
        );
    }
    f.nodes[frame].p.insert("Image".into(), COVER.into());
    f.nodes[frame].p.insert("MvStretch".into(), "True".into());
    Some(())
}

impl GameEnd {
    /// Гость чужой партии её не загружает: кнопки нет, как при причине больше 4.
    pub fn forbid_load(&mut self, f: &mut Form, res: &mut Res) {
        if !std::mem::replace(&mut self.no_load, true) {
            let _ = cover_load(f, res);
        }
    }

    /// Строки штрафа и капсулы над текстом панели; `hold` — кнопка «Далее» скрыта, клавиши её не жмут.
    pub fn set_status(&mut self, f: &mut Form, lines: Vec<String>, hold: bool) {
        if lines == self.status && hold == self.hold {
            return;
        }
        self.hold = hold;
        f.set_active("Ok", !hold);
        let Some(panel) = f.find("PanelText") else {
            return;
        };
        let id = match f.find("MvDeathStatus") {
            Some(id) => id,
            None => {
                let w = f.nodes[panel].size.0 - 2 * TEXT_X;
                let id = f.add_child(panel, Kind::Label, Rect::new(TEXT_X, 4, w, 80), -1.0);
                let n = &mut f.nodes[id];
                n.name = "MvDeathStatus".into();
                for (k, v) in [
                    ("Font", "Font.2Normal"),
                    ("AlignX", "Left"),
                    ("AlignY", "Top"),
                    ("WordWrap", "True"),
                    ("TextColor", "255,210,90"),
                    ("TextBorder", "1"),
                    ("TextBorderColor", "40,40,40"),
                ] {
                    n.p.insert(k.into(), v.into());
                }
                id
            }
        };
        f.nodes[id].text = lines.clone();
        self.status = lines;
        f.relayout();
    }

    /// Кадр: фон едет влево (40 мс на точку, как у главного меню), текст поднимается; подсказка кнопки под курсором.
    pub fn tick(&mut self, f: &mut Form, res: &Res, now: u64) {
        let t0 = *self.t0.get_or_insert(now);
        let ms = now.saturating_sub(t0);
        let s = super::main_menu::scroll(ms);
        let y = f.size.1 - 1600;
        f.move_to("ImageFon1", -s, y);
        f.move_to("ImageFon2", 4200 - s, y);
        f.move_to(
            "MvEndText",
            0,
            text_top(ms, self.panel_top, self.panel_h, self.text_h),
        );
        let help = f
            .hover
            .and_then(|h| match f.nodes[h].name.as_str() {
                "Ok" => build::lang(&res.cfg, "FormGameEnd.Ok"),
                "Load" => build::lang(&res.cfg, "FormGameEnd.Load"),
                _ => None,
            })
            .unwrap_or_default();
        f.set_text("LabelHelp", &help);
        f.relayout();
    }

    /// Клавиши: `Esc`, `Enter` — «Далее»; `F3` — «Загрузить».
    pub fn key(&self, code: &str) -> Option<Out> {
        match code {
            "Escape" | "Enter" if self.hold => None,
            "Escape" | "Enter" => Some(Out::Next),
            "F3" => Some(Out::Load),
            _ => None,
        }
    }

    /// Щелчки: `Ok` — «Далее», `Load` — «Загрузить» (при причине больше 4 её нет).
    pub fn click(&self, clicks: &[String]) -> Option<Out> {
        clicks.iter().find_map(|c| match c.as_str() {
            "Ok" if !self.hold => Some(Out::Next),
            "Load" if !self.no_load => Some(Out::Load),
            _ => None,
        })
    }
}
