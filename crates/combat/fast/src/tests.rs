use std::collections::BTreeMap;

use tb_domain::{
    ActionKind, ActionRef, BoardUnit, PlayerRoundState, Position, RoundAction, UnitStatus,
};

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
        item_ids: vec![],
        sell_supply: None,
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
        checkpoint: Default::default(),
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

/// A stationary test dummy with one 10,000 HP member.
fn squad(side: usize, y: f64) -> SimSquad {
    let (patch, refs) = (PatchData::bundled(), UnitReferenceData::bundled());
    let unit = board("Fortress", 1, 0.0, y);
    SimSquad {
        hp_per_member: 10_000.0,
        current_lead_hp: 10_000.0,
        damage: 10.0,
        attack_interval: 1.0,
        range: 500.0,
        speed: 0.0,
        splash_radius: 0.0,
        radius: 0.0,
        area_per_member: 100.0,
        projectile_speed: 0.0,
        can_target_air: false,
        ..SimSquad::from_board(&unit, side, patch, refs).expect("combat stats")
    }
}

#[test]
fn fast_attackers_fire_every_shot_due_in_a_tick() {
    let fast = SimSquad {
        attack_interval: 0.15,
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
    // One second at a 0.15 s interval, starting at once: 7 shots of 10 damage.
    let lost = 10_000.0 - battle.sides[1][0].current_lead_hp;
    assert!((lost - 70.0).abs() < 1e-9, "lost {lost}");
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
fn splash_hits_scale_with_density_and_overlap() {
    // A 10 m blast covers 314 m2.
    let dense = SimSquad {
        members: 24,
        members_alive: 24,
        extent: 20.0,
        area_per_member: 50.0,
        ..squad(1, 0.0)
    };
    assert_eq!(dense.splash_hits(10.0, 0.0, true), 6);
    assert_eq!(dense.splash_hits(10.0, 20.0, true), 3, "half overlap");
    assert_eq!(dense.splash_hits(10.0, 31.0, true), 0, "out of reach");
    let sparse = SimSquad {
        area_per_member: 1_000.0,
        ..dense.clone()
    };
    assert_eq!(sparse.splash_hits(10.0, 0.0, true), 1);
    let few = SimSquad {
        members_alive: 2,
        ..dense
    };
    assert_eq!(few.splash_hits(10.0, 0.0, true), 2);
}

#[test]
fn splash_reaches_neighbouring_groups_but_not_air() {
    let shooter = SimSquad {
        splash_radius: 10.0,
        ..squad(0, 0.0)
    };
    let idle = |y| SimSquad {
        can_target_ground: false,
        ..squad(1, y)
    };
    let flyer = SimSquad {
        is_air: true,
        ..idle(52.0)
    };
    let mut battle = Battle::new(
        vec![shooter],
        vec![idle(50.0), idle(55.0), flyer, idle(90.0)],
    );
    battle.step(0.25);
    let lost: Vec<_> = battle.sides[1]
        .iter()
        .map(|q| 10_000.0 - q.current_lead_hp)
        .collect();
    assert_eq!(lost, [10.0, 10.0, 0.0, 0.0]);
}

#[test]
fn squads_split_into_groups_over_their_footprint() {
    let (patch, refs) = (PatchData::bundled(), UnitReferenceData::bundled());
    let crawlers =
        SimSquad::from_board(&board("Crawler", 1, 0.0, 0.0), 0, patch, refs).expect("combat stats");
    let (members, value) = (crawlers.members, crawlers.value);
    let groups = crawlers.split(60.0, 20.0, 1.0);
    assert_eq!(groups.len(), 3);
    assert_eq!(groups.iter().map(|g| g.members).sum::<u32>(), members);
    assert!((groups.iter().map(|g| g.value).sum::<f64>() - value).abs() < 1e-9);
    assert_eq!(
        groups.iter().map(|g| g.x.round()).collect::<Vec<_>>(),
        [-20.0, 0.0, 20.0]
    );
    assert_eq!(squad(0, 5.0).split(40.0, 40.0, 1.0).len(), 1);
}

#[test]
fn projectiles_take_time_to_arrive() {
    let shooter = SimSquad {
        projectile_speed: 100.0,
        ..squad(0, 0.0)
    };
    let target = SimSquad {
        can_target_ground: false,
        ..squad(1, 100.0)
    };
    let mut battle = Battle::new(vec![shooter], vec![target]);
    battle.step(0.5);
    assert_eq!(battle.sides[1][0].current_lead_hp, 10_000.0);
    battle.step(0.5);
    assert_eq!(battle.sides[1][0].current_lead_hp, 9_990.0);
}

#[test]
fn unguided_volleys_scatter_and_do_not_follow() {
    let shooter = SimSquad {
        shots: 4,
        spread: 15.0,
        splash_radius: 5.0,
        homing: false,
        projectile_speed: 100.0,
        ..squad(0, 0.0)
    };
    let mut battle = Battle::new(vec![shooter], vec![squad(1, 100.0)]);
    battle.step(0.5);
    assert_eq!(battle.shots.len(), 4);
    assert!(
        battle
            .shots
            .iter()
            .all(|s| s.count == 1 && s.to != (0.0, 100.0))
    );
    battle.sides[1][0].y = 400.0;
    battle.step(0.5);
    assert_eq!(battle.sides[1][0].current_lead_hp, 10_000.0);
}

#[test]
fn losing_a_tower_cripples_its_side_but_does_not_end_the_fight() {
    let r = round(vec![], vec![]);
    let mut battle = deployed(&r);
    assert_eq!(battle.towers(1), 2);
    assert!(battle.finished(), "towers alone do not fight on");

    let tower = SimSquad {
        current_lead_hp: 5.0,
        ..battle.sides[1].remove(0)
    };
    let dummy = SimSquad {
        can_target_ground: false,
        ..squad(1, 400.0)
    };
    let mut battle = Battle::new(vec![squad(0, 0.0)], vec![tower, dummy]);
    battle.step(0.25);
    assert_eq!(battle.towers(1), 0);
    assert!(battle.weakened(1) && !battle.weakened(0));
    for _ in 0..4 {
        battle.step(0.25);
    }
    let lost = 10_000.0 - battle.sides[1][1].current_lead_hp;
    assert_eq!(lost, 10.0 * TOWER_LOSS_DAMAGE_TAKEN);
}

#[test]
fn beams_ramp_up_until_the_target_changes() {
    let effects = SimEffects::bundled();
    assert!(effects.beam_factor(0.0) < 1.0);
    assert!(effects.beam_factor(4.0) > 10.0);
    assert_eq!(effects.beam_factor(100.0), effects.beam_factor(99.0));

    let beam = SimSquad {
        beam: true,
        ..squad(0, 0.0)
    };
    let pair = SimSquad {
        members: 2,
        members_alive: 2,
        ..squad(1, 50.0)
    };
    let mut battle = Battle::new(vec![beam], vec![pair]);
    battle.step(0.25);
    battle.step(0.25);
    assert_eq!(battle.sides[0][0].beam_seconds, 0.5);
    battle.sides[1][0].members_alive = 1;
    battle.step(0.25);
    assert_eq!(battle.sides[0][0].beam_seconds, 0.25, "a kill restarts it");
}

#[test]
fn barriers_stop_shots_from_outside_only() {
    let target = SimSquad {
        can_target_ground: false,
        ..squad(1, 100.0)
    };
    let mut battle = Battle::new(vec![squad(0, 0.0)], vec![target]);
    battle.barriers[1].push(Barrier {
        x: 0.0,
        y: 100.0,
        radius: 70.0,
        energy: 15.0,
        active_from: 0.0,
    });
    battle.step(0.25);
    assert_eq!(battle.sides[1][0].current_lead_hp, 10_000.0);
    assert_eq!(battle.barriers[1][0].energy, 5.0);
    battle.sides[0][0].y = 50.0;
    battle.step(1.0);
    assert_eq!(battle.sides[1][0].current_lead_hp, 9_990.0);
    assert_eq!(battle.barriers[1][0].energy, 5.0);
}

fn reference(id: &str, position: Option<(f64, f64)>) -> ActionRef {
    ActionRef {
        additional_positions: Vec::new(),
        id: id.into(),
        name: String::new(),
        is_unknown: false,
        position: position.map(|(x, y)| Position { x, y }),
    }
}

fn deployed(r: &RoundSnapshot) -> Battle {
    setup::battle(
        r,
        ["a", "b"],
        PatchData::bundled(),
        UnitReferenceData::bundled(),
    )
}

fn action(kind: ActionKind, source_type: &str, id: &str) -> RoundAction {
    RoundAction {
        kind,
        source_type: source_type.into(),
        instance_id: None,
        unit_id: None,
        reference: Some(reference(id, None)),
        position: None,
        cost: None,
        undone: false,
    }
}

/// The first squad of player a's `name` after `change` to that player's state.
fn buffed(name: &str, change: impl FnOnce(&mut PlayerRoundState)) -> SimSquad {
    let mut r = round(vec![board(name, 1, 0.0, -100.0)], vec![]);
    change(r.players.get_mut("a").expect("player a"));
    deployed(&r).sides[0][0].clone()
}

fn assert_ratio(buffed: f64, plain: f64, ratio: f64) {
    assert!(
        (buffed / plain - ratio).abs() < 1e-3,
        "{buffed} / {plain} is not {ratio}"
    );
}

#[test]
fn officers_buff_the_units_they_apply_to() {
    let plain = buffed("Fortress", |_| {});
    // Advanced Offensive Tactics.
    let army = buffed("Fortress", |s| s.active_officer_ids.push("20002".into()));
    assert_ratio(army.damage, plain.damage, 1.3);
    // Improved Fortress, then the Assault Fang card that leaves it alone.
    let own = buffed("Fortress", |s| s.active_officer_ids.push("30104".into()));
    assert_ratio(own.hp_per_member, plain.hp_per_member, 1.5);
    assert_eq!(own.speed, plain.speed + 3.0);
    let other = buffed("Fortress", |s| s.active_officer_ids.push("30902".into()));
    assert_eq!(other, plain);
    // Aerial Specialist.
    let air = |s: &mut PlayerRoundState| s.active_officer_ids.push("20021".into());
    assert_eq!(buffed("Fortress", air), plain);
    assert!(buffed("Phoenix", air).damage > buffed("Phoenix", |_| {}).damage);
    // An officer picked as this round's reinforcement counts once and at once.
    let picked = buffed("Fortress", |s| {
        s.active_officer_ids.push("20002".into());
        s.actions.push(action(
            ActionKind::Reinforcement,
            "PAD_ChooseReinforceItem",
            "20002",
        ));
    });
    assert_eq!(picked, army);
}

#[test]
fn enhancements_count_when_bought_and_replace_their_first_level() {
    let plain = buffed("Fortress", |_| {});
    let buy = |id: &'static str| {
        move |s: &mut PlayerRoundState| {
            s.active_officer_ids.push("20310".into());
            s.actions
                .push(action(ActionKind::Tower, "PAD_ActiveBlueprint", id));
        }
    };
    assert_ratio(buffed("Fortress", buy("401")).damage, plain.damage, 1.36);
    let defended = buffed("Fortress", buy("5"));
    assert_ratio(defended.hp_per_member, plain.hp_per_member, 1.15);
    assert_ratio(defended.damage, plain.damage, 1.12);
    let undone = buffed("Fortress", |s| {
        buy("5")(s);
        s.actions[0].undone = true;
    });
    assert_eq!(undone.hp_per_member, plain.hp_per_member);
}

#[test]
fn tower_skills_last_for_the_round_they_are_bought_in() {
    let buy = |id: &'static str| {
        move |s: &mut PlayerRoundState| {
            s.actions
                .push(action(ActionKind::Tower, "PAD_ActiveEnergyTowerSkill", id));
        }
    };
    let plain = buffed("Fortress", |_| {});
    assert_eq!(buffed("Fortress", buy("5")).range, plain.range + 15.0);
    assert_eq!(buffed("Fortress", buy("6")).speed, plain.speed + 3.0);
    let melee = buffed("Rhino", |_| {});
    assert_eq!(buffed("Rhino", buy("5")).range, melee.range);
}

