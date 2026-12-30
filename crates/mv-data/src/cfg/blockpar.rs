use super::bin::{Reader, bad, cmp_utf16, put_i32, put_str};
use crate::Result;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Вид записи «параметр».
pub const KIND_PARAM: u8 = 1;
/// Вид записи «вложенный блок».
pub const KIND_BLOCK: u8 = 2;

/// Предел вложенности — защита стека от испорченных файлов (у эталона глубина 10).
const MAX_DEPTH: usize = 256;

/// Блок дерева; корень файла — тоже блок.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockPar {
    /// Признак «упорядочен»: записи отсортированы по (имя, вид), поиск двоичный, записи с одним именем подряд
    /// образуют группы (см. [`runs`]). Неупорядоченный блок — порядок файла, дубликаты где угодно.
    pub sorted: bool,
    /// Записи в порядке файла.
    pub items: Vec<Item>,
}

/// Запись блока.
#[derive(Clone, Debug)]
pub struct Item {
    pub name: String,
    pub value: Value,
    /// Порядок добавления в блок: 0 — из файла, у записи, вставленной позже ([`BlockPar::insert`]), — больше,
    /// чем у прежних.
    seq: u32,
}

/// Порядок добавления — не содержимое: разбор записанного обратно дерева равен исходному.
impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.value == other.value
    }
}

impl Eq for Item {}

/// Параметр (строка) или вложенный блок. Вид 0 («текст») в данных не встречается и при чтении — ошибка.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Param(String),
    Block(BlockPar),
}

impl Value {
    /// Код вида в файле: 1 — параметр, 2 — блок.
    pub fn kind(&self) -> u8 {
        match self {
            Value::Param(_) => KIND_PARAM,
            Value::Block(_) => KIND_BLOCK,
        }
    }

    pub fn as_param(&self) -> Option<&str> {
        match self {
            Value::Param(s) => Some(s),
            Value::Block(_) => None,
        }
    }

    pub fn as_block(&self) -> Option<&BlockPar> {
        match self {
            Value::Param(_) => None,
            Value::Block(b) => Some(b),
        }
    }
}

impl Item {
    pub fn param(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: Value::Param(value.into()),
            seq: 0,
        }
    }

    pub fn block(name: impl Into<String>, block: BlockPar) -> Self {
        Self {
            name: name.into(),
            value: Value::Block(block),
            seq: 0,
        }
    }

    /// Запись вставлена в блок после чтения файла ([`BlockPar::insert`]).
    pub fn is_added(&self) -> bool {
        self.seq > 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Записей вида 1 во всём дереве.
    pub params: usize,
    /// Записей вида 2 во всём дереве, без корня.
    pub blocks: usize,
    /// Глубина по блокам, с корнем; корень = 1.
    pub depth: usize,
    /// Упорядоченных блоков, с корнем.
    pub sorted_blocks: usize,
    /// Неупорядоченных блоков, с корнем.
    pub unsorted_blocks: usize,
    /// Параметров с пустым именем.
    pub empty_param_names: usize,
    /// Параметров с пустым значением.
    pub empty_values: usize,
    pub dup_groups: usize,
    /// Записей в этих сериях.
    pub dup_records: usize,
    /// Записей-не-голов групп упорядоченных блоков.
    pub group_tails: usize,
}

/// Порядок записей упорядоченного блока: имя (по кодам UTF-16), затем вид.
fn order(a: &Item, b: &Item) -> Ordering {
    cmp_utf16(&a.name, &b.name).then(a.value.kind().cmp(&b.value.kind()))
}

fn runs(items: &[Item]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = 0;
    while i < items.len() {
        let mut j = i + 1;
        while j < items.len() && items[j].name == items[i].name {
            j += 1;
        }
        out.push((i, j - i));
        i = j;
    }
    out
}

