use crate::forms::{Form, Kind, NodeId, Rect, build, res::Res};
use crate::gfx::{Gfx, TexId};
use mv_media::Rgba;
use std::path::PathBuf;

const ROW_W: i32 = 507;
pub const ROW_H: i32 = 67;
const LIST_H: i32 = 428;
const SLOT_N: &str = "97,129,143";
const SLOT_D: &str = "65,121,145";
/// Цвета даты строки «новое сохранение» (`SaveManager.NewSaveNormal`, `NewSaveSelected`).
const NEW_N: &str = "0,41,65";
const NEW_D: &str = "87,149,175";

/// Сейв в списке.
#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    /// Имя файла без `.sav` (у автосейва — описание из заголовка).
    pub name: String,
    pub race: String,
    pub pilot: String,
    pub day: i64,
    pub money: i64,
    /// Время записи файла, секунды Unix.
    pub mtime: u64,
    pub auto: bool,
    /// Строка «новое сохранение» режима «сохранить».
    pub new: bool,
}

/// Строка «новое сохранение»: имя — место игрока, остальное — свой игрок.
#[derive(Clone, Debug, Default)]
pub struct NewRow {
    pub name: String,
    pub race: String,
    pub pilot: String,
    pub day: i64,
    pub money: i64,
}

/// Наибольшая длина имени сохранения.
const NAME_MAX: usize = 55;
const NOISE_MS: u128 = 250;

/// Папка сейвов.
pub fn save_dir() -> Option<PathBuf> {
    super::main_menu::profile_dir().map(|p| p.join("Save"))
}

/// Окно поверх игры — в центр экрана: дети `MainPanel` `+ (ΔW div 2, ΔH div 2)`, как разделы главного меню без своих
/// привязок (`main_menu.rs`). Было — место раскладки 1024×768 у левого верхнего угла.
pub fn center(f: &mut Form) {
    let (dx, dy) = ((f.size.0 - 1024) / 2, (f.size.1 - 768) / 2);
    if dx == 0 && dy == 0 {
        return;
    }
    for c in f.nodes[1..].iter_mut().filter(|n| n.parent == Some(1)) {
        c.pos = (c.pos.0 + dx, c.pos.1 + dy);
    }
    f.relayout();
}

/// Своё сохранение партии (по расширению).
fn is_mv(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case(mv_server::savegame::EXT))
}

/// Для списка хватает шапки. У файла, оборванного после шапки, проверяем и мир:
/// могла пострадать только необязательная история полётов. Целые миры в меню не разбираем.
fn save_header(path: &std::path::Path) -> anyhow::Result<mv_server::savegame::Header> {
    use std::io::{BufRead, Read, Seek, SeekFrom};
    let header = mv_server::savegame::peek(path)?;
    let mut file = std::io::BufReader::new(std::fs::File::open(path)?);
    let body = file.skip_until(b'\n')?;
    let end = file.seek(SeekFrom::End(-1))?;
    let mut last = [0];
    file.read_exact(&mut last)?;
    if end <= body as u64 || last[0] != b'}' {
        return mv_server::savegame::read(path).map(|(h, _)| h);
    }
    Ok(header)
}

/// Сейвы папки: заголовок читается — в списке; новые выше, автосейв — последним. Свои сохранения — по шапке.
pub fn scan(dir: &std::path::Path) -> Vec<Item> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mtime = |e: &std::fs::DirEntry| {
        e.metadata()
            .ok()?
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs())
    };
    let mut out: Vec<Item> = rd
        .filter_map(Result::ok)
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("sav"))
                || is_mv(&e.path())
        })
        .filter_map(|e| {
            let path = e.path();
            if is_mv(&path) {
                let h = save_header(&path)
                    .inspect_err(|e| eprintln!("сохранение {}: {e:#}", path.display()))
                    .ok()?;
                let stem = path.file_stem()?.to_string_lossy().into_owned();
                // У автосейва в списке — место из шапки, у старых файлов — имя файла.
                let auto = stem.eq_ignore_ascii_case("AutoSave");
                return Some(Item {
                    name: if auto && !h.place.is_empty() {
                        h.place
                    } else {
                        stem
                    },
                    race: h.race,
                    pilot: h.pilot,
                    day: i64::from(h.day),
                    money: h.money,
                    mtime: mtime(&e).unwrap_or(0),
                    auto,
                    new: false,
                    path,
                });
            }
            if save_header(&path.with_extension(mv_server::savegame::EXT)).is_ok() {
                return None;
            }
            let bytes = std::fs::read(&path).ok()?;
            let (h, _) = mv_data::sav::peek(&bytes).ok()?;
            let stem = path.file_stem()?.to_string_lossy().into_owned();
            let auto = stem.eq_ignore_ascii_case("AutoSave");
            let mtime = e
                .metadata()
                .ok()?
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            Some(Item {
                path,
                name: if auto { h.description.clone() } else { stem },
                race: h.race,
                pilot: h.player_name,
                day: h.day,
                money: h.money,
                mtime,
                auto,
                new: false,
            })
        })
        .collect();
    out.sort_by(|a, b| a.auto.cmp(&b.auto).then(b.mtime.cmp(&a.mtime)));
    // Автосейв — один, самый новый; прочие — в общий список.
    let mut seen = false;
    for it in out.iter_mut().filter(|i| i.auto) {
        it.auto = !std::mem::replace(&mut seen, true);
    }
    out.sort_by(|a, b| a.auto.cmp(&b.auto).then(b.mtime.cmp(&a.mtime)));
    out
}

