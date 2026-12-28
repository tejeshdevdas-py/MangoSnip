use crate::{CropPlan, Edit, FrameSet, Rect};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use image::{ImageEncoder, Rgba, RgbaImage, imageops};
use protocol::RenderedPng;
use std::sync::LazyLock;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};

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

pub fn flatten(frames: &FrameSet, crop: &CropPlan, edits: &[Edit]) -> RenderedCrop {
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
    // Imported images can have transparent pixels. Composite against the same
    // black as screen gaps before handing the opaque RGBA buffer to tiny-skia.
    for pixel in pixels.pixels_mut() {
        let alpha = pixel[3];
        if alpha != 255 {
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * u16::from(alpha) + 127) / 255) as u8;
            }
            pixel[3] = 255;
        }
    }
    for edit in edits {
        draw(&mut pixels, crop, edit);
    }
    RenderedCrop { pixels }
}

fn sample(n: u32, input: u32, output: u32) -> u32 {
    ((2 * n as u64 + 1) * input as u64 / (2 * output as u64)) as u32
}

fn draw(pixels: &mut RgbaImage, crop: &CropPlan, edit: &Edit) {
    let [sx, sy] = crop.scale.map(|s| s as f32);
    // Keep path coordinates near the origin even on a desktop with negative offsets.
    let local = |[x, y]: [i32; 2]| {
        [
            x.saturating_sub(crop.area.left) as f32,
            y.saturating_sub(crop.area.top) as f32,
        ]
    };
    let mut path = PathBuilder::new();
    let mut dot = None;
    let (color, width) = match edit {
        Edit::Pen {
            points,
            color,
            width,
        }
        | Edit::Brush {
            points,
            color,
            width,
        }
        | Edit::Marker {
            points,
            color,
            width,
        } => {
            let Some((&first, rest)) = points.split_first() else {
                return;
            };
            let [x, y] = local(first);
            path.move_to(x, y);
            if rest.iter().all(|p| *p == first) {
                dot = Some([x, y]);
            } else if matches!(edit, Edit::Brush { .. }) {
                // Round freehand turns by joining the midpoints of adjacent segments.
                for pair in rest.windows(2) {
                    let [x, y] = local(pair[0]);
                    let [u, v] = local(pair[1]);
                    path.quad_to(x, y, (x + u) / 2.0, (y + v) / 2.0);
                }
                let [x, y] = local(rest[rest.len() - 1]);
                path.line_to(x, y);
            } else {
                for &p in rest {
                    let [x, y] = local(p);
                    path.line_to(x, y);
                }
            }
            (*color, *width)
        }
        Edit::Line {
            from,
            to,
            color,
            width,
        }
        | Edit::Arrow {
            from,
            to,
            color,
            width,
        } => {
            let [x, y] = local(*from);
            let [u, v] = local(*to);
            path.move_to(x, y);
            path.line_to(u, v);
            let length = (u - x).hypot(v - y);
            if length == 0.0 {
                dot = Some([x, y]);
            } else if matches!(edit, Edit::Arrow { .. }) {
                let head = (width * 4.0).max(10.0).min(length * 0.55);
                let dx = (u - x) * head / length;
                let dy = (v - y) * head / length;
                path.move_to(u - dx - dy / 2.0, v - dy + dx / 2.0);
                path.line_to(u, v);
                path.line_to(u - dx + dy / 2.0, v - dy - dx / 2.0);
            }
            (*color, *width)
        }
        Edit::Rectangle { area, color, width } => {
            if !area.valid() {
                return;
            }
            let [x, y] = local([area.left, area.top]);
            let [u, v] = local([area.right, area.bottom]);
            path.move_to(x, y);
            path.line_to(u, y);
            path.line_to(u, v);
            path.line_to(x, v);
            path.close();
            (*color, *width)
        }
        Edit::Text {
            at,
            text,
            color,
            size,
        } => {
            let [x, y] = local(*at);
            let scale = PxScale {
                x: sx * size,
                y: sy * size,
            };
            return draw_text(pixels, [x * sx, y * sy], text, *color, scale);
        }
        Edit::Blur { area, radius } => {
            return blur(pixels, crop, *area, radius * sx.max(sy));
        }
    };
    if !width.is_finite() || width <= 0.0 {
        return;
    }
    let [w, h] = crop.size();
    let mut canvas = PixmapMut::from_bytes(pixels.as_mut(), w, h).expect("validated crop");
    let mut paint = Paint::default();
    let alpha = if matches!(edit, Edit::Marker { .. }) {
        96
    } else {
        255
    };
    paint.set_color_rgba8(color[0], color[1], color[2], alpha);
    let transform = Transform::from_scale(sx, sy);
    if let Some([x, y]) = dot {
        if let Some(circle) = PathBuilder::from_circle(x, y, width / 2.0) {
            canvas.fill_path(&circle, &paint, FillRule::Winding, transform, None);
        }
    } else if let Some(path) = path.finish() {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        canvas.stroke_path(&path, &paint, &stroke, transform, None);
    }
}

