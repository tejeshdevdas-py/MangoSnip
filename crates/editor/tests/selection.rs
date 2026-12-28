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
