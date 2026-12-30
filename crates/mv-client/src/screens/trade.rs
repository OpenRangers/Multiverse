//! Экран торговли товарами (округление — как `Round` у Delphi: половина к чётному): что показывает строка товара и как ведёт себя окно количества — расчёт без формы и без сети. Привязка к элементам `ML.GoodsShop` и к данным сервера — отдельно.

/// Строка `i` (0…7) показывает товар номер `ROW_GOODS[i]` в обеих колонках.
pub const ROW_GOODS: [usize; 8] = [0, 1, 5, 4, 3, 2, 6, 7];

/// Товар на экране: склад, трюм, цены и границы.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Good {
    /// Количество на складе планеты и в трюме игрока.
    pub stock: u32,
    pub hold: u32,
    /// Цена покупки и продажи игроком.
    pub buy: u32,
    pub sell: u32,
    /// Текущий базовый запас галактики и границы цены галактики.
    pub base_stock: u32,
    pub min_price: u32,
    pub max_price: u32,
    /// Средняя цена покупки груза в трюме (сумма стоимости / количество).
    pub avg_cost: u32,
    /// Незаконен на этой планете.
    pub illegal: bool,
}

/// Число для `TovCnt`/`TovPrice`: десятичное; при нулевом количестве — серым.
pub fn number(v: u32, count: u32) -> String {
    if count == 0 {
        format!("<color=127,127,127>{v}</color>")
    } else {
        v.to_string()
    }
}

/// Значков запаса: `round(количество / базовый_запас · 6)`, не меньше 1 при количестве ≥ 1, не больше 6.
pub fn stock_icons(count: u32, base: u32) -> u32 {
    if count == 0 {
        return 0;
    }
    let m = (f64::from(count) / f64::from(base.max(1)) * 6.0).round_ties_even() as u32;
    m.clamp(1, 6)
}

/// Шаг значков запаса строки `i`: склад — 12 у строк 2, 4, 5, 6; трюм — 12 у строк 4, 5, 6; иначе 11.
pub fn icon_step(row: usize, hold: bool) -> i32 {
    let wide = if hold {
        matches!(row, 4..=6)
    } else {
        matches!(row, 2 | 4..=6)
    };
    if wide { 12 } else { 11 }
}

/// Линейный перевод `v` из `[a, b]` в `[c, d]` с обрезкой краями.
fn remap(v: f64, a: f64, b: f64, c: f64, d: f64) -> f64 {
    if (b - a).abs() < f64::EPSILON {
        return c;
    }
    let k = ((v - a) / (b - a)).clamp(0.0, 1.0);
    c + (d - c) * k
}

/// Значков «выгодно» у склада (0…3): `п = round(remap(цена; мин…макс → 0…100))`, `m = round(remap(п; 0…30 →
/// 3…0))`; на складе пусто — 0.
pub fn cool_stock(g: &Good) -> u32 {
    if g.stock == 0 {
        return 0;
    }
    let p = remap(
        f64::from(g.buy),
        f64::from(g.min_price),
        f64::from(g.max_price),
        0.0,
        100.0,
    )
    .round_ties_even();
    remap(p, 0.0, 30.0, 3.0, 0.0).round_ties_even() as u32
}

/// Значок «выгодно» у трюма: товар есть и цена продажи больше средней цены покупки груза.
pub fn cool_hold(g: &Good) -> bool {
    g.hold > 0 && g.sell > g.avg_cost
}

/// Цвет значений строки подсказки.
const HELP_VALUE: &str = "255,240,100";

/// Строка подсказки над строкой товара. `tpl` — шаблон `Lang.dat`: товар есть — `FormGS.BuyHelp` (склад) или
/// `FormGS.SaleHelp` (трюм) с подстановками `<Goods>`, `<Count>`, `<Cost>`, `<OldCost>`, `<Profit>`; товара нет —
/// `FormGS.NotGoodsForBuyHelp` / `NotGoodsForSaleHelp` с названием строчными буквами.
/// Значения — цветом 255,240,100, `<OldCost>` — зелёным при прибыли и красным при убытке; при нулевой прибыли — без
/// цвета; у строки склада прибыль всегда 0.
pub fn help_text(tpl: &str, name: &str, g: &Good, hold: bool) -> String {
    let (count, cost) = if hold {
        (g.hold, g.sell)
    } else {
        (g.stock, g.buy)
    };
    if count == 0 {
        return tpl.replace("<Goods>", &name.to_lowercase());
    }
    let hl = |v: &str| format!("<color={HELP_VALUE}>{v}</color>");
    let profit = if hold {
        i64::from(g.sell) - i64::from(g.avg_cost)
    } else {
        0
    };
    let old = match profit.signum() {
        1 => format!("<color=0,255,0>{}</color>", g.avg_cost),
        -1 => format!("<color=255,0,0>{}</color>", g.avg_cost),
        _ => g.avg_cost.to_string(),
    };
    tpl.replace("<Goods>", &hl(name))
        .replace("<Count>", &hl(&count.to_string()))
        .replace("<Cost>", &hl(&cost.to_string()))
        .replace("<OldCost>", &old)
        .replace("<Profit>", &hl(&profit.to_string()))
}

