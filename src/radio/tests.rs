//! radio/tests.rs
//! Tests of the radio conversions, of saving and of failure reports.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

use super::convert::*;
use super::session::*;
use super::*;
use meshcore_rs::events::{ChannelMessage, Contact, ContactMessage};
use std::collections::HashMap;

fn channel(text: &str) -> ChannelMessage {
    ChannelMessage {
        channel_idx: 0,
        path_len: 0,
        txt_type: 0,
        sender_timestamp: 1_700_000_000,
        text: text.into(),
        snr: None,
    }
}

fn direct() -> ContactMessage {
    ContactMessage {
        sender_prefix: [0xa4, 0xcb, 0x8f, 0xcb, 0xd9, 0x41],
        path_len: 0,
        txt_type: 0,
        sender_timestamp: 1_700_000_000,
        text: "hi".into(),
        snr: None,
        signature: None,
    }
}

fn contact(contact_type: u8, lat: i32, lon: i32) -> Contact {
    let mut public_key = [0u8; 32];
    public_key[..6].copy_from_slice(&[0xa4, 0xcb, 0x8f, 0xcb, 0xd9, 0x41]);
    Contact {
        public_key,
        contact_type,
        flags: 0,
        path_len: 0,
        out_path: vec![],
        adv_name: "Relay".into(),
        last_advert: 0,
        adv_lat: lat,
        adv_lon: lon,
        last_modification_timestamp: 0,
    }
}

#[test]
fn channel_text_is_sender_then_text() {
    let m = channel_msg(&channel("Alice: Salut"));
    assert_eq!(
        (
            m.conv.as_str(),
            m.from.as_str(),
            m.text.as_str(),
            m.outgoing
        ),
        (PUBLIC, "Alice", "Salut", false)
    );
}

#[test]
fn a_message_keeps_its_send_time_unless_the_clock_looks_wrong() {
    let now = chrono::Utc::now().timestamp();
    let hour_ago = (now - 3600) as u32;
    assert_eq!(sent_at(hour_ago), now - 3600);
    for wrong in [0, (now + 3600) as u32, (now - 8 * 86_400) as u32] {
        assert!((sent_at(wrong) - now).abs() <= 1, "{wrong}");
    }
    // A sender a minute ahead: not in the future.
    assert!(sent_at((now + 60) as u32) <= chrono::Utc::now().timestamp());
}

#[test]
fn channel_text_without_sender() {
    let m = channel_msg(&channel("no separator"));
    assert_eq!((m.from.as_str(), m.text.as_str()), ("?", "no separator"));
}

#[test]
fn other_channels_are_kept_apart() {
    let m = channel_msg(&ChannelMessage {
        channel_idx: 1,
        ..channel("Bob: yo")
    });
    assert_eq!(m.conv, "channel:1");
}

/// A channel packet as the radio hears it: channel hash, MAC (not checked), AES-128 blocks of
/// the timestamp, the text type and the zero-padded text.
fn group_packet(secret: &[u8; 16], ts: u32, text: &str) -> Vec<u8> {
    use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
    use sha2::{Digest, Sha256};
    let mut plain = ts.to_le_bytes().to_vec();
    plain.push(0);
    plain.extend_from_slice(text.as_bytes());
    plain.resize(plain.len().div_ceil(16) * 16, 0);
    let cipher = aes::Aes128::new(GenericArray::from_slice(secret));
    for block in plain.as_chunks_mut::<16>().0 {
        cipher.encrypt_block(GenericArray::from_mut_slice(block));
    }
    let mut packet = vec![Sha256::digest(secret)[0], 0xAA, 0xBB];
    packet.extend(plain);
    packet
}

#[test]
fn a_heard_channel_packet_is_read_with_its_channel_secret() {
    // The public channel's well-known secret.
    let public: [u8; 16] = [
        0x8b, 0x33, 0x87, 0xe9, 0xc5, 0xcd, 0xea, 0x6a, 0xc9, 0xe5, 0xed, 0xba, 0xa1, 0x15, 0xcd, 0x72,
    ];
    let packet = group_packet(&public, 1_700_000_000, "bbok: hello, a text longer than a block");
    assert_eq!(
        group_text(&packet, &public),
        Some((1_700_000_000, "bbok: hello, a text longer than a block".into()))
    );
    assert_eq!(group_text(&packet, &[7; 16]), None, "another channel's secret");
    assert_eq!(group_text(&packet[..20], &public), None, "not whole blocks");
}

