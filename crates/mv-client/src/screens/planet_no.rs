use super::shop_form::{Frame, Measure};
use crate::forms::{Form, NodeId, Rect};
use mv_proto::{ItemInfo, MeView, OrbitProbe, PlanetInfo, WildView};
use std::collections::BTreeMap;

/// Вид предмета «зонд».
pub const SATELLITE: u8 = 73;
/// Клетка сетки находок и сетка.
const CELL: (i32, i32) = (36, 28);
const COLS: i32 = 14;
const ROWS: i32 = 7;
/// Ячеек полосы зондов.
pub const STRIP: usize = 6;
/// Виды клеток в именах узлов.
const TERRAIN: [&str; 3] = ["Water", "Land", "Hill"];
/// Кадр картинки по ключу: сдвиг и размер.
type FrameOf<'a> = dyn Fn(&str) -> Option<(i32, i32, u32, u32)> + 'a;
/// Значение в строках панели — синим.
const BLUE: &str = "0,50,200";
/// Через сколько мс после ухода мыши гаснет карточка.
const CARD_LINGER: u64 = 300;
/// Шаг зонда по орбите: точек и мс.
const PROBE_STEP: i32 = 4;
const PROBE_MS: u64 = 30;

/// Что «в руке»: зонд трюма (номер предмета) или зонд с орбиты — орбита и номер предмета: при общих зондах
/// напарник мог поставить туда другой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    Hold(u32),
    Orbit(u8, u32),
}

/// Команда щелчка по панели.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WildCmd {
    ToOrbit {
        item: u32,
        orbit: u8,
        target: Option<u32>,
    },
    FromOrbit {
        orbit: u8,
        item: u32,
    },
    Swap {
        from: u8,
        to: u8,
        item: u32,
        target: Option<u32>,
    },
    Take {
        planet: u32,
        item: u32,
        col: u8,
        row: u8,
    },
    /// Зонд трюма уложен в ячейку полосы.
    Lay {
        item: u32,
    },
    /// Зонд трюма вернулся из руки.
    Back {
        item: u32,
    },
}

/// В одном кадре могут прийти и промежуточный вид от напарника, и ответ, и новый вид.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingProbe {
    Sent(u32),
    Accepted,
    Updated,
}

/// Состояние экрана необитаемой планеты.
#[derive(Clone, Debug, Default)]
pub struct Wild {
    pub view: Option<WildView>,
    pub planet: Option<PlanetInfo>,
    /// Фон `Bm.PlanetBG.<фон>` и карта поверхности `Bm.PUMaps.<…>`.
    pub bg: Option<String>,
    pub map: Option<String>,
    /// Зонды трюма по порядку ячеек полосы трюма экрана корабля.
    pub hold: Vec<ItemInfo>,
    /// Места зондов в полосе. Во время работы панели возможны свободные ячейки.
    slots: Vec<Option<u32>>,
    /// До ответа о переносе не начинаем другой перенос. Вытесненный попадает в руку только из нового трюма.
    pending: Option<PendingProbe>,
    take_displaced: bool,
    /// Место для зонда с орбиты после подтверждения сервером.
    pending_slot: Option<(u32, usize)>,
    /// Место вытесненного с орбиты зонда, когда он ляжет в трюм.
    seat: Option<(u32, usize)>,
    /// Щелчок уложил зонд в ячейку: порядок полосы ещё не перенесён в полосу трюма экрана корабля.
    pub laid: bool,
    /// Панель исследования открыта, первая ячейка полосы, рука.
    pub open: bool,
    pub page: usize,
    pub hand: Option<Hand>,
    /// Узлы путей орбит (в точках `PanelPath`), по орбитам.
    pub paths: Vec<Vec<(i32, i32)>>,
    /// Узлы-значки зондов на орбитах: узел формы, орбита, начальный `x`, время начала, мс.
    sats: Vec<(NodeId, u8, i32, u64)>,
    /// Начало пути зонда орбиты: предмет, `x`, время.
    starts: BTreeMap<u8, (u32, i32, u64)>,
    /// Зонд, поставленный щелчком: предмет, орбита, `x` под курсором — начало его пути.
    dropped: Option<(u32, u8, i32)>,
    /// Значок руки.
    hand_node: Option<NodeId>,
    /// Орбита под курсором — картинка `…A`.
    lit: Option<u8>,
    /// Оценка клада планеты анализатором — из описания звезды.
    pub treasure: Option<u8>,
    /// Предмет карточки `PII` под мышью (номер предмета).
    card: Option<u32>,
    /// Предмет под мышью сейчас и предмет, о показе которого надо сказать скриптам.
    over: Option<u32>,
    news: Option<u32>,
    /// Когда гаснет карточка, с которой ушла мышь, мс.
    card_off: Option<u64>,
}

