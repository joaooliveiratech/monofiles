use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::tempdir;

use monofiles::adapters::config::TomlConfigStore;
use monofiles::adapters::fs::LocalFsAdapter;
use monofiles::adapters::tui::modals::HELP_ROWS;
use monofiles::adapters::tui::state::{AppState, InputKind, Modal, PendingMutation, VERSION};
use monofiles::adapters::tui::theme::THEMES;
use monofiles::adapters::tui::update::{SideEffect, handle_key, handle_mouse_at};
use monofiles::adapters::tui::view;
use monofiles::domain::config::AppConfig;
use monofiles::domain::entry::{
    Clipboard, ClipboardMode, EntryKind, FileEntry, PreviewContent, PreviewLine, SortField,
    SortOrder,
};
use monofiles::domain::ports::ConfigPort;
use monofiles::usecase::manager::{FileManagerService, validate_single_name};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

fn sample_entry(name: &str, path: PathBuf, kind: EntryKind, size: u64) -> FileEntry {
    FileEntry {
        name: name.to_string(),
        path,
        kind,
        size,
        modified: None,
        is_hidden: name.starts_with('.'),
        is_executable: false,
        is_symlink: false,
        symlink_target: None,
        permissions_mode: Some(0o644),
        extension: name.rsplit_once('.').map(|(_, e)| e.to_string()),
    }
}

#[test]
fn validates_filenames_strictly() {
    assert!(validate_single_name("notes.md").is_ok());
    assert!(validate_single_name(".env").is_ok());
    assert!(validate_single_name("").is_err());
    assert!(validate_single_name(".").is_err());
    assert!(validate_single_name("..").is_err());
    assert!(validate_single_name("../escape").is_err());
    assert!(validate_single_name("nested/path").is_err());
    assert!(validate_single_name("win\\path").is_err());
    assert!(validate_single_name("bad\0name").is_err());
}

#[test]
fn filesystem_crud_preview_and_search() {
    let dir = tempdir().expect("tempdir");
    let root = dir.path();

    let fs_adapter = Arc::new(LocalFsAdapter::new());
    let svc = FileManagerService::new(fs_adapter);

    let created_file = svc.create_entry(root, "hello.rs").expect("create file");
    let created_dir = svc.create_entry(root, "subdir/").expect("create dir");
    assert!(created_file.is_file());
    assert!(created_dir.is_dir());

    fs::write(&created_file, "fn main() {\n    println!(\"hi\");\n}\n").expect("write");
    fs::write(root.join(".secret"), "hidden").expect("write hidden");
    fs::write(root.join("blob.bin"), [0u8, 1, 2, 3, 0, 255]).expect("write bin");
    fs::write(created_dir.join("nested_target.txt"), "found").expect("write nested");

    let visible = svc
        .list_sorted(root, false, SortOrder::default())
        .expect("list visible");
    assert_eq!(visible[0].name, "subdir");
    assert!(!visible.iter().any(|e| e.name == ".secret"));

    let all = svc
        .list_sorted(root, true, SortOrder::default())
        .expect("list all");
    assert!(all.iter().any(|e| e.name == ".secret"));

    let preview = svc
        .load_preview(&created_file, 50, false, SortOrder::default())
        .expect("preview rs");
    match preview {
        PreviewContent::Text {
            lines, language, ..
        } => {
            assert_eq!(lines.len(), 3);
            assert!(language.to_lowercase().contains("rust"));
        }
        other => panic!("expected text preview, got {other:?}"),
    }

    let bin_preview = svc
        .load_preview(&root.join("blob.bin"), 50, false, SortOrder::default())
        .expect("preview bin");
    assert!(matches!(
        bin_preview,
        PreviewContent::Binary { size: 6, .. }
    ));

    let dir_preview = svc
        .load_preview(&created_dir, 50, false, SortOrder::default())
        .expect("preview dir");
    match dir_preview {
        PreviewContent::Directory(entries) => assert_eq!(entries.len(), 1),
        other => panic!("expected dir preview, got {other:?}"),
    }

    let renamed = svc.rename_entry(&created_file, "main.rs").expect("rename");
    assert!(renamed.exists());
    assert!(!created_file.exists());

    let clip = Clipboard {
        mode: ClipboardMode::Copy,
        paths: vec![renamed.clone()],
    };
    let copied = svc.paste_entries(&clip, root).expect("paste copy");
    assert_eq!(copied, 1);
    assert!(root.join("main_copy.rs").exists());

    let self_copy = Clipboard {
        mode: ClipboardMode::Copy,
        paths: vec![created_dir.clone()],
    };
    assert!(svc.paste_entries(&self_copy, &created_dir).is_err());

    let hits = svc
        .search_recursive(root, "nested_target", false, 50)
        .expect("search");
    assert_eq!(hits.len(), 1);
    assert!(hits[0].rel_path.contains("nested_target.txt"));

    let deleted = svc
        .delete_permanent_entries(&[root.join("main_copy.rs")])
        .expect("delete");
    assert_eq!(deleted, 1);
    assert!(!root.join("main_copy.rs").exists());
}

