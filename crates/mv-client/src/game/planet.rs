//! Клиент на планете с рынком: вместо вида системы — экраны планеты из данных игры ([`PlanetUi`]), сделки уходят
//! серверу командами `BuyGoods` / `SellGoods` (протокол 6).

use super::hover::{Cover, Eye, Look, Seen, ShipCard, Under};
use super::{Action, Game, Morning, Screen};
use crate::gfx::{Draw, Gfx};
use crate::screens::planet_ui::{PlanetUi, UiCmd};
use crate::screens::trade_form;
use mv_proto::Cmd;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum ReturnScreen {
    #[default]
    None,
    Hangar,
    Government,
}

impl ReturnScreen {
    fn from_save(screen: Option<i32>) -> Self {
        match screen {
            Some(4) => Self::Hangar,
            Some(15) => Self::Government,
            _ => Self::None,
        }
    }

    pub(super) fn at(self, docked: bool, landed: bool) -> Self {
        match self {
            Self::Hangar if docked || landed => self,
            Self::Government if landed && !docked => self,
            _ => Self::None,
        }
    }
}

/// Команда о показе экрана корабля. Поверх аркадного боя и карты перелёта (`arcade`) пересборки нет — простая
/// перерисовка. 25 экрана системы при пересборке в космосе шлёт мир: оно идёт между делами закрытия и 26.
fn ship_form_cmd(arcade: bool, ship: Option<u32>, mode: u8) -> Option<Cmd> {
    if arcade && mode == mv_proto::form::SHIP_AGAIN {
        return None;
    }
    ship.map(|ship| Cmd::ShipForm { ship, mode })
}

/// Выехала ли панель действий экрана системы: «по готовности» она уезжает по концу хода. В непрерывных ходах
/// плёнка идёт всё время, а готовым сервер называет и того, кто летит несколько суток, — панель не уезжает.
fn action_panel_open(locked: bool, ready: bool, continuous: bool) -> bool {
    !locked && (continuous || !ready)
}

impl Game {
    pub fn restore_from_save(&mut self, screen: Option<i32>) {
        self.restore_screen = ReturnScreen::from_save(screen);
    }

    /// Показывать ли экраны планеты: корабль стоит на планете с рынком и открыт вид системы.
    pub(super) fn planet_active(&self) -> bool {
        (self.arcade_ship || self.screen == Screen::System) && self.planet_here()
    }

    /// Экран планеты (станции, корабля в космосе, торговли с кораблём) есть — без проверки текущего экрана: под картой
    /// галактики он остаётся фоном.
    pub(super) fn planet_here(&self) -> bool {
        self.planet_ui.as_ref().is_some_and(|ui| {
            self.arcade_ship
                || self.me.as_ref().is_some_and(|m| {
                    m.hyper_to.is_none()
                        && (self.space_ship
                            || ui.space_script()
                            || self.bridge && self.station_talk.is_some()
                            || self.scan.is_some()
                            || self.ship_trade_open()
                            || m.landed_on.is_some()
                                && (m.planet.is_some() || m.wild.is_some())
                                && !self.landing_film()
                                && !self.hail_first()
                            || m.docked.is_some()
                                && !self.landing_film()
                                && !self.hail_first()
                                && ui.station_visible(
                                    self.restore_screen == ReturnScreen::Hangar,
                                    self.station_talk.is_some(),
                                ))
                })
        })
    }

    /// Разговор, начатый в сутках, где корабль ещё и сел: в игре он идёт до посадки, поэтому сперва его окно в космосе,
    /// потом экран станции или планеты. Без него разговора было не видно, а партия ждала ответа.
    fn hail_first(&self) -> bool {
        self.hail.is_some() && self.hail_after_film.is_none()
    }

    /// Свой корабль садится в идущей плёнке суток: плёнка доигрывается до конца,
    /// корабль тает на второй половине пути, экран планеты — после конца плёнки, а не с приходом итога суток.
    /// Так же — сутки «взлёта», в которых корабль остался на месте ([`Game::stay_film`]).
    pub(super) fn landing_film(&self) -> bool {
        self.playing()
            && self.me.as_ref().is_some_and(|m| {
                if self.stay_film {
                    return true;
                }
                self.film.as_ref().is_some_and(|f| {
                    f.events.iter().any(|e| {
                        matches!(e.kind, mv_film::EventKind::Land { ship, .. } | mv_film::EventKind::Dock { ship, .. } if ship == m.ship)
                    })
                })
            })
    }

    /// Кадр на планете: экран открывается торговлей; новые данные игрока — перезаполнение.
    pub(super) fn draw_planet(&mut self, gfx: &mut Gfx) -> Vec<Draw> {
        let now = self.clock().max(0) as u64;
        let (w, h) = gfx.size();
        let landed = self.me.as_ref().and_then(|m| m.landed_on);
        let planet = self
            .star
            .as_ref()
            .and_then(|s| s.planets.iter().find(|p| Some(p.id) == landed).cloned());
        let dirty = std::mem::take(&mut self.ui_dirty);
        let day = self.day;
        let section = landed.map_or(0, |id| self.planet_section(id));
        let pic = planet.as_ref().and_then(|p| self.info_planet(p)).map(|t| {
            let (tw, th) = gfx.tex_size(t);
            (t, (tw as u32, th as u32))
        });
        // Необитаемая планета: фон и карта поверхности по описанию графики планеты.
        let wild_gfx = planet
            .as_ref()
            .and_then(|p| self.db.as_ref().map(|d| d.planet_screen(&p.graph)));
        let wild = self.me.as_ref().is_some_and(|m| m.wild.is_some());
        // Переходы при открытии экрана планеты: «война» (видимое отношение `< 10`, там
        // тюрьма) и главная пиратская — сразу правительство. Церемония и заявки скриптов приходят от сервера.
        let war = self
            .me
            .as_ref()
            .and_then(|m| m.planet.as_ref())
            .is_some_and(|d| {
                self.me
                    .as_ref()
                    .is_some_and(|m| d.relation < m.limits.arrest)
            });
        let main_pirate = landed.is_some_and(|id| self.main_pirate(id));
        let gov_first = first_is_gov(war, main_pirate);
        // Оценка клада планеты посадки — из описания её звезды.
        let treasure = (self.stars.iter().flat_map(|s| &s.objects))
            .filter(|o| wild && Some(o.id) == landed)
            .find_map(|o| match o.kind {
                mv_proto::StarObjectKind::Planet { treasure, .. } => Some(treasure),
                _ => None,
            })
            .flatten();
        let held = (self.turn_held(), self.takeoff_held());
        // Шары планет выдачи поиска инфоцентра.
        let search_graphs = self
            .planet_ui
            .as_ref()
            .map(|u| u.search_planet_graphs())
            .unwrap_or_default();
        let search_pics = if search_graphs.is_empty() {
            std::collections::HashMap::new()
        } else {
            self.planet_pics(gfx, &search_graphs)
        };
        let Some(ui) = self.planet_ui.as_mut() else {
            return vec![];
        };
        if let Some((bg, map)) = wild_gfx {
            ui.wild.bg = bg;
            ui.wild.map = map;
        }
        let dirty = std::mem::replace(&mut ui.wild.treasure, treasure) != treasure || dirty;
        // Торговля с кораблём (протокол 31): экран товаров «космос», пока у окна разговора есть товары.
        let trade = self
            .hail
            .as_ref()
            .and_then(|h| h.trade.clone().map(|t| (h, t)));
        if let (Some((hail, t)), Some(me)) = (&trade, self.me.as_ref()) {
            let size = ((w as i32).max(1024), (h as i32).max(600));
            if !ui.is_ship_trade() {
                let ship = self.star.as_ref();
                let ship = ship.and_then(|s| s.ships.iter().find(|s| s.id == hail.from));
                let partner = trade_form::Partner {
                    captain: hail.captain.clone(),
                    ship: ship.and_then(|s| ui.portrait_key(&s.graph)),
                };
                ui.open_ship_trade(size, &hail.name, partner, t, me);
            } else if std::mem::take(&mut self.trade_dirty) {
                ui.set_ship_trade(t, me);
            }
            // Реплики собеседника на отказ (протокол 142); нет — общий текст клиента.
            if let [space, money] = t.refusals.as_slice() {
                ui.trade_refusals = Some([space.clone(), money.clone()]);
            }
        }
        let fresh = !ui.is_open();
        let docked = self.me.as_ref().is_some_and(|m| m.docked.is_some());
        // «Разговор после хода»: правительство.
        let goto_gov = std::mem::take(&mut self.goto_gov_open) && !docked;
        if fresh {
            let size = ((w as i32).max(1024), (h as i32).max(600));
            let restored = std::mem::take(&mut self.restore_screen);
            if let Some(v) = self.scan.as_deref() {
                // Экран сканера.
                ui.open_scan(size, v.clone());
                self.scan_new = false;
            } else if self.space_ship {
                ui.open_space_ship(size, self.arcade_ship);
            } else if restored == ReturnScreen::Hangar && !wild && !gov_first {
                if let Some(id) = self.me.as_ref().and_then(|m| m.docked)
                    && let Some(ship) = self
                        .star
                        .as_ref()
                        .and_then(|s| s.ships.iter().find(|p| p.id == id))
                {
                    ui.station_from_ship(&ship.name, &ship.graph);
                }
                ui.restore_hangar(size, docked);
            } else if docked || self.bridge {
                // Пристыкован к станции — разговор станции.
                ui.open("RuinsTalk", size);
            } else if wild {
                ui.open("PlanetNO", size);
            } else if ui.resume_gov || restored == ReturnScreen::Government {
                ui.open("Gov", size);
            } else if gov_first || goto_gov {
                ui.open_past_planet(size);
            } else {
                ui.open(&self.landed_screen, size);
            }
        }
        if !fresh && gov_redirect(ui.screen_name(), gov_first, docked || wild) {
            let size = ((w as i32).max(1024), (h as i32).max(600));
            ui.open("Gov", size);
        }
        if !fresh && goto_gov {
            let size = ((w as i32).max(1024), (h as i32).max(600));
            // Уже в правительстве — экран заново целиком.
            if !ui.talk_reopen() {
                ui.open("Gov", size);
            }
        }
        ui.set_arcade(self.arcade_ship);
        if (dirty || fresh)
            && let Some(me) = self.me.as_ref()
        {
            ui.set_names(
                &self.name,
                self.stars.iter().map(|s| (s.id, s.name.clone())).collect(),
            );
            ui.update(me, planet.as_ref());
        }
        ui.set_day(day);
        ui.set_sound_section(section);
        ui.set_main_pirate(main_pirate);
        ui.set_planet_pic(pic);
        ui.set_search_pics(&search_pics);
        ui.set_turn_held(held.0, held.1);
        if self.arcade_ship {
            ui.hide_bottom_panel();
        }
        let out = ui.draw(gfx, now);
        for p in ui.take_sounds() {
            self.audio.play(&p);
        }
        let shown = ui.screen_name().to_string();
        let screen_line = (shown != self.ui_screen_seen)
            .then(|| format!("экран планеты: «{}» → «{shown}»", self.ui_screen_seen));
        if self.ui_screen_seen == "Hangar" && !matches!(shown.as_str(), "Hangar" | "Scaner") {
            self.audio.stop_simple();
        }
        self.ui_screen_seen = shown;
        // Команды, которые экран отдал сам.
        let cmds = ui.take_out();
        self.run_ui(cmds);
        if let Some(l) = screen_line {
            self.log_line(&l);
        }
        out
    }

