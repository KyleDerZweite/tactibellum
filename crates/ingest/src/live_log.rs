//! Match markers observed in build 2379's Unity Player.log.

use serde::Deserialize;
use tb_domain::MatchMode;
use tb_domain::live::{LivePhase, LiveSession, MatchRatings};

#[derive(Debug, Default)]
pub struct LiveLogParser {
    account: Option<String>,
    battle: Option<String>,
    session: LiveSession,
}

#[derive(Deserialize)]
struct MatchStart {
    info: BattleInfo,
    playeres: Vec<Participant>,
}

#[derive(Deserialize)]
struct BattleInfo {
    #[serde(rename = "BattleID")]
    battle_id: String,
}

#[derive(Deserialize)]
struct Participant {
    #[serde(rename = "baseInfo")]
    base_info: PlayerInfo,
}

#[derive(Deserialize)]
struct PlayerInfo {
    userid: String,
    #[serde(default)]
    name: String,
    #[serde(rename = "eloScore", default)]
    elo_score: serde_json::Value,
}

impl LiveLogParser {
    pub fn session(&self) -> &LiveSession {
        &self.session
    }

    /// Consume one complete log line. Collect ratings independently of the current UI phase.
    pub fn push_line(&mut self, line: &str, ratings: &mut MatchRatings) {
        let line = line.trim();
        if let Some(id) = line.strip_prefix("[C] receive server id :") {
            let id = id.trim();
            if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()) {
                self.account = Some(id.to_owned());
            }
        } else if line.contains("\"BattleID\"") && line.contains("\"playeres\"") {
            if let Some((start, _)) = line
                .match_indices('[')
                .find(|(index, _)| line[index + 1..].trim_start().starts_with('{'))
                && let Some(messages) = serde_json::Deserializer::from_str(&line[start..])
                    .into_iter::<Vec<MatchStart>>()
                    .next()
                    .and_then(Result::ok)
            {
                for message in messages {
                    self.start(message, ratings);
                }
            }
        } else if line == "[C] match enter entry state" {
            if matches!(self.session.phase, LivePhase::Idle | LivePhase::Finished) {
                self.battle = None;
                self.session = LiveSession {
                    phase: LivePhase::Starting,
                    ..LiveSession::default()
                };
            }
        } else if let Some(round) = line
            .strip_prefix("[C] match enter deploy state . round : [")
            .and_then(|tail| tail.strip_suffix(']'))
            .and_then(|round| round.parse::<u32>().ok())
            .filter(|&round| round > 0)
        {
            if self.session.phase != LivePhase::Finished {
                self.session.phase = LivePhase::Deploying;
                self.session.round = Some(round);
            }
        } else if line == "[C] match enter fight state" {
            if self.session.phase != LivePhase::Finished {
                self.session.phase = LivePhase::Fighting;
            }
        } else if line == "[C] match enter match over state"
            || line.starts_with("[C] process message immediate : GameRiver.GameOverInfo ,")
        {
            if self.session.phase != LivePhase::Idle {
                self.session.phase = LivePhase::Finished;
            }
        } else if line == "[C] player quit match" {
            self.battle = None;
            self.session = LiveSession::default();
        } else if line.starts_with("[Discord] UpdateRichPresence: Battle1V1 ")
            && self.session.phase != LivePhase::Idle
        {
            self.session.mode = Some(MatchMode::OneVsOne);
        }
    }

    fn start(&mut self, message: MatchStart, ratings: &mut MatchRatings) {
        let battle = message.info.battle_id;
        if battle.is_empty() || message.playeres.is_empty() {
            return;
        }
        let players: Vec<_> = message.playeres.into_iter().map(|p| p.base_info).collect();
        if let [first, second] = players.as_slice() {
            for player in [first, second] {
                // Recorded opponents use userid 1. Ratings belong to real accounts.
                if player.userid.len() == 18
                    && player.userid.bytes().all(|byte| byte.is_ascii_digit())
                    && let Some(elo) = player
                        .elo_score
                        .as_i64()
                        .and_then(|elo| i32::try_from(elo).ok())
                    && elo > 0
                {
                    ratings
                        .entry(battle.clone())
                        .or_default()
                        .insert(player.userid.clone(), elo);
                }
            }
        }
        if self.battle.as_ref() == Some(&battle) {
            return;
        }
        self.battle = Some(battle);
        let opponent = match players.as_slice() {
            [first, second] if self.account.as_ref() == Some(&first.userid) => Some(second),
            [first, second] if self.account.as_ref() == Some(&second.userid) => Some(first),
            _ => None,
        };
        self.session = LiveSession {
            phase: LivePhase::Starting,
            opponent: opponent
                .map(|player| player.name.clone())
                .filter(|name| !name.is_empty()),
            ..LiveSession::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_build_2379_match_markers() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        let start = r#"[{"info":{"BattleID":"20260101--00000001","Type":3},"playeres":[{"baseInfo":{"userid":"281474976700000001","name":"Player A","eloScore":1420}},{"baseInfo":{"userid":"281474976700000002","name":"Player B [x]","eloScore":1530}}],"state":1}] trailing text"#;
        parser.push_line("[C] receive server id : 281474976700000001", &mut ratings);
        parser.push_line(start, &mut ratings);
        assert_eq!(parser.session().phase, LivePhase::Starting);
        assert_eq!(parser.session().opponent.as_deref(), Some("Player B [x]"));
        assert_eq!(ratings["20260101--00000001"]["281474976700000002"], 1530);
        parser.push_line("[Discord] UpdateRichPresence: Battle1V1 0/0", &mut ratings);
        assert_eq!(parser.session().mode, Some(MatchMode::OneVsOne));
        parser.push_line("[C] match enter deploy state . round : [2]", &mut ratings);
        parser.push_line(start, &mut ratings);
        parser.push_line(
            "[C] match enter deploy state . round : [invalid]",
            &mut ratings,
        );
        assert_eq!(parser.session().round, Some(2));
        assert_eq!(parser.session().phase, LivePhase::Deploying);
        parser.push_line("[C] match enter fight state", &mut ratings);
        assert_eq!(parser.session().phase, LivePhase::Fighting);
        parser.push_line("[C] match enter match over state", &mut ratings);
        assert_eq!(parser.session().phase, LivePhase::Finished);
        parser.push_line("[C] player quit match", &mut ratings);
        assert_eq!(parser.session(), &LiveSession::default());
    }

    #[test]
    fn ignores_malformed_payloads_and_invalid_or_bot_ratings() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        parser.push_line(r#"[{"info":{"BattleID":"a"},"playeres":"#, &mut ratings);
        assert_eq!(parser.session().phase, LivePhase::Idle);
        parser.push_line(r#"[{"info":{"BattleID":"b"},"playeres":[{"baseInfo":{"userid":"1","eloScore":800}},{"baseInfo":{"userid":"281474976700000001","eloScore":2147483648}}]}]"#, &mut ratings);
        assert_eq!(parser.session().phase, LivePhase::Starting);
        assert_eq!(parser.session().opponent, None);
        assert!(ratings.is_empty());
    }
}
