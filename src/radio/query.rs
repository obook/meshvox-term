//! radio/query.rs
//! Requests whose answers come later, each in a task of its own like a ping: what a repeater
//! tells anyone (owner, regions, clock) and its guests (telemetry, neighbours), a trace of the
//! route to a repeater and back, and the repeaters and sensors in range of my radio. Frames
//! as meshcore_py 2.3.19 (MIT) and the MeshCore firmware build them.
//!
//! Author: O. Booklage
//! Date: December 2026
//! Licence: GPL-3.0

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use meshcore_rs::commands::CommandHandler;
use meshcore_rs::events::{EventDispatcher, EventPayload, EventType, MeshCoreEvent};
use meshcore_rs::parsing::{hex_decode, hex_encode, parse_neighbours};
use meshcore_rs::MeshCore;
use tokio::sync::broadcast::{error::RecvError, Receiver};
use tokio::sync::Mutex;

use super::ping::{answer_within, login};
use super::{FromRadio, Node, Report};

/// Card lines: a label, then its value.
pub type Lines = Vec<(String, String)>;

const CMD_SEND_TRACE_PATH: u8 = 36;
const CMD_SEND_BINARY_REQ: u8 = 50;
const CMD_SEND_CONTROL_DATA: u8 = 55;
const CMD_SEND_ANON_REQ: u8 = 57;
const PUSH_TRACE_DATA: u8 = 0x89;
const PUSH_CONTROL_DATA: u8 = 0x8E;
const ANON_REGIONS: u8 = 1;
const ANON_OWNER: u8 = 2;
const REQ_TELEMETRY: u8 = 3;
const REQ_NEIGHBOURS: u8 = 6;
const DISCOVER_REQ: u8 = 0x80;
const DISCOVER_RESP: u8 = 0x90;
/// Node types asked to answer a discovery: repeaters (2) and sensors (4), the ones that do.
const DISCOVER_FILTER: u8 = 1 << 2 | 1 << 4;
/// Repeaters answer a discovery after a random delay: listen this long.
const DISCOVER_FOR: Duration = Duration::from_secs(15);
/// Neighbours asked of a repeater, strongest first.
const NEIGHBOURS: u8 = 8;

/// Ask a repeater or room what it tells (key i), and show it on its card.
pub(super) fn info(radio: &MeshCore, node: &Node, names: HashMap<String, String>, tx: &Sender<FromRadio>) {
    let (commands, dispatcher) = (radio.commands().clone(), radio.dispatcher().clone());
    let (node, tx) = (node.clone(), tx.clone());
    tokio::spawn(async move {
        let report = match gather(&commands, &dispatcher, &node, &names).await {
            Ok(lines) => Report::Lines(lines),
            Err(e) => Report::Failed(format!("{e:#}")),
        };
        let _ = tx.send(FromRadio::Report { prefix: node.prefix, title: "INFO", report });
    });
}

/// Trace the route to a repeater and back (key t), and show each hop's SNR on its card.
pub(super) fn trace(radio: &MeshCore, node: &Node, tx: &Sender<FromRadio>) {
    let (commands, dispatcher) = (radio.commands().clone(), radio.dispatcher().clone());
    let (node, tx) = (node.clone(), tx.clone());
    tokio::spawn(async move {
        let report = match run_trace(&commands, &dispatcher, &node).await {
            Ok(lines) => Report::Lines(lines),
            Err(e) => Report::Failed(format!("{e:#}")),
        };
        let _ = tx.send(FromRadio::Report { prefix: node.prefix, title: "TRACE", report });
    });
}

/// Ask the repeaters and sensors in range to answer (key d, Device tab); the list goes on
/// my radio's card.
pub(super) fn discover(radio: &MeshCore, names: HashMap<String, String>, tx: &Sender<FromRadio>) {
    let (commands, dispatcher) = (radio.commands().clone(), radio.dispatcher().clone());
    let tx = tx.clone();
    tokio::spawn(async move {
        let report = match run_discover(&commands, &dispatcher, &names).await {
            Ok(lines) => Report::Lines(lines),
            Err(e) => Report::Failed(format!("{e:#}")),
        };
        let _ = tx.send(FromRadio::Nearby(report));
    });
}

