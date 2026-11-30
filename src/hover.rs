//! Hover and go to definition (milestone 7).

use crossterm::event::KeyEvent;
use ratatui::buffer::Buffer as TBuf;
use ratatui::layout::Rect;
use serde_json::Value;

use crate::app::App;
use crate::completion::Timer;

#[derive(Debug, Clone)]
pub struct Hover {}

#[derive(Debug, Clone)]
pub struct Picker {}

#[derive(Debug, Clone)]
pub struct Jump {}

impl App {
    pub fn close_hover(&mut self) {
        self.hover = None;
    }
    pub fn request_hover(&mut self, _mouse: bool) {}
    pub fn on_hover_response(&mut self, _path: String, _g: u64, _r: Value) {}
    pub fn on_definition_response(&mut self, _path: String, _g: u64, _r: Value) {}
    pub fn render_hover(&mut self, _buf: &mut TBuf, _area: Rect) {}
    pub fn render_picker(&mut self, _buf: &mut TBuf, _area: Rect) {}
    pub fn on_hover_key(&mut self, _k: KeyEvent) -> bool {
        false
    }
    pub fn scroll_hover(&mut self, _up: bool) -> bool {
        false
    }
    pub fn on_timer_hover(&mut self, _t: Timer) {}
    pub fn on_edit_key_nav(&mut self, _k: KeyEvent) -> bool {
        false
    }
    pub fn goto_definition(&mut self) {}
    pub fn mouse_moved(&mut self, _x: u16, _y: u16) {}
}
