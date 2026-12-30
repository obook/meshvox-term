//! ui/card.rs
//! The card on the right: everything known about the selected node, my radio or the public channel.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::format::{age, ascii_safe, coord, hhmm, kind_name, route, spinner, uptime};
use super::radio_card::radio_lines;
use super::{alert, faint, panel, strong, text, Theme};
use crate::app::{App, Delivery, Ping, MY_RADIO};
use crate::geo::{bearing_deg, cardinal, distance_km, format_distance};
use crate::history::Msg;
use crate::radio::{Node, NodeKind, Report};

/// "LABEL  value" row of the node card.
pub(super) fn field<'a>(theme: Theme, label: &'a str, value: String, style: Style) -> Line<'a> {
    Line::from(vec![
        Span::styled(format!("{label:<7}"), faint(theme)),
        Span::styled(value, style),
    ])
}

/// "3 (LAST 22:39)" for a conversation.
pub(super) fn msgs_summary(app: &App, conv: &str) -> String {
    let msgs: Vec<&Msg> = app.msgs.iter().filter(|m| m.conv == conv).collect();
    match msgs.last() {
        Some(last) => format!("{} (LAST {})", msgs.len(), hhmm(last.ts)),
        None => "0".into(),
    }
}

/// Card lines for a contact: identity, distance, freshness, route, messages, then ping
/// results (a person answers a path discovery on MeshCore, a traceroute on Meshtastic).
pub(super) fn node_lines<'a>(app: &App, node: &Node, theme: Theme) -> Vec<Line<'a>> {
    let mut lines = vec![
        field(theme, "ID", node.prefix.clone(), text(theme)),
        field(theme, "TYPE", kind_name(node.kind).into(), text(theme)),
    ];
    if node.favorite {
        lines.push(field(theme, "FAV", "YES".into(), strong(theme)));
    }
    match (app.self_pos, node.pos) {
        (Some(me), Some(p)) => {
            let b = bearing_deg(me, p);
            let dist = format_distance(distance_km(me, p)).replace(' ', "");
            lines.push(field(
                theme,
                "DIST",
                format!("{dist}  CAP {b:03.0} {}", cardinal(b)),
                text(theme),
            ));
        }
        _ => lines.push(field(theme, "DIST", "-".into(), faint(theme))),
    }
    lines.push(match node.pos {
        Some(p) => field(theme, "POS", coord(p.lat, p.lon), text(theme)),
        None => field(theme, "POS", "UNKNOWN".into(), faint(theme)),
    });
    if node.heard == 0 {
        lines.push(field(theme, "HEARD", "NEVER".into(), faint(theme)));
    } else {
        let secs = chrono::Utc::now().timestamp() - i64::from(node.heard);
        // Bright within the hour, plain within the day, faint beyond.
        let style = if secs < 3600 {
            strong(theme)
        } else if secs < 86_400 {
            text(theme)
        } else {
            faint(theme)
        };
        lines.push(field(theme, "HEARD", age(secs.max(0)), style));
    }
    lines.push(field(
        theme,
        "ROUTE",
        route(node.path_len, &node.path),
        text(theme),
    ));
    lines.push(field(
        theme,
        "MSGS",
        msgs_summary(app, &node.prefix),
        text(theme),
    ));
    if node.kind == NodeKind::Chat {
        let acked = app
            .msgs
            .iter()
            .rev()
            .find(|m| m.conv == node.prefix && app.status(m) == Some(Delivery::Received));
        lines.push(field(
            theme,
            "ACK",
            acked.map_or("-".into(), |m| format!("LAST {}", hhmm(m.ts))),
            text(theme),
        ));
        let first_relays = app.first_relays(&node.name);
        if !first_relays.is_empty() {
            lines.push(Line::styled("-- FIRST RELAYS ----------", faint(theme)));
            // The top 3: the card has more to show below.
            for (relay, count) in first_relays.iter().take(3) {
                let relay = ascii_safe(relay, app.ascii);
                lines.push(Line::styled(format!("{count:>3}  {relay}"), text(theme)));
            }
        }
    }
    lines.push(Line::styled("-- PING ------------------", faint(theme)));
    match app.pings.get(&node.prefix) {
        None => lines.push(Line::styled("[P] PING", strong(theme))),
        Some(Ping::Waiting) => lines.push(Line::styled(
            format!("PINGING {}", spinner()),
            strong(theme),
        )),
        Some(Ping::Failed(reason)) => {
            lines.push(Line::styled(reason.to_uppercase(), alert(theme)));
            lines.push(Line::styled("[P] PING AGAIN", text(theme)));
        }
        Some(Ping::Pong {
            rtt_ms,
            snr,
            battery_mv,
            uptime: up,
            noise,
        }) => {
            let rtt = *rtt_ms as f64 / 1000.0;
            lines.push(field(
                theme,
                "PONG",
                format!("{rtt:.1} s  SNR {snr:.1} dB"),
                strong(theme),
            ));
            lines.push(field(
                theme,
                "BAT",
                format!("{:.2} V", f64::from(*battery_mv) / 1000.0),
                text(theme),
            ));
            lines.push(field(theme, "UP", uptime(*up), text(theme)));
            lines.push(field(theme, "NOISE", format!("{noise} dBm"), text(theme)));
            lines.push(Line::styled("[P] PING AGAIN", text(theme)));
        }
        Some(Ping::Trace { rtt_ms, hops, snr }) => {
            let rtt = *rtt_ms as f64 / 1000.0;
            lines.push(field(
                theme,
                "TRACE",
                if *hops == 0 {
                    format!("{rtt:.1} s  DIRECT")
                } else {
                    format!("{rtt:.1} s  {hops} HOPS")
                },
                strong(theme),
            ));
            if let Some(snr) = snr {
                lines.push(field(theme, "SNR", format!("{snr:.1} dB"), text(theme)));
            }
            lines.push(Line::styled("[P] PING AGAIN", text(theme)));
        }
    }
    if let Some((title, report)) = app.reports.get(&node.prefix) {
        lines.extend(report_lines(title, report, app.ascii, theme));
    }
    match node.kind {
        NodeKind::Repeater => lines.push(Line::styled("[I] INFO  [T] TRACE", text(theme))),
        NodeKind::Room => lines.push(Line::styled("[I] INFO", text(theme))),
        _ => {}
    }
    if app.remove.as_ref().is_some_and(|n| n.prefix == node.prefix) {
        lines.push(Line::styled("REMOVE FROM THE RADIO?", alert(theme)));
        lines.push(Line::styled("y: remove - any other key: keep", faint(theme)));
    }
    lines
}