/// Send a frame the radio answers with RESP_CODE_SENT: the tag the answer will carry, and
/// how long to wait for it.
async fn send(commands: &Mutex<CommandHandler>, frame: &[u8]) -> anyhow::Result<([u8; 4], Duration)> {
    let reply = commands
        .lock()
        .await
        .send_multi(frame, &[EventType::MsgSent, EventType::Error], meshcore_rs::commands::DEFAULT_TIMEOUT)
        .await?;
    let EventPayload::MsgSent(sent) = reply.payload else {
        anyhow::bail!("the radio refused it");
    };
    Ok((sent.expected_ack, answer_within(sent.suggested_timeout)))
}

/// The first event `pick` keeps within `wait`. A burst of heard packets can outrun the
/// listener: that does not end the wait.
async fn first<T>(
    events: &mut Receiver<MeshCoreEvent>,
    wait: Duration,
    mut pick: impl FnMut(&MeshCoreEvent) -> Option<T>,
) -> Option<T> {
    let found = async {
        loop {
            match events.recv().await {
                Ok(event) => {
                    if let Some(found) = pick(&event) {
                        return Some(found);
                    }
                }
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return None,
            }
        }
    };
    tokio::time::timeout(wait, found).await.ok().flatten()
}

/// A request the node answers with a binary response: the answer after its tag. meshcore-rs
/// passes it on as is, since it did not register the request.
async fn ask(commands: &Mutex<CommandHandler>, dispatcher: &EventDispatcher, frame: &[u8]) -> anyhow::Result<Vec<u8>> {
    // Listen before sending, so a quick answer is not missed.
    let mut events = dispatcher.receiver();
    let (tag, wait) = send(commands, frame).await?;
    first(&mut events, wait, |event| match &event.payload {
        EventPayload::BinaryResponse { tag: t, data } if *t == tag => Some(data.clone()),
        _ => None,
    })
    .await
    .ok_or_else(|| anyhow::anyhow!("no answer"))
}

/// Owner, regions and clock, then as a guest telemetry and neighbours. A step that fails
/// leaves a line saying so; the others still run.
async fn gather(
    commands: &Mutex<CommandHandler>,
    dispatcher: &EventDispatcher,
    node: &Node,
    names: &HashMap<String, String>,
) -> anyhow::Result<Lines> {
    let key = hex_decode(&node.key)?;
    let mut lines = Lines::new();
    let fail = |label: &str, e: anyhow::Error| (label.to_string(), format!("{e:#}").to_uppercase());
    // A repeater answers an anonymous request only when it came along a route, not a flood.
    match reply_path(node.path_len, &node.path) {
        None => lines.push(("OWNER".into(), "NO ROUTE KNOWN".into())),
        Some(back) => {
            for (kind, label) in [(ANON_OWNER, "OWNER"), (ANON_REGIONS, "REGIONS")] {
                let mut frame = vec![CMD_SEND_ANON_REQ];
                frame.extend(&key);
                frame.push(kind);
                frame.extend(&back);
                match ask(commands, dispatcher, &frame).await {
                    Ok(data) => lines.extend(anon_lines(kind, &data, chrono::Utc::now().timestamp())),
                    Err(e) => lines.push(fail(label, e)),
                }
            }
        }
    }
    if let Err(e) = login(commands, dispatcher, &node.key).await {
        lines.push(fail("GUEST", e));
        return Ok(lines);
    }
    // The three bytes after the type are reserved; 0 asks for every sensor a guest may read.
    let mut frame = vec![CMD_SEND_BINARY_REQ];
    frame.extend(&key);
    frame.extend([REQ_TELEMETRY, 0, 0, 0]);
    match ask(commands, dispatcher, &frame).await {
        Ok(data) => lines.extend(lpp(&data)),
        Err(e) => lines.push(fail("TELEM", e)),
    }
    // [version 0][count][offset u16][order: 2 strongest first][prefix length][random u32]
    let mut frame = vec![CMD_SEND_BINARY_REQ];
    frame.extend(&key);
    frame.extend([REQ_NEIGHBOURS, 0, NEIGHBOURS, 0, 0, 2, 6]);
    frame.extend(rand_u32().to_le_bytes());
    match ask(commands, dispatcher, &frame).await {
        Ok(data) => lines.extend(neighbour_lines(&data, names)),
        Err(e) => lines.push(fail("NEIGHB", e)),
    }
    Ok(lines)
}

