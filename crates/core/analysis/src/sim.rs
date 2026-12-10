//! Deterministic 2D fight simulator.
//!
//! Each board unit becomes one [`SimSquad`]. Squads lock onto the nearest enemy they can
//! hit, keep that target while it stays in range, walk into range and fire on a fixed timestep.
//! Splash hits as many members of the target as its radius covers at the target's
//! density. The lock is dropped when the target dies or leaves range. All shots of a tick are computed from the
//! state at the start of the tick and applied together, so the result does not depend on
//! which player is listed first.
//!
//! The model is deliberately coarse: no pathing, collisions, abilities, spells, towers or
//! officer cards. Members of a squad share one position.

use tb_domain::catalog::UnitReferenceData;
use tb_domain::{BoardUnit, PatchData, RoundSnapshot};

use crate::CompositionRole;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimConfig {
    pub dt: f64,
    pub max_seconds: f64,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            dt: 0.25,
            max_seconds: 120.0,
        }
    }
}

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
    pub damage: f64,
    pub attack_interval: f64,
    pub range: f64,
    pub speed: f64,
    pub splash_radius: f64,
    /// Footprint area each member of this squad occupies.
    pub area_per_member: f64,
    /// Flat damage reduction per incoming hit.
    pub armor: f64,
    pub is_air: bool,
    pub can_target_air: bool,
    pub can_target_ground: bool,
    pub cooldown: f64,
    /// Index of the locked enemy squad, kept while it lives and stays in range.
    pub target: Option<usize>,
    /// Supply value of the full squad.
    pub value: f64,
}

impl SimSquad {
    /// Build a squad from a board unit. `None` when the catalog lacks combat stats for it.
    pub fn from_board(
        unit: &BoardUnit,
        side: usize,
        patch: &PatchData,
        refs: &UnitReferenceData,
    ) -> Option<Self> {
        let info = patch.unit(&unit.unit_id)?;
        let combat = info.combat.as_ref()?;
        let reference = refs.units.get(&unit.unit_id)?;
        let members = reference.members.max(1);
        let level = unit.level.max(1);
        let lvl = f64::from(level);

        let (mut hp_rate, mut damage_rate, mut armor_per_level) = (0.0, 0.0, 0u32);
        let (mut range, mut speed) = (info.range.unwrap_or(0.0), info.speed.unwrap_or(0.0));
        let mut can_target_air = info.can_target_air;
        let modifiers = unit
            .tech_ids
            .iter()
            .filter_map(|id| info.techs.get(id))
            .map(|tech| {
                range += tech.stat_modifiers.get("range").copied().unwrap_or(0.0);
                speed += tech.stat_modifiers.get("speed").copied().unwrap_or(0.0);
                can_target_air |= tech
                    .added_roles
                    .iter()
                    .any(|r| r == CompositionRole::AntiAir.key());
                tech.combat_modifier.as_ref()
            })
            .chain(
                unit.item_id
                    .iter()
                    .filter_map(|id| patch.items.get(id))
                    .map(|item| item.combat_modifier.as_ref()),
            )
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        for m in modifiers {
            hp_rate += m.hp_rate.unwrap_or(0.0);
            damage_rate += m.damage_rate.unwrap_or(0.0);
            armor_per_level += m.armor_per_level.unwrap_or(0);
        }

        // `linear-1-to-9`: HP and damage scale with level.
        let hp_per_member = (f64::from(combat.hp) * lvl * (1.0 + hp_rate))
            .floor()
            .max(1.0);
        let damage = (reference.damage * lvl * (1.0 + damage_rate)).floor();
        let area = info.footprint.width * info.footprint.height;
        Some(Self {
            unit_id: unit.unit_id.clone(),
            side,
            level,
            x: unit.x,
            y: unit.y,
            members,
            members_alive: members,
            hp_per_member,
            current_lead_hp: hp_per_member,
            damage,
            attack_interval: reference.interval_seconds.max(0.01),
            range,
            speed,
            splash_radius: reference.splash_radius,
            area_per_member: area / f64::from(members),
            armor: f64::from(armor_per_level) * lvl,
            is_air: info.is_air,
            can_target_air,
            can_target_ground: info.can_target_ground,
            cooldown: 0.0,
            target: None,
            value: info.cost * lvl,
        })
    }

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

