//! Where loaded frames go: a shelf packer over the layers of a 4096² BC3 array, in units of 4x4
//! blocks. The array grows by doubling up to a cap; when full, everything is dropped at once.

use std::time::{Duration, Instant};

/// Edge of a layer in blocks (4096 texels).
pub const LAYER_BLOCKS: u32 = 1024;
/// 256 layers of 16 MB = 4 GB: all the art of all five races fits.
pub const MAX_LAYERS: u32 = 256;
/// Layers added at a time once there are this many.
const GROWTH: u32 = 8;
/// Filling up again this soon after a reset means the view needs more than the cap.
const THRASH: Duration = Duration::from_secs(2);

/// Top-left block of an allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockPos {
    pub x: u32,
    pub y: u32,
    pub layer: u32,
}

impl BlockPos {
    /// The texel in the layer of a frame placed here whose [`super::Blocks::sub`] is `sub`.
    pub fn texel(self, sub: (u32, u32)) -> (u32, u32) {
        (self.x * 4 + sub.0, self.y * 4 + sub.1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alloc {
    At(BlockPos),
    /// The atlas was full and has been emptied: forget every slot and pending request (the
    /// generation changed) and ask again for what is visible.
    Reset,
    /// No room, and nothing was emptied: it filled up again right after a reset (then
    /// [`HdAtlas::paused`] is set), or the size can never fit. Keep the slots, drop this one.
    Full,
}

pub struct HdAtlas {
    max_layers: u32,
    /// Layers the texture has to have.
    layers: u32,
    /// Cursor: layer, position in the shelf, shelf height.
    layer: u32,
    x: u32,
    y: u32,
    shelf: u32,
    generation: u64,
    last_reset: Option<Instant>,
    paused: bool,
}

impl Default for HdAtlas {
    fn default() -> Self {
        HdAtlas::new(MAX_LAYERS)
    }
}

impl HdAtlas {
    pub fn new(max_layers: u32) -> HdAtlas {
        let max_layers = max_layers.max(1);
        HdAtlas { max_layers, layers: 1, layer: 0, x: 0, y: 0, shelf: 0, generation: 0, last_reset: None, paused: false }
    }

    /// Layers the texture needs: 1, 2, 4, 8, 16, 24, … up to the cap; never shrinks.
    pub fn layers(&self) -> u32 {
        self.layers
    }

    /// The most layers there can be.
    pub fn max_layers(&self) -> u32 {
        self.max_layers
    }

    /// Have at least `layers` from the start (up to the cap), sparing the growth on the way.
    pub fn reserve(&mut self, layers: u32) {
        self.layers = self.layers.max(layers.min(self.max_layers));
    }

    /// Counts the resets; pass it to [`super::Loader::set_generation`].
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether to stop requesting until [`HdAtlas::resume`].
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// The view or zoom changed: request again (the next full atlas is emptied).
    pub fn resume(&mut self) {
        if self.paused {
            self.paused = false;
            self.last_reset = None;
        }
    }

    /// Room for `bw` x `bh` blocks.
    pub fn alloc(&mut self, bw: u32, bh: u32, now: Instant) -> Alloc {
        if bw == 0 || bh == 0 || bw > LAYER_BLOCKS || bh > LAYER_BLOCKS {
            return Alloc::Full;
        }
        if self.x + bw > LAYER_BLOCKS {
            self.x = 0;
            self.y += self.shelf;
            self.shelf = 0;
        }
        if self.y + bh > LAYER_BLOCKS {
            if self.layer + 1 >= self.max_layers {
                if self.last_reset.is_some_and(|t| now.duration_since(t) < THRASH) {
                    self.paused = true;
                    return Alloc::Full;
                }
                self.reset(now);
                return Alloc::Reset;
            }
            self.layer += 1;
            (self.x, self.y, self.shelf) = (0, 0, 0);
            if self.layer >= self.layers {
                self.layers = (self.layers + self.layers.min(GROWTH)).min(self.max_layers);
            }
        }
        let at = BlockPos { x: self.x, y: self.y, layer: self.layer };
        self.x += bw;
        self.shelf = self.shelf.max(bh);
        Alloc::At(at)
    }

    fn reset(&mut self, now: Instant) {
        (self.layer, self.x, self.y, self.shelf) = (0, 0, 0, 0);
        self.generation += 1;
        self.last_reset = Some(now);
    }
}
