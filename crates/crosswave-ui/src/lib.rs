//! Small Windows 11 style controls for Crosswave's windows and menus.
//!
//! Everything is drawn by this crate with Direct2D in software, into memory. That keeps the windows light: there is no
//! second graphics device, no framework to install, and nothing stays in memory once a window is closed. Sizes, colours
//! and timings follow Microsoft's published WinUI styles; see
//! `docs/adr/0008-own-controls-drawn-with-direct2d.md`.
#![cfg(windows)]

mod access;
mod canvas;
mod draw;
mod edit;
pub mod files;
#[cfg(test)]
mod gallery;
pub mod glyph;
mod menu;
mod motion;
mod node;
mod overlay;
mod picker;
mod theme;
mod window;

pub use canvas::{Align, Rect, Style};
pub use menu::{Item, MenuAnchor, show as show_menu};
pub use node::{Event, Id, Kind, Look, Node, Tone, Track, Ui, View};
pub use overlay::Overlay;
pub use theme::{Color, Mode, Theme, system_dark};
pub use window::{CLASS, Options, Window, copy, run};
