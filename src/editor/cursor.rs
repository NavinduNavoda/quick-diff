//! Cursor and selection.

/// Cursor position as a char offset into the rope, with an optional
/// selection anchor and the goal display column for vertical movement.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor {
    pub pos: usize,
    pub anchor: Option<usize>,
    pub goal: Option<usize>,
}
