use mv_data::sav::ShotTypes;
use mv_data::sav::raw::{
    BlackHole, Blob, Bytes, CargoSlot as RCargo, ConfigArtTail, Constellation as RConst,
    CustomWeapon as RWeapon, CustomWeapons, DominatorTail, DoneQuest, Drone, Equipment, FlyingItem,
    GalaxyEvent as REvent, Gate as RGate, Group as RGroup, HullTail, ItemBody, ItemCommon,
    ItemTail, L8, L16, L32, L32u, LocalVar, Message as RMessage, Module, News, OptStr,
    Order as ROrder, Ordinary, PirateTail, Planet as RPlanet, PlanetFind as RFind, PlanetMarket,
    PlanetSatellite, PlayerPart, Polygon, Projectile, ProjectileBody, RangerPart, RangerQuest,
    RawGalaxy, RawItem, RawSave, RawShip, RawState, RoutePoint as RRoute, SatelliteNoKind,
    SatelliteTail, Script, ScriptItem, ScriptShip as RScriptShip, ScriptStar, ScriptTemplate,
    ServiceStation, ShipBody, ShipCommon, ShipInfo, ShipTail, SpaceImage as RImage, Star as RStar,
    StationMarket, StationTail, StorageItem, Target, TranclucTail, TreasureTail, UselessTail,
    Var as RVar, VarValue, WeaponTail,
};
use mv_script::{Value, Var};
use mv_world::OrderKind;
use mv_world::model::{GearItem, ModRef, Planet, Ship, ShipId, StarId, World};
use std::collections::BTreeMap;

pub const MONEY_KEY: u32 = 0xA4A5_76AD;

/// Расы в заголовке сейва: по номеру расы 0…4.
const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];

/// Виды выстрела своего орудия мода по номеру.
const SHOTS: [&str; 8] = [
    "Normal",
    "Chain",
    "Splash",
    "Exploder",
    "AreaDamage",
    "Torpedo",
    "Missile",
    "Rocket",
];

pub fn export(w: &World, me: ShipId, name: &str) -> anyhow::Result<RawSave> {
    let restored = w.with_packed_drones();
    let w = restored.as_ref();
    let ship = w
        .ships
        .get(&me)
        .ok_or_else(|| anyhow::anyhow!("корабля игрока {me} нет в мире"))?;
    anyhow::ensure!(
        !ship.hyper || ship.planet.is_some(),
        "копия .sav недоступна во время гиперперехода, дождитесь прилёта"
    );
    let x = Exporter { w, me };
    let mut state = x.state(ship);
    let fixed = crate::vanilla_refs::fix_refs(&mut state);
    if fixed > 0 {
        tracing::info!(
            "копия в формате ванили «{name}»: снято ссылок на исчезнувшие объекты — {fixed}"
        );
    }
    let race = RACES
        .get(usize::try_from(ship.race).unwrap_or(2))
        .copied()
        .unwrap_or("People");
    Ok(RawSave {
        header: [
            "RSG".into(),
            "v167".into(),
            name.into(),
            w.day.to_string(),
            ship.ai.money.to_string(),
            w.players
                .values()
                .find(|p| p.ship == me)
                .map_or_else(|| ship.name.clone(), |p| p.name.clone()),
            race.into(),
            "EZ".into(),
        ],
        previews: [Vec::new(), Vec::new()],
        seed: (w.day as i32).wrapping_mul(7919).wrapping_add(me as i32),
        zl01: true,
        state,
        film: vec![0; 4],
    })
}

pub fn export_bytes(
    w: &World,
    me: ShipId,
    name: &str,
    shots: &ShotTypes,
) -> anyhow::Result<Vec<u8>> {
    let mut s = export(w, me, name)?;
    fix_ammo(&mut s, shots);
    Ok(s.to_bytes(shots)?)
}

struct Exporter<'a> {
    w: &'a World,
    me: ShipId,
}

const SCREEN_SPACE: i32 = 16;
const SCREEN_PLANET: i32 = 5;
const SCREEN_EMPTY_PLANET: i32 = 6;
const SCREEN_STATION: i32 = 20;

/// Вид военной базы — служебная станция игрока без моста.
const MILITARY_BASE: i32 = 8;

fn f32of(v: f64) -> f32 {
    v as f32
}

