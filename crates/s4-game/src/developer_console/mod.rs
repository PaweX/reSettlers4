//! Source-style developer console. This is separate from the Windows terminal and
//! the original chat interpreter. Only typed requests cross the simulation boundary.
pub(crate) mod output;
pub(crate) mod server;
#[cfg(test)]
mod tests;
mod ui;

use crate::{Game, settings::Settings};
use s4_sim::ai::vars::{self, VAR_TABLE, switch};
use s4_viewer::gpu::Gpu;
use server::{Action, Request, View};
use std::sync::Arc;
pub(crate) use ui::Console;

/// (display multiplier, original speed level), shared with Alt+1 through Alt+6.
pub(crate) const SPEEDS: [(u32, u32); 6] = [(1, 1), (2, 3), (3, 4), (4, 5), (5, 6), (10, 11)];
fn speed_level(factor: u32) -> Option<u32> {
    SPEEDS.iter().find(|pair| pair.0 == factor).map(|pair| pair.1)
}
fn speed_label(level: u32) -> String {
    SPEEDS
        .iter()
        .find(|pair| pair.1 == level)
        .map(|pair| pair.0.to_string())
        .unwrap_or_else(|| {
            if level == 0 {
                "paused".into()
            } else {
                format!(
                    "level {level} ({} ms/tick)",
                    crate::sim::tick_ms(level).unwrap_or_default()
                )
            }
        })
}
fn boolean(on: bool) -> &'static str {
    if on { "TRUE" } else { "FALSE" }
}
fn parse_bool(text: &str) -> Option<bool> {
    match text.to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}
fn player_label(p: u8) -> String {
    if p == 0 {
        "ALL_Players".into()
    } else {
        format!("Player_{p}")
    }
}

/// Protocol 5 assigns consecutive keys in the game's existing table order, then
/// the additional per-level switches. Sorting UI entries never changes these keys.
fn ai_definition(key: usize) -> Option<(&'static str, i32, i32)> {
    if let Some(&(name, min, max, _)) = VAR_TABLE.get(key) {
        Some((name, min, max))
    } else {
        switch::ALL.get(key - vars::VARS).map(|s| (s.name, 0, 1))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Help,
    List,
    Find,
    Variables,
    Clear,
    Echo,
    Developer,
    Volume,
    Music,
    Clouds,
    Cheats,
    Vote,
    Speed,
    Ai(usize),
}
struct Entry {
    name: String,
    kind: Kind,
    usage: String,
    description: String,
}
impl Entry {
    fn new(name: &str, kind: Kind, args: &str, description: &str) -> Self {
        Self {
            name: name.into(),
            kind,
            usage: format!("{name} {args}").trim_end().into(),
            description: description.into(),
        }
    }
    fn variable(&self) -> bool {
        use Kind::*;
        matches!(self.kind, Developer | Volume | Music | Clouds | Cheats | Speed | Ai(_))
    }
    fn realm(&self) -> &'static str {
        use Kind::*;
        match self.kind {
            Ai(_) | Cheats | Vote | Speed => "SERVER",
            _ => "CLIENT",
        }
    }
}