/// Компонент пути `имя[:N]`. Суффикс — после первого `:`; не число — путь не находится.
fn split_index(c: &str) -> Option<(&str, usize)> {
    match c.split_once(':') {
        Some((name, n)) => n.parse().ok().map(|n| (name, n)),
        None => Some((c, 0)),
    }
}

fn read_block(r: &mut Reader, depth: usize) -> Result<BlockPar> {
    if depth > MAX_DEPTH {
        return Err(bad(format!(
            "формат A, позиция {}: вложенность больше {MAX_DEPTH}",
            r.pos()
        )));
    }
    let at = r.pos();
    let sorted = match r.u8()? {
        0 => false,
        1 => true,
        b => {
            return Err(bad(format!(
                "формат A, позиция {at}: признак «упорядочен» = {b}"
            )));
        }
    };
    let n = r.count()?;
    // Запись занимает не меньше трёх байт: ёмкость по остатку буфера, а не по заявленному числу.
    let mut items = Vec::with_capacity(n.min(r.remaining() / 3));
    let mut meta = Vec::with_capacity(if sorted { items.capacity() } else { 0 });
    for _ in 0..n {
        if sorted {
            let idx = r.i32()?;
            let size = r.i32()?;
            meta.push((idx, size));
        }
        let at = r.pos();
        let kind = r.u8()?;
        let name = r.string()?;
        let value = match kind {
            KIND_PARAM => Value::Param(r.string()?),
            KIND_BLOCK => Value::Block(read_block(r, depth + 1)?),
            0 => {
                return Err(bad(format!(
                    "формат A, позиция {at}: запись вида 0 («текст») «{name}»"
                )));
            }
            k => {
                return Err(bad(format!(
                    "формат A, позиция {at}: неизвестный вид записи {k} у «{name}»"
                )));
            }
        };
        items.push(Item {
            name,
            value,
            seq: 0,
        });
    }
    if sorted {
        for (start, len) in runs(&items) {
            for k in 0..len {
                let (idx, size) = meta[start + k];
                if idx != k as i32 || (k == 0 && size != len as i32) {
                    return Err(bad(format!(
                        "формат A, блок с позиции {at}: у «{}» номер в группе {idx} и размер {size}, ожидалось {k} и {}",
                        items[start + k].name,
                        if k == 0 { len } else { 0 }
                    )));
                }
            }
        }
    }
    Ok(BlockPar { sorted, items })
}

impl BlockPar {
    /// Новый пустой блок.
    pub fn new(sorted: bool) -> Self {
        Self {
            sorted,
            items: vec![],
        }
    }

    /// Разбор груза. Буфер обязан израсходоваться до конца.
    pub fn parse(payload: &[u8]) -> Result<Self> {
        let mut r = Reader::new(payload);
        let b = read_block(&mut r, 1)?;
        if r.remaining() != 0 {
            return Err(bad(format!(
                "формат A: после дерева лишние {} байт с позиции {}",
                r.remaining(),
                r.pos()
            )));
        }
        Ok(b)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![];
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.push(u8::from(self.sorted));
        put_i32(out, self.items.len() as i32);
        let mut meta = vec![];
        if self.sorted {
            for (_, len) in runs(&self.items) {
                for k in 0..len {
                    meta.push((k as i32, if k == 0 { len as i32 } else { 0 }));
                }
            }
        }
        for (i, it) in self.items.iter().enumerate() {
            if self.sorted {
                put_i32(out, meta[i].0);
                put_i32(out, meta[i].1);
            }
            out.push(it.value.kind());
            put_str(out, &it.name);
            match &it.value {
                Value::Param(v) => put_str(out, v),
                Value::Block(b) => b.write(out),
            }
        }
    }

