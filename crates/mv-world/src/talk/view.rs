//! Чей сейчас мод: сведения третьего блока у каждого игрока свои.
//!
//! Переменные скриптов — одни на мир, а третий блок модов начинается с «где игрок»: `cur_ruin =
//! GetShipRuins(Player())`, вид станции, раса — и ответы разговора на них полагаются. Пока один игрок стоит в разговоре на
//! станции, другой открывает свой экран, третий блок идёт уже для него — и первому мод отвечает пустым текстом. Поэтому то, что записал третий блок игрока, помнится до
//! его следующего ответа и перед ответом возвращается. Перемены из любого другого кода (ответы, предметы, кнопки) — общее
//! состояние мода: они уходят во все сведения и не теряются. На сутки сведения не переходят: после них разговор
//! открывается заново. Страница, которая сутки пережила (непрерывные ходы, мостик), — со своими: [`World::pages_aged`].

use crate::model::*;
use crate::scripts::script_player;
use mv_script::Value;
use mv_script::lang::{Expr, FuncDef, Stmt};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Сведения одного игрока: правила `AddDialogBlock` его меню и переменные третьих блоков — по файлам скриптов.
#[derive(Clone, Debug, Default)]
pub(crate) struct TalkView {
    /// Третий блок для игрока уже шёл: сведения есть.
    seen: bool,
    blocks: super::third::BlockRules,
    vars: BTreeMap<String, Vec<(String, Value)>>,
    /// Что посчитали ответы самого игрока: цена, выбранный предмет, услуга ([`TalkStep`]).
    said: Said,
    /// Страница пережила сутки: её значения нужны только ей, новый разговор начинается без них.
    aged: bool,
}

/// Переменные страниц скрипта, которые трогают и его сутки ([`World::pages_aged`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct PageVars {
    /// Черновики: страница пишет их с чистого листа, и код суток прежнего в них не ищет — список на экране, временное
    /// число. Заполнить список может и функция игры (`BuildListOfNewShips`), по коду записи не видно.
    drafts: BTreeSet<String>,
    /// Накопленное: ответы меняют его только от него самого (собранные деньги).
    sums: BTreeSet<String>,
}

impl PageVars {
    fn of(c: &crate::scripts::Compiled) -> Self {
        let kinds = |blocks: Vec<&Vec<Stmt>>| {
            let (mut drafts, mut rest) = (BTreeSet::new(), BTreeSet::new());
            for t in blocks.into_iter().map(|b| touches(b, &c.init)) {
                for n in t.written.iter().cloned() {
                    if t.draft(&n, &c.counters) {
                        drafts.insert(n);
                    } else {
                        rest.insert(n);
                    }
                }
                drafts.extend(t.wiped.iter().cloned());
                let whole = |n: &&String| !t.fresh.contains(*n) && !t.wiped.contains(*n);
                rest.extend(t.mutated.iter().filter(whole).cloned());
            }
            (drafts, rest)
        };
        let (drafts, sums) = kinds(
            (c.dialogs.iter())
                .chain(&c.replies)
                .chain(&c.answer_text)
                .chain(&c.answer_choose)
                .chain([&c.third])
                .collect(),
        );
        let (_, kept) = kinds(
            [&c.turn]
                .into_iter()
                .chain(&c.day)
                .chain(&c.enter)
                .collect(),
        );
        Self {
            sums: sums.difference(&drafts).cloned().collect(),
            drafts: drafts.difference(&kept).cloned().collect(),
        }
    }
}

/// Значения переменных по скрипту и имени.
type Said = BTreeMap<(String, String), Value>;

/// Ответ игрока, пока он исполняется. Ответ считает цену и ставит реплику, следующий ответ по этой цене
/// платит: `cost` у мода одна, и двое продавцов кристаллов `ShuBounty` получили оба по цене второго. Поэтому переменная, которую ответ записал, не читая прежнего значения, до следующего ответа
/// этого игрока — его; остальные видят последнее записанное, как раньше. Переменная, которую ответ сперва прочёл
/// (счётчик `CisCount = CisCount + 1`), — общая. Общий и счётчик, который код сбрасывает только по условию: `EvoAmmoBox`
/// обнуляет купленные контейнеры «1 января», и покупка гостя возвращала прежний счёт поверх покупки хозяина.
#[derive(Clone, Debug, Default)]
pub(crate) struct TalkStep {
    me: ShipId,
    /// Своё от прежних ответов.
    said: Said,
    /// Значения, которые стояли на месте своих до этого ответа.
    shared: Said,
    mine: BTreeSet<(String, String)>,
    written: BTreeSet<(String, String)>,
    /// Общее, которое ответ поменял: показанное другим по нему устарело ([`World::talk_outdated`]).
    changed: BTreeSet<(String, String)>,
}

