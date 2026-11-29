//! Live watching (milestone 3): applying file-system changes to the tree,
//! the statuses and open buffers.

use std::collections::{HashMap, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::time::Instant;

use crate::app::App;
use crate::editor::buffer::{LineEnding, normalize};
use crate::git::repo::HeadEntry;
use crate::git::status::{self, FileInfo};

pub fn content_hash(b: Option<&[u8]>) -> u64 {
    let mut h = DefaultHasher::new();
    match b {
        Some(b) => {
            1u8.hash(&mut h);
            b.hash(&mut h);
        }
        None => 0u8.hash(&mut h),
    }
    h.finish()
}

impl App {
    pub fn start_watcher(&mut self) {
        if self.opts.no_watch {
            return;
        }
        match crate::watch::start(&self.root, self.tx.clone()) {
            Ok(w) => self.watcher = Some(w),
            Err(e) => {
                tracing::warn!("watcher: {e}");
                self.show_toast(&format!("watching failed: {e}"));
            }
        }
    }

    /// `w`: pause or resume watching. Resuming catches up on anything that
    /// changed meanwhile.
    pub fn toggle_watch(&mut self) {
        self.watching = !self.watching;
        if self.watching {
            self.show_toast("watching resumed");
            self.resync_buffers();
            self.flash_on_scan = true;
            self.request_rescan();
        } else {
            self.show_toast("watching paused");
        }
    }

    /// Start a background rescan, or queue one if a scan is running.
    pub fn request_rescan(&mut self) {
        if self.scan_in_flight {
            self.rescan_pending = true;
        } else {
            self.scan_in_flight = true;
            self.start_scan();
        }
    }

    pub fn on_head_changed(&mut self) {
        if !self.watching {
            return;
        }
        self.flash_on_scan = true;
        self.request_rescan();
    }

    /// Reload clean buffers whose file changed; mark dirty ones as conflicts.
    fn resync_buffers(&mut self) {
        let paths: Vec<String> = self.buffers.keys().cloned().collect();
        for p in paths {
            self.sync_buffer(&p, status::read_work(&self.root, &p).as_deref());
        }
    }

    /// Bring one buffer in line with the disk. Returns true when the disk
    /// content differs from what the buffer last saw.
    fn sync_buffer(&mut self, rel: &str, work: Option<&[u8]>) -> bool {
        let Some(b) = self.buffers.get_mut(rel) else {
            return false;
        };
        match work {
            Some(bytes) if !status::is_binary(bytes) => {
                let text = String::from_utf8_lossy(bytes);
                let norm = normalize(&text, LineEnding::detect(&text));
                if norm == b.disk_text {
                    return false;
                }
                if b.dirty {
                    b.conflict = true;
                } else {
                    b.reload(&text);
                }
                true
            }
            _ => {
                if b.dirty {
                    b.conflict = true;
                } else {
                    self.buffers.remove(rel);
                }
                true
            }
        }
    }

    /// Debounced file-system changes (repo-relative paths, ignored paths
    /// already filtered out).
    pub fn on_fs_changed(&mut self, paths: Vec<String>) {
        if !self.watching {
            return;
        }
        let now = Instant::now();
        let mut set_changed = false;
        let mut need_rescan = false;
        let mut flashed: Vec<String> = Vec::new();
        for rel in paths {
            let abs = self.root.join(&rel);
            let known_dir = self
                .tree
                .get(&rel)
                .is_some_and(|id| self.tree.nodes[id].is_dir);
            if abs.is_dir() || known_dir {
                // A directory appeared or vanished: let a full scan sort it out.
                need_rescan = true;
                continue;
            }
            if self.repo.is_ignored(&rel) {
                continue;
            }
            let work = status::read_work(&self.root, &rel);
            let hash = content_hash(work.as_deref());
            let mut changed = self.work_hash.get(&rel) != Some(&hash);
            if self.buffers.contains_key(&rel) {
                changed = self.sync_buffer(&rel, work.as_deref()) && changed;
            }
            self.work_hash.insert(rel.clone(), hash);
            let dirty = self.is_dirty(&rel);
            let in_head = !matches!(
                self.repo.head_entry(self.head_tree, &rel),
                HeadEntry::Missing
            );
            if work.is_none() && !in_head && !dirty {
                // An untracked file was deleted: it disappears.
                if self.files.remove(&rel).is_some() {
                    set_changed = true;
                }
                continue;
            }
            let info = if dirty {
                let text = self.buffers[&rel].file_text();
                status::file_info(&self.repo, self.head_tree, &rel, Some(text.as_bytes()))
            } else {
                status::file_info(&self.repo, self.head_tree, &rel, work.as_deref())
            };
            if !self.files.contains_key(&rel) {
                set_changed = true;
            }
            let old = self.files.insert(rel.clone(), info.clone());
            if changed || old.as_ref() != Some(&info) {
                self.flashes.insert(rel.clone(), now);
                flashed.push(rel);
            }
        }
        if set_changed {
            self.rebuild_tree();
        } else {
            self.recount_changes();
        }
        for f in &flashed {
            if let Some(id) = self.tree.get(f) {
                self.tree.expand_ancestors(id);
            }
        }
        self.refresh_visible();
        self.ensure_selection_visible();
        self.mark_view_dirty();
        self.needs_render = true;
        if need_rescan {
            self.flash_on_scan = true;
            self.request_rescan();
        }
    }

    /// Flash and reveal files whose status or counts changed in a rescan.
    pub fn flash_scan_changes(&mut self, old: &HashMap<String, FileInfo>) {
        let now = Instant::now();
        let changed: Vec<String> = self
            .files
            .iter()
            .filter(|(p, i)| old.get(*p) != Some(*i))
            .map(|(p, _)| p.clone())
            .chain(old.keys().filter(|p| !self.files.contains_key(*p)).cloned())
            .collect();
        for p in changed {
            if let Some(id) = self.tree.get(&p) {
                self.tree.expand_ancestors(id);
                self.flashes.insert(p, now);
            }
        }
        self.refresh_visible();
    }
}
