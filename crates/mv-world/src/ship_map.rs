use crate::{Ship, ShipId, StarId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

type Ships = BTreeMap<ShipId, Ship>;

#[derive(Debug, Default)]
struct Index {
    members: BTreeMap<StarId, Arc<Vec<ShipId>>>,
    players: std::collections::BTreeSet<ShipId>,
    touched: Vec<(ShipId, StarId)>,
}

impl Index {
    fn build(ships: &Ships) -> Self {
        let mut index = Self::default();
        for (&id, s) in ships {
            if s.human || s.player.is_some() {
                index.players.insert(id);
            }
            Arc::make_mut(index.members.entry(s.star).or_default()).push(id);
        }
        index
    }

    fn add(&mut self, star: StarId, id: ShipId) {
        let list = Arc::make_mut(self.members.entry(star).or_default());
        if let Err(i) = list.binary_search(&id) {
            list.insert(i, id);
        }
    }

    fn remove(&mut self, star: StarId, id: ShipId) {
        if let Some(list) = self.members.get_mut(&star)
            && let Ok(i) = list.binary_search(&id)
        {
            Arc::make_mut(list).remove(i);
        }
    }

    fn refresh(&mut self, ships: &Ships) {
        while let Some((id, old)) = self.touched.pop() {
            let ship = ships.get(&id);
            if ship.is_some_and(|s| s.human || s.player.is_some()) {
                self.players.insert(id);
            } else {
                self.players.remove(&id);
            }
            let new = ship.map(|s| s.star);
            if new != Some(old) {
                self.remove(old, id);
                if let Some(star) = new {
                    self.add(star, id);
                }
            }
        }
    }
}

// Только для mv bench days --audit-stars. Различаем явную ссылку на
// соседа и обход дерева целиком, где точное множество чтения неизвестно.
#[derive(Debug, Default)]
pub(crate) struct Access {
    star: StarId,
    pub foreign: AtomicBool,
    pub scan: AtomicBool,
    pub relation: AtomicBool,
    pub write: bool,
    pub bulk: bool,
}
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ShipMap {
    ships: Ships,
    #[serde(skip)]
    index: Mutex<Option<Index>>,
    #[serde(skip)]
    audit: Option<Access>,
}

impl From<Ships> for ShipMap {
    fn from(ships: Ships) -> Self {
        Self {
            ships,
            index: Mutex::default(),
            audit: None,
        }
    }
}
impl Clone for ShipMap {
    fn clone(&self) -> Self {
        self.ships.clone().into()
    }
}
impl Deref for ShipMap {
    type Target = Ships;
    fn deref(&self) -> &Ships {
        if let Some(a) = &self.audit {
            a.scan.store(true, Relaxed);
        }
        &self.ships
    }
}
impl DerefMut for ShipMap {
    fn deref_mut(&mut self) -> &mut Ships {
        if let Some(a) = &mut self.audit {
            a.bulk = true;
        }
        *self.index.get_mut().unwrap() = None;
        &mut self.ships
    }
}
impl<'a> IntoIterator for &'a ShipMap {
    type Item = (&'a ShipId, &'a Ship);
    type IntoIter = std::collections::btree_map::Iter<'a, ShipId, Ship>;
    fn into_iter(self) -> Self::IntoIter {
        self.ships.iter()
    }
}
impl<'a> IntoIterator for &'a mut ShipMap {
    type Item = (&'a ShipId, &'a mut Ship);
    type IntoIter = std::collections::btree_map::IterMut<'a, ShipId, Ship>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl std::ops::Index<&ShipId> for ShipMap {
    type Output = Ship;
    #[inline]
    fn index(&self, id: &ShipId) -> &Ship {
        let s = &self.ships[id];
        self.observe(s.star);
        s
    }
}

impl ShipMap {
    pub(crate) fn start_audit(&mut self, star: StarId) {
        self.audit = Some(Access {
            star,
            ..Default::default()
        });
    }

    pub(crate) fn end_audit(&mut self) -> Access {
        self.audit.take().unwrap()
    }

    #[inline]
    fn observe(&self, star: StarId) {
        if let Some(a) = &self.audit
            && a.star != star
        {
            a.foreign.store(true, Relaxed);
        }
    }

    #[inline]
    pub(crate) fn read_relation(&self) {
        if let Some(a) = &self.audit {
            a.relation.store(true, Relaxed);
        }
    }

    #[inline]
    pub fn get(&self, id: &ShipId) -> Option<&Ship> {
        let s = self.ships.get(id)?;
        self.observe(s.star);
        Some(s)
    }

    #[inline]
    pub fn get_mut(&mut self, id: &ShipId) -> Option<&mut Ship> {
        let s = self.ships.get_mut(id)?;
        if let Some(a) = &mut self.audit {
            a.write |= s.star != a.star;
        }
        if let Some(i) = self.index.get_mut().unwrap()
            && i.touched.last().is_none_or(|p| p.0 != *id)
        {
            i.touched.push((*id, s.star));
        }
        Some(s)
    }

    pub fn insert(&mut self, id: ShipId, s: Ship) -> Option<Ship> {
        let star = s.star;
        let old = self.ships.insert(id, s);
        if let Some(a) = &mut self.audit {
            a.write |= star != a.star || old.as_ref().is_some_and(|p| p.star != a.star);
        }
        if let Some(i) = self.index.get_mut().unwrap() {
            if let Some(was) = old.as_ref() {
                i.touched.push((id, was.star));
            } else {
                i.add(star, id);
                i.touched.push((id, star));
            }
        }
        old
    }

    pub fn remove(&mut self, id: &ShipId) -> Option<Ship> {
        let old = self.ships.remove(id)?;
        if let Some(a) = &mut self.audit {
            a.write |= old.star != a.star;
        }
        if let Some(i) = self.index.get_mut().unwrap() {
            i.touched.push((*id, old.star));
        }
        Some(old)
    }

    fn with_index<T>(&self, f: impl FnOnce(&Index) -> T) -> T {
        let mut guard = self.index.lock().unwrap();
        let index = guard.get_or_insert_with(|| Index::build(&self.ships));
        index.refresh(&self.ships);
        f(index)
    }

    pub(crate) fn ids_in(&self, star: StarId) -> Arc<Vec<ShipId>> {
        self.observe(star);
        self.with_index(|i| i.members.get(&star).cloned().unwrap_or_default())
    }

    // В том числе корабли из старого сейва без записи в players и номера
    // звёзд, назначенные скриптом за пределами плотной части.
    pub(crate) fn roster_keys(&self, dense: usize) -> (Vec<ShipId>, Vec<StarId>) {
        self.with_index(|i| {
            (
                i.players.iter().copied().collect(),
                i.members
                    .range(dense as u32..)
                    .map(|(&sid, _)| sid)
                    .collect(),
            )
        })
    }

    pub(crate) fn remove_offers(&mut self, ids: &[u32]) {
        if let Some(a) = &mut self.audit {
            a.bulk = true;
        }
        for s in self.ships.values_mut() {
            s.shop.retain(|i| !ids.contains(&i.id));
        }
    }

    /// Корабли звезды по порядку её списка.
    pub(crate) fn listed(&self, star: StarId) -> Vec<&Ship> {
        let mut v: Vec<&Ship> = self.in_star(star).collect();
        v.sort_by_key(|s| (s.list_pos, s.id));
        v
    }

    pub(crate) fn in_star(
        &self,
        star: StarId,
    ) -> impl DoubleEndedIterator<Item = &Ship> + ExactSizeIterator {
        let ids = self.ids_in(star);
        (0..ids.len()).map(move |i| &self.ships[&ids[i]])
    }
}
