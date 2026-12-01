//! tiles/mod.rs
//! OpenStreetMap tiles: disk cache (~/.cache/meshvox-term/tiles) and downloads in a
//! background thread, following the OSM tile usage policy. compose.rs draws the map image,
//! icons.rs the node icons.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

mod compose;
mod font;
mod icons;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime};

use image::{imageops, RgbaImage};

use crate::config::{
    IGN_URL, TILES_IN_MEMORY, TILE_MAX_AGE, TILE_PARENT_LEVELS, TILE_RETRY, TILE_URL,
    TILE_USER_AGENT,
};
pub use compose::{
    compose, ring_px, sweep, Look, Mark, ME, SELECTED, SWEEP_STEPS, TARGET_DAY, TARGET_HOUR,
    TARGET_OLD,
};
pub use icons::{initials, name_color, Icon, EXTINCT, OLD, PIN_RED, RECENT, STALE};

type Key = (u8, u32, u32);

/// A tile in the download queue, or one whose download failed (retried after TILE_RETRY).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Waiting,
    Failed(Instant),
}

/// Where the map tiles come from.
#[derive(Clone, Copy, Debug, PartialEq, clap::ValueEnum)]
pub enum Source {
    /// Plan IGN, with OpenStreetMap where IGN has no tile (outside France).
    Ign,
    Osm,
}

impl Source {
    /// The cache of each source: an IGN cache also holds the OSM tiles it fell back to.
    pub fn dir(self) -> PathBuf {
        match self {
            Source::Osm => Tiles::default_dir(),
            Source::Ign => Tiles::default_dir().with_file_name("tiles-ign"),
        }
    }

    /// The addresses of a tile, tried in turn while the previous one answers 404.
    pub fn urls(self, (z, x, y): Key) -> Vec<String> {
        let osm = format!("{TILE_URL}/{z}/{x}/{y}.png");
        match self {
            Source::Osm => vec![osm],
            Source::Ign => vec![
                format!("{IGN_URL}&TILEMATRIX={z}&TILEROW={y}&TILECOL={x}"),
                osm,
            ],
        }
    }

    /// The map's credit line.
    pub fn credit(self) -> &'static str {
        match self {
            Source::Osm => " (c) OpenStreetMap contributors ",
            // Short: the panel can be narrow, and both credits must show.
            Source::Ign => " (c) IGN (c) OSM ",
        }
    }
}

pub struct Tiles {
    pub source: Source,
    dir: PathBuf,
    loaded: HashMap<Key, RgbaImage>,
    /// Tiles asked for and not on disk yet.
    asked: HashMap<Key, Asked>,
    requests: Option<Sender<Key>>,
    done: Receiver<(Key, bool)>,
    done_tx: Sender<(Key, bool)>,
}

impl Tiles {
    /// Tiles of `source` cached in `dir`, downloading the missing ones in a background thread.
    pub fn new(source: Source, dir: PathBuf) -> Tiles {
        let mut tiles = Tiles::offline(dir.clone());
        tiles.source = source;
        let (tx, rx) = mpsc::channel();
        let done = tiles.done_tx.clone();
        std::thread::spawn(move || download(source, &dir, &rx, &done));
        tiles.requests = Some(tx);
        tiles
    }

    /// Cached tiles only: nothing is downloaded.
    pub fn offline(dir: PathBuf) -> Tiles {
        let (done_tx, done) = mpsc::channel();
        Tiles {
            source: Source::Osm,
            dir,
            loaded: HashMap::new(),
            asked: HashMap::new(),
            requests: None,
            done,
            done_tx,
        }
    }

