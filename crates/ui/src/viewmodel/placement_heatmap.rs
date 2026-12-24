//! Opening placement heatmap across loaded replays.

use std::collections::BTreeSet;

use tb_board::{Side, board_side};
use tb_domain::{Catalog, CatalogKind, MatchSnapshot, RoundSnapshot};

/// Heatmap grid over the whole board, seen from the South side.
/// The grid covers the full board because South flank zones lie in the North half.
const HEATMAP_COLS: u32 = 12;

const HEATMAP_ROWS: u32 = 12;

/// Last round counted as an opening round.
const OPENING_LAST_ROUND: u32 = 3;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HeatmapCellVM {
    pub col: u32,
    /// Row 0 is the top edge (North end) of the board.
    pub row: u32,
    pub count: u32,
    /// `count / max_count`, 0.0 when the map is empty.
    pub intensity: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PlacementHeatmapVM {
    pub cols: u32,
    pub rows: u32,
    pub max_count: u32,
    pub total_samples: u32,
    /// Only cells with a non-zero count.
    pub cells: Vec<HeatmapCellVM>,
}

/// Units placed by any player in the opening rounds of loaded 1v1 matches, sorted by name.
pub(crate) fn opening_placement_units<'a>(
    snapshots: impl IntoIterator<Item = &'a MatchSnapshot>,
) -> Vec<(String, String)> {
    let catalog = Catalog::bundled();
    let mut ids = BTreeSet::new();
    for snapshot in snapshots.into_iter().filter(|s| s.is_one_vs_one()) {
        for round in opening_rounds(snapshot) {
            for state in round.players.values() {
                ids.extend(state.units.iter().map(|u| u.unit_id.clone()));
            }
        }
    }
    let mut units: Vec<_> = ids
        .into_iter()
        .map(|id| {
            let name = catalog.lookup(CatalogKind::Unit, &id, None).name;
            (id, name)
        })
        .collect();
    units.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    units
}

/// Where units were placed in rounds 1 to 3 of loaded 1v1 matches.
///
/// North players are mirrored onto the South side. Each unit instance counts once,
/// at its first known position.
pub(crate) fn compute_opening_heatmap<'a>(
    snapshots: impl IntoIterator<Item = &'a MatchSnapshot>,
    unit_id: Option<&str>,
    winners_only: bool,
) -> PlacementHeatmapVM {
    let bounds = tb_board::BOUNDS;
    let mut counts = vec![0u32; (HEATMAP_COLS * HEATMAP_ROWS) as usize];
    let mut total_samples = 0;
    for snapshot in snapshots.into_iter().filter(|s| s.is_one_vs_one()) {
        for player in &snapshot.meta.players {
            if winners_only && !snapshot.meta.result.winner_player_ids.contains(&player.id) {
                continue;
            }
            let mirror = board_side(snapshot, &player.id) == Side::North;
            let mut seen = BTreeSet::new();
            for round in opening_rounds(snapshot) {
                let Some(state) = round.players.get(&player.id) else {
                    continue;
                };
                for unit in &state.units {
                    if !unit.position_known
                        || unit_id.is_some_and(|id| id != unit.unit_id)
                        || !seen.insert(unit.instance_id.as_str())
                    {
                        continue;
                    }
                    let (x, y) = if mirror {
                        (-unit.x, -unit.y)
                    } else {
                        (unit.x, unit.y)
                    };
                    let fx = (x - bounds.x) / bounds.width;
                    let fy = (bounds.y + bounds.height - y) / bounds.height;
                    if !(0.0..=1.0).contains(&fx) || !(0.0..=1.0).contains(&fy) {
                        continue;
                    }
                    let col = ((fx * f64::from(HEATMAP_COLS)) as u32).min(HEATMAP_COLS - 1);
                    let row = ((fy * f64::from(HEATMAP_ROWS)) as u32).min(HEATMAP_ROWS - 1);
                    counts[(row * HEATMAP_COLS + col) as usize] += 1;
                    total_samples += 1;
                }
            }
        }
    }
    let max_count = counts.iter().copied().max().unwrap_or(0);
    let cells = counts
        .iter()
        .enumerate()
        .filter(|(_, count)| **count > 0)
        .map(|(i, &count)| HeatmapCellVM {
            col: i as u32 % HEATMAP_COLS,
            row: i as u32 / HEATMAP_COLS,
            count,
            intensity: f64::from(count) / f64::from(max_count),
        })
        .collect();
    PlacementHeatmapVM {
        cols: HEATMAP_COLS,
        rows: HEATMAP_ROWS,
        max_count,
        total_samples,
        cells,
    }
}

fn opening_rounds(snapshot: &MatchSnapshot) -> impl Iterator<Item = &RoundSnapshot> {
    snapshot
        .rounds
        .iter()
        .filter(|r| r.round_number <= OPENING_LAST_ROUND)
}

#[cfg(test)]
mod tests {
    use super::*;

    use tb_domain::PatchData;

    #[test]
    fn opening_heatmap_mirrors_north_and_filters_winners() {
        let bytes = include_bytes!("../../../../fixtures/replays/ranked-2379.grbr");
        let snapshot =
            tb_grbr::parse_replay(bytes, "ranked-2379.grbr", Some(PatchData::bundled())).unwrap();
        let all = compute_opening_heatmap([&snapshot], None, false);
        assert_eq!(
            (all.total_samples, all.max_count, all.cells.len()),
            (25, 4, 15)
        );
        assert_eq!(
            all.total_samples,
            all.cells.iter().map(|c| c.count).sum::<u32>()
        );
        assert_eq!(all, compute_opening_heatmap([&snapshot], None, false));
        assert!(all.cells.iter().any(|c| c.intensity == 1.0));

        // Mirroring puts every main-zone placement into the South half (rows 6..12).
        let flank_cols = [0, HEATMAP_COLS - 1];
        for cell in &all.cells {
            assert!(
                cell.row >= HEATMAP_ROWS / 2 || flank_cols.contains(&cell.col),
                "unmirrored cell {cell:?}"
            );
        }

        // Swapping sides must give the same map.
        let mut swapped = snapshot.clone();
        for round in &mut swapped.rounds {
            for state in round.players.values_mut() {
                for unit in state.units.iter_mut() {
                    unit.x = -unit.x;
                    unit.y = -unit.y;
                }
            }
        }
        let north_ids: Vec<_> = snapshot
            .meta
            .players
            .iter()
            .filter(|p| board_side(&snapshot, &p.id) == Side::North)
            .map(|p| p.id.clone())
            .collect();
        assert_eq!(north_ids.len(), 1);
        if board_side(&swapped, &north_ids[0]) == Side::South {
            assert_eq!(compute_opening_heatmap([&swapped], None, false), all);
        }

        let winners = compute_opening_heatmap([&snapshot], None, true);
        assert!(!snapshot.meta.result.winner_player_ids.is_empty());
        assert_eq!(winners.total_samples, 12);

        let units = opening_placement_units([&snapshot]);
        let per_unit: u32 = units
            .iter()
            .map(|(id, _)| compute_opening_heatmap([&snapshot], Some(id), false).total_samples)
            .sum();
        assert_eq!(per_unit, all.total_samples);
    }
}
