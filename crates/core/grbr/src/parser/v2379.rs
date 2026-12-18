//! Builds 2367, 2379 and 2386: full result lists and legacy EquipmentID fields.

use tb_domain::FightResult;

use crate::error::ReplayError;
use crate::parser::VersionFormat;
use crate::parser::common;
use crate::raw::{RawPlayer, RawReplay};
use crate::xml::Element;

pub(super) fn parse(
    root: Element,
    file_name: &str,
    version: String,
    format: VersionFormat,
) -> Result<RawReplay, ReplayError> {
    common::parse(root, file_name, version, format)
}

pub(super) fn fight_results(player: &RawPlayer) -> Vec<Option<FightResult>> {
    player
        .rounds
        .last()
        .and_then(|round| round.checkpoint.as_ref()?.child("roundFightResult"))
        .map(|list| {
            list.children_named("FightResultType")
                .map(|entry| FightResult::from_replay(entry.text.trim()))
                .collect()
        })
        .unwrap_or_default()
}

/// Fitted items in the legacy representation: the `equipments` list holds item IDs directly,
/// and older records fall back to the single `EquipmentID` field.
pub(super) fn equipped_items(data: &Element) -> Vec<i32> {
    let mut ids: Vec<_> = data
        .child("equipments")
        .into_iter()
        .flat_map(|x| x.children_named("equipment"))
        .filter_map(|x| x.attr("data")?.trim().parse::<i32>().ok())
        .filter(|id| *id > 0)
        .collect();
    if ids.is_empty()
        && let Some(id) = data
            .field("EquipmentID")
            .and_then(|v| v.parse::<i32>().ok())
            .filter(|i| *i > 0)
    {
        ids.push(id)
    }
    ids
}

pub(super) fn use_equipment_id(fields: &Element) -> Option<String> {
    fields.field("EquipmentID").map(str::to_owned)
}
