use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::adapters::{is_closing_fence, parse_opening_fence};
use crate::adapters::tui::theme::MonoTheme;
use crate::domain::entry::PreviewLine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone)]
struct StyledSpan {
    text: String,
    style: Style,
}

/// Renders Markdown `PreviewLine`s into richly styled, pre-wrapped Ratatui `Line`s
/// ready for accurate line-by-line scrolling at `max_width`.
pub fn render_markdown(
    lines: &[PreviewLine],
    max_width: usize,
    theme: &MonoTheme,
) -> Vec<Line<'static>> {
    let width = max_width.max(16);
    let raw_lines: Vec<String> = lines
        .iter()
        .map(|pl| pl.spans.iter().map(|s| s.text.as_str()).collect())
        .collect();

    let mut out: Vec<Line<'static>> = Vec::with_capacity(raw_lines.len() + 16);
    let mut i = 0;

    // Optional YAML frontmatter at top of document (must look like YAML key:value pairs)
    if raw_lines.first().map(|s| s.trim()) == Some("---")
        && let Some(end_idx) = raw_lines
            .iter()
            .enumerate()
            .skip(1)
            .take(60)
            .find(|(_, s)| matches!(s.trim(), "---" | "..."))
            .map(|(idx, _)| idx)
        && looks_like_yaml_frontmatter(&raw_lines[1..end_idx])
    {
        render_frontmatter(&raw_lines[1..end_idx], width, theme, &mut out);
        i = end_idx + 1;
    }

    while i < raw_lines.len() {
        let raw = &raw_lines[i];
        let trimmed = raw.trim();

        // Blank line (collapse consecutive blank lines)
        if trimmed.is_empty() {
            if !out.is_empty() && !is_blank_line(out.last()) {
                out.push(Line::default());
            }
            i += 1;
            continue;
        }

        // Fenced code block (``` or ~~~)
        if let Some((fence_ch, fence_len, lang)) = parse_opening_fence(raw.trim_start()) {
            let start = i + 1;
            let mut end = start;
            while end < raw_lines.len() {
                if is_closing_fence(raw_lines[end].trim_start(), fence_ch, fence_len) {
                    break;
                }
                end += 1;
            }
            render_code_block(lang, &lines[start..end], width, theme, &mut out);
            i = if end < raw_lines.len() { end + 1 } else { end };
            continue;
        }

        // Horizontal rule
        if is_horizontal_rule(trimmed) {
            let rule_w = width.saturating_sub(2).max(4);
            out.push(Line::from(Span::styled(
                format!(" {}", "─".repeat(rule_w)),
                Style::default().fg(theme.border),
            )));
            i += 1;
            continue;
        }

        // ATX Heading (# .. ######)
        if let Some((level, heading_text)) = parse_heading(trimmed) {
            render_heading(level, heading_text, width, theme, &mut out);
            i += 1;
            continue;
        }

        // GFM Table (header row + separator row)
        if raw.contains('|')
            && i + 1 < raw_lines.len()
            && is_table_separator(raw_lines[i + 1].trim())
        {
            let start = i;
            let mut end = i + 2;
            while end < raw_lines.len() {
                let row = raw_lines[end].trim();
                if row.is_empty() || !row.contains('|') {
                    break;
                }
                end += 1;
            }
            render_table(&raw_lines[start..end], width, theme, &mut out);
            i = end;
            continue;
        }

        // Blockquote / GitHub Callout
        if trimmed.starts_with('>') {
            let start = i;
            let mut end = i + 1;
            while end < raw_lines.len() && raw_lines[end].trim_start().starts_with('>') {
                end += 1;
            }
            render_blockquote(&raw_lines[start..end], width, theme, &mut out);
            i = end;
            continue;
        }

        // Unordered / Task / Ordered list item
        if let Some(list_item) = parse_list_item(raw) {
            render_list_item(list_item, width, theme, &mut out);
            i += 1;
            continue;
        }

        // Regular paragraph line (preserve line breaks cleanly while wrapping long lines)
        let base_style = Style::default().fg(theme.fg);
        let spans = parse_inline(raw.trim_end(), base_style, theme);
        wrap_styled_spans(&spans, width, " ", " ", theme, &mut out);
        i += 1;
    }

    if out.is_empty() {
        out.push(Line::default());
    }
    out
}

