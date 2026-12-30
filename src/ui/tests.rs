//! ui/tests.rs
//! Tests of the drawing, on a test terminal.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

use super::format::*;
use super::menu::*;
use super::*;
use crate::app::{Filter, Tab};
use crate::history::{Msg, Record};
use crate::radio::{Battery, Firmware, FromRadio, Link, MyRadio, Node, NodeKind, Pairing};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn render(draw_fn: impl FnOnce(&mut Frame)) -> String {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    terminal.draw(draw_fn).unwrap();
    let buf = terminal.backend().buffer();
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn screen_with(app: &App, theme: Theme) -> String {
    let dir = tempfile::tempdir().unwrap();
    let mut map = MapState::new(
        ratatui_image::picker::Picker::halfblocks(),
        crate::tiles::Tiles::offline(dir.path().into()),
        None,
    );
    render(|f| draw(f, app, &mut map, theme))
}

fn screen(app: &App) -> String {
    screen_with(app, Theme::Hacker)
}

fn normal(app: &App) -> String {
    screen_with(app, Theme::Normal)
}

/// A thread message: its header line (time and sender), the text on the line below.
fn below(s: &str, head: &str, body: &str) -> bool {
    s.lines().collect::<Vec<_>>().windows(2).any(|w| w[0].contains(head) && w[1].contains(body))
}

fn nodes(n: usize) -> Vec<Node> {
    (0..n)
        .map(|i| Node {
            prefix: format!("{i:012x}"),
            name: format!("node{i}"),
            kind: NodeKind::Chat,
            pos: None,
            ..Default::default()
        })
        .collect()
}

fn public(text: &str) -> Record {
    Record::Msg(Msg {
        ts: 0,
        conv: "public".into(),
        from: "Bob".into(),
        text: text.into(),
        outgoing: false,
        ack: None, via: None,
    })
}

fn sent(text: &str) -> Msg {
    Msg {
        ts: 0,
        conv: "a4cb8fcbd941".into(),
        from: "me".into(),
        text: text.into(),
        outgoing: true,
        ack: Some("01020304".into()),
        via: None,
    }
}

/// "hello" from Bob on the public channel, relayed by a saved repeater then an unknown one.
fn relayed_app() -> App {
    use crate::history::Via;
    let Record::Msg(hello) = public("hello") else { unreachable!() };
    let via = Some(Via { hops: 2, relays: vec!["ab".into(), "cd".into()], snr: Some(5.5) });
    let mut app = App::new("x", vec![Record::Msg(Msg { via, ..hello })]);
    let node = |prefix: &str, name: &str, kind| Node {
        prefix: prefix.into(),
        key: prefix.into(),
        name: name.into(),
        kind,
        ..Default::default()
    };
    app.apply(FromRadio::Nodes(vec![
        node("ab1100000000", "Pier", NodeKind::Repeater),
        node("0b0b00000000", "Bob", NodeKind::Chat),
    ]));
    app
}

#[test]
fn a_channel_message_tells_the_way_it_came() {
    let mut app = relayed_app();
    assert!(below(&normal(&app), "Bob  2 hops, 5.5 dB ", "hello"), "{}", normal(&app));
    assert!(below(&screen(&app), "<Bob>  [2 HOPS, 5.5 dB]", "hello"), "{}", screen(&app));
    app.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
    assert!(normal(&app).contains("Bob  2 hops, 5.5 dB: Pier > cd"), "{}", normal(&app));
    app.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
    assert!(!normal(&app).contains("Pier > cd"), "p again hides the relays");
}

#[test]
fn the_card_of_a_person_shows_their_first_relays() {
    let mut app = relayed_app();
    app.key(KeyEvent::new(KeyCode::Char('2'), KeyModifiers::NONE));
    let s = normal(&app);
    assert!(s.contains("FIRST RELAYS") && s.contains("  1  Pier"), "{s}");
}

#[test]
fn banner_shows_connected() {
    let mut app = App::new("MeshCore-bbok", vec![]);
    app.apply(FromRadio::Link(Link::Connected("MeshCore-bbok".into())));
    app.apply(FromRadio::Battery(Battery {
        pct: 87,
        mv: 3980,
        used_kb: Some(12),
        total_kb: Some(1024),
    }));
    app.apply(FromRadio::Nodes(nodes(12)));
    assert!(screen(&app)
        .contains(">> LINK ESTABLISHED :: MeshCore-bbok :: MESHCORE :: PWR ▮▮▮▮▮▮▮▯ 87% :: 12 NODES"));
}

#[test]
fn banner_shows_searching() {
    let s = screen(&App::new("MeshCore-bbok", vec![]));
    assert!(
        s.contains(">> CONNECTING TO MeshCore-bbok OVER BLUETOOTH") && s.contains("IS A PHONE CONNECTED TO IT?"),
        "{s}"
    );
}

#[test]
fn banner_tells_each_step_of_the_search() {
    let mut app = App::new(crate::radio::ANY_RADIO, vec![]);
    assert!(normal(&app).contains("Searching for a radio: USB, then Bluetooth"));
    app.link = Link::Searching("/dev/ttyACM0".into());
    assert!(normal(&app).contains("Opening /dev/ttyACM0 (USB)"));
    app.link = Link::Waiting(std::time::Instant::now() + std::time::Duration::from_millis(4500));
    let s = normal(&app);
    let spins = |s: &str, text: &str| ['|', '/', '-', '\\'].iter().any(|c| s.contains(&format!("{text} {c}")));
    assert!(spins(&s, "No radio reached (is a phone connected to it?) - next try in 5 s"), "{s}");
    assert!(spins(&screen(&app), ":: RETRY IN 5 S"));
    app.link = Link::Lost("timeout".into());
    assert!(spins(&normal(&app), "Link lost: timeout - retrying"));
    assert!(spins(&screen(&app), ">> LINK LOST :: timeout :: RETRYING"));
}

#[test]
fn banner_shows_notice() {
    let mut app = App::new("MeshCore-bbok", vec![]);
    app.notice = Some("Not connected, message not sent".into());
    assert!(screen(&app).contains(">> ERR :: Not connected, message not sent"));
}

#[test]
fn thread_shows_ack_state() {
    let mut app = App::new("x", vec![Record::Msg(sent("hello"))]);
    app.chat = "a4cb8fcbd941".into();
    assert!(screen(&app).contains("[TX]"));
    app.apply(FromRadio::Record(Record::Ack {
        tag: "01020304".into(),
    }));
    let s = screen(&app);
    assert!(s.contains("hello") && s.contains("[ACK]"), "{s}");
}

#[test]
fn lines_look_like_irc() {
    let s = screen(&App::new("x", vec![public("hi")]));
    assert!(below(&s, "] <Bob>", "> hi"), "{s}");
}

#[test]
fn my_messages_carry_my_node_name() {
    // Over USB the link is named after the port: the name comes from the radio.
    let mut app = radio_app();
    app.apply(FromRadio::Link(Link::Connected("/dev/ttyACM0".into())));
    app.apply(FromRadio::Record(Record::Msg(sent("hello"))));
    app.tab = Tab::Chats;
    app.chat = "a4cb8fcbd941".into();
    assert!(below(&screen(&app), "<bbok>", "hello"));
}

#[test]
fn long_message_wraps_instead_of_being_cut() {
    let app = App::new("x", vec![public(&format!("{} END", "x".repeat(110)))]);
    assert!(screen(&app).contains("END"));
}

#[test]
fn older_messages_are_reachable_by_scrolling() {
    let mut app = App::new(
        "x",
        (1..=40).map(|i| public(&format!("msg{i:02}"))).collect(),
    );
    let s = screen(&app);
    assert!(below(&s, "<Bob>", "msg40") && !s.contains("msg01"), "{s}");
    for _ in 0..12 {
        app.key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));
    }
    assert!(screen(&app).contains("msg01"));
    for _ in 0..12 {
        app.key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
    }
    assert!(below(&screen(&app), "<Bob>", "msg40"));
}