/// "-- TITLE ----", then the answer: a line per reading, the error, or a spinner meanwhile.
pub(super) fn report_lines<'a>(title: &str, report: &Report, ascii: bool, theme: Theme) -> Vec<Line<'a>> {
    let mut lines = vec![Line::styled(format!("-- {title} {}", "-".repeat(22 - title.len().min(21))), faint(theme))];
    match report {
        Report::Waiting => lines.push(Line::styled(format!("ASKING {}", spinner()), strong(theme))),
        Report::Failed(reason) => lines.push(Line::styled(reason.to_uppercase(), alert(theme))),
        Report::Lines(rows) => {
            for (label, value) in rows {
                lines.push(Line::from(vec![
                    Span::styled(format!("{label:<7}"), faint(theme)),
                    Span::styled(ascii_safe(value, ascii).into_owned(), text(theme)),
                ]));
            }
        }
    }
    lines
}

/// Everything known about the selected contact.
pub(super) fn draw_card(frame: &mut Frame, app: &App, area: Rect, theme: Theme) {
    let conv = app.selected_conv();
    if let (MY_RADIO, Some(radio)) = (conv.as_str(), &app.me) {
        let title = match theme {
            Theme::Normal => format!("My radio: {}", ascii_safe(&radio.name, app.ascii)),
            Theme::Hacker => format!("RADIO :: {}", ascii_safe(&radio.name, app.ascii)),
        };
        frame.render_widget(
            Paragraph::new(radio_lines(app, radio, theme))
                .style(text(theme))
                .block(panel(theme, app.ascii, false, &title)),
            area,
        );
        return;
    }
    let (title, lines) = match app.nodes.iter().find(|n| n.prefix == conv) {
        Some(node) => {
            let name = ascii_safe(&node.name, app.ascii);
            let title = match theme {
                Theme::Normal => format!("Node: {name}"),
                Theme::Hacker => format!("NODE :: {name}"),
            };
            (title, node_lines(app, node, theme))
        }
        None => (
            "Node".to_string(),
            vec![Line::styled("No node heard yet", faint(theme))],
        ),
    };
    let mut block = panel(theme, app.ascii, false, &title);
    if app.is_online(&conv) {
        block = block.title_style(Style::new().add_modifier(Modifier::BOLD));
    }
    frame.render_widget(Paragraph::new(lines).style(text(theme)).block(block), area);
}