#[test]
fn direct_message_uses_known_name() {
    let names = HashMap::from([("a4cb8fcbd941".to_string(), "Bob".to_string())]);
    let m = contact_msg(&direct(), &names);
    assert_eq!(
        (m.conv.as_str(), m.from.as_str(), m.text.as_str()),
        ("a4cb8fcbd941", "Bob", "hi")
    );
}

#[test]
fn direct_message_from_unknown_sender_uses_prefix() {
    assert_eq!(contact_msg(&direct(), &HashMap::new()).from, "a4cb8fcbd941");
}

#[test]
fn save_reports_history_failure_and_still_shows_the_record() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    // A directory cannot be opened for append.
    let err = save(dir.path(), &tx, Record::Ack { tag: "01".into() }).unwrap_err();
    assert!(err.is::<HistoryWriteFailed>(), "{err:#}");
    assert!(matches!(
        rx.try_recv(),
        Ok(FromRadio::Record(Record::Ack { .. }))
    ));
}

#[test]
fn failed_send_names_its_conversation() {
    let direct = ToRadio::SendDirect {
        prefix: "a4cb8fcbd941".into(),
        text: "hi".into(),
    }
    .failed("timeout".into());
    assert!(matches!(
        direct,
        FromRadio::SendFailed { conv, text, error }
            if conv == "a4cb8fcbd941" && text == "hi" && error == "timeout"
    ));
    let public = ToRadio::SendChannel { channel: 0, text: "yo".into(), region: None }.failed("x".into());
    assert!(
        matches!(public, FromRadio::SendFailed { conv, text, .. } if conv == PUBLIC && text == "yo")
    );
    let ping = ToRadio::Ping {
        key: "k".into(),
        prefix: "abc".into(),
        companion: false,
    }
    .failed("radio task stopped".into());
    assert!(
        matches!(ping, FromRadio::Pong { prefix, ping: Ping::Failed(_) } if prefix == "abc"),
        "a lost ping must not stay Waiting"
    );
}

#[test]
fn node_keeps_key_route_and_last_heard() {
    let c = Contact {
        path_len: 2,
        out_path: vec![0x3f, 0x12],
        last_advert: 100,
        last_modification_timestamp: 200,
        ..contact(2, 0, 0)
    };
    let n = Node::from(&c);
    assert_eq!(n.key, format!("a4cb8fcbd941{}", "0".repeat(52)));
    assert_eq!(
        (n.heard, n.path_len, n.path.clone()),
        (200, 2, vec![0x3f, 0x12])
    );
    let unsynced = Contact {
        last_modification_timestamp: 0,
        ..c
    };
    assert_eq!(
        Node::from(&unsynced).heard,
        100,
        "falls back on the advert time"
    );
}

#[test]
fn my_radio_from_self_and_device_info() {
    let mut public_key = [0u8; 32];
    public_key[..6].copy_from_slice(&[0xab, 0xcd, 0xef, 0x01, 0x23, 0x45]);
    let me = meshcore_rs::events::SelfInfo {
        name: "bbok".into(),
        public_key,
        radio_freq: 869_525,
        radio_bw: 250_000,
        sf: 11,
        cr: 5,
        tx_power: 22,
        max_tx_power: 22,
        adv_loc_policy: 1,
        ..Default::default()
    };
    let dev = meshcore_rs::events::DeviceInfoData {
        model: Some("ThinkNode M5".into()),
        version: Some("v1.18.0".into()),
        fw_build: Some("12-Oct-2026".into()),
        ..Default::default()
    };
    let r = my_radio(&me, Some(&dev));
    assert_eq!(
        (
            r.prefix.as_str(),
            r.name.as_str(),
            r.freq_khz,
            r.bw_hz,
            r.sf,
            r.cr
        ),
        ("abcdef012345", "bbok", 869_525, 250_000, 11, 5)
    );
    assert_eq!(
        (r.tx_power, r.max_tx_power, r.shares_position),
        (22, 22, true)
    );
    assert_eq!(
        (r.model.as_deref(), r.version.as_deref(), r.build.as_deref()),
        (Some("ThinkNode M5"), Some("v1.18.0"), Some("12-Oct-2026"))
    );
    let hidden = meshcore_rs::events::SelfInfo {
        adv_loc_policy: 0,
        ..me
    };
    assert!(!my_radio(&hidden, None).shares_position);
}

