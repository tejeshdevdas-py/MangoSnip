use editor::RenderedCrop;
use image::ImageFormat;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Default, Serialize, Deserialize, PartialEq, Eq, Clone, Copy, Debug)]
pub enum Format {
    #[default]
    Png,
    Jpeg,
    Bmp,
}
impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Bmp => "bmp",
        }
    }
    fn image(self) -> ImageFormat {
        match self {
            Self::Png => ImageFormat::Png,
            Self::Jpeg => ImageFormat::Jpeg,
            Self::Bmp => ImageFormat::Bmp,
        }
    }
}
pub fn save(crop: &RenderedCrop, path: &Path, format: Format) -> io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
    {
        // BMP writes one pixel at a time and JPEG can write one byte at a time.
        let mut writer = BufWriter::with_capacity(64 * 1024, tmp.as_file_mut());
        if format == Format::Jpeg {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 92)
                .encode_image(&crop.pixels)
        } else {
            crop.pixels.write_to(&mut writer, format.image())
        }
        .map_err(io::Error::other)?;
        writer.flush()?;
    }
    tmp.as_file_mut().sync_all()?;
    tmp.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}
pub fn quick_save(crop: &RenderedCrop, dir: &Path, format: Format) -> io::Result<PathBuf> {
    let id = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    save_numbered(crop, dir, format, id)
}
fn save_numbered(crop: &RenderedCrop, dir: &Path, format: Format, id: u128) -> io::Result<PathBuf> {
    for n in 0..100 {
        let suffix = if n == 0 {
            String::new()
        } else {
            format!("-{n}")
        };
        let path = dir.join(format!("Screenshot-{id}{suffix}.{}", format.extension()));
        if path.exists() {
            continue;
        }
        match save(crop, &path, format) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "Choose a different file name",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};
    fn sample() -> RenderedCrop {
        RenderedCrop {
            pixels: RgbaImage::from_pixel(7, 3, Rgba([40, 175, 123, 255])),
        }
    }
    #[test]
    fn duplicate_names_are_distinct() {
        let d = tempfile::tempdir().unwrap();
        let a = save_numbered(&sample(), d.path(), Format::Png, 42).unwrap();
        let b = save_numbered(&sample(), d.path(), Format::Png, 42).unwrap();
        assert_ne!(a, b);
        assert!(save(&sample(), &a, Format::Bmp).is_err());
        assert_eq!(
            image::guess_format(&std::fs::read(a).unwrap()).unwrap(),
            ImageFormat::Png
        );
    }
    #[test]
    fn roundtrip_formats() {
        let d = tempfile::tempdir().unwrap();
        for f in [Format::Png, Format::Bmp, Format::Jpeg] {
            let path = quick_save(&sample(), d.path(), f).unwrap();
            let decoded = image::open(path).unwrap().to_rgba8();
            assert_eq!(decoded.dimensions(), (7, 3));
            if f != Format::Jpeg {
                assert_eq!(decoded, sample().pixels);
            }
        }
    }

    fn pattern(w: u32, h: u32) -> RenderedCrop {
        RenderedCrop {
            pixels: RgbaImage::from_fn(w, h, |x, y| Rgba([x as u8, y as u8, (x ^ y) as u8, 255])),
        }
    }

    #[test]
    fn saved_bytes_match_unbuffered_encoders() {
        let dir = tempfile::tempdir().unwrap();
        let crop = pattern(257, 131);
        for format in [Format::Bmp, Format::Png, Format::Jpeg] {
            let mut reference = io::Cursor::new(Vec::new());
            if format == Format::Jpeg {
                let rgb = image::DynamicImage::ImageRgba8(crop.pixels.clone()).into_rgb8();
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut reference, 92)
                    .encode_image(&rgb)
                    .unwrap();
            } else {
                crop.pixels
                    .write_to(&mut reference, format.image())
                    .unwrap();
            }
            let actual = quick_save(&crop, dir.path(), format).unwrap();
            assert!(
                std::fs::read(actual).unwrap() == reference.into_inner(),
                "{format:?}"
            );
        }
    }

    #[test]
    #[ignore = "Measures real file saves. Run in release mode with --ignored --nocapture"]
    fn benchmark_save() {
        let dir = tempfile::tempdir().unwrap();
        let crop = pattern(1280, 720);
        for format in [Format::Bmp, Format::Jpeg, Format::Png] {
            let save_one = |id| {
                let start = std::time::Instant::now();
                save_numbered(&crop, dir.path(), format, id).unwrap();
                start.elapsed()
            };
            save_one(0);
            let mut times: Vec<_> = (1..=7).map(save_one).collect();
            times.sort_unstable();
            eprintln!("{format:?} 1280×720 median of 7 saves: {:?}", times[3]);
        }
    }
}
