use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};

use crate::adapters::tui::state::{AppState, InputKind, Modal, PendingMutation, VERSION};
use crate::adapters::tui::theme::{MonoTheme, THEMES};
use crate::domain::entry::{EntryKind, SearchResult, SortField};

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
    ("  ~ / -", "Go to home / previous directory"),
    ("", ""),
    ("Selection & Clipboard", ""),
    (
        "  Space / v / Ctrl+a",
        "Toggle select / visual mode / select all",
    ),
    (
        "  y / x / p",
        "Yank (copy) / Cut / Paste (with confirmation)",
    ),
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
        Modal::Input { kind, buffer } => render_input_modal(frame, kind, buffer, theme, area),
        Modal::Sort { cursor } => render_sort_modal(frame, state, *cursor, theme, area),
        Modal::Theme { cursor } => render_theme_modal(frame, state, *cursor, theme, area),
        Modal::SearchResults {
            query,
            results,
            cursor,
            loading,
        } => render_search_results_modal(frame, query, results, *cursor, *loading, theme, area),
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
        .style(Style::default().bg(theme.surface).fg(theme.fg))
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
    let height = (desc_lines.len() as u16 + 6).min(area.height.saturating_sub(2));
    let width = 62u16.min(area.width.saturating_sub(4));
    let popup = centered_fixed_rect(width, height, area);
    frame.render_widget(Clear, popup);

    let border_color = if mutation.is_destructive() {
        theme.error
    } else {
        theme.warning
    };
    let block = modal_block(
        format!(" {} ", mutation.title()),
        " Enter/y confirm · Esc/n cancel ",
        border_color,
        theme,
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

fn render_input_modal(
    frame: &mut Frame,
    kind: &InputKind,
    buffer: &str,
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

    let block = modal_block(
        title.to_string(),
        " Enter confirm · Esc close ",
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
