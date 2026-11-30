//! Config file (`$XDG_CONFIG_HOME/quickdiff/config.toml`) and the state file
//! (`$XDG_STATE_HOME/quickdiff/state.toml`).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ContextMode {
    #[default]
    Full,
    Hunks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    #[default]
    Unified,
    Split,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Filter {
    #[default]
    All,
    Changed,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct LspServerConfig {
    pub command: Option<String>,
    pub args: Option<Vec<String>>,
    pub filetypes: Option<Vec<String>>,
    pub enabled: Option<bool>,
    pub root_markers: Option<Vec<String>>,
}

/// A fully resolved language server entry.
#[derive(Debug, Clone, PartialEq)]
pub struct LspServer {
    pub language: String,
    pub command: String,
    pub args: Vec<String>,
    pub filetypes: Vec<String>,
    pub root_markers: Vec<String>,
}

pub const DEFAULT_ROOT_MARKERS: &[&str] = &[
    "go.mod",
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "compile_commands.json",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub diff_context: ContextMode,
    pub default_view: ViewMode,
    pub default_filter: Filter,
    pub line_numbers: bool,
    pub tree_guides: bool,
    pub tree_width: u16,
    pub truecolor: String,
    /// Built-in color theme: quickdiff, one-dark, night-owl, github-dark.
    pub color_theme: Option<String>,
    /// File-tree icons: none (default), symbols, emoji.
    pub icon_theme: Option<String>,
    pub tab_width: usize,
    pub indent: HashMap<String, String>,
    pub theme: HashMap<String, String>,
    pub lsp: BTreeMap<String, LspServerConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            diff_context: ContextMode::Full,
            default_view: ViewMode::Unified,
            default_filter: Filter::All,
            line_numbers: true,
            tree_guides: true,
            tree_width: 34,
            truecolor: "auto".into(),
            color_theme: None,
            icon_theme: None,
            tab_width: 4,
            indent: HashMap::new(),
            theme: HashMap::new(),
            lsp: BTreeMap::new(),
        }
    }
}

fn default_servers() -> Vec<LspServer> {
    let s = |lang: &str, cmd: &str, args: &[&str], fts: &[&str]| LspServer {
        language: lang.into(),
        command: cmd.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        filetypes: fts.iter().map(|s| s.to_string()).collect(),
        root_markers: DEFAULT_ROOT_MARKERS.iter().map(|s| s.to_string()).collect(),
    };
    vec![
        s("go", "gopls", &[], &["go"]),
        s("rust", "rust-analyzer", &[], &["rs"]),
        s(
            "typescript",
            "typescript-language-server",
            &["--stdio"],
            &["ts", "tsx", "js", "jsx"],
        ),
        s("python", "pyright-langserver", &["--stdio"], &["py"]),
        s("c", "clangd", &[], &["c", "h", "cpp", "hpp", "cc"]),
    ]
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, toml::de::Error> {
        toml::from_str(text)
    }

    /// Load from the XDG config dir. A missing file gives the defaults; a broken
    /// one gives the defaults plus an error message to show.
    pub fn load() -> (Config, Option<String>) {
        let Some(path) = config_path() else {
            return (Config::default(), None);
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => match Config::parse(&text) {
                Ok(c) => (c, None),
                Err(e) => (
                    Config::default(),
                    Some(format!("config error: {}", e.message())),
                ),
            },
            Err(_) => (Config::default(), None),
        }
    }

    /// Indent unit for a language key (`go`, `makefile`, …): `None` means tabs,
    /// `Some(n)` means n spaces.
    pub fn indent_for(&self, lang: &str) -> Option<usize> {
        let builtin = |l: &str| -> Option<&'static str> {
            match l {
                "go" | "makefile" => Some("tab"),
                _ => None,
            }
        };
        let spec = self
            .indent
            .get(lang)
            .map(|s| s.as_str())
            .or_else(|| builtin(lang))
            .or_else(|| self.indent.get("default").map(|s| s.as_str()))
            .unwrap_or("4 spaces");
        parse_indent(spec)
    }

    /// Language servers: built-in defaults merged with `[lsp.*]` tables.
    pub fn servers(&self) -> Vec<LspServer> {
        let mut out: Vec<LspServer> = Vec::new();
        let mut defaults = default_servers();
        for (lang, user) in &self.lsp {
            if let Some(pos) = defaults.iter().position(|d| &d.language == lang) {
                let mut d = defaults.remove(pos);
                if user.enabled == Some(false) {
                    continue;
                }
                if let Some(c) = &user.command {
                    d.command = c.clone();
                }
                if let Some(a) = &user.args {
                    d.args = a.clone();
                }
                if let Some(f) = &user.filetypes {
                    d.filetypes = f.clone();
                }
                if let Some(r) = &user.root_markers {
                    d.root_markers = r.clone();
                }
                out.push(d);
            } else if user.enabled != Some(false)
                && let Some(c) = &user.command
            {
                out.push(LspServer {
                    language: lang.clone(),
                    command: c.clone(),
                    args: user.args.clone().unwrap_or_default(),
                    filetypes: user.filetypes.clone().unwrap_or_else(|| vec![lang.clone()]),
                    root_markers: user.root_markers.clone().unwrap_or_else(|| {
                        DEFAULT_ROOT_MARKERS.iter().map(|s| s.to_string()).collect()
                    }),
                });
            }
        }
        out.extend(defaults);
        out
    }
}

