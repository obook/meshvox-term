# Roadmap

MeshVox Term (formerly loraterm, and meshcore-m5 before that) is a terminal
client that talks over Bluetooth to a MeshCore or Meshtastic radio. It is tested on an ELECROW
ThinkNode M5 (MeshCore Companion Bluetooth v1.18.0, Meshtastic 2.7.26).

## Done

- [x] Bluetooth link to the M5, automatic reconnection, single instance
- [x] Direct messages and the public channel, with delivery receipts
- [x] Message history on disk (JSONL), written before display
- [x] Contact list and node card: reachability, route, ping
- [x] M5 card: battery (LiPo curve), radio settings, connection time
- [x] OpenStreetMap map with a tile cache, zoom and pan
- [x] map.meshcore.io icons, pin on the selected node
- [x] Normal and Hacker looks, picked from the start menu
- [x] Linux console mode (`--console` or `TERM=linux`): ASCII display and
  a radar of letters instead of the map
- [x] Map fitted to the panel size; selecting the M5 shows its neighbors
- [x] Fixes to meshcore-rs 0.2.0 (copy in `vendor/`): one D-Bus
  connection, no more duplicated notifications after a reconnection
- [x] No more stray letters in Konsole after a chat switch. On a row with
  an emoji followed by U+FE0F (☁️, ➡️), Konsole widens the emoji to two
  cells, then misses cells when it redraws the row. The selector is now
  drawn as a space after a one-cell emoji, which keeps its two cells

## Interface of the MeshVox app

Bring the tabs and features of the MeshVox Android app to the terminal,
one step at a time.

- [x] Four tabs (Chats, Contacts, Map, Device), keys 1 to 4; a
  conversation list apart from the contact list
- [x] Online nodes (heard in the last hour) in bold, as in MeshVox
- [ ] Chats: filters (all, unread, channels, direct) and search
- [x] Hashtag channels: join (key `n`, `#` optional) and leave; the key
  comes from the name; the radio's channels are listed before their first
  message
- [x] Delete a conversation (key `d`, confirmed with `y`): its messages
  leave the history
- [x] Region per channel (key `r`), as in MeshVox: the channel's messages
  flood only in that region; the chat list and the title show it, or the
  radio's default region
- [ ] Private channels: create, rename, share as
  `meshcore://channel/add?...` links
- [x] Contacts: filters (contacts, favorites, repeaters, all) and online
  counts; favorites read from the radio
- [x] Contacts: a wider list, and a satellite before the nodes that gave
  their position
- [x] Contacts: set or clear a favorite with `f` (MeshCore)
- [x] Contacts: remove (`x`, then `y`), share with the neighbours (`s`),
  reset the route (`c`)
- [ ] Contacts: sorting; add, set a route by hand, export and import as
  `meshcore://` links
- [ ] Contacts: nodes heard in an advert but not added, listed apart and
  added with one key; auto-add settings (all, by type, by hop count,
  overwrite the oldest non-favorite when the list is full)
- [x] Path tools: trace path out and back with the SNR of each hop (`t`),
  path discovery (`p` on a person)
- [x] Repeater: guest login, status, telemetry, neighbor list, owner info,
  regions and clock (`i`)
- [ ] Repeater: admin login, access list, remote console
- [x] Device: repeaters and sensors in range (`d`), radio counters on the
  card
- [ ] Device: name, position, TX power, GPS, region, radio settings,
  advert, with confirmation
- [ ] Export and import of the configuration (MeshVox JSON file)

## To check on the hardware

- [ ] Ping a repeater with the guest login ("33LPOR Pier Ré" failed
  before the fix)
- [ ] Console mode on a real Linux console (TTY), then over SSH
- [ ] Map fit when selecting the M5
- [ ] Channel region: a message sent in `fr-33` reaches a repeater of
  that region
