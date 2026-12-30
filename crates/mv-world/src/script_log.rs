//! Журнал диагностики мира. Содержимое не входит в сохранение, но копируется в снимки.
//! Внутри суток оставляем запас для длинной серии вызовов скрипта.
const KEEP: usize = 5_000;
const LIMIT: usize = 2 * KEEP;
/// Байт в строке, не больше.
const LINE_MAX: usize = 2048;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ScriptLog {
    first: usize,
    lines: Vec<String>,
}

impl ScriptLog {
    /// Номер следующей строки. Длина списка после обрезки для чтения по частям не годится.
    pub fn cursor(&self) -> usize {
        self.first + self.lines.len()
    }

    /// Слишком старый курсор даёт весь остаток, курсор из будущего после загрузки — весь новый журнал.
    pub fn since(&self, cursor: usize) -> &[String] {
        self.lines
            .get(cursor.saturating_sub(self.first)..)
            .unwrap_or(&self.lines)
    }

    pub fn discard_before(&mut self, cursor: usize) {
        let n = self.lines.len() - self.since(cursor).len();
        self.lines.drain(..n);
        self.first += n;
    }

    pub(crate) fn trim(&mut self) {
        self.discard_before(self.cursor().saturating_sub(KEEP));
    }

    pub fn clear(&mut self) {
        self.first = self.cursor();
        self.lines.clear();
    }

    pub fn push(&mut self, mut line: String) {
        line.truncate(line.floor_char_boundary(LINE_MAX));
        if self.lines.len() == LIMIT {
            self.trim();
        }
        self.lines.push(line);
    }
}

impl Extend<String> for ScriptLog {
    fn extend<I: IntoIterator<Item = String>>(&mut self, lines: I) {
        for line in lines {
            self.push(line);
        }
    }
}

impl std::ops::Deref for ScriptLog {
    type Target = [String];
    fn deref(&self) -> &Self::Target {
        &self.lines
    }
}

impl<'a> IntoIterator for &'a ScriptLog {
    type Item = &'a String;
    type IntoIter = std::slice::Iter<'a, String>;
    fn into_iter(self) -> Self::IntoIter {
        self.lines.iter()
    }
}

impl IntoIterator for ScriptLog {
    type Item = String;
    type IntoIter = std::vec::IntoIter<String>;
    fn into_iter(self) -> Self::IntoIter {
        self.lines.into_iter()
    }
}
