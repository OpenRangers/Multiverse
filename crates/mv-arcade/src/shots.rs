use crate::battle::{Battle, Effect, Kind, Obj, ShotPart};
use crate::sphere::{PI, Pos, from_xyz, norm};

/// Такты по 20 мс на картинку в `ms` миллисекунд (вверх).
pub const fn ticks(ms: u32) -> u32 {
    ms.div_ceil(20)
}

/// Свойства вида при выстреле.
struct Spec {
    limit: f64,
    thrust: f64,
    turn: f64,
    radius: f64,
    solid: bool,
    term: Option<u32>,
    image: &'static str,
    blast: &'static str,
    blast_ms: u32,
    /// Случайный начальный кадр: кадров и мс на кадр.
    random: Option<(i32, u32)>,
}

/// Предел, тяга, поворот, радиус, срок, картинки полёта и взрыва, мс взрыва.
#[allow(clippy::too_many_arguments)]
const fn base(
    limit: f64,
    thrust: f64,
    turn: f64,
    radius: f64,
    term: Option<u32>,
    image: &'static str,
    blast: &'static str,
    blast_ms: u32,
) -> Spec {
    Spec {
        limit,
        thrust,
        turn,
        radius,
        solid: false,
        term,
        image,
        blast,
        blast_ms,
        random: None,
    }
}

/// Таблица видов 0…17.
fn spec(kind: u8) -> Spec {
    match kind {
        0 => base(100.0, 1.2, 4.0, 1.0, Some(30), "w01", "w01b", 455),
        1 => Spec {
            random: Some((31, 35)),
            ..base(100.0, 1.0, 0.0, 1.0, Some(100), "w02", "w02a", 250)
        },
        2 => Spec {
            random: Some((12, 50)),
            ..base(12.0, 1.0, 0.0, 1.0, None, "w03", "w03a", 460)
        },
        3 => base(100.0, 1.0, 0.0, 1.0, Some(25), "w04", "w04a", 460),
        4 => base(100.0, 1.2, 0.0, 1.0, Some(25), "w05", "w05b", 455),
        5 => base(100.0, 1.2, 10.0, 1.0, Some(20), "w06", "w06a", 455),
        6 => Spec {
            solid: true,
            ..base(12.0, 0.7, 10.0, 1.0, Some(300), "w07", "w07b", 455)
        },
        7 => base(100.0, 0.8, 0.0, 5.0, Some(30), "w08", "w08a", 300),
        8 => base(12.0, 1.0, 0.0, 5.0, Some(120), "w09", "w09a", 160),
        9 => base(30.0, 0.8, 0.0, 5.0, Some(65), "w10", "w10b", 390),
        10 => base(40.0, 0.8, 0.2, 5.0, Some(70), "w11", "w11b", 390),
        11 => base(0.0, 0.0, 0.0, 1.0, Some(100), "w12", "w12b", 390),
        12 => base(100.0, 0.8, 0.0, 5.0, Some(25), "w08", "w08a", 300),
        // Срок 150 у кольца ставится, но не проверяется: конец — по пути.
        13 => Spec {
            solid: true,
            ..base(25.0, 1.5, 0.0, 5.0, None, "w14", "w14a", 300)
        },
        14 => Spec {
            solid: true,
            ..base(12.0, 1.5, 1.0, 5.0, Some(1500), "w15", "w15a", 300)
        },
        15 => base(12.0, 1.0, 0.0, 5.0, Some(120), "w16", "w16a", 400),
        16 => base(20.0, 1.0, 0.0, 5.0, Some(120), "w17", "w17a", 680),
        _ => Spec {
            random: Some((16, 50)),
            ..base(0.0, 0.0, 0.0, 1.0, Some(1000), "w18", "w18a", 750)
        },
    }
}

/// Число кадров и задержка одного кадра взрыва по файлу и стороне горизонта.
fn blast_frames(image: &str, front: bool) -> Option<(u32, u32)> {
    Some(match (image, front) {
        ("w01b" | "w05b" | "w06a" | "w07b", _) => (13, 35),
        ("w02a", _) => (5, 50),
        ("w03a" | "w04a", _) => (23, 20),
        ("w04c", _) => (3, 20),
        ("w08a" | "w14a" | "w15a", _) => (15, 20),
        ("w09a", _) => (8, 20),
        ("w09c", _) => (2, 20),
        ("w10b" | "w11b", _) => (13, 30),
        ("w12b", _) => (26, 15),
        ("w16a", true) => (8, 50),
        ("w16a", false) => (7, 50),
        ("w16c", true) => (7, 50),
        ("w16c", false) => (2, 20),
        ("w17a", false) => (17, 50),
        ("w17a" | "w17c", _) => (17, 40),
        ("w18a", _) => (15, 50),
        _ => return None,
    })
}

