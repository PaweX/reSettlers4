//! The normal (non Dark Tribe) sector AI's agents (`CAINormalSectorAI`, ctor 0x442180; their
//! order and periods in [`super::model::NORMAL_AGENTS`]). Own reverse engineering of the shipped
//! exe; decompiles in `tools/re/decompiled/script/ai/s2/`. No AI save exists to check them
//! against: every choice the code alone does not settle is marked [inf].

use crate::World;
use crate::ai::vars::switch;

/// The sector AI's walking sector (+0x100).
fn sector_of(world: &World, p: u8, s: u8) -> u16 {
    world.ai.players.get(p as usize).and_then(|a| a.as_ref()).and_then(|a| a.body.sectors.get(s as usize)).map_or(0, |x| x.sector())
}

/// Building type of the barracks.
const BARRACKS: i32 = 24;

/// `CAIAgentRecruitment::Execute` (0x432cd0, period 250): one game RNG draw (its bit 0 picks the
/// first barracks' archer / swordsman mix; the next barracks gets the other). For each READY
/// barracks of the player (`CBuildingMgr` list, 0x14eead4) whose ensign lies on the sector AI's
/// sector the soldier wishes of its eco-sector are rewritten by orders 5047 (`ChangeSoldierWish`:
/// type 0x43 with 0 clears them, a type with 0 then `n` sets `n`): swordsmen 1 (0x1d) 12,
/// bowmen 1 (0x20) 12, squad leaders (0x2c) 12; above AI level 1 also swordsmen 2 and bowmen 2 and
/// 3 by the mix (8 / 8 / 2, or 2 / 8 / 8 with swordsmen 3), and the tribe's specialists:
/// Romans (only with the squad agent's count +0x28 > 0) medics 0x23 / 0x24 / 0x25 at 1, Vikings
/// axe warriors 0x26 12, 0x27 4, Maya blowgun warriors 0x29 12, 0x2a 4, Trojans backpack
/// catapultists 0x3d 12, 0x3e 4. Each such barracks flips the mix. Returns 0 (its period).
pub fn recruitment(world: &mut World, p: u8, s: u8, romans_extra: i32) -> u32 {
    let sector = sector_of(world, p, s);
    let level = world.ai.vars.records.get(p as usize).map_or(0, |r| r.level);
    let race = world.race_of(p);
    let mut mix = world.rng.rand() & 1 != 0;
    for b in world.building_list(p as i32, BARRACKS) {
        let Some(e) = world.entities.by_index(b as u32) else { continue };
        let ensign = match &e.data {
            crate::entity::EntityData::Building(d) => d.ensign,
            _ => continue,
        };
        let ready = e.flags & crate::entity::flag::READY != 0;
        let on = world.grid.checked_index(ensign.x(), ensign.y()).is_some_and(|n| world.tiling.sector_of(n) == sector);
        if !ready || !on {
            continue;
        }
        let w = (b as u32) << 16;
        let mut send = |t: u32, n: u32| super::send(world, 5047, p, w | t, n);
        send(0x43, 0);
        for t in [0x1d, 0x20, 0x2c] {
            send(t, 0);
            send(t, 0xc);
        }
        if level != 1 {
            send(0x1e, 0);
            if !mix {
                send(0x1e, 8);
                send(0x1f, 0);
                send(0x1f, 8);
                send(0x21, 0);
                send(0x21, 2);
            } else {
                send(0x1e, 2);
                send(0x21, 0);
                send(0x21, 8);
                send(0x22, 0);
                send(0x22, 8);
            }
            match race {
                0 if romans_extra >= 1 => {
                    for t in [0x23, 0x24, 0x25] {
                        send(t, 0);
                        send(t, 1);
                    }
                }
                1 | 2 | 4 => {
                    let (a, b2) = match race {
                        1 => (0x26, 0x27),
                        2 => (0x29, 0x2a),
                        _ => (0x3d, 0x3e),
                    };
                    send(a, 0);
                    send(a, 0xc);
                    send(b2, 0);
                    send(b2, 4);
                }
                _ => {}
            }
        }
        mix = !mix;
    }
    0
}

/// Settler +0x54 (the to-do list iterator `NewToDoList` sets, 0x580fb0) → +0xc: its task type is
/// 0x11 (WAIT): the settler idles. [inf] read as the current task ([`crate::jobs::core::actual_task`]).
fn idle(world: &World, id: u16) -> bool {
    crate::jobs::core::actual_task(world, id).is_some_and(|t| t.task == crate::jobs::task::task_type::WAIT)
}

/// The tick of an entity's AI info (+4), 0 without one.
fn info_tick(world: &World, id: u16) -> u32 {
    world.ai.ext.get(&id).map_or(0, |x| x.tick)
}

fn set_info_tick(world: &mut World, id: u16, now: u32) {
    if let Some(i) = super::sector::info_ext(world, id) {
        i.tick = now;
    }
}

/// 0x431430: the spiral from `idx` to `max`, the index growing by `idx / 32 + 1` each step; the
/// next node on the map.
fn sparse_spiral(world: &World, x: i32, y: i32, idx: &mut usize, max: usize) -> Option<(i32, i32)> {
    let size = world.grid.size() as i32;
    while *idx <= max {
        let k = *idx;
        *idx = k + (k >> 5) + 1;
        let (nx, ny) = (x + crate::spiral::dx(k), y + crate::spiral::dy(k));
        if (nx as u32) < size as u32 && (ny as u32) < size as u32 {
            return Some((nx, ny));
        }
    }
    None
}

/// `CAIAgentGeologists::Execute(now)` (0x431750, period 100): the geologists (type 49) of slot 7
/// join reservoir 1; with none there, cost 0x80. Up to 10 of them that idle (their current task is
/// WAIT) or were last sent 500 ticks ago are sent again: along the sparse spiral 0x431430 from
/// `First(12)` to `Last(50)` around each, the first mountain node (ground 0x20) on its sector whose
/// tile is not an enemy's — or, from a mountain node that fails, the first such node of the next
/// 13 to its right — and they walk there (data0 0); without one, back to the anchor (data0 4).
pub fn geologists(world: &mut World, p: u8, s: u8, now: u32) -> u32 {
    use super::player::TfRef;
    for m in super::taskforce::members(world, TfRef::Slot(p, s, 7)) {
        if world.entities.by_index(m as u32).is_some_and(|e| e.kind == 49) {
            super::player::add_to(world, m, TfRef::Force(p, s, 1));
        }
    }
    let r1 = TfRef::Force(p, s, 1);
    if super::taskforce::count(world, r1) < 1 {
        return 0x80;
    }
    let enemies = world.alliances.enemy_bits[p.min(8) as usize];
    let size = world.grid.size() as i32;
    let mut k = 0;
    for m in super::taskforce::members(world, r1) {
        if k >= 10 {
            break;
        }
        if !(info_tick(world, m).wrapping_add(500) <= now || idle(world, m)) {
            continue;
        }
        set_info_tick(world, m, now);
        let Some(pos) = world.entities.by_index(m as u32).map(|e| e.pos) else { continue };
        let sector = super::sector::sector_at(world, pos.x(), pos.y());
        let ok = |world: &World, x: i32, y: i32| -> bool {
            let n = (y * size + x) as usize;
            if world.layers.ground[n] != 0x20 {
                return false;
            }
            let t = world.tiling.tile(world.tiling.normal[n]);
            t.sector == sector && enemies & crate::alliances::player_bit(t.owner()) == 0
        };
        let mut idx = crate::spiral::first(12);
        let max = crate::spiral::last(50);
        let mut found = None;
        while let Some((nx, ny)) = sparse_spiral(world, pos.x(), pos.y(), &mut idx, max) {
            if world.layers.ground[(ny * size + nx) as usize] != 0x20 {
                continue;
            }
            if ok(world, nx, ny) {
                found = Some((nx, ny));
                break;
            }
            if let Some(xx) = (nx + 1..=(nx + 13).min(size - 1)).find(|&xx| ok(world, xx, ny)) {
                found = Some((xx, ny));
                break;
            }
        }
        match found {
            Some((x, y)) => super::taskforce::move_entity(world, m, x, y, true),
            None => {
                let (ax, ay) = super::sector::anchor(world, p, s);
                super::taskforce::move_entity(world, m, ax, ay, false);
            }
        }
        k += 1;
    }
    0
}

/// .rdata 0x1163000: the 49 squares (7×7, by rings) around a square.
const SQUARES: [(i32, i32); 49] = [
    (0, 0), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1), (2, 0), (2, 1), (2, 2), (1, 2), (0, 2), (-1, 2), (-2, 2), (-2, 1),
    (-2, 0), (-2, -1), (-2, -2), (-1, -2), (0, -2), (1, -2), (2, -2), (2, -1), (3, 0), (3, 1), (3, 2), (3, 3), (2, 3), (1, 3), (0, 3), (-1, 3),
    (-2, 3), (-3, 3), (-3, 2), (-3, 1), (-3, 0), (-3, -1), (-3, -2), (-3, -3), (-2, -3), (-1, -3), (0, -3), (1, -3), (2, -3), (3, -3), (3, -2),
    (3, -1),
];

/// 0x4323f0 `(sx, sy)` with the search state (sector, team, best): the square's first tile (its
/// tile list 0x1391b20) on the sector that nobody owns; when the square's war-map cell has less
/// foreign strength than the best so far its centre is the best. True when the square had such a
/// tile.
fn square_pick(world: &World, sx: i32, sy: i32, sector: u16, p: u8, best: &mut (i32, i32, i32)) -> bool {
    let side = (world.grid.size() >> 4) as usize;
    let mut id = world.tiling.first_tile_of_square(sx as usize, sy as usize, side);
    while id != 0 {
        let t = world.tiling.tile(id);
        if t.sector == sector && t.ty & 0xf == 0 {
            let c = world.warmap.cell_strength(sx, sy);
            let foreign = c[0] as i32 - c.get(world.alliances.team(p)).copied().unwrap_or(0) as i32;
            if foreign < best.2 {
                *best = (t.center.x(), t.center.y(), foreign);
            }
            return true;
        }
        id = t.sq_next;
    }
    false
}

/// 0x432480 `(x, y)`: the pioneers' target near `(x, y)` on its sector: over the 49 squares around
/// (0x1163000) first those without enemy land whose neighbourhood holds land of our team, then —
/// when that gave nothing or only a place with more than 0x14 foreign strength — those with enemy
/// land: the unowned tile (see [`square_pick`]) with the least foreign strength.
fn pioneer_target(world: &World, p: u8, x: i32, y: i32) -> Option<(i32, i32)> {
    let sector = super::sector::sector_at(world, x, y);
    if sector == 0 {
        return None;
    }
    let side = world.grid.size() as i32 >> 4;
    let allies = world.alliances.ally_bits[p.min(8) as usize] as u8;
    let enemies = world.alliances.enemy_bits[p.min(8) as usize] as u8;
    let mut best = (0, 0, i32::MAX);
    let mut later = [false; 49];
    for (k, &(dx, dy)) in SQUARES.iter().enumerate() {
        let (sx, sy) = ((x >> 4) + dx, (y >> 4) + dy);
        if (sx as u32) < side as u32 && (sy as u32) < side as u32 {
            let o = world.tiling.owner_bits(sx, sy);
            if o[0] & enemies == 0 {
                if o[1] & allies != 0 {
                    square_pick(world, sx, sy, sector, p, &mut best);
                }
            } else {
                later[k] = true;
            }
        }
    }
    if best.2 > 0x14 || best.0 < 1 {
        for (k, &(dx, dy)) in SQUARES.iter().enumerate() {
            if later[k] {
                square_pick(world, (x >> 4) + dx, (y >> 4) + dy, sector, p, &mut best);
            }
        }
    }
    (best.0 > 0).then_some((best.0, best.1))
}

/// `CAIAgentPioneers::Execute(now)` (0x432620, period 100): with `UsePioneers` below 1, period · 4
/// at cost 1. The pioneers (type 47) of slot 7 join reservoir 5's back; with none there the target
/// (+0x28 / +0x2c, since +0x30) is cleared and the cost is 0x80. A target set less than 0x578 ticks
/// ago is kept — moved to the first node on the sector within 8 (0x431270) — while that node has
/// less than 0x10 foreign strength; otherwise a new one from the anchor (0x432480), else from the
/// first pioneer, else the anchor itself, and every pioneer goes; with a kept target only the
/// idle ones go (walk, data0 0; their info's tick noted). The three ints are not saved (a load
/// starts with none).
pub fn pioneers(world: &mut World, p: u8, s: u8, now: u32) -> u32 {
    use super::player::TfRef;
    use super::sched::{AgentRef, Agents};
    let r = AgentRef::Sector(s, super::sector::agent::PIONEERS);
    let period = world.ai.players[p as usize].as_ref().and_then(|a| a.body.get(r)).map_or(100, |a| a.period);
    if world.ai.vars.records.get(p as usize).map_or(0, |x| x.get(18)) < 1 {
        return period << 14 | 1;
    }
    let r5 = TfRef::Force(p, s, 5);
    for m in super::taskforce::members(world, TfRef::Slot(p, s, 7)) {
        if world.entities.by_index(m as u32).is_some_and(|e| e.kind == 47) {
            super::player::add_to(world, m, r5);
        }
    }
    let get = |world: &World| -> [i32; 3] {
        let e = world.ai.players[p as usize].as_ref().and_then(|a| a.body.get(r)).map_or(Vec::new(), |a| a.extra.clone());
        [e.first().copied().unwrap_or(0), e.get(1).copied().unwrap_or(0), e.get(2).copied().unwrap_or(0)]
    };
    let put = |world: &mut World, v: [i32; 3]| {
        if let Some(a) = world.ai.players[p as usize].as_mut().and_then(|a| a.body.agent(r)) {
            a.extra = v.to_vec();
        }
    };
    if super::taskforce::count(world, r5) < 1 {
        put(world, [0; 3]);
        return 0x80;
    }
    let mut a = get(world);
    let mut keep = false;
    if a[0] > 0 && a[1] > 0 && a[2] != 0 && now < (a[2] as u32).wrapping_add(0x578) {
        let sector = super::sector::sector_of(world, p, s);
        if let Some((x, y)) = super::sector::spiral_on_sector(world, a[0], a[1], 8, sector) {
            a[0] = x;
            a[1] = y;
            keep = crate::warmap::foreign_strength(world, x, y, p) < 0x10;
        }
    }
    if !keep {
        let (ax, ay) = super::sector::anchor(world, p, s);
        a = [ax, ay, 0];
        if let Some((x, y)) = pioneer_target(world, p, ax, ay) {
            a = [x, y, now as i32];
        } else if let Some(fp) = super::taskforce::first_pos(world, r5)
            && let Some((x, y)) = pioneer_target(world, p, fp.x(), fp.y())
        {
            a = [x, y, now as i32];
        }
    }
    put(world, a);
    for m in super::taskforce::members(world, r5) {
        if !keep || idle(world, m) {
            set_info_tick(world, m, now);
            super::taskforce::move_entity(world, m, a[0], a[1], true);
        }
    }
    0
}

