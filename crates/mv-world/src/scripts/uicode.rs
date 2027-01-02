//! Код интерфейса в описаниях форм: код элементов штатных экранов по событию клиента
//! ([`crate::cmd::Command::UiCode`]), своё окно мода `OpenCustomForm` и функции окна `CustomInterface*`,
//! `CloseCustomForm`, `SetFocus`, `ListBox`, чтения своего окна `UICheckElement('', …)` и `ButtonClick('', …)`.
//!
//! Код исполняет сервер. Код элемента — без текущего скрипта и без `CurShip`: видны общие
//! переменные и функции скриптов, игрок скриптов — игрок экрана; `KEY` и `KEYMOD` — у кода `OnKey`.
//!
//! Своё окно — в механизме окон скриптов (`crate::modal`, откат и повтор единицы): `OpenCustomForm` строит копию формы
//! ([`crate::uiform::OwnForm`]), исполняет `CodeBeforeRun`, затем ждёт событие клиента вопросом
//! [`crate::modal::Ask::Form`] с отличиями окна от описания; ответ — событие ([`crate::uiform::FormEvent`]): ввод игрока
//! и код элемента. Повтор единицы по записанным событиям даёт то же окно; `CloseCustomForm` в коде — выход из ожидания,
//! `CodeAfterRun`, итог — код закрытия. Вложенные окна в коде (`MessageBox`, `ListBox`, ещё
//! одно своё окно) — такие же вопросы той же единицы. Закрытое окно — событие клиенту
//! [`crate::modal::ScriptUi::FormClosed`].
//!
//! Выполнение кода окна:
//! - что код окна пишет в мир (деньги, предметы), игроки видят по закрытии окна: до него единица ещё не завершена;
//! - переменные кода сохраняются между запусками до смены мира;
//! - `SetFocus` штатного экрана — без действия (фокус ввода штатных экранов держит клиент);
//! - ошибка кода — строка журнала, остаток кода пропускается, окно живёт;
//! - экран не в ожидании конца суток: сервер исполняет команды между сутками, проверку экрана делает клиент и
//!   повторяет сервер по имени формы.

use super::{Host, compile_file};
use crate::cmd::Reject;
use crate::modal::{Ask, ScriptUi};
use crate::model::*;
use crate::uiform::{CLOSE, FormEvent, FormTree, OwnForm};
use mv_core::ml;
use mv_script::file::ScrFile;
use mv_script::run::Ctx;
use mv_script::{Value, Var};
use std::sync::Arc;

type Res = Result<Value, String>;

/// Предел вложенности своих окон и событий одного окна (от вечного цикла окон в коде).
const FORM_DEPTH: usize = 8;
const FORM_EVENTS: usize = 5_000;

pub(super) fn txt(v: Option<&Value>) -> String {
    match v {
        Some(Value::Str(s)) => s.clone(),
        Some(Value::Int(x)) => x.to_string(),
        Some(Value::Dword(x)) => x.to_string(),
        Some(Value::Float(x)) => mv_script::value::float_text(*x),
        _ => String::new(),
    }
}

fn int(v: Option<&Value>) -> i32 {
    match v {
        Some(Value::Str(s)) => s.trim().parse().unwrap_or(0),
        Some(v) => v.as_i64() as i32,
        None => 0,
    }
}

/// Между сообщением ошибки и началом кода.
pub(crate) const CODE_HEAD: &str = "\nError while executing GI code: ";

/// Ошибка кода из строки: текст и начало кода.
fn failed(e: &str, src: &str) -> String {
    let head: String = src.chars().take(256).collect();
    let more = if src.chars().count() > 256 {
        " ..."
    } else {
        ""
    };
    format!("{e}{CODE_HEAD}{head}{more}")
}

