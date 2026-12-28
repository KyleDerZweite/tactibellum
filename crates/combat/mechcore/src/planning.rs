//! Native single-seat deployment transitions for research and decision export.
pub use mechcore_document::Position;
pub use mechcore_document::StaticPlacement;
use mechcore_document::build_catalog::{
    AliasesCatalog, BattleSkillMapRuleSpec, BattleSkillShapeSpec,
};
pub use mechcore_document::r#match::{
    Action, Offers, OpeningOffer, ReinforceChoice, SideState, SkillTarget, Turn,
};
use mechcore_document::{CompiledCatalog, Region, transition};
use std::collections::BTreeMap;
use tb_actions::atomic::{DeploymentPlan, Step};

use crate::catalog;

const GRID: i64 = 10;
const TOWER_FOOTPRINT: i64 = 20;
const OWN_TOWERS_LOCAL: [(i64, i64); 2] = [(-140, -170), (140, -170)];
const ENEMY_TOWER_X: [i64; 2] = [-140, 140];
const ENEMY_TOWER_Y: i64 = 170;
const ENEMY_TOWER_PROTECTION_RANGE: i64 = 140;
const SHIELD_RADIUS: i64 = 70;
const MAIN_REGIONS: [Region; 1] = [Region::Main];

/// A rectangle in the side's own frame, as its two corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GridRect {
    min: (i64, i64),
    max: (i64, i64),
}

impl GridRect {
    const fn around(center: (i64, i64), size: (i64, i64)) -> Self {
        Self {
            min: (center.0 - size.0 / 2, center.1 - size.1 / 2),
            max: (center.0 + size.0 / 2, center.1 + size.1 / 2),
        }
    }

    const fn overlaps(self, other: Self) -> bool {
        self.min.0 < other.max.0
            && other.min.0 < self.max.0
            && self.min.1 < other.max.1
            && other.min.1 < self.max.1
    }

    const fn within(self, region: Self) -> bool {
        self.min.0 >= region.min.0
            && self.max.0 <= region.max.0
            && self.min.1 >= region.min.1
            && self.max.1 <= region.max.1
    }

    const fn grid_aligned(self) -> bool {
        self.min.0.rem_euclid(GRID) == 0 && self.min.1.rem_euclid(GRID) == 0
    }
}

fn region_bounds(region: Region) -> GridRect {
    let territory = catalog::territory();
    let rect = match region {
        Region::Main => territory.main,
        Region::LeftFlank => territory.left_flank,
        Region::RightFlank => territory.right_flank,
    };
    GridRect {
        min: (rect.min_x, rect.min_y),
        max: (rect.max_x, rect.max_y),
    }
}

fn local(position: Position) -> (i64, i64) {
    (i64::from(position.x), i64::from(position.y))
}

fn formation_size(footprint: (i64, i64), rotated: bool, region: Region) -> (i64, i64) {
    if rotated ^ region.is_flank() {
        (footprint.1, footprint.0)
    } else {
        footprint
    }
}

fn unit_footprint(catalog: &CompiledCatalog, type_name: &str) -> Option<(i64, i64)> {
    let entry = catalog.units.get(type_name)?;
    entry.deployable.then_some(entry.footprint).flatten()
}

fn construction_footprint(catalog: &CompiledCatalog, type_name: &str) -> Option<(i64, i64)> {
    catalog.constructions.get(type_name)?.footprint
}

fn contraption_footprint(catalog: &CompiledCatalog, type_name: &str) -> Option<(i64, i64)> {
    catalog.contraptions.get(type_name)?.footprint
}

struct Occupant {
    region: Region,
    rect: GridRect,
    unit: Option<i32>,
}

impl Occupant {
    fn is_ignored(&self, ignore: Option<i32>) -> bool {
        ignore.is_some() && self.unit == ignore
    }
}

fn occupants(catalog: &CompiledCatalog, state: &SideState) -> Vec<Occupant> {
    let mut placed = Vec::new();
    for formation in state.active_units() {
        let Some(position) = formation.position else {
            continue;
        };
        let region = catalog::region_of(position);
        if let Some(footprint) = unit_footprint(catalog, &formation.type_name) {
            placed.push(Occupant {
                region,
                rect: GridRect::around(
                    local(position),
                    formation_size(footprint, formation.rotated == Some(true), region),
                ),
                unit: Some(formation.index),
            });
        }
    }
    for construction in &state.constructions {
        if let Some(footprint) = construction_footprint(catalog, &construction.type_name) {
            placed.push(Occupant {
                region: catalog::region_of(construction.position),
                rect: GridRect::around(local(construction.position), footprint),
                unit: None,
            });
        }
    }
    for center in OWN_TOWERS_LOCAL {
        placed.push(Occupant {
            region: Region::Main,
            rect: GridRect::around(center, (TOWER_FOOTPRINT, TOWER_FOOTPRINT)),
            unit: None,
        });
    }
    for contraption in &state.contraptions {
        if matches!(contraption.type_name.as_str(), "shield" | "missile") {
            continue;
        }
        if let Some(footprint) = contraption_footprint(catalog, &contraption.type_name) {
            placed.push(Occupant {
                region: catalog::region_of(contraption.position),
                rect: GridRect::around(local(contraption.position), footprint),
                unit: None,
            });
        }
    }
    placed
}

struct Geometry<'a> {
    catalog: &'a CompiledCatalog,
    occupants: Vec<Occupant>,
}

impl<'a> Geometry<'a> {
    fn new(catalog: &'a CompiledCatalog, state: &SideState) -> Self {
        Self {
            catalog,
            occupants: occupants(catalog, state),
        }
    }

    fn region_open(round: u32, region: Region) -> bool {
        !region.is_flank() || round >= 2
    }

    fn unit_fits(
        &self,
        ignore: Option<i32>,
        footprint: (i64, i64),
        position: Position,
        rotated: bool,
    ) -> bool {
        let region = catalog::region_of(position);
        let size = formation_size(footprint, rotated, region);
        let rect = GridRect::around(local(position), size);
        rect.within(region_bounds(region))
            && !self.occupants.iter().any(|other| {
                other.region == region && !other.is_ignored(ignore) && other.rect.overlaps(rect)
            })
    }

    fn unit_position_legal(
        &self,
        round: u32,
        footprint: (i64, i64),
        position: Position,
        rotated: bool,
        ignore: Option<i32>,
    ) -> bool {
        let region = catalog::region_of(position);
        let rect = GridRect::around(local(position), formation_size(footprint, rotated, region));
        Self::region_open(round, region)
            && rect.grid_aligned()
            && self.unit_fits(ignore, footprint, position, rotated)
    }

