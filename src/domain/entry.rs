use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitFileStatus {
    Modified,
    Added,
    Untracked,
    Renamed,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRepoInfo {
    pub branch: String,
    pub statuses: HashMap<PathBuf, GitFileStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Directory,
    File,
    Symlink,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathStamp {
    pub modified: Option<SystemTime>,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub is_hidden: bool,
    pub is_executable: bool,
    pub is_symlink: bool,
    pub symlink_target: Option<PathBuf>,
    pub permissions_mode: Option<u32>,
    pub extension: Option<String>,
}

impl FileEntry {
    pub fn is_dir(&self) -> bool {
        self.kind == EntryKind::Directory
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SortField {
    #[default]
    Name,
    Size,
    Modified,
    Extension,
}

impl SortField {
    pub fn label(self) -> &'static str {
        match self {
            SortField::Name => "Name",
            SortField::Size => "Size",
            SortField::Modified => "Modified",
            SortField::Extension => "Extension",
        }
    }

    pub fn all() -> [SortField; 4] {
        [
            SortField::Name,
            SortField::Size,
            SortField::Modified,
            SortField::Extension,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortOrder {
    pub field: SortField,
    pub reverse: bool,
    pub dirs_first: bool,
}

impl Default for SortOrder {
    fn default() -> Self {
        Self {
            field: SortField::Name,
            reverse: false,
            dirs_first: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictPolicy {
    #[default]
    AutoRename,
    Skip,
    Overwrite,
}

impl ConflictPolicy {
    pub fn next(self) -> Self {
        match self {
            ConflictPolicy::AutoRename => ConflictPolicy::Skip,
            ConflictPolicy::Skip => ConflictPolicy::Overwrite,
            ConflictPolicy::Overwrite => ConflictPolicy::AutoRename,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ConflictPolicy::AutoRename => "Auto-rename",
            ConflictPolicy::Skip => "Skip existing",
            ConflictPolicy::Overwrite => "Overwrite",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentMatch {
    pub path: PathBuf,
    pub rel_path: String,
    pub line_number: usize,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryDetails {
    pub path: PathBuf,
    pub kind: EntryKind,
    pub size: u64,
    pub permissions_mode: Option<u32>,
    pub is_symlink: bool,
    pub symlink_target: Option<PathBuf>,
    pub created: Option<SystemTime>,
    pub modified: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
    pub sha256: Option<String>,
    pub item_count: Option<usize>,
}

pub type Rgb = (u8, u8, u8);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRow {
    pub cells: Vec<(Rgb, Rgb)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardMode {
    Copy,
    Cut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clipboard {
    pub mode: ClipboardMode,
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewSpan {
    pub text: String,
    pub fg: Option<(u8, u8, u8)>,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewLine {
    pub spans: Vec<PreviewSpan>,
}

impl PreviewLine {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            spans: vec![PreviewSpan {
                text: text.into(),
                fg: None,
                bold: false,
                italic: false,
            }],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewContent {
    Empty,
    Loading,
    Directory(Vec<FileEntry>),
    Text {
        lines: Vec<PreviewLine>,
        truncated: bool,
        total_lines: usize,
        language: String,
    },
    Binary {
        size: u64,
        mime_hint: String,
    },
    Image {
        width: u32,
        height: u32,
        size: u64,
        format: String,
        rows: Vec<ImageRow>,
    },
    Archive {
        format: String,
        entries: Vec<String>,
        truncated: bool,
        total_entries: usize,
    },
    BrokenSymlink {
        target: Option<PathBuf>,
    },
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub path: PathBuf,
    pub rel_path: String,
    pub kind: EntryKind,
    pub size: u64,
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "K", "M", "G", "T"];
    if bytes < 1024 {
        return format!("{bytes}B");
    }
    let mut val = bytes as f64;
    let mut unit_idx = 0;
    while val >= 1024.0 && unit_idx < UNITS.len() - 1 {
        val /= 1024.0;
        unit_idx += 1;
    }
    if val >= 100.0 {
        format!("{val:.0}{}", UNITS[unit_idx])
    } else {
        format!("{val:.1}{}", UNITS[unit_idx])
    }
}

pub fn format_permissions(mode: Option<u32>, is_dir: bool, is_symlink: bool) -> String {
    let Some(m) = mode else {
        return "----------".to_string();
    };
    let lead = if is_symlink {
        'l'
    } else if is_dir {
        'd'
    } else {
        '-'
    };
    let flags = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    let mut out = String::with_capacity(10);
    out.push(lead);
    for (bit, ch) in flags {
        out.push(if m & bit != 0 { ch } else { '-' });
    }
    out
}