// ---- gardeners (defence against the Dark Tribe, clearing its land) -------------------------
const GARDENER: u16 = 50;
/// Dark Tribe settler types that must be driven off before any gardening.
const DARK_SWORDSMAN: u16 = 29;
const DARK_BOWMAN: u16 = 32;
const DARK_GARDENER: u16 = 52;
const SHAMAN: u16 = 54;
const DARK_UNITS: [u16; 4] = [SHAMAN, DARK_GARDENER, DARK_SWORDSMAN, DARK_BOWMAN];
const TOOLSMITH: i32 = 21;
const DARK_TEMPLE: i32 = 50;
const DARK_FORTRESS: i32 = 51;
const MUSHROOM_FARM: usize = 49;
/// Bowman settler types, one per level.
const BOWMEN: [u16; 3] = [32, 33, 34];
/// Ticks between two reviews of the defence against the Dark Tribe, about five minutes of game
/// time: gardeners and shovels are ordered, targets given out, towers filled and released.
const REVIEW_PERIOD: u32 = 4200;
/// Ticks between two looks at the targets of the gardener groups, about fifteen seconds.
const TARGET_CHECK_PERIOD: u32 = 210;
/// A new target is left alone this long, about a minute, so that the group can get there.
const TARGET_GRACE: u32 = 840;
/// A target is done when no dark node is left this close to it.
const TARGET_RADIUS: i32 = 8;
/// Groups are given targets at least this far apart, as long as there are such targets.
const TARGET_SPACING: i32 = 16;
/// How many 16×16 cells around a group are searched for its next target.
const LOCAL_SEARCH_CELLS: i32 = 2;
/// Share of the gardeners which a strong player with several groups lends to an ally.
const ALLY_SHARE_PERCENT: usize = 30;
/// The smallest group lent to an ally.
const MIN_ALLY_GROUP: usize = 5;
/// The most shovels ordered at one review, so that the toolsmith is not blocked for long.
const MAX_SHOVEL_ORDER: i32 = 10;
/// How far, in percent of its sight, a military building of an easy computer player watches for
/// reasons to take a full garrison.
const EASY_GARRISON_REACH_PERCENT: i32 = 120;
/// The same for the stronger computer players.
const HARD_GARRISON_REACH_PERCENT: i32 = 150;
/// Free bowmen which stay out of the towers for other duties.
const BOWMEN_RESERVE: i32 = 10;
const MAX_GARDENER_GROUPS: usize = 3;
const MAX_GARDENERS: i32 = 30;
/// How far an escort soldier may be from the gardeners it guards before it is called back.
const ESCORT_RADIUS: i32 = 8;

/// Gardeners and their escort get new work orders at most this often (ticks).
const WORK_ORDER_PERIOD: u32 = 600;

/// Agent delay while Dark Tribe units are being fought.
const THREAT_CHECK_DELAY: u32 = 37;

/// A Dark Tribe unit this close to a gardener is a threat even off the own land.
const GARDENER_THREAT_RADIUS: i32 = 20;

/// Smallest force sent after Dark Tribe units (when that many soldiers can be found).
const MIN_STRIKE_FORCE: i32 = 10;

/// Fewer soldiers than this wait at home instead of attacking one by one.
const MIN_ATTACK_FORCE: usize = 5;

/// Soldiers this close to the foremost one count as gathered.
const GATHER_RADIUS: i32 = 8;

/// From this distance the force attacks without waiting for the rest.
const ENGAGE_RADIUS: i32 = 12;

/// How far from a squad of defenders a military building to guard is looked for after a fight,
/// the same as for the original intruder hunters on their way back.
const RETURN_SEARCH_RADIUS: i32 = 0x20;

/// An ally is a neighbour when its settlement comes this close (tiles) to an own one.
const NEIGHBOUR_DISTANCE: i32 = 8;

/// Soldiers to spare beyond the force itself before help for an ally is started.
const HELP_SPARE_SOLDIERS: i32 = 10;

/// Goods the toolsmith and weaponsmith live on. Unless one of those smithies has `SMITHY_STOCK`
/// of each waiting at it, the economy is too weak to help an ally.
const COAL: u8 = 10;
const IRON_BAR: u8 = 20;
const SMITHY_STOCK: u8 = 2;
const WEAPONSMITH: i32 = 22;

/// Shovels in stock needed to help with gardening when there are no gardeners yet.
const HELP_SPARE_SHOVELS: i32 = 5;

/// Ticks without an enemy before a hidden gardener group sets out again, about a minute. Without
/// it the gardeners would turn back as soon as their flight takes them away from the enemy.
const CALM_PERIOD: u32 = 840;

/// Military buildings (small tower, large tower, castle).
const TOWERS: [i32; 3] = [46, 47, 48];

/// Free carriers (above the reserved minimum) left alone before any gardener is recruited.
const FREE_CARRIER_RESERVE: i32 = 10;

/// Reviews without dark land after which the gardeners, all at home, become carriers again.
const CLEAN_REVIEWS_BEFORE_DISMISS: i32 = 2;

/// Reviews after which the gardeners at home are dismissed even if some are still away.
const REVIEWS_BEFORE_PARTIAL_DISMISS: i32 = 4;

/// Extra safety buffer outside the Dark Temple / Fortress aura radius (max aura is 24 tiles).
const AURA_SAFETY_MARGIN: i32 = 4;

/// Sleep delay on maps with neither a Dark Tribe player nor any dark land (cost 1).
const IDLE_NO_DARK_DELAY: u32 = 10_000;

/// Sleep delay when Dark Tribe is present on the map, but there is nothing to do.
const IDLE_CLEAN_DELAY: u32 = 100;

/// Minimum soldiers kept in a guarding `kind::SQUAD` when borrowing escort soldiers.
const MIN_SQUAD_KEEP: i32 = 5;

/// Layout of `agent.extra`: the `EXTRA_*` values, one `(x, y, tick)` target for every gardener
/// group, then the tick of the last garrison round and one `(building, earlier bow wish)` pair
/// for every filled tower. Not written to chunk 150: a loaded game starts with none, and a
/// running campaign is recognised by the members of the gardener reservoir.
///
/// -1 while the agent sleeps on a map without dark land.
const EXTRA_ASLEEP: usize = 0;
/// Reviews in a row which found no dark land to clear.
const EXTRA_CLEAN_REVIEWS: usize = 1;
/// Tick of the last work order.
const EXTRA_ORDER_TICK: usize = 2;
/// Set while an ally is helped with all forces.
const EXTRA_HELPING: usize = 4;
/// Tick of the last review.
const EXTRA_REVIEW_TICK: usize = 5;
/// Tick of the last look at the targets.
const EXTRA_CHECK_TICK: usize = 6;
/// The player whose land the groups clear, 0 for the own.
const EXTRA_LAND: usize = 7;
/// The ally on whose land the last group works, 0 for none.
const EXTRA_SHARE: usize = 8;
/// From here `(x, y, tick)` of every group. The tick is that of its target, or, negated, that of
/// the last enemy seen near the group while it hides. Index 3 before is unused.
const EXTRA_GROUPS: usize = 9;
const EXTRA_LEN: usize = EXTRA_GROUPS + MAX_GARDENER_GROUPS * 3;

/// Called on event `0x1d` when a node turns dark: wakes a sleeping gardeners agent if the map
/// previously had no Dark Tribe or dark land.
pub(crate) fn on_dark_land(world: &mut World, p: u8) {
    use super::sched::{AgentRef, Agents};
    let sectors = world.ai.players.get(p as usize).and_then(|a| a.as_ref()).map_or(0, |a| a.body.sectors.len());
    for s in 0..sectors {
        let r = AgentRef::Sector(s as u8, super::sector::agent::GARDENERS);
        let asleep = world.ai.players.get(p as usize).and_then(|a| a.as_ref()).and_then(|a| a.body.get(r)).is_some_and(|a| a.extra.first() == Some(&-1));
        if asleep {
            if let Some(a) = world.ai.players.get_mut(p as usize).and_then(|a| a.as_mut()).and_then(|a| a.body.agent(r)) {
                if a.extra.len() < EXTRA_LEN {
                    a.extra.resize(EXTRA_LEN, 0);
                }
                a.extra[0] = 1;
            }
            super::player::run_agent_now(world, p, s as u8, super::sector::agent::GARDENERS);
        }
    }
}

/// True when any active Dark Tribe player exists or any 16×16 land cell currently holds dark land.
fn has_dark_content(world: &World) -> bool {
    if (1..=8u8).any(|q| world.race_of(q) == 3 && world.alliances.team(q) != 0) {
        return true;
    }
    let side = (world.grid.size() >> 4) as i32;
    for cy in 0..side {
        for cx in 0..side {
            if world.animals.cells.get(cx, cy).dark() > 0 {
                return true;
            }
        }
    }
    false
}

/// Target gardener count scaled by the number of infected 16×16 cells (5, 10, 15, 20, or 30).
fn desired_gardeners(dark_cells: usize) -> i32 {
    match dark_cells {
        0 => 0,
        1..=2 => 5,
        3..=5 => 10,
        6..=9 => 15,
        10..=14 => 20,
        _ => 30,
    }
}

/// Split larger gardener forces into smaller groups (e.g. 2×10, 3×10 instead of 1×30).
fn gardener_group_count(count: usize) -> usize {
    match count {
        0..=10 => 1,
        11..=20 => 2,
        _ => MAX_GARDENER_GROUPS,
    }
}

/// The gardeners which have two soldiers each to guard them.
fn active_gardeners(gardeners: usize, escort: i32) -> usize {
    gardeners.min((escort / 2) as usize).min(MAX_GARDENERS as usize)
}

/// How the active gardeners are split into groups, the last one lent to an ally when there are
/// several.
#[derive(Clone, Copy)]
struct GardenerGroups {
    count: usize,
    /// Gardeners working for their own player; the rest is lent.
    own: usize,
    own_groups: usize,
}

impl GardenerGroups {
    fn new(active: usize, lends: bool) -> Self {
        let count = gardener_group_count(active);
        if !lends || count < 2 {
            return GardenerGroups { count, own: active, own_groups: count };
        }
        let lent = (active * ALLY_SHARE_PERCENT / 100).max(MIN_ALLY_GROUP);
        let own = active - lent;
        let own_groups = gardener_group_count(own).min(MAX_GARDENER_GROUPS - 1);
        GardenerGroups { count: own_groups + 1, own, own_groups }
    }

    /// The group of the gardener at `index`.
    fn of(&self, index: usize) -> usize {
        if index < self.own { index % self.own_groups } else { self.own_groups }
    }

    fn is_lent(&self, group: usize) -> bool {
        group >= self.own_groups && self.count > self.own_groups
    }
}

/// Hostile burning Dark Temple / Fortress aura exclusion zones `(center_x, center_y, safe_radius)`.
/// Mirrors `buildings::dark_temple::aura`: radius is `16 + 2 * farms` (max 24) around `(x+1, y+2)`.
fn dark_danger_zones(world: &World, p: u8) -> Vec<(i32, i32, i32)> {
    let mut zones = Vec::new();
    for q in 1..=8u8 {
        if !world.alliances.hostile(p, q) || world.race_of(q) != 3 {
            continue;
        }
        let farms = world.statistic.players.get(q as usize).and_then(|s| s.count.get(MUSHROOM_FARM)).copied().unwrap_or(0);
        // Without mushroom farms there are no flames and no aura.
        if farms <= 0 {
            continue;
        }
        let aura = if farms < 4 {
            farms * 2 + 16
        } else {
            24
        };
        let safe_r = aura + AURA_SAFETY_MARGIN;
        for kind in [DARK_TEMPLE, DARK_FORTRESS] {
            for b in world.building_list(q as i32, kind) {
                let Some(e) = world.entities.by_index(b as u32) else { continue };
                if e.flags & crate::entity::flag::DIED == 0 {
                    zones.push((e.x() + 1, e.y() + 2, safe_r));
                }
            }
        }
    }
    zones
}

fn in_dark_aura(zones: &[(i32, i32, i32)], x: i32, y: i32) -> bool {
    zones.iter().any(|&(zx, zy, zr)| crate::spiral::grid_distance(x - zx, y - zy) <= zr)
}

/// True when `eco` is the player's and has diggers or builders: a settlement, not just an outpost.
fn has_active_economy(world: &World, p: u8, eco: u16) -> bool {
    world.economy.owner(eco) == p && world.economy.get(eco).is_some_and(|e| crate::eco::WORKERS.iter().any(|&k| e.settlers[k as usize] > 0))
}

/// The eco-sectors where the player has soldiers outside its buildings, the Dark Tribe defence
/// force apart, which only passes through.
fn soldier_ecos(world: &World, p: u8, s: u8) -> Vec<u16> {
    let mut defence = super::taskforce::members(world, super::player::TfRef::Force(p, s, super::sector::force::DARK_DEFENCE));
    defence.extend(defenders(world, p, s));
    let mut ecos: Vec<u16> = super::player::settler_types(world.race_of(p))
        .iter()
        .flat_map(|&kind| crate::settler_lists::iter(world, p, kind))
        .filter(|id| !defence.contains(id))
        .filter_map(|id| world.entities.by_index(u32::from(id)))
        .filter(|e| (2..=5).contains(&e.warrior_type()) && e.flags & crate::entity::flag::SELECTABLE != 0)
        .filter_map(|e| world.grid.checked_index(e.x(), e.y()).map(|n| world.tiling.eco_sector_of(n)))
        .filter(|&eco| eco != 0)
        .collect();
    ecos.sort_unstable();
    ecos.dedup();
    ecos
}

/// Whether the land of `land` at or next to `(x, y)` is worth defending: a settlement, or a
/// separate piece of land where the defending player has soldiers already (`held`).
fn defended_land(world: &World, land: u8, x: i32, y: i32, held: &[u16]) -> bool {
    use super::squads::{NEIGHBOUR_DIRECTIONS, OWN_LAND_REACH};
    let around = NEIGHBOUR_DIRECTIONS.iter().flat_map(|&(dx, dy)| (1..=OWN_LAND_REACH).map(move |k| (x + dx * k, y + dy * k)));
    std::iter::once((x, y))
        .chain(around)
        .filter_map(|(nx, ny)| world.grid.checked_index(nx, ny))
        .filter(|&n| world.tiling.owner_of(n) == land)
        .map(|n| world.tiling.eco_sector_of(n))
        .any(|eco| has_active_economy(world, land, eco) || held.contains(&eco))
}

/// A walkable dark node on `sector` that the gardeners should clear: own land of a settlement,
/// outside the auras. As for the gardener's job, nothing may stand on it, unless a gardener has
/// reserved it and is working there.
fn workable(world: &World, p: u8, x: i32, y: i32, sector: u16, zones: &[(i32, i32, i32)]) -> bool {
    let Some(n) = world.grid.checked_index(x, y) else { return false };
    let f = world.layers.flags[n];
    f & 4 != 0
        && f & 1 == 0
        && (world.layers.map_object[n] == 0 || f & crate::jobs::gardener::RESERVED != 0)
        && world.tiling.sector_of(n) == sector
        && world.tiling.owner_of(n) == p
        && has_active_economy(world, p, world.tiling.eco_sector_of(n))
        && !in_dark_aura(zones, x, y)
}

/// The flags of the player's military buildings. The nodes of a building itself are blocked and
/// belong to no sector.
fn towers(world: &World, p: u8) -> Vec<(i32, i32)> {
    TOWERS
        .iter()
        .flat_map(|&kind| world.building_list(p as i32, kind))
        .filter_map(|b| world.entities.by_index(b as u32))
        .filter(|e| e.flags & crate::entity::flag::DIED == 0)
        .filter_map(|e| match &e.data {
            crate::entity::EntityData::Building(d) => Some((d.ensign.x(), d.ensign.y())),
            _ => None,
        })
        .collect()
}

/// Where the player's gardeners set out from: its military buildings and the sector's anchor.
fn bases(world: &World, p: u8, s: u8) -> Vec<(i32, i32)> {
    let mut at = towers(world, p);
    at.push(super::sector::anchor(world, p, s));
    at
}

/// Where the gardeners set out from on the land of `land`: its military buildings, so that the
/// work spreads from its own towers. Without any there, the bases of the helping player.
fn land_bases(world: &World, p: u8, s: u8, land: u8) -> Vec<(i32, i32)> {
    let at = towers(world, land);
    if land == p || at.is_empty() { bases(world, p, s) } else { at }
}

/// The own and allied towers on `sector` where gardeners can hide, each with whether a threat is
/// at it.
fn refuges(world: &World, p: u8, sector: u16, threats: &[(i32, i32)]) -> Vec<((i32, i32), bool)> {
    let team = world.alliances.team(p);
    (1..=8u8)
        .filter(|&q| q == p || (team != 0 && world.alliances.team(q) == team))
        .flat_map(|q| towers(world, q))
        .filter(|&(x, y)| super::sector::sector_at(world, x, y) == sector)
        .map(|t| (t, threats.iter().any(|&(x, y)| crate::spiral::grid_distance(t.0 - x, t.1 - y) <= ENGAGE_RADIUS)))
        .collect()
}

