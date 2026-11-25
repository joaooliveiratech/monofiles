pub mod event;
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
    DisableMouseCapture, EnableMouseCapture, Event, EventStream, KeyEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

use crate::adapters::fs::open_in_editor;
use crate::adapters::tui::event::AppEvent;
use crate::adapters::tui::state::{AppState, PendingMutation};
use crate::adapters::tui::update::{
    SideEffect, handle_app_event, handle_key, handle_mouse, request_tab_reload,
};
use crate::domain::entry::ClipboardMode;
use crate::domain::ports::ConfigPort;
use crate::usecase::manager::FileManagerService;

const MAX_PREVIEW_LINES: usize = 200;
const MAX_SEARCH_RESULTS: usize = 200;

pub async fn run(
    start_dir: PathBuf,
    service: FileManagerService,
    config_store: Arc<dyn ConfigPort>,
) -> Result<PathBuf> {
    let config = config_store.load().unwrap_or_default();
    let mut state = AppState::new(start_dir, config);

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let (tx, mut rx) = mpsc::unbounded_channel::<AppEvent>();
    let mut term_events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(250));

    let initial_effects = request_tab_reload(&mut state, None);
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
            maybe_term = term_events.next() => {
                match maybe_term {
                    Some(Ok(Event::Key(key))) if key.kind == KeyEventKind::Press => {
                        let effects = handle_key(&mut state, key);
                        dispatch_effects(effects, &mut state, &service, &config_store, &tx, &mut terminal)?;
                    }
                    Some(Ok(Event::Mouse(mouse))) => {
                        let effects = handle_mouse(&mut state, mouse, term_width);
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
                    let effects = handle_app_event(&mut state, app_event);
                    dispatch_effects(effects, &mut state, &service, &config_store, &tx, &mut terminal)?;
                }
            }
        }
    };

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        DisableMouseCapture,
        LeaveAlternateScreen
    )?;
    terminal.show_cursor()?;

    run_result?;
    Ok(state.tab().cwd.clone())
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
            SideEffect::OpenEditor(path) => {
                disable_raw_mode()?;
                execute!(
                    terminal.backend_mut(),
                    DisableMouseCapture,
                    LeaveAlternateScreen
                )?;
                terminal.show_cursor()?;

                let res = open_in_editor(&path, state.config.editor.as_deref());

                enable_raw_mode()?;
                execute!(
                    terminal.backend_mut(),
                    EnterAlternateScreen,
                    EnableMouseCapture
                )?;
                terminal.clear()?;

                if let Err(err) = res {
                    state.set_error(err.to_string());
                } else {
                    state.set_info(format!("Closed editor for {}", path.display()));
                }
            }
        }
    }
    Ok(())
}

fn execute_mutation(service: &FileManagerService, mutation: PendingMutation) -> AppEvent {
    match mutation {
        PendingMutation::Create { dir, raw_name } => match service.create_entry(&dir, &raw_name) {
            Ok(created) => {
                let name = created
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string());
                AppEvent::MutationFinished {
                    summary: Ok(format!("Created {}", created.display())),
                    select_name: name,
                    clear_clipboard: false,
                }
            }
            Err(err) => AppEvent::MutationFinished {
                summary: Err(err.to_string()),
                select_name: None,
                clear_clipboard: false,
            },
        },
        PendingMutation::Rename { from, new_name } => {
            match service.rename_entry(&from, &new_name) {
                Ok(renamed) => {
                    let name = renamed
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string());
                    AppEvent::MutationFinished {
                        summary: Ok(format!("Renamed to {}", new_name.trim())),
                        select_name: name,
                        clear_clipboard: false,
                    }
                }
                Err(err) => AppEvent::MutationFinished {
                    summary: Err(err.to_string()),
                    select_name: None,
                    clear_clipboard: false,
                },
            }
        }
        PendingMutation::Paste {
            clipboard,
            dest_dir,
        } => {
            let is_cut = clipboard.mode == ClipboardMode::Cut;
            let verb = if is_cut { "Moved" } else { "Copied" };
            match service.paste_entries(&clipboard, &dest_dir) {
                Ok(count) => AppEvent::MutationFinished {
                    summary: Ok(format!("{verb} {count} item(s)")),
                    select_name: None,
                    clear_clipboard: is_cut,
                },
                Err(err) => AppEvent::MutationFinished {
                    summary: Err(err.to_string()),
                    select_name: None,
                    clear_clipboard: false,
                },
            }
        }
        PendingMutation::Trash { paths } => match service.trash_entries(&paths) {
            Ok(count) => AppEvent::MutationFinished {
                summary: Ok(format!("Moved {count} item(s) to Trash")),
                select_name: None,
                clear_clipboard: false,
            },
            Err(err) => AppEvent::MutationFinished {
                summary: Err(err.to_string()),
                select_name: None,
                clear_clipboard: false,
            },
        },
        PendingMutation::DeletePermanent { paths } => {
            match service.delete_permanent_entries(&paths) {
                Ok(count) => AppEvent::MutationFinished {
                    summary: Ok(format!("Permanently deleted {count} item(s)")),
                    select_name: None,
                    clear_clipboard: false,
                },
                Err(err) => AppEvent::MutationFinished {
                    summary: Err(err.to_string()),
                    select_name: None,
                    clear_clipboard: false,
                },
            }
        }
    }
}
