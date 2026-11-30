//! Reconstruction, outcome and consistency tests against the replay fixtures.

use tb_domain::{
    ActionKind, CatalogKind, FightResult, MatchSnapshot, OutcomeSource, PatchData, RoundSnapshot,
    UnitStatus, UnknownIdOccurrence,
};
use tb_grbr::xml::Element;
use tb_grbr::{RawReplay, parse_raw_replay, reconstruct, validate::validate};

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../../fixtures/replays/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    String::from_utf8(std::fs::read(&path).unwrap()).unwrap()
}

fn raw(xml: &str) -> RawReplay {
    parse_raw_replay(xml.as_bytes(), "test.grbr").unwrap()
}

fn rebuild(raw: &RawReplay) -> MatchSnapshot {
    reconstruct(raw, Some(PatchData::bundled()))
}

fn snapshot(xml: &str) -> MatchSnapshot {
    rebuild(&raw(xml))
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

/// Apply `edit` to every round checkpoint of player `player`.
fn each_checkpoint(raw: &mut RawReplay, player: usize, mut edit: impl FnMut(u32, &mut Element)) {
    for round in &mut raw.players[player].rounds {
        let checkpoint = round.checkpoint.get_or_insert_with(|| Element {
            name: "playerData".into(),
            ..Default::default()
        });
        edit(round.round_number, checkpoint);
    }
}

fn result_list(values: &[&str]) -> Element {
    Element {
        name: "roundFightResult".into(),
        children: values
            .iter()
            .map(|v| Element::leaf("FightResultType", v))
            .collect(),
        ..Default::default()
    }
}

/// Every fight result list of `player`, mutably.
fn edit_lists(raw: &mut RawReplay, player: usize, mut edit: impl FnMut(&mut Vec<Element>)) {
    each_checkpoint(raw, player, |_, checkpoint| {
        if let Some(list) = checkpoint.child_mut("roundFightResult") {
            edit(&mut list.children);
        }
    });
}

mod deployment {
    use super::*;

    #[test]
    fn nine_round_golden_board_economy_and_lifecycle() {
        let patch = PatchData::bundled();
        let replay =
            parse_raw_replay(fixture("flank-pressure.grbr").as_bytes(), "demo.grbr").unwrap();
        let m = rebuild(&replay);
        assert_eq!(m.meta.file_name, "demo.grbr");
        assert!(m.is_one_vs_one());
        assert_eq!(m.meta.game_version.as_deref(), Some("2340"));
        assert!(m.meta.unknown_ids.is_empty());
        assert!(m.meta.warnings.is_empty(), "{:?}", m.meta.warnings);
        assert_eq!(
            m.rounds.iter().map(|r| r.round_number).collect::<Vec<_>>(),
            (1..=9).collect::<Vec<_>>()
        );
        let states: Vec<_> = m.rounds.iter().map(|r| &r.players["1"]).collect();
        let counts: Vec<_> = states
            .iter()
            .map(|s| (s.units.len(), s.deployments_used))
            .collect();
        assert_eq!(
            counts,
            [
                (3, 1),
                (4, 1),
                (4, 1),
                (5, 1),
                (6, 1),
                (7, 1),
                (8, 1),
                (9, 1),
                (10, 1)
            ]
        );
        let kinds: Vec<_> = states[0].actions.iter().map(|a| a.kind).collect();
        assert_eq!(
            kinds,
            [
                ActionKind::Buy,
                ActionKind::Move,
                ActionKind::Move,
                ActionKind::Finish
            ]
        );
        let unit = |round: usize, id: &str| {
            states[round]
                .units
                .iter()
                .find(|u| u.instance_id == id)
                .unwrap()
        };
        assert_eq!(unit(1, "1").level, 2);
        assert_eq!(unit(2, "1").level, 2);
        assert_eq!(
            states[2]
                .removed_units
                .iter()
                .map(|u| u.instance_id.as_str())
                .collect::<Vec<_>>(),
            ["0"]
        );
        assert_eq!(states[2].actions[0].kind, ActionKind::Sell);
        assert_eq!(
            states[2].actions[0].reference.as_ref().unwrap().id,
            "900001"
        );
        assert_eq!(states[3].checkpoint_supply, Some(900.0));
        assert_eq!(states[3].supply_available, None);
        let undone: Vec<_> = states[6]
            .actions
            .iter()
            .filter(|a| a.kind == ActionKind::Buy)
            .map(|a| a.undone)
            .collect();
        assert_eq!(undone, [true, false]);
        let veteran = unit(8, "1");
        assert_eq!(
            (veteran.x, veteran.y, veteran.orientation, veteran.level),
            (-48.0, 100.0, Some(90.0), 4)
        );
        assert_eq!(veteran.item_id.as_deref(), Some("13030001"));
        assert_eq!(veteran.tech_ids, ["10215", "10915", "3115"]);
        let last = states[8].units.last().unwrap();
        assert_eq!(
            (last.instance_id.as_str(), last.x, last.y, last.status),
            ("10", -97.0, 146.0, UnitStatus::New)
        );
        let fortress = patch.unit("1").unwrap();
        assert_eq!(
            states[8].supply_spent,
            fortress.unlock_cost.unwrap() + fortress.cost
        );
    }

    #[test]
    fn keeps_empty_rounds_unknown_ids_and_unresolved_positions() {
        let source = raw(&fixture("unknown-and-empty.grbr"));
        let experimental = &source.players[0].rounds[0].actions[3];
        assert_eq!(experimental.source_type, "PAD_Experimental");
        assert_eq!(
            experimental.fields.field("Data"),
            Some("original test payload")
        );
        assert_eq!(experimental.fields.field("ID"), Some("444"));

        let m = rebuild(&source);
        let (first, second, third) = (&m.rounds[0], &m.rounds[1], &m.rounds[2]);
        assert!(first.players["b"].units.is_empty() && first.players["b"].actions.is_empty());
        let unknown = &first.players["a"].units[1];
        assert_eq!(
            (unknown.unit_id.as_str(), unknown.x, unknown.y),
            ("4021", 42.0, -72.0)
        );
        assert_eq!(second.players["a"].units[2].unit_id, "10");
        assert!(!second.players["a"].units[2].position_known);
        assert!(third.players["a"].actions.is_empty());
        let tech = first.players["a"].actions[2].reference.as_ref().unwrap();
        assert_eq!((tech.id.as_str(), tech.is_unknown), ("9999", true));
        assert_eq!(first.players["a"].actions[3].kind, ActionKind::Unknown);
        assert_eq!(
            first.players["a"].actions[3].source_type,
            "PAD_Experimental"
        );
        let occurrence = |kind, id: &str, round_number| UnknownIdOccurrence {
            kind,
            id: id.into(),
            player_id: "a".into(),
            round_number,
        };
        assert!(
            m.meta
                .unknown_ids
                .contains(&occurrence(CatalogKind::Unit, "4021", 1))
        );
        assert!(
            m.meta
                .unknown_ids
                .contains(&occurrence(CatalogKind::Tech, "9999", 2))
        );
    }

    #[test]
    fn builds_an_empty_match_with_a_warning() {
        let minimal = "<BattleRecord><playerRecords><PlayerRecord><id>1</id></PlayerRecord></playerRecords></BattleRecord>";
        let m = snapshot(minimal);
        assert!(m.rounds.is_empty());
        assert!(
            m.meta
                .warnings
                .iter()
                .any(|w| w.message == "The replay contains no deployment rounds.")
        );
    }

    #[test]
    fn matches_a_native_checkpoint_after_elite_specialist_purchases() {
        let m = snapshot(&fixture("reference-2340.grbr"));
        assert_eq!(m.meta.game_version.as_deref(), Some("2340"));
        assert_eq!(m.meta.map_id.as_deref(), Some("1021"));
        assert!(m.is_one_vs_one());
        assert_eq!(
            m.rounds.iter().map(|r| r.round_number).collect::<Vec<_>>(),
            [1, 2]
        );
        assert!(
            m.meta
                .players
                .iter()
                .all(|p| p.team.as_deref() == Some("0"))
        );
        let elite = &m.rounds[0].players["900001"];
        assert_eq!(elite.specialist_id.as_deref(), Some("20032"));
        let new: Vec<_> = elite
            .units
            .iter()
            .filter(|u| u.status == UnitStatus::New)
            .map(|u| (u.instance_id.as_str(), u.unit_id.as_str(), u.level))
            .collect();
        assert_eq!(new, [("5", "9", 2), ("6", "9", 2)]);
    }

    #[test]
    fn keeps_a_nonfirst_elite_specialist_across_a_missing_officer_checkpoint() {
        let mut replay = raw(&fixture("reference-2340.grbr")
            .replace("<int>20032</int>", "<int>10002</int><int>20032</int>"));
        let second = replay.players[0]
            .rounds
            .iter_mut()
            .find(|r| r.round_number == 2)
            .unwrap();
        second
            .checkpoint
            .as_mut()
            .unwrap()
            .remove_child("officers")
            .unwrap();
        let m = rebuild(&replay);
        let (first, second) = (
            &m.rounds[0].players["900001"],
            &m.rounds[1].players["900001"],
        );
        assert_eq!(first.specialist_id.as_deref(), Some("10002"));
        let level = |state: &tb_domain::PlayerRoundState, id: &str| {
            state
                .units
                .iter()
                .find(|u| u.instance_id == id)
                .map(|u| u.level)
        };
        assert_eq!(level(first, "5"), Some(2));
        assert_eq!(level(second, "5"), Some(2));
        assert_eq!((level(second, "8"), level(second, "9")), (Some(2), Some(2)));
    }

    #[test]
    fn reconstructs_an_encoded_unit_drop_without_charging_a_deployment() {
        let xml = fixture("unknown-and-empty.grbr").replacen(
            r#"<MatchActionData xsi:type="PAD_BuyUnit">"#,
            r#"<MatchActionData xsi:type="PAD_ChooseReinforceItem"><ID>1012210</ID><Index>0</Index></MatchActionData>
            <MatchActionData xsi:type="PAD_BuyUnit">"#,
            1,
        );
        let m = snapshot(&xml);
        let a = &m.rounds[0].players["a"];
        assert_eq!(
            (a.actions[0].kind, a.actions[0].unit_id.as_deref()),
            (ActionKind::Reinforcement, Some("10"))
        );
        for id in ["1", "2"] {
            let unit = a.units.iter().find(|u| u.instance_id == id).unwrap();
            assert_eq!(
                (unit.unit_id.as_str(), unit.level, unit.position_known),
                ("10", 2, false)
            );
        }
        let last = a.units.last().unwrap();
        assert_eq!(
            (
                last.unit_id.as_str(),
                last.instance_id.as_str(),
                last.position_known
            ),
            ("4021", "3", false)
        );
        assert_eq!(a.deployments_used, 1);
    }

    #[test]
    fn identifies_an_unlogged_spawn_from_the_next_checkpoint_and_keeps_its_level() {
        let source = fixture("unknown-and-empty.grbr");
        let start = source
            .find(r#"<MatchActionData xsi:type="PAD_BuyUnit">"#)
            .unwrap();
        let end = start
            + source[start..].find("</MatchActionData>").unwrap()
            + "</MatchActionData>".len();
        let mut xml = format!(
            "{}{}{}",
            &source[..start],
            r#"<MatchActionData xsi:type="PAD_MoveUnit"><moveUnitDatas><MoveUnitData>
              <unitID>4021</unitID><unitIndex>1</unitIndex><position><x>42</x><y>-72</y></position>
            </MoveUnitData></moveUnitDatas></MatchActionData>
            <MatchActionData xsi:type="PAD_UpgradeUnit"><UIDX>1</UIDX></MatchActionData>"#,
            &source[end..]
        );
        let spawn = xml.find("<id>4021</id>").unwrap();
        let level = spawn + xml[spawn..].find("<Level>0</Level>").unwrap();
        xml.replace_range(level..level + "<Level>0</Level>".len(), "<Level>1</Level>");

        let m = snapshot(&xml);
        let a = &m.rounds[0].players["a"];
        let unit = &a.units[1];
        assert_eq!(
            (unit.unit_id.as_str(), unit.level, unit.x, unit.y),
            ("4021", 2, 42.0, -72.0)
        );
        assert_eq!(a.deployments_used, 0);
    }

    #[test]
    fn discards_a_spell_when_its_skill_is_cancelled() {
        let xml = fixture("unknown-and-empty.grbr").replacen(
            r#"<MatchActionData xsi:type="PAD_Experimental">"#,
            r#"<MatchActionData xsi:type="PAD_ReleaseCommanderSkill"><ID>300001</ID><SkillIndex>2</SkillIndex>
            <Positions><MapVector><x>12</x><y>17</y></MapVector></Positions></MatchActionData>
            <MatchActionData xsi:type="PAD_CancelReleaseCommanderSkill"><ID>0</ID><SkillIndex>2</SkillIndex></MatchActionData>
            <MatchActionData xsi:type="PAD_Experimental">"#,
            1,
        );
        let m = snapshot(&xml);
        let a = &m.rounds[0].players["a"];
        assert!(a.active_spells.is_empty());
        let (spell, undo) = (&a.actions[3], &a.actions[4]);
        assert_eq!((spell.kind, spell.undone), (ActionKind::Spell, true));
        assert_eq!(spell.position.map(|p| (p.x, p.y)), Some((12.0, 17.0)));
        assert_eq!(undo.kind, ActionKind::Undo);
        assert_eq!(undo.reference.as_ref().unwrap().id, "300001");
    }
}

mod synthetic_results {
    use super::*;

    /// The reference replay with fight results `a` and `b` written as build `build` does.
    fn replay_with_results(build: &str, a: &str, b: &str) -> RawReplay {
        let mut replay = raw(&fixture("reference-2340.grbr"));
        replay.version = Some(build.into());
        for (player, result) in [a, b].into_iter().enumerate() {
            each_checkpoint(&mut replay, player, |round, checkpoint| {
                let pre = if round == 2 { result } else { "Win" };
                checkpoint.set_child(Element::leaf("preRoundFightResult", pre));
                checkpoint.set_child(result_list(&[result, "Deuce"]));
            });
        }
        replay
    }

    #[test]
    fn modern_replays_index_the_listed_results_by_fight() {
        let m = rebuild(&replay_with_results("2340", "Lose", "Win"));
        use FightResult::{Draw, Lose, Win};
        assert_eq!(results(&m.rounds[0]), [Some(Lose), Some(Win)]);
        assert_eq!(results(&m.rounds[1]), [Some(Draw), Some(Draw)]);
        assert_eq!(
            m.rounds[0].outcome.as_ref().unwrap().source,
            OutcomeSource::FightResultList
        );
        assert!(m.meta.result.winner_player_ids.is_empty());
    }

    #[test]
    fn legacy_replays_read_the_next_record_and_drop_contradictions() {
        let m = rebuild(&replay_with_results("2324", "Lose", "Win"));
        assert_eq!(
            results(&m.rounds[0]),
            [Some(FightResult::Lose), Some(FightResult::Win)]
        );
        assert_eq!(
            m.rounds[0].outcome.as_ref().unwrap().source,
            OutcomeSource::NextRoundRecord
        );
        assert!(results(&m.rounds[1]).iter().all(Option::is_none));
        let both_won = rebuild(&replay_with_results("2324", "Win", "Win"));
        assert!(results(&both_won.rounds[0]).iter().all(Option::is_none));
    }

    #[test]
    fn a_deployment_concession_decides_the_match_without_a_fight() {
        let mut replay = replay_with_results("2340", "Lose", "Win");
        let give_up = tb_grbr::raw::RawAction {
            source_type: "PAD_GiveUp".into(),
            fields: Element::default(),
        };
        replay.players[0].rounds.last_mut().unwrap().actions = vec![give_up];
        replay.players[1].rounds.last_mut().unwrap().actions.clear();
        let (loser, winner) = (replay.players[0].id.clone(), replay.players[1].id.clone());
        let m = rebuild(&replay);
        assert_eq!(m.meta.result.winner_player_ids, [winner]);
        assert_eq!(m.meta.result.conceded_by, Some(loser.clone()));
        let last = m.rounds.last().unwrap();
        assert!(last.outcome.is_none());
        assert_eq!(last.players[&loser].actions[0].kind, ActionKind::Concede);
    }

    #[test]
    fn a_concession_after_finishing_deployment_keeps_the_fight() {
        let mut replay = replay_with_results("2340", "Lose", "Win");
        let action = |t: &str| tb_grbr::raw::RawAction {
            source_type: t.into(),
            fields: Element::default(),
        };
        replay.players[0].rounds.last_mut().unwrap().actions =
            vec![action("PAD_FinishDeploy"), action("PAD_GiveUp")];
        let loser = replay.players[0].id.clone();
        let m = rebuild(&replay);
        let last = m.rounds.last().unwrap();
        assert_eq!(
            last.players[&loser].actions.last().unwrap().kind,
            ActionKind::Concede
        );
        assert_eq!(
            results(last),
            [Some(FightResult::Draw), Some(FightResult::Draw)]
        );
        assert_eq!(m.meta.result.conceded_by, None);
        assert!(m.meta.result.winner_player_ids.is_empty());
    }
}

mod real_replays {
    use super::*;

    const REAL: [&str; 5] = [
        "ranked-2379.grbr",
        "upstream/full-2340.grbr",
        "upstream/full-2324.grbr",
        "upstream/full-1425.grbr",
        "upstream/brawl-1503.grbr",
    ];

    #[test]
    fn real_replays_are_consistent_and_settled() {
        for name in REAL {
            let m = snapshot(&fixture(name));
            assert_eq!(m.meta.problems, [], "{name}");
            assert!(m.meta.result.settled, "{name}: {:?}", m.meta.result);
            assert_eq!(m.meta.result.winner_player_ids.len(), 1, "{name}");
        }
    }

    #[test]
    fn ranked_2379_labels_every_fight_with_matching_damage() {
        let m = snapshot(&fixture("ranked-2379.grbr"));
        let (a, b) = (&m.meta.players[0].id, &m.meta.players[1].id);
        assert_eq!(&m.meta.result.winner_player_ids, std::slice::from_ref(b));
        assert_eq!(m.rounds.len(), 6);
        for round in &m.rounds {
            let outcome = round.outcome.as_ref().unwrap();
            assert_eq!(outcome.source, OutcomeSource::FightResultList);
            let (loser, winner) = (outcome.player(a).unwrap(), outcome.player(b).unwrap());
            assert_eq!(
                (loser.result, winner.result),
                (Some(FightResult::Lose), Some(FightResult::Win))
            );
            assert_eq!(round.players[a].reactor_hp, loser.reactor_hp_before);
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
        let unknown: Vec<_> = m
            .unknown_id_report()
            .entries()
            .iter()
            .map(|e| (e.kind, e.id.clone()))
            .collect();
        assert_eq!(
            unknown,
            [
                (CatalogKind::Specialist, "20300".into()),
                (CatalogKind::Specialist, "20310".into())
            ]
        );
    }

    #[test]
    fn every_listed_loss_costs_reactor_hp() {
        let m = snapshot(&fixture("upstream/full-2340.grbr"));
        let mut checked = 0;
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
                assert_eq!(result == FightResult::Lose, after < before);
                checked += 1;
            }
        }
        assert_eq!(checked, 14);
    }

    #[test]
    fn edits_to_armies_and_match_ids_are_caught() {
        let mut moved = raw(&fixture("upstream/full-2324.grbr"));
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

        let mut bad_id = raw(&fixture("upstream/full-2324.grbr"));
        bad_id
            .battle_info
            .set_child(Element::leaf("BattleID", "not-a-battle"));
        assert!(codes(&bad_id).contains(&"battle-id".into()));
        bad_id
            .battle_info
            .set_child(Element::leaf("BattleID", "25-01-27__20-36-14-492"));
        assert!(codes(&bad_id).contains(&"offline".into()));
    }

    /// A fight where every unit dies reads `Win` for both players and costs no reactor HP.
    #[test]
    fn a_draw_both_players_win_is_accepted() {
        let mut drawn = raw(&fixture("upstream/full-2340.grbr"));
        let hp = |raw: &RawReplay, round: u32| -> i64 {
            raw.players[1]
                .round(round)
                .unwrap()
                .checkpoint
                .as_ref()
                .unwrap()
                .field("reactorCore")
                .unwrap()
                .parse()
                .unwrap()
        };
        let lists = tb_grbr::outcome::fight_result_list(&drawn.players[1]);
        let fight = lists.iter().position(|r| *r == "Lose").unwrap() as u32 + 1;
        let cost = hp(&drawn, fight) - hp(&drawn, fight + 1);
        assert!(cost > 0);
        each_checkpoint(&mut drawn, 1, |round, checkpoint| {
            if let Some(list) = checkpoint.child_mut("roundFightResult") {
                list.children[fight as usize - 1].text = "Win".into();
            }
            if round > fight {
                let now: i64 = checkpoint.field("reactorCore").unwrap().parse().unwrap();
                checkpoint.set_child(Element::leaf("reactorCore", &(now + cost).to_string()));
            }
        });
        assert_eq!(validate(&drawn), []);
        let m = rebuild(&drawn);
        assert_eq!(
            results(m.round(fight).unwrap()),
            [Some(FightResult::Win), Some(FightResult::Win)]
        );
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
        let mut forged = raw(&fixture("upstream/full-2340.grbr"));
        edit_lists(&mut forged, 0, |list| list.iter_mut().for_each(flip));
        let found = codes(&forged);
        assert!(
            found.contains(&"results-hp".into()) && found.contains(&"fight-results".into()),
            "{found:?}"
        );

        let mut both = raw(&fixture("upstream/full-2340.grbr"));
        for player in 0..2 {
            edit_lists(&mut both, player, |list| list.iter_mut().for_each(flip));
        }
        assert!(codes(&both).contains(&"results-hp".into()));

        let mut short = raw(&fixture("upstream/full-2340.grbr"));
        edit_lists(&mut short, 1, |list| {
            list.pop();
        });
        assert!(codes(&short).contains(&"fight-results".into()));

        let mut garbage = raw(&fixture("upstream/full-2340.grbr"));
        edit_lists(&mut garbage, 0, |list| list[0].text = "Banana".into());
        assert!(codes(&garbage).contains(&"fight-results".into()));
        assert!(
            results(&rebuild(&garbage).rounds[0])
                .iter()
                .all(Option::is_none)
        );
    }

    #[test]
    fn a_concession_during_deployment_ends_the_match_a_fight_early() {
        let mut replay = raw(&fixture("upstream/full-2340.grbr"));
        let give_up = tb_grbr::raw::RawAction {
            source_type: "PAD_GiveUp".into(),
            fields: Element::default(),
        };
        replay.players[0]
            .rounds
            .last_mut()
            .unwrap()
            .actions
            .insert(0, give_up);
        let (loser, winner) = (replay.players[0].id.clone(), replay.players[1].id.clone());
        let m = rebuild(&replay);
        assert_eq!(m.meta.result.winner_player_ids, [winner]);
        assert_eq!(m.meta.result.conceded_by, Some(loser));
        assert!(
            m.rounds.last().unwrap().outcome.is_none(),
            "fight 8 never happened"
        );
        assert_eq!(
            m.rounds
                .iter()
                .filter(|r| results(r).iter().any(Option::is_some))
                .count(),
            7
        );
    }

    /// From 2340 a fight the list does not cover stays unknown. It never falls back to
    /// `preRoundFightResult`, which reads `Win` for both players.
    #[test]
    fn short_result_lists_stay_unknown() {
        let mut replay = raw(&fixture("upstream/full-2340.grbr"));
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
        for round in &m.rounds {
            let wins = results(round)
                .iter()
                .filter(|r| **r == Some(FightResult::Win))
                .count();
            assert!(wins <= 1, "round {}", round.round_number);
        }
    }

    /// Before 2340 the match is judged by the last record's `preRoundFightResult`. It needs the
    /// round before it recorded: records of round 1 or a gap before the last round say nothing.
    #[test]
    fn legacy_results_need_the_round_before_the_last() {
        let full = snapshot(&fixture("upstream/full-1425.grbr"));
        assert_eq!(full.meta.result.winner_player_ids.len(), 1);
        assert!(full.meta.result.settled);

        let mut early = raw(&fixture("upstream/full-1425.grbr"));
        for player in &mut early.players {
            player.rounds.retain(|r| r.round_number <= 1);
        }
        assert!(rebuild(&early).meta.result.winner_player_ids.is_empty());

        let mut gap = raw(&fixture("upstream/full-1425.grbr"));
        for player in &mut gap.players {
            let last = player.last_round().unwrap();
            player
                .rounds
                .retain(|r| r.round_number == 0 || r.round_number == last);
        }
        let m = rebuild(&gap);
        assert!(m.meta.result.winner_player_ids.is_empty());
        assert!(!m.meta.result.settled);
    }
}
