//! File watching: notify (inotify) → debounced at 80 ms → `Msg::FsChanged`.
//!
//! Filtering happens on the debouncer thread so the UI only sees paths that
//! matter: `.git/` is ignored except `HEAD`, `index` and `refs/**` (any of
//! those means HEAD may have moved), and gitignored paths are skipped.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use notify::event::{AccessKind, AccessMode};
use notify::{EventKind, RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, Debouncer, RecommendedCache, new_debouncer};
use tokio::sync::mpsc::UnboundedSender;

use crate::app::Msg;

pub const DEBOUNCE: Duration = Duration::from_millis(80);

/// Keeps the watcher alive; dropping it stops watching.
pub struct Watcher {
    _stop: std::sync::mpsc::Sender<()>,
}

/// What a raw path means for the app.
#[derive(Debug, PartialEq, Eq)]
pub enum Kind {
    /// A working-tree path (repo-relative).
    Work(String),
    /// `.git/HEAD`, `.git/index` or a ref changed.
    GitMeta,
    Skip,
}

/// Classify a repo-relative path (with `/` separators).
pub fn classify(rel: &str) -> Kind {
    if rel.is_empty() {
        return Kind::Skip;
    }
    if rel == ".git" || rel.starts_with(".git/") {
        let meta = rel == ".git/HEAD"
            || rel == ".git/index"
            || rel == ".git/packed-refs"
            || rel.starts_with(".git/refs/");
        return if meta && !rel.ends_with(".lock") {
            Kind::GitMeta
        } else {
            Kind::Skip
        };
    }
    Kind::Work(rel.to_string())
}

fn rel_of(root: &Path, p: &Path) -> Option<String> {
    let r = p.strip_prefix(root).ok()?;
    Some(r.to_string_lossy().replace('\\', "/"))
}

/// Start watching on a background thread (adding inotify watches walks the
/// whole tree, which shouldn't hold up the first frame).
pub fn start(root: &Path, tx: UnboundedSender<Msg>) -> notify::Result<Watcher> {
    let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
    let root = root.to_path_buf();
    let err_tx = tx.clone();
    std::thread::Builder::new()
        .name("quickdiff-watch".into())
        .spawn(move || match build(&root, tx) {
            Ok(_deb) => {
                // Catch up on anything that changed before the watches existed.
                let _ = err_tx.send(Msg::WatchReady);
                // Block until the app drops the Watcher.
                let _ = stop_rx.recv();
            }
            Err(e) => {
                tracing::warn!("watcher: {e}");
                let _ = err_tx.send(Msg::WatchFailed(e.to_string()));
            }
        })
        .map_err(|e| notify::Error::generic(&e.to_string()))?;
    Ok(Watcher { _stop: stop_tx })
}

fn build(
    root: &Path,
    tx: UnboundedSender<Msg>,
) -> notify::Result<Debouncer<RecommendedWatcher, RecommendedCache>> {
    let root: PathBuf = root.to_path_buf();
    let repo = git2::Repository::open(&root).ok();
    let hroot = root.clone();
    let handler = move |res: DebounceEventResult| {
        let events = match res {
            Ok(ev) => ev,
            Err(errs) => {
                for e in errs {
                    tracing::warn!("watch error: {e}");
                }
                return;
            }
        };
        let mut paths: BTreeSet<String> = BTreeSet::new();
        let mut meta = false;
        for ev in events {
            if let EventKind::Access(a) = ev.event.kind
                && a != AccessKind::Close(AccessMode::Write)
            {
                continue;
            }
            for p in &ev.event.paths {
                let Some(rel) = rel_of(&hroot, p) else {
                    continue;
                };
                match classify(&rel) {
                    Kind::GitMeta => meta = true,
                    Kind::Work(r) => {
                        let ignored = repo
                            .as_ref()
                            .is_some_and(|r2| r2.is_path_ignored(Path::new(&r)).unwrap_or(false));
                        if !ignored {
                            paths.insert(r);
                        }
                    }
                    Kind::Skip => {}
                }
            }
        }
        if meta {
            let _ = tx.send(Msg::HeadChanged);
        }
        if !paths.is_empty() {
            tracing::debug!("fs changed: {paths:?}");
            let _ = tx.send(Msg::FsChanged(paths.into_iter().collect()));
        }
    };
    let mut deb = new_debouncer(DEBOUNCE, None, handler)?;
    deb.watch(&root, RecursiveMode::Recursive)?;
    Ok(deb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_paths() {
        assert_eq!(classify("src/a.rs"), Kind::Work("src/a.rs".into()));
        assert_eq!(classify(".git/HEAD"), Kind::GitMeta);
        assert_eq!(classify(".git/index"), Kind::GitMeta);
        assert_eq!(classify(".git/refs/heads/main"), Kind::GitMeta);
        assert_eq!(classify(".git/index.lock"), Kind::Skip);
        assert_eq!(classify(".git/objects/ab/cdef"), Kind::Skip);
        assert_eq!(classify(".git/logs/HEAD"), Kind::Skip);
        assert_eq!(classify(".gitignore"), Kind::Work(".gitignore".into()));
    }
}