    /// Картинка планеты посадки для окна «о планете» и торговли: тем же сборщиком, что на карте
    /// системы, но только поверхность — без облаков, атмосферы и колец; смещение 0, свет под углом 224. Заказ — один раз.
    fn info_planet(&mut self, p: &mv_proto::PlanetInfo) -> Option<crate::gfx::TexId> {
        let key = super::sky::info_key(p);
        self.art_visits.planet(false, p.id, &key);
        if !self.p_loaded.contains(&key) {
            self.p_loaded.insert(key.clone());
            let pg = self.db.as_ref().and_then(|d| d.planet(&p.graph));
            self.planets_r.load(
                &key,
                crate::planets::PlanetSpec {
                    fallback_clouds: false,
                    graph: p.graph.clone(),
                    radius: if p.graph_r > 0 {
                        p.graph_r
                    } else {
                        pg.as_ref().map_or(p.size, |g| g.radius)
                    },
                    surface: pg.as_ref().map(|g| g.surface.clone()),
                    clouds: vec![],
                    atm: None,
                    ring: 0,
                },
            );
            self.planets_r.render(&key, 0, vec![], 224);
        }
        self.p_tex.get(&key).map(|&(t, _)| t)
    }

    /// Нажать элемент экрана планеты по имени.
    pub fn click_named(&mut self, name: &str) {
        let cmds = self
            .planet_ui
            .as_mut()
            .map(|ui| ui.press_named(name))
            .unwrap_or_default();
        self.run_ui(cmds);
    }

    /// Корабль стоит на планете с рынком, день показан до конца (снимок экрана планеты без рук).
    pub fn landed_shown(&self) -> bool {
        self.planet_active() && !self.playing()
    }

    /// Ушли с планеты (взлёт, карта): экран планеты закрыть.
    pub(super) fn leave_planet(&mut self) {
        if self.ui_screen_seen == "Hangar" {
            self.audio.stop_simple();
        }
        self.ui_screen_seen.clear();
        if let Some(ui) = self.planet_ui.as_mut()
            && ui.is_open()
        {
            ui.close();
        }
    }

    /// Мостик закрыт — и крестиком, и ответом.
    pub(super) fn bridge_left(&mut self) {
        self.bridge = false;
        self.station_talk = None;
        self.leave_planet();
    }

    /// Мостик открывали на станции — снова её экран. Экран планеты
    /// открывается сам: корабль на ней и стоит ([`Game::planet_here`]).
    pub(super) fn bridge_place(&mut self) {
        if self.me.as_ref().is_some_and(|m| m.docked.is_some()) {
            self.send(Cmd::TalkOpen);
        }
    }

    /// Правая кнопка на планете: при нажатии — сокращения экрана корабля с клавишами
    /// Alt / Ctrl / Shift; `true` — планета на экране, камеру не таскать.
    pub(super) fn planet_right(&mut self, down: bool) -> bool {
        if !self.planet_active() {
            return false;
        }
        if down {
            let m = self.mods;
            let cmds = self
                .planet_ui
                .as_mut()
                .map(|ui| ui.right_click(m))
                .unwrap_or_default();
            self.run_ui(cmds);
        }
        true
    }

    /// Отпускание левой кнопки мыши: на планете — щелчки экранов.
    pub fn left_release(&mut self) {
        if self.bug_release() {
            return;
        }
        if self.transit_front()
            && let Some(t) = self.transit.as_mut()
        {
            let action = t.release(self.mods.shift, self.mods.ctrl);
            if t.ship_req {
                self.transit_ship(true);
                return;
            }
            self.transit_input(action);
            return;
        }
        if std::mem::take(&mut self.chat_link_pressed) {
            return;
        }
        self.radar_drag = false;
        // Окно обрыва связи: кнопка «закрыть» — выход в главное меню.
        if let Some((_, m)) = self.lost_box.as_mut() {
            if m.mouse_up().is_some() {
                self.lost_close();
            }
            return;
        }
        if std::mem::take(&mut self.video_left_down)
            || self
                .planet_ui
                .as_ref()
                .is_some_and(|ui| ui.script_video_playing())
        {
            return;
        }
        if self.arcade.is_some() && !self.arcade_ship && !self.cheat_over() {
            // Разговор Келлера посреди боя: ответ — как у оклика.
            if self.hail_open() {
                if let Some(click) = self.planet_ui.as_mut().and_then(|ui| ui.hail_mouse_up()) {
                    self.hail_click(click);
                }
            } else if let Some(v) = self.arcade.as_mut() {
                v.mouse_up();
            }
            return;
        }
        let (mx, my) = self.mouse_at();
        if self.flow_bar_up(mx, my) {
            return;
        }
        let (eaten, click) = self.party_board.mouse_up(mx, my, std::time::Instant::now());
        if let Some(c) = click {
            self.board_click(c);
        }
        if eaten {
            return;
        }
        let g = self.chat_geom();
        let (eaten, act) = self.chat.mouse_up(&g, mx, my);
        if let Some(a) = act {
            self.chat_act(a);
        }
        if eaten {
            return;
        }
        if self.game_menu_shown() {
            let out = self.planet_ui.as_mut().and_then(|u| u.game_menu_mouse_up());
            self.game_menu_out(out);
            return;
        }
        if self.journal_shown() {
            let out = self
                .planet_ui
                .as_mut()
                .map(|u| u.journal_mouse_up())
                .unwrap_or_default();
            self.journal_outs(out);
            return;
        }
        if self.rating_shown() {
            if self.planet_ui.as_mut().is_some_and(|u| u.rating_mouse_up()) {
                self.log_line("рейтинг закрыт");
            }
            return;
        }
        if self.quest.is_some() {
            match self.planet_ui.as_mut().and_then(|ui| ui.quest_mouse_up()) {
                Some(crate::screens::planet_ui::QuestUp::Vote(id)) => self.quest_vote(id),
                // Крестик: меню игры поверх квеста — в нём «Выход» с вопросом.
                Some(crate::screens::planet_ui::QuestUp::Exit) => self.menu_req = true,
                None => {}
            }
            return;
        }
        if self.hail_open() {
            self.drag = None;
            if let Some(click) = self.planet_ui.as_mut().and_then(|ui| ui.hail_mouse_up()) {
                self.hail_click(click);
            }
            return;
        }
        if !self.planet_active() {
            let cmds = match self.planet_ui.as_mut() {
                Some(ui) if self.screen == Screen::System => ui.hud_mouse_up(),
                Some(ui) if self.screen == Screen::Map => ui.galaxy_mouse_up(),
                _ => vec![],
            };
            self.run_ui(cmds);
            return;
        }
        let cmds = self
            .planet_ui
            .as_mut()
            .map(PlanetUi::mouse_up)
            .unwrap_or_default();
        self.run_ui(cmds);
    }

    /// Зонд из руки панели исследования — на место: перед концом хода и чужим экраном.
    pub(super) fn probe_home(&mut self) {
        let back = self.planet_ui.as_mut().and_then(|ui| ui.probe_home());
        if back.is_some() {
            self.run_ui(back.into_iter().collect());
        }
    }

