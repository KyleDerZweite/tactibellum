//! Builds a [`Battle`] from a round snapshot: boards, army buffs, towers, devices and spells.

use tb_domain::catalog::UnitReferenceData;
use tb_domain::{ActionKind, BoardUnit, PatchData, PlayerRoundState, RoundSnapshot, UnitStatus};

use super::effects::{Effect, SimEffects, Traits};
use super::{Barrier, Battle, Event, EventKind, SimSquad, scatter};
use tb_domain::CompositionRole;

/// Large squads fight as at most this many groups spread over their footprint.
const MAX_GROUPS: u32 = 3;
const GROUP_SIZE: u32 = 4;

const TOWER_X: f64 = 140.0;
const TOWER_Y: f64 = 170.0;
const TOWER_HP: f64 = 3400.0;

/// New or moved units on the enemy half arrive at the flanks this late.
const FLANK_DELAY: f64 = 8.0;
const FLANK_X: f64 = 240.0;

/// Seconds from the fight's start until a spell lands.
const SPELL_DELAY: f64 = 3.0;

/// Attack and Defense Enhancement: blueprint ID bought this round and the officer ID it becomes.
const ENHANCEMENTS: [[(&str, &str); 2]; 2] = [
    [("4", "20310"), ("401", "20311")],
    [("5", "20300"), ("501", "20301")],
];

/// Additive bonuses and multiplicative penalties on one number.
#[derive(Debug, Clone, Copy)]
struct Rate {
    bonus: f64,
    penalty: f64,
}

impl Rate {
    const ONE: Self = Self {
        bonus: 1.0,
        penalty: 1.0,
    };

    fn add(&mut self, rate: f64) {
        if rate >= 0.0 {
            self.bonus += rate;
        } else {
            self.penalty *= 1.0 + rate;
        }
    }

    fn plus(mut self, rate: f64) -> f64 {
        self.add(rate);
        self.get()
    }

    fn get(self) -> f64 {
        self.bonus * self.penalty
    }
}

/// Officer cards, enhancements and tower skills in effect for this round's fight, including
/// those chosen or bought during its deployment.
fn army_effects(state: &PlayerRoundState, patch: &PatchData) -> Vec<&'static Effect> {
    let table = SimEffects::bundled();
    let mut officers: Vec<&str> = state
        .active_officer_ids
        .iter()
        .map(String::as_str)
        .collect();
    let mut skills = Vec::new();
    for action in state.actions.iter().filter(|a| !a.undone) {
        let Some(reference) = &action.reference else {
            continue;
        };
        let id = reference.id.as_str();
        if action.kind == ActionKind::Reinforcement && patch.specialists.contains_key(id) {
            officers.push(id);
        } else if action.source_type.ends_with("PAD_ActiveBlueprint") {
            officers.extend(
                ENHANCEMENTS
                    .iter()
                    .flatten()
                    .filter(|(blueprint, _)| *blueprint == id)
                    .map(|(_, officer)| officer),
            );
        } else if action.source_type.ends_with("PAD_ActiveEnergyTowerSkill") {
            skills.extend(table.tower_skills.get(id));
        }
    }
    officers.sort_unstable();
    officers.dedup();
    // The second enhancement level replaces the first.
    for [(_, first), (_, second)] in ENHANCEMENTS {
        if officers.contains(&second) {
            officers.retain(|id| *id != first);
        }
    }
    officers
        .iter()
        .filter_map(|id| table.officers.get(*id))
        .chain(skills)
        .collect()
}

impl SimSquad {
    /// Build a squad from a board unit. `None` when the catalog lacks combat stats for it.
    pub fn from_board(
        unit: &BoardUnit,
        side: usize,
        patch: &PatchData,
        refs: &UnitReferenceData,
    ) -> Option<Self> {
        Self::buffed(unit, side, patch, refs, &[])
    }