#[test]
fn techs_apply_values_the_catalog_lacks() {
    let plain = buffed("Wasp", |_| {});
    // Aerial Specialization.
    let teched = buffed("Wasp", |s| s.units[0].tech_ids.push("3206".into()));
    assert_eq!(teched.air_damage, (plain.damage * 1.9).floor());
    assert_eq!(teched.damage, plain.damage);
    assert_eq!(teched.air_range, 30.0);
    // Laser Sights.
    let item = buffed("Wasp", |s| s.units[0].item_id = Some("13030001".into()));
    assert_eq!(item.range, plain.range + 20.0);
}

#[test]
fn every_bundled_effect_belongs_to_a_catalog_entry() {
    let (patch, effects) = (PatchData::bundled(), SimEffects::bundled());
    for id in effects.units.keys() {
        assert!(patch.units.contains_key(id), "unit {id}");
    }
    for id in effects.techs.keys() {
        assert!(
            patch.units.values().any(|u| u.techs.contains_key(id)),
            "tech {id}"
        );
    }
    for id in effects.items.keys() {
        assert!(patch.items.contains_key(id), "item {id}");
    }
    for (id, officer) in &effects.officers {
        assert!(patch.specialists.contains_key(id), "officer {id}");
        let unit = officer.unit.as_ref();
        assert!(unit.is_none_or(|u| patch.units.contains_key(u)), "{id}");
    }
}

