//! Места событий кодов действий на экранах: вход и выход 24…29, сканер 16 и
//! 18, карточки 49…51, подсветка цели 58…60, аркадный бой 55 и 56, своя цель на карте 53 и 54.
//!
//! Экраны — у клиента: о показе и закрытии он сообщает командой (`Command::Form`, `Command::ShipForm`,
//! `Command::ScanClose`), карточку под курсором — `Command::Card`, предмет в руке — `Command::Usability` (ответ —
//! [`Player::usable`]), объект под курсором своей цели — `Command::CustomTarget` (ответ — [`Player::custom_target`]).
//!
//! Решения движка: «ожидание расчёта» перед 25 не нужно — команда приходит между сутками; 25 экрана системы — по
//! команде клиента.

use crate::Reject;
use crate::model::*;
use crate::scripts::events::*;
use crate::scripts::{REF_HOLE, REF_ITEM, REF_PLANET, REF_SHIP, REF_STAR};
use mv_script::Value;
use serde::{Deserialize, Serialize};

/// Вид экрана общего правила в `Command::Form`.
pub const FORM_SYSTEM: u8 = 0;
pub const FORM_PLANET: u8 = 1;
pub const FORM_DEAD_PLANET: u8 = 2;
pub const FORM_SHOP: u8 = 3;
pub const FORM_MARKET: u8 = 4;
pub const FORM_HANGAR: u8 = 5;
pub const FORM_INFO_CENTER: u8 = 6;
pub const FORM_JOURNAL: u8 = 7;
pub const FORM_RATING: u8 = 8;
pub const FORM_GOV: u8 = 9;
pub const FORM_RUINS_TALK: u8 = 10;
pub const FORM_TEXT_QUEST: u8 = 11;
pub const FORM_GALAXY_MAP: u8 = 12;
/// Окно разговора в космосе показано заново (значок объекта, камера, сдвиг карты): 25 и 24 игроку и собеседнику; при
/// торговле — рынок показан заново (отмена окна количества, отказ при продаже): 25 и 24 игроку.
pub const FORM_TALK: u8 = 13;

/// Имя описания `ML` экрана по номеру события экрана — итог `CurrentForm()` внутри его событий 24 / 25.
fn form_name(form: u8) -> Option<&'static str> {
    Some(match form {
        FORM_SYSTEM => "StarMap",
        FORM_PLANET => "Planet",
        FORM_DEAD_PLANET => "PlanetNO",
        FORM_SHOP => "EquipmentShop",
        FORM_MARKET => "GoodsShop",
        FORM_HANGAR => "Hangar",
        FORM_INFO_CENTER => "Info",
        FORM_JOURNAL => "Journal",
        FORM_RATING => "Rating",
        FORM_GOV => "Gov",
        FORM_RUINS_TALK => "RuinsTalk",
        FORM_TEXT_QUEST => "PlanetQuest",
        FORM_GALAXY_MAP => "Galaxy",
        _ => return None,
    })
}

/// Экран места (планеты, станции, мостика): у игрока открыт один, следующий открывается после закрытия прежнего.
fn place_screen(form: u8) -> bool {
    matches!(
        form,
        FORM_PLANET
            | FORM_DEAD_PLANET
            | FORM_SHOP
            | FORM_MARKET
            | FORM_HANGAR
            | FORM_INFO_CENTER
            | FORM_GOV
            | FORM_RUINS_TALK
    )
}

/// Экраны игрока, о которых сообщил его клиент. Незакрытое мир закрывает сам, а
/// закрытию неоткрытого не верит: коды модов кладут на входе в магазин служебный предмет и снимают его на выходе. В сейв
/// не пишется.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screens {
    /// Открытый экран места ([`place_screen`]).
    place: Option<u8>,
    /// Экран места, который мир закрыл сам: сообщение клиента о закрытии ещё придёт, второго события не будет.
    shut: Option<u8>,
    /// Экран текстового квеста открыт; закрыт миром.
    quest: bool,
    quest_shut: bool,
    /// Корабль в сканере.
    scan: Option<ShipId>,
    /// Чужой корабль на экране корабля: станция, транклюкатор, показанный скриптом.
    other: Option<ShipId>,
}

/// Экран корабля в `Command::ShipForm`: открыт, закрыт, открыт заново после действия, «взять со склада в руку».
pub const SHIP_FORM_OPEN: u8 = 0;
pub const SHIP_FORM_CLOSE: u8 = 1;
pub const SHIP_FORM_AGAIN: u8 = 2;
pub const SHIP_FORM_HAND: u8 = 3;

/// Карточка в `Command::Card`: предмет, строка сведений, корабль, звезда.
pub const CARD_ITEM: u8 = 0;
pub const CARD_INFO: u8 = 1;
pub const CARD_SHIP: u8 = 2;
pub const CARD_STAR: u8 = 3;

/// Режим своей цели на карте; в сейв не пишется.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomTarget {
    /// Кто: предмет (ссылка) или вид сведений игрока.
    pub item: u32,
    pub info_kind: String,
    pub radius: f64,
    pub cursor_ok: String,
    pub cursor_no: String,
    pub text_ok: String,
    pub text_far: String,
    pub text_fail: String,
    pub color: [i32; 3],
    /// Последняя проверка курсора: объект и «можно».
    pub last: Option<(u32, bool)>,
}

const MASK: u32 = 0xF000_0000;

