//! radio/pair_system.rs
//! Pairing outside Linux: no BlueZ agent to answer the PIN request, so the system's own
//! Bluetooth settings pair the radio, with the PIN its screen shows.
//!
//! Author: O. Booklage
//! Date: December 2026
//! Licence: GPL-3.0

use std::sync::mpsc::Sender;

use tokio::sync::mpsc::UnboundedReceiver;

use super::{FromRadio, ToRadio};

/// Refuses: the system pairs the radio, not the app.
pub(super) async fn pair(
    _device: Option<&str>,
    _tx: &Sender<FromRadio>,
    _cmds: &mut UnboundedReceiver<ToRadio>,
) -> anyhow::Result<String> {
    anyhow::bail!(
        "pair the radio in the system's Bluetooth settings, with the PIN its screen shows"
    )
}
