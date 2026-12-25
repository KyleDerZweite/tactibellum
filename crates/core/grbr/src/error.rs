use thiserror::Error;

/// Why a file cannot be read as a replay. Messages are shown to users as written.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ReplayError {
    #[error("The replay exceeds the 8 MiB limit.")]
    TooLarge,
    #[error("The replay file is empty.")]
    Empty,
    #[error("The replay XML is not valid UTF-8.")]
    InvalidUtf8,
    #[error("Replay XML cannot contain DTD or entity declarations.")]
    Dtd,
    #[error("Malformed replay XML at line {line}.")]
    Malformed { line: u32 },
    #[error("The replay XML nests deeper than {limit} levels.")]
    TooDeep { limit: usize },
    #[error("The file does not contain a BattleRecord.")]
    NotBattleRecord,
    #[error("The replay contains a missing or duplicate player ID.")]
    PlayerId,
    #[error("The replay contains no players.")]
    NoPlayers,
    #[error("The replay contains an invalid or duplicate {0} round.")]
    Round(&'static str),
    #[error("A player identifier would remain in the anonymized replay.")]
    IdentifierRemains,
    #[error("This file is a board exported for the game, not a recorded match.")]
    Generated,
    #[error("The replay has no readable game version.")]
    MissingVersion,
    #[error(
        "The replay is from game build {0}. Tactibellum reads builds 2340, 2367, 2379, 2386 and 2409."
    )]
    UnsupportedBuild(u64),
}
