use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::adapters::tui::theme::{MonoTheme, theme_by_name};
use crate::domain::config::AppConfig;
use crate::domain::entry::{
    Clipboard, ClipboardMode, FileEntry, PreviewContent, SearchResult, SortOrder,
};
use crate::usecase::manager::filter_entries;

pub const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone)]
pub struct TabState {
    pub id: usize,
    pub cwd: PathBuf,
    pub prev_cwd: Option<PathBuf>,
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
    pub loading_dir: bool,
}

impl TabState {
    pub fn new(id: usize, cwd: PathBuf) -> Self {
        Self {
            id,
            cwd,
            prev_cwd: None,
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
            loading_dir: true,
        }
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

    pub fn target_paths(&self) -> Vec<PathBuf> {
        if !self.selected.is_empty() {
            let mut paths: Vec<PathBuf> = self
                .visible_entries
                .iter()
                .filter(|e| self.selected.contains(&e.path))
                .map(|e| e.path.clone())
                .collect();
            if paths.is_empty() {
                paths.extend(self.selected.iter().cloned());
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
    Filter,
    Find,
    Search,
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
    Paste {
        clipboard: Clipboard,
        dest_dir: PathBuf,
    },
    Trash {
        paths: Vec<PathBuf>,
    },
    DeletePermanent {
        paths: Vec<PathBuf>,
    },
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
                format!(
                    "From: {}",
                    from.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| from.display().to_string())
                ),
                format!("To:   {}", new_name.trim()),
            ],
            PendingMutation::Paste {
                clipboard,
                dest_dir,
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
                for p in clipboard.paths.iter().take(5) {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.display().to_string());
                    lines.push(format!("  • {name}"));
                }
                if clipboard.paths.len() > 5 {
                    lines.push(format!("  … and {} more", clipboard.paths.len() - 5));
                }
                lines
            }
            PendingMutation::Trash { paths } => {
                let mut lines = vec![format!("Move {} item(s) to OS Trash?", paths.len())];
                for p in paths.iter().take(5) {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.display().to_string());
                    lines.push(format!("  • {name}"));
                }
                if paths.len() > 5 {
                    lines.push(format!("  … and {} more", paths.len() - 5));
                }
                lines
            }
            PendingMutation::DeletePermanent { paths } => {
                let mut lines = vec![format!(
                    "PERMANENTLY delete {} item(s)? This cannot be undone!",
                    paths.len()
                )];
                for p in paths.iter().take(5) {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.display().to_string());
                    lines.push(format!("  • {name}"));
                }
                if paths.len() > 5 {
                    lines.push(format!("  … and {} more", paths.len() - 5));
                }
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
        buffer: String,
    },
    Sort {
        cursor: usize,
    },
    Theme {
        cursor: usize,
    },
    SearchResults {
        query: String,
        results: Vec<SearchResult>,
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
    pub theme: &'static MonoTheme,
    pub config: AppConfig,
    pub modal: Modal,
    pub notice: Option<StatusNotice>,
    pub last_scroll: Option<(Instant, isize)>,
    pub should_quit: bool,
    pub dir_req_id: u64,
    pub preview_req_id: u64,
    pub search_req_id: u64,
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
            theme,
            config,
            modal: Modal::None,
            notice: None,
            last_scroll: None,
            should_quit: false,
            dir_req_id: 0,
            preview_req_id: 0,
            search_req_id: 0,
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
        self.dir_req_id
    }

    pub fn next_preview_req(&mut self) -> u64 {
        self.preview_req_id += 1;
        self.preview_req_id
    }

    pub fn next_search_req(&mut self) -> u64 {
        self.search_req_id += 1;
        self.search_req_id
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
