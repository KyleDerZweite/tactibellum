//! Reconstruction, outcome and consistency tests on anonymized replay fixtures.

use tb_domain::{
    ActionKind, CatalogKind, FightResult, MatchSnapshot, OutcomeSource, PatchData, RoundSnapshot,
    UnitStatus,
};
use tb_grbr::raw::RawAction;
use tb_grbr::xml::{Element, parse_document};
use tb_grbr::{RawReplay, ReplayError, parse_raw_replay, reconstruct, validate::validate};

const RANKED: &str = "ranked-2379.grbr";
const DRAW_FINAL: &str = "draw-final-2379.grbr";
const DRAWS: &str = "draws-2379.grbr";
const BRAWL: &str = "brawl-2379.grbr";

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../../fixtures/replays/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let bytes = std::fs::read(&path).expect("fixture replay readable");
    String::from_utf8(bytes).expect("fixture replay is UTF-8")
}

fn raw(xml: &str) -> RawReplay {
    parse_raw_replay(xml.as_bytes(), "test.grbr").expect("test replay fixture parses")
}

fn rebuild(raw: &RawReplay) -> MatchSnapshot {
    reconstruct(raw, Some(PatchData::bundled()))
}

#[test]
fn ranked_replay_has_no_embedded_mmr() {
    let snapshot = rebuild(&raw(&fixture(RANKED)));
    assert_eq!(snapshot.meta.players.len(), 2);
    assert!(
        snapshot
            .meta
            .players
            .iter()
            .all(|player| player.mmr.is_none())
    );
}

#[test]
fn ranked_replay_joins_log_ratings_by_battle_and_player() {
    use tb_domain::live::{MatchRatings, PlayerRating, apply_match_ratings};

    let mut snapshot = rebuild(&raw(&fixture(RANKED)));
    let mut ratings = MatchRatings::from([(
        "different-battle".to_owned(),
        [(
            "900101".to_owned(),
            PlayerRating {
                mmr: 1900,
                is_ranked: true,
                mmr_delta: None,
            },
        )]
        .into(),
    )]);
    apply_match_ratings(&mut snapshot, &ratings);
    assert_eq!(snapshot.meta.players[0].mmr, None);

    ratings.insert(
        "20260101--00000001".to_owned(),
        [
            (
                "900102".to_owned(),
                PlayerRating {
                    mmr: 1530,
                    is_ranked: false,
                    mmr_delta: None,
                },
            ),
            (
                "900101".to_owned(),
                PlayerRating {
                    mmr: 1420,
                    is_ranked: true,
                    mmr_delta: Some(-21),
                },
            ),
        ]
        .into(),
    );
    apply_match_ratings(&mut snapshot, &ratings);
    assert_eq!(snapshot.meta.players[0].mmr, Some(1420));
    assert_eq!(snapshot.meta.players[0].mmr_delta, Some(-21));
    assert_eq!(snapshot.meta.players[0].is_ranked, Some(true));
    assert_eq!(snapshot.meta.players[1].mmr, Some(1530));
    assert_eq!(snapshot.meta.players[1].is_ranked, Some(false));
}

fn results(round: &RoundSnapshot) -> Vec<Option<FightResult>> {
    round
        .outcome
        .as_ref()
        .map(|o| o.players.iter().map(|p| p.result).collect())
        .unwrap_or_default()
}

fn codes(raw: &RawReplay) -> Vec<String> {
    validate(raw).into_iter().map(|p| p.code).collect()
}

/// A deployment action from an XML snippet such as `<MatchActionData xsi:type="PAD_Undo"/>`.
fn action(xml: &str) -> RawAction {
    let xml = xml.replacen(
        "<MatchActionData",
        r#"<MatchActionData xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance""#,
        1,
    );
    let fields = parse_document(&xml).expect("test action XML parses");
    RawAction {
        source_type: fields
            .attr("type")
            .expect("test action has source type")
            .to_owned(),
        fields,
    }
}

/// Player A's round 1 of the ranked replay with `edit` applied to its actions.
fn ranked_round_one(edit: impl FnOnce(&mut Vec<RawAction>)) -> (RawReplay, MatchSnapshot) {
    let mut replay = raw(&fixture(RANKED));
    edit(
        &mut replay.players[0]
            .rounds
            .iter_mut()
            .find(|r| r.round_number == 1)
            .expect("round one exists")
            .actions,
    );
    let snapshot = rebuild(&replay);
    (replay, snapshot)
}

fn before_finish(actions: &mut Vec<RawAction>, inserted: Vec<RawAction>) {
    let finish = actions
        .iter()
        .position(|a| a.source_type == "PAD_FinishDeploy")
        .expect("fixture has a finish action");
    actions.splice(finish..finish, inserted);
}

fn each_checkpoint(raw: &mut RawReplay, player: usize, mut edit: impl FnMut(u32, &mut Element)) {
    for round in &mut raw.players[player].rounds {
        if let Some(checkpoint) = round.checkpoint.as_mut() {
            edit(round.round_number, checkpoint);
        }
    }
}

fn edit_lists(raw: &mut RawReplay, player: usize, mut edit: impl FnMut(&mut Vec<Element>)) {
    each_checkpoint(raw, player, |_, checkpoint| {
        if let Some(list) = checkpoint.child_mut("roundFightResult") {
            edit(&mut list.children);
        }
    });
}

/// Warnings besides the one every deprecated build carries.
fn other_warnings(snapshot: &MatchSnapshot) -> Vec<&str> {
    snapshot
        .meta
        .warnings
        .iter()
        .map(|warning| warning.message.as_str())
        .filter(|message| !message.contains("This replay is from build"))
        .collect()
}

mod format {
    use super::*;

    const MINIMAL: &str = "<BattleRecord><Version>2379</Version><playerRecords><PlayerRecord><id>1</id></PlayerRecord></playerRecords></BattleRecord>";

    #[test]
    fn deprecated_build_keeps_its_version_and_warns() {
        let xml = MINIMAL.replace("2379", "2.0.0.5.2340");
        let replay =
            tb_grbr::parse_replay(xml.as_bytes(), "test", Some(PatchData::bundled())).unwrap();
        assert_eq!(replay.meta.game_version.as_deref(), Some("2.0.0.5.2340"));
        assert!(
            replay
                .meta
                .warnings
                .iter()
                .any(|w| w.message.contains("from build 2340"))
        );
    }

    #[test]
    fn rejects_missing_or_unsupported_builds() {
        let error = |xml: &str| parse_raw_replay(xml.as_bytes(), "t").unwrap_err();
        assert_eq!(
            error(&MINIMAL.replace("<Version>2379</Version>", "")),
            ReplayError::MissingVersion
        );
        assert_eq!(
            error(&MINIMAL.replace("2379", "2339")),
            ReplayError::UnsupportedBuild(2339)
        );
        assert_eq!(
            error(&MINIMAL.replace("2379", "2.1.0.3.2400")),
            ReplayError::UnsupportedBuild(2400)
        );
        assert_eq!(
            error(&MINIMAL.replace("2379", "23790")),
            ReplayError::UnsupportedBuild(23790)
        );
    }

    #[test]
    fn builds_an_empty_match_with_a_warning() {
        let m = rebuild(&raw(MINIMAL));
        assert!(m.rounds.is_empty());
        assert!(
            m.meta
                .warnings
                .iter()
                .any(|w| w.message == "The replay contains no deployment rounds.")
        );
    }