fn blur(pixels: &mut RgbaImage, crop: &CropPlan, area: Rect, radius: f32) {
    let Some(part) = area.intersection(crop.area) else {
        return;
    };
    let [left, top, right, bottom] = crop.project(part);
    if !radius.is_finite() || radius <= 0.0 || left == right || top == bottom {
        return;
    }
    // Never sample the raw frame, including at the kernel's edges.
    let region = imageops::crop_imm(pixels, left, top, right - left, bottom - top).to_image();
    let softened = imageops::fast_blur(&region, radius.min(256.0));
    imageops::replace(pixels, &softened, left.into(), top.into());
}

// Keep desktop and web independent of locally installed fonts.
static FONTS: LazyLock<[FontRef<'static>; 3]> = LazyLock::new(|| {
    use epaint_default_fonts::{HACK_REGULAR, NOTO_EMOJI_REGULAR, UBUNTU_LIGHT};
    [UBUNTU_LIGHT, HACK_REGULAR, NOTO_EMOJI_REGULAR]
        .map(|bytes| FontRef::try_from_slice(bytes).expect("bundled font"))
});

fn draw_text(
    pixels: &mut RgbaImage,
    [left, top]: [f32; 2],
    text: &str,
    color: [u8; 3],
    scale: PxScale,
) {
    // Bound the per-glyph raster allocation independently of the visible crop.
    if !(0.0 < scale.x && scale.x <= 2048.0 && 0.0 < scale.y && scale.y <= 2048.0) {
        return;
    }
    let primary = FONTS[0].as_scaled(scale);
    let mut y = top + primary.ascent();
    for line in text.lines() {
        if y - primary.ascent() >= pixels.height() as f32 {
            break;
        }
        let mut x = left;
        let mut last = None;
        for ch in line.chars() {
            if x > pixels.width() as f32 + scale.x {
                break;
            }
            let index = FONTS
                .iter()
                .position(|f| f.glyph_id(ch).0 != 0)
                .unwrap_or(0);
            let font = FONTS[index].as_scaled(scale);
            let id = font.glyph_id(ch);
            if let Some((prev_font, prev)) = last
                && index == prev_font
            {
                x += font.kern(prev, id);
            }
            let glyph = id.with_scale_and_position(scale, point(x, y));
            last = Some((index, id));
            x += font.h_advance(id);
            let Some(outline) = font.outline_glyph(glyph) else {
                continue;
            };
            let bounds = outline.px_bounds();
            if bounds.max.x <= 0.0 || bounds.max.y <= 0.0 {
                continue;
            }
            outline.draw(|dx, dy, coverage| {
                let x = bounds.min.x as i32 + dx as i32;
                let y = bounds.min.y as i32 + dy as i32;
                if let Some(dst) = pixels.get_pixel_mut_checked(x as u32, y as u32) {
                    for (dst, src) in dst.0.iter_mut().zip(color) {
                        *dst = (f32::from(*dst) * (1.0 - coverage) + f32::from(src) * coverage)
                            .round() as u8;
                    }
                }
            });
        }
        y += primary.height() + primary.line_gap();
    }
}
