//! Battle-skill objects earlier rounds left on the field.
//!
//! A replay checkpoint lists them as range items. Standard duels know two: a
//! Shield Airdrop, which stands until it is destroyed, and a Sticky Oil Bomb
//! area, which burns out cell by cell. Both take part in the next fight.

use std::collections::BTreeMap;

use mechcore_document::{OilArea, Position as LayoutPosition, Standing, rotate_oil_grid_rows};
use tb_domain::StandingZone;

use crate::catalog;

/// An oil line expands into this many circles.
const OIL_POINTS: usize = 7;
/// Each circle is masked by a square grid with this many cells per side.
const OIL_GRID: usize = 12;

/// Translates one recorded zone. `positions` are its control points in the side's own
/// frame. Returns `None` for an oil area without a surviving point.
pub(crate) fn standing(
    zone: &StandingZone,
    positions: Vec<LayoutPosition>,
    is_red: bool,
) -> Result<Option<Standing>, String> {
    let id = zone.skill_id;
    if id == catalog::shield_airdrop_skill() {
        match positions[..] {
            [position] => Ok(Some(Standing::Shield { position })),
            _ => Err(format!(
                "standing shield has {} centres, expected one",
                positions.len()
            )),
        }
    } else if id == catalog::sticky_oil_skill() {
        oil_area(zone, positions, is_red).map(|area| area.map(Standing::Oil))
    } else {
        Err(format!("standing battle skill {id} is not supported"))
    }
}

fn oil_area(
    zone: &StandingZone,
    control_points: Vec<LayoutPosition>,
    is_red: bool,
) -> Result<Option<OilArea>, String> {
    if control_points.len() != 2 {
        return Err(format!(
            "standing oil has {} control points, expected two",
            control_points.len()
        ));
    }
    let points = mask_bits(zone.active_state)?;
    if points.len() != OIL_POINTS {
        return Err(format!(
            "standing oil has {} points, expected {OIL_POINTS}",
            points.len()
        ));
    }
    let grids = oil_grids(&zone.grid_info)?;
    let active: Vec<usize> = (0..OIL_POINTS).filter(|&point| points[point]).collect();
    if active.is_empty() {
        return Ok(None);
    }
    if grids.len() != active.len() {
        return Err(format!(
            "standing oil has {} active points but {} grids",
            active.len(),
            grids.len()
        ));
    }
    let mut grid_rows = BTreeMap::new();
    for (point, rows) in active.into_iter().zip(grids) {
        let point = u32::try_from(point).map_err(|_| "oil point out of range")?;
        let rows = if is_red {
            rotate_oil_grid_rows(&rows)
        } else {
            rows
        };
        grid_rows.insert(point, rows);
    }
    let mut area = OilArea {
        control_points,
        grid_rows,
    };
    area.normalize_grid_rows();
    Ok(Some(area))
}

/// Reads a bit list stored below its highest set bit, first entry on top.
fn mask_bits(value: i32) -> Result<Vec<bool>, String> {
    let raw = value.cast_unsigned();
    let length = raw.checked_ilog2().ok_or("empty zone mask")?;
    Ok((0..length).rev().map(|bit| raw >> bit & 1 == 1).collect())
}

/// Splits `gridInfo` into one row set per active point. Every group starts with its word
/// count, and an empty group means the whole circle survives.
fn oil_grids(mut words: &[i32]) -> Result<Vec<Vec<u32>>, String> {
    let mut grids = Vec::new();
    while let Some((&count, rest)) = words.split_first() {
        let (group, tail) = usize::try_from(count)
            .ok()
            .and_then(|count| rest.split_at_checked(count))
            .ok_or("standing oil grid exceeds its data")?;
        words = tail;
        if group.is_empty() {
            grids.push(Vec::new());
            continue;
        }
        let mut cells = Vec::with_capacity(OIL_GRID * OIL_GRID);
        for &word in group {
            cells.extend(mask_bits(word)?);
        }
        if cells.len() != OIL_GRID * OIL_GRID {
            return Err(format!("standing oil grid has {} cells", cells.len()));
        }
        // Cells are stored column by column, the document wants one bit set per row.
        let mut rows = vec![0_u32; OIL_GRID];
        for (cell, _) in cells.iter().enumerate().filter(|(_, alive)| **alive) {
            rows[cell % OIL_GRID] |= 1 << (cell / OIL_GRID);
        }
        grids.push(rows);
    }
    Ok(grids)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: [LayoutPosition; 2] = [
        LayoutPosition { x: 10, y: -20 },
        LayoutPosition { x: 40, y: -20 },
    ];

    fn zone(skill_id: i32, active_state: i32, grid_info: Vec<i32>) -> StandingZone {
        StandingZone {
            skill_id,
            positions: Vec::new(),
            active_state,
            grid_info,
            remaining_rounds: 1,
        }
    }

    #[test]
    fn whole_oil_area_needs_no_grid() {
        let whole = zone(catalog::sticky_oil_skill(), 0b1111_1111, vec![0; 7]);
        let Some(Standing::Oil(area)) = standing(&whole, LINE.to_vec(), true).unwrap() else {
            panic!("expected oil");
        };
        assert_eq!(area.control_points, LINE);
        assert!(area.grid_rows.is_empty());
    }

    #[test]
    fn partial_oil_keeps_its_points_and_turns_for_red() {
        // Point 6 survives with its first cell only: 144 cells in 30-bit words.
        let mut words = vec![5, 1 << 30 | 1 << 29];
        words.extend([1 << 30; 3]);
        words.push(1 << 24);
        let partial = zone(catalog::sticky_oil_skill(), 0b1000_0001, words);
        let rows = |is_red| match standing(&partial, LINE.to_vec(), is_red).unwrap() {
            Some(Standing::Oil(area)) => area.grid_rows,
            other => panic!("expected oil, got {other:?}"),
        };
        let blue = rows(false);
        assert_eq!(blue.keys().copied().collect::<Vec<_>>(), [6]);
        assert_eq!(blue[&6][0], 1);
        assert!(blue[&6][1..].iter().all(|row| *row == 0));
        assert_eq!(rows(true)[&6][11], 1 << 11);
    }

    #[test]
    fn unreadable_zones_are_refused() {
        let shield = zone(catalog::shield_airdrop_skill(), 3, vec![0]);
        assert!(standing(&shield, LINE.to_vec(), false).is_err());
        assert!(standing(&zone(700_001, 3, vec![0]), LINE.to_vec(), false).is_err());
        let short = zone(catalog::sticky_oil_skill(), 0b1111_1111, vec![0; 6]);
        assert!(standing(&short, LINE.to_vec(), false).is_err());
        let truncated = zone(catalog::sticky_oil_skill(), 0b1000_0001, vec![5, 1]);
        assert!(standing(&truncated, LINE.to_vec(), false).is_err());
    }
}
