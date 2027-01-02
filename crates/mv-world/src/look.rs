use serde::{Deserialize, Serialize};

/// Корпус корабля: первый предмет оборудования с корпусом.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HullLook {
    /// «Вес» корпуса — поле «размер» предмета.
    pub weight: i32,
    /// Вид корпуса: 0 рейнджер, 1 военный, 2 пират, 3 транспорт, 4 лайнер, 5 дипломат, 9 особый.
    pub kind: u8,
    /// Производитель корпуса.
    pub owner: u8,
    /// Флагман (0 — нет).
    pub flagship: u8,
}

/// Поля корабля, нужные для вида на экране системы.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipLook {
    /// Метка корабля в списке звезды: 0 доминатор, 1 рейнджер, 2 транспорт, 3 пират, 4 военный, 5 транклюкатор,
    /// 6–13 станция, 255 игрок.
    pub label: u8,
    /// Прозрачность.
    pub alpha: u8,
    /// Хамелеон игрока включён; серия и вид хамелеона.
    pub chameleon: bool,
    pub chameleon_series: u8,
    pub chameleon_kind: u8,
    /// Картинка корабля в космосе построена при этих «включён» и виде хамелеона, а поля с тех пор сменил скрипт; `None` — по самим полям. В сейве игры
    /// этого нет: после её загрузки картинка — по полям.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn_mask: Option<(bool, u8)>,
    /// Скриптовый хамелеон.
    pub script_chameleon: bool,
    /// Доминатор (метка 0): вид 0–7 и серия, в этом порядке.
    pub dominator: Option<(u8, u8)>,
    /// Вид пирата (метка 3).
    pub pirate_kind: u8,
    pub hull: Option<HullLook>,
}

impl Default for ShipLook {
    fn default() -> Self {
        Self {
            label: 1,
            alpha: 255,
            chameleon: false,
            chameleon_series: 0,
            chameleon_kind: 0,
            drawn_mask: None,
            script_chameleon: false,
            dominator: None,
            pirate_kind: 0,
            hull: None,
        }
    }
}

impl ShipLook {
    /// Хамелеон, с которым нарисован корабль в космосе: включён и вид.
    pub fn mask(&self) -> (bool, u8) {
        self.drawn_mask
            .unwrap_or((self.chameleon, self.chameleon_kind))
    }

    /// Скрипт сменил поля хамелеона (`PlayerChameleonCurType`): картинка — прежняя.
    pub(crate) fn mask_by_script(&mut self, on: bool, series: Option<u8>) {
        let drawn = self.mask();
        self.chameleon = on;
        if let Some(s) = series {
            self.chameleon_series = s;
        }
        self.drawn_mask = Some(drawn).filter(|d| *d != (on, self.chameleon_kind));
    }

    /// Станция (метки 6–13): рисуется в родном холсте без поворота.
    pub fn is_station(&self) -> bool {
        (6..=13).contains(&self.label)
    }
}

/// Таблица размеров доминаторов `[вид] -> (Small, Large)`; одна и та же для серий 0, 1, 2.
const DOMINATOR_SIZES: [(i32, i32); 8] = [
    (127, 127),
    (110, 127),
    (70, 100),
    (60, 90),
    (45, 65),
    (40, 60),
    (130, 160),
    (40, 60),
];

pub fn size_class(
    look: &ShipLook,
    owner: u8,
    block: Option<(i32, i32)>,
    flagship: bool,
) -> (i32, i32) {
    if let Some((s, l)) = block
        && s > 0
        && l > 0
    {
        return (s, l);
    }
    if look.label == 5 {
        return (40, 50);
    }
    if look.script_chameleon {
        return (50, 80);
    }
    let hull = look.hull.unwrap_or_default();
    let (masked, mask_kind) = look.mask();
    if look.hull.is_some() && hull.kind == 9 && !masked {
        return (50, 80);
    }
    // Хамелеон игрока или доминатор: размер по таблице доминаторов.
    // Таблица одна для серий 0, 1, 2, поэтому нужен только вид.
    let dom_kind = if masked {
        Some(mask_kind)
    } else if look.label == 0 {
        look.dominator.map(|(kind, _series)| kind)
    } else {
        None
    };
    if let Some(kind) = dom_kind
        && let Some(&sizes) = DOMINATOR_SIZES.get(usize::from(kind))
    {
        return sizes;
    }
    if look.is_station() {
        return (128, 128);
    }
    // Фэян (3) — производитель корпуса: пираты и военные побольше.
    let fei = hull.owner == 3;
    if owner == 7 && look.pirate_kind != 0 {
        return if fei { (55, 90) } else { (45, 80) };
    }
    if flagship {
        return (80, 130);
    }
    if look.hull.is_none() {
        return (50, 80);
    }
    match hull.kind {
        0 => (50, 80),
        3..=5 => (50, 90),
        2 => {
            if fei {
                (55, 90)
            } else {
                (45, 80)
            }
        }
        1 => (if fei { 55 } else { 45 }, 80),
        _ => (50, 80),
    }
}

