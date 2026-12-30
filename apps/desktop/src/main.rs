#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod account;
#[cfg(all(test, windows))]
mod live;
mod output;
mod overlay;
#[cfg(test)]
mod recovery;
mod settings;
mod share;
mod shell;
mod text;
mod tools;
mod ui;
mod update;
use editor::{FrameSet, RenderedCrop};
use eframe::egui::{self, ViewportCommand as V, WindowLevel, pos2, vec2};
use overlay::{Overlay, Request};
use platform::{Capture, CaptureError, Session, Shortcut};
use settings::{Binding, Settings};
use shell::{Event, Shell, Wake};
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

const WIDTH: f32 = 456.;
const HEIGHT: f32 = 480.;
// Allow the compositor to remove the launcher or tray menu before capture.
const HIDE_DELAY: Duration = Duration::from_millis(95);

fn main() {
    if let Err(e) = run() {
        rfd::MessageDialog::new()
            .set_title("MangoSnip")
            .set_description(e.to_string())
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    let _portal_runtime = platform::enter_portal_runtime()?;
    let start = std::env::args_os().any(|arg| arg == "--capture");
    let paths = directories::ProjectDirs::from("app", "MangoSnip", "MangoSnip")
        .ok_or("Cannot find the settings folder.")?;
    let dir = paths.config_dir().to_owned();
    let Some(mut instance) = shell::Instance::acquire(&dir, start)? else {
        return Ok(());
    };
    let (install, pending) = mpsc::channel();
    let listener = &mut instance;
    if let Some(previous) = directories::ProjectDirs::from("app", "LumenShot", "LumenShot") {
        Settings::import_if_missing(previous.config_dir(), &dir)?;
    }
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([WIDTH, HEIGHT])
            .with_resizable(false)
            .with_title("MangoSnip")
            .with_icon(shell::icon()),
        centered: true,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "MangoSnip",
        native,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            let (tx, rx) = mpsc::channel();
            let wake = Wake::new(tx, cc);
            let signals = wake.clone();
            listener.listen(move |event| signals.send(event));
            let shell = Shell::new(wake.clone());
            let worker = Capture::new(move |frame| wake.send(Event::Frame(frame)));
            let mut app = Desktop {
                rx,
                shell,
                worker,
                session: Session::default(),
                settings: Settings::read(&dir),
                updates: update::Updater::new(paths.cache_dir(), install),
                account: Default::default(),
                share: None,
                dir,
                overlay: None,
                info: None,
                queued: None,
                hidden_since: None,
                screen_origin: None,
                auto_start: start,
                output: None,
                first: true,
            };
            ui::configure(ctx);
            app.register_shortcut();
            Ok(Box::new(app))
        }),
    )?;
    if let Ok(staged) = pending.try_recv() {
        staged.restart(instance)?;
    }
    Ok(())
}

