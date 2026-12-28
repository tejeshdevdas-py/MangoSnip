use crate::settings::{self, Binding};
use eframe::egui;
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::{fs, io, path::Path, sync::mpsc, time::Duration};

pub enum Event {
    Capture,
    Shortcut,
    Show,
    #[cfg(any(windows, target_os = "macos"))]
    Quit,
    #[cfg(target_os = "linux")]
    Bound(Result<String, String>),
    Frame(platform::Captured),
}

#[derive(Clone)]
pub struct Wake {
    sender: mpsc::Sender<Event>,
    ctx: egui::Context,
    #[cfg(windows)]
    window: Option<std::sync::Weak<winit::window::Window>>,
}
impl Wake {
    pub fn new(sender: mpsc::Sender<Event>, cc: &eframe::CreationContext<'_>) -> Self {
        Self {
            sender,
            ctx: cc.egui_ctx.clone(),
            #[cfg(windows)]
            window: cc.winit_window().map(std::sync::Arc::downgrade),
        }
    }

    pub fn send(&self, event: Event) {
        if self.sender.send(event).is_err() {
            return;
        }
        // eframe throttles both the shortcut and the completed frame by
        // 100 ms when hidden. Windows ignores ordinary invalidation there.
        #[cfg(windows)]
        if let Some(window) = self.window.as_ref().and_then(std::sync::Weak::upgrade)
            && (window.is_visible() == Some(false) || window.is_minimized() == Some(true))
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_PAINT};
            use winit::platform::windows::WindowExtWindows;
            use winit::raw_window_handle::RawWindowHandle;
            // SAFETY: the strong reference keeps the handle alive and
            // PostMessageW is safe to call from the capture worker.
            if let Ok(handle) = unsafe { window.window_handle_any_thread() }
                && let RawWindowHandle::Win32(win) = handle.as_raw()
            {
                // SAFETY: post only to our own UI thread with no payload.
                unsafe {
                    PostMessageW(win.hwnd.get() as _, WM_PAINT, 0, 0);
                }
            }
        }
        self.ctx.request_repaint();
    }
}