    /// Вхождение `n` (с нуля) имени `name` в этом блоке. Упорядоченный блок — двоичный поиск к голове группы,
    /// затем `n`-я запись группы; неупорядоченный — `n`-я запись с этим именем в порядке файла. Вид не учитывается:
    /// если имя есть и параметром, и блоком (код форм у модов, [`runs`]), параметр — `:0`, блок за ним — `:1`.
    pub fn child(&self, name: &str, n: usize) -> Option<&Item> {
        if !self.sorted {
            return self.items.iter().filter(|it| it.name == name).nth(n);
        }
        let head = self
            .items
            .partition_point(|it| cmp_utf16(&it.name, name) == Ordering::Less);
        if self.items.get(head)?.name != name {
            return None;
        }
        let len = self.items[head..]
            .iter()
            .take_while(|it| it.name == name)
            .count();
        (n < len).then(|| &self.items[head + n])
    }

    /// Все записи с именем `name` в порядке блока (списки вроде `Data.GalaxyStar`).
    pub fn items_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Item> + 'a {
        self.items.iter().filter(move |it| it.name == name)
    }

    /// Записи вида `kind` в порядке перебора игры: по индексу имён — только если блок
    /// упорядочен и других видов в нём нет, иначе — в порядке добавления (файл игры, затем дописанное модами).
    fn kth(&self, kind: u8) -> Vec<&Item> {
        let mut v: Vec<&Item> = (self.items.iter())
            .filter(|it| it.value.kind() == kind)
            .collect();
        if !self.sorted || v.len() != self.items.len() {
            v.sort_by_key(|it| it.seq);
        }
        v
    }

    /// Параметры по порядку перебора «k-й параметр»: имя, значение.
    pub fn params(&self) -> impl Iterator<Item = (&str, &str)> {
        (self.kth(KIND_PARAM).into_iter())
            .filter_map(|it| Some((it.name.as_str(), it.value.as_param()?)))
    }

    /// Вложенные блоки по порядку перебора «k-й вложенный блок»: имя, блок.
    pub fn blocks(&self) -> impl Iterator<Item = (&str, &BlockPar)> {
        (self.kth(KIND_BLOCK).into_iter())
            .filter_map(|it| Some((it.name.as_str(), it.value.as_block()?)))
    }

    /// То же с признаком: блок добавлен поверх файла игры — модом ([`BlockPar::merge`]).
    pub fn blocks_marked(&self) -> impl Iterator<Item = (&str, &BlockPar, bool)> {
        (self.kth(KIND_BLOCK).into_iter())
            .filter_map(|it| Some((it.name.as_str(), it.value.as_block()?, it.is_added())))
    }

    /// Номера записей [`BlockPar::items`] в порядке добавления; пусто — он совпадает с порядком записей. Нужен дереву
    /// мира, которое перебирает блоки по тем же правилам.
    pub fn added(&self) -> Vec<u32> {
        let mut v: Vec<u32> = (0..self.items.len() as u32).collect();
        v.sort_by_key(|&i| self.items[i as usize].seq);
        if v.is_sorted() { Vec::new() } else { v }
    }

    /// Запись по пути: компоненты через `.`, `/` или `\`, у компонента может быть суффикс `:N`. Промежуточные
    /// компоненты — блоки. Пустой компонент — пустое имя (`Data.GalaxyStar.:19`).
    pub fn find(&self, path: &str) -> Option<&Item> {
        let mut cur = self;
        let mut comps = path.split(['.', '/', '\\']).peekable();
        while let Some(c) = comps.next() {
            let (name, n) = split_index(c)?;
            let it = cur.child(name, n)?;
            if comps.peek().is_none() {
                return Some(it);
            }
            cur = it.value.as_block()?;
        }
        None
    }

    /// Значение параметра по пути; блок по этому пути — `None`.
    pub fn get(&self, path: &str) -> Option<&str> {
        self.find(path)?.value.as_param()
    }

    /// Блок по пути; параметр по этому пути — `None`.
    pub fn block(&self, path: &str) -> Option<&BlockPar> {
        self.find(path)?.value.as_block()
    }

    /// Сводка по дереву (этот блок — корень).
    pub fn stats(&self) -> Stats {
        let mut s = Stats::default();
        self.collect(1, &mut s);
        s
    }

    fn collect(&self, depth: usize, s: &mut Stats) {
        s.depth = s.depth.max(depth);
        if self.sorted {
            s.sorted_blocks += 1;
        } else {
            s.unsorted_blocks += 1;
        }
        for (_, len) in runs(&self.items) {
            if len > 1 {
                s.dup_groups += 1;
                s.dup_records += len;
            }
            if self.sorted {
                s.group_tails += len - 1;
            }
        }
        for it in &self.items {
            match &it.value {
                Value::Param(v) => {
                    s.params += 1;
                    s.empty_param_names += usize::from(it.name.is_empty());
                    s.empty_values += usize::from(v.is_empty());
                }
                Value::Block(b) => {
                    s.blocks += 1;
                    b.collect(depth + 1, s);
                }
            }
        }
    }

    /// Упорядоченные блоки действительно отсортированы по (имя, вид) — во всём дереве. Игра порядку доверяет, а
    /// двоичный поиск по неотсортированному блоку промахивается; разбор этого не проверяет.
    pub fn is_well_ordered(&self) -> bool {
        (!self.sorted
            || self
                .items
                .is_sorted_by(|a, b| order(a, b) != Ordering::Greater))
            && self.items.iter().all(|it| match &it.value {
                Value::Block(b) => b.is_well_ordered(),
                Value::Param(_) => true,
            })
    }

    /// Вставка записи: в упорядоченный блок — на место по сортировке, в конец своей группы; в неупорядоченный — в
    /// конец. По порядку добавления запись — последняя.
    pub fn insert(&mut self, mut item: Item) {
        item.seq = (self.items.iter().map(|it| it.seq).max()).map_or(0, |n| n + 1);
        if self.sorted {
            let pos = self
                .items
                .partition_point(|it| order(it, &item) != Ordering::Greater);
            self.items.insert(pos, item);
        } else {
            self.items.push(item);
        }
    }

    /// Дописать записи `other` в конец в порядке их добавления.
    pub fn append(&mut self, other: BlockPar) {
        let mut items = other.items;
        items.sort_by_key(|it| it.seq);
        for item in items {
            self.insert(item);
        }
    }

    /// Наложение блока мода поверх этого, по записям мода:
    /// 1. параметр мода с именем `X` удаляет **все** параметры `X` этого блока;
    /// 2. `k`-й блок мода с именем `B` сливается этим же правилом с `k`-м блоком `B` (признак «упорядочен» остаётся
    ///    от базы); если блоков `B` здесь меньше — блок мода добавляется ([`BlockPar::insert`]);
    /// 3. затем все параметры мода дописываются в своём порядке ([`BlockPar::insert`]: в неупорядоченный блок — в
    ///    конец, в упорядоченный — в конец своей группы).
    ///
    /// Заменённый параметр поэтому переезжает в конец (у неупорядоченного блока порядок значим), список одноимённых
    /// параметров заменяется списком мода целиком, а убрать запись мод не может.
    pub fn merge(&mut self, overlay: BlockPar) {
        let names: std::collections::BTreeSet<&str> = overlay
            .items
            .iter()
            .filter(|it| it.value.as_param().is_some())
            .map(|it| it.name.as_str())
            .collect();
        self.items
            .retain(|it| it.value.as_block().is_some() || !names.contains(it.name.as_str()));
        let mut params = vec![];
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for item in overlay.items {
            match item.value {
                Value::Param(_) => params.push(item),
                Value::Block(b) => {
                    let k = seen.entry(item.name.clone()).or_default();
                    let nth = *k;
                    *k += 1;
                    let pos = self
                        .items
                        .iter()
                        .enumerate()
                        .filter(|(_, it)| it.name == item.name && it.value.as_block().is_some())
                        .nth(nth)
                        .map(|(i, _)| i);
                    match pos {
                        Some(i) => {
                            if let Value::Block(base) = &mut self.items[i].value {
                                base.merge(b);
                            }
                        }
                        None => self.insert(Item::block(item.name, b)),
                    }
                }
            }
        }
        for p in params {
            self.insert(p);
        }
    }
}

