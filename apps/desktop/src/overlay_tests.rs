use super::*;
use egui::{Modifiers, RawInput};
use image::{Rgba, RgbaImage};
#[path = "editing_latency.rs"]
mod timing;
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
fn escape(pressed: bool) -> Event {
    Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn escape_steps_back_through_marks_then_selection_then_capture() {
    let (ctx, mut overlay) = selected();
    let crop = overlay.selection.area();
    overlay.tools.tool = Tool::Line;
    let background = overlay.export().unwrap();
    for y in [90., 130.] {
        frame(
            &ctx,
            &mut overlay,
            vec![
                pointer(pos2(150., y), true, false),
                pointer(pos2(290., y), false, false),
            ],
        );
    }
    frame(&ctx, &mut overlay, vec![]);
    let both = overlay.export().unwrap();
    assert_eq!(frame(&ctx, &mut overlay, vec![escape(true)]), None);
    let one = overlay.export().unwrap();
    assert_eq!(overlay.selection.area(), crop);
    assert_eq!(overlay.doc.edits().len(), 1);
    assert_ne!(
        one.pixels.get_pixel(90, 40),
        background.pixels.get_pixel(90, 40)
    );
    assert_eq!(
        one.pixels.get_pixel(90, 80),
        background.pixels.get_pixel(90, 80)
    );
    // Holding Escape must not walk through the entire history.
    assert_eq!(
        frame(&ctx, &mut overlay, vec![escape(true), escape(false)]),
        None
    );
    assert_eq!(overlay.doc.edits().len(), 1);
    frame(&ctx, &mut overlay, vec![shortcut(Key::Z, true)]);
    assert!(overlay.export().unwrap().pixels == both.pixels);
    for remaining in [1, 0] {
        assert_eq!(
            frame(&ctx, &mut overlay, vec![escape(true), escape(false)]),
            None
        );
        assert_eq!(overlay.doc.edits().len(), remaining);
        assert_eq!(overlay.selection.area(), crop);
    }
    assert!(overlay.export().unwrap().pixels == background.pixels);
    assert_eq!(
        frame(&ctx, &mut overlay, vec![escape(true), escape(false)]),
        None
    );
    assert_eq!(overlay.selection.area(), None);
    assert_eq!(
        frame(&ctx, &mut overlay, vec![escape(true)]),
        Some(Request::Cancel)
    );
}

#[test]
fn escape_abandons_a_live_stroke_before_undoing_prior_marks() {
    let (ctx, mut overlay) = selected();
    overlay.tools.tool = Tool::Brush;
    let a = pos2(170., 100.);
    let b = pos2(260., 130.);
    frame(
        &ctx,
        &mut overlay,
        vec![pointer(a, true, false), pointer(b, false, false)],
    );
    let before = overlay.export().unwrap();
    frame(
        &ctx,
        &mut overlay,
        vec![pointer(b, true, false), Event::PointerMoved(a)],
    );
    assert!(overlay.dragging());
    assert_eq!(frame(&ctx, &mut overlay, vec![escape(true)]), None);
    assert!(!overlay.dragging());
    assert_eq!(
        frame(&ctx, &mut overlay, vec![pointer(a, false, false)]),
        None
    );
    assert_eq!(overlay.doc.edits().len(), 1);
    assert!(overlay.export().unwrap().pixels == before.pixels);
    assert_eq!(
        frame(&ctx, &mut overlay, vec![Event::Cut]),
        Some(Request::Cancel)
    );
}
fn shift_release(pos: Pos2) -> Event {
    Event::PointerButton {
        pos,
        pressed: false,
        button: PointerButton::Primary,
        modifiers: Modifiers::SHIFT,
    }
}

#[test]
fn shift_snaps_each_stroke_to_the_nearest_axis_in_the_export() {
    for tool in [
        Tool::Line,
        Tool::Arrow,
        Tool::Pen,
        Tool::Brush,
        Tool::Marker,
    ] {
        for (end, midpoint) in [(pos2(140., 190.), (105, 110)), (pos2(250., 70.), (170, 65))] {
            let (ctx, mut overlay) = selected();
            overlay.tools.tool = tool;
            frame(
                &ctx,
                &mut overlay,
                vec![
                    pointer(pos2(270., 160.), true, false),
                    Event::PointerMoved(pos2(235., 80.)),
                    Event::PointerMoved(end),
                ],
            );
            let preview = overlay.tools.stroke(true).unwrap();
            frame(&ctx, &mut overlay, vec![shift_release(end)]);
            assert_eq!(overlay.doc.edits(), &[preview]);
            let pixels = &overlay.export().unwrap().pixels;
            let background = [40, 81, 91, 255];
            assert_ne!(pixels.get_pixel(midpoint.0, midpoint.1).0, background);
            assert_eq!(pixels.get_pixel(135, 30).0, background);
            assert_eq!(
                pixels.get_pixel(end.x as u32 - 100, end.y as u32 - 50).0,
                background
            );
        }
    }
}

#[test]
fn shift_alone_changes_the_live_brush_preview_and_releasing_it_restores_the_path() {
    let (ctx, mut overlay) = selected();
    overlay.tools.tool = Tool::Brush;
    let start = pos2(180., 90.);
    let bend = pos2(220., 180.);
    let end = pos2(340., 120.);
    frame(
        &ctx,
        &mut overlay,
        vec![
            pointer(start, true, false),
            Event::PointerMoved(bend),
            Event::PointerMoved(end),
        ],
    );
    let mut preview = |modifiers| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 500.))),
            events: vec![Event::ModifiersChanged(modifiers)],
            ..Default::default()
        };
        ctx.run_ui(input, |ui| {
            overlay.show(ui.ctx());
        })
        .shapes
        .into_iter()
        .find_map(|s| match s.shape {
            egui::Shape::Path(path) if path.points.first() == Some(&start) => Some(path.points),
            _ => None,
        })
        .unwrap()
    };
    assert_eq!(preview(Modifiers::NONE), [start, bend, end]);
    assert_eq!(preview(Modifiers::SHIFT), [start, pos2(end.x, start.y)]);
    assert_eq!(preview(Modifiers::NONE), [start, bend, end]);
    frame(&ctx, &mut overlay, vec![pointer(end, false, false)]);
    let [editor::Edit::Brush { points, .. }] = overlay.doc.edits() else {
        panic!("expected one brush stroke");
    };
    assert!(points.contains(&[220, 180]));
}

