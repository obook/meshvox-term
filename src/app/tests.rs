//! app/tests.rs
//! Tests of the application state and of the keys.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

use super::*;
use crate::config::{MAX_TEXT_BYTES, SCROLL_STEP};
use crate::map::FOCUS_ZOOM;
use crate::history::{Via, MT_PUBLIC};
use crate::radio::{Firmware, FromRadio, ToRadio};
use super::Filter;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const ALICE: &str = "a4cb8fcbd941";

fn node(prefix: &str, name: &str, kind: NodeKind, pos: Option<Pos>) -> Node {
    Node {
        prefix: prefix.into(),
        name: name.into(),
        kind,
        pos,
        key: format!("{prefix}-key"),
        ..Default::default()
    }
}

fn incoming(conv: &str, text: &str) -> Record {
    Record::Msg(Msg {
        ts: 0,
        conv: conv.into(),
        from: "x".into(),
        text: text.into(),
        outgoing: false,
        ack: None, via: None,
    })
}

fn press(app: &mut App, code: KeyCode) -> Option<ToRadio> {
    app.key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

/// Connected app with Alice and a room, focus on the input, public channel open, every
/// node listed (All filter).
fn connected() -> App {
    let mut app = App::new("MeshCore-bbok", vec![]);
    app.apply(FromRadio::Link(Link::Connected("MeshCore-bbok".into())));
    app.apply(FromRadio::Nodes(vec![
        node(ALICE, "Alice", NodeKind::Chat, None),
        node("0102030405aa", "Salon", NodeKind::Room, None),
    ]));
    app.typing = true;
    app.filter = Filter::All;
    app
}

#[test]
fn the_contact_list_starts_on_the_people() {
    let mut app = App::new("x", vec![]);
    assert_eq!(app.filter, Filter::Contacts);
    app.apply(FromRadio::MyRadio(my_radio()));
    app.apply(FromRadio::Nodes(vec![
        node("01", "Relay", NodeKind::Repeater, None),
        node("02", "Alice", NodeKind::Chat, None),
    ]));
    assert_eq!(labels(&app), ["Alice"]);
}

fn labels(app: &App) -> Vec<String> {
    app.rows().into_iter().map(|r| r.label).collect()
}

fn chat_labels(app: &App) -> Vec<String> {
    app.chats().into_iter().map(|r| r.label).collect()
}

fn incoming_at(conv: &str, text: &str, ts: i64) -> Record {
    let Record::Msg(msg) = incoming(conv, text) else {
        unreachable!()
    };
    Record::Msg(Msg { ts, ..msg })
}

#[test]
fn contacts_are_sorted_by_name() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::Nodes(vec![
        node("01", "bob", NodeKind::Chat, None),
        node("02", "Alice", NodeKind::Chat, None),
    ]));
    assert_eq!(labels(&app), ["Alice", "bob"]);
}

#[test]
fn a_channel_shows_its_name_from_the_radio() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::Record(incoming("channel:1", "yo")));
    app.apply(FromRadio::Record(incoming("channel:2", "yo")));
    app.apply(FromRadio::Channels(HashMap::from([("channel:1".into(), "#bordeaux".into())])));
    // The latest arrival first; channel 2 has no name yet.
    assert_eq!(chat_labels(&app), ["# Public", "channel:2", "# bordeaux"]);
}

#[test]
fn a_channel_on_the_radio_is_listed_before_its_first_message() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::Channels(HashMap::from([("channel:3".into(), "#test".into())])));
    assert_eq!(chat_labels(&app), ["# Public", "# test"]);
    // Another radio: its channels are not this one's.
    app.apply(FromRadio::Firmware(Firmware::Meshtastic));
    assert_eq!(chat_labels(&app), ["# Public"]);
}

#[test]
fn saved_names_show_until_the_radio_answers() {
    let mut app = App::new("x", vec![]);
    app.names.insert(ALICE.into(), "Alice".into());
    app.channels.insert("channel:1".into(), "#test".into());
    app.apply(FromRadio::Record(incoming(ALICE, "hi")));
    assert_eq!(chat_labels(&app), ["# Public", "# test", "Alice"]);
    // The radio's list wins, and its names are kept for the next start.
    app.apply(FromRadio::Nodes(vec![node(ALICE, "Alice2", NodeKind::Chat, None)]));
    assert_eq!(chat_labels(&app)[2], "Alice2");
    assert_eq!(app.names[ALICE], "Alice2");
    // MeshCore channel names stay out of a Meshtastic list.
    app.firmware = Firmware::Meshtastic;
    app.chat = MT_PUBLIC.into();
    assert_eq!(chat_labels(&app), ["# Public"]);
}

#[test]
fn key_n_joins_a_hashtag_channel_with_or_without_its_hash() {
    let mut app = connected();
    app.typing = false;
    app.channels.insert("channel:1".into(), "#bordeaux".into());
    for (typed, sent) in [("test", "#test"), ("#Test ", "#Test")] {
        press(&mut app, KeyCode::Char('n'));
        type_text(&mut app, typed);
        assert_eq!(press(&mut app, KeyCode::Enter), Some(ToRadio::AddChannel(sent.into())));
        assert_eq!(app.new_channel, None);
    }
    // Enter on an empty name keeps the panel; the keys go to it, not to the tabs.
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(press(&mut app, KeyCode::Enter), None);
    press(&mut app, KeyCode::Char('4'));
    assert_eq!((app.tab, app.new_channel.as_deref()), (Tab::Chats, Some("4")));
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.new_channel, None);
    // 31 bytes at most, "#" included.
    press(&mut app, KeyCode::Char('n'));
    type_text(&mut app, &"a".repeat(40));
    assert_eq!(app.new_channel.as_deref().map(str::len), Some(30));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('n'));
    type_text(&mut app, "bordeaux");
    assert_eq!(press(&mut app, KeyCode::Enter), None);
    assert_eq!(app.notice.as_deref(), Some("#bordeaux is already on the radio"));
    app.apply(FromRadio::Link(Link::Lost("x".into())));
    press(&mut app, KeyCode::Char('n'));
    type_text(&mut app, "test");
    assert_eq!(press(&mut app, KeyCode::Enter), None);
    assert_eq!(app.notice.as_deref(), Some("Not connected, channel not added"));
}

#[test]
fn key_d_deletes_the_open_conversation_after_a_yes() {
    let mut app = connected();
    app.typing = false;
    press(&mut app, KeyCode::Char('d'));
    assert_eq!(app.delete, None);
    assert_eq!(app.notice.as_deref(), Some("The public channel cannot be deleted"));
    app.apply(FromRadio::Record(incoming(ALICE, "hi")));
    app.chat = ALICE.into();
    press(&mut app, KeyCode::Char('d'));
    assert_eq!(app.delete.as_deref(), Some(ALICE));
    // Any other key keeps it, and does nothing else.
    assert_eq!(press(&mut app, KeyCode::Char('q')), None);
    assert!(app.delete.is_none() && !app.quit);
    press(&mut app, KeyCode::Delete);
    assert_eq!(press(&mut app, KeyCode::Char('y')), Some(ToRadio::Delete(ALICE.into())));
    app.apply(FromRadio::Deleted(ALICE.into()));
    assert_eq!(app.chat, PUBLIC);
    assert_eq!(chat_labels(&app), ["# Public"]);
}

