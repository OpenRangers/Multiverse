//! Карта перелёта старого гипера. Положение и путь приходят от сервера.
use super::{Draw, Game, Gfx, Inst, Pipe, scroll_edge};
use crate::forms::{Form, build, res::Res};
use crate::screens::msgbox::{Answer, Icon, MsgBox};
use crate::screens::{arcade, galaxy, space_hud};
use mv_arcade::party::Course;
use mv_proto::{ClientMsg, StarInfo, TransitAction as Action, TransitMap, TransitNode};
use std::time::Instant;

type Point = (f32, f32);

pub(super) struct MapView {
    pub map: Box<TransitMap>,
    form: Form,
    camera: Point,
    follow: bool,
    drag: Option<Point>,
    mouse: Point,
    pub(super) dirs: [bool; 4],
    begin: Instant,
    scroll: u64,
    hover: Option<usize>,
    ship: String,
    /// Кадры корабля идут, как в космосе.
    ship_gfx: Option<crate::assets::ShipGfx>,
    ship_anim: Option<super::anim::ShipAnim>,
    clots: Vec<(String, u64)>,
    /// Свой корпус — для панели оружия; у зрителя его нет.
    hull: Option<arcade::HullGuns>,
    /// Панель оружия и бонусы — по [`TransitMap::panel`] и корпусу.
    guns: arcade::AbView,
    /// Мышь в крайней точке экрана.
    edge: bool,
    /// След двигателя: частицы от места корабля на экране.
    trail: super::tails::TickTrail,
    trail_ms: u64,
    rng: mv_arcade::rng::SysRng,
    pressed: Option<Option<usize>>,
    pub ship_req: bool,
    /// Вопрос о выходе из партии и ответ на него — забирает игра.
    msg: Option<MsgBox>,
    answer: Option<bool>,
    /// На экране не вопрос, а сообщение: закрыть его — то же, что «нет».
    note: bool,
    /// Автопилот: включён ли и видна ли картинка «монитор». Выбор живёт в [`Game`] до выхода из программы.
    pub auto: (bool, bool),
}

fn danger(n: i32) -> &'static str {
    match n {
        ..=0 => "Mini",
        1..=39 => "Small",
        40..=69 => "Average",
        70..=89 => "Big",
        _ => "Huge",
    }
}

fn date(map: &TransitMap) -> u32 {
    let Some((a, b)) = map
        .nodes
        .get(map.entry as usize)
        .zip(map.nodes.get(map.exit as usize))
    else {
        return map.day;
    };
    let (x, y) = (b.x - a.x, b.y - a.y);
    let t = (((map.state.x - a.x) * x + (map.state.y - a.y) * y) / (x * x + y * y).max(1.))
        .clamp(0., 1.);
    map.day
        .saturating_add((t * map.days as f32).round_ties_even() as u32)
}

fn clot(node: &TransitNode, rng: &mut mv_arcade::rng::SysRng) -> (String, u64) {
    let (class, variants) = if node.danger == 0 {
        (20, 2)
    } else if node.danger.saturating_add(node.approach) < 70 {
        (21, 4)
    } else {
        (22, 2)
    };
    let key = format!("Bm.ABClot.{class}_{}", rng.below(variants));
    (key, rng.below(i32::MAX) as u64 * 65)
}
fn graph(res: &Res, k: &str) -> String {
    res.cfg
        .main
        .get(&format!("Data.SE.{k}.Image"))
        .unwrap_or(k)
        .trim_start_matches("GI,")
        .to_string()
}

/// Цвет стрелки по виду узла 0…5.
const ARROW: [[u8; 3]; 6] = [
    [40, 172, 0],
    [0, 60, 255],
    [255, 255, 0],
    [255, 166, 54],
    [200, 0, 0],
    [166, 0, 43],
];