/// Дата файла по строке `FormSaveManager.DateFormatStr` (`(hh:nn, dd.mm.yyyy)`), по UTC.
pub fn file_date(fmt: &str, secs: u64) -> String {
    let t = super::achievements::date_time(secs.min(u64::from(u32::MAX)) as u32);
    // «дд.мм.гггг ч:мм:сс»
    let (date, time) = t.split_once(' ').unwrap_or((&t, ""));
    let mut d = date.split('.');
    let (dd, mm, yyyy) = (
        d.next().unwrap_or(""),
        d.next().unwrap_or(""),
        d.next().unwrap_or(""),
    );
    let mut tm = time.split(':');
    let (h, n) = (tm.next().unwrap_or("0"), tm.next().unwrap_or("00"));
    fmt.replace("hh", &format!("{:0>2}", h))
        .replace("nn", n)
        .replace("dd", dd)
        .replace("mm", mm)
        .replace("yyyy", yyyy)
}

/// Дата файла по местному времени машины; не вышло — по UTC ([`file_date`]).
pub fn file_date_local(fmt: &str, secs: u64) -> String {
    match local_parts(secs) {
        Some((d, m, y, h, n)) => fmt
            .replace("hh", &format!("{h:02}"))
            .replace("nn", &format!("{n:02}"))
            .replace("dd", &format!("{d:02}"))
            .replace("mm", &format!("{m:02}"))
            .replace("yyyy", &y.to_string()),
        None => file_date(fmt, secs),
    }
}

/// Секунды Unix → местные (день, месяц, год, час, минута) по часовому поясу Windows, с летним временем на ту дату.
#[cfg(windows)]
fn local_parts(secs: u64) -> Option<(u16, u16, u16, u16, u16)> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let t = secs.checked_add(11_644_473_600)?.checked_mul(10_000_000)?;
    let ft = FILETIME {
        dwLowDateTime: t as u32,
        dwHighDateTime: (t >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut loc = SYSTEMTIME::default();
    // SAFETY: указатели — на локальные структуры этой функции, живые на время вызовов.
    unsafe {
        FileTimeToSystemTime(&ft, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut loc).ok()?;
    }
    Some((loc.wDay, loc.wMonth, loc.wYear, loc.wHour, loc.wMinute))
}

#[cfg(not(windows))]
fn local_parts(_secs: u64) -> Option<(u16, u16, u16, u16, u16)> {
    None
}

/// Сдвиг местного времени от UTC в секундах на момент `secs` (часовой пояс Windows, с летним временем на ту дату);
/// не вышло — 0.
pub fn local_shift(secs: u64) -> i64 {
    let Some((d, m, y, h, n)) = local_parts(secs) else {
        return 0;
    };
    // Дни от 1970-01-01 по гражданской дате (тот же счёт, что в `achievements::date_time`, наоборот).
    let (y, m, d) = (i64::from(y), i64::from(m), i64::from(d));
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let local = days * 86_400 + i64::from(h) * 3600 + i64::from(n) * 60;
    // Минуты местного времени без секунд: сдвиг округляется до минуты.
    let utc = secs as i64 - secs as i64 % 60;
    local - utc
}

/// Что сделать владельцу.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Close,
    Load(PathBuf),
    AskDelete,
    /// Сохранить под именем `name`; `replace` — имя своего файла, который заменяется.
    Save {
        name: String,
        replace: Option<String>,
    },
}

/// Узлы строки списка.
struct Row {
    row: NodeId,
    glow: NodeId,
    slot: NodeId,
    race: NodeId,
    name: NodeId,
    date: NodeId,
    /// Пилот, дата игры, деньги и их тексты.
    cells: [(NodeId, String); 3],
}

/// Подтверждение удаляет именно выбранную версию файла и только показанный комплект.
#[derive(PartialEq, Eq)]
struct DeleteTarget {
    path: PathBuf,
    files: Vec<(PathBuf, std::time::SystemTime, u64)>,
}

impl DeleteTarget {
    fn capture(path: &std::path::Path) -> Option<Self> {
        let mut files = vec![];
        let mut paths = vec![path.to_owned(), path.with_extension("txt")];
        if is_mv(path) {
            paths.extend(["png", "map.png", "sav"].map(|ext| path.with_extension(ext)));
        }
        for file in paths {
            match file.metadata() {
                Ok(m) => files.push((file, m.modified().ok()?, m.len())),
                Err(e) if file != path && e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return None,
            }
        }
        Some(Self {
            path: path.to_owned(),
            files,
        })
    }
}