fn looks_like_yaml_frontmatter(lines: &[String]) -> bool {
    let mut has_kv = false;
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            // Markdown headings like `# Title` are not YAML frontmatter keys
            if trimmed.starts_with("# ") {
                return false;
            }
            continue;
        }
        let is_indented = line.starts_with(' ') || line.starts_with('\t');
        if is_indented || trimmed.starts_with("- ") {
            continue;
        }
        if let Some((key, _)) = trimmed.split_once(':') {
            let k = key.trim();
            if !k.is_empty()
                && k.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            {
                has_kv = true;
                continue;
            }
        }
        return false;
    }
    has_kv
}

fn is_blank_line(line: Option<&Line<'_>>) -> bool {
    match line {
        Some(l) => l.spans.iter().all(|s| s.content.trim().is_empty()),
        None => true,
    }
}

fn render_frontmatter(
    meta_lines: &[String],
    width: usize,
    theme: &MonoTheme,
    out: &mut Vec<Line<'static>>,
) {
    let inner_w = width.saturating_sub(2).max(8);
    out.push(Line::from(vec![
        Span::styled(" ╭─ ", Style::default().fg(theme.border)),
        Span::styled(
            "frontmatter",
            Style::default()
                .fg(theme.subtle)
                .add_modifier(Modifier::ITALIC),
        ),
        Span::styled(
            format!(" {}", "─".repeat(inner_w.saturating_sub(15))),
            Style::default().fg(theme.border),
        ),
    ]));
    for line in meta_lines {
        if let Some((k, v)) = line.split_once(':') {
            out.push(Line::from(vec![
                Span::styled(" │ ", Style::default().fg(theme.border)),
                Span::styled(
                    format!("{}:", k.trim()),
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(v.to_string(), Style::default().fg(theme.subtle)),
            ]));
        } else {
            out.push(Line::from(vec![
                Span::styled(" │ ", Style::default().fg(theme.border)),
                Span::styled(line.clone(), Style::default().fg(theme.subtle)),
            ]));
        }
    }
    out.push(Line::from(Span::styled(
        format!(" ╰{}", "─".repeat(inner_w.saturating_sub(1))),
        Style::default().fg(theme.border),
    )));
    out.push(Line::default());
}

fn render_heading(
    level: usize,
    text: &str,
    width: usize,
    theme: &MonoTheme,
    out: &mut Vec<Line<'static>>,
) {
    if !out.is_empty() && !is_blank_line(out.last()) {
        out.push(Line::default());
    }

    let (fg, prefix) = match level {
        1 => (theme.highlight, " "),
        2 => (theme.cyan, " "),
        3 => (theme.accent, " ▎ "),
        4 => (theme.orange, " · "),
        _ => (theme.magenta, " · "),
    };

    let base_style = Style::default().fg(fg).add_modifier(Modifier::BOLD);
    let spans = parse_inline(text, base_style, theme);
    let cont_prefix = " ".repeat(prefix.width());
    wrap_styled_spans(&spans, width, prefix, &cont_prefix, theme, out);

    if level == 1 {
        let bar_w = width.saturating_sub(2).max(4);
        out.push(Line::from(Span::styled(
            format!(" {}", "━".repeat(bar_w)),
            Style::default().fg(theme.border),
        )));
    } else if level == 2 {
        let bar_w = width.saturating_sub(2).max(4);
        out.push(Line::from(Span::styled(
            format!(" {}", "─".repeat(bar_w)),
            Style::default().fg(theme.border),
        )));
    }
}

fn render_code_block(
    lang: &str,
    code_lines: &[PreviewLine],
    width: usize,
    theme: &MonoTheme,
    out: &mut Vec<Line<'static>>,
) {
    let box_inner_w = width.saturating_sub(4).max(8);
    let code_bg = theme.code_bg();
    let label = if lang.is_empty() { "code" } else { lang };
    let label_w = label.width();
    let top_fill = box_inner_w.saturating_sub(label_w + 3);

    out.push(Line::from(vec![
        Span::styled(" ╭─ ", Style::default().fg(theme.border)),
        Span::styled(
            label.to_string(),
            Style::default()
                .fg(theme.orange)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" {}", "─".repeat(top_fill)),
            Style::default().fg(theme.border),
        ),
    ]));

    if code_lines.is_empty() {
        out.push(Line::from(vec![
            Span::styled(" │", Style::default().fg(theme.border)),
            Span::styled(" ".repeat(box_inner_w + 1), Style::default().bg(code_bg)),
        ]));
    } else {
        for pl in code_lines {
            let mut spans: Vec<Span<'static>> = vec![
                Span::styled(" │", Style::default().fg(theme.border)),
                Span::styled(" ", Style::default().bg(code_bg)),
            ];
            let mut used = 0usize;
            for sp in &pl.spans {
                if used >= box_inner_w {
                    break;
                }
                let mut style = Style::default().bg(code_bg).fg(theme.fg);
                if let Some((r, g, b)) = sp.fg {
                    style = style.fg(theme.adapt_syntax_color(r, g, b));
                }
                if sp.bold {
                    style = style.add_modifier(Modifier::BOLD);
                }
                if sp.italic {
                    style = style.add_modifier(Modifier::ITALIC);
                }

                let remaining = box_inner_w - used;
                let clipped = clip_to_width(&sp.text, remaining);
                used += clipped.width();
                if !clipped.is_empty() {
                    spans.push(Span::styled(clipped, style));
                }
            }
            let pad = box_inner_w.saturating_sub(used);
            if pad > 0 {
                spans.push(Span::styled(" ".repeat(pad), Style::default().bg(code_bg)));
            }
            out.push(Line::from(spans));
        }
    }

    out.push(Line::from(Span::styled(
        format!(" ╰{}", "─".repeat(box_inner_w + 1)),
        Style::default().fg(theme.border),
    )));
}

