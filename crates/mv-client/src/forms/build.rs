use super::{Form, Kind, Node, NodeId};
use crate::forms::SplitNl;
use mv_data::cfg::BlockPar;
use mv_data::cfg::Cfg;

/// Вид элемента по имени блока; `None` — не элемент.
pub fn kind_of(name: &str) -> Option<Kind> {
    Some(match name {
        "Panel" | "PanelScrollBar" => Kind::Panel,
        "Image" | "SimpleImage" | "TransImage" | "AlphaImage" | "AImage" | "GI"
        | "InfiniteImage" => Kind::Image,
        "GraphButton" => Kind::Button,
        "Label" => Kind::Label,
        "GAI" | "GAIFile" => Kind::Gai,
        "GraphBuf" => Kind::GraphBuf,
        "Zone" => Kind::Zone,
        "Window" => Kind::Window,
        "Frame" => Kind::Frame,
        // Прочие виды списка элементов (`mv_core::ml::ELEMENTS`, общий с миром: номера элементов у обоих одни).
        n if mv_core::ml::is_element(n) => Kind::Other(name.to_string()),
        _ => return None,
    })
}

/// Блоки кода сценария: не элементы; непустой — бит вида кода у элемента-родителя.
fn is_code(name: &str) -> bool {
    mv_core::ml::code_kind(name).is_some()
}

/// Целые через запятую.
pub fn ints(s: &str) -> Vec<i32> {
    s.split(',')
        .filter_map(|v| v.trim().parse::<f64>().ok())
        .map(|v| v as i32)
        .collect()
}

/// «Да» общего разбора.
pub fn yes(s: Option<&str>) -> bool {
    matches!(
        s.map(str::trim),
        Some("Yes" | "yes" | "True" | "true" | "TRUE" | "1")
    )
}

/// Собрать экран `ML.<screen>`; `None` — блока нет.
pub fn build(cfg: &Cfg, screen: &str) -> Option<Form> {
    let path = format!("ML.{screen}");
    let b = cfg.main.block(&path)?;
    let own = cfg.main.find(&path).is_some_and(|it| it.is_added());
    let mut f = Form {
        screen: screen.to_string(),
        nodes: vec![],
        size: (1024, 768),
        events: vec![],
        hover: None,
        pressed: None,
        up_pass: None,
        mouse: (-1, -1),
        hits: Default::default(),
        shown_card: None,
        memo: Default::default(),
        ui_orig: Default::default(),
        ui_was: None,
        code_ev: Vec::new(),
        code_hover: Vec::new(),
        drawn: Default::default(),
        free: Default::default(),
    };
    // Корень экрана — во весь экран; слой содержимого — блок `Panel` (п. 4), размер ставится всегда.
    let root = f.add(Kind::Panel, None);
    f.nodes[root].name = "Root".into();
    // Форма квеста переключает стили и после загрузки, в том числе из главного меню.
    if screen == "PlanetQuest" {
        for name in ["QTextColor", "Style.QTextColor"] {
            for (k, v) in style(cfg, name) {
                f.nodes[root].p.insert(format!("QTextColor.{k}"), v);
            }
        }
    }
    if let Some(p) = b.block("Panel") {
        let id = f.add(Kind::Panel, Some(root));
        node_from(&mut f, cfg, p, id, own);
    }
    for name in ["PM_DateNew", "PM_DateNextImage"] {
        for id in 0..f.nodes.len() {
            if f.nodes[id].name == name {
                f.nodes[id].active = false;
            }
        }
    }
    Some(f)
}

// У квеста из меню нет сервера. Код кнопки оформления может менять
// только местную раскладку формы (см. pquest::style_code).
fn append_code(out: &mut String, b: &BlockPar) {
    for it in &b.items {
        match &it.value {
            mv_data::cfg::Value::Param(v) => out.push_str(v),
            mv_data::cfg::Value::Block(sub) => {
                out.push('{');
                append_code(out, sub);
                out.push('}');
            }
        }
    }
}