#[test]
fn chats_list_public_then_latest_first_with_the_last_message() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::Nodes(vec![node(ALICE, "Alice", NodeKind::Chat, None)]));
    app.apply(FromRadio::Record(incoming_at("0102030405aa", "old", 10)));
    app.apply(FromRadio::Record(incoming_at(ALICE, "new", 20)));
    assert_eq!(chat_labels(&app), ["# Public", "Alice", "0102030405aa"]);
    assert_eq!(app.chats()[1].detail, "x: new");
}

#[test]
fn unknown_sender_gets_a_chat() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::Record(incoming(ALICE, "hi")));
    assert_eq!(chat_labels(&app), ["# Public", ALICE]);
    assert_eq!(labels(&app), Vec::<String>::new());
}

#[test]
fn history_is_loaded() {
    let app = App::new(
        "x",
        vec![
            incoming(PUBLIC, "old"),
            Record::Ack {
                tag: "01020304".into(),
            },
        ],
    );
    assert_eq!(app.thread().len(), 1);
    assert!(app.acked.contains("01020304"));
}

#[test]
fn distance_or_dash() {
    let mut app = App::new("x", vec![]);
    app.filter = Filter::All;
    app.apply(FromRadio::Nodes(vec![
        node(
            "01",
            "Alice",
            NodeKind::Chat,
            Some(Pos {
                lat: 44.8207,
                lon: -0.6,
            }),
        ),
        node(
            "02",
            "Relay",
            NodeKind::Repeater,
            Some(Pos {
                lat: 45.0,
                lon: -0.6,
            }),
        ),
    ]));
    assert_eq!(app.rows()[0].detail, "", "no distance without my position");
    app.apply(FromRadio::SelfPos(Some(Pos {
        lat: 44.8,
        lon: -0.6,
    })));
    assert_eq!(app.rows()[0].detail, "2.3 km");
    assert_eq!(app.rows()[1].detail, "repeater");
}

#[test]
fn unread_counts_and_clears() {
    let mut app = connected();
    app.apply(FromRadio::Record(incoming(ALICE, "hi")));
    assert_eq!(app.chats()[1].unread, 1);
    app.apply(FromRadio::Record(incoming(PUBLIC, "seen")));
    assert_eq!(app.chats()[0].unread, 0);
    app.typing = false;
    press(&mut app, KeyCode::Down);
    assert_eq!(app.current_conv(), ALICE);
    assert_eq!(app.chats()[1].unread, 0);
}

#[test]
fn a_message_for_the_open_chat_is_unread_on_another_tab() {
    let mut app = connected();
    app.typing = false;
    press(&mut app, KeyCode::Char('3'));
    app.apply(FromRadio::Record(incoming(PUBLIC, "while on the map")));
    assert_eq!(app.chats()[0].unread, 1);
    press(&mut app, KeyCode::Char('1'));
    assert_eq!(app.chats()[0].unread, 0);
}

#[test]
fn ack_marks_received() {
    let mut app = connected();
    let sent = Msg {
        ts: 0,
        conv: ALICE.into(),
        from: "me".into(),
        text: "hi".into(),
        outgoing: true,
        ack: Some("01020304".into()),
        via: None,
    };
    assert_eq!(app.status(&sent), Some(Delivery::Sent));
    app.apply(FromRadio::Record(Record::Ack {
        tag: "01020304".into(),
    }));
    assert_eq!(app.status(&sent), Some(Delivery::Received));
    // A channel message has no receipt: the repeats my radio hears tell it went out.
    let public = Msg {
        conv: PUBLIC.into(),
        ack: Some("ch0:1700000000".into()),
        via: None,
        ..sent.clone()
    };
    assert_eq!(app.status(&public), Some(Delivery::Sent));
    for _ in 0..2 {
        app.apply(FromRadio::Record(Record::Repeat {
            tag: "ch0:1700000000".into(),
        }));
    }
    assert_eq!(app.status(&public), Some(Delivery::Repeated(2)));
    let meshtastic = Msg { ack: None, via: None, ..public };
    assert_eq!(app.status(&meshtastic), None);
}

#[test]
fn enter_sends_to_the_open_conversation() {
    let mut app = connected();
    type_text(&mut app, "hi");
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        Some(ToRadio::SendChannel { channel: 0, text: "hi".into(), region: None })
    );
    assert_eq!(app.input, "");
    app.chat = ALICE.into();
    type_text(&mut app, "yo");
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        Some(ToRadio::SendDirect {
            prefix: ALICE.into(),
            text: "yo".into()
        })
    );
}

#[test]
fn empty_input_sends_nothing() {
    let mut app = connected();
    assert_eq!(press(&mut app, KeyCode::Enter), None);
}

#[test]
fn enter_offline_keeps_text() {
    let mut app = connected();
    app.apply(FromRadio::Link(Link::Lost("link lost".into())));
    type_text(&mut app, "hi");
    assert_eq!(press(&mut app, KeyCode::Enter), None);
    assert_eq!(app.input, "hi");
    assert_eq!(
        app.notice.as_deref(),
        Some("Not connected, message not sent")
    );
}

fn failed(conv: &str, text: &str) -> FromRadio {
    FromRadio::SendFailed {
        conv: conv.into(),
        text: text.into(),
        error: "timeout".into(),
    }
}

#[test]
fn send_failure_restores_text() {
    let mut app = connected();
    type_text(&mut app, "hi");
    press(&mut app, KeyCode::Enter);
    app.apply(failed(PUBLIC, "hi"));
    assert_eq!(app.input, "hi");
    assert_eq!(app.notice.as_deref(), Some("Send failed: timeout"));
}

#[test]
fn first_of_two_sends_fails() {
    let mut app = connected();
    type_text(&mut app, "A");
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "B");
    press(&mut app, KeyCode::Enter);
    app.apply(failed(PUBLIC, "A"));
    let b = Msg {
        ts: 0,
        conv: PUBLIC.into(),
        from: "me".into(),
        text: "B".into(),
        outgoing: true,
        ack: None, via: None,
    };
    app.apply(FromRadio::Record(Record::Msg(b)));
    assert_eq!(app.input, "A");
}

#[test]
fn failure_goes_back_to_its_conversation() {
    let mut app = connected();
    app.chat = ALICE.into();
    type_text(&mut app, "for Alice");
    press(&mut app, KeyCode::Enter);
    app.chat = PUBLIC.into();
    app.apply(failed(ALICE, "for Alice"));
    assert_eq!(
        (app.current_conv().as_str(), app.input.as_str()),
        (ALICE, "for Alice")
    );
}

#[test]
fn failure_while_typing_keeps_both_texts() {
    let mut app = connected();
    type_text(&mut app, "draft");
    app.apply(failed(ALICE, "for Alice"));
    assert_eq!(app.input, "draft");
    assert_eq!(
        app.notice.as_deref(),
        Some("Send to Alice failed: timeout - text: for Alice")
    );
}

#[test]
fn no_send_to_a_room() {
    let mut app = connected();
    app.chat = "0102030405aa".into();
    type_text(&mut app, "hi");
    assert_eq!(press(&mut app, KeyCode::Enter), None);
    assert_eq!(app.input, "hi");
    assert_eq!(
        app.notice.as_deref(),
        Some("Messages to a room are not supported")
    );
}

