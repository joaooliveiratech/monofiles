use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use crate::adapters::tui::event::AppEvent;
use crate::adapters::tui::modals::HELP_ROWS;
use crate::adapters::tui::state::{
    AppState, InputKind, Modal, PendingMutation, TabState, TextInput,
};
use crate::adapters::tui::theme::{THEMES, theme_by_name};
use crate::adapters::tui::view::preview_column_start;
use crate::domain::config::{AppConfig, Bookmark};
use crate::domain::entry::{
    Clipboard, ClipboardMode, ConflictPolicy, ContentMatch, EntryKind, PreviewContent,
    SearchResult, SortField,
};
use crate::usecase::manager::{sort_entries, validate_single_name};

const SORT_OPTION_COUNT: usize = 6;
const SCROLL_COALESCE_WINDOW: Duration = Duration::from_millis(65);
const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(400);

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
    OpenSystem(PathBuf),
    CopyToSystemClipboard {
        text: String,
        label: String,
    },
    LoadGitStatus {
        tab_id: usize,
        req_id: u64,
        path: PathBuf,
    },
    CalcDirSize {
        tab_id: usize,
        path: PathBuf,
    },
    LoadDetails {
        req_id: u64,
        path: PathBuf,
    },
    RunContentSearch {
        req_id: u64,
        root: PathBuf,
        query: String,
    },
    BulkRenameEdit(Vec<PathBuf>),
}

fn step_wrap(current: usize, delta: isize, total: usize) -> usize {
    if total == 0 {
        return 0;
    }
    if delta >= 0 {
        (current + (delta as usize % total)) % total
    } else {
        (current + total - (delta.unsigned_abs() % total)) % total
    }
}

fn clamp_help_scroll(scroll: usize, delta: isize) -> usize {
    let max_scroll = HELP_ROWS.len().saturating_sub(1);
    if delta >= 0 {
        scroll.saturating_add(delta as usize).min(max_scroll)
    } else {
        scroll.saturating_sub(delta.unsigned_abs())
    }
}

pub fn request_tab_reload(state: &mut AppState, select_name: Option<String>) -> Vec<SideEffect> {
    let req_id = state.next_dir_req();
    let tab = state.tab_mut();
    tab.loading_dir = true;
    tab.needs_reload = false;
    let tab_id = tab.id;
    let cwd = tab.cwd.clone();
    let parent = cwd.parent().map(PathBuf::from);
    if parent.is_none() {
        tab.parent_entries.clear();
    }

    let mut effects = vec![
        SideEffect::LoadDir {
            tab_id,
            req_id,
            path: cwd.clone(),
            select_name,
        },
        SideEffect::LoadGitStatus {
            tab_id,
            req_id,
            path: cwd,
        },
    ];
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
            tab.set_preview(PreviewContent::Loading);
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
            tab.set_preview(PreviewContent::Empty);
            tab.preview_scroll = 0;
            Vec::new()
        }
    }
}

pub fn handle_paste(state: &mut AppState, text: &str) -> Vec<SideEffect> {
    if let Modal::Input { kind, input } = &mut state.modal {
        input.insert_str(text);
        if matches!(kind, InputKind::Filter { .. }) {
            let buf = input.text.clone();
            return apply_live_filter(state, &buf);
        }
    }
    Vec::new()
}

pub fn handle_mouse(state: &mut AppState, mouse: MouseEvent, term_width: u16) -> Vec<SideEffect> {
    handle_mouse_at(state, mouse, term_width, Instant::now())
}

