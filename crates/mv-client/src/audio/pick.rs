//! Выбор дорожки музыки: заслонка скрипта, категория места, замена на `All`.
//! Без звука и потоков: проигрыватель исполняет итог ([`Step`]).

use super::{Mood, weighted};
use mv_core::Rng;

/// Категория: (вес, путь в пакетах).
pub(super) type List = Vec<(u32, String)>;

/// С заслонкой выпавшую последнюю дорожку выбирают заново, всего не больше стольких раз.
const LOCK_TRIES: usize = 21;

/// Что звучит в миг выбора.
#[derive(Clone, Copy)]
pub(super) struct Now<'a> {
    /// Последняя запущенная дорожка, помнится и после конца.
    pub last: Option<&'a str>,
    /// Она ещё звучит — в том числе затухает.
    pub sounds: bool,
}

/// Что делать проигрывателю.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Ничего: дорожка доигрывает, ждущая очередная остаётся.
    Keep,
    /// Текущая затухает; очередная — эта (`None` — не ставится).
    Fade(Option<String>),
    /// «Стоп сразу», затем эта.
    Cut(Option<String>),
    /// Текущая затухает; эта звучит до границы 2 с и гаснет.
    Brief(String),
}

/// Состояние выбора.
pub(super) struct Choice {
    mood: Mood,
    /// Категория места: с неё — следующая дорожка.
    pub list: List,
    /// Запасная категория `All`.
    pub all: List,
    /// Категория-заслонка скрипта.
    lock: Option<List>,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            mood: Mood::Silent,
            list: List::new(),
            all: List::new(),
            lock: None,
        }
    }
}

fn same(a: &str, b: Option<&str>) -> bool {
    b.is_some_and(|b| a.eq_ignore_ascii_case(b))
}

fn has(list: &List, now: Now) -> bool {
    now.sounds && list.iter().any(|(_, p)| same(p, now.last))
}

/// Случайная дорожка категории по весам.
fn pick(list: &List, rng: &mut Rng) -> Option<String> {
    let sum: u32 = list.iter().map(|m| m.0).sum();
    (sum > 0).then(|| list[weighted(list, rng.below(sum))].1.clone())
}

/// Выбор из заслонки: не последняя запущенная, если выйдет.
fn pick_lock(list: &List, last: Option<&str>, rng: &mut Rng) -> Option<String> {
    let mut next = None;
    for _ in 0..LOCK_TRIES {
        let p = pick(list, rng)?;
        let again = same(&p, last);
        next = Some(p);
        if !again {
            break;
        }
    }
    next
}

impl Choice {
    /// Выбор из `list`; выпала последняя запущенная — дорожка из `All` (п. 3).
    fn fresh(&self, list: &List, last: Option<&str>, rng: &mut Rng) -> Option<String> {
        let p = pick(list, rng)?;
        if same(&p, last) {
            return pick(&self.all, rng).or(Some(p));
        }
        Some(p)
    }

    /// «Играть категорию»: заслонка сильнее; звучащая дорожка из категории доигрывает. Пустая категория (у места нет
    /// своей) музыку не меняет.
    fn play(&self, list: &List, now: Now, rng: &mut Rng) -> Step {
        let next = match &self.lock {
            Some(l) if has(l, now) => return Step::Keep,
            Some(l) => pick_lock(l, now.last, rng),
            None if has(list, now) => return Step::Keep,
            None => self.fresh(list, now.last, rng),
        };
        next.map_or(Step::Keep, |p| Step::Fade(Some(p)))
    }

    /// Обстановка: из тишины — выбор места; в тишину — «затихнуть», каждый раз (дорожку скрипта тоже).
    pub fn mood(&mut self, mood: Mood, now: Now, rng: &mut Rng) -> Step {
        let was = std::mem::replace(&mut self.mood, mood);
        match mood {
            Mood::Silent => Step::Fade(None),
            Mood::Menu if was == mood => Step::Keep,
            Mood::Menu => self.play(&self.list, now, rng),
        }
    }

    /// Экран загрузки: «затихнуть» только без заслонки.
    pub fn hush(&mut self) -> Step {
        if self.lock.is_some() {
            return Step::Keep;
        }
        self.mood = Mood::Silent;
        Step::Fade(None)
    }

    /// Экран загрузки закрылся: дорожка места `list` — на 3 с ([`Step::Brief`]). Под заслонкой нет
    /// ни выбора, ни затухания.
    pub fn loaded(&mut self, list: List, now: Now, rng: &mut Rng) -> Step {
        self.list = list;
        if self.lock.is_some() {
            return Step::Keep;
        }
        let next = if has(&self.list, now) {
            now.last.map(String::from)
        } else {
            self.fresh(&self.list, now.last, rng)
        };
        next.map_or(Step::Keep, Step::Brief)
    }

    /// Выбор музыки экрана.
    pub fn place(&mut self, list: List, now: Now, rng: &mut Rng) -> Step {
        self.list = list;
        match self.mood {
            Mood::Menu => self.play(&self.list, now, rng),
            Mood::Silent => Step::Keep,
        }
    }

    /// Дорожка кончилась — музыка места, если место не молчит. Экран без своей музыки (категории нет) ничего не
    /// выбирает — и под заслонкой: она подменяет категорию, а просить нечего.
    pub fn idle(&self, now: Now, rng: &mut Rng) -> Step {
        match self.mood {
            Mood::Menu if self.list.is_empty() => Step::Keep,
            Mood::Menu => self.play(&self.list, now, rng),
            Mood::Silent => Step::Keep,
        }
    }

    /// Категория на одну дорожку (бой): дальше — снова категория места.
    pub fn once(&self, list: &List, now: Now, rng: &mut Rng) -> Step {
        match self.mood {
            Mood::Menu => self.play(list, now, rng),
            Mood::Silent => Step::Keep,
        }
    }

    /// Музыка события квеста: звучащая гаснет всегда. Она уже из категории события — следующей идёт
    /// категория места.
    pub fn event(&self, list: &List, now: Now, rng: &mut Rng) -> Step {
        if self.mood == Mood::Silent {
            return Step::Keep;
        }
        Step::Fade(match &self.lock {
            Some(l) => pick_lock(l, now.last, rng),
            None if has(list, now) => self.fresh(&self.list, now.last, rng),
            None => self.fresh(list, now.last, rng),
        })
    }

    /// `StartMusic`, в обход заслонки: ровно этот файл (`exact`) или категория — с заменой на `All` по п. 3.
    pub fn script(&self, list: &List, exact: bool, now: Now, rng: &mut Rng) -> Option<String> {
        if exact {
            pick(list, rng)
        } else {
            self.fresh(list, now.last, rng)
        }
    }

    /// Заслонка скрипта (`None` — снять): непустая сразу играет, звучащая из неё доигрывает.
    pub fn set_lock(&mut self, lock: Option<List>, now: Now, rng: &mut Rng) -> Step {
        self.lock = lock;
        match self.lock {
            Some(_) => self.play(&self.list, now, rng),
            None => Step::Keep,
        }
    }
}
