use std::collections::BTreeMap;

use leptos::prelude::*;
use tb_board::{NORTH_MAIN, SOUTH_MAIN, Side};
use tb_domain::Position;
use tb_domain::live::{LivePhase, LivePosition, LiveSession, LiveUnitSummary};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum SquadId {
    Own(u32, u32, u32),
    OwnSummary(u32, u32),
    EnemyBuy(u32, u32, u32),
    Starter(bool, u32),
    Manual(u64),
}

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
}

impl Squad {
    pub fn new(own: bool, unit: u32, level: u32) -> Self {
        Self {
            own,
            unit,
            level,
            position: None,
            xp: None,
            round: None,
            manually_positioned: false,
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
        self.observed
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
            .collect()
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

        // Match a new local observation to a single nearby manual placement.
        let mut local_hypotheses = self.squads();
        for (&id, squad) in &next.squads {
            if !matches!(id, SquadId::Own(..)) || self.observed.squads.contains_key(&id) {
                continue;
            }
            let nearest = local_hypotheses
                .iter()
                .filter_map(|(&key, candidate)| {
                    if !matches!(key, SquadId::Manual(_) | SquadId::Starter(true, _))
                        || !candidate.own
                        || candidate.unit != squad.unit
                    {
                        return None;
                    }
                    let distance = match (candidate.position, squad.position) {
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

fn observations(session: &LiveSession) -> Observations {
    let mut squads = BTreeMap::new();
    if let Some((&round, board)) = session.own_round_boards.last_key_value() {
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
        if (own
            && (!session.own_round_boards.is_empty() || !session.last_round_own_units.is_empty()))
            || (!own && session.players.len() != 2)
        {
            continue;
        }
        if let Some(pack) = session
            .players
            .iter()
            .find(|player| player.is_local == own)
            .and_then(|player| player.starter_pack.as_ref())
        {
            for (index, &unit) in pack.pack.units.iter().enumerate() {
                squads.insert(
                    SquadId::Starter(own, index as u32),
                    Squad::new(own, unit, 1),
                );
            }
        }
    }

    let mut add_buys = |round, entries: &[LiveUnitSummary]| {
        let mut copies = BTreeMap::new();
        for (unit, level) in expand(entries) {
            let ordinal = copies.entry(unit).or_insert(0);
            let mut squad = Squad::new(false, unit, level);
            squad.round = (round != 0).then_some(round);
            squads.insert(SquadId::EnemyBuy(round, unit, *ordinal), squad);
            *ordinal += 1;
        }
    };
    if session.enemy_round_buys.is_empty() {
        add_buys(0, &session.last_round_enemy_units);
    } else {
        for (&round, entries) in &session.enemy_round_buys {
            add_buys(round, entries);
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
    use tb_domain::live::LiveSquad;

    #[test]
    fn placed_enemy_purchase_keeps_its_position_and_only_counts_once() {
        let mut session = LiveSession {
            battle_id: Some("battle".into()),
            round: Some(1),
            ..LiveSession::default()
        };
        let purchase = LiveUnitSummary {
            unit_id: 3,
            level: 1,
            count: 1,
        };
        session.enemy_round_buys.insert(1, vec![purchase.clone()]);
        let mut board = BoardEdits::default();
        board.reconcile(observations(&session));

        let id = SquadId::EnemyBuy(1, 3, 0);
        let at = LivePosition { x: 20, y: 120 };
        board.edits.insert(
            id,
            SquadEdit {
                position: Some(at),
                ..SquadEdit::default()
            },
        );
        session.round = Some(2);
        session.enemy_round_buys.insert(2, vec![purchase]);
        session.enemy_round_buys.get_mut(&1).unwrap()[0].level = 2;
        board.reconcile(observations(&session));

        let squads = board.squads();
        assert_eq!(squads.len(), 2);
        assert_eq!((squads[&id].position, squads[&id].level), (Some(at), 2));
        assert_eq!(squads[&SquadId::EnemyBuy(2, 3, 0)].position, None);

        session.enemy_round_buys.remove(&1);
        board.reconcile(observations(&session));
        assert_eq!(board.squads().len(), 1);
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
