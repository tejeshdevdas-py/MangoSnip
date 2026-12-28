use editor::{CropPlan, Document, FrameSet, Rect, RenderedCrop, Revision, flatten, plan_crop};
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions};
use image::RgbaImage;
use std::sync::Arc;

pub(super) fn texture(ctx: &egui::Context, p: &RgbaImage, opaque: bool) -> TextureHandle {
    let max = ctx.input(|i| i.max_texture_side) as u32;
    let factor = (max as f64 / p.width().max(p.height()) as f64).min(1.);
    let size = [p.width(), p.height()].map(|n| ((n as f64 * factor) as usize).max(1));
    let area = Rect::new(0, 0, size[0] as i32, size[1] as i32);
    let image = texture_region(p, size, area, opaque);
    ctx.load_texture("frozen", image, TextureOptions::NEAREST)
}

pub(super) struct Preview {
    plan: CropPlan,
    revision: Revision,
    image: Option<Arc<RenderedCrop>>,
    texture: TextureHandle,
}

impl Preview {
    pub fn render(
        ctx: &egui::Context,
        frames: &FrameSet,
        doc: &Document,
        area: Rect,
    ) -> Option<Self> {
        let plan = plan_crop(frames, area).ok()?;
        let crop = flatten(frames, &plan, doc.edits());
        let texture = texture(ctx, &crop.pixels, true);
        // Bound extra memory even for very large imports and multiple displays.
        let keep = crop.pixels.as_raw().len() <= 64 * 1024 * 1024;
        Some(Self {
            plan,
            revision: doc.revision(),
            image: keep.then(|| Arc::new(crop)),
            texture,
        })
    }

    pub fn export(&self, doc: &Document, area: Rect) -> Option<Arc<RenderedCrop>> {
        if self.plan.area() == area && self.revision == doc.revision() {
            self.image.clone()
        } else {
            None
        }
    }

    pub fn id(&self) -> egui::TextureId {
        self.texture.id()
    }

    pub fn update(&mut self, doc: &Document, area: Rect) -> bool {
        if self.plan.area() != area {
            return false;
        }
        let Some(edits) = doc.appended_since(self.revision) else {
            return false;
        };
        if edits.is_empty() {
            return true;
        }
        // A canceled share may still be encoding its image. Never modify it.
        let Some(crop) = self.image.as_mut().and_then(Arc::get_mut) else {
            return false;
        };
        let damage = edits
            .iter()
            .filter_map(|edit| crop.apply_edit(&self.plan, edit))
            .reduce(Rect::union);
        if let Some(r) = damage {
            let size = self.texture.resolution();
            let r = texture_bounds(r, self.plan.size(), size);
            let at = [r.left as usize, r.top as usize];
            self.texture.set_partial(
                at,
                texture_region(&crop.pixels, size, r, true),
                TextureOptions::NEAREST,
            );
        }
        self.revision = doc.revision();
        true
    }
}

fn texture_region(image: &RgbaImage, size: [usize; 2], area: Rect, opaque: bool) -> ColorImage {
    let source = [image.width() as usize, image.height() as usize];
    let [w, h] = [area.width() as usize, area.height() as usize];
    let bytes = image.as_raw();
    if size == source && [w, h] == size {
        return if opaque {
            ColorImage::from_rgba_premultiplied(size, bytes)
        } else {
            ColorImage::from_rgba_unmultiplied(size, bytes)
        };
    }

    // Sample at the same pixel centers as imageops::resize(Nearest). Always
    // use global texture coordinates so patches line up with the initial upload.
    let scale = [
        source[0] as f32 / size[0] as f32,
        source[1] as f32 / size[1] as f32,
    ];
    let sample =
        |i: i32, axis: usize| (((i as f32 + 0.5) * scale[axis]) as usize).min(source[axis] - 1);
    let columns: Vec<_> = (area.left..area.right).map(|x| sample(x, 0)).collect();
    let mut pixels = Vec::with_capacity(w * h);
    for y in area.top..area.bottom {
        let start = sample(y, 1) * source[0] * 4;
        let row = bytes[start..start + source[0] * 4].as_chunks::<4>().0;
        pixels.extend(columns.iter().map(|&x| {
            let [r, g, b, a] = row[x];
            if opaque {
                Color32::from_rgba_premultiplied(r, g, b, a)
            } else {
                Color32::from_rgba_unmultiplied(r, g, b, a)
            }
        }));
    }
    ColorImage::new([w, h], pixels)
}

