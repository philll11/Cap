//! Uses the real program the way a person does: with keys, the pointer, the screen and the clipboard.
//!
//! The tests take over the desktop and overwrite the clipboard, so they only run when asked for:
//! `cargo test --package cap --test desktop -- --ignored`

mod capture;
mod driver;
mod editor;
mod lifecycle;
mod settings;
