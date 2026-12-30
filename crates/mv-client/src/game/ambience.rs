//! Фон космоса: у каждого объекта сцены — петля `Data.SE.Sound.Loop.<вид>` (выбор
//! по весам при появлении на сцене) с громкостью по расстоянию от центра экрана и случайные звуки
//! `Data.SE.Sound.Rnd.<вид>` раз в `NextTime` мс, пока объект в видимой части карты. Одна копия на группу: из петель
//! группы звучит ближайший объект. Здесь только решение «что и как громко»; играет [`crate::audio::Audio`].

use mv_core::Rng;
use mv_data::cfg::BlockPar;
use std::collections::{BTreeMap, BTreeSet};

/// Вид объекта сцены для звука — путь блока под `Loop.` / `Rnd.`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Ship,
    /// Станция по виду картинки (`RC`, `PB`, `WB`, `SB`, `CB`, `RG`…).
    Station(String),
    /// Планета: обитаемая (`Civil`) или нет (`NotCivil`).
    Planet(bool),
    Hole,
    Gate,
    /// Комета, астероид, метеорит.
    Comet,
}

impl Kind {
    fn path(&self) -> String {
        match self {
            Kind::Ship => "Ship".into(),
            Kind::Station(k) => format!("Ruins.{k}"),
            Kind::Planet(true) => "Planet.Civil".into(),
            Kind::Planet(false) => "Planet.NotCivil".into(),
            Kind::Hole => "Hole".into(),
            Kind::Gate => "Gate".into(),
            Kind::Comet => "Comet".into(),
        }
    }
}

/// Объект кадра: ключ (вид объекта числом, номер), вид для звука, точка на экране.
#[derive(Clone, Debug)]
pub struct Obj {
    pub key: (u8, u32),
    pub kind: Kind,
    pub at: (f32, f32),
}

/// Что сделать со звуком.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// Петля группы: ключ звука `Sound.*` и громкость 0…1; `None` — выключить.
    Loop {
        group: u32,
        key: Option<String>,
        vol: f32,
    },
    /// Случайный звук группы: одна копия на группу.
    Rnd { group: u32, key: String },
}

#[derive(Clone, Debug, Default)]
struct RndDef {
    keys: Vec<(u32, String)>,
    group: u32,
    next: (u32, u32),
}

/// Вес из имени параметра: `10`, `10:0`, `10:1`… (одинаковые имена в дереве).
fn weight(name: &str) -> Option<u32> {
    name.split(':').next()?.trim().parse().ok()
}

pub struct Ambience {
    /// Путь вида → петли (вес, группа, ключ).
    loops: BTreeMap<String, Vec<(u32, u32, String)>>,
    rnd: BTreeMap<String, RndDef>,
    rng: Rng,
    /// Петля объекта, выбранная при появлении на сцене (`None` — петли нет).
    chosen: BTreeMap<(u8, u32), Option<(u32, String)>>,
    /// Когда объекту звучать случайно, мс.
    due: BTreeMap<(u8, u32), u64>,
    /// Посланное звуку: группа → (ключ, громкость в сотых).
    sent: BTreeMap<u32, (String, u32)>,
}

impl Ambience {
    /// Таблицы из `Data.SE.Sound` дерева `Main.dat`.
    pub fn new(main: &BlockPar, seed: u32) -> Self {
        let mut loops = BTreeMap::new();
        let mut rnd = BTreeMap::new();
        if let Some(b) = main.block("Data.SE.Sound.Loop") {
            collect_loops(b, String::new(), &mut loops);
        }
        if let Some(b) = main.block("Data.SE.Sound.Rnd") {
            collect_rnd(b, String::new(), &mut rnd);
        }
        Self {
            loops,
            rnd,
            rng: Rng::new(seed),
            chosen: BTreeMap::new(),
            due: BTreeMap::new(),
            sent: BTreeMap::new(),
        }
    }

    fn pick<T: Clone>(&mut self, list: &[(u32, T)]) -> Option<T> {
        let sum: u32 = list.iter().map(|x| x.0).sum();
        if sum == 0 {
            return None;
        }
        let mut r = self.rng.below(sum);
        for (w, v) in list {
            if r < *w {
                return Some(v.clone());
            }
            r -= w;
        }
        None
    }

    fn rand_in(&mut self, (a, b): (u32, u32)) -> u64 {
        u64::from(a) + u64::from(self.rng.below(b.saturating_sub(a) + 1))
    }

