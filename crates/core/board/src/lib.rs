//! Standard 1v1 board geometry and deterministic training-sample augmentation.
//!
//! Coordinates are replay metres: x grows to the east, y to the north, and the board centre is
//! the origin. The south player deploys below y = -10 and the north player above y = 10.

use serde::{Deserialize, Serialize};
use tb_domain::{ActionRef, BoardUnit, MatchMode, MatchSnapshot, Position, RoundSnapshot};

/// An axis-aligned rectangle; `x` and `y` are the minimum corner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn contains(&self, p: Position) -> bool {
        p.x >= self.x && p.x <= self.x + self.width && p.y >= self.y && p.y <= self.y + self.height
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    South,
    North,
}

impl Side {
    pub fn opposite(self) -> Self {
        match self {
            Self::South => Self::North,
            Self::North => Self::South,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TowerKind {
    EnergyTower,
    ResearchCenter,
}

impl TowerKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::EnergyTower => "Energy Tower",
            Self::ResearchCenter => "Research Center",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Tower {
    /// Stable identifier, e.g. `south-energy`.
    pub id: &'static str,
    pub side: Side,
    pub kind: TowerKind,
    pub at: Position,
}

/// Whole board.
pub const BOUNDS: Rect = Rect::new(-360.0, -310.0, 720.0, 620.0);
/// Each side's main deployment zone.
pub const SOUTH_MAIN: Rect = Rect::new(-300.0, -310.0, 600.0, 300.0);
pub const NORTH_MAIN: Rect = Rect::new(-300.0, 10.0, 600.0, 300.0);
/// Flank zones open from this round on. Each side's flanks lie in the opponent's half.
pub const FLANK_OPENS_IN_ROUND: u32 = 2;
pub const SOUTH_FLANKS: [Rect; 2] = [
    Rect::new(-360.0, 10.0, 60.0, 300.0),
    Rect::new(300.0, 10.0, 60.0, 300.0),
];
pub const NORTH_FLANKS: [Rect; 2] = [
    Rect::new(-360.0, -310.0, 60.0, 300.0),
    Rect::new(300.0, -310.0, 60.0, 300.0),
];
pub const TOWER_FOOTPRINT: f64 = 20.0;
pub const TOWER_DEFENSE_RADIUS: f64 = 100.0;

const fn tower(id: &'static str, side: Side, kind: TowerKind, x: f64, y: f64) -> Tower {
    Tower {
        id,
        side,
        kind,
        at: Position { x, y },
    }
}

/// The four towers. They are point-symmetric about the origin.
pub const TOWERS: [Tower; 4] = [
    tower(
        "south-energy",
        Side::South,
        TowerKind::EnergyTower,
        -140.0,
        -170.0,
    ),
    tower(
        "south-research",
        Side::South,
        TowerKind::ResearchCenter,
        140.0,
        -170.0,
    ),
    tower(
        "north-research",
        Side::North,
        TowerKind::ResearchCenter,
        -140.0,
        170.0,
    ),
    tower(
        "north-energy",
        Side::North,
        TowerKind::EnergyTower,
        140.0,
        170.0,
    ),
];

/// Map IDs that use the standard board.
pub const STANDARD_MAP_IDS: [&str; 7] = ["1001", "1011", "1012", "1021", "1022", "1031", "1032"];

pub fn main_zone(side: Side) -> Rect {
    match side {
        Side::South => SOUTH_MAIN,
        Side::North => NORTH_MAIN,
    }
}

pub fn flank_zones(side: Side) -> [Rect; 2] {
    match side {
        Side::South => SOUTH_FLANKS,
        Side::North => NORTH_FLANKS,
    }
}

/// The tower standing at `p`, if any.
pub fn tower_at(p: Position) -> Option<&'static Tower> {
    TOWERS.iter().find(|t| t.at == p)
}

/// Whether the match is a 1v1 on the standard board. A missing map ID counts as standard.
pub fn has_standard_board(snapshot: &MatchSnapshot) -> bool {
    snapshot.meta.mode == MatchMode::OneVsOne
        && snapshot.meta.players.len() == 2
        && snapshot
            .meta
            .map_id
            .as_deref()
            .is_none_or(|id| STANDARD_MAP_IDS.contains(&id))
}

/// The side a player deploys on, voted from the first player's placed main-zone units.
pub fn board_side(snapshot: &MatchSnapshot, player_id: &str) -> Side {
    let first = snapshot.meta.players.first().map(|p| p.id.as_str());
    let votes = |round: &RoundSnapshot| -> f64 {
        let units = first
            .and_then(|id| round.players.get(id))
            .map(|s| s.units.as_slice())
            .unwrap_or_default();
        units
            .iter()
            .filter(|u| u.position_known && u.x.abs() <= 300.0 && u.y.abs() >= 10.0)
            .map(|u| u.y.signum())
            .sum()
    };
    let first_side = snapshot
        .rounds
        .iter()
        .map(votes)
        .find(|v| *v != 0.0)
        .map_or(
            Side::South,
            |v| if v > 0.0 { Side::North } else { Side::South },
        );
    if Some(player_id) == first {
        first_side
    } else {
        first_side.opposite()
    }
}

/// One of the four symmetric views of a round, for training-sample augmentation.
///
/// - `swap_players` rotates the board by 180°, so player B takes player A's side. Towers keep
///   their kinds, so the result is a real board state.
/// - `mirror` reflects east and west. It swaps the Energy Tower and the Research Center of each
///   side, so the result is not a real map; [`Augmentation::map_faithful`] is false.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Augmentation {
    pub swap_players: bool,
    pub mirror: bool,
}

impl Augmentation {
    pub const IDENTITY: Self = Self {
        swap_players: false,
        mirror: false,
    };
    pub const ALL: [Self; 4] = [
        Self::IDENTITY,
        Self {
            swap_players: true,
            mirror: false,
        },
        Self {
            swap_players: false,
            mirror: true,
        },
        Self {
            swap_players: true,
            mirror: true,
        },
    ];

