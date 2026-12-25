//! The GPU side of the HD sprites ([`crate::hd`]): the BC3 array, which frames are in it, and the
//! swap of an original sprite instance for its HD one.
//!
//! The scene's instances stay as they are. [`crate::sprites::SpriteRenderer::prepare`] asks here,
//! per instance in view, for an HD replacement; a frame not loaded yet is requested and the
//! original drawn until it arrives.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::time::Instant;

use crate::hd::{Alloc, Blocks, BlockPos, HdAtlas, HdImage, HdRoot, Loader, is_hd_file};
use crate::sprites::{PLAYER_COLORS, SpriteInstance};

/// Instance flag: sample the HD array.
pub const FLAG_HD: u32 = 4;
/// Instance flag: the sprite has a team mask (the SD shader's "team colour" bit).
const FLAG_MASK: u32 = 1;
/// Bytes of HD blocks uploaded per frame; the rest waits for the next one.
const FRAME_BUDGET: usize = 16 << 20;
const LAYER_TEXELS: u32 = 4096;

/// What an instance shows, kept beside it for the HD lookup.
#[derive(Clone, Copy, Debug, Default)]
pub struct HdRef {
    pub file: u32,
    pub image: u32,
    /// The images to load together with it (its job's frames, so an animation switches at once).
    pub first: u32,
    pub count: u32,
    /// `.gil` count of the file.
    pub images: u32,
    /// Size of the original image.
    pub w: u32,
    pub h: u32,
    /// Construction clip: world px cut off the top of the original sprite.
    pub cut: f32,
}

/// A frame in the array.
#[derive(Clone, Copy, Debug)]
struct Slot {
    /// Texel of the frame's top-left, and its layer.
    origin: (u32, u32),
    layer: u32,
    /// The mask's texel and layer.
    mask: Option<((u32, u32), u32)>,
    size: (u32, u32),
    trim: (u32, u32),
    source: (u32, u32),
}

#[derive(Clone, Copy, Debug)]
enum Entry {
    Pending,
    /// No HD for this frame.
    Missing,
    Ready(Slot),
}

/// The HD quad of an original sprite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HdRect {
    pub pos: [f32; 2],
    pub size: [f32; 2],
    /// Frame rows cut off the top (construction).
    pub skip: u32,
}

/// Where the trimmed HD frame goes: `canvas` is the top-left of the whole (uncut) original sprite
/// in world px, `world_w` x `world_h` its size there, `source` the HD canvas covering it, `trim`
/// and `size` the frame within that canvas, `cut` the world px cut off the original's top.
/// `None` when the cut leaves nothing of the frame.
pub fn hd_rect(canvas: (f32, f32), world: (f32, f32), source: (u32, u32), trim: (u32, u32), size: (u32, u32), cut: f32) -> Option<HdRect> {
    let kx = world.0 / source.0 as f32;
    let ky = world.1 / source.1 as f32;
    let x = canvas.0 + trim.0 as f32 * kx;
    let y = canvas.1 + trim.1 as f32 * ky;
    let cut_y = canvas.1 + cut;
    let skip = if cut_y > y { ((cut_y - y) / ky).round() as u32 } else { 0 };
    (skip < size.1).then(|| HdRect { pos: [x, y + skip as f32 * ky], size: [size.0 as f32 * kx, (size.1 - skip) as f32 * ky], skip })
}

/// What to draw for an instance.
pub enum Swap {
    Original,
    /// The clip leaves nothing of the HD frame.
    Nothing,
    Hd(SpriteInstance),
}

