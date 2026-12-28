use super::*;
use egui::{Modifiers, RawInput};
use image::{Rgba, RgbaImage};
fn frame(ctx: &egui::Context, overlay: &mut Overlay, events: Vec<Event>) -> Option<Request> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 500.))),
        events,
        ..Default::default()
    };
    let mut result = None;
    let mut out = ctx.run_ui(input, |ui| {
        if let Some(action) = overlay.show(ui.ctx()) {
            result = Some(action);
        }
    });
    // Headless input tests do not have a GPU renderer to consume the texture queue.
    out.textures_delta.clear();
    result
}
fn pointer(pos: Pos2, pressed: bool, quick: bool) -> Event {
    Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers {
            command: quick,
            ..Modifiers::NONE
        },
    }
}
fn fixture() -> (egui::Context, Overlay) {
    let ctx = egui::Context::default();
    let frames =
        FrameSet::single(RgbaImage::from_pixel(800, 500, Rgba([40, 81, 91, 255]))).unwrap();
    let mut overlay = Overlay::new(&ctx, frames);
    frame(&ctx, &mut overlay, vec![]);
    (ctx, overlay)
}
#[test]
fn quick_copy_uses_the_frozen_crop_without_controls() {
    let (ctx, mut overlay) = fixture();
    let a = pos2(430., 280.);
    let b = pos2(110., 100.);
    assert_eq!(
        frame(
            &ctx,
            &mut overlay,
            vec![
                pointer(a, true, true),
                Event::PointerMoved(b),
                pointer(b, false, false)
            ]
        ),
        Some(Request::Copy)
    );
    let image = overlay.export().unwrap().pixels;
    assert_eq!(image.dimensions(), (320, 180));
    assert!(image.pixels().all(|p| p.0 == [40, 81, 91, 255]));
    assert_eq!(frame(&ctx, &mut overlay, vec![]), None);
}
#[test]
fn toolbar_annotate_undo_copy_then_cancel() {
    let (ctx, mut overlay) = fixture();
    frame(
        &ctx,
        &mut overlay,
        vec![
            pointer(pos2(100., 50.), true, false),
            pointer(pos2(420., 230.), false, false),
        ],
    );
    let pen = pos2(450., 103.);
    frame(
        &ctx,
        &mut overlay,
        vec![
            Event::PointerMoved(pen),
            pointer(pen, true, false),
            pointer(pen, false, false),
        ],
    );
    assert_eq!(overlay.tools.tool, Tool::Pen);
    let point = pos2(145., 80.);
    frame(
        &ctx,
        &mut overlay,
        vec![
            pointer(point, true, false),
            Event::PointerMoved(pos2(180., 80.)),
            pointer(pos2(195., 80.), false, false),
        ],
    );
    assert_ne!(
        overlay.export().unwrap().pixels.get_pixel(60, 30).0,
        [40, 81, 91, 255]
    );
    assert!(overlay.doc.undo());
    assert_eq!(
        overlay.export().unwrap().pixels.get_pixel(60, 30).0,
        [40, 81, 91, 255]
    );
    assert_eq!(
        frame(&ctx, &mut overlay, vec![Event::Copy]),
        Some(Request::Copy)
    );
    assert_eq!(
        frame(&ctx, &mut overlay, vec![Event::Cut]),
        Some(Request::Cancel)
    );
}
#[test]
fn scaled_coordinates_include_negative_origin() {
    let v = View::new(
        Rect::from_min_size(Pos2::ZERO, vec2(800., 600.)),
        Area::new(-800, -200, 800, 600),
    );
    assert_eq!(v.coords(pos2(400., 300.)), [0, 200]);
    assert_eq!(v.coords(pos2(0., 100.)), [-800, -200]);
    assert_eq!(v.coords(pos2(800., 500.)), [800, 600]);
}