- [ ] Battery percentage compared with the Android app
- [ ] `i`, `t`, `d`, `c`, `s` and `x` on a repeater and on the M11; the
  counters on the M1 card
- [ ] Resend of a direct message: send to the M11 switched off, then read
  the attempts in the log (`no ack from ...: attempt 2`, then 3 by flood)
- [ ] Relays of a channel message (`p` in the Chats tab): as many names as
  hops, on a message received while connected
- [ ] Ping of a distant repeater (64LONS-PERLIC timed out at 20 s): does
  the radio's suggested timeout give it enough time?

## Meshtastic support

The M5 runs either firmware; the program picks the protocol on its own,
from what the radio advertises over Bluetooth. Design:
[docs/meshtastic-design.md](docs/meshtastic-design.md).

- [x] License: the project is GPL-3.0, like the `meshtastic` crate 0.1.9
- [x] Read the crate: its released Bluetooth code has a bug and its own
  BLE manager, so only its protobuf types are used; the transport is ours,
  on the shared manager
- [x] Detect the firmware during the Bluetooth scan from the advertised
  service UUID: MeshCore `6e400001-...`, Meshtastic `6ba1b218-...`
- [x] `src/radio/meshtastic/` module that sends the same `FromRadio` and
  takes the same `ToRadio` as the MeshCore side
- [x] Nodes and positions from the Meshtastic node database
- [x] Messages: channel 0 as the public channel, direct messages, receipts
- [x] Battery: percentage given by the firmware
- [x] Ping: traceroute instead of the repeater status request
- [x] Node types: Meshtastic roles (CLIENT, ROUTER...) on the card and
  the map
- [x] Detected firmware shown in the header
- [x] Tests for the conversions from Meshtastic to our types
- [x] Try it on the M5 flashed with Meshtastic: `--probe`, connection,
  header and battery
- [ ] Message exchange and traceroute with another Meshtastic node
- [x] MeshCore check after the switch back: backup restored, re-paired with
  `scripts/pair-radio.py`, `--probe` and the interface connect (21 contacts)
- [x] New name for the project: loraterm; the history and tile cache move
  to the new data paths on the first start
- [x] Renamed again to meshvox-term, a sibling of the MeshVox Android app:
  LoRa is a Semtech trademark. The loraterm folders move on the first start

## MQTT observer (MeshCore)