#[test]
fn battery_percent_follows_a_lipo_curve() {
    assert_eq!(lipo_percent(4200), 100);
    assert_eq!(lipo_percent(4300), 100, "on USB power");
    assert_eq!(lipo_percent(3840), 50);
    assert_eq!(lipo_percent(4000), 78, "meshcore-rs said 100");
    assert_eq!(lipo_percent(3930), 68);
    assert_eq!(lipo_percent(3270), 0);
    assert_eq!(lipo_percent(3000), 0);
}

#[test]
fn node_kind_and_missing_position() {
    let n = Node::from(&contact(2, 0, 0));
    assert_eq!(
        (n.prefix.as_str(), n.name.as_str(), n.kind, n.pos),
        ("a4cb8fcbd941", "Relay", NodeKind::Repeater, None)
    );
    assert_eq!(Node::from(&contact(3, 0, 0)).kind, NodeKind::Room);
    assert_eq!(Node::from(&contact(4, 0, 0)).kind, NodeKind::Sensor);
    assert_eq!(
        Node::from(&contact(1, 44_800_000, -600_000)).pos,
        Some(crate::geo::Pos {
            lat: 44.8,
            lon: -0.6
        })
    );
}

#[test]
fn classify_tells_the_firmwares_apart() {
    use super::link::{classify, MESHCORE_SERVICE, MESHTASTIC_SERVICE};
    assert_eq!(
        classify(Some("Meshtastic_d940"), &[MESHTASTIC_SERVICE]),
        Some(Firmware::Meshtastic)
    );
    assert_eq!(
        classify(Some("bbok_d940"), &[MESHTASTIC_SERVICE]),
        Some(Firmware::Meshtastic)
    );
    assert_eq!(
        classify(Some("MeshCore-bbok"), &[MESHCORE_SERVICE]),
        Some(Firmware::MeshCore)
    );
    assert_eq!(classify(Some("MeshCore-bbok"), &[]), Some(Firmware::MeshCore));
    assert_eq!(classify(Some("Nordic_UART"), &[MESHCORE_SERVICE]), None);
    assert_eq!(classify(None, &[]), None);
    // BlueZ keeps the services of the other firmware in its cache; the advertised name is
    // fresh, so it decides.
    assert_eq!(
        classify(Some("MeshCore-bbok"), &[MESHTASTIC_SERVICE]),
        Some(Firmware::MeshCore)
    );
}

#[test]
fn announce_sends_the_firmware_first() {
    let (tx, rx) = std::sync::mpsc::channel();
    announce(&tx, Firmware::Meshtastic, MyRadio::default(), None, "Meshtastic_d940");
    let got: Vec<FromRadio> = rx.try_iter().collect();
    assert!(matches!(got[0], FromRadio::Firmware(Firmware::Meshtastic)));
    assert!(matches!(got[1], FromRadio::MyRadio(_)));
    assert!(
        matches!(got.last(), Some(FromRadio::Link(Link::Connected(n))) if n == "Meshtastic_d940")
    );
}

#[test]
fn a_stale_bluetooth_cache_is_reported_when_nothing_else_connects() {
    use super::meshtastic::RepairNeeded;
    let repair = Some(RepairNeeded("Meshtastic_d940".into()).into());
    assert!(super::task::not_found(anyhow::anyhow!("timeout"), repair).is::<RepairNeeded>());
    assert!(!super::task::not_found(anyhow::anyhow!("timeout"), None).is::<RepairNeeded>());
}

#[test]
fn a_refused_serial_port_says_what_to_do() {
    use super::link::refusal;
    let denied = refusal("/dev/ttyACM0", "Failed to open serial port: Permission denied");
    assert!(denied.contains("/dev/ttyACM0") && denied.contains("group"));
    assert_eq!(refusal("/dev/ttyACM0", "busy"), "/dev/ttyACM0: busy");
}

