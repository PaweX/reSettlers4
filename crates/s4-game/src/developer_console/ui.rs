use super::{
    Action, ClientAction, Context, Entry, Kind, Request, SPEEDS, View, ai_definition, output, player_label, registry,
};
use arc_swap::ArcSwap;
use egui::{
    Color32, Event, Id, Key, RichText, TextEdit, Ui,
    text::{CCursor, CCursorRange},
};
use std::{collections::VecDeque, sync::Weak};

use output::MAX_LINES;
const MAX_HISTORY: usize = 256;

#[derive(Clone)]
struct Suggestion {
    text: String,
    detail: String,
}

struct Cycle {
    choices: Vec<Suggestion>,
    index: Option<usize>,
    original: String,
    cursor: usize,
}

pub(crate) struct Console {
    pub(super) entries: Vec<Entry>,
    pub(super) context: Context,
    pub(super) source: Option<Weak<ArcSwap<View>>>,
    pub(super) request: Option<Request>,
    pub(super) client_action: Option<ClientAction>,
    pub(super) lines: VecDeque<egui::text::LayoutJob>,
    input: String,
    history: VecDeque<String>,
    position: Option<usize>,
    draft: String,
    cycle: Option<Cycle>,
    hidden: bool,
    focus: bool,
    // egui gives us a character offset. Slice strings only at UTF-8 boundaries.
    cursor: usize,
    draft_cursor: usize,
    move_cursor: bool,
    scrolled: bool,
    unread: usize,
    jump_to_end: bool,
    close: bool,
    keys: Vec<(Key, bool)>,
}

fn editor() -> Id {
    Id::new("developer command line")
}

impl Default for Console {
    fn default() -> Self {
        let mut state = Self {
            entries: registry(),
            context: Context::default(),
            source: None,
            request: None,
            client_action: None,
            lines: VecDeque::new(),
            input: String::new(),
            history: VecDeque::new(),
            position: None,
            draft: String::new(),
            cycle: None,
            hidden: false,
            focus: false,
            cursor: 0,
            draft_cursor: 0,
            move_cursor: false,
            scrolled: false,
            unread: 0,
            jump_to_end: false,
            close: false,
            keys: Vec::new(),
        };
        state.reply("Developer console. Type help or find <text>.");
        state
    }
}

impl Console {
    pub(super) fn reset_session(&mut self) {
        self.context = Context::default();
        self.request = None;
        self.client_action = None;
        self.input.clear();
        self.cursor = 0;
        self.move_cursor = true;
        self.history.clear();
        self.draft.clear();
        self.position = None;
        self.cycle = None;
        self.keys.clear();
        self.clear_output();
        self.reply("Developer console. Type help or find <text>.");
    }

    pub(super) fn line(&mut self, color: Color32, text: impl AsRef<str>) {
        for line in text.as_ref().split('\n') {
            self.push_line(output::single(color, line));
        }
    }
    pub(super) fn clear_output(&mut self) {
        self.lines.clear();
        self.unread = 0;
        self.scrolled = false;
        self.jump_to_end = true;
    }
    pub(super) fn push_line(&mut self, line: egui::text::LayoutJob) {
        if self.lines.len() == MAX_LINES {
            self.lines.pop_front();
        }
        if self.scrolled {
            self.unread = self.unread.saturating_add(1);
        }
        self.lines.push_back(line);
    }
    pub(super) fn reply(&mut self, text: impl AsRef<str>) {
        self.line(output::REPLY, text)
    }

