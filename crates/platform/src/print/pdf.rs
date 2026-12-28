//! A single, lossless RGB image on one PDF page. Build the image stream one
//! row at a time so large desktop crops don't require another full RGB copy.
use super::{PrintError, Rect, RenderedCrop, fit};
use flate2::{Compression, write::ZlibEncoder};
use std::io::{self, Seek, Write};

pub(super) struct Page {
    width: f64,
    height: f64,
    image: Rect,
}

impl Page {
    /// XDG paper dimensions and unrotated margins are in millimetres. PDF
    /// positions are in points with the origin at the lower left of the sheet.
    pub(super) fn from_mm(
        size: (u32, u32),
        paper: [f64; 2],
        margins: [f64; 4], // left, bottom, right, top
        quarter_turns: usize,
    ) -> Result<Self, PrintError> {
        if paper.iter().any(|&v| !v.is_finite() || v <= 0.0)
            || margins.iter().any(|&v| !v.is_finite() || v < 0.0)
        {
            return Err(PrintError("Invalid paper size or margins.".into()));
        }
        let points = |mm| mm * (72.0 / 25.4);
        let [mut width, mut height] = paper.map(points);
        let mut edges = margins.map(points);
        if quarter_turns % 2 == 1 {
            std::mem::swap(&mut width, &mut height);
        }
        edges.rotate_left(quarter_turns % 4);
        let [left, bottom, right, top] = edges;
        let mut image = fit(size, width - left - right, height - bottom - top)?;
        image.x += left;
        image.y += bottom;
        Ok(Self {
            width,
            height,
            image,
        })
    }

    pub(super) fn write(
        &self,
        out: &mut (impl Write + Seek),
        crop: &RenderedCrop,
    ) -> io::Result<()> {
        let Rect {
            x,
            y,
            width,
            height,
        } = self.image;
        let commands = format!("q\n{width:.8} 0 0 {height:.8} {x:.8} {y:.8} cm\n/Crop Do\nQ\n");
        let (w, h) = crop.pixels.dimensions();
        let mut offsets = [0; 6];
        out.write_all(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n")?;
        offsets[0] = out.stream_position()?;
        writeln!(out, "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj")?;
        offsets[1] = out.stream_position()?;
        writeln!(
            out,
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj"
        )?;
        offsets[2] = out.stream_position()?;
        writeln!(
            out,
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.8} {:.8}]\n/Resources << /XObject << /Crop 5 0 R >> >> /Contents 4 0 R >>\nendobj",
            self.width, self.height
        )?;
        offsets[3] = out.stream_position()?;
        writeln!(
            out,
            "4 0 obj\n<< /Length {} >>\nstream\n{commands}endstream\nendobj",
            commands.len()
        )?;
        offsets[4] = out.stream_position()?;
        writeln!(
            out,
            "5 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h}\n/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length 6 0 R >>\nstream"
        )?;
        let start = out.stream_position()?;
        let mut compressed = ZlibEncoder::new(&mut *out, Compression::fast());
        let mut rgb = Vec::with_capacity(w as usize * 3);
        for row in crop.pixels.rows() {
            rgb.clear();
            for pixel in row {
                rgb.extend_from_slice(&pixel.0[..3]);
            }
            compressed.write_all(&rgb)?;
        }
        compressed.finish()?;
        let length = out.stream_position()? - start;
        writeln!(out, "\nendstream\nendobj")?;
        offsets[5] = out.stream_position()?;
        writeln!(out, "6 0 obj\n{length}\nendobj")?;
        let xref = out.stream_position()?;
        writeln!(out, "xref\n0 7\n0000000000 65535 f ")?;
        for offset in offsets {
            writeln!(out, "{offset:010} 00000 n ")?;
        }
        writeln!(
            out,
            "trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::ZlibDecoder;
    use std::io::{Cursor, Read};

    #[test]
    fn asymmetric_margins_rotate_with_the_paper() {
        let page =
            |turns| Page::from_mm((1, 1), [100., 120.], [10., 20., 30., 40.], turns).unwrap();
        let mm = |pt: f64| (pt * 25.4 / 72.).round() as i32;
        for (turns, position) in [[10, 20], [20, 30], [30, 40], [40, 10]]
            .into_iter()
            .enumerate()
        {
            let p = page(turns);
            assert_eq!([mm(p.image.x), mm(p.image.y)], position);
            assert_eq!(mm(p.image.width), 60);
            assert_eq!(mm(p.image.height), 60);
            assert_eq!(mm(p.width), if turns % 2 == 0 { 100 } else { 120 });
        }
        for invalid in [
            [-1., 0., 0., 0.],
            [60., 0., 60., 0.],
            [0., f64::NAN, 0., 0.],
        ] {
            assert!(Page::from_mm((1, 1), [100., 120.], invalid, 0).is_err());
        }
    }

    #[test]
    fn pdf_embeds_one_lossless_top_down_crop_and_a_valid_xref() {
        let crop = RenderedCrop {
            pixels: image::RgbaImage::from_raw(1, 2, vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap(),
        };
        let page = Page::from_mm(crop.pixels.dimensions(), [215.9, 279.4], [12.7; 4], 0).unwrap();
        let mut file = Cursor::new(Vec::new());
        page.write(&mut file, &crop).unwrap();
        let bytes = file.into_inner();
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.contains("/Count 1"));
        assert!(pdf.contains("/MediaBox [0 0 612.00000000 792.00000000]"));
        assert!(pdf.contains("360.00000000 0 0 720.00000000 126.00000000 36.00000000 cm"));
        let pos: usize = pdf
            .split("startxref\n")
            .nth(1)
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(bytes[pos..].starts_with(b"xref\n0 7\n"));
        let xref = std::str::from_utf8(&bytes[pos..]).unwrap();
        for (i, row) in xref.lines().skip(3).take(6).enumerate() {
            let offset = row[..10].parse::<usize>().unwrap();
            assert!(bytes[offset..].starts_with(format!("{} 0 obj", i + 1).as_bytes()));
        }
        let marker = b"/Length 6 0 R >>\nstream\n";
        let start = bytes
            .windows(marker.len())
            .position(|w| w == marker)
            .unwrap()
            + marker.len();
        let mut rgb = vec![];
        ZlibDecoder::new(&bytes[start..])
            .read_to_end(&mut rgb)
            .unwrap();
        assert_eq!(rgb, [255, 0, 0, 0, 0, 255]);
    }
}