#[test]
fn a_sender_name_has_the_color_of_its_map_marker() {
    let app = App::new("x", vec![]);
    let from = |from: &str, outgoing: bool| Msg { from: from.into(), outgoing, ack: None, via: None, ..sent("hi") };
    let name_fg = |msg: &Msg, theme| {
        let [head, _] = conversation::thread_line(&app, msg, "bbok", theme);
        let name = if msg.outgoing { "bbok" } else { msg.from.as_str() };
        head.spans.iter().find(|s| s.content.contains(name)).and_then(|s| s.style.fg)
    };
    // The tiles test pins name_color("Alice") to this RGB.
    assert_eq!(name_fg(&from("Alice", false), Theme::Normal), Some(Color::Rgb(51, 204, 110)));
    assert_eq!(name_fg(&from("me", true), Theme::Normal), Some(CYAN), "mine");
    assert_eq!(name_fg(&from("Alice", false), Theme::Hacker), strong(Theme::Hacker).fg, "all green");
}

#[test]
fn my_messages_have_a_bar_on_the_left() {
    let mut app = App::new("x", vec![public("bonjour"), Record::Msg(Msg { conv: "public".into(), ack: None, via: None, ..sent("hello") })]);
    app.chat = "public".into();
    for s in [normal(&app), screen(&app)] {
        // Mine: the bar in the margin, on both lines. The other's: a blank margin.
        assert!(below(&s, "│▌ ", "│▌ > hello"), "{s}");
        assert!(s.contains("│  > bonjour"), "{s}");
    }
}

#[test]
fn my_messages_lie_on_a_band() {
    let mut app = App::new("x", vec![public("bonjour"), Record::Msg(Msg { conv: "public".into(), ack: None, via: None, ..sent("hello") })]);
    app.chat = "public".into();
    for theme in [Theme::Normal, Theme::Hacker] {
        let dir = tempfile::tempdir().unwrap();
        let mut map = MapState::new(
            ratatui_image::picker::Picker::halfblocks(),
            crate::tiles::Tiles::offline(dir.path().into()),
            None,
        );
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        terminal.draw(|f| draw(f, &app, &mut map, theme)).unwrap();
        let buf = terminal.backend().buffer();
        let row = |text: &str| {
            (0..30)
                .find(|&y| (0..100).map(|x| buf[(x, y)].symbol()).collect::<String>().contains(text))
                .unwrap()
        };
        // Across the whole panel, up to its right border, on both lines of my message only.
        let bg = |y| buf[(97, y)].bg;
        let band = bg(row("> hello"));
        assert_eq!(bg(row("> hello") - 1), band, "{theme:?}");
        assert_ne!(bg(row("> bonjour")), band, "{theme:?}");
        assert_ne!(bg(row("> bonjour") - 1), band, "{theme:?}");
    }
}

#[test]
fn status_of_a_long_message_stays_visible() {
    let long = Msg {
        ack: Some("01".into()),
        via: None,
        ..sent(&"y".repeat(110))
    };
    let mut app = App::new(
        "x",
        vec![Record::Msg(long), Record::Ack { tag: "01".into() }],
    );
    app.chat = "a4cb8fcbd941".into();
    assert!(screen(&app).contains("[ACK]"));
}

#[test]
fn end_of_a_long_input_stays_visible() {
    let mut app = App::new("x", vec![]);
    app.input = format!("{}TAIL", "z".repeat(110));
    let s = screen(&app);
    assert!(s.contains("TAIL") && s.contains("root@mesh:~$"), "{s}");
}

#[test]
fn map_title_shows_the_radar_and_the_selected_node() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::SelfPos(Some(crate::geo::Pos {
        lat: 44.8,
        lon: -0.6,
    })));
    let alice = crate::geo::Pos {
        lat: 44.8207,
        lon: -0.6,
    };
    app.apply(FromRadio::Nodes(vec![Node {
        prefix: "01".into(),
        name: "Alice".into(),
        kind: NodeKind::Chat,
        pos: Some(alice),
        ..Default::default()
    }]));
    app.tab = Tab::Map;
    let s = screen(&app);
    assert!(
        s.contains("[ RADAR :: ") && s.contains("[ NODE :: Alice ]") && s.contains("2.3km"),
        "{s}"
    );
}

#[test]
fn coordinates_read_like_a_gps() {
    assert_eq!(coord(44.8267, -0.5571), "44.8267N 0.5571W");
    assert_eq!(coord(-33.9, 151.2), "33.9000S 151.2000E");
}

#[test]
fn map_credits_openstreetmap() {
    let mut app = App::new("x", vec![]);
    app.tab = Tab::Map;
    assert!(screen(&app).contains("(c) OpenStreetMap contributors"));
}

