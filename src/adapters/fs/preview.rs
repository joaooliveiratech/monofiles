use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, Theme, ThemeSet};
use syntect::parsing::SyntaxSet;

use crate::adapters::{is_closing_fence, parse_opening_fence};
use crate::domain::entry::{ImageRow, PreviewContent, PreviewLine, PreviewSpan};
use crate::domain::error::DomainError;

const MAX_PREVIEW_BYTES: usize = 256 * 1024;
const MAX_IMAGE_BYTES: u64 = 12 * 1024 * 1024;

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
        if let Some(img) = preview_image(path, file_size) {
            return Ok(img);
        }
        if let Some(archive) = preview_archive(path, max_lines) {
            return Ok(archive);
        }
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
    let is_markdown = language.eq_ignore_ascii_case("markdown");
    let all_lines: Vec<&str> = text.lines().collect();
    let total_lines = all_lines.len();
    let truncated = total_lines > max_lines || (file_size as usize) > MAX_PREVIEW_BYTES;

    let rendered = match theme {
        Some(theme) if is_markdown => {
            highlight_markdown_with_fences(eng, syntax, theme, &all_lines, max_lines)
        }
        Some(theme) => highlight_standard(eng, syntax, theme, &all_lines, max_lines),
        None => all_lines
            .into_iter()
            .take(max_lines)
            .map(|l| PreviewLine::plain(sanitize_preview_line(l)))
            .collect(),
    };

    Ok(PreviewContent::Text {
        lines: rendered,
        truncated,
        total_lines,
        language,
    })
}