/// Окно загрузки поверх формы `ML.SaveManager`.
pub struct SaveLoad {
    items: Vec<Item>,
    pub sel: Option<usize>,
    hover: Option<usize>,
    scroll: i32,
    rows: Vec<Row>,
    previews: [Option<Rgba>; 2],
    /// Снимок экрана партии — превью строки «новое сохранение».
    new_preview: Option<Rgba>,
    /// Кусок карты галактики 300×225 вокруг своей звезды — нижняя ячейка той же строки.
    new_map: Option<Rgba>,
    dirty: bool,
    tex: [Option<TexId>; 2],
    caps: std::collections::BTreeMap<String, (i32, i32, u32, u32)>,
    last_click: Option<(usize, std::time::Instant)>,
    /// Второе нажатие по той же строке — «Загрузить»/«Сохранить» на отпускании.
    start_req: bool,
    /// Режим «сохранить» и текст поля имени выбранной строки.
    saving: bool,
    edit: String,
    /// Каретка поля имени — номер знака: при выборе строки — в конце.
    pos: usize,
    /// Подпись даты у строки «новое сохранение».
    new_caption: String,
    /// Нажатая часть полосы.
    sb: super::textscroll::Sb,
    /// Сохранение партии, из которой только что вышли, ещё идёт с сервера: автосейв в списке — прежний, загрузить его
    /// нельзя ([`SaveLoad::leave_tick`]).
    coming: bool,
    delete_target: Option<DeleteTarget>,
    /// Полоса над списком и её обычный текст.
    strip: Option<NodeId>,
    strip_text: String,
    /// Когда игрок выбрал строку: до `NOISE_MS` — помехи вместо превью.
    noise: Option<std::time::Instant>,
    /// Окно открылось с пустым списком: петля помех звучит.
    empty: bool,
}

impl SaveLoad {
    pub fn open(form: &mut Form, res: &Res) -> Self {
        // Только что вышли из партии сервера — на быстрой связи её сохранение вот-вот придёт, на медленной окно его не
        // ждёт ([`SaveLoad::leave_tick`]).
        crate::leaving::wait(std::time::Duration::from_secs(1));
        form.set_active("CaptionSave", false);
        form.set_active("ButSave", false);
        // Папка `Save` своей папки пользователя создаётся при открытии.
        if let Some(d) = save_dir() {
            let _ = std::fs::create_dir_all(&d);
        }
        // Приём может завершиться, пока читаем папку. Тогда первый кадр обновит список.
        let coming = crate::leaving::coming().is_some();
        let items = save_dir().map(|d| scan(&d)).unwrap_or_default();
        let mut s = Self {
            sel: (!items.is_empty()).then_some(0),
            empty: items.is_empty(),
            items,
            hover: None,
            scroll: 0,
            rows: vec![],
            previews: [None, None],
            new_preview: None,
            new_map: None,
            dirty: true,
            tex: [None, None],
            caps: ["Bm.SB.2V1_TopN", "Bm.SB.2V1_BottomN"]
                .iter()
                .filter_map(|k| res.frame(k).map(|r| (k.to_string(), r)))
                .collect(),
            last_click: None,
            start_req: false,
            saving: false,
            edit: String::new(),
            pos: 0,
            new_caption: build::lang(&res.cfg, "FormSaveManager.NewSave")
                .unwrap_or_else(|| "Новое сохранение".into()),
            sb: Default::default(),
            noise: None,
            coming,
            delete_target: None,
            strip: None,
            strip_text: String::new(),
        };
        // Место автосейва `PanelAutoSave` в данных — 10×10, а строка в нём — во всю ширину: иначе она обрезана до
        // угла 10×10.
        if let Some(id) = form.find("PanelAutoSave") {
            form.nodes[id].size = (ROW_W, ROW_H);
            form.relayout();
        }
        s.build(form, res);
        s.select(form, s.sel);
        s
    }

    /// Окно в режиме «сохранить»: заголовок и кнопка «Сохранить», первой строкой — «новое сохранение», она и
    /// выбрана.
    /// Основное меню. Полоса над списком свободна и не закрывает превью.
    pub fn show_host_rules(&mut self, form: &mut Form) {
        self.strip_text = format!("Правила хоста: {}", super::settings::load_rules());
        let text = crate::leaving::trouble().unwrap_or_else(|| self.strip_text.clone());
        self.set_strip(form, &text);
    }

    fn set_strip(&mut self, form: &mut Form, text: &str) {
        if let Some(id) = self.strip {
            if form.nodes[id].text != [text] {
                form.nodes[id].text = vec![text.to_string()];
            }
        } else if let Some(panel) = form.find("PanelSlot").and_then(|i| form.nodes[i].parent) {
            let r = Rect::new(56, 51, 507, 22);
            self.strip = Some(label(
                form,
                panel,
                text,
                r,
                "Font.2Mini",
                "0,31,60",
                "Center",
            ));
            form.relayout();
        }
    }