    pub(super) fn run_ui(&mut self, mut cmds: Vec<UiCmd>) {
        // События скриптов экранов (вход, уход, карточка, своя цель) — после команд кадра: щелчок «взлёт» — `TakeOff`,
        // потом уход с экрана планеты.
        let mut ship = Vec::new();
        if let Some(ui) = self.planet_ui.as_mut() {
            ship.extend(cmds.iter().map(|c| ui.ship_sent(c)));
            cmds.extend(ui.take_script());
        }
        let mut ship = ship.into_iter();
        for c in cmds {
            self.ship_cmd = ship.next().flatten();
            match c {
                UiCmd::Ready => self.act(Action::Ready),
                UiCmd::Map => self.act(Action::Map),
                UiCmd::Rating => {
                    self.probe_home();
                    self.rating_req = true
                }
                UiCmd::GameMenu => self.menu_req = true,
                // Только между сутками: во время плёнки кнопка выключена; в непрерывных ходах — всегда.
                UiCmd::ShipSpace if !self.film_locks() => self.space_ship = true,
                UiCmd::ShipSpace => {}
                UiCmd::CloseShip => self.space_ship = false,
                UiCmd::TalkMode => self.toggle_talk(),
                UiCmd::ScanMode => self.toggle_scan(),
                UiCmd::CloseScan => self.scan = None,
                UiCmd::Film => self.film_open(),
                UiCmd::FilmPlay | UiCmd::FilmPause => self.replay_toggle(),
                UiCmd::FilmExit => self.replay_exit(),
                UiCmd::FilmCenter => self.snap_to_me(),
                // Ползунок дня включает следование.
                UiCmd::FilmTurn { idx } => {
                    self.follow = true;
                    self.replay_select(idx, false)
                }
                UiCmd::Partner(id) => {
                    self.partner_action(id, false);
                }
                UiCmd::WeaponButton { k } => self.weapon_button(k),
                UiCmd::WeaponsAll => self.weapons_all(),
                UiCmd::WeaponsPanel => {
                    if !self.film_locks() {
                        self.weapons_open = !self.weapons_open;
                    }
                }
                UiCmd::ShipTradeClose => self.ship_trade_close(),
                UiCmd::Jump { star, close } => {
                    self.send(Cmd::Jump { star });
                    if !close {
                        continue;
                    }
                    let name = self
                        .stars
                        .iter()
                        .find(|s| s.id == star)
                        .map_or_else(String::new, |s| s.name.clone());
                    self.status = format!("Прыжок в {name}: разгон в этот день, дальше гипер.");
                    self.close_map();
                    // Камера карты системы — на свой корабль.
                    let (_, ships) = self.poses();
                    if let Some(p) = self.my_pose(&ships) {
                        self.camera.set(p.x.trunc(), p.y.trunc());
                    }
                }
                // Телепорт карты, открытой скриптом: приказ — пока карта открыта.
                UiCmd::MapTeleport(star) => {
                    self.send(Cmd::MapTeleport { star });
                    self.close_map();
                    self.snap_to_me();
                }
                UiCmd::MapHole => self.hole_jump(),
                UiCmd::CloseMap => self.close_map(),
                UiCmd::GovOpen => self.send(Cmd::GovOpen),
                UiCmd::Form { form, open } => self.send(Cmd::Form { form, open }),
                UiCmd::HoldOrder(cells) => {
                    // Вида игрока сервер на эту команду не шлёт: со старым порядком в нём каждый ответ сервера обновлял бы
                    // экран и отправлял порядок снова, без конца.
                    if let Some(m) = self.me.as_mut() {
                        m.hold.clone_from(&cells);
                    }
                    self.send(Cmd::HoldOrder(cells));
                }
                UiCmd::ShipForm { ship, mode } => {
                    let ship = ship.or(self.me.as_ref().map(|m| m.ship));
                    if let Some(c) = ship_form_cmd(self.arcade_ship, ship, mode) {
                        self.send(c);
                    }
                }
                UiCmd::ScanClose { ship } => self.send(Cmd::ScanClose { ship }),
                UiCmd::ItemOnItem { hand, target } => self.send(Cmd::ItemOnItem { hand, target }),
                UiCmd::HandPut { id, hold } => self.send(Cmd::HandPut { id, hold }),
                UiCmd::HoldPut { hand, target } => self.send(Cmd::HoldPut { hand, target }),
                UiCmd::HandBack { id, slot } => self.send(Cmd::HandBack { id, slot }),
                UiCmd::AllFromStorage { hand } => self.send(Cmd::AllFromStorage { hand }),
                UiCmd::AllToStorage { hand } => self.send(Cmd::AllToStorage { hand }),
                UiCmd::SellHandGoods { kind, count, store } => {
                    self.send(Cmd::SellHandGoods { kind, count, store })
                }
                UiCmd::GoodsOnItem {
                    kind,
                    count,
                    target,
                    store,
                } => self.send(Cmd::GoodsOnItem {
                    kind,
                    count,
                    target,
                    store,
                }),
                UiCmd::Usability {
                    ship,
                    hand,
                    goods,
                    count,
                } => {
                    if let Some(ship) = ship.or(self.me.as_ref().map(|m| m.ship)) {
                        self.send(Cmd::Usability {
                            ship,
                            hand,
                            goods,
                            count,
                        });
                    }
                }
                UiCmd::CustomTarget { obj, click } => self.send(Cmd::CustomTarget { obj, click }),
                UiCmd::Card {
                    kind,
                    id,
                    ship,
                    place,
                } => self.send(Cmd::Card {
                    kind,
                    id,
                    ship,
                    place,
                }),
                UiCmd::QuestRun => self.send(Cmd::QuestRun),
                UiCmd::ChangeNation(pick) => self.send(Cmd::ChangeNation { pick }),
                UiCmd::QuestAsk => self.send(Cmd::QuestAsk),
                UiCmd::QuestAccept { haggle } => self.send(Cmd::QuestAccept { haggle }),
                UiCmd::QuestDecline => self.send(Cmd::QuestDecline),
                UiCmd::RobotTake { support } => self.robot_take(support),
                UiCmd::RobotClose => self.send(Cmd::RobotClose),
                UiCmd::QuestClose => self.send(Cmd::QuestClose),
                UiCmd::UserNote { text, goods } => self.send(Cmd::UserNote { text, goods }),
                UiCmd::Afterburner => self.afterburner_key(),
                UiCmd::Bridge => self.bridge_key(),
                UiCmd::BridgeClose => {
                    if self.bridge {
                        self.send(Cmd::TalkClose);
                        self.bridge_left();
                        self.bridge_place();
                    }
                }
                UiCmd::ClearGoodsMessages => {
                    self.send(Cmd::ClearGoodsMessages);
                    self.play_key("Sound.DelMsg");
                }
                UiCmd::RememberPrices { obj } => self.send(Cmd::RememberPrices { obj: Some(obj) }),
                // Поиск инфоцентра: запрос — не команда мира у клиента, ответ —
                // `ServerMsg::SearchResult`.
                UiCmd::Search(q) => {
                    self.log_line(&format!(
                        "→ поиск: категория {}, знаков {}",
                        q.cat,
                        q.text.chars().count()
                    ));
                    let _ = self.cmd.send(mv_proto::ClientMsg::Search(q));
                }
                UiCmd::RobotRejectAll => self.send(Cmd::RobotRejectAll),
                UiCmd::RobotSurrender { prison } => self.send(Cmd::RobotSurrender { prison }),
                UiCmd::Prison { freed: false } => self.send(Cmd::GoToPrison),
                UiCmd::Prison { freed: true } => self.send(Cmd::PrisonContinue),
                UiCmd::DeleteMessage { index, key, ident } => {
                    if let Some(m) = self.me.as_mut() {
                        let same = |m: &mv_proto::MessageInfo| {
                            m.key == key && crate::screens::planet_ui::msg_ident(m) == ident
                        };
                        if let Some(i) = m.messages.iter().position(same) {
                            m.messages.remove(i);
                        }
                    }
                    self.send(Cmd::DeleteMessageAt {
                        index: index as u32,
                        key,
                        ident,
                    });
                }
                UiCmd::ReadMessage { index, key, ident } => self.send(Cmd::ReadMessage {
                    index: index as u32,
                    key,
                    ident,
                }),
                UiCmd::MessageGo { index } => self.message_go(index),
                UiCmd::RaiseSkill { skill } => self.send(Cmd::RaiseSkill { skill }),
                // Торговля с кораблём (протокол 31) — его команды; на планете и станции — рынок.
                UiCmd::Buy { kind, count } if self.ship_trade_open() => {
                    self.send(Cmd::ShipTradeBuy { kind, count })
                }
                UiCmd::Sell { kind, count } if self.ship_trade_open() => {
                    self.send(Cmd::ShipTradeSell { kind, count })
                }
                UiCmd::Buy { kind, count } => self.send(Cmd::BuyGoods { kind, count }),
                UiCmd::Sell { kind, count } => self.send(Cmd::SellGoods { kind, count }),
                UiCmd::BuyItem { id, swap, price } => {
                    self.send(Cmd::BuyItem { id, swap, price });
                }
                UiCmd::ShopOpen => self.send(Cmd::ShopOpen),
                UiCmd::Install { id, on } => self.send(Cmd::Install { id, on }),
                UiCmd::Place { id, slot } => self.send(Cmd::Place { id, slot }),
                UiCmd::Drop { id } => self.send(Cmd::Drop { id }),
                UiCmd::StackPart { id, count, op } => self.send(Cmd::StackPart { id, count, op }),
                UiCmd::DropGoods { kind, count } => self.send(Cmd::DropGoods { kind, count }),
                UiCmd::DropStoredGoods { kind, count } => {
                    self.send(Cmd::DropStoredGoods { kind, count })
                }
                UiCmd::GoodsToStorage { kind, count } => {
                    self.send(Cmd::GoodsToStorage { kind, count })
                }
                UiCmd::GoodsFromStorage { kind, count } => {
                    self.send(Cmd::GoodsFromStorage { kind, count })
                }
                UiCmd::SellStoredGoods { kind, count } => {
                    self.send(Cmd::SellStoredGoods { kind, count })
                }
                UiCmd::GovBribe => self.send(Cmd::GovBribe),
                UiCmd::GovBuyMap { place, price } => self.send(Cmd::GovBuyMap { place, price }),
                UiCmd::GovBail { ship, price } => self.send(Cmd::GovBail { ship, price }),
                UiCmd::GovMenu => self.send(Cmd::GovMenu),
                UiCmd::Wild(c) => {
                    use crate::screens::planet_no::WildCmd;
                    self.send(match c {
                        WildCmd::Lay { item } => Cmd::ProbeLay { item },
                        WildCmd::Back { item } => Cmd::HandBack {
                            id: item,
                            slot: None,
                        },
                        WildCmd::ToOrbit {
                            item,
                            orbit,
                            target,
                        } => Cmd::ProbeToOrbit {
                            item,
                            orbit,
                            target,
                        },
                        WildCmd::FromOrbit { orbit, item } => Cmd::ProbeFromOrbit { orbit, item },
                        WildCmd::Swap {
                            from,
                            to,
                            item,
                            target,
                        } => Cmd::ProbeSwap {
                            from,
                            to,
                            item,
                            target,
                        },
                        WildCmd::Take {
                            planet,
                            item,
                            col,
                            row,
                        } => Cmd::TakeFind {
                            planet,
                            item,
                            col,
                            row,
                        },
                    })
                }
                // Правая кнопка по чужому кораблю ангара: скан, ответ — экран сканера.
                UiCmd::ScanShip { id } => self.send(Cmd::Scan { target: id }),
                UiCmd::Implant { module, item } => self.send(Cmd::Implant { module, item }),
                UiCmd::UseItem { id, kind } => {
                    let hand = self
                        .planet_ui
                        .as_ref()
                        .map(|ui| ui.ship_hand())
                        .unwrap_or_default();
                    self.send(Cmd::UseItem { id, hand });
                    if let Some(super::Sent::Use(k)) = self.inflight.back_mut() {
                        *k = kind;
                    }
                }
                UiCmd::ToStorage { id } => self.send(Cmd::ToStorage { id }),
                UiCmd::StoreAt { id, cell } => self.send(Cmd::StoreAt { id, cell }),
                UiCmd::PlaceStored { id, slot } => self.send(Cmd::PlaceStored { id, slot }),
                UiCmd::StoreShift { cell } => self.send(Cmd::StoreShift { cell }),
                UiCmd::GoodsStoreAt { kind, count, cell } => {
                    self.send(Cmd::GoodsStoreAt { kind, count, cell })
                }
                UiCmd::StoredGoodsAt { kind, cell } => self.send(Cmd::StoredGoodsAt { kind, cell }),
                UiCmd::SortStorage(key) => self.send(Cmd::SortStorage(key)),
                UiCmd::FromStorage { id } => self.send(Cmd::FromStorage { id }),
                UiCmd::SwapHull { id } => self.send(Cmd::SwapHull { id }),
                UiCmd::RenameDrone(name) => self.send(Cmd::RenameDrone { name }),
                UiCmd::RepairAll { nodes, hand } => {
                    self.send(Cmd::RepairAll { nodes, hand });
                    // Платить не за что — ни звука, ни перестройки.
                    if (self.planet_ui.as_ref()).is_some_and(|ui| !ui.full_repair_pays(nodes))
                        && let Some(s) = self.inflight.back_mut()
                    {
                        *s = super::Sent::Plain;
                    }
                }
                UiCmd::SellItem { id } => self.send(Cmd::SellItem { id }),
                UiCmd::SellAllItem { id } => self.send(Cmd::SellAllItem { id }),
                UiCmd::SellHoldItem { ship, id } => self.send(Cmd::SellHoldItem { ship, id }),
                UiCmd::HangarDrone { ship, pack } => self.send(Cmd::HangarDrone { ship, pack }),
                UiCmd::RepairItem { id, nodes } => self.send(Cmd::RepairItem { id, nodes }),
                UiCmd::ComplPick { k, install, hand } => {
                    self.send(Cmd::ComplPick { k, install, hand })
                }
                UiCmd::ComplSave { k, hand } => self.send(Cmd::ComplSave { k, hand }),
                UiCmd::RepairHull => self.send(Cmd::RepairHull),
                UiCmd::Refuel => self.send(Cmd::Refuel),
                UiCmd::Refill { id, n } => self.send(Cmd::Refill { id, n }),
                UiCmd::LoadAll { hold, except } => self.send(Cmd::LoadAll { hold, except }),
                UiCmd::Chameleon { series } => self.send(Cmd::Chameleon { series }),
                // Взлёт — через шторки мода, если они есть: кадр решит.
                UiCmd::TakeOff => self.takeoff_req = Some(super::TakeoffRequest::Button),
                UiCmd::TalkAnswer { id } => self.send(Cmd::TalkAnswer { id }),
                UiCmd::TalkOpen => self.send(Cmd::TalkOpen),
                UiCmd::RewardsSwap { i, j } => self.send(Cmd::RewardsSwap { i, j }),
                UiCmd::RewardsVisible { n } => self.send(Cmd::RewardsVisible { n }),
            }
        }
        self.ship_cmd = None;
    }