impl Wild {
    /// Новые данные игрока: вид планеты и зонды трюма.
    /// `true` — при открытой панели той же планеты открылась находка, уже показанная силуэтом анализатора; появившаяся сразу открытой и товар молчат.
    pub fn update(&mut self, me: &MeView, planet: Option<&PlanetInfo>) -> bool {
        let was = self.view.as_ref().map(|v| v.planet);
        let shapes: Vec<u32> = self
            .view
            .iter()
            .flat_map(|v| v.finds.iter().filter(|g| !g.open && g.item.kind > 7))
            .map(|g| g.item.id)
            .collect();
        self.view = me.wild.clone();
        let same = was.is_some() && self.view.as_ref().map(|v| v.planet) == was;
        if !same {
            self.open = false;
            self.page = 0;
            self.slots.clear();
            self.starts.clear();
            self.forget();
        }
        let fresh = same
            && self.open
            && self.view.as_ref().is_some_and(|v| {
                v.finds
                    .iter()
                    .any(|g| g.open && shapes.contains(&g.item.id))
            });
        self.planet = planet.cloned();
        self.hold = me
            .gear
            .iter()
            .filter(|g| g.kind == SATELLITE)
            .cloned()
            .collect();
        self.set_order(&me.hold, false);
        if self.pending == Some(PendingProbe::Updated) {
            self.pending = None;
            if std::mem::take(&mut self.take_displaced)
                && let Some((old, _)) = self.seat
                && self.hold.iter().any(|g| g.id == old)
            {
                self.hand = Some(Hand::Hold(old));
            }
            self.seat = self
                .seat
                .filter(|&(id, _)| self.hold.iter().any(|g| g.id == id));
            self.dropped = self.dropped.filter(|&(id, k, _)| {
                self.view
                    .as_ref()
                    .and_then(|v| probe_on(v, k))
                    .is_some_and(|p| p.item.id == id)
            });
        }
        for slot in &mut self.slots {
            if slot.is_some_and(|id| !self.hold.iter().any(|g| g.id == id)) {
                *slot = None;
            }
        }
        for item in &self.hold {
            if self.slots.contains(&Some(item.id)) {
                continue;
            }
            // Вытесненный — на место поставленного, занято — на наименьшее свободное.
            let at = match self.seat.take_if(|s| s.0 == item.id) {
                Some((_, at)) if self.slots.get(at).is_some_and(Option::is_some) => {
                    let free = self.slots.iter().position(Option::is_none);
                    free.unwrap_or(self.slots.len())
                }
                Some((_, at)) => at,
                None => self.slots.len(),
            };
            if self.slots.len() <= at {
                self.slots.resize(at + 1, None);
            }
            self.slots[at] = Some(item.id);
        }
        if self.pending.is_none()
            && let Some((id, at)) = self.pending_slot.take()
            && self.hold.iter().any(|g| g.id == id)
        {
            self.place_in_strip(id, at);
        }
        while self.slots.last() == Some(&None) {
            self.slots.pop();
        }
        self.page = self.page.min(self.slots.len().saturating_sub(STRIP));
        // Рука держит то, чего уже нет, — пусто.
        let gone = match self.hand {
            Some(Hand::Hold(id)) => !self.hold.iter().any(|g| g.id == id),
            Some(Hand::Orbit(k, id)) => !(self.view.as_ref())
                .is_some_and(|v| probe_on(v, k).is_some_and(|p| p.item.id == id)),
            None => false,
        };
        if gone {
            self.hand = None;
        }
        fresh
    }

    /// Мир или планета другие: рука пуста, ответа на прежний перенос не будет.
    pub fn forget(&mut self) {
        self.hand = None;
        self.pending = None;
        self.pending_slot = None;
        self.take_displaced = false;
        self.seat = None;
        self.dropped = None;
    }

    pub fn probe_result(&mut self, id: u32, ok: bool) {
        if self.pending != Some(PendingProbe::Sent(id)) {
            return;
        }
        if ok {
            self.pending = Some(PendingProbe::Accepted);
        } else {
            self.pending = None;
            self.pending_slot = None;
            self.seat = None;
            self.take_displaced = false;
            self.dropped = None;
        }
    }

    /// Первый Me после подтверждения. До перерисовки общий зонд могут переставить ещё раз.
    pub fn probe_snapshot(&mut self) {
        if self.pending == Some(PendingProbe::Accepted) {
            self.pending = Some(PendingProbe::Updated);
        }
    }

    /// Петля сигнала: число зондов на орбитах при открытой панели — своих и общих; 0 — нет.
    pub fn signal(&self) -> usize {
        match self.view.as_ref() {
            Some(v) if self.open => v.probes.iter().filter(|p| !p.locked).count(),
            _ => 0,
        }
    }

