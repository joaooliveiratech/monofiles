pub mod preview;

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use walkdir::WalkDir;

use crate::domain::entry::{EntryKind, FileEntry, PreviewContent, SearchResult};
use crate::domain::error::DomainError;
use crate::domain::ports::FsPort;

#[derive(Debug, Default, Clone)]
pub struct LocalFsAdapter;

impl LocalFsAdapter {
    pub fn new() -> Self {
        Self
    }

    fn map_io_err(path: &Path, err: std::io::Error) -> DomainError {
        match err.kind() {
            ErrorKind::NotFound => DomainError::NotFound(path.display().to_string()),
            ErrorKind::PermissionDenied => {
                DomainError::PermissionDenied(path.display().to_string())
            }
            ErrorKind::AlreadyExists => DomainError::AlreadyExists(path.display().to_string()),
            _ => DomainError::Io(format!("{}: {err}", path.display())),
        }
    }

    fn entry_kind(is_dir: bool, is_file: bool, is_symlink: bool) -> EntryKind {
        if is_dir {
            EntryKind::Directory
        } else if is_file {
            EntryKind::File
        } else if is_symlink {
            EntryKind::Symlink
        } else {
            EntryKind::Other
        }
    }

    fn exists_including_broken_symlink(path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok()
    }

    fn build_entry(path: PathBuf) -> Result<FileEntry, DomainError> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());

        let symlink_meta = fs::symlink_metadata(&path).map_err(|e| Self::map_io_err(&path, e))?;
        let is_symlink = symlink_meta.file_type().is_symlink();
        let symlink_target = if is_symlink {
            fs::read_link(&path).ok()
        } else {
            None
        };

        let effective_meta = if is_symlink {
            fs::metadata(&path).unwrap_or_else(|_| symlink_meta.clone())
        } else {
            symlink_meta
        };

        let kind = Self::entry_kind(
            effective_meta.is_dir(),
            effective_meta.is_file(),
            is_symlink,
        );

        #[cfg(unix)]
        let (permissions_mode, is_executable) = {
            use std::os::unix::fs::PermissionsExt;
            let mode = effective_meta.permissions().mode();
            (Some(mode), kind == EntryKind::File && (mode & 0o111 != 0))
        };

        #[cfg(not(unix))]
        let (permissions_mode, is_executable) = (None, false);

        let extension = if kind == EntryKind::Directory {
            None
        } else {
            path.extension().and_then(|e| e.to_str()).map(String::from)
        };

        Ok(FileEntry {
            is_hidden: name.starts_with('.'),
            name,
            path,
            kind,
            size: effective_meta.len(),
            modified: effective_meta.modified().ok(),
            is_executable,
            is_symlink,
            symlink_target,
            permissions_mode,
            extension,
        })
    }

    fn copy_recursive(src: &Path, dst: &Path) -> Result<(), DomainError> {
        if Self::exists_including_broken_symlink(dst) {
            return Err(DomainError::AlreadyExists(dst.display().to_string()));
        }
        if dst.starts_with(src) {
            return Err(DomainError::InvalidName(format!(
                "cannot copy '{}' into itself",
                src.display()
            )));
        }
        let meta = fs::symlink_metadata(src).map_err(|e| Self::map_io_err(src, e))?;
        if meta.file_type().is_symlink() {
            #[cfg(unix)]
            {
                let target = fs::read_link(src).map_err(|e| Self::map_io_err(src, e))?;
                std::os::unix::fs::symlink(target, dst).map_err(|e| Self::map_io_err(dst, e))?;
                return Ok(());
            }
            #[cfg(not(unix))]
            {
                fs::copy(src, dst).map_err(|e| Self::map_io_err(dst, e))?;
                return Ok(());
            }
        }
        if meta.is_dir() {
            fs::create_dir_all(dst).map_err(|e| Self::map_io_err(dst, e))?;
            for entry in fs::read_dir(src).map_err(|e| Self::map_io_err(src, e))? {
                let entry = entry.map_err(|e| Self::map_io_err(src, e))?;
                let child_src = entry.path();
                let child_dst = dst.join(entry.file_name());
                Self::copy_recursive(&child_src, &child_dst)?;
            }
        } else {
            fs::copy(src, dst).map_err(|e| Self::map_io_err(dst, e))?;
        }
        Ok(())
    }
}

impl FsPort for LocalFsAdapter {
    fn path_exists(&self, path: &Path) -> bool {
        Self::exists_including_broken_symlink(path)
    }

    fn list_dir(&self, path: &Path, show_hidden: bool) -> Result<Vec<FileEntry>, DomainError> {
        let read_dir = fs::read_dir(path).map_err(|e| Self::map_io_err(path, e))?;
        let mut entries = Vec::new();
        for item in read_dir {
            let Ok(dir_entry) = item else { continue };
            let entry_path = dir_entry.path();
            if let Ok(entry) = Self::build_entry(entry_path) {
                if !show_hidden && entry.is_hidden {
                    continue;
                }
                entries.push(entry);
            }
        }
        Ok(entries)
    }