fn render_blockquote(
    quote_lines: &[String],
    width: usize,
    theme: &MonoTheme,
    out: &mut Vec<Line<'static>>,
) {
    let first_inner = strip_quote_prefix(&quote_lines[0]).trim();
    let callout = detect_callout(first_inner, theme);

    let (bar_color, start_idx) = if let Some((label, color)) = callout {
        out.push(Line::from(vec![
            Span::styled(
                " ▎ ",
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                label,
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ),
        ]));
        (color, 1)
    } else {
        (theme.accent, 0)
    };

    let text_style = Style::default().fg(theme.fg).add_modifier(Modifier::ITALIC);

    for raw in quote_lines.iter().skip(start_idx) {
        let body = strip_quote_prefix(raw);
        if body.trim().is_empty() {
            out.push(Line::from(Span::styled(
                " ▎",
                Style::default().fg(bar_color),
            )));
            continue;
        }
        let spans = parse_inline(body.trim(), text_style, theme);
        wrap_styled_spans_with_styled_prefix(
            &spans,
            width,
            Span::styled(" ▎ ", Style::default().fg(bar_color)),
            Span::styled(" ▎ ", Style::default().fg(bar_color)),
            out,
        );
    }
}

fn strip_quote_prefix(raw: &str) -> &str {
    let trimmed = raw.trim_start();
    trimmed
        .strip_prefix('>')
        .map(|s| s.strip_prefix(' ').unwrap_or(s))
        .unwrap_or(trimmed)
}

fn detect_callout(first_line: &str, theme: &MonoTheme) -> Option<(&'static str, Color)> {
    match first_line {
        "[!NOTE]" => Some(("Note", theme.highlight)),
        "[!TIP]" => Some(("Tip", theme.success)),
        "[!IMPORTANT]" => Some(("Important", theme.accent)),
        "[!WARNING]" => Some(("Warning", theme.warning)),
        "[!CAUTION]" => Some(("Caution", theme.error)),
        _ => None,
    }
}

enum ListMarker {
    Bullet(usize),
    Task { indent: usize, checked: bool },
    Ordered { indent: usize, num: String },
}

struct ParsedListItem<'a> {
    marker: ListMarker,
    body: &'a str,
}

