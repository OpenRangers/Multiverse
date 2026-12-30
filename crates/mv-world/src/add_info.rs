//! Панель доп. сведений `PanelAddInfo` экрана корабля: строки со значком, названием
//! и текстом карточки; подстановки чисел и дат — цветом 255, 240, 100.
//!
//! Строки по порядку: эффекты здоровья 1…24, облучение, медполис, кредит, вклад, пиратская лицензия, хамелеон,
//! программы, особые сведения скриптов. Строки 3–8 —
//! только у корабля игрока. У хамелеона `<Count>` включённой маскировки — 0.

use crate::aidata::{LICENSE_TICKS, POLICY_MED};
use crate::talk::yellow;
use crate::{ShipId, World};

/// Значки `Bm.FormShip2.<2>AI_<n>`.
pub const ICON_INFO: u8 = 0;
pub const ICON_ILL: u8 = 1;
pub const ICON_STIM: u8 = 2;
pub const ICON_PROGRAM: u8 = 3;

/// Имена программ 0…11 (`Programms.<имя>`).
pub const PROGRAMS: [&str; 12] = [
    "KellerCall",
    "LogicalNegation",
    "Dematerial",
    "Energotron",
    "SabCrack",
    "Intercom",
    "Shipwreck",
    "WeaponBlocking",
    "Insanity",
    "Shock",
    "SelfDestruction",
    "Disconnection",
];

/// Строка панели: значок, название, текст карточки (`<br>` — перевод строки); `info` — ссылка особых сведений скриптов, у прочих строк 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddInfo {
    pub icon: u8,
    pub name: String,
    pub text: String,
    pub info: u32,
}

/// Ставка вклада в сведениях: один знак после точки, без другого огрубления; точка — на любой системе.
pub fn percent_text(r: f32) -> String {
    format!("{r:.1}")
}

fn row(icon: u8, name: String, text: String) -> AddInfo {
    AddInfo {
        icon,
        name,
        text,
        info: 0,
    }
}

impl World {
    /// Строки `PanelAddInfo` экрана сканера цели `sid`: эффекты здоровья 1…24 (значок 1 до 12-го,
    /// иначе 2) и особые сведения скриптов. Текст карточки — как на своём экране, но без даты конца.
    pub fn scan_add_info(&self, sid: ShipId) -> Vec<AddInfo> {
        let Some(s) = self.ships.get(&sid) else {
            return Vec::new();
        };
        // Без даты конца и облучения, без строк «только у себя».
        let mut out = self.health_rows(s, false);
        out.extend(self.custom_rows(sid));
        out
    }

    /// Строка 1: действующие эффекты здоровья по возрастанию; с био-артефактом — дата конца.
    fn health_rows(&self, s: &crate::model::Ship, bio: bool) -> Vec<AddInfo> {
        let date = |d: i64| yellow(&self.date_text(d));
        let mut out = Vec::new();
        for i in 1..=24usize {
            if !s.gear.health.get(i - 1).is_some_and(|p| *p >= 100.0) {
                continue;
            }
            let (block, icon, end) = if i <= 12 {
                (
                    format!("Illness.Illness.{}", i - 1),
                    ICON_ILL,
                    "Illness.Illness.EndDate",
                )
            } else {
                (
                    format!("Illness.Stimulant.{}", i - 13),
                    ICON_STIM,
                    "Illness.Stimulant.EndDate",
                )
            };
            let mut text = self.lines(&format!("{block}.Text"));
            if bio {
                let day = i64::from(s.ai.health.day(i)[1]);
                text.push_str("<br>");
                text.push_str(&self.lines(end).replace("<Date>", &date(day)));
            }
            out.push(row(icon, self.lines(&format!("{block}.Name")), text));
        }
        out
    }

