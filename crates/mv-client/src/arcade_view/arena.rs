use super::{ArcadeView, Kind, LOSE_RETURN, Source, ab_view_with};
use crate::arena_link::{ArenaLink, LinkEv};
use crate::forms::{Kind as NodeKind, NodeId, Rect};
use crate::screens::arcade;
use mv_arcade::battle::{Battle, Input, chase, turn_view};
use mv_arcade::sphere::Pos;
use mv_proto::{ArcadeInput, ArenaEnd, ArenaMode, ArenaStart, ClientMsg, PlayerId};
use std::path::Path;
use std::time::Instant;

/// Бой арены у клиента.
pub(super) struct ArenaNet {
    pub link: ArenaLink,
    pub start: ArenaStart,
    pub me: PlayerId,
    /// Свой корабль (по месту в бою).
    pub ship: Option<u32>,
    /// Номер следующего такта сервера.
    pub step: u32,
    /// Вводы всех по тактам с начала боя (пересборка).
    pub log: Vec<Vec<Input>>,
    /// Зажатые клавиши последнего отправленного ввода и его такт.
    pub sent: ArcadeInput,
    pub sent_tick: Option<u32>,
    warmup: u8,
    /// Своя камера и корабль, за которым она идёт.
    pub obs: Pos,
    pub watch: Option<u32>,
    pub hash_ok: u32,
    pub rebuilds: u32,
    pub diverged: u32,
    /// Итог сервера, когда пришёл, тактов досчитано у себя.
    pub end: Option<(ArenaEnd, Instant)>,
    pub local: u32,
    /// Вышел из боя сам; связь потеряна (текст).
    pub left: bool,
    pub lost: Option<String>,
    /// Подписи имён над кораблями (по месту) и строка наблюдения.
    pub names: Vec<NodeId>,
    pub watch_label: Option<NodeId>,
    /// Подпись проигравшего поставлена.
    pub caption: bool,
}

impl ArenaNet {
    fn running(&self) -> bool {
        !self.left
            && self
                .end
                .as_ref()
                .is_none_or(|(e, _)| mv_server::arena::free_flight(e))
    }

    fn limit_notice(&self, end: &ArenaEnd) -> String {
        if let Some(winner) = end.winner
            && let Some(p) = self.start.players.iter().find(|p| p.id == winner)
        {
            return format!("Время арены истекло. Победил {}", p.name);
        }
        if end.win {
            "Время арены истекло. Победа!".into()
        } else {
            "Время арены истекло. Ничья.".into()
        }
    }
}

/// Подпись-строка формы боя.
fn label(f: &mut crate::forms::Form, name: &str) -> NodeId {
    let root = f.nodes.iter().position(|n| n.parent.is_none()).unwrap_or(0);
    let id = f.add_child(root, NodeKind::Label, Rect::new(0, 0, 0, 0), -1.0);
    let n = &mut f.nodes[id];
    n.name = name.to_string();
    n.active = false;
    for (k, v) in [
        ("Font", "Font.2Normal"),
        ("AlignX", "Center"),
        ("AlignY", "Top"),
        ("WordWrap", "False"),
    ] {
        n.p.insert(k.into(), v.into());
    }
    id
}

impl ArcadeView {
    /// Бой арены по описанию сервера `start`; `link` — связь (свой номер — в её лобби).
    pub fn open_arena(
        dir: &Path,
        lang: &str,
        link: ArenaLink,
        start: ArenaStart,
        size: (i32, i32),
        audio: crate::audio::Audio,
    ) -> anyhow::Result<Self> {
        let mut v = Self::open_with(dir, lang, &start.map_file, size, Kind::Arena(&start), audio)?;
        let me = link.me().unwrap_or(0);
        let Source::Live { battle, .. } = &v.src else {
            anyhow::bail!("бой арены не собрался");
        };
        let ship = start
            .players
            .iter()
            .position(|p| p.id == me)
            .and_then(|k| battle.pilots.get(k))
            .map(|p| p.ship);
        let obs = ship
            .and_then(|s| battle.obj(s))
            .map_or(battle.obs, |o| Pos {
                course: 0.0,
                ..o.pos
            });
        let names = (0..start.players.len())
            .map(|k| label(&mut v.form, &format!("MvArenaName{k}")))
            .collect();
        let watch_label = Some(label(&mut v.form, "MvArenaWatch"));
        // Панели итога и экран корабля — не для этого боя.
        v.form.set_active("ButShip", false);
        v.arena = Some(Box::new(ArenaNet {
            link,
            start,
            me,
            ship,
            step: 0,
            log: Vec::new(),
            sent: ArcadeInput::default(),
            sent_tick: None,
            warmup: 0,
            obs,
            watch: ship,
            hash_ok: 0,
            rebuilds: 0,
            diverged: 0,
            end: None,
            local: 0,
            left: false,
            lost: None,
            names,
            watch_label,
            caption: false,
        }));
        v.arena_state();
        Ok(v)
    }