    /// Мышь над панелью: орбита под курсором — картинка `…A`; над открытой находкой — карточка `PII` её
    /// предмета, над зондом на орбите или в полосе трюма — его карточка. Место PII не зависит от мыши.
    pub fn hover(
        &mut self,
        f: &mut Form,
        now: u64,
        lang: &dyn Fn(&str) -> Option<String>,
        frame: &Frame<'_>,
        measure: &Measure<'_>,
    ) {
        if !self.open {
            return;
        }
        let Some(v) = self.view.clone() else {
            return;
        };
        let (x, y) = f.mouse;
        let find = cell_at(f, x, y).and_then(|cell| open_find(&v, cell));
        let orbit = if find.is_some() {
            None
        } else {
            self.orbit_at(f, x, y)
        };
        if orbit != self.lit {
            for i in [self.lit, orbit].into_iter().flatten() {
                f.set_image(&format!("W{i}"), &orbit_key(&v, i, orbit == Some(i)));
            }
            self.lit = orbit;
        }
        let under = match (find, orbit) {
            (Some(g), _) => Some(g.item.clone()),
            (None, Some(k)) if !matches!(self.hand, Some(Hand::Orbit(h, _)) if h == k) => {
                probe_on(&v, k).map(owned_card)
            }
            (None, None) => slot_at(f, x, y)
                .and_then(|i| self.strip_item(self.page + i))
                .cloned(),
            _ => None,
        };
        let over = under.as_ref().map(|it| it.id);
        // Товар на поверхности события не даёт.
        if over != self.over {
            self.news = under.as_ref().filter(|it| it.kind > 7).map(|it| it.id);
        }
        self.over = over;
        let Some(it) = under.as_ref() else {
            // Ушла — карточка ещё видна, гасит её [`Self::animate`].
            if self.card.is_some() && self.card_off.is_none() {
                self.card_off = Some(now + CARD_LINGER);
            }
            return;
        };
        self.card_off = None;
        if self.card == Some(it.id) {
            return;
        }
        self.hide_card(f);
        self.over = over;
        self.card = Some(it.id);
        let (window, ..) = super::shop_form::fill_card(
            f,
            it,
            it.price,
            false,
            // Товар на поверхности — без строки «Куплено за…».
            &super::shop_form::CardAt {
                found: true,
                ..Default::default()
            },
            lang,
            frame,
            measure,
        );
        f.move_to(window, 10, 10);
        f.set_active(window, true);
    }

    /// Предмет, карточка которого показана впервые под этим наведением (`OnShowingItemInfo`), — один раз.
    pub fn take_shown(&mut self) -> Option<u32> {
        self.news.take()
    }

    /// Карточка на экране, и мышь на её предмете.
    pub fn card_held(&self) -> bool {
        self.card.is_some() && self.card == self.over
    }

    pub(super) fn hide_card(&mut self, f: &mut Form) {
        self.over = None;
        self.card = None;
        self.card_off = None;
        f.set_active("PII", false);
        f.set_active("InfoHull", false);
        f.shown_card = None;
    }

    /// Рука только там, где щелчок возьмёт зонд или открытую находку.
    pub fn can_take(&self, f: &Form) -> bool {
        if !self.open || self.hand.is_some() {
            return false;
        }
        let Some(v) = &self.view else { return false };
        let (x, y) = f.mouse;
        if cell_at(f, x, y).is_some_and(|cell| open_find(v, cell).is_some()) {
            return true;
        }
        if self.pending.is_some() {
            return false;
        }
        if let Some(i) = slot_at(f, x, y) {
            return self.strip_item(self.page + i).is_some();
        }
        self.orbit_at(f, x, y)
            .and_then(|k| probe_on(v, k))
            .is_some_and(|p| !p.locked)
    }

    /// Зонды — по порядку ячеек полосы трюма экрана корабля `cells`, чего в ней нет — в конец. `renumber` —
    /// возврат с того экрана: при открытой панели занятые места полосы раздаются зондам заново, пропуски остаются.
    pub fn set_order(&mut self, cells: &[(u8, u8, u32)], renumber: bool) {
        self.hold.sort_by_key(|g| {
            cells
                .iter()
                .position(|c| c.0 == 2 && c.2 == g.id)
                .unwrap_or(usize::MAX)
        });
        if renumber && self.open {
            let taken = self.slots.iter_mut().filter(|s| s.is_some());
            for (slot, g) in taken.zip(&self.hold) {
                *slot = Some(g.id);
            }
        }
    }

    /// Полоса трюма экрана корабля `cells` после укладки зонда щелчком: зонды — в порядке мест панели, их
    /// ячейки те же.
    pub fn lay(&self, cells: &[(u8, u8, u32)]) -> Vec<(u8, u8, u32)> {
        let probe = |c: &(u8, u8, u32)| c.0 == 2 && self.hold.iter().any(|g| g.id == c.2);
        let mut ids = (self.slots.iter().flatten())
            .filter(|id| cells.iter().any(|c| probe(c) && c.2 == **id));
        cells
            .iter()
            .map(|c| match probe(c).then(|| ids.next()).flatten() {
                Some(&id) => (2, 0, id),
                None => *c,
            })
            .collect()
    }

    fn strip_item(&self, at: usize) -> Option<&ItemInfo> {
        let id = (*self.slots.get(at)?)?;
        self.hold
            .iter()
            .find(|g| g.id == id && self.hand != Some(Hand::Hold(id)))
    }

    /// Зонд — в ячейку полосы `at`: занята — все с номером не меньше сдвигаются на один; потом, если следующий номер
    /// пуст, все бо́льшие — на один обратно.
    fn place_in_strip(&mut self, id: u32, at: usize) {
        self.laid = true;
        if let Some(old) = self.slots.iter().position(|&slot| slot == Some(id)) {
            self.slots[old] = None;
        }
        if self.slots.len() <= at {
            self.slots.resize(at + 1, None);
        }
        if self.slots[at].is_some() {
            self.slots.insert(at, Some(id));
        } else {
            self.slots[at] = Some(id);
        }
        if self.slots.get(at + 1).is_some_and(Option::is_none) {
            self.slots.remove(at + 1);
        }
        while matches!(self.slots.last(), Some(None)) {
            self.slots.pop();
        }
    }