/// Страницы модов на экранах игроков и общие переменные их скриптов перед сутками.
#[derive(Default)]
pub(crate) struct Pages {
    who: Vec<(PlayerId, BTreeSet<String>, TalkView)>,
    vars: BTreeMap<String, Vec<mv_script::Var>>,
}

/// Переменные, которые присваивает третий блок `third`, — и сам, и через функции скрипта из `init`; по имени.
pub(crate) fn entry_vars(third: &[Stmt], init: &[Stmt]) -> Vec<String> {
    let mut funcs = BTreeMap::new();
    for s in init.iter().chain(third) {
        find_funcs(s, &mut funcs);
    }
    let mut out = BTreeSet::new();
    let mut called = BTreeSet::new();
    walk_all(third, &mut out, &mut called);
    let mut done = BTreeSet::new();
    while let Some(name) = called.iter().find(|n| !done.contains(*n)).cloned() {
        if let Some(f) = funcs.get(&name) {
            let mut inner = BTreeSet::new();
            walk_all(&f.body, &mut inner, &mut called);
            let mut own = f.params.iter().map(|p| p.name.clone()).collect();
            f.body.iter().for_each(|s| declared(s, &mut own));
            out.extend(inner.difference(&own).cloned());
        }
        done.insert(name);
    }
    out.into_iter().collect()
}

fn find_funcs(s: &Stmt, out: &mut BTreeMap<String, Arc<FuncDef>>) {
    match s {
        Stmt::Func(f) => {
            out.insert(f.name.clone(), f.clone());
        }
        Stmt::Block(b) => b.iter().for_each(|s| find_funcs(s, out)),
        _ => {}
    }
}

/// Имена, объявленные в теле функции: это не переменные скрипта.
fn declared(s: &Stmt, out: &mut BTreeSet<String>) {
    match s {
        Stmt::Decl(_, names) => out.extend(names.iter().map(|(n, _)| n.clone())),
        Stmt::Block(b) => b.iter().for_each(|s| declared(s, out)),
        Stmt::If(_, a, b) => {
            declared(a, out);
            b.iter().for_each(|s| declared(s, out));
        }
        Stmt::While(_, a) | Stmt::For(_, _, _, a) => declared(a, out),
        Stmt::Catch(a, _, b) | Stmt::Finally(a, b) => {
            declared(a, out);
            declared(b, out);
        }
        _ => {}
    }
}

fn walk_all(code: &[Stmt], out: &mut BTreeSet<String>, called: &mut BTreeSet<String>) {
    code.iter().for_each(|s| walk(s, out, called));
}

fn walk(s: &Stmt, out: &mut BTreeSet<String>, called: &mut BTreeSet<String>) {
    if let Stmt::Decl(_, v) = s {
        out.extend(v.iter().map(|(n, _)| n.clone()));
    }
    let mut e = |x: &Expr| names(x, out, called);
    match s {
        Stmt::Decl(_, v) => v.iter().filter_map(|(_, x)| x.as_ref()).for_each(e),
        Stmt::Expr(x) => e(x),
        Stmt::Block(b) => walk_all(b, out, called),
        Stmt::If(x, a, b) => {
            e(x);
            walk(a, out, called);
            b.iter().for_each(|s| walk(s, out, called));
        }
        Stmt::While(x, a) => {
            e(x);
            walk(a, out, called);
        }
        Stmt::For(a, b, c, body) => {
            a.iter().chain(b).chain(c).for_each(e);
            walk(body, out, called);
        }
        Stmt::Throw(x) => x.iter().for_each(e),
        Stmt::Catch(a, _, b) | Stmt::Finally(a, b) => {
            walk(a, out, called);
            walk(b, out, called);
        }
        Stmt::Scope(_)
        | Stmt::Empty
        | Stmt::Break
        | Stmt::Continue
        | Stmt::Exit
        | Stmt::Func(_) => {}
    }
}

fn names(x: &Expr, out: &mut BTreeSet<String>, called: &mut BTreeSet<String>) {
    match x {
        Expr::Assign(a, b) => {
            if let Expr::Name(n) = &**a {
                out.insert(n.clone());
            }
            names(a, out, called);
            names(b, out, called);
        }
        Expr::Unary(_, a) | Expr::Member(a, _) => names(a, out, called),
        Expr::Binary(_, a, b) | Expr::Index(a, b) => {
            names(a, out, called);
            names(b, out, called);
        }
        Expr::Call(f, args) => {
            if let Expr::Name(n) = &**f {
                called.insert(n.clone());
            }
            args.iter().for_each(|a| names(a, out, called));
        }
        Expr::Steps(v) => v.iter().for_each(|a| names(a, out, called)),
        _ => {}
    }
}

