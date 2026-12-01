use std::path::PathBuf;

use crate::domain::entry::{
    ContentMatch, EntryDetails, FileEntry, GitRepoInfo, PathStamp, PreviewContent, SearchResult,
};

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
    GitStatusLoaded {
        tab_id: usize,
        req_id: u64,
        path: PathBuf,
        info: Option<GitRepoInfo>,
    },
    SystemActionFinished {
        result: Result<String, String>,
    },
    DirSizeCalculated {
        tab_id: usize,
        path: PathBuf,
        size: u64,
    },
    DetailsLoaded {
        req_id: u64,
        result: Result<EntryDetails, String>,
    },
    ContentSearchFinished {
        req_id: u64,
        query: String,
        result: Result<Vec<ContentMatch>, String>,
    },
    AutoRefreshFinished {
        tab_id: usize,
        req_id: u64,
        path: PathBuf,
        dir_entries: Option<Vec<FileEntry>>,
        parent_path: Option<PathBuf>,
        parent_entries: Option<Vec<FileEntry>>,
        preview_target: Option<PathBuf>,
        preview_content: Option<PreviewContent>,
        cwd_stamp: Option<PathStamp>,
        parent_stamp: Option<PathStamp>,
        preview_stamp: Option<PathStamp>,
    },
}
