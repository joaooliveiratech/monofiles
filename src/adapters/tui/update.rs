use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};

use crate::adapters::tui::event::AppEvent;
use crate::adapters::tui::state::{AppState, InputKind, Modal, PendingMutation, TabState};
use crate::adapters::tui::theme::{THEMES, theme_by_name};
use crate::domain::config::AppConfig;
use crate::domain::entry::{Clipboard, ClipboardMode, PreviewContent, SortField};
use crate::usecase::manager::{sort_entries, validate_single_name};

#[derive(Debug, Clone)]
pub enum SideEffect {
    LoadDir {
        tab_id: usize,
        req_id: u64,
        path: PathBuf,
        select_name: Option<String>,
    },
    LoadParent {
        tab_id: usize,
        req_id: u64,
        parent_path: PathBuf,
    },
    LoadPreview {
        tab_id: usize,
        req_id: u64,
        target: PathBuf,
    },
    RunSearch {
        req_id: u64,
        root: PathBuf,
        query: String,
    },
    ExecuteMutation(PendingMutation),
    SaveConfig(AppConfig),
    OpenEditor(PathBuf),
}

pub fn request_tab_reload(state: &mut AppState, select_name: Option<String>) -> Vec<SideEffect> {
    let req_id = state.next_dir_req();
    let tab = state.tab_mut();
    tab.loading_dir = true;
    let tab_id = tab.id;
    let cwd = tab.cwd.clone();
    let parent = cwd.parent().map(PathBuf::from);
    if parent.is_none() {
        tab.parent_entries.clear();
    }

    let mut effects = vec![SideEffect::LoadDir {
        tab_id,
        req_id,
        path: cwd,
        select_name,
    }];
    if let Some(parent_path) = parent {
        effects.push(SideEffect::LoadParent {
            tab_id,
            req_id,
            parent_path,
        });
    }
    effects
}

pub fn request_preview_for_cursor(state: &mut AppState) -> Vec<SideEffect> {
    let target = state.tab().current_entry().map(|e| e.path.clone());
    match target {
        Some(path) => {
            if state.tab().preview_target.as_ref() == Some(&path)
                && !matches!(state.tab().preview, PreviewContent::Empty)
            {
                return Vec::new();
            }
            let req_id = state.next_preview_req();
            let tab = state.tab_mut();
            let tab_id = tab.id;
            tab.preview_target = Some(path.clone());
            tab.preview = PreviewContent::Loading;
            tab.preview_scroll = 0;
            vec![SideEffect::LoadPreview {
                tab_id,
                req_id,
                target: path,
            }]
        }
        None => {
            let tab = state.tab_mut();
            tab.preview_target = None;
            tab.preview = PreviewContent::Empty;
            tab.preview_scroll = 0;
            Vec::new()
        }
    }
}

const SCROLL_COALESCE_WINDOW: Duration = Duration::from_millis(65);

pub fn handle_mouse(state: &mut AppState, mouse: MouseEvent, term_width: u16) -> Vec<SideEffect> {
    handle_mouse_at(state, mouse, term_width, Instant::now())
}

