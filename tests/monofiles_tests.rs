use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::tempdir;

use monofiles::adapters::config::TomlConfigStore;
use monofiles::adapters::fs::{
    LocalFsAdapter, calc_dir_size, inspect_entry_details, parse_bulk_rename_lines,
    parse_git_porcelain, search_content, split_command_args,
};
use monofiles::adapters::tui::event::AppEvent;
use monofiles::adapters::tui::markdown::render_markdown;
use monofiles::adapters::tui::modals::HELP_ROWS;
use monofiles::adapters::tui::state::{AppState, InputKind, Modal, PendingMutation, VERSION};
use monofiles::adapters::tui::theme::{THEMES, theme_by_name};
use monofiles::adapters::tui::update::{
    SideEffect, handle_app_event, handle_key, handle_mouse_at, handle_paste, navigate_to,
};
use monofiles::adapters::tui::view;
use monofiles::domain::config::{AppConfig, Bookmark, IconStyle};
use monofiles::domain::entry::{
    Clipboard, ClipboardMode, ConflictPolicy, EntryKind, FileEntry, GitFileStatus, PreviewContent,
    PreviewLine, SortField, SortOrder,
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
        mouse: false,
        icons: IconStyle::Nerd,
        bookmarks: vec![Bookmark {
            name: "dev".to_string(),
            path: PathBuf::from("/tmp/dev"),
        }],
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

#[test]
fn auto_refresh_adds_new_file_preserves_cursor_and_prunes_deleted_selection() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    let tab_id = state.tab().id;
    let req_id = state.dir_req_id;

    let b = sample_entry("b.txt", cwd.join("b.txt"), EntryKind::File, 20);
    let c = sample_entry("c.txt", cwd.join("c.txt"), EntryKind::File, 30);
    state.tab_mut().all_entries = vec![b.clone(), c.clone()];
    state.tab_mut().apply_filter(None);
    state.tab_mut().cursor = 0;
    state.tab_mut().preview_target = Some(b.path.clone());
    state.tab_mut().selected.insert(b.path.clone());
    state.tab_mut().selected.insert(c.path.clone());

    let a = sample_entry("a.txt", cwd.join("a.txt"), EntryKind::File, 10);
    let effects = handle_app_event(
        &mut state,
        AppEvent::AutoRefreshFinished {
            tab_id,
            req_id,
            path: cwd.clone(),
            dir_entries: Some(vec![a.clone(), b.clone()]),
            parent_path: None,
            parent_entries: None,
            preview_target: Some(b.path.clone()),
            preview_content: Some(PreviewContent::Text {
                lines: vec![PreviewLine::plain("updated content")],
                truncated: false,
                total_lines: 1,
                language: "Plain Text".to_string(),
            }),
            cwd_stamp: None,
            parent_stamp: None,
            preview_stamp: None,
        },
    );

    assert!(effects.is_empty());
    assert_eq!(state.tab().visible_entries.len(), 2);
    assert_eq!(state.tab().visible_entries[0].name, "a.txt");
    assert_eq!(
        state.tab().current_entry().map(|e| e.name.as_str()),
        Some("b.txt"),
        "cursor must stay pinned to b.txt even when a.txt is inserted above it"
    );
    assert!(state.tab().selected.contains(&b.path));
    assert!(
        !state.tab().selected.contains(&c.path),
        "deleted file must be pruned from selection"
    );
    assert!(matches!(
        state.tab().preview,
        PreviewContent::Text { total_lines: 1, .. }
    ));

    // Stale req_id must be ignored
    let _ = state.next_dir_req();
    let _ = handle_app_event(
        &mut state,
        AppEvent::AutoRefreshFinished {
            tab_id,
            req_id,
            path: cwd,
            dir_entries: Some(Vec::new()),
            parent_path: None,
            parent_entries: None,
            preview_target: None,
            preview_content: None,
            cwd_stamp: None,
            parent_stamp: None,
            preview_stamp: None,
        },
    );
    assert_eq!(
        state.tab().visible_entries.len(),
        2,
        "stale auto-refresh events must be ignored"
    );
}

#[test]
fn auto_refresh_loads_preview_when_empty_dir_receives_first_file() {
    let cwd = PathBuf::from("/tmp/empty");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    let tab_id = state.tab().id;
    let req_id = state.dir_req_id;
    state.tab_mut().loading_dir = false;

    let new_file = sample_entry("fresh.md", cwd.join("fresh.md"), EntryKind::File, 12);
    let effects = handle_app_event(
        &mut state,
        AppEvent::AutoRefreshFinished {
            tab_id,
            req_id,
            path: cwd,
            dir_entries: Some(vec![new_file.clone()]),
            parent_path: None,
            parent_entries: None,
            preview_target: None,
            preview_content: None,
            cwd_stamp: None,
            parent_stamp: None,
            preview_stamp: None,
        },
    );

    assert_eq!(state.tab().visible_entries.len(), 1);
    assert_eq!(
        state.tab().current_entry().map(|e| e.name.as_str()),
        Some("fresh.md")
    );
    assert!(matches!(
        effects.as_slice(),
        [SideEffect::LoadPreview { target, .. }] if target == &new_file.path
    ));
}