fn u8of(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

fn u16of<T: TryInto<u16>>(v: T) -> u16 {
    v.try_into().unwrap_or(u16::MAX)
}

fn opt(s: &str) -> OptStr {
    OptStr((!s.is_empty()).then(|| s.to_string()))
}

fn module(m: &Option<ModRef>) -> Module {
    m.as_ref().map_or(Module { index: 0, hash: 0 }, |m| Module {
        index: m.index,
        hash: m.hash,
    })
}

fn target((kind, id): (u8, u32)) -> Target {
    Target {
        kind: kind.min(4),
        id: if kind == 0 { 0 } else { id },
    }
}

/// В записи формы нужны обе величины. У импортированной формы исходник важнее
/// настроек текущей установки. Для созданной в этой партии записи берём его из описания формы.
#[derive(Default)]
struct SavedUi {
    states: Vec<mv_data::sav::raw::UiState>,
    texts: Vec<[String; 4]>,
    images: Vec<[String; 4]>,
    positions: Vec<mv_data::sav::raw::UiPosition>,
    sizes: Vec<mv_data::sav::raw::UiSize>,
}

fn saved_ui(w: &World, me: ShipId) -> SavedUi {
    use mv_data::sav::raw::{UiPosition, UiSize, UiState};
    use mv_world::uiform::FormTree;
    let a = &w.ai;
    let mut ui = mv_proto::UiOverrides {
        state: a.interface_state.clone(),
        pos: a.interface_pos.clone(),
        text: a.interface_text.clone(),
        image: a.interface_image.clone(),
        size: a.interface_size.clone(),
    };
    if let Some(local) = w
        .players
        .iter()
        .find(|(_, p)| p.ship == me)
        .and_then(|(id, _)| a.player_ui.get(id))
    {
        local.state.apply(&mut ui.state, false);
        local.pos.apply(&mut ui.pos, true);
        local.text.apply(&mut ui.text, false);
        local.image.apply(&mut ui.image, false);
        local.size.apply(&mut ui.size, true);
    }
    let empty = Default::default();
    let old = a.original_ui.as_ref().unwrap_or(&empty);
    let mut forms = BTreeMap::new();
    let mut elem = |form: &str, path: &str| {
        let t = forms
            .entry(form.to_owned())
            .or_insert_with(|| FormTree::build(&w.cfg_main, &w.cfg_lang, form))
            .as_ref()?;
        let id = t.find_dotted(&path.replace(':', "."))?;
        Some(t.nodes[id].clone())
    };
    fn orig<T: Clone>(values: &[(String, String, T)], form: &str, path: &str) -> Option<T> {
        values
            .iter()
            .find(|(f, p, _)| f == form && p == path)
            .map(|v| v.2.clone())
    }
    let mut out = SavedUi::default();
    for (form, path, v) in ui.state {
        let orig = orig(&old.state, &form, &path).unwrap_or_else(|| match elem(&form, &path) {
            Some(e) if !e.active => 0,
            Some(e) if e.is_button() && e.disable => 2,
            _ => 1,
        });
        out.states.push(UiState {
            form,
            path,
            state: u8of(v),
            orig,
        });
    }
    for (f, p, v) in ui.text {
        let base = orig(&old.text, &f, &p)
            .or_else(|| elem(&f, &p).map(|e| e.text))
            .unwrap_or_default();
        out.texts.push([f, p, v, base]);
    }
    for (f, p, v) in ui.image {
        let base = orig(&old.image, &f, &p)
            .or_else(|| {
                elem(&f, &p).map(|e| {
                    if v.starts_with("Style:") {
                        format!("Style:{}", e.style)
                    } else {
                        e.image
                    }
                })
            })
            .unwrap_or_default();
        out.images.push([f, p, v, base]);
    }
    for (form, path, [x, y, z]) in ui.pos {
        let (orig_x, orig_y, orig_depth) = orig(&old.pos, &form, &path)
            .or_else(|| elem(&form, &path).map(|e| (e.pos.0, e.pos.1, e.base_depth())))
            .unwrap_or_default();
        out.positions.push(UiPosition {
            form,
            path,
            x: orig_x.wrapping_add(x),
            y: orig_y.wrapping_add(y),
            depth: orig_depth + f64::from(z),
            orig_x,
            orig_y,
            orig_depth,
        });
    }
    for (form, path, [x, y]) in ui.size {
        let [ox, oy] = orig(&old.size, &form, &path)
            .or_else(|| elem(&form, &path).map(|e| [e.size.0, e.size.1]))
            .unwrap_or_default();
        out.sizes.push(UiSize {
            form,
            path,
            size: [x, y, ox, oy],
        });
    }
    out
}

/// Переменная скрипта: вид — по значению.
fn var(v: &Var) -> RVar {
    let (kind, value) = match &v.value {
        Value::Empty => (0, VarValue::None),
        Value::Int(i) => (1, VarValue::Int(*i)),
        Value::Dword(d) => (2, VarValue::Dword(*d)),
        Value::Float(f) => (3, VarValue::Float(*f)),
        Value::Str(s) => (4, VarValue::Str(s.clone())),
        Value::Kind(k) => (*k, VarValue::None),
        Value::Lib(s) => (6, VarValue::Lib(s.clone())),
        Value::Array(a) => (
            9,
            VarValue::Array(a.items().iter().map(global_var).collect()),
        ),
        // Экземпляр живёт только в памяти скрипта — в сейв пустым.
        _ => (0, VarValue::None),
    };
    RVar {
        name: v.name.clone(),
        kind,
        value,
    }
}

/// Переменная верхнего уровня скрипта: вид 6 — с именем библиотеки, у элементов массивов — без.
fn local_var(v: &Var) -> LocalVar {
    let mut r = var(v);
    if r.kind == 6 && !matches!(r.value, VarValue::Lib(_)) {
        r.value = VarValue::Lib(String::new());
    }
    LocalVar(r)
}

fn global_var(v: &Var) -> RVar {
    let mut r = var(v);
    if matches!(r.value, VarValue::Lib(_)) {
        r.value = VarValue::None;
    }
    r
}

/// Границы точек: размах x, y, левая, верхняя, правая, нижняя.
fn extent(points: &[[f32; 2]]) -> [f32; 6] {
    if points.is_empty() {
        return [0.0; 6];
    }
    let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in points {
        l = l.min(p[0]);
        r = r.max(p[0]);
        t = t.min(p[1]);
        b = b.max(p[1]);
    }
    [r - l, b - t, l, t, r, b]
}

impl Exporter<'_> {
    /// Экран возврата по месту игрока: у станции — 20, на необитаемой планете — 6, на прочих —
    /// 5, в космосе — 16.
    fn return_screen(&self, me: &Ship) -> i32 {
        if me.docked.is_some() {
            SCREEN_STATION
        } else if let Some(p) = me.planet {
            if self.w.planets.get(&p).is_some_and(|p| p.owner == 6) {
                SCREEN_EMPTY_PLANET
            } else {
                SCREEN_PLANET
            }
        } else {
            SCREEN_SPACE
        }
    }

    fn ship_ref(&self, id: u32) -> u32 {
        if self.w.ships.contains_key(&id) {
            id
        } else {
            0
        }
    }

    /// Следующий свободный номер корабля.
    fn next_ship_id(&self) -> u32 {
        self.w.ai.next_ship_id.max(self.w.next_ship_id)
    }

    fn spare_station(&self, sh: &Ship) -> ShipBody {
        let w = self.w;
        let base = w
            .ships
            .values()
            .filter(|s| s.ship_type == MILITARY_BASE && s.id != sh.id)
            .min_by_key(|s| (s.star != sh.star, s.id));
        let mut relations = base.map_or_else(Vec::new, |b| b.ai.relations.clone());
        relations.resize(w.ai.ranger_ids.len(), 0);
        ShipBody {
            common: ShipCommon {
                id: self.next_ship_id(),
                name: base.map_or_else(String::new, |b| b.name.clone()),
                kind: u8of(MILITARY_BASE),
                owner: base.map_or(0, |b| u8of(b.owner)),
                x: f32of(sh.x),
                y: f32of(sh.y),
                birth_day: w.day,
                pilot_race: base.map_or(0, |b| u8of(b.race)),
                graph: base.map_or_else(String::new, |b| b.graph.clone()),
                alpha: 255,
                relations: L16(relations),
                ..ShipCommon::default()
            },
            tail: ShipTail::Station(Box::new(StationTail {
                probe: SatelliteNoKind(
                    self.item(
                        &GearItem {
                            kind: 73,
                            condition: 100.0,
                            ..GearItem::default()
                        },
                        0.0,
                        0.0,
                    )
                    .body,
                ),
                ..StationTail::default()
            })),
        }
    }

    fn state(&self, me: &Ship) -> RawState {
        let w = self.w;
        let cam = w.saved_camera.as_ref().filter(|c| c.ship == self.me);
        let (cx, cy, follow, panel) = match cam {
            Some(c) => (c.x, c.y, c.follow, c.panel),
            None => (me.x.round() as i32, me.y.round() as i32, true, false),
        };
        let prepared = w.prepared.contains(&me.star);
        RawState {
            return_screen: self.return_screen(me),
            camera_x: cx,
            camera_y: cy,
            ui_flags: [
                u8::from(panel),
                0,
                u8::from(follow),
                0,
                0,
                0,
                0,
                u8::from(prepared),
            ],
            tips: me.ai.tips,
            zero_after_tips: 0,
            messages: L32(me
                .ai
                .messages
                .iter()
                .map(|m| RMessage {
                    key: m.key.clone(),
                    kind: m.kind,
                    sound: m.sound as i32,
                    day: m.day,
                    text: m.text.clone(),
                    zero: 0,
                    ships: m.ships,
                    planets: m.planets,
                    read: m.read,
                    sound_played: m.read,
                    pic: m.pic.clone(),
                })
                .collect()),
            // «В руке» — порядок ячеек полосы трюма.
            hand: L16(mv_world::hold_order::hold_cells(&me.ai.hold, me)),
            galaxy: self.galaxy(me),
        }
    }

    /// В однопользовательской копии только выбранный корабль имеет запись игрока.
    /// Переносим роль в группе скрипта, не номера кораблей
    /// в самом мире, приказы, цели и переменные заданий.
    fn script_player_slot(&self, script: &mv_script::state::ScriptRec) -> Option<usize> {
        if script.ships.iter().any(|r| r.ship == self.me) {
            return None;
        }
        let code = self.w.script_code.get(&script.file);
        let mut roles = script.ships.iter().enumerate().filter(|(_, r)| {
            let Some(ship) = self.w.ships.get(&r.ship) else {
                return false;
            };
            if !ship.human && ship.player.is_none() && ship.look.label != 255 {
                return false;
            }
            // При экспорте слепка без .scr известен только список участников.
            // При нескольких привязках людей не угадываем, кому досталась роль.
            code.is_none_or(|c| {
                usize::try_from(r.group)
                    .ok()
                    .and_then(|i| c.file.groups.get(i))
                    .is_some_and(|g| g.player)
            })
        });
        let (index, _) = roles.next()?;
        roles.next().is_none().then_some(index)
    }

    /// Номер запущенного скрипта шаблона `t` в файле. У кого сюжет клана свой, в файле его главы вместо общих
    /// ([`mv_world::World::script_exported`]), и шаблон указывает на них: иначе игра запустила бы главу второй раз.
    fn template_slot(&self, t: &mv_script::state::Template) -> i32 {
        let list = &self.w.ai.scripts.scripts;
        let common = usize::try_from(t.active).ok();
        let kept = |k: usize| self.w.script_exported(&list[k], self.me);
        let file = format!("Script.{}", t.name);
        let mine = || (list.iter()).position(|r| r.owner == self.me && r.file == file);
        let at = (common.filter(|&k| k < list.len() && kept(k))).or_else(mine);
        at.map_or(-1, |k| (0..k).filter(|&i| kept(i)).count() as i32)
    }

    fn galaxy(&self, me: &Ship) -> RawGalaxy {
        let w = self.w;
        let a = &w.ai;
        let star_order: Vec<StarId> = if a.star_order.is_empty() {
            w.stars.keys().copied().collect()
        } else {
            let mut v: Vec<StarId> = a
                .star_order
                .iter()
                .copied()
                .filter(|id| w.stars.contains_key(id))
                .collect();
            let rest: Vec<StarId> = w
                .stars
                .keys()
                .filter(|id| !v.contains(id))
                .copied()
                .collect();
            v.extend(rest);
            v
        };
        let mut planet_ids: Vec<u32> = a
            .planet_order
            .iter()
            .copied()
            .filter(|id| w.planets.contains_key(id))
            .collect();
        planet_ids.extend(
            w.planets
                .keys()
                .filter(|id| !a.planet_order.contains(id))
                .copied(),
        );
        // Правила выключены — список пуст: в файле тогда не нули.
        let mut rules = mv_world::newgame_start::RULES_OFF;
        for (d, s) in rules.iter_mut().zip(&a.rules) {
            *d = *s;
        }
        let max_item = self.max_item_id();
        let ui = saved_ui(w, self.me);
        let mut boss_turns = [0i32; 14];
        for (d, s) in boss_turns.iter_mut().zip(&a.boss_turns) {
            *d = *s as i32;
        }
        let news: Vec<News> = (0..a.news.len())
            .map(|i| News {
                id: a.news_ids.get(i).copied().unwrap_or(0),
                day: a.news_days.get(i).copied().unwrap_or(w.day),
                kind: a.news[i],
                text: a.news_texts.get(i).cloned().unwrap_or_default(),
            })
            .collect();
        // Игра ищет описание делением пополам: в таблице не по имени «Cant find custom weapon info» сорвёт загрузку.
        let mut custom_weapons = a.custom_weapons.clone();
        mv_world::custom_weapons::sort(&mut custom_weapons);
        RawGalaxy {
            mods: w.mods_line.clone(),
            seed: a.seed,
            // Запись, создавшая станции-двойники, хранит генератор до них.
            rng: a.first_rng.unwrap_or(a.rng),
            avg_capital: a.avg_capital,
            max_capital: a.max_capital,
            avg_strength: f32of(a.avg_strength),
            max_strength: f32of(a.max_strength),
            protect_flags: a.protection.flags,
            zero_10: 0,
            cheat_points: a.protection.cheat_points,
            saves: 0,
            loads: a.loads as i32,
            custom_weapons: CustomWeapons(L16(custom_weapons
                .iter()
                .map(|c| RWeapon {
                    name: c.name.clone(),
                    tech: c.tech,
                    invention: c.invention,
                    k_cost: f32of(c.k_cost),
                    ints: [
                        c.dmg_min,
                        c.dmg_max,
                        c.avg_size,
                        c.avg_range,
                        c.shot_speed,
                        c.missile_range,
                        c.missile_vmax,
                        c.missile_vmin,
                    ],
                    missile_hit: c.missile_hit,
                    flags: c.flags,
                    shot_kind: SHOTS.iter().position(|s| *s == c.shot).unwrap_or(0) as u8,
                    shots: c.shots,
                    attacks: c.attacks,
                    radius2: f32of(c.radius2),
                    drop: f32of(c.drop),
                    levels: c.levels.map(f32of),
                    graphics: [
                        opt(&c.graphics[0]),
                        opt(&c.graphics[1]),
                        opt(&c.graphics[2]),
                    ],
                    palette: c.palette,
                    availability: c.availability,
                    planet_kind: c.planet_kind,
                })
                .collect())),
            constellations: L16(a
                .constellations
                .iter()
                .map(|c| self.constellation(c))
                .collect()),
            stars: L16(star_order.iter().map(|id| self.star(*id)).collect()),
            black_holes: L16(w
                .holes
                .values()
                .map(|h| BlackHole {
                    id: h.id,
                    star1: h.star1,
                    x1: f32of(h.x1),
                    y1: f32of(h.y1),
                    star2: h.star2,
                    x2: f32of(h.x2),
                    y2: f32of(h.y2),
                    day: h.day,
                    kind: h.kind,
                    graph: if h.graph.is_empty() {
                        mv_world::ai::galaxy::HOLE_GRAPH.into()
                    } else {
                        h.graph.clone()
                    },
                    map: h.map.clone(),
                })
                .collect()),
            vault: L16(a
                .vault
                .iter()
                .map(|(n, it)| (n.clone(), self.item(it, 0.0, 0.0)))
                .collect()),
            // Ворота загруженного сейва живы до первых посчитанных суток.
            gates: L16(w
                .saved_gates
                .iter()
                .filter(|g| g.day == w.day && g.star == me.star)
                .map(|g| RGate {
                    x: g.x,
                    y: g.y,
                    angle: g.angle,
                    size: g.side,
                    text: g.text.clone(),
                })
                .collect()),
            planet_ids: L16(planet_ids),
            ranger_ids: L16(a.ranger_ids.clone()),
            ranger_quotas: a.ranger_quotas,
            keller_star: a.keller_star,
            keller_state: a.keller_state,
            temp_shop: L16::default(),
            globals: L32((w.own_seen(None, &a.scripts.globals, self.me).iter())
                .map(global_var)
                .collect()),
            templates: L16(a
                .scripts
                .templates
                .iter()
                .map(|t| ScriptTemplate {
                    name: t.name.clone(),
                    runs: t.runs,
                    last_day: t.last_day,
                    active: self.template_slot(t),
                })
                .collect()),
            scripts: L16(a
                .scripts
                .scripts
                .iter()
                .filter(|s| w.script_exported(s, self.me))
                .map(|s| {
                    let player_slot = self.script_player_slot(s);
                    Script {
                        file: s.file.clone(),
                        ether: L32(s.ether.clone()),
                        init_vars: L16((w.own_seen(Some(&s.file), &s.init_vars, self.me).iter())
                            .map(local_var)
                            .collect()),
                        turn_vars: L16(s.turn_vars.iter().map(local_var).collect()),
                        stars: L32(s
                            .stars
                            .iter()
                            .map(|st| ScriptStar {
                                name: st.name.clone(),
                                star: st.star,
                                planets: L32(st.planets.clone()),
                                tail: st.tail,
                            })
                            .collect()),
                        items: L32(s
                            .items
                            .iter()
                            .map(|it| ScriptItem {
                                name: it.name.clone(),
                                sellable: it.sellable,
                                nums: it.nums,
                                strs: it.strs.clone(),
                                use_text: it.use_text.clone(),
                                action_text: it.action_text.clone(),
                                id: it.id,
                            })
                            .collect()),
                        // Корабли скрипта ведёт сам движок скриптов (`scripts/launch.rs`); список ИИ
                        // `ai.script_ships` — производный.
                        ships: L16(s
                            .ships
                            .iter()
                            .enumerate()
                            // Место в группе игрока — только у него самого.
                            .filter(|(_, sh)| {
                                sh.ship == self.me
                                    || !mv_world::scripts::player_group(&s.file)
                                    || !s.ships.iter().any(|x| x.ship == self.me)
                            })
                            .map(|(index, sh)| RScriptShip {
                                group: sh.group,
                                ship: if player_slot == Some(index) {
                                    self.me
                                } else {
                                    sh.ship
                                },
                                data: sh.data,
                                state: sh.state,
                                text: sh.text.clone(),
                                hit: sh.hit,
                                hit_player: sh.hit_player,
                            })
                            .collect()),
                        ether_names: L16(s.ether_names.clone()),
                    }
                })
                .collect()),
            groups: L16(a
                .groups
                .iter()
                .map(|g| RGroup {
                    day: u16of(g.day),
                    seed: g.seed,
                    rng: g.rng,
                    zero: 0,
                    ships: L16(g.ships.clone()),
                    route: L16(g
                        .route
                        .iter()
                        .map(|r| RRoute {
                            kind: r.kind,
                            obj: r.obj,
                            x: f32of(r.x),
                            y: f32of(r.y),
                            wait_mode: r.wait_mode,
                            wait_day: r.wait_day,
                        })
                        .collect()),
                })
                .collect()),
            zero_30a: 0,
            zero_30b: 0,
            pirate_counts: a.pirate_counts.map(u16of),
            day: w.day,
            difficulty: a.difficulty,
            player_ship: self.me,
            player_follow: self.ship_ref(w.follow_targets.get(&self.me).copied().unwrap_or(0)),
            bosses: a.bosses.map(|id| self.ship_ref(id)),
            player_star: me.star,
            piece_star: a.piece_star,
            outstanding: a.outstanding,
            done_quests: L16(me
                .ai
                .old_quests
                .iter()
                .map(|q| DoneQuest {
                    planet: q.planet,
                    kind: q.kind,
                    number: q.number,
                    text: q.text.clone(),
                    success: q.success,
                    rejected: q.rejected,
                })
                .collect()),
            news: L16(news),
            msg_counters: {
                let (hail, silent) = w.message_counters(self.me);
                (hail, silent, 0.0)
            },
            research: a.research.map(|(p, n)| (f32of(p), n)),
            unk_47: 0.01,
            war: a.war,
            protection: Blob::default(),
            // Список, который ведёт экран системы сохраняющего; не вёл — образы сейва.
            background: L32(w
                .sky_for(self.me)
                .iter()
                .map(|i| RImage {
                    template: i.template,
                    center: i.center.map(f32of),
                    point: i.point.map(f32of),
                    zeros: [0.0; 3],
                    step: f32of(i.step),
                    frame: i.frame,
                })
                .collect()),
            hangar: [0; 9],
            protect_values: [0, 0, a.protection.values[2], 0],
            // «В переходе» — ушедшие из звёзд за сутки, их расставляет конец суток галактики; между сутками список пуст, и
            // при кораблях в гипере тоже.
            in_transit: L16(Vec::new()),
            boss_turns,
            dom_graphics: u8::from(w.dom_look.contains(&self.me)),
            jump_effect: a.jump_effect,
            iron_will: a.iron_will,
            cheat_modes: a.cheat_modes,
            next_news_id: a.next_news_id,
            next_special_day: a.next_special_day,
            events: L16(a
                .events
                .iter()
                .map(|e| REvent {
                    kind: e.kind.clone(),
                    day: e.day,
                    data: L32(e.data.clone()),
                    texts: L32(e.texts.clone()),
                })
                .collect()),
            ui_states: L16(ui.states),
            ui_texts: L16(ui.texts),
            ui_images: L16(ui.images),
            ui_positions: L16(ui.positions),
            ui_sizes: L16(ui.sizes),
            // Служебной станции без моста отдан следующий номер — счётчик на 1 дальше.
            next_ship_id: self.next_ship_id() + u32::from(!w.bridges.contains_key(&self.me)),
            next_item_id: a.next_item_id.max(max_item + 1),
            machine_hash: 0,
            fine_tune: a.protection.fine_tune,
            service_name: a.protection.dump_name.clone(),
            rules: Bytes(rules),
        }
    }

    /// Наибольший номер предмета в мире: следующий номер сейва не меньше.
    fn max_item_id(&self) -> u32 {
        let w = self.w;
        let gear = |s: &Ship| {
            s.gear
                .equipment
                .iter()
                .chain(&s.gear.artifacts)
                .map(|i| i.id)
                .max()
                .unwrap_or(0)
        };
        let ships = w.ships.values().map(gear).max().unwrap_or(0);
        let garrison = w.garrison.values().flatten().map(gear).max().unwrap_or(0);
        let shops = w
            .planets
            .values()
            .flat_map(|p| p.shop.iter().map(|i| i.id))
            .max()
            .unwrap_or(0);
        let space = w
            .stars
            .values()
            .flat_map(|s| s.items.iter().map(|i| i.id))
            .max()
            .unwrap_or(0);
        ships.max(garrison).max(shops).max(space)
    }

    fn constellation(&self, c: &mv_world::aidata::Constellation) -> RConst {
        let w = self.w;
        let (mut sx, mut sy, mut n) = (0.0f64, 0.0f64, 0.0f64);
        for id in &c.stars {
            if let Some(s) = w.stars.get(id) {
                sx += s.x;
                sy += s.y;
                n += 1.0;
            }
        }
        // Сохранения до этого поля — среднее по звёздам.
        let middle = [f32of(sx / f64::max(n, 1.0)), f32of(sy / f64::max(n, 1.0))];
        let center = c.center.unwrap_or(middle);
        let all: Vec<[f32; 2]> = c.polygons.iter().flatten().copied().collect();
        let e = extent(&all);
        let poly = |v: &Vec<Vec<[f32; 2]>>| {
            L16(v
                .iter()
                .map(|p| Polygon {
                    points: L16(p.clone()),
                    extent: extent(p),
                })
                .collect())
        };
        RConst {
            id: c.id,
            visible: w.constellation_open_for(Some(self.me), c),
            unk: 0,
            center,
            star_ids: L16(c.stars.clone()),
            neighbor_ids: L16(c.neighbors.clone()),
            edges: L16(c.edges.clone()),
            hidden_edges: L16(c.hidden_edges.clone()),
            bounds: [
                e[2] as i32,
                e[3] as i32,
                e[4] as i32,
                e[5] as i32,
                e[0] as i32,
                e[1] as i32,
            ],
            links: L16(c.links.clone()),
            polygons: poly(&c.polygons),
            hidden_polygons: poly(&c.hidden_polygons),
        }
    }

    fn star(&self, id: StarId) -> RStar {
        let w = self.w;
        let s = &w.stars[&id];
        let mut planets: Vec<&Planet> = s.planets.iter().filter_map(|p| w.planets.get(p)).collect();
        // Порядок планет звезды — как в общем списке планет (там порядок сейва).
        let order: BTreeMap<u32, usize> =
            w.ai.planet_order
                .iter()
                .enumerate()
                .map(|(i, p)| (*p, i))
                .collect();
        planets.sort_by_key(|p| (order.get(&p.id).copied().unwrap_or(usize::MAX), p.id));
        let mut ships: Vec<&Ship> = w.ships.values().filter(|sh| sh.star == id).collect();
        ships.sort_by_key(|sh| (sh.list_pos, sh.id));
        let gear = &w.ai.space_gear;
        let space_item =
            |id: u32, kind: u8, x: f64, y: f64, size: i32, count: i32, price: i32, flag: bool| {
                let mut g = gear.get(&id).cloned().unwrap_or_else(|| GearItem {
                    kind,
                    size,
                    price,
                    id,
                    ..GearItem::default()
                });
                g.id = id;
                g.kind = kind;
                g.size = size;
                if kind <= 7 || matches!(kind, 69 | 75) {
                    g.count = count;
                }
                g.scatter = flag;
                self.item(&g, x, y)
            };
        RStar {
            id,
            seed: s.seed,
            rng: s.rng,
            name: s.name.clone(),
            x: f32of(s.x),
            y: f32of(s.y),
            system_radius: s.sys_radius.round().clamp(0.0, 65535.0) as u16,
            bg: u8of(s.bg),
            planets: L16(planets.iter().map(|p| self.planet(p)).collect()),
            asteroids: L16(s
                .asteroids
                .iter()
                .map(|a| mv_data::sav::raw::Asteroid {
                    id: a.id,
                    graph: a.graph.clone(),
                    x: a.px,
                    y: a.py,
                    vx: a.vx,
                    vy: a.vy,
                    mass: a.mass,
                    minerals: a.minerals,
                })
                .collect()),
            ships: L16(ships.iter().map(|sh| self.ship(sh)).collect()),
            items: L16(s
                .items
                .iter()
                .map(|i| {
                    let ai = s.ai.items.iter().find(|a| a.id == i.id);
                    let mut it = space_item(
                        i.id,
                        i.kind,
                        i.x,
                        i.y,
                        i.size,
                        i.count,
                        ai.map_or(0, |a| a.price),
                        i.flag,
                    );
                    let b = &mut it.body;
                    b.common.owner = i.owner;
                    if i.kind > 7 {
                        if i.dom_series != 0 {
                            b.equip.dom_series = i.dom_series;
                        }
                        if b.equip.faction.0.is_none() {
                            b.equip.faction = opt(&i.faction);
                        }
                        if b.equip.config_name.0.is_none() {
                            b.equip.config_name = opt(&i.config_name);
                        }
                    }
                    it
                })
                .collect()),
            flying: L16(s
                .ai
                .flying
                .iter()
                .map(|i| {
                    // Точка выброса — из записи полёта; без неё предмет стоял бы у звезды и сгорел.
                    let from = (self.w.ai.script_landing.get(&id))
                        .and_then(|v| v.iter().find(|x| x.id == i.id))
                        .map_or((i.x, i.y), |x| (x.x, x.y));
                    FlyingItem {
                        x: f32of(i.x),
                        y: f32of(i.y),
                        source: 0,
                        flag: false,
                        item: space_item(
                            i.id, i.kind, from.0, from.1, i.size, i.count, i.price, false,
                        ),
                    }
                })
                .collect()),
            missiles: L16(s
                .missiles
                .iter()
                .map(|m| Projectile {
                    look: if m.name.is_empty() {
                        m.kind
                    } else {
                        mv_world::custom_weapons::KIND
                    },
                    look_name: m.name.clone(),
                    body: ProjectileBody {
                        id: m.id,
                        weapon: m.weapon,
                        kind: m.kind,
                        tech: m.tech,
                        damage: m.damage,
                        mm: module(&m.mm),
                        special: module(&m.special),
                        x: m.x,
                        y: m.y,
                        heading: m.heading,
                        turn: m.turn,
                        star: id,
                        owner: m.owner,
                        target: target(m.target),
                        shot: m.shot,
                        ticks: m.ticks,
                        src_heading: m.src_heading,
                        speed: m.speed,
                        max_speed: m.max_speed,
                        prev_target: target(m.prev_target),
                        last: m.last,
                    },
                })
                .collect()),
            constellation: s.ai.constellation,
            process: "Process.Normal".into(),
            battle: s.ai.battle,
            levels: (0, 0),
            control: s.ai.control,
            faction_name: s.ai.faction_name.clone(),
            safe_radius: f32of(s.safe_radius),
            damage_radius: f32of(s.damage_radius),
            radius: s.sys_radius.round().clamp(0.0, 65535.0) as u16,
            graph: s.graph.clone(),
            player_battle: false,
            unk_byte: 0,
            counters: [
                s.days_without_player,
                s.days_without_birth,
                s.ai.seen_days[0],
                s.ai.seen_days[1],
                s.ai.rewards_day,
                s.presence,
            ],
            no_dominators: s.ai.no_dominators,
            dominion: self.ship_ref(s.ai.dominion),
            map_label: s.ai.map_label.clone(),
            infos: L16(s
                .ai
                .custom_infos
                .iter()
                .map(|i| {
                    (
                        i.name.clone(),
                        i.icon.clone(),
                        i.text.clone(),
                        i.key.clone(),
                        i.place,
                    )
                })
                .collect()),
        }
    }

    fn planet(&self, p: &Planet) -> RPlanet {
        let w = self.w;
        let e = &p.econ;
        let done = w.explored(self.me, p.id);
        let mut surface = p.surface;
        for (k, n) in done.into_iter().enumerate() {
            surface[2 * k + 1] = n;
        }
        RPlanet {
            id: p.id,
            seed: p.seed,
            rng: p.ai.rng,
            name: p.name.clone(),
            orbit_angle: f32of(p.orbit_angle),
            orbit_radius: f32of(p.orbit_r),
            orbit_speed: f32of(p.orbit_speed),
            zero_after_orbit: 0,
            size: p.size,
            surface,
            orbits: p.orbits,
            landed: p.ai.landed,
            inventions: e.inventions,
            invention_current: e.invention_current,
            invention_points: e.invention_points,
            research_ceiling: e.research_ceiling,
            research_step: e.research_step,
            population: e.population,
            economy: e.economy,
            money: e.money,
            owner: u8of(p.owner),
            race: u8of(p.race),
            government: e.government,
            market: e.market.map(|m| PlanetMarket {
                count: m.count,
                price_state: m.price_state,
                buy: m.buy,
                sale: m.sale,
                scarcity_days: m.scarcity_days,
                surplus_days: m.surplus_days,
            }),
            relations: L16(p.ai.relations.clone()),
            shop: L16(p.shop.iter().map(|i| self.item(i, 0.0, 0.0)).collect()),
            garrison: L16(w
                .garrison
                .get(&p.id)
                .map(|g| g.iter().map(|sh| self.ship(sh)).collect())
                .unwrap_or_default()),
            home_counters: [
                p.ai.home_rangers,
                u16of(self.w.home_transports(p.id) as u32),
                0,
                0,
                0,
            ],
            graph_radius: u16of(p.graph_radius.max(0)),
            graph: p.graph.clone(),
            spin_ms: u16of(p.spin_ms.max(0)),
            spin_step: p.spin_step,
            ring: u8of(p.ring),
            text_quest: p.ai.text_quest.map_or(-1, |q| q as i32),
            satellites: L16(p
                .moons
                .iter()
                .enumerate()
                .map(|(i, (graph, state, angle))| PlanetSatellite {
                    id: i as u32 + 1,
                    graph: graph.clone(),
                    state: Blob(state.clone()),
                    angle: *angle,
                })
                .collect()),
            finds: L16(w
                .finds_for(self.me, p.id)
                .into_iter()
                .map(|s| &p.finds[s.index])
                .map(|f| RFind {
                    col: f.col,
                    row: f.row,
                    terrain: f.terrain,
                    cell: f.cell,
                    blocked: f.blocked,
                    item: self.item(&f.item, 0.0, 0.0),
                })
                .collect()),
            no_landing: p.no_landing,
            flags: p.ai.flags,
            main_pirate: p.ai.main_pirate,
            faction_name: p.ai.faction_name.clone(),
        }
    }

    /// Предмет: общая часть, снаряжение и хвост по виду.
    fn item(&self, g: &GearItem, x: f64, y: f64) -> RawItem {
        let kind = g.kind;
        let common = ItemCommon {
            id: g.id,
            kind,
            x: f32of(x),
            y: f32of(y),
            size: g.size,
            owner: g.owner,
            price: g.price as u32,
            destroy: g.destroy,
            custom_name: opt(&g.custom_name),
            no_drop: g.drop_ban(),
        };
        let mut body = ItemBody {
            weapon_name: if kind == 68 {
                g.name.clone()
            } else {
                String::new()
            },
            common,
            ..ItemBody::default()
        };
        if kind <= 7 {
            body.goods = (if g.count != 0 { g.count } else { g.size }, g.scatter);
            return RawItem { kind, body };
        }
        body.equip = Equipment {
            faction: opt(&g.faction),
            config_name: opt(if kind == 68 { "" } else { &g.name }),
            installed: g.installed,
            condition: f32of(g.condition),
            broken: g.broken,
            slot: g.cell,
            mm: module(&g.mm),
            special: module(&g.special),
            extra: L32(g
                .extra
                .iter()
                .map(|(m, n)| {
                    (
                        Module {
                            index: m.index,
                            hash: m.hash,
                        },
                        *n,
                    )
                })
                .collect()),
            dom_series: g.dom_series,
        };
        body.tail = match kind {
            // Числа и строки мода на артефакте — счёт «Диггера», настройки.
            8 | 9 => ItemTail::ConfigArt(ConfigArtTail {
                nums: g.data,
                strs: g.art_text.each_ref().map(|s| opt(s)),
            }),
            23 => ItemTail::Transmitter(g.power),
            25 => {
                let rec = self.w.drone_records.get(&g.id);
                // В обычном экспорте пропуски старых снимков уже восстановлены в with_packed_drones.
                let mut drone = rec.map_or_else(
                    || ShipBody {
                        tail: ShipTail::Trancluc(TranclucTail::default()),
                        ..ShipBody::default()
                    },
                    |sh| self.body(sh, 5),
                );
                // «Размер артефакта» и его системное имя игра держит и у дрона в предмете: с нулём
                // дрон мода EvoTranc в игре SRU не занимал бы места у хозяина после вылета.
                if let ShipTail::Trancluc(t) = &mut drone.tail
                    && t.art_size == 0
                {
                    (t.art_size, t.art_name) = (g.size, opt(&g.name));
                }
                ItemTail::Drone(Box::new(Drone(drone)))
            }
            42 => ItemTail::Hull(HullTail {
                durability: g.hp,
                tech: g.tech,
                armor: {
                    let armor = g.armor.clamp(i32::from(i8::MIN), i32::from(i8::MAX));
                    if armor != g.armor {
                        tracing::warn!(
                            item = g.id,
                            source = g.armor,
                            armor,
                            "копия .sav: броня вне диапазона знакового байта"
                        );
                    }
                    armor as u8
                },
                hull_kind: g.hull_kind,
                series: g.series.map_or(-1, |s| s.0),
                series_crc: g.series.map_or(0, |s| s.1),
                pirate_built: g.pirate_built,
                flagship: g.flagship,
                shields: g.capital.as_ref().is_some_and(|c| c.shields),
                interceptors: g.capital.as_ref().is_some_and(|c| c.interceptors),
                energy: g.capital.as_ref().map_or(0, |c| c.energy),
                energy_max: g.capital.as_ref().map_or(0, |c| c.energy_max),
                icpt: g
                    .capital
                    .as_ref()
                    .map_or((0, 0, 0), |c| (c.target, c.strategy, c.passes)),
            }),
            43 => ItemTail::Tank(mv_data::sav::raw::TankTail {
                tech: g.tech,
                fuel: u16of(g.fuel),
                cap: g.cap,
            }),
            44 => ItemTail::Engine(mv_data::sav::raw::EngineTail {
                tech: g.tech,
                speed: g.speed,
                jump: g.jump,
                out: g.out,
            }),
            45 => ItemTail::Radar(g.tech, g.radar),
            46 => ItemTail::Scanner(g.tech, g.scanner),
            47 => ItemTail::Droid(g.tech, g.droid),
            48 => ItemTail::Hook(mv_data::sav::raw::HookTail {
                tech: g.tech,
                power: g.hook_power,
                range: g.hook_range,
                vmin: f32of(g.hook_min),
                vmax: f32of(g.hook_max),
            }),
            49 => ItemTail::Defense(g.tech, f32of(g.defense.unwrap_or(1.0))),
            50..=68 => ItemTail::Weapon(WeaponTail {
                tech: g.tech,
                range: g.range,
                dmg_min: g.dmg_min,
                dmg_max: g.dmg_max,
                target: target(g.target),
                // Есть ли боезапас — решает правило установки при записи (`fix_ammo`).
                ammo: g.ammo,
            }),
            // У протоплазмы число — в размере, как и у лежащей в космосе.
            69 | 75 => ItemTail::Stack(if g.count != 0 { g.count } else { g.size }, g.scatter),
            70 => ItemTail::Useless(UselessTail {
                text: g.text.clone(),
                data: g.data,
            }),
            72 => ItemTail::Cistern(g.cap, g.fuel as i32),
            73 => ItemTail::Satellite(g.satellite.as_ref().map_or_else(Default::default, |s| {
                SatelliteTail {
                    kind: s.kind,
                    place: s.place,
                    planet: s.planet,
                    speed: s.speed,
                    wear: s.wear,
                }
            })),
            74 => ItemTail::Treasure(g.treasure.as_ref().map_or_else(Default::default, |t| {
                TreasureTail {
                    planet: t.planet,
                    texts: [t.source.clone(), t.pages[0].clone(), t.pages[1].clone()],
                }
            })),
            _ => ItemTail::None,
        };
        RawItem { kind, body }
    }

    /// Корабль в списке звезды: метка и запись.
    fn ship(&self, sh: &Ship) -> RawShip {
        let label = if sh.id == self.me {
            255
        } else if sh.look.label == 255 || sh.human {
            1
        } else if sh.look.label <= 13 {
            sh.look.label
        } else {
            u8of(sh.ship_type).min(13)
        };
        RawShip {
            label,
            body: self.body(sh, label),
        }
    }

    fn body(&self, sh: &Ship, class: u8) -> ShipBody {
        let a = &sh.ai;
        let ordinary = || Ordinary {
            wins: a.wins,
            system_wins: a.system_wins,
            ceremony_planet: a.ceremony.0,
            ceremony_stake: a.ceremony.1,
            rank: a.rank,
            rank_points: u16of(a.rank_points),
            pirate_rank: a.pirate_rank,
            pirate_points: a.pirate_points,
            last_planet: if class == 2 && a.last_planet == 0 {
                sh.planet.unwrap_or(a.home)
            } else {
                a.last_planet
            },
            tribute_day: a.tribute_day,
        };
        let ranger = || RangerPart {
            career: a.career,
            advance: a.advance,
            preference: a.preference,
            aggression: a.aggression,
            quests: L16(a
                .quests
                .iter()
                .map(|q| RangerQuest {
                    kind: q.kind,
                    number: q.number,
                    deadline: q.deadline,
                    reward: q.reward,
                    planet: q.planet,
                    target: q.target,
                    done: q.done,
                    text: q.text.clone(),
                    text2: q.end.clone(),
                    text3: q.special.clone(),
                })
                .collect()),
            activity: a.activity,
            prison: a.prison,
            last_station: a.last_station,
            base_nodes: a.base_nodes,
            programs: a.programs,
            unrated: a.unrated,
        };
        let tail = match class {
            0 => {
                let (kind, series) = sh.look.dominator.unwrap_or((0, 0));
                ShipTail::Dominator(DominatorTail {
                    kind,
                    series,
                    program_day: a.dom_program.0,
                    program: a.dom_program.1,
                })
            }
            1 => ShipTail::Ranger(ordinary(), ranger()),
            2 | 4 => ShipTail::Transport(ordinary(), a.sub_kind),
            3 => ShipTail::Pirate(
                ordinary(),
                PirateTail {
                    prison: a.prison,
                    kind: sh.look.pirate_kind,
                    pressure: f32of(a.pressure),
                },
            ),
            5 => {
                let d = a.drone.as_ref();
                ShipTail::Trancluc(TranclucTail {
                    master: d.map_or(0, |d| d.master),
                    follow: d.is_some_and(|d| d.follow),
                    seek: d.is_some_and(|d| d.seek),
                    arrange: d.is_some_and(|d| d.arrange),
                    art_size: d.and_then(|d| d.item.as_ref()).map_or(0, |i| i.size),
                    art_name: opt(d.and_then(|d| d.item.as_ref()).map_or("", |i| &i.name)),
                    collect: d.map_or([false; 7], |d| d.collect),
                    land: d.map_or([false; 2], |d| d.land),
                    store: d.is_some_and(|d| d.store),
                })
            }
            6..=13 => ShipTail::Station(Box::new(self.station(sh))),
            _ => ShipTail::Player(ordinary(), ranger(), Box::new(self.player(sh))),
        };
        ShipBody {
            common: self.common(sh),
            tail,
        }
    }

    fn station(&self, sh: &Ship) -> StationTail {
        let a = &sh.ai;
        let mut market: [StationMarket; 8] = Default::default();
        if let Some(m) = &sh.market {
            for (d, s) in market.iter_mut().zip(m) {
                *d = StationMarket {
                    count: s.count,
                    price_state: s.price_state,
                    buy: s.buy,
                    sale: s.sale,
                };
            }
        }
        let probe = a.probe_offer.as_ref().map_or_else(
            || {
                let mut g = GearItem {
                    kind: 73,
                    ..GearItem::default()
                };
                g.condition = 100.0;
                g
            },
            |p| p.clone(),
        );
        StationTail {
            shop: L16(sh.shop.iter().map(|i| self.item(i, 0.0, 0.0)).collect()),
            market,
            age: a.station_age,
            fly_star: a.station_fly_to.0,
            fly_day: a.station_fly_to.1,
            probe: SatelliteNoKind(self.item(&probe, 0.0, 0.0).body),
            sponsored: a.sponsored,
            special: a.special_service,
            no_landing: a.no_landing,
            shop_mode: a.shop_mode,
        }
    }

    fn common(&self, sh: &Ship) -> ShipCommon {
        let a = &sh.ai;
        let g = &sh.gear;
        let mut health = [(0.0f32, 0i32, 0i32, 0i32); 24];
        for (i, h) in health.iter_mut().enumerate() {
            let d = a.health.days.get(i).copied().unwrap_or([0; 3]);
            *h = (
                f32of(g.health.get(i).copied().unwrap_or(0.0)),
                d[0],
                d[1],
                d[2],
            );
        }
        let cargo = a.cargo.map(|c| RCargo {
            count: c.count,
            value: c.cost,
            bought: c.bought,
            bought_sum: c.paid,
        });
        ShipCommon {
            id: sh.id,
            name: sh.name.clone(),
            type_key: a.type_key.clone(),
            kind: u8of(sh.ship_type),
            owner: u8of(sh.owner),
            x: f32of(sh.x),
            y: f32of(sh.y),
            from_star: sh.from_star,
            planet: sh.planet.unwrap_or(0),
            docked_to: sh.docked.unwrap_or(0),
            home_planet: a.home,
            cargo,
            money: a.money,
            seed: sh.seed & i32::MAX as u32,
            rng: a.rng,
            birth_day: a.birth_day,
            face: a.face,
            pilot_race: u8of(sh.race),
            equipment: L16(g.equipment.iter().map(|i| self.item(i, 0.0, 0.0)).collect()),
            artifacts: L16(g.artifacts.iter().map(|i| self.item(i, 0.0, 0.0)).collect()),
            drop: L16(a.sure_drop.iter().map(|i| self.item(i, 0.0, 0.0)).collect()),
            bonuses: L16(g.bonuses.clone()),
            effects: L16(a
                .effects
                .iter()
                .map(|e| (e.kind, e.power, e.source))
                .collect()),
            infos: L32(a
                .infos
                .iter()
                .filter(|i| !i.deleted)
                .filter(|i| sh.id == self.me || !mv_world::scripts::player_info(&i.kind))
                .map(|i| ShipInfo {
                    kind: i.kind.clone(),
                    desc: i.desc.clone(),
                    data: i.data,
                    texts: i.texts.clone(),
                })
                .collect()),
            pickups: L16(a.pickups.clone()),
            dropped: L16(a.dropped.clone()),
            enemy: a.enemy,
            truce: a.truce,
            partner: a.partner,
            partner_days: a.partner_days,
            afterburner: sh.afterburner,
            course: f32of(sh.angle),
            order: ROrder {
                kind: match sh.order.kind {
                    OrderKind::TakeOff
                        if sh.id == self.me && (sh.planet.is_some() || sh.docked.is_some()) =>
                    {
                        OrderKind::None
                    }
                    k => k,
                }
                .code(),
                state: sh.order.state,
                // Без приказа, в полёте к точке и на взлёте объекта нет: номер, оставшийся от прежнего, игра
                // не превращает в ссылку и падает в расчёте первых же суток.
                obj: match sh.order.kind {
                    OrderKind::None | OrderKind::Fly | OrderKind::TakeOff => 0,
                    _ => sh.order.obj,
                },
                x: f32of(sh.order.x),
                y: f32of(sh.order.y),
            },
            order_absolute: a.absolute,
            kidnapped: a.kidnapped,
            days_docked: a.days_docked,
            script_absolute: a.script_absolute,
            dom_graph: false,
            graph: sh.graph.clone(),
            alpha: sh.look.alpha,
            hyper: sh.hyper && sh.planet.is_none(),
            collision_radius: f32of(sh.collision_radius),
            relations: L16(a.relations.clone()),
            rewards: L8(a.rewards.clone()),
            to_destroy: a.to_destroy,
            skills: a.skills,
            nodes: a.nodes,
            exp: a.exp.clamp(0, i64::from(u32::MAX)) as u32,
            free_exp: a.free_exp.clamp(0, i64::from(u32::MAX)) as u32,
            no_player_days: a.no_player_days,
            money_copy: a.money ^ MONEY_KEY,
            group_step: a.group_step,
            health,
            last_day: a.last_day,
            unk_54: 0,
            chameleon: sh.look.chameleon,
            chameleon_series: sh.look.chameleon_series,
            chameleon_kind: sh.look.chameleon_kind,
            chameleon_shown: 0,
            chameleon_series_state: [0, 1, 2]
                .map(|i| (a.chameleon_revealed[i], a.chameleon_charges[i])),
            radiation: (
                f32of(a.health.radiation.0),
                a.health.radiation.1[0],
                a.health.radiation.1[1],
                a.health.radiation.1[2],
            ),
            tech_knowledge: g.tech_knowledge,
            trade: [a.trade[0], a.trade[1], a.trade[2], a.rewards_visible],
            flags: [
                u8::from(a.no_drop),
                a.target_limit,
                u8::from(a.no_talk),
                u8::from(a.no_scan),
                u8::from(sh.look.script_chameleon),
                0,
            ],
            scratches: a.scratches,
            swarm_runs: if a.swarm_paid { 0 } else { a.swarm.0 },
            swarm_source: a.swarm.1,
            swarm_graph: if a.swarm.0 > 0 && !a.swarm_paid {
                "Interceptor".into()
            } else {
                String::new()
            },
            standing: a.standing,
            smooth_speed: a.smooth_speed,
            enemy_speed: a.enemy_speed,
            smooth_eff: f32of(a.smooth[0]),
            wealth: a.wealth,
            money_share: f32of(a.smooth[1]),
            free_share: f32of(a.smooth[2]),
            price_sens: f32of(a.smooth[3]),
        }
    }

    fn player(&self, sh: &Ship) -> PlayerPart {
        let w = self.w;
        let a = &sh.ai;
        // Склад: товары и предметы этого корабля по общему порядку записей.
        let mut storage: Vec<(u64, StorageItem)> = w
            .storage
            .iter()
            .filter(|s| s.ship == sh.id)
            .map(|s| {
                let g = GearItem {
                    kind: s.kind,
                    size: s.count,
                    count: s.count,
                    price: s.price as i32,
                    ..GearItem::default()
                };
                (
                    s.order,
                    StorageItem {
                        place_kind: s.place_kind,
                        place: s.place,
                        cell: s.cell,
                        item: self.item(&g, 0.0, 0.0),
                    },
                )
            })
            .collect();
        storage.extend(w.stored_items.iter().filter(|s| s.ship == sh.id).map(|s| {
            (
                s.order,
                StorageItem {
                    place_kind: s.place_kind,
                    place: s.place,
                    cell: s.cell,
                    item: self.item(&s.item, 0.0, 0.0),
                },
            )
        }));
        storage.sort_by_key(|x| x.0);
        let mut sources: [String; 24] = Default::default();
        for (d, s) in sources.iter_mut().zip(&a.health.sources) {
            d.clone_from(s);
        }
        let bridge = w.bridges.get(&sh.id);
        let station = bridge.map_or_else(|| self.spare_station(sh), |b| self.body(&b.station, 8));
        let mode = bridge.map_or(0, |b| u8of(b.mode));
        let ach = &a.achievements;
        PlayerPart {
            in_prison: a.in_prison,
            talk_closed: a.talk_closed,
            scan_closed: a.scan_closed,
            wins: a.special_wins,
            dom_wins: a.dom_wins,
            chameleon_logic: a.chameleon_logic.map(u8of),
            storage: L32(storage.into_iter().map(|x| x.1).collect()),
            bank: mv_data::sav::raw::Bank {
                debt: a.bank.debt,
                debt_day: a.bank.debt_day,
                overdue: a.bank.overdue,
                deposit: a.bank.deposit,
                deposit_day: a.bank.deposit_day,
                deposit_days: a.bank.deposit_days,
                rate: a.bank.rate,
            },
            policies: a.policies,
            route_star: a.route_star,
            service_days: a.invest_days,
            sources,
            immunity: a.health.immunity,
            prog_rewards: a.prog_rewards,
            prog_day: a.prog_day,
            dom_mass: a.dom_mass,
            satellites: L32(a
                .satellites
                .iter()
                .map(|s| SatelliteNoKind(self.item(s, 0.0, 0.0).body))
                .collect()),
            robots: L32(a
                .robots
                .recs
                .iter()
                .map(|r| {
                    [
                        r.map, r.stats[0], r.stats[1], r.stats[2], r.stats[3], r.stats[4],
                        r.stats[5], r.result, r.mode, r.day,
                    ]
                })
                .collect()),
            robot_wins: a.robots.wins,
            robot_day: a.robots.last_day,
            robot_reject: u8::from(a.robots.reject_all),
            ill_count: a.health.ills,
            stim_count: a.health.stims,
            prison_stays: a.prison_stays,
            cells: ach.cells,
            nation_changes: u16of(a.nation_changes),
            side_changes: ach.sides,
            config_selected: a.config_sel,
            configs: L8(a
                .configs
                .iter()
                .map(|(e, r)| (L16(e.clone()), L16(r.clone())))
                .collect()),
            pirate_partners: L8(a.pirate_partners.clone()),
            flags: L8(vec![1; 6]),
            journal: L32u(a.journal.clone()),
            news: L16(a
                .own_news
                .iter()
                .map(|n| News {
                    id: n.id,
                    day: n.day,
                    kind: n.kind,
                    text: n.text.clone(),
                })
                .collect()),
            pending_dialog: 0,
            no_jump: u8::from(a.no_jump),
            true_clan: u8::from(a.true_clan),
            ach_a: ach.stats.0,
            ach_b: ach.stats.1,
            ach_c: ach.stats.2,
            exp_src: a
                .exp_src
                .map(|e| e.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32),
            station_mode: mode,
            service_station: ServiceStation(station),
            station_place: (sh.docked.unwrap_or(0), sh.planet.unwrap_or(0)),
            station_text: bridge.map_or_else(String::new, |b| b.text.clone()),
            achievements: L32(ach.got.keys().cloned().collect()),
        }
    }
}

