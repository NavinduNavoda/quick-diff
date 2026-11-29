//! Grouped undo/redo transactions.
//!
//! Typing runs group together: a pause of 500 ms, a cursor move, or a
//! different kind of edit starts a new group.

use std::time::{Duration, Instant};

use super::cursor::Cursor;

pub const GROUP_PAUSE: Duration = Duration::from_millis(500);

/// One primitive change: at char `pos`, `removed` was replaced by `inserted`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub pos: usize,
    pub removed: String,
    pub inserted: String,
}

/// What produced an edit; only consecutive `Type` or `Delete` edits merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKind {
    Type,
    Delete,
    Other,
}

#[derive(Debug, Clone)]
pub struct Transaction {
    pub edits: Vec<Edit>,
    pub before: Cursor,
    pub after: Cursor,
    kind: EditKind,
    at: Instant,
    open: bool,
}

#[derive(Debug, Default)]
pub struct UndoStack {
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
}

impl UndoStack {
    /// Record an edit made with cursor `before` (state before the edit) and
    /// `after`.
    pub fn record(&mut self, edit: Edit, kind: EditKind, before: Cursor, after: Cursor) {
        self.record_at(edit, kind, before, after, Instant::now());
    }

    pub fn record_at(
        &mut self,
        edit: Edit,
        kind: EditKind,
        before: Cursor,
        after: Cursor,
        now: Instant,
    ) {
        self.redo.clear();
        if let Some(last) = self.undo.last_mut()
            && last.open
            && last.kind == kind
            && kind != EditKind::Other
            && now.duration_since(last.at) < GROUP_PAUSE
            && last.after.pos == before.pos
        {
            last.edits.push(edit);
            last.after = after;
            last.at = now;
            return;
        }
        if let Some(last) = self.undo.last_mut() {
            last.open = false;
        }
        self.undo.push(Transaction {
            edits: vec![edit],
            before,
            after,
            kind,
            at: now,
            open: kind != EditKind::Other,
        });
    }

    /// Record several edits as one step (paste, completion, indent).
    pub fn record_group(&mut self, edits: Vec<Edit>, before: Cursor, after: Cursor) {
        if edits.is_empty() {
            return;
        }
        self.redo.clear();
        if let Some(last) = self.undo.last_mut() {
            last.open = false;
        }
        self.undo.push(Transaction {
            edits,
            before,
            after,
            kind: EditKind::Other,
            at: Instant::now(),
            open: false,
        });
    }

    /// A cursor move (or anything that isn't typing) closes the open group.
    pub fn break_group(&mut self) {
        if let Some(last) = self.undo.last_mut() {
            last.open = false;
        }
    }

    pub fn pop_undo(&mut self) -> Option<Transaction> {
        let t = self.undo.pop()?;
        self.redo.push(t.clone());
        Some(t)
    }

    pub fn pop_redo(&mut self) -> Option<Transaction> {
        let mut t = self.redo.pop()?;
        t.open = false;
        self.undo.push(t.clone());
        Some(t)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ins(pos: usize, s: &str) -> Edit {
        Edit {
            pos,
            removed: String::new(),
            inserted: s.into(),
        }
    }

    #[test]
    fn typing_run_groups() {
        let mut u = UndoStack::default();
        let t0 = Instant::now();
        u.record_at(
            ins(0, "a"),
            EditKind::Type,
            Cursor::at(0),
            Cursor::at(1),
            t0,
        );
        u.record_at(
            ins(1, "b"),
            EditKind::Type,
            Cursor::at(1),
            Cursor::at(2),
            t0 + Duration::from_millis(100),
        );
        u.record_at(
            ins(2, "c"),
            EditKind::Type,
            Cursor::at(2),
            Cursor::at(3),
            t0 + Duration::from_millis(200),
        );
        let t = u.pop_undo().unwrap();
        assert_eq!(t.edits.len(), 3);
        assert_eq!(t.before.pos, 0);
        assert!(u.pop_undo().is_none());
    }

    #[test]
    fn pause_starts_new_group() {
        let mut u = UndoStack::default();
        let t0 = Instant::now();
        u.record_at(
            ins(0, "a"),
            EditKind::Type,
            Cursor::at(0),
            Cursor::at(1),
            t0,
        );
        u.record_at(
            ins(1, "b"),
            EditKind::Type,
            Cursor::at(1),
            Cursor::at(2),
            t0 + Duration::from_millis(600),
        );
        assert_eq!(u.pop_undo().unwrap().edits.len(), 1);
        assert_eq!(u.pop_undo().unwrap().edits.len(), 1);
    }

    #[test]
    fn cursor_move_and_kind_change_break_groups() {
        let mut u = UndoStack::default();
        let t0 = Instant::now();
        u.record_at(
            ins(0, "a"),
            EditKind::Type,
            Cursor::at(0),
            Cursor::at(1),
            t0,
        );
        u.break_group();
        u.record_at(
            ins(1, "b"),
            EditKind::Type,
            Cursor::at(1),
            Cursor::at(2),
            t0,
        );
        // jumping elsewhere without break_group: positions don't line up
        u.record_at(
            ins(9, "c"),
            EditKind::Type,
            Cursor::at(9),
            Cursor::at(10),
            t0,
        );
        u.record_at(
            Edit {
                pos: 9,
                removed: "c".into(),
                inserted: String::new(),
            },
            EditKind::Delete,
            Cursor::at(10),
            Cursor::at(9),
            t0,
        );
        let n: Vec<usize> = std::iter::from_fn(|| u.pop_undo())
            .map(|t| t.edits.len())
            .collect();
        assert_eq!(n, vec![1, 1, 1, 1]);
    }

    #[test]
    fn redo_cleared_by_new_edit() {
        let mut u = UndoStack::default();
        u.record(ins(0, "a"), EditKind::Other, Cursor::at(0), Cursor::at(1));
        assert!(u.pop_undo().is_some());
        assert!(u.pop_redo().is_some());
        assert!(u.pop_undo().is_some());
        u.record(ins(0, "b"), EditKind::Other, Cursor::at(0), Cursor::at(1));
        assert!(u.pop_redo().is_none());
    }
}
