use super::{Host, REF_ITEM, REF_SHIP, REF_STAR};
use crate::model::*;
use mv_script::{Value, Var};

/// Наибольшее пиратское звание.
pub(crate) const PIRATE_TOP: u8 = 7;
/// Общий зажим денег корабля.
const MONEY_MAX: i64 = 100_000_000;
/// Метка транклюкатора.
const LABEL_TRANCLUCATOR: u8 = 5;
/// Предел элементов `newarray` (защита от огромных размеров).
const ARRAY_MAX: i64 = 100_000;

type Res = Result<Value, String>;

/// «Обычный» корабль: не доминатор, не станция, не транклюкатор — для
/// званий, счётчиков побед и `ShipStatistic`.
pub(super) fn ordinary(s: &Ship) -> bool {
    !s.is_station()
        && s.look.label != crate::ai::view::LABEL_DOMINATOR
        && s.look.label != LABEL_TRANCLUCATOR
}

/// `newarray([d1[, d2…]])`: без размеров — пустой массив; размеры — целые ≥ 1, иначе пустой массив.
fn new_array(a: &[Value]) -> Value {
    let mut dims = Vec::new();
    for v in a {
        match v {
            Value::Int(_) | Value::Dword(_) if v.as_i64() >= 1 => dims.push(v.as_i64()),
            _ => return Value::array(Vec::new()),
        }
    }
    if dims.iter().product::<i64>() > ARRAY_MAX {
        return Value::array(Vec::new());
    }
    fn build(d: &[i64]) -> Value {
        match d.split_first() {
            None => Value::Empty,
            Some((&n, rest)) => Value::Array(
                (0..n)
                    .map(|_| Var {
                        name: String::new(),
                        value: build(rest),
                    })
                    .collect(),
            ),
        }
    }
    if dims.is_empty() {
        Value::array(Vec::new())
    } else {
        build(&dims)
    }
}

/// `DeleteTags(текст)`: без полных тегов `<…>`; незакрытый `<` остаётся.
pub(crate) fn delete_tags(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        match rest[i..].find('>') {
            Some(j) => rest = &rest[i + j + 1..],
            None => {
                out.push_str(&rest[i..]);
                return out;
            }
        }
    }
    out.push_str(rest);
    out
}

