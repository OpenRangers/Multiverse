//! Дерево конфига игры (`Main.dat`, `Lang.dat`) для функций скриптов, читающих конфиг блоками: записи в порядке файла. Мир файлов не читает —
//! дерево подкладывает сервер ([`crate::model::World::cfg_main`], [`crate::model::World::cfg_lang`]); без него
//! функции видят пустой конфиг.

/// Блок: записи «имя → параметр или вложенный блок» в порядке файла.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CfgTree {
    pub items: Vec<(String, CfgNode)>,
}

/// Запись блока.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CfgNode {
    Param(String),
    Block(CfgTree),
    /// Не запись данных: последним в блоке, где порядок добавления не тот, что порядок записей, — номера записей в
    /// порядке добавления. Ставит сервер (`mv_data::cfg::BlockPar::added`), читают [`CfgTree::params`] и
    /// [`CfgTree::blocks`].
    Added(Vec<u32>),
}

impl CfgTree {
    fn find(&self, path: &str) -> Option<&CfgNode> {
        let mut cur = self;
        let mut parts = path.split(['.', '/', '\\']).peekable();
        while let Some(p) = parts.next() {
            let (name, index) = match p.split_once(':') {
                Some((name, index)) => (name, index.parse::<usize>().ok()?),
                None => (p, 0),
            };
            let (_, node) = (cur.items.iter())
                .filter(|(n, v)| n == name && !matches!(v, CfgNode::Added(_)))
                .nth(index)?;
            if parts.peek().is_none() {
                return Some(node);
            }
            let CfgNode::Block(b) = node else {
                return None;
            };
            cur = b;
        }
        None
    }

    /// Записи одного вида в порядке перебора игры «k-й параметр», «k-й вложенный блок»: в смешанном
    /// блоке — в порядке добавления, в однородном — по индексу имён, то есть в порядке записей.
    fn kth<'a, T: 'a>(
        &'a self,
        pick: impl Fn(&'a (String, CfgNode)) -> Option<T> + 'a,
    ) -> Box<dyn Iterator<Item = T> + 'a> {
        let Some(((_, CfgNode::Added(order)), records)) = self.items.split_last() else {
            return Box::new(self.items.iter().filter_map(pick));
        };
        if records.iter().all(|it| pick(it).is_some()) {
            return Box::new(records.iter().filter_map(pick));
        }
        Box::new((order.iter()).filter_map(move |&i| records.get(i as usize).and_then(&pick)))
    }

    /// Параметры по порядку перебора игры: имя, значение.
    pub fn params(&self) -> impl Iterator<Item = (&str, &str)> {
        self.kth(|(k, v)| match v {
            CfgNode::Param(s) => Some((k.as_str(), s.as_str())),
            _ => None,
        })
    }

    /// Вложенные блоки по порядку перебора игры: имя, блок.
    pub fn blocks(&self) -> impl Iterator<Item = (&str, &CfgTree)> {
        self.kth(|(k, v)| match v {
            CfgNode::Block(b) => Some((k.as_str(), b)),
            _ => None,
        })
    }

    /// Блок по пути; пустой путь — сам блок.
    pub fn block(&self, path: &str) -> Option<&CfgTree> {
        if path.is_empty() {
            return Some(self);
        }
        match self.find(path)? {
            CfgNode::Block(b) => Some(b),
            _ => None,
        }
    }

    /// Параметр по пути.
    pub fn get(&self, path: &str) -> Option<&str> {
        match self.find(path)? {
            CfgNode::Param(s) => Some(s),
            _ => None,
        }
    }

    /// Блок строкой кода: значения параметров подряд, вложенные блоки — в `{…}`.
    pub fn code(&self) -> String {
        let mut out = String::new();
        for (_, v) in &self.items {
            match v {
                CfgNode::Param(s) => out.push_str(s),
                CfgNode::Block(b) => {
                    out.push('{');
                    out.push_str(&b.code());
                    out.push('}');
                }
                CfgNode::Added(_) => {}
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}