fn children(f: &mut Form, cfg: &Cfg, b: &BlockPar, parent: NodeId, own: bool) {
    // Новый элемент мода — после всех элементов игры.
    for (name, cb, added) in b.blocks_marked() {
        let own = own || added;
        match kind_of(name) {
            Some(k) => {
                let id = f.add(k, Some(parent));
                node_from(f, cfg, cb, id, own);
                // GAI и GAIFile имеют один Kind, но GAIFile не читает PosAutoCorrection.
                if name == "GAIFile" {
                    f.nodes[id].p.remove("PosAutoCorrection");
                }
            }
            None if is_code(name) => {
                if let Some(k) = mv_core::ml::code_kind(name).filter(|_| !cb.items.is_empty()) {
                    let screen: std::sync::Arc<str> = f.screen.as_str().into();
                    let n = &mut f.nodes[parent];
                    let bits = n.code.as_ref().map_or(0, |c| c.2) | (1 << k);
                    n.code = Some((screen, parent as u32, bits));
                }
            }
            None => children(f, cfg, cb, parent, own),
        }
    }
}

/// Параметры стиля `ML.<имя>` — для узлов, которые строит код.
pub fn style(cfg: &Cfg, name: &str) -> std::collections::HashMap<String, String> {
    cfg.main
        .block(&format!("ML.{}", name.trim()))
        .map(|sb| {
            sb.items
                .iter()
                .filter_map(|it| Some((it.name.clone(), it.value.as_param()?.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

/// Узел из блока: дети, затем стиль и свои параметры. Кнопка из блока мода (`own`) помечена `MvOwn`:
/// обработчиков экрана у неё нет.
fn node_from(f: &mut Form, cfg: &Cfg, b: &BlockPar, id: NodeId, own: bool) {
    children(f, cfg, b, id, own);
    let mut p = std::collections::HashMap::new();
    if let Some(style) = b.get("Style")
        && let Some(sb) = cfg.main.block(&format!("ML.{}", style.trim()))
    {
        let label = matches!(f.nodes[id].kind, Kind::Label);
        for it in &sb.items {
            // Тень и обводка надписи из стиля не читаются.
            let skip =
                label && (it.name.starts_with("TextBorder") || it.name.starts_with("TextShadow"));
            if let (Some(v), false) = (it.value.as_param(), skip) {
                p.insert(it.name.clone(), v.to_string());
            }
        }
    }
    let mut text = Vec::new();
    for it in &b.items {
        if let Some(v) = it.value.as_param() {
            if it.name == "Text" {
                text.push(v.to_string());
            }
            p.insert(it.name.clone(), v.to_string());
        }
    }
    // Подпись кнопки — одна строка: ключ `Lang.dat` заменяется первой записью.
    if let Some(c) = p.get("Caption").cloned() {
        let t = cfg.lang.get(c.trim()).map_or(c, str::to_string);
        p.insert("CaptionText".into(), t);
    }
    if f.screen == "PlanetQuest"
        && b.get("Name").is_some_and(|s| s.starts_with("Style"))
        && let Some(code) = b.block("OnPressCode")
    {
        append_code(p.entry("MvQuestStyleCode".into()).or_default(), code);
    }
    let n = &mut f.nodes[id];
    if own && n.kind == Kind::Button {
        p.insert("MvOwn".into(), "True".into());
    }
    n.p = p.into();
    n.text = lang_lines(cfg, &text);
    common(cfg, n);
}

fn common(cfg: &Cfg, n: &mut Node) {
    if let Some(v) = n.param("Pos").map(str::to_string) {
        let parts: Vec<&str> = v.split(',').collect();
        let num = |i: usize| parts.get(i).and_then(|x| x.trim().parse::<f64>().ok());
        n.pos = (num(0).unwrap_or(0.0) as i32, num(1).unwrap_or(0.0) as i32);
        if let Some(d) = parts.get(2) {
            n.depth = depth(cfg, d);
        }
    }
    if let Some(d) = n.param("PosZ").map(str::to_string) {
        n.depth = depth(cfg, &d);
    }
    let pair = |v: Option<&str>| {
        let v = v.map(ints).unwrap_or_default();
        (
            v.first().copied().unwrap_or(0),
            v.get(1).copied().unwrap_or(0),
        )
    };
    n.size = pair(n.param("Size"));
    n.sme = pair(n.param("Sme"));
    n.name = n.param("Name").unwrap_or("").trim().to_string();
    // `Active` выключает только ровно `False`.
    n.active = n.param("Active").map(str::trim) != Some("False");
    n.btn.down = yes(n.param("Down"));
    n.btn.disable = yes(n.param("Disable"))
        && matches!(
            n.param("Kind").map(str::trim),
            Some("Disable" | "FixDisable")
        );
}

/// Глубина: имя из блока `ZPos`, иначе число, дробное — по цифрам.
fn depth(cfg: &Cfg, s: &str) -> f64 {
    let s = s.trim();
    mv_data::sav::by_digits(cfg.main.get(&format!("ZPos.{s}")).unwrap_or(s))
}

/// Текст надписи: склеенный текст — ключ `Lang.dat`, тогда строки — все записи ключа `ключ:0`, `ключ:1`… (у блока —
/// его строки по порядку); иначе строки как есть.
pub fn lang_lines(cfg: &Cfg, lines: &[String]) -> Vec<String> {
    let key = lines.concat();
    let key = key.trim();
    if key.is_empty() {
        return vec![];
    }
    if let Some(v) = joined(&cfg.lang, key) {
        return v.split_nl().map(str::to_string).collect();
    }
    if let Some(b) = cfg.lang.block(key) {
        return b.params().map(|(_, v)| v.to_string()).collect();
    }
    lines.to_vec()
}

/// Текст ключа `Lang.dat` или `None`. Ключ из нескольких строк (`ключ:0`, `ключ:1`…) — все строки через перевод
/// строки, как `World::lines` у сервера: дерево по ключу без номера отдаёт только первую. Ключ с номером (`ключ:1`) —
/// одна эта строка. Короткие подписи ([`as_is`]) игра читает иначе — [`lang_as_is`].
pub fn lang(cfg: &Cfg, key: &str) -> Option<String> {
    lang_of(&cfg.lang, key)
}

/// Текст ключа «как есть»: только первая запись ключа, ключа нет — `[ключ]`.
pub fn lang_as_is(cfg: &Cfg, key: &str) -> String {
    first_of(&cfg.lang, key.trim())
}

fn first_of(tree: &BlockPar, key: &str) -> String {
    tree.get(key)
        .map_or_else(|| format!("[{key}]"), str::to_string)
}

/// Ключи, которые игра читает «как есть»: подсказки, расы, экономика, доминаторы, награды, строки
/// приказов, подсказки торговли. Где у ключа ищут варианты или его наличие, ключ сюда не входит: такое место само зовёт
/// [`lang_as_is`] (`FormGameEnd.WinPirate<n>`).
fn as_is(key: &str) -> bool {
    const GROUPS: [&str; 7] = [
        "Help.",
        "Race.Name.",
        "Economy.",
        "ShipType.Dominator.",
        "Reward.",
        "ShipInfo.Order.",
        "ShipInfo.Space",
    ];
    GROUPS.iter().any(|g| key.starts_with(g)) || key.starts_with("FormGS.") && key.ends_with("Help")
}

fn lang_of(tree: &BlockPar, key: &str) -> Option<String> {
    let key = key.trim();
    if as_is(key) {
        return Some(first_of(tree, key));
    }
    joined(tree, key)
}

/// Все записи ключа через перевод строки; ключ с номером — одна запись.
fn joined(tree: &BlockPar, key: &str) -> Option<String> {
    let first = tree.get(key)?;
    if key
        .rsplit(['.', '/', '\\'])
        .next()
        .is_some_and(|c| c.contains(':'))
        || tree.get(&format!("{key}:1")).is_none()
    {
        return Some(first.to_string());
    }
    let v: Vec<&str> = (0..)
        .map_while(|i| tree.get(&format!("{key}:{i}")))
        .collect();
    Some(v.join("\n"))
}