#[test]
fn nodes_show_id_name_and_type() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::Nodes(vec![Node {
        prefix: "a4cb8fcbd941".into(),
        name: "Relay-Bdx".into(),
        kind: NodeKind::Repeater,
        pos: None,
        ..Default::default()
    }]));
    app.tab = Tab::Contacts;
    app.filter = Filter::Repeaters;
    let s = screen(&app);
    assert!(
        s.contains("[ NODES (1) ]") && s.contains("a4cb8f    Relay-Bdx") && s.contains("RPT"),
        "{s}"
    );
}

#[test]
fn a_name_with_an_emoji_keeps_the_columns_aligned() {
    let mut app = App::new("x", vec![]);
    let relay = |prefix: &str, name: &str| Node {
        prefix: prefix.into(),
        name: name.into(),
        kind: NodeKind::Repeater,
        pos: None,
        ..Default::default()
    };
    app.apply(FromRadio::Nodes(vec![
        relay("aaaaaaaaaaaa", "🐱 SHA-40-GMD"),
        relay("bbbbbbbbbbbb", "33CSTR-REP-NASH"),
    ]));
    app.tab = Tab::Contacts;
    app.filter = Filter::Repeaters;
    let dir = tempfile::tempdir().unwrap();
    let mut map = MapState::new(
        ratatui_image::picker::Picker::halfblocks(),
        crate::tiles::Tiles::offline(dir.path().into()),
        None,
    );
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    terminal
        .draw(|f| draw(f, &app, &mut map, Theme::Hacker))
        .unwrap();
    let buf = terminal.backend().buffer();
    // Column of "RPT" on each row that has it, counted in terminal cells, in the list (42
    // cells wide).
    let columns: Vec<u16> = (0..30)
        .filter_map(|y| {
            (0..40).find(|&x| {
                buf[(x, y)].symbol() == "R"
                    && buf[(x + 1, y)].symbol() == "P"
                    && buf[(x + 2, y)].symbol() == "T"
            })
        })
        .collect();
    assert_eq!(columns.len(), 2, "{columns:?}");
    assert_eq!(columns[0], columns[1]);
}

fn relay_app() -> App {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::SelfPos(Some(crate::geo::Pos {
        lat: 44.80,
        lon: -0.60,
    })));
    let heard = (chrono::Utc::now().timestamp() - 300) as u32;
    let relay = Node {
        prefix: "5545fc8a91d2".into(),
        name: "33EYSI".into(),
        kind: NodeKind::Repeater,
        pos: Some(crate::geo::Pos {
            lat: 44.86,
            lon: -0.52,
        }),
        heard,
        path_len: 2,
        path: vec![0x3f, 0x12],
        ..Default::default()
    };
    app.apply(FromRadio::Nodes(vec![relay]));
    app.tab = Tab::Map;
    app.filter = Filter::Repeaters;
    app
}

#[test]
fn card_shows_a_repeater() {
    let s = screen(&relay_app());
    for want in [
        "[ NODE :: 33EYSI ]",
        "REPEATER",
        "2 HOPS (3f > 12)",
        "5 MIN AGO",
        "[P] PING",
    ] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
}

#[test]
fn the_sweep_key_shows_in_the_hacker_look_only() {
    let app = relay_app();
    assert!(screen(&app).contains("[S] SWEEP"));
    assert!(!normal(&app).contains(" s "), "{}", normal(&app));
}

#[test]
fn card_shows_the_ping_result() {
    let mut app = relay_app();
    let pong = crate::app::Ping::Pong {
        rtt_ms: 1800,
        snr: 6.2,
        battery_mv: 4100,
        uptime: 3 * 86400,
        noise: -112,
    };
    app.apply(FromRadio::Pong {
        prefix: "5545fc8a91d2".into(),
        ping: pong,
    });
    let s = screen(&app);
    for want in ["PONG", "1.8 s", "4.10 V", "-112 dBm", "3 D 0 H"] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
    app.apply(FromRadio::Pong {
        prefix: "5545fc8a91d2".into(),
        ping: crate::app::Ping::Failed("timeout".into()),
    });
    assert!(screen(&app).contains("TIMEOUT"));
    app.apply(FromRadio::Pong {
        prefix: "5545fc8a91d2".into(),
        ping: crate::app::Ping::Failed("login refused".into()),
    });
    let s = screen(&app);
    assert!(s.contains("LOGIN REFUSED") && !s.contains("TIMEOUT"), "{s}");
}

#[test]
fn chats_tab_lists_the_conversations_with_their_last_message() {
    let mut app = App::new("x", vec![public("hi all")]);
    app.apply(FromRadio::Nodes(nodes(1)));
    app.apply(FromRadio::Record(Record::Msg(Msg {
        conv: "000000000000".into(),
        ..sent("see you")
    })));
    let s = screen(&app);
    for want in ["[ COMMS (2) ]", "#PUBLIC", "Bob: hi all", "node0", "me: see you"] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
    let s = normal(&app);
    assert!(s.contains("Chats (2)") && s.contains("# Public"), "{s}");
}

#[test]
fn the_tab_bar_names_the_four_tabs_and_counts_unread() {
    let mut app = App::new("x", vec![]);
    let s = normal(&app);
    assert!(s.contains("1 Chats") && s.contains("2 Contacts") && s.contains("3 Map") && s.contains("4 Device"), "{s}");
    app.tab = Tab::Map;
    app.apply(FromRadio::Record(public("hello")));
    assert!(normal(&app).contains("1 Chats (1)"));
    assert!(screen(&app).contains("1 CHATS (1)"));
}

#[test]
fn the_device_tab_shows_the_console_under_the_card() {
    let mut app = radio_app();
    app.tab = Tab::Device;
    let s = normal(&app);
    assert!(s.contains(": commands") && s.contains("Console") && s.contains("help lists them"), "{s}");
    app.console = true;
    app.log = vec!["> set tx 40".into(), "ERR  TX power: -9 to 22 dBm".into()];
    app.command = "set tx 20".into();
    app.command_at = app.command.len();
    let s = normal(&app);
    assert!(s.contains("> set tx 40") && s.contains("ERR  TX power: -9 to 22 dBm"), "{s}");
    assert!(s.contains("> set tx 20_") && s.contains("Enter run"), "{s}");
    // The cursor inside the line moves no letter.
    app.command_at = 3;
    let s = normal(&app);
    assert!(s.contains("> set tx 20 ") && !s.contains("20_"), "{s}");
}