    /// Строки `PanelAddInfo` корабля `sid`.
    pub fn add_info(&self, sid: ShipId) -> Vec<AddInfo> {
        let Some(s) = self.ships.get(&sid) else {
            return Vec::new();
        };
        let date = |d: i64| yellow(&self.date_text(d));
        let bio = crate::health::bio_artifacts(self, s) > 0;
        let mut out = self.health_rows(s, bio);
        // 2. Облучение; с био-артефактом — остаток `Round(100 − 100 · прогресс)` %.
        let rad = s.ai.health.radiation.0;
        if rad > 0.0 {
            let mut text = self.lines("Illness.ExtraIllness.1.Text");
            if bio {
                let pc = format!("{}%", (100.0 - 100.0 * rad).round_ties_even() as i64);
                text.push_str("<br>");
                text.push_str(
                    &self
                        .lines("Illness.ExtraIllness.1.TextEx")
                        .replace("<Percent>", &yellow(&pc)),
                );
            }
            out.push(row(
                ICON_ILL,
                self.lines("Illness.ExtraIllness.1.Name"),
                text,
            ));
        }
        if s.player.is_none() {
            out.extend(self.custom_rows(sid));
            return out;
        }
        let n = i64::from(self.day);
        let info = |k: &str| {
            (
                self.lines(&format!("ShipInfo.AddInfo.{k}.Name")),
                self.lines(&format!("ShipInfo.AddInfo.{k}.Text")),
            )
        };
        // 3. Медполис: `<Date>` — `N + тики`.
        let med = s.ai.policies[POLICY_MED];
        if med > 0 {
            let (name, text) = info("MedPolicy");
            out.push(row(
                ICON_INFO,
                name,
                text.replace("<Date>", &date(n + i64::from(med))),
            ));
        }
        // 4. Кредит: долг и дата срока.
        let b = &s.ai.bank;
        if b.debt > 0 {
            let (name, text) = info("DebtInfo");
            let text = text
                .replace("<Money>", &yellow(&b.debt.to_string()))
                .replace("<Date>", &date(i64::from(b.debt_day)));
            out.push(row(ICON_INFO, name, text));
        }
        // 5. Вклад: дата начала, сумма, ставка, накопленное.
        if b.deposit > 0 {
            let (name, text) = info("DepositInfo");
            let text = text
                .replace("<Date>", &date(i64::from(b.deposit_day)))
                .replace("<Money>", &yellow(&b.deposit.to_string()))
                .replace("<Percent>", &yellow(&percent_text(b.rate)))
                .replace(
                    "<Sum>",
                    &yellow(&crate::talk::deposit_accrued(b).to_string()),
                );
            out.push(row(ICON_INFO, name, text));
        }
        // 6. Пиратская лицензия: `<Date>` — `N + тики`.
        let lic = s.ai.policies[LICENSE_TICKS];
        if lic > 0 {
            let (name, text) = info("PirateLicenseInfo");
            out.push(row(
                ICON_INFO,
                name,
                text.replace("<Date>", &date(n + i64::from(lic))),
            ));
        }
        // 7. Хамелеон: включён — серия, облик, число; есть заряды — с новой строки `Charge` и по строке на серию.
        let charges = s.ai.chameleon_charges;
        let any = charges.iter().any(|&c| c > 0);
        if s.look.chameleon || any {
            let key = "ShipInfo.AddInfo.Chameleon";
            let mut text = String::new();
            if s.look.chameleon {
                let ser = crate::talk::chameleon::SERIES
                    .get(usize::from(s.look.chameleon_series))
                    .copied()
                    .unwrap_or("Blazer");
                text = self
                    .lines(&format!("{key}.Text"))
                    .replace(
                        "<Series>",
                        &self.lines(&format!("ShipType.Dominator.{ser}.0")),
                    )
                    .replace(
                        "<Type>",
                        &self.lines(&format!(
                            "ShipType.Dominator.{ser}.{}",
                            s.look.chameleon_kind
                        )),
                    )
                    .replace("<Count>", &yellow("0"));
            }
            if any {
                if !text.is_empty() {
                    text.push_str("<br>");
                }
                text.push_str(&self.lines(&format!("{key}.Charge")));
                const COLORS: [&str; 3] = ["255,0,0", "0,128,255", "0,255,0"];
                for (i, &c) in charges.iter().enumerate().filter(|(_, c)| **c > 0) {
                    let name = self.lines(&format!(
                        "ShipType.Dominator.{}.0",
                        crate::talk::chameleon::SERIES[i]
                    ));
                    let count = self
                        .lines(&format!("{key}.Count"))
                        .replace("<Count>", &yellow(&c.to_string()));
                    text.push_str(&format!(
                        "<br><color={}>{name}</color> - {count}",
                        COLORS[i]
                    ));
                }
            }
            out.push(row(ICON_INFO, self.lines(&format!("{key}.Name")), text));
        }
        // 8. Программы по номеру.
        for (k, &c) in s.ai.programs.iter().enumerate() {
            if c > 0 {
                let key = format!("Programms.{}", PROGRAMS[k]);
                let text = self
                    .lines(&format!("{key}.Text"))
                    .replace("<Count>", &yellow(&c.to_string()));
                out.push(row(ICON_PROGRAM, self.lines(&format!("{key}.Name")), text));
            }
        }
        out.extend(self.custom_rows(sid));
        out
    }

    /// Строка 9: особые сведения скриптов корабля по порядку списка — значок `Icon`
    /// блока вида (0…3, нет — 0), название `Name`, текст карточки — описание; `NoShow` и помеченные к удалению — без
    /// строки ([`World::info_lines`]).
    fn custom_rows(&self, sid: ShipId) -> Vec<AddInfo> {
        self.info_lines(sid)
            .into_iter()
            .map(|(info, name, text, icon)| AddInfo {
                icon: icon
                    .trim()
                    .parse::<u8>()
                    .unwrap_or(ICON_INFO)
                    .min(ICON_PROGRAM),
                name,
                text,
                info,
            })
            .collect()
    }
}
