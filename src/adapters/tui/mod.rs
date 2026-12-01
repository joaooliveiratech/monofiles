pub mod event;
pub mod markdown;
pub mod modals;
pub mod preview;
pub mod state;
pub mod theme;
pub mod update;
pub mod view;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    EventStream, KeyEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

use crate::adapters::fs::{
    calc_dir_size, copy_to_system_clipboard, edit_bulk_rename_list, inspect_entry_details,
    inspect_git_repo, open_in_editor, open_with_system, search_content,
};
use crate::adapters::tui::event::AppEvent;
use crate::adapters::tui::state::{AppState, PendingMutation};
use crate::adapters::tui::update::{
    SideEffect, handle_app_event, handle_key, handle_mouse, handle_paste, request_tab_reload,
};
use crate::domain::entry::{ClipboardMode, PathStamp};
use crate::domain::ports::ConfigPort;
use crate::usecase::manager::FileManagerService;

const MAX_PREVIEW_LINES: usize = 500;
const MAX_SEARCH_RESULTS: usize = 200;
const AUTO_REFRESH_INTERVAL: Duration = Duration::from_millis(500);
const FULL_SCAN_EVERY_TICKS: u8 = 5;
const MAX_FULL_SCAN_ENTRIES: usize = 1000;

#[derive(Debug, Default)]
struct WatchState {
    in_flight: bool,
    tab_id: Option<usize>,
    cwd: Option<PathBuf>,
    cwd_stamp: Option<PathStamp>,
    parent_stamp: Option<PathStamp>,
    preview_target: Option<PathBuf>,
    preview_stamp: Option<PathStamp>,
    ticks_since_full_scan: u8,
}

pub async fn run(
    start_dir: PathBuf,
    initial_select: Option<String>,
    service: FileManagerService,
    config_store: Arc<dyn ConfigPort>,
) -> Result<PathBuf> {
    let config = config_store.load().unwrap_or_default();
    let mouse_enabled = config.mouse;
    let mut state = AppState::new(start_dir, config);

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableBracketedPaste)?;
    if mouse_enabled {
        execute!(stdout, EnableMouseCapture)?;
    }
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let (tx, mut rx) = mpsc::unbounded_channel::<AppEvent>();
    let mut term_events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut watch_tick = tokio::time::interval(AUTO_REFRESH_INTERVAL);
    watch_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut watch = WatchState::default();

    let initial_effects = request_tab_reload(&mut state, initial_select);
    dispatch_effects(
        initial_effects,
        &mut state,
        &service,
        &config_store,
        &tx,
        &mut terminal,
    )?;

    let run_result: Result<()> = loop {
        state.clear_expired_notice(Instant::now());
        terminal.draw(|f| view::render(f, &state))?;

        if state.should_quit {
            break Ok(());
        }

        let term_width = terminal.size().map(|s| s.width).unwrap_or(120);

        tokio::select! {
            _ = tick.tick() => {
                state.clear_expired_notice(Instant::now());
            }
            _ = watch_tick.tick() => {
                spawn_auto_refresh(&state, &service, &tx, &mut watch);
            }
            maybe_term = term_events.next() => {
                match maybe_term {
                    Some(Ok(Event::Key(key))) if key.kind == KeyEventKind::Press => {
                        let effects = handle_key(&mut state, key);
                        dispatch_effects(effects, &mut state, &service, &config_store, &tx, &mut terminal)?;
                    }
                    Some(Ok(Event::Mouse(mouse))) if mouse_enabled => {
                        let effects = handle_mouse(&mut state, mouse, term_width);
                        dispatch_effects(effects, &mut state, &service, &config_store, &tx, &mut terminal)?;
                    }
                    Some(Ok(Event::Paste(text))) => {
                        let effects = handle_paste(&mut state, &text);
                        dispatch_effects(effects, &mut state, &service, &config_store, &tx, &mut terminal)?;
                    }
                    Some(Ok(Event::Resize(_, _))) => {}
                    Some(Err(err)) => break Err(err.into()),
                    None => break Ok(()),
                    _ => {}
                }
            }
            maybe_app = rx.recv() => {
                if let Some(app_event) = maybe_app {
                    if let AppEvent::AutoRefreshFinished {
                        tab_id,
                        ref path,
                        ref preview_target,
                        cwd_stamp,
                        parent_stamp,
                        preview_stamp,
                        ..
                    } = app_event
                    {
                        watch.in_flight = false;
                        if watch.tab_id == Some(tab_id) && watch.cwd.as_ref() == Some(path) {
                            watch.cwd_stamp = cwd_stamp;
                            watch.parent_stamp = parent_stamp;
                            if watch.preview_target == *preview_target {
                                watch.preview_stamp = preview_stamp;
                            }
                        }
                    }
                    let effects = handle_app_event(&mut state, app_event);
                    dispatch_effects(effects, &mut state, &service, &config_store, &tx, &mut terminal)?;
                }
            }
        }
    };

    disable_raw_mode()?;
    if mouse_enabled {
        execute!(terminal.backend_mut(), DisableMouseCapture)?;
    }
    execute!(
        terminal.backend_mut(),
        DisableBracketedPaste,
        LeaveAlternateScreen
    )?;
    terminal.show_cursor()?;

    run_result?;
    Ok(state.tab().cwd.clone())
}

