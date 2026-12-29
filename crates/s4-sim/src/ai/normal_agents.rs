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
/// Ticks between two rounds of filling and releasing towers, about five minutes of game time.
const GARRISON_PERIOD: u32 = 4200;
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

/// A retreating gardener this close to its tower stays where it is.
const REFUGE_RADIUS: i32 = 6;

/// Checks to wait for the last gardeners to get home before those already there are dismissed.
const CHECKS_BEFORE_PARTIAL_DISMISS: i32 = 60;

/// Military buildings (small tower, large tower, castle).
const TOWERS: [i32; 3] = [46, 47, 48];

/// Free carriers (above the reserved minimum) left alone before any gardener is recruited.
const FREE_CARRIER_RESERVE: i32 = 10;

/// Keep a target for this long (same as `pioneers`'s 0x578) before rotating to the next area.
const GARDENER_TARGET_HOLD: u32 = 0x578;

/// Consecutive clean checks before recalling and converting gardeners back to carriers.
const CLEAN_CHECKS_BEFORE_DISMISS: i32 = 5;

/// Extra safety buffer outside the Dark Temple / Fortress aura radius (max aura is 24 tiles).
const AURA_SAFETY_MARGIN: i32 = 4;

/// Sleep delay on maps with neither a Dark Tribe player nor any dark land (cost 1).
const IDLE_NO_DARK_DELAY: u32 = 10_000;

/// Sleep delay when Dark Tribe is present on the map, but there is nothing to do.
const IDLE_CLEAN_DELAY: u32 = 100;

/// Maximum gardeners requested per `SetSpecialistWish` batch to avoid draining carriers at once.
const MAX_RECRUIT_BATCH: i32 = 5;

/// Minimum soldiers kept in a guarding `kind::SQUAD` when borrowing escort soldiers.
const MIN_SQUAD_KEEP: i32 = 5;

/// Layout of `agent.extra`: `[asleep (-1), clean_checks, last_work_order_tick, under_threat,
/// helping_ally, group0(x,y,tick), group1(...), group2(...)]`, followed by the tick of the last
/// garrison round and one `(building, earlier bow wish)` pair for every filled tower.
/// Not written to chunk 150: a loaded game starts with none, and a running campaign is recognised
/// by the members of the gardener reservoir.
const EXTRA_HELPING: usize = 4;
const EXTRA_GROUPS: usize = 5;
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

