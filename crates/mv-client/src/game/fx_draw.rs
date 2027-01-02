//! Показ боя в системе: эффекты выстрелов, вспышки попадания, числа урона, взрывы,
//! звуки. Что видно на тике — решает [`super::fx`]; здесь — перевод в экранные точки и картинки.
//!
//! Слои: эффекты, вспышки и взрывы — перед кораблями, числа урона — перед взрывами.

use super::fx::{Boom, By, Fx, Hidden, KAMIKAZE, Shot};
use super::fx_clock::{DayClock, FlashEntry, FlashLife, FxClock, Lead, Past};
use super::fx_dots::{self, AnimAt, Ctx, Dot};
use super::scene::{Layer, byte_angle};
use super::stage::Pile;
use super::{Game, rgba};
use crate::gfx::{Draw, Gfx, Inst, Pipe};
use crate::weapon_gfx::{HitSet, WeaponLook};
use mv_film::{FRAMES, ShotEffect};
use std::sync::Arc;

/// Способ 5 у `ShowEffect`, поставленный на такте `now`: звуки этого такта уже проиграны, виден он со следующего кадра
/// — оттуда и взрыв со своим звуком.
fn script_ram(ship: u32, now: u32, seed: u32, by: By) -> Boom {
    Boom {
        by,
        ..Boom::kamikaze(ship, now.saturating_add(1), seed ^ ship)
    }
}

/// Перенос из пикселей шаблона в координаты системы.
fn ship_point(
    p: &mv_film::Pose,
    gfx: &crate::assets::ShipGfx,
    size: i32,
    point: (f32, f32),
    factor: f32,
) -> (f32, f32) {
    let width = if gfx.size.0 > 0. { gfx.size.0 } else { 128. };
    let k = size.max(1) as f32 / width * factor;
    let (dx, dy) = ((point.0 - gfx.sme.0) * k, (point.1 - gfx.sme.1) * k);
    let r = byte_angle(p.angle);
    let (c, sn) = (r.cos(), r.sin());
    (p.x + dx * c - dy * sn, p.y + dx * sn + dy * c)
}

/// На столько тактов звук может опоздать, если вид системы только что показался.
pub(super) const FX_LATE: u32 = 3;

/// Отрезок `a`–`b` с запасом `pad` хотя бы задевает экран `w × h`.
fn near_screen((w, h): (f32, f32), a: (f32, f32), b: (f32, f32), pad: f32) -> bool {
    a.0.max(b.0) + pad >= 0.0
        && a.1.max(b.1) + pad >= 0.0
        && a.0.min(b.0) - pad <= w
        && a.1.min(b.1) - pad <= h
}

/// Имя блока `Data.SE.Weapon` для эффекта.
fn block_name(look: ShotEffect) -> String {
    match look {
        ShotEffect::Block(n) => n.to_string(),
        ShotEffect::Nine => "Nine".into(),
        ShotEffect::NoGraph => "NoGraph".into(),
        ShotEffect::Shock => "Shock".into(),
        ShotEffect::PdTurret => "PDTurret".into(),
        ShotEffect::MissileHit => "MissileHit".into(),
        ShotEffect::Aura => "AuraEffect".into(),
    }
}

fn script_block(name: &str) -> &str {
    name.strip_prefix("Weapon.").unwrap_or(name)
}

/// Рисунок `ShowEffect` задаёт только имя: особые блоки — свои, прочие — по числу в имени. У
/// `Weapon.NoGraph` (например, спасательная капсула ExpTC), жара и тарана — только число урона; взрыв ракеты и астероида,
/// волну «Бертора» и сам таран ставит [`Game::show_script_shot`].
fn script_effect(name: &str) -> ShotEffect {
    let block = script_block(name);
    match block {
        "Nine" => ShotEffect::Nine,
        "Shock" => ShotEffect::Shock,
        "PDTurret" => ShotEffect::PdTurret,
        "AuraEffect" => ShotEffect::Aura,
        "MissileHit" | "Asteroid" => ShotEffect::MissileHit,
        _ => {
            let n: String = block.chars().filter(char::is_ascii_digit).collect();
            n.parse().map_or(ShotEffect::NoGraph, ShotEffect::Block)
        }
    }
}

/// Палитра `ShowEffect` — его второй аргумент.
fn script_palette(kind: i32) -> u16 {
    kind.clamp(0, 0xFFFF) as u16
}

/// Набор вспышки `ShowEffect` (11-й аргумент): −1 — обычное правило, 0 — нет, `N` — именно он, но только со снарядом.
fn script_flash(look: ShotEffect, set: i32, seed: u32) -> Option<u8> {
    match set {
        ..0 => super::fx::has_flash(look).then_some(1 + (seed % super::fx::HIT_SETS) as u8),
        0 => None,
        n => super::fx::has_projectile(look).then_some(n.min(255) as u8),
    }
}

fn script_stuck(name: &str, set: i32, killed: bool) -> bool {
    set > 0
        && !killed
        && script_block(name) != "RadialEffect"
        && matches!(
            script_effect(name),
            ShotEffect::NoGraph | ShotEffect::MissileHit | ShotEffect::Block(13)
        )
}

impl Game {
    /// Вид блока выстрела из конфигурации (запоминается).
    fn look_of(&mut self, look: ShotEffect, pal: u16) -> Arc<WeaponLook> {
        // Цвета «звёздочек» `Nine` — палитра блока 8; там только анимации, тогда — запасной цвет.
        let (name, pal) = match look {
            ShotEffect::Nine => ("8".to_string(), 0),
            _ => (block_name(look), pal),
        };
        self.named_look(name, pal)
    }

    /// Звуки выстрела и взрыва эффекта — из его собственного блока, у `Nine` тоже.
    fn sounds_of(&mut self, look: ShotEffect, pal: u16) -> (Option<String>, Option<String>) {
        let l = self.named_look(block_name(look), pal);
        (l.shot.clone(), l.expl.clone())
    }

    fn named_look(&mut self, name: String, pal: u16) -> Arc<WeaponLook> {
        if let Some(l) = self.fx_looks.get(&(name.clone(), pal)) {
            return l.clone();
        }
        let db = self.db.as_ref();
        let mut l = db.map(|d| d.weapon_look(&name, pal)).unwrap_or_default();
        if let Some(d) = l.gai.as_ref().and_then(|p| self.fx_vfs.read(p).ok())
            && let Ok(g) = mv_media::gai::Gai::parse(&d)
        {
            l.frames = g.frames() as u32;
        }
        let l = Arc::new(l);
        if let Some(p) = l.gai.clone() {
            self.want(&format!("fx:{p}"), vec![p]);
        }
        self.fx_looks.insert((name, pal), l.clone());
        l
    }

    /// `film` — поставлен плёнкой суток, иначе скриптом вне её.
    pub(super) fn show_script_shot(&mut self, e: mv_film::ScriptFx, film: bool) {
        let Some(p) = &e.shot else { return };
        let look = script_effect(&e.name);
        let block = script_block(&e.name).to_owned();
        let palette = script_palette(p.kind);
        let blank = look == ShotEffect::MissileHit;
        let art = self.named_look(block.clone(), palette);
        // «Звук» глушит только выстрел; он есть, если у эффекта снаряд или анимация у источника и источник на экране.
        if p.sound
            && (super::fx::has_projectile(look) || look == ShotEffect::Block(13) || blank)
            && self.heard_at(p.from.unwrap_or((e.x, e.y)))
            && let Some(s) = &art.shot
        {
            self.audio.play(s);
        }
        let by = By {
            born: self.fx_tick(),
            own: !film,
        };
        let now = by.born;
        // Волна — от источника, с точкой, где он сейчас. Число урона живёт столько же.
        let mut life = None;
        if block == "RadialEffect" {
            let series = u8::try_from(palette).unwrap_or(0);
            let look = self.named_look(block.clone(), series.into());
            life = Some(super::bertor::wave_life(look.radius));
            (self.fx.waves).push((now as i32, p.from.unwrap_or((e.x, e.y)), series));
        }
        // Взрыв ракеты и астероида: звуки этого такта уже проиграны — со следующего, как [`script_ram`].
        if blank {
            self.fx.blasts.push(super::fx::Blast {
                start: now.saturating_add(1),
                at: (e.x, e.y),
                missile: block == "MissileHit",
                palette,
                clip: art.frames,
                projectile: false,
                takt: 3,
                by,
                script: true,
                lead: Lead::default(),
            });
        }
        if p.death != 0 {
            // У взрыва ракеты гибель цели — сразу.
            let at = now.saturating_add(if blank { 1 } else { super::fx::duration(look) });
            let method = u8::try_from(p.death.saturating_sub(1)).unwrap_or(0);
            if matches!(method, 1..=3) {
                self.fx.item_effect(
                    p.target,
                    (e.x, e.y),
                    at,
                    method,
                    super::fx::has_projectile(look),
                    by,
                );
            } else if let Some(id) = p.target {
                if self.scene.items.iter().any(|i| i.id == id) && matches!(method, 6 | 7) {
                    self.fx.item_effect(
                        Some(id),
                        (e.x, e.y),
                        // Способ 6 — 10 тиков от начала эффекта, способ 7 — сразу.
                        now,
                        method,
                        false,
                        by,
                    );
                } else {
                    let mut hide = |at, fade| {
                        self.fx.script_hidden.push(Hidden {
                            ship: id,
                            at,
                            fade,
                            by,
                        });
                    };
                    match method {
                        // Способ 5 — как таран доминатора.
                        5 => {
                            if self.fx.boom_of(id).is_none() {
                                self.fx.booms.push(script_ram(id, now, self.fx_seed, by));
                            }
                        }
                        7 => hide(now, 0),
                        6 => hide(now, 10),
                        _ => {
                            let big = method == 4
                                || (method == 0
                                    && self
                                        .scene
                                        .ships
                                        .get(&id)
                                        .is_some_and(|(i, _)| i.station || i.size > 128));
                            if self.fx.boom_of(id).is_none() {
                                let mut rng = mv_core::Rng::new(self.fx_seed ^ id);
                                self.fx.booms.push(Boom {
                                    by,
                                    sound: !blank,
                                    block: Some((block, palette)),
                                    ..Boom::new(id, at, big, &mut rng)
                                });
                            }
                        }
                    }
                }
            }
        }
        self.script_shots.push(ScriptShot {
            past: Past::default(),
            by,
            lead: Lead::default(),
            seed: self.now_ms as u32,
            clip: art.frames,
            life,
            e,
        });
    }

