use super::mp_atlas::{Atlas, Deco, State};
use super::msgbox::Icon;
use crate::forms::SplitNl;
use crate::forms::{Event, Form, Kind, NodeId, Rect, build, res::Res};
use crate::matrixnet::battle_mods::BattleMods;
use mv_data::cfg::Cfg;
pub use mv_data::modinfo::Mod;
use mv_data::modinfo::{current, mod_from_info, read_mod, read_text, scan};
use mv_media::aft::{self, Font};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Ширина списка и поля имени и описания.
const W: i32 = 569;
const TEXT_W: i32 = 512;
/// Полоса прокрутки: `RectBarY` от окна.
const BAR: (i32, i32, i32, i32) = (867, 50, 888, 578);
/// Колесо — ±2 строки `Font.2Ranger`.
const WHEEL: i32 = super::settings::WHEEL;
const TABS: usize = 11;
const TAB_NORMAL: &str = "88,229,255";
const ACTIVE: &str = "0,255,0";
const PROBLEM: &str = "255,150,50";
const CRITICAL: &str = "255,0,0";
const NAME: &str = "255,234,118";
const DESC: &str = "205,205,205";
const VALUE: &str = "255,240,100";
/// Вкладка модов планетарных боёв; метка вида мода — ширина и цвет надписи, как на экране боёв.
const BATTLE: &str = "Планетарные бои";
const TAG_W: u32 = 54;
const TAG_TEXT: &str = "6,22,34";
const TAG_KEYS: [&str; 2] = ["Mv.Mods.TagBattle", "Mv.Mods.TagLook"];
/// Левый край метки вида: левее кнопки «Проблемы»; ширина имени мода — до неё.
const TAG_X: i32 = 514 - 4 - TAG_W as i32;

/// Мегабайты для подписи (не меньше 1).
fn mb(b: u64) -> u64 {
    (b >> 20).max(1)
}

/// Моды сервера в список окна: найденный в папке — помечается, ненайденный — строкой по описанию сервера (выключен).
pub fn merge_remote(
    mut mods: Vec<Mod>,
    mut on: Vec<bool>,
    offer: Option<&crate::modsync::Offer>,
    lang: &str,
) -> (Vec<Mod>, Vec<bool>, Vec<Option<Remote>>) {
    let mut remote = vec![None; mods.len()];
    let Some(o) = offer else {
        return (mods, on, remote);
    };
    let same = |a: &str, b: &str| {
        let key = |s: &str| s.replace('/', "\\").to_lowercase();
        key(a) == key(b)
    };
    for m in &o.mods {
        let (total, need) = o.size.get(m).copied().unwrap_or((0, 0));
        match mods.iter().position(|x| same(&x.path, m) && !x.missing) {
            Some(i) => {
                remote[i] = Some(Remote {
                    total,
                    need,
                    local: true,
                });
            }
            None => {
                let md = o
                    .info
                    .get(m)
                    .map(|t| mod_from_info(m, t, lang))
                    .unwrap_or_else(|| Mod {
                        path: m.clone(),
                        ..Mod::default()
                    });
                // У мода только со скриптами нет ни ModuleInfo, ни
                // обычных признаков папки для scan. Если хаб подтвердил
                // все его файлы, он уже установлен. Сохраняем выбор.
                let local = total > 0 && need == 0;
                let status = Some(Remote { total, need, local });
                if let Some(i) = mods.iter().position(|x| same(&x.path, m)) {
                    mods[i] = md;
                    on[i] &= local;
                    remote[i] = status;
                } else {
                    mods.push(md);
                    on.push(false);
                    remote.push(status);
                }
            }
        }
    }
    (mods, on, remote)
}

/// Порядок scan при равном приоритете, в том числе для добавленных хабом строк.
fn ordered_selection(mods: &[Mod], on: &[bool], game: Option<&Path>) -> Vec<String> {
    let dir = game.map(mv_data::install::mods_dir);
    let mut paths: Vec<_> = mods
        .iter()
        .zip(on)
        .filter(|(_, on)| **on)
        .map(|(m, _)| {
            let path = dir
                .as_ref()
                .filter(|_| mv_proto::mod_path_parts(&m.path).is_some())
                .and_then(|dir| mv_data::install::mod_on_disk(dir, &m.path))
                .unwrap_or_else(|| m.path.replace('/', "\\"));
            (m.priority, path)
        })
        .collect();
    paths.sort();
    paths.into_iter().map(|(_, p)| p).collect()
}

/// Файл выбора своей папки пользователя.
fn own_cfg() -> Option<PathBuf> {
    super::main_menu::profile_dir().map(|p| p.join("ModCFG.txt"))
}

pub fn startup_choice(game: &Path) -> Vec<String> {
    own_choice(game).unwrap_or_else(|| present(game, mv_data::install::mods_from_cfg(game)))
}

/// Папка мода `m` в папке модов `dir`; имя мода приходит и от сервера, поэтому сетевой путь и путь наружу — `None`.
pub fn mod_dir(dir: &Path, m: &str) -> Option<PathBuf> {
    mv_proto::mod_path_parts(m).map(|p| p.iter().fold(dir.to_path_buf(), |d, x| d.join(x)))
}

/// Список пакетов языка клиента нужен и фоновым проверкам библиотеки. На выбор языка
/// действуют те же запасные варианты, что при открытии данных.
static LANGUAGE_FILE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn select_language(game: &Path, lang: &str) {
    let file = mv_data::Install::open_with_mods(game, lang, &[])
        .ok()
        .and_then(|i| i.lang_file);
    if let Ok(mut current) = LANGUAGE_FILE.lock() {
        *current = file;
    }
}

pub fn language_file() -> Option<String> {
    LANGUAGE_FILE
        .lock()
        .ok()
        .and_then(|current| current.clone())
}

/// Пакет мода из общего списка или списка выбранного языка, а на диске его
/// нет: с таким модом данные не откроются. Пакеты вне папки модов не проверяются.
pub fn lacks_package(dir: &Path, m: &str, lang_file: Option<&str>) -> Option<String> {
    let at = |rel: &str| dir.join(rel.replace('\\', "/"));
    std::iter::once("INSTALL.TXT")
        .chain(lang_file)
        .find_map(|f| {
            let text = std::fs::read(mod_dir(dir, m)?.join(f)).ok()?;
            let text = mv_data::install::decode_text(&text);
            text.lines().find_map(|l| {
                let (k, v) = l.trim().split_once('=')?;
                let v = v.trim().replace('/', "\\");
                if !k.trim().eq_ignore_ascii_case("Package")
                    || !v.get(..5)?.eq_ignore_ascii_case("Mods\\")
                {
                    return None;
                }
                (!at(&v[5..]).is_file()).then_some(v)
            })
        })
}

/// Моды, с которыми данные откроются: без пакета, названного в самом моде, клиент закрывался бы при каждом запуске. Пропущенный — строкой в журнал, выбор игрока в файле прежний.
fn openable(game: &Path, list: Vec<String>) -> Vec<String> {
    let dir = mv_data::install::mods_dir(game);
    let lang_file = language_file();
    let keep = |m: &String| match lacks_package(&dir, m, lang_file.as_deref()) {
        Some(p) => {
            eprintln!("моды: у «{m}» нет пакета {p} — мод пропущен");
            false
        }
        None => true,
    };
    list.into_iter().filter(keep).collect()
}

/// Свой выбор окна (`ModCFG.txt` своей папки), если он записан: моды, которых нет в папке модов, пропускаются. Папка
/// модов — установки или своя папка модов сервера.
pub fn own_choice(game: &Path) -> Option<Vec<String>> {
    let list = own_cfg()
        .and_then(|p| std::fs::read(p).ok())
        .map(|d| current(&read_text(&d)))?;
    Some(present(game, list))
}

/// Из выбора `list` — моды, с которыми данные откроются: папка есть и пакеты на месте. Прочие — строкой в журнал.
fn present(game: &Path, list: Vec<String>) -> Vec<String> {
    let dir = mv_data::install::mods_dir(game);
    let list = list.into_iter().filter(|m| {
        let ok = mod_dir(&dir, m).is_some_and(|d| d.is_dir());
        if !ok {
            eprintln!("моды: «{m}» из ModCFG.txt нет в папке модов — пропущен");
        }
        ok
    });
    openable(game, list.collect())
}

/// Свой выбор окна, как записан: и моды, которых сейчас нет в папке модов.
pub fn own_line() -> Option<Vec<String>> {
    let text = read_text(&std::fs::read(own_cfg()?).ok()?);
    Some(current(&text))
}

/// Моды партии сохранения `path`, которых нет среди включённых: загрузка открыла бы её без них, молча.
/// Файл своего набора не называет — пусто.
pub fn save_lacks(path: &Path) -> Vec<String> {
    let on = mv_data::install::network_choice().unwrap_or_default();
    lacking(mv_server::savegame::mods_of(path).unwrap_or_default(), &on)
}

fn lacking(want: Vec<String>, on: &[String]) -> Vec<String> {
    let key = |m: &str| m.replace('\\', "/").to_lowercase();
    let on: std::collections::HashSet<String> = on.iter().map(|m| key(m)).collect();
    want.into_iter().filter(|m| !on.contains(&key(m))).collect()
}