/// Where a gardener at `from` hides: the nearest of the `refuges`, preferably one with no threat
/// at it, else the sector's anchor.
fn refuge(world: &World, p: u8, s: u8, from: (i32, i32), refuges: &[((i32, i32), bool)]) -> (i32, i32) {
    refuges
        .iter()
        .min_by_key(|&&((x, y), threatened)| (threatened, crate::spiral::grid_distance(from.0 - x, from.1 - y)))
        .map_or_else(|| super::sector::anchor(world, p, s), |&(t, _)| t)
}

/// One dark node per infected 16×16 cell of `land`'s settlements on the sector: the node nearest
/// to one of `bases`. Cells with fewer foreign warriors come first, then the nearer ones.
fn dark_targets(world: &World, land: u8, sector: u16, bases: &[(i32, i32)], zones: &[(i32, i32, i32)]) -> Vec<(i32, i32)> {
    let side = (world.grid.size() >> 4) as i32;
    let own = crate::alliances::player_bit(land) as u8;
    let team = world.alliances.team(land);
    let distance = |x: i32, y: i32| bases.iter().map(|&(bx, by)| crate::spiral::grid_distance(x - bx, y - by)).min().unwrap_or(0);
    let mut targets = Vec::new();
    for sy in 0..side {
        for sx in 0..side {
            if world.animals.cells.get(sx, sy).dark() == 0 || world.tiling.owner_bits(sx, sy)[0] & own == 0 {
                continue;
            }
            let nodes = (sy << 4..(sy << 4) + 16).flat_map(|y| (sx << 4..(sx << 4) + 16).map(move |x| (x, y)));
            let Some((x, y)) = nodes.filter(|&(x, y)| workable(world, land, x, y, sector, zones)).min_by_key(|&(x, y)| distance(x, y)) else { continue };
            let c = world.warmap.cell_strength(sx, sy);
            let foreign = (c[0] as i32 - c.get(team).copied().unwrap_or(0) as i32).max(0);
            targets.push((foreign, distance(x, y), x, y));
        }
    }
    targets.sort_unstable();
    targets.into_iter().map(|(_, _, x, y)| (x, y)).collect()
}

/// Whether there is still a workable dark node within `TARGET_RADIUS` of `(x, y)`.
fn target_still_valid(world: &World, p: u8, x: i32, y: i32, sector: u16, zones: &[(i32, i32, i32)]) -> bool {
    let around = -TARGET_RADIUS..=TARGET_RADIUS;
    !in_dark_aura(zones, x, y)
        && around.clone().any(|dy| around.clone().any(|dx| crate::spiral::grid_distance(dx, dy) <= TARGET_RADIUS && workable(world, p, x + dx, y + dy, sector, zones)))
}

/// The workable dark node of `land` nearest to `from`, searched only in the cells around it.
fn local_dark_target(world: &World, land: u8, from: (i32, i32), sector: u16, zones: &[(i32, i32, i32)]) -> Option<(i32, i32)> {
    let side = (world.grid.size() >> 4) as i32;
    let around = |c: i32| (c - LOCAL_SEARCH_CELLS).max(0)..=(c + LOCAL_SEARCH_CELLS).min(side - 1);
    around(from.1 >> 4)
        .flat_map(|cy| around(from.0 >> 4).map(move |cx| (cx, cy)))
        .filter(|&(cx, cy)| world.animals.cells.get(cx, cy).dark() > 0)
        .flat_map(|(cx, cy)| (cy << 4..(cy << 4) + 16).flat_map(move |y| (cx << 4..(cx << 4) + 16).map(move |x| (x, y))))
        .filter(|&(x, y)| workable(world, land, x, y, sector, zones))
        .min_by_key(|&(x, y)| crate::spiral::grid_distance(x - from.0, y - from.1))
}

/// The first of `targets` away from those already `taken`, else the first at all.
fn spaced_target(targets: &[(i32, i32)], taken: &[(i32, i32)]) -> Option<(i32, i32)> {
    let apart = |&(x, y): &(i32, i32)| taken.iter().all(|&(tx, ty)| crate::spiral::grid_distance(x - tx, y - ty) >= TARGET_SPACING);
    targets.iter().copied().find(apart).or_else(|| targets.first().copied())
}

/// The flags of the player's military buildings on `sector` which stand in a settlement, each with
/// the reach of its territory.
fn settled_towers(world: &World, p: u8, sector: u16) -> Vec<((i32, i32), i32)> {
    TOWERS
        .iter()
        .flat_map(|&kind| world.building_list(p as i32, kind).into_iter().map(move |b| (kind, b)))
        .filter_map(|(kind, b)| super::sector::ensign(world, b).map(|flag| ((flag.x(), flag.y()), crate::territory::influence_info(kind as u16).1)))
        .filter(|&((x, y), _)| world.grid.checked_index(x, y).is_some_and(|n| world.tiling.sector_of(n) == sector && has_active_economy(world, p, world.tiling.eco_sector_of(n))))
        .collect()
}

/// The allies whose settlements border an own one on `sector` (the same landmass): a military
/// building of each are so close that their territories come within `NEIGHBOUR_DISTANCE`.
fn neighbour_allies(world: &World, p: u8, sector: u16) -> Vec<u8> {
    let team = world.alliances.team(p);
    let own = settled_towers(world, p, sector);
    (1..=8u8)
        .filter(|&q| q != p && team != 0 && world.alliances.team(q) == team && world.race_of(q) != 3)
        .filter(|&q| {
            settled_towers(world, q, sector)
                .iter()
                .any(|&((x, y), reach)| own.iter().any(|&((ox, oy), own_reach)| crate::spiral::grid_distance(x - ox, y - oy) <= reach + own_reach + NEIGHBOUR_DISTANCE))
        })
        .collect()
}

/// Whether the sector AI has fighting of its own: an attack under way, or enemy warriors at one
/// of its military buildings (goal cache 0, the enemy strength in the low 12 bits).
fn busy_fighting(world: &World, p: u8, s: u8) -> bool {
    use super::taskforce::{self as tfs, class};
    let attacking = tfs::list(world, p, s, class::SQUAD)
        .into_iter()
        .any(|t| matches!(tfs::kind_of_ref(world, t), super::attack::kind::ATTACKER | super::attack::kind::SUICIDE) && tfs::count(world, t) > 0);
    let threatened = super::sector::caches(world, p, s).is_some_and(|c| c[super::sector::cache::THREAT].entries().iter().any(|&(_, _, v)| v & 0xfff != 0));
    attacking || threatened
}

/// Coal and iron bars are reaching at least one of the player's smithies.
fn economy_can_spare_help(world: &World, p: u8) -> bool {
    let holds = |smithy: u16, good: u8| crate::pile::get(world, crate::buildings::pile_with_good(world, smithy, good)).is_some_and(|pile| pile.amount >= SMITHY_STOCK);
    [TOOLSMITH, WEAPONSMITH].iter().flat_map(|&kind| world.building_list(p as i32, kind)).any(|smithy| holds(smithy, COAL) && holds(smithy, IRON_BAR))
}

/// Sum of available items of `good` on offered piles in eco-sector `eco`.
fn offered_good(world: &World, eco: u16, good: u8) -> i32 {
    let Some(e) = world.economy.get(eco) else { return 0 };
    let mut id = e.good_offer.get(good as usize).copied().unwrap_or(0);
    let mut n = 0;
    while let Some(pile) = crate::pile::get(world, id) {
        n += pile.amount as i32;
        id = world.entities.by_index(id as u32).map_or(0, |ent| ent.next);
    }
    n
}

fn ready_toolsmith_in_eco(world: &World, p: u8, eco: u16) -> u16 {
    for b in world.building_list(p as i32, TOOLSMITH) {
        let Some(e) = world.entities.by_index(b as u32) else { continue };
        if e.flags & crate::entity::flag::READY != 0 && crate::buildings::storage::eco_of_building(world, b) == eco {
            return b;
        }
    }
    0
}

/// Carriers which can become gardeners in eco-sector `eco`. Diggers, builders and a comfortable
/// stock of carriers come first.
fn carriers_to_spare(world: &World, eco: u16) -> i32 {
    world.economy.get(eco).map_or(0, |e| {
        if e.worker_delta.iter().any(|&d| d > 0) {
            0
        } else {
            i32::from(e.settlers[1]) - i32::from(e.carriers_with_job_order) - i32::from(e.min_carrier) - FREE_CARRIER_RESERVE
        }
    })
}

/// The player's gardeners on the walking sector `sector`. Only those can work for its sector AI;
/// the ones on other landmasses cannot walk there.
fn gardeners_on_sector(world: &World, p: u8, sector: u16) -> i32 {
    crate::settler_lists::iter(world, p, GARDENER)
        .filter_map(|id| world.entities.by_index(id as u32))
        .filter(|e| super::sector::sector_at(world, e.x(), e.y()) == sector)
        .count() as i32
}

/// Wishes for all the gardeners missing from `target` on `sector` at once, as far as carriers are
/// spare, and orders their shovels. The wish waits until shovels and carriers are there.
fn ensure_gardeners_and_tools(world: &mut World, p: u8, eco: u16, sector: u16, target: i32) {
    if eco == 0 || world.economy.owner(eco) != p {
        return;
    }
    let Some(spec_idx) = crate::eco::SPECIALISTS.iter().position(|&k| k == GARDENER) else { return };
    let existing = gardeners_on_sector(world, p, sector);
    // Gardeners still to be made; those already wished for are still waiting for their shovels.
    let wanted = (target - existing).min(carriers_to_spare(world, eco));
    let Some(e) = world.economy.get(eco) else { return };
    if wanted <= 0 {
        return;
    }
    let pending = i32::from(e.specialist_wish[spec_idx]).max(0);
    let tool = world.rules.settler_tool(world.race_of(p), GARDENER);
    if tool != 0 {
        let offered = offered_good(world, eco, tool);
        let ordered = world.economy.get(eco).and_then(|e| e.tools.iter().position(|&g| g == tool).map(|i| i32::from(e.tool_orders[i]))).unwrap_or(0);
        let need_tools = (wanted - offered - ordered).min(MAX_SHOVEL_ORDER);
        // Shovels only from an idle toolsmith, so that no other tool has to wait.
        let smith_busy = world.economy.get(eco).is_some_and(|e| e.tool_orders.iter().any(|&n| n != 0));
        if need_tools > 0 && !smith_busy {
            let smith = ready_toolsmith_in_eco(world, p, eco);
            if smith != 0 {
                super::send(world, 5033, p, ((smith as u32) << 16) | tool as u32, need_tools as u32);
            }
        }
    }
    if wanted > pending {
        super::send(world, 5039, p, ((eco as u32) << 16) | GARDENER as u32, (wanted - pending) as u32);
    }
}

/// Soldiers the defence force could have: those it has, the free slots and the guarding squads' surplus.
fn available_escort(world: &World, p: u8, s: u8) -> i32 {
    use super::player::TfRef;
    use super::taskforce::{self as tfs, class};
    let mut n = tfs::count(world, TfRef::Force(p, s, super::sector::force::DARK_DEFENCE));
    n += (2u8..=5).map(|wt| tfs::count(world, TfRef::Slot(p, s, wt))).sum::<i32>();
    for t in tfs::list(world, p, s, class::SQUAD) {
        if tfs::kind_of_ref(world, t) == super::attack::kind::SQUAD {
            n += (tfs::count(world, t) - MIN_SQUAD_KEEP).max(0);
        }
    }
    n
}

/// The task forces of `kind` of the sector AI.
fn squads_of_kind(world: &World, p: u8, s: u8, kind: i32) -> Vec<super::player::TfRef> {
    use super::taskforce::{self as tfs, class};
    tfs::list(world, p, s, class::SQUAD).into_iter().filter(|&t| tfs::kind_of_ref(world, t) == kind).collect()
}

/// The soldiers who fight off the Dark Tribe.
fn defenders(world: &World, p: u8, s: u8) -> Vec<u16> {
    squads_of_kind(world, p, s, super::attack::kind::DEFENDER).into_iter().flat_map(|t| super::taskforce::members(world, t)).collect()
}

/// Turns whole guard squads into defenders, the one nearest to `target` first, until there are
/// `desired` of them or no guard squad is left.
fn muster_squads(world: &mut World, p: u8, s: u8, target: (i32, i32), desired: i32) {
    use super::taskforce as tfs;
    let mut have = defenders(world, p, s).len() as i32;
    if have >= desired {
        return;
    }
    // A squad's distance is that of its first member; equal ones keep their list order, so that
    // all computers of a network game pick the same squad.
    let mut squads: Vec<_> = squads_of_kind(world, p, s, super::attack::kind::SQUAD)
        .into_iter()
        .filter_map(|t| {
            let e = world.entities.by_index(u32::from(*tfs::members(world, t).first()?))?;
            Some((crate::spiral::grid_distance(e.x() - target.0, e.y() - target.1), t))
        })
        .collect();
    squads.sort_by_key(|&(distance, _)| distance);
    for (_, squad) in squads {
        if have >= desired {
            return;
        }
        // Without an order the squad no longer walks back to its building.
        tfs::order(world, squad, 0, 0, 0);
        super::sector::set_kind(world, squad, super::attack::kind::DEFENDER);
        have += tfs::count(world, squad);
    }
}

/// Makes defenders of free soldiers when there are not enough guard squads.
fn muster_free_soldiers(world: &mut World, p: u8, s: u8, desired: i32) {
    use super::player::TfRef;
    use super::taskforce as tfs;
    let mut missing = desired - defenders(world, p, s).len() as i32;
    let free: Vec<u16> = [2u8, 3, 4, 5].iter().flat_map(|&wt| tfs::members(world, TfRef::Slot(p, s, wt))).take(missing.max(0) as usize).collect();
    if free.is_empty() {
        return;
    }
    let Some(squad) = tfs::create(world, p, s, super::attack::kind::DEFENDER) else { return };
    for m in free {
        super::player::add_to(world, m, squad);
        missing -= 1;
        if missing <= 0 {
            break;
        }
    }
}

/// After the fight the defenders guard a military building again: the one nearest to each squad.
/// The squad agent spreads them over the other buildings from there.
fn release_defenders(world: &mut World, p: u8, s: u8) {
    use super::taskforce as tfs;
    for squad in squads_of_kind(world, p, s, super::attack::kind::DEFENDER) {
        let building = tfs::first_pos(world, squad).map_or(0, |at| super::attack::nearest_enemy_building(world, at.x(), at.y(), RETURN_SEARCH_RADIUS, crate::alliances::player_bit(p)).0);
        super::sector::set_kind(world, squad, super::attack::kind::SQUAD);
        // Without a building the squad agent breaks the squad up.
        if building > 0 {
            tfs::order(world, squad, 2, building.into(), 0);
        }
    }
}

/// The player's military buildings on the sector, each with the range of its sight.
fn tower_watch(world: &World, p: u8, sector: u16) -> Vec<(i32, i32, i32)> {
    TOWERS
        .iter()
        .flat_map(|&kind| world.building_list(p as i32, kind))
        .filter_map(|b| {
            let e = world.entities.by_index(u32::from(b)).filter(|e| e.flags & crate::entity::flag::DIED == 0)?;
            let flag = super::sector::ensign(world, b).filter(|f| super::sector::sector_at(world, f.x(), f.y()) == sector)?;
            Some((flag.x(), flag.y(), tower_sight(e.kind)))
        })
        .collect()
}

