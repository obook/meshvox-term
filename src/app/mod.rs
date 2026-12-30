//! app/mod.rs
//! Application state, without any I/O: link, my radio, contacts, messages, pings, the open
//! tab, the open conversation, the selected contact and the map view. apply() takes the radio's updates (radio::FromRadio) and the ui/ module draws
//! the state. keys.rs turns keys into state changes and radio commands.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

mod console;
mod keys;
mod settings;
#[cfg(test)]
mod tests;
mod update;

pub use settings::Setting;

use std::collections::{HashMap, HashSet};

use crate::config::{FIT_PX, ONLINE_SECS};
use crate::geo::{distance_km, format_distance, Pos};
use crate::history::{is_meshtastic, Msg, Record, MT_PUBLIC, PUBLIC};
use crate::map::MapView;
pub use crate::radio::Ping;
use crate::radio::{Battery, Firmware, Link, MyRadio, Node, NodeKind, Pairing, Report, Stats};

/// How far a message I sent went, as MeshVox shows it with ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Delivery {
    /// The radio sent it.
    Sent,
    /// The destination acknowledged it (a direct message).
    Received,
    /// My radio heard repeaters relay it this many times (a channel message).
    Repeated(u32),
}

/// Conversation key of the row for my own radio.
pub const MY_RADIO: &str = "radio";

/// The four tabs, as in the MeshVox app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tab {
    Chats,
    Contacts,
    Map,
    Device,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Chats, Tab::Contacts, Tab::Map, Tab::Device];
}

/// The filters of the contact list, in the MeshVox app's order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Filter {
    Contacts,
    Favorites,
    Repeaters,
    All,
}

impl Filter {
    pub const ALL: [Filter; 4] = [
        Filter::Contacts,
        Filter::Favorites,
        Filter::Repeaters,
        Filter::All,
    ];

    /// As in MeshVox: Contacts are people, Repeaters are repeaters only (not rooms).
    pub fn keeps(self, node: &Node) -> bool {
        match self {
            Filter::Contacts => node.kind == NodeKind::Chat,
            Filter::Favorites => node.favorite,
            Filter::Repeaters => node.kind == NodeKind::Repeater,
            Filter::All => true,
        }
    }
}

pub struct Row {
    pub conv: String,
    pub label: String,
    pub detail: String,
    pub unread: usize,
}

