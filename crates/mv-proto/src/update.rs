use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use std::collections::BTreeSet;

/// Опись комплекта в его корне.
pub const MANIFEST: &str = "mv-update.txt";
/// Подпись описи (hex) в корне комплекта.
pub const SIGNATURE: &str = "mv-update.sig";
/// Папка докачки в корне комплекта клиента.
pub const STAGING: &str = ".mv-update";
/// Суффикс прежнего файла, отодвинутого заменой (удаляется при следующем запуске).
pub const OLD: &str = ".mvold";

/// Открытый ключ подписи комплектов.
pub const UPDATE_KEY: [u8; 32] = [
    0x48, 0xbb, 0x6b, 0x3e, 0x73, 0xf1, 0xcb, 0x88, 0x2b, 0x57, 0x05, 0xe7, 0x2d, 0xb2, 0x7e, 0xb4,
    0x96, 0x25, 0x02, 0x25, 0xb8, 0x0c, 0x90, 0x19, 0x49, 0xf0, 0xea, 0xf0, 0x4d, 0x53, 0x23, 0xfb,
];

/// Пределы описи: файлов, размера файла, всех файлов.
pub const FILES_MAX: usize = 20_000;
pub const FILE_MAX: u64 = 1 << 30;
pub const TOTAL_MAX: u64 = 4 << 30;

/// Файл комплекта в описи.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateFile {
    pub path: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

/// Опись комплекта.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub seq: u64,
    pub build: String,
    pub protocol: u32,
    pub files: Vec<UpdateFile>,
}

/// Ключ пути без учёта регистра (Windows).
pub fn path_key(p: &str) -> String {
    p.to_lowercase()
}

/// Путь файла описи годится для записи в папку комплекта: относительный, через «/», без `..`, без знаков, запрещённых
/// Windows, не служебный (опись, подпись, папка докачки, прежние файлы).
pub fn path_ok(p: &str) -> bool {
    if p.is_empty() || p.len() > 240 || p.starts_with('/') {
        return false;
    }
    let low = path_key(p);
    if low == MANIFEST || low == SIGNATURE || low.ends_with(OLD) || low.ends_with(".mvpart") {
        return false;
    }
    let mut first = true;
    for c in p.split('/') {
        if c.is_empty()
            || c == "."
            || c == ".."
            || c.ends_with('.')
            || c.ends_with(' ')
            || c.chars().any(|ch| {
                ch.is_control() || matches!(ch, '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
            })
        {
            return false;
        }
        if first && path_key(c) == STAGING {
            return false;
        }
        first = false;
    }
    true
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != N * 2 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

impl Manifest {
    /// Разбор описи; путь негодный, двойник по регистру или сверх предела — ошибка.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        if lines.next().map(str::trim_end) != Some("mv-update 1") {
            return Err("опись обновления: не та первая строка".into());
        }
        let mut m = Self::default();
        let mut seen = BTreeSet::new();
        let mut total = 0u64;
        for l in lines {
            let l = l.trim_end_matches('\r');
            let (k, rest) = l.split_once(' ').unwrap_or((l, ""));
            match k {
                "seq" => m.seq = rest.parse().map_err(|_| format!("опись: seq «{rest}»"))?,
                "build" => m.build = rest.trim().to_string(),
                "protocol" => {
                    m.protocol = rest
                        .parse()
                        .map_err(|_| format!("опись: protocol «{rest}»"))?
                }
                "file" => {
                    let mut it = rest.splitn(3, ' ');
                    let (Some(size), Some(sha), Some(path)) = (it.next(), it.next(), it.next())
                    else {
                        return Err(format!("опись: строка «{l}»"));
                    };
                    let size: u64 = size.parse().map_err(|_| format!("опись: размер «{l}»"))?;
                    let sha256 = unhex::<32>(sha).ok_or_else(|| format!("опись: sha256 «{l}»"))?;
                    if !path_ok(path) {
                        return Err(format!("опись: негодный путь «{path}»"));
                    }
                    if !seen.insert(path_key(path)) {
                        return Err(format!("опись: путь дважды «{path}»"));
                    }
                    total = total.saturating_add(size);
                    if size > FILE_MAX || total > TOTAL_MAX || m.files.len() >= FILES_MAX {
                        return Err("опись: сверх предела".into());
                    }
                    m.files.push(UpdateFile {
                        path: path.to_string(),
                        size,
                        sha256,
                    });
                }
                _ => {}
            }
        }
        if m.seq == 0 || m.build.is_empty() {
            return Err("опись: нет seq или build".into());
        }
        Ok(m)
    }

    /// Текст описи (обратно к [`Self::parse`]).
    pub fn render(&self) -> String {
        let mut s = format!(
            "mv-update 1\nseq {}\nbuild {}\nprotocol {}\n",
            self.seq, self.build, self.protocol
        );
        for f in &self.files {
            s.push_str(&format!("file {} {} {}\n", f.size, hex(&f.sha256), f.path));
        }
        s
    }

    /// Байт всех файлов.
    pub fn total(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// Подпись описи закрытым ключом `secret` (32 байта) — 64 байта.
pub fn sign(text: &[u8], secret: &[u8; 32]) -> [u8; 64] {
    SigningKey::from_bytes(secret).sign(text).to_bytes()
}

/// Открытый ключ закрытого `secret`.
pub fn public_of(secret: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(secret).verifying_key().to_bytes()
}

/// Подпись `sig` (64 байта) описи `text` верна для ключа `key`.
pub fn verify_with(key: &[u8; 32], text: &[u8], sig: &[u8]) -> Result<(), String> {
    let key = VerifyingKey::from_bytes(key).map_err(|_| "ключ обновления негоден".to_string())?;
    let sig: [u8; 64] = sig
        .try_into()
        .map_err(|_| "подпись обновления не той длины".to_string())?;
    key.verify(text, &Signature::from_bytes(&sig))
        .map_err(|_| "подпись обновления не сходится — опись не от авторов Multiverse".into())
}

/// [`verify_with`] вшитым ключом [`UPDATE_KEY`].
pub fn verify(text: &[u8], sig: &[u8]) -> Result<(), String> {
    verify_with(&UPDATE_KEY, text, sig)
}

/// Подпись в файл: 128 знаков hex и перевод строки.
pub fn sig_to_text(sig: &[u8; 64]) -> String {
    format!("{}\n", hex(sig))
}

/// Подпись из файла.
pub fn sig_from_text(t: &str) -> Option<[u8; 64]> {
    unhex::<64>(t.trim())
}

/// Ключ из файла: 64 знака hex.
pub fn key_from_text(t: &str) -> Option<[u8; 32]> {
    unhex::<32>(t.trim())
}

/// Ключ в файл.
pub fn key_to_text(k: &[u8; 32]) -> String {
    format!("{}\n", hex(k))
}
