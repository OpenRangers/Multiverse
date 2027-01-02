//! Сохранение хода перед расчётом суток: снимок мира — основной поток, запись — фоном, пока идёт
//! расчёт. В комнате не больше одной записи.
//!
//! Здесь же — рассылка сохранений без окна игрокам хаба: файл весит 1,5–2,5 МБ и идёт по тому же
//! подключению, что и итог суток, поэтому пишутся они на сервере каждый раз, а игроку уходят не чаще [`PUSH_EVERY`] и
//! кусками, уступая итогу суток дорогу.
use super::{
    AUTOSAVE, ConnId, Party, PlayerId, SaveFail, TURNSAVE, World, savegame, transport::Outbox,
};
use std::{
    path::Path,
    sync::{Arc, Weak},
    thread::JoinHandle,
    time::Duration,
};
use tokio::time::Instant;
use tracing::{info, warn};

/// Сколько просьб подряд примет комната: запас и срок, за который возвращается одна.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bucket {
    left: u32,
    most: u32,
    every: Duration,
    at: std::time::Instant,
}

impl Bucket {
    pub(super) fn new(most: u32, every: u64) -> Self {
        Self {
            left: most,
            most,
            every: Duration::from_secs(every),
            at: std::time::Instant::now(),
        }
    }

    pub(super) fn take(&mut self) -> bool {
        let n = (self.at.elapsed().as_millis() / self.every.as_millis()) as u32;
        if n > 0 {
            self.left = self.left.saturating_add(n).min(self.most);
            self.at = std::time::Instant::now();
        }
        let ok = self.left > 0;
        self.left = self.left.saturating_sub(1);
        ok
    }
}

/// Предел сохранений одного подключения к комнате хаба: игроку его не заметить, а поток просьб
/// не остановит ход и не забьёт диск.
#[derive(Clone, Copy, Debug)]
pub(super) struct SavePace {
    pub(super) saves: Bucket,
    pub(super) bugs: Bucket,
    /// Строки чата партии — как в лобби.
    pub(super) chat: crate::lounge::Pace,
}

impl Default for SavePace {
    fn default() -> Self {
        Self {
            saves: Bucket::new(8, 5),
            bugs: Bucket::new(3, 60),
            chat: Default::default(),
        }
    }
}

/// Ручных сохранений в папке комнаты хаба, не больше: файл уже у игроков, а диск сервера общий.
const ROOM_SAVES: usize = 50;

/// Старшие ручные сохранения сверх [`ROOM_SAVES`] уступают место; автосейв, сохранение хода и быстрые не в счёт.
pub(super) fn prune_room(dir: &Path) {
    let own = |s: &str| [AUTOSAVE, TURNSAVE].contains(&s) || s.starts_with("QuickSave");
    let mut files: Vec<_> = (std::fs::read_dir(dir).into_iter().flatten().flatten())
        .filter_map(|e| {
            let path = e.path();
            let manual = path.extension().is_some_and(|x| x == savegame::EXT)
                && !own(&path.file_stem()?.to_string_lossy());
            manual.then_some((e.metadata().ok()?.modified().ok()?, path))
        })
        .collect();
    files.sort();
    let extra = files.len().saturating_sub(ROOM_SAVES);
    for (_, path) in files.drain(..extra) {
        info!(
            "ручных сохранений комнаты больше {ROOM_SAVES}: убрано {}",
            path.display()
        );
        let _ = std::fs::remove_file(path);
    }
}

/// Не чаще этого каждое из сохранений без окна уходит игроку хаба.
pub(super) const PUSH_EVERY: Duration = Duration::from_secs(300);

/// Сохранение без окна, которое хаб рассылает игрокам. У каждого файла свой срок: иначе у игрока могло бы не оказаться
/// автосейва, к которому его клиент уже сделал превью.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AutoFile {
    Auto,
    Turn,
}

impl AutoFile {
    const ALL: [Self; 2] = [Self::Auto, Self::Turn];

    fn stem(self) -> &'static str {
        match self {
            Self::Auto => AUTOSAVE,
            Self::Turn => TURNSAVE,
        }
    }
}

/// Одно сохранение у одного подключения: когда ушло и есть ли на сервере новее (придержанное).
#[derive(Clone, Debug, Default)]
struct Pushed {
    at: Option<Instant>,
    held: bool,
    /// Подтверждение из потока рассылки. Пока его нет, выход тоже подбирает этот файл.
    sent: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// Жив, пока файл читают, сжимают и ставят в очереди.
    work: Weak<()>,
}

