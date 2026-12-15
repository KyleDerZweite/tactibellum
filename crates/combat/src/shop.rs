//! Resolve per-seat prices from the pinned economy before generating actions.
use mechcore_document::economy::Economy;
use tb_analysis::decision::{Decision, ShopPrice};
use tb_domain::PatchData;

pub fn resolve(d: &mut Decision, patch: &PatchData) -> Result<(), String> {
    let economy = Economy::embedded()?;
    let side = d.round.players.get(d.own_id()).ok_or("Missing shop seat")?;
    let ids = side
        .active_officer_ids
        .iter()
        .chain(&side.specialist_id)
        .filter_map(|s| s.parse::<i32>().ok())
        .collect::<std::collections::BTreeSet<_>>();
    let officers = ids
        .iter()
        .filter_map(|&id| economy.officer(id))
        .collect::<Vec<_>>();
    let raised = side
        .tower_upgrades
        .iter()
        .filter(|a| {
            patch.towers.get(&a.id).is_some_and(|t| t.name == a.name)
                || a.name.starts_with("energy_tower_skill:")
        })
        .filter_map(|a| economy.energy_tower_skill(a.id.parse().ok()?))
        .map(|t| t.shop_unit_level)
        .max()
        .unwrap_or(0);
    let mut prices = std::collections::BTreeMap::new();
    for key in patch.units.keys() {
        let Ok(id) = key.parse() else { continue };
        let Some(row) = economy.unit(id) else {
            continue;
        };
        let mut level = 1;
        let mut buy = row.supply;
        let mut unlock = row.unlock_supply;
        let mut upgrade = row.upgrade_supply;
        let mut tech = 0;
        for o in &officers {
            if o.units.is_empty() || o.units.contains(&id) {
                level = level.max(o.shop_unit_level);
                buy += o.unit_supply;
                unlock += o.unlock_supply;
                upgrade += o.upgrade_supply;
                tech += o.technology_supply;
            }
        }
        level += raised;
        prices.insert(
            key.clone(),
            ShopPrice {
                level: level as u8,
                buy: (buy + (level - 1) * row.upgrade_supply).max(0) as u32,
                unlock: unlock.max(0) as u32,
                upgrade,
                tech,
            },
        );
    }
    d.availability.equipment = side
        .units
        .iter()
        .filter_map(|u| {
            let item = u.item_id.as_ref()?;
            Some((
                item.clone(),
                economy.equipment_upgrade_supply(item.parse().ok()?),
            ))
        })
        .collect();
    d.availability.shop = prices;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tb_analysis::{decision::generate, live_calc::LiveSide};
    use tb_domain::ActionRef;
    #[test]
    fn elite_recruitment_affects_level_and_affordability() {
        let patch = PatchData::bundled();
        let own = LiveSide::from_army(&[(2, 1, 1)], None);
        let mut d = Decision::from_live(&own, &own, 3, None, Some(1), patch).unwrap();
        d.round
            .players
            .get_mut("blue")
            .unwrap()
            .tower_upgrades
            .push(ActionRef {
                id: "4".into(),
                name: "Elite Recruitment".into(),
                is_unknown: false,
                position: None,
                additional_positions: vec![],
            });
        resolve(&mut d, patch).unwrap();
        let price = &d.availability.shop["2"];
        assert_eq!(price.level, 2);
        let cost = price.buy;
        let purchased = |d: &Decision| {
            generate(d, patch).unwrap().into_iter().any(|p| {
                let units = &p.round.players["blue"].units;
                units.len() == 2 && units[1].unit_id == "2" && units[1].level == 2 && p.cost == cost
            })
        };
        d.supply = cost - 1;
        assert!(!purchased(&d));
        d.supply = cost;
        assert!(purchased(&d));
    }
}
