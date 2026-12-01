use chrono::{DateTime, Local};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};
use unicode_width::UnicodeWidthStr;

use crate::adapters::tui::state::{
    AppState, InputKind, Modal, PendingMutation, TextInput, VERSION,
};
use crate::adapters::tui::theme::{MonoTheme, THEMES};
use crate::adapters::tui::view::truncate;
use crate::domain::entry::{
    ContentMatch, EntryDetails, EntryKind, SearchResult, SortField, format_permissions,
    format_size,
};

pub const HELP_ROWS: &[(&str, &str)] = &[
    ("Navigation", ""),
    ("  j / k / ↑ / ↓ / Wheel", "Move cursor 1 item down / up"),
    (
        "  h / l / ← / →",
        "Parent directory / Enter directory or open file",
    ),
    ("  g / G", "Jump to top / bottom"),
    ("  Ctrl+d / Ctrl+u", "Page down / page up"),
    ("  J / K / Preview Wheel", "Scroll preview down / up"),
    ("  m", "Toggle Markdown rendered / raw preview"),
    ("  ~ / H / L / -", "Home / History back & forward / Previous dir"),
    ("", ""),
    ("Selection & Clipboard", ""),
    (
        "  Space / v / Ctrl+a",
        "Toggle select / visual mode / select all",
    ),
    ("  y / x / p", "Yank (copy) / Cut / Paste (with confirmation)"),
    ("  Y", "Copy path(s) to OS system clipboard"),
    ("  Esc", "Clear selection, visual mode, or filter"),
    ("", ""),
    ("File Operations (Guarded by Confirmation)", ""),
    ("  a / r", "Create / Rename (multi-select = bulk rename)"),
    ("  d / D", "Move to Trash / Permanent delete"),
    ("  Enter / o / O", "Open in $EDITOR / Open with default system app"),
    ("  i / z", "File properties (+SHA-256) / Calculate dir size"),
    ("", ""),
    ("Search, Bookmarks, Tabs & Appearance", ""),
    ("  f / / / s / Ctrl+f", "Filter / Jump / File search / Content grep"),
    ("  b / B", "Open bookmarks / Toggle bookmark for current dir"),
    ("  S / . / R", "Sort menu / Toggle hidden files / Refresh"),
    (
        "  t / 1-9 / [ / ]",
        "New tab / Switch tab / Prev or Next tab",
    ),
    ("  Ctrl+w", "Close current tab"),
    ("  T / ? / q", "Theme switcher (14 themes) / Help / Quit"),
];

pub fn render_modal(frame: &mut Frame, state: &AppState, area: Rect) {
    let theme = state.theme;
    match &state.modal {
        Modal::None => {}
        Modal::Confirm(mutation) => render_confirm_modal(frame, mutation, theme, area),
        Modal::Input { kind, input } => render_input_modal(frame, kind, input, theme, area),
        Modal::Sort { cursor } => render_sort_modal(frame, state, *cursor, theme, area),
        Modal::Theme { cursor } => render_theme_modal(frame, state, *cursor, theme, area),
        Modal::Bookmarks { cursor } => render_bookmarks_modal(frame, state, *cursor, theme, area),
        Modal::Info { details, loading } => {
            render_info_modal(frame, details.as_ref(), *loading, theme, area)
        }
        Modal::SearchResults {
            query,
            results,
            cursor,
            loading,
        } => render_search_results_modal(frame, query, results, *cursor, *loading, theme, area),
        Modal::ContentSearchResults {
            query,
            results,
            cursor,
            loading,
        } => render_content_search_results_modal(
            frame, query, results, *cursor, *loading, theme, area,
        ),
        Modal::Help { scroll } => render_help_modal(frame, *scroll, theme, area),
    }
}

fn modal_block<'a>(
    title: String,
    footer: &'a str,
    border_color: Color,
    theme: &MonoTheme,
) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .style(Style::default().bg(theme.modal_bg()).fg(theme.fg))
        .title(Span::styled(
            title,
            Style::default()
                .fg(border_color)
                .add_modifier(Modifier::BOLD),
        ))
        .title_bottom(
            Line::from(Span::styled(footer, Style::default().fg(theme.subtle)))
                .alignment(Alignment::Right),
        )
}

fn list_highlight_style(theme: &MonoTheme) -> Style {
    Style::default()
        .bg(theme.selected)
        .fg(theme.selected_fg)
        .add_modifier(Modifier::BOLD)
}