/// The instance that draws `slot` in place of `sd` (which shows `r`), encoded for the shader:
/// `origin` the frame's texel, `layer` its layer and (mask layer + 1) << 16, `pal_row` the mask's
/// texel, the frame's width in the flags.
fn hd_instance(sd: &SpriteInstance, r: &HdRef, slot: &Slot) -> Swap {
    let (sw, sh) = slot.source;
    let k = sw / r.w.max(1);
    if k == 0 || sw != r.w * k || sh != r.h * k {
        return Swap::Original;
    }
    // World px per original px (0.5 for half-scale images).
    let scale = sd.size[0] / r.w as f32;
    let canvas = (sd.pos[0], sd.pos[1] - r.cut);
    let world = (r.w as f32 * scale, r.h as f32 * scale);
    let Some(q) = hd_rect(canvas, world, slot.source, slot.trim, slot.size, r.cut) else { return Swap::Nothing };
    let (mask_origin, mask_layer, mask) = match slot.mask {
        Some(((x, y), layer)) => (x | ((y + q.skip) << 16), layer + 1, FLAG_MASK),
        None => (0, 0, 0),
    };
    // Keep the UI bit, the player and the fog.
    let kept = sd.flags & 0x000f_f702;
    Swap::Hd(SpriteInstance {
        pos: q.pos,
        size: q.size,
        origin: slot.origin.0 | ((slot.origin.1 + q.skip) << 16),
        layer: slot.layer | (mask_layer << 16),
        pal_row: mask_origin,
        flags: kept | FLAG_HD | mask | (slot.size.0 << 20),
    })
}

/// Images asked for at once when loading ahead.
const PRELOAD_CHUNK: u32 = 1024;

pub struct HdCache {
    root: HdRoot,
    loader: Loader,
    atlas: HdAtlas,
    frames: HashMap<(u32, u32), Entry>,
    /// Loaded frames not yet uploaded.
    backlog: VecDeque<((u32, u32), Option<HdImage>)>,
    texture: wgpu::Texture,
    /// Team colours in player order (the patch's, else ours).
    pub team_colors: [[u8; 3]; 8],
    last_view: Option<[f32; 3]>,
}

