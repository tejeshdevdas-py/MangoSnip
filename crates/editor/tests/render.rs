use editor::{Document, Edit, Frame, FrameSet, Rect, flatten, plan_crop};
use image::{Rgba, RgbaImage};

const PAPER: Rgba<u8> = Rgba([245, 245, 240, 255]);
const BORDER: Rgba<u8> = Rgba([230, 1, 255, 255]);
const INK: [u8; 3] = [12, 72, 230];

fn fixture() -> (FrameSet, Rect) {
    let area = Rect::new(4, 4, 68, 52);
    let image = RgbaImage::from_fn(72, 56, |x, y| {
        if area.contains([x as i32, y as i32]) {
            PAPER
        } else {
            BORDER
        }
    });
    (FrameSet::single(image).unwrap(), area)
}

fn line() -> Edit {
    Edit::Line {
        from: [2, 20],
        to: [70, 20],
        color: INK,
        width: 4.0,
    }
}

#[test]
fn undo_matches_source() {
    let (frames, area) = fixture();
    let plan = plan_crop(&frames, area).unwrap();
    let render = |d: &Document| flatten(&frames, &plan, d.edits()).pixels;
    let mut doc = Document::default();
    let original = render(&doc);
    assert!(!doc.undo());
    doc.apply(line());
    let marked = render(&doc);
    assert_ne!(original, marked);
    assert!(doc.can_undo() && doc.undo());
    assert_eq!(render(&doc), original);
    assert!(doc.can_redo() && doc.redo());
    assert_eq!(render(&doc), marked);
    assert!(doc.undo());
    doc.apply(Edit::Rectangle {
        area,
        color: INK,
        width: 3.0,
    });
    assert!(!doc.redo());
    assert_eq!(doc.edits().len(), 1);
}

#[test]
fn resize_clips_marks() {
    let (frames, area) = fixture();
    let render = |r| flatten(&frames, &plan_crop(&frames, r).unwrap(), &[line()]).pixels;
    let full = render(area);
    assert_eq!(&full.get_pixel(0, 16).0[..3], &INK);
    let smaller = render(Rect::new(10, 6, 40, 30));
    assert_eq!(
        smaller,
        image::imageops::crop_imm(&full, 6, 2, 30, 24).to_image()
    );
    assert!(
        render(Rect::new(4, 24, 68, 52))
            .pixels()
            .all(|p| *p == PAPER)
    );
}

#[test]
fn outside_pixels_absent() {
    let (frames, area) = fixture();
    let edits = [
        Edit::Pen {
            points: vec![[0, 2], [71, 2]],
            color: INK,
            width: 2.0,
        },
        Edit::Blur {
            area: frames.bounds(),
            radius: 5.0,
        },
    ];
    let crop = flatten(&frames, &plan_crop(&frames, area).unwrap(), &edits);
    let decoded = image::load_from_memory(crop.png().unwrap().as_bytes())
        .unwrap()
        .to_rgba8();
    assert_eq!(decoded, RgbaImage::from_pixel(64, 48, PAPER));
}

#[test]
fn negative_origin_and_scale_apply_to_dots_and_strokes() {
    let frames = FrameSet::new(vec![
        Frame::new(
            Rect::new(-16, -12, 0, 0),
            RgbaImage::from_pixel(16, 12, PAPER),
        )
        .unwrap(),
        Frame::new(
            Rect::new(0, -12, 16, 0),
            RgbaImage::from_pixel(32, 24, PAPER),
        )
        .unwrap(),
    ])
    .unwrap();
    let plan = plan_crop(&frames, Rect::new(-10, -10, 10, -1)).unwrap();
    let edits = [
        Edit::Pen {
            points: vec![[-5, -8]],
            color: INK,
            width: 3.0,
        },
        Edit::Brush {
            points: vec![[-8, -4], [0, -4], [8, -4]],
            color: INK,
            width: 3.0,
        },
    ];
    let image = flatten(&frames, &plan, &edits).pixels;
    assert_eq!(image.dimensions(), (40, 18));
    assert_eq!(&image.get_pixel(10, 4).0[..3], &INK);
    assert_eq!(*image.get_pixel(14, 4), PAPER);
    for x in 4..36 {
        assert_eq!(&image.get_pixel(x, 10).0[..3], &INK);
        assert_eq!(*image.get_pixel(x, 8), PAPER);
    }
}