    /// Слышен ли звук боя в точке мира: «Звук в космосе» включён, экран системы открыт, точка в видимой части карты.
    fn heard_at(&self, at: (f32, f32)) -> bool {
        let (w, h) = self.frame_px;
        let seen = |v: f32, cam: f32, size: f32| {
            (0.0..=size).contains(&((v.trunc() - cam) * self.zoom + (size / 2.0).floor()))
        };
        crate::screens::settings::live().sound_space
            && self.sky.is_shown()
            && seen(at.0, self.camera.x, w)
            && seen(at.1, self.camera.y, h)
    }

    /// Такт эффектов скрипта `s` при такте суток `today`, без прожитого на паузе.
    fn script_tick(&self, s: &ScriptShot, today: u32) -> u32 {
        match s.past.elapsed() {
            0 => self.fx_t(s.by.born, today),
            old => old.saturating_add(today),
        }
    }

    /// Сцене идут `n` тактов, а плёнка стоит. Пауза повтора посреди записи — начатые эффекты идут
    /// дальше: записи ещё нет в хвосте, поэтому по одному такту за интервал, как у статичного эффекта.
    /// Пауза партии держит и снаряды плёнки, идут только эффекты, которые скрипт поставил вне её.
    pub(super) fn fx_idle(&mut self, n: u32) {
        if n == 0 {
            return;
        }
        let (t, replay) = (self.fx_tick(), self.replay.is_some());
        self.fx.idle(t, n, replay);
        if replay {
            self.traces.idle(t, n);
        }
        for tail in &mut self.fx_tail {
            tail.idle(n);
        }
        let mut shots = std::mem::take(&mut self.script_shots);
        for s in shots.iter_mut().filter(|s| replay || s.by.own) {
            let at = self.script_tick(s, t);
            s.lead.add(at, n);
        }
        self.script_shots = shots;
    }

    fn draw_script_shots(&mut self, gfx: &mut Gfx, pile: &mut Pile, numbers: &mut Vec<Number>) {
        let today = self.fx_tick();
        for s in std::mem::take(&mut self.script_shots) {
            let e = &s.e;
            let Some(p) = &e.shot else { continue };
            let b = (e.x, e.y);
            let a = p.from.unwrap_or(b);
            let t = self.script_tick(&s, today);
            let clock = self.fx_clock(&s.past);
            let shot = s.shot();
            let over = t >= s.end(&clock);
            if over && !script_stuck(&e.name, p.variant, p.death != 0) {
                continue;
            }
            let age = i64::from(t) - i64::from(s.by.born);
            let look = match shot.look {
                ShotEffect::Nine => self.look_of(shot.look, shot.palette),
                _ => self.named_look(script_block(&e.name).to_owned(), shot.palette),
            };
            pile.part(age);
            if let Some(age) = shot.proj_age(t) {
                self.draw_projectile(gfx, &mut pile.draws, &shot, &look, age, (a, b), &clock);
            }
            self.draw_flash(gfx, &mut pile.draws, &shot, t, (a, b), &clock);
            let shift = if over || s.life.is_some() {
                (shot.damage != 0).then(|| -30.0 - (age + i64::from(s.lead.n())) as f32)
            } else {
                shot.number_shift(t, &clock)
            };
            if let Some(shift) = shift {
                numbers.push(Number {
                    age,
                    rgb: p.rgb.or_else(|| p.target.is_none().then_some([0; 3])),
                    shot,
                    at: b,
                    shift,
                });
            }
            self.script_shots.push(s);
        }
    }

    /// Часы эффектов: прожитое `past`, нынешние сутки и наборы вспышек.
    pub(super) fn fx_clock(&self, past: &Past) -> FxClock {
        FxClock::new(past.clone(), self.day_clock().1, self.fx_flash.clone())
    }

    /// Сколько живут записи вспышек — по картинкам установки, как только все они загружены.
    fn flash_ready(&mut self) {
        if self.fx_flash_real {
            return;
        }
        let sets = self.hit_sets();
        let life = |e: &crate::weapon_gfx::HitEntry, takt: u32| {
            let sheet = &self.sheets.get(&format!("fx:{}", e.path))?;
            let n = if sheet.seq.is_empty() {
                sheet.n
            } else {
                sheet.seq.len() as u32
            };
            Some(FlashEntry {
                skip: e.skip,
                life: e.life.unwrap_or(n * takt),
                ms: sheet.period(50) as f64,
            })
        };
        let all: Option<Vec<FlashLife>> = sets
            .iter()
            .map(|s| {
                let entries: Option<_> = s.entries.iter().map(|e| life(e, s.takt)).collect();
                Some(FlashLife {
                    left: s.left,
                    entries: entries?,
                })
            })
            .collect();
        if let Some(all) = all.filter(|a| !a.is_empty()) {
            self.fx_flash = Arc::new(all);
            self.fx_flash_real = true;
        }
    }

    /// Наборы вспышек (из конфигурации один раз) и заказ их картинок.
    fn hit_sets(&mut self) -> Arc<Vec<HitSet>> {
        if let Some(s) = &self.fx_hits {
            return s.clone();
        }
        let sets = Arc::new(self.db.as_ref().map(|d| d.hit_sets()).unwrap_or_default());
        let paths: Vec<String> = sets
            .iter()
            .flat_map(|s| s.entries.iter().map(|e| e.path.clone()))
            .collect();
        for p in paths {
            self.want(&format!("fx:{p}"), vec![p]);
        }
        let expl = [
            "Bm.Weapon.Expl0",
            "Bm.Weapon.Expl1",
            "Bm.Weapon.Kamikaze",
            "Bm.Asteroid.Des",
            "Bm.Weapon.Bomb",
            "Bm.Weapon.MissileHit_normal",
        ];
        for k in expl {
            if let Some(p) = self.db.as_ref().and_then(|d| d.key_path(k)) {
                self.want(&format!("fx:{k}"), vec![p]);
            }
        }
        self.fx_hits = Some(sets.clone());
        sets
    }

