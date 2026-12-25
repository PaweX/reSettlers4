//! PNG sheets (file 5). A PNG cannot be read in part, so a sheet is decoded once, every frame on
//! it is compressed to BC3 and the pixels are dropped: a quarter of their size is kept, and the
//! frames go into the same atlas as those read out of the DDS sheets.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader};
use std::path::Path;

use rayon::prelude::*;

use super::dds::{Blocks, Rect};

/// The frames of the sheet at `path` (which has to be `size` texels), by image index. `frames` is
/// what the JSON lists on it, each inside the sheet.
pub fn compress_frames(path: &Path, size: (u32, u32), frames: &[(usize, Rect)]) -> io::Result<HashMap<usize, Blocks>> {
    let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_string());
    if size.0 > 8192 || size.1 > 8192 {
        return Err(bad("bad size"));
    }
    let mut reader = png::Decoder::new(BufReader::new(File::open(path)?)).read_info().map_err(io::Error::other)?;
    let info = reader.info();
    if (info.width, info.height) != size {
        return Err(bad("size differs from the JSON"));
    }
    if (info.color_type, info.bit_depth) != (png::ColorType::Rgba, png::BitDepth::Eight) {
        return Err(bad("not 8-bit RGBA"));
    }
    let mut rgba = vec![0; reader.output_buffer_size()];
    reader.next_frame(&mut rgba).map_err(io::Error::other)?;
    Ok(frames.par_iter().map(|&(image, rect)| (image, compress(&rgba, size.0, rect))).collect())
}

/// `rect` of the `width` texels wide RGBA sheet as BC3 blocks starting at its top-left.
fn compress(rgba: &[u8], width: u32, rect: Rect) -> Blocks {
    let row = rect.w as usize * 4;
    let mut pixels = Vec::with_capacity(row * rect.h as usize);
    for y in rect.y..rect.y + rect.h {
        let at = (y as usize * width as usize + rect.x as usize) * 4;
        pixels.extend_from_slice(&rgba[at..at + row]);
    }
    let format = texpresso::Format::Bc3;
    let (w, h) = (rect.w as usize, rect.h as usize);
    let mut data = vec![0; format.compressed_size(w, h)];
    // Weighted by alpha: the colour of transparent texels does not matter.
    let params = texpresso::Params { algorithm: texpresso::Algorithm::RangeFit, weigh_colour_by_alpha: true, ..Default::default() };
    format.compress(&pixels, w, h, params, &mut data);
    Blocks { bw: rect.w.div_ceil(4), bh: rect.h.div_ceil(4), data, sub: (0, 0) }
}
