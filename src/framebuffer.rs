//! framebuffer.rs
//! The map on the Linux console. The console shows no terminal images, so the map's pixels
//! go straight to the framebuffer (/dev/fb0), over the empty cells of the map panel, after
//! each drawing of the text.
//!
//! Author: O. Booklage
//! Date: December 2026
//! Licence: GPL-3.0

use std::fs::{self, File};
#[cfg(unix)]
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};

use image::RgbaImage;

/// The console draws its cells over the map again after a switch from another console or
/// a screen blank: the map is painted again at least this often.
const REPAINT: Duration = Duration::from_secs(1);

pub struct Framebuffer {
    file: File,
    /// Screen size in pixels.
    size: (u32, u32),
    /// Bytes per row of pixels.
    stride: u64,
    /// This console, as /sys/class/tty/tty0/active names it ("tty4").
    tty: String,
    /// The map, and its top left corner in pixels.
    image: Option<RgbaImage>,
    origin: (u32, u32),
    /// The map or its place changed since the last paint.
    changed: bool,
    painted: Option<Instant>,
    /// The map panel was drawn in this frame / the map is on the screen.
    drawn: bool,
    on_screen: bool,
}

impl Framebuffer {
    /// The framebuffer behind this Linux console. None when the app does not run on a
    /// 32-bit virtual console (the letter radar stays then); an error when it may not write
    /// /dev/fb0.
    pub fn open() -> std::io::Result<Option<Framebuffer>> {
        let Some((tty, size, stride)) = console() else {
            return Ok(None);
        };
        let file = File::options().write(true).open("/dev/fb0")?;
        tracing::info!("map: framebuffer {size:?} on {tty}");
        Ok(Some(Framebuffer {
            file,
            size,
            stride,
            tty,
            image: None,
            origin: (0, 0),
            changed: false,
            painted: None,
            drawn: false,
            on_screen: false,
        }))
    }

    /// Pixel size of a character cell on a console of `cols` x `rows` cells.
    // shortcut: takes the virtual size as the visible one (true without panning); read
    // FBIOGET_VSCREENINFO if a console scrolls its framebuffer.
    pub fn cell(&self, cols: u16, rows: u16) -> (u32, u32) {
        (
            self.size.0 / u32::from(cols.max(1)),
            self.size.1 / u32::from(rows.max(1)),
        )
    }

    /// A new map image.
    pub fn set_image(&mut self, image: RgbaImage) {
        self.image = Some(image);
        self.changed = true;
    }

    /// The map panel is drawn in this frame, its inside starting at `origin` (pixels).
    pub fn drawn_at(&mut self, origin: (u32, u32)) {
        self.changed |= origin != self.origin;
        self.origin = origin;
        self.drawn = true;
    }

    /// After each frame: paint the map when it changed, when this console comes back, or
    /// every REPAINT. True when the map left the screen: the terminal must be redrawn whole
    /// to erase its pixels.
    pub fn paint(&mut self) -> bool {
        if !std::mem::take(&mut self.drawn) {
            self.painted = None;
            return std::mem::take(&mut self.on_screen);
        }
        let active = fs::read_to_string("/sys/class/tty/tty0/active")
            .is_ok_and(|active| active.trim() == self.tty);
        if !active {
            // Another console shows the same framebuffer: paint as soon as this one is back.
            self.painted = None;
            return false;
        }
        let due = self.changed || self.painted.is_none_or(|t| t.elapsed() >= REPAINT);
        if let (true, Some(image)) = (due, &self.image) {
            if let Err(e) = blit(&self.file, self.stride, self.origin, image) {
                tracing::warn!("map: framebuffer write failed: {e}");
            }
            self.changed = false;
            self.painted = Some(Instant::now());
            self.on_screen = true;
        }
        false
    }
}

/// This virtual console ("tty4"), and the size in pixels and bytes per row of its 32-bit
/// framebuffer; None in a terminal window, over SSH or in a desktop (/dev/pts/N).
fn console() -> Option<(String, (u32, u32), u64)> {
    let stdin = fs::read_link("/proc/self/fd/0").ok()?;
    let tty = stdin.file_name()?.to_str()?.to_string();
    let number = tty.strip_prefix("tty")?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let sys = |name: &str| fs::read_to_string(format!("/sys/class/graphics/fb0/{name}")).ok();
    if sys("bits_per_pixel")?.trim() != "32" {
        tracing::info!("map: framebuffer is not 32-bit, letter radar");
        return None;
    }
    let size = sys("virtual_size")?;
    let (w, h) = size.trim().split_once(',')?;
    let size = (w.parse().ok()?, h.parse().ok()?);
    let stride = sys("stride")?.trim().parse().ok()?;
    Some((tty, size, stride))
}

/// Write `image` into a 32-bit framebuffer of `stride` bytes per row, its top left corner
/// at `origin` (pixels).
// shortcut: assumes the XRGB8888 layout of 32-bit DRM consoles (bytes B, G, R, X); read
// FBIOGET_VSCREENINFO if a console shows wrong colors.
#[cfg(unix)]
fn blit(file: &File, stride: u64, origin: (u32, u32), image: &RgbaImage) -> std::io::Result<()> {
    let mut row = Vec::with_capacity(image.width() as usize * 4);
    for (y, pixels) in image.rows().enumerate() {
        row.clear();
        for p in pixels {
            row.extend_from_slice(&[p[2], p[1], p[0], 255]);
        }
        let at = (u64::from(origin.1) + y as u64) * stride + u64::from(origin.0) * 4;
        file.write_all_at(&row, at)?;
    }
    Ok(())
}

/// No framebuffer outside Unix: console() finds no virtual console there.
#[cfg(not(unix))]
fn blit(_file: &File, _stride: u64, _origin: (u32, u32), _image: &RgbaImage) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use image::Rgba;
    use std::io::Read;

    #[test]
    fn blit_writes_bgrx_rows_at_the_origin() {
        let mut image = RgbaImage::new(2, 2);
        image.put_pixel(0, 0, Rgba([10, 20, 30, 255]));
        image.put_pixel(1, 1, Rgba([40, 50, 60, 255]));
        // A 4 x 3 screen of 16 bytes per row, the image at (1, 1).
        let mut file = tempfile::tempfile().unwrap();
        file.set_len(48).unwrap();
        blit(&file, 16, (1, 1), &image).unwrap();
        let mut screen = vec![];
        file.read_to_end(&mut screen).unwrap();
        assert_eq!(
            &screen[20..24],
            &[30, 20, 10, 255],
            "pixel (0, 0) at screen (1, 1)"
        );
        assert_eq!(
            &screen[40..44],
            &[60, 50, 40, 255],
            "pixel (1, 1) at screen (2, 2)"
        );
        assert_eq!(&screen[0..16], &[0; 16], "the first row stays untouched");
    }
}
