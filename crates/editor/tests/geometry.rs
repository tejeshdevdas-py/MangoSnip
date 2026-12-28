use editor::{Frame, FrameSet, Rect, flatten, plan_crop};
use image::{Rgba, RgbaImage};

#[test]
fn fractional_display_rounds_both_edges_on_the_native_grid() {
    let f = FrameSet::new(vec![
        Frame::new(
            Rect::new(-3, 0, 0, 3),
            RgbaImage::from_fn(5, 5, |x, y| Rgba([x as u8, y as u8, 0, 255])),
        )
        .unwrap(),
    ])
    .unwrap();
    let p = plan_crop(&f, Rect::new(-2, 1, -1, 2)).unwrap();
    assert_eq!(p.size(), [1, 1]);
    assert_eq!(
        flatten(&f, &p, &[]).pixels.get_pixel(0, 0).0,
        [2, 2, 0, 255]
    );
}
fn tile(x: i32, scale: u32, red: u8) -> Frame {
    Frame::new(
        Rect::new(x, 0, x + 10, 10),
        RgbaImage::from_pixel(10 * scale, 10 * scale, Rgba([red, 0, 0, 255])),
    )
    .unwrap()
}
#[test]
fn reverse_drag() {
    let r = Rect::from_points([30, 20], [10, 5]);
    assert_eq!((r.width(), r.height()), (20, 15));
}
#[test]
fn mixed_seam() {
    let frames = FrameSet::new(vec![tile(-10, 1, 1), tile(0, 2, 2)]).unwrap();
    let plan = plan_crop(&frames, frames.bounds()).unwrap();
    let crop = flatten(&frames, &plan, &[]);
    assert_eq!(crop.pixels.dimensions(), (40, 20));
    for (x, _, p) in crop.pixels.enumerate_pixels() {
        assert_eq!(p[0], if x < 20 { 1 } else { 2 });
        assert_eq!(p[3], 255);
    }
    let tiny = plan_crop(&frames, Rect::new(-1, 1, 0, 2)).unwrap();
    assert_eq!(tiny.size(), [1, 1]);
}
#[test]
fn reject_invalid_and_black_gaps() {
    let f = FrameSet::new(vec![tile(-12, 1, 4), tile(0, 1, 2)]).unwrap();
    for r in [
        Rect::new(-2, 0, 0, 1),
        Rect::new(0, 0, 0, 3),
        Rect::new(i32::MIN, 0, i32::MAX, 8),
    ] {
        assert!(plan_crop(&f, r).is_err());
    }
    let crop = flatten(&f, &plan_crop(&f, f.bounds()).unwrap(), &[]);
    assert_eq!(crop.pixels.get_pixel(10, 0).0, [0, 0, 0, 255]);
    assert_eq!(crop.pixels.get_pixel(12, 0)[0], 2);
}
#[test]
fn encode_only_selected_pixels() {
    let f = FrameSet::new(vec![
        Frame::new(
            Rect::new(0, 0, 5, 5),
            RgbaImage::from_fn(5, 5, |x, y| Rgba([x as u8, y as u8, 17, 255])),
        )
        .unwrap(),
    ])
    .unwrap();
    let cropped = flatten(&f, &plan_crop(&f, Rect::new(2, 1, 4, 4)).unwrap(), &[]);
    let png = cropped.png().unwrap();
    let p = image::load_from_memory(png.as_bytes()).unwrap().to_rgba8();
    assert_eq!(p.dimensions(), (2, 3));
    assert_eq!(p.get_pixel(1, 2).0, [3, 3, 17, 255]);
}