async fn run_trace(commands: &Mutex<CommandHandler>, dispatcher: &EventDispatcher, node: &Node) -> anyhow::Result<Lines> {
    let tag = rand_u32();
    let frame = trace_frame(tag, &hex_decode(&node.key)?, node.path_len, &node.path).map_err(anyhow::Error::msg)?;
    let mut events = dispatcher.receiver();
    let start = Instant::now();
    let (_, wait) = send(commands, &frame).await?;
    // meshcore-rs passes the trace answer on as raw bytes.
    let hops = first(&mut events, wait, |event| match &event.payload {
        EventPayload::Bytes(frame) => trace_answer(frame, tag),
        _ => None,
    })
    .await
    .ok_or_else(|| anyhow::anyhow!("no answer"))?;
    let mut lines = vec![("TIME".to_string(), format!("{:.1} s", start.elapsed().as_secs_f64()))];
    lines.extend(hops);
    Ok(lines)
}

async fn run_discover(
    commands: &Mutex<CommandHandler>,
    dispatcher: &EventDispatcher,
    names: &HashMap<String, String>,
) -> anyhow::Result<Lines> {
    let tag = rand_u32();
    // Bit 0 of the type: answer with an 8-byte key prefix, not the whole key.
    let mut frame = vec![CMD_SEND_CONTROL_DATA, DISCOVER_REQ | 1, DISCOVER_FILTER];
    frame.extend(tag.to_le_bytes());
    let mut events = dispatcher.receiver();
    let reply = commands
        .lock()
        .await
        .send_multi(&frame, &[EventType::Ok, EventType::Error], meshcore_rs::commands::DEFAULT_TIMEOUT)
        .await?;
    anyhow::ensure!(reply.event_type == EventType::Ok, "the radio refused it");
    let mut found: Vec<Nearby> = Vec::new();
    let until = tokio::time::Instant::now() + DISCOVER_FOR;
    while let Ok(event) = tokio::time::timeout_at(until, events.recv()).await {
        match event {
            Ok(MeshCoreEvent { payload: EventPayload::Bytes(frame), .. }) => {
                if let Some(nearby) = discover_answer(&frame, tag) {
                    if !found.iter().any(|n| n.prefix == nearby.prefix) {
                        found.push(nearby);
                    }
                }
            }
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => break,
        }
    }
    Ok(nearby_lines(found, names))
}

fn rand_u32() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.subsec_nanos().max(1))
}

/// Hops of a route and bytes per hop, from the contact's encoded path length (hops in the
/// low 6 bits, bytes per hop - 1 in the top 2); None when no route is known (0xFF).
pub(super) fn hops(path_len: i8) -> Option<(usize, usize)> {
    let raw = path_len as u8;
    (raw != 0xFF).then_some((usize::from(raw & 0x3F), usize::from(raw >> 6) + 1))
}

/// The way back for an anonymous request: my route to the node, hop by hop in reverse, after
/// its encoded length. None when no route is known.
pub(super) fn reply_path(path_len: i8, path: &[u8]) -> Option<Vec<u8>> {
    let (n, size) = hops(path_len)?;
    let mut back = vec![path_len as u8];
    for hop in path.get(..n * size)?.chunks(size).rev() {
        back.extend(hop);
    }
    Some(back)
}