    /// Members of `target` one shot reaches: the splash disk's area over the target's
    /// area per member, at least one and at most all living members.
    fn hits_on(&self, target: &SimSquad) -> u32 {
        if self.splash_radius <= 0.0 || target.area_per_member <= 0.0 {
            return 1;
        }
        let covered = std::f64::consts::PI * self.splash_radius.powi(2);
        ((covered / target.area_per_member).ceil() as u32).clamp(1, target.members_alive.max(1))
    }

    fn distance(&self, other: &SimSquad) -> f64 {
        (other.x - self.x).hypot(other.y - self.y)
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

    /// Apply `hits` shots of `damage` each. Overkill on one member is lost.
    fn take(&mut self, damage: f64, hits: u32) {
        let per_hit = if damage > 0.0 {
            (damage - self.armor).max(1.0)
        } else {
            return;
        };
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

/// A running fight between two sides.
#[derive(Debug, Clone, PartialEq)]
pub struct Battle {
    pub sides: [Vec<SimSquad>; 2],
    pub elapsed: f64,
}

impl Battle {
    pub fn new(p0: Vec<SimSquad>, p1: Vec<SimSquad>) -> Self {
        Self {
            sides: [p0, p1],
            elapsed: 0.0,
        }
    }

    fn side_alive(&self, side: usize) -> bool {
        self.sides[side].iter().any(SimSquad::alive)
    }

    pub fn finished(&self) -> bool {
        !self.side_alive(0) || !self.side_alive(1)
    }

    /// Nearest living enemy `squad` can hit; ties go to the lower index.
    fn target(&self, squad: &SimSquad) -> Option<usize> {
        let mut best: Option<(f64, usize)> = None;
        for (i, enemy) in self.sides[1 - squad.side].iter().enumerate() {
            if !enemy.alive() || !squad.can_hit(enemy) {
                continue;
            }
            let d2 = (enemy.x - squad.x).powi(2) + (enemy.y - squad.y).powi(2);
            if best.is_none_or(|(b, _)| d2 < b) {
                best = Some((d2, i));
            }
        }
        best.map(|(_, i)| i)
    }

    /// Advance one fixed timestep.
    pub fn step(&mut self, dt: f64) {
        // Incoming hits per target, ordered by attacker index within its side.
        let mut incoming: [Vec<(usize, f64, u32)>; 2] = [Vec::new(), Vec::new()];
        let mut moves: [Vec<(f64, f64)>; 2] = [Vec::new(), Vec::new()];
        let mut cooldowns: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
        let mut targets: [Vec<Option<usize>>; 2] = [Vec::new(), Vec::new()];
        for side in 0..2 {
            for squad in &self.sides[side] {
                let (mut x, mut y, mut cooldown) = (squad.x, squad.y, squad.cooldown);
                let enemies = &self.sides[1 - side];
                let locked = squad.target.filter(|&t| {
                    enemies.get(t).is_some_and(|enemy| {
                        enemy.alive()
                            && squad.can_hit(enemy)
                            && squad.distance(enemy) <= squad.range
                    })
                });
                let target = if squad.alive() {
                    locked.or_else(|| self.target(squad))
                } else {
                    None
                };
                if let Some(t) = target {
                    let enemy = &enemies[t];
                    let (dx, dy) = (enemy.x - squad.x, enemy.y - squad.y);
                    let distance = squad.distance(enemy);
                    if distance <= squad.range {
                        // Fire every shot that falls due within this tick, so attack
                        // intervals shorter than `dt` keep their full rate. Shots past the
                        // target's death are lost as overkill in `take`.
                        cooldown -= dt;
                        let mut shots = 0;
                        while cooldown <= 0.0 {
                            cooldown += squad.attack_interval;
                            shots += 1;
                        }
                        if shots > 0 {
                            let volley = squad.members_alive * shots;
                            let hits = squad.hits_on(enemy);
                            incoming[1 - side].push((t, squad.damage, hits * volley));
                        }
                    } else {
                        let step = (squad.speed * dt).min(distance - squad.range);
                        x += dx / distance * step;
                        y += dy / distance * step;
                        cooldown = (cooldown - dt).max(0.0);
                    }
                }
                moves[side].push((x, y));
                cooldowns[side].push(cooldown);
                targets[side].push(target);
            }
        }
        for side in 0..2 {
            for (squad, (((x, y), cooldown), target)) in self.sides[side]
                .iter_mut()
                .zip(moves[side].iter().zip(&cooldowns[side]).zip(&targets[side]))
            {
                squad.x = *x;
                squad.y = *y;
                squad.cooldown = *cooldown;
                squad.target = *target;
            }
            for &(target, damage, hits) in &incoming[side] {
                self.sides[side][target].take(damage, hits);
            }
        }
        self.elapsed += dt;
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
        let members = |s: usize| self.sides[s].iter().map(|q| q.members_alive).sum();
        let value = |s: usize| self.sides[s].iter().map(SimSquad::remaining_value).sum();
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

/// Squads for one player's board. Units without combat stats are left out.
pub fn squads(
    round: &RoundSnapshot,
    player_id: &str,
    side: usize,
    patch: &PatchData,
    refs: &UnitReferenceData,
) -> Vec<SimSquad> {
    round
        .players
        .get(player_id)
        .map(|state| {
            state
                .units
                .iter()
                .filter_map(|u| SimSquad::from_board(u, side, patch, refs))
                .collect()
        })
        .unwrap_or_default()
}

/// Simulate a round's fight from the boards at its start. Side 0 is `p0_id`.
pub fn simulate_round(
    round: &RoundSnapshot,
    p0_id: &str,
    p1_id: &str,
    patch: &PatchData,
    refs: &UnitReferenceData,
    config: SimConfig,
) -> SimOutcome {
    Battle::new(
        squads(round, p0_id, 0, patch, refs),
        squads(round, p1_id, 1, patch, refs),
    )
    .run(config)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use tb_domain::{PlayerRoundState, UnitStatus};

    use super::*;

    fn unit_id(name: &str) -> String {
        let patch = PatchData::bundled();
        patch
            .units
            .values()
            .find(|u| u.name == name)
            .unwrap_or_else(|| panic!("{name} in catalog"))
            .id
            .clone()
    }

    fn board(name: &str, level: u8, x: f64, y: f64) -> BoardUnit {
        BoardUnit {
            instance_id: format!("{name}-{x}-{y}"),
            unit_id: unit_id(name),
            level,
            x,
            y,
            orientation: None,
            position_known: true,
            tech_ids: Vec::new(),
            item_id: None,
            status: UnitStatus::New,
        }
    }

    fn state(id: &str, units: Vec<BoardUnit>) -> PlayerRoundState {
        PlayerRoundState {
            player_id: id.into(),
            specialist_id: None,
            active_officer_ids: Vec::new(),
            supply_spent: 0.0,
            checkpoint_supply: None,
            supply_available: None,
            estimated_army_value: 0.0,
            deployments_used: 0,
            reactor_hp: None,
            unlocked_units: Vec::new(),
            active_spells: Vec::new(),
            tower_upgrades: Vec::new(),
            devices: Vec::new(),
            units,
            removed_units: Vec::new(),
            actions: Vec::new(),
        }
    }

    fn round(a: Vec<BoardUnit>, b: Vec<BoardUnit>) -> RoundSnapshot {
        RoundSnapshot {
            round_number: 1,
            players: BTreeMap::from([("a".into(), state("a", a)), ("b".into(), state("b", b))]),
            outcome: None,
        }
    }

    fn sim(round: &RoundSnapshot, p0: &str, p1: &str) -> SimOutcome {
        simulate_round(
            round,
            p0,
            p1,
            PatchData::bundled(),
            UnitReferenceData::bundled(),
            SimConfig::default(),
        )
    }

    #[test]
    fn swapping_players_mirrors_the_outcome() {
        let r = round(
            vec![
                board("Fang", 2, -40.0, -120.0),
                board("Crawler", 1, 30.0, -100.0),
            ],
            vec![
                board("Marksman", 1, 0.0, 130.0),
                board("Arclight", 2, 50.0, 110.0),
            ],
        );
        let ab = sim(&r, "a", "b");
        let ba = sim(&r, "b", "a");
        assert_eq!(ab.winner.map(|w| 1 - w), ba.winner);
        assert_eq!(ab.p0_remaining_members, ba.p1_remaining_members);
        assert_eq!(ab.p1_remaining_members, ba.p0_remaining_members);
        assert_eq!(ab.p0_remaining_value, ba.p1_remaining_value);
        assert_eq!(ab.elapsed_seconds, ba.elapsed_seconds);

        // Point-mirroring the board swaps the roles of the two sides exactly.
        let mirror = |units: &[BoardUnit]| {
            units
                .iter()
                .map(|u| BoardUnit {
                    x: -u.x,
                    y: -u.y,
                    ..u.clone()
                })
                .collect::<Vec<_>>()
        };
        let flipped = round(mirror(&r.players["b"].units), mirror(&r.players["a"].units));
        let mirrored = sim(&flipped, "a", "b");
        assert_eq!(mirrored.winner, ab.winner.map(|w| 1 - w));
        assert_eq!(mirrored.p0_remaining_members, ab.p1_remaining_members);
        assert_eq!(mirrored.p1_remaining_members, ab.p0_remaining_members);
    }

    #[test]
    fn air_beats_ground_only_unit() {
        let r = round(
            vec![board("Phoenix", 1, 0.0, -100.0)],
            vec![board("Crawler", 1, 0.0, 100.0)],
        );
        let out = sim(&r, "a", "b");
        assert_eq!(out.winner, Some(0));
        assert_eq!(out.p0_remaining_members, 2);
        assert_eq!(out.p1_remaining_members, 0);
    }

    #[test]
    fn splash_beats_crawlers() {
        let r = round(
            vec![board("Vulcan", 1, 0.0, -100.0)],
            vec![board("Crawler", 1, 0.0, 100.0)],
        );
        let out = sim(&r, "a", "b");
        assert_eq!(out.winner, Some(0), "{out:?}");
        assert_eq!(out.p1_remaining_members, 0);
        assert!(out.p0_remaining_value > 0.0);
    }

    fn squad(side: usize, y: f64) -> SimSquad {
        SimSquad {
            unit_id: "test".into(),
            side,
            level: 1,
            x: 0.0,
            y,
            members: 1,
            members_alive: 1,
            hp_per_member: 10_000.0,
            current_lead_hp: 10_000.0,
            damage: 10.0,
            attack_interval: 1.0,
            range: 500.0,
            speed: 0.0,
            splash_radius: 0.0,
            area_per_member: 100.0,
            armor: 0.0,
            is_air: false,
            can_target_air: false,
            can_target_ground: true,
            cooldown: 0.0,
            target: None,
            value: 100.0,
        }
    }

    #[test]
    fn fast_attackers_fire_every_shot_due_in_a_tick() {
        let fast = SimSquad {
            attack_interval: 0.1,
            ..squad(0, -10.0)
        };
        let target = SimSquad {
            can_target_ground: false,
            ..squad(1, 10.0)
        };
        let mut battle = Battle::new(vec![fast], vec![target]);
        for _ in 0..4 {
            battle.step(0.25);
        }
        // One second at a 0.1 s interval: 10 shots of 10 damage.
        let lost = 10_000.0 - battle.sides[1][0].current_lead_hp;
        assert!((lost - 100.0).abs() < 1e-9, "lost {lost}");
    }

    #[test]
    fn locked_target_is_kept_while_in_range() {
        let shooter = squad(0, 0.0);
        let far = squad(1, 100.0);
        let mut battle = Battle::new(vec![shooter], vec![far]);
        battle.step(0.25);
        assert_eq!(battle.sides[0][0].target, Some(0));
        // A closer enemy appears; the shooter keeps hitting the locked one.
        battle.sides[1].push(squad(1, 10.0));
        battle.step(1.0);
        assert_eq!(battle.sides[0][0].target, Some(0));
        assert_eq!(battle.sides[1][1].current_lead_hp, 10_000.0);
        // Once the locked target leaves range, the nearest enemy is picked again.
        battle.sides[1][0].y = 1_000.0;
        battle.step(1.0);
        assert_eq!(battle.sides[0][0].target, Some(1));
    }

    #[test]
    fn locked_target_is_dropped_when_it_dies() {
        let shooter = squad(0, 0.0);
        let weak = SimSquad {
            current_lead_hp: 5.0,
            hp_per_member: 5.0,
            ..squad(1, 100.0)
        };
        let mut battle = Battle::new(vec![shooter], vec![weak, squad(1, 200.0)]);
        battle.step(0.25);
        assert!(!battle.sides[1][0].alive());
        battle.step(0.25);
        assert_eq!(battle.sides[0][0].target, Some(1));
    }

    #[test]
    fn splash_hits_scale_with_target_density() {
        let shooter = SimSquad {
            splash_radius: 10.0,
            ..squad(0, 0.0)
        };
        // pi * 10^2 = 314 area: 4 members at 100 area each, capped by the living members.
        let dense = SimSquad {
            members: 24,
            members_alive: 24,
            ..squad(1, 0.0)
        };
        assert_eq!(shooter.hits_on(&dense), 4);
        let sparse = SimSquad {
            area_per_member: 1_000.0,
            ..dense.clone()
        };
        assert_eq!(shooter.hits_on(&sparse), 1);
        let few = SimSquad {
            members_alive: 2,
            ..dense
        };
        assert_eq!(shooter.hits_on(&few), 2);
        assert_eq!(squad(0, 0.0).hits_on(&few), 1, "no splash hits one member");
    }

    #[test]
    fn splash_density_comes_from_the_target_footprint() {
        let (patch, refs) = (PatchData::bundled(), UnitReferenceData::bundled());
        let vulcan = SimSquad::from_board(&board("Vulcan", 1, 0.0, 0.0), 0, patch, refs).unwrap();
        let crawler = SimSquad::from_board(&board("Crawler", 1, 0.0, 0.0), 1, patch, refs).unwrap();
        let fortress =
            SimSquad::from_board(&board("Fortress", 1, 0.0, 0.0), 1, patch, refs).unwrap();
        assert!(
            vulcan.hits_on(&crawler) > 1,
            "Vulcan splash covers several crawlers"
        );
        assert_eq!(vulcan.hits_on(&fortress), 1);
    }

    #[test]
    fn anti_air_tech_lets_ground_units_hit_air() {
        let patch = PatchData::bundled();
        let (unit, tech) = patch
            .units
            .values()
            .filter(|u| !u.is_air && !u.can_target_air && u.combat.is_some())
            .find_map(|u| {
                u.techs
                    .iter()
                    .find(|(_, t)| t.added_roles.iter().any(|r| r == "anti-air"))
                    .map(|(id, _)| (u, id.clone()))
            })
            .expect("a ground unit with an anti-air tech");
        let mut base = board(&unit.name, 1, 0.0, 0.0);
        let refs = UnitReferenceData::bundled();
        let plain = SimSquad::from_board(&base, 0, patch, refs).expect("combat stats");
        assert!(!plain.can_target_air);
        base.tech_ids.push(tech);
        let teched = SimSquad::from_board(&base, 0, patch, refs).expect("combat stats");
        assert!(teched.can_target_air, "{} with anti-air tech", unit.name);
    }

    #[test]
    fn runs_on_a_real_replay() {
        let bytes = include_bytes!("../../../../fixtures/replays/ranked-2379.grbr");
        let snapshot = tb_grbr::parse_replay(bytes, "ranked-2379.grbr", Some(PatchData::bundled()))
            .expect("fixture parses");
        let [p0, p1] = [&snapshot.meta.players[0].id, &snapshot.meta.players[1].id];
        let mut fought = 0;
        for round in snapshot.rounds.iter().filter(|r| r.round_number > 0) {
            let out = sim(round, p0, p1);
            assert!(out.elapsed_seconds <= SimConfig::default().max_seconds + 1e-6);
            assert!(out.p0_remaining_value.is_finite() && out.p1_remaining_value.is_finite());
            fought += 1;
        }
        assert!(fought > 0);
    }
}
