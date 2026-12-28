//! Capture is asynchronous. All window-system and clipboard actions belong on the UI thread.
use editor::FrameSet;
use std::sync::{Arc, Weak, mpsc};
use thiserror::Error;
pub mod clipboard;
#[cfg(target_os = "linux")]
pub fn enter_portal_runtime() -> Result<tokio::runtime::EnterGuard<'static>, CaptureError> {
    Ok(wayland::runtime()?.enter())
}
#[cfg(target_os = "macos")]
mod macos;
pub mod print;
#[cfg(windows)]
pub mod print_screen;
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
    #[error("{}", permission_advice())]
    Denied,
    #[error("Capture cancelled")]
    Cancelled,
    #[error("{0}")]
    Unavailable(String),
    #[error(transparent)]
    Geometry(#[from] editor::CropError),
}
fn permission_advice() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "Screen Recording permission denied. Grant access in System Settings, then relaunch MangoSnip."
    }
    #[cfg(windows)]
    {
        "Windows denied screen capture. Return to your unlocked desktop and try again."
    }
    #[cfg(target_os = "linux")]
    {
        if is_wayland() {
            "The screenshot portal denied access. Check desktop permissions and allow the next capture request."
        } else {
            "X11 denied access to the display. Start MangoSnip from your active X11 session and retry."
        }
    }
}
pub fn is_wayland() -> bool {
    cfg!(target_os = "linux")
        && (std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s == "wayland")
            || std::env::var_os("WAYLAND_DISPLAY").is_some())
}

pub fn capture() -> Result<FrameSet, CaptureError> {
    let owner = Arc::new(());
    capture_request(&Cancellation(Arc::downgrade(&owner)))
}

// Only the pending session owns the strong reference. Cancel, finish and
// dropping the session all revoke it, including for native callback copies.
#[derive(Clone)]
struct Cancellation(Weak<()>);

impl Cancellation {
    fn check(&self) -> Result<(), CaptureError> {
        if self.0.strong_count() == 0 {
            Err(CaptureError::Cancelled)
        } else {
            Ok(())
        }
    }

    #[cfg(any(test, target_os = "macos"))]
    fn authorize(&self, prompt: impl FnOnce() -> bool) -> Result<(), CaptureError> {
        self.check()?;
        let allowed = prompt();
        self.check()?;
        if allowed {
            Ok(())
        } else {
            Err(CaptureError::Denied)
        }
    }
}