#[test]
fn path_stamp_detects_new_file_in_directory() {
    let dir = tempdir().expect("tempdir");
    let fs_adapter = Arc::new(LocalFsAdapter::new());
    let svc = FileManagerService::new(fs_adapter);

    let before = svc.path_stamp(dir.path()).expect("stamp before");
    std::thread::sleep(Duration::from_millis(20));
    fs::write(dir.path().join("arrived.txt"), "hello").expect("write file");
    let after = svc.path_stamp(dir.path()).expect("stamp after");

    assert_ne!(
        before, after,
        "directory stamp should change when a new file is created"
    );
}

#[test]
fn dark_themes_use_transparent_canvas_and_footer_while_light_themes_paint_bg() {
    use ratatui::style::Color;

    let dark = theme_by_name("Tokyo Night");
    assert_eq!(dark.canvas_bg(), Color::Reset);
    assert_eq!(dark.bar_bg(), Color::Reset);
    assert_ne!(dark.modal_bg(), Color::Reset);

    let light = theme_by_name("Catppuccin Latte");
    assert_eq!(light.canvas_bg(), light.bg);
    assert_eq!(light.bar_bg(), light.surface);

    // Verify rendered dark frame does not paint opaque background on footer cells
    let cwd = PathBuf::from("/tmp/demo");
    let state = AppState::new(cwd, AppConfig::default());
    let backend = TestBackend::new(100, 24);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|f| view::render(f, &state))
        .expect("render dark frame");
    let buf = terminal.backend().buffer();
    assert_eq!(
        buf[(0, 23)].bg,
        Color::Reset,
        "dark theme footer must inherit terminal background"
    );
}

#[test]
fn markdown_renderer_formats_headings_inline_tasks_tables_callouts_and_fences() {
    let theme = theme_by_name("Tokyo Night");
    let md_lines: Vec<PreviewLine> = [
        "# Main Title",
        "",
        "Paragraph with **bold**, *italic*, `code`, ~~old~~, and [Mono](https://example.com).",
        "",
        "- [x] Done task",
        "- [ ] Open task",
        "- Bullet item",
        "",
        "> [!NOTE]",
        "> Important callout text",
        "",
        "| Name | Role |",
        "| --- | ---: |",
        "| Alice | Dev |",
        "",
        "```rust",
        "fn main() {}",
        "```",
    ]
    .into_iter()
    .map(PreviewLine::plain)
    .collect();

    let rendered = render_markdown(&md_lines, 60, theme);
    let text: String = rendered
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");

    assert!(text.contains("Main Title"));
    assert!(
        !text.contains("# Main Title"),
        "heading hashes should be stripped"
    );
    assert!(text.contains("━"), "H1 should render underline bar");
    assert!(text.contains("bold"));
    assert!(
        !text.contains("**bold**"),
        "bold markers should be stripped"
    );
    assert!(text.contains("✓ Done task"));
    assert!(text.contains("☐ Open task"));
    assert!(text.contains("• Bullet item"));
    assert!(text.contains("Note"));
    assert!(text.contains("Important callout text"));
    assert!(text.contains("┌"));
    assert!(text.contains("Alice"));
    assert!(text.contains("╭─ rust"));
    assert!(text.contains("fn main() {}"));
    assert!(text.contains("╰─"));
}

#[test]
fn markdown_toggle_switches_between_rendered_and_raw_preview() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd, AppConfig::default());
    state.tab_mut().preview = PreviewContent::Text {
        lines: vec![
            PreviewLine::plain("# Hello"),
            PreviewLine::plain("Some **bold** text"),
        ],
        truncated: false,
        total_lines: 2,
        language: "Markdown".to_string(),
    };

    assert!(!state.markdown_raw);

    let backend = TestBackend::new(120, 24);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|f| view::render(f, &state))
        .expect("render md");
    let rendered_buf: String = (0..24)
        .flat_map(|y| (0..120).map(move |x| (x, y)))
        .map(|(x, y)| terminal.backend().buffer()[(x, y)].symbol().to_string())
        .collect();
    assert!(rendered_buf.contains("[md]"));
    assert!(!rendered_buf.contains("**bold**"));

    let _ = handle_key(&mut state, key(KeyCode::Char('m')));
    assert!(state.markdown_raw);

    terminal
        .draw(|f| view::render(f, &state))
        .expect("render raw md");
    let raw_buf: String = (0..24)
        .flat_map(|y| (0..120).map(move |x| (x, y)))
        .map(|(x, y)| terminal.backend().buffer()[(x, y)].symbol().to_string())
        .collect();
    assert!(raw_buf.contains("[raw]"));
    assert!(raw_buf.contains("**bold**"));
}

#[test]
fn case_only_rename_succeeds_on_same_filesystem_entry() {
    let dir = tempdir().expect("tempdir");
    let file = dir.path().join("readme.md");
    fs::write(&file, "hello").expect("write");
    let svc = FileManagerService::new(Arc::new(LocalFsAdapter::new()));

    let renamed = svc
        .rename_entry(&file, "README.md")
        .expect("case-only rename should succeed");
    assert_eq!(
        renamed.file_name().and_then(|n| n.to_str()),
        Some("README.md")
    );
    assert!(renamed.exists());
}