fn sanitize_preview_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for ch in line.chars() {
        match ch {
            '\t' => out.push_str("    "),
            '\r' | '\n' => {}
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn highlight_standard(
    eng: &SyntaxEngine,
    syntax: &syntect::parsing::SyntaxReference,
    theme: &Theme,
    all_lines: &[&str],
    max_lines: usize,
) -> Vec<PreviewLine> {
    let mut rendered = Vec::with_capacity(max_lines.min(all_lines.len()));
    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut line_buf = String::new();
    for &line in all_lines.iter().take(max_lines) {
        let clean = sanitize_preview_line(line);
        rendered.push(highlight_one_line(
            &mut highlighter,
            eng,
            &mut line_buf,
            &clean,
        ));
    }
    rendered
}

/// Highlights Markdown lines while delegating fenced code blocks (```` ```lang ````)
/// to the target language's syntect grammar on the background thread.
fn highlight_markdown_with_fences(
    eng: &SyntaxEngine,
    md_syntax: &syntect::parsing::SyntaxReference,
    theme: &Theme,
    all_lines: &[&str],
    max_lines: usize,
) -> Vec<PreviewLine> {
    let mut rendered = Vec::with_capacity(max_lines.min(all_lines.len()));
    let mut md_highlighter = HighlightLines::new(md_syntax, theme);
    let mut active_fence: Option<(char, usize, Option<HighlightLines<'_>>)> = None;
    let mut line_buf = String::new();

    for &line in all_lines.iter().take(max_lines) {
        let clean = sanitize_preview_line(line);
        let trimmed = clean.trim_start();
        if let Some((fence_ch, fence_len, ref mut code_hl)) = active_fence {
            if is_closing_fence(trimmed, fence_ch, fence_len) {
                active_fence = None;
                rendered.push(highlight_one_line(
                    &mut md_highlighter,
                    eng,
                    &mut line_buf,
                    &clean,
                ));
            } else if let Some(hl) = code_hl {
                rendered.push(highlight_one_line(hl, eng, &mut line_buf, &clean));
            } else {
                rendered.push(PreviewLine::plain(clean));
            }
        } else if let Some((fence_ch, fence_len, lang)) = parse_opening_fence(trimmed) {
            let code_hl = (!lang.is_empty())
                .then(|| eng.syntax_set.find_syntax_by_token(lang))
                .flatten()
                .map(|syn| HighlightLines::new(syn, theme));
            active_fence = Some((fence_ch, fence_len, code_hl));
            rendered.push(highlight_one_line(
                &mut md_highlighter,
                eng,
                &mut line_buf,
                &clean,
            ));
        } else {
            rendered.push(highlight_one_line(
                &mut md_highlighter,
                eng,
                &mut line_buf,
                &clean,
            ));
        }
    }

    rendered
}

fn highlight_one_line(
    highlighter: &mut HighlightLines<'_>,
    eng: &SyntaxEngine,
    line_buf: &mut String,
    line: &str,
) -> PreviewLine {
    line_buf.clear();
    line_buf.push_str(line);
    line_buf.push('\n');
    match highlighter.highlight_line(line_buf, &eng.syntax_set) {
        Ok(ranges) => {
            let spans = ranges
                .into_iter()
                .map(|(style, part)| PreviewSpan {
                    text: part.trim_end_matches(['\r', '\n']).to_string(),
                    fg: Some((style.foreground.r, style.foreground.g, style.foreground.b)),
                    bold: style.font_style.contains(FontStyle::BOLD),
                    italic: style.font_style.contains(FontStyle::ITALIC),
                })
                .filter(|s| !s.text.is_empty())
                .collect();
            PreviewLine { spans }
        }
        Err(_) => PreviewLine::plain(line),
    }
}

fn is_binary(buf: &[u8]) -> bool {
    let sample_len = buf.len().min(8192);
    buf[..sample_len].contains(&0)
}

fn preview_image(path: &Path, file_size: u64) -> Option<PreviewContent> {
    if file_size > MAX_IMAGE_BYTES {
        return None;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)?;
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") {
        return None;
    }

    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let format = reader
        .format()
        .map(|f| format!("{f:?}"))
        .unwrap_or_else(|| ext.to_uppercase());
    let img = reader.decode().ok()?;
    let orig_w = img.width();
    let orig_h = img.height();

    // Downscale to fit terminal preview cleanly using Unicode half-blocks (2 vertical px per cell).
    let thumb = img.thumbnail(60, 36).to_rgba8();
    let tw = thumb.width();
    let th = thumb.height();
    let mut rows = Vec::with_capacity(th.div_ceil(2) as usize);

    for y in (0..th).step_by(2) {
        let mut cells = Vec::with_capacity(tw as usize);
        for x in 0..tw {
            let top = thumb.get_pixel(x, y);
            let bot = if y + 1 < th {
                thumb.get_pixel(x, y + 1)
            } else {
                top
            };
            cells.push(((top[0], top[1], top[2]), (bot[0], bot[1], bot[2])));
        }
        rows.push(ImageRow { cells });
    }

    Some(PreviewContent::Image {
        width: orig_w,
        height: orig_h,
        size: file_size,
        format,
        rows,
    })
}

fn preview_archive(path: &Path, max_entries: usize) -> Option<PreviewContent> {
    let lower_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_lowercase)?;

    let (format, output) = if lower_name.ends_with(".zip") {
        let out = Command::new("zipinfo")
            .arg("-1")
            .arg(path)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .or_else(|_| {
                Command::new("unzip")
                    .arg("-Z1")
                    .arg(path)
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .output()
            })
            .ok()?;
        ("ZIP", out)
    } else if lower_name.ends_with(".tar")
        || lower_name.ends_with(".tar.gz")
        || lower_name.ends_with(".tgz")
        || lower_name.ends_with(".tar.bz2")
        || lower_name.ends_with(".tar.xz")
    {
        let out = Command::new("tar")
            .arg("-tf")
            .arg(path)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let fmt = if lower_name.ends_with(".tar") {
            "TAR"
        } else {
            "TAR Archive"
        };
        (fmt, out)
    } else {
        return None;
    };

    if !output.status.success() {
        return None;
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    let all: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
    let total_entries = all.len();
    let truncated = total_entries > max_entries;
    let entries: Vec<String> = all
        .into_iter()
        .take(max_entries)
        .map(sanitize_preview_line)
        .collect();

    Some(PreviewContent::Archive {
        format: format.to_string(),
        entries,
        truncated,
        total_entries,
    })
}

fn guess_mime_hint(path: &Path) -> String {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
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