fn texture_bounds(r: Rect, source: [u32; 2], target: [usize; 2]) -> Rect {
    if source.map(|v| v as usize) == target {
        return r;
    }
    let scale = |p: i32, axis: usize| p as f64 * target[axis] as f64 / source[axis] as f64;
    // Expand by a texel at rounded boundaries for fractional scale factors.
    Rect::new(
        (scale(r.left, 0).floor() as i32 - 1).max(0),
        (scale(r.top, 1).floor() as i32 - 1).max(0),
        (scale(r.right, 0).ceil() as i32 + 1).min(target[0] as i32),
        (scale(r.bottom, 1).ceil() as i32 + 1).min(target[1] as i32),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor::{Edit, TextFont};
    use image::{Rgba, imageops};

    fn test_frame(width: u32) -> FrameSet {
        FrameSet::single(RgbaImage::from_fn(width, 96, |x, y| {
            Rgba([x as u8, y as u8, (x ^ y) as u8, (x + y) as u8])
        }))
        .unwrap()
    }

    fn arrow() -> Edit {
        Edit::Arrow {
            from: [21, 24],
            to: [73, 84],
            color: [255, 78, 88],
            width: 4.,
        }
    }

    fn blur() -> Edit {
        Edit::Blur {
            area: Rect::new(32, 7, 92, 55),
            radius: 8.,
        }
    }

    #[test]
    fn texture_patches_match_fresh_render_at_native_and_reduced_sizes() {
        for width in [307, 2357] {
            let ctx = egui::Context::default();
            let frames = test_frame(width);
            let area = frames.bounds();
            let mut doc = Document::default();
            doc.apply(blur());
            let mut preview = Preview::render(&ctx, &frames, &doc, area).unwrap();
            let id = preview.id();
            let take = || {
                let mut updates = ctx.tex_manager().write().take_delta();
                let patches = updates.set.remove(&id);
                updates.clear();
                patches.unwrap().pop().unwrap()
            };
            let egui::ImageData::Color(initial) = take().image;
            let mut actual = (*initial).clone();
            let [w, h] = actual.resolution();
            for edit in [
                arrow(),
                Edit::Marker {
                    points: vec![[1, 8], [12, 87]],
                    width: 15.,
                    color: [50, 222, 2],
                },
                Edit::Text {
                    at: [width as i32 - 60, 72],
                    text: "Agj".into(),
                    size: 36.,
                    font: TextFont::default(),
                    color: [0, 0, 180],
                },
                blur(),
            ] {
                doc.apply(edit);
                assert!(preview.update(&doc, area));
                let delta = take();
                let [left, top] = delta.pos.expect("incremental texture patch");
                let egui::ImageData::Color(patch) = delta.image;
                assert!(patch.width() < w);
                for y in 0..patch.height() {
                    for x in 0..patch.width() {
                        actual[(left + x, top + y)] = patch[(x, y)];
                    }
                }
                let fresh = flatten(&frames, &preview.plan, doc.edits());
                assert!(fresh.pixels == preview.export(&doc, area).unwrap().pixels);
                let reference = imageops::resize(
                    &fresh.pixels,
                    w as u32,
                    h as u32,
                    imageops::FilterType::Nearest,
                );
                let expected = ColorImage::from_rgba_unmultiplied([w, h], reference.as_raw());
                assert!(actual.pixels() == expected.pixels());
            }
        }
    }

    #[test]
    fn history_selection_and_shared_crops_cannot_reuse_stale_pixels() {
        let ctx = egui::Context::default();
        let frames = test_frame(320);
        let area = frames.bounds();
        let mut doc = Document::default();
        doc.apply(arrow());
        let mut preview = Preview::render(&ctx, &frames, &doc, area).unwrap();
        let shared = preview.export(&doc, area).unwrap();
        assert!(Arc::ptr_eq(&shared, &preview.export(&doc, area).unwrap()));
        assert!(preview.export(&doc, Rect::new(1, 0, 320, 96)).is_none());
        doc.apply(blur());
        assert!(preview.export(&doc, area).is_none());
        assert!(!preview.update(&doc, area));
        assert!(shared.pixels == flatten(&frames, &preview.plan, &[arrow()]).pixels);
        drop(shared);
        assert!(preview.update(&doc, area));
        assert!(doc.undo());
        doc.apply(arrow());
        assert!(preview.export(&doc, area).is_none());
        assert!(!preview.update(&doc, area));
        let mut next = Preview::render(&ctx, &frames, &doc, area).unwrap();
        assert!(doc.replace(0, blur()));
        assert!(!next.update(&doc, area));
        assert!(next.export(&doc, area).is_none());
    }
}