/// Fights off Dark Tribe units which attack the player, or else an ally: shamans first, with
/// whole guard squads. An attack is seen from the military buildings and on settlement land;
/// gardeners have no part in it. Runs with the intruder combat agent.
pub(crate) fn defend_against_attack(world: &mut World, p: u8, s: u8) {
    // Without a Dark Tribe unit on the map there is nothing to look for.
    let any_unit = (1..=8u8)
        .filter(|&q| world.race_of(q) == 3 && world.alliances.hostile(p, q))
        .any(|q| DARK_UNITS.iter().any(|&kind| crate::settler_lists::iter(world, q, kind).next().is_some()));
    if !any_unit {
        release_defenders(world, p, s);
        return;
    }
    let sector = super::sector::sector_of(world, p, s);
    let zones = dark_danger_zones(world, p);
    let fighting = !defenders(world, p, s).is_empty();
    let attack_on = |world: &World, land: u8| dark_threats(world, p, s, land, sector, &DARK_UNITS, &tower_watch(world, land, sector), true, &zones);
    let mut threats = if world.ai.vars.is_on(p, switch::DEFEND_AGAINST_DARK_TRIBE) { attack_on(world, p) } else { Vec::new() };
    // An ally attacked by shamans is helped when the own land is in no need. Help is started only
    // with coal and iron in stock and soldiers to spare; once under way it goes on as long as
    // the fight lasts.
    if threats.is_empty()
        && world.ai.vars.is_on(p, switch::HELP_ALLIES_AGAINST_DARK_TRIBE)
        && (fighting || (!busy_fighting(world, p, s) && economy_can_spare_help(world, p)))
        && let Some(enemies) = neighbour_allies(world, p, sector)
            .into_iter()
            .map(|ally| attack_on(world, ally))
            .find(|enemies| enemies.iter().any(|t| t.kind == SHAMAN))
        && (fighting || available_escort(world, p, s) - HELP_SPARE_SOLDIERS >= (2 * enemies.len() as i32).max(MIN_STRIKE_FORCE))
    {
        threats = enemies;
    }
    let shamans: Vec<_> = threats.iter().filter(|t| t.kind == SHAMAN).map(|t| t.at).collect();
    let targets = if shamans.is_empty() { positions(&threats) } else { shamans };
    let Some(target) = nearest_target(&targets, super::sector::anchor(world, p, s)) else {
        release_defenders(world, p, s);
        return;
    };
    // More squads follow a fight under way only when half of the fighters are lost, so that one
    // loss does not strip the next tower.
    let wanted = (2 * threats.len() as i32).max(MIN_STRIKE_FORCE);
    let needed = if fighting { wanted / 2 } else { wanted };
    muster_squads(world, p, s, target, needed);
    muster_free_soldiers(world, p, s, needed);
    let force = defenders(world, p, s);
    let anchor = super::sector::anchor(world, p, s);
    strike(world, &force, &targets, anchor);
}

/// The position among `targets` nearest to `from`, the first of equals.
fn nearest_target(targets: &[(i32, i32)], from: (i32, i32)) -> Option<(i32, i32)> {
    targets.iter().copied().min_by_key(|&(x, y)| crate::spiral::grid_distance(x - from.0, y - from.1))
}

/// Drop reservoir members that are no longer gardeners (turned back into carriers).
fn prune_gardeners(world: &mut World, p: u8, s: u8) {
    let reservoir = super::player::TfRef::Force(p, s, super::sector::force::GARDENERS);
    for m in super::taskforce::members(world, reservoir) {
        if world.entities.by_index(m as u32).is_some_and(|e| e.kind == GARDENER) {
            continue;
        }
        if let Some(t) = super::player::tf_mut(world, reservoir) {
            t.remove_member(m);
        }
        world.ai.infos.remove(&m);
    }
}

/// The node a gardener has reserved as its next work.
fn gardener_spot(world: &World, id: u16) -> Option<(i32, i32)> {
    crate::jobs::core::job(world, id).map(|j| j.gardener.spot).filter(|&(x, y)| x > 0 && y > 0)
}

/// Top up the reservoir `Force(p, s, DARK_DEFENCE)` to at least `desired` soldiers, drawing from
/// free slots first and then surplus from guarding squads (`kind::SQUAD`, keeping at least
/// `MIN_SQUAD_KEEP` in each).
fn fill_dark_defence(world: &mut World, p: u8, s: u8, desired: i32) {
    use super::player::TfRef;
    use super::taskforce::{self as tfs, class};
    let escort = TfRef::Force(p, s, super::sector::force::DARK_DEFENCE);
    let mut have = tfs::count(world, escort);
    if have >= desired {
        return;
    }
    for wt in [2u8, 3, 4, 5] {
        if have >= desired {
            return;
        }
        let slot = TfRef::Slot(p, s, wt);
        for m in tfs::members(world, slot) {
            if have >= desired {
                return;
            }
            super::player::add_to(world, m, escort);
            have += 1;
        }
    }
    for t in tfs::list(world, p, s, class::SQUAD) {
        if have >= desired {
            return;
        }
        if tfs::kind_of_ref(world, t) != super::attack::kind::SQUAD {
            continue;
        }
        let mut cnt = tfs::count(world, t);
        if cnt <= MIN_SQUAD_KEEP {
            continue;
        }
        for m in tfs::members(world, t) {
            if have >= desired || cnt <= MIN_SQUAD_KEEP {
                break;
            }
            let wt = world.entities.by_index(m as u32).map_or(0, |e| e.flags & 0xf);
            if (2..=5).contains(&wt) {
                super::player::add_to(world, m, escort);
                have += 1;
                cnt -= 1;
            }
        }
    }
}

fn return_defence_to_slots(world: &mut World, p: u8, s: u8) {
    let escort = super::player::TfRef::Force(p, s, super::sector::force::DARK_DEFENCE);
    // Those still away (helping an ally, or out with the gardeners) walk home.
    let (ax, ay) = super::sector::anchor(world, p, s);
    let home = world.grid.checked_index(ax, ay).map_or(0, |n| world.tiling.eco_sector_of(n));
    for m in super::taskforce::members(world, escort) {
        let away = world.entities.by_index(m as u32).is_some_and(|e| world.grid.checked_index(e.x(), e.y()).map_or(0, |n| world.tiling.eco_sector_of(n)) != home);
        if away {
            super::taskforce::move_entity(world, m, ax, ay, false);
        }
    }
    super::squads::back_to_slots(world, p, s, escort);
}

/// A Dark Tribe unit which is a threat.
#[derive(Clone, Copy)]
struct Threat {
    /// Its settler type.
    kind: u16,
    /// Its position.
    at: (i32, i32),
}

/// The positions of `threats`.
fn positions(threats: &[Threat]) -> Vec<(i32, i32)> {
    threats.iter().map(|t| t.at).collect()
}

/// Hostile Dark Tribe units of `kinds` on the sector within the range of one of the `watch`
/// places `(x, y, range)` or, with `with_land`, on or near the defended land of `land`
/// (`defended_land`). Those still inside their temple's aura are left alone.
#[allow(clippy::too_many_arguments)]
fn dark_threats(world: &World, p: u8, s: u8, land: u8, sector: u16, kinds: &[u16], watch: &[(i32, i32, i32)], with_land: bool, zones: &[(i32, i32, i32)]) -> Vec<Threat> {
    // Looked up only when there is a unit at all.
    let held = std::cell::OnceCell::new();
    let mut threats = Vec::new();
    for q in 1..=8u8 {
        if !world.alliances.hostile(p, q) || world.race_of(q) != 3 {
            continue;
        }
        for &kind in kinds {
            for id in crate::settler_lists::iter(world, q, kind) {
                let Some(e) = world.entities.by_index(id as u32) else { continue };
                let (x, y) = (e.x(), e.y());
                if e.flags & crate::entity::flag::ALIVE_MASK == 0 || e.flags & crate::entity::flag::ON_BOARD != 0 || super::sector::sector_at(world, x, y) != sector {
                    continue;
                }
                let on_land = || super::squads::near_own_land(world, land, x, y) >= 0 && defended_land(world, land, x, y, held.get_or_init(|| soldier_ecos(world, p, s)));
                let close = watch.iter().any(|&(wx, wy, range)| crate::spiral::grid_distance(x - wx, y - wy) <= range) || (with_land && on_land());
                if close && !in_dark_aura(zones, x, y) {
                    threats.push(Threat { kind, at: (x, y) });
                }
            }
        }
    }
    threats
}

/// Sends the soldiers of `force` after the threat nearest to `rally`, as one body: the soldiers
/// first close up on the foremost one, and too small a force waits at `rally` for more.
fn strike(world: &mut World, force: &[u16], threats: &[(i32, i32)], (ax, ay): (i32, i32)) {
    let distance = |a: (i32, i32), b: (i32, i32)| crate::spiral::grid_distance(a.0 - b.0, a.1 - b.1);
    let Some(target) = nearest_target(threats, (ax, ay)) else { return };
    let force: Vec<(u16, (i32, i32))> = force.iter().filter_map(|&m| world.entities.by_index(m as u32).map(|e| (m, (e.x(), e.y())))).collect();
    let Some(&(_, front)) = force.iter().min_by_key(|&&(_, at)| distance(at, target)) else { return };
    let engaged = distance(front, target) <= ENGAGE_RADIUS;
    let gathered = force.iter().filter(|&&(_, at)| distance(at, front) <= GATHER_RADIUS).count();
    let goal = if engaged {
        target
    } else if force.len() < MIN_ATTACK_FORCE {
        (ax, ay)
    } else if gathered * 3 < force.len() * 2 {
        front
    } else {
        target
    };
    for (m, _) in force {
        super::taskforce::move_entity(world, m, goal.0, goal.1, true);
    }
}

fn load_gardener_extra(world: &World, p: u8, s: u8) -> [i32; EXTRA_LEN] {
    let r = super::sched::AgentRef::Sector(s, super::sector::agent::GARDENERS);
    let mut out = [0i32; EXTRA_LEN];
    if let Some(a) = world.ai.players.get(p as usize).and_then(|a| a.as_ref()).and_then(|a| super::sched::Agents::get(&a.body, r)) {
        for (dst, &src) in out.iter_mut().zip(&a.extra) {
            *dst = src;
        }
    }
    out
}

fn store_gardener_extra(world: &mut World, p: u8, s: u8, data: [i32; EXTRA_LEN]) {
    let r = super::sched::AgentRef::Sector(s, super::sector::agent::GARDENERS);
    if let Some(a) = world.ai.players.get_mut(p as usize).and_then(|a| a.as_mut()).and_then(|a| super::sched::Agents::agent(&mut a.body, r)) {
        // The garrison pairs after the fixed part stay.
        let fixed = a.extra.len().min(EXTRA_LEN);
        a.extra.splice(..fixed, data);
    }
}

/// The tick of the last garrison round and the `(building, earlier bow wish)` pairs, stored
/// after the fixed part of `agent.extra`.
fn load_garrisons(world: &World, p: u8, s: u8) -> (Option<u32>, Vec<(u16, u8)>) {
    let r = super::sched::AgentRef::Sector(s, super::sector::agent::GARDENERS);
    let agent = world.ai.players.get(p as usize).and_then(|a| a.as_ref()).and_then(|a| super::sched::Agents::get(&a.body, r));
    let tail = agent.and_then(|a| a.extra.get(EXTRA_LEN..)).unwrap_or(&[]);
    let Some((&last, pairs)) = tail.split_first() else { return (None, Vec::new()) };
    (Some(last as u32), pairs.as_chunks::<2>().0.iter().map(|c| (c[0] as u16, c[1] as u8)).collect())
}

fn store_garrisons(world: &mut World, p: u8, s: u8, last: u32, garrisons: &[(u16, u8)]) {
    let r = super::sched::AgentRef::Sector(s, super::sector::agent::GARDENERS);
    if let Some(a) = world.ai.players.get_mut(p as usize).and_then(|a| a.as_mut()).and_then(|a| super::sched::Agents::agent(&mut a.body, r)) {
        a.extra.resize(EXTRA_LEN, 0);
        a.extra.push(last as i32);
        a.extra.extend(garrisons.iter().flat_map(|&(building, wish)| [i32::from(building), i32::from(wish)]));
    }
}

/// How far a manned military building (small tower, large tower, castle) lifts the fog of war.
fn tower_sight(kind: u16) -> i32 {
    use crate::fog::{CASTLE_SIGHT, LARGE_TOWER_SIGHT, SMALL_TOWER_SIGHT};
    i32::from(match kind {
        46 => SMALL_TOWER_SIGHT,
        47 => LARGE_TOWER_SIGHT,
        _ => CASTLE_SIGHT,
    })
}

/// Whether at least one enemy warrior is within `radius` of `(x, y)`. Unlike
/// `warmap::enemy_warriors_near`, which passes over weak groups, a single one counts.
fn enemy_warrior_in_sight(world: &World, p: u8, x: i32, y: i32, radius: i32) -> bool {
    crate::warmap::cells_within(world, x, y, radius).into_iter().any(|(cx, cy)| {
        world.warmap.cell(cx as usize, cy as usize, 0).filter_map(|id| world.entities.by_index(u32::from(id))).any(|e| {
            world.alliances.hostile(p, e.owner) && (2..=5).contains(&e.warrior_type()) && crate::spiral::grid_distance(e.x() - x, e.y() - y) <= radius
        })
    })
}

/// The 16×16 cells with dark land, when a hostile Dark Tribe player is there to use it and the
/// player may defend itself against it.
fn hostile_dark_cells(world: &World, p: u8) -> Vec<(i32, i32)> {
    if !world.ai.vars.is_on(p, switch::DEFEND_AGAINST_DARK_TRIBE) || !(1..=8u8).any(|q| world.alliances.hostile(p, q) && world.race_of(q) == 3) {
        return Vec::new();
    }
    let side = (world.grid.size() >> 4) as i32;
    (0..side).flat_map(|cy| (0..side).map(move |cx| (cx, cy))).filter(|&(cx, cy)| world.animals.cells.get(cx, cy).dark() > 0).collect()
}

/// Whether a node of dark land is within `radius` of `(x, y)`. `cells` are the 16×16 cells which
/// have dark land at all; only a cell which the radius cuts in part is searched node by node.
fn dark_land_within(world: &World, cells: &[(i32, i32)], x: i32, y: i32, radius: i32) -> bool {
    let distance = |nx: i32, ny: i32| crate::spiral::grid_distance(x - nx, y - ny);
    cells.iter().any(|&(cx, cy)| {
        let (left, top) = (cx * 16, cy * 16);
        let (right, bottom) = (left + 15, top + 15);
        if distance(x.clamp(left, right), y.clamp(top, bottom)) > radius {
            return false;
        }
        // The distance is largest in a corner: with all four inside, the whole cell is.
        [(left, top), (right, top), (left, bottom), (right, bottom)].iter().all(|&(nx, ny)| distance(nx, ny) <= radius)
            || (top..=bottom).any(|ny| {
                (left..=right).any(|nx| distance(nx, ny) <= radius && world.grid.checked_index(nx, ny).is_some_and(|n| world.layers.flags[n] & crate::grid::flag::GRADIENT_40 != 0))
            })
    })
}

/// How far from a military building of `kind` player `p` looks for reasons to fill it.
fn garrison_reach(world: &World, p: u8, kind: u16) -> i32 {
    let level = world.ai.vars.records.get(p as usize).map_or(0, |r| r.level);
    let percent = if level <= 1 { EASY_GARRISON_REACH_PERCENT } else { HARD_GARRISON_REACH_PERCENT };
    tower_sight(kind) * percent / 100
}

/// A manned military building, as the reasons for a full garrison see it.
#[derive(Clone, Copy)]
struct Garrison {
    /// The position of its flag.
    x: i32,
    y: i32,
    /// `garrison_reach` of the building.
    reach: i32,
}

/// Keeps the bowman places of the military buildings full as long as there is a reason for it.
/// Further reasons (a hostile border, say) belong here, so that one reason does not empty a
/// building which another one still needs. Today the only reason is dark land within reach.
fn garrison_bowmen(world: &mut World, p: u8, s: u8, now: u32) {
    fill_garrisons(world, p, s, now, |world| {
        let cells = hostile_dark_cells(world, p);
        move |world: &World, at: Garrison| dark_land_within(world, &cells, at.x, at.y, at.reach)
    });
}