/// Расхождение двух миров по слепку `serde`: шаблон пути (номера — `*`), число листьев, пример (путь, было, стало).
#[derive(Debug)]
pub struct Diff {
    pub pattern: String,
    pub count: usize,
    pub example: (String, String, String),
}

pub fn diff_worlds(a: &World, b: &World) -> anyhow::Result<(usize, Vec<Diff>)> {
    let va = serde_json::to_value(a)?;
    let vb = serde_json::to_value(b)?;
    let mut leaves = 0usize;
    let mut out: BTreeMap<String, Diff> = BTreeMap::new();
    walk_diff(
        &va,
        &vb,
        &mut String::new(),
        &mut String::new(),
        &mut leaves,
        &mut out,
    );
    let mut v: Vec<Diff> = out.into_values().collect();
    v.sort_by(|x, y| {
        y.count
            .cmp(&x.count)
            .then_with(|| x.pattern.cmp(&y.pattern))
    });
    Ok((leaves, v))
}

fn short(v: &serde_json::Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 80 {
        format!("{}…", s.chars().take(80).collect::<String>())
    } else {
        s
    }
}

fn walk_diff(
    a: &serde_json::Value,
    b: &serde_json::Value,
    path: &mut String,
    pat: &mut String,
    leaves: &mut usize,
    out: &mut BTreeMap<String, Diff>,
) {
    use serde_json::Value as J;
    fn note(
        out: &mut BTreeMap<String, Diff>,
        path: &str,
        pat: &str,
        n: usize,
        x: String,
        y: String,
    ) {
        let d = out.entry(pat.to_string()).or_insert_with(|| Diff {
            pattern: pat.to_string(),
            count: 0,
            example: (path.to_string(), x, y),
        });
        d.count += n;
    }
    match (a, b) {
        (J::Object(x), J::Object(y)) => {
            let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                let (l1, l2) = (path.len(), pat.len());
                path.push('.');
                path.push_str(k);
                pat.push('.');
                pat.push_str(if k.parse::<i64>().is_ok() { "*" } else { k });
                match (x.get(k), y.get(k)) {
                    (Some(p), Some(q)) => walk_diff(p, q, path, pat, leaves, out),
                    (p, q) => {
                        *leaves += 1;
                        note(
                            out,
                            path,
                            pat,
                            1,
                            p.map_or_else(|| "—".into(), short),
                            q.map_or_else(|| "—".into(), short),
                        );
                    }
                }
                path.truncate(l1);
                pat.truncate(l2);
            }
        }
        (J::Array(x), J::Array(y)) => {
            if x.len() != y.len() {
                *leaves += 1;
                note(
                    out,
                    path,
                    &format!("{pat}#len"),
                    1,
                    x.len().to_string(),
                    y.len().to_string(),
                );
            }
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                let (l1, l2) = (path.len(), pat.len());
                path.push_str(&format!("[{i}]"));
                pat.push_str("[*]");
                walk_diff(p, q, path, pat, leaves, out);
                path.truncate(l1);
                pat.truncate(l2);
            }
        }
        (J::Number(x), J::Number(y)) => {
            *leaves += 1;
            let same = x == y
                || x.is_f64()
                    && y.is_f64()
                    && x.as_f64().zip(y.as_f64()).is_some_and(|(p, q)| {
                        // f32 в сейве: сравнение с точностью f32; производные величины мира (доли силы) считаются из
                        // округлённых чисел — допуск 1e-6 относительно.
                        (p as f32) == (q as f32) || (p - q).abs() <= 1e-6 * p.abs().max(q.abs())
                    });
            if !same {
                note(out, path, pat, 1, x.to_string(), y.to_string());
            }
        }
        _ => {
            *leaves += 1;
            if a != b {
                note(out, path, pat, 1, short(a), short(b));
            }
        }
    }
}

