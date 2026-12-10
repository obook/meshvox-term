//! app/update.rs
//! apply(): the radio's updates (radio::FromRadio) into the application state, keeping the
//! selected contact and the open conversation, and the map fitted to the nodes until the user moves it.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

use super::{App, Tab, MY_RADIO};
use crate::config::FIT_RADIUS_KM;
use crate::geo::{distance_km, Pos};
use crate::history::Record;
use crate::map::MapView;
use crate::radio::{ContactEdit, FromRadio, Link, NodeKind, Pairing, Ping, Report};

impl App {
    pub fn apply(&mut self, update: FromRadio) {
        // Keep the selection on the same contact when rows move.
        let mut keep = self.selected_conv();
        match update {
            FromRadio::Firmware(firmware) => {
                if firmware != self.firmware {
                    // The radio was reflashed: what we knew of it belongs to the other firmware.
                    self.firmware = firmware;
                    self.nodes.clear();
                    self.battery = None;
                    self.stats = None;
                    self.me = None;
                    self.channels.clear();
                    self.pings.clear();
                    self.reports.clear();
                    self.seen.clear();
                    self.rewritten.clear();
                    self.chat = self.public_conv().into();
                    keep = String::new();
                }
            }
            FromRadio::Link(link) => {
                self.connected_since = match link {
                    Link::Connected(_) => self.connected_since.or(Some(std::time::Instant::now())),
                    _ => None,
                };
                self.link = link;
            }
            FromRadio::MyRadio(me) => self.me = Some(me),
            FromRadio::SelfPos(pos) => self.self_pos = pos,
            FromRadio::Battery(b) => self.battery = Some(b),
            FromRadio::Stats(s) => self.stats = Some(s),
            FromRadio::Nodes(mut nodes) => {
                self.names.extend(nodes.iter().map(|n| (n.prefix.clone(), n.name.clone())));
                for n in &mut nodes {
                    match self.rewritten.get(&n.key).copied() {
                        Some((written, before)) if n.heard == written => n.heard = before,
                        Some(_) => {
                            self.rewritten.remove(&n.key);
                        }
                        None => {}
                    }
                    if let Some(&at) = self.seen.get(&n.key) {
                        n.heard = n.heard.max(at);
                    }
                }
                self.nodes = nodes;
            }
            FromRadio::Relayed(hashes) => {
                let at = u32::try_from(chrono::Utc::now().timestamp()).unwrap_or(0);
                for hash in hashes {
                    // Dated only when the hash names a single repeater or room, as in MeshVox.
                    // Limit: only saved contacts count; with 1-byte hashes an unsaved relay can
                    // date a saved one with the same first byte.
                    let mut relays = self.nodes.iter().enumerate().filter(|(_, n)| {
                        matches!(n.kind, NodeKind::Repeater | NodeKind::Room) && n.key.starts_with(&hash)
                    });
                    if let (Some((i, _)), None) = (relays.next(), relays.next()) {
                        self.heard(i, at);
                    }
                }
            }
            FromRadio::Favorited { key, favorite, written, before } => {
                // Shown on the card, not in a notice: the Hacker look prints notices as errors.
                if let Some(n) = self.nodes.iter_mut().find(|n| n.key == key) {
                    n.favorite = favorite;
                }
                if written != 0 {
                    self.rewritten.insert(key, (written, before));
                }
            }
            FromRadio::Channels(names) => self.channels = names,
            FromRadio::Record(Record::Ack { tag }) => {
                // The receipt of a direct message proves its recipient heard me just now, as
                // in MeshVox.
                let to = self.msgs.iter().rev().find(|m| m.outgoing && m.ack.as_deref() == Some(tag.as_str()));
                if let Some(i) = to.and_then(|m| self.nodes.iter().position(|n| n.prefix == m.conv)) {
                    self.heard(i, u32::try_from(chrono::Utc::now().timestamp()).unwrap_or(0));
                }
                self.acked.insert(tag);
            }
            FromRadio::Record(Record::Repeat { tag }) => *self.repeats.entry(tag).or_default() += 1,
            FromRadio::Record(Record::Msg(msg)) => {
                // A direct message proves its sender was heard when it sent it, as in MeshVox.
                if let Some(i) = self.nodes.iter().position(|n| !msg.outgoing && n.prefix == msg.conv) {
                    self.heard(i, u32::try_from(msg.ts).unwrap_or(0));
                }
                let on_screen = self.tab == Tab::Chats && msg.conv == self.chat;
                if !msg.outgoing && !on_screen {
                    *self.unread.entry(msg.conv.clone()).or_default() += 1;
                }
                self.msgs.push(msg);
            }
            FromRadio::Deleted(conv) => {
                self.msgs.retain(|m| m.conv != conv);
                self.unread.remove(&conv);
                // The slot may take another channel: it must not inherit this one's region.
                self.regions.remove(&conv);
                if self.chat == conv {
                    self.chat = self.public_conv().into();
                    self.scroll = 0;
                }
            }
            FromRadio::Pong { prefix, ping } => {
                // An answer proves the node heard me just now, as in MeshVox: the firmware only
                // dates a contact on an advert or a message.
                if matches!(ping, Ping::Pong { .. } | Ping::Trace { .. }) {
                    if let Some(i) = self.nodes.iter().position(|n| n.prefix == prefix) {
                        self.heard(i, u32::try_from(chrono::Utc::now().timestamp()).unwrap_or(0));
                    }
                }
                self.pings.insert(prefix, ping);
            }
            FromRadio::Report { prefix, title, report } => {
                self.reports.insert(prefix, (title, report));
            }
            FromRadio::Nearby(report) => {
                self.reports.insert(MY_RADIO.into(), ("NEARBY", report));
            }
            FromRadio::Edited { prefix, edit: ContactEdit::Share } => {
                let at = chrono::Local::now().format("%H:%M").to_string();
                let lines = vec![("SENT".to_string(), format!("TO NEIGHBOURS {at}"))];
                self.reports.insert(prefix, ("SHARE", Report::Lines(lines)));
            }
            // The contact list that follows shows the change.
            FromRadio::Edited { .. } => {}
            FromRadio::Pairing(Pairing::Failed(error)) => {
                self.pairing = None;
                self.notice = Some(format!("Pairing failed: {error}"));
            }
            FromRadio::Pairing(state) => {
                if let Pairing::Pin(_) = state {
                    // The PIN is typed in the Device tab, whatever was open.
                    self.pin.clear();
                    self.typing = false;
                    self.console = false;
                    self.new_channel = None;
                    self.delete = None;
                    self.region_edit = None;
                    self.tab = Tab::Device;
                }
                self.pairing = Some(state);
            }
            FromRadio::Advert { flood, error: None } => {
                self.advert = Some((flood, chrono::Utc::now().timestamp()));
                self.say(if flood { "OK   advert sent to all" } else { "OK   advert sent to neighbours" });
            }
            FromRadio::Advert {
                error: Some(error), ..
            } => self.say(format!("ERR  Advert failed: {error}")),
            FromRadio::RebootFailed(error) => self.say(format!("ERR  Reboot failed: {error}")),
            FromRadio::Notice(text) => self.notice = Some(text),
            FromRadio::Done(None) => self.say("OK"),
            FromRadio::Done(Some(error)) => self.say(format!("ERR  {error}")),
            FromRadio::SendFailed {
                conv: failed,
                text,
                error,
            } => {
                if self.input.is_empty() {
                    // Back to the conversation it was meant for, so Enter cannot send it elsewhere.
                    self.input_at = text.len();
                    self.input = text;
                    self.chat = failed;
                    self.notice = Some(format!("Send failed: {error}"));
                } else {
                    let label = self.conv_label(&failed);
                    self.notice = Some(format!("Send to {label} failed: {error} - text: {text}"));
                }
            }
        }
        self.selected = self.rows().iter().position(|r| r.conv == keep).unwrap_or(0);
        if !self.map_moved {
            if let Some(view) = self.nearby_view() {
                self.view = view;
            }
        }
    }