#[test]
fn a_message_goes_to_its_meshcore_channel() {
    let mut app = connected();
    app.apply(FromRadio::Record(incoming("channel:1", "Bob: yo")));
    app.chat = "channel:1".into();
    type_text(&mut app, "hi");
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        Some(ToRadio::SendChannel { channel: 1, text: "hi".into(), region: None })
    );
    // Meshtastic channels other than the first are still read only.
    app.apply(FromRadio::Firmware(Firmware::Meshtastic));
    app.chat = "mt:channel:2".into();
    type_text(&mut app, "hi");
    assert_eq!(press(&mut app, KeyCode::Enter), None);
    assert_eq!(
        app.notice.as_deref(),
        Some("Messages to Meshtastic private channels are not supported")
    );
}

#[test]
fn input_capped_in_bytes() {
    let mut app = connected();
    type_text(&mut app, &"é".repeat(61));
    assert_eq!(app.input.len(), MAX_TEXT_BYTES);
    assert_eq!(app.input.chars().count(), 60);
}

#[test]
fn the_input_line_edits_at_the_cursor() {
    let mut app = connected();
    type_text(&mut app, "hélo");
    press(&mut app, KeyCode::Left);
    type_text(&mut app, "l");
    assert_eq!(app.input, "héllo");
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::Delete);
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Backspace);
    assert_eq!(app.input, "llo");
    press(&mut app, KeyCode::End);
    type_text(&mut app, "!");
    assert_eq!((app.input.as_str(), app.input_at), ("llo!", 4));
    // Nothing left or right of the ends.
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Delete);
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Backspace);
    assert_eq!((app.input.as_str(), app.input_at), ("llo!", 0));
    // The console line edits the same way.
    app.typing = false;
    app.console = true;
    type_text(&mut app, "set tx 2");
    press(&mut app, KeyCode::Left);
    type_text(&mut app, "1");
    assert_eq!(app.command, "set tx 12");
}

#[test]
fn q_in_a_full_input_does_not_quit() {
    let mut app = connected();
    type_text(&mut app, &"a".repeat(MAX_TEXT_BYTES));
    press(&mut app, KeyCode::Char('q'));
    assert!(!app.quit);
}

#[test]
fn backspace_removes_a_char() {
    let mut app = connected();
    type_text(&mut app, "hé");
    press(&mut app, KeyCode::Backspace);
    assert_eq!(app.input, "h");
}

#[test]
fn selecting_a_located_node_centers_map() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::Nodes(vec![node(
        "01",
        "Alice",
        NodeKind::Chat,
        Some(Pos {
            lat: 44.8,
            lon: -0.6,
        }),
    )]));
    app.tab = Tab::Contacts;
    press(&mut app, KeyCode::Down);
    assert_eq!(
        app.view,
        MapView {
            lat: 44.8,
            lon: -0.6,
            zoom: FOCUS_ZOOM
        }
    );
}

#[test]
fn digits_open_the_tabs_and_tab_toggles_the_input() {
    let mut app = App::new("x", vec![]);
    assert_eq!((app.tab, app.typing), (Tab::Chats, false));
    for (key, tab) in [('2', Tab::Contacts), ('3', Tab::Map), ('4', Tab::Device), ('1', Tab::Chats)] {
        press(&mut app, KeyCode::Char(key));
        assert_eq!(app.tab, tab);
    }
    press(&mut app, KeyCode::Tab);
    assert!(app.typing);
    type_text(&mut app, "2");
    assert_eq!((app.tab, app.input.as_str()), (Tab::Chats, "2"));
    press(&mut app, KeyCode::Esc);
    assert!(!app.typing);
}

#[test]
fn map_keys_zoom_and_pan() {
    let mut app = App::new("x", vec![]);
    app.typing = false;
    app.tab = Tab::Map;
    let start = app.view;
    press(&mut app, KeyCode::Char('+'));
    assert_eq!(app.view.zoom, start.zoom + 1);
    press(&mut app, KeyCode::Right);
    assert!(app.view.lon > start.lon);
    press(&mut app, KeyCode::Char('-'));
    assert_eq!(app.view.zoom, start.zoom);
}

#[test]
fn map_fits_located_nodes_until_the_user_moves_it() {
    let mut app = App::new("x", vec![]);
    let a = Pos {
        lat: 44.80,
        lon: -0.60,
    };
    let b = Pos {
        lat: 44.85,
        lon: -0.50,
    };
    app.apply(FromRadio::Nodes(vec![
        node("01", "A", NodeKind::Repeater, Some(a)),
        node("02", "B", NodeKind::Repeater, Some(b)),
    ]));
    assert!(app.view.zoom >= 10, "{:?}", app.view);
    assert!(
        app.view.lat > 44.8 && app.view.lat < 44.85,
        "{:?}",
        app.view
    );
    app.typing = false;
    app.tab = Tab::Map;
    press(&mut app, KeyCode::Char('-'));
    let moved = app.view;
    app.apply(FromRadio::SelfPos(Some(Pos {
        lat: 48.85,
        lon: 2.35,
    })));
    assert_eq!(app.view, moved);
}

#[test]
fn q_types_in_input_and_quits_elsewhere() {
    let mut app = connected();
    press(&mut app, KeyCode::Char('q'));
    assert_eq!((app.input.as_str(), app.quit), ("q", false));
    app.typing = false;
    app.tab = Tab::Contacts;
    press(&mut app, KeyCode::Char('q'));
    assert!(app.quit);
    let mut app = connected();
    app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.quit);
}

#[test]
fn selection_follows_the_contact_when_list_changes() {
    let mut app = connected();
    app.selected = 0;
    app.apply(FromRadio::Nodes(vec![
        node("ffffffffffff", "Aaron", NodeKind::Chat, None),
        node(ALICE, "Alice", NodeKind::Chat, None),
    ]));
    assert_eq!(app.selected_conv(), ALICE);
}

#[test]
fn page_keys_scroll_and_selecting_resets() {
    let mut app = App::new(
        "x",
        (0..10).map(|i| incoming(PUBLIC, &i.to_string())).collect(),
    );
    press(&mut app, KeyCode::PageUp);
    assert_eq!(app.scroll, SCROLL_STEP);
    press(&mut app, KeyCode::PageDown);
    press(&mut app, KeyCode::PageDown);
    assert_eq!(app.scroll, 0);
    press(&mut app, KeyCode::PageUp);
    press(&mut app, KeyCode::Down);
    assert_eq!(app.scroll, 0);
}

#[test]
fn scroll_is_bounded_by_the_thread() {
    let mut app = App::new("x", vec![incoming(PUBLIC, "one")]);
    for _ in 0..100 {
        press(&mut app, KeyCode::PageUp);
    }
    assert!(app.scroll <= 5);
}

#[test]
fn map_fits_only_the_nodes_near_me() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::SelfPos(Some(Pos {
        lat: 44.80,
        lon: -0.60,
    })));
    app.apply(FromRadio::Nodes(vec![
        node(
            "01",
            "Near",
            NodeKind::Repeater,
            Some(Pos {
                lat: 44.89,
                lon: -0.60,
            }),
        ),
        node(
            "02",
            "Pyrenees",
            NodeKind::Repeater,
            Some(Pos {
                lat: 43.0,
                lon: -0.60,
            }),
        ),
    ]));
    assert!(app.view.zoom >= 10, "{:?}", app.view);
}

#[test]
fn p_pings_the_selected_room_or_repeater() {
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Contacts;
    app.selected = 1;
    let prefix = "0102030405aa";
    assert_eq!(
        press(&mut app, KeyCode::Char('p')),
        Some(ToRadio::Ping {
            key: format!("{prefix}-key"),
            prefix: prefix.into(),
            companion: false
        })
    );
    assert_eq!(app.pings.get(prefix), Some(&Ping::Waiting));
}

