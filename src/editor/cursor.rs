//! Cursor and selection, and movement by grapheme / word / line.
//!
//! Positions are char offsets into the rope. Display columns count tabs as
//! `tab` columns and everything else by `unicode-width`, so the cursor can
//! never land in the middle of a tab or a wide character.

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

/// Cursor position (char offset), optional selection anchor, and the goal
/// display column kept across vertical moves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor {
    pub pos: usize,
    pub anchor: Option<usize>,
    pub goal: Option<usize>,
}

impl Cursor {
    pub fn at(pos: usize) -> Cursor {
        Cursor {
            pos,
            anchor: None,
            goal: None,
        }
    }

    /// Selection as an ordered char range, if non-empty.
    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        if a == self.pos {
            return None;
        }
        Some((a.min(self.pos), a.max(self.pos)))
    }

    /// Move to `pos`, extending the selection when `extend` is set.
    pub fn move_to(&mut self, pos: usize, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.pos);
            }
        } else {
            self.anchor = None;
        }
        self.pos = pos;
    }
}

/// Text of line `l` without its newline.
pub fn line_text(rope: &Rope, l: usize) -> String {
    if l >= rope.len_lines() {
        return String::new();
    }
    let mut s = rope.line(l).to_string();
    while s.ends_with('\n') || s.ends_with('\r') {
        s.pop();
    }
    s
}

pub fn line_len(rope: &Rope, l: usize) -> usize {
    line_text(rope, l).chars().count()
}

/// Display width of one grapheme.
pub fn grapheme_width(g: &str, tab: usize) -> usize {
    if g == "\t" {
        tab
    } else {
        crate::ui::grapheme_cols(g)
    }
}

/// Display column of char offset `col` within `text`.
pub fn char_to_display(text: &str, col: usize, tab: usize) -> usize {
    let mut w = 0;
    let mut chars = 0;
    for g in text.graphemes(true) {
        if chars >= col {
            break;
        }
        w += grapheme_width(g, tab);
        chars += g.chars().count();
    }
    w
}

/// Char offset for display column `dcol` (snapped to the grapheme that
/// contains it: left half → before, right half → after).
pub fn display_to_char(text: &str, dcol: usize, tab: usize) -> usize {
    let mut w = 0;
    let mut chars = 0;
    for g in text.graphemes(true) {
        let gw = grapheme_width(g, tab);
        if w + gw > dcol {
            if dcol - w > gw / 2 && gw > 1 {
                chars += g.chars().count();
            }
            return chars;
        }
        w += gw;
        chars += g.chars().count();
    }
    chars
}

/// Grapheme boundaries (char offsets) of a line, including 0 and the end.
fn boundaries(text: &str) -> Vec<usize> {
    let mut out = vec![0];
    let mut c = 0;
    for g in text.graphemes(true) {
        c += g.chars().count();
        out.push(c);
    }
    out
}

pub fn prev_grapheme(rope: &Rope, pos: usize) -> usize {
    if pos == 0 {
        return 0;
    }
    let line = rope.char_to_line(pos);
    let start = rope.line_to_char(line);
    if pos == start {
        return pos - 1; // onto the previous line's end (before its newline)
    }
    let b = boundaries(&line_text(rope, line));
    let col = pos - start;
    let prev = b.iter().rev().find(|&&x| x < col).copied().unwrap_or(0);
    start + prev
}