    #[test]
    fn keeps_unknown_action_payloads() {
        let (replay, m) = ranked_round_one(|actions| {
            before_finish(
                actions,
                vec![action(
                    r#"<MatchActionData xsi:type="PAD_Experimental"><Data>payload</Data></MatchActionData>"#,
                )],
            );
        });
        let source = replay.players[0]
            .round(1)
            .unwrap()
            .actions
            .iter()
            .find(|a| a.source_type == "PAD_Experimental")
            .unwrap();
        assert_eq!(source.fields.field("Data"), Some("payload"));
        let logged = m.rounds[0].players["900101"]
            .actions
            .iter()
            .find(|a| a.source_type == "PAD_Experimental")
            .unwrap();
        assert_eq!(logged.kind, ActionKind::Unknown);
        assert!(
            m.meta
                .warnings
                .iter()
                .any(|w| w.message == "Unsupported action: PAD_Experimental.")
        );
    }
}

mod deployment {
    use super::*;

    #[test]
    fn rebuilds_a_ranked_opening_round() {
        let m = rebuild(&raw(&fixture(RANKED)));
        assert!(m.is_one_vs_one());
        assert_eq!(
            m.rounds.iter().map(|r| r.round_number).collect::<Vec<_>>(),
            (1..=6).collect::<Vec<_>>()
        );
        let a = &m.rounds[0].players["900101"];
        let kinds: Vec<_> = a.actions.iter().map(|x| x.kind).collect();
        use ActionKind::{Buy, Finish, Move, Unlock};
        assert_eq!(
            kinds,
            [
                Move, Move, Move, Move, Move, Unlock, Buy, Buy, Move, Move, Finish
            ]
        );
        assert_eq!((a.units.len(), a.deployments_used), (7, 2));
        assert!(a.units.iter().all(|u| u.position_known));
        let crawler = PatchData::bundled().unit("10").unwrap();
        assert_eq!(
            a.supply_spent,
            crawler.unlock_cost.unwrap_or(0.0) + 2.0 * crawler.cost
        );
        let new: Vec<_> = a
            .units
            .iter()
            .filter(|u| u.status == UnitStatus::New)
            .map(|u| (u.instance_id.as_str(), u.unit_id.as_str()))
            .collect();
        assert_eq!(new, [("5", "10"), ("6", "10")]);
    }

    #[test]
    fn applies_upgrades_and_commander_skills_in_round_two() {
        let m = rebuild(&raw(&fixture(RANKED)));
        let a = &m.rounds[1].players["900101"];
        let level = |id: &str| {
            a.units
                .iter()
                .find(|u| u.instance_id == id)
                .map(|u| u.level)
        };
        assert_eq!((level("7"), level("8")), (Some(2), Some(2)));
        let spells: Vec<_> = a
            .actions
            .iter()
            .filter(|x| x.kind == ActionKind::Spell)
            .map(|x| x.reference.as_ref().unwrap().id.as_str())
            .collect();
        assert_eq!(spells, ["1100001", "1100001"]);
    }

    #[test]
    fn reads_fitted_equipment_from_the_newer_list() {
        let m = rebuild(&raw(&fixture("overconfidence-2386.grbr")));
        let equipped: Vec<_> = m
            .rounds
            .iter()
            .flat_map(|round| round.players.values())
            .filter_map(|state| state.units.iter().find_map(|unit| unit.item_id.clone()))
            .collect();
        assert!(!equipped.is_empty());
        assert!(equipped.iter().all(|id| id != "0"));
    }

    #[test]
    fn resolves_skills_granted_before_the_next_checkpoint() {
        let m = rebuild(&raw(&fixture("draws-2379.grbr")));
        let spell_ids = |round_number: u32| -> Vec<String> {
            m.rounds
                .iter()
                .find(|round| round.round_number == round_number)
                .unwrap()
                .players["900102"]
                .actions
                .iter()
                .filter(|action| action.kind == ActionKind::Spell)
                .map(|action| action.reference.as_ref().unwrap().id.clone())
                .collect()
        };
        assert_eq!(spell_ids(1), ["1100001"]);
        assert_eq!(spell_ids(5), ["1100001", "1100001"]);
        assert_eq!(other_warnings(&m), [""; 0]);
        let brawl = rebuild(&raw(&fixture(BRAWL)));
        let state = &brawl.rounds[4].players["900102"];
        let released: Vec<_> = state
            .actions
            .iter()
            .filter(|action| action.kind == ActionKind::Spell)
            .map(|action| action.reference.as_ref().unwrap().id.as_str())
            .collect();
        assert_eq!(released, ["1500002", "1500001", "1200006"]);
        assert!(
            brawl
                .meta
                .warnings
                .iter()
                .all(|warning| !warning.message.contains("Commander skill index"))
        );
    }

    #[test]
    fn records_unknown_unit_and_tech_ids_per_round() {
        let (_, m) = ranked_round_one(|actions| {
            before_finish(
                actions,
                vec![
                    action(
                        r#"<MatchActionData xsi:type="PAD_UnlockUnit"><UID>4021</UID></MatchActionData>"#,
                    ),
                    action(
                        r#"<MatchActionData xsi:type="PAD_UpgradeTechnology"><UID>10</UID><TechID>9999</TechID></MatchActionData>"#,
                    ),
                ],
            );
        });
        let has = |kind, id: &str| {
            m.meta.unknown_ids.iter().any(|u| {
                u.kind == kind && u.id == id && u.round_number == 1 && u.player_id == "900101"
            })
        };
        assert!(has(CatalogKind::Unit, "4021") && has(CatalogKind::Tech, "9999"));
        let tech = m.rounds[0].players["900101"]
            .actions
            .iter()
            .find(|x| x.kind == ActionKind::Tech)
            .unwrap();
        assert!(tech.reference.as_ref().unwrap().is_unknown);
        assert!(
            m.rounds[0].players["900101"]
                .units
                .iter()
                .filter(|u| u.unit_id == "10")
                .all(|u| u.tech_ids == ["9999"])
        );
    }