#[test]
fn p_on_a_person_asks_for_a_path_discovery() {
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Map;
    app.selected = 0;
    assert!(matches!(press(&mut app, KeyCode::Char('p')), Some(ToRadio::Ping { companion: true, .. })));
}

#[test]
fn p_types_in_the_input() {
    let mut app = connected();
    press(&mut app, KeyCode::Char('p'));
    assert_eq!(app.input, "p");
}

#[test]
fn ping_offline_is_refused() {
    let mut app = connected();
    app.apply(FromRadio::Link(Link::Lost("x".into())));
    app.typing = false;
    app.tab = Tab::Contacts;
    app.selected = 1;
    assert_eq!(press(&mut app, KeyCode::Char('p')), None);
    assert_eq!(app.notice.as_deref(), Some("Not connected, ping not sent"));
}

#[test]
fn ping_results_are_kept() {
    let mut app = connected();
    let pong = Ping::Pong {
        rtt_ms: 1800,
        snr: 6.2,
        battery_mv: 4100,
        uptime: 3 * 86400,
        noise: -112,
    };
    app.apply(FromRadio::Pong {
        prefix: "0102030405aa".into(),
        ping: pong.clone(),
    });
    assert_eq!(app.pings.get("0102030405aa"), Some(&pong));
}

#[test]
fn a_and_f_send_an_advert_from_the_device_tab() {
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Device;
    assert_eq!(
        press(&mut app, KeyCode::Char('a')),
        Some(ToRadio::Advert { flood: false })
    );
    assert_eq!(
        press(&mut app, KeyCode::Char('f')),
        Some(ToRadio::Advert { flood: true })
    );
    app.apply(FromRadio::Advert {
        flood: true,
        error: None,
    });
    assert_eq!(app.advert.map(|(flood, _)| flood), Some(true));
    app.apply(FromRadio::Advert {
        flood: false,
        error: Some("timeout".into()),
    });
    assert_eq!(last_line(&app), "ERR  Advert failed: timeout");
    assert_eq!(app.advert.map(|(flood, _)| flood), Some(true), "last one sent");
}

#[test]
fn advert_offline_or_on_meshtastic_is_refused() {
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Device;
    app.apply(FromRadio::Firmware(Firmware::Meshtastic));
    assert_eq!(press(&mut app, KeyCode::Char('f')), None);
    assert_eq!(last_line(&app), "ERR  Adverts are MeshCore only");
    app.apply(FromRadio::Link(Link::Lost("x".into())));
    assert_eq!(press(&mut app, KeyCode::Char('a')), None);
    assert_eq!(last_line(&app), "ERR  Not connected, advert not sent");
}

#[test]
fn r_reboots_a_connected_meshcore_radio() {
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Device;
    assert_eq!(press(&mut app, KeyCode::Char('r')), Some(ToRadio::Reboot));
    app.apply(FromRadio::RebootFailed("timeout".into()));
    assert_eq!(last_line(&app), "ERR  Reboot failed: timeout");
    app.apply(FromRadio::Firmware(Firmware::Meshtastic));
    assert_eq!(press(&mut app, KeyCode::Char('r')), None);
    assert_eq!(last_line(&app), "ERR  Reboot is MeshCore only");
    app.apply(FromRadio::Link(Link::Lost("x".into())));
    assert_eq!(press(&mut app, KeyCode::Char('r')), None);
    assert_eq!(last_line(&app), "ERR  Not connected, radio not rebooted");
}

#[test]
fn p_pairs_from_the_device_tab_and_takes_the_pin() {
    let mut app = App::new("x", vec![]);
    app.tab = Tab::Device;
    assert_eq!(press(&mut app, KeyCode::Char('p')), Some(ToRadio::Pair));
    assert_eq!(press(&mut app, KeyCode::Char('p')), None, "already running");
    // BlueZ asks for the PIN while another tab is open: the Device tab takes the keys.
    app.tab = Tab::Chats;
    app.apply(FromRadio::Pairing(Pairing::Pin("MeshCore-bbok".into())));
    assert_eq!(app.tab, Tab::Device);
    for c in "0123456789".chars() {
        assert_eq!(press(&mut app, KeyCode::Char(c)), None);
    }
    assert_eq!(app.pin, "012345", "6 digits at most");
    press(&mut app, KeyCode::Char('q'));
    press(&mut app, KeyCode::Backspace);
    assert!(!app.quit && app.pin == "01234");
    assert_eq!(press(&mut app, KeyCode::Enter), Some(ToRadio::Pin(Some(1234))));
    assert_eq!(app.pairing, Some(Pairing::Running));
    app.apply(FromRadio::Pairing(Pairing::Failed("Authentication Rejected".into())));
    assert_eq!(app.pairing, None);
    assert_eq!(app.notice.as_deref(), Some("Pairing failed: Authentication Rejected"));
}

#[test]
fn esc_cancels_the_pin() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::Pairing(Pairing::Pin("Meshtastic_d940".into())));
    press(&mut app, KeyCode::Char('4'));
    assert_eq!(press(&mut app, KeyCode::Enter), Some(ToRadio::Pin(Some(4))));
    app.apply(FromRadio::Pairing(Pairing::Pin("Meshtastic_d940".into())));
    assert_eq!(app.pin, "", "a new request starts empty");
    assert_eq!(press(&mut app, KeyCode::Enter), None, "nothing typed");
    assert_eq!(press(&mut app, KeyCode::Esc), Some(ToRadio::Pin(None)));
}

#[test]
fn s_turns_the_radar_sweep_on_and_off() {
    let mut app = App::new("x", vec![]);
    app.tab = Tab::Map;
    press(&mut app, KeyCode::Char('s'));
    assert!(app.sweep);
    press(&mut app, KeyCode::Char('s'));
    assert!(!app.sweep);
}

fn my_radio() -> MyRadio {
    MyRadio {
        prefix: "abcdef012345".into(),
        name: "bbok".into(),
        ..Default::default()
    }
}

#[test]
fn my_radio_row_comes_first_and_keeps_the_selection() {
    let mut app = connected();
    app.apply(FromRadio::MyRadio(my_radio()));
    assert_eq!(labels(&app), ["bbok", "Alice", "Salon"]);
    assert_eq!(app.selected_conv(), ALICE);
}

#[test]
fn selecting_my_radio_centers_the_map_on_me() {
    let mut app = connected();
    let me = Pos {
        lat: 44.83,
        lon: -0.56,
    };
    app.apply(FromRadio::SelfPos(Some(me)));
    app.apply(FromRadio::MyRadio(my_radio()));
    app.typing = false;
    app.tab = Tab::Contacts;
    press(&mut app, KeyCode::Up);
    assert_eq!(app.selected_conv(), MY_RADIO);
    assert_eq!((app.view.lat, app.view.lon), (me.lat, me.lon));
}

#[test]
fn enter_on_my_radio_opens_the_device_tab() {
    let mut app = connected();
    app.apply(FromRadio::MyRadio(my_radio()));
    app.typing = false;
    app.tab = Tab::Contacts;
    app.selected = 0;
    assert_eq!(press(&mut app, KeyCode::Enter), None);
    assert_eq!(app.tab, Tab::Device);
}

