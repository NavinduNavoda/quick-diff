//! Repository discovery, HEAD blob lookup and the file list.

use std::path::{Path, PathBuf};

use git2::{ObjectType, Oid, Repository, StatusOptions};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RepoError {
    #[error("not a git repository: {0}")]
    NotARepo(String),
    #[error("bare repository has no working tree: {0}")]
    Bare(String),
    #[error(transparent)]
    Git(#[from] git2::Error),
}

/// What HEAD has at a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadEntry {
    Missing,
    Blob(Oid),
    Submodule,
}

/// One path the tree should show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedFile {
    pub path: String,
    pub submodule: bool,
}

pub struct GitRepo {
    pub repo: Repository,
    pub root: PathBuf,
}

impl GitRepo {
    /// Discover the repo containing `path`. When `path` is a file inside the
    /// repo, also return its repo-relative path (for preselection).
    pub fn discover(path: &Path) -> Result<(GitRepo, Option<String>), RepoError> {
        let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let start = if abs.is_file() {
            abs.parent().map(Path::to_path_buf).unwrap_or(abs.clone())
        } else {
            abs.clone()
        };
        let repo = Repository::discover(&start)
            .map_err(|_| RepoError::NotARepo(path.display().to_string()))?;
        let root = repo
            .workdir()
            .ok_or_else(|| RepoError::Bare(path.display().to_string()))?
            .to_path_buf();
        let root = std::fs::canonicalize(&root).unwrap_or(root);
        let pre = if abs.is_file() {
            abs.strip_prefix(&root)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        } else {
            None
        };
        Ok((GitRepo { repo, root }, pre))
    }

    pub fn open(root: &Path) -> Result<GitRepo, RepoError> {
        let repo = Repository::open(root)?;
        Ok(GitRepo {
            repo,
            root: root.to_path_buf(),
        })
    }

    /// Shorthand branch name, or the 7-char SHA when HEAD is detached. An
    /// unborn branch gives its name.
    pub fn branch(&self) -> String {
        match self.repo.head() {
            Ok(head) => {
                if self.repo.head_detached().unwrap_or(false) {
                    head.target()
                        .map(|o| o.to_string()[..7].to_string())
                        .unwrap_or_else(|| "HEAD".into())
                } else {
                    head.shorthand().unwrap_or("HEAD").to_string()
                }
            }
            Err(_) => {
                // Unborn: read the symbolic ref name.
                self.repo
                    .find_reference("HEAD")
                    .ok()
                    .and_then(|r| r.symbolic_target().ok().flatten().map(|s| s.to_string()))
                    .map(|s| s.trim_start_matches("refs/heads/").to_string())
                    .unwrap_or_else(|| "HEAD".into())
            }
        }
    }

    /// The tree id of HEAD, if HEAD exists.
    pub fn head_tree_id(&self) -> Option<Oid> {
        self.repo
            .head()
            .ok()
            .and_then(|h| h.peel_to_tree().ok())
            .map(|t| t.id())
    }

    pub fn head_entry(&self, head_tree: Option<Oid>, rel: &str) -> HeadEntry {
        let Some(tid) = head_tree else {
            return HeadEntry::Missing;
        };
        let Ok(tree) = self.repo.find_tree(tid) else {
            return HeadEntry::Missing;
        };
        match tree.get_path(Path::new(rel)) {
            Ok(e) => match e.kind() {
                Some(ObjectType::Blob) => HeadEntry::Blob(e.id()),
                Some(ObjectType::Commit) => HeadEntry::Submodule,
                _ => HeadEntry::Missing,
            },
            Err(_) => HeadEntry::Missing,
        }
    }

    pub fn blob(&self, oid: Oid) -> Option<Vec<u8>> {
        self.repo.find_blob(oid).ok().map(|b| b.content().to_vec())
    }

    pub fn is_ignored(&self, rel: &str) -> bool {
        self.repo.is_path_ignored(Path::new(rel)).unwrap_or(false)
    }

    /// Every tracked path (index), plus untracked non-ignored files, plus
    /// paths deleted relative to HEAD. Sorted, deduplicated.
    pub fn list_files(&self) -> Result<Vec<ListedFile>, RepoError> {
        let mut out: Vec<ListedFile> = Vec::new();
        let index = self.repo.index()?;
        for e in index.iter() {
            let path = String::from_utf8_lossy(&e.path).into_owned();
            out.push(ListedFile {
                path,
                submodule: e.mode == 0o160000,
            });
        }
        let mut opts = StatusOptions::new();
        opts.include_untracked(true)
            .recurse_untracked_dirs(true)
            .include_ignored(false)
            .exclude_submodules(false)
            .include_unmodified(false);
        for s in self.repo.statuses(Some(&mut opts))?.iter() {
            if let Ok(p) = s.path() {
                out.push(ListedFile {
                    path: p.to_string(),
                    submodule: false,
                });
            }
        }
        out.sort_by(|a, b| a.path.cmp(&b.path).then(b.submodule.cmp(&a.submodule)));
        out.dedup_by(|a, b| a.path == b.path);
        // Untracked directories that are themselves repos come back as "dir/".
        out.retain(|f| !f.path.ends_with('/'));
        Ok(out)
    }

    /// Paths git status flags (anything not clean vs HEAD/index).
    pub fn status_candidates(&self) -> Result<Vec<String>, RepoError> {
        let mut opts = StatusOptions::new();
        opts.include_untracked(true)
            .recurse_untracked_dirs(true)
            .include_ignored(false)
            .exclude_submodules(false);
        let st = self.repo.statuses(Some(&mut opts))?;
        Ok(st
            .iter()
            .filter_map(|s| s.path().ok().map(|p| p.to_string()))
            .filter(|p| !p.ends_with('/'))
            .collect())
    }
}
