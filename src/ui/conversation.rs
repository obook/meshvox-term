//! ui/conversation.rs
//! The conversation panel of the Chats tab: the open thread (wrapped and scrollable) and the input line.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;

use super::format::{ascii_safe, day_label, edit_line, local};
use super::{faint, panel, strong, text, Theme, CYAN};
use crate::app::{App, Delivery};
use crate::history::{Msg, Via};
use crate::tiles::name_color;

/// My handle in the thread: my radio's node name. Not the link's name, which is the serial
/// port over USB.
pub(super) fn my_handle(app: &App) -> String {
    app.me.as_ref().map_or_else(|| "me".into(), |me| me.name.clone())
}

/// The color of a sender's marker on the map, so its name stands out from the text.
fn sender_color(name: &str) -> Color {
    let [r, g, b, _] = name_color(name).0;
    Color::Rgb(r, g, b)
}

/// How a channel message came: "2 hops, 5.5 dB", then its relays in order when key p asks.
fn via_label(app: &App, via: &Via, theme: Theme) -> String {
    let mut label = match via.hops {
        0 => "direct".to_string(),
        1 => "1 hop".to_string(),
        n => format!("{n} hops"),
    };
    if theme == Theme::Hacker {
        label = label.to_uppercase();
    }
    if let Some(snr) = via.snr {
        label.push_str(&format!(", {snr:.1} dB"));
    }
    if app.show_paths && !via.relays.is_empty() {
        let relays: Vec<String> = via.relays.iter().map(|hash| app.relay_label(hash)).collect();
        label.push_str(&format!(": {}", relays.join(" > ")));
    }
    let label = ascii_safe(&label, app.ascii);
    match theme {
        Theme::Normal => label.into_owned(),
        Theme::Hacker => format!("[{label}]"),
    }
}

