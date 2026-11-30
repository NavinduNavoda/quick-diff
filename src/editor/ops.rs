//! Editing operations: insert, delete, newline with indent, paste,
//! indent/dedent, undo/redo. Every change goes through `Buffer::apply`,
//! which keeps the highlight cache, the LSP change log and the dirty flag in
//! step with the rope.

use super::buffer::Buffer;
use super::cursor::{self, Cursor};
use super::undo::{Edit, EditKind};

/// Indentation unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indent {
    Tabs,
    Spaces(usize),
}

impl Indent {
    pub fn text(self) -> String {
        match self {
            Indent::Tabs => "\t".into(),
            Indent::Spaces(n) => " ".repeat(n),
        }
    }
}

/// A position in LSP terms, in both encodings (filled at edit time, before
/// the change is applied).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LspPos {
    pub line: u32,
    pub utf16: u32,
    pub utf8: u32,
}

/// One incremental change for `textDocument/didChange`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspChange {
    pub start: LspPos,
    pub end: LspPos,
    pub text: String,
}

/// Detect the file's indent unit from its leading whitespace.
pub fn detect_indent(text: &str) -> Option<Indent> {
    let mut tabs = 0usize;
    let mut spaces = 0usize;
    let mut deltas = [0usize; 9];
    let mut prev = 0usize;
    for line in text.lines().take(2000) {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with('\t') {
            tabs += 1;
            continue;
        }
        let n = line.chars().take_while(|c| *c == ' ').count();
        if n > 0 {
            spaces += 1;
        }
        let d = n.abs_diff(prev);
        if (2..=8).contains(&d) {
            deltas[d] += 1;
        }
        prev = n;
    }
    if tabs == 0 && spaces == 0 {
        return None;
    }
    if tabs >= spaces {
        return Some(Indent::Tabs);
    }
    let (best, count) = deltas
        .iter()
        .enumerate()
        .max_by_key(|(i, c)| (**c, std::cmp::Reverse(*i)))
        .map(|(i, c)| (i, *c))
        .unwrap_or((4, 0));
    if count == 0 {
        None
    } else {
        Some(Indent::Spaces(best))
    }
}

impl Buffer {
    fn lsp_pos(&self, char_pos: usize) -> LspPos {
        let pos = char_pos.min(self.rope.len_chars());
        let line = self.rope.char_to_line(pos);
        let start = self.rope.line_to_char(line);
        LspPos {
            line: line as u32,
            utf16: (self.rope.char_to_utf16_cu(pos) - self.rope.char_to_utf16_cu(start)) as u32,
            utf8: (self.rope.char_to_byte(pos) - self.rope.char_to_byte(start)) as u32,
        }
    }

    /// Apply one primitive edit (no undo recording).
    pub fn apply(&mut self, e: &Edit) {
        let removed_chars = e.removed.chars().count();
        let end = (e.pos + removed_chars).min(self.rope.len_chars());
        let change = LspChange {
            start: self.lsp_pos(e.pos),
            end: self.lsp_pos(end),
            text: e.inserted.clone(),
        };
        let start_line = self.rope.char_to_line(e.pos.min(self.rope.len_chars()));
        self.rope.remove(e.pos..end);
        self.rope.insert(e.pos, &e.inserted);
        self.hl.edit(
            start_line,
            e.removed.matches('\n').count() + 1,
            e.inserted.matches('\n').count() + 1,
        );
        self.hl.fit(self.line_count());
        self.lsp_changes.push(change);
        self.version += 1;
        self.rev += 1;
        self.dirty = self.rope != self.disk_text.as_str();
    }

    /// Replace chars `a..b` with `text`, recording undo, and put the cursor
    /// after the inserted text.
    pub fn replace(&mut self, a: usize, b: usize, text: &str, kind: EditKind) {
        let before = self.cursor;
        let removed = self.rope.slice(a..b).to_string();
        let e = Edit {
            pos: a,
            removed,
            inserted: text.to_string(),
        };
        self.apply(&e);
        self.cursor = Cursor::at(a + text.chars().count());
        self.undo.record(e, kind, before, self.cursor);
    }