    /// Состояние экрана по своему кораблю и своей камере.
    fn arena_state(&mut self) {
        let (Some(a), Source::Live { battle, state, .. }) = (self.arena.as_ref(), &mut self.src)
        else {
            return;
        };
        **state = battle.view_for(a.ship.unwrap_or(0), a.obs);
        self.view = ab_view_with(state, Some(a.ship.unwrap_or(0)));
        self.cam.at = a.obs;
        self.cam.dist = state.cam;
        self.approach = state.view == 3;
    }

    /// Такты боя арены: свой ввод серверу, события связи, такты сервера (и у себя после итога), камера, состояние.
    pub(super) fn arena_advance(&mut self) {
        let (
            Some(a),
            Source::Live {
                battle, held, once, ..
            },
        ) = (self.arena.as_mut(), &mut self.src)
        else {
            return;
        };
        // Не даём серверу начать бой, пока первый кадр ещё собирается.
        if a.warmup < 2 {
            a.warmup += 1;
            if a.warmup == 2 {
                a.link.send(ClientMsg::ArenaLoaded(a.start.battle));
                println!("арена {}: первый кадр, карта готова", a.start.battle);
            }
        }
        let alive = a.ship.and_then(|s| battle.obj(s)).is_some_and(|o| o.hp > 0);
        let i = ArcadeInput {
            forward: held.forward,
            back: held.back,
            left: held.left,
            right: held.right,
            fire1: held.fire1,
            fire2: held.fire2,
            select: once.select.take(),
            swap_group: once.swap_group.take(),
            autopilot: std::mem::take(&mut once.autopilot),
            ..ArcadeInput::default()
        };
        once.pause = false;
        if alive && a.running() {
            let keys = ArcadeInput {
                select: None,
                swap_group: None,
                autopilot: false,
                ..i
            };
            if i != keys || keys != a.sent {
                let t = super::input_tick(a.step, a.sent_tick);
                if a.sent_tick.is_none() {
                    println!("арена {}: первый ввод, такт {t}", a.start.battle);
                }
                a.link.send(ClientMsg::ArcadeInput {
                    battle: a.start.battle,
                    tick: t,
                    input: i,
                });
                a.sent = keys;
                a.sent_tick = Some(t);
            }
        }
        let held_now = Input {
            left: held.left,
            right: held.right,
            ..Input::default()
        };
        let r = battle.r;
        for ev in a.link.poll() {
            match ev {
                LinkEv::Tick {
                    battle: b,
                    tick,
                    inputs,
                    hash,
                } if b == a.start.battle && tick >= a.step && a.running() => {
                    if tick == 0 {
                        println!(
                            "арена {b}: получен первый такт, участников {}",
                            inputs.len()
                        );
                    }
                    let ins = mv_server::arena::inputs_of(&a.start, &inputs);
                    let t0 = battle.tick;
                    battle.tick_all(&ins);
                    if battle.tick != t0 {
                        self.colors.tick();
                    }
                    a.log.push(ins);
                    a.step = tick + 1;
                    if let Some(h) = hash {
                        if battle.hash() == h {
                            a.hash_ok += 1;
                        } else {
                            let mut nb = mv_server::arena::build(self.map.clone(), &a.start);
                            for i in &a.log {
                                nb.tick_all(i);
                            }
                            a.rebuilds += 1;
                            if nb.hash() != h {
                                a.diverged += 1;
                            }
                            **battle = nb;
                        }
                    }
                    self.sounds.extend(battle.sounds.iter().copied());
                    follow(a, battle, r, &held_now);
                }
                LinkEv::End(e) if e.battle == a.start.battle => {
                    println!(
                        "бой арены {} кончился: победа {}, победитель {:?}, тактов {}; хэш сошёлся {}, пересборок {}, не сошёлся и после пересборки {}",
                        e.battle, e.win, e.winner, e.ticks, a.hash_ok, a.rebuilds, a.diverged
                    );
                    a.end = Some((e, Instant::now()));
                }
                LinkEv::Error(e) if !crate::arena_link::room_closed(&e) => {
                    a.link.history.notice = Some(e);
                    self.quit = true;
                }
                LinkEv::Error(e) | LinkEv::Lost(e) => {
                    a.lost.get_or_insert(e);
                    self.quit = true;
                }
                _ => {}
            }
        }
        // В предельный такт сервер сразу закрывает бой. Местного исхода
        // может ещё не быть, а новых сетевых тактов даже после победы уже не будет.
        if let Some((end, _)) = &a.end
            && end.ticks >= mv_server::arena::MAX_TICKS
        {
            a.link.history.notice = Some(a.limit_notice(end));
            self.quit = true;
            return;
        }
        // После итога сервера — у себя по часам, без вводов (взрывы, панель, возврат).
        if let Some((end, at)) = &a.end
            && !end.win
        {
            let want = (at.elapsed().as_millis() as u64 / super::TICK_MS) as u32;
            let until = want.min(a.local + 10);
            while a.local < until {
                a.local += 1;
                battle.tick_all(&[]);
                self.colors.tick();
                self.sounds.extend(battle.sounds.iter().copied());
                follow(a, battle, r, &held_now);
            }
        }
        // «Все против всех»: проигравшему — имя победителя (ничья — «живых не осталось»).
        if !a.caption
            && a.start.mode == ArenaMode::Versus
            && let Some(o) = battle.outcome
        {
            a.caption = true;
            let mine = o.winner.is_some() && o.winner == a.ship;
            if !mine {
                let name = o
                    .winner
                    .and_then(|s| battle.pilot_of(s))
                    .and_then(|k| a.start.players.get(k))
                    .map(|p| p.name.clone());
                let text = match name {
                    Some(n) => format!("Вы проиграли. Победил {n}"),
                    None => "Ничья: живых не осталось".to_string(),
                };
                self.form.set_text("PanelLose", &text);
            }
        }
        self.arena_state();
        // Поражение: через 500 тактов после панели — в лобби.
        if let Source::Live { state, .. } = &self.src
            && let Some(o) = state.outcome
            && !o.win
            && state.tick >= o.panel_tick + LOSE_RETURN
        {
            self.quit = true;
        }
    }

