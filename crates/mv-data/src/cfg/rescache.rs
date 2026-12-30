//! Формат B: каталог ресурсов `CacheData.dat` — «ключ ресурса → относительный путь файла».
//!
//! Узел — список записей «файл» и «подкаталог», имена по возрастанию в той же сортировке, что у формата A, без
//! дубликатов. Байта «упорядочен» и полей групп нет.

use super::bin::{Reader, bad, cmp_utf16, put_i32, put_str};
use super::blockpar::{BlockPar, Value};
use crate::Result;
use std::fmt::Write as _;

/// Вид записи «файл».
pub const KIND_FILE: u8 = 1;
/// Вид записи «подкаталог».
pub const KIND_DIR: u8 = 2;

const MAX_DEPTH: usize = 256;

/// Узел каталога; корень файла — тоже узел.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResCache {
    /// Записи по возрастанию имени (как в файле; поиск — двоичный).
    pub items: Vec<ResItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResItem {
    pub name: String,
    pub value: ResValue,
}

/// Путь к файлу (как в данных: `data\Star\star03.gi`, регистр произвольный) или подкаталог.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResValue {
    File(String),
    Dir(ResCache),
}

impl ResValue {
    pub fn kind(&self) -> u8 {
        match self {
            ResValue::File(_) => KIND_FILE,
            ResValue::Dir(_) => KIND_DIR,
        }
    }
}

fn read_node(r: &mut Reader, depth: usize) -> Result<ResCache> {
    if depth > MAX_DEPTH {
        return Err(bad(format!(
            "формат B, позиция {}: вложенность больше {MAX_DEPTH}",
            r.pos()
        )));
    }
    let n = r.count()?;
    let mut items = Vec::with_capacity(n.min(r.remaining() / 3));
    for _ in 0..n {
        let at = r.pos();
        let kind = r.u8()?;
        let name = r.string()?;
        let value = match kind {
            KIND_FILE => ResValue::File(r.string()?),
            KIND_DIR => ResValue::Dir(read_node(r, depth + 1)?),
            // Игра считает подкаталогом любой вид, кроме 1; в данных только 1 и 2.
            k => {
                return Err(bad(format!(
                    "формат B, позиция {at}: неизвестный вид записи {k} у «{name}»"
                )));
            }
        };
        items.push(ResItem { name, value });
    }
    Ok(ResCache { items })
}

/// Каталог из блока формата A: параметр — запись-файл, блок — подкаталог. Повтор имени — первое вхождение.
fn from_block(b: &BlockPar) -> ResCache {
    let mut out = ResCache::default();
    for it in &b.items {
        let value = match &it.value {
            Value::Param(v) => ResValue::File(v.clone()),
            Value::Block(c) => ResValue::Dir(from_block(c)),
        };
        out.insert_absent(ResItem {
            name: it.name.clone(),
            value,
        });
    }
    out
}

