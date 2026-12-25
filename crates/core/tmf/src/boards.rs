//! Anonymized boards of a duel, one per fought round.
//!
//! The TMF archive has no techs, officers, walls or spells for older builds, so a fight
//! cannot be rebuilt from it. The boards are taken from the replay itself. They follow the
//! domain model instead of an engine format, so a later engine can fight them again.
//!
//! Clients and the server share this anonymizer. A board proves that a match is consistent
//! in itself, not that it was played.

use std::{collections::BTreeMap, io::Read};

use serde::{Deserialize, Serialize};
use tb_domain::{
    ActionRef, DeploymentCheckpoint, MatchMode, PatchData, PlayerRoundOutcome, PlayerRoundState,
    RoundOutcome, RoundSnapshot,
};
use tb_protocol::BOARDS_VERSION;

use crate::error::{Error, Result};

const SIDES: [&str; 2] = ["blue", "red"];
const ZSTD_LEVEL: i32 = 3;
const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;
/// zstd allocates the window a frame declares. 2^23 bytes equal [`MAX_JSON_BYTES`].
const MAX_WINDOW_LOG: u32 = 23;
const MAX_ROUNDS: usize = 64;
/// Applies to every list of a player, so no upload can hand the simulator a huge army. The
/// largest army in 2,694 corpus matches has 51 squads.
const MAX_LIST_LEN: usize = 256;
const MAX_ID_BYTES: usize = 64;
/// Marks a tower upgrade as a blueprint. Tower skills and blueprints share numeric IDs, and
/// `tb_combat::from_snapshot` tells them apart by name.
const BLUEPRINT_PREFIX: &str = "blueprint:";

/// Everything Mechcore needs to fight the rounds of one duel. Holds no player identity and no
/// free text. The players are called `blue` and `red`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchBoards {
    /// [`BOARDS_VERSION`] of the writer.
    pub version: u32,
    pub seed: Option<i32>,
    pub map_id: Option<i32>,
    pub rounds: Vec<RoundSnapshot>,
}

impl MatchBoards {
    /// Read the fought rounds of a `.grbr` replay. Returns `None` for anything but a 1v1, for a
    /// match without a recorded result, and when a round holds text where an ID belongs.
    #[must_use]
    pub fn from_replay(bytes: &[u8]) -> Option<Self> {
        let game = tb_grbr::parse_replay(bytes, "", Some(PatchData::bundled())).ok()?;
        let [blue, red] = game.meta.players.as_slice() else {
            return None;
        };
        if game.meta.mode != MatchMode::OneVsOne {
            return None;
        }
        let ids = [blue.id.as_str(), red.id.as_str()];
        let boards = Self {
            version: BOARDS_VERSION,
            seed: tb_combat::recorded_seed(bytes),
            map_id: game.meta.map_id.as_deref().and_then(|id| id.parse().ok()),
            rounds: game
                .rounds
                .iter()
                .filter_map(|round| anonymize(round, ids))
                .collect(),
        };
        boards.check().ok()?;
        Some(boards)
    }

    /// Serialize for upload and storage. [`Self::decode`] does the checking, so values built by
    /// hand must follow the anonymized form to be readable again.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let json = serde_json::to_vec(self)?;
        Ok(zstd::stream::encode_all(json.as_slice(), ZSTD_LEVEL)?)
    }

    /// Read boards from an untrusted upload. Accepts only what [`Self::from_replay`] and
    /// [`Self::encode`] produce.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let json = decompress(bytes)?;
        let boards: Self = serde_json::from_slice(&json)?;
        boards.check()?;
        // Serde skips fields it does not know, and those could carry any text.
        if serde_json::to_vec(&boards)? != json {
            return Err(Error::Boards("not in the written form"));
        }
        Ok(boards)
    }

    fn check(&self) -> Result<()> {
        if self.version != BOARDS_VERSION {
            return Err(Error::Boards("unsupported version"));
        }
        if self.rounds.is_empty() || self.rounds.len() > MAX_ROUNDS {
            return Err(Error::Boards("unsupported number of rounds"));
        }
        if !self
            .rounds
            .is_sorted_by(|a, b| a.round_number < b.round_number)
        {
            return Err(Error::Boards("rounds are not in ascending order"));
        }
        for round in &self.rounds {
            round.players.values().try_for_each(check_player)?;
            if anonymize(round, SIDES).as_ref() != Some(round) {
                return Err(Error::Boards("round is not anonymized"));
            }
        }
        Ok(())
    }
}