/// Как код обходится с переменными скрипта: по имени — первое упоминание было записью и были ли записи вообще. Ветки
/// не различаются: «сперва записал» — о порядке текста.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Touches {
    /// Записаны раньше, чем прочитаны: прежнее значение коду не нужно.
    pub fresh: BTreeSet<String>,
    pub written: BTreeSet<String>,
    /// Прочитаны, пока записаны только в одной из веток: прежнее значение ещё нужно.
    weak: BTreeSet<String>,
    /// Меняются от самих себя (`x = x + 1`) раньше всякой другой записи.
    counted: BTreeSet<String>,
    /// Записаны заново при всяком исполнении.
    always: BTreeSet<String>,
    /// Массивы, которые код меняет на месте.
    mutated: BTreeSet<String>,
    /// Из них те, что он сперва опустошил (`ArrayClear`), не заглянув: прежнее содержимое ему не нужно.
    wiped: BTreeSet<String>,
    read: BTreeSet<String>,
    writes_money: bool,
    takes_storage: bool,
    /// Меняет запас товара на рынке.
    pub trades_goods: bool,
}

impl Touches {
    /// Прежнее значение коду не нужно. `counters` — счётчики скрипта ([`counters`]).
    fn draft(&self, n: &str, counters: &BTreeSet<String>) -> bool {
        self.fresh.contains(n) && !(self.weak.contains(n) && counters.contains(n))
    }

    /// Общее, которое код может поменять.
    fn shared<'a>(&'a self, counters: &'a BTreeSet<String>) -> impl Iterator<Item = &'a String> {
        (self.written.union(&self.mutated)).filter(|n| !self.draft(n, counters))
    }
}

/// Счётчики скрипта: переменные, которые хоть один блок `blocks` меняет от них самих и ни один не пишет заново без
/// условия. Вторые — номер страницы, временное число: они свои у каждого.
pub(crate) fn counters<'a>(
    blocks: impl Iterator<Item = &'a Vec<Stmt>>,
    init: &[Stmt],
) -> BTreeSet<String> {
    let (mut counted, mut always) = (BTreeSet::new(), BTreeSet::new());
    for t in blocks.map(|b| touches(b, init)) {
        counted.extend(t.counted);
        always.extend(t.always);
    }
    counted.retain(|n| !always.contains(n));
    counted
}

/// Упоминания переменных в коде `code`, вместе с функциями скрипта, которые он зовёт (`init` — где они объявлены).
pub(crate) fn touches(code: &[Stmt], init: &[Stmt]) -> Touches {
    let mut funcs = BTreeMap::new();
    for s in init.iter().chain(code) {
        find_funcs(s, &mut funcs);
    }
    let mut w = Walk {
        funcs: &funcs,
        out: Touches::default(),
        own: Vec::new(),
        calls: Vec::new(),
        sure: BTreeSet::new(),
    };
    code.iter().for_each(|s| w.stmt(s));
    w.out.always = w.sure.intersection(&w.out.fresh).cloned().collect();
    w.out
}

struct Walk<'a> {
    funcs: &'a BTreeMap<String, Arc<FuncDef>>,
    out: Touches,
    /// Имена, объявленные в телах функций на пути вызова: это не переменные скрипта.
    own: Vec<BTreeSet<String>>,
    /// Функции на пути вызова — рекурсия дальше не идёт.
    calls: Vec<String>,
    /// Записаны к этому месту в любой ветке.
    sure: BTreeSet<String>,
}

/// Код `s` дальше не идёт: последним действием — выход.
fn leaves(s: &Stmt) -> bool {
    match s {
        Stmt::Exit | Stmt::Throw(_) | Stmt::Break | Stmt::Continue => true,
        Stmt::Block(b) => b.iter().any(leaves),
        _ => false,
    }
}

/// Имя массива, в котором лежит `x`: `a`, `a[1]`, `a[1].b`.
fn root(x: &Expr) -> Option<&str> {
    match x {
        Expr::Name(n) => Some(n),
        Expr::Index(a, _) | Expr::Member(a, _) => root(a),
        _ => None,
    }
}