    /// Кадр экрана системы: все объекты сцены, центр экрана, половина высоты, размер видимой части, часы, мс.
    pub fn frame(
        &mut self,
        objs: &[Obj],
        center: (f32, f32),
        half_h: f32,
        view: (f32, f32),
        now: u64,
    ) -> Vec<Out> {
        let mut out = Vec::new();
        let here: BTreeSet<(u8, u32)> = objs.iter().map(|o| o.key).collect();
        self.chosen.retain(|k, _| here.contains(k));
        self.due.retain(|k, _| here.contains(k));
        // Петли: в каждой группе — объект с наибольшей громкостью (ближайший к центру).
        let mut best: BTreeMap<u32, (f32, String)> = BTreeMap::new();
        for o in objs {
            if !self.chosen.contains_key(&o.key) {
                let list: Vec<(u32, (u32, String))> = self
                    .loops
                    .get(&o.kind.path())
                    .map(|l| l.iter().map(|(w, g, k)| (*w, (*g, k.clone()))).collect())
                    .unwrap_or_default();
                let c = self.pick(&list);
                self.chosen.insert(o.key, c);
            }
            let Some(Some((group, key))) = self.chosen.get(&o.key).cloned() else {
                continue;
            };
            let d = (o.at.0 - center.0).hypot(o.at.1 - center.1) / half_h.max(1.0);
            if d > 1.0 {
                continue;
            }
            let vol = 0.5 + 0.5 * (1.0 - d);
            if best.get(&group).is_none_or(|b| vol > b.0) {
                best.insert(group, (vol, key));
            }
        }
        let groups: BTreeSet<u32> = self.sent.keys().chain(best.keys()).copied().collect();
        for g in groups {
            match best.get(&g) {
                Some((vol, key)) => {
                    let now_sent = (key.clone(), (vol * 100.0).round() as u32);
                    if self.sent.get(&g) != Some(&now_sent) {
                        self.sent.insert(g, now_sent);
                        out.push(Out::Loop {
                            group: g,
                            key: Some(key.clone()),
                            // Уровень по расстоянию задан в шкале −30…0 дБ.
                            vol: crate::audio::db_gain(*vol),
                        });
                    }
                }
                None => {
                    self.sent.remove(&g);
                    out.push(Out::Loop {
                        group: g,
                        key: None,
                        vol: 0.0,
                    });
                }
            }
        }
        // Случайные звуки: часы у каждого объекта; звучит, только если объект в видимой части карты.
        for o in objs {
            let Some(def) = self.rnd.get(&o.kind.path()).cloned() else {
                continue;
            };
            let due = match self.due.get(&o.key) {
                Some(&t) => t,
                None => {
                    let t = now + self.rand_in(def.next);
                    self.due.insert(o.key, t);
                    t
                }
            };
            if now < due {
                continue;
            }
            let next = now + self.rand_in(def.next);
            self.due.insert(o.key, next);
            let seen = (0.0..=view.0).contains(&o.at.0) && (0.0..=view.1).contains(&o.at.1);
            if seen && let Some(key) = self.pick(&def.keys) {
                out.push(Out::Rnd {
                    group: def.group,
                    key,
                });
            }
        }
        out
    }

    /// Экрана системы нет — все петли выключить.
    pub fn off(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.sent)
            .into_keys()
            .map(|g| Out::Loop {
                group: g,
                key: None,
                vol: 0.0,
            })
            .collect()
    }
}

/// Блоки `Loop.<путь>`: параметры «вес = группа,ключ»; вложенные блоки — глубже по пути (`Planet.Civil`, `Ruins.RC`).
fn collect_loops(b: &BlockPar, path: String, out: &mut BTreeMap<String, Vec<(u32, u32, String)>>) {
    for (name, bb) in b.blocks() {
        let sub = if path.is_empty() {
            name.to_string()
        } else {
            format!("{path}.{name}")
        };
        collect_loops(bb, sub, out);
    }
    for (name, v) in b.params() {
        if let Some(w) = weight(name)
            && let Some((g, k)) = v.split_once(',')
            && let Ok(g) = g.trim().parse()
        {
            out.entry(path.clone())
                .or_default()
                .push((w, g, k.trim().to_string()));
        }
    }
}

/// Блоки `Rnd.<путь>`: вложенный блок с числовым именем — набор: звуки «вес = ключ», `Group`, `NextTime = a-b`.
fn collect_rnd(b: &BlockPar, path: String, out: &mut BTreeMap<String, RndDef>) {
    for (name, bb) in b.blocks() {
        if weight(name).is_some() && bb.items.iter().any(|x| x.name == "Group") {
            if out.contains_key(&path) {
                continue;
            }
            let mut d = RndDef::default();
            for (key, v) in bb.params() {
                match key {
                    "Group" => d.group = v.trim().parse().unwrap_or(0),
                    "NextTime" => {
                        let (a, b) = v.split_once('-').unwrap_or((v, v));
                        let a = a.trim().parse().unwrap_or(5000);
                        d.next = (a, b.trim().parse().unwrap_or(a));
                    }
                    n => {
                        if let Some(w) = weight(n) {
                            d.keys.push((w, v.trim().to_string()));
                        }
                    }
                }
            }
            out.insert(path.clone(), d);
        } else {
            let sub = if path.is_empty() {
                name.to_string()
            } else {
                format!("{path}.{name}")
            };
            collect_rnd(bb, sub, out);
        }
    }
}
