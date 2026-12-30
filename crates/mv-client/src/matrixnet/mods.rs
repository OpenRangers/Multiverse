//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.

use super::modrules::{self, ModCard};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Мод каталога: на диске (карточка или конфиги; только вид) и в библиотеке сервера (её строка `LIBMOD`).
#[derive(Clone, Debug, Default)]
pub struct ModEntry {
    /// `Раздел\Мод`.
    pub name: String,
    pub card: ModCard,
    pub local: bool,
    /// Папка есть, но загрузка мода брошена на середине: не «на диске», строка «ДОКАЧАТЬ».
    pub partial: bool,
    pub local_skin: bool,
    pub lib: bool,
    pub lib_skin: bool,
    /// Строка `LIBMOD`: по ней хранится список файлов мода (части 5б–5в).
    pub lib_line: String,
    pub lib_bytes: i64,
    pub lib_files: i32,
}

impl ModEntry {
    pub fn skin(&self) -> bool {
        if self.local {
            self.local_skin
        } else {
            self.lib_skin
        }
    }
}

/// Каталог модов комплекта и выбор игрока.
#[derive(Default)]
pub struct Mods {
    /// Корень комплекта MatrixNet.
    pub root: PathBuf,
    cat: BTreeMap<String, ModEntry>,
    /// Отпечатки модов на диске и наборов — до нового просмотра диска.
    prints: RefCell<BTreeMap<String, String>>,
    fps: RefCell<BTreeMap<String, String>>,
    /// Выбор игрока, в порядке набора.
    pub picked: Vec<String>,
    /// Набор боя комнаты, принятый на эту комнату (имя → отпечаток), `None` — свой.
    pub room: Option<Vec<(String, String)>>,
}

/// Ключ каталога: имя без регистра.
fn key(name: &str) -> String {
    modrules::lower(&modrules::local(name))
}

fn has(l: &[String], n: &str) -> bool {
    l.iter().any(|x| x.eq_ignore_ascii_case(n))
}

impl Mods {
    /// Каталог комплекта `root` с выбором `picks`.
    pub fn open(root: &Path, picks: &str) -> Self {
        let mut m = Self {
            root: root.to_path_buf(),
            ..Self::default()
        };
        m.scan_local();
        m.picked = m.ordered(&Self::picks_from(picks));
        m
    }

    /// Выбор из строки настроек: имена по правилам, каждое раз.
    pub fn picks_from(csv: &str) -> Vec<String> {
        let mut l: Vec<String> = vec![];
        for s in csv.split(',') {
            let n = modrules::local(s.trim());
            if !n.is_empty() && modrules::name_safe(&n) && !has(&l, &n) {
                l.push(n);
            }
        }
        l
    }

    pub fn scan_local(&mut self) {
        for e in self.cat.values_mut() {
            e.local = false;
            e.partial = false;
        }
        self.prints.borrow_mut().clear();
        self.fps.borrow_mut().clear();
        let Ok(secs) = std::fs::read_dir(self.root.join("Mods")) else {
            return;
        };
        for sec in secs.flatten().filter(|e| e.path().is_dir()) {
            let Ok(dirs) = std::fs::read_dir(sec.path()) else {
                continue;
            };
            for d in dirs.flatten().filter(|e| e.path().is_dir()) {
                let name = format!(
                    "{}\\{}",
                    sec.file_name().to_string_lossy(),
                    d.file_name().to_string_lossy()
                );
                if !modrules::name_safe(&name) {
                    continue;
                }
                let dir = d.path();
                let card = dir.join("ModuleInfo.txt");
                if !card.is_file() && !dir.join("CFG").is_dir() {
                    continue;
                }
                let info = std::fs::read(&card).ok();
                let skin = modrules::is_skin_dir(&dir);
                let partial = super::modlib::unfinished(&self.root, &name);
                let e = self.mod_of(&name);
                e.partial = partial;
                if partial {
                    continue;
                }
                e.local = true;
                if info.is_some() || e.card.title.is_empty() {
                    e.card = modrules::card(info.as_deref(), &name);
                }
                e.local_skin = skin;
            }
        }
    }

    /// Мод каталога (нет — заводится с карточкой по имени).
    pub fn mod_of(&mut self, name: &str) -> &mut ModEntry {
        let n = modrules::local(name);
        self.cat.entry(key(&n)).or_insert_with(|| ModEntry {
            card: modrules::card(None, &n),
            name: n,
            ..ModEntry::default()
        })
    }

    /// Моды сервера уходят из каталога (новый список).
    pub fn lib_clear(&mut self) {
        for e in self.cat.values_mut() {
            e.lib = false;
        }
    }