impl Walk<'_> {
    fn seen(&self, n: &str) -> bool {
        self.out.read.contains(n) || self.out.written.contains(n)
    }

    fn mine(&self, n: &str) -> bool {
        self.own.last().is_some_and(|o| o.contains(n))
    }

    fn write(&mut self, n: &str) {
        if self.mine(n) {
            return;
        }
        if !self.seen(n) {
            self.out.fresh.insert(n.into());
        }
        self.out.written.insert(n.into());
        self.sure.insert(n.into());
    }

    /// Массив, лежащий под `x`, меняется на месте.
    fn mutate(&mut self, x: &Expr) {
        if let Some(n) = root(x).filter(|n| !self.mine(n)) {
            self.out.mutated.insert(n.into());
        }
    }

    /// Код, который может и не исполниться.
    fn maybe(&mut self, run: impl FnOnce(&mut Self)) {
        let sure = self.sure.clone();
        run(self);
        self.sure = sure;
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Decl(_, v) => {
                for (n, x) in v {
                    if let Some(x) = x {
                        self.expr(x);
                    }
                    self.write(n);
                }
            }
            Stmt::Expr(x) => self.expr(x),
            Stmt::Block(b) => b.iter().for_each(|s| self.stmt(s)),
            Stmt::If(x, a, b) => {
                self.expr(x);
                let before = self.sure.clone();
                self.stmt(a);
                let yes = std::mem::replace(&mut self.sure, before);
                b.iter().for_each(|s| self.stmt(s));
                // Дальше код идёт только из ветки, которая не кончилась выходом.
                if b.as_ref().is_some_and(|b| leaves(b)) {
                    self.sure = yes;
                } else if !leaves(a) {
                    self.sure.retain(|n| yes.contains(n));
                }
            }
            Stmt::While(x, a) => {
                self.expr(x);
                self.maybe(|w| w.stmt(a));
            }
            Stmt::For(a, b, c, body) => {
                a.iter().chain(b).for_each(|x| self.expr(x));
                self.maybe(|w| {
                    w.stmt(body);
                    c.iter().for_each(|x| w.expr(x));
                });
            }
            Stmt::Throw(x) => x.iter().for_each(|x| self.expr(x)),
            Stmt::Catch(a, _, b) => {
                self.maybe(|w| w.stmt(a));
                self.maybe(|w| w.stmt(b));
            }
            Stmt::Finally(a, b) => {
                self.stmt(a);
                self.stmt(b);
            }
            Stmt::Scope(_)
            | Stmt::Empty
            | Stmt::Break
            | Stmt::Continue
            | Stmt::Exit
            | Stmt::Func(_) => {}
        }
    }

    fn expr(&mut self, x: &Expr) {
        match x {
            Expr::Name(n) if !self.mine(n) => {
                if self.out.fresh.contains(n) && !self.sure.contains(n) {
                    self.out.weak.insert(n.clone());
                }
                self.out.read.insert(n.clone());
            }
            Expr::Assign(a, b) => {
                let new = root(a).is_some_and(|n| !self.mine(n) && !self.seen(n));
                self.expr(b);
                match &**a {
                    Expr::Name(n) => {
                        if new && self.out.read.contains(n) {
                            self.out.counted.insert(n.clone());
                        }
                        self.write(n);
                    }
                    a => {
                        self.mutate(a);
                        self.expr(a);
                    }
                }
            }
            Expr::Unary(_, a) | Expr::Member(a, _) => self.expr(a),
            Expr::Binary(_, a, b) | Expr::Index(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            Expr::Call(f, args) => {
                if matches!(&**f, Expr::Name(n) if n == "ArrayClear")
                    && let Some(n) = args.first().and_then(root)
                    && !self.mine(n)
                    && !self.seen(n)
                {
                    self.out.wiped.insert(n.into());
                }
                args.iter().for_each(|a| self.expr(a));
                let Expr::Name(n) = &**f else {
                    return self.expr(f);
                };
                let Some(d) = self.funcs.get(n).cloned() else {
                    if n.starts_with("Array") && n != "ArrayDim" {
                        args.first().into_iter().for_each(|a| self.mutate(a));
                    }
                    self.out.writes_money |= n == "ShipMoney" && args.len() == 2;
                    self.out.takes_storage |= n == "GetItemFromStorage";
                    self.out.trades_goods |= n == "PlanetSetGoods"
                        || n == "GoodsAdd" && !matches!(args.last(), Some(Expr::Int(0)));
                    return;
                };
                if self.calls.contains(n) {
                    return;
                }
                let mut own = d.params.iter().map(|p| p.name.clone()).collect();
                d.body.iter().for_each(|s| declared(s, &mut own));
                self.calls.push(n.clone());
                self.own.push(own);
                d.body.iter().for_each(|s| self.stmt(s));
                self.own.pop();
                self.calls.pop();
            }
            Expr::Steps(v) => v.iter().for_each(|a| self.expr(a)),
            _ => {}
        }
    }
}

/// Массивы и объекты у модов — хранилища: они общие.
fn is_plain(v: &Value) -> bool {
    matches!(
        v,
        Value::Int(_) | Value::Dword(_) | Value::Float(_) | Value::Str(_) | Value::Empty
    )
}

/// Простые значения переменных `vars` с именами `entry` (по порядку имён).
pub(crate) fn plain(vars: &[mv_script::Var], entry: &[String]) -> Vec<(String, Value)> {
    vars.iter()
        .filter(|v| is_plain(&v.value) && entry.binary_search(&v.name).is_ok())
        .map(|v| (v.name.clone(), v.value.clone()))
        .collect()
}