/// Табуляции и прочие управляющие знаки — видимыми, чтобы строка выгрузки оставалась строкой.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{{{:X}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn header(b: &BlockPar) -> String {
    if b.sorted {
        format!("{{{}}}", b.items.len())
    } else {
        format!("{{{}, порядок файла}}", b.items.len())
    }
}

fn dump_children(b: &BlockPar, path: &str, depth: usize, out: &mut String) {
    if depth == 0 {
        return;
    }
    let mut total: BTreeMap<&str, usize> = BTreeMap::new();
    for it in &b.items {
        *total.entry(&it.name).or_default() += 1;
    }
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for it in &b.items {
        let k = seen.entry(&it.name).or_default();
        let comp = if total[it.name.as_str()] > 1 {
            format!("{}:{k}", it.name)
        } else {
            it.name.clone()
        };
        *k += 1;
        let p = if path.is_empty() {
            comp
        } else {
            format!("{path}.{comp}")
        };
        match &it.value {
            Value::Param(v) => {
                let _ = writeln!(out, "{} = {}", esc(&p), esc(v));
            }
            Value::Block(c) => {
                let _ = writeln!(out, "{} {}", esc(&p), header(c));
                dump_children(c, &p, depth - 1, out);
            }
        }
    }
}

/// Все параметры поддерева `prefix` (пустой — всё дерево) списком `(путь, значение)`; пути — как у [`dump`]: у
/// повторяющихся имён номер вхождения `:k` (`FormRuins.MC.Greeting:1`).
pub fn flatten(root: &BlockPar, prefix: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    match root.find(prefix).map(|it| &it.value) {
        _ if prefix.is_empty() => flatten_children(root, "", &mut out),
        Some(Value::Param(v)) => out.push((prefix.to_string(), v.clone())),
        Some(Value::Block(b)) => flatten_children(b, prefix, &mut out),
        None => {}
    }
    out
}