pub fn handle_mouse_at(
    state: &mut AppState,
    mouse: MouseEvent,
    term_width: u16,
    now: Instant,
) -> Vec<SideEffect> {
    if let MouseEventKind::Down(MouseButton::Left) = mouse.kind {
        return handle_left_click(state, mouse.column, mouse.row, now);
    }

    let delta: isize = match mouse.kind {
        MouseEventKind::ScrollDown => 1,
        MouseEventKind::ScrollUp => -1,
        _ => return Vec::new(),
    };

    if let Some((prev_time, prev_dir)) = state.last_scroll
        && prev_dir == delta
        && now.saturating_duration_since(prev_time) < SCROLL_COALESCE_WINDOW
    {
        return Vec::new();
    }
    state.last_scroll = Some((now, delta));

    match &mut state.modal {
        Modal::None => {
            let in_preview = preview_column_start(term_width)
                .is_some_and(|preview_x| mouse.column >= preview_x);

            if in_preview {
                let md_raw = state.markdown_raw;
                state.tab_mut().scroll_preview(delta, md_raw);
                Vec::new()
            } else {
                move_cursor(state, delta)
            }
        }
        Modal::Help { scroll } => {
            *scroll = clamp_help_scroll(*scroll, delta);
            Vec::new()
        }
        Modal::Theme { cursor } => {
            *cursor = step_wrap(*cursor, delta, THEMES.len());
            state.theme = &THEMES[*cursor];
            Vec::new()
        }
        Modal::Sort { cursor } => {
            *cursor = step_wrap(*cursor, delta, SORT_OPTION_COUNT);
            Vec::new()
        }
        Modal::Bookmarks { cursor } if !state.config.bookmarks.is_empty() => {
            *cursor = step_wrap(*cursor, delta, state.config.bookmarks.len());
            Vec::new()
        }
        Modal::SearchResults {
            results, cursor, ..
        } if !results.is_empty() => {
            *cursor = if delta > 0 {
                (*cursor + 1).min(results.len() - 1)
            } else {
                cursor.saturating_sub(1)
            };
            Vec::new()
        }
        Modal::ContentSearchResults {
            results, cursor, ..
        } if !results.is_empty() => {
            *cursor = if delta > 0 {
                (*cursor + 1).min(results.len() - 1)
            } else {
                cursor.saturating_sub(1)
            };
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn rect_contains(rect: ratatui::layout::Rect, col: u16, row: u16) -> bool {
    col >= rect.x
        && col < rect.x.saturating_add(rect.width)
        && row >= rect.y
        && row < rect.y.saturating_add(rect.height)
}

fn handle_left_click(state: &mut AppState, col: u16, row: u16, now: Instant) -> Vec<SideEffect> {
    if !matches!(state.modal, Modal::None) {
        return Vec::new();
    }

    let layout = state.layout.borrow().clone();

    // 1. Tab click in header
    for (tab_idx, rect) in &layout.tab_rects {
        if rect_contains(*rect, col, row) {
            if *tab_idx < state.tabs.len() && *tab_idx != state.active_tab {
                state.active_tab = *tab_idx;
                state.last_click = None;
                return activate_current_tab(state);
            }
            return Vec::new();
        }
    }

    // 2. Click inside active Files column
    if let Some(area) = layout.current_area
        && rect_contains(area, col, row)
    {
        let inner_top = area.y.saturating_add(1);
        let inner_bottom = area.y.saturating_add(area.height.saturating_sub(1));
        if row >= inner_top && row < inner_bottom {
            let clicked_idx = layout.current_offset + (row - inner_top) as usize;
            if clicked_idx < state.tab().visible_entries.len() {
                let is_double = state.last_click.is_some_and(|(prev_t, prev_idx)| {
                    prev_idx == clicked_idx
                        && now.saturating_duration_since(prev_t) <= DOUBLE_CLICK_WINDOW
                });
                state.last_click = Some((now, clicked_idx));
                if is_double {
                    state.last_click = None;
                    let _ = jump_cursor(state, clicked_idx);
                    return enter_or_open(state);
                }
                return jump_cursor(state, clicked_idx);
            }
        }
        return Vec::new();
    }

    // 3. Click inside Parent column -> navigate to clicked sibling dir or parent
    if let Some(area) = layout.parent_area
        && rect_contains(area, col, row)
    {
        state.last_click = None;
        let inner_top = area.y.saturating_add(1);
        let inner_bottom = area.y.saturating_add(area.height.saturating_sub(1));
        if row >= inner_top && row < inner_bottom {
            let clicked_idx = layout.parent_offset + (row - inner_top) as usize;
            if let Some(entry) = state.tab().parent_entries.get(clicked_idx).cloned() {
                if entry.is_dir() && entry.path != state.tab().cwd {
                    return navigate_to(state, entry.path, None);
                }
                if entry.path == state.tab().cwd {
                    return Vec::new();
                }
            }
        }
        return enter_parent(state);
    }

    Vec::new()
}

pub fn handle_key(state: &mut AppState, key: KeyEvent) -> Vec<SideEffect> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        state.should_quit = true;
        return Vec::new();
    }

    let modal = std::mem::replace(&mut state.modal, Modal::None);
    match modal {
        Modal::None => handle_normal_key(state, key),
        Modal::Help { scroll } => handle_help_key(state, key, scroll),
        Modal::Confirm(mutation) => handle_confirm_key(state, key, mutation),
        Modal::Input { kind, input } => handle_input_key(state, key, kind, input),
        Modal::Sort { cursor } => handle_sort_key(state, key, cursor),
        Modal::Theme { cursor } => handle_theme_key(state, key, cursor),
        Modal::Bookmarks { cursor } => handle_bookmarks_key(state, key, cursor),
        Modal::Info { details, loading } => handle_info_key(state, key, details, loading),
        Modal::SearchResults {
            query,
            results,
            cursor,
            loading,
        } => handle_search_results_key(state, key, query, results, cursor, loading),
        Modal::ContentSearchResults {
            query,
            results,
            cursor,
            loading,
        } => handle_content_search_results_key(state, key, query, results, cursor, loading),
    }
}

fn yank_or_cut(state: &mut AppState, mode: ClipboardMode, verb: &str) -> Vec<SideEffect> {
    let paths = state.tab().target_paths();
    if paths.is_empty() {
        return Vec::new();
    }
    let count = paths.len();
    state.clipboard = Some(Clipboard { mode, paths });
    let tab = state.tab_mut();
    tab.selected.clear();
    tab.visual_anchor = None;
    state.set_info(format!("{verb} {count} item(s) to clipboard"));
    Vec::new()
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
            let md_raw = state.markdown_raw;
            state.tab_mut().scroll_preview(3, md_raw);
            Vec::new()
        }
        KeyCode::Char('K') => {
            let md_raw = state.markdown_raw;
            state.tab_mut().scroll_preview(-3, md_raw);
            Vec::new()
        }
        KeyCode::Char('h') | KeyCode::Left => enter_parent(state),
        KeyCode::Char('l') | KeyCode::Right | KeyCode::Enter | KeyCode::Char('o') => {
            enter_or_open(state)
        }
        KeyCode::Char('O') => {
            if let Some(entry) = state.tab().current_entry().cloned() {
                vec![SideEffect::OpenSystem(entry.path)]
            } else {
                Vec::new()
            }
        }
        KeyCode::Char('Y') => {
            let paths = state.tab().target_paths();
            if paths.is_empty() {
                let cwd = state.tab().cwd.display().to_string();
                vec![SideEffect::CopyToSystemClipboard {
                    text: cwd,
                    label: "Copied directory path to clipboard".to_string(),
                }]
            } else {
                let count = paths.len();
                let text = paths
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join("\n");
                let label = if count == 1 {
                    "Copied path to system clipboard".to_string()
                } else {
                    format!("Copied {count} paths to system clipboard")
                };
                vec![SideEffect::CopyToSystemClipboard { text, label }]
            }
        }
        KeyCode::Char('b') => {
            state.modal = Modal::Bookmarks { cursor: 0 };
            Vec::new()
        }
        KeyCode::Char('B') => {
            let cwd = state.tab().cwd.clone();
            if let Some(idx) = state.config.bookmarks.iter().position(|b| b.path == cwd) {
                let removed = state.config.bookmarks.remove(idx);
                state.set_info(format!("Removed bookmark '{}'", removed.name));
            } else {
                let name = state.tab().title();
                state.config.bookmarks.push(Bookmark {
                    name: name.clone(),
                    path: cwd,
                });
                state.set_info(format!("Bookmarked '{name}'"));
            }
            vec![SideEffect::SaveConfig(state.config.clone())]
        }
        KeyCode::Char('~') => {
            if let Some(home) = dirs::home_dir() {
                navigate_to(state, home, None)
            } else {
                Vec::new()
            }
        }
        KeyCode::Char('-') | KeyCode::Char('H') => navigate_back(state),
        KeyCode::Char('L') => navigate_forward(state),
        KeyCode::Char('z') => {
            let tab = state.tab();
            let tab_id = tab.id;
            let targets: Vec<PathBuf> = if let Some(entry) = tab.current_entry()
                && entry.is_dir()
            {
                vec![entry.path.clone()]
            } else {
                tab.visible_entries
                    .iter()
                    .filter(|e| e.is_dir())
                    .map(|e| e.path.clone())
                    .collect()
            };
            if targets.is_empty() {
                state.set_info("No directories to measure");
                Vec::new()
            } else {
                state.set_info(format!("Calculating size for {} dir(s)…", targets.len()));
                targets
                    .into_iter()
                    .map(|path| SideEffect::CalcDirSize { tab_id, path })
                    .collect()
            }
        }
        KeyCode::Char('i') => {
            if let Some(entry) = state.tab().current_entry().cloned() {
                let req_id = state.next_details_req();
                state.modal = Modal::Info {
                    details: None,
                    loading: true,
                };
                vec![SideEffect::LoadDetails {
                    req_id,
                    path: entry.path,
                }]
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
            tab.selected.extend(all_paths);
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
        KeyCode::Char('y') => yank_or_cut(state, ClipboardMode::Copy, "Yanked"),
        KeyCode::Char('x') => yank_or_cut(state, ClipboardMode::Cut, "Cut"),
        KeyCode::Char('p') => {
            if let Some(clipboard) = state.clipboard.clone() {
                let dest_dir = state.tab().cwd.clone();
                let conflicts = clipboard
                    .paths
                    .iter()
                    .filter(|src| {
                        src.file_name().is_some_and(|name| {
                            let target = dest_dir.join(name);
                            target != **src
                                && state.tab().all_entries.iter().any(|e| e.path == target)
                        })
                    })
                    .count();
                state.modal = Modal::Confirm(PendingMutation::Paste {
                    clipboard,
                    dest_dir,
                    policy: ConflictPolicy::AutoRename,
                    conflicts,
                });
            } else {
                state.set_info("Clipboard is empty");
            }
            Vec::new()
        }
        KeyCode::Char('a') => {
            state.modal = Modal::Input {
                kind: InputKind::Create,
                input: TextInput::default(),
            };
            Vec::new()
        }
        KeyCode::Char('r') => {
            if state.tab().selected.len() > 1 {
                let paths = state.tab().target_paths();
                return vec![SideEffect::BulkRenameEdit(paths)];
            }
            if let Some(entry) = state.tab().current_entry().cloned() {
                state.modal = Modal::Input {
                    kind: InputKind::Rename { from: entry.path },
                    input: TextInput::new(entry.name),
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
        KeyCode::Char('f') if ctrl => {
            state.modal = Modal::Input {
                kind: InputKind::ContentSearch,
                input: TextInput::default(),
            };
            Vec::new()
        }
        KeyCode::Char('f') => {
            let current = state.tab().filter.clone();
            state.modal = Modal::Input {
                kind: InputKind::Filter {
                    previous: current.clone(),
                },
                input: TextInput::new(current),
            };
            Vec::new()
        }
        KeyCode::Char('/') => {
            state.modal = Modal::Input {
                kind: InputKind::Find,
                input: TextInput::default(),
            };
            Vec::new()
        }
        KeyCode::Char('s') => {
            state.modal = Modal::Input {
                kind: InputKind::Search,
                input: TextInput::default(),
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
            let active = state.active_tab;
            for (idx, tab) in state.tabs.iter_mut().enumerate() {
                if idx != active {
                    tab.needs_reload = true;
                }
            }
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
                activate_current_tab(state)
            } else {
                state.set_info("Cannot close the last tab");
                Vec::new()
            }
        }
        KeyCode::Char('[') => {
            if state.tabs.len() > 1 {
                state.active_tab = step_wrap(state.active_tab, -1, state.tabs.len());
                activate_current_tab(state)
            } else {
                Vec::new()
            }
        }
        KeyCode::Char(']') => {
            if state.tabs.len() > 1 {
                state.active_tab = step_wrap(state.active_tab, 1, state.tabs.len());
                activate_current_tab(state)
            } else {
                Vec::new()
            }
        }
        KeyCode::Char(c @ '1'..='9') => {
            let idx = (c as usize) - ('1' as usize);
            if idx < state.tabs.len() && idx != state.active_tab {
                state.active_tab = idx;
                activate_current_tab(state)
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
        KeyCode::Char('m') => {
            state.markdown_raw = !state.markdown_raw;
            state.tab_mut().preview_scroll = 0;
            let label = if state.markdown_raw {
                "Markdown preview: raw source"
            } else {
                "Markdown preview: rendered"
            };
            state.set_info(label);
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
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') | KeyCode::Enter => {}
        KeyCode::Char('j') | KeyCode::Down => {
            state.modal = Modal::Help {
                scroll: clamp_help_scroll(scroll, 1),
            };
        }
        KeyCode::Char('k') | KeyCode::Up => {
            state.modal = Modal::Help {
                scroll: clamp_help_scroll(scroll, -1),
            };
        }
        _ => {
            state.modal = Modal::Help { scroll };
        }
    }
    Vec::new()
}

fn handle_confirm_key(
    state: &mut AppState,
    key: KeyEvent,
    mut mutation: PendingMutation,
) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Tab | KeyCode::Char('c') => {
            if let PendingMutation::Paste { ref mut policy, .. } = mutation {
                *policy = policy.next();
            }
            state.modal = Modal::Confirm(mutation);
            Vec::new()
        }
        KeyCode::Enter | KeyCode::Char('y') | KeyCode::Char('Y') => {
            vec![SideEffect::ExecuteMutation(mutation)]
        }
        KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Char('q') => {
            state.set_info("Cancelled");
            Vec::new()
        }
        _ => {
            state.modal = Modal::Confirm(mutation);
            Vec::new()
        }
    }
}

fn apply_live_filter(state: &mut AppState, buffer: &str) -> Vec<SideEffect> {
    let keep = state.tab().current_entry().map(|e| e.path.clone());
    let tab = state.tab_mut();
    tab.filter = buffer.to_string();
    tab.apply_filter(keep);
    request_preview_for_cursor(state)
}

fn activate_current_tab(state: &mut AppState) -> Vec<SideEffect> {
    if state.tab().needs_reload {
        let keep = state.tab().current_entry().map(|e| e.name.clone());
        request_tab_reload(state, keep)
    } else {
        request_preview_for_cursor(state)
    }
}

fn handle_input_key(
    state: &mut AppState,
    key: KeyEvent,
    kind: InputKind,
    mut input: TextInput,
) -> Vec<SideEffect> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let is_filter = matches!(kind, InputKind::Filter { .. });

    match key.code {
        KeyCode::Esc => {
            if let InputKind::Filter { previous } = kind {
                return apply_live_filter(state, &previous);
            }
            Vec::new()
        }
        KeyCode::Left => {
            input.move_left();
            state.modal = Modal::Input { kind, input };
            Vec::new()
        }
        KeyCode::Right => {
            input.move_right();
            state.modal = Modal::Input { kind, input };
            Vec::new()
        }
        KeyCode::Home => {
            input.move_home();
            state.modal = Modal::Input { kind, input };
            Vec::new()
        }
        KeyCode::End => {
            input.move_end();
            state.modal = Modal::Input { kind, input };
            Vec::new()
        }
        KeyCode::Char('a') if ctrl => {
            input.move_home();
            state.modal = Modal::Input { kind, input };
            Vec::new()
        }
        KeyCode::Char('e') if ctrl => {
            input.move_end();
            state.modal = Modal::Input { kind, input };
            Vec::new()
        }
        KeyCode::Char('u') if ctrl => {
            input.clear_to_start();
            let effects = if is_filter {
                apply_live_filter(state, &input.text)
            } else {
                Vec::new()
            };
            state.modal = Modal::Input { kind, input };
            effects
        }
        KeyCode::Char('k') if ctrl => {
            input.clear_to_end();
            let effects = if is_filter {
                apply_live_filter(state, &input.text)
            } else {
                Vec::new()
            };
            state.modal = Modal::Input { kind, input };
            effects
        }
        KeyCode::Char('w') if ctrl => {
            input.delete_prev_word();
            let effects = if is_filter {
                apply_live_filter(state, &input.text)
            } else {
                Vec::new()
            };
            state.modal = Modal::Input { kind, input };
            effects
        }
        KeyCode::Backspace => {
            input.backspace();
            let effects = if is_filter {
                apply_live_filter(state, &input.text)
            } else {
                Vec::new()
            };
            state.modal = Modal::Input { kind, input };
            effects
        }
        KeyCode::Delete => {
            input.delete();
            let effects = if is_filter {
                apply_live_filter(state, &input.text)
            } else {
                Vec::new()
            };
            state.modal = Modal::Input { kind, input };
            effects
        }
        KeyCode::Enter => match kind {
            InputKind::Create => {
                let trimmed = input.text.trim();
                let name_only = trimmed.trim_end_matches('/');
                if let Err(err) = validate_single_name(name_only) {
                    state.set_error(err.to_string());
                    state.modal = Modal::Input { kind, input };
                    return Vec::new();
                }
                let dir = state.tab().cwd.clone();
                state.modal = Modal::Confirm(PendingMutation::Create {
                    dir,
                    raw_name: trimmed.to_string(),
                });
                Vec::new()
            }
            InputKind::Rename { ref from } => {
                let trimmed = input.text.trim();
                if let Err(err) = validate_single_name(trimmed) {
                    state.set_error(err.to_string());
                    state.modal = Modal::Input { kind, input };
                    return Vec::new();
                }
                state.modal = Modal::Confirm(PendingMutation::Rename {
                    from: from.clone(),
                    new_name: trimmed.to_string(),
                });
                Vec::new()
            }
            InputKind::Filter { .. } => apply_live_filter(state, &input.text),
            InputKind::Find => {
                let needle = input.text.trim().to_lowercase();
                if !needle.is_empty()
                    && let Some(idx) = state
                        .tab()
                        .visible_entries
                        .iter()
                        .position(|e| e.name.to_lowercase().contains(&needle))
                {
                    return jump_cursor(state, idx);
                }
                state.set_info(format!("No match for '{}'", input.text));
                Vec::new()
            }
            InputKind::Search => {
                let query = input.text.trim().to_string();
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
            InputKind::ContentSearch => {
                let query = input.text.trim().to_string();
                if query.is_empty() {
                    return Vec::new();
                }
                let req_id = state.next_search_req();
                let root = state.tab().cwd.clone();
                state.modal = Modal::ContentSearchResults {
                    query: query.clone(),
                    results: Vec::new(),
                    cursor: 0,
                    loading: true,
                };
                vec![SideEffect::RunContentSearch {
                    req_id,
                    root,
                    query,
                }]
            }
        },
        KeyCode::Char(c) if !ctrl => {
            input.insert_char(c);
            let effects = if is_filter {
                apply_live_filter(state, &input.text)
            } else {
                Vec::new()
            };
            state.modal = Modal::Input { kind, input };
            effects
        }
        _ => {
            state.modal = Modal::Input { kind, input };
            Vec::new()
        }
    }
}

fn handle_sort_key(state: &mut AppState, key: KeyEvent, cursor: usize) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => Vec::new(),
        KeyCode::Char('j') | KeyCode::Down => {
            state.modal = Modal::Sort {
                cursor: step_wrap(cursor, 1, SORT_OPTION_COUNT),
            };
            Vec::new()
        }
        KeyCode::Char('k') | KeyCode::Up => {
            state.modal = Modal::Sort {
                cursor: step_wrap(cursor, -1, SORT_OPTION_COUNT),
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

            let sort = state.sort;
            for tab in &mut state.tabs {
                let keep = tab.current_entry().map(|e| e.path.clone());
                sort_entries(&mut tab.all_entries, sort);
                sort_entries(&mut tab.parent_entries, sort);
                if let PreviewContent::Directory(ref mut entries) = tab.preview {
                    sort_entries(entries, sort);
                }
                tab.apply_filter(keep);
            }

            let mut effects = request_preview_for_cursor(state);
            effects.push(SideEffect::SaveConfig(state.config.clone()));
            effects
        }
        _ => {
            state.modal = Modal::Sort { cursor };
            Vec::new()
        }
    }
}

fn handle_theme_key(state: &mut AppState, key: KeyEvent, cursor: usize) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => {
            state.theme = theme_by_name(&state.config.theme);
            Vec::new()
        }
        KeyCode::Char('j') | KeyCode::Down => {
            let next = step_wrap(cursor, 1, THEMES.len());
            state.theme = &THEMES[next];
            state.modal = Modal::Theme { cursor: next };
            Vec::new()
        }
        KeyCode::Char('k') | KeyCode::Up => {
            let next = step_wrap(cursor, -1, THEMES.len());
            state.theme = &THEMES[next];
            state.modal = Modal::Theme { cursor: next };
            Vec::new()
        }
        KeyCode::Enter => {
            let chosen = &THEMES[cursor];
            state.theme = chosen;
            state.config.theme = chosen.name.to_string();
            state.set_info(format!("Theme switched to {}", chosen.name));
            vec![SideEffect::SaveConfig(state.config.clone())]
        }
        _ => {
            state.modal = Modal::Theme { cursor };
            Vec::new()
        }
    }
}

fn handle_bookmarks_key(state: &mut AppState, key: KeyEvent, cursor: usize) -> Vec<SideEffect> {
    let total = state.config.bookmarks.len();
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('b') => Vec::new(),
        KeyCode::Char('j') | KeyCode::Down if total > 0 => {
            state.modal = Modal::Bookmarks {
                cursor: step_wrap(cursor, 1, total),
            };
            Vec::new()
        }
        KeyCode::Char('k') | KeyCode::Up if total > 0 => {
            state.modal = Modal::Bookmarks {
                cursor: step_wrap(cursor, -1, total),
            };
            Vec::new()
        }
        KeyCode::Enter if total > 0 => {
            if let Some(bm) = state.config.bookmarks.get(cursor).cloned() {
                return navigate_to(state, bm.path, None);
            }
            Vec::new()
        }
        KeyCode::Char('d') | KeyCode::Backspace | KeyCode::Delete if total > 0 => {
            let idx = cursor.min(total - 1);
            let removed = state.config.bookmarks.remove(idx);
            state.set_info(format!("Removed bookmark '{}'", removed.name));
            let new_len = state.config.bookmarks.len();
            if new_len > 0 {
                state.modal = Modal::Bookmarks {
                    cursor: idx.min(new_len - 1),
                };
            }
            vec![SideEffect::SaveConfig(state.config.clone())]
        }
        _ => {
            state.modal = Modal::Bookmarks { cursor };
            Vec::new()
        }
    }
}

fn handle_info_key(
    state: &mut AppState,
    key: KeyEvent,
    details: Option<crate::domain::entry::EntryDetails>,
    loading: bool,
) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('i') | KeyCode::Enter => Vec::new(),
        _ => {
            state.modal = Modal::Info { details, loading };
            Vec::new()
        }
    }
}

