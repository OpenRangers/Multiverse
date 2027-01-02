//! Обход состояния от первого до последнего байта: пролог, корень галактики, звёзды и планеты,
//! скрипты, прочие записи.

use super::Result;
use super::model::*;
use super::reader::Reader;
use super::shot::ShotTypes;
use mv_script::state::{ScriptItemRec, ScriptRec, ScriptShipRec, ScriptStarRec, Template};
use mv_script::{Value, Var};

/// Состояние обхода: курсор, правило боезапаса, таблица своих орудий, счётчики и смещения разделов.
pub(super) struct Walker<'a> {
    /// Вложенность записи, которая читается ([`MAX_DEPTH`]).
    pub(super) depth: u32,
    pub r: Reader<'a>,
    pub shots: &'a ShotTypes,
    pub custom: Vec<CustomWeapon>,
    pub c: Counters,
    pub s: Sections,
}

fn return_temp_shop(g: &mut Galaxy, items: Vec<Item>) {
    if items.is_empty() {
        return;
    }
    /// Место с магазином: планета с рынком (владелец 0…4 или 7) или станция.
    #[derive(Clone, Copy)]
    enum Place {
        Planet(u32),
        Station(u32),
    }
    let shop_len = |g: &Galaxy, at: Place| match at {
        Place::Planet(id) => g
            .stars
            .iter()
            .flat_map(|z| &z.planets)
            .find(|p| p.id == id && (p.owner <= 4 || p.owner == 7))
            .map(|p| p.shop.len()),
        Place::Station(id) => g
            .stars
            .iter()
            .flat_map(|z| &z.ships)
            .find(|s| s.id == id)
            .and_then(|s| s.station.as_ref())
            .map(|st| st.shop.len()),
    };
    let mut players: Vec<&Ship> = g
        .stars
        .iter()
        .flat_map(|z| &z.ships)
        .filter(|s| s.id == g.player_ship || s.label == Some(255))
        .collect();
    players.sort_by_key(|s| s.id != g.player_ship);
    let places: Vec<Place> = players
        .iter()
        .filter_map(|s| {
            if s.planet != 0 {
                Some(Place::Planet(s.planet))
            } else if s.docked_to != 0 {
                Some(Place::Station(s.docked_to))
            } else {
                None
            }
        })
        .filter(|&at| shop_len(g, at).is_some())
        .collect();
    let Some(&at) = places
        .iter()
        .find(|&&at| shop_len(g, at) == Some(0))
        .or(places.first())
    else {
        return;
    };
    match at {
        Place::Planet(id) => {
            if let Some(p) = g
                .stars
                .iter_mut()
                .flat_map(|z| &mut z.planets)
                .find(|p| p.id == id)
            {
                p.shop.extend(items);
            }
        }
        Place::Station(id) => {
            if let Some(st) = g
                .stars
                .iter_mut()
                .flat_map(|z| &mut z.ships)
                .find(|s| s.id == id)
                .and_then(|s| s.station.as_mut())
            {
                st.shop.extend(items);
            }
        }
    }
}

/// Уровней вложенности записей (массив в массиве, дрон в дроне), не больше.
const MAX_DEPTH: u32 = 32;

impl<'a> Walker<'a> {
    pub fn new(state: &'a [u8], shots: &'a ShotTypes) -> Self {
        Self {
            depth: 0,
            r: Reader::new(state, "состояние"),
            shots,
            custom: Vec::new(),
            c: Counters::default(),
            s: Sections::default(),
        }
    }

    /// Всё состояние: пролог и галактика. Должно кончиться ровно на последнем байте.
    pub fn state(&mut self) -> Result<Galaxy> {
        let return_screen = self.r.i32()?;
        let (camera, prepared, tips, messages) = self.prologue()?;
        let hold = self.hold()?;
        let mut g = self.galaxy()?;
        g.hold = hold;
        g.return_screen = return_screen;
        g.camera = camera;
        g.tips = tips;
        g.messages = messages;
        g.day_prepared = prepared;
        self.s.end = self.r.pos();
        if self.r.remaining() != 0 {
            return self.r.fail(format!(
                "состояние разобрано не до конца: осталось {} байт",
                self.r.remaining()
            ));
        }
        Ok(g)
    }