impl Pushed {
    /// Файл ещё готовится: большое сохранение на занятом сервере сжимается дольше секунды, и второй такой же поток лишь
    /// отодвинул бы его.
    fn going(&self) -> bool {
        self.work.strong_count() > 0
    }

    fn pending(&self) -> bool {
        self.sent
            .as_ref()
            .is_some_and(|s| !s.load(std::sync::atomic::Ordering::Acquire))
    }

    fn held(&self) -> bool {
        self.held || self.pending()
    }

    /// Когда можно отдать следующее; ещё ничего не уходило — сразу.
    fn due(&self) -> Option<Instant> {
        self.at.map(|t| {
            t + if self.pending() {
                Duration::from_secs(1)
            } else {
                PUSH_EVERY
            }
        })
    }
}

/// Что из сохранений без окна ушло подключению.
#[derive(Clone, Debug, Default)]
pub(super) struct AutoPush([Pushed; 2]);

/// Сохранения без окна, которые не записались: пишут фоновые потоки, забирает
/// основной цикл партии.
#[derive(Default)]
pub(super) struct Failures {
    list: std::sync::Mutex<Vec<(PlayerId, SaveFail)>>,
    ping: tokio::sync::Notify,
}

impl Failures {
    pub(super) fn push(&self, player: PlayerId, what: SaveFail) {
        self.list
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((player, what));
        self.wake();
    }

