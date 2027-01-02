use mv_data::sav::raw::{
    ItemBody, ItemTail, Ordinary, RangerPart, RawItem, RawState, ShipBody, ShipTail, Target,
};
use std::collections::{BTreeMap, BTreeSet};

/// Старший бит объекта приказа 2: корабль, а не планета.
const SHIP_BIT: u32 = 1 << 31;

/// Что есть в копии.
#[derive(Default)]
struct Known {
    stars: BTreeSet<u32>,
    constellations: BTreeSet<u32>,
    holes: BTreeSet<u32>,
    planets: BTreeSet<u32>,
    /// Корабли звёзд, гарнизонов и дроны в предметах; истина — рейнджер или игрок.
    ships: BTreeMap<u32, bool>,
    dominators: BTreeSet<u32>,
    items: BTreeSet<u32>,
    /// Снято ссылок.
    fixed: usize,
}

impl Known {
    /// Предмет — и груз дрона в нём.
    fn item(&mut self, it: &RawItem) {
        self.items.insert(it.body.common.id);
        if let ItemTail::Drone(d) = &it.body.tail {
            self.gear(&d.0);
        }
    }

    /// Дрон в предмете — корабль, только если предмет в артефактах корабля звезды, в космосе или на складе игрока.
    fn drone(&mut self, it: &RawItem) {
        if let ItemTail::Drone(d) = &it.body.tail {
            self.ships.insert(d.0.common.id, false);
        }
    }

    fn gear(&mut self, sh: &ShipBody) {
        let c = &sh.common;
        for it in c.equipment.0.iter().chain(&c.artifacts.0).chain(&c.drop.0) {
            self.item(it);
        }
    }

    fn ship(&mut self, sh: &ShipBody) {
        let ranger = matches!(sh.tail, ShipTail::Ranger(..) | ShipTail::Player(..));
        self.ships.insert(sh.common.id, ranger);
        if matches!(sh.tail, ShipTail::Dominator(_)) {
            self.dominators.insert(sh.common.id);
        }
        self.gear(sh);
        match &sh.tail {
            ShipTail::Station(s) => s.shop.0.iter().for_each(|i| self.item(i)),
            ShipTail::Player(_, _, p) => p.storage.0.iter().for_each(|x| {
                self.item(&x.item);
                self.drone(&x.item);
            }),
            _ => {}
        }
    }

    fn collect(s: &RawState) -> Known {
        let g = &s.galaxy;
        let mut k = Known::default();
        k.constellations
            .extend(g.constellations.0.iter().map(|c| c.id));
        k.holes.extend(g.black_holes.0.iter().map(|h| h.id));
        for (_, it) in &g.vault.0 {
            k.item(it);
        }
        for st in &g.stars.0 {
            k.stars.insert(st.id);
            for p in &st.planets.0 {
                k.planets.insert(p.id);
                p.garrison.0.iter().for_each(|x| k.ship(&x.body));
                p.shop.0.iter().for_each(|i| k.item(i));
                p.finds.0.iter().for_each(|f| k.item(&f.item));
            }
            for x in &st.ships.0 {
                k.ship(&x.body);
                x.body.common.artifacts.0.iter().for_each(|i| k.drone(i));
            }
            for i in st.items.0.iter().chain(st.flying.0.iter().map(|f| &f.item)) {
                k.item(i);
                k.drone(i);
            }
        }
        k
    }

    fn has_ship(&self, id: u32) -> bool {
        self.ships.contains_key(&id)
    }

    /// Номер в поле: чужой — 0.
    fn keep(&mut self, id: &mut u32, ok: impl Fn(&Known, u32) -> bool) {
        if *id != 0 && !ok(self, *id) {
            *id = 0;
            self.fixed += 1;
        }
    }

    fn star(&mut self, id: &mut u32) {
        self.keep(id, |k, id| k.stars.contains(&id));
    }

    fn planet(&mut self, id: &mut u32) {
        self.keep(id, |k, id| k.planets.contains(&id));
    }

    fn a_ship(&mut self, id: &mut u32) {
        self.keep(id, Known::has_ship);
    }

    /// Запись списка: нужна (объект есть) или уходит.
    fn row(&mut self, ok: bool) -> bool {
        self.fixed += usize::from(!ok);
        ok
    }

    /// Цель орудия или снаряда: корабль и предмет проверяются, астероид и снаряд игра снимает сама.
    fn target(&mut self, t: &mut Target) {
        let ok = match t.kind {
            1 => t.id == 0 || self.has_ship(t.id),
            2 => t.id == 0 || self.items.contains(&t.id),
            _ => true,
        };
        if !self.row(ok) {
            *t = Target::default();
        }
    }