#[test]
fn shift_keeps_rectangles_and_blur_squares_anchored_at_the_drag_start() {
    for tool in [Tool::Box, Tool::Blur] {
        let (ctx, mut overlay) = selected();
        overlay.tools.tool = tool;
        frame(
            &ctx,
            &mut overlay,
            vec![
                pointer(pos2(300., 180.), true, false),
                shift_release(pos2(130., 80.)),
            ],
        );
        let area = match overlay.doc.edits() {
            [editor::Edit::Rectangle { area, .. } | editor::Edit::Blur { area, .. }] => *area,
            _ => panic!("expected one square"),
        };
        assert_eq!(area, Area::new(200, 80, 300, 180));
    }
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
        shortcut(Key::D, false),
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
fn share_shortcut_and_button_only_request_a_completed_crop() {
    let (ctx, mut overlay) = fixture();
    assert_eq!(
        frame(&ctx, &mut overlay, vec![shortcut(Key::D, false)]),
        None
    );
    let (ctx, mut overlay) = selected();
    assert_eq!(
        frame(&ctx, &mut overlay, vec![shortcut(Key::D, false)]),
        Some(Request::Share)
    );
    let share = pos2(303., 260.);
    assert_eq!(
        frame(&ctx, &mut overlay, vec![pointer(share, true, false)]),
        Some(Request::Share)
    );
    assert_eq!(overlay.export().unwrap().pixels.dimensions(), (320, 180));
}

use crate::share::{Outcome, Panel};
fn share_frame(
    ctx: &egui::Context,
    panel: &mut Panel,
    overlay: &mut Overlay,
    events: Vec<Event>,
) -> (Option<Outcome>, std::collections::HashMap<String, Pos2>) {
    let mut outcome = None;
    let out = ctx.run_ui(
        RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 500.))),
            ..Default::default()
        },
        |ui| {
            if outcome.is_none() {
                outcome = panel.show(ui.ctx(), overlay);
            }
        },
    );
    (outcome, labels(out))
}