pub struct App {
    pub link: Link,
    /// What the radio runs; before a radio is found, what the history's last record says.
    pub firmware: Firmware,
    pub self_pos: Option<Pos>,
    pub battery: Option<Battery>,
    /// My radio's counters (MeshCore v8 and later).
    pub stats: Option<Stats>,
    pub me: Option<MyRadio>,
    /// When the current link came up.
    pub connected_since: Option<std::time::Instant>,
    pub nodes: Vec<Node>,
    /// The names of the radio's channels, by conversation key.
    pub channels: HashMap<String, String>,
    /// Every contact name known, from this radio and earlier ones (history::Names), by prefix.
    pub names: HashMap<String, String>,
    /// The region of each MeshCore channel that has its own, by conversation key (key r in the
    /// Chats tab); the others flood in the radio's default region.
    pub regions: HashMap<String, String>,
    pub msgs: Vec<Msg>,
    pub acked: HashSet<String>,
    /// Times my radio heard a repeater relay each of my channel messages, by tag.
    pub repeats: HashMap<String, u32>,
    /// Last ping of each node, by prefix.
    pub pings: HashMap<String, Ping>,
    /// The last answer each node gave to key i (INFO), t (TRACE) or s (SHARE), by prefix;
    /// the discovery (key d, Device tab) under MY_RADIO.
    pub reports: HashMap<String, (&'static str, Report)>,
    /// When the app last heard each node this session, by key: a repeater or room a flood
    /// packet came through, a person who sent me a direct message or acknowledged mine, a node
    /// that answered a ping. A contacts refresh brings
    /// the radio's older date back: this one wins.
    pub seen: HashMap<String, u32>,
    /// Contacts a favorite change rewrote, by key: the date the radio gave them then, and when
    /// they were last heard before. Until the radio dates them again, the older date shows.
    pub rewritten: HashMap<String, (u32, u32)>,
    /// The last advert my radio took this session: to the whole network or not, and when.
    pub advert: Option<(bool, i64)>,
    /// The conversation names the relays of each channel message (key p in the Chats tab).
    pub show_paths: bool,
    /// The radar sweep turns on the Hacker map (key s).
    pub sweep: bool,
    /// The pairing of a radio (key p in the Device tab), until it fails.
    pub pairing: Option<Pairing>,
    /// The PIN typed while the pairing asks for it.
    pub pin: String,
    /// The console of the Device tab is open: keys go to its command line.
    pub console: bool,
    /// The command being typed.
    pub command: String,
    /// The cursor in `command`, a byte offset.
    pub command_at: usize,
    /// What the console shows: each command ("> " first) and its answer ("OK", "ERR ...").
    pub log: Vec<String>,
    /// How many commands back Up went; 0: the line being typed.
    pub recall: usize,
    /// Console lines scrolled back by PageUp.
    pub log_scroll: usize,
    pub unread: HashMap<String, usize>,
    pub tab: Tab,
    /// Key of the conversation open in the Chats tab.
    pub chat: String,
    /// Index of the selected row in the contact list (rows()).
    pub selected: usize,
    /// Which nodes the contact list shows.
    pub filter: Filter,
    /// The input line of the Chats tab has the keys.
    pub typing: bool,
    pub input: String,
    /// The cursor in `input`, a byte offset.
    pub input_at: usize,
    /// The name typed for a new channel (key n in the Chats tab); None when not adding one.
    pub new_channel: Option<String>,
    /// The conversation to delete once the user says yes (key d in the Chats tab).
    pub delete: Option<String>,
    /// The contact to remove from the radio once the user says yes (key x in the Contacts tab).
    pub remove: Option<Node>,
    /// The region typed for the open channel (key r in the Chats tab); None when not editing.
    pub region_edit: Option<String>,
    /// Conversation rows hidden below the view; 0 shows the latest messages.
    pub scroll: usize,
    pub view: MapView,
    /// Size of the map panel in pixels, as last drawn (config::FIT_PX before the first frame).
    pub map_px: (u32, u32),
    pub notice: Option<String>,
    pub quit: bool,
    /// The terminal only shows ASCII, accented letters and line drawing (the Linux
    /// console): no images, no emoji, no symbols.
    pub ascii: bool,
    /// Once the user zooms, pans or picks a node, the map stops fitting the nodes.
    map_moved: bool,
}

/// A hashtag channel's name: "test" and "#test" are the same channel, "#test", since its key
/// comes from the name with its "#" (radio::convert::hashtag_key), as in the official app.
pub fn hashtag(typed: &str) -> String {
    let name = typed.trim();
    if name.starts_with('#') {
        name.into()
    } else {
        format!("#{name}")
    }
}

fn kind_label(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Chat => "chat",
        NodeKind::Repeater => "repeater",
        NodeKind::Room => "room",
        NodeKind::Sensor => "sensor",
    }
}

impl App {
    pub fn new(device: &str, history: Vec<Record>) -> App {
        let mut app = App {
            link: Link::Searching(device.into()),
            firmware: Firmware::MeshCore,
            self_pos: None,
            battery: None,
            stats: None,
            me: None,
            connected_since: None,
            nodes: vec![],
            channels: HashMap::new(),
            names: HashMap::new(),
            regions: HashMap::new(),
            msgs: vec![],
            acked: HashSet::new(),
            repeats: HashMap::new(),
            pings: HashMap::new(),
            reports: HashMap::new(),
            seen: HashMap::new(),
            rewritten: HashMap::new(),
            advert: None,
            show_paths: false,
            sweep: false,
            pairing: None,
            pin: String::new(),
            console: false,
            command: String::new(),
            command_at: 0,
            log: vec![],
            recall: 0,
            log_scroll: 0,
            unread: HashMap::new(),
            tab: Tab::Chats,
            chat: PUBLIC.into(),
            selected: 0,
            filter: Filter::Contacts,
            typing: false,
            input: String::new(),
            input_at: 0,
            new_channel: None,
            delete: None,
            remove: None,
            region_edit: None,
            scroll: 0,
            view: MapView::default(),
            map_px: FIT_PX,
            notice: None,
            quit: false,
            ascii: false,
            map_moved: false,
        };
        let last_key = history.last().map(|rec| match rec {
            Record::Msg(m) => m.conv.as_str(),
            Record::Ack { tag } | Record::Repeat { tag } => tag.as_str(),
        });
        if last_key.is_some_and(is_meshtastic) {
            app.firmware = Firmware::Meshtastic;
            app.chat = MT_PUBLIC.into();
        }
        for rec in history {
            match rec {
                Record::Msg(m) => app.msgs.push(m),
                Record::Ack { tag } => {
                    app.acked.insert(tag);
                }
                Record::Repeat { tag } => *app.repeats.entry(tag).or_default() += 1,
            }
        }
        app
    }