    /// Кадр: сохранение партии, из которой только что вышли, ещё идёт с сервера (`coming`, %) — об этом полоса над
    /// списком; дошло — список папки `dir` заново, выбор остаётся.
    pub fn leave_tick(
        &mut self,
        form: &mut Form,
        res: &Res,
        coming: Option<u32>,
        dir: Option<PathBuf>,
    ) {
        if let Some(p) = coming {
            self.set_strip(
                form,
                &format!("Сохранение партии ещё идёт с сервера: {p} %"),
            );
        } else if self.coming {
            let was = self.sel.map(|i| self.items[i].path.clone());
            let draft = self.saving.then(|| (self.edit.clone(), self.pos));
            let new = self.items.first().filter(|it| it.new).cloned();
            self.items = dir.map(|d| scan(&d)).unwrap_or_default();
            if let Some(new) = new {
                self.items.insert(0, new);
            }
            self.start_req = false;
            self.last_click = None;
            self.empty = self.items.is_empty();
            let sel = was.and_then(|p| self.items.iter().position(|i| i.path == p));
            self.build(form, res);
            self.select(form, sel.or((!self.empty).then_some(0)));
            if let Some(draft) = draft {
                (self.edit, self.pos) = draft;
                self.restyle(form);
            }
            let text = crate::leaving::trouble().unwrap_or_else(|| self.strip_text.clone());
            self.set_strip(form, &text);
        }
        if self.coming != coming.is_some() {
            self.coming = coming.is_some();
            if !self.deletable() {
                self.delete_target = None;
            }
            form.set_disabled("ButDelete", !self.deletable());
        }
    }

    pub fn open_save(form: &mut Form, res: &Res, new: NewRow) -> Self {
        let mut s = Self::open(form, res);
        form.set_active("CaptionLoad", false);
        form.set_active("CaptionSave", true);
        form.set_active("ButLoad", false);
        form.set_active("ButSave", true);
        s.saving = true;
        s.empty = false;
        s.items.insert(
            0,
            Item {
                path: PathBuf::new(),
                name: new.name,
                race: new.race,
                pilot: new.pilot,
                day: new.day,
                money: new.money,
                mtime: 0,
                auto: false,
                new: true,
            },
        );
        s.build(form, res);
        s.select(form, Some(0));
        s
    }

    fn build(&mut self, form: &mut Form, res: &Res) {
        form.clear_added("PanelSlot");
        form.clear_added("PanelAutoSave");
        self.rows.clear();
        let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
        let fmt = lang("FormSaveManager.DateFormatStr");
        let mut n_list = 0;
        for it in self.items.clone() {
            let (panel, y) = if it.auto {
                ("PanelAutoSave", 0)
            } else {
                n_list += 1;
                ("PanelSlot", ROW_H * (n_list - 1))
            };
            let Some(pa) = form.find(panel) else { continue };
            let row = form.add_child(pa, Kind::Panel, Rect::new(0, y, ROW_W, ROW_H), 1.0);
            let glow = image(
                form,
                row,
                "GI,Bm.FormSave2.2Glow",
                Rect::new(0, 0, ROW_W, ROW_H),
                20.0,
            );
            let slot = image(
                form,
                row,
                "GI,Bm.FormSave2.2SlotN",
                Rect::new(64, 3, 440, 61),
                10.0,
            );
            let race = image(form, row, "", Rect::new(3, 3, 61, 61), 5.0);
            let name = label(
                form,
                row,
                &it.name,
                Rect::new(81, 14, 409, 20),
                // Имя сейва — по `FontDialog`.
                super::settings::dialog_font(),
                "0,0,0",
                "Left",
            );
            let date_text = if it.new {
                self.new_caption.clone()
            } else {
                file_date_local(&fmt, it.mtime)
            };
            let date = label(
                form,
                row,
                &date_text,
                Rect::new(297, 7, 200, 15),
                "Font.2Mini",
                SLOT_N,
                "Right",
            );
            let game_date = super::space_hud::date(res, it.day.max(0) as u32);
            let cells = [
                (it.pilot.clone(), 72, 130, "255,255,255"),
                (game_date, 207, 165, "227,227,227"),
                (it.money.to_string(), 387, 108, "227,227,227"),
            ]
            .map(|(t, x, w, color)| {
                // По центру своих полей.
                let r = Rect::new(x, 37, w, 17);
                let id = label(form, row, &t, r, "Font.2Ranger", color, "Center");
                (id, t)
            });
            form.nodes[race].p.insert("MvRace".into(), it.race.clone());
            self.rows.push(Row {
                row,
                glow,
                slot,
                race,
                name,
                date,
                cells,
            });
        }
        self.restyle(form);
    }

