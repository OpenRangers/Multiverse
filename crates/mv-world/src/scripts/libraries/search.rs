use super::super::{REF_ITEM, api2_p1::stat_of, script_player};
use super::{Host, REF_PLANET, REF_SHIP, REF_STAR, Value, World};
use crate::model::GearItem;
use Value::{Dword, Empty, Int, Str};
use std::collections::BTreeMap;

pub(super) fn arity(f: &str) -> Option<usize> {
    Some(match f {
        "IsAutoSearchDLLInit" => 0,
        "InitAutoSearchDLL"
        | "FillAutoSearchDamageSetArray"
        | "GetAutoSearchResult"
        | "AutoSearchLaunch" => 2,
        "FillAutoSearchBonusArray" => 28,
        "FillAutoSearchRequestList" => 24,
        _ => return None,
    })
}

/// Данные живут до выгрузки установки. На каждого вызывающего свой запрос и ответ.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Search {
    count: Option<usize>,
    bonus: BTreeMap<usize, Vec<Value>>,
    damage: [u8; 18],
    query: Vec<Value>,
    results: Vec<(u32, u32)>,
}
fn num(v: &Value) -> i32 {
    v.as_i64() as i32
}
fn string(v: &Value) -> &str {
    if let Str(s) = v { s } else { "" }
}
fn bad() -> String {
    "BonusArray was not initialised!".into()
}

impl Host<'_> {
    pub(super) fn search_call(&mut self, f: &str, a: &[Value]) -> Result<Value, String> {
        let id = script_player(self.w).unwrap_or_default();
        // Настройки DLL не лежат в сейве. Исполняем инициализатор установки
        // для каждого игрока перед его первой заявкой. Пустая запись до
        // вызова защищает от повторного входа из самого инициализатора.
        if f == "FillAutoSearchRequestList"
            && !self.w.ai.auto_search.contains_key(&id)
            && let Some(init) = self
                .w
                .cfg_main
                .block("BV.OnLoad.AutoSearchLibInit")
                .map(|b| b.code())
        {
            self.w.ai.auto_search.insert(id, Search::default());
            self.w.run_script_text(&init);
        }
        if f == "IsAutoSearchDLLInit" {
            return Ok(Int(self
                .w
                .ai
                .auto_search
                .get(&id)
                .is_some_and(|v| v.count.is_some())
                .into()));
        }
        if f == "AutoSearchLaunch" {
            let star = Self::obj(&a[1], REF_STAR).ok_or("AutoSearchLaunch: нет звезды")?;
            let mut state = self.w.ai.auto_search.remove(&id).unwrap_or_default();
            state.results.clear();
            let r = state.launch(self.w, star);
            self.w.ai.auto_search.insert(id, state);
            return r;
        }
        let state = self.w.ai.auto_search.entry(id).or_default();
        let index =
            || usize::try_from(num(&a[0])).map_err(|_| format!("{f}: отрицательный индекс"));
        Ok(match f {
            "InitAutoSearchDLL" => {
                *state = Search {
                    count: Some(index()?),
                    ..Default::default()
                };
                Empty
            }
            "FillAutoSearchBonusArray" => {
                let i = index()?;
                if i >= state.count.ok_or_else(bad)? {
                    return Err(format!("{f}: вне таблицы"));
                }
                state.bonus.insert(i, a.to_vec());
                Empty
            }
            "FillAutoSearchDamageSetArray" => {
                // В моде передают номер вида 50…67, в описании — индекс 0…17.
                let n = index()?;
                let i = if n >= 50 { n - 50 } else { n };
                *state.damage.get_mut(i).ok_or("нет такого вида орудия")? = num(&a[1]) as u8;
                Empty
            }
            "FillAutoSearchRequestList" => {
                if KINDS.contains(&string(&a[0])) || string(&a[0]) == "Weapons" {
                    state.query = a.to_vec();
                } else {
                    state.query.resize(24, Int(0));
                    state.query[23] = a[23].clone();
                }
                Empty
            }
            "GetAutoSearchResult" => {
                let &(item, shop) = state
                    .results
                    .get(index()?)
                    .ok_or("GetAutoSearchResult: индекс вне списка")?;
                Dword(match num(&a[1]) {
                    0 => item,
                    1 => shop,
                    _ => return Err("GetAutoSearchResult: нет такого поля".into()),
                })
            }
            _ => return Err(format!("AutoSearch: {f}")),
        })
    }
}