pub fn handle_mouse_at(
    state: &mut AppState,
    mouse: MouseEvent,
    term_width: u16,
    now: Instant,
) -> Vec<SideEffect> {
    let delta: isize = match mouse.kind {
        MouseEventKind::ScrollDown => 1,
        MouseEventKind::ScrollUp => -1,
        _ => return Vec::new(),
    };

    // Coalesce burst wheel events (macOS terminals emit 2-3 scroll events per physical notch)
    if let Some((prev_time, prev_dir)) = state.last_scroll
        && prev_dir == delta
        && now.saturating_duration_since(prev_time) < SCROLL_COALESCE_WINDOW
    {
        return Vec::new();
    }
    state.last_scroll = Some((now, delta));

    match state.modal.clone() {
        Modal::None => {
            let in_preview = if term_width >= 100 {
                mouse.column >= (term_width as u32 * 60 / 100) as u16
            } else if term_width >= 60 {
                mouse.column >= term_width / 2
            } else {
                false
            };

            if in_preview {
                let tab = state.tab_mut();
                if delta > 0 {
                    tab.preview_scroll = tab.preview_scroll.saturating_add(1);
                } else {
                    tab.preview_scroll = tab.preview_scroll.saturating_sub(1);
                }
                Vec::new()
            } else {
                move_cursor(state, delta)
            }
        }
        Modal::Help { scroll } => {
            let next = if delta > 0 {
                scroll.saturating_add(1)
            } else {
                scroll.saturating_sub(1)
            };
            state.modal = Modal::Help { scroll: next };
            Vec::new()
        }
        Modal::Theme { cursor } => {
            let total = THEMES.len();
            let next = if delta > 0 {
                (cursor + 1) % total
            } else {
                (cursor + total - 1) % total
            };
            state.theme = &THEMES[next];
            state.modal = Modal::Theme { cursor: next };
            Vec::new()
        }
        Modal::Sort { cursor } => {
            const TOTAL_OPTIONS: usize = 6;
            let next = if delta > 0 {
                (cursor + 1) % TOTAL_OPTIONS
            } else {
                (cursor + TOTAL_OPTIONS - 1) % TOTAL_OPTIONS
            };
            state.modal = Modal::Sort { cursor: next };
            Vec::new()
        }
        Modal::SearchResults {
            query,
            results,
            cursor,
            loading,
        } if !results.is_empty() => {
            let next = if delta > 0 {
                (cursor + 1).min(results.len() - 1)
            } else {
                cursor.saturating_sub(1)
            };
            state.modal = Modal::SearchResults {
                query,
                results,
                cursor: next,
                loading,
            };
            Vec::new()
        }
        _ => Vec::new(),
    }
}

pub fn handle_key(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        state.should_quit = true;
        return Vec::new();
    }

    match state.modal.clone() {
        Modal::None => handle_normal_key(state, key),
        Modal::Help { scroll } => handle_help_key(state, key, scroll),
        Modal::Confirm(mutation) => handle_confirm_key(state, key, mutation),
        Modal::Input { kind, buffer } => handle_input_key(state, key, kind, buffer),
        Modal::Sort { cursor } => handle_sort_key(state, key, cursor),
        Modal::Theme { cursor } => handle_theme_key(state, key, cursor),
        Modal::SearchResults {
            query,
            results,
            cursor,
            loading,
        } => handle_search_results_key(state, key, query, results, cursor, loading),
    }
}

