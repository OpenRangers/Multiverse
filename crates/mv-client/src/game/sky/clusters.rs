//! Сохранённые образы галактики: создание по звезде, показ и отбор при закрытии экрана системы.
use super::{
    Game, Rng,
    bgo::{between, choose},
    remap_r, unit,
};
use crate::game::{SystemView, system_open};
use mv_data::cfg::BlockPar;
use mv_proto::{SpaceImageInfo, StarInfo};
use std::collections::HashMap;

#[derive(Default)]
struct Templates(HashMap<i32, Vec<(u32, i32)>>);
impl Templates {
    fn read(block: &BlockPar) -> Self {
        let mut table = Self::default();
        for (i, item) in block.items.iter().enumerate() {
            if let Ok(kind) = item.name.parse()
                && let Some((weight, _)) = item.value.as_param().and_then(|s| s.split_once(','))
            {
                table
                    .0
                    .entry(kind)
                    .or_default()
                    .push((weight.trim().parse().unwrap_or(1), i as i32));
            }
        }
        table
    }
    fn pick(&self, r: &mut Rng, kind: i32) -> Option<i32> {
        let entries = self.0.get(&kind)?;
        Some(entries[choose(r, entries)?].1)
    }
}

pub(super) fn fraction(radius: f32, stars: &[StarInfo]) -> f32 {
    let (lo, hi) = stars
        .iter()
        .map(|s| s.map_radius)
        .filter(|r| *r > 0.)
        .fold((f32::INFINITY, 0_f32), |(lo, hi), r| (lo.min(r), hi.max(r)));
    if hi > lo {
        ((radius - lo) / (hi - lo)).clamp(0., 1.)
    } else {
        remap_r(radius, 0., 1.)
    }
}

/// Целое `I[lo, hi]`.
fn whole(r: &mut Rng, lo: i32, hi: i32) -> f32 {
    (lo + r.below((hi - lo + 1) as u32) as i32) as f32
}

fn sign(r: &mut Rng) -> f32 {
    if r.below(2) == 0 { -1. } else { 1. }
}

/// Центр скопления в четверти (0 — справа вверху, дальше по часовой стрелке), `j` — сдвиг к соседней.
fn quarter_center(quarter: u32, a: f32, b: f32, j: f32) -> (f32, f32) {
    match quarter % 4 {
        0 => (a, j - b),
        1 => (a - j, b),
        2 => (-a, b - j),
        _ => (j - a, -b),
    }
}

fn generate(
    r: &mut Rng,
    templates: &Templates,
    styles: &[i32],
    radius: f32,
    frac: f32,
    density: f32,
) -> Vec<SpaceImageInfo> {
    const FRAMES: u32 = 1000;
    let mut list = vec![];
    let near = 5.1 + 2. * frac;
    let far = 7. + 3. * frac;
    let scale = 1. + 0.5 * frac;
    let mut quarter = 0;
    for group in 0..((4. + frac) * density).round_ties_even() as usize {
        let j = (unit(r) * 0.6 * radius).round_ties_even();
        let (x, y) = if group == 0 {
            quarter = r.below(4);
            let mut at = || sign(r) * between(r, (0.1, 0.2)) * radius;
            (at(), at())
        } else {
            quarter += 1;
            let (a, b) = (between(r, (0.6, 1.5)), between(r, (0.6, 1.5)));
            quarter_center(quarter, a * radius, b * radius, j)
        };
        let center = [x, y, between(r, (0.9, 1.9))];
        let Some(&style) = styles.get(r.below(styles.len().max(1) as u32) as usize) else {
            break;
        };
        for layer in 0..6 {
            let (ox, oy) = (whole(r, -100, 100), whole(r, -100, 100));
            for number in [2 * layer + 1, 2 * layer + 2] {
                let Some(template) = templates.pick(r, style + 5 - layer) else {
                    continue;
                };
                // Рост смещения слоя: по x — до восьмого образа, по y — до десятого.
                let grow = |last: f32| 1. + 4. * ((number - 1) as f32 / (last - 1.)).min(1.);
                list.push(SpaceImageInfo {
                    template,
                    center,
                    point: [
                        x + grow(8.) * ox * scale + whole(r, -100, 100),
                        y + grow(10.) * oy * scale + whole(r, -100, 100),
                        near + (far - near) * (number - 1) as f32 / 11.,
                    ],
                    step: 0.,
                    frame: r.below(FRAMES) as i32,
                });
            }
        }
    }
    let span = (radius * 1.6).round_ties_even() as i32;
    for _ in 0..((4. + 2. * frac) * density).round_ties_even() as usize {
        let (mut x, mut y) = (0., 0.);
        for _ in 0..100 {
            (x, y) = (whole(r, -span, span), whole(r, -span, span));
            if x * x + y * y > 25. {
                break;
            }
        }
        let center = [x, y, far + between(r, (2.05, 3.)) * scale];
        let height = between(r, (4., 10.));
        let turn = sign(r) * between(r, (0.05, 0.1));
        let (one, two) = (whole(r, 0, 360), whole(r, 0, 360));
        for _ in 0..=r.below(2) {
            let part = unit(r);
            let Some(template) = templates.pick(r, 1005 - (part * 5.).round_ties_even() as i32)
            else {
                continue;
            };
            // 1/3 — у первого угла группы, 4/9 — у второго, 2/9 — в квадрате.
            let angle = match r.below(9) {
                0..3 => Some(one + whole(r, -1, 1)),
                3..7 => Some(two + whole(r, -3, 3)),
                _ => None,
            };
            let (dx, dy) = if let Some(angle) = angle {
                let (sin, cos) = angle.to_radians().sin_cos();
                let far = whole(r, 100, 250);
                (sin * far, -cos * far)
            } else {
                (whole(r, -100, 100), whole(r, -100, 100))
            };
            list.push(SpaceImageInfo {
                template,
                center,
                point: [x + dx, y + dy, center[2] + part * height],
                step: turn + between(r, (0.07, 0.1)),
                frame: r.below(FRAMES) as i32,
            });
        }
    }
    list
}

