use super::kit::{self, Settings};
use super::lobby::Lobby;
use super::mods::{self, Mods};
use super::wire;
use std::path::{Path, PathBuf};

/// Группа «Планетарные бои»: комплект, каталог, выбор игрока и соединение с библиотекой сервера.
pub struct BattleMods {
    /// Корень комплекта MatrixNet (`None` — не найден).
    pub root: Option<PathBuf>,
    /// Каталог без соединения: моды на диске.
    own: Mods,
    /// Выбор в окне и при открытии.
    pub edit: Vec<String>,
    start: Vec<String>,
    /// Сервер боёв `хост:порт`.
    pub server: String,
    lobby: Option<Lobby>,
    /// Соединение было (повторно не открывается) и почему кончилось.
    tried: bool,
    pub gone: Option<String>,
    /// Весть о загрузке или ошибке — строкой группы.
    pub note: String,
    seen: (u32, Option<(i64, i64)>),
}

impl BattleMods {
    /// Комплект — сохранённая папка экрана боёв, иначе первый найденный (рядом с игрой `game` и в известных местах).
    pub fn open(game: Option<&Path>) -> Self {
        let set = Settings::load();
        let saved = (!set.kit.is_empty()).then(|| PathBuf::from(&set.kit));
        let root = kit::candidates(saved.as_deref(), game).into_iter().next();
        let mut group = Self::with_root(root, &set.mods, kit::server());
        group.note = set.read_error.unwrap_or_default();
        group
    }

    /// Группа над комплектом `root` с выбором `picks`, сервер — `server`.
    pub fn with_root(root: Option<PathBuf>, picks: &str, server: String) -> Self {
        let own = root
            .as_deref()
            .map(|r| Mods::open(r, picks))
            .unwrap_or_default();
        let edit = own.picked.clone();
        Self {
            root,
            own,
            start: edit.clone(),
            edit,
            server,
            lobby: None,
            tried: false,
            gone: None,
            note: String::new(),
            seen: (0, None),
        }
    }

    /// Каталог: у соединения — его (там и моды сервера), иначе моды на диске.
    pub fn cat(&self) -> &Mods {
        self.lobby.as_ref().map_or(&self.own, |l| &l.mods)
    }

    /// Строки группы по порядку набора: моды на диске и в библиотеке сервера, бой и вид.
    pub fn names(&self) -> Vec<String> {
        self.cat().names(false)
    }

    pub fn on(&self, name: &str) -> bool {
        self.edit.iter().any(|x| x.eq_ignore_ascii_case(name))
    }

    /// Включить или выключить мод на диске (с зависимостями и соперниками, `ModsToggle`).
    pub fn toggle(&mut self, name: &str) {
        if !self.cat().entry(name).is_some_and(|e| e.local) {
            return;
        }
        let on = !self.on(name);
        let mut e = std::mem::take(&mut self.edit);
        self.cat().toggle(&mut e, name, on);
        self.edit = e;
    }

    /// Нужно ли включённому моду то, чего нет на диске (бой без этого мода не возьмёт).
    pub fn lacking(&self, name: &str) -> Vec<String> {
        if !self.on(name) {
            return vec![];
        }
        self.cat().lacking(name)
    }

    /// Соединение с библиотекой сервера — один раз за окно (комплект найден).
    pub fn connect(&mut self) {
        self.auto_connect(Self::connect_live);
    }

    /// Открытие окна в тестах не подключается к серверу игрока. Сетевая проверка
    /// вызывает connect_live явно с отдельным профилем.
    fn auto_connect(&mut self, connect: impl FnOnce(&mut Self)) {
        if !cfg!(test) {
            connect(self);
        }
    }

    pub(crate) fn connect_live(&mut self) {
        if self.tried {
            return;
        }
        self.tried = true;
        let Some(root) = self.root.clone() else {
            return;
        };
        let Some((host, port)) = wire::server_addr(&self.server) else {
            self.gone = Some(format!("адрес «{}» не разобран", self.server));
            return;
        };
        let stamp = kit::Kit::open(&root).map(|k| k.stamp).unwrap_or_default();
        let picks = self.edit.join(",");
        let l = Lobby::server_mods(
            &crate::profile::name(),
            &stamp,
            Mods::open(&root, &picks),
            &host,
            port,
        );
        println!("моды боёв: библиотека сервера {host}:{port}");
        self.lobby = Some(l);
    }

