//! Блок анимированных цветов карты: подряд идущие блоки — текущий цвет ARGB, варианты
//! (последовательность и метка), выбранный вариант, размер блока; последовательность — текущий кадр, число кадров,
//! цвета. Стены и вершины треугольников ссылаются на начало блока и берут его текущий цвет.
//!
//! Кадр меняется каждый такт вида боя (и на паузе); до первого такта боя все цвета — 0 (прозрачный чёрный), первый
//! показанный кадр — 1. Бой из меню: у блока с выбором 0 — первый вариант с меткой 0.
//!
//! В бою партии выбор 1…3 зависит от узла за соответствующим выходом.

use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
struct Seq {
    frame: usize,
    colors: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
struct Block {
    current: u32,
    chosen: i32,
    /// Варианты: последовательность и метка.
    variants: Vec<(Seq, i32)>,
    /// Вариант боя.
    sel: Option<usize>,
}

/// Цвета карты: блоки по порядку и смещения их начал.
#[derive(Clone, Debug, Default)]
pub struct Colors {
    blocks: Vec<Block>,
    at: BTreeMap<i32, usize>,
}

fn i32_at(b: &[u8], o: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

impl Colors {
    /// Разбор области цветов карты; ошибка — смещение, где разбор сломался.
    pub fn parse(b: &[u8]) -> Result<Colors, usize> {
        let mut c = Colors::default();
        let mut o = 0usize;
        while o < b.len() {
            let current = i32_at(b, o).ok_or(o)? as u32;
            let n = usize::try_from(i32_at(b, o + 4).ok_or(o)?).map_err(|_| o)?;
            let chosen = i32_at(b, o + 8).ok_or(o)?;
            let size = usize::try_from(i32_at(b, o + 12).ok_or(o)?).map_err(|_| o)?;
            if size == 0 {
                return Err(o);
            }
            let mut variants = Vec::with_capacity(n.min((b.len() - o) / 8));
            for v in 0..n {
                let p = o + 16 + 8 * v;
                let seq_off = usize::try_from(i32_at(b, p).ok_or(p)?).map_err(|_| p)?;
                let label = i32_at(b, p + 4).ok_or(p)?;
                let s = o + seq_off;
                let frame = usize::try_from(i32_at(b, s).ok_or(s)?).map_err(|_| s)?;
                let k = usize::try_from(i32_at(b, s + 4).ok_or(s)?).map_err(|_| s)?;
                let colors = (0..k)
                    .map(|i| i32_at(b, s + 8 + 4 * i).map(|x| x as u32).ok_or(s))
                    .collect::<Result<Vec<_>, _>>()?;
                variants.push((Seq { frame, colors }, label));
            }
            c.at.insert(o as i32, c.blocks.len());
            c.blocks.push(Block {
                current,
                chosen,
                variants,
                sel: None,
            });
            o += size;
        }
        Ok(c)
    }

    /// Число блоков.
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Начинается ли блок со смещения `off`.
    pub fn has(&self, off: i32) -> bool {
        self.at.contains_key(&off)
    }

    /// Вход в бой из меню: выбор ≥ 0 — первый вариант с меткой 0 (нет такого — первый); выбор < 0 — цвет 0.
    pub fn start_battle(&mut self) {
        self.start_with_exits([None; 3]);
    }

    /// У выхода выбирается вариант с ближайшей меткой после поправки шкалы.
    pub fn start_with_exits(&mut self, exits: [Option<u8>; 3]) {
        let adjusted = |v: i32| {
            if v < 20 {
                i64::from(v) - 10
            } else {
                i64::from(v)
            }
        };
        for b in &mut self.blocks {
            let target = (1..=3)
                .contains(&b.chosen)
                .then(|| exits[(b.chosen - 1) as usize])
                .flatten()
                .and_then(|k| [1, 2, 21, 22, 31, 32].get(usize::from(k)).copied());
            b.sel = if b.chosen < 0 {
                None
            } else if let Some(want) = target {
                b.variants
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, (_, label))| adjusted(*label).abs_diff(adjusted(want)))
                    .map(|(i, _)| i)
            } else {
                b.variants
                    .iter()
                    .position(|(_, l)| *l == 0)
                    .or((!b.variants.is_empty()).then_some(0))
            };
        }
    }

    /// Такт вида боя: у выбранной последовательности кадр + 1 по кругу, текущий цвет — цвет кадра; без выбора — 0.
    pub fn tick(&mut self) {
        for b in &mut self.blocks {
            let Some(s) = b.sel.and_then(|i| b.variants.get_mut(i)).map(|v| &mut v.0) else {
                b.current = 0;
                continue;
            };
            if s.colors.is_empty() {
                b.current = 0;
                continue;
            }
            s.frame += 1;
            if s.frame >= s.colors.len() {
                s.frame = 0;
            }
            b.current = s.colors[s.frame];
        }
    }

    /// Текущий цвет ARGB блока со смещением `off`; нет такого блока — 0.
    pub fn get(&self, off: i32) -> u32 {
        self.at.get(&off).map_or(0, |&i| self.blocks[i].current)
    }
}

/// ARGB → RGBA 0…1.
pub fn rgba(argb: u32) -> [f32; 4] {
    let c = |s: u32| ((argb >> s) & 0xFF) as f32 / 255.0;
    [c(16), c(8), c(0), c(24)]
}
