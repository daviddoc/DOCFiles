//! Donde no se puede sustituir el cuadro de los demas programas.

use std::path::{Path, PathBuf};

use egui::{self, Key, Modifiers, Rect};

use crate::app::App;
use crate::config::Action;

pub fn blocked(_: Action) -> bool {
    false
}

impl App {
    pub fn picking(&self) -> bool {
        false
    }
    pub fn pick_hides(&self, _: &str) -> bool {
        false
    }
    pub fn pick_local(&self) -> bool {
        false
    }
    pub fn pick_tabs(&self) -> (&'static str, &[(String, PathBuf, bool)]) {
        ("", &[])
    }
    pub fn pick_height(&self) -> f32 {
        0.0
    }
    pub fn pick_events(&mut self, _: &mut egui::RawInput) -> bool {
        false
    }
    pub fn pick_key(&mut self, _: Modifiers, _: Key) -> bool {
        false
    }
    pub fn pick_file(&mut self, _: PathBuf) {}
    pub fn pick_got(&mut self, _: &Path, _: &Path) -> bool {
        false
    }
    pub fn pick_end(&mut self) {}
    pub fn pick_panel(&mut self, _: &mut egui::Ui, _: Rect, _: bool) {}
}