    /// Зонд из руки — обратно: снятый с орбиты — на неё же, взятый из трюма или вытесненный — в трюм; команда миру.
    /// Рука пуста — ничего.
    pub fn give_back(&mut self) -> Option<WildCmd> {
        self.take_displaced = false;
        Some(match self.hand.take()? {
            Hand::Orbit(k, item) => WildCmd::Swap {
                from: k,
                to: k,
                item,
                target: Some(item),
            },
            Hand::Hold(item) => WildCmd::Back { item },
        })
    }

    /// Открыть или закрыть панель исследования; зонд из руки — на место, команда миру.
    pub fn toggle(&mut self, on: bool) -> Option<WildCmd> {
        self.open = on;
        let back = self.give_back();
        // При открытии зонды — в случайных узлах своих орбит.
        self.starts.clear();
        self.dropped = None;
        if on {
            self.slots = self.hold.iter().map(|item| Some(item.id)).collect();
            self.page = self.page.min(self.slots.len().saturating_sub(STRIP));
        }
        self.lit = None;
        self.over = None;
        self.card = None;
        self.card_off = None;
        back
    }

    /// Листание полосы.
    pub fn scroll(&mut self, d: i32) {
        let n = self.slots.len();
        let max = n.saturating_sub(STRIP);
        self.page = (self.page as i32 + d).clamp(0, max as i32) as usize;
    }

    /// Пути орбит из картинок (один раз).
    pub fn ensure_paths(&mut self, f: &Form, rgba: &dyn Fn(&str) -> Option<mv_media::Rgba>) {
        if !self.paths.is_empty() {
            return;
        }
        for i in 0..6 {
            let id = f.find(&format!("W{i}"));
            let at = id.map_or((0, 0), |id| f.nodes[id].pos);
            let key = format!("Bm.FormUnknown2.2W{}", i + 1);
            let nodes = rgba(&key).map(|im| orbit_nodes(&im)).unwrap_or_default();
            self.paths.push(
                nodes
                    .into_iter()
                    .map(|(x, y)| (x + at.0, y + at.1))
                    .collect(),
            );
        }
    }

    pub(super) fn too_heavy(&self, cmd: &WildCmd, free: i64) -> bool {
        let WildCmd::Take { col, row, .. } = *cmd else {
            return false;
        };
        self.view
            .as_ref()
            .and_then(|v| open_find(v, (col, row)))
            .is_some_and(|g| i64::from(g.item.size) > free)
    }

    /// Щелчок по панели в точке экрана; `None` — щелчок не по панели.
    pub fn click(&mut self, f: &Form, x: i32, y: i32) -> Option<Vec<WildCmd>> {
        if !self.open {
            return None;
        }
        let v = self.view.clone()?;
        if let Some(g) = cell_at(f, x, y).and_then(|cell| open_find(&v, cell)) {
            // У открытой находки приоритет над орбитой и с занятым курсором.
            if self.hand.is_some() {
                return Some(vec![]);
            }
            return Some(vec![WildCmd::Take {
                planet: v.planet,
                item: g.item.id,
                col: g.col,
                row: g.row,
            }]);
        }
        if self.pending.is_some() {
            return (slot_at(f, x, y).is_some() || self.orbit_at(f, x, y).is_some()).then(Vec::new);
        }
        if let Some(i) = slot_at(f, x, y) {
            return Some(match self.hand.take() {
                Some(Hand::Orbit(k, id)) => {
                    self.pending = Some(PendingProbe::Sent(id));
                    self.pending_slot = Some((id, self.page + i));
                    vec![WildCmd::FromOrbit { orbit: k, item: id }]
                }
                Some(Hand::Hold(id)) => {
                    let at = self.page + i;
                    self.place_in_strip(id, at);
                    vec![WildCmd::Lay { item: id }]
                }
                None => {
                    if let Some(g) = self.strip_item(self.page + i) {
                        self.hand = Some(Hand::Hold(g.id));
                    }
                    vec![]
                }
            });
        }
        if let Some(k) = self.orbit_at(f, x, y) {
            // Орбита под приватным зондом другого игрока: ни взять, ни поставить.
            if probe_on(&v, k).is_some_and(|p| p.locked) {
                return Some(vec![]);
            }
            let there = probe_on(&v, k).map(|p| p.item.id);
            let start = self.path_x(f, k, x, y);
            let hand = self.hand.take();
            // Стоявший — в руку, как взятый из трюма: мир кладёт его в трюм на место поставленного.
            if let (Some(id), Some(h)) = (there, hand)
                && !matches!(h, Hand::Orbit(from, _) if from == k)
            {
                let seat = match h {
                    Hand::Hold(put) => self.slots.iter().position(|s| *s == Some(put)),
                    Hand::Orbit(from, _) => Some(usize::from(from)),
                };
                self.seat = Some((id, seat.unwrap_or(self.slots.len())));
                self.take_displaced = true;
            }
            return Some(match hand {
                Some(Hand::Hold(id)) => {
                    self.pending = Some(PendingProbe::Sent(id));
                    self.dropped = start.map(|x0| (id, k, x0));
                    vec![WildCmd::ToOrbit {
                        item: id,
                        orbit: k,
                        target: there,
                    }]
                }
                // На ту же орбиту — зонд вернулся (в конец списка зондов).
                Some(Hand::Orbit(from, item)) => {
                    if from != k {
                        self.pending = Some(PendingProbe::Sent(item));
                    }
                    self.dropped = start.map(|x0| (item, k, x0));
                    vec![WildCmd::Swap {
                        from,
                        to: k,
                        item,
                        target: there,
                    }]
                }
                None => {
                    self.hand = there.map(|id| Hand::Orbit(k, id));
                    vec![]
                }
            });
        }
        None
    }

