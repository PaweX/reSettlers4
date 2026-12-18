//! Reading single frames out of a BC3 (DXT5) DDS sheet without loading the sheet: BC3 is made of
//! independent 16-byte blocks of 4x4 texels, stored row by row.

use std::fs::File;
use std::io;
use std::path::Path;

/// A rectangle in texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// The blocks covering a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocks {
    /// Size in blocks.
    pub bw: u32,
    pub bh: u32,
    /// `bw * bh * 16` bytes, row by row: `write_texture` with `bytes_per_row = bw * 16` and an
    /// extent of `bw * 4` x `bh * 4` texels.
    pub data: Vec<u8>,
    /// The frame's top-left texel within the first block (0..=3 each).
    pub sub: (u32, u32),
}

/// An open sheet.
pub struct Dds {
    file: File,
    pub width: u32,
    pub height: u32,
    /// Offset of the first block.
    start: u64,
}

impl Dds {
    /// Open and check the header: BC3 (`DXT5`, or `DX10` with a BC3 format), a size in multiples
    /// of 4 and a file long enough for the first mip level.
    pub fn open(path: &Path) -> io::Result<Dds> {
        let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_string());
        let file = File::open(path)?;
        let mut h = [0u8; 128];
        read_at(&file, &mut h, 0)?;
        let word = |at: usize| u32::from_le_bytes([h[at], h[at + 1], h[at + 2], h[at + 3]]);
        if &h[..4] != b"DDS " || word(4) != 124 {
            return Err(bad("not a DDS file"));
        }
        let (height, width) = (word(12), word(16));
        let start = match &h[84..88] {
            b"DXT5" => 128,
            b"DX10" => {
                let mut format = [0u8; 4];
                read_at(&file, &mut format, 128)?;
                // DXGI_FORMAT_BC3_{TYPELESS, UNORM, UNORM_SRGB}
                if !matches!(u32::from_le_bytes(format), 76..=78) {
                    return Err(bad("not BC3"));
                }
                148
            }
            _ => return Err(bad("not DXT5")),
        };
        if width == 0 || height == 0 || width % 4 != 0 || height % 4 != 0 || width > 16384 || height > 16384 {
            return Err(bad("bad size"));
        }
        if file.metadata()?.len() < start + width as u64 * height as u64 {
            return Err(bad("truncated"));
        }
        Ok(Dds { file, width, height, start })
    }

    /// The blocks covering `frame`, one read per block row.
    pub fn read_blocks(&self, frame: Rect) -> io::Result<Blocks> {
        let inside = |at: u32, len: u32, end: u32| len > 0 && at.checked_add(len).is_some_and(|e| e <= end);
        if !inside(frame.x, frame.w, self.width) || !inside(frame.y, frame.h, self.height) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame outside the sheet"));
        }
        let (bx, by) = (frame.x / 4, frame.y / 4);
        let bw = (frame.x + frame.w).div_ceil(4) - bx;
        let bh = (frame.y + frame.h).div_ceil(4) - by;
        let row = bw as usize * 16;
        let mut data = vec![0; row * bh as usize];
        for (i, out) in data.chunks_exact_mut(row).enumerate() {
            let block = (by as u64 + i as u64) * (self.width / 4) as u64 + bx as u64;
            read_at(&self.file, out, self.start + block * 16)?;
        }
        Ok(Blocks { bw, bh, data, sub: (frame.x % 4, frame.y % 4) })
    }
}

#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}

#[cfg(windows)]
fn read_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        match file.seek_read(buf, offset)? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => {
                buf = &mut buf[n..];
                offset += n as u64;
            }
        }
    }
    Ok(())
}
