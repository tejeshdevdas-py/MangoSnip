use editor::{Action, Input::*, Rect, Selection};

#[test]
fn resize_drag_preserves_grab_offset() {
    let mut s = Selection::new(area());
    s.apply(Press([0, 5], false));
    s.apply(Release([30, 35]));
    s.apply(Press([27, 32], false));
    s.apply(Release([27, 32]));
    assert_eq!(s.area(), Some(Rect::new(0, 5, 30, 35)));
    s.apply(Press([27, 32], false));
    s.apply(Release([28, 34]));
    assert_eq!(s.area(), Some(Rect::new(0, 5, 31, 37)));
}
fn area() -> Rect {
    Rect::new(-10, 0, 90, 90)
}

#[test]
fn escape_restores_the_crop_and_ignores_the_abandoned_release() {
    let mut s = Selection::new(area());
    s.apply(Press([0, 5], false));
    s.apply(Release([30, 35]));
    let original = s.area();
    for start in [[15, 20], [0, 5], [70, 70]] {
        s.apply(Press(start, true));
        s.apply(Motion([50, 60]));
        assert_ne!(s.area(), original);
        assert_eq!(s.apply(Escape), None);
        assert!(!s.dragging());
        assert_eq!(s.apply(Release([50, 60])), None);
        assert_eq!(s.area(), original);
    }
    // Aborting a resize from the top left keeps the previous bottom-right handle.
    s.apply(Nudge([1, 0], true));
    assert_eq!(s.area(), Some(Rect::new(0, 5, 31, 35)));
}

#[test]
fn escape_unwinds_fullscreen_and_initial_quick_copy_without_exit() {
    let mut s = Selection::new(area());
    s.apply(Press([0, 5], true));
    s.apply(Motion([30, 35]));
    assert_eq!(s.apply(Escape), None);
    assert_eq!(s.apply(Release([30, 35])), None);
    assert_eq!(s.area(), None);
    s.apply(Press([0, 5], false));
    s.apply(Release([30, 35]));
    let crop = s.area();
    s.apply(Toggle(area()));
    s.apply(Press([90, 90], false));
    s.apply(Motion([40, 50]));
    assert_eq!(s.apply(Escape), None);
    assert_eq!(s.area(), Some(area()));
    assert_eq!(s.apply(Escape), None);
    assert_eq!(s.area(), crop);
    assert_eq!(s.apply(Escape), None);
    assert_eq!(s.area(), None);
    assert_eq!(s.apply(Escape), Some(Action::Cancel));
}
#[test]
fn cancel_is_inert() {
    let mut s = Selection::new(area());
    s.apply(Press([0, 5], false));
    assert_eq!(s.apply(Release([0, 5])), None);
    assert_eq!(s.apply(Cancel), Some(Action::Cancel));
    assert_eq!(s.area(), None);
    assert_eq!(s.apply(Copy), None);
}
#[test]
fn toggle_restores_bounds() {
    let mut s = Selection::new(area());
    s.apply(Press([0, 5], false));
    s.apply(Release([10, 15]));
    s.apply(Toggle(area()));
    assert_eq!(s.area(), Some(area()));
    s.apply(Press([35, 35], false));
    s.apply(Release([35, 35]));
    s.apply(Toggle(area()));
    assert_eq!(s.area(), Some(Rect::new(0, 5, 10, 15)));
}
#[test]
fn quick_copy_once() {
    let mut s = Selection::new(area());
    s.apply(Press([85, 85], true));
    assert_eq!(s.apply(Release([0, 0])), Some(Action::Copy));
    assert_eq!(s.apply(Release([0, 0])), None);
}
#[test]
fn move_resize_nudge() {
    let mut s = Selection::new(area());
    s.apply(Press([0, 5], false));
    s.apply(Release([30, 35]));
    s.apply(Press([15, 20], false));
    s.apply(Release([-8, 30]));
    assert_eq!(s.area(), Some(Rect::new(-10, 15, 20, 45)));
    s.apply(Press([20, 45], false));
    s.apply(Release([35, 55]));
    s.apply(Nudge([1, 0], true));
    assert_eq!(s.area(), Some(Rect::new(-10, 15, 36, 55)));
}