    /// Новый день: эффекты по событиям плёнки; картинки — заказать сразу.
    pub(super) fn build_fx(&mut self) {
        // Вход, смена карты и повторы начинают свой показ. На обычной
        // границе суток вызывающий код возвращает ещё живой хвост.
        self.fx_tail.clear();
        self.script_shots.clear();
        self.static_fx.clear();
        self.traces.clear();
        self.remember_poses();
        let Some(film) = self.film.as_ref() else {
            self.fx = Fx::default();
            return;
        };
        let clips: std::collections::BTreeMap<_, _> = Fx::looks_of(film)
            .into_iter()
            .map(|(l, p)| ((l, p), self.named_look(block_name(l), p).frames))
            .collect();
        let Some(film) = self.film.as_ref() else {
            return;
        };
        let scene = &self.scene;
        let big = |id: u32| {
            scene
                .ships
                .get(&id)
                .is_some_and(|(i, _)| i.station || i.size > 128)
        };
        let clip = |l, p| clips.get(&(l, p)).copied().unwrap_or(0);
        self.fx = Fx::with_clips(film, self.fx_seed, &big, &clip);
        // Станции со своими картинками перехода: прозрачность телепорта не меняется.
        let trans = &self.scene.trans;
        self.fx.with_pictures(&|id| trans.contains_key(&id));
        self.fx.me_fight = self.me.as_ref().is_some_and(|m| film.fight_with(m.ship));
        // Выстрелы по своему кораблю — в журнал:
        // стрелок, его место в сцене и урон — чтобы следующий такой случай разобрать по журналу.
        if let Some(me) = self.me.as_ref().map(|m| m.ship) {
            let mut lines = Vec::new();
            for ev in &film.events {
                if let mv_film::EventKind::Shot {
                    from,
                    to,
                    to_kind: mv_film::TO_SHIP,
                    effect,
                    damage,
                    killed,
                    ..
                } = ev.kind
                    && to == me
                    && from != me
                {
                    let who = self.scene.ships.get(&from).map_or_else(
                        || "нет в сцене".to_string(),
                        |(i, _)| format!("«{}», владелец {}", i.name, i.owner),
                    );
                    lines.push(format!(
                        "по мне выстрел: день {}, кадр {}, стрелок {from} ({who}), {effect:?}, урон {damage}{}",
                        film.day,
                        ev.frame,
                        if killed { ", гибель" } else { "" }
                    ));
                }
            }
            for l in lines.iter().take(20) {
                eprintln!("{l}");
                self.log_line(l);
            }
        }
        self.fx_heard = None;
        let looks: Vec<(ShotEffect, u16)> =
            self.fx.shots.iter().map(|s| (s.look, s.palette)).collect();
        for (index, (l, p)) in looks.into_iter().enumerate() {
            let look = self.look_of(l, p);
            let s = &self.fx.shots[index];
            if let ShotEffect::Block(n @ (1 | 6)) = l
                && let Some((a, b)) = self.shot_ends(s, s.start.min(u32::from(FRAMES - 1)) as u16)
            {
                let cx = Ctx {
                    age: 0,
                    l: (a.0 - b.0).hypot(a.1 - b.1),
                    pal: &look.colors,
                    seed: s.seed,
                };
                // У этих двух видов цель движется и в пропущенных между кадрами тактах.
                let mut distances = [cx.l.max(1.); 60];
                for age in 1..distances.len() {
                    let frame = (s.start + age as u32).min(u32::from(FRAMES - 1)) as u16;
                    distances[age] = self
                        .shot_ends(s, frame)
                        .map_or(distances[age - 1], |(a, b)| {
                            (a.0 - b.0).hypot(a.1 - b.1).max(1.)
                        });
                }
                *self.traces.add(index, s.start, n == 6, &cx) = distances;
            }
        }
        // Загрузить анимации до первого срабатывания, не блокируя отрисовку.
        for i in 0..self.fx.waves.len() {
            self.named_look("RadialEffect".into(), self.fx.waves[i].2.into());
        }
        for i in 0..self.fx.auras.len() {
            self.named_look("AuraEffect".into(), self.fx.auras[i].2.into());
        }
        self.hit_sets();
    }

    /// Ворота гиперперехода новых суток: `carry` — итог суток, открытые ворота прошлых суток
    /// той же звезды закрываются; иначе (вход в игру, запись истории) — только ворота плёнки. Звезда сменилась —
    /// прошлых ворот нет.
    pub(super) fn gates_day(&mut self, carry: bool) {
        let prev = std::mem::take(&mut self.gates);
        let Some(film) = self.film.as_ref() else {
            return;
        };
        let mut gates: Vec<super::fx::Gate> = if carry {
            prev.iter()
                .filter(|g| !g.closing && g.star == film.star)
                .map(super::fx::Gate::closed_next_day)
                .collect()
        } else {
            Vec::new()
        };
        let scene = &self.scene;
        let size = |id: u32| {
            scene
                .ships
                .get(&id)
                .map_or(56, |(i, _)| i.size.max(1) as u32)
        };
        let stars = &self.stars;
        let name = |s: u32| stars.iter().find(|x| x.id == s).map(|x| x.name.clone());
        gates.extend(super::fx::gates_of(film, &size, &name));
        self.gates = gates;
        if !self.gates.is_empty()
            && let Some(p) = self.db.as_ref().and_then(|d| d.key_path("Bm.Gate2.00"))
        {
            self.want("fx:Bm.Gate2.00", vec![p]);
        }
        if self.gates.iter().any(|g| g.effect)
            && let Some(p) = self
                .db
                .as_ref()
                .and_then(|d| d.key_path("Bm.Gate2.GateEffect"))
        {
            self.want("fx:Bm.Gate2.GateEffect", vec![p]);
        }
    }

    /// Вход в партию между сутками: ворота сейва, а у партии сервера — последних разосланных суток этой
    /// звезды — стоят открытыми с подписью и закроются на следующих сутках.
    pub(super) fn gates_enter(&mut self, saved: &[mv_proto::GateInfo]) {
        let Some(star) = self.star.as_ref().map(|s| s.id) else {
            return;
        };
        let t = self.tick();
        self.gates = if saved.is_empty() {
            let last = (self.hist.back())
                .filter(|(_, f, _)| f.star == star && f.day.checked_add(1) == Some(self.day));
            last.map_or(vec![], |(view, film, _)| {
                let size = |id: u32| {
                    (view.ships.iter())
                        .find(|s| s.id == id)
                        .map_or(56, |s| s.size.max(1) as u32)
                };
                let name = |s: u32| (self.stars.iter().find(|x| x.id == s)).map(|x| x.name.clone());
                super::fx::gates_of(film, &size, &name)
                    .iter()
                    .map(|g| g.reopened(t))
                    .collect()
            })
        } else {
            saved
                .iter()
                .map(|g| super::fx::Gate::saved(g, star, t))
                .collect()
        };
        if !self.gates.is_empty()
            && let Some(p) = self.db.as_ref().and_then(|d| d.key_path("Bm.Gate2.00"))
        {
            self.want("fx:Bm.Gate2.00", vec![p]);
        }
    }

    /// Экран системы открыт заново между сутками: ворота — открытыми с кадра 0, закрывшихся и эффекта
    /// похитителя нет.
    pub(super) fn gates_reopen(&mut self) {
        if self.playing() || self.replay.is_some() {
            return;
        }
        let t = self.tick();
        self.gates.retain(|g| !g.closing);
        for g in &mut self.gates {
            *g = g.reopened(t);
        }
    }

    /// Ворота на такте плёнки: квадрат `side` по курсу, кадр `Bm.Gate2.00`; подпись звезды — белым под воротами, пока
    /// они открыты.
    /// `star` — звезда на экране (на время рисования системы она вынута из `self.star`).
    pub(super) fn draw_gates(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>, star: u32) {
        if self.gates.is_empty() {
            return;
        }
        let Some((tex, sh)) = self.art_tex("fx:Bm.Gate2.00") else {
            return;
        };
        // Эффект похитителя (глубина 97 — поверх ворот), тот же квадрат и поворот.
        let fx = self.art_tex("fx:Bm.Gate2.GateEffect");
        let t = self.tick();
        let z = self.zoom.max(0.12);
        for g in self.gates.clone() {
            let t = self.fx_t(g.start, t);
            let Some(f) = g.frame(t).filter(|_| g.star == star) else {
                continue;
            };
            let (x, y) = self.to_screen(gfx, g.at.0, g.at.1);
            let half = g.side / 2.0 * z;
            out.push(Draw {
                tex,
                pipe: Pipe::Sprite,
                inst: Inst {
                    center: [x, y],
                    half: [half, half],
                    rot: byte_angle(g.angle),
                    color: [1.0; 4],
                    extra: [0.0; 4],
                    uv: sh.uv(f),
                },
            });
            if let (Some(k), Some((etex, esh))) = (g.effect_frame(t), fx.as_ref()) {
                out.push(Draw {
                    tex: *etex,
                    pipe: Pipe::Sprite,
                    inst: Inst {
                        center: [x, y],
                        half: [half, half],
                        rot: byte_angle(g.angle),
                        color: [1.0; 4],
                        extra: [0.0; 4],
                        uv: esh.uv(k),
                    },
                });
            }
            if g.open(t)
                && let Some(l) = &g.label
            {
                self.label(
                    gfx,
                    out,
                    l,
                    13,
                    x,
                    y + half + 10.0,
                    rgba(1.0, 1.0, 1.0, 1.0),
                    true,
                );
            }
        }
    }