fn arrow(verts: &mut Vec<crate::gfx::Vert>, a: Point, b: Point, kind: u8) {
    use crate::gfx::Vert;
    let (x, y) = (b.0 - a.0, b.1 - a.1);
    let len = x.hypot(y);
    const FROM: f32 = 70.;
    let (stem, base, tip) = (len - 93., len - 90., len - 60.);
    if stem <= FROM {
        return;
    }
    let color = ARROW[usize::from(kind).min(ARROW.len() - 1)].map(|c| f32::from(c) / 255.);
    let mut add = |d: f32, t: f32, [r, g, b]: [f32; 3], alpha: f32| {
        verts.push(Vert {
            pos: [a.0 + (x * d - y * t) / len, a.1 + (y * d + x * t) / len],
            color: [r, g, b, alpha],
        });
    };
    let white = [1.; 3];
    for (t0, t1, c, start, end) in [
        (-6.5, 6.5, color, 0., 0.75),
        (-5., -4., white, 0.25, 0.75),
        (4., 5., white, 0.25, 0.75),
    ] {
        add(FROM, t0, c, start);
        add(stem, t0, c, end);
        add(stem, t1, c, end);
        add(FROM, t0, c, start);
        add(stem, t1, c, end);
        add(FROM, t1, c, start);
    }
    add(base, -12., color, 0.5);
    add(tip, 0., color, 1.);
    add(base, 12., color, 0.5);
}

/// Точка пути: обычная, у узла и конец всего пути.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dot {
    Way,
    Node,
    End,
}

/// Путь идёт теми же шагами, что корабль ([`Course`]): дуга и прямая. Рисуются точки по каждому отрезку от его конца назад,
/// не чаще чем через 15.
fn path_dots(path: impl Iterator<Item = Point>, mut ship: Course, mut put: impl FnMut(Dot, Point)) {
    let mut path = path.peekable();
    while let Some(to) = path.next() {
        let mut from = to;
        let mut way = Vec::new();
        while !ship.advance((f64::from(to.0), f64::from(to.1))) {
            way.push((ship.x as f32, ship.y as f32));
            // Чужие данные: точка вне карты.
            if way.len() > 5000 {
                return;
            }
        }
        for &p in way.iter().rev() {
            if (p.0 - from.0).hypot(p.1 - from.1) >= 15. {
                put(Dot::Way, p);
                from = p;
            }
        }
        let last = path.peek().is_none();
        put(if last { Dot::End } else { Dot::Node }, to);
    }
}

/// Картинка своим размером, центром в точке.
fn native(res: &mut Res, key: &str, at: Point, ms: u64) -> Option<Draw> {
    let pic = res.pic(key)?;
    let (w, h) = pic.sheet.as_ref().map_or(pic.size, |sh| sh.canvas);
    // Такт кадров — 65 мс.
    sprite(res, key, at, w.max(h) as f32, |n| {
        (ms / 65) as u32 % n.max(1)
    })
}

fn sprite(
    res: &mut Res,
    key: &str,
    at: Point,
    side: f32,
    frame: impl FnOnce(u32) -> u32,
) -> Option<Draw> {
    let pic = res.pic(key)?;
    let (size, uv) = if let Some(sh) = &pic.sheet {
        (sh.canvas, sh.uv(frame(sh.n).min(sh.n.max(1) - 1)))
    } else {
        (pic.size, [0., 0., 1., 1.])
    };
    let k = side * 0.5 / (size.0.max(size.1).max(1) as f32);
    Some(Draw {
        tex: pic.tex,
        pipe: Pipe::Sprite,
        inst: Inst {
            center: [at.0, at.1],
            half: [size.0 as f32 * k, size.1 as f32 * k],
            rot: 0.,
            color: [1.; 4],
            extra: [0.; 4],
            uv,
        },
    })
}

/// Гнездо `1…5` по знаку клавиши.
fn gun_number(d: &str) -> Option<u8> {
    d.parse().ok().filter(|k| (1..=5).contains(k))
}

/// Гнездо кнопки `F<n>` панели оружия.
fn gun_button(name: &str) -> Option<u8> {
    name.strip_prefix('F').and_then(gun_number)
}

/// Расстояние `d` следа на карте: место корабля, сдвинутое на 4 точки по прямой «узел `a` → узел `b`», и следующая
/// точка пути. На прямой — почти 0.
fn trail_gap(st: &mv_proto::TransitStep, a: Point, b: Point) -> f32 {
    let (x, y) = (b.0 - a.0, b.1 - a.1);
    let len = x.hypot(y).max(1.);
    let ahead = (st.x + 4. * x / len, st.y + 4. * y / len);
    let mut next = Course {
        x: f64::from(st.x),
        y: f64::from(st.y),
        heading: f64::from(st.heading),
    };
    next.advance((f64::from(b.0), f64::from(b.1)));
    (next.x as f32 - ahead.0).hypot(next.y as f32 - ahead.1)
}

