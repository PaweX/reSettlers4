//! Bounded diagnostic stream. Losing a diagnostic under load must not stall a tick.
//! Command results use a separate per-game channel, never this shared queue.
use egui::{Color32, FontId, TextFormat, text::LayoutJob};
use std::{cell::RefCell, sync::atomic::AtomicUsize};
use std::{
    collections::VecDeque,
    sync::{
        Mutex,
        atomic::{AtomicU8, Ordering},
    },
};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::{Layer, layer::Context};

pub const REPLY: Color32 = Color32::from_gray(241);
pub const DESCRIPTION: Color32 = Color32::from_gray(119);
pub const INPUT: Color32 = Color32::from_gray(166);
pub const AI: Color32 = Color32::from_rgb(196, 160, 255);
const AGENT: Color32 = Color32::from_rgb(133, 188, 255);
const LUA: Color32 = Color32::from_rgb(117, 221, 195);
const WARNING: Color32 = Color32::from_rgb(241, 206, 99);
const ERROR: Color32 = Color32::from_rgb(255, 121, 121);
static DEVELOPER: AtomicU8 = AtomicU8::new(0);
pub(super) const MAX_LINES: usize = 2000;
const MAX_BYTES: usize = 4096;
static SKIPPED: AtomicUsize = AtomicUsize::new(0);
static LOG: Mutex<VecDeque<LayoutJob>> = Mutex::new(VecDeque::new());

pub fn developer() -> u8 {
    DEVELOPER.load(Ordering::Relaxed)
}
pub fn set_developer(level: u8) {
    DEVELOPER.store(level, Ordering::Relaxed);
}

pub(super) fn skipped() -> usize {
    SKIPPED.swap(0, Ordering::Relaxed)
}

fn append(job: &mut LayoutJob, color: Color32, text: &str) {
    let remaining = MAX_BYTES.saturating_sub(job.text.len());
    let part = &text[..text.floor_char_boundary(remaining.min(text.len()))];
    if !part.is_empty() {
        job.append(part, 0.0, TextFormat::simple(FontId::monospace(13.0), color));
    }
}

pub(super) fn single(color: Color32, text: &str) -> LayoutJob {
    let mut line = LayoutJob::default();
    append(&mut line, color, text);
    line
}

fn enqueue(line: LayoutJob) {
    if let Ok(mut log) = LOG.try_lock() {
        if log.len() >= MAX_LINES {
            log.pop_front();
            SKIPPED.fetch_add(1, Ordering::Relaxed);
        }
        log.push_back(line);
    } else {
        SKIPPED.fetch_add(1, Ordering::Relaxed);
    }
}

// Msg and ConColorMsg share a stream. Each producer owns its incomplete line.
// Diagnostics and Lua already supply complete records, so they bypass this buffer.
thread_local! {
    static MESSAGE:RefCell<LayoutJob>=RefCell::new(LayoutJob::default());
    static DEVELOPER_MESSAGE:RefCell<LayoutJob>=RefCell::new(LayoutJob::default());
}
fn fragments(line: &mut LayoutJob, color: Color32, text: &str, mut emit: impl FnMut(LayoutJob)) {
    for part in text.split_inclusive('\n') {
        append(line, color, part.trim_end_matches(['\r', '\n']));
        if part.ends_with('\n') {
            emit(std::mem::take(line));
        }
    }
}
const NORMAL: Color32 = Color32::from_gray(212);
pub(crate) fn con_color_msg(color: Color32, text: impl AsRef<str>) {
    MESSAGE.with_borrow_mut(|line| fragments(line, color, text.as_ref(), enqueue));
}
pub(crate) fn msg(text: impl AsRef<str>) {
    con_color_msg(NORMAL, text)
}
pub(crate) fn dev_msg(level: u8, text: impl AsRef<str>) {
    if developer() >= level {
        DEVELOPER_MESSAGE.with_borrow_mut(|line| fragments(line, NORMAL, text.as_ref(), enqueue));
    }
}
pub(crate) fn lua(line: &str) {
    for part in line.lines() {
        enqueue(single(LUA, &format!("[Lua] {part}")));
    }
}
pub(super) fn take() -> VecDeque<LayoutJob> {
    LOG.try_lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

#[test]
fn colored_fragments_finish_at_newline() {
    let mut line = LayoutJob::default();
    let mut out = Vec::new();
    fragments(&mut line, NORMAL, "AI ", |l| out.push(l));
    assert!(out.is_empty());
    fragments(&mut line, AI, "ready\r\nnext", |l| out.push(l));
    assert_eq!(out[0].text, "AI ready");
    assert_eq!(out[0].sections[1].format.color, AI);
    assert_eq!(line.text, "next");
}

pub(crate) struct Diagnostics;
#[derive(Default)]
struct Message(String);
impl tracing::field::Visit for Message {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "message" {
            self.0 = value.to_owned();
        }
    }
}
impl<S: Subscriber> Layer<S> for Diagnostics {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let meta = event.metadata();
        let target = meta.target();
        if !target.starts_with("s4_") {
            return;
        }
        let (color, prefix) = match *meta.level() {
            Level::ERROR => (ERROR, "Error: "),
            Level::WARN => (WARNING, "Warning: "),
            _ if developer() > 0 && target.contains("agent") => (AGENT, "[Agent] "),
            _ if developer() > 0 && target.contains("::ai") => (AI, "[AI] "),
            _ => return,
        };
        let mut message = Message::default();
        event.record(&mut message);
        // Keep paths and raw script commands in the original diagnostic file.
        if !message.0.is_empty() && !message.0.contains(['/', '\\']) && !message.0.contains("console: '") {
            for part in message.0.lines() {
                enqueue(single(color, &format!("{prefix}{part}")));
            }
        }
    }
}
