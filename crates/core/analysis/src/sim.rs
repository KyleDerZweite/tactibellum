//! Deterministic 2D fight simulator.
//!
//! Each board unit becomes one to three [`SimSquad`] groups spread over its footprint. Groups
//! lock onto the nearest enemy they can hit, walk into range and fire on a fixed timestep.
//! Projectiles take time to arrive, splash hits every group it reaches, and losing a tower
//! cripples its whole side for a while. All decisions of a tick use the state at its start, so
//! the result does not depend on which player is listed first.
//!
//! [`setup`] builds the battle from a round snapshot and [`effects`] holds the combat values the
//! patch catalog lacks. Left out on purpose: pathing, collisions, unit turning, and mechanics
//! that did not improve round-winner accuracy on recorded matches (`tb-tools eval-sim`).

mod effects;
mod setup;
pub mod terrain;

use tb_domain::catalog::UnitReferenceData;
use tb_domain::{PatchData, RoundSnapshot};

use effects::SimEffects;

/// Seconds between checks whether a closer enemy than the one being chased exists.
const RETARGET_SECONDS: f64 = 1.0;

/// Losing a tower weakens its side for this long: slower, weaker and more vulnerable.
const TOWER_LOSS_SECONDS: f64 = 9.0;
const TOWER_LOSS_SPEED: f64 = 0.2;
const TOWER_LOSS_DAMAGE: f64 = 0.1;
const TOWER_LOSS_DAMAGE_TAKEN: f64 = 1.5;

const SENTRY_TRIGGER: f64 = 120.0;
const SENTRY_RADIUS: f64 = 40.0;
const SENTRY_DAMAGE: f64 = 5_000.0;
const SENTRY_MISSILE_SPEED: f64 = 65.0;
const SENTRY_MISSILE_HEIGHT: f64 = 60.0;

/// Radius within which a Missile Interceptor negates incoming missile strikes.
const INTERCEPTOR_RADIUS: f64 = 80.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimConfig {
    pub dt: f64,
    pub max_seconds: f64,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            dt: 0.4,
            max_seconds: 120.0,
        }
    }
}

/// A group of identical units sharing one position, or a tower.
#[derive(Debug, Clone, PartialEq)]
pub struct SimSquad {
    pub unit_id: String,
    /// 0 or 1.
    pub side: usize,
    pub level: u8,
    pub x: f64,
    pub y: f64,
    pub members: u32,
    pub members_alive: u32,
    pub hp_per_member: f64,
    pub current_lead_hp: f64,
    /// Damage per hit on ground and air targets.
    pub damage: f64,
    pub air_damage: f64,
    pub attack_interval: f64,
    pub range: f64,
    /// Extra range against air targets.
    pub air_range: f64,
    pub speed: f64,
    pub splash_radius: f64,
    /// Footprint area each member of this group occupies.
    pub area_per_member: f64,
    /// Radius of one member.
    pub radius: f64,
    /// Radius around the center that the group's members occupy.
    pub extent: f64,
    /// Projectiles per attack.
    pub shots: u32,
    /// Radius in which a volley scatters around its target.
    pub spread: f64,
    /// Zero for an instant hit.
    pub projectile_speed: f64,
    /// Whether projectiles follow a moving target.
    pub homing: bool,
    /// A beam whose damage ramps up while it stays on one target.
    pub beam: bool,
    pub melee: bool,
    /// Flat damage reduction per incoming hit.
    pub armor: f64,
    pub is_air: bool,
    pub can_target_air: bool,
    pub can_target_ground: bool,
    /// Towers draw fire but do not keep their side in the fight.
    pub is_tower: bool,
    pub cooldown: f64,
    /// Seconds into the fight before the group acts.
    pub active_from: f64,
    /// Index of the locked enemy group.
    pub target: Option<usize>,
    /// How long a beam has burned its current target.
    pub beam_seconds: f64,
    /// Living members of the target last tick; a kill resets a beam.
    pub target_members: u32,
    /// Supply value of the full group.
    pub value: f64,
    /// Shared ID across split groups of a squad whose death immediately loses the round.
    pub dominion_squad: Option<u32>,
}