    /// Положение корабля в кадре; после конца дорожки (погиб, сел) — последнее.
    /// Нет дорожки в плёнке дня (станции её не получают — они не движутся) — последнее известное положение.
    pub(super) fn pose_any(&self, id: u32, frame: u16) -> Option<mv_film::Pose> {
        let track = self
            .film
            .as_ref()
            .and_then(|f| f.ships.iter().find(|t| t.id == id));
        match track {
            // Растянутая плёнка: в текущем кадре — между кадрами, как и сам корабль.
            Some(t) => match self.frame_f().filter(|f| f.floor() as u16 == frame) {
                Some(f) => super::flow_film::track_at(t, f),
                None => t.at(frame.clamp(t.from, t.to)),
            },
            None => self.known_pos.get(&id).copied(),
        }
    }

    /// Запомнить последние положения кораблей и станций плёнки (для [`Game::pose_any`] и рисования станций).
    pub(super) fn remember_poses(&mut self) {
        let Some(f) = self.film.as_ref() else { return };
        for t in &f.ships {
            if let Some(p) = t.at(t.to) {
                self.known_pos.insert(t.id, p);
            }
        }
    }

    /// Камера — на цель первого выстрела дня, слежение за кораблём выключено (снимки боя без рук).
    pub fn focus_fight(&mut self) {
        // Цель первого выстрела с рисунком, иначе — любого (удар астероида, `Nine`), у которого
        // нашлись концы.
        let ends = |s: &&Shot| {
            let frame = s.start.min(u32::from(FRAMES - 1)) as u16;
            self.shot_ends(s, frame).map(|(_, b)| b)
        };
        let at = (self.fx.shots.iter())
            .filter(|s| matches!(s.look, ShotEffect::Block(_)))
            .find_map(|s| ends(&s))
            .or_else(|| self.fx.shots.iter().find_map(|s| ends(&s)));
        // Выстрелов нет — первая ракета дня в начале полёта.
        let at = at.or_else(|| {
            let m = self.film.as_ref()?.missiles.first()?;
            m.keys.first().map(|k| (k.x, k.y))
        });
        if let Some((x, y)) = at {
            self.camera.set(x.trunc(), y.trunc());
            self.follow = false;
        }
    }

    /// Погибший корабль стоит на месте гибели, пока не растает во взрыве: его дорожка в плёнке уже кончилась.
    /// Станций, которых нет в плёнке дня, — в последнем известном месте.
    pub(super) fn add_dying(&self, ships: &mut Vec<mv_film::Pose>) {
        // После превращения Террон уже в гипере. Не возвращать босса на
        // последнее известное место поверх гаснущей картинки.
        let hidden = self.terron_hidden();
        for (id, (info, _)) in &self.scene.ships {
            if info.station
                && Some(*id) != hidden
                && !ships.iter().any(|p| p.id == *id)
                && let Some(p) = self.known_pos.get(id)
            {
                ships.push(*p);
            }
        }
        let (tick, frame) = (self.fx_tick(), self.frame());
        for b in &self.fx.booms {
            if !b.gone(self.fx_t(b.start, tick))
                && !ships.iter().any(|p| p.id == b.ship)
                && let Some(p) = self.pose_any(b.ship, frame)
            {
                ships.push(p);
            }
        }
    }

    /// Концы эффекта в мире: оружейная точка стрелка и точка на корпусе цели.
    fn shot_ends(&self, s: &Shot, frame: u16) -> Option<((f32, f32), (f32, f32))> {
        let a = self.pose_any(s.from, frame)?;
        let origin = self
            .scene
            .ships
            .get(&s.from)
            .and_then(|(info, art)| {
                let port = art.gfx.geometry.weapon_port(s.seed)?;
                Some(ship_point(&a, &art.gfx, info.size, port, 1.))
            })
            .unwrap_or((a.x, a.y));
        // Цель — астероид или предмет (протокол 7): их точка в кадре, без точки на корпусе.
        match s.to_kind {
            mv_film::TO_MISSILE => {
                // После перехвата дорожка кончается, вспышка ещё видна.
                let path = self.film.as_ref()?.missiles.iter().find(|m| m.id == s.to)?;
                let pos = path.at(frame.min(path.keys.last()?.frame))?;
                return Some((origin, (pos.x, pos.y)));
            }
            mv_film::TO_ASTEROID => {
                let t = self
                    .film
                    .as_ref()?
                    .asteroids
                    .iter()
                    .find(|t| t.id == s.to)?;
                // Сбитый астероид в кадре выстрела уже возродился в другом месте (дорожка скачет): цель — его точка
                // кадром раньше.
                let p = t.at(frame.min(s.start.saturating_sub(1) as u16))?;
                return Some((origin, (p.x, p.y)));
            }
            mv_film::TO_ITEM => {
                let it = self.scene.items.iter().find(|i| i.id == s.to)?;
                return Some((origin, (it.x, it.y)));
            }
            _ => {}
        }
        let b = self.pose_any(s.to, frame)?;
        Some((origin, self.hull_spot(s.to, s.seed, &b)))
    }

    /// Точка на корпусе цели: корабль — по числу эффекта, станция — её середина.
    fn hull_spot(&self, ship: u32, seed: u32, at: &mv_film::Pose) -> (f32, f32) {
        let Some((info, art)) = (self.scene.ships.get(&ship)).filter(|(i, _)| !i.station) else {
            return (at.x, at.y);
        };
        let sg = &art.gfx;
        let (szw, szh) = if sg.size.0 > 0.0 {
            sg.size
        } else {
            (128.0, 128.0)
        };
        let (px, py) = super::fx::hull_point(seed, szw as u32, szh as u32);
        ship_point(
            at,
            sg,
            info.size,
            (px as f32, py as f32),
            sg.geometry.target_size.unwrap_or(0.3),
        )
    }

    /// Где взрыв гибели: в точке цели, у тарана — в точке корпуса таранящего.
    fn boom_spot(&self, bm: &Boom, at: &mv_film::Pose) -> (f32, f32) {
        if bm.expl == KAMIKAZE {
            self.hull_spot(bm.ship, bm.seed, at)
        } else {
            (at.x, at.y)
        }
    }

    /// Слой `Weapon` и всё, что показывает бой на этом кадре: рой перехватчиков, эффекты, вспышки, взрывы, числа урона;
    /// звуки — при постановке. Сверху — то, что поставлено раньше, и у чисел так же.
    pub(super) fn draw_fx(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>, ships: &[mv_film::Pose]) {
        self.flash_ready();
        let t = self.fx_tick();
        self.fx_view(t);
        let mut pile = Pile::default();
        let mut numbers = Vec::new();
        // Рой стоит на сцене с начала суток — раньше всех нынешних выстрелов.
        pile.part(i64::from(t) + 1);
        self.draw_stations(gfx, &mut pile.draws, ships, Layer::OverShips);
        self.draw_auras(gfx, &mut pile, ships);
        self.draw_tail(gfx, &mut pile, &mut numbers, t);
        self.draw_script_shots(gfx, &mut pile, &mut numbers);
        if !(self.fx.shots.is_empty()
            && self.fx.booms.is_empty()
            && self.fx.blasts.is_empty()
            && self.fx.cues.is_empty()
            && self.fx.launches.is_empty()
            && self.fx_tail.is_empty())
        {
            self.draw_day_fx(gfx, &mut pile, &mut numbers, t);
        }
        pile.lay(out);
        let mut order: Vec<_> = numbers.iter().enumerate().collect();
        order.sort_by_key(|(k, n)| (n.age, std::cmp::Reverse(*k)));
        for (_, n) in order {
            self.draw_number(gfx, out, n);
        }
    }

    /// Эффекты плёнки этих суток.
    fn draw_day_fx(&mut self, gfx: &mut Gfx, pile: &mut Pile, numbers: &mut Vec<Number>, t: u32) {
        let age = |born: u32| i64::from(t) - i64::from(born);
        let frame = (t.min(u32::from(FRAMES - 1))) as u16;
        self.fx_sounds(gfx, t, frame);
        let shots = std::mem::take(&mut self.fx.shots);
        self.traces.advance(t);
        let clock = self.fx_clock(&Past::default());
        for (index, s) in shots.iter().enumerate() {
            if s.age(t, &clock).is_none() {
                continue;
            }
            let Some((a, b)) = self.shot_ends(s, frame) else {
                continue;
            };
            pile.part(age(s.start));
            let trace = (TraceSource::Today(index), &clock);
            self.shot_picture(gfx, &mut pile.draws, s, t, (a, b), trace);
            if let Some(shift) = s.number_shift(self.fx_t(s.start, t), &clock) {
                numbers.push(Number {
                    age: age(s.start),
                    shot: s.clone(),
                    at: b,
                    shift,
                    rgb: None,
                });
            }
        }
        self.fx.shots = shots;
        let booms = std::mem::take(&mut self.fx.booms);
        for bm in &booms {
            pile.part(age(bm.by.born));
            self.draw_boom(gfx, &mut pile.draws, bm, t);
        }
        self.fx.booms = booms;
        // Взрывы в точке разрушения. Такт зависит от вида цели и причины гибели.
        for b in &self.fx.blasts {
            pile.part(age(b.by.born));
            self.blast_at(gfx, &mut pile.draws, b, self.fx_t(b.start, t));
        }
    }

