use crate::modfiles::{Labels, send_file};
use mv_proto::ServerMsg;
use mv_proto::update::{self, Manifest};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWrite;

const LABELS: Labels = Labels {
    file: "файл обновления",
    stream: "раздача обновления",
};

/// Комплект для обновления: опись как есть (байты, подписанные авторами), подпись, разбор и пути на диске.
pub struct UpdateFiles {
    pub text: Vec<u8>,
    pub sig: Vec<u8>,
    pub manifest: Manifest,
    root: PathBuf,
    by_key: BTreeMap<String, usize>,
}

impl UpdateFiles {
    /// Комплект папки `root`: опись, подпись вшитым ключом, все файлы описи на месте и того же размера.
    pub fn load(root: &Path) -> anyhow::Result<Self> {
        Self::load_with(root, &update::UPDATE_KEY)
    }

    /// [`Self::load`] с ключом `key` (тесты).
    pub fn load_with(root: &Path, key: &[u8; 32]) -> anyhow::Result<Self> {
        let text = std::fs::read(root.join(update::MANIFEST))
            .map_err(|e| anyhow::anyhow!("{}: {e}", root.join(update::MANIFEST).display()))?;
        let sig_text = std::fs::read_to_string(root.join(update::SIGNATURE))
            .map_err(|e| anyhow::anyhow!("{}: {e}", root.join(update::SIGNATURE).display()))?;
        let sig = update::sig_from_text(&sig_text)
            .ok_or_else(|| anyhow::anyhow!("{}: не подпись", update::SIGNATURE))?;
        update::verify_with(key, &text, &sig).map_err(|e| anyhow::anyhow!(e))?;
        let manifest =
            Manifest::parse(std::str::from_utf8(&text)?).map_err(|e| anyhow::anyhow!(e))?;
        let mut by_key = BTreeMap::new();
        for (i, f) in manifest.files.iter().enumerate() {
            let p = root.join(&f.path);
            let len = std::fs::metadata(&p)
                .map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))?
                .len();
            anyhow::ensure!(
                len == f.size,
                "{}: {len} байт, в описи {} — комплект распакован не целиком",
                f.path,
                f.size
            );
            by_key.insert(update::path_key(&f.path), i);
        }
        tracing::info!(
            "обновление клиентов: сборка {}, seq {}, файлов {}, {} МБ",
            manifest.build,
            manifest.seq,
            manifest.files.len(),
            manifest.total() >> 20
        );
        Ok(Self {
            text,
            sig: sig.to_vec(),
            manifest,
            root: root.to_path_buf(),
            by_key,
        })
    }

    /// Отдать файлы `wanted` (путь описи и с какого байта) по порядку кусками [`ServerMsg::UpdateData`]; итог — байт
    /// файлов и байт по сети. Путь не из описи — отказ до раздачи.
    pub async fn send<W: AsyncWrite + Unpin>(
        &self,
        w: &mut W,
        wanted: &[(String, u64)],
    ) -> Result<(u64, u64), String> {
        let mut idx = Vec::with_capacity(wanted.len());
        let mut seen = std::collections::BTreeSet::new();
        for (p, from) in wanted {
            let i = self.by_key.get(&update::path_key(p)).ok_or_else(|| {
                format!("файла «{p}» нет в комплекте сервера — проверьте обновление заново")
            })?;
            // Клиент каждый файл просит один раз: повторы держали бы место раздачи без предела.
            if !seen.insert(*i) {
                return Err(format!("файл «{p}» в запросе дважды"));
            }
            idx.push((*i, *from));
        }
        let (mut sent, mut wire) = (0u64, 0u64);
        for (n, &(i, from)) in idx.iter().enumerate() {
            let f = &self.manifest.files[i];
            wire += send_file(
                w,
                &self.root.join(&f.path),
                (&f.path, f.size, from),
                &LABELS,
                &|data, deflate| ServerMsg::UpdateData {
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
