//! Navigation and views (milestone 2): filter, unified/split, changed-file
//! and next-change navigation, the directory view, mouse, divider drag and
//! the state file.

use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use crate::app::{App, Content, Focus, Hit};
use crate::config::{Filter, ViewMode};
use crate::filetree::NodeId;
use crate::ui::layout::clamp_tree_width;

impl App {
    /// Select `id`, expand its ancestors and scroll the tree to it.
    pub fn reveal(&mut self, id: NodeId) {
        self.tree.expand_ancestors(id);
        self.select(id);
        self.refresh_visible();
        self.ensure_selection_visible();
    }

    pub fn toggle_filter(&mut self) {
        self.filter = match self.filter {
            Filter::All => Filter::Changed,
            Filter::Changed => Filter::All,
        };
        if self.filter == Filter::Changed {
            let changed = self
                .selected
                .is_some_and(|s| self.tree.nodes[s].changes > 0);
            if !changed && let Some(&first) = self.changed_order().first() {
                self.reveal(first);
            }
        }
        self.refresh_visible();
        self.ensure_selection_visible();
        self.state.filter = Some(self.filter);
        self.save_state();
    }

    pub fn toggle_view(&mut self) {
        self.view_mode = match self.view_mode {
            ViewMode::Unified => ViewMode::Split,
            ViewMode::Split => ViewMode::Unified,
        };
        self.mark_view_dirty();
        self.state.view = Some(self.view_mode);
        self.save_state();
    }

    /// Position (in all-files order) used to find the next/previous changed
    /// file from the current selection. Directories sit before their files.
    fn order_pos(&self) -> Option<(usize, bool)> {
        let sel = self.selected?;
        let order = self.tree.files_in_order();
        if self.tree.nodes[sel].is_dir {
            let first = order
                .iter()
                .position(|&f| self.tree.is_ancestor(sel, f))
                .unwrap_or(order.len());
            Some((first, true))
        } else {
            order.iter().position(|&f| f == sel).map(|p| (p, false))
        }
    }

    /// The next (`forward`) or previous changed file, wrapping around.
    fn neighbour_changed(&self, forward: bool) -> Option<NodeId> {
        let changed = self.changed_order();
        if changed.is_empty() {
            return None;
        }
        let order = self.tree.files_in_order();
        let idx_of = |id: NodeId| order.iter().position(|&f| f == id).unwrap_or(0);
        let Some((pos, is_dir)) = self.order_pos() else {
            return Some(if forward {
                changed[0]
            } else {
                *changed.last().unwrap()
            });
        };
        if forward {
            let start_inclusive = is_dir;
            changed
                .iter()
                .copied()
                .find(|&c| {
                    let i = idx_of(c);
                    if start_inclusive { i >= pos } else { i > pos }
                })
                .or(changed.first().copied())
        } else {
            changed
                .iter()
                .rev()
                .copied()
                .find(|&c| idx_of(c) < pos)
                .or(changed.last().copied())
        }
    }

    /// `n` / `N`.
    pub fn goto_changed_file(&mut self, forward: bool) {
        if let Some(id) = self.neighbour_changed(forward) {
            self.reveal(id);
        }
    }

    /// `]` / `▼`: scroll so the next hunk starts at the top; after the last
    /// hunk go to the next changed file, shown from the top. Never pages
    /// through a long file.
    pub fn next_change(&mut self) {
        self.ensure_view();
        if matches!(self.view.content, Content::File { .. }) {
            let cur = self.scroll_y;
            if let Some(&row) = self.view.hunk_rows.iter().find(|&&r| r > cur) {
                self.scroll_y = row;
                return;
            }
        }
        if let Some(id) = self.neighbour_changed(true) {
            self.reveal(id);
            self.scroll_y = 0;
        }
    }

    /// `[` / `▲`: the previous hunk; before the first one, the previous
    /// changed file at its last hunk.
    pub fn prev_change(&mut self) {
        self.ensure_view();
        if matches!(self.view.content, Content::File { .. }) {
            let cur = self.scroll_y;
            if let Some(&row) = self.view.hunk_rows.iter().rev().find(|&&r| r < cur) {
                self.scroll_y = row;
                return;
            }
        }
        if let Some(id) = self.neighbour_changed(false) {
            self.reveal(id);
            self.ensure_view();
            self.scroll_y = self.view.hunk_rows.last().copied().unwrap_or(0);
        }
    }

    /// Open a file from the directory view.
    pub fn open_dir_entry(&mut self, path: &str) {
        if let Some(id) = self.tree.get(path) {
            self.reveal(id);
            self.open_file();
        }
    }

    pub fn dir_entries(&self) -> Option<&[String]> {
        match &self.view.content {
            Content::Dir { entries, .. } => Some(entries),
            _ => None,
        }
    }

    pub fn save_state(&mut self) {
        if !self.opts.save_state {
            return;
        }
        if let Err(e) = self.state.save() {
            tracing::warn!("saving state: {e}");
        }
    }

    pub fn set_tree_width(&mut self, w: u16) {
        let w = clamp_tree_width(w, self.size.0);
        if w != self.tree_width {
            self.tree_width = w;
            self.needs_render = true;
            self.ensure_selection_visible();
        }
    }

    // ------------------------------------------------------------------
    // Mouse
    // ------------------------------------------------------------------