impl MapView {
    fn new(map: Box<TransitMap>, res: &Res, size: (i32, i32), mouse: Point) -> Option<Self> {
        let mut form = arcade::open(res, size)?;
        for key in ["LInfo", "FPS", "InfoPanel", "InfoStar"] {
            form.set_active(key, false);
        }
        form.set_active("PanelWeapon", true);
        form.set_active("ButShip", true);
        form.set_active("PRight", true);
        // В данных у даты два Name. Одно из них совпадает с отдельным LInfo вне PRight.
        if let Some(root) = form.find("PRight")
            && let Some(id) = form
                .find_under(root, "Turn")
                .or_else(|| form.find_under(root, "LInfo"))
        {
            form.nodes[id].name = "Turn".to_owned();
            form.nodes[id].active = true;
        }
        form.set_active("ButPause", map.state.playing);
        form.set_active("ButPlay", !map.state.playing);
        form.relayout();
        let camera = (map.state.x, map.state.y);
        let ship = graph(res, &map.ship);
        let ship_gfx = crate::assets::GfxDb::ship_in(&res.cfg, &map.ship);
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |dt| dt.subsec_nanos());
        let mut rng = mv_arcade::rng::SysRng(seed);
        let clots = map.nodes.iter().map(|node| clot(node, &mut rng)).collect();
        let panel = map.panel.clone();
        Some(Self {
            map,
            clots,
            form,
            camera,
            follow: true,
            drag: None,
            dirs: [false; 4],
            mouse,
            begin: Instant::now(),
            scroll: 0,
            hover: None,
            ship,
            ship_gfx,
            ship_anim: None,
            guns: arcade::map_view(panel.as_ref(), None),
            hull: None,
            edge: false,
            trail: Default::default(),
            trail_ms: 0,
            rng,
            pressed: None,
            ship_req: false,
            msg: None,
            answer: None,
            note: false,
            auto: (false, false),
        })
    }

    fn point(&self, x: f32, y: f32) -> Point {
        (
            x - self.camera.0 + self.form.size.0 as f32 * 0.5,
            y - self.camera.1 + self.form.size.1 as f32 * 0.5,
        )
    }
    fn screen(&self, n: &TransitNode) -> Point {
        self.point(n.x, n.y)
    }
    fn button(&self) -> bool {
        let key = if self.map.state.playing {
            "ButPause"
        } else {
            "ButPlay"
        };
        self.form.find(key).is_some_and(|id| {
            let r = self.form.nodes[id].rect;
            (r.x..r.x + r.w).contains(&(self.mouse.0 as i32))
                && (r.y..r.y + r.h).contains(&(self.mouse.1 as i32))
        })
    }
    /// Мышь над кнопкой или панелью: узел под ними не берётся, и вид с них не тянут.
    fn over_panel(&self) -> bool {
        let (x, y) = (self.mouse.0 as i32, self.mouse.1 as i32);
        let on = |n: &str| {
            let id = self.form.find(n);
            id.is_some_and(|id| self.form.nodes[id].active && self.form.nodes[id].rect.has(x, y))
        };
        self.form.hover.is_some() || on("PanelWeapon") || on("PRight")
    }
    /// Вид прокручивают: тянут правой кнопкой или мышь у края экрана — только пока корабль стоит. Узел под курсором тогда
    /// не ищется, окно сведений остаётся каким было, курсор — `Scroll`.
    fn scrolling(&self) -> bool {
        !self.map.state.moving && self.msg.is_none() && (self.drag.is_some() || self.edge)
    }
    /// Курсор карты.
    pub(super) fn cursor(&self) -> &'static str {
        if self.scrolling() { "Scroll" } else { "Main" }
    }
    /// Новое положение корабля: тронулся — таскание прекращается.
    pub(super) fn set_state(&mut self, state: mv_proto::TransitStep) {
        self.map.state = state;
        if self.map.state.moving {
            self.drag = None;
            self.trail_step();
        }
    }
    /// Панель оружия от сервера.
    pub(super) fn set_panel(&mut self, panel: mv_proto::TransitPanel) {
        self.map.panel = Some(panel);
        self.arm();
    }
    /// Свой корпус (значки, пустые и сломанные гнёзда).
    fn set_hull(&mut self, hull: Option<arcade::HullGuns>) {
        if self.hull != hull {
            self.hull = hull;
            self.arm();
        }
    }
    fn arm(&mut self) {
        self.guns = arcade::map_view(self.map.panel.as_ref(), self.hull.clone());
        arcade::refresh(&mut self.form);
    }
    /// Сторона квадрата корабля.
    fn ship_side(&self) -> f32 {
        if self.map.ship_size > 0 {
            self.map.ship_size as f32
        } else {
            46.
        }
    }
    /// След за такт хода: частицы отходят назад на `d / 2,5 + 0,3 · (0 или 1)`, `d` — от места
    /// корабля, сдвинутого на 4 точки от пройденного узла к следующему, до следующей точки пути; заметно на дугах.
    fn trail_step(&mut self) {
        let st = &self.map.state;
        let node = |k: u32| self.map.nodes.get(k as usize);
        let next = st.path.first().copied().and_then(node);
        let (Some(art), Some(a), Some(b)) = (&self.ship_gfx, node(st.at), next) else {
            return;
        };
        if crate::screens::settings::live().ship_tail == 0 {
            self.trail = Default::default();
            return;
        }
        let d = trail_gap(st, (a.x, a.y), (b.x, b.y));
        let rot = st.heading + std::f32::consts::FRAC_PI_2;
        let side = self.ship_side();
        let (sn, cs) = rot.sin_cos();
        let points: Vec<Point> = (art.tails.iter())
            .map(|p| {
                let x = (p.0 - art.sme.0) * side / art.size.0.max(1.);
                let y = (p.1 - art.sme.1) * side / art.size.1.max(1.);
                (cs * x - sn * y, sn * x + cs * y)
            })
            .collect();
        let back = super::tails::back(rot, d / 2.5 + 0.3 * self.rng.below(2) as f32);
        self.trail.step(back, true, &points);
    }
    fn nearest(&self) -> Option<usize> {
        if self.scrolling() {
            return self.hover;
        }
        if self.map.state.moving || self.msg.is_some() || self.over_panel() {
            return None;
        }
        self.map
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                let (x, y) = self.screen(n);
                let d = (self.mouse.0 - x).hypot(self.mouse.1 - y);
                (d <= 60.).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|a| a.0)
    }
    /// Открыт вопрос или сообщение поверх карты.
    pub(super) fn asking(&self) -> bool {
        self.msg.is_some()
    }
    /// Вопрос `FormGameMenu.QExit` поверх карты.
    fn ask(&mut self, res: &mut Res) {
        let text = build::lang_as_is(&res.cfg, "FormGameMenu.QExit");
        self.clear();
        self.msg = MsgBox::open(res, self.form.size, &text, Icon::Question, true, false);
        self.note = false;
    }
    /// Сообщение вместо выхода из партии; карта стоит, пока его не закроют.
    fn tell(&mut self, res: &mut Res, text: &str) {
        self.msg = MsgBox::open(res, self.form.size, text, Icon::Info, false, true);
        self.note = true;
        if self.msg.is_none() {
            self.answer = Some(false);
        }
    }
    fn answered(&mut self, a: Option<Answer>) {
        if let Some(a) = a {
            self.msg = None;
            self.answer = Some(a == Answer::Yes && !self.note);
        }
    }
    pub fn movement(&mut self, p: Point) {
        if let Some(m) = &mut self.msg {
            self.mouse = p;
            m.mouse_move(p.0 as i32, p.1 as i32);
            return;
        }
        if let Some(last) = self.drag {
            self.follow = false;
            self.camera.0 += last.0 - p.0;
            self.camera.1 += last.1 - p.1;
            self.drag = Some(p);
        }
        self.mouse = p;
        self.form.mouse_move(p.0 as i32, p.1 as i32);
    }
    pub fn right(&mut self, down: bool) {
        let free = self.msg.is_none() && !self.map.state.moving && !self.over_panel();
        self.drag = (down && free).then_some(self.mouse);
    }
    pub fn down(&mut self) {
        if let Some(m) = &mut self.msg {
            m.mouse_down();
            return;
        }
        self.pressed = if self.button() {
            Some(None)
        } else {
            self.nearest().map(Some)
        };
        self.form.mouse_down();
    }
    pub fn release(&mut self, shift: bool, ctrl: bool) -> Option<Action> {
        if let Some(m) = &mut self.msg {
            let a = m.mouse_up();
            self.answered(a);
            return None;
        }
        self.form.mouse_up();
        self.ship_req = self
            .form
            .events
            .iter()
            .any(|e| matches!(e,crate::forms::Event::Click(n) if n=="ButShip"));
        // Автопилот на карте только меняет картинку.
        if (self.form.events.iter()).any(
            |e| matches!(e, crate::forms::Event::Click(n) if n == "ButAuto" || n == "ButManual"),
        ) {
            self.switch_auto();
        }
        // Щелчок по `F<n>` переносит орудие гнезда в другую группу.
        let swap = self.form.events.iter().find_map(|e| match e {
            crate::forms::Event::Click(n) => gun_button(n),
            _ => None,
        });
        self.form.events.clear();
        if self.ship_req || swap.is_some() {
            self.pressed = None;
            return swap.map(Action::Swap);
        }
        match self.pressed.take()? {
            Some(i) if self.nearest() == Some(i) => Some(Action::Node {
                node: i as u32,
                append: ctrl,
                once: shift,
            }),
            None if self.button() => Some(self.toggle(shift)),
            _ => None,
        }
    }
    fn switch_auto(&mut self) {
        let on = !self.auto.0;
        self.auto = (on, on);
    }
    fn toggle(&self, once: bool) -> Action {
        if self.map.state.playing {
            Action::Pause
        } else {
            Action::Play { once }
        }
    }
    pub fn clear(&mut self) {
        self.dirs = [false; 4];
        self.drag = None;
        self.pressed = None;
    }
    pub fn key(&mut self, code: &str, shift: bool, ctrl: bool, down: bool) -> Option<Action> {
        match code {
            "KeyA" if down => self.switch_auto(),
            "Space" | "ShiftLeft" | "ShiftRight" | "ArrowLeft" | "ArrowRight" | "ArrowUp"
            | "ArrowDown"
                if down =>
            {
                self.auto = (false, false);
            }
            _ => {}
        }
        if down && let Some(k) = code.strip_prefix("Digit").and_then(gun_number) {
            return Some(if shift {
                Action::Swap(k)
            } else {
                Action::Select(k)
            });
        }
        match code {
            "Space" if down => return Some(self.toggle(shift)),
            "Enter" | "NumpadEnter" if down => return Some(Action::Fight),
            "KeyC" if down => self.follow = true,
            // Нажатие `R`, `F`, `D`, `G` — только без `Shift` и `Ctrl`: под ними набирают чит-код.
            "KeyR" | "KeyF" | "KeyD" | "KeyG" if down && (shift || ctrl) => {}
            "ArrowLeft" | "KeyD" => self.dirs[0] = down,
            "ArrowRight" | "KeyG" => self.dirs[1] = down,
            "ArrowUp" | "KeyR" => self.dirs[2] = down,
            "ArrowDown" | "KeyF" => self.dirs[3] = down,
            _ => {}
        }
        None
    }

    fn scroll(&mut self, now: u64, size: Point, inside: bool) {
        let settings = crate::screens::settings::live();
        let time = u64::from(settings.scroll_time.max(1));
        let count = now.saturating_sub(self.scroll) / time;
        self.scroll += count * time;
        let (x, y) = (self.mouse.0 as i32, self.mouse.1 as i32);
        let (w, h) = (size.0 as i32, size.1 as i32);
        self.edge = inside && (x <= 0 || y <= 0 || x >= w - 1 || y >= h - 1);
        // На ходу вид — место корабля, его не прокручивают.
        self.follow |= self.map.state.moving;
        let edge = if inside {
            scroll_edge(self.mouse, size)
        } else {
            (0., 0.)
        };
        let axis = |a: usize, b: usize, e: f32| {
            (f32::from(u8::from(self.dirs[b])) - f32::from(u8::from(self.dirs[a])) + e)
                .clamp(-1., 1.)
        };
        let (dx, dy) = (axis(0, 1, edge.0), axis(2, 3, edge.1));
        if (dx, dy) != (0., 0.) && self.drag.is_none() && !self.map.state.moving {
            self.follow = false;
            let d = settings.scroll_step as f32 * count.min(10) as f32;
            self.camera.0 += dx * d;
            self.camera.1 += dy * d;
        }
        if self.follow {
            self.camera = (self.map.state.x, self.map.state.y);
        }
        let (mut l, mut r, mut t, mut b) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for n in &self.map.nodes {
            l = l.min(n.x);
            r = r.max(n.x);
            t = t.min(n.y);
            b = b.max(n.y);
        }
        if l <= r && t <= b {
            self.camera.0 = self.camera.0.clamp(l - 200., r + 200.);
            self.camera.1 = self.camera.1.clamp(t - 200., b + 200.);
        }
    }

    fn star<'a>(&self, i: usize, stars: &'a [StarInfo]) -> Option<&'a StarInfo> {
        let id = if i as u32 == self.map.entry {
            self.map.from
        } else if i as u32 == self.map.exit {
            self.map.to
        } else {
            return None;
        };
        stars.iter().find(|s| s.id == id)
    }
    fn info(&mut self, res: &Res, stars: &[StarInfo]) {
        if self.scrolling() {
            return;
        }
        let pick = self.nearest();
        self.form.set_active("InfoStar", false);
        self.form.set_active("InfoPanel", false);
        let changed = self.hover != pick;
        self.hover = pick;
        let Some(i) = pick else { return };
        let n = &self.map.nodes[i];
        let star = self.star(i, stars);
        let win = if star.is_some() {
            "InfoStar"
        } else {
            "InfoPanel"
        };
        self.form.set_active(win, true);
        if let Some(s) = star {
            if changed {
                galaxy::transit_star(&mut self.form, res, s);
            }
        } else {
            let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
            self.form.set_text("InfoName", &lang("FormAB.InfoName"));
            self.form.set_text("InfoExit", &n.out.len().to_string());
            self.form.set_text(
                "InfoDanger",
                &lang(&format!("FormAB.Danger{}", danger(n.danger))),
            );
            self.form.set_text(
                "InfoPirate",
                &n.foes
                    .map_or_else(|| lang("FormAB.Unknow"), |v| v.to_string()),
            );
        }
        if let Some(id) = self.form.find(win) {
            let (w, h) = self.form.nodes[id].size;
            let (x, y) = (self.mouse.0 as i32, self.mouse.1 as i32);
            let (x, y) = galaxy::info_star_place((x, y), (w, h), self.form.size);
            self.form.move_to(
                win,
                x.clamp(0, (self.form.size.0 - w).max(0)),
                y.clamp(0, (self.form.size.1 - h).max(0)),
            );
        }
    }

    fn draw(
        &mut self,
        res: &mut Res,
        stars: &[StarInfo],
        gfx: &mut Gfx,
        inside: bool,
    ) -> Vec<Draw> {
        let now = self.begin.elapsed().as_millis() as u64;
        let size = gfx.size();
        self.scroll(now, size, inside && self.msg.is_none());
        res.take_loaded(gfx);
        let mut out = Vec::new();
        let mid = (size.0 / 2., size.1 / 2.);
        // Фон неподвижен, центром в центре окна, ширина — ширина окна.
        out.extend(sprite(res, &self.map.bg, mid, size.0, |_| 0));
        let nodes = &self.map.nodes;
        let st = &self.map.state;
        let ship = self.point(st.x, st.y);
        let mut arrows = Vec::new();
        for n in nodes {
            for &k in &n.out {
                if let Some(to) = nodes.get(k as usize) {
                    arrow(&mut arrows, self.screen(n), self.screen(to), to.kind);
                }
            }
        }
        if !arrows.is_empty() {
            gfx.set_mesh(&arrows);
            out.push(Draw::mesh(0, arrows.len() as u32));
        }
        for (i, n) in nodes.iter().enumerate() {
            let at = self.screen(n);
            // Вход и выход — всегда одна и та же звезда, какой бы ни была настоящая.
            if i as u32 == self.map.entry || i as u32 == self.map.exit {
                out.extend(native(res, "Bm.Star.s01a", at, now));
            } else {
                let (key, phase) = &self.clots[i];
                out.extend(native(res, key, at, now + phase));
            }
        }
        let route = st.path.iter().filter_map(|&k| nodes.get(k as usize));
        // Точки пути — только пока корабль стоит.
        if !st.moving {
            let [way, node, end] = ["Path2", "Path3", "PathEndMove"]
                .map(|k| native(res, &format!("Bm.PI.{k}"), ship, 0));
            let from = Course {
                x: f64::from(ship.0),
                y: f64::from(ship.1),
                heading: f64::from(st.heading),
            };
            path_dots(route.map(|n| self.screen(n)), from, |kind, p| {
                let dot = match kind {
                    Dot::Way => way,
                    Dot::Node => node,
                    Dot::End => end,
                };
                if let Some(mut d) = dot {
                    d.inst.center = [p.0, p.1];
                    out.push(d);
                }
            });
        }
        let side = self.ship_side();
        // Тяги нет — новых частиц нет, живые доживают.
        if !st.moving {
            let ticks = (now.saturating_sub(self.trail_ms) / 20).min(10);
            for _ in 0..ticks {
                self.trail.step((0., 0.), false, &[]);
            }
            self.trail_ms += ticks * 20;
        }
        if st.moving || now.saturating_sub(self.trail_ms) >= 200 {
            self.trail_ms = now;
        }
        if let Some(key) = self.ship_gfx.as_ref().map(|a| &a.tail_keys[0])
            && !self.trail.particles.is_empty()
            && let Some(pic) = res.pic(key)
            && let Some(sh) = &pic.sheet
        {
            out.extend(self.trail.particles.iter().map(|&(_, frame, (x, y))| Draw {
                tex: pic.tex,
                pipe: Pipe::Sprite,
                inst: Inst {
                    center: [
                        (ship.0 + x).round_ties_even() + 0.5,
                        (ship.1 + y).round_ties_even() + 0.5,
                    ],
                    half: [3.5; 2],
                    rot: 0.,
                    color: [1.; 4],
                    extra: [0.; 4],
                    uv: sh.uv(frame.min(sh.n.saturating_sub(1))),
                },
            }));
        }
        let (art, anim) = (&self.ship_gfx, &mut self.ship_anim);
        let frame = |n: u32| {
            let Some((states, step)) = art
                .as_ref()
                .and_then(|a| Some((a.states_of(n)?, u64::from(a.state_time))))
            else {
                return 0;
            };
            anim.get_or_insert_with(|| super::anim::ShipAnim::new(st.trip, states, now))
                .frame(states, step, now, true)
        };
        if let Some(mut d) = sprite(res, &self.ship, ship, side, frame) {
            d.inst.rot = st.heading + std::f32::consts::FRAC_PI_2;
            out.push(d);
        }
        let help = arcade::fill_map(&mut self.form, res, &self.guns);
        self.form.set_active("ButAuto", self.auto.1);
        self.form.set_active("ButManual", !self.auto.1);
        self.form.set_active("ButPlay", !st.playing);
        self.form.set_active("ButPause", st.playing);
        self.form
            .set_text("Turn", &space_hud::date(res, date(&self.map)));
        self.info(res, stars);
        // Подсказка кнопки или бонуса, а без неё — узла.
        let sphere = self.hover.is_some_and(|i| self.star(i, stars).is_none());
        let help = if help.is_empty() && sphere {
            build::lang(&res.cfg, "Help.ABSphere").unwrap_or_default()
        } else {
            help
        };
        self.form.set_text("LHelp", &help);
        self.form.relayout();
        out.extend(self.form.draw(res, gfx, now));
        if let Some(i) = self.hover {
            let (name, key) = if let Some(s) = self.star(i, stars) {
                ("InfoStarImage", graph(res, &s.graph))
            } else {
                ("InfoPlanetImage", self.clots[i].0.clone())
            };
            if let Some(id) = self.form.find(name) {
                let r = self.form.nodes[id].rect;
                out.extend(sprite(
                    res,
                    &key,
                    ((r.x + r.w / 2) as f32, (r.y + r.h / 2) as f32),
                    r.w.min(r.h) as f32,
                    |_| 0,
                ));
            }
        }
        if let Some(m) = &self.msg {
            out.extend(m.form.draw(res, gfx, now));
        }
        out
    }
}

