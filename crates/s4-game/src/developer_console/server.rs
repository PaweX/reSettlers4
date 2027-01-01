//! The only writer of developer-console session state. The UI holds an immutable view.
//! SP requests run between ticks on the owner thread. Network requests travel through
//! the original lockstep and are applied at the same tick boundary on every peer.
use arc_swap::ArcSwap;
use s4_sim::{
    Command, PlayerCommand, World,
    ai::vars::{self, PlayerVars},
};
use std::sync::{
    Arc,
    mpsc::{self, Receiver, Sender},
};

use super::{ai_definition, boolean, player_label, speed_level};

/// Private turn message, distinct from the original chat, save and world commands.
/// Only numbers are accepted. No command strings, host claims, or Lua on the wire.
const CONSOLE_KIND: u32 = u32::from_le_bytes(*b"DC01");
const VOTE_TICKS: u32 = crate::TICKS_PER_MINUTE / 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Cheats(bool),
    Vote(bool),
    Speed(u32),
    Ai { key: usize, player: u8, value: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    pub epoch: u32,
    pub action: Action,
}

pub(crate) fn is_console(command: &Command) -> bool {
    matches!(command, Command::Other { kind: CONSOLE_KIND, .. })
}

impl Request {
    pub(crate) fn encode(self) -> Command {
        use Action::*;
        let (op, data) = match self.action {
            Cheats(on) => (1, vec![on as u16]),
            Vote(yes) => (2, vec![yes as u16]),
            Speed(factor) => (3, vec![factor as u16]),
            Ai { key, player, value } => (
                4,
                vec![key as u16, player as u16, value as u16, (value as u32 >> 16) as u16],
            ),
        };
        Command::Other {
            kind: CONSOLE_KIND,
            wparam: self.epoch,
            lparam: op,
            data,
        }
    }

    fn decode(command: &Command) -> Option<Self> {
        let Command::Other {
            kind: CONSOLE_KIND,
            wparam,
            lparam,
            data,
        } = command
        else {
            return None;
        };
        let action = match (*lparam, data.as_slice()) {
            (1, [v]) if *v <= 1 => Action::Cheats(*v == 1),
            (2, [v]) if *v <= 1 => Action::Vote(*v == 1),
            (3, [v]) if speed_level(*v as u32).is_some() => Action::Speed(*v as u32),
            (4, [key, player, low, high]) if *player <= 8 => {
                let key = *key as usize;
                let value = (*low as u32 | ((*high as u32) << 16)) as i32;
                let (_, min, max) = ai_definition(key)?;
                if !(min..=max).contains(&value) {
                    return None;
                }
                Action::Ai {
                    key,
                    player: *player as u8,
                    value,
                }
            }
            _ => return None,
        };
        Some(Self { epoch: *wparam, action })
    }
}

fn bit(player: u8) -> u16 {
    if (1..=8).contains(&player) { 1 << player } else { 0 }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Policy {
    pub host: u8, // zero denotes single player
    pub humans: u16,
    pub enabled: bool,
    pub yes: u16,
    pub deadline: u32,
    pub epoch: u32,
}

impl Policy {
    pub fn multiplayer(self) -> bool {
        self.host != 0
    }
    pub fn voting(self) -> bool {
        self.yes != 0
    }
    pub fn can_vote(self, player: u8) -> bool {
        self.voting() && self.humans & !self.yes & bit(player) != 0
    }

    fn finish(&mut self, enabled: bool) {
        self.epoch = self.epoch.wrapping_add(1);
        self.enabled = enabled;
        self.yes = 0;
        self.deadline = 0;
    }

    /// An epoch change invalidates queued writes, including those from a previous vote.
    fn begin_tick(&mut self, tick: u32, departed: u16) -> Option<&'static str> {
        let changed = self.humans & departed != 0;
        self.humans &= !departed;
        if changed || (self.voting() && tick.wrapping_sub(self.deadline) < (1 << 31)) {
            let announce = self.enabled || self.voting();
            self.finish(false);
            if announce {
                return Some(if changed {
                    "Roster changed. sv_cheats is FALSE"
                } else {
                    "Vote expired. sv_cheats is FALSE"
                });
            }
        }
        None
    }

    pub fn check(self, player: u8, request: Request) -> Result<(), &'static str> {
        if !self.multiplayer() {
            return match request.action {
                Action::Vote(_) => Err("No multiplayer vote."),
                Action::Ai { .. } if !self.enabled => Err("Requires sv_cheats 1."),
                _ => Ok(()),
            };
        }
        if self.epoch != request.epoch {
            return Err("Session state changed. Try again.");
        }
        if self.humans & bit(player) == 0 {
            return Err("Not an active player.");
        }
        match request.action {
            Action::Vote(_) if self.can_vote(player) => Ok(()),
            Action::Vote(_) => Err("No vote pending for you."),
            _ if player != self.host => Err("Only the host can change this setting."),
            Action::Cheats(true) if self.voting() => Err("Vote already in progress."),
            Action::Cheats(_) => Ok(()),
            _ if !self.enabled => Err("Requires sv_cheats 1."),
            _ => Ok(()),
        }
    }

    fn consent(&mut self, tick: u32, player: u8, action: Action) -> String {
        match action {
            Action::Cheats(true) if self.enabled => return "sv_cheats is TRUE".into(),
            Action::Cheats(true) if self.multiplayer() => {
                self.epoch = self.epoch.wrapping_add(1);
                self.deadline = tick.wrapping_add(VOTE_TICKS);
                self.yes = bit(player);
            }
            Action::Cheats(on) => self.finish(on),
            Action::Vote(true) => self.yes |= bit(player),
            Action::Vote(false) => {
                self.finish(false);
                return "Vote declined. sv_cheats is FALSE".into();
            }
            _ => unreachable!(),
        }
        if self.voting() {
            if self.yes != self.humans {
                return format!(
                    "Vote to enable sv_cheats ({}/{}). Type vote yes or vote no.",
                    self.yes.count_ones(),
                    self.humans.count_ones()
                );
            }
            self.finish(true);
        }
        format!("sv_cheats set to {}", boolean(self.enabled))
    }
}