    pub fn map_faithful(self) -> bool {
        !self.mirror
    }

    pub fn point(self, p: Position) -> Position {
        let rotated = if self.swap_players {
            Position { x: -p.x, y: -p.y }
        } else {
            p
        };
        if self.mirror {
            Position {
                x: -rotated.x,
                y: rotated.y,
            }
        } else {
            rotated
        }
    }

    fn unit(self, unit: &mut BoardUnit) {
        // Placeholder coordinates of unplaced units stay at the origin either way.
        let p = self.point(Position {
            x: unit.x,
            y: unit.y,
        });
        (unit.x, unit.y) = (p.x, p.y);
    }

    fn reference(self, reference: &mut ActionRef) {
        reference.position = reference.position.map(|p| self.point(p));
        for p in &mut reference.additional_positions {
            *p = self.point(*p);
        }
    }

    /// The round seen through this augmentation. Player IDs are unchanged; with
    /// `swap_players` the second player becomes player A (see [`Augmentation::players`]).
    pub fn round(self, round: &RoundSnapshot) -> RoundSnapshot {
        let mut round = round.clone();
        for state in round.players.values_mut() {
            state
                .units
                .iter_mut()
                .chain(&mut state.removed_units)
                .for_each(|u| self.unit(u));
            state
                .devices
                .iter_mut()
                .chain(&mut state.active_spells)
                .for_each(|r| self.reference(r));
            for action in &mut state.actions {
                action.position = action.position.map(|p| self.point(p));
                if let Some(reference) = &mut action.reference {
                    self.reference(reference);
                }
            }
        }
        round
    }

    /// Player A and player B after this augmentation.
    pub fn players<'a>(self, a: &'a str, b: &'a str) -> (&'a str, &'a str) {
        if self.swap_players { (b, a) } else { (a, b) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds_after(augmentation: Augmentation) -> Vec<(Side, TowerKind)> {
        TOWERS
            .iter()
            .map(|t| {
                let moved = tower_at(augmentation.point(t.at)).expect("towers map onto towers");
                (moved.side, moved.kind)
            })
            .collect()
    }

    #[test]
    fn swapping_players_keeps_tower_kinds_and_mirroring_swaps_them() {
        let original: Vec<_> = TOWERS.iter().map(|t| (t.side, t.kind)).collect();
        let swapped = kinds_after(Augmentation::ALL[1]);
        for ((side, kind), (new_side, new_kind)) in original.iter().zip(&swapped) {
            assert_eq!((side.opposite(), *kind), (*new_side, *new_kind));
        }
        let mirrored = kinds_after(Augmentation::ALL[2]);
        assert!(
            original
                .iter()
                .zip(&mirrored)
                .all(|(a, b)| a.0 == b.0 && a.1 != b.1)
        );
        assert!(Augmentation::ALL[1].map_faithful() && !Augmentation::ALL[2].map_faithful());
    }

    #[test]
    fn augmentations_are_involutions_and_keep_zones() {
        let p = Position { x: -97.0, y: 146.0 };
        for a in Augmentation::ALL {
            assert_eq!(a.point(a.point(p)), p);
            let side = if a.swap_players {
                Side::South
            } else {
                Side::North
            };
            assert!(main_zone(side).contains(a.point(p)));
        }
        let flank = Position { x: 330.0, y: 100.0 };
        assert!(SOUTH_FLANKS.iter().any(|z| z.contains(flank)));
        assert!(
            NORTH_FLANKS
                .iter()
                .any(|z| z.contains(Augmentation::ALL[1].point(flank)))
        );
        assert!(BOUNDS.contains(Augmentation::ALL[3].point(flank)));
        assert_eq!(Augmentation::ALL[3].players("a", "b"), ("b", "a"));
    }
}
