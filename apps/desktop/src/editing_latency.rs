use super::*;
use std::hint::black_box;
use std::time::{Duration, Instant};

fn report(name: &str, values: &mut [Duration]) {
    values.sort_unstable();
    println!(
        "{name}: median {:.3} us, p95 {:.3} us ({})",
        values[values.len() / 2].as_secs_f64() * 1e6,
        values[(values.len() * 95).div_ceil(100) - 1].as_secs_f64() * 1e6,
        values.len()
    );
}

// Time real editor input and texture preparation without reading the desktop or using a GPU.
#[test]
#[ignore = "manual release benchmark using synthetic 4K screenshots"]
fn editing_latency() {
    for max in [8192, 2048] {
        println!("Maximum texture side {max}");
        bench_edits(max);
    }
}

fn bench_edits(max: usize) {
    let (w, h) = (3840, 2160);
    let ctx = egui::Context::default();
    let _ = ctx.run_ui(
        RawInput {
            max_texture_side: Some(max),
            ..Default::default()
        },
        |_| (),
    );
    let mut launch = Vec::new();
    let mut plain = Vec::new();
    let mut marks = Vec::new();
    let mut exports = Vec::new();
    let mut overlay = None;
    for _ in 0..10 {
        let frames = FrameSet::single(RgbaImage::from_fn(w, h, |x, y| {
            Rgba([(x / 8) as u8, (y / 5) as u8, (x ^ y) as u8, 255])
        }))
        .unwrap();
        let start = Instant::now();
        let mut editor = Overlay::new(&ctx, frames);
        launch.push(start.elapsed());
        frame(&ctx, &mut editor, vec![]);
        editor
            .selection
            .apply(Input::Toggle(editor.frames.bounds()));
        let start = Instant::now();
        let crop = editor.export().unwrap();
        black_box(&crop.pixels);
        plain.push(start.elapsed());
        overlay = Some(editor);
    }
    let mut editor = overlay.unwrap();
    let draw = |editor: &mut Overlay, tool, start, end| {
        editor.tools.tool = tool;
        frame(
            &ctx,
            editor,
            vec![pointer(start, true, false), pointer(end, false, false)],
        );
        frame(&ctx, editor, vec![]);
    };
    draw(&mut editor, Tool::Blur, pos2(74., 105.), pos2(265., 226.));
    for n in 0..32 {
        let p = pos2(120. + (n % 4) as f32 * 110., 78. + (n / 4) as f32 * 40.);
        let start = Instant::now();
        draw(&mut editor, Tool::Arrow, p, p + vec2(57., 16.));
        marks.push(start.elapsed());
        let start = Instant::now();
        let crop = editor.export().unwrap();
        black_box(&crop.pixels);
        exports.push(start.elapsed());
    }
    assert_eq!(editor.doc.edits().len(), 33);
    let reference = flatten(
        &editor.frames,
        &plan_crop(&editor.frames, editor.frames.bounds()).unwrap(),
        editor.doc.edits(),
    );
    assert!(editor.export().unwrap().pixels == reference.pixels);
    report("CPU prepare frozen texture", &mut launch);
    report("Unmarked crop", &mut plain);
    report("Add arrow after blur (two UI frames)", &mut marks);
    report(
        "Prepare marked crop for output (excludes encoding and I/O)",
        &mut exports,
    );
}