#[derive(Default)]
pub(super) struct View {
    pub policy: Policy,
    pub variables: PlayerVars,
    pub active: u16,
    pub level: u32,
}

impl View {
    pub fn present(&self, player: u8) -> bool {
        self.active & bit(player) != 0
    }
    pub fn value(&self, key: usize, player: u8) -> i32 {
        if key < vars::VARS {
            self.variables.get(player, key)
        } else {
            self.variables.is_on(player, vars::switch::ALL[key - vars::VARS]) as i32
        }
    }
}

pub(crate) struct Client {
    pub(super) view: Arc<ArcSwap<View>>,
    pub(super) replies: Receiver<String>,
}

pub(crate) struct Server {
    view: Arc<ArcSwap<View>>,
    replies: Sender<String>,
    policy: Policy,
    local: u8,
    /// The local clock consumes a committed speed change once, after this tick.
    pub(crate) speed_change: Option<u32>,
    network_level: u32,
}

pub(crate) fn channel() -> (Client, Server) {
    let (replies, rx) = mpsc::channel();
    let view = Arc::new(ArcSwap::from_pointee(View::default()));
    (
        Client {
            view: view.clone(),
            replies: rx,
        },
        Server {
            view,
            replies,
            policy: Policy::default(),
            local: 0,
            speed_change: None,
            network_level: 0,
        },
    )
}

impl Server {
    pub(crate) fn start(&mut self, local: u8, session: Option<&s4_net::Session>) {
        self.local = local;
        if let Some(session) = session {
            self.policy.host = session.host_player;
            for &player in session.lock.players() {
                self.policy.humans |= bit(player);
            }
        }
    }

    pub(crate) fn publish(&self, world: &World, level: u32) {
        let active = (1..=8)
            .filter(|&p| world.alliances.team(p) != 0)
            .fold(0, |mask, p| mask | bit(p));
        let current = self.view.load();
        if current.policy == self.policy
            && current.active == active
            && current.level == level
            && current.variables == world.ai.vars
        {
            return;
        }
        self.view.store(Arc::new(View {
            policy: self.policy,
            active,
            variables: world.ai.vars.clone(),
            level,
        }));
    }

    /// Mix in only agreed session data, never local UI state, time or pending requests.
    pub(crate) fn checksum(&self) -> u64 {
        let p = self.policy;
        [
            p.host as u32,
            p.humans as u32,
            p.enabled as u32,
            p.yes as u32,
            p.deadline,
            p.epoch,
            self.network_level,
        ]
        .into_iter()
        .fold(0u64, |acc, v| acc.wrapping_mul(0x100_0000_01b3) ^ u64::from(v))
    }

    pub(crate) fn local(&mut self, world: &mut World, request: Request) {
        self.apply(
            &mut world.ai.vars,
            |p| world.alliances.team(p) != 0,
            world.tick,
            self.local,
            request,
        );
    }

    /// Called only after Lockstep::ready returned all participants' commands.
    pub(crate) fn turn(
        &mut self,
        world: &mut World,
        tick: u32,
        lock: &s4_net::Lockstep,
        commands: &mut Vec<PlayerCommand>,
    ) {
        let departed = lock
            .departed()
            .into_iter()
            .filter(|&(_, at)| at == tick)
            .fold(0, |mask, (p, _)| mask | bit(p));
        if let Some(message) = self.policy.begin_tick(tick, departed) {
            let _ = self.replies.send(message.into());
        }
        self.resolve(&mut world.ai.vars, |p| world.alliances.team(p) != 0, tick, commands);
    }