    pub(super) fn draw_hud_under(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        let mouse = std::mem::replace(&mut self.mouse, (-10_000.0, -10_000.0));
        self.hud_under = true;
        self.draw_hud(gfx, out);
        self.hud_under = false;
        self.mouse = mouse;
    }

    pub(super) fn draw_hud(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) -> bool {
        self.replay_tick();
        let now = self.clock().max(0) as u64;
        let hail = self.hail_open();
        let (mx, my) = self.mouse_at();
        // На плёнке карточка стоит на месте, у значков напарников её нет; в непрерывных ходах плёнка — тот же режим приказов.
        let film = self.film_now();
        // Под окном-вопросом, сообщением и окнами скрипта карта мыши не видит: они модальные (снимок рядом с игрой, `HOLE`);
        // под окном разговора — пока играют кольца.
        let blocked = (self.planet_ui.as_ref()).is_some_and(|u| u.message_shown())
            || self.hud_under
            || self.bug.modal()
            || hail
                && (!self.rings.is_empty()
                    || (self.planet_ui.as_ref()).is_none_or(|u| u.hail_blocks_hover(mx, my)));
        let partner = (!blocked && !hail && !film)
            .then(|| self.planet_ui.as_ref()?.radar_partner(mx, my))
            .flatten();
        let look = if blocked {
            self.hover.block();
            Look::Hide
        } else {
            self.hover_look(gfx, film)
        };
        // Карточка напарника сменяет прежнюю: со значка на пустую панель та не возвращается.
        if partner.is_some() {
            self.hover.under = None;
        }
        let under = self.hover.under;
        let ship_under = partner.map(|p| p.0).or(match under {
            Some(Under::Ship(id)) => Some(id),
            _ => None,
        });
        // Дальность — у надетого исправного радара (вид 45), строка карточки `Radius`; в повторе — записанная с плёнкой, масштаб — по записанной звезде.
        let range = self
            .replay
            .as_ref()
            .map_or_else(|| self.radar_range(), |r| r.range);
        // Звезда, у которой стоит Террон, — его карточка. Пути у него нет.
        let terron = (under == Some(Under::Star))
            .then(|| self.star_terron().map(|t| t.id))
            .flatten();
        {
            use super::paths::PathHover;
            let hover = if let Some(id) = ship_under {
                if self.me.as_ref().is_some_and(|m| m.ship == id) {
                    PathHover::Own
                } else if self.ship_far(id) {
                    PathHover::Other
                } else {
                    PathHover::Ship(id)
                }
            } else {
                match under {
                    Some(Under::Rock(id)) => PathHover::Asteroid(id),
                    None | Some(Under::Star) => PathHover::Empty,
                    _ => PathHover::Other,
                }
            };
            self.paths_tick(hover);
        }
        // Открыт разговор: над окном и пока окно въезжает или текст выезжает — подсказок карты нет; наведение на объект карты вне окна — через 100 мс его подсказка, как в космосе.
        let (card, space) = match under {
            _ if partner.is_some() => (self.partner_card(gfx, partner), None),
            Some(u) if film => self.film_card(gfx, range, u, look == Look::Find),
            Some(u) => self.card_of(gfx, range, u, false),
            None => {
                self.hover.shown = None;
                (None, None)
            }
        };
        let morning = self.morning().filter(|_| film).map(|m| m.info.clone());
        let objs = match &space {
            Some(
                crate::screens::planet_ui::SpaceCard::Star { star, .. }
                | crate::screens::planet_ui::SpaceCard::Planet { star, .. },
            ) => match &morning {
                Some(m) if m.id == *star => Self::star_planets(std::slice::from_ref(m), *star),
                _ => Self::star_planets(&self.stars, *star),
            },
            _ => vec![],
        };
        // Своя цель на карте.
        let mut custom_on = self.custom_active();
        // Включение режима снимает выбор сканера, разговора и орудий, а выбор при включённом гасит режим.
        if custom_on && !self.planet_ui.as_ref().is_some_and(|u| u.custom_is_on()) {
            self.pick_mode.cancel(&mut self.weapon_sel);
        } else if custom_on && (self.pick_mode != super::PickMode::None || self.weapon_sel != 0) {
            self.custom_end();
            custom_on = false;
        }
        // На панели, радаре и напарниках под курсором ничего не ищется.
        let target = if custom_on && !self.off_map() {
            Some(self.custom_target_under(gfx))
        } else {
            None
        };
        let planet_pics = self.planet_pics(gfx, &objs);
        let (money, debt, free) =
            (self.me.as_ref()).map_or((0, 0, 0), |m| (m.money, m.debt, m.free_space));
        // Радар: планеты и корабли звезды игрока по точкам плёнки.
        let (sw, sh) = gfx.size();
        let view = (self.camera.x, self.camera.y, sw / self.zoom, sh / self.zoom);
        if let Some(star) = &self.star {
            use crate::screens::radar::{map_icon, other_pic, ship_icon};
            let main = self.db.as_ref().map(|d| &d.cfg.main);
            for ship in &star.ships {
                let graph = &ship.graph;
                if !self.ship_icons.contains_key(graph) {
                    let other = main.is_some_and(|m| other_pic(m, graph));
                    let image = main
                        .and_then(|m| map_icon(m, graph))
                        .map(|(img, _)| img)
                        .or_else(|| ship_icon(graph));
                    self.ship_icons.insert(graph.clone(), (other, image));
                }
            }
        }
        let radar = self.star.as_ref().map(|star| {
            let (planets, mut ships) = self.poses();
            // Очередь та же, что на сцене, но здесь поверх — появившийся позже.
            self.stage.ships.sort(&mut ships, |p| p.id);
            use crate::screens::radar::{Icon, in_range, map_icon, planet_icon};
            let main = self.db.as_ref().map(|d| &d.cfg.main);
            let map = |graph: &str| main.and_then(|m| map_icon(m, graph)).map(|(img, _)| img);
            let at = |image: String, x: f32, y: f32| Icon {
                image,
                x,
                y,
                sme: None,
            };
            let me_at = self.my_pose(&ships).map(|p| (p.x, p.y));
            let me_id = self.me.as_ref().map(|m| m.ship);
            let near = |x: f32, y: f32| in_range(me_at, range, x, y);
            let ship_icons: Vec<Icon> = ships
                .iter()
                .filter_map(|p| {
                    let s = star.ships.iter().find(|s| s.id == p.id)?;
                    if self.at_station(star, s.id) {
                        return None;
                    }
                    let (other, image) = self.ship_icons.get(&s.graph)?;
                    let other = *other;
                    let seen = Some(s.id) == me_id || (other && range > 0.0) || near(p.x, p.y);
                    seen.then_some(())?;
                    Some(at(image.clone()?, p.x, p.y))
                })
                .collect();
            // Снизу вверх: астероиды, корабли и станции, контейнеры, дыры.
            let mut objects: Vec<Icon> = Vec::new();
            let frame = self.frame();
            if let Some(f) = self.film.as_ref() {
                objects.extend(
                    f.sample_asteroids(frame)
                        .into_iter()
                        .filter(|a| near(a.x, a.y))
                        .map(|a| {
                            let img = star
                                .asteroids
                                .iter()
                                .find(|x| x.id == a.id)
                                .and_then(|x| map(&x.graph));
                            at(img.unwrap_or_else(|| "Bm.Asteroid.Map".into()), a.x, a.y)
                        }),
                );
            }
            objects.extend(ship_icons);
            let mut items: Vec<_> = self.scene.items.iter().collect();
            self.stage.items.sort(&mut items, |i| i.id);
            objects.extend(items.into_iter().filter_map(|i| {
                let (x, y) = self.radar_item_at(i, me_at, range)?;
                // Блок `Data.SE.Item.<first>`, если он есть, иначе `<block>` (как картинка предмета).
                let known = star.items.iter().chain(&star.gone).find(|x| x.id == i.id);
                let img = known.and_then(|x| {
                    x.first
                        .as_deref()
                        .and_then(|b| map(&format!("Item.{b}")))
                        .or_else(|| map(&format!("Item.{}", x.block)))
                });
                Some(at(img.unwrap_or_else(|| "Bm.Container.Map0".into()), x, y))
            }));
            // Значок входа берётся из блока графики этой дыры.
            objects.extend(star.holes.iter().filter(|h| near(h.x, h.y)).map(|h| {
                let icon = map(super::hole_graph(h)).unwrap_or_else(|| "GI,Bm.Hole.Map".into());
                at(icon, h.x, h.y)
            }));
            // У формы первый в списке — сверху.
            objects.reverse();
            // Звезда: `ImageMap` и `SmeImageMap` блока графики звезды.
            let star_icon = {
                let (image, sme) = main
                    .and_then(|m| map_icon(m, &star.graph))
                    .unwrap_or_else(|| ("Bm.Star.MapStar1".into(), Some((8, 8))));
                Icon {
                    image,
                    x: 0.0,
                    y: 0.0,
                    sme,
                }
            };
            // Планеты — значок по владельцу, только при работающем радаре.
            let planet_icons: Vec<Icon> = planets
                .iter()
                .filter(|_| range > 0.0)
                .map(|p| {
                    let info = star.planets.iter().find(|q| q.id == p.id);
                    let (image, sme) = match (main, info) {
                        (Some(m), Some(q)) => planet_icon(m, &q.graph, q.owner),
                        _ => ("Bm.Planet.M.0".into(), Some((4, 4))),
                    };
                    Icon {
                        image,
                        x: p.x,
                        y: p.y,
                        sme,
                    }
                })
                .collect();
            let dots: Vec<(f32, f32)> = self.film.as_ref().map_or(Vec::new(), |f| {
                f.missiles
                    .iter()
                    .filter_map(|m| m.at(frame))
                    .filter(|p| near(p.x, p.y))
                    .map(|p| (p.x, p.y))
                    .collect()
            });
            crate::screens::radar::RadarView {
                partners: if self.replay.is_none() {
                    star.partners.clone()
                } else {
                    Vec::new()
                },
                diameter: 2.0 * crate::game::system_radius(star),
                planets: planets.iter().map(|p| (p.x, p.y)).collect(),
                paths: self.radar_paths(),
                forward: planets
                    .iter()
                    .map(|p| {
                        star.planets
                            .iter()
                            .find(|q| q.id == p.id)
                            .is_none_or(|q| q.speed >= 0.0)
                    })
                    .collect(),
                me: me_at,
                range,
                circle: self.orders_mode().then(|| self.radar_circle(gfx, range)),
                view: Some(view),
                star: Some(star_icon),
                planet_icons,
                ships: objects,
                dots,
                jam: self
                    .replay
                    .as_ref()
                    .map_or_else(|| self.live_blind(), |r| r.sight.radar),
            }
        });
        let weapons = self.weapon_slots();
        // Сутки и кадр записи — радару повтора.
        let film_radar_step = self
            .film
            .as_ref()
            .map(|fl| (fl.day, u32::from(self.frame())));
        let film_step = self
            .film
            .as_ref()
            .filter(|_| self.playing() && self.follow_from.is_some())
            .map(|fl| (fl.day, u32::from(self.frame())));
        let info = crate::screens::planet_ui::HudInfo {
            money,
            debt,
            free,
            day: self.day,
            film: film_step,
            radar: radar.as_ref(),
            quests: self.me.as_ref().map_or(&[][..], |m| &m.quests),
            my_ship: self.me.as_ref().map_or(0, |m| m.ship),
            messages: self.me.as_ref().map_or(&[][..], |m| &m.messages),
            player: &self.name,
            stars: &self.stars,
            film_star: morning.as_ref(),
            planet_pics: &planet_pics,
            weapons: &weapons,
            weapons_open: self.weapons_open,
            panel_open: action_panel_open(
                self.film_locks() || self.replay.is_some(),
                self.ready_sent,
                self.flow.on,
            ),
            under: self.hud_under,
            turn_held: self.turn_held(),
            galaxy: self.screen == Screen::Map && self.galaxy_shown(),
            mods: (self.me.as_ref())
                .filter(|_| self.replay.is_none())
                .map_or(&[][..], |m| &m.mods),
            scan_ok: self.scan_ready(),
            talk_ok: self.radar_ok(),
        };
        let hint = (self.me.as_ref())
            .and_then(|m| m.custom_target.as_ref())
            .and_then(|t| t.hint.clone());
        let Some(ui) = self.planet_ui.as_mut() else {
            return false;
        };
        // Карточка корабля под мышью: портрет — по графике корабля.
        let mut far = None;
        let card = card.map(|((mut c, at, obj), graph, distant)| {
            far = distant;
            c.portrait = c.portrait.take().or_else(|| ui.portrait_key(&graph));
            (c, at, obj)
        });
        let key = crate::screens::planet_ui::space_card_key(
            ship_under.or(terron).filter(|_| card.is_some()),
            if card.is_some() { None } else { space.as_ref() },
        );
        if self.talk_moved {
            ui.hail_card_drop();
        }
        let ready = !hail || ui.hail_hint_ready(key, now);
        let (key, card, space) = if ready {
            (key, card, space)
        } else {
            (None, None, None)
        };
        // На плёнке дня и в повторе событий карточек нет, кроме Террона у звезды.
        if film && terron.is_none() {
            ui.card_shown(key);
        } else if self.card_hold != Some(self.mouse) {
            self.card_hold = None;
            ui.card_seen(key);
        }
        ui.custom_hint(hint.as_deref());
        ui.custom_frame(
            custom_on,
            target,
            self.inflight.contains(&super::Sent::CustomCheck),
        );
        // Событие наведения остаётся корабельным. За пределами радара
        // видны только имя, портрет и подпись.
        let (card, space) = match (card, far) {
            (Some((c, at, size)), Some(star)) => {
                let mut name = c.name;
                if c.partner
                    && let Some(p) = ui.lang("FormInfo.Partner")
                {
                    name.push_str(&format!("\n<color=255,240,100>{p}</color>"));
                }
                (
                    None,
                    Some(crate::screens::planet_ui::SpaceCard::Std {
                        star,
                        at,
                        size,
                        name,
                        text: ui.lang("FormInfo.ObjOutOfRange").unwrap_or_default(),
                        pic: c.portrait.map(|key| (key, 0)),
                    }),
                )
            }
            (card, _) => (card, space),
        };
        ui.ship_card(card);
        ui.set_space_card(space);
        // Повтор плёнки: вместо нижней панели — пульт `ML.Film`.
        if ui.film_shown() {
            out.extend(ui.film_draw(gfx, now, info.radar, film_radar_step));
        } else {
            // Строка при входе ждёт здесь: экран планеты крупную подсказку прячет.
            if !self.hud_under
                && (self.me.as_ref()).is_some_and(|m| m.landed_on.is_none() && m.docked.is_none())
                && let Some(text) = self.entry_large.take()
            {
                ui.large_message(text);
            }
            out.extend(ui.hud_draw(gfx, now, &info));
        }
        // Оклик ИИ (протокол 25) — окно `ML.Talk` поверх вида системы и панели.
        let talk = self
            .hail
            .as_ref()
            .filter(|_| self.hail_after_film.is_none())
            .map(crate::screens::talk::from_hail);
        if talk.is_some() && ui.exchange_open() {
            let (w, h) = gfx.size();
            Self::rect(gfx, out, 0.0, 0.0, w, h, [0.0, 0.0, 0.0, 0.5]);
            out.extend(ui.exchange_draw(gfx, now));
        } else {
            out.extend(ui.hail_draw(gfx, now, talk.as_ref(), info.radar));
        }
        for p in ui.take_sounds() {
            self.audio.play(&p);
        }
        // Команды, которые панель отдала сама.
        let cmds = ui.take_out();
        self.run_ui(cmds);
        true
    }

