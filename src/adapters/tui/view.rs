use chrono::{DateTime, Local};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};

use crate::adapters::tui::state::{AppState, InputKind, Modal, VERSION};
use crate::adapters::tui::theme::{MonoTheme, THEMES};
use crate::domain::entry::{
    ClipboardMode, EntryKind, FileEntry, PreviewContent, SortField, format_permissions, format_size,
};

pub fn render(frame: &mut Frame, state: &AppState) {
    let area = frame.area();
    let theme = state.theme;

    let bg_block = Block::default().style(Style::default().bg(theme.bg).fg(theme.fg));
    frame.render_widget(bg_block, area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Header + tabs + cwd
            Constraint::Min(3),    // Miller columns
            Constraint::Length(1), // Metadata / status bar
            Constraint::Length(1), // Footer (? help + version)
        ])
        .split(area);

    render_header(frame, state, chunks[0]);
    render_miller_columns(frame, state, chunks[1]);
    render_status_bar(frame, state, chunks[2]);
    render_footer(frame, state, chunks[3]);

    render_modal(frame, state, area);
}

fn render_header(frame: &mut Frame, state: &AppState, area: Rect) {
    let theme = state.theme;
    let tab = state.tab();
    let bar_style = Style::default().bg(theme.surface).fg(theme.fg);

    frame.render_widget(Block::default().style(bar_style), area);

    let mut spans = vec![
        Span::styled(
            " Mono",
            bar_style.fg(theme.mono).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "Files ",
            bar_style
                .fg(theme.brand_accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("│ ", bar_style.fg(theme.border)),
    ];

    if state.tabs.len() > 1 {
        for (idx, t) in state.tabs.iter().enumerate() {
            let label = format!(" {}:{} ", idx + 1, truncate(&t.title(), 12));
            let style = if idx == state.active_tab {
                Style::default()
                    .bg(theme.selected)
                    .fg(theme.selected_fg)
                    .add_modifier(Modifier::BOLD)
            } else {
                bar_style.fg(theme.subtle)
            };
            spans.push(Span::styled(label, style));
        }
        spans.push(Span::styled(" │ ", bar_style.fg(theme.border)));
    }

    let cwd_str = shorten_home(&tab.cwd.display().to_string());
    spans.push(Span::styled(
        cwd_str,
        bar_style.fg(theme.highlight).add_modifier(Modifier::BOLD),
    ));

    if !tab.filter.is_empty() {
        spans.push(Span::styled(
            format!("  [filter: {}]", tab.filter),
            bar_style.fg(theme.warning).add_modifier(Modifier::BOLD),
        ));
    }

    let mut right_badges = Vec::new();
    if state.show_hidden {
        right_badges.push(Span::styled(
            " HIDDEN ",
            bar_style.fg(theme.cyan).add_modifier(Modifier::BOLD),
        ));
    }
    let arrow = if state.sort.reverse { "↑" } else { "↓" };
    right_badges.push(Span::styled(
        format!(" {}{} ", state.sort.field.label(), arrow),
        bar_style.fg(theme.accent),
    ));
    if let Some(clip) = &state.clipboard {
        let tag = match clip.mode {
            ClipboardMode::Copy => format!(" YANK:{} ", clip.paths.len()),
            ClipboardMode::Cut => format!(" CUT:{} ", clip.paths.len()),
        };
        right_badges.push(Span::styled(
            tag,
            bar_style.fg(theme.warning).add_modifier(Modifier::BOLD),
        ));
    }

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(10), Constraint::Length(30)])
        .split(area);

    frame.render_widget(Paragraph::new(Line::from(spans)).style(bar_style), cols[0]);
    frame.render_widget(
        Paragraph::new(Line::from(right_badges))
            .style(bar_style)
            .alignment(Alignment::Right),
        cols[1],
    );
}

fn render_miller_columns(frame: &mut Frame, state: &AppState, area: Rect) {
    if area.width >= 100 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(18),
                Constraint::Percentage(42),
                Constraint::Percentage(40),
            ])
            .split(area);
        render_parent_column(frame, state, cols[0]);
        render_current_column(frame, state, cols[1]);
        render_preview_column(frame, state, cols[2]);
    } else if area.width >= 60 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(area);
        render_current_column(frame, state, cols[0]);
        render_preview_column(frame, state, cols[1]);
    } else {
        render_current_column(frame, state, area);
    }
}

