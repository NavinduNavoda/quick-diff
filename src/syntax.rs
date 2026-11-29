//! syntect wrapper with a per-line state cache. Highlighting is incremental:
//! after an edit, lines are re-parsed from the edited line down until the
//! parser state matches what was cached before the edit.

use std::sync::OnceLock;

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

/// Highlight categories (spec §6.1, syntax colors).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tok {
    Text,
    Keyword,
    Function,
    Str,
    Number,
    Comment,
}

pub struct Syntax {
    pub set: SyntaxSet,
    comment: Scope,
    string: Scope,
    number: Scope,
    keyword: Scope,
    keyword_op: Scope,
    storage: Scope,
    fn_scopes: [Scope; 4],
}

static SYNTAX: OnceLock<Syntax> = OnceLock::new();

/// Lines longer than this aren't parsed (minified files would stall).
const MAX_LINE: usize = 8 * 1024;

impl Syntax {
    pub fn get() -> &'static Syntax {
        SYNTAX.get_or_init(|| {
            let s = |n: &str| Scope::new(n).expect("valid scope");
            Syntax {
                set: SyntaxSet::load_defaults_newlines(),
                comment: s("comment"),
                string: s("string"),
                number: s("constant.numeric"),
                keyword: s("keyword"),
                keyword_op: s("keyword.operator"),
                storage: s("storage"),
                fn_scopes: [
                    s("entity.name.function"),
                    s("variable.function"),
                    s("support.function"),
                    s("meta.function-call.identifier"),
                ],
            }
        })
    }

    /// Load the syntax set on a background thread so the first frame isn't
    /// held up by it.
    pub fn preload() {
        std::thread::spawn(|| {
            Syntax::get();
        });
    }

    /// Find a syntax index for a repo path.
    pub fn for_path(&self, path: &str) -> Option<usize> {
        let name = path.rsplit('/').next().unwrap_or(path);
        let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        let by = |t: &str| -> Option<&SyntaxReference> {
            if t.is_empty() {
                None
            } else {
                self.set.find_syntax_by_extension(t)
            }
        };
        let s = by(name)
            .or_else(|| by(ext))
            .or_else(|| match ext {
                "ts" | "tsx" | "mts" | "cts" => by("js"),
                "jsx" => by("js"),
                "toml" => by("ini"),
                _ => None,
            })
            .or_else(|| match name {
                "Makefile" | "makefile" | "GNUmakefile" => by("make"),
                _ => None,
            })?;
        self.set.syntaxes().iter().position(|x| std::ptr::eq(x, s))
    }

    fn tok_of(&self, stack: &ScopeStack) -> Tok {
        for s in stack.as_slice().iter().rev() {
            let s = *s;
            if self.comment.is_prefix_of(s) {
                return Tok::Comment;
            }
            if self.string.is_prefix_of(s) {
                return Tok::Str;
            }
            if self.number.is_prefix_of(s) {
                return Tok::Number;
            }
            if self.keyword_op.is_prefix_of(s) {
                return Tok::Text;
            }
            if self.keyword.is_prefix_of(s) || self.storage.is_prefix_of(s) {
                return Tok::Keyword;
            }
            if self.fn_scopes.iter().any(|f| f.is_prefix_of(s)) {
                return Tok::Function;
            }
        }
        Tok::Text
    }

    fn in_string_or_comment(&self, stack: &ScopeStack) -> bool {
        stack
            .as_slice()
            .iter()
            .any(|s| self.comment.is_prefix_of(*s) || self.string.is_prefix_of(*s))
    }
}

/// A highlighted span: byte range within the line and its category.
pub type Span = (u32, u32, Tok);

#[derive(Clone)]
struct Entry {
    /// False when the line itself was edited (its old state is meaningless).
    fresh: bool,
    spans: Vec<Span>,
    after: (ParseState, ScopeStack),
}

/// Per-line highlight cache for one text.
#[derive(Clone)]
pub struct LineCache {
    syntax: Option<usize>,
    entries: Vec<Option<Entry>>,
    /// All entries below this index are correct.
    frontier: usize,
}