fn capture_request(token: &Cancellation) -> Result<FrameSet, CaptureError> {
    token.check()?;
    #[cfg(windows)]
    {
        windows::capture()
    }
    #[cfg(target_os = "macos")]
    {
        macos::capture(token)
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
type Worker = mpsc::Sender<(u64, Cancellation)>;
pub struct Capture {
    send: Arc<dyn Fn(Captured) + Send + Sync>,
    worker: Option<Worker>,
}

impl Capture {
    pub fn new(send: impl Fn(Captured) + Send + Sync + 'static) -> Self {
        Self {
            send: Arc::new(send),
            worker: None,
        }
    }

    fn start(&mut self, id: u64, token: Cancellation) -> Result<(), CaptureError> {
        let worker = match &self.worker {
            Some(worker) => worker,
            None => self
                .worker
                .insert(spawn_worker(self.send.clone(), capture_request)?),
        };
        worker.send((id, token)).map_err(|_| {
            self.worker = None;
            CaptureError::Failed("Capture worker exited unexpectedly".into())
        })
    }
}

// A system permission prompt can outlive Escape. The next request waits for
// it on this worker, without blocking the UI or opening a second prompt.
fn spawn_worker(
    send: Arc<dyn Fn(Captured) + Send + Sync>,
    acquire: impl Fn(&Cancellation) -> Result<FrameSet, CaptureError>
    + std::panic::RefUnwindSafe
    + Send
    + 'static,
) -> Result<Worker, CaptureError> {
    let (tx, rx) = mpsc::channel::<(u64, Cancellation)>();
    std::thread::Builder::new()
        .name("capture".into())
        .spawn(move || {
            for (id, token) in rx {
                let result = std::panic::catch_unwind(|| {
                    token.check()?;
                    let result = acquire(&token);
                    token.check()?;
                    result
                })
                .unwrap_or_else(|_| {
                    Err(CaptureError::Failed("Capture failed unexpectedly".into()))
                });
                send(Captured(id, result));
            }
        })
        .map_err(|e| CaptureError::Failed(e.to_string()))?;
    Ok(tx)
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
    pending: Option<Request>,
    editing: bool,
    pub shortcut: Shortcut,
}
struct Request {
    id: u64,
    owner: Option<Arc<()>>,
}

impl Session {
    pub fn begin(&mut self) -> Option<u64> {
        if self.pending.is_some() || self.editing {
            return None;
        }
        self.next = self.next.wrapping_add(1);
        self.pending = Some(Request {
            id: self.next,
            owner: None,
        });
        Some(self.next)
    }

    /// Called once the menu or previous overlay is hidden. A delayed UI event
    /// cannot revive a cancelled request or start the same capture twice.
    pub fn start(&mut self, capture: &mut Capture, id: u64) -> Result<(), CaptureError> {
        let Some(request) = self
            .pending
            .as_mut()
            .filter(|r| r.id == id && r.owner.is_none())
        else {
            return Err(CaptureError::Cancelled);
        };
        let owner = Arc::new(());
        if let Err(error) = capture.start(id, Cancellation(Arc::downgrade(&owner))) {
            self.pending = None;
            return Err(error);
        }
        request.owner = Some(owner);
        Ok(())
    }

    pub fn finish(
        &mut self,
        Captured(id, result): Captured,
    ) -> Option<Result<FrameSet, CaptureError>> {
        if self.pending.as_ref()?.id != id {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn late_permission_grant_skips_capture_and_queued_cancel_is_inert() {
        let timeout = Duration::from_secs(5);
        let (events, results) = mpsc::channel();
        let (prompts, prompted) = mpsc::channel();
        let (allow, grants) = mpsc::channel();
        let (reads, acquired) = mpsc::channel();
        let mut capture = Capture::new(move |event| events.send(event).unwrap());
        capture.worker = Some(
            spawn_worker(capture.send.clone(), move |token| {
                token.authorize(|| {
                    prompts.send(()).unwrap();
                    grants.recv_timeout(timeout).unwrap()
                })?;
                reads.send(()).unwrap();
                FrameSet::single(image::RgbaImage::new(1, 1)).map_err(Into::into)
            })
            .unwrap(),
        );

        let mut session = Session::default();
        let first = session.begin().unwrap();
        session.start(&mut capture, first).unwrap();
        prompted.recv_timeout(timeout).unwrap();
        assert!(session.start(&mut capture, first).is_err());
        session.cancel();
        let skipped = session.begin().unwrap();
        session.start(&mut capture, skipped).unwrap();
        session.cancel();
        let retry = session.begin().unwrap();
        session.start(&mut capture, retry).unwrap();
        assert!(prompted.try_recv().is_err());

        allow.send(true).unwrap();
        for id in [first, skipped] {
            let event = results.recv_timeout(timeout).unwrap();
            assert_eq!(event.0, id);
            assert!(matches!(event.1, Err(CaptureError::Cancelled)));
            assert!(session.finish(event).is_none());
        }
        prompted.recv_timeout(timeout).unwrap();
        assert!(acquired.try_recv().is_err());
        allow.send(true).unwrap();
        let event = results.recv_timeout(timeout).unwrap();
        assert_eq!(event.0, retry);
        assert!(matches!(session.finish(event), Some(Ok(_))));
        acquired.recv_timeout(timeout).unwrap();
        assert!(acquired.try_recv().is_err());
    }
}
