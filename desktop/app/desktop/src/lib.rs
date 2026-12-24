//! CONFIDE desktop: the library behind the `confide` binary.
//!
//! The binary in `main.rs` is a thin wrapper; everything is here so integration tests can drive
//! the app offscreen without a window or the Python engine.

pub mod clipboard;
pub mod engine;
pub mod i18n;
pub mod mask;
pub mod settings;
pub mod store;
pub mod ui;