    fn restyle(&mut self, form: &mut Form) {
        let content = ROW_H * self.items.iter().filter(|i| !i.auto).count() as i32;
        self.scroll = self.scroll.clamp(0, (content - LIST_H).max(0));
        for (i, r) in self.rows.iter().enumerate() {
            let &Row {
                row,
                glow,
                slot,
                race,
                name,
                date,
                ref cells,
            } = r;
            let sel = self.sel == Some(i);
            // Автосейв в режиме «сохранить» не подсвечивается.
            form.nodes[glow].active = self.hover == Some(i) && !(self.saving && self.items[i].auto);
            // «Новое сохранение» заполнено, только пока выбрано.
            let blank = self.items[i].new && !sel;
            for (id, t) in cells {
                form.nodes[*id].text = vec![if blank { String::new() } else { t.clone() }];
            }
            form.nodes[slot].p.insert(
                "Image".into(),
                format!("GI,Bm.FormSave2.2Slot{}", if sel { "D" } else { "N" }),
            );
            let r = form.nodes[race]
                .p
                .get("MvRace")
                .cloned()
                .unwrap_or_default();
            form.nodes[race].p.insert(
                "Image".into(),
                format!("GI,Bm.FormSave2.2{r}{}", if sel { "D" } else { "N" }),
            );
            form.nodes[name].p.insert(
                "TextColor".into(),
                if sel { "255,255,255" } else { "0,0,0" }.into(),
            );
            // Режим «сохранить»: имя — поле ввода, у
            // выбранной строки — его текст и каретка. В режиме «загрузить» и у автосейва — надпись, на точку выше.
            form.nodes[name].text = vec![if sel && self.saving {
                self.edit.clone()
            } else if blank {
                String::new()
            } else {
                self.items[i].name.clone()
            }];
            let caret = (sel && self.saving).then_some(self.pos);
            if self.saving && !self.items[i].auto {
                crate::forms::edit::mark(form, name, caret, false);
            } else {
                crate::forms::edit::unmark(form, name);
            }
            let (dn, dd) = if self.items[i].new {
                (NEW_N, NEW_D)
            } else {
                (SLOT_N, SLOT_D)
            };
            form.nodes[date]
                .p
                .insert("TextColor".into(), if sel { dd } else { dn }.into());
            if !self.items[i].auto {
                let k = self.items[..i].iter().filter(|it| !it.auto).count() as i32;
                form.nodes[row].pos.1 = ROW_H * k - self.scroll;
            }
        }
        if let Some(panel) = form.find("PanelSlot").and_then(|s| form.nodes[s].parent) {
            let caps = &self.caps;
            super::textscroll::bar(
                form,
                panel,
                (575, 73, 592, 500),
                (LIST_H, content, self.scroll),
                &|k| caps.get(k).copied(),
                "Save",
            );
        }
        form.relayout();
    }

    /// Выбор строки игроком — щелчком, клавишей, колесом; повторный тоже: 250 мс помех с петлёй звука.
    fn choose(&mut self, form: &mut Form, i: usize) {
        if self.saving && self.items.get(i).is_some_and(|it| it.auto) {
            return;
        }
        self.select(form, Some(i));
        self.noise = Some(std::time::Instant::now());
    }

    /// Выбор: две картинки выбранного сейва; нет выбора — анимация. Без помех — при открытии и после удаления.
    fn select(&mut self, form: &mut Form, i: Option<usize>) {
        let i = i.filter(|&i| i < self.items.len());
        // Автосейв в режиме «сохранить» не выбирается.
        if self.saving && i.is_some_and(|i| self.items[i].auto) {
            return;
        }
        self.sel = i;
        if let Some(it) = self.sel.map(|i| &self.items[i]) {
            self.edit = it.name.clone();
            self.pos = self.edit.chars().count();
        }
        self.previews = [None, None];
        // Новая строка: снимок экрана партии, если уже снят.
        if self.sel.is_some_and(|i| self.items[i].new) {
            self.previews[0] = self.new_preview.clone();
            self.previews[1] = self.new_map.clone();
        }
        // Своё сохранение: превью — снимок экрана `<имя>.png` и кусок карты `<имя>.map.png` рядом (пишет клиент при
        // записи; у старых сохранений карты нет — там анимация).
        if let Some(it) = self.sel.map(|i| &self.items[i])
            && !it.new
            && is_mv(&it.path)
            && let Ok(im) = image::open(it.path.with_extension("png"))
        {
            let im = im.to_rgba8();
            self.previews[0] = Some(Rgba {
                w: im.width(),
                h: im.height(),
                px: im.into_raw(),
            });
            self.previews[1] = image::open(it.path.with_extension("map.png"))
                .ok()
                .map(|m| {
                    let m = m.to_rgba8();
                    Rgba {
                        w: m.width(),
                        h: m.height(),
                        px: m.into_raw(),
                    }
                });
        }
        if let Some(it) = self.sel.map(|i| &self.items[i])
            && !it.new
            && !is_mv(&it.path)
            && let Ok(bytes) = std::fs::read(&it.path)
            && let Ok((_, blocks)) = mv_data::sav::peek(&bytes)
        {
            for (k, b) in blocks.iter().enumerate() {
                self.previews[k] = (!b.is_empty())
                    .then(|| mv_data::sav::decode_preview(b).ok())
                    .flatten()
                    .map(|p| {
                        let mut px = Vec::with_capacity((p.width * p.height * 4) as usize);
                        for y in 0..p.height as usize {
                            let row = &p.pixels[y * p.stride as usize..];
                            for x in 0..p.width as usize {
                                px.extend([row[3 * x], row[3 * x + 1], row[3 * x + 2], 255]);
                            }
                        }
                        Rgba {
                            w: p.width,
                            h: p.height,
                            px,
                        }
                    });
            }
        }
        self.dirty = true;
        self.noise = None;
        form.set_active("Anim", true);
        form.set_disabled("ButLoad", self.sel.is_none());
        form.set_disabled("ButSave", self.sel.is_none());
        // «Удалить» запрещена, когда не выбрано ничего или выбрана пустая строка («новое сохранение»).
        form.set_disabled("ButDelete", !self.deletable());
        self.restyle(form);
    }