fn handle_content_search_results_key(
    state: &mut AppState,
    key: KeyEvent,
    query: String,
    results: Vec<ContentMatch>,
    cursor: usize,
    loading: bool,
) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => Vec::new(),
        KeyCode::Char('j') | KeyCode::Down if !results.is_empty() => {
            let next = (cursor + 1).min(results.len() - 1);
            state.modal = Modal::ContentSearchResults {
                query,
                results,
                cursor: next,
                loading,
            };
            Vec::new()
        }
        KeyCode::Char('k') | KeyCode::Up if !results.is_empty() => {
            let next = cursor.saturating_sub(1);
            state.modal = Modal::ContentSearchResults {
                query,
                results,
                cursor: next,
                loading,
            };
            Vec::new()
        }
        KeyCode::Enter => {
            if let Some(hit) = results.get(cursor).cloned()
                && let Some(parent) = hit.path.parent()
            {
                let select_name = hit
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string());
                let target_line = hit.line_number.saturating_sub(1);
                let effects = navigate_to(state, parent.to_path_buf(), select_name);
                state.tab_mut().pending_preview_line = Some(target_line);
                return effects;
            }
            Vec::new()
        }
        _ => {
            state.modal = Modal::ContentSearchResults {
                query,
                results,
                cursor,
                loading,
            };
            Vec::new()
        }
    }
}