impl Game {
    pub(super) fn transit_input(&self, action: Option<Action>) {
        if let (Some(v), Some(action)) = (&self.transit, action)
            && self.me.as_ref().is_some_and(|m| m.player == v.map.owner)
        {
            let _ = self.cmd.send(ClientMsg::Transit {
                trip: v.map.state.trip,
                action,
            });
        }
    }
    pub(super) fn transit_open(&mut self, map: Option<Box<TransitMap>>) {
        if self.transit.is_some() && self.arcade_ship {
            self.arcade_ship = false;
            self.space_ship = false;
            self.leave_planet();
        }
        self.transit = None;
        self.transit_next = None;
        if map.is_none() {
            self.transit_hidden = None;
        }
        if let Some(map) = map.filter(|m| self.transit_hidden != Some(m.state.trip)) {
            self.arcade = None;
            self.release_view();
            self.log_line(&format!(
                "карта гипера {}: узлов {}, старт {}, выход {}",
                map.state.trip,
                map.nodes.len(),
                map.entry,
                map.exit
            ));
            let size = (self.frame_px.0 as i32, self.frame_px.1 as i32);
            let id = map.state.trip;
            let owner = map.owner;
            if let Some(ui) = &self.planet_ui {
                self.transit = MapView::new(map, ui.res(), size, self.mouse).map(Box::new);
                if let Some(v) = &mut self.transit {
                    v.auto = self.transit_auto;
                }
            }
            if self.me.as_ref().is_some_and(|m| m.player == owner)
                && (self.autoplay.is_some() || self.transit.is_none())
            {
                let _ = self.cmd.send(ClientMsg::Transit {
                    trip: id,
                    action: Action::Play { once: false },
                });
            }
        }
    }
    /// Зритель закрывает чужую карту: хозяин может стоять у узла сколько угодно, а под картой нет ни чата, ни меню.
    /// Бой у узла откроется у него сам.
    pub(super) fn transit_dismiss(&mut self) -> bool {
        let me = self.me.as_ref().map(|m| m.player);
        let Some(t) = self.transit.take_if(|t| Some(t.map.owner) != me) else {
            return false;
        };
        self.transit_hidden = Some(t.map.state.trip);
        self.status = "Карта перелёта закрыта: бой у узла откроется сам.".into();
        true
    }