#[test]
fn split_command_args_respects_quotes_and_escapes() {
    assert_eq!(
        split_command_args("\"/Applications/Visual Studio Code.app/bin/code\" --wait"),
        vec![
            "/Applications/Visual Studio Code.app/bin/code".to_string(),
            "--wait".to_string()
        ]
    );
    assert_eq!(
        split_command_args("nvim -u 'my init.lua'"),
        vec![
            "nvim".to_string(),
            "-u".to_string(),
            "my init.lua".to_string()
        ]
    );
}

#[test]
fn broken_symlink_preview_returns_dedicated_variant() {
    let dir = tempdir().expect("tempdir");
    let link = dir.path().join("broken_link");
    #[cfg(unix)]
    std::os::unix::fs::symlink("/nonexistent/target/file", &link).expect("symlink");

    let svc = FileManagerService::new(Arc::new(LocalFsAdapter::new()));
    let preview = svc
        .load_preview(&link, 50, true, SortOrder::default())
        .expect("broken symlink should not error");
    assert!(matches!(
        preview,
        PreviewContent::BrokenSymlink {
            target: Some(ref p)
        } if p == &PathBuf::from("/nonexistent/target/file")
    ));
}

#[test]
fn switching_tab_while_loading_does_not_drop_other_tab_dir_loaded() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    state.tab_mut().loading_dir = false;

    let effects_tab2 = handle_key(&mut state, key(KeyCode::Char('t')));
    let tab2_id = state.tab().id;
    let tab2_req = effects_tab2
        .iter()
        .find_map(|e| match e {
            SideEffect::LoadDir { req_id, .. } => Some(*req_id),
            _ => None,
        })
        .expect("tab2 LoadDir");

    // Switch back to tab 1 and trigger a reload (bumps global dir_req_id)
    let _ = handle_key(&mut state, key(KeyCode::Char('1')));
    let _ = handle_key(&mut state, key(KeyCode::Char('R')));

    // Tab 2's DirLoaded arrives later and must still apply to tab 2
    let _ = handle_app_event(
        &mut state,
        AppEvent::DirLoaded {
            tab_id: tab2_id,
            req_id: tab2_req,
            path: cwd,
            select_name: None,
            result: Ok(vec![]),
        },
    );

    assert!(
        !state.tabs[1].loading_dir,
        "tab 2 should finish loading even after tab 1 issued a newer dir_req_id"
    );
}

#[test]
fn filter_esc_restores_previous_filter() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    state.tab_mut().all_entries = vec![
        sample_entry("alpha.rs", cwd.join("alpha.rs"), EntryKind::File, 10),
        sample_entry("beta.rs", cwd.join("beta.rs"), EntryKind::File, 20),
    ];
    state.tab_mut().apply_filter(None);

    let _ = handle_key(&mut state, key(KeyCode::Char('f')));
    let _ = handle_key(&mut state, key(KeyCode::Char('a')));
    let _ = handle_key(&mut state, key(KeyCode::Char('l')));
    assert_eq!(state.tab().visible_entries.len(), 1);

    let _ = handle_key(&mut state, key(KeyCode::Esc));
    assert_eq!(state.tab().filter, "");
    assert_eq!(state.tab().visible_entries.len(), 2);
}

#[test]
fn invalid_create_input_keeps_modal_open_with_buffer() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd, AppConfig::default());
    let _ = handle_key(&mut state, key(KeyCode::Char('a')));
    for ch in "bad/name".chars() {
        let _ = handle_key(&mut state, key(KeyCode::Char(ch)));
    }
    let _ = handle_key(&mut state, key(KeyCode::Enter));

    assert!(matches!(
        state.modal,
        Modal::Input {
            kind: InputKind::Create,
            ref input
        } if input.text == "bad/name"
    ));
    assert!(state.notice.as_ref().is_some_and(|n| n.is_error));
}

#[test]
fn target_paths_stays_consistent_when_filter_hides_selected_items() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    let a = sample_entry("alpha.txt", cwd.join("alpha.txt"), EntryKind::File, 10);
    let b = sample_entry("beta.txt", cwd.join("beta.txt"), EntryKind::File, 20);
    state.tab_mut().all_entries = vec![a.clone(), b.clone()];
    state.tab_mut().apply_filter(None);

    state.tab_mut().selected.insert(a.path.clone());
    state.tab_mut().selected.insert(b.path.clone());

    state.tab_mut().filter = "alpha".to_string();
    state.tab_mut().apply_filter(None);
    let paths_partial = state.tab().target_paths();

    state.tab_mut().filter = "zzz".to_string();
    state.tab_mut().apply_filter(None);
    let paths_none_visible = state.tab().target_paths();

    assert_eq!(paths_partial.len(), 2);
    assert_eq!(paths_partial, paths_none_visible);
}

#[test]
fn markdown_raw_scroll_clamps_to_line_count() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd, AppConfig::default());
    state.tab_mut().preview = PreviewContent::Text {
        lines: (0..10)
            .map(|i| PreviewLine::plain(format!("line {i}")))
            .collect(),
        truncated: false,
        total_lines: 10,
        language: "Markdown".to_string(),
    };
    let _ = handle_key(&mut state, key(KeyCode::Char('m')));
    assert!(state.markdown_raw);

    for _ in 0..20 {
        let md_raw = state.markdown_raw;
        state.tab_mut().scroll_preview(3, md_raw);
    }
    assert_eq!(state.tab().preview_scroll, 9);
}