#[test]
fn enter_on_a_contact_opens_its_chat_ready_to_type() {
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Contacts;
    app.selected = 0;
    press(&mut app, KeyCode::Enter);
    assert_eq!((app.tab, app.typing), (Tab::Chats, true));
    assert_eq!(app.current_conv(), ALICE);
    assert_eq!(chat_labels(&app), ["# Public", "Alice"], "listed before its first message");
}

#[test]
fn enter_on_a_room_explains_and_stays() {
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Contacts;
    app.selected = 1;
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.tab, Tab::Contacts);
    assert_eq!(
        app.notice.as_deref(),
        Some("Messages to a room are not supported")
    );
}

#[test]
fn no_message_or_ping_to_my_own_id() {
    let mut app = connected();
    let me = my_radio();
    // An old conversation keyed by my own id, as the history can hold.
    app.apply(FromRadio::Record(incoming(&me.prefix, "old")));
    app.apply(FromRadio::MyRadio(me));
    app.chat = "abcdef012345".into();
    type_text(&mut app, "hi");
    assert_eq!(press(&mut app, KeyCode::Enter), None);
    assert_eq!(app.notice.as_deref(), Some("That is your own radio"));
    app.notice = None;
    app.input.clear();
    app.typing = false;
    app.tab = Tab::Contacts;
    app.selected = 0;
    assert_eq!(press(&mut app, KeyCode::Char('p')), None);
    assert_eq!(app.notice.as_deref(), Some("That is your own radio"));
}

#[test]
fn battery_details_and_link_time_are_kept() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::Battery(Battery {
        pct: 87,
        mv: 3980,
        used_kb: Some(12),
        total_kb: Some(1024),
    }));
    assert_eq!(app.battery.map(|b| (b.pct, b.mv)), Some((87, 3980)));
    assert!(app.connected_since.is_none());
    app.apply(FromRadio::Link(Link::Connected("MeshCore-bbok".into())));
    assert!(app.connected_since.is_some());
    app.apply(FromRadio::Link(Link::Lost("x".into())));
    assert!(app.connected_since.is_none());
}

#[test]
fn link_lost_is_kept() {
    let mut app = connected();
    app.apply(FromRadio::Link(Link::Lost("x".into())));
    assert_eq!(app.link, Link::Lost("x".into()));
}

fn inside(view: MapView, pos: Pos, (w, h): (u32, u32)) -> bool {
    let (x, y) = view.screen_px(pos, w, h);
    (0.0..f64::from(w)).contains(&x) && (0.0..f64::from(h)).contains(&y)
}

#[test]
fn selecting_my_radio_fits_my_neighbours_in_the_real_map_size() {
    let mut app = connected();
    let me = Pos {
        lat: 44.80,
        lon: -0.60,
    };
    let relay = Pos {
        lat: 44.80,
        lon: -0.50,
    };
    app.apply(FromRadio::SelfPos(Some(me)));
    app.apply(FromRadio::Nodes(vec![node(
        "0a",
        "Relay",
        NodeKind::Repeater,
        Some(relay),
    )]));
    app.apply(FromRadio::MyRadio(MyRadio {
        name: "bbok".into(),
        ..Default::default()
    }));
    app.set_map_px((360, 300));
    app.typing = false;
    app.tab = Tab::Map;
    press(&mut app, KeyCode::Char('+'));
    app.typing = false;
    app.tab = Tab::Contacts;
    app.selected = 1;
    press(&mut app, KeyCode::Up);
    assert_eq!(app.selected_conv(), MY_RADIO);
    assert!(
        inside(app.view, me, (360, 300)) && inside(app.view, relay, (360, 300)),
        "{:?}",
        app.view
    );
}

#[test]
fn a_new_map_size_refits_until_the_user_moves_the_map() {
    let mut app = App::new("x", vec![]);
    let a = Pos {
        lat: 44.80,
        lon: -0.60,
    };
    let b = Pos {
        lat: 44.90,
        lon: -0.40,
    };
    app.apply(FromRadio::Nodes(vec![
        node("01", "A", NodeKind::Repeater, Some(a)),
        node("02", "B", NodeKind::Repeater, Some(b)),
    ]));
    app.set_map_px((200, 150));
    assert!(
        inside(app.view, a, (200, 150)) && inside(app.view, b, (200, 150)),
        "{:?}",
        app.view
    );
    app.typing = false;
    app.tab = Tab::Map;
    press(&mut app, KeyCode::Char('-'));
    let moved = app.view;
    app.set_map_px((900, 600));
    assert_eq!(app.view, moved);
}

fn convs(app: &App) -> Vec<String> {
    app.chats().into_iter().map(|r| r.conv).collect()
}

#[test]
fn firmware_comes_from_the_last_history_record() {
    let mt = App::new("x", vec![incoming(PUBLIC, "a"), incoming(MT_PUBLIC, "b")]);
    assert_eq!(mt.firmware, Firmware::Meshtastic);
    let mc = App::new("x", vec![incoming(MT_PUBLIC, "b"), incoming("a1b2c3d4e5f6", "a")]);
    assert_eq!(mc.firmware, Firmware::MeshCore);
    assert_eq!(App::new("x", vec![]).firmware, Firmware::MeshCore);
}

#[test]
fn chats_show_only_the_current_firmware() {
    let mut app = App::new(
        "x",
        vec![
            incoming(PUBLIC, "a"),
            incoming(MT_PUBLIC, "c"),
            incoming("mt:!0badcafe", "d"),
            incoming("a1b2c3d4e5f6", "b"),
        ],
    );
    assert_eq!(convs(&app), [PUBLIC, "a1b2c3d4e5f6"]);
    app.apply(FromRadio::Firmware(Firmware::Meshtastic));
    assert_eq!(convs(&app), [MT_PUBLIC, "mt:!0badcafe"]);
    assert_eq!((chat_labels(&app)[0].as_str(), app.current_conv().as_str()), ("# Public", MT_PUBLIC));
}

#[test]
fn switching_firmware_clears_the_radio_state() {
    let mut app = connected();
    app.apply(FromRadio::Battery(Battery {
        pct: 50,
        mv: 3840,
        used_kb: None,
        total_kb: None,
    }));
    app.apply(FromRadio::MyRadio(MyRadio::default()));
    app.apply(FromRadio::Firmware(Firmware::MeshCore));
    assert_eq!(app.nodes.len(), 2, "same firmware: nothing changes");
    app.apply(FromRadio::Firmware(Firmware::Meshtastic));
    assert!(app.nodes.is_empty());
    assert!(app.battery.is_none() && app.me.is_none());
}

#[test]
fn enter_on_the_meshtastic_public_row_sends_public() {
    let mut app = connected();
    app.apply(FromRadio::Firmware(Firmware::Meshtastic));
    type_text(&mut app, "hi");
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        Some(ToRadio::SendChannel { channel: 0, text: "hi".into(), region: None })
    );
}

/// Meshtastic, connected, with Bob (a person) and a router.
fn meshtastic() -> App {
    let mut app = connected();
    app.apply(FromRadio::Firmware(Firmware::Meshtastic));
    app.apply(FromRadio::Nodes(vec![
        node("mt:!0badcafe", "Bob", NodeKind::Chat, None),
        node("mt:!0000beef", "Roof", NodeKind::Repeater, None),
    ]));
    app
}

#[test]
fn meshtastic_pings_any_node() {
    let mut app = meshtastic();
    app.typing = false;
    app.tab = Tab::Map;
    app.selected = 0;
    assert_eq!(
        press(&mut app, KeyCode::Char('p')),
        Some(ToRadio::Ping {
            key: "mt:!0badcafe-key".into(),
            prefix: "mt:!0badcafe".into(),
            companion: true
        })
    );
}