/// Размер корабля на экране, пиксели:
/// `round(ln(max(1, вес / 250)) · (Large − Small) / ln 8 + Small)`, половина — к чётному. Корабль без корпуса — `Small`.
/// Станции этим размером не масштабируются: для них возвращается `128` как рудимент, рисовать надо в холсте `.gai`.
pub fn ship_size(look: &ShipLook, owner: u8, block: Option<(i32, i32)>, flagship: bool) -> i32 {
    let (small, large) = size_class(look, owner, block, flagship);
    interpolate_size(look, small, large)
}

fn interpolate_size(look: &ShipLook, small: i32, large: i32) -> i32 {
    let Some(h) = look.hull else {
        return small;
    };
    let ratio = (f64::from(h.weight) / 250.0).max(1.0);
    let size = ratio.ln() * f64::from(large - small) / 8f64.ln() + f64::from(small);
    size.round_ties_even() as i32
}

/// Пары `SizeSmall`, `SizeLarge` блоков графики под `path` дерева `Data.SE`.
fn collect_sizes(
    tree: &crate::cfgtree::CfgTree,
    path: &str,
    out: &mut std::collections::BTreeMap<String, (i32, i32)>,
) {
    let size = |key: &str| (tree.get(key)).and_then(|v| v.trim().parse::<i32>().ok());
    if let (Some(s), Some(l)) = (size("SizeSmall"), size("SizeLarge"))
        && s > 0
        && l > 0
    {
        out.insert(path.to_lowercase(), (s, l));
    }
    for (name, node) in &tree.items {
        if let crate::cfgtree::CfgNode::Block(b) = node {
            let sub = if path.is_empty() {
                name.clone()
            } else {
                format!("{path}.{name}")
            };
            collect_sizes(b, &sub, out);
        }
    }
}

impl crate::model::World {
    /// Размеры графики кораблей — из `Main.dat` установки; зовёт сервер, когда поставил дерево.
    pub fn load_graph_sizes(&mut self) {
        let mut sizes = std::collections::BTreeMap::new();
        if let Some(se) = self.cfg_main.block("Data.SE") {
            collect_sizes(se, "", &mut sizes);
        }
        self.graph_sizes = std::sync::Arc::new(sizes);
    }

    /// Размер корабля на экране, пиксели: сперва `SizeSmall` и `SizeLarge` его графики — их ставят моды.
    pub fn screen_size(&self, s: &crate::model::Ship) -> i32 {
        let owner = s.owner.clamp(0, 255) as u8;
        let block = if self.graph_sizes.is_empty() {
            None
        } else {
            self.graph_sizes.get(&s.graph.to_lowercase()).copied()
        };
        let look = &s.look;
        if !look.mask().0
            && !look.script_chameleon
            && look.hull.is_some_and(|h| h.kind == 9)
            && let Some(r) = s
                .gear
                .equipment
                .iter()
                .find(|it| it.kind == crate::speed::HULL)
                .and_then(|it| it.special.as_ref())
            && let Some(percent) = self
                .special_graph_block(r)
                .and_then(|b| b.get("HullGraphSize"))
                .and_then(|v| v.trim().parse::<i32>().ok())
        {
            let (small, large) = size_class(look, owner, block, s.is_military_flagship());
            let scale =
                |n: i32| (f64::from(n) * f64::from(percent) / 100.).round_ties_even() as i32;
            return interpolate_size(look, scale(small), scale(large));
        }
        ship_size(look, owner, block, s.is_military_flagship())
    }

