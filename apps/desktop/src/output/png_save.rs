//! One PNG image contains a single zlib stream, even across multiple IDAT chunks.
//! Independent DEFLATE blocks can be made in parallel and written in row order.
use image::RgbaImage;
use png::chunk::IDAT;
use std::{
    io::{self, Write},
    thread,
};
use zlib_rs::{
    Deflate, DeflateFlush, Status,
    adler32::{adler32, adler32_combine},
    compress_bound,
};

const MAX_WORKERS: usize = 8;
const BYTES_PER_WORKER: usize = 1024 * 1024;
const MAX_STRIP: usize = 4 * 1024 * 1024;

pub(super) fn write(writer: impl Write, pixels: &RgbaImage) -> io::Result<()> {
    let workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(MAX_WORKERS);
    encode(writer, pixels, workers)
}

fn encode(writer: impl Write, pixels: &RgbaImage, workers: usize) -> io::Result<()> {
    let (w, h) = pixels.dimensions();
    let mut encoder = png::Encoder::new(writer, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_deflate_compression(png::DeflateCompression::Level(1));
    encoder.set_filter(png::Filter::Up);
    let mut png = encoder.write_header()?;
    let stride = w as usize * 4;
    let input = &pixels.as_raw()[..stride * h as usize];
    // Avoid spawning threads for small selections. Bound working memory on
    // large composites by encoding only one batch of strips at a time.
    let workers = workers.min(input.len().div_ceil(BYTES_PER_WORKER));
    if workers < 2 && input.len() <= MAX_STRIP {
        png.write_image_data(input)?;
    } else {
        let lines = (h as usize)
            .div_ceil(workers)
            .min((MAX_STRIP / stride).max(1));
        let strip_size = lines * stride;
        // RFC 1950. DEFLATE, 32 KiB window, fastest level, no preset dictionary.
        png.write_chunk(IDAT, &[0x78, 0x01])?;
        let mut checksum = 1;
        for (batch, raw) in input.chunks(workers * strip_size).enumerate() {
            thread::scope(|scope| -> io::Result<()> {
                let mut handles = Vec::with_capacity(workers);
                for (i, chunk) in raw.chunks(strip_size).enumerate() {
                    let offset = (batch * workers + i) * strip_size;
                    handles.push(
                        thread::Builder::new()
                            .spawn_scoped(scope, move || compress(input, stride, offset, chunk))?,
                    );
                }
                for handle in handles {
                    let strip = handle
                        .join()
                        .map_err(|_| io::Error::other("PNG worker stopped"))??;
                    png.write_chunk(IDAT, &strip.data)?;
                    checksum = adler32_combine(checksum, strip.checksum, strip.length);
                }
                Ok(())
            })?;
        }
        png.write_chunk(IDAT, &checksum.to_be_bytes())?;
    }
    png.finish()?;
    Ok(())
}

struct Strip {
    data: Vec<u8>,
    checksum: u32,
    length: u64,
}

fn compress(input: &[u8], stride: usize, offset: usize, chunk: &[u8]) -> io::Result<Strip> {
    let length = chunk.len() + chunk.len() / stride;
    let mut filtered = vec![0; stride + 1];
    let mut checksum = 1;
    let mut deflate = Deflate::new(1, false, 15);
    // Allow room for the empty stored block produced by a sync flush.
    let mut data = vec![0; compress_bound(length) + 16];
    for (n, row) in chunk.chunks_exact(stride).enumerate() {
        let start = offset + n * stride;
        if start == 0 {
            filtered[0] = 0;
            filtered[1..].copy_from_slice(row);
        } else {
            // PNG Up predicts from the original preceding row, even across strips.
            filtered[0] = 2;
            for ((out, x), y) in filtered[1..]
                .iter_mut()
                .zip(row)
                .zip(&input[start - stride..start])
            {
                *out = x.wrapping_sub(*y);
            }
        }
        // SyncFlush byte-aligns the next block. Only the final strip may end the stream.
        let (flush, expected) = if start + stride == input.len() {
            (DeflateFlush::Finish, Status::StreamEnd)
        } else if start + stride == offset + chunk.len() {
            (DeflateFlush::SyncFlush, Status::Ok)
        } else {
            (DeflateFlush::NoFlush, Status::Ok)
        };
        let pos = deflate.total_out() as usize;
        let status = deflate
            .compress(&filtered, &mut data[pos..], flush)
            .map_err(|err| io::Error::other(err.as_str()))?;
        if status != expected
            || deflate.total_in() != ((n + 1) * filtered.len()) as u64
            || deflate.total_out() >= data.len() as u64
        {
            return Err(io::Error::other("Incomplete PNG block"));
        }
        checksum = adler32(checksum, &filtered);
    }
    data.truncate(deflate.total_out() as usize);
    Ok(Strip {
        data,
        checksum,
        length: length as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn png_roundtrip_preserves_every_channel_and_uneven_strip_boundaries() {
        for (w, h) in [(1, 1), (12, 57), (1025, 521), (4095, 537)] {
            let pixels = RgbaImage::from_fn(w, h, |x, y| {
                Rgba([x as u8, y as u8, (x ^ y) as u8, (x + y) as u8])
            });
            let mut encoded = Vec::new();
            encode(&mut encoded, &pixels, 2).unwrap();
            // The decoder normally skips the combined Adler-32 checksum.
            let mut decoder = png::Decoder::new(io::Cursor::new(encoded));
            decoder.ignore_checksums(false);
            let mut reader = decoder.read_info().unwrap();
            let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut decoded).unwrap();
            assert_eq!((info.width, info.height), (w, h));
            assert_eq!(info.color_type, png::ColorType::Rgba);
            assert!(*pixels.as_raw() == decoded, "{w} × {h}");
            reader.finish().unwrap();
        }
    }

    #[test]
    fn short_write_does_not_report_success() {
        let pixels = RgbaImage::from_pixel(937, 457, Rgba([1, 2, 3, 255]));
        let mut bytes = [0u8; 100];
        assert!(encode(&mut bytes[..], &pixels, 2).is_err());
    }
}