#[test]
fn device_tab_shows_my_radio_or_waits_for_it() {
    let mut app = radio_app();
    app.tab = Tab::Device;
    let s = normal(&app);
    assert!(s.contains("My radio: bbok") && s.contains("869.525 MHz"), "{s}");
    assert!(s.contains("advert to all") && !s.contains("SENT"), "{s}");
    app.apply(FromRadio::Advert {
        flood: false,
        error: None,
    });
    assert!(normal(&app).contains("SENT   TO NEIGHBOURS"));
    let mut app = App::new("x", vec![]);
    app.tab = Tab::Device;
    assert!(normal(&app).contains("No radio connected yet"));
    // The pairing shows without a radio too.
    app.apply(FromRadio::Pairing(Pairing::Pin("MeshCore-bbok".into())));
    app.pin = "123".into();
    let s = normal(&app);
    assert!(s.contains("PIN    Type the PIN shown on the screen of MeshCore-bbok"), "{s}");
    assert!(s.contains("       > 123_") && s.contains("Esc: cancel"), "{s}");
    app.apply(FromRadio::Pairing(Pairing::Paired("MeshCore-bbok".into(), 0)));
    assert!(normal(&app).contains("PAIR   PAIRED MeshCore-bbok"));
}

#[test]
fn cells_counts_an_emoji_with_its_variation_selector_as_two() {
    use unicode_width::UnicodeWidthStr;
    // As the terminal draws them: U+FE0F makes these two emoji two cells wide.
    for name in ["64-\u{2694}\u{FE0F}Chevalier", "\u{1F6F0}\u{FE0F} LANTEGIA-6", "Dagobert64\u{1F537}"] {
        assert_eq!(cells(name, 14).width(), 14, "{name}");
    }
}

#[test]
fn card_helpers() {
    assert_eq!(
        [age(30), age(300), age(3 * 3600 + 5), age(2 * 86400)],
        ["JUST NOW", "5 MIN AGO", "3 H AGO", "2 D AGO"]
    );
    assert_eq!(
        [route(-1, &[]), route(0, &[]), route(2, &[0x3f, 0x12])],
        ["FLOOD", "DIRECT", "2 HOPS (3f > 12)"]
    );
    assert_eq!(
        [
            uptime(3 * 86400 + 4 * 3600),
            uptime(5 * 3600 + 12 * 60),
            uptime(720)
        ],
        ["3 D 4 H", "5 H 12 MIN", "12 MIN"]
    );
}

#[test]
fn normal_banner_is_plain_english() {
    let mut app = App::new("MeshCore-bbok", vec![]);
    let s = normal(&app);
    // The clock, up right, as in the Hacker look.
    let top = s.lines().next().unwrap_or_default();
    let is_time = |w: &str| w.len() == 8 && w.as_bytes()[2] == b':' && w.as_bytes()[5] == b':';
    assert!(top.split_whitespace().any(is_time), "{top}");
    let spins = ['|', '/', '-', '\\'].iter().any(|c| s.contains(&format!("Trying MeshCore-bbok over Bluetooth {c} (is a phone")));
    assert!(spins, "a turning bar while searching: {s}");
    app.apply(FromRadio::Link(Link::Connected("MeshCore-bbok".into())));
    app.apply(FromRadio::Battery(Battery {
        pct: 87,
        mv: 3980,
        used_kb: Some(12),
        total_kb: Some(1024),
    }));
    app.apply(FromRadio::Nodes(nodes(12)));
    let s = normal(&app);
    assert!(
        s.contains("Connected to MeshCore-bbok (MeshCore) - battery 87 % ▮▮▮▮▮▮▮▯ - 12 contacts")
            && !s.contains(">>"),
        "{s}"
    );
}

#[test]
fn normal_thread_and_prompt() {
    let mut app = App::new("x", vec![Record::Msg(sent("hello"))]);
    app.chat = "a4cb8fcbd941".into();
    let s = normal(&app);
    assert!(
        below(&s, " me", "hello  \u{2713}")
            && s.contains("> ")
            && !s.contains("root@mesh"),
        "{s}"
    );
    app.apply(FromRadio::Record(Record::Ack {
        tag: "01020304".into(),
    }));
    assert!(normal(&app).contains("hello  \u{2713}\u{2713}"));
}

#[test]
fn normal_panels_are_plain() {
    let mut app = relay_app();
    let s = normal(&app);
    for want in [" Map ", "Node: 33EYSI", "REPEATER"] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
    assert!(!s.contains("RADAR"), "{s}");
    app.tab = Tab::Contacts;
    let s = normal(&app);
    for want in ["Contacts (1)", "repeater", "Node: 33EYSI"] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
    assert!(!s.contains("[ NODES"), "{s}");
}

#[test]
fn menu_offers_both_looks() {
    let s = render(|f| draw_menu(f, Theme::Normal, false));
    assert!(s.contains("▶ Normal") && s.contains("Hacker"), "{s}");
    assert!(render(|f| draw_menu(f, Theme::Hacker, false)).contains("▶ Hacker"));
    assert!(render(|f| draw_menu(f, Theme::Hacker, true)).contains("> Hacker"));
}

#[test]
fn menu_keys() {
    assert_eq!(
        menu_key(Theme::Normal, KeyCode::Down),
        Menu::Choose(Theme::Hacker)
    );
    assert_eq!(
        menu_key(Theme::Hacker, KeyCode::Up),
        Menu::Choose(Theme::Normal)
    );
    assert_eq!(
        menu_key(Theme::Hacker, KeyCode::Enter),
        Menu::Start(Theme::Hacker)
    );
    assert_eq!(menu_key(Theme::Normal, KeyCode::Char('q')), Menu::Quit);
    assert_eq!(menu_key(Theme::Normal, KeyCode::Esc), Menu::Quit);
}

#[test]
fn battery_gauge() {
    assert_eq!(
        [gauge(0, false), gauge(87, false), gauge(100, false)],
        ["▯▯▯▯▯▯▯▯", "▮▮▮▮▮▮▮▯", "▮▮▮▮▮▮▮▮"]
    );
    assert_eq!(
        gauge(87, true),
        "[#######-]",
        "the Linux console has no such blocks"
    );
    assert_eq!([khz(250_000), khz(62_500)], ["250", "62.5"]);
}