fn render_parent_column(frame: &mut Frame, state: &AppState, area: Rect) {
    let theme = state.theme;
    let tab = state.tab();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.bg))
        .title(Span::styled(" Parent ", Style::default().fg(theme.subtle)));

    if tab.parent_entries.is_empty() {
        let empty = Paragraph::new(Line::from(Span::styled(
            " (root)",
            Style::default().fg(theme.subtle),
        )))
        .block(block);
        frame.render_widget(empty, area);
        return;
    }

    let inner_width = area.width.saturating_sub(2) as usize;
    let active_idx = tab.parent_entries.iter().position(|e| e.path == tab.cwd);

    let items: Vec<ListItem> = tab
        .parent_entries
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let is_active = active_idx == Some(idx);
            let icon = entry_icon(entry);
            let name = truncate(&format!(" {icon} {}", entry.name), inner_width);
            let style = if is_active {
                Style::default()
                    .bg(theme.selected)
                    .fg(theme.selected_fg)
                    .add_modifier(Modifier::BOLD)
            } else {
                entry_base_style(entry, theme)
            };
            ListItem::new(Line::from(Span::styled(name, style)))
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(theme.selected));

    let mut list_state = ListState::default();
    list_state.select(active_idx);
    frame.render_stateful_widget(list, area, &mut list_state);
}

fn render_current_column(frame: &mut Frame, state: &AppState, area: Rect) {
    let theme = state.theme;
    let tab = state.tab();
    let count_title = if tab.visible_entries.is_empty() {
        " Files (0) ".to_string()
    } else {
        format!(
            " Files ({}/{}) ",
            tab.cursor + 1,
            tab.visible_entries.len()
        )
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.highlight))
        .style(Style::default().bg(theme.bg))
        .title(Span::styled(
            count_title,
            Style::default()
                .fg(theme.highlight)
                .add_modifier(Modifier::BOLD),
        ));

    if tab.loading_dir && tab.visible_entries.is_empty() {
        let p = Paragraph::new(Line::from(Span::styled(
            " Loading...",
            Style::default().fg(theme.subtle),
        )))
        .block(block);
        frame.render_widget(p, area);
        return;
    }

    if tab.visible_entries.is_empty() {
        let msg = if tab.filter.is_empty() {
            " (empty directory)"
        } else {
            " (no matching entries)"
        };
        let p = Paragraph::new(Line::from(Span::styled(
            msg,
            Style::default().fg(theme.subtle),
        )))
        .block(block);
        frame.render_widget(p, area);
        return;
    }

    let inner_width = area.width.saturating_sub(2) as usize;
    let items: Vec<ListItem> = tab
        .visible_entries
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let is_cursor = idx == tab.cursor;
            let is_selected = tab.selected.contains(&entry.path);
            let lead = if is_cursor {
                "▎"
            } else if is_selected {
                "●"
            } else {
                " "
            };
            let icon = entry_icon(entry);
            let size_str = if entry.is_dir() {
                String::new()
            } else {
                format!("{} ", format_size(entry.size))
            };
            let prefix_w = 4; // lead(1) + space(1) + icon(1) + space(1)
            let right_w = if size_str.is_empty() {
                0
            } else {
                size_str.chars().count() + 1
            };
            let name_budget = inner_width.saturating_sub(prefix_w + right_w);
            let display_name = truncate(&entry.name, name_budget);
            let pad = inner_width.saturating_sub(
                prefix_w + display_name.chars().count() + size_str.chars().count(),
            );

            let row_bg = if is_cursor { theme.selected } else { theme.bg };
            let lead_style = if is_selected {
                Style::default()
                    .bg(row_bg)
                    .fg(theme.warning)
                    .add_modifier(Modifier::BOLD)
            } else if is_cursor {
                Style::default()
                    .bg(row_bg)
                    .fg(theme.brand_accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(row_bg).fg(theme.subtle)
            };

            let name_style = if is_cursor {
                entry_base_style(entry, theme)
                    .bg(row_bg)
                    .fg(if entry.is_dir() {
                        theme.highlight
                    } else {
                        theme.selected_fg
                    })
                    .add_modifier(Modifier::BOLD)
            } else {
                entry_base_style(entry, theme).bg(row_bg)
            };

            let icon_style = entry_base_style(entry, theme).bg(row_bg);
            let size_style = Style::default()
                .bg(row_bg)
                .fg(if is_cursor { theme.cyan } else { theme.subtle });

            let line = Line::from(vec![
                Span::styled(format!("{lead} "), lead_style),
                Span::styled(format!("{icon} "), icon_style),
                Span::styled(display_name, name_style),
                Span::styled(" ".repeat(pad), Style::default().bg(row_bg)),
                Span::styled(size_str, size_style),
            ]);
            ListItem::new(line)
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(theme.selected));

    let mut list_state = ListState::default();
    list_state.select(Some(tab.cursor));
    frame.render_stateful_widget(list, area, &mut list_state);
}