fn handle_normal_key(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

    match key.code {
        KeyCode::Char('q') => {
            state.should_quit = true;
            Vec::new()
        }
        KeyCode::Char('?') => {
            state.modal = Modal::Help { scroll: 0 };
            Vec::new()
        }
        KeyCode::Char('j') | KeyCode::Down => move_cursor(state, 1),
        KeyCode::Char('k') | KeyCode::Up => move_cursor(state, -1),
        KeyCode::Char('g') | KeyCode::Home => jump_cursor(state, 0),
        KeyCode::Char('G') | KeyCode::End => {
            let last = state.tab().visible_entries.len().saturating_sub(1);
            jump_cursor(state, last)
        }
        KeyCode::Char('d') if ctrl => move_cursor(state, 15),
        KeyCode::PageDown => move_cursor(state, 15),
        KeyCode::Char('u') if ctrl => move_cursor(state, -15),
        KeyCode::PageUp => move_cursor(state, -15),
        KeyCode::Char('J') => {
            state.tab_mut().preview_scroll = state.tab().preview_scroll.saturating_add(3);
            Vec::new()
        }
        KeyCode::Char('K') => {
            state.tab_mut().preview_scroll = state.tab().preview_scroll.saturating_sub(3);
            Vec::new()
        }
        KeyCode::Char('h') | KeyCode::Left => enter_parent(state),
        KeyCode::Char('l') | KeyCode::Right | KeyCode::Enter => enter_or_open(state),
        KeyCode::Char('o') => open_selected_in_editor(state),
        KeyCode::Char('~') => {
            if let Some(home) = dirs::home_dir() {
                navigate_to(state, home, None)
            } else {
                Vec::new()
            }
        }
        KeyCode::Char('-') => {
            if let Some(prev) = state.tab().prev_cwd.clone() {
                navigate_to(state, prev, None)
            } else {
                Vec::new()
            }
        }
        KeyCode::Char(' ') => {
            if let Some(entry) = state.tab().current_entry().cloned() {
                let tab = state.tab_mut();
                if !tab.selected.remove(&entry.path) {
                    tab.selected.insert(entry.path);
                }
            }
            move_cursor(state, 1)
        }
        KeyCode::Char('v') => {
            let tab = state.tab_mut();
            if tab.visual_anchor.is_some() {
                tab.visual_anchor = None;
                state.set_info("Visual mode off");
            } else if !tab.visible_entries.is_empty() {
                tab.visual_anchor = Some(tab.cursor);
                if let Some(entry) = tab.current_entry().cloned() {
                    tab.selected.insert(entry.path);
                }
                state.set_info("Visual selection mode");
            }
            Vec::new()
        }
        KeyCode::Char('a') if ctrl => {
            let tab = state.tab_mut();
            let all_paths: Vec<PathBuf> =
                tab.visible_entries.iter().map(|e| e.path.clone()).collect();
            for p in all_paths {
                tab.selected.insert(p);
            }
            let count = tab.selected.len();
            state.set_info(format!("Selected {count} item(s)"));
            Vec::new()
        }
        KeyCode::Esc => {
            let tab = state.tab_mut();
            let had_state =
                !tab.selected.is_empty() || tab.visual_anchor.is_some() || !tab.filter.is_empty();
            tab.selected.clear();
            tab.visual_anchor = None;
            if !tab.filter.is_empty() {
                let keep = tab.current_entry().map(|e| e.path.clone());
                tab.filter.clear();
                tab.apply_filter(keep);
            }
            state.notice = None;
            if had_state {
                request_preview_for_cursor(state)
            } else {
                Vec::new()
            }
        }
        KeyCode::Char('y') => {
            let paths = state.tab().target_paths();
            if paths.is_empty() {
                return Vec::new();
            }
            let count = paths.len();
            state.clipboard = Some(Clipboard {
                mode: ClipboardMode::Copy,
                paths,
            });
            state.tab_mut().selected.clear();
            state.tab_mut().visual_anchor = None;
            state.set_info(format!("Yanked {count} item(s) to clipboard"));
            Vec::new()
        }
        KeyCode::Char('x') => {
            let paths = state.tab().target_paths();
            if paths.is_empty() {
                return Vec::new();
            }
            let count = paths.len();
            state.clipboard = Some(Clipboard {
                mode: ClipboardMode::Cut,
                paths,
            });
            state.tab_mut().selected.clear();
            state.tab_mut().visual_anchor = None;
            state.set_info(format!("Cut {count} item(s) to clipboard"));
            Vec::new()
        }
        KeyCode::Char('p') => {
            if let Some(clipboard) = state.clipboard.clone() {
                let dest_dir = state.tab().cwd.clone();
                state.modal = Modal::Confirm(PendingMutation::Paste {
                    clipboard,
                    dest_dir,
                });
            } else {
                state.set_info("Clipboard is empty");
            }
            Vec::new()
        }
        KeyCode::Char('a') => {
            state.modal = Modal::Input {
                kind: InputKind::Create,
                buffer: String::new(),
            };
            Vec::new()
        }
        KeyCode::Char('r') => {
            if let Some(entry) = state.tab().current_entry().cloned() {
                state.modal = Modal::Input {
                    kind: InputKind::Rename { from: entry.path },
                    buffer: entry.name,
                };
            }
            Vec::new()
        }
        KeyCode::Char('d') => {
            let paths = state.tab().target_paths();
            if !paths.is_empty() {
                state.modal = Modal::Confirm(PendingMutation::Trash { paths });
            }
            Vec::new()
        }
        KeyCode::Char('D') => {
            let paths = state.tab().target_paths();
            if !paths.is_empty() {
                state.modal = Modal::Confirm(PendingMutation::DeletePermanent { paths });
            }
            Vec::new()
        }
        KeyCode::Char('f') => {
            let current = state.tab().filter.clone();
            state.modal = Modal::Input {
                kind: InputKind::Filter,
                buffer: current,
            };
            Vec::new()
        }
        KeyCode::Char('/') => {
            state.modal = Modal::Input {
                kind: InputKind::Find,
                buffer: String::new(),
            };
            Vec::new()
        }
        KeyCode::Char('s') => {
            state.modal = Modal::Input {
                kind: InputKind::Search,
                buffer: String::new(),
            };
            Vec::new()
        }
        KeyCode::Char('S') => {
            let idx = SortField::all()
                .iter()
                .position(|&f| f == state.sort.field)
                .unwrap_or(0);
            state.modal = Modal::Sort { cursor: idx };
            Vec::new()
        }
        KeyCode::Char('.') => {
            state.show_hidden = !state.show_hidden;
            state.config.show_hidden = state.show_hidden;
            let keep = state.tab().current_entry().map(|e| e.name.clone());
            let label = if state.show_hidden {
                "Showing hidden files"
            } else {
                "Hiding hidden files"
            };
            state.set_info(label);
            let mut effects = request_tab_reload(state, keep);
            effects.push(SideEffect::SaveConfig(state.config.clone()));
            effects
        }
        KeyCode::Char('t') => {
            let cwd = state.tab().cwd.clone();
            let id = state.next_tab_id;
            state.next_tab_id += 1;
            state.tabs.push(TabState::new(id, cwd));
            state.active_tab = state.tabs.len() - 1;
            state.set_info(format!("Opened tab {}", state.tabs.len()));
            request_tab_reload(state, None)
        }
        KeyCode::Char('w') if ctrl => {
            if state.tabs.len() > 1 {
                state.tabs.remove(state.active_tab);
                if state.active_tab >= state.tabs.len() {
                    state.active_tab = state.tabs.len() - 1;
                }
                request_preview_for_cursor(state)
            } else {
                state.set_info("Cannot close the last tab");
                Vec::new()
            }
        }
        KeyCode::Char('[') => {
            if state.tabs.len() > 1 {
                state.active_tab = if state.active_tab == 0 {
                    state.tabs.len() - 1
                } else {
                    state.active_tab - 1
                };
                request_preview_for_cursor(state)
            } else {
                Vec::new()
            }
        }
        KeyCode::Char(']') => {
            if state.tabs.len() > 1 {
                state.active_tab = (state.active_tab + 1) % state.tabs.len();
                request_preview_for_cursor(state)
            } else {
                Vec::new()
            }
        }
        KeyCode::Char(c @ '1'..='9') => {
            let idx = (c as usize) - ('1' as usize);
            if idx < state.tabs.len() && idx != state.active_tab {
                state.active_tab = idx;
                request_preview_for_cursor(state)
            } else {
                Vec::new()
            }
        }
        KeyCode::Char('T') => {
            let idx = THEMES
                .iter()
                .position(|t| t.name == state.theme.name)
                .unwrap_or(0);
            state.modal = Modal::Theme { cursor: idx };
            Vec::new()
        }
        KeyCode::Char('R') => {
            let keep = state.tab().current_entry().map(|e| e.name.clone());
            state.set_info("Refreshed directory");
            request_tab_reload(state, keep)
        }
        _ => Vec::new(),
    }
}