fn radio_app() -> App {
    let mut app = App::new("MeshCore-bbok", vec![]);
    app.apply(FromRadio::Link(Link::Connected("MeshCore-bbok".into())));
    app.apply(FromRadio::Battery(Battery {
        pct: 87,
        mv: 3980,
        used_kb: Some(12),
        total_kb: Some(1024),
    }));
    app.apply(FromRadio::SelfPos(Some(crate::geo::Pos {
        lat: 44.8267,
        lon: -0.5571,
    })));
    app.apply(FromRadio::MyRadio(MyRadio {
        prefix: "abcdef012345".into(),
        name: "bbok".into(),
        model: Some("ThinkNode M5".into()),
        version: Some("v1.18.0".into()),
        build: Some("12-Oct-2026".into()),
        freq_khz: 869_525,
        bw_hz: 250_000,
        sf: 11,
        cr: 5,
        tx_power: 22,
        max_tx_power: 22,
        shares_position: true,
        telemetry: false,
        path_hash: None,
        gps: Some(false),
        gps_switch: None,
        preset: None,
        region: Some(Some("fr-33".into())),
    }));
    app.apply(FromRadio::Nodes(nodes(11)));
    app.selected = 0;
    app.tab = Tab::Contacts;
    // My radio is listed with the All filter only.
    app.filter = Filter::All;
    app
}

#[test]
fn card_for_my_radio() {
    let s = screen(&radio_app());
    let want = [
        "RADIO :: bbok",
        "ThinkNode M5",
        "v1.18.0",
        "BAT    3.98 V ",
        "12 / 1024 KB",
        "869.525 MHz",
        "BW 250 kHz SF 11 CR 5",
        "22 dBm (max 22)",
        "REGION fr-33",
        "ADVERT POSITION SHARED",
        "GPS    OFF",
        "NODES  11",
        "LINK",
    ];
    for w in want {
        assert!(s.contains(w), "{w} missing in\n{s}");
    }
    assert!(normal(&radio_app()).contains("My radio: bbok"));
}

#[test]
fn card_says_when_the_gps_switch_keeps_the_gps_off() {
    let mut app = radio_app();
    app.apply(FromRadio::MyRadio(MyRadio {
        name: "bbok".into(),
        gps: Some(true),
        gps_switch: Some(false),
        ..Default::default()
    }));
    let s = screen(&app);
    assert!(s.contains("GPS    OFF (SWITCH)"), "missing in\n{s}");
}

#[test]
fn my_radio_row_in_both_looks() {
    // My radio knows its position: the satellite, its U+FE0F drawn as a space (ascii_safe).
    assert!(screen(&radio_app()).contains("abcdef \u{1f6f0}  bbok"));
    assert!(normal(&radio_app()).contains("◆ \u{1f6f0}  bbok"));
}

#[test]
fn chats_panels_ask_for_a_channel_name_and_before_a_delete() {
    let mut app = App::new("x", vec![]);
    app.new_channel = Some("test".into());
    let s = normal(&app);
    for want in ["New channel", "Name: #test_", "Enter join", "Esc cancel"] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
    assert!(!s.contains("quit"), "{s}");
    app.new_channel = None;
    app.channels.insert("channel:2".into(), "#test".into());
    app.delete = Some("channel:2".into());
    let s = screen(&app);
    for want in ["[ PURGE ]", "Delete # test?", "Erases its messages; the radio leaves it.", "[Y] CONFIRM"] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
}

#[test]
fn the_map_tab_has_a_legend_under_the_card() {
    let mut app = App::new("x", vec![]);
    app.tab = Tab::Map;
    let s = normal(&app);
    for want in ["Legend", "Me      ▼ Selected", "own color", "■ <5 d ■ <10 d ■ <20 d ■ more"] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
    let s = screen(&app);
    for want in ["[ KEY ]", "○ CLI  □ RPT  ◇ ROOM  △ SNS", "■ <1 H  ■ <1 D  ■ OLDER", "FLOOD: ROUTE"] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
    let s = console(app, Theme::Normal);
    assert!(s.contains("+ me   A: a node's initial"), "{s}");
}

#[test]
fn footer_lists_the_keys() {
    let mut app = App::new("x", vec![]);
    assert!(screen(&app).contains("[1-4] TABS"));
    let s = normal(&app);
    assert!(s.contains(" p via") && s.contains(" q quit"), "{s}");
    app.tab = Tab::Map;
    let s = normal(&app);
    assert!(s.contains(" +/- zoom") && s.contains(" [ ] node"), "{s}");
    app.tab = Tab::Chats;
    app.typing = true;
    let s = normal(&app);
    assert!(s.contains(" Esc leave input") && !s.contains("quit"), "{s}");
}

#[test]
fn boot_sequence_ends_ready() {
    let first = render(|f| draw_boot(f, std::time::Duration::ZERO));
    assert!(
        first.contains("Initializing LoRa mesh stack") && !first.contains("READY"),
        "{first}"
    );
    let last = render(|f| draw_boot(f, BOOT));
    assert!(
        last.contains(">> READY :: 73") && !last.contains("Decrypting"),
        "{last}"
    );
}

// ===============================================================
//  LINUX CONSOLE (ASCII GLYPHS, NO IMAGES)
// ===============================================================

fn console(mut app: App, theme: Theme) -> String {
    app.ascii = true;
    screen_with(&app, theme)
}

#[test]
fn console_names_lose_their_emoji_but_keep_their_accents() {
    assert_eq!(ascii_safe("🐱 SHA-40 Réseau", true), "? SHA-40 Réseau");
    assert_eq!(ascii_safe("🐱 cat", false), "🐱 cat");
}

#[test]
fn what_konsole_draws_narrower_than_ratatui_counts_is_replaced() {
    use unicode_width::UnicodeWidthStr;
    // Measured in Konsole 26.08: one cell each, where unicode-width counts two.
    assert_eq!(ascii_safe("@[Ghost] 👋🏼✌🏼", false), "@[Ghost] 👋✌");
    assert_eq!(ascii_safe("⛺ 44 Taniere 𝍎𝌆 ☰ ⚊", false), "⛺ 44 Taniere ≡≡ ≡ ≡");
    assert_eq!("≡".width(), 1);
    // U+FE0F: Konsole misses cells when it redraws a row that has one. A one-cell emoji keeps
    // its two cells with a space; a two-cell one just drops it; ZWJ sequences and keycaps keep it.
    assert_eq!(ascii_safe("☁\u{fe0f} 6°C ➡\u{fe0f}E", false), "☁  6°C ➡ E");
    assert_eq!(ascii_safe("🔶\u{fe0f}x", false), "🔶x");
    assert_eq!(ascii_safe("🏳\u{fe0f}\u{200d}🌈 1\u{fe0f}\u{20e3}", false), "🏳\u{fe0f}\u{200d}🌈 1\u{fe0f}\u{20e3}");
    assert_eq!("☁\u{fe0f}".width(), ascii_safe("☁\u{fe0f}", false).width());
}

