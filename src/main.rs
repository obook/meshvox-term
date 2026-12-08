//! main.rs
//! meshvox-term: terminal client for MeshCore companion and Meshtastic radios.
//! This file reads the command line, sets up the log and the single-instance lock, then runs
//! either the probe or the interface:
//!   app/ (state and keys), radio/ (the BLE link, in a tokio task), ui/ (drawing),
//!   map.rs and tiles/ (the OpenStreetMap map), history.rs (messages on disk),
//!   tui.rs (screens and main loop), config.rs (settings).
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

mod app;
mod config;
mod framebuffer;
mod geo;
mod history;
mod map;
mod probe;
mod radio;
mod tiles;
mod tui;
mod ui;

use std::io::Write;
use std::time::Duration;

use clap::Parser;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// BLE name or address of the radio (default: the first "MeshCore-..." found).
    #[arg(long)]
    device: Option<String>,
    /// USB serial port of a MeshCore radio with the Companion USB firmware (e.g.
    /// /dev/ttyACM0 or COM3), instead of Bluetooth.
    #[arg(long, value_name = "PORT", conflicts_with = "device")]
    serial: Option<String>,
    /// Connect, print the radio's state and exit.
    #[arg(long)]
    probe: bool,
    /// Send a text command to a MeshCore radio (e.g. "set ui.backlight_on_keys 1"), print
    /// its reply and exit.
    #[arg(long, value_name = "COMMAND", conflicts_with = "probe")]
    cli: Option<String>,
    /// How the map image is shown; "auto" asks the terminal (iTerm2 images in Konsole).
    #[arg(long, value_enum, default_value = "auto")]
    image: ImageMode,
    /// Map tiles: Plan IGN (OpenStreetMap outside France) or OpenStreetMap.
    #[arg(long, value_enum, default_value = "ign")]
    tiles: tiles::Source,
    /// Linux console look: ASCII symbols and a radar of letters instead of the map image
    /// (automatic when TERM=linux).
    #[arg(long)]
    console: bool,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum ImageMode {
    Auto,
    Sixel,
    Kitty,
    Iterm2,
    Halfblocks,
}

/// Set while the TUI runs: logs go to this file, opened once.
static TUI_LOG: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();

