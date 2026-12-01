pub mod preview;

use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use walkdir::WalkDir;

use crate::domain::entry::{
    ContentMatch, EntryDetails, EntryKind, FileEntry, GitFileStatus, GitRepoInfo, PathStamp,
    PreviewContent, SearchResult,
};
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

    fn is_same_file_entry(a: &Path, b: &Path) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if let (Ok(ma), Ok(mb)) = (fs::symlink_metadata(a), fs::symlink_metadata(b)) {
                return ma.dev() == mb.dev() && ma.ino() == mb.ino();
            }
            false
        }
        #[cfg(not(unix))]
        {
            a == b
        }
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

    fn path_stamp(&self, path: &Path) -> Result<PathStamp, DomainError> {
        let meta = fs::metadata(path).map_err(|e| Self::map_io_err(path, e))?;
        Ok(PathStamp {
            modified: meta.modified().ok(),
            size: meta.len(),
        })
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
        let sym_meta = fs::symlink_metadata(path).map_err(|e| Self::map_io_err(path, e))?;
        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(err) if sym_meta.file_type().is_symlink() && err.kind() == ErrorKind::NotFound => {
                return Ok(PreviewContent::BrokenSymlink {
                    target: fs::read_link(path).ok(),
                });
            }
            Err(err) => return Err(Self::map_io_err(path, err)),
        };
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
        if Self::exists_including_broken_symlink(to) && !Self::is_same_file_entry(from, to) {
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

    let parts = split_command_args(&editor_str);
    let Some((program, args)) = parts.split_first() else {
        return Err(DomainError::Config("empty editor command".to_string()));
    };

    let mut cmd = Command::new(program);
    for arg in args {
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

/// Splits an editor command string into discrete arguments, supporting single/double
/// quotes and backslash escapes without invoking a shell.
pub fn split_command_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut has_token = false;

    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            has_token = true;
            continue;
        }
        match ch {
            '\\' if !in_single => {
                escaped = true;
                has_token = true;
            }
            '\'' if !in_double => {
                in_single = !in_single;
                has_token = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                has_token = true;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if has_token {
                    args.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        args.push(current);
    }
    args
}

/// Opens a file or directory using the OS default application without invoking a shell.
pub fn open_with_system(path: &Path) -> Result<(), DomainError> {
    #[cfg(target_os = "macos")]
    let (program, args): (&str, &[&str]) = ("open", &[]);
    #[cfg(target_os = "linux")]
    let (program, args): (&str, &[&str]) = ("xdg-open", &[]);
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let (program, args): (&str, &[&str]) = ("open", &[]);

    let mut cmd = Command::new(program);
    cmd.args(args)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    cmd.spawn()
        .map_err(|e| DomainError::Io(format!("failed to open with '{program}': {e}")))?;
    Ok(())
}

/// Copies text to the OS clipboard using native CLI utilities with discrete arguments.
pub fn copy_to_system_clipboard(text: &str) -> Result<(), DomainError> {
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];
    #[cfg(target_os = "linux")]
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];

    let mut last_err = String::from("no clipboard utility available");
    for (program, args) in candidates {
        match Command::new(program)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                if let Some(mut stdin) = child.stdin.take() {
                    stdin
                        .write_all(text.as_bytes())
                        .map_err(|e| DomainError::Io(format!("clipboard write failed: {e}")))?;
                }
                let status = child
                    .wait()
                    .map_err(|e| DomainError::Io(format!("clipboard wait failed: {e}")))?;
                if status.success() {
                    return Ok(());
                }
                last_err = format!("'{program}' exited with status {status}");
            }
            Err(e) => {
                last_err = format!("failed to launch '{program}': {e}");
            }
        }
    }
    Err(DomainError::Io(last_err))
}

/// Inspects Git branch and porcelain file statuses for `dir` asynchronously on a worker thread.
pub fn inspect_git_repo(dir: &Path) -> Option<GitRepoInfo> {
    let top_out = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !top_out.status.success() {
        return None;
    }
    let repo_root = PathBuf::from(String::from_utf8_lossy(&top_out.stdout).trim());
    let repo_root = fs::canonicalize(&repo_root).unwrap_or(repo_root);

    let status_out = Command::new("git")
        .args(["status", "--porcelain=v1", "-b"])
        .current_dir(&repo_root)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !status_out.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&status_out.stdout);
    Some(parse_git_porcelain(&stdout, &repo_root))
}

