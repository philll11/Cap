//! Everything in Cap that can be decided without Windows: the document, the editing rules,
//! the picking rules of the capture overlay, shortcuts and settings.
#![forbid(unsafe_code)]

pub mod action;
pub mod document;
pub mod editor;
pub mod filename;
pub mod geometry;
pub mod history;
pub mod hit_test;
pub mod numbering;
pub mod picker;
pub mod settings;
pub mod shortcut;
pub mod style;
pub mod view;
