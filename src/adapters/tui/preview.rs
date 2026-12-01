use ratatui::Frame;
use ratatui::layout::{Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    List, ListItem, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState,
};
use unicode_width::UnicodeWidthStr;

use crate::adapters::tui::markdown::render_markdown;
use crate::adapters::tui::state::{AppState, MarkdownCache, TabState};
use crate::adapters::tui::theme::MonoTheme;
use crate::adapters::tui::view::{entry_base_style, entry_icon, panel_block, truncate};
use crate::domain::entry::{PreviewContent, PreviewLine, format_size};

fn ensure_markdown_cache(
    tab: &TabState,
    lines: &[PreviewLine],
    truncated: bool,
    total_lines: usize,
    inner_width: usize,
    theme: &MonoTheme,
) -> usize {
    let mut cache = tab.markdown_cache.borrow_mut();
    let hit = cache.as_ref().is_some_and(|c| {
        c.preview_version == tab.preview_version
            && c.width == inner_width
            && c.theme_name == theme.name
    });
    if !hit {
        let mut md_lines = render_markdown(lines, inner_width, theme);
        if truncated {
            md_lines.push(Line::default());
            md_lines.push(Line::from(Span::styled(
                format!("  … truncated ({total_lines} total lines)"),
                Style::default()
                    .fg(theme.subtle)
                    .add_modifier(Modifier::ITALIC),
            )));
        }
        let len = md_lines.len();
        tab.rendered_md_lines.set(len);
        *cache = Some(MarkdownCache {
            preview_version: tab.preview_version,
            width: inner_width,
            theme_name: theme.name,
            lines: md_lines,
        });
        len
    } else {
        let len = cache.as_ref().map_or(0, |c| c.lines.len());
        tab.rendered_md_lines.set(len);
        len
    }
}

fn render_vertical_scrollbar(
    frame: &mut Frame,
    area: Rect,
    total_items: usize,
    visible_items: usize,
    position: usize,
    theme: &MonoTheme,
) {
    if total_items <= visible_items || area.height <= 2 || area.width <= 2 {
        return;
    }
    let mut sb_state = ScrollbarState::new(total_items.saturating_sub(1)).position(position);
    let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
        .begin_symbol(None)
        .end_symbol(None)
        .track_symbol(Some("│"))
        .thumb_symbol("┃")
        .track_style(Style::default().fg(theme.border))
        .thumb_style(Style::default().fg(theme.highlight));
    frame.render_stateful_widget(
        scrollbar,
        area.inner(Margin {
            vertical: 1,
            horizontal: 0,
        }),
        &mut sb_state,
    );
}

