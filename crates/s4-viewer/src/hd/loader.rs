//! The worker threads that turn "images a..b of file N" into BC3 block rectangles.
//!
//! Each owns the catalogues (read on the first request for a file) and the open sheets of its
//! files. There are two, so that decoding PNG sheets ([`super::png`]) does not hold up the files
//! whose frames are only read. A thread starts with its first request and ends when the
//! [`Loader`] is dropped.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};

use rayon::prelude::*;

use super::catalogue::{Catalogue, Frame};
use super::dds::{Blocks, Dds};
use super::{HdRoot, is_team_file, png};

/// The file with PNG sheets, loaded by the second thread.
const PNG_FILE: u32 = 5;

/// One frame in HD. All sizes in texels of the HD art.
#[derive(Clone, Debug)]
pub struct HdImage {
    pub main: Blocks,
    /// Team mask (red = weight of the player colour), for team files. Same size, trim and canvas
    /// as `main`, its own [`Blocks::sub`].
    pub mask: Option<Blocks>,
    /// Size of the trimmed frame.
    pub size: (u32, u32),
    /// Top-left of the frame within the canvas.
    pub trim: (u32, u32),
    /// The canvas, which covers the original image exactly.
    pub source: (u32, u32),
}

impl HdImage {
    /// The HD scale against the original image of `w` x `h` (its `.gfx` header), or `None` when
    /// the canvas is not the same whole multiple of both: draw the original then.
    pub fn scale(&self, w: u32, h: u32) -> Option<u32> {
        let (sw, sh) = self.source;
        let k = sw.checked_div(w)?;
        (k >= 1 && Some(sw) == w.checked_mul(k) && Some(sh) == h.checked_mul(k)).then_some(k)
    }
}

/// The answer to [`Loader::request`].
#[derive(Debug)]
pub struct Reply {
    pub file: u32,
    pub images: Range<u32>,
    /// `frames[i]` is image `images.start + i`; `None` = no HD, draw the original.
    pub frames: Vec<Option<HdImage>>,
    generation: u64,
}

struct Request {
    file: u32,
    images: Range<u32>,
    image_count: u32,
    generation: u64,
}

pub struct Loader {
    root: HdRoot,
    /// The DDS thread and the PNG thread.
    workers: [Option<Worker>; 2],
    /// Shared so that the workers skip what was asked for before a reset.
    generation: Arc<AtomicU64>,
}

struct Worker {
    requests: Sender<Request>,
    replies: Receiver<Reply>,
    /// Requests sent and not yet answered.
    pending: usize,
}

impl Loader {
    pub fn new(root: HdRoot) -> Loader {
        Loader { root, workers: [None, None], generation: Arc::default() }
    }

    /// Ask for `images` of `file`, which has `image_count` images in its `.gil`. Answered by
    /// exactly one [`Reply`], unless the generation changes first.
    pub fn request(&mut self, file: u32, images: Range<u32>, image_count: u32) {
        let generation = self.generation.load(Ordering::Relaxed);
        let lane = usize::from(file == PNG_FILE);
        let worker = self.workers[lane].get_or_insert_with(|| {
            let (tx, requests) = channel();
            // Bounded: when loading ahead, the thread waits for the upload instead of piling
            // up frames in memory.
            let (replies, rx) = sync_channel(2);
            let (root, current) = (self.root.clone(), self.generation.clone());
            let name = ["hd-loader", "hd-png"][lane];
            let spawned = std::thread::Builder::new().name(name.into()).spawn(move || run(root, requests, replies, current));
            if let Err(e) = spawned {
                tracing::warn!("HD loader thread: {e}");
            }
            Worker { requests: tx, replies: rx, pending: 0 }
        });
        if worker.requests.send(Request { file, images, image_count, generation }).is_ok() {
            worker.pending += 1;
        }
    }

    /// Drop everything asked for so far: no replies for it will be returned. `generation` must
    /// differ from the current one ([`super::HdAtlas::generation`]).
    pub fn set_generation(&mut self, generation: u64) {
        self.generation.store(generation, Ordering::Relaxed);
    }

    /// Whether requests are unanswered.
    pub fn pending(&self) -> bool {
        self.workers.iter().flatten().any(|w| w.pending > 0)
    }

    /// The replies that have arrived.
    pub fn poll(&mut self) -> Vec<Reply> {
        let current = self.generation.load(Ordering::Relaxed);
        let mut out = Vec::new();
        for w in self.workers.iter_mut().flatten() {
            while let Ok(reply) = w.replies.try_recv() {
                w.take(reply, current, &mut out);
            }
        }
        out
    }

    /// Block for the next reply; `None` when nothing is pending.
    pub fn next_reply(&mut self) -> Option<Reply> {
        let current = self.generation.load(Ordering::Relaxed);
        let mut out = Vec::new();
        for w in self.workers.iter_mut().flatten() {
            while w.pending > 0 && out.is_empty() {
                match w.replies.recv() {
                    Ok(reply) => w.take(reply, current, &mut out),
                    // The worker is gone.
                    Err(_) => w.pending = 0,
                }
            }
            if !out.is_empty() {
                break;
            }
        }
        out.pop()
    }

    /// Block until nothing is pending and return the replies (deterministic captures and tests).
    pub fn wait(&mut self) -> Vec<Reply> {
        std::iter::from_fn(|| self.next_reply()).collect()
    }
}

impl Worker {
    fn take(&mut self, reply: Reply, current: u64, out: &mut Vec<Reply>) {
        self.pending = self.pending.saturating_sub(1);
        if reply.generation == current {
            out.push(reply);
        }
    }
}

