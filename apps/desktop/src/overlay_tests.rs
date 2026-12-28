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
fn shortcut(key: Key, shift: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            command: true,
            shift,
            ..Modifiers::NONE
        },
    }
}
fn selected() -> (egui::Context, Overlay) {
    let (ctx, mut overlay) = fixture();
    frame(
        &ctx,
        &mut overlay,
        vec![
            pointer(pos2(100., 50.), true, false),
            Event::PointerMoved(pos2(420., 230.)),
            pointer(pos2(420., 230.), false, false),
        ],
    );
    (ctx, overlay)
}
#[test]
fn outputs_wait_for_the_blur_to_be_committed() {
    let (ctx, mut overlay) = selected();
    overlay.doc.apply(editor::Edit::Line {
        from: [125, 100],
        to: [210, 100],
        color: [255, 0, 0],
        width: 3.,
    });
    let before = *overlay.export().unwrap().pixels.get_pixel(60, 50);
    overlay.tools.tool = Tool::Blur;
    let end = pos2(200., 125.);
    frame(
        &ctx,
        &mut overlay,
        vec![
            pointer(pos2(140., 75.), true, false),
            Event::PointerMoved(end),
        ],
    );
    for event in [
        Event::Copy,
        shortcut(Key::C, false),
        shortcut(Key::S, false),
        shortcut(Key::S, true),
        shortcut(Key::P, false),
    ] {
        assert_eq!(frame(&ctx, &mut overlay, vec![event]), None);
    }
    assert_eq!(
        frame(
            &ctx,
            &mut overlay,
            vec![pointer(end, false, false), Event::Copy]
        ),
        Some(Request::Copy)
    );
    assert_ne!(*overlay.export().unwrap().pixels.get_pixel(60, 50), before);
}
#[test]
fn unfinished_selection_does_not_export_or_lose_the_release() {
    let (ctx, mut overlay) = fixture();
    let end = pos2(300., 200.);
    assert_eq!(
        frame(
            &ctx,
            &mut overlay,
            vec![
                shortcut(Key::P, false),
                shortcut(Key::S, true),
                pointer(pos2(100., 100.), true, false),
                Event::PointerMoved(pos2(200., 150.)),
                Event::Copy,
                shortcut(Key::Z, false),
                pointer(end, false, false),
            ],
        ),
        None
    );
    assert!(!overlay.selection.dragging());
    assert_eq!(overlay.export().unwrap().pixels.dimensions(), (200, 100));
}
#[test]
fn toolbar_commands_follow_press_position_even_if_the_pointer_moves_in_one_frame() {
    let (ctx, mut overlay) = selected();
    overlay.tools.tool = Tool::Pen;
    let copy = pos2(367., 260.);
    let cancel = pos2(399., 260.);
    assert_eq!(
        frame(
            &ctx,
            &mut overlay,
            vec![
                pointer(pos2(145., 80.), true, false),
                Event::PointerMoved(copy),
                pointer(copy, false, false),
            ],
        ),
        None
    );
    assert_eq!(overlay.doc.edits().len(), 1);
    assert_eq!(
        frame(
            &ctx,
            &mut overlay,
            vec![pointer(copy, true, false), Event::PointerMoved(cancel)],
        ),
        Some(Request::Copy)
    );
}
#[test]
fn a_double_click_toggles_the_selection_once_when_clicks_are_batched() {
    let (ctx, mut overlay) = selected();
    let original = overlay.selection.area();
    let at = pos2(180., 110.);
    frame(
        &ctx,
        &mut overlay,
        vec![
            pointer(at, true, false),
            pointer(at, false, false),
            pointer(at, true, false),
            pointer(at, false, false),
        ],
    );
    assert_eq!(overlay.selection.area(), Some(overlay.frames.bounds()));
    frame(&ctx, &mut overlay, vec![shortcut(Key::A, false)]);
    assert_eq!(overlay.selection.area(), original);
}
#[test]
fn double_clicking_empty_background_does_not_select_the_entire_display() {
    let (ctx, mut overlay) = fixture();
    let at = pos2(180., 110.);
    for _ in 0..2 {
        frame(
            &ctx,
            &mut overlay,
            vec![pointer(at, true, false), pointer(at, false, false)],
        );
    }
    assert_eq!(overlay.selection.area(), None);
    assert_eq!(frame(&ctx, &mut overlay, vec![Event::Copy]), None);
}
#[test]
fn starting_text_input_takes_priority_over_copy_in_the_same_frame() {
    let (ctx, mut overlay) = selected();
    overlay.tools.tool = Tool::Text;
    assert_eq!(
        frame(
            &ctx,
            &mut overlay,
            vec![pointer(pos2(145., 80.), true, false), Event::Copy],
        ),
        None
    );
    assert!(overlay.tools.text.is_some());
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