    fn grid_positions(
        &self,
        round: u32,
        footprint: (i64, i64),
        rotated: bool,
        ignore: Option<i32>,
    ) -> Vec<Position> {
        let regions: &[Region] = if round >= 2 {
            &Region::ALL
        } else {
            &MAIN_REGIONS
        };
        let mut positions = Vec::new();
        for &region in regions {
            let bounds = region_bounds(region);
            let size = formation_size(footprint, rotated, region);
            let mut x = bounds.min.0;
            while x + size.0 <= bounds.max.0 {
                let mut y = bounds.min.1;
                while y + size.1 <= bounds.max.1 {
                    let rect = GridRect {
                        min: (x, y),
                        max: (x + size.0, y + size.1),
                    };
                    if rect.within(bounds)
                        && !self.occupants.iter().any(|other| {
                            other.region == region
                                && !other.is_ignored(ignore)
                                && other.rect.overlaps(rect)
                        })
                    {
                        let center = (x + size.0 / 2, y + size.1 / 2);
                        if let (Ok(cx), Ok(cy)) = (i32::try_from(center.0), i32::try_from(center.1))
                        {
                            positions.push(Position { x: cx, y: cy });
                        }
                    }
                    y += GRID;
                }
                x += GRID;
            }
        }
        positions
    }

    fn contraption_fits(&self, type_name: &str, position: Position) -> bool {
        if matches!(type_name, "shield" | "missile") {
            return true;
        }
        let Some(footprint) = contraption_footprint(self.catalog, type_name) else {
            return false;
        };
        let region = catalog::region_of(position);
        let rect = GridRect::around(local(position), footprint);
        rect.within(region_bounds(region))
            && !self
                .occupants
                .iter()
                .any(|other| other.region == region && other.rect.overlaps(rect))
    }

    /// Grid and map legality of a contraption release. A shield or missile
    /// takes no part in deployment collision and is not grid aligned, but its
    /// center must stay inside the main deployment region (the shield by its
    /// radius). Other contraptions sit on the main grid.
    fn contraption_legal(&self, round: u32, type_name: &str, position: Position) -> bool {
        let main = region_bounds(Region::Main);
        let (x, y) = local(position);
        match type_name {
            "shield" => {
                x >= main.min.0 + SHIELD_RADIUS
                    && x <= main.max.0 - SHIELD_RADIUS
                    && y >= main.min.1 + SHIELD_RADIUS
                    && y <= main.max.1 - SHIELD_RADIUS
            }
            "missile" => x >= main.min.0 && x <= main.max.0 && y >= main.min.1 && y <= main.max.1,
            _ => {
                let Some(footprint) = contraption_footprint(self.catalog, type_name) else {
                    return false;
                };
                let region = catalog::region_of(position);
                let rect = GridRect::around(local(position), footprint);
                Self::region_open(round, region)
                    && rect.grid_aligned()
                    && self.contraption_fits(type_name, position)
            }
        }
    }

    fn contraption_positions(&self, round: u32, type_name: &str) -> Vec<Position> {
        let main = region_bounds(Region::Main);
        let mut positions = Vec::new();
        match type_name {
            "shield" => {
                let min_x = main.min.0 + SHIELD_RADIUS;
                let max_x = main.max.0 - SHIELD_RADIUS;
                let min_y = main.min.1 + SHIELD_RADIUS;
                let max_y = main.max.1 - SHIELD_RADIUS;
                let mut x = min_x.div_euclid(GRID) * GRID;
                if x < min_x {
                    x += GRID;
                }
                while x <= max_x {
                    let mut y = min_y.div_euclid(GRID) * GRID;
                    if y < min_y {
                        y += GRID;
                    }
                    while y <= max_y {
                        if let (Ok(cx), Ok(cy)) = (i32::try_from(x), i32::try_from(y)) {
                            positions.push(Position { x: cx, y: cy });
                        }
                        y += GRID;
                    }
                    x += GRID;
                }
            }
            "missile" => {
                let mut x = main.min.0;
                while x <= main.max.0 {
                    let mut y = main.min.1;
                    while y <= main.max.1 {
                        if let (Ok(cx), Ok(cy)) = (i32::try_from(x), i32::try_from(y)) {
                            positions.push(Position { x: cx, y: cy });
                        }
                        y += GRID;
                    }
                    x += GRID;
                }
            }
            _ => {
                let Some(size) = contraption_footprint(self.catalog, type_name) else {
                    return positions;
                };
                let regions: &[Region] = if round >= 2 {
                    &Region::ALL
                } else {
                    &MAIN_REGIONS
                };
                for &region in regions {
                    let bounds = region_bounds(region);
                    let mut x = bounds.min.0;
                    while x + size.0 <= bounds.max.0 {
                        let mut y = bounds.min.1;
                        while y + size.1 <= bounds.max.1 {
                            let rect = GridRect {
                                min: (x, y),
                                max: (x + size.0, y + size.1),
                            };
                            if rect.within(bounds)
                                && !self.occupants.iter().any(|other| {
                                    other.region == region && other.rect.overlaps(rect)
                                })
                            {
                                let center = (x + size.0 / 2, y + size.1 / 2);
                                if let (Ok(cx), Ok(cy)) =
                                    (i32::try_from(center.0), i32::try_from(center.1))
                                {
                                    positions.push(Position { x: cx, y: cy });
                                }
                            }
                            y += GRID;
                        }
                        x += GRID;
                    }
                }
            }
        }
        positions
    }
}

fn point_within(position: Position, min_x: i64, max_x: i64, min_y: i64, max_y: i64) -> bool {
    let x = i64::from(position.x);
    let y = i64::from(position.y);
    (min_x..=max_x).contains(&x) && (min_y..=max_y).contains(&y)
}

const fn battle_skill_margin(shape: BattleSkillShapeSpec) -> i64 {
    match shape {
        BattleSkillShapeSpec::Circle { radius } => radius,
        BattleSkillShapeSpec::RandomCircle {
            outer_radius,
            radius,
        } => outer_radius + radius,
        BattleSkillShapeSpec::Line { width } | BattleSkillShapeSpec::Path { width, .. } => {
            width / 2
        }
    }
}

fn battle_skill_path_legal(shape: BattleSkillShapeSpec, positions: &[Position]) -> bool {
    let BattleSkillShapeSpec::Path { max_segment, .. } = shape else {
        return true;
    };
    for pair in positions.windows(2) {
        let [from, to] = pair else {
            unreachable!();
        };
        let nearest = |a: i32, b: i32| {
            let delta = (i64::from(b) - i64::from(a)).abs();
            let opens_towards_source = (b > 0 && a > b) || (b < 0 && a < b) || b == 0;
            (delta - i64::from(opens_towards_source)).max(0)
        };
        let dx = i64::from(to.x) - i64::from(from.x);
        let dy = i64::from(to.y) - i64::from(from.y);
        let squared = i128::from(dx) * i128::from(dx) + i128::from(dy) * i128::from(dy);
        let limit = i128::from(max_segment) * i128::from(max_segment);
        let nx = i128::from(nearest(from.x, to.x));
        let ny = i128::from(nearest(from.y, to.y));
        let nearest_squared = nx * nx + ny * ny;
        let float_tangent = nearest_squared == limit && nx != 0 && ny != 0;
        if squared > limit && nearest_squared >= limit && !float_tangent {
            return false;
        }
    }
    true
}