    /// Мод из списка сервера (`LIBMOD`): в каталог; карточка — его, если мода нет на диске.
    pub fn lib_set(&mut self, r: &ModEntry) {
        let e = self.mod_of(&r.name);
        e.lib = true;
        e.lib_skin = r.lib_skin;
        e.lib_bytes = r.lib_bytes;
        e.lib_files = r.lib_files;
        e.lib_line = r.lib_line.clone();
        if !e.local {
            e.card = r.card.clone();
        }
    }

    pub fn entry(&self, name: &str) -> Option<&ModEntry> {
        self.cat.get(&key(name))
    }

    pub fn card_of(&self, name: &str) -> Option<ModCard> {
        self.entry(name).map(|e| e.card.clone())
    }

    /// Название мода: из карточки, иначе имя.
    pub fn title(&self, name: &str) -> String {
        self.entry(name)
            .map(|e| e.card.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| name.to_string())
    }

    fn local_here(&self, name: &str) -> bool {
        self.entry(name).is_some_and(|e| e.local)
    }

    /// Порядок набора по карточкам каталога.
    pub fn ordered(&self, l: &[String]) -> Vec<String> {
        modrules::order(l, &|m| self.card_of(m))
    }

    /// Отпечаток мода на диске (нет на диске — пусто), раз за просмотр.
    pub fn print(&self, name: &str) -> String {
        let k = key(name);
        if let Some(p) = self.prints.borrow().get(&k) {
            return p.clone();
        }
        let p = if self.local_here(name) {
            modrules::print(&self.root, name)
        } else {
            String::new()
        };
        self.prints.borrow_mut().insert(k, p.clone());
        p
    }

    /// Мод и то, от чего он зависит, по известным карточкам (`ModWithDeps`).
    pub fn with_deps(&self, name: &str, into: &mut Vec<String>) {
        if has(into, name) {
            return;
        }
        into.push(modrules::local(name));
        let Some(c) = self.card_of(name) else {
            return;
        };
        for dep in &c.deps {
            let found: Vec<String> = self
                .cat
                .values()
                .filter(|e| (e.local || e.lib) && modrules::same_mod(&e.name, dep))
                .map(|e| e.name.clone())
                .collect();
            for n in found {
                self.with_deps(&n, into);
            }
        }
    }

    /// Чего моду (и ему самому) не хватает на диске из того, что известно (`ModsLacking`).
    pub fn lacking(&self, name: &str) -> Vec<String> {
        let mut l = vec![];
        self.with_deps(name, &mut l);
        l.retain(|n| !self.local_here(n));
        l
    }

    /// Набор боя: комнаты, когда она его дала, иначе свой выбор, который на диске и со всеми зависимостями
    /// (`BattleMods`).
    pub fn battle(&self) -> Vec<String> {
        if let Some(r) = &self.room {
            return r.iter().map(|(n, _)| n.clone()).collect();
        }
        let mut l = vec![];
        for n in &self.picked {
            if self
                .entry(n)
                .is_some_and(|e| e.local && !e.local_skin && self.lacking(n).is_empty())
            {
                self.with_deps(n, &mut l);
            }
        }
        self.ordered(&l)
    }

    /// Скины игрока: включённые моды вида, которые на диске и не в наборе боя (`SkinMods`).
    pub fn skins(&self) -> Vec<String> {
        let battle = self.battle();
        let l: Vec<String> = self
            .picked
            .iter()
            .filter(|n| self.entry(n).is_some_and(|e| e.local && e.local_skin) && !has(&battle, n))
            .cloned()
            .collect();
        self.ordered(&l)
    }

