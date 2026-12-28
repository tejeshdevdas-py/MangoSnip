use crate::{CropPlan, FrameSet};
use image::{ImageEncoder, Rgba, RgbaImage};
use protocol::RenderedPng;
pub struct RenderedCrop {
    pub pixels: RgbaImage,
}
impl RenderedCrop {
    pub fn png(&self) -> Result<RenderedPng, image::ImageError> {
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes).write_image(
            self.pixels.as_raw(),
            self.pixels.width(),
            self.pixels.height(),
            image::ExtendedColorType::Rgba8,
        )?;
        Ok(RenderedPng::from_encoded(bytes))
    }
}
pub enum Edit {}
pub fn flatten(frames: &FrameSet, crop: &CropPlan, _edits: &[Edit]) -> RenderedCrop {
    let [width, height] = crop.size();
    let mut pixels = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 255]));
    for frame in frames.frames() {
        let bounds = frame.bounds();
        let Some(part) = bounds.intersection(crop.area) else {
            continue;
        };
        let [left, top, right, bottom] = crop.project(part);
        let source = frame.pixels();
        let [sx, sy] = frame.scale();
        // Round shared boundaries only once. Clamp source sampling to the selected rectangle.
        let x0 = (((part.left - bounds.left) as f64 * sx).round() as u32).min(source.width() - 1);
        let y0 = (((part.top - bounds.top) as f64 * sy).round() as u32).min(source.height() - 1);
        let x1 = (((part.right - bounds.left) as f64 * sx).round() as u32)
            .max(x0 + 1)
            .min(source.width());
        let y1 = (((part.bottom - bounds.top) as f64 * sy).round() as u32)
            .max(y0 + 1)
            .min(source.height());
        for y in top..bottom {
            let iy = y0 + sample(y - top, y1 - y0, bottom - top);
            if right - left == x1 - x0 {
                let base = ((y * width + left) as usize) * 4;
                let start = ((iy * source.width() + x0) as usize) * 4;
                let n = ((right - left) as usize) * 4;
                pixels.as_mut()[base..base + n].copy_from_slice(&source.as_raw()[start..start + n]);
            } else {
                for x in left..right {
                    let ix = x0 + sample(x - left, x1 - x0, right - left);
                    pixels.put_pixel(x, y, *source.get_pixel(ix, iy));
                }
            }
        }
    }
    RenderedCrop { pixels }
}
fn sample(n: u32, input: u32, output: u32) -> u32 {
    ((2 * n as u64 + 1) * input as u64 / (2 * output as u64)) as u32
}