fn battle_skill_overlaps_map(positions: &[Position], shape: BattleSkillShapeSpec) -> bool {
    match shape {
        BattleSkillShapeSpec::Circle { radius } => positions
            .iter()
            .any(|&position| circle_overlaps_map(position, radius)),
        BattleSkillShapeSpec::RandomCircle {
            outer_radius,
            radius,
        } => positions
            .iter()
            .any(|&position| circle_overlaps_map(position, outer_radius + radius)),
        BattleSkillShapeSpec::Line { width } | BattleSkillShapeSpec::Path { width, .. } => {
            positions
                .windows(2)
                .any(|segment| thick_segment_overlaps_map(segment[0], segment[1], width / 2))
        }
    }
}

fn circle_overlaps_map(position: Position, radius: i64) -> bool {
    let bound = catalog::territory().bound;
    let x = i64::from(position.x);
    let y = i64::from(position.y);
    let nearest_x = x.clamp(bound.min_x, bound.max_x);
    let nearest_y = y.clamp(bound.min_y, bound.max_y);
    let dx = i128::from(x - nearest_x);
    let dy = i128::from(y - nearest_y);
    dx * dx + dy * dy <= i128::from(radius).pow(2)
}

fn thick_segment_overlaps_map(start: Position, end: Position, radius: i64) -> bool {
    let bound = catalog::territory().bound;
    let start = (i64::from(start.x), i64::from(start.y));
    let end = (i64::from(end.x), i64::from(end.y));
    let corners = [
        (bound.min_x, bound.min_y),
        (bound.min_x, bound.max_y),
        (bound.max_x, bound.max_y),
        (bound.max_x, bound.min_y),
    ];
    let point_in = |(x, y): (i64, i64)| {
        (bound.min_x..=bound.max_x).contains(&x) && (bound.min_y..=bound.max_y).contains(&y)
    };
    let cross = |origin: (i64, i64), left: (i64, i64), right: (i64, i64)| {
        i128::from(left.0 - origin.0) * i128::from(right.1 - origin.1)
            - i128::from(left.1 - origin.1) * i128::from(right.0 - origin.0)
    };
    let on_segment = |point: (i64, i64), a: (i64, i64), b: (i64, i64)| {
        (a.0.min(b.0)..=a.0.max(b.0)).contains(&point.0)
            && (a.1.min(b.1)..=a.1.max(b.1)).contains(&point.1)
    };
    let segments_intersect = |a: (i64, i64), b: (i64, i64), c: (i64, i64), d: (i64, i64)| {
        let left = cross(a, b, c);
        let right = cross(a, b, d);
        let second_left = cross(c, d, a);
        let second_right = cross(c, d, b);
        if (left == 0 && on_segment(c, a, b))
            || (right == 0 && on_segment(d, a, b))
            || (second_left == 0 && on_segment(a, c, d))
            || (second_right == 0 && on_segment(b, c, d))
        {
            return true;
        }
        left.signum() != right.signum() && second_left.signum() != second_right.signum()
    };
    if point_in(start)
        || point_in(end)
        || corners
            .iter()
            .copied()
            .zip(corners.iter().copied().cycle().skip(1))
            .take(4)
            .any(|(left, right)| segments_intersect(start, end, left, right))
    {
        return true;
    }
    let radius_squared = i128::from(radius).pow(2);
    let point_to_map = |(x, y): (i64, i64)| {
        let nearest_x = x.clamp(bound.min_x, bound.max_x);
        let nearest_y = y.clamp(bound.min_y, bound.max_y);
        let dx = i128::from(x - nearest_x);
        let dy = i128::from(y - nearest_y);
        dx * dx + dy * dy
    };
    let point_within_segment = |point: (i64, i64), start: (i64, i64), end: (i64, i64)| {
        let dx = i128::from(end.0 - start.0);
        let dy = i128::from(end.1 - start.1);
        let offset_x = i128::from(point.0 - start.0);
        let offset_y = i128::from(point.1 - start.1);
        let length_squared = dx * dx + dy * dy;
        if length_squared == 0 {
            return offset_x * offset_x + offset_y * offset_y <= radius_squared;
        }
        let projection = offset_x * dx + offset_y * dy;
        if projection <= 0 {
            return offset_x * offset_x + offset_y * offset_y <= radius_squared;
        }
        if projection >= length_squared {
            let end_x = i128::from(point.0 - end.0);
            let end_y = i128::from(point.1 - end.1);
            return end_x * end_x + end_y * end_y <= radius_squared;
        }
        let perpendicular = offset_x * dy - offset_y * dx;
        perpendicular
            .checked_mul(perpendicular)
            .is_some_and(|distance| distance <= radius_squared * length_squared)
    };
    point_to_map(start) <= radius_squared
        || point_to_map(end) <= radius_squared
        || corners
            .iter()
            .copied()
            .any(|corner| point_within_segment(corner, start, end))
}

/// Whether `area` is a legal target for the commander skill `id`.
///
/// The deployment transition does not check area targets; this mirrors the
/// native path range, map rule and enemy-tower exclusion used by layout
/// compilation. Coordinates are in the side's local frame.
#[must_use]
pub fn battle_skill_area_legal(id: i32, area: &[Position]) -> bool {
    let catalog = catalog::current_catalog();
    let Some(type_name) = catalog.battle_skill_type_from_id(id) else {
        return false;
    };
    let Some(spec) = catalog.raw.commander_skills.get(type_name) else {
        return false;
    };
    let Some(deployment) = spec.deployment else {
        return false;
    };
    if area.len() != deployment.positions {
        return false;
    }
    if !battle_skill_path_legal(deployment.shape, area) {
        return false;
    }
    let bound = catalog::territory().bound;
    let valid_map = match deployment.map_rule {
        BattleSkillMapRuleSpec::Overlap => battle_skill_overlaps_map(area, deployment.shape),
        BattleSkillMapRuleSpec::Center => area
            .iter()
            .all(|&p| point_within(p, bound.min_x, bound.max_x, bound.min_y, bound.max_y)),
        BattleSkillMapRuleSpec::Contained => {
            let margin = battle_skill_margin(deployment.shape);
            area.iter().all(|&p| {
                point_within(
                    p,
                    bound.min_x + margin,
                    bound.max_x - margin,
                    bound.min_y + margin,
                    bound.max_y - margin,
                )
            })
        }
    };
    if !valid_map {
        return false;
    }
    if let Some(radius) = deployment.tower_exclusion_radius {
        let minimum_distance = ENEMY_TOWER_PROTECTION_RANGE + radius;
        let minimum_distance_q32 = minimum_distance << 32;
        for &position in area {
            let x = i64::from(position.x);
            let y = i64::from(position.y);
            for &tower_x in &ENEMY_TOWER_X {
                let dx = x - tower_x;
                let dy = y - ENEMY_TOWER_Y;
                let distance_q32 =
                    mechcore_document::fixed::fpcs_sqrt_fastest((dx * dx + dy * dy) << 32);
                if distance_q32 <= minimum_distance_q32 {
                    return false;
                }
            }
        }
    }
    true
}

