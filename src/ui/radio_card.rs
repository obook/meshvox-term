//! ui/radio_card.rs
//! The card of my own radio: model, firmware, battery, radio settings, position and link;
//! and the pairing, with or without a radio.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

use ratatui::text::{Line, Span};

use super::card::{field, report_lines};
use super::format::{ascii_safe, coord, edit_line, hhmm, khz, uptime, LOW_BATTERY};
use super::{alert, faint, strong, text, Theme};
use crate::app::{App, MY_RADIO};
use crate::radio::{Firmware, Link, MyRadio, Pairing};

/// What my radio says about itself, its battery and the link.
pub(super) fn radio_lines<'a>(app: &App, radio: &MyRadio, theme: Theme) -> Vec<Line<'a>> {
    let or_dash = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".into());
    let fw = match (&radio.version, &radio.build) {
        (Some(v), Some(b)) => format!("{v} ({b})"),
        (Some(x), None) | (None, Some(x)) => x.clone(),
        (None, None) => "-".into(),
    };
    let mut lines = vec![
        field(theme, "MODEL", or_dash(&radio.model), text(theme)),
        field(theme, "FW", fw, text(theme)),
    ];
    lines.push(match app.battery {
        Some(b) => field(
            theme,
            "BAT",
            // The percentage is in the banner already, with its gauge.
            format!("{:.2} V", f64::from(b.mv) / 1000.0),
            if b.pct < LOW_BATTERY {
                alert(theme)
            } else {
                text(theme)
            },
        ),
        None => field(theme, "BAT", "-".into(), faint(theme)),
    });
    if let Some((used, total)) = app.battery.and_then(|b| b.used_kb.zip(b.total_kb)) {
        lines.push(field(
            theme,
            "STORE",
            format!("{used} / {total} KB"),
            text(theme),
        ));
    }
    // Meshtastic on a preset gives no frequency, only the region and preset names.
    if radio.freq_khz != 0 {
        lines.push(field(
            theme,
            "FREQ",
            format!("{:.3} MHz", f64::from(radio.freq_khz) / 1000.0),
            text(theme),
        ));
    }
    let lora = match &radio.preset {
        Some(preset) => preset.clone(),
        None => format!(
            "BW {} kHz SF {} CR {}",
            khz(radio.bw_hz),
            radio.sf,
            radio.cr
        ),
    };
    lines.push(field(theme, "LORA", lora, text(theme)));
    let max = if radio.max_tx_power > 0 {
        format!(" (max {})", radio.max_tx_power)
    } else {
        String::new()
    };
    lines.push(field(
        theme,
        "TX",
        format!("{} dBm{max}", radio.tx_power),
        text(theme),
    ));
    // Shown as MeshVox does: no line when the firmware does not know regions.
    match &radio.region {
        Some(Some(name)) => lines.push(field(theme, "REGION", name.clone(), text(theme))),
        Some(None) => lines.push(field(theme, "REGION", "NONE".into(), faint(theme))),
        None => {}
    }
    lines.push(match app.self_pos {
        Some(p) => field(theme, "POS", coord(p.lat, p.lon), text(theme)),
        None => field(theme, "POS", "UNKNOWN".into(), faint(theme)),
    });
    // Whether my adverts carry the position, as MeshVox's "Position in adverts".
    lines.push(field(
        theme,
        "ADVERT",
        if radio.shares_position {
            "POSITION SHARED".into()
        } else {
            "POSITION HIDDEN".into()
        },
        text(theme),
    ));
    if let Some((flood, ts)) = app.advert {
        let to = if flood { "ALL" } else { "NEIGHBOURS" };
        lines.push(field(theme, "SENT", format!("TO {to} {}", hhmm(ts)), text(theme)));
    }
    if app.firmware == Firmware::MeshCore {
        // Who may read my telemetry, as MeshVox's switch: every node or no one.
        let telemetry = if radio.telemetry { "FOR ALL" } else { "FOR NO ONE" };
        lines.push(field(theme, "TELEM", telemetry.into(), text(theme)));
    }
    if let Some(bytes) = radio.path_hash {
        let unit = if bytes == 1 { "BYTE" } else { "BYTES" };
        lines.push(field(theme, "HASH", format!("{bytes} {unit} PER RELAY"), text(theme)));
    }
    // Whether the GPS receiver looks for satellites; a switch set to off keeps it off,
    // whatever the setting says.
    lines.push(match (radio.gps, radio.gps_switch) {
        (Some(_), Some(false)) => field(theme, "GPS", "OFF (SWITCH)".into(), text(theme)),
        (Some(true), _) => field(theme, "GPS", "ON".into(), text(theme)),
        (Some(false), _) => field(theme, "GPS", "OFF".into(), text(theme)),
        (None, _) => field(theme, "GPS", "-".into(), faint(theme)),
    });
    if let Some(s) = app.stats {
        lines.push(field(theme, "NOISE", format!("{} dBm  LAST {} dBm {:.1} dB", s.noise, s.rssi, s.snr), text(theme)));
        let air = |secs: u32| if secs < 60 { format!("{secs} S") } else { uptime(secs) };
        lines.push(field(theme, "AIR", format!("TX {}  RX {}", air(s.tx_air), air(s.rx_air)), text(theme)));
        lines.push(field(theme, "PKTS", format!("RX {}  TX {}", s.recv, s.sent), text(theme)));
    }
    // shortcut: the maximum is not shown; meshcore-rs 0.2.0 caps the firmware's value at 255.
    lines.push(field(
        theme,
        "NODES",
        app.nodes.len().to_string(),
        text(theme),
    ));
    lines.push(match (&app.link, app.connected_since) {
        (Link::Connected(name), Some(since)) => field(
            theme,
            "LINK",
            format!("{name}  {}", uptime(since.elapsed().as_secs() as u32)),
            text(theme),
        ),
        _ => field(theme, "LINK", "DOWN".into(), alert(theme)),
    });
    if let Some((title, report)) = app.reports.get(MY_RADIO) {
        lines.extend(report_lines(title, report, app.ascii, theme));
    }
    lines
}

