//! Line diff with `similar`, plus hunk grouping and section detection.

use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp as SOp, capture_diff_slices_deadline};

use super::model::{DiffOp, FileDiff, Hunk, OpKind};

/// Context lines around each hunk.
pub const CONTEXT: usize = 3;
/// How long Myers may run before `similar` falls back to a cruder diff.
pub const DEADLINE: Duration = Duration::from_millis(25);

/// Split text into lines, each keeping its terminator. Like git, a trailing
/// newline doesn't start an extra empty line.
pub fn split_lines(s: &str) -> Vec<&str> {
    s.split_inclusive('\n').collect()
}

fn raw_ops(old: &[&str], new: &[&str], deadline: Duration) -> Vec<SOp> {
    capture_diff_slices_deadline(Algorithm::Myers, old, new, Some(Instant::now() + deadline))
}

/// `(added, deleted)` line counts.
pub fn count(old: &str, new: &str) -> (u32, u32) {
    let (o, n) = (split_lines(old), split_lines(new));
    let mut add = 0;
    let mut del = 0;
    for op in raw_ops(&o, &n, DEADLINE * 4) {
        match op {
            SOp::Equal { .. } => {}
            SOp::Delete { old_len, .. } => del += old_len as u32,
            SOp::Insert { new_len, .. } => add += new_len as u32,
            SOp::Replace {
                old_len, new_len, ..
            } => {
                del += old_len as u32;
                add += new_len as u32;
            }
        }
    }
    (add, del)
}

/// Full line diff of two line lists.
pub fn diff_lines(old: &[&str], new: &[&str]) -> FileDiff {
    let mut ops = Vec::with_capacity(old.len().max(new.len()));
    let (mut add, mut del) = (0u32, 0u32);
    let push_del = |ops: &mut Vec<DiffOp>, start: usize, len: usize| {
        for i in start..start + len {
            ops.push(DiffOp {
                kind: OpKind::Del,
                old_no: Some(i as u32 + 1),
                new_no: None,
            });
        }
    };
    let push_add = |ops: &mut Vec<DiffOp>, start: usize, len: usize| {
        for i in start..start + len {
            ops.push(DiffOp {
                kind: OpKind::Add,
                old_no: None,
                new_no: Some(i as u32 + 1),
            });
        }
    };
    for op in raw_ops(old, new, DEADLINE) {
        match op {
            SOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                for k in 0..len {
                    ops.push(DiffOp {
                        kind: OpKind::Context,
                        old_no: Some((old_index + k) as u32 + 1),
                        new_no: Some((new_index + k) as u32 + 1),
                    });
                }
            }
            SOp::Delete {
                old_index, old_len, ..
            } => {
                del += old_len as u32;
                push_del(&mut ops, old_index, old_len);
            }
            SOp::Insert {
                new_index, new_len, ..
            } => {
                add += new_len as u32;
                push_add(&mut ops, new_index, new_len);
            }
            SOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                del += old_len as u32;
                add += new_len as u32;
                push_del(&mut ops, old_index, old_len);
                push_add(&mut ops, new_index, new_len);
            }
        }
    }
    let hunks = group_hunks(&ops, CONTEXT, old, new);
    FileDiff {
        ops,
        hunks,
        add,
        del,
    }
}

