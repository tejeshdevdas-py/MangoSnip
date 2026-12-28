//! Capture is asynchronous. All window-system and clipboard actions belong on the UI thread.
use editor::FrameSet;
use std::sync::Arc;
use thiserror::Error;
pub mod clipboard;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
pub mod shortcuts;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod x11;

#[derive(Debug, Error)]
pub enum CaptureError {
    #[error("{0}")]
    Failed(String),
    #[error(
        "Screen recording permission denied. Grant access in system settings, then relaunch LumenShot."
    )]
    Denied,
    #[error("Capture cancelled")]
    Cancelled,
    #[error("{0}")]
    Unavailable(String),
    #[error(transparent)]
    Geometry(#[from] editor::CropError),
}
pub fn is_wayland() -> bool {
    cfg!(target_os = "linux")
        && (std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s == "wayland")
            || std::env::var_os("WAYLAND_DISPLAY").is_some())
}

pub fn capture() -> Result<FrameSet, CaptureError> {
    #[cfg(windows)]
    {
        windows::capture()
    }
    #[cfg(target_os = "macos")]
    {
        macos::capture()
    }
    #[cfg(target_os = "linux")]
    {
        if is_wayland() {
            wayland::capture()
        } else {
            x11::capture()
        }
    }
}
pub struct Captured(pub u64, pub Result<FrameSet, CaptureError>);
pub struct Capture(Arc<dyn Fn(Captured) + Send + Sync>);
impl Capture {
    pub fn new(send: impl Fn(Captured) + Send + Sync + 'static) -> Self {
        Self(Arc::new(send))
    }
    pub fn start(&mut self, id: u64) -> Result<(), CaptureError> {
        let send = self.0.clone();
        std::thread::Builder::new()
            .name("capture".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(capture).unwrap_or_else(|_| {
                    Err(CaptureError::Failed(
                        "Capture worker exited unexpectedly".into(),
                    ))
                });
                send(Captured(id, result));
            })
            .map_err(|e| CaptureError::Failed(e.to_string()))?;
        Ok(())
    }
}
#[derive(Default, Debug)]
pub enum Shortcut {
    #[default]
    Pending,
    Active(String),
    Unavailable(String),
}

#[derive(Default)]
pub struct Session {
    next: u64,
    pending: Option<u64>,
    editing: bool,
    pub shortcut: Shortcut,
}
impl Session {
    pub fn begin(&mut self) -> Option<u64> {
        if self.pending.is_some() || self.editing {
            return None;
        }
        self.next = self.next.wrapping_add(1);
        self.pending = Some(self.next);
        self.pending
    }
    pub fn finish(
        &mut self,
        Captured(id, result): Captured,
    ) -> Option<Result<FrameSet, CaptureError>> {
        if self.pending != Some(id) {
            return None;
        }
        self.pending = None;
        self.editing = result.is_ok();
        Some(result)
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.editing
    }
    pub fn cancel(&mut self) {
        self.pending = None;
        self.editing = false;
    }
}
