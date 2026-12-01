use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::{DateTime, Local};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, List, ListItem, ListState, Paragraph, Scrollbar,
    ScrollbarOrientation, ScrollbarState,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::adapters::tui::modals::render_modal;
use crate::adapters::tui::preview::render_preview_column;
use crate::adapters::tui::state::{AppState, LayoutSnapshot, VERSION};
use crate::adapters::tui::theme::MonoTheme;
use crate::domain::config::IconStyle;
use crate::domain::entry::{
    ClipboardMode, FileEntry, GitFileStatus, format_permissions, format_size,
};

pub fn render(frame: &mut Frame, state: &AppState) {
    let area = frame.area();
    let theme = state.theme;
    *state.layout.borrow_mut() = LayoutSnapshot::default();

    frame.render_widget(Block::default().style(theme.base_style()), area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(1),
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
    let bar_style = theme.bar_style();

    frame.render_widget(Block::default().style(bar_style), area);

    let mut right_badges: Vec<Span<'static>> = Vec::new();
    if let Some(git) = &tab.git_info {
        right_badges.push(Span::styled(
            format!(" ⎇ {} ", truncate(&git.branch, 18)),
            bar_style.fg(theme.success).add_modifier(Modifier::BOLD),
        ));
    }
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

    let right_width = right_badges
        .iter()
        .map(|s| s.content.width())
        .sum::<usize>()
        .min(area.width.saturating_sub(12) as usize) as u16;

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(10), Constraint::Length(right_width)])
        .split(area);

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

    let mut used_x: u16 = cols[0].x
        + spans
            .iter()
            .map(|s| s.content.width() as u16)
            .sum::<u16>();

    if state.tabs.len() > 1 {
        let mut tab_rects = Vec::with_capacity(state.tabs.len());
        for (idx, t) in state.tabs.iter().enumerate() {
            let label = format!(" {}:{} ", idx + 1, truncate(&t.title(), 12));
            let label_w = label.width() as u16;
            tab_rects.push((idx, Rect::new(used_x, area.y, label_w, 1)));
            used_x = used_x.saturating_add(label_w);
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
        state.layout.borrow_mut().tab_rects = tab_rects;
        spans.push(Span::styled(" │ ", bar_style.fg(theme.border)));
    }

    let filter_tag = if tab.filter.is_empty() {
        None
    } else {
        Some(format!("  [filter: {}]", tab.filter))
    };
    let prefix_w: usize = spans.iter().map(|s| s.content.width()).sum();
    let filter_w = filter_tag.as_deref().map_or(0, UnicodeWidthStr::width);
    let breadcrumb_budget = (cols[0].width as usize).saturating_sub(prefix_w + filter_w);

    push_breadcrumb_spans(&mut spans, &tab.cwd, breadcrumb_budget, bar_style, theme);

    if let Some(tag) = filter_tag {
        spans.push(Span::styled(
            tag,
            bar_style.fg(theme.warning).add_modifier(Modifier::BOLD),
        ));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)).style(bar_style), cols[0]);
    frame.render_widget(
        Paragraph::new(Line::from(right_badges))
            .style(bar_style)
            .alignment(Alignment::Right),
        cols[1],
    );
}

/// Truncates a path from the left (collapsing middle segments into `…`) so the
/// current directory name is always preserved on narrow terminals.
pub fn shorten_breadcrumb(display: &str, max_width: usize) -> String {
    if max_width == 0 || display.width() <= max_width {
        return display.to_string();
    }
    let has_home = display.starts_with("~/");
    let has_root = !has_home && display.starts_with('/');
    let prefix = if has_home {
        "~/"
    } else if has_root {
        "/"
    } else {
        ""
    };
    let rest = &display[prefix.len()..];
    let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 1 {
        return truncate(display, max_width);
    }

    let leaf = *parts.last().unwrap();
    let mut kept = vec![leaf];
    let mut used = prefix.width() + "…/".width() + leaf.width();

    for &seg in parts[..parts.len() - 1].iter().rev() {
        let extra = seg.width() + 1; // "seg/"
        if used + extra <= max_width {
            kept.push(seg);
            used += extra;
        } else {
            break;
        }
    }
    kept.reverse();
    let candidate = format!("{prefix}…/{}", kept.join("/"));
    if candidate.width() <= max_width {
        candidate
    } else {
        truncate(&format!("…/{leaf}"), max_width)
    }
}