/// Размер цикла полёта и задержка кадра. Однокадровые картинки и кольцо, повёрнутое по курсу, часов не имеют.
fn flight_frames(image: &str, front: bool) -> Option<(u32, u32)> {
    Some(match image {
        "w01" => (7, 30),
        "w02" => (31, 35),
        "w03" => (12, 50),
        "w04b" => (3, 50),
        "w07" => (31, 50),
        "w08" | "w08b" => (23, 50),
        "w09" => (33, 50),
        "w11" => (6, 20),
        "w15" => (33, 20),
        "w16" => (29, 50),
        "w16b" => (2, 50),
        "w17" | "w17b" => (24, if front { 50 } else { 40 }),
        "w18" => (if front { 16 } else { 10 }, 50),
        _ => return None,
    })
}

/// Возраст после смены файла и время до конца; перенесённый кадр начинает полную задержку.
fn transfer_blast(frame: u32, count: u32, delay: u32) -> (u32, u32) {
    (
        frame * delay,
        if frame >= count {
            20
        } else {
            (count - frame) * delay
        },
    )
}

/// Угол к −180…180.
fn wrap180(a: f64) -> f64 {
    let a = norm(a);
    if a > 180.0 { a - 360.0 } else { a }
}

fn round(x: f64) -> i32 {
    x.round_ties_even() as i32
}

impl Battle {
    /// Снаряд `i`, если это снаряд.
    pub(crate) fn shot_mut(&mut self, i: usize) -> Option<&mut ShotPart> {
        match &mut self.objs[i].kind {
            Kind::Shot(s) => Some(s),
            _ => None,
        }
    }

    /// Новый снаряд вида `kind` в точке `at` со скоростью `vel`: свойства вида; итог — номер в списке.
    fn spawn(&mut self, at: Pos, vel: [f64; 2], kind: u8, shooter: u32, damage: i32) -> usize {
        let sp = spec(kind);
        let (id, seed) = self.take_id();
        let frame0 = match sp.random {
            Some((n, ms)) => ticks(self.sys.below(n) as u32 * ms),
            None => 0,
        };
        let prev = self.xyz(at);
        let mut o = Obj::new(
            id,
            at,
            seed,
            Kind::Shot(Box::new(ShotPart {
                kind,
                shooter,
                damage,
                born: self.tick,
                term: sp.term,
                born_clock: self.clock,
                blast_from: 0,
                blast_until: None,
                blast_pos: at,
                blast_anchor: 0,
                blast_age_ms: 0,
                image_front: self.seen(at),
                image: sp.image,
                blast_image: sp.blast,
                blast_ticks: ticks(sp.blast_ms),
                frame0,
                phase: 0,
                generation: 0,
                child: false,
                parent: None,
                mate: None,
                angle: 0.0,
                orbit: 1.0,
                shift: 0.0,
                trail: at,
                prev,
            })),
        );
        o.vel = vel;
        o.mass = if kind == 16 { 0.1 } else { 1.0 };
        o.limit = sp.limit;
        o.thrust = sp.thrust;
        o.turn_rate = sp.turn;
        o.radius = sp.radius;
        o.solid = sp.solid;
        self.objs.push(o);
        self.objs.len() - 1
    }

    /// Снарядов вида `kind` на арене, вместе со взрывающимися, не больше `cap`: при создании следующего
    /// взрывается первый по списку из тех, что ещё целы.
    fn cap_live(&mut self, kind: u8, cap: usize) {
        let (mut all, mut whole) = (0, None);
        for (j, o) in self.objs.iter().enumerate().filter(|(_, o)| !o.removed) {
            if let Kind::Shot(s) = &o.kind
                && s.kind == kind
            {
                all += 1;
                if whole.is_none() && s.blast_until.is_none() {
                    whole = Some(j);
                }
            }
        }
        if let Some(j) = whole.filter(|_| all >= cap) {
            self.blast(j);
        }
    }