/// The owner text, or the regions, an anonymous request got: [the node's clock u32][text].
/// The clock line says how far it is from mine (`now`).
pub(super) fn anon_lines(kind: u8, data: &[u8], now: i64) -> Lines {
    let Some((clock, text)) = data.split_first_chunk::<4>() else {
        return vec![("ANSWER".into(), "TOO SHORT".into())];
    };
    let text = String::from_utf8_lossy(text);
    let text = text.trim_end_matches(['\0', ',']);
    if kind == ANON_REGIONS {
        let regions = if text.is_empty() { "NONE".to_string() } else { text.replace(',', ", ") };
        return vec![("REGIONS".into(), regions)];
    }
    // "name\nowner info": the name is on the card already.
    let owner = text.split_once('\n').map_or("", |(_, owner)| owner.trim());
    let drift = i64::from(u32::from_le_bytes(*clock)) - now;
    let clock = match drift {
        -2..=2 => "ON TIME".to_string(),
        d => format!("{d:+} S"),
    };
    vec![
        ("OWNER".into(), if owner.is_empty() { "-".into() } else { owner.to_string() }),
        ("CLOCK".into(), clock),
    ]
}

/// The readings of a Cayenne LPP buffer: [channel][type][value]..., big-endian. Unknown
/// readings are skipped; a type whose size is unknown ends the list.
pub(super) fn lpp(mut data: &[u8]) -> Lines {
    let mut lines = Lines::new();
    while let [_channel, kind, rest @ ..] = data {
        let size = match kind {
            0 | 1 | 102 | 104 | 120 | 142 => 1,
            2 | 3 | 101 | 103 | 115 | 116 | 117 | 121 | 125 | 128 | 132 => 2,
            135 => 3,
            100 | 118 | 130 | 131 | 133 => 4,
            113 | 134 => 6,
            136 => 9,
            _ => break,
        };
        let Some(v) = rest.get(..size) else { break };
        let i16_at = |i: usize| f64::from(i16::from_be_bytes([v[i], v[i + 1]]));
        let u16_at = |i: usize| f64::from(u16::from_be_bytes([v[i], v[i + 1]]));
        let i24_at = |i: usize| f64::from(i32::from_be_bytes([v[i], v[i + 1], v[i + 2], 0]) >> 8);
        let line = match kind {
            116 => Some(("VOLT", format!("{:.2} V", u16_at(0) / 100.0))),
            117 => Some(("CURR", format!("{:.3} A", u16_at(0) / 1000.0))),
            103 => Some(("TEMP", format!("{:.1} C", i16_at(0) / 10.0))),
            104 => Some(("HUMID", format!("{:.0} %", f64::from(v[0]) / 2.0))),
            115 => Some(("PRESS", format!("{:.1} hPa", u16_at(0) / 10.0))),
            120 => Some(("PCT", format!("{} %", v[0]))),
            2 => Some(("ANALOG", format!("{:.2}", i16_at(0) / 100.0))),
            136 => Some(("GPS", format!("{:.4} {:.4}", i24_at(0) / 10_000.0, i24_at(3) / 10_000.0))),
            _ => None,
        };
        lines.extend(line.map(|(label, value)| (label.to_string(), value)));
        data = &rest[size..];
    }
    lines
}

/// A repeater's neighbours: how many it hears, then the strongest with their SNR and when
/// it last heard them. Names come from my contacts, else the key prefix.
pub(super) fn neighbour_lines(data: &[u8], names: &HashMap<String, String>) -> Lines {
    let Ok(list) = parse_neighbours(data, 6) else {
        return vec![("NEIGHB".into(), "BAD ANSWER".into())];
    };
    let mut lines = vec![("NEIGHB".to_string(), format!("{} HEARD", list.total))];
    for n in list.neighbours {
        let prefix = hex_encode(&n.pubkey);
        let name = names.get(&prefix).cloned().unwrap_or(prefix);
        let ago = match n.secs_ago.max(0) {
            s @ 0..120 => format!("{s} S"),
            s @ 120..7200 => format!("{} MIN", s / 60),
            s => format!("{} H", s / 3600),
        };
        lines.push((String::new(), format!("{name}  {:.1} dB  {ago}", n.snr)));
    }
    lines
}