impl LineCache {
    pub fn new(syntax: Option<usize>, lines: usize) -> LineCache {
        LineCache {
            syntax,
            entries: vec![None; lines],
            frontier: 0,
        }
    }

    pub fn has_syntax(&self) -> bool {
        self.syntax.is_some()
    }

    /// Lines `start..start+removed` were replaced by `inserted` new lines.
    pub fn edit(&mut self, start: usize, removed: usize, inserted: usize) {
        let start = start.min(self.entries.len());
        let end = (start + removed).min(self.entries.len());
        self.entries
            .splice(start..end, std::iter::repeat_n(None, inserted));
        self.frontier = self.frontier.min(start);
    }

    /// Grow or shrink to `lines` entries without invalidating the rest.
    pub fn fit(&mut self, lines: usize) {
        self.entries.resize(lines, None);
        self.frontier = self.frontier.min(lines);
    }

    /// Make the cache match a new line count (when text was replaced wholesale).
    pub fn reset(&mut self, lines: usize) {
        self.entries = vec![None; lines];
        self.frontier = 0;
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    fn start_state(&self, syn: &Syntax, line: usize) -> (ParseState, ScopeStack) {
        if line == 0 {
            let sr = &syn.set.syntaxes()[self.syntax.unwrap_or(0)];
            (ParseState::new(sr), ScopeStack::new())
        } else {
            self.entries[line - 1]
                .as_ref()
                .expect("previous line computed")
                .after
                .clone()
        }
    }

    fn parse(
        syn: &Syntax,
        mut state: (ParseState, ScopeStack),
        text: &str,
        stop_at: Option<usize>,
    ) -> (Vec<Span>, (ParseState, ScopeStack), bool) {
        let mut spans: Vec<Span> = Vec::new();
        let content_len = text.trim_end_matches(['\n', '\r']).len();
        if text.len() > MAX_LINE {
            spans.push((0, content_len as u32, Tok::Text));
            return (spans, state, false);
        }
        let owned;
        let line = if text.ends_with('\n') {
            text
        } else {
            owned = format!("{text}\n");
            &owned
        };
        let ops = match state.0.parse_line(line, &syn.set) {
            Ok(o) => o,
            Err(_) => {
                spans.push((0, content_len as u32, Tok::Text));
                return (spans, state, false);
            }
        };
        let mut prev = 0usize;
        let mut ctx_hit = false;
        let push = |spans: &mut Vec<Span>, a: usize, b: usize, t: Tok| {
            let (a, b) = (a.min(content_len), b.min(content_len));
            if b <= a {
                return;
            }
            match spans.last_mut() {
                Some(last) if last.2 == t && last.1 as usize == a => last.1 = b as u32,
                _ => spans.push((a as u32, b as u32, t)),
            }
        };
        for (pos, op) in ops {
            if let Some(stop) = stop_at
                && pos > stop
                && prev <= stop
            {
                ctx_hit = syn.in_string_or_comment(&state.1);
            }
            if pos > prev {
                let t = syn.tok_of(&state.1);
                push(&mut spans, prev, pos, t);
                prev = pos;
            }
            let _ = state.1.apply(&op);
        }
        if let Some(stop) = stop_at
            && prev <= stop
        {
            ctx_hit = syn.in_string_or_comment(&state.1);
        }
        let t = syn.tok_of(&state.1);
        push(&mut spans, prev, content_len, t);
        (spans, state, ctx_hit)
    }

    /// Highlight spans for `line`, computing (and caching) every line above it
    /// that's out of date. `text(i)` returns line i including its newline.
    pub fn spans<F: Fn(usize) -> String>(&mut self, line: usize, text: F) -> Vec<Span> {
        if self.syntax.is_none() || line >= self.entries.len() {
            return Vec::new();
        }
        let syn = Syntax::get();
        while self.frontier <= line {
            let i = self.frontier;
            let start = self.start_state(syn, i);
            let (spans, after, _) = Self::parse(syn, start, &text(i), None);
            let converged = matches!(&self.entries[i], Some(e) if e.fresh && e.after == after);
            self.entries[i] = Some(Entry {
                fresh: true,
                spans,
                after,
            });
            self.frontier = i + 1;
            if converged {
                // Everything below is still valid up to the next edited line.
                while self.frontier < self.entries.len() && self.entries[self.frontier].is_some() {
                    self.frontier += 1;
                }
            }
        }
        self.entries[line]
            .as_ref()
            .map(|e| e.spans.clone())
            .unwrap_or_default()
    }

    /// Whether byte `col` of `line` is inside a string or a comment.
    pub fn in_string_or_comment<F: Fn(usize) -> String>(
        &mut self,
        line: usize,
        col: usize,
        text: F,
    ) -> bool {
        if self.syntax.is_none() || line >= self.entries.len() {
            return false;
        }
        if line > 0 {
            self.spans(line - 1, &text);
        }
        let syn = Syntax::get();
        let start = self.start_state(syn, line);
        let probe = col.saturating_sub(1);
        Self::parse(syn, start, &text(line), Some(probe)).2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(src: &str) -> Vec<String> {
        src.split_inclusive('\n').map(|s| s.to_string()).collect()
    }

    #[test]
    fn highlights_go() {
        let syn = Syntax::get();
        let idx = syn.for_path("internal/tree/tree.go");
        assert!(idx.is_some());
        let src = lines("package tree\n\n// c\nfunc New() string {\n\treturn \"x\" + 42\n}\n");
        let mut c = LineCache::new(idx, src.len());
        let get = |i: usize| src[i].clone();
        let s0 = c.spans(0, get);
        assert_eq!(s0[0], (0, 7, Tok::Keyword));
        let s2 = c.spans(2, get);
        assert_eq!(s2, vec![(0, 4, Tok::Comment)]);
        let s4 = c.spans(4, get);
        assert!(s4.iter().any(|s| s.2 == Tok::Str));
        assert!(s4.iter().any(|s| s.2 == Tok::Number));
        assert!(s4.iter().any(|s| s.2 == Tok::Keyword));
        let s3 = c.spans(3, get);
        assert!(s3.iter().any(|s| s.2 == Tok::Function));
    }

    #[test]
    fn incremental_converges() {
        let syn = Syntax::get();
        let idx = syn.for_path("a.rs");
        let mut src: Vec<String> = (0..200).map(|i| format!("let x{i} = {i};\n")).collect();
        let mut c = LineCache::new(idx, src.len());
        c.spans(199, |i| src[i].clone());
        // edit line 10 only; after re-parsing line 10 the state converges
        src[10] = "let y = 1;\n".into();
        c.edit(10, 1, 1);
        c.spans(10, |i| src[i].clone());
        assert_eq!(c.frontier, 11);
        // re-parsing line 11 finds the same state as before → all valid
        c.spans(11, |i| src[i].clone());
        assert_eq!(c.frontier, 200);
        // opening a block comment invalidates everything below
        src[20] = "/* open\n".into();
        c.edit(20, 1, 1);
        let s = c.spans(150, |i| src[i].clone());
        assert_eq!(s, vec![(0, 15, Tok::Comment)]);
    }

    #[test]
    fn string_and_comment_context() {
        let syn = Syntax::get();
        let idx = syn.for_path("a.go");
        let src = lines("x := \"abc\" // note\n");
        let mut c = LineCache::new(idx, 1);
        let get = |i: usize| src[i].clone();
        assert!(!c.in_string_or_comment(0, 2, get));
        assert!(c.in_string_or_comment(0, 8, get));
        assert!(c.in_string_or_comment(0, 16, get));
    }

    #[test]
    fn makefile_and_ts() {
        let syn = Syntax::get();
        assert!(syn.for_path("Makefile").is_some());
        assert!(syn.for_path("web/app.ts").is_some());
        assert!(syn.for_path("LICENSE").is_none());
    }
}