#[test]
fn meshtastic_sends_to_a_router() {
    let mut app = meshtastic();
    app.chat = "mt:!0000beef".into();
    type_text(&mut app, "hi");
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        Some(ToRadio::SendDirect {
            prefix: "mt:!0000beef".into(),
            text: "hi".into()
        })
    );
}

/// Alice (person, favorite), Bob (person), a repeater and a room, with my radio.
fn filtered() -> App {
    let mut app = connected();
    app.apply(FromRadio::MyRadio(my_radio()));
    app.apply(FromRadio::Nodes(vec![
        Node {
            favorite: true,
            ..node(ALICE, "Alice", NodeKind::Chat, None)
        },
        node("0b0b0b0b0b0b", "Bob", NodeKind::Chat, None),
        node("0102030405bb", "Relay", NodeKind::Repeater, None),
        node("0102030405aa", "Salon", NodeKind::Room, None),
    ]));
    app.typing = false;
    app.tab = Tab::Contacts;
    app.filter = Filter::All;
    app
}

#[test]
fn filters_keep_what_meshvox_keeps() {
    let mut app = filtered();
    assert_eq!(labels(&app), ["bbok", "Alice", "Bob", "Relay", "Salon"]);
    for (filter, want) in [
        (Filter::Contacts, vec!["Alice", "Bob"]),
        (Filter::Favorites, vec!["Alice"]),
        (Filter::Repeaters, vec!["Relay"]),
    ] {
        app.filter = filter;
        assert_eq!(labels(&app), want, "{filter:?}");
    }
}

#[test]
fn left_and_right_change_the_filter_and_keep_the_node() {
    let mut app = filtered();
    assert_eq!(app.filter, Filter::All);
    app.selected = 1;
    assert_eq!(app.selected_conv(), ALICE);
    press(&mut app, KeyCode::Left);
    assert_eq!(app.filter, Filter::Repeaters);
    assert_eq!(app.selected, 0, "Alice is gone: first row");
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Right);
    assert_eq!(app.filter, Filter::All, "no wrap past the last filter");
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Left);
    app.selected = 0;
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Left);
    assert_eq!(app.filter, Filter::Contacts, "no wrap past the first one");
    press(&mut app, KeyCode::Down);
    assert_eq!(app.selected_conv(), "0b0b0b0b0b0b");
    press(&mut app, KeyCode::Right);
    assert_eq!(app.filter, Filter::Favorites);
    assert_eq!(app.selected_conv(), ALICE, "Bob is no favorite: first row");
}

#[test]
fn an_empty_filter_does_not_break_the_keys() {
    let mut app = filtered();
    app.apply(FromRadio::Nodes(vec![]));
    app.filter = Filter::Favorites;
    for code in [KeyCode::Down, KeyCode::Up, KeyCode::Enter, KeyCode::Char('p')] {
        press(&mut app, code);
    }
    assert_eq!(app.selected_conv(), "");
}

#[test]
fn chats_with_equal_stamps_keep_a_stable_order() {
    let mut app = App::new("x", vec![]);
    for conv in ["0102030405aa", "0102030405bb", "0102030405cc", "0102030405dd"] {
        app.apply(FromRadio::Record(incoming_at(conv, "hi", 10)));
    }
    let first = chat_labels(&app);
    for _ in 0..50 {
        assert_eq!(chat_labels(&app), first);
    }
}

/// Connected app on the Device tab, with my radio's card read.
fn on_device_tab() -> App {
    use crate::radio::MyRadio;
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Device;
    app.apply(FromRadio::MyRadio(MyRadio {
        name: "bbok".into(),
        freq_khz: 869_618,
        bw_hz: 62_500,
        sf: 8,
        cr: 8,
        tx_power: 20,
        max_tx_power: 22,
        gps: Some(true),
        ..Default::default()
    }));
    app
}

/// Type a console command, then Enter.
fn command(app: &mut App, line: &str) -> Option<ToRadio> {
    type_text(app, line);
    press(app, KeyCode::Enter)
}

fn last_line(app: &App) -> &str {
    app.log.last().map_or("", String::as_str)
}

#[test]
fn a_typed_setting_is_checked_then_sent() {
    use crate::radio::Change;
    let mut app = on_device_tab();
    press(&mut app, KeyCode::Char(':'));
    assert!(app.console);
    // 'q' and '1' are text here, not quit and tab keys.
    assert_eq!(command(&mut app, "set radio 869.618 62.5 8 8q1"), None);
    assert!(!app.quit && app.tab == Tab::Device);
    assert_eq!(last_line(&app), "ERR  Coding rate: 5 to 8");
    assert_eq!(
        command(&mut app, "set radio 869,525 250 11 5"),
        Some(ToRadio::Set(Change::Lora {
            freq_khz: 869_525,
            bw_hz: 250_000,
            sf: 11,
            cr: 5
        }))
    );
    app.apply(FromRadio::Done(None));
    assert_eq!(last_line(&app), "OK");
    app.apply(FromRadio::Done(Some("the radio refused the value".into())));
    assert_eq!(last_line(&app), "ERR  the radio refused the value");
    assert_eq!(command(&mut app, "set colour blue"), None);
    assert_eq!(last_line(&app), "ERR  Unknown setting; help lists them");
    press(&mut app, KeyCode::Esc);
    assert!(!app.console, "Esc closes the console");
}

#[test]
fn the_console_runs_the_device_commands() {
    use crate::radio::Change;
    let mut app = on_device_tab();
    press(&mut app, KeyCode::Char(':'));
    assert_eq!(command(&mut app, "set gps off"), Some(ToRadio::Set(Change::Gps(false))));
    assert_eq!(command(&mut app, "set share on"), Some(ToRadio::Set(Change::SharePosition(true))));
    assert_eq!(command(&mut app, "advert flood"), Some(ToRadio::Advert { flood: true }));
    assert_eq!(command(&mut app, "map upload"), Some(ToRadio::MapUpload));
    assert_eq!(command(&mut app, "reboot"), Some(ToRadio::Reboot));
    assert_eq!(command(&mut app, "get tx"), None);
    assert_eq!(last_line(&app), "tx        20");
    assert_eq!(command(&mut app, "fly"), None);
    assert_eq!(last_line(&app), "ERR  Unknown command; help lists them");
    app.apply(FromRadio::Link(Link::Lost("link lost".into())));
    assert_eq!(command(&mut app, "set gps on"), None);
    assert_eq!(last_line(&app), "ERR  Not connected, settings not changed");
    command(&mut app, "clear");
    assert!(app.log.is_empty());
}

#[test]
fn up_and_down_bring_back_the_last_commands() {
    let mut app = on_device_tab();
    press(&mut app, KeyCode::Char(':'));
    command(&mut app, "get tx");
    command(&mut app, "get name");
    press(&mut app, KeyCode::Up);
    assert_eq!(app.command, "get name");
    press(&mut app, KeyCode::Up);
    press(&mut app, KeyCode::Up);
    assert_eq!(app.command, "get tx", "no further back than the first");
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    assert_eq!(app.command, "", "back to an empty line");
}