#[test]
fn mouse_preview_scroll_boundary_matches_view_layout() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    state.tab_mut().all_entries = vec![
        sample_entry("a.txt", cwd.join("a.txt"), EntryKind::File, 10),
        sample_entry("b.txt", cwd.join("b.txt"), EntryKind::File, 20),
    ];
    state.tab_mut().apply_filter(None);
    state.tab_mut().preview = PreviewContent::Text {
        lines: vec![PreviewLine::plain("1"), PreviewLine::plain("2")],
        truncated: false,
        total_lines: 2,
        language: "Plain Text".to_string(),
    };

    let ev = MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 59,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    let _ = handle_mouse_at(&mut state, ev, 100, Instant::now());
    assert_eq!(state.tab().preview_scroll, 1);
    assert_eq!(state.tab().cursor, 0);
}

#[test]
fn confirm_modal_keeps_action_buttons_visible_on_long_paths() {
    let long_dir = PathBuf::from(
        "/Users/example/Documents/very-long-workspace-folder-name/nested-deeply/subproject/src/components",
    );
    let mut state = AppState::new(long_dir.clone(), AppConfig::default());
    state.modal = Modal::Confirm(PendingMutation::Create {
        dir: long_dir,
        raw_name: "new_component_implementation_file.rs".to_string(),
    });

    let backend = TestBackend::new(100, 24);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|f| view::render(f, &state))
        .expect("render confirm modal");

    let buf = terminal.backend().buffer();
    let full: String = (0..24)
        .flat_map(|y| (0..100).map(move |x| (x, y)))
        .map(|(x, y)| buf[(x, y)].symbol().to_string())
        .collect();
    assert!(full.contains("Confirm"));
    assert!(full.contains("Cancel"));
}

#[test]
fn sort_change_resorts_parent_preview_and_all_tabs() {
    let cwd = PathBuf::from("/tmp/demo");
    let sub = cwd.join("sub");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    state.tab_mut().all_entries = vec![sample_entry("sub", sub.clone(), EntryKind::Directory, 0)];
    state.tab_mut().apply_filter(None);
    state.tab_mut().preview_target = Some(sub.clone());
    state.tab_mut().parent_entries = vec![
        sample_entry("a_dir", PathBuf::from("/tmp/a_dir"), EntryKind::Directory, 0),
        sample_entry("z_dir", PathBuf::from("/tmp/z_dir"), EntryKind::Directory, 0),
    ];
    state.tab_mut().preview = PreviewContent::Directory(vec![
        sample_entry("a.txt", sub.join("a.txt"), EntryKind::File, 1),
        sample_entry("z.txt", sub.join("z.txt"), EntryKind::File, 2),
    ]);

    let _ = handle_key(&mut state, key(KeyCode::Char('S')));
    for _ in 0..4 {
        let _ = handle_key(&mut state, key(KeyCode::Char('j')));
    }
    let _ = handle_key(&mut state, key(KeyCode::Enter));
    assert!(state.sort.reverse);
    assert_eq!(state.tab().parent_entries[0].name, "z_dir");
    match &state.tab().preview {
        PreviewContent::Directory(entries) => assert_eq!(entries[0].name, "z.txt"),
        other => panic!("expected directory preview, got {other:?}"),
    }
}

#[test]
fn markdown_edge_cases_headings_frontmatter_nested_inline_and_tables() {
    let theme = theme_by_name("Tokyo Night");
    let lines: Vec<PreviewLine> = [
        "---",
        "# C#",
        "Use **bold `code` here**",
        "---",
        "| Expr | Escaped |",
        "| --- | --- |",
        r"| 2 * 3 | a \| b |",
    ]
    .into_iter()
    .map(PreviewLine::plain)
    .collect();

    let rendered = render_markdown(&lines, 70, theme);
    let text: String = rendered
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");

    assert!(!text.contains("frontmatter"));
    assert!(text.contains("C#"));
    assert!(!text.contains("`code`"));
    assert!(text.contains("2 * 3"));
    assert!(text.contains("a | b"));
}

#[test]
fn text_input_supports_cursor_editing_and_paste() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd, AppConfig::default());
    let _ = handle_key(&mut state, key(KeyCode::Char('a')));

    let _ = handle_paste(&mut state, "hello_world.rs\n");
    // Move left 3 chars (before ".rs"), insert "_v2"
    for _ in 0..3 {
        let _ = handle_key(&mut state, key(KeyCode::Left));
    }
    for ch in "_v2".chars() {
        let _ = handle_key(&mut state, key(KeyCode::Char(ch)));
    }
    assert!(matches!(
        state.modal,
        Modal::Input { ref input, .. } if input.text == "hello_world_v2.rs"
    ));

    // Ctrl+w deletes previous word ("v2"), Ctrl+k clears to end (".rs")
    let _ = handle_key(&mut state, ctrl('w'));
    let _ = handle_key(&mut state, ctrl('k'));
    assert!(matches!(
        state.modal,
        Modal::Input { ref input, .. } if input.text == "hello_world_"
    ));
}