/// The position a match opens from before its round-zero choice.
#[must_use]
pub fn before_opening(reactor_core: i32, constructions: Vec<StaticPlacement>) -> SideState {
    catalog::scope(|| transition::before_opening(reactor_core, constructions))
}

#[derive(Clone, Debug)]
pub struct Plan<'a> {
    pub state: SideState,
    pub ended: bool,
    red: bool,
    offers: Option<&'a Offers>,
    loadout: &'a BTreeMap<i32, Vec<i32>>,
    opening: Option<&'a [OpeningOffer]>,
    opening_chosen: Option<i32>,
}

impl<'a> Plan<'a> {
    pub fn new(
        mut state: SideState,
        red: bool,
        offers: Option<&'a Offers>,
        loadout: &'a BTreeMap<i32, Vec<i32>>,
    ) -> Self {
        catalog::scope(|| transition::open_allowances(&mut state));
        if offers.is_some() && state.reinforce_choice.is_none() {
            state.reinforce_choice = Some(Offers::UNANSWERED);
        }
        Self {
            state,
            red,
            offers,
            loadout,
            opening: None,
            opening_chosen: None,
            ended: false,
        }
    }

    /// Attach round zero's opening deal and recorded choice.
    #[must_use]
    pub fn with_opening(mut self, offers: &'a [OpeningOffer], chosen: Option<i32>) -> Self {
        self.opening = Some(offers);
        self.opening_chosen = chosen;
        self
    }

    /// Legal 10 m grid positions for buying `unit` at `rotated` in `round`.
    #[must_use]
    pub fn buy_positions(&self, round: u32, unit: i32, rotated: bool) -> Vec<Position> {
        let catalog = catalog::current_catalog();
        let Some((_, footprint)) = catalog.unit_type_from_id(unit) else {
            return Vec::new();
        };
        Geometry::new(catalog, &self.state).grid_positions(round, footprint, rotated, None)
    }

    /// Legal 10 m grid positions for moving formation `index` at `rotated` in `round`.
    #[must_use]
    pub fn move_positions(&self, round: u32, index: i32, rotated: bool) -> Vec<Position> {
        let catalog = catalog::current_catalog();
        let Some(formation) = self.state.active_units().find(|u| u.index == index) else {
            return Vec::new();
        };
        if !catalog::scope(|| formation.movable(&self.state)) {
            return Vec::new();
        }
        let Some(footprint) = unit_footprint(catalog, &formation.type_name) else {
            return Vec::new();
        };
        Geometry::new(catalog, &self.state).grid_positions(round, footprint, rotated, Some(index))
    }

    /// Legal 10 m grid positions for releasing `contraption` in `round`.
    #[must_use]
    pub fn contraption_positions(&self, round: u32, contraption: i32) -> Vec<Position> {
        let catalog = catalog::current_catalog();
        let Some(entry) = catalog.contraptions.values().find(|e| e.id == contraption) else {
            return Vec::new();
        };
        Geometry::new(catalog, &self.state).contraption_positions(round, &entry.name)
    }

    /// Whether a buy of `unit` at `position` and `rotated` is on the legal grid.
    #[must_use]
    pub fn buy_position_legal(
        &self,
        round: u32,
        unit: i32,
        position: Position,
        rotated: bool,
    ) -> bool {
        let catalog = catalog::current_catalog();
        let Some((_, footprint)) = catalog.unit_type_from_id(unit) else {
            return false;
        };
        Geometry::new(catalog, &self.state)
            .unit_position_legal(round, footprint, position, rotated, None)
    }

    /// Whether moving formation `index` to `position` and `rotated` is on the legal grid.
    #[must_use]
    pub fn move_position_legal(
        &self,
        round: u32,
        index: i32,
        position: Position,
        rotated: bool,
    ) -> bool {
        let catalog = catalog::current_catalog();
        let Some(formation) = self.state.active_units().find(|u| u.index == index) else {
            return false;
        };
        if !catalog::scope(|| formation.movable(&self.state)) {
            return false;
        }
        let Some(footprint) = unit_footprint(catalog, &formation.type_name) else {
            return false;
        };
        Geometry::new(catalog, &self.state).unit_position_legal(
            round,
            footprint,
            position,
            rotated,
            Some(index),
        )
    }

    /// Whether `position` is a legal release position for `contraption`.
    #[must_use]
    pub fn contraption_position_legal(
        &self,
        round: u32,
        contraption: i32,
        position: Position,
    ) -> bool {
        let catalog = catalog::current_catalog();
        let Some(entry) = catalog.contraptions.values().find(|e| e.id == contraption) else {
            return false;
        };
        Geometry::new(catalog, &self.state).contraption_legal(round, &entry.name, position)
    }

    /// Whether `area` is a legal area target for commander skill `id`.
    #[must_use]
    pub fn battle_skill_area_legal(&self, id: i32, area: &[Position]) -> bool {
        battle_skill_area_legal(id, area)
    }
}

impl DeploymentPlan for Plan<'_> {
    type Action = Action;
    fn after(&self, step: &Step<Action>) -> Result<Self, String> {
        catalog::scope(|| self.advanced(step))
    }
}