    /// Клавиши боя арены, которые не идут в ввод: `true` — клавиша взята.
    pub(super) fn arena_key(&mut self, code: &str) -> bool {
        let shown = self.view.outcome.is_some();
        let Some(a) = self.arena.as_mut() else {
            return false;
        };
        let Source::Live { battle, .. } = &self.src else {
            return false;
        };
        let alive = a.ship.and_then(|s| battle.obj(s)).is_some_and(|o| o.hp > 0);
        match code {
            "Escape" | "Space" if shown => {
                // Панель может открыться по последнему такту до отдельного ArenaEnd.
                // Сообщить об уходе сразу, иначе сервер оставит нас в свободном полёте.
                self.arena_leave();
                true
            }
            "KeyP" | "Pause" | "KeyS" => true,
            "Tab" | "ArrowLeft" | "ArrowRight" if !alive => {
                let list = candidates(a, battle);
                if !list.is_empty() {
                    let k = a
                        .watch
                        .and_then(|w| list.iter().position(|&x| x == w))
                        .map_or(0, |k| {
                            if code == "ArrowLeft" {
                                (k + list.len() - 1) % list.len()
                            } else {
                                (k + 1) % list.len()
                            }
                        });
                    a.watch = Some(list[k]);
                }
                true
            }
            _ => false,
        }
    }

    /// «Да» на вопрос о выходе: выход из боя (корабль убирается у всех) и в лобби.
    pub(super) fn arena_leave(&mut self) {
        if let Some(a) = self.arena.as_mut() {
            if a.running() {
                let t = super::input_tick(a.step, a.sent_tick);
                a.link.send(ClientMsg::ArcadeInput {
                    battle: a.start.battle,
                    tick: t,
                    input: ArcadeInput {
                        quit: true,
                        ..ArcadeInput::default()
                    },
                });
            }
            a.left = true;
        }
        self.quit = true;
    }