    fn resolve(
        &mut self,
        variables: &mut PlayerVars,
        present: impl Fn(u8) -> bool + Copy,
        tick: u32,
        commands: &mut Vec<PlayerCommand>,
    ) {
        let epoch = self.policy.epoch;
        // A host cancellation takes priority over all writes in the same turn.
        if commands.iter().any(|c| {
            c.player == self.policy.host
                && self.policy.humans & bit(c.player) != 0
                && Request::decode(&c.command)
                    == Some(Request {
                        epoch,
                        action: Action::Cheats(false),
                    })
        }) {
            self.policy.finish(false);
            let _ = self.replies.send("sv_cheats set to FALSE".into());
            commands.retain(|c| !is_console(&c.command));
            return;
        }
        commands.retain(|c| {
            if !is_console(&c.command) {
                return true;
            }
            if let Some(request) = Request::decode(&c.command) {
                // A vote cannot grant permission to a write in this same turn.
                if request.epoch == epoch {
                    self.apply(variables, present, tick, c.player, request);
                } else if c.player == self.local {
                    let _ = self.replies.send("Expired console request.".into());
                }
            }
            false
        });
    }

    fn apply(
        &mut self,
        variables: &mut PlayerVars,
        present: impl Fn(u8) -> bool,
        tick: u32,
        player: u8,
        request: Request,
    ) {
        let result = self.execute(variables, present, tick, player, request);
        match result {
            Ok(message) => {
                let _ = self.replies.send(message);
            }
            Err(reason) if self.local == player => {
                let _ = self.replies.send(reason.into());
            }
            Err(_) => {}
        }
    }

    fn execute(
        &mut self,
        variables: &mut PlayerVars,
        present: impl Fn(u8) -> bool,
        tick: u32,
        player: u8,
        request: Request,
    ) -> Result<String, &'static str> {
        self.policy.check(player, request)?;
        Ok(match request.action {
            Action::Cheats(_) | Action::Vote(_) => self.policy.consent(tick, player, request.action),
            Action::Speed(factor) => {
                let level = speed_level(factor).ok_or("Invalid speed.")?;
                self.speed_change = Some(level);
                if self.policy.multiplayer() {
                    self.network_level = level;
                }
                format!("game_speed set to {factor}")
            }
            Action::Ai {
                key,
                player: target,
                value,
            } => {
                let (name, min, max) = ai_definition(key).ok_or("Unknown AI variable.")?;
                if !(min..=max).contains(&value) {
                    return Err("Value outside the allowed range.");
                }
                if target > 8 || (target != 0 && !present(target)) {
                    return Err("Player is not in this game.");
                }
                variables.set_player_var(target.into(), name, value, value, value, present);
                format!("AI.{name} set to {value} for {}", player_label(target))
            }
        })
    }
}