    pub fn default_dir() -> PathBuf {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache")
            })
            .join("meshvox-term/tiles")
    }

    /// Downloads asked for and not done yet.
    #[cfg(test)]
    fn waiting(&self) -> usize {
        self.asked.len()
    }

    /// Tiles still downloading; 0 when nothing is downloaded.
    pub fn downloading(&self) -> usize {
        if self.requests.is_none() {
            return 0;
        }
        self.asked.values().filter(|a| **a == Asked::Waiting).count()
    }

    /// True when new tiles arrived since the last call.
    pub fn poll(&mut self) -> bool {
        let mut arrived = false;
        while let Ok((key, ok)) = self.done.try_recv() {
            if ok {
                self.asked.remove(&key);
                self.loaded.remove(&key);
                arrived = true;
            } else {
                self.asked.insert(key, Asked::Failed(Instant::now()));
            }
        }
        arrived
    }

    fn ask(&mut self, key: Key) {
        match self.asked.get(&key) {
            // Still in the queue: asking again would only add a duplicate download.
            Some(Asked::Waiting) => return,
            Some(Asked::Failed(at)) if at.elapsed() < TILE_RETRY => return,
            _ => {}
        }
        self.asked.insert(key, Asked::Waiting);
        if let Some(tx) = &self.requests {
            let _ = tx.send(key);
        }
    }

    /// The tile if it is on disk; asks for it when missing or stale.
    fn get(&mut self, key: Key) -> Option<&RgbaImage> {
        if !self.loaded.contains_key(&key) {
            let (z, x, y) = key;
            let age = std::fs::metadata(self.dir.join(format!("{z}/{x}/{y}.png")))
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| SystemTime::now().duration_since(t).ok());
            if age.is_none_or(|a| a > TILE_MAX_AGE) || self.cached(key).is_none() {
                self.ask(key);
            }
        }
        self.cached(key)
    }

    /// The tile if it is on disk, without asking for it.
    fn cached(&mut self, key: Key) -> Option<&RgbaImage> {
        if !self.loaded.contains_key(&key) {
            let (z, x, y) = key;
            let img = image::open(self.dir.join(format!("{z}/{x}/{y}.png"))).ok()?;
            if self.loaded.len() >= TILES_IN_MEMORY {
                self.loaded.clear();
            }
            self.loaded.insert(key, img.to_rgba8());
        }
        self.loaded.get(&key)
    }

    /// Until a missing tile arrives: its part of the nearest cached tile above it, enlarged.
    /// Nothing is downloaded for it.
    fn placeholder(&mut self, (z, x, y): Key) -> Option<RgbaImage> {
        for up in 1..=TILE_PARENT_LEVELS.min(z) {
            let Some(parent) = self.cached((z - up, x >> up, y >> up)) else {
                continue;
            };
            let size = parent.width();
            let (side, mask) = (size >> up, (1 << up) - 1);
            let part = imageops::crop_imm(parent, (x & mask) * side, (y & mask) * side, side, side);
            return Some(imageops::resize(
                &part.to_image(),
                size,
                size,
                imageops::FilterType::Triangle,
            ));
        }
        None
    }
}

/// One download at a time; each tile is written whole (temp file, then rename). A source
/// with no tile there (404) passes to the next one.
fn download(source: Source, dir: &Path, requests: &Receiver<Key>, done: &Sender<(Key, bool)>) {
    // A stalled connection must not hold the queue.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    for (z, x, y) in requests {
        let path = dir.join(format!("{z}/{x}/{y}.png"));
        let result = (|| -> anyhow::Result<()> {
            let mut urls = source.urls((z, x, y)).into_iter().peekable();
            let response = loop {
                let url = urls.next().ok_or_else(|| anyhow::anyhow!("no source"))?;
                match agent.get(&url).header("User-Agent", TILE_USER_AGENT).call() {
                    Err(ureq::Error::StatusCode(404)) if urls.peek().is_some() => continue,
                    answer => break answer?,
                }
            };
            let bytes = response.into_body().read_to_vec()?;
            std::fs::create_dir_all(path.parent().unwrap_or(dir))?;
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, bytes)?;
            std::fs::rename(&tmp, &path)?;
            Ok(())
        })();
        if let Err(e) = &result {
            tracing::warn!("tile {z}/{x}/{y}: {e:#}");
        }
        if done.send(((z, x, y), result.is_ok())).is_err() {
            return;
        }
    }
}
