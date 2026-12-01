use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ratatui::layout::Rect;
use ratatui::text::Line;

use crate::adapters::tui::theme::{MonoTheme, theme_by_name};
use crate::domain::config::AppConfig;
use crate::domain::entry::{
    Clipboard, ClipboardMode, ConflictPolicy, ContentMatch, EntryDetails, FileEntry, GitRepoInfo,
    PreviewContent, SearchResult, SortOrder,
};
use crate::usecase::manager::filter_entries;

pub const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone)]
pub struct MarkdownCache {
    pub preview_version: u64,
    pub width: usize,
    pub theme_name: &'static str,
    pub lines: Vec<Line<'static>>,
}

#[derive(Debug, Clone, Default)]
pub struct LayoutSnapshot {
    pub tab_rects: Vec<(usize, Rect)>,
    pub parent_area: Option<Rect>,
    pub parent_offset: usize,
    pub current_area: Option<Rect>,
    pub current_offset: usize,
    pub preview_area: Option<Rect>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextInput {
    pub text: String,
    /// Byte index on a valid UTF-8 char boundary in `0..=text.len()`.
    pub cursor: usize,
}

impl TextInput {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let cursor = text.len();
        Self { text, cursor }
    }

    pub fn insert_char(&mut self, ch: char) {
        self.text.insert(self.cursor, ch);
        self.cursor += ch.len_utf8();
    }

    pub fn insert_str(&mut self, s: &str) {
        let clean: String = s.chars().filter(|&c| c != '\n' && c != '\r').collect();
        self.text.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let prev = self.prev_char_boundary();
        self.text.drain(prev..self.cursor);
        self.cursor = prev;
    }

    pub fn delete(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        let next = self.next_char_boundary();
        self.text.drain(self.cursor..next);
    }

    pub fn move_left(&mut self) {
        self.cursor = self.prev_char_boundary();
    }

    pub fn move_right(&mut self) {
        self.cursor = self.next_char_boundary();
    }

    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.text.len();
    }

    pub fn clear_to_start(&mut self) {
        self.text.drain(..self.cursor);
        self.cursor = 0;
    }

    pub fn clear_to_end(&mut self) {
        self.text.truncate(self.cursor);
    }

    pub fn delete_prev_word(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let before = &self.text[..self.cursor];
        let trimmed_end = before.trim_end_matches(char::is_whitespace).len();
        let word_start = before[..trimmed_end]
            .rfind(|c: char| c.is_whitespace() || c == '/' || c == '_' || c == '-' || c == '.')
            .map(|idx| idx + before[idx..].chars().next().map_or(1, char::len_utf8))
            .unwrap_or(0);
        self.text.drain(word_start..self.cursor);
        self.cursor = word_start;
    }

    fn prev_char_boundary(&self) -> usize {
        self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map(|(idx, _)| idx)
            .unwrap_or(0)
    }

    fn next_char_boundary(&self) -> usize {
        self.text[self.cursor..]
            .chars()
            .next()
            .map(|c| self.cursor + c.len_utf8())
            .unwrap_or(self.text.len())
    }
}

#[derive(Debug, Clone)]
pub struct TabState {
    pub id: usize,
    pub cwd: PathBuf,
    pub back_stack: Vec<PathBuf>,
    pub forward_stack: Vec<PathBuf>,
    pub parent_entries: Vec<FileEntry>,
    pub all_entries: Vec<FileEntry>,
    pub visible_entries: Vec<FileEntry>,
    pub cursor: usize,
    pub selected: HashSet<PathBuf>,
    pub visual_anchor: Option<usize>,
    pub filter: String,
    pub preview_target: Option<PathBuf>,
    pub preview: PreviewContent,
    pub preview_scroll: usize,
    pub pending_preview_line: Option<usize>,
    pub preview_version: u64,
    pub rendered_md_lines: Cell<usize>,
    pub markdown_cache: RefCell<Option<MarkdownCache>>,
    pub loading_dir: bool,
    pub expected_dir_req_id: u64,
    pub expected_preview_req_id: u64,
    pub needs_reload: bool,
    pub git_info: Option<GitRepoInfo>,
    pub dir_sizes: HashMap<PathBuf, u64>,
}