    /// Снимок экрана партии для строки «новое сохранение»: выбрана она — превью сразу (идут помехи выбора — после
    /// них), имя поля не трогается.
    pub fn set_new_preview(&mut self, form: &mut Form, im: Rgba) {
        self.new_preview = Some(im);
        if self.sel.is_some_and(|i| self.items[i].new) {
            self.previews[0] = self.new_preview.clone();
            self.dirty = true;
            form.set_active("Anim", true);
        }
    }

    /// Кусок карты галактики для строки «новое сохранение»: нижняя ячейка, вместе с верхней.
    pub fn set_new_map(&mut self, im: Rgba) {
        self.new_map = Some(im);
        if self.sel.is_some_and(|i| self.items[i].new) {
            self.previews[1] = self.new_map.clone();
            self.dirty = true;
        }
    }

    /// Петля `Sound.SaveLoadLoop`: 250 мс после выбора строки игроком и всё время, если окно
    /// открылось с пустым списком. При открытии с сейвами и после удаления — тишина.
    pub fn looping(&self) -> bool {
        self.empty
            || self
                .noise
                .is_some_and(|t| t.elapsed().as_millis() < NOISE_MS)
    }

    /// Превью — видеокарте.
    pub fn upload(&mut self, form: &mut Form, gfx: &mut Gfx) {
        let noisy = self
            .noise
            .is_some_and(|t| t.elapsed().as_millis() < NOISE_MS);
        if !noisy && self.noise.take().is_some() {
            self.dirty = true;
        }
        if noisy {
            for name in ["GameImage", "GameImage2"] {
                if let Some(id) = form.find(name) {
                    form.nodes[id].buf = None;
                }
            }
            return;
        }
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        // Анимация `Anim` — всегда, за ячейками: где превью нет (карта у новой строки), видна она, а не дыра.
        form.set_active("Anim", true);
        for (k, name) in ["GameImage", "GameImage2"].iter().enumerate() {
            let Some(id) = form.find(name) else { continue };
            match &self.previews[k] {
                Some(p) => {
                    let t = match self.tex[k] {
                        Some(t) => gfx.update(t, p),
                        None => gfx.upload(p),
                    };
                    self.tex[k] = Some(t);
                    form.nodes[id].buf = Some((t, (p.w, p.h)));
                }
                None => form.nodes[id].buf = None,
            }
        }
    }

    fn row_at(&self, form: &Form, x: i32, y: i32) -> Option<usize> {
        self.rows
            .iter()
            .position(|r| form.nodes[r.row].clip.has(x, y))
    }