/// Group changed ops into hunks with `ctx` lines of context. Hunks whose
/// context would touch or overlap are merged, like `git diff`.
pub fn group_hunks(ops: &[DiffOp], ctx: usize, old: &[&str], new: &[&str]) -> Vec<Hunk> {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < ops.len() {
        if ops[i].kind == OpKind::Context {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < ops.len() && ops[j].kind != OpKind::Context {
            j += 1;
        }
        let start = i.saturating_sub(ctx);
        let end = (j + ctx).min(ops.len());
        match ranges.last_mut() {
            Some(last) if start <= last.1 => last.1 = end,
            _ => ranges.push((start, end)),
        }
        i = j;
    }
    ranges
        .into_iter()
        .map(|(s, e)| make_hunk(ops, s, e, old, new))
        .collect()
}

fn make_hunk(ops: &[DiffOp], s: usize, e: usize, old: &[&str], new: &[&str]) -> Hunk {
    let slice = &ops[s..e];
    let old_len = slice.iter().filter(|o| o.old_no.is_some()).count() as u32;
    let new_len = slice.iter().filter(|o| o.new_no.is_some()).count() as u32;
    let before =
        |f: fn(&DiffOp) -> Option<u32>| -> u32 { ops[..s].iter().rev().find_map(f).unwrap_or(0) };
    let old_start = slice
        .iter()
        .find_map(|o| o.old_no)
        .filter(|_| old_len > 0)
        .unwrap_or_else(|| before(|o| o.old_no));
    let new_start = slice
        .iter()
        .find_map(|o| o.new_no)
        .filter(|_| new_len > 0)
        .unwrap_or_else(|| before(|o| o.new_no));
    // Search the old file above the hunk; fall back to the new file when the
    // old side is empty (an added file).
    let section = if old_len > 0 || !old.is_empty() {
        let first_old = slice.iter().find_map(|o| o.old_no).unwrap_or(old_start + 1);
        find_section(old, (first_old as usize).saturating_sub(1))
    } else {
        let first_new = slice.iter().find_map(|o| o.new_no).unwrap_or(1);
        find_section(new, (first_new as usize).saturating_sub(1))
    };
    Hunk {
        old_start,
        old_len,
        new_start,
        new_len,
        section,
        op_range: s..e,
    }
}

/// The nearest line above `before` (exclusive, 0-based) that starts a
/// function, type or impl, trimmed.
pub fn find_section(lines: &[&str], before: usize) -> String {
    let end = before.min(lines.len());
    for l in lines[..end].iter().rev() {
        if is_section_start(l) {
            return l.trim().to_string();
        }
    }
    String::new()
}

const MODIFIERS: &[&str] = &[
    "pub",
    "export",
    "default",
    "async",
    "static",
    "public",
    "private",
    "protected",
    "unsafe",
    "extern",
    "abstract",
    "final",
    "inline",
    "override",
    "virtual",
    "internal",
    "sealed",
    "partial",
];
const STARTERS: &[&str] = &[
    "func",
    "fn",
    "impl",
    "type",
    "struct",
    "enum",
    "trait",
    "class",
    "interface",
    "def",
    "function",
    "function*",
    "module",
    "mod",
    "namespace",
    "union",
    "macro_rules!",
    "object",
    "record",
];

pub fn is_section_start(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return false;
    }
    let mut words = t.split_whitespace().peekable();
    while let Some(w) = words.peek() {
        let w = *w;
        let bare = w.split('(').next().unwrap_or(w); // pub(crate)
        if MODIFIERS.contains(&bare) || (w == "const" && words.clone().nth(1) == Some("fn")) {
            words.next();
        } else {
            break;
        }
    }
    let Some(first) = words.next() else {
        return false;
    };
    let first_kw = first.split(['(', '<', '{']).next().unwrap_or(first);
    if STARTERS.contains(&first_kw) {
        return true;
    }
    // C-family definitions: an unindented line with a call-like signature that
    // isn't a statement, an import or a preprocessor line.
    const NOT_DEFS: &[&str] = &[
        "import", "package", "use", "from", "include", "var", "let", "const", "return", "if",
        "for", "while", "else", "switch", "case", "do", "try", "catch", "defer", "go", "select",
        "goto", "require", "print", "println",
    ];
    let unindented = !line.starts_with([' ', '\t']);
    let ident_start = t
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_');
    let first_word = t
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()
        .unwrap_or("");
    unindented
        && ident_start
        && !NOT_DEFS.contains(&first_word)
        && t.contains('(')
        && t.contains(')')
        && !t.ends_with(';')
        && !t.ends_with(',')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(old: &str, new: &str) -> FileDiff {
        diff_lines(&split_lines(old), &split_lines(new))
    }

    fn kinds(fd: &FileDiff) -> String {
        fd.ops
            .iter()
            .map(|o| match o.kind {
                OpKind::Context => ' ',
                OpKind::Add => '+',
                OpKind::Del => '-',
            })
            .collect()
    }

    #[test]
    fn basic_ops() {
        let fd = d("a\nb\nc\n", "a\nB\nc\nd\n");
        assert_eq!(kinds(&fd), " -+ +");
        assert_eq!((fd.add, fd.del), (2, 1));
        assert_eq!(fd.ops[1].old_no, Some(2));
        assert_eq!(fd.ops[2].new_no, Some(2));
        assert_eq!(fd.ops[4].new_no, Some(4));
    }

    #[test]
    fn missing_trailing_newline_counts_as_change() {
        let fd = d("a\nb", "a\nb\n");
        assert_eq!((fd.add, fd.del), (1, 1));
    }

    #[test]
    fn added_and_deleted_files() {
        let fd = d("", "x\ny\n");
        assert_eq!(kinds(&fd), "++");
        assert_eq!(fd.hunks.len(), 1);
        assert_eq!(fd.hunks[0].header(), "@@ -0,0 +1,2 @@");
        let fd = d("x\ny\n", "");
        assert_eq!(kinds(&fd), "--");
        assert_eq!(fd.hunks[0].header(), "@@ -1,2 +0,0 @@");
    }

    #[test]
    fn hunk_grouping_merges_close_changes() {
        let old: String = (1..=30).map(|i| format!("l{i}\n")).collect();
        let mut new = old.replace("l5\n", "L5\n");
        new = new.replace("l10\n", "L10\n"); // 4 context lines apart → merged
        new = new.replace("l25\n", "L25\n"); // far away → own hunk
        let fd = d(&old, &new);
        assert_eq!(fd.hunks.len(), 2);
        let h = &fd.hunks[0];
        assert_eq!(
            (h.old_start, h.old_len, h.new_start, h.new_len),
            (2, 12, 2, 12)
        );
        let h = &fd.hunks[1];
        assert_eq!((h.old_start, h.old_len), (22, 7));
        assert_eq!(h.header(), "@@ -22,7 +22,7 @@");
    }

    #[test]
    fn hunks_at_edges() {
        let fd = d("a\nb\nc\nd\ne\n", "A\nb\nc\nd\nE\n");
        // changes at line 1 and 5 with 3 context lines overlap → one hunk
        assert_eq!(fd.hunks.len(), 1);
        assert_eq!(fd.hunks[0].op_range, 0..fd.ops.len());
    }

    #[test]
    fn section_detection() {
        let old = "package tree\n\ntype Tree struct {\n\troot *Node\n}\n\nfunc (t *Tree) Insert(p string) {\n\tx := 1\n\ty := 2\n\tz := 3\n\tw := 4\n}\n";
        let new = old.replace("w := 4", "w := 5");
        let fd = d(old, &new);
        assert_eq!(fd.hunks.len(), 1);
        assert_eq!(fd.hunks[0].section, "func (t *Tree) Insert(p string) {");
        assert!(
            fd.hunks[0]
                .header()
                .ends_with("@@ func (t *Tree) Insert(p string) {")
        );
    }

    #[test]
    fn section_keywords() {
        for l in [
            "fn main() {",
            "pub fn x() {",
            "pub(crate) async fn y() {",
            "impl Foo for Bar {",
            "    def method(self):",
            "class A:",
            "export default function f() {",
            "type T struct {",
            "int main(int argc, char **argv) {",
            "const fn z() {}",
        ] {
            assert!(is_section_start(l), "{l}");
        }
        for l in [
            "",
            "    x := 1",
            "return foo(bar);",
            "\tfoo(bar)",
            "// fn comment",
            "if (x) {",
            "import (",
            "package main",
            "var x = foo()",
        ] {
            assert!(!is_section_start(l), "{l}");
        }
    }

    #[test]
    fn section_uses_line_above_hunk_only() {
        // the only section line is inside the hunk's context, so it's not used
        let old = "a\nb\nc\nd\ne\nf\n";
        let new = "a\nb\nc\nd\ne\nF\n";
        let fd = d(old, new);
        assert_eq!(fd.hunks[0].section, "");
    }

    #[test]
    fn counts() {
        assert_eq!(count("a\nb\n", "a\nc\nd\n"), (2, 1));
        assert_eq!(count("", ""), (0, 0));
    }

    #[test]
    fn huge_input_respects_deadline() {
        let old: String = (0..20000).map(|i| format!("{}\n", i * 7 % 1013)).collect();
        let new: String = (0..20000).map(|i| format!("{}\n", i * 11 % 1009)).collect();
        let t = Instant::now();
        let fd = d(&old, &new);
        assert!(fd.is_changed());
        assert!(t.elapsed() < Duration::from_secs(2));
    }
}