impl World {
    pub(super) fn mod_offer_changed(&self, sid: ShipId, st: ShipId, act: &super::Act) -> bool {
        use super::Act;
        use crate::scripts::{REF_ITEM, REF_PLANET, REF_SHIP};
        if self.players.len() < 2 {
            return false;
        }
        let index = match act {
            Act::Inject(i) => i.script,
            Act::Script { script, .. } => *script,
            _ => return false,
        };
        let Some(r) = self.ai.scripts.scripts.get(index) else {
            return false;
        };
        let Some(c) = self.script_code.get(&r.file) else {
            return false;
        };
        let var = |name: &str| {
            r.init_vars
                .iter()
                .find(|v| v.name == name)
                .map(|v| &v.value)
        };
        let money = self.ships.get(&sid).map_or(0, |s| i64::from(s.ai.money));
        match (r.file.as_str(), act) {
            ("Script.Mod_ExpImplants", Act::Inject(i)) => {
                let Some(code) = i.dialog.and_then(|d| c.dialogs.get(d)) else {
                    return false;
                };
                let t = touches(code, &c.init);
                if !t.writes_money {
                    return false;
                }
                ["biomm_cost", "biomm_cost_pb"].into_iter().any(|name| {
                    if !t.read.contains(name) {
                        return false;
                    }
                    let Some(Value::Array(a)) = var(name) else {
                        return false;
                    };
                    a.items()
                        .get(i.data as usize)
                        .is_none_or(|v| v.value.as_i64() > money)
                })
            }
            ("Script.Mod_EvoSB", Act::Script { answer, .. }) => {
                let Some(code) = c.answer_choose.get(*answer as usize) else {
                    return false;
                };
                let t = touches(code, &c.init);
                if !t.takes_storage
                    || !t.read.contains("cur_module")
                    || !t.read.contains("cur_item")
                {
                    return false;
                }
                let Some(item) = var("cur_item") else {
                    return false;
                };
                let matches =
                    |g: &GearItem| i64::from(REF_ITEM | g.id) == item.as_i64() && g.mm.is_some();
                let mates = self.store_mates(sid);
                let aboard = self
                    .ships
                    .get(&sid)
                    .is_some_and(|s| s.gear.equipment.iter().any(matches));
                let here = self.stored_items.iter().any(|x| {
                    x.place_kind != 0
                        && x.place == st
                        && mates.contains(&x.ship)
                        && matches(&x.item)
                });
                !(aboard || here) || var("cost").is_some_and(|cost| cost.as_i64() > money)
            }
            ("Script.Mod_ExpPilotBridge", Act::Script { answer, .. }) => {
                let Some(code) = c.answer_choose.get(*answer as usize) else {
                    return false;
                };
                let t = touches(code, &c.init);
                if !t.takes_storage
                    || !t.read.contains("transfer_list_done")
                    || !t.read.contains("point_1")
                {
                    return false;
                }
                let (Some(Value::Array(list)), Some(from)) =
                    (var("transfer_list_done"), var("point_1"))
                else {
                    return false;
                };
                let mates = self.store_mates(sid);
                let here = |ship: ShipId, kind: u8, place: u32| {
                    let tag = if kind == 0 { REF_PLANET } else { REF_SHIP };
                    mates.contains(&ship) && i64::from(tag | place) == from.as_i64()
                };
                // Первая ячейка служебная. Если хотя бы одной вещи уже нет на исходном
                // складе, мод списал бы всю сумму за неполную партию.
                list.items().iter().skip(1).any(|v| {
                    let selected =
                        |id: u32| id != 0 && i64::from(REF_ITEM | id) == v.value.as_i64();
                    !self
                        .stored_items
                        .iter()
                        .any(|x| selected(x.item.id) && here(x.ship, x.place_kind, x.place))
                        && !self.storage.iter().any(|x| {
                            x.count > 0 && selected(x.id) && here(x.ship, x.place_kind, x.place)
                        })
                }) || var("transfer_cargo_cost").is_some_and(|cost| cost.as_i64() > money)
            }
            _ => false,
        }
    }