fn registry() -> Vec<Entry> {
    use Kind::*;
    let mut list = vec![
        Entry::new(
            "help",
            Help,
            "[name]",
            "Show the description, parameters and usage of a command or variable.",
        ),
        Entry::new("list", List, "", "List all available commands and variables."),
        Entry::new("find", Find, "<text>", "Search names and descriptions."),
        Entry::new("cvarlist", Variables, "", "List variables with their current values."),
        Entry::new(
            "echo",
            Echo,
            "<text>",
            "Print text. Use double quotes to preserve spaces.",
        ),
        Entry::new("clear", Clear, "", "Clear output without deleting input history."),
        Entry::new(
            "developer",
            Developer,
            "<0|1|2>",
            "Local diagnostic level. 0 hides DevMsg, 1 enables it, 2 adds verbose output.",
        ),
        Entry::new(
            "volume",
            Volume,
            "<0-100>",
            "Effects volume in percent. Does not override mute.",
        ),
        Entry::new(
            "music_volume",
            Music,
            "<0-100>",
            "Music volume in percent. Does not override mute.",
        ),
        Entry::new(
            "r_clouds",
            Clouds,
            "<boolean value>",
            "Local cloud shadows. 0 disables, 1 enables. Also toggled by F5.",
        ),
        Entry::new(
            "sv_cheats",
            Cheats,
            "<boolean value>",
            "Allow gameplay changes. 0 disables, 1 enables. In multiplayer only the host can start a unanimous vote.",
        ),
        Entry::new(
            "vote",
            Vote,
            "<yes|no>",
            "Vote on the current request to enable sv_cheats.",
        ),
        Entry::new(
            "game_speed",
            Speed,
            "<1|2|3|4|5|10>",
            "Game speed multiplier. Free in single player. Multiplayer requires the host and sv_cheats 1.",
        ),
    ];
    for key in 0..vars::VARS + switch::ALL.len() {
        let (name, min, max) = ai_definition(key).unwrap();
        let explanation = match name {
            "UsePioneers" => {
                "Controls pioneer dispatch. 0 skips dispatch and quadruples the interval. 1 and 2 allow normal dispatch."
            }
            "DefendAgainstDarkTribe" => "Defend against the Dark Tribe. 0 disables, 1 enables.",
            "HelpAlliesAgainstDarkTribe" => "Help allies fight the Dark Tribe. 0 disables, 1 enables.",
            _ => "Adjust this AI parameter for all three difficulty levels.",
        };
        let details = format!(
            "{explanation}\nPlayer: 0 = all, 1-8 = one player. Value: {min} to {max}.\nOmit the value to read. Writing requires sv_cheats 1 and, in multiplayer, the host."
        );
        list.push(Entry::new(&format!("AI.{name}"), Ai(key), "<player> [value]", &details));
    }
    list.sort_by_key(|entry| entry.name.to_ascii_lowercase());
    list
}

fn tokens(line: &str) -> Result<Vec<String>, &'static str> {
    let mut args = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            quoted = !quoted;
            started = true;
        } else if quoted && c == '\\' && matches!(chars.peek(), Some('"' | '\\')) {
            word.push(chars.next().unwrap());
        } else if !quoted && c.is_whitespace() {
            if started {
                args.push(std::mem::take(&mut word));
                started = false;
            }
        } else {
            word.push(c);
            started = true;
        }
    }
    if quoted {
        return Err("Close the double quote.");
    }
    if started {
        args.push(word);
    }
    Ok(args)
}

#[derive(Default)]
struct Context {
    session: Option<Arc<View>>,
    local: u8,
    volume: u32,
    music: u32,
    clouds: bool,
    speed: u32,
    tick: u32,
}

impl Context {
    fn value(&self, kind: Kind, player: u8) -> String {
        use Kind::*;
        if kind == Developer {
            return output::developer().to_string();
        }
        let Some(view) = &self.session else {
            return "No active game".into();
        };
        match kind {
            Volume => self.volume.to_string(),
            Music => self.music.to_string(),
            Clouds => boolean(self.clouds).into(),
            Cheats => boolean(view.policy.enabled).into(),
            Speed => speed_label(self.speed),
            Ai(key) if player != 0 => {
                if view.present(player) {
                    view.value(key, player).to_string()
                } else {
                    "Unavailable".into()
                }
            }
            Ai(key) => {
                let mut values = (1..=8).filter(|&p| view.present(p)).map(|p| view.value(key, p));
                let Some(first) = values.next() else {
                    return "Unavailable".into();
                };
                if values.all(|v| v == first) {
                    first.to_string()
                } else {
                    "MIXED".into()
                }
            }
            _ => String::new(),
        }
    }
}

pub(crate) enum ClientAction {
    Volume(u32),
    Music(u32),
    Clouds(bool),
}