impl HdCache {
    /// The cache for the patch in `game_dir`, if it is installed and the device samples BC.
    pub fn new(device: &wgpu::Device, game_dir: &Path) -> Option<HdCache> {
        let root = HdRoot::detect(game_dir)?;
        if !device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC) {
            tracing::warn!("HD patch found, but the GPU has no BC texture compression: original graphics");
            return None;
        }
        tracing::info!("HD patch graphics on");
        let team_colors = root.team_colors().unwrap_or(PLAYER_COLORS);
        Some(HdCache {
            root: root.clone(),
            loader: Loader::new(root),
            atlas: HdAtlas::new(crate::hd::atlas::MAX_LAYERS.min(device.limits().max_texture_array_layers)),
            frames: HashMap::new(),
            backlog: VecDeque::new(),
            texture: Self::texture_of(device, 1),
            team_colors,
            last_view: None,
        })
    }

    fn texture_of(device: &wgpu::Device, layers: u32) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("HD sprite atlas"),
            size: wgpu::Extent3d { width: LAYER_TEXELS, height: LAYER_TEXELS, depth_or_array_layers: layers },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // Raw sRGB values like the palettes: the shader does fog and linearising itself.
            format: wgpu::TextureFormat::Bc3RgbaUnorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    /// Bytes of the texture, and the number of frames in it.
    pub fn memory(&self) -> (u64, usize) {
        let layers = self.texture.depth_or_array_layers() as u64;
        (layers * (LAYER_TEXELS as u64 * LAYER_TEXELS as u64), self.frames.values().filter(|e| matches!(e, Entry::Ready(_))).count())
    }

    /// Whether frames are requested or loaded and not uploaded yet.
    pub fn busy(&self) -> bool {
        self.loader.pending() || !self.backlog.is_empty()
    }

    /// Once a frame, before the instances are looked up: take what the loader has and upload a
    /// frame's worth of it. `view` is the camera (x, y, zoom). Returns whether the texture was
    /// replaced (bind it again).
    pub fn begin_frame(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, view: [f32; 3]) -> bool {
        if self.last_view.replace(view).is_some_and(|v| v != view) {
            self.atlas.resume();
        }
        let replies = self.loader.poll();
        self.upload(device, queue, replies, FRAME_BUDGET)
    }

    /// Load every frame of `files` (number, `.gil` image count) now, so that they are drawn in HD
    /// from the first frame. Returns as `begin_frame`.
    pub fn preload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, files: &[(u32, u32)]) -> bool {
        let start = Instant::now();
        let files: Vec<_> = files.iter().filter(|f| is_hd_file(f.0)).collect();
        // The texture at its final size at once, with room for what the packing wastes.
        let blocks: u64 = files.iter().map(|f| self.root.blocks(f.0)).sum();
        let layer = u64::from(LAYER_TEXELS / 4).pow(2);
        self.atlas.reserve((blocks + blocks / 4).div_ceil(layer) as u32);
        let grown = self.atlas.layers() > self.texture.depth_or_array_layers();
        if grown {
            self.texture = Self::texture_of(device, self.atlas.layers());
        }
        for &&(file, images) in &files {
            for first in (0..images).step_by(PRELOAD_CHUNK as usize) {
                let range = first..(first + PRELOAD_CHUNK).min(images);
                for i in range.clone() {
                    self.frames.entry((file, i)).or_insert(Entry::Pending);
                }
                self.loader.request(file, range, images);
            }
        }
        let mut replaced = grown;
        while let Some(reply) = self.loader.next_reply() {
            replaced |= self.upload(device, queue, vec![reply], usize::MAX);
            // Hand the staged writes to the GPU instead of piling them up.
            queue.submit([]);
            let _ = device.poll(wgpu::PollType::Wait);
        }
        let (bytes, loaded) = self.memory();
        let numbers: Vec<u32> = files.iter().map(|f| f.0).collect();
        tracing::info!("HD art of files {numbers:?}: {loaded} frames, {} MB of GPU memory, {:.1} s", bytes >> 20, start.elapsed().as_secs_f32());
        replaced
    }

    /// Block until everything requested is in the texture (captures). Returns as `begin_frame`.
    pub fn finish(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        let replies = self.loader.wait();
        self.upload(device, queue, replies, usize::MAX)
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, replies: Vec<crate::hd::Reply>, budget: usize) -> bool {
        for r in replies {
            let file = r.file;
            let mut frames = r.frames.into_iter();
            self.backlog.extend(r.images.map(|i| ((file, i), frames.next().flatten())));
        }
        let mut grown = false;
        let mut bytes = 0;
        while bytes < budget {
            let Some((key, image)) = self.backlog.pop_front() else { break };
            // Ranges overlap the frames of earlier requests: those are done.
            if !matches!(self.frames.get(&key), Some(Entry::Pending)) {
                continue;
            }
            let Some(image) = image else {
                self.frames.insert(key, Entry::Missing);
                continue;
            };
            let main = self.place(device, queue, &image.main, &mut grown);
            let mask = match (&image.mask, &main) {
                (Some(m), Ok(_)) => Some(self.place(device, queue, m, &mut grown)),
                _ => None,
            };
            let reset = matches!(main, Err(Alloc::Reset)) || matches!(mask, Some(Err(Alloc::Reset)));
            if reset {
                // The atlas was emptied: everything visible gets asked for again.
                self.frames.clear();
                self.backlog.clear();
                self.loader.set_generation(self.atlas.generation());
                break;
            }
            let (Ok(main), Ok(mask)) = (main, mask.transpose()) else {
                self.frames.remove(&key);
                continue;
            };
            bytes += image.main.data.len() + image.mask.as_ref().map_or(0, |m| m.data.len());
            let slot = Slot {
                origin: main.texel(image.main.sub),
                layer: main.layer,
                mask: mask.zip(image.mask.as_ref()).map(|(m, b)| (m.texel(b.sub), m.layer)),
                size: image.size,
                trim: image.trim,
                source: image.source,
            };
            self.frames.insert(key, Entry::Ready(slot));
        }
        grown
    }

    /// Allocate room for `blocks` and write them there.
    fn place(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, blocks: &Blocks, grown: &mut bool) -> Result<BlockPos, Alloc> {
        let pos = match self.atlas.alloc(blocks.bw, blocks.bh, Instant::now()) {
            Alloc::At(pos) => pos,
            other => return Err(other),
        };
        if self.atlas.layers() > self.texture.depth_or_array_layers() {
            let new = Self::texture_of(device, self.atlas.layers());
            let mut enc = device.create_command_encoder(&Default::default());
            enc.copy_texture_to_texture(self.texture.as_image_copy(), new.as_image_copy(), self.texture.size());
            queue.submit([enc.finish()]);
            self.texture = new;
            *grown = true;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: pos.x * 4, y: pos.y * 4, z: pos.layer },
                aspect: wgpu::TextureAspect::All,
            },
            &blocks.data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(blocks.bw * 16), rows_per_image: Some(blocks.bh) },
            wgpu::Extent3d { width: blocks.bw * 4, height: blocks.bh * 4, depth_or_array_layers: 1 },
        );
        Ok(pos)
    }

    /// The HD form of `sd`, which shows `r`; asks the loader for a frame not seen yet.
    pub fn swap(&mut self, sd: &SpriteInstance, r: &HdRef) -> Swap {
        if !is_hd_file(r.file) {
            return Swap::Original;
        }
        match self.frames.get(&(r.file, r.image)) {
            Some(Entry::Ready(slot)) => hd_instance(sd, r, slot),
            Some(_) => Swap::Original,
            None => {
                self.request(r);
                Swap::Original
            }
        }
    }

    fn request(&mut self, r: &HdRef) {
        if self.atlas.paused() {
            return;
        }
        let range = if r.image >= r.first && r.image < r.first + r.count { r.first..r.first + r.count } else { r.image..r.image + 1 };
        for i in range.clone() {
            self.frames.entry((r.file, i)).or_insert(Entry::Pending);
        }
        self.loader.request(r.file, range, r.images);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2x frame trimmed by (4, 6) texels in a 40x60 canvas over a 20x30 original at (100, 200).
    fn rect(world: (f32, f32), cut: f32) -> Option<HdRect> {
        hd_rect((100.0, 200.0), world, (40, 60), (4, 6), (30, 50), cut)
    }

    #[test]
    fn placed_over_the_original_and_clipped_like_it() {
        assert_eq!(rect((20.0, 30.0), 0.0), Some(HdRect { pos: [102.0, 203.0], size: [15.0, 25.0], skip: 0 }));
        // A cut above the trimmed frame changes nothing.
        assert_eq!(rect((20.0, 30.0), 2.0), rect((20.0, 30.0), 0.0));
        // Inside it: the rows above the cut line are gone, the bottom stays.
        assert_eq!(rect((20.0, 30.0), 10.0), Some(HdRect { pos: [102.0, 210.0], size: [15.0, 18.0], skip: 14 }));
        // Below it: nothing.
        assert_eq!(rect((20.0, 30.0), 29.0), None);
        // Half-scale images.
        assert_eq!(rect((10.0, 15.0), 0.0), Some(HdRect { pos: [101.0, 201.5], size: [7.5, 12.5], skip: 0 }));
    }

    #[test]
    fn instance_keeps_player_and_fog_and_clips_the_mask_with_the_frame() {
        // A 20x30 original at (100, 200) with 10 rows cut: the instance starts at the cut line.
        let flags = 1 | 2 | (5 << 8) | (200 << 12) | (20 << 20);
        let sd = SpriteInstance { pos: [100.0, 210.0], size: [20.0, 20.0], origin: 0, layer: 0, pal_row: 7, flags };
        let r = HdRef { w: 20, h: 30, cut: 10.0, ..Default::default() };
        let slot = Slot { origin: (401, 802), layer: 2, mask: Some(((41, 42), 3)), size: (30, 50), trim: (4, 6), source: (40, 60) };
        let Swap::Hd(q) = hd_instance(&sd, &r, &slot) else { panic!("no HD instance") };
        assert_eq!((q.pos, q.size), ([102.0, 210.0], [15.0, 18.0]));
        assert_eq!(q.origin, 401 | (816 << 16));
        assert_eq!((q.layer, q.pal_row), (2 | (4 << 16), 41 | (56 << 16)));
        assert_eq!(q.flags, FLAG_MASK | 2 | FLAG_HD | (5 << 8) | (200 << 12) | (30 << 20));
        // Without a mask the team bit is off; a canvas that is no multiple of the original is SD.
        let Swap::Hd(q) = hd_instance(&sd, &r, &Slot { mask: None, ..slot }) else { panic!("no HD instance") };
        assert_eq!((q.flags & FLAG_MASK, q.layer, q.pal_row), (0, 2, 0));
        assert!(matches!(hd_instance(&sd, &r, &Slot { source: (41, 60), ..slot }), Swap::Original));
    }
}
