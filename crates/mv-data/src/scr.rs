//! Файл скрипта `.scr` — только раздел звёзд: имя звезды в скрипте и признак «защищать»
//! (миссия Келлера и бой звезды обходят защищённые звёзды; в сейв признак не пишется). Строки — UTF-16LE до нулевого
//! символа, без длины.

use crate::{Error, Result};

struct R<'a> {
    b: &'a [u8],
    at: usize,
}

impl R<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.b.len());
        let Some(end) = end else {
            return Err(Error::Other(format!(".scr: конец файла на {}", self.at)));
        };
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }

    fn skip(&mut self, n: usize) -> Result<()> {
        self.take(n).map(|_| ())
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn i32(&mut self) -> Result<i32> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn count(&mut self) -> Result<usize> {
        let n = self.i32()?;
        usize::try_from(n).map_err(|_| Error::Other(format!(".scr: число {n} на {}", self.at)))
    }

    /// Строка UTF-16LE до нулевого символа.
    fn wstr(&mut self) -> Result<String> {
        let mut units = Vec::new();
        loop {
            let u = self.u16()?;
            if u == 0 {
                break;
            }
            units.push(u);
        }
        Ok(String::from_utf16_lossy(&units))
    }

    /// Переменная раздела: имя, вид и значение (вложенные у вида 9 — без значения у вида 6).
    fn var(&mut self, nested: bool) -> Result<()> {
        self.wstr()?;
        match self.u8()? {
            1 | 2 => self.skip(4),
            3 => self.skip(8),
            4 => self.wstr().map(|_| ()),
            6 if !nested => self.wstr().map(|_| ()),
            9 => {
                for _ in 0..self.count()? {
                    self.var(true)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Звезда: имя и признак «защищать»; ограничения, планеты и требования к кораблям пропускаются.
    fn star(&mut self, version: u32) -> Result<(String, bool)> {
        let name = self.wstr()?;
        self.skip(4)?;
        if version < 7 {
            self.skip(1)?;
        }
        let _no_entry = self.u8()?;
        let protect = self.u8()? != 0;
        for _ in 0..self.count()? {
            self.skip(if version >= 7 { 13 } else { 29 })?;
        }
        for _ in 0..self.count()? {
            self.wstr()?;
            self.skip(16 + 8)?;
            self.wstr()?;
        }
        let old = version < 7;
        for _ in 0..self.count()? {
            self.skip(4 + 4 + 4 + 1)?;
            self.skip(20 + if old { 8 } else { 0 })?;
            self.skip(24 + if old { 8 } else { 0 })?;
            self.skip(8)?;
            self.wstr()?;
        }
        Ok((name, protect))
    }
}

/// Звёзды файла скрипта по порядку: имя и признак «защищать».
pub fn stars(bytes: &[u8]) -> Result<Vec<(String, bool)>> {
    let mut r = R { b: bytes, at: 0 };
    let version = r.i32()? as u32;
    let start = usize::from(r.u16()?);
    r.at = start;
    for _ in 0..r.count()? {
        r.var(false)?;
    }
    let _constellations = r.count()?;
    let n = r.count()?;
    (0..n).map(|_| r.star(version)).collect()
}

pub const WORLD_TEXT_BLOCKS: [&str; 41] = [
    "FormGov",
    "FormGalaxy",
    "Script",
    "GalaxyNews",
    "Items",
    "FormShip",
    "MicroModuls",
    "Tips",
    "FormRuins",
    // Сообщения итогов серий боссов `FormRuinsRC.Win.AddNews`.
    "FormRuinsRC",
    // Это отдельные корни, не дочерние узлы FormRuins, Rank или FormShip.
    "FormRuinsSB",
    "RankPirate",
    "FormSaveManager",
    "Month",
    "Constellations",
    "ShipType",
    "ShipCharacter",
    "ShipCharacterFemale",
    "Artefacts",
    "Rank",
    "Programms",
    "RuinName",
    "PlanetQuest",
    "Planet",
    "Talk",
    "ShipGreetings",
    "Asteroid",
    "Reward",
    "Quest",
    "PlanetCongratulations",
    "UselessItems",
    "HullType",
    "Relations",
    "Investment",
    "Illness",
    "ShipInfo",
    // Строки записей поиска инфоцентра: сектор, звезда, планета, цена.
    "FormInfo",
    // Подстановки описания планеты в записи поиска.
    "Race",
    "Economy",
    "Goverment",
    // Записка цен торговли «записать цены»: заголовок, колонки, «Да» / «Нет».
    "FormGS",
];

/// Тексты `Lang.dat` установки (язык `Install::lang`, с модами) под префиксами `prefixes` (`Script`, `FormRuins`):
/// путь → строка. Мир их не читает сам — их подкладывает загрузчик (`World::attach_texts`) для `CT` скриптов и
/// разговоров станций.
pub fn lang_texts(
    inst: &crate::Install,
    prefixes: &[&str],
) -> Result<std::collections::BTreeMap<String, String>> {
    let lang = inst
        .lang
        .as_deref()
        .ok_or_else(|| Error::Other("язык установки не найден — не знаю, где Lang.dat".into()))?;
    let tree = crate::cfg::load_layers(inst, &format!("{lang}\\Lang.dat"))?;
    Ok(lang_map(&tree, prefixes))
}

fn lang_map(
    tree: &crate::cfg::BlockPar,
    prefixes: &[&str],
) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    for pre in prefixes {
        out.extend(crate::cfg::flatten(tree, pre));
    }
    // При полном чтении с модами одноимённые корневые блоки получают
    // индексы (ShipType:0, ShipType:1). Путь без индекса, как в BlockPar::find,
    // означает первый блок. Сохраняем и исходные нумерованные пути.
    if prefixes.contains(&"") {
        let mut seen = std::collections::BTreeSet::new();
        for it in &tree.items {
            if it.value.as_block().is_some() && !seen.insert(&it.name) {
                out.extend(crate::cfg::flatten(tree, &it.name));
            }
        }
    }
    out
}

/// Блоки `Lang.dat` с кодами действий из данных: артефакты (`Artefacts.<вид>`,
/// `Artefacts.CustomArtefacts.<имя>`), бесполезные предметы (`UselessItems.<имя>`), сведения корабля
/// (`ShipInfo.AddInfo.CustomInfos.<вид>`). Путь блока → (код, `OnActCodeTypes`, `OnActStepTypes`). Код — значения
/// подблока `OnActCode` по порядку файла без разделителя, вложенный подблок — `{` + его склейка + `}`; пустой код — блока
/// нет.
pub fn act_blocks(
    inst: &crate::Install,
) -> Result<std::collections::BTreeMap<String, (String, String, String)>> {
    let lang = inst
        .lang
        .as_deref()
        .ok_or_else(|| Error::Other("язык установки не найден — не знаю, где Lang.dat".into()))?;
    let tree = crate::cfg::load_layers(inst, &format!("{lang}\\Lang.dat"))?;
    Ok(act_blocks_of(&tree))
}

/// [`act_blocks`] по готовому дереву.
pub fn act_blocks_of(
    tree: &crate::cfg::BlockPar,
) -> std::collections::BTreeMap<String, (String, String, String)> {
    use crate::cfg::Value;
    fn glue(b: &crate::cfg::BlockPar, out: &mut String) {
        for it in &b.items {
            match &it.value {
                Value::Param(v) => out.push_str(v),
                Value::Block(c) => {
                    out.push('{');
                    glue(c, out);
                    out.push('}');
                }
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    let mut add = |path: String, b: &crate::cfg::BlockPar| {
        let Some(code) = b.block("OnActCode") else {
            return;
        };
        let mut text = String::new();
        glue(code, &mut text);
        if text.trim().is_empty() {
            return;
        }
        let get = |k: &str| b.get(k).unwrap_or_default().to_string();
        out.insert(path, (text, get("OnActCodeTypes"), get("OnActStepTypes")));
    };
    for root in ["Artefacts", "UselessItems", "ShipInfo.AddInfo.CustomInfos"] {
        let Some(b) = tree.block(root) else {
            continue;
        };
        for it in &b.items {
            let Value::Block(c) = &it.value else {
                continue;
            };
            if root == "Artefacts" && it.name == "CustomArtefacts" {
                for jt in &c.items {
                    if let Value::Block(d) = &jt.value {
                        add(format!("Artefacts.CustomArtefacts.{}", jt.name), d);
                    }
                }
                continue;
            }
            add(format!("{root}.{}", it.name), c);
        }
    }
    out
}

/// Исходники всех скриптов установки (`DATA/Script/*.scr`, `scripts.pkg`, с модами): `Script.<имя>` → разобранный
/// файл (`mv_script::parse_scr`). Мир их не читает сам — их подкладывает загрузчик (`World::attach_scripts`).
pub fn script_files(
    inst: &crate::Install,
) -> Result<std::collections::BTreeMap<String, mv_script::ScrFile>> {
    script_files_with_mods(inst).map(|(files, _)| files)
}

/// Файлы и ключи дополнительных сценариев модов для первого подключения к старому сейву.
/// Замена существующего файла не создаёт нового шаблона.
pub fn script_files_with_mods(
    inst: &crate::Install,
) -> Result<(
    std::collections::BTreeMap<String, mv_script::ScrFile>,
    Vec<String>,
)> {
    script_sources(inst).map(|s| (s.files, s.extra))
}

/// Замены нужны при чтении старого сейва. Их прологи уже зарегистрированы.
#[derive(Default)]
pub struct ScriptSources {
    pub files: std::collections::BTreeMap<String, mv_script::ScrFile>,
    pub extra: Vec<String>,
    pub replaced: std::collections::BTreeSet<String>,
    /// Файлы, которые не прочитались: без них остальные скрипты работают.
    pub bad: Vec<BadScript>,
}

/// Негодный или отсутствующий файл скрипта.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadScript {
    /// Ключ скрипта `Script.<имя>`.
    pub key: String,
    pub path: String,
    pub why: String,
    /// Партии не хватает именно этого файла: на него указывает каталог скрипта из `Data.Script` — или каталог молчит, а
    /// годного файла у скрипта нет. Иначе файл лишний и игре не мешает.
    pub listed: bool,
}

impl ScriptSources {
    fn bad(&mut self, key: String, path: String, why: impl std::fmt::Display) -> &mut BadScript {
        // Файл мода из списка читается дважды: по папке и по каталогу.
        let same = |b: &BadScript| {
            b.key.eq_ignore_ascii_case(&key) && crate::vfs::key(&b.path) == crate::vfs::key(&path)
        };
        let i = self.bad.iter().position(same).unwrap_or(self.bad.len());
        if i == self.bad.len() {
            self.bad.push(BadScript {
                key,
                path,
                why: why.to_string(),
                listed: false,
            });
        }
        &mut self.bad[i]
    }

    /// Файл скрипта `key` — из пакетов игры: моды его не заменили.
    pub fn from_game(&self, key: &str) -> bool {
        let eq = |k: &String| k.eq_ignore_ascii_case(key);
        self.files.keys().any(eq) && !self.extra.iter().any(eq) && !self.replaced.iter().any(eq)
    }
}

/// Скрипты установки и включённых модов. Негодный файл пропускается и называется в [`ScriptSources::bad`]; у
/// заменённого негодным файлом мода остаётся скрипт игры. `Err` — не читаются пакеты и списки или повторено имя в
/// `Data.Script`.
pub fn script_sources(inst: &crate::Install) -> Result<ScriptSources> {
    let vfs = crate::Vfs::open_install(inst)?;
    let paths: Vec<String> = vfs
        .list("DATA/Script/")
        .filter(|p| p.to_lowercase().ends_with(".scr"))
        .map(str::to_string)
        .collect();
    let mut out = ScriptSources::default();
    for p in paths {
        let name = p.rsplit('/').next().unwrap_or(&p);
        let stem = &name[..name.len() - 4];
        let key = format!("Script.{stem}");
        match vfs_script(&vfs, &p) {
            Ok(f) => {
                out.files.insert(key, f);
            }
            Err(why) => {
                out.bad(key, p, why);
            }
        }
    }
    // Без модов каталог скриптов не читается: в пакетах игры лишних нет.
    for b in &mut out.bad {
        b.listed = true;
    }
    // Vfs::list перечисляет только пакеты. У модов SRU сценарии лежат отдельно
    // в DATA/Script самого мода. Порядок как у слоёв CFG.
    let mods = crate::ci_path(&inst.dir, "Mods");
    if inst.mods.is_empty() {
        read_mod_scripts(&mods, "Mods", &mut out)?;
    } else {
        for name in &inst.mods {
            if name
                .split(['/', '\\'])
                .any(|c| c == ".." || c.contains(':'))
            {
                continue;
            }
            read_mod_scripts(
                &crate::ci_path(&mods, name),
                &format!("Mods/{name}"),
                &mut out,
            )?;
        }
    }
    // Каталог указывает на действительный ресурс. Один и тот же файл мода
    // может называться на диске как штатный, но иметь другой ключ.
    if !inst.mods.is_empty() {
        let main = crate::cfg::load_layers(inst, "Main.dat")?;
        let cache = crate::cfg::load_cache_layers(inst)?;
        if let Some(block) = main.block("Data.Script") {
            catalog_scripts(block, |k| cache.get(k), |p| vfs_script(&vfs, p), &mut out).map_err(
                |e| match e {
                    Error::ScriptTwice { name, .. } => Error::ScriptTwice {
                        path: catalog_layer(inst, &name),
                        name,
                    },
                    e => e,
                },
            )?;
        }
    }
    out.extra.sort();
    Ok(out)
}

/// Скрипты `Data.Script` по каталогу (`path` — путь по ключу, `read` — чтение файла). Игра обращается только к файлу
/// каталога: другой негодный файл с тем же именем её не касается.
fn catalog_scripts<'a>(
    block: &crate::cfg::BlockPar,
    path: impl Fn(&str) -> Option<&'a str>,
    read: impl Fn(&str) -> std::result::Result<mv_script::ScrFile, String>,
    out: &mut ScriptSources,
) -> Result<()> {
    for b in &mut out.bad {
        b.listed = false;
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut keys = std::collections::BTreeSet::new();
    for (name, value) in block.params() {
        let Some((_, key)) = value.split_once(',') else {
            continue;
        };
        if !seen.insert(name) {
            return Err(Error::ScriptTwice {
                name: name.to_string(),
                path: String::new(),
            });
        }
        let key = key.trim();
        keys.insert(key.to_ascii_lowercase());
        let Some(path) = path(key) else { continue };
        let path = path.replace('\\', "/");
        if !path.to_ascii_lowercase().ends_with(".scr") {
            continue;
        }
        let changed =
            path.to_ascii_lowercase().starts_with("mods/") || key != format!("Script.{name}");
        if !changed && out.files.contains_key(key) {
            continue;
        }
        let f = match read(&path) {
            Ok(f) => f,
            Err(why) => {
                out.bad(key.to_string(), path, why).listed = true;
                continue;
            }
        };
        if out.files.insert(key.to_string(), f).is_none() {
            out.extra.push(key.to_string());
        } else if changed && !out.extra.iter().any(|k| k == key) {
            out.replaced.insert(key.to_string());
        }
    }
    // Каталог файла не называет, а годного нет нигде — скрипта в партии не будет.
    for b in out.bad.iter().filter(|b| b.listed) {
        keys.remove(&b.key.to_ascii_lowercase());
    }
    for k in out.files.keys() {
        keys.remove(&k.to_ascii_lowercase());
    }
    for b in &mut out.bad {
        b.listed |= keys.contains(&b.key.to_ascii_lowercase());
    }
    Ok(())
}

/// Файл настроек, чьи записи `Data.Script` с именем `name` действуют: мод заменяет одноимённые записи прежних слоёв
/// целиком ([`crate::cfg::BlockPar::merge`]), поэтому повтор — всегда внутри последнего слоя, где имя есть. Путь — от
/// папки игры (папка модов бывает перенесена).
fn catalog_layer(inst: &crate::Install, name: &str) -> String {
    let named = |p: &std::path::PathBuf| {
        crate::cfg::load_blockpar(p).is_ok_and(|t| {
            t.block("Data.Script")
                .is_some_and(|b| b.params().any(|(n, _)| n == name))
        })
    };
    let Some(p) = inst.cfg_layers("Main.dat").into_iter().rfind(named) else {
        return "CFG/Main.dat".into();
    };
    let mods = crate::ci_path(&inst.dir, "Mods");
    let (rel, pre) = match (p.strip_prefix(&mods), p.strip_prefix(&inst.dir)) {
        (Ok(r), _) => (r, "Mods/"),
        (_, Ok(r)) => (r, ""),
        _ => return "CFG/Main.dat".into(),
    };
    format!("{pre}{}", rel.display()).replace('\\', "/")
}

/// Скрипт из пакетов и папок установки; `Err` — почему не прочитан.
fn vfs_script(vfs: &crate::Vfs, path: &str) -> std::result::Result<mv_script::ScrFile, String> {
    let b = vfs.read(path).map_err(|e| e.to_string())?;
    mv_script::parse_scr(&b).map_err(|e| e.to_string())
}

/// Скрипты папки `root`; `rel` — она же от папки игры, как пишет пути каталог.
fn read_mod_scripts(root: &std::path::Path, rel: &str, out: &mut ScriptSources) -> Result<()> {
    let dir = crate::ci_path(root, "DATA/Script");
    if !dir.is_dir() {
        return Ok(());
    }
    let err = |source| Error::Io {
        path: dir.clone(),
        source,
    };
    let mut paths = std::fs::read_dir(&dir)
        .map_err(err)?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(err)?;
    paths.sort();
    for p in paths {
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("scr")) || !p.is_file() {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let key = format!("Script.{stem}");
        let f = std::fs::read(&p)
            .map_err(|e| e.to_string())
            .and_then(|b| mv_script::parse_scr(&b).map_err(|e| e.to_string()));
        let f = match f {
            Ok(f) => f,
            Err(why) => {
                let file = p.file_name().unwrap_or_default().to_string_lossy();
                out.bad(key, format!("{rel}/DATA/Script/{file}"), why);
                continue;
            }
        };
        let key = out
            .files
            .keys()
            .find(|s| s.eq_ignore_ascii_case(&key))
            .cloned()
            .unwrap_or(key);
        if out.files.insert(key.clone(), f).is_none() {
            out.extra.push(key);
        } else if !out.extra.contains(&key) {
            out.replaced.insert(key);
        }
    }
    Ok(())
}