    /// Выстрел вида `kind` стрелком `i`: снаряды — в конец списка. `dmg` — урон вида × множитель;
    /// урон снаряда — `Round(dmg)`, у вида 4 — `Round(dmg / 7)`, у вида 11 — `Round(dmg / 2)`.
    pub(crate) fn fire_shots(&mut self, i: usize, kind: u8, dmg: f64) {
        let s = &self.objs[i];
        let (pos, vel, sid) = (s.pos, s.vel, s.id);
        let r = self.r;
        let at = |course: f64| Pos { course, ..pos };
        match kind {
            // Не больше 30 живых снарядов вида 2.
            2 => {
                self.cap_live(2, 30);
                self.spawn(pos, vel, 2, sid, round(dmg));
            }
            // Веер оглушения: 7 снарядов со сдвигами −15…15 через 5, сдвиг на старте вбок.
            4 => {
                for k in -3..=3 {
                    let off = 5.0 * f64::from(k);
                    let m = at(norm(pos.course + 90.0)).moved(off, r);
                    let j = self.spawn(
                        Pos {
                            course: norm(m.course - 90.0),
                            ..m
                        },
                        vel,
                        4,
                        sid,
                        round(dmg / 7.0),
                    );
                    if let Some(s) = self.shot_mut(j) {
                        s.shift = off;
                    }
                }
            }
            // Два сгустка с абсолютными курсами 0 и 180.
            11 => {
                for a in [0.0, 180.0] {
                    let j = self.spawn(at(a), [0.0, 0.0], 11, sid, round(dmg / 2.0));
                    if let Some(s) = self.shot_mut(j) {
                        s.angle = a;
                    }
                }
            }
            12 => {
                for d in [0.0, 40.0, 320.0] {
                    self.spawn(at(norm(pos.course + d)), vel, 12, sid, round(dmg));
                }
            }
            13 => {
                for k in 0..24 {
                    self.spawn(
                        at(norm(pos.course + 15.0 * f64::from(k))),
                        vel,
                        13,
                        sid,
                        round(dmg),
                    );
                }
            }
            // Не больше 50 живых роящихся.
            14 => {
                for k in 0..8 {
                    self.cap_live(14, 50);
                    self.spawn(
                        at(norm(pos.course + 45.0 * f64::from(k))),
                        vel,
                        14,
                        sid,
                        round(dmg),
                    );
                }
            }
            // Пара: курсы +30 и −30 без нормировки, напарники.
            16 => {
                let a = self.spawn(at(pos.course + 30.0), vel, 16, sid, round(dmg));
                let b = self.spawn(at(pos.course - 30.0), vel, 16, sid, round(dmg));
                let (ida, idb) = (self.objs[a].id, self.objs[b].id);
                if let Some(s) = self.shot_mut(a) {
                    s.mate = Some(idb);
                }
                if let Some(s) = self.shot_mut(b) {
                    s.mate = Some(ida);
                    s.image = "w17b";
                    s.blast_image = "w17c";
                }
            }
            17 => {
                self.spawn(pos, [0.0, 0.0], 17, sid, round(dmg));
            }
            _ => {
                self.spawn(pos, vel, kind, sid, round(dmg));
            }
        }
    }

    /// Взрыв снаряда: картинка взрыва один раз и остаётся на месте; сам снаряд до её конца летит дальше,
    /// невидимый, но больше не наводится, не ищет столкновений и не рождает детей. Пара разрывается.
    pub(crate) fn blast(&mut self, i: usize) {
        let c = self.clock;
        let front = self.seen(self.objs[i].pos);
        let o = &mut self.objs[i];
        let Kind::Shot(s) = &mut o.kind else {
            return;
        };
        if s.blast_until.is_some() {
            return;
        }
        s.blast_pos = o.pos;
        s.blast_from = c;
        s.blast_anchor = c;
        s.blast_age_ms = 0;
        s.image_front = front;
        let len = blast_frames(s.blast_image, front).map_or(s.blast_ticks, |(n, d)| ticks(n * d));
        s.blast_until = Some(c + len);
        let mate = s.mate.take();
        // Взорвавшийся снаряд остаётся препятствием до удаления: радиус и «твёрдость» прежние, место — его
        // движущаяся точка. Скорость, тяга и предел — тоже прежние.
        if let Some(j) = mate.and_then(|m| self.index_of(m))
            && let Some(t) = self.shot_mut(j)
        {
            t.mate = None;
        }
    }

