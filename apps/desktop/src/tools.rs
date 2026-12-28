use crate::ui::{BLUE, INK, SECONDARY};
use editor::Edit;
use eframe::egui::{self, Color32 as C, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};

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
const SIZE: f32 = 32.;
const PADDING: f32 = 5.;
const SECTION: f32 = 8.;
const TOOL_BREAKS: [usize; 2] = [1, 9];
const ACTION_BREAKS: [usize; 2] = [2, 6];

/// Layout and hit testing use the same scaled geometry, even near screen edges.
pub struct Toolbars {
    rects: [Rect; 2],
    scale: f32,
}

fn fit(screen: Rect, anchor: Pos2, size: Vec2) -> Rect {
    let min = screen.min + Vec2::splat(5.);
    let max = (screen.max - size - Vec2::splat(5.)).max(min);
    Rect::from_min_size(anchor.max(min).min(max), size)
}

impl Toolbars {
    pub fn layout(screen: Rect, area: Rect) -> Self {
        let v = vec2(
            SIZE,
            SIZE * TOOLS.len() as f32 + SECTION * TOOL_BREAKS.len() as f32,
        ) + Vec2::splat(2. * PADDING);
        let h = vec2(
            SIZE * OUTPUT.len() as f32 + SECTION * ACTION_BREAKS.len() as f32,
            SIZE,
        ) + Vec2::splat(2. * PADDING);
        let scale = 1.0_f32
            .min((screen.height() - 10.) / v.y)
            .min((screen.width() - 10.) / (v.x + h.x + 8.))
            .max(0.01);
        let (v, h) = (v * scale, h * scale);
        let gap = 10. * scale;
        let vx = if area.right() + v.x + gap < screen.right() - 5. {
            area.right() + gap
        } else if area.left() - v.x - gap > screen.left() + 5. {
            area.left() - v.x - gap
        } else {
            area.right() - v.x - gap
        };
        let hy = if area.bottom() + h.y + gap < screen.bottom() - 5. {
            area.bottom() + gap
        } else if area.top() - h.y - gap > screen.top() + 5. {
            area.top() - h.y - gap
        } else {
            area.bottom() - h.y - gap
        };
        let mut vr = fit(screen, pos2(vx, area.top()), v);
        let mut hr = fit(screen, pos2(area.right() - h.x, hy), h);
        // Keep both rows reachable even when the crop fills a small display.
        let space = 7. * scale;
        if hr.intersects(vr.expand(space)) {
            if vr.center().x >= screen.center().x {
                let left = vr.left().max(screen.left() + 5. + h.x + space);
                vr = fit(screen, pos2(left, vr.top()), v);
                hr = fit(screen, pos2(vr.left() - space - h.x, hy), h);
            } else {
                let right = vr.right().min(screen.right() - 5. - h.x - space);
                vr = fit(screen, pos2(right - v.x, vr.top()), v);
                hr = fit(screen, pos2(vr.right() + space, hy), h);
            }
        }
        Self {
            rects: [vr, hr],
            scale,
        }
    }
    pub fn label_origin(&self, screen: Rect, area: Rect, size: Vec2) -> Pos2 {
        // Prefer a label beside the crop. A full-screen crop leaves only inside corners.
        let candidates = [
            area.min - vec2(0., size.y + 10.),
            area.left_bottom() + vec2(0., 10.),
            area.min - vec2(size.x + 10., 0.),
            area.right_top() + vec2(10., 0.),
            area.min + vec2(12., 12.),
            screen.min + vec2(12., 12.),
            screen.right_top() + vec2(-size.x - 12., 12.),
            screen.left_bottom() + vec2(12., -size.y - 12.),
            screen.right_bottom() - size - vec2(12., 12.),
        ];
        let mut fallback = None;
        for origin in candidates {
            let rect = fit(screen, origin, size);
            if self.rects.iter().any(|bar| bar.expand(4.).intersects(rect)) {
                continue;
            }
            if !area.expand(6.).intersects(rect) {
                return rect.min;
            }
            if screen.contains_rect(Rect::from_min_size(origin, size)) {
                fallback.get_or_insert(rect.min);
            }
        }
        fallback.unwrap_or(screen.min + vec2(8., 8.))
    }

