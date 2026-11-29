//! Diff data model.

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpKind {
    Context,
    Add,
    Del,
}

/// One displayed line. The text is looked up by line number: `old_no` in the
/// HEAD text, `new_no` in the working text (both 1-based).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffOp {
    pub kind: OpKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_len: u32,
    pub new_start: u32,
    pub new_len: u32,
    /// Nearest preceding func/type/impl line, trimmed.
    pub section: String,
    /// Ops in this hunk, including context.
    pub op_range: Range<usize>,
}

impl Hunk {
    pub fn header(&self) -> String {
        let mut h = format!(
            "@@ -{},{} +{},{} @@",
            self.old_start, self.old_len, self.new_start, self.new_len
        );
        if !self.section.is_empty() {
            h.push(' ');
            h.push_str(&self.section);
        }
        h
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileDiff {
    pub ops: Vec<DiffOp>,
    pub hunks: Vec<Hunk>,
    pub add: u32,
    pub del: u32,
}

impl FileDiff {
    pub fn is_changed(&self) -> bool {
        self.add > 0 || self.del > 0
    }
}