    pub(super) fn take(&self) -> Vec<(PlayerId, SaveFail)> {
        std::mem::take(&mut self.list.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Разбудить основной цикл.
    pub(super) fn wake(&self) {
        self.ping.notify_one();
    }

    pub(super) async fn wait(&self) {
        self.ping.notified().await;
    }
}

#[derive(Default)]
pub(super) struct Pending {
    /// Становится ли записанное точкой отката: сохранение по настройке — да, запасная копия раз в 5 минут — нет.
    step: bool,
    job: Option<JoinHandle<anyhow::Result<Option<Arc<World>>>>>,
    /// Порядок снимка среди снимков партии (`mv_world::autosave::Autosave::next_mark`).
    mark: u64,
}

impl Pending {
    fn join(&mut self) -> Option<Arc<World>> {
        match self.job.take()?.join() {
            Ok(Ok(saved)) => return saved,
            Ok(Err(e)) => warn!("сохранение по суткам: {e:#}"),
            Err(_) => warn!("поток сохранения по суткам завершился с ошибкой"),
        }
        None
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        // Включая отмену задачи комнаты и выход сервера.
        self.join();
    }
}

#[derive(Default)]
pub(super) struct Batch {
    targets: Vec<Outbox>,
    sent: Arc<std::sync::atomic::AtomicBool>,
    work: Arc<()>,
}

impl Batch {
    fn add(&mut self, c: &mut super::Conn, file: AutoFile, now: Instant) {
        c.auto_push.0[file as usize] = Pushed {
            at: Some(now),
            held: false,
            sent: Some(self.sent.clone()),
            work: Arc::downgrade(&self.work),
        };
        self.targets.push(c.tx.clone());
    }

    pub(super) fn send(self, path: &Path, stem: &str) {
        if self.targets.is_empty() {
            return;
        }
        match std::fs::read(path) {
            Ok(raw) => self.queue(&raw, stem),
            Err(e) => warn!("сохранение игрокам: {}: {e}", path.display()),
        }
    }

    fn queue(self, raw: &[u8], stem: &str) {
        send_raw(raw, stem, &self.targets);
        self.sent.store(true, std::sync::atomic::Ordering::Release);
    }
}

pub(super) fn send_file(path: &Path, stem: &str, targets: &[Outbox]) -> std::io::Result<()> {
    if !targets.is_empty() {
        send_raw(&std::fs::read(path)?, stem, targets);
    }
    Ok(())
}

/// Сжать сохранение `raw` и отдать его подключениям `targets`.
fn send_raw(raw: &[u8], stem: &str, targets: &[Outbox]) {
    let gz = super::hub::gzip(raw);
    info!("сохранение «{stem}» игрокам: {} КБ", gz.len() / 1024);
    let gz = Arc::new(gz);
    for target in targets {
        target.send_save(stem, gz.clone());
    }
}

pub(super) fn export(
    w: &World,
    ship: mv_world::ShipId,
    stem: &str,
    path: &Path,
    shots: &mv_data::sav::ShotTypes,
) {
    let out = path.with_extension("sav");
    match crate::vanilla::export_bytes(w, ship, stem, shots)
        .and_then(|b| savegame::write_bytes(&out, &b))
    {
        Ok(()) => info!("копия в формате ванили: {}", out.display()),
        Err(e) => warn!("копия в формате ванили {}: {e:#}", out.display()),
    }
}

impl Party {
    pub(super) fn save_targets(&self) -> Vec<Outbox> {
        self.targets(|_| true)
    }

    /// То же, но только подключению игрока `player`.
    pub(super) fn save_target(&self, player: PlayerId) -> Vec<Outbox> {
        self.targets(|p| p == player)
    }

    fn targets(&self, who: impl Fn(PlayerId) -> bool) -> Vec<Outbox> {
        if self.hub.is_none() {
            return Vec::new();
        }
        self.conns
            .values()
            .filter(|c| c.player.is_some_and(&who))
            .map(|c| c.tx.clone())
            .collect()
    }

    /// Кому сейчас уходит только что записанное сохранение без окна: игрокам хаба, у кого срок прошёл. Остальным оно
    /// придержано — отдаст [`Self::push_held`].
    pub(super) fn auto_targets(&mut self, file: AutoFile) -> Batch {
        if self.hub.is_none() {
            return Batch::default();
        }
        let now = Instant::now();
        let mut out = Batch::default();
        for c in self.conns.values_mut().filter(|c| c.player.is_some()) {
            let p = &mut c.auto_push.0[file as usize];
            p.held = p.going() || p.due().is_some_and(|t| t > now);
            if !p.held {
                out.add(c, file, now);
            }
        }
        out
    }

    /// Ближайший срок придержанного сохранения.
    pub(super) fn push_due(&self) -> Option<Instant> {
        let due = (self.conns.values().filter(|c| c.player.is_some()))
            .flat_map(|c| &c.auto_push.0)
            .filter(|p| p.held())
            .filter_map(|p| p.due())
            .min()?;
        Some(self.push_retry.map_or(due, |t| t.max(due)))
    }

    /// Пишется ли это сохранение сейчас.
    fn writing(&self, file: AutoFile) -> bool {
        match file {
            AutoFile::Auto => self.save_busy.load(std::sync::atomic::Ordering::Acquire),
            AutoFile::Turn => (self.pending_turn.job.as_ref()).is_some_and(|j| !j.is_finished()),
        }
    }

    /// Придержанные сохранения, которым пришёл срок, — игрокам: последний записанный файл.
    pub(super) fn push_held(&mut self) {
        let now = Instant::now();
        if self.push_due().is_none_or(|t| t > now) {
            return;
        }
        self.push_retry = None;
        for file in AutoFile::ALL {
            let ripe = |c: &super::Conn| {
                let p = &c.auto_push.0[file as usize];
                c.player.is_some() && p.held() && p.due().is_none_or(|t| t <= now)
            };
            let ready = |c: &super::Conn| ripe(c) && !c.auto_push.0[file as usize].going();
            if self.conns.values().any(|c| ripe(c) && !ready(c)) {
                self.push_retry = Some(now + Duration::from_secs(1));
            }
            if !self.conns.values().any(ready) {
                continue;
            }
            if self.writing(file) {
                self.push_retry = Some(now + Duration::from_secs(1));
                continue;
            }
            let mut targets = Batch::default();
            for c in self.conns.values_mut().filter(|c| ready(c)) {
                targets.add(c, file, now);
            }
            self.push_file(file, targets);
        }
    }

    /// Где лежит сохранение без окна.
    fn file_of(&self, file: AutoFile) -> Option<std::path::PathBuf> {
        let dir = self.save_dir.as_ref()?;
        Some(dir.join(format!("{}.{}", file.stem(), savegame::EXT)))
    }

    /// Записанный файл `file` — подключениям `targets`: чтение здесь (следующую запись начинает этот же поток),
    /// сжатие — фоном.
    fn push_file(&self, file: AutoFile, targets: Batch) {
        let Some(path) = self.file_of(file) else {
            return;
        };
        match std::fs::read(&path) {
            Ok(raw) => {
                let span = tracing::Span::current();
                std::thread::spawn(move || {
                    span.in_scope(|| targets.queue(&raw, file.stem()));
                });
            }
            Err(e) => warn!("сохранение игрокам: {}: {e}", path.display()),
        }
    }

    /// Сохранение не записалось и к игрокам не ушло: следующее — без ожидания.
    pub(super) fn push_failed(&mut self, what: SaveFail) {
        let file = match what {
            SaveFail::Auto => AutoFile::Auto,
            SaveFail::Turn => AutoFile::Turn,
            SaveFail::Quick => return,
        };
        for c in self.conns.values_mut() {
            c.auto_push.0[file as usize] = Pushed::default();
        }
        // И запасной копии на диске нет: следующая — со следующими сутками, а не через пять минут.
        self.saved_at = None;
    }

    /// Игрок подключения `id` выходит из партии хаба сам: ему — сохранение на этот миг под именем автосейва. Снять мир
    /// сейчас нельзя («железная воля», бой, окно скрипта, конец игры, гибель с откатом) — то, что сервер уже записал, а
    /// игроку не отдал.
    pub(super) fn leave_save(&mut self, id: ConnId) {
        let Some((player, tx, pushed)) = (self.conns.get(&id))
            .and_then(|c| Some((c.player?, c.tx.clone(), c.auto_push.clone())))
            .filter(|_| self.hub.is_some())
        else {
            // Вне хаба сохранений у гостей нет — ждать ему нечего.
            self.send(id, &mv_proto::ServerMsg::Leaving { files: 0 });
            return;
        };
        self.tails.push((tx.tail(), Instant::now()));
        let w = &self.world;
        // Партию закрывает сервер, никто не играет: игроку обещано, что она сохранена, — уходит тот же мир,
        // что пишет сама комната ([`Party::hub_close`]), и при «железной воле», и под окном скрипта. По своей воле игрок
        // выходит с последним записанным. Бой к остановке сервера уже кончен ([`Party::stop_battles`]).
        let shut = self.closing.is_some() || self.stopping.is_some();
        let banned = self.save_ban().is_some() || self.battle_on() || w.requests_pending();
        if banned && !shut || w.ai.game_end.is_some() || super::fallen(w) {
            // Вошедшему после последней записи она не уходила вовсе.
            let mut due = AutoFile::ALL.to_vec();
            due.retain(|&file| {
                let p = &pushed.0[file as usize];
                (p.held() || p.at.is_none()) && self.file_of(file).is_some_and(|f| f.is_file())
            });
            let files = due.len() as u8;
            self.send(id, &mv_proto::ServerMsg::Leaving { files });
            let tx = tx.exiting(files);
            for file in due {
                self.push_file(
                    file,
                    Batch {
                        targets: vec![tx.clone()],
                        ..Default::default()
                    },
                );
            }
            return;
        }
        let place = w.save_place(player);
        // Вышли разом — мир один на всех.
        let fresh = self.leave_copy.upgrade();
        let snapshot = fresh
            .filter(|w| w.day == self.world.day)
            .unwrap_or_else(|| {
                let w = Arc::new(self.world.save_copy());
                self.leave_copy = Arc::downgrade(&w);
                w
            });
        let head = savegame::header(&snapshot, AUTOSAVE, place);
        let history = self.film_hist.clone();
        info!("игрок {player} выходит — сохранение ему");
        self.send(id, &mv_proto::ServerMsg::Leaving { files: 1 });
        tx.last_save();
        // Тот же файл — и в папке комнаты: загрузит его снова — сервер возьмёт свой, без отправки.
        // Папки ещё может не быть: её заводит первое сохранение партии.
        let copy = self.save_dir.clone().map(|dir| {
            let path = dir.join(format!("Выход-{player}.{}", savegame::EXT));
            (dir, path)
        });
        let span = tracing::Span::current();
        let made = std::thread::Builder::new()
            .name("leave-save".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                // Разбор мира в файл — по одному на сервер: из большой партии все выходят разом.
                static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
                let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
                span.in_scope(
                    || match savegame::to_bytes_shared(&snapshot, &head, &history) {
                        Ok(raw) => {
                            let gz = super::hub::gzip(&raw);
                            info!(
                                "сохранение на выходе игроку {player}: {} КБ",
                                gz.len() / 1024
                            );
                            tx.send_last(Arc::new(gz));
                            if let Some((dir, path)) = copy
                                && let Err(e) = std::fs::create_dir_all(&dir)
                                    .map_err(anyhow::Error::from)
                                    .and_then(|()| savegame::write_bytes(&path, &raw))
                            {
                                warn!("копия сохранения уходящего {}: {e}", path.display());
                            }
                        }
                        Err(e) => warn!("сохранение уходящему: {e:#}"),
                    },
                )
            });
        if let Err(e) = made {
            warn!("сохранение уходящему: {e}");
        }
    }

    pub(super) fn finish_turn_save(&mut self) {
        // При отказе записи прежняя точка отката и файл остаются доступны.
        if let Some(saved) = self.pending_turn.join()
            && self.pending_turn.step
        {
            self.set_rollback(saved, self.pending_turn.mark);
        }
    }

    /// Пора ли запасной копии: в космосе автосейва нет, а
    /// «Пошаговые сохранения» по умолчанию выключены — без неё обрыв стирал всё после последнего взлёта.
    pub(super) fn backup_due(&self) -> bool {
        let late = |(at, day): (Instant, u32)| self.world.day != day && at.elapsed() >= PUSH_EVERY;
        self.hub.is_some() && self.saved_at.is_none_or(late)
    }

    /// Точка отката — снимок `saved` с отметкой `mark`. Снятый раньше нынешней точки её не меняет: копия
    /// автосейва ждёт конца прошлой записи, снимок хода — конца своей.
    pub(super) fn set_rollback(&mut self, saved: Arc<World>, mark: u64) {
        if self.world.death_reload() && mark > self.rollback_mark && !super::fallen(&saved) {
            self.rollback = Some(saved);
            self.rollback_mark = mark;
        }
    }

    /// Сохранение хода; `step` — по настройке «Пошаговые сохранения», иначе запасная копия.
    pub(super) fn save_turn(
        &mut self,
        player: PlayerId,
        day: u32,
        step: bool,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.world.ai.iron_will,
            "железная воля: сохранять партию нельзя"
        );
        anyhow::ensure!(!self.world.modal_waiting(), "{}", super::MODAL_NO_SAVE);
        let Some(dir) = self.save_dir.clone() else {
            anyhow::bail!("у сервера нет папки сохранений")
        };
        let at = std::time::Instant::now();
        self.finish_turn_save();
        let ready = std::time::Instant::now();
        let place = self.world.save_place(player);
        self.tell_battles();
        let snapshot = Arc::new(self.world.save_copy());
        let mark = self.world.autosave.next_mark();
        let head = savegame::header(&snapshot, TURNSAVE, place);
        let history = self.film_hist.clone();
        let targets = self.auto_targets(AutoFile::Turn);
        let vanilla = if self.hub.is_none() {
            self.vanilla_shots
                .clone()
                .zip(snapshot.players.get(&player).map(|p| p.ship))
        } else {
            None
        };
        let fails = Arc::clone(&self.save_fails);
        let trace = std::env::var_os("MV_TURN_TRACE").is_some();
        if trace {
            eprintln!(
                "turn_queue day={day} wait_us={} snapshot_us={}",
                (ready - at).as_micros(),
                ready.elapsed().as_micros()
            );
        }
        self.pending_turn.mark = mark;
        self.pending_turn.step = step;
        self.saved_at = Some((Instant::now(), day));
        let span = tracing::Span::current();
        self.pending_turn.job = Some(
            std::thread::Builder::new()
                .name("turn-save".into())
                .stack_size(8 * 1024 * 1024)
                .spawn(move || {
                    let _room = span.entered();
                    let t = std::time::Instant::now();
                    let path = dir.join(format!("{TURNSAVE}.{}", savegame::EXT));
                    // История — общая с сервером: копия без копирования плёнок.
                    std::fs::create_dir_all(&dir)
                        .map_err(anyhow::Error::from)
                        .and_then(|()| savegame::write_shared(&snapshot, &head, &history, &path))
                        .inspect_err(|_| fails.push(player, SaveFail::Turn))?;
                    let stored = t.elapsed();
                    info!("сохранение по суткам: сутки {day}, {}", path.display());
                    targets.send(&path, TURNSAVE);
                    if let Some((shots, ship)) = vanilla {
                        export(&snapshot, ship, TURNSAVE, &path, &shots);
                    }
                    if trace {
                        eprintln!(
                            "turn_stored day={day} store_us={} worker_us={}",
                            stored.as_micros(),
                            t.elapsed().as_micros()
                        );
                    }
                    Ok((step && snapshot.death_reload()).then_some(snapshot))
                })?,
        );
        Ok(())
    }
}