pub fn next_grapheme(rope: &Rope, pos: usize) -> usize {
    let len = rope.len_chars();
    if pos >= len {
        return len;
    }
    let line = rope.char_to_line(pos);
    let start = rope.line_to_char(line);
    let text = line_text(rope, line);
    let col = pos - start;
    let line_chars = text.chars().count();
    if col >= line_chars {
        // at the end: step over the newline (\n or \r\n)
        let next_line = (line + 1).min(rope.len_lines().saturating_sub(1));
        if next_line == line {
            return len;
        }
        return rope.line_to_char(next_line);
    }
    let b = boundaries(&text);
    start + b.iter().find(|&&x| x > col).copied().unwrap_or(line_chars)
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Class {
    Space,
    Word,
    Punct,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}

/// VS Code-style word left: skip whitespace, then a run of one class.
pub fn word_left(rope: &Rope, pos: usize) -> usize {
    if pos == 0 {
        return 0;
    }
    let line = rope.char_to_line(pos);
    let start = rope.line_to_char(line);
    if pos == start {
        return pos - 1;
    }
    let chars: Vec<char> = line_text(rope, line).chars().collect();
    let mut i = (pos - start).min(chars.len());
    while i > 0 && class(chars[i - 1]) == Class::Space {
        i -= 1;
    }
    if i > 0 {
        let k = class(chars[i - 1]);
        while i > 0 && class(chars[i - 1]) == k {
            i -= 1;
        }
    }
    start + i
}

/// VS Code-style word right: skip whitespace, then a run of one class.
pub fn word_right(rope: &Rope, pos: usize) -> usize {
    let line = rope.char_to_line(pos.min(rope.len_chars()));
    let start = rope.line_to_char(line);
    let chars: Vec<char> = line_text(rope, line).chars().collect();
    let mut i = pos - start;
    if i >= chars.len() {
        return next_grapheme(rope, pos);
    }
    while i < chars.len() && class(chars[i]) == Class::Space {
        i += 1;
    }
    if i < chars.len() {
        let k = class(chars[i]);
        while i < chars.len() && class(chars[i]) == k {
            i += 1;
        }
    }
    start + i
}

/// The word around `pos` (for double-click), as a char range.
pub fn word_at(rope: &Rope, pos: usize) -> (usize, usize) {
    let line = rope.char_to_line(pos.min(rope.len_chars()));
    let start = rope.line_to_char(line);
    let chars: Vec<char> = line_text(rope, line).chars().collect();
    if chars.is_empty() {
        return (pos, pos);
    }
    let i = (pos - start).min(chars.len() - 1);
    let k = class(chars[i]);
    let mut a = i;
    while a > 0 && class(chars[a - 1]) == k {
        a -= 1;
    }
    let mut b = i;
    while b < chars.len() && class(chars[b]) == k {
        b += 1;
    }
    (start + a, start + b)
}

/// Home: first non-blank char, or the line start if already there.
pub fn smart_home(rope: &Rope, pos: usize) -> usize {
    let line = rope.char_to_line(pos.min(rope.len_chars()));
    let start = rope.line_to_char(line);
    let text = line_text(rope, line);
    let indent = text.chars().take_while(|c| c.is_whitespace()).count();
    if pos == start + indent {
        start
    } else {
        start + indent
    }
}

pub fn line_end(rope: &Rope, pos: usize) -> usize {
    let line = rope.char_to_line(pos.min(rope.len_chars()));
    rope.line_to_char(line) + line_len(rope, line)
}

/// Whether `c` continues an identifier (for completion triggers).
pub fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphemes_and_wide_chars() {
        let r = Rope::from_str("aé👍🏽b\n中x\n");
        // "é" is one char here; "👍🏽" is 2 chars, 1 grapheme
        assert_eq!(next_grapheme(&r, 0), 1);
        assert_eq!(next_grapheme(&r, 2), 4);
        assert_eq!(prev_grapheme(&r, 4), 2);
        // end of line 0 → start of line 1
        assert_eq!(next_grapheme(&r, 5), 6);
        assert_eq!(prev_grapheme(&r, 6), 5);
        let t = line_text(&r, 1);
        assert_eq!(char_to_display(&t, 1, 4), 2);
        assert_eq!(
            display_to_char(&t, 1, 4),
            0,
            "inside a wide char snaps left"
        );
        assert_eq!(display_to_char(&t, 2, 4), 1);
    }

    #[test]
    fn tabs_are_atomic() {
        let t = "\tx";
        assert_eq!(char_to_display(t, 1, 4), 4);
        assert_eq!(display_to_char(t, 1, 4), 0);
        assert_eq!(display_to_char(t, 3, 4), 1);
        assert_eq!(display_to_char(t, 4, 4), 1);
        assert_eq!(display_to_char(t, 99, 4), 2);
    }

    #[test]
    fn words() {
        let r = Rope::from_str("let foo_bar = baz(1);\n");
        assert_eq!(word_right(&r, 0), 3);
        assert_eq!(word_right(&r, 3), 11);
        assert_eq!(word_right(&r, 11), 13);
        assert_eq!(word_left(&r, 11), 4);
        assert_eq!(word_left(&r, 4), 0);
        assert_eq!(word_left(&r, 18), 17);
        assert_eq!(word_at(&r, 6), (4, 11));
    }

    #[test]
    fn home_and_end() {
        let r = Rope::from_str("    x = 1\n");
        assert_eq!(smart_home(&r, 7), 4);
        assert_eq!(smart_home(&r, 4), 0);
        assert_eq!(smart_home(&r, 0), 4);
        assert_eq!(line_end(&r, 2), 9);
    }

    #[test]
    fn selection() {
        let mut c = Cursor::at(5);
        c.move_to(8, true);
        assert_eq!(c.selection(), Some((5, 8)));
        c.move_to(2, true);
        assert_eq!(c.selection(), Some((2, 5)));
        c.move_to(3, false);
        assert_eq!(c.selection(), None);
    }
}
