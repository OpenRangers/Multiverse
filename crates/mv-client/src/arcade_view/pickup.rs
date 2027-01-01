//! Подбор на арене партии. Проекция нужна только для мыши.
//! В бой уходит номер предмета, дистанцию по шару проверяет общий такт.
use super::*;
use crate::gfx::Vert;
use crate::screens::{planet_ui::goods_icon_key, shop};
use mv_proto::ItemInfo;

fn icon(it: &ItemInfo) -> Option<String> {
    goods_icon_key(it.kind).or_else(|| shop::icon_key(it))
}

fn space_key(main: &mv_data::cfg::BlockPar, it: &ItemInfo, i: usize) -> Option<String> {
    if it.kind > 7 {
        return None;
    }
    let t = match it.size {
        ..=29 => 0,
        30..=59 => 1,
        _ => 2,
    };
    let v = main.get(&format!("Data.SE.Item.m{t}_{}.2Image", i % 3))?;
    Some(v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// Картинка выброшенного предмета — как в космосе: `2Image` блока `first`, если он есть, иначе
/// `block`.
fn thrown_key(main: &mv_data::cfg::BlockPar, it: &mv_proto::SpaceItemInfo) -> Option<String> {
    let key = |b: &str| main.get(&format!("Data.SE.Item.{b}.2Image"));
    let v = (it.first.as_deref().and_then(key)).or_else(|| key(&it.block))?;
    Some(v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// Что лежит на арене под номером `i`: куча узла или выброшенное.
fn lying(net: &Net, i: usize) -> Option<(&ItemInfo, Option<&mv_proto::SpaceItemInfo>)> {
    if let Some(it) = net.start.pickups.get(i) {
        return Some((it, None));
    }
    let (_, _, thrown) = net.drops.get(i - net.start.pickups.len())?;
    Some((thrown.info.as_ref()?, Some(thrown)))
}

fn project(cam: &Camera, centre: (f32, f32), pos: Pos) -> Option<(f32, f32)> {
    let p = cam.project(to_xyz(pos.lon, pos.polar, cam.radius))?;
    (p.z < cam.horizon_z(0.)).then_some((
        centre.0 + p.x.round_ties_even() as f32,
        centre.1 + p.y.round_ties_even() as f32,
    ))
}

/// Куча под курсором. Круг и курсор ставятся один раз, при наведении: круг стоит там, где был корабль, и за ним
/// не едет.
pub(super) struct Hover {
    /// Место кучи и своё место в бою.
    item: usize,
    slot: usize,
    /// Где стоял корабль.
    at: Pos,
    /// Условия подбора были выполнены: курсор `Take`.
    take: bool,
}

/// Вершин круга подбора.
const CIRCLE: usize = 31;
const YELLOW: [f32; 3] = [1.0, 1.0, 0.0];

/// Круг подбора: замкнутая ломаная из 31 хорды по дуге `reach` от `pos` — отрезки связей карты галактики с волной
/// прозрачности без бега. Последняя хорда проводится дважды. Хорды с концом за горизонтом нет.
fn circle(out: &mut Vec<Vert>, cam: &Camera, centre: (f32, f32), pos: Pos, reach: f64) {
    let point = |k: usize| {
        let course = (k % CIRCLE) as f64 * 360.0 / CIRCLE as f64;
        let (x, y) = project(cam, centre, pos.moved_along(course, reach, cam.radius))?;
        Some((x as i32, y as i32))
    };
    for k in (0..CIRCLE).chain([CIRCLE - 1]) {
        let (Some(a), Some(b)) = (point(k), point(k + 1)) else {
            continue;
        };
        crate::screens::galaxy::wu_points(a, b, Some(0), |x, y, alpha| {
            let (x, y) = (x as f32, y as f32);
            let v = |x, y| Vert {
                pos: [x, y],
                color: [YELLOW[0], YELLOW[1], YELLOW[2], f32::from(alpha) / 255.0],
            };
            let (r, d) = (x + 1.0, y + 1.0);
            out.extend([v(x, y), v(r, y), v(x, d), v(r, y), v(r, d), v(x, d)]);
        });
    }
}

impl ArcadeView {
    /// Своё место в бою и куча под мышью — первая по списку.
    fn hovered_pickup(&self) -> Option<(usize, usize)> {
        let net = self.net.as_ref()?;
        let Source::Live { battle, .. } = &self.src else {
            return None;
        };
        if self.msg.is_some()
            || self.approach
            || self.depart.is_some()
            || battle.view != 0
            || self.form.hover.is_some()
            || net.end.is_some()
        {
            return None;
        }
        let slot = net.start.participants.iter().position(|&id| id == net.me)?;
        let (w, h) = self.form.size;
        let (x, y) = self.form.mouse;
        let centre = (w as f32 / 2., h as f32 / 2.);
        battle
            .field
            .pickups
            .iter()
            .enumerate()
            .filter(|(_, p)| p.taken.is_none())
            .find(|(_, p)| {
                project(&self.cam, centre, p.pos)
                    .is_some_and(|(u, v)| (x as f32 - u).hypot(y as f32 - v) < 16.)
            })
            .map(|(i, _)| (slot, i))
    }

    /// Мышь сдвинулась: куча под ней та же — круг и курсор прежние, другая — строятся заново.
    pub(super) fn pickup_hover(&mut self) {
        let now = self.hovered_pickup();
        if now.is_some_and(|(_, i)| self.pickup_hover.as_ref().is_some_and(|h| h.item == i)) {
            return;
        }
        self.pickup_hover = now.and_then(|(slot, item)| {
            let Source::Live { battle, .. } = &self.src else {
                return None;
            };
            let ship = battle.pilots.get(slot).map_or(battle.player, |p| p.ship);
            Some(Hover {
                item,
                slot,
                at: battle.obj(ship)?.pos,
                take: battle.can_take(slot, item, false),
            })
        });
    }

    /// Куча под курсором, если она ещё на арене и идёт бой.
    fn hover_now(&self) -> Option<&Hover> {
        let h = self.pickup_hover.as_ref()?;
        let Source::Live { battle, .. } = &self.src else {
            return None;
        };
        let here = battle.field.pickups.get(h.item)?.taken.is_none();
        (here && battle.view == 0 && self.msg.is_none() && self.depart.is_none()).then_some(h)
    }

    /// Щелчок по куче: условия подбора проверяются заново.
    pub(super) fn take_click(&self) -> Option<u16> {
        let h = self.hover_now()?;
        let Source::Live { battle, .. } = &self.src else {
            return None;
        };
        if !battle.can_take(h.slot, h.item, false) {
            return None;
        }
        u16::try_from(h.item).ok()
    }

    /// Круг подбора — в слое стен-дуг.
    pub(super) fn pickup_circle(&self, centre: (f32, f32), out: &mut Vec<Vert>) {
        if let (Some(h), Source::Live { battle, .. }) = (self.hover_now(), &self.src) {
            circle(out, &self.cam, centre, h.at, f64::from(battle.field.reach));
        }
    }

    /// Курсор `Take` над кучей, которую можно взять.
    pub(crate) fn take_cursor(&self) -> bool {
        self.hover_now().is_some_and(|h| h.take)
    }

    pub(super) fn pickup_draw(&mut self, centre: (f32, f32), out: &mut Vec<Draw>) {
        self.form.set_active("InfoItem", false);
        if self.depart.is_some() {
            return;
        }
        let hover = self.hover_now().map(|h| h.item);
        let (Some(net), Source::Live { battle, .. }) = (&self.net, &self.src) else {
            return;
        };
        let now = self.now_ms();
        for (i, x) in battle.field.pickups.iter().enumerate() {
            let Some((it, thrown)) = lying(net, i).filter(|_| x.taken.is_none()) else {
                continue;
            };
            let Some((u, v)) = project(&self.cam, centre, x.pos) else {
                continue;
            };
            let main = &self.res.cfg.main;
            let space = match thrown {
                Some(t) => thrown_key(main, t),
                None => space_key(main, it, i),
            };
            let native = space.is_some();
            let Some(key) = space.or_else(|| icon(it)) else {
                continue;
            };
            let Some(pic) = self.res.pic(&key) else {
                continue;
            };
            let (w, h) = pic.size;
            let k = if native {
                0.5
            } else {
                16. / w.max(h).max(1) as f32
            };
            let start = i as u32 * 17;
            out.push(Draw {
                tex: pic.tex,
                pipe: Pipe::Sprite,
                inst: Inst {
                    center: [u, v],
                    half: [k * w as f32, k * h as f32],
                    rot: 0.,
                    color: [1.; 4],
                    extra: [0.; 4],
                    uv: pic.sheet.as_ref().map_or([0., 0., 1., 1.], |s| {
                        s.uv(if native {
                            s.frame_at(start, now, 50)
                        } else {
                            0
                        })
                    }),
                },
            });
        }
        let Some(i) = hover else {
            return;
        };
        let Some((it, _)) = lying(net, i) else {
            return;
        };
        match &self.pickup_card {
            Some((k, window)) if *k == i => self.form.set_active(window, true),
            _ => {
                let window = item_info(&mut self.form, &mut self.res, it);
                self.pickup_card = Some((i, window));
            }
        }
    }
}

/// Тот же шаблон 2Item, что и у предметов в космосе. Высота в исходной
/// форме отрицательная, её даёт разметка текста и полоски прочности.
pub(super) fn item_info(f: &mut Form, res: &mut Res, it: &ItemInfo) -> &'static str {
    use crate::screens::shop_form;
    let small = res.font("Font.2Small");
    let lang = |key: &str| crate::forms::build::lang(&res.cfg, key);
    let measure = |text: &str, w: i32| {
        let Some(font) = &small else {
            return (0, 0);
        };
        (crate::forms::label::rows(font, text, w), font.line_height())
    };
    let (window, _, _) =
        shop_form::fill_space_card(f, it, false, &lang, &|k| res.frame(k), &measure);
    f.set_active(window, true);
    f.relayout();
    window
}