    /// Есть ли объект приказа вида `kind`: у точки маршрута операции виды те же.
    fn aim(&self, kind: u8, obj: u32) -> bool {
        obj == 0
            || match kind {
                2 if obj & SHIP_BIT != 0 => self.has_ship(obj & !SHIP_BIT),
                2 => self.planets.contains(&obj),
                3 | 7 => self.stars.contains(&obj),
                4 => self.holes.contains(&obj),
                6 => self.has_ship(obj),
                _ => true,
            }
    }

    fn fix_item(&mut self, it: &mut ItemBody) {
        match &mut it.tail {
            ItemTail::Weapon(w) => self.target(&mut w.target),
            ItemTail::Drone(d) => self.fix_ship(&mut d.0),
            ItemTail::Satellite(s) => self.planet(&mut s.planet),
            ItemTail::Treasure(t) => self.planet(&mut t.planet),
            _ => {}
        }
    }

    fn ordinary(&mut self, o: &mut Ordinary) {
        self.planet(&mut o.ceremony_planet);
        self.planet(&mut o.last_planet);
    }

    fn ranger(&mut self, r: &mut RangerPart) {
        for q in &mut r.quests.0 {
            self.planet(&mut q.planet);
            match q.kind {
                1 | 4 => self.a_ship(&mut q.target),
                0 | 2 => self.planet(&mut q.target),
                3 => self.star(&mut q.target),
                _ => {}
            }
        }
    }

    fn fix_ship(&mut self, sh: &mut ShipBody) {
        let c = &mut sh.common;
        self.star(&mut c.from_star);
        self.planet(&mut c.planet);
        self.planet(&mut c.home_planet);
        self.a_ship(&mut c.docked_to);
        c.pickups.0.retain(|id| {
            let ok = self.items.contains(id);
            self.row(ok)
        });
        if !self.aim(c.order.kind, c.order.obj) {
            self.fixed += 1;
            c.order.obj = 0;
            // Пропавшая дыра — объект 0 при том же приказе: корабль в гипере выйдет сам.
            if c.order.kind != 4 {
                c.order.kind = 0;
                c.order_absolute = false;
            }
        }
        for it in (c.equipment.0.iter_mut())
            .chain(c.artifacts.0.iter_mut())
            .chain(c.drop.0.iter_mut())
        {
            self.fix_item(&mut it.body);
        }
        let (planet, home) = (c.planet, c.home_planet);
        match &mut sh.tail {
            ShipTail::Dominator(_) => {}
            ShipTail::Ranger(o, r) => {
                self.ordinary(o);
                self.ranger(r);
            }
            ShipTail::Transport(o, _) => {
                self.ordinary(o);
                // Летящий транспорт без последней планеты срывает сутки галактики.
                if o.last_planet == 0 {
                    o.last_planet = if planet != 0 { planet } else { home };
                }
            }
            ShipTail::Pirate(o, _) => self.ordinary(o),
            ShipTail::Trancluc(t) => self.a_ship(&mut t.master),
            ShipTail::Station(s) => {
                self.star(&mut s.fly_star);
                s.shop.0.iter_mut().for_each(|i| self.fix_item(&mut i.body));
                self.fix_item(&mut s.probe.0);
            }
            ShipTail::Player(o, r, p) => {
                self.ordinary(o);
                self.ranger(r);
                self.star(&mut p.route_star);
                for x in &mut p.storage.0 {
                    self.fix_item(&mut x.item.body);
                }
                for x in &mut p.satellites.0 {
                    self.fix_item(&mut x.0);
                }
                self.a_ship(&mut p.station_place.0);
                self.planet(&mut p.station_place.1);
                self.fix_ship(&mut p.service_station.0);
            }
        }
    }
}

fn drop_lost_storage(s: &mut RawState) -> usize {
    let mut planets = BTreeSet::new();
    let mut ships = BTreeSet::new();
    for st in &s.galaxy.stars.0 {
        planets.extend(st.planets.0.iter().map(|p| p.id));
        ships.extend(st.ships.0.iter().map(|x| x.body.common.id));
    }
    let mut lost = 0;
    for sh in s
        .galaxy
        .stars
        .0
        .iter_mut()
        .flat_map(|st| st.ships.0.iter_mut())
    {
        if let ShipTail::Player(_, _, p) = &mut sh.body.tail {
            p.storage.0.retain(|x| {
                let ok = if x.place_kind == 0 {
                    planets.contains(&x.place)
                } else {
                    ships.contains(&x.place)
                };
                lost += usize::from(!ok);
                ok
            });
        }
    }
    lost
}