fn render_preview_column(frame: &mut Frame, state: &AppState, area: Rect) {
    let theme = state.theme;
    let tab = state.tab();

    let title = match &tab.preview {
        PreviewContent::Text {
            language,
            total_lines,
            ..
        } => format!(" Preview · {language} ({total_lines}L) "),
        PreviewContent::Directory(entries) => format!(" Directory ({}) ", entries.len()),
        PreviewContent::Binary { mime_hint, .. } => format!(" {mime_hint} "),
        _ => " Preview ".to_string(),
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.bg))
        .title(Span::styled(
            title,
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ));

    let inner_width = area.width.saturating_sub(2) as usize;
    let inner_height = area.height.saturating_sub(2) as usize;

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
                " Loading preview...",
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
            .wrap(Wrap { trim: false });
            frame.render_widget(p, area);
        }
        PreviewContent::Binary { size, mime_hint } => {
            let lines = vec![
                Line::from(""),
                Line::from(Span::styled(
                    format!("  Type: {mime_hint}"),
                    Style::default().fg(theme.cyan).add_modifier(Modifier::BOLD),
                )),
                Line::from(Span::styled(
                    format!("  Size: {}", format_size(*size)),
                    Style::default().fg(theme.fg),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "  Press Enter or 'o' to open in editor",
                    Style::default().fg(theme.subtle),
                )),
            ];
            frame.render_widget(Paragraph::new(lines).block(block), area);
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
            let items: Vec<ListItem> = entries
                .iter()
                .take(inner_height.max(1))
                .map(|entry| {
                    let icon = entry_icon(entry);
                    let text = truncate(&format!(" {icon} {}", entry.name), inner_width);
                    ListItem::new(Line::from(Span::styled(
                        text,
                        entry_base_style(entry, theme),
                    )))
                })
                .collect();
            frame.render_widget(List::new(items).block(block), area);
        }
        PreviewContent::Text {
            lines,
            truncated,
            total_lines,
            language,
        } => {
            let is_markdown = language.eq_ignore_ascii_case("markdown");
            let start = tab.preview_scroll.min(lines.len().saturating_sub(1));
            let mut rendered: Vec<Line> = lines
                .iter()
                .enumerate()
                .skip(start)
                .take(inner_height.max(1))
                .map(|(idx, pl)| {
                    let mut spans = vec![
                        Span::styled(
                            format!("{:>4} ", idx + 1),
                            Style::default().fg(theme.subtle),
                        ),
                        Span::styled("│ ", Style::default().fg(theme.border)),
                    ];

                    let full_text: String = pl.spans.iter().map(|s| s.text.as_str()).collect();
                    let trimmed = full_text.trim_start();

                    if is_markdown && trimmed.starts_with('#') {
                        spans.push(Span::styled(
                            full_text,
                            Style::default()
                                .fg(theme.highlight)
                                .add_modifier(Modifier::BOLD),
                        ));
                    } else if is_markdown && trimmed.starts_with('|') {
                        spans.push(Span::styled(full_text, Style::default().fg(theme.cyan)));
                    } else if is_markdown
                        && (trimmed.starts_with("```") || trimmed.starts_with("~~~"))
                    {
                        spans.push(Span::styled(full_text, Style::default().fg(theme.orange)));
                    } else {
                        for sp in &pl.spans {
                            let mut style = Style::default().fg(theme.fg);
                            if !theme.is_light
                                && let Some((r, g, b)) = sp.fg
                            {
                                style = style.fg(boost_contrast(r, g, b));
                            }
                            if sp.bold {
                                style = style.add_modifier(Modifier::BOLD);
                            }
                            if sp.italic {
                                style = style.add_modifier(Modifier::ITALIC);
                            }
                            spans.push(Span::styled(sp.text.clone(), style));
                        }
                    }
                    Line::from(spans)
                })
                .collect();

            if *truncated && rendered.len() < inner_height {
                rendered.push(Line::from(Span::styled(
                    format!("      … truncated ({total_lines} total lines)"),
                    Style::default().fg(theme.subtle),
                )));
            }

            let paragraph = Paragraph::new(rendered).block(block);
            if is_markdown {
                frame.render_widget(paragraph.wrap(Wrap { trim: false }), area);
            } else {
                frame.render_widget(paragraph, area);
            }
        }
    }
}

