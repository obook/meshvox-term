//! ui/format.rs
//! Small text formats shared by the panels: coordinates, distances, ages, routes,
//! durations, battery gauge.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

use chrono::TimeZone;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub(super) use crate::config::LOW_BATTERY;
use crate::radio::NodeKind;

/// "44.8267N 0.5571W".
pub fn coord(lat: f64, lon: f64) -> String {
    let ns = if lat < 0.0 { 'S' } else { 'N' };
    let ew = if lon < 0.0 { 'W' } else { 'E' };
    format!("{:.4}{ns} {:.4}{ew}", lat.abs(), lon.abs())
}

/// Short form of a contact detail: node type in caps, distance without the space.
pub(super) fn short(detail: &str) -> String {
    match detail {
        "repeater" => "RPT".into(),
        "room" => "ROOM".into(),
        "sensor" => "SNSR".into(),
        other => other.replace(' ', ""),
    }
}

/// `s` cut and padded to exactly `width` terminal cells (an emoji takes two).
pub(super) fn cells(s: &str, width: usize) -> String {
    // The width of the whole start, not a sum per character: an emoji followed by U+FE0F
    // takes two cells, as the terminal draws it.
    let mut end = 0;
    for (i, c) in s.char_indices() {
        if s[..i + c.len_utf8()].width() > width {
            break;
        }
        end = i + c.len_utf8();
    }
    let out = &s[..end];
    format!("{out}{}", " ".repeat(width - out.width()))
}

/// First 6 hex digits of a contact's key, the node ID shown in the list.
pub(super) fn node_id(conv: &str) -> &str {
    if conv.len() == 12 && conv.bytes().all(|b| b.is_ascii_hexdigit()) {
        &conv[..6]
    } else {
        ""
    }
}

/// Battery as eight cells: "▮▮▮▮▮▮▮▯", or "[#######-]" on the Linux console.
pub fn gauge(pct: u8, ascii: bool) -> String {
    let full = (usize::from(pct.min(100)) * 8 + 50) / 100;
    if ascii {
        format!("[{}{}]", "#".repeat(full), "-".repeat(8 - full))
    } else {
        format!("{}{}", "▮".repeat(full), "▯".repeat(8 - full))
    }
}

/// Text the terminal can show. The Linux console's fonts cover ASCII and the accented Latin
/// letters (Latin-1 and Latin Extended-A), so there anything else, like emoji, becomes "?".
/// Everywhere, what Konsole draws one cell wide while ratatui counts two goes: the terminal
/// would shift the rest of the row, and the next frame would leave stray letters behind.
/// U+FE0F goes too: Konsole widens the emoji before it to two cells, then misses cells when
/// it redraws that row, so letters of the previous screen stay. A one-cell emoji gets a
/// space instead, to keep its two cells.
pub fn ascii_safe(text: &str, ascii: bool) -> std::borrow::Cow<'_, str> {
    // Skin tones (a hand with one is one cell in Konsole), then the Yijing and Tai Xuan Jing
    // symbols that Unicode 16 made wide, shown as the look-alike "≡".
    let skin_tone = |c| ('\u{1f3fb}'..='\u{1f3ff}').contains(&c);
    let wide_bars = |c| matches!(c, '\u{2630}'..='\u{2637}' | '\u{268a}'..='\u{268f}' | '\u{1d300}'..='\u{1d376}');
    const VS16: char = '\u{fe0f}';
    if !ascii && !text.chars().any(|c| skin_tone(c) || wide_bars(c) || c == VS16) {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut safe = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if ascii && !(c.is_ascii() || ('\u{a0}'..='\u{17f}').contains(&c)) {
            safe.push('?');
        } else if c == VS16 && !matches!(chars.peek(), Some('\u{200d}' | '\u{20e3}')) {
            // Kept inside a ZWJ sequence or a keycap, which Konsole draws right.
            if safe.chars().next_back().and_then(|p| p.width()) == Some(1) {
                safe.push(' ');
            }
        } else if wide_bars(c) {
            safe.push('\u{2261}');
        } else if !skin_tone(c) {
            safe.push(c);
        }
    }
    std::borrow::Cow::Owned(safe)
}

