//! ui/chats.rs
//! The conversation list of the Chats tab: the public channel, then the conversations,
//! latest first, each with its last message and its unread count; and the panel that asks
//! for a new channel's name, a channel's region, or before a delete.
//!
//! Author: O. Booklage
//! Date: November 2026
//! Licence: GPL-3.0

use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use super::format::{ascii_safe, cells};
use super::{faint, panel, strong, text, Theme, BLACK, GREEN};
use crate::app::{hashtag, App};

pub(super) fn draw_chats(frame: &mut Frame, app: &App, area: Rect, theme: Theme) {
    let chats = app.chats();
    // Inside the borders and the selection mark.
    let width = usize::from(area.width).saturating_sub(4);
    let items: Vec<ListItem> = chats
        .iter()
        .map(|r| {
            let unread = if r.unread > 0 {
                format!(" {}", r.unread)
            } else {
                String::new()
            };
            let label = match theme {
                Theme::Hacker if r.conv == app.public_conv() => "#PUBLIC".to_string(),
                _ => ascii_safe(&r.label, app.ascii).into_owned(),
            };
            // As in MeshVox: the name is cut first, its region and unread count stay. The
            // radio's default region is fainter than a channel's own.
            let (region, own) = app.region_of(&r.conv).map_or((String::new(), false), |(r, own)| (format!(" {r}"), own));
            let label = cells(&label, width.saturating_sub(unread.len() + region.len()));
            let name = Line::from(vec![
                // Unread or online: bold.
                Span::styled(
                    label,
                    if r.unread > 0 || app.is_online(&r.conv) {
                        strong(theme)
                    } else {
                        text(theme)
                    },
                ),
                Span::styled(region, if own { text(theme) } else { faint(theme) }),
                Span::styled(unread, strong(theme)),
            ]);
            let last = Line::styled(
                cells(&ascii_safe(&r.detail, app.ascii), width),
                faint(theme),
            );
            ListItem::new(vec![name, last])
        })
        .collect();
    let (symbol, highlight) = match theme {
        Theme::Normal => (
            if app.ascii { "> " } else { "▶ " },
            Style::new()
                .bg(Color::Rgb(0, 60, 80))
                .add_modifier(Modifier::BOLD),
        ),
        Theme::Hacker => (
            "> ",
            Style::new()
                .fg(BLACK)
                .bg(GREEN)
                .add_modifier(Modifier::BOLD),
        ),
    };
    let title = match theme {
        Theme::Normal => format!("Chats ({})", chats.len()),
        Theme::Hacker => format!("COMMS ({})", chats.len()),
    };
    let selected = chats.iter().position(|r| r.conv == app.chat);
    let list = List::new(items)
        .block(panel(theme, app.ascii, !app.typing, &title))
        .highlight_symbol(symbol)
        .highlight_style(highlight);
    frame.render_stateful_widget(list, area, &mut ListState::default().with_selected(selected));
}

/// The panel over the Chats tab: the name of a new channel (key n), the region of the open
/// channel (key r), or the question before a delete (key d).
pub(super) fn draw_chat_panel(frame: &mut Frame, app: &App, area: Rect, theme: Theme) {
    let normal = theme == Theme::Normal;
    let (title, lines) = if let Some(typed) = &app.new_channel {
        let cursor = if normal || app.ascii { "_" } else { "█" };
        let name = Line::from(vec![
            Span::styled("Name: ", strong(theme)),
            Span::styled(ascii_safe(&hashtag(typed), app.ascii).into_owned(), text(theme)),
            Span::styled(cursor, text(theme).add_modifier(Modifier::SLOW_BLINK)),
        ]);
        let help = "Same name, same case: same channel for all";
        (if normal { "New channel" } else { "JOIN CHANNEL" }, vec![name, Line::styled(help, faint(theme))])
    } else if let Some(typed) = &app.region_edit {
        let cursor = if normal || app.ascii { "_" } else { "█" };
        let name = Line::from(vec![
            Span::styled("Region: ", strong(theme)),
            Span::styled(ascii_safe(typed, app.ascii).into_owned(), text(theme)),
            Span::styled(cursor, text(theme).add_modifier(Modifier::SLOW_BLINK)),
        ]);
        let help = "Its messages flood only there. Empty: the radio's default region";
        (if normal { "Channel region" } else { "SCOPE" }, vec![name, Line::styled(help, faint(theme))])
    } else if let Some(conv) = &app.delete {
        let label = ascii_safe(&app.conv_label(conv), app.ascii).into_owned();
        let erased = if conv.starts_with("channel:") {
            "Erases its messages; the radio leaves it."
        } else {
            "Erases its messages from the history."
        };
        let lines = vec![
            Line::styled(format!("Delete {label}?"), strong(theme)),
            Line::styled(erased, text(theme)),
            Line::styled("y: delete - any other key: keep", faint(theme)),
        ];
        (if normal { "Delete" } else { "PURGE" }, lines)
    } else {
        return;
    };
    let width = area.width.min(50);
    let panel = Paragraph::new(lines)
        .style(text(theme))
        .wrap(Wrap { trim: true })
        .block(panel(theme, app.ascii, true, title));
    let height = u16::try_from(panel.line_count(width)).unwrap_or(u16::MAX);
    let area = area.centered(Constraint::Length(width), Constraint::Length(height));
    frame.render_widget(Clear, area);
    frame.render_widget(panel, area);
}
