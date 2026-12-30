pub mod expr;
pub mod headless;
pub mod qmm;
pub mod rng;
pub mod run;

pub use qmm::{FormatError, Quest};
pub use rng::{QuestRng, TqRng, ZeroRng};
pub use run::{Action, Game};

/// Путь квестов в пакете.
pub const QUEST_DIR: &str = "Data/Quest/Rus/";

/// Чтение квестов из пакетов установки.
pub mod load {
    use super::QUEST_DIR;
    use mv_data::Vfs;

    fn certificate(
        lang: &std::collections::BTreeMap<String, String>,
        n: u32,
        bytes: &[u8],
    ) -> Option<bool> {
        const PREFIX: &str = "PlanetQuest.PlanetQuestLic.";
        if n < 10_000
            || !lang
                .range(PREFIX.to_owned()..)
                .next()?
                .0
                .starts_with(PREFIX)
        {
            return None;
        }
        Some(
            lang.get(&format!("{PREFIX}{n}"))
                .is_some_and(|s| s == &format!("{:x}", !mv_data::cfg::crc32(bytes))),
        )
    }

    /// Все `.qmm` пакетов: (имя без пути и расширения, байты) в порядке путей.
    pub fn all(vfs: &Vfs) -> mv_data::Result<Vec<(String, Vec<u8>)>> {
        all_with_paths(vfs, std::iter::empty())
    }

    /// Базовые QMM пакетов и пути из слитого PlanetQuest.PlanetQuest.
    /// Ключ сравнения общий со свободными файлами Vfs; исходное написание нужно на диске.
    pub fn all_with_paths<'a>(
        vfs: &'a Vfs,
        extra: impl Iterator<Item = &'a str>,
    ) -> mv_data::Result<Vec<(String, Vec<u8>)>> {
        let mut paths = std::collections::BTreeMap::new();
        for p in vfs.list(QUEST_DIR).chain(extra.map(str::trim)) {
            let key = mv_data::vfs::key(p);
            if key.ends_with(".qmm") {
                paths.entry(key).or_insert_with(|| p.to_owned());
            }
        }
        let mut out = Vec::with_capacity(paths.len());
        for p in paths.into_values() {
            let file = p.rsplit(['/', '\\']).next().unwrap_or(&p);
            let name = file[..file.len() - ".qmm".len()].to_owned();
            out.push((name, vfs.read(&p)?));
        }
        Ok(out)
    }

    /// Планетные квесты `PlanetQuest.PlanetQuest.<номер>` по текстам `Lang.dat` `lang` (ключи
    /// `PlanetQuest.PlanetQuest.*` и `PlanetQuest.ItemForPlanetQuest.*`): номер, имя файла, квест, предмет-доказательство
    /// (`none` — нет). Нечитаемый файл пропускается.
    pub fn planet_quests(
        vfs: &Vfs,
        lang: &std::collections::BTreeMap<String, String>,
    ) -> Vec<(u32, String, crate::Quest, Option<String>)> {
        let mut out = Vec::new();
        for (k, path) in lang.range("PlanetQuest.PlanetQuest.".to_string()..) {
            let Some(n) = k.strip_prefix("PlanetQuest.PlanetQuest.") else {
                break;
            };
            let Ok(n) = n.parse::<u32>() else {
                continue;
            };
            let Ok(bytes) = vfs.read(path.trim()) else {
                continue;
            };
            let Ok(q) = crate::Quest::parse(&bytes) else {
                continue;
            };
            let name = path
                .trim()
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(path)
                .split('.')
                .next()
                .unwrap_or("")
                .to_string();
            let item = lang
                .get(&format!("PlanetQuest.ItemForPlanetQuest.{n}"))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"));
            let mut q = q;
            q.certificate = certificate(lang, n, &bytes);
            out.push((n, name, q, item));
        }
        out
    }

    /// Квесты скриптов: ключи-имена блока `PlanetQuest.PlanetQuest` (не
    /// числа) — имя ключа, имя файла, квест. Нечитаемый файл пропускается.
    pub fn script_quests(
        vfs: &Vfs,
        lang: &std::collections::BTreeMap<String, String>,
    ) -> Vec<(String, String, crate::Quest)> {
        let mut out = Vec::new();
        for (k, path) in lang.range("PlanetQuest.PlanetQuest.".to_string()..) {
            let Some(key) = k.strip_prefix("PlanetQuest.PlanetQuest.") else {
                break;
            };
            if key.is_empty() || key.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let Ok(bytes) = vfs.read(path.trim()) else {
                continue;
            };
            let Ok(q) = crate::Quest::parse(&bytes) else {
                continue;
            };
            let name = path
                .trim()
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(path)
                .split('.')
                .next()
                .unwrap_or("")
                .to_string();
            out.push((key.to_string(), name, q));
        }
        out
    }

    /// Квест по имени файла (`Amnesia`, регистр не важен).
    pub fn one(vfs: &Vfs, name: &str) -> mv_data::Result<Vec<u8>> {
        vfs.read(&format!("{QUEST_DIR}{name}.qmm"))
    }
}