fn handle_help_key(state: &mut AppState, key: KeyEvent, scroll: usize) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') | KeyCode::Enter => {
            state.modal = Modal::None;
        }
        KeyCode::Char('j') | KeyCode::Down => {
            state.modal = Modal::Help {
                scroll: scroll.saturating_add(1),
            };
        }
        KeyCode::Char('k') | KeyCode::Up => {
            state.modal = Modal::Help {
                scroll: scroll.saturating_sub(1),
            };
        }
        _ => {}
    }
    Vec::new()
}

fn handle_confirm_key(
    state: &mut AppState,
    key: KeyEvent,
    mutation: PendingMutation,
) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Enter | KeyCode::Char('y') | KeyCode::Char('Y') => {
            state.modal = Modal::None;
            vec![SideEffect::ExecuteMutation(mutation)]
        }
        KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Char('q') => {
            state.modal = Modal::None;
            state.set_info("Cancelled");
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn handle_input_key(
    state: &mut AppState,
    key: KeyEvent,
    kind: InputKind,
    mut buffer: String,
) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc => {
            state.modal = Modal::None;
            Vec::new()
        }
        KeyCode::Backspace => {
            buffer.pop();
            if kind == InputKind::Filter {
                let keep = state.tab().current_entry().map(|e| e.path.clone());
                state.tab_mut().filter = buffer.clone();
                state.tab_mut().apply_filter(keep);
            }
            state.modal = Modal::Input { kind, buffer };
            if matches!(
                state.modal,
                Modal::Input {
                    kind: InputKind::Filter,
                    ..
                }
            ) {
                request_preview_for_cursor(state)
            } else {
                Vec::new()
            }
        }
        KeyCode::Enter => {
            state.modal = Modal::None;
            match kind {
                InputKind::Create => {
                    let trimmed = buffer.trim();
                    let name_only = trimmed.trim_end_matches('/');
                    if let Err(err) = validate_single_name(name_only) {
                        state.set_error(err.to_string());
                        return Vec::new();
                    }
                    let dir = state.tab().cwd.clone();
                    state.modal = Modal::Confirm(PendingMutation::Create {
                        dir,
                        raw_name: trimmed.to_string(),
                    });
                    Vec::new()
                }
                InputKind::Rename { from } => {
                    let trimmed = buffer.trim();
                    if let Err(err) = validate_single_name(trimmed) {
                        state.set_error(err.to_string());
                        return Vec::new();
                    }
                    state.modal = Modal::Confirm(PendingMutation::Rename {
                        from,
                        new_name: trimmed.to_string(),
                    });
                    Vec::new()
                }
                InputKind::Filter => {
                    let keep = state.tab().current_entry().map(|e| e.path.clone());
                    state.tab_mut().filter = buffer;
                    state.tab_mut().apply_filter(keep);
                    request_preview_for_cursor(state)
                }
                InputKind::Find => {
                    let needle = buffer.trim().to_lowercase();
                    if !needle.is_empty()
                        && let Some(idx) = state
                            .tab()
                            .visible_entries
                            .iter()
                            .position(|e| e.name.to_lowercase().contains(&needle))
                    {
                        return jump_cursor(state, idx);
                    }
                    state.set_info(format!("No match for '{buffer}'"));
                    Vec::new()
                }
                InputKind::Search => {
                    let query = buffer.trim().to_string();
                    if query.is_empty() {
                        return Vec::new();
                    }
                    let req_id = state.next_search_req();
                    let root = state.tab().cwd.clone();
                    state.modal = Modal::SearchResults {
                        query: query.clone(),
                        results: Vec::new(),
                        cursor: 0,
                        loading: true,
                    };
                    vec![SideEffect::RunSearch {
                        req_id,
                        root,
                        query,
                    }]
                }
            }
        }
        KeyCode::Char(c) => {
            if !key.modifiers.contains(KeyModifiers::CONTROL) {
                buffer.push(c);
                let is_filter = kind == InputKind::Filter;
                if is_filter {
                    let keep = state.tab().current_entry().map(|e| e.path.clone());
                    state.tab_mut().filter = buffer.clone();
                    state.tab_mut().apply_filter(keep);
                }
                state.modal = Modal::Input { kind, buffer };
                if is_filter {
                    return request_preview_for_cursor(state);
                }
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn handle_sort_key(state: &mut AppState, key: KeyEvent, cursor: usize) -> Vec<SideEffect> {
    const TOTAL_OPTIONS: usize = 6; // 4 fields + reverse + dirs_first
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => {
            state.modal = Modal::None;
            Vec::new()
        }
        KeyCode::Char('j') | KeyCode::Down => {
            state.modal = Modal::Sort {
                cursor: (cursor + 1) % TOTAL_OPTIONS,
            };
            Vec::new()
        }
        KeyCode::Char('k') | KeyCode::Up => {
            state.modal = Modal::Sort {
                cursor: (cursor + TOTAL_OPTIONS - 1) % TOTAL_OPTIONS,
            };
            Vec::new()
        }
        KeyCode::Enter => {
            let fields = SortField::all();
            if cursor < fields.len() {
                state.sort.field = fields[cursor];
                state.config.sort_field = state.sort.field;
            } else if cursor == 4 {
                state.sort.reverse = !state.sort.reverse;
                state.config.sort_reverse = state.sort.reverse;
            } else if cursor == 5 {
                state.sort.dirs_first = !state.sort.dirs_first;
                state.config.dirs_first = state.sort.dirs_first;
            }
            state.modal = Modal::None;

            let keep = state.tab().current_entry().map(|e| e.path.clone());
            let sort = state.sort;
            let tab = state.tab_mut();
            sort_entries(&mut tab.all_entries, sort);
            tab.apply_filter(keep);

            let mut effects = request_preview_for_cursor(state);
            effects.push(SideEffect::SaveConfig(state.config.clone()));
            effects
        }
        _ => Vec::new(),
    }
}

fn handle_theme_key(state: &mut AppState, key: KeyEvent, cursor: usize) -> Vec<SideEffect> {
    let total = THEMES.len();
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => {
            state.theme = theme_by_name(&state.config.theme);
            state.modal = Modal::None;
            Vec::new()
        }
        KeyCode::Char('j') | KeyCode::Down => {
            let next = (cursor + 1) % total;
            state.theme = &THEMES[next];
            state.modal = Modal::Theme { cursor: next };
            Vec::new()
        }
        KeyCode::Char('k') | KeyCode::Up => {
            let next = (cursor + total - 1) % total;
            state.theme = &THEMES[next];
            state.modal = Modal::Theme { cursor: next };
            Vec::new()
        }
        KeyCode::Enter => {
            let chosen = &THEMES[cursor];
            state.theme = chosen;
            state.config.theme = chosen.name.to_string();
            state.modal = Modal::None;
            state.set_info(format!("Theme switched to {}", chosen.name));
            vec![SideEffect::SaveConfig(state.config.clone())]
        }
        _ => Vec::new(),
    }
}

fn handle_search_results_key(
    state: &mut AppState,
    key: KeyEvent,
    query: String,
    results: Vec<crate::domain::entry::SearchResult>,
    cursor: usize,
    loading: bool,
) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => {
            state.modal = Modal::None;
            Vec::new()
        }
        KeyCode::Char('j') | KeyCode::Down if !results.is_empty() => {
            let next = (cursor + 1).min(results.len() - 1);
            state.modal = Modal::SearchResults {
                query,
                results,
                cursor: next,
                loading,
            };
            Vec::new()
        }
        KeyCode::Char('k') | KeyCode::Up if !results.is_empty() => {
            let next = cursor.saturating_sub(1);
            state.modal = Modal::SearchResults {
                query,
                results,
                cursor: next,
                loading,
            };
            Vec::new()
        }
        KeyCode::Enter => {
            if let Some(hit) = results.get(cursor).cloned() {
                state.modal = Modal::None;
                if hit.kind == crate::domain::entry::EntryKind::Directory {
                    return navigate_to(state, hit.path, None);
                } else if let Some(parent) = hit.path.parent() {
                    let select_name = hit.path.file_name().map(|n| n.to_string_lossy().to_string());
                    return navigate_to(state, parent.to_path_buf(), select_name);
                }
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn move_cursor(state: &mut AppState, delta: isize) -> Vec<SideEffect> {
    let len = state.tab().visible_entries.len();
    if len == 0 {
        return Vec::new();
    }
    let next = (state.tab().cursor as isize + delta).clamp(0, (len - 1) as isize) as usize;
    jump_cursor(state, next)
}

fn jump_cursor(state: &mut AppState, next: usize) -> Vec<SideEffect> {
    let tab = state.tab_mut();
    if tab.visible_entries.is_empty() {
        return Vec::new();
    }
    let clamped = next.min(tab.visible_entries.len() - 1);
    tab.cursor = clamped;
    if let Some(anchor) = tab.visual_anchor {
        let (lo, hi) = if anchor <= clamped {
            (anchor, clamped)
        } else {
            (clamped, anchor)
        };
        tab.selected.clear();
        for idx in lo..=hi {
            if let Some(entry) = tab.visible_entries.get(idx) {
                tab.selected.insert(entry.path.clone());
            }
        }
    }
    request_preview_for_cursor(state)
}

fn enter_parent(state: &mut AppState) -> Vec<SideEffect> {
    let cwd = state.tab().cwd.clone();
    let Some(parent) = cwd.parent().map(PathBuf::from) else {
        return Vec::new();
    };
    let select_name = cwd.file_name().map(|n| n.to_string_lossy().to_string());
    navigate_to(state, parent, select_name)
}

fn enter_or_open(state: &mut AppState) -> Vec<SideEffect> {
    let Some(entry) = state.tab().current_entry().cloned() else {
        return Vec::new();
    };
    if entry.is_dir() {
        navigate_to(state, entry.path, None)
    } else {
        vec![SideEffect::OpenEditor(entry.path)]
    }
}

fn open_selected_in_editor(state: &mut AppState) -> Vec<SideEffect> {
    let Some(entry) = state.tab().current_entry().cloned() else {
        return Vec::new();
    };
    if entry.is_dir() {
        navigate_to(state, entry.path, None)
    } else {
        vec![SideEffect::OpenEditor(entry.path)]
    }
}

pub fn navigate_to(
    state: &mut AppState,
    target: PathBuf,
    select_name: Option<String>,
) -> Vec<SideEffect> {
    let tab = state.tab_mut();
    if tab.cwd != target {
        tab.prev_cwd = Some(tab.cwd.clone());
        tab.cwd = target;
    }
    tab.filter.clear();
    tab.selected.clear();
    tab.visual_anchor = None;
    tab.cursor = 0;
    tab.preview_target = None;
    tab.preview = PreviewContent::Empty;
    tab.preview_scroll = 0;
    request_tab_reload(state, select_name)
}

pub fn handle_app_event(state: &mut AppState, event: AppEvent) -> Vec<SideEffect> {
    match event {
        AppEvent::DirLoaded {
            tab_id,
            req_id,
            path,
            select_name,
            result,
        } => {
            if req_id != state.dir_req_id {
                return Vec::new();
            }
            let Some(tab_idx) = state.tabs.iter().position(|t| t.id == tab_id) else {
                return Vec::new();
            };
            match result {
                Ok(entries) => {
                    let tab = &mut state.tabs[tab_idx];
                    if tab.cwd != path {
                        return Vec::new();
                    }
                    tab.loading_dir = false;
                    tab.all_entries = entries;
                    let keep_path = select_name.map(|n| path.join(n));
                    tab.apply_filter(keep_path);
                    if tab_idx == state.active_tab {
                        return request_preview_for_cursor(state);
                    }
                }
                Err(err) => {
                    state.tabs[tab_idx].loading_dir = false;
                    state.set_error(err);
                }
            }
            Vec::new()
        }
        AppEvent::ParentLoaded {
            tab_id,
            req_id,
            parent_path,
            result,
        } => {
            if req_id != state.dir_req_id {
                return Vec::new();
            }
            if let Some(tab) = state.tabs.iter_mut().find(|t| t.id == tab_id)
                && tab.cwd.parent() == Some(parent_path.as_path())
                && let Ok(entries) = result
            {
                tab.parent_entries = entries;
            }
            Vec::new()
        }
        AppEvent::PreviewLoaded {
            tab_id,
            req_id,
            target,
            result,
        } => {
            if req_id != state.preview_req_id {
                return Vec::new();
            }
            if let Some(tab) = state.tabs.iter_mut().find(|t| t.id == tab_id)
                && tab.preview_target.as_ref() == Some(&target)
            {
                tab.preview = match result {
                    Ok(content) => content,
                    Err(err) => PreviewContent::Error(err),
                };
            }
            Vec::new()
        }
        AppEvent::SearchFinished {
            req_id,
            query,
            result,
        } => {
            if req_id != state.search_req_id {
                return Vec::new();
            }
            if let Modal::SearchResults { .. } = state.modal {
                match result {
                    Ok(results) => {
                        state.modal = Modal::SearchResults {
                            query,
                            results,
                            cursor: 0,
                            loading: false,
                        };
                    }
                    Err(err) => {
                        state.modal = Modal::None;
                        state.set_error(err);
                    }
                }
            }
            Vec::new()
        }
        AppEvent::MutationFinished {
            summary,
            select_name,
            clear_clipboard,
        } => {
            if clear_clipboard {
                state.clipboard = None;
            }
            state.tab_mut().selected.clear();
            state.tab_mut().visual_anchor = None;
            match summary {
                Ok(msg) => {
                    state.set_info(msg);
                    request_tab_reload(state, select_name)
                }
                Err(err) => {
                    state.set_error(err);
                    Vec::new()
                }
            }
        }
    }
}
