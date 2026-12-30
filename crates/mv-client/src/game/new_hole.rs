//! Дыра, созданная между сутками в звезде игрока: скриптом,
//! субпорталом, с карты галактики. Её не показывают ни конец плёнки, ни возврат к приказам; при ближайшем открытии
//! экрана системы или после разговора на нём она появляется — открытие, затем круг. Помнится одна, последняя;
//! показывается так один раз, не подошла — забывается. Плёнка следующих суток ставит её по обычному правилу.

/// Как рисовать дыру вне плёнки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HoleShow {
    /// Стоит, по кругу.
    Usual,
    /// Ещё не появилась.
    Hidden,
    /// Появляется с этого времени, мс.
    Since(u64),
}

/// Сообщения одного ответа сервера приходят подряд, но могут попасть в разные кадры: разговор закрылся, дыра его ответа —
/// следом. Столько мс после открытия экрана новая дыра ещё к нему относится.
const SAME_REPLY_MS: u64 = 250;

#[derive(Clone, Debug, Default)]
pub(super) struct NewHole {
    /// Запомненная дыра: ждёт открытия экрана.
    wait: Option<u32>,
    /// На экране их ещё нет: ни плёнки после создания, ни открытия экрана не было.
    hidden: Vec<u32>,
    shown: Option<(u32, u64)>,
    /// Был ли на прошлом кадре виден сам экран системы и с какого времени.
    clear: bool,
    since: u64,
    /// Открытие, к которому относится дыра, уже было.
    due: bool,
    /// Мир принял чит-код `HOLE`: экран системы для его дыры уже открыт заново, а сама она — следом.
    reply: bool,
}

impl NewHole {
    /// Дыра `id` создана вне плёнки: сообщают и событие, и новый список дыр звезды.
    pub(super) fn made(&mut self, id: u32, now: u64) {
        if self.shown.is_some_and(|s| s.0 == id) {
            return;
        }
        self.wait = Some(id);
        if !self.hidden.contains(&id) {
            self.hidden.push(id);
        }
        self.due = self.reply || self.clear && now.saturating_sub(self.since) <= SAME_REPLY_MS;
    }

    /// Мир принял код `HOLE`: экран системы открылся заново сразу после окна выбора, поэтому дыра
    /// ответа появляется, как только придёт, сколько бы он ни шёл.
    pub(super) fn reply(&mut self) {
        self.reply = true;
    }

    /// Экран системы закрылся и открылся заново в одном кадре.
    pub(super) fn reopened(&mut self, now: u64, here: impl Fn(u32) -> bool) {
        self.clear = false;
        self.tick(now, true, here);
    }

    /// Пришла плёнка новых суток: дыры ставит она.
    pub(super) fn film(&mut self) {
        self.hidden.clear();
        self.shown = None;
        self.reply = false;
    }

    /// Кадр в `now`: `clear` — виден сам экран системы, без окон и разговора поверх. Он только что открылся или разговор
    /// закрылся — дыра появляется; `here` — она в звезде игрока.
    pub(super) fn tick(&mut self, now: u64, clear: bool, here: impl Fn(u32) -> bool) {
        let was = std::mem::replace(&mut self.clear, clear);
        let opened = clear && !was;
        if opened {
            self.since = now;
        }
        if !opened && !(clear && self.due) {
            return;
        }
        self.due = false;
        if let Some(id) = self.wait.take()
            && here(id)
        {
            self.shown = Some((id, now));
            self.reply = false;
        }
        self.hidden.clear();
    }

    pub(super) fn show(&self, id: u32) -> HoleShow {
        match self.shown {
            _ if self.hidden.contains(&id) => HoleShow::Hidden,
            Some((h, at)) if h == id => HoleShow::Since(at),
            _ => HoleShow::Usual,
        }
    }
}