impl Plan<'_> {
    /// [`DeploymentPlan::after`] inside a catalog scope.
    fn advanced(&self, step: &Step<Action>) -> Result<Self, String> {
        if self.ended {
            return Err("deployment has ended".into());
        }
        let mut next = self.clone();
        if let Some(offers) = self.opening {
            if self.opening_chosen.is_none() {
                let Step::Act(Action::ChooseAdvanceTeam {
                    index,
                    id,
                    specialist,
                }) = step
                else {
                    return Err("opening choice required".into());
                };
                let slot = usize::try_from(*index)
                    .ok()
                    .and_then(|slot| offers.get(slot))
                    .ok_or("opening offer index out of range")?;
                if slot.team != *id || slot.specialist != *specialist {
                    return Err("opening does not match dealt offer".into());
                }
                next.state = transition::deployed(
                    catalog::economy(),
                    &self.state,
                    std::slice::from_ref(match step {
                        Step::Act(action) => action,
                        Step::EndTurn => unreachable!(),
                    }),
                    self.red,
                    None,
                )
                .map_err(|e| e.to_string())?;
                next.opening_chosen = Some(*index);
                return Ok(next);
            }
            return match step {
                Step::EndTurn => {
                    transition::check_reinforcement_finished(self.state.reinforce_choice, false)
                        .map_err(|e| e.to_string())?;
                    next.ended = true;
                    Ok(next)
                }
                _ => Err("opening already chosen".into()),
            };
        }
        let Step::Act(action) = step else {
            transition::check_reinforcement_finished(self.state.reinforce_choice, false)
                .map_err(|e| e.to_string())?;
            next.ended = true;
            return Ok(next);
        };
        if matches!(action, Action::ChooseAdvanceTeam { .. }) {
            return Err("opening choice outside round zero".into());
        }
        if let Action::UpgradeTechnology { unit, tech } = action
            && !self.loadout.get(unit).is_some_and(|ids| ids.contains(tech))
        {
            return Err("technology outside loadout".into());
        }
        let catalog = catalog::current_catalog();
        match action {
            Action::BuyUnit {
                unit,
                position: Some(position),
                rotated,
            } => {
                let Some((_, footprint)) = catalog.unit_type_from_id(*unit) else {
                    return Err("unknown deployable unit".into());
                };
                let geometry = Geometry::new(catalog, &self.state);
                if !geometry.unit_fits(None, footprint, *position, *rotated) {
                    return Err("placement off grid or overlapping".into());
                }
            }
            Action::MoveUnit {
                index,
                position,
                rotated,
            } => {
                let Some(formation) = self.state.active_units().find(|u| u.index == *index) else {
                    return Err("missing formation".into());
                };
                let Some(footprint) = unit_footprint(catalog, &formation.type_name) else {
                    return Err("unknown formation type".into());
                };
                let geometry = Geometry::new(catalog, &self.state);
                if !geometry.unit_fits(Some(*index), footprint, *position, *rotated) {
                    return Err("placement off grid or overlapping".into());
                }
            }
            Action::ReleaseContraption {
                contraption,
                position,
            } => {
                let Some(entry) = catalog.contraptions.values().find(|e| e.id == *contraption)
                else {
                    return Err("unknown contraption".into());
                };
                let geometry = Geometry::new(catalog, &self.state);
                if !geometry.contraption_fits(&entry.name, *position) {
                    return Err("contraption outside its available region or overlapping".into());
                }
            }
            Action::ReleaseCommanderSkill {
                id,
                target: SkillTarget::Area(area),
                ..
            } if !battle_skill_area_legal(*id, area) => {
                return Err("battle skill area outside legal placement".into());
            }
            _ => {}
        }
        transition::check_operation(&self.state, action).map_err(|e| e.to_string())?;
        next.state = transition::deployed(
            &catalog.economy,
            &self.state,
            std::slice::from_ref(action),
            self.red,
            self.offers,
        )
        .map_err(|e| e.to_string())?;
        next.ended = matches!(action, Action::Concede);
        Ok(next)
    }
}

impl Plan<'_> {
    /// Generate one-step continuations for a batch of local grid points and
    /// spell paths. The caller can iterate spatial batches independently.
    pub fn choices(
        &self,
        round: u32,
        points: &[Position],
        areas: &[Vec<Position>],
    ) -> Vec<Step<Action>> {
        catalog::scope(|| self.legal_choices(round, points, areas))
    }

    /// [`Self::choices`] inside a catalog scope.
    fn legal_choices(
        &self,
        round: u32,
        points: &[Position],
        areas: &[Vec<Position>],
    ) -> Vec<Step<Action>> {
        if self.ended {
            return vec![];
        }
        let mut choices = Vec::new();
        let mut consider = |action| {
            let step = Step::Act(action);
            if self.after(&step).is_ok() {
                choices.push(step);
            }
        };
        if let Some(offers) = self.opening {
            if round == 0 {
                if self.opening_chosen.is_none() {
                    for (index, offer) in offers.iter().enumerate() {
                        if let Ok(index) = i32::try_from(index) {
                            consider(Action::ChooseAdvanceTeam {
                                index,
                                id: offer.team,
                                specialist: offer.specialist,
                            });
                        }
                    }
                } else if self.after(&Step::EndTurn).is_ok() {
                    choices.push(Step::EndTurn);
                }
                return choices;
            }
            if self.opening_chosen.is_none() {
                return choices;
            }
        }
        if let Some(deal) = self.offers
            && self.state.reinforce_choice == Some(Offers::UNANSWERED)
        {
            for index in 0..=deal.decline_index() {
                if let Some(id) = deal.choice(index) {
                    consider(Action::ChooseReinforceItem { index, id });
                }
            }
            return choices;
        }
        let catalog = catalog::current_catalog();
        let geometry = Geometry::new(catalog, &self.state);
        for entry in catalog.units.values().filter(|entry| entry.deployable) {
            let unit = entry.id;
            if !self.state.unlocked_units.contains(&unit) {
                consider(Action::UnlockUnit { unit });
                continue;
            }
            if self.state.shop.buys_remaining > 0
                && let Some(footprint) = entry.footprint
            {
                for &position in points {
                    for rotated in [false, true] {
                        if geometry.unit_position_legal(round, footprint, position, rotated, None) {
                            consider(Action::BuyUnit {
                                unit,
                                position: Some(position),
                                rotated,
                            });
                        }
                    }
                }
            }
        }
        for (&unit, techs) in self.loadout {
            if !self.state.unlocked_units.contains(&unit) {
                continue;
            }
            for &tech in techs {
                consider(Action::UpgradeTechnology { unit, tech });
            }
        }
        for u in self.state.active_units() {
            let index = u.index;
            if u.exp.is_some_and(mechcore_document::Experience::is_full) {
                consider(Action::UpgradeUnit { index });
            }
            for &equipment in &self.state.equipments {
                consider(Action::UseEquipment { equipment, index });
            }
            if u.movable(&self.state)
                && let Some(footprint) = unit_footprint(catalog, &u.type_name)
            {
                for &position in points {
                    for rotated in [false, true] {
                        if (u.position != Some(position) || u.rotated.unwrap_or(false) != rotated)
                            && geometry.unit_position_legal(
                                round,
                                footprint,
                                position,
                                rotated,
                                Some(index),
                            )
                        {
                            consider(Action::MoveUnit {
                                index,
                                position,
                                rotated,
                            });
                        }
                    }
                }
            }
        }
        for tower in 0..2 {
            consider(Action::StrengthenTower { tower });
        }
        for entry in &catalog.tower_cards.energy_tower_skills {
            consider(Action::ActiveEnergyTowerSkill { skill: entry.id });
        }
        for entry in &catalog.tower_cards.blueprints {
            consider(Action::ActiveBlueprint { id: entry.id });
        }
        for entry in catalog.contraptions.values() {
            for &position in points {
                if geometry.contraption_legal(round, &entry.name, position) {
                    consider(Action::ReleaseContraption {
                        contraption: entry.id,
                        position,
                    });
                }
            }
        }
        for slot in &self.state.battle_skills {
            // A slot that is cooling or already released this round cannot
            // spend another action in a free rollout, even for an area target
            // that the deployment transition would accept.
            if slot.cooldown > 0 || slot.release.is_some() {
                continue;
            }
            let mut release = |target| {
                consider(Action::ReleaseCommanderSkill {
                    index: slot.index,
                    id: slot.id,
                    target,
                })
            };
            if catalog.is_recovery_skill(slot.id)
                || catalog.is_training_skill(slot.id)
                || catalog.is_redeploy_skill(slot.id)
            {
                for u in self.state.active_units() {
                    release(SkillTarget::Unit(u.index));
                }
                if catalog.is_recovery_skill(slot.id) {
                    for c in &self.state.constructions {
                        release(SkillTarget::Construction(c.index));
                    }
                }
            } else {
                for area in areas {
                    release(SkillTarget::Area(area.clone()));
                }
            }
        }
        if self.after(&Step::EndTurn).is_ok() {
            choices.push(Step::EndTurn);
        }
        choices
    }
}