    /// Кадр: обмен с сервером. `true` — строки группы сменились (список, загрузка, связь).
    pub fn pump(&mut self) -> bool {
        let Some(l) = self.lobby.as_mut() else {
            return false;
        };
        if self.gone.is_some() {
            return false;
        }
        l.pump();
        if let Some(n) = l.notices.pop() {
            l.notices.clear();
            self.note = n;
        }
        // Вести лобби о загрузках модов (сколько модов на сервере — уже в строке о сервере).
        if ["Мод «", "Мод не", "Моды из настроек", "Скачиваем"]
            .iter()
            .any(|p| l.status.starts_with(p))
        {
            self.note.clone_from(&l.status);
        }
        if let Some(why) = l.gone.take() {
            l.close();
            println!("моды боёв: {why}");
            self.gone = Some(why);
            return true;
        }
        let prog = l.modlib.progress().map(|(got, total, _)| {
            // Ход — по процентам: строки не пересобираются на каждый кусок.
            (got * 100 / total.max(1), total)
        });
        let seen = (l.rev, prog);
        let changed = seen != self.seen;
        self.seen = seen;
        changed
    }

    /// Скачать мод из библиотеки сервера.
    pub fn download(&mut self, name: &str) -> Result<(), String> {
        let l = match (self.lobby.as_mut(), &self.gone) {
            (Some(l), None) => l,
            _ => return Err("Нет связи с сервером боёв: мод не скачать.".into()),
        };
        l.mod_download(name)?;
        self.note = format!("Скачивается мод «{}»...", l.mods.title(name));
        Ok(())
    }

    /// Мод в пути: доля пришедшего в процентах (`None` — не качается).
    pub fn progress(&self, name: &str) -> Option<i64> {
        let l = self.lobby.as_ref()?;
        if !l.modlib.busy(name) {
            return None;
        }
        Some(
            l.modlib
                .progress()
                .filter(|p| p.1 > 0)
                .map_or(0, |(got, total, _)| (got * 100 / total).clamp(0, 100)),
        )
    }

    /// Можно ли сейчас качать (список библиотеки пришёл, связь есть).
    pub fn can_download(&self) -> bool {
        self.gone.is_none() && self.lobby.as_ref().is_some_and(|l| l.modlib.listed)
    }

    /// Строка о сервере: подключение, библиотека, связь.
    pub fn server_line(&self) -> String {
        let s = &self.server;
        if let Some(why) = &self.gone {
            return format!(
                "Библиотека модов сервера {s}: нет связи ({why}). Видны моды на диске."
            );
        }
        match &self.lobby {
            None => {
                format!("Библиотека модов сервера {s}: подключится, когда откроется эта группа.")
            }
            Some(l) if !l.connected => format!("Библиотека модов сервера {s}: подключение..."),
            Some(l) if !l.modlib.server => {
                format!("Сервер {s} без библиотеки модов: видны моды на диске.")
            }
            Some(l) if !l.modlib.listed => format!("Библиотека модов сервера {s}: список модов..."),
            Some(l) => {
                let n = l
                    .mods
                    .names(false)
                    .iter()
                    .filter(|n| l.mods.entry(n).is_some_and(|e| e.lib))
                    .count();
                format!(
                    "Библиотека модов сервера {s}: модов {n}; нескачанный качается строкой «СКАЧАТЬ»."
                )
            }
        }
    }

    /// Выбор сменился.
    pub fn changed(&self) -> bool {
        let c = self.cat();
        c.ordered(&self.edit) != c.ordered(&self.start)
    }

    /// «Применить» окна: выбор — в настройки боёв, если сменился.
    pub fn save(&self) -> Result<(), String> {
        if !self.changed() {
            return Ok(());
        }
        let mut s = Settings::load();
        s.mods = self.cat().ordered(&self.edit).join(",");
        println!("моды боёв: выбор «{}»", s.mods);
        s.save()
    }

    /// Подпись размера мода библиотеки.
    pub fn size(&self, name: &str) -> String {
        mods::size_words(self.cat().entry(name).map_or(0, |e| e.lib_bytes))
    }
}

impl Drop for BattleMods {
    fn drop(&mut self) {
        if let Some(l) = self.lobby.as_mut() {
            l.close();
        }
    }
}