impl ClientAction {
    /// Apply only the changed preference to the saved settings, like the existing F5 path.
    pub(crate) fn execute(self, game: &mut Game, gpu: &mut Gpu) {
        let mut saved = Settings::load();
        match self {
            Self::Clouds(on) => {
                game.settings.effects.clouds = on;
                gpu.effects.clouds = on;
                saved.effects.clouds = on;
            }
            Self::Volume(v) => {
                game.settings.sound_volume = v;
                saved.sound_volume = v;
            }
            Self::Music(v) => {
                game.settings.music_volume = v;
                saved.music_volume = v;
            }
        }
        if !matches!(self, Self::Clouds(_))
            && let Some(s) = &mut game.sound
        {
            s.audio
                .set_volumes(game.settings.sound_level(), game.settings.music_level(), false);
        }
        saved.save();
    }
}

impl Console {
    pub(crate) fn sync(&mut self, game: Option<&Game>) {
        let source = game.map(|g| Arc::downgrade(&g.sim.developer.view));
        let changed = match (&self.source, &source) {
            (Some(old), Some(new)) => !old.ptr_eq(new),
            (None, None) => false,
            _ => true,
        };
        if changed {
            self.reset_session();
            self.source = source;
            if let Some(game) = game {
                output::msg(if game.network {
                    "Multiplayer session.\n"
                } else {
                    "Single player session.\n"
                });
            }
        }
        for line in output::take() {
            self.push_line(line);
        }
        let skipped = output::skipped();
        if skipped != 0 {
            self.line(output::DESCRIPTION, format!("Skipped {skipped} diagnostic lines."));
        }
        if let Some(game) = game {
            let client = &game.sim.developer;
            let session = client.view.load_full();
            self.context = Context {
                local: game.sim.local,
                tick: game.cur.tick,
                volume: game.settings.sound_volume,
                music: game.settings.music_volume,
                clouds: game.settings.effects.clouds,
                speed: if session.level == 0 || game.network {
                    session.level
                } else {
                    game.speed
                },
                session: Some(session),
            };
            for text in client.replies.try_iter() {
                self.reply(text);
            }
        }
    }

    /// The caller has released the monitor's GPU borrow before executing a client change.
    pub(crate) fn take_action(&mut self, game: &mut Game) -> Option<ClientAction> {
        if game.network && self.context.speed > 0 {
            game.speed = self.context.speed;
        }
        if let Some(request) = self.request.take() {
            if game.sim.developer_request(request) {
                if !game.network {
                    match request.action {
                        Action::Cheats(on) => game.console.cheats = on,
                        Action::Speed(factor) => {
                            if let Some(level) = speed_level(factor) {
                                game.speed = level;
                            }
                        }
                        _ => {}
                    }
                }
                output::dev_msg(2, "Console request queued.\n");
            } else {
                self.reply("Simulation unavailable.");
            }
        }
        self.client_action.take()
    }

    fn send(&mut self, action: Action) {
        let Some(view) = &self.context.session else {
            self.reply("No active game.");
            return;
        };
        let request = Request {
            action,
            epoch: view.policy.epoch,
        };
        match view.policy.check(self.context.local, request) {
            Ok(()) => self.request = Some(request),
            Err(reason) => self.reply(reason),
        }
    }