fn push_breadcrumb_spans(
    spans: &mut Vec<Span<'static>>,
    cwd: &Path,
    max_width: usize,
    bar_style: Style,
    theme: &MonoTheme,
) {
    let full = shorten_home(cwd);
    let display = shorten_breadcrumb(&full, max_width);
    if let Some((parent, leaf)) = display.rsplit_once('/')
        && !leaf.is_empty()
    {
        if !parent.is_empty() {
            spans.push(Span::styled(
                format!("{parent}/"),
                bar_style.fg(theme.subtle),
            ));
        } else {
            spans.push(Span::styled("/", bar_style.fg(theme.subtle)));
        }
        spans.push(Span::styled(
            leaf.to_string(),
            bar_style.fg(theme.highlight).add_modifier(Modifier::BOLD),
        ));
    } else {
        spans.push(Span::styled(
            display,
            bar_style.fg(theme.highlight).add_modifier(Modifier::BOLD),
        ));
    }
}

/// Returns the starting X column of the preview pane for the given terminal width,
/// matching `render_miller_columns` layout breakpoints (`18/40/42` and `48/52`).
pub fn preview_column_start(term_width: u16) -> Option<u16> {
    if term_width >= 100 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(18),
                Constraint::Percentage(40),
                Constraint::Percentage(42),
            ])
            .split(Rect::new(0, 0, term_width, 1));
        Some(cols[2].x)
    } else if term_width >= 60 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
            .split(Rect::new(0, 0, term_width, 1));
        Some(cols[1].x)
    } else {
        None
    }
}

fn render_miller_columns(frame: &mut Frame, state: &AppState, area: Rect) {
    if area.width >= 100 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(18),
                Constraint::Percentage(40),
                Constraint::Percentage(42),
            ])
            .split(area);
        {
            let mut layout = state.layout.borrow_mut();
            layout.parent_area = Some(cols[0]);
            layout.current_area = Some(cols[1]);
            layout.preview_area = Some(cols[2]);
        }
        render_parent_column(frame, state, cols[0]);
        render_current_column(frame, state, cols[1]);
        render_preview_column(frame, state, cols[2]);
    } else if area.width >= 60 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
            .split(area);
        {
            let mut layout = state.layout.borrow_mut();
            layout.parent_area = None;
            layout.current_area = Some(cols[0]);
            layout.preview_area = Some(cols[1]);
        }
        render_current_column(frame, state, cols[0]);
        render_preview_column(frame, state, cols[1]);
    } else {
        {
            let mut layout = state.layout.borrow_mut();
            layout.parent_area = None;
            layout.current_area = Some(area);
            layout.preview_area = None;
        }
        render_current_column(frame, state, area);
    }
}

pub(crate) fn panel_block<'a>(
    title: String,
    title_style: Style,
    border_color: Color,
    theme: &MonoTheme,
) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .style(Style::default().bg(theme.canvas_bg()))
        .title(Span::styled(title, title_style))
}

fn render_parent_column(frame: &mut Frame, state: &AppState, area: Rect) {
    let theme = state.theme;
    let tab = state.tab();
    let block = panel_block(
        " Parent ".to_string(),
        Style::default().fg(theme.subtle),
        theme.border,
        theme,
    );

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

    let icon_style = state.config.icons;
    let items: Vec<ListItem> = tab
        .parent_entries
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let is_active = active_idx == Some(idx);
            let icon = entry_icon(entry, icon_style);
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
    state.layout.borrow_mut().parent_offset = list_state.offset();
}