fn boost_contrast(r: u8, g: u8, b: u8) -> Color {
    // Lift very dim grey syntect spans so they stay legible on dark Mono themes
    let luma = (r as u16 * 299 + g as u16 * 587 + b as u16 * 114) / 1000;
    if luma < 115 {
        Color::Rgb(
            r.saturating_add(40),
            g.saturating_add(44),
            b.saturating_add(52),
        )
    } else {
        Color::Rgb(r, g, b)
    }
}

fn render_status_bar(frame: &mut Frame, state: &AppState, area: Rect) {
    let theme = state.theme;
    let tab = state.tab();

    if let Some(notice) = &state.notice {
        let color = if notice.is_error {
            theme.error
        } else {
            theme.success
        };
        let p = Paragraph::new(Line::from(vec![
            Span::styled(" ● ", Style::default().fg(color)),
            Span::styled(
                notice.text.clone(),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ),
        ]));
        frame.render_widget(p, area);
        return;
    }

    let mut spans = Vec::new();
    if let Some(entry) = tab.current_entry() {
        let perms = format_permissions(entry.permissions_mode, entry.is_dir(), entry.is_symlink);
        let modified = entry
            .modified
            .map(|t| {
                let dt: DateTime<Local> = t.into();
                dt.format("%Y-%m-%d %H:%M").to_string()
            })
            .unwrap_or_else(|| "----/--/-- --:--".to_string());

        spans.push(Span::styled(
            format!(" {perms} "),
            Style::default().fg(theme.cyan),
        ));
        spans.push(Span::styled("│ ", Style::default().fg(theme.border)));
        spans.push(Span::styled(
            format!("{} ", format_size(entry.size)),
            Style::default().fg(theme.orange),
        ));
        spans.push(Span::styled("│ ", Style::default().fg(theme.border)));
        spans.push(Span::styled(
            format!("{modified} "),
            Style::default().fg(theme.subtle),
        ));
        if let Some(target) = &entry.symlink_target {
            spans.push(Span::styled(
                format!(" → {}", target.display()),
                Style::default().fg(theme.accent),
            ));
        }
    }

    if !tab.selected.is_empty() {
        spans.push(Span::styled(
            format!("  [{} selected]", tab.selected.len()),
            Style::default()
                .fg(theme.warning)
                .add_modifier(Modifier::BOLD),
        ));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_footer(frame: &mut Frame, state: &AppState, area: Rect) {
    let theme = state.theme;
    let bar_style = Style::default().bg(theme.surface).fg(theme.fg);
    frame.render_widget(Block::default().style(bar_style), area);

    let key_style = bar_style
        .fg(theme.highlight)
        .add_modifier(Modifier::BOLD);
    let act_style = bar_style.fg(theme.subtle);

    let hints = if area.width >= 112 {
        vec![
            Span::styled(" hjkl", key_style),
            Span::styled(" nav  ", act_style),
            Span::styled("a", key_style),
            Span::styled(" create  ", act_style),
            Span::styled("r", key_style),
            Span::styled(" rename  ", act_style),
            Span::styled("y/x/p", key_style),
            Span::styled(" copy/cut/paste  ", act_style),
            Span::styled("d/D", key_style),
            Span::styled(" trash/del  ", act_style),
            Span::styled("f/s", key_style),
            Span::styled(" filter/search  ", act_style),
            Span::styled("T", key_style),
            Span::styled(" theme  ", act_style),
            Span::styled("?", key_style),
            Span::styled(" help  ", act_style),
            Span::styled("q", key_style),
            Span::styled(" quit", act_style),
        ]
    } else if area.width >= 82 {
        vec![
            Span::styled(" hjkl", key_style),
            Span::styled(" nav  ", act_style),
            Span::styled("a", key_style),
            Span::styled(" new  ", act_style),
            Span::styled("r", key_style),
            Span::styled(" rename  ", act_style),
            Span::styled("d/D", key_style),
            Span::styled(" del  ", act_style),
            Span::styled("f/s", key_style),
            Span::styled(" find  ", act_style),
            Span::styled("T", key_style),
            Span::styled(" theme  ", act_style),
            Span::styled("?", key_style),
            Span::styled(" help  ", act_style),
            Span::styled("q", key_style),
            Span::styled(" quit", act_style),
        ]
    } else {
        vec![
            Span::styled(" hjkl", key_style),
            Span::styled(" nav  ", act_style),
            Span::styled("T", key_style),
            Span::styled(" theme  ", act_style),
            Span::styled("?", key_style),
            Span::styled(" help  ", act_style),
            Span::styled("q", key_style),
            Span::styled(" quit", act_style),
        ]
    };

    let version_width = (VERSION.len() + 2) as u16;
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(10), Constraint::Length(version_width)])
        .split(area);

    frame.render_widget(Paragraph::new(Line::from(hints)).style(bar_style), cols[0]);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!("{VERSION} "),
            bar_style.fg(theme.brand_accent),
        )))
        .style(bar_style)
        .alignment(Alignment::Right),
        cols[1],
    );
}

