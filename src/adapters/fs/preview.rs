use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, ThemeSet};
use syntect::parsing::SyntaxSet;

use crate::domain::entry::{PreviewContent, PreviewLine, PreviewSpan};
use crate::domain::error::DomainError;

const MAX_PREVIEW_BYTES: usize = 256 * 1024;

struct SyntaxEngine {
    syntax_set: SyntaxSet,
    theme_set: ThemeSet,
}

fn engine() -> &'static SyntaxEngine {
    static ENGINE: OnceLock<SyntaxEngine> = OnceLock::new();
    ENGINE.get_or_init(|| SyntaxEngine {
        syntax_set: SyntaxSet::load_defaults_newlines(),
        theme_set: ThemeSet::load_defaults(),
    })
}

pub fn preview_file(path: &Path, max_lines: usize) -> Result<PreviewContent, DomainError> {
    let metadata = std::fs::metadata(path).map_err(|e| DomainError::Io(e.to_string()))?;
    let file_size = metadata.len();

    let mut file = File::open(path).map_err(|e| DomainError::Io(e.to_string()))?;
    let read_cap = (file_size as usize).min(MAX_PREVIEW_BYTES);
    let mut buf = Vec::with_capacity(read_cap);
    file.by_ref()
        .take(MAX_PREVIEW_BYTES as u64)
        .read_to_end(&mut buf)
        .map_err(|e| DomainError::Io(e.to_string()))?;

    if is_binary(&buf) {
        let mime_hint = guess_mime_hint(path);
        return Ok(PreviewContent::Binary {
            size: file_size,
            mime_hint,
        });
    }

    let text = String::from_utf8_lossy(&buf);
    let eng = engine();
    let syntax = eng
        .syntax_set
        .find_syntax_for_file(path)
        .ok()
        .flatten()
        .unwrap_or_else(|| eng.syntax_set.find_syntax_plain_text());
    let theme = eng
        .theme_set
        .themes
        .get("base16-eighties.dark")
        .or_else(|| eng.theme_set.themes.get("base16-ocean.dark"))
        .or_else(|| eng.theme_set.themes.values().next());

    let language = syntax.name.clone();
    let all_lines: Vec<&str> = text.lines().collect();
    let total_lines = all_lines.len();
    let truncated = total_lines > max_lines || (file_size as usize) > MAX_PREVIEW_BYTES;

    let mut rendered = Vec::with_capacity(max_lines.min(total_lines));
    if let Some(theme) = theme {
        let mut highlighter = HighlightLines::new(syntax, theme);
        let mut line_buf = String::new();
        for line in all_lines.into_iter().take(max_lines) {
            line_buf.clear();
            line_buf.push_str(line);
            line_buf.push('\n');
            match highlighter.highlight_line(&line_buf, &eng.syntax_set) {
                Ok(ranges) => {
                    let spans = ranges
                        .into_iter()
                        .map(|(style, part)| PreviewSpan {
                            text: part.trim_end_matches('\n').to_string(),
                            fg: Some((style.foreground.r, style.foreground.g, style.foreground.b)),
                            bold: style.font_style.contains(FontStyle::BOLD),
                            italic: style.font_style.contains(FontStyle::ITALIC),
                        })
                        .filter(|s| !s.text.is_empty())
                        .collect();
                    rendered.push(PreviewLine { spans });
                }
                Err(_) => rendered.push(PreviewLine::plain(line)),
            }
        }
    } else {
        for line in all_lines.into_iter().take(max_lines) {
            rendered.push(PreviewLine::plain(line));
        }
    }

    Ok(PreviewContent::Text {
        lines: rendered,
        truncated,
        total_lines,
        language,
    })
}

fn is_binary(buf: &[u8]) -> bool {
    let sample_len = buf.len().min(8192);
    buf[..sample_len].contains(&0)
}

fn guess_mime_hint(path: &Path) -> String {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .as_deref()
    {
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico") => "Image file".to_string(),
        Some("mp4" | "mov" | "mkv" | "webm" | "avi") => "Video file".to_string(),
        Some("mp3" | "wav" | "flac" | "ogg" | "m4a") => "Audio file".to_string(),
        Some("pdf") => "PDF document".to_string(),
        Some("zip" | "tar" | "gz" | "xz" | "bz2" | "7z" | "rar") => "Archive".to_string(),
        Some("wasm" | "o" | "so" | "dylib" | "dll" | "exe") => "Compiled binary".to_string(),
        Some("ttf" | "otf" | "woff" | "woff2") => "Font file".to_string(),
        Some("sqlite" | "db") => "Database file".to_string(),
        _ => "Binary file".to_string(),
    }
}