fn render_current_column(frame: &mut Frame, state: &AppState, area: Rect) {
    let theme = state.theme;
    let tab = state.tab();
    let count_title = if tab.visible_entries.is_empty() {
        " Files (0) ".to_string()
    } else {
        format!(" Files ({}/{}) ", tab.cursor + 1, tab.visible_entries.len())
    };
    let block = panel_block(
        count_title,
        Style::default()
            .fg(theme.highlight)
            .add_modifier(Modifier::BOLD),
        theme.highlight,
        theme,
    );

    if tab.loading_dir && tab.visible_entries.is_empty() {
        let p = Paragraph::new(Line::from(Span::styled(
            " Loading…",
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
    let inner_height = area.height.saturating_sub(2) as usize;
    let base_bg = theme.canvas_bg();
    let icon_cfg = state.config.icons;
    let clip_mode = state.clipboard.as_ref().map(|c| c.mode);
    let items: Vec<ListItem> = tab
        .visible_entries
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let is_cursor = idx == tab.cursor;
            let is_selected = tab.selected.contains(&entry.path);
            let in_clipboard = state
                .clipboard
                .as_ref()
                .is_some_and(|c| c.paths.iter().any(|p| p == &entry.path));
            let is_cut = in_clipboard && clip_mode == Some(ClipboardMode::Cut);
            let is_yank = in_clipboard && clip_mode == Some(ClipboardMode::Copy);

            let lead = if is_cursor {
                "▎"
            } else if is_selected {
                "●"
            } else {
                " "
            };
            let icon = entry_icon(entry, icon_cfg);
            let clip_tag = if is_cut {
                "✂ "
            } else if is_yank {
                "⧉ "
            } else {
                ""
            };
            let git_badge = tab
                .git_info
                .as_ref()
                .and_then(|g| g.statuses.get(&entry.path).copied())
                .map(|st| match st {
                    GitFileStatus::Modified => ("M ", theme.warning),
                    GitFileStatus::Added => ("A ", theme.success),
                    GitFileStatus::Untracked => ("? ", theme.cyan),
                    GitFileStatus::Renamed => ("R ", theme.accent),
                    GitFileStatus::Conflict => ("! ", theme.error),
                });
            let size_str = if entry.is_dir() {
                tab.dir_sizes
                    .get(&entry.path)
                    .map(|s| format!("{} ", format_size(*s)))
                    .unwrap_or_default()
            } else {
                format!("{} ", format_size(entry.size))
            };
            let prefix_w = 4;
            let git_w = if git_badge.is_some() { 2 } else { 0 };
            let clip_w = clip_tag.width();
            let size_w = size_str.width();
            let right_total = git_w + clip_w + size_w;
            let right_w = if right_total == 0 { 0 } else { right_total + 1 };
            let name_budget = inner_width.saturating_sub(prefix_w + right_w);
            let display_name = truncate(&entry.name, name_budget);
            let pad = inner_width.saturating_sub(prefix_w + display_name.width() + right_total);

            let row_bg = if is_cursor { theme.selected } else { base_bg };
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

            let mut name_style = if is_cursor {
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
            if is_cut {
                name_style = name_style
                    .fg(theme.subtle)
                    .add_modifier(Modifier::DIM | Modifier::ITALIC);
            }

            let mut icon_style = entry_base_style(entry, theme).bg(row_bg);
            if is_cut {
                icon_style = icon_style.fg(theme.subtle).add_modifier(Modifier::DIM);
            }
            let clip_style = Style::default()
                .bg(row_bg)
                .fg(if is_cut { theme.error } else { theme.warning });
            let size_style =
                Style::default()
                    .bg(row_bg)
                    .fg(if is_cursor { theme.cyan } else { theme.subtle });

            let mut row_spans = vec![
                Span::styled(format!("{lead} "), lead_style),
                Span::styled(format!("{icon} "), icon_style),
                Span::styled(display_name, name_style),
                Span::styled(" ".repeat(pad), Style::default().bg(row_bg)),
            ];
            if let Some((tag, color)) = git_badge {
                row_spans.push(Span::styled(
                    tag,
                    Style::default()
                        .bg(row_bg)
                        .fg(color)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            if !clip_tag.is_empty() {
                row_spans.push(Span::styled(clip_tag, clip_style));
            }
            row_spans.push(Span::styled(size_str, size_style));
            ListItem::new(Line::from(row_spans))
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(theme.selected));

    let mut list_state = ListState::default();
    list_state.select(Some(tab.cursor));
    frame.render_stateful_widget(list, area, &mut list_state);
    state.layout.borrow_mut().current_offset = list_state.offset();

    if tab.visible_entries.len() > inner_height && area.height > 2 && area.width > 2 {
        let mut sb_state = ScrollbarState::new(tab.visible_entries.len().saturating_sub(1))
            .position(tab.cursor);
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_symbol(Some("│"))
            .thumb_symbol("┃")
            .track_style(Style::default().fg(theme.highlight))
            .thumb_style(Style::default().fg(theme.brand_accent));
        frame.render_stateful_widget(
            scrollbar,
            area.inner(Margin {
                vertical: 1,
                horizontal: 0,
            }),
            &mut sb_state,
        );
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

        let effective_size = if entry.is_dir() {
            tab.dir_sizes.get(&entry.path).copied().unwrap_or(entry.size)
        } else {
            entry.size
        };
        spans.push(Span::styled(
            format!(" {perms} "),
            Style::default().fg(theme.cyan),
        ));
        spans.push(Span::styled("│ ", Style::default().fg(theme.border)));
        spans.push(Span::styled(
            format!("{} ", format_size(effective_size)),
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

    if tab.visual_anchor.is_some() {
        spans.push(Span::styled(
            "  VISUAL ",
            Style::default()
                .bg(theme.selected)
                .fg(theme.highlight)
                .add_modifier(Modifier::BOLD),
        ));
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
    let bar_style = theme.bar_style();
    frame.render_widget(Block::default().style(bar_style), area);

    let key_style = bar_style.fg(theme.accent).add_modifier(Modifier::BOLD);
    let act_style = bar_style.fg(theme.subtle);

    const VISUAL_HINTS: &[(&str, &str)] = &[
        (" j/k", " extend  "),
        ("y/x", " copy/cut  "),
        ("d/D", " trash/del  "),
        ("v/Esc", " exit visual  "),
        ("?", " help  "),
        ("q", " quit"),
    ];
    const SELECTION_HINTS: &[(&str, &str)] = &[
        (" y/x", " copy/cut  "),
        ("d/D", " trash/del  "),
        ("Space", " toggle  "),
        ("Esc", " clear  "),
        ("?", " help  "),
        ("q", " quit"),
    ];
    const FILTER_HINTS: &[(&str, &str)] = &[
        (" f", " edit filter  "),
        ("Esc", " clear filter  "),
        ("hjkl", " nav  "),
        ("?", " help  "),
        ("q", " quit"),
    ];
    const CLIPBOARD_HINTS: &[(&str, &str)] = &[
        (" p", " paste  "),
        ("hjkl", " nav  "),
        ("a/r", " new/ren  "),
        ("d/D", " del  "),
        ("T", " theme  "),
        ("?", " help  "),
        ("q", " quit"),
    ];
    const WIDE_HINTS: &[(&str, &str)] = &[
        (" hjkl", " nav  "),
        ("a", " create  "),
        ("r", " rename  "),
        ("y/x/p", " copy/cut/paste  "),
        ("d/D", " trash/del  "),
        ("f/s", " filter/search  "),
        ("m", " md/raw  "),
        ("T", " theme  "),
        ("?", " help  "),
        ("q", " quit"),
    ];
    const MEDIUM_HINTS: &[(&str, &str)] = &[
        (" hjkl", " nav  "),
        ("a", " new  "),
        ("r", " rename  "),
        ("d/D", " del  "),
        ("f/s", " find  "),
        ("T", " theme  "),
        ("?", " help  "),
        ("q", " quit"),
    ];
    const NARROW_HINTS: &[(&str, &str)] = &[
        (" hjkl", " nav  "),
        ("T", " theme  "),
        ("?", " help  "),
        ("q", " quit"),
    ];

    let tab = state.tab();
    let pairs = if area.width < 64 {
        NARROW_HINTS
    } else if tab.visual_anchor.is_some() {
        VISUAL_HINTS
    } else if !tab.selected.is_empty() {
        SELECTION_HINTS
    } else if !tab.filter.is_empty() {
        FILTER_HINTS
    } else if state.clipboard.is_some() && area.width < 118 {
        CLIPBOARD_HINTS
    } else if area.width >= 118 {
        WIDE_HINTS
    } else if area.width >= 82 {
        MEDIUM_HINTS
    } else {
        NARROW_HINTS
    };

    let hints: Vec<Span> = pairs
        .iter()
        .flat_map(|(k, a)| [Span::styled(*k, key_style), Span::styled(*a, act_style)])
        .collect();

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

pub(crate) fn entry_icon(entry: &FileEntry, style: IconStyle) -> &'static str {
    match style {
        IconStyle::Ascii => {
            if entry.is_symlink {
                "@"
            } else if entry.is_dir() {
                ">"
            } else if entry.is_executable {
                "*"
            } else {
                "-"
            }
        }
        IconStyle::Unicode => {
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
        IconStyle::Nerd => {
            if entry.is_symlink {
                "\u{f0c1}" // nf-fa-link
            } else if entry.is_dir() {
                "\u{f07b}" // nf-fa-folder
            } else if entry.is_executable {
                "\u{f489}" // nf-oct-terminal
            } else {
                match entry
                    .extension
                    .as_deref()
                    .map(str::to_lowercase)
                    .as_deref()
                {
                    Some("rs") => "\u{e7a8}",                          // Rust
                    Some("go") => "\u{e627}",                          // Go
                    Some("py") => "\u{e73c}",                          // Python
                    Some("js" | "mjs" | "cjs") => "\u{e74e}",          // JS
                    Some("ts" | "tsx") => "\u{e628}",                  // TS
                    Some("md" | "markdown" | "mdx") => "\u{e73e}",     // Markdown
                    Some("json") => "\u{e60b}",                        // JSON
                    Some("toml" | "yaml" | "yml" | "ini") => "\u{e615}", // Config
                    Some("sh" | "zsh" | "bash" | "fish") => "\u{f489}", // Shell
                    Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg") => "\u{f1c5}", // Image
                    Some("zip" | "tar" | "gz" | "tgz" | "xz" | "7z") => "\u{f1c6}", // Archive
                    Some("pdf") => "\u{f1c1}",                         // PDF
                    Some("lock") => "\u{f023}",                        // Lock
                    _ => "\u{f15b}",                                   // Generic file
                }
            }
        }
    }
}

pub(crate) fn entry_base_style(entry: &FileEntry, theme: &MonoTheme) -> Style {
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

    let Some(ext) = entry.extension.as_deref() else {
        return Style::default().fg(theme.fg);
    };

    if matches_ext(ext, &["md", "markdown", "mdx", "txt", "rst", "org", "pdf"]) {
        Style::default().fg(theme.cyan)
    } else if matches_ext(
        ext,
        &[
            "toml", "yaml", "yml", "json", "xml", "ini", "env", "lock", "sql",
        ],
    ) {
        Style::default().fg(theme.warning)
    } else if matches_ext(ext, &["sh", "zsh", "bash", "fish"]) {
        Style::default().fg(theme.success)
    } else if matches_ext(
        ext,
        &[
            "png", "jpg", "jpeg", "gif", "webp", "svg", "ico", "mp4", "mov", "mp3", "wav",
        ],
    ) {
        Style::default().fg(theme.magenta)
    } else if matches_ext(ext, &["zip", "tar", "gz", "tgz", "xz", "bz2", "7z", "rar"]) {
        Style::default().fg(theme.error)
    } else {
        Style::default().fg(theme.fg)
    }
}

fn matches_ext(ext: &str, candidates: &[&str]) -> bool {
    candidates.iter().any(|c| ext.eq_ignore_ascii_case(c))
}

pub fn truncate(s: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    let clean: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.width() <= max_width {
        return clean;
    }
    if max_width == 1 {
        return "…".to_string();
    }
    let budget = max_width - 1;
    let mut out = String::new();
    let mut used = 0;
    for ch in clean.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > budget {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

fn home_dir_cached() -> Option<&'static PathBuf> {
    static HOME: OnceLock<Option<PathBuf>> = OnceLock::new();
    HOME.get_or_init(dirs::home_dir).as_ref()
}

fn shorten_home(path: &Path) -> String {
    if let Some(home) = home_dir_cached()
        && let Ok(rest) = path.strip_prefix(home)
    {
        if rest.as_os_str().is_empty() {
            return "~".to_string();
        }
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}
