use super::{Error, Save, ShotTypes};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Default)]
pub struct CheckReport {
    /// Всего файлов `*.sav`.
    pub total: usize,
    /// Прочитано до конца.
    pub ok: usize,
    pub not_save: Vec<PathBuf>,
    /// Прочие отказы: путь и текст.
    pub failed: Vec<(PathBuf, String)>,
    /// Корпуса с серией по всем прочитанным сейвам: (серия, контрольная сумма имени) → число.
    pub hull_series: BTreeMap<(i32, u32), usize>,
}

pub(super) fn collect(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if e.file_type()?.is_dir() {
            let _ = collect(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("sav")) {
            out.push(p);
        }
    }
    Ok(())
}

/// Прочитать все `*.sav` под `dir` (рекурсивно) в несколько потоков.
pub fn check_dir(dir: &Path, shots: &ShotTypes) -> std::io::Result<CheckReport> {
    let mut files = Vec::new();
    collect(dir, &mut files)?;
    let next = AtomicUsize::new(0);
    let report = Mutex::new(CheckReport {
        total: files.len(),
        ..CheckReport::default()
    });
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = files.get(i) else { break };
                    let res = Save::read(path, shots);
                    let mut rep = report.lock().expect("отчёт");
                    match res {
                        Ok(s) => {
                            rep.ok += 1;
                            for (k, n) in &s.counters.hull_series {
                                *rep.hull_series.entry(*k).or_default() += n;
                            }
                        }
                        Err(Error::NotSave(_)) => rep.not_save.push(path.clone()),
                        Err(e) => rep.failed.push((path.clone(), e.to_string())),
                    }
                }
            });
        }
    });
    let mut rep = report.into_inner().expect("отчёт");
    rep.not_save.sort();
    rep.failed.sort();
    Ok(rep)
}
