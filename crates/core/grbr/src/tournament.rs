//! Historical mechcore-replay YAML. Round arrays use blue, red side order.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const EXPECTED_BUILD: &str = "2.0.0.5.2340";

#[derive(Serialize, Deserialize, Debug)]
pub struct Round {
    #[serde(rename = "round")]
    pub number: u32,
    pub hp: [i64; 2],
    pub supply: [i64; 2],
    #[serde(rename = "sell_supply")]
    pub army_value: [i64; 2],
    pub context: [Context; 2],
    pub map_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opening: Option<[Vec<Value>; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reinforce_offers: Option<Value>,
    pub actions: [Vec<Value>; 2],
    pub units: [Vec<Value>; 2],
    pub next_hp: [i64; 2],
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum RawDoc {
    Match {
        build: String,
        map_id: Option<u32>,
    },
    State {
        round: u32,
        reinforce_offers: Option<Value>,
        blue: Box<RawStateSide>,
        red: Box<RawStateSide>,
    },
    Action {
        round: u32,
        blue: Vec<Value>,
        red: Vec<Value>,
    },
    Result {
        round: u32,
        blue: RawResultSide,
        red: RawResultSide,
    },
}

#[derive(Deserialize)]
struct RawStateSide {
    #[serde(flatten)]
    context: Context,
    reactor_core: i64,
    supply: Option<i64>,
    #[serde(default)]
    units: Vec<Value>,
}

#[derive(Deserialize)]
struct RawResultSide {
    reactor_core: i64,
}

// Keep gameplay fields only. In particular, never forward player headers.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Context {
    officers: Vec<String>,
    unlocked_units: Vec<String>,
    techs: Value,
    tower_strengthen_levels: Vec<i32>,
    blueprints: Vec<String>,
    energy_tower_skills: Vec<String>,
    equipments: Vec<String>,
    battle_skills: Vec<serde_yaml_ng::Value>,
    constructions: Vec<Value>,
    contraptions: Vec<Value>,
}

struct PendingRound {
    context: [Context; 2],
    map_id: Option<u32>,
    opening: Option<[Vec<Value>; 2]>,
    reinforce_offers: Option<Value>,
    number: u32,
    hp: [i64; 2],
    supply: [i64; 2],
    army_value: [i64; 2],
    units: [Vec<Value>; 2],
    actions: Option<[Vec<Value>; 2]>,
}

enum Stage {
    ExpectMatch,
    ExpectState { expected_round: u32 },
    ExpectAction { round: u32 },
    ExpectStateOrResult { next_round: u32, last_round: u32 },
    Finished,
}

pub fn parse(bytes: &[u8]) -> Result<Vec<Round>, String> {
    let mut map_id = None;
    let mut opening = None;
    let mut stage = Stage::ExpectMatch;
    let mut rounds = Vec::new();
    let mut pending: Option<PendingRound> = None;

    for (idx, document) in serde_yaml_ng::Deserializer::from_slice(bytes).enumerate() {
        let doc = RawDoc::deserialize(document)
            .map_err(|err| format!("failed to parse YAML document {idx}: {err}"))?;

        match (stage, doc) {
            (Stage::ExpectMatch, RawDoc::Match { build, map_id: map }) => {
                map_id = map;
                if build != EXPECTED_BUILD {
                    return Err(format!(
                        "unsupported build '{build}', expected '{EXPECTED_BUILD}'"
                    ));
                }
                stage = Stage::ExpectState { expected_round: 0 };
            }
            (Stage::ExpectMatch, _) => {
                return Err("expected 'match' document first".to_string());
            }
            (
                Stage::ExpectState { expected_round },
                RawDoc::State {
                    round,
                    blue,
                    red,
                    reinforce_offers,
                },
            )
            | (
                Stage::ExpectStateOrResult {
                    next_round: expected_round,
                    ..
                },
                RawDoc::State {
                    round,
                    blue,
                    red,
                    reinforce_offers,
                },
            ) => {
                if round != expected_round {
                    return Err(format!(
                        "expected state for round {expected_round}, got round {round}"
                    ));
                }
                let hp = [blue.reactor_core, red.reactor_core];
                if let Some(prev) = pending.take() {
                    rounds.push(finish_round(prev, hp)?);
                }
                if round > 0 {
                    let supply = [
                        blue.supply
                            .ok_or_else(|| format!("missing blue supply in round {round} state"))?,
                        red.supply
                            .ok_or_else(|| format!("missing red supply in round {round} state"))?,
                    ];
                    let army_value = [
                        sum_unit_values(&blue.units, round, "blue")?,
                        sum_unit_values(&red.units, round, "red")?,
                    ];
                    pending = Some(PendingRound {
                        context: [blue.context, red.context],
                        map_id,
                        opening: opening.take(),
                        reinforce_offers,
                        number: round,
                        hp,
                        supply,
                        army_value,
                        units: [blue.units, red.units],
                        actions: None,
                    });
                }
                stage = Stage::ExpectAction { round };
            }
            (Stage::ExpectAction { round: expected }, RawDoc::Action { round, blue, red }) => {
                if round != expected {
                    return Err(format!(
                        "expected action for round {expected}, got round {round}"
                    ));
                }
                if round > 0 {
                    let current = pending
                        .as_mut()
                        .ok_or_else(|| format!("missing state for round {round}"))?;
                    current.actions = Some([blue, red]);
                } else {
                    opening = Some([blue, red]);
                }
                let next_round = round
                    .checked_add(1)
                    .ok_or_else(|| "round number overflow".to_string())?;
                stage = Stage::ExpectStateOrResult {
                    next_round,
                    last_round: round,
                };
            }
            (
                Stage::ExpectStateOrResult { last_round, .. },
                RawDoc::Result { round, blue, red },
            ) => {
                if round != last_round {
                    return Err(format!(
                        "result round {round} does not match last round {last_round}"
                    ));
                }
                let final_hp = [blue.reactor_core, red.reactor_core];
                if let Some(prev) = pending.take() {
                    rounds.push(finish_round(prev, final_hp)?);
                }
                stage = Stage::Finished;
            }
            (Stage::Finished, _) => {
                return Err("unexpected document after 'result'".to_string());
            }
            (Stage::ExpectState { expected_round }, _) => {
                return Err(format!("expected 'state' for round {expected_round}"));
            }
            (Stage::ExpectAction { round }, _) => {
                return Err(format!("expected 'action' for round {round}"));
            }
            (Stage::ExpectStateOrResult { next_round, .. }, _) => {
                return Err(format!(
                    "expected 'state' for round {next_round} or 'result'"
                ));
            }
        }
    }

    if !matches!(stage, Stage::Finished) {
        return Err("incomplete replay: missing final 'result' document".to_string());
    }
    if rounds.is_empty() {
        return Err("replay contains no played rounds".to_string());
    }

    Ok(rounds)
}

fn finish_round(pending: PendingRound, next_hp: [i64; 2]) -> Result<Round, String> {
    let actions = pending
        .actions
        .ok_or_else(|| format!("missing actions for round {}", pending.number))?;
    Ok(Round {
        context: pending.context,
        map_id: pending.map_id,
        opening: pending.opening,
        reinforce_offers: pending.reinforce_offers,
        number: pending.number,
        hp: pending.hp,
        supply: pending.supply,
        army_value: pending.army_value,
        actions,
        units: pending.units,
        next_hp,
    })
}

fn sum_unit_values(units: &[Value], round: u32, side: &str) -> Result<i64, String> {
    let mut total = 0_i64;
    for (idx, unit) in units.iter().enumerate() {
        let value = unit.get("value").and_then(Value::as_i64).ok_or_else(|| {
            format!("missing integer value for {side} unit {idx} in round {round}")
        })?;
        total = total
            .checked_add(value)
            .ok_or_else(|| format!("army value overflow for {side} in round {round}"))?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_VALID: &str = include_str!("../../../../fixtures/tournament-2340.yaml");
    #[test]
    fn parses_valid_replay_excluding_round_zero() {
        let rounds = parse(SAMPLE_VALID.as_bytes()).expect("valid replay should parse");
        assert_eq!(rounds.len(), 2);

        let r1 = &rounds[0];
        assert_eq!(r1.number, 1);
        assert_eq!(r1.hp, [5000, 4800]);
        assert_eq!(r1.supply, [200, 250]);
        assert_eq!(r1.army_value, [300, 100]);
        assert_eq!(r1.units[0].len(), 2);
        assert_eq!(r1.units[1].len(), 1);
        assert_eq!(r1.actions[0].len(), 1);
        assert_eq!(r1.actions[1].len(), 0);
        assert_eq!(r1.next_hp, [4600, 4800]);

        let r2 = &rounds[1];
        assert_eq!(r2.number, 2);
        assert_eq!(r2.hp, [4600, 4800]);
        assert_eq!(r2.supply, [400, 400]);
        assert_eq!(r2.army_value, [100, 0]);
        assert_eq!(r2.units[0].len(), 1);
        assert_eq!(r2.units[1].len(), 0);
        assert_eq!(r2.actions[0].len(), 0);
        assert_eq!(r2.actions[1].len(), 1);
        assert_eq!(r2.next_hp, [-150, 4800]);
    }

    #[test]
    fn rejects_wrong_build() {
        let yaml = SAMPLE_VALID.replace("2.0.0.5.2340", "2.0.0.5.9999");
        let err = parse(yaml.as_bytes()).unwrap_err();
        assert!(err.contains("unsupported build"), "unexpected err: {err}");
    }

    #[test]
    fn rejects_missing_result() {
        let truncated = SAMPLE_VALID
            .split("---\nkind: result")
            .next()
            .expect("sample contains result");
        let err = parse(truncated.as_bytes()).unwrap_err();
        assert!(
            err.contains("missing final 'result'"),
            "unexpected err: {err}"
        );
    }

    #[test]
    fn rejects_mismatched_action_round() {
        let bad = SAMPLE_VALID.replacen("kind: action\nround: 1", "kind: action\nround: 2", 1);
        let err = parse(bad.as_bytes()).unwrap_err();
        assert!(
            err.contains("expected action for round 1, got round 2"),
            "unexpected err: {err}"
        );
    }

    #[test]
    fn rejects_mismatched_result_round() {
        let bad = SAMPLE_VALID.replace("kind: result\nround: 2", "kind: result\nround: 3");
        let err = parse(bad.as_bytes()).unwrap_err();
        assert!(
            err.contains("result round 3 does not match last round 2"),
            "unexpected err: {err}"
        );
    }

    #[test]
    fn rejects_extra_document_after_result() {
        let bad = format!("{SAMPLE_VALID}---\nkind: action\nround: 3\nblue: []\nred: []\n");
        let err = parse(bad.as_bytes()).unwrap_err();
        assert!(
            err.contains("unexpected document after 'result'"),
            "unexpected err: {err}"
        );
    }

    #[test]
    fn rejects_round_zero_only_replay() {
        let yaml = r#"---
kind: match
build: 2.0.0.5.2340
---
kind: state
round: 0
blue:
  reactor_core: 4500
red:
  reactor_core: 4500
---
kind: action
round: 0
blue: []
red: []
---
kind: result
round: 0
winner: blue
blue:
  reactor_core: 4500
red:
  reactor_core: 4500
"#;
        let err = parse(yaml.as_bytes()).unwrap_err();
        assert!(err.contains("no played rounds"), "unexpected err: {err}");
    }

    #[test]
    fn rejects_missing_unit_value() {
        let bad = SAMPLE_VALID.replace("    - name: fang\n      value: 100", "    - name: fang");
        let err = parse(bad.as_bytes()).unwrap_err();
        assert!(
            err.contains("missing integer value"),
            "unexpected err: {err}"
        );
    }
}
