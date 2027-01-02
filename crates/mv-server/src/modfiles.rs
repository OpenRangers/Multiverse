//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.
//!
//! Моды с сервера: хаб раздаёт файлы модов своего набора, клиент докачивает недостающее в свою папку
//! модов. Образ — библиотека модов лаунчера MatrixNet v1.1.2; протокол свой — [`ClientMsg::HubMods`],
//! [`ClientMsg::HubModGet`].
//!
//! Набор — моды процесса по порядку, у каждого — файлы его папки с
//! расширениями [`mv_proto::MOD_EXTS`] по путям. Список считается один раз, при первом запросе: моды под работающим
//! сервером не меняются (сменились — перезапуск службы; файл с другим размером сервер не отдаёт).
//!
//! Куски, которые сжимаются быстрым deflate меньше чем до 90 %, уходят сжатыми (картинки `.gi` и `.gai` модов SRU —
//! примерно вдвое); распаковка у клиента — [`unpack`].
//!
//! [`ClientMsg::HubMods`]: mv_proto::ClientMsg::HubMods
//! [`ClientMsg::HubModGet`]: mv_proto::ClientMsg::HubModGet

use mv_proto::{HUB_MOD_CHUNK, HubModFile, HubModList, ServerMsg, write_msg};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWrite;

/// Кусок не ушёл клиенту за столько — раздача прервана (клиент повторит с недокачанного файла).
const STALL: Duration = Duration::from_secs(150);
/// Глубина папок мода.
const DEPTH: usize = 32;

/// Набор модов с файлами: список для клиента, пути на диске, номер файла по пути без учёта регистра.
pub struct ModFiles {
    pub list: HubModList,
    paths: Vec<PathBuf>,
    by_key: BTreeMap<String, usize>,
}

fn key(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if depth > DEPTH {
        return Ok(());
    }
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        let md = std::fs::metadata(&p)?;
        if md.is_dir() {
            walk(&p, depth + 1, out)?;
        } else if md.is_file() {
            out.push(p);
        }
    }
    Ok(())
}

/// Кусок файла — сжатый deflate, если так меньше 90 % исходного: (данные, сжат ли).
fn pack(raw: Vec<u8>) -> (Vec<u8>, bool) {
    use std::io::Write;
    let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    match e.write_all(&raw).and_then(|_| e.finish()) {
        Ok(z) if z.len() < raw.len() / 10 * 9 => (z, true),
        _ => (raw, false),
    }
}

/// Кусок [`mv_proto::ServerMsg::HubModData`] в байты файла: сжатый распаковывается не больше чем в
/// [`HUB_MOD_CHUNK`] байт.
pub fn unpack(data: Vec<u8>, deflate: bool) -> Result<Vec<u8>, String> {
    if !deflate {
        return Ok(data);
    }
    let mut out = Vec::new();
    flate2::read::DeflateDecoder::new(&data[..])
        .take(HUB_MOD_CHUNK as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("кусок мода не распаковался: {e}"))?;
    if out.len() > HUB_MOD_CHUNK {
        return Err("кусок мода больше предела".into());
    }
    Ok(out)
}

fn sha256(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().into())
}

fn check_mod_file_size(path: &str, bytes: u64) -> anyhow::Result<()> {
    let limit = mv_proto::HUB_MOD_FILE_MAX;
    anyhow::ensure!(
        bytes <= limit,
        "файл мода «{path}» больше предела раздачи {limit} байт"
    );
    Ok(())
}

// Хаб отдаёт всю опись одним сообщением, включая пути и контрольные суммы.
fn check_list_frame(list: &HubModList) -> anyhow::Result<()> {
    mv_proto::encode(&ServerMsg::HubModList(Box::new(list.clone())))
        .map_err(|e| anyhow::anyhow!("список файлов модов не помещается в кадр: {e}"))?;
    Ok(())
}

impl ModFiles {
    pub fn scan(game: &Path, mods: &[String]) -> anyhow::Result<Self> {
        let root = mv_data::install::mods_dir(game);
        let mut me = Self {
            list: HubModList {
                mods: mods.to_vec(),
                files: vec![],
            },
            paths: vec![],
            by_key: BTreeMap::new(),
        };
        let (mut total, mut skipped) = (0u64, 0usize);
        for m in mods {
            anyhow::ensure!(
                mv_proto::mod_path_parts(m).is_some(),
                "мод «{m}»: путь не годится для раздачи"
            );
            let dir = mv_data::ci_path(&root, m);
            anyhow::ensure!(dir.is_dir(), "мода «{m}» нет: {}", dir.display());
            let mut found = vec![];
            walk(&dir, 0, &mut found)?;
            found.sort();
            for f in found {
                let rel = f.strip_prefix(&root).ok().and_then(|r| {
                    let parts: Option<Vec<&str>> =
                        r.components().map(|c| c.as_os_str().to_str()).collect();
                    parts.map(|p| p.join("/"))
                });
                let Some(rel) = rel else {
                    skipped += 1;
                    continue;
                };
                let size = std::fs::metadata(&f)?.len();
                if !mv_proto::mod_file_ok(&rel, mods) || me.by_key.contains_key(&key(&rel)) {
                    skipped += 1;
                    continue;
                }
                check_mod_file_size(&rel, size)?;
                total += size;
                anyhow::ensure!(
                    total <= mv_proto::HUB_MOD_TOTAL_MAX
                        && me.paths.len() < mv_proto::HUB_MOD_FILES_MAX,
                    "моды набора больше предела раздачи"
                );
                let sha256 = sha256(&f)?;
                me.by_key.insert(key(&rel), me.paths.len());
                me.list.files.push(HubModFile {
                    path: rel,
                    size,
                    sha256,
                });
                me.paths.push(f);
            }
        }
        check_list_frame(&me.list)?;
        tracing::info!(
            "моды для раздачи: {} модов, {} файлов, {} МБ; пропущено файлов: {skipped}",
            mods.len(),
            me.paths.len(),
            total >> 20
        );
        Ok(me)
    }