/// Вопрос перед загрузкой сохранения, модов которого `lacks` нет среди включённых: первые имена и сколько ещё.
pub fn lacks_text(lacks: &[String]) -> String {
    const NAMES: usize = 5;
    let name = |m: &String| m.rsplit(['\\', '/']).next().unwrap_or(m).to_string();
    let mut list = (lacks.iter().take(NAMES).map(name).collect::<Vec<_>>()).join(", ");
    if lacks.len() > NAMES {
        list.push_str(&format!(" и ещё {}", lacks.len() - NAMES));
    }
    format!(
        "В этой партии есть моды, которые сейчас не включены: {list}.\n\nБез них партия может работать неправильно. \
         Включить их можно в главном меню: «Модификации».\n\nВсё равно загрузить?"
    )
}

/// Байты своего `ModCFG.txt`: UTF-8 с меткой — в 1251 нет букв
/// вроде «é», и такой мод после перезапуска выпадал.
fn choice_bytes(paths: &[String]) -> Vec<u8> {
    format!("\u{feff}CurrentMod={}\r\n", paths.join(", ")).into_bytes()
}

/// Записать свой выбор (`ModCFG.txt` своей папки, как «Применить»): моды по порядку.
pub fn save_choice(paths: &[String]) -> Result<(), String> {
    write_set("ModCFG.txt", paths)
}

/// Набор партии, который игрок включил ради неё: своего выбора он не меняет, а сохранение той же партии
/// потом берёт его само ([`crate::modsync::use_saved`]).
pub fn save_party(paths: &[String]) -> Result<(), String> {
    write_set(PARTY_CFG, paths)
}

/// Набор последней партии с чужим набором, если такая была.
pub fn party_line() -> Option<Vec<String>> {
    let p = super::main_menu::profile_dir()?.join(PARTY_CFG);
    Some(current(&read_text(&std::fs::read(p).ok()?)))
}

const PARTY_CFG: &str = "PartyModCFG.txt";

fn write_set(name: &str, paths: &[String]) -> Result<(), String> {
    let p = super::main_menu::profile_dir()
        .ok_or_else(|| format!("Не удалось сохранить {name}. Папка профиля недоступна."))?
        .join(name);
    crate::safe_file::write(&p, &choice_bytes(paths))
        .map_err(|e| format!("Не удалось сохранить {name}. {e}"))
}

/// Группа вкладки: заголовок (у «Не найдено» нет) и моды.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub header: bool,
    pub mods: Vec<usize>,
}

type Tabs = Vec<Option<(String, Vec<Group>)>>;

/// Раскладка модов игры по первым `slots` кнопкам.
fn layout_in(mods: &[Mod], names: [&str; 3], slots: usize) -> Vec<Option<(String, Vec<Group>)>> {
    let [misc_name, missing_name, other_name] = names;
    let missing: Vec<usize> = (0..mods.len()).filter(|&i| mods[i].missing).collect();
    let mut sections: Vec<(String, Vec<usize>)> = vec![];
    // «Разное» тремя частями: распущенные разделы, с именем без раздела, без имени и без раздела.
    let mut misc: [Vec<usize>; 3] = Default::default();
    for (i, m) in mods.iter().enumerate().filter(|(_, m)| !m.missing) {
        if m.section.trim().is_empty() {
            misc[if m.name.is_empty() { 2 } else { 1 }].push(i);
        } else if let Some(s) = sections.iter_mut().find(|s| s.0 == m.section) {
            s.1.push(i);
        } else {
            sections.push((m.section.clone(), vec![i]));
        }
    }
    let sec_of = |i: usize| sections.iter().position(|s| s.1.contains(&i));
    let mut weight: Vec<usize> = sections.iter().map(|s| s.1.len()).collect();
    for (i, m) in mods.iter().enumerate() {
        for d in &m.deps {
            // Ссылка на одноимённые делится между их разделами с округлением вверх: каждому разделу — 1.
            let mut got = std::collections::BTreeSet::new();
            for (j, t) in mods.iter().enumerate() {
                if t.name == *d
                    && let Some(s) = sec_of(j)
                    && sec_of(i) != Some(s)
                    && got.insert(s)
                {
                    weight[s] += 1;
                }
            }
        }
    }
    let mut groups: Vec<(usize, Group)> = vec![];
    for (k, (name, list)) in sections.iter().enumerate() {
        if list.len() == 1 && weight[k] <= 1 {
            misc[0].extend(list);
        } else {
            groups.push((
                weight[k],
                Group {
                    name: name.clone(),
                    header: true,
                    mods: list.clone(),
                },
            ));
        }
    }
    // По убыванию веса, при равном — по названию раздела кодами UTF-16; «Разное» с весом 1 — последнее.
    groups.sort_by(|a, b| {
        (b.0.cmp(&a.0)).then_with(|| a.1.name.encode_utf16().cmp(b.1.name.encode_utf16()))
    });
    misc[0].sort_unstable();
    let misc = misc.concat();
    if !misc.is_empty() {
        groups.push((
            1,
            Group {
                name: misc_name.into(),
                header: true,
                mods: misc,
            },
        ));
    }
    let free = slots - usize::from(!missing.is_empty());
    let mut tabs: Vec<Option<(String, Vec<Group>)>> = vec![None; TABS];
    let mut used = 0;
    let mut rest = groups.into_iter().map(|g| g.1).collect::<Vec<_>>();
    if rest.len() > free {
        let tail = rest.split_off(free - 1);
        for g in rest {
            tabs[used] = Some((g.name.clone(), vec![g]));
            used += 1;
        }
        tabs[used] = Some((other_name.into(), tail));
        used += 1;
    } else {
        for g in rest {
            tabs[used] = Some((g.name.clone(), vec![g]));
            used += 1;
        }
    }
    if !missing.is_empty() {
        let at = if used < slots - 1 { used } else { slots - 1 };
        tabs[at] = Some((
            missing_name.into(),
            vec![Group {
                name: missing_name.into(),
                header: false,
                mods: missing,
            }],
        ));
    }
    tabs
}

/// Первый мод каждой вкладки с нарушенными связями в порядке общего списка: красное имя и «Проблемы» по этой
/// причине получает только он — после него игра остальные моды вкладки на связи не проверяет.
fn first_broken(
    tabs: &[Option<(String, Vec<Group>)>],
    broken: impl Fn(usize) -> bool,
) -> Vec<usize> {
    let first = |groups: &[Group]| {
        let mut list: Vec<usize> = groups.iter().flat_map(|g| g.mods.clone()).collect();
        list.sort_unstable();
        list.into_iter().find(|&i| broken(i))
    };
    (tabs.iter().flatten())
        .filter_map(|(_, groups)| first(groups))
        .collect()
}

/// Мод сервера в списке: байт всего, сколько недостаёт, есть ли мод в папке модов (иначе — только описание).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Remote {
    pub total: u64,
    pub need: u64,
    pub local: bool,
}

/// Кнопка «Скачать всё» и её место над «Отключить все».
const DOWNLOAD: &str = "MvDownloadAll";
const DOWNLOAD_GAP: i32 = 9;

/// Строка мода на экране.
#[derive(Clone, Copy, Debug)]
struct Row {
    m: usize,
    sw: NodeId,
    info: NodeId,
    prob: NodeId,
    name: NodeId,
}

/// Строка мода планетарных боёв: кружок (у мода на диске), «Информация», «Проблемы», имя, «СКАЧАТЬ» (у мода сервера).
#[derive(Clone, Debug)]
struct BattleRow {
    name: String,
    sw: NodeId,
    info: NodeId,
    prob: NodeId,
    title: NodeId,
    get: Option<NodeId>,
}

/// Что сделать владельцу.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Close,
    /// Началась загрузка по кнопке «Скачать всё». За исходом следит меню, даже если окно уже закрыли.
    Download,
    /// Выбор записан и сменился — перезапуск сессии на новых данных.
    Restart,
    /// Сообщение с «ОК»: текст, значок, текст по левому краю.
    Notice(String, Icon, bool),
    Ask(String),
    /// Вопрос о порядке: «ОК» — запись и закрыть, «Отмена» — закрыть.
    AskOrder(String),
    AskDep(String),
    ChooseDep(String, Vec<String>),
}

/// Выбор варианта зависимости: включаемый мод, имя зависимости и её варианты; выбранные за этот щелчок.
#[derive(Default)]
struct DepPick {
    asking: Option<(usize, String, Vec<usize>)>,
    chosen: Vec<(String, usize)>,
}

