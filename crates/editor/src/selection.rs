use crate::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Copy,
    Cancel,
    Save,
}
#[derive(Clone, Copy, Debug)]
pub enum Input {
    Press([i32; 2], bool),
    Motion([i32; 2]),
    Release([i32; 2]),
    Nudge([i32; 2], bool),
    Toggle(Rect),
    Copy,
    Cancel,
    Save,
}
#[derive(Clone, Copy, Debug)]
enum Drag {
    Fresh([i32; 2], bool),
    Move(Rect, [i32; 2]),
    Resize(Rect, [i32; 2], [i32; 2]),
}

pub struct Selection {
    desktop: Rect,
    area: Option<Rect>,
    drag: Option<Drag>,
    restore: Option<Option<Rect>>,
    handle: i32,
    edge: [i32; 2],
}
impl Selection {
    pub fn new(desktop: Rect) -> Self {
        Self {
            desktop,
            area: None,
            drag: None,
            restore: None,
            handle: 4,
            edge: [1, 1],
        }
    }
    pub fn area(&self) -> Option<Rect> {
        self.area
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    pub fn set_handle_radius(&mut self, r: i32) {
        self.handle = r.max(1)
    }
    pub fn hit_edge(&self, [x, y]: [i32; 2]) -> [i32; 2] {
        let Some(r) = self.area else { return [0, 0] };
        let near = |a: i32, b: i32| a.abs_diff(b) <= self.handle as u32;
        let edge = |n: i32, a: i32, b: i32| {
            if near(n, a) && n.abs_diff(a) <= n.abs_diff(b) {
                -1
            } else if near(n, b) {
                1
            } else {
                0
            }
        };
        let dx = edge(x, r.left, r.right);
        let dy = edge(y, r.top, r.bottom);
        if dx != 0 && (dy != 0 || near(y, r.top + r.height() / 2))
            || dy != 0 && near(x, r.left + r.width() / 2)
        {
            [dx, dy]
        } else {
            [0, 0]
        }
    }
    fn moved(&self, r: Rect, [x, y]: [i32; 2]) -> Rect {
        let dx = x.clamp(self.desktop.left - r.left, self.desktop.right - r.right);
        let dy = y.clamp(self.desktop.top - r.top, self.desktop.bottom - r.bottom);
        Rect::new(r.left + dx, r.top + dy, r.right + dx, r.bottom + dy)
    }
    fn resized(&self, mut r: Rect, [x, y]: [i32; 2], [dx, dy]: [i32; 2]) -> Rect {
        if dx < 0 {
            r.left = x.min(r.right - 1)
        } else if dx > 0 {
            r.right = x.max(r.left + 1)
        }
        if dy < 0 {
            r.top = y.min(r.bottom - 1)
        } else if dy > 0 {
            r.bottom = y.max(r.top + 1)
        }
        r
    }
    pub fn apply(&mut self, input: Input) -> Option<Action> {
        use Input::*;
        match input {
            Press(p, quick) => {
                let p = self.desktop.clamp(p);
                let edge = self.hit_edge(p);
                self.drag = Some(match self.area {
                    Some(r) if edge != [0, 0] => {
                        self.edge = edge;
                        Drag::Resize(r, edge, p)
                    }
                    Some(r) if r.contains(p) => Drag::Move(r, p),
                    _ => {
                        self.restore = None;
                        self.area = None;
                        self.edge = [1, 1];
                        Drag::Fresh(p, quick)
                    }
                });
            }
            Motion(p) | Release(p) => {
                let [x, y] = self.desktop.clamp(p);
                let drag = self.drag?;
                let previous = self.area;
                self.area = match drag {
                    Drag::Fresh(start, _) => {
                        let r = Rect::from_points(start, [x, y]);
                        r.valid().then_some(r)
                    }
                    Drag::Move(r, [a, b]) => Some(self.moved(r, [x - a, y - b])),
                    Drag::Resize(r, edge, [a, b]) => {
                        let x0 = if edge[0] < 0 { r.left } else { r.right };
                        let y0 = if edge[1] < 0 { r.top } else { r.bottom };
                        let p = self
                            .desktop
                            .clamp([x0.saturating_add(x - a), y0.saturating_add(y - b)]);
                        Some(self.resized(r, p, edge))
                    }
                };
                if self.area != previous {
                    self.restore = None;
                }
                if matches!(input, Release(_)) {
                    self.drag = None;
                    if matches!(drag, Drag::Fresh(_, true)) && self.area.is_some() {
                        return Some(Action::Copy);
                    }
                }
            }
            Nudge(delta, resize) => {
                let r = self.area?;
                self.restore = None;
                self.area = Some(if resize {
                    let [dx, dy] = self.edge;
                    let x = if dx < 0 { r.left } else { r.right };
                    let y = if dy < 0 { r.top } else { r.bottom };
                    let p = self
                        .desktop
                        .clamp([x.saturating_add(delta[0]), y.saturating_add(delta[1])]);
                    self.resized(r, p, self.edge)
                } else {
                    self.moved(r, delta)
                });
            }
            Toggle(screen) => {
                self.drag = None;
                if let Some(old) = self.restore.take() {
                    self.area = old
                } else {
                    self.restore = Some(self.area);
                    self.area = self.desktop.intersection(screen)
                }
            }
            Copy => return self.area.map(|_| Action::Copy),
            Save => return self.area.map(|_| Action::Save),
            Cancel => {
                *self = Self::new(self.desktop);
                return Some(Action::Cancel);
            }
        }
        None
    }
}
