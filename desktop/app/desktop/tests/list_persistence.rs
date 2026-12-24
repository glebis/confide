//! Run in a separate process with an invalid parent so no OS keychain call is possible.
use confide::{settings::Settings, store::ListEntry, ui::Confide};

#[test]
fn failed_list_edits_never_become_active() {
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("not-a-directory");
    std::fs::write(&blocked, b"blocked").unwrap();
    std::env::set_var("CONFIDE_HOME", blocked);
    confide::i18n::install("en-US");
    let mut app = Confide::for_test(Settings::default());
    app.list.upsert(ListEntry::always("Existing"));
    let saved = app.list.clone();
    app.list_input = "Larkhaven".into();
    app.list_replacement = "the coast".into();
    app.add_list_entry();
    assert_eq!(app.list, saved);
    assert_eq!(app.list_input, "Larkhaven");
    assert_eq!(app.list_replacement, "the coast");
    assert_eq!(app.list_error.as_deref(), Some("list-add-error"));
    app.list_input = "Existing".into();
    app.add_list_entry();
    assert_eq!(app.list, saved);
    app.remove_list_entry(0);
    assert_eq!(app.list, saved);
    assert_eq!(app.list_error.as_deref(), Some("list-write-error"));
    app.original = "Mira visited.".into();
    app.selection = 0..4;
    app.mask_adds_to_list = true;
    app.mask_selection("PERSON");
    assert_eq!(app.list, saved);
    assert!(!app.manual.is_empty());
    assert!(app.toast.is_some());
}
