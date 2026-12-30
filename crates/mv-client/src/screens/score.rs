use crate::forms::{Event, Form, Kind, NodeId, Rect, build, res::Res};

const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
/// Звания 0…7 — ключи `Rank.<имя>`.
pub const RANKS: [&str; 8] = [
    "Rookie",
    "Cadet",
    "Pilot",
    "Wingman",
    "Leader",
    "Ace",
    "Commander",
    "Admiral",
];
/// Метка записи и версия файла.
const MARK: u32 = 205;
const VERSION: u32 = 2;
pub const ROWS: usize = 11;
const ROW_H: i32 = 51;
const SELECTED: &str = "255,222,0";
/// Второй жёлтый подставленных значений: звание, награды, задания, планетарные бои, `<N>` подсказок, вопрос
/// «удалить запись». Прочие — цветом выбранной строки.
const PALE: &str = "255,240,100";

/// Подставленное значение цветом `color`.
fn tint(color: &str, v: &str) -> String {
    format!("<color={color}>{v}</color>")
}

/// Запись таблицы.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub win: bool,
    pub levels: [u8; 8],
    pub name: String,
    pub face: u8,
    pub race: u8,
    pub turn: u32,
    pub rank: u8,
    pub pirate_rank: u8,
    /// Убито прочих, пиратов, доминаторов; освобождено систем; убито в аркаде.
    pub kills: [u32; 5],
    pub rewards: u32,
    pub reward_ids: Vec<u8>,
    pub exp: u32,
    pub skills: [u8; 6],
    pub disq: bool,
    pub marks: Vec<u8>,
    pub galaxy_seed: u32,
    /// Задания: успех, вид, номер.
    pub quests: Vec<[u8; 3]>,
    pub battles: u32,
    /// Исходы: Блазер, Келлер, Террон, пираты.
    pub ends: [u8; 4],
    pub history: Vec<[u8; 34]>,
}

impl Record {
    fn is_result(&self) -> bool {
        !self.marks.is_empty() || self.galaxy_seed != 0 || !self.history.is_empty()
    }

    /// Процент сложности: `(Σ (50·уровень + 50)) div 8`.
    pub fn percent(&self) -> u32 {
        self.levels
            .iter()
            .map(|&l| 50 * u32::from(l) + 50)
            .sum::<u32>()
            / 8
    }

    /// Очки: поражение — 0; победа — `round(опыт · П / 100 / max(7, (ход − 300) / 365)^1,3)`, затем поправка за
    /// нерешённые сюжеты и пиратов.
    pub fn score(&self) -> u32 {
        if !self.win {
            return 0;
        }
        let years = ((f64::from(self.turn) - 300.0) / 365.0).max(7.0);
        let s = f64::from(self.exp) * f64::from(self.percent()) / 100.0 / years.powf(1.3);
        let mut s = round_even(s);
        let all3 = self.ends[..3].iter().all(|&e| e != 0);
        if !all3 || self.ends[3] == 4 {
            s = if self.pirate_rank >= 7 || self.ends[3] == 3 || all3 {
                (s as f64 * 0.75).floor() as u64
            } else {
                s / 2
            };
        }
        s as u32
    }

    /// Успешных заданий каждого вида (доставка, корабль, квест, система, защита корабля).
    pub fn quest_counts(&self) -> [u32; 5] {
        let mut c = [0; 5];
        for q in self.quests.iter().filter(|q| q[0] != 0) {
            if let Some(v) = c.get_mut(usize::from(q[1])) {
                *v += 1;
            }
        }
        c
    }
}

/// Округление Delphi (`Round`): половина — к чётному.
fn round_even(x: f64) -> u64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 && (r as u64) % 2 == 1 {
        (r - 1.0) as u64
    } else {
        r as u64
    }
}

struct Rd<'a> {
    b: &'a [u8],
    o: usize,
}