/// Найденное по ключу: путь файла или узел.
enum Hit<'a> {
    File(&'a str),
    Dir(&'a ResCache),
}

impl ResCache {
    /// Разбор груза. Буфер обязан израсходоваться до конца.
    pub fn parse(payload: &[u8]) -> Result<Self> {
        let mut r = Reader::new(payload);
        let c = read_node(&mut r, 1)?;
        if r.remaining() != 0 {
            return Err(bad(format!(
                "формат B: после каталога лишние {} байт с позиции {}",
                r.remaining(),
                r.pos()
            )));
        }
        Ok(c)
    }

    /// Груз в формате файла (записи в нынешнем порядке).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![];
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut Vec<u8>) {
        put_i32(out, self.items.len() as i32);
        for it in &self.items {
            out.push(it.value.kind());
            put_str(out, &it.name);
            match &it.value {
                ResValue::File(p) => put_str(out, p),
                ResValue::Dir(d) => d.write(out),
            }
        }
    }

    /// Запись узла с именем `name` — двоичный поиск, с учётом регистра.
    pub fn child(&self, name: &str) -> Option<&ResItem> {
        self.items
            .binary_search_by(|it| cmp_utf16(&it.name, name))
            .ok()
            .map(|i| &self.items[i])
    }

    /// Ключ делится на компоненты по `.`, `/`, `\`, суффикса `:N` нет; промежуточные компоненты — подкаталоги; ключ,
    /// кончающийся разделителем (и пустой ключ), даёт последний найденный узел.
    fn lookup(&self, key: &str) -> Option<Hit<'_>> {
        let mut cur = self;
        let mut comps = key.split(['.', '/', '\\']).peekable();
        while let Some(c) = comps.next() {
            let last = comps.peek().is_none();
            if last && c.is_empty() {
                return Some(Hit::Dir(cur));
            }
            match &cur.child(c)?.value {
                ResValue::File(p) if last => return Some(Hit::File(p)),
                ResValue::File(_) => return None,
                ResValue::Dir(d) if last => return Some(Hit::Dir(d)),
                ResValue::Dir(d) => cur = d,
            }
        }
        None
    }

    /// Путь файла по ключу ресурса: `Bm.Star.03` → `data\Star\star03.gi`.
    pub fn get(&self, key: &str) -> Option<&str> {
        match self.lookup(key)? {
            Hit::File(p) => Some(p),
            Hit::Dir(_) => None,
        }
    }

    /// Подкаталог по ключу (`Bm.Star`).
    pub fn dir(&self, key: &str) -> Option<&ResCache> {
        match self.lookup(key)? {
            Hit::Dir(d) => Some(d),
            Hit::File(_) => None,
        }
    }

    /// Все записи-файлы дерева: (ключ через точку, путь) — в порядке каталога.
    pub fn files(&self) -> Vec<(String, &str)> {
        let mut out = vec![];
        self.collect_files("", &mut out);
        out
    }

    fn collect_files<'a>(&'a self, prefix: &str, out: &mut Vec<(String, &'a str)>) {
        for it in &self.items {
            let key = if prefix.is_empty() {
                it.name.clone()
            } else {
                format!("{prefix}.{}", it.name)
            };
            match &it.value {
                ResValue::File(p) => out.push((key, p)),
                ResValue::Dir(d) => d.collect_files(&key, out),
            }
        }
    }

    /// Число записей-файлов и подкаталогов во всём дереве (без корня).
    pub fn counts(&self) -> (usize, usize) {
        let (mut files, mut dirs) = (0, 0);
        for it in &self.items {
            match &it.value {
                ResValue::File(_) => files += 1,
                ResValue::Dir(d) => {
                    let (f, s) = d.counts();
                    files += f;
                    dirs += 1 + s;
                }
            }
        }
        (files, dirs)
    }

    /// Имена каждого узла строго возрастают — во всём дереве. Разбор этого не проверяет: игра доверяет порядку.
    pub fn is_well_ordered(&self) -> bool {
        self.items
            .windows(2)
            .all(|w| cmp_utf16(&w[0].name, &w[1].name).is_lt())
            && self.items.iter().all(|it| match &it.value {
                ResValue::Dir(d) => d.is_well_ordered(),
                ResValue::File(_) => true,
            })
    }

    /// Вставка на место по сортировке, если имени ещё нет; `false` — имя уже есть, узел не тронут.
    pub fn insert_absent(&mut self, item: ResItem) -> bool {
        match self
            .items
            .binary_search_by(|it| cmp_utf16(&it.name, &item.name))
        {
            Ok(_) => false,
            Err(i) => {
                self.items.insert(i, item);
                true
            }
        }
    }

    /// Наложение CacheData мода: совпадающие файлы заменяются, подкаталоги сливаются, при несовпадении вида
    /// запись пропускается, новые имена вставляются по сортировке.
    pub fn merge(&mut self, overlay: ResCache) {
        for it in overlay.items {
            match self
                .items
                .binary_search_by(|x| cmp_utf16(&x.name, &it.name))
            {
                Ok(i) => match (&mut self.items[i].value, it.value) {
                    (ResValue::File(p), ResValue::File(q)) => *p = q,
                    (ResValue::Dir(d), ResValue::Dir(o)) => d.merge(o),
                    _ => {}
                },
                Err(i) => self.items.insert(i, it),
            }
        }
    }

    /// Дополнение из `Lang.dat`: дочерние записи блока `PlanetQuest` уходят в корень каталога, только
    /// отсутствующие имена; параметр — запись-файл, блок — подкаталог. После этого `PlanetQuest.0` →
    /// `data\Quest\Rus\Amnesia.qmm`. Нет блока — ничего не делается. Возвращает число добавленных корней.
    pub fn add_planet_quest(&mut self, lang: &BlockPar) -> usize {
        let Some(pq) = lang.block("PlanetQuest") else {
            return 0;
        };
        let mut added = 0;
        for it in &pq.items {
            let value = match &it.value {
                Value::Param(v) => ResValue::File(v.clone()),
                Value::Block(c) => ResValue::Dir(from_block(c)),
            };
            added += usize::from(self.insert_absent(ResItem {
                name: it.name.clone(),
                value,
            }));
        }
        added
    }
}

fn dump_node(c: &ResCache, path: &str, depth: usize, out: &mut String) {
    if depth == 0 {
        return;
    }
    for it in &c.items {
        let p = if path.is_empty() {
            it.name.clone()
        } else {
            format!("{path}.{}", it.name)
        };
        match &it.value {
            ResValue::File(v) => {
                let _ = writeln!(out, "{p} = {v}");
            }
            ResValue::Dir(d) => {
                let _ = writeln!(out, "{p} {{{}}}", d.items.len());
                dump_node(d, &p, depth - 1, out);
            }
        }
    }
}

/// Текстовая выгрузка каталога: `ключ = путь` и `ключ {N}` на `depth` уровней от `prefix` (пустой — корень).
pub fn dump_cache(cache: &ResCache, prefix: &str, depth: usize) -> String {
    let mut out = String::new();
    if prefix.is_empty() {
        let _ = writeln!(out, "{{{}}}", cache.items.len());
        dump_node(cache, "", depth, &mut out);
        return out;
    }
    if let Some(p) = cache.get(prefix) {
        let _ = writeln!(out, "{prefix} = {p}");
    } else if let Some(d) = cache.dir(prefix) {
        let _ = writeln!(out, "{prefix} {{{}}}", d.items.len());
        dump_node(d, prefix, depth, &mut out);
    } else {
        let _ = writeln!(out, "(нет ключа «{prefix}»)");
    }
    out
}
