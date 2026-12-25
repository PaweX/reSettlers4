//! Synthetic installs in a temp dir; the `#[ignore]` test scans a real one.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::catalogue::Catalogue;
use super::dds::{Dds, Rect};
use super::*;

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let p = std::env::temp_dir().join(format!("s4rs-hd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }

    fn paks(&self) -> PathBuf {
        self.0.join("Plugins/HDPatch/paks")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A BC3 sheet whose block (bx, by) is 16 bytes of `[tag, bx, by, 0…]`.
fn dds_bytes(w: u32, h: u32, tag: u8, fourcc: &[u8; 4]) -> Vec<u8> {
    let mut out = vec![0u8; 128];
    out[..4].copy_from_slice(b"DDS ");
    for (at, v) in [(4, 124), (12, h), (16, w)] {
        out[at..at + 4].copy_from_slice(&u32::to_le_bytes(v));
    }
    out[84..88].copy_from_slice(fourcc);
    for by in 0..h / 4 {
        for bx in 0..w / 4 {
            let mut block = [0u8; 16];
            block[..3].copy_from_slice(&[tag, bx as u8, by as u8]);
            out.extend_from_slice(&block);
        }
    }
    out
}

/// One frame entry: name, frame x/y/w/h, rotated; trimmed by (2, 3) into a 40x40 canvas.
fn entry(name: &str, [x, y, w, h]: [u32; 4], rotated: bool) -> String {
    format!(
        r#"{{"filename":"{name}","frame":{{"x":{x},"y":{y},"w":{w},"h":{h}}},"rotated":{rotated},"trimmed":true,
        "spriteSourceSize":{{"x":2,"y":3,"w":{w},"h":{h}}},"sourceSize":{{"w":40,"h":40}}}}"#
    )
}

/// `paks/<folder>/<N>-<k>.json` + `.dds` of a 64x64 sheet.
fn sheet(t: &Temp, folder: &str, k: u32, tag: u8, frames: &[String]) {
    let dir = t.paks().join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let n = folder.trim_end_matches("-m");
    let json = format!(r#"{{"frames":[{}],"meta":{{"size":{{"w":64,"h":64}},"scale":"1"}}}}"#, frames.join(","));
    std::fs::write(dir.join(format!("{n}-{k}.json")), json).unwrap();
    std::fs::write(dir.join(format!("{n}-{k}.dds")), dds_bytes(64, 64, tag, b"DXT5")).unwrap();
}

fn tags(b: &Blocks) -> Vec<(u8, u8, u8)> {
    b.data.chunks(16).map(|c| (c[0], c[1], c[2])).collect()
}

#[test]
fn detect_and_team_colours() {
    let t = Temp::new("detect");
    assert!(HdRoot::detect(&t.0).is_none());
    std::fs::create_dir_all(t.0.join("Plugins/HDPatch/paks-lite")).unwrap();
    assert!(HdRoot::detect(&t.0).is_none());
    std::fs::create_dir_all(t.paks()).unwrap();
    let root = HdRoot::detect(&t.0).unwrap();
    assert_eq!(root.team_colors(), None);
    let settings = t.0.join("Plugins/HDPatch/settings");
    std::fs::create_dir_all(&settings).unwrap();
    let names = ["RED", "BLUE", "GREEN", "YELLOW", "PURPLE", "ORANGE", "CYAN", "WHITE"];
    let fields: Vec<String> = names.iter().enumerate().map(|(i, n)| format!(r#""TEAM_{n}":"0{i}80FF""#)).collect();
    std::fs::write(settings.join("hd-settings.json"), format!("{{{},\"LANG\":\"en\"}}", fields.join(","))).unwrap();
    assert_eq!(root.team_colors().unwrap()[3], [3, 0x80, 0xff]);
    std::fs::write(settings.join("hd-settings.json"), r#"{"TEAM_RED":"F00A00"}"#).unwrap();
    assert_eq!(root.team_colors(), None);
}

#[test]
fn catalogue_reads_names_gaps_and_bad_frames() {
    let t = Temp::new("catalogue");
    sheet(&t, "10", 0, 0, &[entry("0.png", [0, 0, 8, 8], false), entry("3.dds", [8, 0, 8, 8], false)]);
    sheet(&t, "10", 1, 1, &[entry("1.png", [0, 0, 8, 8], true), entry("4.png", [60, 0, 8, 8], false)]);
    let c = Catalogue::load(&t.paks(), "10").unwrap();
    assert_eq!((c.sheets.len(), c.count, c.frames.len()), (2, 4, 5));
    let f = c.frame(3).unwrap();
    assert_eq!((f.sheet, f.rect, f.trim, f.source), (0, Rect { x: 8, y: 0, w: 8, h: 8 }, (2, 3), (40, 40)));
    // Rotated, a gap, outside the sheet, past the end.
    assert!([1, 2, 4, 9].iter().all(|&i| c.frame(i).is_none()));

    sheet(&t, "11", 0, 0, &[entry("0.png", [0, 0, 8, 8], false), entry("0.dds", [8, 0, 8, 8], false)]);
    assert!(Catalogue::load(&t.paks(), "11").is_err(), "duplicate");
    sheet(&t, "12", 0, 0, &[entry("x.png", [0, 0, 8, 8], false)]);
    assert!(Catalogue::load(&t.paks(), "12").is_err(), "name");
    std::fs::write(t.paks().join("10/10-1.json"), "{").unwrap();
    assert!(Catalogue::load(&t.paks(), "10").is_err(), "bad JSON");
    assert!(Catalogue::load(&t.paks(), "14").is_err(), "missing folder");
}

#[test]
fn dds_blocks_of_unaligned_frames() {
    let t = Temp::new("dds");
    let path = t.0.join("s.dds");
    std::fs::write(&path, dds_bytes(32, 16, 7, b"DXT5")).unwrap();
    let d = Dds::open(&path).unwrap();
    for off in 0..4 {
        let b = d.read_blocks(Rect { x: 4 + off, y: off, w: 5, h: 4 }).unwrap();
        let (bw, bh) = ((off + 5).div_ceil(4), (off + 4).div_ceil(4));
        assert_eq!((b.bw, b.bh, b.sub), (bw, bh, (off, off)));
        let want: Vec<_> = (0..bh).flat_map(|y| (0..bw).map(move |x| (7, 1 + x as u8, y as u8))).collect();
        assert_eq!(tags(&b), want);
    }
    // The bottom-right corner.
    let b = d.read_blocks(Rect { x: 29, y: 13, w: 3, h: 3 }).unwrap();
    assert_eq!((b.sub, tags(&b)), ((1, 1), vec![(7, 7, 3)]));
    assert!(d.read_blocks(Rect { x: 30, y: 0, w: 3, h: 1 }).is_err());

    let mut bytes = dds_bytes(32, 16, 7, b"DXT5");
    bytes.pop();
    std::fs::write(&path, &bytes).unwrap();
    assert!(Dds::open(&path).is_err(), "truncated");
    std::fs::write(&path, dds_bytes(32, 16, 7, b"DXT1")).unwrap();
    assert!(Dds::open(&path).is_err(), "format");
    let mut dx10 = dds_bytes(32, 16, 7, b"DX10");
    dx10.splice(128..128, [77, 0, 0, 0].into_iter().chain([0; 16]));
    std::fs::write(&path, &dx10).unwrap();
    let b = Dds::open(&path).unwrap().read_blocks(Rect { x: 4, y: 4, w: 4, h: 4 }).unwrap();
    assert_eq!(tags(&b), vec![(7, 1, 1)]);
}

#[test]
fn atlas_packs_grows_and_resets() {
    let now = Instant::now();
    let mut a = HdAtlas::new(4);
    let mut used: Vec<(BlockPos, u32, u32)> = Vec::new();
    let mut grown = vec![a.layers()];
    let size = |i: u32| (100 + i * 37 % 300, 50 + i * 53 % 200);
    let mut i = 0;
    loop {
        let (w, h) = size(i);
        match a.alloc(w, h, now) {
            Alloc::At(p) => {
                assert!(p.x + w <= atlas::LAYER_BLOCKS && p.y + h <= atlas::LAYER_BLOCKS && p.layer < a.layers());
                for &(q, qw, qh) in &used {
                    assert!(p.layer != q.layer || p.x + w <= q.x || q.x + qw <= p.x || p.y + h <= q.y || q.y + qh <= p.y);
                }
                used.push((p, w, h));
            }
            Alloc::Reset => break,
            Alloc::Full => panic!("first fill"),
        }
        if *grown.last().unwrap() != a.layers() {
            grown.push(a.layers());
        }
        i += 1;
    }
    assert_eq!((grown, a.generation()), (vec![1, 2, 4], 1));

    // Again within two seconds: paused, not emptied.
    let fill = |a: &mut HdAtlas, at: Instant| loop {
        match a.alloc(atlas::LAYER_BLOCKS, atlas::LAYER_BLOCKS, at) {
            Alloc::At(_) => {}
            other => break other,
        }
    };
    assert_eq!(fill(&mut a, now + Duration::from_secs(1)), Alloc::Full);
    assert!(a.paused() && a.generation() == 1 && a.layers() == 4);
    a.resume();
    assert!(!a.paused());
    assert_eq!(a.alloc(atlas::LAYER_BLOCKS, atlas::LAYER_BLOCKS, now + Duration::from_secs(1)), Alloc::Reset);
    // And after two seconds a full atlas is emptied again by itself.
    assert_eq!(fill(&mut a, now + Duration::from_secs(10)), Alloc::Reset);
    assert_eq!(a.generation(), 3);
    assert_eq!(a.alloc(atlas::LAYER_BLOCKS + 1, 1, now), Alloc::Full);
    assert_eq!(a.alloc(1, 1, now), Alloc::At(BlockPos { x: 0, y: 0, layer: 0 }));
}

#[test]
fn loader_replies_with_blocks_and_masks() {
    let t = Temp::new("loader");
    let main = [entry("0.png", [5, 6, 8, 8], false), entry("1.png", [20, 0, 8, 8], false), entry("2.png", [40, 0, 8, 8], false)];
    sheet(&t, "20", 0, 1, &main);
    // Image 1 has no mask, image 2 one of another size.
    sheet(&t, "20-m", 0, 2, &[entry("0.png", [0, 0, 8, 8], false), entry("2.png", [40, 0, 4, 8], false)]);
    sheet(&t, "10", 0, 3, &main);
    let mut l = Loader::new(HdRoot::detect(&t.0).unwrap());
    assert!(l.wait().is_empty());

    l.request(20, 0..4, 3);
    l.request(10, 1..2, 3);
    l.request(10, 0..1, 99); // Already open: the count is checked when a file is first read.
    l.request(11, 0..2, 3);
    let r = l.wait();
    assert!(!l.pending());
    assert_eq!(r.len(), 4);
    assert_eq!((r[0].file, r[0].images.clone()), (20, 0..4));
    let img = r[0].frames[0].as_ref().unwrap();
    assert_eq!((img.size, img.trim, img.source), ((8, 8), (2, 3), (40, 40)));
    assert_eq!(img.main.sub, (1, 2));
    assert_eq!(tags(&img.main)[0], (1, 1, 1));
    let mask = img.mask.as_ref().unwrap();
    assert_eq!((mask.sub, tags(mask)[0]), ((0, 0), (2, 0, 0)));
    assert!(r[0].frames[1..].iter().all(Option::is_none));
    assert!(r[1].frames[0].as_ref().unwrap().mask.is_none());
    assert!(r[2].frames[0].is_some());
    assert!(r[3].frames.len() == 2 && r[3].frames.iter().all(Option::is_none));
    assert_eq!((img.scale(20, 20), img.scale(40, 40), img.scale(20, 10), img.scale(30, 30), img.scale(0, 0)), (Some(2), Some(1), None, None, None));

    // What was asked before a new generation is not returned.
    l.request(20, 0..1, 3);
    l.set_generation(1);
    l.request(10, 0..1, 3);
    let r = l.wait();
    assert_eq!(r.iter().map(|r| r.file).collect::<Vec<_>>(), [10]);
    assert!(!l.pending() && l.poll().is_empty());

    // A frame count that differs from the .gil, and a team file without masks.
    let mut l = Loader::new(HdRoot::detect(&t.0).unwrap());
    l.request(10, 0..1, 4);
    sheet(&t, "21", 0, 1, &main);
    l.request(21, 0..1, 3);
    assert!(l.wait().iter().all(|r| r.frames[0].is_none()));
}

#[test]
fn loader_compresses_png_sheets() {
    let t = Temp::new("png");
    let dir = t.paks().join("5");
    std::fs::create_dir_all(&dir).unwrap();
    let frames = [entry("0.png", [3, 5, 6, 7], false), entry("1.png", [20, 0, 8, 8], false)].join(",");
    let json = format!(r#"{{"frames":[{frames}],"meta":{{"size":{{"w":64,"h":64}}}}}}"#);
    std::fs::write(dir.join("5-0.json"), json).unwrap();
    // Red left of x = 20, green from there.
    let pixels: Vec<u8> = (0..64 * 64).flat_map(|i| if i % 64 < 20 { [255, 0, 0, 255] } else { [0, 255, 0, 255] }).collect();
    let mut enc = ::png::Encoder::new(std::fs::File::create(dir.join("5-0.png")).unwrap(), 64, 64);
    enc.set_color(::png::ColorType::Rgba);
    enc.set_depth(::png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&pixels).unwrap();

    let mut l = Loader::new(HdRoot::detect(&t.0).unwrap());
    l.request(5, 0..2, 2);
    let r = l.wait();
    let [a, b] = [0, 1].map(|i| r[0].frames[i].as_ref().unwrap());
    assert!(a.mask.is_none());
    assert_eq!((a.size, a.main.bw, a.main.bh, a.main.sub, a.main.data.len()), ((6, 7), 2, 2, (0, 0), 64));
    for (blocks, want) in [(&a.main, [255, 0, 0, 255]), (&b.main, [0, 255, 0, 255])] {
        let mut out = [0; 4 * 4 * 4];
        texpresso::Format::Bc3.decompress(&blocks.data[..16], 4, 4, &mut out);
        assert!(out.chunks(4).all(|p| p == want), "{out:?}");
    }
}

/// Every frame of every HD file of a real install against the game's `.gfx` headers.
#[test]
#[ignore = "needs S4_DIR with the HD patch"]
fn install_scan() {
    let Some(game) = std::env::var_os("S4_DIR").map(PathBuf::from) else { return };
    let Some(root) = HdRoot::detect(&game) else { return };
    println!("team colours {:?}", root.team_colors());
    let paks = root.paks();
    let gfx_dir: PathBuf = s4_formats::path::resolve(Path::new(&game).join("Gfx"));
    let (mut total, mut bad) = (0, 0);
    for n in (0..40).filter(|&n| is_hd_file(n)) {
        let gfx = s4_formats::gfx::GfxFile::open(&gfx_dir, n).unwrap();
        let load = |name: String| {
            let c = Catalogue::load(&paks, &name).unwrap_or_else(|e| panic!("{e}"));
            for s in &c.sheets {
                if s.png {
                    continue;
                }
                let d = Dds::open(&s.path).unwrap_or_else(|e| panic!("{}: {e}", s.path.display()));
                assert_eq!((d.width, d.height), s.size, "{}", s.path.display());
            }
            c
        };
        let main = load(n.to_string());
        let mask = is_team_file(n).then(|| load(format!("{n}-m")));
        // [unusable frame, no mask, mask trim/size differs, scale]
        let mut fails = [0usize; 4];
        let mut scales = std::collections::BTreeMap::new();
        let mut empty = 0;
        for i in 0..gfx.image_count() {
            let header = gfx.header(i).unwrap();
            let (w, h) = (header.width as u32, header.height as u32);
            if w == 0 || h == 0 {
                empty += 1;
                continue;
            }
            total += 1;
            let Some(f) = main.frame(i) else {
                fails[0] += 1;
                continue;
            };
            if let Some(mask) = &mask {
                match mask.frame(i) {
                    None => fails[1] += 1,
                    Some(m) if (m.rect.w, m.rect.h, m.trim, m.source) != (f.rect.w, f.rect.h, f.trim, f.source) => fails[2] += 1,
                    Some(_) => {}
                }
            }
            let k = f.source.0 / w;
            if k >= 1 && f.source == (w * k, h * k) {
                *scales.entry(k).or_insert(0) += 1;
            } else {
                fails[3] += 1;
            }
        }
        println!(
            "file {n}: gil {} listed {} empty {empty}; unusable {} no-mask {} mask-differs {} bad-scale {}; scales {scales:?}",
            gfx.image_count(),
            main.count,
            fails[0],
            fails[1],
            fails[2],
            fails[3]
        );
        assert_eq!(main.count, gfx.image_count());
        bad += fails.iter().sum::<usize>();
    }
    println!("total drawable images {total}, failures {bad}");
}