/// One message of the thread on two lines: time, sender and the way a channel message came,
/// then the text with how far a message I sent went: one tick when sent, two when received or repeated (with the count),
/// as in MeshVox. A bar in the left margin marks my messages.
pub(super) fn thread_line<'a>(app: &App, msg: &'a Msg, me: &str, theme: Theme) -> [Line<'a>; 2] {
    // The day is in the header above: the time of day only.
    let time = local(msg.ts).map_or(String::new(), |t| t.format("%H:%M").to_string());
    let from = if msg.outgoing { me } else { &msg.from };
    let from = ascii_safe(from, app.ascii);
    let body = ascii_safe(&msg.text, app.ascii).into_owned();
    let (mut head, mut line) = match theme {
        Theme::Normal => (
            Line::from(vec![
                Span::styled(format!("{time} "), faint(theme)),
                Span::styled(
                    from.into_owned(),
                    Style::new()
                        .fg(if msg.outgoing { CYAN } else { sender_color(&msg.from) })
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![Span::styled("> ", faint(theme)), Span::raw(body)]),
        ),
        Theme::Hacker => (
            Line::from(vec![
                Span::styled(format!("[{time}] "), faint(theme)),
                Span::styled(format!("<{from}>"), strong(theme)),
            ]),
            Line::from(vec![Span::styled("> ", faint(theme)), Span::styled(body, text(theme))]),
        ),
    };
    if let Some(via) = &msg.via {
        head.push_span(Span::styled(format!("  {}", via_label(app, via, theme)), faint(theme)));
    }
    if let Some(status) = app.status(msg) {
        let tick = if app.ascii { "v" } else { "\u{2713}" };
        let tag = match (theme, status) {
            (Theme::Normal, Delivery::Sent) => tick.to_string(),
            (Theme::Normal, Delivery::Received) => tick.repeat(2),
            (Theme::Normal, Delivery::Repeated(n)) => format!("{} {n}", tick.repeat(2)),
            (Theme::Hacker, Delivery::Sent) => "[TX]".into(),
            (Theme::Hacker, Delivery::Received) => "[ACK]".into(),
            (Theme::Hacker, Delivery::Repeated(n)) => format!("[RPT {n}]"),
        };
        let style = match (theme, status) {
            (_, Delivery::Sent) => faint(theme),
            (Theme::Normal, _) => Style::new().fg(CYAN).add_modifier(Modifier::BOLD),
            (Theme::Hacker, _) => strong(theme),
        };
        line.push_span(Span::raw("  "));
        line.push_span(Span::styled(tag, style));
    }
    // Every message gets the margin, so all texts start in the same column.
    let margin = if !msg.outgoing {
        Span::raw("  ")
    } else {
        let bar = if app.ascii { "| " } else { "\u{258c} " };
        Span::styled(bar, strong(theme))
    };
    head.spans.insert(0, margin.clone());
    line.spans.insert(0, margin);
    [head, line]
}

/// "──── Today ────" across the thread, above the first message of a day.
fn day_line(label: String, width: u16, ascii: bool, theme: Theme) -> Line<'static> {
    let label = match theme {
        Theme::Normal => format!(" {label} "),
        Theme::Hacker => format!(" [{}] ", label.to_uppercase()),
    };
    // The label is ASCII: its length is its width. Cut to the width, so it takes one row.
    let label: String = label.chars().take(usize::from(width)).collect();
    let side = usize::from(width).saturating_sub(label.len());
    let dash = if ascii { "-" } else { "\u{2500}" };
    Line::from(vec![
        Span::styled(dash.repeat(side / 2), faint(theme)),
        Span::styled(label, strong(theme)),
        Span::styled(dash.repeat(side - side / 2), faint(theme)),
    ])
}

/// The open conversation (anchored at its latest message) and the input line.
pub(super) fn draw_conversation(frame: &mut Frame, app: &App, area: Rect, theme: Theme) {
    let label = if app.chat == app.public_conv() && theme == Theme::Hacker {
        "#PUBLIC".to_string()
    } else {
        ascii_safe(&app.conv_label(&app.chat), app.ascii).into_owned()
    };
    let focused = app.typing;
    let title = match (theme, app.region_of(&app.chat)) {
        (Theme::Normal, None) => label,
        (Theme::Normal, Some((region, true))) => format!("{label} - region {region}"),
        (Theme::Normal, Some((region, false))) => format!("{label} - region {region} (default)"),
        (Theme::Hacker, None) => format!("COMMS // {label}"),
        (Theme::Hacker, Some((region, true))) => format!("COMMS // {label} [SCOPE {region}]"),
        (Theme::Hacker, Some((region, false))) => format!("COMMS // {label} [SCOPE {region} DEFAULT]"),
    };
    let block = panel(theme, app.ascii, focused, &title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [thread_area, input_area] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);

    let me = my_handle(app);
    let wrap = Wrap { trim: false };
    let mut lines = Vec::new();
    // The thread rows each of my messages takes once wrapped, to lay a band under them.
    let mut mine = Vec::new();
    let mut rows = 0;
    let today = chrono::Local::now().date_naive();
    let mut last_day = None;
    for m in app.thread() {
        // Only when the day advances: a sender whose clock is late must not bring back an
        // earlier day's header in the middle of the thread, which is in arrival order.
        let day = local(m.ts).map(|t| t.date_naive());
        if day > last_day {
            if let Some(day) = day {
                lines.push(day_line(day_label(day, today), thread_area.width, app.ascii, theme));
                rows += 1;
            }
            last_day = day;
        }
        let msg = thread_line(app, m, &me, theme);
        let n = Paragraph::new(msg.to_vec()).wrap(wrap).line_count(thread_area.width);
        if m.outgoing {
            mine.push(rows..rows + n);
        }
        rows += n;
        lines.extend(msg);
    }
    let thread = Paragraph::new(lines).style(text(theme)).wrap(wrap);
    let hidden_above = rows.saturating_sub(usize::from(thread_area.height));
    let top = hidden_above - app.scroll.min(hidden_above);
    frame.render_widget(
        thread.scroll((u16::try_from(top).unwrap_or(u16::MAX), 0)),
        thread_area,
    );
    let band = Style::new().bg(match theme {
        Theme::Normal => Color::Rgb(15, 55, 60),
        Theme::Hacker => Color::Rgb(0, 50, 15),
    });
    for y in 0..thread_area.height {
        if mine.iter().any(|r| r.contains(&(top + usize::from(y)))) {
            let row = Rect { y: thread_area.y + y, height: 1, ..thread_area };
            frame.buffer_mut().set_style(row, band);
        }
    }

    let (prompt, cursor) = match theme {
        Theme::Normal => ("> ", "_"),
        Theme::Hacker => ("root@mesh:~$ ", if app.ascii { "_" } else { "█" }),
    };
    let room = usize::from(input_area.width).saturating_sub(prompt.len());
    // Without the keys, no cursor: the end of the line, then a blank.
    let (at, cursor) = if focused { (app.input_at, cursor) } else { (app.input.len(), " ") };
    let mut input = vec![Span::styled(prompt, strong(theme))];
    input.extend(edit_line(&app.input, at, room, cursor, text(theme)));
    frame.render_widget(
        Paragraph::new(Line::from(input)).style(text(theme)),
        input_area,
    );
}