/// A walkable dark node on `sector` that the gardeners should clear: own land of a settlement,
/// outside the auras.
fn workable(world: &World, p: u8, x: i32, y: i32, sector: u16, zones: &[(i32, i32, i32)]) -> bool {
    let Some(n) = world.grid.checked_index(x, y) else { return false };
    let f = world.layers.flags[n];
    f & 4 != 0
        && f & 1 == 0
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

/// Where a gardener at `from` hides: the nearest own or allied tower on `sector`, preferably one
/// with no threat at it, else the sector's anchor.
fn refuge(world: &World, p: u8, s: u8, sector: u16, from: (i32, i32), threats: &[(i32, i32)]) -> (i32, i32) {
    let team = world.alliances.team(p);
    let distance = |a: (i32, i32), b: (i32, i32)| crate::spiral::grid_distance(a.0 - b.0, a.1 - b.1);
    (1..=8u8)
        .filter(|&q| q == p || (team != 0 && world.alliances.team(q) == team))
        .flat_map(|q| towers(world, q))
        .filter(|&(x, y)| super::sector::sector_at(world, x, y) == sector)
        .min_by_key(|&t| (threats.iter().any(|&e| distance(t, e) <= ENGAGE_RADIUS), distance(from, t)))
        .unwrap_or_else(|| super::sector::anchor(world, p, s))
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

/// Whether there is still a workable dark node within radius 8 of `(x, y)`.
fn target_still_valid(world: &World, p: u8, x: i32, y: i32, sector: u16, zones: &[(i32, i32, i32)]) -> bool {
    !in_dark_aura(zones, x, y) && (0..=crate::spiral::last(8)).any(|k| workable(world, p, x + crate::spiral::dx(k), y + crate::spiral::dy(k), sector, zones))
}

/// True when a settlement of `ally` comes within `NEIGHBOUR_DISTANCE` of an own one on `sector`
/// (the same landmass).
fn is_neighbour(world: &World, p: u8, ally: u8, sector: u16) -> bool {
    let side = (world.grid.size() >> 4) as i32;
    let has = |sx: i32, sy: i32, q: u8| world.tiling.owner_bits(sx, sy)[0] & crate::alliances::player_bit(q) as u8 != 0;
    let settled = |x: i32, y: i32, q: u8| {
        world.grid.checked_index(x, y).is_some_and(|n| world.tiling.owner_of(n) == q && world.tiling.sector_of(n) == sector && has_active_economy(world, q, world.tiling.eco_sector_of(n)))
    };
    let near_own = |x: i32, y: i32| [(1, 0), (1, 1), (0, 1), (-1, 0), (-1, -1), (0, -1)].iter().any(|&(dx, dy)| (1..=NEIGHBOUR_DISTANCE).any(|k| settled(x + dx * k, y + dy * k, p)));
    // Only the ally's cells with own land in or next to them need a look at their nodes.
    (0..side).flat_map(|sy| (0..side).map(move |sx| (sx, sy))).any(|(sx, sy)| {
        has(sx, sy, ally)
            && (-1..=1).any(|dy| (-1..=1).any(|dx| has(sx + dx, sy + dy, p)))
            && (sy << 4..(sy << 4) + 16).any(|y| (sx << 4..(sx << 4) + 16).any(|x| settled(x, y, ally) && near_own(x, y)))
    })
}

fn neighbour_allies(world: &World, p: u8, sector: u16) -> Vec<u8> {
    let team = world.alliances.team(p);
    (1..=8u8).filter(|&q| q != p && team != 0 && world.alliances.team(q) == team && world.race_of(q) != 3 && is_neighbour(world, p, q, sector)).collect()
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

fn ensure_gardeners_and_tools(world: &mut World, p: u8, eco: u16, target: i32) {
    if eco == 0 || world.economy.owner(eco) != p {
        return;
    }
    let Some(spec_idx) = crate::eco::SPECIALISTS.iter().position(|&k| k == GARDENER) else { return };
    let existing = crate::eco::number_of_settlers(world, p, GARDENER);
    let Some(e) = world.economy.get(eco) else { return };
    let pending = i32::from(e.specialist_wish[spec_idx]).max(0);
    // Diggers, builders and a comfortable stock of carriers come first.
    let spare = i32::from(e.settlers[1]) - i32::from(e.carriers_with_job_order) - i32::from(e.min_carrier) - FREE_CARRIER_RESERVE;
    if spare <= 0 || e.worker_delta.iter().any(|&d| d > 0) {
        if pending > 0 {
            super::send(world, 5039, p, ((eco as u32) << 16) | GARDENER as u32, 0);
        }
        return;
    }
    // Gardeners still to be made; those already wished for are still waiting for their shovels.
    let wanted = (target - existing).clamp(0, MAX_RECRUIT_BATCH).min(spare);
    if wanted <= 0 {
        return;
    }
    let tool = world.rules.settler_tool(world.race_of(p), GARDENER);
    if tool != 0 {
        let offered = offered_good(world, eco, tool);
        let ordered = world.economy.get(eco).and_then(|e| e.tools.iter().position(|&g| g == tool).map(|i| i32::from(e.tool_orders[i]))).unwrap_or(0);
        let need_tools = wanted - offered - ordered;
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

/// Hostile Dark Tribe units of `kinds` on the sector that are on or near the land of `land`, or
/// close to one of `gardeners`. Those still inside their temple's aura are left alone.
fn dark_threats(world: &World, p: u8, land: u8, sector: u16, kinds: &[u16], gardeners: &[u16], zones: &[(i32, i32, i32)]) -> Vec<(i32, i32)> {
    let guarded: Vec<_> = gardeners.iter().filter_map(|&m| world.entities.by_index(m as u32).map(|e| (e.x(), e.y()))).collect();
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
                let close = super::squads::near_own_land(world, land, x, y) >= 0 || guarded.iter().any(|&(gx, gy)| crate::spiral::grid_distance(x - gx, y - gy) <= GARDENER_THREAT_RADIUS);
                if close && !in_dark_aura(zones, x, y) {
                    threats.push((x, y));
                }
            }
        }
    }
    threats
}

/// Sends the whole defence force after the threat nearest to the anchor, as one body: the soldiers
/// first close up on the foremost one, and too small a force waits at home for more.
fn strike(world: &mut World, p: u8, s: u8, threats: &[(i32, i32)]) {
    let r = super::player::TfRef::Force(p, s, super::sector::force::DARK_DEFENCE);
    let (ax, ay) = super::sector::anchor(world, p, s);
    let distance = |a: (i32, i32), b: (i32, i32)| crate::spiral::grid_distance(a.0 - b.0, a.1 - b.1);
    let Some(&target) = threats.iter().min_by_key(|&&t| distance(t, (ax, ay))) else { return };
    let force: Vec<(u16, (i32, i32))> = super::taskforce::members(world, r).into_iter().filter_map(|m| world.entities.by_index(m as u32).map(|e| (m, (e.x(), e.y())))).collect();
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
/// `GARRISON_PERIOD`; `reasons` is only asked then, and returns the test for one building.
fn fill_garrisons<W>(world: &mut World, p: u8, s: u8, now: u32, reasons: impl FnOnce(&World) -> W)
where
    W: Fn(&World, Garrison) -> bool,
{
    use crate::buildings::military;
    let (last, mut garrisons) = load_garrisons(world, p, s);
    if last.is_some_and(|last| now.wrapping_sub(last) < GARRISON_PERIOD) {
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
/// * While Dark Tribe units are on or near its land, gardeners stay home, none are recruited and
///   one force of at least `MIN_STRIKE_FORCE` soldiers (two per enemy unit) goes after them.
/// * With no dark land and no fighting of its own, it helps an ally whose settlement borders its
///   own on the same landmass: against Dark Tribe units when shamans are among them, else by
///   clearing the ally's dark land.
/// * Manned towers and castles with dark land within reach are filled with bowmen
///   (`garrison_bowmen`).
/// * Gardeners (type 50) go from slot 7 to reservoir 6; more are recruited (5039) when carriers
///   are plentiful and no diggers or builders are wanted, with shovels ordered when missing
///   (5033): 5, 10, 15, 20 or 30 by the number of dark 16×16 cells.
/// * Reservoir 0 holds two soldiers for each gardener; gardeners without them wait at home.
///   More than 10 active gardeners work in two or three groups. New work orders are given at
///   most every `WORK_ORDER_PERIOD` ticks.
/// * With nothing left to clear they walk home under escort and, after
///   `CLEAN_CHECKS_BEFORE_DISMISS` checks, become carriers again (5039 with a negative amount).
// TODO: Coordinate with eco/military AI to place towers near the Dark Tribe frontier when dark
// land encroaches on own territory.
pub fn gardeners(world: &mut World, p: u8, s: u8, now: u32) -> u32 {
    use super::player::TfRef;
    use super::taskforce as tfs;
    let mut extra = load_gardener_extra(world, p, s);
    let r_gar = TfRef::Force(p, s, super::sector::force::GARDENERS);
    let r_esc = TfRef::Force(p, s, super::sector::force::DARK_DEFENCE);
    prune_gardeners(world, p, s);
    if extra[0] != -1 {
        garrison_bowmen(world, p, s, now);
    }
    let campaign = tfs::count(world, r_gar) > 0;
    // Maps without Dark Tribe and dark land: look once, then sleep.
    if !campaign {
        if extra[0] == -1 {
            return (IDLE_NO_DARK_DELAY << 12) | 1;
        }
        // Awake as long as towers are filled, so that they get their earlier wish back.
        if !has_dark_content(world) && load_garrisons(world, p, s).1.is_empty() {
            return_defence_to_slots(world, p, s);
            extra = [0; EXTRA_LEN];
            extra[0] = -1;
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

    // Enemy units first: gardeners retreat and the soldiers attack together.
    let gar_members = tfs::members(world, r_gar);
    // Map scripts may forbid the defence; gardeners which already work then walk home and are
    // dismissed, as when nothing is left to clear.
    let defends = world.ai.vars.is_on(p, switch::DEFEND_AGAINST_DARK_TRIBE);
    let mut threats = if defends { dark_threats(world, p, p, sector, &DARK_UNITS, &gar_members, &zones) } else { Vec::new() };
    // Without dark land or fighting of its own, the player helps a neighbouring ally.
    let mut land = p;
    let bases = bases(world, p, s);
    let mut safe_targets = if defends { dark_targets(world, p, sector, &bases, &zones) } else { Vec::new() };
    let was_helping = extra[EXTRA_HELPING] != 0;
    extra[EXTRA_HELPING] = 0;
    // Help is started only with coal and iron in stock and soldiers to spare; once under way it
    // goes on as long as the soldiers suffice.
    let helps = world.ai.vars.is_on(p, switch::HELP_ALLIES_AGAINST_DARK_TRIBE);
    if helps && threats.is_empty() && safe_targets.is_empty() && !busy_fighting(world, p, s) && (was_helping || economy_can_spare_help(world, p)) {
        let allies = neighbour_allies(world, p, sector);
        let soldiers = available_escort(world, p, s) - if was_helping { 0 } else { HELP_SPARE_SOLDIERS };
        if let Some(&ally) = allies.iter().find(|&&q| !dark_threats(world, p, q, sector, &[SHAMAN], &[], &zones).is_empty()) {
            let enemies = dark_threats(world, p, ally, sector, &DARK_UNITS, &[], &zones);
            if soldiers >= (2 * enemies.len() as i32).max(MIN_STRIKE_FORCE) {
                threats = enemies;
                extra[EXTRA_HELPING] = 1;
            }
        } else if soldiers >= MIN_STRIKE_FORCE
            && (was_helping || crate::eco::number_of_settlers(world, p, GARDENER) > 0 || offered_good(world, anchor_eco, world.rules.settler_tool(world.race_of(p), GARDENER)) >= HELP_SPARE_SHOVELS)
            && let Some((ally, targets)) = allies.iter().map(|&q| (q, dark_targets(world, q, sector, &land_bases(world, p, s, q), &zones))).find(|(_, t)| !t.is_empty())
        {
            (land, safe_targets) = (ally, targets);
            extra[EXTRA_HELPING] = 1;
        }
    }
    if !threats.is_empty() {
        let just_started = extra[3] == 0;
        if owns_eco && wish > 0 {
            super::send(world, 5039, p, wish_target, 0);
        }
        for m in gar_members {
            let Some(pos) = world.entities.by_index(m as u32).map(|e| e.pos) else { continue };
            let (x, y) = refuge(world, p, s, sector, (pos.x(), pos.y()), &threats);
            if crate::spiral::grid_distance(pos.x() - x, pos.y() - y) > REFUGE_RADIUS && (just_started || idle(world, m)) {
                super::taskforce::move_entity(world, m, x, y, false);
            }
        }
        let desired = (2 * threats.len() as i32).max(MIN_STRIKE_FORCE).max(2 * tfs::count(world, r_gar).min(MAX_GARDENERS));
        fill_dark_defence(world, p, s, desired);
        strike(world, p, s, &threats);
        extra[1] = 0;
        let helping = extra[EXTRA_HELPING];
        extra[2..].fill(0);
        extra[3] = 1;
        extra[EXTRA_HELPING] = helping;
        store_gardener_extra(world, p, s, extra);
        return THREAT_CHECK_DELAY << 12;
    }
    extra[3] = 0;


    // Gardeners just made join the others, also on the way home.
    if campaign || !safe_targets.is_empty() {
        for m in tfs::members(world, TfRef::Slot(p, s, 7)) {
            if world.entities.by_index(m as u32).is_some_and(|e| e.kind == GARDENER) {
                super::player::add_to(world, m, r_gar);
            }
        }
    }

    // Nothing left to clear: walk the gardeners home under escort, then dismiss them.
    if safe_targets.is_empty() {
        extra[EXTRA_GROUPS..].fill(0);
        extra[2] = 0;
        if owns_eco && wish > 0 {
            super::send(world, 5039, p, wish_target, 0);
        }
        if !campaign {
            return_defence_to_slots(world, p, s);
            extra[1] = 0;
            store_gardener_extra(world, p, s, extra);
            return (IDLE_CLEAN_DELAY << 12) | 1;
        }
        extra[1] = extra[1].saturating_add(1);
        let (mut on_eco, mut away) = (0, 0);
        for m in tfs::members(world, r_gar) {
            let Some(pos) = world.entities.by_index(m as u32).map(|e| e.pos) else { continue };
            if at_home(world, pos.x(), pos.y()) {
                on_eco += 1;
            } else {
                away += 1;
                // Stragglers are sent again now and then, in case they stopped to work.
                if extra[1] % 3 == 1 || idle(world, m) {
                    super::taskforce::move_entity(world, m, ax, ay, false);
                }
            }
        }
        if let Some(lead) = tfs::first_pos(world, r_gar) {
            for m in tfs::members(world, r_esc) {
                let far = world.entities.by_index(m as u32).is_some_and(|e| crate::spiral::grid_distance(e.x() - lead.x(), e.y() - lead.y()) > ESCORT_RADIUS);
                if far {
                    super::taskforce::move_entity(world, m, lead.x(), lead.y(), true);
                }
            }
        }
        // All are dismissed together, unless some cannot make it home for a long time.
        let ready = extra[1] >= CHECKS_BEFORE_PARTIAL_DISMISS || (away == 0 && extra[1] >= CLEAN_CHECKS_BEFORE_DISMISS);
        if ready && owns_eco && wish == 0 && on_eco > 0 {
            super::send(world, 5039, p, wish_target, (-on_eco) as u32);
        }
        store_gardener_extra(world, p, s, extra);
        return 0;
    }

    // Dark land on own territory, or on a neighbouring ally's.
    extra[1] = 0;
    // Never more gardeners than the soldiers can guard two to one.
    let target_gardeners = desired_gardeners(safe_targets.len()).min(available_escort(world, p, s) / 2);
    ensure_gardeners_and_tools(world, p, anchor_eco, target_gardeners);
    let gar_members = tfs::members(world, r_gar);
    let desired_escort = 2 * (gar_members.len() as i32).min(MAX_GARDENERS);
    fill_dark_defence(world, p, s, desired_escort);
    for m in tfs::members(world, r_esc).into_iter().skip(desired_escort as usize) {
        let wt = world.entities.by_index(m as u32).map_or(0, |e| e.flags & 0xf) as u8;
        super::player::add_to(world, m, TfRef::Slot(p, s, wt));
    }
    let active = gar_members.len().min((tfs::count(world, r_esc) / 2) as usize).min(MAX_GARDENERS as usize);

    // Gardeners without guards wait at home.
    for &m in &gar_members[active..] {
        let Some(pos) = world.entities.by_index(m as u32).map(|e| e.pos) else { continue };
        if !at_home(world, pos.x(), pos.y()) && (idle(world, m) || super::squads::near_own_land(world, land, pos.x(), pos.y()) < 0) {
            super::taskforce::move_entity(world, m, ax, ay, false);
        }
    }
    if active == 0 {
        store_gardener_extra(world, p, s, extra);
        return 0;
    }

    let last_order = extra[2] as u32;
    let order_now = last_order == 0 || now >= last_order.wrapping_add(WORK_ORDER_PERIOD);
    if order_now {
        extra[2] = now as i32;
    }
    let groups = gardener_group_count(active);
    let mut group_targets = [(0i32, 0i32, false); MAX_GARDENER_GROUPS];
    for g in 0..groups {
        let base = EXTRA_GROUPS + g * 3;
        let (gx, gy, gt) = (extra[base], extra[base + 1], extra[base + 2] as u32);
        let keep = gx > 0 && gy > 0 && gt != 0 && now < gt.wrapping_add(GARDENER_TARGET_HOLD) && target_still_valid(world, land, gx, gy, sector, &zones);
        if keep || (!order_now && gx > 0) {
            group_targets[g] = (gx, gy, true);
        } else {
            let (nx, ny) = safe_targets[g % safe_targets.len()];
            extra[base] = nx;
            extra[base + 1] = ny;
            extra[base + 2] = now as i32;
            group_targets[g] = (nx, ny, false);
        }
    }
    store_gardener_extra(world, p, s, extra);

    // Send each group to its target; pull back any that drifted too far or towards an aura.
    let unsafe_place = |world: &World, x: i32, y: i32| super::squads::near_own_land(world, land, x, y) < 0 || in_dark_aura(&zones, x, y);
    let mut group_lead = [None; MAX_GARDENER_GROUPS];
    for (i, &m) in gar_members[..active].iter().enumerate() {
        let g = i % groups;
        let (tx, ty, kept) = group_targets[g];
        let pos = world.entities.by_index(m as u32).map(|e| e.pos);
        if group_lead[g].is_none() {
            group_lead[g] = pos;
        }
        let drifted = pos.is_some_and(|q| unsafe_place(world, q.x(), q.y())) || gardener_spot(world, m).is_some_and(|(x, y)| unsafe_place(world, x, y));
        if !kept || drifted || (order_now && idle(world, m)) {
            set_info_tick(world, m, now);
            super::taskforce::move_entity(world, m, tx, ty, true);
        }
    }

    // Each escort soldier guards one group.
    for (i, m) in tfs::members(world, r_esc).into_iter().enumerate() {
        let g = i % groups;
        let (tx, ty, kept) = group_targets[g];
        let (gx, gy) = match group_lead[g] {
            Some(lead) if !unsafe_place(world, lead.x(), lead.y()) => (lead.x(), lead.y()),
            _ => (tx, ty),
        };
        let Some(pos) = world.entities.by_index(m as u32).map(|e| e.pos) else { continue };
        let in_aura = in_dark_aura(&zones, pos.x(), pos.y());
        if !kept || in_aura || crate::spiral::grid_distance(pos.x() - gx, pos.y() - gy) > ESCORT_RADIUS {
            super::taskforce::move_entity(world, m, gx, gy, !in_aura);
        }
    }
    0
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
        garrison_bowmen(&mut w, 1, 0, 100 + GARRISON_PERIOD - 1);
        assert_eq!(bow_wish(&w, tower), 0);
        garrison_bowmen(&mut w, 1, 0, 100 + GARRISON_PERIOD);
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
        garrison_bowmen(&mut w, 1, 0, 100 + GARRISON_PERIOD);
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
        garrison_bowmen(&mut w, 1, 0, GARRISON_PERIOD);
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
        garrison_bowmen(&mut w, 1, 0, 100 + GARRISON_PERIOD);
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
        for i in 0..CLEAN_CHECKS_BEFORE_DISMISS {
            gardeners(&mut w, 1, 0, 200 + (i as u32) * 100);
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
        assert_eq!(gardeners(&mut w, 1, 0, 100), THREAT_CHECK_DELAY << 12);
        let force = TfRef::Force(1, 0, super::super::sector::force::DARK_DEFENCE);
        assert_eq!(super::super::taskforce::count(&w, force), MIN_STRIKE_FORCE);
        assert!(!w.ai.orders.iter().any(|o| o.kind == 5039 || o.kind == 5033), "nothing is recruited under threat");
        // With the shaman gone, the gardening starts.
        w.entities.by_index_mut(u32::from(shaman)).unwrap().flags = 0;
        gardeners(&mut w, 1, 0, 200);
        assert!(w.ai.orders.iter().any(|o| o.kind == 5039));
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
        let extra = load_gardener_extra(&w, 1, 0);
        assert_eq!((extra[EXTRA_GROUPS], extra[EXTRA_GROUPS + 1]), (0, 0), "no group was given a target");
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
        for i in 0..=CLEAN_CHECKS_BEFORE_DISMISS {
            gardeners(&mut w, 1, 0, 100 + i as u32 * 300);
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
            gardeners(&mut w, 1, 0, 100);
            let force = TfRef::Force(1, 0, super::super::sector::force::DARK_DEFENCE);
            assert_eq!(super::super::taskforce::count(&w, force), soldiers, "ally from {ally_from}");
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
        assert_eq!(refuge(&w, 1, 0, 1, (45, 45), &[]), (50, 50));
        assert_eq!(refuge(&w, 1, 0, 1, (45, 45), &[(52, 52)]), (20, 20));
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
        for k in 0..10 {
            gardeners(&mut w, 1, 0, 100 * k);
        }
        assert!(!dismissed(&w), "one is still away");
        w.entities.by_index_mut(u32::from(gardeners_at[1])).unwrap().pos = Y16X16::pack(12, 10);
        gardeners(&mut w, 1, 0, 1100);
        assert!(dismissed(&w));
    }

    #[test]
    fn an_allys_dark_land_is_cleared_from_the_allys_towers() {
        let mut w = world_with_ally(34);
        alloc_building(&mut w, 1, 10, 10, 46);
        assert_eq!(land_bases(&w, 1, 0, 3), bases(&w, 1, 0), "the ally has no tower yet");
        alloc_building(&mut w, 3, 55, 55, 46);
        assert_eq!(land_bases(&w, 1, 0, 3), vec![(55, 55)]);
    }
}
