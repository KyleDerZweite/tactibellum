//! Queue, mode and outcome filters shared by the dashboard and the replay switcher.

use tb_domain::{MatchMode, msg};

use super::match_summary::MatchOutcome;

/// Dashboard queue filter. Matches without a known queue show only under `All`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QueueFilter {
    All,
    Ranked,
    Casual,
}

impl QueueFilter {
    pub(crate) const ALL: [Self; 3] = [Self::All, Self::Ranked, Self::Casual];

    pub(crate) fn matches(self, is_ranked: Option<bool>) -> bool {
        match self {
            Self::All => true,
            Self::Ranked => is_ranked == Some(true),
            Self::Casual => is_ranked == Some(false),
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => msg!("All Queues"),
            Self::Ranked => msg!("Ranked"),
            Self::Casual => msg!("Casual"),
        }
    }
}

/// Match-mode filter shared by Dashboard and the replay switcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModeFilter {
    All,
    OneVsOne,
    TwoVsTwo,
    FourPlayer,
}

impl ModeFilter {
    pub(crate) const ALL: [Self; 4] = [Self::All, Self::OneVsOne, Self::TwoVsTwo, Self::FourPlayer];

    pub(crate) fn matches(self, mode: MatchMode) -> bool {
        match self {
            Self::All => true,
            Self::OneVsOne => mode == MatchMode::OneVsOne,
            Self::TwoVsTwo => mode == MatchMode::TwoVsTwo,
            Self::FourPlayer => mode == MatchMode::Ffa,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => msg!("All Modes"),
            Self::OneVsOne => "1v1",
            Self::TwoVsTwo => "2v2",
            Self::FourPlayer => msg!("4 Player"),
        }
    }
}

/// Match outcome filter shared by Dashboard and the replay switcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutcomeFilter {
    All,
    Wins,
    Losses,
    Spectated,
}

impl OutcomeFilter {
    pub(crate) const ALL: [Self; 4] = [Self::All, Self::Wins, Self::Losses, Self::Spectated];

    pub(crate) fn matches(self, outcome: MatchOutcome, is_spectated: bool) -> bool {
        match self {
            Self::All => true,
            Self::Wins => outcome == MatchOutcome::Win,
            Self::Losses => outcome == MatchOutcome::Loss,
            Self::Spectated => is_spectated || outcome == MatchOutcome::Unknown,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => msg!("All Outcomes"),
            Self::Wins => msg!("Win"),
            Self::Losses => msg!("Loss"),
            Self::Spectated => msg!("Spectate"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_filters_keep_unknown_queues_under_all_only() {
        let cases = [Some(true), Some(false), None];
        let shown = |filter: QueueFilter| cases.map(|is_ranked| filter.matches(is_ranked));
        assert_eq!(shown(QueueFilter::All), [true, true, true]);
        assert_eq!(shown(QueueFilter::Ranked), [true, false, false]);
        assert_eq!(shown(QueueFilter::Casual), [false, true, false]);
    }

    #[test]
    fn filters_cover_queue_mode_and_spectated_outcomes() {
        assert_eq!(MatchOutcome::Unknown.badge(), "UNKNOWN");
        assert!(ModeFilter::OneVsOne.matches(MatchMode::OneVsOne));
        assert!(ModeFilter::TwoVsTwo.matches(MatchMode::TwoVsTwo));
        assert!(ModeFilter::FourPlayer.matches(MatchMode::Ffa));
        assert!(!ModeFilter::OneVsOne.matches(MatchMode::Ffa));
        assert!(OutcomeFilter::Spectated.matches(MatchOutcome::Unknown, true));
        assert!(OutcomeFilter::Spectated.matches(MatchOutcome::Unknown, false));
        assert!(!OutcomeFilter::Wins.matches(MatchOutcome::Unknown, true));
        assert!(OutcomeFilter::Wins.matches(MatchOutcome::Win, false));
    }
}