    /// Курсор над панелью «на орбите» `k`: ближе 20 точек к узлу её пути, кроме последнего; видимые орбиты.
    /// Выбранная раньше остаётся, пока курсор на ней, иначе — с наименьшим номером.
    pub fn orbit_at(&self, f: &Form, x: i32, y: i32) -> Option<u8> {
        let v = self.view.as_ref()?;
        let base = f.find("PanelPath").map(|id| f.nodes[id].rect)?;
        let (lx, ly) = (x - base.x, y - base.y);
        let on = |i: &u8| {
            self.paths.get(usize::from(*i)).is_some_and(|p| {
                p[..p.len().saturating_sub(1)]
                    .iter()
                    .any(|&(px, py)| (px - lx).pow(2) + (py - ly).pow(2) < 400)
            })
        };
        let seen = 0..v.orbits.min(6);
        (self.lit.filter(|i| seen.contains(i) && on(i))).or_else(|| seen.clone().find(on))
    }

    /// `x` ближайшей к точке экрана точки пути орбиты `k`.
    fn path_x(&self, f: &Form, k: u8, x: i32, y: i32) -> Option<i32> {
        let base = f.find("PanelPath").map(|id| f.nodes[id].rect)?;
        nearest_x(self.paths.get(usize::from(k))?, (x - base.x, y - base.y))
    }

    /// Начало пути зонда `id` орбиты `k`: прежнее; поставленного щелчком — точка под курсором; прочих — случайный узел
    /// (общий генератор интерфейса `rng`).
    fn start_of(&mut self, id: u32, k: u8, now: u64, rng: &mut u64) -> (i32, u64) {
        if let Some((_, _, x0)) = self.dropped.take_if(|d| (d.0, d.1) == (id, k)) {
            self.starts.insert(k, (id, x0, now));
        }
        if let Some(&(was, x0, at)) = self.starts.get(&k)
            && was == id
        {
            return (x0, at);
        }
        let path = self.paths.get(usize::from(k)).filter(|p| !p.is_empty());
        let x0 = path.map_or(0, |p| {
            p[super::form_sound::rand_below(rng, p.len() as u32) as usize].0
        });
        self.starts.insert(k, (id, x0, now));
        (x0, now)
    }

    /// Кадр: зонды на орбитах по путям, значок руки у курсора, карточка гаснет после ухода мыши.
    pub fn animate(&mut self, f: &mut Form, now: u64) {
        if self.card_off.is_some_and(|t| now >= t) {
            self.hide_card(f);
        }
        let mut moved = false;
        for &(id, k, x0, at) in &self.sats {
            let Some(path) = self.paths.get(usize::from(k)) else {
                continue;
            };
            let Some(pt) = path_point(path, x0, probe_run(at, now)) else {
                continue;
            };
            let (w, h) = f.nodes[id].size;
            let pos = (pt.0 - w / 2, pt.1 - h / 2);
            if f.nodes[id].pos != pos {
                f.nodes[id].pos = pos;
                moved = true;
            }
        }
        if let Some(id) = self.hand_node {
            let base = f.find("PanelResearch").map(|p| f.nodes[p].rect);
            if let Some(b) = base {
                let (w, h) = f.nodes[id].size;
                let pos = (f.mouse.0 - b.x - w / 2, f.mouse.1 - b.y - h / 2);
                if f.nodes[id].pos != pos {
                    f.nodes[id].pos = pos;
                    moved = true;
                }
            }
        }
        if moved {
            f.relayout();
        }
    }
}

/// Узлы пути орбиты по картинке: пятна непрозрачности > 32 по 4 соседям, центры, по `x`.
pub fn orbit_nodes(im: &mv_media::Rgba) -> Vec<(i32, i32)> {
    let (w, h) = (im.w as usize, im.h as usize);
    let solid = |x: usize, y: usize| im.px.get((y * w + x) * 4 + 3).is_some_and(|a| *a > 32);
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    for y0 in 0..h {
        for x0 in 0..w {
            if seen[y0 * w + x0] || !solid(x0, y0) {
                continue;
            }
            let mut stack = vec![(x0, y0)];
            seen[y0 * w + x0] = true;
            let (mut sx, mut sy, mut n) = (0usize, 0usize, 0usize);
            while let Some((x, y)) = stack.pop() {
                sx += x;
                sy += y;
                n += 1;
                let mut push = |nx: usize, ny: usize| {
                    if !seen[ny * w + nx] && solid(nx, ny) {
                        seen[ny * w + nx] = true;
                        stack.push((nx, ny));
                    }
                };
                if x > 0 {
                    push(x - 1, y);
                }
                if x + 1 < w {
                    push(x + 1, y);
                }
                if y > 0 {
                    push(x, y - 1);
                }
                if y + 1 < h {
                    push(x, y + 1);
                }
            }
            out.push(((sx / n) as i32, (sy / n) as i32));
        }
    }
    out.sort_by_key(|p| p.0);
    out
}