#[test]
fn serial_ports_are_told_from_bluetooth_names() {
    use super::link::is_serial_port;
    assert!(is_serial_port("/dev/ttyACM0"));
    assert!(is_serial_port("COM3"));
    assert!(is_serial_port("COM12"));
    assert!(!is_serial_port("COM"));
    assert!(!is_serial_port("COMET-radio"));
    assert!(!is_serial_port("MeshCore-a1b2"));
}

#[test]
fn the_group_of_a_serial_port_is_read_from_etc_group() {
    use super::link::group_name;
    let etc_group = "root:x:0:\nuucp:x:14:alice\ndialout:x:20:bob\n";
    assert_eq!(group_name(etc_group, 14).as_deref(), Some("uucp"));
    assert_eq!(group_name(etc_group, 20).as_deref(), Some("dialout"));
    assert_eq!(group_name(etc_group, 99), None);
}

#[test]
fn device_matches_a_name_or_an_address_in_any_case() {
    use super::link::is_device;
    let addr = "AA:BB:CC:DD:EE:FF";
    assert!(is_device(None, Some("MeshCore-bbok"), addr));
    assert!(is_device(
        Some("meshcore-BBOK"),
        Some("MeshCore-bbok"),
        addr
    ));
    assert!(is_device(Some("aa:bb:cc:dd:ee:ff"), None, addr));
    assert!(!is_device(
        Some("MeshCore-other"),
        Some("MeshCore-bbok"),
        addr
    ));
}

#[test]
fn bit_0_of_the_flags_is_the_favorite() {
    // Bit 0 is the one MeshVox sets; the other bits mean something else.
    for (flags, favorite) in [(0, false), (1, true), (2, false), (3, true)] {
        let c = Contact {
            flags,
            ..contact(1, 0, 0)
        };
        assert_eq!(Node::from(&c).favorite, favorite, "flags {flags}");
    }
}

#[test]
fn the_flood_scope_frame_carries_the_key_of_the_region() {
    assert_eq!(flood_scope_frame(None), [54, 0]);
    let frame = flood_scope_frame(Some("fr-33"));
    assert_eq!(frame[..2], [54, 0]);
    assert_eq!(frame[2..], hashtag_key("fr-33"));
}

#[test]
fn the_region_frame_gives_the_name_or_none() {
    use super::convert::region_from_frame;
    let mut frame = vec![28];
    frame.extend(b"fr-33");
    frame.resize(1 + 31 + 16, 0);
    assert_eq!(region_from_frame(&frame), Some(Some("fr-33".into())));
    assert_eq!(region_from_frame(&[28]), Some(None), "no region set");
    assert_eq!(region_from_frame(&[1, 2, 3]), None, "another frame");
    assert_eq!(region_from_frame(&[]), None);
}

#[test]
fn setting_frames_match_the_meshvox_app() {
    use super::convert::change_frame;
    use meshcore_rs::events::SelfInfo;
    let me = SelfInfo {
        manual_add_contacts: true,
        telemetry_mode_base: 2,
        telemetry_mode_loc: 1,
        telemetry_mode_env: 3,
        multi_acks: 1,
        ..Default::default()
    };
    let frame = |change| change_frame(&change, &me);
    assert_eq!(frame(Change::Name("bbok".into())), b"\x08bbok");
    assert_eq!(frame(Change::TxPower(-9)), [12, 0xF7]);
    assert_eq!(
        frame(Change::Lora {
            freq_khz: 869_618,
            bw_hz: 62_500,
            sf: 8,
            cr: 8
        }),
        [11, 0xF2, 0x44, 0x0D, 0x00, 0x24, 0xF4, 0x00, 0x00, 8, 8]
    );
    let pos = crate::geo::Pos {
        lat: 1.0,
        lon: -1.0,
    };
    assert_eq!(
        frame(Change::Position(pos)),
        [14, 0x40, 0x42, 0x0F, 0x00, 0xC0, 0xBD, 0xF0, 0xFF]
    );
    assert_eq!(frame(Change::Gps(true)), b"\x29gps:1");
    // The other three values are written back as they were read.
    assert_eq!(frame(Change::SharePosition(true)), [38, 1, 0b11_01_10, 1, 1]);
    assert_eq!(frame(Change::Telemetry(false)), [38, 1, 0b11_01_00, 0, 1]);
    assert_eq!(frame(Change::PathHash(2)), [61, 0, 1]);
    assert_eq!(frame(Change::Region(None)), [63]);
    let region = frame(Change::Region(Some("fr-33".into())));
    assert_eq!(region.len(), 1 + 31 + 16);
    assert_eq!(&region[1..7], b"fr-33\0");
    // First bytes of SHA-256("#fr-33"), from sha256sum.
    assert_eq!(&region[32..36], [0x07, 0x70, 0x7b, 0x12]);
}

