//! An open file: rope text plus everything the editor and LSP need.

use std::sync::Arc;

use ropey::Rope;

use crate::syntax::{LineCache, Syntax};

/// Files larger than this open read-only.
pub const MAX_EDIT_BYTES: usize = 5 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn detect(text: &str) -> LineEnding {
        match text.find('\n') {
            Some(i) if i > 0 && text.as_bytes()[i - 1] == b'\r' => LineEnding::CrLf,
            _ => LineEnding::Lf,
        }
    }
}

pub struct Buffer {
    pub rope: Rope,
    pub path: String,
    /// HEAD content, normalized to LF when the buffer is CRLF.
    pub head_text: Option<Arc<str>>,
    pub dirty: bool,
    /// LSP document version; bumps on every edit.
    pub version: i32,
    pub line_ending: LineEnding,
    pub undo: super::undo::UndoStack,
    pub cursor: super::cursor::Cursor,
    /// Why the buffer can't be edited, if it can't.
    pub readonly: Option<String>,
    /// Highlight cache for the working text.
    pub hl: LineCache,
    /// The file content on disk as of the last load/save (normalized to LF).
    pub disk_text: String,
    /// Bumps on every text change (cheaper than comparing ropes).
    pub rev: u64,
    pub lang: String,
    /// Set when the file changed on disk while the buffer was dirty.
    pub conflict: bool,
    /// Whether the LSP server has been told about this buffer.
    pub lsp_open: bool,
    /// Incremental changes not yet sent to the language server.
    pub lsp_changes: Vec<super::ops::LspChange>,
    /// Send the whole text next time (after a reload).
    pub lsp_full_resync: bool,
    /// Indent unit detected from the file, if any.
    pub indent: Option<super::ops::Indent>,
}

/// Normalize text for the editor: CRLF → LF.
pub fn normalize(text: &str, le: LineEnding) -> String {
    match le {
        LineEnding::Lf => text.to_string(),
        LineEnding::CrLf => text.replace("\r\n", "\n"),
    }
}

/// Language key used for indentation and LSP lookup (`go`, `rust`, …).
pub fn lang_for(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    if matches!(name, "Makefile" | "makefile" | "GNUmakefile") || name.ends_with(".mk") {
        return "makefile".into();
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "go" => "go",
        "rs" => "rust",
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => "typescript",
        "py" => "python",
        "c" | "h" | "cpp" | "hpp" | "cc" | "cxx" => "c",
        other => other,
    }
    .to_string()
}

impl Buffer {
    pub fn new(path: &str, disk: &str, head: Option<&str>) -> Buffer {
        let le = LineEnding::detect(disk);
        let text = normalize(disk, le);
        let head_text = head.map(|h| Arc::<str>::from(normalize(h, le).as_str()));
        let rope = Rope::from_str(&text);
        let syn = Syntax::get().for_path(path);
        let lines = text_line_count(&text);
        Buffer {
            rope,
            path: path.to_string(),
            head_text,
            dirty: false,
            version: 1,
            line_ending: le,
            undo: Default::default(),
            cursor: Default::default(),
            readonly: (disk.len() > MAX_EDIT_BYTES)
                .then(|| "file is over 5 MB — read-only".to_string()),
            hl: LineCache::new(syn, lines),
            disk_text: text,
            rev: 0,
            lang: lang_for(path),
            conflict: false,
            lsp_open: false,
            lsp_changes: Vec::new(),
            lsp_full_resync: false,
            indent: super::ops::detect_indent(disk),
        }
    }

    /// The text as it would be written to disk.
    pub fn file_text(&self) -> String {
        let t = self.rope.to_string();
        match self.line_ending {
            LineEnding::Lf => t,
            LineEnding::CrLf => t.replace('\n', "\r\n"),
        }
    }

    /// Number of displayed lines (a trailing newline doesn't add one).
    pub fn line_count(&self) -> usize {
        let n = self.rope.len_lines();
        if n > 1 && self.rope.line(n - 1).len_chars() == 0 {
            n - 1
        } else if self.rope.len_chars() == 0 {
            0
        } else {
            n
        }
    }