/// Сколько точек зонд прошёл с `at` до `now`, мс.
fn probe_run(at: u64, now: u64) -> i32 {
    (now.saturating_sub(at) / PROBE_MS) as i32 * PROBE_STEP
}

/// `x` ближайшей к точке `to` точки ломаной `path`.
fn nearest_x(path: &[(i32, i32)], to: (i32, i32)) -> Option<i32> {
    let far = |x: f64, y: f64| (x - f64::from(to.0)).powi(2) + (y - f64::from(to.1)).powi(2);
    let ends = path.iter().map(|&(x, y)| (f64::from(x), f64::from(y)));
    let feet = path.windows(2).map(|s| {
        let (ax, ay) = (f64::from(s[0].0), f64::from(s[0].1));
        let (dx, dy) = (f64::from(s[1].0) - ax, f64::from(s[1].1) - ay);
        let len = (dx * dx + dy * dy).max(1.0);
        let t = ((f64::from(to.0) - ax) * dx + (f64::from(to.1) - ay) * dy) / len;
        let t = t.clamp(0.0, 1.0);
        (ax + dx * t, ay + dy * t)
    });
    ends.chain(feet)
        .min_by(|a, b| far(a.0, a.1).total_cmp(&far(b.0, b.1)))
        .map(|p| p.0.round() as i32)
}

/// Точка пути: от `x0` вправо на `dx` по `x` с заворотом за последним узлом на первый; `y` — по отрезку между
/// соседними узлами.
pub fn path_point(path: &[(i32, i32)], x0: i32, dx: i32) -> Option<(i32, i32)> {
    let (first, last) = (path.first()?.0, path.last()?.0);
    let span = (last - first).max(1);
    let x = first + (x0 - first + dx).rem_euclid(span);
    let i = path.windows(2).position(|s| s[1].0 >= x)?;
    let (a, b) = (path[i], path[i + 1]);
    let t = if b.0 == a.0 {
        0.0
    } else {
        f64::from(x - a.0) / f64::from(b.0 - a.0)
    };
    Some((x, a.1 + (f64::from(b.1 - a.1) * t).round() as i32))
}

/// Зонд на орбите `orbit`: свой — раньше чужого (сервер так их и шлёт).
fn probe_on(v: &WildView, orbit: u8) -> Option<&OrbitProbe> {
    v.probes.iter().find(|p| p.orbit == orbit)
}

/// Предмет зонда для карточки: у чужого — строка с именем хозяина после описания.
fn owned_card(p: &OrbitProbe) -> ItemInfo {
    let mut it = p.item.clone();
    if !p.owner.is_empty() {
        let line = format!(
            "{} <color=255,240,100>{}</color>",
            super::settings::mv_word("MvProbeOwner"),
            p.owner
        );
        it.text = Some(match it.text.filter(|t| !t.is_empty()) {
            Some(t) => format!("{t}\n{line}"),
            None => line,
        });
    }
    it
}

/// Картинка орбиты `i`: под курсором — `…A`; сломанный зонд или зонд без дела — `…B`; иначе обычная.
fn orbit_key(v: &WildView, i: u8, lit: bool) -> String {
    let idle = v
        .probes
        .iter()
        .any(|p| p.orbit == i && (p.item.broken || p.days == 0));
    let end = if lit {
        "A"
    } else if idle {
        "B"
    } else {
        ""
    };
    format!("Bm.FormUnknown2.2W{}{end}", i + 1)
}

/// Клетка сетки находок под точкой экрана.
fn cell_at(f: &Form, x: i32, y: i32) -> Option<(u8, u8)> {
    let r = f.find("PanelItems").map(|id| f.nodes[id].rect)?;
    let (c, w) = ((x - r.x).div_euclid(CELL.0), (y - r.y).div_euclid(CELL.1));
    ((0..COLS).contains(&c) && (0..ROWS).contains(&w)).then_some((c as u8, w as u8))
}

/// Из нескольких находок в одной клетке видна для подбора только первая открытая.
fn open_find(v: &WildView, cell: (u8, u8)) -> Option<&mv_proto::FindView> {
    v.finds.iter().find(|g| g.open && (g.col, g.row) == cell)
}

/// Ячейка полосы зондов под точкой экрана.
fn slot_at(f: &Form, x: i32, y: i32) -> Option<usize> {
    (0..STRIP).find(|i| {
        f.find(&format!("Slot_{i}i"))
            .is_some_and(|id| f.nodes[id].rect.has(x, y))
    })
}

/// Значок зонда без окончания: свой — от сервера, иначе `Bm.Items.2Satellite<тип>_` (в реестре ресурсов — `…s` значок и
/// `…a` анимация).
pub fn probe_key(it: &ItemInfo) -> String {
    (it.icon.clone()).unwrap_or_else(|| format!("Bm.Items.2Satellite{}_", it.probe.unwrap_or(0)))
}

