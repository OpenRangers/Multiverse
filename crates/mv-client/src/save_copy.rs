use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static INSTALL: OnceLock<(PathBuf, String)> = OnceLock::new();

/// Запомнить установку (при старте клиента).
pub fn init(game: &Path, lang: &str) {
    let _ = INSTALL.set((game.to_path_buf(), lang.to_string()));
}

/// Рядом с `mvsave` записать `<имя>.sav` — партию глазами корабля `ship` (нет — корабль игрока сейва).
pub fn here(mvsave: &Path, ship: Option<u32>) {
    let Some((game, lang)) = INSTALL.get() else {
        return;
    };
    match write(mvsave, ship, game, lang) {
        Ok(p) => println!("копия в формате ванили: {}", p.display()),
        Err(e) => eprintln!("копия в формате ванили {}: {e:#}", mvsave.display()),
    }
}

/// Сохранение партии хаба, пришедшее с сервера, — работа пишущему потоку.
struct Job {
    name: String,
    gz: Vec<u8>,
    ship: Option<u32>,
    names: std::sync::Arc<crate::hub_saves::Names>,
    by: u64,
}

impl Job {
    fn run(self, done: &std::sync::mpsc::Sender<Stored>) {
        let path = self.names.store(&self.name, &self.gz);
        if let Some(p) = &path {
            crate::leaving::wrote(&self.name, p, self.by);
        }
        let _ = done.send(Stored {
            name: self.name,
            path: path.clone(),
        });
        if let Some(p) = path {
            here(&p, self.ship);
        }
    }
}

/// Итог записи: имя у сервера и файл; не записалось — `None`.
pub(super) struct Stored {
    pub name: String,
    pub path: Option<PathBuf>,
}

/// Распаковка и записи всех сохранений партии хаба идут последовательно вне окна. У ходов и
/// автосейвов имя одно, поэтому нельзя допустить, чтобы старый файл заменил новый. Ждущих снимков — не больше
/// [`WAITING`]. При выходе из партии дожидаемся записи.
#[derive(Default)]
pub(super) struct TurnCopies {
    worker: Option<std::thread::JoinHandle<()>>,
    tx: Option<std::sync::mpsc::SyncSender<Job>>,
    done: Option<(
        std::sync::mpsc::Sender<Stored>,
        std::sync::mpsc::Receiver<Stored>,
    )>,
}

/// Столько сохранений ждёт записи, прежде чем окно начнёт ждать диск.
const WAITING: usize = 4;

impl TurnCopies {
    pub(super) fn submit(&mut self, name: String, gz: Vec<u8>, ship: Option<u32>) {
        let (done, _) = self.done.get_or_insert_with(std::sync::mpsc::channel);
        if self.tx.is_none() {
            let (tx, rx) = std::sync::mpsc::sync_channel::<Job>(WAITING);
            let done = done.clone();
            self.worker = Some(std::thread::spawn(move || {
                for job in rx {
                    job.run(&done);
                }
            }));
            self.tx = Some(tx);
        }
        let job = Job {
            name,
            gz,
            ship,
            names: crate::hub_saves::room(),
            by: crate::leaving::now(),
        };
        if let Some(tx) = &self.tx
            && let Err(e) = tx.send(job)
        {
            self.tx = None;
            e.0.run(done);
        }
    }

    /// Записанное с прошлого вопроса.
    pub(super) fn stored(&self) -> Vec<Stored> {
        (self.done.as_ref()).map_or_else(Vec::new, |(_, rx)| rx.try_iter().collect())
    }
}

impl Drop for TurnCopies {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn write(mvsave: &Path, ship: Option<u32>, game: &Path, lang: &str) -> anyhow::Result<PathBuf> {
    let w = mv_server::savegame::read_for_export(mvsave, game)?;
    let me = ship
        .filter(|s| w.ships.contains_key(s))
        .or(w.local_ship)
        .or_else(|| w.players.values().next().map(|p| p.ship))
        .ok_or_else(|| anyhow::anyhow!("в мире нет корабля игрока"))?;
    let inst = mv_data::Install::open(game, lang)?;
    let shots = mv_data::sav::ShotTypes::from_install(&inst)?;
    let name = mvsave
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let bytes = mv_server::vanilla::export_bytes(&w, me, &name, &shots)?;
    let out = mvsave.with_extension("sav");
    let tmp = mvsave.with_extension("sav.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, &out)?;
    Ok(out)
}