    /// Клавиши вопроса о выходе из партии: `Esc` хозяина прыжка на карте открывает его. Пока он открыт,
    /// корабль стоит — как под экраном корабля. Хозяину сервера с партнёрами в сети — сообщение вместо вопроса. `true` —
    /// клавиша взята.
    pub(super) fn transit_ask_key(&mut self, code: &str, text: &str, down: bool) -> bool {
        let me = self.me.as_ref().map(|m| m.player);
        let stay = super::holds_party(self.own_server, me, &self.players);
        let Some((t, ui)) = self.transit.as_mut().zip(self.planet_ui.as_mut()) else {
            return false;
        };
        if let Some(m) = &t.msg {
            if down {
                let a = m.key(if text.is_empty() { code } else { text });
                t.answered(a);
            }
            return true;
        }
        if code != "Escape" || !down {
            return false;
        }
        if stay {
            t.tell(ui.transit_resources(), super::HOST_LEAVES);
        } else {
            t.ask(ui.transit_resources());
        }
        if t.msg.is_some() {
            self.transit_hold(true);
        }
        true
    }

    /// Карта у сервера стоит или идёт дальше.
    pub(super) fn transit_hold(&self, open: bool) {
        if let Some(t) = &self.transit {
            let _ = self.cmd.send(ClientMsg::ArcadeShip {
                battle: t.map.state.trip,
                open,
            });
        }
    }