struct Desktop {
    rx: mpsc::Receiver<Event>,
    shell: Shell,
    worker: Capture,
    session: Session,
    settings: Settings,
    updates: update::Updater,
    account: account::Account,
    share: Option<share::Panel>,
    dir: PathBuf,
    overlay: Option<Overlay>,
    info: Option<String>,
    queued: Option<(u64, Instant)>,
    // Keep the launcher's tray state through capture so Cancel can restore it.
    hidden_since: Option<Instant>,
    screen_origin: Option<egui::Pos2>,
    auto_start: bool,
    output: Option<Request>,
    first: bool,
}
impl Desktop {
    fn register_shortcut(&mut self) {
        if !platform::is_wayland() {
            let choice = self.settings.binding;
            if !self.bind(choice) && choice == Binding::Default && self.bind(Binding::Alternative) {
                self.info = Some(format!(
                    "{} is busy. Using Ctrl + Shift + F9.",
                    settings::label(choice)
                ));
            }
        }
    }
    fn bind(&mut self, choice: Binding) -> bool {
        match self.shell.bind(choice) {
            Ok(name) => {
                self.session.shortcut = Shortcut::Active(name);
                self.settings.binding = choice;
                self.info = None;
                true
            }
            Err(e) => {
                if !matches!(self.session.shortcut, Shortcut::Active(_)) {
                    self.session.shortcut = Shortcut::Unavailable(e.clone());
                }
                self.info = Some(e);
                false
            }
        }
    }
    fn store(&mut self) {
        if let Err(e) = self.settings.store(&self.dir) {
            self.info = Some(format!("Settings could not be saved. {e}"));
        }
    }
    fn begin(&mut self, ctx: &egui::Context) {
        self.queue_capture(ctx, HIDE_DELAY);
    }
    fn shortcut(&mut self, ctx: &egui::Context, _frame: &eframe::Frame) {
        if self.session.busy() {
            return;
        }
        // On the Windows UI thread, hide the native window synchronously
        // before dispatching the GDI read to the capture worker.
        #[cfg(windows)]
        if let Some(window) = _frame.winit_window() {
            window.set_visible(false);
            if window.is_visible() == Some(false) {
                self.queue_capture(ctx, Duration::ZERO);
                return;
            }
            self.queue_capture(ctx, HIDE_DELAY);
            return;
        }
        let hidden = self.hidden_since.map_or(Duration::ZERO, |t| t.elapsed());
        self.queue_capture(ctx, HIDE_DELAY.saturating_sub(hidden));
    }
    fn queue_capture(&mut self, ctx: &egui::Context, delay: Duration) {
        let Some(id) = self.session.begin() else {
            return;
        };
        self.info = None;
        self.screen_origin = ctx.input(|i| i.viewport().outer_rect.map(|r| r.min));
        ctx.send_viewport_cmd(V::Visible(false));
        self.queued = Some((id, Instant::now() + delay));
        ctx.request_repaint_after(delay);
    }
    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(V::Visible(false));
        self.hidden_since = Some(Instant::now());
    }
    fn open(&mut self, ctx: &egui::Context) {
        if self.session.busy() {
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Screenshot", &["png", "jpg", "jpeg", "bmp"])
            .pick_file()
        else {
            return;
        };
        let load = || -> Result<FrameSet, Box<dyn std::error::Error>> {
            let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(400_000_000);
            limits.max_image_width = Some(32768);
            limits.max_image_height = Some(32768);
            reader.limits(limits);
            let image = reader.decode()?;
            if u64::from(image.width()) * u64::from(image.height()) > 100_000_000 {
                return Err("Image too large".into());
            }
            Ok(FrameSet::single(image.into_rgba8())?)
        };
        match load() {
            Ok(frames) => {
                self.screen_origin = ctx.input(|i| i.viewport().outer_rect.map(|r| r.min));
                if let Some(id) = self.session.begin() {
                    self.receive(ctx, platform::Captured(id, Ok(frames)), true);
                }
            }
            Err(e) => self.info = Some(e.to_string()),
        }
    }
    fn receive(&mut self, ctx: &egui::Context, captured: platform::Captured, import: bool) {
        let Some(result) = self.session.finish(captured) else {
            return;
        };
        match result {
            Err(e) => {
                if !matches!(e, CaptureError::Cancelled) {
                    self.info = Some(e.to_string());
                }
                self.restore(ctx, true);
            }
            Ok(frames) => {
                let b = frames.bounds();
                let mut overlay = Overlay::new(ctx, frames);
                overlay.text_style = self.settings.text.clone();
                self.overlay = Some(overlay);
                ctx.send_viewport_cmd(V::Minimized(false));
                ctx.send_viewport_cmd(V::Decorations(false));
                ctx.send_viewport_cmd(V::WindowLevel(WindowLevel::AlwaysOnTop));
                if import || platform::is_wayland() || cfg!(target_os = "macos") {
                    ctx.send_viewport_cmd(V::Fullscreen(true));
                } else {
                    let scale = ctx.pixels_per_point();
                    ctx.send_viewport_cmd(V::OuterPosition(pos2(
                        b.left as f32 / scale,
                        b.top as f32 / scale,
                    )));
                    ctx.send_viewport_cmd(V::InnerSize(vec2(
                        b.width() as f32 / scale,
                        b.height() as f32 / scale,
                    )));
                }
                ctx.send_viewport_cmd(V::Visible(true));
                ctx.send_viewport_cmd(V::Focus);
                ctx.request_repaint();
            }
        }
    }
    fn restore(&mut self, ctx: &egui::Context, visible: bool) {
        self.share = None;
        self.overlay = None;
        self.queued = None;
        self.output = None;
        self.session.cancel();
        if !visible {
            self.hide_to_tray(ctx);
        } else {
            self.hidden_since = None;
        }
        ctx.send_viewport_cmd(V::Fullscreen(false));
        ctx.send_viewport_cmd(V::WindowLevel(WindowLevel::Normal));
        ctx.send_viewport_cmd(V::Decorations(true));
        ctx.send_viewport_cmd(V::InnerSize(vec2(WIDTH, HEIGHT)));
        if let Some(pos) = self.screen_origin.take() {
            ctx.send_viewport_cmd(V::OuterPosition(pos));
        }
        if visible {
            ctx.send_viewport_cmd(V::Visible(true));
            ctx.send_viewport_cmd(V::Minimized(false));
            ctx.send_viewport_cmd(V::Focus);
        }
        ctx.request_repaint();
    }
    fn perform(&mut self, request: Request, crop: &RenderedCrop) -> Result<Option<String>, String> {
        use platform::print::{PrintOutcome, print};
        match request {
            Request::Copy => platform::clipboard::copy_image(crop)
                .map(|_| {
                    Some(format!(
                        "Copied {} × {} pixels.",
                        crop.pixels.width(),
                        crop.pixels.height()
                    ))
                })
                .map_err(|e| format!("Cannot copy. Try again or save the file. {e}")),
            Request::Print => print(crop)
                .map(|p| match p {
                    PrintOutcome::Printed => Some("Sent to printer.".into()),
                    PrintOutcome::Cancelled => None,
                })
                .map_err(|e| e.to_string()),
            Request::SaveAs | Request::QuickSave => {
                let format = self.settings.format;
                let path = if request == Request::QuickSave && self.settings.folder().is_some() {
                    output::quick_save(crop, &self.settings.folder().unwrap(), format).map_err(
                        |e| format!("Cannot save. Use Save as to choose another folder. {e}"),
                    )?
                } else {
                    let ext = format.extension();
                    let mut dialog = rfd::FileDialog::new()
                        .add_filter(ext, [ext].as_slice())
                        .set_file_name(format!("Screenshot.{ext}"));
                    if let Some(dir) = self.settings.folder() {
                        dialog = dialog.set_directory(dir);
                    }
                    let Some(mut path) = dialog.save_file() else {
                        return Ok(None);
                    };
                    if path.extension().is_none() {
                        path.set_extension(ext);
                    }
                    if !path
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case(ext))
                    {
                        return Err(format!("Use the .{ext} extension for the selected format."));
                    }
                    output::save(crop, &path, format)
                        .map_err(|e| format!("Cannot save. Choose a new file name. {e}"))?;
                    self.settings.directory = path.parent().map(|p| p.to_owned());
                    self.store();
                    path
                };
                Ok(Some(format!("Saved {}", path.display())))
            }
            Request::Cancel | Request::Share => Ok(None),
        }
    }
    fn complete(&mut self, ctx: &egui::Context, request: Request) {
        if request == Request::Cancel {
            self.restore(ctx, self.hidden_since.is_none());
            return;
        }
        if request == Request::Share {
            let Some(overlay) = &mut self.overlay else {
                return;
            };
            match self
                .account
                .client(&self.settings)
                .and_then(|client| share::Panel::new(client, overlay))
            {
                Ok(panel) => self.share = Some(panel),
                Err(error) => overlay.error = Some(error),
            }
            ctx.request_repaint();
            return;
        }
        let result = self
            .overlay
            .as_ref()
            .unwrap()
            .export()
            .map_err(|e| e.to_string())
            .and_then(|crop| self.perform(request, &crop));
        self.finish_output(ctx, request, result);
    }
    fn finish_output(
        &mut self,
        ctx: &egui::Context,
        request: Request,
        result: Result<Option<String>, String>,
    ) {
        if let Ok(Some(message)) = result {
            self.info = Some(message);
            self.restore(ctx, !self.shell.has_tray() || request == Request::QuickSave);
        } else {
            if let Some(overlay) = &mut self.overlay {
                overlay.error = result.err();
            }
            ctx.send_viewport_cmd(V::WindowLevel(WindowLevel::AlwaysOnTop));
            ctx.send_viewport_cmd(V::Visible(true));
            ctx.send_viewport_cmd(V::Focus);
            ctx.request_repaint();
        }
    }
}
impl eframe::App for Desktop {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.account.poll(ctx);
        #[cfg(any(windows, target_os = "macos"))]
        let was_ready = self.updates.ready();
        self.updates.poll(ctx, !self.settings.manual_updates_only);
        #[cfg(any(windows, target_os = "macos"))]
        if self.updates.ready() != was_ready {
            self.shell.update_menu(self.updates.ready());
        }
        if self.updates.installing() {
            return;
        }
        if self.first {
            self.first = false;
            update::install::cleanup();
            ctx.request_repaint();
        } else if std::mem::take(&mut self.auto_start) {
            self.begin(ctx);
        }
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Capture => self.begin(ctx),
                Event::Shortcut => self.shortcut(ctx, frame),
                Event::Show if self.overlay.is_none() => self.restore(ctx, true),
                Event::Show => {}
                #[cfg(any(windows, target_os = "macos"))]
                Event::Updates => {
                    if !self.session.busy() {
                        self.restore(ctx, true);
                        self.account.visible = false;
                        self.updates.open(ctx);
                    }
                }
                #[cfg(any(windows, target_os = "macos"))]
                Event::Quit => {
                    ctx.send_viewport_cmd(V::Close);
                    return;
                }
                #[cfg(target_os = "linux")]
                Event::Bound(result) => {
                    self.session.shortcut = match result {
                        Ok(s) => Shortcut::Active(s),
                        Err(s) => Shortcut::Unavailable(s),
                    }
                }
                Event::Frame(result) => self.receive(ctx, result, false),
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.overlay.is_some() {
            ctx.send_viewport_cmd(V::CancelClose);
            if let Some(panel) = &mut self.share {
                if panel.cancel().is_some() {
                    self.share = None;
                }
                ctx.request_repaint();
                return;
            }
            self.complete(ctx, Request::Cancel);
            return;
        }
        if let Some((id, due)) = self.queued {
            if Instant::now() >= due {
                self.queued = None;
                if let Err(e) = self.session.start(&mut self.worker, id)
                    && !matches!(e, CaptureError::Cancelled)
                {
                    self.info = Some(e.to_string());
                    self.restore(ctx, true);
                }
            } else {
                ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
            }
        }
        if let Some(action) = self.output.take() {
            self.complete(ctx, action);
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx();
        if let Some(overlay) = &mut self.overlay {
            if let Some(panel) = &mut self.share {
                if let Some(outcome) = panel.show(ctx, overlay) {
                    self.share = None;
                    if let share::Outcome::Published(link) = outcome {
                        self.account.published(link, &self.settings);
                        self.restore(ctx, true);
                    }
                    ctx.request_repaint();
                }
                return;
            }
            let request = overlay.show(ctx);
            if self.settings.text != overlay.text_style {
                self.settings.text = overlay.text_style.clone();
                self.store();
            }
            if let Some(request) = request {
                let request = if request == Request::QuickSave && self.settings.folder().is_none() {
                    Request::SaveAs
                } else {
                    request
                };
                if matches!(request, Request::Print | Request::SaveAs) {
                    ctx.send_viewport_cmd(V::WindowLevel(WindowLevel::Normal));
                    ctx.send_viewport_cmd(V::Visible(false));
                    self.output = Some(request);
                    ctx.request_repaint();
                } else {
                    self.complete(ctx, request);
                }
            }
        } else if !self.session.busy() {
            self.launcher(ui);
        }
    }
}
