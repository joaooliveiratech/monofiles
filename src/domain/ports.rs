use std::path::Path;

use crate::domain::config::AppConfig;
use crate::domain::entry::{FileEntry, PathStamp, PreviewContent, SearchResult};
use crate::domain::error::DomainError;

pub trait FsPort: Send + Sync {
    fn path_exists(&self, path: &Path) -> bool;

    fn path_stamp(&self, path: &Path) -> Result<PathStamp, DomainError>;

    fn list_dir(&self, path: &Path, show_hidden: bool) -> Result<Vec<FileEntry>, DomainError>;

    fn load_preview(
        &self,
        path: &Path,
        max_lines: usize,
        show_hidden: bool,
    ) -> Result<PreviewContent, DomainError>;

    fn create_file(&self, path: &Path) -> Result<(), DomainError>;
    fn create_dir(&self, path: &Path) -> Result<(), DomainError>;
    fn rename(&self, from: &Path, to: &Path) -> Result<(), DomainError>;
    fn copy_path(&self, from: &Path, to: &Path) -> Result<(), DomainError>;
    fn move_path(&self, from: &Path, to: &Path) -> Result<(), DomainError>;
    fn trash_path(&self, path: &Path) -> Result<(), DomainError>;
    fn delete_permanent(&self, path: &Path) -> Result<(), DomainError>;

    fn search_recursive(
        &self,
        root: &Path,
        query: &str,
        show_hidden: bool,
        limit: usize,
    ) -> Result<Vec<SearchResult>, DomainError>;
}

pub trait ConfigPort: Send + Sync {
    fn load(&self) -> Result<AppConfig, DomainError>;
    fn save(&self, config: &AppConfig) -> Result<(), DomainError>;
}
