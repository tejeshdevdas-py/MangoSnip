use crate::Rect;

/// Coordinates and sizes are in desktop units. Changing the crop never moves a mark.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Pen {
        points: Vec<[i32; 2]>,
        color: [u8; 3],
        width: f32,
    },
    Brush {
        points: Vec<[i32; 2]>,
        color: [u8; 3],
        width: f32,
    },
    Marker {
        points: Vec<[i32; 2]>,
        color: [u8; 3],
        width: f32,
    },
    Line {
        from: [i32; 2],
        to: [i32; 2],
        color: [u8; 3],
        width: f32,
    },
    Arrow {
        from: [i32; 2],
        to: [i32; 2],
        color: [u8; 3],
        width: f32,
    },
    Rectangle {
        area: Rect,
        color: [u8; 3],
        width: f32,
    },
    Text {
        /// Top left of the first line.
        at: [i32; 2],
        text: String,
        color: [u8; 3],
        size: f32,
    },
    Blur {
        area: Rect,
        radius: f32,
    },
}

/// Only the applied prefix of the history is visible to the renderer.
#[derive(Clone, Debug, Default)]
pub struct Document {
    history: Vec<Edit>,
    applied: usize,
}

impl Document {
    pub fn edits(&self) -> &[Edit] {
        &self.history[..self.applied]
    }

    pub fn apply(&mut self, edit: Edit) {
        self.history.truncate(self.applied);
        self.history.push(edit);
        self.applied += 1;
    }

    pub fn can_undo(&self) -> bool {
        self.applied > 0
    }

    pub fn can_redo(&self) -> bool {
        self.applied < self.history.len()
    }

    pub fn undo(&mut self) -> bool {
        if !self.can_undo() {
            return false;
        }
        self.applied -= 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        if !self.can_redo() {
            return false;
        }
        self.applied += 1;
        true
    }
}
