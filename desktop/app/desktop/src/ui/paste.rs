//! Window-level paste: Cmd+V / Ctrl+V anywhere on Home fills the paste field, or asks before
//! replacing a result. Focused text inputs and the paste field itself keep their own paste, so
//! nothing is pasted twice.

use std::path::{Path, PathBuf};

use cpui::{Keymap, Ui};

use super::{textpane, Command, Confide, Screen};

/// What a paste inserts: the text, and whether the caret goes to the end after it. The "Paste
/// from clipboard" link keeps the caret where it was; a window-level paste puts it at the end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paste {
    pub text: String,
    pub at_end: bool,
}

impl Paste {
    /// Text for the editor to insert at the caret.
    pub fn at_caret(text: String) -> Paste {
        Paste { text, at_end: false }
    }
}

/// The window keymap: one binding, so paste reaches the app wherever focus is.
pub fn keymap() -> Keymap {
    Keymap::new().bind("mod-v", Command::Paste).bind("mod-z", Command::UndoMarker)
}

/// The file types the engine can convert, matching the file dialog's filter and the backend.
const SUPPORTED: &[&str] = &["docx", "pdf", "rtf", "txt", "md", "markdown"];

/// Handles the window-level Paste command. Called before the screen is built, so a paste into the
/// field lands the same frame. The focused widget claims Cmd+V first, so this runs only when no
/// text input is focused.
pub fn handle(app: &mut Confide, ui: &mut Ui<'_>) {
    if app.screen != Screen::Home || app.converting.is_some() {
        return;
    }
    if !ui.action(Command::Paste) {
        return;
    }
    let Some(text) = app.clipboard_for_test.take().or_else(|| ui.clipboard_text()) else {
        return;
    };
    if app.reply.editing {
        app.reply.pending = Some(Paste { text, at_end: true });
        app.reply.shown = false;
        return;
    }
    // A Finder copy of a document loads it exactly like a drop, instead of pasting its path.
    if let Some(path) = first_supported_file(&text) {
        app.load_file(path);
        textpane::clear_selection(ui, "original-pane");
        textpane::clear_selection(ui, "safe-pane");
        return;
    }
    if app.has_result() {
        // A result is on screen: never replace it silently.
        app.pending_replace = Some(text);
        ui.open_dialog("paste-replace");
    } else {
        app.view_result = false;
        app.pending_paste = Some(Paste { text, at_end: true });
        app.focus_paste_field = true;
    }
}

/// Replaces the result with `text` and returns to the editable paste area, caret at the end.
pub(super) fn confirm_replace(app: &mut Confide) {
    let Some(text) = app.pending_replace.take() else {
        return;
    };
    app.reply.reset();
    app.save_digest = None;
    app.original.clear();
    app.engine_spans.clear();
    app.choices.clear();
    app.manual.clear();
    app.output_markers.clear();
    app.reveal_source = false;
    app.file_name = None;
    app.convert_error = None;
    app.pending_file_name = None;
    app.conversion_incomplete = false;
    app.mask_adds_to_list = false;
    app.scan = super::Scan::default();
    app.scan_done = false;
    app.selection = 0..0;
    app.selection_at = None;
    app.selected_text.clear();
    app.mask_menu_open = false;
    app.view_result = false;
    app.pending_paste = Some(Paste { text, at_end: true });
    app.focus_paste_field = true;
}

/// The first existing supported file named in `text`: one path or `file://` URL per line, as a
/// Finder or Explorer copy leaves them. `None` for ordinary text.
pub fn first_supported_file(text: &str) -> Option<PathBuf> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some(path) = line_to_path(line) else {
            continue;
        };
        if supported_extension(&path) && path.is_file() {
            return Some(path);
        }
    }
    None
}

/// A line as a local path, from a plain absolute path or a `file://` URL.
fn line_to_path(line: &str) -> Option<PathBuf> {
    let raw = if let Some(rest) = line.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        // A host other than localhost names a network share, not a local file.
        if !rest.starts_with('/') {
            return None;
        }
        percent_decode(rest)
    } else if Path::new(line).is_absolute() {
        line.to_string()
    } else {
        return None;
    };
    Some(PathBuf::from(raw))
}

fn supported_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| SUPPORTED.iter().any(|known| known.eq_ignore_ascii_case(ext)))
}

/// Decodes `%XX` escapes, as `file://` URLs spell spaces and non-ASCII names.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                out.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_is_not_a_file() {
        assert!(first_supported_file("Anna met Boris in Rome.").is_none());
        assert!(first_supported_file("").is_none());
    }

    #[test]
    fn absolute_paths_of_supported_files_are_recognized() {
        let path = std::env::temp_dir().join("confide-paste-test.txt");
        std::fs::write(&path, "x").unwrap();
        let line = path.to_string_lossy().to_string();
        assert_eq!(first_supported_file(&line), Some(path.clone()));
        let url = format!("file://{}", line.replace(' ', "%20"));
        assert_eq!(first_supported_file(&url), Some(path.clone()));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn unsupported_or_missing_files_are_ignored() {
        assert!(first_supported_file("/does/not/exist/report.pdf").is_none());
        let path = std::env::temp_dir().join("confide-paste-test.bin");
        std::fs::write(&path, "x").unwrap();
        let line = path.to_string_lossy().to_string();
        assert!(first_supported_file(&line).is_none());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn percent_decoding_and_hex() {
        assert_eq!(percent_decode("/a%20b/%D0%9C"), "/a b/М");
        assert_eq!(percent_decode("no escapes"), "no escapes");
        assert_eq!(hex(b'F'), Some(15));
        assert_eq!(hex(b'g'), None);
    }
}