fn handle_search_results_key(
    state: &mut AppState,
    key: KeyEvent,
    query: String,
    results: Vec<SearchResult>,
    cursor: usize,
    loading: bool,
) -> Vec<SideEffect> {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => Vec::new(),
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
                if hit.kind == EntryKind::Directory {
                    return navigate_to(state, hit.path, None);
                } else if let Some(parent) = hit.path.parent() {
                    let select_name = hit
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string());
                    return navigate_to(state, parent.to_path_buf(), select_name);
                }
            }
            Vec::new()
        }
        _ => {
            state.modal = Modal::SearchResults {
                query,
                results,
                cursor,
                loading,
            };
            Vec::new()
        }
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

pub fn navigate_to(
    state: &mut AppState,
    target: PathBuf,
    select_name: Option<String>,
) -> Vec<SideEffect> {
    let tab = state.tab_mut();
    if tab.cwd != target {
        tab.back_stack.push(tab.cwd.clone());
        if tab.back_stack.len() > 64 {
            tab.back_stack.remove(0);
        }
        tab.forward_stack.clear();
        tab.cwd = target;
    }
    reset_tab_view_for_navigation(tab);
    request_tab_reload(state, select_name)
}

fn navigate_back(state: &mut AppState) -> Vec<SideEffect> {
    let Some(prev) = state.tab_mut().back_stack.pop() else {
        return Vec::new();
    };
    let tab = state.tab_mut();
    tab.forward_stack.push(tab.cwd.clone());
    tab.cwd = prev;
    reset_tab_view_for_navigation(tab);
    request_tab_reload(state, None)
}