fn spawn_auto_refresh(
    state: &AppState,
    service: &FileManagerService,
    tx: &mpsc::UnboundedSender<AppEvent>,
    watch: &mut WatchState,
) {
    let tab = state.tab();
    if watch.in_flight || tab.loading_dir {
        return;
    }

    let tab_id = tab.id;
    let req_id = tab.expected_dir_req_id;
    let cwd = tab.cwd.clone();
    let parent = cwd.parent().map(PathBuf::from);
    let preview_target = tab.preview_target.clone();
    let show_hidden = state.show_hidden;
    let sort = state.sort;
    let entry_count = tab.all_entries.len();

    if watch.tab_id != Some(tab_id) || watch.cwd.as_ref() != Some(&cwd) {
        watch.tab_id = Some(tab_id);
        watch.cwd = Some(cwd.clone());
        watch.cwd_stamp = None;
        watch.parent_stamp = None;
        watch.preview_target = None;
        watch.preview_stamp = None;
        watch.ticks_since_full_scan = 0;
    }

    if watch.preview_target != preview_target {
        watch.preview_target = preview_target.clone();
        watch.preview_stamp = None;
    }

    watch.ticks_since_full_scan = watch.ticks_since_full_scan.wrapping_add(1);
    let force_full_dir_scan = watch.ticks_since_full_scan >= FULL_SCAN_EVERY_TICKS
        && entry_count <= MAX_FULL_SCAN_ENTRIES;
    if force_full_dir_scan {
        watch.ticks_since_full_scan = 0;
    }

    let prev_cwd_stamp = watch.cwd_stamp;
    let prev_parent_stamp = watch.parent_stamp;
    let prev_preview_stamp = watch.preview_stamp;

    watch.in_flight = true;
    let svc = service.clone();
    let tx = tx.clone();

    tokio::task::spawn_blocking(move || {
        let new_cwd_stamp = svc.path_stamp(&cwd).ok();
        let new_parent_stamp = parent.as_deref().and_then(|p| svc.path_stamp(p).ok());
        let new_preview_stamp = preview_target
            .as_deref()
            .and_then(|p| svc.path_stamp(p).ok());

        let dir_changed = new_cwd_stamp != prev_cwd_stamp || force_full_dir_scan;
        let parent_changed = parent.is_some() && new_parent_stamp != prev_parent_stamp;
        let preview_changed = preview_target.is_some()
            && prev_preview_stamp.is_some()
            && new_preview_stamp != prev_preview_stamp;

        let dir_entries = if dir_changed {
            svc.list_sorted(&cwd, show_hidden, sort).ok()
        } else {
            None
        };

        let parent_entries = if parent_changed {
            parent
                .as_deref()
                .and_then(|p| svc.list_sorted(p, show_hidden, sort).ok())
        } else {
            None
        };

        let preview_content = if preview_changed {
            preview_target.as_deref().and_then(|p| {
                svc.load_preview(p, MAX_PREVIEW_LINES, show_hidden, sort)
                    .ok()
            })
        } else {
            None
        };

        let _ = tx.send(AppEvent::AutoRefreshFinished {
            tab_id,
            req_id,
            path: cwd,
            dir_entries,
            parent_path: parent,
            parent_entries,
            preview_target,
            preview_content,
            cwd_stamp: new_cwd_stamp,
            parent_stamp: new_parent_stamp,
            preview_stamp: new_preview_stamp,
        });
    });
}