pub fn render_preview_column(frame: &mut Frame, state: &AppState, area: Rect) {
    let theme = state.theme;
    let tab = state.tab();
    let inner_width = area.width.saturating_sub(2) as usize;
    let inner_height = area.height.saturating_sub(2) as usize;

    // Warm Markdown cache before computing title so rendered line count & % are exact.
    if let PreviewContent::Text {
        lines,
        truncated,
        total_lines,
        language,
    } = &tab.preview
        && language.eq_ignore_ascii_case("markdown")
        && !state.markdown_raw
    {
        ensure_markdown_cache(tab, lines, *truncated, *total_lines, inner_width, theme);
    }

    let (title, is_rendered_md) = preview_title(state, inner_height);

    let block = panel_block(
        title,
        Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD),
        theme.border,
        theme,
    );

    match &tab.preview {
        PreviewContent::Empty => {
            let p = Paragraph::new(Line::from(Span::styled(
                " No preview available",
                Style::default().fg(theme.subtle),
            )))
            .block(block);
            frame.render_widget(p, area);
        }
        PreviewContent::Loading => {
            let p = Paragraph::new(Line::from(Span::styled(
                " Loading preview…",
                Style::default().fg(theme.subtle),
            )))
            .block(block);
            frame.render_widget(p, area);
        }
        PreviewContent::Error(err) => {
            let p = Paragraph::new(Line::from(Span::styled(
                format!(" {err}"),
                Style::default().fg(theme.error),
            )))
            .block(block)
            .wrap(ratatui::widgets::Wrap { trim: false });
            frame.render_widget(p, area);
        }
        PreviewContent::Binary { size, mime_hint } => {
            let lines = vec![
                Line::default(),
                Line::from(vec![
                    Span::styled("  Type  ", Style::default().fg(theme.subtle)),
                    Span::styled(
                        mime_hint.as_str(),
                        Style::default().fg(theme.cyan).add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("  Size  ", Style::default().fg(theme.subtle)),
                    Span::styled(format_size(*size), Style::default().fg(theme.fg)),
                ]),
                Line::default(),
                Line::from(Span::styled(
                    "  Press Enter or 'o' to open in $EDITOR",
                    Style::default().fg(theme.subtle),
                )),
            ];
            frame.render_widget(Paragraph::new(lines).block(block), area);
        }
        PreviewContent::Image {
            width,
            height,
            size,
            format,
            rows,
        } => {
            let mut lines: Vec<Line<'static>> = Vec::with_capacity(rows.len() + 2);
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {format} "),
                    Style::default()
                        .fg(theme.magenta)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{width}×{height} · {}", format_size(*size)),
                    Style::default().fg(theme.subtle),
                ),
            ]));
            let max_cols = inner_width.saturating_sub(2);
            let max_rows = inner_height.saturating_sub(1);
            for row in rows.iter().take(max_rows) {
                let mut spans = vec![Span::raw("  ")];
                for &((tr, tg, tb), (br, bg, bb)) in row.cells.iter().take(max_cols) {
                    spans.push(Span::styled(
                        "▀",
                        Style::default()
                            .fg(Color::Rgb(tr, tg, tb))
                            .bg(Color::Rgb(br, bg, bb)),
                    ));
                }
                lines.push(Line::from(spans));
            }
            frame.render_widget(Paragraph::new(lines).block(block), area);
        }
        PreviewContent::Archive {
            entries,
            truncated,
            total_entries,
            ..
        } => {
            if entries.is_empty() {
                let p = Paragraph::new(Line::from(Span::styled(
                    " (empty archive)",
                    Style::default().fg(theme.subtle),
                )))
                .block(block);
                frame.render_widget(p, area);
                return;
            }
            let start = tab.preview_scroll.min(entries.len().saturating_sub(1));
            let mut items: Vec<ListItem> = entries
                .iter()
                .skip(start)
                .take(inner_height.max(1))
                .map(|name| {
                    let is_dir = name.ends_with('/');
                    let (icon, style) = if is_dir {
                        (
                            "▸",
                            Style::default()
                                .fg(theme.highlight)
                                .add_modifier(Modifier::BOLD),
                        )
                    } else {
                        ("·", Style::default().fg(theme.fg))
                    };
                    let text = truncate(&format!(" {icon} {name}"), inner_width);
                    ListItem::new(Line::from(Span::styled(text, style)))
                })
                .collect();
            if *truncated && items.len() < inner_height {
                items.push(ListItem::new(Line::from(Span::styled(
                    format!("  … truncated ({total_entries} total entries)"),
                    Style::default()
                        .fg(theme.subtle)
                        .add_modifier(Modifier::ITALIC),
                ))));
            }
            frame.render_widget(List::new(items).block(block), area);
            render_vertical_scrollbar(
                frame,
                area,
                entries.len(),
                inner_height.max(1),
                start,
                theme,
            );
        }
        PreviewContent::BrokenSymlink { target } => {
            let target_str = target
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "(unknown)".to_string());
            let lines = vec![
                Line::default(),
                Line::from(vec![
                    Span::styled("  Type    ", Style::default().fg(theme.subtle)),
                    Span::styled(
                        "Broken symlink",
                        Style::default()
                            .fg(theme.error)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("  Target  ", Style::default().fg(theme.subtle)),
                    Span::styled(target_str, Style::default().fg(theme.warning)),
                ]),
                Line::default(),
                Line::from(Span::styled(
                    "  The symlink target does not exist.",
                    Style::default().fg(theme.subtle),
                )),
            ];
            frame.render_widget(
                Paragraph::new(lines)
                    .block(block)
                    .wrap(ratatui::widgets::Wrap { trim: false }),
                area,
            );
        }
        PreviewContent::Directory(entries) => {
            if entries.is_empty() {
                let p = Paragraph::new(Line::from(Span::styled(
                    " (empty directory)",
                    Style::default().fg(theme.subtle),
                )))
                .block(block);
                frame.render_widget(p, area);
                return;
            }
            let start = tab.preview_scroll.min(entries.len().saturating_sub(1));
            let icon_cfg = state.config.icons;
            let items: Vec<ListItem> = entries
                .iter()
                .skip(start)
                .take(inner_height.max(1))
                .map(|entry| {
                    let icon = entry_icon(entry, icon_cfg);
                    let size_str = if entry.is_dir() {
                        String::new()
                    } else {
                        format!(" {}", format_size(entry.size))
                    };
                    let budget = inner_width.saturating_sub(size_str.width() + 1);
                    let text = truncate(&format!(" {icon} {}", entry.name), budget);
                    let pad = inner_width.saturating_sub(text.width() + size_str.width() + 1);
                    ListItem::new(Line::from(vec![
                        Span::styled(text, entry_base_style(entry, theme)),
                        Span::raw(" ".repeat(pad)),
                        Span::styled(size_str, Style::default().fg(theme.subtle)),
                    ]))
                })
                .collect();
            frame.render_widget(List::new(items).block(block), area);
            render_vertical_scrollbar(
                frame,
                area,
                entries.len(),
                inner_height.max(1),
                start,
                theme,
            );
        }
        PreviewContent::Text {
            lines,
            truncated,
            total_lines,
            ..
        } => {
            if is_rendered_md {
                let cache = tab.markdown_cache.borrow();
                if let Some(cached) = cache.as_ref() {
                    let total_md = cached.lines.len();
                    let max_start = total_md.saturating_sub(1);
                    let start = tab.preview_scroll.min(max_start);
                    let visible: Vec<Line<'static>> = cached
                        .lines
                        .iter()
                        .skip(start)
                        .take(inner_height.max(1))
                        .cloned()
                        .collect();
                    frame.render_widget(Paragraph::new(visible).block(block), area);
                    render_vertical_scrollbar(
                        frame,
                        area,
                        total_md,
                        inner_height.max(1),
                        start,
                        theme,
                    );
                }
            } else {
                let gutter_w = (*total_lines).max(1).to_string().len().clamp(3, 6);
                let start = tab.preview_scroll.min(lines.len().saturating_sub(1));
                let mut rendered: Vec<Line<'static>> = lines
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take(inner_height.max(1))
                    .map(|(idx, pl)| {
                        let mut spans = vec![
                            Span::styled(
                                format!("{:>width$} ", idx + 1, width = gutter_w),
                                Style::default().fg(theme.subtle),
                            ),
                            Span::styled("│ ", Style::default().fg(theme.border)),
                        ];

                        let code_budget = inner_width.saturating_sub(gutter_w + 3);
                        let mut used = 0usize;
                        for sp in &pl.spans {
                            if used >= code_budget {
                                break;
                            }
                            let mut style = Style::default().fg(theme.fg);
                            if let Some((r, g, b)) = sp.fg {
                                style = style.fg(theme.adapt_syntax_color(r, g, b));
                            }
                            if sp.bold {
                                style = style.add_modifier(Modifier::BOLD);
                            }
                            if sp.italic {
                                style = style.add_modifier(Modifier::ITALIC);
                            }
                            let remaining = code_budget - used;
                            let clipped = truncate(&sp.text, remaining);
                            used += clipped.width();
                            if !clipped.is_empty() {
                                spans.push(Span::styled(clipped, style));
                            }
                        }
                        Line::from(spans)
                    })
                    .collect();

                if *truncated && rendered.len() < inner_height {
                    rendered.push(Line::from(Span::styled(
                        format!(
                            "{}  … truncated ({total_lines} total lines)",
                            " ".repeat(gutter_w)
                        ),
                        Style::default().fg(theme.subtle),
                    )));
                }

                frame.render_widget(Paragraph::new(rendered).block(block), area);
                render_vertical_scrollbar(
                    frame,
                    area,
                    lines.len(),
                    inner_height.max(1),
                    start,
                    theme,
                );
            }
        }
    }
}