#[test]
fn breadcrumb_truncates_from_left_preserving_current_dir() {
    let full = "~/Documents/projects/rust/workspace/monofiles";
    let short = view::shorten_breadcrumb(full, 24);
    assert!(short.ends_with("monofiles"), "got: {short}");
    assert!(short.starts_with("~/…/"), "got: {short}");
    assert!(short.chars().count() <= 24, "got: {short}");
}

#[test]
fn clipboard_badges_and_contextual_footer_render_cleanly() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    let a = sample_entry("cut_me.rs", cwd.join("cut_me.rs"), EntryKind::File, 128);
    let b = sample_entry("keep.rs", cwd.join("keep.rs"), EntryKind::File, 256);
    state.tab_mut().all_entries = vec![a.clone(), b.clone()];
    state.tab_mut().apply_filter(None);

    // Cut first item -> should render ✂ badge and contextual paste footer
    let _ = handle_key(&mut state, key(KeyCode::Char('x')));
    let backend = TestBackend::new(100, 20);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|f| view::render(f, &state))
        .expect("render cut");
    let buf = terminal.backend().buffer();
    let screen: String = (0..20)
        .flat_map(|y| (0..100).map(move |x| (x, y)))
        .map(|(x, y)| buf[(x, y)].symbol().to_string())
        .collect();
    let footer: String = (0..100).map(|x| buf[(x, 19)].symbol()).collect();
    assert!(screen.contains("✂"));
    assert!(footer.contains("paste"));
    assert!(footer.contains('?'));
    assert!(footer.contains(VERSION));
}

#[test]
fn mouse_click_selects_double_clicks_and_switches_tabs() {
    let cwd = PathBuf::from("/tmp/demo");
    let sub = cwd.join("subdir");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    state.tab_mut().all_entries = vec![
        sample_entry("alpha.txt", cwd.join("alpha.txt"), EntryKind::File, 10),
        sample_entry("subdir", sub.clone(), EntryKind::Directory, 0),
    ];
    state.tab_mut().apply_filter(None);
    let _ = handle_key(&mut state, key(KeyCode::Char('t'))); // tab 1 active (idx 1)
    let _ = handle_key(&mut state, key(KeyCode::Char('1'))); // back to tab 0

    // Render once so layout snapshot is populated
    let backend = TestBackend::new(120, 24);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|f| view::render(f, &state))
        .expect("render layout");

    let layout = state.layout.borrow().clone();
    let current_area = layout.current_area.expect("current_area");
    let click_row_1 = current_area.y + 2; // 2nd entry ("subdir")
    let click_col = current_area.x + 3;

    let t0 = Instant::now();
    let click = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: click_col,
        row: click_row_1,
        modifiers: KeyModifiers::NONE,
    };
    let _ = handle_mouse_at(&mut state, click, 120, t0);
    assert_eq!(state.tab().cursor, 1, "single click selects clicked row");

    // Double click within 400ms enters directory
    let _ = handle_mouse_at(&mut state, click, 120, t0 + Duration::from_millis(120));
    assert_eq!(state.tab().cwd, sub, "double click enters directory");

    // Click tab 2 in header -> switches active tab to 1
    let (_, tab2_rect) = layout.tab_rects[1];
    let tab_click = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: tab2_rect.x + 1,
        row: tab2_rect.y,
        modifiers: KeyModifiers::NONE,
    };
    let _ = handle_mouse_at(&mut state, tab_click, 120, t0 + Duration::from_millis(600));
    assert_eq!(state.active_tab, 1, "clicking tab header switches tab");
}

#[test]
fn markdown_cache_populates_and_bounds_scroll_accurately() {
    let cwd = PathBuf::from("/tmp/demo");
    let mut state = AppState::new(cwd, AppConfig::default());
    state.tab_mut().set_preview(PreviewContent::Text {
        lines: vec![
            PreviewLine::plain("# Title"),
            PreviewLine::plain("Body paragraph"),
        ],
        truncated: false,
        total_lines: 2,
        language: "Markdown".to_string(),
    });

    let backend = TestBackend::new(120, 24);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|f| view::render(f, &state))
        .expect("render md with cache");

    let cached_len = state.tab().rendered_md_lines.get();
    assert!(cached_len > 0);
    assert!(state.tab().markdown_cache.borrow().is_some());

    // Scrolling far down clamps strictly to cached_len - 1
    state.tab_mut().scroll_preview(500, false);
    assert_eq!(state.tab().preview_scroll, cached_len - 1);
}