    /// Третий блок игрока скриптов кончился: запомнить, что он записал; `guest` — шли только скрипты, которые говорят и с
    /// гостем. В партии на одного помнить не для кого.
    pub(super) fn view_save(&mut self, guest: bool) {
        let Some(me) = script_player(self).filter(|_| self.players.len() > 1) else {
            return;
        };
        let mut view = TalkView {
            seen: true,
            blocks: self.dialog_blocks.clone(),
            said: (self.talk_views.get_mut(&me))
                .map(|v| std::mem::take(&mut v.said))
                .unwrap_or_default(),
            // Тот же разговор, что и до суток: новый начинается с [`World::page_over`].
            aged: self.talk_views.get(&me).is_some_and(|v| v.aged),
            ..TalkView::default()
        };
        let mut twins = BTreeSet::new();
        // Чужие скрипты этому игроку ничего не показали: вернуть их прежние значения с его ответом — откатить чужой сюжет.
        // Запуск за одного игрока (`clan_story.rs`) и так показывает только ему: помнить нечего.
        for (i, r) in self.ai.scripts.scripts.iter().enumerate() {
            if r.owner != 0 || !self.script_heard(i, me, guest) {
                continue;
            }
            let entry = self.script_code.get(&r.file).map(|c| &c.entry[..]);
            let Some(entry) = entry.filter(|e| !e.is_empty()) else {
                continue;
            };
            // Два запуска одного файла по имени не различить.
            if (view.vars)
                .insert(r.file.clone(), plain(&r.init_vars, entry))
                .is_some()
            {
                twins.insert(r.file.clone());
            }
        }
        view.vars.retain(|f, v| !twins.contains(f) && !v.is_empty());
        self.talk_views.insert(me, view);
    }

    /// Правила `AddDialogBlock` разговора игрока корабля `me` стали такими; в партии на одного помнить не для кого.
    pub(super) fn blocks_store(&mut self, me: ShipId) {
        if self.players.len() > 1 {
            let blocks = self.dialog_blocks.clone();
            if !blocks.is_empty() || self.talk_views.contains_key(&me) {
                self.talk_views.entry(me).or_default().blocks = blocks;
            }
        }
    }

    /// Правила игрока скриптов — на место: код идёт вне ответа и третьего блока (кнопка мода, событие предмета), а
    /// `dialog_blocks` остались от того, чьё меню собрано последним.
    pub(crate) fn blocks_load(&mut self) {
        if self.players.len() > 1
            && self.script_flow.third_now.is_none()
            && let Some(me) = script_player(self)
        {
            let view = self.talk_views.get(&me);
            self.dialog_blocks = view.map(|v| v.blocks.clone()).unwrap_or_default();
        }
    }

    /// Перед ответом игрока корабля `me`: скрипты снова видят его, а не того, чей третий блок шёл последним.
    pub(crate) fn view_restore(&mut self, me: ShipId) {
        if self.players.len() > 1 {
            let view = self.talk_views.get(&me);
            self.dialog_blocks = view.map(|v| v.blocks.clone()).unwrap_or_default();
        }
        if let Some(view) = self.talk_views.get(&me).filter(|v| v.seen) {
            for r in (self.ai.scripts.scripts.iter_mut()).filter(|r| r.owner == 0) {
                for (name, value) in view.vars.get(&r.file).into_iter().flatten() {
                    if let Some(v) = r.init_vars.iter_mut().find(|v| v.name == *name) {
                        v.value.clone_from(value);
                    }
                }
            }
        }
        // Своё от прежних ответов — поверх: общее на его месте помнится до конца ответа.
        if let Some(mut step) = self.talk_step.take() {
            for (key, value) in &step.said {
                if let Some(v) = self.script_var(key) {
                    step.shared
                        .insert(key.clone(), std::mem::replace(v, value.clone()));
                }
            }
            self.talk_step = Some(step);
        }
    }

    /// Переменная скрипта по файлу и имени; у двух запусков одного файла — никакая: по имени их не различить.
    fn script_var(&mut self, (file, name): &(String, String)) -> Option<&mut Value> {
        let mut runs = self
            .ai
            .scripts
            .scripts
            .iter_mut()
            .filter(|r| r.file == *file && r.owner == 0);
        let rec = runs.next()?;
        if runs.next().is_some() {
            return None;
        }
        (rec.init_vars.iter_mut().find(|v| v.name == *name)).map(|v| &mut v.value)
    }

    /// Ответ игрока корабля `me` начался. В партии на одного различать некого, кроме страницы, пережившей сутки.
    pub(crate) fn step_open(&mut self, me: ShipId) {
        let alone =
            self.players.len() < 2 && (self.talk_views.get(&me)).is_none_or(|v| v.said.is_empty());
        if alone || self.talk_step.is_some() {
            return;
        }
        let said = (self.talk_views.get_mut(&me))
            .map(|v| std::mem::take(&mut v.said))
            .unwrap_or_default();
        self.talk_step = Some(TalkStep {
            me,
            mine: said.keys().cloned().collect(),
            said,
            ..TalkStep::default()
        });
    }

    /// Общие переменные, которые код мода `code` может поменять за ответ игрока, с нынешними значениями. `None` — ответа
    /// сейчас нет или код не мода.
    pub(crate) fn step_before(
        &self,
        code: &[Stmt],
        compiled: &crate::scripts::Compiled,
        locals: &[mv_script::Var],
    ) -> Option<(Touches, Vec<mv_script::Var>)> {
        self.talk_step.as_ref().filter(|_| compiled.from_mod)?;
        let t = touches(code, &compiled.init);
        let was = (t.shared(&compiled.counters))
            .filter_map(|n| locals.iter().find(|v| v.name == *n).cloned())
            .collect();
        Some((t, was))
    }