    /// Радар и карта используют одну точку предмета в текущем кадре, в том числе при втягивании крюком.
    pub(super) fn radar_item_at(
        &self,
        item: &super::scene::ItemArt,
        me: Option<(f32, f32)>,
        range: f32,
    ) -> Option<(f32, f32)> {
        let (x, y) = self.item_spot(item)?;
        crate::screens::radar::in_range(me, range, x, y).then_some((x, y))
    }

    /// Планета или звезда под мышью в виде системы: планета — круг радиуса графики, она
    /// выигрывает у звезды; звезда — круг радиуса системы (протокол 26). Карточка `InfoPlanet` — у планеты расы или
    /// пиратов, не главной пиратской, в звезде без особой фракции; прочие — `InfoStd` (протокол 28).
    pub(super) fn hover_space(&self, gfx: &Gfx) -> Option<crate::screens::planet_ui::SpaceCard> {
        self.ground_card(gfx, self.ground_under(gfx)?, false)
    }

    /// Планета, звезда или дыра под мышью.
    fn ground_under(&self, gfx: &Gfx) -> Option<Under> {
        // Под окном отчёта об ошибке карточек нет.
        if self.screen != Screen::System || self.planet_active() || self.bug.modal() {
            return None;
        }
        let star = self.star.as_ref()?;
        let (wx, wy) = self.to_world(gfx, self.mouse.0, self.mouse.1);
        let (planets, _) = self.poses();
        for p in &planets {
            let Some(pi) = star.planets.iter().find(|q| q.id == p.id) else {
                continue;
            };
            let r = pi.draw_r() as f32;
            if (wx - p.x).powi(2) + (wy - p.y).powi(2) < r * r {
                return Some(Under::Planet(p.id));
            }
        }
        let r = star.radius;
        if r > 0.0 && wx * wx + wy * wy < r * r {
            return Some(Under::Star);
        }
        self.hole_under(wx, wy).map(|h| Under::Hole(h.id))
    }

