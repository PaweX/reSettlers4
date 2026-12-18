//! The frames of one `paks/<name>/` folder, from its TexturePacker JSON files.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::dds::Rect;

#[derive(Deserialize)]
struct Json {
    frames: Vec<JsonFrame>,
    meta: Meta,
}

#[derive(Deserialize)]
struct Meta {
    size: Size,
}

#[derive(Deserialize)]
struct Size {
    w: u32,
    h: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsonFrame {
    filename: String,
    frame: Rect,
    #[serde(default)]
    rotated: bool,
    sprite_source_size: Rect,
    source_size: Size,
}

pub(super) struct Sheet {
    /// The `.dds` beside the JSON file, else the `.png`.
    pub path: PathBuf,
    /// Whether `path` is a PNG.
    pub png: bool,
    /// `meta.size`, which the image header has to agree with.
    pub size: (u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Frame {
    pub sheet: usize,
    /// The trimmed frame in the sheet.
    pub rect: Rect,
    /// Where the trimmed frame sits in the untrimmed canvas (`spriteSourceSize.x/y`).
    pub trim: (u32, u32),
    /// The untrimmed canvas (`sourceSize`).
    pub source: (u32, u32),
}

pub(super) struct Catalogue {
    pub sheets: Vec<Sheet>,
    /// By image index; `None` for an index not listed or listed with an unusable frame.
    pub frames: Vec<Option<Frame>>,
    /// Images listed, usable or not: has to equal the `.gil` image count.
    pub count: usize,
}

/// Far above the largest `.gil` (about 19k images).
const MAX_IMAGE: usize = 1 << 20;

impl Catalogue {
    /// Read `paks/<name>/<N>-<k>.json` (`name` is `N`, or `N-m` for the masks).
    pub fn load(paks: &Path, name: &str) -> Result<Catalogue, String> {
        let dir = s4_formats::path::resolve(paks.join(name));
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut jsons: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")))
            .collect();
        jsons.sort();
        if jsons.is_empty() {
            return Err(format!("{}: no sheets", dir.display()));
        }
        let mut c = Catalogue { sheets: Vec::new(), frames: Vec::new(), count: 0 };
        let mut listed: Vec<bool> = Vec::new();
        for path in jsons {
            let bad = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
            let text = std::fs::read(&path).map_err(|e| bad(&e))?;
            let json: Json = serde_json::from_slice(&text).map_err(|e| bad(&e))?;
            let sheet = c.sheets.len();
            let size = (json.meta.size.w, json.meta.size.h);
            let beside = |ext: &str| s4_formats::path::resolve(path.with_extension(ext));
            let png = !beside("dds").is_file() && beside("png").is_file();
            c.sheets.push(Sheet { path: beside(if png { "png" } else { "dds" }), png, size });
            for f in json.frames {
                // `<index>.png` or `<index>.dds`.
                let image = f.filename.split('.').next().and_then(|s| s.parse::<usize>().ok());
                let image = image.filter(|&i| i < MAX_IMAGE).ok_or_else(|| bad(&format!("frame name {:?}", f.filename)))?;
                if image >= listed.len() {
                    listed.resize(image + 1, false);
                    c.frames.resize(image + 1, None);
                }
                if std::mem::replace(&mut listed[image], true) {
                    return Err(bad(&format!("image {image} listed twice")));
                }
                c.count += 1;
                c.frames[image] = usable(&f, size).then_some(Frame {
                    sheet,
                    rect: f.frame,
                    trim: (f.sprite_source_size.x, f.sprite_source_size.y),
                    source: (f.source_size.w, f.source_size.h),
                });
            }
        }
        Ok(c)
    }

    pub fn frame(&self, image: usize) -> Option<Frame> {
        self.frames.get(image).copied().flatten()
    }

    /// Atlas blocks the usable frames take where they sit in their sheets.
    pub fn blocks(&self) -> u64 {
        let span = |at: u32, len: u32| u64::from((at + len).div_ceil(4) - at / 4);
        self.frames.iter().flatten().map(|f| span(f.rect.x, f.rect.w) * span(f.rect.y, f.rect.h)).sum()
    }

    /// The usable frames on `sheet`, by image index.
    pub fn on_sheet(&self, sheet: usize) -> Vec<(usize, Rect)> {
        let frames = self.frames.iter().enumerate();
        frames.filter_map(|(i, f)| f.filter(|f| f.sheet == sheet).map(|f| (i, f.rect))).collect()
    }
}

/// Not rotated, non-empty, inside the sheet, and the trimmed size agrees with the canvas.
fn usable(f: &JsonFrame, sheet: (u32, u32)) -> bool {
    let (r, s) = (f.frame, f.sprite_source_size);
    let within = |at: u32, len: u32, end: u32| at.checked_add(len).is_some_and(|e| e <= end);
    !f.rotated
        && r.w > 0
        && r.h > 0
        && (r.w, r.h) == (s.w, s.h)
        && within(r.x, r.w, sheet.0)
        && within(r.y, r.h, sheet.1)
        && within(s.x, s.w, f.source_size.w)
        && within(s.y, s.h, f.source_size.h)
}
