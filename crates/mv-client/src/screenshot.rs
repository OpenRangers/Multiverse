use crate::screens::{main_menu::profile_dir, settings};
use mv_media::Rgba;
use std::{fs::OpenOptions, io::Write};

fn encode(im: &Rgba, kind: i32, quality: u8) -> anyhow::Result<Vec<u8>> {
    let mut buf = Vec::new();
    let rgb: Vec<_> = im
        .px
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let color = image::ExtendedColorType::Rgb8;
    match kind {
        0 => image::codecs::bmp::BmpEncoder::new(&mut buf).encode(&rgb, im.w, im.h, color)?,
        1 => image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut buf),
            &rgb,
            im.w,
            im.h,
            color,
        )?,
        2 => image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality)
            .encode(&rgb, im.w, im.h, color)?,
        _ => anyhow::bail!("неизвестный формат снимка"),
    }
    Ok(buf)
}

/// Кадр в JPEG качества `quality`.
pub fn jpeg(im: &Rgba, quality: u8) -> anyhow::Result<Vec<u8>> {
    encode(im, 2, quality)
}

pub fn save(im: &Rgba) -> anyhow::Result<()> {
    let l = settings::live();
    let Some(ext) = ["bmp", "png", "jpg"].get(l.shot_type as usize) else {
        return Ok(());
    };
    let Some(dir) = profile_dir().map(|d| d.join("Screenshots")) else {
        return Ok(());
    };
    std::fs::create_dir_all(&dir)?;
    let bytes = encode(im, l.shot_type, l.shot_quality)?;
    for n in 0..1000 {
        let path = dir.join(format!("Shot{n:03}.{ext}"));
        match OpenOptions::new().create_new(true).write(true).open(&path) {
            Ok(mut f) => {
                f.write_all(&bytes)?;
                eprintln!("снимок {}", path.display());
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