/// Окно модов поверх формы `ML.ModsManager`.
pub struct Mods {
    cfg: Arc<Cfg>,
    /// Установка игры: какие моды выбора есть на диске.
    game: Option<PathBuf>,
    fonts: [Option<Arc<Font>>; 2],
    pub mods: Vec<Mod>,
    pub on: Vec<bool>,
    /// Список при открытии до примешивания описаний сервера.
    local_mods: Vec<Mod>,
    language: String,
    offer: Option<Arc<crate::modsync::Offer>>,
    /// Моды сервера (по номеру мода).
    pub remote: Vec<Option<Remote>>,
    /// Моды — из скачанной библиотеки сервера, ответил он сейчас или нет.
    library: bool,
    /// Подпись «Скачать всё» на экране (меняется с ходом загрузки).
    download_shown: String,
    /// Выбор при открытии — по порядку файла.
    order: Vec<usize>,
    tabs: Tabs,
    tab: usize,
    search: Option<String>,
    previous_scroll: i32,
    scroll: i32,
    content: i32,
    /// Полоса прокрутки списка: нажатая часть, повтор, таскание бегунка.
    sb: super::textscroll::Sb,
    rows: Vec<Row>,
    /// Моды с нарушенными связями, отмеченные на своих вкладках ([`first_broken`]).
    broken: Vec<usize>,
    /// Кружок или кнопка под мышью: строка, часть (0 — кружок, 1 — «Информация», 2 — «Проблемы»).
    hover: Option<(usize, u8)>,
    pressed: Option<(usize, u8)>,
    /// Ждёт «ОК»: включить, выключить.
    pending: Option<(Vec<usize>, Vec<usize>)>,
    /// Выбор варианта одноимённой зависимости.
    dep: DepPick,
    /// Ответ нажатия на кружок — владельцу при отпускании.
    deferred: Option<Out>,
    caps: std::collections::BTreeMap<String, (i32, i32, u32, u32)>,
    /// Первое открытие на профиле — предупреждение.
    pub warn: Option<String>,
    /// Моды планетарных боёв: группа, номер её вкладки, строки на экране.
    battle: BattleMods,
    battle_tab: usize,
    brows: Vec<BattleRow>,
}

fn matches_mod(query: &str, title: &str, id: &str) -> bool {
    let fields = format!("{title} {id}").replace('\\', "/").to_lowercase();
    query
        .split_whitespace()
        .all(|part| fields.contains(&part.replace('\\', "/").to_lowercase()))
}

impl Mods {
    pub fn open(form: &mut Form, res: &mut Res, game: Option<(&Path, &str)>) -> Self {
        let (mods, order, on) = match game {
            Some((dir, lang)) => {
                let lang_file = install_name(dir, lang);
                let root = mv_data::install::mods_dir(dir);
                let mut mods = scan(&root, lang, &lang_file);
                // Моды с сервера: включён набор сервера, а не свой выбор.
                let text = if crate::modsync::active() {
                    format!("CurrentMod={}", mv_data::install::mod_line(dir))
                } else {
                    own_cfg()
                        .and_then(|p| std::fs::read(p).ok())
                        .or_else(|| std::fs::read(root.join("ModCFG.txt")).ok())
                        .map(|d| read_text(&d))
                        .unwrap_or_default()
                };
                let mut order = vec![];
                for p in current(&text) {
                    let i = match mods.iter().position(|m| m.path.eq_ignore_ascii_case(&p)) {
                        Some(i) => i,
                        None => {
                            let m = mod_dir(&root, &p)
                                .and_then(|d| read_mod(&d, &p, lang, &lang_file))
                                .unwrap_or(Mod {
                                    path: p.clone(),
                                    missing: true,
                                    ..Mod::default()
                                });
                            mods.push(m);
                            mods.len() - 1
                        }
                    };
                    order.push(i);
                }
                let on = (0..mods.len()).map(|i| order.contains(&i)).collect();
                (mods, order, on)
            }
            None => (vec![], vec![], vec![]),
        };
        let language = game.map_or("Rus", |g| g.1).to_string();
        let local_mods = mods;
        let offer = crate::modsync::offer_snapshot();
        let (mods, on, remote) = merge_remote(local_mods.clone(), on, offer.as_deref(), &language);
        let lang = |k: &str| build::lang(&res.cfg, &format!("FormMods.{k}")).unwrap_or_default();
        let (tabs, battle_tab) = Self::tabs_with_battles(&mods, &lang);
        let battle = BattleMods::open(game.map(|g| g.0));
        // Предупреждение при первом открытии: нет `WeWarnedUserAboutMods=True` в `CFG.TXT` — показать и дописать.
        let warn =
            (!mods.is_empty() && !warned(game.map(|g| g.0))).then(|| lang("WarningAchievements"));
        // Метки вида мода — из атласа лаунчера (как на экране боёв), картинками ресурсов.
        if !res.has_made(TAG_KEYS[0]) {
            let atlas = Atlas::load(&|p| res.read_path(p));
            let tags: Vec<_> = [false, true]
                .map(|look| atlas.render(&Deco::Tag(look, TAG_W), State::Normal))
                .into_iter()
                .collect();
            for (k, im) in TAG_KEYS.iter().zip(tags) {
                if let Some(im) = im {
                    res.insert_rgba(k, im);
                }
            }
        }
        let mut s = Self {
            cfg: res.cfg.clone(),
            game: game.map(|g| g.0.to_path_buf()),
            fonts: [res.font("Font.2Normal"), res.font("Font.2Big")],
            mods,
            on,
            remote,
            language,
            local_mods,
            offer,
            library: crate::modsync::active(),
            download_shown: String::new(),
            order,
            tabs,
            tab: 0,
            search: None,
            previous_scroll: 0,
            scroll: 0,
            content: 0,
            sb: super::textscroll::Sb::default(),
            rows: vec![],
            broken: vec![],
            hover: None,
            pressed: None,
            pending: None,
            dep: DepPick::default(),
            deferred: None,
            caps: ["Bm.SB.2V2_TopN", "Bm.SB.2V2_BottomN"]
                .iter()
                .filter_map(|k| res.frame(k).map(|r| (k.to_string(), r)))
                .collect(),
            warn,
            battle,
            battle_tab,
            brows: vec![],
        };
        if s.warn.is_some() {
            mark_warned();
        }
        s.tab = s.tabs.iter().position(Option::is_some).unwrap_or(0);
        if s.tab == s.battle_tab {
            s.battle.connect();
        }
        s.download_button(form);
        s.build(form);
        s.download_line(form);
        s
    }

    fn tabs_with_battles(mods: &[Mod], lang: &dyn Fn(&str) -> String) -> (Tabs, usize) {
        // Последняя свободная кнопка — «Планетарные бои».
        let mut tabs = layout_in(
            mods,
            [
                &lang("GroupNameForMisc"),
                &lang("GroupNameForMissing"),
                &lang("GroupNameForOther"),
            ],
            TABS - 1,
        );
        let battle_tab = tabs.iter().position(Option::is_none).unwrap_or(TABS - 1);
        tabs[battle_tab] = Some((BATTLE.into(), vec![]));
        (tabs, battle_tab)
    }

    fn download_button(&self, form: &mut Form) {
        let shown = self.remote.iter().any(Option::is_some);
        if shown
            && form.find(DOWNLOAD).is_none()
            && let Some(reset) = form.find("ButReset")
        {
            let id = form.clone_node(reset, DOWNLOAD);
            let h = form.nodes[id].size.1;
            form.nodes[id].pos.1 -= h + DOWNLOAD_GAP;
            form.relayout();
        }
        form.set_active(DOWNLOAD, shown);
    }