/// Картинка зонда на орбите и анимация ли это: при включённой анимации предметов — `…a`, иначе значок `…s`. По
/// окончанию ключа анимацию не узнать: у значка своего блока подчёркивания нет.
fn orbit_image(base: String, anim_on: bool, exists: &dyn Fn(&str) -> bool) -> (String, bool) {
    let anim = format!("{base}a");
    if anim_on && exists(&anim) {
        return (anim, true);
    }
    let still = format!("{base}s");
    (if exists(&still) { still } else { base }, false)
}

/// Значок находки: открытая — малый `…s` (у товара — значок товара), иначе `…i`; закрытая при анализаторе —
/// силуэт `…ab`.
pub fn find_key(it: &ItemInfo, open: bool, exists: &dyn Fn(&str) -> bool) -> Option<String> {
    if it.kind <= 7 {
        return if open {
            super::planet_ui::goods_icon_key(it.kind)
        } else {
            None
        };
    }
    let base = if it.kind == SATELLITE {
        probe_key(it)
    } else {
        super::shop::icon_key(it)?
    };
    let cand: Vec<String> = if open {
        vec![
            format!("{base}s"),
            format!("{base}i"),
            base.trim_end_matches('_').to_string(),
            base.clone(),
        ]
    } else {
        vec![format!("{base}ab"), "Bm.Items.2Artefact_ab".into()]
    };
    cand.into_iter().find(|k| exists(k))
}

