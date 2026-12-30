//! Превращение Террона в звезду.
//! Мир уже увёл босса в гипер. На время перехода остаётся только его изображение.
use super::{Draw, Film, Game, Gfx, Pose, StarView, TexId, assets::Sheet, scene::start_of};

const AFTER: &str = "Star.TerronAfter";
const CHANGE: &str = "Bm.Star.Terron_Transform_a";

pub(super) struct Terron {
    star: u32,
    day: u32,
    old: String,
    ship: Pose,
    art: String,
    alpha: u8,
    phase: Option<Phase>,
}

#[derive(Default)]
struct Phase {
    start: Option<u64>,
}

#[derive(Debug, PartialEq)]
enum Step {
    Old,
    Change(u32, u8),
    New(u64),
}

impl Phase {
    /// Время в кадрах видимой звезды. Ждём конца плёнки и доигрываем текущий круг.
    fn at(&mut self, tick: u64, playing: bool, old: u32, count: u32) -> Step {
        if playing {
            return Step::Old;
        }
        let len = u64::from(old.max(1));
        let start = *self.start.get_or_insert_with(|| tick + (len - tick % len));
        let Some(i) = tick.checked_sub(start) else {
            return Step::Old;
        };
        if i >= u64::from(count) {
            return Step::New(i - u64::from(count));
        }
        let part = 2.0 * i as f64 / f64::from(count.saturating_sub(1).max(1));
        Step::Change(
            i as u32,
            ((1.0 - part.min(1.0)) * 255.0).round_ties_even() as u8,
        )
    }
}

type Art = (TexId, Sheet);
impl Game {
    /// Только смена облика в видимой системе. Вход в уже изменённую систему и загрузка
    /// сохранения не повторяют превращение.
    pub(super) fn terron_day(&mut self, next: &StarView, film: &Film) {
        let Some(prev) = self
            .star
            .as_ref()
            .filter(|s| s.id == next.id && next.graph == AFTER)
        else {
            self.sky.terron = None;
            return;
        };
        if prev.graph == AFTER && self.sky.terron.is_some() {
            return;
        }
        let old = if prev.graph == AFTER {
            "Star.Terron".to_owned()
        } else {
            prev.graph.clone()
        };
        let Some(boss) = prev
            .ships
            .iter()
            .chain(&next.ships)
            .find(|s| s.graph.eq_ignore_ascii_case("Ruins.Terron"))
        else {
            return;
        };
        let Some(ship) = film
            .ships
            .iter()
            .find(|s| s.id == boss.id)
            .and_then(|s| s.at(s.to))
        else {
            return;
        };
        // При взлёте старая сцена могла ещё не рисоваться.
        let art = self.ship_art("Ruins.Terron", true);
        self.want(&art.key, art.paths.clone());
        if crate::screens::settings::live().anim_star {
            self.want(&format!("stargai:{old}"), self.star_anim_paths(&old));
            self.want(&format!("stargai:{AFTER}"), self.star_anim_paths(AFTER));
            let path = self
                .db
                .as_ref()
                .and_then(|db| db.key_path(CHANGE))
                .unwrap_or_else(|| "DATA/Star/Terron_Transform.gai".into());
            self.want(CHANGE, vec![path]);
        }
        self.log_line(&format!(
            "Террон: плёнка {}, звезда {}, корабль {}, облик {}",
            film.day, next.id, ship.id, old
        ));
        self.sky.terron = Some(Terron {
            star: next.id,
            day: film.day,
            old,
            ship,
            art: art.key.clone(),
            alpha: 0,
            phase: Some(Phase::default()),
        });
    }

    pub(super) fn terron_hidden(&self) -> Option<u32> {
        let t = self.sky.terron.as_ref()?;
        (self.replay.is_none() && self.film.as_ref()?.day == t.day && !self.playing())
            .then_some(t.ship.id)
    }

    fn finish_terron(&mut self) {
        if let Some(t) = &mut self.sky.terron {
            t.alpha = 0;
            t.phase = None;
        }
    }

    pub(super) fn system_star_image(&mut self, star: &StarView) -> Option<TexId> {
        if self.replay.is_none()
            && let Some(t) = &self.sky.terron
            && t.star == star.id
            && self.film.as_ref().is_some_and(|f| f.day == t.day)
            && (self.playing() || t.phase.is_some())
        {
            let old = t.old.clone();
            return self.star_image(&old);
        }
        self.star_image(&star.graph)
    }

    fn star_art(&mut self, graph: &str) -> Option<Art> {
        let k = format!("stargai:{graph}");
        self.art_visits.touch(&k);
        if !self.tex.contains_key(&k) && !self.pending.contains(&k) {
            self.want(&k, self.star_anim_paths(graph));
        }
        self.art_tex(&k)
    }

    pub(super) fn star_animation(&mut self, star: &StarView, animated: bool) -> Option<(Art, u32)> {
        let active = self.replay.is_none()
            && self
                .sky
                .terron
                .as_ref()
                .is_some_and(|t| t.star == star.id && t.phase.is_some());
        if !animated {
            if active {
                self.finish_terron();
            }
            return None;
        }
        let normal = self.star_art(&star.graph);
        if active {
            let t = self.sky.terron.as_ref()?;
            let old = t.old.clone();
            let playing = self.film.as_ref().is_some_and(|f| f.day == t.day) && self.playing();
            let from = self.star_art(&old);
            if from.is_none() && self.pending.contains(&format!("stargai:{old}")) {
                return None;
            }
            let change = self.art_tex(CHANGE);
            if let Some(from) = from
                && (change.is_some() || self.pending.contains(CHANGE) || playing)
            {
                let tick = self.sky.star_tick(star.id, self.now_ms);
                let t = self.sky.terron.as_mut()?;
                let old_n = from.1.n;
                let count = change.as_ref().map_or(0, |v| v.1.n);
                let step = t
                    .phase
                    .as_mut()?
                    .at(tick, playing || change.is_none(), old_n, count);
                t.alpha = if playing { 0 } else { 255 };
                match step {
                    Step::Old => return Some((from, (tick % u64::from(old_n.max(1))) as u32)),
                    Step::Change(frame, alpha) => {
                        t.alpha = alpha;
                        return Some((change?, frame));
                    }
                    Step::New(elapsed) => {
                        self.log_line("Террон: превращение показано");
                        self.sky.set_star_tick(star.id, elapsed);
                        self.finish_terron();
                        let art = normal?;
                        let f = (elapsed % u64::from(art.1.n.max(1))) as u32;
                        return Some((art, f));
                    }
                }
            }
            self.finish_terron();
        }
        let art = normal?;
        let f = self.sky.star_frame(star.id, self.now_ms, art.1.n);
        Some((art, f))
    }

    pub(super) fn draw_terron(&self, gfx: &Gfx, out: &mut Vec<Draw>) {
        let Some(t) = &self.sky.terron else { return };
        if t.alpha == 0 || self.replay.is_some() {
            return;
        }
        let Some(img) = self.art_tex(&t.art) else {
            return;
        };
        let frame = img.1.frame_at(start_of(t.ship.id), self.now_ms, 60);
        let at = self.to_screen(gfx, t.ship.x, t.ship.y);
        self.blit_at(gfx, out, &img, frame, at, f32::from(t.alpha) / 255.0);
    }
}
