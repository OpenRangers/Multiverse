use mv_media::Rgba;

/// Родные пункты: ключ картинки без состояния и слово на ней.
const WORDS: [(&str, &str); 6] = [
    ("2ButNew", "НОВАЯ ИГРА"),
    ("2ButLoad", "ЗАГРУЗИТЬ"),
    ("2ButSettings", "НАСТРОЙКИ"),
    ("2ButRecords", "РЕКОРДЫ"),
    ("2ButAbout", "ОБ АВТОРАХ"),
    ("2ButExit", "ВЫХОД"),
];
/// Плашка — самое короткое слово: больше всего пустого места.
const PLATE: &str = "2ButExit";
/// Строки текста (вне — орнамент плашки), строка чистого фона над текстом, «яркая» точка буквы (сумма R+G+B).
const BAND: (u32, u32) = (6, 39);
const REF_Y: u32 = 8;
const LUM: u32 = 400;
/// Состояния кнопки.
pub const STATES: [char; 3] = ['N', 'A', 'D'];

fn px(im: &Rgba, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * im.w + x) * 4) as usize;
    [im.px[i], im.px[i + 1], im.px[i + 2], im.px[i + 3]]
}

fn put(im: &mut Rgba, x: u32, y: u32, p: [u8; 4]) {
    if x < im.w && y < im.h {
        let i = ((y * im.w + x) * 4) as usize;
        im.px[i..i + 4].copy_from_slice(&p);
    }
}

fn lum(p: [u8; 4]) -> u32 {
    if p[3] > 200 {
        u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
    } else {
        0
    }
}

/// Столбцы букв: серии столбцов с яркими точками в строках текста.
fn segments(im: &Rgba) -> Vec<(u32, u32)> {
    let hi = BAND.1.min(im.h.saturating_sub(1));
    let col = |x: u32| (BAND.0..=hi).any(|y| lum(px(im, x, y)) > LUM);
    let mut out = Vec::new();
    let mut x = 0;
    while x < im.w {
        if col(x) {
            let mut e = x;
            while e + 1 < im.w && col(e + 1) {
                e += 1;
            }
            out.push((x, e));
            x = e + 1;
        } else {
            x += 1;
        }
    }
    out
}

/// Серии → буквы слова: лишние части (у «Ы» их две) сливаются, начиная с самой узкой, с ближним соседом.
fn letters(word: &str, mut segs: Vec<(u32, u32)>) -> Option<Vec<(u32, u32)>> {
    let need = word.chars().filter(|c| *c != ' ').count();
    while segs.len() > need {
        let i = (0..segs.len()).min_by_key(|&k| segs[k].1 - segs[k].0)?;
        let gl = if i > 0 {
            segs[i].0 - segs[i - 1].1
        } else {
            u32::MAX
        };
        let gr = if i + 1 < segs.len() {
            segs[i + 1].0 - segs[i].1
        } else {
            u32::MAX
        };
        let j = if gl <= gr { i - 1 } else { i + 1 };
        let (a, b) = (i.min(j), i.max(j));
        segs[a] = (segs[a].0, segs[b].1);
        segs.remove(b);
    }
    (segs.len() == need).then_some(segs)
}

/// Плашка без текста: под буквами — столбец строки `REF_Y`.
fn plate(im: &Rgba, segs: &[(u32, u32)]) -> Rgba {
    let mut out = im.clone();
    let (Some(first), Some(last)) = (segs.first(), segs.last()) else {
        return out;
    };
    for x in first.0.saturating_sub(4)..(last.1 + 5).min(im.w) {
        for y in BAND.0..=BAND.1.min(im.h - 1) {
            put(&mut out, x, y, px(im, x, REF_Y));
        }
    }
    out
}

/// Буква `[a, b]` источника — в столбец `x`: только точки, отличные от фона своего столбца.
fn paste(dst: &mut Rgba, src: &Rgba, a: u32, b: u32, x: u32) {
    for sx in a.saturating_sub(1)..(b + 3).min(src.w) {
        let bg = px(src, sx, REF_Y);
        for y in BAND.0..=BAND.1.min(src.h - 1) {
            let p = px(src, sx, y);
            if p != bg {
                put(dst, (x + sx).saturating_sub(a), y, p);
            }
        }
    }
}

/// Слово `word` в трёх состояниях ([`STATES`]); `get` — картинка по ключу `Bm.FormMain2.<имя><состояние>`. `None` —
/// нет картинки или буквы слова нет в родных словах.
pub fn compose(get: &dyn Fn(&str) -> Option<Rgba>, word: &str) -> Option<[Rgba; 3]> {
    let key = |base: &str, s: char| format!("Bm.FormMain2.{base}{s}");
    // Буквы: по слову — серии обычного состояния и картинки трёх состояний.
    let mut segs = Vec::new();
    let mut gaps = Vec::new();
    let mut ims: Vec<[Rgba; 3]> = Vec::new();
    for (base, w) in WORDS {
        let st = [
            get(&key(base, 'N'))?,
            get(&key(base, 'A'))?,
            get(&key(base, 'D'))?,
        ];
        let (width, height) = (st[0].w, st[0].h);
        let len = width.checked_mul(height)?.checked_mul(4)? as usize;
        if height <= REF_Y
            || st
                .iter()
                .any(|im| (im.w, im.h) != (width, height) || im.px.len() != len)
        {
            return None;
        }
        let sg = letters(w, segments(&st[0]))?;
        let mut k = 0;
        for part in w.split(' ') {
            let n = part.chars().count();
            for i in 0..n.saturating_sub(1) {
                gaps.push(sg[k + i + 1].0 - sg[k + i].1);
            }
            k += n;
        }
        segs.push(sg);
        ims.push(st);
    }
    gaps.sort_unstable();
    let gap = *gaps.get(gaps.len() / 2)?;
    // Буква → (слово, серия): первое слово, где она есть.
    let mut glyphs = Vec::new();
    for ch in word.chars() {
        let found = WORDS.iter().enumerate().find_map(|(wi, (_, w))| {
            let pos = w.chars().filter(|c| *c != ' ').position(|c| c == ch)?;
            Some((wi, segs[wi][pos]))
        })?;
        glyphs.push(found);
    }
    let pi = WORDS.iter().position(|(b, _)| *b == PLATE)?;
    let width: u32 = glyphs.iter().map(|(_, (a, b))| b - a + 1).sum::<u32>()
        + gap * (glyphs.len() as u32).saturating_sub(1);
    let mk = |s: usize| {
        let pim = &ims[pi][s];
        let mut img = plate(pim, &segs[pi]);
        let mut x = pim.w.saturating_sub(width) / 2;
        for &(wi, (a, b)) in &glyphs {
            paste(&mut img, &ims[wi][s], a, b, x);
            x += b - a + 1 + gap;
        }
        img
    };
    Some([mk(0), mk(1), mk(2)])
}