    /// Код мода `file` прошёл во время ответа; `third` — это третий блок: его записи помнят сведения игрока.
    pub(crate) fn step_note(
        &mut self,
        file: &str,
        counters: &BTreeSet<String>,
        (t, was): (Touches, Vec<mv_script::Var>),
        third: bool,
    ) {
        let own = crate::scripts::own::own_names(file);
        let Some(mut step) = self.talk_step.take() else {
            return;
        };
        for n in t.written.iter().filter(|n| !own.contains(&n.as_str())) {
            let key = (file.to_string(), n.clone());
            if third {
                step.mine.remove(&key);
            } else if t.draft(n, counters) {
                step.mine.insert(key.clone());
            }
            step.written.insert(key);
        }
        // Список страницы, пережившей сутки: правка на месте — тоже запись.
        for n in &t.mutated {
            let key = (file.to_string(), n.clone());
            if step.mine.contains(&key) {
                step.written.insert(key);
            }
        }
        for v in was.into_iter().filter(|v| !own.contains(&v.name.as_str())) {
            let key = (file.to_string(), v.name);
            if !step.mine.contains(&key)
                && !third
                && self.script_var(&key).is_some_and(|now| *now != v.value)
            {
                step.changed.insert(key);
            }
        }
        self.talk_step = Some(step);
    }

    /// Ответ кончился: записанное для игрока — ему; своё, которого ответ не трогал, уступает место общему.
    pub(crate) fn step_close(&mut self) {
        let Some(mut step) = self.talk_step.take() else {
            return;
        };
        let mut said = Said::new();
        for key in &step.mine {
            let value = if step.written.contains(key) {
                let list = step.said.get(key).is_some_and(|v| !is_plain(v));
                (self.script_var(key))
                    .map(|v| v.clone())
                    .filter(|v| is_plain(v) || list)
            } else {
                step.said.remove(key)
            };
            if let Some(v) = value {
                said.insert(key.clone(), v);
            }
        }
        for (key, value) in std::mem::take(&mut step.shared) {
            if !step.written.contains(&key)
                && let Some(v) = self.script_var(&key)
            {
                *v = value;
            }
        }
        self.talk_views.entry(step.me).or_default().said = said;
        if step.changed.is_empty() {
            return;
        }
        for (id, p) in &self.players {
            if p.ship != step.me && (p.station.as_ref()).is_some_and(|t| t.planet.is_none()) {
                let old = self.talk_dirty.entry(*id).or_default();
                old.extend(step.changed.iter().cloned());
            }
        }
    }

    /// Страницы модов на экранах игроков перед сутками и общие переменные их скриптов ([`World::pages_aged`]).
    pub(crate) fn pages_seen(&mut self) -> Pages {
        let mut out = Pages::default();
        for (id, p) in &self.players {
            let Some(t) = p.station.as_ref().filter(|t| t.planet.is_none()) else {
                continue;
            };
            let mut files = BTreeSet::new();
            for line in &t.answers {
                let (a, b) = match &line.act {
                    super::Act::Inject(i) => (Some(i.script), i.code.as_ref().map(|c| c.0)),
                    super::Act::Script { script, .. } | super::Act::Reply { script, .. } => {
                        (Some(*script), None)
                    }
                    _ => (None, None),
                };
                for r in [a, b].into_iter().flatten() {
                    let Some(r) = self.ai.scripts.scripts.get(r) else {
                        continue;
                    };
                    if self.script_code.get(&r.file).is_none_or(|c| !c.from_mod) {
                        continue;
                    }
                    files.insert(r.file.clone());
                    (out.vars.entry(r.file.clone())).or_insert_with(|| r.init_vars.clone());
                }
            }
            if !files.is_empty() {
                let view = self.talk_views.get(&p.ship).cloned().unwrap_or_default();
                out.who.push((*id, files, view));
            }
        }
        for (id, ..) in &out.who {
            self.talk_aged.entry(*id).or_default();
        }
        out
    }