Publish the packets the radio hears to an MQTT broker, like the community
observers (`meshcoretomqtt`, `meshcore-packet-capture`), so the node shows on
the LetsMesh or MeshMapper maps. The radio observes only while the app is
connected. Sources: the presets of
[Cisien/meshcoretomqtt](https://github.com/Cisien/meshcoretomqtt) and
[wiki.meshmapper.net](https://wiki.meshmapper.net/mqtt-main).

- [ ] Check that the companion gives the raw packets with RSSI and SNR (the
  repeat count of my channel messages already reads them)
- [ ] Check that the radio can sign the broker token, as it signs the
  map.meshcore.io digest (`meshcoretomqtt` reads the private key with
  `get prv.key`, a repeater console command: not checked on a companion)
- [ ] MQTT client over WebSocket and TLS (`rumqttc` or similar: a new
  dependency)
- [ ] Messages in the `meshcoretomqtt` format, on the topics
  `meshcore/{IATA}/{PUBLIC_KEY}/packets` and `.../status` (status as the
  last will: online or offline)
- [ ] Settings in `src/config.rs`: broker, IATA code (3 letters, nearest
  airport, e.g. `CDG`), on or off; off by default, since the public channel
  and the node metadata become visible on the Internet
- [ ] Brokers, all with QoS 0, retain, keepalive 60 s:
  - LetsMesh EU: `mqtt-eu-v1.letsmesh.net:443`, WebSocket (path `/ws`, to
    confirm), TLS with certificate check, token auth
  - MeshMapper: `mqtt.meshmapper.net:443`, same settings
  - Self-hosted Mosquitto: TCP 1883 (or TLS 8883), user and password
- [ ] Token auth: user `v1_` and the public key (64 uppercase hex digits);
  password a JWT signed in Ed25519 with the node key, audience the broker
  host, valid 1 hour, renewed before it expires (claim name `aud` or
  `audience`: to confirm)
- [ ] Test on a local broker with `mosquitto_sub -t 'meshcore/#' -v`, then
  find the node on the LetsMesh map

## From meshcore-rust-client

Ideas from
[sblandford/meshcore-rust-client](https://github.com/sblandford/meshcore-rust-client)
v0.3.3, read on 2026-11-29: a desktop client (egui) for MeshCore only, on
Linux, Windows and macOS, with its own protocol code. It is GPL-3.0-only
like this project, so code can move between the two with credit. The
channel, contact, path and repeater items above follow it too.

- [ ] Direct messages sent again when no ACK comes: up to 3 attempts, 12 s
  apart, the path reset before the last one so it floods (their
  `src/app.rs:818-834`); a failed message can be sent again by hand
- [ ] Room servers: login, the posts under their author's name, post
- [ ] Device: tuning (receive delay, airtime factor), private key export
  and import, BLE PIN, factory reset with confirmation
- [ ] Block a sender: contacts by key, channel and room senders by name;
  blocked messages dropped on arrival
- [ ] Highlight the messages that mention me (`@[my name]`)
- [ ] A radio simulator on a pseudo-terminal for the serial tests (their
  `tools/radio_sim.py`)
- [ ] Compare their `src/proto.rs` with meshcore-rs: commands meshcore-rs
  may lack, such as custom variables, CLI command 66, default flood scope
  (not checked)
- [ ] Read their D-Bus client to BlueZ (`src/link/dbus.rs`, no btleplug):
  a way out of `vendor/` if meshcore-rs keeps its Bluetooth bugs (not
  checked)

## From TiltoCore

Ideas from [Tilto/TiltoCore](https://github.com/Tilto/TiltoCore) 1.12.8,
read on 2026-12-30: a desktop client (Python) for MeshCore. Ideas only: its
license, CC BY-NC-SA 4.0, does not allow its code or data files here.

- [x] The way each channel message came: hops, SNR, relays by name
- [x] The first relays of a person's channel messages, on their card

## Documentation and release

- [x] README: build, pairing, usage, keys
- [x] LICENSE file (GPL-3.0)
- [x] MeshCore protocol notes, from the MeshVox app:
  [docs/meshcore-protocol.md](docs/meshcore-protocol.md)
- [ ] Offer our Bluetooth fixes to the meshcore-rs project, and the
  Windows GATT cache fix to btleplug, so `vendor/` can go
- [x] Tag v0.1.0 and release notes
- [x] Tag v0.2.0 and release notes
- [x] Tag v0.3.0 and release notes, with Linux and Windows builds
- [x] GitHub Actions CI: tests and clippy

## Known small debts

- [ ] The M5's position is read only at connect: it does not follow a move.
  PR #12 sent AppStart at each 15 s check and passed its position on as
  `FromRadio::SelfPos`; it now conflicts with `session.rs`. Redo it from
  main with the AppStart call alone (`read_card()` also asks the device
  info and custom variables, too much every 15 s), then try it on a radio
  that moves with a GPS fix
- [ ] Tiles that left the view stay in the download queue
- [ ] Guest login replies do not name the node: one ping at a time
- [ ] Maximum contact count not shown: meshcore-rs caps the firmware's
  value at 255
- [ ] Long path hashes show byte by byte
- [ ] Conversation scrolling assumes at most 4 rows per message
- [ ] The node type goes from `app` to `ui` as a string ("repeater",
  "room"...)
- [ ] The time is read three different ways (chrono `Utc`, `Local`,
  `SystemTime`)
- [ ] The XDG directory lookup is repeated in three files