    /// Conversation key of the public channel of the current firmware.
    pub fn public_conv(&self) -> &'static str {
        match self.firmware {
            Firmware::MeshCore => PUBLIC,
            Firmware::Meshtastic => MT_PUBLIC,
        }
    }

    /// Whether `conv` is a MeshCore channel, the public one included.
    pub fn is_channel(&self, conv: &str) -> bool {
        conv == PUBLIC || conv.starts_with("channel:")
    }

    /// The region a channel floods in, and whether it is the channel's own (else the radio's
    /// default); None for a conversation that is not a MeshCore channel, or no region at all.
    pub fn region_of(&self, conv: &str) -> Option<(&str, bool)> {
        if let Some(own) = self.regions.get(conv) {
            return Some((own, true));
        }
        let default = self.me.as_ref()?.region.as_ref()?.as_deref()?;
        self.is_channel(conv).then_some((default, false))
    }

    /// The contact list: my radio (with the All filter only), then the nodes the filter
    /// keeps, by name.
    pub fn rows(&self) -> Vec<Row> {
        let unread = |conv: &str| self.unread.get(conv).copied().unwrap_or(0);
        let mut rows: Vec<Row> = self
            .me
            .iter()
            .filter(|_| self.filter == Filter::All)
            .map(|me| Row {
                conv: MY_RADIO.into(),
                label: me.name.clone(),
                detail: String::new(),
                unread: 0,
            })
            .collect();
        let mut nodes: Vec<&Node> = self.nodes.iter().filter(|n| self.filter.keeps(n)).collect();
        nodes.sort_by_key(|n| n.name.to_lowercase());
        for n in nodes {
            let detail = match (n.kind, self.self_pos, n.pos) {
                (NodeKind::Chat, Some(a), Some(b)) => format_distance(distance_km(a, b)),
                // Unknown distance: left blank.
                (NodeKind::Chat, _, _) => String::new(),
                (kind, _, _) => kind_label(kind).into(),
            };
            rows.push(Row {
                conv: n.prefix.clone(),
                label: n.name.clone(),
                detail,
                unread: unread(&n.prefix),
            });
        }
        rows
    }

    /// The conversation list: the public channel, then the current firmware's conversations,
    /// latest message first. The open conversation and the radio's channels are listed even
    /// before their first message.
    /// `detail` is the last message.
    pub fn chats(&self) -> Vec<Row> {
        let meshtastic = self.firmware == Firmware::Meshtastic;
        // Last message of each conversation; a map, not a scan per row: the history grows for
        // months.
        let mut last: HashMap<&str, (usize, &Msg)> = HashMap::new();
        for (i, m) in self.msgs.iter().enumerate() {
            if is_meshtastic(&m.conv) == meshtastic {
                last.insert(&m.conv, (i, m));
            }
        }
        let public = self.public_conv();
        let mut convs: Vec<&str> = last.keys().copied().filter(|&c| c != public).collect();
        // Channel names saved for a MeshCore radio stay out of a Meshtastic list.
        let channels = self.channels.keys().filter(|c| is_meshtastic(c) == meshtastic);
        for conv in std::iter::once(&self.chat).chain(channels) {
            if conv != public && !convs.contains(&conv.as_str()) {
                convs.push(conv);
            }
        }
        // Latest arrival first, not latest stamp: a sender whose clock is late must not sink a
        // conversation that just got a message. A conversation without one stays on top; the
        // key breaks ties between those, as HashMap order changes at each call.
        convs.sort_by_key(|c| (std::cmp::Reverse(last.get(c).map_or(usize::MAX, |&(i, _)| i)), *c));
        std::iter::once(public)
            .chain(convs)
            .map(|conv| Row {
                conv: conv.into(),
                label: self.conv_label(conv),
                detail: last.get(conv).map_or_else(String::new, |&(_, m)| {
                    let from = if m.outgoing { "me" } else { &m.from };
                    format!("{from}: {}", m.text)
                }),
                unread: self.unread.get(conv).copied().unwrap_or(0),
            })
            .collect()
    }

    /// Whether the node `conv` was heard in the last ONLINE_SECS (a 0 stamp means never).
    pub fn is_online(&self, conv: &str) -> bool {
        let now = chrono::Utc::now().timestamp();
        self.nodes
            .iter()
            .any(|n| n.prefix == conv && n.heard != 0 && now - i64::from(n.heard) < ONLINE_SECS)
    }

    /// "# Public", "# " and the channel's name, the node's name, or the conversation key when
    /// the node or the channel's name is unknown.
    pub fn conv_label(&self, conv: &str) -> String {
        if conv == self.public_conv() {
            return "# Public".into();
        }
        if let Some(name) = self.channels.get(conv) {
            return format!("# {}", name.trim_start_matches('#'));
        }
        self.nodes
            .iter()
            .find(|n| n.prefix == conv)
            .map(|n| &n.name)
            .or_else(|| self.names.get(conv))
            .map_or_else(|| conv.to_string(), Clone::clone)
    }

    /// The conversation open in the Chats tab.
    pub fn current_conv(&self) -> String {
        self.chat.clone()
    }

    /// The contact selected in the Contacts and Map tabs; empty when the list is.
    pub fn selected_conv(&self) -> String {
        self.rows()
            .into_iter()
            .nth(self.selected)
            .map_or_else(String::new, |r| r.conv)
    }

    pub fn thread(&self) -> Vec<&Msg> {
        self.msgs.iter().filter(|m| m.conv == self.chat).collect()
    }

    /// The index of the repeater or room a path hash names; None when no node or several match,
    /// as in MeshVox. Limit: only saved contacts count; with 1-byte hashes an unsaved relay
    /// can pass for a saved one with the same first byte.
    fn relay(&self, hash: &str) -> Option<usize> {
        let mut relays = self.nodes.iter().enumerate().filter(|(_, n)| {
            matches!(n.kind, NodeKind::Repeater | NodeKind::Room) && n.key.starts_with(hash)
        });
        match (relays.next(), relays.next()) {
            (Some((i, _)), None) => Some(i),
            _ => None,
        }
    }

    /// The name of the relay a path hash stands for, or the hash itself.
    pub fn relay_label(&self, hash: &str) -> String {
        self.relay(hash).map_or_else(|| hash.into(), |i| self.nodes[i].name.clone())
    }

    /// The first relays of the channel messages from `sender`, and how many each took, most
    /// first: they hear that person directly, so they tell roughly where they are. A channel
    /// message only carries its sender's name: two people with the same name count as one.
    pub fn first_relays(&self, sender: &str) -> Vec<(String, usize)> {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for m in self.msgs.iter().filter(|m| !m.outgoing && m.from == sender) {
            if let Some(first) = m.via.as_ref().and_then(|via| via.relays.first()) {
                *counts.entry(self.relay_label(first)).or_default() += 1;
            }
        }
        let mut relays: Vec<(String, usize)> = counts.into_iter().collect();
        relays.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        relays
    }

    /// How far a message I sent went; None for someone else's, or one I cannot follow (a
    /// Meshtastic channel message).
    pub fn status(&self, m: &Msg) -> Option<Delivery> {
        let tag = m.ack.as_ref().filter(|_| m.outgoing)?;
        Some(match self.repeats.get(tag) {
            Some(&n) => Delivery::Repeated(n),
            None if self.acked.contains(tag) => Delivery::Received,
            None => Delivery::Sent,
        })
    }
}