fn none() -> Value {
    Value::Dword(0)
}

impl World {
    fn player_ship(&self, player: PlayerId) -> Option<ShipId> {
        self.players.get(&player).map(|p| p.ship)
    }

    pub(crate) fn form_event(&mut self, sid: ShipId, open: bool) {
        let ev = if open {
            ON_ENTERING_FORM
        } else {
            ON_LEAVING_FORM
        };
        let ui = self.ui_owner;
        if self.players.len() > 1 {
            self.ui_owner = self.player_of_ship(sid).or(ui);
        }
        self.ship_note(sid, ev, none(), none(), 0);
        self.ui_owner = ui;
    }

    /// Игрок стоит на планете, у станции или на мостике — экранам места есть где открыться.
    fn at_place(&self, sid: ShipId) -> bool {
        (self.ships.get(&sid)).is_some_and(|s| s.planet.is_some() || s.docked.is_some())
            || self.bridge_mode(sid) > 0
    }

    /// Может ли у игрока корабля `sid` быть открыт экран `form` (имя описания `ML`): экран места — только на месте,
    /// инфоцентр моды открывают и в космосе.
    pub(crate) fn form_possible(&self, sid: ShipId, form: &str) -> bool {
        let place = (0..=FORM_TALK)
            .find(|&k| form_name(k) == Some(form))
            .is_some_and(|k| place_screen(k) && k != FORM_INFO_CENTER);
        !place || self.at_place(sid)
    }

    /// Закрытие экрана `form` от клиента: слать ли 25. Экран места — только открытый; у экрана планеты 25 бывает и без 24. Уже закрытый миром — нет.
    fn screen_left(&mut self, player: PlayerId, sid: ShipId, form: u8) -> bool {
        let shop = form == FORM_SHOP && self.bridge_shop(sid).is_some();
        let Some(k) = self.players.get_mut(&player).map(|p| &mut p.screens) else {
            return true;
        };
        if form == FORM_TEXT_QUEST {
            k.quest = false;
            return !std::mem::take(&mut k.quest_shut);
        }
        if !place_screen(form) {
            return true;
        }
        if k.place == Some(form) {
            k.place = None;
            return true;
        }
        if k.shut == Some(form) {
            k.shut = None;
            return false;
        }
        form == FORM_PLANET || shop
    }

    /// Закрыть экран места игрока без его клиента: 25 с именем экрана, на вопросы кодов отвечает мир.
    fn place_screen_shut(&mut self, player: PlayerId, sid: ShipId) {
        let Some(form) = self.players.get(&player).and_then(|p| p.screens.place) else {
            return;
        };
        let modal = std::mem::take(&mut self.modal.on);
        let _ = self.form_command(player, sid, form, false);
        self.modal.on = modal;
        self.place_screen_gone(player, form);
    }

    /// Экран места `form` игрока закрыл мир.
    fn place_screen_gone(&mut self, player: PlayerId, form: u8) {
        if let Some(k) = self.players.get_mut(&player).map(|p| &mut p.screens) {
            (k.place, k.shut) = (None, Some(form));
        }
    }

    /// Магазин игрока `player` закрыл мир (мостик закрыт, игрок ушёл).
    pub(crate) fn shop_screen_gone(&mut self, player: PlayerId) {
        if (self.players.get(&player)).is_some_and(|p| p.screens.place == Some(FORM_SHOP)) {
            self.place_screen_gone(player, FORM_SHOP);
        }
    }

    /// Начало и конец суток: корабль улетает или уже не на месте, а экран места не закрыт — закрывает мир.
    pub(crate) fn place_screens_day(&mut self) {
        let open: Vec<(PlayerId, ShipId, u8)> = (self.players.values())
            .filter_map(|p| Some((p.id, p.ship, p.screens.place?)))
            .collect();
        for (player, sid, form) in open {
            // Взлёт под замком приказов — тоже отлёт: «экран при этом не остаётся».
            let leaving = (self.ships.get(&sid)).is_some_and(|s| {
                (s.planet.is_some() || s.docked.is_some())
                    && (s.order.kind == OrderKind::TakeOff || self.locked_takeoff(sid))
            });
            if leaving || form != FORM_INFO_CENTER && !self.at_place(sid) {
                self.place_screen_shut(player, sid);
            }
        }
    }

    /// Игрок ушёл из партии: магазин и сканер закрываются — на выходе коды модов возвращают взятое; прочее забыто.
    pub(crate) fn screens_gone(&mut self, player: PlayerId, sid: ShipId) {
        let modal = std::mem::take(&mut self.modal.on);
        // Сетка магазина остаётся: вернувшемуся игроку место не «первое» ([`World::shop_kept`]).
        if (self.players.get(&player)).is_some_and(|p| p.screens.place == Some(FORM_SHOP)) {
            self.form_now = form_name(FORM_SHOP);
            self.form_event(sid, false);
            self.form_now = None;
        }
        self.scan_shut(player, sid);
        self.modal.on = modal;
        if let Some(p) = self.players.get_mut(&player) {
            p.screens = Screens::default();
            // Экран корабля станции или своего транклюкатора освобождается.
            p.ship_screen = None;
        }
    }

