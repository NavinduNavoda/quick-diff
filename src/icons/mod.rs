//! File-tree icon sets: `none` (the default), `symbols` (plain Unicode,
//! colored per language) and `emoji` (color emoji). Ctrl+K picks one
//! (outside edit mode).

pub mod emoji;
pub mod symbols;

use ratatui::style::{Color, Style};

use crate::theme::Theme;

/// The built-in icon sets, in picker order. The first is the default.
pub const SETS: &[(IconSet, &str, &str)] = &[
    (IconSet::None, "none", "None"),
    (IconSet::Symbols, "symbols", "Symbols"),
    (IconSet::Emoji, "emoji", "Emoji"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconSet {
    #[default]
    None,
    Symbols,
    Emoji,
}

impl IconSet {
    pub fn from_id(id: &str) -> Option<IconSet> {
        SETS.iter().find(|(_, i, _)| *i == id).map(|(s, _, _)| *s)
    }

    pub fn id(self) -> &'static str {
        SETS.iter()
            .find(|(s, _, _)| *s == self)
            .map(|(_, i, _)| *i)
            .unwrap_or("none")
    }

    pub fn name(self) -> &'static str {
        SETS.iter()
            .find(|(s, _, _)| *s == self)
            .map(|(_, _, n)| *n)
            .unwrap_or("None")
    }

    /// The icon (and its style) for a tree row, or None for the `none` set.
    pub fn icon(
        self,
        name: &str,
        is_dir: bool,
        open: bool,
        t: &Theme,
        truecolor: bool,
    ) -> Option<(&'static str, Style)> {
        match self {
            IconSet::None => None,
            IconSet::Emoji => {
                let g = match (is_dir, open) {
                    (true, true) => emoji::FOLDER_OPEN,
                    (true, false) => emoji::FOLDER_CLOSED,
                    _ => emoji::file_icon(name),
                };
                Some((g, Style::default()))
            }
            IconSet::Symbols => {
                if is_dir {
                    let g = if open {
                        symbols::FOLDER_OPEN
                    } else {
                        symbols::FOLDER_CLOSED
                    };
                    return Some((g, Style::default().fg(t.accent_300)));
                }
                let (g, tint) = symbols::file_icon(name);
                let c: Color = tint.color(t, truecolor);
                Some((g, Style::default().fg(c)))
            }
        }
    }

    /// A few sample icons, for the picker.
    pub fn sample(self) -> &'static str {
        match self {
            IconSet::Symbols => "■ ◆ ≡ ◩ ⚙ ◇",
            IconSet::Emoji => "📁🦀📝🌄🔧📄",
            IconSet::None => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for (s, id, _) in SETS {
            assert_eq!(IconSet::from_id(id), Some(*s));
            assert_eq!(s.id(), *id);
        }
        assert_eq!(IconSet::from_id("nerd"), None);
        assert_eq!(IconSet::default(), IconSet::None);
    }

    #[test]
    fn icons_per_set() {
        let t = Theme::named("quickdiff", &Default::default(), true);
        assert_eq!(
            IconSet::Symbols
                .icon("main.go", false, false, &t, true)
                .unwrap()
                .0,
            "◆"
        );
        assert_eq!(
            IconSet::Emoji
                .icon("main.go", false, false, &t, true)
                .unwrap()
                .0,
            "🐹"
        );
        assert_eq!(
            IconSet::Symbols
                .icon("src", true, true, &t, true)
                .unwrap()
                .0,
            "□"
        );
        assert_eq!(
            IconSet::Emoji.icon("src", true, false, &t, true).unwrap().0,
            "📁"
        );
        assert!(
            IconSet::None
                .icon("main.go", false, false, &t, true)
                .is_none()
        );
    }
}
