//! history.rs
//! Message history on disk: one JSON record per line, appended and synced before a message
//! is shown, so that a message fetched from the radio is never lost.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Conversation key of the public channel; other conversations use the contact's prefix in hex.
pub const PUBLIC: &str = "public";
/// Every Meshtastic key starts with "mt:", so the two firmwares' histories stay apart.
pub const MT_PUBLIC: &str = "mt:public";

/// A conversation key or ack tag of the Meshtastic firmware.
pub fn is_meshtastic(key: &str) -> bool {
    key.starts_with("mt:")
}

/// How a channel message reached my radio.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Via {
    /// Repeaters it went through; 0: heard from its sender.
    pub hops: u8,
    /// Those repeaters, the first to relay it first, each by the start of its key in hex. Empty
    /// when my radio did not report the packet (a message it kept while the app was away).
    pub relays: Vec<String>,
    /// Of the last hop, in dB.
    pub snr: Option<f32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Msg {
    /// Unix seconds.
    pub ts: i64,
    pub conv: String,
    pub from: String,
    pub text: String,
    pub outgoing: bool,
    /// Expected ack tag in hex, for a direct message we sent.
    pub ack: Option<String>,
    /// Only for a channel message received (MeshCore); absent from older history lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Via>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Record {
    Msg(Msg),
    Ack { tag: String },
    /// My radio heard a repeater relay my channel message `tag` (radio::convert::channel_tag).
    Repeat { tag: String },
}

/// The last names the radio gave, by conversation key, so that a conversation keeps its name
/// before the radio answers: the channels' (no key, only the name) and the contacts'.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Names {
    pub channels: HashMap<String, String>,
    pub nodes: HashMap<String, String>,
    /// The region of each channel that has its own (App::regions); missing in older files.
    #[serde(default)]
    pub regions: HashMap<String, String>,
}

/// The names file, next to the history.
pub fn names_path(history: &Path) -> PathBuf {
    history.with_file_name("names.json")
}

/// The names last saved; none when the file is missing or unreadable.
pub fn load_names(path: &Path) -> Names {
    let Ok(bytes) = std::fs::read(path) else {
        return Names::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        tracing::warn!("names not read: {e}");
        Names::default()
    })
}

/// Replace the names file; a crash leaves the old one or the new one.
pub fn save_names(path: &Path, names: &Names) -> std::io::Result<()> {
    let new = path.with_extension("json.new");
    std::fs::write(&new, serde_json::to_vec(names)?)?;
    std::fs::rename(&new, path)
}

/// Move the folder of a former project name ("loraterm", "meshcore-m5") to the new one, once:
/// only when the new one does not exist yet, so nothing is ever overwritten.
pub fn carry_over(old: &Path, new: &Path) -> std::io::Result<()> {
    if old.is_dir() && !new.exists() {
        if let Some(parent) = new.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(old, new)?;
    }
    Ok(())
}

/// `$XDG_DATA_HOME/meshvox-term/history.jsonl`, or `~/.local/share/...` without the variable.
pub fn default_path() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
        });
    data.join("meshvox-term/history.jsonl")
}

/// Add one record at the end of the file and sync it to disk before returning.
pub fn append(path: &Path, rec: &Record) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(path)?;
    let mut line = serde_json::to_string(rec)?;
    line.push('\n');
    // A line cut by a crash must not swallow this record.
    if file.metadata()?.len() > 0 {
        let mut last = [0u8];
        file.seek(SeekFrom::End(-1))?;
        file.read_exact(&mut last)?;
        if last[0] != b'\n' {
            line.insert(0, '\n');
        }
    }
    file.write_all(line.as_bytes())?;
    file.sync_data()
}

/// Every readable record of the file; a missing file is an empty history.
pub fn load(path: &Path) -> std::io::Result<Vec<Record>> {
    // Bytes, not a String: a line cut inside a multi-byte character must only lose that line.
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    Ok(bytes
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
        .filter_map(|l| match serde_json::from_slice(l) {
            Ok(rec) => Some(rec),
            Err(e) => {
                tracing::warn!("skipping unreadable history line: {e}");
                None
            }
        })
        .collect())
}