    /// Текстовый квест кончился: 25 его экрана — пока мир ещё не изменён исходом.
    pub(crate) fn quest_screen_left(&mut self, player: PlayerId, sid: ShipId) {
        let Some(k) = self.players.get_mut(&player).map(|p| &mut p.screens) else {
            return;
        };
        if !std::mem::take(&mut k.quest) {
            return;
        }
        k.quest_shut = true;
        let form = std::mem::replace(&mut self.form_now, form_name(FORM_TEXT_QUEST));
        self.form_event(sid, false);
        self.form_now = form;
    }

    /// Событие `ev` кораблю `ship` на экране сканера с кораблём `target` у игрока корабля `sid`: `CurrentForm()` и
    /// `FormCurShip()` знает мир, хозяин меняемых кнопок — тот, кто сканирует; он же `Player()` кодов. Коды
    /// корабля другого игрока идут, как всегда, от имени того игрока: у них его данные мода, а картинки —
    /// у сканирующего.
    fn scan_event(&mut self, sid: ShipId, target: ShipId, ship: ShipId, ev: u8, o1: Value) {
        let form = self.form_now.replace("Scaner");
        let shown = self.form_ship.replace(target);
        let speaker = self.script_speaker.replace(sid);
        let ui = self.ui_owner;
        if self.players.len() > 1 {
            self.ui_owner = self.player_of_ship(sid).or(ui);
        }
        self.ship_note(ship, ev, o1, none(), 0);
        self.ui_owner = ui;
        self.script_speaker = speaker;
        self.form_ship = shown;
        self.form_now = form;
    }

    /// Сканер игрока закрыт: 25 сканируемому.
    fn scan_shut(&mut self, player: PlayerId, sid: ShipId) {
        let scan = (self.players.get_mut(&player)).and_then(|p| p.screens.scan.take());
        if let Some(t) = scan {
            self.with_garrison(sid, t, |w| w.scan_event(sid, t, t, ON_LEAVING_FORM, none()));
        }
    }

    /// Может ли корабль `ship` быть на экране корабля или сканере игрока: свой, станции, показанный скриптом,
    /// сканируемый. Прочий номер — не от нашего клиента.
    fn screen_ship(&self, player: PlayerId, sid: ShipId, ship: ShipId) -> bool {
        ship == sid
            || self.station_screen(sid) == Some(ship)
            || (self.players.get(&player))
                .is_some_and(|p| [p.screens.other, p.screens.scan].contains(&Some(ship)))
    }

    /// Корабль, который бывает у игрока под мышью: свой напарник, корабль на том же месте или в космосе той же звезды — и
    /// дальше радара, событие 50 там то же, — и Террон «у звезды».
    fn card_ship_seen(&self, sid: ShipId, id: ShipId) -> bool {
        let (Some(i), Some(k)) = (self.ships.get(&sid), self.ships.get(&id)) else {
            return false;
        };
        let here = i.planet.is_some() && i.planet == k.planet
            || i.docked.is_some() && (i.docked == k.docked || i.docked == Some(id));
        let space = |s: &Ship| crate::targets::in_space(s);
        sid == id
            || k.ai.partner == sid
            || here
            || space(i) && i.star == k.star && (space(k) || self.star_terron(i.star) == Some(id))
    }

    /// Экран системы открыт заново: приказ игрока снят, если его цель — корабль
    /// в другой звезде, нет двигателя или бака, скорость ≤ 0 (кроме «телепорта»). Вне обычного космоса проверки нет.
    fn recheck_order(&mut self, sid: ShipId) {
        use crate::speed::{ENGINE, TANK};
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        if s.hyper || s.planet.is_some() || s.docked.is_some() {
            return;
        }
        let target = match s.order.kind {
            OrderKind::None => return,
            OrderKind::Follow => Some(s.order.obj),
            OrderKind::Land if s.order.obj & OBJ_SHIP_BIT != 0 => Some(s.order.obj & !OBJ_SHIP_BIT),
            _ => None,
        };
        let away = target
            .and_then(|t| self.ships.get(&t))
            .is_some_and(|t| t.star != s.star);
        let has = |kind| (s.gear.equipment.iter()).any(|i| i.kind == kind && i.installed);
        let stuck = s.speed <= 0.0 && s.order.kind != OrderKind::Teleport;
        if (away || !has(ENGINE) || !has(TANK) || stuck)
            && let Some(s) = self.ships.get_mut(&sid)
        {
            s.order.clear();
        }
    }

    /// Экран корабля `ship` у игрока `me` перестроился после «предмет на предмет» над трюмом или корпусом и после стопки
    /// склада, положенной на негодный ей предмет трюма: перестройку даёт только обычное действие руки,
    /// а итог событий знает мир — клиент о ней здесь не сообщает. Закрытие старого экрана — до 26
    /// ([`World::ship_form_reopened`]); в гипере и поверх аркады — простая перерисовка.
    pub(crate) fn ship_form_rebuilt(&mut self, me: ShipId, ship: ShipId) {
        let Some(s) = self.ships.get(&me) else {
            return;
        };
        if s.hyper || self.arcade_equip.contains_key(&me) {
            return;
        }
        self.refresh(ship);
        self.ship_form_reopened(me, ship);
        self.form_now = None;
    }

    /// Шаги перестройки экрана корабля `ship` после пересчёта: дела закрытия, в обычном космосе — 25 экрана системы, затем 26.
    fn ship_form_reopened(&mut self, me: ShipId, ship: ShipId) {
        self.form_now = Some("Ship");
        self.ship_form_left(me);
        let space = (self.ships.get(&me))
            .is_some_and(|s| s.planet.is_none() && s.docked.is_none() && !s.hyper);
        if space && !self.arcade_equip.contains_key(&me) {
            self.form_now = form_name(FORM_SYSTEM);
            self.form_event(me, false);
        }
        self.form_now = Some("Ship");
        self.ship_form_event(me, ship, SHIP_FORM_AGAIN);
    }