/// Fills the bowman places of the wanted manned towers and castles, as far as there are free
/// bowmen above `BOWMEN_RESERVE`. In a building which is not wanted any more the earlier wish
/// comes back and the extra bowmen leave, unless enemy warriors are within its sight. The
/// buildings call and release the soldiers themselves. Both happen at most once per
/// `REVIEW_PERIOD`; `reasons` is only asked then, and returns the test for one building.
fn fill_garrisons<W>(world: &mut World, p: u8, s: u8, now: u32, reasons: impl FnOnce(&World) -> W)
where
    W: Fn(&World, Garrison) -> bool,
{
    use crate::buildings::military;
    let (last, mut garrisons) = load_garrisons(world, p, s);
    if last.is_some_and(|last| now.wrapping_sub(last) < REVIEW_PERIOD) {
        return;
    }
    let wants = reasons(world);
    let wanted = |world: &World, building: u16, x: i32, y: i32| {
        let kind = world.entities.by_index(u32::from(building)).map_or(0, |e| e.kind);
        wants(world, Garrison { x, y, reach: garrison_reach(world, p, kind) })
    };
    let sector = super::sector::sector_of(world, p, s);
    let all: Vec<u16> = TOWERS.iter().flat_map(|&kind| world.building_list(p as i32, kind)).collect();
    // First the release: drop the buildings which are gone and give back the earlier wish of
    // those not wanted any more. Their surplus bowmen can fill other towers in the same round.
    let mut released = 0;
    garrisons.retain(|&(building, earlier)| {
        let Some(flag) = super::sector::ensign(world, building).filter(|_| all.contains(&building)) else { return false };
        if wanted(world, building, flag.x(), flag.y()) {
            return true;
        }
        // No bowmen leave a building which sees enemy warriors.
        let kind = world.entities.by_index(u32::from(building)).map_or(0, |e| e.kind);
        if enemy_warrior_in_sight(world, p, flag.x(), flag.y(), tower_sight(kind)) {
            return true;
        }
        if let Some(state) = military::state(world, building) {
            // A building keeps at least one soldier.
            let least = u8::from(state.sword_wish == 0);
            let wish = earlier.max(least).min(state.bow_wish);
            released += (i32::from(state.bow_in) + i32::from(state.bow_coming) - i32::from(wish)).max(0);
            military::set_bow_wish(world, building, wish);
        }
        false
    });

    let free = BOWMEN
        .iter()
        .flat_map(|&kind| crate::settler_lists::iter(world, p, kind))
        .filter(|&b| world.entities.by_index(u32::from(b)).is_some_and(|e| e.flags & crate::entity::flag::SELECTABLE != 0 && super::sector::sector_at(world, e.x(), e.y()) == sector))
        .count() as i32;
    // Bowmen wished for and not yet on their way are spoken for.
    let waiting: i32 = all
        .iter()
        .filter_map(|&b| military::state(world, b))
        .map(|state| (i32::from(state.bow_wish) - i32::from(state.bow_in) - i32::from(state.bow_coming)).max(0))
        .sum();
    let mut spare = free + released - waiting - BOWMEN_RESERVE;
    for &building in &all {
        if spare <= 0 {
            break;
        }
        let Some(flag) = super::sector::ensign(world, building) else { continue };
        if super::sector::sector_at(world, flag.x(), flag.y()) != sector || !wanted(world, building, flag.x(), flag.y()) {
            continue;
        }
        let Some(state) = military::state(world, building) else { continue };
        // An empty building first gets its ordinary guard.
        if state.sword_in == 0 && state.bow_in == 0 {
            continue;
        }
        let wish = state.bow_wish;
        let added = i32::from(military::bow_slots(world, building).saturating_sub(wish)).min(spare);
        if added <= 0 {
            continue;
        }
        military::set_bow_wish(world, building, wish + added as u8);
        spare -= added;
        if !garrisons.iter().any(|&(b, _)| b == building) {
            garrisons.push((building, wish));
        }
    }
    store_garrisons(world, p, s, now, &garrisons);
}