impl SimSquad {
    pub fn alive(&self) -> bool {
        self.members_alive > 0
    }

    fn can_hit(&self, target: &SimSquad) -> bool {
        if target.is_air {
            self.can_target_air
        } else {
            self.can_target_ground
        }
    }

    #[inline]
    fn distance_sq(&self, other: &SimSquad) -> f64 {
        let dx = other.x - self.x;
        let dy = other.y - self.y;
        dx * dx + dy * dy
    }

    #[inline]
    fn distance(&self, other: &SimSquad) -> f64 {
        self.distance_sq(other).sqrt()
    }

    fn reach(&self, target: &SimSquad, experimental: bool) -> f64 {
        self.range
            + if target.is_air { self.air_range } else { 0.0 }
            + if experimental {
                self.radius + target.radius
            } else {
                0.0
            }
    }

    /// Members of this group a blast at `distance` from its center hits. `direct` means it was
    /// aimed at this group and so hits at least one.
    fn splash_hits(&self, splash_radius: f64, distance: f64, direct: bool) -> u32 {
        let radius = splash_radius + self.radius;
        if !self.alive() || distance > radius + self.extent {
            return 0;
        }
        // The share of the blast that overlaps the group.
        let overlap = if self.extent > 0.0 {
            ((radius + self.extent - distance) / (2.0 * radius.min(self.extent))).min(1.0)
        } else {
            1.0
        };
        let covered = if radius * radius < self.area_per_member {
            1.0
        } else {
            std::f64::consts::PI * radius * radius / self.area_per_member * overlap
        };
        let least = u32::from(direct || distance < radius);
        (covered as u32).clamp(least, self.members_alive)
    }

    fn remaining_value(&self) -> f64 {
        let hp = f64::from(self.members_alive.saturating_sub(1)) * self.hp_per_member
            + if self.alive() {
                self.current_lead_hp
            } else {
                0.0
            };
        self.value * hp / (f64::from(self.members) * self.hp_per_member)
    }

    /// Apply `hits` hits of `damage` each. Overkill on one member is lost.
    #[inline]
    fn take(&mut self, damage: f64, hits: u32) {
        if damage <= 0.0 || hits == 0 || !self.alive() {
            return;
        }
        let per_hit = (damage - self.armor).max(1.0);
        if per_hit >= self.hp_per_member {
            // Every hit kills one member outright.
            let killed = hits.min(self.members_alive);
            self.members_alive -= killed;
            self.current_lead_hp = self.hp_per_member;
            return;
        }
        for _ in 0..hits {
            if !self.alive() {
                return;
            }
            self.current_lead_hp -= per_hit;
            if self.current_lead_hp <= 0.0 {
                self.members_alive -= 1;
                self.current_lead_hp = self.hp_per_member;
            }
        }
    }