    pub fn contains(&self, pos: Pos2) -> bool {
        self.rects.iter().any(|r| r.contains(pos))
    }
    pub fn command_at(&self, pos: Pos2) -> Option<Command> {
        self.buttons()
            .find_map(|(r, cmd)| r.contains(pos).then_some(cmd))
    }
    fn buttons(&self) -> impl Iterator<Item = (Rect, Command)> {
        let scale = self.scale;
        [
            (self.rects[0], TOOLS.as_slice(), Vec2::Y, TOOL_BREAKS),
            (self.rects[1], OUTPUT.as_slice(), Vec2::X, ACTION_BREAKS),
        ]
        .into_iter()
        .flat_map(move |(bar, commands, axis, breaks)| {
            let start = bar.min + Vec2::splat(PADDING * scale);
            commands.iter().enumerate().map(move |(i, &cmd)| {
                let gaps = breaks.iter().filter(|&&b| b <= i).count();
                let offset = (SIZE * i as f32 + SECTION * gaps as f32) * scale;
                (
                    Rect::from_min_size(start + axis * offset, Vec2::splat(SIZE * scale)),
                    cmd,
                )
            })
        })
    }
    fn paint_chrome(&self, p: &egui::Painter) {
        for (bar, axis, breaks) in [
            (self.rects[0], Vec2::Y, TOOL_BREAKS),
            (self.rects[1], Vec2::X, ACTION_BREAKS),
        ] {
            glass(p, bar, 20. * self.scale);
            let start = bar.min + Vec2::splat((PADDING + SIZE * 0.5) * self.scale);
            let cross = vec2(axis.y, axis.x) * 10. * self.scale;
            for (i, index) in breaks.into_iter().enumerate() {
                let distance =
                    (SIZE * (index as f32 - 0.5) + SECTION * (i as f32 + 0.5)) * self.scale;
                let mid = start + axis * distance;
                p.line_segment(
                    [mid - cross, mid + cross],
                    Stroke::new(0.8, C::from_black_alpha(42)),
                );
            }
        }
    }
}

pub fn glass(p: &egui::Painter, r: Rect, radius: f32) {
    let radius = egui::CornerRadius::from(radius);
    p.add(
        egui::epaint::Shadow {
            offset: [0, 4],
            blur: 15,
            spread: 0,
            color: C::from_black_alpha(45),
        }
        .as_shape(r, radius),
    );
    p.rect_stroke(
        r.expand(0.5),
        radius,
        Stroke::new(0.75, C::from_black_alpha(36)),
        StrokeKind::Outside,
    );
    p.rect(
        r,
        radius,
        C::from_rgba_unmultiplied(252, 252, 254, 241),
        Stroke::new(1.0, C::from_white_alpha(240)),
        StrokeKind::Inside,
    );
}

pub fn sheet(name: &'static str) -> egui::Modal {
    egui::Modal::new(egui::Id::unique(name))
        .backdrop_color(C::from_rgba_unmultiplied(17, 21, 32, 74))
        .frame(
            egui::Frame::new()
                .inner_margin(22)
                .corner_radius(22)
                .fill(C::from_gray(253))
                .stroke(Stroke::new(1., C::WHITE))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 9],
                    blur: 38,
                    spread: 0,
                    color: C::from_black_alpha(56),
                }),
        )
}