fn parse_list_item(raw: &str) -> Option<ParsedListItem<'_>> {
    let leading_spaces = raw.bytes().take_while(|&b| b == b' ').count();
    let indent_level = leading_spaces / 2;
    let rest = &raw[leading_spaces..];

    // Unordered or task list: "- ", "* ", "+ "
    if let Some(after_bullet) = rest
        .strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .or_else(|| rest.strip_prefix("+ "))
    {
        if let Some(body) = after_bullet
            .strip_prefix("[x] ")
            .or_else(|| after_bullet.strip_prefix("[X] "))
        {
            return Some(ParsedListItem {
                marker: ListMarker::Task {
                    indent: indent_level,
                    checked: true,
                },
                body,
            });
        }
        if let Some(body) = after_bullet.strip_prefix("[ ] ") {
            return Some(ParsedListItem {
                marker: ListMarker::Task {
                    indent: indent_level,
                    checked: false,
                },
                body,
            });
        }
        return Some(ParsedListItem {
            marker: ListMarker::Bullet(indent_level),
            body: after_bullet,
        });
    }

    // Ordered list: "1. " or "12) "
    let digits_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_len > 0 && digits_len <= 4 {
        let after_digits = &rest[digits_len..];
        if let Some(body) = after_digits
            .strip_prefix(". ")
            .or_else(|| after_digits.strip_prefix(") "))
        {
            return Some(ParsedListItem {
                marker: ListMarker::Ordered {
                    indent: indent_level,
                    num: format!("{}.", &rest[..digits_len]),
                },
                body,
            });
        }
    }

    None
}

fn render_list_item(
    item: ParsedListItem<'_>,
    width: usize,
    theme: &MonoTheme,
    out: &mut Vec<Line<'static>>,
) {
    let (first_prefix, cont_indent, base_style) = match item.marker {
        ListMarker::Bullet(level) => {
            let pad = " ".repeat((level.min(4)) * 2 + 1);
            let glyph = match level % 3 {
                0 => "• ",
                1 => "◦ ",
                _ => "▪ ",
            };
            let prefix_str = format!("{pad}{glyph}");
            let cont = " ".repeat(prefix_str.width());
            (
                Span::styled(prefix_str, Style::default().fg(theme.accent)),
                cont,
                Style::default().fg(theme.fg),
            )
        }
        ListMarker::Task { indent, checked } => {
            let pad = " ".repeat((indent.min(4)) * 2 + 1);
            let (glyph, color, text_style) = if checked {
                ("✓ ", theme.success, Style::default().fg(theme.subtle))
            } else {
                ("☐ ", theme.subtle, Style::default().fg(theme.fg))
            };
            let prefix_str = format!("{pad}{glyph}");
            let cont = " ".repeat(prefix_str.width());
            (
                Span::styled(
                    prefix_str,
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                cont,
                text_style,
            )
        }
        ListMarker::Ordered { indent, num } => {
            let pad = " ".repeat((indent.min(4)) * 2 + 1);
            let prefix_str = format!("{pad}{num} ");
            let cont = " ".repeat(prefix_str.width());
            (
                Span::styled(
                    prefix_str,
                    Style::default()
                        .fg(theme.orange)
                        .add_modifier(Modifier::BOLD),
                ),
                cont,
                Style::default().fg(theme.fg),
            )
        }
    };

    let spans = parse_inline(item.body.trim_end(), base_style, theme);
    wrap_styled_spans_with_styled_prefix(&spans, width, first_prefix, Span::raw(cont_indent), out);
}

fn render_table(rows: &[String], width: usize, theme: &MonoTheme, out: &mut Vec<Line<'static>>) {
    if rows.len() < 2 {
        return;
    }

    let header = split_table_row(&rows[0]);
    let alignments = parse_table_alignments(&rows[1]);
    let body: Vec<Vec<String>> = rows[2..].iter().map(|r| split_table_row(r)).collect();

    let col_count = header
        .len()
        .max(alignments.len())
        .max(body.iter().map(Vec::len).max().unwrap_or(0));
    if col_count == 0 {
        return;
    }

    let mut col_widths = vec![3usize; col_count];
    for (c, cell) in header.iter().enumerate() {
        col_widths[c] = col_widths[c].max(strip_inline_markers(cell).width());
    }
    for row in &body {
        for (c, cell) in row.iter().enumerate() {
            if c < col_count {
                col_widths[c] = col_widths[c].max(strip_inline_markers(cell).width());
            }
        }
    }

    // Fit columns inside available width: 1 left margin + (col_count + 1) borders + 2*col_count padding
    let overhead = 1 + (col_count + 1) + (col_count * 2);
    let budget = width.saturating_sub(overhead).max(col_count * 3);
    let total_w: usize = col_widths.iter().sum();
    if total_w > budget {
        for w in &mut col_widths {
            *w = ((*w * budget) / total_w).max(3);
        }
    }

    let border_style = Style::default().fg(theme.border);
    let draw_rule = |left: &str, mid: &str, right: &str| -> Line<'static> {
        let mut s = String::from(" ");
        s.push_str(left);
        for (idx, &w) in col_widths.iter().enumerate() {
            s.push_str(&"─".repeat(w + 2));
            s.push_str(if idx + 1 == col_count { right } else { mid });
        }
        Line::from(Span::styled(s, border_style))
    };

    out.push(draw_rule("┌", "┬", "┐"));

    // Header row
    let mut header_spans = vec![Span::styled(" │", border_style)];
    for (c, &col_w) in col_widths.iter().enumerate() {
        let raw_cell = header.get(c).map(String::as_str).unwrap_or("");
        let clean = strip_inline_markers(raw_cell);
        let align = alignments.get(c).copied().unwrap_or(ColAlign::Left);
        let formatted = align_cell(&clean, col_w, align);
        header_spans.push(Span::styled(
            format!(" {formatted} "),
            Style::default()
                .fg(theme.highlight)
                .add_modifier(Modifier::BOLD),
        ));
        header_spans.push(Span::styled("│", border_style));
    }
    out.push(Line::from(header_spans));
    out.push(draw_rule("├", "┼", "┤"));

    // Body rows
    for row in &body {
        let mut row_spans = vec![Span::styled(" │", border_style)];
        for (c, &col_w) in col_widths.iter().enumerate() {
            let raw_cell = row.get(c).map(String::as_str).unwrap_or("");
            let clean = strip_inline_markers(raw_cell);
            let align = alignments.get(c).copied().unwrap_or(ColAlign::Left);
            let formatted = align_cell(&clean, col_w, align);
            row_spans.push(Span::styled(
                format!(" {formatted} "),
                Style::default().fg(theme.fg),
            ));
            row_spans.push(Span::styled("│", border_style));
        }
        out.push(Line::from(row_spans));
    }

    out.push(draw_rule("└", "┴", "┘"));
}