    pub(super) fn transit_ship(&mut self, open: bool) {
        if let Some(t) = &self.transit
            && self.me.as_ref().is_some_and(|m| m.player == t.map.owner)
            && self.arcade_ship != open
        {
            let _ = self.cmd.send(ClientMsg::ArcadeShip {
                battle: t.map.state.trip,
                open,
            });
            self.space_ship = open;
            self.arcade_ship = open;
            self.leave_planet();
        }
    }
    pub(super) fn transit_frame(&mut self, gfx: &mut Gfx) -> Vec<Draw> {
        if self.arcade_ship && !self.space_ship {
            self.transit_ship(false);
        }
        match self.transit.as_mut().and_then(|t| t.answer.take()) {
            Some(true) => match self.leave_refusal() {
                Some(why) => {
                    if let Some((t, ui)) = self.transit.as_mut().zip(self.planet_ui.as_mut()) {
                        t.tell(ui.transit_resources(), why);
                    }
                }
                None => self.game_menu_out(Some(crate::screens::game_menu::Out::Exit)),
            },
            Some(false) => self.transit_hold(false),
            None => {}
        }
        let Some((v, ui)) = self.transit.as_mut().zip(self.planet_ui.as_mut()) else {
            return Vec::new();
        };
        // Данные снаряжения приходят и после смены оружия через экран корабля.
        // У зрителя нет доступа к снаряжению другого игрока.
        let own = self.me.as_ref().filter(|m| m.player == v.map.owner);
        v.set_hull(own.map(arcade::HullGuns::new));
        self.transit_auto = v.auto;
        let mut out = v.draw(
            ui.transit_resources(),
            &self.stars,
            gfx,
            self.mouse_in && !self.arcade_ship,
        );
        if self.arcade_ship {
            self.ship_backdrop(gfx, &mut out);
            out.extend(self.draw_planet(gfx));
        } else {
            self.ship_frozen = false;
        }
        out
    }
}