    /// Сутки прошли, а страница мода осталась на экране (непрерывные ходы). Сведения её игрока и черновики, которые
    /// затёр код суток, — прежние: моды держат список страницы и временный список дня в одной переменной, и ответ «третья
    /// строка» брал бы чужое. Настоящие данные, которые сутки поменяли, на странице устарели: сбор «Слэпстартера»
    /// кончился, на его месте другой — и пожертвование уходило другой организации. Накопленное не в
    /// счёт: собранные деньги растут каждые сутки, а предложение то же. Страницу за сутки показали заново —
    /// [`World::set_talk`] запись снял.
    pub(crate) fn pages_aged(&mut self, seen: Pages) {
        let mut moved = Vec::new();
        for (file, vars) in &seen.vars {
            let Some(code) = self.script_code.get(file).cloned() else {
                continue;
            };
            let own = crate::scripts::own::own_names(file);
            let kinds = code.pages.get_or_init(|| PageVars::of(&code));
            // `CurShip` ставит движок перед каждым кодом.
            let ours = |v: &&mv_script::Var| v.name != "CurShip" && !own.contains(&v.name.as_str());
            for v in vars.iter().filter(ours) {
                let key = (file.clone(), v.name.clone());
                if self.script_var(&key).is_some_and(|now| *now != v.value)
                    && !(kinds.sums.contains(&v.name) && is_plain(&v.value))
                {
                    moved.push((key, v.value.clone(), kinds.drafts.contains(&v.name)));
                }
            }
        }
        for (id, files, mut view) in seen.who {
            let (Some(aged), Some(ship)) = (
                self.talk_aged.get_mut(&id),
                self.players.get(&id).map(|p| p.ship),
            ) else {
                continue;
            };
            for (key, was, draft) in moved.iter().filter(|m| files.contains(&m.0.0)) {
                if *draft {
                    view.said.entry(key.clone()).or_insert_with(|| was.clone());
                } else {
                    view.said.remove(key);
                    aged.insert(key.clone());
                }
            }
            view.aged = true;
            self.talk_views.entry(ship).or_insert(view);
        }
    }

    /// Разговор начинается заново: значения страницы, пережившей сутки, ему не нужны.
    pub(crate) fn page_over(&mut self, me: ShipId) {
        if let Some(v) = self.talk_views.get_mut(&me).filter(|v| v.aged) {
            v.aged = false;
            v.said.clear();
        }
    }

    /// Страница устарела, вместо неё будет новая: значения прежней — долой, общее — на место.
    pub(super) fn step_drop(&mut self) {
        let Some(mut step) = self.talk_step.take() else {
            return;
        };
        for (key, value) in std::mem::take(&mut step.shared) {
            if let Some(v) = self.script_var(&key) {
                *v = value;
            }
        }
        step.said.clear();
        step.mine.clear();
        self.talk_step = Some(step);
    }

    /// Ответ `act` — сделка по общим данным мода, которые поменялись (`dirty`), пока игрок читал показанное: список
    /// хранилища `ExpRC` сдвинулся, и выдавался соседний микромодуль.
    pub(super) fn talk_outdated(
        &self,
        dirty: Option<&BTreeSet<(String, String)>>,
        act: &super::Act,
    ) -> bool {
        use super::Act;
        let Some(dirty) = dirty.filter(|d| !d.is_empty()) else {
            return false;
        };
        let mut deal = false;
        let mut stale = false;
        let mut check = |script: usize, injected: Option<&[mv_script::lang::Stmt]>| {
            let Some(r) = self.ai.scripts.scripts.get(script) else {
                return;
            };
            let Some(c) = self.script_code.get(&r.file) else {
                return;
            };
            let code = injected.or_else(|| match act {
                Act::Inject(i) => i.dialog.and_then(|d| c.dialogs.get(d)).map(Vec::as_slice),
                Act::Script { answer, .. } => {
                    c.answer_choose.get(*answer as usize).map(Vec::as_slice)
                }
                _ => None,
            });
            let Some(code) = code else { return };
            let t = touches(code, &c.init);
            deal |= t.writes_money
                || t.takes_storage
                || t.trades_goods
                || t.shared(&c.counters).next().is_some();
            stale |= t.read.iter().any(|n| {
                let key = (r.file.clone(), n.clone());
                !t.draft(n, &c.counters)
                    && dirty.contains(&key)
                    && !self
                        .talk_step
                        .as_ref()
                        .is_some_and(|s| s.said.contains_key(&key))
            });
        };
        match act {
            Act::Inject(i) => {
                // Вставка может прочитать цену в одном скрипте и оплатить её в другом.
                if let Some((caller, code)) = &i.code
                    && let Ok(block) = mv_script::lang::compile(code)
                {
                    check(*caller, Some(&block));
                }
                check(i.script, None);
            }
            Act::Script { script, .. } => check(*script, None),
            _ => {}
        }
        deal && stale
    }

    /// Код скрипта `file` не из третьего блока поменял `was` на `now` — перемена общая.
    pub(crate) fn view_share(
        &mut self,
        file: &str,
        was: &[(String, Value)],
        now: &[(String, Value)],
    ) {
        for (name, value) in now {
            if was.iter().any(|(n, v)| n == name && v == value) {
                continue;
            }
            for vars in self
                .talk_views
                .values_mut()
                .filter_map(|v| v.vars.get_mut(file))
            {
                if let Some((_, v)) = vars.iter_mut().find(|(n, _)| n == name) {
                    v.clone_from(value);
                }
            }
        }
    }
}
