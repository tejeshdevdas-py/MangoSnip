use crate::Rect;
use ab_glyph::{Font, FontArc, FontVec, Glyph, GlyphId, PxScale, ScaleFont, point};
use image::{Rgba, RgbaImage};
use std::sync::LazyLock;

static BUNDLED: LazyLock<[FontArc; 3]> = LazyLock::new(|| {
    use epaint_default_fonts::{HACK_REGULAR, NOTO_EMOJI_REGULAR, UBUNTU_LIGHT};
    [UBUNTU_LIGHT, HACK_REGULAR, NOTO_EMOJI_REGULAR]
        .map(|bytes| FontArc::try_from_slice(bytes).expect("bundled font"))
});

/// A mark owns its face so changing fonts or exporting never reopens a font file.
#[derive(Clone, Debug)]
pub struct TextFont {
    name: String,
    face: FontArc,
    index: u32,
}

impl PartialEq for TextFont {
    fn eq(&self, other: &Self) -> bool {
        if self.index != other.index || self.name != other.name {
            return false;
        }
        let (a, b) = (self.face.font_data(), other.face.font_data());
        std::ptr::eq(a, b) || a == b
    }
}

impl Default for TextFont {
    fn default() -> Self {
        Self {
            name: "Ubuntu Light".into(),
            face: BUNDLED[0].clone(),
            index: 0,
        }
    }
}

impl TextFont {
    pub fn monospace() -> Self {
        Self {
            name: "Hack".into(),
            face: BUNDLED[1].clone(),
            index: 0,
        }
    }

    pub fn from_bytes(name: String, data: Vec<u8>, index: u32) -> Option<Self> {
        let face = FontVec::try_from_vec_and_index(data, index).ok()?;
        if face.height_unscaled() <= 0.0 {
            return None;
        }
        Some(Self {
            name,
            face: face.into(),
            index,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The advance width and line height of a label, in desktop units.
    pub fn measure(&self, text: &str, size: f32) -> [f32; 2] {
        self.layout(text, size.into(), [f32::INFINITY; 2], |_, _| {})
    }

    pub fn preview(
        &self,
        text: &str,
        size: f32,
        color: [u8; 3],
        [r, g, b]: [u8; 3],
        [width, height]: [u32; 2],
    ) -> RgbaImage {
        let mut pixels = RgbaImage::from_pixel(width, height, Rgba([r, g, b, 255]));
        let _ = self.draw(&mut pixels, [0.0; 2], text, color, size.into());
        pixels
    }

    fn glyph(&self, ch: char) -> (&FontArc, GlyphId) {
        for face in std::iter::once(&self.face).chain(BUNDLED.iter()) {
            let id = face.glyph_id(ch);
            if id.0 != 0 {
                return (face, id);
            }
        }
        (&self.face, GlyphId(0))
    }

    fn layout(
        &self,
        text: &str,
        scale: PxScale,
        [right, bottom]: [f32; 2],
        mut visit: impl FnMut(&FontArc, Glyph),
    ) -> [f32; 2] {
        if !(0.0 < scale.x && scale.x <= 2048.0 && 0.0 < scale.y && scale.y <= 2048.0) {
            return [0.0; 2];
        }
        let primary = self.face.as_scaled(scale);
        let mut y = 0.0;
        let mut width = 0.0_f32;
        let mut height = 0.0;
        for line in text.lines() {
            if y >= bottom {
                break;
            }
            let mut x = 0.0;
            let mut last: Option<(&FontArc, GlyphId)> = None;
            for ch in line.chars() {
                if x > right + scale.x {
                    break;
                }
                let (face, id) = self.glyph(ch);
                let font = face.as_scaled(scale);
                if let Some((prev_face, prev)) = last
                    && std::ptr::eq(face, prev_face)
                {
                    x += font.kern(prev, id);
                }
                visit(
                    face,
                    id.with_scale_and_position(scale, point(x, y + primary.ascent())),
                );
                last = Some((face, id));
                x += font.h_advance(id);
            }
            width = width.max(x);
            height = y + primary.height();
            y = height + primary.line_gap();
        }
        [width, height]
    }

    pub(crate) fn draw(
        &self,
        pixels: &mut RgbaImage,
        [left, top]: [f32; 2],
        text: &str,
        color: [u8; 3],
        scale: PxScale,
    ) -> Option<Rect> {
        let width = pixels.width() as f32;
        let height = pixels.height() as f32;
        let mut changed: Option<Rect> = None;
        self.layout(
            text,
            scale,
            [width - left, height - top],
            |face, mut glyph| {
                glyph.position += point(left, top);
                let Some(outline) = face.outline_glyph(glyph) else {
                    return;
                };
                let bounds = outline.px_bounds();
                // The rasterizer allocates a buffer for the entire outline before clipping.
                if bounds.max.x <= 0.0
                    || bounds.max.y <= 0.0
                    || bounds.min.x >= width
                    || bounds.min.y >= height
                    || bounds.width() * bounds.height() > 4096.0 * 4096.0
                {
                    return;
                }
                let area = Rect::new(
                    bounds.min.x.max(0.) as i32,
                    bounds.min.y.max(0.) as i32,
                    bounds.max.x.min(width) as i32,
                    bounds.max.y.min(height) as i32,
                );
                changed = Some(changed.map_or(area, |r| r.union(area)));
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
            },
        );
        changed
    }
}