/// Заполнить форму; `rng` — генератор интерфейса; `measure(текст, ширина)` — строк и высота строки
/// `Font.2Small`.
#[allow(clippy::too_many_arguments)]
pub fn fill(
    f: &mut Form,
    w: &mut Wild,
    now: u64,
    rng: &mut u64,
    lang: &dyn Fn(&str) -> Option<String>,
    exists: &dyn Fn(&str) -> bool,
    frame: &FrameOf<'_>,
    measure: &dyn Fn(&str, i32) -> (i32, i32),
) {
    let Some(v) = w.view.clone() else {
        return;
    };
    let name = w
        .planet
        .as_ref()
        .map(|p| p.name.clone())
        .unwrap_or_default();
    let blue = |n: i32| format!("<color={BLUE}>{n}</color>");
    if let Some(bg) = &w.bg {
        f.set_image("PlanetBG", bg);
        // Фон больше 1024×768: в (0,0) на весь экран,
        // картинка вырезана и растянута под экран, кабина скрыта.
        let big = frame(bg).is_some_and(|(_, _, iw, ih)| iw > 1024 || ih > 768);
        let size = f.size;
        if big && let Some(id) = f.find("PlanetBG") {
            let n = &mut f.nodes[id];
            n.pos = (0, 0);
            n.size = size;
            n.p.insert("MvCover".into(), "1".into());
        }
        f.set_active("CockpitImage", !big);
        f.relayout();
    }
    f.set_active("QuestInfo", false);
    f.set_active("PII", false);
    w.card = None;
    w.card_off = None;
    // Окно «о планете»: имя и описание необитаемой, неисследованные клетки по видам.
    let title = lang("Planet.Civil.Info.TextNamePlanet")
        .unwrap_or_default()
        .replace("<Planet>", &name);
    f.set_text("PanelInfo_Name", &title);
    // Неисследованных клеток по виду — числом цвета 255,240,100, ноль — `-` без цвета.
    let left = |k: usize| {
        let n = v.cells[k] - v.explored[k];
        if n > 0 {
            format!("<color=255,240,100>{n}</color>")
        } else {
            "-".to_string()
        }
    };
    let mut text: Vec<String> = (0..)
        .map_while(|i| lang(&format!("Planet.NotCivil.Info.TextAboutPlanet:{i}")))
        .map(|l| {
            l.replace("<Water>", &left(0))
                .replace("<Land>", &left(1))
                .replace("<Hill>", &left(2))
        })
        .collect();
    // Оценка клада — та же строка, что в карточке космоса.
    text.extend(
        w.treasure
            .and_then(|t| super::infoship::treasure_line(t, lang)),
    );
    let text = text.join("\n");
    f.set_text("PanelInfo_Text", &text);
    // Размер — правило `InfoStd`: текст с переносом по центру рабочей области, заголовок —
    // ширина окна − 72; место `(W − 10 − ширина, 10)` — последним.
    let (pw, ph) = super::infoship::std_size(&|tw| {
        let (n, lh) = measure(&text, tw);
        n * lh
    });
    if let Some(id) = f.find("PanelInfo_Text") {
        let n = &mut f.nodes[id];
        n.pos = (16, 65);
        n.size = (pw - 28, ph - 80);
        for (k, v) in [
            ("AlignX", "Center"),
            ("AlignY", "CenterEx"),
            ("WordWrap", "True"),
        ] {
            n.p.insert(k.into(), v.into());
        }
    }
    if let Some(id) = f.find("PanelInfo_Name") {
        f.nodes[id].size.0 = pw - 72;
    }
    if let Some(id) = f.find("PanelInfo") {
        f.nodes[id].size = (pw, ph);
    }
    f.relayout();
    f.move_to("PanelInfo", f.size.0 - 10 - pw, 10);
    f.set_active("PanelResearch", w.open);
    f.clear_added("PanelItems");
    f.clear_added("PanelSatellite");
    f.clear_added("PanelResearch");
    w.sats.clear();
    w.hand_node = None;
    if !w.open {
        return;
    }
    // Карта поверхности — в место буфера `PlanetImage`.
    if let Some(map) = &w.map {
        f.add_image("PanelResearch", map, Rect::new(58, 121, 503, 251), 100.0);
    }
    f.set_text(
        "Caption",
        &lang("FormPlanetNO.Caption")
            .unwrap_or_default()
            .replace("<Name>", &name),
    );
    let line = |k: &str, n: i32| {
        lang(&format!("FormPlanetNO.{k}"))
            .unwrap_or_default()
            .replace("<val>", &blue(n))
    };
    for (k, t) in TERRAIN.iter().enumerate() {
        f.set_text(&format!("{t}Space"), &line("Space", v.cells[k]));
        f.set_text(&format!("{t}Complate"), &line("Complate", v.explored[k]));
        f.set_active(&format!("{t}TimeLeft"), v.days[k] > 0);
        f.set_text(&format!("{t}TimeLeft"), &line("TimeLeft", v.days[k]));
    }
    f.set_active("Scan", !v.probes.is_empty());
    // В PlanetNO у GAI задана позиция без Size и Auto. Без рамки
    // отрисовщик отсекает все кадры волны как пустые.
    if let Some(id) = f.find("Scan")
        && f.nodes[id].size == (0, 0)
        && let Some(image) = f.nodes[id].param("Image")
        && let Some((_, _, width, height)) = frame(crate::forms::layout::key_of(image))
    {
        f.resize("Scan", width as i32, height as i32);
    }
    // Огоньки — виды, исследованные целиком (вода, суша, горы); свечение — пока в руке зонд.
    for (k, light) in ["Light1", "Light2", "Light3"].into_iter().enumerate() {
        f.set_active(light, v.explored[k] >= v.cells[k]);
    }
    f.set_active("Glow", w.hand.is_some());
    // Орбиты: первые «число орбит»; под курсором — `…A`, сломанный зонд или зонд без дела — `…B`.
    for i in 0..6u8 {
        f.set_active(&format!("W{i}"), i < v.orbits);
        f.set_image(&format!("W{i}"), &orbit_key(&v, i, w.lit == Some(i)));
    }
    // Находки.
    for g in &v.finds {
        let Some(key) = find_key(&g.item, g.open, exists) else {
            continue;
        };
        let (fw, fh) = frame(&key).map_or((32, 24), |(_, _, w, h)| (w as i32, h as i32));
        let cx = i32::from(g.col) * CELL.0 + CELL.0 / 2;
        let cy = i32::from(g.row) * CELL.1 + CELL.1 / 2;
        f.add_image(
            "PanelItems",
            &key,
            Rect::new(cx - fw / 2, cy - fh / 2, fw, fh),
            0.0,
        );
    }
    // Зонды на орбитах (не тот, что в руке).
    for p in &v.probes {
        if w.hand == Some(Hand::Orbit(p.orbit, p.item.id)) {
            w.starts.remove(&p.orbit);
            continue;
        }
        let base = probe_key(&p.item);
        let (key, moving) = orbit_image(base, super::settings::live().anim_item, exists);
        let (fw, fh) = frame(&key).map_or((32, 32), |(_, _, w, h)| (w as i32, h as i32));
        let path = w
            .paths
            .get(usize::from(p.orbit))
            .cloned()
            .unwrap_or_default();
        let (x0, since) = w.start_of(p.item.id, p.orbit, now, rng);
        let at = path_point(&path, x0, probe_run(since, now)).unwrap_or((0, 0));
        if let Some(id) = f.add_image(
            "PanelSatellite",
            &key,
            Rect::new(at.0 - fw / 2, at.1 - fh / 2, fw, fh),
            0.0,
        ) {
            if moving {
                f.nodes[id].kind = crate::forms::Kind::Gai;
            }
            w.sats.push((id, p.orbit, x0, since));
        }
    }
    // Полоса зондов трюма.
    for i in 0..STRIP {
        let slot = format!("Slot_{i}i");
        match w.strip_item(w.page + i) {
            Some(g) => {
                f.set_image(&slot, &format!("{}s", probe_key(g)));
                f.set_active(&slot, true);
            }
            None => f.set_active(&slot, false),
        }
    }
    f.set_disabled("ButLeft", w.page == 0);
    f.set_disabled("ButRight", w.page + STRIP >= w.slots.len());
    // Рука — значок у курсора.
    let held = match w.hand {
        Some(Hand::Hold(id)) => w.hold.iter().find(|g| g.id == id).cloned(),
        Some(Hand::Orbit(_, id)) => (v.probes.iter())
            .find(|p| p.item.id == id)
            .map(|p| p.item.clone()),
        None => None,
    };
    if let Some(g) = held {
        let key = format!("{}s", probe_key(&g));
        let (fw, fh) = frame(&key).map_or((32, 32), |(_, _, w, h)| (w as i32, h as i32));
        w.hand_node = f.add_image("PanelResearch", &key, Rect::new(0, 0, fw, fh), -10.0);
    }
}