/// Metadata recorded for a seat, including account name, rating and stream seed.
/// The local replay and `Player.log` carry these fields; offline analysis may retain them.
#[derive(Debug)]
pub struct Seat {
    pub name: Option<String>,
    pub elo_score: Option<i32>,
    pub seed: Option<i32>,
    pub offers: Vec<OpeningOffer>,
    pub chosen: Option<i32>,
    pub constructions: Vec<StaticPlacement>,
    pub reactor_core: Option<i32>,
    pub loadout: BTreeMap<i32, Vec<i32>>,
}

#[derive(Debug)]
pub struct Decisions {
    pub seats: [Seat; 2],
    pub turns: Vec<Turn>,
}

pub fn historical(bytes: &[u8]) -> Result<Decisions, String> {
    let game = catalog::scope(|| mechcore_document::migrate::adapt_match_all_rounds(bytes))?;
    Ok(Decisions {
        seats: [game.blue, game.red].map(|s| Seat {
            name: s.name,
            elo_score: s.elo_score,
            seed: s.seed,
            offers: s.offers,
            chosen: s.opening.map(|o| o.choose),
            constructions: s.constructions,
            reactor_core: s.reactor_core,
            loadout: s.tech_loadout,
        }),
        turns: game.turns,
    })
}

pub fn recorded(bytes: &[u8]) -> Result<Decisions, String> {
    let convert =
        |bytes: &[u8]| catalog::scope(|| mechcore_document::convert::match_from_grbr(bytes));
    let game = convert(bytes).or_else(|error| {
        let (prefix, _) = tb_grbr::envelope::before_incomplete_turn(bytes).ok_or(error)?;
        convert(prefix.as_bytes())
    })?;
    Ok(Decisions {
        seats: [game.blue, game.red].map(|s| Seat {
            name: Some(s.name),
            elo_score: s.elo_score,
            seed: s.seed,
            offers: s.opening.offers,
            chosen: s.opening.choose,
            constructions: s.constructions,
            reactor_core: s.reactor_core,
            loadout: s.tech_loadout,
        }),
        turns: game.turns,
    })
}

/// Names that older builds used for current catalog entries.
pub fn aliases() -> &'static AliasesCatalog {
    catalog::aliases()
}

pub fn offer(id: i32) -> (bool, Option<i32>) {
    let economy = catalog::economy();
    (economy.unit_reinforcement(id).is_some(), economy.card(id))
}

/// Replay the complete command stream independently of the atomic exporter.
pub fn reference(turn: &Turn, red: bool) -> Result<SideState, String> {
    let (state, actions) = if red {
        (&turn.state.red, &turn.actions.red)
    } else {
        (&turn.state.blue, &turn.actions.blue)
    };
    let mut state = state.clone();
    catalog::scope(|| transition::open_allowances(&mut state));
    if turn.state.reinforce_offers.is_some() && state.reinforce_choice.is_none() {
        state.reinforce_choice = Some(Offers::UNANSWERED);
    }
    catalog::scope(|| {
        transition::deployed(
            catalog::economy(),
            &state,
            actions,
            red,
            turn.state.reinforce_offers.as_ref(),
        )
    })
    .map_err(|e| e.to_string())
}