#[test]
fn the_map_upload_text_is_written_as_the_uploader_does() {
    use super::convert::{map_body, map_data};
    let me = meshcore_rs::events::SelfInfo {
        radio_freq: 869_618,
        radio_bw: 250_000,
        sf: 11,
        cr: 5,
        ..Default::default()
    };
    let data = map_data(&me, "meshcore://abc123");
    assert_eq!(
        data,
        r#"{"params":{"freq":869.618,"cr":5,"sf":11,"bw":250},"links":["meshcore://abc123"]}"#
    );
    let body: serde_json::Value = serde_json::from_str(&map_body(&data, &[0xAB], &[1, 2])).unwrap();
    assert_eq!(body["data"], data.as_str());
    assert_eq!(body["signature"], "ab");
    assert_eq!(body["publicKey"], "0102");
}

#[test]
fn the_gps_variable_says_on_or_off() {
    use super::convert::gps_from_vars;
    let vars = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<std::collections::HashMap<_, _>>()
    };
    assert_eq!(gps_from_vars(&vars(&[("gps", "1")])), Some(true));
    assert_eq!(gps_from_vars(&vars(&[("gps", "0")])), Some(false));
    assert_eq!(gps_from_vars(&vars(&[])), None, "no GPS in the firmware");
    assert_eq!(gps_from_vars(&vars(&[("gps", "x")])), None);
}

#[test]
fn the_gps_switch_variable_says_on_or_off() {
    use super::convert::gps_switch_from_vars;
    let vars = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<std::collections::HashMap<_, _>>()
    };
    assert_eq!(gps_switch_from_vars(&vars(&[("gps", "1"), ("gps_switch", "0")])), Some(false));
    assert_eq!(gps_switch_from_vars(&vars(&[("gps_switch", "1")])), Some(true));
    assert_eq!(gps_switch_from_vars(&vars(&[("gps", "1")])), None, "no switch reported");
}

#[test]
fn a_flood_packet_names_the_relays_it_came_through() {
    use meshcore_rs::events::MeshPacketHeader;
    use meshcore_rs::{PayloadType, RouteType};
    let header = |route_type, path_hash_size| MeshPacketHeader {
        route_type,
        payload_type: PayloadType::GroupText,
        payload_version: 0,
        transport_code: None,
        path_len: 2,
        path_hash_size,
        path: vec![0xab, 0xcd, 0x01, 0x02],
    };
    assert_eq!(relay_hashes(&header(RouteType::Flood, 1)), ["ab", "cd", "01", "02"]);
    assert_eq!(relay_hashes(&header(RouteType::TransportFlood, 2)), ["abcd", "0102"]);
    assert!(relay_hashes(&header(RouteType::Direct, 1)).is_empty(), "the route ahead");
}