    /// Имена над кораблями игроков и строка наблюдения (кадр: до заполнения формы).
    pub(super) fn arena_names(&mut self, centre: (f32, f32)) {
        let Some(a) = self.arena.as_ref() else {
            return;
        };
        let Source::Live { battle, state, .. } = &self.src else {
            return;
        };
        let r = self.cam.radius;
        let enemies: Vec<u32> = a
            .ship
            .and_then(|s| battle.pilot_of(s))
            .map(|k| battle.pilots[k].first_enemies.clone())
            .unwrap_or_default();
        let mut place = Vec::new();
        for (k, p) in a.start.players.iter().enumerate() {
            let ship = battle.pilots.get(k).map(|x| x.ship);
            let at = ship
                .and_then(|s| state.ships.iter().find(|v| v.id == s))
                .and_then(|v| {
                    let mine = Some(v.id) == a.ship;
                    let s = super::ship_of(v);
                    arcade::on_screen(&s, &self.cam, centre, r, mine)
                        .filter(|o| o.front && o.alpha > 0.3 && !self.approach)
                        .map(|o| (o.at, o.size, mine, enemies.contains(&v.id)))
                });
            place.push((k, p.name.clone(), at));
        }
        let watching = a
            .watch
            .filter(|w| Some(*w) != a.ship && a.end.is_none())
            .and_then(|w| battle.pilot_of(w))
            .and_then(|k| a.start.players.get(k))
            .map(|p| p.name.clone());
        let ids = a.names.clone();
        let wl = a.watch_label;
        let w = self.form.size.0;
        for (k, name, at) in place {
            let Some(&id) = ids.get(k) else { continue };
            let n = &mut self.form.nodes[id];
            match at {
                Some((pt, size, mine, enemy)) => {
                    n.active = true;
                    n.text = vec![name];
                    n.pos = (pt[0] as i32 - 100, (pt[1] - size / 2.0) as i32 - 22);
                    n.size = (200, 20);
                    let color = if mine {
                        "255,240,100"
                    } else if enemy {
                        "235,120,110"
                    } else {
                        "120,230,120"
                    };
                    n.p.insert("TextColor".into(), color.into());
                }
                None => n.active = false,
            }
        }
        if let Some(id) = wl {
            let n = &mut self.form.nodes[id];
            match watching {
                Some(name) => {
                    n.active = true;
                    n.text = vec![format!("Наблюдение: {name} (Tab - следующий)")];
                    n.pos = (0, 70);
                    n.size = (w, 20);
                    n.p.insert("TextColor".into(), "219,218,156".into());
                }
                None => n.active = false,
            }
        }
    }

    /// Общий бой передаёт все события. Отбор по горизонту своей камеры не влияет на громкость и панораму. Соло отбирает сам бой.
    pub(super) fn hears(&self, p: Pos) -> bool {
        let shared = self.arena.is_some() || self.net.as_ref().is_some_and(|n| n.ship.is_some());
        !shared || self.cam_front(p)
    }

    /// Бой арены кончился у этого экрана: связь (вернуть в лобби) и текст, если связь потеряна.
    pub fn take_arena(&mut self) -> Option<(ArenaLink, Option<String>)> {
        if self
            .arena
            .as_ref()
            .is_some_and(|a| a.end.is_some() && a.running())
        {
            self.arena_leave();
        }
        self.arena.take().map(|a| {
            let a = *a;
            (a.link, a.lost)
        })
    }

    /// Бой арены: для журнала.
    pub fn arena_report(&self) -> Option<String> {
        self.arena.as_ref().map(|a| {
            format!(
                "бой арены {} (я — игрок {}): тактов {}, хэш сошёлся {}, пересборок {}, не сошёлся и после пересборки {}",
                a.start.battle, a.me, a.step, a.hash_ok, a.rebuilds, a.diverged
            )
        })
    }
}

/// За кем может идти камера погибшего: живые корабли игроков — в кооперативе союзники, в «все против всех» — все.
fn candidates(a: &ArenaNet, b: &Battle) -> Vec<u32> {
    b.pilots
        .iter()
        .map(|p| p.ship)
        .filter(|&s| Some(s) != a.ship && b.obj(s).is_some_and(|o| o.hp > 0))
        .collect()
}

/// Камера на такт: свой корабль жив — за ним (и поворот кадра клавишами, если не автопилот); погиб — за наблюдаемым
/// живым (погиб и он — за следующим).
fn follow(a: &mut ArenaNet, b: &Battle, r: f64, held: &Input) {
    let mine = a.ship.and_then(|s| b.obj(s)).filter(|o| o.hp > 0);
    if mine.is_some() {
        a.watch = a.ship;
    } else if a
        .watch
        .is_none_or(|w| w == a.ship.unwrap_or(0) || !b.obj(w).is_some_and(|o| o.hp > 0))
    {
        a.watch = candidates(a, b).first().copied().or(a.watch);
    }
    if let Some(p) = a.watch.and_then(|w| b.obj(w)).map(|o| o.pos) {
        chase(&mut a.obs, p, r);
    }
    let auto = a
        .ship
        .and_then(|s| b.pilot_of(s))
        .is_some_and(|k| b.pilots[k].autopilot);
    if mine.is_some() && !auto && b.view == 0 {
        turn_view(&mut a.obs, held);
    }
}