impl Request {
    pub(crate) fn legacy(enabled: bool) -> Self {
        Self {
            epoch: 0,
            action: Action::Cheats(enabled),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use s4_net::{Lockstep, wire::Packet};
    fn req(epoch: u32, action: Action) -> Request {
        Request { epoch, action }
    }
    fn peer(local: u8) -> Server {
        let (_, mut engine) = channel();
        engine.local = local;
        engine.policy = Policy {
            host: 2,
            humans: bit(1) | bit(2),
            ..Default::default()
        };
        engine
    }
    #[test]
    fn wire_rejects_bad_fields() {
        let mut command = req(
            0,
            Action::Ai {
                key: vars::VARS,
                player: 0,
                value: 1,
            },
        )
        .encode();
        if let Command::Other { data, .. } = &mut command {
            data.push(0);
        }
        assert!(Request::decode(&command).is_none());
        for action in [
            Action::Ai {
                key: 0,
                player: 9,
                value: 1,
            },
            Action::Ai {
                key: vars::VARS,
                player: 1,
                value: 2,
            },
            Action::Ai {
                key: 250,
                player: 1,
                value: 1,
            },
            Action::Ai {
                key: 0,
                player: 0,
                value: -1,
            },
            Action::Speed(0),
        ] {
            assert!(Request::decode(&req(0, action).encode()).is_none());
        }
    }
    #[test]
    fn single_player_speed_and_legacy_cheats() {
        let (_, mut engine) = channel();
        let mut variables = PlayerVars::default();
        for (factor, level) in super::super::SPEEDS {
            engine
                .execute(&mut variables, |_| true, 0, 1, req(0, Action::Speed(factor)))
                .unwrap();
            assert_eq!(engine.speed_change.take(), Some(level));
        }
        let key = vars::var_index("UsePioneers").unwrap();
        let write = req(
            0,
            Action::Ai {
                key,
                player: 0,
                value: 0,
            },
        );
        let mut original = crate::msgwin::Console::default();
        for (command, enabled) in [("!hjb", false), ("!incubation2", true), ("!hjb", false)] {
            original.line(command, false);
            engine
                .execute(&mut variables, |_| true, 0, 1, Request::legacy(original.cheats))
                .unwrap();
            assert_eq!(engine.execute(&mut variables, |_| true, 0, 1, write).is_ok(), enabled);
        }
        assert_eq!(variables.get(0, key), 2);
        for p in 1..=8 {
            assert_eq!(variables.get(p, key), 0);
        }
    }
    #[test]
    fn two_locksteps_agree_on_host_vote_and_writes() {
        let mut engines = [peer(1), peer(2)];
        let mut locks = [Lockstep::new(1, &[1, 2], 0, 64, 0), Lockstep::new(2, &[1, 2], 0, 64, 0)];
        let mut vars = [PlayerVars::default(), PlayerVars::default()];
        let change = Action::Ai {
            key: vars::VARS,
            player: 0,
            value: 0,
        };
        for (i, (sender, request)) in [
            (1, req(0, Action::Cheats(true))), // non-host cannot propose
            (2, req(0, Action::Speed(2))),     // not enabled
            (2, req(0, Action::Cheats(true))),
            (2, req(1, change)), // still voting
            (1, req(1, Action::Vote(true))),
            (1, req(2, change)), // enabled, but not host
            (2, req(2, change)),
            (2, req(2, Action::Speed(2))),
            (2, req(2, Action::Cheats(false))),
            (2, req(2, Action::Speed(5))), // stale
        ]
        .into_iter()
        .enumerate()
        {
            let tick = (i as u32 + 1) * 2;
            locks[sender - 1].issue(request.encode());
            for index in 0..2 {
                let from = index as u8 + 1;
                let turns = locks[index].produce(tick - 2);
                let bytes = Packet::Turns {
                    from,
                    turns,
                    acks: vec![],
                    left: vec![],
                }
                .encode(123);
                let (123, Packet::Turns { turns, .. }) = Packet::decode(&bytes).unwrap() else {
                    panic!("invalid turn")
                };
                for turn in turns {
                    locks[1 - index].receive_from(&turn, from);
                    locks[1 - index].receive_from(&turn, from); // duplicate transport
                }
            }
            for index in 0..2 {
                let mut commands = locks[index].ready(tick).unwrap();
                engines[index].resolve(&mut vars[index], |_| true, tick, &mut commands);
                assert!(commands.is_empty());
                assert_eq!(engines[index].policy.enabled, (4..8).contains(&i));
                assert_eq!(engines[index].speed_change.take(), (i == 7).then_some(3));
                assert_eq!(vars[index].is_on(1, vars::switch::ALL[0]), i < 6);
            }
            assert_eq!(engines[0].checksum(), engines[1].checksum());
            assert_eq!(vars[0], vars[1]);
        }
    }
    #[test]
    fn cancellation_beats_writes_in_the_same_turn_and_keeps_regular_commands() {
        let mut engine = peer(2);
        engine.policy.enabled = true;
        let mut variables = PlayerVars::default();
        let change = Action::Ai {
            key: vars::VARS,
            player: 1,
            value: 0,
        };
        let regular = Command::Other {
            kind: 12345,
            wparam: 0,
            lparam: 0,
            data: vec![],
        };
        let mut commands = vec![
            PlayerCommand::new(2, req(0, change).encode()),
            PlayerCommand::new(1, regular),
            PlayerCommand::new(2, req(0, Action::Cheats(false)).encode()),
        ];
        engine.resolve(&mut variables, |_| true, 2, &mut commands);
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].player, 1);
        assert!(!engine.policy.enabled);
        assert!(variables.is_on(1, vars::switch::ALL[0]));
    }

    #[test]
    fn vote_timeout_decline_and_disconnect() {
        for scenario in 0..3 {
            let mut s = peer(1);
            let mut vars = PlayerVars::default();
            s.execute(&mut vars, |_| true, 1, 2, req(0, Action::Cheats(true)))
                .unwrap();
            assert!(s.policy.voting());
            match scenario {
                0 => {
                    s.policy.begin_tick(1 + VOTE_TICKS, 0);
                }
                1 => {
                    s.execute(&mut vars, |_| true, 2, 1, req(1, Action::Vote(false)))
                        .unwrap();
                }
                _ => {
                    s.policy.begin_tick(2, bit(2));
                }
            }
            assert!(!s.policy.enabled && !s.policy.voting());
            assert!(s.policy.check(1, req(1, Action::Vote(true))).is_err());
        }
    }
}
