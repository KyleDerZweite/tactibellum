use std::collections::BTreeMap;

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_analysis::live_calc::LiveSquadInput;
use tb_board::{NORTH_MAIN, SOUTH_MAIN, Side, main_zone};
use tb_domain::Position;
use tb_domain::live::{
    LivePhase, LivePosition, LiveSession, LiveSquad, LiveSquadSource, LiveUnitSummary,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum SquadId {
    /// Local squad by card index, unit and copy.
    Own(u32, u32, u32),
    OwnSummary(u32, u32),
    /// Opponent squad by card index from the rebuilt board.
    Enemy(u32),
    Starter(bool, u32),
    Manual(u64),
}

/// Most squads in one row of the estimated layout.
const ESTIMATED_ROW: usize = 8;

impl SquadId {
    pub(super) fn token(self) -> String {
        format!("{self:?}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Squad {
    pub own: bool,
    pub unit: u32,
    pub level: u32,
    pub position: Option<LivePosition>,
    pub xp: Option<u32>,
    pub round: Option<u32>,
    pub manually_positioned: bool,
    /// Placed by the even default layout, not by the log or the user.
    pub estimated: bool,
    pub source: Option<LiveSquadSource>,
    pub item_id: Option<u32>,
}

impl Squad {
    pub(super) fn new(own: bool, unit: u32, level: u32) -> Self {
        Self {
            own,
            unit,
            level,
            position: None,
            xp: None,
            round: None,
            manually_positioned: false,
            estimated: false,
            source: None,
            item_id: None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct SquadEdit {
    pub level: Option<u32>,
    pub position: Option<LivePosition>,
    pub removed: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Observations {
    battle: Option<String>,
    active: bool,
    squads: BTreeMap<SquadId, Squad>,
}

#[derive(Debug, Default)]
struct BoardEdits {
    observed: Observations,
    edits: BTreeMap<SquadId, SquadEdit>,
    manual: BTreeMap<SquadId, Squad>,
    next_id: u64,
    own_side: Option<Side>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct LiveBoardState {
    edits: RwSignal<BoardEdits>,
    pub(super) squads: Memo<BTreeMap<SquadId, Squad>>,
    pub(super) own_side: Memo<Side>,
}

impl LiveBoardState {
    pub(crate) fn new(session: Signal<LiveSession>, watching: Signal<bool>) -> Self {
        let edits = RwSignal::new(BoardEdits::default());
        let observed = Memo::new(move |_| {
            session.with(|session| {
                if watching.get() && session.phase != LivePhase::Idle {
                    observations(session)
                } else {
                    Observations::default()
                }
            })
        });
        Effect::new(move |_| {
            let next = observed.get();
            edits.update(|edits| edits.reconcile(next));
        });
        Self {
            edits,
            squads: Memo::new(move |_| edits.with(BoardEdits::squads)),
            own_side: Memo::new(move |_| edits.with(|edits| edits.own_side.unwrap_or(Side::South))),
        }
    }

    /// Both sides for the calculator, with the positions the board shows. Unplaced squads
    /// carry their estimated layout position.
    pub(crate) fn sides(self) -> (Vec<LiveSquadInput>, Vec<LiveSquadInput>) {
        self.squads.with(|squads| {
            let (mut own, mut enemy) = (Vec::new(), Vec::new());
            for squad in squads.values() {
                let side = if squad.own { &mut own } else { &mut enemy };
                side.push(LiveSquadInput {
                    unit_id: squad.unit,
                    level: squad.level.clamp(1, 9) as u8,
                    position: squad.position.map(|at| (f64::from(at.x), f64::from(at.y))),
                    estimated: squad.estimated,
                    item_id: squad.item_id,
                });
            }
            (own, enemy)
        })
    }

    pub(crate) fn armies(self) -> (crate::counter::Army, crate::counter::Army) {
        self.squads.with(|squads| {
            let mut own = crate::counter::Army::new();
            let mut enemy = crate::counter::Army::new();
            for squad in squads.values() {
                let army = if squad.own { &mut own } else { &mut enemy };
                *army
                    .entry((squad.unit, squad.level.clamp(1, 9) as u8))
                    .or_default() += 1;
            }
            (own, enemy)
        })
    }

    pub(super) fn add(self, squad: Squad) -> SquadId {
        let mut id = SquadId::Manual(0);
        self.edits.update(|edits| {
            id = SquadId::Manual(edits.next_id);
            edits.next_id += 1;
            edits.manual.insert(id, squad);
        });
        id
    }

    pub(super) fn edit(self, id: SquadId, change: impl FnOnce(&mut SquadEdit)) {
        self.edits
            .update(|edits| change(edits.edits.entry(id).or_default()));
    }
}

impl BoardEdits {
    fn squads(&self) -> BTreeMap<SquadId, Squad> {
        let mut squads: BTreeMap<SquadId, Squad> = self
            .observed
            .squads
            .iter()
            .chain(&self.manual)
            .filter_map(|(&id, squad)| {
                let mut squad = *squad;
                if let Some(edit) = self.edits.get(&id) {
                    if edit.removed {
                        return None;
                    }
                    squad.level = edit.level.unwrap_or(squad.level);
                    if edit.position.is_some() {
                        squad.position = edit.position;
                        squad.manually_positioned = true;
                    }
                }
                Some((id, squad))
            })
            .collect();
        let own_side = self.own_side.unwrap_or(Side::South);
        for own in [true, false] {
            let side = if own { own_side } else { own_side.opposite() };
            let unplaced = squads
                .values_mut()
                .filter(|squad| squad.own == own && squad.position.is_none());
            spread(unplaced.collect(), side);
        }
        squads
    }

    fn reconcile(&mut self, next: Observations) {
        if self.observed.battle != next.battle || self.observed.active != next.active {
            *self = Self {
                next_id: self.next_id,
                ..Self::default()
            };
        }
        let mut north = 0;
        let mut south = 0;
        for (&id, squad) in &next.squads {
            if let (SquadId::Own(..), Some(at)) = (id, squad.position) {
                let point = Position {
                    x: f64::from(at.x),
                    y: f64::from(at.y),
                };
                north += u32::from(NORTH_MAIN.contains(point));
                south += u32::from(SOUTH_MAIN.contains(point));
            }
        }
        if self.own_side.is_none() && north != south {
            self.own_side = Some(if north > south {
                Side::North
            } else {
                Side::South
            });
            if north > south {
                // Planned positions start in a south-side view until the first fight report.
                for position in self
                    .manual
                    .values_mut()
                    .filter_map(|squad| squad.position.as_mut())
                    .chain(
                        self.edits
                            .values_mut()
                            .filter_map(|edit| edit.position.as_mut()),
                    )
                {
                    position.x = position.x.saturating_neg();
                    position.y = position.y.saturating_neg();
                }
            }
        }

        // Match a new observation to a single nearby manual placement of the same side.
        let mut local_hypotheses = self.squads();
        for (&id, squad) in &next.squads {
            if !matches!(id, SquadId::Own(..) | SquadId::Enemy(_))
                || self.observed.squads.contains_key(&id)
            {
                continue;
            }
            let nearest = local_hypotheses
                .iter()
                .filter_map(|(&key, candidate)| {
                    if !matches!(key, SquadId::Manual(_) | SquadId::Starter(true, _))
                        || candidate.own != squad.own
                        || candidate.unit != squad.unit
                    {
                        return None;
                    }
                    let placed = candidate.position.filter(|_| !candidate.estimated);
                    let distance = match (placed, squad.position) {
                        (Some(a), Some(b)) => {
                            let distance = a.x.abs_diff(b.x).saturating_add(a.y.abs_diff(b.y));
                            (distance <= 20).then_some(distance)?
                        }
                        _ if matches!(key, SquadId::Starter(true, _)) => 21,
                        _ => return None,
                    };
                    Some((distance, key))
                })
                .min();
            if let Some((_, manual_id)) = nearest {
                local_hypotheses.remove(&manual_id);
                self.manual.remove(&manual_id);
                if let Some(edit) = self.edits.remove(&manual_id) {
                    self.edits.insert(id, edit);
                }
            }
        }
        self.edits
            .retain(|id, _| next.squads.contains_key(id) || self.manual.contains_key(id));
        self.observed = next;
    }
}

/// Spread squads evenly over the main deployment zone of `side`, front rows first.
fn spread(squads: Vec<&mut Squad>, side: Side) {
    if squads.is_empty() {
        return;
    }
    let zone = main_zone(side);
    let rows = squads.len().div_ceil(ESTIMATED_ROW);
    let columns = squads.len().div_ceil(rows);
    // South deploys below the centre line, so its front row has the largest y.
    let front = if side == Side::South { -1.0 } else { 1.0 };
    for (index, squad) in squads.into_iter().enumerate() {
        let (row, column) = (index / columns, index % columns);
        let in_row = columns.min(rows * columns - row * columns);
        let x = zone.x + zone.width * (column as f64 + 0.5) / in_row as f64;
        let depth = zone.height * (row as f64 + 1.0) / (rows as f64 + 1.0);
        let y = if front < 0.0 {
            zone.y + zone.height - depth
        } else {
            zone.y + depth
        };
        squad.position = Some(LivePosition {
            x: x.round() as i32,
            y: y.round() as i32,
        });
        squad.estimated = true;
    }
}

fn observations(session: &LiveSession) -> Observations {
    let mut squads = BTreeMap::new();
    let report = session.own_round_boards.last_key_value();
    if session.own_board.known_squads().next().is_some() {
        // The rebuilt board follows this round's buys and moves. Reports add XP, fill in
        // missing positions and drop squads that left the board.
        let reported: Option<BTreeMap<u32, &LiveSquad>> =
            report.map(|(_, board)| board.iter().map(|unit| (unit.index, unit)).collect());
        for (squad, unit) in session.own_board.known_squads() {
            let entry = reported.as_ref().map(|units| units.get(&squad.card_index));
            if let (Some((&round, _)), Some(None)) = (report, entry)
                && squad.round <= round
            {
                continue;
            }
            let entry = entry.flatten();
            let reported_position = entry
                .filter(|reported| reported.unit_id == unit)
                .and_then(|reported| reported.position);
            squads.insert(
                SquadId::Own(squad.card_index, unit, 0),
                Squad {
                    position: squad.position.or(reported_position),
                    xp: entry.map(|reported| reported.xp),
                    round: (squad.source != LiveSquadSource::Starter).then_some(squad.round),
                    source: Some(squad.source),
                    item_id: squad.equipment.last().copied(),
                    ..Squad::new(true, unit, squad.level)
                },
            );
        }
    } else if let Some((&round, board)) = report {
        let mut copies = BTreeMap::new();
        for unit in board {
            let ordinal = copies.entry((unit.index, unit.unit_id)).or_insert(0);
            let id = SquadId::Own(unit.index, unit.unit_id, *ordinal);
            *ordinal += 1;
            squads.insert(
                id,
                Squad {
                    position: unit.position,
                    xp: Some(unit.xp),
                    round: Some(round),
                    ..Squad::new(true, unit.unit_id, unit.level)
                },
            );
        }
    } else {
        let mut copies = BTreeMap::new();
        for (unit, level) in expand(&session.last_round_own_units) {
            let ordinal = copies.entry(unit).or_insert(0);
            squads.insert(
                SquadId::OwnSummary(unit, *ordinal),
                Squad::new(true, unit, level),
            );
            *ordinal += 1;
        }
    }

    for own in [true, false] {
        let observed = if own {
            !squads.is_empty()
        } else {
            session.enemy_board.known_squads().next().is_some()
        };
        if observed || (!own && session.players.len() != 2) {
            continue;
        }
        if let Some(pack) = session
            .players
            .iter()
            .find(|player| player.is_local == own)
            .and_then(|player| player.starter_pack.as_ref())
        {
            for (index, &unit) in pack.pack.units.iter().enumerate() {
                let id = if own {
                    SquadId::Starter(true, index as u32)
                } else {
                    SquadId::Enemy(index as u32)
                };
                squads.insert(
                    id,
                    Squad {
                        source: Some(LiveSquadSource::Starter),
                        ..Squad::new(own, unit, 1)
                    },
                );
            }
        }
    }

    if session.players.len() == 2 {
        for (squad, unit) in session.enemy_board.known_squads() {
            squads.insert(
                SquadId::Enemy(squad.card_index),
                Squad {
                    position: squad.position,
                    round: (squad.source != LiveSquadSource::Starter).then_some(squad.round),
                    source: Some(squad.source),
                    item_id: squad.equipment.last().copied(),
                    ..Squad::new(false, unit, squad.level)
                },
            );
        }
    }
    Observations {
        battle: session.battle_id.clone(),
        active: true,
        squads,
    }
}

fn expand(entries: &[LiveUnitSummary]) -> impl Iterator<Item = (u32, u32)> + '_ {
    entries
        .iter()
        .flat_map(|squad| std::iter::repeat_n((squad.unit_id, squad.level), squad.count as usize))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tb_domain::live::{LiveBoardSquad, LivePlayerInfo};

    fn enemy_squad(card_index: u32, unit: u32, position: Option<LivePosition>) -> LiveBoardSquad {
        LiveBoardSquad {
            card_index,
            unit_id: Some(unit),
            level: 1,
            position,
            direction: 0,
            source: if card_index < 5 {
                LiveSquadSource::Starter
            } else {
                LiveSquadSource::Bought
            },
            round: 1,
            equipment: Vec::new(),
            sold: false,
        }
    }

    fn two_players() -> Vec<LivePlayerInfo> {
        vec![
            LivePlayerInfo {
                is_local: true,
                ..LivePlayerInfo::default()
            },
            LivePlayerInfo::default(),
        ]
    }

    #[test]
    fn enemy_squads_use_logged_positions_and_keep_user_edits() {
        let mut session = LiveSession {
            battle_id: Some("battle".into()),
            round: Some(1),
            players: two_players(),
            ..LiveSession::default()
        };
        let logged = LivePosition { x: 35, y: -160 };
        session.enemy_board.squads = (0..5)
            .map(|index| enemy_squad(index, 2, None))
            .chain([enemy_squad(5, 10, Some(logged))])
            .collect();
        let mut board = BoardEdits::default();
        board.reconcile(observations(&session));
        let squads = board.squads();
        assert_eq!(squads.len(), 6);
        let bought = squads[&SquadId::Enemy(5)];
        assert_eq!((bought.position, bought.estimated), (Some(logged), false));

        // Starter squads without a logged position spread evenly over the enemy zone.
        let zone = main_zone(Side::North);
        let mut xs = Vec::new();
        for index in 0..5 {
            let squad = squads[&SquadId::Enemy(index)];
            let at = squad.position.unwrap();
            assert!(squad.estimated);
            assert!(zone.contains(Position {
                x: f64::from(at.x),
                y: f64::from(at.y),
            }));
            xs.push(at.x);
        }
        xs.dedup();
        assert_eq!(xs.len(), 5);

        // A user move sticks while later log updates change the level.
        let moved = LivePosition { x: -100, y: -200 };
        board.edits.insert(
            SquadId::Enemy(0),
            SquadEdit {
                position: Some(moved),
                ..SquadEdit::default()
            },
        );
        session.enemy_board.squads[0].level = 3;
        session.enemy_board.squads[1].position = Some(LivePosition { x: 0, y: -150 });
        board.reconcile(observations(&session));
        let squads = board.squads();
        let edited = squads[&SquadId::Enemy(0)];
        assert_eq!(
            (edited.position, edited.level, edited.estimated),
            (Some(moved), 3, false)
        );
        assert!(!squads[&SquadId::Enemy(1)].estimated);
        assert_eq!(squads.values().filter(|squad| !squad.own).count(), 6);
    }

    #[test]
    fn report_positions_fill_in_unplaced_own_squads() {
        let mut session = LiveSession {
            battle_id: Some("battle".into()),
            ..LiveSession::default()
        };
        session.own_board.squads = vec![enemy_squad(5, 3, None), enemy_squad(6, 4, None)];
        let reported = LivePosition { x: 20, y: -120 };
        let report = |index, unit_id| LiveSquad {
            unit_id,
            level: 1,
            position: Some(reported),
            buy_cost: 100,
            xp: 10,
            direction: 0,
            index,
        };
        // Squad 6 changed unit since the report, so its position does not carry over.
        session
            .own_round_boards
            .insert(1, vec![report(5, 3), report(6, 9)]);
        let squads = observations(&session).squads;
        assert_eq!(squads[&SquadId::Own(5, 3, 0)].position, Some(reported));
        assert_eq!(squads[&SquadId::Own(6, 4, 0)].position, None);
        assert_eq!(squads[&SquadId::Own(6, 4, 0)].xp, Some(10));
    }

    #[test]
    fn matched_manual_own_squad_becomes_one_tracked_squad() {
        let mut session = LiveSession {
            battle_id: Some("battle".into()),
            ..LiveSession::default()
        };
        let mut board = BoardEdits::default();
        board.reconcile(observations(&session));
        let position = Some(LivePosition { x: 20, y: -120 });
        board.manual.insert(
            SquadId::Manual(0),
            Squad {
                position,
                manually_positioned: true,
                ..Squad::new(true, 3, 1)
            },
        );
        board
            .manual
            .insert(SquadId::Manual(1), Squad::new(false, 4, 1));
        session.own_round_boards.insert(
            1,
            vec![LiveSquad {
                unit_id: 3,
                level: 2,
                position,
                buy_cost: 100,
                xp: 75,
                direction: 0,
                index: 4,
            }],
        );
        board.reconcile(observations(&session));

        let squads = board.squads();
        assert_eq!(squads.len(), 2);
        assert_eq!(squads[&SquadId::Own(4, 3, 0)].xp, Some(75));
        assert!(!squads[&SquadId::Own(4, 3, 0)].manually_positioned);
        assert!(squads.contains_key(&SquadId::Manual(1)));
    }
}