    /// Карточка планеты, звезды или дыры; на плёнке (`film`) — по сведениям начала суток.
    fn ground_card(
        &self,
        gfx: &Gfx,
        under: Under,
        film: bool,
    ) -> Option<crate::screens::planet_ui::SpaceCard> {
        use crate::screens::planet_ui::SpaceCard;
        let star = self.star.as_ref()?;
        let hole = match under {
            Under::Planet(id) => {
                let (planets, _) = self.poses();
                let p = planets.iter().find(|p| p.id == id)?;
                let r = star.planets.iter().find(|q| q.id == id)?.draw_r() as f32;
                let morning = self.morning().filter(|_| film).map(|m| &m.info);
                let info = morning.or_else(|| self.stars.iter().find(|s| s.id == star.id))?;
                let o = info.objects.iter().find(|o| o.id == id)?;
                // На плёнке `InfoPlanet` — только без особой фракции и у самой планеты.
                let own = matches!(
                    &o.kind,
                    mv_proto::StarObjectKind::Planet {
                        owner: Some(_),
                        main_pirate: false,
                        faction,
                        ..
                    } if !film || faction.is_empty()
                );
                // Рамка отстоит от шара на 5 точек.
                // Для попадания мыши остаётся радиус самой планеты.
                let side = ((r + 5.0) * 2.0 * self.zoom) as i32;
                return Some(SpaceCard::Planet {
                    star: star.id,
                    planet: id,
                    at: self.card_center(gfx, p.x, p.y),
                    size: (side, side),
                    std: !own || info.faction,
                });
            }
            Under::Star => {
                return Some(SpaceCard::Star {
                    star: star.id,
                    at: self.card_center(gfx, 0.0, 0.0),
                    film: self.film_locks() || self.replay.is_some(),
                });
            }
            Under::Hole(id) => id,
            _ => return None,
        };
        // Запрет прыжка влияет на приказ, но не на подсказку.
        let h = star.holes.iter().find(|h| h.id == hole)?;
        let graph = super::hole_graph(h);
        let ui = self.planet_ui.as_ref()?;
        let (name, text) = hole_labels(self.db.as_ref().map(|d| &d.cfg.main), graph, &|key| {
            ui.lang(key)
        });
        // Рамка дыры — 120×120, во время плёнки — точка. Radius графики задаёт только
        // область наведения.
        let side = if self.playing() {
            0
        } else {
            (120. * self.zoom) as i32
        };
        Some(SpaceCard::Std {
            star: star.id,
            at: self.card_center(gfx, h.x, h.y),
            size: (side, side),
            name,
            text,
            pic: self
                .hole_path(graph)
                .map(|path| (format!("giframe:32:file:{path}"), 0)),
        })
    }