    #[test]
    fn elite_recruitment_raises_the_level_of_subsequent_buys() {
        let (_, baseline) = ranked_round_one(|_| {});
        let (_, changed) = ranked_round_one(|actions| {
            let buy = actions
                .iter()
                .position(|a| a.source_type == "PAD_BuyUnit")
                .unwrap();
            actions.insert(buy, action(r#"<MatchActionData xsi:type="PAD_ActiveEnergyTowerSkill"><SkillID>4</SkillID></MatchActionData>"#));
        });
        let before = &baseline.rounds[0].players["900101"].units;
        let after = &changed.rounds[0].players["900101"].units;
        assert!(before.iter().any(|u| u.status == UnitStatus::New));
        for unit in before {
            let other = after
                .iter()
                .find(|u| u.instance_id == unit.instance_id)
                .unwrap();
            assert_eq!(
                other.level,
                unit.level + u8::from(unit.status == UnitStatus::New)
            );
        }
    }

    #[test]
    fn recruits_at_level_two_with_the_elite_specialist() {
        let mut replay = raw(&fixture(RANKED));
        let officers = Element {
            name: "officers".into(),
            children: vec![Element::leaf("int", "10002"), Element::leaf("int", "20032")],
            ..Default::default()
        };
        replay.players[0]
            .rounds
            .iter_mut()
            .find(|r| r.round_number == 1)
            .unwrap()
            .checkpoint
            .as_mut()
            .unwrap()
            .set_child(officers);
        let m = rebuild(&replay);
        let a = &m.rounds[0].players["900101"];
        assert_eq!(a.specialist_id.as_deref(), Some("10002"));
        assert!(
            a.units
                .iter()
                .filter(|u| u.status == UnitStatus::New)
                .all(|u| u.level == 2)
        );
    }

    #[test]
    fn specialist_squads_take_the_first_index_of_their_round() {
        let bought = |m: &MatchSnapshot| -> Vec<(u32, String)> {
            m.round(2).unwrap().players["900101"]
                .units
                .iter()
                .filter(|u| u.status == UnitStatus::New)
                .map(|u| (u.instance_id.parse().unwrap(), u.unit_id.clone()))
                .collect()
        };
        let mut replay = raw(&fixture(RANKED));
        // The recorded upgrades address the original indices.
        for round in &mut replay.players[0].rounds {
            round.actions.retain(|a| a.source_type != "PAD_UpgradeUnit");
        }
        let baseline = bought(&rebuild(&replay));
        assert!(!baseline.is_empty());
        each_checkpoint(&mut replay, 0, |round, checkpoint| {
            if round == 2 {
                checkpoint.set_child(Element {
                    name: "officers".into(),
                    children: vec![Element::leaf("int", "20029")],
                    ..Default::default()
                });
            }
        });
        let m = rebuild(&replay);
        // Marksman Specialist delivers a level 3 Marksman as round 2 opens.
        let first = baseline[0].0;
        let state = &m.round(2).unwrap().players["900101"];
        let squad = state
            .units
            .iter()
            .find(|u| u.instance_id == first.to_string())
            .unwrap();
        assert_eq!((squad.unit_id.as_str(), squad.level), ("2", 3));
        // Purchases follow it.
        let shifted: Vec<_> = baseline.into_iter().map(|(i, id)| (i + 1, id)).collect();
        assert_eq!(bought(&m)[1..], shifted);
    }

    #[test]
    fn a_repeated_skill_card_grants_a_second_copy() {
        let (_, m) = ranked_round_one(|actions| {
            let card = r#"<MatchActionData xsi:type="PAD_ChooseReinforceItem"><ID>1200003</ID></MatchActionData>"#;
            let release = |slot: u32| {
                action(&format!(
                    r#"<MatchActionData xsi:type="PAD_ReleaseCommanderSkill"><ID>0</ID><SkillIndex>{slot}</SkillIndex><Positions><MapVector><x>12</x><y>17</y></MapVector></Positions></MatchActionData>"#
                ))
            };
            before_finish(
                actions,
                vec![action(card), action(card), release(0), release(1)],
            );
        });
        let spells = &m.rounds[0].players["900101"].active_spells;
        assert_eq!(spells.iter().filter(|s| s.id == "1200003").count(), 2);
    }

    #[test]
    fn reconstructs_encoded_unit_drops_with_either_prefix() {
        for id in ["1012210", "3012210"] {
            let (_, m) = ranked_round_one(|actions| {
                before_finish(
                    actions,
                    vec![action(&format!(
                        r#"<MatchActionData xsi:type="PAD_ChooseReinforceItem"><ID>{id}</ID></MatchActionData>"#
                    ))],
                );
            });
            let a = &m.rounds[0].players["900101"];
            let dropped: Vec<_> = a
                .units
                .iter()
                .filter(|u| u.instance_id == "7" || u.instance_id == "8")
                .map(|u| (u.unit_id.as_str(), u.level))
                .collect();
            assert_eq!(dropped, [("10", 2), ("10", 2)], "{id}");
            assert_eq!(a.deployments_used, 2, "{id}");
            let logged = a
                .actions
                .iter()
                .find(|x| x.kind == ActionKind::Reinforcement)
                .unwrap();
            assert_eq!(logged.unit_id.as_deref(), Some("10"));
        }
    }

    #[test]
    fn identifies_unlogged_spawns_from_the_next_checkpoint() {
        let (_, m) = ranked_round_one(|actions| actions.retain(|a| a.source_type != "PAD_BuyUnit"));
        let a = &m.rounds[0].players["900101"];
        assert_eq!(a.deployments_used, 0);
        let spawned: Vec<_> = a
            .units
            .iter()
            .filter(|u| u.status == UnitStatus::New)
            .map(|u| (u.instance_id.as_str(), u.unit_id.as_str(), u.position_known))
            .collect();
        // The moves reach index 6 first; index 5 lies below the next free index then.
        assert_eq!(spawned, [("6", "10", true)]);
        assert!(
            m.meta
                .warnings
                .iter()
                .any(|w| w.message == "Move cannot resolve unit index 5 or its coordinates.")
        );
        assert!(
            m.meta
                .warnings
                .iter()
                .any(|w| w.message.contains("appeared without a deployment action"))
        );
    }

    #[test]
    fn rolls_back_undone_buys_and_cancelled_spells() {
        let (_, m) = ranked_round_one(|actions| {
            let second_buy = actions
                .iter()
                .rposition(|a| a.source_type == "PAD_BuyUnit")
                .unwrap();
            actions.insert(
                second_buy + 1,
                action(r#"<MatchActionData xsi:type="PAD_Undo"/>"#),
            );
            before_finish(
                actions,
                vec![
                    action(
                        r#"<MatchActionData xsi:type="PAD_ReleaseCommanderSkill"><ID>300001</ID><SkillIndex>2</SkillIndex><Positions><MapVector><x>12</x><y>17</y></MapVector><MapVector><x>29</x><y>41</y></MapVector></Positions></MatchActionData>"#,
                    ),
                    action(
                        r#"<MatchActionData xsi:type="PAD_CancelReleaseCommanderSkill"><ID>0</ID><SkillIndex>2</SkillIndex></MatchActionData>"#,
                    ),
                ],
            );
        });
        let a = &m.rounds[0].players["900101"];
        let buys: Vec<_> = a
            .actions
            .iter()
            .filter(|x| x.kind == ActionKind::Buy)
            .map(|x| x.undone)
            .collect();
        assert_eq!(buys, [false, true]);
        assert_eq!(a.deployments_used, 1);
        assert!(a.active_spells.is_empty());
        let spell = a
            .actions
            .iter()
            .find(|x| x.kind == ActionKind::Spell)
            .unwrap();
        assert!(spell.undone);
        let extra = &spell.reference.as_ref().unwrap().additional_positions;
        assert_eq!(extra.len(), 1);
        assert_eq!((extra[0].x, extra[0].y), (29., 41.));
        assert_eq!(spell.position.map(|p| (p.x, p.y)), Some((12.0, 17.0)));
        let undo = a
            .actions
            .iter()
            .rfind(|x| x.kind == ActionKind::Undo)
            .unwrap();
        assert_eq!(undo.reference.as_ref().unwrap().id, "300001");
    }

    #[test]
    fn refuses_a_buy_into_an_occupied_index() {
        let (_, m) = ranked_round_one(|actions| {
            before_finish(
                actions,
                vec![action(
                    r#"<MatchActionData xsi:type="PAD_BuyUnit"><UID>15</UID><UIDX>2</UIDX></MatchActionData>"#,
                )],
            );
        });
        assert!(
            m.meta
                .warnings
                .iter()
                .any(|w| w.message.contains("occupied unit index 2"))
        );
        assert_eq!(m.rounds[0].players["900101"].deployments_used, 2);
    }
}

mod outcomes {
    use super::*;

    #[test]
    fn real_replays_are_consistent_and_settled() {
        for name in [RANKED, DRAW_FINAL, DRAWS, BRAWL] {
            let m = rebuild(&raw(&fixture(name)));
            assert_eq!(m.meta.problems, [], "{name}");
            assert!(m.meta.result.settled, "{name}: {:?}", m.meta.result);
        }
    }

    #[test]
    fn labels_every_ranked_fight_with_matching_damage() {
        let m = rebuild(&raw(&fixture(RANKED)));
        let (a, b) = (&m.meta.players[0].id, &m.meta.players[1].id);
        assert_eq!(&m.meta.result.winner_player_ids, std::slice::from_ref(b));
        for round in &m.rounds {
            let outcome = round.outcome.as_ref().unwrap();
            assert_eq!(outcome.source, OutcomeSource::FightResultList);
            let (loser, winner) = (outcome.player(a).unwrap(), outcome.player(b).unwrap());
            assert_eq!(
                (loser.result, winner.result),
                (Some(FightResult::Lose), Some(FightResult::Win))
            );
            if let (Some(before), Some(after)) = (loser.reactor_hp_before, loser.reactor_hp_after) {
                assert_eq!(
                    winner.damage_dealt,
                    Some(before - after),
                    "round {}",
                    round.round_number
                );
                assert_eq!(winner.reactor_hp_before, winner.reactor_hp_after);
            }
        }
    }

    /// A draw costs both reactors HP, and each side's damage is the other's loss.
    #[test]
    fn a_draw_costs_both_players_hp() {
        let m = rebuild(&raw(&fixture(DRAWS)));
        let round = m.round(4).unwrap();
        assert_eq!(
            results(round),
            [Some(FightResult::Draw), Some(FightResult::Draw)]
        );
        let players = &round.outcome.as_ref().unwrap().players;
        for (me, other) in [(0, 1), (1, 0)] {
            let lost =
                players[me].reactor_hp_before.unwrap() - players[me].reactor_hp_after.unwrap();
            assert!(lost > 0);
            assert_eq!(players[other].damage_dealt, Some(lost));
        }
    }

    /// When a draw empties one reactor, its player reads `Lose` and the survivor `Deuce` and wins.
    #[test]
    fn a_draw_that_empties_a_reactor_ends_the_match() {
        let m = rebuild(&raw(&fixture(DRAW_FINAL)));
        let last = m.rounds.last().unwrap();
        assert_eq!(
            results(last),
            [Some(FightResult::Lose), Some(FightResult::Draw)]
        );
        assert_eq!(
            &m.meta.result.winner_player_ids,
            std::slice::from_ref(&m.meta.players[1].id)
        );
    }

    /// The final fight is the players' last round even when match checkpoints run longer.
    #[test]
    fn a_trailing_match_checkpoint_keeps_the_final_draw() {
        let mut replay = raw(&fixture(DRAW_FINAL));
        let next = replay.round_numbers.last().unwrap() + 1;
        let fields = Element {
            name: "MatchSnapshotData".into(),
            children: vec![Element::leaf("round", &next.to_string())],
            ..Default::default()
        };
        replay
            .match_checkpoints
            .push(tb_grbr::raw::RawMatchCheckpoint {
                round_number: next,
                fields,
            });
        replay.round_numbers.push(next);
        assert_eq!(validate(&replay), []);
        let m = rebuild(&replay);
        assert_eq!(
            results(m.round(next - 1).unwrap()),
            [Some(FightResult::Lose), Some(FightResult::Draw)]
        );
        assert!(m.meta.result.settled);
    }

    /// Deuce against Lose is only valid as the final fight; earlier it contradicts itself.
    #[test]
    fn a_reactor_emptying_draw_before_the_last_fight_is_inconsistent() {
        let mut replay = raw(&fixture(DRAW_FINAL));
        edit_lists(&mut replay, 0, |list| list[0].text = "Deuce".into());
        assert!(codes(&replay).contains(&"fight-results".into()));
        assert!(
            results(&rebuild(&replay).rounds[0])
                .iter()
                .all(Option::is_none)
        );
    }

    #[test]
    fn brawls_keep_results_and_skip_one_versus_one_checks() {
        let parsed = raw(&fixture(BRAWL));
        assert_eq!(parsed.players.len(), 9);
        assert!(parsed.players[..4].iter().all(|p| !p.is_ffa_center));
        assert!(parsed.players[4..].iter().all(|p| p.is_ffa_center));
        assert_eq!(
            parsed.players[..4]
                .iter()
                .map(|p| p.team.as_deref())
                .collect::<Vec<_>>(),
            [Some("0"), Some("1"), Some("2"), Some("3")]
        );
        assert!(
            parsed.players[4..]
                .iter()
                .all(|p| p.team.as_deref() == Some("4"))
        );

        let m = rebuild(&parsed);
        assert_eq!(m.meta.players.len(), 4);
        assert!(
            !m.meta
                .warnings
                .iter()
                .any(|w| w.message == "Player round is missing from the replay.")
        );
        assert_eq!(m.meta.result.winner_player_ids.len(), 1);
        assert!(
            m.rounds
                .iter()
                .all(|r| results(r).len() == 4 && results(r).iter().all(Option::is_some))
        );
        // Brawl reactors count score upward.
        assert!(
            m.round(2)
                .unwrap()
                .outcome
                .as_ref()
                .unwrap()
                .players
                .iter()
                .all(|p| p.reactor_hp_after > p.reactor_hp_before)
        );
    }

    fn synthetic_two_vs_two(
        results_by_player: [&[&str]; 4],
        extra_last_action: Option<(usize, &str)>,
    ) -> String {
        let rounds_count = results_by_player[0].len();
        let mut players_xml = String::new();
        for (idx, res_list) in results_by_player.iter().enumerate() {
            let pid = 910101 + idx;
            let name = format!("Player {}", (b'A' + idx as u8) as char);
            let fight_results: String = res_list
                .iter()
                .map(|r| format!("<FightResultType>{r}</FightResultType>"))
                .collect();
            let mut round_records = String::new();
            for r in 1..=rounds_count {
                let mut actions = String::new();
                if r == rounds_count
                    && let Some((target, act)) = extra_last_action
                    && target == idx
                {
                    actions.push_str(act);
                }
                actions.push_str(r#"<MatchActionData xsi:type="PAD_FinishDeploy"/>"#);
                round_records.push_str(&format!(
                    "<PlayerRoundRecord><round>{r}</round><playerData><units/><reactorCore>3000</reactorCore><roundFightResult>{fight_results}</roundFightResult></playerData><actionRecords>{actions}</actionRecords></PlayerRoundRecord>"
                ));
            }
            players_xml.push_str(&format!(
                "<PlayerRecord><id>{pid}</id><name>{name}</name><data><team>0</team><MaxReactorCore>3000</MaxReactorCore></data><playerRoundRecords>{round_records}</playerRoundRecords></PlayerRecord>"
            ));
        }
        format!(
            r#"<BattleRecord xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><Version>2386</Version><BattleInfo><BattleID>20260101--00000002</BattleID><MapID>2021</MapID><MatchMode>VS_2_2</MatchMode><MaxRound>40</MaxRound></BattleInfo><playerRecords>{players_xml}</playerRecords></BattleRecord>"#
        )
    }

    #[test]
    fn two_vs_two_infers_teams_and_team_outcomes() {
        let xml = synthetic_two_vs_two(
            [
                &["Win", "Lose", "Win"],
                &["Win", "Lose", "Win"],
                &["Lose", "Win", "Lose"],
                &["Lose", "Win", "Lose"],
            ],
            None,
        );
        let parsed = raw(&xml);
        assert_eq!(parsed.players.len(), 4);
        assert_eq!(
            parsed.players.iter().map(|p| p.index).collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
        assert!(parsed.players.iter().all(|p| !p.is_ffa_center));
        assert_eq!(
            parsed
                .players
                .iter()
                .map(|p| p.team.as_deref())
                .collect::<Vec<_>>(),
            [Some("0"), Some("0"), Some("1"), Some("1")]
        );

        let m = rebuild(&parsed);
        assert_eq!(m.meta.players.len(), 4);
        assert_eq!(other_warnings(&m), [""; 0]);
        assert_eq!(m.meta.result.winner_player_ids, ["910101", "910102"]);
        assert_eq!(m.meta.result.conceded_by, None);
        assert!(m.meta.result.settled);
        assert_eq!(
            results(&m.rounds[0]),
            [
                Some(FightResult::Win),
                Some(FightResult::Win),
                Some(FightResult::Lose),
                Some(FightResult::Lose),
            ]
        );
    }

    #[test]
    fn two_vs_two_concession_awards_win_to_opposing_team() {
        let xml = synthetic_two_vs_two(
            [
                &["Win", "Lose"],
                &["Win", "Lose"],
                &["Lose", "Win"],
                &["Lose", "Win"],
            ],
            Some((2, r#"<MatchActionData xsi:type="PAD_GiveUp"/>"#)),
        );
        let m = rebuild(&raw(&xml));
        assert_eq!(m.meta.result.conceded_by.as_deref(), Some("910103"));
        assert_eq!(m.meta.result.winner_player_ids, ["910101", "910102"]);
        assert!(m.meta.result.settled);
        assert!(m.rounds.last().unwrap().outcome.is_none());
    }

    #[test]
    fn two_vs_two_final_reactor_emptying_draw_settles_for_surviving_team() {
        let xml = synthetic_two_vs_two(
            [
                &["Win", "Deuce"],
                &["Win", "Deuce"],
                &["Lose", "Lose"],
                &["Lose", "Lose"],
            ],
            None,
        );
        let m = rebuild(&raw(&xml));
        assert_eq!(m.meta.result.winner_player_ids, ["910101", "910102"]);
        assert!(m.meta.result.settled);
    }

    #[test]
    fn two_vs_two_shares_team_lead_reactor_hp_across_snapshot_and_outcomes() {
        let xml = synthetic_two_vs_two(
            [
                &["Win", "Lose"],
                &["Win", "Lose"],
                &["Lose", "Win"],
                &["Lose", "Win"],
            ],
            None,
        );
        // Default 2v2 teams: slots 0 & 1 on team "0", slots 2 & 3 on team "1".
        // Only team leads (slots 0 and 2) have updated reactorCore; allies stay at 3000.
        let mut replay = raw(&xml);
        let set_hp = |r: &mut RawReplay, player: usize, round_num: u32, hp: &str| {
            r.players[player]
                .rounds
                .iter_mut()
                .find(|round| round.round_number == round_num)
                .unwrap()
                .checkpoint
                .as_mut()
                .unwrap()
                .set_child(Element::leaf("reactorCore", hp));
        };
        set_hp(&mut replay, 0, 1, "3000");
        set_hp(&mut replay, 0, 2, "2600");
        set_hp(&mut replay, 1, 1, "3000");
        set_hp(&mut replay, 1, 2, "3000");
        set_hp(&mut replay, 2, 1, "3000");
        set_hp(&mut replay, 2, 2, "2100");
        set_hp(&mut replay, 3, 1, "3000");
        set_hp(&mut replay, 3, 2, "3000");

        let m = rebuild(&replay);
        assert_eq!(m.rounds[1].players["910101"].reactor_hp, Some(2600));
        assert_eq!(m.rounds[1].players["910102"].reactor_hp, Some(2600));
        assert_eq!(m.rounds[1].players["910103"].reactor_hp, Some(2100));
        assert_eq!(m.rounds[1].players["910104"].reactor_hp, Some(2100));

        let r1_out = m.rounds[0].outcome.as_ref().unwrap();
        assert_eq!(
            r1_out
                .players
                .iter()
                .map(|p| (p.reactor_hp_before, p.reactor_hp_after))
                .collect::<Vec<_>>(),
            [
                (Some(3000), Some(2600)),
                (Some(3000), Some(2600)),
                (Some(3000), Some(2100)),
                (Some(3000), Some(2100)),
            ]
        );

        // Explicit teams (0 & 2 on "A", 1 & 3 on "B") are preserved.
        let mut explicit = replay.clone();
        explicit.players[0].team = Some("A".into());
        explicit.players[1].team = Some("B".into());
        explicit.players[2].team = Some("A".into());
        explicit.players[3].team = Some("B".into());
        set_hp(&mut explicit, 0, 2, "2400");
        set_hp(&mut explicit, 1, 2, "1900");
        set_hp(&mut explicit, 2, 2, "3000");
        set_hp(&mut explicit, 3, 2, "3000");

        let m = rebuild(&explicit);
        assert_eq!(m.rounds[1].players["910101"].reactor_hp, Some(2400));
        assert_eq!(m.rounds[1].players["910102"].reactor_hp, Some(1900));
        assert_eq!(m.rounds[1].players["910103"].reactor_hp, Some(2400));
        assert_eq!(m.rounds[1].players["910104"].reactor_hp, Some(1900));
        let r1_out = m.rounds[0].outcome.as_ref().unwrap();
        assert_eq!(
            r1_out
                .players
                .iter()
                .map(|p| p.reactor_hp_after)
                .collect::<Vec<_>>(),
            [Some(2400), Some(1900), Some(2400), Some(1900)]
        );

        // Unknown teams make no guesses and keep each player's own recorded HP.
        let mut unknown = replay;
        for player in &mut unknown.players {
            player.team = None;
        }
        let m = rebuild(&unknown);
        assert_eq!(m.rounds[1].players["910101"].reactor_hp, Some(2600));
        assert_eq!(m.rounds[1].players["910102"].reactor_hp, Some(3000));
        assert_eq!(m.rounds[1].players["910103"].reactor_hp, Some(2100));
        assert_eq!(m.rounds[1].players["910104"].reactor_hp, Some(3000));
        let r1_out = m.rounds[0].outcome.as_ref().unwrap();
        assert_eq!(
            r1_out
                .players
                .iter()
                .map(|p| p.reactor_hp_after)
                .collect::<Vec<_>>(),
            [Some(2600), Some(3000), Some(2100), Some(3000)]
        );
    }

    #[test]
    fn every_listed_loss_costs_reactor_hp() {
        let mut checked = 0;
        for name in [RANKED, DRAW_FINAL, DRAWS] {
            let m = rebuild(&raw(&fixture(name)));
            for player in m
                .rounds
                .iter()
                .filter_map(|r| r.outcome.as_ref())
                .flat_map(|o| &o.players)
            {
                if let (Some(result), Some(before), Some(after)) = (
                    player.result,
                    player.reactor_hp_before,
                    player.reactor_hp_after,
                ) {
                    assert_eq!(result == FightResult::Win, after == before, "{name}");
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 30);
    }

    #[test]
    fn a_concession_during_deployment_ends_the_match_a_fight_early() {
        let mut replay = raw(&fixture(RANKED));
        replay.players[0]
            .rounds
            .last_mut()
            .unwrap()
            .actions
            .insert(0, action(r#"<MatchActionData xsi:type="PAD_GiveUp"/>"#));
        let (loser, winner) = (replay.players[0].id.clone(), replay.players[1].id.clone());
        let m = rebuild(&replay);
        assert_eq!(m.meta.result.winner_player_ids, [winner]);
        assert_eq!(m.meta.result.conceded_by, Some(loser.clone()));
        let last = m.rounds.last().unwrap();
        assert!(last.outcome.is_none(), "the last round was never fought");
        assert_eq!(last.players[&loser].actions[0].kind, ActionKind::Concede);
    }

    #[test]
    fn a_concession_after_finishing_deployment_keeps_the_fight() {
        let mut replay = raw(&fixture(RANKED));
        replay.players[0]
            .rounds
            .last_mut()
            .unwrap()
            .actions
            .push(action(r#"<MatchActionData xsi:type="PAD_GiveUp"/>"#));
        let m = rebuild(&replay);
        assert_eq!(m.meta.result.conceded_by, None);
        assert!(
            results(m.rounds.last().unwrap())
                .iter()
                .all(Option::is_some)
        );
    }

    #[test]
    fn short_result_lists_stay_unknown() {
        let mut replay = raw(&fixture(RANKED));
        for player in 0..2 {
            edit_lists(&mut replay, player, |list| {
                list.pop();
            });
        }
        let m = rebuild(&replay);
        assert!(m.meta.result.winner_player_ids.is_empty());
        assert!(!m.meta.result.settled);
        assert!(
            results(m.rounds.last().unwrap())
                .iter()
                .all(Option::is_none)
        );
    }
}

mod consistency {
    use super::*;

    #[test]
    fn edits_to_armies_and_match_ids_are_caught() {
        let mut moved = raw(&fixture(RANKED));
        let round = moved.players[0]
            .rounds
            .iter_mut()
            .find(|r| r.round_number == 3)
            .unwrap();
        let unit = round
            .checkpoint
            .as_mut()
            .unwrap()
            .child_mut("units")
            .unwrap()
            .children
            .first_mut()
            .unwrap();
        unit.child_mut("Position")
            .unwrap()
            .set_child(Element::leaf("x", "12345"));
        assert!(codes(&moved).contains(&"army-mismatch".into()));

        let mut bad_id = raw(&fixture(RANKED));
        bad_id
            .battle_info
            .set_child(Element::leaf("BattleID", "not-a-battle"));
        assert!(codes(&bad_id).contains(&"battle-id".into()));
        bad_id
            .battle_info
            .set_child(Element::leaf("BattleID", "25-01-27__20-36-14-492"));
        assert!(codes(&bad_id).contains(&"offline".into()));
    }

    #[test]
    fn forged_short_and_unknown_results_are_caught() {
        let flip = |e: &mut Element| {
            e.text = if e.text.trim() == "Win" {
                "Lose"
            } else {
                "Win"
            }
            .into()
        };
        let mut forged = raw(&fixture(RANKED));
        edit_lists(&mut forged, 0, |list| list.iter_mut().for_each(flip));
        let found = codes(&forged);
        assert!(
            found.contains(&"results-hp".into()) && found.contains(&"fight-results".into()),
            "{found:?}"
        );

        let mut both = raw(&fixture(RANKED));
        for player in 0..2 {
            edit_lists(&mut both, player, |list| list.iter_mut().for_each(flip));
        }
        assert!(codes(&both).contains(&"results-hp".into()));

        let mut short = raw(&fixture(RANKED));
        edit_lists(&mut short, 1, |list| {
            list.pop();
        });
        assert!(codes(&short).contains(&"fight-results".into()));

        let mut garbage = raw(&fixture(RANKED));
        edit_lists(&mut garbage, 0, |list| list[0].text = "Banana".into());
        assert!(codes(&garbage).contains(&"fight-results".into()));
        assert!(
            results(&rebuild(&garbage).rounds[0])
                .iter()
                .all(Option::is_none)
        );
    }
}

#[test]
fn checkpoint_inventory_excludes_each_fitted_copy() {
    let mut replay = raw(&fixture(RANKED));
    each_checkpoint(&mut replay, 0, |_, data| {
        let Some(unit) = data.child_mut("units").and_then(|u| u.children.first_mut()) else {
            return;
        };
        unit.set_child(
            tb_grbr::xml::parse_document(
                r#"<equipments><equipment data="17"/><equipment data="19"/></equipments>"#,
            )
            .unwrap(),
        );
        unit.set_child(Element::leaf("SellSupply", "-1"));
        data.set_child(tb_grbr::xml::parse_document("<equipmentDatas><EquipmentData><id>17</id></EquipmentData><EquipmentData><id>19</id></EquipmentData><EquipmentData><id>17</id></EquipmentData></equipmentDatas>").unwrap());
    });
    let snapshot = rebuild(&replay);
    let state = snapshot
        .rounds
        .iter()
        .map(|r| &r.players[&replay.players[0].id])
        .find(|s| s.units.iter().any(|u| u.item_ids == [17, 19]))
        .unwrap();
    assert_eq!(state.checkpoint.inventory, [17]);
    assert!(state.units.iter().any(|u| u.sell_supply == Some(-1)));
    assert!(!state.checkpoint.loadout.is_empty());
}

#[test]
fn checkpoint_preserves_wall_and_retained_skill_geometry() {
    let mut replay = raw(&fixture(RANKED));
    each_checkpoint(&mut replay, 0, |_, data| {
        data.set_child(tb_grbr::xml::parse_document("<constructionSnapshotDatas><ConstructionSnapshotData><Index>7</Index><ID>1</ID><Position><x>-140</x><y>-55</y></Position><durability><int>-1</int></durability></ConstructionSnapshotData></constructionSnapshotDatas>").unwrap());
        data.set_child(tb_grbr::xml::parse_document("<commanderSkills><CommanderSkillData><index>1</index><id>800001</id><isActive>false</isActive><coolingRound>2</coolingRound><getRound>3</getRound><rangeItems><CommanderSkillRangeItemData><positions><Vector2Int><x>4</x><y>-131</y></Vector2Int></positions><activeState>3</activeState><round>0</round></CommanderSkillRangeItemData></rangeItems></CommanderSkillData></commanderSkills>").unwrap());
        data.set_child(
            tb_grbr::xml::parse_document("<bluepints><int>3</int><int>5</int></bluepints>")
                .unwrap(),
        );
        data.set_child(
            tb_grbr::xml::parse_document("<energyTowerSkills><int>1</int></energyTowerSkills>")
                .unwrap(),
        );
        data.set_child(
            tb_grbr::xml::parse_document(
                "<towerStrengthenLevels><int>0</int><int>2</int></towerStrengthenLevels>",
            )
            .unwrap(),
        );
    });
    let snapshot = rebuild(&replay);
    let cp = &snapshot.rounds[0].players[&replay.players[0].id].checkpoint;
    assert_eq!(cp.constructions[0].durability, [-1]);
    assert_eq!(cp.constructions[0].index, 7);
    assert_eq!(cp.standing_zones[0].positions[0].y, -131.);
    assert_eq!(cp.blueprints, [3, 5]);
    assert_eq!(cp.energy_tower_skills, [1]);
    assert_eq!(cp.tower_strengthen_levels, [0, 2]);
    assert_eq!(cp.commander_skills[0].index, 1);
    assert_eq!(cp.commander_skills[0].id, 800001);
    assert!(!cp.commander_skills[0].is_active);
    assert_eq!(cp.commander_skills[0].cooling_round, 2);
    assert_eq!(cp.commander_skills[0].get_round, Some(3));
}

#[test]
fn preserves_battle_info_header_fields() {
    let snapshot = rebuild(&raw(&fixture(RANKED)));
    let info = snapshot.meta.battle_info.as_ref().expect("BattleInfo");
    assert_eq!(
        info.battle_id.as_deref(),
        snapshot.meta.battle_id.as_deref()
    );
    assert_eq!(info.map_id.as_deref(), snapshot.meta.map_id.as_deref());
    assert_eq!(info.match_mode.as_deref(), Some("VS_1_1"));
    assert!(info.max_round.is_some());
    assert!(info.deploy_time.is_some());
    assert!(info.game_mode.is_some());
}

#[test]
fn parses_fight_report_constructions_and_survivors() {
    let snapshot = rebuild(&raw(&fixture("overconfidence-2386.grbr")));
    let fight = snapshot
        .rounds
        .iter()
        .find_map(|round| {
            round
                .outcome
                .as_ref()?
                .players
                .iter()
                .find_map(|p| p.fight.as_ref())
        })
        .expect("fight report");
    assert!(!fight.constructions.is_empty());
    assert!(fight.constructions.iter().all(|c| c.id > 0));
    let survivors = snapshot
        .rounds
        .iter()
        .flat_map(|round| round.outcome.iter())
        .flat_map(|outcome| &outcome.players)
        .filter_map(|p| p.fight.as_ref())
        .flat_map(|fight| &fight.survivors)
        .collect::<Vec<_>>();
    assert!(!survivors.is_empty());
    assert!(
        survivors
            .iter()
            .any(|u| u.position_known && u.instance_id != "0")
    );
    assert!(
        snapshot
            .rounds
            .iter()
            .flat_map(|round| round.outcome.iter())
            .flat_map(|outcome| &outcome.players)
            .filter_map(|p| p.fight.as_ref())
            .any(|fight| !fight.item_hashes.is_empty())
    );
}

#[test]
fn parses_fight_report_devices_and_retained_skills() {
    let mut replay = raw(&fixture(RANKED));
    let checkpoint = replay
        .match_checkpoints
        .iter_mut()
        .find(|c| c.round_number == 2)
        .unwrap();
    let report = checkpoint
        .fields
        .child_mut("lastFightResult")
        .unwrap()
        .child_mut("Reports")
        .unwrap()
        .child_mut("FightReport")
        .unwrap();
    report.set_child(
        parse_document(
            "<Contraptions><ContraptionData><index>0</index><id>20001</id><position><x>-141</x><y>172</y></position></ContraptionData></Contraptions>",
        )
        .unwrap(),
    );
    report.set_child(
        parse_document(
            "<CommanderSkills><CommanderSkillData><index>1</index><id>800001</id><rangeItems><CommanderSkillRangeItemData><positions><Vector2Int><x>-135</x><y>-85</y></Vector2Int></positions><activeState>3</activeState><round>0</round></CommanderSkillRangeItemData></rangeItems></CommanderSkillData></CommanderSkills>",
        )
        .unwrap(),
    );
    let snapshot = rebuild(&replay);
    let fight = snapshot
        .rounds
        .iter()
        .find(|r| r.round_number == 1)
        .unwrap()
        .outcome
        .as_ref()
        .unwrap()
        .players[0]
        .fight
        .as_ref()
        .unwrap();
    assert_eq!(fight.contraptions.len(), 1);
    assert_eq!(fight.contraptions[0].id, 20001);
    assert_eq!(
        (
            fight.contraptions[0].position.x,
            fight.contraptions[0].position.y
        ),
        (-141.0, 172.0)
    );
    assert_eq!(fight.standing_zones.len(), 1);
    assert_eq!(fight.standing_zones[0].skill_id, 800001);
    assert_eq!(fight.standing_zones[0].positions[0].x, -135.0);
}

mod build2409 {
    use super::*;
    use tb_grbr::SUPPORTED_BUILDS;
    use tb_grbr::{BuildFamily, CURRENT_BUILD};

    const REVERSAL: &str = "2409/match-reversal-2409.grbr";
    const UNKNOWN_EQUIPMENT: &str = "2409/match-equipment-unknown-2409.grbr";
    const CLEAN: &str = "2409/match-clean-2409.grbr";

    fn rebuild_named(name: &str) -> (RawReplay, MatchSnapshot) {
        let replay = raw(&fixture(name));
        let snapshot = rebuild(&replay);
        (replay, snapshot)
    }

    #[test]
    fn build_families_and_supported_builds_are_strict() {
        for build in [2340, 2367, 2379, 2386] {
            assert_eq!(
                BuildFamily::from_build(build),
                Some(BuildFamily::Modern2379)
            );
        }
        assert_eq!(BuildFamily::from_build(2409), Some(BuildFamily::Build2409));
        assert_eq!(BuildFamily::from_build(2408), None);
        assert!(SUPPORTED_BUILDS.contains(&2409));
        let error = parse_raw_replay(
            b"<BattleRecord><Version>2408</Version><playerRecords><PlayerRecord><id>1</id></PlayerRecord></playerRecords></BattleRecord>",
            "test",
        )
        .unwrap_err();
        assert_eq!(error, ReplayError::UnsupportedBuild(2408));
    }

    #[test]
    fn every_supported_build_reconstructs_cleanly_and_settled() {
        let cases: [(u64, &str); 5] = [
            (2340, "ranked-2340.grbr"),
            (2367, "ranked-2367.grbr"),
            (2379, RANKED),
            (2386, "overconfidence-2386.grbr"),
            (2409, CLEAN),
        ];
        for (build, name) in cases {
            let xml = fixture(name);
            let replay = raw(&xml);
            assert_eq!(replay.build(), Some(build), "{name}");
            assert_eq!(validate(&replay), [], "{name}: {:?}", validate(&replay));
            let snapshot = rebuild(&replay);
            assert!(snapshot.meta.problems.is_empty(), "{name}");
            assert_eq!(other_warnings(&snapshot), [""; 0], "{build}");
            assert_eq!(
                snapshot.meta.warnings.is_empty(),
                build == CURRENT_BUILD,
                "{build}"
            );
            assert!(snapshot.meta.result.settled, "{build}");
            assert!(!snapshot.rounds.is_empty(), "{build}");
            assert!(
                snapshot.rounds.iter().all(|round| {
                    let outcome = round.outcome.as_ref().expect("round outcome");
                    assert_eq!(outcome.players.len(), 2);
                    outcome.players.iter().all(|player| player.result.is_some())
                }),
                "{build} outcome incomplete"
            );
        }
    }

    #[test]
    fn final_round_result_comes_from_match_end_standings() {
        let (raw, snapshot) = rebuild_named(REVERSAL);
        let last = snapshot.rounds.last().unwrap();
        assert_eq!(last.round_number, 12);
        assert_eq!(
            results(last),
            [Some(FightResult::Win), Some(FightResult::Lose)]
        );
        assert_eq!(
            &snapshot.meta.result.winner_player_ids,
            std::slice::from_ref(&snapshot.meta.players[0].id)
        );
        // The normalized cumulative list contains one result per fight, including the last.
        let last_list = raw.players[0]
            .round(12)
            .unwrap()
            .checkpoint
            .as_ref()
            .unwrap()
            .child("roundFightResult")
            .unwrap();
        assert_eq!(last_list.children_named("FightResultType").count(), 12);
        let round11 = snapshot.round(11).unwrap();
        assert_eq!(
            results(round11),
            [Some(FightResult::Lose), Some(FightResult::Win)]
        );
        assert_eq!(validate(&raw), []);

        let (_, reversed) = rebuild_named(UNKNOWN_EQUIPMENT);
        let last = reversed.rounds.last().unwrap();
        assert_eq!(
            results(last),
            [Some(FightResult::Lose), Some(FightResult::Win)]
        );
        assert_eq!(
            &reversed.meta.result.winner_player_ids,
            std::slice::from_ref(&reversed.meta.players[1].id)
        );
    }

    #[test]
    fn equipment_indices_resolve_through_equipment_data_index() {
        let (_, snapshot) = rebuild_named(REVERSAL);
        let item_ids: Vec<i32> = snapshot
            .rounds
            .iter()
            .flat_map(|round| round.players.values())
            .flat_map(|state| state.units.iter())
            .flat_map(|unit| unit.item_ids.iter().copied())
            .collect();
        assert!(item_ids.contains(&13030009));
        assert!(item_ids.contains(&13030001));
        assert!(item_ids.contains(&13030523));
        assert!(item_ids.contains(&13030006));
        assert!(item_ids.iter().all(|id| !(1..=15).contains(id)));
        let resolved_actions: Vec<&str> = snapshot
            .rounds
            .iter()
            .flat_map(|round| round.players.values())
            .flat_map(|state| state.actions.iter())
            .filter(|action| action.kind == ActionKind::Item)
            .filter_map(|action| action.reference.as_ref())
            .filter(|reference| !reference.is_unknown)
            .map(|reference| reference.id.as_str())
            .collect();
        assert!(resolved_actions.contains(&"13030009"));
        assert!(
            snapshot
                .meta
                .unknown_ids
                .iter()
                .all(|unknown| !(unknown.kind == CatalogKind::Item
                    && (1..=15).contains(&unknown.id.parse::<i32>().unwrap_or(0))))
        );
        // Basic Equipment Specialist drew this final-round item from the player's random
        // stream. No checkpoint follows, so it stays a typed unknown item.
        assert!(
            snapshot
                .meta
                .unknown_ids
                .iter()
                .any(|unknown| { unknown.kind == CatalogKind::Item && unknown.id == "eidx:16" })
        );
        let unknown_action = snapshot
            .rounds
            .iter()
            .flat_map(|round| round.players.values())
            .flat_map(|state| state.actions.iter())
            .filter(|action| action.kind == ActionKind::Item)
            .filter_map(|action| action.reference.as_ref())
            .find(|reference| reference.id == "eidx:16")
            .expect("typed fallback reference");
        assert!(unknown_action.is_unknown);
        assert_eq!(unknown_action.name, "Unknown Item #eidx:16");
    }

    #[test]
    fn final_round_equipment_resolves_through_the_card_that_granted_it() {
        let (replay, snapshot) = rebuild_named(UNKNOWN_EQUIPMENT);
        assert!(
            snapshot
                .meta
                .unknown_ids
                .iter()
                .all(|unknown| unknown.kind != CatalogKind::Item)
        );
        let last = snapshot.rounds.last().unwrap();
        assert_eq!(last.round_number, 10);
        let equipped = |seat: usize| -> Vec<String> {
            last.players[&replay.players[seat].id]
                .actions
                .iter()
                .filter(|action| action.kind == ActionKind::Item)
                .filter_map(|action| action.reference.as_ref())
                .map(|reference| reference.id.clone())
                .collect()
        };
        // One seat took card 10524, which hands out three copies of one item. The other
        // seat took an item card directly.
        assert_eq!(equipped(0), ["13030521"; 3]);
        assert_eq!(equipped(1), ["13030007"]);
    }

    #[test]
    fn officers_act_in_the_round_they_are_taken() {
        let (replay, snapshot) = rebuild_named(UNKNOWN_EQUIPMENT);
        let state = |round| &snapshot.round(round).unwrap().players[&replay.players[0].id];
        assert!(!state(4).active_officer_ids.iter().any(|id| id == "30703"));
        assert!(state(5).active_officer_ids.iter().any(|id| id == "30703"));
        let bought = |unit: &str| -> Vec<u8> {
            state(5)
                .units
                .iter()
                .filter(|u| u.status == UnitStatus::New && u.unit_id == unit)
                .map(|u| u.level)
                .collect()
        };
        // Elite Mustang covers the Mustangs bought afterwards, not the Crawlers.
        assert_eq!(bought("7"), [2, 2]);
        assert!(bought("10").iter().all(|level| *level == 1));
        // The next checkpoint lists the officer itself. It must not count twice.
        let copies = |round| {
            state(round)
                .active_officer_ids
                .iter()
                .filter(|id| *id == "30703")
                .count()
        };
        assert_eq!((copies(5), copies(6)), (1, 1));
    }

    #[test]
    fn equipment_lookup_uses_index_not_array_position() {
        let xml = r#"<BattleRecord xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
          <Version>2409</Version>
          <playerRecords><PlayerRecord><id>1</id><name>A</name><playerRoundRecords>
            <PlayerRoundRecord><round>1</round>
              <playerData><reactorCore>4500</reactorCore><units><NewUnitData>
                <id>10</id><Index>0</Index><Level>0</Level>
                <Position><x>0</x><y>0</y></Position>
                <equipments><equipment data="0"/></equipments>
              </NewUnitData><NewUnitData>
                <id>10</id><Index>1</Index><Level>0</Level>
                <Position><x>10</x><y>0</y></Position>
                <equipments><equipment data="2"/></equipments>
              </NewUnitData></units>
              <equipmentDatas>
                <EquipmentData><id>13030006</id><index>1</index></EquipmentData>
                <EquipmentData><id>9999999</id><index>2</index></EquipmentData>
                <EquipmentData><id>13030010</id><index>0</index></EquipmentData>
              </equipmentDatas>
              </playerData>
              <actionRecords><MatchActionData xsi:type="PAD_UseEquipment">
                <EIDX>0</EIDX><UnitIndex>0</UnitIndex>
              </MatchActionData></actionRecords>
            </PlayerRoundRecord>
            <PlayerRoundRecord><round>2</round>
              <playerData><reactorCore>4500</reactorCore><units/>
                <equipmentDatas>
                  <EquipmentData><id>13030006</id><index>1</index></EquipmentData>
                  <EquipmentData><id>13030010</id><index>0</index></EquipmentData>
                </equipmentDatas>
              </playerData><actionRecords/>
            </PlayerRoundRecord>
          </playerRoundRecords></PlayerRecord></playerRecords>
        </BattleRecord>"#;
        let replay = raw(xml);
        let round1 = replay.players[0].round(1).unwrap();
        let unit = &round1
            .checkpoint
            .as_ref()
            .unwrap()
            .child("units")
            .unwrap()
            .children[0];
        let data = unit.child("equipments").unwrap().children[0]
            .attr("data")
            .unwrap();
        assert_eq!(data, "13030010");
        assert_eq!(
            round1.actions[0].fields.field("EquipmentID"),
            Some("13030010")
        );
        let snapshot = reconstruct(&replay, Some(PatchData::bundled()));
        let unit = &snapshot.rounds[0].players["1"].units[1];
        assert_eq!(unit.item_ids, [9999999]);
        assert!(
            snapshot
                .meta
                .unknown_ids
                .iter()
                .any(|unknown| { unknown.kind == CatalogKind::Item && unknown.id == "9999999" })
        );
    }

    #[test]
    fn build_2409_new_fields_are_preserved_additively() {
        let (raw, snapshot) = rebuild_named(REVERSAL);
        assert_eq!(raw.battle_info.field("MaxBlueprintLevel"), Some("3"));
        let info = snapshot.meta.battle_info.as_ref().expect("BattleInfo");
        assert_eq!(info.max_blueprint_level, Some(3));
        assert!(raw.match_checkpoints.iter().any(|checkpoint| {
            checkpoint.fields.child("deadCount").is_some()
                && checkpoint.fields.child("RoundExcludeReinforce").is_some()
        }));
        assert!(raw.players.iter().flat_map(|p| &p.rounds).any(|round| {
            round
                .checkpoint
                .as_ref()
                .and_then(|checkpoint| checkpoint.child("shop"))
                .and_then(|shop| shop.child("unitAutoRefreshes"))
                .is_some()
        }));
        assert!(raw.players.iter().flat_map(|p| &p.rounds).any(|round| {
            round
                .actions
                .iter()
                .any(|action| action.fields.child("Params").is_some())
        }));
        assert!(snapshot.rounds.iter().any(|round| {
            round.outcome.as_ref().is_some_and(|outcome| {
                outcome
                    .players
                    .iter()
                    .filter_map(|player| player.fight.as_ref())
                    .any(|fight| !fight.dead_units.is_empty())
            })
        }));
    }
}