fn dispatch_effects(
    effects: Vec<SideEffect>,
    state: &mut AppState,
    service: &FileManagerService,
    config_store: &Arc<dyn ConfigPort>,
    tx: &mpsc::UnboundedSender<AppEvent>,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
) -> Result<()> {
    let show_hidden = state.show_hidden;
    let sort = state.sort;
    let mut follow_up = Vec::new();

    for effect in effects {
        match effect {
            SideEffect::LoadDir {
                tab_id,
                req_id,
                path,
                select_name,
            } => {
                let svc = service.clone();
                let tx = tx.clone();
                tokio::task::spawn_blocking(move || {
                    let result = svc
                        .list_sorted(&path, show_hidden, sort)
                        .map_err(|e| e.to_string());
                    let _ = tx.send(AppEvent::DirLoaded {
                        tab_id,
                        req_id,
                        path,
                        select_name,
                        result,
                    });
                });
            }
            SideEffect::LoadParent {
                tab_id,
                req_id,
                parent_path,
            } => {
                let svc = service.clone();
                let tx = tx.clone();
                tokio::task::spawn_blocking(move || {
                    let result = svc
                        .list_sorted(&parent_path, show_hidden, sort)
                        .map_err(|e| e.to_string());
                    let _ = tx.send(AppEvent::ParentLoaded {
                        tab_id,
                        req_id,
                        parent_path,
                        result,
                    });
                });
            }
            SideEffect::LoadPreview {
                tab_id,
                req_id,
                target,
            } => {
                let svc = service.clone();
                let tx = tx.clone();
                tokio::task::spawn_blocking(move || {
                    let result = svc
                        .load_preview(&target, MAX_PREVIEW_LINES, show_hidden, sort)
                        .map_err(|e| e.to_string());
                    let _ = tx.send(AppEvent::PreviewLoaded {
                        tab_id,
                        req_id,
                        target,
                        result,
                    });
                });
            }
            SideEffect::RunSearch {
                req_id,
                root,
                query,
            } => {
                let svc = service.clone();
                let tx = tx.clone();
                tokio::task::spawn_blocking(move || {
                    let result = svc
                        .search_recursive(&root, &query, show_hidden, MAX_SEARCH_RESULTS)
                        .map_err(|e| e.to_string());
                    let _ = tx.send(AppEvent::SearchFinished {
                        req_id,
                        query,
                        result,
                    });
                });
            }
            SideEffect::ExecuteMutation(mutation) => {
                let svc = service.clone();
                let tx = tx.clone();
                tokio::task::spawn_blocking(move || {
                    let event = execute_mutation(&svc, mutation);
                    let _ = tx.send(event);
                });
            }
            SideEffect::SaveConfig(cfg) => {
                let store = Arc::clone(config_store);
                tokio::task::spawn_blocking(move || {
                    let _ = store.save(&cfg);
                });
            }
            SideEffect::LoadGitStatus {
                tab_id,
                req_id,
                path,
            } => {
                let tx = tx.clone();
                tokio::task::spawn_blocking(move || {
                    let info = inspect_git_repo(&path);
                    let _ = tx.send(AppEvent::GitStatusLoaded {
                        tab_id,
                        req_id,
                        path,
                        info,
                    });
                });
            }
            SideEffect::OpenSystem(path) => {
                let tx = tx.clone();
                tokio::task::spawn_blocking(move || {
                    let result = open_with_system(&path)
                        .map(|()| format!("Opened {}", path.display()))
                        .map_err(|e| e.to_string());
                    let _ = tx.send(AppEvent::SystemActionFinished { result });
                });
            }
            SideEffect::CopyToSystemClipboard { text, label } => {
                let tx = tx.clone();
                tokio::task::spawn_blocking(move || {
                    let result = copy_to_system_clipboard(&text)
                        .map(|()| label)
                        .map_err(|e| e.to_string());
                    let _ = tx.send(AppEvent::SystemActionFinished { result });
                });
            }
            SideEffect::CalcDirSize { tab_id, path } => {
                let tx = tx.clone();
                tokio::task::spawn_blocking(move || {
                    let size = calc_dir_size(&path);
                    let _ = tx.send(AppEvent::DirSizeCalculated { tab_id, path, size });
                });
            }
            SideEffect::LoadDetails { req_id, path } => {
                let tx = tx.clone();
                tokio::task::spawn_blocking(move || {
                    let result = inspect_entry_details(&path, true).map_err(|e| e.to_string());
                    let _ = tx.send(AppEvent::DetailsLoaded { req_id, result });
                });
            }
            SideEffect::RunContentSearch {
                req_id,
                root,
                query,
            } => {
                let tx = tx.clone();
                tokio::task::spawn_blocking(move || {
                    let result = search_content(&root, &query, show_hidden, MAX_SEARCH_RESULTS)
                        .map_err(|e| e.to_string());
                    let _ = tx.send(AppEvent::ContentSearchFinished {
                        req_id,
                        query,
                        result,
                    });
                });
            }
            SideEffect::BulkRenameEdit(paths) => {
                let mouse_enabled = state.config.mouse;
                disable_raw_mode()?;
                if mouse_enabled {
                    execute!(terminal.backend_mut(), DisableMouseCapture)?;
                }
                execute!(
                    terminal.backend_mut(),
                    DisableBracketedPaste,
                    LeaveAlternateScreen
                )?;
                terminal.show_cursor()?;

                let res = edit_bulk_rename_list(&paths, state.config.editor.as_deref());

                enable_raw_mode()?;
                execute!(
                    terminal.backend_mut(),
                    EnterAlternateScreen,
                    EnableBracketedPaste
                )?;
                if mouse_enabled {
                    execute!(terminal.backend_mut(), EnableMouseCapture)?;
                }
                terminal.clear()?;

                match res {
                    Ok(pairs) if pairs.is_empty() => {
                        state.set_info("Bulk rename cancelled (no changes)");
                    }
                    Ok(pairs) => {
                        state.modal = crate::adapters::tui::state::Modal::Confirm(
                            PendingMutation::BulkRename { pairs },
                        );
                    }
                    Err(err) => {
                        state.set_error(err.to_string());
                    }
                }
            }
            SideEffect::OpenEditor(path) => {
                let mouse_enabled = state.config.mouse;
                disable_raw_mode()?;
                if mouse_enabled {
                    execute!(terminal.backend_mut(), DisableMouseCapture)?;
                }
                execute!(
                    terminal.backend_mut(),
                    DisableBracketedPaste,
                    LeaveAlternateScreen
                )?;
                terminal.show_cursor()?;

                let res = open_in_editor(&path, state.config.editor.as_deref());

                enable_raw_mode()?;
                execute!(
                    terminal.backend_mut(),
                    EnterAlternateScreen,
                    EnableBracketedPaste
                )?;
                if mouse_enabled {
                    execute!(terminal.backend_mut(), EnableMouseCapture)?;
                }
                terminal.clear()?;

                if let Err(err) = res {
                    state.set_error(err.to_string());
                } else {
                    state.set_info(format!("Closed editor for {}", path.display()));
                    let keep = state.tab().current_entry().map(|e| e.name.clone());
                    state.tab_mut().preview_target = None;
                    follow_up.extend(request_tab_reload(state, keep));
                }
            }
        }
    }

    if !follow_up.is_empty() {
        dispatch_effects(follow_up, state, service, config_store, tx, terminal)?;
    }
    Ok(())
}

