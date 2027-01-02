//! Признаки идущего исполнения скриптов: что мир должен знать, пока код идёт, и сразу после него. В слепок пишутся только
//! ждущие заявки «конец хода» ([`ScriptFlow::force_day`]).

use crate::model::*;
use crate::talk::third::Inject;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Код разговора, который сейчас идёт.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TalkCode {
    #[default]
    None,
    /// Реплика или ответ разговора в космосе.
    Space,
    /// Ответ, который после кода ставит свой экран (правительство, `takeoff~` станции).
    OwnScreen,
}

/// Признаки исполнения скриптов.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct ScriptFlow {
    /// Считаются сутки: `Dialog` требует корабль в звезде игрока.
    #[serde(skip)]
    pub in_day: bool,
    /// Идёт третий блок: строки `InjectAnswer`, поставленные сразу.
    #[serde(skip)]
    pub third_now: Option<Vec<Inject>>,
    /// Правила `AddDialogBlock` к строкам идущего ответа уже применены: их собрал третий блок или реплика скрипта, либо окно прежнее
    /// ([`World::section_ruled`]).
    #[serde(skip)]
    pub ruled: bool,
    /// Последний разговор — с планетой (`Dialog(n, планета)`): `TalkByAI()` = 1 до следующего разговора.
    #[serde(skip)]
    pub planet_talk: bool,
    /// Виды товаров, для которых скрипт уводил запас рынка ниже нуля.
    #[serde(skip)]
    pub oversold: u8,
    /// Разговор гостя: из скриптов — только моды ([`World::as_speaker`]).
    #[serde(skip)]
    pub mods_only: bool,
    /// Чей код разговора идёт.
    #[serde(skip)]
    pub talk_code: TalkCode,
    /// Код разговора в космосе попросил другой экран: окно закроется после него.
    #[serde(skip)]
    pub leave_talk: bool,
    /// Код ответа `exit~`, `takeoff~`, `exit_end~` в космосе: конец игры не наступает, последняя просьба — здесь: `Some(None)` — просьб не было, иначе причина (свой конец — −1).
    #[serde(skip)]
    pub no_end: Option<Option<i32>>,
    /// Игроки (корабли), чья заявка «конец хода» (`ForceNextDay`) ждёт открытия домашнего экрана.
    #[serde(default)]
    pub force_day: BTreeSet<ShipId>,
    /// Форма `ML`, чей код элемента идёт (`World::ui_code_cmd`).
    #[serde(skip)]
    pub ui_form: Option<String>,
    /// Прервать код молча: вызов хоста вернёт [`mv_script::STOP`].
    #[serde(skip)]
    pub stop: bool,
    /// Переменные идущих кодов, которые сейчас зовут мир, — стопкой: скрипт, ключ, таблица. Вложенный запуск того же кода
    /// берёт их отсюда и сюда возвращает.
    #[serde(skip)]
    pub live: Vec<(usize, usize, Vec<mv_script::Var>)>,
}

impl ScriptFlow {
    /// В слепок писать нечего.
    pub(crate) fn nothing_waits(&self) -> bool {
        self.force_day.is_empty()
    }
}
