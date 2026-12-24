//! Copying document text without leaving more traces than the paste needs.
//!
//! Text goes to the clipboard marked private: clipboard history tools that follow the common
//! convention skip it, and it stays on this computer instead of syncing to the user's other
//! devices (Universal Clipboard on macOS, cloud clipboard on Windows). Other programs can still
//! read the clipboard until something else is copied.

use std::sync::atomic::{AtomicBool, Ordering};

use cpui::Ui;

static SYSTEM: AtomicBool = AtomicBool::new(false);

/// Lets copies go straight to the system clipboard. Only the binary calls this: offscreen tests
/// read copies from the frame output and must not touch the clipboard of whoever runs them.
pub fn use_system() {
    SYSTEM.store(true, Ordering::Relaxed);
}

/// Copies document text, marked private. Returns whether the text was copied.
pub fn copy_private(ui: &mut Ui<'_>, text: &str) -> bool {
    if SYSTEM.load(Ordering::Relaxed) && cfg!(any(target_os = "macos", target_os = "windows")) {
        return write(text);
    }
    ui.copy_text(text);
    true
}

#[cfg(target_os = "macos")]
fn write(text: &str) -> bool {
    use objc2_app_kit::NSPasteboard;

    write_to(&NSPasteboard::generalPasteboard(), text)
}

#[cfg(target_os = "macos")]
fn write_to(board: &objc2_app_kit::NSPasteboard, text: &str) -> bool {
    use objc2_app_kit::{NSPasteboardContentsOptions, NSPasteboardTypeString};
    use objc2_foundation::{ns_string, NSString};

    board.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
    // The marker goes first so a history tool never sees the text without it. See nspasteboard.org.
    let marked = board.setString_forType(ns_string!(""), ns_string!("org.nspasteboard.ConcealedType"));
    // SAFETY: a constant string exported by AppKit.
    let plain = unsafe { NSPasteboardTypeString };
    marked && board.setString_forType(&NSString::from_str(text), plain)
}

#[cfg(target_os = "windows")]
fn write(text: &str) -> bool {
    use arboard::{Clipboard, SetExtWindows};

    Clipboard::new()
        .and_then(|mut board| {
            board
                .set()
                .exclude_from_monitoring()
                .exclude_from_cloud()
                .exclude_from_history()
                .text(text)
        })
        .is_ok()
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn write(_text: &str) -> bool {
    false
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::ns_string;

    #[test]
    fn copies_are_marked_concealed() {
        // A separate pasteboard: never the clipboard of whoever runs the tests.
        let board = NSPasteboard::pasteboardWithUniqueName();
        assert!(super::write_to(&board, "Synthetic текст"));
        // SAFETY: a constant string exported by AppKit.
        let plain = unsafe { NSPasteboardTypeString };
        assert_eq!(board.stringForType(plain).unwrap().to_string(), "Synthetic текст");
        assert!(board.stringForType(ns_string!("org.nspasteboard.ConcealedType")).is_some());
        board.clearContents();
    }
}