    /// Экран корабля игрока `me` закрыт или перестраивается: далёкий прыжок снят, код дня всех привязок игрока
    /// — чей бы корабль ни был на экране, — склад отсортирован, сообщения о складах обновлены.
    fn ship_form_left(&mut self, me: ShipId) {
        if let Some(p) = self.player_of_ship(me) {
            self.drop_far_jump(p);
        }
        self.player_script_days(me);
        self.storage_screen_closed(me);
    }

    /// Экран корабля `ship` у игрока `sid`: открытие — 24 кораблю экрана и 27 игроку, если это не он; закрытие —
    /// 25 и 28; заново после действия — 26 и 29; «взять со склада в руку» — только 26.
    pub(crate) fn ship_form_event(&mut self, sid: ShipId, ship: ShipId, mode: u8) {
        let (own, other) = match mode {
            SHIP_FORM_OPEN => (ON_ENTERING_FORM, ON_ENTERING_OTHER_SHIP),
            SHIP_FORM_CLOSE => (ON_LEAVING_FORM, ON_LEAVING_OTHER_SHIP),
            SHIP_FORM_AGAIN => (ON_RE_ENTERING_FORM, ON_RE_ENTERING_OTHER_SHIP),
            _ => (ON_RE_ENTERING_FORM, u8::MAX),
        };
        self.ship_note(ship, own, none(), none(), 0);
        if ship != sid && other != u8::MAX {
            self.ship_note(sid, other, none(), none(), 0);
        }
    }

    /// Экран сканера. В космосе `right` различает две кнопки мыши. Из ангара клиент
    /// присылает обычный `Scan` и для кораблей гарнизона, и для остальных соседей.
    pub(crate) fn scan_open(
        &mut self,
        sid: ShipId,
        target: ShipId,
        right: bool,
    ) -> Result<(), Reject> {
        let me = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if let Some(place) = me.docked.or(me.planet) {
            if me.hyper
                || !self
                    .hangar_ships(sid, place)
                    .any(|s| s.id == target && s.hangar_scan_allowed())
            {
                return Err(Reject::ScanImpossible);
            }
            self.hangar_left_for_scan(sid);
        } else {
            self.check_space_scan(sid, target, right)?;
        }
        self.with_garrison(sid, target, |w| w.start_scan(sid, target));
        Ok(())
    }

    /// Скан из ангара — смена экрана: 25 ангара — раньше 16, сообщение клиента о
    /// закрытии второго не даст. Возврат из сканера клиент сообщает открытием ангара (24).
    fn hangar_left_for_scan(&mut self, sid: ShipId) {
        let open = (self.players.values())
            .find(|p| p.ship == sid && p.screens.place == Some(FORM_HANGAR))
            .map(|p| p.id);
        if let Some(player) = open {
            let _ = self.form_command(player, sid, FORM_HANGAR, false);
            self.place_screen_gone(player, FORM_HANGAR);
        }
    }

    /// В космосе решение о скане может изменить событие 18 игрока.
    fn check_space_scan(&mut self, sid: ShipId, target: ShipId, right: bool) -> Result<(), Reject> {
        let mut can = if right {
            self.scan_gate_right(sid, target)?
        } else {
            self.scan_gate(sid, target)?
        };
        let own = target == sid || (right && self.own_drone(sid, target));
        // При сверхсканере событие «можно ли сканировать» не рассылается.
        if !own && !self.ships.get(&sid).is_some_and(|s| self.super_scan(s)) {
            can = self.ship_event_or(
                sid,
                ON_SCAN_POSSIBILITY,
                Value::Dword(REF_SHIP | target),
                i32::from(can),
            ) != 0;
        }
        if !can {
            return Err(if right {
                Reject::ScanRefused
            } else {
                Reject::ScanImpossible
            });
        }
        if right && !own && self.scan_banned(sid, target) {
            return Err(Reject::ScanImpossible);
        }
        Ok(())
    }

    fn start_scan(&mut self, sid: ShipId, target: ShipId) {
        // Прежний скан клиент закрывает раньше, чем открывает новый; не закрыл — закрывает мир.
        let player = self.player_of_ship(sid);
        if let Some(p) = player {
            self.scan_shut(p, sid);
        }
        // Экран системы закрывается под сканером: сначала его 25; ангар закрыт
        // раньше ([`Self::hangar_left_for_scan`]).
        if (self.ships.get(&sid)).is_some_and(|s| s.planet.is_none() && s.docked.is_none()) {
            self.form_now = form_name(FORM_SYSTEM);
            self.form_event(sid, false);
            self.form_now = None;
        }
        if let Some(p) = player.and_then(|p| self.players.get_mut(&p)) {
            p.screens.scan = Some(target);
        }
        self.scan_event(sid, target, sid, ON_SCAN, Value::Dword(REF_SHIP | target));
        self.scan_event(sid, target, target, ON_ENTERING_FORM, none());
        // Экран корабля в сканере показывает портрет капитана: лицо — при первом показе.
        self.pick_face(target, sid);
        let hull = |s: &Ship| {
            s.gear
                .equipment
                .iter()
                .any(|i| i.kind == crate::speed::HULL)
        };
        if self.ships.get(&target).is_some_and(hull) {
            self.normalize_places(target);
        }
    }