    /// Карточка снаряда `id`.
    fn missile_card(&self, gfx: &Gfx, id: u32) -> Option<crate::screens::planet_ui::SpaceCard> {
        let m = (self.film.as_ref()?.missiles.iter()).find(|m| m.id == id)?;
        let p = self.missile_pose(m)?;
        let ui = self.planet_ui.as_ref()?;
        let star = self.star.as_ref()?;
        let code = m.graph_code();
        let item = |key: &str| {
            ui.lang(&format!("Items.Weapon.Missile.{key}"))
                .unwrap_or_default()
        };
        let mut name = item(&format!("{code}.Name"));
        if !m.special_name.is_empty() {
            name.push(' ');
            name.push_str(&m.special_name);
        }
        let (_, ships) = self.poses();
        let me = self.my_pose(&ships).map(|p| (p.x, p.y));
        let text = if crate::screens::radar::in_range(me, self.radar_range(), p.x, p.y) {
            let ship = |id| {
                star.ships
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| s.name.clone())
            };
            let (kind, id) = m.target;
            let target = match kind {
                1 => ship(id),
                2 => star
                    .items
                    .iter()
                    .find(|it| it.id == id)
                    .and_then(|it| it.info.as_ref()?.name.clone())
                    .or_else(|| ui.lang("FormInfo.ContainerName")),
                3 => ui
                    .lang("Asteroid.Name")
                    .map(|s| s.replace("<Number>", &id.to_string())),
                4 => self
                    .film
                    .as_ref()?
                    .missiles
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| item(&format!("{}.Name", t.graph_code()))),
                _ => None,
            };
            let mut text = missile_lines(code, ship(m.owner), target, &item);
            if let Some(owner) = star
                .ships
                .iter()
                .find(|s| s.id == m.owner)
                .and_then(|s| s.card.as_ref())
                && let Some(row) = missile_readout(m.readout, owner, &item)
            {
                text.push_str("\r\n");
                text.push_str(&row);
            }
            text
        } else {
            ui.lang("FormInfo.ObjOutOfRange").unwrap_or_default()
        };
        Some(crate::screens::planet_ui::SpaceCard::Std {
            star: star.id,
            at: self.card_center(gfx, p.x, p.y),
            // Размера у снаряда нет: карточка вплотную к его точке.
            size: (0, 0),
            name,
            text,
            pic: Some((format!("Bm.Missile.w{code}_2i"), 0)),
        })
    }

    fn under_now(&self, gfx: &Gfx) -> Option<Under> {
        if self.screen != Screen::System || self.planet_active() || self.bug.modal() {
            return None;
        }
        let (wx, wy) = self.to_world(gfx, self.mouse.0, self.mouse.1);
        if let Some((m, _)) = self.missile_under(wx, wy) {
            return Some(Under::Missile(m.id));
        }
        self.ship_under_now(gfx)
            .map(Under::Ship)
            .or_else(|| self.item_under(gfx).map(Under::Item))
            .or_else(|| self.asteroid_under().map(Under::Rock))
            .or_else(|| self.ground_under(gfx))
    }

    /// Кадр наведения ([`Hover::look`]): искать ли под мышью и что нашлось.
    fn hover_look(&mut self, gfx: &Gfx, film: bool) -> Look {
        let (x, y) = self.mouse_at();
        let strip = self.on_scroll_strip(gfx);
        let hail = self.hail_open();
        let cover = match self.planet_ui.as_mut() {
            Some(ui) if !hail => {
                // Сперва радар, напарники и сообщения: сами они тоже картинки и кнопки.
                if ui.hover_passes(x, y) {
                    Cover::Pass
                } else if strip || ui.hud_covers() {
                    Cover::Shut
                } else {
                    Cover::Open
                }
            }
            _ => Cover::Open,
        };
        let look = self.hover.look(Eye {
            frame: self.frame_no,
            film,
            from: self.play_from,
            mouse: self.mouse,
            drag: self.drag.is_some(),
            arrow: self.arrows.contains(&true),
            cover,
            messages: (self.me.as_ref())
                .is_some_and(|m| !m.messages.is_empty() || !m.quests.is_empty()),
        });
        match look {
            // Корабля под мышью больше нет (сел, перестал быть) — в приказах нет и карточки.
            Look::Keep => {
                if !film
                    && let Some(Under::Ship(id)) = self.hover.under
                    && !self.poses().1.iter().any(|p| p.id == id)
                {
                    self.hover.under = None;
                }
            }
            Look::Hide => self.hover.under = None,
            Look::Find => {
                let under = self.under_now(gfx);
                self.hover.found(under);
            }
        }
        look
    }

    /// Карточка объекта: корабля (и Террона «у звезды») или прочая. На плёнке (`film`) у того, чего в начале суток не
    /// было, её нет.
    pub(super) fn card_of(
        &self,
        gfx: &Gfx,
        range: f32,
        under: Under,
        film: bool,
    ) -> (
        Option<ShipCard>,
        Option<crate::screens::planet_ui::SpaceCard>,
    ) {
        use crate::screens::planet_ui::SpaceCard;
        let star = self.star.as_ref().map_or(0, |s| s.id);
        let space = match under {
            Under::Ship(id) => return (self.hover_card(gfx, range, id, film), None),
            Under::Star if self.star_terron().is_some() => {
                return (self.terron_card(gfx, range), None);
            }
            Under::Missile(id) if film && self.fx.fresh.contains(&id) => None,
            Under::Missile(id) => self.missile_card(gfx, id),
            Under::Item(id) => {
                (self.item_card(gfx, id, film)).map(|(info, at, size, far)| SpaceCard::Item {
                    star,
                    at,
                    size,
                    info: Box::new(info),
                    far,
                    film,
                })
            }
            Under::Rock(id) => (self.asteroid_spot(gfx, id)).and_then(|(at, size, pos)| {
                // Картинка карточки — кадр `.gai` астероида с номером = id.
                let pic = (self.star.as_ref())
                    .and_then(|s| s.asteroids.iter().find(|a| a.id == id))
                    .and_then(|a| {
                        let known = self.db.as_ref().and_then(|d| d.image_path(&a.graph));
                        let path = known.or_else(|| {
                            let k = a.graph.strip_prefix("Asteroid.")?;
                            Some(format!("DATA/Asteroid/{k}.gai"))
                        })?;
                        Some((format!("file:{path}"), a.id))
                    });
                let (name, text) = self.asteroid_card(pos)?;
                Some(SpaceCard::Std {
                    star,
                    at,
                    size,
                    name,
                    text,
                    pic,
                })
            }),
            Under::Planet(_) | Under::Star | Under::Hole(_) => self.ground_card(gfx, under, film),
        };
        (None, space)
    }

    /// Карточка плёнки: строится при поиске (`found`), дальше стоит на месте. Имя астероида приходит от сервера — до ответа
    /// карточка ждёт.
    fn film_card(
        &mut self,
        gfx: &Gfx,
        range: f32,
        under: Under,
        found: bool,
    ) -> (
        Option<ShipCard>,
        Option<crate::screens::planet_ui::SpaceCard>,
    ) {
        let waits = matches!(under, Under::Rock(_));
        if found
            || (self.hover.shown.as_ref()).is_none_or(|s| s.under != under || waits && s.empty())
        {
            let (card, space) = self.card_of(gfx, range, under, true);
            self.hover.show(Seen {
                under,
                from: self.play_from,
                card,
                space,
            });
        }
        let seen = self.hover.shown.clone();
        seen.map_or((None, None), |s| (s.card, s.space))
    }

    fn ship_under_now(&self, gfx: &Gfx) -> Option<mv_proto::ShipId> {
        if self.screen != Screen::System || self.planet_active() {
            return None;
        }
        let (_, ships) = self.poses();
        let at = self.to_world(gfx, self.mouse.0, self.mouse.1);
        self.ship_by_order(at, |s| ships.iter().any(|p| p.id == s.id))
            .map(|s| s.id)
    }

    /// Сведения начала суток показанной плёнки.
    pub(super) fn morning(&self) -> Option<&Morning> {
        let f = self.film.as_ref()?;
        (self.mornings.iter().rev()).find(|m| m.day == f.day && m.info.id == f.star)
    }

    /// Запомнить звезду `star`, какой она была до суток `day`: её строка карты и предметы.
    pub(super) fn morning_push(&mut self, star: u32, day: u32) {
        let Some(info) = self.stars.iter().find(|s| s.id == star).cloned() else {
            return;
        };
        let here = self.star.as_ref().filter(|s| s.id == star);
        let items = here.map(|s| s.items.clone()).unwrap_or_default();
        self.mornings.push_back(Morning { day, info, items });
        while self.mornings.len() > crate::screens::settings::live().film_days.max(1) {
            self.mornings.pop_front();
        }
    }

    /// Террон «у звезды», у которой стоит игрок: нынешние данные мира, и на плёнке дня — пусть в записи суток он
    /// ещё летит к звезде.
    pub(super) fn star_terron(&self) -> Option<&mv_proto::ShipInfo> {
        self.me
            .as_ref()?
            .star_terron
            .as_deref()
            .filter(|_| self.replay.is_none())
    }

    /// Карточка Террона «у звезды» при наведении на неё: у центра звезды, объект 300×300; портрет — картинка звезды;
    /// дальше радара — `InfoStd` с портретом самого Террона.
    fn terron_card(&self, gfx: &Gfx, range: f32) -> Option<ShipCard> {
        let t = self.star_terron()?;
        let star = self.star.as_ref()?;
        let mut card = crate::screens::infoship::from_proto(t.card.as_ref()?);
        let me = self.my_pose(&self.poses().1).map(|p| (p.x, p.y));
        let far = far_ship(false, me, range, (0.0, 0.0));
        if !far {
            card.portrait = self
                .db
                .as_ref()
                .and_then(|d| d.image_path(&star.graph))
                .map(|p| format!("file:{p}"));
        }
        let side = (300.0 * self.zoom) as i32;
        Some((
            (card, self.card_center(gfx, 0.0, 0.0), (side, side)),
            t.graph.clone(),
            far.then_some(star.id),
        ))
    }

    /// Чужой корабль `id` дальше радара — по месту на экране.
    fn ship_far(&self, id: u32) -> bool {
        let (_, ships) = self.poses();
        let range = self
            .replay
            .as_ref()
            .map_or_else(|| self.radar_range(), |r| r.range);
        ships.iter().find(|p| p.id == id).is_some_and(|p| {
            far_ship(
                false,
                self.my_pose(&ships).map(|q| (q.x, q.y)),
                range,
                (p.x, p.y),
            )
        })
    }

    /// Номер корабля под мышью.
    pub(super) fn hover_ship_id(&self, gfx: &Gfx) -> Option<mv_proto::ShipId> {
        match self.hover.known(self.mouse) {
            None | Some(Some(Under::Missile(_))) => self.ship_under_now(gfx),
            Some(Some(Under::Ship(id))) => Some(id),
            Some(_) => None,
        }
    }

    /// Карточка напарника под мышью на полосе его значка — только в режиме приказов, нынешняя.
    pub(super) fn partner_card(
        &self,
        gfx: &Gfx,
        partner: Option<(u32, crate::forms::Rect)>,
    ) -> Option<ShipCard> {
        if self.bug.modal() {
            return None;
        }
        let id = partner?.0;
        let s = self.star.as_ref()?.ships.iter().find(|s| s.id == id)?;
        let card = crate::screens::infoship::from_proto(s.card_at(false)?);
        Some((
            crate::screens::infoship::partner_at_center(card, gfx.size()),
            s.graph.clone(),
            None,
        ))
    }

    /// Карточка корабля или станции `id`: данные, графика для портрета, центр и размер на экране;
    /// данные — из `ShipInfo.card`, на плёнке дня (`film`) — на начало суток.
    fn hover_card(&self, gfx: &Gfx, range: f32, id: u32, film: bool) -> Option<ShipCard> {
        let me = self.me.as_ref().map(|m| m.ship);
        let s = self.star.as_ref()?.ships.iter().find(|s| s.id == id)?;
        if film && s.newcomer {
            return None;
        }
        let half = (s.size as f32 * self.zoom / 2.0).max(8.0);
        // Центр объекта для места карточки: `Round` положения (к чётному)
        // минус целый центр вида — не `Trunc`, как у рисования; свой корабль «в центре» бывает на середине ± 1.
        let ships = self.poses().1;
        let pos = ships.iter().find(|q| q.id == s.id)?;
        let at = self.card_center(gfx, pos.x, pos.y);
        let own = Some(s.id) == me;
        // Протокол 22: готовые значения сервера (скан и отношение — для этого игрока); без них — имя и корпус.
        let mut card = match s.card_at(film) {
            Some(c) => crate::screens::infoship::from_proto(c),
            None => crate::screens::infoship::Card {
                name: s.name.clone(),
                open: own,
                hull: s.hull,
                hull_max: s.hull_max,
                bar: 64,
                ..Default::default()
            },
        };
        // В космосе на карточке своего корабля тоже есть строка отношения.
        if own && card.relation.is_none() {
            card.relation = Some(4);
        }
        let side = (half * 2.0) as i32;
        // Станцию рисуем на холсте кадра, а не в квадрате размера корабля.
        let obj = if s.station
            && let Some(frame) = self.ship_frames.get(&s.id)
        {
            ((frame.half[0] * 2.0) as i32, (frame.half[1] * 2.0) as i32)
        } else {
            (side, side)
        };
        Some((
            (card, at, obj),
            s.graph.clone(),
            self.star
                .as_ref()
                .filter(|_| {
                    let mine = self.my_pose(&ships).map(|q| (q.x, q.y));
                    far_ship(own, mine, range, (pos.x, pos.y))
                })
                .map(|star| star.id),
        ))
    }

    /// Левая кнопка — перейти к кораблю либо месту его посадки, правая —
    /// вызвать находящегося в радиусе радара напарника. На плёнке дня левая — на место картинки корабля в
    /// плёнке (нет его там — ничего), правая — ничего. `true` — разговор запрошен.
    pub(super) fn partner_action(&mut self, id: u32, talk: bool) -> bool {
        use mv_proto::PartnerSpot;
        if self.screen != Screen::System
            || self.planet_active()
            || self.replay.is_some()
            || self.hail_open()
        {
            return false;
        }
        let Some(info) = self
            .star
            .as_ref()
            .and_then(|s| s.partners.iter().find(|p| p.id == id))
        else {
            return false;
        };
        if self.film_locks() {
            let at = self
                .film
                .as_ref()
                .filter(|_| !talk)
                .and_then(|f| super::camera::film_spot(f, id, self.frame()));
            if let Some((x, y)) = at {
                self.partner_view(x, y);
            }
            return false;
        }
        let (planets, ships) = self.poses();
        let location = match info.spot {
            PartnerSpot::Away => return false,
            PartnerSpot::Planet(planet) => planets.iter().find(|p| p.id == planet),
            PartnerSpot::Station(station) => ships.iter().find(|s| s.id == station),
            PartnerSpot::Space => ships.iter().find(|s| s.id == id),
        };
        let Some(p) = location else {
            return false;
        };
        if talk {
            if info.spot == PartnerSpot::Space
                && self
                    .my_point()
                    .is_some_and(|m| (p.x - m.0).hypot(p.y - m.1) <= self.radar_range())
            {
                self.play_key("Sound.Talk");
                self.talk_asked = Some(id);
                self.send(mv_proto::Cmd::ShipTalk { ship: id });
                return true;
            }
        } else {
            self.partner_view(p.x.trunc(), p.y.trunc());
        }
        false
    }

    /// Вид — в точку напарника: слежение плёнки снято, три кольца.
    fn partner_view(&mut self, x: f32, y: f32) {
        self.follow = false;
        self.follow_from = Some(i32::from(self.frame()));
        self.cam_moving = false;
        self.camera.set(x, y);
        self.ring_burst(x, y);
    }

    /// Мышь на панели вида системы: `true` — событие ушло панели (под мышью её кнопка).
    pub(super) fn hud_mouse(&mut self, press: Option<&Gfx>) -> bool {
        if self.screen != Screen::System || self.planet_active() {
            return false;
        }
        let (x, y) = (self.mouse.0 as i32, self.mouse.1 as i32);
        let Some(ui) = self.planet_ui.as_mut() else {
            return false;
        };
        let Some(gfx) = press else {
            return ui.hud_mouse_move(x, y);
        };
        if ui.hud_mouse_down() {
            return true;
        }
        // С последнего кадра мышь могла перейти на другую цель, дыру или пустую точку.
        if !self.custom_active() || self.off_map() {
            return false;
        }
        let obj = self.custom_target_under(gfx);
        self.planet_ui
            .as_mut()
            .is_some_and(|ui| ui.custom_click(obj))
    }

    pub(super) fn target_under(&self, gfx: &Gfx) -> Option<u32> {
        use mv_proto::script_ref as r;
        if let Some(id) = self.hover_ship_id(gfx) {
            return Some(r::SHIP | id);
        }
        if let Some(id) = self.item_under(gfx) {
            return Some(r::ITEM | id);
        }
        if let Some(id) = self.asteroid_under() {
            return Some(r::ASTEROID | id);
        }
        match self.hover_space(gfx)? {
            crate::screens::planet_ui::SpaceCard::Planet { planet, .. } => Some(r::PLANET | planet),
            _ => None,
        }
    }

    /// Объект под курсором для своей цели на карте: ракета, то же, что у
    /// [`Game::target_under`], звезда, дыра; 0 — пустое место.
    fn custom_target_under(&self, gfx: &Gfx) -> u32 {
        use crate::screens::planet_ui::SpaceCard;
        use mv_proto::script_ref as r;
        let (wx, wy) = self.to_world(gfx, self.mouse.0, self.mouse.1);
        if let Some((m, _)) = self.missile_under(wx, wy) {
            return r::MISSILE | m.id;
        }
        if let Some(obj) = self.target_under(gfx) {
            return obj;
        }
        if let Some(SpaceCard::Star { star, .. }) = self.hover_space(gfx) {
            return r::STAR | star;
        }
        self.hole_under(wx, wy).map_or(0, |h| r::HOLE | h.id)
    }

    /// Дыра звезды под точкой мира.
    fn hole_under(&self, wx: f32, wy: f32) -> Option<&mv_proto::HoleInfo> {
        (self.star.as_ref()?.holes.iter())
            .find(|h| (wx - h.x).hypot(wy - h.y) < self.hole_radius(h))
    }

    /// Мышь на планете: `true` — событие ушло экрану планеты.
    pub(super) fn planet_mouse(&mut self, down: bool) -> bool {
        if !self.planet_active() {
            return false;
        }
        let (x, y) = (self.mouse.0 as i32, self.mouse.1 as i32);
        if let Some(ui) = self.planet_ui.as_mut() {
            if down {
                ui.mouse_down();
            } else {
                ui.mouse_move(x, y);
            }
        }
        true
    }

    /// Буква на экранах планеты: клавишам экранов — строчная, полю ввода — как набрана, с заглавными.
    pub(super) fn planet_typed(&mut self, c: &str) -> bool {
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.typed = Some(c.to_string());
        }
        let took = self.planet_key(&c.to_lowercase());
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.typed = None;
        }
        took
    }

    /// Клавиша экрана планеты (окно-сообщение, клавиши ангара): `true` — экран клавишу забрал.
    pub(super) fn planet_key(&mut self, k: &str) -> bool {
        if !self.planet_active() {
            return false;
        }
        // Цифры экрана корабля — комплектации, `Ctrl` — запомнить.
        let ctrl = self.mods.ctrl;
        if let Some(ui) = self.planet_ui.as_mut() {
            ui.shift_alt = self.mods.shift || self.mods.alt;
            ui.alt = self.mods.alt;
            ui.ctrl = ctrl;
        }
        // Shift меняет логическую цифру на знак. Без физического кода
        // остаётся логическая клавиша. Alt отсекает сама compl_key.
        let digit = match self.phys_key.as_deref() {
            Some(code) => code.strip_prefix("Digit"),
            None => Some(k),
        };
        let compl = digit
            .filter(|d| d.len() == 1 && k.chars().count() == 1)
            .and_then(|d| self.planet_ui.as_mut()?.compl_key(d.parse().ok()?, ctrl));
        let Some(cmds) = compl.or_else(|| self.planet_ui.as_mut().and_then(|ui| ui.key(k))) else {
            return false;
        };
        self.run_ui(cmds);
        self.sync_space_ship();
        true
    }

    /// Экран корабля в космосе закрылся сам (Esc, Enter) — флаг снять.
    pub(super) fn sync_space_ship(&mut self) {
        if self.space_ship && self.planet_ui.as_ref().is_none_or(|u| !u.is_open()) {
            self.space_ship = false;
        }
        // Экран сканера закрыт (Esc) — снять; только что пришедший ещё не открыт.
        if self.scan.is_some()
            && !self.scan_new
            && self.planet_ui.as_ref().is_none_or(|u| !u.is_scan())
        {
            self.scan = None;
        }
    }

    /// Esc на планете снимает окно количества или закрывает экран корабля; закрывать нечего — меню игры.
    pub(super) fn planet_escape(&mut self) -> bool {
        if !self.planet_active() {
            return false;
        }
        let closed = self.planet_ui.as_mut().is_some_and(|ui| ui.escape());
        if !closed {
            self.menu_req = true;
        }
        // Esc посреди «продать всё» — продажа идёт дальше.
        let cmds = self
            .planet_ui
            .as_mut()
            .map(PlanetUi::take_esc_out)
            .unwrap_or_default();
        if !cmds.is_empty() {
            self.run_ui(cmds);
        }
        self.sync_space_ship();
        true
    }

    /// Все картинки экранов планеты загружены.
    pub(super) fn planet_settled(&self) -> bool {
        self.planet_ui.as_ref().is_none_or(PlanetUi::settled)
    }
}