pub fn parse_git_porcelain(output: &str, repo_root: &Path) -> GitRepoInfo {
    let mut branch = String::new();
    let mut statuses: HashMap<PathBuf, GitFileStatus> = HashMap::new();

    for line in output.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            branch = parse_git_branch_header(rest);
            continue;
        }
        if line.len() < 4 {
            continue;
        }
        let xy = &line.as_bytes()[..2];
        let raw_path = line[3..].trim();
        let rel = if let Some((_, new_part)) = raw_path.split_once(" -> ") {
            new_part.trim_matches('"')
        } else {
            raw_path.trim_matches('"')
        };
        let rel = rel.trim_end_matches('/');
        if rel.is_empty() {
            continue;
        }

        let status = match (xy[0], xy[1]) {
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => GitFileStatus::Conflict,
            (b'?', b'?') => GitFileStatus::Untracked,
            (b'R', _) => GitFileStatus::Renamed,
            (b'A', _) => GitFileStatus::Added,
            _ => GitFileStatus::Modified,
        };

        let abs = repo_root.join(rel);
        merge_git_status(&mut statuses, abs.clone(), status);

        // Bubble status up to ancestor directories inside the repository
        let mut cursor = abs.parent();
        while let Some(parent) = cursor {
            if !parent.starts_with(repo_root) || parent == repo_root {
                break;
            }
            merge_git_status(&mut statuses, parent.to_path_buf(), status);
            cursor = parent.parent();
        }
    }

    if branch.is_empty() {
        branch = "HEAD".to_string();
    }
    GitRepoInfo { branch, statuses }
}

fn parse_git_branch_header(header: &str) -> String {
    let cleaned = header
        .strip_prefix("No commits yet on ")
        .or_else(|| header.strip_prefix("Initial commit on "))
        .unwrap_or(header);
    if cleaned.starts_with("HEAD (no branch)") {
        return "detached".to_string();
    }
    cleaned
        .split("...")
        .next()
        .unwrap_or(cleaned)
        .split_whitespace()
        .next()
        .unwrap_or("HEAD")
        .to_string()
}

fn merge_git_status(
    map: &mut HashMap<PathBuf, GitFileStatus>,
    path: PathBuf,
    incoming: GitFileStatus,
) {
    let rank = |s: GitFileStatus| match s {
        GitFileStatus::Conflict => 5,
        GitFileStatus::Modified => 4,
        GitFileStatus::Renamed => 3,
        GitFileStatus::Added => 2,
        GitFileStatus::Untracked => 1,
    };
    map.entry(path)
        .and_modify(|existing| {
            if rank(incoming) > rank(*existing) {
                *existing = incoming;
            }
        })
        .or_insert(incoming);
}