    /// Insert at the cursor, replacing the selection.
    pub fn insert_text(&mut self, text: &str, kind: EditKind) {
        let (a, b) = self
            .cursor
            .selection()
            .unwrap_or((self.cursor.pos, self.cursor.pos));
        let kind = if a != b { EditKind::Other } else { kind };
        self.replace(a, b, text, kind);
    }

    #[cfg(test)]
    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.cursor.selection()?;
        Some(self.rope.slice(a..b).to_string())
    }

    /// The current line including its newline (copy/cut with no selection).
    pub fn current_line_range(&self) -> (usize, usize) {
        let line = self
            .rope
            .char_to_line(self.cursor.pos.min(self.rope.len_chars()));
        let a = self.rope.line_to_char(line);
        let b = if line + 1 < self.rope.len_lines() {
            self.rope.line_to_char(line + 1)
        } else {
            self.rope.len_chars()
        };
        (a, b)
    }

    pub fn delete_selection(&mut self) -> bool {
        if let Some((a, b)) = self.cursor.selection() {
            self.replace(a, b, "", EditKind::Other);
            true
        } else {
            false
        }
    }

    pub fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        let pos = self.cursor.pos;
        if pos == 0 {
            return;
        }
        let a = cursor::prev_grapheme(&self.rope, pos);
        self.replace(a, pos, "", EditKind::Delete);
    }

    pub fn delete_forward(&mut self) {
        if self.delete_selection() {
            return;
        }
        let pos = self.cursor.pos;
        let b = cursor::next_grapheme(&self.rope, pos);
        if b > pos {
            self.replace(pos, b, "", EditKind::Delete);
            self.cursor = Cursor::at(pos);
        }
    }

    pub fn delete_word_left(&mut self) {
        if self.delete_selection() {
            return;
        }
        let pos = self.cursor.pos;
        let a = cursor::word_left(&self.rope, pos);
        if a < pos {
            self.replace(a, pos, "", EditKind::Other);
        }
    }

    /// Enter: new line keeping the current line's indentation.
    pub fn newline(&mut self) {
        let line = self
            .rope
            .char_to_line(self.cursor.pos.min(self.rope.len_chars()));
        let text = cursor::line_text(&self.rope, line);
        let indent: String = text
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        self.insert_text(&format!("\n{indent}"), EditKind::Other);
    }

    /// Lines touched by the cursor/selection.
    fn selected_lines(&self) -> (usize, usize) {
        match self.cursor.selection() {
            Some((a, b)) => {
                let la = self.rope.char_to_line(a);
                let mut lb = self.rope.char_to_line(b);
                if lb > la && b == self.rope.line_to_char(lb) {
                    lb -= 1; // selection ends at the start of a line
                }
                (la, lb)
            }
            None => {
                let l = self
                    .rope
                    .char_to_line(self.cursor.pos.min(self.rope.len_chars()));
                (l, l)
            }
        }
    }

    /// Indent the line or the selected lines by one unit.
    pub fn indent(&mut self, unit: Indent) {
        let (la, lb) = self.selected_lines();
        let before = self.cursor;
        let ins = unit.text();
        let mut edits = Vec::new();
        for l in la..=lb {
            if l > la && cursor::line_len(&self.rope, l) == 0 && la != lb {
                continue; // don't indent empty lines inside a selection
            }
            let pos = self.rope.line_to_char(l);
            let e = Edit {
                pos,
                removed: String::new(),
                inserted: ins.clone(),
            };
            self.apply(&e);
            edits.push(e);
        }
        let mut c = before;
        c.pos = shift_pos(before.pos, &edits);
        c.anchor = before.anchor.map(|a| shift_pos(a, &edits));
        c.goal = None;
        self.cursor = c;
        self.undo.record_group(edits, before, self.cursor);
    }

    /// Remove one unit of indentation from the line or the selected lines.
    pub fn dedent(&mut self, unit: Indent) {
        let (la, lb) = self.selected_lines();
        let before = self.cursor;
        let mut edits = Vec::new();
        for l in la..=lb {
            let text = cursor::line_text(&self.rope, l);
            let remove = match unit {
                Indent::Tabs if text.starts_with('\t') => 1,
                Indent::Tabs => text.chars().take(4).take_while(|c| *c == ' ').count(),
                Indent::Spaces(_) if text.starts_with('\t') => 1,
                Indent::Spaces(n) => text.chars().take(n).take_while(|c| *c == ' ').count(),
            };
            if remove == 0 {
                continue;
            }
            let pos = self.rope.line_to_char(l);
            let removed: String = text.chars().take(remove).collect();
            let e = Edit {
                pos,
                removed,
                inserted: String::new(),
            };
            self.apply(&e);
            edits.push(e);
        }
        let mut c = before;
        c.pos = unshift_pos(before.pos, &edits);
        c.anchor = before.anchor.map(|a| unshift_pos(a, &edits));
        c.goal = None;
        self.cursor = c;
        self.undo.record_group(edits, before, self.cursor);
    }

    pub fn select_all(&mut self) {
        self.cursor = Cursor {
            pos: self.rope.len_chars(),
            anchor: Some(0),
            goal: None,
        };
    }

    pub fn undo(&mut self) -> bool {
        let Some(t) = self.undo.pop_undo() else {
            return false;
        };
        for e in t.edits.iter().rev() {
            self.apply(&Edit {
                pos: e.pos,
                removed: e.inserted.clone(),
                inserted: e.removed.clone(),
            });
        }
        self.cursor = t.before;
        self.cursor.goal = None;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(t) = self.undo.pop_redo() else {
            return false;
        };
        for e in &t.edits {
            self.apply(e);
        }
        self.cursor = t.after;
        self.cursor.goal = None;
        true
    }

    /// Replace the text in several ranges as one undo step (completion with
    /// additional edits). Ranges are in current char offsets and must not
    /// overlap. Returns the final position of the end of `primary`.
    pub fn replace_many(&mut self, ranges: Vec<(usize, usize, String)>, primary: usize) -> usize {
        let before = self.cursor;
        // Apply from the end so earlier offsets stay valid.
        let mut order: Vec<usize> = (0..ranges.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(ranges[i].0));
        let mut edits = Vec::new();
        for &i in &order {
            let (a, b, ref text) = ranges[i];
            let e = Edit {
                pos: a,
                removed: self.rope.slice(a..b).to_string(),
                inserted: text.clone(),
            };
            self.apply(&e);
            edits.push(e);
        }
        // The primary range's end, shifted by the edits before it.
        let (pa, _, ref ptext) = ranges[primary];
        let shift: isize = ranges
            .iter()
            .filter(|(a, _, _)| *a < pa)
            .map(|(a, b, t)| t.chars().count() as isize - (*b - *a) as isize)
            .sum();
        let primary_end = (pa as isize + shift) as usize + ptext.chars().count();
        self.cursor = Cursor::at(primary_end);
        self.undo.record_group(edits, before, self.cursor);
        primary_end
    }
}