#[test]
fn console_uses_plain_boxes_and_ascii_marks() {
    let s = console(radio_app(), Theme::Normal);
    assert!(s.contains("┌") && !s.contains("╭"), "{s}");
    assert!(
        s.contains("> * @  bbok") && !s.contains("▶") && !s.contains("◆"),
        "{s}"
    );
    assert!(s.contains("battery 87 % [#######-]"), "{s}");
}

#[test]
fn console_message_text_is_safe() {
    let msg = Record::Msg(Msg {
        ts: 0,
        conv: "public".into(),
        from: "Bob 🐱".into(),
        text: "hi 🐱".into(),
        outgoing: false,
        ack: None, via: None,
    });
    let s = console(App::new("x", vec![msg]), Theme::Hacker);
    assert!(below(&s, "<Bob ?>", "hi ?"), "{s}");
    let mut app = App::new("x", vec![]);
    let cat = Node {
        prefix: "01".into(),
        name: "🐱 Cat".into(),
        ..Default::default()
    };
    app.apply(FromRadio::Nodes(vec![cat]));
    app.chat = "01".into();
    let s = console(app, Theme::Hacker);
    assert!(s.contains("COMMS // ? Cat") && !s.contains('🐱'), "{s}");
}

#[test]
fn console_map_is_a_radar_of_letters() {
    let mut app = App::new("x", vec![]);
    let me = crate::geo::Pos {
        lat: 44.80,
        lon: -0.60,
    };
    app.apply(FromRadio::SelfPos(Some(me)));
    let north = crate::geo::Pos {
        lat: 44.82,
        lon: -0.60,
    };
    let relay = Node {
        prefix: "01".into(),
        name: "Quebec".into(),
        kind: NodeKind::Repeater,
        pos: Some(north),
        ..Default::default()
    };
    app.apply(FromRadio::Nodes(vec![relay]));
    app.tab = Tab::Map;
    let s = console(app, Theme::Normal);
    // The radar is the left panel: the first 68 columns of the 100-column test screen, above
    // the keys line.
    let radar: Vec<String> = s
        .lines()
        .take(29)
        .map(|line| line.chars().take(68).collect())
        .collect();
    let row_of = |mark: char| radar.iter().position(|line| line.contains(mark));
    let (me_row, relay_row) = (row_of('+'), row_of('Q'));
    assert!(me_row.is_some() && relay_row.is_some(), "{s}");
    assert!(
        relay_row < me_row,
        "the node to the north is drawn above me:\n{s}"
    );
    assert!(s.contains("1 cell = "), "a scale:\n{s}");
    assert!(!s.contains("OpenStreetMap"), "no tiles, no credit:\n{s}");
}

#[test]
fn the_map_panel_reports_its_size_in_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let mut map = MapState::new(
        ratatui_image::picker::Picker::halfblocks(),
        crate::tiles::Tiles::offline(dir.path().into()),
        None,
    );
    assert_eq!(map.size_px(), None);
    let mut app = App::new("x", vec![]);
    app.tab = Tab::Map;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    terminal
        .draw(|f| draw(f, &app, &mut map, Theme::Normal))
        .unwrap();
    let (w, h) = map.size_px().unwrap();
    assert!(w > 0 && h > 0, "{w} x {h}");
}

#[test]
fn header_names_the_firmware() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::Firmware(Firmware::Meshtastic));
    app.apply(FromRadio::Link(Link::Connected("Meshtastic_d940".into())));
    let normal = screen_with(&app, Theme::Normal);
    assert!(normal.contains("Connected to Meshtastic_d940 (Meshtastic)"), "{normal}");
    let hacker = screen(&app);
    assert!(hacker.contains(">> LINK ESTABLISHED :: Meshtastic_d940 :: MESHTASTIC"), "{hacker}");
}

#[test]
fn cards_show_meshtastic_results() {
    let mut app = relay_app();
    app.apply(FromRadio::Pong {
        prefix: "5545fc8a91d2".into(),
        ping: crate::app::Ping::Trace {
            rtt_ms: 1500,
            hops: 2,
            snr: Some(4.5),
        },
    });
    let s = screen(&app);
    for want in ["TRACE", "1.5 s  2 HOPS", "SNR", "4.5 dB"] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
    app.apply(FromRadio::Pong {
        prefix: "5545fc8a91d2".into(),
        ping: crate::app::Ping::Trace {
            rtt_ms: 900,
            hops: 0,
            snr: None,
        },
    });
    let s = screen(&app);
    assert!(s.contains("0.9 s  DIRECT") && !s.contains("0 HOPS"), "{s}");
    let mut radio = radio_app();
    let me = MyRadio {
        preset: Some("EU_868 LONG_FAST".into()),
        freq_khz: 0,
        ..radio.me.clone().unwrap()
    };
    radio.apply(FromRadio::MyRadio(me));
    let s = screen(&radio);
    assert!(s.contains("EU_868 LONG_FAST") && !s.contains("MHz"), "{s}");
}

#[test]
fn recent_contacts_are_marked_in_the_list() {
    let now = chrono::Utc::now().timestamp();
    let node = |name: &str, ago: i64| Node {
        prefix: format!("{:012x}", name.len()),
        name: name.into(),
        heard: if ago < 0 { 0 } else { (now - ago) as u32 },
        ..Default::default()
    };
    let mut app = App::new("x", vec![]);
    // Different name lengths give different prefixes.
    app.apply(FromRadio::Nodes(vec![node("aa", 60), node("bbb", 7200), node("cccc", -1)]));
    app.tab = Tab::Contacts;
    let s = normal(&app);
    // The list is the left column; the card on the right names the selected node too.
    let line = |name: &str| {
        s.lines()
            .map(|l| l.chars().take(32).collect::<String>())
            .find(|l| l.contains(name))
            .unwrap()
    };
    assert!(line("aa").contains("●    aa"), "{s}");
    assert!(!line("bbb").contains('●'), "{s}");
    assert!(!line("cccc").contains('●'), "{s}");
    let h = screen(&app);
    assert!(h.lines().any(|l| l.contains("+   aa")), "{h}");
}

