use platform::{CaptureError, Captured, Session, Shortcut};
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
