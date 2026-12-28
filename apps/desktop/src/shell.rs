use crate::settings::{self, Binding};
use eframe::egui;
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::{fs, io, path::Path, sync::mpsc, time::Duration};

pub enum Event {
    Capture,
    Show,
    #[cfg(any(windows, target_os = "macos"))]
    Quit,
    #[cfg(target_os = "linux")]
    Bound(Result<String, String>),
    Frame(platform::Captured),
}

#[derive(Clone)]
pub struct Wake(pub mpsc::Sender<Event>, pub egui::Context);
impl Wake {
    pub fn send(&self, event: Event) {
        let _ = self.0.send(event);
        self.1.request_repaint();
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
    #[cfg(any(windows, target_os = "macos"))]
    tray: Option<tray_icon::TrayIcon>,
}
impl Shell {
    #[cfg(test)]
    pub fn headless() -> Self {
        Self {
            keys: None,
            bound: None,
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
                    move || capture.send(Event::Capture),
                    move |r| status.send(Event::Bound(r)),
                );
            }
        } else {
            keys = GlobalHotKeyManager::new().ok();
            let sender = wake.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.state() == HotKeyState::Pressed {
                    sender.send(Event::Capture);
                }
            }));
        }
        Self {
            keys,
            bound: None,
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
    pub fn bind(&mut self, choice: Binding) -> Result<String, String> {
        let Some(manager) = &self.keys else {
            return Err("Use Capture or configure a desktop shortcut for --capture.".into());
        };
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
                if let Some(old) = self.bound {
                    manager.unregister(old).map_err(|e| e.to_string())?;
                    self.bound = None;
                }
                return Ok("Shortcut off".into());
            }
        };
        if self.bound != Some(key) {
            manager.register(key).map_err(|_| {
                format!(
                    "{} is unavailable. Choose a different shortcut.",
                    settings::label(choice)
                )
            })?;
            if let Some(old) = self.bound
                && let Err(e) = manager.unregister(old)
            {
                let _ = manager.unregister(key);
                return Err(e.to_string());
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
    let show = MenuItem::new("Open LumenShot", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    menu.append_items(&[&capture, &show, &PredefinedMenuItem::separator(), &quit])?;
    let (a, b, c) = (capture.id().clone(), show.id().clone(), quit.id().clone());
    let icon = icon();
    let tray = TrayIconBuilder::new()
        .with_tooltip("LumenShot")
        .with_menu(Box::new(menu))
        .with_icon(Icon::from_rgba(icon.rgba, 32, 32)?)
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
pub fn icon() -> egui::IconData {
    let mut rgba = Vec::with_capacity(4096);
    for y in 0i32..32 {
        for x in 0i32..32 {
            let (u, v) = (x.min(31 - x), y.min(31 - y));
            let p = if (u - 6).min(0).pow(2) + (v - 6).min(0).pow(2) > 36 {
                [0, 0, 0, 0]
            } else if (5..=12).contains(&u) && (5..=12).contains(&v) && (u < 8 || v < 8) {
                [244, 251, 253, 255]
            } else if (x - 16).pow(2) + (y - 16).pow(2) <= 19 {
                [92, 233, 193, 255]
            } else {
                [23, 44, 55, 255]
            };
            rgba.extend(p);
        }
    }
    egui::IconData {
        rgba,
        width: 32,
        height: 32,
    }
}
#[cfg(test)]
mod tests {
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
