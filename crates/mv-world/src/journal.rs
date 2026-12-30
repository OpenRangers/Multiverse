use crate::ai::view::OWNER_PIRATES;
use crate::model::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OwnNews {
    pub id: u32,
    pub day: u32,
    #[serde(default)]
    pub kind: u8,
    pub text: String,
}

const OWN_NEWS_MAX: usize = 100;
/// Наибольшая длина записи журнала — поле ввода.
const RECORD_MAX: usize = 500;
const SCRIPT_RECORD_MAX: usize = 4000;
/// Записей в журнале, не больше: при открытии он уходит игроку целиком.
const RECORDS: usize = 2000;

impl crate::aidata::AiShip {
    pub fn visible_news(&self) -> &[OwnNews] {
        let skip = self
            .own_news
            .len()
            .saturating_sub(usize::from(self.pilot_settings.max_news));
        &self.own_news[skip..]
    }
}

/// Журнал в пределах: лишние — самые старые записи — уходят.
pub(crate) fn trim_records(journal: &mut Vec<(i32, String)>) {
    if journal.len() > RECORDS {
        journal.drain(..journal.len() - RECORDS);
    }
    for (_, text) in journal {
        if let Some((end, _)) = text.char_indices().nth(SCRIPT_RECORD_MAX) {
            text.truncate(end);
        }
    }
}

impl World {
    pub(crate) fn own_news_update(&mut self, sid: ShipId) {
        if self.day <= 300 {
            return;
        }
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        let here = if s.docked.is_some() {
            true
        } else if let Some(p) = s.planet.and_then(|p| self.planets.get(&p)) {
            (p.owner <= 4 || p.owner == OWNER_PIRATES)
                && self.planet_relation_to(p.id, sid).is_some_and(|r| r >= 30)
        } else {
            false
        };
        if !here {
            return;
        }
        let g = &self.ai;
        let have: std::collections::BTreeSet<u32> = s.ai.own_news.iter().map(|n| n.id).collect();
        let add: Vec<OwnNews> = (0..g.news.len())
            .filter_map(|i| {
                let id = *g.news_ids.get(i)?;
                (!have.contains(&id)).then(|| OwnNews {
                    id,
                    day: g.news_days.get(i).copied().unwrap_or(0),
                    kind: g.news[i],
                    text: g.news_texts.get(i).cloned().unwrap_or_default(),
                })
            })
            .collect();
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        s.ai.own_news.extend(add);
        s.ai.own_news.sort_by_key(|n| n.id);
        let n = s.ai.own_news.len();
        if n > OWN_NEWS_MAX {
            s.ai.own_news.drain(..n - OWN_NEWS_MAX);
        }
    }

    /// Новости по месту всем игрокам — в сутках.
    pub(crate) fn own_news_day(&mut self) {
        let ships: Vec<ShipId> = self
            .ships
            .values()
            .filter(|s| s.human || s.player.is_some())
            .map(|s| s.id)
            .collect();
        for sid in ships {
            self.own_news_update(sid);
        }
    }

    pub(crate) fn journal_command(
        &mut self,
        sid: ShipId,
        cmd: &crate::Command,
    ) -> Option<Result<(), crate::Reject>> {
        use crate::{Command, Reject};
        if matches!(cmd, Command::JournalOpen) {
            self.own_news_update(sid);
            return Some(Ok(()));
        }
        let day = self.day as i32;
        let s = match self.ships.get_mut(&sid) {
            Some(s) => s,
            None => return Some(Err(Reject::NoPlayer)),
        };
        Some(match cmd {
            Command::JournalAdd { text } => {
                if text.trim().is_empty() {
                    Err(Reject::EmptyRecord)
                } else if s.ai.journal.len() >= RECORDS {
                    Err(Reject::NotNeeded)
                } else {
                    s.ai.journal
                        .push((day, text.chars().take(RECORD_MAX).collect()));
                    Ok(())
                }
            }
            Command::JournalDelete { index } if *index < s.ai.journal.len() => {
                s.ai.journal.remove(*index);
                Ok(())
            }
            Command::JournalDelete { .. } => Err(Reject::NoItem),
            Command::JournalClear => {
                s.ai.journal.clear();
                Ok(())
            }
            Command::JournalNewsClear => {
                s.ai.own_news.clear();
                Ok(())
            }
            _ => return None,
        })
    }
}