impl World {
    /// Строка `src` с переменными запущенного скрипта `name`.
    pub(crate) fn sudo_in_script(&mut self, name: &str, src: &str) -> Result<(), String> {
        let scripts = &self.ai.scripts.scripts;
        let own = |file: &str| file.strip_prefix("Script.").unwrap_or(file) == name;
        let Some(i) = scripts.iter().position(|r| own(&r.file)) else {
            return Err(format!("Error, script with name {name}is not found"));
        };
        let code = mv_script::lang::compile(src).map_err(|e| failed(&e.to_string(), src))?;
        let before = self.script_log.cursor();
        self.run_block(i, &code, 0, None);
        let pre = "ошибка в коде блока скрипта ";
        match self
            .script_log
            .since(before)
            .iter()
            .find(|l| l.starts_with(pre))
        {
            Some(l) => Err(failed(l, src)),
            None => Ok(()),
        }
    }

    /// Исполнить код блока интерфейса `src`: без текущего скрипта, общие переменные скриптов видны;
    /// `key` — `KEY`, `KEYMOD` кода `OnKey`. Ошибка — текст с началом кода.
    pub(crate) fn run_ui_code(&mut self, src: &str, key: Option<(i32, i32)>) -> Result<(), String> {
        if src.trim().is_empty() {
            return Ok(());
        }
        let fail = |e: String| failed(&e, src);
        let code = mv_script::lang::compile(src).map_err(|e| fail(e.to_string()))?;
        let own = self.own_enter(usize::MAX);
        let mut globals = std::mem::take(&mut self.ai.scripts.globals);
        let mut locals = Vec::new();
        let mut host = Host {
            w: self,
            script: usize::MAX,
            code: Arc::new(compile_file(ScrFile::default())),
            pending: Vec::new(),
            cur: 0,
            pending_code: Vec::new(),
            dialog: None,
            grun: false,
            form_req: None,
        };
        let owner = host
            .w
            .script_speaker
            .and_then(|s| host.w.ships.get(&s)?.player);
        let old_owner = std::mem::replace(&mut host.w.ui_owner, owner);
        let cache_key = (owner, src.to_owned());
        let mut block = host.w.ui_locals.remove(&cache_key).unwrap_or_default();
        // `KEY`, `KEYMOD` — в таблице самого кода: их видит и код из строки с парами,
        // которому локальные скрипта не видны, — чит-коды мода AutoBot.
        if let Some((k, m)) = key {
            block.retain(|v| v.name != "KEY" && v.name != "KEYMOD");
            for (name, v) in [("KEYMOD", m), ("KEY", k)] {
                let (name, value) = (name.into(), Value::Int(v));
                block.insert(0, Var { name, value });
            }
        }
        let r = Ctx::new(&mut globals, &mut locals, &mut host).run_saved(&code, &mut block);
        if !block.is_empty() {
            self.ui_locals.insert(cache_key, block);
        }
        self.ui_owner = old_owner;
        self.ai.scripts.globals = globals;
        self.own_leave(own);
        r.map(|_| ()).map_err(|e| fail(e.to_string()))
    }

    /// Мог ли игрок корабля `me` открыть экран корабля `id`: свой — всегда, чужой — только корабль ИИ в космосе той же
    /// звезды (сканер). Номер присылает клиент, а код мода распоряжается этим кораблём.
    pub(crate) fn form_ship_seen(&self, me: Option<ShipId>, id: ShipId) -> bool {
        let (Some(s), Some(m)) = (self.ships.get(&id), me.and_then(|m| self.ships.get(&m))) else {
            return false;
        };
        let space = |s: &crate::model::Ship| s.planet.is_none() && s.docked.is_none() && !s.hyper;
        s.id == m.id || s.player.is_none() && space(s) && space(m) && s.star == m.star
    }

