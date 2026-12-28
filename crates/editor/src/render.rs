use crate::{CropPlan, Edit, FrameSet, Rect};
use ab_glyph::PxScale;
use image::{ImageEncoder, Rgba, RgbaImage, imageops};
use protocol::RenderedPng;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};

pub struct RenderedCrop {
    pub pixels: RgbaImage,
}
impl RenderedCrop {
    /// Append an annotation using the same crop plan that produced these pixels.
    /// Returns the affected rectangle in output pixels, relative to the crop.
    pub fn apply_edit(&mut self, crop: &CropPlan, edit: &Edit) -> Option<Rect> {
        let [width, height] = crop.size();
        assert_eq!(self.pixels.dimensions(), (width, height));
        draw(&mut self.pixels, crop, edit)
    }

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
    let black = || RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 255]));
    let mut pixels = None;
    let mut opaque = true;
    for frame in frames.frames() {
        let bounds = frame.bounds();
        let Some(part) = bounds.intersection(crop.area) else {
            continue;
        };
        let [left, top, right, bottom] = crop.project(part);
        if right == left || bottom == top {
            continue;
        }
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
        opaque &= frame.known_opaque(part);
        let row = |iy: u32| {
            let start = (iy * source.width() + x0) as usize * 4;
            &source.as_raw()[start..start + (x1 - x0) as usize * 4]
        };
        // The usual single-display crop overwrites every byte. Build it by
        // copying only the selected spans, without first filling a black image.
        if pixels.is_none() && part == crop.area && [x1 - x0, y1 - y0] == [width, height] {
            let len = width as usize * height as usize * 4;
            let data = if width == source.width() {
                let start = (y0 * width) as usize * 4;
                source.as_raw()[start..start + len].to_vec()
            } else {
                let mut data = Vec::with_capacity(len);
                for iy in y0..y1 {
                    data.extend_from_slice(row(iy));
                }
                data
            };
            pixels = Some(RgbaImage::from_raw(width, height, data).expect("native crop size"));
            continue;
        }

        let output = pixels.get_or_insert_with(black).as_mut();
        let span = right - left;
        let stride = width as usize * 4;
        // On mixed-DPI displays reuse the horizontal sampling map for every
        // row. Limit it to 32 KiB even for very wide panoramas.
        let scaled = span != x1 - x0;
        let block = if scaled { 8192 } else { span };
        let mut columns = Vec::new();
        for start in (0..span).step_by(block as usize) {
            let end = (start + block).min(span);
            let bytes = (end - start) as usize * 4;
            if scaled {
                columns.clear();
                columns.extend((start..end).map(|x| sample(x, x1 - x0, span)));
            }
            let mut previous = None;
            for y in top..bottom {
                let iy = y0 + sample(y - top, y1 - y0, bottom - top);
                let base = (y * width + left + start) as usize * 4;
                if previous == Some(iy) {
                    output.copy_within(base - stride..base - stride + bytes, base);
                } else if scaled {
                    let src = row(iy).as_chunks::<4>().0;
                    let dest = output[base..base + bytes].as_chunks_mut::<4>().0;
                    for (dst, &ix) in dest.iter_mut().zip(&columns) {
                        *dst = src[ix as usize];
                    }
                } else {
                    output[base..base + bytes].copy_from_slice(row(iy));
                }
                previous = Some(iy);
            }
        }
    }
    let mut pixels = pixels.unwrap_or_else(black);
    // Imported images can have transparent pixels. Composite against the same
    // black as screen gaps before handing the opaque RGBA buffer to tiny-skia.
    if !opaque {
        for pixel in pixels.pixels_mut() {
            let alpha = pixel[3];
            if alpha != 255 {
                for channel in &mut pixel.0[..3] {
                    *channel = ((u16::from(*channel) * u16::from(alpha) + 127) / 255) as u8;
                }
                pixel[3] = 255;
            }
        }
    }
    let mut rendered = RenderedCrop { pixels };
    for edit in edits {
        let _ = rendered.apply_edit(crop, edit);
    }
    rendered
}

fn sample(n: u32, input: u32, output: u32) -> u32 {
    ((2 * n as u64 + 1) * input as u64 / (2 * output as u64)) as u32
}

fn draw(pixels: &mut RgbaImage, crop: &CropPlan, edit: &Edit) -> Option<Rect> {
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
            let (&first, rest) = points.split_first()?;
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
                return None;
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
            font,
        } => {
            let [x, y] = local(*at);
            let scale = PxScale {
                x: sx * size,
                y: sy * size,
            };
            return font.draw(pixels, [x * sx, y * sy], text, *color, scale);
        }
        Edit::Blur { area, radius } => {
            return blur(pixels, crop, *area, radius * sx.max(sy));
        }
    };
    if !width.is_finite() || width <= 0.0 {
        return None;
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
    let (bounds, pad) = if let Some([x, y]) = dot {
        let circle = PathBuilder::from_circle(x, y, width / 2.0)?;
        canvas.fill_path(&circle, &paint, FillRule::Winding, transform, None);
        (circle.bounds(), 0.)
    } else {
        let path = path.finish()?;
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        canvas.stroke_path(&path, &paint, &stroke, transform, None);
        (path.bounds(), width / 2.)
    };
    // Include round caps, joins and the antialias fringe in the texture update.
    Rect::new(
        ((bounds.left() - pad) * sx - 2.).floor() as i32,
        ((bounds.top() - pad) * sy - 2.).floor() as i32,
        ((bounds.right() + pad) * sx + 2.).ceil() as i32,
        ((bounds.bottom() + pad) * sy + 2.).ceil() as i32,
    )
    .intersection(Rect::new(0, 0, w as i32, h as i32))
}

fn blur(pixels: &mut RgbaImage, crop: &CropPlan, area: Rect, radius: f32) -> Option<Rect> {
    let part = area.intersection(crop.area)?;
    let [left, top, right, bottom] = crop.project(part);
    if !radius.is_finite() || radius <= 0.0 || left == right || top == bottom {
        return None;
    }
    // Never sample the raw frame, including at the kernel's edges.
    let region = imageops::crop_imm(pixels, left, top, right - left, bottom - top).to_image();
    let softened = imageops::fast_blur(&region, radius.min(256.0));
    imageops::replace(pixels, &softened, left.into(), top.into());
    Some(Rect::new(
        left as i32,
        top as i32,
        right as i32,
        bottom as i32,
    ))
}