/// Боезапас орудий — по правилу установки: есть у вида — пара (0, 0), если в мире её нет; нет у вида —
/// убрать. Обход всех предметов модели.
pub fn fix_ammo(save: &mut RawSave, shots: &ShotTypes) {
    let custom: Vec<(String, u8)> = save
        .state
        .galaxy
        .custom_weapons
        .0
        .iter()
        .map(|w| (w.name.clone(), w.shot_kind))
        .collect();
    let rule = |kind: u8, name: &str| {
        if kind == 68 {
            custom
                .iter()
                .find(|w| w.0 == name)
                .is_some_and(|w| matches!(w.1, 5..=7))
        } else {
            shots.has_ammo(kind)
        }
    };
    walk_items(&mut save.state, &mut |it: &mut ItemBody| {
        let kind = it.common.kind;
        let name = it.weapon_name.clone();
        if let ItemTail::Weapon(wt) = &mut it.tail {
            if rule(kind, &name) {
                wt.ammo.get_or_insert((0, 0));
            } else {
                wt.ammo = None;
            }
        }
    });
}

/// Все предметы состояния (в кораблях, магазинах, космосе, складах, кладах).
fn walk_items(s: &mut RawState, f: &mut dyn FnMut(&mut ItemBody)) {
    fn ship(sh: &mut ShipBody, f: &mut dyn FnMut(&mut ItemBody)) {
        let c = &mut sh.common;
        for it in c
            .equipment
            .0
            .iter_mut()
            .chain(c.artifacts.0.iter_mut())
            .chain(c.drop.0.iter_mut())
        {
            item(&mut it.body, f);
        }
        match &mut sh.tail {
            ShipTail::Station(st) => {
                for it in st.shop.0.iter_mut() {
                    item(&mut it.body, f);
                }
                item(&mut st.probe.0, f);
            }
            ShipTail::Player(_, _, p) => {
                for x in p.storage.0.iter_mut() {
                    item(&mut x.item.body, f);
                }
                for x in p.satellites.0.iter_mut() {
                    item(&mut x.0, f);
                }
                ship(&mut p.service_station.0, f);
            }
            _ => {}
        }
    }
    fn item(it: &mut ItemBody, f: &mut dyn FnMut(&mut ItemBody)) {
        if let ItemTail::Drone(d) = &mut it.tail {
            ship(&mut d.0, f);
        }
        f(it);
    }
    let g = &mut s.galaxy;
    for (_, it) in g.vault.0.iter_mut() {
        item(&mut it.body, f);
    }
    for st in g.stars.0.iter_mut() {
        for p in st.planets.0.iter_mut() {
            for it in p.shop.0.iter_mut() {
                item(&mut it.body, f);
            }
            for sh in p.garrison.0.iter_mut() {
                ship(&mut sh.body, f);
            }
            for fd in p.finds.0.iter_mut() {
                item(&mut fd.item.body, f);
            }
        }
        for sh in st.ships.0.iter_mut() {
            ship(&mut sh.body, f);
        }
        for it in st.items.0.iter_mut() {
            item(&mut it.body, f);
        }
        for fl in st.flying.0.iter_mut() {
            item(&mut fl.item.body, f);
        }
    }
}
