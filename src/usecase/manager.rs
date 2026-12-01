use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::domain::entry::{
    Clipboard, ClipboardMode, ConflictPolicy, FileEntry, PathStamp, PreviewContent, SearchResult,
    SortField, SortOrder,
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

    pub fn path_stamp(&self, path: &Path) -> Result<PathStamp, DomainError> {
        self.fs.path_stamp(path)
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
        self.paste_entries_with_policy(clipboard, dest_dir, ConflictPolicy::AutoRename)
    }

    pub fn paste_entries_with_policy(
        &self,
        clipboard: &Clipboard,
        dest_dir: &Path,
        policy: ConflictPolicy,
    ) -> Result<usize, DomainError> {
        let mut count = 0;
        for src in &clipboard.paths {
            let file_name = src.file_name().ok_or_else(|| {
                DomainError::InvalidName(format!("invalid source path: {}", src.display()))
            })?;
            let mut target = dest_dir.join(file_name);

            if clipboard.mode == ClipboardMode::Copy && target == *src {
                target = unique_copy_target(
                    self.fs.as_ref(),
                    dest_dir,
                    file_name.to_string_lossy().as_ref(),
                );
            }

            if clipboard.mode == ClipboardMode::Cut && target == *src {
                continue;
            }

            if dest_dir.starts_with(src) {
                return Err(DomainError::InvalidName(format!(
                    "cannot paste '{}' inside itself",
                    src.display()
                )));
            }

            if self.fs.path_exists(&target) {
                match policy {
                    ConflictPolicy::AutoRename => {
                        target = unique_copy_target(
                            self.fs.as_ref(),
                            dest_dir,
                            file_name.to_string_lossy().as_ref(),
                        );
                    }
                    ConflictPolicy::Skip => continue,
                    ConflictPolicy::Overwrite => {
                        self.fs.delete_permanent(&target)?;
                    }
                }
            }

            match clipboard.mode {
                ClipboardMode::Copy => self.fs.copy_path(src, &target)?,
                ClipboardMode::Cut => self.fs.move_path(src, &target)?,
            }
            count += 1;
        }
        Ok(count)
    }

    pub fn bulk_rename_entries(&self, pairs: &[(PathBuf, String)]) -> Result<usize, DomainError> {
        for (_, new_name) in pairs {
            validate_single_name(new_name.trim())?;
        }
        let mut count = 0;
        for (from, new_name) in pairs {
            let trimmed = new_name.trim();
            let parent = from.parent().ok_or_else(|| {
                DomainError::InvalidName("cannot rename root directory".to_string())
            })?;
            let target = parent.join(trimmed);
            if target == *from {
                continue;
            }
            self.fs.rename(from, &target)?;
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

fn unique_copy_target(fs: &dyn FsPort, dest_dir: &Path, file_name: &str) -> PathBuf {
    let (stem, ext) = match file_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, Some(e)),
        _ => (file_name, None),
    };

    for idx in 1..10_000 {
        let candidate_name = match (idx, ext) {
            (1, Some(e)) => format!("{stem}_copy.{e}"),
            (1, None) => format!("{stem}_copy"),
            (n, Some(e)) => format!("{stem}_copy_{n}.{e}"),
            (n, None) => format!("{stem}_copy_{n}"),
        };
        let candidate = dest_dir.join(candidate_name);
        if !fs.path_exists(&candidate) {
            return candidate;
        }
    }
    dest_dir.join(format!("{file_name}_copy"))
}

pub fn sort_entries(entries: &mut [FileEntry], sort: SortOrder) {
    let mut indexed: Vec<(usize, String, String)> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let lower_name = e.name.to_lowercase();
            let lower_ext = if sort.field == SortField::Extension {
                e.extension
                    .as_deref()
                    .map(str::to_lowercase)
                    .unwrap_or_default()
            } else {
                String::new()
            };
            (i, lower_name, lower_ext)
        })
        .collect();

    indexed.sort_by(|(ia, na, ea), (ib, nb, eb)| {
        let a = &entries[*ia];
        let b = &entries[*ib];
        if sort.dirs_first {
            match (a.is_dir(), b.is_dir()) {
                (true, false) => return Ordering::Less,
                (false, true) => return Ordering::Greater,
                _ => {}
            }
        }

        let ord = match sort.field {
            SortField::Name => na.cmp(nb),
            SortField::Size => a.size.cmp(&b.size).then_with(|| na.cmp(nb)),
            SortField::Modified => a.modified.cmp(&b.modified).then_with(|| na.cmp(nb)),
            SortField::Extension => ea.cmp(eb).then_with(|| na.cmp(nb)),
        };

        if sort.reverse { ord.reverse() } else { ord }
    });

    let mut visited = vec![false; entries.len()];
    for i in 0..entries.len() {
        if visited[i] {
            continue;
        }
        let mut curr = i;
        while !visited[curr] {
            visited[curr] = true;
            let next = indexed[curr].0;
            if !visited[next] {
                entries.swap(curr, next);
            }
            curr = next;
        }
    }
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