pub fn primary(ui: &mut egui::Ui, title: &str) -> bool {
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for (style, fill) in [
            (&mut widgets.inactive, BLUE),
            (&mut widgets.hovered, C::from_rgb(0, 115, 239)),
            (&mut widgets.active, C::from_rgb(0, 81, 186)),
        ] {
            style.weak_bg_fill = fill;
            style.bg_fill = fill;
            style.bg_stroke = Stroke::NONE;
        }
        ui.add(
            egui::Button::new(egui::RichText::new(title).color(C::WHITE).strong())
                .min_size(vec2(84., 34.))
                .corner_radius(10),
        )
        .clicked()
    })
    .inner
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
        let mut accept = ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        sheet("add-text").show(ctx, |ui| {
            ui.set_width((ctx.viewport_rect().width() - 60.).clamp(146., 336.));
            ui.spacing_mut().item_spacing.y = 13.;
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Add text")
                        .strong()
                        .size(20.)
                        .color(INK),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(22., 22.), egui::Sense::hover());
                    swatch(ui.painter(), r.center(), PALETTE[self.color], 1.);
                    ui.label(
                        egui::RichText::new(format!("{:.0} pt", 14. + WIDTHS[self.width] * 3.))
                            .size(13.)
                            .color(SECONDARY),
                    );
                });
            });
            let field = ui.add(
                egui::TextEdit::singleline(s)
                    .desired_width(f32::INFINITY)
                    .margin(10)
                    .text_color(INK)
                    .hint_text("Type a note"),
            );
            field.request_focus();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                accept |= primary(ui, "Apply");
                cancel |= ui
                    .add(egui::Button::new("Cancel").min_size(vec2(70., 34.)))
                    .clicked();
            });
        });
        let result = (!cancel && accept && !s.trim().is_empty()).then(|| Edit::Text {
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

    pub fn draw_bars(
        &self,
        p: &egui::Painter,
        screen: Rect,
        bars: &Toolbars,
        hover: Option<Pos2>,
        doc: &editor::Document,
    ) {
        bars.paint_chrome(p);
        let active = hover.and_then(|pos| bars.command_at(pos));
        let pressed = p.ctx().input(|i| i.pointer.primary_down());
        let scale = bars.scale;
        for (r, cmd) in bars.buttons() {
            let selected = cmd == Pick(self.tool);
            let hovered = active == Some(cmd);
            let disabled = (cmd == Undo && !doc.can_undo()) || (cmd == Redo && !doc.can_redo());
            let fg = if disabled {
                C::from_rgb(157, 157, 164)
            } else if selected {
                p.circle_filled(
                    r.center(),
                    14.7 * scale,
                    if hovered && pressed {
                        C::from_rgb(0, 81, 186)
                    } else {
                        BLUE
                    },
                );
                C::WHITE
            } else {
                if hovered {
                    p.circle_filled(
                        r.center(),
                        14.7 * scale,
                        C::from_black_alpha(if pressed { 35 } else { 18 }),
                    );
                }
                if cmd == Copy || cmd == Share {
                    BLUE
                } else if cmd == Close && hovered {
                    C::from_rgb(207, 45, 38)
                } else {
                    INK
                }
            };
            self.icon(p, r.center(), cmd, fg, scale);
        }
        if let Some(cmd) = active {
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
            if let Some((r, _)) = bars.buttons().find(|&(_, c)| c == cmd) {
                let galley = p.layout_no_wrap(text.into(), egui::FontId::proportional(12.5), INK);
                let size = galley.size() + vec2(20., 10.);
                let offset = 9. + (SIZE * 0.5 + PADDING) * scale;
                let anchor = if bars.rects[0].contains(r.center()) {
                    let right = r.center().x + offset;
                    let x = if right + size.x < screen.right() - 5. {
                        right
                    } else {
                        r.center().x - offset - size.x
                    };
                    pos2(x, r.center().y - size.y / 2.)
                } else {
                    let bottom = r.center().y + offset;
                    let y = if bottom + size.y < screen.bottom() - 5. {
                        bottom
                    } else {
                        r.center().y - offset - size.y
                    };
                    pos2(r.center().x - size.x / 2., y)
                };
                let bounds = fit(screen, anchor, size);
                glass(p, bounds, 10.);
                p.galley(bounds.min + vec2(10., 5.), galley, INK);
            }
        }
    }

    fn icon(&self, p: &egui::Painter, o: Pos2, c: Command, col: C, s: f32) {
        let stroke = Stroke::new(1.6 * s, col);
        let at = |x: f32, y: f32| o + vec2(x, y) * s;
        let path = |points: &[(f32, f32)]| {
            p.add(egui::Shape::line(
                points.iter().map(|(x, y)| at(*x, *y)).collect(),
                stroke,
            ));
        };
        let curve = |coords: [(f32, f32); 4]| {
            p.add(egui::epaint::CubicBezierShape::from_points_stroke(
                coords.map(|(x, y)| at(x, y)),
                false,
                C::TRANSPARENT,
                stroke,
            ));
        };
        let rect = |a: f32, b: f32, w: f32, h: f32, radius: f32| {
            p.rect_stroke(
                Rect::from_min_size(at(a, b), vec2(w, h) * s),
                radius * s,
                stroke,
                StrokeKind::Middle,
            );
        };
        match c {
            Pick(Select) => {
                path(&[
                    (-6., -8.),
                    (7., 0.),
                    (1., 1.),
                    (4.5, 7.),
                    (1.5, 8.5),
                    (-1.5, 2.5),
                    (-5.5, 6.),
                    (-6., -8.),
                ]);
            }
            Pick(Pen) => {
                path(&[(-7.5, 7.5), (-6., 2.8), (4.5, -7.7)]);
                curve([(4.5, -7.7), (6., -9.), (9., -6.), (7.7, -4.5)]);
                path(&[(7.7, -4.5), (-2.8, 6.), (-7.5, 7.5)]);
                path(&[(2.5, -5.7), (5.7, -2.5)]);
                path(&[(-6., 2.8), (-2.8, 6.)]);
            }
            Pick(Brush) => {
                curve([(-3., 0.), (0., -3.5), (7., -10.), (8., -8.)]);
                curve([(8., -8.), (9., -6.5), (3., 0.), (0., 3.)]);
                path(&[(-3., 0.), (0., 3.)]);
                curve([(-3., 0.), (-8., 0.), (-5., 5.), (-8., 7.)]);
                curve([(-8., 7.), (-4., 8.), (0., 7.), (0., 3.)]);
            }
            Pick(Marker) => {
                path(&[
                    (-7., 4.),
                    (-5., 2.),
                    (-5., 0.),
                    (3., -8.),
                    (8., -3.),
                    (0., 5.),
                    (-2., 5.),
                    (-4., 7.),
                ]);
                path(&[(-4.5, 0.), (0., 4.5)]);
                path(&[(-7., 4.), (-4., 7.)]);
                p.line_segment(
                    [at(-2., 8.), at(7., 8.)],
                    Stroke::new(2.2 * s, C::from_rgb(255, 191, 0)),
                );
            }
            Pick(Line) => {
                path(&[(-6.5, 6.5), (6.5, -6.5)]);
                for k in [-1., 1.] {
                    p.circle_filled(at(k * 6.5, -k * 6.5), 1.75 * s, col);
                }
            }
            Pick(Arrow) => {
                path(&[(-6.7, 6.7), (6.5, -6.5)]);
                path(&[(-3., -6.5), (6.5, -6.5), (6.5, 3.)]);
            }
            Pick(Box) => rect(-8., -6., 16., 12., 2.4),
            Pick(Text) => {
                path(&[(-7., -4.), (-7., -7.), (7., -7.), (7., -4.)]);
                path(&[(0., -7.), (0., 7.)]);
                path(&[(-3.5, 7.), (3.5, 7.)]);
            }
            Pick(Blur) => {
                for x in -2..=2 {
                    for y in -2..=2 {
                        let distance = x * x + y * y;
                        if distance <= 5 {
                            p.circle_filled(
                                at(3.7 * x as f32, 3.7 * y as f32),
                                (1.6 - distance as f32 * 0.18) * s,
                                col,
                            );
                        }
                    }
                }
            }
            Color => swatch(p, o, PALETTE[self.color], s),
            Width => {
                let thickness = WIDTHS[self.width] * s;
                p.rect_filled(
                    Rect::from_center_size(o, vec2(16. * s, thickness)),
                    thickness * 0.5,
                    col,
                );
            }
            Undo | Redo => {
                let k = if c == Undo { 1. } else { -1. };
                path(&[(-3. * k, -7.), (-8. * k, -2.), (-3. * k, 3.)]);
                path(&[(-8. * k, -2.), (0., -2.)]);
                curve([(0., -2.), (6. * k, -2.), (8. * k, 1.), (8. * k, 6.)]);
            }
            Copy => {
                rect(-3.3, -4., 11., 12.5, 2.3);
                path(&[
                    (-6.5, 4.),
                    (-7.2, 3.5),
                    (-7.7, 2.5),
                    (-7.7, -6.5),
                    (-7., -7.8),
                    (-5.5, -8.2),
                    (1.7, -8.2),
                    (3., -7.7),
                    (3.5, -7.),
                ]);
            }
            Save => {
                path(&[
                    (-7.5, 2.),
                    (-7.5, 5.5),
                    (-7., 6.6),
                    (-6., 7.),
                    (6., 7.),
                    (7., 6.6),
                    (7.5, 5.5),
                    (7.5, 2.),
                ]);
                path(&[(0., -8.), (0., 3.)]);
                path(&[(-4., -1.), (0., 3.), (4., -1.)]);
            }
            Print => {
                path(&[(-5., -3.), (-5., -8.), (5., -8.), (5., -3.)]);
                path(&[
                    (-5., 4.),
                    (-8., 4.),
                    (-8., -2.),
                    (-7., -3.),
                    (7., -3.),
                    (8., -2.),
                    (8., 4.),
                    (5., 4.),
                ]);
                p.circle_filled(at(5.5, -0.5), 0.9 * s, col);
                rect(-5., 2., 10., 6., 0.8);
            }
            Share => share_icon(p, o, s, col),
            Close => {
                path(&[(-5.7, -5.7), (5.7, 5.7)]);
                path(&[(5.7, -5.7), (-5.7, 5.7)]);
            }
        }
    }
}

pub fn share_icon(p: &egui::Painter, o: Pos2, s: f32, col: C) {
    let at = |x: f32, y: f32| o + vec2(x, y) * s;
    let stroke = Stroke::new(1.6 * s, col);
    p.add(egui::Shape::line(
        vec![
            at(-3.6, -2.),
            at(-5.4, -2.),
            at(-6.6, -1.4),
            at(-7., -0.2),
            at(-7., 6.),
            at(-6.45, 7.5),
            at(-5., 8.),
            at(5., 8.),
            at(6.45, 7.5),
            at(7., 6.),
            at(7., -0.2),
            at(6.6, -1.4),
            at(5.4, -2.),
            at(3.6, -2.),
        ],
        stroke,
    ));
    p.line_segment([at(0., 2.8), at(0., -8.5)], stroke);
    p.add(egui::Shape::line(
        vec![at(-3.5, -5.), at(0., -8.5), at(3.5, -5.)],
        stroke,
    ));
}

fn swatch(p: &egui::Painter, o: Pos2, [r, g, b]: [u8; 3], s: f32) {
    let mut ring = egui::Mesh::default();
    for i in 0..=32 {
        let t = i as f32 / 32.;
        let direction = Vec2::angled(t * std::f32::consts::TAU);
        let color = C::from(egui::ecolor::Hsva::new(t, 0.88, 1., 1.));
        for radius in [7.6, 9.5] {
            ring.colored_vertex(o + direction * (s * radius), color);
        }
        if i > 0 {
            let j = 2 * i;
            ring.add_triangle(j - 2, j - 1, j);
            ring.add_triangle(j - 1, j + 1, j);
        }
    }
    p.add(egui::Shape::mesh(ring));
    p.circle(
        o,
        5.7 * s,
        C::from_rgb(r, g, b),
        Stroke::new(0.5, C::from_black_alpha(35)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_remain_reachable_for_small_and_edge_to_edge_selections() {
        for size in [
            vec2(260., 220.),
            vec2(390., 300.),
            vec2(800., 500.),
            vec2(1600., 900.),
        ] {
            let screen = Rect::from_min_size(pos2(0., 0.), size);
            for corner in [
                screen.left_top(),
                screen.right_top(),
                screen.left_bottom(),
                screen.right_bottom(),
                screen.center(),
            ] {
                for extent in [Vec2::splat(12.), size * 0.65, size * 2.] {
                    let area = Rect::from_center_size(corner, extent).intersect(screen);
                    let bars = Toolbars::layout(screen, area);
                    let [v, h] = bars.rects;
                    assert!(screen.contains_rect(v) && screen.contains_rect(h));
                    assert!(!v.intersects(h));
                    let pill = vec2(110., 27.);
                    let dims = Rect::from_min_size(bars.label_origin(screen, area, pill), pill);
                    assert!(screen.contains_rect(dims));
                    assert!(
                        !v.intersects(dims) && !h.intersects(dims),
                        "{area:?} {v:?} {h:?} {dims:?}"
                    );
                    for (rect, cmd) in bars.buttons() {
                        assert!(screen.contains_rect(rect));
                        assert!(bars.command_at(rect.center()) == Some(cmd));
                    }
                }
            }
        }
    }
}