/// Recursively sums file sizes inside `dir` without following symlinks.
pub fn calc_dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    for entry in WalkDir::new(dir).follow_links(false).into_iter().flatten() {
        if entry.file_type().is_file()
            && let Ok(meta) = entry.metadata()
        {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

/// Collects detailed metadata (and optional SHA-256 hash) for the Properties modal.
pub fn inspect_entry_details(path: &Path, compute_hash: bool) -> Result<EntryDetails, DomainError> {
    let sym_meta =
        fs::symlink_metadata(path).map_err(|e| LocalFsAdapter::map_io_err(path, e))?;
    let is_symlink = sym_meta.file_type().is_symlink();
    let symlink_target = if is_symlink {
        fs::read_link(path).ok()
    } else {
        None
    };
    let effective = if is_symlink {
        fs::metadata(path).unwrap_or_else(|_| sym_meta.clone())
    } else {
        sym_meta
    };
    let kind = LocalFsAdapter::entry_kind(effective.is_dir(), effective.is_file(), is_symlink);

    #[cfg(unix)]
    let permissions_mode = {
        use std::os::unix::fs::PermissionsExt;
        Some(effective.permissions().mode())
    };
    #[cfg(not(unix))]
    let permissions_mode = None;

    let item_count = if kind == EntryKind::Directory {
        fs::read_dir(path).ok().map(|rd| rd.count())
    } else {
        None
    };

    const MAX_HASH_BYTES: u64 = 100 * 1024 * 1024;
    let sha256 = if compute_hash && kind == EntryKind::File && effective.len() <= MAX_HASH_BYTES {
        compute_file_sha256(path)
    } else {
        None
    };

    Ok(EntryDetails {
        path: path.to_path_buf(),
        kind,
        size: effective.len(),
        permissions_mode,
        is_symlink,
        symlink_target,
        created: effective.created().ok(),
        modified: effective.modified().ok(),
        accessed: effective.accessed().ok(),
        sha256,
        item_count,
    })
}

fn compute_file_sha256(path: &Path) -> Option<String> {
    let output = Command::new("shasum")
        .args(["-a", "256"])
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .or_else(|_| {
            Command::new("sha256sum")
                .arg(path)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
        })
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout.split_whitespace().next().map(String::from)
}

/// Searches file contents recursively using `rg` (falling back to `grep`) with discrete args.
pub fn search_content(
    root: &Path,
    query: &str,
    show_hidden: bool,
    limit: usize,
) -> Result<Vec<ContentMatch>, DomainError> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    let mut rg = Command::new("rg");
    rg.args([
        "--line-number",
        "--no-heading",
        "--color=never",
        "--smart-case",
        "--max-count=5",
        "--fixed-strings",
    ]);
    if show_hidden {
        rg.arg("--hidden");
    }
    rg.arg("--")
        .arg(trimmed)
        .arg(".")
        .current_dir(root)
        .stdin(Stdio::null())
        .stderr(Stdio::null());

    let output = match rg.output() {
        Ok(out) => out,
        Err(_) => {
            let mut grep = Command::new("grep");
            grep.args(["-rnIF", "--exclude-dir=.git", "--exclude-dir=target", "--exclude-dir=node_modules"]);
            grep.arg("--")
                .arg(trimmed)
                .arg(".")
                .current_dir(root)
                .stdin(Stdio::null())
                .stderr(Stdio::null());
            grep.output()
                .map_err(|e| DomainError::Io(format!("content search failed: {e}")))?
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut results = Vec::new();
    for line in stdout.lines() {
        let Some((file_part, rest)) = line.split_once(':') else {
            continue;
        };
        let Some((line_no_str, snippet)) = rest.split_once(':') else {
            continue;
        };
        let Ok(line_number) = line_no_str.parse::<usize>() else {
            continue;
        };
        let rel_clean = file_part.strip_prefix("./").unwrap_or(file_part);
        let path = root.join(rel_clean);
        results.push(ContentMatch {
            path,
            rel_path: rel_clean.to_string(),
            line_number,
            snippet: snippet.trim().to_string(),
        });
        if results.len() >= limit {
            break;
        }
    }
    Ok(results)
}

/// Opens a temporary manifest of selected filenames in `$EDITOR` and returns `(from, new_name)` pairs.
pub fn edit_bulk_rename_list(
    paths: &[PathBuf],
    configured_editor: Option<&str>,
) -> Result<Vec<(PathBuf, String)>, DomainError> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_path =
        std::env::temp_dir().join(format!("monofiles-bulk-rename-{}-{ts}.txt", std::process::id()));

    let original_names: Vec<String> = paths
        .iter()
        .map(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
        })
        .collect();

    let content = format!("{}\n", original_names.join("\n"));
    fs::write(&temp_path, &content)
        .map_err(|e| DomainError::Io(format!("failed to create bulk rename file: {e}")))?;

    let edit_res = open_in_editor(&temp_path, configured_editor);
    let edited = fs::read_to_string(&temp_path);
    let _ = fs::remove_file(&temp_path);

    edit_res?;
    let edited = edited
        .map_err(|e| DomainError::Io(format!("failed to read bulk rename file: {e}")))?;
    parse_bulk_rename_lines(paths, &original_names, &edited)
}

pub fn parse_bulk_rename_lines(
    paths: &[PathBuf],
    original_names: &[String],
    edited: &str,
) -> Result<Vec<(PathBuf, String)>, DomainError> {
    let new_names: Vec<&str> = edited.lines().collect();
    if new_names.len() != paths.len() {
        return Err(DomainError::InvalidName(format!(
            "bulk rename line count mismatch: expected {}, got {}",
            paths.len(),
            new_names.len()
        )));
    }
    let mut pairs = Vec::new();
    for ((path, orig), new_name) in paths.iter().zip(original_names).zip(new_names) {
        let trimmed = new_name.trim();
        crate::usecase::manager::validate_single_name(trimmed)?;
        if trimmed != orig {
            pairs.push((path.clone(), trimmed.to_string()));
        }
    }
    Ok(pairs)
}