/// Отбор при закрытии экрана системы: номер по кругу из `count` шаблонов — от 100, от дальних к
/// ближним.
fn keep_for_next(images: &mut Vec<SpaceImageInfo>, count: i32) {
    images.retain(|s| s.template.checked_rem_euclid(count).unwrap_or(s.template) >= 100);
    images.sort_by(|a, b| b.point[2].total_cmp(&a.point[2]));
}

impl Game {
    /// Открыт ли экран системы — звезда и запись повтора — и стоит ли он под окном. Плёнка суток и разговор идут на нём
    /// самом; торговля с кораблём, экран кода мода, карта через `RunChildForm`, журнал, рейтинг и окна-сообщения его не
    /// закрывают, но под ними он не работает; экран корабля, планета, карта галактики, меню и прочие — закрывают. Правило — то же, что у событий 24 и 25 ([`system_open`]).
    pub(in crate::game) fn system_shown(&self) -> (Option<(u32, Option<usize>)>, bool) {
        let ui = self.planet_ui.as_ref();
        let child_map = ui.is_some_and(|u| u.child_galaxy());
        let kept = self.ship_trade_open() || ui.is_some_and(|u| u.space_script());
        let open = system_open(SystemView {
            map: self.screen == crate::game::Screen::Map,
            child_map,
            kept,
            replaced: self.space_ship
                || self.scan.is_some()
                || ui.is_some_and(|u| u.menu_closes_system() || u.replaces_system()),
            planet: self.planet_here(),
            closing: false,
        });
        let hyper = (self.me.as_ref()).is_some_and(|m| m.hyper_to.is_some());
        if self.me.is_none()
            || !open
            || self.arcade.is_some()
            || self.quest.is_some()
            || self.transit.is_some()
            || hyper && !self.leaving_film()
        {
            return (None, false);
        }
        let shown = (self.star.as_ref()).map(|s| (s.id, self.replay.as_ref().map(|r| r.idx)));
        let held = kept
            || child_map
            || self.journal_shown()
            || self.rating_shown()
            || self.game_menu_shown();
        (shown, held)
    }

    /// `FormChange('StarMap')` кода мода: экран системы закрывается и на следующем кадре открывается заново.
    pub(in crate::game) fn sky_reenter(&mut self) {
        if self.sky.shown.take().is_some() {
            self.sky_close();
        }
    }

    /// Начало кадра: смена настройки образов, закрытие и открытие экрана системы.
    pub(in crate::game) fn sky_watch(&mut self) {
        let quality = crate::screens::settings::live()
            .space_image_limit()
            .unwrap_or(0);
        let (now, held) = self.system_shown();
        let ms = self.clock().max(0) as u64;
        let (closed, opened) = self.sky.watch(now, held, ms);
        if closed {
            self.sky_close();
        }
        let changed = self
            .sky
            .quality
            .replace(quality)
            .is_some_and(|q| q != quality);
        if changed && quality > 0 {
            self.sky_generate(quality);
        }
        if opened || now.is_some() && changed {
            self.sky_open(quality);
        }
        if opened {
            self.sky_ornaments();
            self.gates_reopen();
        }
    }

    /// Звезда игрока (в повторе — живая): номер, фон, радиус системы.
    fn sky_star(&self) -> Option<(u32, i32, f32)> {
        let star = match &self.replay {
            Some(r) => r.live.1.as_ref(),
            None => self.star.as_ref(),
        }?;
        let r = crate::game::system_radius(star);
        Some((star.id, star.bg, r))
    }