fn execute_mutation(service: &FileManagerService, mutation: PendingMutation) -> AppEvent {
    let outcome: Result<(String, Option<String>, bool), String> = match mutation {
        PendingMutation::Create { dir, raw_name } => service
            .create_entry(&dir, &raw_name)
            .map(|created| {
                let name = created.file_name().map(|n| n.to_string_lossy().to_string());
                (format!("Created {}", created.display()), name, false)
            })
            .map_err(|e| e.to_string()),
        PendingMutation::Rename { from, new_name } => service
            .rename_entry(&from, &new_name)
            .map(|renamed| {
                let name = renamed.file_name().map(|n| n.to_string_lossy().to_string());
                (format!("Renamed to {}", new_name.trim()), name, false)
            })
            .map_err(|e| e.to_string()),
        PendingMutation::BulkRename { pairs } => service
            .bulk_rename_entries(&pairs)
            .map(|count| (format!("Renamed {count} item(s)"), None, false))
            .map_err(|e| e.to_string()),
        PendingMutation::Paste {
            clipboard,
            dest_dir,
            policy,
            ..
        } => {
            let is_cut = clipboard.mode == ClipboardMode::Cut;
            let verb = if is_cut { "Moved" } else { "Copied" };
            service
                .paste_entries_with_policy(&clipboard, &dest_dir, policy)
                .map(|count| {
                    if is_cut && count == 0 {
                        ("Item(s) already in this directory".to_string(), None, false)
                    } else {
                        (format!("{verb} {count} item(s)"), None, is_cut)
                    }
                })
                .map_err(|e| e.to_string())
        }
        PendingMutation::Trash { paths } => service
            .trash_entries(&paths)
            .map(|count| (format!("Moved {count} item(s) to Trash"), None, false))
            .map_err(|e| e.to_string()),
        PendingMutation::DeletePermanent { paths } => service
            .delete_permanent_entries(&paths)
            .map(|count| (format!("Permanently deleted {count} item(s)"), None, false))
            .map_err(|e| e.to_string()),
    };

    match outcome {
        Ok((msg, select_name, clear_clipboard)) => AppEvent::MutationFinished {
            summary: Ok(msg),
            select_name,
            clear_clipboard,
        },
        Err(err) => AppEvent::MutationFinished {
            summary: Err(err),
            select_name: None,
            clear_clipboard: false,
        },
    }
}
