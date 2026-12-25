//! The player's own tech selection: the full state at login and each change made in the hangar.

use serde::Deserialize;
use tb_domain::live::LiveHangar;

use super::decode;

/// A hangar message whose payload is on the next line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HangarMessage {
    State,
    Customize,
    Unlock,
}

#[derive(Deserialize)]
struct Card {
    id: u32,
    tech: Vec<u32>,
    /// Not seen in a log yet. A change to another page must not overwrite the first one.
    #[serde(default)]
    page: u32,
}

#[derive(Deserialize)]
struct CardsInfo {
    cards: Vec<Card>,
    #[serde(rename = "unlockedTechnologies", default)]
    unlocked: Vec<u32>,
}

#[derive(Deserialize)]
struct Unlock {
    technology: u32,
}

impl HangarMessage {
    pub(super) fn from_header(line: &str) -> Option<Self> {
        if !line.starts_with("[Info][") {
            return None;
        }
        if line.contains(" recv message ") && line.ends_with(" - [ResponseCardsInfo]") {
            Some(Self::State)
        } else if !line.contains("] send message : ") {
            None
        } else if line.ends_with(" - RequestCustomizeTech") {
            Some(Self::Customize)
        } else if line.ends_with(" - RequestUnlockTechnology") {
            Some(Self::Unlock)
        } else {
            None
        }
    }

    /// Returns whether `json` was this message's payload.
    pub(super) fn apply(self, json: &str, hangar: &mut Option<LiveHangar>) -> bool {
        match self {
            Self::State => {
                let Some([info]) = decode::<[CardsInfo; 1]>(json) else {
                    return false;
                };
                *hangar = Some(LiveHangar {
                    equipped: info
                        .cards
                        .into_iter()
                        .filter(|card| card.page == 0)
                        .map(|card| (card.id, card.tech))
                        .collect(),
                    unlocked: info.unlocked.into_iter().collect(),
                });
            }
            Self::Customize => {
                let Some([card]) = decode::<[Card; 1]>(json) else {
                    return false;
                };
                if let Some(hangar) = hangar
                    && card.page == 0
                {
                    hangar.equipped.insert(card.id, card.tech);
                }
            }
            Self::Unlock => {
                let Some([unlock]) = decode::<[Unlock; 1]>(json) else {
                    return false;
                };
                if let Some(hangar) = hangar {
                    hangar.unlocked.insert(unlock.technology);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use tb_domain::live::{LiveSession, MatchRatings};

    use crate::live_log::LiveLogParser;

    const LOG: &str = r#"[Info][22:17:02 2026/12/23 +01:00] recv message [15] - [ResponseCardsInfo]
[{ "cards": [ { "id": 15, "tech": [ 10215, 3115, 10815, 4515 ] }, { "id": 17, "tech": [ 10217, 12017, 12117, 3317, 10317, 180317 ] } ], "unlockedTechnologies": [ 10215, 3115 ], "matchTypePage": { "1": 0 } }]
[Info][22:18:00 2026/12/23 +01:00] send message : [1016] - RequestUnlockTechnology
[{ "technology": 10915 }]
[Info][22:18:10 2026/12/23 +01:00] send message : [1017] - RequestCustomizeTech
[{ "id": 15, "tech": [ 10215, 3115, 10815, 10915 ] }]"#;

    fn session(log: &str) -> LiveSession {
        let mut parser = LiveLogParser::default();
        for line in log.lines() {
            parser.push_line(line, &mut MatchRatings::new());
        }
        parser.session().clone()
    }

    #[test]
    fn follows_the_login_state_and_changes() {
        let hangar = session(LOG).hangar.unwrap();
        assert_eq!(hangar.equipped[&15], [10215, 3115, 10815, 10915]);
        assert_eq!(hangar.equipped[&17].len(), 6);
        assert!(hangar.unlocked.contains(&10915));
    }

    #[test]
    fn keeps_the_hangar_during_and_after_a_match() {
        let start = r#"[{"info":{"BattleID":"b","Type":3},"playeres":[{"baseInfo":{"userid":"1"}},{"baseInfo":{"userid":"2"}}]}]"#;
        let log = format!("{LOG}\n[C] match enter entry state\n{start}");
        let running = session(&log);
        assert_eq!(running.battle_id.as_deref(), Some("b"));
        assert!(running.hangar.is_some());
        assert!(
            session(&format!("{log}\n[C] player quit match"))
                .hangar
                .is_some()
        );
    }

    #[test]
    fn ignores_changes_without_a_known_state_and_broken_payloads() {
        let (_, changes) = LOG.split_once("[Info][22:18:00").unwrap();
        assert_eq!(session(&format!("[Info][22:18:00{changes}")).hangar, None);
        let broken = "[Info][22:17:02 2026/12/23 +01:00] recv message [15] - [ResponseCardsInfo]\n[{ \"cards\": 1 }]";
        assert_eq!(session(broken).hangar, None);
    }
}