    /// The view on my radio and the nodes within FIT_RADIUS_KM of it (every located node
    /// when my position is unknown), fitted to the map's real size; None without positions.
    pub(super) fn nearby_view(&self) -> Option<MapView> {
        let near = |pos: &Pos| {
            self.self_pos
                .is_none_or(|me| distance_km(me, *pos) <= FIT_RADIUS_KM)
        };
        let points: Vec<Pos> = self
            .nodes
            .iter()
            .filter_map(|node| node.pos)
            .filter(near)
            .chain(self.self_pos)
            .collect();
        if points.is_empty() {
            return None;
        }
        Some(MapView::fit(&points, self.map_px.0, self.map_px.1))
    }

    /// The map panel's size in pixels, measured by the last drawing: the view is fitted to
    /// it until the user moves the map.
    pub fn set_map_px(&mut self, px: (u32, u32)) {
        if px == self.map_px {
            return;
        }
        self.map_px = px;
        if !self.map_moved {
            if let Some(view) = self.nearby_view() {
                self.view = view;
            }
        }
    }

    /// The app heard node `i` at `at`: its date only moves forward, and a contacts refresh,
    /// which brings the radio's older date back, keeps it (see `seen`).
    fn heard(&mut self, i: usize, at: u32) {
        let n = &mut self.nodes[i];
        n.heard = n.heard.max(at);
        let seen = self.seen.entry(n.key.clone()).or_default();
        *seen = (*seen).max(at);
    }
}
