//! The unit roster for reference and counter views: catalog units with their combat reference.

use tb_domain::catalog::{UnitReference, UnitReferenceData};
use tb_domain::{PatchData, PatchUnit};

/// A catalog unit with its reference values when the bundled data has them.
#[derive(Debug, Clone)]
pub struct ArmoryUnit<'a> {
    pub unit: &'a PatchUnit,
    pub reference: Option<&'a UnitReference>,
}

impl ArmoryUnit<'_> {
    pub fn has_role(&self, role: &str) -> bool {
        self.unit.has_role(role)
    }

    pub fn reaches(&self, target: &ArmoryUnit<'_>) -> bool {
        if target.unit.is_air {
            self.unit.can_target_air
        } else {
            self.unit.can_target_ground
        }
    }

    pub fn reaches_with_techs(&self, target: &Self, active_tech_ids: &[String]) -> bool {
        self.reaches(target)
            || (target.unit.is_air
                && active_tech_ids.iter().any(|id| {
                    self.unit
                        .techs
                        .get(id)
                        .is_some_and(|tech| tech.added_roles.iter().any(|role| role == "anti-air"))
                }))
    }

    /// Rank targeting advantages ahead of role and damage advantages.
    pub fn matchup_strength(
        &self,
        target: &Self,
        active_tech_ids: &[String],
        target_tech_ids: &[String],
    ) -> u8 {
        if !self.reaches_with_techs(target, active_tech_ids) {
            return 0;
        }
        if !target.reaches_with_techs(self, target_tech_ids) {
            return 3;
        }

        let splash = self
            .reference
            .is_some_and(|reference| reference.splash_radius > 0.0);
        if (self.has_role("chaff-clear") || splash) && target.has_role("chaff") {
            return 2;
        }

        let damage = self.reference.map_or(0.0, |reference| reference.damage);
        let hp = target.hp();
        let splash_kills_in_one_hit = splash
            && target
                .reference
                .is_some_and(|reference| reference.members > 1)
            && hp > 0
            && damage >= f64::from(hp);
        let concentrated_fire =
            self.has_role("single-target") && damage > 0.0 && target.unit.tier >= 400;
        u8::from(splash_kills_in_one_hit || concentrated_fire)
    }

    pub fn hp(&self) -> u32 {
        self.unit.combat.as_ref().map_or(0, |c| c.hp)
    }
}

/// Every catalog unit in numeric ID order.
pub fn roster<'a>(patch: &'a PatchData, reference: &'a UnitReferenceData) -> Vec<ArmoryUnit<'a>> {
    let mut units: Vec<_> = patch
        .units
        .iter()
        .map(|(id, unit)| ArmoryUnit {
            unit,
            reference: reference.units.get(id),
        })
        .collect();
    units.sort_by(|a, b| id_order(&a.unit.id).cmp(&id_order(&b.unit.id)));
    units
}

/// Numeric IDs first in numeric order, then any others.
pub fn id_order(id: &str) -> (u64, &str) {
    (id.parse().unwrap_or(u64::MAX), id)
}