/// Erase the messages of conversation `conv`. Every other line, even an unreadable one, goes
/// as it is to a new file that then replaces the old one: a crash leaves one or the other.
/// Only the radio task writes the history, so no record comes in meanwhile.
pub fn forget(path: &Path, conv: &str) -> std::io::Result<()> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut kept = Vec::with_capacity(bytes.len());
    for line in bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        if !matches!(serde_json::from_slice(line), Ok(Record::Msg(m)) if m.conv == conv) {
            kept.extend_from_slice(line);
            kept.push(b'\n');
        }
    }
    let new = path.with_extension("jsonl.new");
    let mut file = std::fs::File::create(&new)?;
    file.write_all(&kept)?;
    file.sync_all()?;
    std::fs::rename(&new, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn msg(text: &str) -> Record {
        Record::Msg(Msg {
            ts: 1_700_000_000,
            conv: PUBLIC.into(),
            from: "Alice".into(),
            text: text.into(),
            outgoing: false,
            ack: None,
            via: None,
        })
    }

    #[test]
    fn round_trip_keeps_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        let records = [
            msg("one"),
            Record::Ack {
                tag: "01020304".into(),
            },
            msg("two"),
        ];
        for r in &records {
            append(&path, r).unwrap();
        }
        assert_eq!(load(&path).unwrap(), records);
    }

    #[test]
    fn the_way_a_message_came_is_kept_and_older_lines_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        let old = r#"{"kind":"msg","ts":0,"conv":"public","from":"Bob","text":"old","outgoing":false,"ack":null}"#;
        std::fs::write(&path, format!("{old}\n")).unwrap();
        let Record::Msg(plain) = msg("new") else { unreachable!() };
        let via = Some(Via { hops: 2, relays: vec!["ab".into(), "cd".into()], snr: Some(-7.25) });
        let new = Record::Msg(Msg { via, ..plain });
        append(&path, &new).unwrap();
        let records = load(&path).unwrap();
        assert!(matches!(&records[0], Record::Msg(m) if m.text == "old" && m.via.is_none()));
        assert_eq!(records[1..], [new]);
    }

    #[test]
    fn missing_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(&dir.path().join("none.jsonl")).unwrap(), vec![]);
    }

    #[test]
    fn truncated_last_line_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        append(&path, &msg("one")).unwrap();
        append(&path, &msg("two")).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        write!(f, "{{\"kind\":\"msg\",\"ts\":").unwrap();
        assert_eq!(load(&path).unwrap(), vec![msg("one"), msg("two")]);
    }

    #[test]
    fn append_after_truncated_line_is_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        append(&path, &msg("one")).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        write!(f, "{{\"kind\":\"msg\",\"ts\":").unwrap();
        append(&path, &msg("two")).unwrap();
        assert_eq!(load(&path).unwrap(), vec![msg("one"), msg("two")]);
    }

    #[test]
    fn line_cut_inside_an_accent_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        append(&path, &msg("one")).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(
            b"{\"kind\":\"msg\",\"ts\":1,\"conv\":\"public\",\"from\":\"x\",\"text\":\"caf\xC3",
        )
        .unwrap();
        append(&path, &msg("two")).unwrap();
        assert_eq!(load(&path).unwrap(), vec![msg("one"), msg("two")]);
    }

    #[test]
    fn forget_erases_one_conversation_and_keeps_the_other_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        let other = Record::Msg(Msg {
            conv: "channel:1".into(),
            ..match msg("bye") {
                Record::Msg(m) => m,
                _ => unreachable!(),
            }
        });
        append(&path, &msg("one")).unwrap();
        append(&path, &other).unwrap();
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"future line\n").unwrap();
        forget(&path, "channel:1").unwrap();
        assert_eq!(load(&path).unwrap(), vec![msg("one")]);
        assert!(std::fs::read_to_string(&path).unwrap().ends_with("future line\n"));
        forget(&dir.path().join("none.jsonl"), "x").unwrap();
    }

    #[test]
    fn names_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = names_path(&dir.path().join("history.jsonl"));
        assert_eq!(load_names(&path), Names::default());
        let names = Names {
            channels: HashMap::from([("channel:1".into(), "#test".into())]),
            nodes: HashMap::from([("a4cb8fcbd941".into(), "Alice".into())]),
            regions: HashMap::from([("channel:1".into(), "fr-33".into())]),
        };
        save_names(&path, &names).unwrap();
        assert_eq!(load_names(&path), names);
        // A file saved before the regions still loads its names.
        std::fs::write(&path, r##"{"channels":{"channel:1":"#test"},"nodes":{}}"##).unwrap();
        assert_eq!(load_names(&path).channels, names.channels);
        std::fs::write(&path, "{broken").unwrap();
        assert_eq!(load_names(&path), Names::default());
    }

    #[test]
    fn creates_parent_dir() {
        let dir = tempfile::tempdir().unwrap();
        append(&dir.path().join("a/b/history.jsonl"), &msg("one")).unwrap();
    }

    #[test]
    fn carry_over_moves_the_old_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("meshcore-m5"), dir.path().join("meshvox-term"));
        append(&old.join("history.jsonl"), &msg("kept")).unwrap();
        carry_over(&old, &new).unwrap();
        assert!(!old.exists());
        assert_eq!(load(&new.join("history.jsonl")).unwrap(), [msg("kept")]);
    }

    #[test]
    fn carry_over_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("meshcore-m5"), dir.path().join("meshvox-term"));
        append(&old.join("history.jsonl"), &msg("old")).unwrap();
        append(&new.join("history.jsonl"), &msg("new")).unwrap();
        carry_over(&old, &new).unwrap();
        assert!(old.exists());
        assert_eq!(load(&new.join("history.jsonl")).unwrap(), [msg("new")]);
        // Nothing to carry over: no error.
        carry_over(&dir.path().join("none"), &dir.path().join("other")).unwrap();
    }
}
