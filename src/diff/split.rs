//! Pair `−`/`+` runs into side-by-side rows.

use super::model::{DiffOp, OpKind};

/// One split-view row: indices into the op list for the old (left) and new
/// (right) side. `None` is a filler cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplitRow {
    pub left: Option<usize>,
    pub right: Option<usize>,
}

/// Pair ops in `range`. Each run of deletions is paired row by row with the
/// additions that follow it; context lines show on both sides.
pub fn pair(ops: &[DiffOp], range: std::ops::Range<usize>) -> Vec<SplitRow> {
    let mut rows = Vec::new();
    let mut i = range.start;
    while i < range.end {
        match ops[i].kind {
            OpKind::Context => {
                rows.push(SplitRow {
                    left: Some(i),
                    right: Some(i),
                });
                i += 1;
            }
            OpKind::Del | OpKind::Add => {
                let ds = i;
                while i < range.end && ops[i].kind == OpKind::Del {
                    i += 1;
                }
                let de = i;
                while i < range.end && ops[i].kind == OpKind::Add {
                    i += 1;
                }
                let (dels, adds) = (de - ds, i - de);
                for k in 0..dels.max(adds) {
                    rows.push(SplitRow {
                        left: (k < dels).then_some(ds + k),
                        right: (k < adds).then_some(de + k),
                    });
                }
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::compute::{diff_lines, split_lines};

    fn rows(old: &str, new: &str) -> Vec<(Option<usize>, Option<usize>)> {
        let fd = diff_lines(&split_lines(old), &split_lines(new));
        pair(&fd.ops, 0..fd.ops.len())
            .into_iter()
            .map(|r| (r.left, r.right))
            .collect()
    }

    #[test]
    fn pairs_replacements() {
        // ops: ctx(0) del(1) del(2) add(3) ctx(4)
        assert_eq!(
            rows("a\nb\nc\nd\n", "a\nX\nd\n"),
            vec![
                (Some(0), Some(0)),
                (Some(1), Some(3)),
                (Some(2), None),
                (Some(4), Some(4))
            ]
        );
    }

    #[test]
    fn pure_add_and_delete() {
        assert_eq!(
            rows("a\n", "a\nb\nc\n"),
            vec![(Some(0), Some(0)), (None, Some(1)), (None, Some(2))]
        );
        assert_eq!(
            rows("a\nb\n", "a\n"),
            vec![(Some(0), Some(0)), (Some(1), None)]
        );
    }

    #[test]
    fn more_adds_than_dels() {
        // ops: del(0) add(1) add(2) add(3)
        assert_eq!(
            rows("x\n", "1\n2\n3\n"),
            vec![(Some(0), Some(1)), (None, Some(2)), (None, Some(3))]
        );
    }
}