#[test]
fn new_units_on_the_enemy_flank_arrive_late() {
    let mut settled = board("Fang", 1, -280.0, 60.0);
    settled.status = UnitStatus::Existing;
    let r = round(
        vec![
            board("Fortress", 1, 0.0, -100.0),
            board("Fortress", 1, 0.0, -150.0),
            board("Fortress", 1, 280.0, 60.0),
            settled,
        ],
        vec![],
    );
    let arrival: Vec<_> = deployed(&r).sides[0]
        .iter()
        .map(|q| q.active_from)
        .collect();
    assert_eq!(arrival[..4], [0.0, 0.0, 8.0, 0.0]);
}

#[test]
fn strikes_and_summons_land_at_their_spell_time() {
    let mut r = round(
        vec![board("Fortress", 1, 0.0, -250.0)],
        vec![board("Crawler", 1, 0.0, 250.0)],
    );
    let caster = r.players.get_mut("a").expect("player a");
    // Orbital Javelin on the Crawlers and a Wasp Swarm.
    caster.active_spells = vec![
        reference("300007", Some((0.0, 250.0))),
        reference("1200003", Some((200.0, 0.0))),
    ];
    let mut battle = deployed(&r);
    for squad in battle.sides.iter_mut().flatten() {
        squad.speed = 0.0;
    }
    let fielded = battle.sides[0].len();
    while battle.elapsed < 2.5 {
        battle.step(0.5);
    }
    assert_eq!(battle.sides[0].len(), fielded + 1);
    assert!(battle.side_alive(1));
    battle.step(0.5);
    let crawlers = battle.outcome().p1_remaining_members;
    assert!(crawlers < battle.sides[1][0].members * 3);
}