fn labels(mut out: egui::FullOutput) -> std::collections::HashMap<String, Pos2> {
    out.textures_delta.clear();
    out.shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            egui::Shape::Text(t) => {
                Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn share_confirmation_freezes_the_crop_and_escape_returns_to_editing() {
    let (ctx, mut overlay) = selected();
    crate::ui::configure(&ctx);
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", server.local_addr().unwrap());
    let client = client::Client::new(&origin).unwrap();
    let mut panel = Panel::new(client, &overlay).unwrap();
    let bounds = overlay.selection.area();
    let mut render = |events| share_frame(&ctx, &mut panel, &mut overlay, events);
    render(vec![]);
    let (result, labels) = render(vec![
        shortcut(Key::ArrowRight, false),
        shortcut(Key::D, false),
    ]);
    assert!(result.is_none());
    assert!(labels.contains_key(&origin));
    assert!(
        labels
            .keys()
            .any(|label| label.contains("Anyone with the link"))
    );
    assert!(
        labels
            .keys()
            .any(|label| label.contains("Upload and get link"))
    );
    let (result, _) = render(vec![shortcut(Key::Escape, false)]);
    assert!(matches!(result, Some(Outcome::Edit)));
    assert_eq!(overlay.selection.area(), bounds);
    assert!(matches!(server.accept(),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock));
    assert_eq!(
        frame(&ctx, &mut overlay, vec![Event::Copy]),
        Some(Request::Copy)
    );
}
#[test]
fn cancel_during_upload_keeps_the_selection_and_offers_retry() {
    let (ctx, mut overlay) = selected();
    crate::ui::configure(&ctx);
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", server.local_addr().unwrap());
    let mut panel = Panel::new(client::Client::new(&origin).unwrap(), &overlay).unwrap();
    let bounds = overlay.selection.area();
    let mut render = |events| share_frame(&ctx, &mut panel, &mut overlay, events);
    render(vec![]);
    render(vec![]);
    let at = render(vec![]).1["Upload and get link"];
    render(vec![Event::PointerMoved(at), pointer(at, true, false)]);
    render(vec![pointer(at, false, false)]);
    // Keep the connection open indefinitely. The cancel action must not wait
    // for a response or report that a remote object was deleted.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let _peer = loop {
        if let Ok((peer, _)) = server.accept() {
            break peer;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(render(vec![]).1.contains_key("Cancel upload"));
    assert!(render(vec![escape(true)]).0.is_none());
    let (outcome, labels) = render(vec![escape(true), escape(false)]);
    assert!(outcome.is_none());
    assert!(labels.contains_key("Retry upload"));
    assert!(
        labels
            .keys()
            .any(|label| label.starts_with("Upload canceled."))
    );
    assert!(matches!(
        render(vec![shortcut(Key::Escape, false)]).0,
        Some(Outcome::Edit)
    ));
    assert_eq!(overlay.selection.area(), bounds);
}

#[test]
fn lost_reply_retries_the_identical_selection_and_recovers_the_link() {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        time::{Duration, Instant},
    };
    let (ctx, mut overlay) = selected();
    crate::ui::configure(&ctx);
    let expected = overlay.export().unwrap().png().unwrap();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", server.local_addr().unwrap());
    let id = "0123456789abcdef0123456789abcdef";
    let link = format!("{origin}/s/{id}");
    let receipt =
        serde_json::json!({"id":id,"url":link,"width":320,"height":180,"created_at":1}).to_string();
    let peer = std::thread::spawn(move || {
        let mut previous = None;
        for _ in 0..2 {
            let (mut stream, _) = server.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut header = String::new();
            while !header.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut header).unwrap() > 0);
            }
            assert!(header.starts_with("POST /v1/shares HTTP/1.1"));
            let mut png = vec![0; expected.as_bytes().len()];
            reader.read_exact(&mut png).unwrap();
            assert_eq!(png, expected.as_bytes());
            let keys: Vec<_> = header
                .lines()
                .filter(|field| {
                    let name = field.to_ascii_lowercase();
                    name.starts_with("idempotency-key:") || name.starts_with("x-guest-key:")
                })
                .map(str::to_owned)
                .collect();
            assert_eq!(keys.len(), 2);
            if let Some(first) = &previous {
                assert_eq!(&keys, first);
                write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{receipt}",receipt.len()).unwrap();
            } else {
                // Simulate a committed upload whose receipt never reaches the app.
                previous = Some(keys);
            }
        }
    });
    let mut panel = Panel::new(client::Client::new(&origin).unwrap(), &overlay).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut render = |events| {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the share dialog"
        );
        share_frame(&ctx, &mut panel, &mut overlay, events)
    };
    for label in ["Upload and get link", "Retry upload"] {
        loop {
            let (_, labels) = render(vec![]);
            if labels.contains_key(label) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let at = render(vec![]).1[label];
        render(vec![Event::PointerMoved(at), pointer(at, true, false)]);
        render(vec![pointer(at, false, false)]);
    }
    loop {
        if let (Some(Outcome::Published(published)), _) = render(vec![]) {
            assert_eq!(published.receipt.url, link);
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    peer.join().unwrap();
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
fn text_can_be_reopened_resized_and_restyled_without_an_extra_copy() {
    let (ctx, mut overlay) = selected();
    crate::ui::configure(&ctx);
    overlay.tools.tool = Tool::Text;
    let at = pos2(150., 95.);
    let click = |at| {
        vec![
            Event::PointerMoved(at),
            pointer(at, true, false),
            pointer(at, false, false),
        ]
    };
    let show = |overlay: &mut Overlay, events: Vec<Event>| {
        let out = ctx.run_ui(
            RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 500.))),
                ..Default::default()
            },
            |ui| {
                assert_eq!(overlay.show(ui.ctx()), None);
            },
        );
        labels(out)
    };
    show(&mut overlay, click(at));
    show(&mut overlay, vec![]);
    let controls = show(&mut overlay, vec![Event::Text("Sample".into())]);
    show(&mut overlay, click(controls["Apply"]));
    let original = overlay.export().unwrap().pixels.clone();
    let [editor::Edit::Text { size, text, .. }] = overlay.doc.edits() else {
        panic!("text not applied")
    };
    assert_eq!((*size, text.as_str()), (24., "Sample"));
    show(&mut overlay, click(at + vec2(5., 6.)));
    show(&mut overlay, vec![]);
    let controls = show(&mut overlay, vec![]);
    assert!(controls.contains_key("Edit text"));
    show(&mut overlay, click(controls["Ubuntu Light"]));
    show(&mut overlay, vec![]);
    let fonts = show(&mut overlay, vec![Event::Text("hac".into())]);
    show(&mut overlay, click(fonts["Hack"]));
    let controls = show(&mut overlay, vec![]);
    assert!(controls.contains_key("Hack"));
    show(&mut overlay, click(controls["+"]));
    let controls = show(&mut overlay, vec![]);
    let size = controls
        .iter()
        .find(|(s, _)| s.starts_with("25"))
        .expect("size stepper")
        .1;
    show(&mut overlay, click(*size));
    show(&mut overlay, vec![]);
    show(&mut overlay, vec![Event::Text("42".into())]);
    show(&mut overlay, vec![shortcut(Key::Enter, false)]);
    let controls = show(&mut overlay, vec![]);
    show(&mut overlay, click(controls["Apply"]));
    let [
        editor::Edit::Text {
            size, font, text, ..
        },
    ] = overlay.doc.edits()
    else {
        panic!("expected exactly one text edit")
    };
    assert_eq!((*size, font.name(), text.as_str()), (42., "Hack", "Sample"));
    assert_eq!(overlay.text_style.size, 42);
    assert_eq!(overlay.text_style.font, "Hack");
    let modified = overlay.export().unwrap().pixels.clone();
    assert_ne!(modified, original);
    overlay.apply(Command::Undo);
    assert_eq!(overlay.export().unwrap().pixels, original);
    overlay.apply(Command::Redo);
    assert_eq!(overlay.export().unwrap().pixels, modified);
}

#[test]
fn text_sheet_keeps_keyboard_actions_local() {
    let (ctx, mut overlay) = selected();
    crate::ui::configure(&ctx);
    overlay.tools.tool = Tool::Text;
    let at = pos2(150., 95.);
    for (key, expected) in [(Key::Escape, 0), (Key::Enter, 1)] {
        frame(
            &ctx,
            &mut overlay,
            vec![pointer(at, true, false), pointer(at, false, false)],
        );
        frame(&ctx, &mut overlay, vec![]);
        frame(&ctx, &mut overlay, vec![Event::Text("Example".into())]);
        let output = frame(&ctx, &mut overlay, vec![shortcut(key, false)]);
        assert!(output.is_none());
        assert!(overlay.tools.text.is_none());
        assert_eq!(overlay.doc.edits().len(), expected);
    }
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
    let image = &overlay.export().unwrap().pixels;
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