    /// Burn every living member for `damage`, pooled over the group.
    fn burn(&mut self, damage: f64) {
        let mut pool = f64::from(self.members_alive) * damage;
        while pool > 0.0 && self.alive() {
            let dealt = pool.min(self.current_lead_hp);
            pool -= dealt;
            self.current_lead_hp -= dealt;
            if self.current_lead_hp <= 0.0 {
                self.members_alive -= 1;
                self.current_lead_hp = self.hp_per_member;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SimOutcome {
    /// `None` for a mutual wipe or a timeout.
    pub winner: Option<usize>,
    pub elapsed_seconds: f64,
    pub p0_remaining_members: u32,
    pub p1_remaining_members: u32,
    pub p0_remaining_value: f64,
    pub p1_remaining_value: f64,
}

/// One or more identical projectiles in flight to the same point.
#[derive(Debug, Clone, PartialEq)]
struct Shot {
    lands_at: f64,
    /// The side being shot at.
    side: usize,
    target: usize,
    from: (f64, f64),
    to: (f64, f64),
    damage: f64,
    count: u32,
    splash_radius: f64,
    homing: bool,
    at_air: bool,
    melee: bool,
}

/// A dome that absorbs shots fired into it from outside.
#[derive(Debug, Clone, PartialEq)]
struct Barrier {
    x: f64,
    y: f64,
    radius: f64,
    energy: f64,
    active_from: f64,
}

impl Barrier {
    /// Whether `(x, y)` lies strictly inside the dome.
    #[inline]
    fn contains(&self, (x, y): (f64, f64)) -> bool {
        let dx = x - self.x;
        let dy = y - self.y;
        dx * dx + dy * dy < self.radius * self.radius
    }
}

/// A scheduled combat event. For burns, side identifies the caster.
#[derive(Debug, Clone, PartialEq)]
struct Event {
    at: f64,
    side: usize,
    kind: EventKind,
}

#[derive(Debug, Clone, PartialEq)]
enum EventKind {
    Strike {
        x: f64,
        y: f64,
        radius: f64,
        damage: f64,
        interceptable: bool,
    },
    Burn {
        effect: Option<terrain::EffectId>,
        x: f64,
        y: f64,
        radius: f64,
        damage_per_second: f64,
        until: f64,
    },
    Spawn(Box<SimSquad>),
}

/// Offset of shot `index` of `count` in an even pattern over a disk, instead of random scatter.
fn scatter(index: u32, count: u32, radius: f64) -> (f64, f64) {
    const GOLDEN_ANGLE: f64 = 2.399963;
    let r = radius * ((f64::from(index) + 0.5) / f64::from(count)).sqrt();
    let angle = f64::from(index) * GOLDEN_ANGLE;
    (r * angle.cos(), r * angle.sin())
}

/// A running fight between two sides.
#[derive(Debug, Clone, PartialEq)]
pub struct Battle {
    pub sides: [Vec<SimSquad>; 2],
    pub elapsed: f64,
    ticks: u32,
    terrain: terrain::Terrain,
    experimental: bool,
    shots: Vec<Shot>,
    barriers: [Vec<Barrier>; 2],
    /// Sentry missiles that have not fired yet.
    sentries: [Vec<(f64, f64)>; 2],
    /// Missile interceptors positioned on each side.
    interceptors: [Vec<(f64, f64)>; 2],
    /// Squad IDs equipped with a round-loss-on-death item (e.g. Dominion Core).
    dominion_squads: [Vec<u32>; 2],
    events: Vec<Event>,
    /// When each side recovers from its last tower loss.
    weak_until: [f64; 2],
}

/// What one group does in a tick besides shooting.
#[derive(Debug, Clone, Copy)]
struct Move {
    x: f64,
    y: f64,
    cooldown: f64,
    target: Option<usize>,
    beam_seconds: f64,
    target_members: u32,
}

impl Battle {
    pub fn new(p0: Vec<SimSquad>, p1: Vec<SimSquad>) -> Self {
        Self {
            sides: [p0, p1],
            elapsed: 0.0,
            ticks: 0,
            terrain: terrain::Terrain::default(),
            experimental: false,
            shots: Vec::new(),
            barriers: [Vec::new(), Vec::new()],
            sentries: [Vec::new(), Vec::new()],
            interceptors: [Vec::new(), Vec::new()],
            dominion_squads: [Vec::new(), Vec::new()],
            events: Vec::new(),
            weak_until: [0.0; 2],
        }
    }

    /// Includes expired effects so earlier events still have a resolvable source.
    pub fn terrain(&self) -> &terrain::Terrain {
        &self.terrain
    }

    fn dominion_lost(&self, side: usize) -> bool {
        self.dominion_squads[side].iter().any(|&id| {
            !self.sides[side]
                .iter()
                .any(|q| q.alive() && q.dominion_squad == Some(id))
        })
    }

    fn side_alive(&self, side: usize) -> bool {
        !self.dominion_lost(side) && self.sides[side].iter().any(|q| q.alive() && !q.is_tower)
    }

    pub fn finished(&self) -> bool {
        !self.side_alive(0) || !self.side_alive(1)
    }

    fn weakened(&self, side: usize) -> bool {
        self.elapsed < self.weak_until[side]
    }

    fn towers(&self, side: usize) -> usize {
        self.sides[side]
            .iter()
            .filter(|q| q.is_tower && q.alive())
            .count()
    }

    /// Nearest living enemy `squad` can hit (edge-to-edge); ties go to the lower index.
    fn target(&self, squad: &SimSquad) -> Option<usize> {
        let mut best: Option<(f64, usize)> = None;
        for (i, enemy) in self.sides[1 - squad.side].iter().enumerate() {
            if !enemy.alive() || !squad.can_hit(enemy) {
                continue;
            }
            // Subtracting `enemy.radius` orders targets by edge-to-edge distance
            // (`squad.radius` is constant across candidates).
            let edge_dist = if self.experimental {
                squad.distance(enemy) - enemy.radius
            } else {
                squad.distance_sq(enemy)
            };
            if best.is_none_or(|(b, _)| edge_dist < b) {
                best = Some((edge_dist, i));
            }
        }
        best.map(|(_, i)| i)
    }

    /// Active barrier of `side` between `from` and `to`.
    fn barrier(&self, side: usize, from: (f64, f64), to: (f64, f64)) -> Option<usize> {
        if self.barriers[side].is_empty() {
            return None;
        }
        self.barriers[side].iter().position(|b| {
            b.energy > 0.0 && b.active_from <= self.elapsed && b.contains(to) && !b.contains(from)
        })
    }

    /// Shots of `attacks` attacks by `squad` from `from` at `fire_at` on enemy `target`.
    #[allow(clippy::too_many_arguments)]
    fn fire(
        &self,
        squad: &SimSquad,
        from: (f64, f64),
        fire_at: f64,
        target: usize,
        attacks: u32,
        beam_seconds: f64,
        shots: &mut Vec<Shot>,
    ) {
        let side = 1 - squad.side;
        let shot_at = |target: usize, count: u32| {
            let enemy = &self.sides[side][target];
            let mut damage = if enemy.is_air {
                squad.air_damage
            } else {
                squad.damage
            };
            if squad.beam {
                damage = (damage * SimEffects::bundled().beam_factor(beam_seconds)).floor();
            }
            if self.weakened(squad.side) {
                damage *= TOWER_LOSS_DAMAGE;
            }
            let flight = if squad.projectile_speed > 0.0 && !self.experimental {
                squad.distance(enemy) / squad.projectile_speed
            } else if squad.projectile_speed > 0.0 {
                let dist = (enemy.x - from.0).hypot(enemy.y - from.1);
                let edge = (dist - squad.radius - enemy.radius).max(0.0);
                edge / squad.projectile_speed
            } else {
                0.0
            };
            Shot {
                lands_at: fire_at + flight,
                side,
                target,
                from,
                to: (enemy.x, enemy.y),
                damage,
                count,
                splash_radius: squad.splash_radius,
                homing: squad.homing,
                at_air: enemy.is_air,
                melee: squad.melee,
            }
        };
        let count = squad.members_alive * squad.shots * attacks;
        if squad.spread > 0.0 && squad.splash_radius > 0.0 && count > 1 {
            let aimed = shot_at(target, 1);
            shots.extend((0..count).map(|i| {
                let (dx, dy) = scatter(i, count, squad.spread);
                Shot {
                    to: (aimed.to.0 + dx, aimed.to.1 + dy),
                    ..aimed.clone()
                }
            }));
        } else {
            shots.push(shot_at(target, count));
        }
    }

    /// Fire every attack due within `[fire_start, dt]` from `from`, updating `next`.
    #[allow(clippy::too_many_arguments)]
    fn attack_window(
        &self,
        squad: &SimSquad,
        from: (f64, f64),
        target: usize,
        fire_start: f64,
        dt: f64,
        next: &mut Move,
        shots: &mut Vec<Shot>,
    ) {
        let rem_dt = (dt - fire_start).max(0.0);
        let cd_at_start = (squad.cooldown - fire_start).max(0.0);
        if !self.experimental || (!squad.beam && squad.projectile_speed <= 0.0) {
            next.cooldown = cd_at_start - rem_dt;
            let mut attacks = 0;
            // The tolerance keeps rounding from delaying an attack by a whole tick.
            while next.cooldown <= 1e-9 {
                next.cooldown += squad.attack_interval;
                attacks += 1;
            }
            if attacks > 0 {
                self.fire(
                    squad,
                    from,
                    self.elapsed + fire_start,
                    target,
                    attacks,
                    next.beam_seconds,
                    shots,
                );
            }
        } else {
            let mut offset = fire_start + cd_at_start;
            while offset <= dt + 1e-9 {
                let beam_at = next.beam_seconds + (offset - fire_start);
                self.fire(
                    squad,
                    from,
                    self.elapsed + offset,
                    target,
                    1,
                    beam_at,
                    shots,
                );
                offset += squad.attack_interval;
            }
            next.cooldown = (offset - dt).max(0.0);
        }
        next.beam_seconds += rem_dt;
    }

    /// Decide what group `index` of `side` does this tick.
    fn act(&self, side: usize, index: usize, dt: f64, shots: &mut Vec<Shot>) -> Move {
        let squad = &self.sides[side][index];
        let mut next = Move {
            x: squad.x,
            y: squad.y,
            cooldown: (squad.cooldown - dt).max(0.0),
            target: None,
            beam_seconds: 0.0,
            target_members: 0,
        };
        if !squad.alive() || squad.is_tower || self.elapsed < squad.active_from {
            return next;
        }
        let enemies = &self.sides[1 - side];
        let in_range = |enemy: &SimSquad| {
            let reach = squad.reach(enemy, self.experimental);
            squad.distance_sq(enemy) <= reach * reach
        };
        // Groups look for a closer enemy in turn, not all in the same tick.
        let every = (RETARGET_SECONDS / dt).round().max(1.0) as u32;
        let may_switch = (self.ticks + index as u32).is_multiple_of(every);
        next.target = squad
            .target
            .filter(|&t| {
                enemies.get(t).is_some_and(|enemy| {
                    enemy.alive() && squad.can_hit(enemy) && (!may_switch || in_range(enemy))
                })
            })
            .or_else(|| self.target(squad));
        let Some(target) = next.target else {
            return next;
        };
        let enemy = &enemies[target];
        next.target_members = enemy.members_alive;
        if squad.target == next.target && squad.target_members == enemy.members_alive {
            next.beam_seconds = squad.beam_seconds;
        }
        if in_range(enemy) {
            // Fire every attack that falls due within this tick, so intervals shorter than
            // `dt` keep their full rate.
            self.attack_window(squad, (squad.x, squad.y), target, 0.0, dt, &mut next, shots);
        } else {
            let mut move_speed = squad.speed;
            if self.weakened(side) {
                move_speed *= TOWER_LOSS_SPEED;
            }
            let max_step = move_speed * dt;
            let (dx, dy) = (enemy.x - squad.x, enemy.y - squad.y);
            let distance = (dx * dx + dy * dy).sqrt().max(1e-9);
            // Slightly past the edge, so that rounding cannot leave the group short of it.
            let wanted = (distance - squad.reach(enemy, self.experimental) * 0.999).max(0.0);
            let step = max_step.min(wanted);
            next.x += dx / distance * step;
            next.y += dy / distance * step;
            if self.experimental && move_speed > 0.0 && wanted < max_step {
                // Reached attack range mid-tick; spend the remaining time firing.
                let move_dt = wanted / move_speed;
                self.attack_window(
                    squad,
                    (next.x, next.y),
                    target,
                    move_dt,
                    dt,
                    &mut next,
                    shots,
                );
            }
        }
        next
    }

    /// Damage `side` at a point: every group in the blast, or only `target` without splash.
    /// `at_air` limits it to air or ground.
    fn strike(
        &mut self,
        side: usize,
        target: Option<usize>,
        (x, y): (f64, f64),
        splash_radius: f64,
        (damage, count): (f64, u32),
        at_air: Option<bool>,
    ) {
        let taken = if self.weakened(side) {
            TOWER_LOSS_DAMAGE_TAKEN
        } else {
            1.0
        };
        if splash_radius <= 0.0 {
            if let Some(i) = target {
                let squad = &mut self.sides[side][i];
                if squad.alive() {
                    let factor = if squad.is_tower { 1.0 } else { taken };
                    squad.take(damage * factor, count);
                }
            }
            return;
        }
        for (i, squad) in self.sides[side].iter_mut().enumerate() {
            if !squad.alive() || !at_air.is_none_or(|air| air == squad.is_air) {
                continue;
            }
            let max_r = splash_radius + squad.radius + squad.extent;
            let dx = squad.x - x;
            let dy = squad.y - y;
            let dist_sq = dx * dx + dy * dy;
            if dist_sq > max_r * max_r {
                continue;
            }
            let direct = target == Some(i);
            let hits = squad.splash_hits(splash_radius, dist_sq.sqrt(), direct);
            if hits > 0 {
                let factor = if squad.is_tower { 1.0 } else { taken };
                squad.take(damage * factor, hits * count);
            }
        }
    }

    fn land(&mut self, shot: Shot) {
        let target = &self.sides[shot.side][shot.target];
        let alive = target.alive();
        if !alive && shot.splash_radius <= 0.0 {
            return;
        }
        let at = if shot.homing && alive {
            (target.x, target.y)
        } else {
            shot.to
        };
        if !shot.melee
            && let Some(i) = self.barrier(shot.side, shot.from, at)
        {
            self.barriers[shot.side][i].energy -= shot.damage * f64::from(shot.count);
            return;
        }
        self.strike(
            shot.side,
            alive.then_some(shot.target),
            at,
            shot.splash_radius,
            (shot.damage, shot.count),
            Some(shot.at_air),
        );
    }

    /// Advance one fixed timestep.
    pub fn step(&mut self, dt: f64) {
        let mut shots = std::mem::take(&mut self.shots);
        let moves = [0, 1].map(|side| {
            (0..self.sides[side].len())
                .map(|i| self.act(side, i, dt, &mut shots))
                .collect::<Vec<_>>()
        });
        for (squads, moves) in self.sides.iter_mut().zip(moves) {
            for (squad, next) in squads.iter_mut().zip(moves) {
                squad.x = next.x;
                squad.y = next.y;
                squad.cooldown = next.cooldown;
                squad.target = next.target;
                squad.beam_seconds = next.beam_seconds;
                squad.target_members = next.target_members;
            }
        }
        self.elapsed += dt;
        self.ticks += 1;
        self.terrain.begin_tick();

        let towers = [self.towers(0), self.towers(1)];
        let (landing, flying) = shots.into_iter().partition(|shot| {
            shot.lands_at <= self.elapsed + if self.experimental { 1e-9 } else { 0.0 }
        });
        self.shots = flying;
        let landing: Vec<Shot> = landing;
        for shot in landing {
            self.land(shot);
        }
        if !self.events.is_empty() {
            self.run_events(dt);
        }
        if !self.sentries[0].is_empty() || !self.sentries[1].is_empty() {
            self.fire_sentries();
        }
        for (side, before) in towers.into_iter().enumerate() {
            let lost = before - self.towers(side);
            if lost > 0 {
                self.weak_until[side] =
                    self.weak_until[side].max(self.elapsed) + TOWER_LOSS_SECONDS * lost as f64;
            }
        }
    }

    fn run_events(&mut self, dt: f64) {
        let (due, later) = std::mem::take(&mut self.events)
            .into_iter()
            .partition(|e| e.at <= self.elapsed);
        self.events = later;
        let due: Vec<Event> = due;
        for Event { at, side, kind } in due {
            match kind {
                EventKind::Strike {
                    x,
                    y,
                    radius,
                    damage,
                    interceptable,
                } => {
                    if interceptable
                        && self.interceptors[side].iter().any(|&(ix, iy)| {
                            let dx = x - ix;
                            let dy = y - iy;
                            dx * dx + dy * dy <= INTERCEPTOR_RADIUS * INTERCEPTOR_RADIUS
                        })
                    {
                        continue;
                    }
                    let shield = self.barriers[side]
                        .iter_mut()
                        .find(|b| b.energy > 0.0 && b.contains((x, y)));
                    match shield {
                        Some(shield) => shield.energy -= damage,
                        None => self.strike(side, None, (x, y), radius, (damage, 1), None),
                    }
                }
                EventKind::Burn {
                    effect,
                    x,
                    y,
                    radius,
                    damage_per_second,
                    until,
                } => {
                    let id = effect.unwrap_or_else(|| {
                        self.terrain.create(
                            terrain::Kind::Fire,
                            side,
                            (x, y),
                            terrain::Source::Skill(100002),
                        )
                    });
                    for squad in self.sides.iter_mut().flatten() {
                        if !squad.is_air && !squad.is_tower && squad.alive() {
                            let dx = squad.x - x;
                            let dy = squad.y - y;
                            let r = radius + squad.radius;
                            if dx * dx + dy * dy < r * r {
                                squad.burn(damage_per_second * dt);
                            }
                        }
                    }
                    if self.elapsed < until {
                        self.events.push(Event {
                            at: at + dt,
                            side,
                            kind: EventKind::Burn {
                                effect: Some(id),
                                x,
                                y,
                                radius,
                                damage_per_second,
                                until,
                            },
                        });
                    } else {
                        self.terrain.remove(id, terrain::RemovalReason::Expired);
                    }
                }
                EventKind::Spawn(squad) => self.sides[side].push(*squad),
            }
        }
    }

    /// Launch every sentry missile with an enemy close enough.
    fn fire_sentries(&mut self) {
        for side in 0..2 {
            let foe = 1 - side;
            let (sides, events, now) = (&self.sides, &mut self.events, self.elapsed);
            self.sentries[side].retain(|&(mx, my)| {
                let nearest = sides[foe]
                    .iter()
                    .filter(|q| q.alive() && !q.is_tower)
                    .map(|q| ((q.x - mx).hypot(q.y - my) - q.radius, q))
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                let Some((distance, squad)) = nearest.filter(|(d, _)| *d < SENTRY_TRIGGER) else {
                    return true;
                };
                let path = distance.max(0.0).hypot(SENTRY_MISSILE_HEIGHT);
                events.push(Event {
                    at: now + path / SENTRY_MISSILE_SPEED,
                    side: foe,
                    kind: EventKind::Strike {
                        x: squad.x,
                        y: squad.y,
                        radius: SENTRY_RADIUS,
                        damage: SENTRY_DAMAGE,
                        interceptable: true,
                    },
                });
                false
            });
        }
    }

    pub fn run(&mut self, config: SimConfig) -> SimOutcome {
        let dt = config.dt.max(1e-3);
        while !self.finished() && self.elapsed + 1e-9 < config.max_seconds {
            self.step(dt);
        }
        self.outcome()
    }

    pub fn outcome(&self) -> SimOutcome {
        let winner = match (self.side_alive(0), self.side_alive(1)) {
            (true, false) => Some(0),
            (false, true) => Some(1),
            _ => None,
        };
        let units = |s: usize| self.sides[s].iter().filter(|q| !q.is_tower);
        let members = |s: usize| units(s).map(|q| q.members_alive).sum();
        let value = |s: usize| units(s).map(SimSquad::remaining_value).sum();
        SimOutcome {
            winner,
            elapsed_seconds: self.elapsed,
            p0_remaining_members: members(0),
            p1_remaining_members: members(1),
            p0_remaining_value: value(0),
            p1_remaining_value: value(1),
        }
    }
}

/// Simulate a round's fight. Side 0 is `p0_id`.
pub fn simulate_round(
    round: &RoundSnapshot,
    p0_id: &str,
    p1_id: &str,
    patch: &PatchData,
    refs: &UnitReferenceData,
    config: SimConfig,
) -> SimOutcome {
    setup::battle(round, [p0_id, p1_id], patch, refs).run(config)
}

/// Offline challenger with edge distances and sub-tick firing. Keep the
/// live surrogate on its training-time rules until validation supports a switch.
pub fn simulate_experimental_round(
    round: &RoundSnapshot,
    p0_id: &str,
    p1_id: &str,
    patch: &PatchData,
    refs: &UnitReferenceData,
    config: SimConfig,
) -> SimOutcome {
    let mut battle = setup::battle(round, [p0_id, p1_id], patch, refs);
    battle.experimental = true;
    battle.run(config)
}

#[cfg(test)]
mod tests;