fn run(root: HdRoot, requests: Receiver<Request>, replies: SyncSender<Reply>, current: Arc<AtomicU64>) {
    let mut worker = Sheets { paks: root.paks(), files: HashMap::new(), warned: HashSet::new() };
    for r in requests {
        // A stale request is still answered, so that the pending count stays right.
        let frames = if r.generation == current.load(Ordering::Relaxed) {
            worker.load(r.file, r.images.clone(), r.image_count)
        } else {
            Vec::new()
        };
        if replies.send(Reply { file: r.file, images: r.images, frames, generation: r.generation }).is_err() {
            break;
        }
    }
}

/// A `paks/` folder with its sheets, opened as needed (`None` = unusable).
struct Folder {
    catalogue: Catalogue,
    sheets: HashMap<usize, Option<Sheet>>,
}

enum Sheet {
    /// Frames are read out of the file as they are asked for.
    Dds(Dds),
    /// Every frame, compressed when the sheet was first needed.
    Png(HashMap<usize, Blocks>),
}

struct File {
    main: Folder,
    mask: Option<Folder>,
}

struct Sheets {
    paks: std::path::PathBuf,
    /// `None` = no HD for this file.
    files: HashMap<u32, Option<File>>,
    /// Files whose frame problems have been logged.
    warned: HashSet<u32>,
}

impl Sheets {
    fn load(&mut self, file: u32, images: Range<u32>, image_count: u32) -> Vec<Option<HdImage>> {
        let paks = &self.paks;
        let entry = self.files.entry(file).or_insert_with(|| {
            open_file(paks, file, image_count as usize).map_err(|e| tracing::warn!("HD file {file}: {e}")).ok()
        });
        let Some(f) = entry else { return images.map(|_| None).collect() };
        // Sheets first, several at once (PNG sheets are decoded whole); then the frames.
        let range = images.start as usize..images.end as usize;
        f.main.open_sheets(range.clone());
        if let Some(mask) = &mut f.mask {
            mask.open_sheets(range);
        }
        let f = &*f;
        let loaded: Vec<_> = images.clone().into_par_iter().map(|image| load_image(f, image as usize)).collect();
        let mut problem = None;
        let out = images.zip(loaded).map(|(image, r)| r.map_err(|e| problem = Some(format!("image {image}: {e}"))).ok()).collect();
        if let Some(p) = problem
            && self.warned.insert(file)
        {
            tracing::warn!("HD file {file}: {p} (further problems not logged)");
        }
        out
    }
}

impl Folder {
    /// Open the sheets the frames of `images` are on.
    fn open_sheets(&mut self, images: Range<usize>) {
        let catalogue = &self.catalogue;
        let wanted: HashSet<usize> = images.filter_map(|i| catalogue.frame(i)).map(|f| f.sheet).filter(|s| !self.sheets.contains_key(s)).collect();
        let opened: Vec<_> = wanted.into_par_iter().map(|s| (s, open_sheet(catalogue, s))).collect();
        self.sheets.extend(opened);
    }
}

fn open_sheet(catalogue: &Catalogue, sheet: usize) -> Option<Sheet> {
    let s = &catalogue.sheets[sheet];
    let opened = if s.png {
        png::compress_frames(&s.path, s.size, &catalogue.on_sheet(sheet)).map_err(|e| e.to_string()).map(Sheet::Png)
    } else {
        Dds::open(&s.path).map_err(|e| e.to_string()).and_then(|d| {
            if (d.width, d.height) == s.size { Ok(Sheet::Dds(d)) } else { Err("size differs from the JSON".into()) }
        })
    };
    opened.map_err(|e| tracing::warn!("HD sheet {}: {e}", s.path.display())).ok()
}

fn open_file(paks: &std::path::Path, file: u32, image_count: usize) -> Result<File, String> {
    let folder = |name: String| Catalogue::load(paks, &name).map(|catalogue| Folder { catalogue, sheets: HashMap::new() });
    let main = folder(file.to_string())?;
    if main.catalogue.count != image_count {
        return Err(format!("{} frames for {image_count} images", main.catalogue.count));
    }
    let mask = if is_team_file(file) { Some(folder(format!("{file}-m"))?) } else { None };
    Ok(File { main, mask })
}

fn load_image(f: &File, image: usize) -> Result<HdImage, String> {
    let frame = f.main.catalogue.frame(image).ok_or("no usable frame")?;
    let mask = match &f.mask {
        Some(folder) => {
            let m = folder.catalogue.frame(image).ok_or("no usable mask frame")?;
            let shape = |f: &Frame| (f.rect.w, f.rect.h, f.trim, f.source);
            if shape(&m) != shape(&frame) {
                return Err("mask trimmed differently".into());
            }
            Some(read(folder, image, m)?)
        }
        None => None,
    };
    let main = read(&f.main, image, frame)?;
    Ok(HdImage { main, mask, size: (frame.rect.w, frame.rect.h), trim: frame.trim, source: frame.source })
}

fn read(folder: &Folder, image: usize, frame: Frame) -> Result<Blocks, String> {
    match folder.sheets.get(&frame.sheet).and_then(Option::as_ref).ok_or("sheet unusable")? {
        Sheet::Dds(dds) => dds.read_blocks(frame.rect).map_err(|e| e.to_string()),
        Sheet::Png(frames) => frames.get(&image).cloned().ok_or_else(|| "frame not on its sheet".into()),
    }
}
