//! radio/retry.rs
//! A direct message that gets no acknowledgement is sent again, as meshcore_py 2.3.19 (MIT)
//! does in send_msg_with_retry: once more along its route, then once by flood after the
//! route is reset. Each attempt keeps the first one's timestamp; its number makes the packet
//! new, and lets the receiver tell a repeat from a new message.
//!
//! Author: O. Booklage
//! Date: December 2026
//! Licence: GPL-3.0

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Duration;

use meshcore_rs::events::{EventPayload, EventType, MeshCoreEvent, MsgSentInfo};
use meshcore_rs::parsing::{hex_decode, hex_encode};
use meshcore_rs::commands::CommandHandler;
use meshcore_rs::MeshCore;
use tokio::sync::broadcast::{error::RecvError, Receiver};
use tokio::sync::Mutex;

use super::session::save;
use super::FromRadio;
use crate::config::CONTACTS_TIMEOUT;
use crate::history::Record;

const CMD_SEND_TXT_MSG: u8 = 2;
const CMD_RESET_PATH: u8 = 13;
/// Attempts in all, the first one included; the last one floods.
const ATTEMPTS: u8 = 3;

/// A message as the firmware's CMD_SEND_TXT_MSG takes it: [cmd][plain text 0][attempt]
/// [timestamp u32][recipient's 6-byte prefix][text].
pub(super) fn text_frame(attempt: u8, ts: u32, prefix: &[u8], text: &str) -> Vec<u8> {
    let mut frame = vec![CMD_SEND_TXT_MSG, 0, attempt];
    frame.extend(ts.to_le_bytes());
    frame.extend(prefix);
    frame.extend(text.as_bytes());
    frame
}

/// How long one attempt waits for its acknowledgement: the time the radio expects, with
/// meshcore_py's margin.
fn ack_within(sent: &MsgSentInfo) -> Duration {
    Duration::from_millis(u64::from(sent.suggested_timeout) * 6 / 5)
}

/// Watch the first attempt (`sent`) and send again until an attempt is acknowledged. `events`
/// was subscribed before the first send, so a quick acknowledgement is not missed. A late one
/// of a later attempt is written as the first one's, which the message carries.
#[allow(clippy::too_many_arguments)]
pub(super) fn watch(
    radio: &MeshCore,
    events: Receiver<MeshCoreEvent>,
    sent: MsgSentInfo,
    prefix: String,
    ts: u32,
    text: String,
    history: PathBuf,
    tx: &Sender<FromRadio>,
) {
    let commands = radio.commands().clone();
    let tx = tx.clone();
    tokio::spawn(async move {
        if let Err(e) = resend(&commands, events, sent, &prefix, ts, &text, &history, &tx).await {
            tracing::info!("resend to {prefix}: {e:#}");
        }
    });
}

#[allow(clippy::too_many_arguments)]
async fn resend(
    commands: &Mutex<CommandHandler>,
    mut events: Receiver<MeshCoreEvent>,
    first: MsgSentInfo,
    prefix: &str,
    ts: u32,
    text: &str,
    history: &std::path::Path,
    tx: &Sender<FromRadio>,
) -> anyhow::Result<()> {
    let mut tags = vec![first.expected_ack];
    let mut flood = first.message_type == 1;
    let mut wait = ack_within(&first);
    for attempt in 1..=ATTEMPTS {
        if let Some(tag) = acked(&mut events, &tags, wait).await {
            if tag != tags[0] {
                save(history, tx, Record::Ack { tag: hex_encode(&tags[0]) })?;
            }
            return Ok(());
        }
        if attempt == ATTEMPTS {
            break;
        }
        // The route failed twice: forget it, the next attempt floods and finds a new one.
        if attempt == ATTEMPTS - 1 && !flood {
            reset_path(commands, prefix).await?;
        }
        tracing::info!("no ack from {prefix}: attempt {}", attempt + 1);
        let frame = text_frame(attempt, ts, &hex_decode(prefix)?, text);
        let reply = commands
            .lock()
            .await
            .send_multi(&frame, &[EventType::MsgSent, EventType::Error], meshcore_rs::commands::DEFAULT_TIMEOUT)
            .await?;
        let EventPayload::MsgSent(sent) = reply.payload else {
            anyhow::bail!("the radio refused attempt {}", attempt + 1);
        };
        tags.push(sent.expected_ack);
        flood = sent.message_type == 1;
        wait = ack_within(&sent);
    }
    Ok(())
}

/// The first acknowledgement of one of `tags` within `wait`.
async fn acked(events: &mut Receiver<MeshCoreEvent>, tags: &[[u8; 4]], wait: Duration) -> Option<[u8; 4]> {
    let found = async {
        loop {
            match events.recv().await {
                Ok(MeshCoreEvent { payload: EventPayload::Ack { tag }, .. }) if tags.contains(&tag) => return Some(tag),
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return None,
            }
        }
    };
    tokio::time::timeout(wait, found).await.ok().flatten()
}

/// CMD_RESET_PATH takes the whole key: it comes from the radio's contact list.
async fn reset_path(commands: &Mutex<CommandHandler>, prefix: &str) -> anyhow::Result<()> {
    let list = commands.lock().await.get_contacts_with_timeout(0, CONTACTS_TIMEOUT).await?;
    let contact = list
        .iter()
        .find(|c| c.prefix_hex() == prefix)
        .ok_or_else(|| anyhow::anyhow!("not in the radio's contacts"))?;
    let mut frame = vec![CMD_RESET_PATH];
    frame.extend(contact.public_key);
    let reply = commands
        .lock()
        .await
        .send_multi(&frame, &[EventType::Ok, EventType::Error], meshcore_rs::commands::DEFAULT_TIMEOUT)
        .await?;
    anyhow::ensure!(reply.event_type == EventType::Ok, "route not reset");
    Ok(())
}
