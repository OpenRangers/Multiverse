//! Значок и название предметов видов 69–72, 74 и 75: протоплазма,
//! бесполезный предмет (посылка квеста на доставку, обломки доминаторов), микромодуль, цистерна, карта сокровищ,
//! счётный предмет. Их поля знает только мир, поэтому ключ значка (без окончания `i` / `a` / `s`) и строку названия
//! собирает сервер.
//!
//! Наличие картинки `…s` проверяем по каталогу установки. Свой блок конфига предмета-цистерны не ведётся; `NamePrefix` и `Color` имени модуля
//! читаются из шаблона. Без них используются название модуля и цвет по ступени приоритета. У счётного предмета
//! данные привязки берутся по номеру предмета.

use crate::model::*;

impl MicroTpl {
    /// В немецком переводе SRU переведено имя метки брони. В описании
    /// уменьшения массы попала метка защиты. Исправляем только в тексте,
    /// если исходной метки нет в параметрах самого модуля.
    fn fix_bonus_labels(&self, text: &mut String) {
        if self.bon.contains_key("bonHull")
            && !self.bon.contains_key("bonSchiff")
            && text.contains("<bonSchiff>")
        {
            *text = text.replace("<bonSchiff>", "<bonHull>");
        }
        if self.bon.contains_key("bonMass")
            && !self.bon.contains_key("bonDef")
            && text.contains("Schiffsmasse: <bonDef>")
        {
            *text = text.replace("Schiffsmasse: <bonDef>", "Schiffsmasse: <bonMass>");
        }
    }

    pub(crate) fn fill_bonus_labels(&self, text: &mut String) {
        self.fix_bonus_labels(text);
        for (key, &value) in &self.bon {
            let label = format!("<{key}>");
            if text.contains(&label) {
                let n = crate::rewards::bonus_number(key, value);
                *text = text.replace(&label, &crate::talk::yellow(&n));
            }
        }
    }
}

pub const PROTOPLASM: u8 = 69;
pub const USELESS: u8 = 70;
pub const MODULE: u8 = 71;
pub const CISTERN: u8 = 72;
pub const TREASURE_MAP: u8 = 74;
pub const COUNTABLE: u8 = 75;

/// Ступень значка стопки по числу: 0…19 — 0, 20…39 — 1, 40…59 — 2, 60…79 — 3, иначе 4.
fn stack_tier(n: i32) -> u8 {
    match n {
        ..=19 => 0,
        20..=39 => 1,
        40..=59 => 2,
        60..=79 => 3,
        _ => 4,
    }
}

/// Ступень приоритета модуля: 0…30 — 3, 31…69 — 2, 70…100 — 1, иное — 3.
pub fn module_tier(priority: i32) -> u8 {
    match priority {
        31..=69 => 2,
        70..=100 => 1,
        _ => 3,
    }
}

/// Цвет имени модуля по ступени: 1 — синий, 2 — жёлтый, 3 — красный.
pub fn tier_color(tier: u8) -> &'static str {
    match tier {
        1 => "17,139,255",
        2 => "255,240,100",
        _ => "255,0,0",
    }
}

/// Блок `UselessItems.<блок>` бесполезного предмета — имя предмета.
fn useless_block(it: &GearItem) -> &str {
    &it.name
}

/// Модуль предмета для текста карточки: число (у добавочного), блок `MicroModuls` и «раздельные числа».
struct ModLook<'a> {
    link: &'a ModRef,
    count: i32,
    block: Option<&'a crate::cfgtree::CfgTree>,
    /// `SeparatedNumbers` ≠ 0 (моды): метки текста модуля — его собственные числа, в общие он не входит.
    separate: bool,
}

impl World {
    /// Шаблон микромодуля предмета вида 71 (`mm.index` — место в общем списке с 1).
    fn look_module(&self, it: &GearItem) -> Option<&crate::shopdata::MicroModule> {
        let r = it.mm?;
        self.rules
            .shop
            .modules
            .get(usize::try_from(r.index - 1).ok()?)
    }