fn flatten_children(b: &BlockPar, path: &str, out: &mut Vec<(String, String)>) {
    let mut total: BTreeMap<&str, usize> = BTreeMap::new();
    for it in &b.items {
        *total.entry(&it.name).or_default() += 1;
    }
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for it in &b.items {
        let k = seen.entry(&it.name).or_default();
        let comp = if total[it.name.as_str()] > 1 {
            format!("{}:{k}", it.name)
        } else {
            it.name.clone()
        };
        *k += 1;
        let p = if path.is_empty() {
            comp
        } else {
            format!("{path}.{comp}")
        };
        match &it.value {
            Value::Param(v) => out.push((p, v.clone())),
            Value::Block(c) => flatten_children(c, &p, out),
        }
    }
}

/// Текстовая выгрузка поддерева: строки `путь = значение` для параметров и `путь {N}` для блоков (`{N, порядок
/// файла}` — неупорядоченный), на `depth` уровней вниз от `prefix` (пустой — корень). У повторяющихся имён в пути
/// стоит номер вхождения `:k` — такой путь находится через [`BlockPar::find`]. Табуляции показаны как `\t`.
pub fn dump(root: &BlockPar, prefix: &str, depth: usize) -> String {
    let mut out = String::new();
    if prefix.is_empty() {
        let _ = writeln!(out, "{}", header(root));
        dump_children(root, "", depth, &mut out);
        return out;
    }
    match root.find(prefix) {
        None => {
            let _ = writeln!(out, "(нет пути «{prefix}»)");
        }
        Some(it) => match &it.value {
            Value::Param(v) => {
                let _ = writeln!(out, "{} = {}", esc(prefix), esc(v));
            }
            Value::Block(b) => {
                let _ = writeln!(out, "{} {}", esc(prefix), header(b));
                dump_children(b, prefix, depth, &mut out);
            }
        },
    }
    out
}