    /// Показ: список другой звезды (игрок ушёл в новую) — создать заново при любой настройке, пустой — при включённой;
    /// при настройке 0 слой пуст.
    fn sky_open(&mut self, quality: usize) {
        let Some((id, _, _)) = self.sky_star() else {
            return;
        };
        let fits = (self.sky.list.as_ref())
            .is_some_and(|(star, list)| *star == id && (quality == 0 || !list.is_empty()));
        if !fits {
            self.sky_generate(quality);
        }
        let list = match &self.sky.list {
            Some((_, list)) if quality > 0 => list.clone(),
            _ => vec![],
        };
        self.sky.image_ms = 0;
        self.build_space_images(&list);
    }

    /// Закрытие: в список — слой с отбором ([`keep_for_next`]); слой настройки 0 пуст, и список пустеет.
    fn sky_close(&mut self) {
        let Some((star, _)) = self.sky.list else {
            return;
        };
        let ms = self.sky.image_ms;
        let mut list: Vec<SpaceImageInfo> = self
            .space_imgs
            .iter()
            .map(|s| {
                let frame =
                    (self.sheets.get(&s.key)).map_or(s.frame, |sh| sh.pos_at(s.frame, ms, 50));
                s.info_at(ms, frame)
            })
            .collect();
        keep_for_next(
            &mut list,
            self.db.as_ref().map_or(0, |d| d.space_templates()),
        );
        self.sky_set(star, list);
    }

    /// Новый список; сервер хранит его для входа и сохранений.
    fn sky_set(&mut self, star: u32, list: Vec<SpaceImageInfo>) {
        let now = Some((star, list));
        if self.sky.list != now {
            self.sky.list = now;
            if let Some((star, images)) = self.sky.list.clone() {
                let _ = self.cmd.send(mv_proto::ClientMsg::Sky { star, images });
            }
        }
    }

    /// Украшения фона и набор щитов у колец — свои у каждого показа экрана;
    /// начало и конец плёнки суток их не трогают. На экране повтора щитов нет.
    fn sky_ornaments(&mut self) {
        let star = self.star.as_ref().map_or(0, |s| s.id);
        let war = self.stars.iter().any(|s| s.id == star && s.battle != 0);
        self.planet_screens = (self.db.as_ref().filter(|_| self.replay.is_none()))
            .zip(self.star.as_ref())
            .map(|(d, s)| d.star_adverts(&s.planets, war, self.now_ms))
            .unwrap_or_default();
        self.sky.bgo = self
            .db
            .as_ref()
            .map(|db| super::bgo::Decoration::new(&db.cfg, self.now_ms as u32 ^ star ^ 0xa60e1))
            .unwrap_or_default();
        let paths = self.sky.bgo.paths().map(str::to_owned).collect::<Vec<_>>();
        for path in paths {
            self.want(&path, vec![path.clone()]);
        }
    }

    pub(in crate::game) fn sky_step(&mut self) {
        if !self.sky.is_shown() {
            if self.sky.shown.is_none() {
                self.sky.pace.hold();
            }
            self.sky.drawn = None;
            return;
        }
        let step = self.scene_step_ms();
        let day = self.film.as_ref().map(|f| f.day);
        // Звезду называет `sky_watch`: на время рисования `self.star` пуста.
        self.sky.beat(day, self.now_ms, step);
        let now = (self.sky.frame, self.now_ms);
        self.sky.delta = match self.sky.drawn.replace(now) {
            Some((frame, ms)) if frame.wrapping_add(1) == now.0 => {
                now.1.saturating_sub(ms).min(4000)
            }
            _ => 0,
        };
        self.sky.image_ms += self.sky.delta;
    }

    /// Создать список по звезде игрока: плотность 1 при настройке 2, иначе 0,5.
    fn sky_generate(&mut self, quality: usize) {
        let Some((id, bg, radius)) = self.sky_star() else {
            return;
        };
        let Some(db) = &self.db else {
            return;
        };
        let main = &db.cfg.main;
        let Some(block) = main.block("Data.SpaceImg") else {
            return;
        };
        let styles = main
            .get(&format!("Data.StyleGarbage.{bg:02}"))
            .unwrap_or_default()
            .split(',')
            .filter_map(|s| s.trim().parse::<i32>().ok())
            .filter(|v| (0..=i32::MAX - 5).contains(v))
            .collect::<Vec<_>>();
        let radius = self
            .stars
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.map_radius)
            .filter(|r| *r > 0.)
            .unwrap_or(radius);
        let mut rng = Rng::new(self.now_ms as u32 ^ id ^ 0xc1057);
        let fresh = generate(
            &mut rng,
            &Templates::read(block),
            &styles,
            radius,
            fraction(radius, &self.stars),
            if quality == 2 { 1. } else { 0.5 },
        );
        self.sky_set(id, fresh);
    }
}
