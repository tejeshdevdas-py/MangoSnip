use crate::{Rect, TextFont};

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
        font: TextFont,
    },
    Blur {
        area: Rect,
        radius: f32,
    },
}

/// Store the inverse of each change so other marks never need to be copied.
#[derive(Clone, Debug)]
enum Change {
    Add(Edit),
    RemoveLast,
    Replace(usize, Edit),
}

impl Change {
    fn perform(self, edits: &mut Vec<Edit>) -> Self {
        match self {
            Self::Add(edit) => {
                edits.push(edit);
                Self::RemoveLast
            }
            Self::RemoveLast => Self::Add(edits.pop().expect("undo an applied mark")),
            Self::Replace(index, edit) => {
                Self::Replace(index, std::mem::replace(&mut edits[index], edit))
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Document {
    edits: Vec<Edit>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    rewrites: u64,
}

/// A point in one document's history, used to extend a rendered preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision {
    rewrites: u64,
    count: usize,
}

impl Document {
    pub fn revision(&self) -> Revision {
        Revision {
            rewrites: self.rewrites,
            count: self.edits.len(),
        }
    }

    /// An undo or a replacement may change pixels underneath a later blur.
    /// In that case the caller must render from the original capture again.
    pub fn appended_since(&self, revision: Revision) -> Option<&[Edit]> {
        if revision.rewrites != self.rewrites {
            return None;
        }
        self.edits.get(revision.count..)
    }

    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }

    pub fn apply(&mut self, edit: Edit) {
        self.record(Change::Add(edit));
    }

    /// Keep a revised mark in its original layer, including beneath later blurs.
    pub fn replace(&mut self, index: usize, edit: Edit) -> bool {
        if self.edits.get(index).is_none_or(|old| *old == edit) {
            return false;
        }
        self.rewrites += 1;
        self.record(Change::Replace(index, edit));
        true
    }

    fn record(&mut self, change: Change) {
        self.redo.clear();
        self.undo.push(change.perform(&mut self.edits));
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(change) = self.undo.pop() else {
            return false;
        };
        self.rewrites += 1;
        self.redo.push(change.perform(&mut self.edits));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(change) = self.redo.pop() else {
            return false;
        };
        self.rewrites += 1;
        self.undo.push(change.perform(&mut self.edits));
        true
    }
}