    fn load_preview(
        &self,
        path: &Path,
        max_lines: usize,
        show_hidden: bool,
    ) -> Result<PreviewContent, DomainError> {
        let meta = fs::metadata(path).map_err(|e| Self::map_io_err(path, e))?;
        if meta.is_dir() {
            let entries = self.list_dir(path, show_hidden)?;
            Ok(PreviewContent::Directory(entries))
        } else if meta.is_file() {
            preview::preview_file(path, max_lines)
        } else {
            Ok(PreviewContent::Empty)
        }
    }

    fn create_file(&self, path: &Path) -> Result<(), DomainError> {
        if Self::exists_including_broken_symlink(path) {
            return Err(DomainError::AlreadyExists(path.display().to_string()));
        }
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)
            .map_err(|e| Self::map_io_err(path, e))?;
        Ok(())
    }

    fn create_dir(&self, path: &Path) -> Result<(), DomainError> {
        if Self::exists_including_broken_symlink(path) {
            return Err(DomainError::AlreadyExists(path.display().to_string()));
        }
        fs::create_dir(path).map_err(|e| Self::map_io_err(path, e))
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), DomainError> {
        if Self::exists_including_broken_symlink(to) {
            return Err(DomainError::AlreadyExists(to.display().to_string()));
        }
        fs::rename(from, to).map_err(|e| Self::map_io_err(to, e))
    }

    fn copy_path(&self, from: &Path, to: &Path) -> Result<(), DomainError> {
        Self::copy_recursive(from, to)
    }

    fn move_path(&self, from: &Path, to: &Path) -> Result<(), DomainError> {
        if Self::exists_including_broken_symlink(to) {
            return Err(DomainError::AlreadyExists(to.display().to_string()));
        }
        match fs::rename(from, to) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == ErrorKind::CrossesDevices => {
                Self::copy_recursive(from, to)?;
                self.delete_permanent(from)
            }
            Err(err) => Err(Self::map_io_err(to, err)),
        }
    }

    fn trash_path(&self, path: &Path) -> Result<(), DomainError> {
        trash::delete(path).map_err(|e| DomainError::Io(format!("trash failed: {e}")))
    }

    fn delete_permanent(&self, path: &Path) -> Result<(), DomainError> {
        let meta = fs::symlink_metadata(path).map_err(|e| Self::map_io_err(path, e))?;
        if meta.is_dir() {
            fs::remove_dir_all(path).map_err(|e| Self::map_io_err(path, e))
        } else {
            fs::remove_file(path).map_err(|e| Self::map_io_err(path, e))
        }
    }

    fn search_recursive(
        &self,
        root: &Path,
        query: &str,
        show_hidden: bool,
        limit: usize,
    ) -> Result<Vec<SearchResult>, DomainError> {
        let needle = query.to_lowercase();
        let mut results = Vec::new();

        for entry in WalkDir::new(root)
            .max_depth(8)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                if e.depth() == 0 {
                    return true;
                }
                let name = e.file_name().to_string_lossy();
                if !show_hidden && name.starts_with('.') {
                    return false;
                }
                name != ".git" && name != "target" && name != "node_modules"
            })
            .flatten()
        {
            if entry.depth() == 0 {
                continue;
            }
            let name = entry.file_name().to_string_lossy();
            if name.to_lowercase().contains(&needle) {
                let path = entry.path().to_path_buf();
                let rel_path = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                let meta = entry.metadata().ok();
                let ft = entry.file_type();
                let kind = Self::entry_kind(ft.is_dir(), ft.is_file(), ft.is_symlink());
                results.push(SearchResult {
                    path,
                    rel_path,
                    kind,
                    size: meta.map(|m| m.len()).unwrap_or(0),
                });
                if results.len() >= limit {
                    break;
                }
            }
        }

        Ok(results)
    }
}

pub fn open_in_editor(path: &Path, configured_editor: Option<&str>) -> Result<(), DomainError> {
    let editor_str = configured_editor
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| {
            std::env::var("VISUAL")
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| {
            std::env::var("EDITOR")
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or_else(|| "vi".to_string());

    let mut parts = editor_str.split_whitespace();
    let program = parts
        .next()
        .ok_or_else(|| DomainError::Config("empty editor command".to_string()))?;

    let mut cmd = Command::new(program);
    for arg in parts {
        cmd.arg(arg);
    }
    cmd.arg(path);

    let status = cmd
        .status()
        .map_err(|e| DomainError::Io(format!("failed to launch '{program}': {e}")))?;
    if !status.success() {
        return Err(DomainError::Io(format!(
            "editor '{program}' exited with status {status}"
        )));
    }
    Ok(())
}