/// Decompress exactly one frame. zstd would also read legacy formats, further frames and
/// frames it skips, which can hold anything.
fn decompress(bytes: &[u8]) -> Result<Vec<u8>> {
    if !bytes.starts_with(&zstd::zstd_safe::MAGICNUMBER.to_le_bytes()) {
        return Err(Error::Boards("not a zstd frame"));
    }
    let mut decoder = zstd::stream::read::Decoder::with_buffer(bytes)?.single_frame();
    decoder.window_log_max(MAX_WINDOW_LOG)?;
    let mut json = Vec::new();
    let limit = u64::try_from(MAX_JSON_BYTES)?.saturating_add(1);
    decoder.by_ref().take(limit).read_to_end(&mut json)?;
    if json.len() > MAX_JSON_BYTES {
        return Err(Error::Boards("too large"));
    }
    if !decoder.finish().is_empty() {
        return Err(Error::Boards("data after the frame"));
    }
    Ok(json)
}

/// Keep what takes part in the fight and its result. Returns `None` for a round without a
/// recorded result, such as the one a player conceded.
///
/// The player state is listed field by field, so a new domain field is a compile error here
/// instead of a leak.
fn anonymize(round: &RoundSnapshot, ids: [&str; 2]) -> Option<RoundSnapshot> {
    let outcome = round.outcome.as_ref()?;
    let mut players = BTreeMap::new();
    let mut results = Vec::with_capacity(SIDES.len());
    for (side, id) in SIDES.into_iter().zip(ids) {
        let result = outcome.player(id)?;
        result.result?;
        results.push(PlayerRoundOutcome {
            player_id: side.to_owned(),
            result: result.result,
            reactor_hp_before: result.reactor_hp_before,
            reactor_hp_after: result.reactor_hp_after,
            damage_dealt: result.damage_dealt,
            alive_mech_count: result.alive_mech_count,
            fight: None,
        });
        let state = round.players.get(id)?;
        players.insert(
            side.to_owned(),
            PlayerRoundState {
                checkpoint: DeploymentCheckpoint {
                    constructions: state.standing_constructions().cloned().collect(),
                    standing_zones: state.checkpoint.standing_zones.clone(),
                    tower_strengthen_levels: state.checkpoint.tower_strengthen_levels.clone(),
                    ..DeploymentCheckpoint::default()
                },
                player_id: side.to_owned(),
                specialist_id: state.specialist_id.clone(),
                active_officer_ids: state.active_officer_ids.clone(),
                supply_spent: state.supply_spent,
                checkpoint_supply: state.checkpoint_supply,
                supply_available: state.supply_available,
                estimated_army_value: state.estimated_army_value,
                deployments_used: state.deployments_used,
                reactor_hp: state.reactor_hp,
                unlocked_units: state.unlocked_units.clone(),
                active_spells: state.active_spells.iter().map(spell).collect(),
                tower_upgrades: state.tower_upgrades.iter().map(tower_upgrade).collect(),
                devices: state.devices.iter().map(device).collect(),
                units: state.units.clone(),
                removed_units: Vec::new(),
                actions: Vec::new(),
            },
        );
    }
    Some(RoundSnapshot {
        round_number: round.round_number,
        players,
        outcome: Some(RoundOutcome {
            source: outcome.source,
            players: results,
        }),
    })
}

/// The ID alone. Whether it is unknown depends on the catalog of the reader.
fn reference(id: &str) -> ActionRef {
    ActionRef {
        additional_positions: Vec::new(),
        id: id.to_owned(),
        name: String::new(),
        is_unknown: false,
        position: None,
    }
}

fn spell(spell: &ActionRef) -> ActionRef {
    ActionRef {
        additional_positions: spell.additional_positions.clone(),
        position: spell.position,
        ..reference(&spell.id)
    }
}

fn device(device: &ActionRef) -> ActionRef {
    ActionRef {
        position: device.position,
        ..reference(&device.id)
    }
}

/// Uses the same test for blueprints as `tb_combat::from_snapshot`.
fn tower_upgrade(upgrade: &ActionRef) -> ActionRef {
    let blueprint = upgrade.name.starts_with(BLUEPRINT_PREFIX)
        || PatchData::bundled()
            .blueprints
            .get(&upgrade.id)
            .is_some_and(|entry| entry.name == upgrade.name);
    let mut out = reference(&upgrade.id);
    if blueprint {
        out.name = format!("{BLUEPRINT_PREFIX}{}", upgrade.id);
    }
    out
}