/// The console's panel: the last of its lines that fit in `rows` (PageUp scrolls back), then
/// the command line while it is open, in the alert color like the PIN.
pub(super) fn console_lines<'a>(app: &App, theme: Theme, rows: usize) -> Vec<Line<'a>> {
    if app.log.is_empty() && !app.console {
        return vec![Line::styled(": type a command; help lists them", faint(theme))];
    }
    let shown = rows.saturating_sub(usize::from(app.console));
    let end = app.log.len().saturating_sub(app.log_scroll);
    let mut lines: Vec<Line> = app.log[end.saturating_sub(shown)..end].iter().map(|line| {
        let style = match line {
            l if l.starts_with("ERR") => alert(theme),
            l if l.starts_with('>') => strong(theme),
            _ => text(theme),
        };
        Line::styled(ascii_safe(line, app.ascii).into_owned(), style)
    }).collect();
    if app.console {
        let mut line = vec![Span::styled("> ", alert(theme))];
        line.extend(edit_line(&app.command, app.command_at, usize::MAX, "_", alert(theme)));
        lines.push(Line::from(line));
    }
    lines
}

/// Where the pairing stands. When it asks for the PIN: what to type, where to read it and
/// what is typed so far, in the alert color, to catch the eye.
pub(super) fn pairing_lines<'a>(app: &App, theme: Theme) -> Vec<Line<'a>> {
    match &app.pairing {
        Some(Pairing::Running) => vec![field(theme, "PAIR", "IN PROGRESS...".into(), text(theme))],
        Some(Pairing::Pin(name)) => {
            let ask = match theme {
                Theme::Normal => format!("Type the PIN shown on the screen of {name}"),
                Theme::Hacker => format!("ENTER PIN FROM {name} SCREEN"),
            };
            vec![
                Line::default(),
                field(theme, "PIN", ask, alert(theme)),
                field(theme, "", format!("> {}_", app.pin), alert(theme)),
                field(theme, "", "Enter: pair   Esc: cancel".into(), faint(theme)),
            ]
        }
        Some(Pairing::Paired(name, ts)) => vec![field(
            theme,
            "PAIR",
            format!("PAIRED {name} {}", hhmm(*ts)),
            text(theme),
        )],
        Some(Pairing::Failed(_)) | None => vec![], // a failure is in the notice
    }
}