/// `CAIAgentGardeners::Execute(now)` (slot 4, period 100; stub `return 0` in the release exe).
/// An addition: the computer player defends itself against the Dark Tribe and clears dark land
/// on the own territory of its settlements, outside the Dark Temple / Fortress auras.
/// * Without a Dark Tribe player and dark land it sleeps `IDLE_NO_DARK_DELAY` ticks at cost 1
///   (event 0x1d, a node turned dark, wakes it).
/// * Attacks are fought off by the soldiers alone (`defend_against_attack`, with the intruder
///   combat agent); meanwhile no gardeners are recruited.
/// * A group with Dark Tribe units near its gardeners or its target hides at the nearest tower
///   (walk-only order) until it has been calm for `CALM_PERIOD`, while its guards fight. The other
///   groups go on working.
/// * Every `REVIEW_PERIOD` a review: gardeners (5039, all which the settlement can spare, at
///   most 30) and their shovels (5033) are ordered, by the number of dark 16×16 cells, and
///   groups without a target get one, spread apart and nearest to the towers.
/// * Every `TARGET_CHECK_PERIOD` a group which has cleared its target takes the nearest dark
///   land around it, or else the next one of the whole land.
/// * Reservoir 0 holds two soldiers for each gardener; gardeners without them wait at home.
///   More than 10 active gardeners work in two or three groups.
/// * With no dark land and no fighting of its own, it helps an ally whose territory borders its
///   own on the same landmass: by clearing its dark land. (An ally attacked by shamans is helped
///   by the soldiers, whether or not there is dark land.) A strong player with several groups lends one to such an
///   ally while clearing its own land.
/// * Manned towers and castles with dark land within reach are filled with bowmen
///   (`garrison_bowmen`).
/// * With nothing left to clear the gardeners walk home under escort and, after
///   `CLEAN_REVIEWS_BEFORE_DISMISS` reviews, become carriers again (5039 with a negative amount).
// TODO: Coordinate with eco/military AI to place towers near the Dark Tribe frontier when dark
// land encroaches on own territory.
pub fn gardeners(world: &mut World, p: u8, s: u8, now: u32) -> u32 {
    use super::player::TfRef;
    use super::taskforce as tfs;
    // While the soldiers fight off an attack no gardeners are recruited.
    let attacked = !defenders(world, p, s).is_empty();
    let mut extra = load_gardener_extra(world, p, s);
    let r_gar = TfRef::Force(p, s, super::sector::force::GARDENERS);
    let r_esc = TfRef::Force(p, s, super::sector::force::DARK_DEFENCE);
    prune_gardeners(world, p, s);
    if extra[EXTRA_ASLEEP] != -1 {
        garrison_bowmen(world, p, s, now);
    }
    let campaign = tfs::count(world, r_gar) > 0;
    // Maps without Dark Tribe and dark land: look once, then sleep.
    if !campaign {
        if extra[EXTRA_ASLEEP] == -1 {
            return (IDLE_NO_DARK_DELAY << 12) | 1;
        }
        // Awake as long as towers are filled, so that they get their earlier wish back.
        if !has_dark_content(world) && load_garrisons(world, p, s).1.is_empty() {
            return_defence_to_slots(world, p, s);
            extra = [0; EXTRA_LEN];
            extra[EXTRA_ASLEEP] = -1;
            store_gardener_extra(world, p, s, extra);
            return (IDLE_NO_DARK_DELAY << 12) | 1;
        }
    }
    extra[0] = 0;
    let sector = super::sector::sector_of(world, p, s);
    let (ax, ay) = super::sector::anchor(world, p, s);
    let anchor_eco = world.grid.checked_index(ax, ay).map_or(0, |n| world.tiling.eco_sector_of(n));
    let owns_eco = anchor_eco != 0 && world.economy.owner(anchor_eco) == p;
    let zones = dark_danger_zones(world, p);
    let wish = crate::eco::SPECIALISTS.iter().position(|&k| k == GARDENER).and_then(|i| world.economy.get(anchor_eco).map(|e| i32::from(e.specialist_wish[i]))).unwrap_or(0);
    let wish_target = ((anchor_eco as u32) << 16) | GARDENER as u32;
    let at_home = |world: &World, x: i32, y: i32| world.grid.checked_index(x, y).is_some_and(|n| world.tiling.eco_sector_of(n) == anchor_eco);
    // Map scripts may forbid the defence; gardeners which already work then walk home and are
    // dismissed, as when nothing is left to clear.
    let defends = world.ai.vars.is_on(p, switch::DEFEND_AGAINST_DARK_TRIBE);
    let helps = world.ai.vars.is_on(p, switch::HELP_ALLIES_AGAINST_DARK_TRIBE);

    // Enemy units first. Only the groups they come close to hide; the others go on working.
    let gar_members = tfs::members(world, r_gar);
    let escort_of_all = 2 * (gar_members.len() as i32).min(MAX_GARDENERS);
    fill_dark_defence(world, p, s, escort_of_all);
    let active = active_gardeners(gar_members.len(), tfs::count(world, r_esc));
    let groups = GardenerGroups::new(active, extra[EXTRA_SHARE] != 0);
    let position = |world: &World, m: u16| world.entities.by_index(u32::from(m)).map(|e| (e.x(), e.y()));
    // The places a group looks out from: its gardeners and its target. Gardeners without guards
    // belong to no group.
    let mut lookouts: Vec<(Option<usize>, (i32, i32))> = gar_members.iter().enumerate().filter_map(|(i, &m)| position(world, m).map(|at| ((i < active).then(|| groups.of(i)), at))).collect();
    if active > 0 {
        lookouts.extend((0..groups.count).map(|g| (Some(g), (extra[EXTRA_GROUPS + g * 3], extra[EXTRA_GROUPS + g * 3 + 1]))).filter(|&(_, (x, _))| x > 0));
    }
    let watch: Vec<(i32, i32, i32)> = lookouts.iter().map(|&(_, (x, y))| (x, y, GARDENER_THREAT_RADIUS)).collect();
    let threats = if defends && !watch.is_empty() { positions(&dark_threats(world, p, s, p, sector, &DARK_UNITS, &watch, false, &zones)) } else { Vec::new() };
    let near = |at: (i32, i32)| threats.iter().any(|&(x, y)| crate::spiral::grid_distance(at.0 - x, at.1 - y) <= GARDENER_THREAT_RADIUS);
    let mut alarmed = [false; MAX_GARDENER_GROUPS];
    for &(group, at) in &lookouts {
        if let Some(g) = group {
            alarmed[g] |= near(at);
        }
    }
    let mut hiding = [false; MAX_GARDENER_GROUPS];
    let mut back = [false; MAX_GARDENER_GROUPS];
    for g in 0..groups.count {
        let since = &mut extra[EXTRA_GROUPS + g * 3 + 2];
        if alarmed[g] {
            *since = -(now.max(1) as i32);
        } else if *since < 0 && now.wrapping_sub(since.unsigned_abs()) >= CALM_PERIOD {
            *since = now as i32;
            back[g] = true;
        }
        hiding[g] = *since < 0;
    }
    // Who retreats: the hiding groups, and unguarded gardeners with an enemy near.
    let retreating: Vec<u16> = gar_members
        .iter()
        .enumerate()
        .filter(|&(i, &m)| if i < active { hiding[groups.of(i)] } else { position(world, m).is_some_and(near) })
        .map(|(_, &m)| m)
        .collect();
    let mut escort_needed = escort_of_all;
    let mut fighters = Vec::new();
    if !threats.is_empty() {
        let (ax, ay) = super::sector::anchor(world, p, s);
        let mut rally = (ax, ay);
        let refuges = refuges(world, p, sector, &threats);
        // A walk-only order, however close to a tower, unless the gardener already follows one to
        // a safe tower or to the best there is.
        for (k, &m) in retreating.iter().enumerate() {
            let Some(from) = position(world, m) else { continue };
            let (x, y) = refuge(world, p, s, from, &refuges);
            if k == 0 {
                rally = (x, y);
            }
            let safe = refuges.iter().any(|&((tx, ty), threatened)| !threatened && crate::jobs::gardener::walks_only_to(world, m, tx, ty));
            if !safe && !crate::jobs::gardener::walks_only_to(world, m, x, y) {
                super::taskforce::move_entity(world, m, x, y, false);
            }
        }
        // The guards of the alarmed groups fight, and the soldiers beyond two for each gardener.
        escort_needed = escort_needed.max((2 * threats.len() as i32).max(MIN_STRIKE_FORCE));
        fill_dark_defence(world, p, s, escort_needed);
        fighters = tfs::members(world, r_esc)
            .into_iter()
            .enumerate()
            .filter(|&(i, _)| i >= 2 * active || alarmed[groups.of(i % active)])
            .map(|(_, m)| m)
            .collect();
        strike(world, &fighters, &threats, rally);
    }
    // While anyone hides the agent looks often, and no gardeners are recruited.
    let hides = !retreating.is_empty() || hiding.contains(&true);
    let pace = if hides { THREAT_CHECK_DELAY << 12 } else { 0 };
    let no_recruiting = attacked || hides;

    let was_helping = extra[EXTRA_HELPING] != 0;
    let may_help = helps && !no_recruiting && !busy_fighting(world, p, s) && (was_helping || economy_can_spare_help(world, p));
    let spare_soldiers = available_escort(world, p, s) - if was_helping { 0 } else { HELP_SPARE_SOLDIERS };

    // The review, which also recruits, waits until the attack is over.
    let review = !no_recruiting && (extra[EXTRA_REVIEW_TICK] == 0 || now.wrapping_sub(extra[EXTRA_REVIEW_TICK] as u32) >= REVIEW_PERIOD);
    let has_targets = (0..MAX_GARDENER_GROUPS).any(|g| extra[EXTRA_GROUPS + g * 3] > 0);
    if owns_eco && wish > 0 && (no_recruiting || carriers_to_spare(world, anchor_eco) <= 0) {
        super::send(world, 5039, p, wish_target, 0);
    }

    // The review: whose land is cleared, and how many gardeners it needs.
    let mut review_targets = Vec::new();
    if review {
        extra[EXTRA_REVIEW_TICK] = now as i32;
        let own = if defends { dark_targets(world, p, sector, &bases(world, p, s), &zones) } else { Vec::new() };
        let gardener_count = tfs::count(world, r_gar);
        let (mut land, mut share) = (0, 0);
        let mut targets = own;
        let ally_with_dark_land = |world: &World| neighbour_allies(world, p, sector).into_iter().map(|q| (q, dark_targets(world, q, sector, &land_bases(world, p, s, q), &zones))).find(|(_, t)| !t.is_empty());
        if targets.is_empty() {
            let equipped = was_helping || crate::eco::number_of_settlers(world, p, GARDENER) > 0 || offered_good(world, anchor_eco, world.rules.settler_tool(world.race_of(p), GARDENER)) >= HELP_SPARE_SHOVELS;
            if may_help && equipped && spare_soldiers >= MIN_STRIKE_FORCE
                && let Some((ally, found)) = ally_with_dark_land(world)
            {
                (land, targets) = (ally, found);
            }
        } else if may_help && gardener_group_count(gardener_count as usize) > 1 && available_escort(world, p, s) >= 2 * gardener_count + HELP_SPARE_SOLDIERS {
            share = ally_with_dark_land(world).map_or(0, |(ally, _)| ally);
        }
        // Targets on land which is not worked on any more are given up.
        if targets.is_empty() || extra[EXTRA_LAND] != i32::from(land) || extra[EXTRA_SHARE] != i32::from(share) {
            // Hiding groups stay hidden.
            for group in extra[EXTRA_GROUPS..].as_chunks_mut::<3>().0 {
                *group = [0, 0, group[2].min(0)];
            }
        }
        extra[EXTRA_LAND] = i32::from(land);
        extra[EXTRA_SHARE] = i32::from(share);
        extra[EXTRA_HELPING] = i32::from(land != 0);
        extra[EXTRA_CLEAN_REVIEWS] = if targets.is_empty() { extra[EXTRA_CLEAN_REVIEWS].saturating_add(1) } else { 0 };
        if !targets.is_empty() {
            // Never more gardeners than the soldiers can guard two to one.
            let target_gardeners = desired_gardeners(targets.len()).min(available_escort(world, p, s) / 2);
            ensure_gardeners_and_tools(world, p, anchor_eco, sector, target_gardeners);
        }
        review_targets = targets;
    }
    // Gardeners just made join the others, also on the way home.
    if campaign || has_targets || !review_targets.is_empty() {
        for m in tfs::members(world, TfRef::Slot(p, s, 7)) {
            if world.entities.by_index(m as u32).is_some_and(|e| e.kind == GARDENER) {
                super::player::add_to(world, m, r_gar);
            }
        }
    }
    let land = if extra[EXTRA_LAND] == 0 { p } else { extra[EXTRA_LAND] as u8 };
    let share = extra[EXTRA_SHARE] as u8;

    let gar_members = tfs::members(world, r_gar);
    let desired_escort = escort_needed.max(2 * (gar_members.len() as i32).min(MAX_GARDENERS));
    fill_dark_defence(world, p, s, desired_escort);
    for m in tfs::members(world, r_esc).into_iter().skip(desired_escort as usize) {
        let wt = world.entities.by_index(m as u32).map_or(0, |e| e.flags & 0xf) as u8;
        super::player::add_to(world, m, TfRef::Slot(p, s, wt));
    }
    let active = active_gardeners(gar_members.len(), tfs::count(world, r_esc));
    let groups = GardenerGroups::new(active, share != 0);

    // Targets: new ones for groups which have none or have cleared theirs.
    let check = review || now.wrapping_sub(extra[EXTRA_CHECK_TICK] as u32) >= TARGET_CHECK_PERIOD;
    let mut changed = back;
    if check {
        extra[EXTRA_CHECK_TICK] = now as i32;
        for (g, has_new_target) in changed.iter_mut().enumerate() {
            let base = EXTRA_GROUPS + g * 3;
            if g >= groups.count {
                extra[base..base + 3].fill(0);
                continue;
            }
            if hiding.get(g) == Some(&true) {
                continue;
            }
            let group_land = if groups.is_lent(g) { share } else { land };
            let (x, y, since) = (extra[base], extra[base + 1], extra[base + 2] as u32);
            if x > 0 && (now.wrapping_sub(since) < TARGET_GRACE || target_still_valid(world, group_land, x, y, sector, &zones)) {
                continue;
            }
            // After a review which found nothing, the groups wait for the next one.
            if x == 0 && !review && extra[EXTRA_CLEAN_REVIEWS] > 0 {
                continue;
            }
            let lead = gar_members[..active].iter().enumerate().find(|&(i, _)| groups.of(i) == g).and_then(|(_, &m)| world.entities.by_index(m as u32).map(|e| (e.x(), e.y())));
            let taken: Vec<(i32, i32)> = (0..groups.count).filter(|&o| o != g).map(|o| (extra[EXTRA_GROUPS + o * 3], extra[EXTRA_GROUPS + o * 3 + 1])).filter(|&(x, _)| x > 0).collect();
            // Without the defence, only an ally's land is worked on.
            let allowed = defends || group_land != p;
            let near = (allowed && !review).then(|| lead.and_then(|from| local_dark_target(world, group_land, from, sector, &zones))).flatten();
            let next = near.or_else(|| {
                if !allowed {
                    return None;
                }
                let from_review = review && group_land == land && !review_targets.is_empty();
                let found = if from_review { review_targets.clone() } else { dark_targets(world, group_land, sector, &land_bases(world, p, s, group_land), &zones) };
                spaced_target(&found, &taken)
            });
            // An ally with nothing left to clear gets its group back to the own land.
            if next.is_none() && groups.is_lent(g) {
                extra[EXTRA_SHARE] = 0;
            }
            let (nx, ny) = next.unwrap_or((0, 0));
            extra[base..base + 3].copy_from_slice(&[nx, ny, now as i32]);
            *has_new_target = true;
        }
    }

    // Nothing left to clear: walk the gardeners home under escort, then dismiss them.
    let working = (0..MAX_GARDENER_GROUPS).any(|g| extra[EXTRA_GROUPS + g * 3] > 0);
    let order_now = now.wrapping_sub(extra[EXTRA_ORDER_TICK] as u32) >= WORK_ORDER_PERIOD || extra[EXTRA_ORDER_TICK] == 0;
    if order_now {
        extra[EXTRA_ORDER_TICK] = now as i32;
    }
    if !working {
        if !campaign {
            return_defence_to_slots(world, p, s);
            store_gardener_extra(world, p, s, extra);
            return (IDLE_CLEAN_DELAY << 12) | 1;
        }
        let (mut on_eco, mut away) = (0, 0);
        for m in tfs::members(world, r_gar) {
            let Some(pos) = world.entities.by_index(m as u32).map(|e| e.pos) else { continue };
            if at_home(world, pos.x(), pos.y()) {
                on_eco += 1;
            } else {
                away += 1;
                // Stragglers are sent again now and then, in case they stopped to work.
                if !retreating.contains(&m) && (order_now || idle(world, m)) {
                    super::taskforce::move_entity(world, m, ax, ay, false);
                }
            }
        }
        if let Some(lead) = tfs::first_pos(world, r_gar) {
            for m in tfs::members(world, r_esc) {
                let far = world.entities.by_index(m as u32).is_some_and(|e| crate::spiral::grid_distance(e.x() - lead.x(), e.y() - lead.y()) > ESCORT_RADIUS);
                if far && !fighters.contains(&m) {
                    super::taskforce::move_entity(world, m, lead.x(), lead.y(), true);
                }
            }
        }
        // All are dismissed together, unless some cannot make it home for a long time.
        let reviews = extra[EXTRA_CLEAN_REVIEWS];
        let ready = reviews >= REVIEWS_BEFORE_PARTIAL_DISMISS || (away == 0 && reviews >= CLEAN_REVIEWS_BEFORE_DISMISS);
        if ready && owns_eco && wish == 0 && on_eco > 0 {
            super::send(world, 5039, p, wish_target, (-on_eco) as u32);
        }
        store_gardener_extra(world, p, s, extra);
        return pace;
    }

    // Gardeners without guards wait at home.
    for &m in &gar_members[active..] {
        let Some(pos) = world.entities.by_index(m as u32).map(|e| e.pos) else { continue };
        if !retreating.contains(&m) && !at_home(world, pos.x(), pos.y()) && (idle(world, m) || super::squads::near_own_land(world, land, pos.x(), pos.y()) < 0) {
            super::taskforce::move_entity(world, m, ax, ay, false);
        }
    }
    store_gardener_extra(world, p, s, extra);
    if active == 0 {
        return pace;
    }

    // Send each group to its target; pull back any that drifted off its land or towards an aura.
    let unsafe_place = |world: &World, g: usize, x: i32, y: i32| {
        super::squads::near_own_land(world, if groups.is_lent(g) { share } else { land }, x, y) < 0 || in_dark_aura(&zones, x, y)
    };
    let target = |g: usize| (extra[EXTRA_GROUPS + g * 3], extra[EXTRA_GROUPS + g * 3 + 1]);
    let mut group_lead = [None; MAX_GARDENER_GROUPS];
    for (i, &m) in gar_members[..active].iter().enumerate() {
        let g = groups.of(i);
        let (tx, ty) = target(g);
        let pos = world.entities.by_index(m as u32).map(|e| e.pos);
        if group_lead[g].is_none() {
            group_lead[g] = pos;
        }
        if tx == 0 || hiding[g] {
            continue;
        }
        let drifted = pos.is_some_and(|q| unsafe_place(world, g, q.x(), q.y())) || gardener_spot(world, m).is_some_and(|(x, y)| unsafe_place(world, g, x, y));
        if changed[g] || drifted || (order_now && idle(world, m)) {
            set_info_tick(world, m, now);
            super::taskforce::move_entity(world, m, tx, ty, true);
        }
    }

    // Each escort soldier guards one group.
    for (i, m) in tfs::members(world, r_esc).into_iter().enumerate() {
        if fighters.contains(&m) {
            continue;
        }
        let g = groups.of(i % active);
        let (gx, gy) = match group_lead[g] {
            Some(lead) if !unsafe_place(world, g, lead.x(), lead.y()) => (lead.x(), lead.y()),
            _ => target(g),
        };
        let Some(pos) = world.entities.by_index(m as u32).map(|e| e.pos) else { continue };
        let in_aura = in_dark_aura(&zones, pos.x(), pos.y());
        if gx > 0 && (changed[g] || in_aura || crate::spiral::grid_distance(pos.x() - gx, pos.y() - gy) > ESCORT_RADIUS) {
            super::taskforce::move_entity(world, m, gx, gy, !in_aura);
        }
    }
    pace
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::model::{SectorAi, SectorKind};
    use crate::ai::player::TfRef;
    use crate::ai::sched::{AgentRef, Agents};
    use crate::entity::{EntityData, ObjType};
    use crate::grid::{Grid, Y16X16};
    use crate::world::{Player, World};
    fn test_world(dark_tribe_present: bool) -> World {
        let mut w = World::new(Grid::new(64).unwrap(), crate::Rules::empty());
        w.players = vec![None, Some(Player { id: 1, race: 0, start_x: 10, start_y: 10 }), Some(Player { id: 2, race: if dark_tribe_present { 3 } else { 1 }, start_x: 40, start_y: 40 })];
        w.alliances = crate::alliances::Alliances::new([true, true, false, false, false, false, false, false], [None; 8]);
        w.ai.active = true;
        w.ai.players = (0..9).map(|_| None).collect();
        w.statistic.players = vec![Default::default(); 9];
        w
    }
    fn setup_normal_ai(w: &mut World, p: u8, ax: i32, ay: i32) {
        let size = w.grid.size() as i32;
        let idx = ay * size + ax;
        let eco = 1u16;
        let tool = 31u8;
        w.economy.create(eco, p, w.race_of(p), Default::default(), Vec::new(), vec![tool]);
        // A settlement: carriers to spare and a builder.
        let e = w.economy.get_mut(eco).unwrap();
        e.settlers[1] = 40;
        e.settlers[3] = 1;
        let race = usize::from(w.race_of(p));
        w.rules.settler_tool[race][GARDENER as usize] = tool;
        // Mark all nodes as tile 1 owned by `p` on sector 1 / eco 1.
        w.tiling.normal.fill(1);
        let tile = crate::tiling::Tile { ty: u32::from(p), center: Y16X16(0), sector: 1, eco_sector: eco, links: Vec::new(), sq_prev: 0, sq_next: 0 };
        w.tiling.tiles = vec![tile.clone(), tile];
        let bit = crate::alliances::player_bit(p) as u8;
        w.tiling.owner_map.fill([bit, bit]);
        let sec = SectorAi::new_normal(p, (ax, ay), (ax, ay), idx, 1);
        let mut body = crate::ai::model::PlayerBody::new(p, false);
        body.sectors.push(sec);
        let mut sched = crate::ai::sched::Scheduler::default();
        crate::ai::sched::register_sector(&mut sched, &mut body, 0);
        w.ai.players[p as usize] = Some(crate::ai::PlayerAi { player: p, dark: false, queue: Default::default(), body, sched, dark_ai: None });
        crate::ai::taskforce::register_sector(&mut w.ai, p, 0, false);
    }
    fn alloc_settler_for_ai(w: &mut World, p: u8, x: i32, y: i32, kind: u16, wt: u32) -> u16 {
        let mut ent = crate::entity::Entity::new(
            ObjType::Settler,
            kind,
            p,
            w.race_of(p),
            Y16X16::pack(x, y),
            EntityData::Settler(crate::entity::SettlerData { direction: 0, health: 10, fleeing: false, job: Default::default() }),
        );
        ent.flags = crate::entity::flag::READY | wt;
        let id = w.entities.alloc(ent).unwrap().index;
        w.settler_lists.settler_added(p, kind);
        crate::settler_lists::attach(w, id);
        id
    }
    fn alloc_building(w: &mut World, p: u8, x: i32, y: i32, kind: u16) -> u16 {
        let pos = Y16X16::pack(x, y);
        let data = crate::entity::BuildingData { type_ex: kind as u8, door: pos, ensign: pos, working_area: pos, health: 100, events: Vec::new() };
        let mut ent = crate::entity::Entity::new(ObjType::Building, kind, p, w.race_of(p), pos, EntityData::Building(data));
        ent.flags = crate::entity::flag::READY;
        let id = w.entities.alloc(ent).unwrap().index;
        w.buildings.lists.entry((p, kind)).or_default().push(id);
        id
    }

    /// A manned tower of player 1 at (10, 10) with room for four bowmen, `bowmen` free bowmen
    /// and, with `dark`, dark land nearby.
    fn world_with_tower(bowmen: i32, dark: bool) -> (World, u16) {
        use crate::buildings::{military, Role, RoleKind};
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        w.rules.buildings.resize_with(crate::rules::BUILDING_MAX * 4, Default::default);
        let rule = &mut w.rules.buildings[46];
        rule.melee_slots = 1;
        rule.ranged_slots = 4;
        let tower = alloc_building(&mut w, 1, 10, 10, 46);
        // As in a game: the node of the building is blocked, only its flag is on the sector.
        if let EntityData::Building(d) = &mut w.entities.by_index_mut(u32::from(tower)).unwrap().data {
            d.ensign = Y16X16::pack(11, 11);
        }
        w.tiling.tiles[0].sector = 0;
        let size = w.grid.size() as usize;
        w.tiling.normal[10 * size + 10] = 0;
        let state = military::State { sword_in: 1, sword_wish: 1, ..Default::default() };
        w.buildings.roles.insert(tower, Role { base: Default::default(), kind: RoleKind::Military(state) });
        for k in 0..bowmen {
            alloc_settler_for_ai(&mut w, 1, 10 + k, 12, BOWMEN[k as usize % 3], 3);
        }
        for k in 0..bowmen {
            let id = crate::settler_lists::iter(&w, 1, BOWMEN[k as usize % 3]).nth(k as usize / 3).unwrap();
            w.entities.by_index_mut(u32::from(id)).unwrap().flags |= crate::entity::flag::SELECTABLE;
        }
        if dark {
            let size = w.grid.size() as i32;
            w.layers.flags[(30 * size + 30) as usize] |= 4;
            crate::animals::cells::dark_land_changed(&mut w, 30, 30);
        }
        (w, tower)
    }

    fn bow_wish(w: &World, tower: u16) -> u8 {
        crate::buildings::military::state(w, tower).unwrap().bow_wish
    }

    #[test]
    fn towers_near_dark_land_take_only_spare_bowmen() {
        for (bowmen, wish) in [(10, 0), (12, 2), (20, 4)] {
            let (mut w, tower) = world_with_tower(bowmen, true);
            garrison_bowmen(&mut w, 1, 0, 100);
            assert_eq!(bow_wish(&w, tower), wish, "{bowmen} free bowmen");
        }
    }

    #[test]
    fn towers_keep_their_wish_without_dark_land() {
        let (mut w, tower) = world_with_tower(20, false);
        garrison_bowmen(&mut w, 1, 0, 100);
        assert_eq!(bow_wish(&w, tower), 0);
    }

    #[test]
    fn towers_are_filled_once_per_period() {
        let (mut w, tower) = world_with_tower(12, true);
        garrison_bowmen(&mut w, 1, 0, 100);
        assert_eq!(bow_wish(&w, tower), 2);
        crate::buildings::military::set_bow_wish(&mut w, tower, 0);
        garrison_bowmen(&mut w, 1, 0, 100 + REVIEW_PERIOD - 1);
        assert_eq!(bow_wish(&w, tower), 0);
        garrison_bowmen(&mut w, 1, 0, 100 + REVIEW_PERIOD);
        assert_eq!(bow_wish(&w, tower), 2);
    }

    #[test]
    fn the_earlier_wish_returns_when_the_dark_land_is_gone() {
        let (mut w, tower) = world_with_tower(12, true);
        garrison_bowmen(&mut w, 1, 0, 100);
        // The fixed part of the memory may be written in between.
        store_gardener_extra(&mut w, 1, 0, [0; EXTRA_LEN]);
        let size = w.grid.size() as i32;
        w.layers.flags[(30 * size + 30) as usize] &= !4;
        crate::animals::cells::dark_land_changed(&mut w, 30, 30);
        gardeners(&mut w, 1, 0, 200);
        assert_eq!(bow_wish(&w, tower), 2, "not before the next round");
        // Without any dark content the agent stays awake until the towers are released.
        w.players[2].as_mut().unwrap().race = 1;
        gardeners(&mut w, 1, 0, 300);
        assert_ne!(load_gardener_extra(&w, 1, 0)[0], -1);
        garrison_bowmen(&mut w, 1, 0, 100 + REVIEW_PERIOD);
        assert_eq!(bow_wish(&w, tower), 0);
        assert!(load_garrisons(&w, 1, 0).1.is_empty());
    }

    /// The buildings let their surplus out one by one, yet the same round counts on them.
    #[test]
    fn released_bowmen_fill_other_towers_in_the_same_round() {
        use crate::buildings::{military, Role, RoleKind};
        let (mut w, near) = world_with_tower(10, false);
        let far = alloc_building(&mut w, 1, 62, 2, 46);
        let state = military::State { sword_in: 1, sword_wish: 1, bow_in: 2, bow_wish: 2, ..Default::default() };
        w.buildings.roles.insert(far, Role { base: Default::default(), kind: RoleKind::Military(state) });
        store_garrisons(&mut w, 1, 0, 0, &[(far, 0)]);
        let size = w.grid.size() as i32;
        w.layers.flags[(52 * size + 2) as usize] |= 4;
        crate::animals::cells::dark_land_changed(&mut w, 2, 52);
        garrison_bowmen(&mut w, 1, 0, REVIEW_PERIOD);
        assert_eq!((bow_wish(&w, far), bow_wish(&w, near)), (0, 2));
    }

    #[test]
    fn a_tower_which_sees_enemy_warriors_keeps_its_bowmen() {
        let (mut w, tower) = world_with_tower(12, true);
        garrison_bowmen(&mut w, 1, 0, 100);
        let size = w.grid.size() as i32;
        w.layers.flags[(30 * size + 30) as usize] &= !4;
        crate::animals::cells::dark_land_changed(&mut w, 30, 30);
        // Beyond the 10 nodes the building itself looks at, within its sight.
        let enemy = alloc_settler_for_ai(&mut w, 2, 40, 10, DARK_SWORDSMAN, 2);
        crate::warmap::add(&mut w, enemy);
        garrison_bowmen(&mut w, 1, 0, 100 + REVIEW_PERIOD);
        assert_eq!(bow_wish(&w, tower), 2);
    }

    #[test]
    fn a_script_can_forbid_the_defence() {
        let (mut w, tower) = world_with_tower(12, true);
        w.ai.vars.set_player_var(1, "DefendAgainstDarkTribe", 0, -1, -1, |_| true);
        garrison_bowmen(&mut w, 1, 0, 100);
        assert_eq!(bow_wish(&w, tower), 0);
    }

    /// The sight of a small tower is 35: an easy player looks 42 nodes far, a stronger one 52.
    #[test]
    fn the_reach_of_a_tower_grows_with_the_level() {
        for (level, x, wish) in [(1, 53, 2), (1, 54, 0), (2, 54, 2), (2, 63, 2)] {
            let (mut w, tower) = world_with_tower(12, false);
            w.ai.vars.set_level_unchecked(1, level);
            // The flag of the tower is at (11, 11).
            let size = w.grid.size() as i32;
            w.layers.flags[(11 * size + x) as usize] |= 4;
            crate::animals::cells::dark_land_changed(&mut w, x, 11);
            garrison_bowmen(&mut w, 1, 0, 100);
            assert_eq!(bow_wish(&w, tower), wish, "level {level}, dark land at x {x}");
        }
    }

    #[test]
    fn land_without_a_settlement_is_defended_only_with_soldiers_on_it() {
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        let shaman = alloc_settler_for_ai(&mut w, 2, 12, 10, SHAMAN, 0);
        w.entities.by_index_mut(u32::from(shaman)).unwrap().flags |= crate::entity::flag::VISIBLE;
        let threats = |w: &World| dark_threats(w, 1, 0, 1, 1, &[SHAMAN], &[], true, &[]).len();
        assert_eq!(threats(&w), 1, "a settlement");
        // No diggers or builders: an outpost.
        w.economy.get_mut(1).unwrap().settlers[3] = 0;
        assert_eq!(threats(&w), 0);
        let soldier = alloc_settler_for_ai(&mut w, 1, 10, 10, DARK_SWORDSMAN, 2);
        w.entities.by_index_mut(u32::from(soldier)).unwrap().flags |= crate::entity::flag::SELECTABLE;
        assert_eq!(threats(&w), 1);
    }

    #[test]
    fn a_group_is_lent_only_from_several() {
        let small = GardenerGroups::new(10, true);
        assert_eq!((small.count, small.is_lent(0)), (1, false));
        for (active, lent) in [(11, 5), (20, 6), (30, 9)] {
            let groups = GardenerGroups::new(active, true);
            let to_ally = (0..active).filter(|&i| groups.is_lent(groups.of(i))).count();
            assert_eq!(to_ally, lent, "{active} gardeners");
        }
    }

    /// A group keeps its target while it is new, and takes the next one when it is cleared.
    #[test]
    fn a_cleared_target_is_replaced() {
        let mut w = run_on_dark_map(2);
        let size = w.grid.size() as i32;
        let dark = |w: &mut World, x: i32, on: bool| {
            let n = (12 * size + x) as usize;
            if on { w.layers.flags[n] |= 4 } else { w.layers.flags[n] &= !4 }
            crate::animals::cells::dark_land_changed(w, x, 12);
        };
        dark(&mut w, 40, true);
        dark(&mut w, 12, false);
        let target = |w: &World| load_gardener_extra(w, 1, 0)[EXTRA_GROUPS];
        gardeners(&mut w, 1, 0, 100 + TARGET_CHECK_PERIOD);
        assert_eq!(target(&w), 12, "still new");
        gardeners(&mut w, 1, 0, 100 + TARGET_GRACE);
        assert_eq!(target(&w), 40);
    }

    /// The gardeners cannot clear a node which something stands on, so it keeps no group there.
    #[test]
    fn an_occupied_dark_node_does_not_hold_a_group() {
        let mut w = run_on_dark_map(2);
        let size = w.grid.size() as i32;
        let (left, other) = ((12 * size + 12) as usize, (12 * size + 40) as usize);
        w.layers.flags[other] |= 4;
        crate::animals::cells::dark_land_changed(&mut w, 40, 12);
        w.layers.map_object[left] = 1;
        gardeners(&mut w, 1, 0, 100 + TARGET_GRACE);
        assert_eq!(load_gardener_extra(&w, 1, 0)[EXTRA_GROUPS], 40);
    }

    /// A gardener on another landmass cannot be used, so it does not replace a new one.
    #[test]
    fn only_gardeners_on_the_sector_reduce_the_recruiting() {
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        let size = w.grid.size() as i32;
        let mut elsewhere = w.tiling.tiles[1].clone();
        elsewhere.sector = 2;
        w.tiling.tiles.push(elsewhere);
        w.tiling.normal[(40 * size + 40) as usize] = 2;
        alloc_settler_for_ai(&mut w, 1, 10, 11, GARDENER, 7);
        alloc_settler_for_ai(&mut w, 1, 40, 40, GARDENER, 7);
        ensure_gardeners_and_tools(&mut w, 1, 1, 1, 3);
        assert!(w.ai.orders.iter().any(|o| o.kind == 5039 && o.lparam == 2));
    }

    #[test]
    fn a_forbidden_defence_gives_up_the_targets_at_the_next_review() {
        let mut w = run_on_dark_map(2);
        assert_ne!(load_gardener_extra(&w, 1, 0)[EXTRA_GROUPS], 0);
        w.ai.vars.set_player_var(1, "DefendAgainstDarkTribe", 0, -1, -1, |_| true);
        gardeners(&mut w, 1, 0, 100 + REVIEW_PERIOD);
        assert_eq!(load_gardener_extra(&w, 1, 0)[EXTRA_GROUPS], 0);
    }

    #[test]
    fn gardener_scaling_and_groups() {
        assert_eq!(desired_gardeners(0), 0);
        assert_eq!(desired_gardeners(1), 5);
        assert_eq!(desired_gardeners(2), 5);
        assert_eq!(desired_gardeners(3), 10);
        assert_eq!(desired_gardeners(5), 10);
        assert_eq!(desired_gardeners(6), 15);
        assert_eq!(desired_gardeners(9), 15);
        assert_eq!(desired_gardeners(10), 20);
        assert_eq!(desired_gardeners(14), 20);
        assert_eq!(desired_gardeners(15), 30);
        assert_eq!(desired_gardeners(40), 30);
        assert_eq!(gardener_group_count(5), 1);
        assert_eq!(gardener_group_count(10), 1);
        assert_eq!(gardener_group_count(15), 2);
        assert_eq!(gardener_group_count(20), 2);
        assert_eq!(gardener_group_count(30), 3);
    }

    #[test]
    fn dark_aura_exclusion_matches_temple_radius() {
        let zones = vec![(30, 30, 28)];
        assert!(in_dark_aura(&zones, 30, 30));
        assert!(in_dark_aura(&zones, 58, 30));
        assert!(!in_dark_aura(&zones, 59, 30));
    }

    #[test]
    fn sleeps_without_dark_content_and_wakes_on_event() {
        let mut w = test_world(false);
        setup_normal_ai(&mut w, 1, 10, 10);
        let ret = gardeners(&mut w, 1, 0, 100);
        assert_eq!(ret, (IDLE_NO_DARK_DELAY << 12) | 1);
        let r = AgentRef::Sector(0, super::super::sector::agent::GARDENERS);
        let extra = w.ai.players[1].as_ref().unwrap().body.get(r).unwrap().extra.clone();
        assert_eq!(extra[0], -1);
        // Subsequent calls return immediately via the cached flag.
        assert_eq!(gardeners(&mut w, 1, 0, 200), (IDLE_NO_DARK_DELAY << 12) | 1);
        // Dark land event wakes the agent immediately.
        on_dark_land(&mut w, 1);
        let a = w.ai.players[1].as_ref().unwrap().body.get(r).unwrap();
        assert_eq!(a.extra[0], 1);
        assert_eq!(a.next, 0);
    }

    #[test]
    fn clears_dark_land_with_2x_escort_avoids_temple_and_dismisses() {
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        let size = w.grid.size() as i32;
        // Place a READY Dark Temple (50) for player 2 at (40, 40) with 4 mushroom farms (aura 24 + margin 4 = 28).
        alloc_building(&mut w, 2, 40, 40, 50);
        w.statistic.players[2].count[MUSHROOM_FARM] = 4;
        // Place a READY toolsmith (21) for player 1 at (10, 10) inside eco 1.
        alloc_building(&mut w, 1, 10, 10, TOOLSMITH as u16);
        // Dark land inside aura (42, 42) AND outside aura (12, 12).
        let n_in = (42 * size + 42) as usize;
        let n_out = (12 * size + 12) as usize;
        w.layers.flags[n_in] |= 4;
        w.layers.flags[n_out] |= 4;
        crate::animals::cells::dark_land_changed(&mut w, 42, 42);
        crate::animals::cells::dark_land_changed(&mut w, 12, 12);
        // 2 existing gardeners + 10 swordsmen: enough to guard the 5 gardeners wanted.
        for k in 0..2 {
            let g = alloc_settler_for_ai(&mut w, 1, 10 + k, 11, GARDENER, 7);
            super::super::player::add_to(&mut w, g, TfRef::Slot(1, 0, 7));
        }
        for k in 0..10 {
            let s = alloc_settler_for_ai(&mut w, 1, 10 + k, 12, 29, 2);
            super::super::player::add_to(&mut w, s, TfRef::Slot(1, 0, 2));
        }
        // First active run: picks safe node (12, 12), orders 3 shovels (5033), requests 3 gardeners (5039), escorts with 4 soldiers.
        let ret = gardeners(&mut w, 1, 0, 100);
        assert_eq!(ret, 0);
        assert_eq!(super::super::taskforce::count(&w, TfRef::Force(1, 0, super::super::sector::force::GARDENERS)), 2);
        assert_eq!(super::super::taskforce::count(&w, TfRef::Force(1, 0, super::super::sector::force::DARK_DEFENCE)), 4);
        assert!(w.ai.orders.iter().any(|o| o.kind == 5033 && (o.wparam & 0xffff) == 31 && o.lparam == 3));
        assert!(w.ai.orders.iter().any(|o| o.kind == 5039 && (o.wparam & 0xffff) == GARDENER as u32 && o.lparam == 3));
        // Chosen target must be the safe node outside the temple aura.
        let r = AgentRef::Sector(0, super::super::sector::agent::GARDENERS);
        let extra = w.ai.players[1].as_ref().unwrap().body.get(r).unwrap().extra.clone();
        assert_eq!((extra[EXTRA_GROUPS], extra[EXTRA_GROUPS + 1]), (12, 12));
        // Clear the safe dark node (only the one inside aura remains): escort returns, gardeners dismissed after hysteresis.
        w.layers.flags[n_out] &= !4;
        crate::animals::cells::dark_land_changed(&mut w, 12, 12);
        w.ai.orders.clear();
        for i in 1..=CLEAN_REVIEWS_BEFORE_DISMISS as u32 {
            gardeners(&mut w, 1, 0, 100 + i * REVIEW_PERIOD);
        }
        assert!(w.ai.orders.iter().any(|o| o.kind == 5039 && (o.wparam & 0xffff) == GARDENER as u32 && (o.lparam as i32) == -2));
        // The escort stays until the gardeners are carriers again.
        let reservoir = TfRef::Force(1, 0, super::super::sector::force::GARDENERS);
        let escort = TfRef::Force(1, 0, super::super::sector::force::DARK_DEFENCE);
        assert_eq!(super::super::taskforce::count(&w, escort), 4);
        for m in super::super::taskforce::members(&w, reservoir) {
            w.entities.by_index_mut(u32::from(m)).unwrap().kind = 1;
        }
        gardeners(&mut w, 1, 0, 1000);
        assert_eq!(super::super::taskforce::count(&w, escort), 0);
        let SectorKind::Normal { forces, .. } = &w.ai.players[1].as_ref().unwrap().body.sectors[0].kind else { unreachable!() };
        assert_eq!(forces.len(), 7);
    }

    #[test]
    fn dark_units_are_attacked_by_one_force_before_any_gardening() {
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        let size = w.grid.size() as i32;
        w.layers.flags[(12 * size + 12) as usize] |= 4;
        crate::animals::cells::dark_land_changed(&mut w, 12, 12);
        let squad = super::super::taskforce::create(&mut w, 1, 0, super::super::attack::kind::SQUAD).unwrap();
        for k in 0..16 {
            let soldier = alloc_settler_for_ai(&mut w, 1, 10 + k, 10, 29, 2);
            super::super::player::add_to(&mut w, soldier, squad);
        }
        let shaman = alloc_settler_for_ai(&mut w, 2, 30, 30, SHAMAN, 4);
        defend_against_attack(&mut w, 1, 0);
        gardeners(&mut w, 1, 0, 100);
        assert_eq!(defenders(&w, 1, 0).len(), 16, "the guard squad goes as a whole");
        assert!(!w.ai.orders.iter().any(|o| o.kind == 5039 || o.kind == 5033), "nothing is recruited under threat");
        // With the shaman gone, the gardening starts.
        w.entities.by_index_mut(u32::from(shaman)).unwrap().flags = 0;
        defend_against_attack(&mut w, 1, 0);
        gardeners(&mut w, 1, 0, 200);
        assert!(w.ai.orders.iter().any(|o| o.kind == 5039));
    }

    #[test]
    fn the_guard_squad_nearest_to_the_shamans_is_mustered_first() {
        use super::super::taskforce as tfs;
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        let kind = super::super::attack::kind::SQUAD;
        let [far, near] = [10, 28].map(|y| {
            let squad = tfs::create(&mut w, 1, 0, kind).unwrap();
            for k in 0..12 {
                let soldier = alloc_settler_for_ai(&mut w, 1, 10 + k, y, 29, 2);
                super::super::player::add_to(&mut w, soldier, squad);
            }
            squad
        });
        muster_squads(&mut w, 1, 0, (20, 30), MIN_STRIKE_FORCE);
        assert_eq!(tfs::kind_of_ref(&w, near), super::super::attack::kind::DEFENDER);
        assert_eq!(tfs::kind_of_ref(&w, far), kind);
        assert_eq!(defenders(&w, 1, 0).len(), 12);
        release_defenders(&mut w, 1, 0);
        assert_eq!(tfs::kind_of_ref(&w, near), kind);
        assert!(defenders(&w, 1, 0).is_empty());
    }

    #[test]
    fn a_shaman_in_sight_of_a_tower_is_an_attack_even_off_the_own_land() {
        let (mut w, tower) = world_with_tower(0, true);
        let flag = super::super::sector::ensign(&w, tower).unwrap();
        let sight = tower_sight(w.entities.by_index(u32::from(tower)).unwrap().kind);
        let sector = super::super::sector::sector_at(&w, flag.x(), flag.y());
        let watch = tower_watch(&w, 1, sector);
        assert_eq!(watch, [(flag.x(), flag.y(), sight)]);
        alloc_settler_for_ai(&mut w, 2, flag.x() + sight, flag.y(), SHAMAN, 4);
        assert_eq!(dark_threats(&w, 1, 0, 1, sector, &[SHAMAN], &watch, false, &[]).len(), 1);
        assert!(dark_threats(&w, 1, 0, 1, sector, &[SHAMAN], &[], false, &[]).is_empty());
    }

    #[test]
    fn only_the_threatened_gardener_group_hides_and_waits_for_calm() {
        use super::super::taskforce as tfs;
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        alloc_building(&mut w, 1, 10, 10, 46);
        // Two groups, far apart: their members alternate.
        let gardeners_made: Vec<u16> = (0..12)
            .map(|k| {
                let (x, y) = if k % 2 == 0 { (10 + k / 2, 50) } else { (50 + k / 2, 10) };
                let id = alloc_settler_for_ai(&mut w, 1, x, y, GARDENER, 7);
                super::super::player::add_to(&mut w, id, TfRef::Force(1, 0, super::super::sector::force::GARDENERS));
                id
            })
            .collect();
        for k in 0..24 {
            let soldier = alloc_settler_for_ai(&mut w, 1, 10 + k % 12, 12 + k / 12, 29, 2);
            super::super::player::add_to(&mut w, soldier, TfRef::Force(1, 0, super::super::sector::force::DARK_DEFENCE));
        }
        let mut extra = [0; EXTRA_LEN];
        extra[EXTRA_GROUPS..EXTRA_GROUPS + 6].copy_from_slice(&[12, 52, 1, 52, 8, 1]);
        store_gardener_extra(&mut w, 1, 0, extra);
        let shaman = alloc_settler_for_ai(&mut w, 2, 12, 55, SHAMAN, 4);
        let told_to_walk = |w: &World, id: u16| crate::jobs::core::job(w, id).unwrap().events.iter().any(|e| e.event == 0x11 && e.data[0] == 4);
        let since = |w: &World, g: usize| load_gardener_extra(w, 1, 0)[EXTRA_GROUPS + g * 3 + 2];

        assert_eq!(gardeners(&mut w, 1, 0, 100), THREAT_CHECK_DELAY << 12);
        for (k, &m) in gardeners_made.iter().enumerate() {
            assert_eq!(told_to_walk(&w, m), k % 2 == 0, "gardener {k}");
        }
        assert_eq!(since(&w, 0), -100);
        assert!(since(&w, 1) > 0);
        assert_eq!(tfs::count(&w, TfRef::Force(1, 0, super::super::sector::force::DARK_DEFENCE)), 24);

        w.entities.by_index_mut(u32::from(shaman)).unwrap().flags = 0;
        gardeners(&mut w, 1, 0, 100 + CALM_PERIOD - 1);
        assert_eq!(since(&w, 0), -100, "still hiding");
        gardeners(&mut w, 1, 0, 100 + CALM_PERIOD);
        assert!(since(&w, 0) >= 0, "sets out again");
    }

    #[test]
    fn no_gardeners_without_spare_carriers_or_on_an_outpost() {
        for (carriers, builders) in [(15, 1), (40, 0)] {
            let mut w = test_world(true);
            setup_normal_ai(&mut w, 1, 10, 10);
            let e = w.economy.get_mut(1).unwrap();
            e.settlers[1] = carriers;
            e.settlers[3] = builders;
            let size = w.grid.size() as i32;
            w.layers.flags[(12 * size + 12) as usize] |= 4;
            crate::animals::cells::dark_land_changed(&mut w, 12, 12);
            for k in 0..10 {
                let soldier = alloc_settler_for_ai(&mut w, 1, 10 + k, 12, 29, 2);
                super::super::player::add_to(&mut w, soldier, TfRef::Slot(1, 0, 2));
            }
            gardeners(&mut w, 1, 0, 100);
            assert!(!w.ai.orders.iter().any(|o| o.kind == 5039), "carriers {carriers}, builders {builders}");
        }
    }

    fn run_on_dark_map(swordsmen: i32) -> World {
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        let size = w.grid.size() as i32;
        w.layers.flags[(12 * size + 12) as usize] |= 4;
        crate::animals::cells::dark_land_changed(&mut w, 12, 12);
        let gardener = alloc_settler_for_ai(&mut w, 1, 10, 11, GARDENER, 7);
        super::super::player::add_to(&mut w, gardener, TfRef::Slot(1, 0, 7));
        for k in 0..swordsmen {
            let soldier = alloc_settler_for_ai(&mut w, 1, 10 + k, 12, 29, 2);
            super::super::player::add_to(&mut w, soldier, TfRef::Slot(1, 0, 2));
        }
        gardeners(&mut w, 1, 0, 100);
        w
    }

    #[test]
    fn gardeners_stay_home_without_two_guards_each() {
        let w = run_on_dark_map(1);
        let gardener = super::super::taskforce::members(&w, TfRef::Force(1, 0, super::super::sector::force::GARDENERS))[0];
        assert_eq!(info_tick(&w, gardener), 0, "no work order was given");
    }

    #[test]
    fn carriers_leave_the_gardener_reservoir() {
        let mut w = run_on_dark_map(2);
        let reservoir = TfRef::Force(1, 0, super::super::sector::force::GARDENERS);
        let gardener = super::super::taskforce::members(&w, reservoir)[0];
        w.entities.by_index_mut(u32::from(gardener)).unwrap().kind = 1;
        gardeners(&mut w, 1, 0, 200);
        assert_eq!(super::super::taskforce::count(&w, reservoir), 0);
        assert!(!w.ai.infos.contains_key(&gardener));
    }

    #[test]
    fn gardeners_from_map_start_are_not_dismissed_before_any_dark_land() {
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        let gardener = alloc_settler_for_ai(&mut w, 1, 10, 11, GARDENER, 7);
        super::super::player::add_to(&mut w, gardener, TfRef::Slot(1, 0, 7));
        for i in 0..=CLEAN_REVIEWS_BEFORE_DISMISS {
            gardeners(&mut w, 1, 0, 100 + i as u32 * REVIEW_PERIOD);
        }
        assert!(!w.ai.orders.iter().any(|o| o.kind == 5039));
        assert_eq!(super::super::taskforce::count(&w, TfRef::Slot(1, 0, 7)), 1);
    }

    /// A shovel may go to a digger before the wished gardener takes it: it is ordered again.
    #[test]
    fn shovels_are_ordered_again_for_a_waiting_gardener_wish() {
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        alloc_building(&mut w, 1, 10, 10, TOOLSMITH as u16);
        let size = w.grid.size() as i32;
        w.layers.flags[(12 * size + 12) as usize] |= 4;
        crate::animals::cells::dark_land_changed(&mut w, 12, 12);
        for k in 0..10 {
            let soldier = alloc_settler_for_ai(&mut w, 1, 10 + k, 12, 29, 2);
            super::super::player::add_to(&mut w, soldier, TfRef::Slot(1, 0, 2));
        }
        let gardener_wish = crate::eco::SPECIALISTS.iter().position(|&k| k == GARDENER).unwrap();
        w.economy.get_mut(1).unwrap().specialist_wish[gardener_wish] = 5;
        gardeners(&mut w, 1, 0, 100);
        assert!(w.ai.orders.iter().any(|o| o.kind == 5033 && o.lparam == 5));
        assert!(!w.ai.orders.iter().any(|o| o.kind == 5039), "the wish is already there");
    }

    /// Player 1 west of `border`, its ally 3 east of `ally_from`, neutral land in between.
    fn world_with_ally(ally_from: usize) -> World {
        let mut w = test_world(true);
        let present = [true, true, true, false, false, false, false, false];
        w.alliances = crate::alliances::Alliances::new(present, [Some(0), Some(1), Some(0), None, None, None, None, None]);
        w.players.push(Some(Player { id: 3, race: 1, start_x: 50, start_y: 10 }));
        setup_normal_ai(&mut w, 1, 10, 10);
        w.economy.create(2, 3, 1, Default::default(), Vec::new(), Vec::new());
        w.economy.get_mut(2).unwrap().settlers[3] = 1;
        let tile = |ty: u32, eco: u16| crate::tiling::Tile { ty, center: Y16X16(0), sector: 1, eco_sector: eco, links: Vec::new(), sq_prev: 0, sq_next: 0 };
        w.tiling.tiles.extend([tile(3, 2), tile(0, 0)]);
        let size = w.grid.size() as usize;
        for (n, tile) in w.tiling.normal.iter_mut().enumerate() {
            *tile = match n % size {
                x if x < 32 => 1,
                x if x < ally_from => 3,
                _ => 2,
            };
        }
        let bits = (crate::alliances::player_bit(1) | crate::alliances::player_bit(3)) as u8;
        w.tiling.owner_map.fill([bits, bits]);
        // A tower on either side of the border, their territories reaching 37 nodes each; with
        // neutral land up to x 48 the two stand in opposite corners, far apart.
        let (own_tower, ally_tower) = if ally_from < 48 { ((10, 30), (ally_from as i32 + 6, 30)) } else { ((2, 60), (62, 2)) };
        alloc_building(&mut w, 1, own_tower.0, own_tower.1, 46);
        alloc_building(&mut w, 3, ally_tower.0, ally_tower.1, 46);
        for k in 0..12 {
            let soldier = alloc_settler_for_ai(&mut w, 1, 10 + k, 12, 29, 2);
            super::super::player::add_to(&mut w, soldier, TfRef::Slot(1, 0, 2));
        }
        w
    }

    /// A toolsmith of player 1 with `coal` and `iron` waiting on its input piles.
    fn smithy(w: &mut World, coal: u8, iron: u8) {
        let id = alloc_building(w, 1, 10, 10, TOOLSMITH as u16);
        let delivery = [(COAL, coal), (IRON_BAR, iron)].map(|(good, amount)| {
            let data = EntityData::Pile(crate::entity::PileData { good, amount, ..Default::default() });
            w.entities.alloc(crate::entity::Entity::new(ObjType::Pile, u16::from(good), 1, 0, Y16X16::pack(10, 10), data)).unwrap().index
        });
        let state = crate::buildings::production::State { delivery: delivery.to_vec(), ..Default::default() };
        let role = crate::buildings::Role { base: Default::default(), kind: crate::buildings::RoleKind::Production(state) };
        w.buildings.roles.insert(id, role);
    }

    #[test]
    fn weak_player_does_not_help() {
        for (soldiers, iron) in [(12, 1), (0, 8)] {
            let mut w = world_with_ally(34);
            if soldiers == 0 {
                for m in super::super::taskforce::members(&w, TfRef::Slot(1, 0, 2)) {
                    super::super::player::on_delete(&mut w, m);
                }
            }
            smithy(&mut w, 8, iron);
            alloc_settler_for_ai(&mut w, 2, 52, 30, SHAMAN, 4);
            gardeners(&mut w, 1, 0, 100);
            let force = TfRef::Force(1, 0, super::super::sector::force::DARK_DEFENCE);
            assert_eq!(super::super::taskforce::count(&w, force), 0, "{soldiers} soldiers, {iron} iron");
        }
    }

    #[test]
    fn gardeners_go_to_the_dark_land_nearest_to_a_tower() {
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        alloc_building(&mut w, 1, 50, 50, 46);
        let size = w.grid.size() as i32;
        for (x, y) in [(2, 40), (52, 52)] {
            w.layers.flags[(y * size + x) as usize] |= 4;
            crate::animals::cells::dark_land_changed(&mut w, x, y);
        }
        assert_eq!(dark_targets(&w, 1, 1, &bases(&w, 1, 0), &[]), vec![(52, 52), (2, 40)]);
    }

    #[test]
    fn helps_a_neighbouring_ally_against_shamans() {
        for (ally_from, soldiers) in [(34, MIN_STRIKE_FORCE), (48, 0)] {
            let mut w = world_with_ally(ally_from);
            smithy(&mut w, 8, 8);
            for k in 0..12 {
                let soldier = alloc_settler_for_ai(&mut w, 1, 10 + k, 13, 29, 2);
                super::super::player::add_to(&mut w, soldier, TfRef::Slot(1, 0, 2));
            }
            alloc_settler_for_ai(&mut w, 2, 52, 30, SHAMAN, 4);
            defend_against_attack(&mut w, 1, 0);
            assert_eq!(defenders(&w, 1, 0).len() as i32, soldiers, "ally from {ally_from}");
        }
    }

    #[test]
    fn clears_a_neighbouring_allys_dark_land() {
        let mut w = world_with_ally(34);
        smithy(&mut w, 8, 8);
        for k in 0..12 {
            let soldier = alloc_settler_for_ai(&mut w, 1, 10 + k, 13, 29, 2);
            super::super::player::add_to(&mut w, soldier, TfRef::Slot(1, 0, 2));
        }
        let size = w.grid.size() as i32;
        w.layers.flags[(12 * size + 52) as usize] |= 4;
        crate::animals::cells::dark_land_changed(&mut w, 52, 12);
        let gardener = alloc_settler_for_ai(&mut w, 1, 10, 11, GARDENER, 7);
        super::super::player::add_to(&mut w, gardener, TfRef::Slot(1, 0, 7));
        gardeners(&mut w, 1, 0, 100);
        let extra = load_gardener_extra(&w, 1, 0);
        assert_eq!((extra[EXTRA_GROUPS], extra[EXTRA_GROUPS + 1]), (52, 12));
    }

    #[test]
    fn a_temple_without_mushroom_farms_has_no_aura() {
        let mut w = test_world(true);
        alloc_building(&mut w, 2, 40, 40, DARK_TEMPLE as u16);
        assert!(dark_danger_zones(&w, 1).is_empty());
        w.statistic.players[2].count[MUSHROOM_FARM] = 1;
        assert_eq!(dark_danger_zones(&w, 1).len(), 1);
    }

    #[test]
    fn gardeners_hide_at_the_nearest_tower_without_a_threat() {
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        alloc_building(&mut w, 1, 50, 50, 46);
        alloc_building(&mut w, 1, 20, 20, 46);
        assert_eq!(refuge(&w, 1, 0, (45, 45), &refuges(&w, 1, 1, &[])), (50, 50));
        assert_eq!(refuge(&w, 1, 0, (45, 45), &refuges(&w, 1, 1, &[(52, 52)])), (20, 20));
    }

    #[test]
    fn gardeners_are_dismissed_only_when_the_last_one_is_home() {
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        // The eastern half is not the home eco-sector.
        let size = w.grid.size() as usize;
        let tile = crate::tiling::Tile { ty: 1, center: Y16X16(0), sector: 1, eco_sector: 2, links: Vec::new(), sq_prev: 0, sq_next: 0 };
        w.tiling.tiles.push(tile);
        for (n, t) in w.tiling.normal.iter_mut().enumerate() {
            *t = if n % size < 32 { 1 } else { 2 };
        }
        let gardeners_at = [10, 50].map(|x| {
            let id = alloc_settler_for_ai(&mut w, 1, x, 10, GARDENER, 7);
            super::super::player::add_to(&mut w, id, TfRef::Force(1, 0, super::super::sector::force::GARDENERS));
            id
        });
        let dismissed = |w: &World| w.ai.orders.iter().any(|o| o.kind == 5039 && (o.lparam as i32) < 0);
        for k in 0..3 {
            gardeners(&mut w, 1, 0, 100 + k * REVIEW_PERIOD);
        }
        assert!(!dismissed(&w), "one is still away");
        w.entities.by_index_mut(u32::from(gardeners_at[1])).unwrap().pos = Y16X16::pack(12, 10);
        gardeners(&mut w, 1, 0, 200 + 2 * REVIEW_PERIOD);
        assert!(dismissed(&w));
    }

    #[test]
    fn an_allys_dark_land_is_cleared_from_the_allys_towers() {
        let mut w = test_world(true);
        setup_normal_ai(&mut w, 1, 10, 10);
        alloc_building(&mut w, 1, 10, 10, 46);
        assert_eq!(land_bases(&w, 1, 0, 2), bases(&w, 1, 0), "the other one has no tower yet");
        alloc_building(&mut w, 2, 55, 55, 46);
        assert_eq!(land_bases(&w, 1, 0, 2), vec![(55, 55)]);
    }
}