    fn lookup(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name.eq_ignore_ascii_case(name))
    }

    fn run(&mut self, line: &str) {
        use Kind::*;
        let args = match tokens(line) {
            Ok(a) => a,
            Err(message) => {
                self.reply(message);
                return;
            }
        };
        let Some((name, args)) = args.split_first() else {
            return;
        };
        let Some(entry) = self.lookup(name) else {
            self.reply(format!("Unknown command: {name}"));
            return;
        };
        let (kind, name, usage) = (entry.kind, entry.name.clone(), format!("Usage: {}", entry.usage));
        if entry.variable() && kind != Developer && self.context.session.is_none() {
            self.reply("No active game.");
            return;
        }
        if entry.variable() && args.is_empty() && !matches!(kind, Ai(_)) {
            self.reply(format!("{name} is {}", self.context.value(kind, 0)));
            return;
        }
        match kind {
            Clear if args.is_empty() => self.clear_output(),
            Echo => self.reply(args.join(" ")),
            Help if args.len() == 1 => {
                if let Some(target) = self.lookup(&args[0]) {
                    let usage = target.usage.clone();
                    self.line(output::DESCRIPTION, target.description.clone());
                    self.reply("Usage:");
                    self.reply(usage);
                } else {
                    self.reply(format!("Unknown name: {}", args[0]));
                }
            }
            Find if args.is_empty() => self.reply(usage),
            Help | List | Variables if !args.is_empty() => self.reply(usage),
            Help | List | Variables | Find => {
                let query = args.join(" ").to_ascii_lowercase();
                let mut results = Vec::new();
                for e in &self.entries {
                    if kind == Variables && !e.variable() {
                        continue;
                    }
                    if !query.is_empty()
                        && !e.name.to_ascii_lowercase().contains(&query)
                        && !e.description.to_ascii_lowercase().contains(&query)
                    {
                        continue;
                    }
                    let value = if e.variable() {
                        format!("  {}", self.context.value(e.kind, 0))
                    } else {
                        String::new()
                    };
                    results.push(format!("{}  {}{value}", e.realm(), e.name));
                }
                if results.is_empty() {
                    self.reply("No matches.");
                }
                for text in results {
                    self.reply(text);
                }
            }
            Ai(key) if args.len() <= 2 => {
                let player = match args.first().map(|a| a.parse::<u8>()) {
                    None => 0,
                    Some(Ok(p)) if p <= 8 => p,
                    _ => {
                        self.reply(usage);
                        return;
                    }
                };
                let view = self.context.session.as_ref().unwrap();
                if player != 0 && !view.present(player) {
                    self.reply("Player is not in this game.");
                    return;
                }
                if let Some(arg) = args.get(1) {
                    let (_, min, max) = ai_definition(key).unwrap();
                    let value = if key >= vars::VARS {
                        parse_bool(arg).map(i32::from)
                    } else {
                        arg.parse::<i32>().ok()
                    };
                    if let Some(value) = value.filter(|v| (min..=max).contains(v)) {
                        self.send(Action::Ai { key, player, value });
                    } else {
                        self.reply(format!("Expected {min} to {max}. {usage}"));
                    }
                } else {
                    let value = self.context.value(kind, player);
                    if value == "MIXED" {
                        let rows: Vec<_> = (1..=8)
                            .filter(|&p| view.present(p))
                            .map(|p| format!("{name} for Player_{p} is {}", view.value(key, p)))
                            .collect();
                        for row in rows {
                            self.reply(row);
                        }
                    } else {
                        self.reply(format!("{name} for {} is {value}", player_label(player)));
                    }
                }
            }
            _ if args.len() == 1 => {
                let arg = &args[0];
                match kind {
                    Vote if arg.eq_ignore_ascii_case("yes") || arg.eq_ignore_ascii_case("no") => {
                        self.send(Action::Vote(arg.eq_ignore_ascii_case("yes")))
                    }
                    Cheats | Clouds => {
                        let Some(on) = parse_bool(arg) else {
                            self.reply(usage);
                            return;
                        };
                        if kind == Cheats {
                            self.send(Action::Cheats(on));
                        } else {
                            self.client_action = Some(ClientAction::Clouds(on));
                            self.reply(format!("{name} set to {}", boolean(on)));
                        }
                    }
                    Volume | Music | Developer | Speed => {
                        let Ok(v) = arg.parse::<u32>() else {
                            self.reply(usage);
                            return;
                        };
                        match kind {
                            Speed if speed_level(v).is_some() => {
                                self.send(Action::Speed(v));
                                return;
                            }
                            Developer if v <= 2 => output::set_developer(v as u8),
                            Volume if v <= 100 => self.client_action = Some(ClientAction::Volume(v)),
                            Music if v <= 100 => self.client_action = Some(ClientAction::Music(v)),
                            _ => {
                                self.reply(usage);
                                return;
                            }
                        }
                        self.reply(format!("{name} set to {v}"));
                    }
                    _ => self.reply(usage),
                }
            }
            _ => self.reply(usage),
        }
    }
}