    /// Снаряд: точки рамки «вдоль выстрела» и анимация `.gai` вида, если она есть.
    #[allow(clippy::too_many_arguments)]
    fn draw_projectile(
        &mut self,
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        s: &Shot,
        look: &WeaponLook,
        age: u32,
        (a, b): ((f32, f32), (f32, f32)),
        clock: &FxClock,
    ) {
        let length = (b.0 - a.0).hypot(b.1 - a.1);
        let l = length.max(1.0);
        let dir = if length > 0.0 {
            ((b.0 - a.0) / length, (b.1 - a.1) / length)
        } else {
            (0.0, 1.0)
        };
        let mut cx = Ctx {
            age,
            l,
            pal: &look.colors,
            seed: s.seed,
        };
        let mut dots: Vec<Dot> = Vec::new();
        // Шок и «аура»: без точек, только анимация у цели — как у
        // вида 66.
        let (n, shock) = match s.look {
            ShotEffect::Block(n) => (n, false),
            ShotEffect::Shock | ShotEffect::Aura => (16, true),
            ShotEffect::PdTurret => {
                if let Some((from, to)) =
                    self.shot_ends(s, s.start.min(u32::from(FRAMES - 1)) as u16)
                {
                    cx.l = (to.0 - from.0).hypot(to.1 - from.1).max(1.);
                }
                fx_dots::pd_turret(&cx, l / cx.l, &mut dots);
                self.put_dots(gfx, out, &dots, a, dir, self.zoom);
                return;
            }
            ShotEffect::Nine => {
                fx_dots::nine(&cx, &mut dots);
                self.put_dots(gfx, out, &dots, a, dir, self.zoom);
                return;
            }
            ShotEffect::NoGraph | ShotEffect::MissileHit => return,
        };
        if n == 15 && !shock {
            self.draw_ezodafer(gfx, out, s, look, age, (a, b), dir);
        } else if !shock {
            let lightning = matches!(n, 3 | 14 | 17..);
            if lightning {
                cx.l = length * self.zoom;
            } else if matches!(n, 0 | 2 | 4 | 16)
                && let Some((from, to)) =
                    self.shot_ends(s, s.start.min(u32::from(FRAMES - 1)) as u16)
            {
                cx.l = (to.0 - from.0).hypot(to.1 - from.1).max(1.0);
            }
            fx_dots::dots(n, &cx, dir, &mut dots);
            if !lightning && cx.l != l {
                fx_dots::scale_particles(n, l / cx.l, &mut dots);
            }
            let pixels = if lightning { 1.0 } else { self.zoom };
            self.put_dots(gfx, out, &dots, a, dir, pixels);
        }
        let (Some(at), Some(path)) = (fx_dots::anim(n, age, l, look.frames), look.gai.as_ref())
        else {
            return;
        };
        let Some(img) = self.art_tex(&format!("fx:{path}")) else {
            return;
        };
        let clock = clock.with(s.lead);
        let ms = (clock.ms(s.start + age) - clock.ms(s.start)) as u64;
        let (pt, f) = match at {
            AnimAt::Along(y) => (
                (a.0 + dir.0 * y, a.1 + dir.1 * y),
                img.1.frame_at(0, ms, 50),
            ),
            AnimAt::Target(f) => (b, f),
            AnimAt::Source(f) => (a, f),
        };
        let sp = self.to_screen(gfx, pt.0, pt.1);
        self.blit_at(gfx, out, &img, f, sp, 1.0);
    }

    /// Вид 65: частицы выстрела живут между кадрами, а за экраном не считаются вовсе.
    #[allow(clippy::too_many_arguments)]
    fn draw_ezodafer(
        &mut self,
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        s: &Shot,
        look: &WeaponLook,
        age: u32,
        (a, b): ((f32, f32), (f32, f32)),
        dir: (f32, f32),
    ) {
        /// Дальше от отрезка искры не разлетаются, единиц карты.
        const SPREAD: f32 = 300.0;
        /// Состояние выстрела, который столько не рисовали, не нужно, мс.
        const KEEP: u64 = 10_000;
        let (from, to) = (self.to_screen(gfx, a.0, a.1), self.to_screen(gfx, b.0, b.1));
        if !near_screen(gfx.size(), from, to, SPREAD * self.zoom) {
            return;
        }
        let length = |(a, b): ((f32, f32), (f32, f32))| (b.0 - a.0).hypot(b.1 - a.1).max(1.0);
        let start = self
            .shot_ends(s, s.start.min(u32::from(FRAMES - 1)) as u16)
            .unwrap_or((a, b));
        let cx = Ctx {
            age,
            l: length(start),
            pal: &look.colors,
            seed: s.seed,
        };
        let (key, now) = ((s.seed, s.from, s.to), self.now_ms);
        if !self.ezos.contains_key(&key) {
            self.ezos.retain(|_, e| now.saturating_sub(e.1) < KEEP);
        }
        let e = (self.ezos.entry(key))
            .or_insert_with(|| (super::fx_particles::Ezodafer::new(&cx), now));
        e.1 = now;
        e.0.advance(&cx);
        let mut dots = Vec::new();
        e.0.draw(length((a, b)), &mut dots);
        self.put_dots(gfx, out, &dots, a, dir, self.zoom);
    }

    /// Точки рамки в экранные квадраты: `y` — вдоль `dir` от `o`, `x` — поперёк; размер точки — пиксели экрана.
    fn put_dots(
        &self,
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        dots: &[Dot],
        o: (f32, f32),
        dir: (f32, f32),
        z: f32,
    ) {
        let (w, h) = gfx.size();
        let (ox, oy) = self.to_screen(gfx, o.0, o.1);
        let perp = (-dir.1, dir.0);
        for d in dots {
            let x = ox + (dir.0 * d.y + perp.0 * d.x) * z + d.screen_dx;
            let y = oy + (dir.1 * d.y + perp.1 * d.x) * z + d.screen_dy;
            if x < -4.0 || y < -4.0 || x > w + 4.0 || y > h + 4.0 {
                continue;
            }
            let half = (d.s * z).max(1.0) / 2.0;
            out.push(Draw {
                tex: gfx.white,
                pipe: Pipe::Sprite,
                inst: Inst {
                    center: [x, y],
                    half: [half, half],
                    rot: 0.0,
                    color: d.c,
                    extra: [0.0; 4],
                    uv: [0.0, 0.0, 1.0, 1.0],
                },
            });
        }
    }

    /// Вспышка попадания: записи набора у цели и у источника, каждая со своей задержкой и сдвигом;
    /// анимация — по задержкам кадров `.gai` в мс, один раз; `t` — такт эффекта по часам `clock`.
    fn draw_flash(
        &mut self,
        gfx: &Gfx,
        out: &mut Vec<Draw>,
        s: &Shot,
        t: u32,
        (a, b): ((f32, f32), (f32, f32)),
        clock: &FxClock,
    ) {
        let Some(v) = s.hit else { return };
        let sets = self.hit_sets();
        let Some(set) = sets.get(usize::from(v).saturating_sub(1)) else {
            return;
        };
        let start = s.flash_start(set.left);
        let t = t + s.lead.n();
        let clock = clock.with(s.lead);
        for e in &set.entries {
            let Some(te) = t.checked_sub(start + e.skip) else {
                continue;
            };
            let Some(img) = self.art_tex(&format!("fx:{}", e.path)) else {
                continue;
            };
            let sh = &img.1;
            let n = if sh.seq.is_empty() {
                sh.n
            } else {
                sh.seq.len() as u32
            };
            if te >= e.life.unwrap_or(n * set.takt) {
                continue;
            }
            let ms = (clock.ms(t) - clock.ms(start + e.skip)) as u64;
            let Some(f) = sh.frame_once(ms) else {
                continue;
            };
            let tf = te as f32;
            let r = e.start + e.speed * tf + e.accel * tf * (tf - 1.0).max(0.0) / 2.0;
            // Направление: `φ = a − 90` — радианы минус 90, то есть
            // `Angle − 116,62°` от «вправо», по часовой (ось `y` вниз).
            let phi = e.angle.to_radians() - 90.0;
            let base = if e.at_source { a } else { b };
            let p = (base.0 + r * phi.cos(), base.1 + r * phi.sin());
            let sp = self.to_screen(gfx, p.0, p.1);
            self.blit_at(gfx, out, &img, f, sp, 1.0);
        }
    }