    pub(super) fn module_look_block(&self, hash: u32) -> Option<&crate::cfgtree::CfgTree> {
        let blocks = self.cfg_lang.block("MicroModuls")?;
        blocks.items.iter().find_map(|(key, node)| {
            if let crate::cfgtree::CfgNode::Block(block) = node
                && crate::scripts::api_more6::module_block_hash(key) == hash
            {
                Some(block)
            } else {
                None
            }
        })
    }

    /// `KindGraph` модуля — как записан в `Lang.dat` (номер, буква, слово); без него и без `Lang.dat` — номер шаблона,
    /// нет и его — `1`.
    pub(crate) fn kind_graph(&self, r: &ModRef) -> String {
        let module = self.rules.shop.module_by(r);
        module
            .and_then(|m| self.module_look_block(m.hash))
            .and_then(|b| b.get("KindGraph"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| module.map_or(1, |m| m.kind_graph.max(1)).to_string())
    }

    /// Имя блока модуля в `MicroModuls` по хэшу.
    fn module_block_key(&self, hash: u32) -> Option<&str> {
        let blocks = self.cfg_lang.block("MicroModuls")?;
        blocks.items.iter().find_map(|(key, node)| {
            (matches!(node, crate::cfgtree::CfgNode::Block(_))
                && crate::scripts::api_more6::module_block_hash(key) == hash)
                .then_some(key.as_str())
        })
    }

    /// Метка микромодуля на предмете видов 42…68: ключ картинки модуля
    /// с окончанием `Set` — `Bm.Micromoduls.2MM<KindGraph или ступень>_Set`; модуля нет — `None`.
    pub fn module_set_icon(&self, it: &GearItem) -> Option<String> {
        if !(42..=68).contains(&it.kind) {
            return None;
        }
        let m = self.look_module(it)?;
        let g = if m.kind_graph > 0 {
            m.kind_graph.to_string()
        } else {
            module_tier(m.priority).to_string()
        };
        Some(format!("Bm.Micromoduls.2MM{g}_Set"))
    }

    /// Картинка особого модуля. Для оборудования поиск
    /// передаёт её номер плюс один вместо ключа. Уровень вещи остаётся прежним.
    pub(crate) fn special_icon(&self, it: &GearItem) -> Option<(String, Option<u8>)> {
        let m = self.module_tpl(it.special.as_ref()?)?;
        let (key, image) = match it.kind {
            43..=49 => {
                let gear = crate::ai::shop::GEAR_BLOCKS[usize::from(it.kind - 43)];
                match u8::try_from(m.kind_graph) {
                    Ok(n @ 1..=254) => (format!("Bm.Items.2{gear}{n}"), Some(n + 1)),
                    // Картинка модуля мода бывает и буквой.
                    _ => {
                        let g = (self.module_look_block(m.hash)?.get("KindGraph"))
                            .map(str::trim)
                            .filter(|g| !g.is_empty() && *g != "0")?;
                        (format!("Bm.Items.2{gear}{g}"), None)
                    }
                }
            }
            42 | 50..=68 => {
                // У орудия и корпуса KindGraph бывает текстовым (dmg, A…).
                let g = self
                    .module_look_block(m.hash)
                    .and_then(|b| b.get("KindGraph"))
                    .map(str::trim)
                    .filter(|g| !g.is_empty())
                    .map(str::to_owned)
                    .or_else(|| (m.kind_graph > 0).then(|| m.kind_graph.to_string()))?;
                let key = match it.kind {
                    42 => format!("Bm.Items.2Hull_{g}_"),
                    // Своё орудие мода: вид — `W<имя описания>`.
                    crate::custom_weapons::KIND => format!("Bm.Items.2W{}{g}", it.name),
                    k => format!("Bm.Items.2W{:02}{g}", k - 49),
                };
                (key, None)
            }
            _ => return None,
        };
        (self.resource_keys.is_empty() || self.resource_keys.contains(&format!("{key}i")))
            .then_some((key, image))
    }

    /// Ключ для экрана корабля, магазина и трюма. Скриптовый запрос
    /// `item_icon` оставляем отдельным от выбора картинки для клиента.
    ///
    /// Порядок: своё имя блока предмета; картинка особого модуля; у
    /// оборудования — своя фракция, если есть все три картинки `a`, `i`, `s`. Своё имя и фракция бывают у модов — берутся,
    /// только если картинка есть в установке. Ничего не подошло — `None`, значок клиент строит сам.
    pub fn item_view_icon(&self, it: &GearItem) -> Option<String> {
        let has = |key: &str, ends: &[&str]| {
            (ends.iter()).all(|e| self.resource_keys.contains(&format!("{key}{e}")))
        };
        let own = match it.kind {
            8 | 9 => format!("Bm.Items.2{}_", it.name),
            10..=67 | MODULE | CISTERN | crate::storage_page::SATELLITE => {
                format!("Bm.Items.2{}", it.name)
            }
            _ => String::new(),
        };
        if !it.name.is_empty() && !own.is_empty() && has(&own, &["s"]) {
            return Some(own);
        }
        if let Some((key, _)) = self.special_icon(it) {
            return Some(key);
        }
        if (43..=49).contains(&it.kind) && !it.faction.is_empty() {
            let gear = crate::ai::shop::GEAR_BLOCKS[usize::from(it.kind - 43)];
            let key = format!("Bm.Items.2{gear}{}", it.faction);
            if has(&key, &["a", "i", "s"]) {
                return Some(key);
            }
        }
        // Особый корпус, чей модуль без своей картинки.
        if it.kind == crate::speed::HULL && it.hull_kind == 9 && it.special.is_some() {
            return Some("Bm.Items.2Hull_1_".to_owned());
        }
        self.item_icon(it)
    }

    /// Эмблема предмета — ключ картинки `Bm.Race.Emblem.2<имя>`: товар — `None`;
    /// своя фракция — она (картинка — из данных мода, нет — пусто); доминаторский — серия предмета; корпус пиратской
    /// постройки — `PirateClan<раса владельца>`; иначе владелец.
    pub fn item_emblem(&self, it: &GearItem) -> String {
        let races = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
        let race = races.get(usize::from(it.owner)).copied();
        let name = if it.kind <= 7 {
            "None".to_owned()
        } else if !it.faction.is_empty() {
            return self.faction_emblem(&it.faction).unwrap_or_default();
        } else if it.owner == 5 {
            ["Blazer", "Keller", "Terron"][usize::from(it.dom_series.min(2))].to_owned()
        } else if it.kind == crate::speed::HULL && it.pirate_built {
            format!("PirateClan{}", race.unwrap_or_default())
        } else if it.owner == 7 {
            "PirateClan".to_owned()
        } else {
            race.unwrap_or("None").to_owned()
        };
        format!("Bm.Race.Emblem.2{name}")
    }

    /// Ключ шаблона строк карточки, если он не обычный: `TextReplace` особого модуля;
    /// оборудование своей фракции — `Items.<вид>.<фракция>Text`; артефакт мода и артефакт со своим именем блока — его
    /// блок. Обычный шаблон — `None`.
    pub fn item_text_key(&self, it: &GearItem) -> Option<String> {
        let has = |key: &String| self.lines_opt(key).is_some_and(|t| !t.trim().is_empty());
        if (42..=68).contains(&it.kind)
            && let Some(m) = it.special.as_ref().and_then(|r| self.module_tpl(r))
            && !m.text_replace.is_empty()
            && let Some(block) = self.module_block_key(m.hash)
        {
            return Some(format!("MicroModuls.{block}.TextReplace"));
        }
        let key = match it.kind {
            43..=49 if !it.faction.is_empty() => {
                let gear = crate::ai::shop::GEAR_BLOCKS[usize::from(it.kind - 43)];
                format!("Items.{gear}.{}Text", it.faction)
            }
            8 | 9 if !it.name.is_empty() => format!("Artefacts.CustomArtefacts.{}.Text", it.name),
            10..=41 if !it.name.is_empty() => format!("Artefacts.{}.Text", it.name),
            _ => return None,
        };
        Some(key).filter(has)
    }

    /// Данные предмета для меток текста карточки: у артефакта мода — его три числа `<Data1…3>` и
    /// строки `<TextData1…3>`, у оборудования, орудия и корпуса скрипта — данные записи скрипта. Метка без скобок и
    /// значение.
    pub fn item_text_data(&self, it: &GearItem) -> Vec<(String, String)> {
        let (nums, strs) = match it.kind {
            8 | 9 => (it.data, it.art_text.clone()),
            42..=68 if it.id != 0 => {
                let link = (self.ai.scripts.scripts.iter())
                    .flat_map(|r| &r.items)
                    .find(|link| link.id == it.id);
                match link {
                    Some(l) => (l.nums, l.strs.clone()),
                    None => return Vec::new(),
                }
            }
            _ => return Vec::new(),
        };
        let nums = (1..)
            .zip(nums)
            .map(|(i, n)| (format!("Data{i}"), n.to_string()));
        let strs = (1..).zip(strs).map(|(i, s)| (format!("TextData{i}"), s));
        nums.chain(strs).collect()
    }

    /// Ключ значка предмета видов 69–72, 74 без окончания; другие виды — `None` (их значок клиент строит сам).
    pub fn item_icon(&self, it: &GearItem) -> Option<String> {
        Some(match it.kind {
            // Вид 68 в CacheData получает имя описания вместо номера. Клиент также
            // использует этот ключ для локализованных названия и текста.
            crate::custom_weapons::KIND if !it.name.is_empty() => {
                format!("Bm.Items.2W{}", it.name)
            }
            PROTOPLASM => format!("Bm.Items.2Nod{}_", stack_tier(it.stack_n())),
            COUNTABLE => format!("Bm.Items.2{}{}_", it.name, stack_tier(it.stack_n())),
            USELESS => {
                let b = useless_block(it);
                if b.is_empty() {
                    return None;
                }
                let key = if b.contains("Remains") {
                    format!("Bm.ItemsUseless.2{b}_{}_", it.dom_series.min(2))
                } else if b.contains("Mimic") {
                    format!("Bm.Items.2{}_", b.get(5..).unwrap_or(b))
                } else {
                    format!("Bm.ItemsUseless.2{b}_")
                };
                if self.resource_keys.is_empty() || self.resource_keys.contains(&format!("{key}s"))
                {
                    key
                } else {
                    "Bm.ItemsUseless.2Usl_FishCont_".to_owned()
                }
            }
            MODULE => {
                let m = self.look_module(it)?;
                if m.kind_graph > 0 {
                    format!("Bm.Micromoduls.2MM{}_", m.kind_graph)
                } else {
                    format!("Bm.Micromoduls.2MM{}_", module_tier(m.priority))
                }
            }
            CISTERN => "Bm.Items.2Cistern_".to_string(),
            TREASURE_MAP => {
                let n = if it.owner <= 2 { 1 } else { 2 };
                format!("Bm.ItemsUseless.2TreasureMap{n}_")
            }
            _ => return None,
        })
    }

    pub fn item_look_text(&self, it: &GearItem) -> Option<String> {
        self.item_look_text_for(it, None)
    }

    /// Имя владельца подставляется при выдаче карточки. Сам текст предмета
    /// в мире остаётся общим, в том числе при передаче другому игроку.
    pub fn item_look_text_for(&self, it: &GearItem, owner: Option<&str>) -> Option<String> {
        const V: &str = "255,240,100";
        let col = |v: &str| format!("<color={V}>{v}</color>");
        let t = |k: &str| self.lines_opt(k).unwrap_or_default();
        let text = match it.kind {
            PROTOPLASM => t("Items.Nod.Text").replace("<N>", &col(&it.stack_n().to_string())),
            COUNTABLE => {
                let mut s = t(&format!("Items.CustomCountables.{}.Text", it.name))
                    .replace("<N>", &col(&it.stack_n().to_string()));
                let record = self
                    .ai
                    .scripts
                    .scripts
                    .iter()
                    .flat_map(|r| &r.items)
                    .find(|link| it.id != 0 && link.id == it.id);
                for i in 0..3 {
                    let number = record
                        .map(|r| col(&r.nums[i].to_string()))
                        .unwrap_or_default();
                    let text = record.map(|r| col(&r.strs[i])).unwrap_or_default();
                    s = s
                        .replace(&format!("<Data{}>", i + 1), &number)
                        .replace(&format!("<TextData{}>", i + 1), &text);
                }
                s
            }
            USELESS => {
                let mut s = if it.text.is_empty() {
                    t(&format!("UselessItems.{}.Text", useless_block(it)))
                } else {
                    it.text.clone()
                };
                for (k, v) in ["<Data1>", "<Data2>", "<Data3>"].into_iter().zip(it.data) {
                    s = s.replace(k, &col(&v.to_string()));
                }
                if let Some(name) = owner
                    && s.contains("<Player>")
                {
                    s = s.replace("<Player>", &col(name));
                }
                s
            }
            MODULE => {
                let m = self.look_module(it)?;
                let mut s = m.text.clone();
                if let Some(tpl) = it.mm.as_ref().and_then(|r| self.template(r)) {
                    tpl.fill_bonus_labels(&mut s);
                }
                s
            }
            CISTERN => t("Items.Cistern.Text")
                .replace("<Fuel>", &col(&it.fuel.to_string()))
                .replace("<Capacity>", &col(&it.cap.to_string())),
            crate::storage_page::SATELLITE => return self.probe_text(it, true),
            TREASURE_MAP => {
                let h = t("Items.TreasureMap.Hint");
                let s = t("Items.TreasureMap.Text");
                let s = if h.is_empty() { s } else { format!("{s} {h}") };
                let planet = it
                    .treasure
                    .as_ref()
                    .and_then(|map| self.planets.get(&map.planet))
                    .map(|p| p.name.as_str());
                let ship = it.treasure.as_ref().map(|map| map.source.as_str());
                let colored = |name: Option<&str>| {
                    name.filter(|s| !s.is_empty()).map_or_else(String::new, col)
                };
                s.replace("<Planet>", &colored(planet))
                    .replace("<Ship>", &colored(ship))
            }
            _ => return None,
        };
        let text = text
            .replace("<clr>", &format!("<color={V}>"))
            .replace("<clrEnd>", "</color>");
        (!text.trim().is_empty()).then_some(text)
    }

    /// Строки зонда: скорости разведки — в карточке (`card`) цветом
    /// значения, в предложении научной базы — без цвета; нулевая — прочерк без цвета.
    pub(crate) fn probe_text(&self, it: &GearItem, card: bool) -> Option<String> {
        const V: &str = "255,240,100";
        let s = it.satellite?;
        let speed = |n: u8| match n {
            0 => "-".to_owned(),
            n if card => format!("<color={V}>{n}</color>"),
            n => n.to_string(),
        };
        let text = self
            .lines_opt(&format!("Items.Satellite.{}.Text", s.kind))?
            .replace("<Water>", &speed(s.speed[0]))
            .replace("<Land>", &speed(s.speed[1]))
            .replace("<Hill>", &speed(s.speed[2]))
            .replace("<clr>", &format!("<color={V}>"))
            .replace("<clrEnd>", "</color>");
        (!text.trim().is_empty()).then_some(text)
    }

    pub fn item_modules_text(&self, it: &GearItem) -> Option<String> {
        const V: &str = "255,240,100";
        // У передатчика (23) — только текст шаблона.
        if !(8..=68).contains(&it.kind) || it.kind == 23 {
            return None;
        }
        let mut s = String::new();
        let weapon = (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&it.kind);
        let look = |link, count| self.mod_look(link, count);
        let special = it.special.as_ref().map(|r| look(r, 1));
        let plain = it.mm.as_ref().map(|r| look(r, 1));
        let extra: Vec<ModLook> = it.extra.iter().map(|(r, n)| look(r, *n)).collect();
        let sum = |key: &str| self.text_bonus(it, special.as_ref(), plain.as_ref(), &extra, key);
        if let Some(m) = &special
            && let Some(t) = self.module_tpl(m.link)
        {
            // «Модификация: …» орудия есть и без описания, но не с пустым именем.
            let title = weapon && t.text_replace.is_empty() && !t.name.is_empty();
            let text = !t.text.trim().is_empty();
            if title || text {
                s.push_str("\n \n");
            }
            if title {
                let w = self.lines("Items.Weapon.WSpecial");
                s.push_str(&format!("{w} <color={V}>{}</color>", t.name));
            }
            if text {
                if title {
                    s.push('\n');
                }
                s.push_str(&self.module_paragraph(it, m, t.text.clone(), 1, &sum));
            }
        }
        // Добавочный модуль того же шаблона, что обычный, уже описан; не пропускают только раздельный.
        let hash = |r: &ModRef| self.module_tpl(r).map_or(r.hash, |m| m.hash);
        let same = it.mm.as_ref().map(hash);
        let extra = (extra.iter())
            .filter(|m| m.separate || same != Some(hash(m.link)))
            .map(|m| (m, m.count));
        // Собственные числа обычного модуля в тексте раздельного — нули (п. 4: коэффициент 0).
        for (m, factor) in plain.iter().map(|m| (m, 0)).chain(extra) {
            let Some(block) = m.block else {
                continue;
            };
            let mut body = String::new();
            for (key, node) in &block.items {
                if key == "ExText"
                    && let crate::cfgtree::CfgNode::Param(line) = node
                {
                    if !body.is_empty() {
                        body.push('\n');
                    }
                    body.push_str(line);
                }
            }
            if body.trim().is_empty() {
                continue;
            }
            s.push('\n');
            s.push_str(&self.module_paragraph(it, m, body, factor, &sum));
        }
        (!s.is_empty()).then_some(s)
    }

    fn mod_look<'a>(&'a self, link: &'a ModRef, count: i32) -> ModLook<'a> {
        let block = self.module_look_block(self.module_tpl(link).map_or(link.hash, |m| m.hash));
        let separate = block
            .and_then(|b| b.get("SeparatedNumbers"))
            .and_then(|n| n.trim().parse::<i32>().ok())
            .is_some_and(|n| n != 0);
        ModLook {
            link,
            count,
            block,
            separate,
        }
    }

    /// Общая метка бонуса `key` в описании модулей. Без раздельных
    /// модулей — сумма особого и добавочных с поправкой акрина. С ними: `О` — сумма обычных, `С` — раздельный особый, `Д` —
    /// `О`, накопленная к раздельному добавочному, и его вклад (остаётся последний); печатается `В − С − Д`, где
    /// `В = О + С + Д` и поправка своя у каждого. Навыки и вместимость стимулятора — ещё и от обычного нераздельного.
    fn text_bonus(
        &self,
        it: &GearItem,
        special: Option<&ModLook>,
        plain: Option<&ModLook>,
        extra: &[ModLook],
        key: &str,
    ) -> i32 {
        let number = crate::speed::bonus_number(key);
        let bon = |m: &ModLook| self.micro.bonus(m.link, key, number);
        let (mut own, mut apart, mut last) = (0, 0, 0);
        if let Some(m) = special {
            *(if m.separate { &mut apart } else { &mut own }) = bon(m);
        }
        for m in extra {
            let b = bon(m).saturating_mul(m.count);
            if m.separate {
                last = own + b;
            } else {
                own += b;
            }
        }
        let f = |b| self.akrin_scaled(it, key, b);
        let sum = f(own + apart + last) - f(apart) - f(last);
        let skill = key.starts_with("bonSkill") || key == "bonStimCapacity";
        sum + plain.filter(|m| skill && !m.separate).map_or(0, bon)
    }

    /// Описание модуля `m` предмета с подставленными числами: у раздельного — его бонусы на `factor` с поправкой акрина,
    /// у прочих — общие `sum`.
    fn module_paragraph(
        &self,
        it: &GearItem,
        m: &ModLook,
        mut body: String,
        factor: i32,
        sum: &dyn Fn(&str) -> i32,
    ) -> String {
        const V: &str = "255,240,100";
        let tpl = self.template(m.link);
        let weapon = (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&it.kind);
        // Один `Penalty` без `Eff` собственные числа не меняет.
        let akrin = (it.mm.as_ref())
            .and_then(|m| self.template(m))
            .and_then(|t| t.bon.get("bonExtraAkrinEff"))
            .is_some_and(|n| *n != 0);
        if let Some(t) = tpl {
            t.fix_bonus_labels(&mut body);
        }
        body = body.replace("<ExCount>", &format!("<color={V}>{}</color>", m.count));
        while let Some(a) = body.find("<bon") {
            let Some(len) = body[a..].find('>') else {
                break;
            };
            let key = body[a + 1..a + len].to_string();
            let v = if m.separate {
                let b = tpl.and_then(|t| t.bon.get(&key)).copied().unwrap_or(0);
                let b = b.saturating_mul(factor);
                if akrin {
                    self.akrin_scaled(it, &key, b)
                } else {
                    b
                }
            } else if weapon
                && matches!(
                    key.as_str(),
                    "bonWEnergy"
                        | "bonWSplinter"
                        | "bonWMissile"
                        | "bonWRadius"
                        | "bonMissileSpeed"
                )
            {
                0
            } else {
                sum(&key)
            };
            // Бонусы акрина здесь — хранимым целым, без записи с сотыми: она только в карточке самого модуля.
            let n = crate::rewards::bonus_number("", v);
            body.replace_range(a..a + len + 1, &format!("<color={V}>{n}</color>"));
        }
        let body = body
            .replace("<clr>", &format!("<color={V}>"))
            .replace("<clrEnd>", "</color>");
        let color = (m.block)
            .and_then(|b| b.get("Color"))
            .filter(|s| !s.is_empty())
            .unwrap_or("255,167,84");
        format!("<color={color}>{body}</color>")
    }

    /// Название предмета видов 69–72, 74 (с разметкой цвета у модуля); другие виды — `None`.
    pub fn item_look_name(&self, it: &GearItem) -> Option<String> {
        let t = |k: &str| self.lines_opt(k).unwrap_or_default();
        Some(match it.kind {
            PROTOPLASM => format!(
                "{} {}",
                t("Items.Nod.Name"),
                t(&format!("Items.Nod.S{}", it.dom_series.min(2)))
            ),
            USELESS => t(&format!("UselessItems.{}.Name", useless_block(it))),
            MODULE => {
                let m = self.look_module(it)?;
                let quoted = if m.name.contains('"') {
                    m.name.clone()
                } else {
                    format!("\"{}\"", m.name)
                };
                let cfg = self.module_look_block(m.hash);
                let prefix = cfg
                    .and_then(|b| b.get("NamePrefix"))
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| t("MicroModuls.Name"));
                let color = cfg
                    .and_then(|b| b.get("Color"))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| tier_color(module_tier(m.priority)));
                format!("{prefix} <color={color}>{quoted}</color>")
            }
            CISTERN => t("Items.Cistern.Name"),
            TREASURE_MAP => t("Items.TreasureMap.Name"),
            COUNTABLE => t(&format!("Items.CustomCountables.{}.Name", it.name)),
            _ => return None,
        })
    }
}