fn main() -> anyhow::Result<()> {
    // RUST_LOG prints to stderr. The TUI owns the terminal: it logs to a file instead.
    let verbose = std::env::var_os("RUST_LOG").is_some();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("meshvox_term=info")),
        )
        .with_ansi(false)
        .with_writer(move || -> Box<dyn Write> {
            if let Some(file) = TUI_LOG.get() {
                Box::new(file)
            } else if verbose {
                Box::new(std::io::stderr())
            } else {
                Box::new(std::io::sink())
            }
        })
        .init();

    let cli = Cli::parse();
    let _lock = single_instance(&runtime_dir().join("meshvox-term.lock"))?;
    // The project was called loraterm, and meshcore-m5 before that: its history and tile
    // cache move to the new name, before --probe can write a new history. Newest name first.
    let moved = [
        history::default_path().parent().map(|p| p.to_path_buf()),
        tiles::Tiles::default_dir().parent().map(|p| p.to_path_buf()),
    ];
    for new in moved.into_iter().flatten() {
        for old in ["loraterm", "meshcore-m5"] {
            if let Err(e) = history::carry_over(&new.with_file_name(old), &new) {
                tracing::warn!("{} not moved from {old}: {e}", new.display());
            }
        }
    }
    // tokio runs asynchronous tasks; the BLE library (meshcore-rs on btleplug) needs it.
    let rt = tokio::runtime::Runtime::new()?;
    if cli.probe {
        return rt.block_on(probe::probe(cli.device.as_deref(), cli.serial.as_deref()));
    }
    if let Some(command) = &cli.cli {
        return rt.block_on(probe::cli(
            cli.device.as_deref(),
            cli.serial.as_deref(),
            command,
        ));
    }

    let history_path = history::default_path();
    let records = history::load(&history_path)?;
    let label = cli
        .serial
        .clone()
        .or_else(|| cli.device.clone())
        .unwrap_or_else(|| radio::ANY_RADIO.into());
    let mut app = app::App::new(&label, records);
    let names_path = history::names_path(&history_path);
    let names = history::load_names(&names_path);
    (app.channels, app.names, app.regions) = (names.channels, names.nodes, names.regions);
    app.ascii = cli.console || is_console(std::env::var("TERM").ok().as_deref());
    let _ = TUI_LOG.set(std::fs::File::create(log_path())?);
    // The Linux console shows the map on its framebuffer when the app may write it.
    let fb = if app.ascii {
        match framebuffer::Framebuffer::open() {
            Ok(fb) => fb,
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                if !radar_anyway()? {
                    return Ok(());
                }
                None
            }
            Err(e) => {
                tracing::info!("map: /dev/fb0: {e}, letter radar");
                None
            }
        }
    } else {
        None
    };
    // A channel: the radio task sends its updates (FromRadio), the interface reads them.
    let (tx, rx) = std::sync::mpsc::channel();
    let cli_device = cli.device.clone();
    let cli_image = cli.image;
    let (cmds, radio_task) = radio::spawn(&rt, cli.device, cli.serial, history_path, tx);

    let mut terminal = ratatui::init();
    // Asks the terminal how it shows images (Kitty, Sixel...); half blocks work everywhere.
    let mut picker = if app.ascii {
        // No images on the Linux console: nothing to ask the terminal.
        ratatui_image::picker::Picker::halfblocks()
    } else {
        ratatui_image::picker::Picker::from_query_stdio().unwrap_or_else(|e| {
            tracing::warn!("terminal image query failed: {e}");
            ratatui_image::picker::Picker::halfblocks()
        })
    };
    use ratatui_image::picker::ProtocolType;
    match cli_image {
        ImageMode::Auto => {
            // ratatui-image keeps Konsole on half blocks (its old Sixel bugs); Konsole 26.08 shows
            // iTerm2 images well, in full color.
            if std::env::var_os("KONSOLE_VERSION").is_some()
                && picker.protocol_type() == ProtocolType::Halfblocks
            {
                picker.set_protocol_type(ProtocolType::Iterm2);
            }
        }
        ImageMode::Sixel => picker.set_protocol_type(ProtocolType::Sixel),
        ImageMode::Kitty => picker.set_protocol_type(ProtocolType::Kitty),
        ImageMode::Iterm2 => picker.set_protocol_type(ProtocolType::Iterm2),
        ImageMode::Halfblocks => picker.set_protocol_type(ProtocolType::Halfblocks),
    }
    tracing::info!(
        "map: {:?}, font {:?}",
        picker.protocol_type(),
        picker.font_size()
    );
    // The letter radar of the Linux console needs no tiles: nothing is downloaded then.
    let tiles = if app.ascii && fb.is_none() {
        tiles::Tiles::offline(cli.tiles.dir())
    } else {
        tiles::Tiles::new(cli.tiles, cli.tiles.dir())
    };
    let mut map = ui::MapState::new(picker, tiles, fb);
    let result = tui::run_tui(&mut terminal, &mut app, &mut map, &rx, &cmds, &names_path);
    ratatui::restore();

    // Let the radio task disconnect, so a phone can connect to the radio again. It cannot
    // while still connecting or starting: drop the link from here then.
    drop(cmds);
    while let Ok(update) = rx.try_recv() {
        app.apply(update);
    }
    drop(rx);
    let finished = rt
        .block_on(async { tokio::time::timeout(Duration::from_secs(3), radio_task).await })
        .is_ok();
    // The radio task announces each radio before connecting to it.
    let name = match &app.link {
        radio::Link::Connected(name) => Some(name.clone()),
        radio::Link::Searching(name) if name != radio::ANY_RADIO => Some(name.clone()),
        _ => cli_device,
    };
    // A serial port closes with the process: only a Bluetooth link is dropped by hand.
    let name = name.filter(|n| !radio::is_serial_port(n));
    if let (false, Some(name)) = (finished, name) {
        let _ = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(3), radio::ble_disconnect(&name)).await
        });
    }
    result
}

/// TUI log, on the per-user tmpfs (private, cleared at logout).
fn log_path() -> std::path::PathBuf {
    runtime_dir().join("meshvox-term.log")
}

/// On the Linux console, when the user may not write the framebuffer: say how to get the
/// map, and ask whether to go on with the letter radar. Enter means yes; "n" quits.
fn radar_anyway() -> std::io::Result<bool> {
    eprint!(
        "The map on the Linux console needs write access to /dev/fb0, given to the video group.\n\
         Add yourself to it, then log out and back in:\n\n    sudo usermod -aG video $USER\n\n\
         Continue with the letter radar instead of the map? [Y/n] "
    );
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(!answer.trim().to_lowercase().starts_with('n'))
}

/// The Linux console, a terminal without a desktop: TERM is "linux" there.
fn is_console(term: Option<&str>) -> bool {
    term == Some("linux")
}

fn runtime_dir() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, Into::into)
}

/// Two instances fight over the radio and BlueZ sends every notification to both: allow one.
/// The lock lives as long as the returned file.
fn single_instance(path: &std::path::Path) -> anyhow::Result<std::fs::File> {
    let file = std::fs::File::create(path)?;
    if file.try_lock().is_err() {
        anyhow::bail!("meshvox-term is already running (quit the other one first)");
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_linux_console_is_detected_from_term() {
        assert!(super::is_console(Some("linux")));
        assert!(!super::is_console(Some("xterm-256color")));
        assert!(!super::is_console(None));
    }

    #[test]
    fn only_one_instance_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lock");
        let first = super::single_instance(&path).unwrap();
        assert!(super::single_instance(&path).is_err());
        drop(first);
        assert!(super::single_instance(&path).is_ok());
    }
}