fn navigate_forward(state: &mut AppState) -> Vec<SideEffect> {
    let Some(next) = state.tab_mut().forward_stack.pop() else {
        return Vec::new();
    };
    let tab = state.tab_mut();
    tab.back_stack.push(tab.cwd.clone());
    tab.cwd = next;
    reset_tab_view_for_navigation(tab);
    request_tab_reload(state, None)
}

fn reset_tab_view_for_navigation(tab: &mut TabState) {
    tab.filter.clear();
    tab.selected.clear();
    tab.visual_anchor = None;
    tab.cursor = 0;
    tab.preview_target = None;
    tab.set_preview(PreviewContent::Empty);
    tab.preview_scroll = 0;
    tab.pending_preview_line = None;
    tab.dir_sizes.clear();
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
            let Some(tab_idx) = state.tabs.iter().position(|t| t.id == tab_id) else {
                return Vec::new();
            };
            if req_id != state.tabs[tab_idx].expected_dir_req_id {
                return Vec::new();
            }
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
            if let Some(tab) = state.tabs.iter_mut().find(|t| t.id == tab_id)
                && req_id == tab.expected_dir_req_id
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
            let md_raw = state.markdown_raw;
            if let Some(tab) = state.tabs.iter_mut().find(|t| t.id == tab_id)
                && req_id == tab.expected_preview_req_id
                && tab.preview_target.as_ref() == Some(&target)
            {
                let content = match result {
                    Ok(content) => content,
                    Err(err) => PreviewContent::Error(err),
                };
                tab.set_preview(content);
                if let Some(line) = tab.pending_preview_line.take() {
                    tab.preview_scroll = 0;
                    tab.scroll_preview(line as isize, md_raw);
                }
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
        AppEvent::GitStatusLoaded {
            tab_id,
            req_id,
            path,
            info,
        } => {
            if let Some(tab) = state.tabs.iter_mut().find(|t| t.id == tab_id)
                && req_id == tab.expected_dir_req_id
                && tab.cwd == path
            {
                tab.git_info = info;
            }
            Vec::new()
        }
        AppEvent::SystemActionFinished { result } => {
            match result {
                Ok(msg) => state.set_info(msg),
                Err(err) => state.set_error(err),
            }
            Vec::new()
        }
        AppEvent::DirSizeCalculated { tab_id, path, size } => {
            if let Some(tab) = state.tabs.iter_mut().find(|t| t.id == tab_id) {
                tab.dir_sizes.insert(path, size);
            }
            Vec::new()
        }
        AppEvent::DetailsLoaded { req_id, result } => {
            if req_id != state.details_req_id {
                return Vec::new();
            }
            if let Modal::Info { .. } = state.modal {
                match result {
                    Ok(details) => {
                        state.modal = Modal::Info {
                            details: Some(details),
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
        AppEvent::ContentSearchFinished {
            req_id,
            query,
            result,
        } => {
            if req_id != state.search_req_id {
                return Vec::new();
            }
            if let Modal::ContentSearchResults { .. } = state.modal {
                match result {
                    Ok(results) => {
                        state.modal = Modal::ContentSearchResults {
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
            let tab = state.tab_mut();
            tab.selected.clear();
            tab.visual_anchor = None;
            match summary {
                Ok(msg) => {
                    state.set_info(msg);
                    request_tab_reload(state, select_name)
                }
                Err(err) => {
                    state.set_error(err);
                    let keep = state.tab().current_entry().map(|e| e.name.clone());
                    request_tab_reload(state, keep)
                }
            }
        }
        AppEvent::AutoRefreshFinished {
            tab_id,
            req_id,
            path,
            dir_entries,
            parent_path,
            parent_entries,
            preview_target,
            preview_content,
            ..
        } => {
            let Some(tab_idx) = state.tabs.iter().position(|t| t.id == tab_id) else {
                return Vec::new();
            };
            if req_id != state.tabs[tab_idx].expected_dir_req_id {
                return Vec::new();
            }
            if state.tabs[tab_idx].cwd != path {
                return Vec::new();
            }

            let mut need_preview_reload = false;

            if let Some(entries) = dir_entries {
                let tab = &mut state.tabs[tab_idx];
                if tab.all_entries != entries {
                    let keep_path = tab.current_entry().map(|e| e.path.clone());
                    tab.all_entries = entries;
                    {
                        let existing: HashSet<&Path> =
                            tab.all_entries.iter().map(|e| e.path.as_path()).collect();
                        tab.selected.retain(|p| existing.contains(p.as_path()));
                    }
                    tab.apply_filter(keep_path);
                    let new_current = tab.current_entry().map(|e| e.path.clone());
                    if new_current != tab.preview_target {
                        need_preview_reload = true;
                    }
                }
            }

            if let (Some(pp), Some(p_entries)) = (parent_path, parent_entries) {
                let tab = &mut state.tabs[tab_idx];
                if tab.cwd.parent() == Some(pp.as_path()) && tab.parent_entries != p_entries {
                    tab.parent_entries = p_entries;
                }
            }

            if !need_preview_reload
                && let (Some(pt), Some(content)) = (preview_target, preview_content)
            {
                let md_raw = state.markdown_raw;
                let tab = &mut state.tabs[tab_idx];
                if tab.preview_target.as_ref() == Some(&pt) && tab.preview != content {
                    tab.set_preview(content);
                    tab.scroll_preview(0, md_raw);
                }
            }

            if need_preview_reload && tab_idx == state.active_tab {
                return request_preview_for_cursor(state);
            }
            Vec::new()
        }
    }
}