    /// Рассылка К с итогом; без кодов — параметр как был.
    fn ship_event_or(&mut self, sid: ShipId, ev: u8, o1: Value, param: i32) -> i32 {
        if !self.act_ready() {
            return param;
        }
        self.ship_event(sid, ev, o1, none(), param)
    }

    /// Предмет именно показанного экрана. При смене владельца старая карточка уже недействительна.
    fn card_item(&self, sid: ShipId, ship: ShipId, place: u32, id: u32) -> Option<(u8, String)> {
        if id == 0 {
            return None;
        }
        let me = self.ships.get(&sid)?;
        let item = match (ship, place & MASK) {
            (_, _) if ship != 0 && place == 0 => self.screen_item(sid, ship, id)?,
            (0, REF_STAR) if place == REF_STAR | me.star && crate::targets::in_space(me) => {
                let i = self
                    .stars
                    .get(&me.star)?
                    .items
                    .iter()
                    .find(|i| i.id == id)?;
                return Some((i.kind, i.config_name.clone()));
            }
            (0, REF_PLANET) if me.planet == Some(place & !MASK) => {
                let pid = place & !MASK;
                let planet = self.planets.get(&pid)?;
                if self.wild_planet(sid) == Ok(pid) {
                    self.finds_for(sid, pid)
                        .into_iter()
                        .map(|f| &planet.finds[f.index].item)
                        .chain(self.probes_over(sid, pid).into_iter().map(|(_, _, i)| i))
                        .chain(
                            me.gear
                                .equipment
                                .iter()
                                .filter(|i| i.kind == crate::storage_page::SATELLITE),
                        )
                        .find(|i| i.id == id)?
                } else {
                    planet.shop.iter().find(|i| i.id == id)?
                }
            }
            (0, REF_SHIP) if me.docked == Some(place & !MASK) => self
                .ships
                .get(&(place & !MASK))?
                .shop
                .iter()
                .find(|i| i.id == id)?,
            _ => return None,
        };
        Some((item.kind, item.name.clone()))
    }

    /// Карточка под курсором: до построения текста, итог отбрасывается.
    fn card_event(
        &mut self,
        sid: ShipId,
        kind: u8,
        id: u32,
        ship: ShipId,
        place: u32,
    ) -> Result<(), Reject> {
        match kind {
            CARD_ITEM => {
                let (k, name) = self
                    .card_item(sid, ship, place, id)
                    .ok_or(Reject::NoTarget)?;
                let f = Fire::new(ON_SHOWING_ITEM_INFO, Value::Dword(place), none(), 0);
                self.link_event(id, ship, f.clone());
                self.data_event((k, &name, id), ship, f);
            }
            CARD_INFO => {
                if place != 0
                    || !self
                        .ships
                        .get(&ship)
                        .is_some_and(|s| s.ai.infos.iter().any(|i| i.id == id && !i.deleted))
                {
                    return Err(Reject::NoTarget);
                }
                let f = Fire::bare(ON_SHOWING_ITEM_INFO, 0);
                self.info_event(ship, id, f);
            }
            CARD_SHIP if self.ships.contains_key(&id) => {
                self.ship_event(id, ON_SHOWING_SHIP_INFO, none(), none(), 0);
            }
            CARD_STAR if self.stars.contains_key(&id) => {
                self.ship_event(
                    sid,
                    ON_SHOWING_STAR_INFO,
                    Value::Dword(REF_STAR | id),
                    none(),
                    0,
                );
            }
            _ => return Err(Reject::NoTarget),
        }
        Ok(())
    }

    /// Подсветка целей экрана корабля `ship`: в руке предмет `hand` или товар `goods` (`kind`, число). Каждый код
    /// — отдельно с 0; цель подсвечена по первому итогу > 0. Цель с признаком «нельзя выбросить» не подсвечивается.
    pub(crate) fn usable_targets(
        &mut self,
        ship: ShipId,
        hand: Option<GearItem>,
        goods: Option<(u8, u32)>,
    ) -> Vec<u32> {
        let Some(s) = self.ships.get(&ship) else {
            return Vec::new();
        };
        let targets: Vec<GearItem> = s
            .gear
            .equipment
            .iter()
            .filter(|i| i.installed || i.kind == crate::speed::HULL)
            .filter(|i| !i.no_drop)
            .cloned()
            .collect();
        let ready = self.act_ready();
        let mut out = Vec::new();
        for t in targets {
            if hand.as_ref().is_some_and(|h| h.id == t.id) {
                continue;
            }
            let hull = t.kind == crate::speed::HULL;
            let yes = |r: i32| r > 0;
            let mut lit = false;
            if let Some(h) = &hand {
                // 1. Ремонт и микромодуль — без событий.
                lit = h.kind == crate::shipcmd::implant::MODULE && self.module_fits(h, &t);
                if !lit && ready {
                    let f = Fire::new(
                        ON_CHECKING_USABILITY,
                        Value::Dword(REF_ITEM | t.id),
                        none(),
                        0,
                    );
                    lit = yes(self.data_event((h.kind, &h.name, h.id), ship, f.clone()))
                        || yes(self.link_event(h.id, ship, f));
                }
                if !lit && ready {
                    let f = Fire::new(
                        ON_CHECKING_USABILITY2,
                        Value::Dword(REF_ITEM | h.id),
                        none(),
                        0,
                    );
                    lit = (!hull && yes(self.data_event((t.kind, &t.name, t.id), ship, f.clone())))
                        || yes(self.link_event(t.id, ship, f));
                }
                // 5. Цистерна на бак, совместимый слот — без событий.
                if !lit && !hull {
                    let weapon = crate::shipcmd::is_weapon;
                    lit = (h.kind == crate::item_look::CISTERN && t.kind == crate::speed::TANK)
                        || h.kind == t.kind
                        || (weapon(h.kind) && weapon(t.kind));
                }
            } else if let Some((kind, n)) = goods
                && ready
            {
                let f = Fire::new(
                    ON_CHECKING_USABILITY_GOODS,
                    Value::Int(i32::from(kind)),
                    Value::Int(i32::try_from(n).unwrap_or(i32::MAX)),
                    0,
                );
                lit = yes(self.link_event(t.id, ship, f));
            }
            if lit {
                out.push(t.id);
            }
        }
        out
    }