#[test]
fn bookmarks_toggle_jump_delete_and_render() {
    let cwd = PathBuf::from("/tmp/project_a");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());

    // B bookmarks current directory and emits SaveConfig
    let effects = handle_key(&mut state, key(KeyCode::Char('B')));
    assert_eq!(state.config.bookmarks.len(), 1);
    assert_eq!(state.config.bookmarks[0].path, cwd);
    assert!(matches!(effects.as_slice(), [SideEffect::SaveConfig(_)]));

    // Move somewhere else, then open bookmarks modal with 'b' and press Enter
    state.tab_mut().cwd = PathBuf::from("/tmp/other");
    let _ = handle_key(&mut state, key(KeyCode::Char('b')));
    assert!(matches!(state.modal, Modal::Bookmarks { cursor: 0 }));

    let backend = TestBackend::new(100, 24);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|f| view::render(f, &state))
        .expect("render bookmarks modal");
    let screen: String = (0..24)
        .flat_map(|y| (0..100).map(move |x| (x, y)))
        .map(|(x, y)| terminal.backend().buffer()[(x, y)].symbol().to_string())
        .collect();
    assert!(screen.contains("Bookmarks (1)"));
    assert!(screen.contains("project_a"));

    let _ = handle_key(&mut state, key(KeyCode::Enter));
    assert_eq!(state.tab().cwd, cwd);

    // Open modal again and delete with 'd'
    let _ = handle_key(&mut state, key(KeyCode::Char('b')));
    let effects = handle_key(&mut state, key(KeyCode::Char('d')));
    assert!(state.config.bookmarks.is_empty());
    assert!(matches!(effects.as_slice(), [SideEffect::SaveConfig(_)]));
}

#[test]
fn system_open_and_clipboard_copy_emit_side_effects() {
    let cwd = PathBuf::from("/tmp/demo");
    let file_path = cwd.join("doc.pdf");
    let mut state = AppState::new(cwd.clone(), AppConfig::default());
    state.tab_mut().all_entries = vec![sample_entry(
        "doc.pdf",
        file_path.clone(),
        EntryKind::File,
        1024,
    )];
    state.tab_mut().apply_filter(None);

    let effects = handle_key(&mut state, key(KeyCode::Char('O')));
    assert!(matches!(
        effects.as_slice(),
        [SideEffect::OpenSystem(p)] if p == &file_path
    ));

    let effects = handle_key(&mut state, key(KeyCode::Char('Y')));
    assert!(matches!(
        effects.as_slice(),
        [SideEffect::CopyToSystemClipboard { text, .. }] if text == "/tmp/demo/doc.pdf"
    ));
}

#[test]
fn git_porcelain_parser_and_rendering_show_branch_and_badges() {
    let repo = PathBuf::from("/tmp/repo");
    let output = "\
## main...origin/main
 M src/main.rs
?? untracked.txt
A  added.rs
";
    let info = parse_git_porcelain(output, &repo);
    assert_eq!(info.branch, "main");
    assert_eq!(
        info.statuses.get(&repo.join("src/main.rs")),
        Some(&GitFileStatus::Modified)
    );
    assert_eq!(
        info.statuses.get(&repo.join("src")),
        Some(&GitFileStatus::Modified),
        "parent dir should inherit child git status"
    );
    assert_eq!(
        info.statuses.get(&repo.join("untracked.txt")),
        Some(&GitFileStatus::Untracked)
    );
    assert_eq!(
        info.statuses.get(&repo.join("added.rs")),
        Some(&GitFileStatus::Added)
    );

    let mut state = AppState::new(repo.clone(), AppConfig::default());
    state.tab_mut().all_entries = vec![
        sample_entry("src", repo.join("src"), EntryKind::Directory, 0),
        sample_entry("added.rs", repo.join("added.rs"), EntryKind::File, 12),
    ];
    state.tab_mut().apply_filter(None);
    state.tab_mut().git_info = Some(info);

    let backend = TestBackend::new(120, 24);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|f| view::render(f, &state))
        .expect("render git view");
    let header: String = (0..120)
        .map(|x| terminal.backend().buffer()[(x, 0)].symbol())
        .collect();
    assert!(header.contains("⎇ main"), "header was: {header}");
}

#[test]
fn archive_preview_lists_tar_gz_entries_and_renders() {
    let dir = tempdir().expect("tempdir");
    let src_file = dir.path().join("hello.txt");
    fs::write(&src_file, "inside archive").expect("write");
    let archive_path = dir.path().join("bundle.tar.gz");

    let status = std::process::Command::new("tar")
        .args(["-czf"])
        .arg(&archive_path)
        .args(["-C"])
        .arg(dir.path())
        .arg("hello.txt")
        .status()
        .expect("run tar");
    assert!(status.success());

    let svc = FileManagerService::new(Arc::new(LocalFsAdapter::new()));
    let preview = svc
        .load_preview(&archive_path, 50, false, SortOrder::default())
        .expect("load archive preview");
    match &preview {
        PreviewContent::Archive {
            entries,
            total_entries,
            ..
        } => {
            assert_eq!(*total_entries, 1);
            assert!(entries.iter().any(|e| e.contains("hello.txt")));
        }
        other => panic!("expected Archive preview, got {other:?}"),
    }

    let mut state = AppState::new(dir.path().to_path_buf(), AppConfig::default());
    state.tab_mut().set_preview(preview);
    let backend = TestBackend::new(120, 24);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|f| view::render(f, &state))
        .expect("render archive preview");
    let screen: String = (0..24)
        .flat_map(|y| (0..120).map(move |x| (x, y)))
        .map(|(x, y)| terminal.backend().buffer()[(x, y)].symbol().to_string())
        .collect();
    assert!(screen.contains("Archive"));
    assert!(screen.contains("hello.txt"));
}

