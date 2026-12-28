use editor::Edit;
use eframe::egui::{self, Color32 as C, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};

pub const MINT: C = C::from_rgb(99, 234, 198);
pub const DARK: C = C::from_rgb(19, 31, 42);
pub const WHITE: C = C::from_rgb(239, 246, 247);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Select,
    Pen,
    Brush,
    Marker,
    Line,
    Arrow,
    Box,
    Text,
    Blur,
}
use Tool::*;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Pick(Tool),
    Color,
    Width,
    Undo,
    Redo,
    Copy,
    Save,
    Print,
    Share,
    Close,
}
use Command::*;
const TOOLS: [Command; 11] = [
    Pick(Select),
    Pick(Pen),
    Pick(Brush),
    Pick(Marker),
    Pick(Line),
    Pick(Arrow),
    Pick(Box),
    Pick(Text),
    Pick(Blur),
    Color,
    Width,
];
const OUTPUT: [Command; 7] = [Undo, Redo, Print, Share, Save, Copy, Close];
const PADDING: f32 = 5.;

/// Hit testing uses the exact rectangles painted for this frame.
pub struct Toolbars {
    rects: [Rect; 2],
    size: f32,
}
impl Toolbars {
    pub fn contains(&self, pos: Pos2) -> bool {
        self.rects.iter().any(|r| r.contains(pos))
    }
    pub fn command_at(&self, pos: Pos2) -> Option<Command> {
        self.buttons()
            .find_map(|(r, cmd)| r.contains(pos).then_some(cmd))
    }
    fn buttons(&self) -> impl Iterator<Item = (Rect, Command)> {
        let size = self.size;
        [
            (self.rects[0], TOOLS.as_slice(), Vec2::Y),
            (self.rects[1], OUTPUT.as_slice(), Vec2::X),
        ]
        .into_iter()
        .flat_map(move |(bar, commands, axis)| {
            let start = bar.min + Vec2::splat(PADDING);
            commands.iter().enumerate().map(move |(i, &cmd)| {
                (
                    Rect::from_min_size(start + axis * size * i as f32, Vec2::splat(size)),
                    cmd,
                )
            })
        })
    }
}
const PALETTE: [[u8; 3]; 7] = [
    [250, 75, 77],
    [255, 213, 50],
    [55, 223, 137],
    [57, 169, 255],
    [156, 92, 245],
    [250, 250, 250],
    [10, 15, 20],
];
const WIDTHS: [f32; 4] = [3., 5., 8., 1.5];
#[derive(Default)]
pub struct Tools {
    pub tool: Tool,
    color: usize,
    width: usize,
    pub points: Vec<[i32; 2]>,
    pub text: Option<([i32; 2], String)>,
}
impl Tools {
    pub fn option(&mut self, c: Command) {
        match c {
            Pick(t) => self.tool = t,
            Color => self.color = (self.color + 1) % PALETTE.len(),
            Width => self.width = (self.width + 1) % WIDTHS.len(),
            _ => {}
        }
    }
    pub fn stroke(&self) -> Option<Edit> {
        let from = *self.points.first()?;
        let to = *self.points.last()?;
        let color = PALETTE[self.color];
        let width = WIDTHS[self.width];
        let area = editor::Rect::from_points(from, to);
        Some(match self.tool {
            Pen => Edit::Pen {
                points: self.points.clone(),
                color,
                width,
            },
            Brush => Edit::Brush {
                points: self.points.clone(),
                color,
                width: width * 2.5,
            },
            Marker => Edit::Marker {
                points: self.points.clone(),
                color,
                width: width * 5.,
            },
            Line => Edit::Line {
                from,
                to,
                color,
                width,
            },
            Arrow => Edit::Arrow {
                from,
                to,
                color,
                width,
            },
            Box if area.valid() => Edit::Rectangle { area, color, width },
            Blur if area.valid() => Edit::Blur {
                area,
                radius: width * 3.,
            },
            _ => return None,
        })
    }
    pub fn text_edit(&mut self, ctx: &egui::Context) -> Option<Edit> {
        let (at, s) = self.text.as_mut()?;
        let mut accept = false;
        let mut cancel = false;
        egui::Window::new("Add text")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(s)
                        .desired_width(300.)
                        .hint_text("Type a note"),
                );
                field.request_focus();
                ui.horizontal(|ui| {
                    accept = ui.button("Apply").clicked()
                        || ctx.input(|i| i.key_pressed(egui::Key::Enter));
                    cancel = ui.button("Cancel").clicked()
                        || ctx.input(|i| i.key_pressed(egui::Key::Escape));
                });
            });
        let result = (accept && !s.trim().is_empty()).then(|| Edit::Text {
            at: *at,
            text: s.clone(),
            size: 14. + WIDTHS[self.width] * 3.,
            color: PALETTE[self.color],
        });
        if cancel || accept {
            self.text = None;
        }
        result
    }
    pub fn bars(
        &self,
        p: &egui::Painter,
        screen: Rect,
        area: Rect,
        hover: Option<Pos2>,
    ) -> Toolbars {
        let size = 32.0_f32
            .min((screen.height() - 20.) / 11.)
            .min((screen.width() - 20.) / OUTPUT.len() as f32)
            .max(17.);
        let v = vec2(size, size * TOOLS.len() as f32) + Vec2::splat(PADDING * 2.);
        let h = vec2(size * OUTPUT.len() as f32, size) + Vec2::splat(PADDING * 2.);
        let fit = |xy: Pos2, s: Vec2| {
            xy.max(screen.min + Vec2::splat(5.))
                .min(screen.max - s - Vec2::splat(5.))
        };
        let vx = if area.right() + v.x + 9. < screen.right() {
            area.right() + 9.
        } else if area.left() > v.x + 9. {
            area.left() - v.x - 9.
        } else {
            area.right() - v.x - 9.
        };
        let vr = Rect::from_min_size(fit(pos2(vx, area.top()), v), v);
        let hy = if area.bottom() + h.y + 9. < screen.bottom() {
            area.bottom() + 9.
        } else if area.top() > h.y + 9. {
            area.top() - h.y - 9.
        } else {
            area.bottom() - h.y - 9.
        };
        let mut hr = Rect::from_min_size(fit(pos2(area.right() - h.x, hy), h), h);
        if hr.intersects(vr.expand(5.)) {
            let nx = if vr.left() > h.x + 12. {
                vr.left() - h.x - 7.
            } else {
                vr.right() + 7.
            };
            hr = Rect::from_min_size(fit(pos2(nx, hy), h), h);
        }
        let bars = Toolbars {
            rects: [vr, hr],
            size,
        };
        let active = hover.and_then(|pos| bars.command_at(pos));
        for bar in bars.rects {
            p.rect_filled(
                bar.translate(vec2(0., 2.)).expand(1.),
                9,
                C::from_black_alpha(65),
            );
            p.rect_filled(bar, 8, DARK);
            p.rect_stroke(
                bar,
                8,
                Stroke::new(1.0_f32, C::from_white_alpha(48)),
                StrokeKind::Inside,
            );
        }
        for (r, cmd) in bars.buttons() {
            let selected = cmd == Pick(self.tool) || cmd == Copy;
            if selected || active == Some(cmd) {
                p.rect_filled(
                    r.shrink(1.),
                    5,
                    if selected {
                        MINT
                    } else {
                        C::from_white_alpha(36)
                    },
                );
            }
            self.icon(p, r.center(), cmd, if selected { DARK } else { WHITE });
        }
        if let (Some(pt), Some(cmd)) = (hover, active) {
            let text = match cmd {
                Pick(Select) => "Move / resize",
                Pick(Pen) => "Pen",
                Pick(Brush) => "Brush",
                Pick(Marker) => "Highlighter",
                Pick(Line) => "Line",
                Pick(Arrow) => "Arrow",
                Pick(Box) => "Rectangle",
                Pick(Text) => "Text",
                Pick(Blur) => "Blur",
                Color => "Cycle color",
                Width => "Line width",
                Undo => "Undo",
                Redo => "Redo",
                Copy => "Copy",
                Save => "Save as",
                Print => "Print",
                Share if cfg!(target_os = "macos") => "Share link (Cmd+D)",
                Share => "Share link (Ctrl+D)",
                Close => "Cancel",
            };
            let s = vec2(text.len() as f32 * 7. + 14., 24.);
            let r = Rect::from_min_size(fit(pt + vec2(15., 18.), s), s);
            p.rect_filled(r, 5, DARK);
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(12.),
                WHITE,
            );
        }
        bars
    }
    fn icon(&self, p: &egui::Painter, o: Pos2, c: Command, col: C) {
        let stroke = Stroke::new(1.7_f32, col);
        let at = |x: f32, y: f32| o + vec2(x, y);
        let path = |points: &[(f32, f32)]| {
            p.add(egui::Shape::line(
                points.iter().map(|(x, y)| at(*x, *y)).collect(),
                stroke,
            ));
        };
        let rect = |a: f32, b: f32, w: f32, h: f32| {
            p.rect_stroke(
                Rect::from_min_size(at(a, b), vec2(w, h)),
                1,
                stroke,
                StrokeKind::Middle,
            );
        };
        match c {
            Pick(Select) => path(&[(-6., -8.), (8., 0.), (1., 2.), (-2., 8.), (-6., -8.)]),
            Pick(Pen) | Pick(Brush) | Pick(Marker) => {
                path(&[
                    (-7., 7.),
                    (-6., 3.),
                    (4., -7.),
                    (7., -4.),
                    (-3., 6.),
                    (-7., 7.),
                ]);
                if c == Pick(Brush) {
                    p.circle_filled(at(-5., 5.), 3.8, col);
                }
                if c == Pick(Marker) {
                    p.line_segment([at(-2., 7.), at(7., 7.)], Stroke::new(3.0_f32, MINT));
                }
            }
            Pick(Line) => path(&[(-7., 7.), (7., -7.)]),
            Pick(Arrow) => {
                p.arrow(at(-7., 7.), vec2(14., -14.), stroke);
            }
            Pick(Box) => rect(-7., -6., 14., 12.),
            Pick(Text) => {
                path(&[(-7., -4.), (-7., -7.), (7., -7.), (7., -4.)]);
                path(&[(0., -7.), (0., 7.)]);
                path(&[(-4., 7.), (4., 7.)]);
            }
            Pick(Blur) => {
                for x in -1..=1 {
                    for y in -1..=1 {
                        p.circle_filled(
                            at(5. * x as f32, 5. * y as f32),
                            if (x + y) % 2 == 0 { 1.9 } else { 1.2 },
                            col,
                        );
                    }
                }
            }
            Color => {
                let [r, g, b] = PALETTE[self.color];
                p.circle(o, 7., C::from_rgb(r, g, b), Stroke::new(1.0_f32, WHITE));
            }
            Width => {
                p.circle_filled(o, WIDTHS[self.width] * 0.75 + 1., col);
            }
            Undo | Redo => {
                let f = if c == Undo { 1. } else { -1. };
                path(&[(-3. * f, -7.), (-8. * f, -2.), (-3. * f, 3.)]);
                path(&[(-8. * f, -2.), (3. * f, -2.), (6. * f, 0.), (7. * f, 5.)]);
            }
            Copy => {
                rect(-3., -4., 10., 12.);
                path(&[(-6., 4.), (-8., 4.), (-8., -8.), (3., -8.), (3., -7.)]);
            }
            Save => {
                path(&[(-7., 2.), (-7., 7.), (7., 7.), (7., 2.)]);
                path(&[(0., -8.), (0., 3.)]);
                path(&[(-4., -1.), (0., 3.), (4., -1.)]);
            }
            Print => {
                rect(-8., -3., 16., 7.);
                rect(-5., 3., 10., 5.);
                rect(-5., -8., 10., 5.);
            }
            Share => {
                path(&[(-7., 2.), (-7., 7.), (7., 7.), (7., 2.)]);
                path(&[(0., 3.), (0., -8.)]);
                path(&[(-4., -4.), (0., -8.), (4., -4.)]);
            }
            Close => {
                path(&[(-6., -6.), (6., 6.)]);
                path(&[(6., -6.), (-6., 6.)]);
            }
        }
    }
}