const KINDS: [&str; 8] = [
    "Hulls",
    "FuelTanks",
    "Engines",
    "Radars",
    "Scanners",
    "Droids",
    "Grippers",
    "ShieldGenerators",
];
impl Search {
    fn launch(&mut self, w: &World, star: u32) -> Result<Value, String> {
        if self.count != Some(self.bonus.len()) {
            return Err(bad());
        }
        if self.query.len() != 24 {
            return Err("AutoSearchLaunch: нет запроса".into());
        }
        let origin = w
            .stars
            .get(&star)
            .ok_or("AutoSearchLaunch: нет исходной звезды")?;
        let mut stars = w.stars.values().collect::<Vec<_>>();
        let dist = |s: &crate::model::Star| (s.x - origin.x).hypot(s.y - origin.y);
        stars.sort_by(|a, b| {
            (a.id != star)
                .cmp(&(b.id != star))
                .then_with(|| dist(a).total_cmp(&dist(b)))
                .then(a.id.cmp(&b.id))
        });
        let mut shops = BTreeMap::<u32, Vec<_>>::new();
        for s in w
            .ships
            .values()
            .filter(|s| (6..=13).contains(&s.ship_type) && !s.hyper && !s.shop.is_empty())
        {
            if s.ai.type_key == "SSB" || (s.ai.type_key.is_empty() && w.station_kind(s.id) == "SSB")
            {
                continue;
            }
            shops.entry(s.star).or_default().push(s);
        }
        for s in stars {
            if self.int(23) != 0 && s.ai.constellation == 20 {
                continue;
            }
            if !s.ai.faction && s.ai.faction_name.is_empty() {
                for p in s
                    .planets
                    .iter()
                    .filter_map(|id| w.planets.get(id))
                    .filter(|p| !matches!(p.owner, 5 | 6))
                {
                    self.visit(w, REF_PLANET | p.id, &p.shop);
                }
            }
            if let Some(v) = shops.get_mut(&s.id) {
                v.sort_by_key(|k| (k.list_pos, k.id));
                for k in v {
                    self.visit(w, REF_SHIP | k.id, &k.shop);
                }
            }
        }
        Ok(Int(self.results.len() as i32))
    }
    fn int(&self, i: usize) -> i32 {
        num(&self.query[i])
    }
    fn visit(&mut self, w: &World, shop: u32, items: &[GearItem]) {
        for it in items {
            if self.matches(w, it) {
                self.results.push((REF_ITEM | it.id, shop));
            }
        }
    }
    fn matches(&self, w: &World, it: &GearItem) -> bool {
        let a = |i: usize| self.int(i - 1);
        let idx = |m: crate::model::ModRef| usize::try_from(m.index.checked_sub(1)?).ok();
        let special = it.special.and_then(idx);
        let bonus = special.and_then(|i| self.bonus.get(&i));
        let b = |i: usize| bonus.map_or(0, |r| num(&r[i - 1]));
        let bs = |i: usize| bonus.map_or("", |r| string(&r[i - 1]));
        let kind = i32::from(it.kind);
        let cat = if b(6) != 0 { b(6) } else { kind };
        let mimics_weapon = kind >= 50 && b(6) >= 50;
        let mimic = b(6) != 0 && if kind >= 50 { b(6) < 50 } else { b(6) != kind };
        let custom = w.ai.custom_weapons.iter().find(|c| c.name == it.name);
        if string(&self.query[0]) == "Weapons" {
            if a(18) == -1 {
                if !(50..=68).contains(&cat) {
                    return false;
                }
                let bits = if kind == 68 {
                    custom.map_or(0, |c| c.flags as u8)
                } else {
                    usize::try_from(kind - 50)
                        .ok()
                        .and_then(|i| self.damage.get(i))
                        .copied()
                        .unwrap_or(0)
                };
                let class = match bits & 7 {
                    2 | 6 => 11,
                    4 => 12,
                    _ => 10,
                };
                if a(class) == 0 {
                    return false;
                }
            } else if cat != a(18) {
                return false;
            }
        } else if !(42..=49).contains(&cat) || KINDS[(cat - 42) as usize] != string(&self.query[0])
        {
            return false;
        }
        if (a(22) != 0
            && (if cat == 42 {
                it.size < a(22)
            } else {
                it.size > a(22)
            }))
            || (a(23) != 0 && i64::from(it.price) > i64::from(a(23)))
            || it.owner > 7
            || a(2 + usize::from(it.owner)) != 1
            || (!it.faction.is_empty() && !it.faction.starts_with("SubFaction"))
        {
            return false;
        }
        let level = a(21);
        match a(20) {
            -1 if level != 0 && (bonus.is_none() || b(28) == 2 || (level > 1 && b(9) < level)) => {
                return false;
            }
            -2 if bonus.is_some() && b(28) != 2 => return false,
            r if r >= 0 => {
                let Some(request) = self.bonus.get(&(r as usize)) else {
                    return false;
                };
                if bonus.is_none() || b(28) == 2 {
                    return false;
                }
                let same = bs(8) == string(&request[7]);
                if level == 0 {
                    if special != Some(r as usize) && (bs(8).is_empty() || !same) {
                        return false;
                    }
                } else if !same || (level > 1 && b(9) < level) {
                    return false;
                }
            }
            _ => {}
        }
        if mimic {
            return true;
        }
        let stat = |k| stat_of(w, it, k).map_or(0, |x| num(&x));
        let enough = |i, n| a(i) == 0 || n >= a(i);
        match cat {
            42 => {
                if bonus.is_none() || !enough(17, i32::from(it.armor as u8) + b(19)) {
                    return false;
                }
                let types = bs(5);
                let mut any = types.contains("Flagman");
                for (i, key) in [
                    "Ranger",
                    "Warrior",
                    "Pirate",
                    "Transport",
                    "Liner",
                    "Diplomat",
                ]
                .iter()
                .enumerate()
                {
                    if types.contains(key) {
                        if a(10 + i) != 0 {
                            return true;
                        }
                        any = true;
                    }
                }
                !any
            }
            43 => enough(10, i32::from(it.cap)),
            44 => enough(10, stat(0) + b(20)) && enough(11, stat(1) + b(21)),
            45..=48 => enough(10, stat(0) + b((cat - 45) as usize + 22)),
            49 => ((1. - it.defense.unwrap_or(1.)) * 100.) as i32 + b(26) >= a(10),
            50..=68 => {
                let key = string(&self.query[18]);
                if a(18) == 68 && it.name != key && (!mimics_weapon || bs(7) != key) {
                    return false;
                }
                let no_delta = if a(18) == 68 {
                    custom.is_some_and(|c| c.flags & (1 << 20) != 0)
                } else {
                    bs(27).contains("NoDelta")
                        || it
                            .mm
                            .into_iter()
                            .chain(it.extra.iter().map(|x| x.0))
                            .filter_map(idx)
                            .any(|i| {
                                self.bonus
                                    .get(&i)
                                    .is_some_and(|r| string(&r[26]).contains("NoDelta"))
                            })
                };
                enough(14, it.dmg_max)
                    && enough(15, i32::from(it.range))
                    && enough(13, if no_delta { it.dmg_max } else { it.dmg_min })
            }
            _ => false,
        }
    }
}