    /// Пролог интерфейса: камера экрана системы, «день подготовлен», сообщения игрока.
    fn prologue(&mut self) -> Result<(Camera, bool, u32, Vec<Message>)> {
        let r = &mut self.r;
        let x = r.i32()?;
        let y = r.i32()?;
        let flags = r.take(8)?;
        let camera = Camera {
            x,
            y,
            follow: flags[2] != 0,
            panel: flags[0] != 0,
        };
        let prepared = flags[7] != 0;
        let tips = r.u32()?; // показанные подсказки
        r.skip(4)?; // нулевое число
        let n = r.n32()?; // сообщения
        let mut messages = Vec::with_capacity(n);
        for _ in 0..n {
            let key = r.wstr()?;
            let kind = r.u8()?;
            let sound = r.u32()?;
            let day = r.i32()?;
            let text = r.wstr()?;
            r.skip(1)?; // 0
            let mut ships = [0u32; 3];
            for x in &mut ships {
                *x = r.u32()?;
            }
            let mut planets = [0u32; 3];
            for x in &mut planets {
                *x = r.u32()?;
            }
            let read = r.bool()?;
            r.skip(1)?; // звук проигран
            let pic = r.wstr()?; // своя картинка
            messages.push(Message {
                key,
                kind,
                day,
                text,
                read,
                sound,
                ships,
                planets,
                pic,
            });
        }
        Ok((camera, prepared, tips, messages))
    }

    /// «В руке» — порядок ячеек полосы трюма: вид, номер товара, номер предмета.
    fn hold(&mut self) -> Result<Vec<(u8, u8, u32)>> {
        self.s.hand = self.r.pos();
        let n = self.r.n16()?;
        (0..n)
            .map(|_| Ok((self.r.u8()?, self.r.u8()?, self.r.u32()?)))
            .collect()
    }

