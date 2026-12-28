use platform::{Capture, CaptureError, Captured, Session, Shortcut};
#[test]
fn denied_then_retry() {
    let mut s = Session::default();
    let a = s.begin().unwrap();
    assert!(s.begin().is_none());
    assert!(matches!(
        s.finish(Captured(a, Err(CaptureError::Denied))),
        Some(Err(CaptureError::Denied))
    ));
    let b = s.begin().unwrap();
    assert_ne!(a, b);
    assert!(
        s.finish(Captured(a, Err(CaptureError::Cancelled)))
            .is_none()
    );
    assert!(s.begin().is_none());
    assert!(
        s.finish(Captured(b, Err(CaptureError::Cancelled)))
            .is_some()
    );
    assert!(s.begin().is_some());
}
#[test]
fn shortcut_taken() {
    let mut s = Session::default();
    s.shortcut = Shortcut::Unavailable("taken".into());
    assert!(s.begin().is_some());
    s.cancel();
    assert!(s.begin().is_some());
}

#[test]
fn cancelled_overlay_timer_cannot_start_a_stale_capture() {
    let mut session = Session::default();
    let mut capture = Capture::new(|_| panic!("stale capture was started"));
    let old = session.begin().unwrap();
    session.cancel();
    let current = session.begin().unwrap();
    assert!(matches!(
        session.start(&mut capture, old),
        Err(CaptureError::Cancelled)
    ));
    assert!(
        session
            .finish(Captured(old, Err(CaptureError::Denied)))
            .is_none()
    );
    assert!(session.busy());
    assert!(
        session
            .finish(Captured(current, Err(CaptureError::Cancelled)))
            .is_some()
    );
    assert!(!session.busy());
}

#[test]
fn permission_recovery_matches_the_active_desktop() {
    let advice = CaptureError::Denied.to_string();
    #[cfg(windows)]
    assert!(advice.contains("Windows"));
    #[cfg(target_os = "linux")]
    assert!(advice.contains(if platform::is_wayland() {
        "portal"
    } else {
        "X11"
    }));
    #[cfg(target_os = "macos")]
    assert!(advice.contains("Screen Recording") && advice.contains("relaunch"));
    #[cfg(not(target_os = "macos"))]
    assert!(!advice.contains("relaunch"));
}