    pub fn wire(&self, mods: &[String]) -> String {
        mods.iter()
            .map(|n| format!("{}@{}", modrules::wire(n), self.print(n)))
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Отпечаток набора: его часть штампа от начального числа FNV (`ModsFp`); без модов — пусто.
    pub fn fp(&self, mods: &[String]) -> String {
        if mods.is_empty() {
            return String::new();
        }
        let k = self.wire(mods);
        if let Some(f) = self.fps.borrow().get(&k) {
            return f.clone();
        }
        let f = format!("{:08X}", modrules::fold(modrules::FNV0, &self.root, mods));
        self.fps.borrow_mut().insert(k, f.clone());
        f
    }

    pub fn mods_line(&self) -> String {
        let b = self.battle();
        format!("MODS|{}|{}", self.fp(&b), self.wire(&b))
    }

    pub fn engine_stamp(&self, exe: &str) -> String {
        let b = self.battle();
        if b.is_empty() || exe.is_empty() {
            return exe.to_string();
        }
        modrules::stamp_with(exe, &self.root, &b)
    }

    /// Ключи движка (`ModsArg`): набор боя (`-` — ни одного) и скины; запись берёт моды боя из своей шапки.
    pub fn engine_args(&self, replay: bool) -> Vec<String> {
        let mut a = vec![];
        if !replay {
            let b = self.battle();
            a.push("-mods".into());
            a.push(if b.is_empty() {
                "-".into()
            } else {
                b.join(",")
            });
        }
        let s = self.skins();
        if !s.is_empty() {
            a.push("-skins".into());
            a.push(s.join(","));
        }
        a
    }

    /// Все известные моды (на диске или в библиотеке) в порядке набора; `battle_only` — без скинов.
    pub fn names(&self, battle_only: bool) -> Vec<String> {
        let l: Vec<String> = self
            .cat
            .values()
            .filter(|e| (e.local || e.lib) && !(battle_only && e.skin()))
            .map(|e| e.name.clone())
            .collect();
        self.ordered(&l)
    }

    /// Включить мод с тем, что ему нужно (и выключить соперников по `Conflict=`), или выключить с теми, кому он
    /// нужен (`ModsToggle`).
    pub fn toggle(&self, edit: &mut Vec<String>, name: &str, on: bool) {
        if on {
            let mut add = vec![];
            self.with_deps(name, &mut add);
            for a in add {
                if !has(edit, &a) {
                    edit.push(a);
                }
            }
            let c = self.card_of(name);
            edit.retain(|x| {
                let mine = c
                    .as_ref()
                    .is_some_and(|c| c.conflicts.iter().any(|k| modrules::same_mod(x, k)));
                let theirs = self
                    .card_of(x)
                    .is_some_and(|xc| xc.conflicts.iter().any(|k| modrules::same_mod(name, k)));
                !(mine || theirs)
            });
        } else {
            edit.retain(|x| !x.eq_ignore_ascii_case(name));
            loop {
                let drop = edit.iter().position(|x| {
                    self.card_of(x).is_some_and(|xc| {
                        xc.deps.iter().any(|dep| {
                            modrules::same_mod(name, dep)
                                && !edit.iter().any(|y| modrules::same_mod(y, dep))
                        })
                    })
                });
                match drop {
                    Some(i) => {
                        edit.remove(i);
                    }
                    None => break,
                }
            }
        }
    }

    /// Подсказка мода (`ModHint`): название и вид, описание, что нужно, где лежит, что меняет.
    pub fn hint(&self, name: &str) -> String {
        let Some(e) = self.entry(name) else {
            return name.to_string();
        };
        let mut s = format!(
            "{} ({})\n{}",
            e.card.title,
            if e.skin() { "вид" } else { "бой" },
            if e.card.desc.is_empty() {
                "Без описания"
            } else {
                &e.card.desc
            }
        );
        if !e.card.deps.is_empty() {
            s.push_str(&format!("\nНужен {}", e.card.deps.join(", ")));
        }
        if e.local {
            s.push_str("\nЕсть на диске");
        } else if e.partial {
            s.push_str(&format!(
                "\nСкачан не до конца, всего {}: докачайте, чтобы включить",
                size_words(e.lib_bytes)
            ));
        } else {
            s.push_str(&format!(
                "\nНа сервере, {}, файлов {}: скачайте, чтобы включить",
                size_words(e.lib_bytes),
                e.lib_files
            ));
        }
        s.push_str(if e.skin() {
            "\nВид меняет только ваше оформление"
        } else {
            "\nБой меняет правила: в комнате у всех набор хозяина"
        });
        // Откуда мод: моды библиотеки сервера и сборки SRU.
        if e.lib || mv_data::modinfo::from_sru(&e.name) {
            s.push_str("\n\n");
            s.push_str(&mv_data::modinfo::sources_text());
        }
        s
    }
}

/// Набор из строки `STATE`: имена и отпечатки; не по правилам — `None` (`ParseModsWire`).
pub fn parse_wire(wire: &str) -> Option<Vec<(String, String)>> {
    if wire.is_empty() {
        return Some(vec![]);
    }
    wire.split(',')
        .map(|it| {
            let at = it.find('@').filter(|&a| a > 0)?;
            modrules::name_safe(&it[..at])
                .then(|| (modrules::local(&it[..at]), it[at + 1..].to_string()))
        })
        .collect()
}

/// Размер словами (`ModSize`): малый мод — в килобайтах.
pub fn size_words(bytes: i64) -> String {
    if bytes < 1 << 20 {
        format!("{} КБ", ((bytes + 1023) / 1024).max(1))
    } else {
        format!("{:.1} МБ", bytes as f64 / f64::from(1 << 20))
    }
}