    /// Коды события `kind` элемента `node` формы `form`: у клавиши — `OnKey` всех элементов формы по порядку.
    pub(crate) fn ui_code_srcs(&self, form: &str, node: u32, kind: u8) -> Vec<String> {
        if !ml::runs_code(form) {
            return Vec::new();
        }
        let Some(t) = FormTree::build(&self.cfg_main, &self.cfg_lang, form) else {
            return Vec::new();
        };
        if kind == ml::KEY {
            // У KEY номер 0 означает всё дерево. При обрыве раздачи на
            // ML.Ship.Panel дошли только до верхнего блока (узел 1).
            t.with_code(ml::KEY)
                .into_iter()
                .filter(|&i| form != "Ship" || node != 1 || i == 1)
                .map(|i| t.nodes[i].code[usize::from(ml::KEY)].clone())
                .collect()
        } else {
            t.nodes
                .get(node as usize)
                .and_then(|n| n.code.get(usize::from(kind)))
                .filter(|src| !src.trim().is_empty())
                .cloned()
                .into_iter()
                .collect()
        }
    }

    /// Мог ли игрок корабля `ship` нажать элемент `node` штатной формы `form`: экран места открыт на месте, а элемент и
    /// его родителей не скрыл мод (`InterfaceState`). Что скрывает сама игра, знает только клиент.
    fn ui_press_ok(&self, ship: ShipId, form: &str, node: u32) -> bool {
        if !self.form_possible(ship, form) {
            return false;
        }
        let Some(mut t) = FormTree::build(&self.cfg_main, &self.cfg_lang, form) else {
            return false;
        };
        let ui = self
            .player_of_ship(ship)
            .and_then(|p| self.ai.player_ui.get(&p));
        t.apply_overrides(&self.ai, ui);
        t.pressable(node as usize)
    }

    /// Событие элемента штатного экрана ([`crate::cmd::Command::UiCode`]): код вида `kind` элемента `node` формы
    /// `ML.<form>`; у клавиши — код `OnKey` всех элементов формы по порядку, и скрытых. Игрок скриптов на время
    /// кода — игрок экрана `ship`; `film` — у клиента идёт плёнка суток (`IsFilm`, W173).
    pub(crate) fn ui_code_cmd(
        &mut self,
        ship: ShipId,
        form: &str,
        node: u32,
        kind: u8,
        key: (i32, i32),
        film: bool,
    ) -> Result<(), Reject> {
        if matches!(kind, ml::PRESS | ml::RIGHT) && !self.ui_press_ok(ship, form, node) {
            self.script_log
                .push(format!("ML.{form}: элемента {node} на экране нет"));
            return Ok(());
        }
        let srcs = self.ui_code_srcs(form, node, kind);
        let saved = self.script_speaker.replace(ship);
        let was_film = std::mem::replace(&mut self.ui_film, film);
        let was_form = self.script_flow.ui_form.replace(form.to_owned());
        for src in srcs {
            if let Err(e) = self.run_ui_code(&src, (kind == ml::KEY).then_some(key)) {
                if self.modal.asking() {
                    break;
                }
                self.script_log.push(format!("ML.{form}: {e}"));
            }
        }
        self.script_flow.ui_form = was_form;
        self.script_speaker = saved;
        self.ui_film = was_film;
        if !self.script_dialogs.is_empty() {
            self.open_script_dialogs();
        }
        Ok(())
    }
}