#[test]
fn incendiary_bombs_burn_ground_units_of_both_sides() {
    let mut r = round(vec![board("Fortress", 1, 0.0, -10.0)], vec![]);
    let caster = r.players.get_mut("a").expect("player a");
    caster.active_spells = vec![reference("100002", Some((0.0, 0.0)))];
    let mut battle = deployed(&r);
    for _ in 0..8 {
        battle.step(0.5);
    }
    let fortress = &battle.sides[0][0];
    assert_eq!(
        fortress.hp_per_member - fortress.current_lead_hp,
        270.0 * 1.5
    );
    let effect = battle.terrain().active().next().unwrap();
    let id = effect.id;
    assert_eq!(effect.source, terrain::Source::Skill(100002));
    assert_eq!(battle.terrain().active().count(), 1);
    while battle.elapsed < 38.0 {
        battle.step(0.5);
    }
    assert_eq!(battle.terrain().active().count(), 0);
    assert!(battle.terrain().get(id).unwrap().removal.is_some());
}

#[test]
fn sentry_missiles_fire_once_at_an_enemy_in_range() {
    let mut r = round(vec![board("Fortress", 1, 0.0, -100.0)], vec![]);
    r.players.get_mut("b").expect("player b").devices =
        vec![reference("20001", Some((0.0, -30.0)))];
    let mut battle = deployed(&r);
    for _ in 0..8 {
        battle.step(0.5);
    }
    let fortress = &battle.sides[0][0];
    assert_eq!(
        fortress.hp_per_member - fortress.current_lead_hp,
        SENTRY_DAMAGE
    );
    assert!(battle.sentries[1].is_empty());
}

#[test]
fn shield_generators_come_from_devices() {
    let mut r = round(vec![], vec![]);
    let state = r.players.get_mut("a").expect("player a");
    state.devices = vec![reference("10001", Some((10.0, -90.0)))];
    let plain = deployed(&r).barriers[0][0].energy;
    let state = r.players.get_mut("a").expect("player a");
    state.active_officer_ids.push("10007".into());
    assert_ratio(deployed(&r).barriers[0][0].energy, plain, 1.4);
}