    /// Наведение на строку: подсветка, звуки входа и ухода — у любой строки.
    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        let h = self.row_at(form, x, y);
        if h != self.hover {
            let mut snd = |k: &str| form.events.push(crate::forms::Event::Sound(k.into()));
            if self.hover.is_some() {
                snd("Sound.ButtonLeave");
            }
            if h.is_some() {
                snd("Sound.ButtonEnter");
            }
            self.hover = h;
            self.restyle(form);
        }
    }

    pub fn row_down(&mut self, form: &mut Form) {
        let (x, y) = form.mouse;
        let Some(i) = self.row_at(form, x, y) else {
            return;
        };
        if self.saving && self.items[i].auto {
            return;
        }
        let now = std::time::Instant::now();
        self.start_req = self
            .last_click
            .is_some_and(|(r, t)| r == i && now.duration_since(t).as_millis() < 500);
        self.last_click = Some((i, now));
        form.events
            .push(crate::forms::Event::Sound("Sound.ButtonClick".into()));
        self.choose(form, i);
    }

    /// Отпускание мыши: кнопки; двойное нажатие по строке — «Загрузить» (или «Сохранить»).
    pub fn mouse_up(&mut self, _form: &mut Form, clicks: &[String]) -> Option<Out> {
        for c in clicks {
            match c.as_str() {
                "ButCancel" | "ButClose" => return Some(Out::Close),
                "ButLoad" => return self.load(),
                "ButSave" => return self.save_out(),
                "ButDelete" => return self.ask_delete(),
                _ => {}
            }
        }
        if !std::mem::take(&mut self.start_req) || !clicks.is_empty() {
            return None;
        }
        if self.saving {
            self.save_out()
        } else {
            self.load()
        }
    }

    /// «Сохранить»: имя поля без пробелов по краям, пустое — ничего; выбран свой файл — он заменяется.
    fn save_out(&self) -> Option<Out> {
        let it = &self.items[self.sel?];
        if self.receiving(it) {
            return None;
        }
        let name = self.edit.trim().to_string();
        if name.is_empty() {
            return None;
        }
        let replace = (!it.new && is_mv(&it.path)).then(|| it.name.clone());
        Some(Out::Save { name, replace })
    }

    /// Клавиша с текстом (режим «сохранить» — поле имени): `Enter` — сохранить, `Backspace`, печатные знаки (без
    /// `\ / : * ? " < > |`, до 55); прочее — как [`SaveLoad::key`]. В режиме «загрузить» — только [`SaveLoad::key`].
    pub fn key_text(&mut self, form: &mut Form, code: &str, text: &str) -> Option<Out> {
        if !self.saving {
            return self.key(form, code);
        }
        match code {
            "Enter" | "NumpadEnter" => return self.save_out(),
            // `Del` на файле — «удалить»; на строке «новое
            // сохранение» — правка поля.
            "Delete" if self.sel.is_some_and(|i| !self.items[i].new) => {
                return self.ask_delete();
            }
            // Клавиши поля — у выбранной строки; `Home` / `End` / Delete — по каретке, не по списку.
            "Backspace" | "Delete" | "ArrowLeft" | "ArrowRight" | "Home" | "End"
                if self.sel.is_some() =>
            {
                crate::forms::edit::key(&mut self.edit, &mut self.pos, code, false);
            }
            "Escape" | "ArrowUp" | "ArrowDown" | "PageUp" | "PageDown" | "Home" | "End"
            | "Delete" => return self.key(form, code),
            _ => {
                let add: Vec<char> = text
                    .chars()
                    .filter(|c| !c.is_control() && !"\\/:*?\"<>|".contains(*c))
                    .collect();
                if add.is_empty() {
                    return None;
                }
                for c in add {
                    crate::forms::edit::insert(&mut self.edit, &mut self.pos, c, NAME_MAX);
                }
            }
        }
        self.restyle(form);
        None
    }

    /// Пилот выбранного сейва (имя игрока при загрузке).
    pub fn selected_pilot(&self) -> Option<String> {
        self.sel
            .and_then(|i| self.items.get(i))
            .map(|it| it.pilot.clone())
    }

    /// Файл выбранного сохранения.
    pub fn selected_path(&self) -> Option<PathBuf> {
        self.sel.map(|i| self.items[i].path.clone())
    }

    /// «Загрузить»: вид фона заставки выбирается заново при каждом нажатии.
    fn load(&self) -> Option<Out> {
        // Автосейв вот-вот сменится: прежний отбросил бы партию на несколько минут назад.
        let old = |i: &usize| self.receiving(&self.items[*i]);
        self.sel.filter(|i| !old(i)).map(|i| {
            super::jump::choose_style(0);
            Out::Load(self.items[i].path.clone())
        })
    }

    /// Клавиши: `↑`/`↓` по кругу, `PgUp` — первая, `PgDn` — последняя, `Enter` — загрузить, `Del` — удалить.
    pub fn key(&mut self, form: &mut Form, code: &str) -> Option<Out> {
        let n = self.pickable();
        match code {
            "Escape" => return Some(Out::Close),
            "Enter" | "NumpadEnter" if self.saving => return self.save_out(),
            "Enter" | "NumpadEnter" => return self.load(),
            "Delete" if self.saving => {}
            "Delete" => return self.ask_delete(),
            _ if n == 0 => {}
            "ArrowUp" => self.go_to(form, self.sel.map_or(0, |s| (s + n - 1) % n)),
            "ArrowDown" => self.go_to(form, self.sel.map_or(0, |s| (s + 1) % n)),
            "PageUp" | "Home" => self.go_to(form, 0),
            "PageDown" | "End" => self.go_to(form, n - 1),
            _ => {}
        }
        None
    }

    pub fn wheel(&mut self, form: &mut Form, lines: i32) {
        let n = self.pickable();
        if n > 0 {
            let s = self.sel.unwrap_or(0) as i64 - i64::from(lines);
            self.go_to(form, s.rem_euclid(n as i64) as usize);
        }
    }

    /// Выбор клавишей или колесом: строка подводится в видимую часть списка.
    fn go_to(&mut self, form: &mut Form, i: usize) {
        self.choose(form, i);
        self.show_row(form, i);
    }

    /// Сдвинуть список ровно настолько, чтобы строка `i` была видна целиком (автосейв — вне списка).
    fn show_row(&mut self, form: &mut Form, i: usize) {
        if self.items.get(i).is_none_or(|it| it.auto) {
            return;
        }
        let y = ROW_H * self.items[..i].iter().filter(|it| !it.auto).count() as i32;
        let top = self.scroll.clamp((y + ROW_H - LIST_H).max(0), y);
        self.scroll_by(form, top - self.scroll);
    }

    fn scroll_by(&mut self, form: &mut Form, dy: i32) {
        self.scroll = self.scroll.saturating_add(dy);
        self.restyle(form);
    }

    /// Нажатие мыши: полосы прокрутки; `true` — полоса взяла мышь.
    pub fn mouse_down(&mut self, form: &mut Form) -> bool {
        if let Some(dy) = self.sb.down(form, "Save", self.scroll, (ROW_H, LIST_H)) {
            self.scroll_by(form, dy);
            super::textscroll::look(form, "Save", &self.sb);
            return true;
        }
        false
    }

    /// Отпускание потерялось при смене окна. Двойной щелчок по строке тоже прерывается.
    pub fn release_mouse(&mut self, form: &mut Form) {
        self.sb_up();
        self.start_req = false;
        self.last_click = None;
        form.release_mouse();
    }

    /// Отпускание: `true` — была нажата полоса.
    pub fn sb_up(&mut self) -> bool {
        self.sb.up()
    }

    /// Кадр: повтор нажатия, таскание бегунка, картинки полос по состоянию.
    pub fn sb_tick(&mut self, form: &mut Form, now: u64) {
        let content = (ROW_H * self.items.iter().filter(|i| !i.auto).count() as i32).max(LIST_H);
        if let Some(t) = self.sb.tick(
            form,
            "Save",
            now,
            (LIST_H, content, self.scroll),
            (ROW_H, LIST_H),
        ) {
            self.scroll = t;
            self.restyle(form);
        }
        super::textscroll::look(form, "Save", &self.sb);
    }

    /// Сколько строк доступно выбору: в режиме «сохранить» — без автосейва.
    fn pickable(&self) -> usize {
        if self.saving {
            self.items.iter().filter(|i| !i.auto).count()
        } else {
            self.items.len()
        }
    }

    /// Выбор после удаления строки `i`: та же по номеру — следующий, более старый сейв; удалён самый старый —
    /// последняя строка (автосейв, если он есть), в режиме «сохранить» при автосейве — «новое сохранение»; удалён
    /// автосейв — первая строка.
    fn after_delete(&self, i: usize, auto: bool) -> Option<usize> {
        let n = self.items.len();
        let list = self.items.iter().filter(|i| !i.auto).count();
        if n == 0 {
            None
        } else if auto || (self.saving && i >= list && n > list) {
            Some(0)
        } else {
            Some(i.min(n - 1))
        }
    }

    // Флаг auto относится к положению строки на экране. Обновляться могут и другие слоты.
    fn receiving(&self, it: &Item) -> bool {
        self.coming
            && (it.auto
                || it
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(mv_server::fixed_save_alias))
    }

    fn deletable(&self) -> bool {
        self.sel.is_some_and(|i| {
            let it = &self.items[i];
            !(it.new || self.receiving(it))
        })
    }

    fn ask_delete(&mut self) -> Option<Out> {
        self.delete_target = None;
        if !self.deletable() {
            return None;
        }
        let path = &self.items[self.sel?].path;
        self.delete_target = Some(DeleteTarget::capture(path)?);
        Some(Out::AskDelete)
    }

    /// Основной файл читаем по шапке. Даже у испорченного мира может быть рабочий экспорт.
    pub fn delete_text(&self, res: &Res) -> String {
        let mut t = build::lang(&res.cfg, "FormSaveManager.QueryDelete").unwrap_or_default();
        if self.delete_target.as_ref().is_some_and(|target| {
            is_mv(&target.path)
                && target
                    .files
                    .iter()
                    .any(|(p, _, _)| *p == target.path.with_extension("sav"))
        }) {
            t.push_str("\nБудет удалена и одиночная копия .sav. Она может работать, даже если партия не загружается.");
        }
        t
    }

    /// «Удалить» → «да»: файл (и текстовый дамп рядом) удаляется, список заново.
    pub fn delete(&mut self, form: &mut Form, res: &Res) -> Result<(), String> {
        let Some(target) = self.delete_target.take() else {
            return Ok(());
        };
        let Some(i) = self.sel else { return Ok(()) };
        let p = &self.items[i].path;
        if !self.deletable()
            || *p != target.path
            || DeleteTarget::capture(p).as_ref() != Some(&target)
        {
            return Err("Сохранение изменилось. Удаление отменено.".into());
        }
        if let Err(e) = std::fs::remove_file(p) {
            eprintln!("удалить {}: {e}", p.display());
            return Err(format!(
                "Не удалось удалить сохранение «{}».\n{e}",
                self.items[i].name
            ));
        }
        for (path, _, _) in target.files.into_iter().skip(1) {
            let _ = std::fs::remove_file(path);
        }
        let auto = self.items.remove(i).auto;
        let sel = self.after_delete(i, auto);
        self.build(form, res);
        self.select(form, sel);
        // Список стал короче — выбранная строка на виду.
        if let Some(i) = self.sel {
            self.show_row(form, i);
        }
        Ok(())
    }

    /// Выбранный сейв (журнал шагов).
    pub fn selected(&self) -> Option<&str> {
        self.sel.map(|i| self.items[i].name.as_str())
    }
}

fn image(form: &mut Form, parent: NodeId, key: &str, r: Rect, depth: f64) -> NodeId {
    let id = form.add_child(parent, Kind::Image, r, depth);
    let n = &mut form.nodes[id];
    if !key.is_empty() {
        n.p.insert("Image".into(), key.into());
    }
    n.p.insert("KindX".into(), "Left".into());
    n.p.insert("KindY".into(), "Top".into());
    id
}

fn label(
    form: &mut Form,
    parent: NodeId,
    text: &str,
    r: Rect,
    font: &str,
    color: &str,
    align: &str,
) -> NodeId {
    let id = form.add_child(parent, Kind::Label, r, 1.0);
    let n = &mut form.nodes[id];
    n.text = vec![text.to_string()];
    for (k, v) in [
        ("Font", font),
        ("TextColor", color),
        ("AlignX", align),
        ("AlignY", "CenterEx"),
        ("WordWrap", "False"),
    ] {
        n.p.insert(k.into(), v.into());
    }
    id
}