impl Host<'_> {
    /// Функции своего окна и кода интерфейса; `None` — вызов не отсюда (в том числе `UICheckElement` и `ButtonClick`
    /// без своей формы — у клиента, кроме прямого вызова кода по имени формы).
    pub(super) fn ui_code_api(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        let own = !self.w.ui_forms.is_empty();
        Some(match name {
            "OpenCustomForm" if !self.w.cfg_main.is_empty() => self.open_custom_form(a),
            "CloseCustomForm" => match self.w.ui_forms.last_mut() {
                // Код 0 — не закрывать: снимает и прежнюю просьбу.
                Some(f) => {
                    f.close =
                        Some(if a.is_empty() { 1 } else { int(a.first()) }).filter(|&c| c != 0);
                    Ok(Value::Empty)
                }
                None => Err("Error.Script CloseCustomForm - no custom form".into()),
            },
            "CustomInterfaceState"
            | "CustomInterfaceText"
            | "CustomInterfaceImage"
            | "CustomInterfacePos"
            | "CustomInterfacePosZ"
            | "CustomInterfaceSize" => self.custom_interface(name, a),
            "SetFocus" => self.set_focus(a),
            "ListBox" => self.list_box(a),
            "UICheckElement" if own && txt(a.first()).is_empty() => self.own_check(a),
            "ButtonClick" if own && txt(a.first()).is_empty() => self.button_code(a, None),
            // Третий аргумент: `ScriptCode` — код нажатия из описания, `AllCode` — действие
            // кнопки и он же, другая строка — ничего; не строка — как без него.
            "ButtonClick" if a.len() > 2 && matches!(a.get(2), Some(Value::Str(_))) => {
                self.button_click_code(a)
            }
            _ => return None,
        })
    }

    /// Код интерфейса изнутри исполнения (код окна, `CodeBeforeRun`, `CodeAfterRun`): ошибка — строка журнала и
    /// конец этого кода; окно ждёт ответа — обрыв (единица откатится).
    fn ui_code(&mut self, src: &str, key: Option<(i32, i32)>) -> Result<(), String> {
        match self.w.run_ui_code(src, key) {
            Ok(()) => Ok(()),
            Err(e) if self.w.modal.asking() => Err(e),
            Err(e) => {
                self.log(format!("ОШИБКА {e}"));
                Ok(())
            }
        }
    }

    /// `OpenCustomForm(имя)`: формы нет — 0; иначе окно до закрытия, итог — код
    /// закрытия (`CloseCustomForm`; таймер хода, игрок не в сети, `Esc` у окна без `OnKey` — 255).
    fn open_custom_form(&mut self, a: &[Value]) -> Res {
        let name = txt(a.first());
        let Some(tree) = FormTree::build(&self.w.cfg_main, &self.w.cfg_lang, &name) else {
            return Ok(Value::Int(0));
        };
        if self.w.ui_forms.len() >= FORM_DEPTH {
            return Err("Error.Script OpenCustomForm - слишком много своих окон".into());
        }
        let (before, after) = (tree.before.clone(), tree.after.clone());
        self.w.ui_forms.push(OwnForm::new(tree));
        let lvl = self.w.ui_forms.len() - 1;
        let r = self.custom_form_loop(&name, lvl, &before, &after);
        self.w.ui_forms.truncate(lvl);
        if r.is_ok() {
            self.ui_event(ScriptUi::FormClosed { name });
        }
        r
    }

    fn custom_form_loop(&mut self, name: &str, lvl: usize, before: &str, after: &str) -> Res {
        self.ui_code(before, None)?;
        // Просьба закрыть окно из `CodeBeforeRun` не действует: цикл окна начинается с нуля.
        self.w.ui_forms[lvl].close = None;
        let mut code = 255;
        for _ in 0..FORM_EVENTS {
            if let Some(c) = self.w.ui_forms[lvl].close {
                code = c;
                break;
            }
            let ask = Ask::Form {
                name: name.to_string(),
                state: self.w.ui_forms[lvl].state(),
            };
            let ev = match self.modal(ask)? {
                Value::Str(s) => serde_json::from_str::<FormEvent>(&s).ok(),
                _ => None,
            };
            let Some(ev) = ev.filter(|e| e.kind != CLOSE) else {
                break;
            };
            self.form_event(lvl, &ev)?;
        }
        self.ui_code(after, None)?;
        Ok(Value::Int(code))
    }

    /// Код элемента своего окна по событию клиента; клавиша — код `OnKey` всех элементов окна по порядку.
    fn form_event(&mut self, lvl: usize, ev: &FormEvent) -> Result<(), String> {
        let form = &mut self.w.ui_forms[lvl];
        if matches!(ev.kind, ml::PRESS | ml::RIGHT) && !form.tree.pressable(ev.node as usize) {
            return Ok(());
        }
        form.apply_input(ev);
        let t = &form.tree;
        let srcs: Vec<String> = if ev.kind == ml::KEY {
            t.with_code(ml::KEY)
                .into_iter()
                .map(|i| t.nodes[i].code[usize::from(ml::KEY)].clone())
                .collect()
        } else if ev.kind <= ml::RIGHT {
            t.nodes
                .get(ev.node as usize)
                .map(|n| n.code[usize::from(ev.kind)].clone())
                .into_iter()
                .collect()
        } else {
            Vec::new()
        };
        let was_film = std::mem::replace(&mut self.w.ui_film, ev.film);
        let mut r = Ok(());
        for src in srcs {
            r = self.ui_code(&src, (ev.kind == ml::KEY).then_some((ev.key, ev.keymod)));
            if r.is_err() {
                break;
            }
        }
        self.w.ui_film = was_film;
        r
    }

    /// `CustomInterface*` — только у текущего своего окна.
    fn custom_interface(&mut self, name: &str, a: &[Value]) -> Res {
        let short = if name == "CustomInterfaceSize" {
            "CustomInterfacePos"
        } else {
            name
        };
        let need = match name {
            "CustomInterfacePos" | "CustomInterfaceSize" => 3,
            "CustomInterfacePosZ" => 2,
            _ => 1,
        };
        let Some(f) = self.w.ui_forms.last_mut() else {
            return Err(format!("Error.Script {short} - no custom form"));
        };
        if a.len() < need {
            return Err(format!("Error.Script {short}"));
        }
        let path = txt(a.first());
        let Some(id) = f.tree.find(&path) else {
            let form = f.tree.name.clone();
            self.log(format!("окно {form}: нет элемента «{path}» ({name})"));
            return Err(match name {
                "CustomInterfaceText" | "CustomInterfaceImage" => {
                    format!("Error.Script {short} - object not found: {path}")
                }
                _ => format!("Error.Script {short} - object not found"),
            });
        };
        let n = &mut f.tree.nodes[id];
        match name {
            "CustomInterfaceState" => {
                let mut old = i32::from(n.active);
                if let Some(s) = a.get(1) {
                    let s = int(Some(s));
                    n.active = s > 0;
                    if n.is_button() {
                        let was = n.disable;
                        n.disable = s == 2;
                        if n.active {
                            old += i32::from(was);
                        }
                    }
                } else if n.is_button() && n.active {
                    old += i32::from(n.disable);
                }
                Ok(Value::Int(old))
            }
            "CustomInterfaceText" => {
                if !matches!(n.kind.as_str(), "Label" | "Edit") {
                    return Err(format!(
                        "Error.Script {short} - object is not a label or edit: {path}"
                    ));
                }
                let old = n.text.clone();
                if a.len() > 1 {
                    n.text = txt(a.get(1));
                }
                Ok(Value::Str(old))
            }
            "CustomInterfaceImage" => {
                let image = n.is_image();
                let old = if image {
                    n.image.clone()
                } else {
                    n.style.clone()
                };
                if a.len() > 1 {
                    let v = txt(a.get(1));
                    if let Some(st) = v.strip_prefix("Style:") {
                        n.style = st.to_string();
                    } else if image {
                        n.image = v;
                    } else {
                        return Err(format!(
                            "Error.Script {short} - object is not a image: {path}"
                        ));
                    }
                }
                Ok(Value::Str(old))
            }
            "CustomInterfacePos" => {
                n.pos = (int(a.get(1)), int(a.get(2)));
                Ok(Value::Empty)
            }
            "CustomInterfacePosZ" => {
                n.depth = Some(int(a.get(1)));
                Ok(Value::Empty)
            }
            _ => {
                n.size = (int(a.get(1)), int(a.get(2)));
                Ok(Value::Empty)
            }
        }
    }

    /// `SetFocus(форма, путь)`: у своего окна (форма пустая) — фокус ввода окна; штатный экран — без действия.
    fn set_focus(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err("Error.Script SetFocus".into());
        }
        // Штатный экран по имени, открыт он или нет: нет
        // экрана или элемента — исключение; каретку своих полей держит клиент.
        let form = txt(a.first());
        if !form.is_empty() {
            if self.w.cfg_main.is_empty() {
                return Ok(Value::Empty);
            }
            let tree = FormTree::build(&self.w.cfg_main, &self.w.cfg_lang, &form)
                .ok_or("Error.Script SetFocus - ML not found")?;
            return match tree.find(&txt(a.get(1))) {
                Some(_) => Ok(Value::Empty),
                None => Err("Error.Script SetFocus - Object not found".into()),
            };
        }
        let Some(f) = self.w.ui_forms.last_mut() else {
            return Ok(Value::Empty);
        };
        let Some(id) = f.tree.find(&txt(a.get(1))) else {
            return Err("Error.Script SetFocus - Object not found".into());
        };
        f.focus = Some(id);
        Ok(Value::Empty)
    }

    /// `ListBox(заголовок, массив [, dx, dy])` или `ListBox(заголовок, в1, в2, …)`: итог — номер варианта с 0,
    /// отказ — −1.
    fn list_box(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err("Error.Script ListBox".into());
        }
        let items = match &a[1] {
            Value::Array(v) => v.items().iter().map(|x| txt(Some(&x.value))).collect(),
            _ => a[1..].iter().map(|v| txt(Some(v))).collect(),
        };
        self.modal(Ask::List {
            title: txt(a.first()),
            items,
            dx: int(a.get(2)),
            dy: int(a.get(3)),
        })
    }

    /// `UICheckElement('', путь, запрос [, значение])` при открытом своём окне — по копии окна (как у клиента).
    fn own_check(&mut self, a: &[Value]) -> Res {
        let f = self.w.ui_forms.last_mut().expect("своё окно есть");
        let path = txt(a.get(1));
        let Some(id) = f.tree.find_dotted(&path) else {
            return Err(format!(
                "Error.Script UICheckElement - cant find {path} ({})",
                f.tree.name
            ));
        };
        let focus = f.focus == Some(id);
        let n = &mut f.tree.nodes[id];
        let button = n.is_button();
        let b = |x: bool| Value::Int(i32::from(x));
        let not_a = |w: &str| Err(format!("Error.Script UICheckElement - {path} is not a {w}"));
        let set = a.get(3);
        match txt(a.get(2)).as_str() {
            "IsActive" => Ok(b(n.active)),
            "PosX" => Ok(Value::Int(n.pos.0)),
            "PosY" => Ok(Value::Int(n.pos.1)),
            "SizeX" => Ok(Value::Int(n.size.0)),
            "SizeY" => Ok(Value::Int(n.size.1)),
            "IsDisable" | "IsDown" if !button => not_a("button"),
            "IsDisable" => Ok(b(n.disable)),
            "IsDown" => {
                let old = n.down;
                if let Some(v) = set {
                    n.down = int(Some(v)) != 0;
                }
                Ok(b(old))
            }
            "Text" if !matches!(n.kind.as_str(), "Label" | "Edit") => not_a("label or edit"),
            "Text" => {
                let old = n.text.clone();
                if let Some(v) = set.filter(|_| n.kind == "Edit") {
                    n.text = txt(Some(v));
                }
                Ok(Value::Str(old))
            }
            "Help" => {
                let old = n.help.clone();
                if let Some(v) = set {
                    n.help = txt(Some(v));
                }
                Ok(Value::Str(old))
            }
            "Image" => Ok(Value::Str(n.image.clone())),
            "IsFocused" => Ok(b(focus)),
            "CursorPos" if n.kind != "Edit" => not_a("edit"),
            "CursorPos" => Ok(Value::Int(n.text.chars().count() as i32)),
            "CurFrame" if !matches!(n.kind.as_str(), "GAI" | "GAIFile") => not_a("gai"),
            "CurFrame" => Ok(Value::Int(0)),
            // Картинка `v` в буфер (`'GI'` пятым — ресурс GI): клиент вписывает её в элемент с сохранением сторон.
            "Rescale" if n.kind != "GraphBuf" => not_a("graph buffer"),
            "Rescale" => {
                let v = set.map(|v| txt(Some(v))).unwrap_or_default();
                if v.trim().is_empty() {
                    return Err(
                        "Error.Script UICheckElement - Rescale option can not be used without image path".into(),
                    );
                }
                let gi = txt(a.get(4)).trim().eq_ignore_ascii_case("GI");
                n.image = if gi { format!("{v}|GI") } else { v };
                Ok(Value::Str(String::new()))
            }
            q => Err(format!(
                "Error.Script UICheckElement - query not recognized - {q}"
            )),
        }
    }

    /// Действие кнопки штатного экрана — у клиента; центр карты посреди суток — событием (мод AutoBot).
    pub(super) fn button_press(&mut self, a: &[Value]) -> Res {
        if self.w.modal.in_day()
            && (txt(a.first()), txt(a.get(1))) == ("StarMap".into(), "CenterShip".into())
        {
            self.ui_event(ScriptUi::CenterShip);
            return Ok(Value::Empty);
        }
        self.ui_ask("ButtonClick", a)
    }

    /// `ButtonClick` с третьим аргументом-строкой на штатном экране: пустая форма — верхний экран.
    fn button_click_code(&mut self, a: &[Value]) -> Res {
        let what = txt(a.get(2));
        if !matches!(what.as_str(), "ScriptCode" | "AllCode") {
            return Ok(Value::Empty);
        }
        let form = match txt(a.first()) {
            s if s.is_empty() => txt(Some(&self.current_form()?)),
            s => s,
        };
        if what == "ScriptCode" {
            return self.button_code(a, Some(&form));
        }
        // Действие закрыло экран с прерыванием кода — код нажатия не исполняется.
        self.button_press(a)?;
        if self.w.script_flow.stop {
            return Ok(Value::Empty);
        }
        // Кнопки, которой в описании экрана нет (её собрал клиент), кода не имеет.
        let coded = FormTree::build(&self.w.cfg_main, &self.w.cfg_lang, &form).is_some_and(|t| {
            (t.find_dotted(&txt(a.get(1)))).is_some_and(|id| t.nodes[id].is_button())
        });
        if coded {
            self.button_code(a, Some(&form))
        } else {
            Ok(Value::Empty)
        }
    }

    /// ScriptCode вызывает код из описания кнопки даже на другой форме. Сама форма не открывается.
    fn button_code(&mut self, a: &[Value], form: Option<&str>) -> Res {
        let named;
        let tree = if let Some(name) = form {
            named = FormTree::build(&self.w.cfg_main, &self.w.cfg_lang, name)
                .ok_or("Error.Script ButtonClick - ML not found")?;
            &named
        } else {
            &self.w.ui_forms.last().expect("своё окно есть").tree
        };
        let Some(id) = tree.find_dotted(&txt(a.get(1))) else {
            return Err("Error.Script ButtonClick - Object not found".into());
        };
        let n = &tree.nodes[id];
        if !n.is_button() {
            return Err("Error.Script ButtonClick - Object not a button".into());
        }
        // Экран, который код элементов не исполняет, не исполнит и этот.
        if matches!(txt(a.get(2)).as_str(), "ScriptCode" | "AllCode")
            && form.is_none_or(ml::runs_code)
        {
            if self.w.ui_click_depth >= FORM_DEPTH {
                return Err("Error.Script ButtonClick - recursion".into());
            }
            let src = n.code[usize::from(ml::PRESS)].clone();
            self.w.ui_click_depth += 1;
            let result = self.ui_code(&src, None);
            self.w.ui_click_depth -= 1;
            result?;
        }
        Ok(Value::Empty)
    }
}
