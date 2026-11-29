//! Per-file status (A/M/D/clean vs HEAD) and the full background scan.

use std::collections::HashMap;
use std::path::Path;

use git2::Oid;

use super::repo::{GitRepo, HeadEntry, ListedFile, RepoError};
use crate::diff::compute;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Added,
    Modified,
    Deleted,
    Clean,
}

impl Status {
    pub fn letter(self) -> &'static str {
        match self {
            Status::Added => "A",
            Status::Modified => "M",
            Status::Deleted => "D",
            Status::Clean => "",
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            Status::Added => "added",
            Status::Modified => "modified",
            Status::Deleted => "deleted",
            Status::Clean => "unchanged",
        }
    }
    pub fn changed(self) -> bool {
        self != Status::Clean
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    pub status: Status,
    pub add: u32,
    pub del: u32,
    pub binary: bool,
    pub submodule: bool,
    pub old_size: u64,
    pub new_size: u64,
}

impl FileInfo {
    pub fn clean() -> FileInfo {
        FileInfo {
            status: Status::Clean,
            add: 0,
            del: 0,
            binary: false,
            submodule: false,
            old_size: 0,
            new_size: 0,
        }
    }
}

/// Git's heuristic (a NUL in the first 8000 bytes), plus anything that isn't
/// UTF-8, since the editor only handles UTF-8 text.
pub fn is_binary(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(8000)];
    head.contains(&0) || std::str::from_utf8(bytes).is_err()
}

/// Compare working-tree content with HEAD content.
pub fn compute_info(head: Option<&[u8]>, work: Option<&[u8]>) -> FileInfo {
    let mut info = FileInfo::clean();
    info.old_size = head.map(|h| h.len() as u64).unwrap_or(0);
    info.new_size = work.map(|w| w.len() as u64).unwrap_or(0);
    info.binary = head.is_some_and(is_binary) || work.is_some_and(is_binary);
    info.status = match (head, work) {
        (None, None) => Status::Clean,
        (None, Some(_)) => Status::Added,
        (Some(_), None) => Status::Deleted,
        (Some(h), Some(w)) => {
            if h == w {
                Status::Clean
            } else {
                Status::Modified
            }
        }
    };
    if info.status.changed() && !info.binary {
        let old = head.map(|h| String::from_utf8_lossy(h)).unwrap_or_default();
        let new = work.map(|w| String::from_utf8_lossy(w)).unwrap_or_default();
        let (a, d) = compute::count(&old, &new);
        info.add = a;
        info.del = d;
    }
    info
}

/// Read a working-tree file. Symlinks give their target, like git stores them.
pub fn read_work(root: &Path, rel: &str) -> Option<Vec<u8>> {
    let p = root.join(rel);
    let meta = std::fs::symlink_metadata(&p).ok()?;
    if meta.file_type().is_symlink() {
        return std::fs::read_link(&p)
            .ok()
            .map(|t| t.to_string_lossy().into_owned().into_bytes());
    }
    if !meta.is_file() {
        return None;
    }
    std::fs::read(&p).ok()
}

/// Status of one file, reading HEAD and the working tree.
pub fn file_info(
    repo: &GitRepo,
    head_tree: Option<Oid>,
    rel: &str,
    work: Option<&[u8]>,
) -> FileInfo {
    match repo.head_entry(head_tree, rel) {
        HeadEntry::Submodule => {
            let mut i = FileInfo::clean();
            i.submodule = true;
            i
        }
        HeadEntry::Blob(oid) => {
            let head = repo.blob(oid);
            compute_info(head.as_deref(), work)
        }
        HeadEntry::Missing => compute_info(None, work),
    }
}

/// Result of a full scan, run off the UI thread.
#[derive(Debug, Clone)]
pub struct ScanResult {
    pub files: Vec<ListedFile>,
    pub infos: HashMap<String, FileInfo>,
    pub branch: String,
    pub head_tree: Option<Oid>,
}

pub fn scan(root: &Path) -> Result<ScanResult, RepoError> {
    let repo = GitRepo::open(root)?;
    let files = repo.list_files()?;
    let head_tree = repo.head_tree_id();
    let mut infos = HashMap::new();
    let candidates = repo.status_candidates()?;
    let submodules: std::collections::HashSet<&str> = files
        .iter()
        .filter(|f| f.submodule)
        .map(|f| f.path.as_str())
        .collect();
    for rel in candidates {
        if submodules.contains(rel.as_str()) {
            let mut i = FileInfo::clean();
            i.submodule = true;
            i.status = Status::Modified;
            infos.insert(rel, i);
            continue;
        }
        let work = read_work(root, &rel);
        let info = file_info(&repo, head_tree, &rel, work.as_deref());
        infos.insert(rel, info);
    }
    for f in &files {
        if f.submodule {
            infos.entry(f.path.clone()).or_insert_with(|| {
                let mut i = FileInfo::clean();
                i.submodule = true;
                i
            });
        }
    }
    Ok(ScanResult {
        files,
        infos,
        branch: repo.branch(),
        head_tree,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses() {
        assert_eq!(compute_info(None, Some(b"a\n")).status, Status::Added);
        assert_eq!(compute_info(Some(b"a\n"), None).status, Status::Deleted);
        assert_eq!(
            compute_info(Some(b"a\n"), Some(b"a\n")).status,
            Status::Clean
        );
        let m = compute_info(Some(b"a\nb\n"), Some(b"a\nc\nd\n"));
        assert_eq!(m.status, Status::Modified);
        assert_eq!((m.add, m.del), (2, 1));
        let b = compute_info(Some(b"a\0b"), Some(b"a\0c"));
        assert!(b.binary);
        assert_eq!((b.add, b.del), (0, 0));
    }
}