    /// Событие 55 `OnStartAB`: бой собран — игроку, объект 1 — его корабль в бою.
    pub fn arcade_start_event(&mut self, owner: ShipId) {
        self.ai
            .ab
            .player_mods
            .insert(owner, crate::arcade::DEFAULT_MODS);
        self.ship_note(
            owner,
            ON_START_AB,
            Value::Dword(REF_SHIP | owner),
            none(),
            0,
        );
    }

    /// Событие 56 `OnABItemDrop`: трофей `it` аркадного боя — игроку до того, как предмет лёг в корабль. На время
    /// события предмет вне кораблей; код мог его забрать — тогда `None`.
    pub(crate) fn arcade_trophy_event(&mut self, owner: ShipId, it: GearItem) -> Option<GearItem> {
        if !self.act_ready() {
            return Some(it);
        }
        let id = it.id;
        self.ai.script_items.insert(id, it);
        self.ship_event(
            owner,
            ON_AB_ITEM_DROP,
            Value::Dword(REF_ITEM | id),
            none(),
            0,
        );
        self.ai.script_items.remove(&id)
    }

    /// Полный пересчёт показателей корабля, чей экран открыт или закрыт. Корабль без снаряжения (старые слепки) держит
    /// скорость слепка.
    fn recount_shown(&mut self, ship: ShipId) {
        if self.ships.get(&ship).is_some_and(|s| !s.gear.is_empty()) {
            self.refresh_without_slots(ship);
        }
    }

    /// Команды экранов (см. шапку модуля).
    pub(crate) fn screen_command(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        cmd: &crate::Command,
    ) -> Option<Result<(), Reject>> {
        use crate::Command as C;
        Some(match *cmd {
            C::Form {
                form: FORM_TALK, ..
            } => {
                let trade = (self.players.get(&player))
                    .and_then(|p| p.ship_talk.as_ref())
                    .is_some_and(|t| t.trade);
                if trade {
                    // Идёт торговля: отмена окна количества или отказ при продаже — рынок переоткрыт.
                    self.market_reopened(sid);
                } else if let Some(k) = self.talk_window(player) {
                    self.talk_form_events(sid, k, false);
                    self.talk_form_events(sid, k, true);
                }
                Ok(())
            }
            C::Form { form, open } => self.form_command(player, sid, form, open),
            C::ShipForm { ship, mode } => {
                // Свой корабль, станция или показанный скриптом; закрыть можно и тот, что был открыт.
                let was = (self.players.get(&player)).and_then(|p| p.screens.other);
                if ship != sid
                    && self.station_screen(sid) != Some(ship)
                    && !(mode == SHIP_FORM_CLOSE && was == Some(ship))
                {
                    return Some(Err(Reject::NoTarget));
                }
                if let Some(p) = self.players.get_mut(&player) {
                    p.screens.other = (mode != SHIP_FORM_CLOSE && ship != sid).then_some(ship);
                }
                self.shop_left_for(sid, mode == SHIP_FORM_OPEN);
                self.form_now = Some("Ship");
                // Перестройка — сперва закрытие старого экрана, своего 25 у неё нет.
                if mode == SHIP_FORM_AGAIN {
                    self.recount_shown(ship);
                    self.ship_form_reopened(sid, ship);
                } else {
                    self.ship_form_event(sid, ship, mode);
                }
                self.form_now = None;
                // Показ, закрытие и перестройка экрана — пересчёт корабля экрана.
                if matches!(mode, SHIP_FORM_OPEN | SHIP_FORM_CLOSE | SHIP_FORM_AGAIN) {
                    self.recount_shown(ship);
                }
                if mode == SHIP_FORM_CLOSE {
                    self.ship_form_left(sid);
                }
                if mode == SHIP_FORM_CLOSE
                    && self.ships.get(&ship).is_some_and(|s| s.ai.drone.is_some())
                    && let Some(p) = self.players.get_mut(&player)
                    && p.ship_screen == Some(ship)
                {
                    p.ship_screen = None;
                }
                Ok(())
            }
            C::ScanClose { ship } => {
                // Только свой последний скан: номер любого корабля запускал бы коды модов от его имени. Лишнее
                // сообщение — не ошибка: сканер мог закрыть и сам мир.
                if (self.players.get(&player)).is_some_and(|p| p.screens.scan == Some(ship)) {
                    self.scan_shut(player, sid);
                }
                Ok(())
            }
            C::Card {
                kind,
                id,
                ship,
                place,
            } => {
                let seen = if kind == CARD_SHIP { id } else { ship };
                self.with_garrison(sid, seen, |w| {
                    // Карточка корабля — видимого, предмета и сведений — корабля на экране игрока.
                    let mine = match kind {
                        CARD_SHIP => w.card_ship_seen(sid, id),
                        CARD_ITEM | CARD_INFO => ship == 0 || w.screen_ship(player, sid, ship),
                        _ => true,
                    };
                    if !mine {
                        return Err(Reject::NoTarget);
                    }
                    w.card_event(sid, kind, id, ship, place)
                })
            }
            C::Usability {
                ship,
                hand,
                goods,
                count,
            } => {
                use mv_core::ml::ShipHand;
                // Сканер не даёт руки. На экране станции берём предмет с неё или с местного склада игрока.
                let lit = if ship != sid && self.station_screen(sid) != Some(ship) {
                    Vec::new()
                } else if hand != 0 {
                    self.with_hand_of(sid, ship, ShipHand::Item(hand), |w| {
                        if w.ui_hand
                            .as_ref()
                            .is_some_and(|h| h.hand == ShipHand::Item(hand))
                        {
                            let item = w.ai.script_items.get(&hand).cloned();
                            w.usable_targets(ship, item, None)
                        } else {
                            Vec::new()
                        }
                    })
                } else if self.hand_cost(ship, goods, count, false).is_some()
                    || self.hand_cost(sid, goods, count, true).is_some()
                {
                    self.usable_targets(ship, None, Some((goods, count)))
                } else {
                    Vec::new()
                };
                if let Some(p) = self.players.get_mut(&player) {
                    p.usable = lit;
                }
                Ok(())
            }
            C::CustomTarget { obj, click } => self.custom_target(player, obj, click),
            _ => return None,
        })
    }