impl TabState {
    pub fn new(id: usize, cwd: PathBuf) -> Self {
        Self {
            id,
            cwd,
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            parent_entries: Vec::new(),
            all_entries: Vec::new(),
            visible_entries: Vec::new(),
            cursor: 0,
            selected: HashSet::new(),
            visual_anchor: None,
            filter: String::new(),
            preview_target: None,
            preview: PreviewContent::Empty,
            preview_scroll: 0,
            pending_preview_line: None,
            preview_version: 0,
            rendered_md_lines: Cell::new(0),
            markdown_cache: RefCell::new(None),
            loading_dir: true,
            expected_dir_req_id: 0,
            expected_preview_req_id: 0,
            needs_reload: false,
            git_info: None,
            dir_sizes: HashMap::new(),
        }
    }

    pub fn set_preview(&mut self, content: PreviewContent) {
        self.preview = content;
        self.preview_version = self.preview_version.wrapping_add(1);
        self.rendered_md_lines.set(0);
        *self.markdown_cache.borrow_mut() = None;
    }

    pub fn title(&self) -> String {
        self.cwd
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.cwd.display().to_string())
    }

    pub fn current_entry(&self) -> Option<&FileEntry> {
        self.visible_entries.get(self.cursor)
    }

    pub fn apply_filter(&mut self, keep_path: Option<PathBuf>) {
        self.visible_entries = filter_entries(&self.all_entries, &self.filter);
        if let Some(anchor) = self.visual_anchor
            && anchor >= self.visible_entries.len()
        {
            self.visual_anchor = None;
        }
        if let Some(target) = keep_path
            && let Some(idx) = self.visible_entries.iter().position(|e| e.path == target)
        {
            self.cursor = idx;
            return;
        }
        if self.visible_entries.is_empty() {
            self.cursor = 0;
        } else if self.cursor >= self.visible_entries.len() {
            self.cursor = self.visible_entries.len() - 1;
        }
    }

    pub fn scroll_preview(&mut self, delta: isize, markdown_raw: bool) {
        let max_scroll = match &self.preview {
            PreviewContent::Text {
                lines, language, ..
            } => {
                if language.eq_ignore_ascii_case("markdown") && !markdown_raw {
                    let rendered = self.rendered_md_lines.get();
                    if rendered > 0 {
                        rendered.saturating_sub(1)
                    } else {
                        lines.len().saturating_mul(4).saturating_sub(1)
                    }
                } else {
                    lines.len().saturating_sub(1)
                }
            }
            PreviewContent::Directory(entries) => entries.len().saturating_sub(1),
            PreviewContent::Archive { entries, .. } => entries.len().saturating_sub(1),
            _ => 0,
        };
        let next = if delta >= 0 {
            self.preview_scroll.saturating_add(delta as usize)
        } else {
            self.preview_scroll.saturating_sub(delta.unsigned_abs())
        };
        self.preview_scroll = next.min(max_scroll);
    }

    pub fn target_paths(&self) -> Vec<PathBuf> {
        if !self.selected.is_empty() {
            let mut paths: Vec<PathBuf> = self
                .all_entries
                .iter()
                .filter(|e| self.selected.contains(&e.path))
                .map(|e| e.path.clone())
                .collect();
            if paths.len() < self.selected.len() {
                let mut extras: Vec<PathBuf> = self
                    .selected
                    .iter()
                    .filter(|p| !paths.contains(p))
                    .cloned()
                    .collect();
                extras.sort();
                paths.extend(extras);
            }
            paths
        } else if let Some(entry) = self.current_entry() {
            vec![entry.path.clone()]
        } else {
            Vec::new()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputKind {
    Create,
    Rename { from: PathBuf },
    Filter { previous: String },
    Find,
    Search,
    ContentSearch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingMutation {
    Create {
        dir: PathBuf,
        raw_name: String,
    },
    Rename {
        from: PathBuf,
        new_name: String,
    },
    BulkRename {
        pairs: Vec<(PathBuf, String)>,
    },
    Paste {
        clipboard: Clipboard,
        dest_dir: PathBuf,
        policy: ConflictPolicy,
        conflicts: usize,
    },
    Trash {
        paths: Vec<PathBuf>,
    },
    DeletePermanent {
        paths: Vec<PathBuf>,
    },
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string())
}

fn append_path_summary(lines: &mut Vec<String>, paths: &[PathBuf]) {
    for p in paths.iter().take(5) {
        lines.push(format!("  • {}", display_name(p)));
    }
    if paths.len() > 5 {
        lines.push(format!("  … and {} more", paths.len() - 5));
    }
}

impl PendingMutation {
    pub fn title(&self) -> &'static str {
        match self {
            PendingMutation::Create { raw_name, .. } => {
                if raw_name.trim().ends_with('/') {
                    "Confirm Create Directory"
                } else {
                    "Confirm Create File"
                }
            }
            PendingMutation::Rename { .. } => "Confirm Rename",
            PendingMutation::BulkRename { .. } => "Confirm Bulk Rename",
            PendingMutation::Paste { clipboard, .. } => match clipboard.mode {
                ClipboardMode::Copy => "Confirm Copy",
                ClipboardMode::Cut => "Confirm Move",
            },
            PendingMutation::Trash { .. } => "Confirm Move to Trash",
            PendingMutation::DeletePermanent { .. } => "Confirm Permanent Delete",
        }
    }

    pub fn is_destructive(&self) -> bool {
        matches!(
            self,
            PendingMutation::Trash { .. } | PendingMutation::DeletePermanent { .. }
        )
    }

    pub fn description_lines(&self) -> Vec<String> {
        match self {
            PendingMutation::Create { dir, raw_name } => vec![
                format!("Create: {}", raw_name.trim()),
                format!("Inside: {}", dir.display()),
            ],
            PendingMutation::Rename { from, new_name } => vec![
                format!("From: {}", display_name(from)),
                format!("To:   {}", new_name.trim()),
            ],
            PendingMutation::BulkRename { pairs } => {
                let mut lines = vec![format!("Rename {} item(s):", pairs.len())];
                for (from, to) in pairs.iter().take(6) {
                    lines.push(format!("  • {} → {}", display_name(from), to.trim()));
                }
                if pairs.len() > 6 {
                    lines.push(format!("  … and {} more", pairs.len() - 6));
                }
                lines
            }
            PendingMutation::Paste {
                clipboard,
                dest_dir,
                policy,
                conflicts,
            } => {
                let verb = match clipboard.mode {
                    ClipboardMode::Copy => "Copy",
                    ClipboardMode::Cut => "Move",
                };
                let mut lines = vec![format!(
                    "{verb} {} item(s) to {}:",
                    clipboard.paths.len(),
                    dest_dir.display()
                )];
                append_path_summary(&mut lines, &clipboard.paths);
                if *conflicts > 0 {
                    lines.push(format!(
                        "⚠ {conflicts} conflict(s) · Policy [Tab]: {}",
                        policy.label()
                    ));
                }
                lines
            }
            PendingMutation::Trash { paths } => {
                let mut lines = vec![format!("Move {} item(s) to OS Trash?", paths.len())];
                append_path_summary(&mut lines, paths);
                lines
            }
            PendingMutation::DeletePermanent { paths } => {
                let mut lines = vec![format!(
                    "PERMANENTLY delete {} item(s)? This cannot be undone!",
                    paths.len()
                )];
                append_path_summary(&mut lines, paths);
                lines
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum Modal {
    None,
    Help {
        scroll: usize,
    },
    Confirm(PendingMutation),
    Input {
        kind: InputKind,
        input: TextInput,
    },
    Sort {
        cursor: usize,
    },
    Theme {
        cursor: usize,
    },
    Bookmarks {
        cursor: usize,
    },
    Info {
        details: Option<EntryDetails>,
        loading: bool,
    },
    SearchResults {
        query: String,
        results: Vec<SearchResult>,
        cursor: usize,
        loading: bool,
    },
    ContentSearchResults {
        query: String,
        results: Vec<ContentMatch>,
        cursor: usize,
        loading: bool,
    },
}

#[derive(Debug, Clone)]
pub struct StatusNotice {
    pub text: String,
    pub is_error: bool,
    pub expires_at: Instant,
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub tabs: Vec<TabState>,
    pub active_tab: usize,
    pub next_tab_id: usize,
    pub clipboard: Option<Clipboard>,
    pub sort: SortOrder,
    pub show_hidden: bool,
    pub markdown_raw: bool,
    pub theme: &'static MonoTheme,
    pub config: AppConfig,
    pub modal: Modal,
    pub notice: Option<StatusNotice>,
    pub last_scroll: Option<(Instant, isize)>,
    pub last_click: Option<(Instant, usize)>,
    pub layout: RefCell<LayoutSnapshot>,
    pub should_quit: bool,
    pub dir_req_id: u64,
    pub preview_req_id: u64,
    pub search_req_id: u64,
    pub details_req_id: u64,
}

impl AppState {
    pub fn new(start_dir: PathBuf, config: AppConfig) -> Self {
        let theme = theme_by_name(&config.theme);
        let sort = SortOrder {
            field: config.sort_field,
            reverse: config.sort_reverse,
            dirs_first: config.dirs_first,
        };
        let show_hidden = config.show_hidden;
        Self {
            tabs: vec![TabState::new(1, start_dir)],
            active_tab: 0,
            next_tab_id: 2,
            clipboard: None,
            sort,
            show_hidden,
            markdown_raw: false,
            theme,
            config,
            modal: Modal::None,
            notice: None,
            last_scroll: None,
            last_click: None,
            layout: RefCell::new(LayoutSnapshot::default()),
            should_quit: false,
            dir_req_id: 0,
            preview_req_id: 0,
            search_req_id: 0,
            details_req_id: 0,
        }
    }

    pub fn tab(&self) -> &TabState {
        &self.tabs[self.active_tab]
    }

    pub fn tab_mut(&mut self) -> &mut TabState {
        &mut self.tabs[self.active_tab]
    }

    pub fn next_dir_req(&mut self) -> u64 {
        self.dir_req_id += 1;
        let id = self.dir_req_id;
        self.tab_mut().expected_dir_req_id = id;
        id
    }

    pub fn next_preview_req(&mut self) -> u64 {
        self.preview_req_id += 1;
        let id = self.preview_req_id;
        self.tab_mut().expected_preview_req_id = id;
        id
    }

    pub fn next_search_req(&mut self) -> u64 {
        self.search_req_id += 1;
        self.search_req_id
    }

    pub fn next_details_req(&mut self) -> u64 {
        self.details_req_id += 1;
        self.details_req_id
    }

    pub fn set_info(&mut self, msg: impl Into<String>) {
        self.notice = Some(StatusNotice {
            text: msg.into(),
            is_error: false,
            expires_at: Instant::now() + Duration::from_secs(3),
        });
    }

    pub fn set_error(&mut self, msg: impl Into<String>) {
        self.notice = Some(StatusNotice {
            text: msg.into(),
            is_error: true,
            expires_at: Instant::now() + Duration::from_secs(5),
        });
    }

    pub fn clear_expired_notice(&mut self, now: Instant) {
        if let Some(notice) = &self.notice
            && now >= notice.expires_at
        {
            self.notice = None;
        }
    }
}