    /// Взрыв гибели: `Expl0` или `Expl1` в родном размере, у большого корабля — ещё четыре `Expl0` вокруг.
    fn draw_boom(&mut self, gfx: &Gfx, out: &mut Vec<Draw>, bm: &Boom, t: u32) {
        let Some(f) = bm.frame(self.fx_t(bm.start, t)) else {
            return;
        };
        let frame = (t.min(u32::from(FRAMES - 1))) as u16;
        let Some(p) = self.pose_any(bm.ship, frame) else {
            return;
        };
        self.boom_at(gfx, out, bm, f, self.boom_spot(bm, &p));
    }

    fn boom_at(&self, gfx: &Gfx, out: &mut Vec<Draw>, bm: &Boom, f: u32, at: (f32, f32)) {
        let key = match bm.expl {
            0 => "fx:Bm.Weapon.Expl0",
            KAMIKAZE => "fx:Bm.Weapon.Kamikaze",
            _ => "fx:Bm.Weapon.Expl1",
        };
        let Some(img) = self.art_tex(key) else { return };
        let z = self.zoom;
        let c = self.to_screen(gfx, at.0, at.1);
        self.blit_at(gfx, out, &img, f, c, 1.0);
        for (dx, dy) in &bm.extra {
            self.blit_at(gfx, out, &img, f, (c.0 + dx * z, c.1 + dy * z), 1.0);
        }
    }

    /// Статичные эффекты — `ShowStaticEffect`, телепорт, похищение: кадры
    /// последовательности `Effect.<имя>` поровну на тактах сцены ([`super::fx::StaticAnim`]); кончилась — снимается.
    pub(super) fn draw_static_fx(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let list = std::mem::take(&mut self.static_fx);
        let speed = crate::screens::settings::live().film_speed.clamp(0, 2) as usize;
        let q = [18.0, 14.0, 10.0][speed];
        let step = self.scene_step;
        let replay = self.replay.is_some();
        let over = step.new_day || self.tick() >= u32::from(FRAMES - 1);
        let mut keep = Vec::new();
        for mut e in list {
            // Поставлен в этом кадре — первый такт; картинка ещё грузится — ждёт.
            let fresh = e.frame == self.sky.frame;
            let Some(img) = self.art_tex(&e.key) else {
                keep.push(e);
                continue;
            };
            let n = if img.1.seq.is_empty() {
                img.1.n
            } else {
                img.1.seq.len() as u32
            };
            if !fresh {
                let film = e.anim.steps(step.film, step.idle, replay);
                e.anim
                    .advance(n, q, (film, step.rest, step.ms as f64), over);
            }
            let f = (e.anim.frame(n, q)).map(|k| {
                img.1
                    .seq
                    .get(k as usize)
                    .map_or(k, |s| s.0.min(img.1.n - 1))
            });
            if let Some(f) = f {
                let c = self.to_screen(gfx, e.at.0, e.at.1);
                self.blit_at(gfx, out, &img, f, c, 1.0);
                keep.push(e);
            }
        }
        self.static_fx = keep;
    }

    fn blast_at(&self, gfx: &Gfx, out: &mut Vec<Draw>, b: &super::fx::Blast, t: u32) {
        let Some(f) = b.frame(t) else { return };
        let img = if b.missile {
            let look = self.fx_looks.get(&("MissileHit".into(), b.palette));
            look.and_then(|l| l.gai.as_ref())
                .and_then(|p| self.art_tex(&format!("fx:{p}")))
                .or_else(|| self.art_tex("fx:Bm.Weapon.MissileHit_normal"))
        } else {
            self.art_tex(if b.takt == 1 {
                "fx:Bm.Weapon.Bomb"
            } else {
                "fx:Bm.Asteroid.Des"
            })
        };
        if let Some(img) = img {
            let c = self.to_screen(gfx, b.at.0, b.at.1);
            self.blit_at(gfx, out, &img, f, c, 1.);
        }
    }

    /// Ракеты и торпеды в полёте: картинка `Missile.w<вид − 49>` — `DATA\Missile\
    /// 0N.hai` (53 — 00, 64 — 01, 67 — 02), квадрат 32×32 с центром поворота (16, 16), повёрнутый по курсу; анимация
    /// по кругу, кадр раз в 3 тика. Следа нет. Первая по списку — сверху.
    pub(super) fn draw_missiles(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let Some(film) = self.film.as_ref() else {
            return;
        };
        let (frame, tick) = (self.frame(), self.tick());
        let ff = self.frame_f();
        let poses: Vec<_> = film
            .missiles
            .iter()
            .rev()
            .filter_map(|m| {
                match ff {
                    Some(f) => super::flow_film::missile_at(m, f),
                    None => m.at(frame),
                }
                .map(|p| (m.kind, m.graph_code().to_owned(), p))
            })
            .collect();
        for (kind, code, p) in poses {
            let key = format!("mis:{code}");
            self.art_visits.touch(&key);
            if !self.tex.contains_key(&key) && !self.pending.contains(&key) {
                let n = super::missile_sprite(kind);
                let graph = format!("Missile.w{code}");
                let mut paths = Vec::new();
                if let Some(path) = self.db.as_ref().and_then(|db| {
                    db.image_path(&graph)
                        .or_else(|| db.key_path(&format!("Bm.{graph}")))
                }) {
                    paths.push(path);
                }
                paths.push(format!("DATA/Missile/{n:02}.hai"));
                self.want(&key, paths);
            }
            let Some((tex, sh)) = self.art_tex(&key) else {
                continue;
            };
            let (x, y) = self.to_screen(gfx, p.x, p.y);
            let half = super::MISSILE_HALF * self.zoom * self.missile_scale(&code);
            out.push(Draw {
                tex,
                pipe: Pipe::Sprite,
                inst: Inst {
                    center: [x, y],
                    half: [half, half],
                    rot: byte_angle(p.angle),
                    color: [1.0; 4],
                    extra: [0.0; 4],
                    uv: sh.uv((tick / 3) % sh.n.max(1)),
                },
            });
        }
    }

    fn draw_number(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>, n: &Number) {
        let (s, shift) = (&n.shot, n.shift);
        let side = (s.side).unwrap_or(if s.damage < 0 { s.from } else { s.to });
        let hull = self.scene.ships.get(&side);
        let color = match n
            .rgb
            .or_else(|| hull.map(|(i, _)| super::fx::number_color(i)))
        {
            _ if s.red => rgba(1.0, 0.0, 0.0, 1.0),
            _ if s.heat => rgba(1.0, 1.0, 1.0, 1.0),
            Some([r, g, b]) => rgba(
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
                1.0,
            ),
            None => rgba(1.0, 0.0, 1.0, 1.0),
        };
        let (x, y) = self.to_screen(gfx, n.at.0, n.at.1);
        let text = s.number_text();
        self.label(gfx, out, &text, 13, x + shift, y + shift, color, false);
    }

    /// Вид системы на прошлом кадре не рисовался (карта галактики, экран планеты): звуки суток, прошедшие без него, не
    /// звучат разом. Несколько тактов — обычный шаг, их звук ещё к месту.
    pub(super) fn fx_view(&mut self, t: u32) {
        self.fx_missed = self.fx_seen + 1 < self.frame_no;
        self.fx_seen = self.frame_no;
        let from = self.fx_heard.map_or(0, |h| h + 1);
        if self.fx_missed && t > from + FX_LATE {
            self.fx_heard = Some(t - 1);
        }
    }

    /// Звуки: выстрел — при постановке эффекта, если помечен «со звуком» и стрелок на экране; взрыв — при
    /// начале взрыва гибели; гипер и подбор — у ворот и предмета. Каждый — один раз.
    fn fx_sounds(&mut self, gfx: &Gfx, t: u32, frame: u16) {
        if self.arrival_behind_panel() {
            return;
        }
        // Такты, звуки которых ещё не играли; часы стоят (`from > t`) — только прожитое на паузе.
        let from = self.fx_heard.map_or(0, |h| h + 1);
        let idle = self.fx.unheard_idle() || self.fx_tail.iter().any(Tail::unheard_idle);
        if from > t && !idle {
            return;
        }
        let from = from.min(t + 1);
        self.fx_heard = self.fx_heard.max(Some(t));
        if crate::screens::settings::live().sound_space {
            self.play_fx_sounds(gfx, from, t, frame);
        }
        if idle {
            self.fx.heard();
            self.fx_tail.iter_mut().for_each(Tail::heard);
        }
    }