    /// Корень галактики.
    fn galaxy(&mut self) -> Result<Galaxy> {
        let mut g = Galaxy::default();
        self.s.galaxy = self.r.pos();
        g.mods = self.r.wstr()?;
        g.seed = self.r.i32()?;
        g.rng = self.r.u32()?;
        g.avg_capital = self.r.i32()?;
        g.max_capital = self.r.i32()?;
        g.avg_strength = self.r.f32()?; // средняя и наибольшая сила рейнджеров
        g.max_strength = self.r.f32()?;
        g.protect_flags = [self.r.bool()?, self.r.bool()?]; // два признака защиты
        self.r.skip(4)?; // нулевое число
        g.cheat_points = self.r.i32()?;
        g.saves = self.r.i32()?;
        g.loads = self.r.i32()?;

        self.s.custom_weapons = self.r.pos();
        self.custom_weapons()?;

        self.s.constellations = self.r.pos();
        g.constellations = self.constellations()?;

        self.s.stars = self.r.pos();
        let n = self.r.n16()?;
        g.stars.reserve(n);
        for _ in 0..n {
            g.stars.push(self.star()?);
        }
        self.c.stars = g.stars.len();

        self.s.black_holes = self.r.pos();
        // id, звезда 1, x1, y1, звезда 2, x2, y2, день, вид, графика, карта боя
        let n = self.r.n16()?;
        for _ in 0..n {
            g.black_holes.push(BlackHole {
                id: self.r.u32()?,
                star1: self.r.id()?,
                x1: self.r.f32()?,
                y1: self.r.f32()?,
                star2: self.r.id()?,
                x2: self.r.f32()?,
                y2: self.r.f32()?,
                day: self.r.i32()?,
                kind: self.r.i32()?,
                graph: self.r.wstr()?,
                map: self.r.wstr()?,
            });
        }
        self.c.black_holes = n;

        self.s.deferred_items = self.r.pos();
        let n = self.r.n16()?; // отложенные предметы
        for _ in 0..n {
            let name = self.r.wstr()?;
            let it = self.item()?;
            g.vault.push((name, it));
        }

        self.s.gates = self.r.pos();
        let n = self.r.n16()?; // ворота
        for _ in 0..n {
            let r = &mut self.r;
            g.gates.push(Gate {
                x: r.f32()?,
                y: r.f32()?,
                angle: r.u8()?,
                side: r.u16()?,
                text: r.wstr()?,
            });
        }

        self.s.planet_ids = self.r.pos();
        g.planet_ids = self.ids16()?;
        self.s.ranger_ids = self.r.pos();
        g.ranger_ids = self.ids16()?;
        self.c.rangers = g.ranger_ids.len();
        for q in &mut g.ranger_quotas {
            *q = self.r.i32()?; // квоты появления рейнджеров
        }
        g.keller_star = self.r.id()?;
        g.keller_state = self.r.i32()?; // состояние миссии Келлера

        self.s.temp_shop = self.r.pos();
        let n = self.r.n16()?;
        let mut temp_shop = Vec::new();
        for _ in 0..n {
            self.r.skip(2)?;
            if self.r.u8()? != 0 {
                temp_shop.push(self.item()?);
            }
        }

        self.s.global_vars = self.r.pos();
        self.c.global_vars = self.r.n32()?;
        for _ in 0..self.c.global_vars {
            let v = self.var(false)?;
            g.scripts.globals.push(v);
        }

        self.s.script_templates = self.r.pos();
        let n = self.r.n16()?;
        for _ in 0..n {
            let t = Template {
                name: self.r.wstr()?,
                runs: self.r.u16()?,
                last_day: self.r.i32()?,
                active: self.r.i32()?,
            };
            g.scripts.templates.push(t);
        }
        self.c.script_templates = n;

        self.s.scripts = self.r.pos();
        let n = self.r.n16()?;
        for _ in 0..n {
            let rec = self.script(&mut g.script_ships, &mut g.script_stars)?;
            g.scripts.scripts.push(rec);
        }
        self.c.scripts = n;

        self.s.groups = self.r.pos();
        let n = self.r.n16()?;
        for _ in 0..n {
            // день создания, зерно, ГПСЧ, байт, корабли, точки маршрута
            let day = self.r.u16()?;
            let seed = self.r.u32()?;
            let rng = self.r.u32()?;
            self.r.skip(1)?;
            let ships = self.ids16()?;
            g.groups.push(ships.clone());
            let m = self.r.n16()?;
            let mut route = Vec::with_capacity(m);
            for _ in 0..m {
                route.push(RoutePoint {
                    kind: self.r.u8()?,
                    obj: self.r.u32()?,
                    x: self.r.f32()?,
                    y: self.r.f32()?,
                    wait_mode: self.r.u8()?,
                    wait_day: self.r.i32()?,
                });
            }
            g.group_list.push(Group {
                day,
                seed,
                rng,
                ships,
                route,
            });
        }
        self.c.groups = n;

        self.s.field30 = self.r.pos();
        self.r.skip(1 + 4)?; // два нуля
        g.pirate_counts = (self.r.u16()?, self.r.u16()?, self.r.u16()?);
        self.s.day = self.r.pos();
        g.day = self.r.u32()?;
        for d in &mut g.difficulty {
            *d = self.r.u8()?; // уровни сложности
        }
        g.player_ship = self.r.u32()?;
        g.player_follow = self.r.id()?; // цель «следовать» игрока
        g.bosses = [self.r.id()?, self.r.id()?, self.r.id()?];
        g.player_star = self.r.id()?;
        g.piece_star = self.r.u32()?; // звезда цели «сборщика»
        g.outstanding = [self.r.id()?, self.r.id()?, self.r.id()?];

        self.s.done_quests = self.r.pos();
        // выполненные задания: планета, вид, номер, текст, успех, отказ
        let n = self.r.n16()?;
        g.old_quests.clear();
        for _ in 0..n {
            let planet = self.r.u32()?;
            let kind = self.r.u8()?;
            let number = self.r.u16()?;
            let text = self.r.wstr()?;
            let success = self.r.bool()?;
            let rejected = self.r.bool()?;
            g.old_quests.push(OldQuest {
                text,
                planet,
                kind,
                number,
                success,
                rejected,
            });
        }

        self.s.news = self.r.pos();
        let news = self.news_kinds()?;
        g.news = news.iter().map(|n| n.1).collect();
        g.news_days = news.iter().map(|n| n.0).collect();
        g.news_ids = news.iter().map(|n| n.2).collect();
        g.news_texts = news.into_iter().map(|n| n.3).collect();
        self.c.news = g.news.len();
        g.msg_counters = (self.r.u32()?, self.r.u32()?);
        self.r.skip(4)?;
        for r in &mut g.research {
            *r = (self.r.f32()?, self.r.u32()?); // исследования доминаторов
        }
        self.r.skip(4)?; // служебное
        for w in &mut g.war {
            *w = self.r.i32()?; // итоги войны
        }

        self.s.protection = self.r.pos();
        self.c.protection_len = self.r.blob()?.len();

        self.s.background = self.r.pos();
        // фоновый объект: номер шаблона, центр, точка, три нуля, шаг орбиты, кадр
        let n = self.r.n32()?;
        g.space_images.reserve(n);
        for _ in 0..n {
            let r = &mut self.r;
            let template = r.i32()?;
            let center = [r.f32()?, r.f32()?, r.f32()?];
            let point = [r.f32()?, r.f32()?, r.f32()?];
            r.skip(12)?;
            let step = r.f32()?;
            let frame = r.i32()?;
            g.space_images.push(SpaceImage {
                template,
                center,
                point,
                step,
                frame,
            });
        }
        self.c.background_objects = n;
        self.r.skip(9 * 4)?; // ангар
        for v in &mut g.protect_values {
            *v = self.r.i32()?; // значения защиты
        }
        g.in_transit = self.ids16()?; // корабли в переходе
        for t in &mut g.boss_turns {
            *t = i64::from(self.r.i32()?); // ходы боссов и итогов: 5 × i32, 2 × u32, 7 × i32
        }
        self.r.skip(1)?; // графика доминаторов
        g.jump_effect = self.r.u8()?; // вид эффекта прыжка игрока
        g.iron_will = self.r.bool()?;
        for m in &mut g.cheat_modes {
            *m = self.r.u8()?; // режимы-читы партии
        }
        g.next_news_id = self.r.u32()?; // следующий id новости
        g.next_special_day = self.r.i32()?; // день следующего спецкорабля

        self.s.galaxy_events = self.r.pos();
        let n = self.r.n16()?;
        for _ in 0..n {
            let kind = self.r.wstr()?;
            let day = self.r.i32()?;
            let m = self.r.n32()?;
            let mut data = Vec::with_capacity(m);
            for _ in 0..m {
                data.push(self.r.i32()?);
            }
            let m = self.r.n32()?;
            let mut texts = Vec::with_capacity(m);
            for _ in 0..m {
                texts.push(self.r.wstr()?);
            }
            g.events.push(GalaxyEvent {
                kind,
                day,
                data,
                texts,
            });
        }
        self.c.galaxy_events = n;

        self.s.ui_overrides = self.r.pos();
        g.ui = self.ui_overrides()?;
        let ui = &g.ui;
        self.c.ui_overrides =
            ui.state.len() + ui.text.len() + ui.image.len() + ui.pos.len() + ui.size.len();

        self.s.next_ship_id = self.r.pos();
        g.next_ship_id = self.r.u32()?;
        g.next_item_id = self.r.u32()?;
        g.machine_hash = self.r.u32()?;
        g.fine_tune = self.r.bool()?; // тонкая настройка применена
        g.dump_name = self.r.wstr()?; // служебное имя

        self.s.rules = self.r.pos();
        // свои правила партии: 1 + 19 + 15 + 1 + 3 + 5 = 44 байта
        g.rules = self.r.take(44)?.to_vec();
        self.c.temp_shop_items = temp_shop.len();
        return_temp_shop(&mut g, temp_shop);
        g.custom_weapons = std::mem::take(&mut self.custom);
        Ok(g)
    }

