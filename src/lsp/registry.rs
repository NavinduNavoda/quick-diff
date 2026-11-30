//! Language → server configuration, lazy start per (language, workspace
//! root), and the restart policy.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use super::convert::Encoding;
use crate::config::LspServer;

/// Restart a crashed server at most 3 times in 2 minutes.
#[derive(Debug, Default, Clone)]
pub struct RestartPolicy {
    times: Vec<Instant>,
}

pub const MAX_RESTARTS: usize = 3;
pub const WINDOW: Duration = Duration::from_secs(120);

impl RestartPolicy {
    /// Whether another restart is allowed now (and record it if so).
    pub fn allow(&mut self, now: Instant) -> bool {
        self.times.retain(|t| now.duration_since(*t) < WINDOW);
        if self.times.len() < MAX_RESTARTS {
            self.times.push(now);
            true
        } else {
            false
        }
    }
}

/// What an in-flight request was for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    Initialize,
    Shutdown,
    /// Completion for (path, request generation).
    Completion(String, u64),
    Resolve(String, u64),
    Hover(String, u64),
    Definition(String, u64),
}

pub struct Server {
    pub cfg: LspServer,
    pub root: PathBuf,
    pub tx: Option<UnboundedSender<Value>>,
    pub generation: u64,
    pub initialized: bool,
    pub caps: Value,
    pub enc: Encoding,
    /// textDocumentSync kind: 0 none, 1 full, 2 incremental.
    pub sync: u8,
    pub next_id: i64,
    pub pending: HashMap<i64, Pending>,
    pub policy: RestartPolicy,
    /// Gave up (or never started).
    pub dead: bool,
}

impl Server {
    pub fn send(&self, v: Value) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(v);
        }
    }

    pub fn request(&mut self, method: &str, params: Value, p: Pending) -> i64 {
        self.next_id += 1;
        let id = self.next_id;
        self.pending.insert(id, p);
        self.send(super::transport::request(id, method, params));
        id
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.send(super::transport::notification(method, params));
    }

    pub fn trigger_chars(&self) -> Vec<String> {
        self.caps["completionProvider"]["triggerCharacters"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[derive(Default)]
pub struct Registry {
    pub configs: Vec<LspServer>,
    pub servers: Vec<Server>,
    /// (language, root) → server index.
    pub by_key: HashMap<(String, PathBuf), usize>,
    /// Languages with LSP turned off (missing binary, gave up).
    pub off: HashSet<String>,
}

/// File extension (or the whole name for extension-less files).
pub fn ext_of(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.')
        .map(|(_, e)| e.to_string())
        .unwrap_or_else(|| name.to_string())
}

/// The workspace root for a file: the nearest directory (up to the repo
/// root) holding a root marker, else the repo root.
pub fn workspace_root(repo_root: &Path, file_rel: &str, markers: &[String]) -> PathBuf {
    let mut dir = repo_root.join(file_rel);
    dir.pop();
    while dir.starts_with(repo_root) {
        if markers.iter().any(|m| dir.join(m).exists()) {
            return dir;
        }
        if dir == repo_root || !dir.pop() {
            break;
        }
    }
    repo_root.to_path_buf()
}

impl Registry {
    pub fn new(configs: Vec<LspServer>) -> Registry {
        Registry {
            configs,
            ..Default::default()
        }
    }

    pub fn config_for(&self, path: &str) -> Option<&LspServer> {
        let ext = ext_of(path);
        self.configs.iter().find(|c| c.filetypes.contains(&ext))
    }
}

/// LSP `languageId` for a file.
pub fn language_id(path: &str, lang: &str) -> String {
    match ext_of(path).as_str() {
        "ts" => "typescript",
        "tsx" => "typescriptreact",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "cpp" | "hpp" | "cc" | "cxx" => "cpp",
        "c" | "h" => "c",
        "py" => "python",
        "rs" => "rust",
        "go" => "go",
        _ => lang,
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_policy() {
        let mut p = RestartPolicy::default();
        let t0 = Instant::now();
        assert!(p.allow(t0));
        assert!(p.allow(t0 + Duration::from_secs(10)));
        assert!(p.allow(t0 + Duration::from_secs(20)));
        assert!(!p.allow(t0 + Duration::from_secs(30)), "4th within 2 min");
        assert!(
            p.allow(t0 + Duration::from_secs(125)),
            "the first one aged out"
        );
    }

    #[test]
    fn roots_and_lookup() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        std::fs::create_dir_all(root.join("svc/api")).unwrap();
        std::fs::write(root.join("svc/go.mod"), "module x").unwrap();
        let m: Vec<String> = vec!["go.mod".into()];
        assert_eq!(
            workspace_root(root, "svc/api/main.go", &m),
            root.join("svc")
        );
        assert_eq!(workspace_root(root, "other/x.go", &m), root.to_path_buf());
        let reg = Registry::new(crate::config::Config::default().servers());
        assert_eq!(reg.config_for("a/b.go").unwrap().language, "go");
        assert_eq!(reg.config_for("x.tsx").unwrap().language, "typescript");
        assert!(reg.config_for("README.md").is_none());
        assert_eq!(language_id("a.tsx", "typescript"), "typescriptreact");
    }
}