    fn play_fx_sounds(&mut self, gfx: &Gfx, from: u32, t: u32, frame: u16) {
        let (w, h) = gfx.size();
        let in_view = |game: &Self, at: (f32, f32)| {
            let (x, y) = game.to_screen(gfx, at.0, at.1);
            (0.0..=w).contains(&x) && (0.0..=h).contains(&y)
        };
        let mut play: Vec<String> = Vec::new();
        // Звук жара приходит через cues. Взрыв при гибели обрабатывается ниже.
        let shots: Vec<Shot> = self
            .fx
            .shots
            .iter()
            .filter(|s| (from..=t).contains(&s.start) && s.sound)
            .cloned()
            .collect();
        for s in shots {
            let Some(p) = self.pose_any(s.from, frame) else {
                continue;
            };
            let (x, y) = self.to_screen(gfx, p.x, p.y);
            if (0.0..=w).contains(&x)
                && (0.0..=h).contains(&y)
                && let Some(snd) = self.sounds_of(s.look, s.palette).0
            {
                play.push(snd);
            }
        }
        let booms: Vec<_> = self
            .fx
            .booms
            .iter()
            .filter(|b| {
                b.sound
                    && b.lead.rings(b.start, from, t)
                    && self
                        .pose_any(b.ship, frame)
                        .is_some_and(|p| in_view(self, (p.x, p.y)))
            })
            .map(|b| (b.ship, b.expl == KAMIKAZE, b.block.clone()))
            .collect();
        for (ship, rammed, block) in booms {
            if rammed {
                // Таран: `SoundExpl` блока `Kamikaze`.
                play.extend(self.named_look("Kamikaze".into(), 0).expl.clone());
                continue;
            }
            if let Some((name, pal)) = block {
                play.extend(self.named_look(name, pal).expl.clone());
                continue;
            }
            let killer = self.fx.shots.iter().find(|s| s.to == ship && s.killed);
            let (look, pal) = killer.map_or((ShotEffect::NoGraph, 0), |s| (s.look, s.palette));
            if let Some(snd) = self.sounds_of(look, pal).1 {
                play.push(snd);
            }
        }
        // Снаряд с прошлых суток может долететь уже в новых. Пропускаем
        // ранее проигранное, в том числе сам граничный тик.
        let (mut pending, mut blasts) = (Vec::new(), Vec::new());
        for a in &self.fx_tail {
            let elapsed = a.past.elapsed();
            let (from, t) = (elapsed + from.max(1), elapsed + t);
            for w in &a.booms {
                if w.boom.sound
                    && w.boom.lead.rings(w.boom.start, from, t)
                    && in_view(self, (w.pose.x, w.pose.y))
                {
                    let own = w.boom.block.clone();
                    pending.push(if w.boom.expl == KAMIKAZE {
                        ("Kamikaze".into(), 0)
                    } else {
                        own.unwrap_or_else(|| (block_name(w.weapon.0), w.weapon.1))
                    });
                }
            }
            for b in &a.blasts {
                if b.lead.rings(b.start, from, t) && in_view(self, b.at) {
                    blasts.push((b.sound_block(), b.palette, !b.script));
                }
            }
        }
        for (block, pal) in pending {
            play.extend(self.named_look(block, pal).expl.clone());
        }
        blasts.extend(self.fx.blast_sounds((from, t), |at| in_view(self, at)));
        for (block, pal, shot) in blasts {
            let l = self.named_look(block.into(), pal);
            play.extend(
                l.shot
                    .clone()
                    .filter(|_| shot)
                    .into_iter()
                    .chain(l.expl.clone()),
            );
        }
        // Пуск ракеты: звук выстрела блока 3 / 14 / 17 на каждой ракете залпа, если она на экране.
        let launches: Vec<_> = self
            .fx
            .launches
            .iter()
            .copied()
            .filter(|(tick, _, _)| (from..=t).contains(tick))
            .collect();
        for (_, (kind, pal), at) in launches {
            let (x, y) = self.to_screen(gfx, at.0, at.1);
            if (0.0..=w).contains(&x)
                && (0.0..=h).contains(&y)
                && let Some(snd) = self
                    .look_of(ShotEffect::Block(kind.saturating_sub(50)), pal)
                    .shot
                    .clone()
            {
                play.push(snd);
            }
        }
        // Гипер и подбор: точка ворот или предмета — в видимой части экрана.
        let cues: Vec<((f32, f32), &'static str)> = self
            .fx
            .cues
            .iter()
            .filter(|c| (from..=t).contains(&c.start))
            .map(|c| (c.at, c.key))
            .collect();
        for (at, key) in cues {
            let (x, y) = self.to_screen(gfx, at.0, at.1);
            let seen = (0.0..=w).contains(&x) && (0.0..=h).contains(&y);
            let (_, ships) = self.poses();
            let me = self.my_pose(&ships).map(|p| (p.x.trunc(), p.y.trunc()));
            self.log_line(&format!(
                "метка плёнки {key}: кадр {frame}, мир {:.0},{:.0}, экран {x:.0},{y:.0}, {}; камера {:.0},{:.0}, \
                 слежение {}, свой корабль {me:?}",
                at.0,
                at.1,
                if seen { "на экране" } else { "за экраном" },
                self.camera.x,
                self.camera.y,
                self.follow
            ));
            if seen && let Some(p) = self.planet_ui.as_ref().and_then(|u| u.res().path(key)) {
                play.push(p);
            }
        }
        for p in play {
            self.audio.play(&p);
        }
    }
}

type Point = (f32, f32);
type Ends = (Point, Point);
#[derive(Clone, Copy)]
enum TraceSource<'a> {
    Today(usize),
    Old(&'a super::fx_particles::Traces, usize, u32),
}

type Hull = (mv_proto::ShipInfo, Arc<super::scene::ShipArt>);
struct Wreck {
    pose: mv_film::Pose,
    /// Точка взрыва ([`Game::boom_spot`]).
    at: Point,
    hull: Option<Hull>,
    boom: Boom,
    weapon: (ShotEffect, u16),
}

/// Оставшиеся эффекты одной звезды. Держим координаты в мире и возраст,
/// не подменяем отслужившие дорожки объектами с теми же ID в новых сутках.
pub(super) struct Tail {
    past: Past,
    shots: Vec<TailShot>,
    booms: Vec<Wreck>,
    blasts: Vec<super::fx::Blast>,
    traces: super::fx_particles::Traces,
}

/// Снаряд летит по шагам плёнки. Вспышка и число урона идут независимо от растяжки
/// и к границе суток могут опережать снаряд на разное число тактов.
struct TailShot {
    index: usize,
    shot: Shot,
    ends: Ends,
    flash: u32,
    number: u32,
}

/// Число урона кадра: сколько тактов назад поставлен его эффект, выстрел, точка цели, сдвиг и свой цвет.
struct Number {
    age: i64,
    shot: Shot,
    at: Point,
    shift: f32,
    rgb: Option<[u8; 3]>,
}

/// Выстрел `ShowEffect` на карте системы: прожитое до нынешних суток, такт постановки, число эффекта, кадров в анимации
/// его палитры и сколько тактов живёт волна.
pub(super) struct ScriptShot {
    past: Past,
    by: By,
    lead: Lead,
    seed: u32,
    clip: u32,
    life: Option<u32>,
    e: mv_film::ScriptFx,
}

impl ScriptShot {
    /// Тик, с которого эффекта и его числа нет.
    pub(super) fn end(&self, c: &FxClock) -> u32 {
        self.life.map_or_else(
            || self.shot().end(c),
            |n| (self.by.born + n).saturating_sub(self.lead.n()),
        )
    }

    fn shot(&self) -> Shot {
        let p = self.e.shot.clone().unwrap_or_default();
        let look = script_effect(&self.e.name);
        Shot {
            start: self.by.born,
            from: 0,
            to: p.target.unwrap_or_default(),
            look,
            palette: script_palette(p.kind),
            clip: self.clip,
            damage: p.damage,
            killed: p.death != 0,
            sound: p.sound,
            seed: self.seed,
            hit: script_flash(look, p.variant, self.seed),
            to_kind: mv_film::TO_SHIP,
            heat: false,
            red: false,
            side: None,
            lead: self.lead,
        }
    }
}

/// Что переходит через границу суток на карте системы: хвост эффектов, выстрелы скрипта, статичные
/// эффекты.
#[derive(Default)]
pub(super) struct Carry {
    tail: Vec<Tail>,
    shots: Vec<ScriptShot>,
    fixed: Vec<super::StaticFx>,
}

impl Tail {
    /// На границе суток сохранить прожитые такты каждой анимации. Звук уже учтён,
    /// поэтому эти такты не входят в интервал новых звуков.
    fn carry_explosions(&mut self, t: u32, tick: f64, stretch: f64) {
        if stretch <= 1. {
            return;
        }
        let carry = |start, lead: &mut Lead| {
            let shown = super::flow_film::anim_tick(start, t, tick, stretch);
            if shown > t {
                lead.add(t, shown - t);
                lead.heard();
            }
        };
        for b in &mut self.blasts {
            carry(b.start, &mut b.lead);
        }
        for w in &mut self.booms {
            carry(w.boom.start, &mut w.boom.lead);
        }
    }

    /// Взрыв корабля в хвосте.
    pub(super) fn has_boom(&self, ship: u32) -> bool {
        self.booms.iter().any(|w| w.boom.ship == ship)
    }