fn render_confirm_modal(
    frame: &mut Frame,
    mutation: &PendingMutation,
    theme: &MonoTheme,
    area: Rect,
) {
    let desc_lines = mutation.description_lines();
    let width = 62u16.min(area.width.saturating_sub(4));
    let inner_width = width.saturating_sub(2).max(1) as usize;
    let wrapped_desc_rows: usize = desc_lines
        .iter()
        .map(|d| (d.width() + 2).max(1).div_ceil(inner_width))
        .sum();
    let height = (wrapped_desc_rows as u16 + 6).min(area.height.saturating_sub(2));
    let popup = centered_fixed_rect(width, height, area);
    frame.render_widget(Clear, popup);

    let border_color = if mutation.is_destructive() {
        theme.error
    } else {
        theme.warning
    };
    let footer = if matches!(
        mutation,
        PendingMutation::Paste { conflicts, .. } if *conflicts > 0
    ) {
        " Tab policy · Enter/y confirm · Esc/n cancel "
    } else {
        " Enter/y confirm · Esc/n cancel "
    };
    let block = modal_block(
        format!(" {} ", mutation.title()),
        footer,
        border_color,
        theme,
    );
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1)])
        .split(inner);

    let mut lines: Vec<Line> = vec![Line::from("")];
    for desc in desc_lines {
        lines.push(Line::from(Span::styled(
            format!("  {desc}"),
            Style::default().fg(theme.fg),
        )));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), rows[0]);

    let buttons = Line::from(vec![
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
                .bg(theme.raised)
                .fg(theme.error)
                .add_modifier(Modifier::BOLD),
        ),
    ]);
    frame.render_widget(Paragraph::new(buttons), rows[1]);
}