    /// Ближайший к точке `from` враг стрелка: живой (здоровье ≥ 1), видимый (если `visible`) и ближе `max`.
    /// Итог — расстояние, азимут относительно курса `from` и номер.
    pub(crate) fn nearest_foe(
        &self,
        shooter: u32,
        from: Pos,
        max: f64,
        visible: bool,
    ) -> Option<(f64, f64, u32)> {
        let s = self.obj(shooter)?.ship()?;
        s.enemies
            .iter()
            .filter_map(|&e| self.obj(e))
            .filter(|e| e.alive() && (!visible || !e.invisible()))
            .map(|e| {
                let (d, a) = from.toward(e.pos.lon, e.pos.polar, self.r);
                (d, a, e.id)
            })
            .filter(|x| x.0 < max)
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Наведение: курс `+= обрезка(Δ + смещение; ±поворот)`, без нормировки; нет врага — курс прежний.
    fn home(&mut self, i: usize, shooter: u32, turn: f64, max: f64, extra: f64) {
        let pos = self.objs[i].pos;
        if let Some((_, a, _)) = self.nearest_foe(shooter, pos, max, true) {
            self.objs[i].pos.course += (a + extra).clamp(-turn, turn);
        }
    }

    /// Стрелок снаряда, пока он не удалён.
    fn shooter(&self, sp: &ShotPart) -> Option<&Obj> {
        self.obj(sp.shooter).filter(|o| !o.removed)
    }

    /// Столкновение со своим стрелком и прочими «не в счёт» по виду.
    fn ignored(&self, sp: &ShotPart, me: &Obj, b: &Obj) -> bool {
        let shooter = b.id == sp.shooter;
        let tr = me.traveled;
        // Стрелок удалён — «не враги стрелка» больше не исключаются.
        let not_foe = |o: &Obj| {
            o.ship().is_some()
                && self
                    .shooter(sp)
                    .and_then(|x| x.ship())
                    .is_some_and(|s| !s.enemies.contains(&o.id))
        };
        match sp.kind {
            1 => shooter && sp.phase == 0,
            2 => shooter && tr < 500.0,
            3 => shooter && !sp.child,
            6 => shooter && tr < 400.0,
            7 => shooter && tr < 200.0,
            8 => shooter && !sp.child && tr < 200.0,
            13 => shooter || not_foe(b) || matches!(&b.kind, Kind::Shot(o) if o.kind == 13),
            // Свои роящиеся — в счёт: на старте их заслоняет стрелок, первый по списку.
            14 => shooter || not_foe(b),
            15 => {
                let family = Some(b.id) == sp.parent
                    || matches!(&b.kind, Kind::Shot(o)
                        if o.parent == Some(me.id) || (sp.parent.is_some() && o.parent == sp.parent));
                let own = if sp.child {
                    sp.parent
                        .and_then(|p| self.obj(p))
                        .is_some_and(|p| p.traveled < 600.0)
                } else {
                    tr < 200.0
                };
                family || (shooter && own)
            }
            16 => (shooter && tr < 300.0) || Some(b.id) == sp.mate,
            _ => shooter,
        }
    }

    /// Картинка следа в точке: один показ по часам; `back_too` — и за горизонтом (`_s`), иначе только перед.
    fn trail(&mut self, at: Pos, image: &str, ms: u32, back_too: bool) {
        let front = self.seen(at);
        if !front && !back_too {
            return;
        }
        self.effects.push(Effect {
            pos: at,
            image: format!("Bm.AB.{image}_{}", if front { 'f' } else { 's' }),
            start: self.clock,
            ticks: ticks(ms),
            shift: (0.0, 0.0),
            ship: 0,
        });
    }

    /// Точка шара в пространстве `v` (по направлению из центра).
    fn on_sphere(v: [f64; 3]) -> Pos {
        let (lon, polar) = from_xyz(v);
        Pos {
            lon,
            polar,
            course: 0.0,
        }
    }

    /// Середина между двумя точками шара.
    fn middle(&self, a: Pos, b: Pos) -> Pos {
        let (p, q) = (self.xyz(a), self.xyz(b));
        Battle::on_sphere([
            (p[0] + q[0]) / 2.0,
            (p[1] + q[1]) / 2.0,
            (p[2] + q[2]) / 2.0,
        ])
    }

    /// Дочерний снаряд в точке `at` с курсом `course` (осколок, ребёнок кассеты и роя, луч): картинки и срок — свои.
    #[allow(clippy::too_many_arguments)]
    fn child(
        &mut self,
        parent: &ShotPart,
        at: Pos,
        course: f64,
        vel: [f64; 2],
        damage: i32,
        term: u32,
        image: &'static str,
        blast: (&'static str, u32),
    ) -> usize {
        let j = self.spawn(
            Pos { course, ..at },
            vel,
            parent.kind,
            parent.shooter,
            damage,
        );
        if let Some(s) = self.shot_mut(j) {
            s.child = true;
            s.term = Some(term);
            s.image = image;
            s.blast_image = blast.0;
            s.blast_ticks = ticks(blast.1);
            s.generation = parent.generation + 1;
        }
        j
    }

    /// Шаг снаряда: движение (кружащие — место от стрелка), пределы по пути, столкновение, срок,
    /// наведение и рождение детей, следы.
    pub(crate) fn shot_step(&mut self, i: usize) {
        let t = self.tick;
        let r = self.r;
        let Kind::Shot(sp) = &self.objs[i].kind else {
            return;
        };
        let mut sp = (**sp).clone();
        if let Some(end) = sp.blast_until {
            if self.clock >= end {
                self.objs[i].removed = true;
                return;
            }
            let front = self.seen(sp.blast_pos);
            if front != sp.image_front
                && let (Some((_, old)), Some((count, new))) = (
                    blast_frames(sp.blast_image, sp.image_front),
                    blast_frames(sp.blast_image, front),
                )
            {
                let frame = (sp.blast_age_ms + (self.clock - sp.blast_anchor) * 20) / old;
                let (age, left) = transfer_blast(frame, count, new);
                sp.blast_age_ms = age;
                sp.blast_anchor = self.clock;
                sp.blast_from = self.clock.saturating_sub(age / 20);
                sp.blast_until = Some(self.clock + ticks(left));
                sp.image_front = front;
                if let Kind::Shot(s) = &mut self.objs[i].kind {
                    **s = sp.clone();
                }
            }
            // Обычный шаг движения; действуют и «пройдено > N — предел M» видов 2 и 6, и поворот вида 4.
            self.move_step(i);
            let o = &mut self.objs[i];
            match sp.kind {
                2 if o.traveled >= 500.0 => o.limit = 8.0,
                6 if o.traveled > 400.0 => o.limit = 5.0,
                4 => o.pos.course += sp.shift / 5.0,
                _ => {}
            }
            return;
        }
        let shooter = self.shooter(&sp).map(|o| o.pos);
        let before = self.objs[i].pos;
        // 1. Движение.
        if matches!(sp.kind, 11 | 17) {
            // Виды 11 и 17 привязаны к стрелку до конца его взрыва.
            let Some(spos) = shooter else {
                self.blast(i);
                return;
            };
            if sp.kind == 11 {
                sp.angle = norm(sp.angle + 5.0);
                sp.orbit += 3.0;
            } else {
                for lim in [150.0, 100.0, 50.0] {
                    if sp.orbit < lim {
                        sp.orbit += 0.5;
                    }
                }
                sp.angle += 3.75;
                if t % 3 == 1 {
                    sp.angle += sp.shift;
                    sp.shift = 0.0;
                }
                sp.angle = norm(sp.angle);
            }
            let o = &mut self.objs[i];
            o.pos = Pos {
                course: sp.angle,
                ..spos
            }
            .moved(sp.orbit, r);
            o.vel = [0.0, 0.0];
            if sp.kind == 17 && t.is_multiple_of(3) {
                self.spread(i, &sp);
            }
        } else {
            self.move_step(i);
        }
        let moved = {
            let p = self.objs[i].pos;
            p.lon != before.lon || p.polar != before.polar
        };
        // 2. Пределы скорости по пройденному.
        let tr = self.objs[i].traveled;
        let o = &mut self.objs[i];
        match sp.kind {
            2 if tr >= 500.0 => o.limit = 8.0,
            6 if tr > 400.0 => o.limit = 5.0,
            8 if !sp.child && tr > 300.0 => o.limit = 8.0,
            8 if !sp.child && tr > 100.0 => o.limit = 13.0,
            14 if sp.phase == 0 && tr > 400.0 => {
                o.limit = 5.0;
                sp.phase = 1;
            }
            15 if !sp.child && tr > 100.0 => o.limit = 13.0,
            16 if tr > 200.0 => o.limit = 11.0,
            _ => {}
        }
        // 3. Столкновение (чётные такты).
        let hit = if t.is_multiple_of(2) {
            let me = &self.objs[i];
            self.first_collision(i, |b| self.ignored(&sp, me, b))
        } else {
            None
        };
        if let Some(j) = hit {
            self.on_hit(i, j, &sp);
            self.blast(i);
            return;
        }
        // 4. Срок.
        let expired = match sp.kind {
            13 => tr > PI * r,
            _ => sp.term.is_some_and(|d| t > sp.born + d),
        };
        if expired {
            self.expire(i, &sp);
            self.blast(i);
            return;
        }
        // 5. Наведение, рождение детей.
        self.steer(i, &mut sp);
        // 6. Следы.
        let p = self.objs[i].pos;
        match sp.kind {
            0 | 4 | 9 if moved => {
                let (img, ms) = match sp.kind {
                    0 => ("w01a", 80),
                    4 => ("w05a", 80),
                    _ => ("w10a", 350),
                };
                self.trail(p, img, ms, false);
                let m = self.middle(p, sp.trail);
                // У вида 9 посередине — картинка вида 0.
                let (img, ms) = if sp.kind == 4 {
                    ("w05a", 80)
                } else {
                    ("w01a", 80)
                };
                self.trail(m, img, ms, false);
                sp.trail = p;
            }
            6 if moved => self.trail(p, "w07a", 160, true),
            10 => {
                let (now, was) = (self.xyz(p), sp.prev);
                for j in 0..4 {
                    let k = f64::from(j) / 4.0;
                    let q = [
                        now[0] + k * (now[0] - was[0]),
                        now[1] + k * (now[1] - was[1]),
                        now[2] + k * (now[2] - was[2]),
                    ];
                    self.trail(Battle::on_sphere(q), "w11a", 120, true);
                }
                sp.prev = now;
            }
            11 => self.trail(p, "w12a", 320, true),
            _ => {}
        }
        let front = self.seen(p);
        if front != sp.image_front {
            if let (Some((old_count, old_delay)), Some((count, delay))) = (
                flight_frames(sp.image, sp.image_front),
                flight_frames(sp.image, front),
            ) {
                let age = (sp.frame0 + self.clock.saturating_sub(sp.born_clock)) * 20;
                let frame = (age / old_delay) % old_count;
                if frame < count {
                    sp.frame0 = ticks(frame * delay);
                    sp.born_clock = self.clock;
                } else {
                    sp.frame0 = 0;
                    sp.born_clock = self.clock + 1;
                }
            }
            sp.image_front = front;
        }
        if let Some(s) = self.shot_mut(i) {
            *s = sp;
        }
    }

    /// Попадание снаряда `i` в объект `j`: урон (у вида 4 — оглушающий), особые действия видов 2, 16, 17.
    fn on_hit(&mut self, i: usize, j: usize, sp: &ShotPart) {
        match sp.kind {
            // Скорость цели := скорость снаряда / 2.
            2 => {
                let v = self.objs[i].vel;
                self.objs[j].vel = [v[0] / 2.0, v[1] / 2.0];
            }
            // Курс цели −= 30.
            17 => {
                let c = self.objs[j].pos.course;
                self.objs[j].pos.course = norm(c - 30.0);
            }
            _ => {}
        }
        self.damage(j, f64::from(sp.damage), Some(sp.shooter), sp.kind == 4);
        // Пара: напарник — к цели со скоростью цели, предел × 1,5, тяга 2; пара разрывается.
        if sp.kind == 16
            && let Some(m) = sp.mate.and_then(|m| self.index_of(m))
        {
            let (tv, tp) = (self.objs[j].vel, self.objs[j].pos);
            let o = &mut self.objs[m];
            let (_, a) = o.pos.toward(tp.lon, tp.polar, self.r);
            o.vel = tv;
            o.pos.course += a;
            o.limit *= 1.5;
            o.thrust = 2.0;
            if let Some(s) = self.shot_mut(m) {
                s.mate = None;
            }
        }
    }

    /// Срок вышел: у вида 3 — три осколка, у кассет (7, 12) поколения ≤ 1 — три ребёнка.
    fn expire(&mut self, i: usize, sp: &ShotPart) {
        let pos = self.objs[i].pos;
        match sp.kind {
            3 if !sp.child => {
                for d in [35.0, 155.0, 275.0] {
                    let j = self.child(
                        sp,
                        pos,
                        norm(pos.course + d),
                        [0.0, 0.0],
                        sp.damage / 3,
                        30,
                        "w04b",
                        ("w04c", 60),
                    );
                    // Осколок — со случайного кадра (3 кадра по 50 мс).
                    let f = ticks(self.sys.below(3) as u32 * 50);
                    if let Some(s) = self.shot_mut(j) {
                        s.frame0 = f;
                    }
                }
            }
            7 | 12 if sp.generation <= 1 => {
                let vel = self
                    .obj(sp.shooter)
                    .filter(|o| !o.removed)
                    // Стрелка уже нет — скорость родителя.
                    .map_or(self.objs[i].vel, |o| o.vel);
                let term = if sp.kind == 7 { 15 } else { 10 };
                for _ in 0..3 {
                    let course = pos.course + f64::from(self.sys.int(0, 360));
                    self.child(
                        sp,
                        pos,
                        course,
                        vel,
                        sp.damage / 3,
                        term,
                        "w08b",
                        ("w08a", 300),
                    );
                }
            }
            _ => {}
        }
    }

    /// Наведение и рождение детей по виду, после столкновения и срока.
    fn steer(&mut self, i: usize, sp: &mut ShotPart) {
        let t = self.tick;
        let pos = self.objs[i].pos;
        let inf = f64::INFINITY;
        match sp.kind {
            0 => self.home(i, sp.shooter, 4.0, inf, 0.0),
            // Мина: взвод через 25 тактов; взведённая ползёт к врагу ближе 300. Стрелок удалён — врага не ищет и не
            // останавливается: ход прежний.
            1 => {
                if sp.phase == 0 {
                    if t > sp.born + 25 {
                        sp.phase = 1;
                        let o = &mut self.objs[i];
                        o.vel = [0.0, 0.0];
                        o.thrust = 0.0;
                    }
                } else if self.shooter(sp).is_some() {
                    let foe = self.nearest_foe(sp.shooter, pos, 300.0, true);
                    let o = &mut self.objs[i];
                    match foe {
                        Some((_, a, _)) => {
                            o.pos.course += a;
                            o.thrust = 2.0;
                            o.limit = 2.0;
                        }
                        None => {
                            o.vel = [0.0, 0.0];
                            o.thrust = 0.0;
                        }
                    }
                }
            }
            // Осколок: через 8 тактов, один раз — на врага ближе 500.
            3 if sp.child && sp.phase == 0 && t > sp.born + 8 => {
                sp.phase = 1;
                if let Some((_, a, _)) = self.nearest_foe(sp.shooter, pos, 500.0, true) {
                    let o = &mut self.objs[i];
                    o.vel = [0.0, 0.0];
                    o.pos.course += a;
                    o.thrust = 3.0;
                }
            }
            // Веер расходится: курс += сдвиг / 5.
            4 => self.objs[i].pos.course += sp.shift / 5.0,
            5 => self.home(i, sp.shooter, 10.0, 400.0, 0.0),
            6 => self.home(i, sp.shooter, 10.0, inf, 0.0),
            // Излучатель: в такты `T mod 3 = 0` — луч на каждого живого врага стрелка ближе 400 (невидимость не
            // проверяется).
            8 if !sp.child && t.is_multiple_of(3) => {
                let foes: Vec<(f64, f64)> = self
                    .obj(sp.shooter)
                    .and_then(|o| o.ship())
                    .map(|s| s.enemies.clone())
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|&e| self.obj(e))
                    .filter(|e| e.alive())
                    .map(|e| pos.toward(e.pos.lon, e.pos.polar, self.r))
                    .filter(|x| x.0 < 400.0)
                    .collect();
                for (_, a) in foes {
                    let j = self.child(
                        sp,
                        pos,
                        pos.course + a,
                        [0.0, 0.0],
                        sp.damage / 20,
                        20,
                        "w09b",
                        ("w09c", 40),
                    );
                    let o = &mut self.objs[j];
                    o.limit = 100.0;
                    o.thrust = 2.5;
                }
            }
            // Разгоняющаяся: поворот по скорости после шага.
            9 => {
                let turn = self.objs[i].speed() / 30.0 * 15.0;
                self.home(i, sp.shooter, turn, inf, 0.0);
            }
            10 => self.home(i, sp.shooter, 0.2, inf, 0.0),
            // Роящиеся: смещение в такты `T mod 150 = 0`; в фазе 1 — наведение с поворотом 1 и смещением.
            14 => {
                if t.is_multiple_of(150) {
                    let a = f64::from(self.sys.int(25, 40));
                    let sign = f64::from(2 * self.sys.int(0, 1) - 1);
                    sp.shift = a * sign;
                }
                if sp.phase == 1 {
                    self.home(i, sp.shooter, 1.0, inf, sp.shift);
                }
            }
            // Рой: основной рождает ребёнка каждый такт после 50 пройденных, пока стрелок не удалён; ребёнок держится
            // родителя.
            15 if !sp.child => {
                if self.objs[i].traveled > 50.0 && self.shooter(sp).is_some() {
                    let course = pos.course + f64::from(self.sys.below(360));
                    let id = self.objs[i].id;
                    let j = self.child(
                        sp,
                        pos,
                        course,
                        [0.0, 0.0],
                        sp.damage / 5,
                        50,
                        "w16b",
                        ("w16c", 350),
                    );
                    let o = &mut self.objs[j];
                    o.limit = 10.0;
                    o.thrust = 2.5;
                    if let Some(s) = self.shot_mut(j) {
                        s.parent = Some(id);
                    }
                }
            }
            15 => {
                if let Some((pp, plim)) = sp
                    .parent
                    .and_then(|p| self.obj(p))
                    .filter(|p| !p.removed)
                    .map(|p| (p.pos, p.limit))
                {
                    let (d, a) = pos.toward(pp.lon, pp.polar, self.r);
                    if d > 10.0 {
                        let o = &mut self.objs[i];
                        o.pos.course += a;
                        o.limit = plim * 1.5;
                    } else if d < 5.0 {
                        let c = f64::from(self.sys.below(360));
                        self.objs[i].pos.course = c;
                    } else {
                        self.objs[i].limit *= 0.6;
                    }
                }
            }
            // Пара держится рядом: дальше 100 и |δ| > 60 — курс к напарнику до 60°.
            16 => {
                if let Some(mp) = sp.mate.and_then(|m| self.obj(m)).map(|o| o.pos) {
                    let (d, delta) = pos.toward(mp.lon, mp.polar, self.r);
                    let delta = wrap180(delta);
                    if d > 100.0 && delta.abs() > 60.0 {
                        self.objs[i].pos.course += if delta > 0.0 {
                            delta - 60.0
                        } else {
                            delta + 60.0
                        };
                    }
                }
            }
            _ => {}
        }
    }

    /// Разведение спутников: среди других спутников того же стрелка — ближайшему сзади поправка
    /// `−= (180 + d) · 0,03`, ближайшему спереди `+= (180 − d) · 0,03`.
    fn spread(&mut self, i: usize, sp: &ShotPart) {
        let mut behind: Option<(f64, usize)> = None;
        let mut ahead: Option<(f64, usize)> = None;
        for j in 0..self.objs.len() {
            if j == i || self.objs[j].removed {
                continue;
            }
            let Kind::Shot(o) = &self.objs[j].kind else {
                continue;
            };
            if o.kind != 17 || o.shooter != sp.shooter || o.blast_until.is_some() {
                continue;
            }
            let d = wrap180(o.angle - sp.angle);
            if d < 0.0 {
                if behind.is_none_or(|b| d > b.0) {
                    behind = Some((d, j));
                }
            } else if ahead.is_none_or(|a| d < a.0) {
                ahead = Some((d, j));
            }
        }
        if let Some((d, j)) = behind
            && let Some(s) = self.shot_mut(j)
        {
            s.shift -= (180.0 + d) * 0.03;
        }
        if let Some((d, j)) = ahead
            && let Some(s) = self.shot_mut(j)
        {
            s.shift += (180.0 - d) * 0.03;
        }
    }
}