    pub fn on_mouse(&mut self, m: MouseEvent) {
        let (x, y) = (m.column, m.row);
        let hit = crate::ui::hit_at(self, x, y);
        match m.kind {
            MouseEventKind::Down(MouseButton::Right) => {
                self.needs_render = true;
                if self.help.is_some() || self.dialog.is_some() || self.prompt.is_some() {
                    return;
                }
                self.menu = None;
                match hit {
                    Some(Hit::TreeRow(id)) => {
                        self.focus = Focus::Tree;
                        self.select(id);
                        self.open_menu(id, x, y);
                    }
                    Some(Hit::TreeArea) => {
                        self.focus = Focus::Tree;
                        self.open_menu(crate::filetree::ROOT, x, y);
                    }
                    _ => {}
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                self.needs_render = true;
                self.link_hover = None;
                if self.help.is_some() {
                    self.help = None;
                    return;
                }
                if self.dialog.is_some() || self.prompt.is_some() {
                    return;
                }
                if self.theme_picker_click(x, y) {
                    return;
                }
                if self.icon_picker_click(x, y) {
                    return;
                }
                if self.menu_click(x, y) {
                    return;
                }
                if matches!(
                    hit,
                    Some(Hit::FilterToggle)
                        | Some(Hit::TermHeader)
                        | Some(Hit::TermArea)
                        | Some(Hit::FilesButton)
                        | Some(Hit::PrevChange)
                        | Some(Hit::NextChange)
                        | None
                ) {
                    // Clicking outside the diff pane leaves edit mode.
                    self.leave_edit_mode();
                }
                if self.mouse_down_popup(x, y, m.modifiers) {
                    return;
                }
                match hit {
                    Some(Hit::Scrollbar) => {
                        self.focus = Focus::Diff;
                        self.scrollbar_click(y);
                    }
                    Some(Hit::TermHeader) => {
                        self.leave_edit_mode();
                        self.dragging_term = true;
                    }
                    Some(Hit::TermArea) => {
                        self.leave_edit_mode();
                        if self.focus != Focus::Terminal {
                            self.focus_before_term = self.focus;
                        }
                        self.focus = Focus::Terminal;
                    }
                    Some(Hit::Divider) => self.dragging_divider = true,
                    Some(Hit::TreeRow(id)) => {
                        self.leave_edit_mode();
                        self.focus = Focus::Tree;
                        self.select(id);
                        if self.tree.nodes[id].is_dir {
                            let n = &mut self.tree.nodes[id];
                            n.expanded = !n.expanded;
                            self.refresh_visible();
                            self.ensure_selection_visible();
                        }
                    }
                    Some(Hit::FilterToggle) => self.toggle_filter(),
                    Some(Hit::ViewToggle) => self.toggle_view(),
                    Some(Hit::FilesButton) => self.toggle_tree(),
                    Some(Hit::PrevChange) => self.prev_change(),
                    Some(Hit::NextChange) => self.next_change(),
                    Some(Hit::DirEntry(p)) => {
                        self.leave_edit_mode();
                        self.open_dir_entry(&p)
                    }
                    Some(Hit::DiffArea) => self.click_diff(x, y, m.modifiers),
                    Some(Hit::TreeArea) => {
                        self.leave_edit_mode();
                        self.focus = Focus::Tree;
                    }
                    None => {}
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if self.dragging_scrollbar {
                    self.scrollbar_drag(y);
                } else if self.dragging_term {
                    self.drag_term(y);
                } else if self.dragging_divider {
                    self.set_tree_width(x);
                } else {
                    self.drag_diff(x, y);
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if self.dragging_scrollbar {
                    self.dragging_scrollbar = false;
                    self.needs_render = true;
                }
                if self.dragging_term {
                    self.end_term_drag();
                }
                if self.dragging_divider {
                    self.dragging_divider = false;
                    self.state.tree_width = Some(self.tree_width);
                    self.save_state();
                    self.needs_render = true;
                }
                self.mouse_up();
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let up = m.kind == MouseEventKind::ScrollUp;
                if self.theme_picker_wheel(up) {
                    return;
                }
                if self.icon_picker_wheel(up) {
                    return;
                }
                if self.scroll_popup(up) {
                    self.needs_render = true;
                    return;
                }
                if matches!(hit, Some(Hit::TermArea) | Some(Hit::TermHeader)) {
                    self.term_wheel(up);
                    return;
                }
                let horizontal = m.modifiers.contains(KeyModifiers::SHIFT);
                self.wheel(hit, up, horizontal);
            }
            MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight => {
                let up = m.kind == MouseEventKind::ScrollLeft;
                self.wheel(hit, up, true);
            }
            MouseEventKind::Moved => self.mouse_moved(x, y, m.modifiers),
            _ => {}
        }
    }

    fn wheel(&mut self, hit: Option<Hit>, up: bool, horizontal: bool) {
        let over_tree = matches!(hit, Some(Hit::TreeRow(_)) | Some(Hit::TreeArea));
        if over_tree && !horizontal {
            let h = self.tree_rows_height();
            let max = self.visible.len().saturating_sub(h);
            self.tree_scroll = if up {
                self.tree_scroll.saturating_sub(3)
            } else {
                (self.tree_scroll + 3).min(max)
            };
        } else if horizontal {
            self.scroll_x = if up {
                self.scroll_x.saturating_sub(4)
            } else {
                self.scroll_x + 4
            };
        } else {
            self.ensure_view();
            self.scroll_by(if up { -3 } else { 3 });
        }
        self.needs_render = true;
    }
}