#[test]
fn a_channel_message_gets_its_relays_from_the_packet_heard() {
    use crate::history::Via;
    use meshcore_rs::events::{LogData, MeshPacketHeader};
    use meshcore_rs::{PayloadType, RouteType};
    let secret = [7; 16];
    let packet = |text: &str, path: &[u8]| LogData {
        snr: 5.5,
        rssi: -90,
        header: Some(MeshPacketHeader {
            route_type: RouteType::Flood,
            payload_type: PayloadType::GroupText,
            payload_version: 0,
            transport_code: None,
            path_len: (path.len() / 2) as u8,
            path_hash_size: 2,
            path: path.to_vec(),
        }),
        advertisement: None,
        payload: group_packet(&secret, 1_700_000_000, text),
    };
    let heard = [
        packet("Bob: other", &[1, 1, 2, 2]),
        // The same message by a shorter path: another copy.
        packet("Alice: hi", &[3, 3]),
        packet("Alice: hi", &[0xab, 0xcd, 0x01, 0x02]),
    ];
    // Two hops, 2-byte hashes (0x40).
    let message = ChannelMessage { path_len: 0x42, snr: Some(5.5), ..channel("Alice: hi") };
    let two_hops = |relays: &[&str]| {
        Some(Via { hops: 2, relays: relays.iter().map(|r| r.to_string()).collect(), snr: Some(5.5) })
    };
    assert_eq!(via(&message, Some(&secret), &heard), two_hops(&["abcd", "0102"]));
    assert_eq!(via(&message, Some(&secret), &[]), two_hops(&[]), "packet not reported");
    assert_eq!(via(&message, None, &heard), two_hops(&[]), "channel secret not read");
    let direct = ChannelMessage { path_len: 0x40, ..message.clone() };
    assert_eq!(via(&direct, Some(&secret), &heard).map(|v| (v.hops, v.relays)), Some((0, vec![])));
    let not_flooded = ChannelMessage { path_len: 0xFF, ..message };
    assert_eq!(via(&not_flooded, Some(&secret), &heard), None);
}

#[test]
fn a_path_discovery_answer_gives_the_hops_out() {
    use super::ping::path_answer;
    let prefix = [0xa4, 0xcb, 0x8f, 0xcb, 0xd9, 0x41];
    // Two 1-byte hops out, one back.
    let mut frame = vec![0x8D, 0];
    frame.extend(prefix);
    frame.extend([2, 0xab, 0xcd, 1, 0xef]);
    assert_eq!(path_answer(&frame, &prefix), Some(2));
    assert_eq!(path_answer(&frame, &[0; 6]), None, "another node's answer");
    frame[0] = 0x8C;
    assert_eq!(path_answer(&frame, &prefix), None, "another push");
}

#[test]
fn a_long_route_waits_longer_than_the_floor() {
    use super::ping::answer_within;
    use crate::config::PING_TIMEOUT;
    assert_eq!(answer_within(4000), PING_TIMEOUT, "a short route keeps the floor");
    assert_eq!(answer_within(32_000), std::time::Duration::from_secs(40));
}

#[test]
fn stats_frames_give_the_counters() {
    // noise -112, last RSSI -95, SNR 5.25 dB, 12 s sent, 3600 s heard; 1000 packets in, 40 out.
    let mut radio = vec![];
    radio.extend((-112i16).to_le_bytes());
    radio.extend([(-95i8) as u8, 21]);
    radio.extend(12u32.to_le_bytes());
    radio.extend(3600u32.to_le_bytes());
    let mut packets = vec![];
    for n in [1000u32, 40, 1, 2, 3, 4] {
        packets.extend(n.to_le_bytes());
    }
    let s = stats(&radio, &packets).unwrap();
    assert_eq!((s.noise, s.rssi, s.snr, s.tx_air, s.rx_air, s.recv, s.sent), (-112, -95, 5.25, 12, 3600, 1000, 40));
    assert_eq!(stats(&radio[..5], &packets), None, "a short frame");
}

mod query {
    use super::super::query::*;
    use std::collections::HashMap;

    #[test]
    fn the_way_back_reverses_the_route_hop_by_hop() {
        assert_eq!(reply_path(-1, &[]), None, "no route");
        assert_eq!(reply_path(0, &[]), Some(vec![0]), "a neighbour");
        assert_eq!(reply_path(2, &[0xaa, 0xbb]), Some(vec![2, 0xbb, 0xaa]));
        // Two 2-byte hops: 0x40 | 2.
        assert_eq!(reply_path(0x42, &[1, 2, 3, 4]), Some(vec![0x42, 3, 4, 1, 2]));
    }

    #[test]
    fn anonymous_answers_give_owner_clock_and_regions() {
        let mut owner = 1_000_010u32.to_le_bytes().to_vec();
        owner.extend(b"BASTIDE\nbbok 06 00 00 00 00");
        assert_eq!(
            anon_lines(2, &owner, 1_000_000),
            [("OWNER".into(), "bbok 06 00 00 00 00".into()), ("CLOCK".into(), "+10 S".into())]
        );
        let mut regions = 0u32.to_le_bytes().to_vec();
        regions.extend(b"*,fr-33,");
        assert_eq!(anon_lines(1, &regions, 0), [("REGIONS".into(), "*, fr-33".into())]);
    }