fn render_input_modal(
    frame: &mut Frame,
    kind: &InputKind,
    input: &TextInput,
    theme: &MonoTheme,
    area: Rect,
) {
    let width = 62u16.min(area.width.saturating_sub(4));
    let popup = centered_fixed_rect(width, 6, area);
    frame.render_widget(Clear, popup);

    let (title, hint) = match kind {
        InputKind::Create => (
            " Create File / Directory ",
            "Trailing '/' creates a directory.",
        ),
        InputKind::Rename { .. } => (" Rename Entry ", "Enter new name and confirm."),
        InputKind::Filter { .. } => (
            " Live Filter ",
            "Filters current directory live as you type.",
        ),
        InputKind::Find => (" Find & Jump ", "Jumps to first matching item."),
        InputKind::Search => (
            " Recursive Search ",
            "Searches subdirectories asynchronously.",
        ),
        InputKind::ContentSearch => (
            " Content Search (grep) ",
            "Searches text inside files asynchronously.",
        ),
    };

    let block = modal_block(
        title.to_string(),
        " ←/→ move · Ctrl+w/u clear · Enter confirm · Esc close ",
        theme.highlight,
        theme,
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

    let cursor_byte = input.cursor.min(input.text.len());
    let before = &input.text[..cursor_byte];
    let after = &input.text[cursor_byte..];

    // Keep cursor visible inside narrow input box by windowing from the left if needed.
    let field_budget = rows[2].width.saturating_sub(4) as usize;
    let visible_before = if before.width() > field_budget {
        let mut take = String::new();
        let mut w = 0usize;
        for ch in before.chars().rev() {
            let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
            if w + cw > field_budget {
                break;
            }
            take.push(ch);
            w += cw;
        }
        take.chars().rev().collect()
    } else {
        before.to_string()
    };

    let text_style = Style::default()
        .bg(theme.raised)
        .fg(theme.selected_fg)
        .add_modifier(Modifier::BOLD);

    let input_line = Line::from(vec![
        Span::styled(
            " ❯ ",
            Style::default()
                .bg(theme.raised)
                .fg(theme.brand_accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(visible_before, text_style),
        Span::styled(
            "▏",
            Style::default()
                .bg(theme.raised)
                .fg(theme.brand_accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(after.to_string(), text_style),
    ]);
    frame.render_widget(
        Paragraph::new(input_line).style(Style::default().bg(theme.raised)),
        rows[2],
    );
}

fn render_sort_modal(
    frame: &mut Frame,
    state: &AppState,
    cursor: usize,
    theme: &MonoTheme,
    area: Rect,
) {
    let width = 38u16.min(area.width.saturating_sub(4));
    let popup = centered_fixed_rect(width, 8, area);
    frame.render_widget(Clear, popup);

    let block = modal_block(
        " Sort Options ".to_string(),
        " Enter apply · Esc close ",
        theme.highlight,
        theme,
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
        .map(|opt| ListItem::new(Line::from(Span::styled(opt, Style::default().fg(theme.fg)))))
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_style(list_highlight_style(theme));
    let mut list_state = ListState::default();
    list_state.select(Some(cursor));
    frame.render_stateful_widget(list, popup, &mut list_state);
}

fn render_theme_modal(
    frame: &mut Frame,
    state: &AppState,
    cursor: usize,
    theme: &MonoTheme,
    area: Rect,
) {
    let width = 50u16.min(area.width.saturating_sub(4));
    let height = (THEMES.len() as u16 + 2).min(area.height.saturating_sub(4));
    let popup = centered_fixed_rect(width, height, area);
    frame.render_widget(Clear, popup);

    let block = modal_block(
        format!(" Mono Themes ({}) ", THEMES.len()),
        " j/k preview · Enter save · Esc cancel ",
        theme.accent,
        theme,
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

    let list = List::new(items)
        .block(block)
        .highlight_style(list_highlight_style(theme));
    let mut list_state = ListState::default();
    list_state.select(Some(cursor));
    frame.render_stateful_widget(list, popup, &mut list_state);
}

fn render_bookmarks_modal(
    frame: &mut Frame,
    state: &AppState,
    cursor: usize,
    theme: &MonoTheme,
    area: Rect,
) {
    let bookmarks = &state.config.bookmarks;
    let width = 66u16.min(area.width.saturating_sub(4));
    let height = (bookmarks.len().max(2) as u16 + 4).min(area.height.saturating_sub(4));
    let popup = centered_fixed_rect(width, height, area);
    frame.render_widget(Clear, popup);

    let block = modal_block(
        format!(" Bookmarks ({}) ", bookmarks.len()),
        " Enter jump · d remove · Esc close ",
        theme.highlight,
        theme,
    );

    if bookmarks.is_empty() {
        let p = Paragraph::new(vec![
            Line::default(),
            Line::from(Span::styled(
                "  No bookmarks saved yet. Press 'B' to bookmark this folder.",
                Style::default().fg(theme.subtle),
            )),
        ])
        .block(block);
        frame.render_widget(p, popup);
        return;
    }

    let inner_w = width.saturating_sub(2) as usize;
    let name_col = 18usize.min(inner_w / 3);
    let path_budget = inner_w.saturating_sub(name_col + 6);

    let items: Vec<ListItem> = bookmarks
        .iter()
        .map(|bm| {
            let name = truncate(&bm.name, name_col);
            let path_str = truncate(&bm.path.display().to_string(), path_budget);
            ListItem::new(Line::from(vec![
                Span::styled(" ★ ", Style::default().fg(theme.warning)),
                Span::styled(
                    format!("{name:<name_col$} "),
                    Style::default()
                        .fg(theme.highlight)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(path_str, Style::default().fg(theme.subtle)),
            ]))
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_style(list_highlight_style(theme));
    let mut list_state = ListState::default();
    list_state.select(Some(cursor.min(bookmarks.len() - 1)));
    frame.render_stateful_widget(list, popup, &mut list_state);
}

fn render_search_results_modal(
    frame: &mut Frame,
    query: &str,
    results: &[SearchResult],
    cursor: usize,
    loading: bool,
    theme: &MonoTheme,
    area: Rect,
) {
    let popup = centered_rect(72, 65, area);
    frame.render_widget(Clear, popup);

    let block = modal_block(
        format!(" Search: '{query}' ({}) ", results.len()),
        " Enter jump · Esc close ",
        theme.cyan,
        theme,
    );

    if loading {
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

    let list = List::new(items)
        .block(block)
        .highlight_style(list_highlight_style(theme));
    let mut list_state = ListState::default();
    list_state.select(Some(cursor));
    frame.render_stateful_widget(list, popup, &mut list_state);
}

fn format_system_time(t: Option<std::time::SystemTime>) -> String {
    t.map(|ts| {
        let dt: DateTime<Local> = ts.into();
        dt.format("%Y-%m-%d %H:%M:%S").to_string()
    })
    .unwrap_or_else(|| "—".to_string())
}

fn render_info_modal(
    frame: &mut Frame,
    details: Option<&EntryDetails>,
    loading: bool,
    theme: &MonoTheme,
    area: Rect,
) {
    let width = 72u16.min(area.width.saturating_sub(4));
    let height = 16u16.min(area.height.saturating_sub(2));
    let popup = centered_fixed_rect(width, height, area);
    frame.render_widget(Clear, popup);

    let block = modal_block(
        " Entry Properties ".to_string(),
        " Esc / i / Enter close ",
        theme.cyan,
        theme,
    );

    if loading || details.is_none() {
        let p = Paragraph::new(vec![
            Line::default(),
            Line::from(Span::styled(
                "  Inspecting entry & computing SHA-256…",
                Style::default().fg(theme.subtle),
            )),
        ])
        .block(block);
        frame.render_widget(p, popup);
        return;
    }

    let d = details.unwrap();
    let kind_str = match d.kind {
        EntryKind::Directory => "Directory",
        EntryKind::File => "Regular File",
        EntryKind::Symlink => "Symbolic Link",
        EntryKind::Other => "Other",
    };
    let perms = format_permissions(d.permissions_mode, d.kind == EntryKind::Directory, d.is_symlink);
    let octal = d
        .permissions_mode
        .map(|m| format!(" ({:04o})", m & 0o7777))
        .unwrap_or_default();

    let label_style = Style::default()
        .fg(theme.subtle)
        .add_modifier(Modifier::BOLD);
    let val_style = Style::default().fg(theme.fg);

    let mut lines = vec![
        Line::default(),
        Line::from(vec![
            Span::styled("  Path      ", label_style),
            Span::styled(d.path.display().to_string(), Style::default().fg(theme.highlight)),
        ]),
        Line::from(vec![
            Span::styled("  Type      ", label_style),
            Span::styled(kind_str, Style::default().fg(theme.cyan)),
        ]),
        Line::from(vec![
            Span::styled("  Size      ", label_style),
            Span::styled(format_size(d.size), Style::default().fg(theme.orange)),
        ]),
        Line::from(vec![
            Span::styled("  Perms     ", label_style),
            Span::styled(format!("{perms}{octal}"), val_style),
        ]),
        Line::from(vec![
            Span::styled("  Modified  ", label_style),
            Span::styled(format_system_time(d.modified), val_style),
        ]),
        Line::from(vec![
            Span::styled("  Created   ", label_style),
            Span::styled(format_system_time(d.created), val_style),
        ]),
        Line::from(vec![
            Span::styled("  Accessed  ", label_style),
            Span::styled(format_system_time(d.accessed), val_style),
        ]),
    ];

    if let Some(count) = d.item_count {
        lines.push(Line::from(vec![
            Span::styled("  Items     ", label_style),
            Span::styled(format!("{count} entries"), val_style),
        ]));
    }
    if let Some(target) = &d.symlink_target {
        lines.push(Line::from(vec![
            Span::styled("  Target    ", label_style),
            Span::styled(target.display().to_string(), Style::default().fg(theme.accent)),
        ]));
    }
    if let Some(hash) = &d.sha256 {
        lines.push(Line::from(vec![
            Span::styled("  SHA-256   ", label_style),
            Span::styled(hash.clone(), Style::default().fg(theme.success)),
        ]));
    }

    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        popup,
    );
}

fn render_content_search_results_modal(
    frame: &mut Frame,
    query: &str,
    results: &[ContentMatch],
    cursor: usize,
    loading: bool,
    theme: &MonoTheme,
    area: Rect,
) {
    let popup = centered_rect(78, 70, area);
    frame.render_widget(Clear, popup);

    let block = modal_block(
        format!(" Content Search: '{query}' ({}) ", results.len()),
        " Enter jump to line · Esc close ",
        theme.accent,
        theme,
    );

    if loading {
        let p = Paragraph::new(Line::from(Span::styled(
            " Searching file contents…",
            Style::default().fg(theme.subtle),
        )))
        .block(block);
        frame.render_widget(p, popup);
        return;
    }
    if results.is_empty() {
        let p = Paragraph::new(Line::from(Span::styled(
            " No content matches found. Press Esc to close.",
            Style::default().fg(theme.subtle),
        )))
        .block(block);
        frame.render_widget(p, popup);
        return;
    }

    let inner_w = popup.width.saturating_sub(4) as usize;
    let items: Vec<ListItem> = results
        .iter()
        .map(|r| {
            let loc = format!(" {}:{} ", r.rel_path, r.line_number);
            let budget = inner_w.saturating_sub(loc.width());
            let snippet = truncate(&r.snippet, budget);
            ListItem::new(Line::from(vec![
                Span::styled(
                    loc,
                    Style::default()
                        .fg(theme.cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(snippet, Style::default().fg(theme.fg)),
            ]))
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_style(list_highlight_style(theme));
    let mut list_state = ListState::default();
    list_state.select(Some(cursor.min(results.len() - 1)));
    frame.render_stateful_widget(list, popup, &mut list_state);
}

fn render_help_modal(frame: &mut Frame, scroll: usize, theme: &MonoTheme, area: Rect) {
    let width = 76u16.min(area.width.saturating_sub(4));
    let height = 27u16.min(area.height.saturating_sub(2));
    let popup = centered_fixed_rect(width, height, area);
    frame.render_widget(Clear, popup);

    let block = modal_block(
        format!(" MonoFiles {VERSION} — Keyboard Shortcuts "),
        " j/k scroll · Esc / ? close ",
        theme.highlight,
        theme,
    );

    let lines: Vec<Line> = HELP_ROWS
        .iter()
        .skip(scroll)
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
