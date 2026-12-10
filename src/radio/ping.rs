//! radio/ping.rs
//! Ping of a repeater or room: a guest login, then a status request; of a companion: a path
//! discovery. In a task of its own.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

use meshcore_rs::commands::{CommandHandler, Destination};
use meshcore_rs::events::{EventDispatcher, EventPayload, EventType, MeshCoreEvent};
use meshcore_rs::parsing::{hex_decode, hex_encode};
use meshcore_rs::{BinaryReqType, MeshCore};
use tokio::sync::Mutex;

use super::{FromRadio, Ping};
use crate::config::PING_TIMEOUT;

/// Ping a node in a task of its own, so the session keeps handling messages meanwhile. The
/// result reaches the interface as FromRadio::Pong.
pub(super) fn ping(radio: &MeshCore, key: &str, prefix: &str, companion: bool, tx: &Sender<FromRadio>) {
    let commands = radio.commands().clone();
    let dispatcher = radio.dispatcher().clone();
    let (key, prefix, tx) = (key.to_string(), prefix.to_string(), tx.clone());
    tokio::spawn(async move {
        let answer = if companion {
            discover_path(commands, dispatcher, &key).await
        } else {
            login_then_status(commands, dispatcher, key).await
        };
        let ping = match answer {
            Ok(pong) => pong,
            Err(e) => {
                tracing::info!("ping {prefix}: {e:#}");
                Ping::Failed(format!("{e:#}"))
            }
        };
        let _ = tx.send(FromRadio::Pong { prefix, ping });
    });
}

/// A repeater only answers clients in its access list, and a login with an empty password
/// joins it as a guest unless the owner set a guest password. Each answer is awaited as
/// long as answer_within() says.
async fn login_then_status(
    commands: Arc<Mutex<CommandHandler>>,
    dispatcher: Arc<EventDispatcher>,
    key: String,
) -> anyhow::Result<Ping> {
    login(&commands, &dispatcher, &key).await?;

    let start = Instant::now();
    let request = Destination::Hex(key);
    let sent = commands
        .lock()
        .await
        .send_binary_req(request, BinaryReqType::Status)
        .await?;
    let filters = HashMap::from([("tag".to_string(), hex_encode(&sent.expected_ack))]);
    let wait = answer_within(sent.suggested_timeout);
    let answer = dispatcher.wait_for_event(Some(EventType::StatusResponse), filters, wait);
    match answer.await {
        Some(MeshCoreEvent {
            payload: EventPayload::Status(status),
            ..
        }) => Ok(Ping::Pong {
            rtt_ms: start.elapsed().as_millis() as u64,
            snr: status.snr,
            battery_mv: status.battery_mv,
            uptime: status.uptime,
            noise: status.noise_floor,
        }),
        _ => anyhow::bail!("no status answer"),
    }
}

/// Log in to a repeater or room as a guest (empty password).
pub(super) async fn login(
    commands: &Mutex<CommandHandler>,
    dispatcher: &EventDispatcher,
    key: &str,
) -> anyhow::Result<()> {
    let sent = commands
        .lock()
        .await
        .send_login(Destination::Hex(key.to_string()), "")
        .await?;
    let wait = answer_within(sent.suggested_timeout);
    let no_filter = HashMap::new;
    let success = dispatcher.wait_for_event(Some(EventType::LoginSuccess), no_filter(), wait);
    let failure = dispatcher.wait_for_event(Some(EventType::LoginFailed), no_filter(), wait);
    // shortcut: login results name no node; fine with one ping at a time.
    tokio::select! {
        Some(_) = success => {}
        Some(_) = failure => anyhow::bail!("login refused"),
        else => anyhow::bail!("no login answer"),
    }
    Ok(())
}

/// How long to wait for an answer: the time the radio expects for this route, with the
/// margin meshcore_py gives it, but never less than PING_TIMEOUT.
pub(super) fn answer_within(suggested_ms: u32) -> Duration {
    PING_TIMEOUT.max(Duration::from_millis(u64::from(suggested_ms) * 5 / 4))
}

/// Frame of a path discovery: [0x34][0][32-byte key].
const CMD_PATH_DISCOVERY: u8 = 0x34;
/// Its answer, pushed later: [0x8D][0][6-byte key prefix][path out][path back], each path
/// as its encoded length (hops in the low 6 bits, hop size - 1 in the top 2) then its hops.
const PUSH_PATH_DISCOVERY: u8 = 0x8D;

/// A companion answers a path discovery, as in MeshVox: the time the answer took, and the
/// hops of the path out. meshcore-rs passes the answer on as raw bytes.
async fn discover_path(
    commands: Arc<Mutex<CommandHandler>>,
    dispatcher: Arc<EventDispatcher>,
    key: &str,
) -> anyhow::Result<Ping> {
    let pub_key = hex_decode(key)?;
    let prefix = pub_key.get(..6).ok_or_else(|| anyhow::anyhow!("bad key"))?.to_vec();
    // Listen before sending, so a quick answer is not missed.
    let mut events = dispatcher.receiver();
    let start = Instant::now();
    let mut frame = vec![CMD_PATH_DISCOVERY, 0];
    frame.extend_from_slice(&pub_key);
    let reply = commands
        .lock()
        .await
        .send_multi(&frame, &[EventType::MsgSent, EventType::Error], meshcore_rs::commands::DEFAULT_TIMEOUT)
        .await?;
    let EventPayload::MsgSent(sent) = reply.payload else {
        anyhow::bail!("the radio refused it");
    };
    let answer = async {
        loop {
            match events.recv().await {
                Ok(MeshCoreEvent { payload: EventPayload::Bytes(bytes), .. }) => {
                    if let Some(hops) = path_answer(&bytes, &prefix) {
                        return Some(hops);
                    }
                }
                Ok(_) => {}
                // A burst of heard packets can outrun this listener: keep listening.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
            }
        }
    };
    match tokio::time::timeout(answer_within(sent.suggested_timeout), answer).await {
        Ok(Some(hops)) => Ok(Ping::Trace {
            rtt_ms: start.elapsed().as_millis() as u64,
            hops,
            snr: None,
        }),
        _ => anyhow::bail!("no answer"),
    }
}

/// The hops of the path out, if `frame` is the path discovery answer of the node `prefix`.
pub(super) fn path_answer(frame: &[u8], prefix: &[u8]) -> Option<u8> {
    let (&code, rest) = frame.split_first()?;
    if code != PUSH_PATH_DISCOVERY || rest.get(1..7)? != prefix {
        return None;
    }
    Some(rest.get(7)? & 0x3F)
}