    /// Отношение проверяется при входе. На открытом рынке незаконная сделка
    /// может снизить его до «плохо», но выгоняет только «война».
    pub(crate) fn trade_allowed(&self, sid: ShipId, form: u8) -> Result<(), Reject> {
        let Some(s) = self.ships.get(&sid) else {
            return Err(Reject::NoPlayer);
        };
        let Some(p) = s.planet.and_then(|id| self.planets.get(&id)) else {
            return Ok(());
        };
        if p.ai.main_pirate || s.docked.is_some() || self.bridge_shop(sid).is_some() {
            return Ok(());
        }
        let opened = self
            .players
            .values()
            .any(|p| p.ship == sid && p.screens.place == Some(form));
        let threshold = if opened {
            self.rules.balance.authority.arrest
        } else {
            self.rules.balance.stores.relation
        };
        let v = crate::ai::view::View::new(self);
        if crate::ai::ranger::planet_relation(&v, p, s) < threshold {
            return Err(Reject::BadRelation);
        }
        Ok(())
    }

    /// Экран общего правила открыт или закрыт (`Command::Form`).
    fn form_command(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        form: u8,
        open: bool,
    ) -> Result<(), Reject> {
        // Повторное уведомление не должно очищать уже заполненный
        // магазин служебной станции.
        if form == FORM_SHOP && open && self.bridge_shop(sid).is_some() {
            return Ok(());
        }
        // Сообщениям клиента об экранах места мир не верит на слово: открытый в космосе «магазин» давал с модом
        // ExpBK бесконечный трюм. Инфоцентр моды открывают и в космосе.
        if open && place_screen(form) {
            if matches!(form, FORM_MARKET | FORM_SHOP) {
                self.trade_allowed(sid, form)?;
            }
            if form != FORM_INFO_CENTER && !self.at_place(sid) {
                return Err(Reject::NotLanded);
            }
            self.place_screen_shut(player, sid);
        }
        if open && let Some(k) = self.players.get_mut(&player).map(|p| &mut p.screens) {
            if place_screen(form) {
                k.place = Some(form);
                k.shut = k.shut.filter(|&f| f != form);
            } else if form == FORM_TEXT_QUEST {
                (k.quest, k.quest_shut) = (true, false);
            }
        }
        let fire = open || self.screen_left(player, sid, form);
        if form == FORM_SHOP && !open {
            self.shop_closed(sid);
        } else {
            self.shop_left_for(sid, false);
        }
        if !open
            && form == FORM_GOV
            && let Some(p) = self.players.get_mut(&player)
        {
            p.talk = None;
            p.prison_offer = None;
            if p.station.as_ref().is_some_and(|t| t.planet.is_some()) {
                p.station = None;
            }
        }
        // Первое после посадки открытие экрана планеты — запуск со входом 0 и сетка магазина; событие 24 — в конце открытия.
        if open && form == FORM_PLANET && self.ships.get(&sid).is_some_and(|s| s.planet.is_some()) {
            self.first_visit_launch(sid, None);
        }
        // Экран системы открыт заново: проверка приказа и режимы с нуля (своя цель тоже) — при открытии, 24 — в
        // его конце.
        if open && form == FORM_SYSTEM {
            self.recheck_order(sid);
            if let Some(p) = self.players.get_mut(&player) {
                p.custom_target = None;
            }
        }
        if open && form == FORM_SHOP {
            self.own_shop_enter(sid);
        }
        // В событии экрана верхний экран — он сам: и при входе, и при уходе.
        if fire {
            self.form_now = form_name(form);
            self.form_event(sid, open);
            self.form_now = None;
        }
        if form == FORM_SHOP
            && let Some(b) = self.bridges.get_mut(&sid).filter(|b| b.mode > 0)
        {
            if open && std::mem::take(&mut b.shop_requested) {
                b.shop_open = true;
                return self.shop_open(sid);
            }
            if !open && std::mem::take(&mut b.shop_open) {
                // После возврата товаров скрипт выбирает итоговую реплику.
                b.pending = true;
            }
        }
        if !open && form == FORM_GALAXY_MAP {
            self.modal.map_teleport.remove(&sid);
        }
        // Ангар и карта галактики при открытии пересчитывают игрока, карта — после события 24.
        if open && matches!(form, FORM_HANGAR | FORM_GALAXY_MAP) {
            self.recount_shown(sid);
        }
        if !open && form == FORM_DEAD_PLANET {
            self.storage_screen_closed(sid);
        }
        Ok(())
    }