#[test]
fn config_persists_with_0600_permissions() {
    let dir = tempdir().expect("tempdir");
    let cfg_path = dir.path().join("monofiles").join("config.toml");
    let store = TomlConfigStore::new(cfg_path.clone());

    let cfg = AppConfig {
        theme: "Dracula".to_string(),
        show_hidden: true,
        sort_field: SortField::Size,
        sort_reverse: true,
        dirs_first: true,
        editor: Some("nvim".to_string()),
    };
    store.save(&cfg).expect("save config");

    let loaded = store.load().expect("load config");
    assert_eq!(loaded, cfg);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&cfg_path).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "config file must have 0600 permissions");
    }
}

#[test]
fn all_mutating_actions_require_confirmation_modal() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    state.tab_mut().all_entries = vec![sample_entry(
        "notes.txt",
        cwd.join("notes.txt"),
        EntryKind::File,
        42,
    )];
    state.tab_mut().apply_filter(None);

    let effects = handle_key(&mut state, key(KeyCode::Char('d')));
    assert!(effects.is_empty());
    assert!(matches!(
        state.modal,
        Modal::Confirm(PendingMutation::Trash { .. })
    ));

    let effects = handle_key(&mut state, key(KeyCode::Esc));
    assert!(effects.is_empty());
    assert!(matches!(state.modal, Modal::None));

    let effects = handle_key(&mut state, key(KeyCode::Char('D')));
    assert!(effects.is_empty());
    assert!(matches!(
        state.modal,
        Modal::Confirm(PendingMutation::DeletePermanent { .. })
    ));
    let effects = handle_key(&mut state, key(KeyCode::Enter));
    assert!(matches!(
        effects.as_slice(),
        [SideEffect::ExecuteMutation(
            PendingMutation::DeletePermanent { .. }
        )]
    ));

    let _ = handle_key(&mut state, key(KeyCode::Char('a')));
    assert!(matches!(
        state.modal,
        Modal::Input {
            kind: InputKind::Create,
            ..
        }
    ));
    let _ = handle_key(&mut state, key(KeyCode::Char('x')));
    let effects = handle_key(&mut state, key(KeyCode::Enter));
    assert!(effects.is_empty());
    assert!(matches!(
        state.modal,
        Modal::Confirm(PendingMutation::Create { .. })
    ));
    let _ = handle_key(&mut state, key(KeyCode::Char('n')));
    assert!(matches!(state.modal, Modal::None));

    let _ = handle_key(&mut state, key(KeyCode::Char('y')));
    let effects = handle_key(&mut state, key(KeyCode::Char('p')));
    assert!(effects.is_empty());
    assert!(matches!(
        state.modal,
        Modal::Confirm(PendingMutation::Paste { .. })
    ));
}

#[test]
fn tabs_and_responsive_layouts_render_cleanly_with_help_and_version() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    state.tab_mut().all_entries = vec![
        sample_entry("src", cwd.join("src"), EntryKind::Directory, 0),
        sample_entry("Cargo.toml", cwd.join("Cargo.toml"), EntryKind::File, 512),
    ];
    state.tab_mut().apply_filter(None);
    state.tab_mut().preview = PreviewContent::Text {
        lines: vec![monofiles::domain::entry::PreviewLine {
            spans: vec![monofiles::domain::entry::PreviewSpan {
                text: "fn main() {}".to_string(),
                fg: Some((255, 255, 255)),
                bold: true,
                italic: false,
            }],
        }],
        truncated: false,
        total_lines: 1,
        language: "Rust".to_string(),
    };

    let _ = handle_key(&mut state, key(KeyCode::Char('t')));
    assert_eq!(state.tabs.len(), 2);
    assert_eq!(state.active_tab, 1);
    let _ = handle_key(&mut state, key(KeyCode::Char('1')));
    assert_eq!(state.active_tab, 0);
    let _ = handle_key(&mut state, ctrl('w'));
    assert_eq!(state.tabs.len(), 1);

    for (w, h) in [(120, 32), (80, 24), (48, 18)] {
        let backend = TestBackend::new(w, h);
        let mut terminal = Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|f| view::render(f, &state))
            .expect("render frame");

        let buf = terminal.backend().buffer();
        let footer_row: String = (0..w).map(|x| buf[(x, h - 1)].symbol()).collect();
        assert!(
            footer_row.contains('?'),
            "footer must show '?' help shortcut at {w}x{h}: {footer_row}"
        );
        assert!(
            footer_row.contains(VERSION),
            "footer must show version {VERSION} at {w}x{h}: {footer_row}"
        );
    }
}