#[test]
fn settings_are_refused_out_of_range() {
    use crate::radio::{Change, MyRadio};
    let me = MyRadio {
        max_tx_power: 22,
        ..Default::default()
    };
    let set = |change| Ok(ToRadio::Set(change));
    assert_eq!(Setting::TxPower.parse("22", &me), set(Change::TxPower(22)));
    assert!(Setting::TxPower.parse("23", &me).is_err());
    assert!(Setting::TxPower.parse("-10", &me).is_err());
    assert!(Setting::Name.parse("", &me).is_err());
    assert!(Setting::Name.parse(&"é".repeat(16), &me).is_err(), "32 bytes");
    assert!(Setting::Lora.parse("100 62.5 8 8", &me).is_err());
    assert!(Setting::Lora.parse("869.618 62.5 8", &me).is_err());
    assert!(Setting::Position.parse("91 0", &me).is_err());
    assert_eq!(
        Setting::Position.parse("44,8378 -0.5792", &me),
        set(Change::Position(Pos {
            lat: 44.8378,
            lon: -0.5792
        }))
    );
    assert_eq!(
        Setting::Region.parse(" FR-33 ", &me),
        set(Change::Region(Some("fr-33".into())))
    );
    assert_eq!(Setting::Region.parse("", &me), set(Change::Region(None)), "clears");
    assert!(Setting::Region.parse("fr 33", &me).is_err());
    assert!(Setting::Region.parse("-fr", &me).is_err());
    assert_eq!(Setting::PathHash.parse("2", &me), set(Change::PathHash(2)));
    assert!(Setting::PathHash.parse("4", &me).is_err());
    assert_eq!(Setting::Telemetry.parse("on", &me), set(Change::Telemetry(true)));
    assert!(Setting::Share.parse("yes", &me).is_err());
    assert!(Setting::Gps.parse("on", &me).is_err(), "this radio has no GPS setting");
}

#[test]
fn lora_presets_are_values_the_radio_takes() {
    use crate::radio::Change;
    let me = crate::radio::MyRadio::default();
    for (title, values) in settings::PRESETS {
        assert!(Setting::Lora.parse(values, &me).is_ok(), "{title}");
    }
    assert_eq!(settings::PRESETS[9], ("EU/UK (Deprecated)", "869.525 250 11 5"));
    assert_eq!(
        Setting::Lora.parse("preset 10", &me),
        Ok(ToRadio::Set(Change::Lora {
            freq_khz: 869_525,
            bw_hz: 250_000,
            sf: 11,
            cr: 5
        }))
    );
    assert!(Setting::Lora.parse("preset 0", &me).is_err());
    assert!(Setting::Lora.parse("preset 28", &me).is_err());
}

#[test]
fn key_r_gives_the_open_channel_its_own_region() {
    let mut app = connected();
    app.typing = false;
    press(&mut app, KeyCode::Char('r'));
    assert_eq!(app.region_edit.as_deref(), Some(""));
    type_text(&mut app, "FR-33");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.region_edit, None);
    assert_eq!(app.regions.get(PUBLIC).map(String::as_str), Some("fr-33"));
    app.typing = true;
    type_text(&mut app, "hi");
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        Some(ToRadio::SendChannel { channel: 0, text: "hi".into(), region: Some("fr-33".into()) })
    );
    // The panel opens on the region; an invalid name keeps it open, empty clears it.
    app.typing = false;
    press(&mut app, KeyCode::Char('r'));
    assert_eq!(app.region_edit.as_deref(), Some("fr-33"));
    type_text(&mut app, "!");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.region_edit.as_deref(), Some("fr-33!"));
    assert!(app.notice.is_some());
    for _ in 0..6 {
        press(&mut app, KeyCode::Backspace);
    }
    press(&mut app, KeyCode::Enter);
    assert!(app.regions.is_empty());
    // Esc changes nothing.
    press(&mut app, KeyCode::Char('r'));
    type_text(&mut app, "fr");
    press(&mut app, KeyCode::Esc);
    assert!(app.region_edit.is_none() && app.regions.is_empty());
}

#[test]
fn a_channel_region_goes_with_its_messages_and_its_deletion() {
    let mut app = connected();
    app.apply(FromRadio::Record(incoming("channel:1", "Bob: yo")));
    app.chat = "channel:1".into();
    app.regions.insert("channel:1".into(), "fr-33".into());
    type_text(&mut app, "hi");
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        Some(ToRadio::SendChannel { channel: 1, text: "hi".into(), region: Some("fr-33".into()) })
    );
    app.apply(FromRadio::Deleted("channel:1".into()));
    assert!(app.regions.is_empty());
}

#[test]
fn key_r_is_refused_where_no_region_applies() {
    let mut app = connected();
    app.typing = false;
    app.chat = ALICE.into();
    press(&mut app, KeyCode::Char('r'));
    assert_eq!(app.notice.as_deref(), Some("A region applies to channels only"));
    app.chat = PUBLIC.into();
    app.me = Some(MyRadio { region: None, ..my_radio() });
    press(&mut app, KeyCode::Char('r'));
    assert_eq!(app.notice.as_deref(), Some("This firmware has no regions"));
    app.apply(FromRadio::Firmware(Firmware::Meshtastic));
    press(&mut app, KeyCode::Char('r'));
    assert_eq!(app.notice.as_deref(), Some("Regions are MeshCore only"));
    assert!(app.region_edit.is_none());
}

#[test]
fn a_flooded_packet_dates_the_single_relay_its_path_names() {
    let mut app = connected();
    let relay = |prefix: &str, kind| Node { key: format!("{prefix}00"), ..node(prefix, prefix, kind, None) };
    app.apply(FromRadio::Nodes(vec![
        relay("ab11", NodeKind::Repeater),
        relay("cd11", NodeKind::Repeater),
        relay("cd22", NodeKind::Room),
        relay("ef11", NodeKind::Chat),
    ]));
    app.apply(FromRadio::Relayed(vec!["ab".into(), "cd".into(), "ef".into()]));
    let heard = |app: &App| app.nodes.iter().map(|n| n.heard != 0).collect::<Vec<_>>();
    // "cd" names two relays, and a person never relays.
    assert_eq!(heard(&app), [true, false, false, false]);
    // A contacts refresh brings the radio's older date: the relayed one stays.
    app.apply(FromRadio::Nodes(vec![relay("ab11", NodeKind::Repeater)]));
    assert_ne!(app.nodes[0].heard, 0);
}

#[test]
fn the_first_relays_of_a_sender_are_counted_most_first() {
    let from = |from: &str, relays: &[&str]| {
        let Record::Msg(msg) = incoming(PUBLIC, "hi") else { unreachable!() };
        let relays: Vec<String> = relays.iter().map(|r| r.to_string()).collect();
        let via = Some(Via { hops: relays.len() as u8, relays, snr: None });
        Record::Msg(Msg { from: from.into(), via, ..msg })
    };
    let mut app = App::new("x", vec![
        from("Alice", &["cd", "ab"]),
        from("Alice", &["ab", "cd"]),
        // The same repeater, named by a longer hash.
        from("Alice", &["ab11"]),
        from("Alice", &[]),
        from("Bob", &["ef"]),
        incoming(PUBLIC, "from an older version"),
    ]);
    let pier = Node { key: "ab1100".into(), ..node("ab1100000000", "Pier", NodeKind::Repeater, None) };
    app.apply(FromRadio::Nodes(vec![pier]));
    assert_eq!(app.first_relays("Alice"), [("Pier".to_string(), 2), ("cd".to_string(), 1)]);
    assert_eq!(app.first_relays("Bob"), [("ef".to_string(), 1)]);
    assert!(app.first_relays("Carol").is_empty());
}

