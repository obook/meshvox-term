//! app/keys.rs
//! Keyboard handling: tabs, selection, map moves, scrolling, sending, pinging, adverts and
//! pairing. key()
//! returns the radio command (radio::ToRadio) a key asks for, if any.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::settings::region_name;
use super::{hashtag, kind_label, App, Filter, Ping, Tab, MY_RADIO};
use crate::config::{MAX_TEXT_BYTES, SCROLL_STEP};
use crate::map::MapView;
use crate::radio::{ContactEdit, Firmware, Link, Node, NodeKind, Pairing, Report, ToRadio};

impl App {
    /// Handle one key press; returns the radio command it asks for, if any.
    pub fn key(&mut self, key: KeyEvent) -> Option<ToRadio> {
        self.notice = None;
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            self.quit |= key.code == KeyCode::Char('c');
            return None;
        }
        if let Some(Pairing::Pin(_)) = self.pairing {
            return self.pin_key(key.code);
        }
        if self.console {
            return self.console_key(key.code);
        }
        if self.new_channel.is_some() {
            return self.channel_key(key.code);
        }
        if self.region_edit.is_some() {
            self.region_key(key.code);
            return None;
        }
        if let Some(conv) = self.delete.take() {
            return self.confirm_delete(conv, key.code);
        }
        if let Some(node) = self.remove.take() {
            // y removes it; any other key keeps it.
            let yes = matches!(key.code, KeyCode::Char('y' | 'Y'));
            return yes.then_some(ToRadio::EditContact(node, ContactEdit::Remove));
        }
        if self.typing {
            return self.type_key(key.code);
        }
        match (self.tab, key.code) {
            (_, KeyCode::Char('q')) => self.quit = true,
            (_, KeyCode::Char(c @ '1'..='4')) => {
                self.open_tab(Tab::ALL[usize::from(c as u8 - b'1')])
            }
            (Tab::Chats, KeyCode::Up) => self.move_chat(-1),
            (Tab::Chats, KeyCode::Down) => self.move_chat(1),
            (Tab::Chats, KeyCode::Enter | KeyCode::Tab) => self.typing = true,
            (Tab::Chats, KeyCode::PageUp | KeyCode::PageDown) => self.scroll_thread(key.code),
            (Tab::Chats, KeyCode::Char('n')) => self.start_channel(),
            (Tab::Chats, KeyCode::Char('d') | KeyCode::Delete) => self.ask_delete(),
            (Tab::Chats, KeyCode::Char('r')) => self.start_region(),
            (Tab::Chats, KeyCode::Char('p')) => self.show_paths = !self.show_paths,
            (Tab::Contacts, KeyCode::Up) => self.select(self.selected.saturating_sub(1)),
            (Tab::Contacts, KeyCode::Down) => self.select(self.selected + 1),
            (Tab::Contacts, KeyCode::Enter) => self.write_to_selected(),
            (Tab::Contacts, KeyCode::Left) => self.move_filter(-1),
            (Tab::Contacts, KeyCode::Right) => self.move_filter(1),
            (Tab::Contacts | Tab::Map, KeyCode::Char('p')) => return self.ping(),
            (Tab::Contacts | Tab::Map, KeyCode::Char('r')) => return self.refresh(),
            (Tab::Contacts | Tab::Map, KeyCode::Char('f')) => return self.favorite(),
            (Tab::Contacts | Tab::Map, KeyCode::Char('i')) => return self.info(),
            (Tab::Contacts | Tab::Map, KeyCode::Char('t')) => return self.trace(),
            (Tab::Contacts, KeyCode::Char('c')) => return self.edit_contact(ContactEdit::ResetPath),
            (Tab::Contacts, KeyCode::Char('s')) => return self.edit_contact(ContactEdit::Share),
            (Tab::Contacts, KeyCode::Char('x')) => self.remove = self.meshcore_node("Remove"),
            (Tab::Map, KeyCode::Char('[')) => self.select(self.selected.saturating_sub(1)),
            (Tab::Map, KeyCode::Char(']')) => self.select(self.selected + 1),
            (Tab::Map, KeyCode::Char('+' | '=')) => self.move_map(MapView::zoom_in),
            (Tab::Map, KeyCode::Char('-')) => self.move_map(MapView::zoom_out),
            (Tab::Map, KeyCode::Left) => self.move_map(|v| v.pan(-1, 0)),
            (Tab::Map, KeyCode::Right) => self.move_map(|v| v.pan(1, 0)),
            (Tab::Map, KeyCode::Up) => self.move_map(|v| v.pan(0, 1)),
            (Tab::Map, KeyCode::Down) => self.move_map(|v| v.pan(0, -1)),
            (Tab::Map, KeyCode::Char('s')) => self.sweep = !self.sweep,
            (Tab::Device, KeyCode::Char('a')) => return self.advert(false),
            (Tab::Device, KeyCode::Char('f')) => return self.advert(true),
            (Tab::Device, KeyCode::Char('d')) => return self.discover(),
            (Tab::Device, KeyCode::Char('p')) => return self.pair(),
            (Tab::Device, KeyCode::Char('r')) => return self.reboot(),
            (Tab::Device, KeyCode::Char(':')) => self.console = true,
            _ => {}
        }
        None
    }

    /// A key while the input line of the Chats tab has the keys.
    fn type_key(&mut self, code: KeyCode) -> Option<ToRadio> {
        if edit(&mut self.input, &mut self.input_at, code, MAX_TEXT_BYTES) {
            return None;
        }
        match code {
            KeyCode::Enter => return self.send(),
            KeyCode::Esc | KeyCode::Tab => self.typing = false,
            KeyCode::PageUp | KeyCode::PageDown => self.scroll_thread(code),
            _ => {}
        }
        None
    }

    /// Key n: the panel that asks for a channel name.
    fn start_channel(&mut self) {
        if self.firmware == Firmware::MeshCore {
            self.new_channel = Some(String::new());
        } else {
            self.notice = Some("Channels are MeshCore only".into());
        }
    }

    /// A key while the new channel panel is open.
    fn channel_key(&mut self, code: KeyCode) -> Option<ToRadio> {
        let name = self.new_channel.as_mut()?;
        match code {
            // The radio keeps 31 bytes of a name, "#" included.
            KeyCode::Char(c) if hashtag(&format!("{name}{c}")).len() <= 31 => name.push(c),
            KeyCode::Backspace => {
                name.pop();
            }
            KeyCode::Esc => self.new_channel = None,
            KeyCode::Enter => return self.add_channel(),
            _ => {}
        }
        None
    }

    fn add_channel(&mut self) -> Option<ToRadio> {
        let name = hashtag(self.new_channel.as_deref()?);
        if name == "#" {
            return None; // nothing typed yet
        }
        self.new_channel = None;
        if !matches!(self.link, Link::Connected(_)) {
            self.notice = Some("Not connected, channel not added".into());
            return None;
        }
        if self.channels.values().any(|n| *n == name) {
            self.notice = Some(format!("{name} is already on the radio"));
            return None;
        }
        Some(ToRadio::AddChannel(name))
    }

    /// Key r: the panel that sets the region of the open MeshCore channel. An app setting, as
    /// in MeshVox: it works offline and goes to the radio with each message.
    fn start_region(&mut self) {
        let conv = &self.chat;
        self.notice = if self.firmware != Firmware::MeshCore {
            Some("Regions are MeshCore only".into())
        } else if !self.is_channel(conv) {
            Some("A region applies to channels only".into())
        } else if self.me.as_ref().is_some_and(|me| me.region.is_none()) {
            // The firmware answered no default region: it has no region commands.
            Some("This firmware has no regions".into())
        } else {
            self.region_edit = Some(self.regions.get(conv).cloned().unwrap_or_default());
            return;
        };
    }

    /// A key while the region panel is open: Enter keeps the name, empty for the default.
    fn region_key(&mut self, code: KeyCode) {
        let Some(name) = self.region_edit.as_mut() else { return };
        match code {
            KeyCode::Char(c) if name.len() < 30 => name.push(c),
            KeyCode::Backspace => {
                name.pop();
            }
            KeyCode::Esc => self.region_edit = None,
            KeyCode::Enter => match region_name(name) {
                Ok(region) => {
                    self.region_edit = None;
                    match region {
                        Some(region) => self.regions.insert(self.chat.clone(), region),
                        None => self.regions.remove(&self.chat),
                    };
                }
                // The panel stays open on an invalid name, as in MeshVox.
                Err(e) => self.notice = Some(e),
            },
            _ => {}
        }
    }

    /// Key d: ask before deleting the open conversation.
    fn ask_delete(&mut self) {
        if self.chat == self.public_conv() {
            self.notice = Some("The public channel cannot be deleted".into());
        } else {
            self.delete = Some(self.chat.clone());
        }
    }

    /// y deletes `conv`; any other key keeps it.
    fn confirm_delete(&mut self, conv: String, code: KeyCode) -> Option<ToRadio> {
        if !matches!(code, KeyCode::Char('y' | 'Y')) {
            return None;
        }
        // The radio task erases it, as it writes the history: no message comes in meanwhile.
        if !matches!(self.link, Link::Connected(_)) {
            self.notice = Some("Not connected, conversation not deleted".into());
            return None;
        }
        Some(ToRadio::Delete(conv))
    }

    /// A key while the pairing waits for the PIN the radio shows (6 digits at most).
    fn pin_key(&mut self, code: KeyCode) -> Option<ToRadio> {
        match code {
            KeyCode::Char(c @ '0'..='9') if self.pin.len() < 6 => self.pin.push(c),
            KeyCode::Backspace => {
                self.pin.pop();
            }
            KeyCode::Enter if !self.pin.is_empty() => {
                self.pairing = Some(Pairing::Running);
                return Some(ToRadio::Pin(std::mem::take(&mut self.pin).parse().ok()));
            }
            KeyCode::Esc => {
                self.pairing = Some(Pairing::Running);
                self.pin.clear();
                return Some(ToRadio::Pin(None));
            }
            _ => {}
        }
        None
    }

    /// Pair the radio again: its old bond is removed, then BlueZ asks for its PIN.
    pub(super) fn pair(&mut self) -> Option<ToRadio> {
        if matches!(self.pairing, Some(Pairing::Running)) {
            self.notice = Some("Pairing already running".into());
            return None;
        }
        self.pairing = Some(Pairing::Running);
        Some(ToRadio::Pair)
    }

    fn open_tab(&mut self, tab: Tab) {
        self.tab = tab;
        if tab == Tab::Chats {
            self.unread.remove(&self.chat);
        }
    }

    /// Bound assumes a message takes at most 5 rows (a header, then 120 bytes on 40+ columns);
    /// the drawing clamps the real offset anyway.
    fn scroll_thread(&mut self, code: KeyCode) {
        self.scroll = if code == KeyCode::PageUp {
            (self.scroll + SCROLL_STEP).min(self.thread().len() * 5)
        } else {
            self.scroll.saturating_sub(SCROLL_STEP)
        };
    }

    /// Open the conversation `step` rows above or below the open one.
    fn move_chat(&mut self, step: isize) {
        let chats = self.chats();
        let here = chats.iter().position(|r| r.conv == self.chat).unwrap_or(0);
        let there = here.saturating_add_signed(step).min(chats.len() - 1);
        self.open_chat(chats[there].conv.clone());
    }

    /// The filter `step` places left or right of the current one; the selection stays on
    /// its node when the new filter keeps it.
    fn move_filter(&mut self, step: isize) {
        let here = Filter::ALL.iter().position(|&f| f == self.filter).unwrap_or(0);
        let there = here.saturating_add_signed(step).min(Filter::ALL.len() - 1);
        let keep = self.selected_conv();
        self.filter = Filter::ALL[there];
        self.selected = self.rows().iter().position(|r| r.conv == keep).unwrap_or(0);
    }

    fn open_chat(&mut self, conv: String) {
        self.unread.remove(&conv);
        self.chat = conv;
        self.scroll = 0;
    }

    /// Enter on a contact: its conversation, ready to type; my radio opens the Device tab.
    fn write_to_selected(&mut self) {
        let conv = self.selected_conv();
        if conv.is_empty() {
            return;
        }
        if conv == MY_RADIO {
            self.tab = Tab::Device;
            return;
        }
        if let Some(refused) = self.refuses_messages(&conv) {
            self.notice = Some(refused);
            return;
        }
        self.open_chat(conv);
        self.tab = Tab::Chats;
        self.typing = true;
    }

    fn move_map(&mut self, change: impl FnOnce(&mut MapView)) {
        change(&mut self.view);
        self.map_moved = true;
    }

    fn select(&mut self, index: usize) {
        let count = self.rows().len();
        if count == 0 {
            return;
        }
        self.selected = index.min(count - 1);
        let conv = self.selected_conv();
        if conv == MY_RADIO {
            // My radio with its neighbours: centering on it alone could leave them all off-screen.
            if let Some(view) = self.nearby_view() {
                self.move_map(|v| *v = view);
            }
            return;
        }
        let pos = self
            .nodes
            .iter()
            .find(|n| n.prefix == conv)
            .and_then(|n| n.pos);
        if let Some(pos) = pos {
            self.move_map(|v| v.center_on(pos));
        }
    }

    /// Status request to the selected repeater or room.
    fn ping(&mut self) -> Option<ToRadio> {
        if !matches!(self.link, Link::Connected(_)) {
            self.notice = Some("Not connected, ping not sent".into());
            return None;
        }
        let conv = self.selected_conv();
        if self.is_mine(&conv) {
            self.notice = Some("That is your own radio".into());
            return None;
        }
        // MeshCore asks repeaters and rooms for their status, and a companion or sensor for a
        // path discovery; Meshtastic traces the route to any node.
        let Some(node) = self.nodes.iter().find(|n| n.prefix == conv) else {
            self.notice = Some("PING: not in the radio's contacts".into());
            return None;
        };
        let cmd = ToRadio::Ping {
            key: node.key.clone(),
            prefix: node.prefix.clone(),
            companion: !matches!(node.kind, NodeKind::Repeater | NodeKind::Room),
        };
        self.pings.insert(conv, Ping::Waiting);
        Some(cmd)
    }

    /// Advert of my radio, to the neighbours only or to the whole network (flood).
    pub(super) fn advert(&mut self, flood: bool) -> Option<ToRadio> {
        if !matches!(self.link, Link::Connected(_)) {
            self.say("ERR  Not connected, advert not sent");
            return None;
        }
        if self.firmware != Firmware::MeshCore {
            self.say("ERR  Adverts are MeshCore only");
            return None;
        }
        Some(ToRadio::Advert { flood })
    }

    /// Set or clear the favorite mark of the selected node, on the radio (MeshCore).
    fn favorite(&mut self) -> Option<ToRadio> {
        if !matches!(self.link, Link::Connected(_)) {
            self.notice = Some("Not connected, favorite not changed".into());
            return None;
        }
        if self.firmware != Firmware::MeshCore {
            self.notice = Some("Favorites are set on MeshCore only".into());
            return None;
        }
        let conv = self.selected_conv();
        if self.is_mine(&conv) {
            self.notice = Some("That is your own radio".into());
            return None;
        }
        let key = self.nodes.iter().find(|n| n.prefix == conv)?.key.clone();
        Some(ToRadio::Favorite { key })
    }

    /// The selected node, for a MeshCore request named `what`; None, with a notice saying
    /// why, when there is none to ask.
    fn meshcore_node(&mut self, what: &str) -> Option<Node> {
        let conv = self.selected_conv();
        let why = if !matches!(self.link, Link::Connected(_)) {
            "not connected"
        } else if self.firmware != Firmware::MeshCore {
            "MeshCore only"
        } else if self.is_mine(&conv) {
            "that is your own radio"
        } else {
            match self.nodes.iter().find(|n| n.prefix == conv) {
                Some(node) => return Some(node.clone()),
                None => "not in the radio's contacts",
            }
        };
        self.notice = Some(format!("{what}: {why}"));
        None
    }

    /// Key i: owner, regions, clock, telemetry and neighbours of a repeater or room.
    fn info(&mut self) -> Option<ToRadio> {
        let node = self.meshcore_node("Info")?;
        if !matches!(node.kind, NodeKind::Repeater | NodeKind::Room) {
            self.notice = Some("Info: repeaters and rooms only".into());
            return None;
        }
        self.reports.insert(node.prefix.clone(), ("INFO", Report::Waiting));
        Some(ToRadio::Info(node))
    }

    /// Key t: the route to a repeater and back, hop by hop. It follows a known route only.
    fn trace(&mut self) -> Option<ToRadio> {
        let node = self.meshcore_node("Trace")?;
        let why = if node.kind != NodeKind::Repeater {
            "repeaters only"
        } else if node.path_len == -1 {
            "no route known yet"
        } else {
            self.reports.insert(node.prefix.clone(), ("TRACE", Report::Waiting));
            return Some(ToRadio::Trace(node));
        };
        self.notice = Some(format!("Trace: {why}"));
        None
    }

    /// Keys c and s: forget the selected contact's route, or send it to my neighbours.
    fn edit_contact(&mut self, edit: ContactEdit) -> Option<ToRadio> {
        let what = if edit == ContactEdit::Share { "Share" } else { "Route reset" };
        Some(ToRadio::EditContact(self.meshcore_node(what)?, edit))
    }

    /// Key d in the Device tab: ask the repeaters and sensors in range to answer.
    fn discover(&mut self) -> Option<ToRadio> {
        if !matches!(self.link, Link::Connected(_)) || self.firmware != Firmware::MeshCore {
            self.notice = Some("Discovery: needs a connected MeshCore radio".into());
            return None;
        }
        self.reports.insert(MY_RADIO.into(), ("NEARBY", Report::Waiting));
        Some(ToRadio::Discover)
    }

    /// Read the contact list from the radio again, without waiting for the next advert.
    fn refresh(&mut self) -> Option<ToRadio> {
        if !matches!(self.link, Link::Connected(_)) {
            self.notice = Some("Not connected, contacts not refreshed".into());
            return None;
        }
        self.notice = Some("Refreshing contacts".into());
        Some(ToRadio::Refresh)
    }

    pub(super) fn reboot(&mut self) -> Option<ToRadio> {
        if !matches!(self.link, Link::Connected(_)) {
            self.say("ERR  Not connected, radio not rebooted");
            return None;
        }
        if self.firmware != Firmware::MeshCore {
            self.say("ERR  Reboot is MeshCore only");
            return None;
        }
        self.say("Rebooting the radio; the link comes back on its own");
        Some(ToRadio::Reboot)
    }

    /// My own radio, by its row or by its id (an old conversation can carry it).
    fn is_mine(&self, conv: &str) -> bool {
        conv == MY_RADIO || self.me.as_ref().is_some_and(|me| me.prefix == conv)
    }

    /// Why `conv` cannot get a message, if it cannot.
    fn refuses_messages(&self, conv: &str) -> Option<String> {
        if self.is_mine(conv) {
            return Some("That is your own radio".into());
        }
        if conv.starts_with("mt:channel:") {
            return Some("Messages to Meshtastic private channels are not supported".into());
        }
        // Meshtastic routers take direct messages; MeshCore repeaters and rooms do not.
        self.nodes
            .iter()
            .find(|n| {
                n.prefix == conv && n.kind != NodeKind::Chat && self.firmware == Firmware::MeshCore
            })
            .map(|n| format!("Messages to a {} are not supported", kind_label(n.kind)))
    }

    fn send(&mut self) -> Option<ToRadio> {
        if self.input.is_empty() {
            return None;
        }
        if !matches!(self.link, Link::Connected(_)) {
            self.notice = Some("Not connected, message not sent".into());
            return None;
        }
        let conv = self.current_conv();
        if let Some(refused) = self.refuses_messages(&conv) {
            self.notice = Some(refused);
            return None;
        }
        let text = std::mem::take(&mut self.input);
        self.input_at = 0;
        self.scroll = 0;
        // A MeshCore channel's key is "channel:<index>" (radio::convert::channel_conv).
        let channel = conv.strip_prefix("channel:").and_then(|n| n.parse().ok());
        let region = self.regions.get(&conv).cloned();
        Some(match channel {
            _ if conv == self.public_conv() => ToRadio::SendChannel { channel: 0, text, region },
            Some(channel) => ToRadio::SendChannel { channel, text, region },
            None => ToRadio::SendDirect { prefix: conv, text },
        })
    }
}

/// A key on an edit line `text` whose cursor is `at` (a byte offset): type a character,
/// Backspace, Delete, Left, Right, Home, End. false: not an editing key.
pub(super) fn edit(text: &mut String, at: &mut usize, code: KeyCode, max_bytes: usize) -> bool {
    if !text.is_char_boundary(*at) {
        *at = text.len();
    }
    let before = text[..*at].chars().next_back().map_or(0, char::len_utf8);
    let after = text[*at..].chars().next().map_or(0, char::len_utf8);
    match code {
        KeyCode::Char(c) if text.len() + c.len_utf8() <= max_bytes => {
            text.insert(*at, c);
            *at += c.len_utf8();
        }
        KeyCode::Char(_) => {} // line full
        KeyCode::Backspace if before > 0 => {
            *at -= before;
            text.remove(*at);
        }
        KeyCode::Delete if after > 0 => {
            text.remove(*at);
        }
        KeyCode::Left => *at -= before,
        KeyCode::Right => *at += after,
        KeyCode::Home => *at = 0,
        KeyCode::End => *at = text.len(),
        KeyCode::Backspace | KeyCode::Delete => {}
        _ => return false,
    }
    true
}