    /// Список хаба мог прийти, пока окно было открыто. Выбор сохраняем по пути, вкладку — по названию.
    fn sync_offer(&mut self, form: &mut Form, offer: Option<Arc<crate::modsync::Offer>>) {
        if match (&self.offer, &offer) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        } {
            return;
        }
        let key = |s: &str| s.replace('/', "\\").to_lowercase();
        let checked: std::collections::BTreeSet<_> = self
            .mods
            .iter()
            .zip(&self.on)
            .filter(|(_, on)| **on)
            .map(|(m, _)| key(&m.path))
            .collect();
        let active = self.tabs[self.tab].as_ref().map(|t| t.0.clone());
        let on = self
            .local_mods
            .iter()
            .map(|m| checked.contains(&key(&m.path)))
            .collect();
        (self.mods, self.on, self.remote) = merge_remote(
            self.local_mods.clone(),
            on,
            offer.as_deref(),
            &self.language,
        );
        for i in self.local_mods.len()..self.mods.len() {
            self.on[i] = self.remote[i].is_some_and(|r| r.local)
                && checked.contains(&key(&self.mods[i].path));
        }
        self.offer = offer;
        (self.tabs, self.battle_tab) = Self::tabs_with_battles(&self.mods, &|k| self.lang(k));
        self.tab = self
            .tabs
            .iter()
            .position(|t| t.as_ref().is_some_and(|t| Some(&t.0) == active.as_ref()))
            .or_else(|| self.tabs.iter().position(Option::is_some))
            .unwrap_or(0);
        self.pressed = None;
        self.download_button(form);
        self.build(form);
    }

    /// Подпись и вид «Скачать всё» по ходу загрузки модов сервера.
    fn download_line(&mut self, form: &mut Form) {
        self.sync_offer(form, crate::modsync::offer_snapshot());
        self.show_download(form, crate::modsync::state());
    }

    fn show_download(&mut self, form: &mut Form, state: crate::modsync::State) {
        use crate::modsync::State;
        let Some(id) = form.find(DOWNLOAD) else {
            return;
        };
        let text = match state {
            // Кнопка узкая (124): размер — в строках модов и в углу меню.
            State::Offered { .. } => "СКАЧАТЬ ВСЁ".into(),
            State::Busy { .. } if crate::modsync::queued() => "В ОЧЕРЕДИ".into(),
            State::Busy { got, total } if total > 0 => format!("{} / {} МБ", got >> 20, mb(total)),
            State::Busy { .. } | State::Checking => "СВЕРКА…".into(),
            State::Ready { fresh: true, .. } => "СКАЧАНО".into(),
            State::Failed(_) => "СКАЧАТЬ ВСЁ".into(),
            _ => "МОДЫ СКАЧАНЫ".into(),
        };
        if text != self.download_shown {
            // Подпись кнопки — `CaptionText` (у надписей — строки текста).
            form.nodes[id].p.insert("CaptionText".into(), text.clone());
            self.download_shown = text;
        }
    }

    fn lang(&self, k: &str) -> String {
        build::lang(&self.cfg, &format!("FormMods.{k}")).unwrap_or_default()
    }

    /// Модов нет — окно не открывается; найден комплект планетарных боёв — открывается с его группой.
    pub fn no_mods(&self) -> Option<String> {
        (self.mods.is_empty() && self.battle.root.is_none()).then(|| self.lang("NoMods"))
    }

    fn by_name(&self, id: &str) -> Vec<usize> {
        (0..self.mods.len())
            .filter(|&i| !id.is_empty() && self.mods[i].name == id)
            .collect()
    }

    fn shared(&self, i: usize) -> bool {
        !self.mods[i].name.is_empty() && self.by_name(&self.mods[i].name).len() > 1
    }

    /// В SRU оба набора КР2 ссылаются также на моды MatrixNet. В библиотеке
    /// хаба эти две части разделены, и в скачанной — тоже: список сервера мог ещё не дойти,
    /// или сервер не задан. В локальном
    /// комплекте, где есть сам мод с таким именем, сохраняется обычная зависимость.
    fn battle_dep(&self, i: usize, name: &str) -> bool {
        (self.library || self.remote[i].is_some())
            && mv_data::modinfo::battle_dep(name)
            && self.by_name(name).is_empty()
    }

    /// Зависимость, которой нет ни у одного мода.
    fn dep_missing(&self, i: usize) -> Option<String> {
        self.mods[i]
            .deps
            .iter()
            .find(|d| !self.battle_dep(i, d) && self.by_name(d).is_empty())
            .cloned()
    }

    fn conflict(&self, a: usize, b: usize) -> bool {
        let (ma, mb) = (&self.mods[a], &self.mods[b]);
        a != b
            && ((!mb.name.is_empty() && ma.conflicts.contains(&mb.name))
                || (!ma.name.is_empty() && mb.conflicts.contains(&ma.name)))
    }

    /// Включённые несовместимые с `i`.
    fn active_conflicts(&self, i: usize) -> Vec<usize> {
        (0..self.mods.len())
            .filter(|&k| self.on[k] && self.conflict(i, k))
            .collect()
    }

    /// Нужные `i`, у которых ни один вариант не включён (но мод есть).
    fn deps_off(&self, i: usize) -> Vec<String> {
        self.mods[i]
            .deps
            .iter()
            .filter(|d| {
                let c = self.by_name(d);
                !c.is_empty() && !c.iter().any(|&k| self.on[k])
            })
            .cloned()
            .collect()
    }

    /// Связи включённого мода нарушены: включён несовместимый или не включена нужная зависимость.
    fn links_broken(&self, i: usize) -> bool {
        self.on[i] && (!self.active_conflicts(i).is_empty() || !self.deps_off(i).is_empty())
    }

    /// Ошибка мода: включён «не найденный», с ненайденной зависимостью или первый на вкладке с нарушенными
    /// связями.
    fn error(&self, i: usize) -> bool {
        self.on[i]
            && (self.mods[i].missing || self.dep_missing(i).is_some() || self.broken.contains(&i))
    }

    /// Признак.
    fn flagged(&self, i: usize) -> bool {
        let m = &self.mods[i];
        m.missing || self.shared(i) || self.dep_missing(i).is_some() || (m.foreign && self.on[i])
    }

    /// Предупреждение вкладки.
    fn warning(&self, i: usize) -> bool {
        let m = &self.mods[i];
        self.shared(i)
            || (m.foreign && self.on[i])
            || (!self.on[i] && (m.missing || self.dep_missing(i).is_some()))
    }

    /// Кнопка «Проблемы» видна.
    fn has_problems(&self, i: usize) -> bool {
        self.flagged(i) || self.mods[i].foreign || self.error(i)
    }

    fn tab_mods(&self, t: usize) -> Vec<usize> {
        self.tabs[t]
            .as_ref()
            .map(|(_, g)| g.iter().flat_map(|g| g.mods.clone()).collect())
            .unwrap_or_default()
    }

    /// Вкладка: группы с заголовками и строки модов.
    fn build(&mut self, form: &mut Form) {
        form.clear_added("PanelSet");
        self.rows.clear();
        self.brows.clear();
        self.hover = None;
        let (Some(set), Some(normal), Some(big)) = (
            form.find("PanelSet"),
            self.fonts[0].clone(),
            self.fonts[1].clone(),
        ) else {
            return;
        };
        let list = form.add_child(set, Kind::Panel, Rect::new(0, 0, W, 0), 0.0);
        form.nodes[list].name = "MvModList".into();
        let title = self.search.as_ref().map_or_else(
            || "Поиск по всем разделам  (Ctrl+F)".to_owned(),
            |s| format!("Поиск: {s}_    Esc - сбросить"),
        );
        label(
            form,
            list,
            &[title],
            Rect::new(0, 2, W, 28),
            "Font.2Normal",
            VALUE,
            false,
        );
        if self.tab == self.battle_tab && self.search.is_none() {
            let y = self.build_battle(form, list, &normal, &big, 32);
            self.content = y;
            form.nodes[list].size.1 = y;
            self.restyle(form);
            return;
        }
        let groups = if let Some(s) = &self.search {
            self.tabs
                .iter()
                .flatten()
                .filter_map(|(title, gs)| {
                    let mods: Vec<_> = gs
                        .iter()
                        .flat_map(|g| g.mods.iter().copied())
                        .filter(|&i| matches_mod(s, &self.mods[i].name, &self.mods[i].path))
                        .collect();
                    (!mods.is_empty()).then(|| Group {
                        name: title.clone(),
                        header: true,
                        mods,
                    })
                })
                .collect()
        } else {
            self.tabs[self.tab]
                .as_ref()
                .map(|t| t.1.clone())
                .unwrap_or_default()
        };
        let mut y = 32;
        let mut first = true;
        let gap = |form: &mut Form, y: &mut i32, first: &mut bool| {
            if std::mem::take(first) {
                *y += 10;
            } else {
                let id = image(
                    form,
                    list,
                    "GI,Bm.FormOptions2.2Line",
                    Rect::new(0, *y + 1, W, 14),
                    2.0,
                );
                form.nodes[id].p.insert("MvStretch".into(), "True".into());
                *y += 16;
            }
        };
        for g in &groups {
            if g.header {
                gap(form, &mut y, &mut first);
                let lines = vec![g.name.clone()];
                let h = text_h(&big, &lines, None) + 4 + 1;
                label(
                    form,
                    list,
                    &lines,
                    Rect::new(0, y, W, h),
                    "Font.2Big",
                    TAB_NORMAL,
                    false,
                );
                y += next(h, 10) + 2;
            }
            for &m in &g.mods {
                gap(form, &mut y, &mut first);
                let md = &self.mods[m];
                let sw = image(form, list, "", Rect::new(552, y + 10, 17, 17), 1.0);
                let info = image(form, list, "", Rect::new(532, y + 9, 20, 20), 1.0);
                let prob = image(form, list, "", Rect::new(514, y + 9, 20, 20), 1.0);
                let name = if md.name.is_empty() {
                    format!("[{}]", md.path)
                } else {
                    md.name.clone()
                };
                let lines = paragraphs(&name);
                let h = text_h(&normal, &lines, Some(TEXT_W)) + 4;
                let nl = label(
                    form,
                    list,
                    &lines,
                    Rect::new(0, y, TEXT_W, h),
                    "Font.2Normal",
                    NAME,
                    true,
                );
                y += next(h, 20) + 2;
                let desc = if !md.small.is_empty() {
                    md.small.clone()
                } else if !md.full.is_empty() {
                    md.full.clone()
                } else {
                    self.lang("NoDescription")
                };
                let lines = paragraphs(&desc);
                let h = text_h(&normal, &lines, Some(TEXT_W)) + 4;
                label(
                    form,
                    list,
                    &lines,
                    Rect::new(0, y, TEXT_W, h),
                    "Font.2Normal",
                    DESC,
                    true,
                );
                if let Some(r) = self.remote[m] {
                    let (line, color) = if r.need == 0 {
                        ("Мод сервера: скачан".to_string(), ACTIVE)
                    } else if r.need >= r.total || !r.local {
                        (
                            format!("Мод сервера: не скачан, {} МБ", mb(r.need)),
                            PROBLEM,
                        )
                    } else {
                        (
                            format!("Мод сервера: обновление, {} МБ", mb(r.need)),
                            PROBLEM,
                        )
                    };
                    y += next(h, 20) - 4;
                    let lines = vec![line];
                    let h2 = text_h(&normal, &lines, Some(TEXT_W)) + 4;
                    label(
                        form,
                        list,
                        &lines,
                        Rect::new(0, y, TEXT_W, h2),
                        "Font.2Normal",
                        color,
                        true,
                    );
                    y += next(h2, 20) + 5;
                } else {
                    y += next(h, 20) + 5;
                }
                self.rows.push(Row {
                    m,
                    sw,
                    info,
                    prob,
                    name: nl,
                });
            }
        }
        if self.search.is_some() {
            y = self.build_battle(form, list, &normal, &big, y);
            if self.rows.is_empty() && self.brows.is_empty() {
                label(
                    form,
                    list,
                    &["Ничего не найдено".into()],
                    Rect::new(0, y, W, 28),
                    "Font.2Normal",
                    NAME,
                    false,
                );
                y += 32;
            }
        }
        self.content = y;
        form.nodes[list].size.1 = y;
        self.restyle(form);
    }

    /// Вкладка «Планетарные бои»: заголовок, строки о комплекте и сервере, строки модов. Высота списка.
    fn build_battle(
        &mut self,
        form: &mut Form,
        list: NodeId,
        normal: &Font,
        big: &Font,
        top: i32,
    ) -> i32 {
        let g = super::multiplayer::glyphs;
        let mut y = top;
        let mut names = self.battle.names();
        if let Some(q) = &self.search {
            names.retain(|n| matches_mod(q, &self.battle.cat().title(n), n));
            if names.is_empty() {
                return y;
            }
        }
        let text = |form: &mut Form, y: &mut i32, s: &str, color: &str, gap: i32| {
            let lines = paragraphs(&g(s));
            let h = text_h(normal, &lines, Some(TEXT_W)) + 4;
            label(
                form,
                list,
                &lines,
                Rect::new(0, *y, TEXT_W, h),
                "Font.2Normal",
                color,
                true,
            );
            *y += next(h, 20) + gap;
        };
        let head = vec![BATTLE.to_string()];
        let h = text_h(big, &head, None) + 4 + 1;
        label(
            form,
            list,
            &head,
            Rect::new(0, y, W, h),
            "Font.2Big",
            TAB_NORMAL,
            false,
        );
        y += next(h, 10) + 2;
        let Some(root) = self.battle.root.clone() else {
            text(
                form,
                &mut y,
                "Комплект MatrixNet v1.1.2 не найден. Распакуйте папку MatrixNet из архива Multiverse рядом с программой.",
                PROBLEM,
                5,
            );
            return y;
        };
        text(
            form,
            &mut y,
            &format!(
                "Моды боя и вида комплекта MatrixNet ({}\\Mods). Бой меняет правила: в комнате у всех набор \
                 хозяина. Вид меняет только ваше оформление. Выбор - для боёв и лобби экрана мультиплеера.",
                root.display()
            ),
            DESC,
            0,
        );
        let srv = self.battle.server_line();
        text(form, &mut y, &srv, NAME, 0);
        if !self.battle.note.is_empty() {
            let note = self.battle.note.clone();
            text(form, &mut y, &note, VALUE, 0);
        }
        if names.is_empty() {
            text(form, &mut y, "Модов в комплекте нет.", DESC, 5);
        }
        for n in names {
            let Some(e) = self.battle.cat().entry(&n).cloned() else {
                continue;
            };
            let id = image(
                form,
                list,
                "GI,Bm.FormOptions2.2Line",
                Rect::new(0, y + 1, W, 14),
                2.0,
            );
            form.nodes[id].p.insert("MvStretch".into(), "True".into());
            y += 16;
            let sw = image(form, list, "", Rect::new(552, y + 10, 17, 17), 1.0);
            let info = image(form, list, "", Rect::new(532, y + 9, 20, 20), 1.0);
            let prob = image(form, list, "", Rect::new(514, y + 9, 20, 20), 1.0);
            form.nodes[sw].active = e.local;
            let skin = e.skin();
            let tag = image(
                form,
                list,
                TAG_KEYS[usize::from(skin)],
                Rect::new(TAG_X, y + 8, TAG_W as i32, 22),
                1.0,
            );
            let t = label(
                form,
                list,
                &[if skin { "ВИД" } else { "БОЙ" }.to_string()],
                Rect::new(TAG_X, y + 8, TAG_W as i32, 22),
                "Font.2Normal",
                TAG_TEXT,
                false,
            );
            form.nodes[t].p.insert("AlignX".into(), "Center".into());
            form.nodes[t].p.insert("AlignY".into(), "CenterEx".into());
            form.nodes[t].depth = 0.5;
            let _ = tag;
            let lines = paragraphs(&g(&e.card.title));
            let w = TAG_X - 6;
            let h = text_h(normal, &lines, Some(w)) + 4;
            let title = label(
                form,
                list,
                &lines,
                Rect::new(0, y, w, h),
                "Font.2Normal",
                NAME,
                true,
            );
            y += next(h, 20) + 2;
            let desc = if e.card.desc.is_empty() {
                self.lang("NoDescription")
            } else {
                e.card.desc.clone()
            };
            let lines = paragraphs(&g(&desc));
            let h = text_h(normal, &lines, Some(TEXT_W)) + 4;
            label(
                form,
                list,
                &lines,
                Rect::new(0, y, TEXT_W, h),
                "Font.2Normal",
                DESC,
                true,
            );
            let mut get = None;
            if e.local {
                y += next(h, 20) + 5;
            } else {
                y += next(h, 20) - 4;
                let line = match self.battle.progress(&n) {
                    Some(p) => format!("Скачивается: {p} %"),
                    None if e.partial => "ДОКАЧАТЬ".into(),
                    None => format!("СКАЧАТЬ - {}", self.battle.size(&n)),
                };
                let lines = vec![line];
                let h2 = text_h(normal, &lines, None) + 4;
                let w2 = aft::layout(normal, &lines[0]).pen.max(40) + 8;
                let id = label(
                    form,
                    list,
                    &lines,
                    Rect::new(0, y, w2, h2),
                    "Font.2Normal",
                    TAB_NORMAL,
                    false,
                );
                form.nodes[id].active = true;
                get = Some(id);
                y += next(h2, 20) + 5;
            }
            self.brows.push(BattleRow {
                name: n,
                sw,
                info,
                prob,
                title,
                get,
            });
        }
        y
    }

    /// Кружок, кнопки и цвета строк вкладки «Планетарные бои».
    fn restyle_battle(&self, form: &mut Form) {
        for (r, row) in self.brows.iter().enumerate() {
            let r = r + self.rows.len();
            let state = |part: u8| {
                if self.pressed == Some((r, part)) && self.hover == Some((r, part)) {
                    "D"
                } else if self.hover == Some((r, part)) {
                    "A"
                } else {
                    "N"
                }
            };
            let on = self.battle.on(&row.name);
            let sw = if on {
                "D"
            } else if self.hover == Some((r, 0)) {
                "A"
            } else {
                "N"
            };
            set_img(form, row.sw, &format!("GI,Bm.FormOptions2.2Switch{sw}"));
            set_img(
                form,
                row.info,
                &format!("GI,Bm.MsgPlayer.2User{}", state(1)),
            );
            set_img(
                form,
                row.prob,
                &format!("GI,Bm.MsgPlayer.2ShipMinus{}", state(2)),
            );
            let lacking = !self.battle.lacking(&row.name).is_empty();
            form.nodes[row.prob].active = lacking;
            let local = self.battle.cat().entry(&row.name).is_some_and(|e| e.local);
            let c = if lacking {
                CRITICAL
            } else if on {
                ACTIVE
            } else if !local {
                DESC
            } else {
                NAME
            };
            form.nodes[row.title].p.insert("TextColor".into(), c.into());
            if let Some(g) = row.get {
                let ok = self.battle.can_download() && self.battle.progress(&row.name).is_none();
                let c = if !ok {
                    DESC
                } else if self.hover == Some((r, 3)) {
                    VALUE
                } else {
                    TAB_NORMAL
                };
                form.nodes[g].p.insert("TextColor".into(), c.into());
            }
        }
    }

    fn view_h(form: &Form) -> i32 {
        form.find("PanelSet")
            .map_or(524, |id| form.nodes[id].size.1)
    }

    /// Кружки, кнопки, цвета имён, вкладки, прокрутка и полоса.
    fn restyle(&mut self, form: &mut Form) {
        self.restyle_battle(form);
        self.broken = first_broken(&self.tabs, |i| self.links_broken(i));
        for (r, row) in self.rows.iter().enumerate() {
            let i = row.m;
            let state = |part: u8| {
                if self.pressed == Some((r, part)) && self.hover == Some((r, part)) {
                    "D"
                } else if self.hover == Some((r, part)) {
                    "A"
                } else {
                    "N"
                }
            };
            let sw = if self.on[i] {
                "D"
            } else if self.hover == Some((r, 0)) {
                "A"
            } else {
                "N"
            };
            set_img(form, row.sw, &format!("GI,Bm.FormOptions2.2Switch{sw}"));
            set_img(
                form,
                row.info,
                &format!("GI,Bm.MsgPlayer.2User{}", state(1)),
            );
            set_img(
                form,
                row.prob,
                &format!("GI,Bm.MsgPlayer.2ShipMinus{}", state(2)),
            );
            form.nodes[row.prob].active = self.has_problems(i);
            let c = if self.error(i) {
                CRITICAL
            } else if self.flagged(i) {
                PROBLEM
            } else if self.on[i] {
                ACTIVE
            } else {
                NAME
            };
            form.nodes[row.name].p.insert("TextColor".into(), c.into());
        }
        for t in 0..TABS {
            let Some(id) = form.find(&format!("ButGroup{t}")) else {
                continue;
            };
            let Some((name, _)) = &self.tabs[t] else {
                form.nodes[id].active = false;
                continue;
            };
            let ms = self.tab_mods(t);
            let n_on = if t == self.battle_tab {
                self.battle.edit.len()
            } else {
                ms.iter().filter(|&&i| self.on[i]).count()
            };
            let text = if n_on > 0 {
                format!("{name} ({n_on})")
            } else {
                name.clone()
            };
            let battle_bad = t == self.battle_tab
                && self
                    .battle
                    .edit
                    .iter()
                    .any(|n| !self.battle.lacking(n).is_empty());
            let color = if battle_bad || ms.iter().any(|&i| self.error(i) || self.warning(i)) {
                Some(CRITICAL)
            } else if n_on > 0 {
                Some(ACTIVE)
            } else {
                None
            };
            let n = &mut form.nodes[id];
            n.active = true;
            n.btn.down = t == self.tab;
            n.p.insert("CaptionText".into(), text);
            for (k, d) in [
                ("Normal", TAB_NORMAL),
                ("NormalA", TAB_NORMAL),
                ("Down", "0,0,0"),
                ("DownA", "0,0,0"),
            ] {
                n.p.insert(format!("CaptionColor{k}"), color.unwrap_or(d).into());
            }
        }
        let view = Self::view_h(form);
        self.scroll = self.scroll.clamp(0, (self.content - view).max(0));
        if let Some(list) = form.find("MvModList") {
            form.nodes[list].pos.1 = -self.scroll;
        }
        if let Some(panel) = form.find("PanelSet").and_then(|s| form.nodes[s].parent) {
            let caps = &self.caps;
            super::textscroll::bar_styled(
                form,
                panel,
                BAR,
                (view, self.content, self.scroll),
                &|k| caps.get(k).copied(),
                "Mods",
                "2V2",
            );
            for n in &mut form.nodes {
                if n.name.starts_with("MvSbMods") {
                    n.depth = -4.0;
                }
            }
            super::textscroll::look(form, "Mods", &self.sb);
        }
        form.relayout();
    }

    /// Часть строки под точкой: строка, 0 — кружок, 1 — «Информация», 2 — «Проблемы», 3 — «СКАЧАТЬ» (моды боёв).
    fn part_at(&self, form: &Form, x: i32, y: i32) -> Option<(usize, u8)> {
        if let Some(hit) = self.brows.iter().enumerate().find_map(|(r, row)| {
            [Some(row.sw), Some(row.info), Some(row.prob), row.get]
                .iter()
                .position(|id| {
                    id.is_some_and(|id| form.nodes[id].active && form.nodes[id].clip.has(x, y))
                })
                .map(|k| (r + self.rows.len(), k as u8))
        }) {
            return Some(hit);
        }
        self.rows.iter().enumerate().find_map(|(r, row)| {
            [row.sw, row.info, row.prob]
                .iter()
                .position(|&id| form.nodes[id].active && form.nodes[id].clip.has(x, y))
                .map(|k| (r, k as u8))
        })
    }

    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        let h = self.part_at(form, x, y);
        if h != self.hover {
            if h.is_some_and(|(_, p)| p > 0) {
                form.events.push(Event::Sound("Sound.ButtonEnter".into()));
            }
            self.hover = h;
            self.restyle(form);
        }
    }

    /// Нажатие (после формы): вкладка, кружок, кнопки строки.
    pub fn mouse_down(&mut self, form: &mut Form) -> Option<Out> {
        if let Some(b) = form.hover {
            let name = form.nodes[b].name.clone();
            if let Some(t) = name
                .strip_prefix("ButGroup")
                .and_then(|n| n.parse::<usize>().ok())
            {
                form.events.retain(|e| *e != Event::Click(name.clone()));
                if self.search.take().is_some() || t != self.tab {
                    self.tab = t;
                    self.scroll = 0;
                    if t == self.battle_tab {
                        self.battle.connect();
                    }
                    self.build(form);
                } else {
                    self.restyle(form);
                }
                return None;
            }
        }
        // Полоса прокрутки: стрелки, дорожка, бегунок.
        let view = Self::view_h(form);
        if let Some(dy) = self.sb.down(form, "Mods", self.scroll, (WHEEL, view)) {
            self.scroll += dy;
            self.restyle(form);
            return None;
        }
        let (x, y) = form.mouse;
        let (r, part) = self.part_at(form, x, y)?;
        form.events.push(Event::Sound("Sound.ButtonClick".into()));
        // Моды боёв: кружок — сразу (зависимости и соперники — сами), «СКАЧАТЬ» — из библиотеки сервера.
        if r >= self.rows.len() && matches!(part, 0 | 3) {
            let name = self.brows[r - self.rows.len()].name.clone();
            if part == 0 {
                self.battle.toggle(&name);
                self.restyle(form);
            } else if self.battle.can_download() && self.battle.progress(&name).is_none() {
                if let Err(e) = self.battle.download(&name) {
                    self.battle.note = e;
                }
                self.build(form);
            }
            return None;
        }
        if part == 0 {
            let i = self.rows[r].m;
            self.deferred = if self.on[i] {
                self.turn_off(form, i)
            } else {
                self.dep = DepPick::default();
                self.turn_on(form, i)
            };
            return None;
        }
        self.pressed = Some((r, part));
        self.restyle(form);
        None
    }

    /// Отпускание: кнопки окна, «Информация», «Проблемы».
    pub fn mouse_up(&mut self, form: &mut Form, clicks: &[String]) -> Option<Out> {
        if self.sb.up() {
            self.restyle(form);
        }
        if let Some(o) = self.deferred.take() {
            return Some(o);
        }
        for c in clicks {
            match c.as_str() {
                "Confirm" => return self.apply(),
                "Cancel" => return Some(Out::Close),
                "ButReset" => {
                    self.on.iter_mut().for_each(|v| *v = false);
                    self.battle.edit.clear();
                    self.restyle(form);
                    return None;
                }
                DOWNLOAD => {
                    if crate::modsync::download_all() {
                        self.download_line(form);
                        return Some(Out::Download);
                    }
                    return None;
                }
                _ => {}
            }
        }
        let (x, y) = form.mouse;
        let p = self.pressed.take();
        self.restyle(form);
        let (r, part) = p.filter(|&p| self.part_at(form, x, y) == Some(p))?;
        if r >= self.rows.len() {
            let name = &self.brows.get(r - self.rows.len())?.name;
            let g = super::multiplayer::glyphs;
            return Some(if part == 1 {
                Out::Notice(g(&self.battle.cat().hint(name)), Icon::Info, true)
            } else {
                let need: Vec<String> = self
                    .battle
                    .lacking(name)
                    .iter()
                    .map(|n| self.battle.cat().title(n))
                    .collect();
                Out::Notice(
                    g(&format!(
                        "Моду не хватает на диске: {}. Без них он в бой не идёт - скачайте их в этой же группе \
                         (строка «СКАЧАТЬ») или выключите мод.",
                        need.join(", ")
                    )),
                    Icon::Warning,
                    true,
                )
            });
        }
        let i = self.rows[r].m;
        Some(if part == 1 {
            Out::Notice(self.info(i), Icon::Info, true)
        } else {
            let (text, critical) = self.problems(i);
            Out::Notice(
                text,
                if critical { Icon::Error } else { Icon::Warning },
                true,
            )
        })
    }

    /// Клавиши: `Enter`, `Esc`, `Ctrl+A`, `Ctrl+Z`.
    pub fn key(&mut self, form: &mut Form, code: &str, text: &str, ctrl: bool) -> Option<Out> {
        if self.search.is_some() || (ctrl && code == "KeyF") {
            if self.search.is_none() {
                self.previous_scroll = self.scroll;
                self.search = Some(String::new());
            }
            self.scroll = 0;
            let q = self.search.as_mut()?;
            match code {
                "Escape" => {
                    self.scroll = self.previous_scroll;
                    self.search = None;
                }
                "Backspace" => {
                    q.pop();
                }
                _ if !ctrl => {
                    q.extend(
                        text.chars()
                            .filter(|c| !c.is_control() && !matches!(c, '<' | '>'))
                            .take(26_usize.saturating_sub(q.chars().count())),
                    );
                }
                _ => {}
            }
            self.pressed = None;
            self.build(form);
            return None;
        }
        match code {
            "Enter" | "NumpadEnter" => self.apply(),
            "Escape" => Some(Out::Close),
            "KeyA" if ctrl && self.tab == self.battle_tab => None,
            "KeyZ" if ctrl && self.tab == self.battle_tab => {
                self.battle.edit.clear();
                self.restyle(form);
                None
            }
            "KeyA" if ctrl => {
                self.all_on();
                self.restyle(form);
                None
            }
            "KeyZ" if ctrl => {
                self.all_off();
                self.restyle(form);
                None
            }
            _ => None,
        }
    }

    pub fn wheel(&mut self, form: &mut Form, lines: i32) {
        self.scroll -= lines * WHEEL;
        self.restyle(form);
    }

    /// Кадр: повтор нажатой стрелки или дорожки и таскание бегунка.
    pub fn tick(&mut self, form: &mut Form, now: u64) {
        let view = Self::view_h(form);
        if let Some(t) = self.sb.tick(
            form,
            "Mods",
            now,
            (view, self.content.max(view), self.scroll),
            (WHEEL, view),
        ) {
            self.scroll = t;
            self.restyle(form);
        } else {
            super::textscroll::look(form, "Mods", &self.sb);
        }
        self.download_line(form);
        if self.battle.pump() && (self.tab == self.battle_tab || self.search.is_some()) {
            self.build(form);
        }
    }

    /// Нужен ли включённым (кроме `except`) мод `i`: зависимость по его имени без другого включённого варианта.
    fn needed(&self, i: usize, except: &[usize]) -> Vec<usize> {
        let name = &self.mods[i].name;
        if name.is_empty() {
            return vec![];
        }
        let alt = self
            .by_name(name)
            .into_iter()
            .any(|k| k != i && self.on[k] && !except.contains(&k));
        if alt {
            return vec![];
        }
        (0..self.mods.len())
            .filter(|&k| self.on[k] && !except.contains(&k) && self.mods[k].deps.contains(name))
            .collect()
    }

    /// Выключение: зависимые включённые — по цепочке, с вопросом.
    fn turn_off(&mut self, form: &mut Form, i: usize) -> Option<Out> {
        let mut set = vec![i];
        let mut k = 0;
        while k < set.len() {
            for d in self.needed(set[k], &set) {
                if !set.contains(&d) {
                    set.push(d);
                }
            }
            k += 1;
        }
        if set.len() == 1 {
            self.on[i] = false;
            self.restyle(form);
            return None;
        }
        let names: Vec<String> = set[1..].iter().map(|&k| self.title(k)).collect();
        let text = self
            .lang("QueryTurnOffWithExtra")
            .replace("<ModName>", &self.title(i))
            .replace("<ModsList>", &names.join(", "));
        self.pending = Some((vec![], set));
        Some(Out::Ask(text))
    }

    /// Включение: зависимости по цепочке, несовместимые и зависящие от них — выключить; вопрос, если меняется
    /// больше одного мода.
    fn turn_on(&mut self, form: &mut Form, i: usize) -> Option<Out> {
        let mut on_set = vec![i];
        let mut k = 0;
        while k < on_set.len() {
            let current = on_set[k];
            if self.remote[current].is_some_and(|r| !r.local) {
                let t = format!(
                    "Мод «{}» ещё не скачан с сервера: нажмите «Скачать всё».",
                    self.title(current)
                );
                return Some(Out::Notice(t, Icon::Info, false));
            }
            for d in self.mods[current].deps.clone() {
                if self.battle_dep(current, &d) {
                    continue;
                }
                let c = self.by_name(&d);
                if c.is_empty() {
                    let t = self.lang("ErrorNoDependency").replace("<ModName>", &d);
                    return Some(Out::Notice(t, Icon::Error, false));
                }
                if !c.iter().any(|&x| self.on[x] || on_set.contains(&x)) {
                    let pick = if c.len() == 1 {
                        Some(c[0])
                    } else {
                        self.dep.chosen.iter().find(|(n, _)| *n == d).map(|x| x.1)
                    };
                    match pick {
                        Some(x) => on_set.push(x),
                        None => {
                            let first = self.dep.chosen.is_empty();
                            self.dep.asking = Some((i, d.clone(), c));
                            return Some(if first {
                                Out::AskDep(
                                    self.lang("QuerySelectDependencyFirst")
                                        .replace("<ModName>", &d),
                                )
                            } else {
                                self.dep_list()
                            });
                        }
                    }
                }
            }
            k += 1;
        }
        let bad = |s: &Self, id: &str| {
            let t = s.lang("ErrorInvalidConfiguration").replace("<ModName>", id);
            Some(Out::Notice(t, Icon::Error, false))
        };
        // Нужны и те зависимости, которые уже включены.
        let mut required = std::collections::BTreeSet::new();
        for &a in &on_set {
            let m = &self.mods[a];
            if !m.name.is_empty() {
                required.insert(&m.name);
            }
            required.extend(m.deps.iter().filter(|d| !self.battle_dep(a, d)));
        }
        let conflict_required = |x: usize| {
            self.mods[x]
                .conflicts
                .iter()
                .find(|d| required.contains(*d))
        };
        for &a in &on_set {
            if let Some(name) = conflict_required(a) {
                return bad(self, name);
            }
        }
        let mut off: Vec<usize> = (0..self.mods.len())
            .filter(|&x| {
                self.on[x]
                    && (conflict_required(x).is_some()
                        || on_set.iter().any(|&a| self.conflict(a, x)))
            })
            .collect();
        let mut k = 0;
        while k < off.len() {
            for d in self.needed(off[k], &off) {
                if on_set.contains(&d) {
                    return bad(self, &self.title(d));
                }
                if !off.contains(&d) {
                    off.push(d);
                }
            }
            k += 1;
        }
        // Цепочка выключений может убрать основу уже работавшего мода.
        // Для каждой зависимости достаточно одного оставшегося одноимённого варианта.
        for &a in &on_set {
            for dep in &self.mods[a].deps {
                if !self.battle_dep(a, dep)
                    && !self
                        .by_name(dep)
                        .iter()
                        .any(|&x| on_set.contains(&x) || (self.on[x] && !off.contains(&x)))
                {
                    let title = if a == i {
                        self.mods[a].path.clone()
                    } else {
                        self.title(a)
                    };
                    return bad(self, &title);
                }
            }
        }
        if off.is_empty() && on_set.len() == 1 {
            self.on[i] = true;
            self.restyle(form);
            return None;
        }
        let list = |v: &[usize]| {
            v.iter()
                .map(|&x| self.title(x))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut text = vec![
            self.lang("QueryTurnOnWithExtra0")
                .replace("<ModName>", &self.title(i)),
        ];
        if on_set.len() > 1 {
            text.push(
                self.lang("QueryTurnOnWithExtra1")
                    .replace("<ModsList>", &list(&on_set[1..])),
            );
        }
        if !off.is_empty() {
            text.push(
                self.lang("QueryTurnOnWithExtra2")
                    .replace("<ModsList>", &list(&off)),
            );
        }
        text.push(self.lang("QueryTurnOnWithExtra3"));
        self.pending = Some((on_set, off));
        Some(Out::Ask(text.join("\n")))
    }

    /// Список вариантов одноимённой зависимости: «Выберите <ID>:» и пути вариантов.
    pub fn dep_list(&self) -> Out {
        let Some((_, d, c)) = &self.dep.asking else {
            return Out::Close;
        };
        let title = self.lang("QuerySelectDependency").replace("<ModName>", d);
        Out::ChooseDep(
            title,
            c.iter().map(|&x| self.mods[x].path.clone()).collect(),
        )
    }

    /// Выбран вариант `n` списка: запомнить и продолжить включение того же мода.
    pub fn dep_pick(&mut self, form: &mut Form, n: usize) -> Option<Out> {
        let (i, d, c) = self.dep.asking.take()?;
        self.dep.chosen.push((d, *c.get(n)?));
        self.turn_on(form, i)
    }

    /// Отмена вопроса или списка — отказ, ничего не меняется.
    pub fn dep_cancel(&mut self) {
        self.dep = DepPick::default();
    }

    /// «ОК» на вопрос: выключить и включить собранное.
    pub fn confirm(&mut self, form: &mut Form) {
        if let Some((on, off)) = self.pending.take() {
            for k in off {
                self.on[k] = false;
            }
            for k in on {
                self.on[k] = true;
            }
            self.restyle(form);
        }
    }

    /// `Ctrl+A`: проходами — включить, что можно без вопросов.
    fn all_on(&mut self) {
        let ms = self.tab_mods(self.tab);
        loop {
            let mut changed = false;
            for &i in &ms {
                let ok = !self.on[i]
                    && !self.mods[i].missing
                    && self.remote[i].is_none_or(|r| r.local)
                    && self.dep_missing(i).is_none()
                    && self.active_conflicts(i).is_empty()
                    && self.deps_off(i).is_empty();
                if ok {
                    self.on[i] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// `Ctrl+Z`: проходами — выключить, что не нужно включённым.
    fn all_off(&mut self) {
        let ms = self.tab_mods(self.tab);
        loop {
            let mut changed = false;
            for &i in &ms {
                if self.on[i] && self.needed(i, &[i]).is_empty() {
                    self.on[i] = false;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// «Применить»: выбор не менялся — проверка порядка; иначе — запись и закрыть.
    fn apply(&mut self) -> Option<Out> {
        if let Err(e) = self.battle.save() {
            return Some(Out::Notice(e, Icon::Error, false));
        }
        let same = (0..self.mods.len()).all(|i| self.on[i] == self.order.contains(&i));
        if same {
            let ok = self
                .order
                .windows(2)
                .all(|w| self.mods[w[0]].priority <= self.mods[w[1]].priority);
            return Some(if ok {
                Out::Close
            } else {
                Out::AskOrder(self.lang("QueryWrongOrderFix"))
            });
        }
        Some(self.write())
    }

    /// Запись `ModCFG.txt` своей папки: включённые по приоритету, при равном — по списку.
    pub fn write(&self) -> Out {
        let paths = ordered_selection(&self.mods, &self.on, self.game.as_deref());
        if let Err(e) = save_choice(&paths) {
            return Out::Notice(
                format!("{e} Проверьте папку профиля и нажмите «Применить» ещё раз."),
                Icon::Error,
                false,
            );
        }
        // В файле — весь выбор, а открывается меню только с тем, что есть на диске, как при запуске.
        let open = match &self.game {
            Some(g) => present(g, paths),
            None => paths,
        };
        mv_data::install::set_mods(Some(open));
        crate::modsync::own_now();
        crate::modsync::keep_choice();
        Out::Restart
    }

    /// Имя мода для текстов: `Name` или `[путь]`.
    fn title(&self, i: usize) -> String {
        let m = &self.mods[i];
        if m.name.is_empty() {
            format!("[{}]", m.path)
        } else {
            m.name.clone()
        }
    }

    /// «Информация»: абзацы через пустую строку, значения — цветом.
    fn info(&self, i: usize) -> String {
        let hl = |s: &str| format!("<color={VALUE}>{s}</color>");
        let m = &self.mods[i];
        let mut p = vec![self.lang("InfoName").replace("<Name>", &hl(&self.title(i)))];
        p.push(if m.author.trim().is_empty() {
            self.lang("InfoAuthorUnknown")
        } else if m.author.contains(',') {
            self.lang("InfoAuthors").replace("<Name>", &hl(&m.author))
        } else {
            self.lang("InfoAuthor").replace("<Name>", &hl(&m.author))
        });
        p.push(if m.full.is_empty() {
            self.lang("NoDescription")
        } else {
            tags(&m.full)
        });
        if !m.deps.is_empty() {
            p.push(
                self.lang("InfoDependencies")
                    .replace("<Mods>", &hl(&m.deps.join(", "))),
            );
        }
        let battle: Vec<_> = m
            .deps
            .iter()
            .filter(|n| self.battle_dep(i, n))
            .cloned()
            .collect();
        if !battle.is_empty() {
            p.push(format!(
                "Включите отдельно на вкладке «Планетарные бои» — {}.",
                hl(&battle.join(", "))
            ));
        }
        if !m.conflicts.is_empty() {
            p.push(
                self.lang("InfoConflicts")
                    .replace("<Mods>", &hl(&m.conflicts.join(", "))),
            );
        }
        p.push(self.lang("InfoPath").replace("<Path>", &hl(&m.path)));
        // Откуда мод: моды библиотеки сервера и сборки SRU.
        if self.remote[i].is_some() || mv_data::modinfo::from_sru(&m.path) {
            p.push(mv_data::modinfo::sources_text());
        }
        p.join("\n\n")
    }

    /// «Проблемы»: шапка и строки; `true` — критично.
    fn problems(&self, i: usize) -> (String, bool) {
        let m = &self.mods[i];
        let mut out = vec![
            self.lang("ProblemsInfoHeader")
                .replace("<Name>", &self.title(i)),
        ];
        if m.missing {
            out.push(self.lang("ProblemsInfoMissing"));
            return (out.join("\n"), true);
        }
        let mut critical = false;
        if m.foreign {
            out.push(self.lang("ProblemsInfoForeign"));
        }
        if self.shared(i) {
            let others: Vec<String> = self
                .by_name(&m.name)
                .into_iter()
                .filter(|&k| k != i)
                .map(|k| self.mods[k].path.clone())
                .collect();
            let referenced = self
                .mods
                .iter()
                .any(|x| x.deps.contains(&m.name) || x.conflicts.contains(&m.name));
            critical |= referenced;
            let key = if referenced {
                "ProblemsInfoSharedName"
            } else {
                "ProblemsInfoSharedName2"
            };
            out.push(self.lang(key).replace("<Mods>", &others.join(", ")));
        }
        if self.on[i] {
            let c = self.active_conflicts(i);
            if !c.is_empty() {
                critical = true;
                let names: Vec<String> = c.iter().map(|&k| self.title(k)).collect();
                out.push(
                    self.lang("ProblemsInfoConflicts")
                        .replace("<Mods>", &names.join(", ")),
                );
            }
        }
        if let Some(d) = self.dep_missing(i) {
            // Эта строка устанавливает признак заново, даже после одноимённого мода.
            critical = self.on[i];
            out.push(self.lang("ProblemsInfoDependencies2").replace("<Mod>", &d));
        }
        if self.on[i] {
            let d = self.deps_off(i);
            if !d.is_empty() {
                critical = true;
                out.push(
                    self.lang("ProblemsInfoDependencies")
                        .replace("<Mods>", &d.join(", ")),
                );
            }
        }
        (out.join("\n"), critical)
    }

    /// Состояние для журнала шагов: вкладка, включённые.
    pub fn state(&self) -> String {
        let on: Vec<String> = (0..self.mods.len())
            .filter(|&i| self.on[i])
            .map(|i| self.title(i))
            .collect();
        format!(
            "моды: вкладка {}, прокрутка {}/{}, включены [{}], бои: строк {}, включены [{}]",
            self.tab,
            self.scroll,
            self.content,
            on.join(", "),
            self.battle.names().len(),
            self.battle.edit.join(", ")
        )
    }
}

/// Файл установки языка: `INSTALL_<имя>.TXT` с `Lang=<lang>` → `<имя>` (`russian`).
fn install_name(game: &Path, lang: &str) -> String {
    mv_data::Install::open_with_mods(game, lang, &[])
        .ok()
        .and_then(|i| i.lang_file)
        .and_then(|f| {
            f.to_ascii_lowercase()
                .strip_prefix("install_")?
                .strip_suffix(".txt")
                .map(str::to_string)
        })
        .unwrap_or_else(|| lang.to_lowercase())
}

/// `CFG.TXT` своей папки (нет — тот же шаблон, что у настроек) уже говорит `WeWarnedUserAboutMods=True`.
fn warned(game: Option<&Path>) -> bool {
    let own = own_cfg_text().ok().flatten();
    let text = own.unwrap_or_else(|| super::settings::cfg_template(game));
    text.lines().any(|l| {
        l.split_once('=').is_some_and(|(k, v)| {
            k.trim() == "WeWarnedUserAboutMods" && v.trim().eq_ignore_ascii_case("true")
        })
    })
}

/// `CFG.TXT` своей папки; файла нет — `None`.
fn own_cfg_text() -> std::io::Result<Option<String>> {
    let Some(p) = super::main_menu::profile_dir() else {
        return Ok(None);
    };
    crate::safe_file::read(&p.join("CFG.TXT")).map(|d| d.map(|d| read_text(&d)))
}

/// Дописать `WeWarnedUserAboutMods=True` в `CFG.TXT` своей папки. Тесты окна папку пользователя не трогают.
fn mark_warned() {
    if cfg!(test) {
        return;
    }
    let Some(dir) = super::main_menu::profile_dir() else {
        return;
    };
    let put = own_cfg_text()
        .and_then(|own| crate::safe_file::write(&dir.join("CFG.TXT"), &warned_cfg(own.as_deref())));
    if let Err(e) = put {
        eprintln!("CFG.TXT: {e}");
    }
}

/// Свой `CFG.TXT` `own` с признаком предупреждения. Файла ещё нет — в новом только этот ключ: остальные настройки
/// по-прежнему берутся из шаблона, то есть из обычной игры, а не становятся заводскими.
fn warned_cfg(own: Option<&str>) -> Vec<u8> {
    super::settings::put(
        own.unwrap_or_default(),
        &[("WeWarnedUserAboutMods", "True".into())],
    )
    .chars()
    .flat_map(super::new_game::cp1251_byte)
    .collect()
}

/// Теги текста игры в описаниях: `<clr>` / `<clrEnd>` — цвет выделения. Пустая пара — отбивка: абзац из одних меток
/// строку даёт.
fn tags(s: &str) -> String {
    s.replace("<clr>", &format!("<color={VALUE}>"))
        .replace("<clrEnd>", "</color>")
        .replace("<br>", "\n")
}

fn paragraphs(s: &str) -> Vec<String> {
    tags(s).split_nl().map(str::to_string).collect()
}

/// Наименьшее кратное `s`, строго большее `h`.
fn next(h: i32, s: i32) -> i32 {
    s * (h.div_euclid(s) + 1)
}

/// Высота текста по плоскостям знаков; `wrap` — ширина надписи с переносом.
fn text_h(f: &Font, paras: &[String], wrap: Option<i32>) -> i32 {
    let lines: Vec<String> = match wrap {
        Some(w) => paras.iter().flat_map(|p| aft::wrap(f, p, w - 4)).collect(),
        None => paras.to_vec(),
    };
    let lh = f.line_height();
    let (mut t, mut b) = (0, 0);
    for (i, s) in lines.iter().enumerate() {
        let ln = aft::layout(f, s);
        let base = i as i32 * lh;
        t = t.min(base + ln.rect.1);
        b = b.max(base + ln.rect.3);
    }
    b - t + 2
}

fn set_img(form: &mut Form, id: NodeId, key: &str) {
    form.nodes[id].p.insert("Image".into(), key.into());
}

fn image(form: &mut Form, parent: NodeId, key: &str, r: Rect, depth: f64) -> NodeId {
    let id = form.add_child(parent, Kind::Image, r, depth);
    let n = &mut form.nodes[id];
    if !key.is_empty() {
        n.p.insert("Image".into(), key.into());
    }
    n.p.insert("KindX".into(), "Left".into());
    n.p.insert("KindY".into(), "Top".into());
    id
}

fn label(
    form: &mut Form,
    parent: NodeId,
    lines: &[String],
    r: Rect,
    font: &str,
    color: &str,
    wrap: bool,
) -> NodeId {
    let id = form.add_child(parent, Kind::Label, r, 1.0);
    let n = &mut form.nodes[id];
    n.text = lines.to_vec();
    for (k, v) in [
        ("Font", font),
        ("TextColor", color),
        ("AlignX", "Left"),
        ("AlignY", "Top"),
        ("WordWrap", if wrap { "True" } else { "False" }),
    ] {
        n.p.insert(k.into(), v.into());
    }
    id
}