/// Whether the first cell of `text` on the test screen is bold.
fn is_bold(app: &App, theme: Theme, text: &str) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let mut map = MapState::new(
        ratatui_image::picker::Picker::halfblocks(),
        crate::tiles::Tiles::offline(dir.path().into()),
        None,
    );
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    terminal.draw(|f| draw(f, app, &mut map, theme)).unwrap();
    let buf = terminal.backend().buffer();
    let first: Vec<char> = text.chars().collect();
    for y in 0..30 {
        // Only the left column: the card on the right names the selected node too.
        for x in 0..32 - first.len() as u16 {
            if (0..first.len()).all(|i| buf[(x + i as u16, y)].symbol() == first[i].to_string()) {
                return buf[(x, y)].modifier.contains(Modifier::BOLD);
            }
        }
    }
    panic!("{text} not on screen");
}

#[test]
fn online_names_are_bold_in_the_lists() {
    let now = chrono::Utc::now().timestamp();
    let node = |prefix: &str, name: &str, ago: i64| Node {
        prefix: prefix.into(),
        name: name.into(),
        kind: NodeKind::Repeater,
        heard: (now - ago) as u32,
        ..Default::default()
    };
    let mut app = App::new("x", vec![]);
    // Heard 50 minutes ago: online (within the hour); two hours ago: not.
    app.apply(FromRadio::Nodes(vec![
        node("aaaaaaaaaaaa", "Online", 3000),
        node("bbbbbbbbbbbb", "Offline", 7200),
        node("cccccccccccc", "Alpha", 7200),
    ]));
    app.filter = Filter::Repeaters;
    // Alpha, first by name: the highlighted row is bold whatever its state.
    app.selected = 0;
    for theme in [Theme::Normal, Theme::Hacker] {
        app.tab = Tab::Contacts;
        assert!(is_bold(&app, theme, "Online"), "{theme:?}");
        assert!(!is_bold(&app, theme, "Offline"), "{theme:?}");
    }
    for (conv, text) in [("aaaaaaaaaaaa", "for Online"), ("bbbbbbbbbbbb", "for Offline")] {
        app.apply(FromRadio::Record(Record::Msg(Msg {
            conv: conv.into(),
            ..sent(text)
        })));
    }
    app.tab = Tab::Chats;
    assert!(is_bold(&app, Theme::Normal, "Online"));
    assert!(!is_bold(&app, Theme::Normal, "Offline"));
}

#[test]
fn contacts_tab_shows_the_filters_and_the_counts() {
    let now = chrono::Utc::now().timestamp();
    let mut app = App::new("x", vec![]);
    let mut ns = nodes(3);
    ns[0].heard = (now - 60) as u32;
    ns[1].kind = NodeKind::Repeater;
    app.apply(FromRadio::Nodes(ns));
    app.tab = Tab::Contacts;
    // People first: node0 (online) and node2; the repeater only under All.
    let s = normal(&app);
    for want in ["Contacts Favorites Repeaters All", "1 online - 1 offline - 2 total"] {
        assert!(s.contains(want), "{want} missing in\n{s}");
    }
    assert!(screen(&app).contains("CONTACTS FAVORITES REPEATERS ALL"));
    app.filter = Filter::All;
    assert!(normal(&app).contains("1 online - 2 offline - 3 total"));
    app.filter = crate::app::Filter::Repeaters;
    assert!(normal(&app).contains("0 online - 1 offline - 1 total"));
    app.filter = crate::app::Filter::Favorites;
    let s = normal(&app);
    assert!(s.contains("No favorites yet") && s.contains("0 total"), "{s}");
}

#[test]
fn the_card_marks_a_favorite() {
    let mut app = App::new("x", vec![]);
    let mut ns = nodes(1);
    ns[0].favorite = true;
    app.apply(FromRadio::Nodes(ns));
    app.tab = Tab::Contacts;
    assert!(screen(&app).contains("FAV    YES"));
}

#[test]
fn map_drops_the_erase_before_an_iterm2_image() {
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    let mut picker = ratatui_image::picker::Picker::halfblocks();
    picker.set_protocol_type(ratatui_image::picker::ProtocolType::Iterm2);
    let img = image::RgbaImage::from_pixel(80, 80, image::Rgba([1, 2, 3, 255]));
    let mut proto = picker.new_resize_protocol(image::DynamicImage::ImageRgba8(img));
    let area = Rect::new(0, 0, 8, 4);
    let mut buf = Buffer::empty(area);
    ratatui::widgets::StatefulWidget::render(
        ratatui_image::StatefulImage::default(),
        area,
        &mut buf,
        &mut proto,
    );
    let before = buf[(0, 0)].symbol().to_string();
    assert!(before.starts_with("\x1b[") && before.contains("X"), "the erase is there: {before:.40?}");
    map_panel::drop_erase(&mut buf, area);
    let after = buf[(0, 0)].symbol();
    assert!(after.starts_with("\x1b]1337;File=inline=1"), "{after:.40?}");
    assert!(before.ends_with(after), "the image itself is kept");
}

#[test]
fn map_drops_the_erase_before_a_sixel_image() {
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    let mut picker = ratatui_image::picker::Picker::halfblocks();
    picker.set_protocol_type(ratatui_image::picker::ProtocolType::Sixel);
    let img = image::RgbaImage::from_pixel(80, 80, image::Rgba([1, 2, 3, 255]));
    let mut proto = picker.new_resize_protocol(image::DynamicImage::ImageRgba8(img));
    let area = Rect::new(0, 0, 8, 4);
    let mut buf = Buffer::empty(area);
    ratatui::widgets::StatefulWidget::render(
        ratatui_image::StatefulImage::default(),
        area,
        &mut buf,
        &mut proto,
    );
    let before = buf[(0, 0)].symbol().to_string();
    assert!(before.starts_with("\x1b[") && before.contains("\x1bP"), "the erase is there: {before:.40?}");
    map_panel::drop_erase(&mut buf, area);
    let after = buf[(0, 0)].symbol();
    assert!(after.starts_with("\x1bP"), "{after:.40?}");
    assert!(before.ends_with(after), "the image itself is kept");
}

