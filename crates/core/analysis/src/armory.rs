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