fn split_table_row(raw: &str) -> Vec<String> {
    let trimmed = raw.trim().trim_start_matches('|').trim_end_matches('|');
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut chars = trimmed.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'|') {
            chars.next();
            current.push('|');
        } else if ch == '|' {
            cells.push(current.trim().to_string());
            current.clear();
        } else {
            current.push(ch);
        }
    }
    cells.push(current.trim().to_string());
    cells
}

fn is_table_separator(trimmed: &str) -> bool {
    if !trimmed.contains('-') || !trimmed.contains('|') {
        return false;
    }
    let cells = split_table_row(trimmed);
    !cells.is_empty()
        && cells.iter().all(|c| {
            let t = c.trim();
            !t.is_empty()
                && t.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
                && t.contains('-')
        })
}

fn parse_table_alignments(raw: &str) -> Vec<ColAlign> {
    split_table_row(raw)
        .into_iter()
        .map(|cell| {
            let t = cell.trim();
            let left = t.starts_with(':');
            let right = t.ends_with(':');
            match (left, right) {
                (true, true) => ColAlign::Center,
                (false, true) => ColAlign::Right,
                _ => ColAlign::Left,
            }
        })
        .collect()
}

fn align_cell(text: &str, width: usize, align: ColAlign) -> String {
    let clipped = clip_to_width_ellipsis(text, width);
    let w = clipped.width();
    let pad = width.saturating_sub(w);
    match align {
        ColAlign::Left => format!("{clipped}{}", " ".repeat(pad)),
        ColAlign::Right => format!("{}{clipped}", " ".repeat(pad)),
        ColAlign::Center => {
            let left = pad / 2;
            let right = pad - left;
            format!("{}{clipped}{}", " ".repeat(left), " ".repeat(right))
        }
    }
}