#[test]
fn history_back_and_forward_navigation_works() {
    let a = PathBuf::from("/tmp/dir_a");
    let b = PathBuf::from("/tmp/dir_b");
    let c = PathBuf::from("/tmp/dir_c");
    let mut state = AppState::new(a.clone(), AppConfig::default());

    let _ = navigate_to(&mut state, b.clone(), None);
    let _ = navigate_to(&mut state, c.clone(), None);
    assert_eq!(state.tab().cwd, c);

    let _ = handle_key(&mut state, key(KeyCode::Char('H')));
    assert_eq!(state.tab().cwd, b);
    let _ = handle_key(&mut state, key(KeyCode::Char('H')));
    assert_eq!(state.tab().cwd, a);
    let _ = handle_key(&mut state, key(KeyCode::Char('L')));
    assert_eq!(state.tab().cwd, b);
    let _ = handle_key(&mut state, key(KeyCode::Char('L')));
    assert_eq!(state.tab().cwd, c);
}

#[test]
fn dir_size_and_entry_properties_with_sha256_work() {
    let dir = tempdir().expect("tempdir");
    let sub = dir.path().join("sub");
    fs::create_dir(&sub).expect("mkdir");
    let f = sub.join("data.txt");
    fs::write(&f, "hello world").expect("write");

    assert_eq!(calc_dir_size(&sub), 11);

    let details = inspect_entry_details(&f, true).expect("inspect file");
    assert_eq!(details.size, 11);
    assert_eq!(
        details.sha256.as_deref(),
        Some("b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9")
    );

    let mut state = AppState::new(dir.path().to_path_buf(), AppConfig::default());
    state.tab_mut().all_entries = vec![sample_entry("sub", sub.clone(), EntryKind::Directory, 0)];
    state.tab_mut().apply_filter(None);

    let effects = handle_key(&mut state, key(KeyCode::Char('z')));
    assert!(matches!(
        effects.as_slice(),
        [SideEffect::CalcDirSize { path, .. }] if path == &sub
    ));

    let tab_id = state.tab().id;
    let _ = handle_app_event(
        &mut state,
        AppEvent::DirSizeCalculated {
            tab_id,
            path: sub.clone(),
            size: 11,
        },
    );
    assert_eq!(state.tab().dir_sizes.get(&sub), Some(&11));

    state.modal = Modal::Info {
        details: Some(details),
        loading: false,
    };
    let backend = TestBackend::new(100, 24);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|f| view::render(f, &state))
        .expect("render info modal");
    let screen: String = (0..24)
        .flat_map(|y| (0..100).map(move |x| (x, y)))
        .map(|(x, y)| terminal.backend().buffer()[(x, y)].symbol().to_string())
        .collect();
    assert!(screen.contains("Entry Properties"));
    assert!(screen.contains("b94d27b9"));
}

#[test]
fn content_search_finds_lines_and_sets_pending_preview_line() {
    let dir = tempdir().expect("tempdir");
    let file = dir.path().join("notes.rs");
    fs::write(&file, "line1\nfn needle_token() {}\nline3\n").expect("write");

    let hits = search_content(dir.path(), "needle_token", false, 50).expect("search content");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].line_number, 2);

    let mut state = AppState::new(dir.path().to_path_buf(), AppConfig::default());
    let _ = handle_key(&mut state, ctrl('f'));
    assert!(matches!(
        state.modal,
        Modal::Input {
            kind: InputKind::ContentSearch,
            ..
        }
    ));

    state.modal = Modal::ContentSearchResults {
        query: "needle_token".to_string(),
        results: hits,
        cursor: 0,
        loading: false,
    };
    let _ = handle_key(&mut state, key(KeyCode::Enter));
    assert_eq!(state.tab().pending_preview_line, Some(1));
}

#[test]
fn bulk_rename_parses_validates_and_renames_entries() {
    let dir = tempdir().expect("tempdir");
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    fs::write(&a, "1").expect("write a");
    fs::write(&b, "2").expect("write b");

    let pairs = parse_bulk_rename_lines(
        &[a.clone(), b.clone()],
        &["a.txt".to_string(), "b.txt".to_string()],
        "alpha.txt\nb.txt\n",
    )
    .expect("parse bulk rename");
    assert_eq!(pairs, vec![(a.clone(), "alpha.txt".to_string())]);

    let svc = FileManagerService::new(Arc::new(LocalFsAdapter::new()));
    let renamed = svc.bulk_rename_entries(&pairs).expect("bulk rename");
    assert_eq!(renamed, 1);
    assert!(dir.path().join("alpha.txt").exists());
    assert!(b.exists());

    // Pressing 'r' with multiple selected emits BulkRenameEdit
    let mut state = AppState::new(dir.path().to_path_buf(), AppConfig::default());
    let e1 = sample_entry("alpha.txt", dir.path().join("alpha.txt"), EntryKind::File, 1);
    let e2 = sample_entry("b.txt", b.clone(), EntryKind::File, 1);
    state.tab_mut().all_entries = vec![e1.clone(), e2.clone()];
    state.tab_mut().apply_filter(None);
    state.tab_mut().selected.insert(e1.path);
    state.tab_mut().selected.insert(e2.path);

    let effects = handle_key(&mut state, key(KeyCode::Char('r')));
    assert!(matches!(effects.as_slice(), [SideEffect::BulkRenameEdit(p)] if p.len() == 2));
}