    /// Замена портрета на панели напарников.
    /// Графика действует также для напарников-станций.
    pub fn panel_partner_image(&self, graph: &str) -> Option<&str> {
        if !(graph.starts_with("Ship.") || graph.starts_with("Ruins.")) {
            return None;
        }
        self.cfg_main
            .get(&format!("Data.SE.{graph}.PanelPartnerImage"))
            .map(str::trim)
            .filter(|v| !v.is_empty())
    }

    pub(crate) fn special_graph_block(
        &self,
        r: &crate::model::ModRef,
    ) -> Option<&crate::cfgtree::CfgTree> {
        // Индекс из старого сейва в другом наборе модов может принадлежать чужому модулю.
        self.module_look_block(r.hash)
            .or_else(|| self.module_look_block(self.template(r)?.hash))
    }
}

/// Предмет в космосе: поля для выбора картинки.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SpaceItem {
    pub id: u32,
    /// Вид предмета.
    pub kind: u8,
    pub x: f64,
    pub y: f64,
    /// «Вес» — поле «размер» предмета.
    pub size: i32,
    /// Производитель (коды владельца).
    pub owner: u8,
    /// Количество (товары, 69, 75).
    pub count: i32,
    /// У товаров — «естественный»; у 69 и 75 — флаг после количества.
    pub flag: bool,
    /// Своя фракция (оборудование).
    pub faction: String,
    /// Имя блока конфига (оборудование).
    pub config_name: String,
    /// Серия доминаторов оборудования: 0 Блазер, 1 Келлер, 2 Террон.
    pub dom_series: u8,
}

/// Имена блоков `Data.SE.Item.<имя>`, из которых клиент берёт картинку (параметр `2Image`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemPic {
    /// Блок, который есть всегда.
    pub block: String,
    /// Блок, который надо взять вместо `block`, если он существует в `Data.SE.Item` (хлам и квестовые предметы
    /// берут блок по имени конфига, `Usl_65`, `NodB`, …).
    pub first: Option<String>,
}

/// Ступень «веса»: до 29 — 0, до 59 — 1, до 99 — 2, иначе 3. У минералов ступеней три: до 29, до 59, иначе.
pub fn item_tier(weight: i32, mineral: bool) -> u32 {
    match weight {
        ..=29 => 0,
        30..=59 => 1,
        60..=99 if !mineral => 2,
        _ if mineral => 2,
        _ => 3,
    }
}

/// «Остаток от деления без искажения»: `(id · 25457 mod 2³²) mod n`.
pub fn item_variant(id: u32, n: u32) -> u32 {
    id.wrapping_mul(25457) % n
}

pub fn item_pic(it: &SpaceItem) -> ItemPic {
    let goods = it.kind <= 7;
    let equip = !goods;
    let mut first = None;
    // Правила 1–3: сверху вниз, но хлам с блоком конфига — только «если блок есть», иначе проваливается ниже.
    match it.kind {
        71 => {
            // Приоритет микромодуля неизвестен: берём по весу (спецификация этого не уточняет).
            let tier = 1 + item_tier(it.size, true).min(2);
            return ItemPic {
                block: format!("mm_{tier}"),
                first: None,
            };
        }
        24 => {
            return ItemPic {
                block: "Bomb".into(),
                first: None,
            };
        }
        70 if !it.config_name.is_empty() => first = Some(it.config_name.clone()),
        72 => {
            return ItemPic {
                block: "Cistern".into(),
                first: None,
            };
        }
        _ => {}
    }
    let t = item_tier(it.size, goods);
    let block = if goods && it.flag {
        format!("m{t}_{}", item_variant(it.id, 3))
    } else if it.kind == 69 && it.flag {
        format!("n{t}_{}", it.id % 5)
    } else if it.kind == 75 && it.flag {
        format!("{}{t}_{}", it.config_name, it.id % 5)
    } else if equip && !it.faction.is_empty() {
        format!("{}{t}", it.faction)
    } else if equip && it.owner == 5 {
        let prefix = match it.dom_series {
            0 => "db",
            1 => "dk",
            _ => "dt",
        };
        format!("{prefix}{t}")
    } else {
        format!("c{t}_{}", item_variant(it.id, 8))
    };
    ItemPic { block, first }
}
