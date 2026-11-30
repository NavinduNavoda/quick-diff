//! Position encodings (utf-8 / utf-16) ↔ char columns, and file URIs.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoding {
    Utf8,
    #[default]
    Utf16,
}

impl Encoding {
    pub fn from_server(s: Option<&str>) -> Encoding {
        match s {
            Some("utf-8") => Encoding::Utf8,
            _ => Encoding::Utf16,
        }
    }
}

/// LSP column (in `enc` code units) → char column within `line`.
pub fn lsp_col_to_char(line: &str, col: u32, enc: Encoding) -> usize {
    let mut units = 0u32;
    for (i, c) in line.chars().enumerate() {
        if units >= col {
            return i;
        }
        units += match enc {
            Encoding::Utf8 => c.len_utf8() as u32,
            Encoding::Utf16 => c.len_utf16() as u32,
        };
    }
    line.chars().count()
}

/// Char column within `line` → LSP column in `enc` code units.
pub fn char_to_lsp_col(line: &str, col: usize, enc: Encoding) -> u32 {
    line.chars()
        .take(col)
        .map(|c| match enc {
            Encoding::Utf8 => c.len_utf8() as u32,
            Encoding::Utf16 => c.len_utf16() as u32,
        })
        .sum()
}

fn keep(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-._~/".contains(&b)
}

pub fn path_to_uri(p: &Path) -> String {
    let s = p.to_string_lossy();
    let mut out = String::from("file://");
    for b in s.bytes() {
        if keep(b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?, 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(PathBuf::from(String::from_utf8(out).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_and_utf8_columns() {
        let line = "a😀é b";
        // utf-16: a=1, 😀=2, é=1
        assert_eq!(char_to_lsp_col(line, 2, Encoding::Utf16), 3);
        assert_eq!(char_to_lsp_col(line, 3, Encoding::Utf16), 4);
        assert_eq!(char_to_lsp_col(line, 2, Encoding::Utf8), 5);
        assert_eq!(char_to_lsp_col(line, 3, Encoding::Utf8), 7);
        assert_eq!(lsp_col_to_char(line, 3, Encoding::Utf16), 2);
        assert_eq!(lsp_col_to_char(line, 7, Encoding::Utf8), 3);
        // past the end clamps
        assert_eq!(lsp_col_to_char(line, 99, Encoding::Utf16), 5);
        // round trip every column
        for c in 0..=5 {
            for e in [Encoding::Utf8, Encoding::Utf16] {
                assert_eq!(lsp_col_to_char(line, char_to_lsp_col(line, c, e), e), c);
            }
        }
    }

    #[test]
    fn uris() {
        let p = Path::new("/tmp/my dir/a#b.go");
        let u = path_to_uri(p);
        assert_eq!(u, "file:///tmp/my%20dir/a%23b.go");
        assert_eq!(uri_to_path(&u).unwrap(), p);
        assert_eq!(
            uri_to_path("file:///x/%C3%A9.rs").unwrap(),
            Path::new("/x/é.rs")
        );
        assert_eq!(uri_to_path("http://x"), None);
        assert_eq!(Encoding::from_server(Some("utf-8")), Encoding::Utf8);
        assert_eq!(Encoding::from_server(None), Encoding::Utf16);
    }
}