impl Rd<'_> {
    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.o..self.o + n)?;
        self.o += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|s| s[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.bytes(2).map(|s| u16::from_le_bytes([s[0], s[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.bytes(4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn str16(&mut self) -> Option<String> {
        let mut u = Vec::new();
        loop {
            match self.u16()? {
                0 => break,
                c => u.push(c),
            }
        }
        Some(String::from_utf16_lossy(&u))
    }
    fn record(&mut self) -> Option<Record> {
        if self.u32()? != MARK {
            return None;
        }
        let mut r = Record {
            win: self.u8()? != 0,
            ..Record::default()
        };
        r.levels.copy_from_slice(self.bytes(8)?);
        r.name = self.str16()?;
        r.face = self.u8()?;
        r.race = self.u8()?;
        r.turn = self.u32()?;
        r.rank = self.u8()?;
        r.pirate_rank = self.u8()?;
        for k in &mut r.kills {
            *k = self.u32()?;
        }
        r.rewards = self.u32()?;
        let n = self.u32()? as usize;
        r.reward_ids = self.bytes(n)?.to_vec();
        r.exp = self.u32()?;
        r.skills.copy_from_slice(self.bytes(6)?);
        r.disq = self.u8()? != 0;
        let m = self.u32()? as usize;
        r.marks = self.bytes(m)?.to_vec();
        r.galaxy_seed = self.u32()?;
        let k = self.u16()? as usize;
        for _ in 0..k {
            let q = self.bytes(3)?;
            r.quests.push([q[0], q[1], q[2]]);
        }
        r.battles = self.u32()?;
        r.ends.copy_from_slice(self.bytes(4)?);
        let h = self.u16()? as usize;
        for _ in 0..h {
            let mut e = [0u8; 34];
            e.copy_from_slice(self.bytes(34)?);
            r.history.push(e);
        }
        Some(r)
    }
}

/// Прочитать `score.dat`: версия 2, шифр и сумма как у достижений, 11 записей с меткой 205. Иначе — `None`.
pub fn decode(d: &[u8]) -> Option<Vec<Record>> {
    if d.len() < 12 || u32::from_le_bytes([d[0], d[1], d[2], d[3]]) != VERSION {
        return None;
    }
    let mut b = d.to_vec();
    super::achievements::crypt(&mut b);
    if u32::from_le_bytes([b[8], b[9], b[10], b[11]]) != super::achievements::checksum(&b) {
        return None;
    }
    let mut rd = Rd { b: &b, o: 12 };
    (0..ROWS).map(|_| rd.record()).collect()
}

/// Записать таблицу: та же обёртка, новое зерно `seed`.
pub fn encode(recs: &[Record], seed: u32) -> Vec<u8> {
    let mut b = VERSION.to_le_bytes().to_vec();
    b.extend(seed.to_le_bytes());
    b.extend([0; 4]);
    for r in recs {
        b.extend(MARK.to_le_bytes());
        b.push(u8::from(r.win));
        b.extend(r.levels);
        for u in r.name.encode_utf16() {
            b.extend(u.to_le_bytes());
        }
        b.extend([0, 0]);
        b.extend([r.face, r.race]);
        b.extend(r.turn.to_le_bytes());
        b.extend([r.rank, r.pirate_rank]);
        for k in r.kills {
            b.extend(k.to_le_bytes());
        }
        b.extend(r.rewards.to_le_bytes());
        b.extend((r.reward_ids.len() as u32).to_le_bytes());
        b.extend(&r.reward_ids);
        b.extend(r.exp.to_le_bytes());
        b.extend(r.skills);
        b.push(u8::from(r.disq));
        b.extend((r.marks.len() as u32).to_le_bytes());
        b.extend(&r.marks);
        b.extend(r.galaxy_seed.to_le_bytes());
        b.extend((r.quests.len() as u16).to_le_bytes());
        for q in &r.quests {
            b.extend(q);
        }
        b.extend(r.battles.to_le_bytes());
        b.extend(r.ends);
        b.extend((r.history.len() as u16).to_le_bytes());
        for h in &r.history {
            b.extend(h);
        }
    }
    let sum = super::achievements::checksum(&b);
    b[8..12].copy_from_slice(&sum.to_le_bytes());
    super::achievements::crypt(&mut b);
    b
}

/// Запись «Рекордов» из сведений сервера (`GameEndInfo.score`, протокол 79): поля — в порядке файла,
/// «дисквалифицирован» — от сервера (протокол 80), «метки» пустые; история планетарного боя — 34 байта: карта,
/// 6 чисел, итог, режим, ход.
pub fn record_of(s: &mv_proto::ScoreRecord) -> Record {
    let u = |v: i32| u32::try_from(v).unwrap_or(0);
    Record {
        win: s.win,
        levels: s.difficulty,
        name: s.name.clone(),
        face: s.face.clamp(0, 255) as u8,
        race: s.race.clamp(0, 4) as u8,
        turn: u(s.day),
        rank: s.rank,
        pirate_rank: s.pirate_rank,
        kills: [
            u(s.killed_other),
            u(s.killed_pirates),
            u(s.killed_dominators),
            u(s.systems_freed),
            u(s.killed_arcade),
        ],
        rewards: u(s.rewards_count),
        reward_ids: s.rewards.clone(),
        exp: u32::try_from(s.exp.max(0)).unwrap_or(u32::MAX),
        skills: s.skills,
        disq: s.disqualified,
        marks: Vec::new(),
        galaxy_seed: s.galaxy_seed,
        quests: s
            .quests
            .iter()
            .map(|q| [u8::from(q.success), q.kind, (q.number & 0xFF) as u8])
            .collect(),
        battles: u(s.robot_battles),
        ends: s.outcomes.map(|o| o.clamp(0, 255) as u8),
        history: s
            .robot_history
            .iter()
            .map(|h| {
                let mut e = [0u8; 34];
                e[0..4].copy_from_slice(&h.map.to_le_bytes());
                for (k, v) in h.stats.iter().enumerate() {
                    e[4 + 4 * k..8 + 4 * k].copy_from_slice(&v.to_le_bytes());
                }
                e[28] = h.result.clamp(0, 255) as u8;
                e[29] = h.mode.clamp(0, 255) as u8;
                e[30..34].copy_from_slice(&h.day.to_le_bytes());
                e
            })
            .collect(),
    }
}

/// Записать результат в таблицу `recs`: запись с теми же очками и тем же зерном генерации — заменить, иначе
/// новый результат встаёт на место последней (11-й); затем порядок таблицы. Итог — место нового результата.
pub fn put_result(recs: &mut Vec<Record>, rec: Record) -> usize {
    let (score, seed) = (rec.score(), rec.galaxy_seed);
    if let Some(i) = recs
        .iter()
        .position(|r| r.score() == score && r.galaxy_seed == seed)
    {
        recs[i] = rec.clone();
    } else if let Some(last) = recs.last_mut() {
        *last = rec.clone();
    } else {
        recs.push(rec.clone());
    }
    sort(recs);
    recs.iter().position(|r| *r == rec).unwrap_or(0)
}

/// Запись результата в конце партии: перечитать `score.dat` (нет или испорчен — таблица по умолчанию), записать
/// результат ([`put_result`]), сохранить. Итог — место нового результата.
pub fn add_result(rec: Record, lang: &dyn Fn(&str) -> String) -> usize {
    let (recs, readable) = load_recs();
    let mut recs = recs.unwrap_or_else(|| defaults(lang));
    sort(&mut recs);
    let at = put_result(&mut recs, rec);
    if readable {
        save_recs(&recs);
    }
    SELECTED_ROW.set(at);
    at
}

thread_local! {
    static SELECTED_ROW: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Таблица из `score.dat`; `None` — файла нет или он испорчен. Второе —
/// можно ли писать: файл, который не прочитался, остаётся как есть.
fn load_recs() -> (Option<Vec<Record>>, bool) {
    let Some(p) = path() else {
        return (None, true);
    };
    let read = crate::safe_file::read(&p).and_then(|d| match d {
        None => Ok(None),
        Some(d) => match decode(&d) {
            None => crate::safe_file::keep_bad(&p).map(|()| None),
            r => Ok(r),
        },
    });
    read.map_or_else(
        |e| {
            eprintln!("score.dat: {e}");
            (None, false)
        },
        |r| (r, true),
    )
}

/// Сохранить таблицу в `score.dat` папки пользователя: та же обёртка с новым случайным зерном.
fn save_recs(recs: &[Record]) {
    let Some(p) = path() else { return };
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.subsec_nanos() | 1);
    if let Err(e) = crate::safe_file::write(&p, &encode(recs, seed)) {
        eprintln!("score.dat: {e}");
    }
}

/// Порядок таблицы: по убыванию очков, при равных — сложность не меньше, затем меньший ход.
pub fn sort(recs: &mut [Record]) {
    recs.sort_by(|a, b| {
        b.score()
            .cmp(&a.score())
            .then(b.percent().cmp(&a.percent()))
            .then(a.turn.cmp(&b.turn))
    });
}

/// Таблица по умолчанию: имена и расы — `FormScore.Winners.<i>`.
pub fn defaults(lang: &dyn Fn(&str) -> String) -> Vec<Record> {
    #[allow(clippy::type_complexity)]
    const T: [(
        u8,
        [u8; 8],
        u32,
        [u32; 4],
        u32,
        u32,
        u32,
        [u8; 6],
        [u32; 5],
        u32,
        bool,
        [u8; 3],
    ); ROWS] = [
        (
            0,
            [3; 8],
            5600,
            [34, 50, 170, 27],
            15,
            14,
            100_000,
            [4, 5, 4, 5, 5, 5],
            [20, 5, 30, 8, 12],
            7,
            true,
            [3, 2, 2],
        ),
        (
            9,
            [3, 3, 2, 2, 2, 2, 2, 2],
            6000,
            [12, 95, 280, 22],
            13,
            11,
            90_000,
            [5, 5, 4, 5, 3, 4],
            [18, 2, 28, 8, 2],
            6,
            true,
            [2, 2, 2],
        ),
        (
            11,
            [2; 8],
            6500,
            [50, 46, 308, 66],
            8,
            7,
            85_000,
            [5, 5, 4, 3, 3, 5],
            [14, 18, 26, 11, 14],
            11,
            true,
            [1, 1, 1],
        ),
        (
            13,
            [2, 2, 2, 2, 2, 2, 1, 1],
            7000,
            [102, 2, 135, 16],
            6,
            12,
            80_000,
            [3, 5, 4, 5, 5, 2],
            [8, 19, 5, 1, 0],
            9,
            true,
            [2, 1, 3],
        ),
        (
            3,
            [2, 2, 2, 2, 1, 1, 1, 1],
            7500,
            [28, 110, 282, 44],
            7,
            11,
            76_000,
            [5, 4, 3, 1, 2, 5],
            [7, 13, 10, 15, 4],
            3,
            true,
            [1, 1, 1],
        ),
        (
            10,
            [2, 2, 1, 1, 1, 1, 1, 1],
            8000,
            [34, 50, 148, 30],
            11,
            10,
            63_000,
            [3, 4, 4, 2, 5, 1],
            [17, 10, 3, 9, 18],
            5,
            true,
            [3, 2, 1],
        ),
        (
            10,
            [1; 8],
            8500,
            [40, 30, 180, 52],
            8,
            7,
            52_000,
            [2, 5, 2, 4, 2, 3],
            [5, 20, 6, 18, 4],
            2,
            true,
            [2, 1, 2],
        ),
        (
            11,
            [1, 1, 1, 1, 1, 1, 0, 0],
            9000,
            [12, 25, 92, 1],
            6,
            9,
            45_000,
            [4, 2, 5, 1, 1, 0],
            [10, 18, 15, 10, 0],
            1,
            true,
            [2, 1, 1],
        ),
        (
            7,
            [1, 1, 1, 1, 0, 0, 0, 0],
            9300,
            [40, 2, 74, 10],
            5,
            7,
            38_500,
            [2, 3, 4, 4, 0, 2],
            [16, 3, 6, 5, 8],
            2,
            true,
            [2, 2, 2],
        ),
        (
            28,
            [1, 1, 0, 0, 0, 0, 0, 0],
            9500,
            [8, 9, 45, 2],
            3,
            5,
            33_000,
            [0, 3, 0, 3, 5, 3],
            [5, 13, 8, 0, 0],
            3,
            true,
            [1, 1, 3],
        ),
        (
            12,
            [0; 8],
            3000,
            [63, 7, 40, 28],
            1,
            1,
            12_000,
            [2, 3, 1, 1, 2, 1],
            [10, 0, 6, 0, 4],
            0,
            false,
            [1, 0, 0],
        ),
    ];
    T.iter()
        .enumerate()
        .map(
            |(
                i,
                &(face, levels, turn, k, systems, rewards, exp, skills, q, battles, win, ends),
            )| {
                let race = lang(&format!("FormScore.Winners.{i}.Race"));
                let mut quests = Vec::new();
                for (kind, &n) in q.iter().enumerate() {
                    quests.extend((0..n).map(|_| [1, kind as u8, 0]));
                }
                Record {
                    win,
                    levels,
                    name: lang(&format!("FormScore.Winners.{i}.Name")),
                    face,
                    race: RACES.iter().position(|r| *r == race.trim()).unwrap_or(2) as u8,
                    turn,
                    // Половина — к чётному: у записи 5 ровно 4,5 → 4.
                    rank: (6.0 - 3.0 * i as f64 / 10.0).round_ties_even() as u8,
                    kills: [k[0], k[1], k[2], systems, k[3]],
                    rewards,
                    exp,
                    skills,
                    quests,
                    battles,
                    ends: [ends[0], ends[1], ends[2], 0],
                    ..Record::default()
                }
            },
        )
        .collect()
}

fn path() -> Option<std::path::PathBuf> {
    super::main_menu::profile_dir().map(|p| p.join("score.dat"))
}

/// Что сделать владельцу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Close,
    /// Вопрос «удалить запись» (`FormScore.QueryDelete`).
    AskDelete,
    /// Вопрос «удалить свои рекорды» (`FormScore.QueryClear`).
    AskClear,
}

/// Экран рекордов поверх формы `ML.Score`.
pub struct Score {
    pub recs: Vec<Record>,
    /// `score.dat` прочитан или его нет: показанную вместо него таблицу по умолчанию поверх файла не пишем.
    readable: bool,
    pub sel: usize,
    hover: Option<usize>,
    rows: Vec<(NodeId, NodeId, Vec<NodeId>)>,
    /// Подсказки кнопок (имя узла, текст) и чисел разбивки заданий (x от начала надписи разбивки: с, по, текст).
    btn_hints: Vec<(&'static str, String)>,
    quest_hints: Vec<(i32, i32, String)>,
    /// Текущая строка подсказки.
    help: String,
}

impl Score {
    pub fn open(form: &mut Form, res: &mut Res) -> Self {
        let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
        let (recs, readable) = load_recs();
        let mut recs = recs.unwrap_or_else(|| defaults(&lang));
        sort(&mut recs);
        let btn_hints = [
            ("ButClear", "FormScore.HelpClear"),
            ("ButExit", "FormScore.HelpExit"),
        ]
        .map(|(n, k)| (n, lang(k).replace("<br>", "\n")))
        .to_vec();
        let sel = SELECTED_ROW.get();
        let sel = if sel < recs.len().min(ROWS) { sel } else { 0 };
        let mut s = Self {
            recs,
            readable,
            sel,
            hover: None,
            rows: vec![],
            btn_hints,
            quest_hints: vec![],
            help: String::new(),
        };
        if let Some(id) = form.find("PanelToServer") {
            form.nodes[id].active = false;
        }
        for (name, key) in [("INote", "FormScore.Note"), ("LabelHelp", "")] {
            let t = if key.is_empty() {
                String::new()
            } else {
                lang(key).replace("<br>", "\n")
            };
            form.set_text(name, &t);
        }
        form.set_active("LabelHelp", false);
        s.build(form);
        s.fill(form, res);
        s
    }

    fn build(&mut self, form: &mut Form) {
        form.clear_added("PanelSlot");
        self.rows.clear();
        let Some(slot) = form.find("PanelSlot") else {
            return;
        };
        for i in 0..ROWS {
            let row = form.add_child(
                slot,
                Kind::Panel,
                Rect::new(0, ROW_H * i as i32, 577, ROW_H),
                1.0,
            );
            let bg = form.add_child(row, Kind::Image, Rect::new(0, 0, 577, ROW_H), 10.0);
            let mut labels = vec![];
            for (x, w, font) in [
                (5, 59, "Font.2Normal"),
                (148, 221, "Font.2NormalBold"),
                (371, 99, "Font.2Normal"),
                (471, 101, "Font.2NormalBold"),
            ] {
                let l = form.add_child(row, Kind::Label, Rect::new(x, 4, w, 43), 1.0);
                for (k, v) in [
                    ("Font", font),
                    ("AlignX", "Center"),
                    ("AlignY", "CenterEx"),
                    ("WordWrap", "False"),
                ] {
                    form.nodes[l].p.insert(k.into(), v.into());
                }
                labels.push(l);
            }
            self.rows.push((row, bg, labels));
        }
        form.relayout();
    }

    /// Строки и подробности выбранной записи.
    pub fn fill(&mut self, form: &mut Form, res: &mut Res) {
        self.fill_rows(form);
        self.fill_details(form, res);
        let off = !self.recs.get(self.sel).is_some_and(Record::is_result);
        form.set_disabled("ButClear", off);
    }

    /// Строки: фон по состоянию, место, имя, сложность, очки; цвет выбранной — жёлтый.
    fn fill_rows(&self, form: &mut Form) {
        SELECTED_ROW.set(self.sel);
        for (i, (_, bg, labels)) in self.rows.iter().enumerate() {
            let Some(r) = self.recs.get(i) else { continue };
            let state = if i == self.sel {
                "D"
            } else if self.hover == Some(i) {
                "A"
            } else {
                "N"
            };
            let race = RACES.get(usize::from(r.race)).copied().unwrap_or("People");
            form.nodes[*bg]
                .p
                .insert("Image".into(), format!("GI,Bm.FormScore2.2{race}{state}"));
            let color = if i == self.sel { SELECTED } else { "0,0,0" };
            let texts = [
                (i + 1).to_string(),
                r.name.clone(),
                format!("{}%", r.percent()),
                r.score().to_string(),
            ];
            for (l, t) in labels.iter().zip(texts) {
                form.nodes[*l].text = vec![t];
                form.nodes[*l].p.insert("TextColor".into(), color.into());
            }
        }
        form.relayout();
    }

    /// Подробности выбранной записи.
    fn fill_details(&mut self, form: &mut Form, res: &mut Res) {
        let Some(r) = self.recs.get(self.sel).cloned() else {
            return;
        };
        let normal = res.font("Font.2Normal");
        let small = res.font("Font.2Small");
        let lang = |k: &str| {
            build::lang(&res.cfg, k)
                .unwrap_or_default()
                .replace("<br>", "\n")
        };
        let race = RACES.get(usize::from(r.race)).copied().unwrap_or("People");
        let face = format!("Bm.Captain.2{race}{}i", r.face);
        form.set_image("CaptainI", &face);
        super::pilot::captain_anim(form, "CaptainA", &face);
        let date = super::space_hud::date(res, r.turn);
        // Подставленные значения — двумя жёлтыми.
        let hl = |v: &str| tint(SELECTED, v);
        let pale = |v: &str| tint(PALE, v);
        form.set_text(
            "IDate",
            &lang("FormScore.DateWin").replace("<Date>", &hl(&date)),
        );
        form.set_text(
            "ITurn",
            &lang("FormScore.TurnWin")
                .replace("<Date>", &hl(&r.turn.saturating_sub(300).to_string())),
        );
        let rank = RANKS.get(usize::from(r.rank)).copied().unwrap_or("Rookie");
        form.set_text(
            "IRank",
            &lang("FormScore.Rank").replace("<Rank>", &pale(&lang(&format!("Rank.{rank}.Name")))),
        );
        form.set_image("IRankImage", &format!("Bm.FormShip.2Rank{}", r.rank.min(7)));
        for (name, v) in [
            ("IKillDominator", r.kills[2]),
            ("IKillPirate", r.kills[1]),
            ("IKillNormal", r.kills[0]),
            ("IKillHyper", r.kills[4]),
        ] {
            form.set_text(name, &v.to_string());
        }
        form.set_text(
            "ILiberationSystem",
            &lang("FormScore.LiberationSystem")
                .replace("<LiberationSystem>", &hl(&r.kills[3].to_string())),
        );
        for (i, &lvl) in r.skills.iter().enumerate() {
            let name = format!("Skill{i}");
            if let Some(id) = form.find(&name) {
                form.nodes[id].active = lvl > 0;
            }
            if lvl > 0 {
                form.set_image(&name, &format!("Bm.FormScore2.2Skill{}", lvl - 1));
            }
        }
        form.set_text(
            "IRewards",
            &lang("FormScore.Rewards").replace("<Rewards>", &pale(&r.rewards.to_string())),
        );
        let q = r.quest_counts();
        let total: u32 = q.iter().sum();
        let split = q.iter().map(u32::to_string).collect::<Vec<_>>().join("+");
        let quests = lang("FormScore.Quests").replace("<Quests>", &pale(&total.to_string()));
        form.set_text("IQuests", &quests);
        // Подсказки чисел разбивки: места чисел в «(a+b+c+d+e)» по шрифту разбивки.
        let pen = |t: &str| {
            small.as_ref().map_or(6 * t.chars().count() as i32, |f| {
                mv_media::aft::layout(f, t).pen
            })
        };
        let mut x = pen("(");
        self.quest_hints.clear();
        for (k, n) in q.iter().enumerate() {
            let t = n.to_string();
            let w = pen(&t);
            let hint = lang(&format!("FormScore.Quests{}", k + 1)).replace("<N>", &pale(&t));
            self.quest_hints.push((x, x + w, hint));
            x += w + pen("+");
        }
        // Разбивка — мелким шрифтом сразу правее текста `IQuests`.
        let w = normal
            .as_ref()
            .map_or(200, |f| mv_media::aft::layout(f, &quests).pen);
        if let Some(q) = form.find("IQuests") {
            let id = match form.find("MvQuestSplit") {
                Some(id) => id,
                None => {
                    let pa = form.nodes[q].parent.unwrap_or(0);
                    let id = form.add_child(pa, Kind::Label, Rect::new(0, 0, 120, 20), 1.0);
                    let n = &mut form.nodes[id];
                    n.name = "MvQuestSplit".into();
                    for (k, v) in [
                        ("Font", "Font.2Small"),
                        ("TextColor", "199,135,0"),
                        ("AlignX", "Left"),
                        ("AlignY", "CenterEx"),
                        ("WordWrap", "False"),
                    ] {
                        n.p.insert(k.into(), v.into());
                    }
                    id
                }
            };
            let (qx, qy) = form.nodes[q].pos;
            let qh = form.nodes[q].size.1;
            let n = &mut form.nodes[id];
            n.pos = (qx + w + 6, qy);
            n.size = (120, qh);
            n.text = vec![format!("({split})")];
        }
        form.set_text(
            "IPlanetBattles",
            &lang("FormScore.PlanetBattles")
                .replace("<PlanetBattles>", &pale(&r.battles.to_string())),
        );
        form.set_text(
            "IExp",
            &lang("FormScore.Exp").replace("<Exp>", &hl(&r.exp.to_string())),
        );
        let boss = |b: &str| lang(&format!("ShipType.Dominator.{b}.0"));
        let ends = [
            (
                "IBlazer",
                "<Blazer>",
                boss("Blazer"),
                r.ends[0],
                [
                    "BlazerLeave",
                    "BlazerDead",
                    "BlazerSuicide",
                    if r.ends[3] == 5 {
                        "BlazerChangeSideAlt"
                    } else {
                        "BlazerChangeSide"
                    },
                ],
            ),
            (
                "IKeller",
                "<Keller>",
                boss("Keller"),
                r.ends[1],
                [
                    "KellerLeave",
                    "KellerDead",
                    "KellerFly",
                    "KellerNewResearch",
                ],
            ),
            (
                "ITerron",
                "<Terron>",
                boss("Terron"),
                r.ends[2],
                ["TerronLeave", "TerronDead", "TerronStar", "TerronBattle"],
            ),
        ];
        for (name, tag, who, e, keys) in ends {
            let k = keys[usize::from(e.min(3))];
            form.set_text(name, &lang(&format!("FormScore.{k}")).replace(tag, &who));
            form.set_text_color(
                name,
                if e == 0 {
                    [30, 252, 30]
                } else {
                    [255, 100, 50]
                },
            );
        }
        form.set_text(
            "IPirate",
            &lang(&format!("FormScore.PirateWin{}", r.ends[3])),
        );
        form.set_text_color(
            "IPirate",
            if r.ends[3] == 0 {
                [30, 252, 30]
            } else {
                [255, 100, 50]
            },
        );
        let total = if r.win {
            lang("FormScore.TotalWin").replace("<Total>", &hl(&r.score().to_string()))
        } else {
            lang("FormScore.TotalLoss")
        };
        form.set_text("ITotal", &total);
        form.relayout();
    }

    fn row_at(&self, form: &Form, x: i32, y: i32) -> Option<usize> {
        let slot = &form.nodes[form.find("PanelSlot")?];
        if !slot.clip.has(x, y) {
            return None;
        }
        let i = ((y - slot.rect.y) / ROW_H) as usize;
        (i < ROWS.min(self.recs.len())).then_some(i)
    }

    /// Строка подсказки под мышью: кнопка (доступная) или число разбивки заданий; пустая — скрыта.
    fn hint(&mut self, form: &mut Form, x: i32, y: i32) {
        let btn = form.hover.and_then(|h| {
            let n = &form.nodes[h];
            (!n.btn.disable)
                .then(|| self.btn_hints.iter().find(|(name, _)| n.name == *name))
                .flatten()
                .map(|(_, t)| t.clone())
        });
        let quest = || {
            let r = form.nodes[form.find("MvQuestSplit")?].rect;
            (y >= r.y && y < r.y + r.h)
                .then(|| {
                    self.quest_hints
                        .iter()
                        .find(|(a, b, _)| x >= r.x + a && x < r.x + b)
                        .map(|(_, _, t)| t.clone())
                })
                .flatten()
        };
        let help = btn.or_else(quest).unwrap_or_default();
        if help != self.help {
            form.set_text("LabelHelp", &help);
            form.set_active("LabelHelp", !help.is_empty());
            form.relayout();
            self.help = help;
        }
    }

    /// Наведение: фон `A` у невыбранной строки, звуки входа и ухода (у выбранной — без звука); подсказка.
    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        self.hint(form, x, y);
        let h = self.row_at(form, x, y);
        if h != self.hover {
            if self.hover.is_some_and(|o| o != self.sel) {
                form.events.push(Event::Sound("Sound.ButtonLeave".into()));
            }
            if h.is_some_and(|n| n != self.sel) {
                form.events.push(Event::Sound("Sound.ButtonEnter".into()));
            }
            self.hover = h;
            self.fill_rows(form);
        }
    }

    /// Нажатие по строке: звук `Sound.ButtonClick` и выбор — сразу.
    pub fn row_down(&mut self, form: &mut Form, res: &mut Res) {
        let (x, y) = form.mouse;
        if let Some(i) = self.row_at(form, x, y) {
            form.events.push(Event::Sound("Sound.ButtonClick".into()));
            self.sel = i;
            self.fill(form, res);
        }
    }

    /// Кнопки окна: крестик, «Удалить» (строки выбираются при нажатии — [`Score::row_down`]).
    pub fn click(&mut self, _form: &mut Form, _res: &mut Res, clicks: &[String]) -> Option<Out> {
        for c in clicks {
            match c.as_str() {
                "ButExit" => return Some(Out::Close),
                "ButClear" => return Some(Out::AskDelete),
                _ => {}
            }
        }
        None
    }

    /// Клавиши.
    pub fn key(&mut self, form: &mut Form, res: &mut Res, code: &str) -> Option<Out> {
        let last = ROWS.min(self.recs.len()).saturating_sub(1);
        self.sel = match code {
            "Escape" | "Enter" | "NumpadEnter" => return Some(Out::Close),
            "KeyC" => return Some(Out::AskClear),
            "Home" | "PageUp" => 0,
            "End" | "PageDown" => last,
            "ArrowUp" | "ArrowLeft" => self.sel.saturating_sub(1),
            "ArrowDown" | "ArrowRight" => (self.sel + 1).min(last),
            _ => return None,
        };
        self.fill(form, res);
        None
    }

    /// Текст вопроса «удалить запись».
    pub fn ask_delete(&self, res: &Res) -> String {
        let r = &self.recs[self.sel.min(self.recs.len() - 1)];
        build::lang(&res.cfg, "FormScore.QueryDelete")
            .unwrap_or_default()
            .replace("<Name>", &tint(PALE, &r.name))
            .replace("<Score>", &tint(PALE, &r.score().to_string()))
    }

    /// «Удалить» → «да»: убрать выбранную и все записи таблицы по умолчанию, добавить таблицу по умолчанию, отсортировать,
    /// оставить 11, сохранить.
    pub fn delete(&mut self, form: &mut Form, res: &mut Res) {
        let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
        let sel = self.sel;
        let mut keep: Vec<Record> = self
            .recs
            .iter()
            .enumerate()
            .filter(|(i, r)| *i != sel && r.is_result())
            .map(|(_, r)| r.clone())
            .collect();
        keep.extend(defaults(&lang));
        sort(&mut keep);
        keep.truncate(ROWS);
        self.recs = keep;
        self.sel = 0;
        self.save();
        self.fill(form, res);
    }

    /// `C` → «да»: таблица по умолчанию, сохранить.
    pub fn clear(&mut self, form: &mut Form, res: &mut Res) {
        let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
        let mut d = defaults(&lang);
        sort(&mut d);
        self.recs = d;
        self.sel = 0;
        self.save();
        self.fill(form, res);
    }

    fn save(&self) {
        if self.readable {
            save_recs(&self.recs);
        }
    }
}