/// Окно количества `ML.Count`. Цена за штуку дробная: у топлива — без округления.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Count {
    pub price: f64,
    /// Наибольшее значение ползунка, предел для `Ok`, «есть место», «есть деньги»; `None` — без ограничения.
    pub max: u32,
    pub limit: u32,
    pub space: Option<i64>,
    pub money: Option<u64>,
    pub value: u32,
}

impl Count {
    /// Покупка на планете: предел `min(склад, деньги div цена)`, начальное — `min(склад, место)`,
    /// а если денег не хватает — `деньги div цена`.
    pub fn buy(g: &Good, money: u64, free: i64) -> Self {
        let afford = money.checked_div(u64::from(g.buy)).unwrap_or(u64::MAX);
        let limit = u64::from(g.stock).min(afford) as u32;
        let mut value = i64::from(g.stock).min(free.max(0)) as u32;
        if u64::from(value) * u64::from(g.buy) > money {
            value = afford.min(u64::from(u32::MAX)) as u32;
        }
        Self {
            price: f64::from(g.buy),
            max: g.stock,
            limit,
            space: Some(free),
            money: Some(money),
            value,
        }
    }

    /// Продажа: всё ограничено количеством в трюме, начальное — всё.
    pub fn sell(g: &Good) -> Self {
        Self {
            price: f64::from(g.sell),
            max: g.hold,
            limit: g.hold,
            space: None,
            money: None,
            value: g.hold,
        }
    }

    /// Склад, цена, деньги или место сменились при открытом окне: пределы — новые, значение — не больше них. Набранное
    /// сверх предела (сумма красным) — только не больше наибольшего.
    pub fn follow(&mut self, now: Self) {
        let top = if self.ok_enabled() {
            now.limit
        } else {
            now.max
        };
        let value = self.value.min(top);
        *self = Self { value, ..now };
    }

    /// Ползунок: `round(наибольшее · clamp((x − 1)/(w − 1), 0, 1))`, `w = 132`.
    pub fn drag(&mut self, x: i32) {
        let k = (f64::from(x - 1) / 131.0).clamp(0.0, 1.0);
        self.value = (f64::from(self.max) * k).round_ties_even() as u32;
    }

    /// Точка бегунка: `round(значение / наибольшее · (w − 1))`.
    pub fn bar(&self) -> i32 {
        if self.max == 0 {
            return 0;
        }
        (f64::from(self.value) / f64::from(self.max) * 131.0).round_ties_even() as i32
    }

    /// `Add`, `Sub`: ±1 в пределах `0…наибольшее`.
    pub fn step(&mut self, d: i32) {
        self.value = (i64::from(self.value) + i64::from(d)).clamp(0, i64::from(self.max)) as u32;
    }

    /// Значение кнопки `Max`: `min(есть место, предел, наибольшее)`.
    pub fn max_target(&self) -> u32 {
        let space = self
            .space
            .map_or(u32::MAX, |s| s.clamp(0, i64::from(u32::MAX)) as u32);
        space.min(self.limit).min(self.max)
    }

    /// `Max`: значение := [`Count::max_target`].
    pub fn press_max(&mut self) {
        self.value = self.max_target();
    }

    /// Сумма `round(значение · цена)`.
    pub fn sum(&self) -> u64 {
        (f64::from(self.value) * self.price)
            .round_ties_even()
            .max(0.0) as u64
    }

    /// Подписи красные: число больше места, сумма больше денег.
    pub fn over(&self) -> (bool, bool) {
        let space = self.space.is_some_and(|s| i64::from(self.value) > s);
        let money = self.money.is_some_and(|m| self.sum() > m);
        (space, money)
    }

    /// `Ok` доступна, пока значение не больше предела.
    pub fn ok_enabled(&self) -> bool {
        self.value <= self.limit
    }
}