    pub(super) fn victims(
        &self,
        now: u32,
    ) -> impl Iterator<Item = (&mv_film::Pose, Option<(&Hull, f32)>)> {
        let tick = self.past.elapsed().saturating_add(now);
        self.booms.iter().filter_map(move |w| {
            let fade = w.boom.fade(tick);
            if fade <= 0. {
                return None;
            }
            Some((&w.pose, Some((w.hull.as_ref()?, fade))))
        })
    }
    fn prune(&mut self, t: u32, c: &FxClock) -> bool {
        self.shots.retain(|s| s.shot.end(c) > t);
        self.booms.retain(|w| w.boom.end() > t);
        self.blasts.retain(|b| b.end() > t);
        !(self.shots.is_empty() && self.booms.is_empty() && self.blasts.is_empty())
    }

    fn dismiss(&mut self) {
        self.shots.retain(|s| !s.shot.has_projectile());
        self.booms
            .retain(|w| !super::fx::has_projectile(w.weapon.0));
        self.blasts.retain(|b| !b.projectile);
    }

    /// Пауза партии: взрывы, которые скрипт поставил вне плёнки, идут дальше ([`Game::fx_idle`]).
    fn idle(&mut self, n: u32) {
        let t = self.past.elapsed();
        for b in self.booms.iter_mut().filter(|w| w.boom.by.own) {
            b.boom.lead.add(t, n);
        }
        for b in self.blasts.iter_mut().filter(|b| b.by.own) {
            b.lead.add(t, n);
        }
    }

    fn unheard_idle(&self) -> bool {
        self.booms.iter().any(|w| w.boom.lead.fresh()) || self.blasts.iter().any(|b| b.lead.fresh())
    }

    fn heard(&mut self) {
        self.booms.iter_mut().for_each(|w| w.boom.lead.heard());
        self.blasts.iter_mut().for_each(|b| b.lead.heard());
    }
}

impl Game {
    fn shot_picture(
        &mut self,
        gfx: &mut Gfx,
        out: &mut Vec<Draw>,
        s: &Shot,
        t: u32,
        (a, b): Ends,
        (trace, clock): (TraceSource<'_>, &FxClock),
    ) {
        let look = self.look_of(s.look, s.palette);
        if let Some(pa) = s.proj_age(t) {
            if matches!(s.look, ShotEffect::Block(1 | 6)) {
                let mut dots = Vec::new();
                match trace {
                    TraceSource::Today(index) => self.traces.draw(index, pa, &mut dots),
                    TraceSource::Old(traces, index, _) => traces.draw(index, pa, &mut dots),
                }
                let length = (b.0 - a.0).hypot(b.1 - a.1);
                let dir = if length > 0. {
                    ((b.0 - a.0) / length, (b.1 - a.1) / length)
                } else {
                    (0., 1.)
                };
                self.put_dots(gfx, out, &dots, a, dir, self.zoom);
            } else {
                self.draw_projectile(gfx, out, s, &look, pa, (a, b), clock);
            }
        }
        // В растянутой плёнке вспышка нынешних суток идёт обычной скоростью от своего начала.
        let t = match trace {
            TraceSource::Today(_) => {
                let left = s.hit.and_then(|v| clock.left(v)).unwrap_or(0);
                self.fx_t(s.flash_start(left), t)
            }
            TraceSource::Old(_, _, flash) => t.saturating_add(flash),
        };
        self.draw_flash(gfx, out, s, t, (a, b), clock);
    }

    pub(super) fn dismiss_projectiles(&mut self) {
        self.fx.dismiss_projectiles();
        self.script_shots.retain(|s| !s.shot().has_projectile());
        for tail in &mut self.fx_tail {
            tail.dismiss();
        }
    }

    /// Перед новыми сутками: что из эффектов идёт дальше. Был открыт повтор — ничего: в [`Game::fx`] эффекты его записи
    /// ([`Game::replay_drop`]).
    pub(super) fn remaining_fx(&mut self, next: &mv_film::Film) -> Carry {
        let mut c = Carry {
            tail: self.remaining_tail(next),
            ..Carry::default()
        };
        if self.film.as_ref().is_none_or(|f| f.star != next.star) {
            return c;
        }
        let day = self.day_clock().1;
        let t = self.fx_tick().max(u32::from(FRAMES - 1));
        for mut s in std::mem::take(&mut self.script_shots) {
            let age = self.script_tick(&s, t);
            if s.end(&self.fx_clock(&s.past)) > age {
                // У каждого эффекта скрипта своя история часов.
                s.past
                    .add(&day, if s.past.elapsed() == 0 { age.max(t) } else { t });
                c.shots.push(s);
            }
        }
        c.fixed = std::mem::take(&mut self.static_fx);
        c
    }

    /// Новые сутки построены ([`Game::build_fx`]) — перешедшее на место.
    pub(super) fn restore_fx(&mut self, c: Carry) {
        self.fx_tail = c.tail;
        self.script_shots = c.shots;
        self.static_fx = c.fixed;
    }

    fn remaining_tail(&mut self, next: &mv_film::Film) -> Vec<Tail> {
        if !self
            .film
            .as_ref()
            .is_some_and(|f| f.star == next.star && f.day.checked_add(1) == Some(next.day))
        {
            return vec![];
        }
        let day: DayClock = self.day_clock().1;
        let t = self.fx_tick().max(u32::from(FRAMES - 1));
        let mut old = std::mem::take(&mut self.fx_tail);
        old.retain_mut(|a| {
            let alive = a.prune(a.past.elapsed().saturating_add(t), &self.fx_clock(&a.past));
            if alive {
                a.past.add(&day, t);
            }
            alive
        });
        let clock = self.fx_clock(&Past::default());
        if self.fx.end(&clock) <= t {
            return old;
        }
        let shots = self
            .fx
            .shots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.end(&clock) > t)
            .filter_map(|(index, s)| {
                let left = s.hit.and_then(|v| clock.left(v)).unwrap_or(0);
                Some(TailShot {
                    index,
                    shot: s.clone(),
                    ends: self.shot_ends(s, FRAMES - 1)?,
                    flash: self.fx_t(s.flash_start(left), t).saturating_sub(t),
                    number: self.fx_t(s.start, t).saturating_sub(t),
                })
            })
            .collect();
        let booms = self
            .fx
            .booms
            .iter()
            .filter_map(|bm| {
                let pos = self.pose_any(bm.ship, FRAMES - 1)?;
                let weapon = self
                    .fx
                    .shots
                    .iter()
                    .find(|s| s.killed && s.to_kind == mv_film::TO_SHIP && s.to == bm.ship)
                    .map_or((ShotEffect::NoGraph, 0), |s| (s.look, s.palette));
                Some(Wreck {
                    pose: pos,
                    at: self.boom_spot(bm, &pos),
                    hull: self.scene.ships.get(&bm.ship).cloned(),
                    boom: bm.clone(),
                    weapon,
                })
            })
            .collect();
        let mut a = Tail {
            past: Past::default(),
            shots,
            booms,
            blasts: self.fx.blasts.clone(),
            traces: self.traces.clone(),
        };
        a.carry_explosions(t, self.tick_f(), self.stretch_now());
        if a.prune(t, &clock) {
            a.past.add(&day, t);
            old.push(a);
        }
        old
    }

    fn draw_tail(&mut self, gfx: &mut Gfx, pile: &mut Pile, numbers: &mut Vec<Number>, today: u32) {
        if self.fx_tail.is_empty() {
            return;
        }
        let mut tails = std::mem::take(&mut self.fx_tail);
        tails.retain_mut(|a| {
            let t = a.past.elapsed().saturating_add(today);
            let clock = self.fx_clock(&a.past);
            if !a.prune(t, &clock) {
                return false;
            }
            a.traces.advance(t);
            let age = |born: u32| i64::from(t) - i64::from(born);
            for old in &a.shots {
                let (s, ends) = (&old.shot, old.ends);
                pile.part(age(s.start));
                let trace = (TraceSource::Old(&a.traces, old.index, old.flash), &clock);
                self.shot_picture(gfx, &mut pile.draws, s, t, ends, trace);
                if let Some(shift) = s.number_shift(t.saturating_add(old.number), &clock) {
                    numbers.push(Number {
                        age: age(s.start),
                        shot: s.clone(),
                        at: ends.1,
                        shift,
                        rgb: None,
                    });
                }
            }
            for w in &a.booms {
                if let Some(f) = w.boom.frame(t) {
                    pile.part(age(w.boom.by.born));
                    self.boom_at(gfx, &mut pile.draws, &w.boom, f, w.at);
                }
            }
            for b in &a.blasts {
                pile.part(age(b.by.born));
                self.blast_at(gfx, &mut pile.draws, b, t);
            }
            true
        });
        self.fx_tail = tails;
    }
}