#[test]
fn missile_interceptors_negate_sentry_missiles() {
    let mut r = round(vec![board("Fortress", 1, 0.0, -100.0)], vec![]);
    r.players.get_mut("a").expect("player a").devices =
        vec![reference("30001", Some((0.0, -100.0)))];
    r.players.get_mut("b").expect("player b").devices =
        vec![reference("20001", Some((0.0, -30.0)))];
    let mut battle = deployed(&r);
    for _ in 0..8 {
        battle.step(0.5);
    }
    let fortress = &battle.sides[0][0];
    assert_eq!(fortress.current_lead_hp, fortress.hp_per_member);
    assert!(battle.sentries[1].is_empty());
}

#[test]
fn dominion_core_loses_round_immediately_on_death() {
    // Side A has a frontline Typhoon with Dominion Core plus a strong backline of Fortresses
    // that would otherwise win easily; Side B has Raidens + Fortresses right in front of the
    // Typhoon so it dies first.
    let mut typhoon = board("Typhoon", 1, 0.0, -40.0);
    typhoon.item_id = Some("13030010".into());
    let side_a = vec![
        typhoon,
        board("Fortress", 3, -150.0, -240.0),
        board("Fortress", 3, 150.0, -240.0),
    ];
    let side_b = vec![
        board("Raiden", 1, -20.0, 20.0),
        board("Raiden", 1, 20.0, 20.0),
        board("Fortress", 1, 0.0, 40.0),
    ];
    let r = round(side_a, side_b);
    let mut battle = deployed(&r);
    let outcome = battle.run(SimConfig::default());
    assert_eq!(outcome.winner, Some(1));
    assert!(
        outcome.p0_remaining_members > 0,
        "side A should lose while its backline Fortresses are still alive"
    );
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
fn edge_to_edge_reach_and_targeting_account_for_unit_radii() {
    let shooter = SimSquad {
        range: 10.0,
        radius: 5.0,
        ..squad(0, 0.0)
    };
    // Center at y = 45, edge at y = 15 (distance 10 from shooter's edge at y = 5 -> in range).
    let giant = SimSquad {
        radius: 30.0,
        can_target_ground: false,
        ..squad(1, 45.0)
    };
    // Center at y = 40, edge at y = 38 (closer center, but farther edge).
    let small = SimSquad {
        radius: 2.0,
        can_target_ground: false,
        ..squad(1, 40.0)
    };
    let mut battle = Battle::new(vec![shooter], vec![small, giant]);
    battle.experimental = true;
    battle.step(0.25);
    assert_eq!(
        battle.sides[0][0].target,
        Some(1),
        "giant's edge is closer than small's edge"
    );
    assert_eq!(
        battle.sides[1][1].current_lead_hp, 9_990.0,
        "giant is within edge-to-edge reach (10 + 5 + 30 = 45)"
    );
    assert_eq!(battle.sides[1][0].current_lead_hp, 10_000.0);
}

#[test]
fn moving_unit_fires_in_same_tick_when_reaching_range_mid_tick() {
    let runner = SimSquad {
        range: 50.0,
        speed: 20.0,
        attack_interval: 1.0,
        ..squad(0, 0.0)
    };
    // 2 m outside range; at 20 m/s it arrives after 0.1 s of a 0.4 s tick.
    let target = SimSquad {
        can_target_ground: false,
        ..squad(1, 52.0)
    };
    let mut battle = Battle::new(vec![runner], vec![target]);
    battle.experimental = true;
    battle.step(0.4);
    assert_eq!(
        battle.sides[1][0].current_lead_hp, 9_990.0,
        "unit arriving mid-tick should fire before the tick ends"
    );
}

#[test]
fn sub_tick_beam_shots_ramp_within_a_single_tick() {
    let beam = SimSquad {
        beam: true,
        damage: 100.0,
        attack_interval: 0.2,
        ..squad(0, 0.0)
    };
    let target = SimSquad {
        can_target_ground: false,
        ..squad(1, 50.0)
    };
    let mut battle = Battle::new(vec![beam], vec![target]);
    // With dt = 0.4 and interval = 0.2, shots fire at t = 0.0, 0.2, 0.4.
    battle.experimental = true;
    battle.step(0.4);
    let effects = SimEffects::bundled();
    let expected = (100.0 * effects.beam_factor(0.0)).floor()
        + (100.0 * effects.beam_factor(0.2)).floor()
        + (100.0 * effects.beam_factor(0.4)).floor();
    let lost = 10_000.0 - battle.sides[1][0].current_lead_hp;
    assert_eq!(lost, expected);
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