    /// Line `i` (0-based) including its newline.
    pub fn line_string(&self, i: usize) -> String {
        if i >= self.rope.len_lines() {
            return String::new();
        }
        self.rope.line(i).to_string()
    }

    /// Line text without the newline.
    pub fn line_text(&self, i: usize) -> String {
        let mut s = self.line_string(i);
        while s.ends_with('\n') || s.ends_with('\r') {
            s.pop();
        }
        s
    }

    /// Replace the whole text (reload from disk). Keeps the cursor's line and
    /// column, clamped.
    pub fn reload(&mut self, disk: &str) {
        let le = LineEnding::detect(disk);
        let text = normalize(disk, le);
        let (line, col) = self.cursor_line_col();
        self.line_ending = le;
        self.rope = Rope::from_str(&text);
        self.hl.reset(text_line_count(&text));
        self.disk_text = text;
        self.dirty = false;
        self.conflict = false;
        self.version += 1;
        self.rev += 1;
        self.undo = Default::default();
        self.lsp_changes.clear();
        self.lsp_full_resync = true;
        self.set_cursor_line_col(line, col);
    }

    pub fn set_head(&mut self, head: Option<&str>) {
        self.head_text = head.map(|h| Arc::<str>::from(normalize(h, self.line_ending).as_str()));
    }

    pub fn cursor_line_col(&self) -> (usize, usize) {
        let pos = self.cursor.pos.min(self.rope.len_chars());
        let line = self.rope.char_to_line(pos);
        (line, pos - self.rope.line_to_char(line))
    }

    pub fn set_cursor_line_col(&mut self, line: usize, col: usize) {
        let lines = self.rope.len_lines();
        let line = line.min(lines.saturating_sub(1));
        let start = self.rope.line_to_char(line);
        let len = self.line_len_chars(line);
        self.cursor.pos = start + col.min(len);
        self.cursor.anchor = None;
        self.cursor.goal = None;
    }

    /// Chars in a line, excluding its newline.
    pub fn line_len_chars(&self, line: usize) -> usize {
        if line >= self.rope.len_lines() {
            return 0;
        }
        let l = self.rope.line(line);
        let mut n = l.len_chars();
        while n > 0 {
            let c = l.char(n - 1);
            if c == '\n' || c == '\r' {
                n -= 1;
            } else {
                break;
            }
        }
        n
    }
}

/// Lines as `split_inclusive('\n')` counts them.
pub fn text_line_count(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.matches('\n').count() + usize::from(!text.ends_with('\n'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_endings() {
        assert_eq!(LineEnding::detect("a\r\nb\r\n"), LineEnding::CrLf);
        assert_eq!(LineEnding::detect("a\nb\r\n"), LineEnding::Lf);
        let b = Buffer::new("x.txt", "a\r\nb\r\n", Some("a\r\n"));
        assert_eq!(b.rope.to_string(), "a\nb\n");
        assert_eq!(b.file_text(), "a\r\nb\r\n");
        assert_eq!(&*b.head_text.clone().unwrap(), "a\n");
        assert_eq!(b.line_count(), 2);
    }

    #[test]
    fn line_counts() {
        assert_eq!(Buffer::new("a", "", None).line_count(), 0);
        assert_eq!(Buffer::new("a", "x", None).line_count(), 1);
        assert_eq!(Buffer::new("a", "x\n", None).line_count(), 1);
        assert_eq!(Buffer::new("a", "x\ny", None).line_count(), 2);
        assert_eq!(text_line_count("x\ny"), 2);
        assert_eq!(text_line_count("x\n"), 1);
    }

    #[test]
    fn langs() {
        assert_eq!(lang_for("a/b.go"), "go");
        assert_eq!(lang_for("Makefile"), "makefile");
        assert_eq!(lang_for("x.tsx"), "typescript");
    }
}