#[test]
fn a_direct_message_dates_its_sender() {
    let mut app = connected();
    app.apply(FromRadio::Nodes(vec![node(ALICE, "Alice", NodeKind::Chat, None)]));
    let ts = chrono::Utc::now().timestamp() - 60;
    let from_alice = |outgoing| Record::Msg(Msg { ts, conv: ALICE.into(), from: "Alice".into(), text: "hi".into(), outgoing, ack: None, via: None });
    app.apply(FromRadio::Record(from_alice(true)));
    assert_eq!(app.nodes[0].heard, 0, "a message I sent proves nothing");
    app.apply(FromRadio::Record(from_alice(false)));
    assert_eq!(i64::from(app.nodes[0].heard), ts);
    // A contacts refresh brings the radio's older date: the message's stays.
    app.apply(FromRadio::Nodes(vec![node(ALICE, "Alice", NodeKind::Chat, None)]));
    assert_eq!(i64::from(app.nodes[0].heard), ts);
}

#[test]
fn a_late_stamped_message_still_puts_its_chat_on_top() {
    let now = chrono::Utc::now().timestamp();
    let at = |ts, conv: &str| Record::Msg(Msg { ts, conv: conv.into(), from: "x".into(), text: "t".into(), outgoing: false, ack: None, via: None });
    // Bob's clock is a day late: his message arrives last but is stamped first.
    let app = App::new("x", vec![at(now - 60, ALICE), at(now - 86_400, "b0b0b0b0b0b0")]);
    let rows: Vec<String> = app.chats().into_iter().map(|r| r.conv).collect();
    assert_eq!(rows[1..3], ["b0b0b0b0b0b0".to_string(), ALICE.to_string()]);
}

#[test]
fn a_ping_answer_dates_the_node() {
    let mut app = connected();
    app.apply(FromRadio::Nodes(vec![node(ALICE, "Alice", NodeKind::Repeater, None)]));
    app.apply(FromRadio::Pong { prefix: ALICE.into(), ping: Ping::Failed("timeout".into()) });
    assert_eq!(app.nodes[0].heard, 0, "no answer proves nothing");
    let pong = Ping::Pong { rtt_ms: 900, snr: 6.0, battery_mv: 4000, uptime: 60, noise: -110 };
    app.apply(FromRadio::Pong { prefix: ALICE.into(), ping: pong });
    assert_ne!(app.nodes[0].heard, 0);
    app.apply(FromRadio::Nodes(vec![node(ALICE, "Alice", NodeKind::Repeater, None)]));
    assert_ne!(app.nodes[0].heard, 0, "kept over a contacts refresh");
}

#[test]
fn f_flips_a_favorite_without_dating_the_node() {
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Contacts;
    let Some(ToRadio::Favorite { key }) = press(&mut app, KeyCode::Char('f')) else {
        panic!("no favorite command");
    };
    let i = app.nodes.iter().position(|n| n.key == key).unwrap();
    app.apply(FromRadio::Favorited { key: key.clone(), favorite: true, written: 1000, before: 500 });
    assert!(app.nodes[i].favorite);
    let mut refreshed = app.nodes.clone();
    // The radio dated the rewrite: the app keeps when the node was last heard.
    refreshed[i].heard = 1000;
    app.apply(FromRadio::Nodes(refreshed.clone()));
    assert_eq!(app.nodes[i].heard, 500);
    // A real date later: shown.
    refreshed[i].heard = 2000;
    app.apply(FromRadio::Nodes(refreshed));
    assert_eq!(app.nodes[i].heard, 2000);
    assert!(app.rewritten.is_empty());
}

#[test]
fn the_receipt_of_my_message_dates_its_recipient() {
    let mut app = connected();
    let sent = Msg { ts: 0, conv: ALICE.into(), from: "me".into(), text: "hi".into(), outgoing: true, ack: Some("01020304".into()), via: None };
    app.apply(FromRadio::Record(Record::Msg(sent)));
    let alice = app.nodes.iter().position(|n| n.prefix == ALICE).unwrap();
    assert_eq!(app.nodes[alice].heard, 0, "sending proves nothing");
    app.apply(FromRadio::Record(Record::Ack { tag: "01020304".into() }));
    assert_ne!(app.nodes[alice].heard, 0);
}

#[test]
fn p_pings_a_favorite_person() {
    let mut app = filtered();
    app.filter = Filter::Favorites;
    app.selected = 0;
    assert_eq!(app.selected_conv(), ALICE);
    assert!(matches!(press(&mut app, KeyCode::Char('p')), Some(ToRadio::Ping { companion: true, .. })), "{:?}", app.notice);
}

#[test]
fn i_asks_a_room_or_repeater_and_refuses_a_person() {
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Contacts;
    app.selected = 1;
    assert!(matches!(press(&mut app, KeyCode::Char('i')), Some(ToRadio::Info(n)) if n.name == "Salon"));
    assert_eq!(app.reports.get("0102030405aa"), Some(&("INFO", crate::radio::Report::Waiting)));
    app.selected = 0;
    assert_eq!(press(&mut app, KeyCode::Char('i')), None);
    assert_eq!(app.notice.as_deref(), Some("Info: repeaters and rooms only"));
}

#[test]
fn t_traces_a_repeater_with_a_known_route_only() {
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Contacts;
    let mut rpt = node("0a0b0c0d0e0f", "Relais", NodeKind::Repeater, None);
    rpt.path_len = -1;
    app.apply(FromRadio::Nodes(vec![rpt.clone()]));
    app.selected = 0;
    assert_eq!(press(&mut app, KeyCode::Char('t')), None);
    assert_eq!(app.notice.as_deref(), Some("Trace: no route known yet"));
    rpt.path_len = 0;
    app.apply(FromRadio::Nodes(vec![rpt]));
    assert!(matches!(press(&mut app, KeyCode::Char('t')), Some(ToRadio::Trace(_))));
}

#[test]
fn x_removes_the_contact_after_a_yes_only() {
    use crate::radio::ContactEdit;
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Contacts;
    app.selected = 0;
    assert_eq!(press(&mut app, KeyCode::Char('x')), None);
    assert_eq!(press(&mut app, KeyCode::Char('n')), None, "any other key keeps it");
    assert!(app.remove.is_none());
    press(&mut app, KeyCode::Char('x'));
    assert!(matches!(
        press(&mut app, KeyCode::Char('y')),
        Some(ToRadio::EditContact(n, ContactEdit::Remove)) if n.prefix == ALICE
    ));
}

#[test]
fn a_shared_contact_says_so_on_its_card() {
    use crate::radio::{ContactEdit, Report};
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Contacts;
    app.selected = 0;
    assert!(matches!(press(&mut app, KeyCode::Char('s')), Some(ToRadio::EditContact(_, ContactEdit::Share))));
    app.apply(FromRadio::Edited { prefix: ALICE.into(), edit: ContactEdit::Share });
    assert!(matches!(app.reports.get(ALICE), Some(("SHARE", Report::Lines(_)))));
}

#[test]
fn d_in_the_device_tab_starts_a_discovery() {
    let mut app = connected();
    app.typing = false;
    app.tab = Tab::Device;
    assert_eq!(press(&mut app, KeyCode::Char('d')), Some(ToRadio::Discover));
    assert_eq!(app.reports.get(MY_RADIO), Some(&("NEARBY", crate::radio::Report::Waiting)));
}