impl Host<'_> {
    pub(super) fn api17(&mut self, name: &str, a: &[Value]) -> Option<Res> {
        Some(match name {
            "ShipMoney" => self.ship_money(a),
            "ShipOwner" => self.ship_owner(a),
            "GetShipRuins" => self.ship_ruins(a),
            "GetShipPirateRank"
            | "RaisePirateRank"
            | "ShipPirateRankPoints"
            | "ShipNextPirateRankPoints" => self.pirate_rank(name, a),
            "ShipRaiseRank" => self.raise_rank(a),
            "ShipStatusEffect" => self.status_effect(a),
            "StarShips" => self.star_ships(a),
            "StarNearbyStars" => self.star_nearby(a),
            "HaveProgramm" => self.have_program(a),
            "GalaxyMoney" => self.galaxy_money_fn(a),
            "RobotSupport" => Ok(Value::Int(1)),
            "BonusName" => self.bonus_name(a),
            "ItemCost" => self.item_cost(a),
            "newarray" => Ok(new_array(a)),
            "DeleteTags" => match a.first() {
                Some(Value::Str(t)) => Ok(Value::Str(delete_tags(t))),
                Some(_) => Ok(Value::Str(String::new())),
                None => Err("Error.Script DeleteTags: мало аргументов".into()),
            },
            "AddDialogOverride" => self.add_override(a),
            "AddDialogInject" => self.add_inject(a),
            "StartMusic" if a.len() == 1 => self.ui_ask(name, a).map(|_| Value::Empty),
            "StartMusic" => Err("Error.Script StartMusic: ровно 1 аргумент".into()),
            "MusicControls" => match a.first() {
                None => Err("Error.Script MusicControls 1".into()),
                Some(Value::Str(cmd)) => match cmd.as_str() {
                    "SetPlayListOverride" if a.len() < 2 => {
                        Err("Error.Script MusicControls 2".into())
                    }
                    "GetCurFile" | "GetPlayListOverride" => self.ui_ask(name, a),
                    "SetPlayListOverride" | "StopCurFile" => {
                        self.ui_ask(name, a).map(|_| Value::Empty)
                    }
                    _ => Ok(Value::Int(0)),
                },
                _ => Ok(Value::Int(0)),
            },
            "Sound" if a.len() == 1 => {
                if let Value::Str(key) = &a[0]
                    && !key.is_empty()
                {
                    self.ui_event(crate::modal::ScriptUi::Sound { key: key.clone() });
                }
                Ok(Value::Empty)
            }
            "Sound" => Err("Error.Script Sound: ровно 1 аргумент".into()),
            _ => return None,
        })
    }

    /// Аргумент `i` — существующий корабль; нет аргумента — «мало аргументов», ссылка 0 или чужое — «обращение к
    /// пустому».
    fn ship_arg17(&self, a: &[Value], i: usize, name: &str) -> Result<ShipId, String> {
        let v = a
            .get(i)
            .ok_or_else(|| format!("Error.Script {name}: мало аргументов"))?;
        Self::obj(v, REF_SHIP)
            .filter(|id| self.w.ships.contains_key(id))
            .ok_or_else(|| format!("{name}: обращение к пустому"))
    }

    /// Цель `шаблон:диалог` или простое имя диалога текущего скрипта: скрипт и номер диалога
    /// (пустое имя или диалога нет — без него); шаблона нет или он не запущен — `None`.
    pub(super) fn dialog_target(&self, name: &str) -> Option<(usize, Option<usize>)> {
        let (script, dname) = match name.split_once(':') {
            Some((t, d)) => {
                let i = self.w.ai.scripts.scripts.iter().position(|r| {
                    r.file
                        .strip_prefix("Script.")
                        .unwrap_or(&r.file)
                        .eq_ignore_ascii_case(t)
                })?;
                (i, d)
            }
            None => (self.script, name),
        };
        let rec = self.w.ai.scripts.scripts.get(script)?;
        if dname.is_empty() {
            return Some((script, None));
        }
        let code = self.w.script_code.get(&rec.file)?;
        let d = code
            .file
            .dialogs
            .iter()
            .position(|x| x.name.eq_ignore_ascii_case(dname));
        Some((script, d))
    }

    /// `AddDialogOverride(имя, приоритет[, данные])`: перехват в список третьего блока.
    fn add_override(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err("Error.Script AddDialogOverride: мало аргументов".into());
        }
        let name = match &a[0] {
            Value::Str(s) => s.clone(),
            _ => String::new(),
        };
        // Перехват диалогом, которого нет, реплики не даст — меню остаётся обычным.
        if let Some((script, dialog)) = self.dialog_target(&name)
            && (dialog.is_some() || name.is_empty() || name.ends_with(':'))
        {
            self.w.dialog_overrides.push(crate::talk::third::Override {
                script,
                dialog,
                prio: a[1].as_i64() as i32,
                data: a.get(2).map_or(0, |v| v.as_i64() as u32),
            });
        }
        Ok(Value::Empty)
    }

    /// `AddDialogInject(имя, текст, ответ, приоритет[, заменить[, данные[, код]]])`: вставка в
    /// список третьего блока; код — с текущим скриптом.
    fn add_inject(&mut self, a: &[Value]) -> Res {
        if a.len() < 4 {
            return Err("Error.Script AddDialogInject: мало аргументов".into());
        }
        let s = |v: Option<&Value>| match v {
            Some(Value::Str(t)) => t.clone(),
            _ => String::new(),
        };
        if let Some((script, dialog)) = self.dialog_target(&s(a.first())) {
            let code = s(a.get(6));
            self.w.dialog_injects.push(crate::talk::third::Inject {
                script,
                dialog,
                text: s(a.get(1)),
                answer: s(a.get(2)),
                prio: a[3].as_i64() as i32,
                replace: a.get(4).is_some_and(Value::truthy),
                data: a.get(5).map_or(0, |v| v.as_i64() as u32),
                code: (!code.is_empty()).then_some((self.script, code)),
            });
        }
        Ok(Value::Empty)
    }

    /// `ShipMoney(к[, деньги])`: итог — деньги (до записи); запись — `max(0, деньги)`, зажим 0…100 000 000. Деньги
    /// игрока при общей казне — вся казна партии, предел одного корабля к ней не относится. У большой казны скрипт видит не больше 2³¹ − 1 и считает в 32 битах, поэтому ей пишется разница.
    fn ship_money(&mut self, a: &[Value]) -> Res {
        let sid = self.ship_arg17(a, 0, "ShipMoney")?;
        let shared = self.w.treasury.is_some()
            && !self.w.private_treasury
            && self.w.players.values().any(|p| p.ship == sid);
        let s = self.w.ships.get_mut(&sid).expect("проверено");
        let old = s.ai.money;
        let seen = old.min(i32::MAX as u32) as i32;
        if let Some(v) = a.get(1).map(Value::as_i64) {
            s.ai.money = if !shared {
                v.clamp(0, MONEY_MAX) as u32
            } else if seen > i32::MAX / 2 {
                let change = (v as i32).wrapping_sub(seen);
                old.saturating_add_signed(change)
            } else {
                v.clamp(0, u32::MAX.into()) as u32
            };
        }
        Ok(Value::Int(seen))
    }

    /// `ShipOwner(к[, владелец])`: итог — владелец 0…7, ссылка 0 — −1; запись — новый владелец.
    fn ship_owner(&mut self, a: &[Value]) -> Res {
        if a.is_empty() {
            return Err("Error.Script ShipOwner: мало аргументов".into());
        }
        let Some(s) = Self::obj(&a[0], REF_SHIP).and_then(|id| self.w.ships.get_mut(&id)) else {
            return Ok(Value::Int(-1));
        };
        let old = s.owner;
        if let Some(v) = a.get(1) {
            use crate::ai::view::{LABEL_PIRATE, OWNER_PIRATES};
            let owner = v.as_i64() as i32;
            let from = usize::from(old == OWNER_PIRATES);
            let to = usize::from(owner == OWNER_PIRATES);
            if from != to && s.look.label == LABEL_PIRATE && !s.human && s.player.is_none() {
                let counts = &mut self.w.ai.pirate_counts;
                counts[from] = counts[from].saturating_sub(1);
                counts[to] = counts[to].saturating_add(1);
            }
            s.owner = owner;
        }
        Ok(Value::Int(old))
    }

    /// `GetShipRuins(к)`: станция, к которой корабль пристыкован, иначе 0; ссылка 0 — 0 без ошибки.
    fn ship_ruins(&mut self, a: &[Value]) -> Res {
        if a.first().is_some_and(|v| v.as_i64() == 0) {
            return Ok(Value::Dword(0));
        }
        let id = a
            .first()
            .and_then(|v| Self::obj(v, REF_SHIP))
            .ok_or("GetShipRuins: обращение к пустому")?;
        if let Some(b) = self.w.bridges.get(&id).filter(|b| b.mode > 0) {
            return Ok(Value::Dword(REF_SHIP | b.station.id));
        }
        // При импорте и во время PlayerBridge поле docked игрока хранит прежнюю стыковку.
        let sid = if let Some((&owner, b)) = self.w.bridges.iter().find(|(_, b)| b.station.id == id)
        {
            if b.mode <= 0 {
                return Ok(Value::Dword(0));
            }
            owner
        } else {
            self.ship_arg17(a, 0, "GetShipRuins")?
        };
        let st = self
            .w
            .ships
            .get(&sid)
            .and_then(|s| s.docked)
            .filter(|d| self.w.ships.get(d).is_some_and(Ship::is_station));
        Ok(Value::Dword(st.map_or(0, |id| REF_SHIP | id)))
    }

    /// Пиратское звание: `GetShipPirateRank` (у необычного корабля — 0), `RaisePirateRank` (число — звание как
    /// есть; без — +1 до 7), `ShipPirateRankPoints` и `ShipNextPirateRankPoints` (только обычный корабль).
    fn pirate_rank(&mut self, name: &str, a: &[Value]) -> Res {
        let sid = self.ship_arg17(a, 0, name)?;
        let s = self.w.ships.get_mut(&sid).expect("проверено");
        let ok = ordinary(s);
        let ai = &mut s.ai;
        match name {
            // Звание и очки — без знака.
            "GetShipPirateRank" => Ok(Value::Dword(if ok { u32::from(ai.pirate_rank) } else { 0 })),
            "RaisePirateRank" => {
                match a.get(1) {
                    Some(v) => ai.pirate_rank = v.as_i64().clamp(0, 255) as u8,
                    None if ai.pirate_rank < PIRATE_TOP => ai.pirate_rank += 1,
                    None => {}
                }
                // Пиратский ранг 7 — «барон».
                if ai.pirate_rank == PIRATE_TOP {
                    self.w.ach_once(sid, "BARON");
                }
                Ok(Value::Empty)
            }
            _ if !ok => Err(format!("{name}: корабль не обычный")),
            "ShipPirateRankPoints" => {
                let old = ai.pirate_points;
                if let Some(v) = a.get(1) {
                    ai.pirate_points = v.as_i64().clamp(0, i64::from(u32::MAX)) as u32;
                }
                Ok(Value::Dword(old))
            }
            _ => Ok(Value::Int(
                self.w
                    .rules
                    .balance
                    .rank
                    .pirate_thresholds
                    .get(usize::from(ai.pirate_rank))
                    .map_or(0, |&p| p as i32),
            )),
        }
    }

    fn raise_rank(&mut self, a: &[Value]) -> Res {
        let sid = self.ship_arg17(a, 0, "ShipRaiseRank")?;
        let s = self.w.ships.get_mut(&sid).expect("проверено");
        match a.get(1) {
            Some(v) => {
                s.ai.rank = v.as_i64().clamp(0, 7) as u8;
                s.ai.rank_points = 0;
            }
            None if self.w.rules.balance.rank.can_promote(s) => {
                s.ai.rank += 1;
                s.ai.rank_points = 0;
            }
            None => {}
        }
        Ok(Value::Empty)
    }

    /// `ShipStatusEffect(к, вид[, сила[, источник]])`: итог — сила записи вида до изменения (нет —
    /// 0); сила `> 0` — прибавка по общему правилу с источником — кораблём четвёртого аргумента (нет
    /// — 0), `< 0` — уменьшение, `0` — только чтение. Ссылка не на корабль — 0, ничего не меняется.
    fn status_effect(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err("Error.Script ShipStatusEffect".into());
        }
        let Some(sid) = Self::obj(&a[0], REF_SHIP).filter(|id| self.w.ships.contains_key(id))
        else {
            return Ok(Value::Float(0.0));
        };
        let kind = a[1].as_i64().clamp(0, 255) as u8;
        let avg = self.w.rules.hull_average_size;
        let s = self.w.ships.get_mut(&sid).expect("проверено");
        let old = crate::effects::effect(s, kind);
        let x = a.get(2).map_or(0.0, Value::as_f64);
        if x > 0.0 {
            let source = a.get(3).and_then(|v| Self::obj(v, REF_SHIP)).unwrap_or(0);
            crate::effects::add_effect_with(&self.w.rules.balance.decay, s, kind, x, source, avg);
        } else if x < 0.0 {
            crate::effects::reduce_effect(s, kind, -x);
        }
        Ok(Value::Float(f64::from(old)))
    }

    /// `StarShips(з[, i])`: число кораблей списка звезды (по порядку списка) или `i`-й с 0 (вне — 0); ссылка 0
    /// — итог не ставится.
    fn star_ships(&mut self, a: &[Value]) -> Res {
        let Some(v) = a.first() else {
            return Err("Error.Script StarShips: мало аргументов".into());
        };
        let Some(star) = Self::obj(v, REF_STAR).filter(|s| self.w.stars.contains_key(s)) else {
            return Ok(Value::Empty);
        };
        let mut list: Vec<(u32, ShipId)> = self
            .w
            .ships
            .values()
            .filter(|s| s.star == star)
            .map(|s| (s.list_pos, s.id))
            .collect();
        list.sort_unstable();
        Ok(match a.get(1) {
            None => Value::Int(list.len() as i32),
            Some(i) => usize::try_from(i.as_i64())
                .ok()
                .and_then(|i| list.get(i))
                .map_or(Value::Dword(0), |&(_, id)| Value::Dword(REF_SHIP | id)),
        })
    }

    /// `StarNearbyStars(з, i)`: `i`-я (с 0) звезда списка звёзд по расстоянию от `з` (сама звезда — первой);
    /// вне списка или ссылка 0 — 0.
    fn star_nearby(&mut self, a: &[Value]) -> Res {
        if a.len() < 2 {
            return Err("Error.Script StarNearbyStars: мало аргументов".into());
        }
        let Some(star) = Self::obj(&a[0], REF_STAR).filter(|s| self.w.stars.contains_key(s)) else {
            return Ok(Value::Dword(0));
        };
        let list = crate::ai::view::View::new(self.w).stars_by_dist(star);
        Ok(usize::try_from(a[1].as_i64())
            .ok()
            .and_then(|i| list.get(i))
            .map_or(Value::Dword(0), |&s| Value::Dword(REF_STAR | s)))
    }

    /// `HaveProgramm(n)`: ровно 1 аргумент; 1, если программ вида `n` у игрока скрипта > 0; `n` вне 0…11 — 0.
    fn have_program(&mut self, a: &[Value]) -> Res {
        if a.len() != 1 {
            return Err("Error.Script HaveProgramm: ровно 1 аргумент".into());
        }
        let n = usize::try_from(a[0].as_i64()).ok().filter(|n| *n < 12);
        let have = n
            .zip(super::script_player(self.w).and_then(|p| self.w.ships.get(&p)))
            .is_some_and(|(n, s)| s.ai.programs[n] > 0);
        Ok(Value::Int(i32::from(have)))
    }

    /// `GalaxyMoney(вид[, масштаб])`: деньги размера 0…4 (мелкие … огромные), масштаб по умолчанию 2.
    fn galaxy_money_fn(&mut self, a: &[Value]) -> Res {
        use crate::money::Size;
        let Some(k) = a.first() else {
            return Err("Error.Script GalaxyMoney: мало аргументов".into());
        };
        let size = match k.as_i64() {
            0 => Size::Mini,
            1 => Size::Small,
            2 => Size::Average,
            3 => Size::Big,
            4 => Size::Huge,
            x => return Err(format!("GalaxyMoney: вид {x} вне 0…4")),
        };
        let scale = a.get(1).map_or(2, |v| v.as_i64().clamp(0, 255) as u8);
        let m = self.w.galaxy_money(size, scale);
        Ok(Value::Int(m.clamp(0, i64::from(i32::MAX)) as i32))
    }

    /// `BonusName(n)`: имя шаблона микромодуля номер `n` (с 0); вне списка — исключение.
    fn bonus_name(&mut self, a: &[Value]) -> Res {
        let Some(n) = a.first() else {
            return Err("Error.Script BonusName: мало аргументов".into());
        };
        usize::try_from(n.as_i64())
            .ok()
            .and_then(|i| self.w.rules.shop.modules.get(i))
            .map(|m| Value::Str(m.name.clone()))
            .ok_or_else(|| "BonusName - number out of range".into())
    }

    /// `ItemCost(предмет[, цена])`: итог — цена (до записи) числом без знака, запись — новая, те же 32 бита
    /// со знаком: «цена − 27» мода остаётся минусом, а не миллиардами. Не предмет — 0.
    fn item_cost(&mut self, a: &[Value]) -> Res {
        let Some(v) = a.first() else {
            return Err("Error.Script ItemCost: мало аргументов".into());
        };
        let new = a.get(1).map(|v| v.as_i64() as i32);
        let id = match v {
            Value::Dword(raw) if raw & super::REF_MASK == super::tutorial::REF_SITEM => self
                .script_item_id(Some(v))
                .map(|(_, id)| id)
                .filter(|&id| id != 0),
            _ => Self::obj(v, REF_ITEM),
        };
        let Some(it) = id.and_then(|id| self.item_mut(id)) else {
            return Ok(Value::Dword(0));
        };
        let old = it.price;
        if let Some(p) = new {
            it.price = p;
        }
        Ok(Value::Dword(old as u32))
    }
}