/// Map a pre-edit position through insertions at line starts.
fn shift_pos(p: usize, edits: &[Edit]) -> usize {
    // edits were applied in increasing position order; each insert at `pos`
    // (in the rope as it was at that moment) shifts later positions.
    let mut p = p;
    for e in edits {
        if e.pos <= p {
            p += e.inserted.chars().count();
        }
    }
    p
}

fn unshift_pos(p: usize, edits: &[Edit]) -> usize {
    let mut p = p;
    for e in edits {
        let n = e.removed.chars().count();
        if e.pos + n <= p {
            p -= n;
        } else if e.pos < p {
            p = e.pos;
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buf(text: &str) -> Buffer {
        Buffer::new("t.go", text, Some(text))
    }

    #[test]
    fn typing_and_undo_grouping() {
        let mut b = buf("hello\n");
        b.cursor = Cursor::at(5);
        for c in [" ", "w", "o"] {
            b.insert_text(c, EditKind::Type);
        }
        assert_eq!(b.rope.to_string(), "hello wo\n");
        assert!(b.dirty);
        assert!(b.undo());
        assert_eq!(b.rope.to_string(), "hello\n");
        assert!(!b.dirty, "back to the saved text");
        assert_eq!(b.cursor.pos, 5);
        assert!(b.redo());
        assert_eq!(b.rope.to_string(), "hello wo\n");
        assert_eq!(b.cursor.pos, 8);
    }

    #[test]
    fn newline_keeps_indentation() {
        let mut b = buf("func f() {\n\tx := 1\n}\n");
        b.cursor = Cursor::at(18); // end of "\tx := 1"
        b.newline();
        assert_eq!(b.rope.to_string(), "func f() {\n\tx := 1\n\t\n}\n");
        assert_eq!(b.cursor.pos, 20);
    }

    #[test]
    fn backspace_and_delete() {
        let mut b = buf("ab\ncd\n");
        b.cursor = Cursor::at(3);
        b.backspace(); // join lines
        assert_eq!(b.rope.to_string(), "abcd\n");
        b.cursor = Cursor::at(0);
        b.delete_forward();
        assert_eq!(b.rope.to_string(), "bcd\n");
        b.cursor = Cursor {
            pos: 3,
            anchor: Some(0),
            goal: None,
        };
        b.backspace();
        assert_eq!(b.rope.to_string(), "\n");
    }

    #[test]
    fn delete_word() {
        let mut b = buf("let foo_bar = 1\n");
        b.cursor = Cursor::at(11);
        b.delete_word_left();
        assert_eq!(b.rope.to_string(), "let  = 1\n");
    }

    #[test]
    fn indent_and_dedent_selection() {
        let mut b = buf("a\nb\nc\n");
        b.cursor = Cursor {
            pos: 3,
            anchor: Some(0),
            goal: None,
        }; // a..b
        b.indent(Indent::Spaces(4));
        assert_eq!(b.rope.to_string(), "    a\n    b\nc\n");
        assert_eq!(b.cursor.selection(), Some((4, 11)));
        b.dedent(Indent::Spaces(4));
        assert_eq!(b.rope.to_string(), "a\nb\nc\n");
        assert_eq!(b.cursor.selection(), Some((0, 3)));
        // one undo step each
        assert!(b.undo());
        assert_eq!(b.rope.to_string(), "    a\n    b\nc\n");
        assert!(b.undo());
        assert_eq!(b.rope.to_string(), "a\nb\nc\n");
    }

    #[test]
    fn indent_single_line_with_tabs() {
        let mut b = buf("x\n");
        b.cursor = Cursor::at(1);
        b.indent(Indent::Tabs);
        assert_eq!(b.rope.to_string(), "\tx\n");
        assert_eq!(b.cursor.pos, 2);
        b.dedent(Indent::Tabs);
        assert_eq!(b.rope.to_string(), "x\n");
        assert_eq!(b.cursor.pos, 1);
    }

    #[test]
    fn detects_indent() {
        assert_eq!(detect_indent("a\n\tb\n\t\tc\n"), Some(Indent::Tabs));
        assert_eq!(
            detect_indent("a\n  b\n    c\n  d\n"),
            Some(Indent::Spaces(2))
        );
        assert_eq!(
            detect_indent("a\n    b\n        c\n"),
            Some(Indent::Spaces(4))
        );
        assert_eq!(detect_indent("a\nb\n"), None);
    }

    #[test]
    fn lsp_changes_are_recorded_in_both_encodings() {
        let mut b = buf("é😀x\n");
        b.lsp_changes.clear();
        b.cursor = Cursor::at(2); // after the emoji
        b.insert_text("y", EditKind::Type);
        let c = &b.lsp_changes[0];
        assert_eq!(
            c.start,
            LspPos {
                line: 0,
                utf16: 3,
                utf8: 6
            }
        );
        assert_eq!(c.end, c.start);
        assert_eq!(c.text, "y");
    }

    #[test]
    fn crlf_round_trip() {
        let mut b = Buffer::new("x.txt", "a\r\nb\r\n", None);
        b.cursor = Cursor::at(1);
        b.newline();
        assert_eq!(b.file_text(), "a\r\n\r\nb\r\n");
    }

    #[test]
    fn replace_many_is_one_undo_step() {
        let mut b = buf("fmt.Pr\n");
        let end = b.replace_many(
            vec![
                (4, 6, "Println()".into()),
                (0, 0, "import \"fmt\"\n".into()),
            ],
            0,
        );
        assert_eq!(b.rope.to_string(), "import \"fmt\"\nfmt.Println()\n");
        assert_eq!(end, 13 + 4 + 9);
        assert!(b.undo());
        assert_eq!(b.rope.to_string(), "fmt.Pr\n");
    }
}