    #[test]
    fn lpp_readings_become_lines() {
        // Voltage 4.12 V on channel 1, temperature -3.5 C, then an unknown type that ends it.
        let data = [1, 116, 0x01, 0x9C, 1, 103, 0xFF, 0xDD, 1, 250, 0];
        assert_eq!(lpp(&data), [("VOLT".into(), "4.12 V".into()), ("TEMP".into(), "-3.5 C".into())]);
    }

    #[test]
    fn neighbours_are_named_from_my_contacts() {
        let mut data = vec![];
        data.extend(5u16.to_le_bytes());
        data.extend(1u16.to_le_bytes());
        data.extend([0xa4, 0xcb, 0x8f, 0xcb, 0xd9, 0x41]);
        data.extend(300i32.to_le_bytes());
        data.push(22);
        let names = HashMap::from([("a4cb8fcbd941".to_string(), "M11".to_string())]);
        assert_eq!(
            neighbour_lines(&data, &names),
            [("NEIGHB".into(), "5 HEARD".into()), (String::new(), "M11  5.5 dB  5 MIN".into())]
        );
    }

    #[test]
    fn a_trace_goes_out_through_the_repeater_and_back() {
        let key = [0xcf, 0xff, 0x1d];
        let frame = trace_frame(7, &key, 2, &[0xaa, 0xbb]).unwrap();
        assert_eq!(frame, [36, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0xaa, 0xbb, 0xcf, 0xbb, 0xaa]);
        assert!(trace_frame(7, &key, -1, &[]).is_err(), "no route");
        assert!(trace_frame(7, &key, 0x81u8 as i8, &[1, 2, 3]).is_err(), "3-byte hashes");
        // The answer: 3 one-byte hashes, their SNR, then mine.
        let mut answer = vec![0x89, 0, 3, 0];
        answer.extend(7u32.to_le_bytes());
        answer.extend(0u32.to_le_bytes());
        answer.extend([0xaa, 0xcf, 0xaa, 20, 8, 12, 16]);
        assert_eq!(
            trace_answer(&answer, 7).unwrap(),
            [
                ("HOP 1".into(), "aa  5.0 dB".into()),
                ("HOP 2".into(), "cf  2.0 dB".into()),
                ("HOP 3".into(), "aa  3.0 dB".into()),
                ("BACK".into(), "4.0 dB".into()),
            ]
        );
        assert_eq!(trace_answer(&answer, 8), None, "another trace");
    }

    #[test]
    fn a_discovery_answer_names_the_node() {
        let mut frame = vec![0x8E, 24, 0xA0, 0, 0x92, 0xF8];
        frame.extend(9u32.to_le_bytes());
        frame.extend([0xcf, 0xff, 0x1d, 0x2a, 0xbf, 0x16, 0, 0]);
        let found = discover_answer(&frame, 9).unwrap();
        assert_eq!((found.prefix.as_str(), found.kind, found.snr, found.snr_in), ("cfff1d2abf16", 2, 6.0, -2.0));
        assert_eq!(discover_answer(&frame, 1), None, "another discovery");
        let names = HashMap::from([("cfff1d2abf16".to_string(), "BASTIDE".to_string())]);
        assert_eq!(nearby_lines(vec![found], &names), [("RPT".into(), "BASTIDE  6.0/-2.0 dB".into())]);
        assert_eq!(nearby_lines(vec![], &names), [("NEARBY".into(), "NO ANSWER".into())]);
    }
}

#[test]
fn a_resent_message_keeps_its_timestamp_and_numbers_the_attempt() {
    use super::retry::text_frame;
    let frame = text_frame(2, 0x6000_0001, &[0xa4, 0xcb, 0x8f, 0xcb, 0xd9, 0x41], "hi");
    assert_eq!(frame, [2, 0, 2, 0x01, 0, 0, 0x60, 0xa4, 0xcb, 0x8f, 0xcb, 0xd9, 0x41, b'h', b'i']);
}