/// A trace to a repeater and back: [cmd][tag u32][auth u32][flags][path], the path being my
/// route to it, its own hash, then my route reversed. Flags give the bytes per hash (1 << n).
pub(super) fn trace_frame(tag: u32, key: &[u8], path_len: i8, path: &[u8]) -> Result<Vec<u8>, String> {
    let (n, size) = hops(path_len).ok_or("no route known")?;
    let flags = match size {
        1 => 0,
        2 => 1,
        _ => return Err("3-byte hashes cannot be traced".into()),
    };
    let out = path.get(..n * size).ok_or("route too short")?;
    let mut frame = vec![CMD_SEND_TRACE_PATH];
    frame.extend(tag.to_le_bytes());
    frame.extend(0u32.to_le_bytes());
    frame.push(flags);
    frame.extend(out);
    frame.extend(key.get(..size).ok_or("bad key")?);
    for hop in out.chunks(size).rev() {
        frame.extend(hop);
    }
    Ok(frame)
}

/// The SNR at each hop, if `frame` is the answer to trace `tag`: [0x89][0][path bytes][flags]
/// [tag][auth][hashes][one SNR x4 per hop][SNR x4 of the last leg, heard by my radio].
pub(super) fn trace_answer(frame: &[u8], tag: u32) -> Option<Lines> {
    if *frame.first()? != PUSH_TRACE_DATA || frame.get(4..8)? != tag.to_le_bytes() {
        return None;
    }
    let len = usize::from(*frame.get(2)?);
    let size = 1 << (frame.get(3)? & 3);
    let hashes = frame.get(12..12 + len)?;
    let snrs = frame.get(12 + len..12 + len + len / size)?;
    let last = *frame.get(12 + len + len / size)? as i8;
    let snr = |b: u8| f32::from(b as i8) / 4.0;
    let mut lines: Lines = hashes
        .chunks(size)
        .zip(snrs)
        .enumerate()
        .map(|(i, (hash, &s))| (format!("HOP {}", i + 1), format!("{}  {:.1} dB", hex_encode(hash), snr(s))))
        .collect();
    lines.push(("BACK".into(), format!("{:.1} dB", f32::from(last) / 4.0)));
    Some(lines)
}

/// A node that answered a discovery.
#[derive(Debug, PartialEq)]
pub(super) struct Nearby {
    pub prefix: String,
    pub kind: u8,
    /// How my radio heard it, and how it heard me.
    pub snr: f32,
    pub snr_in: f32,
}

/// The node that answered discovery `tag`, if `frame` is its answer: [0x8E][SNR x4][RSSI]
/// [path len][0x90 | type][its SNR x4 of my request][tag u32][key prefix].
pub(super) fn discover_answer(frame: &[u8], tag: u32) -> Option<Nearby> {
    let (&code, rest) = frame.split_first()?;
    let kind = *rest.get(3)?;
    if code != PUSH_CONTROL_DATA || kind & 0xF0 != DISCOVER_RESP || rest.get(5..9)? != tag.to_le_bytes() {
        return None;
    }
    Some(Nearby {
        prefix: hex_encode(rest.get(9..15)?),
        kind: kind & 0x0F,
        snr: f32::from(rest[0] as i8) / 4.0,
        snr_in: f32::from(rest[4] as i8) / 4.0,
    })
}

/// The nodes that answered, strongest first.
pub(super) fn nearby_lines(mut found: Vec<Nearby>, names: &HashMap<String, String>) -> Lines {
    if found.is_empty() {
        return vec![("NEARBY".into(), "NO ANSWER".into())];
    }
    found.sort_by(|a, b| b.snr.total_cmp(&a.snr));
    found
        .into_iter()
        .map(|n| {
            let kind = if n.kind == 4 { "SENSOR" } else { "RPT" };
            let name = names.get(&n.prefix).cloned().unwrap_or(n.prefix);
            (kind.to_string(), format!("{name}  {:.1}/{:.1} dB", n.snr, n.snr_in))
        })
        .collect()
}