#[test]
fn mouse_scroll_moves_strictly_one_item_and_preview_separately() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    state.tab_mut().all_entries = vec![
        sample_entry("a.md", cwd.join("a.md"), EntryKind::File, 10),
        sample_entry("b.md", cwd.join("b.md"), EntryKind::File, 20),
        sample_entry("c.md", cwd.join("c.md"), EntryKind::File, 30),
        sample_entry("d.md", cwd.join("d.md"), EntryKind::File, 40),
    ];
    state.tab_mut().apply_filter(None);
    assert_eq!(state.tab().cursor, 0);

    let scroll_down_files = MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 35,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    let scroll_up_files = MouseEvent {
        kind: MouseEventKind::ScrollUp,
        column: 35,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };

    let t0 = Instant::now();
    let _ = handle_mouse_at(&mut state, scroll_down_files, 120, t0);
    let _ = handle_mouse_at(
        &mut state,
        scroll_down_files,
        120,
        t0 + Duration::from_millis(5),
    );
    assert_eq!(
        state.tab().cursor,
        1,
        "burst scroll down must coalesce to 1 item"
    );

    let t1 = t0 + Duration::from_millis(80);
    let _ = handle_mouse_at(&mut state, scroll_down_files, 120, t1);
    assert_eq!(state.tab().cursor, 2, "next scroll notch advances 1 item");

    let _ = handle_mouse_at(
        &mut state,
        scroll_up_files,
        120,
        t1 + Duration::from_millis(5),
    );
    assert_eq!(state.tab().cursor, 1, "scroll up must move back by 1 item");

    state.tab_mut().preview = PreviewContent::Text {
        lines: vec![
            PreviewLine::plain("line 1"),
            PreviewLine::plain("line 2"),
            PreviewLine::plain("line 3"),
        ],
        truncated: false,
        total_lines: 3,
        language: "Plain Text".to_string(),
    };

    let scroll_down_preview = MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 95,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    let _ = handle_mouse_at(
        &mut state,
        scroll_down_preview,
        120,
        t1 + Duration::from_millis(90),
    );
    assert_eq!(state.tab().cursor, 1);
    assert_eq!(state.tab().preview_scroll, 1);

    let _ = handle_key(&mut state, key(KeyCode::Char('J')));
    assert_eq!(state.tab().preview_scroll, 2);
}

#[test]
fn help_scroll_is_clamped() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd, AppConfig::default());
    let _ = handle_key(&mut state, key(KeyCode::Char('?')));
    for _ in 0..(HELP_ROWS.len() + 10) {
        let _ = handle_key(&mut state, key(KeyCode::Char('j')));
    }
    match state.modal {
        Modal::Help { scroll } => assert_eq!(scroll, HELP_ROWS.len() - 1),
        other => panic!("expected Help modal, got {other:?}"),
    }
}

#[test]
fn truncate_respects_unicode_display_width() {
    assert_eq!(view::truncate("hello", 5), "hello");
    assert_eq!(view::truncate("hello world", 6), "hello…");
    assert_eq!(view::truncate("日本語ファイル", 5), "日本…");
}

#[test]
fn status_notice_auto_expires() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd, AppConfig::default());
    state.set_info("Theme switched to Tokyo Night");
    assert!(state.notice.is_some());

    let now = Instant::now();
    state.clear_expired_notice(now + Duration::from_secs(1));
    assert!(state.notice.is_some());

    state.clear_expired_notice(now + Duration::from_secs(4));
    assert!(state.notice.is_none(), "info notice should auto-expire");
}

#[test]
fn theme_picker_has_14_themes_and_esc_reverts_preview() {
    assert_eq!(THEMES.len(), 14);
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd, AppConfig::default());
    assert_eq!(state.theme.name, "Tokyo Night");

    let _ = handle_key(&mut state, key(KeyCode::Char('T')));
    let _ = handle_key(&mut state, key(KeyCode::Char('j')));
    assert_ne!(state.theme.name, "Tokyo Night");

    let _ = handle_key(&mut state, key(KeyCode::Esc));
    assert_eq!(state.theme.name, "Tokyo Night");
}