/// Bound every list and refuse IDs that could hold text.
fn check_player(state: &PlayerRoundState) -> Result<()> {
    let checkpoint = &state.checkpoint;
    let references = || {
        [&state.active_spells, &state.tower_upgrades, &state.devices]
            .into_iter()
            .flatten()
    };
    let mut lengths = [
        state.units.len(),
        state.removed_units.len(),
        state.actions.len(),
        state.active_officer_ids.len(),
        state.unlocked_units.len(),
        state.active_spells.len(),
        state.tower_upgrades.len(),
        state.devices.len(),
        checkpoint.constructions.len(),
        checkpoint.standing_zones.len(),
        checkpoint.tower_strengthen_levels.len(),
    ]
    .into_iter()
    .chain(references().map(|r| r.additional_positions.len()))
    .chain(
        state
            .units
            .iter()
            .flat_map(|u| [u.tech_ids.len(), u.item_ids.len()]),
    )
    .chain(checkpoint.constructions.iter().map(|c| c.durability.len()))
    .chain(
        checkpoint
            .standing_zones
            .iter()
            .flat_map(|z| [z.positions.len(), z.grid_info.len()]),
    );
    if lengths.any(|len| len > MAX_LIST_LEN) {
        return Err(Error::Boards("list is too long"));
    }
    let mut ids = state
        .units
        .iter()
        .flat_map(|u| {
            [&u.instance_id, &u.unit_id]
                .into_iter()
                .chain(&u.tech_ids)
                .chain(&u.item_id)
        })
        .chain(&state.specialist_id)
        .chain(&state.active_officer_ids)
        .chain(&state.unlocked_units)
        .chain(references().map(|r| &r.id));
    if !ids.all(|id| is_id(id)) {
        return Err(Error::Boards("ID is not a token"));
    }
    Ok(())
}

