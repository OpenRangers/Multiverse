//! Описания форм `ML.*`: какие блоки — элементы, какие — код
//! интерфейса. Общее для клиента (раскладка экрана) и мира (код интерфейса модов): оба строят дерево формы одним обходом,
//! поэтому номер элемента в дереве (порядок обхода) у них один и тот же.
//!
//! Обход: корень формы — номер 0, блок `Panel` формы — номер 1, дальше в глубину в порядке файла: блок-элемент —
//! свой номер, потом его дети; блок кода — код элемента-родителя; прочий блок — прозрачная группа (его дети — дети
//! родителя).

/// Кнопки сортировки личного и общего склада.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StorageSort {
    Type,
    Size,
    Money,
}

/// Имена блоков-элементов.
pub const ELEMENTS: &[&str] = &[
    "Panel",
    "PanelScrollBar",
    "Image",
    "SimpleImage",
    "TransImage",
    "AlphaImage",
    "AImage",
    "GI",
    "InfiniteImage",
    "GraphButton",
    "Label",
    "GAI",
    "GAIFile",
    "GraphBuf",
    "Zone",
    "Window",
    "RotateImage",
    "RotateImage2",
    "RotateImage5",
    "RotateImageGAI",
    "MultiImage",
    "Door",
    "SimpleButton",
    "TextButton",
    "Edit",
    "ScrollBar",
    "CountBar",
    "SBPath",
    "StatusBar",
    "Planet",
    "PlanetButton",
    "CheckBox",
    "RadioGroup",
    "Grid",
    "Line",
    "Circle",
    "Frame",
    "ShrLight",
    "StarField",
    "StarFieldM",
    "StarFieldImg",
    "SpaceCircle",
    "SpaceImg",
    "PolyLine",
    "XviD",
];

/// Блок — элемент формы.
pub fn is_element(name: &str) -> bool {
    ELEMENTS.contains(&name)
}

/// Виды кода элемента: номер — бит в маске кода элемента и вид события клиента.
pub const PRESS: u8 = 0;
pub const ENTER: u8 = 1;
pub const LEAVE: u8 = 2;
pub const RIGHT: u8 = 3;
pub const KEY: u8 = 4;

/// Имена блоков кода по видам ([`PRESS`] … [`KEY`]).
pub const CODE_BLOCKS: [&str; 5] = [
    "OnPressCode",
    "OnMouseEnterCode",
    "OnMouseLeaveCode",
    "OnMouseRightClick",
    "OnKey",
];

/// Вид блока кода элемента; `None` — не код элемента.
pub fn code_kind(name: &str) -> Option<u8> {
    CODE_BLOCKS.iter().position(|b| *b == name).map(|k| k as u8)
}

/// Экраны, которые исполняют код элементов; своё окно мода — всегда (его проверяет вызывающий).
/// Прочие (`Rewards`, `Rating`, `Talk`, `Score`, `Film`, окна `ListBox`, `Count`, `Number`…) код не исполняют.
pub const CODE_SCREENS: &[&str] = &[
    "Galaxy",
    "Journal",
    "Scaner",
    "Ship",
    "EquipmentShop",
    "GoodsShop",
    "Gov",
    "Planet",
    "Hangar",
    "Info",
    "PlanetNO",
    "RuinsTalk",
    "PlanetQuest",
    "GameMenu",
    "CfgSettings",
    "GameSettings",
    "MainForm",
    "StarMap",
];

/// Экран исполняет код элементов.
pub fn runs_code(screen: &str) -> bool {
    CODE_SCREENS.contains(&screen)
}

/// Виртуальный код клавиши Windows по имени клавиши клиента; `None` — клавиша
/// без кода.
pub fn vk_code(key: &str) -> Option<i32> {
    let mut ch = key.chars();
    if let (Some(c), None) = (ch.next(), ch.next()) {
        // Русская раскладка — та же клавиша латиницы (код клавиши не зависит от раскладки).
        const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбюё";
        const EN: &str = "QWERTYUIOP[]ASDFGHJKL;'ZXCVBNM,.`";
        let lc = c.to_lowercase().next().unwrap_or(c);
        if let Some(e) = RU
            .chars()
            .position(|r| r == lc)
            .and_then(|k| EN.chars().nth(k))
        {
            return vk_code(&e.to_string());
        }
        let c = c.to_ascii_uppercase();
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(c as i32);
        }
        return match c {
            ' ' => Some(0x20),
            '-' => Some(0xBD),
            '=' | '+' => Some(0xBB),
            ',' => Some(0xBC),
            '.' => Some(0xBE),
            '/' => Some(0xBF),
            ';' => Some(0xBA),
            '[' => Some(0xDB),
            ']' => Some(0xDD),
            '\\' => Some(0xDC),
            '\'' => Some(0xDE),
            '`' => Some(0xC0),
            _ => None,
        };
    }
    if let Some(n) = key.strip_prefix('F').and_then(|n| n.parse::<i32>().ok())
        && (1..=24).contains(&n)
    {
        return Some(0x6F + n);
    }
    Some(match key {
        "Escape" => 0x1B,
        "Enter" => 0x0D,
        "Space" => 0x20,
        "Tab" => 0x09,
        "Backspace" => 0x08,
        "Delete" => 0x2E,
        "Insert" => 0x2D,
        "Home" => 0x24,
        "End" => 0x23,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "ArrowLeft" => 0x25,
        "ArrowUp" => 0x26,
        "ArrowRight" => 0x27,
        "ArrowDown" => 0x28,
        "Pause" => 0x13,
        _ => return None,
    })
}

pub fn vk_physical(code: &str) -> Option<i32> {
    if let Some(c) = code.strip_prefix("Key") {
        let mut ch = c.chars();
        if let (Some(c), None) = (ch.next(), ch.next())
            && c.is_ascii_uppercase()
        {
            return Some(c as i32);
        }
    }
    if let Some(d) = code
        .strip_prefix("Digit")
        .and_then(|d| d.parse::<i32>().ok())
    {
        return (0..=9).contains(&d).then_some(0x30 + d);
    }
    if let Some(d) = code
        .strip_prefix("Numpad")
        .and_then(|d| d.parse::<i32>().ok())
    {
        return (0..=9).contains(&d).then_some(0x60 + d);
    }
    Some(match code {
        "Space" => 0x20,
        "Minus" => 0xBD,
        "Equal" => 0xBB,
        "Comma" => 0xBC,
        "Period" => 0xBE,
        "Slash" => 0xBF,
        "Semicolon" => 0xBA,
        "Quote" => 0xDE,
        "BracketLeft" => 0xDB,
        "BracketRight" => 0xDD,
        "Backslash" => 0xDC,
        "Backquote" => 0xC0,
        "NumpadMultiply" => 0x6A,
        "NumpadAdd" => 0x6B,
        "NumpadSubtract" => 0x6D,
        "NumpadDecimal" => 0x6E,
        "NumpadDivide" => 0x6F,
        _ => return None,
    })
}

/// Снимок руки в момент события ML.Ship. Стоимость и вид предмета проверяет мир.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ShipHand {
    #[default]
    Empty,
    Item(u32),
    Goods {
        kind: u8,
        count: u32,
        store: bool,
    },
}

/// Результат кода для открытой формы. Ответ относится только к прежней руке. `replace` — тот же предмет: он остался в
/// руке, обычное действие отменено.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HandChange {
    pub before: ShipHand,
    pub replace: Option<u32>,
}
