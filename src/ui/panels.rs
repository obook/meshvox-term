//! ui/panels.rs
//! Header banner, contact list and key footer.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::format::{gauge, spinner, LOW_BATTERY};
use super::{alert, faint, panel, strong, text, Theme};
use crate::app::{App, Tab};
use crate::radio::{is_serial_port, Firmware, Link, Pairing, ANY_RADIO};

/// The banner: link state, battery and node count, or the current notice.
pub(super) fn draw_header(frame: &mut Frame, app: &App, area: Rect, theme: Theme) {
    let low = app.battery.is_some_and(|b| b.pct < LOW_BATTERY);
    let status = match (theme, &app.notice, &app.link) {
        (Theme::Normal, Some(notice), _) => Span::styled(notice.clone(), alert(theme)),
        (Theme::Hacker, Some(notice), _) => {
            Span::styled(format!(">> ERR :: {notice}"), alert(theme))
        }
        (Theme::Normal, None, Link::Connected(name)) => {
            let battery = app
                .battery
                .map(|b| format!(" - battery {} % {}", b.pct, gauge(b.pct, app.ascii)))
                .unwrap_or_default();
            let line = format!(
                "Connected to {name} ({}){battery} - {} contacts",
                app.firmware.name(),
                app.nodes.len()
            );
            Span::styled(
                line,
                if low {
                    alert(theme)
                } else {
                    Style::new().fg(Color::Green).add_modifier(Modifier::BOLD)
                },
            )
        }
        (Theme::Normal, None, Link::Searching(name)) => Span::styled(
            match name.as_str() {
                ANY_RADIO => format!("Searching for a radio: USB, then Bluetooth {}", spinner()),
                port if is_serial_port(port) => format!("Opening {port} (USB) {}", spinner()),
                name => format!("Trying {name} over Bluetooth {} (is a phone connected to it?)", spinner()),
            },
            Style::new().fg(Color::Yellow),
        ),
        (Theme::Normal, None, Link::Waiting(at)) => Span::styled(
            format!("No radio reached (is a phone connected to it?) - next try in {} s {}", secs_until(*at), spinner()),
            Style::new().fg(Color::Yellow),
        ),
        (Theme::Normal, None, Link::Lost(reason)) => Span::styled(
            format!("Link lost: {reason} - retrying {}", spinner()),
            Style::new().fg(Color::Yellow),
        ),
        (Theme::Hacker, None, Link::Connected(name)) => {
            let power = app
                .battery
                .map(|b| format!(" :: PWR {} {}%", gauge(b.pct, app.ascii), b.pct))
                .unwrap_or_default();
            Span::styled(
                format!(
                    ">> LINK ESTABLISHED :: {name} :: {}{power} :: {} NODES",
                    app.firmware.name().to_uppercase(),
                    app.nodes.len()
                ),
                if low { alert(theme) } else { strong(theme) },
            )
        }
        (Theme::Hacker, None, Link::Searching(name)) => Span::styled(
            match name.as_str() {
                ANY_RADIO => format!(">> SCANNING USB, THEN BLUETOOTH {}", spinner()),
                port if is_serial_port(port) => format!(">> OPENING {port} {}", spinner()),
                name => format!(
                    ">> CONNECTING TO {name} OVER BLUETOOTH {} :: IS A PHONE CONNECTED TO IT?",
                    spinner()
                ),
            },
            strong(theme),
        ),
        (Theme::Hacker, None, Link::Waiting(at)) => Span::styled(
            format!(">> NO RADIO REACHED :: IS A PHONE CONNECTED TO IT? :: RETRY IN {} S {}", secs_until(*at), spinner()),
            strong(theme),
        ),
        (Theme::Hacker, None, Link::Lost(reason)) => Span::styled(
            format!(">> LINK LOST :: {reason} :: RETRYING {}", spinner()),
            strong(theme),
        ),
    };
    let line = match theme {
        Theme::Normal => Line::from(status),
        Theme::Hacker => Line::from(vec![
            status,
            Span::styled(
                if app.ascii { " _" } else { " █" },
                text(theme).add_modifier(Modifier::SLOW_BLINK),
            ),
        ]),
    };
    let title = match theme {
        Theme::Normal => "meshvox-term  for MeshCore companion and Meshtastic radios",
        Theme::Hacker => "MESHVOX-TERM",
    };
    let clock = chrono::Local::now().format(" %H:%M:%S ").to_string();
    let block = panel(theme, app.ascii, false, title).title(Line::styled(clock, text(theme)).right_aligned());
    frame.render_widget(Paragraph::new(line).block(block), area);
}

/// Whole seconds left until `at`, rounded up: a countdown from 5 ends on 1.
fn secs_until(at: std::time::Instant) -> u64 {
    at.saturating_duration_since(std::time::Instant::now()).as_secs_f32().ceil() as u64
}