/// Первый экран посадки — правительство: отношение «война» или главная пиратская планета.
/// Имя и описание берутся из одного блока графики, запасной ключ у каждого свой.
fn hole_labels(
    main: Option<&mv_data::cfg::BlockPar>,
    graph: &str,
    lang: &dyn Fn(&str) -> Option<String>,
) -> (String, String) {
    let block = main.and_then(|d| d.block(&format!("Data.SE.{graph}")));
    let field = |key: &str, fallback: &str| {
        lang(block.and_then(|b| b.get(key)).unwrap_or(fallback)).unwrap_or_default()
    };
    (
        field("NamePath", "FormInfo.HoleName"),
        field("TextPath", "FormInfo.HoleText"),
    )
}

fn missile_lines(
    code: &str,
    owner: Option<String>,
    target: Option<String>,
    item: &dyn Fn(&str) -> String,
) -> String {
    // Имена — цветом выделения.
    let named = |key: &str, name: &str| {
        item(key).replace("<Name>", &format!("<color=255,240,100>{name}</color>"))
    };
    let mut lines = vec![item(&format!("{code}.Text"))];
    if let Some(owner) = owner {
        lines.push(named("TextFrom", &owner));
    }
    lines.push(target.map_or_else(|| item("TextNoTarget"), |name| named("TextTarget", &name)));
    lines.retain(|s| !s.is_empty());
    lines.join("\r\n")
}

/// Числа открыты только при видимом владельце. Без артефакта строки нет.
fn missile_readout(
    readout: Option<(i32, i32, i32)>,
    owner: &mv_proto::ShipCard,
    item: &dyn Fn(&str) -> String,
) -> Option<String> {
    owner.scan?;
    let (speed, lo, hi) = readout?;
    let (speed, damage) = if owner.open {
        (speed.to_string(), format!("{lo}-{hi}"))
    } else {
        ("???".into(), "???".into())
    };
    let speed = item("TextSpeed").replace("<Speed>", &speed);
    let damage = item("TextDamage").replace("<Damage>", &damage);
    Some(format!("{speed}, {damage}"))
}

fn first_is_gov(war: bool, main_pirate: bool) -> bool {
    war || main_pirate
}

/// Экран планеты открылся снова (выход из ангара, «Закрыть», кнопка «Планета»): при «войне» и на главной пиратской —
/// сразу правительство. У станции и необитаемой планеты — нет.
fn gov_redirect(screen: &str, gov_first: bool, station_or_wild: bool) -> bool {
    screen == "Planet" && gov_first && !station_or_wild
}

/// Чужой корабль дальше радара. Террон — как все: ему прощается только гипер, когда он стоит у звезды.
fn far_ship(own: bool, me: Option<(f32, f32)>, range: f32, p: (f32, f32)) -> bool {
    !own && !crate::screens::radar::in_range(me, range, p.0, p.1)
}