/// Снять ссылки на отсутствующие объекты; итог — сколько снято.
pub fn fix_refs(s: &mut RawState) -> usize {
    let lost = drop_lost_storage(s);
    let mut k = Known::collect(s);
    k.fixed = lost;
    let g = &mut s.galaxy;
    // Рейнджер списка, которого нет, — вместе со своим столбцом отношений.
    let gone: Vec<usize> = (g.ranger_ids.0.iter().enumerate())
        .filter(|(_, id)| k.ships.get(id) != Some(&true))
        .map(|(i, _)| i)
        .collect();
    for &i in gone.iter().rev() {
        k.fixed += 1;
        g.ranger_ids.0.remove(i);
        let cut = |r: &mut Vec<u8>| {
            if i < r.len() {
                r.remove(i);
            }
        };
        for st in &mut g.stars.0 {
            for p in &mut st.planets.0 {
                cut(&mut p.relations.0);
                for sh in &mut p.garrison.0 {
                    cut(&mut sh.body.common.relations.0);
                }
            }
            for sh in &mut st.ships.0 {
                cut(&mut sh.body.common.relations.0);
                if let ShipTail::Player(_, _, p) = &mut sh.body.tail {
                    cut(&mut p.service_station.0.common.relations.0);
                }
            }
        }
    }
    for c in &mut g.constellations.0 {
        c.star_ids.0.retain(|id| {
            let ok = k.stars.contains(id);
            k.row(ok)
        });
        c.neighbor_ids.0.retain(|id| {
            let ok = k.constellations.contains(id);
            k.row(ok)
        });
    }
    let any_planet = g.planet_ids.0.first().copied().unwrap_or(0);
    for st in &mut g.stars.0 {
        k.keep(&mut st.constellation, |k, id| {
            k.constellations.contains(&id)
        });
        k.a_ship(&mut st.dominion);
        let home = st.planets.0.first().map_or(any_planet, |p| p.id);
        for p in &mut st.planets.0 {
            p.garrison
                .0
                .iter_mut()
                .for_each(|x| k.fix_ship(&mut x.body));
            p.shop.0.iter_mut().for_each(|i| k.fix_item(&mut i.body));
            p.finds
                .0
                .iter_mut()
                .for_each(|f| k.fix_item(&mut f.item.body));
        }
        for sh in &mut st.ships.0 {
            k.fix_ship(&mut sh.body);
            // Родная планета военного из списка звезды нулём быть не может.
            if sh.label == 4 && sh.body.common.home_planet == 0 {
                sh.body.common.home_planet = home;
            }
        }
        st.items.0.iter_mut().for_each(|i| k.fix_item(&mut i.body));
        st.flying
            .0
            .iter_mut()
            .for_each(|f| k.fix_item(&mut f.item.body));
        for m in &mut st.missiles.0 {
            k.a_ship(&mut m.body.owner);
            k.target(&mut m.body.target);
            k.target(&mut m.body.prev_target);
        }
    }
    for h in &mut g.black_holes.0 {
        k.star(&mut h.star1);
        k.star(&mut h.star2);
    }
    g.vault.0.iter_mut().for_each(|x| k.fix_item(&mut x.1.body));
    k.star(&mut g.keller_star);
    // Цель исследования Келлера и место посадки Блазера.
    let mut star = g.boss_turns[5] as u32;
    let mut planet = g.boss_turns[6] as u32;
    k.star(&mut star);
    k.planet(&mut planet);
    g.boss_turns[5] = star as i32;
    g.boss_turns[6] = planet as i32;
    k.star(&mut g.player_star);
    k.a_ship(&mut g.player_follow);
    for b in &mut g.bosses {
        k.keep(b, |k, id| k.dominators.contains(&id));
    }
    for o in &mut g.outstanding {
        k.keep(o, |k, id| k.ships.get(&id) == Some(&true));
    }
    g.in_transit.0.retain(|id| {
        let ok = k.has_ship(*id);
        k.row(ok)
    });
    for q in &mut g.done_quests.0 {
        k.planet(&mut q.planet);
    }
    for r in &mut g.groups.0 {
        r.ships.0.retain(|id| {
            let ok = k.has_ship(*id);
            k.row(ok)
        });
        r.route.0.retain(|p| {
            let ok = k.aim(p.kind, p.obj);
            k.row(ok)
        });
    }
    for r in &mut g.scripts.0 {
        for st in &mut r.stars.0 {
            k.star(&mut st.star);
            st.planets.0.iter_mut().for_each(|p| k.planet(&mut p.1));
        }
        for it in &mut r.items.0 {
            k.keep(&mut it.id, |k, id| k.items.contains(&id));
        }
        r.ships.0.retain(|x| {
            let ok = k.has_ship(x.ship);
            k.row(ok)
        });
    }
    k.fixed
}