pub fn parse_indent(spec: &str) -> Option<usize> {
    let s = spec.trim().to_ascii_lowercase();
    if s.starts_with("tab") {
        return None;
    }
    let n: usize = s
        .split_whitespace()
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(4);
    Some(n.clamp(1, 16))
}

fn project_dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("", "", "quickdiff")
}

pub fn config_path() -> Option<PathBuf> {
    Some(project_dirs()?.config_dir().join("config.toml"))
}

pub fn state_dir() -> Option<PathBuf> {
    let p = project_dirs()?;
    Some(
        p.state_dir()
            .map(|d| d.to_path_buf())
            .unwrap_or_else(|| p.data_local_dir().to_path_buf()),
    )
}

/// Persistent UI state (tree width, last filter and view).
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct State {
    pub tree_width: Option<u16>,
    pub filter: Option<Filter>,
    pub view: Option<ViewMode>,
    /// Height of the terminal panel, once resized.
    pub term_height: Option<u16>,
    /// The theme last picked with Ctrl+T.
    pub theme: Option<String>,
    /// The icon set last picked with Ctrl+K.
    pub icons: Option<String>,
}

impl State {
    pub fn load() -> State {
        state_dir()
            .and_then(|d| std::fs::read_to_string(d.join("state.toml")).ok())
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(dir) = state_dir() else {
            return Ok(());
        };
        std::fs::create_dir_all(&dir)?;
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        let tmp = dir.join(".state.toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, dir.join("state.toml"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let c = Config::parse("").unwrap();
        assert_eq!(c.diff_context, ContextMode::Full);
        assert_eq!(c.default_view, ViewMode::Unified);
        assert_eq!(c.tree_width, 34);
        assert!(c.line_numbers && c.tree_guides);
        assert_eq!(c.indent_for("go"), None);
        assert_eq!(c.indent_for("rust"), Some(4));
        assert_eq!(c.servers().len(), 5);
    }

    #[test]
    fn overrides() {
        let c = Config::parse(
            r##"
default_view = "split"
diff_context = "hunks"
indent = { default = "2 spaces", python = "4 spaces" }
[theme]
accent = "#ff0000"
[lsp.go]
command = "bun"
args = ["fake-lsp.ts"]
[lsp.rust]
enabled = false
[lsp.zig]
command = "zls"
"##,
        )
        .unwrap();
        assert_eq!(c.default_view, ViewMode::Split);
        assert_eq!(c.diff_context, ContextMode::Hunks);
        assert_eq!(c.indent_for("rust"), Some(2));
        assert_eq!(c.indent_for("python"), Some(4));
        assert_eq!(c.indent_for("go"), None);
        let s = c.servers();
        let go = s.iter().find(|s| s.language == "go").unwrap();
        assert_eq!(go.command, "bun");
        assert_eq!(go.args, vec!["fake-lsp.ts"]);
        assert_eq!(go.filetypes, vec!["go"]);
        assert!(!s.iter().any(|s| s.language == "rust"));
        assert!(s.iter().any(|s| s.language == "zig"));
    }

    #[test]
    fn state_roundtrip() {
        let s = State {
            tree_width: Some(40),
            filter: Some(Filter::Changed),
            view: Some(ViewMode::Split),
            term_height: Some(12),
            theme: Some("night-owl".into()),
            icons: Some("emoji".into()),
        };
        let t = toml::to_string(&s).unwrap();
        assert_eq!(toml::from_str::<State>(&t).unwrap(), s);
    }
}