/// Parses inline Markdown syntax (`code`, **bold**, *italic*, ~~strike~~, [link](url), ![img](url)).
fn parse_inline(text: &str, base: Style, theme: &MonoTheme) -> Vec<StyledSpan> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    let flush_plain = |buf: &mut String, out: &mut Vec<StyledSpan>| {
        if !buf.is_empty() {
            out.push(StyledSpan {
                text: std::mem::take(buf),
                style: base,
            });
        }
    };

    while i < len {
        // Backslash escape
        if bytes[i] == b'\\' && i + 1 < len {
            let next = text[i + 1..].chars().next().unwrap();
            plain.push(next);
            i += 1 + next.len_utf8();
            continue;
        }

        // Inline code: `code`
        if bytes[i] == b'`' {
            let ticks = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            let rest = &text[i + ticks..];
            let delim = "`".repeat(ticks);
            if let Some(close) = rest.find(&delim) {
                flush_plain(&mut plain, &mut out);
                let code = rest[..close].trim();
                out.push(StyledSpan {
                    text: format!(" {code} "),
                    style: Style::default().bg(theme.code_bg()).fg(theme.cyan),
                });
                i += ticks + close + ticks;
                continue;
            }
        }

        // Image: ![alt](url)
        if bytes[i] == b'!'
            && i + 1 < len
            && bytes[i + 1] == b'['
            && let Some((alt, _url, consumed)) = parse_bracket_link(&text[i + 1..])
        {
            flush_plain(&mut plain, &mut out);
            let label = if alt.is_empty() { "image" } else { alt };
            out.push(StyledSpan {
                text: format!("[img: {label}]"),
                style: Style::default()
                    .fg(theme.magenta)
                    .add_modifier(Modifier::ITALIC),
            });
            i += 1 + consumed;
            continue;
        }

        // Link: [label](url) — also handles nested image badges [![alt](img)](url)
        if bytes[i] == b'['
            && let Some((label, url, consumed)) = parse_bracket_link(&text[i..])
        {
            flush_plain(&mut plain, &mut out);
            if let Some(after_bang) = label.strip_prefix('!')
                && let Some((alt, _, img_consumed)) = parse_bracket_link(after_bang)
                && img_consumed == after_bang.len()
            {
                let badge = if alt.trim().is_empty() { "badge" } else { alt.trim() };
                out.push(StyledSpan {
                    text: format!(" {badge} "),
                    style: Style::default()
                        .bg(theme.raised)
                        .fg(theme.highlight)
                        .add_modifier(Modifier::BOLD),
                });
            } else {
                out.push(StyledSpan {
                    text: label.to_string(),
                    style: base.fg(theme.highlight).add_modifier(Modifier::UNDERLINED),
                });
            }
            if !url.is_empty() && !url.starts_with('#') {
                out.push(StyledSpan {
                    text: " ↗".to_string(),
                    style: Style::default().fg(theme.subtle),
                });
            }
            i += consumed;
            continue;
        }

        // Bold + Italic: ***text***
        if text[i..].starts_with("***")
            && let Some(close) = text[i + 3..].find("***")
            && close > 0
        {
            flush_plain(&mut plain, &mut out);
            let inner = &text[i + 3..i + 3 + close];
            let style = base.add_modifier(Modifier::BOLD | Modifier::ITALIC);
            out.extend(parse_inline(inner, style, theme));
            i += close + 6;
            continue;
        }

        // Bold: **text** or __text__
        if text[i..].starts_with("**") || text[i..].starts_with("__") {
            let delim = &text[i..i + 2];
            if let Some(close) = text[i + 2..].find(delim)
                && close > 0
            {
                flush_plain(&mut plain, &mut out);
                let inner = &text[i + 2..i + 2 + close];
                let style = base.add_modifier(Modifier::BOLD);
                out.extend(parse_inline(inner, style, theme));
                i += close + 4;
                continue;
            }
        }

        // Strikethrough: ~~text~~
        if text[i..].starts_with("~~")
            && let Some(close) = text[i + 2..].find("~~")
            && close > 0
        {
            flush_plain(&mut plain, &mut out);
            let inner = &text[i + 2..i + 2 + close];
            let style = Style::default()
                .fg(theme.subtle)
                .add_modifier(Modifier::CROSSED_OUT);
            out.extend(parse_inline(inner, style, theme));
            i += close + 4;
            continue;
        }

        // Italic: *text* or _text_ (guard against snake_case_identifiers)
        if bytes[i] == b'*' || bytes[i] == b'_' {
            let delim = bytes[i] as char;
            let prev_is_alnum = i > 0
                && text[..i]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric);
            let next_is_space = text[i + 1..].chars().next().is_none_or(char::is_whitespace);

            if !(delim == '_' && prev_is_alnum)
                && !next_is_space
                && let Some(close) = find_closing_delim(&text[i + 1..], delim)
                && close > 0
            {
                flush_plain(&mut plain, &mut out);
                let inner = &text[i + 1..i + 1 + close];
                let style = base.add_modifier(Modifier::ITALIC);
                out.extend(parse_inline(inner, style, theme));
                i += close + 2;
                continue;
            }
        }

        let ch = text[i..].chars().next().unwrap();
        plain.push(ch);
        i += ch.len_utf8();
    }

    flush_plain(&mut plain, &mut out);
    out
}

