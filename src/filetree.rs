//! File tree model (spec §5): every tracked file plus untracked, non-ignored
//! files. Directories first, then case-insensitive alphabetical.

use std::collections::{HashMap, HashSet};

use crate::config::Filter;

pub type NodeId = usize;

#[derive(Debug, Clone)]
pub struct Node {
    pub name: String,
    /// Repo-relative path; "" for the root.
    pub path: String,
    pub is_dir: bool,
    pub children: Vec<NodeId>,
    pub parent: Option<NodeId>,
    /// Dirs: number of changed files below. Files: 1 if changed.
    pub changes: u32,
    pub expanded: bool,
    pub depth: u16,
}

#[derive(Debug, Clone)]
pub struct FileTree {
    pub nodes: Vec<Node>,
    pub by_path: HashMap<String, NodeId>,
}

pub const ROOT: NodeId = 0;

impl FileTree {
    /// Build from repo-relative paths.
    pub fn build<'a>(paths: impl IntoIterator<Item = &'a str>) -> FileTree {
        let mut t = FileTree {
            nodes: vec![Node {
                name: String::new(),
                path: String::new(),
                is_dir: true,
                children: Vec::new(),
                parent: None,
                changes: 0,
                expanded: true,
                depth: 0,
            }],
            by_path: HashMap::new(),
        };
        t.by_path.insert(String::new(), ROOT);
        for p in paths {
            t.insert(p);
        }
        t.sort();
        t
    }

    fn insert(&mut self, path: &str) {
        if path.is_empty() || self.by_path.contains_key(path) {
            return;
        }
        let mut parent = ROOT;
        let mut acc = String::new();
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        for (i, part) in parts.iter().enumerate() {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(part);
            let last = i + 1 == parts.len();
            if let Some(&id) = self.by_path.get(&acc) {
                parent = id;
                continue;
            }
            let id = self.nodes.len();
            self.nodes.push(Node {
                name: part.to_string(),
                path: acc.clone(),
                is_dir: !last,
                children: Vec::new(),
                parent: Some(parent),
                changes: 0,
                expanded: false,
                depth: i as u16,
            });
            self.nodes[parent].children.push(id);
            self.by_path.insert(acc.clone(), id);
            parent = id;
        }
    }

    /// Add a (possibly empty) directory, keeping children sorted.
    pub fn insert_dir(&mut self, path: &str) {
        let mut parent = ROOT;
        let mut acc = String::new();
        for (i, part) in path.split('/').filter(|p| !p.is_empty()).enumerate() {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(part);
            if let Some(&id) = self.by_path.get(&acc) {
                parent = id;
                continue;
            }
            let id = self.nodes.len();
            self.nodes.push(Node {
                name: part.to_string(),
                path: acc.clone(),
                is_dir: true,
                children: Vec::new(),
                parent: Some(parent),
                changes: 0,
                expanded: false,
                depth: i as u16,
            });
            self.nodes[parent].children.push(id);
            self.by_path.insert(acc.clone(), id);
            parent = id;
        }
        self.sort();
    }

    fn sort(&mut self) {
        let keys: Vec<(bool, String)> = self
            .nodes
            .iter()
            .map(|n| (n.is_dir, n.name.to_lowercase()))
            .collect();
        for n in &mut self.nodes {
            n.children.sort_by(|a, b| {
                let (ka, kb) = (&keys[*a], &keys[*b]);
                kb.0.cmp(&ka.0).then_with(|| ka.1.cmp(&kb.1))
            });
        }
    }

    pub fn get(&self, path: &str) -> Option<NodeId> {
        self.by_path.get(path).copied()
    }

    /// Recompute `changes` from a set of changed file paths.
    pub fn set_changes(&mut self, changed: &HashSet<String>) {
        for n in &mut self.nodes {
            n.changes = 0;
        }
        for p in changed {
            if let Some(mut id) = self.get(p) {
                if self.nodes[id].is_dir {
                    continue;
                }
                self.nodes[id].changes = 1;
                while let Some(par) = self.nodes[id].parent {
                    self.nodes[par].changes += 1;
                    id = par;
                }
            }
        }
    }

    /// Expand every directory that contains changes.
    pub fn expand_changed(&mut self) {
        for n in &mut self.nodes {
            if n.is_dir && n.changes > 0 {
                n.expanded = true;
            }
        }
    }

    pub fn expand_ancestors(&mut self, id: NodeId) {
        let mut cur = self.nodes[id].parent;
        while let Some(p) = cur {
            self.nodes[p].expanded = true;
            cur = self.nodes[p].parent;
        }
    }

    /// Copy expansion state from an older tree, matching by path.
    pub fn copy_expansion(&mut self, old: &FileTree) {
        for n in &mut self.nodes {
            if let Some(&oid) = old.by_path.get(&n.path) {
                n.expanded = old.nodes[oid].expanded;
            }
        }
    }

    /// Rows to show, in display order.
    #[cfg(test)]
    pub fn visible(&self, filter: Filter) -> Vec<NodeId> {
        self.visible_keep(filter, None)
    }

    /// Like `visible`, but `keep` (and its ancestors) stay visible even when
    /// the filter would hide them.
    pub fn visible_keep(&self, filter: Filter, keep: Option<NodeId>) -> Vec<NodeId> {
        let mut out = Vec::new();
        self.walk_visible(ROOT, filter, keep, &mut out);
        out
    }

    fn walk_visible(
        &self,
        id: NodeId,
        filter: Filter,
        keep: Option<NodeId>,
        out: &mut Vec<NodeId>,
    ) {
        for &c in &self.nodes[id].children {
            let n = &self.nodes[c];
            let kept = keep.is_some_and(|k| k == c || self.is_ancestor(c, k));
            if filter == Filter::Changed && n.changes == 0 && !kept {
                continue;
            }
            out.push(c);
            if n.is_dir && n.expanded {
                self.walk_visible(c, filter, keep, out);
            }
        }
    }

    /// Every file in display order, ignoring collapse state.
    pub fn files_in_order(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![ROOT];
        // iterative DFS preserving child order
        while let Some(id) = stack.pop() {
            let n = &self.nodes[id];
            if !n.is_dir {
                out.push(id);
                continue;
            }
            for &c in n.children.iter().rev() {
                stack.push(c);
            }
        }
        out
    }

    /// Files under a directory (all descendants), in display order.
    pub fn files_under(&self, dir: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![dir];
        while let Some(id) = stack.pop() {
            let n = &self.nodes[id];
            if !n.is_dir {
                out.push(id);
                continue;
            }
            for &c in n.children.iter().rev() {
                stack.push(c);
            }
        }
        out
    }

    pub fn is_ancestor(&self, anc: NodeId, mut id: NodeId) -> bool {
        while let Some(p) = self.nodes[id].parent {
            if p == anc {
                return true;
            }
            id = p;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> FileTree {
        FileTree::build([
            "README.md",
            "internal/tree/tree.go",
            "internal/tree/node.go",
            "internal/diff/parser.go",
            "cmd/quickdiff/main.go",
            "go.mod",
            "Makefile",
            "internal/a.go",
        ])
    }

    fn names(t: &FileTree, ids: &[NodeId]) -> Vec<String> {
        ids.iter().map(|&i| t.nodes[i].path.clone()).collect()
    }

    #[test]
    fn sorts_dirs_first_case_insensitive() {
        let mut t = tree();
        for n in &mut t.nodes {
            n.expanded = true;
        }
        assert_eq!(
            names(&t, &t.visible(Filter::All)),
            vec![
                "cmd",
                "cmd/quickdiff",
                "cmd/quickdiff/main.go",
                "internal",
                "internal/diff",
                "internal/diff/parser.go",
                "internal/tree",
                "internal/tree/node.go",
                "internal/tree/tree.go",
                "internal/a.go",
                "go.mod",
                "Makefile",
                "README.md",
            ]
        );
    }

    #[test]
    fn changes_and_filter() {
        let mut t = tree();
        let changed: HashSet<String> = ["internal/tree/tree.go", "go.mod"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        t.set_changes(&changed);
        t.expand_changed();
        assert_eq!(t.nodes[t.get("internal").unwrap()].changes, 1);
        assert_eq!(t.nodes[ROOT].changes, 2);
        assert_eq!(
            names(&t, &t.visible(Filter::Changed)),
            vec![
                "internal",
                "internal/tree",
                "internal/tree/tree.go",
                "go.mod"
            ]
        );
        // collapsed dirs without changes stay closed
        assert!(!t.nodes[t.get("cmd").unwrap()].expanded);
        let order = names(&t, &t.files_in_order());
        assert_eq!(order[0], "cmd/quickdiff/main.go");
        assert_eq!(order.last().unwrap(), "README.md");
    }

    #[test]
    fn ancestors() {
        let mut t = tree();
        let id = t.get("cmd/quickdiff/main.go").unwrap();
        t.expand_ancestors(id);
        assert!(t.nodes[t.get("cmd/quickdiff").unwrap()].expanded);
        assert!(t.is_ancestor(t.get("cmd").unwrap(), id));
        assert_eq!(t.files_under(t.get("internal").unwrap()).len(), 4);
    }
}