fn render_modal(frame: &mut Frame, state: &AppState, area: Rect) {
    let theme = state.theme;
    match &state.modal {
        Modal::None => {}
        Modal::Confirm(mutation) => {
            let desc_lines = mutation.description_lines();
            let height = (desc_lines.len() as u16 + 6).min(area.height.saturating_sub(2));
            let width = 62u16.min(area.width.saturating_sub(4));
            let popup = centered_fixed_rect(width, height, area);
            frame.render_widget(Clear, popup);
            let border_color = if mutation.is_destructive() {
                theme.error
            } else {
                theme.warning
            };
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(border_color))
                .style(Style::default().bg(theme.surface).fg(theme.fg))
                .title(Span::styled(
                    format!(" {} ", mutation.title()),
                    Style::default()
                        .fg(border_color)
                        .add_modifier(Modifier::BOLD),
                ))
                .title_bottom(
                    Line::from(Span::styled(
                        " Enter/y confirm · Esc/n cancel ",
                        Style::default().fg(theme.subtle),
                    ))
                    .alignment(Alignment::Right),
                );

            let mut lines: Vec<Line> = vec![Line::from("")];
            for desc in desc_lines {
                lines.push(Line::from(Span::styled(
                    format!("  {desc}"),
                    Style::default().fg(theme.fg),
                )));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    " [Enter / y] Confirm ",
                    Style::default()
                        .bg(theme.selected)
                        .fg(theme.success)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw("   "),
                Span::styled(
                    " [Esc / n] Cancel ",
                    Style::default()
                        .bg(theme.bg)
                        .fg(theme.error)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));

            frame.render_widget(
                Paragraph::new(lines)
                    .block(block)
                    .wrap(Wrap { trim: false }),
                popup,
            );
        }
        Modal::Input { kind, buffer } => {
            let width = 62u16.min(area.width.saturating_sub(4));
            let popup = centered_fixed_rect(width, 6, area);
            frame.render_widget(Clear, popup);
            let (title, hint) = match kind {
                InputKind::Create => (
                    " Create File / Directory ",
                    "Trailing '/' creates a directory.",
                ),
                InputKind::Rename { .. } => (" Rename Entry ", "Enter new name and confirm."),
                InputKind::Filter => (
                    " Live Filter ",
                    "Filters current directory live as you type.",
                ),
                InputKind::Find => (" Find & Jump ", "Jumps to first matching item."),
                InputKind::Search => (
                    " Recursive Search ",
                    "Searches subdirectories asynchronously.",
                ),
            };
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.highlight))
                .style(Style::default().bg(theme.surface).fg(theme.fg))
                .title(Span::styled(
                    title,
                    Style::default()
                        .fg(theme.highlight)
                        .add_modifier(Modifier::BOLD),
                ))
                .title_bottom(
                    Line::from(Span::styled(
                        " Enter confirm · Esc close ",
                        Style::default().fg(theme.subtle),
                    ))
                    .alignment(Alignment::Right),
                );

            let inner = block.inner(popup);
            frame.render_widget(block, popup);

            let rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(1),
                    Constraint::Length(1),
                    Constraint::Length(1),
                ])
                .split(inner);

            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    format!(" {hint}"),
                    Style::default().fg(theme.subtle),
                ))),
                rows[0],
            );

            let input_line = Line::from(vec![
                Span::styled(
                    " ❯ ",
                    Style::default()
                        .bg(theme.bg)
                        .fg(theme.brand_accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{buffer}▏"),
                    Style::default()
                        .bg(theme.bg)
                        .fg(theme.selected_fg)
                        .add_modifier(Modifier::BOLD),
                ),
            ]);
            frame.render_widget(
                Paragraph::new(input_line).style(Style::default().bg(theme.bg)),
                rows[2],
            );
        }
        Modal::Sort { cursor } => {
            let width = 38u16.min(area.width.saturating_sub(4));
            let popup = centered_fixed_rect(width, 8, area);
            frame.render_widget(Clear, popup);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.highlight))
                .style(Style::default().bg(theme.surface).fg(theme.fg))
                .title(Span::styled(
                    " Sort Options ",
                    Style::default()
                        .fg(theme.highlight)
                        .add_modifier(Modifier::BOLD),
                ))
                .title_bottom(
                    Line::from(Span::styled(
                        " Enter apply · Esc close ",
                        Style::default().fg(theme.subtle),
                    ))
                    .alignment(Alignment::Right),
                );

            let mut options: Vec<String> = SortField::all()
                .iter()
                .map(|f| {
                    let active = if *f == state.sort.field { "●" } else { "○" };
                    format!(" {active} By {}", f.label())
                })
                .collect();
            options.push(format!(
                " [{}] Reverse order",
                if state.sort.reverse { "x" } else { " " }
            ));
            options.push(format!(
                " [{}] Directories first",
                if state.sort.dirs_first { "x" } else { " " }
            ));

            let items: Vec<ListItem> = options
                .into_iter()
                .map(|opt| {
                    ListItem::new(Line::from(Span::styled(opt, Style::default().fg(theme.fg))))
                })
                .collect();

            let list = List::new(items).block(block).highlight_style(
                Style::default()
                    .bg(theme.selected)
                    .fg(theme.selected_fg)
                    .add_modifier(Modifier::BOLD),
            );
            let mut list_state = ListState::default();
            list_state.select(Some(*cursor));
            frame.render_stateful_widget(list, popup, &mut list_state);
        }
        Modal::Theme { cursor } => {
            let width = 50u16.min(area.width.saturating_sub(4));
            let height = (THEMES.len() as u16 + 2).min(area.height.saturating_sub(4));
            let popup = centered_fixed_rect(width, height, area);
            frame.render_widget(Clear, popup);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.accent))
                .style(Style::default().bg(theme.surface).fg(theme.fg))
                .title(Span::styled(
                    format!(" Mono Themes ({}) ", THEMES.len()),
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ))
                .title_bottom(
                    Line::from(Span::styled(
                        " j/k preview · Enter save · Esc cancel ",
                        Style::default().fg(theme.subtle),
                    ))
                    .alignment(Alignment::Right),
                );

            let items: Vec<ListItem> = THEMES
                .iter()
                .map(|t| {
                    let marker = if t.name == state.config.theme {
                        "●"
                    } else {
                        "○"
                    };
                    let mode_tag = if t.is_light { "light" } else { "dark " };
                    ListItem::new(Line::from(vec![
                        Span::styled(format!(" {marker} "), Style::default().fg(t.brand_accent)),
                        Span::styled(format!("{:<22}", t.name), Style::default().fg(theme.fg)),
                        Span::styled("■", Style::default().fg(t.highlight)),
                        Span::styled("■", Style::default().fg(t.accent)),
                        Span::styled("■", Style::default().fg(t.success)),
                        Span::styled("■", Style::default().fg(t.warning)),
                        Span::styled("■ ", Style::default().fg(t.error)),
                        Span::styled(mode_tag, Style::default().fg(theme.subtle)),
                    ]))
                })
                .collect();

            let list = List::new(items).block(block).highlight_style(
                Style::default()
                    .bg(theme.selected)
                    .fg(theme.selected_fg)
                    .add_modifier(Modifier::BOLD),
            );
            let mut list_state = ListState::default();
            list_state.select(Some(*cursor));
            frame.render_stateful_widget(list, popup, &mut list_state);
        }
        Modal::SearchResults {
            query,
            results,
            cursor,
            loading,
        } => {
            let popup = centered_rect(72, 65, area);
            frame.render_widget(Clear, popup);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.cyan))
                .style(Style::default().bg(theme.surface).fg(theme.fg))
                .title(Span::styled(
                    format!(" Search: '{query}' ({}) ", results.len()),
                    Style::default()
                        .fg(theme.cyan)
                        .add_modifier(Modifier::BOLD),
                ))
                .title_bottom(
                    Line::from(Span::styled(
                        " Enter jump · Esc close ",
                        Style::default().fg(theme.subtle),
                    ))
                    .alignment(Alignment::Right),
                );

            if *loading {
                let p = Paragraph::new(Line::from(Span::styled(
                    " Searching...",
                    Style::default().fg(theme.subtle),
                )))
                .block(block);
                frame.render_widget(p, popup);
                return;
            }
            if results.is_empty() {
                let p = Paragraph::new(Line::from(Span::styled(
                    " No matching files found. Press Esc to close.",
                    Style::default().fg(theme.subtle),
                )))
                .block(block);
                frame.render_widget(p, popup);
                return;
            }

            let items: Vec<ListItem> = results
                .iter()
                .map(|r| {
                    let icon = if r.kind == EntryKind::Directory {
                        "▸"
                    } else {
                        " "
                    };
                    ListItem::new(Line::from(vec![
                        Span::styled(format!(" {icon} "), Style::default().fg(theme.highlight)),
                        Span::styled(r.rel_path.clone(), Style::default().fg(theme.fg)),
                    ]))
                })
                .collect();

            let list = List::new(items).block(block).highlight_style(
                Style::default()
                    .bg(theme.selected)
                    .fg(theme.selected_fg)
                    .add_modifier(Modifier::BOLD),
            );
            let mut list_state = ListState::default();
            list_state.select(Some(*cursor));
            frame.render_stateful_widget(list, popup, &mut list_state);
        }
        Modal::Help { scroll } => {
            let width = 76u16.min(area.width.saturating_sub(4));
            let height = 27u16.min(area.height.saturating_sub(2));
            let popup = centered_fixed_rect(width, height, area);
            frame.render_widget(Clear, popup);
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.highlight))
                .style(Style::default().bg(theme.surface).fg(theme.fg))
                .title(Span::styled(
                    format!(" MonoFiles {VERSION} — Keyboard Shortcuts "),
                    Style::default()
                        .fg(theme.highlight)
                        .add_modifier(Modifier::BOLD),
                ))
                .title_bottom(
                    Line::from(Span::styled(
                        " j/k scroll · Esc / ? close ",
                        Style::default().fg(theme.subtle),
                    ))
                    .alignment(Alignment::Right),
                );

            let rows = [
                ("Navigation", ""),
                ("  j / k / ↑ / ↓ / Wheel", "Move cursor 1 item down / up"),
                ("  h / l / ← / →", "Parent directory / Enter directory or open file"),
                ("  g / G", "Jump to top / bottom"),
                ("  Ctrl+d / Ctrl+u", "Page down / page up"),
                ("  J / K / Preview Wheel", "Scroll preview down / up"),
                ("  ~ / -", "Go to home / previous directory"),
                ("", ""),
                ("Selection & Clipboard", ""),
                ("  Space / v / Ctrl+a", "Toggle select / visual mode / select all"),
                ("  y / x / p", "Yank (copy) / Cut / Paste (with confirmation)"),
                ("  Esc", "Clear selection, visual mode, or filter"),
                ("", ""),
                ("File Operations (Guarded by Confirmation)", ""),
                ("  a / r", "Create file or dir (trailing '/') / Rename"),
                ("  d / D", "Move to Trash / Permanent delete"),
                ("  Enter / o", "Open file in $EDITOR"),
                ("", ""),
                ("Search, Tabs & Appearance", ""),
                ("  f / / / s", "Live filter / Find jump / Recursive search"),
                ("  S / . / R", "Sort menu / Toggle hidden files / Refresh"),
                ("  t / 1-9 / [ / ]", "New tab / Switch tab / Prev or Next tab"),
                ("  Ctrl+w", "Close current tab"),
                ("  T / ? / q", "Theme switcher (14 themes) / Help / Quit"),
            ];

            let lines: Vec<Line> = rows
                .iter()
                .skip(*scroll)
                .map(|(k, desc)| {
                    if desc.is_empty() {
                        Line::from(Span::styled(
                            format!(" {k}"),
                            Style::default()
                                .fg(theme.accent)
                                .add_modifier(Modifier::BOLD),
                        ))
                    } else {
                        Line::from(vec![
                            Span::styled(
                                format!("{k:<25}"),
                                Style::default()
                                    .fg(theme.highlight)
                                    .add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(*desc, Style::default().fg(theme.fg)),
                        ])
                    }
                })
                .collect();

            frame.render_widget(Paragraph::new(lines).block(block), popup);
        }
    }
}