fn find_closing_delim(s: &str, delim: char) -> Option<usize> {
    for (idx, ch) in s.char_indices() {
        if ch == delim {
            let prev = s[..idx].chars().next_back();
            if prev.is_some_and(char::is_whitespace) {
                continue;
            }
            if delim == '_'
                && s[idx + 1..]
                    .chars()
                    .next()
                    .is_some_and(char::is_alphanumeric)
            {
                continue;
            }
            return Some(idx);
        }
    }
    None
}

fn parse_bracket_link(s: &str) -> Option<(&str, &str, usize)> {
    let rest = s.strip_prefix('[')?;
    // Track nested `[` / `]` so `[![alt](img)](url)` matches the outer link cleanly.
    let mut depth = 1usize;
    let mut close_bracket = None;
    for (idx, ch) in rest.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    close_bracket = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let close_bracket = close_bracket?;
    let label = &rest[..close_bracket];
    let after_bracket = &rest[close_bracket + 1..];
    let after_paren = after_bracket.strip_prefix('(')?;

    // Track balanced parens inside URLs like `https://en.wikipedia.org/wiki/Rust_(lang)`.
    let mut p_depth = 1usize;
    let mut close_paren = None;
    for (idx, ch) in after_paren.char_indices() {
        match ch {
            '(' => p_depth += 1,
            ')' => {
                p_depth -= 1;
                if p_depth == 0 {
                    close_paren = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let close_paren = close_paren?;
    let url = &after_paren[..close_paren];
    let consumed = 1 + close_bracket + 1 + 1 + close_paren + 1;
    Some((label, url, consumed))
}

fn strip_inline_markers(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            let next = s[i + 1..].chars().next().unwrap();
            out.push(next);
            i += 1 + next.len_utf8();
            continue;
        }
        if bytes[i] == b'`' {
            let ticks = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            let rest = &s[i + ticks..];
            let delim = "`".repeat(ticks);
            if let Some(close) = rest.find(&delim) {
                out.push_str(rest[..close].trim());
                i += ticks + close + ticks;
                continue;
            }
        }
        if bytes[i] == b'['
            && let Some((label, _, consumed)) = parse_bracket_link(&s[i..])
        {
            out.push_str(&strip_inline_markers(label));
            i += consumed;
            continue;
        }
        if s[i..].starts_with("***")
            && let Some(close) = s[i + 3..].find("***")
            && close > 0
        {
            out.push_str(&strip_inline_markers(&s[i + 3..i + 3 + close]));
            i += close + 6;
            continue;
        }
        if (s[i..].starts_with("**") || s[i..].starts_with("~~"))
            && let Some(close) = s[i + 2..].find(&s[i..i + 2])
            && close > 0
        {
            out.push_str(&strip_inline_markers(&s[i + 2..i + 2 + close]));
            i += close + 4;
            continue;
        }
        if bytes[i] == b'*' {
            let next_is_space = s[i + 1..].chars().next().is_none_or(char::is_whitespace);
            if !next_is_space
                && let Some(close) = find_closing_delim(&s[i + 1..], '*')
                && close > 0
            {
                out.push_str(&strip_inline_markers(&s[i + 1..i + 1 + close]));
                i += close + 2;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn wrap_styled_spans(
    spans: &[StyledSpan],
    max_width: usize,
    first_prefix: &str,
    cont_prefix: &str,
    _theme: &MonoTheme,
    out: &mut Vec<Line<'static>>,
) {
    wrap_styled_spans_with_styled_prefix(
        spans,
        max_width,
        Span::raw(first_prefix.to_string()),
        Span::raw(cont_prefix.to_string()),
        out,
    );
}

fn wrap_styled_spans_with_styled_prefix(
    spans: &[StyledSpan],
    max_width: usize,
    first_prefix: Span<'static>,
    cont_prefix: Span<'static>,
    out: &mut Vec<Line<'static>>,
) {
    let first_w = first_prefix.content.width();
    let cont_w = cont_prefix.content.width();
    let mut current: Vec<Span<'static>> = vec![first_prefix];
    let mut used = first_w;
    let mut has_content = false;

    for sp in spans {
        for token in split_preserving_spaces(&sp.text) {
            let tok_w = token.width();
            let is_space = token.chars().all(char::is_whitespace);

            if is_space && !has_content {
                continue;
            }

            if used + tok_w > max_width && has_content {
                out.push(Line::from(std::mem::take(&mut current)));
                current.push(cont_prefix.clone());
                used = cont_w;
                has_content = false;
                if is_space {
                    continue;
                }
            }

            // If a single word exceeds the remaining line width on a fresh line, break by char
            if used + tok_w > max_width && !has_content {
                let mut chunk = String::new();
                let mut chunk_w = 0;
                for ch in token.chars() {
                    let cw = ch.width().unwrap_or(0);
                    if used + chunk_w + cw > max_width && !chunk.is_empty() {
                        current.push(Span::styled(std::mem::take(&mut chunk), sp.style));
                        out.push(Line::from(std::mem::take(&mut current)));
                        current.push(cont_prefix.clone());
                        used = cont_w;
                        chunk_w = 0;
                    }
                    chunk.push(ch);
                    chunk_w += cw;
                }
                if !chunk.is_empty() {
                    current.push(Span::styled(chunk, sp.style));
                    used += chunk_w;
                    has_content = true;
                }
            } else {
                current.push(Span::styled(token.to_string(), sp.style));
                used += tok_w;
                has_content = true;
            }
        }
    }

    if has_content || current.len() > 1 {
        out.push(Line::from(current));
    }
}

fn split_preserving_spaces(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_space: Option<bool> = None;

    for (idx, ch) in s.char_indices() {
        let ws = ch.is_whitespace();
        match in_space {
            None => {
                in_space = Some(ws);
                start = idx;
            }
            Some(prev) if prev != ws => {
                parts.push(&s[start..idx]);
                start = idx;
                in_space = Some(ws);
            }
            _ => {}
        }
    }
    if start < s.len() {
        parts.push(&s[start..]);
    }
    parts
}

fn parse_heading(trimmed: &str) -> Option<(usize, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = trimmed[hashes..].strip_prefix(' ')?.trim();
    // CommonMark: optional closing `#` sequence is only stripped when preceded by whitespace.
    let without_trailing = rest.trim_end_matches('#');
    let cleaned = if without_trailing.len() < rest.len()
        && (without_trailing.is_empty() || without_trailing.ends_with(char::is_whitespace))
    {
        without_trailing.trim()
    } else {
        rest
    };
    if cleaned.is_empty() {
        return None;
    }
    Some((hashes, cleaned))
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let no_spaces: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if no_spaces.len() < 3 {
        return false;
    }
    let first = no_spaces.chars().next().unwrap();
    matches!(first, '-' | '*' | '_') && no_spaces.chars().all(|c| c == first)
}

fn clip_to_width(s: &str, max_width: usize) -> String {
    if s.width() <= max_width {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in s.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > max_width {
            break;
        }
        out.push(ch);
        used += w;
    }
    out
}

fn clip_to_width_ellipsis(s: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if s.width() <= max_width {
        return s.to_string();
    }
    if max_width == 1 {
        return "…".to_string();
    }
    let mut out = clip_to_width(s, max_width - 1);
    out.push('…');
    out
}