    fn buffed(
        unit: &BoardUnit,
        side: usize,
        patch: &PatchData,
        refs: &UnitReferenceData,
        army: &[&'static Effect],
    ) -> Option<Self> {
        let info = patch.unit(&unit.unit_id)?;
        let combat = info.combat.as_ref()?;
        let reference = refs.units.get(&unit.unit_id)?;
        let table = SimEffects::bundled();
        let traits = table.units.get(&unit.unit_id).cloned().unwrap_or_default();
        let Traits {
            projectiles, melee, ..
        } = traits;
        let members = reference.members.max(1);
        let level = f64::from(unit.level.max(1));

        let (mut hp, mut damage, mut interval_rate) = (Rate::ONE, Rate::ONE, Rate::ONE);
        let (mut range, mut speed) = (info.range.unwrap_or(0.0), info.speed.unwrap_or(0.0));
        let (mut interval, mut splash) = (reference.interval_seconds, reference.splash_radius);
        let (mut air_damage, mut ground_damage) = (0.0, 0.0);
        let mut air_range = 0.0;
        let (mut shots, mut armor_per_level) = (projectiles, 0);
        let mut can_target_air = info.can_target_air;
        let mut loses_round_on_death = false;

        let techs = || unit.tech_ids.iter().filter_map(|id| info.techs.get(id));
        for tech in techs() {
            let stat = |name: &str| tech.stat_modifiers.get(name).copied().unwrap_or(0.0);
            range += stat("range");
            speed += stat("speed");
            can_target_air |= tech
                .added_roles
                .iter()
                .any(|r| r == CompositionRole::AntiAir.key());
        }
        let item = unit.item_id.iter().filter_map(|id| patch.items.get(id));
        for modifier in techs()
            .filter_map(|t| t.combat_modifier.as_ref())
            .chain(item.filter_map(|i| i.combat_modifier.as_ref()))
        {
            hp.add(modifier.hp_rate.unwrap_or(0.0));
            damage.add(modifier.damage_rate.unwrap_or(0.0));
            armor_per_level += modifier.armor_per_level.unwrap_or(0);
        }
        let effects = unit
            .tech_ids
            .iter()
            .filter_map(|id| table.techs.get(id))
            .chain(unit.item_id.iter().filter_map(|id| table.items.get(id)))
            .chain(army.iter().copied())
            .filter(|e| e.applies_to(&unit.unit_id, info.is_air));
        for e in effects {
            hp.add(e.hp);
            damage.add(e.damage);
            damage.add(e.damage_per_level * level);
            air_damage += e.air_damage;
            ground_damage += e.ground_damage;
            interval += e.interval;
            interval_rate.add(e.interval_rate);
            if !melee {
                range += e.range + e.range_per_level * level;
            }
            air_range += e.air_range;
            speed += e.speed;
            splash += e.splash;
            shots += e.shots;
            loses_round_on_death |= e.loses_round_on_death;
        }

        // `linear-1-to-9`: HP and damage scale with level.
        let hp_per_member = (f64::from(combat.hp) * level * hp.get()).floor().max(1.0);
        let base_damage = reference.damage * level;
        Some(Self {
            unit_id: unit.unit_id.clone(),
            side,
            level: unit.level.max(1),
            x: unit.x,
            y: unit.y,
            members,
            members_alive: members,
            hp_per_member,
            current_lead_hp: hp_per_member,
            damage: (base_damage * damage.plus(ground_damage)).floor(),
            air_damage: (base_damage * damage.plus(air_damage)).floor(),
            attack_interval: (interval * interval_rate.get()).max(0.05),
            range,
            air_range,
            speed,
            splash_radius: splash.max(0.0),
            area_per_member: info.footprint.width * info.footprint.height / f64::from(members),
            radius: traits.radius,
            extent: 0.0,
            shots,
            spread: traits.spread,
            projectile_speed: traits.projectile_speed,
            homing: traits.homing,
            beam: traits.beam,
            melee,
            armor: f64::from(armor_per_level) * level,
            is_air: info.is_air,
            can_target_air,
            can_target_ground: info.can_target_ground,
            is_tower: false,
            cooldown: 0.0,
            active_from: 0.0,
            target: None,
            beam_seconds: 0.0,
            target_members: 0,
            value: info.cost * level,
            dominion_squad: loses_round_on_death.then_some(0),
        })
    }

    fn tower(side: usize, x: f64, y: f64) -> Self {
        Self {
            unit_id: String::new(),
            side,
            level: 1,
            x,
            y,
            members: 1,
            members_alive: 1,
            hp_per_member: TOWER_HP,
            current_lead_hp: TOWER_HP,
            damage: 0.0,
            air_damage: 0.0,
            attack_interval: 1.0,
            range: 0.0,
            air_range: 0.0,
            speed: 0.0,
            splash_radius: 0.0,
            area_per_member: 400.0,
            radius: 10.0,
            extent: 0.0,
            shots: 1,
            spread: 0.0,
            projectile_speed: 0.0,
            homing: true,
            beam: false,
            melee: false,
            armor: 0.0,
            is_air: false,
            can_target_air: false,
            can_target_ground: false,
            is_tower: true,
            cooldown: 0.0,
            active_from: 0.0,
            target: None,
            beam_seconds: 0.0,
            target_members: 0,
            value: 0.0,
            dominion_squad: None,
        }
    }

    /// Split into up to [`MAX_GROUPS`] groups across a `width` by `depth` footprint. `facing`
    /// is the sign of the forward y direction, so both sides list their groups alike.
    pub(super) fn split(self, width: f64, depth: f64, facing: f64) -> Vec<Self> {
        let groups = self.members.div_ceil(GROUP_SIZE).clamp(1, MAX_GROUPS);
        let count = f64::from(groups);
        let columns = ((width / (width * depth / count).sqrt()).round() as u32).clamp(1, groups);
        let rows = groups.div_ceil(columns);
        let offset = |index: u32, cells: u32, length: f64| {
            facing * length * ((f64::from(index) + 0.5) / f64::from(cells) - 0.5)
        };
        (0..groups)
            .map(|i| {
                let members = self.members / groups + u32::from(i < self.members % groups);
                let rest = self.area_per_member * f64::from(members.saturating_sub(1));
                Self {
                    x: self.x + offset(i % columns, columns, width),
                    y: self.y + offset(i / columns, rows, depth),
                    members,
                    members_alive: members,
                    extent: (rest / std::f64::consts::PI).sqrt(),
                    value: self.value * f64::from(members) / f64::from(self.members),
                    ..self.clone()
                }
            })
            .collect()
    }
}

/// Sign of the y direction this player's units advance in.
fn facing(state: &PlayerRoundState) -> f64 {
    if state.units.iter().map(|u| u.y.signum()).sum::<f64>() > 0.0 {
        -1.0
    } else {
        1.0
    }
}

/// Everything one player brings into the fight except spells.
fn deploy(
    battle: &mut Battle,
    state: &PlayerRoundState,
    side: usize,
    patch: &PatchData,
    refs: &UnitReferenceData,
) {
    let facing = facing(state);
    let army = army_effects(state, patch);
    for unit in &state.units {
        let Some(mut squad) = SimSquad::buffed(unit, side, patch, refs, &army) else {
            continue;
        };
        let on_flank = unit.y * facing > 0.0 && unit.x.abs() > FLANK_X;
        if on_flank && matches!(unit.status, UnitStatus::New | UnitStatus::Moved) {
            squad.active_from = FLANK_DELAY;
        }
        let (mut width, mut depth) = patch
            .unit(&unit.unit_id)
            .map_or((0.0, 0.0), |u| (u.footprint.width, u.footprint.height));
        if unit.orientation == Some(90.0) {
            std::mem::swap(&mut width, &mut depth);
        }
        if squad.dominion_squad.is_some() {
            let id = battle.dominion_squads[side].len() as u32;
            squad.dominion_squad = Some(id);
            battle.dominion_squads[side].push(id);
        }
        battle.sides[side].extend(squad.split(width, depth, facing));
    }
    for x in [-TOWER_X, TOWER_X] {
        battle.sides[side].push(SimSquad::tower(side, x * facing, -TOWER_Y * facing));
    }
    for device in &state.devices {
        let Some(at) = device.position else { continue };
        match device.id.as_str() {
            // Shield Generator, stronger with Advanced Shield Device.
            "10001" => {
                let improved = state.active_officer_ids.iter().any(|id| id == "10007");
                battle.barriers[side].push(Barrier {
                    x: at.x,
                    y: at.y,
                    radius: 70.0,
                    energy: if improved { 56_000.0 } else { 40_000.0 },
                    active_from: 0.0,
                });
            }
            "20001" => battle.sentries[side].push((at.x, at.y)),
            "30001" => battle.interceptors[side].push((at.x, at.y)),
            _ => {}
        }
    }
}

/// Schedule one player's spells. Damage spells hurt the opposing side.
fn cast_spells(
    battle: &mut Battle,
    state: &PlayerRoundState,
    side: usize,
    patch: &PatchData,
    refs: &UnitReferenceData,
) {
    for spell in &state.active_spells {
        let Some(at) = spell.position else { continue };
        let mut push = |time: f64, side: usize, kind: EventKind| {
            battle.events.push(Event {
                at: time,
                side,
                kind,
            });
        };
        let strike =
            |x: f64, y: f64, radius: f64, damage: f64, interceptable: bool| EventKind::Strike {
                x,
                y,
                radius,
                damage,
                interceptable,
            };
        // Repeated strikes scattered over a 130 m disk.
        let barrage = |count: u32, gap: f64, damage: f64| {
            (0..count).map(move |i| {
                let (dx, dy) = scatter(i, count, 130.0);
                let time = SPELL_DELAY + gap * f64::from(i);
                (time, strike(at.x + dx, at.y + dy, 30.0, damage, false))
            })
        };
        let foe = 1 - side;
        match spell.id.as_str() {
            // Shield Airdrop
            "800001" => battle.barriers[side].push(Barrier {
                x: at.x,
                y: at.y,
                radius: 70.0,
                energy: 50_000.0,
                active_from: 1.0,
            }),
            // Missile Strike
            "300001" => push(SPELL_DELAY, foe, strike(at.x, at.y, 40.0, 3_000.0, true)),
            // Heavy Missile Strike
            "300016" => push(SPELL_DELAY, foe, strike(at.x, at.y, 40.0, 12_000.0, true)),
            // Nuke
            "300004" => push(15.0, foe, strike(at.x, at.y, 100.0, 70_000.0, false)),
            // Orbital Javelin
            "300007" => push(SPELL_DELAY, foe, strike(at.x, at.y, 30.0, 70_000.0, false)),
            // Orbital Bombardment
            "300003" => barrage(15, 1.0, 2_500.0).for_each(|(time, kind)| push(time, foe, kind)),
            // Lightning Storm
            "300005" => barrage(30, 0.4, 2_000.0).for_each(|(time, kind)| push(time, foe, kind)),
            // Incendiary Bomb burns both sides.
            "100002" => {
                let burn = EventKind::Burn {
                    effect: None,
                    x: at.x,
                    y: at.y,
                    radius: 60.0,
                    damage_per_second: 270.0,
                    until: SPELL_DELAY + 35.0,
                };
                push(SPELL_DELAY, side, burn);
            }
            id => {
                let Some((unit_id, waves, members)) = summon(id) else {
                    continue;
                };
                let unit = BoardUnit {
                    item_ids: vec![],
                    sell_supply: None,
                    instance_id: String::new(),
                    unit_id: unit_id.into(),
                    level: 1,
                    x: at.x,
                    y: at.y,
                    orientation: None,
                    position_known: true,
                    tech_ids: state
                        .units
                        .iter()
                        .find(|u| u.unit_id == unit_id)
                        .map(|u| u.tech_ids.clone())
                        .unwrap_or_default(),
                    item_id: None,
                    status: UnitStatus::New,
                };
                let army = army_effects(state, patch);
                let Some(mut squad) = SimSquad::buffed(&unit, side, patch, refs, &army) else {
                    continue;
                };
                if let Some(members) = members {
                    squad.members = members;
                    squad.members_alive = members;
                }
                for wave in 0..waves {
                    let time = 1.5 + 0.7 * f64::from(wave);
                    push(time, side, EventKind::Spawn(Box::new(squad.clone())));
                }
            }
        }
    }
}

/// Summoning spells: unit, number of waves, and members per wave when not a full squad.
fn summon(spell_id: &str) -> Option<(&'static str, u32, Option<u32>)> {
    match spell_id {
        "1200001" => Some(("10", 3, Some(12))), // Underground Threat: Crawlers
        "1200002" | "1200006" => Some(("5", 1, None)), // Rhino Assault
        "1200003" => Some(("6", 1, None)),      // Wasp Swarm
        "1200004" => Some(("11", 1, None)),     // Mobilize Battleship: Overlord
        "1200005" => Some(("3", 1, None)),      // Vulcan's Descent
        _ => None,
    }
}

/// The fight of a round, from the state at the end of its deployment. Side 0 is `p0_id`.
pub fn battle(
    round: &RoundSnapshot,
    [p0_id, p1_id]: [&str; 2],
    patch: &PatchData,
    refs: &UnitReferenceData,
) -> Battle {
    let mut battle = Battle::new(Vec::new(), Vec::new());
    for (side, id) in [p0_id, p1_id].into_iter().enumerate() {
        if let Some(state) = round.players.get(id) {
            deploy(&mut battle, state, side, patch, refs);
            cast_spells(&mut battle, state, side, patch, refs);
        }
    }
    battle
}
