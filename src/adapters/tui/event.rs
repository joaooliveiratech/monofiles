use std::path::PathBuf;

use crate::domain::entry::{FileEntry, PreviewContent, SearchResult};

#[derive(Debug)]
pub enum AppEvent {
    DirLoaded {
        tab_id: usize,
        req_id: u64,
        path: PathBuf,
        select_name: Option<String>,
        result: Result<Vec<FileEntry>, String>,
    },
    ParentLoaded {
        tab_id: usize,
        req_id: u64,
        parent_path: PathBuf,
        result: Result<Vec<FileEntry>, String>,
    },
    PreviewLoaded {
        tab_id: usize,
        req_id: u64,
        target: PathBuf,
        result: Result<PreviewContent, String>,
    },
    SearchFinished {
        req_id: u64,
        query: String,
        result: Result<Vec<SearchResult>, String>,
    },
    MutationFinished {
        summary: Result<String, String>,
        select_name: Option<String>,
        clear_clipboard: bool,
    },
}