/// A turning bar, one step every 150 ms.
pub(super) fn spinner() -> char {
    let tick = chrono::Local::now().timestamp_millis() / 150;
    ['|', '/', '-', '\\'][tick.rem_euclid(4) as usize]
}

/// "5 MIN AGO" for a number of seconds.
pub fn age(secs: i64) -> String {
    if secs < 60 {
        "JUST NOW".into()
    } else if secs < 3600 {
        format!("{} MIN AGO", secs / 60)
    } else if secs < 86_400 {
        format!("{} H AGO", secs / 3600)
    } else {
        format!("{} D AGO", secs / 86_400)
    }
}

/// "FLOOD" when no route is known, "DIRECT" or "2 HOPS (3f > 12)".
pub fn route(path_len: i8, path: &[u8]) -> String {
    match path_len {
        ..0 => "FLOOD".into(),
        0 => "DIRECT".into(),
        n => {
            // shortcut: one byte per hop; firmwares with longer path hashes show them byte by byte.
            let hops: Vec<String> = path
                .iter()
                .take(n as usize)
                .map(|b| format!("{b:02x}"))
                .collect();
            format!("{n} HOPS ({})", hops.join(" > "))
        }
    }
}

/// "3 D 4 H", "5 H 12 MIN" or "12 MIN".
pub fn uptime(secs: u32) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    match (d, h) {
        (0, 0) => format!("{m} MIN"),
        (0, _) => format!("{h} H {m} MIN"),
        _ => format!("{d} D {h} H"),
    }
}

/// Node type in capitals, for the card.
pub(super) fn kind_name(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Chat => "PERSON",
        NodeKind::Repeater => "REPEATER",
        NodeKind::Room => "ROOM",
        NodeKind::Sensor => "SENSOR",
    }
}

/// Local time of a Unix timestamp.
pub(super) fn local(ts: i64) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::Local.timestamp_opt(ts, 0).single()
}

/// "22:39" today, "08/12 22:39" another day: local time of a Unix timestamp.
pub(super) fn hhmm(ts: i64) -> String {
    let Some(time) = local(ts) else {
        return String::new();
    };
    let format = if time.date_naive() == chrono::Local::now().date_naive() {
        "%H:%M"
    } else {
        "%d/%m %H:%M"
    };
    time.format(format).to_string()
}

/// The header above a day's messages, as in MeshVox: "Today", "Yesterday", else
/// "Monday 2 November 2026".
pub(super) fn day_label(day: chrono::NaiveDate, today: chrono::NaiveDate) -> String {
    match (today - day).num_days() {
        ..=0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => day.format("%A %-d %B %Y").to_string(),
    }
}

/// "250" or "62.5" kHz.
pub(super) fn khz(hz: u32) -> String {
    if hz.is_multiple_of(1000) {
        (hz / 1000).to_string()
    } else {
        format!("{:.1}", f64::from(hz) / 1000.0)
    }
}

/// An edit line on `room` cells: the character under the cursor `at` (a byte offset) in
/// reverse video, or `glyph` when the cursor is at the end. The end stays in view while the
/// cursor is there; further left, the view starts at the cursor.
pub(super) fn edit_line(text: &str, at: usize, room: usize, glyph: &'static str, style: Style) -> Vec<Span<'static>> {
    let at = if text.is_char_boundary(at) { at } else { text.len() };
    let chars: Vec<char> = text.chars().collect();
    let at = text[..at].chars().count();
    let room = room.max(1);
    let start = at.min((chars.len() + 1).saturating_sub(room));
    let end = start.saturating_add(room).min(chars.len());
    let part = |from: usize, to: usize| chars[from..to.max(from)].iter().collect::<String>();
    let cursor = style.add_modifier(Modifier::SLOW_BLINK);
    let mut spans = vec![Span::styled(part(start, at), style)];
    match chars.get(at) {
        Some(c) => spans.extend([
            Span::styled(c.to_string(), cursor.add_modifier(Modifier::REVERSED)),
            Span::styled(part(at + 1, end), style),
        ]),
        None => spans.push(Span::styled(glyph, cursor)),
    }
    spans
}
