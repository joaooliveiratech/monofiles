use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::domain::entry::{
    Clipboard, ClipboardMode, FileEntry, PreviewContent, SearchResult, SortField, SortOrder,
};
use crate::domain::error::DomainError;
use crate::domain::ports::FsPort;

#[derive(Clone)]
pub struct FileManagerService {
    fs: Arc<dyn FsPort>,
}

impl FileManagerService {
    pub fn new(fs: Arc<dyn FsPort>) -> Self {
        Self { fs }
    }

    pub fn list_sorted(
        &self,
        dir: &Path,
        show_hidden: bool,
        sort: SortOrder,
    ) -> Result<Vec<FileEntry>, DomainError> {
        let mut entries = self.fs.list_dir(dir, show_hidden)?;
        sort_entries(&mut entries, sort);
        Ok(entries)
    }

    pub fn load_preview(
        &self,
        path: &Path,
        max_lines: usize,
        show_hidden: bool,
        sort: SortOrder,
    ) -> Result<PreviewContent, DomainError> {
        let mut preview = self.fs.load_preview(path, max_lines, show_hidden)?;
        if let PreviewContent::Directory(ref mut entries) = preview {
            sort_entries(entries, sort);
        }
        Ok(preview)
    }

    pub fn create_entry(&self, dir: &Path, raw_name: &str) -> Result<PathBuf, DomainError> {
        let trimmed = raw_name.trim();
        let is_dir = trimmed.ends_with('/');
        let name = trimmed.trim_end_matches('/');
        validate_single_name(name)?;

        let target = dir.join(name);
        if is_dir {
            self.fs.create_dir(&target)?;
        } else {
            self.fs.create_file(&target)?;
        }
        Ok(target)
    }

    pub fn rename_entry(&self, from: &Path, new_name: &str) -> Result<PathBuf, DomainError> {
        let name = new_name.trim();
        validate_single_name(name)?;

        let parent = from
            .parent()
            .ok_or_else(|| DomainError::InvalidName("cannot rename root directory".to_string()))?;
        let target = parent.join(name);
        if target == from {
            return Ok(target);
        }
        self.fs.rename(from, &target)?;
        Ok(target)
    }

    pub fn paste_entries(
        &self,
        clipboard: &Clipboard,
        dest_dir: &Path,
    ) -> Result<usize, DomainError> {
        let mut count = 0;
        for src in &clipboard.paths {
            let file_name = src.file_name().ok_or_else(|| {
                DomainError::InvalidName(format!("invalid source path: {}", src.display()))
            })?;
            let mut target = dest_dir.join(file_name);

            if clipboard.mode == ClipboardMode::Copy && target == *src {
                target = unique_copy_target(dest_dir, file_name.to_string_lossy().as_ref());
            }

            if clipboard.mode == ClipboardMode::Cut && target == *src {
                continue;
            }

            match clipboard.mode {
                ClipboardMode::Copy => self.fs.copy_path(src, &target)?,
                ClipboardMode::Cut => self.fs.move_path(src, &target)?,
            }
            count += 1;
        }
        Ok(count)
    }

    pub fn trash_entries(&self, paths: &[PathBuf]) -> Result<usize, DomainError> {
        for path in paths {
            self.fs.trash_path(path)?;
        }
        Ok(paths.len())
    }

    pub fn delete_permanent_entries(&self, paths: &[PathBuf]) -> Result<usize, DomainError> {
        for path in paths {
            self.fs.delete_permanent(path)?;
        }
        Ok(paths.len())
    }

    pub fn search_recursive(
        &self,
        root: &Path,
        query: &str,
        show_hidden: bool,
        limit: usize,
    ) -> Result<Vec<SearchResult>, DomainError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        self.fs.search_recursive(root, trimmed, show_hidden, limit)
    }
}

pub fn validate_single_name(name: &str) -> Result<(), DomainError> {
    if name.is_empty() {
        return Err(DomainError::InvalidName("name cannot be empty".to_string()));
    }
    if name == "." || name == ".." {
        return Err(DomainError::InvalidName(
            "'.' and '..' are reserved names".to_string(),
        ));
    }
    if name.contains('\0') {
        return Err(DomainError::InvalidName(
            "name cannot contain null bytes".to_string(),
        ));
    }
    if name.contains('/') || name.contains('\\') {
        return Err(DomainError::InvalidName(
            "name cannot contain path separators".to_string(),
        ));
    }
    Ok(())
}

fn unique_copy_target(dest_dir: &Path, file_name: &str) -> PathBuf {
    let (stem, ext) = match file_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, Some(e)),
        _ => (file_name, None),
    };

    for idx in 1..10_000 {
        let suffix = if idx == 1 {
            "_copy".to_string()
        } else {
            format!("_copy_{idx}")
        };
        let candidate_name = match ext {
            Some(e) => format!("{stem}{suffix}.{e}"),
            None => format!("{stem}{suffix}"),
        };
        let candidate = dest_dir.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }
    dest_dir.join(format!("{file_name}_copy"))
}

pub fn sort_entries(entries: &mut [FileEntry], sort: SortOrder) {
    entries.sort_by(|a, b| {
        if sort.dirs_first {
            match (a.is_dir(), b.is_dir()) {
                (true, false) => return Ordering::Less,
                (false, true) => return Ordering::Greater,
                _ => {}
            }
        }

        let ord = match sort.field {
            SortField::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            SortField::Size => a
                .size
                .cmp(&b.size)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            SortField::Modified => a
                .modified
                .cmp(&b.modified)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            SortField::Extension => a
                .extension
                .as_deref()
                .unwrap_or("")
                .to_lowercase()
                .cmp(&b.extension.as_deref().unwrap_or("").to_lowercase())
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        };

        if sort.reverse { ord.reverse() } else { ord }
    });
}

pub fn filter_entries(entries: &[FileEntry], query: &str) -> Vec<FileEntry> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return entries.to_vec();
    }
    let needle = trimmed.to_lowercase();
    entries
        .iter()
        .filter(|e| e.name.to_lowercase().contains(&needle))
        .cloned()
        .collect()
}