fn is_id(id: &str) -> bool {
    (1..=MAX_ID_BYTES).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_:.-".contains(&b))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use tb_domain::{ActionKind, MatchSnapshot, RoundAction};

    use super::*;

    const CLEAN: &[u8] = include_bytes!("../../../../fixtures/replays/2409/match-clean-2409.grbr");

    /// Every fixture that is a fought duel, by build.
    const DUELS: [(&str, &[u8]); 10] = [
        ("match-clean-2409", CLEAN),
        (
            "match-equipment-unknown-2409",
            include_bytes!("../../../../fixtures/replays/2409/match-equipment-unknown-2409.grbr"),
        ),
        (
            "match-reversal-2409",
            include_bytes!("../../../../fixtures/replays/2409/match-reversal-2409.grbr"),
        ),
        (
            "overconfidence-2386",
            include_bytes!("../../../../fixtures/replays/overconfidence-2386.grbr"),
        ),
        (
            "ranked-2379",
            include_bytes!("../../../../fixtures/replays/ranked-2379.grbr"),
        ),
        (
            "draws-2379",
            include_bytes!("../../../../fixtures/replays/draws-2379.grbr"),
        ),
        (
            "draw-final-2379",
            include_bytes!("../../../../fixtures/replays/draw-final-2379.grbr"),
        ),
        (
            "survival-2379",
            include_bytes!("../../../../fixtures/replays/survival-2379.grbr"),
        ),
        (
            "ranked-2367",
            include_bytes!("../../../../fixtures/replays/ranked-2367.grbr"),
        ),
        (
            "ranked-2340",
            include_bytes!("../../../../fixtures/replays/ranked-2340.grbr"),
        ),
    ];

    fn parse(replay: &[u8]) -> MatchSnapshot {
        tb_grbr::parse_replay(replay, "", Some(PatchData::bundled())).unwrap()
    }

    fn sample() -> MatchBoards {
        MatchBoards::from_replay(CLEAN).unwrap()
    }

    fn blue(boards: &mut MatchBoards) -> &mut PlayerRoundState {
        boards.rounds[0].players.get_mut("blue").unwrap()
    }

    /// The reason [`MatchBoards::decode`] gives for JSON sent by someone else.
    fn refusal(json: &[u8]) -> String {
        let bytes = zstd::stream::encode_all(json, ZSTD_LEVEL).unwrap();
        MatchBoards::decode(&bytes).unwrap_err().to_string()
    }

    fn refused(change: impl FnOnce(&mut MatchBoards)) -> String {
        let mut boards = sample();
        change(&mut boards);
        MatchBoards::decode(&boards.encode().unwrap())
            .unwrap_err()
            .to_string()
    }

    /// Layout document of one round, or why it has none.
    fn layout(
        round: &RoundSnapshot,
        [blue, red]: [&str; 2],
        boards: &MatchBoards,
    ) -> std::result::Result<tb_combat::Deployment, String> {
        let mut layout = tb_combat::from_snapshot(round, blue, red, boards.map_id)?;
        layout.apply_recorded_seed(boards.seed);
        Ok(layout)
    }

    /// Reactor damage taken by blue and red, as the game recorded it.
    fn recorded_damage(round: &RoundSnapshot) -> Option<[i32; 2]> {
        let outcome = round.outcome.as_ref()?;
        let dealt = |side: &str| i32::try_from(outcome.player(side)?.damage_dealt?).ok();
        let [blue, red] = SIDES;
        Some([dealt(red)?, dealt(blue)?])
    }

    fn collect_strings<'a>(value: &'a serde_json::Value, out: &mut Vec<&'a str>) {
        match value {
            serde_json::Value::String(s) => out.push(s.as_str()),
            serde_json::Value::Array(items) => {
                for item in items {
                    collect_strings(item, out);
                }
            }
            serde_json::Value::Object(map) => {
                for (key, val) in map {
                    out.push(key.as_str());
                    collect_strings(val, out);
                }
            }
            _ => {}
        }
    }

    fn collect_keys<'a>(value: &'a serde_json::Value, out: &mut Vec<&'a str>) {
        match value {
            serde_json::Value::Array(items) => {
                for item in items {
                    collect_keys(item, out);
                }
            }
            serde_json::Value::Object(map) => {
                for (key, val) in map {
                    if !out.contains(&key.as_str()) {
                        out.push(key.as_str());
                    }
                    collect_keys(val, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn boards_survive_encoding_and_name_no_player() {
        for (name, replay) in DUELS {
            let boards = MatchBoards::from_replay(replay).expect(name);
            let encoded = boards.encode().unwrap();
            assert_eq!(MatchBoards::decode(&encoded).unwrap(), boards, "{name}");

            let game = parse(replay);
            let json = serde_json::to_string(&boards).unwrap();
            let mut secrets: Vec<&str> = game.meta.battle_id.iter().map(String::as_str).collect();
            for player in &game.meta.players {
                secrets.extend([player.id.as_str(), player.name.as_str()]);
            }
            assert_eq!(secrets.len(), 5, "{name}");
            for secret in secrets {
                assert!(!secret.is_empty(), "{name}");
                assert!(!json.contains(secret), "{name} leaks {secret}");
            }
            // Whatever a later domain field adds, it must not be free text.
            let value = serde_json::to_value(&boards).unwrap();
            let mut strings = Vec::new();
            collect_strings(&value, &mut strings);
            for s in strings {
                assert!(
                    s.is_empty() || is_id(s),
                    "{name} contains non-token string {s:?}"
                );
            }
            println!(
                "{name}: {} rounds, {} bytes of JSON, {} bytes compressed",
                boards.rounds.len(),
                json.len(),
                encoded.len()
            );
        }
    }

    #[test]
    fn anonymized_rounds_build_the_layouts_of_the_full_replay() {
        for (name, replay) in DUELS {
            let game = parse(replay);
            let [blue, red] = game.meta.players.as_slice() else {
                panic!("{name} is not a duel");
            };
            let encoded = MatchBoards::from_replay(replay)
                .expect(name)
                .encode()
                .unwrap();
            let boards = MatchBoards::decode(&encoded).unwrap();
            for round in &boards.rounds {
                let full = game.round(round.round_number).unwrap();
                let document = |layout: std::result::Result<tb_combat::Deployment, String>| {
                    layout.and_then(|layout| {
                        serde_json::to_value(layout).map_err(|error| error.to_string())
                    })
                };
                assert_eq!(
                    document(layout(round, SIDES, &boards)),
                    document(layout(full, [&blue.id, &red.id], &boards)),
                    "{name} round {}",
                    round.round_number
                );
            }
        }
    }

    #[test]
    fn current_boards_reproduce_the_recorded_damage() {
        std::thread::scope(|scope| {
            for (name, replay) in &DUELS[..3] {
                let boards = MatchBoards::from_replay(replay).expect(name);
                let fought: Vec<_> = boards
                    .rounds
                    .iter()
                    .filter_map(|round| Some((round.clone(), recorded_damage(round)?)))
                    .collect();
                assert!(!fought.is_empty(), "{name} has no recorded damage rounds");
                for (round, recorded) in fought {
                    let boards = MatchBoards {
                        rounds: Vec::new(),
                        ..boards.clone()
                    };
                    scope.spawn(move || {
                        let layout = layout(&round, SIDES, &boards).expect("layout");
                        let simulated = tb_combat::fight(layout, &AtomicBool::new(false)).unwrap();
                        assert_eq!(simulated, recorded, "{name} round {}", round.round_number);
                    });
                }
            }
        });
    }

    #[test]
    fn blueprints_stay_distinct_from_tower_skills_without_their_names() {
        let upgrade = |id: &str, name: &str| {
            tower_upgrade(&ActionRef {
                name: name.to_owned(),
                position: Some(tb_domain::Position { x: 1., y: 2. }),
                is_unknown: true,
                ..reference(id)
            })
        };
        let patch = PatchData::bundled();
        let (skill, blueprint) = (&patch.towers["5"].name, &patch.blueprints["5"].name);
        assert_eq!(upgrade("5", skill), reference("5"));
        assert_eq!(upgrade("5", blueprint).name, "blueprint:5");
        assert_eq!(upgrade("5", "blueprint:call me").name, "blueprint:5");
        assert_eq!(upgrade("strengthen:0", "Strengthen tower 1").name, "");
    }

    #[test]
    fn unknown_ids_are_kept_and_text_in_an_id_yields_no_boards() {
        let xml = std::str::from_utf8(CLEAN).unwrap();
        let officer = |id: &str| {
            let xml = xml.replace("<int>10014</int>", &format!("<int>{id}</int>"));
            MatchBoards::from_replay(xml.as_bytes())
        };
        let mut boards = officer("99999999").unwrap();
        assert_eq!(blue(&mut boards).active_officer_ids, ["99999999"]);
        assert_eq!(officer("Player A was here"), None);
    }

    #[test]
    fn only_fought_duels_have_boards() {
        let brawl = include_bytes!("../../../../fixtures/replays/brawl-2379.grbr");
        let snapshot = include_bytes!("../../../../fixtures/replays/snapshot-2386.grbr");
        assert_eq!(MatchBoards::from_replay(brawl), None);
        assert_eq!(MatchBoards::from_replay(snapshot), None);
        assert_eq!(MatchBoards::from_replay(b"no replay"), None);
    }

    /// A failure means that servers and clients of the current version no longer read each
    /// other. Raise [`BOARDS_VERSION`] with the list.
    #[test]
    fn written_fields_belong_to_the_version() {
        let value = serde_json::to_value(sample()).unwrap();
        let mut fields = Vec::new();
        collect_keys(&value, &mut fields);
        fields.sort_unstable();
        assert_eq!(
            (BOARDS_VERSION, fields.join(" ").as_str()),
            (
                1,
                "actions active_officer_ids active_spells alive_mech_count blue checkpoint \
                 checkpoint_supply construction_targets constructions damage_dealt deployments_used \
                 devices durability estimated_army_value first_round_supply id index instance_id \
                 inventory last_round_supply level loadout map_id max_round_supply name \
                 orientation outcome player_id players position reactor_hp reactor_hp_after \
                 reactor_hp_before red reinforce_items result round_number round_supply_increase \
                 rounds seed sell_supply source specialist_id standing_zones status supply_spent \
                 system_seed tech_ids tower_strengthen_levels tower_upgrades unit_id units \
                 unlocked_units version x y"
            )
        );
    }

    #[test]
    fn decode_bounds_the_expanded_size() {
        let bomb = vec![b' '; 64 * 1024 * 1024];
        assert!(refusal(&bomb).contains("too large"));
        // A frame that declares its size makes zstd allocate a window of that size.
        let declared = zstd::bulk::compress(&bomb, ZSTD_LEVEL).unwrap();
        assert!(MatchBoards::decode(&declared).is_err());
    }

    #[test]
    fn decode_reads_one_frame_and_nothing_else() {
        let encoded = sample().encode().unwrap();
        let skipped = [0x50, 0x2a, 0x4d, 0x18, 4, 0, 0, 0, b't', b'e', b'x', b't'];
        for bytes in [
            Vec::new(),
            b"garbage".to_vec(),
            skipped.to_vec(),
            encoded[..encoded.len() - 1].to_vec(),
            [&skipped, encoded.as_slice()].concat(),
            [encoded.as_slice(), &skipped].concat(),
            [encoded.as_slice(), b"text"].concat(),
            [encoded.as_slice(), &encoded].concat(),
        ] {
            assert!(
                MatchBoards::decode(&bytes).is_err(),
                "{} bytes",
                bytes.len()
            );
        }
        assert!(!refusal(b"{}").is_empty());
        assert!(!refusal(b"\xff\xff").is_empty());
    }

    #[test]
    fn decode_refuses_text_beside_the_known_fields() {
        let json = serde_json::to_string(&sample()).unwrap();
        for changed in [
            json.replacen('{', r#"{"note":"text","#, 1),
            json.replacen(r#""units":["#, r#""note":"text","units":["#, 1),
            format!("{json} "),
        ] {
            assert!(refusal(changed.as_bytes()).contains("written form"));
        }
    }

    #[test]
    fn decode_refuses_other_versions_and_round_lists() {
        assert!(refused(|b| b.version += 1).contains("version"));
        assert!(refused(|b| b.rounds.clear()).contains("number of rounds"));
        let rounds = |count: u32| {
            let mut boards = sample();
            let round = boards.rounds[0].clone();
            boards.rounds = (1..=count)
                .map(|round_number| RoundSnapshot {
                    round_number,
                    ..round.clone()
                })
                .collect();
            MatchBoards::decode(&boards.encode().unwrap())
        };
        assert!(rounds(64).is_ok());
        assert!(
            rounds(65)
                .unwrap_err()
                .to_string()
                .contains("number of rounds")
        );
        assert!(refused(|b| b.rounds.swap(0, 1)).contains("ascending"));
        assert!(refused(|b| b.rounds[1] = b.rounds[0].clone()).contains("ascending"));
    }

    #[test]
    fn decode_refuses_what_the_anonymizer_drops() {
        let changes: [fn(&mut MatchBoards); 8] = [
            |b| {
                let third = blue(b).clone();
                b.rounds[0].players.insert("green".into(), third);
            },
            |b| {
                blue(b).actions.push(RoundAction {
                    kind: ActionKind::Finish,
                    source_type: "PAD_FinishDeploy".into(),
                    instance_id: None,
                    unit_id: None,
                    reference: None,
                    position: None,
                    cost: None,
                    undone: false,
                });
            },
            |b| {
                blue(b).devices.push(ActionRef {
                    name: "call me".into(),
                    ..reference("1")
                });
            },
            |b| {
                blue(b).tower_upgrades.push(ActionRef {
                    name: "blueprint:call me".into(),
                    ..reference("5")
                });
            },
            |b| blue(b).player_id = "Player A".into(),
            |b| blue(b).checkpoint.inventory.push(1),
            |b| b.rounds[0].outcome = None,
            |b| {
                let outcome = b.rounds[0].outcome.as_mut().unwrap();
                outcome.players[0].fight = Some(tb_domain::FightReportDetails::default());
            },
        ];
        for (index, change) in changes.into_iter().enumerate() {
            assert!(refused(change).contains("not anonymized"), "change {index}");
        }
    }

    #[test]
    fn decode_refuses_text_in_ids_and_long_lists() {
        let ids: [fn(&mut PlayerRoundState, String); 7] = [
            |p, id| p.units[0].instance_id = id,
            |p, id| p.units[0].unit_id = id,
            |p, id| p.units[0].tech_ids.push(id),
            |p, id| p.units[0].item_id = Some(id),
            |p, id| p.specialist_id = Some(id),
            |p, id| p.unlocked_units.push(id),
            |p, id| p.active_spells.push(reference(&id)),
        ];
        for (index, set) in ids.into_iter().enumerate() {
            for id in ["", "call me", "\u{e4}", &"1".repeat(65)] {
                let reason = refused(|b| set(blue(b), id.to_owned()));
                assert!(reason.contains("token"), "field {index}, {id:?}: {reason}");
            }
        }
        let army = |size: usize| {
            let mut boards = sample();
            let unit = blue(&mut boards).units[0].clone();
            blue(&mut boards).units = vec![unit; size];
            MatchBoards::decode(&boards.encode().unwrap())
        };
        assert!(army(256).is_ok());
        assert!(army(257).unwrap_err().to_string().contains("too long"));
        assert!(refused(|b| blue(b).units[0].item_ids = vec![1; 257]).contains("too long"));
    }
}