fn entry_icon(entry: &FileEntry) -> &'static str {
    if entry.is_symlink {
        "↗"
    } else if entry.is_dir() {
        "▸"
    } else if entry.is_executable {
        "*"
    } else {
        "·"
    }
}

fn entry_base_style(entry: &FileEntry, theme: &MonoTheme) -> Style {
    if entry.is_symlink {
        return Style::default().fg(theme.cyan);
    }
    if entry.is_dir() {
        return Style::default()
            .fg(theme.highlight)
            .add_modifier(Modifier::BOLD);
    }
    if entry.is_executable {
        return Style::default()
            .fg(theme.success)
            .add_modifier(Modifier::BOLD);
    }
    if entry.is_hidden {
        return Style::default().fg(theme.subtle);
    }

    match entry
        .extension
        .as_deref()
        .map(|s| s.to_lowercase())
        .as_deref()
    {
        Some("md" | "markdown" | "txt" | "rst" | "org" | "pdf") => Style::default().fg(theme.cyan),
        Some("toml" | "yaml" | "yml" | "json" | "xml" | "ini" | "env" | "lock" | "sql") => {
            Style::default().fg(theme.warning)
        }
        Some("rs" | "go" | "ts" | "tsx" | "js" | "jsx" | "py" | "swift" | "cs" | "java" | "c"
            | "cpp" | "h") => Style::default().fg(theme.fg),
        Some("sh" | "zsh" | "bash" | "fish") => Style::default().fg(theme.success),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "mp4" | "mov" | "mp3"
            | "wav") => Style::default().fg(theme.magenta),
        Some("zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "7z" | "rar") => {
            Style::default().fg(theme.error)
        }
        _ => Style::default().fg(theme.fg),
    }
}

fn centered_fixed_rect(width: u16, height: u16, r: Rect) -> Rect {
    let w = width.min(r.width);
    let h = height.min(r.height);
    let x = r.x + (r.width.saturating_sub(w)) / 2;
    let y = r.y + (r.height.saturating_sub(h)) / 2;
    Rect::new(x, y, w, h)
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}

fn truncate(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

fn shorten_home(path: &str) -> String {
    if let Some(home) = dirs::home_dir() {
        let home_str = home.display().to_string();
        if let Some(rest) = path.strip_prefix(&home_str) {
            return format!("~{rest}");
        }
    }
    path.to_string()
}
