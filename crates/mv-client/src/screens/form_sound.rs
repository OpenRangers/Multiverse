//! Звуки экрана: блок `Sound` формы `ML.<экран>` — `Open` при открытии, `Close`
//! при закрытии и группы фоновых звуков. Группа — звуки «вес = ключ» (имя параметра `1`, `1:0`… — вес до двоеточия) и
//! пауза `NextTime = a-b` мс: следующий звук — через случайное целое от `a` до `b` после прежнего. Группа играет, если её
//! `Section` = 0 (нет) или равен разделу экрана (планета и правительство: раса планеты + 1, у главной пиратской — 0).
//! Всем группам назначается срок от открытия экрана. Звук своего раздела играет строго после срока.

use mv_data::cfg::BlockPar;

#[derive(Clone, Debug, Default)]
struct Group {
    next: (u32, u32),
    section: i32,
    keys: Vec<(u32, String)>,
    due: Option<u64>,
}

/// Звуки одного экрана.
#[derive(Clone, Debug, Default)]
pub struct FormSound {
    pub open: Option<String>,
    pub close: Option<String>,
    groups: Vec<Group>,
}

/// Вес из имени параметра: `1`, `1:0`, `2`… (одинаковые имена в дереве).
fn weight(name: &str) -> Option<u32> {
    name.split(':').next()?.trim().parse().ok()
}

/// Число `0…n−1` генератора интерфейса (xorshift; мир не трогает).
pub fn rand_below(x: &mut u64, n: u32) -> u32 {
    *x ^= *x << 13;
    *x ^= *x >> 7;
    *x ^= *x << 17;
    (*x % u64::from(n.max(1))) as u32
}

impl FormSound {
    /// Блок `ML.<screen>.Sound` дерева `Main.dat`; нет блока — экран без звуков.
    pub fn load(main: &BlockPar, screen: &str) -> Self {
        let mut s = Self::default();
        let Some(b) = main.block(&format!("ML.{screen}.Sound")) else {
            return s;
        };
        s.groups.extend(b.blocks().map(|(_, g)| group(g)));
        for (name, v) in b.params() {
            match name {
                "Open" => s.open = Some(v.trim().to_string()),
                "Close" => s.close = Some(v.trim().to_string()),
                _ => {}
            }
        }
        s
    }

    /// Часы групп — заново (экран открылся снова после перерыва: пропущенное не догоняется).
    pub fn reset(&mut self) {
        for g in &mut self.groups {
            g.due = None;
        }
    }

    /// Такт: часы `now` мс, раздел экрана, генератор; ключи звуков групп, которым пора.
    pub fn tick(&mut self, now: u64, section: i32, rng: &mut u64) -> Vec<String> {
        let mut out = Vec::new();
        for g in &mut self.groups {
            let span = |rng: &mut u64| {
                u64::from(g.next.0)
                    + u64::from(rand_below(rng, g.next.1.saturating_sub(g.next.0) + 1))
            };
            let due = match g.due {
                Some(t) => t,
                None => {
                    let t = now + span(rng);
                    g.due = Some(t);
                    t
                }
            };
            if now <= due || (g.section != 0 && g.section != section) {
                continue;
            }
            g.due = Some(now + span(rng));
            let sum: u32 = g.keys.iter().map(|k| k.0).sum();
            if sum == 0 {
                continue;
            }
            let mut r = rand_below(rng, sum);
            for (w, k) in &g.keys {
                if r < *w {
                    out.push(k.clone());
                    break;
                }
                r -= w;
            }
        }
        out
    }
}

fn group(b: &BlockPar) -> Group {
    let mut g = Group {
        next: (5000, 5000),
        ..Group::default()
    };
    for (name, v) in b.params() {
        match name {
            "NextTime" => {
                let (a, c) = v
                    .split_once('-')
                    .or_else(|| v.split_once(','))
                    .unwrap_or((v, v));
                let a = a.trim().parse().unwrap_or(5000);
                g.next = (a, c.trim().parse().unwrap_or(a).max(a));
            }
            "Section" => g.section = v.trim().parse().unwrap_or(0),
            n => {
                if let Some(w) = weight(n) {
                    g.keys.push((w, v.trim().to_string()));
                }
            }
        }
    }
    g
}