#[test]
fn arrow_has_a_head_and_rectangle_is_hollow() {
    let (frames, area) = fixture();
    let edits = [
        Edit::Arrow {
            from: [10, 20],
            to: [42, 20],
            color: INK,
            width: 3.0,
        },
        Edit::Rectangle {
            area: Rect::new(12, 30, 60, 45),
            color: INK,
            width: 4.0,
        },
    ];
    let image = flatten(&frames, &plan_crop(&frames, area).unwrap(), &edits).pixels;
    for (x, y) in [(26, 10), (26, 22), (12, 16), (8, 33), (28, 41)] {
        assert_eq!(&image.get_pixel(x, y).0[..3], &INK);
    }
    assert_eq!(*image.get_pixel(28, 33), PAPER);
}

#[test]
fn marker_shows_the_underlying_image_and_output_stays_opaque() {
    let image = RgbaImage::from_fn(24, 16, |x, _| {
        if x < 12 {
            PAPER
        } else {
            Rgba([200, 80, 90, 0])
        }
    });
    let frames = FrameSet::single(image).unwrap();
    let edit = Edit::Marker {
        points: vec![[2, 8], [22, 8]],
        color: INK,
        width: 6.0,
    };
    let out = flatten(
        &frames,
        &plan_crop(&frames, frames.bounds()).unwrap(),
        &[edit],
    )
    .pixels;
    assert_eq!(out.get_pixel(18, 0).0, [0, 0, 0, 255]);
    let light = out.get_pixel(6, 8);
    let dark = out.get_pixel(18, 8);
    assert!(INK[0] < light[0] && light[0] < PAPER[0]);
    assert!(0 < dark[2] && dark[2] < INK[2]);
    assert!(out.pixels().all(|pixel| pixel[3] == 255));
}

#[test]
fn blur_affects_only_its_region_and_earlier_edits() {
    let (frames, area) = fixture();
    let plan = plan_crop(&frames, area).unwrap();
    let blur = Edit::Blur {
        area: Rect::new(16, 6, 36, 36),
        radius: 4.0,
    };
    let before = flatten(&frames, &plan, &[line(), blur.clone()]).pixels;
    let after = flatten(&frames, &plan, &[blur, line()]).pixels;
    assert_eq!(&after.get_pixel(16, 16).0[..3], &INK);
    assert!(before.get_pixel(16, 16)[0] > INK[0]);
    assert!(before.get_pixel(16, 20)[0] < PAPER[0]);
    for (x, y, p) in before.enumerate_pixels() {
        if !(12..32).contains(&x) || !(2..32).contains(&y) {
            assert_eq!(p, after.get_pixel(x, y));
        }
    }
}

#[test]
fn text_renders_multiple_lines_and_clips_at_the_crop() {
    let (frames, area) = fixture();
    let edit = Edit::Text {
        at: [6, 5],
        text: "Café\nλЖ 😀".into(),
        size: 18.0,
        color: INK,
    };
    let render = |r| {
        flatten(
            &frames,
            &plan_crop(&frames, r).unwrap(),
            std::slice::from_ref(&edit),
        )
        .pixels
    };
    let full = render(area);
    for start in [0, 20] {
        assert!(
            image::imageops::crop_imm(&full, 0, start, 64, 18)
                .to_image()
                .pixels()
                .any(|p| *p != PAPER)
        );
    }
    assert_eq!(
        render(Rect::new(12, 13, 30, 32)),
        image::imageops::crop_imm(&full, 8, 9, 18, 19).to_image()
    );
}