#[test]
fn a_channel_region_shows_in_the_list_and_the_title() {
    let mut app = App::new("x", vec![]);
    app.channels.insert("channel:1".into(), "#test".into());
    app.regions.insert("channel:1".into(), "fr-33".into());
    app.unread.insert("channel:1".into(), 2);
    let s = normal(&app);
    assert!(s.lines().any(|l| l.contains("# test") && l.contains("fr-33 2")), "{s}");
    app.chat = "channel:1".into();
    assert!(normal(&app).contains("# test - region fr-33"));
    assert!(screen(&app).contains("COMMS // # test [SCOPE fr-33]"));
    // The other channels show the radio's default region; a contact shows none.
    app.me = Some(MyRadio { region: Some(Some("fr".into())), ..Default::default() });
    app.chat = "public".into();
    let s = normal(&app);
    assert!(s.lines().any(|l| l.contains("# Public") && l.contains(" fr ")), "{s}");
    assert!(s.contains("# Public - region fr (default)"));
    assert!(screen(&app).contains("[SCOPE fr DEFAULT]"));
    app.chat = "a4cb8fcbd941".into();
    assert!(!normal(&app).contains("a4cb8fcbd941 - region"));
}

#[test]
fn a_long_contact_name_fills_the_wider_list() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::Nodes(vec![Node {
        prefix: "a4cb8fcbd941".into(),
        name: "Olivier Booklage Bordeaux".into(),
        kind: NodeKind::Chat,
        ..Default::default()
    }]));
    app.tab = Tab::Contacts;
    // 19 characters of the name in both looks, after the satellite's place; 12 and 10 used
    // to show.
    assert!(normal(&app).contains("Olivier Booklage Bo "), "{}", normal(&app));
    assert!(screen(&app).contains("Olivier Booklage Bo "), "{}", screen(&app));
}

#[test]
fn a_station_that_gave_its_position_gets_a_satellite() {
    let mut app = App::new("x", vec![]);
    app.apply(FromRadio::Nodes(vec![
        Node {
            prefix: "a4cb8fcbd941".into(),
            name: "Located".into(),
            pos: Some(crate::geo::Pos { lat: 44.84, lon: -0.58 }),
            ..Default::default()
        },
        Node { prefix: "b4cb8fcbd941".into(), name: "Nowhere".into(), ..Default::default() },
    ]));
    app.tab = Tab::Contacts;
    let s = normal(&app);
    // One satellite, on the row of the located station; the card names it too.
    let rows: Vec<&str> = s.lines().filter(|l| l.contains('\u{1f6f0}')).collect();
    assert!(rows.len() == 1 && rows[0].contains("Located"), "{s}");
    assert!(s.contains("       Nowhere"), "{s}");
    app.ascii = true;
    assert!(normal(&app).contains("@  Located"));
}

#[test]
fn a_time_from_another_day_shows_its_date() {
    let now = chrono::Utc::now().timestamp();
    assert_eq!(hhmm(now).len(), 5, "today: HH:MM");
    assert!(hhmm(now - 3 * 86_400).contains('/'), "another day: DD/MM HH:MM");
}

#[test]
fn a_header_opens_each_day_of_the_thread() {
    let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 5).unwrap();
    assert_eq!(day_label(today, today), "Today");
    assert_eq!(day_label(today.pred_opt().unwrap(), today), "Yesterday");
    assert_eq!(day_label(today - chrono::Days::new(3), today), "Monday 2 November 2026");

    let now = chrono::Utc::now().timestamp();
    let at = |ts, text: &str| Record::Msg(Msg { ts, conv: "public".into(), from: "Bob".into(), text: text.into(), outgoing: false, ack: None, via: None });
    let mut app = App::new("x", vec![at(now - 86_400, "hier"), at(now - 86_400 + 1, "encore"), at(now, "maintenant")]);
    app.chat = "public".into();
    let s = normal(&app);
    let row = |what: &str| s.lines().position(|l| l.contains(what)).unwrap_or_else(|| panic!("{what}: {s}"));
    assert!(row(" Yesterday ") < row("> hier") && row("> encore") < row(" Today ") && row(" Today ") < row("> maintenant"), "{s}");
    assert_eq!(s.matches(" Yesterday ").count(), 1, "{s}");
    assert!(screen(&app).contains(" [TODAY] "));
}

#[test]
fn a_late_stamped_message_does_not_bring_back_an_earlier_day() {
    let now = chrono::Utc::now().timestamp();
    let at = |ts, text: &str| Record::Msg(Msg { ts, conv: "public".into(), from: "Bob".into(), text: text.into(), outgoing: false, ack: None, via: None });
    let mut app = App::new("x", vec![at(now - 60, "first"), at(now - 86_400, "late"), at(now, "last")]);
    app.chat = "public".into();
    let s = normal(&app);
    assert_eq!(s.matches(" Today ").count(), 1, "{s}");
    assert!(!s.contains(" Yesterday "), "{s}");
}

#[test]
fn a_person_card_can_be_pinged_on_meshcore() {
    let mut app = App::new("x", vec![]);
    let m11 = Node { prefix: "a4cb8fcbd941".into(), name: "FR33M11".into(), kind: NodeKind::Chat, favorite: true, ..Default::default() };
    app.apply(FromRadio::Nodes(vec![m11]));
    app.tab = Tab::Contacts;
    app.filter = Filter::Favorites;
    assert!(screen(&app).contains("[P] PING"));
    app.apply(FromRadio::Pong { prefix: "a4cb8fcbd941".into(), ping: crate::radio::Ping::Trace { rtt_ms: 4200, hops: 2, snr: None } });
    assert!(screen(&app).contains("2 HOPS"), "{}", screen(&app));
}

#[test]
fn a_repeater_card_shows_its_info() {
    use crate::radio::Report;
    let mut app = App::new("x", vec![]);
    let rpt = Node { prefix: "cfff1d2abf16".into(), name: "BASTIDE".into(), kind: NodeKind::Repeater, ..Default::default() };
    app.apply(FromRadio::Nodes(vec![rpt]));
    app.tab = Tab::Contacts;
    app.filter = Filter::All;
    assert!(screen(&app).contains("[I] INFO  [T] TRACE"));
    let lines = vec![("OWNER".to_string(), "bbok".to_string()), ("VOLT".to_string(), "4.12 V".to_string())];
    app.apply(FromRadio::Report { prefix: "cfff1d2abf16".into(), title: "INFO", report: Report::Lines(lines) });
    let s = screen(&app);
    assert!(s.contains("-- INFO") && s.contains("OWNER  bbok") && s.contains("VOLT   4.12 V"), "{s}");
}