    /// Таблица своих орудий модов.
    fn custom_weapons(&mut self) -> Result<()> {
        let n = self.r.n16()?;
        for _ in 0..n {
            let r = &mut self.r;
            self.custom.push(CustomWeapon {
                name: r.wstr()?,
                tech: r.u8()?,
                invention: r.u8()?,
                k_cost: r.f32()?,
                dmg_min: r.i32()?,
                dmg_max: r.i32()?,
                avg_size: r.i32()?,
                avg_range: r.i32()?,
                shot_speed: r.i32()?,
                missile_range: r.i32()?,
                missile_vmax: r.i32()?,
                missile_vmin: r.i32()?,
                missile_hit: r.u8()?,
                flags: r.u32()?,
                shot_kind: r.u8()?,
                shots: r.u8()?,
                attacks: r.u8()?,
                radius2: r.f32()?,
                drop: r.f32()?,
                levels: [
                    r.f32()?,
                    r.f32()?,
                    r.f32()?,
                    r.f32()?,
                    r.f32()?,
                    r.f32()?,
                    r.f32()?,
                    r.f32()?,
                ],
                graphics: [r.optstr()?, r.optstr()?, r.optstr()?],
                palette: r.i32()?,
                availability: r.u8()?,
                planet_kind: r.u8()?,
            });
        }
        self.c.custom_weapons = n;
        Ok(())
    }