/// Prefer the final pose at purchase time. Retain the original sequence
/// whenever an intermediate cell or a crossing changes the native afterstate.
pub fn canonical(
    plan: &Plan,
    actions: &[Action],
    expected: &SideState,
) -> Result<Vec<Action>, String> {
    let mut trace = plan.clone();
    let mut buys = BTreeMap::new();
    let mut output = Vec::new();
    for action in actions {
        if let Action::BuyUnit { .. } = action {
            buys.insert(trace.state.next_index.unit, output.len());
        }
        trace = trace.after(&Step::Act(action.clone()))?;
        if let Action::MoveUnit {
            index,
            position,
            rotated,
        } = action
            && let Some(&slot) = buys.get(index)
            && let Action::BuyUnit {
                position: at,
                rotated: turn,
                ..
            } = &mut output[slot]
        {
            *at = Some(*position);
            *turn = *rotated;
        } else {
            output.push(action.clone())
        }
    }
    if trace.state != *expected {
        return Err("original deployment mismatch".into());
    }
    if output.len() < actions.len()
        && output
            .iter()
            .try_fold(plan.clone(), |p, a| p.after(&Step::Act(a.clone())))
            .is_ok_and(|p| p.state == *expected)
    {
        Ok(output)
    } else {
        Ok(actions.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Decisions {
        let bytes = include_bytes!("../../../../fixtures/replays/2409/match-clean-2409.grbr");
        recorded(bytes).expect("fixture replay")
    }

    #[test]
    fn ending_is_terminal_and_does_not_spend() {
        let loadout = BTreeMap::new();
        let p = Plan::new(SideState::default(), false, None, &loadout);
        let saved = p.after(&Step::EndTurn).unwrap();
        assert_eq!(saved.state, p.state);
        assert!(saved.after(&Step::EndTurn).is_err());
        let offers = Offers {
            dealt: vec![],
            refund: 50,
        };
        let pending = Plan::new(p.state, true, Some(&offers), &loadout);
        assert!(pending.after(&Step::EndTurn).is_err());
        let choices = pending.choices(2, &[], &[]);
        assert_eq!(choices.len(), 1);
        let picked = pending.after(&choices[0]).unwrap();
        assert_eq!(picked.state.supply, 50);
        assert!(picked.choices(2, &[], &[]).contains(&Step::EndTurn));
        assert!(saved.choices(2, &[], &[]).is_empty());
        assert_eq!(
            pending
                .legal([Step::Act(Action::ChooseReinforceItem {
                    index: 0,
                    id: ReinforceChoice::Refund(50)
                })])
                .count(),
            1
        );
    }

    #[test]
    fn opening_choices_cover_every_dealt_offer() {
        let game = fixture();
        let seat = &game.seats[0];
        assert!(!seat.offers.is_empty());
        let before = before_opening(
            seat.reactor_core.expect("fixture reactor core"),
            seat.constructions.clone(),
        );
        let plan = Plan::new(before, false, None, &seat.loadout).with_opening(&seat.offers, None);
        let choices = plan.choices(0, &[], &[]);
        assert_eq!(choices.len(), seat.offers.len());
        assert!(plan.choices(1, &[], &[]).is_empty());
        assert!(plan.after(&Step::EndTurn).is_err());
        assert!(
            plan.after(&Step::Act(Action::ChooseAdvanceTeam {
                index: 0,
                id: 0,
                specialist: 0,
            }))
            .is_err()
        );
        for (slot, offer) in seat.offers.iter().enumerate() {
            let action = Action::ChooseAdvanceTeam {
                index: i32::try_from(slot).unwrap(),
                id: offer.team,
                specialist: offer.specialist,
            };
            let step = Step::Act(action);
            assert!(choices.contains(&step));
            let after = plan.after(&step).unwrap();
            assert_eq!(after.state.officers, vec![offer.specialist]);
            assert_eq!(
                after.state.reactor_core,
                plan.state.reactor_core + catalog::scope(|| offer.core_modify()).unwrap()
            );
            assert_eq!(after.choices(0, &[], &[]), vec![Step::EndTurn]);
            let ended = after.after(&Step::EndTurn).unwrap();
            assert!(ended.ended);
            assert!(ended.choices(0, &[], &[]).is_empty());
        }
        let chosen = seat.chosen.expect("fixture opening choice");
        let recorded = Plan::new(
            before_opening(seat.reactor_core.unwrap(), seat.constructions.clone()),
            false,
            None,
            &seat.loadout,
        )
        .with_opening(&seat.offers, Some(chosen));
        assert_eq!(recorded.choices(0, &[], &[]), vec![Step::EndTurn]);
    }

    #[test]
    fn catalog_drives_unlock_and_buy_choices() {
        let catalog = catalog::current_catalog();
        let (unit, _) = catalog
            .units
            .values()
            .find(|entry| entry.deployable && entry.footprint.is_some())
            .map(|entry| (entry.id, entry.footprint))
            .unwrap();
        let mut state = SideState {
            supply: 10_000,
            tower_strengthen_levels: vec![0, 0],
            ..SideState::default()
        };
        state.shop.unlocks_remaining = 1;
        let loadout = BTreeMap::new();
        let plan = Plan::new(state, false, None, &loadout);
        let choices = plan.choices(1, &[], &[]);
        let unlock = Step::Act(Action::UnlockUnit { unit });
        assert!(choices.contains(&unlock));
        let unlocked = plan.after(&unlock).unwrap();
        assert!(unlocked.state.unlocked_units.contains(&unit));
        let positions = unlocked.buy_positions(1, unit, false);
        assert!(!positions.is_empty());
        let position = positions[0];
        let choices = unlocked.choices(1, &[position], &[]);
        assert!(choices.contains(&Step::Act(Action::BuyUnit {
            unit,
            position: Some(position),
            rotated: false,
        })));
        assert!(
            !choices
                .iter()
                .any(|step| matches!(step, Step::Act(Action::BuyUnit { position: None, .. })))
        );
        assert!(
            unlocked
                .after(&Step::Act(Action::BuyUnit {
                    unit,
                    position: None,
                    rotated: false,
                }))
                .is_ok()
        );
        assert!(
            unlocked
                .after(&Step::Act(Action::BuyUnit {
                    unit,
                    position: Some(Position { x: 0, y: -200 }),
                    rotated: false,
                }))
                .is_ok()
                || unlocked
                    .after(&Step::Act(Action::BuyUnit {
                        unit,
                        position: Some(Position { x: 0, y: -200 }),
                        rotated: false,
                    }))
                    .is_err()
        );
    }

    #[test]
    fn grid_helpers_match_placement_rules() {
        let catalog = catalog::current_catalog();
        let (unit, footprint) = catalog
            .units
            .values()
            .find(|entry| {
                entry.deployable
                    && entry
                        .footprint
                        .is_some_and(|(width, height)| width <= 60 && height <= 60)
            })
            .map(|entry| (entry.id, entry.footprint.unwrap()))
            .unwrap();
        let mut state = SideState {
            tower_strengthen_levels: vec![0, 0],
            ..SideState::default()
        };
        state.unlocked_units.push(unit);
        let loadout = BTreeMap::new();
        let plan = Plan::new(state, false, None, &loadout);
        let main_positions = plan.buy_positions(1, unit, false);
        assert!(!main_positions.is_empty());
        assert!(
            main_positions
                .iter()
                .all(|&position| plan.buy_position_legal(1, unit, position, false))
        );
        assert!(
            main_positions
                .iter()
                .all(|&position| !catalog::region_of(position).is_flank())
        );
        for &position in &main_positions {
            let rect = GridRect::around(local(position), footprint);
            assert!(
                rect.grid_aligned(),
                "off grid {position:?} rect {rect:?} fp {footprint:?}"
            );
            assert!(
                !OWN_TOWERS_LOCAL.iter().any(|&center| {
                    rect.overlaps(GridRect::around(center, (TOWER_FOOTPRINT, TOWER_FOOTPRINT)))
                }),
                "overlaps tower {position:?} rect {rect:?} fp {footprint:?}"
            );
        }
        let all_positions = plan.buy_positions(2, unit, false);
        assert!(
            all_positions
                .iter()
                .any(|&p| catalog::region_of(p).is_flank())
        );
        assert!(
            plan.buy_positions(1, unit, true)
                .iter()
                .all(|&position| plan.buy_position_legal(1, unit, position, true))
        );
        let off_grid = Position {
            x: main_positions[0].x + 3,
            y: main_positions[0].y,
        };
        assert!(!plan.buy_position_legal(1, unit, off_grid, false));
        // Native `after` follows the landing rule, which does not require grid
        // alignment on a caller-supplied position.
        assert!(
            plan.after(&Step::Act(Action::MoveUnit {
                index: -1,
                position: off_grid,
                rotated: false,
            }))
            .is_err()
        );

        let interceptor = catalog
            .contraptions
            .values()
            .find(|e| e.name == "interceptor")
            .unwrap();
        let positions = plan.contraption_positions(1, interceptor.id);
        assert!(!positions.is_empty());
        assert!(
            positions
                .iter()
                .all(|&p| plan.contraption_position_legal(1, interceptor.id, p))
        );
        assert!(positions.iter().all(|&p| {
            GridRect::around(local(p), interceptor.footprint.unwrap()).grid_aligned()
        }));
        let shield = catalog
            .contraptions
            .values()
            .find(|e| e.name == "shield")
            .unwrap();
        let positions = plan.contraption_positions(1, shield.id);
        assert!(!positions.is_empty());
        assert!(
            positions
                .iter()
                .all(|&p| plan.contraption_position_legal(1, shield.id, p))
        );
        assert!(plan.contraption_position_legal(1, shield.id, Position { x: -37, y: -89 }));
        assert!(!plan.contraption_position_legal(1, shield.id, Position { x: -300, y: -200 }));
        let missile = catalog
            .contraptions
            .values()
            .find(|e| e.name == "missile")
            .unwrap();
        assert!(plan.contraption_position_legal(1, missile.id, Position { x: -37, y: -10 }));
        assert!(!plan.contraption_position_legal(1, missile.id, Position { x: 0, y: 50 }));
    }

    #[test]
    fn battle_skill_areas_respect_map_and_tower_rules() {
        // Underground Threat: radius 32, contained, tower exclusion 32.
        assert!(battle_skill_area_legal(
            1_200_001,
            &[Position { x: 0, y: -200 }]
        ));
        assert!(!battle_skill_area_legal(
            1_200_001,
            &[Position { x: 140, y: 170 }]
        ));
        assert!(!battle_skill_area_legal(
            1_200_001,
            &[Position { x: 400, y: 0 }]
        ));
        // Mobile Beacon: 3-point path, max segment 200, contained margin 20.
        let legal = [
            Position { x: 0, y: -200 },
            Position { x: 100, y: -200 },
            Position { x: 100, y: -100 },
        ];
        assert!(battle_skill_area_legal(1_500_001, &legal));
        let too_long = [
            Position { x: 0, y: -200 },
            Position { x: 300, y: -200 },
            Position { x: 300, y: -100 },
        ];
        assert!(!battle_skill_area_legal(1_500_001, &too_long));
        assert!(!battle_skill_area_legal(1_500_001, &legal[..2]));
        let outside = [
            Position { x: 0, y: -200 },
            Position { x: 0, y: 300 },
            Position { x: 100, y: 300 },
        ];
        assert!(!battle_skill_area_legal(1_500_001, &outside));
    }

    #[test]
    fn area_skills_are_not_repeatable_while_cooling_or_after_cast() {
        use mechcore_document::r#match::{PanelSkill, Release};
        let catalog = catalog::current_catalog();
        let blast = catalog.raw.commander_skills["electromagnetic_blast"].id;
        let training = catalog.raw.commander_skills["intensive_training"].id;
        let state = SideState {
            tower_strengthen_levels: vec![0, 0],
            battle_skills: vec![
                PanelSkill {
                    index: 0,
                    id: blast,
                    cooldown: 3,
                    standing: Vec::new(),
                    release: Some(Release {
                        order: Some(0),
                        target: SkillTarget::Area(vec![Position { x: 0, y: -100 }]),
                    }),
                },
                PanelSkill {
                    index: 1,
                    id: training,
                    cooldown: 3,
                    standing: Vec::new(),
                    release: None,
                },
                PanelSkill {
                    index: 2,
                    id: blast,
                    cooldown: 2,
                    standing: Vec::new(),
                    release: None,
                },
            ],
            ..SideState::default()
        };
        let loadout = BTreeMap::new();
        let plan = Plan::new(state, false, None, &loadout);
        let area = vec![Position { x: 0, y: -100 }];
        let choices = plan.choices(1, &[], std::slice::from_ref(&area));
        assert!(!choices.iter().any(|step| matches!(
            step,
            Step::Act(Action::ReleaseCommanderSkill { index, .. }) if *index != 2
        )));
        assert!(!choices.iter().any(|step| matches!(
            step,
            Step::Act(Action::ReleaseCommanderSkill { index, .. }) if *index == 2
        )));
        // A slot that is free at round start may release once, then drops out
        // of the free-rollout choices for the rest of the round.
        let ready = SideState {
            tower_strengthen_levels: vec![0, 0],
            battle_skills: vec![PanelSkill {
                index: 0,
                id: blast,
                cooldown: 0,
                standing: Vec::new(),
                release: None,
            }],
            ..SideState::default()
        };
        let mut rollout = Plan::new(ready, false, None, &loadout);
        let first = rollout.choices(1, &[], std::slice::from_ref(&area));
        let step = Step::Act(Action::ReleaseCommanderSkill {
            index: 0,
            id: blast,
            target: SkillTarget::Area(area.clone()),
        });
        assert!(first.contains(&step));
        rollout = rollout.after(&step).expect("first area release applies");
        let next = rollout.choices(1, &[], std::slice::from_ref(&area));
        assert!(!next.iter().any(|step| matches!(
            step,
            Step::Act(Action::ReleaseCommanderSkill { index: 0, .. })
        )));
        assert!(
            plan.after(&Step::Act(Action::ReleaseCommanderSkill {
                index: 0,
                id: blast,
                target: SkillTarget::Area(vec![Position { x: 1000, y: 0 }]),
            }))
            .is_err()
        );
    }

    #[test]
    fn fixture_rounds_offer_full_catalog_actions() {
        let game = fixture();
        let seat = &game.seats[0];
        for turn in game.turns.iter().take(2) {
            let plan = Plan::new(
                turn.state.blue.clone(),
                false,
                turn.state.reinforce_offers.as_ref(),
                &seat.loadout,
            );
            let choices = plan.choices(u32::try_from(turn.round).unwrap(), &[], &[]);
            let catalog = catalog::current_catalog();
            for entry in catalog.units.values().filter(|entry| entry.deployable) {
                let unlock = Step::Act(Action::UnlockUnit { unit: entry.id });
                let present = choices.contains(&unlock);
                if plan.state.unlocked_units.contains(&entry.id) {
                    assert!(!present, "already unlocked unit offered: {}", entry.name);
                    assert!(plan.after(&unlock).is_err());
                } else if plan.after(&unlock).is_ok() {
                    assert!(present, "legal unlock missing from choices: {}", entry.name);
                }
            }
        }
    }
}
