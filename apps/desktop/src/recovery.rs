use super::*;
use eframe::egui::{Event as Input, Modifiers, PointerButton, RawInput};
use image::{Rgba, RgbaImage};

fn test_app(dir: &tempfile::TempDir) -> Desktop {
    let (_, rx) = mpsc::channel();
    Desktop {
        rx,
        shell: Shell::headless(),
        worker: Capture::new(|_| panic!("unexpected capture")),
        session: Session::default(),
        settings: Settings::default(),
        account: Default::default(),
        share: None,
        dir: dir.path().to_owned(),
        overlay: None,
        info: None,
        queued: None,
        hidden_since: None,
        screen_origin: None,
        auto_start: false,
        output: None,
        first: false,
    }
}

#[test]
fn shortcut_skips_compositor_wait_only_after_hiding() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = test_app(&dir);
    app.hide_to_tray(&ctx);
    app.hidden_since = Some(Instant::now() - HIDE_DELAY);
    let frame = eframe::Frame::_new_kittest();
    app.shortcut(&ctx, &frame);
    let pending = app.queued.unwrap();
    assert!(pending.1 <= Instant::now());
    app.shortcut(&ctx, &frame);
    assert_eq!(app.queued, Some(pending));
    app.restore(&ctx, true);
    let start = Instant::now();
    app.shortcut(&ctx, &frame);
    assert!(app.queued.unwrap().1 >= start + HIDE_DELAY);
    app.restore(&ctx, false);
    app.hidden_since = Some(Instant::now() - HIDE_DELAY);
    let start = Instant::now();
    app.begin(&ctx);
    assert!(app.queued.unwrap().1 >= start + HIDE_DELAY);
}

fn recover(action: Request, result: Result<Option<String>, String>) {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = test_app(&dir);
    let id = app.session.begin().unwrap();
    let frames =
        FrameSet::single(RgbaImage::from_pixel(800, 500, Rgba([40, 81, 91, 255]))).unwrap();
    let f = app
        .session
        .finish(platform::Captured(id, Ok(frames)))
        .unwrap()
        .unwrap();
    let mut overlay = Overlay::new(&ctx, f);
    let point = |pos, pressed| Input::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    };
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            vec2(800., 500.),
        )),
        events: vec![point(pos2(20., 40.), true), point(pos2(340., 220.), false)],
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        overlay.show(ui.ctx());
    });
    out.textures_delta.clear();
    let before = overlay.export().unwrap().pixels.clone();
    assert_eq!(before.dimensions(), (320, 180));
    app.overlay = Some(overlay);
    let message = result.as_ref().err().cloned();
    app.finish_output(&ctx, action, result);
    assert!(app.session.busy());
    let saved = app.overlay.as_ref().expect("The crop should stay editable");
    assert_eq!(saved.error, message);
    assert_eq!(saved.export().unwrap().pixels, before);
    app.finish_output(&ctx, Request::Copy, Ok(Some("Copied".into())));
    assert!(!app.session.busy());
    assert!(app.overlay.is_none());
}
#[test]
fn busy_clipboard_keeps_selection() {
    recover(Request::Copy, Err("Clipboard in use".into()));
}
#[test]
fn disk_full_keeps_selection() {
    recover(Request::QuickSave, Err("Disk full".into()));
}
#[test]
fn cancel_print_keeps_selection() {
    recover(Request::Print, Ok(None));
}
#[test]
fn cancel_save_as_keeps_selection() {
    recover(Request::SaveAs, Ok(None));
}