    /// Отдать файлы `wanted` (пути списка) по порядку кусками [`ServerMsg::HubModData`]; итог — байт файлов и байт по сети. Путь не из
    /// списка или файл другого размера, чем в списке, — отказ словами до или посреди раздачи.
    pub async fn send<W: AsyncWrite + Unpin>(
        &self,
        w: &mut W,
        wanted: &[String],
    ) -> Result<(u64, u64), String> {
        let wanted: Vec<_> = wanted.iter().map(|p| (p.clone(), 0)).collect();
        self.send_from(w, &wanted).await
    }

    /// То же, каждый файл — с байта, на котором у клиента оборвалась прошлая раздача.
    pub async fn send_from<W: AsyncWrite + Unpin>(
        &self,
        w: &mut W,
        wanted: &[(String, u64)],
    ) -> Result<(u64, u64), String> {
        let mut idx = Vec::with_capacity(wanted.len());
        let mut seen = std::collections::BTreeSet::new();
        for (p, from) in wanted {
            let i = self
                .by_key
                .get(&key(p))
                .ok_or_else(|| format!("файла «{p}» нет среди модов сервера — обновите список"))?;
            // Клиент каждый файл просит один раз: повторы держали бы место раздачи без предела.
            if !seen.insert(*i) {
                return Err(format!("файл «{p}» в запросе дважды"));
            }
            idx.push((*i, *from));
        }
        let (mut sent, mut wire) = (0u64, 0u64);
        for (n, &(i, from)) in idx.iter().enumerate() {
            let f = &self.list.files[i];
            wire += send_file(
                w,
                &self.paths[i],
                (&f.path, f.size, from),
                &MOD_LABELS,
                &|data, deflate| ServerMsg::HubModData {
                    file: n as u32,
                    data,
                    deflate,
                },
            )
            .await?;
            sent += f.size.saturating_sub(from);
        }
        Ok((sent, wire))
    }
}

/// Слова отказов раздачи: «файл мода» / «раздача модов» и т. п.
pub struct Labels {
    pub file: &'static str,
    pub stream: &'static str,
}

const MOD_LABELS: Labels = Labels {
    file: "файл мода",
    stream: "раздача модов",
};

/// Отдать файл `path` (`name` и размер `size` по списку) с байта `from` кусками до [`HUB_MOD_CHUNK`], каждый — сообщением
/// `wrap(кусок, сжат ли)`; итог — байт по сети. Файл другого размера, чем в списке, — отказ словами.
pub async fn send_file<W: AsyncWrite + Unpin>(
    w: &mut W,
    path: &Path,
    (name, size, from): (&str, u64, u64),
    labels: &Labels,
    wrap: &(dyn Fn(Vec<u8>, bool) -> ServerMsg + Sync),
) -> Result<u64, String> {
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("{} «{name}»: {e}", labels.file))?;
    let len = file.metadata().map(|m| m.len()).unwrap_or(u64::MAX);
    if len != size {
        return Err(format!(
            "{} «{name}» изменился на сервере — список устарел, сервер нужно перезапустить",
            labels.file
        ));
    }
    if from > 0 {
        file.seek(SeekFrom::Start(from.min(size)))
            .map_err(|e| format!("{} «{name}»: {e}", labels.file))?;
    }
    let (mut left, mut wire) = (size.saturating_sub(from), 0u64);
    while left > 0 {
        let k = left.min(HUB_MOD_CHUNK as u64) as usize;
        let (back, (data, deflate)) = tokio::task::spawn_blocking(move || {
            let mut buf = vec![0u8; k];
            file.read_exact(&mut buf).map(|_| (file, pack(buf)))
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("{} «{name}»: {e}", labels.file))?;
        file = back;
        wire += data.len() as u64;
        let msg = wrap(data, deflate);
        match tokio::time::timeout(STALL, write_msg(w, &msg)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(format!("{}: {e}", labels.stream)),
            Err(_) => return Err(format!("{}: клиент не принимает", labels.stream)),
        }
        left -= k as u64;
    }
    Ok(wire)
}