fn preview_title(state: &AppState, inner_height: usize) -> (String, bool) {
    let tab = state.tab();
    match &tab.preview {
        PreviewContent::Text {
            lines,
            language,
            total_lines,
            ..
        } => {
            let is_md = language.eq_ignore_ascii_case("markdown");
            let is_rendered_md = is_md && !state.markdown_raw;
            let mode_tag = if is_md {
                if state.markdown_raw {
                    " [raw]"
                } else {
                    " [md]"
                }
            } else {
                ""
            };
            let effective_lines = if is_rendered_md {
                let cached_len = tab.rendered_md_lines.get();
                if cached_len > 0 {
                    cached_len
                } else {
                    lines.len()
                }
            } else {
                lines.len()
            };
            let scroll_tag = if tab.preview_scroll > 0 && effective_lines > inner_height.max(1) {
                let pct = ((tab.preview_scroll + 1) * 100 / effective_lines).min(100);
                format!(" · {pct}%")
            } else {
                String::new()
            };
            (
                format!(" Preview · {language}{mode_tag} ({total_lines}L{scroll_tag}) "),
                is_rendered_md,
            )
        }
        PreviewContent::Directory(entries) => (format!(" Directory ({}) ", entries.len()), false),
        PreviewContent::Binary { mime_hint, .. } => (format!(" {mime_hint} "), false),
        PreviewContent::Image {
            width,
            height,
            format,
            ..
        } => (format!(" Image · {format} ({width}×{height}) "), false),
        PreviewContent::Archive {
            format,
            total_entries,
            ..
        } => (format!(" Archive · {format} ({total_entries}) "), false),
        PreviewContent::BrokenSymlink { .. } => (" Broken Symlink ".to_string(), false),
        _ => (" Preview ".to_string(), false),
    }
}