    /// Созвездия.
    fn constellations(&mut self) -> Result<Vec<Constellation>> {
        let n = self.r.n16()?;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            let id = self.r.u32()?;
            let visible = self.r.u8()? != 0;
            self.r.skip(2)?; // ?
            let center = [self.r.f32()?, self.r.f32()?];
            let star_ids = self.ids16()?;
            let neighbor_ids = self.ids16()?;
            let edges = self.segments()?; // контур
            let hidden_edges = self.segments()?; // скрытый контур
            self.r.skip(6 * 4)?; // границы
            let links = self.segments()?; // связи звёзд
            let polygons = self.polygons()?; // контур
            let hidden_polygons = self.polygons()?; // скрытый контур
            v.push(Constellation {
                id,
                visible,
                star_ids,
                neighbor_ids,
                center,
                edges,
                hidden_edges,
                links,
                polygons,
                hidden_polygons,
            });
        }
        self.c.constellations = n;
        Ok(v)
    }

    /// `list16<многоугольник>`: точки `f32 x, y`, затем `f32` × 6 (размах и границы — не нужны).
    fn polygons(&mut self) -> Result<Vec<Vec<[f32; 2]>>> {
        let n = self.r.n16()?;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let k = self.r.n16()?;
            let mut pts = Vec::with_capacity(k);
            for _ in 0..k {
                pts.push([self.r.f32()?, self.r.f32()?]);
            }
            self.r.skip(6 * 4)?;
            out.push(pts);
        }
        Ok(out)
    }

    /// `list16<отрезок>`: `f32` × 4 (x1, y1, x2, y2).
    fn segments(&mut self) -> Result<Vec<[f32; 4]>> {
        let n = self.r.n16()?;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push([self.r.f32()?, self.r.f32()?, self.r.f32()?, self.r.f32()?]);
        }
        Ok(out)
    }

    /// Пять списков переопределений интерфейса: состояние, текст, картинка, положение, размер.
    fn ui_overrides(&mut self) -> Result<UiLists> {
        let mut ui = UiLists::default();
        for _ in 0..self.r.n16()? {
            let (form, path) = (self.r.wstr()?, self.r.wstr()?);
            let state = i32::from(self.r.u8()?);
            ui.original
                .state
                .push((form.clone(), path.clone(), self.r.u8()?));
            ui.state.push((form, path, state));
        }
        for (list, orig) in [
            (&mut ui.text, &mut ui.original.text),
            (&mut ui.image, &mut ui.original.image),
        ] {
            for _ in 0..self.r.n16()? {
                let (form, path) = (self.r.wstr()?, self.r.wstr()?);
                list.push((form.clone(), path.clone(), self.r.wstr()?));
                orig.push((form, path, self.r.wstr()?));
            }
        }
        for _ in 0..self.r.n16()? {
            let (form, path) = (self.r.wstr()?, self.r.wstr()?);
            let (x, y, z) = (self.r.i32()?, self.r.i32()?, self.r.f64()?);
            let (ox, oy, oz) = (self.r.i32()?, self.r.i32()?, self.r.f64()?);
            let shift = [x.wrapping_sub(ox), y.wrapping_sub(oy), (z - oz) as i32];
            ui.original
                .pos
                .push((form.clone(), path.clone(), (ox, oy, oz)));
            ui.pos.push((form, path, shift));
        }
        for _ in 0..self.r.n16()? {
            let (form, path) = (self.r.wstr()?, self.r.wstr()?);
            let size = [self.r.i32()?, self.r.i32()?];
            ui.original
                .size
                .push((form.clone(), path.clone(), [self.r.i32()?, self.r.i32()?]));
            ui.size.push((form, path, size));
        }
        Ok(ui)
    }

    /// Переменная скрипта. `local` — локальная переменная верхнего уровня скрипта: у вида 6 за ней идёт
    /// `wstr`. Элементы массивов читаются по обычному правилу.
    fn var(&mut self, local: bool) -> Result<Var> {
        self.deeper()?;
        let v = self.var_here(local);
        self.depth -= 1;
        v
    }

    /// Ещё один уровень вложенности записей; пару снимает `self.depth -= 1`. Файл присылают и чужие, а разбор идёт
    /// рекурсией: переполнение стека закрывает весь сервер.
    pub(super) fn deeper(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self
                .r
                .fail(format!("вложенность записей больше {MAX_DEPTH}"));
        }
        Ok(())
    }

    fn var_here(&mut self, local: bool) -> Result<Var> {
        let name = self.r.wstr()?;
        let value = match self.r.u8()? {
            0 => Value::Empty,
            k @ (5 | 7 | 8 | 10) => Value::Kind(k),
            6 if local => Value::Lib(self.r.wstr()?),
            6 => Value::Kind(6),
            1 => Value::Int(self.r.i32()?),
            2 => Value::Dword(self.r.u32()?),
            3 => Value::Float(self.r.f64()?),
            4 => Value::Str(self.r.wstr()?),
            9 => {
                let n = self.r.n32()?;
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(self.var(false)?);
                }
                Value::array(v)
            }
            k => {
                return self
                    .r
                    .fail(format!("переменная скрипта: вид {k} больше 10"));
            }
        };
        Ok(Var { name, value })
    }

    /// Скрипт целиком; корабли скрипта дописываются ещё и в `ships`, звёзды скрипта — в `stars`.
    fn script(
        &mut self,
        ships: &mut Vec<ScriptShip>,
        stars: &mut Vec<ScriptStar>,
    ) -> Result<ScriptRec> {
        let mut rec = ScriptRec {
            file: self.r.wstr()?,
            ..ScriptRec::default()
        };
        let n = self.r.n32()?; // эфир
        for _ in 0..n {
            let e = (self.r.wstr()?, self.r.i32()?);
            rec.ether.push(e);
        }
        for turn in [false, true] {
            // переменные начального кода и кода дня
            let n = self.r.n16()?;
            for _ in 0..n {
                let v = self.var(true)?;
                if turn {
                    rec.turn_vars.push(v);
                } else {
                    rec.init_vars.push(v);
                }
            }
        }
        let n = self.r.n32()?; // звёзды скрипта
        for _ in 0..n {
            let mut st = ScriptStarRec {
                name: self.r.wstr()?,
                star: self.r.u32()?,
                ..ScriptStarRec::default()
            };
            stars.push(ScriptStar {
                script: rec.file.clone(),
                name: st.name.clone(),
                star: st.star,
            });
            let m = self.r.n32()?;
            for _ in 0..m {
                let p = (self.r.wstr()?, self.r.u32()?);
                st.planets.push(p);
            }
            st.tail = self.r.i32()?;
            rec.stars.push(st);
        }
        self.script_tail(&mut rec, ships)?;
        Ok(rec)
    }

    /// Предметы, корабли и имена эфира скрипта.
    fn script_tail(&mut self, rec: &mut ScriptRec, ships: &mut Vec<ScriptShip>) -> Result<()> {
        let n = self.r.n32()?; // предметы скрипта
        for _ in 0..n {
            let it = ScriptItemRec {
                name: self.r.wstr()?,
                sellable: self.r.bool()?,
                nums: [self.r.i32()?, self.r.i32()?, self.r.i32()?],
                strs: [self.r.wstr()?, self.r.wstr()?, self.r.wstr()?],
                use_text: self.r.wstr()?,
                action_text: self.r.wstr()?,
                id: self.r.u32()?,
            };
            rec.items.push(it);
        }
        let n = self.r.n16()?; // корабли скрипта
        for _ in 0..n {
            let s = ScriptShipRec {
                group: self.r.i32()?,
                ship: self.r.u32()?,
                data: [self.r.u32()?, self.r.u32()?, self.r.u32()?, self.r.u32()?],
                state: self.r.i32()?,
                text: self.r.wstr()?,
                hit: self.r.bool()?,
                hit_player: self.r.bool()?,
            };
            ships.push(ScriptShip {
                script: rec.file.clone(),
                group: s.group,
                ship: s.ship,
                state: s.state,
            });
            rec.ships.push(s);
        }
        let n = self.r.n16()?; // имена эфира
        for _ in 0..n {
            let e = self.r.wstr()?;
            rec.ether_names.push(e);
        }
        Ok(())
    }

    /// Звезда.
    fn star(&mut self) -> Result<Star> {
        let mut s = Star {
            id: self.r.u32()?,
            seed: self.r.i32()?,
            rng: self.r.u32()?,
            name: self.r.wstr()?,
            ..Star::default()
        };
        s.x = self.r.f32()?;
        s.y = self.r.f32()?;
        s.system_radius = self.r.u16()?;
        s.bg = self.r.u8()?;
        let n = self.r.n16()?;
        s.planets.reserve(n);
        for _ in 0..n {
            s.planets.push(self.planet()?);
        }
        self.c.planets += n;
        let n = self.r.n16()?;
        s.asteroids.reserve(n);
        for _ in 0..n {
            s.asteroids.push(Asteroid {
                id: self.r.u32()?,
                graph: self.r.wstr()?,
                x: self.r.f32()?,
                y: self.r.f32()?,
                vx: self.r.f32()?,
                vy: self.r.f32()?,
                mass: self.r.f32()?,
                minerals: self.r.i32()?,
            });
        }
        self.c.asteroids += n;
        s.ships = self.ships16()?;
        self.c.ships_in_stars += s.ships.len();
        for sh in &s.ships {
            if let Some(l) = sh.label {
                *self.c.ships_by_label.entry(l).or_default() += 1;
            }
        }
        s.items = self.items16()?;
        self.c.items_in_space += s.items.len();
        // летящие предметы: x, y, id корабля-источника, bool, предмет
        let n = self.r.n16()?;
        for _ in 0..n {
            let x = self.r.f32()?;
            let y = self.r.f32()?;
            let source = self.r.id()?;
            let flag = self.r.bool()?;
            let item = self.item()?;
            s.flying.push(FlyingItem {
                x,
                y,
                source,
                flag,
                item,
            });
        }
        self.c.items_flying += n;
        let n = self.r.n16()?; // снаряды
        for _ in 0..n {
            let m = self.projectile()?;
            s.missiles.push(m);
        }
        self.c.projectiles += n;
        s.constellation = self.r.id()?;
        s.process = self.r.wstr()?;
        s.battle = self.r.bool()?;
        s.levels = (self.r.u8()?, self.r.u8()?);
        s.control = [self.r.u8()?, self.r.u8()?, self.r.u8()?];
        s.faction_name = self.r.wstr()?; // своя фракция
        s.faction = !s.faction_name.is_empty();
        s.safe_radius = self.r.f32()?;
        s.damage_radius = self.r.f32()?;
        s.radius = self.r.u16()?;
        s.graph = self.r.wstr()?;
        self.r.skip(1 + 1)?; // бой с игроком, неразобранный байт
        for c in &mut s.counters {
            *c = self.r.i32()?;
        }
        s.no_dominators = self.r.bool()?; // доминаторы не приходят
        s.dominion = self.r.id()?;
        s.map_label = self.r.wstr()?; // подпись на карте
        let n = self.r.n16()?; // справки
        for _ in 0..n {
            s.custom_infos.push((
                self.r.wstr()?,
                self.r.wstr()?,
                self.r.wstr()?,
                self.r.wstr()?,
                self.r.i32()?,
            ));
        }
        Ok(s)
    }

    /// Планета.
    fn planet(&mut self) -> Result<Planet> {
        let mut p = Planet {
            id: self.r.u32()?,
            seed: self.r.i32()?,
            rng: self.r.u32()?,
            name: self.r.wstr()?,
            ..Planet::default()
        };
        p.orbit_angle = self.r.f32()?;
        p.orbit_radius = self.r.f32()?;
        p.orbit_speed = self.r.f32()?;
        self.r.skip(4)?;
        p.size = self.r.i32()?;
        for v in &mut p.surface {
            *v = self.r.i32()?;
        }
        p.orbits = self.r.u8()?;
        p.landed = self.r.u8()? != 0;
        for v in &mut p.inventions {
            *v = self.r.u8()?;
        }
        p.invention_current = self.r.u8()?;
        p.invention_points = self.r.f32()?;
        p.research_ceiling = self.r.u8()?;
        p.research_step = self.r.u8()?;
        p.population = self.r.u32()?;
        p.economy = self.r.u8()?;
        p.money = self.r.u32()?;
        p.owner = self.r.u8()?;
        p.race = self.r.u8()?;
        p.government = self.r.u8()?;
        for m in &mut p.market {
            *m = MarketSlot {
                count: self.r.i32()?,
                price_state: self.r.f32()?,
                buy: self.r.i32()?,
                sale: self.r.i32()?,
                scarcity_days: self.r.u8()?,
                surplus_days: self.r.u8()?,
            };
        }
        p.relation_list = self.r.bytes16()?;
        p.relations = p.relation_list.len();
        p.shop = self.items16()?;
        p.garrison = self.ships16()?;
        self.c.ships_in_garrisons += p.garrison.len();
        for c in &mut p.home_counters {
            *c = self.r.u16()?;
        }
        p.graph_radius = self.r.u16()?;
        p.graph = self.r.wstr()?;
        p.spin_ms = self.r.u16()?;
        p.spin_step = self.r.i32()?;
        p.ring = self.r.u8()?;
        p.text_quest = self.r.i32()?;
        let n = self.r.n16()?; // спутники
        for _ in 0..n {
            let id = self.r.u32()?;
            let graph = self.r.wstr()?;
            let state = self.r.blob()?.to_vec();
            p.satellites.push(PlanetSatellite {
                id,
                graph,
                state_len: state.len(),
                state,
                angle: self.r.f32()?,
            });
        }
        let n = self.r.n16()?; // клады: x, y, местность, клетка, недоступен, предмет
        for _ in 0..n {
            let f = PlanetFind {
                col: self.r.u8()?,
                row: self.r.u8()?,
                terrain: self.r.u8()?,
                cell: self.r.i32()?,
                blocked: self.r.bool()?,
                item: self.item()?,
            };
            p.finds.push(f);
        }
        p.hoards = n;
        p.no_landing = self.r.bool()?;
        p.flags = self.r.u8()?;
        p.main_pirate = self.r.bool()?;
        p.faction_name = self.r.wstr()?; // своя фракция
        p.faction = !p.faction_name.is_empty();
        Ok(p)
    }

    /// Снаряд.
    /// Снаряд: внешний вид орудия (у своего орудия мода — ещё имя), затем поля записи.
    fn projectile(&mut self) -> Result<Projectile> {
        let kind = self.r.u8()?;
        let name = if kind == super::shot::CUSTOM_WEAPON {
            self.r.wstr()?
        } else {
            String::new()
        };
        let mut m = Projectile {
            name,
            id: self.r.u32()?,
            weapon: self.r.u32()?,
            kind: self.r.u8()?,
            tech: self.r.u8()?,
            damage: (self.r.i32()?, self.r.i32()?),
            ..Projectile::default()
        };
        m.mm = self.r.module()?;
        m.special = self.r.module()?;
        m.x = self.r.f32()?;
        m.y = self.r.f32()?;
        m.heading = self.r.f32()?;
        m.turn = self.r.f32()?;
        self.r.skip(4)?; // звезда
        m.owner = self.r.id()?;
        m.target = self.r.target()?;
        m.shot = self.r.u8()?;
        m.ticks = self.r.i32()?;
        m.src_heading = self.r.f32()?;
        m.speed = self.r.f32()?;
        m.max_speed = self.r.f32()?;
        m.prev_target = self.r.target()?;
        m.last = (self.r.f32()?, self.r.f32()?, self.r.f32()?);
        Ok(m)
    }
}