    /// Положение объекта своей цели (ссылка скрипта) в звезде `star`: корабль, ракета, астероид, предмет, планета, дыра;
    /// место звезды — 0,0, и пустому месту (`obj` = 0) приписана та же точка.
    fn target_pos(&self, star: StarId, obj: u32) -> Option<(f64, f64)> {
        let id = obj & !MASK;
        let st = self.stars.get(&star)?;
        match obj & MASK {
            0 if id == 0 => Some((0.0, 0.0)),
            REF_STAR => (id == star).then_some((0.0, 0.0)),
            REF_HOLE => (self.holes.get(&id))
                .filter(|h| h.star1 == star || h.star2 == star)
                .map(|h| h.point(h.side_in(star))),
            REF_SHIP => self
                .ships
                .get(&id)
                .filter(|s| s.star == star)
                .map(|s| (s.x, s.y)),
            REF_ITEM => st.items.iter().find(|i| i.id == id).map(|i| (i.x, i.y)),
            REF_PLANET => self
                .planets
                .get(&id)
                .filter(|p| p.star == star)
                .map(|p| p.pos_at(0.0)),
            REF_MISSILE => st
                .missiles
                .iter()
                .find(|m| m.id == id)
                .map(|m| (f64::from(m.x), f64::from(m.y))),
            REF_ASTEROID => st
                .asteroids
                .iter()
                .find(|a| a.id == id)
                .map(crate::Asteroid::pos),
            _ => None,
        }
    }

    /// Код своей цели: у предмета — П, затем Д, корабль события — игрок; у вида сведений — С первых сведений
    /// игрока этого вида.
    fn custom_target_code(&mut self, sid: ShipId, t: &CustomTarget, f: Fire) -> i32 {
        if !self.act_ready() {
            return 0;
        }
        if t.item != 0 {
            let (kind, name) = self.item_meta(t.item).unwrap_or_default();
            return self.item_event((kind, &name, t.item), sid, f, false);
        }
        let info = self.ships.get(&sid).and_then(|s| {
            s.ai.infos
                .iter()
                .find(|i| i.kind == t.info_kind && !i.deleted)
                .map(|i| i.id)
        });
        info.map_or(0, |i| self.info_event(sid, i, f))
    }

    /// Объект `obj` под курсором своей цели игрока: `click` — щелчок (53, подсказка, режим выключен), иначе
    /// проверка (54, курсор). Дальше радиуса — «нельзя» и «далеко» без события. Щелчок по пустому месту (`obj` = 0) или
    /// дыре только гасит режим: приказ отдаёт обычный щелчок карты; им же режим гасят правая кнопка, выбор орудия или
    /// сканера и конец хода.
    pub(crate) fn custom_target(
        &mut self,
        player: PlayerId,
        obj: u32,
        click: bool,
    ) -> Result<(), Reject> {
        let sid = self.player_ship(player).ok_or(Reject::NoPlayer)?;
        let t = self
            .players
            .get(&player)
            .and_then(|p| p.custom_target.clone())
            .ok_or(Reject::NotNeeded)?;
        let me = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let (star, at) = (me.star, (me.x, me.y));
        let pos = self.target_pos(star, obj);
        let near = pos.is_some_and(|p| (p.0 - at.0).hypot(p.1 - at.1) <= t.radius);
        if !click {
            let ok = near && {
                let f = Fire::new(ON_CUSTOM_TARGETTING_CHECK, Value::Dword(obj), none(), 0);
                self.custom_target_code(sid, &t, f) > 0
            };
            if let Some(c) = self
                .players
                .get_mut(&player)
                .and_then(|p| p.custom_target.as_mut())
            {
                c.last = Some((obj, ok));
            }
            return Ok(());
        }
        if let Some(p) = self.players.get_mut(&player) {
            p.custom_target = None;
        }
        if obj == 0 || obj & MASK == REF_HOLE {
            return Ok(());
        }
        let text = if !near {
            t.text_far.clone()
        } else {
            let f = Fire::new(ON_CUSTOM_TARGETTING, Value::Dword(obj), none(), 0);
            match self.custom_target_code(sid, &t, f) {
                r if r > 0 => t.text_ok.clone(),
                0 => t.text_fail.clone(),
                _ => return Ok(()),
            }
        };
        if !text.is_empty()
            && let Some(p) = self.players.get_mut(&player)
        {
            p.custom_hint = Some(text);
        }
        Ok(())
    }
}