/// A profile-local lock prevents two competing hotkey owners. The signal files
/// contain no paths, pixels or application state and cannot request an export.
pub struct Instance {
    _lock: fs::File,
    dir: std::path::PathBuf,
}
impl Instance {
    pub fn acquire(dir: &Path, capture: bool) -> io::Result<Option<Self>> {
        fs::create_dir_all(dir)?;
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("instance.lock"))?;
        match file.try_lock() {
            Ok(()) => {
                for name in ["show", "capture"] {
                    let _ = fs::remove_file(dir.join(name));
                }
                Ok(Some(Self {
                    _lock: file,
                    dir: dir.into(),
                }))
            }
            Err(fs::TryLockError::WouldBlock) => {
                let path = dir.join(if capture { "capture" } else { "show" });
                match fs::File::create_new(path) {
                    Ok(_) => Ok(None),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(None),
                    Err(e) => Err(e),
                }
            }
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }
    pub fn listen(self, wake: Wake) {
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(450));
                if fs::remove_file(self.dir.join("capture")).is_ok() {
                    wake.send(Event::Capture);
                }
                if fs::remove_file(self.dir.join("show")).is_ok() {
                    wake.send(Event::Show);
                }
            }
        });
    }
}
pub struct Shell {
    keys: Option<GlobalHotKeyManager>,
    bound: Option<HotKey>,
    #[cfg(windows)]
    print_screen: Option<platform::print_screen::Listener>,
    #[cfg(windows)]
    wake: Option<Wake>,
    #[cfg(any(windows, target_os = "macos"))]
    tray: Option<tray_icon::TrayIcon>,
}
impl Shell {
    #[cfg(test)]
    pub fn headless() -> Self {
        Self {
            keys: None,
            bound: None,
            #[cfg(windows)]
            print_screen: None,
            #[cfg(windows)]
            wake: None,
            #[cfg(any(windows, target_os = "macos"))]
            tray: None,
        }
    }
    pub fn new(wake: Wake) -> Self {
        let mut keys = None;
        if platform::is_wayland() {
            #[cfg(target_os = "linux")]
            {
                let capture = wake.clone();
                let status = wake.clone();
                platform::shortcuts::bind(
                    move || capture.send(Event::Shortcut),
                    move |r| status.send(Event::Bound(r)),
                );
            }
        } else {
            keys = GlobalHotKeyManager::new().ok();
            let sender = wake.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.state() == HotKeyState::Pressed {
                    sender.send(Event::Shortcut);
                }
            }));
        }
        Self {
            keys,
            bound: None,
            #[cfg(windows)]
            print_screen: None,
            #[cfg(windows)]
            wake: Some(wake.clone()),
            #[cfg(any(windows, target_os = "macos"))]
            tray: tray(wake).ok(),
        }
    }
    pub fn has_tray(&self) -> bool {
        #[cfg(any(windows, target_os = "macos"))]
        {
            self.tray.is_some()
        }
        #[cfg(target_os = "linux")]
        {
            false
        }
    }
    fn release_shortcut(&mut self) -> Result<(), String> {
        if let (Some(manager), Some(old)) = (&self.keys, self.bound) {
            manager.unregister(old).map_err(|e| e.to_string())?;
            self.bound = None;
        }
        #[cfg(windows)]
        self.print_screen.take();
        Ok(())
    }

    pub fn bind(&mut self, choice: Binding) -> Result<String, String> {
        #[cfg(windows)]
        if choice == Binding::Default {
            if self.print_screen.is_some() {
                return Ok(settings::label(choice).into());
            }
            // If Windows disallows interception, still try ordinary registration.
            if let Some(wake) = self.wake.clone()
                && let Ok(listener) = platform::print_screen::Listener::install(move || {
                    wake.send(Event::Shortcut);
                })
            {
                self.release_shortcut()?;
                self.print_screen = Some(listener);
                return Ok(settings::label(choice).into());
            }
        }
        let key = match choice {
            Binding::Default if cfg!(target_os = "macos") => {
                HotKey::new(Some(Modifiers::SHIFT | Modifiers::SUPER), Code::Digit9)
            }
            Binding::Default => HotKey::new(None, Code::PrintScreen),
            Binding::Alternative => {
                HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::F9)
            }
            Binding::Custom => {
                HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::Digit5)
            }
            Binding::Off => {
                self.release_shortcut()?;
                return Ok("Shortcut off".into());
            }
        };
        if self.bound != Some(key) {
            let Some(manager) = &self.keys else {
                return Err("Use Capture or configure a desktop shortcut for --capture.".into());
            };
            manager.register(key).map_err(|_| {
                format!(
                    "{} is unavailable. Choose a different shortcut.",
                    settings::label(choice)
                )
            })?;
            if let Err(e) = self.release_shortcut() {
                if let Some(manager) = &self.keys {
                    let _ = manager.unregister(key);
                }
                return Err(e);
            }
            self.bound = Some(key);
        }
        Ok(settings::label(choice).into())
    }
}
#[cfg(any(windows, target_os = "macos"))]
fn tray(wake: Wake) -> Result<tray_icon::TrayIcon, Box<dyn std::error::Error>> {
    use tray_icon::{
        Icon, TrayIconBuilder,
        menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    };
    let capture = MenuItem::new("Capture area", true, None);
    let show = MenuItem::new("Open MangoSnip", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    menu.append_items(&[&capture, &show, &PredefinedMenuItem::separator(), &quit])?;
    let (a, b, c) = (capture.id().clone(), show.id().clone(), quit.id().clone());
    let icon = icon_image()
        .resize_exact(32, 32, image::imageops::FilterType::Lanczos3)
        .into_rgba8();
    let tray = TrayIconBuilder::new()
        .with_tooltip("MangoSnip")
        .with_menu(Box::new(menu))
        .with_icon(Icon::from_rgba(icon.into_raw(), 32, 32)?)
        .build()?;
    MenuEvent::set_event_handler(Some(move |item: MenuEvent| {
        if item.id == a {
            wake.send(Event::Capture)
        } else if item.id == b {
            wake.send(Event::Show)
        } else if item.id == c {
            wake.send(Event::Quit)
        }
    }));
    Ok(tray)
}
fn icon_image() -> image::DynamicImage {
    image::load_from_memory(include_bytes!("../../assets/mangosnip.ico"))
        .expect("bundled MangoSnip app icon")
}

pub fn icon() -> egui::IconData {
    let image = icon_image().into_rgba8();
    egui::IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn window_icon_uses_the_largest_image() {
        let image = super::icon();
        assert_eq!((image.width, image.height), (256, 256));
        assert_eq!(image.rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn second_instance_signals_owner() {
        let dir = tempfile::tempdir().unwrap();
        let lock = super::Instance::acquire(dir.path(), false)
            .unwrap()
            .unwrap();
        assert!(
            super::Instance::acquire(dir.path(), true)
                .unwrap()
                .is_none()
        );
        assert!(dir.path().join("capture").exists());
        drop(lock);
        assert!(
            super::Instance::acquire(dir.path(), false)
                .unwrap()
                .is_some()
        );
    }
}
