use crate::value::Var;
use serde::{Deserialize, Serialize};

/// Шаблон скрипта (корень, п. 27): имя, запусков, последний день, номер активной копии.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    pub runs: u16,
    pub last_day: i32,
    pub active: i32,
}

/// Звезда скрипта: имя, id звезды, планеты (имя, id), последнее число (всегда 0).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptStarRec {
    pub name: String,
    pub star: u32,
    pub planets: Vec<(String, u32)>,
    pub tail: i32,
}

/// Предмет скрипта: имя, «можно продать», три числа, три строки, тексты «использовать» и «действие», id предмета.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptItemRec {
    pub name: String,
    pub sellable: bool,
    pub nums: [i32; 3],
    pub strs: [String; 3],
    pub use_text: String,
    pub action_text: String,
    pub id: u32,
}

/// Корабль скрипта: группа (номер в файле), id, четыре числа данных, номер состояния (−1 — нет), текст состояния,
/// попадание, попадание игрока.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptShipRec {
    pub group: i32,
    pub ship: u32,
    pub data: [u32; 4],
    pub state: i32,
    pub text: String,
    pub hit: bool,
    pub hit_player: bool,
}

/// Запущенный скрипт.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScriptRec {
    /// Ключ ресурса из Data.Script, не обязательно совпадает с именем шаблона.
    pub file: String,
    /// GAllCntRun учитывает класс только до загрузки партии.
    #[serde(skip)]
    pub launch_class: i32,
    pub ether: Vec<(String, i32)>,
    pub init_vars: Vec<Var>,
    pub turn_vars: Vec<Var>,
    /// Переменные состояний, диалогов и кодов действий общие между запусками, но в сейв не входят.
    #[serde(skip)]
    pub block_vars: std::collections::BTreeMap<usize, Vec<Var>>,
    /// Виды результатов операторов по коду. Без ключа — код дня, у остальных ключ как у block_vars.
    #[serde(skip)]
    pub operator_kinds: std::collections::BTreeMap<Option<usize>, Vec<u8>>,
    pub stars: Vec<ScriptStarRec>,
    pub items: Vec<ScriptItemRec>,
    pub ships: Vec<ScriptShipRec>,
    pub ether_names: Vec<String>,
    /// Корабль игрока, за которого идёт запуск: весь код видит игроком его; 0 — общий.
    #[serde(default, skip_serializing_if = "shared")]
    pub owner: u32,
}

fn shared(owner: &u32) -> bool {
    *owner == 0
}

/// Все скрипты галактики.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScriptsState {
    pub globals: Vec<Var>,
    pub templates: Vec<Template>,
    pub scripts: Vec<ScriptRec>,
    /// Переменные кодов действий из данных — одни на запись кэша: блок предмета или вид сведений; в сейв не входят.
    #[serde(skip)]
    pub data_vars: std::collections::BTreeMap<usize, Vec<Var>>,
    /// Виды временных результатов кодов действий из данных.
    #[serde(skip)]
    pub data_kinds: std::collections::BTreeMap<usize, Vec<u8>>,
}

/// Копия мира не делит массивы с исходным, а общие внутри состояния остаются
/// общими и в копии.
impl Clone for ScriptsState {
    fn clone(&self) -> Self {
        crate::value::keep_links(|| Self {
            globals: self.globals.clone(),
            templates: self.templates.clone(),
            scripts: self.scripts.clone(),
            data_kinds: self.data_kinds.clone(),
            data_vars: self.data_vars.clone(),
        })
    }
}