#[test]
fn paste_conflict_policies_and_modal_tab_cycle() {
    let dir = tempdir().expect("tempdir");
    let src_dir = dir.path().join("src");
    let dst_dir = dir.path().join("dst");
    fs::create_dir(&src_dir).expect("mkdir src");
    fs::create_dir(&dst_dir).expect("mkdir dst");
    let src_file = src_dir.join("dup.txt");
    let dst_file = dst_dir.join("dup.txt");
    fs::write(&src_file, "new").expect("write src");
    fs::write(&dst_file, "old").expect("write dst");

    let svc = FileManagerService::new(Arc::new(LocalFsAdapter::new()));
    let clip = Clipboard {
        mode: ClipboardMode::Copy,
        paths: vec![src_file],
    };

    // Skip keeps original untouched
    let skipped = svc
        .paste_entries_with_policy(&clip, &dst_dir, ConflictPolicy::Skip)
        .expect("skip");
    assert_eq!(skipped, 0);
    assert_eq!(fs::read_to_string(&dst_file).unwrap(), "old");

    // AutoRename creates dup_copy.txt
    let renamed = svc
        .paste_entries_with_policy(&clip, &dst_dir, ConflictPolicy::AutoRename)
        .expect("auto rename");
    assert_eq!(renamed, 1);
    assert!(dst_dir.join("dup_copy.txt").exists());

    // Overwrite replaces dst_file with "new"
    let overwritten = svc
        .paste_entries_with_policy(&clip, &dst_dir, ConflictPolicy::Overwrite)
        .expect("overwrite");
    assert_eq!(overwritten, 1);
    assert_eq!(fs::read_to_string(&dst_file).unwrap(), "new");

    // Tab cycles conflict policy inside Confirm Paste modal
    let mut state = AppState::new(dst_dir.clone(), AppConfig::default());
    state.modal = Modal::Confirm(PendingMutation::Paste {
        clipboard: clip,
        dest_dir: dst_dir,
        policy: ConflictPolicy::AutoRename,
        conflicts: 1,
    });
    let _ = handle_key(&mut state, key(KeyCode::Tab));
    assert!(matches!(
        state.modal,
        Modal::Confirm(PendingMutation::Paste {
            policy: ConflictPolicy::Skip,
            ..
        })
    ));
}

#[test]
fn image_preview_decodes_png_and_renders_half_blocks() {
    let dir = tempdir().expect("tempdir");
    let img_path = dir.path().join("pixel.png");
    let img = image::RgbImage::from_fn(4, 4, |_, _| image::Rgb([255, 100, 50]));
    img.save(&img_path).expect("save png");

    let svc = FileManagerService::new(Arc::new(LocalFsAdapter::new()));
    let preview = svc
        .load_preview(&img_path, 50, false, SortOrder::default())
        .expect("load image preview");
    assert!(matches!(
        preview,
        PreviewContent::Image {
            width: 4,
            height: 4,
            ..
        }
    ));

    let mut state = AppState::new(dir.path().to_path_buf(), AppConfig::default());
    state.tab_mut().set_preview(preview);
    let backend = TestBackend::new(120, 24);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|f| view::render(f, &state))
        .expect("render image preview");
    let screen: String = (0..24)
        .flat_map(|y| (0..120).map(move |x| (x, y)))
        .map(|(x, y)| terminal.backend().buffer()[(x, y)].symbol().to_string())
        .collect();
    assert!(screen.contains("Image"));
    assert!(screen.contains("4×4"));
    assert!(screen.contains('▀'));
}

#[test]
fn preview_sanitizes_tabs_and_crlf_from_sln_files() {
    let dir = tempdir().expect("tempdir");
    let sln = dir.path().join("Authorizer.sln");
    fs::write(
        &sln,
        "Global\r\n\tGlobalSection(SolutionProperties) = preSolution\r\n\t\tHideSolutionNode = FALSE\r\n\tEndGlobalSection\r\nEndGlobal\r\n",
    )
    .expect("write sln");

    let svc = FileManagerService::new(Arc::new(LocalFsAdapter::new()));
    let preview = svc
        .load_preview(&sln, 50, false, SortOrder::default())
        .expect("preview sln");

    match preview {
        PreviewContent::Text { lines, .. } => {
            for line in &lines {
                for sp in &line.spans {
                    assert!(
                        !sp.text.contains('\t') && !sp.text.contains('\r'),
                        "raw tab or CR leaked into preview span: {:?}",
                        sp.text
                    );
                }
            }
        }
        other => panic!("expected Text preview, got {other:?}"),
    }
}

#[test]
fn markdown_renders_nested_github_badge_links_cleanly() {
    let theme = theme_by_name("Tokyo Night");
    let lines = vec![PreviewLine::plain(
        "[![Security](https://github.com/org/repo/actions/workflows/security.yml/badge.svg)](https://github.com/org/repo/actions/workflows/security.yml)",
    )];
    let rendered = render_markdown(&lines, 60, theme);
    let text: String = rendered
        .iter()
        .flat_map(|l| l.spans.iter().map(|s| s.content.as_ref()))
        .collect();
    assert!(text.contains("Security"), "got: {text:?}");
    assert!(
        !text.contains("](https://"),
        "nested badge link leaked raw URL: {text:?}"
    );
    assert!(
        !text.contains("!["),
        "nested badge link leaked raw image syntax: {text:?}"
    );
}
