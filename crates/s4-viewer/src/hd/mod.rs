//! HD Patch sprites (`Plugins/HDPatch/paks`): the data side.
//!
//! * [`HdRoot::detect`] finds the patch; without it nothing else here is used.
//! * [`Loader`] reads the BC3 blocks of single frames (and team masks) on a worker thread. File
//!   5 is shipped as PNG and is compressed to BC3 instead ([`png`]), on a thread of its own.
//! * [`HdAtlas`] places those block rectangles in the layers of a `Bc3RgbaUnorm` 2D array.
//!
//! Frames are keyed by (file, image) like the original sprites. Whatever is missing or broken is
//! reported as "no HD" for that file, sheet or frame, and the original sprite is drawn.
//! Nothing here touches the GPU.

pub mod atlas;
mod catalogue;
pub mod dds;
pub mod loader;
mod png;

use std::path::{Path, PathBuf};

pub use atlas::{Alloc, BlockPos, HdAtlas};
pub use dds::Blocks;
pub use loader::{HdImage, Loader, Reply};

/// Whether `file` has HD art we use: piles 3, objects 5, icons 7, animals 8, buildings 10..=14, settlers
/// 20..=24, vehicles 30..=32 and 34.
pub fn is_hd_file(file: u32) -> bool {
    matches!(file, 3 | 5 | 7 | 8 | 10..=14 | 20..=24 | 30..=32 | 34)
}

/// Whether `file` is drawn with team masks (`paks/<N>-m`): a frame without its mask is not used.
/// Buildings and the Dark Tribe (13, 23) have none, nor do files 3, 5, 7 and 8: the flags and border
/// stones of file 5 come painted in each player's colour (`5-m.pak` covers only the white ones).
pub fn is_team_file(file: u32) -> bool {
    matches!(file, 20..=22 | 24 | 30..=32 | 34)
}

/// An installed HD patch.
#[derive(Clone, Debug)]
pub struct HdRoot {
    /// `Plugins/HDPatch`, as found on disk.
    dir: PathBuf,
}

impl HdRoot {
    /// The patch installed in the game directory `game_dir`, if any (`paks/`; `paks-lite` alone
    /// has no more resolution than the original and does not count).
    pub fn detect(game_dir: &Path) -> Option<HdRoot> {
        let dir = s4_formats::path::resolve(game_dir.join("Plugins").join("HDPatch"));
        s4_formats::path::resolve(dir.join("paks")).is_dir().then_some(HdRoot { dir })
    }

    fn paks(&self) -> PathBuf {
        s4_formats::path::resolve(self.dir.join("paks"))
    }

    /// Atlas blocks that all frames of `file` (and its team masks) take, 0 if unreadable.
    pub fn blocks(&self, file: u32) -> u64 {
        let paks = self.paks();
        let of = |name: String| catalogue::Catalogue::load(&paks, &name).map_or(0, |c| c.blocks());
        of(file.to_string()) + if is_team_file(file) { of(format!("{file}-m")) } else { 0 }
    }

    /// The patch's team colours (`TEAM_*` in `settings/hd-settings.json`) in player order, or
    /// `None` unless all eight are readable.
    pub fn team_colors(&self) -> Option<[[u8; 3]; 8]> {
        let path = s4_formats::path::resolve(self.dir.join("settings").join("hd-settings.json"));
        let text = std::fs::read_to_string(path).ok()?;
        let json: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
        let names = ["RED", "BLUE", "GREEN", "YELLOW", "PURPLE", "ORANGE", "CYAN", "WHITE"];
        let mut out = [[0; 3]; 8];
        for (colour, name) in out.iter_mut().zip(names) {
            let hex = json.get(format!("TEAM_{name}"))?.as_str()?;
            if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let v = u32::from_str_radix(hex, 16).ok()?;
            *colour = [(v >> 16) as u8, (v >> 8) as u8, v as u8];
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests;