/// The keys of the open tab, Normal names then Hacker names.
fn keys(app: &App) -> Vec<(&'static str, &'static str, &'static str)> {
    let arrows = if app.ascii { "up/down" } else { "↑↓" };
    let sideways = if app.ascii { "left/right" } else { "←→" };
    let mut keys = match (app.tab, app.typing) {
        (Tab::Chats, _) if app.new_channel.is_some() => vec![
            ("Enter", "join", "JOIN"),
            ("Esc", "cancel", "ABORT"),
        ],
        (Tab::Chats, _) if app.region_edit.is_some() => vec![
            ("Enter", "save", "COMMIT"),
            ("Esc", "cancel", "ABORT"),
        ],
        (Tab::Chats, _) if app.delete.is_some() => {
            vec![("y", "delete", "CONFIRM"), ("other key", "keep", "ABORT")]
        }
        (Tab::Chats, true) => vec![
            ("Enter", "send", "TRANSMIT"),
            ("Esc", "leave input", "ABORT"),
            ("PgUp/PgDn", "scroll", "SCROLLBACK"),
        ],
        // Short names: the whole line fits in 100 columns.
        (Tab::Chats, false) => vec![
            (arrows, "chat", "CHAT"),
            ("Enter", "write", "COMPOSE"),
            ("PgUp/PgDn", "scroll", "SCROLL"),
            ("n", "join", "JOIN"),
            ("r", "region", "SCOPE"),
            ("p", "via", "VIA"),
            ("d", "delete", "PURGE"),
        ],
        (Tab::Contacts, _) if app.remove.is_some() => {
            vec![("y", "remove", "CONFIRM"), ("other key", "keep", "ABORT")]
        }
        (Tab::Contacts, _) => vec![
            (arrows, "move", "SELECT"),
            (sideways, "filter", "FILTER"),
            ("Enter", "write", "COMPOSE"),
            ("p", "ping", "PING"),
            ("i", "info", "INFO"),
            ("t", "trace", "TRACE"),
            ("f", "favorite", "FAV"),
            ("c", "reset route", "REROUTE"),
            ("s", "share", "SHARE"),
            ("x", "remove", "DELETE"),
            ("r", "refresh", "REFRESH"),
        ],
        (Tab::Map, _) => vec![
            ("arrows", "pan", "PAN"),
            ("+/-", "zoom", "ZOOM"),
            ("[ ]", "node", "NODE"),
            ("p", "ping", "PING"),
            ("i", "info", "INFO"),
            ("t", "trace", "TRACE"),
            ("f", "favorite", "FAV"),
            ("r", "refresh", "REFRESH"),
            ("s", "", "SWEEP"), // Hacker look only
        ],
        (Tab::Device, _) if matches!(app.pairing, Some(Pairing::Pin(_))) => vec![
            ("0-9", "PIN", "PIN"),
            ("Enter", "pair", "BOND"),
            ("Esc", "cancel", "ABORT"),
        ],
        (Tab::Device, _) if app.console => vec![
            ("Enter", "run", "EXEC"),
            (arrows, "last commands", "HISTORY"),
            ("PgUp/PgDn", "scroll", "SCROLL"),
            ("Esc", "close", "ABORT"),
        ],
        (Tab::Device, _) if app.firmware == Firmware::MeshCore => vec![
            (":", "commands", "CONSOLE"),
            ("a", "advert to neighbours", "ADVERT ZERO-HOP"),
            ("f", "advert to all", "ADVERT FLOOD"),
            ("d", "discover", "DISCOVER"),
            ("p", "pair", "PAIR"),
            ("r", "reboot", "REBOOT"),
        ],
        (Tab::Device, _) => vec![(":", "commands", "CONSOLE"), ("p", "pair", "PAIR")],
    };
    let panel_open =
        app.new_channel.is_some() || app.delete.is_some() || app.region_edit.is_some() || app.remove.is_some();
    if !app.typing && !app.console && !panel_open && !matches!(app.pairing, Some(Pairing::Pin(_))) {
        keys.extend([("1-4", "tabs", "TABS"), ("q", "quit", "EXIT")]);
    }
    keys
}

/// The keys line at the bottom.
pub(super) fn draw_footer(frame: &mut Frame, app: &App, area: Rect, theme: Theme) {
    let spans: Vec<Span> = keys(app)
        .into_iter()
        .filter(|(_, normal, _)| theme == Theme::Hacker || !normal.is_empty())
        .flat_map(|(k, normal, hacker)| match theme {
            Theme::Normal => [
                Span::styled(
                    format!(" {k} "),
                    Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!("{normal}  ")),
            ],
            Theme::Hacker => [
                // "[ ]" is in brackets already.
                Span::styled(
                    match k.starts_with('[') {
                        true => format!(" {k}"),
                        false => format!(" [{}]", k.to_uppercase()),
                    },
                    strong(theme),
                ),
                Span::styled(format!(" {hacker} "), faint(theme)),
            ],
        })
        .collect();
    frame.render_widget(Paragraph::new(Line::from(spans)).style(text(theme)), area);
}
