//! Explicit smoke test. Desktop frames never leave memory. No real clipboard changes.
use super::*;
use eframe::egui::{Event as Input, Modifiers, PointerButton};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};
use winit::platform::windows::EventLoopBuilderExtWindows;

struct Probe {
    app: Desktop,
    stage: Arc<AtomicU8>,
    start: Instant,
}
impl eframe::App for Probe {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let s = self.stage.load(Ordering::Relaxed);
        if s == 2 && self.app.overlay.is_some() && ctx.viewport_rect().width() > 500. {
            let unit = ctx.pixels_per_point();
            let a = pos2(40., 40.);
            let b = a + vec2(320., 180.) / unit;
            input.events = vec![
                Input::PointerMoved(a),
                Input::PointerButton {
                    pos: a,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Input::PointerMoved(b),
                Input::PointerButton {
                    pos: b,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ];
            self.stage.store(3, Ordering::Relaxed);
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
        // Optional capture of the launcher's own frame, before the
        // capture worker starts. Never read or save the desktop overlay.
        if self.stage.load(Ordering::Relaxed) == 8
            && !self.app.session.busy()
            && let Some(path) = std::env::var_os("MANGOSNIP_TEST_LAUNCHER")
        {
            ui.ctx().request_screenshot(move |pixels| {
                image::save_buffer(
                    path,
                    pixels.as_raw(),
                    pixels.width() as u32,
                    pixels.height() as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            });
        }
        if self.stage.load(Ordering::Relaxed) == 3 {
            self.stage.store(6, Ordering::Relaxed);
            ui.ctx().request_repaint();
        }
    }
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.app.logic(ctx, frame);
        let stage = self.stage.load(Ordering::Relaxed);
        match stage {
            0 => {
                self.app.register_shortcut();
                eprintln!("Shortcut registration: {:?}", self.app.session.shortcut);
                self.stage.store(7, Ordering::Relaxed);
                ctx.request_repaint();
            }
            7 => {
                self.stage.store(8, Ordering::Relaxed);
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            8 => {
                self.stage.store(1, Ordering::Relaxed);
                self.app.auto_start = true;
                ctx.request_repaint();
            }
            1 if self.app.overlay.is_some() => {
                self.stage.store(2, Ordering::Relaxed);
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            6 => {
                let overlay = self.app.overlay.as_ref().unwrap();
                let crop = overlay.export().expect("drag should select");
                let dims = crop.pixels.dimensions();
                eprintln!(
                    "Windows capture and simulated drag rendered {} × {}.",
                    dims.0, dims.1
                );
                assert_eq!(dims, (320, 180));
                self.app.complete(ctx, Request::Cancel);
                self.stage.store(4, Ordering::Relaxed);
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            4 => {
                assert!(!self.app.session.busy());
                self.stage.store(5, Ordering::Relaxed);
                ctx.send_viewport_cmd(V::Close);
            }
            _ => {}
        }
        if self.start.elapsed() > Duration::from_secs(12) {
            eprintln!(
                "Smoke test timeout stage {stage}, status {:?}",
                self.app.info
            );
            ctx.send_viewport_cmd(V::Close);
        }
    }
}
#[test]
#[ignore = "Shows a temporary capture window and discards all captured pixels"]
fn capture_drag_cancel() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(18));
        eprintln!("Windows smoke test did not return to the event loop.");
        std::process::exit(2);
    });
    let stage = Arc::new(AtomicU8::new(0));
    let state = stage.clone();
    let options = eframe::NativeOptions {
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_any_thread(true);
        })),
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([WIDTH, HEIGHT])
            .with_resizable(false),
        persist_window: false,
        ..Default::default()
    };
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_owned();
    eframe::run_native(
        "MangoSnip smoke",
        options,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            ui::configure(ctx);
            let (tx, rx) = mpsc::channel();
            let wake = Wake::new(tx, cc);
            let shell = Shell::new(wake.clone());
            let worker = Capture::new(move |f| wake.send(Event::Frame(f)));
            Ok(Box::new(Probe {
                stage: state,
                start: Instant::now(),
                app: Desktop {
                    rx,
                    shell,
                    worker,
                    session: Session::default(),
                    settings: Settings::default(),
                    updates: Default::default(),
                    account: Default::default(),
                    share: None,
                    dir,
                    overlay: None,
                    info: None,
                    queued: None,
                    hidden_since: None,
                    screen_origin: None,
                    auto_start: false,
                    output: None,
                    first: true,
                },
            }))
        }),
    )
    .unwrap();
    assert_eq!(stage.load(Ordering::Relaxed), 5);
}