    pub(crate) fn focus(&mut self) {
        self.focus = true;
        self.hidden = false;
    }
    pub(crate) fn blur(&mut self, ctx: &egui::Context) {
        self.focus = false;
        self.keys.clear();
        ctx.memory_mut(|m| m.surrender_focus(editor()));
    }
    pub(crate) fn voting(&self) -> bool {
        self.context.session.as_ref().is_some_and(|s| s.policy.voting())
    }
    pub(crate) fn hud_visible(&self) -> bool {
        self.voting() || self.context.session.as_ref().is_some_and(|s| s.policy.enabled)
    }
    pub(crate) fn hud(&mut self, ctx: &egui::Context) {
        if !self.hud_visible() {
            return;
        }
        let policy = self.context.session.as_ref().unwrap().policy;
        let (corner, offset) = if policy.enabled {
            // Leave room for the minimized monitor button.
            (egui::Align2::RIGHT_TOP, egui::vec2(-48.0, 8.0))
        } else {
            (egui::Align2::LEFT_TOP, egui::vec2(8.0, 8.0))
        };
        egui::Area::new(Id::new("cheats status"))
            .order(egui::Order::Foreground)
            .anchor(corner, offset)
            .movable(false)
            .interactable(policy.voting())
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    if policy.enabled {
                        ui.label(RichText::new("CHEATS ON").monospace().color(Color32::YELLOW));
                    } else {
                        let seconds = policy
                            .deadline
                            .saturating_sub(self.context.tick)
                            .div_ceil(crate::TICKS_PER_MINUTE / 60);
                        ui.monospace(format!(
                            "Enable sv_cheats?  {}/{}  {seconds}s",
                            policy.yes.count_ones(),
                            policy.humans.count_ones()
                        ));
                        if policy.can_vote(self.context.local) {
                            ui.horizontal(|ui| {
                                for (label, yes) in [("Yes", true), ("No", false)] {
                                    if ui.button(label).clicked() {
                                        self.send(Action::Vote(yes));
                                    }
                                }
                            });
                        }
                    }
                });
            });
    }

    fn suggestions(&self) -> Vec<Suggestion> {
        let input = self.input[..self.byte_cursor()].trim_start();
        if input.is_empty() {
            return Vec::new();
        }
        let mut words: Vec<_> = input.split_whitespace().collect();
        if input.ends_with(char::is_whitespace) {
            words.push("");
        }
        let Some(prefix) = words.pop() else { return Vec::new() };
        let mut result = Vec::new();
        let mut add = |token: String, detail: String| {
            if token.to_ascii_lowercase().starts_with(&prefix.to_ascii_lowercase()) {
                let text = if words.is_empty() {
                    token
                } else {
                    format!("{} {token}", words.join(" "))
                };
                result.push(Suggestion { text, detail });
            }
        };
        if words.is_empty() || (words.len() == 1 && words[0].eq_ignore_ascii_case("help")) {
            for e in &self.entries {
                let value = if e.variable() {
                    self.context.value(e.kind, 0)
                } else {
                    String::new()
                };
                add(e.name.clone(), format!("{value}  {}", e.realm()));
            }
        } else if let Some(e) = self.lookup(words[0]) {
            let current = |p| format!("Current: {}", self.context.value(e.kind, p));
            match (e.kind, words.len()) {
                (Kind::Ai(_), 1) => {
                    for p in 0..=8 {
                        if p == 0 || self.context.session.as_ref().is_some_and(|s| s.present(p)) {
                            add(p.to_string(), format!("{}  {}", player_label(p), current(p)));
                        }
                    }
                }
                (Kind::Ai(key), 2) => {
                    if let Ok(p @ 0..=8) = words[1].parse::<u8>() {
                        let (_, min, max) = ai_definition(key).unwrap();
                        if max - min <= 8 {
                            for v in min..=max {
                                add(v.to_string(), current(p));
                            }
                        } else {
                            let value = self.context.value(e.kind, p);
                            if value.parse::<i32>().is_ok() {
                                add(value, format!("{}  ({min}..{max})", current(p)));
                            }
                        }
                    }
                }
                (Kind::Cheats | Kind::Clouds, 1) => {
                    for (number, label) in [("0", "FALSE"), ("1", "TRUE")] {
                        add(number.into(), format!("{label}  {}", current(0)));
                    }
                }
                (Kind::Vote, 1) => {
                    for word in ["yes", "no"] {
                        add(word.into(), "sv_cheats 1".into());
                    }
                }
                (Kind::Speed, 1) => {
                    for (factor, _) in SPEEDS {
                        add(factor.to_string(), current(0));
                    }
                }
                (Kind::Developer, 1) => {
                    for v in 0..=2 {
                        add(v.to_string(), current(0));
                    }
                }
                (Kind::Music | Kind::Volume, 1) => add(self.context.value(e.kind, 0), current(0)),
                _ => {}
            }
        }
        result
    }

    fn byte_cursor(&self) -> usize {
        self.input
            .char_indices()
            .nth(self.cursor)
            .map_or(self.input.len(), |(i, _)| i)
    }

    /// Keep arguments to the right of the token being completed.
    fn insert_suggestion(&mut self, mut prefix: String) {
        let after = &self.input[self.byte_cursor()..];
        let rest = after.find(char::is_whitespace).map_or("", |index| &after[index..]);
        let cursor = prefix.chars().count();
        prefix.push_str(rest);
        self.replace(prefix);
        self.cursor = cursor;
    }

    fn replace(&mut self, value: String) {
        self.cursor = value.chars().count();
        self.input = value;
        self.move_cursor = true;
        self.focus();
    }

    fn complete(&mut self, back: bool) {
        if self.cycle.is_none() {
            let choices = self.suggestions();
            if choices.is_empty() {
                return;
            }
            let mut common = choices[0].text.clone();
            while !common.is_empty() && !choices.iter().all(|c| c.text.starts_with(&common)) {
                common.pop();
            }
            let extend = choices.len() > 1 && common.len() > self.byte_cursor() && !back;
            self.cycle = Some(Cycle {
                choices,
                index: None,
                original: self.input.clone(),
                cursor: self.cursor,
            });
            if extend {
                self.insert_suggestion(common);
                return;
            }
        }
        let cycle = self.cycle.as_mut().unwrap();
        let n = cycle.choices.len();
        let at = match (cycle.index, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), true) => (i + n - 1) % n,
            (Some(i), false) => (i + 1) % n,
        };
        cycle.index = Some(at);
        let text = cycle.choices[at].text.clone();
        self.insert_suggestion(text);
    }

    fn recall(&mut self, older: bool) {
        self.cycle = None;
        let n = self.history.len();
        if self.position.is_none() {
            self.draft = self.input.clone();
            self.draft_cursor = self.cursor;
        }
        let i = self.position.unwrap_or(n);
        let next = if older { i.saturating_sub(1) } else { (i + 1).min(n) };
        self.position = (next < n).then_some(next);
        self.replace(self.history.get(next).unwrap_or(&self.draft).clone());
        if next == n {
            self.cursor = self.draft_cursor;
        }
    }

    fn submit(&mut self) {
        let command = self.input.trim().to_owned();
        self.replace(String::new());
        self.position = None;
        self.cycle = None;
        if command.is_empty() {
            return;
        }
        if self.history.back() != Some(&command) {
            if self.history.len() == MAX_HISTORY {
                self.history.pop_front();
            }
            self.history.push_back(command.clone());
        }
        self.line(output::INPUT, format!("]{command}"));
        self.run(&command);
    }

    /// Intercept editing keys before egui moves focus. Execute them after TextEdit has
    /// accepted text from the same frame, and only once even on a second layout pass.
    pub(crate) fn prepare(&mut self, raw: &mut egui::RawInput, active: bool) {
        self.close = false;
        self.keys.clear();
        if !active {
            return;
        }
        raw.events.retain(|event| {
            if let Event::Paste(text) = event
                && text.contains(['\n', '\r'])
            {
                self.reply("Paste one command at a time.");
                return false;
            }
            if let Event::Key {
                key,
                modifiers,
                pressed: true,
                repeat,
                ..
            } = event
            {
                match key {
                    Key::Escape => {
                        if let Some(cycle) = self.cycle.take() {
                            self.replace(cycle.original);
                            self.cursor = cycle.cursor;
                            self.hidden = true;
                        } else if !self.hidden && !self.suggestions().is_empty() {
                            self.hidden = true;
                        } else {
                            self.close = true;
                        }
                    }
                    Key::L if modifiers.command || modifiers.ctrl => self.clear_output(),
                    Key::Enter | Key::ArrowUp | Key::ArrowDown | Key::Tab => {
                        if !*repeat || *key != Key::Enter {
                            self.keys.push((*key, modifiers.shift));
                        }
                    }
                    _ => {
                        self.focus = true;
                        return true;
                    }
                }
                return false;
            }
            if matches!(event, Event::Text(_) | Event::Paste(_)) {
                self.focus = true;
            }
            true
        });
    }

    pub(crate) fn close_requested(&self) -> bool {
        self.close
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui) {
        let choices = if self.hidden {
            Vec::new()
        } else if let Some(c) = &self.cycle {
            c.choices.clone()
        } else {
            self.suggestions()
        };
        let selected = self.cycle.as_ref().and_then(|c| c.index).unwrap_or(0);
        let row_height = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
        let capacity = ((ui.available_height() / row_height) as usize).saturating_sub(4).min(6);
        let count = capacity.min(choices.len());
        let height = (ui.available_height() - row_height * (count + 1) as f32 - 8.0).max(22.0);
        let area = egui::ScrollArea::vertical()
            .id_salt("console output")
            .stick_to_bottom(true);
        let output = area.auto_shrink([false, false]).max_height(height).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for line in &self.lines {
                ui.add(egui::Label::new(line.clone()).selectable(true).wrap());
            }
            if std::mem::take(&mut self.jump_to_end) {
                ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
            }
        });
        self.scrolled = output.state.offset.y + output.inner_rect.height() + 1.0 < output.content_size.y;
        if !self.scrolled {
            self.unread = 0;
        }
        let start = (selected + 1).saturating_sub(count);
        for (i, candidate) in choices.iter().enumerate().skip(start).take(count) {
            let label = RichText::new(format!("{}    {}", candidate.text, candidate.detail)).monospace();
            if ui
                .add(egui::Button::new(label).selected(i == selected).truncate())
                .clicked()
            {
                self.cycle = None;
                self.insert_suggestion(candidate.text.clone());
            }
        }
        ui.horizontal(|ui| {
            if self.unread > 0 && ui.small_button(format!("↓ {} new", self.unread)).clicked() {
                self.jump_to_end = true;
            }
            ui.monospace("]");
            if std::mem::take(&mut self.focus) {
                ui.memory_mut(|mem| mem.request_focus(editor()));
            }
            if std::mem::take(&mut self.move_cursor) {
                let mut state = TextEdit::load_state(ui.ctx(), editor()).unwrap_or_default();
                state
                    .cursor
                    .set_char_range(Some(CCursorRange::one(CCursor::new(self.cursor))));
                TextEdit::store_state(ui.ctx(), editor(), state);
            }
            let editor = TextEdit::singleline(&mut self.input)
                .id(editor())
                .desired_width(f32::INFINITY)
                .char_limit(1024)
                .font(egui::TextStyle::Monospace)
                .show(ui);
            if let Some(range) = editor.cursor_range {
                if self.cursor != range.primary.index {
                    self.cycle = None;
                }
                self.cursor = range.primary.index;
            }
            if editor.response.changed() {
                self.cycle = None;
                self.position = None;
                self.hidden = false;
            }
        });
        for (key, back) in std::mem::take(&mut self.keys) {
            match key {
                Key::Tab => self.complete(back),
                Key::ArrowUp => self.recall(true),
                Key::ArrowDown => self.recall(false),
                Key::Enter => {
                    self.submit();
                    break;
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(c: &mut Console, ctx: &egui::Context, events: Vec<Event>) {
        let mut raw = egui::RawInput {
            events,
            ..Default::default()
        };
        c.prepare(&mut raw, true);
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| c.ui(ui));
        });
    }
    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }
    }
    #[test]
    fn egui_text_completion_submit_and_draft() {
        let mut c = Console::default();
        let ctx = egui::Context::default();
        c.focus();
        frame(&mut c, &ctx, vec![Event::Text("sv_c".into())]);
        assert_eq!(c.input, "sv_c");
        frame(&mut c, &ctx, vec![key(Key::Tab)]);
        assert_eq!(c.input, "sv_cheats");
        frame(&mut c, &ctx, vec![key(Key::Enter)]);
        assert_eq!(c.history.len(), 1);
        assert!(c.input.is_empty());
        frame(&mut c, &ctx, vec![Event::Text("echo Łódź".into())]);
        frame(&mut c, &ctx, vec![key(Key::ArrowUp)]);
        assert_eq!(c.input, "sv_cheats");
        frame(&mut c, &ctx, vec![key(Key::ArrowDown)]);
        assert_eq!(c.input, "echo Łódź");
        frame(&mut c, &ctx, vec![key(Key::Enter)]);
        assert_eq!(c.lines.back().unwrap().text, "Łódź");
    }
    #[test]
    fn completion_preserves_following_arguments_and_caret() {
        let mut c = Console::default();
        c.replace("AI.UsePio 1 2".into());
        c.cursor = "AI.UsePio".len();
        c.complete(false);
        assert_eq!(c.input, "AI.UsePioneers 1 2");
        assert_eq!(c.cursor, "AI.UsePioneers".len());
        c.history.push_back("help".into());
        c.recall(true);
        c.recall(false);
        assert_eq!(c.cursor, "AI.UsePioneers".len());
    }
    #[test]
    fn suggestions_follow_values_and_support_help_arguments() {
        let mut c = Console::default();
        c.context.session = Some(std::sync::Arc::new(View {
            active: 6,
            ..Default::default()
        }));
        c.replace("AI.UsePio".into());
        assert!(c.suggestions()[0].detail.contains('2'));
        c.replace("AI.UsePioneers 1 ".into());
        assert_eq!(c.suggestions().len(), 3);
        c.replace("help ai.defend".into());
        c.complete(false);
        assert_eq!(c.input, "help AI.DefendAgainstDarkTribe");
    }
}
